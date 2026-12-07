//! Talia: the transaction diagram of Sparrow Wallet (decided 2026-12-01).
//!
//! Drawn after Sparrow's `TransactionDiagram` and `TransactionDiagramLabel`
//! (github.com/sparrowwallet/sparrow, Apache-2.0), in our own code on an iced
//! canvas: the coins spent on the left, each with a dot as large as its
//! share, joined by curves to "Transaction" in the middle; curves out of it
//! to every output on the right, each with its icon (a payment's paper
//! plane, a payment to the vault's own address's return arrows, change's
//! coins, the fee's hand). Past eight coins (or six payments) the last row
//! stands for the rest, "3 more…". Under the drawing, one line per output,
//! "Pay 0.01500000 BTC to tb1q…", that the two arrows page through; a click
//! on its address copies it. Hovering a row, "Transaction" or the fee shows
//! what Sparrow's tooltip shows. Every colour is the theme's. The vault's
//! own coins come without their address, which the diagram never shows or
//! copies: they go by their label (decided 2026-12-07).
//!
//! Sparrow's numbers are kept: a diagram 210 high (150 in a low window), up
//! to 8 coins and 6 payments (6 and 4 in a low window), connectors 140 wide
//! that give way down to 80, dots of radius 1 to 7, rows 17 (coins) and 20
//! (outputs) high in its spacing formula.

use std::rc::Rc;

use bitcoin::{Amount, OutPoint};
use iced::{
    advanced::text as advanced_text,
    alignment::Vertical,
    mouse,
    widget::{
        canvas::{self, path::arc::Elliptical, Canvas, Frame, LineCap, LineJoin, Path, Stroke},
        Stack,
    },
    Color, Font, Length, Pixels, Point, Radians, Rectangle, Renderer, Size, Vector,
};
use liana_i18n::t;

use crate::{
    component::{
        amount::btc_exact,
        text::{cut_to_width, scale},
    },
    font,
    theme::Theme,
    widget::Element,
};

/// A coin the transaction spends.
#[derive(Debug, Clone, PartialEq)]
pub struct Input {
    /// The coin's label, if it has one.
    pub label: Option<String>,
    pub outpoint: OutPoint,
    /// None for a coin of the vault's own, its address used.
    pub address: Option<String>,
    pub amount: Option<Amount>,
}

/// What an output is to the vault.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// To an address outside the vault.
    Payment,
    /// To one of the vault's own receive addresses.
    Consolidation,
    /// Back to the vault's change.
    Change,
}

/// A coin the transaction creates.
#[derive(Debug, Clone, PartialEq)]
pub struct Output {
    pub kind: Kind,
    /// Its label, an address book name, or "Change"; None shows the address.
    pub label: Option<String>,
    /// None for an output without an address: a payment's is left out, as
    /// Sparrow leaves it out; the vault's own is drawn by its label.
    pub address: Option<String>,
    pub amount: Amount,
}

impl Output {
    /// Whether the diagram draws it: a payment needs an address.
    fn drawn(&self) -> bool {
        self.address.is_some() || self.kind != Kind::Payment
    }

    /// Its label, else for the vault's own coin without an address "This
    /// vault"; None where its address stands for it.
    fn name(&self) -> Option<String> {
        self.label
            .clone()
            .filter(|label| !label.is_empty())
            .or_else(|| self.address.is_none().then(|| t!("tx-this-vault")))
    }
}

/// What the diagram draws.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Diagram {
    pub inputs: Vec<Input>,
    pub outputs: Vec<Output>,
    pub fee: Option<Amount>,
    /// The lines of "Transaction"'s tooltip: its size, virtual size, fee rate.
    pub about: Vec<String>,
}

const MAX_COINS: usize = 8;
const REDUCED_MAX_COINS: usize = MAX_COINS - 2;
const MAX_PAYMENTS: usize = 6;
const REDUCED_MAX_PAYMENTS: usize = MAX_PAYMENTS - 2;
const DIAGRAM_HEIGHT: f32 = 210.0;
const REDUCED_DIAGRAM_HEIGHT: f32 = DIAGRAM_HEIGHT - 60.0;
/// The largest dot; the curves start and end this far inside their column.
const MAX_RADIUS: f32 = 7.0;
/// The row heights Sparrow spreads the coins and the outputs by.
const INPUT_ROW: f32 = 17.0;
const OUTPUT_ROW: f32 = 20.0;
const CONNECTOR_WIDTH: f32 = 140.0;
const MIN_CONNECTOR_WIDTH: f32 = 80.0;
/// A label column keeps this much before its connector gives way.
const LABELS_MIN_WIDTH: f32 = 150.0;
/// Room between a label and its dot, and at the outer end of the outputs.
const LABEL_PAD: f32 = 10.0;
const OUTER_PAD: f32 = 20.0;
/// "Transaction"'s column is its text and this on each side.
const TX_PAD: f32 = 10.0;
const ICON: f32 = 12.0;
const ICON_GAP: f32 = 5.0;
/// Room between the diagram and the line under it.
const SUMMARY_GAP: f32 = 8.0;
const SUMMARY_HEIGHT: f32 = 22.0;
const ARROW: f32 = 18.0;
/// Room between two groups of an address.
const CHUNK_GAP: f32 = 3.0;
const CHUNK_SIZE: usize = 4;
/// Characters of an address a diagram label keeps: "tb1qqurs…".
const LABEL_ADDRESS_CHARS: usize = 8;
const LINE_HEIGHT: f32 = 1.3;
const TIP_PAD: f32 = 8.0;
const TIP_OFFSET: Vector = Vector::new(12.0, 16.0);
/// Stands for the address in a sentence while it is translated.
const ADDRESS_MARK: &str = "\u{E0FF}";

/// The diagram and its line, as wide as it is given. `reduced` is Sparrow's
/// low window: a shorter diagram with fewer rows before "more…".
/// `on_copy` turns an address clicked in the line into a message.
///
/// Two canvases, one over the other: the diagram, and its tooltips above it
/// in a layer of their own, as a canvas draws all its words over all its
/// shapes and a tooltip's box would not cover the labels under it.
pub fn diagram<'a, M: 'a>(
    diagram: Diagram,
    reduced: bool,
    on_copy: impl Fn(String) -> M + 'a,
) -> Element<'a, M> {
    let limits = Limits::of(reduced);
    let height = limits.height + SUMMARY_GAP + SUMMARY_HEIGHT;
    let diagram = Rc::new(diagram);
    let below = Canvas::<Program<'a, M>, M, Theme, Renderer>::new(Program {
        diagram: diagram.clone(),
        limits,
        on_copy: Some(Box::new(on_copy)),
    })
    .width(Length::Fill)
    .height(height);
    let tips = Canvas::<Program<'a, M>, M, Theme, Renderer>::new(Program {
        diagram,
        limits,
        on_copy: None,
    })
    .width(Length::Fill)
    .height(height);
    Stack::with_children([below.into(), tips.into()])
        .width(Length::Fill)
        .height(height)
        .into()
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Limits {
    height: f32,
    inputs: usize,
    payments: usize,
}

impl Limits {
    fn of(reduced: bool) -> Self {
        if reduced {
            Self {
                height: REDUCED_DIAGRAM_HEIGHT,
                inputs: REDUCED_MAX_COINS,
                payments: REDUCED_MAX_PAYMENTS,
            }
        } else {
            Self {
                height: DIAGRAM_HEIGHT,
                inputs: MAX_COINS,
                payments: MAX_PAYMENTS,
            }
        }
    }
}

// ─── the layout ─────────────────────────────────────────────────────────────

/// A row of the diagram: one input or output, or the rest grouped.
#[derive(Debug, Clone, PartialEq)]
enum Row {
    One(usize),
    More(Vec<usize>),
}

/// The coins as rows: all of them, or the first `max - 1` and the rest in
/// one "more…" row.
fn group_inputs(count: usize, max: usize) -> Vec<Row> {
    if count <= max {
        return (0..count).map(Row::One).collect();
    }
    let mut rows: Vec<Row> = (0..max - 1).map(Row::One).collect();
    rows.push(Row::More((max - 1..count).collect()));
    rows
}

/// The outputs drawn, as rows. Past `max` payments the first
/// `max - 1` stay and the rest are one "more…" row where the last kept
/// payment was; change always keeps its own row.
fn group_outputs(outputs: &[Output], max: usize) -> Vec<Row> {
    let shown: Vec<usize> = (0..outputs.len()).filter(|i| outputs[*i].drawn()).collect();
    let is_payment = |i: usize| outputs[i].kind != Kind::Change;
    if shown.iter().filter(|i| is_payment(**i)).count() <= max {
        return shown.into_iter().map(Row::One).collect();
    }
    let (mut rows, mut more, mut kept, mut at) = (Vec::new(), Vec::new(), 0, 0);
    for i in shown {
        if !is_payment(i) {
            rows.push(Row::One(i));
        } else if kept < max - 1 {
            rows.push(Row::One(i));
            kept += 1;
            at = rows.len();
        } else {
            more.push(i);
        }
    }
    rows.insert(at, Row::More(more));
    rows
}

/// The middle of row `index` of `count` spread over `height`, rows `row`
/// high, as Sparrow spreads its labels between equal spacers.
fn row_center(index: usize, count: usize, height: f32, row: f32) -> f32 {
    let (j, n) = (index as f32, count as f32);
    height * (j + 1.0) / (n + 1.0) + row * (j + 0.5 - n / 2.0) / (n + 1.0)
}

/// A dot's radius for `value` of the coins' `total`: 1 to 7.
fn radius(value: u64, total: u64) -> f32 {
    let share = value as f64 * f64::from(MAX_RADIUS - 1.0) / total as f64;
    (share.round() as f32 + 1.0).min(MAX_RADIUS)
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Span {
    x: f32,
    width: f32,
}

impl Span {
    fn end(self) -> f32 {
        self.x + self.width
    }
}

/// The diagram's five columns, left to right.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Columns {
    inputs: Span,
    in_lines: Span,
    tx: Span,
    out_lines: Span,
    outputs: Span,
}

/// The columns for a diagram `width` wide whose "Transaction" is `tx_text`
/// wide: the middle column fits its word, each connector keeps 140 until the
/// labels would get less than 150, then gives way down to 80, and the labels
/// share the rest evenly.
fn columns(width: f32, tx_text: f32) -> Columns {
    let tx = tx_text + 2.0 * TX_PAD;
    let side = ((width - tx) / 2.0).max(0.0);
    let line = (side - LABELS_MIN_WIDTH).clamp(MIN_CONNECTOR_WIDTH, CONNECTOR_WIDTH);
    let labels = (side - line).max(0.0);
    let inputs = Span {
        x: 0.0,
        width: labels,
    };
    let in_lines = Span {
        x: inputs.end(),
        width: line,
    };
    let tx = Span {
        x: in_lines.end(),
        width: tx,
    };
    let out_lines = Span {
        x: tx.end(),
        width: line,
    };
    let outputs = Span {
        x: out_lines.end(),
        width: labels,
    };
    Columns {
        inputs,
        in_lines,
        tx,
        out_lines,
        outputs,
    }
}

/// A cubic curve.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Curve {
    from: Point,
    c1: Point,
    c2: Point,
    to: Point,
}

/// From a coin's dot at height `y` to "Transaction" at `mid`.
fn input_curve(lines: Span, y: f32, mid: f32) -> Curve {
    let w = lines.width - MAX_RADIUS;
    Curve {
        from: Point::new(lines.x + MAX_RADIUS, y),
        c1: Point::new(lines.x + 0.8 * w, y),
        c2: Point::new(lines.x + 0.2 * w, mid),
        to: Point::new(lines.end(), mid),
    }
}

/// From "Transaction" at `mid` to an output's dot at height `y`.
fn output_curve(lines: Span, y: f32, mid: f32) -> Curve {
    let w = lines.width - MAX_RADIUS;
    Curve {
        from: Point::new(lines.x, mid),
        c1: Point::new(lines.x + 0.8 * w, mid),
        c2: Point::new(lines.x + 0.2 * w, y),
        to: Point::new(lines.x + w, y),
    }
}

/// An address as a label or the line draws it: whole, or its first `head`
/// and last `tail` characters around "…", in groups of four whose colours
/// alternate.
#[derive(Debug, Clone, PartialEq)]
struct Chunked {
    address: String,
    head: usize,
    tail: usize,
}

impl Chunked {
    fn whole(address: &str) -> Self {
        let len = address.chars().count();
        Self {
            address: address.to_string(),
            head: len,
            tail: 0,
        }
    }

    /// A label's "tb1qqurs…".
    fn label(address: &str) -> Self {
        let mut chunked = Self::whole(address);
        if chunked.head > LABEL_ADDRESS_CHARS {
            chunked.head = LABEL_ADDRESS_CHARS;
        }
        chunked
    }

    fn cut(&self) -> bool {
        self.head + self.tail < self.address.chars().count()
    }

    /// The pieces drawn one after the other: a group of four (or less at a
    /// cut) and whether it is an odd group, then "…" at a cut.
    fn pieces(&self) -> Vec<(String, Option<bool>)> {
        let chars: Vec<char> = self.address.chars().collect();
        let groups = |range: std::ops::Range<usize>| {
            let mut groups = Vec::new();
            let mut start = range.start;
            while start < range.end {
                let end = ((start / CHUNK_SIZE + 1) * CHUNK_SIZE).min(range.end);
                let odd = (start / CHUNK_SIZE) % 2 == 1;
                groups.push((chars[start..end].iter().collect(), Some(odd)));
                start = end;
            }
            groups
        };
        let mut pieces = groups(0..self.head);
        if self.cut() {
            pieces.push(("…".to_string(), None));
            pieces.extend(groups(chars.len() - self.tail..chars.len()));
        }
        pieces
    }

    fn width(&self, measure: &dyn Fn(&str) -> f32) -> f32 {
        let pieces = self.pieces();
        let gaps = pieces.len().saturating_sub(1) as f32 * CHUNK_GAP;
        pieces.iter().map(|(text, _)| measure(text)).sum::<f32>() + gaps
    }

    /// The same address cut in its middle until it fits `max`, the head one
    /// character longer than the tail.
    fn fit(address: &str, max: f32, measure: &dyn Fn(&str) -> f32) -> Self {
        let whole = Self::whole(address);
        if whole.width(measure) <= max {
            return whole;
        }
        let keep = |k: usize| Self {
            address: address.to_string(),
            head: k.div_ceil(2),
            tail: k / 2,
        };
        let (mut low, mut high) = (0, whole.head.saturating_sub(1));
        while low < high {
            let mid = (low + high).div_ceil(2);
            if keep(mid).width(measure) <= max {
                low = mid;
            } else {
                high = mid - 1;
            }
        }
        keep(low)
    }
}

/// What a label shows: words, a coin's ID in the mono face ("a1b2c3d4..:0"),
/// or an address in groups.
#[derive(Debug, Clone, PartialEq)]
enum Content {
    Words(String),
    Mono(String),
    Address(Chunked),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Icon {
    Payment,
    Consolidation,
    Change,
    Fee,
    HighFee,
}

impl Icon {
    fn of(kind: Kind) -> Self {
        match kind {
            Kind::Payment => Icon::Payment,
            Kind::Consolidation => Icon::Consolidation,
            Kind::Change => Icon::Change,
        }
    }
}

/// One line of a tooltip.
#[derive(Debug, Clone, PartialEq)]
struct TipLine {
    text: String,
    mono: bool,
}

impl TipLine {
    fn words(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            mono: false,
        }
    }

    fn mono(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            mono: true,
        }
    }
}

/// A row of the diagram, placed.
#[derive(Debug, Clone, PartialEq)]
struct Node {
    content: Content,
    icon: Option<Icon>,
    /// Where its label is drawn and hovered.
    rect: Rectangle,
    dot: Option<(Point, f32)>,
    curve: Curve,
    tip: Vec<TipLine>,
}

/// A line under the diagram: its icon, the sentence around the address.
#[derive(Debug, Clone, PartialEq)]
struct Line {
    icon: Icon,
    before: String,
    address: Option<String>,
    after: String,
}

/// The diagram, placed in a box of a given width.
#[derive(Debug, Clone, PartialEq)]
struct Placed {
    mid: f32,
    columns: Columns,
    tx: Rectangle,
    tx_tip: Vec<TipLine>,
    inputs: Vec<Node>,
    outputs: Vec<Node>,
    lines: Vec<Line>,
}

/// How wide a text is, by font.
type Measure<'m> = &'m dyn Fn(&str, Font) -> f32;

fn words_of(sentence: String) -> String {
    sentence.replace(['\u{2068}', '\u{2069}'], "")
}

/// A sentence split around its address.
fn split(sentence: String) -> (String, String) {
    let sentence = words_of(sentence);
    match sentence.split_once(ADDRESS_MARK) {
        Some((before, after)) => (before.to_string(), after.to_string()),
        None => (sentence, String::new()),
    }
}

fn input_description(input: &Input) -> String {
    match input.label.as_deref().filter(|label| !label.is_empty()) {
        Some(label) => label.to_string(),
        None => {
            let txid = input.outpoint.txid.to_string();
            format!("{}..:{}", &txid[..8], input.outpoint.vout)
        }
    }
}

/// The sentence of an output, with the address marked.
fn output_sentence(kind: Kind, amount: Amount, target: &str) -> String {
    let amount = btc_exact(&amount);
    match kind {
        Kind::Payment => t!("diagram-pay", amount = amount, address = target),
        Kind::Consolidation => t!("diagram-consolidate", amount = amount, address = target),
        Kind::Change => t!("diagram-change-of", amount = amount, address = target),
    }
}

/// The fee as a share of what the transaction sends, Sparrow's "Fee of …
/// (0.15%)", and whether it is high: more than a tenth.
fn fee_share(fee: Amount, inputs_total: u64) -> Option<(String, bool)> {
    let fee = fee.to_sat();
    let sent = inputs_total.checked_sub(fee).filter(|sent| *sent > 0)?;
    let share = fee as f64 / sent as f64;
    let percent = if share < 0.0001 {
        "<0.01".to_string()
    } else {
        format!("{:.2}", share * 100.0)
    };
    Some((percent, share > 0.1))
}

impl Diagram {
    fn inputs_total(&self) -> u64 {
        self.inputs
            .iter()
            .filter_map(|input| input.amount)
            .map(Amount::to_sat)
            .sum()
    }

    /// The lines under the diagram, in Sparrow's order: payments, payments
    /// to the vault's own addresses, change, the fee.
    fn lines(&self) -> Vec<Line> {
        let line = |output: &Output| {
            // Without an address, the line names the coin and copies nothing.
            let target = match (&output.address, output.name()) {
                (Some(_), _) | (None, None) => ADDRESS_MARK.to_string(),
                (None, Some(name)) => name,
            };
            let (before, after) = split(output_sentence(output.kind, output.amount, &target));
            Line {
                icon: Icon::of(output.kind),
                before,
                address: output.address.clone(),
                after,
            }
        };
        let of = |kind: Kind| {
            self.outputs
                .iter()
                .filter(move |output| output.kind == kind && output.drawn())
                .map(line)
        };
        let mut lines: Vec<Line> = of(Kind::Payment)
            .chain(of(Kind::Consolidation))
            .chain(of(Kind::Change))
            .collect();
        if let Some(fee) = self.fee {
            let (percent, high) =
                fee_share(fee, self.inputs_total()).unwrap_or_else(|| ("<0.01".to_string(), false));
            lines.push(Line {
                icon: if high { Icon::HighFee } else { Icon::Fee },
                before: words_of(t!(
                    "diagram-fee-of",
                    amount = btc_exact(&fee),
                    percent = percent
                )),
                address: None,
                after: String::new(),
            });
        }
        lines
    }

    fn place(&self, width: f32, limits: Limits, measure: Measure) -> Placed {
        let words = |text: &str| measure(text, font::REGULAR);
        let mono = |text: &str| measure(text, font::MONO);
        let height = limits.height;
        let mid = height / 2.0;
        let tx_word = words_of(t!("diagram-transaction"));
        let columns = columns(width, words(&tx_word));
        let total = self.inputs_total();

        let in_rows = group_inputs(self.inputs.len(), limits.inputs);
        let label_room = (columns.inputs.width - 2.0 * LABEL_PAD).max(0.0);
        let inputs = in_rows
            .iter()
            .enumerate()
            .map(|(j, row)| {
                let y = row_center(j, in_rows.len(), height, INPUT_ROW);
                let (text, labelled, value, tip) = match row {
                    Row::One(i) => {
                        let input = &self.inputs[*i];
                        let labelled = input.label.as_deref().is_some_and(|l| !l.is_empty());
                        let mut tip = Vec::new();
                        if let Some(amount) = input.amount {
                            tip.push(TipLine::words(words_of(t!(
                                "diagram-spending",
                                amount = btc_exact(&amount)
                            ))));
                        }
                        tip.push(TipLine::mono(input.outpoint.to_string()));
                        if let Some(address) = &input.address {
                            tip.push(TipLine::mono(address.clone()));
                        }
                        if let Some(label) = input.label.as_deref().filter(|_| labelled) {
                            tip.push(TipLine::words(label));
                        }
                        (input_description(input), labelled, input.amount, tip)
                    }
                    Row::More(rest) => {
                        let value: u64 = rest
                            .iter()
                            .filter_map(|i| self.inputs[*i].amount)
                            .map(Amount::to_sat)
                            .sum();
                        let mut tip = vec![TipLine::words(words_of(t!(
                            "diagram-spending-from",
                            amount = btc_exact(&Amount::from_sat(value))
                        )))];
                        tip.extend(rest.iter().map(|i| {
                            let input = &self.inputs[*i];
                            if input.label.as_deref().is_some_and(|l| !l.is_empty()) {
                                TipLine::words(input_description(input))
                            } else {
                                TipLine::mono(input_description(input))
                            }
                        }));
                        let text = words_of(t!("diagram-more", count = rest.len()));
                        (text, true, Some(Amount::from_sat(value)), tip)
                    }
                };
                let measure_label: &dyn Fn(&str) -> f32 = if labelled { &words } else { &mono };
                let text = cut_to_width(&text, label_room, measure_label);
                let text_width = measure_label(&text);
                let rect = Rectangle {
                    x: columns.inputs.end() - LABEL_PAD - text_width,
                    y: y - OUTPUT_ROW / 2.0,
                    width: text_width,
                    height: OUTPUT_ROW,
                };
                let curve = input_curve(columns.in_lines, y, mid);
                let dot = value
                    .filter(|_| total > 0)
                    .map(|value| (curve.from, radius(value.to_sat(), total)));
                Node {
                    content: if labelled {
                        Content::Words(text)
                    } else {
                        Content::Mono(text)
                    },
                    icon: None,
                    rect,
                    dot,
                    curve,
                    tip,
                }
            })
            .collect();

        let out_rows = group_outputs(&self.outputs, limits.payments);
        let count = out_rows.len() + usize::from(self.fee.is_some());
        let label_x = columns.outputs.x + LABEL_PAD;
        let text_room = (columns.outputs.width - LABEL_PAD - OUTER_PAD - ICON - ICON_GAP).max(0.0);
        let mut outputs: Vec<Node> = out_rows
            .iter()
            .enumerate()
            .map(|(j, row)| {
                let y = row_center(j, count, height, OUTPUT_ROW);
                let (content, icon, value, tip) = match row {
                    Row::One(i) => {
                        let output = &self.outputs[*i];
                        let address = output.address.clone().unwrap_or_default();
                        let name = output.name();
                        let content = match &name {
                            Some(name) => Content::Words(cut_to_width(name, text_room, &words)),
                            None => Content::Address(Chunked::label(&address)),
                        };
                        let sentence = words_of(output_sentence(
                            output.kind,
                            output.amount,
                            name.as_deref().unwrap_or(&address),
                        ));
                        let mut tip = vec![TipLine::words(sentence)];
                        if name.is_some() && output.address.is_some() {
                            tip.push(TipLine::mono(address));
                        }
                        (content, Icon::of(output.kind), output.amount, tip)
                    }
                    Row::More(rest) => {
                        let value = Amount::from_sat(
                            rest.iter().map(|i| self.outputs[*i].amount.to_sat()).sum(),
                        );
                        let first = self.outputs[rest[0]].kind;
                        let icon = if rest.iter().all(|i| self.outputs[*i].kind == first) {
                            Icon::of(first)
                        } else {
                            Icon::Payment
                        };
                        let mut tip = vec![TipLine::words(words_of(t!(
                            "diagram-pay-more",
                            amount = btc_exact(&value)
                        )))];
                        tip.extend(rest.iter().map(|i| {
                            let output = &self.outputs[*i];
                            match &output.address {
                                Some(address) => TipLine::mono(address.clone()),
                                None => TipLine::words(output.name().unwrap_or_default()),
                            }
                        }));
                        let text = words_of(t!("diagram-more", count = rest.len()));
                        (Content::Words(text), icon, value, tip)
                    }
                };
                output_node(
                    content, icon, value, tip, y, total, &columns, mid, label_x, measure,
                )
            })
            .collect();
        if let Some(fee) = self.fee {
            let y = row_center(count - 1, count, height, OUTPUT_ROW);
            let share = fee_share(fee, total);
            let high = share.as_ref().is_some_and(|(_, high)| *high);
            let word = if high {
                t!("diagram-high-fee")
            } else {
                t!("diagram-fee")
            };
            let percent = share.map_or_else(|| "<0.01".to_string(), |(p, _)| p);
            let tip = vec![TipLine::words(words_of(t!(
                "diagram-fee-of",
                amount = btc_exact(&fee),
                percent = percent
            )))];
            outputs.push(output_node(
                Content::Words(words_of(word)),
                if high { Icon::HighFee } else { Icon::Fee },
                fee,
                tip,
                y,
                total,
                &columns,
                mid,
                label_x,
                measure,
            ));
        }

        let tx_width = words(&tx_word);
        let tx = Rectangle {
            x: columns.tx.x + (columns.tx.width - tx_width) / 2.0,
            y: mid - OUTPUT_ROW / 2.0,
            width: tx_width,
            height: OUTPUT_ROW,
        };
        Placed {
            mid,
            columns,
            tx,
            tx_tip: self.about.iter().cloned().map(TipLine::words).collect(),
            inputs,
            outputs,
            lines: self.lines(),
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn output_node(
    content: Content,
    icon: Icon,
    value: Amount,
    tip: Vec<TipLine>,
    y: f32,
    total: u64,
    columns: &Columns,
    mid: f32,
    label_x: f32,
    measure: Measure,
) -> Node {
    let text_width = content_width(&content, measure);
    let curve = output_curve(columns.out_lines, y, mid);
    let dot = (total > 0).then(|| (curve.to, radius(value.to_sat(), total)));
    Node {
        content,
        icon: Some(icon),
        rect: Rectangle {
            x: label_x,
            y: y - OUTPUT_ROW / 2.0,
            width: ICON + ICON_GAP + text_width,
            height: OUTPUT_ROW,
        },
        dot,
        curve,
        tip,
    }
}

fn content_width(content: &Content, measure: Measure) -> f32 {
    match content {
        Content::Words(text) => measure(text, font::REGULAR),
        Content::Mono(text) => measure(text, font::MONO),
        Content::Address(chunked) => chunked.width(&|text| measure(text, font::MONO)),
    }
}

/// The line under the diagram, placed: the widest line sets where the
/// arrows sit, every line ends at them, and the whole is centred.
#[derive(Debug, Clone, PartialEq)]
struct PlacedLine {
    kind: Icon,
    icon: Point,
    before: (Point, String),
    address: Option<(Rectangle, Chunked)>,
    after: (Point, String),
    left: Rectangle,
    right: Rectangle,
}

fn place_line(
    lines: &[Line],
    page: usize,
    width: f32,
    top: f32,
    measure: Measure,
) -> Option<PlacedLine> {
    let line = lines.get(page)?;
    let words = |text: &str| measure(text, font::REGULAR);
    let mono = |text: &str| measure(text, font::MONO);
    let arrows = 2.0 * ARROW + ICON_GAP;
    let room = (width - arrows).max(0.0);
    let fitted = |line: &Line| -> (Option<Chunked>, f32) {
        let fixed = ICON + ICON_GAP + words(&line.before) + words(&line.after);
        match &line.address {
            Some(address) => {
                let chunked = Chunked::fit(address, (room - fixed).max(0.0), &mono);
                let width = fixed + chunked.width(&mono);
                (Some(chunked), width)
            }
            None => (None, fixed),
        }
    };
    let widest = lines
        .iter()
        .map(|line| fitted(line).1)
        .fold(0.0, f32::max)
        .min(room);
    let x0 = ((width - widest - arrows) / 2.0).max(0.0);
    let (address, line_width) = fitted(line);
    let y = top + SUMMARY_HEIGHT / 2.0;
    let mut x = x0 + widest - line_width;
    let icon = Point::new(x, y - ICON / 2.0);
    x += ICON + ICON_GAP;
    let before = (Point::new(x, y), line.before.clone());
    x += words(&line.before);
    let address = address.map(|chunked| {
        let w = chunked.width(&mono);
        let rect = Rectangle {
            x,
            y: top,
            width: w,
            height: SUMMARY_HEIGHT,
        };
        x += w;
        (rect, chunked)
    });
    let after = (Point::new(x, y), line.after.clone());
    let arrows_x = x0 + widest + ICON_GAP;
    let left = Rectangle {
        x: arrows_x,
        y: y - ARROW / 2.0,
        width: ARROW,
        height: ARROW,
    };
    let right = Rectangle {
        x: arrows_x + ARROW,
        ..left
    };
    Some(PlacedLine {
        kind: line.icon,
        icon,
        before,
        address,
        after,
        left,
        right,
    })
}

// ─── the program ────────────────────────────────────────────────────────────

/// The diagram, or with no `on_copy` the layer of its tooltips.
struct Program<'a, M> {
    diagram: Rc<Diagram>,
    limits: Limits,
    on_copy: Option<Box<dyn Fn(String) -> M + 'a>>,
}

impl<M> Program<'_, M> {
    fn is_tips(&self) -> bool {
        self.on_copy.is_none()
    }
}

fn shows_tip(hover: Option<Hover>) -> bool {
    matches!(hover, Some(Hover::Input(_) | Hover::Output(_) | Hover::Tx))
}

/// What the pointer is over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Hover {
    Input(usize),
    Output(usize),
    Tx,
    Left,
    Right,
    Address,
}

#[derive(Debug, Default)]
pub struct State {
    page: usize,
    hover: Option<Hover>,
}

/// The bounds `Frame::fill_text` lays a one-line text out in.
fn measure(text: &str, font: Font) -> f32 {
    use advanced_text::Paragraph as _;
    type Layout = <Renderer as advanced_text::Renderer>::Paragraph;
    Layout::with_text(advanced_text::Text {
        content: text,
        bounds: Size::new(f32::INFINITY, f32::INFINITY),
        size: Pixels(scale::SMALL as f32),
        line_height: advanced_text::LineHeight::Relative(LINE_HEIGHT),
        font,
        align_x: advanced_text::Alignment::Left,
        align_y: Vertical::Top,
        shaping: advanced_text::Shaping::Advanced,
        wrapping: advanced_text::Wrapping::None,
    })
    .min_bounds()
    .width
}

impl<M> Program<'_, M> {
    fn place(&self, width: f32) -> Placed {
        self.diagram.place(width, self.limits, &measure)
    }

    fn line(&self, placed: &Placed, page: usize, width: f32) -> Option<PlacedLine> {
        let page = page.min(placed.lines.len().saturating_sub(1));
        place_line(
            &placed.lines,
            page,
            width,
            self.limits.height + SUMMARY_GAP,
            &measure,
        )
    }

    fn hover(&self, state: &State, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Hover> {
        let point = cursor.position_in(bounds)?;
        let placed = self.place(bounds.width);
        let near = |rect: &Rectangle| rect.expand(2.0).contains(point);
        if let Some(i) = placed.inputs.iter().position(|node| {
            near(&node.rect) || node.dot.is_some_and(|(c, r)| c.distance(point) <= r + 3.0)
        }) {
            return Some(Hover::Input(i));
        }
        if let Some(i) = placed.outputs.iter().position(|node| {
            near(&node.rect) || node.dot.is_some_and(|(c, r)| c.distance(point) <= r + 3.0)
        }) {
            return Some(Hover::Output(i));
        }
        if near(&placed.tx) {
            return Some(Hover::Tx);
        }
        let line = self.line(&placed, state.page, bounds.width)?;
        if line.left.contains(point) {
            Some(Hover::Left)
        } else if line.right.contains(point) {
            Some(Hover::Right)
        } else if line
            .address
            .as_ref()
            .is_some_and(|(rect, _)| rect.contains(point))
        {
            Some(Hover::Address)
        } else {
            None
        }
    }
}

impl<M> canvas::Program<M, Theme, Renderer> for Program<'_, M> {
    type State = State;

    fn update(
        &self,
        state: &mut State,
        event: &canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<M>> {
        match event {
            canvas::Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft) => {
                let hover = self.hover(state, bounds, cursor);
                if self.is_tips() {
                    // The tooltip follows the pointer.
                    let hover = hover.filter(|_| shows_tip(hover));
                    let moved = hover != state.hover || hover.is_some();
                    state.hover = hover;
                    return moved.then(canvas::Action::request_redraw);
                }
                if hover != state.hover {
                    state.hover = hover;
                    return Some(canvas::Action::request_redraw());
                }
                None
            }
            canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let on_copy = self.on_copy.as_ref()?;
                let pages = self.diagram.lines().len();
                match self.hover(state, bounds, cursor)? {
                    Hover::Left if state.page > 0 => {
                        state.page -= 1;
                        Some(canvas::Action::request_redraw().and_capture())
                    }
                    Hover::Right if state.page + 1 < pages => {
                        state.page += 1;
                        Some(canvas::Action::request_redraw().and_capture())
                    }
                    Hover::Address => {
                        let line = self.diagram.lines().into_iter().nth(state.page)?;
                        Some(canvas::Action::publish(on_copy(line.address?)).and_capture())
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    fn draw(
        &self,
        state: &State,
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let placed = self.place(bounds.width);
        let mut painter = Painter {
            frame: &mut frame,
            theme,
        };
        if self.is_tips() {
            let tip = match state.hover {
                Some(Hover::Input(i)) => placed.inputs.get(i).map(|node| &node.tip),
                Some(Hover::Output(i)) => placed.outputs.get(i).map(|node| &node.tip),
                Some(Hover::Tx) => Some(&placed.tx_tip),
                _ => None,
            };
            if let (Some(tip), Some(point)) = (tip, cursor.position_in(bounds)) {
                painter.tooltip(tip, point, bounds.size());
            }
        } else {
            let pages = placed.lines.len();
            let page = state.page.min(pages.saturating_sub(1));
            painter.diagram(&placed);
            if let Some(line) = self.line(&placed, page, bounds.width) {
                painter.line(&line, page, pages, state.hover);
            }
        }
        vec![frame.into_geometry()]
    }

    fn mouse_interaction(
        &self,
        state: &State,
        _bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if self.is_tips() {
            return mouse::Interaction::None;
        }
        let pages = self.diagram.lines().len();
        match state.hover {
            Some(Hover::Left) if state.page > 0 => mouse::Interaction::Pointer,
            Some(Hover::Right) if state.page + 1 < pages => mouse::Interaction::Pointer,
            Some(Hover::Address) => mouse::Interaction::Pointer,
            _ => mouse::Interaction::None,
        }
    }
}

// ─── the painting ───────────────────────────────────────────────────────────

struct Painter<'a, 'f> {
    frame: &'f mut Frame,
    theme: &'a Theme,
}

fn text(content: String, position: Point, font: Font, color: Color) -> canvas::Text {
    canvas::Text {
        content,
        position,
        color,
        size: Pixels(scale::SMALL as f32),
        line_height: advanced_text::LineHeight::Relative(LINE_HEIGHT),
        font,
        align_x: advanced_text::Alignment::Left,
        align_y: Vertical::Center,
        shaping: advanced_text::Shaping::Advanced,
        ..canvas::Text::default()
    }
}

impl Painter<'_, '_> {
    fn diagram(&mut self, placed: &Placed) {
        let colors = &self.theme.colors;
        let line = Stroke::default()
            .with_color(colors.text.muted)
            .with_width(1.0);
        for node in placed.inputs.iter().chain(&placed.outputs) {
            let Curve { from, c1, c2, to } = node.curve;
            let curve = Path::new(|p| {
                p.move_to(from);
                p.bezier_curve_to(c1, c2, to);
            });
            self.frame.stroke(&curve, line);
            if let Some((center, radius)) = node.dot {
                self.frame
                    .fill(&Path::circle(center, radius), colors.text.secondary);
            }
        }
        for node in &placed.inputs {
            self.content(&node.content, Point::new(node.rect.x, node.rect.center_y()));
        }
        for node in &placed.outputs {
            let y = node.rect.center_y();
            if let Some(icon) = node.icon {
                self.icon(icon, Point::new(node.rect.x, y - ICON / 2.0));
            }
            self.content(&node.content, Point::new(node.rect.x + ICON + ICON_GAP, y));
        }
        self.frame.fill_text(text(
            words_of(t!("diagram-transaction")),
            Point::new(placed.tx.x, placed.mid),
            font::REGULAR,
            colors.text.primary,
        ));
    }

    /// Words, a coin's ID, or an address in groups whose colours alternate.
    fn content(&mut self, content: &Content, at: Point) {
        let colors = &self.theme.colors;
        match content {
            Content::Words(words) => {
                self.frame
                    .fill_text(text(words.clone(), at, font::REGULAR, colors.text.primary));
            }
            Content::Mono(id) => {
                self.frame
                    .fill_text(text(id.clone(), at, font::MONO, colors.text.primary));
            }
            Content::Address(chunked) => self.chunked(chunked, at),
        }
    }

    fn chunked(&mut self, chunked: &Chunked, at: Point) {
        let colors = &self.theme.colors;
        let mut x = at.x;
        for (piece, odd) in chunked.pieces() {
            let color = match odd {
                Some(false) => colors.text.address,
                Some(true) => colors.text.address_dimmed,
                None => colors.text.secondary,
            };
            let width = measure(&piece, font::MONO);
            self.frame
                .fill_text(text(piece, Point::new(x, at.y), font::MONO, color));
            x += width + CHUNK_GAP;
        }
    }

    fn line(&mut self, line: &PlacedLine, page: usize, pages: usize, hover: Option<Hover>) {
        let colors = &self.theme.colors;
        self.icon(line.kind, line.icon);
        self.frame.fill_text(text(
            line.before.1.clone(),
            line.before.0,
            font::REGULAR,
            colors.text.primary,
        ));
        if let Some((rect, chunked)) = &line.address {
            self.chunked(chunked, Point::new(rect.x, rect.center_y()));
            if hover == Some(Hover::Address) {
                let underline = Path::line(
                    Point::new(rect.x, rect.center_y() + 8.0),
                    Point::new(rect.x + rect.width, rect.center_y() + 8.0),
                );
                self.frame.stroke(
                    &underline,
                    Stroke::default()
                        .with_color(colors.text.secondary)
                        .with_width(1.0),
                );
            }
        }
        self.frame.fill_text(text(
            line.after.1.clone(),
            line.after.0,
            font::REGULAR,
            colors.text.primary,
        ));
        let tone = |enabled: bool, hovered: bool| match (enabled, hovered) {
            (false, _) => colors.text.muted,
            (true, true) => colors.text.primary,
            (true, false) => colors.general.accent,
        };
        self.caret(line.left, false, tone(page > 0, hover == Some(Hover::Left)));
        self.caret(
            line.right,
            true,
            tone(page + 1 < pages, hover == Some(Hover::Right)),
        );
    }

    /// Sparrow's caret buttons: a small solid triangle.
    fn caret(&mut self, rect: Rectangle, right: bool, color: Color) {
        let c = rect.center();
        let (w, h) = (4.5, 5.5);
        let triangle = Path::new(|p| {
            if right {
                p.move_to(Point::new(c.x - w / 2.0, c.y - h));
                p.line_to(Point::new(c.x + w / 2.0 + 1.0, c.y));
                p.line_to(Point::new(c.x - w / 2.0, c.y + h));
            } else {
                p.move_to(Point::new(c.x + w / 2.0, c.y - h));
                p.line_to(Point::new(c.x - w / 2.0 - 1.0, c.y));
                p.line_to(Point::new(c.x + w / 2.0, c.y + h));
            }
            p.close();
        });
        self.frame.fill(&triangle, color);
    }

    /// The icons, drawn on Tabler's 24 grid at half size, stroke 2 (MIT):
    /// send, arrow-back-up-double, coins, alert-circle; the hand holding is
    /// our own on the same grid, for Sparrow's fee icon.
    fn icon(&mut self, icon: Icon, at: Point) {
        let colors = &self.theme.colors;
        let s = ICON / 24.0;
        let p = |x: f32, y: f32| Point::new(at.x + x * s, at.y + y * s);
        let color = match icon {
            Icon::HighFee => colors.text.error,
            _ => colors.text.secondary,
        };
        let stroke = Stroke::default()
            .with_color(color)
            .with_width(2.0 * s * 1.15)
            .with_line_cap(LineCap::Round)
            .with_line_join(LineJoin::Round);
        let ellipse = |b: &mut canvas::path::Builder,
                       cx: f32,
                       cy: f32,
                       rx: f32,
                       ry: f32,
                       from: f32,
                       to: f32| {
            b.ellipse(Elliptical {
                center: p(cx, cy),
                radii: Vector::new(rx * s, ry * s),
                rotation: Radians(0.0),
                start_angle: Radians(from),
                end_angle: Radians(to),
            });
        };
        use std::f32::consts::{FRAC_PI_2, PI, TAU};
        let path = Path::new(|b| match icon {
            Icon::Payment => {
                b.move_to(p(10.0, 14.0));
                b.line_to(p(21.0, 3.0));
                b.move_to(p(21.0, 3.0));
                b.line_to(p(14.5, 21.0));
                b.line_to(p(10.0, 14.0));
                b.line_to(p(3.0, 10.0));
                b.close();
            }
            Icon::Consolidation => {
                b.move_to(p(13.0, 14.0));
                b.line_to(p(9.0, 10.0));
                b.line_to(p(13.0, 6.0));
                b.move_to(p(8.0, 14.0));
                b.line_to(p(4.0, 10.0));
                b.line_to(p(8.0, 6.0));
                b.move_to(p(9.0, 10.0));
                b.line_to(p(16.0, 10.0));
                ellipse(b, 16.0, 14.0, 4.0, 4.0, -FRAC_PI_2, FRAC_PI_2);
                b.line_to(p(15.0, 18.0));
            }
            Icon::Change => {
                ellipse(b, 15.0, 14.0, 6.0, 3.0, 0.0, TAU);
                b.move_to(p(9.0, 14.0));
                b.line_to(p(9.0, 18.0));
                ellipse(b, 15.0, 18.0, 6.0, 3.0, PI, 0.0);
                b.move_to(p(21.0, 18.0));
                b.line_to(p(21.0, 14.0));
                ellipse(b, 9.0, 6.0, 6.0, 2.8, 0.0, TAU);
                b.move_to(p(3.0, 6.0));
                b.line_to(p(3.0, 16.0));
                b.quadratic_curve_to(p(3.0, 17.4), p(5.0, 18.0));
                b.move_to(p(3.0, 11.0));
                b.quadratic_curve_to(p(3.0, 12.4), p(5.0, 13.0));
            }
            Icon::Fee => {
                // The cuff, then the hand: its thumb along the top, its
                // fingers curling up at the right.
                b.rounded_rectangle(p(1.5, 11.0), Size::new(4.0 * s, 10.0 * s), (1.0 * s).into());
                b.move_to(p(5.5, 13.0));
                b.bezier_curve_to(p(8.5, 11.4), p(10.5, 10.8), p(12.5, 10.8));
                b.line_to(p(17.0, 10.8));
                b.bezier_curve_to(p(19.2, 10.8), p(19.2, 14.6), p(17.0, 14.6));
                b.line_to(p(12.5, 14.6));
                b.move_to(p(17.0, 14.6));
                b.line_to(p(20.6, 12.2));
                b.bezier_curve_to(p(22.3, 11.2), p(23.6, 13.5), p(22.3, 14.8));
                b.line_to(p(18.2, 18.8));
                b.bezier_curve_to(p(17.0, 19.9), p(15.6, 20.4), p(14.0, 20.4));
                b.line_to(p(5.5, 20.4));
            }
            Icon::HighFee => {
                b.circle(p(12.0, 12.0), 9.0 * s);
                b.move_to(p(12.0, 8.0));
                b.line_to(p(12.0, 12.0));
                b.move_to(p(12.0, 16.0));
                b.line_to(p(12.01, 16.0));
            }
        });
        self.frame.stroke(&path, stroke);
    }

    /// Sparrow's tooltip: the lines in a box by the pointer, kept inside the
    /// diagram. Lines that do not fit end with "…".
    fn tooltip(&mut self, tip: &[TipLine], at: Point, size: Size) {
        if tip.is_empty() {
            return;
        }
        let colors = &self.theme.colors;
        let line_height = scale::SMALL as f32 * LINE_HEIGHT;
        let room = ((size.height - 2.0 * TIP_PAD) / line_height)
            .floor()
            .max(1.0) as usize;
        let mut lines: Vec<TipLine> = tip.to_vec();
        if lines.len() > room {
            lines.truncate(room.saturating_sub(1));
            lines.push(TipLine::words("…"));
        }
        let width_of = |line: &TipLine| {
            measure(
                &line.text,
                if line.mono { font::MONO } else { font::REGULAR },
            )
        };
        let max_text = (size.width - 2.0 * TIP_PAD - 4.0).max(0.0);
        let lines: Vec<TipLine> = lines
            .into_iter()
            .map(|line| {
                let face = if line.mono { font::MONO } else { font::REGULAR };
                TipLine {
                    text: cut_to_width(&line.text, max_text, &|t| measure(t, face)),
                    ..line
                }
            })
            .collect();
        let width = lines.iter().map(width_of).fold(0.0, f32::max) + 2.0 * TIP_PAD;
        let height = lines.len() as f32 * line_height + 2.0 * TIP_PAD;
        let mut x = at.x + TIP_OFFSET.x;
        let mut y = at.y + TIP_OFFSET.y;
        if x + width > size.width - 1.0 {
            x = (size.width - width - 1.0).max(1.0);
        }
        if y + height > size.height - 1.0 {
            y = (at.y - height - 6.0).max(1.0);
        }
        let card = &colors.cards.modal;
        let shape = Path::rounded_rectangle(Point::new(x, y), Size::new(width, height), 8.0.into());
        self.frame.fill(&shape, card.background);
        if let Some(border) = card.border {
            self.frame
                .stroke(&shape, Stroke::default().with_color(border).with_width(1.0));
        }
        for (i, line) in lines.into_iter().enumerate() {
            let face = if line.mono { font::MONO } else { font::REGULAR };
            let center = y + TIP_PAD + (i as f32 + 0.5) * line_height;
            self.frame.fill_text(text(
                line.text,
                Point::new(x + TIP_PAD, center),
                face,
                card.text.unwrap_or(colors.text.primary),
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every character 7 wide, as a mono face of size 13 roughly is.
    fn seven(text: &str) -> f32 {
        text.chars().count() as f32 * 7.0
    }

    fn output(kind: Kind) -> Output {
        Output {
            kind,
            label: None,
            address: Some("tb1qqurswpc8qurswpc8qurswpc8qurswpc800zzll".to_string()),
            amount: Amount::from_sat(1_000),
        }
    }

    #[test]
    fn up_to_eight_coins_keep_a_row_each() {
        assert_eq!(
            group_inputs(3, 8),
            vec![Row::One(0), Row::One(1), Row::One(2)]
        );
        assert_eq!(group_inputs(8, 8).len(), 8);
    }

    #[test]
    fn past_eight_coins_the_last_row_is_the_rest() {
        let rows = group_inputs(12, 8);
        assert_eq!(rows.len(), 8);
        assert_eq!(rows[6], Row::One(6));
        assert_eq!(rows[7], Row::More((7..12).collect()));
        // A low window: six rows, the sixth is the rest.
        let rows = group_inputs(12, 6);
        assert_eq!(rows.len(), 6);
        assert_eq!(rows[5], Row::More((5..12).collect()));
    }

    #[test]
    fn past_six_payments_the_rest_sits_after_the_last_kept_one() {
        // Eight payments, change in the middle: five payments stay, the
        // rest is one row after the fifth, change keeps its own.
        let mut outputs: Vec<Output> = (0..9).map(|_| output(Kind::Payment)).collect();
        outputs[2] = output(Kind::Change);
        let rows = group_outputs(&outputs, 6);
        assert_eq!(
            rows,
            vec![
                Row::One(0),
                Row::One(1),
                Row::One(2),
                Row::One(3),
                Row::One(4),
                Row::One(5),
                Row::More(vec![6, 7, 8]),
            ]
        );
        // Six payments and change: nothing is grouped.
        let rows = group_outputs(&outputs[..7], 6);
        assert_eq!(rows.len(), 7);
        assert!(rows.iter().all(|row| matches!(row, Row::One(_))));
    }

    #[test]
    fn a_payment_without_an_address_is_left_out() {
        let mut outputs = vec![output(Kind::Payment), output(Kind::Change)];
        outputs[0].address = None;
        assert_eq!(group_outputs(&outputs, 6), vec![Row::One(1)]);
    }

    #[test]
    fn the_vaults_own_coins_are_drawn_without_an_address_to_copy() {
        let mut change = output(Kind::Change);
        change.address = None;
        change.label = Some("Change".to_string());
        let mut own = output(Kind::Consolidation);
        own.address = None;
        let diagram = Diagram {
            inputs: Vec::new(),
            outputs: vec![output(Kind::Payment), own, change],
            fee: None,
            about: Vec::new(),
        };
        assert_eq!(
            group_outputs(&diagram.outputs, 6),
            vec![Row::One(0), Row::One(1), Row::One(2)]
        );
        let lines = diagram.lines();
        assert_eq!(lines.len(), 3);
        // Only the payment's line has an address to click and copy.
        assert!(lines[0].address.is_some());
        assert_eq!(lines[1].address, None);
        assert_eq!(lines[2].address, None);
        // The others name the coin where the address would stand.
        assert!(!lines[1].before.contains(ADDRESS_MARK));
        assert!(format!("{}{}", lines[2].before, lines[2].after).contains("Change"));
        assert_eq!(diagram.outputs[1].name(), Some(t!("tx-this-vault")));
        assert_eq!(diagram.outputs[0].name(), None);
    }

    #[test]
    fn rows_spread_evenly_around_the_middle() {
        assert_eq!(row_center(0, 1, 210.0, 17.0), 105.0);
        let (top, bottom) = (row_center(0, 2, 210.0, 17.0), row_center(1, 2, 210.0, 17.0));
        assert!((105.0 - top - (bottom - 105.0)).abs() < 1e-4);
        assert!((top - (70.0 - 17.0 / 6.0)).abs() < 1e-4);
        // Three outputs: the middle one on the middle line.
        assert!((row_center(1, 3, 210.0, 20.0) - 105.0).abs() < 1e-4);
    }

    #[test]
    fn dots_grow_with_their_share_from_one_to_seven() {
        assert_eq!(radius(0, 100), 1.0);
        assert_eq!(radius(100, 100), 7.0);
        assert_eq!(radius(50, 100), 4.0);
        // An output larger than the coins (it cannot be) stays at seven.
        assert_eq!(radius(300, 100), 7.0);
    }

    #[test]
    fn connectors_keep_140_then_give_way_to_80() {
        let wide = columns(1000.0, 80.0);
        assert_eq!(wide.in_lines.width, 140.0);
        assert_eq!(wide.inputs.width, wide.outputs.width);
        assert_eq!(wide.outputs.end(), 1000.0);
        assert_eq!(wide.tx.width, 100.0);
        // The middle column sits in the middle.
        assert!((wide.tx.x + wide.tx.width / 2.0 - 500.0).abs() < 1e-4);
        let narrow = columns(560.0, 80.0);
        assert_eq!(narrow.in_lines.width, 80.0);
        assert_eq!(narrow.inputs.width, 150.0);
        let tiny = columns(200.0, 80.0);
        assert_eq!(tiny.in_lines.width, 80.0);
        assert_eq!(tiny.inputs.width, 0.0);
    }

    #[test]
    fn curves_join_the_dots_to_the_middle_column() {
        let cols = columns(1000.0, 80.0);
        let c = input_curve(cols.in_lines, 40.0, 105.0);
        assert_eq!(c.from, Point::new(cols.in_lines.x + MAX_RADIUS, 40.0));
        assert_eq!(c.to, Point::new(cols.tx.x, 105.0));
        // Leaves its dot and reaches the middle level.
        assert_eq!(c.c1.y, 40.0);
        assert_eq!(c.c2.y, 105.0);
        let c = output_curve(cols.out_lines, 170.0, 105.0);
        assert_eq!(c.from, Point::new(cols.tx.end(), 105.0));
        assert_eq!(c.to, Point::new(cols.out_lines.end() - MAX_RADIUS, 170.0));
        assert_eq!(c.c1.y, 105.0);
        assert_eq!(c.c2.y, 170.0);
    }

    #[test]
    fn a_long_label_is_cut_at_its_end() {
        assert_eq!(cut_to_width("Rent Nov", 100.0, &seven), "Rent Nov");
        // 10 characters wide: nine and the ellipsis.
        assert_eq!(
            cut_to_width("Savings from the exchange", 70.0, &seven),
            "Savings f…"
        );
        // A cut that ends on a space drops the space.
        assert_eq!(
            cut_to_width("Savings from the exchange", 63.0, &seven),
            "Savings…"
        );
        assert_eq!(cut_to_width("abc", 3.0, &seven), "…");
    }

    #[test]
    fn an_address_is_drawn_in_groups_of_four() {
        let chunked = Chunked::whole("tb1qqurswpc8x");
        let pieces: Vec<_> = chunked.pieces();
        assert_eq!(
            pieces,
            vec![
                ("tb1q".to_string(), Some(false)),
                ("qurs".to_string(), Some(true)),
                ("wpc8".to_string(), Some(false)),
                ("x".to_string(), Some(true)),
            ]
        );
        let label = Chunked::label("tb1qqurswpc8x");
        assert_eq!(label.pieces().last(), Some(&("…".to_string(), None)));
    }

    #[test]
    fn an_address_too_long_for_its_line_is_cut_in_the_middle() {
        let address = "tb1qqurswpc8qurswpc8qurswpc8qurswpc800zzll";
        assert_eq!(
            Chunked::fit(address, 1000.0, &seven),
            Chunked::whole(address)
        );
        let fitted = Chunked::fit(address, 140.0, &seven);
        assert!(fitted.cut());
        assert!(fitted.width(&seven) <= 140.0);
        assert!(fitted.head == fitted.tail || fitted.head == fitted.tail + 1);
        // One more character would not fit.
        let kept = fitted.head + fitted.tail + 1;
        let longer = Chunked {
            head: kept.div_ceil(2),
            tail: kept / 2,
            ..fitted.clone()
        };
        assert!(longer.width(&seven) > 140.0);
        // The groups keep the address's own places: 42 characters end with
        // a group of two, cut or not.
        let pieces = fitted.pieces();
        assert_eq!(pieces.last().unwrap().0, "ll");
        assert_eq!(Chunked::whole(address).pieces().last().unwrap().0, "ll");
    }

    #[test]
    fn the_fee_share_is_of_what_is_sent() {
        assert_eq!(
            fee_share(Amount::from_sat(150), 100_150),
            Some(("0.15".to_string(), false))
        );
        assert_eq!(
            fee_share(Amount::from_sat(1), 1_000_001),
            Some(("<0.01".to_string(), false))
        );
        assert_eq!(
            fee_share(Amount::from_sat(200), 1_200),
            Some(("20.00".to_string(), true))
        );
        assert_eq!(fee_share(Amount::from_sat(200), 100), None);
    }
}
