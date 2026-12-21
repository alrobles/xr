//! Control-flow narrowing, loop widening, and return-path helpers for `Checker`.

use xr_hir::{ExprId, HirBinOp, HirExprKind, HirProgram, HirStmt, HirUnOp};
use xr_syntax::TextRange;

use crate::checker::Checker;
use crate::types::XrType;

impl<'a> Checker<'a> {
    pub(crate) fn extract_narrowing(&self, cond: ExprId) -> Option<(String, bool)> {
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

    pub(crate) fn match_is_null_or_na(&self, call_id: ExprId) -> Option<String> {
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

    pub(crate) fn check_loop_with_widening(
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

    pub(crate) fn ends_with_return(prog: &HirProgram, expr_id: ExprId) -> bool {
        match &prog.expr(expr_id).kind {
            HirExprKind::Return(_) => true,
            HirExprKind::Block(stmts) => stmts.last().is_some_and(
                |s| matches!(s, HirStmt::Expr(id) if Self::ends_with_return(prog, *id)),
            ),
            _ => false,
        }
    }

    pub(crate) fn match_malformed_local_bind_lhs(&self, lhs: ExprId) -> Option<String> {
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
