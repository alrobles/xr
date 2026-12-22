//! Agentic contract diagnostics (`XR0701`–`XR0703`) for `xr-types`.

use std::collections::BTreeSet;

use xr_diagnostic::{
    CandidateFix, Certainty, CompilerPhase, DiagnosticFacts, DiagnosticIr, FactType,
    FixApplicability, ResolutionMode, Severity, SymbolKind, TextEdit,
};
use xr_hir::{
    CmpOp, ContractAtom, ExprId, HirCallArg, HirExprKind, HirLitKind, HirParam, HirProgram,
    HirStmt, HirUnOp, certify_native_kernel,
};
use xr_syntax::TextRange;

use crate::checker::Checker;

/// Checks `# @requires` / `stopifnot()` scalar intervals for unsatisfiable contradictions (`XR0701`).
pub(crate) fn check_program_contract_consistency(checker: &mut Checker<'_>) {
    let contracts = checker.prog.fn_contracts.clone();
    for (fn_id, fc) in contracts {
        let mut by_var: std::collections::BTreeMap<String, Vec<(CmpOp, f64)>> =
            std::collections::BTreeMap::new();
        for atom in fc.hard_requires.iter().chain(fc.soft_requires.iter()) {
            if let ContractAtom::ScalarCmp { var, op, bound } = atom {
                by_var.entry(var.clone()).or_default().push((*op, *bound));
            }
        }
        for (var, cmps) in by_var {
            if cmps.len() >= 2 && is_scalar_contradiction(&cmps) {
                let range = checker.prog.expr(fn_id).range;
                emit_contract_diag(
                    checker,
                    "XR0701",
                    Severity::Error,
                    range,
                    Some(var.clone()),
                    Some("satisfiable scalar contract".to_string()),
                    Some(format!("{cmps:?}")),
                    format!(
                        "[XR0701] Contradictory scalar contract bounds on `{var}` (unsatisfiable)"
                    ),
                    Vec::new(),
                );
            }
        }
    }
}

/// Checks concrete call-site arguments against `# @requires` / `stopifnot()` preconditions (`XR0701`).
pub(crate) fn check_call_contract_contradictions(
    checker: &mut Checker<'_>,
    callee_id: ExprId,
    args: &[HirCallArg],
    call_range: TextRange,
) {
    let HirExprKind::Ident(fname) = &checker.prog.expr(callee_id).kind else {
        return;
    };
    let Some((fn_id, params)) = find_top_level_fn(checker.prog, fname) else {
        return;
    };
    let Some(fc) = checker.prog.contracts_of(fn_id).cloned() else {
        return;
    };

    for atom in fc.hard_requires.iter().chain(fc.soft_requires.iter()) {
        match atom {
            ContractAtom::ScalarCmp { var, op, bound } => {
                if let Some(arg_eid) = map_arg(&params, args, var)
                    && let Some(val) = eval_const_f64(checker.prog, checker.source, arg_eid)
                    && !cmp_holds(val, *op, *bound)
                {
                    emit_contract_diag(
                        checker,
                        "XR0701",
                        Severity::Error,
                        checker.prog.expr(arg_eid).range,
                        Some(fname.clone()),
                        Some(format!("{var} {:?} {bound}", op)),
                        Some(format!("{val}")),
                        format!(
                            "[XR0701] Call to `{fname}` violates contract `{var} {:?} {bound}` with constant `{val}`",
                            op
                        ),
                        Vec::new(),
                    );
                }
            }
            ContractAtom::LenGe(var, min_len) => {
                if let Some(arg_eid) = map_arg(&params, args, var)
                    && let Some(len) = eval_const_vec_len(checker.prog, checker.source, arg_eid)
                    && len < *min_len
                {
                    emit_contract_diag(
                        checker,
                        "XR0701",
                        Severity::Error,
                        checker.prog.expr(arg_eid).range,
                        Some(fname.clone()),
                        Some(format!("length({var}) >= {min_len}")),
                        Some(format!("length = {len}")),
                        format!(
                            "[XR0701] Call to `{fname}` violates `length({var}) >= {min_len}` (got length {len})"
                        ),
                        Vec::new(),
                    );
                }
            }
            ContractAtom::LenEq(a, b) => {
                if let (Some(ea), Some(eb)) = (map_arg(&params, args, a), map_arg(&params, args, b))
                    && let (Some(la), Some(lb)) = (
                        eval_const_vec_len(checker.prog, checker.source, ea),
                        eval_const_vec_len(checker.prog, checker.source, eb),
                    )
                    && la != lb
                {
                    emit_contract_diag(
                        checker,
                        "XR0701",
                        Severity::Error,
                        call_range,
                        Some(fname.clone()),
                        Some(format!("length({a}) == length({b})")),
                        Some(format!("{la} != {lb}")),
                        format!(
                            "[XR0701] Call to `{fname}` violates `length({a}) == length({b})` ({la} != {lb})"
                        ),
                        Vec::new(),
                    );
                }
            }
            _ => {}
        }
    }
}

/// Emits `XR0702` (unproven loop index fallback + `# @requires` autofix) and
/// `XR0703` (implicit `D1-C` `kahan_simd8` reduction hint) for `@native` kernels.
pub(crate) fn check_native_proof_diagnostics(
    checker: &mut Checker<'_>,
    fn_id: ExprId,
    attr_range: TextRange,
    fn_name: Option<&str>,
) {
    let cert = certify_native_kernel(checker.prog, fn_id);
    let HirExprKind::Function { params, body, .. } = &checker.prog.expr(fn_id).kind else {
        return;
    };
    let param_names: BTreeSet<String> = params.iter().map(|p| p.name.clone()).collect();
    let kname = fn_name.unwrap_or("<native>").to_string();

    if let Some(ref bound_vec) = cert.unified_loop_len_var {
        let mut uncertified = Vec::new();
        collect_uncertified_loop_reads(checker.prog, *body, &cert, &mut uncertified);
        let mut seen_vars = BTreeSet::new();
        for (vec_var, span) in uncertified {
            if !seen_vars.insert(vec_var.clone()) {
                continue;
            }
            let fixes = if param_names.contains(&vec_var) {
                let ins_span = checker.index.span_for_range(
                    checker.file,
                    TextRange::new(attr_range.start(), attr_range.start()),
                );
                vec![CandidateFix {
                    title: format!("Add `# @requires length({vec_var}) == length({bound_vec})`"),
                    applicability: FixApplicability::MachineApplicable,
                    preserves_comments: false,
                    edits: vec![TextEdit {
                        span: ins_span,
                        replacement: format!(
                            "# @requires length({vec_var}) == length({bound_vec})\n"
                        ),
                    }],
                }]
            } else {
                Vec::new()
            };
            emit_contract_diag(
                checker,
                "XR0702",
                Severity::Warning,
                span,
                Some(kname.clone()),
                Some(format!("length({vec_var}) == length({bound_vec})")),
                Some(format!("{vec_var}[i]")),
                format!(
                    "[XR0702] `@native` kernel `{kname}` fell back to checked 1-based indexing on `{vec_var}` (missing `length({vec_var}) == length({bound_vec})`)"
                ),
                fixes,
            );
        }
    }

    if cert.scalar_reduction.is_some()
        && cert.fp_mode == xr_hir::FpMode::KahanSimd8
        && let Some(raw_attr) = checker
            .source
            .get(usize::from(attr_range.start())..usize::from(attr_range.end()))
        && !raw_attr.contains("fp")
    {
        let fix_span = checker.index.span_for_range(checker.file, attr_range);
        emit_contract_diag(
            checker,
            "XR0703",
            Severity::Hint,
            attr_range,
            Some(kname.clone()),
            Some("fp = \"kahan_simd8\"".to_string()),
            Some(raw_attr.trim().to_string()),
            format!(
                "[XR0703] `@native` reduction `{kname}` defaults to `fp = \"kahan_simd8\"` (D1-C); opt into `# @native(fp = \"fast\")` if ULP drift is acceptable"
            ),
            vec![CandidateFix {
                title: "Opt into `# @native(fp = \"fast\")`".to_string(),
                applicability: FixApplicability::MaybeIncorrect,
                preserves_comments: false,
                edits: vec![TextEdit {
                    span: fix_span,
                    replacement: "# @native(fp = \"fast\")".to_string(),
                }],
            }],
        );
    }
}

fn collect_uncertified_loop_reads(
    prog: &HirProgram,
    eid: ExprId,
    cert: &xr_hir::KernelProofCert,
    out: &mut Vec<(String, TextRange)>,
) {
    match &prog.expr(eid).kind {
        HirExprKind::For { var, body, .. } => {
            scan_loop_body_reads(prog, *body, var, cert, out);
        }
        HirExprKind::Block(stmts) => {
            for s in stmts {
                if let HirStmt::Expr(id) = s {
                    collect_uncertified_loop_reads(prog, *id, cert, out);
                }
            }
        }
        _ => {}
    }
}

fn scan_loop_body_reads(
    prog: &HirProgram,
    eid: ExprId,
    loop_var: &str,
    cert: &xr_hir::KernelProofCert,
    out: &mut Vec<(String, TextRange)>,
) {
    match &prog.expr(eid).kind {
        HirExprKind::Subset { base, args, .. } => {
            if let HirExprKind::Ident(b) = &prog.expr(*base).kind
                && args.len() == 1
                && matches!(&prog.expr(args[0]).kind, HirExprKind::Ident(v) if v == loop_var)
                && !cert.proven_in_bounds_accesses.contains(&eid.0)
            {
                out.push((b.clone(), prog.expr(eid).range));
            }
            for a in args {
                scan_loop_body_reads(prog, *a, loop_var, cert, out);
            }
        }
        HirExprKind::AssignSubset { args, value, .. } => {
            for a in args {
                scan_loop_body_reads(prog, *a, loop_var, cert, out);
            }
            scan_loop_body_reads(prog, *value, loop_var, cert, out);
        }
        HirExprKind::Assign { value, .. } | HirExprKind::Unary { expr: value, .. } => {
            scan_loop_body_reads(prog, *value, loop_var, cert, out);
        }
        HirExprKind::Binary { lhs, rhs, .. } | HirExprKind::Pipe { lhs, rhs, .. } => {
            scan_loop_body_reads(prog, *lhs, loop_var, cert, out);
            scan_loop_body_reads(prog, *rhs, loop_var, cert, out);
        }
        HirExprKind::If {
            cond,
            then_branch,
            else_branch,
        } => {
            scan_loop_body_reads(prog, *cond, loop_var, cert, out);
            scan_loop_body_reads(prog, *then_branch, loop_var, cert, out);
            if let Some(eb) = else_branch {
                scan_loop_body_reads(prog, *eb, loop_var, cert, out);
            }
        }
        HirExprKind::Call { args, .. } => {
            for a in args {
                if let Some(v) = a.value {
                    scan_loop_body_reads(prog, v, loop_var, cert, out);
                }
            }
        }
        HirExprKind::Block(stmts) => {
            for s in stmts {
                if let HirStmt::Expr(id) = s {
                    scan_loop_body_reads(prog, *id, loop_var, cert, out);
                }
            }
        }
        HirExprKind::Return(Some(v)) => scan_loop_body_reads(prog, *v, loop_var, cert, out),
        _ => {}
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_contract_diag(
    checker: &mut Checker<'_>,
    code: &str,
    severity: Severity,
    range: TextRange,
    symbol: Option<String>,
    expected: Option<String>,
    found: Option<String>,
    message: String,
    fixes: Vec<CandidateFix>,
) {
    let span = checker.index.span_for_range(checker.file, range);
    checker.diagnostics.push(DiagnosticIr::with_fixes(
        code,
        severity,
        CompilerPhase::Typecheck,
        checker.document_version,
        message,
        span,
        Vec::new(),
        DiagnosticFacts {
            fact_type: FactType::PackageContractViolation,
            symbol_kind: SymbolKind::Closure,
            resolution_mode: ResolutionMode::Lexical,
            certainty: Certainty::ProvenClosedProfile,
            expected,
            found,
            column: None,
            symbol,
            detail: None,
        },
        fixes,
    ));
}

fn find_top_level_fn(prog: &HirProgram, name: &str) -> Option<(ExprId, Vec<HirParam>)> {
    for stmt in &prog.stmts {
        if let HirStmt::Expr(eid) = stmt
            && let HirExprKind::Assign { target, value, .. } = &prog.expr(*eid).kind
            && target == name
            && let HirExprKind::Function { params, .. } = &prog.expr(*value).kind
        {
            return Some((*value, params.clone()));
        }
    }
    None
}

fn map_arg(params: &[HirParam], args: &[HirCallArg], pname: &str) -> Option<ExprId> {
    for a in args {
        if a.name.as_deref() == Some(pname) {
            return a.value;
        }
    }
    let idx = params.iter().position(|p| p.name == pname)?;
    let mut pos = 0usize;
    for a in args {
        if a.name.is_none() {
            if pos == idx {
                return a.value;
            }
            pos += 1;
        }
    }
    None
}

fn eval_const_f64(prog: &HirProgram, source: &str, eid: ExprId) -> Option<f64> {
    match &prog.expr(eid).kind {
        HirExprKind::Literal(
            HirLitKind::Int { is_na: false }
            | HirLitKind::Double {
                is_na_or_nan: false,
                is_inf: false,
            },
        ) => {
            let r = prog.expr(eid).range;
            source
                .get(usize::from(r.start())..usize::from(r.end()))?
                .trim()
                .trim_end_matches('L')
                .parse::<f64>()
                .ok()
        }
        HirExprKind::Unary {
            op: HirUnOp::Neg,
            expr,
        } => eval_const_f64(prog, source, *expr).map(|v| -v),
        _ => None,
    }
}

fn eval_const_vec_len(prog: &HirProgram, source: &str, eid: ExprId) -> Option<i64> {
    match &prog.expr(eid).kind {
        HirExprKind::Literal(_) => Some(1),
        HirExprKind::Unary {
            op: HirUnOp::Neg,
            expr,
        } => eval_const_f64(prog, source, *expr).map(|_| 1),
        HirExprKind::Call { callee, args, .. } => {
            let HirExprKind::Ident(c) = &prog.expr(*callee).kind else {
                return None;
            };
            if c == "c" {
                let mut total = 0i64;
                for a in args {
                    total += eval_const_vec_len(prog, source, a.value?)?;
                }
                Some(total)
            } else if matches!(c.as_str(), "numeric" | "double" | "integer" | "logical")
                && let Some(a0) = args.first().and_then(|a| a.value)
                && let Some(k) = eval_const_f64(prog, source, a0)
            {
                Some(k.trunc() as i64)
            } else {
                None
            }
        }
        _ => None,
    }
}

fn is_scalar_contradiction(cmps: &[(CmpOp, f64)]) -> bool {
    let mut lo: Option<(f64, bool)> = None; // (val, inclusive)
    let mut hi: Option<(f64, bool)> = None;
    let mut eq_vals: Vec<f64> = Vec::new();
    let mut ne_vals: Vec<f64> = Vec::new();

    for &(op, b) in cmps {
        match op {
            CmpOp::Gt | CmpOp::Ge => {
                let inc = op == CmpOp::Ge;
                lo = Some(match lo {
                    None => (b, inc),
                    Some((lb, linc)) => {
                        if b > lb || ((b - lb).abs() < 1e-12 && !inc && linc) {
                            (b, inc)
                        } else {
                            (lb, linc)
                        }
                    }
                });
            }
            CmpOp::Lt | CmpOp::Le => {
                let inc = op == CmpOp::Le;
                hi = Some(match hi {
                    None => (b, inc),
                    Some((hb, hinc)) => {
                        if b < hb || ((b - hb).abs() < 1e-12 && !inc && hinc) {
                            (b, inc)
                        } else {
                            (hb, hinc)
                        }
                    }
                });
            }
            CmpOp::Eq => eq_vals.push(b),
            CmpOp::Ne => ne_vals.push(b),
        }
    }
    if let (Some((lb, linc)), Some((hb, hinc))) = (lo, hi)
        && (lb > hb || ((lb - hb).abs() < 1e-12 && (!linc || !hinc)))
    {
        return true;
    }
    if eq_vals.windows(2).any(|w| (w[0] - w[1]).abs() >= 1e-12) {
        return true;
    }
    for eq in &eq_vals {
        if ne_vals.iter().any(|ne| (eq - ne).abs() < 1e-12) {
            return true;
        }
        if let Some((lb, linc)) = lo
            && (*eq < lb || ((*eq - lb).abs() < 1e-12 && !linc))
        {
            return true;
        }
        if let Some((hb, hinc)) = hi
            && (*eq > hb || ((*eq - hb).abs() < 1e-12 && !hinc))
        {
            return true;
        }
    }
    false
}

fn cmp_holds(val: f64, op: CmpOp, bound: f64) -> bool {
    match op {
        CmpOp::Lt => val < bound,
        CmpOp::Le => val <= bound,
        CmpOp::Eq => (val - bound).abs() < 1e-12,
        CmpOp::Ne => (val - bound).abs() >= 1e-12,
        CmpOp::Ge => val >= bound,
        CmpOp::Gt => val > bound,
    }
}
