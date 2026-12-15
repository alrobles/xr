//! Certainty-guarded, trivia-safe application of `CandidateFix` text edits.

use std::fmt;

use xr_syntax::{
    RParserOptions, RSyntaxElement, RSyntaxKind, RSyntaxToken, collect_parse_errors, parse,
};

use crate::{CandidateFix, Certainty, FixApplicability};

/// Reasons a candidate fix may be rejected before it is applied to source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FixValidationError {
    /// A `MachineApplicable` fix was proposed under `PossibleDynamicSearchPath`.
    UncertainSearchPathMachineApplicable,
    /// An edit boundary is not a valid UTF-8 char boundary of `source`.
    InvalidUtf8Boundary,
    /// Two edits in the fix claim overlapping byte ranges.
    OverlappingEdits,
    /// Applying the fix would drop or reorder comments (`preserves_comments`).
    CommentClobbered,
    /// The patched source fails to parse at least as cleanly as the original.
    ReparseIntroducedErrors,
}

impl fmt::Display for FixValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UncertainSearchPathMachineApplicable => write!(
                f,
                "machine-applicable fix rejected: resolution certainty is PossibleDynamicSearchPath"
            ),
            Self::InvalidUtf8Boundary => {
                write!(f, "edit boundary is not a UTF-8 char boundary")
            }
            Self::OverlappingEdits => write!(f, "fix edits overlap"),
            Self::CommentClobbered => write!(f, "fix would clobber source comments"),
            Self::ReparseIntroducedErrors => {
                write!(f, "fix introduces new parse errors")
            }
        }
    }
}

impl std::error::Error for FixValidationError {}

/// Ordered comment texts attached to a parsed tree: `COMMENT` tokens plus
/// `SingleLineComment` trivia pieces in leading/trailing trivia.
fn comment_texts(source: &str) -> Vec<String> {
    let parsed = parse(source, RParserOptions::default());
    let mut out = Vec::new();
    for child in parsed.syntax().children_with_tokens() {
        visit_element(&child, &mut out);
    }
    out
}

fn visit_element(element: &RSyntaxElement, out: &mut Vec<String>) {
    if let Some(token) = element.as_token() {
        visit_token(token, out);
    } else if let Some(node) = element.as_node() {
        for child in node.children_with_tokens() {
            visit_element(&child, out);
        }
    }
}

fn visit_token(token: &RSyntaxToken, out: &mut Vec<String>) {
    // `TriviaPieceKind` is not re-exported by `xr-syntax`; recover the
    // `SingleLineComment` discriminant through the `TryFrom<RSyntaxKind>` impl.
    for piece in token
        .leading_trivia()
        .pieces()
        .chain(token.trailing_trivia().pieces())
    {
        let is_comment = <_ as TryFrom<RSyntaxKind>>::try_from(RSyntaxKind::COMMENT)
            .is_ok_and(|kind| piece.kind() == kind);
        if is_comment {
            out.push(piece.text().to_string());
        }
    }
    if token.kind() == RSyntaxKind::COMMENT {
        out.push(token.text().to_string());
    }
}

/// Validates `fix` against `certainty` and `source`, then applies its edits
/// back-to-front and re-parses both versions for safety checks.
///
/// # Errors
/// Returns a [`FixValidationError`] when the certainty guard, UTF-8 boundary,
/// overlap, comment-preservation, or reparse checks fail.
pub fn validate_and_apply_fix(
    source: &str,
    fix: &CandidateFix,
    certainty: Certainty,
) -> Result<String, FixValidationError> {
    if certainty == Certainty::PossibleDynamicSearchPath
        && fix.applicability == FixApplicability::MachineApplicable
    {
        return Err(FixValidationError::UncertainSearchPathMachineApplicable);
    }

    let mut edits: Vec<(usize, usize, &str)> = fix
        .edits
        .iter()
        .map(|edit| {
            (
                edit.span.byte_start as usize,
                edit.span.byte_end as usize,
                edit.replacement.as_str(),
            )
        })
        .collect();

    for &(start, end, _) in &edits {
        if start > end
            || end > source.len()
            || !source.is_char_boundary(start)
            || !source.is_char_boundary(end)
        {
            return Err(FixValidationError::InvalidUtf8Boundary);
        }
    }

    edits.sort_by_key(|&(start, end, _)| (start, end));
    for pair in edits.windows(2) {
        if pair[0].1 > pair[1].0 {
            return Err(FixValidationError::OverlappingEdits);
        }
    }

    let mut patched = source.to_string();
    for &(start, end, replacement) in edits.iter().rev() {
        patched.replace_range(start..end, replacement);
    }

    let orig = parse(source, RParserOptions::default());
    let patched_parse = parse(&patched, RParserOptions::default());

    if fix.preserves_comments && comment_texts(source) != comment_texts(&patched) {
        return Err(FixValidationError::CommentClobbered);
    }

    if patched_parse.has_errors()
        && collect_parse_errors(&patched_parse).len() >= collect_parse_errors(&orig).len()
    {
        return Err(FixValidationError::ReparseIntroducedErrors);
    }

    Ok(patched)
}
