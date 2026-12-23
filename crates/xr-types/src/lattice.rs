//! Flow-sensitive type lattice (`lub` / `phi-join`), type-name spellcheck (`XR0106`),
//! and local `:`/`->` type-annotation detection (`XR0005`).

use rustc_hash::FxHashMap;
use xr_diagnostic::{
    CandidateFix, Certainty, CompilerPhase, DiagnosticFacts, DiagnosticIr, FactType,
    FixApplicability, ResolutionMode, Severity, SourceLineIndex, SymbolKind, TextEdit,
};
use xr_syntax::TextRange;

use crate::types::{NaRefinement, RowPresence, RowSchema, XrType};

/// 3-valued binding state for `XR0301` / `XR0307` control-flow initialization tracking.
/// Absence from the state map represents `Undefined`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BindingState {
    Defined,
    MaybeUndefined,
}

pub type BindingEnvPair<'a> = (
    &'a FxHashMap<String, XrType>,
    &'a FxHashMap<String, BindingState>,
);

#[must_use]
pub fn join_binding_states(
    before_env: &FxHashMap<String, XrType>,
    before_states: &FxHashMap<String, BindingState>,
    then_env: &FxHashMap<String, XrType>,
    then_states: &FxHashMap<String, BindingState>,
    else_pair: Option<BindingEnvPair<'_>>,
) -> FxHashMap<String, BindingState> {
    let mut out = FxHashMap::default();
    let state_in = |env: &FxHashMap<String, XrType>,
                    states: &FxHashMap<String, BindingState>,
                    k: &str|
     -> Option<BindingState> {
        env.contains_key(k)
            .then(|| states.get(k).copied().unwrap_or(BindingState::Defined))
    };

    if let Some((else_env, else_states)) = else_pair {
        let mut keys: Vec<&String> = then_env.keys().chain(else_env.keys()).collect();
        keys.sort();
        keys.dedup();
        for k in keys {
            if state_in(before_env, before_states, k) == Some(BindingState::Defined) {
                out.insert(k.clone(), BindingState::Defined);
                continue;
            }
            let s = match (
                state_in(then_env, then_states, k),
                state_in(else_env, else_states, k),
            ) {
                (Some(BindingState::Defined), Some(BindingState::Defined)) => BindingState::Defined,
                _ => BindingState::MaybeUndefined,
            };
            out.insert(k.clone(), s);
        }
    } else {
        for k in then_env.keys() {
            if state_in(before_env, before_states, k) == Some(BindingState::Defined) {
                out.insert(k.clone(), BindingState::Defined);
            } else {
                out.insert(k.clone(), BindingState::MaybeUndefined);
            }
        }
    }
    out
}

pub const KNOWN_BUILTIN_TYPES: &[&str] = &[
    "Numeric",
    "Double",
    "Integer",
    "Logical",
    "Character",
    "DataFrame",
    "Matrix",
    "Vector",
    "Formula",
    "Scoped",
    "S3",
    "Dynamic",
    "Any",
    "List",
    "Function",
    "Environment",
    "Raw",
    "Complex",
    "Null",
    "NULL",
];

fn join_na(a: NaRefinement, b: NaRefinement) -> NaRefinement {
    a.join(b)
}

/// Least upper bound (`join`) of two `XrType`s in the gradual type lattice.
#[must_use]
pub fn lub(a: &XrType, b: &XrType) -> XrType {
    if a == b {
        return a.clone();
    }
    if matches!(a, XrType::Dynamic) || matches!(b, XrType::Dynamic) {
        return XrType::Dynamic;
    }
    if matches!(a, XrType::Null) && matches!(b, XrType::Null) {
        return XrType::Null;
    }
    if matches!(a, XrType::Null) {
        return XrType::Nullable(Box::new(b.make_non_null()));
    }
    if matches!(b, XrType::Null) {
        return XrType::Nullable(Box::new(a.make_non_null()));
    }
    if let XrType::Nullable(inner_a) = a {
        return XrType::Nullable(Box::new(lub(inner_a, &b.make_non_null())));
    }
    if let XrType::Nullable(inner_b) = b {
        return XrType::Nullable(Box::new(lub(&a.make_non_null(), inner_b)));
    }
    match (a, b) {
        (XrType::Integer(na1), XrType::Integer(na2)) => XrType::Integer(join_na(*na1, *na2)),
        (XrType::Numeric(na1), XrType::Numeric(na2))
        | (XrType::Numeric(na1), XrType::Integer(na2))
        | (XrType::Integer(na1), XrType::Numeric(na2)) => XrType::Numeric(join_na(*na1, *na2)),
        (XrType::Logical(na1), XrType::Logical(na2)) => XrType::Logical(join_na(*na1, *na2)),
        (XrType::Character(na1), XrType::Character(na2)) => XrType::Character(join_na(*na1, *na2)),
        (XrType::Matrix(e1), XrType::Matrix(e2)) => XrType::Matrix(Box::new(lub(e1, e2))),
        (XrType::DataFrame(r1), XrType::DataFrame(r2)) => {
            let mut fields = Vec::new();
            for (col, t1) in &r1.fields {
                if let RowPresence::Present(t2) = r2.lookup(col) {
                    fields.push((col.clone(), lub(t1, t2)));
                }
            }
            let open_row_var = if r1.open_row_var.is_some()
                || r2.open_row_var.is_some()
                || r1.fields.len() != fields.len()
                || r2.fields.len() != fields.len()
            {
                Some(None)
            } else {
                None
            };
            XrType::DataFrame(RowSchema {
                fields,
                open_row_var,
            })
        }
        (
            XrType::Record {
                s3_class: c1,
                schema: r1,
            },
            XrType::Record {
                s3_class: c2,
                schema: r2,
            },
        ) => {
            let s3_class = if c1 == c2 { c1.clone() } else { None };
            let mut fields = Vec::new();
            for (col, t1) in &r1.fields {
                if let RowPresence::Present(t2) = r2.lookup(col) {
                    fields.push((col.clone(), lub(t1, t2)));
                }
            }
            let open_row_var = if r1.open_row_var.is_some()
                || r2.open_row_var.is_some()
                || r1.fields.len() != fields.len()
                || r2.fields.len() != fields.len()
            {
                Some(None)
            } else {
                None
            };
            if s3_class.is_none() && fields.is_empty() {
                XrType::Dynamic
            } else {
                XrType::Record {
                    s3_class,
                    schema: RowSchema {
                        fields,
                        open_row_var,
                    },
                }
            }
        }
        (XrType::Formula, XrType::TypedFormula { .. })
        | (XrType::TypedFormula { .. }, XrType::Formula)
        | (XrType::Formula, XrType::Formula)
        | (XrType::TypedFormula { .. }, XrType::TypedFormula { .. }) => XrType::Formula,
        (XrType::Function(f1), XrType::Function(f2)) if f1 == f2 => XrType::Function(f1.clone()),
        _ => XrType::Dynamic,
    }
}

/// Flow-sensitive `phi-join` over lexical environments after `if / else` or one-armed `if`.
#[must_use]
pub fn join_if_envs(
    before: &FxHashMap<String, XrType>,
    then_env: &FxHashMap<String, XrType>,
    else_env: Option<&FxHashMap<String, XrType>>,
    ascribed: &FxHashMap<String, XrType>,
) -> FxHashMap<String, XrType> {
    let mut out = before.clone();

    if let Some(ee) = else_env {
        for (k, then_ty) in then_env {
            if let Some(locked) = ascribed.get(k) {
                out.insert(k.clone(), locked.clone());
            } else if let Some(else_ty) = ee.get(k) {
                out.insert(k.clone(), lub(then_ty, else_ty));
            } else {
                out.insert(k.clone(), then_ty.clone());
            }
        }
        for (k, else_ty) in ee {
            if !then_env.contains_key(k) {
                if let Some(locked) = ascribed.get(k) {
                    out.insert(k.clone(), locked.clone());
                } else {
                    out.insert(k.clone(), else_ty.clone());
                }
            }
        }
    } else {
        for (k, then_ty) in then_env {
            if let Some(locked) = ascribed.get(k) {
                out.insert(k.clone(), locked.clone());
            } else if let Some(prev_ty) = before.get(k) {
                out.insert(k.clone(), lub(prev_ty, then_ty));
            } else {
                out.insert(k.clone(), then_ty.clone());
            }
        }
    }
    out
}

/// Suggests a canonical `xr` type name for an unknown or misspelled type identifier (`XR0106`).
#[must_use]
pub fn suggest_type_name(name: &str, aliases: &FxHashMap<String, XrType>) -> Option<String> {
    let lower = name.to_ascii_lowercase();
    match lower.as_str() {
        "float" | "float64" | "float32" | "f64" | "f32" | "number" | "num" | "real" => {
            return Some("Numeric".to_string());
        }
        "int" | "int32" | "int64" | "i32" | "i64" => return Some("Integer".to_string()),
        "bool" | "boolean" => return Some("Logical".to_string()),
        "str" | "string" => return Some("Character".to_string()),
        "dataframe" | "tibble" | "data.frame" => return Some("DataFrame".to_string()),
        _ => {}
    }

    let mut best: Option<(usize, String)> = None;
    for candidate in KNOWN_BUILTIN_TYPES
        .iter()
        .copied()
        .chain(aliases.keys().map(String::as_str))
    {
        let dist = str_levenshtein(&lower, &candidate.to_ascii_lowercase());
        if dist <= 2 && best.as_ref().is_none_or(|(d, _)| dist < *d) {
            best = Some((dist, candidate.to_string()));
        }
    }
    best.map(|(_, s)| s)
}

/// Emits `XR0106` when an unknown type identifier is used in an `xr` type annotation.
#[allow(clippy::too_many_arguments)]
pub fn emit_unknown_type_diag(
    file: &str,
    index: &SourceLineIndex<'_>,
    document_version: u64,
    name: &str,
    range: TextRange,
    aliases: &FxHashMap<String, XrType>,
    diagnostics: &mut Vec<DiagnosticIr>,
) {
    let span = index.span_for_range(file, range);
    let fixes = suggest_type_name(name, aliases)
        .map(|suggestion| {
            vec![CandidateFix {
                title: format!("Replace unknown type '{name}' with '{suggestion}'"),
                applicability: FixApplicability::MachineApplicable,
                preserves_comments: true,
                edits: vec![TextEdit {
                    span: span.clone(),
                    replacement: suggestion,
                }],
            }]
        })
        .unwrap_or_default();

    diagnostics.push(DiagnosticIr::with_fixes(
        "XR0106",
        Severity::Error,
        CompilerPhase::Typecheck,
        document_version,
        format!("Unknown type '{name}' in xr type annotation"),
        span,
        Vec::new(),
        DiagnosticFacts {
            fact_type: FactType::TypeMismatch,
            symbol_kind: SymbolKind::Unknown,
            resolution_mode: ResolutionMode::Lexical,
            certainty: Certainty::ProvenClosedProfile,
            expected: Some("known xr type or alias".to_string()),
            found: Some(name.to_string()),
            column: None,
            symbol: Some(name.to_string()),
            detail: None,
        },
        fixes,
    ));
}

/// Returns `true` when `ident` is a known built-in type, alias, or common type-name misspelling.
#[must_use]
pub fn is_probable_type_ident(ident: &str, aliases: &FxHashMap<String, XrType>) -> bool {
    KNOWN_BUILTIN_TYPES.contains(&ident)
        || aliases.contains_key(ident)
        || suggest_type_name(ident, aliases).is_some()
}

fn str_levenshtein(a: &str, b: &str) -> usize {
    let b_chars: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b_chars.len()).collect();
    let mut curr = vec![0; b_chars.len() + 1];
    for (i, ca) in a.chars().enumerate() {
        curr[0] = i + 1;
        for (j, cb) in b_chars.iter().enumerate() {
            let cost = usize::from(ca != *cb);
            curr[j + 1] = (curr[j] + 1).min(prev[j + 1] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[b_chars.len()]
}
