//! Linear `O(N)` HIR arena backed by `bumpalo` consuming `&xr_syntax::RSyntaxNode`.

pub mod closure_elision;
pub mod contract_solver;
pub mod contracts_ir;
pub mod ensures_chain;
pub mod hir;
pub mod lower;
pub mod lower_contracts;
pub mod lower_types;

pub use contract_solver::certify_native_kernel;
pub use contracts_ir::{
    CmpOp, ContractAtom, FnContracts, FpMode, GuardSchedule, KernelProofCert, ReductionKind,
    RoxygenContractTag, ScheduledGuard,
};
pub use ensures_chain::{
    ElidedCallSite, certify_elided_call_sites, classify_kernel_guard_tier, fp_mode_label,
};
pub use hir::{
    ExprId, HirBinOp, HirCallArg, HirExpr, HirExprKind, HirLitKind, HirParam, HirProgram, HirStmt,
    HirTypeExpr, HirUnOp,
};
pub use lower::{lower_program, normalize_ident};
pub use lower_contracts::{parse_text_contract_clauses, split_top_level_commas};

use bumpalo::Bump;
use xr_syntax::{RSyntaxKind, RSyntaxNode, TextRange, is_xr_extension_kind};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NodeId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TypeId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RowVarId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HirNode {
    pub id: NodeId,
    pub syntax_kind: RSyntaxKind,
    pub range: TextRange,
    pub children_count: u32,
    pub has_xr_extension: bool,
}

/// Arena-allocated HIR store for a single source document.
pub struct HirArena {
    bump: Bump,
    nodes: Vec<HirNode>,
}

impl Default for HirArena {
    fn default() -> Self {
        Self::new()
    }
}

impl HirArena {
    #[must_use]
    pub fn new() -> Self {
        Self {
            bump: Bump::new(),
            nodes: Vec::new(),
        }
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    #[must_use]
    pub fn get(&self, id: NodeId) -> Option<&HirNode> {
        self.nodes.get(id.0 as usize)
    }

    /// Allocates a static string slice inside the HIR arena for symbol tables.
    pub fn intern_str<'a>(&'a self, text: &str) -> &'a str {
        self.bump.alloc_str(text)
    }

    /// Lowers a lossless `xr_syntax::RSyntaxNode` into compact `u32`-indexed `HirNode`s.
    pub fn lower_cst(&mut self, root: &RSyntaxNode) -> NodeId {
        self.lower_node(root)
    }

    fn lower_node(&mut self, node: &RSyntaxNode) -> NodeId {
        let mut children_count = 0_u32;
        let mut subtree_has_xr = is_xr_extension_kind(node.kind());

        for child in node.children() {
            let child_id = self.lower_node(&child);
            children_count = children_count.saturating_add(1);
            if let Some(c) = self.get(child_id)
                && c.has_xr_extension
            {
                subtree_has_xr = true;
            }
        }

        let id = NodeId(u32::try_from(self.nodes.len()).unwrap_or(u32::MAX));
        self.nodes.push(HirNode {
            id,
            syntax_kind: node.kind(),
            range: node.text_range_with_trivia(),
            children_count,
            has_xr_extension: subtree_has_xr,
        });
        id
    }
}
