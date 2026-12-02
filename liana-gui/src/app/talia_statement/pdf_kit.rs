//! The hand-built PDF primitives of Talia's documents, ported from Talia for
//! iPhone's `pdfKit.ts` (decided 2026-12-01): page geometry, the brand
//! palette, WinAnsi text escaping, drawing operators, the Talia lockup and
//! the object assembler. Writing the bytes by hand keeps a PDF library out
//! of the build; this is typesetting, not cryptography, and the statement
//! that uses it is pinned by tests, byte for byte against the phone's.
//!
//! Every number is computed with the phone's own arithmetic, in the same
//! order, and printed as JavaScript prints it, so the same input gives the
//! same file on both.
//!
//! Pure: no storage, no clock.

pub const PAGE_W: f64 = 595.0; // A4 portrait, points
pub const PAGE_H: f64 = 842.0;
pub const MARGIN: f64 = 48.0;

// Brand, fixed here on purpose: a PDF is a document, not a themed surface,
// and must look the same wherever it lands, in a light or a dark app.
pub const GREEN: &str = "0.071 0.290 0.220"; // #124A38
pub const OFFWHITE: &str = "0.957 0.945 0.910"; // #F4F1E8
pub const GOLD: &str = "0.882 0.655 0.235"; // #E1A73C
pub const INK: &str = "0.10 0.12 0.11";
pub const FAINT: &str = "0.45 0.47 0.46";
pub const HAIRLINE: &str = "0.85 0.85 0.84";

/// A number as JavaScript's `String(n)` writes it: the shortest form that
/// reads back as the same number, no trailing ".0", and no "-0".
pub fn num(v: f64) -> String {
    if v == 0.0 {
        return "0".to_string();
    }
    format!("{v}")
}

/// WinAnsi-encode for a PDF literal; unrepresentable glyphs degrade to '?'.
/// German is fully covered: umlauts live inside Latin-1, and the German
/// quotation marks are transliterated. The result holds only characters up
/// to U+00FF, each written later as the one byte of the same value.
pub fn pdf_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        let code = ch as u32;
        match ch {
            '\\' | '(' | ')' => {
                out.push('\\');
                out.push(ch);
            }
            '\u{20ac}' => out.push_str("\\200"), // €
            '\u{2248}' => out.push('~'),         // ≈
            '\u{2212}' | '\u{2013}' | '\u{2014}' => out.push('-'),
            '\u{2018}' | '\u{2019}' | '\u{201a}' => out.push('\''),
            '\u{2026}' => out.push_str("..."),
            '\u{201c}' | '\u{201d}' | '\u{201e}' => out.push('"'),
            _ if code <= 0xff => out.push(ch),
            _ => out.push('?'),
        }
    }
    out
}

pub fn text(x: f64, y: f64, size: f64, s: &str, color: &str, bold: bool) -> String {
    format!(
        "BT /{} {} Tf {} rg {} {} Td ({}) Tj ET\n",
        if bold { "F2" } else { "F1" },
        num(size),
        color,
        num(x),
        num(y),
        pdf_escape(s)
    )
}

pub fn rect(x: f64, y: f64, w: f64, h: f64, color: &str) -> String {
    format!(
        "{color} rg {} {} {} {} re f\n",
        num(x),
        num(y),
        num(w),
        num(h)
    )
}

pub fn line(x1: f64, y1: f64, x2: f64, y2: f64, w: f64, color: &str) -> String {
    format!(
        "{color} RG {} w {} {} m {} {} l S\n",
        num(w),
        num(x1),
        num(y1),
        num(x2),
        num(y2)
    )
}

/// The Bézier circle constant.
const K: f64 = 0.5523;

/// Filled circle out of four Béziers.
pub fn circle(cx: f64, cy: f64, r: f64, color: &str) -> String {
    let k = K * r;
    format!(
        "{color} rg {} {} m {} {} {} {} {} {} c {} {} {} {} {} {} c {} {} {} {} {} {} c {} {} {} {} {} {} c f\n",
        num(cx + r),
        num(cy),
        num(cx + r),
        num(cy + k),
        num(cx + k),
        num(cy + r),
        num(cx),
        num(cy + r),
        num(cx - k),
        num(cy + r),
        num(cx - r),
        num(cy + k),
        num(cx - r),
        num(cy),
        num(cx - r),
        num(cy - k),
        num(cx - k),
        num(cy - r),
        num(cx),
        num(cy - r),
        num(cx + k),
        num(cy - r),
        num(cx + r),
        num(cy - k),
        num(cx + r),
        num(cy),
    )
}

/// JavaScript's `Math.round`: to the nearest, a half up.
fn js_round(v: f64) -> f64 {
    let floor = v.floor();
    if v - floor >= 0.5 {
        floor + 1.0
    } else {
        floor
    }
}

/// A computed number trimmed to what a PDF stream reads cleanly.
fn n(v: f64) -> String {
    num(js_round(v * 1000.0) / 1000.0)
}

/// The Talia knot and wordmark, drawn from the iPhone app's lockup geometry
/// (design units, 70 tall), placed with its top-left at (x, y_top) scaled
/// by `s`. Round caps, brand colours: the mark of the app's header.
///
/// The knot is lightened about a tenth for print, as on the phone; the
/// letters are the logo's own outlines (`WORDMARK`), filled.
pub fn talia_lockup(x: f64, y_top: f64, s: f64, stroke_color: &str) -> String {
    let px = |dx: f64| x + dx * s;
    let py = |dy: f64| y_top - dy * s; // design y-down, PDF y-up
                                       // 6.2 rather than the design's 7: the optical correction for print.
    let w = 6.2 * s;
    let mut ops = format!("1 J {stroke_color} RG {} w\n", num(w));
    // Crossbar: M8 22 h30
    ops += &format!(
        "{} {} m {} {} l S\n",
        num(px(8.0)),
        num(py(22.0)),
        num(px(38.0)),
        num(py(22.0))
    );
    // Stem and loop: M22 8 v34, then a 270° loop to (32,32) around (32,42).
    let k = K * 10.0;
    ops += &format!(
        "{} {} m {} {} l {} {} {} {} {} {} c {} {} {} {} {} {} c {} {} {} {} {} {} c S\n",
        num(px(22.0)),
        num(py(8.0)),
        num(px(22.0)),
        num(py(42.0)),
        num(px(22.0)),
        num(py(42.0 + k)),
        num(px(32.0 - k)),
        num(py(52.0)),
        num(px(32.0)),
        num(py(52.0)),
        num(px(32.0 + k)),
        num(py(52.0)),
        num(px(42.0)),
        num(py(42.0 + k)),
        num(px(42.0)),
        num(py(42.0)),
        num(px(42.0)),
        num(py(42.0 - k)),
        num(px(32.0 + k)),
        num(py(32.0)),
        num(px(32.0)),
        num(py(32.0)),
    );
    // The gold dot closing the crossbar.
    ops += &circle(px(45.0), py(22.0), 3.9 * s, GOLD);
    // "alia" completes the word, in the logo's own letters (decided
    // 2026-12-01: the statement showed them in Helvetica).
    ops += &format!("{stroke_color} rg\n");
    ops += &svg_path(WORDMARK, &px, &py);
    ops += "f\n";
    ops
}

/// The letters "alia" of the Talia logo, as `static/logos/talia_logo.svg`
/// draws them, in the lockup's design units (decided 2026-12-01).
const WORDMARK: &str = "M61.68 53.52Q59.96 53.52 58.6 52.86Q57.24 52.2 56.46 50.88Q55.68 49.56 55.68 47.6Q55.68 45.96 56.3 44.8Q56.92 43.64 58.16 42.9Q59.4 42.16 61.239999999999995 41.66Q63.08 41.16 65.56 40.8Q66.92 40.6 67.78 40.400000000000006Q68.64 40.2 69.03999999999999 39.78Q69.44 39.36 69.44 38.519999999999996Q69.44 37.28 68.58 36.38Q67.72 35.480000000000004 65.8 35.480000000000004Q64.64 35.480000000000004 63.58 35.88Q62.519999999999996 36.28 61.76 37.14Q61.0 38.0 60.72 39.4L56.2 38.0Q56.64 36.4 57.480000000000004 35.22Q58.32 34.04 59.56 33.2Q60.8 32.36 62.4 31.96Q64.0 31.56 65.92 31.56Q68.84 31.56 70.72 32.5Q72.6 33.44 73.52 35.42Q74.44 37.4 74.44 40.519999999999996V44.44Q74.44 45.8 74.5 47.26Q74.56 48.72 74.66 50.18Q74.76 51.64 74.92 53.0H70.4Q70.24000000000001 51.88 70.12 50.6Q70.0 49.32 69.92 48.0H69.28Q68.72 49.52 67.68 50.78Q66.64 52.04 65.14 52.78Q63.64 53.52 61.68 53.52ZM63.68 49.8Q64.48 49.8 65.30000000000001 49.519999999999996Q66.12 49.24 66.92 48.68Q67.72 48.12 68.4 47.3Q69.08 46.48 69.56 45.36L69.48 41.8L70.44 41.96Q69.76 42.519999999999996 68.76 42.839999999999996Q67.76 43.16 66.66 43.32Q65.56 43.480000000000004 64.46000000000001 43.7Q63.36 43.92 62.480000000000004 44.260000000000005Q61.6 44.6 61.08 45.22Q60.56 45.84 60.56 46.92Q60.56 48.28 61.44 49.04Q62.32 49.8 63.68 49.8ZM82.88 53.0V24.599999999999998H87.83999999999999V53.0ZM96.52 53.0V32.08H101.55999999999999V53.0ZM99.03999999999999 28.8Q97.52 28.8 96.69999999999999 28.14Q95.88 27.48 95.88 26.240000000000002Q95.88 25.0 96.69999999999999 24.34Q97.52 23.68 99.03999999999999 23.68Q100.64 23.68 101.44 24.32Q102.24 24.96 102.24 26.240000000000002Q102.24 27.48 101.41999999999999 28.14Q100.6 28.8 99.03999999999999 28.8ZM115.07999999999998 53.52Q113.35999999999999 53.52 111.99999999999999 52.86Q110.63999999999999 52.2 109.85999999999999 50.88Q109.08 49.56 109.08 47.6Q109.08 45.96 109.69999999999999 44.8Q110.32 43.64 111.56 42.9Q112.8 42.16 114.63999999999999 41.66Q116.47999999999999 41.16 118.96 40.8Q120.32 40.6 121.17999999999999 40.400000000000006Q122.03999999999999 40.2 122.44 39.78Q122.83999999999999 39.36 122.83999999999999 38.519999999999996Q122.83999999999999 37.28 121.97999999999999 36.38Q121.11999999999999 35.480000000000004 119.19999999999999 35.480000000000004Q118.03999999999999 35.480000000000004 116.97999999999999 35.88Q115.91999999999999 36.28 115.16 37.14Q114.39999999999999 38.0 114.11999999999999 39.4L109.6 38.0Q110.03999999999999 36.4 110.88 35.22Q111.72 34.04 112.96 33.2Q114.19999999999999 32.36 115.79999999999998 31.96Q117.39999999999999 31.56 119.32 31.56Q122.24 31.56 124.12 32.5Q126.0 33.44 126.91999999999999 35.42Q127.83999999999999 37.4 127.83999999999999 40.519999999999996V44.44Q127.83999999999999 45.8 127.89999999999999 47.26Q127.96 48.72 128.06 50.18Q128.16 51.64 128.32 53.0H123.79999999999998Q123.63999999999999 51.88 123.51999999999998 50.6Q123.39999999999999 49.32 123.32 48.0H122.67999999999999Q122.11999999999999 49.52 121.07999999999998 50.78Q120.03999999999999 52.04 118.53999999999999 52.78Q117.03999999999999 53.52 115.07999999999998 53.52ZM117.07999999999998 49.8Q117.88 49.8 118.69999999999999 49.519999999999996Q119.52 49.24 120.32 48.68Q121.11999999999999 48.12 121.79999999999998 47.3Q122.47999999999999 46.48 122.96 45.36L122.88 41.8L123.83999999999999 41.96Q123.16 42.519999999999996 122.16 42.839999999999996Q121.16 43.16 120.06 43.32Q118.96 43.480000000000004 117.85999999999999 43.7Q116.75999999999999 43.92 115.88 44.260000000000005Q114.99999999999999 44.6 114.47999999999999 45.22Q113.96 45.84 113.96 46.92Q113.96 48.28 114.84 49.04Q115.72 49.8 117.07999999999998 49.8Z";

/// An SVG path of absolute M, L, H, V, Q and Z commands, as PDF path
/// operators placed by `px` and `py`. A quadratic curve becomes the cubic
/// that draws the same curve.
fn svg_path(d: &str, px: &impl Fn(f64) -> f64, py: &impl Fn(f64) -> f64) -> String {
    let mut out = String::new();
    let (mut cx, mut cy, mut sx, mut sy) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
    let mut command = ' ';
    let mut args: Vec<f64> = Vec::new();
    let mut flush = |command: char, args: &[f64], out: &mut String| {
        let point = |x: f64, y: f64| format!("{} {}", n(px(x)), n(py(y)));
        match command {
            'M' | 'L' => {
                for (i, pair) in args.chunks_exact(2).enumerate() {
                    let op = if command == 'M' && i == 0 { "m" } else { "l" };
                    *out += &format!("{} {op}\n", point(pair[0], pair[1]));
                    (cx, cy) = (pair[0], pair[1]);
                    if op == "m" {
                        (sx, sy) = (cx, cy);
                    }
                }
            }
            'H' => {
                for x in args {
                    *out += &format!("{} l\n", point(*x, cy));
                    cx = *x;
                }
            }
            'V' => {
                for y in args {
                    *out += &format!("{} l\n", point(cx, *y));
                    cy = *y;
                }
            }
            'Q' => {
                for quad in args.chunks_exact(4) {
                    let (qx, qy, x, y) = (quad[0], quad[1], quad[2], quad[3]);
                    let c1 = (cx + 2.0 / 3.0 * (qx - cx), cy + 2.0 / 3.0 * (qy - cy));
                    let c2 = (x + 2.0 / 3.0 * (qx - x), y + 2.0 / 3.0 * (qy - y));
                    *out += &format!(
                        "{} {} {} c\n",
                        point(c1.0, c1.1),
                        point(c2.0, c2.1),
                        point(x, y)
                    );
                    (cx, cy) = (x, y);
                }
            }
            'Z' => {
                *out += "h\n";
                (cx, cy) = (sx, sy);
            }
            _ => {}
        }
    };
    let mut number = String::new();
    for ch in d.chars().chain(std::iter::once(' ')) {
        if ch.is_ascii_digit() || ch == '.' || (ch == '-' && number.is_empty()) {
            number.push(ch);
            continue;
        }
        if !number.is_empty() {
            args.push(number.parse().unwrap_or(0.0));
            number.clear();
        }
        if ch == '-' {
            number.push(ch);
        } else if ch.is_ascii_alphabetic() {
            flush(command, &args, &mut out);
            args.clear();
            command = ch;
        }
    }
    flush(command, &args, &mut out);
    out
}

/// Helvetica's widths (per 1000 units) for the printable ASCII range, ' '
/// to '~', from the standard-14 metrics.
const HELV_UNITS: [u16; 95] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278,
    278, // ' ' to '/'
    556, 556, 556, 556, 556, 556, 556, 556, 556, 556, 278, 278, 584, 584, 584,
    556, // '0' to '?'
    1015, 667, 667, 722, 722, 667, 611, 778, 722, 278, 500, 667, 556, 833, 722,
    778, // '@' to 'O'
    667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, 278, 278, 278, 469,
    556, // 'P' to '_'
    333, 556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500, 222, 833, 556,
    556, // '`' to 'o'
    556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584, // 'p' to '~'
];

/// One character's width in em; an unknown glyph counts as a digit's.
fn helv_width(ch: char) -> f64 {
    let code = ch as u32;
    if (32..127).contains(&code) {
        f64::from(HELV_UNITS[(code - 32) as usize]) / 1000.0
    } else {
        0.556
    }
}

/// Width of `s` at `size` points. Bold runs about 6% wider in
/// Helvetica-Bold; the flag keeps right-aligned figures honest.
pub fn text_width(s: &str, size: f64, bold: bool) -> f64 {
    let mut units = 0.0;
    for ch in s.chars() {
        units += helv_width(ch);
    }
    units * size * if bold { 1.06 } else { 1.0 }
}

/// Right-aligned text: the same operator, placed by its measured width.
pub fn text_right(x_right: f64, y: f64, size: f64, s: &str, color: &str, bold: bool) -> String {
    text(x_right - text_width(s, size, bold), y, size, s, color, bold)
}

/// Cut `s` to `max_width`, ending in "..." when something had to go. A cell
/// has a hard edge and the next column behind it, so text that does not fit
/// is shortened rather than allowed to overprint.
pub fn fit_text(s: &str, size: f64, max_width: f64) -> String {
    if text_width(s, size, false) <= max_width {
        return s.to_string();
    }
    let ellipsis = "...";
    let budget = max_width - text_width(ellipsis, size, false);
    if budget <= 0.0 {
        return String::new();
    }
    let mut out = String::new();
    for ch in s.chars() {
        let mut candidate = out.clone();
        candidate.push(ch);
        if text_width(&candidate, size, false) > budget {
            break;
        }
        out = candidate;
    }
    format!("{}{ellipsis}", out.trim_end())
}

/// The largest of `sizes` at which `s` fits, or the smallest when none does
/// (the caller then trims with `fit_text`): a long vault name shrinks a
/// little before it is cut.
pub fn fit_size(s: &str, sizes: &[f64], max_width: f64) -> f64 {
    for &size in sizes {
        if text_width(s, size, false) <= max_width {
            return size;
        }
    }
    sizes[sizes.len() - 1]
}

/// Greedy word wrap to a width, for the footer's paragraphs.
pub fn wrap_text(s: &str, size: f64, max_width: f64) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = String::new();
    for word in s.split_whitespace() {
        let candidate = if current.is_empty() {
            word.to_string()
        } else {
            format!("{current} {word}")
        };
        if !current.is_empty() && text_width(&candidate, size, false) > max_width {
            lines.push(std::mem::replace(&mut current, word.to_string()));
        } else {
            current = candidate;
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

/// Append `s` as bytes: every character is at most U+00FF here (text went
/// through `pdf_escape`), and is written as the byte of the same value.
fn push_latin1(out: &mut Vec<u8>, s: &str) {
    out.extend(s.chars().map(|c| (c as u32 & 0xff) as u8));
}

/// Wrap each page's content stream into a finished PDF file.
pub fn assemble_pdf(contents: &[String]) -> Vec<u8> {
    let first_page_obj = 5;
    let mut objects: Vec<String> = vec![String::new(); first_page_obj + contents.len() * 2];
    let mut page_ids = Vec::new();
    for (p, content) in contents.iter().enumerate() {
        let page_id = first_page_obj + p * 2;
        let content_id = page_id + 1;
        page_ids.push(page_id);
        objects[page_id] = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} {}] /Contents {content_id} 0 R /Resources << /Font << /F1 3 0 R /F2 4 0 R >> >> >>",
            num(PAGE_W),
            num(PAGE_H)
        );
        objects[content_id] = format!(
            "<< /Length {} >>\nstream\n{content}endstream",
            content.chars().count()
        );
    }
    objects[1] = "<< /Type /Catalog /Pages 2 0 R >>".to_string();
    objects[2] = format!(
        "<< /Type /Pages /Kids [{}] /Count {} >>",
        page_ids
            .iter()
            .map(|id| format!("{id} 0 R"))
            .collect::<Vec<_>>()
            .join(" "),
        page_ids.len()
    );
    objects[3] =
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>"
            .to_string();
    objects[4] =
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>"
            .to_string();

    let mut body: Vec<u8> = b"%PDF-1.4\n".to_vec();
    let mut offsets = vec![0usize; objects.len()];
    for (i, object) in objects.iter().enumerate().skip(1) {
        offsets[i] = body.len();
        push_latin1(&mut body, &format!("{i} 0 obj\n{object}\nendobj\n"));
    }
    let xref_at = body.len();
    let mut tail = format!("xref\n0 {}\n0000000000 65535 f \n", objects.len());
    for offset in offsets.iter().skip(1) {
        tail += &format!("{offset:010} 00000 n \n");
    }
    tail += &format!(
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_at}\n%%EOF\n",
        objects.len()
    );
    push_latin1(&mut body, &tail);
    body
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_read_as_javascript_writes_them() {
        assert_eq!(num(818.0), "818");
        assert_eq!(num(-0.0), "0");
        assert_eq!(num(8.5), "8.5");
        assert_eq!(num(0.1 + 0.2), "0.30000000000000004");
        assert_eq!(num(48.0 + 166.33333333333334), "214.33333333333334");
        assert_eq!(n(0.0255 * 20.0), "0.51");
        assert_eq!(js_round(2.5), 3.0);
        assert_eq!(js_round(-2.5), -2.0);
    }

    #[test]
    fn escapes_what_a_pdf_literal_cannot_hold() {
        assert_eq!(pdf_escape("a(b)c\\"), "a\\(b\\)c\\\\");
        assert_eq!(pdf_escape("vault’s – €"), "vault's - \\200");
        assert_eq!(pdf_escape("Gebühr"), "Gebühr");
        assert_eq!(pdf_escape("日本"), "??");
    }

    #[test]
    fn measures_helvetica() {
        // 64 'a's at 1pt: what the transaction id column is sized by.
        assert!((text_width(&"a".repeat(64), 1.0, false) - 35.584).abs() < 1e-9);
        assert!(text_width("ABC", 10.0, true) > text_width("ABC", 10.0, false));
        assert_eq!(fit_text("short", 10.0, 100.0), "short");
        let cut = fit_text(&"x".repeat(300), 6.5, 100.0);
        assert!(cut.ends_with("...") && text_width(&cut, 6.5, false) <= 100.0);
        assert_eq!(fit_size("x", &[8.5, 8.0], 100.0), 8.5);
        assert_eq!(
            wrap_text("one two three", 10.0, 40.0),
            vec!["one two".to_string(), "three".to_string()]
        );
    }

    #[test]
    fn assembles_a_readable_file() {
        let pdf = assemble_pdf(&["BT ET\n".to_string()]);
        let text: String = pdf.iter().map(|b| *b as char).collect();
        assert!(text.starts_with("%PDF-1.4\n"));
        assert!(text.ends_with("%%EOF\n"));
        assert!(text.contains("/Count 1"));
        let xref = text.find("xref").unwrap();
        assert!(text.contains(&format!("startxref\n{xref}\n")));
    }
}
