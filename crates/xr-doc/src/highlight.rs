//! HTML-safe lexical syntax highlighter for `.xr`, `.R`, `bash`, `toml`, and `json`.

pub fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 16);
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(ch),
        }
    }
    out
}

pub fn highlight_code(lang: &str, code: &str) -> String {
    let l = lang.trim().to_ascii_lowercase();
    if matches!(l.as_str(), "xr" | "r" | "xrmd" | "rmd") {
        highlight_r_xr(code)
    } else if matches!(l.as_str(), "bash" | "sh" | "zsh" | "shell") {
        highlight_shell(code)
    } else {
        escape_html(code)
    }
}

fn highlight_r_xr(code: &str) -> String {
    let mut out = String::with_capacity(code.len() * 2);
    let bytes = code.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let ch = code[i..].chars().next().unwrap();
        if ch == '#' {
            let start = i;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            let text = &code[start..i];
            let cls = if text.trim_start().starts_with("# @") {
                "tok-dir"
            } else if text.trim_start().starts_with("#'") {
                "tok-doc"
            } else {
                "tok-com"
            };
            out.push_str(&format!(
                "<span class=\"{cls}\">{}</span>",
                escape_html(text)
            ));
        } else if ch == '"' || ch == '\'' {
            let quote = ch;
            let start = i;
            i += ch.len_utf8();
            while i < bytes.len() {
                let c = code[i..].chars().next().unwrap();
                i += c.len_utf8();
                if c == '\\' && i < bytes.len() {
                    let esc = code[i..].chars().next().unwrap();
                    i += esc.len_utf8();
                } else if c == quote {
                    break;
                }
            }
            out.push_str(&format!(
                "<span class=\"tok-str\">{}</span>",
                escape_html(&code[start..i])
            ));
        } else if ch.is_ascii_alphabetic() || ch == '.' || ch == '_' {
            let start = i;
            while i < bytes.len() {
                let c = bytes[i];
                if c.is_ascii_alphanumeric() || c == b'_' || c == b'.' {
                    i += 1;
                } else {
                    break;
                }
            }
            let word = &code[start..i];
            let cls = if matches!(
                word,
                "function"
                    | "if"
                    | "else"
                    | "for"
                    | "in"
                    | "while"
                    | "repeat"
                    | "next"
                    | "break"
                    | "return"
                    | "type"
                    | "TRUE"
                    | "FALSE"
                    | "NULL"
                    | "NA"
                    | "NA_real_"
                    | "NA_integer_"
                    | "Inf"
                    | "NaN"
            ) {
                Some("tok-kw")
            } else if matches!(
                word,
                "Numeric"
                    | "Integer"
                    | "Logical"
                    | "Character"
                    | "Matrix"
                    | "DataFrame"
                    | "Formula"
                    | "Scoped"
                    | "Function"
                    | "List"
                    | "Any"
                    | "finite"
                    | "na"
            ) {
                Some("tok-ty")
            } else {
                None
            };
            if let Some(c) = cls {
                out.push_str(&format!("<span class=\"{c}\">{}</span>", escape_html(word)));
            } else {
                out.push_str(&escape_html(word));
            }
        } else if ch.is_ascii_digit() {
            let start = i;
            while i < bytes.len()
                && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'.' || bytes[i] == b'-')
            {
                if bytes[i] == b'-' && bytes.get(i.saturating_sub(1)) != Some(&b'e') {
                    break;
                }
                i += 1;
            }
            out.push_str(&format!(
                "<span class=\"tok-num\">{}</span>",
                escape_html(&code[start..i])
            ));
        } else if code[i..].starts_with("<:")
            || code[i..].starts_with("|>")
            || code[i..].starts_with("<-")
        {
            let op = &code[i..i + 2];
            out.push_str(&format!(
                "<span class=\"tok-op\">{}</span>",
                escape_html(op)
            ));
            i += 2;
        } else {
            out.push_str(&escape_html(&code[i..i + ch.len_utf8()]));
            i += ch.len_utf8();
        }
    }
    out
}

fn highlight_shell(code: &str) -> String {
    let mut out = String::with_capacity(code.len() * 2);
    for line in code.split_inclusive('\n') {
        let trimmed = line.trim_start();
        if trimmed.starts_with('#') {
            out.push_str(&format!(
                "<span class=\"tok-com\">{}</span>",
                escape_html(line)
            ));
        } else {
            out.push_str(&escape_html(line));
        }
    }
    out
}
