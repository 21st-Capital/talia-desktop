//! The vault account statement laid out the way a bank lays one out, ported
//! from Talia for iPhone's `statementPdf.ts` (decided 2026-12-01).
//!
//! The order a reader expects, top to bottom: who issued it, what the
//! document is, which period it covers, which account it belongs to, what
//! the balance did, then the transactions, then the small print. The
//! identity block is where it differs from a bank's: Talia does no KYC, so
//! there is no account holder to name. A vault is identified by its own name
//! and its signing rule instead, which is what a reader needs to check.
//!
//! Layout only: the caller computes every string. The phone's version also
//! lays out the portfolio statement; the desktop has no portfolios, so only
//! the vault statement's options are here.

use super::{
    pdf_kit::{
        assemble_pdf, fit_size, fit_text, line, rect, talia_lockup, text, text_right, text_width,
        wrap_text, FAINT, GOLD, GREEN, HAIRLINE, INK, MARGIN, OFFWHITE, PAGE_H, PAGE_W,
    },
    text::{strings, Lang, ISSUER},
};

/// One line of the table.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StatementRow {
    pub date: String,
    pub kind: String,
    pub amount: String,
    pub fee: String,
    pub balance: String,
    /// The last column: the full transaction id, or what a folded row holds.
    pub note: String,
    /// A small second line under the row: the client's own note.
    pub sub: Option<String>,
    /// Drawn in brand green: money that came in.
    pub accent: bool,
    /// A balance line (brought forward, carried out) rather than a payment.
    /// Its label is long and its amount cells are empty, so it may run
    /// across them and is left out of the column measuring.
    pub span: bool,
}

pub struct SummaryItem {
    pub label: String,
    pub value: String,
    /// Ruled off above and drawn heavier: the closing balance.
    pub strong: bool,
}

impl SummaryItem {
    pub fn new(label: &str, value: String) -> Self {
        Self {
            label: label.to_string(),
            value,
            strong: false,
        }
    }
}

/// A fact under the title the reader can CHECK: never an invented reference.
pub struct IdentityCell {
    pub label: String,
    pub value: String,
}

impl IdentityCell {
    pub fn new(label: &str, value: &str) -> Self {
        Self {
            label: label.to_string(),
            value: value.to_string(),
        }
    }
}

pub struct StatementPdfInput {
    pub lang: Lang,
    /// "Vault account statement".
    pub document_title: String,
    /// The facts under the title, three to a row.
    pub identity: Vec<IdentityCell>,
    /// Headings of the five measured columns, in the row's field order.
    pub column_labels: [&'static str; 5],
    /// The last column, the transaction id. It shrinks its type until all 64
    /// characters fit, because a cut id is worthless.
    pub last_column_label: &'static str,
    /// "1 August 2026 - 28 August 2026", or the all-time label.
    pub period_label: String,
    pub generated_on_label: String,
    pub summary: Vec<SummaryItem>,
    pub rows: Vec<StatementRow>,
    /// Shown under the table when the period holds nothing.
    pub empty_note: Option<&'static str>,
}

const ROW_SIZE: f64 = 8.5;
const HEAD_SIZE: f64 = 9.0;
const TXID_SIZE: f64 = 6.9;
const TXID_MIN_SIZE: f64 = 5.8;
const TXID_MAX: usize = 64;
const ROW_H: f64 = 17.0;
const SUB_H: f64 = 10.0;
/// Breathing room between two columns.
const GAP: f64 = 9.0;

struct Columns {
    x: [f64; 6],
    txid_size: f64,
}

/// Column positions measured from the content itself, never guessed: a
/// German word ("Auffrischung" is half again as long as "Refresh") must not
/// run into the next column. The transaction id takes what is left, its
/// type scaled so all 64 characters still fit.
fn column_layout(input: &StatementPdfInput) -> Columns {
    let mut widths: Vec<f64> = input
        .column_labels
        .iter()
        .map(|h| text_width(h, HEAD_SIZE, true))
        .collect();
    for r in &input.rows {
        let cells = [&r.date, &r.kind, &r.amount, &r.fee, &r.balance];
        for (i, cell) in cells.iter().enumerate() {
            // A balance line's long label overflows the empty cells beside
            // it on purpose, so it must not stretch the TYPE column.
            if r.span && i == 1 {
                continue;
            }
            widths[i] = widths[i].max(text_width(cell, ROW_SIZE, i == 1));
        }
    }
    let mut x = [0.0; 6];
    let mut cursor = MARGIN;
    for (i, w) in widths.iter().enumerate() {
        x[i] = cursor;
        cursor += w + GAP;
    }
    x[5] = cursor;
    let available = PAGE_W - MARGIN - cursor;
    let per_point = text_width(&"a".repeat(TXID_MAX), 1.0, false);
    let txid_size = TXID_MIN_SIZE.max(TXID_SIZE.min(available / per_point));
    Columns { x, txid_size }
}

const BAND_H: f64 = 118.0;
const CONT_BAND_H: f64 = 48.0;

fn row_height(r: &StatementRow) -> f64 {
    ROW_H + if r.sub.is_some() { SUB_H } else { 0.0 }
}

/// Everything under the table: the legal paragraph, the help line, the rule
/// and the page number. Returns the operators and where the table stops.
fn footer_block(input: &StatementPdfInput, page: usize, page_count: usize) -> (String, f64) {
    let s = strings(input.lang);
    let width = PAGE_W - 2.0 * MARGIN;
    let legal = wrap_text(s.legal_line, 6.8, width);
    let rule_y = 84.0;
    let help_y = 96.0;
    let legal_top = help_y + 12.0 + (legal.len() as f64 - 1.0) * 9.0;
    let mut ops = String::new();
    for (i, l) in legal.iter().enumerate() {
        ops += &text(MARGIN, legal_top - i as f64 * 9.0, 6.8, l, FAINT, false);
    }
    ops += &text(MARGIN, help_y, 7.2, s.help, FAINT, false);
    ops += &line(MARGIN, rule_y, PAGE_W - MARGIN, rule_y, 0.5, HAIRLINE);
    ops += &text(
        MARGIN,
        rule_y - 14.0,
        6.5,
        &format!("{} - {}", ISSUER.brand, ISSUER.web),
        FAINT,
        false,
    );
    ops += &text_right(
        PAGE_W - MARGIN,
        rule_y - 14.0,
        6.5,
        &s.page(page + 1, page_count),
        FAINT,
        false,
    );
    (ops, legal_top + 14.0)
}

/// The green letterhead: the mark, who stands behind it, and the issuer's
/// registered details, the way a bank prints them above everything else.
fn letterhead() -> String {
    let mut ops = rect(0.0, PAGE_H - BAND_H, PAGE_W, BAND_H, GREEN);
    ops += &talia_lockup(MARGIN, PAGE_H - 24.0, 0.5, OFFWHITE);
    // Talia: in the regular weight, as on the website (decided 2026-12-01).
    ops += &text(MARGIN, PAGE_H - 78.0, 8.0, ISSUER.powered_by, GOLD, false);
    let right = PAGE_W - MARGIN;
    ops += &text_right(right, PAGE_H - 38.0, 7.6, ISSUER.legal_name, OFFWHITE, true);
    ops += &text_right(
        right,
        PAGE_H - 50.0,
        7.0,
        ISSUER.address_line1,
        OFFWHITE,
        false,
    );
    ops += &text_right(
        right,
        PAGE_H - 60.0,
        7.0,
        ISSUER.address_line2,
        OFFWHITE,
        false,
    );
    ops += &text_right(right, PAGE_H - 70.0, 7.0, ISSUER.country, OFFWHITE, false);
    ops += &text_right(
        right,
        PAGE_H - 82.0,
        7.0,
        &format!("{} {}", strings(Lang::En).license_label, ISSUER.license_no),
        OFFWHITE,
        false,
    );
    ops
}

/// Title, period, generation date and the vault's identity grid. Returns
/// the y the summary panel starts from.
fn document_head(input: &StatementPdfInput) -> (String, f64) {
    let s = strings(input.lang);
    let mut ops = letterhead();
    let title_y = PAGE_H - BAND_H - 42.0;
    ops += &text(MARGIN, title_y, 19.0, &input.document_title, INK, true);
    ops += &text(MARGIN, title_y - 22.0, 10.5, &input.period_label, INK, true);
    ops += &text(
        MARGIN,
        title_y - 38.0,
        8.5,
        &format!("{}: {}", s.generated_on, input.generated_on_label),
        FAINT,
        false,
    );
    let rule_y = title_y - 50.0;
    ops += &line(MARGIN, rule_y, PAGE_W - MARGIN, rule_y, 0.5, HAIRLINE);

    // The identity block: facts about the vault, and nothing invented. Each
    // cell is fitted to its column: a long vault name or a German policy
    // shrinks a little first, and is trimmed only when even that will not
    // do.
    let col_w = (PAGE_W - 2.0 * MARGIN) / 3.0;
    let cell_w = col_w - 12.0; // gutter
    let cells = &input.identity;
    // Three to a row; a fourth fact starts a second row.
    let rows = cells.len().div_ceil(3);
    for (i, c) in cells.iter().enumerate() {
        let y = rule_y - 18.0 - (i / 3) as f64 * 30.0;
        let x = MARGIN + (i % 3) as f64 * col_w;
        ops += &text(x, y, 8.0, &fit_text(&c.label, 8.0, cell_w), INK, true);
        let size = fit_size(&c.value, &[8.5, 8.0, 7.5, 7.0], cell_w);
        ops += &text(
            x,
            y - 12.0,
            size,
            &fit_text(&c.value, size, cell_w),
            FAINT,
            false,
        );
    }
    let grid_bottom = rule_y - 18.0 - (rows as f64 - 1.0) * 30.0 - 22.0;
    ops += &line(
        MARGIN,
        grid_bottom,
        PAGE_W - MARGIN,
        grid_bottom,
        0.5,
        HAIRLINE,
    );
    (ops, grid_bottom)
}

/// The summary panel: the titled box with the balance the period opened and
/// closed on.
fn summary_panel(input: &StatementPdfInput, top: f64) -> (String, f64) {
    let s = strings(input.lang);
    let items = &input.summary;
    let panel_h = items.len() as f64 * 19.0 + 26.0 + 18.0;
    let panel_top = top - 16.0;
    let mut ops = rect(
        MARGIN,
        panel_top - panel_h,
        PAGE_W - 2.0 * MARGIN,
        panel_h,
        OFFWHITE,
    );
    ops += &rect(MARGIN, panel_top - panel_h, 3.0, panel_h, GOLD);
    ops += &text(
        MARGIN + 16.0,
        panel_top - 20.0,
        9.0,
        s.summary_title,
        GREEN,
        true,
    );
    for (i, item) in items.iter().enumerate() {
        let y = panel_top - 40.0 - i as f64 * 19.0;
        if item.strong {
            ops += &line(
                MARGIN + 16.0,
                y + 13.0,
                PAGE_W - MARGIN - 16.0,
                y + 13.0,
                0.5,
                HAIRLINE,
            );
        }
        ops += &text(
            MARGIN + 16.0,
            y,
            10.0,
            &item.label,
            if item.strong { INK } else { FAINT },
            item.strong,
        );
        ops += &text(MARGIN + 190.0, y, 10.0, &item.value, INK, true);
    }
    (ops, panel_top - panel_h)
}

/// Build the statement: raw PDF bytes.
pub fn build_statement_pdf(input: &StatementPdfInput) -> Vec<u8> {
    // Page 1 holds the head and the panel; the pages after it a slim band
    // and the table alone.
    let col = column_layout(input);
    let (head_ops, head_bottom) = document_head(input);
    let (panel_ops, panel_bottom) = summary_panel(input, head_bottom);
    let first_table_top = panel_bottom - 34.0;
    let cont_table_top = PAGE_H - CONT_BAND_H - 44.0;
    // The footer's height depends on how many lines the legal paragraph
    // wraps to, which depends on the language: measured once, on page 1.
    let footer_top = footer_block(input, 0, 1).1;

    let mut pages_rows: Vec<Vec<&StatementRow>> = Vec::new();
    let mut remaining = input.rows.iter().peekable();
    let mut first = true;
    loop {
        let top = if first {
            first_table_top
        } else {
            cont_table_top
        };
        let budget = top - footer_top - 24.0;
        let mut page = Vec::new();
        let mut used = 0.0;
        while let Some(next) = remaining.peek() {
            if !page.is_empty() && used + row_height(next) > budget {
                break;
            }
            used += row_height(next);
            page.push(remaining.next().expect("peeked"));
        }
        pages_rows.push(page);
        first = false;
        if remaining.peek().is_none() {
            break;
        }
    }

    let page_count = pages_rows.len();
    let contents: Vec<String> = pages_rows
        .iter()
        .enumerate()
        .map(|(p, rows)| {
            let mut ops = String::new();
            if p == 0 {
                ops += &head_ops;
                ops += &panel_ops;
            } else {
                ops += &rect(0.0, PAGE_H - CONT_BAND_H, PAGE_W, CONT_BAND_H, GREEN);
                ops += &talia_lockup(MARGIN, PAGE_H - 8.0, 0.32, OFFWHITE);
                ops += &text_right(
                    PAGE_W - MARGIN,
                    PAGE_H - 30.0,
                    8.0,
                    &format!("{} ({})", input.document_title, input.period_label),
                    OFFWHITE,
                    false,
                );
            }

            let top = if p == 0 {
                first_table_top
            } else {
                cont_table_top
            };
            let heads = input
                .column_labels
                .iter()
                .chain(std::iter::once(&input.last_column_label));
            for (i, h) in heads.enumerate() {
                ops += &text(col.x[i], top, HEAD_SIZE, h, FAINT, true);
            }
            ops += &line(MARGIN, top - 6.0, PAGE_W - MARGIN, top - 6.0, 1.0, GOLD);

            let mut y = top - 22.0;
            for r in rows {
                ops += &text(col.x[0], y, ROW_SIZE, &r.date, INK, false);
                ops += &text(
                    col.x[1],
                    y,
                    ROW_SIZE,
                    &r.kind,
                    if r.accent { GREEN } else { INK },
                    true,
                );
                ops += &text(col.x[2], y, ROW_SIZE, &r.amount, INK, false);
                ops += &text(col.x[3], y, ROW_SIZE, &r.fee, INK, false);
                ops += &text(col.x[4], y, ROW_SIZE, &r.balance, INK, false);
                // Fitted, not just capped: with very wide amounts the id
                // column can be squeezed past the point where 64 characters
                // fit at its smallest size, and an id running off the page is
                // worse than a trimmed one (the CSV always carries it whole).
                let note: String = r.note.chars().take(TXID_MAX).collect();
                ops += &text(
                    col.x[5],
                    y,
                    col.txid_size,
                    &fit_text(&note, col.txid_size, PAGE_W - MARGIN - col.x[5]),
                    FAINT,
                    false,
                );
                if let Some(sub) = &r.sub {
                    // The client's own note, trimmed to the page: the CSV
                    // carries it whole.
                    ops += &text(
                        col.x[0],
                        y - 8.5,
                        6.5,
                        &fit_text(sub, 6.5, PAGE_W - 2.0 * MARGIN),
                        FAINT,
                        false,
                    );
                }
                let div_y = y - if r.sub.is_some() { 13.0 } else { 5.0 };
                ops += &line(MARGIN, div_y, PAGE_W - MARGIN, div_y, 0.5, HAIRLINE);
                y -= row_height(r);
            }
            // A quiet period still shows the balance it carried, so the note
            // goes BELOW those lines rather than replacing them.
            if let Some(note) = input.empty_note.filter(|_| p == page_count - 1) {
                ops += &text(MARGIN, y - 8.0, 9.0, note, FAINT, false);
            }

            ops += &footer_block(input, p, page_count).0;
            ops
        })
        .collect();

    assemble_pdf(&contents)
}
