//! Contract IR, `GuardSchedule`, and `KernelProofCert` produced by `xr-hir::contract_solver`.

use std::collections::BTreeSet;

use xr_syntax::TextRange;

use crate::hir::ExprId;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FpMode {
    #[default]
    KahanSimd8,
    Strict,
    FastSimd16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CmpOp {
    Lt,
    Le,
    Eq,
    Ne,
    Ge,
    Gt,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ContractAtom {
    IsNumeric(String),
    IsDouble(String),
    IsInteger(String),
    NoNa(String),
    AllFinite(String),
    LenEq(String, String),
    LenGe(String, i64),
    LenEqConst(String, i64),
    LenEqMatDim {
        vec_var: String,
        mat_var: String,
        is_ncol: bool,
    },
    MatDimGe {
        mat_var: String,
        is_ncol: bool,
        min_val: i64,
    },
    MatDimEqConst {
        mat_var: String,
        is_ncol: bool,
        val: i64,
    },
    NoDim(String),
    NotObject(String),
    ScalarCmp {
        var: String,
        op: CmpOp,
        bound: f64,
    },
    ScalarVarCmp {
        lhs: String,
        op: CmpOp,
        rhs: String,
    },
    ElemScalarCmp {
        vec_var: String,
        op: CmpOp,
        bound: f64,
    },
    ElemVecCmp {
        lhs_vec: String,
        op: CmpOp,
        rhs_vec: String,
    },
    ElemRange {
        vec_var: String,
        lo: i64,
        hi_len_of: Option<String>,
        hi_const: Option<i64>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuardSchedule {
    Elided,
    FusedSimdEpilogue,
    ClampedGather,
    HoistedPreScan,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ScheduledGuard {
    pub atom: ContractAtom,
    pub schedule: GuardSchedule,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReductionKind {
    SumExpr {
        acc_var: String,
        loop_var: String,
        term_expr: ExprId,
        bound_vec: String,
    },
}

#[derive(Debug, Clone, Default)]
pub struct FnContracts {
    pub hard_requires: Vec<ContractAtom>,
    pub raw_requires_clauses: Vec<String>,
    pub soft_requires: Vec<ContractAtom>,
    pub ensures: Vec<ContractAtom>,
    pub fp_mode: FpMode,
    pub leading_stopifnot_count: usize,
}

#[derive(Debug, Clone, Default)]
pub struct KernelProofCert {
    pub fp_mode: FpMode,
    pub unified_loop_len_var: Option<String>,
    pub proven_in_bounds_accesses: BTreeSet<u32>,
    pub clamped_gather_accesses: Vec<(ExprId, String)>,
    pub int_vec_params: BTreeSet<String>,
    pub proven_finite_params: BTreeSet<String>,
    pub proven_finite_scalars: BTreeSet<String>,
    pub fused_finite_check_vecs: BTreeSet<String>,
    pub pre_scan_finite_check_vecs: BTreeSet<String>,
    pub hoisted_entry_guards: Vec<ContractAtom>,
    pub domain_elem_guards: Vec<ContractAtom>,
    pub residual_requires_clauses: Vec<String>,
    pub leading_stopifnot_stmts: usize,
    pub scalar_reduction: Option<ReductionKind>,
    pub scheduled_guards: Vec<ScheduledGuard>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoxygenContractTag {
    pub range: TextRange,
    pub replacement: String,
}
