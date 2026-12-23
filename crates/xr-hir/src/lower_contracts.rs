//! Extracts `# @native(...)`, `# @requires`, `# @ensures`, Roxygen `#' @*` lints (`XR0411`),
//! and leading `stopifnot(...)` guards into `FnContracts`.

use xr_syntax::{RSyntaxNode, TextRange};

use crate::contracts_ir::{CmpOp, ContractAtom, FnContracts, FpMode, RoxygenContractTag};
use crate::hir::{ExprId, HirBinOp, HirExprKind, HirLitKind, HirProgram, HirStmt, HirUnOp};

#[derive(Debug, Default)]
pub(crate) struct LeadingContractTrivia {
    pub native_range: Option<TextRange>,
    pub fp_mode: FpMode,
    pub hard_requires: Vec<ContractAtom>,
    pub raw_requires_clauses: Vec<String>,
    pub ensures: Vec<ContractAtom>,
    pub roxygen_tags: Vec<RoxygenContractTag>,
}

pub(crate) fn scan_leading_contract_trivia(node: &RSyntaxNode) -> LeadingContractTrivia {
    let mut out = LeadingContractTrivia::default();
    let Some(first) = node.first_token() else {
        return out;
    };
    for piece in first.leading_trivia().pieces() {
        let Some(comment) = piece.as_comments() else {
            continue;
        };
        let raw = comment.text();
        let trimmed = raw.trim();
        let is_roxygen = trimmed.starts_with("#'");
        let after_hash = if is_roxygen {
            trimmed[2..].trim_start()
        } else if let Some(rest) = trimmed.strip_prefix('#') {
            rest.trim_start()
        } else {
            continue;
        };

        if let Some(rest) = after_hash.strip_prefix("@native")
            && (rest.is_empty() || rest.starts_with('(') || rest.starts_with(char::is_whitespace))
        {
            out.native_range = Some(comment.text_range());
            out.fp_mode = parse_native_fp_mode(rest);
            if is_roxygen {
                out.roxygen_tags.push(RoxygenContractTag {
                    range: comment.text_range(),
                    replacement: format!("# {after_hash}"),
                });
            }
        } else if let Some(rest) = after_hash.strip_prefix("@requires") {
            let clauses = split_top_level_commas(rest);
            out.raw_requires_clauses.extend(clauses);
            parse_text_contract_clauses(rest, &mut out.hard_requires);
            if is_roxygen {
                out.roxygen_tags.push(RoxygenContractTag {
                    range: comment.text_range(),
                    replacement: format!("# {after_hash}"),
                });
            }
        } else if let Some(rest) = after_hash.strip_prefix("@ensures") {
            parse_text_contract_clauses(rest, &mut out.ensures);
            if is_roxygen {
                out.roxygen_tags.push(RoxygenContractTag {
                    range: comment.text_range(),
                    replacement: format!("# {after_hash}"),
                });
            }
        }
    }
    out
}

fn parse_native_fp_mode(rest: &str) -> FpMode {
    let lower = rest.to_ascii_lowercase();
    if lower.contains("strict") {
        FpMode::Strict
    } else if lower.contains("fast") || lower.contains("reassoc") || lower.contains("simd16") {
        FpMode::FastSimd16
    } else {
        FpMode::KahanSimd8
    }
}

/// Splits a comma-separated R expression list at top-level commas only,
/// respecting nested `(...)`, `[...]`, and `'...'`/`"..."` string literals.
#[must_use]
pub fn split_top_level_commas(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut depth = 0usize;
    let mut quote: Option<char> = None;
    let mut escaped = false;

    for ch in raw.chars() {
        if let Some(q) = quote {
            cur.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == q {
                quote = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' => {
                quote = Some(ch);
                cur.push(ch);
            }
            '(' | '[' | '{' => {
                depth += 1;
                cur.push(ch);
            }
            ')' | ']' | '}' => {
                depth = depth.saturating_sub(1);
                cur.push(ch);
            }
            ',' if depth == 0 => {
                let t = cur.trim().to_string();
                if !t.is_empty() {
                    out.push(t);
                }
                cur.clear();
            }
            _ => cur.push(ch),
        }
    }
    let tail = cur.trim().to_string();
    if !tail.is_empty() {
        out.push(tail);
    }
    out
}

pub fn parse_text_contract_clauses(raw: &str, out: &mut Vec<ContractAtom>) {
    for part in split_top_level_commas(raw) {
        let s = part.trim();
        if s.is_empty() {
            continue;
        }
        if let Some(inner) = strip_call(s, "is.numeric") {
            out.push(ContractAtom::IsNumeric(inner.to_string()));
        } else if let Some(inner) = strip_call(s, "is.double") {
            out.push(ContractAtom::IsDouble(inner.to_string()));
        } else if let Some(inner) = strip_call(s, "is.integer") {
            out.push(ContractAtom::IsInteger(inner.to_string()));
        } else if let Some(inner) = s.strip_prefix("!anyNA(").and_then(|x| x.strip_suffix(')')) {
            out.push(ContractAtom::NoNa(inner.trim().to_string()));
        } else if let Some(inner) = s
            .strip_prefix("!is.object(")
            .and_then(|x| x.strip_suffix(')'))
            && is_ident(inner.trim())
        {
            out.push(ContractAtom::NotObject(inner.trim().to_string()));
        } else if let Some(inner) = s
            .strip_prefix("is.null(dim(")
            .and_then(|x| x.strip_suffix("))"))
            && is_ident(inner.trim())
        {
            out.push(ContractAtom::NoDim(inner.trim().to_string()));
        } else if let Some(inner) = s
            .strip_prefix("all(is.finite(")
            .and_then(|x| x.strip_suffix("))"))
        {
            out.push(ContractAtom::AllFinite(inner.trim().to_string()));
        } else if let Some(inner) = s.strip_prefix("all(").and_then(|x| x.strip_suffix(')')) {
            if let Some((lhs_e, rhs_e)) = inner.split_once('&')
                && let Some((v1, lo_s)) = lhs_e.trim().split_once(">=")
                && let Some((v2, hi_s)) = rhs_e.trim().split_once("<=")
                && is_ident(v1.trim())
                && v1.trim() == v2.trim()
                && matches!(lo_s.trim(), "1" | "1L")
                && let Some(tbl) = strip_call(hi_s.trim(), "length")
            {
                out.push(ContractAtom::ElemRange {
                    vec_var: v1.trim().to_string(),
                    lo: 1,
                    hi_len_of: Some(tbl.to_string()),
                    hi_const: None,
                });
            } else if let Some((l, r)) = inner
                .trim()
                .split_once("<=")
                .or_else(|| inner.trim().split_once('<'))
                && let Some(lv) = strip_call(l.trim(), "abs")
                && let Ok(bound) = r.trim().trim_end_matches('L').parse::<f64>()
                && bound >= 1e300
            {
                out.push(ContractAtom::AllFinite(lv.to_string()));
            } else {
                parse_all_cmp_clause(inner.trim(), out);
            }
        } else if let Some(inner) = strip_call(s, "is.finite") {
            out.push(ContractAtom::AllFinite(inner.to_string()));
        } else if let Some((l, r)) = s.split_once("==")
            && let (Some(lv), Some(rv)) = (
                strip_call(l.trim(), "length"),
                strip_call(r.trim(), "length"),
            )
        {
            out.push(ContractAtom::LenEq(lv.to_string(), rv.to_string()));
        } else if let Some((l, r)) = s.split_once("==")
            && let Some((vec_var, mat_var, is_ncol)) = parse_len_eq_mat_dim(l.trim(), r.trim())
        {
            out.push(ContractAtom::LenEqMatDim {
                vec_var,
                mat_var,
                is_ncol,
            });
        } else if let Some((l, r)) = s
            .split_once(">=")
            .or_else(|| s.split_once("=="))
            .or_else(|| s.split_once('>'))
            && let Some((mat_var, is_ncol)) = strip_mat_dim(l.trim())
            && let Ok(k) = r.trim().trim_end_matches('L').parse::<i64>()
        {
            if s.contains("==") {
                out.push(ContractAtom::MatDimEqConst {
                    mat_var: mat_var.clone(),
                    is_ncol,
                    val: k,
                });
            }
            let min_val = if s.contains('>') && !s.contains(">=") {
                k.saturating_add(1)
            } else {
                k
            };
            if min_val >= 1 {
                out.push(ContractAtom::MatDimGe {
                    mat_var,
                    is_ncol,
                    min_val,
                });
            }
        } else if let Some((l, r)) = s
            .split_once(">=")
            .or_else(|| s.split_once("=="))
            .or_else(|| s.split_once('>'))
            && let Some(lv) = strip_call(l.trim(), "length")
            && let Ok(k) = r.trim().trim_end_matches('L').parse::<i64>()
        {
            if s.contains("==") {
                out.push(ContractAtom::LenEqConst(lv.to_string(), k));
            }
            let min_len = if s.contains('>') && !s.contains(">=") {
                k.saturating_add(1)
            } else {
                k
            };
            if min_len >= 1 {
                out.push(ContractAtom::LenGe(lv.to_string(), min_len));
            }
        } else {
            for (op_str, op) in [
                (">=", CmpOp::Ge),
                ("<=", CmpOp::Le),
                ("==", CmpOp::Eq),
                ("!=", CmpOp::Ne),
                (">", CmpOp::Gt),
                ("<", CmpOp::Lt),
            ] {
                if let Some((l, r)) = s.split_once(op_str) {
                    let lv = l.trim();
                    let rv = r.trim();
                    if is_ident(lv) {
                        if let Ok(bound) = rv.trim_end_matches('L').parse::<f64>() {
                            out.push(ContractAtom::ScalarCmp {
                                var: lv.to_string(),
                                op,
                                bound,
                            });
                        } else if is_ident(rv) {
                            out.push(ContractAtom::ScalarVarCmp {
                                lhs: lv.to_string(),
                                op,
                                rhs: rv.to_string(),
                            });
                        }
                    }
                    break;
                }
            }
        }
    }
}

fn parse_all_cmp_clause(inner: &str, out: &mut Vec<ContractAtom>) {
    for (op_str, op) in [
        (">=", CmpOp::Ge),
        ("<=", CmpOp::Le),
        ("==", CmpOp::Eq),
        ("!=", CmpOp::Ne),
        (">", CmpOp::Gt),
        ("<", CmpOp::Lt),
    ] {
        if let Some((l, r)) = inner.split_once(op_str) {
            let lv = l.trim();
            let rv = r.trim();
            if is_ident(lv) {
                if let Ok(bound) = rv.trim_end_matches('L').parse::<f64>() {
                    out.push(ContractAtom::ElemScalarCmp {
                        vec_var: lv.to_string(),
                        op,
                        bound,
                    });
                } else if is_ident(rv) {
                    out.push(ContractAtom::ElemVecCmp {
                        lhs_vec: lv.to_string(),
                        op,
                        rhs_vec: rv.to_string(),
                    });
                }
            }
            break;
        }
    }
}

fn is_ident(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
}

fn strip_call<'a>(s: &'a str, fn_name: &str) -> Option<&'a str> {
    let rest = s.strip_prefix(fn_name)?.trim_start();
    let inner = rest.strip_prefix('(')?.strip_suffix(')')?;
    let ident = inner.trim();
    (!ident.is_empty()
        && ident
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.'))
    .then_some(ident)
}

pub(crate) fn harvest_body_stopifnot(
    prog: &HirProgram,
    source_text: &str,
    fn_id: ExprId,
    fc: &mut FnContracts,
) {
    let HirExprKind::Function { body, .. } = &prog.expr(fn_id).kind else {
        return;
    };
    let HirExprKind::Block(stmts) = &prog.expr(*body).kind else {
        return;
    };
    for stmt in stmts {
        let HirStmt::Expr(eid) = stmt else {
            break;
        };
        let HirExprKind::Call { callee, args, .. } = &prog.expr(*eid).kind else {
            break;
        };
        let is_stopifnot = match &prog.expr(*callee).kind {
            HirExprKind::Ident(n) => n == "stopifnot",
            HirExprKind::NamespaceRef { package, symbol } => {
                package == "base" && symbol == "stopifnot"
            }
            _ => false,
        };
        if !is_stopifnot {
            break;
        }
        fc.leading_stopifnot_count += 1;
        for arg in args {
            if let Some(val_id) = arg.value {
                extract_guard_expr(prog, source_text, val_id, &mut fc.soft_requires);
            }
        }
    }
}

fn extract_guard_expr(
    prog: &HirProgram,
    source_text: &str,
    eid: ExprId,
    out: &mut Vec<ContractAtom>,
) {
    match &prog.expr(eid).kind {
        HirExprKind::Binary {
            op: HirBinOp::Logic,
            lhs,
            rhs,
        } => {
            extract_guard_expr(prog, source_text, *lhs, out);
            extract_guard_expr(prog, source_text, *rhs, out);
        }
        HirExprKind::Unary {
            op: HirUnOp::Not,
            expr: inner,
        } => {
            if let HirExprKind::Call { callee, args, .. } = &prog.expr(*inner).kind
                && let HirExprKind::Ident(cname) = &prog.expr(*callee).kind
                && cname == "anyNA"
                && let Some(arg) = args.first().and_then(|a| a.value)
                && let HirExprKind::Ident(v) = &prog.expr(arg).kind
            {
                out.push(ContractAtom::NoNa(v.clone()));
            }
        }
        HirExprKind::Call { callee, args, .. } => {
            let HirExprKind::Ident(cname) = &prog.expr(*callee).kind else {
                return;
            };
            let first_val = args.first().and_then(|a| a.value);
            match (cname.as_str(), first_val) {
                ("is.numeric", Some(a)) => {
                    if let HirExprKind::Ident(v) = &prog.expr(a).kind {
                        out.push(ContractAtom::IsNumeric(v.clone()));
                    }
                }
                ("is.double", Some(a)) => {
                    if let HirExprKind::Ident(v) = &prog.expr(a).kind {
                        out.push(ContractAtom::IsDouble(v.clone()));
                    }
                }
                ("is.integer", Some(a)) => {
                    if let HirExprKind::Ident(v) = &prog.expr(a).kind {
                        out.push(ContractAtom::IsInteger(v.clone()));
                    }
                }
                ("is.finite", Some(a)) => {
                    if let HirExprKind::Ident(v) = &prog.expr(a).kind {
                        out.push(ContractAtom::AllFinite(v.clone()));
                    }
                }
                ("all", Some(inner)) => extract_all_guard(prog, inner, out),
                _ => {}
            }
        }
        HirExprKind::Binary {
            op: HirBinOp::Cmp,
            lhs,
            rhs,
        } => extract_cmp_guard(prog, source_text, *lhs, *rhs, eid, out),
        _ => {}
    }
}

fn extract_all_guard(prog: &HirProgram, inner: ExprId, out: &mut Vec<ContractAtom>) {
    match &prog.expr(inner).kind {
        HirExprKind::Binary {
            op: HirBinOp::Logic,
            lhs,
            rhs,
        } => {
            // Check pattern: idx >= 1L & idx <= length(tbl)
            if let (Some((v1, CmpOp::Ge, lo)), Some((v2, CmpOp::Le, hi_len))) =
                (match_var_ge_const(prog, *lhs), match_var_le_len(prog, *rhs))
                && v1 == v2
            {
                out.push(ContractAtom::ElemRange {
                    vec_var: v1,
                    lo,
                    hi_len_of: Some(hi_len),
                    hi_const: None,
                });
                return;
            }
            extract_all_guard(prog, *lhs, out);
            extract_all_guard(prog, *rhs, out);
        }
        HirExprKind::Call { callee, args, .. } => {
            if let HirExprKind::Ident(c) = &prog.expr(*callee).kind
                && c == "is.finite"
                && let Some(a) = args.first().and_then(|x| x.value)
                && let HirExprKind::Ident(v) = &prog.expr(a).kind
            {
                out.push(ContractAtom::AllFinite(v.clone()));
            }
        }
        _ => {}
    }
}

fn match_var_ge_const(prog: &HirProgram, eid: ExprId) -> Option<(String, CmpOp, i64)> {
    let HirExprKind::Binary {
        op: HirBinOp::Cmp,
        lhs,
        rhs,
    } = &prog.expr(eid).kind
    else {
        return None;
    };
    let HirExprKind::Ident(v) = &prog.expr(*lhs).kind else {
        return None;
    };
    let HirExprKind::Literal(
        HirLitKind::Int { is_na: false }
        | HirLitKind::Double {
            is_na_or_nan: false,
            ..
        },
    ) = &prog.expr(*rhs).kind
    else {
        return None;
    };
    let d_start = u32::from(prog.expr(*lhs).range.end());
    let d_end = u32::from(prog.expr(*rhs).range.start());
    if d_start <= d_end {
        Some((v.clone(), CmpOp::Ge, 1))
    } else {
        None
    }
}

fn match_var_le_len(prog: &HirProgram, eid: ExprId) -> Option<(String, CmpOp, String)> {
    let HirExprKind::Binary {
        op: HirBinOp::Cmp,
        lhs,
        rhs,
    } = &prog.expr(eid).kind
    else {
        return None;
    };
    let HirExprKind::Ident(v) = &prog.expr(*lhs).kind else {
        return None;
    };
    let tbl = match_length_ident(prog, *rhs)?;
    Some((v.clone(), CmpOp::Le, tbl))
}

fn match_length_ident(prog: &HirProgram, eid: ExprId) -> Option<String> {
    let HirExprKind::Call { callee, args, .. } = &prog.expr(eid).kind else {
        return None;
    };
    let HirExprKind::Ident(c) = &prog.expr(*callee).kind else {
        return None;
    };
    if c != "length" {
        return None;
    }
    let arg = args.first()?.value?;
    if let HirExprKind::Ident(v) = &prog.expr(arg).kind {
        Some(v.clone())
    } else {
        None
    }
}

fn parse_const_f64(prog: &HirProgram, source_text: &str, eid: ExprId) -> Option<f64> {
    match &prog.expr(eid).kind {
        HirExprKind::Literal(
            HirLitKind::Int { is_na: false }
            | HirLitKind::Double {
                is_na_or_nan: false,
                ..
            },
        ) => {
            let r = prog.expr(eid).range;
            source_text
                .get(usize::from(r.start())..usize::from(r.end()))?
                .trim()
                .trim_end_matches('L')
                .parse::<f64>()
                .ok()
        }
        HirExprKind::Unary {
            op: HirUnOp::Neg,
            expr: inner,
        } => parse_const_f64(prog, source_text, *inner).map(|v| -v),
        _ => None,
    }
}

fn extract_cmp_op_between(source_text: &str, lhs_end: usize, rhs_start: usize) -> Option<CmpOp> {
    let mid = source_text.get(lhs_end..rhs_start)?.trim();
    if mid.contains(">=") {
        Some(CmpOp::Ge)
    } else if mid.contains("<=") {
        Some(CmpOp::Le)
    } else if mid.contains("==") {
        Some(CmpOp::Eq)
    } else if mid.contains("!=") {
        Some(CmpOp::Ne)
    } else if mid.contains('>') {
        Some(CmpOp::Gt)
    } else if mid.contains('<') {
        Some(CmpOp::Lt)
    } else {
        None
    }
}

fn extract_cmp_guard(
    prog: &HirProgram,
    source_text: &str,
    lhs: ExprId,
    rhs: ExprId,
    _cmp_id: ExprId,
    out: &mut Vec<ContractAtom>,
) {
    if let (Some(lv), Some(rv)) = (match_length_ident(prog, lhs), match_length_ident(prog, rhs)) {
        out.push(ContractAtom::LenEq(lv, rv));
        return;
    }
    let Some(op) = extract_cmp_op_between(
        source_text,
        usize::from(prog.expr(lhs).range.end()),
        usize::from(prog.expr(rhs).range.start()),
    ) else {
        return;
    };
    let Some(bound) = parse_const_f64(prog, source_text, rhs) else {
        return;
    };
    if let Some(lv) = match_length_ident(prog, lhs) {
        let min_k = match op {
            CmpOp::Ge | CmpOp::Eq if bound >= 1.0 => Some(bound.trunc() as i64),
            CmpOp::Gt if bound + 1.0 >= 1.0 => Some((bound.trunc() as i64).saturating_add(1)),
            _ => None,
        };
        if let Some(k) = min_k.filter(|k| *k >= 1) {
            out.push(ContractAtom::LenGe(lv, k));
        }
    } else if let HirExprKind::Ident(v) = &prog.expr(lhs).kind {
        out.push(ContractAtom::ScalarCmp {
            var: v.clone(),
            op,
            bound,
        });
    }
}

fn strip_mat_dim(s: &str) -> Option<(String, bool)> {
    if let Some(m) = strip_call(s, "nrow") {
        return Some((m.to_string(), false));
    }
    if let Some(m) = strip_call(s, "ncol") {
        return Some((m.to_string(), true));
    }
    None
}

fn parse_len_eq_mat_dim(l: &str, r: &str) -> Option<(String, String, bool)> {
    if let (Some(v), Some((m, is_ncol))) = (strip_call(l, "length"), strip_mat_dim(r)) {
        return Some((v.to_string(), m, is_ncol));
    }
    if let (Some((m, is_ncol)), Some(v)) = (strip_mat_dim(l), strip_call(r, "length")) {
        return Some((v.to_string(), m, is_ncol));
    }
    None
}
