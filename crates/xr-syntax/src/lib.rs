//! Unified lossless CST facade for `xr`.
//!
//! Exposes a single canonical `RSyntaxNode = SyntaxNode<RLanguage>` shared across
//! `xr-syntax`, `xr-hir`, `xr-diagnostic`, and `xr-transpile`.

pub use air_r_factory::RSyntaxFactory;
pub use air_r_parser::{RParse, RParserOptions, parse};
pub use air_r_syntax::{
    RLanguage, RRoot, RSyntaxElement, RSyntaxKind, RSyntaxNode, RSyntaxToken, TextLen, TextRange,
    TextSize,
};
pub use biome_rowan::{AstNode, Direction, SyntaxKind, SyntaxNode, TreeBuilder};

/// Lightweight syntax diagnostic summary extracted from `RParse::diagnostics()`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseErrorSummary {
    pub range: TextRange,
    pub message: String,
}

/// Extracts `(TextRange, message)` pairs for every parser error in `parsed`.
#[must_use]
pub fn collect_parse_errors(parsed: &RParse) -> Vec<ParseErrorSummary> {
    use biome_diagnostics::{Diagnostic, PrintDescription};

    parsed
        .diagnostics()
        .iter()
        .filter(|d| d.is_error())
        .map(|d| ParseErrorSummary {
            range: d
                .location()
                .span
                .unwrap_or_else(|| TextRange::empty(TextSize::from(0))),
            message: PrintDescription(d).to_string(),
        })
        .collect()
}

/// Returns `true` if a syntax kind belongs to the `xr` gradual-type extensions.
#[must_use]
pub const fn is_xr_extension_kind(kind: RSyntaxKind) -> bool {
    matches!(
        kind,
        RSyntaxKind::XR_TYPE_KW
            | RSyntaxKind::XR_SUBTYPE_BIND
            | RSyntaxKind::XR_TYPE_ANNOTATION
            | RSyntaxKind::XR_LOCAL_TYPE_BIND
            | RSyntaxKind::XR_TYPE_DECL
            | RSyntaxKind::XR_TURBOFISH_TYPE_ARGS
            | RSyntaxKind::XR_TYPE_EXPR
            | RSyntaxKind::XR_ROW_SCHEMA
            | RSyntaxKind::XR_ROW_FIELD
            | RSyntaxKind::XR_ROW_TAIL
            | RSyntaxKind::XR_DOTDOT
            | RSyntaxKind::XR_BOGUS_TYPE
    )
}

/// Builds a real lossless `RSyntaxNode` for an `XR_TYPE_ANNOTATION` node
/// (`param: TypeExpr`) under `RLanguage`, proving zero-conversion CST identity.
#[must_use]
pub fn build_xr_type_annotation_sample(param_name: &str, type_name: &str) -> RSyntaxNode {
    let mut builder: TreeBuilder<'_, RLanguage, RSyntaxFactory> = TreeBuilder::new();
    builder.start_node(RSyntaxKind::XR_TYPE_ANNOTATION);
    builder.token(RSyntaxKind::IDENT, param_name);
    builder.token(RSyntaxKind::COLON, ":");
    builder.token(RSyntaxKind::WHITESPACE, " ");
    builder.start_node(RSyntaxKind::XR_TYPE_EXPR);
    builder.token(RSyntaxKind::IDENT, type_name);
    builder.finish_node();
    builder.finish_node();
    builder.finish()
}
