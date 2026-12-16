//! Gradual typechecker (`sound-modulo-dynamic`) emitting `xr.diagnostic.v1`.

use std::sync::OnceLock;

use rustc_hash::FxHashMap;
use xr_diagnostic::{
    CandidateFix, Certainty, CompilerPhase, DiagnosticFacts, DiagnosticIr, FactType,
    FixApplicability, ResolutionMode, Severity, SourceLineIndex, SymbolKind, TextEdit,
    base_manifest,
};
use xr_hir::{
    ExprId, HirBinOp, HirExprKind, HirLitKind, HirProgram, HirStmt, HirTypeExpr, HirUnOp,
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
        crate::native_check::validate_native_program(&mut checker);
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
    crate::native_check::validate_native_program(&mut checker);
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
    pub(crate) binding_states: FxHashMap<String, crate::lattice::BindingState>,
    pub(crate) ascribed_vars: FxHashMap<String, XrType>,
    pub(crate) type_params_in_scope: Vec<String>,
    pub(crate) current_fn_ret: Option<XrType>,
    pub(crate) collected_returns: Vec<XrType>,
    pub(crate) loop_depth: usize,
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
            binding_states: FxHashMap::default(),
            ascribed_vars: FxHashMap::default(),
            type_params_in_scope: Vec::new(),
            current_fn_ret: None,
            collected_returns: Vec::new(),
            loop_depth: 0,
            extra_stubs: FxHashMap::default(),
            has_dynamic_search_path: false,
            diagnostics: Vec::new(),
        }
    }

    pub(crate) fn check_stmts(&mut self, stmts: &[HirStmt]) {
        for stmt in stmts {
            match stmt {
                HirStmt::TypeDecl {
                    name, params, ty, ..
                } => {
                    self.type_params_in_scope = params.clone();
                    let resolved = self.resolve_type_expr(ty);
                    self.type_params_in_scope.clear();
                    self.aliases.insert(name.clone(), resolved);
                }
                HirStmt::Expr(expr_id) => {
                    let _ = self.infer_expr(*expr_id);
                }
            }
        }
    }

    pub(crate) fn resolve_type_expr(&mut self, ty: &HirTypeExpr) -> XrType {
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
            HirTypeExpr::Named { name, args, range } => match name.as_str() {
                "Numeric" | "Double" => XrType::Numeric(NaRefinement::MayContainNa),
                "Integer" => XrType::Integer(NaRefinement::MayContainNa),
                "Logical" => XrType::Logical(NaRefinement::MayContainNa),
                "Character" => XrType::Character(NaRefinement::MayContainNa),
                "Formula" => XrType::Formula,
                "Matrix" => XrType::Matrix(Box::new(
                    args.first()
                        .map_or(XrType::Dynamic, |a| self.resolve_type_expr(a)),
                )),
                "Vector" => args
                    .first()
                    .map_or(XrType::Dynamic, |a| self.resolve_type_expr(a)),
                "DataFrame" => XrType::DataFrame(RowSchema {
                    fields: Vec::new(),
                    open_row_var: Some(None),
                }),
                "Null" | "NULL" => XrType::Null,
                "Dynamic" | "Any" | "List" | "Function" | "Environment" | "Raw" | "Complex" => {
                    XrType::Dynamic
                }
                other => {
                    if let Some(aliased) = self.aliases.get(other) {
                        aliased.clone()
                    } else if self.type_params_in_scope.iter().any(|p| p == other)
                        || (other.len() == 1 && other.chars().all(|c| c.is_ascii_uppercase()))
                    {
                        XrType::TypeVar(other.to_string())
                    } else {
                        crate::lattice::emit_unknown_type_diag(
                            self.file,
                            &self.index,
                            self.document_version,
                            other,
                            *range,
                            &self.aliases,
                            &mut self.diagnostics,
                        );
                        XrType::Dynamic
                    }
                }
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
                    self.ascribed_vars.insert(target.clone(), exp_ty.clone());
                    self.env.insert(target.clone(), exp_ty.clone());
                    self.binding_states
                        .insert(target.clone(), crate::lattice::BindingState::Defined);
                    exp_ty
                } else if let Some(locked_ty) = self.ascribed_vars.get(target).cloned() {
                    self.emit_assign_mismatch(&locked_ty, &val_ty, *target_range, Some(target));
                    self.env.insert(target.clone(), locked_ty.clone());
                    self.binding_states
                        .insert(target.clone(), crate::lattice::BindingState::Defined);
                    locked_ty
                } else {
                    self.env.insert(target.clone(), val_ty.clone());
                    self.binding_states
                        .insert(target.clone(), crate::lattice::BindingState::Defined);
                    val_ty
                }
            }
            HirExprKind::SuperAssign {
                target,
                target_range,
                value,
            } => {
                let val_ty = self.infer_expr(*value);
                if let Some(locked_ty) = self.ascribed_vars.get(target).cloned() {
                    self.emit_assign_mismatch(&locked_ty, &val_ty, *target_range, Some(target));
                    self.env.insert(target.clone(), locked_ty.clone());
                    locked_ty
                } else {
                    let joined = match self.env.get(target) {
                        Some(prev) => crate::lattice::lub(prev, &val_ty),
                        None => val_ty.clone(),
                    };
                    self.env.insert(target.clone(), joined);
                    val_ty
                }
            }
            HirExprKind::Function {
                params,
                ret_type,
                body,
            } => {
                let saved_env = self.env.clone();
                let saved_states = self.binding_states.clone();
                let saved_ascribed = self.ascribed_vars.clone();
                let saved_ret = self.current_fn_ret.take();
                let saved_collected = std::mem::take(&mut self.collected_returns);

                let exp_ret = ret_type.as_ref().map(|rt| self.resolve_type_expr(rt));
                self.current_fn_ret = exp_ret.clone();

                let mut param_sigs = Vec::with_capacity(params.len());
                for p in params {
                    let p_ty =
                        p.ty.as_ref()
                            .map_or(XrType::Dynamic, |t| self.resolve_type_expr(t));
                    if let Some(def_id) = p.default {
                        let def_ty = self.infer_expr(def_id);
                        self.emit_assign_mismatch(&p_ty, &def_ty, p.name_range, Some(&p.name));
                    }
                    if p.ty.is_some() {
                        self.ascribed_vars.insert(p.name.clone(), p_ty.clone());
                    }
                    self.env.insert(p.name.clone(), p_ty.clone());
                    self.binding_states
                        .insert(p.name.clone(), crate::lattice::BindingState::Defined);
                    param_sigs.push(FnParamSig {
                        name: p.name.clone(),
                        ty: p_ty,
                        has_default: p.default.is_some(),
                        is_dots: p.is_dots,
                    });
                }
                let body_ty = self.infer_expr(*body);
                let tail_is_return = Self::ends_with_return(self.prog, *body);
                let ret_ty = if let Some(exp) = exp_ret {
                    if !tail_is_return {
                        self.emit_assign_mismatch(
                            &exp,
                            &body_ty,
                            self.prog.expr(*body).range,
                            None,
                        );
                    }
                    exp
                } else {
                    let mut acc = body_ty;
                    for rty in &self.collected_returns {
                        acc = crate::lattice::lub(&acc, rty);
                    }
                    acc
                };
                self.env = saved_env;
                self.binding_states = saved_states;
                self.ascribed_vars = saved_ascribed;
                self.current_fn_ret = saved_ret;
                self.collected_returns = saved_collected;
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
                let saved_states = self.binding_states.clone();

                if let Some((ref var, negate_in_then)) = narrowing
                    && !negate_in_then
                {
                    crate::contracts::apply_narrowing(self, var, *cond);
                }
                let then_ty = self.infer_expr(*then_branch);
                let then_env = self.env.clone();
                let then_states = self.binding_states.clone();
                self.env = saved.clone();
                self.binding_states = saved_states.clone();

                if let Some(eb) = else_branch {
                    if let Some((ref var, negate_in_then)) = narrowing
                        && negate_in_then
                    {
                        crate::contracts::apply_narrowing(self, var, *cond);
                    }
                    let else_ty = self.infer_expr(*eb);
                    let else_env = self.env.clone();
                    let else_states = self.binding_states.clone();
                    self.env = crate::lattice::join_if_envs(
                        &saved,
                        &then_env,
                        Some(&else_env),
                        &self.ascribed_vars,
                    );
                    self.binding_states = crate::lattice::join_binding_states(
                        &saved,
                        &saved_states,
                        &then_env,
                        &then_states,
                        Some((&else_env, &else_states)),
                    );
                    crate::lattice::lub(&then_ty, &else_ty)
                } else {
                    self.env =
                        crate::lattice::join_if_envs(&saved, &then_env, None, &self.ascribed_vars);
                    self.binding_states = crate::lattice::join_binding_states(
                        &saved,
                        &saved_states,
                        &then_env,
                        &then_states,
                        None,
                    );
                    crate::lattice::lub(&then_ty, &XrType::Null)
                }
            }
            HirExprKind::For {
                var,
                var_type,
                seq,
                body,
            } => {
                let seq_ty = self.infer_expr(*seq);
                let elem_ty = var_type.as_ref().map_or_else(
                    || match seq_ty {
                        XrType::DataFrame(_) => XrType::Dynamic,
                        other => other,
                    },
                    |t| self.resolve_type_expr(t),
                );
                self.check_loop_with_widening(Some((var.clone(), elem_ty)), None, *body);
                XrType::Null
            }
            HirExprKind::While { cond, body } => {
                self.check_loop_with_widening(None, Some(*cond), *body);
                XrType::Null
            }
            HirExprKind::Repeat { body } => {
                self.check_loop_with_widening(None, None, *body);
                XrType::Null
            }
            HirExprKind::Break | HirExprKind::Next => XrType::Null,
            HirExprKind::Return(opt_val) => {
                let rty = opt_val.map_or(XrType::Null, |v| self.infer_expr(v));
                if let Some(exp) = self.current_fn_ret.clone() {
                    self.emit_assign_mismatch(&exp, &rty, expr.range, Some("return"));
                }
                self.collected_returns.push(rty.clone());
                rty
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
                if *op == HirBinOp::Other
                    && let Some(var_name) = self.match_malformed_local_bind_lhs(*lhs)
                {
                    let _ = self.infer_expr(*rhs);
                    self.env.entry(var_name).or_insert(XrType::Dynamic);
                    return XrType::Dynamic;
                }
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
            HirExprKind::Pipe { lhs, rhs, .. } => crate::contracts::check_pipe(self, *lhs, *rhs),
            HirExprKind::Call { callee, args, .. } => {
                crate::contracts::check_call(self, *callee, args, None, expr.range)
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
        if let Some(ty) = self.env.get(name).cloned() {
            if self.binding_states.get(name) == Some(&crate::lattice::BindingState::MaybeUndefined)
            {
                self.diagnostics.push(DiagnosticIr::with_fixes(
                    "XR0307",
                    Severity::Warning,
                    CompilerPhase::Typecheck,
                    self.document_version,
                    format!(
                        "Symbol '{name}': variable may be uninitialized on some control-flow paths"
                    ),
                    self.index.span_for_range(self.file, range),
                    Vec::new(),
                    DiagnosticFacts {
                        fact_type: FactType::SearchPathFallback,
                        symbol_kind: SymbolKind::Local,
                        resolution_mode: ResolutionMode::Lexical,
                        certainty: Certainty::PossibleDynamicSearchPath,
                        expected: None,
                        found: None,
                        column: None,
                        symbol: Some(name.to_string()),
                        detail: Some(
                            "variable may be uninitialized on some control-flow paths".to_string(),
                        ),
                    },
                    Vec::new(),
                ));
            }
            return ty;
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
            Severity::Error,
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

    fn check_loop_with_widening(
        &mut self,
        pre_bind: Option<(String, XrType)>,
        cond: Option<ExprId>,
        body: ExprId,
    ) {
        let before = self.env.clone();
        let before_states = self.binding_states.clone();
        let is_repeat = pre_bind.is_none() && cond.is_none();
        if self.loop_depth < 2 {
            self.loop_depth += 1;
            let diag_len = self.diagnostics.len();
            if let Some((ref v, ref ty)) = pre_bind {
                self.env.insert(v.clone(), ty.clone());
                self.binding_states
                    .insert(v.clone(), crate::lattice::BindingState::Defined);
            }
            if let Some(c) = cond {
                let _ = self.infer_expr(c);
            }
            let _ = self.infer_expr(body);
            let after1 = self.env.clone();
            let after1_states = self.binding_states.clone();
            self.diagnostics.truncate(diag_len);
            let widened = crate::lattice::join_if_envs(&before, &after1, None, &self.ascribed_vars);
            let widened_states = if is_repeat {
                after1_states.clone()
            } else {
                crate::lattice::join_binding_states(
                    &before,
                    &before_states,
                    &after1,
                    &after1_states,
                    None,
                )
            };
            self.env = widened.clone();
            self.binding_states = widened_states.clone();
            if let Some((ref v, ref ty)) = pre_bind {
                self.env.insert(v.clone(), ty.clone());
                self.binding_states
                    .insert(v.clone(), crate::lattice::BindingState::Defined);
            }
            if let Some(c) = cond {
                let _ = self.infer_expr(c);
            }
            let _ = self.infer_expr(body);
            let after2 = self.env.clone();
            let after2_states = self.binding_states.clone();
            self.loop_depth -= 1;
            self.env = crate::lattice::join_if_envs(&widened, &after2, None, &self.ascribed_vars);
            self.binding_states = if is_repeat {
                after2_states
            } else {
                crate::lattice::join_binding_states(
                    &before,
                    &before_states,
                    &after2,
                    &after2_states,
                    None,
                )
            };
        } else {
            if let Some((ref v, ref ty)) = pre_bind {
                self.env.insert(v.clone(), ty.clone());
                self.binding_states
                    .insert(v.clone(), crate::lattice::BindingState::Defined);
            }
            if let Some(c) = cond {
                let _ = self.infer_expr(c);
            }
            let _ = self.infer_expr(body);
            let after = self.env.clone();
            let after_states = self.binding_states.clone();
            self.env = crate::lattice::join_if_envs(&before, &after, None, &self.ascribed_vars);
            self.binding_states = if is_repeat {
                after_states
            } else {
                crate::lattice::join_binding_states(
                    &before,
                    &before_states,
                    &after,
                    &after_states,
                    None,
                )
            };
        }
    }

    fn ends_with_return(prog: &HirProgram, expr_id: ExprId) -> bool {
        match &prog.expr(expr_id).kind {
            HirExprKind::Return(_) => true,
            HirExprKind::Block(stmts) => stmts.last().is_some_and(
                |s| matches!(s, HirStmt::Expr(id) if Self::ends_with_return(prog, *id)),
            ),
            _ => false,
        }
    }

    fn match_malformed_local_bind_lhs(&self, lhs: ExprId) -> Option<String> {
        let HirExprKind::Binary {
            op: HirBinOp::Seq,
            lhs: id_l,
            rhs: id_r,
        } = &self.prog.expr(lhs).kind
        else {
            return None;
        };
        let HirExprKind::Ident(var_name) = &self.prog.expr(*id_l).kind else {
            return None;
        };
        let ty_ident = match &self.prog.expr(*id_r).kind {
            HirExprKind::Ident(t) => Some(t.as_str()),
            _ => None,
        }?;
        crate::lattice::is_probable_type_ident(ty_ident, &self.aliases).then(|| var_name.clone())
    }
}
