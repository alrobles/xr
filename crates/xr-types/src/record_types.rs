//! Structural `List<{...}>` and `S3<"class", {...}>` record typechecking helpers (`v0.7.0`).

use xr_diagnostic::{
    CandidateFix, Certainty, CompilerPhase, DiagnosticFacts, DiagnosticIr, FactType,
    FixApplicability, ResolutionMode, Severity, SymbolKind, TextEdit,
};
use xr_hir::{ExprId, HirExprKind};
use xr_syntax::TextRange;

use crate::checker::Checker;
use crate::types::{RowPresence, RowSchema, XrType};

impl Checker<'_> {
    pub(crate) fn apply_assign_column(&mut self, base: ExprId, column: &str, rhs_ty: &XrType) {
        let HirExprKind::Ident(var_name) = &self.prog.expr(base).kind else {
            return;
        };
        match self.env.get(var_name).cloned() {
            Some(XrType::DataFrame(mut schema)) => {
                upsert_schema_field(&mut schema, column, rhs_ty);
                self.env.insert(var_name.clone(), XrType::DataFrame(schema));
            }
            Some(XrType::Record {
                s3_class,
                mut schema,
            }) => {
                upsert_schema_field(&mut schema, column, rhs_ty);
                self.env
                    .insert(var_name.clone(), XrType::Record { s3_class, schema });
            }
            _ => {}
        }
    }

    pub(crate) fn check_extract_dollar(
        &mut self,
        base_ty: &XrType,
        column: &str,
        col_range: TextRange,
    ) -> XrType {
        let (schema, container_label) = match base_ty {
            XrType::DataFrame(schema) => (schema, "DataFrame"),
            XrType::Record { schema, .. } => (schema, "List/S3 record"),
            _ => return XrType::Dynamic,
        };
        match schema.lookup(column) {
            RowPresence::Present(ty) => ty.clone(),
            RowPresence::UnknownInOpenRow => XrType::Dynamic,
            RowPresence::Absent => {
                let span = self.index.span_for_range(self.file, col_range);
                let fixes = schema
                    .closest_column(column)
                    .map(|suggestion| {
                        vec![CandidateFix {
                            title: format!("Replace absent field '{column}' with '{suggestion}'"),
                            applicability: FixApplicability::MachineApplicable,
                            preserves_comments: true,
                            edits: vec![TextEdit {
                                span: span.clone(),
                                replacement: suggestion.to_string(),
                            }],
                        }]
                    })
                    .unwrap_or_default();

                self.diagnostics.push(DiagnosticIr::with_fixes(
                    "XR0201",
                    Severity::Error,
                    CompilerPhase::Typecheck,
                    self.document_version,
                    format!("Field '{column}' is absent in closed {container_label} schema"),
                    span,
                    Vec::new(),
                    DiagnosticFacts {
                        fact_type: FactType::MissingColumn,
                        symbol_kind: SymbolKind::Local,
                        resolution_mode: ResolutionMode::Lexical,
                        certainty: Certainty::ProvenClosedProfile,
                        expected: Some(base_ty.display_name()),
                        found: Some(column.to_string()),
                        column: Some(column.to_string()),
                        symbol: None,
                        detail: None,
                    },
                    fixes,
                ));
                XrType::Dynamic
            }
        }
    }
}

fn upsert_schema_field(schema: &mut RowSchema, column: &str, rhs_ty: &XrType) {
    if let Some((_, existing)) = schema.fields.iter_mut().find(|(c, _)| c == column) {
        *existing = rhs_ty.clone();
    } else {
        schema.fields.push((column.to_string(), rhs_ty.clone()));
    }
}
