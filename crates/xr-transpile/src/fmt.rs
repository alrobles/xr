//! Deterministic CST-verified Tidyverse / `air`-style formatter & aligner for `.R` and `.xr`.

use anyhow::{bail, ensure};
use xr_syntax::{
    Direction, RParserOptions, RSyntaxKind, RSyntaxNode, RSyntaxToken, SyntaxKind, parse,
};

/// Formats `.R` / `.xr` source cleanly (horizontal operator spacing + block/pipeline
/// alignment) while guaranteeing identical non-trivia token stream and comment
/// preservation via CST re-parse verification.
pub fn format_xr_source(source: &str) -> anyhow::Result<String> {
    let parsed = parse(source, RParserOptions::default());
    if parsed.has_errors() {
        let msgs: Vec<_> = xr_syntax::collect_parse_errors(&parsed)
            .into_iter()
            .map(|e| e.message)
            .collect();
        bail!(
            "cannot format source with syntax errors: {}",
            msgs.join("; ")
        );
    }

    let orig_tokens = non_trivia_tokens(&parsed.syntax());
    let orig_comments = comment_texts(&parsed.syntax());
    let line_ending = if source.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };

    let spaced = normalize_horizontal_spacing(source, &parsed.syntax(), line_ending);
    let aligned = align_vertical_indentation(&spaced, line_ending);

    if verify_cst_equivalence(&aligned, &orig_tokens, &orig_comments) {
        return Ok(aligned);
    }

    // Fallback to vertical indentation-only if an exotic R token sequence
    // prevented horizontal spacing normalization.
    let fallback = align_vertical_indentation(source, line_ending);
    let reparsed = parse(&fallback, RParserOptions::default());
    ensure!(!reparsed.has_errors(), "formatter produced syntax errors");
    ensure!(
        non_trivia_tokens(&reparsed.syntax()) == orig_tokens,
        "formatter altered non-trivia token stream"
    );
    ensure!(
        comment_texts(&reparsed.syntax()) == orig_comments,
        "formatter altered comment stream"
    );
    Ok(fallback)
}

fn verify_cst_equivalence(
    candidate: &str,
    orig_tokens: &[(RSyntaxKind, String)],
    orig_comments: &[String],
) -> bool {
    let reparsed = parse(candidate, RParserOptions::default());
    !reparsed.has_errors()
        && non_trivia_tokens(&reparsed.syntax()) == orig_tokens
        && comment_texts(&reparsed.syntax()) == orig_comments
}

fn normalize_horizontal_spacing(source: &str, root: &RSyntaxNode, line_ending: &str) -> String {
    let mut tokens_by_line: Vec<Vec<RSyntaxToken>> = Vec::new();
    let mut line_starts: Vec<usize> = vec![0];
    for (idx, b) in source.bytes().enumerate() {
        if b == b'\n' {
            line_starts.push(idx + 1);
        }
    }
    tokens_by_line.resize_with(line_starts.len(), Vec::new);

    for elem in root.descendants_with_tokens(Direction::Next) {
        let Some(tok) = elem.into_token() else {
            continue;
        };
        if tok.kind() == RSyntaxKind::EOF {
            continue;
        }
        if tok.kind().is_trivia() && !is_comment_token(&tok) {
            continue;
        }
        if tok.kind().is_trivia() {
            continue;
        }
        let offset = usize::from(tok.text_trimmed_range().start());
        let line_idx = line_starts
            .partition_point(|&s| s <= offset)
            .saturating_sub(1);
        if let Some(bucket) = tokens_by_line.get_mut(line_idx) {
            bucket.push(tok);
        }
    }

    let raw_lines: Vec<&str> = source.lines().collect();
    let mut out_lines = Vec::with_capacity(raw_lines.len());

    for (idx, raw_line) in raw_lines.iter().enumerate() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            out_lines.push(String::new());
            continue;
        }
        let toks = tokens_by_line.get(idx).map(Vec::as_slice).unwrap_or(&[]);
        if toks.is_empty() || toks.iter().any(is_inside_xr_type_syntax) {
            out_lines.push(trimmed.to_string());
            continue;
        }

        let mut buf = String::new();
        for (ti, tok) in toks.iter().enumerate() {
            let prev = (ti > 0).then(|| &toks[ti - 1]);
            let inline_comment = tok.trailing_trivia().pieces().any(|p| p.is_comments());
            if tok.kind() == RSyntaxKind::R_CURLY
                && let Some(p) = prev
                && p.kind() != RSyntaxKind::L_CURLY
            {
                buf.push_str(line_ending);
            } else if let Some(p) = prev
                && !(p.kind() == RSyntaxKind::L_CURLY
                    && !p.trailing_trivia().pieces().any(|pc| pc.is_comments()))
                && needs_space_between(p, tok)
            {
                buf.push(' ');
            }
            buf.push_str(tok.text_trimmed());
            for piece in tok.trailing_trivia().pieces() {
                if piece.is_comments() {
                    buf.push(' ');
                    buf.push_str(piece.text().trim_start());
                }
            }
            if tok.kind() == RSyntaxKind::L_CURLY
                && !inline_comment
                && let Some(next_tok) = toks.get(ti + 1)
                && next_tok.kind() != RSyntaxKind::R_CURLY
            {
                buf.push_str(line_ending);
            }
        }
        out_lines.push(buf);
    }

    let mut joined = out_lines.join(line_ending);
    if !joined.is_empty() {
        joined.push_str(line_ending);
    }
    joined
}

fn is_comment_token(tok: &RSyntaxToken) -> bool {
    tok.kind() == RSyntaxKind::COMMENT
}

fn is_inside_xr_type_syntax(tok: &RSyntaxToken) -> bool {
    let mut cur = tok.parent();
    while let Some(node) = cur {
        if matches!(
            node.kind(),
            RSyntaxKind::XR_TYPE_EXPR
                | RSyntaxKind::XR_TYPE_ANNOTATION
                | RSyntaxKind::XR_TYPE_DECL
                | RSyntaxKind::XR_TURBOFISH_TYPE_ARGS
                | RSyntaxKind::XR_LOCAL_TYPE_BIND
        ) {
            return true;
        }
        cur = node.parent();
    }
    false
}

fn needs_space_between(prev: &RSyntaxToken, curr: &RSyntaxToken) -> bool {
    let pk = prev.kind();
    let ck = curr.kind();

    if pk == RSyntaxKind::COMMA {
        return true;
    }
    if ck == RSyntaxKind::COMMA || ck == RSyntaxKind::SEMICOLON {
        return false;
    }
    if pk == RSyntaxKind::SEMICOLON {
        return true;
    }
    if matches!(
        pk,
        RSyntaxKind::L_PAREN | RSyntaxKind::L_BRACK | RSyntaxKind::L_BRACK2
    ) || matches!(
        ck,
        RSyntaxKind::R_PAREN | RSyntaxKind::R_BRACK | RSyntaxKind::R_BRACK2
    ) {
        return false;
    }
    if matches!(
        pk,
        RSyntaxKind::COLON
            | RSyntaxKind::COLON2
            | RSyntaxKind::COLON3
            | RSyntaxKind::DOLLAR
            | RSyntaxKind::AT
            | RSyntaxKind::EXPONENTIATE
            | RSyntaxKind::EXPONENTIATE2
    ) || matches!(
        ck,
        RSyntaxKind::COLON
            | RSyntaxKind::COLON2
            | RSyntaxKind::COLON3
            | RSyntaxKind::DOLLAR
            | RSyntaxKind::AT
            | RSyntaxKind::EXPONENTIATE
            | RSyntaxKind::EXPONENTIATE2
            | RSyntaxKind::L_PAREN
            | RSyntaxKind::L_BRACK
            | RSyntaxKind::L_BRACK2
    ) {
        // Space after `if` / `for` / `while` before `(`
        if ck == RSyntaxKind::L_PAREN
            && matches!(
                pk,
                RSyntaxKind::IF_KW | RSyntaxKind::FOR_KW | RSyntaxKind::WHILE_KW
            )
        {
            return true;
        }
        return false;
    }
    if is_unary_op(prev) {
        return false;
    }
    if is_spaced_binary_or_kw(prev) || is_spaced_binary_or_kw(curr) {
        return true;
    }
    if pk == RSyntaxKind::L_CURLY && ck == RSyntaxKind::R_CURLY {
        return false;
    }
    if pk == RSyntaxKind::L_CURLY || ck == RSyntaxKind::R_CURLY {
        return true;
    }
    if ck == RSyntaxKind::L_CURLY {
        return true;
    }
    if pk == RSyntaxKind::R_CURLY && ck == RSyntaxKind::ELSE_KW {
        return true;
    }
    if pk == RSyntaxKind::R_PAREN {
        return true;
    }
    false
}

fn is_unary_op(tok: &RSyntaxToken) -> bool {
    let parent_is_unary = tok
        .parent()
        .is_some_and(|p| p.kind() == RSyntaxKind::R_UNARY_EXPRESSION);
    parent_is_unary
        && matches!(
            tok.kind(),
            RSyntaxKind::PLUS
                | RSyntaxKind::MINUS
                | RSyntaxKind::BANG
                | RSyntaxKind::TILDE
                | RSyntaxKind::WAT
        )
}

fn is_spaced_binary_or_kw(tok: &RSyntaxToken) -> bool {
    match tok.kind() {
        RSyntaxKind::ASSIGN
        | RSyntaxKind::SUPER_ASSIGN
        | RSyntaxKind::PIPE
        | RSyntaxKind::EQUAL2
        | RSyntaxKind::NOT_EQUAL
        | RSyntaxKind::LESS_THAN
        | RSyntaxKind::LESS_THAN_OR_EQUAL_TO
        | RSyntaxKind::GREATER_THAN
        | RSyntaxKind::GREATER_THAN_OR_EQUAL_TO
        | RSyntaxKind::AND
        | RSyntaxKind::AND2
        | RSyntaxKind::OR
        | RSyntaxKind::OR2
        | RSyntaxKind::SPECIAL
        | RSyntaxKind::ELSE_KW
        | RSyntaxKind::IN_KW
        | RSyntaxKind::REPEAT_KW
        | RSyntaxKind::EQUAL => true,
        RSyntaxKind::PLUS
        | RSyntaxKind::MINUS
        | RSyntaxKind::MULTIPLY
        | RSyntaxKind::DIVIDE
        | RSyntaxKind::TILDE => tok
            .parent()
            .is_some_and(|p| p.kind() == RSyntaxKind::R_BINARY_EXPRESSION),
        _ => false,
    }
}

fn align_vertical_indentation(source: &str, line_ending: &str) -> String {
    let mut formatted_lines: Vec<String> = Vec::new();
    let mut brace_depth: usize = 0;
    let mut paren_depth: usize = 0;
    let mut prev_had_trailing_op = false;

    for raw_line in source.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            formatted_lines.push(String::new());
            continue;
        }

        let leading_close_braces = trimmed.chars().take_while(|&c| c == '}').count();
        let leading_close_parens = trimmed
            .chars()
            .take_while(|c| matches!(c, ')' | ']'))
            .count();

        let eff_brace = brace_depth.saturating_sub(leading_close_braces);
        let eff_paren = paren_depth.saturating_sub(leading_close_parens);
        let cont_extra = usize::from(prev_had_trailing_op && leading_close_braces == 0);
        let line_indent = eff_brace + eff_paren + cont_extra;

        let mut line = "  ".repeat(line_indent);
        line.push_str(trimmed);
        formatted_lines.push(line);

        let (db, dp, trailing_op) = scan_line_structure(trimmed);
        brace_depth = apply_delta(brace_depth, db);
        paren_depth = apply_delta(paren_depth, dp);
        prev_had_trailing_op = trailing_op;
    }

    let mut out = formatted_lines.join(line_ending);
    if !out.is_empty() {
        out.push_str(line_ending);
    }
    out
}

fn apply_delta(depth: usize, delta: isize) -> usize {
    if delta >= 0 {
        depth.saturating_add(delta.unsigned_abs())
    } else {
        depth.saturating_sub(delta.unsigned_abs())
    }
}

fn scan_line_structure(trimmed: &str) -> (isize, isize, bool) {
    let mut db: isize = 0;
    let mut dp: isize = 0;
    let mut in_single = false;
    let mut in_double = false;
    let mut prev_escape = false;
    let mut code_end = trimmed.len();

    for (idx, ch) in trimmed.char_indices() {
        if prev_escape {
            prev_escape = false;
            continue;
        }
        if (in_single || in_double) && ch == '\\' {
            prev_escape = true;
            continue;
        }
        if ch == '\'' && !in_double {
            in_single = !in_single;
            continue;
        }
        if ch == '"' && !in_single {
            in_double = !in_double;
            continue;
        }
        if in_single || in_double {
            continue;
        }
        if ch == '#' {
            code_end = idx;
            break;
        }
        match ch {
            '{' => db += 1,
            '}' => db -= 1,
            '(' | '[' => dp += 1,
            ')' | ']' => dp -= 1,
            _ => {}
        }
    }

    let code_part = trimmed[..code_end].trim_end();
    let trailing_op = ["|>", "+", "-", "*", "/", "<-", "="]
        .iter()
        .any(|op| code_part.ends_with(op));
    (db, dp, trailing_op)
}

fn non_trivia_tokens(root: &RSyntaxNode) -> Vec<(RSyntaxKind, String)> {
    root.descendants_with_tokens(Direction::Next)
        .filter_map(|e| e.into_token())
        .filter(|t| !t.kind().is_trivia() && t.kind() != RSyntaxKind::EOF)
        .map(|t| (t.kind(), t.text_trimmed().to_string()))
        .collect()
}

fn comment_texts(root: &RSyntaxNode) -> Vec<String> {
    let mut out = Vec::new();
    for elem in root.descendants_with_tokens(Direction::Next) {
        if let Some(tok) = elem.into_token() {
            for piece in tok.leading_trivia().pieces() {
                if piece.is_comments() {
                    out.push(piece.text().to_string());
                }
            }
            if tok.kind() == RSyntaxKind::COMMENT {
                out.push(tok.text().to_string());
            }
            for piece in tok.trailing_trivia().pieces() {
                if piece.is_comments() {
                    out.push(piece.text().to_string());
                }
            }
        }
    }
    out
}
