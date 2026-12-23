//! Automated contract boundary fuzzer (`xr check --test-contracts` / `xr_verify_and_autofix`).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::process::Command;

use serde::{Deserialize, Serialize};
use xr_hir::{
    CmpOp, ContractAtom, ExprId, HirExprKind, HirProgram, HirStmt, HirTypeExpr, lower_program,
};
use xr_syntax::{RParserOptions, parse};
use xr_transpile::transpile_xr_to_pure_r;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContractHole {
    pub function: String,
    pub probe: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContractFuzzReport {
    pub functions_tested: usize,
    pub probes_total: usize,
    pub probes_passed: usize,
    pub silent_holes: Vec<ContractHole>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BaseKind {
    Numeric,
    Integer,
    Logical,
    Matrix,
    DataFrame,
    Function,
    Character,
    Unknown,
}

fn unwrap_type(ty: &HirTypeExpr) -> (BaseKind, bool, bool, Vec<String>) {
    match ty {
        HirTypeExpr::Finite { inner, .. } => {
            let (k, _, _, cols) = unwrap_type(inner);
            (k, true, true, cols)
        }
        HirTypeExpr::NoNa { inner, .. } => {
            let (k, fin, _, cols) = unwrap_type(inner);
            (k, fin, true, cols)
        }
        HirTypeExpr::Nullable { inner, .. } => unwrap_type(inner),
        HirTypeExpr::Named { name, args, .. } => match name.as_str() {
            "Numeric" | "Double" => (BaseKind::Numeric, false, false, Vec::new()),
            "Integer" => (BaseKind::Integer, false, false, Vec::new()),
            "Logical" => (BaseKind::Logical, false, false, Vec::new()),
            "Character" => (BaseKind::Character, false, false, Vec::new()),
            "Function" => (BaseKind::Function, false, false, Vec::new()),
            "Matrix" => {
                let (_, fin, nona, _) = args.first().map(unwrap_type).unwrap_or((
                    BaseKind::Numeric,
                    false,
                    false,
                    Vec::new(),
                ));
                (BaseKind::Matrix, fin, nona, Vec::new())
            }
            "DataFrame" => (BaseKind::DataFrame, false, false, Vec::new()),
            _ => (BaseKind::Unknown, false, false, Vec::new()),
        },
        HirTypeExpr::DataFrame { fields, .. } | HirTypeExpr::Record { fields, .. } => {
            let cols = fields.iter().map(|(f, _, _)| f.clone()).collect();
            (BaseKind::DataFrame, false, false, cols)
        }
        _ => (BaseKind::Unknown, false, false, Vec::new()),
    }
}

fn valid_scalar_for_cmps(cmps: &[(CmpOp, f64)], lo_default: f64) -> f64 {
    let mut lo = lo_default;
    let mut hi = f64::INFINITY;
    for &(op, b) in cmps {
        match op {
            CmpOp::Gt => lo = lo.max(b + 0.5),
            CmpOp::Ge => lo = lo.max(b),
            CmpOp::Lt => hi = hi.min(b - 0.5),
            CmpOp::Le => hi = hi.min(b),
            CmpOp::Eq => return b,
            CmpOp::Ne => {
                if (lo - b).abs() < 1e-9 {
                    lo = b + 1.0;
                }
            }
        }
    }
    if hi.is_finite() && lo > hi {
        hi - 0.5
    } else if hi.is_finite() && hi < lo_default {
        hi
    } else {
        lo
    }
}

fn violating_val_for_cmp(op: CmpOp, bound: f64) -> f64 {
    match op {
        CmpOp::Gt => bound,
        CmpOp::Ge => bound - 1.0,
        CmpOp::Lt => bound,
        CmpOp::Le => bound + 1.0,
        CmpOp::Eq => bound + 1.0,
        CmpOp::Ne => bound,
    }
}

fn build_probes_for_fn(
    prog: &HirProgram,
    fn_name: &str,
    fn_id: ExprId,
    is_native: bool,
) -> Option<(String, Vec<(String, String)>)> {
    let HirExprKind::Function { params, .. } = &prog.expr(fn_id).kind else {
        return None;
    };
    if params.is_empty() {
        return None;
    }
    let fc = prog.contracts_of(fn_id).cloned().unwrap_or_default();
    let atoms: Vec<&ContractAtom> = fc
        .hard_requires
        .iter()
        .chain(fc.soft_requires.iter())
        .collect();

    let mut const_lens: BTreeMap<String, usize> = BTreeMap::new();
    let mut min_lens: BTreeMap<String, usize> = BTreeMap::new();
    let mut scalar_cmps: BTreeMap<String, Vec<(CmpOp, f64)>> = BTreeMap::new();
    let mut elem_cmps: BTreeMap<String, Vec<(CmpOp, f64)>> = BTreeMap::new();
    let mut has_function_param = false;

    for a in &atoms {
        match a {
            ContractAtom::LenEqConst(v, k) if *k >= 0 => {
                const_lens.insert(v.clone(), *k as usize);
            }
            ContractAtom::LenGe(v, k) if *k >= 0 => {
                min_lens
                    .entry(v.clone())
                    .and_modify(|m| *m = (*m).max(*k as usize))
                    .or_insert(*k as usize);
            }
            ContractAtom::ScalarCmp { var, op, bound } => {
                scalar_cmps
                    .entry(var.clone())
                    .or_default()
                    .push((*op, *bound));
            }
            ContractAtom::ElemScalarCmp { vec_var, op, bound } => {
                elem_cmps
                    .entry(vec_var.clone())
                    .or_default()
                    .push((*op, *bound));
            }
            _ => {}
        }
    }

    let mut base_args: BTreeMap<String, String> = BTreeMap::new();
    let mut param_info: Vec<(String, BaseKind, bool, bool, Vec<String>, usize)> = Vec::new();

    for p in params {
        let (kind, fin, nona, cols) =
            p.ty.as_ref()
                .map(unwrap_type)
                .unwrap_or((BaseKind::Unknown, false, false, Vec::new()));
        if kind == BaseKind::Unknown && atoms.is_empty() {
            return None;
        }
        if kind == BaseKind::Function {
            has_function_param = true;
        }
        let len = const_lens
            .get(&p.name)
            .copied()
            .unwrap_or_else(|| min_lens.get(&p.name).copied().unwrap_or(2).max(2));
        let expr = match kind {
            BaseKind::Integer => {
                let v = elem_cmps
                    .get(&p.name)
                    .or_else(|| scalar_cmps.get(&p.name))
                    .map(|c| valid_scalar_for_cmps(c, 1.0).round() as i64)
                    .unwrap_or(1);
                format!("rep({v}L, {len}L)")
            }
            BaseKind::Logical => format!("rep(TRUE, {len}L)"),
            BaseKind::Character => format!("rep(\"a\", {len}L)"),
            BaseKind::Function => "function(z) sum(z * z)".to_string(),
            BaseKind::Matrix => {
                let v = elem_cmps
                    .get(&p.name)
                    .map(|c| valid_scalar_for_cmps(c, 1.0))
                    .unwrap_or(1.0);
                format!("matrix({v}, nrow = {len}L, ncol = {len}L)")
            }
            BaseKind::DataFrame => {
                if cols.is_empty() {
                    "data.frame(.x = c(1.0, 2.0))".to_string()
                } else {
                    let fields: Vec<String> =
                        cols.iter().map(|c| format!("{c} = c(1.0, 2.0)")).collect();
                    format!("data.frame({})", fields.join(", "))
                }
            }
            BaseKind::Numeric | BaseKind::Unknown => {
                let v = elem_cmps
                    .get(&p.name)
                    .or_else(|| scalar_cmps.get(&p.name))
                    .map(|c| valid_scalar_for_cmps(c, 1.0))
                    .unwrap_or(1.0);
                if len == 1 {
                    format!("{v:?}")
                } else {
                    format!("rep({v:?}, {len}L)")
                }
            }
        };
        base_args.insert(p.name.clone(), expr);
        param_info.push((p.name.clone(), kind, fin, nona, cols, len));
    }

    if has_function_param {
        // Higher-order optimizers have custom callback signatures; only fuzz `is.function` if applicable.
        let base_call = format!(
            "{fn_name}({})",
            params
                .iter()
                .map(|p| format!("{} = {}", p.name, base_args[&p.name]))
                .collect::<Vec<_>>()
                .join(", ")
        );
        let mut probes = Vec::new();
        for (pname, kind, _, _, _, _) in &param_info {
            if *kind == BaseKind::Function {
                let mut mutated = base_args.clone();
                mutated.insert(pname.clone(), "1.0".to_string());
                let call = format!(
                    "{fn_name}({})",
                    params
                        .iter()
                        .map(|p| format!("{} = {}", p.name, mutated[&p.name]))
                        .collect::<Vec<_>>()
                        .join(", ")
                );
                probes.push((format!("non_function_for_{pname}"), call));
            }
        }
        return if probes.is_empty() {
            None
        } else {
            Some((base_call, probes))
        };
    }

    let make_call = |map: &BTreeMap<String, String>| -> String {
        let args_s: Vec<String> = params
            .iter()
            .map(|p| format!("{} = {}", p.name, map[&p.name]))
            .collect();
        format!("{fn_name}({})", args_s.join(", "))
    };
    let base_call = make_call(&base_args);
    let mut probes: Vec<(String, String)> = Vec::new();

    for (pname, kind, fin, nona, cols, len) in &param_info {
        if *nona || *fin {
            let mut m = base_args.clone();
            let na_expr = match kind {
                BaseKind::Integer => "NA_integer_".to_string(),
                BaseKind::Logical => "NA".to_string(),
                BaseKind::Matrix => format!("matrix(NA_real_, nrow = {len}L, ncol = {len}L)"),
                _ => "NA_real_".to_string(),
            };
            m.insert(pname.clone(), na_expr);
            probes.push((format!("na_injection_{pname}"), make_call(&m)));
        }
        if *fin {
            let mut m = base_args.clone();
            let inf_expr = if *kind == BaseKind::Matrix {
                format!("matrix(Inf, nrow = {len}L, ncol = {len}L)")
            } else {
                "Inf".to_string()
            };
            m.insert(pname.clone(), inf_expr);
            probes.push((format!("inf_injection_{pname}"), make_call(&m)));
        }
        match kind {
            BaseKind::Integer => {
                let mut m = base_args.clone();
                m.insert(pname.clone(), format!("rep(1.5, {len}L)"));
                probes.push((format!("fractional_double_for_int_{pname}"), make_call(&m)));
            }
            BaseKind::Logical => {
                let mut m = base_args.clone();
                m.insert(pname.clone(), format!("rep(1L, {len}L)"));
                probes.push((format!("int_for_logical_{pname}"), make_call(&m)));
            }
            BaseKind::Numeric if !is_native && *fin => {
                let mut m = base_args.clone();
                m.insert(pname.clone(), format!("rep(TRUE, {len}L)"));
                probes.push((format!("logical_for_numeric_{pname}"), make_call(&m)));
            }
            BaseKind::Matrix => {
                let mut m = base_args.clone();
                m.insert(pname.clone(), "c(1.0, 2.0, 3.0, 4.0)".to_string());
                probes.push((format!("vec_for_matrix_{pname}"), make_call(&m)));
            }
            BaseKind::DataFrame if !cols.is_empty() => {
                let mut m = base_args.clone();
                m.insert(
                    pname.clone(),
                    "data.frame(.xr_missing_col = 1.0)".to_string(),
                );
                probes.push((format!("missing_df_col_{pname}"), make_call(&m)));
            }
            _ => {}
        }
    }

    for a in &atoms {
        match a {
            ContractAtom::LenEq(pa, pb)
                if base_args.contains_key(pa) && base_args.contains_key(pb) =>
            {
                let mut m = base_args.clone();
                m.insert(pa.clone(), format!("c({0}, {0})", base_args[pa]));
                probes.push((format!("len_eq_recycling_{pa}_{pb}"), make_call(&m)));
            }
            ContractAtom::LenEqConst(pv, k) if base_args.contains_key(pv) && *k >= 1 => {
                let mut m = base_args.clone();
                m.insert(pv.clone(), format!("rep(1.0, {}L)", k + 1));
                probes.push((format!("len_eq_const_{pv}"), make_call(&m)));
            }
            ContractAtom::LenGe(pv, k) if base_args.contains_key(pv) && *k >= 1 => {
                let mut m = base_args.clone();
                m.insert(pv.clone(), format!("rep(1.0, {}L)", k - 1));
                probes.push((format!("len_ge_{pv}"), make_call(&m)));
            }
            ContractAtom::NoDim(pv) if base_args.contains_key(pv) => {
                let mut m = base_args.clone();
                m.insert(pv.clone(), format!("matrix({}, ncol = 1L)", base_args[pv]));
                probes.push((format!("nodim_matrix_{pv}"), make_call(&m)));
            }
            ContractAtom::ScalarCmp { var, op, bound } if base_args.contains_key(var) => {
                let mut m = base_args.clone();
                let bad = violating_val_for_cmp(*op, *bound);
                m.insert(var.clone(), format!("{bad:?}"));
                probes.push((format!("scalar_cmp_{var}"), make_call(&m)));
            }
            ContractAtom::ElemScalarCmp { vec_var, op, bound }
                if base_args.contains_key(vec_var) =>
            {
                let mut m = base_args.clone();
                let bad = violating_val_for_cmp(*op, *bound);
                m.insert(vec_var.clone(), format!("c({bad:?}, {bad:?})"));
                probes.push((format!("elem_cmp_{vec_var}"), make_call(&m)));
            }
            ContractAtom::LenEqMatDim {
                vec_var, mat_var, ..
            } if base_args.contains_key(vec_var) && base_args.contains_key(mat_var) => {
                let mut m = base_args.clone();
                m.insert(vec_var.clone(), format!("c({}, 1.0)", base_args[vec_var]));
                probes.push((
                    format!("mat_dim_mismatch_{vec_var}_{mat_var}"),
                    make_call(&m),
                ));
            }
            _ => {}
        }
    }

    if probes.is_empty() {
        None
    } else {
        Some((base_call, probes))
    }
}

/// Fuzzes declared parameter types and `# @requires` contracts for top-level functions in `source`.
pub fn fuzz_source_contracts(_file: &Path, source: &str) -> anyhow::Result<ContractFuzzReport> {
    let parsed = parse(source, RParserOptions::default());
    if parsed.has_errors() {
        return Ok(ContractFuzzReport {
            functions_tested: 0,
            probes_total: 0,
            probes_passed: 0,
            silent_holes: Vec::new(),
        });
    }
    let prog = lower_program(&parsed.syntax());
    let native_set: BTreeSet<u32> = prog.native_fns.iter().map(|(id, _)| id.0).collect();
    let pure_r = transpile_xr_to_pure_r(source)?;

    let mut r_checks = String::new();
    let mut functions_tested = 0usize;
    let mut probes_total = 0usize;

    for stmt in &prog.stmts {
        if let HirStmt::Expr(eid) = stmt
            && let HirExprKind::Assign { target, value, .. } = &prog.expr(*eid).kind
            && matches!(&prog.expr(*value).kind, HirExprKind::Function { .. })
            && let Some((base_call, probes)) =
                build_probes_for_fn(&prog, target, *value, native_set.contains(&value.0))
        {
            functions_tested += 1;
            probes_total += probes.len();
            r_checks.push_str(&format!(
                "base_ok <- tryCatch({{ {base_call}; TRUE }}, error = function(e) FALSE)\nif (base_ok) {{\n"
            ));
            for (pname, pcall) in probes {
                r_checks.push_str(&format!(
                    "  ok <- tryCatch({{ {pcall}; FALSE }}, error = function(e) TRUE)\n  if (!ok) cat(\"HOLE\\t{target}\\t{pname}\\treturned value instead of error\\n\")\n"
                ));
            }
            r_checks.push_str(&format!(
                "}} else {{\n  cat(\"SKIP\\t{target}\\tbaseline call failed\\n\")\n}}\n"
            ));
        }
    }

    if probes_total == 0 {
        return Ok(ContractFuzzReport {
            functions_tested,
            probes_total: 0,
            probes_passed: 0,
            silent_holes: Vec::new(),
        });
    }

    let tmp_dir = tempfile::tempdir()?;
    let pure_path = tmp_dir.path().join("fuzz_target.R");
    let driver_path = tmp_dir.path().join("fuzz_driver.R");
    fs::write(&pure_path, &pure_r)?;
    let driver = format!(
        "source({:?}, local = TRUE)\n{r_checks}cat(\"FUZZ_DONE\\n\")\n",
        pure_path.to_string_lossy()
    );
    fs::write(&driver_path, driver)?;

    let out = Command::new("Rscript")
        .arg("--vanilla")
        .arg(&driver_path)
        .output()?;
    if !out.status.success() {
        anyhow::bail!(
            "contract fuzzer Rscript failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    let stdout = String::from_utf8_lossy(&out.stdout);
    let mut silent_holes = Vec::new();
    for line in stdout.lines() {
        if let Some(rest) = line.strip_prefix("HOLE\t") {
            let mut parts = rest.splitn(3, '\t');
            let function = parts.next().unwrap_or("").to_string();
            let probe = parts.next().unwrap_or("").to_string();
            let detail = parts.next().unwrap_or("").to_string();
            silent_holes.push(ContractHole {
                function,
                probe,
                detail,
            });
        }
    }
    let probes_passed = probes_total.saturating_sub(silent_holes.len());
    Ok(ContractFuzzReport {
        functions_tested,
        probes_total,
        probes_passed,
        silent_holes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fuzzer_passes_contracted_fn_and_catches_missing_is_numeric_hole() {
        let good = r#"
# @native
# @requires length(x) == length(w), all(w >= 0.0)
good_nll <- function(x: Numeric!finite, w: Numeric!finite): Numeric {
  acc <- 0.0
  for (i in seq_along(x)) {
    acc <- acc + w[i] * x[i] * x[i]
  }
  acc
}
"#;
        let rep_good = fuzz_source_contracts(Path::new("good.xr"), good).expect("fuzz good");
        assert!(rep_good.probes_total >= 4);
        assert!(
            rep_good.silent_holes.is_empty(),
            "unexpected holes: {:?}",
            rep_good.silent_holes
        );

        let hole_src = r#"
bad_pure <- function(x: Numeric!finite): Numeric {
  sum(x)
}
"#;
        let rep_hole = fuzz_source_contracts(Path::new("hole.xr"), hole_src).expect("fuzz hole");
        assert!(
            rep_hole
                .silent_holes
                .iter()
                .any(|h| h.probe == "logical_for_numeric_x"),
            "expected logical_for_numeric_x hole, got {:?}",
            rep_hole.silent_holes
        );
    }
}
