//! SVG rendering backend for uncompressed Base-R `grDevices::pdf(...)` streams.

use crate::pdf_svg::{ExtGState, FontInfo, Token};
use std::collections::HashMap;
use std::fmt::Write as _;

#[derive(Clone, Debug)]
struct GraphicsState {
    stroke_rgb: (u8, u8, u8),
    fill_rgb: (u8, u8, u8),
    stroke_alpha: f64,
    fill_alpha: f64,
    line_width: f64,
    line_cap: &'static str,
    line_join: &'static str,
    miter_limit: f64,
    dash_array: Vec<f64>,
    dash_offset: f64,
    clip_id: Option<String>,
    ctm: [f64; 6],
}

impl Default for GraphicsState {
    fn default() -> Self {
        Self {
            stroke_rgb: (0, 0, 0),
            fill_rgb: (0, 0, 0),
            stroke_alpha: 1.0,
            fill_alpha: 1.0,
            line_width: 1.0,
            line_cap: "butt",
            line_join: "miter",
            miter_limit: 10.0,
            dash_array: Vec::new(),
            dash_offset: 0.0,
            clip_id: None,
            ctm: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
        }
    }
}

struct TextState {
    in_text: bool,
    font_key: String,
    font_size: f64,
    tm: [f64; 6],
    lm: [f64; 6],
    leading: f64,
}

impl Default for TextState {
    fn default() -> Self {
        Self {
            in_text: false,
            font_key: String::new(),
            font_size: 12.0,
            tm: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            lm: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            leading: 0.0,
        }
    }
}

pub(crate) fn render_svg(
    media_box: [f64; 4],
    fonts: &HashMap<String, FontInfo>,
    ext_gstates: &HashMap<String, ExtGState>,
    tokens: &[Token],
) -> anyhow::Result<String> {
    let [x0, _y0, x1, y1] = media_box;
    let width = (x1 - x0).max(1.0);
    let height = (y1 - _y0).max(1.0);

    let mut stack: Vec<GraphicsState> = Vec::new();
    let mut gs = GraphicsState::default();
    let mut ts = TextState::default();
    let mut path_d = String::new();
    let mut sub_start = (0.0f64, 0.0f64);
    let mut pending_clip: Option<&'static str> = None;
    let mut clip_counter = 0usize;
    let mut defs = String::new();
    let mut body = String::new();
    let mut ops: Vec<Token> = Vec::new();

    for tok in tokens {
        match tok {
            Token::Word(op) if is_operator(op) => {
                match op.as_str() {
                    "q" => stack.push(gs.clone()),
                    "Q" => {
                        if let Some(prev) = stack.pop() {
                            gs = prev;
                        }
                    }
                    "cm" => apply_cm(&mut gs, &ops),
                    "w" => {
                        if let Some(w) = pop_f64(&ops, 0) {
                            gs.line_width = w;
                        }
                    }
                    "J" => {
                        if let Some(c) = pop_f64(&ops, 0) {
                            gs.line_cap = match c as i32 {
                                1 => "round",
                                2 => "square",
                                _ => "butt",
                            };
                        }
                    }
                    "j" => {
                        if let Some(j) = pop_f64(&ops, 0) {
                            gs.line_join = match j as i32 {
                                1 => "round",
                                2 => "bevel",
                                _ => "miter",
                            };
                        }
                    }
                    "M" => {
                        if let Some(m) = pop_f64(&ops, 0) {
                            gs.miter_limit = m;
                        }
                    }
                    "d" => apply_dash(&mut gs, &ops),
                    "gs" => apply_ext_gs(&mut gs, &ops, ext_gstates),
                    "RG" => {
                        if let Some(rgb) = pop_rgb(&ops) {
                            gs.stroke_rgb = rgb;
                        }
                    }
                    "rg" => {
                        if let Some(rgb) = pop_rgb(&ops) {
                            gs.fill_rgb = rgb;
                        }
                    }
                    "G" => {
                        if let Some(g) = pop_f64(&ops, 0) {
                            let v = unit_to_u8(g);
                            gs.stroke_rgb = (v, v, v);
                        }
                    }
                    "g" => {
                        if let Some(g) = pop_f64(&ops, 0) {
                            let v = unit_to_u8(g);
                            gs.fill_rgb = (v, v, v);
                        }
                    }
                    "m" | "l" | "c" | "re" | "h" => {
                        append_path_op(op, &ops, &gs.ctm, x0, y1, &mut path_d, &mut sub_start);
                    }
                    "W" => pending_clip = Some("nonzero"),
                    "W*" => pending_clip = Some("evenodd"),
                    "n" => {
                        if let Some(rule) = pending_clip.take()
                            && !path_d.is_empty()
                        {
                            clip_counter += 1;
                            let id = format!("xr_clip_{clip_counter}");
                            let _ = writeln!(
                                defs,
                                "<clipPath id=\"{id}\"><path d=\"{path_d}\" clip-rule=\"{rule}\"/></clipPath>"
                            );
                            gs.clip_id = Some(id);
                        }
                        path_d.clear();
                    }
                    "S" | "s" | "f" | "F" | "f*" | "B" | "B*" | "b" | "b*" => {
                        emit_path(op, &mut path_d, &gs, &mut body);
                        pending_clip = None;
                    }
                    "BT" => {
                        ts.in_text = true;
                        ts.tm = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
                        ts.lm = ts.tm;
                    }
                    "ET" => ts.in_text = false,
                    "Tf" => {
                        if let Some(Token::Name(k)) = ops.first() {
                            ts.font_key = k.clone();
                        }
                        if let Some(sz) = pop_f64(&ops, 1) {
                            ts.font_size = sz;
                        }
                    }
                    "TL" => {
                        if let Some(tl) = pop_f64(&ops, 0) {
                            ts.leading = tl;
                        }
                    }
                    "Tm" => {
                        if let Some(m) = pop_matrix(&ops) {
                            ts.tm = m;
                            ts.lm = m;
                        }
                    }
                    "Td" | "TD" => {
                        if let (Some(tx), Some(ty)) = (pop_f64(&ops, 0), pop_f64(&ops, 1)) {
                            if op == "TD" {
                                ts.leading = -ty;
                            }
                            ts.lm = mul_matrix(ts.lm, [1.0, 0.0, 0.0, 1.0, tx, ty]);
                            ts.tm = ts.lm;
                        }
                    }
                    "T*" => {
                        ts.lm = mul_matrix(ts.lm, [1.0, 0.0, 0.0, 1.0, 0.0, -ts.leading]);
                        ts.tm = ts.lm;
                    }
                    "Tj" | "TJ" if ts.in_text => {
                        emit_text(op, &ops, &gs, &ts, fonts, x0, y1, &mut body);
                    }
                    _ => {}
                }
                ops.clear();
            }
            other => ops.push(other.clone()),
        }
    }

    let mut svg = String::with_capacity(defs.len() + body.len() + 256);
    let _ = writeln!(
        svg,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width:.2}\" height=\"{height:.2}\" viewBox=\"0 0 {width:.2} {height:.2}\" data-xr-device=\"r-pdf-vector\">"
    );
    if !defs.is_empty() {
        svg.push_str("<defs>\n");
        svg.push_str(&defs);
        svg.push_str("</defs>\n");
    }
    svg.push_str(&body);
    svg.push_str("</svg>");
    Ok(svg)
}

fn is_operator(w: &str) -> bool {
    matches!(
        w,
        "q" | "Q"
            | "cm"
            | "w"
            | "J"
            | "j"
            | "M"
            | "d"
            | "gs"
            | "RG"
            | "rg"
            | "G"
            | "g"
            | "m"
            | "l"
            | "c"
            | "re"
            | "h"
            | "W"
            | "W*"
            | "n"
            | "S"
            | "s"
            | "f"
            | "F"
            | "f*"
            | "B"
            | "B*"
            | "b"
            | "b*"
            | "BT"
            | "ET"
            | "Tf"
            | "TL"
            | "Tm"
            | "Td"
            | "TD"
            | "T*"
            | "Tj"
            | "TJ"
    )
}

fn pop_f64(ops: &[Token], idx: usize) -> Option<f64> {
    match ops.get(idx)? {
        Token::Word(w) => w.parse::<f64>().ok(),
        _ => None,
    }
}

fn pop_rgb(ops: &[Token]) -> Option<(u8, u8, u8)> {
    let r = unit_to_u8(pop_f64(ops, 0)?);
    let g = unit_to_u8(pop_f64(ops, 1)?);
    let b = unit_to_u8(pop_f64(ops, 2)?);
    Some((r, g, b))
}

fn unit_to_u8(v: f64) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn pop_matrix(ops: &[Token]) -> Option<[f64; 6]> {
    Some([
        pop_f64(ops, 0)?,
        pop_f64(ops, 1)?,
        pop_f64(ops, 2)?,
        pop_f64(ops, 3)?,
        pop_f64(ops, 4)?,
        pop_f64(ops, 5)?,
    ])
}

fn mul_matrix(a: [f64; 6], b: [f64; 6]) -> [f64; 6] {
    [
        a[0] * b[0] + a[2] * b[1],
        a[1] * b[0] + a[3] * b[1],
        a[0] * b[2] + a[2] * b[3],
        a[1] * b[2] + a[3] * b[3],
        a[0] * b[4] + a[2] * b[5] + a[4],
        a[1] * b[4] + a[3] * b[5] + a[5],
    ]
}

fn apply_cm(gs: &mut GraphicsState, ops: &[Token]) {
    if let Some(m) = pop_matrix(ops) {
        gs.ctm = mul_matrix(gs.ctm, m);
    }
}

fn apply_dash(gs: &mut GraphicsState, ops: &[Token]) {
    if let Some(Token::Array(arr)) = ops.first() {
        gs.dash_array = arr
            .iter()
            .filter_map(|t| match t {
                Token::Word(w) => w.parse::<f64>().ok(),
                _ => None,
            })
            .collect();
    }
    if let Some(offset) = pop_f64(ops, 1) {
        gs.dash_offset = offset;
    }
}

fn apply_ext_gs(gs: &mut GraphicsState, ops: &[Token], map: &HashMap<String, ExtGState>) {
    if let Some(Token::Name(name)) = ops.first()
        && let Some(entry) = map.get(name)
    {
        if let Some(ca) = entry.stroke_alpha {
            gs.stroke_alpha = ca;
        }
        if let Some(ca) = entry.fill_alpha {
            gs.fill_alpha = ca;
        }
    }
}

fn map_pt(ctm: &[f64; 6], x0: f64, y1: f64, x: f64, y: f64) -> (f64, f64) {
    let px = ctm[0] * x + ctm[2] * y + ctm[4];
    let py = ctm[1] * x + ctm[3] * y + ctm[5];
    (px - x0, y1 - py)
}

fn append_path_op(
    op: &str,
    ops: &[Token],
    ctm: &[f64; 6],
    x0: f64,
    y1: f64,
    path_d: &mut String,
    sub_start: &mut (f64, f64),
) {
    match op {
        "m" => {
            if let (Some(x), Some(y)) = (pop_f64(ops, 0), pop_f64(ops, 1)) {
                let (sx, sy) = map_pt(ctm, x0, y1, x, y);
                *sub_start = (sx, sy);
                let _ = write!(path_d, "M{sx:.2} {sy:.2}");
            }
        }
        "l" => {
            if let (Some(x), Some(y)) = (pop_f64(ops, 0), pop_f64(ops, 1)) {
                let (sx, sy) = map_pt(ctm, x0, y1, x, y);
                let _ = write!(path_d, "L{sx:.2} {sy:.2}");
            }
        }
        "c" => {
            if let (Some(x1p), Some(y1p), Some(x2p), Some(y2p), Some(x3p), Some(y3p)) = (
                pop_f64(ops, 0),
                pop_f64(ops, 1),
                pop_f64(ops, 2),
                pop_f64(ops, 3),
                pop_f64(ops, 4),
                pop_f64(ops, 5),
            ) {
                let (sx1, sy1) = map_pt(ctm, x0, y1, x1p, y1p);
                let (sx2, sy2) = map_pt(ctm, x0, y1, x2p, y2p);
                let (sx3, sy3) = map_pt(ctm, x0, y1, x3p, y3p);
                let _ = write!(
                    path_d,
                    "C{sx1:.2} {sy1:.2} {sx2:.2} {sy2:.2} {sx3:.2} {sy3:.2}"
                );
            }
        }
        "re" => {
            if let (Some(rx), Some(ry), Some(rw), Some(rh)) = (
                pop_f64(ops, 0),
                pop_f64(ops, 1),
                pop_f64(ops, 2),
                pop_f64(ops, 3),
            ) {
                let (p0x, p0y) = map_pt(ctm, x0, y1, rx, ry);
                let (p1x, p1y) = map_pt(ctm, x0, y1, rx + rw, ry);
                let (p2x, p2y) = map_pt(ctm, x0, y1, rx + rw, ry + rh);
                let (p3x, p3y) = map_pt(ctm, x0, y1, rx, ry + rh);
                *sub_start = (p0x, p0y);
                let _ = write!(
                    path_d,
                    "M{p0x:.2} {p0y:.2}L{p1x:.2} {p1y:.2}L{p2x:.2} {p2y:.2}L{p3x:.2} {p3y:.2}Z"
                );
            }
        }
        "h" => path_d.push('Z'),
        _ => {}
    }
}

fn emit_path(op: &str, path_d: &mut String, gs: &GraphicsState, body: &mut String) {
    if path_d.is_empty() {
        return;
    }
    let close = matches!(op, "s" | "b" | "b*");
    if close && !path_d.ends_with('Z') {
        path_d.push('Z');
    }
    let do_fill = matches!(op, "f" | "F" | "f*" | "B" | "B*" | "b" | "b*");
    let do_stroke = matches!(op, "S" | "s" | "B" | "B*" | "b" | "b*");
    let evenodd = matches!(op, "f*" | "B*" | "b*");

    let mut attrs = format!("<path d=\"{path_d}\"");
    if do_fill {
        let (r, g, b) = gs.fill_rgb;
        let _ = write!(attrs, " fill=\"rgb({r},{g},{b})\"");
        if gs.fill_alpha < 0.999 {
            let _ = write!(attrs, " fill-opacity=\"{:.3}\"", gs.fill_alpha);
        }
        if evenodd {
            attrs.push_str(" fill-rule=\"evenodd\"");
        }
    } else {
        attrs.push_str(" fill=\"none\"");
    }

    if do_stroke {
        let (r, g, b) = gs.stroke_rgb;
        let _ = write!(
            attrs,
            " stroke=\"rgb({r},{g},{b})\" stroke-width=\"{:.2}\" stroke-linecap=\"{}\" stroke-linejoin=\"{}\"",
            gs.line_width, gs.line_cap, gs.line_join
        );
        if gs.line_join == "miter" && (gs.miter_limit - 4.0).abs() > 0.01 {
            let _ = write!(attrs, " stroke-miterlimit=\"{:.2}\"", gs.miter_limit);
        }
        if gs.stroke_alpha < 0.999 {
            let _ = write!(attrs, " stroke-opacity=\"{:.3}\"", gs.stroke_alpha);
        }
        if !gs.dash_array.is_empty() {
            let joined: Vec<String> = gs.dash_array.iter().map(|d| format!("{d:.2}")).collect();
            let _ = write!(attrs, " stroke-dasharray=\"{}\"", joined.join(","));
            if gs.dash_offset.abs() > 0.001 {
                let _ = write!(attrs, " stroke-dashoffset=\"{:.2}\"", gs.dash_offset);
            }
        }
    } else {
        attrs.push_str(" stroke=\"none\"");
    }

    if let Some(ref clip_id) = gs.clip_id {
        let _ = write!(attrs, " clip-path=\"url(#{clip_id})\"");
    }
    attrs.push_str("/>\n");
    body.push_str(&attrs);
    path_d.clear();
}

#[allow(clippy::too_many_arguments)]
fn emit_text(
    op: &str,
    ops: &[Token],
    gs: &GraphicsState,
    ts: &TextState,
    fonts: &HashMap<String, FontInfo>,
    x0: f64,
    y1: f64,
    body: &mut String,
) {
    let raw_bytes = collect_text_bytes(op, ops);
    if raw_bytes.is_empty() {
        return;
    }
    let text = decode_winansi_xml(&raw_bytes);
    if text.is_empty() {
        return;
    }

    let combined = mul_matrix(gs.ctm, ts.tm);
    let sx = combined[4] - x0;
    let sy = y1 - combined[5];
    let scale = combined[0].hypot(combined[1]);
    let eff_size = (ts.font_size * scale).max(1.0);
    let angle_deg = -combined[1].atan2(combined[0]).to_degrees();

    let font = fonts.get(&ts.font_key);
    let family = font.map_or("Helvetica, Arial, sans-serif", |f| f.family.as_str());
    let (r, g, b) = gs.fill_rgb;

    let mut elem = format!(
        "<text x=\"{sx:.2}\" y=\"{sy:.2}\" font-family=\"{family}\" font-size=\"{eff_size:.2}\" fill=\"rgb({r},{g},{b})\""
    );
    if gs.fill_alpha < 0.999 {
        let _ = write!(elem, " fill-opacity=\"{:.3}\"", gs.fill_alpha);
    }
    if font.is_some_and(|f| f.bold) {
        elem.push_str(" font-weight=\"bold\"");
    }
    if font.is_some_and(|f| f.italic) {
        elem.push_str(" font-style=\"italic\"");
    }
    if angle_deg.abs() > 0.05 {
        let _ = write!(
            elem,
            " transform=\"rotate({angle_deg:.2} {sx:.2} {sy:.2})\""
        );
    }
    if let Some(ref clip_id) = gs.clip_id {
        let _ = write!(elem, " clip-path=\"url(#{clip_id})\"");
    }
    let _ = writeln!(elem, ">{text}</text>");
    body.push_str(&elem);
}

fn collect_text_bytes(op: &str, ops: &[Token]) -> Vec<u8> {
    if op == "Tj" {
        return match ops.first() {
            Some(Token::Str(b)) => b.clone(),
            _ => Vec::new(),
        };
    }
    let mut out = Vec::new();
    if let Some(Token::Array(arr)) = ops.first() {
        for item in arr {
            if let Token::Str(b) = item {
                out.extend_from_slice(b);
            }
        }
    }
    out
}

fn decode_winansi_xml(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for &b in bytes {
        let ch = winansi_to_char(b);
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c => out.push(c),
        }
    }
    out
}

fn winansi_to_char(b: u8) -> char {
    const CP1252_80_9F: [char; 32] = [
        '\u{20AC}', '\u{FFFD}', '\u{201A}', '\u{0192}', '\u{201E}', '\u{2026}', '\u{2020}',
        '\u{2021}', '\u{02C6}', '\u{2030}', '\u{0160}', '\u{2039}', '\u{0152}', '\u{FFFD}',
        '\u{017D}', '\u{FFFD}', '\u{FFFD}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}',
        '\u{2022}', '\u{2013}', '\u{2014}', '\u{02DC}', '\u{2122}', '\u{0161}', '\u{203A}',
        '\u{0153}', '\u{FFFD}', '\u{017E}', '\u{0178}',
    ];
    if (0x80..=0x9F).contains(&b) {
        CP1252_80_9F[(b - 0x80) as usize]
    } else {
        b as char
    }
}
