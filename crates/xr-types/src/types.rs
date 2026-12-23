//! Gradual type domain, trivalent DataFrame `RowSchema`, and assignability rules.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Nullability {
    NonNull,
    Nullable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum NaRefinement {
    MayContainNa,
    NoNa,
    Finite,
}

impl NaRefinement {
    #[must_use]
    pub const fn has_no_na(self) -> bool {
        matches!(self, Self::NoNa | Self::Finite)
    }

    #[must_use]
    pub const fn is_finite(self) -> bool {
        matches!(self, Self::Finite)
    }

    #[must_use]
    pub const fn join(self, other: Self) -> Self {
        match (self, other) {
            (Self::Finite, Self::Finite) => Self::Finite,
            (Self::NoNa | Self::Finite, Self::NoNa | Self::Finite) => Self::NoNa,
            _ => Self::MayContainNa,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RowPresence<T> {
    Present(T),
    Absent,
    UnknownInOpenRow,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RowSchema {
    pub fields: Vec<(String, XrType)>,
    pub open_row_var: Option<Option<String>>,
}

impl RowSchema {
    #[must_use]
    pub fn lookup(&self, col: &str) -> RowPresence<&XrType> {
        if let Some((_, ty)) = self.fields.iter().find(|(name, _)| name == col) {
            return RowPresence::Present(ty);
        }
        if self.open_row_var.is_some() {
            RowPresence::UnknownInOpenRow
        } else {
            RowPresence::Absent
        }
    }

    #[must_use]
    pub fn closest_column(&self, missing: &str) -> Option<&str> {
        self.fields
            .iter()
            .filter_map(|(name, _)| {
                let d = levenshtein(name, missing);
                (d <= 2).then_some((d, name.as_str()))
            })
            .min_by_key(|(d, _)| *d)
            .map(|(_, name)| name)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FnParamSig {
    pub name: String,
    pub ty: XrType,
    pub has_default: bool,
    pub is_dots: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FnSig {
    pub params: Vec<FnParamSig>,
    pub ret: Box<XrType>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum XrType {
    Dynamic,
    Null,
    Logical(NaRefinement),
    Integer(NaRefinement),
    Numeric(NaRefinement),
    Character(NaRefinement),
    Nullable(Box<XrType>),
    Matrix(Box<XrType>),
    DataFrame(RowSchema),
    Record {
        s3_class: Option<String>,
        schema: RowSchema,
    },
    Formula,
    TypedFormula {
        response: Box<XrType>,
        terms: Box<XrType>,
        data: Box<XrType>,
    },
    Scoped {
        value: Box<XrType>,
        data: Box<XrType>,
    },
    TypeVar(String),
    Function(FnSig),
}

impl XrType {
    #[must_use]
    pub fn display_name(&self) -> String {
        match self {
            Self::Dynamic => "Dynamic".to_string(),
            Self::Null => "NULL".to_string(),
            Self::Logical(NaRefinement::Finite) => "Logical!finite".to_string(),
            Self::Logical(NaRefinement::NoNa) => "Logical!na".to_string(),
            Self::Logical(NaRefinement::MayContainNa) => "Logical".to_string(),
            Self::Integer(NaRefinement::Finite) => "Integer!finite".to_string(),
            Self::Integer(NaRefinement::NoNa) => "Integer!na".to_string(),
            Self::Integer(NaRefinement::MayContainNa) => "Integer".to_string(),
            Self::Numeric(NaRefinement::Finite) => "Numeric!finite".to_string(),
            Self::Numeric(NaRefinement::NoNa) => "Numeric!na".to_string(),
            Self::Numeric(NaRefinement::MayContainNa) => "Numeric".to_string(),
            Self::Character(NaRefinement::Finite) => "Character!finite".to_string(),
            Self::Character(NaRefinement::NoNa) => "Character!na".to_string(),
            Self::Character(NaRefinement::MayContainNa) => "Character".to_string(),
            Self::Nullable(inner) => format!("{}?", inner.display_name()),
            Self::Matrix(inner) => format!("Matrix<{}>", inner.display_name()),
            Self::DataFrame(row) => {
                let open = if row.open_row_var.is_some() {
                    ", .."
                } else {
                    ""
                };
                format!("DataFrame<{{ {} cols{open} }}>", row.fields.len())
            }
            Self::Record { s3_class, schema } => {
                let open = if schema.open_row_var.is_some() {
                    ", .."
                } else {
                    ""
                };
                match s3_class {
                    Some(cls) if schema.fields.is_empty() && schema.open_row_var.is_some() => {
                        format!("S3<\"{cls}\">")
                    }
                    Some(cls) => {
                        format!("S3<\"{cls}\", {{ {} fields{open} }}>", schema.fields.len())
                    }
                    None if schema.fields.is_empty() && schema.open_row_var.is_some() => {
                        "List".to_string()
                    }
                    None => format!("List<{{ {} fields{open} }}>", schema.fields.len()),
                }
            }
            Self::Formula => "Formula".to_string(),
            Self::TypedFormula {
                response,
                terms,
                data,
            } => format!(
                "Formula<{}, {}, in {}>",
                response.display_name(),
                terms.display_name(),
                data.display_name()
            ),
            Self::Scoped { value, data } => {
                format!("Scoped<{}, {}>", value.display_name(), data.display_name())
            }
            Self::TypeVar(name) => name.clone(),
            Self::Function(_) => "Function".to_string(),
        }
    }

    #[must_use]
    pub fn detailed_schema_name(&self) -> String {
        match self {
            Self::DataFrame(row) if row.fields.len() <= 8 => {
                let cols = format_row_fields(row, false);
                format!("DataFrame<{{ {cols} }}>")
            }
            Self::Record { s3_class, schema } if schema.fields.len() <= 8 => match s3_class {
                Some(cls) if schema.fields.is_empty() && schema.open_row_var.is_some() => {
                    format!("S3<\"{cls}\">")
                }
                Some(cls) => {
                    let cols = format_row_fields(schema, false);
                    format!("S3<\"{cls}\", {{ {cols} }}>")
                }
                None if schema.fields.is_empty() && schema.open_row_var.is_some() => {
                    "List".to_string()
                }
                None => {
                    let cols = format_row_fields(schema, false);
                    format!("List<{{ {cols} }}>")
                }
            },
            _ => self.display_name(),
        }
    }

    /// Renders a valid, re-parseable `.d.xr` type expression for stub generation.
    #[must_use]
    pub fn stub_type_syntax(&self) -> String {
        match self {
            Self::Nullable(inner) => format!("{}?", inner.stub_type_syntax()),
            Self::Matrix(inner) => format!("Matrix<{}>", inner.stub_type_syntax()),
            Self::DataFrame(row) => {
                let cols = format_row_fields(row, true);
                if cols.is_empty() {
                    "DataFrame".to_string()
                } else {
                    format!("DataFrame<{{ {cols} }}>")
                }
            }
            Self::Record { s3_class, schema } => match s3_class {
                Some(cls) if schema.fields.is_empty() && schema.open_row_var.is_some() => {
                    format!("S3<\"{cls}\">")
                }
                Some(cls) => {
                    let cols = format_row_fields(schema, true);
                    format!("S3<\"{cls}\", {{ {cols} }}>")
                }
                None if schema.fields.is_empty() && schema.open_row_var.is_some() => {
                    "List".to_string()
                }
                None => {
                    let cols = format_row_fields(schema, true);
                    format!("List<{{ {cols} }}>")
                }
            },
            Self::Function(_) => "Function".to_string(),
            _ => self.display_name(),
        }
    }

    #[must_use]
    pub fn strip_na_refinement(&self) -> Self {
        match self {
            Self::Logical(_) => Self::Logical(NaRefinement::MayContainNa),
            Self::Integer(_) => Self::Integer(NaRefinement::MayContainNa),
            Self::Numeric(_) => Self::Numeric(NaRefinement::MayContainNa),
            Self::Character(_) => Self::Character(NaRefinement::MayContainNa),
            Self::Nullable(inner) => Self::Nullable(Box::new(inner.strip_na_refinement())),
            Self::Matrix(inner) => Self::Matrix(Box::new(inner.strip_na_refinement())),
            other => other.clone(),
        }
    }

    #[must_use]
    pub fn make_non_null(&self) -> Self {
        match self {
            Self::Nullable(inner) => (**inner).clone(),
            other => other.clone(),
        }
    }

    #[must_use]
    pub fn make_no_na(&self) -> Self {
        match self {
            Self::Logical(r) => Self::Logical(if r.is_finite() {
                NaRefinement::Finite
            } else {
                NaRefinement::NoNa
            }),
            Self::Integer(r) => Self::Integer(if r.is_finite() {
                NaRefinement::Finite
            } else {
                NaRefinement::NoNa
            }),
            Self::Numeric(r) => Self::Numeric(if r.is_finite() {
                NaRefinement::Finite
            } else {
                NaRefinement::NoNa
            }),
            Self::Character(_) => Self::Character(NaRefinement::NoNa),
            Self::Matrix(inner) => Self::Matrix(Box::new(inner.make_no_na())),
            other => other.clone(),
        }
    }

    #[must_use]
    pub fn make_finite(&self) -> Self {
        match self {
            Self::Logical(_) => Self::Logical(NaRefinement::NoNa),
            Self::Integer(_) => Self::Integer(NaRefinement::NoNa),
            Self::Numeric(_) => Self::Numeric(NaRefinement::Finite),
            Self::Character(_) => Self::Character(NaRefinement::NoNa),
            Self::Matrix(inner) => Self::Matrix(Box::new(inner.make_finite())),
            other => other.clone(),
        }
    }

    #[must_use]
    pub fn is_nullable(&self) -> bool {
        matches!(self, Self::Null | Self::Nullable(_))
    }

    #[must_use]
    pub fn requires_no_na(&self) -> bool {
        matches!(
            self,
            Self::Logical(r) | Self::Integer(r) | Self::Numeric(r) | Self::Character(r)
            if r.has_no_na()
        )
    }

    #[must_use]
    pub fn requires_finite(&self) -> bool {
        match self {
            Self::Numeric(r) => r.is_finite(),
            Self::Integer(r) | Self::Logical(r) => r.has_no_na(),
            Self::Matrix(inner) => inner.requires_finite(),
            _ => false,
        }
    }

    #[must_use]
    pub fn may_contain_na(&self) -> bool {
        matches!(
            self,
            Self::Logical(NaRefinement::MayContainNa)
                | Self::Integer(NaRefinement::MayContainNa)
                | Self::Numeric(NaRefinement::MayContainNa)
                | Self::Character(NaRefinement::MayContainNa)
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssignMismatch {
    Ok,
    NullableIntoNonNull,
    NaIntoNoNa,
    Incompatible,
}

#[must_use]
pub fn check_assignable(expected: &XrType, found: &XrType) -> AssignMismatch {
    if matches!(expected, XrType::Dynamic) || matches!(found, XrType::Dynamic) {
        return AssignMismatch::Ok;
    }
    if let XrType::Nullable(exp_inner) = expected {
        if matches!(found, XrType::Null) {
            return AssignMismatch::Ok;
        }
        let f_inner = found.make_non_null();
        return check_assignable(exp_inner, &f_inner);
    }
    if found.is_nullable() {
        return AssignMismatch::NullableIntoNonNull;
    }
    match (expected, found) {
        (XrType::Numeric(_), XrType::Integer(_))
        | (XrType::Numeric(_), XrType::Numeric(_))
        | (XrType::Numeric(_), XrType::Logical(_)) => {
            if (expected.requires_finite() && !found.requires_finite())
                || (expected.requires_no_na() && found.may_contain_na())
            {
                AssignMismatch::NaIntoNoNa
            } else {
                AssignMismatch::Ok
            }
        }
        (XrType::Numeric(_), XrType::Matrix(inner)) => check_assignable(expected, inner),
        (XrType::Numeric(_), XrType::DataFrame(row)) if !row.fields.is_empty() => {
            for (_, f_ty) in &row.fields {
                let sub = check_assignable(expected, f_ty);
                if sub != AssignMismatch::Ok {
                    return sub;
                }
            }
            AssignMismatch::Ok
        }
        (XrType::Integer(_), XrType::Integer(_))
        | (XrType::Logical(_), XrType::Logical(_))
        | (XrType::Character(_), XrType::Character(_)) => {
            if expected.requires_no_na() && found.may_contain_na() {
                AssignMismatch::NaIntoNoNa
            } else {
                AssignMismatch::Ok
            }
        }
        (XrType::TypeVar(_), _) | (_, XrType::TypeVar(_)) => AssignMismatch::Ok,
        (XrType::Formula, XrType::Formula)
        | (XrType::Formula, XrType::TypedFormula { .. })
        | (XrType::TypedFormula { .. }, XrType::Formula)
        | (XrType::Function(_), XrType::Function(_)) => AssignMismatch::Ok,
        (
            XrType::TypedFormula {
                response: er,
                terms: et,
                data: ed,
            },
            XrType::TypedFormula {
                response: fr,
                terms: ft,
                data: fd,
            },
        ) => {
            let r = check_assignable(er, fr);
            if r != AssignMismatch::Ok {
                return r;
            }
            let t = check_assignable(et, ft);
            if t != AssignMismatch::Ok {
                return t;
            }
            // Context `in D` is contravariant in the DataFrame row contract
            check_assignable(fd, ed)
        }
        (XrType::Scoped { value, .. }, other) => check_assignable(value, other),
        (other, XrType::Scoped { value, .. }) => check_assignable(other, value),
        (XrType::Matrix(exp_inner), XrType::Matrix(f_inner)) => {
            check_assignable(exp_inner, f_inner)
        }
        (XrType::DataFrame(exp_row), XrType::DataFrame(f_row)) => {
            check_row_schema_assignable(exp_row, f_row)
        }
        (
            XrType::Record {
                s3_class: exp_cls,
                schema: exp_row,
            },
            XrType::Record {
                s3_class: f_cls,
                schema: f_row,
            },
        ) => {
            if let Some(ec) = exp_cls
                && f_cls.as_deref() != Some(ec.as_str())
            {
                return AssignMismatch::Incompatible;
            }
            check_row_schema_assignable(exp_row, f_row)
        }
        (
            XrType::Record {
                s3_class: None,
                schema: exp_row,
            },
            XrType::DataFrame(f_row),
        ) => check_row_schema_assignable(exp_row, f_row),
        _ => AssignMismatch::Incompatible,
    }
}

fn check_row_schema_assignable(exp_row: &RowSchema, f_row: &RowSchema) -> AssignMismatch {
    for (name, exp_ty) in &exp_row.fields {
        match f_row.lookup(name) {
            RowPresence::Present(f_ty) => {
                let sub = check_assignable(exp_ty, f_ty);
                if sub != AssignMismatch::Ok {
                    return sub;
                }
            }
            RowPresence::Absent => return AssignMismatch::Incompatible,
            RowPresence::UnknownInOpenRow => {}
        }
    }
    AssignMismatch::Ok
}

fn format_row_fields(row: &RowSchema, for_stub: bool) -> String {
    let mut parts: Vec<String> = row
        .fields
        .iter()
        .map(|(name, ty)| {
            let ty_str = if for_stub {
                ty.stub_type_syntax()
            } else {
                ty.display_name()
            };
            format!("{name}: {ty_str}")
        })
        .collect();
    if let Some(ref tail) = row.open_row_var {
        match tail {
            Some(v) if for_stub => parts.push(format!("..{v}")),
            _ => parts.push("..".to_string()),
        }
    }
    parts.join(", ")
}

fn levenshtein(a: &str, b: &str) -> usize {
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
