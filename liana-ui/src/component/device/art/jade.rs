//! The Blockstream Jades, drawn (decided 2026-12-01): the Jade with its
//! wheel (a rocker on the later ones) over a front button, and the Jade
//! Plus with its larger screen and two buttons where the wheel was. Each
//! page as the firmware draws it (1.0.42): a title between two buttons, the
//! chosen one green, and the front button presses the chosen one.

use iced::{
    widget::canvas::{self, Path},
    Color, Point, Size,
};

use super::{
    across,
    pages::Spot,
    rect,
    script::{Control, Page, Shot},
    sheen_stops, solid, two,
    walk::{self, Jd},
    Align, Facts, Pen,
};
use crate::{
    component::device::palette::{jade, sheen},
    font,
};

/// A Jade's shape, in units of its width: its height and corner, the glass
/// (x, y, w), the front button (x, y, r) and what moves the choice on its
/// top edge (x, w): the wheel, or the right one of the Plus's two buttons.
pub(super) struct Shape {
    pub h: f32,
    r: f32,
    glass: [f32; 3],
    front: [f32; 3],
    top: [f32; 2],
    /// The screen's own pixels.
    pub pixels: (f32, f32),
    plus: bool,
}

pub(super) const CLASSIC: Shape = Shape {
    h: 0.44,
    r: 0.07,
    glass: [0.13, 0.07, 0.56],
    front: [0.85, 0.24, 0.07],
    top: [0.78, 0.14],
    pixels: (240.0, 135.0),
    plus: false,
};

pub(super) const PLUS: Shape = Shape {
    h: 0.47,
    r: 0.06,
    glass: [0.06, 0.06, 0.7],
    front: [0.885, 0.235, 0.065],
    top: [0.83, 0.11],
    pixels: (320.0, 170.0),
    plus: true,
};

/// How far the wheel and the buttons stand out of the top edge.
pub(super) const RISE: f32 = 0.035;

/// What a header button shows.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mark {
    Cross,
    Back,
    Next,
    Tick,
}

impl Pen<'_> {
    pub(super) fn jade(&mut self, u: f32, shape: &Shape, shot: &Shot, facts: &Facts, lit: bool) {
        let rise = RISE * u;
        let h = shape.h * u;
        let (tx, tw) = (shape.top[0] * u, shape.top[1] * u);
        let on_top = |x: f32, w: f32| Spot::boxed(x, 0.0, w, rise + 0.02 * u, 0.012 * u);
        // What stands out of the top edge first, so the body sits over its
        // root: the wheel with its ribs, or the Plus's two buttons.
        let mover = on_top(tx, tw);
        let other = on_top(tx - tw - 0.03 * u, tw);
        let spots: &[Spot] = if shape.plus {
            &[other, mover]
        } else {
            &[mover]
        };
        for spot in spots {
            let (w, hh, corner) = spot.shape.unwrap_or_default();
            let cap = rect(spot.x - w / 2.0, 0.0, w, hh, corner);
            self.frame.fill(
                &cap,
                across(spot.x - w / 2.0, 0.0, w, hh, 0.0, 1.0, &two(jade::BUTTON)),
            );
            self.frame.stroke(&cap, solid(jade::BUTTON_EDGE, 0.6));
            if !shape.plus {
                for rib in 1..6 {
                    let at = spot.x - w / 2.0 + w * rib as f32 / 6.0;
                    self.frame.stroke(
                        &Path::line(Point::new(at, 1.5), Point::new(at, rise)),
                        solid(sheen(0.16), 0.8),
                    );
                }
            }
        }
        let body = rect(0.0, rise, u, h, shape.r * u);
        self.frame
            .fill(&body, across(0.0, rise, u, h, 0.4, 1.0, &two(jade::BODY)));
        let inset = 0.012 * u;
        self.frame.stroke(
            &rect(
                inset / 2.0,
                rise + inset / 2.0,
                u - inset,
                h - inset,
                shape.r * u - inset / 2.0,
            ),
            canvas::Stroke {
                style: canvas::Gradient::from(across(
                    0.0,
                    rise,
                    u,
                    h,
                    0.0,
                    1.0,
                    &sheen_stops(jade::SHEEN, 0.4),
                ))
                .into(),
                width: inset,
                ..canvas::Stroke::default()
            },
        );
        // The glass, then the front button beside it.
        let [gx, gy, gw] = shape.glass.map(|k| k * u);
        let gh = gw * shape.pixels.1 / shape.pixels.0;
        let bezel = 0.012 * u;
        self.frame.fill(
            &rect(
                gx - bezel,
                rise + gy - bezel,
                gw + 2.0 * bezel,
                gh + 2.0 * bezel,
                0.02 * u,
            ),
            jade::GLASS,
        );
        let [bx, by, br] = shape.front.map(|k| k * u);
        let front = Spot::round(bx, rise + by, br);
        let cap = Path::circle(Point::new(front.x, front.y), front.r);
        self.frame.fill(
            &cap,
            across(
                bx - br,
                rise + by - br,
                2.0 * br,
                2.0 * br,
                0.3,
                1.0,
                &two(jade::BUTTON),
            ),
        );
        self.frame.stroke(&cap, solid(jade::BUTTON_EDGE, 0.8));
        if lit {
            self.lit(0.0, rise, u, h, shape.r * u);
        }
        self.jade_screen(gx, rise + gy, gw / shape.pixels.0, shape, shot, facts);
        for hint in &shot.hints {
            let spot = match hint.control {
                Control::Wheel => mover,
                Control::Front => front,
                _ => continue,
            };
            self.hint(hint, spot);
        }
    }

    /// A line of a Jade's page, cut where the screen ends, as the device
    /// cuts a line too long for it.
    #[allow(clippy::too_many_arguments)]
    fn jade_line(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        words: &str,
        left: Option<f32>,
        middle: f32,
        size: f32,
        font: iced::Font,
        color: Color,
    ) {
        let line = size * 1.25;
        let top = y + middle - line / 2.0;
        match left {
            Some(left) => {
                // What fits before the edge, by the type's usual width.
                let room = ((w - left) / (size * 0.56)).floor().max(0.0) as usize;
                let shown: String = words.chars().take(room).collect();
                self.text(&shown, x + left, top, size, line, font, color, Align::Left);
            }
            None => self.text(
                words,
                x + w / 2.0,
                top,
                size,
                line,
                font,
                color,
                Align::Center,
            ),
        }
    }

    /// A Jade's page, in its screen's own pixels (`f` a pixel).
    fn jade_screen(&mut self, x: f32, y: f32, f: f32, shape: &Shape, shot: &Shot, facts: &Facts) {
        let Page::Jade(page) = shot.page else {
            return;
        };
        let (pw, ph) = shape.pixels;
        let (w, h) = (pw * f, ph * f);
        let head = 0.2 * h;
        let size = 16.5 * f;
        let small = 14.5 * f;
        // A long value starts here and runs off the right edge.
        let pad = 0.13 * w;
        if page == Jd::Home {
            self.jade_home(x, y, w, h, f);
            return;
        }
        // The title between its two buttons, the chosen one green.
        let (title, left, right, chosen_right): (String, Option<Mark>, Option<Mark>, bool) =
            match page {
                Jd::Home => return,
                Jd::Pin { .. } => ("Unlock Jade (USB)".to_string(), None, None, false),
                Jd::Register => (
                    "Register Descriptor".to_string(),
                    Some(Mark::Cross),
                    Some(Mark::Next),
                    true,
                ),
                Jd::Signer(i) => (
                    format!("Signer {}/{}", i + 1, facts.signers.len().max(1)),
                    Some(Mark::Back),
                    Some(Mark::Next),
                    true,
                ),
                Jd::Confirm { tick } => (
                    "Register Descriptor".to_string(),
                    Some(Mark::Back),
                    Some(Mark::Tick),
                    tick,
                ),
                Jd::Output => (
                    format!("Output 1/{}", facts.payments.unwrap_or(1).max(1)),
                    Some(Mark::Cross),
                    Some(Mark::Next),
                    true,
                ),
                Jd::Fee { tick } => (
                    "Sign Transaction".to_string(),
                    Some(Mark::Cross),
                    Some(Mark::Tick),
                    tick,
                ),
                Jd::Address { tick } => (
                    "Verify Address".to_string(),
                    Some(Mark::Back),
                    Some(Mark::Tick),
                    tick,
                ),
            };
        let button = 0.145 * w;
        self.jade_line(
            x + button,
            y,
            w - 2.0 * button,
            &title,
            None,
            head / 2.0,
            small,
            font::REGULAR,
            jade::TEXT,
        );
        for (mark, at, chosen) in [
            (left, x, !chosen_right),
            (right, x + w - button, chosen_right),
        ] {
            let Some(mark) = mark else {
                continue;
            };
            let tile = Path::rectangle(Point::new(at, y), Size::new(button, head));
            if chosen {
                self.frame.fill(&tile, jade::GREEN);
            } else {
                self.frame.stroke(&tile, solid(jade::LINE, f.max(0.8)));
            }
            let (cx, cy, arm) = (at + button / 2.0, y + head / 2.0, 6.0 * f);
            let stroke = (1.6 * f).max(1.0);
            match mark {
                Mark::Cross => {
                    for sign in [1.0, -1.0] {
                        self.polyline(
                            &[
                                (cx - arm * 0.7, cy - sign * arm * 0.7),
                                (cx + arm * 0.7, cy + sign * arm * 0.7),
                            ],
                            jade::TEXT,
                            stroke,
                            true,
                        );
                    }
                }
                Mark::Back | Mark::Next => {
                    let way = if mark == Mark::Next { 1.0 } else { -1.0 };
                    self.polyline(&[(cx - arm, cy), (cx + arm, cy)], jade::TEXT, stroke, true);
                    self.polyline(
                        &[
                            (cx + way * arm * 0.3, cy - arm * 0.7),
                            (cx + way * arm, cy),
                            (cx + way * arm * 0.3, cy + arm * 0.7),
                        ],
                        jade::TEXT,
                        stroke,
                        true,
                    );
                }
                Mark::Tick => {
                    self.tick(cx - arm, cy - arm, 2.0 * arm, jade::TEXT, 2.4, false);
                }
            }
        }
        // The thin line under each row of a page.
        let rule = |pen: &mut Self, at: f32| {
            pen.frame.fill_rectangle(
                Point::new(x, y + at * h),
                Size::new(w, f.max(0.6)),
                jade::LINE,
            );
        };
        let centred = |pen: &mut Self, words: &str, at: f32| {
            pen.jade_line(
                x,
                y,
                w,
                words,
                None,
                at * h,
                size,
                font::REGULAR,
                jade::TEXT,
            );
        };
        let running = |pen: &mut Self, words: &str, at: f32| {
            pen.jade_line(
                x,
                y,
                w,
                words,
                Some(pad),
                at * h,
                size,
                font::REGULAR,
                jade::TEXT,
            );
        };
        // A value is centred while it fits, and runs off the edge when not.
        let fits = |words: &str| words.chars().count() as f32 * size * 0.56 < w * 0.96;
        let value = |pen: &mut Self, words: &str, at: f32| {
            if fits(words) {
                centred(pen, words, at);
            } else {
                running(pen, words, at);
            }
        };
        match page {
            Jd::Home => {}
            Jd::Pin { entered, digit } => {
                // Six boxes: a star a digit in, the green one under the
                // cursor with its digit between two arrows, the rest empty.
                let cell = 35.0 * f;
                let left = x + (w - 6.0 * cell) / 2.0;
                let (top, tall) = (y + head + 0.14 * (h - head), 0.56 * (h - head));
                for i in 0..6u8 {
                    let slot = Path::rectangle(
                        Point::new(left + i as f32 * cell + 1.5 * f, top),
                        Size::new(cell - 3.0 * f, tall),
                    );
                    let (cx, cy) = (left + (i as f32 + 0.5) * cell, top + tall / 2.0);
                    let big = 22.0 * f;
                    let glyph = |pen: &mut Self, words: &str| {
                        pen.text(
                            words,
                            cx,
                            cy - big * 0.6,
                            big,
                            big * 1.25,
                            font::REGULAR,
                            jade::TEXT,
                            Align::Center,
                        );
                    };
                    if i < entered {
                        self.frame
                            .stroke(&slot, solid(jade::GREEN, (1.6 * f).max(1.0)));
                        glyph(self, "*");
                    } else if i == entered {
                        self.frame.fill(&slot, jade::GREEN);
                        glyph(self, &digit.to_string());
                        let arm = 4.0 * f;
                        for (way, at) in [(-1.0, top + tall * 0.14), (1.0, top + tall * 0.86)] {
                            self.polygon(
                                &[
                                    (cx - arm, at - way * arm * 0.6),
                                    (cx + arm, at - way * arm * 0.6),
                                    (cx, at + way * arm * 0.6),
                                ],
                                jade::TEXT,
                            );
                        }
                    } else {
                        self.frame.stroke(&slot, solid(jade::GREY, f.max(0.8)));
                    }
                }
            }
            Jd::Register => {
                rule(self, 0.28);
                if let Some(name) = &facts.name {
                    value(self, &format!("Name: {name}"), 0.38);
                }
                rule(self, 0.5);
                if let Some(policy) = &facts.policy {
                    // The Jade writes a key's both paths out.
                    let script = policy.replace("/**", "/<0;1>/*");
                    value(self, &format!("Script: {script}"), 0.615);
                }
                rule(self, 0.74);
            }
            Jd::Signer(i) => {
                let signer = facts.signers.get(i as usize).cloned().unwrap_or_default();
                let rows = [
                    format!("Fingerprint: {}", signer.fingerprint),
                    format!("Derivation: {}", signer.derivation),
                    format!("Xpub: {}", signer.xpub),
                    "Path: <0;1>/*".to_string(),
                ];
                for (row, words) in rows.iter().enumerate() {
                    value(self, words, 0.3 + 0.2 * row as f32);
                }
            }
            Jd::Confirm { .. } => {
                if let Some(name) = &facts.name {
                    value(self, &format!("Name: {name}"), 0.34);
                }
                rule(self, 0.47);
            }
            Jd::Output => {
                rule(self, 0.28);
                if let Some((_, to)) = &facts.payment {
                    running(self, &format!("To: {to}"), 0.38);
                }
                rule(self, 0.5);
                let amount = facts
                    .pay_sats
                    .map(jade_amount)
                    .or_else(|| facts.payment.as_ref().map(|(amount, _)| amount.clone()))
                    .unwrap_or_default();
                self.jade_amount_row(x, y, w, h, size, &amount, 0.615, 0.19);
                rule(self, 0.74);
            }
            Jd::Fee { .. } => {
                rule(self, 0.28);
                let fee = facts
                    .fee_sats
                    .map(jade_amount)
                    .or_else(|| facts.fee.clone())
                    .unwrap_or_default();
                self.jade_line(
                    x,
                    y,
                    w,
                    "Fee:",
                    Some(0.02 * w),
                    0.38 * h,
                    size,
                    font::REGULAR,
                    jade::TEXT,
                );
                self.jade_amount_row(x, y, w, h, size, &fee, 0.38, 0.3);
                rule(self, 0.5);
            }
            Jd::Address { .. } => {
                let shown = facts.address.clone().unwrap_or_default();
                if shape.plus {
                    // Groups of four, four a row.
                    for (row, groups) in walk::groups(&shown, 4).iter().enumerate().take(5) {
                        for (col, group) in groups.split(' ').enumerate() {
                            self.text(
                                group,
                                x + (0.015 + 0.247 * col as f32) * w,
                                y + (0.235 + 0.128 * row as f32) * h,
                                17.0 * f,
                                21.0 * f,
                                font::MEDIUM,
                                jade::TEXT,
                                Align::Left,
                            );
                        }
                    }
                } else {
                    // The address run on, 21 characters a row.
                    let chars: Vec<char> = shown.chars().collect();
                    for (row, line) in chars.chunks(21).enumerate().take(4) {
                        self.text(
                            &line.iter().collect::<String>(),
                            x + 0.015 * w,
                            y + (0.33 + 0.125 * row as f32) * h,
                            15.5 * f,
                            17.0 * f,
                            font::MEDIUM,
                            jade::TEXT,
                            Align::Left,
                        );
                    }
                }
            }
        }
    }

    /// An amount in the middle of its row, "BTC" at the right end.
    #[allow(clippy::too_many_arguments)]
    fn jade_amount_row(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        size: f32,
        amount: &str,
        at: f32,
        left: f32,
    ) {
        let (figure, unit) = amount.split_once(' ').unwrap_or((amount, ""));
        self.jade_line(
            x,
            y,
            w,
            figure,
            Some(left * w),
            at * h,
            size,
            font::REGULAR,
            jade::TEXT,
        );
        self.text(
            unit,
            x + 0.86 * w,
            y + at * h - size * 0.625,
            size,
            size * 1.25,
            font::REGULAR,
            jade::TEXT,
            Align::Center,
        );
    }

    /// The Jade at rest: its session and its camera, and "Active" under
    /// them.
    fn jade_home(&mut self, x: f32, y: f32, w: f32, h: f32, f: f32) {
        let size = 17.0 * f;
        self.text(
            "Jade",
            x + 0.03 * w,
            y + 0.05 * h,
            15.0 * f,
            19.0 * f,
            font::MEDIUM,
            jade::TEXT,
            Align::Left,
        );
        let (top, tall) = (y + 0.3 * h, 0.46 * h);
        self.frame.fill_rectangle(
            Point::new(x + 0.006 * w, top),
            Size::new(0.635 * w, tall),
            jade::GREEN,
        );
        self.frame.fill_rectangle(
            Point::new(x + 0.67 * w, top),
            Size::new(0.33 * w, tall),
            jade::TILE,
        );
        // The power mark over "Session".
        let (px, py, pr) = (x + 0.07 * w, top + tall * 0.3, 6.5 * f);
        self.frame.stroke(
            &Path::circle(Point::new(px, py), pr),
            solid(jade::TEXT, (1.4 * f).max(1.0)),
        );
        self.frame.fill_rectangle(
            Point::new(px - 2.0 * f, py - pr - f),
            Size::new(4.0 * f, pr),
            jade::GREEN,
        );
        self.polyline(
            &[(px, py - pr - f), (px, py - f)],
            jade::TEXT,
            (1.4 * f).max(1.0),
            true,
        );
        self.text(
            "Session",
            x + 0.03 * w,
            top + tall * 0.56,
            size,
            size * 1.25,
            font::REGULAR,
            jade::TEXT,
            Align::Left,
        );
        // The camera's tile runs off the screen's edge, its words with it.
        self.text(
            "Scan Q",
            x + 0.7 * w,
            top + tall * 0.56,
            size,
            size * 1.25,
            font::REGULAR,
            jade::TEXT,
            Align::Left,
        );
        self.frame.fill(
            &Path::circle(Point::new(x + 0.04 * w, y + 0.9 * h), 3.6 * f),
            jade::GREEN,
        );
        self.text(
            "Active",
            x + 0.09 * w,
            y + 0.9 * h - 9.0 * f,
            14.0 * f,
            18.0 * f,
            font::REGULAR,
            jade::TEXT,
            Align::Left,
        );
    }
}

/// An amount as a Jade prints it: eight decimals, then "BTC".
fn jade_amount(sats: u64) -> String {
    format!("{}.{:08} BTC", sats / 100_000_000, sats % 100_000_000)
}
