//! Interprocedural `# @ensures` chaining (`Edge (i) -> Elided / .xr_unchk_<fn>`)
//! and `guard_tier` / `fp_mode` classification helpers.

use std::collections::{BTreeMap, BTreeSet};

use xr_syntax::TextRange;

use crate::closure_elision::{expr_is_finite, parse_lit_f64};
use crate::contract_solver::{DimUf, certify_native_kernel};
use crate::contracts_ir::{CmpOp, ContractAtom, FnContracts, FpMode, KernelProofCert};
use crate::hir::{ExprId, HirExprKind, HirLitKind, HirParam, HirProgram, HirStmt, HirTypeExpr};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ElidedCallSite {
    pub call_expr_id: ExprId,
    pub callee_range: TextRange,
    pub caller_fn: Option<String>,
    pub callee_name: String,
    pub rewritten_callee: String,
}

#[must_use]
pub fn fp_mode_label(mode: FpMode) -> &'static str {
    match mode {
        FpMode::KahanSimd8 => "kahan_simd8",
        FpMode::FastSimd16 => "fast",
        FpMode::Strict => "strict",
    }
}

#[must_use]
pub fn classify_kernel_guard_tier(cert: &KernelProofCert) -> (&'static str, bool) {
    let certified = cert.scalar_reduction.is_some()
        || (cert.unified_loop_len_var.is_some() && !cert.proven_in_bounds_accesses.is_empty());
    if !certified {
        return ("checked_1based_fallback", false);
    }
    if cert.fused_finite_check_vecs.is_empty()
        && cert.pre_scan_finite_check_vecs.is_empty()
        && cert.clamped_gather_accesses.is_empty()
        && cert.hoisted_entry_guards.is_empty()
    {
        ("elided", true)
    } else if !cert.clamped_gather_accesses.is_empty() {
        ("clamped_gather", true)
    } else if !cert.fused_finite_check_vecs.is_empty() {
        ("fused_simd_epilogue", true)
    } else {
        ("hoisted_pre_scan", true)
    }
}

#[derive(Clone, Default)]
pub(crate) struct CallerFacts {
    pub(crate) finite: bool,
    pub(crate) no_na: bool,
    pub(crate) is_int: bool,
    pub(crate) no_dim: bool,
    pub(crate) min_len: Option<i64>,
    pub(crate) len_const: Option<i64>,
    pub(crate) elem_range_len_of: Option<String>,
    pub(crate) scalar_cmps: Vec<(CmpOp, f64)>,
    pub(crate) elem_scalar_cmps: Vec<(CmpOp, f64)>,
    pub(crate) elem_vec_cmps: Vec<(CmpOp, String)>,
}

pub(crate) struct FnSummary {
    params: Vec<HirParam>,
    contracts: FnContracts,
    cert: Option<KernelProofCert>,
    ensures_finite_ret: bool,
    ensures_nona_ret: bool,
    ensures_int_ret: bool,
    ensures_len_eq_param: Option<String>,
}

/// Certifies `@native` call sites whose preconditions are statically proven by caller
/// annotations, `stopifnot()`, or upstream `# @ensures` return contracts (with `AssignSubset` flow-kill).
#[must_use]
pub fn certify_elided_call_sites(prog: &HirProgram, source: &str) -> Vec<ElidedCallSite> {
    let native_set: BTreeSet<u32> = prog.native_fns.iter().map(|(fid, _)| fid.0).collect();
    let mut fn_summaries: BTreeMap<String, FnSummary> = BTreeMap::new();
    let mut top_fns: Vec<(Option<String>, ExprId)> = Vec::new();

    for stmt in &prog.stmts {
        if let HirStmt::Expr(eid) = stmt
            && let HirExprKind::Assign { target, value, .. } = &prog.expr(*eid).kind
            && let HirExprKind::Function {
                params, ret_type, ..
            } = &prog.expr(*value).kind
        {
            let fc = prog.contracts_of(*value).cloned().unwrap_or_default();
            let cert = native_set
                .contains(&value.0)
                .then(|| certify_native_kernel(prog, *value));
            let mut ensures_finite_ret = ret_type.as_ref().is_some_and(type_is_finite);
            let mut ensures_nona_ret =
                ensures_finite_ret || ret_type.as_ref().is_some_and(type_is_nona);
            let ensures_int_ret = ret_type.as_ref().is_some_and(type_is_int);
            let mut ensures_len_eq_param = None;

            for atom in &fc.ensures {
                match atom {
                    ContractAtom::AllFinite(v) if v == "result" => {
                        ensures_finite_ret = true;
                        ensures_nona_ret = true;
                    }
                    ContractAtom::NoNa(v) if v == "result" => {
                        ensures_nona_ret = true;
                    }
                    ContractAtom::LenEq(a, b) if a == "result" => {
                        ensures_len_eq_param = Some(b.clone());
                    }
                    ContractAtom::LenEq(a, b) if b == "result" => {
                        ensures_len_eq_param = Some(a.clone());
                    }
                    _ => {}
                }
            }
            fn_summaries.insert(
                target.clone(),
                FnSummary {
                    params: params.clone(),
                    contracts: fc,
                    cert,
                    ensures_finite_ret,
                    ensures_nona_ret,
                    ensures_int_ret,
                    ensures_len_eq_param,
                },
            );
            if !native_set.contains(&value.0) {
                top_fns.push((Some(target.clone()), *value));
            }
        }
    }

    let mut out = Vec::new();
    for (caller_name, fn_id) in top_fns {
        if let HirExprKind::Function { params, body, .. } = &prog.expr(fn_id).kind {
            let mut uf = DimUf::new();
            let mut facts: BTreeMap<String, CallerFacts> = BTreeMap::new();
            for p in params {
                let mut cf = CallerFacts::default();
                if let Some(ref ty) = p.ty {
                    if type_is_finite(ty) {
                        cf.finite = true;
                        cf.no_na = true;
                    } else if type_is_nona(ty) {
                        cf.no_na = true;
                    }
                    if type_is_int(ty) {
                        cf.is_int = true;
                    }
                }
                facts.insert(p.name.clone(), cf);
            }
            let fc = prog.contracts_of(fn_id).cloned().unwrap_or_default();
            seed_caller_contracts(&fc, &mut uf, &mut facts);
            walk_expr(
                prog,
                source,
                *body,
                caller_name.as_deref(),
                &fn_summaries,
                &mut uf,
                &mut facts,
                &mut BTreeMap::new(),
                &mut out,
            );
        }
    }

    // Also scan top-level script statements outside function definitions
    let mut uf = DimUf::new();
    let mut facts: BTreeMap<String, CallerFacts> = BTreeMap::new();
    let mut len_scalars = BTreeMap::new();
    for stmt in &prog.stmts {
        if let HirStmt::Expr(eid) = stmt {
            if let HirExprKind::Assign { value, .. } = &prog.expr(*eid).kind
                && matches!(prog.expr(*value).kind, HirExprKind::Function { .. })
            {
                continue;
            }
            walk_expr(
                prog,
                source,
                *eid,
                None,
                &fn_summaries,
                &mut uf,
                &mut facts,
                &mut len_scalars,
                &mut out,
            );
        }
    }
    out
}

fn seed_caller_contracts(
    fc: &FnContracts,
    uf: &mut DimUf,
    facts: &mut BTreeMap<String, CallerFacts>,
) {
    for atom in fc.hard_requires.iter().chain(fc.soft_requires.iter()) {
        match atom {
            ContractAtom::AllFinite(v) => {
                let f = facts.entry(v.clone()).or_default();
                f.finite = true;
                f.no_na = true;
            }
            ContractAtom::NoNa(v) => {
                facts.entry(v.clone()).or_default().no_na = true;
            }
            ContractAtom::IsInteger(v) => {
                facts.entry(v.clone()).or_default().is_int = true;
            }
            ContractAtom::LenEq(a, b) => uf.union(a, b),
            ContractAtom::LenGe(v, k) => {
                let f = facts.entry(v.clone()).or_default();
                f.min_len = Some(f.min_len.map_or(*k, |prev| prev.max(*k)));
            }
            ContractAtom::LenEqConst(v, k) => {
                facts.entry(v.clone()).or_default().len_const = Some(*k);
            }
            ContractAtom::NoDim(v) => {
                facts.entry(v.clone()).or_default().no_dim = true;
            }
            ContractAtom::ElemScalarCmp { vec_var, op, bound } => {
                facts
                    .entry(vec_var.clone())
                    .or_default()
                    .elem_scalar_cmps
                    .push((*op, *bound));
            }
            ContractAtom::ElemVecCmp {
                lhs_vec,
                op,
                rhs_vec,
            } => {
                facts
                    .entry(lhs_vec.clone())
                    .or_default()
                    .elem_vec_cmps
                    .push((*op, rhs_vec.clone()));
            }
            ContractAtom::ElemRange {
                vec_var,
                hi_len_of: Some(tbl),
                ..
            } => {
                let f = facts.entry(vec_var.clone()).or_default();
                f.finite = true;
                f.no_na = true;
                f.elem_range_len_of = Some(tbl.clone());
            }
            ContractAtom::ScalarCmp { var, op, bound } => {
                facts
                    .entry(var.clone())
                    .or_default()
                    .scalar_cmps
                    .push((*op, *bound));
            }
            _ => {}
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn walk_expr(
    prog: &HirProgram,
    source: &str,
    eid: ExprId,
    caller_fn: Option<&str>,
    summaries: &BTreeMap<String, FnSummary>,
    uf: &mut DimUf,
    facts: &mut BTreeMap<String, CallerFacts>,
    len_scalars: &mut BTreeMap<String, String>,
    out: &mut Vec<ElidedCallSite>,
) {
    match &prog.expr(eid).kind {
        HirExprKind::Assign { target, value, .. } => {
            walk_expr(
                prog,
                source,
                *value,
                caller_fn,
                summaries,
                uf,
                facts,
                len_scalars,
                out,
            );
            uf.detach(target);
            len_scalars.remove(target);
            let mut next = CallerFacts::default();
            if let HirExprKind::Call { callee, args, .. } = &prog.expr(*value).kind
                && let HirExprKind::Ident(cname) = &prog.expr(*callee).kind
            {
                if let Some(sum) = summaries.get(cname) {
                    next.finite = sum.ensures_finite_ret;
                    next.no_na = sum.ensures_nona_ret;
                    next.is_int = sum.ensures_int_ret;
                    if let Some(ref link_param) = sum.ensures_len_eq_param
                        && let Some(p_idx) = sum.params.iter().position(|p| &p.name == link_param)
                        && let Some(arg_id) = map_arg_for_param(sum, args, p_idx)
                        && let HirExprKind::Ident(src_var) = &prog.expr(arg_id).kind
                    {
                        uf.union(target, src_var);
                    }
                } else if cname == "length"
                    && let Some(a0) = args.first().and_then(|a| a.value)
                    && let HirExprKind::Ident(sv) = &prog.expr(a0).kind
                {
                    next.finite = true;
                    next.no_na = true;
                    next.is_int = true;
                    len_scalars.insert(target.clone(), sv.clone());
                } else if matches!(cname.as_str(), "numeric" | "double" | "integer") {
                    next.finite = true;
                    next.no_na = true;
                    next.is_int = cname == "integer";
                    if let Some(a0) = args.first().and_then(|a| a.value)
                        && let HirExprKind::Ident(nvar) = &prog.expr(a0).kind
                        && let Some(src_v) = len_scalars.get(nvar)
                    {
                        uf.union(target, src_v);
                    }
                }
            } else if parse_lit_f64(prog, source, *value).is_some() {
                next.finite = true;
                next.no_na = true;
            }
            facts.insert(target.clone(), next);
        }
        HirExprKind::AssignSubset {
            base, args, value, ..
        } => {
            for a in args {
                walk_expr(
                    prog,
                    source,
                    *a,
                    caller_fn,
                    summaries,
                    uf,
                    facts,
                    len_scalars,
                    out,
                );
            }
            walk_expr(
                prog,
                source,
                *value,
                caller_fn,
                summaries,
                uf,
                facts,
                len_scalars,
                out,
            );
            if let HirExprKind::Ident(v) = &prog.expr(*base).kind {
                // Flow-kill refinements on subset mutation
                let f = facts.entry(v.clone()).or_default();
                f.finite = false;
                f.no_na = false;
                f.elem_range_len_of = None;
                f.scalar_cmps.clear();
            }
        }
        HirExprKind::Call { callee, args, .. } => {
            for a in args {
                if let Some(v) = a.value {
                    walk_expr(
                        prog,
                        source,
                        v,
                        caller_fn,
                        summaries,
                        uf,
                        facts,
                        len_scalars,
                        out,
                    );
                }
            }
            if let HirExprKind::Ident(cname) = &prog.expr(*callee).kind
                && let Some(sum) = summaries.get(cname)
                && let Some(ref cert) = sum.cert
                && classify_kernel_guard_tier(cert).1
                && can_elide_call(prog, source, sum, cert, args, uf, facts)
            {
                out.push(ElidedCallSite {
                    call_expr_id: eid,
                    callee_range: prog.expr(*callee).range,
                    caller_fn: caller_fn.map(str::to_string),
                    callee_name: cname.clone(),
                    rewritten_callee: format!(".xr_unchk_{cname}"),
                });
            }
        }
        HirExprKind::Block(stmts) => {
            for s in stmts {
                if let HirStmt::Expr(id) = s {
                    walk_expr(
                        prog,
                        source,
                        *id,
                        caller_fn,
                        summaries,
                        uf,
                        facts,
                        len_scalars,
                        out,
                    );
                }
            }
        }
        HirExprKind::If {
            cond,
            then_branch,
            else_branch,
        } => {
            walk_expr(
                prog,
                source,
                *cond,
                caller_fn,
                summaries,
                uf,
                facts,
                len_scalars,
                out,
            );
            walk_expr(
                prog,
                source,
                *then_branch,
                caller_fn,
                summaries,
                uf,
                facts,
                len_scalars,
                out,
            );
            if let Some(eb) = else_branch {
                walk_expr(
                    prog,
                    source,
                    *eb,
                    caller_fn,
                    summaries,
                    uf,
                    facts,
                    len_scalars,
                    out,
                );
            }
        }
        HirExprKind::For { seq, body, .. } | HirExprKind::While { cond: seq, body } => {
            walk_expr(
                prog,
                source,
                *seq,
                caller_fn,
                summaries,
                uf,
                facts,
                len_scalars,
                out,
            );
            walk_expr(
                prog,
                source,
                *body,
                caller_fn,
                summaries,
                uf,
                facts,
                len_scalars,
                out,
            );
        }
        HirExprKind::Repeat { body } | HirExprKind::Unary { expr: body, .. } => {
            walk_expr(
                prog,
                source,
                *body,
                caller_fn,
                summaries,
                uf,
                facts,
                len_scalars,
                out,
            );
        }
        HirExprKind::Binary { lhs, rhs, .. } | HirExprKind::Pipe { lhs, rhs, .. } => {
            walk_expr(
                prog,
                source,
                *lhs,
                caller_fn,
                summaries,
                uf,
                facts,
                len_scalars,
                out,
            );
            walk_expr(
                prog,
                source,
                *rhs,
                caller_fn,
                summaries,
                uf,
                facts,
                len_scalars,
                out,
            );
        }
        HirExprKind::Return(Some(v)) => {
            walk_expr(
                prog,
                source,
                *v,
                caller_fn,
                summaries,
                uf,
                facts,
                len_scalars,
                out,
            );
        }
        HirExprKind::Function { params, body, .. } => {
            crate::closure_elision::walk_nested_closure(
                prog,
                source,
                params,
                *body,
                caller_fn,
                summaries,
                uf,
                facts,
                len_scalars,
                out,
            );
        }
        _ => {}
    }
}

fn can_elide_call(
    prog: &HirProgram,
    _source: &str,
    sum: &FnSummary,
    cert: &KernelProofCert,
    args: &[crate::hir::HirCallArg],
    uf: &mut DimUf,
    facts: &BTreeMap<String, CallerFacts>,
) -> bool {
    if !cert.residual_requires_clauses.is_empty() {
        return false;
    }
    let mut mapped: BTreeMap<String, ExprId> = BTreeMap::new();
    for (idx, p) in sum.params.iter().enumerate() {
        if let Some(a_eid) = map_arg_for_param(sum, args, idx) {
            mapped.insert(p.name.clone(), a_eid);
        } else if p.default.is_none() {
            return false;
        }
    }

    let mut finite_targets: Vec<&String> = Vec::new();
    if cert.fused_finite_check_vecs.is_empty() && cert.pre_scan_finite_check_vecs.is_empty() {
        for fp in &cert.proven_finite_params {
            let is_scalar_or_small = cert.proven_finite_scalars.contains(fp)
                || cert
                    .hoisted_entry_guards
                    .iter()
                    .any(|g| matches!(g, ContractAtom::LenEqConst(v, k) if v == fp && *k <= 64));
            if !is_scalar_or_small {
                finite_targets.push(fp);
            }
        }
    } else {
        finite_targets.extend(cert.fused_finite_check_vecs.iter());
        for pv in &cert.pre_scan_finite_check_vecs {
            let is_small_const = cert
                .hoisted_entry_guards
                .iter()
                .any(|g| matches!(g, ContractAtom::LenEqConst(v, k) if v == pv && *k <= 64));
            if !is_small_const {
                finite_targets.push(pv);
            }
        }
    }
    for fp in finite_targets {
        if let Some(&arg_eid) = mapped.get(fp)
            && !expr_is_finite(prog, _source, arg_eid, summaries_from_facts(facts), facts)
        {
            return false;
        }
    }
    for ip in &cert.int_vec_params {
        if let Some(&arg_eid) = mapped.get(ip) {
            let ok = match &prog.expr(arg_eid).kind {
                HirExprKind::Ident(v) => facts.get(v).is_some_and(|f| f.is_int),
                HirExprKind::Literal(HirLitKind::Int { is_na: false }) => true,
                _ => false,
            };
            if !ok {
                return false;
            }
        }
    }

    for atom in sum
        .contracts
        .hard_requires
        .iter()
        .chain(sum.contracts.soft_requires.iter())
    {
        match atom {
            ContractAtom::ElemRange {
                vec_var,
                hi_len_of: Some(tbl_p),
                ..
            } => {
                let (Some(&ev), Some(&et)) = (mapped.get(vec_var), mapped.get(tbl_p)) else {
                    return false;
                };
                let (HirExprKind::Ident(vv), HirExprKind::Ident(tv)) =
                    (&prog.expr(ev).kind, &prog.expr(et).kind)
                else {
                    return false;
                };
                if facts.get(vv).and_then(|f| f.elem_range_len_of.as_deref()) != Some(tv.as_str()) {
                    return false;
                }
            }
            ContractAtom::ElemScalarCmp { vec_var, op, bound } => {
                let Some(&ea) = mapped.get(vec_var) else {
                    return false;
                };
                let HirExprKind::Ident(vv) = &prog.expr(ea).kind else {
                    return false;
                };
                let holds = facts.get(vv).is_some_and(|f| {
                    f.elem_scalar_cmps
                        .iter()
                        .any(|(cop, cb)| *cop == *op && (*cb - *bound).abs() < 1e-12)
                });
                if !holds {
                    return false;
                }
            }
            ContractAtom::ElemVecCmp {
                lhs_vec,
                op,
                rhs_vec,
            } => {
                let (Some(&el), Some(&er)) = (mapped.get(lhs_vec), mapped.get(rhs_vec)) else {
                    return false;
                };
                let (HirExprKind::Ident(lv), HirExprKind::Ident(rv)) =
                    (&prog.expr(el).kind, &prog.expr(er).kind)
                else {
                    return false;
                };
                let holds = facts.get(lv).is_some_and(|f| {
                    f.elem_vec_cmps
                        .iter()
                        .any(|(cop, cr)| *cop == *op && cr == rv)
                });
                if !holds {
                    return false;
                }
            }
            _ => {
                let _ = uf;
            }
        }
    }
    true
}

fn summaries_from_facts(_facts: &BTreeMap<String, CallerFacts>) -> bool {
    false
}

fn map_arg_for_param(
    sum: &FnSummary,
    args: &[crate::hir::HirCallArg],
    param_idx: usize,
) -> Option<ExprId> {
    let pname = &sum.params[param_idx].name;
    for a in args {
        if a.name.as_deref() == Some(pname.as_str()) {
            return a.value;
        }
    }
    let mut pos = 0usize;
    for a in args {
        if a.name.is_none() {
            if pos == param_idx {
                return a.value;
            }
            pos += 1;
        }
    }
    None
}

pub(crate) fn type_is_finite(ty: &HirTypeExpr) -> bool {
    match ty {
        HirTypeExpr::Finite { .. } => true,
        HirTypeExpr::NoNa { inner, .. } => type_is_finite(inner),
        HirTypeExpr::Named { name, args, .. } if name == "Matrix" => {
            args.iter().any(type_is_finite)
        }
        _ => false,
    }
}

pub(crate) fn type_is_nona(ty: &HirTypeExpr) -> bool {
    match ty {
        HirTypeExpr::NoNa { .. } => true,
        HirTypeExpr::Named { name, args, .. } if name == "Matrix" => args.iter().any(type_is_nona),
        _ => false,
    }
}

pub(crate) fn type_is_int(ty: &HirTypeExpr) -> bool {
    match ty {
        HirTypeExpr::Named { name, .. } => name == "Integer",
        HirTypeExpr::Finite { inner, .. } | HirTypeExpr::NoNa { inner, .. } => type_is_int(inner),
        _ => false,
    }
}
