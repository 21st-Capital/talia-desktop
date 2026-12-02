//! The Coldcards, drawn (decided 2026-12-01): the Q with its keyboard and
//! colour screen, the keypad models (Mk4, Mk5) with their OLED, in the
//! proportions of Coinkite's own simulator, and each page as the device
//! prints it (Edge 6.6.2). The words on a drawn screen are the device's own.

use iced::{
    widget::canvas::{Path, Stroke},
    Color, Point, Size,
};

use super::{
    across,
    pages::Spot,
    rect,
    script::{Control, Page, Shot},
    solid, two,
    walk::{self, Cc, Key, Row, Story, Style},
    Align, Facts, Pen,
};
use crate::{
    component::device::palette::{coldcard as cc, sheen},
    font,
};

/// The Q: its height, its corner, the keyboard's panel, the screen's frame
/// and glass (x, y, w, h), in units of its width (the simulator's picture
/// is 518 by 853).
pub(super) const Q_H: f32 = 853.0 / 518.0;
const Q_R: f32 = 0.058;
const Q_PANEL: f32 = 372.0 / 518.0;
const Q_FRAME: [f32; 4] = [70.0 / 518.0, 65.0 / 518.0, 400.0 / 518.0, 295.0 / 518.0];
const Q_GLASS: [f32; 4] = [88.0 / 518.0, 86.0 / 518.0, 349.0 / 518.0, 262.0 / 518.0];
/// The keyboard, in the picture's own pixels: the four letter rows' middles,
/// the first key's middle and the step to the next.
const Q_ROWS: [f32; 4] = [528.0, 590.0, 648.0, 705.0];
const Q_FIRST: f32 = 48.0;
const Q_STEP: f32 = 47.2;
/// A character of the Q's screen, in its own pixels: 33 to a row, clear
/// of the bar at its right edge.
const Q_CELL: f32 = 9.1;
const Q_LETTERS: [&str; 4] = ["1234567890", "QWERTYUIOP", "ASDFGHJKL'", "ZXCVBNM,./"];

/// The keypad models: height and corner, the glass (x, y, w, h), where the
/// keypad's panel starts, the keys' columns, rows and radius, in units of
/// the width (283 by 495 in the simulator's picture).
pub(super) const MK4_H: f32 = 495.0 / 283.0;
const MK4_R: f32 = 0.05;
const MK4_GLASS: [f32; 4] = [0.067, 0.2, 0.52, 0.295];
const MK4_PANEL: f32 = 185.0 / 283.0;
const MK4_COLS: [f32; 3] = [0.216, 0.477, 0.746];
const MK4_ROWS: [f32; 4] = [0.813, 1.078, 1.343, 1.6];
const MK4_KEY: f32 = 0.1;
const MK4_LEGENDS: [&str; 12] = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "", "0", ""];

/// The two words the simulator shows for its PIN: every Coldcard has its
/// own pair for its own PIN.
const WORDS: [&str; 2] = ["eyebrow", "coin"];

impl Pen<'_> {
    /// A code as a screen shows it: its three corner marks, the rest filled
    /// from `seed`, so a moving code changes from frame to frame. Not a
    /// code a camera reads.
    pub(super) fn code(&mut self, x: f32, y: f32, side: f32, seed: u32, ink: Color, paper: Color) {
        const N: usize = 25;
        self.frame
            .fill_rectangle(Point::new(x, y), Size::new(side, side), paper);
        let quiet = side * 0.06;
        let m = (side - 2.0 * quiet) / N as f32;
        let finder = |col: usize, row: usize| {
            let corner = |c: usize, r: usize| c < 7 && r < 7;
            let (c, r) = if corner(col, row) {
                (col, row)
            } else if corner(N - 1 - col, row) {
                (N - 1 - col, row)
            } else if corner(col, N - 1 - row) {
                (col, N - 1 - row)
            } else {
                return None;
            };
            let ring = c == 0 || r == 0 || c == 6 || r == 6;
            let eye = (2..=4).contains(&c) && (2..=4).contains(&r);
            Some(ring || eye)
        };
        for row in 0..N {
            for col in 0..N {
                let near = |a: usize| !(8..=N - 9).contains(&a);
                let dark = match finder(col, row) {
                    Some(dark) => dark,
                    // The quiet line round each corner mark.
                    None if (near(col) && row < 8) || (col < 8 && near(row)) => false,
                    None => {
                        let mut h = (col as u32)
                            .wrapping_mul(0x9E37_79B1)
                            .wrapping_add((row as u32).wrapping_mul(0x85EB_CA77))
                            .wrapping_add(seed.wrapping_mul(0xC2B2_AE3D));
                        h ^= h >> 15;
                        h = h.wrapping_mul(0x2C1B_3C6D);
                        h ^= h >> 12;
                        h & 1 == 1
                    }
                };
                if dark {
                    self.frame.fill_rectangle(
                        Point::new(x + quiet + col as f32 * m, y + quiet + row as f32 * m),
                        Size::new(m + 0.3, m + 0.3),
                        ink,
                    );
                }
            }
        }
    }

    /// One of a Coldcard's keys: its cap, then its legend.
    #[allow(clippy::too_many_arguments)]
    fn cc_key(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, legend: &str, size: f32) {
        let cap = rect(x, y, w, h, r);
        self.frame
            .fill(&cap, across(x, y, w, h, 0.2, 1.0, &two(cc::KEY)));
        self.frame.stroke(&cap, solid(cc::KEY_EDGE, 0.6));
        if !legend.is_empty() {
            self.text(
                legend,
                x + w / 2.0,
                y + h / 2.0 - size * 0.62,
                size,
                size * 1.25,
                font::MEDIUM,
                cc::LEGEND,
                Align::Center,
            );
        }
    }

    // ─── The Coldcard Q ──────────────────────────────────────────────────────

    pub(super) fn coldcard_q(&mut self, u: f32, shot: &Shot, facts: &Facts, lit: bool) {
        let h = Q_H * u;
        let p = u / 518.0;
        // The smoked case, the black board under it, the keyboard's panel.
        let body = rect(0.0, 0.0, u, h, Q_R * u);
        self.frame
            .fill(&body, across(0.0, 0.0, u, h, 0.5, 1.0, &two(cc::CASE)));
        let inset = 0.022 * u;
        self.frame.fill(
            &rect(
                inset,
                inset,
                u - 2.0 * inset,
                h - 2.0 * inset,
                Q_R * u - inset,
            ),
            cc::BOARD,
        );
        self.frame.fill(
            &rect(
                inset,
                Q_PANEL * u,
                u - 2.0 * inset,
                h - Q_PANEL * u - inset,
                0.04 * u,
            ),
            across(
                0.0,
                Q_PANEL * u,
                u,
                h - Q_PANEL * u,
                0.3,
                1.0,
                &two(cc::PANEL),
            ),
        );
        self.frame.stroke(
            &rect(0.5, 0.5, u - 1.0, h - 1.0, Q_R * u),
            solid(sheen(cc::EDGE), 1.0),
        );
        // The maker's name and the model, in the board's amber.
        self.text(
            "COLDCARD",
            48.0 * p,
            22.0 * p,
            24.0 * p,
            30.0 * p,
            font::MONO,
            cc::AMBER,
            Align::Left,
        );
        self.text(
            "Q",
            256.0 * p,
            18.0 * p,
            40.0 * p,
            46.0 * p,
            font::BOLD,
            cc::AMBER,
            Align::Center,
        );
        // The screen: its metal frame, then the glass.
        let [fx, fy, fw, fh] = Q_FRAME.map(|k| k * u);
        self.frame.fill(
            &rect(fx, fy, fw, fh, 0.012 * u),
            across(fx, fy, fw, fh, 0.6, 1.0, &two(cc::FRAME)),
        );
        let [gx, gy, gw, gh] = Q_GLASS.map(|k| k * u);
        self.frame.fill(&rect(gx, gy, gw, gh, 0.008 * u), cc::GLASS);
        // The keys over the letters: power and NFC, QR and tab, the four
        // arrows, CANCEL over ENTER.
        let key_r = 7.0 * p;
        let small = 15.0 * p;
        let top = |x0: f32, x1: f32, row: usize| {
            let y = [399.0, 449.0][row] * p;
            (x0 * p, y, (x1 - x0) * p, 38.0 * p)
        };
        for (x0, x1, row, legend) in [
            (30.0, 75.0, 0, ""),
            (86.0, 135.0, 0, "QR"),
            (385.0, 490.0, 0, "CANCEL"),
            (30.0, 75.0, 1, "NFC"),
            (86.0, 135.0, 1, ""),
            (385.0, 490.0, 1, "ENTER"),
        ] {
            let (x, y, w, h) = top(x0, x1, row);
            self.cc_key(x, y, w, h, key_r, legend, small);
        }
        // The power mark and the tab arrow.
        let (px, py) = (52.5 * p, 418.0 * p);
        self.frame.stroke(
            &Path::circle(Point::new(px, py), 9.0 * p),
            solid(cc::LEGEND, 1.6 * p),
        );
        self.frame.fill_rectangle(
            Point::new(px - 2.2 * p, py - 13.0 * p),
            Size::new(4.4 * p, 9.0 * p),
            cc::KEY[1],
        );
        self.polyline(
            &[(px, py - 12.0 * p), (px, py - 3.0 * p)],
            cc::LEGEND,
            1.8 * p,
            true,
        );
        let (tx, ty) = (110.5 * p, 468.0 * p);
        self.polyline(
            &[(tx - 9.0 * p, ty), (tx + 7.0 * p, ty)],
            cc::LEGEND,
            1.6 * p,
            true,
        );
        self.polyline(
            &[
                (tx + 2.0 * p, ty - 5.0 * p),
                (tx + 7.0 * p, ty),
                (tx + 2.0 * p, ty + 5.0 * p),
            ],
            cc::LEGEND,
            1.6 * p,
            true,
        );
        let arrows = [
            (150.0, 422.0, 60.0, 53.0, true),
            (226.0, 405.0, 66.0, 37.0, false),
            (226.0, 460.0, 66.0, 38.0, false),
            (308.0, 422.0, 60.0, 53.0, true),
        ];
        for (x, y, w, h, upright) in arrows {
            let (x, y, w, h) = (x * p, y * p, w * p, h * p);
            self.cc_key(x, y, w, h, 10.0 * p, "", small);
            let (cx, cy) = (x + w / 2.0, y + h / 2.0);
            let mark = if upright {
                [(cx, cy - 6.0 * p), (cx, cy + 6.0 * p)]
            } else {
                [(cx - 7.0 * p, cy), (cx + 7.0 * p, cy)]
            };
            self.polyline(&mark, cc::LEGEND, 1.8 * p, true);
        }
        // The four rows of letters.
        let letter = |col: usize, row: usize| {
            (
                (Q_FIRST + col as f32 * Q_STEP - 19.0) * p,
                (Q_ROWS[row] - 20.0) * p,
                38.0 * p,
                40.0 * p,
            )
        };
        for (row, legends) in Q_LETTERS.iter().enumerate() {
            for (col, legend) in legends.chars().enumerate() {
                let (x, y, w, h) = letter(col, row);
                self.cc_key(x, y, w, h, key_r, &legend.to_string(), 19.0 * p);
            }
        }
        // The lamp, SHIFT, the space bar, SYM and the delete key.
        for (x0, x1, legend) in [
            (28.0, 70.0, ""),
            (95.0, 180.0, "SHIFT"),
            (192.0, 327.0, ""),
            (338.0, 425.0, "SYM"),
            (440.0, 490.0, ""),
        ] {
            self.cc_key(
                x0 * p,
                740.0 * p,
                (x1 - x0) * p,
                40.0 * p,
                key_r,
                legend,
                small,
            );
        }
        if lit {
            self.lit(0.0, 0.0, u, h, Q_R * u);
        }
        // The page, on the screen's own 320 by 240.
        let f = gw / 320.0;
        let (sx, sy) = (gx, gy + (gh - 240.0 * f) / 2.0);
        self.q_screen(sx, sy, f, shot, facts);
        for hint in &shot.hints {
            let Control::Key(key) = hint.control else {
                continue;
            };
            let boxed = |(x, y, w, h): (f32, f32, f32, f32), r: f32| Spot::boxed(x, y, w, h, r);
            let spot = match key {
                Key::Digit(digit) => {
                    let col = if digit == 0 { 9 } else { digit as usize - 1 };
                    boxed(letter(col, 0), key_r)
                }
                Key::Ok => boxed(top(385.0, 490.0, 1), key_r),
                Key::Qr => boxed(top(86.0, 135.0, 0), key_r),
                Key::Down | Key::Page => {
                    let (x, y, w, h, _) = arrows[2];
                    Spot::boxed(x * p, y * p, w * p, h * p, 10.0 * p)
                }
            };
            self.hint(hint, spot);
        }
    }

    /// One row of the Q's type: 34 columns of 320 pixels, 22 pixels a row
    /// under the bar at its top.
    #[allow(clippy::too_many_arguments)]
    fn q_row(&mut self, x: f32, y: f32, f: f32, words: &str, col: f32, row: f32, color: Color) {
        let cell = Q_CELL * f;
        self.text(
            words,
            x + 8.0 * f + col * cell,
            y + (16.0 + row * 22.0) * f,
            cell / 0.6,
            22.0 * f,
            font::MONO,
            color,
            Align::Left,
        );
    }

    /// A row in reverse: an amber bar under black type.
    #[allow(clippy::too_many_arguments)]
    fn q_bar(&mut self, x: f32, y: f32, f: f32, words: &str, col: f32, row: f32) {
        let cell = Q_CELL * f;
        let width = (words.chars().count() as f32 + 2.0) * cell;
        self.frame.fill_rectangle(
            Point::new(
                x + 8.0 * f + (col - 1.0) * cell,
                y + (17.0 + row * 22.0) * f,
            ),
            Size::new(width, 21.0 * f),
            cc::AMBER,
        );
        self.q_row(x, y, f, words, col, row, cc::GLASS);
    }

    fn q_centred(&mut self, x: f32, y: f32, f: f32, words: &str, top: f32) {
        self.text(
            words,
            x + 160.0 * f,
            y + top * f,
            Q_CELL * f / 0.6,
            22.0 * f,
            font::MONO,
            cc::AMBER,
            Align::Center,
        );
    }

    /// The Q's page, in its own 320 by 240 pixels.
    fn q_screen(&mut self, x: f32, y: f32, f: f32, shot: &Shot, facts: &Facts) {
        let Page::Cc(page) = shot.page else {
            return;
        };
        // The bar every page stands under: the keys held, dim, and the
        // plug at its right end.
        self.text(
            "SHIFT SYM CAPS  PASSPHRASE",
            x + 12.0 * f,
            y + 2.0 * f,
            8.5 * f,
            11.0 * f,
            font::REGULAR,
            cc::STATUS,
            Align::Left,
        );
        self.frame.fill(
            &rect(x + 297.0 * f, y + 3.0 * f, 9.0 * f, 6.0 * f, 1.5 * f),
            cc::AMBER,
        );
        self.frame.fill_rectangle(
            Point::new(x + 300.5 * f, y + 9.0 * f),
            Size::new(2.0 * f, 3.0 * f),
            cc::AMBER,
        );
        match page {
            Cc::Pin { second, entered } => {
                self.q_centred(
                    x,
                    y,
                    f,
                    if second {
                        "Enter second part of PIN"
                    } else {
                        "Enter first part of PIN"
                    },
                    62.0,
                );
                // Two boxes, the part being typed bright; a dot a digit and
                // the cursor after them.
                for (i, left) in [68.0, 176.0].into_iter().enumerate() {
                    let active = (i == 1) == second;
                    let tone = if active { cc::AMBER } else { cc::AMBER_DIM };
                    self.frame.stroke(
                        &Path::rectangle(
                            Point::new(x + left * f, y + 102.0 * f),
                            Size::new(84.0 * f, 32.0 * f),
                        ),
                        solid(tone, (1.6 * f).max(1.0)),
                    );
                    let dots = match (i, second) {
                        (0, false) | (1, true) => entered,
                        (0, true) => 2,
                        _ => 0,
                    };
                    for dot in 0..dots {
                        self.frame.fill(
                            &Path::circle(
                                Point::new(x + (left + 20.0 + dot as f32 * 9.0) * f, y + 118.0 * f),
                                2.4 * f,
                            ),
                            tone,
                        );
                    }
                    if active {
                        self.frame.fill_rectangle(
                            Point::new(x + (left + 16.0 + dots as f32 * 9.0) * f, y + 108.0 * f),
                            Size::new(8.0 * f, 20.0 * f),
                            cc::AMBER,
                        );
                    }
                }
                for dot in 0..3 {
                    self.frame.fill(
                        &Path::circle(
                            Point::new(x + (158.0 + dot as f32 * 5.5) * f, y + 118.0 * f),
                            1.4 * f,
                        ),
                        cc::AMBER,
                    );
                }
                if second {
                    self.q_centred(x, y, f, &format!("{}  {}", WORDS[0], WORDS[1]), 172.0);
                }
            }
            Cc::Words => {}
            Cc::Menu { menu, at } => {
                for (i, words) in menu.rows(true).iter().enumerate() {
                    if i == at as usize {
                        self.q_bar(x, y, f, words, 1.0, i as f32);
                    } else {
                        self.q_row(x, y, f, words, 1.0, i as f32, cc::AMBER);
                    }
                    if menu.ticked() == Some(i) {
                        let left = x + (8.0 + (words.chars().count() as f32 + 2.6) * Q_CELL) * f;
                        self.tick(
                            left,
                            y + (18.0 + i as f32 * 22.0) * f,
                            18.0 * f,
                            cc::AMBER,
                            3.4,
                            true,
                        );
                    }
                }
            }
            Cc::Story { story, top } => {
                let rows = walk::story(true, story, facts);
                let (_, shown) = walk::cc_grid(true);
                for (i, row) in rows.iter().skip(top as usize).take(shown).enumerate() {
                    self.q_story_row(x, y, f, row, i as f32);
                }
                // The bar at the right edge: where this screen is in the
                // text.
                let (track, length) = (220.0 * f, rows.len().max(1) as f32);
                let part = (shown as f32 / length).min(1.0);
                if rows.len() > shown {
                    self.frame.fill_rectangle(
                        Point::new(x + 316.0 * f, y + 18.0 * f),
                        Size::new(4.0 * f, track),
                        cc::AMBER_DIM,
                    );
                    self.frame.fill_rectangle(
                        Point::new(
                            x + 316.0 * f,
                            y + 18.0 * f + track * (top as f32 / length).min(1.0 - part),
                        ),
                        Size::new(4.0 * f, track * part),
                        cc::AMBER,
                    );
                }
                if story == Story::Address {
                    // The QR key shows the address as a code.
                    self.frame.stroke(
                        &rect(x + 296.0 * f, y + 20.0 * f, 16.0 * f, 16.0 * f, 3.0 * f),
                        solid(cc::AMBER, f.max(0.8)),
                    );
                }
            }
            Cc::Saved => self.q_centred(x, y, f, "Saved.", 112.0),
            Cc::Scan => {
                // The camera's frame: four corners round a code, the red
                // line sweeping it.
                let (left, top, side) = (104.0, 44.0, 116.0);
                let at = |dx: f32, dy: f32| (x + (left + dx) * f, y + (top + dy) * f);
                for (sx, sy) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
                    let (cx, cy) = (sx * side, sy * side);
                    let (ax, ay) = (26.0 * (1.0 - 2.0 * sx), 26.0 * (1.0 - 2.0 * sy));
                    self.polyline(
                        &[at(cx + ax, cy), at(cx, cy), at(cx, cy + ay)],
                        cc::AMBER,
                        3.0 * f,
                        false,
                    );
                }
                self.code(
                    x + (left + 20.0) * f,
                    y + (top + 20.0) * f,
                    (side - 40.0) * f,
                    7,
                    cc::AMBER,
                    cc::GLASS,
                );
                let sweep = 0.5 - 0.5 * (shot.ms / 380.0).cos();
                let line = y + (top + 14.0 + sweep * (side - 28.0)) * f;
                self.frame.fill_rectangle(
                    Point::new(x + (left + 2.0) * f, line),
                    Size::new((side - 4.0) * f, (3.0 * f).max(1.0)),
                    cc::SCAN,
                );
                self.q_centred(x, y, f, "Scan any QR code, or CANCEL", 194.0);
            }
            Cc::Qr => {
                // The signed transaction, a frame after the other.
                let frame = (shot.ms / 300.0) as u32 % 4;
                self.code(
                    x + 52.0 * f,
                    y + 14.0 * f,
                    216.0 * f,
                    11 + frame,
                    cc::GLASS,
                    cc::PAPER,
                );
                self.frame.fill_rectangle(
                    Point::new(x, y + 234.0 * f),
                    Size::new(320.0 * f * (frame + 1) as f32 / 4.0, 4.0 * f),
                    cc::AMBER,
                );
            }
        }
    }

    fn q_story_row(&mut self, x: f32, y: f32, f: f32, row: &Row, at: f32) {
        match row.style {
            Style::Plain => self.q_row(x, y, f, &row.text, 0.0, at, cc::AMBER),
            Style::Title => self.q_bar(x, y, f, &row.text, 1.0, at),
            Style::Boxed => self.q_bar(x, y, f, &row.text, 2.0, at),
            Style::Rule => {
                let line = y + (20.0 + at * 22.0) * f;
                self.frame.fill_rectangle(
                    Point::new(x + 10.0 * f, line),
                    Size::new(300.0 * f, f.max(0.8)),
                    cc::AMBER,
                );
            }
        }
    }

    // ─── The keypad Coldcards ────────────────────────────────────────────────

    pub(super) fn coldcard_mk4(&mut self, u: f32, shot: &Shot, facts: &Facts, lit: bool) {
        let h = MK4_H * u;
        let body = rect(0.0, 0.0, u, h, MK4_R * u);
        self.frame
            .fill(&body, across(0.0, 0.0, u, h, 0.5, 1.0, &two(cc::MK4_BODY)));
        // The keypad's panel over the lower part of the board.
        self.frame.fill(
            &rect(0.0, MK4_PANEL * u, u, h - MK4_PANEL * u, MK4_R * u),
            across(
                0.0,
                MK4_PANEL * u,
                u,
                h - MK4_PANEL * u,
                0.3,
                1.0,
                &two(cc::PANEL),
            ),
        );
        self.frame.stroke(
            &rect(0.5, 0.5, u - 1.0, h - 1.0, MK4_R * u),
            solid(sheen(cc::EDGE), 1.0),
        );
        self.text(
            "COLDCARD",
            0.04 * u,
            0.055 * u,
            0.078 * u,
            0.1 * u,
            font::MONO,
            cc::AMBER,
            Align::Left,
        );
        self.text(
            "Mk4",
            0.8 * u,
            0.25 * u,
            0.08 * u,
            0.1 * u,
            font::MONO,
            cc::AMBER,
            Align::Center,
        );
        let [gx, gy, gw, gh] = MK4_GLASS.map(|k| k * u);
        self.frame.fill(&rect(gx, gy, gw, gh, 0.01 * u), cc::GLASS);
        self.frame
            .stroke(&rect(gx, gy, gw, gh, 0.01 * u), solid(sheen(0.12), 1.0));
        // Twelve keys: the digits, the cross and the tick.
        let key =
            |cell: usize| Spot::round(MK4_COLS[cell % 3] * u, MK4_ROWS[cell / 3] * u, MK4_KEY * u);
        for (cell, legend) in MK4_LEGENDS.iter().enumerate() {
            let spot = key(cell);
            let cap = Path::circle(Point::new(spot.x, spot.y), spot.r);
            self.frame.fill(&cap, cc::MK4_KEY);
            self.frame.stroke(&cap, solid(sheen(0.06), 1.0));
            let size = 0.11 * u;
            let mark = 0.036 * u;
            match cell {
                9 => {
                    for sign in [1.0, -1.0] {
                        self.polyline(
                            &[
                                (spot.x - mark, spot.y - sign * mark),
                                (spot.x + mark, spot.y + sign * mark),
                            ],
                            cc::LEGEND,
                            0.012 * u,
                            true,
                        );
                    }
                }
                11 => self.tick(
                    spot.x - 0.05 * u,
                    spot.y - 0.05 * u,
                    0.1 * u,
                    cc::LEGEND,
                    2.6,
                    false,
                ),
                _ => self.text(
                    legend,
                    spot.x,
                    spot.y - size * 0.62,
                    size,
                    size * 1.25,
                    font::MONO,
                    cc::LEGEND,
                    Align::Center,
                ),
            }
            // The marks that page and move: under the 8, beside the 9.
            let chevron = match cell {
                7 => Some([(-0.02, 0.066), (0.0, 0.082), (0.02, 0.066)]),
                8 => Some([(0.056, -0.02), (0.072, 0.0), (0.056, 0.02)]),
                _ => None,
            };
            if let Some(points) = chevron {
                let points = points.map(|(dx, dy)| (spot.x + dx * u, spot.y + dy * u));
                self.polyline(&points, cc::LEGEND, 0.009 * u, true);
            }
        }
        if lit {
            self.lit(0.0, 0.0, u, h, MK4_R * u);
        }
        // The page, on the OLED's own 128 by 64.
        let f = (gw - 0.03 * u) / 128.0;
        self.mk4_screen(gx + 0.015 * u, gy + (gh - 64.0 * f) / 2.0, f, shot, facts);
        for hint in &shot.hints {
            let Control::Key(pressed) = hint.control else {
                continue;
            };
            let spot = match pressed {
                Key::Digit(0) => key(10),
                Key::Digit(digit) => key(digit as usize - 1),
                Key::Ok => key(11),
                Key::Down => key(7),
                Key::Page => key(8),
                Key::Qr => continue,
            };
            self.hint(hint, spot);
        }
    }

    /// One row of the OLED's type: 16 pixels a row, 17 columns.
    #[allow(clippy::too_many_arguments)]
    fn mk4_row(&mut self, x: f32, y: f32, f: f32, words: &str, left: f32, top: f32, scale: f32) {
        self.text(
            words,
            x + left * f,
            y + top * f,
            11.2 * f * scale,
            16.0 * f,
            font::MONO,
            cc::OLED,
            Align::Left,
        );
    }

    fn mk4_centred(&mut self, x: f32, y: f32, f: f32, words: &str, top: f32, size: f32) {
        self.text(
            words,
            x + 64.0 * f,
            y + top * f,
            size * f,
            size * 1.3 * f,
            font::MONO,
            cc::OLED,
            Align::Center,
        );
    }

    /// The keypad models' page, in the OLED's own 128 by 64 pixels.
    fn mk4_screen(&mut self, x: f32, y: f32, f: f32, shot: &Shot, facts: &Facts) {
        let Page::Cc(page) = shot.page else {
            return;
        };
        let footer = |pen: &mut Self, words: &str| pen.mk4_centred(x, y, f, words, 54.0, 6.4);
        match page {
            Cc::Pin { second, entered } => {
                self.mk4_centred(
                    x,
                    y,
                    f,
                    if second {
                        "Enter rest of PIN"
                    } else {
                        "Enter PIN Prefix"
                    },
                    4.0,
                    11.0,
                );
                // A filled box a digit, an empty one after them.
                let boxes = entered as usize + 1;
                let left = 64.0 - boxes as f32 * 9.0;
                for i in 0..boxes {
                    let cell = Path::rectangle(
                        Point::new(x + (left + i as f32 * 18.0 + 2.0) * f, y + 28.0 * f),
                        Size::new(14.0 * f, 16.0 * f),
                    );
                    if i < entered as usize {
                        self.frame.fill(&cell, cc::OLED);
                    } else {
                        self.frame.stroke(&cell, solid(cc::OLED, f.max(0.8)));
                    }
                }
                footer(self, "X to CANCEL, or OK to CONTINUE");
            }
            Cc::Words => {
                self.mk4_centred(x, y, f, "Recognize these?", 0.0, 11.0);
                self.mk4_row(x, y, f, WORDS[0], 18.0, 15.0, 1.25);
                self.mk4_row(x, y, f, WORDS[1], 18.0, 33.0, 1.25);
                footer(self, "X to CANCEL, or OK to CONTINUE");
            }
            Cc::Menu { menu, at } => {
                // Four rows show: the menu scrolls to keep the chosen one in.
                let rows = menu.rows(false);
                let first = (at as usize + 1).saturating_sub(4);
                for (i, words) in rows.iter().enumerate().skip(first).take(4) {
                    // A row too long for the screen is cut at its edge.
                    let words: String = words.chars().take(17).collect();
                    let words = words.as_str();
                    let top = (i - first) as f32 * 16.0;
                    if i == at as usize {
                        self.frame.fill_rectangle(
                            Point::new(x, y + top * f),
                            Size::new(121.0 * f, 15.0 * f),
                            cc::OLED,
                        );
                        self.polyline(
                            &[
                                (x + 2.0 * f, y + (top + 3.5) * f),
                                (x + 6.0 * f, y + (top + 7.5) * f),
                                (x + 2.0 * f, y + (top + 11.5) * f),
                            ],
                            cc::GLASS,
                            1.8 * f,
                            false,
                        );
                        self.text(
                            words,
                            x + 10.0 * f,
                            y + top * f,
                            10.6 * f,
                            16.0 * f,
                            font::MONO,
                            cc::GLASS,
                            Align::Left,
                        );
                    } else {
                        self.text(
                            words,
                            x + 10.0 * f,
                            y + top * f,
                            10.6 * f,
                            16.0 * f,
                            font::MONO,
                            cc::OLED,
                            Align::Left,
                        );
                    }
                    if menu.ticked() == Some(i) {
                        let ink = if i == at as usize {
                            cc::GLASS
                        } else {
                            cc::OLED
                        };
                        self.tick(x + 106.0 * f, y + (top + 2.0) * f, 12.0 * f, ink, 3.0, true);
                    }
                }
            }
            Cc::Story { story, top } => {
                let rows = walk::story(false, story, facts);
                let (_, shown) = walk::cc_grid(false);
                for (i, row) in rows.iter().skip(top as usize).take(shown).enumerate() {
                    let at = i as f32 * 16.0;
                    match row.style {
                        Style::Plain => self.mk4_row(x, y, f, &row.text, 0.0, at, 1.0),
                        Style::Title => self.mk4_row(x, y, f, &row.text, 0.0, at - 1.0, 1.3),
                        Style::Boxed => self.mk4_row(x, y, f, &row.text, 10.0, at, 1.0),
                        Style::Rule => self.frame.fill_rectangle(
                            Point::new(x, y + (at + 4.0) * f),
                            Size::new(118.0 * f, f.max(0.8)),
                            cc::OLED,
                        ),
                    }
                }
                // The dotted bar at the right edge, its thumb where the
                // screen is in the text.
                if rows.len() > shown {
                    let length = rows.len() as f32;
                    let part = (shown as f32 / length).min(1.0);
                    self.frame.stroke(
                        &Path::line(
                            Point::new(x + 126.5 * f, y),
                            Point::new(x + 126.5 * f, y + 64.0 * f),
                        ),
                        Stroke {
                            line_dash: iced::widget::canvas::LineDash {
                                segments: &[1.0, 2.0],
                                offset: 0,
                            },
                            ..solid(cc::OLED, f.max(0.8))
                        },
                    );
                    self.frame.fill_rectangle(
                        Point::new(
                            x + 124.5 * f,
                            y + 64.0 * f * (top as f32 / length).min(1.0 - part),
                        ),
                        Size::new(3.5 * f, 64.0 * f * part),
                        cc::OLED,
                    );
                }
            }
            Cc::Saved => self.mk4_centred(x, y, f, "Saved.", 22.0, 14.0),
            Cc::Scan | Cc::Qr => {}
        }
    }
}
