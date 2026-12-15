//! Type erasure `.xr -> .R` preserving columns, tabs, comments, and line breaks.

use xr_syntax::{
    Direction, RParserOptions, RSyntaxKind, RSyntaxNode, SyntaxKind, SyntaxNode, TextRange, parse,
};

/// Replaces each UTF-8 codepoint inside `ranges` with one ASCII space `' '`,
/// preserving `\t`, `\r`, and `\n` verbatim so `srcref` line/column positions match.
#[must_use]
pub fn erase_spans_preserving_columns(source: &str, ranges: &[TextRange]) -> String {
    let mut out = String::with_capacity(source.len());
    for (idx, ch) in source.char_indices() {
        let pos = u32::try_from(idx).unwrap_or(u32::MAX);
        let in_erased = ranges
            .iter()
            .any(|r| pos >= u32::from(r.start()) && pos < u32::from(r.end()));
        if in_erased && !matches!(ch, '\t' | '\r' | '\n') {
            out.push(' ');
        } else {
            out.push(ch);
        }
    }
    out
}

/// Collects the non-trivia token ranges of all erasable `.xr` constructs (`XR_TYPE_ANNOTATION`,
/// `XR_TYPE_DECL`, `XR_TURBOFISH_TYPE_ARGS`), preserving trivia (`\t`, `\r`, `\n`, `# ...`).
#[must_use]
pub fn collect_erasable_token_ranges(root: &RSyntaxNode) -> Vec<TextRange> {
    let mut ranges = Vec::new();
    collect_recursive(root, &mut ranges);
    ranges
}

fn collect_recursive(node: &SyntaxNode<xr_syntax::RLanguage>, out: &mut Vec<TextRange>) {
    if matches!(
        node.kind(),
        RSyntaxKind::XR_TYPE_ANNOTATION
            | RSyntaxKind::XR_TYPE_DECL
            | RSyntaxKind::XR_TURBOFISH_TYPE_ARGS
    ) {
        for elem in node.descendants_with_tokens(Direction::Next) {
            if let Some(tok) = elem.into_token()
                && !tok.kind().is_trivia()
            {
                out.push(tok.text_trimmed_range());
            }
        }
        return;
    }

    for child in node.children() {
        collect_recursive(&child, out);
    }
}

/// Parses `.xr` source and erases all type-level syntax into valid standard R.
pub fn transpile_xr_to_r(source: &str) -> Result<String, Vec<xr_syntax::ParseErrorSummary>> {
    let parsed = parse(source, RParserOptions::default());
    if parsed.has_errors() {
        return Err(xr_syntax::collect_parse_errors(&parsed));
    }
    let ranges = collect_erasable_token_ranges(&parsed.syntax());
    Ok(erase_spans_preserving_columns(source, &ranges))
}
