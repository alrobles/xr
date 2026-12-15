//! Gradual typechecker (`sound-modulo-dynamic`) emitting `xr.diagnostic.v1`.

use std::sync::OnceLock;

use rustc_hash::FxHashMap;
use xr_diagnostic::{
    CandidateFix, Certainty, CompilerPhase, DiagnosticFacts, DiagnosticIr, FactType,
    FixApplicability, ResolutionMode, Severity, SourceLineIndex, SymbolKind, TextEdit,
    base_manifest,
};
use xr_hir::{
    ExprId, HirCallArg, HirExprKind, HirLitKind, HirProgram, HirStmt, HirTypeExpr, HirUnOp,
    lower_program,
};
use xr_syntax::{RParserOptions, TextRange, parse};

use crate::types::{FnParamSig, FnSig, NaRefinement, RowPresence, RowSchema, XrType};

const TIER0_CORE_DXR: &str = include_str!("../../../stubs/tier0/core.d.xr");

pub(crate) struct Tier0Env {
    pub(crate) aliases: FxHashMap<String, XrType>,
    pub(crate) bindings: FxHashMap<String, XrType>,
}

pub(crate) fn tier0_env() -> &'static Tier0Env {
    static TIER0: OnceLock<Tier0Env> = OnceLock::new();
    TIER0.get_or_init(|| {
        let parsed = parse(TIER0_CORE_DXR, RParserOptions::default());
        let prog = lower_program(&parsed.syntax());
        let mut checker = Checker::new("<tier0>", TIER0_CORE_DXR, 0, &prog);
        checker.check_stmts(&prog.stmts);
        Tier0Env {
            aliases: checker.aliases,
            bindings: checker.env,
        }
    })
}

#[derive(Debug, Clone)]
pub struct CheckedProgram {
    pub diagnostics: Vec<DiagnosticIr>,
    pub bindings: Vec<(String, XrType)>,
}

#[must_use]
pub fn check_program(
    file: &str,
    source: &str,
    document_version: u64,
    prog: &HirProgram,
) -> Vec<DiagnosticIr> {
    check_program_with_bindings(file, source, document_version, prog).diagnostics
}

#[must_use]
pub fn check_program_with_bindings(
    file: &str,
    source: &str,
    document_version: u64,
    prog: &HirProgram,
) -> CheckedProgram {
    let base = tier0_env();
    let mut checker = Checker::new(file, source, document_version, prog);
    checker.aliases = base.aliases.clone();
    checker.env = base.bindings.clone();
    checker.check_stmts(&prog.stmts);
    let mut seen = Vec::new();
    for stmt in &prog.stmts {
        if let HirStmt::Expr(expr_id) = stmt
            && let HirExprKind::Assign { target, .. } = &prog.expr(*expr_id).kind
            && !seen.contains(target)
        {
            seen.push(target.clone());
        }
    }
    let bindings = seen
        .into_iter()
        .filter_map(|name| checker.env.get(&name).cloned().map(|ty| (name, ty)))
        .collect();
    CheckedProgram {
        diagnostics: checker.diagnostics,
        bindings,
    }
}

pub(crate) struct Checker<'a> {
    pub(crate) file: &'a str,
    pub(crate) source: &'a str,
    pub(crate) index: SourceLineIndex<'a>,
    pub(crate) document_version: u64,
    pub(crate) prog: &'a HirProgram,
    pub(crate) aliases: FxHashMap<String, XrType>,
    pub(crate) env: FxHashMap<String, XrType>,
    pub(crate) extra_stubs: FxHashMap<String, Vec<(String, XrType)>>,
    pub(crate) has_dynamic_search_path: bool,
    pub(crate) diagnostics: Vec<DiagnosticIr>,
}

impl<'a> Checker<'a> {
    pub(crate) fn new(
        file: &'a str,
        source: &'a str,
        document_version: u64,
        prog: &'a HirProgram,
    ) -> Self {
        Self {
            file,
            source,
            index: SourceLineIndex::new(source),
            document_version,
            prog,
            aliases: FxHashMap::default(),
            env: FxHashMap::default(),
            extra_stubs: FxHashMap::default(),
            has_dynamic_search_path: false,
            diagnostics: Vec::new(),
        }
    }

    pub(crate) fn check_stmts(&mut self, stmts: &[HirStmt]) {
        for stmt in stmts {
            match stmt {
                HirStmt::TypeDecl { name, ty, .. } => {
                    let resolved = self.resolve_type_expr(ty);
                    self.aliases.insert(name.clone(), resolved);
                }
                HirStmt::Expr(expr_id) => {
                    let _ = self.infer_expr(*expr_id);
                }
            }
        }
    }

    fn resolve_type_expr(&self, ty: &HirTypeExpr) -> XrType {
        match ty {
            HirTypeExpr::Null(_) => XrType::Null,
            HirTypeExpr::Nullable { inner, .. } => {
                XrType::Nullable(Box::new(self.resolve_type_expr(inner)))
            }
            HirTypeExpr::NoNa { inner, .. } => self.resolve_type_expr(inner).make_no_na(),
            HirTypeExpr::DataFrame {
                fields, open_tail, ..
            } => {
                let resolved_fields = fields
                    .iter()
                    .map(|(n, t, _)| (n.clone(), self.resolve_type_expr(t)))
                    .collect();
                XrType::DataFrame(RowSchema {
                    fields: resolved_fields,
                    open_row_var: open_tail.clone(),
                })
            }
            HirTypeExpr::Formula {
                response,
                terms,
                data,
                ..
            } => XrType::TypedFormula {
                response: Box::new(self.resolve_type_expr(response)),
                terms: Box::new(self.resolve_type_expr(terms)),
                data: Box::new(self.resolve_type_expr(data)),
            },
            HirTypeExpr::Scoped { value, data, .. } => XrType::Scoped {
                value: Box::new(self.resolve_type_expr(value)),
                data: Box::new(self.resolve_type_expr(data)),
            },
            HirTypeExpr::Named { name, .. } => match name.as_str() {
                "Numeric" | "Double" => XrType::Numeric(NaRefinement::MayContainNa),
                "Integer" => XrType::Integer(NaRefinement::MayContainNa),
                "Logical" => XrType::Logical(NaRefinement::MayContainNa),
                "Character" => XrType::Character(NaRefinement::MayContainNa),
                "Formula" => XrType::Formula,
                "Dynamic" | "Any" => XrType::Dynamic,
                other => self.aliases.get(other).cloned().unwrap_or_else(|| {
                    if other.len() <= 2 && other.chars().all(|c| c.is_ascii_uppercase()) {
                        XrType::TypeVar(other.to_string())
                    } else {
                        XrType::Dynamic
                    }
                }),
            },
        }
    }

    pub(crate) fn infer_expr(&mut self, expr_id: ExprId) -> XrType {
        let expr = self.prog.expr(expr_id).clone();
        match &expr.kind {
            HirExprKind::Literal(lit) => match lit {
                HirLitKind::Int { is_na } => XrType::Integer(if *is_na {
                    NaRefinement::MayContainNa
                } else {
                    NaRefinement::NoNa
                }),
                HirLitKind::Double { is_na_or_nan } => XrType::Numeric(if *is_na_or_nan {
                    NaRefinement::MayContainNa
                } else {
                    NaRefinement::NoNa
                }),
                HirLitKind::Logical { is_na } => XrType::Logical(if *is_na {
                    NaRefinement::MayContainNa
                } else {
                    NaRefinement::NoNa
                }),
                HirLitKind::Str { is_na } => XrType::Character(if *is_na {
                    NaRefinement::MayContainNa
                } else {
                    NaRefinement::NoNa
                }),
                HirLitKind::Null => XrType::Null,
            },
            HirExprKind::Ident(name) => self.resolve_ident(name, expr.range),
            HirExprKind::Placeholder | HirExprKind::Dynamic => XrType::Dynamic,
            HirExprKind::Assign {
                target,
                target_range,
                ascribed,
                value,
            } => {
                let val_ty = self.infer_expr(*value);
                if let Some(asc) = ascribed {
                    let exp_ty = self.resolve_type_expr(asc);
                    if let XrType::TypedFormula {
                        ref response,
                        ref terms,
                        ref data,
                    } = exp_ty
                    {
                        crate::contracts::validate_typed_formula_expr(
                            self, *value, response, terms, data,
                        );
                    }
                    self.emit_assign_mismatch(&exp_ty, &val_ty, *target_range, Some(target));
                    self.env.insert(target.clone(), exp_ty.clone());
                    exp_ty
                } else {
                    self.env.insert(target.clone(), val_ty.clone());
                    val_ty
                }
            }
            HirExprKind::Function {
                params,
                ret_type,
                body,
            } => {
                let saved = self.env.clone();
                let mut param_sigs = Vec::with_capacity(params.len());
                for p in params {
                    let p_ty =
                        p.ty.as_ref()
                            .map_or(XrType::Dynamic, |t| self.resolve_type_expr(t));
                    if let Some(def_id) = p.default {
                        let def_ty = self.infer_expr(def_id);
                        self.emit_assign_mismatch(&p_ty, &def_ty, p.name_range, Some(&p.name));
                    }
                    self.env.insert(p.name.clone(), p_ty.clone());
                    param_sigs.push(FnParamSig {
                        name: p.name.clone(),
                        ty: p_ty,
                        has_default: p.default.is_some(),
                        is_dots: p.is_dots,
                    });
                }
                let body_ty = self.infer_expr(*body);
                let ret_ty = if let Some(rt) = ret_type {
                    let exp = self.resolve_type_expr(rt);
                    self.emit_assign_mismatch(&exp, &body_ty, self.prog.expr(*body).range, None);
                    exp
                } else {
                    body_ty
                };
                self.env = saved;
                XrType::Function(FnSig {
                    params: param_sigs,
                    ret: Box::new(ret_ty),
                })
            }
            HirExprKind::If {
                cond,
                then_branch,
                else_branch,
            } => {
                let _ = self.infer_expr(*cond);
                let narrowing = self.extract_narrowing(*cond);
                let saved = self.env.clone();

                if let Some((ref var, negate_in_then)) = narrowing
                    && !negate_in_then
                {
                    crate::contracts::apply_narrowing(self, var, *cond);
                }
                let then_ty = self.infer_expr(*then_branch);
                self.env = saved.clone();

                if let Some(eb) = else_branch {
                    if let Some((ref var, negate_in_then)) = narrowing
                        && negate_in_then
                    {
                        crate::contracts::apply_narrowing(self, var, *cond);
                    }
                    let _ = self.infer_expr(*eb);
                    self.env = saved;
                }
                then_ty
            }
            HirExprKind::For {
                var,
                var_type,
                seq,
                body,
            } => {
                let seq_ty = self.infer_expr(*seq);
                let saved = self.env.clone();
                let elem_ty = var_type
                    .as_ref()
                    .map_or(seq_ty, |t| self.resolve_type_expr(t));
                self.env.insert(var.clone(), elem_ty);
                let _ = self.infer_expr(*body);
                self.env = saved;
                XrType::Null
            }
            HirExprKind::Unary { op, expr: inner } => {
                let inner_ty = self.infer_expr(*inner);
                match op {
                    HirUnOp::Not => XrType::Logical(if inner_ty.requires_no_na() {
                        NaRefinement::NoNa
                    } else {
                        NaRefinement::MayContainNa
                    }),
                    HirUnOp::Tilde => XrType::Formula,
                    _ => inner_ty,
                }
            }
            HirExprKind::Binary { op, lhs, rhs } => {
                let lty = self.infer_expr(*lhs);
                let rty = self.infer_expr(*rhs);
                crate::builtins::infer_binary_type(*op, &lty, &rty)
            }
            HirExprKind::Subset {
                base,
                double_bracket,
                args,
            } => {
                let base_ty = self.infer_expr(*base);
                for a in args {
                    let _ = self.infer_expr(*a);
                }
                crate::pkg_env::infer_subset_result(
                    self.prog,
                    self.source,
                    &base_ty,
                    *double_bracket,
                    args,
                )
            }
            HirExprKind::FormulaLit { .. } => XrType::Formula,
            HirExprKind::NamespaceRef { package, symbol } => self
                .extra_stubs
                .get(package)
                .and_then(|stubs| stubs.iter().find(|(s, _)| s == symbol))
                .map(|(_, ty)| ty.clone())
                .or_else(|| crate::cran_stubs::lookup_package_symbol(package, symbol))
                .unwrap_or(XrType::Dynamic),
            HirExprKind::AssignColumn {
                base,
                column,
                value,
                ..
            } => {
                let rhs_ty = self.infer_expr(*value);
                if let HirExprKind::Ident(df_name) = &self.prog.expr(*base).kind
                    && let Some(XrType::DataFrame(mut schema)) = self.env.get(df_name).cloned()
                {
                    if let Some((_, existing)) = schema.fields.iter_mut().find(|(c, _)| c == column)
                    {
                        *existing = rhs_ty.clone();
                    } else {
                        schema.fields.push((column.clone(), rhs_ty.clone()));
                    }
                    self.env.insert(df_name.clone(), XrType::DataFrame(schema));
                }
                rhs_ty
            }
            HirExprKind::ExtractDollar {
                base,
                column,
                col_range,
            } => {
                let base_ty = self.infer_expr(*base);
                self.check_extract_dollar(&base_ty, column, *col_range)
            }
            HirExprKind::Pipe { lhs, rhs, .. } => self.check_pipe(*lhs, *rhs),
            HirExprKind::Call { callee, args, .. } => {
                self.check_call(*callee, args, None, expr.range)
            }
            HirExprKind::Block(stmts) => {
                let mut last = XrType::Null;
                for s in stmts {
                    match s {
                        HirStmt::TypeDecl { name, ty, .. } => {
                            let resolved = self.resolve_type_expr(ty);
                            self.aliases.insert(name.clone(), resolved);
                        }
                        HirStmt::Expr(id) => last = self.infer_expr(*id),
                    }
                }
                last
            }
        }
    }

    fn resolve_ident(&mut self, name: &str, range: TextRange) -> XrType {
        if let Some(ty) = self.env.get(name) {
            return ty.clone();
        }
        let entries = base_manifest().lookup_symbol(name);
        if !entries.is_empty() {
            return XrType::Dynamic;
        }
        if self.has_dynamic_search_path {
            return XrType::Dynamic;
        }
        self.diagnostics.push(DiagnosticIr::with_fixes(
            "XR0301",
            Severity::Warning,
            CompilerPhase::Typecheck,
            self.document_version,
            format!("Symbol '{name}' not found in lexical scope or base R manifest"),
            self.index.span_for_range(self.file, range),
            Vec::new(),
            DiagnosticFacts {
                fact_type: FactType::SearchPathFallback,
                symbol_kind: SymbolKind::Unknown,
                resolution_mode: ResolutionMode::DynamicFallback,
                certainty: Certainty::PossibleDynamicSearchPath,
                expected: None,
                found: None,
                column: None,
                symbol: Some(name.to_string()),
                detail: Some(
                    "May resolve dynamically from an attached package at runtime".to_string(),
                ),
            },
            Vec::new(),
        ));
        XrType::Dynamic
    }

    pub(crate) fn check_extract_dollar(
        &mut self,
        base_ty: &XrType,
        column: &str,
        col_range: TextRange,
    ) -> XrType {
        let XrType::DataFrame(schema) = base_ty else {
            return XrType::Dynamic;
        };
        match schema.lookup(column) {
            RowPresence::Present(ty) => ty.clone(),
            RowPresence::UnknownInOpenRow => XrType::Dynamic,
            RowPresence::Absent => {
                let span = self.index.span_for_range(self.file, col_range);
                let fixes = schema
                    .closest_column(column)
                    .map(|suggestion| {
                        vec![CandidateFix {
                            title: format!("Replace absent column '{column}' with '{suggestion}'"),
                            applicability: FixApplicability::MachineApplicable,
                            preserves_comments: true,
                            edits: vec![TextEdit {
                                span: span.clone(),
                                replacement: suggestion.to_string(),
                            }],
                        }]
                    })
                    .unwrap_or_default();

                self.diagnostics.push(DiagnosticIr::with_fixes(
                    "XR0201",
                    Severity::Error,
                    CompilerPhase::Typecheck,
                    self.document_version,
                    format!("Column '{column}' is absent in closed DataFrame schema"),
                    span,
                    Vec::new(),
                    DiagnosticFacts {
                        fact_type: FactType::MissingColumn,
                        symbol_kind: SymbolKind::Local,
                        resolution_mode: ResolutionMode::Lexical,
                        certainty: Certainty::ProvenClosedProfile,
                        expected: Some(base_ty.display_name()),
                        found: Some(column.to_string()),
                        column: Some(column.to_string()),
                        symbol: None,
                        detail: None,
                    },
                    fixes,
                ));
                XrType::Dynamic
            }
        }
    }

    fn check_pipe(&mut self, lhs: ExprId, rhs: ExprId) -> XrType {
        let lhs_ty = self.infer_expr(lhs);
        let rhs_expr = self.prog.expr(rhs).clone();
        match &rhs_expr.kind {
            HirExprKind::Call { callee, args, .. } => {
                let mut placeholder_positions = Vec::new();
                for a in args {
                    if let Some(val) = a.value {
                        self.collect_placeholders(val, false, &mut placeholder_positions);
                    }
                }
                if placeholder_positions.len() > 1 {
                    for (_, range) in placeholder_positions.iter().skip(1) {
                        self.emit_pipe_error(
                            *range,
                            "Multiple '_' placeholders are not allowed in a single '|>' stage",
                        );
                    }
                    return XrType::Dynamic;
                }
                if let Some((nested, range)) = placeholder_positions.first()
                    && *nested
                {
                    self.emit_pipe_error(
                        *range,
                        "Nested '_' placeholder is not allowed inside '|>' call arguments",
                    );
                    return XrType::Dynamic;
                }
                self.check_call(*callee, args, Some(&lhs_ty), rhs_expr.range)
            }
            HirExprKind::ExtractDollar {
                base,
                column,
                col_range,
            } => {
                if matches!(self.prog.expr(*base).kind, HirExprKind::Placeholder) {
                    self.check_extract_dollar(&lhs_ty, column, *col_range)
                } else {
                    self.infer_expr(rhs)
                }
            }
            _ => self.infer_expr(rhs),
        }
    }

    fn collect_placeholders(
        &self,
        expr_id: ExprId,
        is_nested: bool,
        out: &mut Vec<(bool, TextRange)>,
    ) {
        let expr = self.prog.expr(expr_id);
        match &expr.kind {
            HirExprKind::Placeholder => out.push((is_nested, expr.range)),
            HirExprKind::ExtractDollar { base, .. } => {
                self.collect_placeholders(*base, is_nested, out);
            }
            HirExprKind::Subset { base, args, .. } => {
                self.collect_placeholders(*base, is_nested, out);
                for a in args {
                    self.collect_placeholders(*a, true, out);
                }
            }
            HirExprKind::Call { callee, args, .. } => {
                self.collect_placeholders(*callee, true, out);
                for a in args {
                    if let Some(v) = a.value {
                        self.collect_placeholders(v, true, out);
                    }
                }
            }
            HirExprKind::Binary { lhs, rhs, .. } | HirExprKind::Pipe { lhs, rhs, .. } => {
                self.collect_placeholders(*lhs, true, out);
                self.collect_placeholders(*rhs, true, out);
            }
            _ => {}
        }
    }

    fn emit_pipe_error(&mut self, range: TextRange, msg: &str) {
        crate::contracts::emit_pipe_error(self, range, msg);
    }

    fn check_call(
        &mut self,
        callee: ExprId,
        args: &[HirCallArg],
        pipe_lhs: Option<&XrType>,
        _call_range: TextRange,
    ) -> XrType {
        let callee_name = match &self.prog.expr(callee).kind {
            HirExprKind::Ident(n) => Some(n.clone()),
            HirExprKind::NamespaceRef { symbol, .. } => Some(symbol.clone()),
            _ => None,
        };
        if matches!(callee_name.as_deref(), Some("library" | "require")) {
            return crate::contracts::handle_library_call(self, args);
        }
        let callee_ty = self.infer_expr(callee);

        // Two-phase data-mask resolution for `lm` / `subset`
        let mut validated_formula_against_df = false;
        let mut saved_mask_env = None;
        if matches!(callee_name.as_deref(), Some("lm" | "subset")) {
            let data_ty = crate::contracts::resolve_data_arg_type(
                self,
                callee_name.as_deref(),
                args,
                pipe_lhs,
            );
            if let Some(XrType::DataFrame(schema)) = data_ty {
                crate::contracts::validate_formula_columns_against_schema(self, args, &schema);
                validated_formula_against_df = true;
                if callee_name.as_deref() == Some("subset") {
                    saved_mask_env = Some(self.env.clone());
                    for (col, col_ty) in &schema.fields {
                        self.env.insert(col.clone(), col_ty.clone());
                    }
                }
            }
        }

        let mut arg_types = Vec::new();
        let has_placeholder = args.iter().any(|a| {
            a.value
                .is_some_and(|v| matches!(self.prog.expr(v).kind, HirExprKind::Placeholder))
        });
        let mut tvars: FxHashMap<String, XrType> = FxHashMap::default();
        let scoped_indices = match &callee_ty {
            XrType::Function(sig) => crate::contracts::collect_scoped_param_indices(sig),
            _ => Vec::new(),
        };
        let mut deferred_scoped: Vec<(usize, usize, &HirCallArg)> = Vec::new();

        if let Some(lhs_ty) = pipe_lhs
            && !has_placeholder
        {
            if let XrType::Function(ref sig) = callee_ty
                && let Some(p0) = sig.params.first()
            {
                crate::contracts::bind_type_vars_from_arg(&p0.ty, lhs_ty, &mut tvars);
            }
            arg_types.push((None, lhs_ty.clone(), self.prog.expr(callee).range));
        }
        let param_offset = usize::from(pipe_lhs.is_some() && !has_placeholder);
        for (raw_idx, a) in args.iter().enumerate() {
            let sig_idx = param_offset + raw_idx;
            let matched_param_idx = match &callee_ty {
                XrType::Function(sig) => {
                    if let Some(ref name) = a.name {
                        sig.params.iter().position(|p| &p.name == name)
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
                Some(v) if matches!(self.prog.expr(v).kind, HirExprKind::Placeholder) => {
                    pipe_lhs.cloned().unwrap_or(XrType::Dynamic)
                }
                Some(v)
                    if validated_formula_against_df
                        && matches!(self.prog.expr(v).kind, HirExprKind::FormulaLit { .. }) =>
                {
                    XrType::Formula
                }
                Some(v) => self.infer_expr(v),
                None => XrType::Dynamic,
            };
            if let XrType::Function(ref sig) = callee_ty {
                let param = if let Some(ref name) = a.name {
                    sig.params.iter().find(|p| &p.name == name)
                } else {
                    sig.params.get(sig_idx)
                };
                if let Some(p) = param {
                    crate::contracts::bind_type_vars_from_arg(&p.ty, &ty, &mut tvars);
                }
            }
            arg_types.push((a.name.clone(), ty, a.range));
        }
        if let Some(saved) = saved_mask_env {
            self.env = saved;
        }
        if let XrType::Function(ref sig) = callee_ty {
            crate::contracts::eval_deferred_contract_args(
                self,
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
                } else {
                    sig.params.get(idx)
                };
                if let Some(p) = param
                    && !p.is_dots
                {
                    let resolved_p = crate::contracts::resolve_contract_type(&p.ty, &tvars);
                    self.emit_assign_mismatch(
                        &resolved_p,
                        arg_ty,
                        *arg_range,
                        callee_name.as_deref(),
                    );
                }
            }
            if let Some(name) = callee_name.as_deref()
                && let Some(inferred) =
                    crate::builtins::infer_builtin_call(name, &arg_types, args, self.prog, pipe_lhs)
            {
                return inferred;
            }
            return crate::contracts::resolve_contract_type(&sig.ret, &tvars);
        }
        if let Some(name) = callee_name.as_deref()
            && let Some(inferred) =
                crate::builtins::infer_builtin_call(name, &arg_types, args, self.prog, pipe_lhs)
        {
            return inferred;
        }
        XrType::Dynamic
    }

    fn extract_narrowing(&self, cond: ExprId) -> Option<(String, bool)> {
        let expr = self.prog.expr(cond);
        match &expr.kind {
            HirExprKind::Unary {
                op: HirUnOp::Not,
                expr: inner,
            } => self.match_is_null_or_na(*inner).map(|v| (v, false)),
            HirExprKind::Call { .. } => self.match_is_null_or_na(cond).map(|v| (v, true)),
            _ => None,
        }
    }

    fn match_is_null_or_na(&self, call_id: ExprId) -> Option<String> {
        let HirExprKind::Call { callee, args, .. } = &self.prog.expr(call_id).kind else {
            return None;
        };
        let HirExprKind::Ident(fname) = &self.prog.expr(*callee).kind else {
            return None;
        };
        if !matches!(fname.as_str(), "is.null" | "is.na") {
            return None;
        }
        let arg = args.first()?.value?;
        if let HirExprKind::Ident(var) = &self.prog.expr(arg).kind {
            return Some(var.clone());
        }
        None
    }

    pub(crate) fn emit_assign_mismatch(
        &mut self,
        expected: &XrType,
        found: &XrType,
        range: TextRange,
        symbol: Option<&str>,
    ) {
        crate::contracts::emit_assign_mismatch(self, expected, found, range, symbol);
    }
}
