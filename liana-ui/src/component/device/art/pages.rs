//! What each device's screen shows, page by page, and the hint on the
//! control to press (decided 2026-11-30): the iPhone app's pages, placed as
//! it places them (`EINK_PAGE`, `nanoXLayout`, `novaRows`). The words on a
//! drawn screen are the DEVICE's own, in the language it prints them; the
//! hint's one word is the app's and translated.

use iced::{
    advanced::text as advanced_text,
    alignment::Vertical,
    widget::canvas::{self, LineDash, Path, Stroke},
    Color, Pixels, Point, Radians, Size, Vector,
};
use liana_i18n::t;

use super::{
    rect,
    script::{Control, Hint, Item, Page, Shot, Word, PIN_PADS},
    solid, Align, Facts, Pen, Screen, OLED_H, OLED_W,
};
use crate::{
    color,
    component::device::{
        model::ledger_app,
        palette::{eink, nano_x, nova},
    },
    font,
};

/// The room under a drawing for the hint's word.
pub const WORD_ROOM: f32 = 30.0;

/// A control's place in the drawing: a circle, or a rounded box.
#[derive(Clone, Copy)]
pub struct Spot {
    pub x: f32,
    pub y: f32,
    pub r: f32,
    /// Width, height and corner of a control that is not round.
    pub shape: Option<(f32, f32, f32)>,
}

impl Spot {
    pub(super) fn round(x: f32, y: f32, r: f32) -> Self {
        Self {
            x,
            y,
            r,
            shape: None,
        }
    }

    pub(super) fn boxed(x: f32, y: f32, w: f32, h: f32, corner: f32) -> Self {
        Self {
            x: x + w / 2.0,
            y: y + h / 2.0,
            r: h / 2.0,
            shape: Some((w, h, corner)),
        }
    }
}

fn word(word: Word) -> String {
    match word {
        Word::Tap => t!("devices-hint-tap"),
        Word::Press => t!("devices-hint-press"),
        Word::Hold => t!("devices-hint-hold"),
        Word::PressBoth => t!("devices-hint-press-both"),
        Word::HoldBoth => t!("devices-hint-hold-both"),
        Word::Swipe => t!("devices-hint-swipe"),
        Word::Scroll => t!("devices-hint-scroll"),
        Word::Choose => t!("devices-hint-choose"),
    }
}

/// A text broken into lines of `per_line` characters, as a device breaks an
/// address or a key: where the line ends.
fn chunks(text: &str, per_line: usize, lines: usize) -> Vec<String> {
    text.chars()
        .collect::<Vec<_>>()
        .chunks(per_line.max(1))
        .take(lines)
        .map(|line| line.iter().collect())
        .collect()
}

/// An address in groups of four, as the Nova prints it.
fn groups(address: &str) -> String {
    chunks(address, 4, usize::MAX).join(" ")
}

impl Pen<'_> {
    /// The one green on a control: its ring, and its fill at the press.
    pub(super) fn hint(&mut self, hint: &Hint, spot: Spot) {
        let ring = Color {
            a: hint.ring,
            ..color::GREEN
        };
        let fill = Color {
            a: hint.fill,
            ..color::GREEN
        };
        let path = match spot.shape {
            Some((w, h, corner)) => rect(spot.x - w / 2.0, spot.y - h / 2.0, w, h, corner),
            None => Path::circle(Point::new(spot.x, spot.y), spot.r),
        };
        if hint.fill > 0.0 {
            self.frame.fill(&path, fill);
        }
        if hint.ring > 0.0 {
            self.frame.stroke(&path, solid(ring, 2.0));
        }
    }

    /// The hint's one word, on a pill under the drawing: it never covers
    /// the device's own words.
    pub(super) fn word(&mut self, shot: &Shot, cx: f32, top: f32) {
        let Some(said) = shot.word else {
            return;
        };
        let text = word(said);
        let w = text.chars().count() as f32 * 7.4 + 22.0;
        let pill = rect(cx - w / 2.0, top, w, 22.0, 11.0);
        self.frame.fill(&pill, color::LIGHT_BLACK);
        self.frame.stroke(&pill, solid(color::GREEN, 1.0));
        self.text(
            &text,
            cx,
            top + 3.0,
            13.0,
            16.0,
            font::MEDIUM,
            color::OFF_WHITE,
            Align::Center,
        );
    }

    // ─── The touchscreen Ledgers ─────────────────────────────────────────────

    /// The E Ink's page, then the hints on it and on the side button.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn eink(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        scale: f32,
        side: Spot,
        shot: &Shot,
        facts: &Facts,
    ) {
        let f = |k: f32| (k * scale * w * 10.0).round() / 10.0;
        let ink = eink::INK;
        let cx = x + w / 2.0;
        let pad = 0.07 * w;
        let (title, small, value, button) = (
            (f(0.075), f(0.088)),
            (f(0.058), f(0.072)),
            (f(0.074), f(0.088)),
            f(0.074),
        );
        let address = (f(0.07), f(0.084));
        let app = ledger_app(facts.testnet);
        // The page's ink: it ghosts away as "Signing transaction" comes.
        let page = shot.page;
        let fading = |color: Color| Color {
            a: color.a * (1.0 - shot.ghost),
            ..color
        };
        // The places of what can be pressed.
        let chev = f(0.085);
        let next = Spot::round(x + w - pad * 0.7 - chev / 2.0, y + 0.925 * h, chev * 0.85);
        let tile = f(0.19);
        let tile_spot = Spot::boxed(
            x + w - pad * 0.85 - tile,
            y + (0.62 + 0.115) * h - tile / 2.0,
            tile,
            tile,
            tile * 0.14,
        );
        let wide = |top: f32| Spot::boxed(x + 0.03 * w, y + top * h, 0.94 * w, 0.14 * h, 0.025 * w);
        let (open, approve) = (wide(0.685), wide(0.62));
        let row_h = 0.115 * h;
        let confirm_left = pad + row_h + pad * 0.5;
        let confirm = Spot::boxed(
            x + confirm_left,
            y + 0.65 * h,
            w - pad - confirm_left,
            row_h,
            0.025 * w,
        );
        let pad_top = y + 0.385 * h;
        let (cell_w, cell_h) = (w / 3.0, (y + h - pad_top) / 4.0);
        let key = |cell: u8| {
            Spot::round(
                x + ((cell % 3) as f32 + 0.5) * cell_w,
                pad_top + ((cell / 3) as f32 + 0.5) * cell_h,
                f(0.085) * 0.72,
            )
        };
        let labels = |pen: &mut Self, top: f32, rows: &[(&str, bool)]| {
            let mut at = y + top * h;
            for (words, bold) in rows {
                let (size, line, font) = if *bold {
                    (value.0, value.1, font::MEDIUM)
                } else {
                    (small.0, small.1, font::REGULAR)
                };
                pen.text(words, x + pad, at, size, line, font, ink, Align::Left);
                at += line + if *bold { 0.05 * h } else { 0.0 };
            }
            at
        };
        match page {
            Page::Off => {}
            Page::Pin {
                entered,
                pad: order,
                ..
            } => {
                self.text(
                    "Enter your PIN",
                    cx,
                    y + 0.115 * h,
                    f(0.062),
                    f(0.078),
                    font::REGULAR,
                    ink,
                    Align::Center,
                );
                // A dot per digit in.
                for i in 0..entered {
                    self.frame.fill(
                        &Path::circle(
                            Point::new(
                                x + (0.2 + 0.087 * i as f32 + 0.025) * w,
                                y + 0.215 * h + 0.025 * w,
                            ),
                            0.025 * w,
                        ),
                        ink,
                    );
                }
                for row in 0..4 {
                    let at = pad_top + row as f32 * cell_h;
                    self.dotted(Point::new(x, at), Point::new(x + w, at));
                }
                for col in 1..3 {
                    let at = x + col as f32 * cell_w;
                    self.dotted(Point::new(at, pad_top), Point::new(at, y + h));
                }
                // The keypad in this pass's order: the device shuffles it
                // every time it asks.
                let digits = PIN_PADS[order % PIN_PADS.len()];
                let digit = f(0.085);
                for (i, cell) in [0u8, 1, 2, 3, 4, 5, 6, 7, 8, 10].into_iter().enumerate() {
                    let spot = key(cell);
                    self.text(
                        &digits[i..=i],
                        spot.x,
                        spot.y - digit * 0.625,
                        digit,
                        digit * 1.25,
                        font::MEDIUM,
                        ink,
                        Align::Center,
                    );
                }
                // The backspace, bottom left; the tick tile, dark once four
                // digits are in.
                let glyph = f(0.095);
                let back = key(9);
                let (gx, gy) = (back.x - glyph / 2.0, back.y - glyph * 0.375);
                let k = glyph / 24.0;
                let shape = [
                    (21.0, 2.0),
                    (22.0, 3.0),
                    (22.0, 15.0),
                    (21.0, 16.0),
                    (9.5, 16.0),
                    (2.9, 9.4),
                    (2.9, 8.6),
                    (9.5, 2.0),
                ]
                .map(|(px, py)| (gx + px * k, gy + py * k));
                self.polygon(&shape, ink);
                for cross in [[(12.5, 6.0), (18.5, 12.0)], [(18.5, 6.0), (12.5, 12.0)]] {
                    let cross = cross.map(|(px, py)| (gx + px * k, gy + py * k));
                    self.polyline(&cross, eink::PAPER, 1.8 * k, true);
                }
                if entered >= 4 {
                    self.frame.fill_rectangle(
                        Point::new(x + 2.0 * cell_w, pad_top + 3.0 * cell_h),
                        Size::new(cell_w, cell_h),
                        ink,
                    );
                    let done = key(11);
                    self.tick(
                        done.x - glyph / 2.0,
                        done.y - glyph / 2.0,
                        glyph,
                        eink::PAPER,
                        2.6,
                        false,
                    );
                }
            }
            Page::OpenApp => {
                self.corner_box(x, y, w, h, "i", small);
                self.bitcoin_disc(cx, y + 0.24 * h, f(0.14), ink, eink::PAPER);
                self.lines(
                    &["Open app?"],
                    cx,
                    y + 0.365 * h,
                    title.0,
                    title.1,
                    font::MEDIUM,
                    ink,
                );
                self.lines(
                    &[app],
                    cx,
                    y + 0.465 * h,
                    f(0.068),
                    f(0.084),
                    font::REGULAR,
                    ink,
                );
                self.dark_button(open, "Open", button);
                self.text(
                    "Don't open",
                    cx,
                    y + 0.89 * h,
                    button,
                    button * 1.25,
                    font::MEDIUM,
                    ink,
                    Align::Center,
                );
            }
            Page::AppHome => {
                self.corner_box(x, y, w, h, "", small);
                self.bitcoin_disc(cx, y + 0.2 * h, f(0.14), ink, eink::PAPER);
                let (name, note) = if facts.testnet {
                    (
                        "Bitcoin Testnet",
                        [
                            "This app enables",
                            "signing transactions",
                            "on all the Bitcoin",
                            "test networks.",
                        ],
                    )
                } else {
                    (
                        "Bitcoin",
                        [
                            "This app enables",
                            "signing transactions",
                            "on the Bitcoin",
                            "network.",
                        ],
                    )
                };
                self.lines(
                    &[name],
                    cx,
                    y + 0.33 * h,
                    title.0,
                    title.1,
                    font::MEDIUM,
                    ink,
                );
                self.lines(
                    &note,
                    cx,
                    y + 0.44 * h,
                    small.0,
                    small.1,
                    font::REGULAR,
                    ink,
                );
                let rule = y + 0.82 * h;
                self.dotted(Point::new(x, rule), Point::new(x + w, rule));
                self.text(
                    "Quit app",
                    cx,
                    (rule + y + h) / 2.0 - button * 0.625,
                    button,
                    button * 1.25,
                    font::MEDIUM,
                    ink,
                    Align::Center,
                );
            }
            Page::Intro(scene) => {
                let (lines, note) = match scene {
                    Screen::Register => (["Review account", "to register"], "Swipe to review"),
                    Screen::Address => (["Verify bitcoin", "address"], "Swipe to continue"),
                    _ => (["Review transaction", "to send bitcoin"], "Swipe to review"),
                };
                self.bitcoin_disc(cx, y + 0.22 * h, f(0.14), ink, eink::PAPER);
                self.lines(&lines, cx, y + 0.4 * h, title.0, title.1, font::MEDIUM, ink);
                self.lines(
                    &[note],
                    cx,
                    y + 0.6 * h,
                    small.0,
                    small.1,
                    font::REGULAR,
                    ink,
                );
            }
            Page::Output => {
                let (amount, to) = facts.payment.clone().unwrap_or_default();
                let at = labels(
                    self,
                    0.08,
                    &[("Amount", false), (&amount, true), ("To", false)],
                );
                let per_line = ((w - pad * 1.6) / (address.0 * 0.6)) as usize;
                for (i, line) in chunks(&to, per_line, 5).iter().enumerate() {
                    self.text(
                        line,
                        x + pad,
                        at + i as f32 * address.1,
                        address.0,
                        address.1,
                        font::MEDIUM,
                        ink,
                        Align::Left,
                    );
                }
            }
            Page::Fees => {
                let fee = facts.fee.clone().unwrap_or_default();
                labels(self, 0.07, &[("Fees", false), (&fee, true)]);
            }
            Page::HoldSign | Page::Working => {
                let ink = fading(ink);
                if page == Page::HoldSign && shot.ghost < 1.0 {
                    self.bitcoin_disc(cx, y + 0.15 * h, f(0.14), ink, eink::PAPER);
                    self.lines(
                        &["Sign transaction", "to send bitcoin?"],
                        cx,
                        y + 0.33 * h,
                        title.0,
                        title.1,
                        font::MEDIUM,
                        ink,
                    );
                    let rule = y + 0.62 * h;
                    self.dotted(Point::new(x, rule), Point::new(x + w, rule));
                    self.text(
                        "Hold to sign",
                        x + pad,
                        tile_spot.y - f(0.072) * 0.625,
                        f(0.072),
                        f(0.072) * 1.25,
                        font::MEDIUM,
                        ink,
                        Align::Left,
                    );
                    self.frame.fill(
                        &rect(
                            tile_spot.x - tile / 2.0,
                            tile_spot.y - tile / 2.0,
                            tile,
                            tile,
                            tile * 0.14,
                        ),
                        ink,
                    );
                    self.tick(
                        tile_spot.x - tile * 0.275,
                        tile_spot.y - tile * 0.275,
                        tile * 0.55,
                        eink::PAPER,
                        3.0,
                        false,
                    );
                    // The hold: a thin dark line filling along the row's top edge.
                    let thick = f(0.012);
                    self.frame.fill_rectangle(
                        Point::new(x, rule - thick / 2.0),
                        Size::new(w * shot.line, thick),
                        ink,
                    );
                }
                if shot.ghost > 0.0 || page == Page::Working {
                    // "Signing transaction": one corner jumping round its box.
                    let shown = if page == Page::Working {
                        1.0
                    } else {
                        shot.ghost
                    };
                    let ink = Color {
                        a: shown,
                        ..eink::INK
                    };
                    let (bw, bh) = (f(0.13), f(0.114));
                    let (ax, ay) = (f(0.051), f(0.033));
                    let stroke = f(0.0093);
                    let top = y + h / 2.0 - (bh + f(0.058) + small.1) / 2.0;
                    let (left, right) = (cx - bw / 2.0, cx + bw / 2.0);
                    let corner = match (shot.ms / 600.0) as usize % 4 {
                        0 => [(left + ax, top), (left, top), (left, top + ay)],
                        1 => [(right - ax, top), (right, top), (right, top + ay)],
                        2 => [
                            (right - ax, top + bh),
                            (right, top + bh),
                            (right, top + bh - ay),
                        ],
                        _ => [
                            (left + ax, top + bh),
                            (left, top + bh),
                            (left, top + bh - ay),
                        ],
                    };
                    self.polyline(&corner, ink, stroke, false);
                    self.text(
                        "Signing transaction",
                        cx,
                        top + bh + f(0.058),
                        small.0,
                        small.1,
                        font::REGULAR,
                        ink,
                        Align::Center,
                    );
                }
            }
            Page::Done(_) | Page::Signed(_) => {
                // An outlined circle holding the tick, or the cross of a
                // refusal, over the device's word.
                let (words, ok) = match page {
                    Page::Done(words) => (words, true),
                    Page::Signed(true) => ("Transaction signed", true),
                    _ => ("Transaction rejected", false),
                };
                let d = f(0.2);
                let top = y + 0.34 * h;
                self.frame.stroke(
                    &Path::circle(Point::new(cx, top + d / 2.0), (d - f(0.012)) / 2.0),
                    solid(ink, f(0.012)),
                );
                if ok {
                    self.tick(cx - d * 0.28, top + d * 0.22, d * 0.56, ink, 2.6, false);
                } else {
                    let (mid, arm) = (top + d / 2.0, d * 0.16);
                    for sign in [1.0, -1.0] {
                        self.polyline(
                            &[(cx - arm, mid - sign * arm), (cx + arm, mid + sign * arm)],
                            ink,
                            f(0.016),
                            true,
                        );
                    }
                }
                self.lines(
                    &[words],
                    cx,
                    top + d + 0.04 * h,
                    title.0,
                    title.1,
                    font::MEDIUM,
                    ink,
                );
            }
            Page::Keys => {
                self.lines(
                    &["Review co-signer", "public keys"],
                    cx,
                    y + 0.36 * h,
                    title.0,
                    title.1,
                    font::MEDIUM,
                    ink,
                );
                self.lines(
                    &["Swipe to review"],
                    cx,
                    y + 0.6 * h,
                    small.0,
                    small.1,
                    font::REGULAR,
                    ink,
                );
            }
            Page::Approve => {
                self.bitcoin_disc(cx, y + 0.15 * h, f(0.14), ink, eink::PAPER);
                self.lines(
                    &["Register account?"],
                    cx,
                    y + 0.33 * h,
                    title.0,
                    title.1,
                    font::MEDIUM,
                    ink,
                );
                self.dark_button(approve, "Approve", button);
            }
            Page::AddressPage => {
                self.text(
                    "Address",
                    x + pad,
                    y + 0.04 * h,
                    small.0,
                    small.1,
                    font::REGULAR,
                    ink,
                    Align::Left,
                );
                let shown = facts.address.clone().unwrap_or_default();
                let per_line = ((w - 2.0 * pad) / (address.0 * 0.6)) as usize;
                for (i, line) in chunks(&shown, per_line, 4).iter().enumerate() {
                    self.text(
                        line,
                        x + pad,
                        y + 0.04 * h + small.1 + i as f32 * address.1,
                        address.0,
                        address.1,
                        font::MEDIUM,
                        ink,
                        Align::Left,
                    );
                }
                // The QR button beside the dark Confirm.
                self.frame.stroke(
                    &rect(x + pad, y + 0.65 * h, row_h, row_h, 0.025 * w),
                    Stroke {
                        line_dash: LineDash {
                            segments: &[1.0, 2.6],
                            offset: 0,
                        },
                        ..solid(eink::DOTS, 1.0)
                    },
                );
                let q = row_h * 0.5 / 20.0;
                let (qx, qy) = (x + pad + row_h * 0.25, y + 0.65 * h + row_h * 0.25);
                for (fx, fy) in [(1.0, 1.0), (11.0, 1.0), (1.0, 11.0)] {
                    self.frame.stroke(
                        &Path::rectangle(
                            Point::new(qx + (fx + 1.0) * q, qy + (fy + 1.0) * q),
                            Size::new(6.0 * q, 6.0 * q),
                        ),
                        solid(ink, 2.0 * q),
                    );
                }
                for (mx, my) in [(13.0, 13.0), (15.0, 15.0), (17.0, 13.0), (13.0, 17.0)] {
                    self.frame.fill_rectangle(
                        Point::new(qx + mx * q, qy + my * q),
                        Size::new(2.0 * q, 2.0 * q),
                        ink,
                    );
                }
                self.dark_button(confirm, "Confirm", button);
            }
            _ => {}
        }
        // The footer of a review: what backs out, the counter, the way on.
        let footer = match page {
            Page::Intro(Screen::Address) | Page::AddressPage => Some("Cancel"),
            Page::Intro(_) | Page::Output | Page::Fees | Page::HoldSign | Page::Keys => {
                Some("Reject")
            }
            Page::Approve => Some("Reject"),
            _ => None,
        };
        if let Some(left) = footer.filter(|_| shot.ghost < 1.0) {
            let ink = fading(ink);
            let (foot, foot_line) = (f(0.062), f(0.072));
            let top = y + 0.85 * h;
            let split = x + 0.39 * w;
            let mid = (top + y + h) / 2.0;
            let (n, total) = shot.index;
            self.dotted(Point::new(x, top), Point::new(x + w, top));
            self.dotted(Point::new(split, top), Point::new(split, y + h));
            self.text(
                left,
                x + pad,
                mid - foot_line / 2.0,
                foot,
                foot_line,
                font::MEDIUM,
                ink,
                Align::Left,
            );
            if total > 1 {
                self.text(
                    &format!("{n} of {total}"),
                    (split + x + w) / 2.0,
                    mid - foot_line / 2.0,
                    foot,
                    foot_line,
                    font::REGULAR,
                    ink,
                    Align::Center,
                );
            }
            let chevron = |tip: f32, tail: f32| {
                [
                    (tail, mid - chev * 0.25),
                    (tip, mid),
                    (tail, mid + chev * 0.25),
                ]
            };
            if n > 1 {
                let at = split + pad * 0.7;
                self.polyline(
                    &chevron(at + chev * 0.37, at + chev * 0.62),
                    ink,
                    chev * 0.11,
                    true,
                );
            }
            // The page with a button of its own has no ">": the button is
            // the way on.
            if n < total && !matches!(page, Page::Approve | Page::AddressPage) {
                self.polyline(
                    &chevron(next.x + chev * 0.13, next.x - chev * 0.12),
                    ink,
                    chev * 0.11,
                    true,
                );
            }
        }
        for hint in &shot.hints {
            let spot = match hint.control {
                Control::Next => next,
                Control::Tile => tile_spot,
                Control::Open => open,
                Control::Approve => approve,
                Control::Confirm => confirm,
                Control::Pin(cell) => key(cell),
                Control::Side => side,
                _ => continue,
            };
            self.hint(hint, spot);
        }
    }

    /// One of the Bitcoin app's dark buttons, with its word.
    fn dark_button(&mut self, spot: Spot, words: &str, size: f32) {
        let Some((w, h, corner)) = spot.shape else {
            return;
        };
        self.frame.fill(
            &rect(spot.x - w / 2.0, spot.y - h / 2.0, w, h, corner),
            eink::INK,
        );
        self.text(
            words,
            spot.x,
            spot.y - size * 0.625,
            size,
            size * 1.25,
            font::MEDIUM,
            eink::PAPER,
            Align::Center,
        );
    }

    // ─── The Nano X and the Nano S Plus ──────────────────────────────────────

    /// The Nano's page, in its own 128 by 64 pixels.
    pub(super) fn nano_screen(&mut self, x: f32, y: f32, f: f32, shot: &Shot, facts: &Facts) {
        let white = nano_x::PIXEL;
        let cx = x + OLED_W * f / 2.0;
        let app = ledger_app(facts.testnet);
        let home = if facts.testnet {
            "Bitcoin Testnet"
        } else {
            "Bitcoin"
        };
        // The marks a page carries: the bitcoin sign or a tick over its
        // words, and its arrows.
        enum Mark {
            None,
            Bitcoin(f32, f32),
            Tick,
        }
        let row = |pen: &mut Self, words: &str, top: f32, bold: bool| {
            pen.text(
                words,
                cx,
                y + top * f,
                10.0 * f,
                12.0 * f,
                if bold { font::MEDIUM } else { font::REGULAR },
                white,
                Align::Center,
            );
        };
        let (n, total) = shot.index;
        let (mark, right) = match shot.page {
            Page::Off => return,
            Page::Pin {
                entered, cursor, ..
            } => {
                row(self, "Enter PIN", 8.0, false);
                // Eight slots, hollow until a digit is in.
                for i in 0..8u8 {
                    let left = (OLED_W - (8.0 * 9.0 - 4.0)) / 2.0 + i as f32 * 9.0;
                    let slot = Path::circle(
                        Point::new(x + (left + 2.5) * f, y + 30.5 * f),
                        2.5 * f - 0.5,
                    );
                    if i < entered {
                        self.frame.fill(&slot, white);
                    }
                    self.frame.stroke(&slot, solid(white, (0.9 * f).max(1.0)));
                }
                // The digits, the backspace before them once a digit is in,
                // the tick after them once four are; the cursor under one.
                let x0 = (OLED_W - 90.0) / 2.0;
                for digit in 0..10 {
                    self.text(
                        &digit.to_string(),
                        x + (x0 + (digit as f32 + 0.5) * 9.0) * f,
                        y + 42.0 * f,
                        11.0 * f,
                        12.0 * f,
                        font::MEDIUM,
                        white,
                        Align::Center,
                    );
                }
                if entered > 0 {
                    let k = 9.0 * f / 24.0;
                    let (gx, gy) = (x + (x0 - 10.0) * f, y + 44.5 * f);
                    let shape = [
                        (21.0, 2.0),
                        (22.0, 3.0),
                        (22.0, 15.0),
                        (21.0, 16.0),
                        (9.5, 16.0),
                        (2.9, 9.4),
                        (2.9, 8.6),
                        (9.5, 2.0),
                    ]
                    .map(|(px, py)| (gx + px * k, gy + py * k));
                    self.polygon(&shape, white);
                }
                let tick_x = x0 + 91.0;
                if entered >= 4 {
                    self.tick(
                        x + (tick_x + 0.5) * f,
                        y + 44.0 * f,
                        8.0 * f,
                        white,
                        3.4,
                        true,
                    );
                }
                let under = if cursor >= 10 && entered >= 4 {
                    tick_x
                } else {
                    x0 + cursor.clamp(0, 9) as f32 * 9.0
                };
                self.frame.fill_rectangle(
                    Point::new(x + (under + 1.0) * f, y + 56.0 * f),
                    Size::new(7.0 * f, f.max(1.0)),
                    white,
                );
                self.battery(x, y, f);
                return;
            }
            Page::OpenApp => {
                row(self, "Open app", 16.0, true);
                row(self, app, 28.0, true);
                (Mark::Bitcoin(3.0, 11.0), true)
            }
            Page::AppHome => {
                row(self, home, 16.0, true);
                row(self, "app is ready", 28.0, false);
                (Mark::Bitcoin(3.0, 11.0), true)
            }
            Page::Intro(scene) => {
                let lines = match scene {
                    Screen::Register => ["Review account", "to register"],
                    Screen::Address => ["Verify bitcoin", "address"],
                    _ => ["Review transaction", "to send bitcoin"],
                };
                row(self, lines[0], 24.0, false);
                row(self, lines[1], 36.0, false);
                (Mark::Bitcoin(8.0, 12.0), true)
            }
            Page::Keys => {
                row(self, "Review co-signer", 24.0, true);
                row(self, "public keys", 36.0, true);
                (Mark::None, true)
            }
            Page::Item(item) => {
                let (amount, to) = facts.payment.clone().unwrap_or_default();
                let (title, value, long) = match item {
                    Item::Amount => ("Amount", amount, false),
                    Item::To => ("To", to, true),
                    Item::Fees => ("Fees", facts.fee.clone().unwrap_or_default(), false),
                    Item::Address => ("Address", facts.address.clone().unwrap_or_default(), true),
                };
                if long {
                    // An address takes three lines, four when it is long.
                    let four = value.chars().count() > 42;
                    let (title_top, value_top, lines) =
                        if four { (2.0, 14.0, 4) } else { (8.0, 21.0, 3) };
                    row(self, title, title_top, true);
                    for (i, line) in chunks(&value, 17, lines).iter().enumerate() {
                        row(self, line, value_top + 12.0 * i as f32, false);
                    }
                } else {
                    row(self, title, 9.0, true);
                    row(self, &value, 34.0, false);
                }
                (Mark::None, true)
            }
            Page::Act(words) => {
                row(self, words, 34.0, true);
                (Mark::Tick, true)
            }
            Page::Done(words) => {
                row(self, words, 26.0, false);
                (Mark::None, false)
            }
            Page::Signed(ok) => {
                // The tick or the cross over the device's word.
                let (gx, gy, size) = (cx - 7.0 * f, y + 10.0 * f, 14.0 * f);
                if ok {
                    self.tick(gx, gy, size, white, 3.2, true);
                    row(self, "Transaction signed", 34.0, true);
                } else {
                    let k = size / 24.0;
                    for cross in [[(6.0, 6.0), (18.0, 18.0)], [(18.0, 6.0), (6.0, 18.0)]] {
                        let cross = cross.map(|(px, py)| (gx + px * k, gy + py * k));
                        self.polyline(&cross, white, 3.2 * k, false);
                    }
                    row(self, "Transaction rejected", 34.0, true);
                }
                self.battery(x, y, f);
                return;
            }
            _ => return,
        };
        self.battery(x, y, f);
        match mark {
            Mark::Bitcoin(top, size) => self.bitcoin(cx, y + top * f, size * f, white),
            Mark::Tick => self.tick(cx - 6.0 * f, y + 19.0 * f, 12.0 * f, white, 3.2, true),
            Mark::None => {}
        }
        // The arrows: small chevrons at the very edges, centred on the height.
        let mid = y + OLED_H * f / 2.0;
        let chevron = |tip: f32, tail: f32| {
            [
                (x + tail * f, mid - 3.5 * f),
                (x + tip * f, mid),
                (x + tail * f, mid + 3.5 * f),
            ]
        };
        if n > 1 && total > 1 && right {
            self.polyline(&chevron(2.0, 6.0), white, 1.2 * f, false);
        }
        if right {
            self.polyline(&chevron(OLED_W - 2.0, OLED_W - 6.0), white, 1.2 * f, false);
        }
    }

    // ─── The BitBox02 Nova ───────────────────────────────────────────────────

    /// One line of the Nova's own type, 10 pixels on a 12 pixel line.
    #[allow(clippy::too_many_arguments)]
    fn nova_row(&mut self, x: f32, y: f32, f: f32, words: &str, at: f32, top: f32, align: Align) {
        self.text(
            words,
            x + at * f,
            y + top * f,
            10.0 * f,
            12.0 * f,
            font::MONO,
            nova::OLED,
            align,
        );
    }

    /// The Nova's page, in its own 128 by 64 pixels.
    pub(super) fn nova_screen(
        &mut self,
        x: f32,
        y: f32,
        f: f32,
        name: &str,
        shot: &Shot,
        facts: &Facts,
    ) {
        let oled = nova::OLED;
        let mid = OLED_W / 2.0;
        let coin = if facts.testnet { "BTC Testnet" } else { "BTC" };
        let cross = |pen: &mut Self| pen.nova_row(x, y, f, "×", 6.0, 2.0, Align::Left);
        // The arrows at the right edge: down from the top, up from the
        // bottom, sliding together while both edges are held.
        let travel = 20.0 * shot.slide;
        let down = |pen: &mut Self| {
            let (left, top) = (x + (OLED_W - 16.0) * f, y + (4.0 + travel) * f);
            pen.polygon(
                &[
                    (left, top),
                    (left + 10.0 * f, top),
                    (left + 5.0 * f, top + 8.0 * f),
                ],
                oled,
            );
        };
        let up = |pen: &mut Self, shown: f32| {
            let (left, top) = (x + (OLED_W - 16.0) * f, y + (52.0 - travel) * f);
            pen.polygon(
                &[
                    (left, top + 8.0 * f),
                    (left + 10.0 * f, top + 8.0 * f),
                    (left + 5.0 * f, top),
                ],
                Color { a: shown, ..oled },
            );
        };
        let next = |pen: &mut Self| {
            let (right, top) = (x + (OLED_W - 6.0) * f, y + 8.0 * f);
            pen.polyline(
                &[
                    (right - 3.5 * f, top - 3.5 * f),
                    (right, top),
                    (right - 3.5 * f, top + 3.5 * f),
                ],
                oled,
                1.4 * f,
                true,
            );
        };
        // A line the device scrolls: what its window shows, the thumb under it.
        let scrolled = |pen: &mut Self, line: &str, top: f32| {
            let all: Vec<char> = line.chars().collect();
            let window = 18usize;
            let past = all.len().saturating_sub(window);
            let from = (shot.scroll * past as f32).round() as usize;
            let shown: String = all.iter().skip(from).take(window).collect();
            pen.nova_row(x, y, f, &shown, 18.0, top, Align::Left);
            pen.frame.fill_rectangle(
                Point::new(x + (40.0 + 38.0 * shot.scroll) * f, y + 57.0 * f),
                Size::new(10.0 * f, 1.0),
                oled,
            );
        };
        match shot.page {
            Page::Side => {
                // "Tap this side" at the top, turned for whoever holds the
                // device the other way up, and at the bottom; the turning
                // arrow between them.
                let turned = canvas::Text {
                    content: "Tap this side".to_string(),
                    position: Point::new(0.0, 0.0),
                    color: oled,
                    size: Pixels(10.0 * f),
                    line_height: advanced_text::LineHeight::Absolute(Pixels(12.0 * f)),
                    font: font::MONO,
                    align_x: advanced_text::Alignment::Center,
                    align_y: Vertical::Center,
                    shaping: advanced_text::Shaping::Advanced,
                    ..canvas::Text::default()
                };
                self.frame.with_save(|frame| {
                    frame.translate(Vector::new(x + mid * f, y + 13.0 * f));
                    frame.rotate(Radians(std::f32::consts::PI));
                    turned.draw_with(|path, color| frame.fill(&path, color));
                });
                self.nova_row(x, y, f, "Tap this side", mid, 45.0, Align::Center);
                let (cx, cy, r) = (x + mid * f, y + OLED_H * f / 2.0, 6.0 * f);
                // The anticlockwise arrow is the clockwise one in a mirror;
                // either turns about the centre.
                let mirror = if shot.clockwise { 1.0 } else { -1.0 };
                let turn = shot.turn.to_radians();
                let at = |deg: f32| {
                    let a = deg.to_radians();
                    let (px, py) = (mirror * r * a.cos(), r * a.sin());
                    (
                        cx + px * turn.cos() - py * turn.sin(),
                        cy + px * turn.sin() + py * turn.cos(),
                    )
                };
                let arc: Vec<(f32, f32)> = (0..=24)
                    .map(|i| at(50.0 + 285.0 * i as f32 / 24.0))
                    .collect();
                self.polyline(&arc, oled, 1.8 * f, true);
                let (ex, ey) = at(335.0);
                let (ax, ay) = at(334.0);
                let (bx, by) = at(336.0);
                let length = ((bx - ax).powi(2) + (by - ay).powi(2)).sqrt().max(0.001);
                let (tx, ty) = ((bx - ax) / length, (by - ay) / length);
                let (nx, ny) = (ty, -tx);
                let (head, wide) = (r * 0.6, r * 0.55);
                self.polygon(
                    &[
                        (ex + tx * head, ey + ty * head),
                        (ex + nx * wide, ey + ny * wide),
                        (ex - nx * wide, ey - ny * wide),
                    ],
                    oled,
                );
            }
            Page::Password {
                entered,
                last,
                groups,
                depth,
            } => {
                if entered > 0 || depth > 0 {
                    self.nova_row(x, y, f, "<", 15.0, 2.0, Align::Left);
                }
                self.nova_row(x, y, f, "abc", mid, 2.0, Align::Center);
                if entered > 0 {
                    // Every character but the last a dot, then the cursor.
                    let entry = format!(
                        "{}{}_",
                        "•".repeat(entered as usize - 1),
                        last.map(String::from).unwrap_or_default()
                    );
                    self.nova_row(x, y, f, &entry, 6.0, 26.0, Align::Left);
                } else {
                    self.nova_row(x, y, f, "Enter password", mid, 26.0, Align::Center);
                }
                for (group, centre) in
                    groups
                        .into_iter()
                        .zip([OLED_W / 6.0, mid, OLED_W * 5.0 / 6.0])
                {
                    self.nova_row(x, y, f, group, centre, 46.0, Align::Center);
                }
                down(self);
            }
            Page::Confirm { last } => {
                self.nova_row(x, y, f, &format!("•{last}"), 6.0, 26.0, Align::Left);
                down(self);
                up(self, 1.0);
            }
            Page::Lock => {
                // The lock: its body, and the shackle swinging open about
                // its left foot.
                let (cx, top) = (x + mid * f, y + 33.0 * f);
                self.frame
                    .fill(&rect(cx - 6.0 * f, top, 12.0 * f, 9.0 * f, 1.5 * f), oled);
                let r = 4.0 * f;
                let swing = (-55.0 * shot.shackle).to_radians();
                let foot = (cx - r, top);
                let turn = |px: f32, py: f32| {
                    let (dx, dy) = (px - foot.0, py - foot.1);
                    (
                        foot.0 + dx * swing.cos() - dy * swing.sin(),
                        foot.1 + dx * swing.sin() + dy * swing.cos(),
                    )
                };
                let mut shackle = vec![turn(cx - r, top), turn(cx - r, top - r * 0.6)];
                shackle.extend((0..=12).map(|i| {
                    let a = std::f32::consts::PI * (1.0 + i as f32 / 12.0);
                    turn(cx + r * a.cos(), top - r * 0.6 + r * a.sin())
                }));
                shackle.push(turn(cx + r, top));
                self.polyline(&shackle, oled, 1.8 * f, false);
            }
            Page::Splash => {
                self.text(
                    name,
                    x + mid * f,
                    y + 24.0 * f,
                    13.0 * f,
                    16.0 * f,
                    font::MONO,
                    oled,
                    Align::Center,
                );
            }
            Page::NovaOutput => {
                cross(self);
                next(self);
                let (amount, to) = facts.payment.clone().unwrap_or_default();
                self.nova_row(x, y, f, &amount, mid, 16.0, Align::Center);
                let (left, top) = (x + (mid - 4.0) * f, y + 30.0 * f);
                self.polygon(
                    &[
                        (left, top),
                        (left + 8.0 * f, top),
                        (left + 4.0 * f, top + 6.0 * f),
                    ],
                    oled,
                );
                scrolled(self, &groups(&to), 40.0);
            }
            Page::NovaTotal => {
                cross(self);
                down(self);
                if shot.up > 0.0 {
                    up(self, shot.up);
                }
                match (&facts.total, &facts.fee) {
                    (Some(total), Some(fee)) => {
                        self.nova_row(x, y, f, "Total", mid, 8.0, Align::Center);
                        self.nova_row(x, y, f, total, mid, 20.0, Align::Center);
                        self.nova_row(x, y, f, "Fee", mid, 34.0, Align::Center);
                        self.nova_row(x, y, f, fee, mid, 46.0, Align::Center);
                    }
                    (total, _) => {
                        self.nova_row(x, y, f, "Total", mid, 20.0, Align::Center);
                        if let Some(total) = total {
                            self.nova_row(x, y, f, total, mid, 32.0, Align::Center);
                        }
                    }
                }
            }
            Page::Signed(ok) => {
                self.nova_row(x, y, f, "Transaction", 14.0, 20.0, Align::Left);
                let word = if ok { "confirmed" } else { "canceled" };
                self.nova_row(x, y, f, word, 14.0, 32.0, Align::Left);
                let (gx, gy, size) = (x + 86.0 * f, y + 22.0 * f, 20.0 * f);
                if ok {
                    self.tick(gx, gy, size, oled, 2.2, false);
                } else {
                    let k = size / 24.0;
                    for cross in [[(7.0, 7.0), (17.0, 17.0)], [(17.0, 7.0), (7.0, 17.0)]] {
                        let cross = cross.map(|(px, py)| (gx + px * k, gy + py * k));
                        self.polyline(&cross, oled, 2.2 * k, true);
                    }
                }
            }
            Page::NovaPairing => {
                // The code of a first pairing, as the device shows it for
                // its owner to compare with the one beside the drawing.
                self.nova_row(x, y, f, "Pairing code", mid, 2.0, Align::Center);
                let code = facts.code.clone().unwrap_or_default();
                let words: Vec<&str> = code.split_whitespace().collect();
                for (i, pair) in words.chunks(2).take(3).enumerate() {
                    self.nova_row(
                        x,
                        y,
                        f,
                        &pair.join(" "),
                        mid,
                        20.0 + 13.0 * i as f32,
                        Align::Center,
                    );
                }
            }
            Page::NovaItem => {
                cross(self);
                // The page that is held has the down arrow where the others
                // have the ">".
                down(self);
                if shot.up > 0.0 {
                    up(self, shot.up);
                }
                self.nova_row(x, y, f, "Register", mid, 2.0, Align::Center);
                if let Some(keys) = facts.keys {
                    let count = format!("{keys} key{}", if keys == 1 { "" } else { "s" });
                    for (i, words) in [coin, "policy with", count.as_str()]
                        .into_iter()
                        .enumerate()
                    {
                        self.nova_row(x, y, f, words, mid, 22.0 + 12.0 * i as f32, Align::Center);
                    }
                }
            }
            Page::NovaPolicy(title) => {
                cross(self);
                next(self);
                self.nova_row(x, y, f, title, mid, 2.0, Align::Center);
                if let Some(keys) = facts.keys {
                    let count = format!("{keys} key{}", if keys == 1 { "" } else { "s" });
                    for (i, words) in [coin, "policy with", count.as_str()]
                        .into_iter()
                        .enumerate()
                    {
                        self.nova_row(x, y, f, words, mid, 22.0 + 12.0 * i as f32, Align::Center);
                    }
                }
            }
            Page::NovaAddress => {
                cross(self);
                // The tick where the ">" sits elsewhere: that edge confirms.
                self.tick(
                    x + (OLED_W - 15.0) * f,
                    y + 2.0 * f,
                    11.0 * f,
                    oled,
                    2.4,
                    false,
                );
                self.nova_row(x, y, f, "Receive to", mid, 2.0, Align::Center);
                if let Some(address) = &facts.address {
                    scrolled(self, &groups(address), 26.0);
                }
            }
            _ => {}
        }
    }
}
