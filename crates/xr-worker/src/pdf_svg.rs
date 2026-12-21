//! Pure-Rust translator from uncompressed Base-R `grDevices::pdf(...)` output
//! (`devPS.c`, `compress = FALSE, colormodel = "rgb", useKerning = FALSE, useDingbats = FALSE`)
//! into vector `<svg data-xr-device="r-pdf-vector">` with `<path>` and `<text>` primitives.

use anyhow::{Context, bail};
use std::collections::HashMap;

#[derive(Clone, Debug)]
struct PdfObj {
    header: String,
    stream: Option<Vec<u8>>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct ExtGState {
    pub(crate) stroke_alpha: Option<f64>,
    pub(crate) fill_alpha: Option<f64>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct FontInfo {
    pub(crate) family: String,
    pub(crate) bold: bool,
    pub(crate) italic: bool,
}

#[derive(Clone, Debug)]
pub(crate) enum Token {
    Word(String),
    Name(String),
    Str(Vec<u8>),
    Array(Vec<Token>),
}

/// Converts uncompressed Base-R `grDevices::pdf(..., compress = FALSE)` bytes into a vector SVG.
pub fn pdf_uncompressed_to_svg(pdf_bytes: &[u8]) -> anyhow::Result<String> {
    if !pdf_bytes.starts_with(b"%PDF-") {
        bail!("input is not a PDF document");
    }
    let objs = parse_pdf_objects(pdf_bytes);
    let media_box = find_media_box(pdf_bytes, &objs).unwrap_or([0.0, 0.0, 504.0, 331.2]);
    let fonts = collect_fonts(&objs);
    let ext_gstates = collect_ext_gstates(&objs);
    let stream_bytes = collect_page_stream(&objs).context("no PDF content stream found")?;
    let tokens = tokenize_stream(&stream_bytes);
    crate::pdf_svg_render::render_svg(media_box, &fonts, &ext_gstates, &tokens)
}

fn parse_pdf_objects(bytes: &[u8]) -> HashMap<u32, PdfObj> {
    let mut objs = HashMap::new();
    let text = String::from_utf8_lossy(bytes);
    let mut pos = 0usize;
    while let Some(rel) = text[pos..].find(" obj") {
        let obj_kw = pos + rel;
        let line_start = text[..obj_kw].rfind('\n').map_or(0, |i| i + 1);
        let header_prefix = text[line_start..obj_kw].trim();
        let parts: Vec<&str> = header_prefix.split_whitespace().collect();
        if parts.len() == 2
            && let Ok(id) = parts[0].parse::<u32>()
            && parts[1].parse::<u32>().is_ok()
        {
            let body_start = obj_kw + 4;
            if let Some(end_rel) = text[body_start..].find("endobj") {
                let body_end = body_start + end_rel;
                let obj = extract_single_obj(bytes, &text, body_start, body_end);
                objs.insert(id, obj);
                pos = body_end + 6;
                continue;
            }
        }
        pos = obj_kw + 4;
    }
    objs
}

fn extract_single_obj(bytes: &[u8], text: &str, body_start: usize, body_end: usize) -> PdfObj {
    let body_str = &text[body_start..body_end];
    if let Some(s_rel) = body_str.find("stream") {
        let header = body_str[..s_rel].to_string();
        let mut s_start = body_start + s_rel + 6;
        if bytes.get(s_start) == Some(&b'\r') {
            s_start += 1;
        }
        if bytes.get(s_start) == Some(&b'\n') {
            s_start += 1;
        }
        let s_end = body_str[s_rel..]
            .rfind("endstream")
            .map_or(body_end, |e| body_start + s_rel + e);
        let slice = if s_start <= s_end && s_end <= bytes.len() {
            bytes[s_start..s_end].to_vec()
        } else {
            Vec::new()
        };
        PdfObj {
            header,
            stream: Some(slice),
        }
    } else {
        PdfObj {
            header: body_str.to_string(),
            stream: None,
        }
    }
}

fn find_media_box(bytes: &[u8], objs: &HashMap<u32, PdfObj>) -> Option<[f64; 4]> {
    for obj in objs.values() {
        if let Some(mb) = parse_mediabox_from_str(&obj.header) {
            return Some(mb);
        }
    }
    let text = String::from_utf8_lossy(bytes);
    parse_mediabox_from_str(&text)
}

fn parse_mediabox_from_str(s: &str) -> Option<[f64; 4]> {
    let idx = s.find("/MediaBox")?;
    let rest = &s[idx + 9..];
    let lb = rest.find('[')?;
    let rb = rest[lb + 1..].find(']')?;
    let nums: Vec<f64> = rest[lb + 1..lb + 1 + rb]
        .split_whitespace()
        .filter_map(|w| w.parse::<f64>().ok())
        .collect();
    if nums.len() >= 4 {
        Some([nums[0], nums[1], nums[2], nums[3]])
    } else {
        None
    }
}

fn collect_fonts(objs: &HashMap<u32, PdfObj>) -> HashMap<String, FontInfo> {
    let mut fonts = HashMap::new();
    for obj in objs.values() {
        let h = &obj.header;
        if let Some(pos) = h.find("/Font") {
            let sub = &h[pos..];
            let mut i = 0usize;
            while let Some(rel) = sub[i..].find("/F") {
                let start = i + rel + 1;
                let rest = &sub[start..];
                let key_end = rest
                    .find(|c: char| c.is_whitespace() || c == '<' || c == '/')
                    .unwrap_or(rest.len());
                let key = &rest[..key_end];
                let after = rest[key_end..].trim_start();
                if let Some(obj_id) = parse_indirect_ref(after)
                    && let Some(target) = objs.get(&obj_id)
                    && let Some(info) = parse_font_info(&target.header)
                {
                    fonts.insert(key.to_string(), info);
                }
                i = start + key_end;
            }
        }
        if h.contains("/BaseFont")
            && let Some(name) = extract_name_after(h, "/Name")
            && let Some(info) = parse_font_info(h)
        {
            fonts.entry(name).or_insert(info);
        }
    }
    fonts
}

fn parse_font_info(header: &str) -> Option<FontInfo> {
    let base = extract_name_after(header, "/BaseFont")?;
    let lower = base.to_ascii_lowercase();
    let bold = lower.contains("bold");
    let italic = lower.contains("oblique") || lower.contains("italic");
    let family = if lower.contains("courier") {
        "Courier, monospace"
    } else if lower.contains("times") {
        "Times, serif"
    } else if lower.contains("symbol") {
        "Symbol, sans-serif"
    } else {
        "Helvetica, Arial, sans-serif"
    };
    Some(FontInfo {
        family: family.to_string(),
        bold,
        italic,
    })
}

fn collect_ext_gstates(objs: &HashMap<u32, PdfObj>) -> HashMap<String, ExtGState> {
    let mut map = HashMap::new();
    for obj in objs.values() {
        let h = &obj.header;
        let Some(pos) = h.find("/ExtGState") else {
            continue;
        };
        let sub = &h[pos + 10..];
        let Some(dict_start) = sub.find("<<") else {
            continue;
        };
        let Some(dict_body) = extract_balanced_dict(&sub[dict_start..]) else {
            continue;
        };
        parse_ext_gstate_entries(&dict_body, objs, &mut map);
    }
    map
}

fn extract_balanced_dict(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let mut depth = 0i32;
    let mut i = 0usize;
    while i + 1 < bytes.len() {
        if bytes[i] == b'<' && bytes[i + 1] == b'<' {
            depth += 1;
            i += 2;
            continue;
        }
        if bytes[i] == b'>' && bytes[i + 1] == b'>' {
            depth -= 1;
            i += 2;
            if depth == 0 {
                return Some(s[..i].to_string());
            }
            continue;
        }
        i += 1;
    }
    None
}

fn parse_ext_gstate_entries(
    dict: &str,
    objs: &HashMap<u32, PdfObj>,
    out: &mut HashMap<String, ExtGState>,
) {
    let inner = dict.trim_start_matches("<<").trim_end_matches(">>");
    let mut i = 0usize;
    while i < inner.len() {
        let rest = inner[i..].trim_start();
        if !rest.starts_with('/') {
            break;
        }
        let key_end = rest[1..]
            .find(|c: char| c.is_whitespace() || c == '<')
            .map_or(rest.len(), |p| p + 1);
        let key = &rest[1..key_end];
        let after = rest[key_end..].trim_start();
        if after.starts_with("<<")
            && let Some(inline) = extract_balanced_dict(after)
        {
            out.insert(key.to_string(), parse_gs_fields(&inline));
            i = inner.len() - after.len() + inline.len();
        } else if let Some(obj_id) = parse_indirect_ref(after) {
            if let Some(target) = objs.get(&obj_id) {
                out.insert(key.to_string(), parse_gs_fields(&target.header));
            }
            let ref_len = after.find('R').map_or(after.len(), |r| r + 1);
            i = inner.len() - after.len() + ref_len;
        } else {
            break;
        }
    }
}

fn parse_gs_fields(s: &str) -> ExtGState {
    ExtGState {
        stroke_alpha: extract_number_after(s, "/CA"),
        fill_alpha: extract_number_after(s, "/ca"),
    }
}

fn extract_name_after(s: &str, key: &str) -> Option<String> {
    let pos = s.find(key)?;
    let rest = s[pos + key.len()..].trim_start();
    let rest = rest.strip_prefix('/')?;
    let end = rest
        .find(|c: char| c.is_whitespace() || c == '/' || c == '>')
        .unwrap_or(rest.len());
    Some(rest[..end].to_string())
}

fn extract_number_after(s: &str, key: &str) -> Option<f64> {
    let mut pos = 0usize;
    while let Some(rel) = s[pos..].find(key) {
        let idx = pos + rel;
        let after = &s[idx + key.len()..];
        if after.starts_with(|c: char| c.is_whitespace()) {
            return after.split_whitespace().next()?.parse::<f64>().ok();
        }
        pos = idx + key.len();
    }
    None
}

fn parse_indirect_ref(s: &str) -> Option<u32> {
    let mut parts = s.split_whitespace();
    let id = parts.next()?.parse::<u32>().ok()?;
    let _gen = parts.next()?.parse::<u32>().ok()?;
    if parts.next()? == "R" { Some(id) } else { None }
}

fn collect_page_stream(objs: &HashMap<u32, PdfObj>) -> Option<Vec<u8>> {
    for obj in objs.values() {
        if obj.header.contains("/Type /Page")
            && !obj.header.contains("/Type /Pages")
            && let Some(pos) = obj.header.find("/Contents")
            && let Some(id) = parse_indirect_ref(&obj.header[pos + 9..])
            && let Some(stream_obj) = objs.get(&id)
            && let Some(ref stream) = stream_obj.stream
        {
            return Some(stream.clone());
        }
    }
    let mut best: Option<&Vec<u8>> = None;
    for obj in objs.values() {
        if let Some(ref s) = obj.stream
            && best.is_none_or(|b| s.len() > b.len())
        {
            best = Some(s);
        }
    }
    best.cloned()
}

fn tokenize_stream(bytes: &[u8]) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
        } else if b == b'%' {
            while i < bytes.len() && bytes[i] != b'\n' && bytes[i] != b'\r' {
                i += 1;
            }
        } else if b == b'(' {
            let (s, next) = parse_pdf_literal_string(bytes, i + 1);
            tokens.push(Token::Str(s));
            i = next;
        } else if b == b'[' {
            let (arr, next) = parse_pdf_array(bytes, i + 1);
            tokens.push(Token::Array(arr));
            i = next;
        } else if b == b'/' {
            i += 1;
            let start = i;
            while i < bytes.len() && !is_pdf_delim(bytes[i]) {
                i += 1;
            }
            tokens.push(Token::Name(
                String::from_utf8_lossy(&bytes[start..i]).into_owned(),
            ));
        } else if b == b']' || b == b'<' || b == b'>' {
            i += 1;
        } else {
            let start = i;
            while i < bytes.len() && !is_pdf_delim(bytes[i]) {
                i += 1;
            }
            if i > start {
                tokens.push(Token::Word(
                    String::from_utf8_lossy(&bytes[start..i]).into_owned(),
                ));
            } else {
                i += 1;
            }
        }
    }
    tokens
}

fn is_pdf_delim(b: u8) -> bool {
    b.is_ascii_whitespace() || matches!(b, b'(' | b')' | b'[' | b']' | b'<' | b'>' | b'/' | b'%')
}

fn parse_pdf_literal_string(bytes: &[u8], mut i: usize) -> (Vec<u8>, usize) {
    let mut out = Vec::new();
    let mut depth = 1i32;
    while i < bytes.len() && depth > 0 {
        let b = bytes[i];
        if b == b'\\' && i + 1 < bytes.len() {
            i += 1;
            let esc = bytes[i];
            match esc {
                b'n' => out.push(b'\n'),
                b'r' => out.push(b'\r'),
                b't' => out.push(b'\t'),
                b'b' => out.push(0x08),
                b'f' => out.push(0x0c),
                b'(' | b')' | b'\\' => out.push(esc),
                b'\r' => {
                    if bytes.get(i + 1) == Some(&b'\n') {
                        i += 1;
                    }
                }
                b'\n' => {}
                b'0'..=b'7' => {
                    let mut val = esc - b'0';
                    for _ in 0..2 {
                        if i + 1 < bytes.len() && matches!(bytes[i + 1], b'0'..=b'7') {
                            i += 1;
                            val = val.wrapping_mul(8).wrapping_add(bytes[i] - b'0');
                        } else {
                            break;
                        }
                    }
                    out.push(val);
                }
                other => out.push(other),
            }
            i += 1;
        } else if b == b'(' {
            depth += 1;
            out.push(b);
            i += 1;
        } else if b == b')' {
            depth -= 1;
            if depth > 0 {
                out.push(b);
            }
            i += 1;
        } else {
            out.push(b);
            i += 1;
        }
    }
    (out, i)
}

fn parse_pdf_array(bytes: &[u8], mut i: usize) -> (Vec<Token>, usize) {
    let mut items = Vec::new();
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
        } else if b == b']' {
            return (items, i + 1);
        } else if b == b'(' {
            let (s, next) = parse_pdf_literal_string(bytes, i + 1);
            items.push(Token::Str(s));
            i = next;
        } else if b == b'/' {
            i += 1;
            let start = i;
            while i < bytes.len() && !is_pdf_delim(bytes[i]) {
                i += 1;
            }
            items.push(Token::Name(
                String::from_utf8_lossy(&bytes[start..i]).into_owned(),
            ));
        } else {
            let start = i;
            while i < bytes.len() && !is_pdf_delim(bytes[i]) {
                i += 1;
            }
            if i > start {
                items.push(Token::Word(
                    String::from_utf8_lossy(&bytes[start..i]).into_owned(),
                ));
            } else {
                i += 1;
            }
        }
    }
    (items, i)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::r_locator::find_rscript_bin;
    use std::process::Command;

    #[test]
    fn r_pdf_uncompressed_plot_produces_vector_svg() {
        let Some(rscript) = find_rscript_bin() else {
            return;
        };
        let pdf_tmp = tempfile::Builder::new().suffix(".pdf").tempfile().unwrap();
        let pdf_path = pdf_tmp.path().to_string_lossy().replace('\\', "/");
        let r_code = format!(
            "grDevices::pdf(file=\"{pdf_path}\", width=7, height=4.6, bg=\"#ffffff\", compress=FALSE, colormodel=\"rgb\", useKerning=FALSE, useDingbats=FALSE); plot(1:10, main=\"Title\"); grDevices::dev.off()"
        );
        let out = Command::new(&rscript)
            .arg("--vanilla")
            .arg("-e")
            .arg(&r_code)
            .output()
            .expect("run Rscript");
        assert!(out.status.success(), "Rscript failed: {out:?}");
        let bytes = std::fs::read(pdf_tmp.path()).expect("read pdf");
        let svg = pdf_uncompressed_to_svg(&bytes).expect("convert pdf to svg");
        assert!(svg.contains("data-xr-device=\"r-pdf-vector\""));
        assert!(!svg.contains("pdf-fallback"));
        assert!(svg.contains("<path"), "expected <path> in SVG:\n{svg}");
        assert!(svg.contains("<text"), "expected <text> in SVG:\n{svg}");
        assert!(svg.contains(">Title</text>"), "expected Title text:\n{svg}");
    }
}
