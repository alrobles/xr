//! Cross-file package typechecking helpers (`M5`: `xr check <pkg_dir>`).

use xr_diagnostic::DiagnosticIr;
use xr_hir::{ExprId, HirExprKind, HirLitKind, HirProgram, HirStmt};

use crate::checker::{Checker, tier0_env};
use crate::types::XrType;

#[derive(Debug, Clone, Default)]
pub struct PackageSeedEnv {
    pub aliases: Vec<(String, XrType)>,
    pub bindings: Vec<(String, XrType)>,
    pub imported_packages: Vec<String>,
    pub imported_symbols: Vec<(String, String)>,
    pub extra_package_exports: Vec<(String, Vec<String>)>,
    pub extra_package_stubs: Vec<(String, Vec<(String, XrType)>)>,
}

#[derive(Debug, Clone)]
pub struct PackageCheckedFile {
    pub diagnostics: Vec<DiagnosticIr>,
    pub bindings: Vec<(String, XrType)>,
    pub aliases: Vec<(String, XrType)>,
    pub global_variables: Vec<String>,
}

#[must_use]
pub fn check_program_with_package_env(
    file: &str,
    source: &str,
    document_version: u64,
    prog: &HirProgram,
    seed: &PackageSeedEnv,
) -> PackageCheckedFile {
    let base = tier0_env();
    let mut checker = Checker::new(file, source, document_version, prog);
    checker.aliases = base.aliases.clone();
    checker.env = base.bindings.clone();
    for (pkg, stubs) in &seed.extra_package_stubs {
        checker.extra_stubs.insert(pkg.clone(), stubs.clone());
    }

    for pkg in &seed.imported_packages {
        if let Some(stubs) = checker.extra_stubs.get(pkg).cloned() {
            for (sym, ty) in stubs {
                checker.env.insert(sym, ty);
            }
        } else if let Some(stubs) = crate::cran_stubs::lookup_package_stubs(pkg) {
            for (sym, ty) in stubs {
                checker.env.insert(sym.clone(), ty.clone());
            }
        } else if let Some((_, exports)) = seed.extra_package_exports.iter().find(|(p, _)| p == pkg)
        {
            for sym in exports {
                checker.env.entry(sym.clone()).or_insert(XrType::Dynamic);
            }
        }
    }

    for (pkg, sym) in &seed.imported_symbols {
        if let Some((_, ty)) = checker
            .extra_stubs
            .get(pkg)
            .and_then(|s| s.iter().find(|(n, _)| n == sym))
            .cloned()
        {
            checker.env.insert(sym.clone(), ty);
        } else if let Some(ty) = crate::cran_stubs::lookup_package_symbol(pkg, sym) {
            checker.env.insert(sym.clone(), ty);
        } else if seed
            .extra_package_exports
            .iter()
            .any(|(p, syms)| p == pkg && syms.iter().any(|s| s == sym))
        {
            checker.env.entry(sym.clone()).or_insert(XrType::Dynamic);
        }
    }

    for (name, ty) in &seed.aliases {
        checker.aliases.insert(name.clone(), ty.clone());
    }
    for (name, ty) in &seed.bindings {
        checker.env.insert(name.clone(), ty.clone());
    }

    let global_variables = collect_global_variables(prog, source);
    for gv in &global_variables {
        checker.env.entry(gv.clone()).or_insert(XrType::Dynamic);
        checker
            .binding_states
            .entry(gv.clone())
            .or_insert(crate::lattice::BindingState::Defined);
    }

    checker.check_stmts(&prog.stmts);
    crate::native_check::validate_native_program(&mut checker);

    let mut seen_bindings = Vec::new();
    let mut seen_aliases = Vec::new();
    for stmt in &prog.stmts {
        match stmt {
            HirStmt::TypeDecl { name, .. } => {
                if !seen_aliases.contains(name) {
                    seen_aliases.push(name.clone());
                }
            }
            HirStmt::Expr(expr_id) => {
                if let HirExprKind::Assign { target, .. } = &prog.expr(*expr_id).kind
                    && !seen_bindings.contains(target)
                {
                    seen_bindings.push(target.clone());
                }
            }
        }
    }

    let bindings = seen_bindings
        .into_iter()
        .filter_map(|name| checker.env.get(&name).cloned().map(|ty| (name, ty)))
        .collect();
    let aliases = seen_aliases
        .into_iter()
        .filter_map(|name| checker.aliases.get(&name).cloned().map(|ty| (name, ty)))
        .collect();

    PackageCheckedFile {
        diagnostics: checker.diagnostics,
        bindings,
        aliases,
        global_variables,
    }
}

#[must_use]
pub fn collect_global_variables(prog: &HirProgram, source: &str) -> Vec<String> {
    let mut out = Vec::new();
    collect_gv_stmts(prog, source, &prog.stmts, &mut out);
    out
}

fn collect_gv_stmts(prog: &HirProgram, source: &str, stmts: &[HirStmt], out: &mut Vec<String>) {
    for stmt in stmts {
        if let HirStmt::Expr(eid) = stmt {
            collect_gv_expr(prog, source, *eid, out);
        }
    }
}

fn collect_gv_expr(prog: &HirProgram, source: &str, expr_id: ExprId, out: &mut Vec<String>) {
    match &prog.expr(expr_id).kind {
        HirExprKind::Block(stmts) => collect_gv_stmts(prog, source, stmts, out),
        HirExprKind::If {
            then_branch,
            else_branch,
            ..
        } => {
            collect_gv_expr(prog, source, *then_branch, out);
            if let Some(eb) = else_branch {
                collect_gv_expr(prog, source, *eb, out);
            }
        }
        HirExprKind::Call { callee, args, .. } => {
            let is_gv = match &prog.expr(*callee).kind {
                HirExprKind::Ident(name) => name == "globalVariables",
                HirExprKind::NamespaceRef { package, symbol } => {
                    package == "utils" && symbol == "globalVariables"
                }
                _ => false,
            };
            if is_gv && let Some(names_eid) = select_gv_names_arg(args) {
                extract_gv_strings(prog, source, names_eid, out);
            }
        }
        _ => {}
    }
}

fn select_gv_names_arg(args: &[xr_hir::HirCallArg]) -> Option<ExprId> {
    args.iter()
        .find(|a| a.name.as_deref() == Some("names"))
        .or_else(|| args.iter().find(|a| a.name.is_none()))
        .and_then(|a| a.value)
}

fn extract_gv_strings(prog: &HirProgram, source: &str, expr_id: ExprId, out: &mut Vec<String>) {
    let expr = prog.expr(expr_id);
    match &expr.kind {
        HirExprKind::Literal(HirLitKind::Str { is_na: false }) => {
            if let Some(name) = unquote_str_slice(source, expr.range)
                && !out.contains(&name)
            {
                out.push(name);
            }
        }
        HirExprKind::Call { callee, args, .. } => {
            let is_c = match &prog.expr(*callee).kind {
                HirExprKind::Ident(name) => name == "c",
                HirExprKind::NamespaceRef { package, symbol } => package == "base" && symbol == "c",
                _ => false,
            };
            if is_c {
                for arg in args {
                    if let Some(val) = arg.value {
                        let arg_expr = prog.expr(val);
                        if matches!(
                            arg_expr.kind,
                            HirExprKind::Literal(HirLitKind::Str { is_na: false })
                        ) && let Some(name) = unquote_str_slice(source, arg_expr.range)
                            && !out.contains(&name)
                        {
                            out.push(name);
                        }
                    }
                }
            }
        }
        _ => {}
    }
}

fn unquote_str_slice(source: &str, range: xr_syntax::TextRange) -> Option<String> {
    let raw = source
        .get(usize::from(range.start())..usize::from(range.end()))?
        .trim();
    let inner = raw
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .or_else(|| raw.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')))?;
    (!inner.is_empty()).then(|| inner.to_string())
}

#[must_use]
pub fn infer_subset_result(
    prog: &HirProgram,
    source: &str,
    base_ty: &XrType,
    double_bracket: bool,
    args: &[ExprId],
) -> XrType {
    if !double_bracket {
        return base_ty.strip_na_refinement();
    }
    match base_ty {
        XrType::DataFrame(schema) | XrType::Record { schema, .. } => {
            if args.len() == 1 {
                let expr = prog.expr(args[0]);
                if matches!(expr.kind, HirExprKind::Literal(HirLitKind::Str { .. }))
                    && let Some(raw) =
                        source.get(usize::from(expr.range.start())..usize::from(expr.range.end()))
                {
                    let trimmed = raw.trim();
                    let col = trimmed
                        .strip_prefix('"')
                        .and_then(|s| s.strip_suffix('"'))
                        .or_else(|| {
                            trimmed
                                .strip_prefix('\'')
                                .and_then(|s| s.strip_suffix('\''))
                        });
                    if let Some(col_name) = col
                        && let Some((_, ty)) = schema.fields.iter().find(|(c, _)| c == col_name)
                    {
                        return ty.clone();
                    }
                }
            }
            XrType::Dynamic
        }
        XrType::Matrix(elem) => (**elem).clone(),
        XrType::Numeric(_) | XrType::Integer(_) | XrType::Logical(_) | XrType::Character(_) => {
            base_ty.strip_na_refinement()
        }
        _ => XrType::Dynamic,
    }
}
