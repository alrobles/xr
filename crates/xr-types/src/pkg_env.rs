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
    }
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
        XrType::DataFrame(schema) => {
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
