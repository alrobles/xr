//! Static E2 lattice gate (`XR0405`) for `@native` numeric kernels.

use std::collections::BTreeSet;

use xr_diagnostic::{
    Certainty, CompilerPhase, DiagnosticFacts, DiagnosticIr, FactType, ResolutionMode, Severity,
    SymbolKind,
};
use xr_hir::{ExprId, HirExprKind, HirStmt};
use xr_syntax::TextRange;

use crate::checker::Checker;
use crate::types::XrType;

const ALLOWED_NATIVE_INTRINSICS: &[&str] = &[
    "numeric",
    "double",
    "integer",
    "logical",
    "length",
    "seq_along",
    "seq_len",
    "c",
    "rep",
    "sum",
    "min",
    "max",
    "pmin",
    "pmax",
    "exp",
    "expm1",
    "log",
    "log1p",
    "lgamma",
    "sqrt",
    "abs",
    "sin",
    "cos",
    "tanh",
    "atan2",
    "hypot",
    "nrow",
    "ncol",
    "return",
    "stopifnot",
    "all",
    "anyNA",
    "is.numeric",
    "is.double",
    "is.integer",
    "is.finite",
    "TRUE",
    "FALSE",
    "T",
    "F",
    "pi",
];

const FORBIDDEN_NATIVE_CALLS: &[&str] = &[
    "eval",
    "substitute",
    "parent.frame",
    "assign",
    "get",
    "library",
    "require",
    "source",
    "ifelse",
    "delayedAssign",
    "makeActiveBinding",
];

fn is_static_native_numeric_type(ty: &XrType) -> bool {
    match ty {
        XrType::Numeric(_) | XrType::Integer(_) | XrType::Logical(_) => true,
        XrType::Matrix(inner) => matches!(
            inner.as_ref(),
            XrType::Numeric(_) | XrType::Integer(_) | XrType::Logical(_)
        ),
        _ => false,
    }
}

pub(crate) fn emit_xr0405(
    checker: &mut Checker<'_>,
    range: TextRange,
    symbol: Option<&str>,
    msg: String,
) {
    let span = checker.index.span_for_range(checker.file, range);
    checker.diagnostics.push(DiagnosticIr::with_fixes(
        "XR0405",
        Severity::Error,
        CompilerPhase::Typecheck,
        checker.document_version,
        msg,
        span,
        Vec::new(),
        DiagnosticFacts {
            fact_type: FactType::SyntaxGuardViolation,
            symbol_kind: SymbolKind::Closure,
            resolution_mode: ResolutionMode::Lexical,
            certainty: Certainty::ProvenClosedProfile,
            expected: Some("static E2 numeric kernel without Dynamic/<<-/ifelse/NSE".to_string()),
            found: symbol.map(str::to_string),
            column: None,
            symbol: symbol.map(str::to_string),
            detail: None,
        },
        Vec::new(),
    ));
}

pub(crate) fn validate_native_program(checker: &mut Checker<'_>) {
    for &attr_range in &checker.prog.misplaced_native_attrs {
        emit_xr0405(
            checker,
            attr_range,
            None,
            "[XR0405] `@native` decorator must immediately precede a function assignment `name <- function(...)`".to_string(),
        );
    }

    let native_list: Vec<(ExprId, TextRange)> = checker.prog.native_fns.clone();
    for (fn_id, attr_range) in native_list {
        let fn_name = find_assigned_fn_name(checker, fn_id);
        let HirExprKind::Function {
            params,
            ret_type,
            body,
        } = checker.prog.expr(fn_id).kind.clone()
        else {
            emit_xr0405(
                checker,
                attr_range,
                fn_name.as_deref(),
                "[XR0405] `@native` target is not a function expression".to_string(),
            );
            continue;
        };

        let mut locals = BTreeSet::new();
        for p in &params {
            if p.is_dots {
                emit_xr0405(
                    checker,
                    p.name_range,
                    fn_name.as_deref(),
                    "[XR0405] `@native` functions forbid `...` variadic parameters".to_string(),
                );
                continue;
            }
            let Some(ref ty_expr) = p.ty else {
                let contract_refined = checker.prog.contracts_of(fn_id).is_some_and(|fc| {
                    fc.hard_requires
                        .iter()
                        .chain(fc.soft_requires.iter())
                        .any(|atom| match atom {
                            xr_hir::ContractAtom::IsNumeric(v)
                            | xr_hir::ContractAtom::IsDouble(v)
                            | xr_hir::ContractAtom::IsInteger(v)
                            | xr_hir::ContractAtom::NoNa(v)
                            | xr_hir::ContractAtom::AllFinite(v)
                            | xr_hir::ContractAtom::ScalarCmp { var: v, .. }
                            | xr_hir::ContractAtom::ElemRange { vec_var: v, .. } => v == &p.name,
                            _ => false,
                        })
                });
                if !contract_refined {
                    emit_xr0405(
                        checker,
                        p.name_range,
                        Some(&p.name),
                        format!(
                            "[XR0405] `@native` parameter `{}` requires an explicit static numeric annotation (e.g. `: Numeric`) or leading `stopifnot(is.numeric({}))`",
                            p.name, p.name
                        ),
                    );
                } else {
                    locals.insert(p.name.clone());
                }
                continue;
            };
            let resolved = checker.resolve_type_expr(ty_expr);
            if !is_static_native_numeric_type(&resolved) {
                emit_xr0405(
                    checker,
                    p.name_range,
                    Some(&p.name),
                    format!(
                        "[XR0405] `@native` parameter `{}` has non-numeric or Dynamic/Nullable type `{}`",
                        p.name,
                        resolved.display_name()
                    ),
                );
            }
            locals.insert(p.name.clone());
        }

        if let Some(ref rt_expr) = ret_type {
            let resolved_ret = checker.resolve_type_expr(rt_expr);
            if !is_static_native_numeric_type(&resolved_ret) {
                emit_xr0405(
                    checker,
                    attr_range,
                    fn_name.as_deref(),
                    format!(
                        "[XR0405] `@native` return type `{}` must be static Numeric/Double/Integer (not Dynamic or Nullable)",
                        resolved_ret.display_name()
                    ),
                );
            }
        } else if let Some(ref name) = fn_name
            && let Some(XrType::Function(sig)) = checker.env.get(name)
            && !is_static_native_numeric_type(&sig.ret)
        {
            emit_xr0405(
                checker,
                attr_range,
                Some(name),
                format!(
                    "[XR0405] `@native` function `{name}` inferred non-numeric or Dynamic return type `{}`",
                    sig.ret.display_name()
                ),
            );
        }

        let diag_before = checker.diagnostics.len();
        validate_native_body(checker, body, &mut locals, fn_name.as_deref());
        if checker.diagnostics.len() == diag_before {
            crate::native_layout::validate_native_no_std_layout(checker, &params, body);
        }
        if checker.diagnostics.len() == diag_before {
            crate::contract_diagnostics::check_native_proof_diagnostics(
                checker,
                fn_id,
                attr_range,
                fn_name.as_deref(),
            );
        }
    }
    crate::contract_diagnostics::check_program_contract_consistency(checker);
}

fn find_assigned_fn_name(checker: &Checker<'_>, fn_id: ExprId) -> Option<String> {
    for stmt in &checker.prog.stmts {
        if let HirStmt::Expr(eid) = stmt
            && let HirExprKind::Assign { target, value, .. } = &checker.prog.expr(*eid).kind
            && *value == fn_id
        {
            return Some(target.clone());
        }
    }
    None
}

fn validate_native_body(
    checker: &mut Checker<'_>,
    expr_id: ExprId,
    locals: &mut BTreeSet<String>,
    fn_name: Option<&str>,
) {
    let expr = checker.prog.expr(expr_id).clone();
    match expr.kind {
        HirExprKind::Literal(_)
        | HirExprKind::Placeholder
        | HirExprKind::Break
        | HirExprKind::Next => {}
        HirExprKind::Ident(name) => {
            if !locals.contains(&name) && !ALLOWED_NATIVE_INTRINSICS.contains(&name.as_str()) {
                let known_static = checker
                    .env
                    .get(&name)
                    .is_some_and(is_static_native_numeric_type);
                if !known_static {
                    emit_xr0405(
                        checker,
                        expr.range,
                        Some(&name),
                        format!(
                            "[XR0405] `@native` kernel `{}` references dynamic or unknown outer binding `{name}`",
                            fn_name.unwrap_or("<fn>")
                        ),
                    );
                }
            }
        }
        HirExprKind::Assign { target, value, .. } => {
            validate_native_body(checker, value, locals, fn_name);
            locals.insert(target);
        }
        HirExprKind::SuperAssign { target, .. } => {
            emit_xr0405(
                checker,
                expr.range,
                Some(&target),
                format!("[XR0405] `@native` forbids `<<-` super-assignment to `{target}`"),
            );
        }
        HirExprKind::Dynamic
        | HirExprKind::FormulaLit { .. }
        | HirExprKind::ExtractDollar { .. }
        | HirExprKind::AssignColumn { .. } => {
            emit_xr0405(
                checker,
                expr.range,
                fn_name,
                "[XR0405] `@native` forbids Dynamic nodes, formulas, or `$` data-frame extraction"
                    .to_string(),
            );
        }
        HirExprKind::Unary { expr: inner, .. } => {
            validate_native_body(checker, inner, locals, fn_name);
        }
        HirExprKind::Binary { lhs, rhs, .. } | HirExprKind::Pipe { lhs, rhs, .. } => {
            validate_native_body(checker, lhs, locals, fn_name);
            validate_native_body(checker, rhs, locals, fn_name);
        }
        HirExprKind::If {
            cond,
            then_branch,
            else_branch,
        } => {
            validate_native_body(checker, cond, locals, fn_name);
            validate_native_body(checker, then_branch, locals, fn_name);
            if let Some(eb) = else_branch {
                validate_native_body(checker, eb, locals, fn_name);
            }
        }
        HirExprKind::For { var, seq, body, .. } => {
            validate_native_body(checker, seq, locals, fn_name);
            locals.insert(var);
            validate_native_body(checker, body, locals, fn_name);
        }
        HirExprKind::While { cond, body } => {
            validate_native_body(checker, cond, locals, fn_name);
            validate_native_body(checker, body, locals, fn_name);
        }
        HirExprKind::Repeat { body } => validate_native_body(checker, body, locals, fn_name),
        HirExprKind::Return(opt) => {
            if let Some(v) = opt {
                validate_native_body(checker, v, locals, fn_name);
            }
        }
        HirExprKind::Subset { base, args, .. } => {
            validate_native_body(checker, base, locals, fn_name);
            for a in args {
                validate_native_body(checker, a, locals, fn_name);
            }
        }
        HirExprKind::AssignSubset {
            base, args, value, ..
        } => {
            validate_native_body(checker, base, locals, fn_name);
            for a in args {
                validate_native_body(checker, a, locals, fn_name);
            }
            validate_native_body(checker, value, locals, fn_name);
        }
        HirExprKind::Call { callee, args, .. } => {
            if let HirExprKind::Ident(cname) = &checker.prog.expr(callee).kind
                && FORBIDDEN_NATIVE_CALLS.contains(&cname.as_str())
            {
                emit_xr0405(
                    checker,
                    expr.range,
                    Some(cname),
                    format!("[XR0405] `@native` forbids call to `{cname}()`"),
                );
            } else {
                validate_native_body(checker, callee, locals, fn_name);
            }
            for a in args {
                if let Some(v) = a.value {
                    validate_native_body(checker, v, locals, fn_name);
                }
            }
        }
        HirExprKind::Block(stmts) => {
            for s in stmts {
                if let HirStmt::Expr(id) = s {
                    validate_native_body(checker, id, locals, fn_name);
                }
            }
        }
        HirExprKind::Function { .. } | HirExprKind::NamespaceRef { .. } => {
            emit_xr0405(
                checker,
                expr.range,
                fn_name,
                "[XR0405] `@native` forbids nested closures or dynamic `pkg::sym` lookups"
                    .to_string(),
            );
        }
    }
}
