//! Sub-microsecond `ContractEnv` + `DimUf` solver emitting `KernelProofCert`.

use std::collections::{BTreeMap, BTreeSet};

use crate::contracts_ir::{
    ContractAtom, FnContracts, GuardSchedule, KernelProofCert, ReductionKind, ScheduledGuard,
};
use crate::hir::{ExprId, HirBinOp, HirExprKind, HirProgram, HirStmt, HirTypeExpr};

pub struct DimUf {
    parent: Vec<u16>,
    names: BTreeMap<String, u16>,
}

impl DimUf {
    pub(crate) fn new() -> Self {
        Self {
            parent: Vec::new(),
            names: BTreeMap::new(),
        }
    }

    fn node(&mut self, var: &str) -> u16 {
        if let Some(&id) = self.names.get(var) {
            return id;
        }
        let id = u16::try_from(self.parent.len()).unwrap_or(u16::MAX);
        self.parent.push(id);
        self.names.insert(var.to_string(), id);
        id
    }

    fn find(&mut self, mut x: u16) -> u16 {
        while self.parent[x as usize] != x {
            let p = self.parent[x as usize];
            self.parent[x as usize] = self.parent[p as usize];
            x = self.parent[x as usize];
        }
        x
    }

    pub(crate) fn union(&mut self, a: &str, b: &str) {
        let na = self.node(a);
        let nb = self.node(b);
        let ra = self.find(na);
        let rb = self.find(nb);
        if ra != rb {
            self.parent[rb as usize] = ra;
        }
    }

    pub(crate) fn same(&mut self, a: &str, b: &str) -> bool {
        let (Some(&na), Some(&nb)) = (self.names.get(a), self.names.get(b)) else {
            return false;
        };
        self.find(na) == self.find(nb)
    }

    pub(crate) fn detach(&mut self, var: &str) {
        let id = u16::try_from(self.parent.len()).unwrap_or(u16::MAX);
        self.parent.push(id);
        self.names.insert(var.to_string(), id);
    }

    pub(crate) fn clone_without(&self, excluded: &BTreeSet<String>) -> Self {
        let mut cloned = Self {
            parent: self.parent.clone(),
            names: self.names.clone(),
        };
        for ex in excluded {
            cloned.detach(ex);
        }
        cloned
    }
}

#[derive(Default, Clone)]
struct VarFacts {
    is_int: bool,
    finite: bool,
    no_na: bool,
    elem_range_len_of: Option<String>,
}

/// Solves contracts and loop invariants for a `@native` function in `< 1 µs/fn`.
#[must_use]
pub fn certify_native_kernel(prog: &HirProgram, fn_id: ExprId) -> KernelProofCert {
    let contracts = prog.contracts_of(fn_id).cloned().unwrap_or_default();
    let mut cert = KernelProofCert {
        fp_mode: contracts.fp_mode,
        leading_stopifnot_stmts: contracts.leading_stopifnot_count,
        ..Default::default()
    };

    let HirExprKind::Function { params, body, .. } = &prog.expr(fn_id).kind else {
        return cert;
    };

    let mut uf = DimUf::new();
    let mut facts: BTreeMap<String, VarFacts> = BTreeMap::new();
    let mut len_scalars: BTreeMap<String, String> = BTreeMap::new();
    let mut all_vec_params = BTreeSet::new();

    for p in params {
        let mut vf = VarFacts::default();
        if let Some(ref ty) = p.ty {
            apply_type_facts(ty, &mut vf);
        }
        facts.insert(p.name.clone(), vf);
    }

    apply_contract_atoms(&contracts, &mut uf, &mut facts, &mut cert);

    let stmts = match &prog.expr(*body).kind {
        HirExprKind::Block(s) => s.as_slice(),
        _ => &[],
    };

    let mut first_vec_param: Option<String> = None;
    for stmt in stmts.iter().skip(contracts.leading_stopifnot_count) {
        let HirStmt::Expr(eid) = stmt else {
            continue;
        };
        collect_all_vec_uses(prog, *eid, &mut all_vec_params);
        match &prog.expr(*eid).kind {
            HirExprKind::Assign { target, value, .. } => {
                uf.detach(target);
                if let Some(src_vec) = match_length_call(prog, *value) {
                    len_scalars.insert(target.clone(), src_vec.clone());
                    if first_vec_param.is_none() {
                        first_vec_param = Some(src_vec);
                    }
                } else if let Some(len_arg) = match_numeric_alloc(prog, *value) {
                    if let Some(src_vec) = len_scalars.get(&len_arg).cloned() {
                        uf.union(target, &src_vec);
                    } else if let Some(src_vec) =
                        match_length_call(prog, len_arg_expr(prog, *value))
                    {
                        uf.union(target, &src_vec);
                    }
                } else {
                    facts.insert(target.clone(), VarFacts::default());
                }
            }
            HirExprKind::For { var, seq, body, .. } => {
                if let Some(bound_vec) = match_for_bound_vec(prog, *seq, &len_scalars) {
                    if first_vec_param.is_none() {
                        first_vec_param = Some(bound_vec.clone());
                    }
                    cert.unified_loop_len_var = Some(bound_vec.clone());
                    uf.node(&bound_vec);
                    let mut loop_vecs = BTreeSet::new();
                    collect_indexed_vecs(prog, *body, var, &mut loop_vecs);
                    all_vec_params.extend(loop_vecs);
                    certify_loop_accesses(prog, *body, var, &bound_vec, &mut uf, &facts, &mut cert);
                    if let Some(red) = detect_scalar_reduction(prog, stmts, *eid, var, &bound_vec) {
                        cert.scalar_reduction = Some(red);
                    }
                }
            }
            _ => {}
        }
    }

    for (name, vf) in &facts {
        if vf.is_int {
            cert.int_vec_params.insert(name.clone());
        }
        if vf.finite {
            cert.proven_finite_params.insert(name.clone());
            if !vf.is_int && all_vec_params.contains(name) {
                let same_as_loop = cert
                    .unified_loop_len_var
                    .as_deref()
                    .is_some_and(|bv| uf.same(name, bv));
                if same_as_loop {
                    cert.fused_finite_check_vecs.insert(name.clone());
                } else {
                    cert.pre_scan_finite_check_vecs.insert(name.clone());
                }
            } else if params.iter().any(|p| &p.name == name) && !all_vec_params.contains(name) {
                cert.proven_finite_scalars.insert(name.clone());
            }
        }
    }

    for raw_cl in &contracts.raw_requires_clauses {
        let mut parsed_atoms = Vec::new();
        crate::lower_contracts::parse_text_contract_clauses(raw_cl, &mut parsed_atoms);
        if parsed_atoms.is_empty() {
            cert.residual_requires_clauses.push(raw_cl.clone());
        }
    }

    cert
}

fn apply_type_facts(ty: &HirTypeExpr, vf: &mut VarFacts) {
    match ty {
        HirTypeExpr::Finite { inner, .. } => {
            vf.finite = true;
            vf.no_na = true;
            apply_type_facts(inner, vf);
        }
        HirTypeExpr::NoNa { inner, .. } => {
            vf.no_na = true;
            apply_type_facts(inner, vf);
        }
        HirTypeExpr::Named { name, .. } if name == "Integer" => {
            vf.is_int = true;
        }
        HirTypeExpr::Named { name, args, .. } if name == "Matrix" => {
            if let Some(inner) = args.first() {
                apply_type_facts(inner, vf);
            }
        }
        _ => {}
    }
}

fn apply_contract_atoms(
    contracts: &FnContracts,
    uf: &mut DimUf,
    facts: &mut BTreeMap<String, VarFacts>,
    cert: &mut KernelProofCert,
) {
    for atom in contracts
        .hard_requires
        .iter()
        .chain(contracts.soft_requires.iter())
    {
        match atom {
            ContractAtom::IsInteger(v) => {
                facts.entry(v.clone()).or_default().is_int = true;
            }
            ContractAtom::NoNa(v) => {
                facts.entry(v.clone()).or_default().no_na = true;
            }
            ContractAtom::AllFinite(v) => {
                let f = facts.entry(v.clone()).or_default();
                f.finite = true;
                f.no_na = true;
                cert.scheduled_guards.push(ScheduledGuard {
                    atom: atom.clone(),
                    schedule: GuardSchedule::FusedSimdEpilogue,
                });
            }
            ContractAtom::LenEq(a, b) => {
                uf.union(a, b);
                cert.hoisted_entry_guards.push(atom.clone());
                cert.scheduled_guards.push(ScheduledGuard {
                    atom: atom.clone(),
                    schedule: GuardSchedule::HoistedPreScan,
                });
            }
            ContractAtom::LenGe(_, _)
            | ContractAtom::LenEqConst(_, _)
            | ContractAtom::LenEqMatDim { .. }
            | ContractAtom::MatDimGe { .. }
            | ContractAtom::MatDimEqConst { .. }
            | ContractAtom::NoDim(_)
            | ContractAtom::ScalarCmp { .. }
            | ContractAtom::ScalarVarCmp { .. } => {
                cert.hoisted_entry_guards.push(atom.clone());
                cert.scheduled_guards.push(ScheduledGuard {
                    atom: atom.clone(),
                    schedule: GuardSchedule::HoistedPreScan,
                });
            }
            ContractAtom::ElemScalarCmp { .. } | ContractAtom::ElemVecCmp { .. } => {
                cert.domain_elem_guards.push(atom.clone());
                cert.scheduled_guards.push(ScheduledGuard {
                    atom: atom.clone(),
                    schedule: GuardSchedule::FusedSimdEpilogue,
                });
            }
            ContractAtom::ElemRange {
                vec_var, hi_len_of, ..
            } => {
                let f = facts.entry(vec_var.clone()).or_default();
                f.finite = true;
                f.no_na = true;
                f.elem_range_len_of = hi_len_of.clone();
                cert.scheduled_guards.push(ScheduledGuard {
                    atom: atom.clone(),
                    schedule: GuardSchedule::ClampedGather,
                });
            }
            ContractAtom::IsNumeric(_) | ContractAtom::IsDouble(_) | ContractAtom::NotObject(_) => {
            }
        }
    }
}

fn match_length_call(prog: &HirProgram, eid: ExprId) -> Option<String> {
    let HirExprKind::Call { callee, args, .. } = &prog.expr(eid).kind else {
        return None;
    };
    let HirExprKind::Ident(c) = &prog.expr(*callee).kind else {
        return None;
    };
    if c != "length" {
        return None;
    }
    let a = args.first()?.value?;
    if let HirExprKind::Ident(v) = &prog.expr(a).kind {
        Some(v.clone())
    } else {
        None
    }
}

fn match_numeric_alloc(prog: &HirProgram, eid: ExprId) -> Option<String> {
    let HirExprKind::Call { callee, args, .. } = &prog.expr(eid).kind else {
        return None;
    };
    let HirExprKind::Ident(c) = &prog.expr(*callee).kind else {
        return None;
    };
    if !matches!(c.as_str(), "numeric" | "double") {
        return None;
    }
    let a = args.first()?.value?;
    if let HirExprKind::Ident(v) = &prog.expr(a).kind {
        Some(v.clone())
    } else {
        Some(String::new())
    }
}

fn len_arg_expr(prog: &HirProgram, eid: ExprId) -> ExprId {
    if let HirExprKind::Call { args, .. } = &prog.expr(eid).kind
        && let Some(Some(v)) = args.first().map(|a| a.value)
    {
        return v;
    }
    eid
}

fn match_for_bound_vec(
    prog: &HirProgram,
    seq: ExprId,
    len_scalars: &BTreeMap<String, String>,
) -> Option<String> {
    match &prog.expr(seq).kind {
        HirExprKind::Call { callee, args, .. } => {
            let HirExprKind::Ident(c) = &prog.expr(*callee).kind else {
                return None;
            };
            let a = args.first()?.value?;
            if c == "seq_along" {
                if let HirExprKind::Ident(v) = &prog.expr(a).kind {
                    return Some(v.clone());
                }
            } else if c == "seq_len" {
                if let HirExprKind::Ident(n) = &prog.expr(a).kind {
                    return len_scalars.get(n).cloned();
                }
                return match_length_call(prog, a);
            }
            None
        }
        HirExprKind::Binary {
            op: HirBinOp::Seq,
            rhs,
            ..
        } => {
            if let HirExprKind::Ident(n) = &prog.expr(*rhs).kind {
                return len_scalars.get(n).cloned();
            }
            match_length_call(prog, *rhs)
        }
        _ => None,
    }
}

fn collect_indexed_vecs(
    prog: &HirProgram,
    eid: ExprId,
    loop_var: &str,
    out: &mut BTreeSet<String>,
) {
    match &prog.expr(eid).kind {
        HirExprKind::Subset { base, args, .. } => {
            if let HirExprKind::Ident(b) = &prog.expr(*base).kind
                && args.len() == 1
                && matches!(&prog.expr(args[0]).kind, HirExprKind::Ident(v) if v == loop_var)
            {
                out.insert(b.clone());
            }
            for a in args {
                collect_indexed_vecs(prog, *a, loop_var, out);
            }
        }
        HirExprKind::AssignSubset {
            base, args, value, ..
        } => {
            for a in args {
                collect_indexed_vecs(prog, *a, loop_var, out);
            }
            collect_indexed_vecs(prog, *value, loop_var, out);
            let _ = base;
        }
        HirExprKind::Assign { value, .. } | HirExprKind::Unary { expr: value, .. } => {
            collect_indexed_vecs(prog, *value, loop_var, out);
        }
        HirExprKind::Binary { lhs, rhs, .. } => {
            collect_indexed_vecs(prog, *lhs, loop_var, out);
            collect_indexed_vecs(prog, *rhs, loop_var, out);
        }
        HirExprKind::If {
            cond,
            then_branch,
            else_branch,
        } => {
            collect_indexed_vecs(prog, *cond, loop_var, out);
            collect_indexed_vecs(prog, *then_branch, loop_var, out);
            if let Some(eb) = else_branch {
                collect_indexed_vecs(prog, *eb, loop_var, out);
            }
        }
        HirExprKind::Call { args, .. } => {
            for a in args {
                if let Some(v) = a.value {
                    collect_indexed_vecs(prog, v, loop_var, out);
                }
            }
        }
        HirExprKind::Block(stmts) => {
            for s in stmts {
                if let HirStmt::Expr(id) = s {
                    collect_indexed_vecs(prog, *id, loop_var, out);
                }
            }
        }
        _ => {}
    }
}

fn collect_all_vec_uses(prog: &HirProgram, eid: ExprId, out: &mut BTreeSet<String>) {
    match &prog.expr(eid).kind {
        HirExprKind::Subset { base, args, .. } | HirExprKind::AssignSubset { base, args, .. } => {
            if let HirExprKind::Ident(b) = &prog.expr(*base).kind {
                out.insert(b.clone());
            }
            for a in args {
                collect_all_vec_uses(prog, *a, out);
            }
            if let HirExprKind::AssignSubset { value, .. } = &prog.expr(eid).kind {
                collect_all_vec_uses(prog, *value, out);
            }
        }
        HirExprKind::Call { callee, args, .. } => {
            if let HirExprKind::Ident(c) = &prog.expr(*callee).kind
                && matches!(c.as_str(), "length" | "seq_along" | "nrow" | "ncol")
                && let Some(first) = args.first().and_then(|a| a.value)
                && let HirExprKind::Ident(v) = &prog.expr(first).kind
            {
                out.insert(v.clone());
            }
            for a in args {
                if let Some(v) = a.value {
                    collect_all_vec_uses(prog, v, out);
                }
            }
        }
        HirExprKind::Assign { value, .. } | HirExprKind::Unary { expr: value, .. } => {
            collect_all_vec_uses(prog, *value, out);
        }
        HirExprKind::Binary { lhs, rhs, .. } | HirExprKind::Pipe { lhs, rhs, .. } => {
            collect_all_vec_uses(prog, *lhs, out);
            collect_all_vec_uses(prog, *rhs, out);
        }
        HirExprKind::For { seq, body, .. } | HirExprKind::While { cond: seq, body } => {
            collect_all_vec_uses(prog, *seq, out);
            collect_all_vec_uses(prog, *body, out);
        }
        HirExprKind::If {
            cond,
            then_branch,
            else_branch,
        } => {
            collect_all_vec_uses(prog, *cond, out);
            collect_all_vec_uses(prog, *then_branch, out);
            if let Some(eb) = else_branch {
                collect_all_vec_uses(prog, *eb, out);
            }
        }
        HirExprKind::Block(stmts) => {
            for s in stmts {
                if let HirStmt::Expr(id) = s {
                    collect_all_vec_uses(prog, *id, out);
                }
            }
        }
        HirExprKind::Return(Some(v)) => collect_all_vec_uses(prog, *v, out),
        _ => {}
    }
}

fn certify_loop_accesses(
    prog: &HirProgram,
    eid: ExprId,
    loop_var: &str,
    bound_vec: &str,
    uf: &mut DimUf,
    facts: &BTreeMap<String, VarFacts>,
    cert: &mut KernelProofCert,
) {
    match &prog.expr(eid).kind {
        HirExprKind::Subset { base, args, .. } => {
            if let HirExprKind::Ident(b) = &prog.expr(*base).kind
                && args.len() == 1
            {
                let idx_id = args[0];
                if matches!(&prog.expr(idx_id).kind, HirExprKind::Ident(v) if v == loop_var)
                    && (b == bound_vec || uf.same(b, bound_vec))
                {
                    cert.proven_in_bounds_accesses.insert(eid.0);
                } else if let HirExprKind::Subset {
                    base: idx_base,
                    args: idx_args,
                    ..
                } = &prog.expr(idx_id).kind
                    && let HirExprKind::Ident(idx_vec) = &prog.expr(*idx_base).kind
                    && idx_args.len() == 1
                    && matches!(&prog.expr(idx_args[0]).kind, HirExprKind::Ident(v) if v == loop_var)
                    && (idx_vec == bound_vec || uf.same(idx_vec, bound_vec))
                    && facts
                        .get(idx_vec)
                        .is_some_and(|f| f.elem_range_len_of.as_deref() == Some(b.as_str()))
                {
                    cert.proven_in_bounds_accesses.insert(idx_id.0);
                    cert.clamped_gather_accesses.push((eid, idx_vec.clone()));
                }
            }
            for a in args {
                certify_loop_accesses(prog, *a, loop_var, bound_vec, uf, facts, cert);
            }
        }
        HirExprKind::AssignSubset {
            base, args, value, ..
        } => {
            if let HirExprKind::Ident(b) = &prog.expr(*base).kind
                && args.len() == 1
                && matches!(&prog.expr(args[0]).kind, HirExprKind::Ident(v) if v == loop_var)
                && (b == bound_vec || uf.same(b, bound_vec))
            {
                cert.proven_in_bounds_accesses.insert(eid.0);
            }
            for a in args {
                certify_loop_accesses(prog, *a, loop_var, bound_vec, uf, facts, cert);
            }
            certify_loop_accesses(prog, *value, loop_var, bound_vec, uf, facts, cert);
        }
        HirExprKind::Assign { value, .. } | HirExprKind::Unary { expr: value, .. } => {
            certify_loop_accesses(prog, *value, loop_var, bound_vec, uf, facts, cert);
        }
        HirExprKind::Binary { lhs, rhs, .. } => {
            certify_loop_accesses(prog, *lhs, loop_var, bound_vec, uf, facts, cert);
            certify_loop_accesses(prog, *rhs, loop_var, bound_vec, uf, facts, cert);
        }
        HirExprKind::If {
            cond,
            then_branch,
            else_branch,
        } => {
            certify_loop_accesses(prog, *cond, loop_var, bound_vec, uf, facts, cert);
            certify_loop_accesses(prog, *then_branch, loop_var, bound_vec, uf, facts, cert);
            if let Some(eb) = else_branch {
                certify_loop_accesses(prog, *eb, loop_var, bound_vec, uf, facts, cert);
            }
        }
        HirExprKind::Call { args, .. } => {
            for a in args {
                if let Some(v) = a.value {
                    certify_loop_accesses(prog, v, loop_var, bound_vec, uf, facts, cert);
                }
            }
        }
        HirExprKind::Block(stmts) => {
            for s in stmts {
                if let HirStmt::Expr(id) = s {
                    certify_loop_accesses(prog, *id, loop_var, bound_vec, uf, facts, cert);
                }
            }
        }
        _ => {}
    }
}

fn detect_scalar_reduction(
    prog: &HirProgram,
    stmts: &[HirStmt],
    for_eid: ExprId,
    loop_var: &str,
    bound_vec: &str,
) -> Option<ReductionKind> {
    let HirExprKind::For { body, .. } = &prog.expr(for_eid).kind else {
        return None;
    };
    let HirExprKind::Block(inner) = &prog.expr(*body).kind else {
        return None;
    };
    if inner.len() != 1 {
        return None;
    }
    let HirStmt::Expr(assign_id) = inner[0] else {
        return None;
    };
    let HirExprKind::Assign { target, value, .. } = &prog.expr(assign_id).kind else {
        return None;
    };
    let HirExprKind::Binary {
        op: HirBinOp::Add,
        lhs,
        rhs,
    } = &prog.expr(*value).kind
    else {
        return None;
    };
    let term_expr = if matches!(&prog.expr(*lhs).kind, HirExprKind::Ident(n) if n == target) {
        *rhs
    } else if matches!(&prog.expr(*rhs).kind, HirExprKind::Ident(n) if n == target) {
        *lhs
    } else {
        return None;
    };
    // Verify last statement returns `target` (or `return(target)`)
    let Some(HirStmt::Expr(last_id)) = stmts.last() else {
        return None;
    };
    let returns_acc = match &prog.expr(*last_id).kind {
        HirExprKind::Ident(n) => n == target,
        HirExprKind::Return(Some(ret_id)) => {
            matches!(&prog.expr(*ret_id).kind, HirExprKind::Ident(n) if n == target)
        }
        _ => false,
    };
    returns_acc.then(|| ReductionKind::SumExpr {
        acc_var: target.clone(),
        loop_var: loop_var.to_string(),
        term_expr,
        bound_vec: bound_vec.to_string(),
    })
}
