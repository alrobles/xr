//! Semantic HIR representation lowered in `O(N)` from `xr_syntax::RSyntaxNode`.

use xr_syntax::TextRange;

use crate::contracts_ir::{FnContracts, RoxygenContractTag};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ExprId(pub u32);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HirTypeExpr {
    Named {
        name: String,
        args: Vec<HirTypeExpr>,
        range: TextRange,
    },
    Null(TextRange),
    Nullable {
        inner: Box<HirTypeExpr>,
        range: TextRange,
    },
    NoNa {
        inner: Box<HirTypeExpr>,
        range: TextRange,
    },
    Finite {
        inner: Box<HirTypeExpr>,
        range: TextRange,
    },
    DataFrame {
        fields: Vec<(String, HirTypeExpr, TextRange)>,
        open_tail: Option<Option<String>>,
        range: TextRange,
    },
    Record {
        s3_class: Option<String>,
        fields: Vec<(String, HirTypeExpr, TextRange)>,
        open_tail: Option<Option<String>>,
        range: TextRange,
    },
    Formula {
        response: Box<HirTypeExpr>,
        terms: Box<HirTypeExpr>,
        data: Box<HirTypeExpr>,
        range: TextRange,
    },
    Scoped {
        value: Box<HirTypeExpr>,
        data: Box<HirTypeExpr>,
        range: TextRange,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HirParam {
    pub name: String,
    pub name_range: TextRange,
    pub ty: Option<HirTypeExpr>,
    pub default: Option<ExprId>,
    pub is_dots: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HirCallArg {
    pub name: Option<String>,
    pub name_range: Option<TextRange>,
    pub value: Option<ExprId>,
    pub range: TextRange,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HirLitKind {
    Int { is_na: bool },
    Double { is_na_or_nan: bool, is_inf: bool },
    Logical { is_na: bool },
    Str { is_na: bool },
    Null,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HirBinOp {
    Add,
    Sub,
    Mul,
    Div,
    Pow,
    Seq,
    MatMul,
    Cmp,
    Logic,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HirUnOp {
    Not,
    Neg,
    Pos,
    Help,
    Tilde,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HirExpr {
    pub id: ExprId,
    pub range: TextRange,
    pub kind: HirExprKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HirExprKind {
    Literal(HirLitKind),
    Ident(String),
    Placeholder,
    Assign {
        target: String,
        target_range: TextRange,
        ascribed: Option<HirTypeExpr>,
        value: ExprId,
    },
    SuperAssign {
        target: String,
        target_range: TextRange,
        value: ExprId,
    },
    Function {
        params: Vec<HirParam>,
        ret_type: Option<HirTypeExpr>,
        body: ExprId,
    },
    If {
        cond: ExprId,
        then_branch: ExprId,
        else_branch: Option<ExprId>,
    },
    For {
        var: String,
        var_type: Option<HirTypeExpr>,
        seq: ExprId,
        body: ExprId,
    },
    While {
        cond: ExprId,
        body: ExprId,
    },
    Repeat {
        body: ExprId,
    },
    Break,
    Next,
    Return(Option<ExprId>),
    Unary {
        op: HirUnOp,
        expr: ExprId,
    },
    Binary {
        op: HirBinOp,
        lhs: ExprId,
        rhs: ExprId,
    },
    Pipe {
        lhs: ExprId,
        rhs: ExprId,
        pipe_range: TextRange,
    },
    ExtractDollar {
        base: ExprId,
        column: String,
        col_range: TextRange,
    },
    AssignColumn {
        base: ExprId,
        column: String,
        col_range: TextRange,
        value: ExprId,
    },
    NamespaceRef {
        package: String,
        symbol: String,
    },
    Subset {
        base: ExprId,
        double_bracket: bool,
        args: Vec<ExprId>,
    },
    AssignSubset {
        base: ExprId,
        double_bracket: bool,
        args: Vec<ExprId>,
        value: ExprId,
    },
    FormulaLit {
        lhs: Option<ExprId>,
        rhs: ExprId,
    },
    Call {
        callee: ExprId,
        type_args: Vec<HirTypeExpr>,
        args: Vec<HirCallArg>,
    },
    Block(Vec<HirStmt>),
    Dynamic,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HirStmt {
    TypeDecl {
        name: String,
        params: Vec<String>,
        ty: HirTypeExpr,
        range: TextRange,
    },
    Expr(ExprId),
}

#[derive(Debug, Clone, Default)]
pub struct HirProgram {
    pub stmts: Vec<HirStmt>,
    pub exprs: Vec<HirExpr>,
    pub native_fns: Vec<(ExprId, TextRange)>,
    pub misplaced_native_attrs: Vec<TextRange>,
    pub fn_contracts: Vec<(ExprId, FnContracts)>,
    pub roxygen_contract_tags: Vec<RoxygenContractTag>,
}

impl HirProgram {
    pub fn alloc_expr(&mut self, range: TextRange, kind: HirExprKind) -> ExprId {
        let id = ExprId(u32::try_from(self.exprs.len()).unwrap_or(u32::MAX));
        self.exprs.push(HirExpr { id, range, kind });
        id
    }

    #[must_use]
    pub fn expr(&self, id: ExprId) -> &HirExpr {
        &self.exprs[id.0 as usize]
    }

    #[must_use]
    pub fn native_attr_of(&self, fn_expr: ExprId) -> Option<TextRange> {
        self.native_fns
            .iter()
            .find(|(id, _)| *id == fn_expr)
            .map(|(_, r)| *r)
    }

    #[must_use]
    pub fn contracts_of(&self, fn_expr: ExprId) -> Option<&FnContracts> {
        self.fn_contracts
            .iter()
            .find(|(id, _)| *id == fn_expr)
            .map(|(_, c)| c)
    }
}
