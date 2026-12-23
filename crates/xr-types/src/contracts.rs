//! `Formula<Resp, Terms, in D>`, `Scoped<T, D>`, and `library()` contract helpers.

use rustc_hash::FxHashMap;
use xr_hir::{ExprId, HirCallArg, HirExprKind, HirProgram};
use xr_syntax::TextRange;

use crate::checker::Checker;
use crate::types::{FnSig, RowSchema, XrType};

pub(crate) fn extract_library_pkg_name(
    source: &str,
    prog: &HirProgram,
    args: &[HirCallArg],
) -> Option<String> {
    let first = args
        .iter()
        .find(|a| a.name.as_deref() == Some("package"))
        .or_else(|| args.first())?;
    let val = first.value?;
    let expr = prog.expr(val);
    match &expr.kind {
        HirExprKind::Ident(name) => Some(name.clone()),
        HirExprKind::Literal(xr_hir::HirLitKind::Str { .. }) => {
            let s = usize::from(expr.range.start());
            let e = usize::from(expr.range.end());
            let raw = source.get(s..e)?.trim();
            let unquoted = raw
                .strip_prefix('"')
                .and_then(|t| t.strip_suffix('"'))
                .or_else(|| raw.strip_prefix('\'').and_then(|t| t.strip_suffix('\'')))?;
            (!unquoted.is_empty()).then(|| unquoted.to_string())
        }
        _ => None,
    }
}

pub(crate) fn resolve_data_arg_type(
    checker: &mut Checker<'_>,
    callee_name: Option<&str>,
    args: &[HirCallArg],
    pipe_lhs: Option<&XrType>,
) -> Option<XrType> {
    let target_arg = if callee_name == Some("lm") {
        args.iter()
            .find(|a| a.name.as_deref() == Some("data"))
            .or_else(|| args.get(1))
    } else {
        args.iter()
            .find(|a| a.name.as_deref() == Some("x"))
            .or_else(|| args.first())
    };
    if let Some(arg) = target_arg
        && let Some(val) = arg.value
    {
        if matches!(checker.prog.expr(val).kind, HirExprKind::Placeholder) {
            return pipe_lhs.cloned();
        }
        return Some(checker.infer_expr(val));
    }
    pipe_lhs.cloned()
}

pub(crate) fn validate_formula_columns_against_schema(
    checker: &mut Checker<'_>,
    args: &[HirCallArg],
    schema: &RowSchema,
) {
    let df_ty = XrType::DataFrame(schema.clone());
    let mut idents = Vec::new();
    for a in args {
        if let Some(val) = a.value
            && matches!(checker.prog.expr(val).kind, HirExprKind::FormulaLit { .. })
        {
            crate::builtins::collect_formula_idents(checker.prog, val, &mut idents);
        }
    }
    for (col, range) in idents {
        let _ = checker.check_extract_dollar(&df_ty, &col, range);
    }
}

pub(crate) fn validate_typed_formula_expr(
    checker: &mut Checker<'_>,
    formula_expr: ExprId,
    response: &XrType,
    terms: &XrType,
    data: &XrType,
) {
    let HirExprKind::FormulaLit { lhs, rhs } = checker.prog.expr(formula_expr).kind.clone() else {
        return;
    };
    let XrType::DataFrame(schema) = data else {
        return;
    };
    let mut idents = Vec::new();
    crate::builtins::collect_formula_idents(checker.prog, formula_expr, &mut idents);
    for (col, range) in idents {
        let _ = checker.check_extract_dollar(data, &col, range);
    }
    let saved = checker.env.clone();
    for (col, col_ty) in &schema.fields {
        checker.env.insert(col.clone(), col_ty.clone());
    }
    if let Some(lhs_id) = lhs {
        let lhs_ty = checker.infer_expr(lhs_id);
        checker.emit_assign_mismatch(
            response,
            &lhs_ty,
            checker.prog.expr(lhs_id).range,
            Some("formula response"),
        );
    }
    let rhs_ty = checker.infer_expr(rhs);
    checker.emit_assign_mismatch(
        terms,
        &rhs_ty,
        checker.prog.expr(rhs).range,
        Some("formula terms"),
    );
    checker.env = saved;
}

pub(crate) fn resolve_contract_type(ty: &XrType, tvars: &FxHashMap<String, XrType>) -> XrType {
    match ty {
        XrType::TypeVar(name) => tvars.get(name).cloned().unwrap_or_else(|| ty.clone()),
        XrType::TypedFormula {
            response,
            terms,
            data,
        } => XrType::TypedFormula {
            response: Box::new(resolve_contract_type(response, tvars)),
            terms: Box::new(resolve_contract_type(terms, tvars)),
            data: Box::new(resolve_contract_type(data, tvars)),
        },
        XrType::Scoped { value, data } => XrType::Scoped {
            value: Box::new(resolve_contract_type(value, tvars)),
            data: Box::new(resolve_contract_type(data, tvars)),
        },
        _ => ty.clone(),
    }
}

pub(crate) fn bind_type_vars_from_arg(
    param_ty: &XrType,
    arg_ty: &XrType,
    tvars: &mut FxHashMap<String, XrType>,
) {
    if let XrType::TypeVar(name) = param_ty
        && !matches!(arg_ty, XrType::Dynamic | XrType::TypeVar(_))
    {
        tvars.entry(name.clone()).or_insert_with(|| arg_ty.clone());
    }
}

pub(crate) fn handle_library_call(checker: &mut Checker<'_>, args: &[HirCallArg]) -> XrType {
    checker.has_dynamic_search_path = true;
    if let Some(pkg) = extract_library_pkg_name(checker.source, checker.prog, args) {
        if let Some(stubs) = checker.extra_stubs.get(&pkg).cloned() {
            for (sym, ty) in stubs {
                checker.env.insert(sym, ty);
            }
        } else if let Some(stubs) = crate::cran_stubs::lookup_package_stubs(&pkg) {
            for (sym, ty) in stubs {
                checker.env.insert(sym.clone(), ty.clone());
            }
        }
    }
    XrType::Dynamic
}

pub(crate) fn eval_deferred_contract_args(
    checker: &mut Checker<'_>,
    sig: &FnSig,
    deferred_scoped: Vec<(usize, usize, &HirCallArg)>,
    tvars: &FxHashMap<String, XrType>,
    _callee_name: Option<&str>,
    arg_types: &mut [(Option<String>, XrType, xr_syntax::TextRange)],
) {
    for (sig_idx, arg_slot_idx, a) in deferred_scoped {
        if let (Some(p), Some(val)) = (sig.params.get(sig_idx), a.value) {
            let resolved_p = resolve_contract_type(&p.ty, tvars);
            match resolved_p {
                XrType::Scoped { value: _, data } => {
                    let saved = checker.env.clone();
                    if let XrType::DataFrame(ref schema) = *data {
                        for (col, col_ty) in &schema.fields {
                            checker.env.insert(col.clone(), col_ty.clone());
                        }
                    }
                    let inferred = checker.infer_expr(val);
                    checker.env = saved;
                    if let Some(slot) = arg_types.get_mut(arg_slot_idx) {
                        slot.1 = inferred;
                    }
                }
                XrType::TypedFormula {
                    response,
                    terms,
                    data,
                } => {
                    if matches!(checker.prog.expr(val).kind, HirExprKind::FormulaLit { .. }) {
                        validate_typed_formula_expr(checker, val, &response, &terms, &data);
                        if let Some(slot) = arg_types.get_mut(arg_slot_idx) {
                            slot.1 = XrType::Formula;
                        }
                    } else if let Some(slot) = arg_types.get_mut(arg_slot_idx) {
                        slot.1 = checker.infer_expr(val);
                    }
                }
                _ => {}
            }
        }
    }
}

pub(crate) fn emit_pipe_error(checker: &mut Checker<'_>, range: xr_syntax::TextRange, msg: &str) {
    use xr_diagnostic::{
        Certainty, CompilerPhase, DiagnosticFacts, DiagnosticIr, FactType, ResolutionMode,
        Severity, SymbolKind,
    };
    checker.diagnostics.push(DiagnosticIr::with_fixes(
        "XR0102",
        Severity::Error,
        CompilerPhase::Typecheck,
        checker.document_version,
        msg,
        checker.index.span_for_range(checker.file, range),
        Vec::new(),
        DiagnosticFacts {
            fact_type: FactType::SyntaxGuardViolation,
            symbol_kind: SymbolKind::Special,
            resolution_mode: ResolutionMode::Lexical,
            certainty: Certainty::ProvenClosedProfile,
            expected: None,
            found: None,
            column: None,
            symbol: Some("|>".to_string()),
            detail: Some(msg.to_string()),
        },
        Vec::new(),
    ));
}

pub(crate) fn emit_assign_mismatch(
    checker: &mut Checker<'_>,
    expected: &XrType,
    found: &XrType,
    range: xr_syntax::TextRange,
    symbol: Option<&str>,
) {
    use crate::types::{AssignMismatch, check_assignable};
    use xr_diagnostic::{
        Certainty, CompilerPhase, DiagnosticFacts, DiagnosticIr, FactType, ResolutionMode,
        Severity, SymbolKind,
    };

    let (code, fact_type, msg) = match check_assignable(expected, found) {
        AssignMismatch::Ok => return,
        AssignMismatch::NullableIntoNonNull => (
            "XR0104",
            FactType::NullablePropagation,
            format!(
                "Nullable value '{}' passed where non-null '{}' is required",
                found.display_name(),
                expected.display_name()
            ),
        ),
        AssignMismatch::NaIntoNoNa => (
            "XR0105",
            FactType::NaRefinementLost,
            format!(
                "Value '{}' may contain NA/NaN where '{}' is required",
                found.display_name(),
                expected.display_name()
            ),
        ),
        AssignMismatch::Incompatible => (
            "XR0101",
            FactType::TypeMismatch,
            format!(
                "Type mismatch: expected '{}', found '{}'",
                expected.display_name(),
                found.display_name()
            ),
        ),
    };

    checker.diagnostics.push(DiagnosticIr::with_fixes(
        code,
        Severity::Error,
        CompilerPhase::Typecheck,
        checker.document_version,
        msg,
        checker.index.span_for_range(checker.file, range),
        Vec::new(),
        DiagnosticFacts {
            fact_type,
            symbol_kind: SymbolKind::Local,
            resolution_mode: ResolutionMode::Lexical,
            certainty: Certainty::ProvenClosedProfile,
            expected: Some(expected.display_name()),
            found: Some(found.display_name()),
            column: None,
            symbol: symbol.map(str::to_string),
            detail: None,
        },
        Vec::new(),
    ));
}

pub(crate) fn collect_scoped_param_indices(sig: &FnSig) -> Vec<usize> {
    sig.params
        .iter()
        .enumerate()
        .filter_map(|(i, p)| {
            matches!(p.ty, XrType::Scoped { .. } | XrType::TypedFormula { .. }).then_some(i)
        })
        .collect()
}

pub(crate) fn apply_narrowing(checker: &mut Checker<'_>, var: &str, cond: ExprId) {
    let is_na_check = match &checker.prog.expr(cond).kind {
        HirExprKind::Unary { expr: inner, .. } => is_call_named(checker, *inner, "is.na"),
        _ => is_call_named(checker, cond, "is.na"),
    };
    if let Some(current) = checker.env.get(var).cloned() {
        let narrowed = if is_na_check {
            current.make_no_na()
        } else {
            current.make_non_null()
        };
        checker.env.insert(var.to_string(), narrowed);
    }
}

fn is_call_named(checker: &Checker<'_>, id: ExprId, target: &str) -> bool {
    if let HirExprKind::Call { callee, .. } = &checker.prog.expr(id).kind
        && let HirExprKind::Ident(name) = &checker.prog.expr(*callee).kind
    {
        return name == target;
    }
    false
}

pub(crate) fn check_pipe(checker: &mut Checker<'_>, lhs: ExprId, rhs: ExprId) -> XrType {
    let lhs_ty = checker.infer_expr(lhs);
    let rhs_expr = checker.prog.expr(rhs).clone();
    match &rhs_expr.kind {
        HirExprKind::Call { callee, args, .. } => {
            let mut placeholder_positions = Vec::new();
            for a in args {
                if let Some(val) = a.value {
                    collect_placeholders(checker.prog, val, false, &mut placeholder_positions);
                }
            }
            if placeholder_positions.len() > 1 {
                for (_, range) in placeholder_positions.iter().skip(1) {
                    emit_pipe_error(
                        checker,
                        *range,
                        "Multiple '_' placeholders are not allowed in a single '|>' stage",
                    );
                }
                return XrType::Dynamic;
            }
            if let Some((nested, range)) = placeholder_positions.first()
                && *nested
            {
                emit_pipe_error(
                    checker,
                    *range,
                    "Nested '_' placeholder is not allowed inside '|>' call arguments",
                );
                return XrType::Dynamic;
            }
            check_call(checker, *callee, args, Some(&lhs_ty), rhs_expr.range)
        }
        HirExprKind::ExtractDollar {
            base,
            column,
            col_range,
        } => {
            if matches!(checker.prog.expr(*base).kind, HirExprKind::Placeholder) {
                checker.check_extract_dollar(&lhs_ty, column, *col_range)
            } else {
                checker.infer_expr(rhs)
            }
        }
        _ => checker.infer_expr(rhs),
    }
}

fn collect_placeholders(
    prog: &xr_hir::HirProgram,
    expr_id: ExprId,
    is_nested: bool,
    out: &mut Vec<(bool, TextRange)>,
) {
    let expr = prog.expr(expr_id);
    match &expr.kind {
        HirExprKind::Placeholder => out.push((is_nested, expr.range)),
        HirExprKind::ExtractDollar { base, .. } => {
            collect_placeholders(prog, *base, is_nested, out);
        }
        HirExprKind::Subset { base, args, .. } => {
            collect_placeholders(prog, *base, is_nested, out);
            for a in args {
                collect_placeholders(prog, *a, true, out);
            }
        }
        HirExprKind::Call { callee, args, .. } => {
            collect_placeholders(prog, *callee, true, out);
            for a in args {
                if let Some(v) = a.value {
                    collect_placeholders(prog, v, true, out);
                }
            }
        }
        HirExprKind::Binary { lhs, rhs, .. } | HirExprKind::Pipe { lhs, rhs, .. } => {
            collect_placeholders(prog, *lhs, true, out);
            collect_placeholders(prog, *rhs, true, out);
        }
        _ => {}
    }
}

pub(crate) fn check_call(
    checker: &mut Checker<'_>,
    callee: ExprId,
    args: &[HirCallArg],
    pipe_lhs: Option<&XrType>,
    _call_range: TextRange,
) -> XrType {
    let callee_name = match &checker.prog.expr(callee).kind {
        HirExprKind::Ident(n) => Some(n.clone()),
        HirExprKind::NamespaceRef { symbol, .. } => Some(symbol.clone()),
        _ => None,
    };
    if matches!(callee_name.as_deref(), Some("library" | "require")) {
        return handle_library_call(checker, args);
    }
    let callee_ty = checker.infer_expr(callee);

    // Two-phase data-mask resolution for `lm` / `subset`
    let mut validated_formula_against_df = false;
    let mut saved_mask_env = None;
    if matches!(callee_name.as_deref(), Some("lm" | "glm" | "subset")) {
        let data_ty = resolve_data_arg_type(checker, callee_name.as_deref(), args, pipe_lhs);
        if let Some(XrType::DataFrame(schema)) = data_ty {
            validate_formula_columns_against_schema(checker, args, &schema);
            validated_formula_against_df = true;
            if callee_name.as_deref() == Some("subset") {
                saved_mask_env = Some(checker.env.clone());
                for (col, col_ty) in &schema.fields {
                    checker.env.insert(col.clone(), col_ty.clone());
                }
            }
        }
    }

    let mut arg_types = Vec::new();
    let has_placeholder = args.iter().any(|a| {
        a.value
            .is_some_and(|v| matches!(checker.prog.expr(v).kind, HirExprKind::Placeholder))
    });
    let mut tvars: FxHashMap<String, XrType> = FxHashMap::default();
    let scoped_indices = match &callee_ty {
        XrType::Function(sig) => collect_scoped_param_indices(sig),
        _ => Vec::new(),
    };
    let mut deferred_scoped: Vec<(usize, usize, &HirCallArg)> = Vec::new();

    if let Some(lhs_ty) = pipe_lhs
        && !has_placeholder
    {
        if let XrType::Function(ref sig) = callee_ty
            && let Some(p0) = sig.params.first()
        {
            bind_type_vars_from_arg(&p0.ty, lhs_ty, &mut tvars);
        }
        arg_types.push((None, lhs_ty.clone(), checker.prog.expr(callee).range));
    }
    let dots_idx = match &callee_ty {
        XrType::Function(sig) => sig.params.iter().position(|p| p.is_dots),
        _ => None,
    };
    let param_offset = usize::from(pipe_lhs.is_some() && !has_placeholder);
    for (raw_idx, a) in args.iter().enumerate() {
        let sig_idx = param_offset + raw_idx;
        let matched_param_idx = match &callee_ty {
            XrType::Function(sig) => {
                if let Some(ref name) = a.name {
                    sig.params.iter().position(|p| &p.name == name)
                } else if dots_idx.is_some_and(|d| sig_idx >= d) {
                    dots_idx
                } else {
                    (sig_idx < sig.params.len()).then_some(sig_idx)
                }
            }
            _ => None,
        };
        if let Some(p_idx) = matched_param_idx
            && scoped_indices.contains(&p_idx)
        {
            let arg_slot_idx = arg_types.len();
            deferred_scoped.push((p_idx, arg_slot_idx, a));
            arg_types.push((a.name.clone(), XrType::Dynamic, a.range));
            continue;
        }
        let ty = match a.value {
            Some(v) if matches!(checker.prog.expr(v).kind, HirExprKind::Placeholder) => {
                pipe_lhs.cloned().unwrap_or(XrType::Dynamic)
            }
            Some(v)
                if validated_formula_against_df
                    && matches!(checker.prog.expr(v).kind, HirExprKind::FormulaLit { .. }) =>
            {
                XrType::Formula
            }
            Some(v) => checker.infer_expr(v),
            None => XrType::Dynamic,
        };
        if let XrType::Function(ref sig) = callee_ty {
            let param = if let Some(ref name) = a.name {
                sig.params.iter().find(|p| &p.name == name)
            } else if dots_idx.is_some_and(|d| sig_idx >= d) {
                sig.params.get(dots_idx.expect("dots"))
            } else {
                sig.params.get(sig_idx)
            };
            if let Some(p) = param {
                bind_type_vars_from_arg(&p.ty, &ty, &mut tvars);
            }
        }
        arg_types.push((a.name.clone(), ty, a.range));
    }
    if let Some(saved) = saved_mask_env {
        checker.env = saved;
    }
    if let XrType::Function(ref sig) = callee_ty {
        eval_deferred_contract_args(
            checker,
            sig,
            deferred_scoped,
            &tvars,
            callee_name.as_deref(),
            &mut arg_types,
        );
    }

    if let XrType::Function(sig) = callee_ty {
        for (idx, (arg_name, arg_ty, arg_range)) in arg_types.iter().enumerate() {
            let param = if let Some(name) = arg_name {
                sig.params.iter().find(|p| &p.name == name)
            } else if dots_idx.is_some_and(|d| idx >= d) {
                sig.params.get(dots_idx.expect("dots"))
            } else {
                sig.params.get(idx)
            };
            if let Some(p) = param
                && !p.is_dots
            {
                let resolved_p = resolve_contract_type(&p.ty, &tvars);
                checker.emit_assign_mismatch(
                    &resolved_p,
                    arg_ty,
                    *arg_range,
                    callee_name.as_deref(),
                );
            }
        }
        if let Some(name) = callee_name.as_deref()
            && let Some(inferred) = crate::builtins::infer_builtin_call(
                name,
                &arg_types,
                args,
                checker.prog,
                checker.source,
                pipe_lhs,
            )
        {
            return inferred;
        }
        return resolve_contract_type(&sig.ret, &tvars);
    }
    if let Some(name) = callee_name.as_deref()
        && let Some(inferred) = crate::builtins::infer_builtin_call(
            name,
            &arg_types,
            args,
            checker.prog,
            checker.source,
            pipe_lhs,
        )
    {
        return inferred;
    }
    XrType::Dynamic
}
