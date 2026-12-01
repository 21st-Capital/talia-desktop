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
/// The phone's notes on its weight hold here too: Helvetica regular with a
/// measured stroke for the wordmark, and the whole lockup lightened about a
/// tenth for print, knot and letters together.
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
    // "alia" completes the word. q/Q keeps the render mode and the letter
    // spacing from leaking into the text drawn after the mark.
    let size = 40.0 * s;
    ops += &format!(
        "q BT /F1 {} Tf {stroke_color} rg {stroke_color} RG {} w 2 Tr {} Tc {} {} Td (alia) Tj ET Q\n",
        n(size),
        n(0.0255 * size),
        n(0.075 * size),
        n(px(54.0)),
        n(py(53.0)),
    );
    ops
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
