//! The Krux, drawn (decided 2026-12-01): one drawing for every board it
//! runs on, as its own simulator shows it: a dark slab, its camera over
//! its screen. Each page as the firmware draws it (26.09.0): a menu with
//! its chosen row white, a question over No and Yes, a code, a review.
//! The row or the answer to choose is ringed on the screen itself: a board
//! with buttons moves to it and enters, one with a touchscreen taps it.

use iced::{widget::canvas::Path, Color, Point, Size};

use super::{
    across,
    pages::Spot,
    rect,
    script::{Control, Page, Shot},
    sheen_stops, solid, two,
    walk::{self, Kx, KxMenu},
    Align, Facts, Pen,
};
use crate::{component::device::palette::krux as kx, font};

/// The slab: its height and corner, its camera (y, r) and its screen
/// (x, y, w), in units of its width (404 by 679 in the simulator, the
/// screen 320 by 480 from 42, 99).
pub(super) const H: f32 = 679.0 / 404.0;
const R: f32 = 0.1;
const LENS: (f32, f32) = (30.0 / 404.0, 0.02);
const SCREEN: [f32; 3] = [42.0 / 404.0, 99.0 / 404.0, 320.0 / 404.0];

/// The screen's type: its pixels are 8 by 14 a character; drawn a little
/// larger than life, so a page can be read at the drawing's size.
const TYPE: f32 = 18.5;
const ROW: f32 = 20.0;

/// An amount as the Krux prints it: "0.00 030 000", after a bitcoin sign.
fn amount(sats: u64) -> String {
    let frac = sats % 100_000_000;
    format!(
        "{}.{:02} {:03} {:03}",
        sats / 100_000_000,
        frac / 1_000_000,
        frac / 1_000 % 1_000,
        frac % 1_000
    )
}

/// A key's path as the Krux writes it: "m/48h/1h/0h/2h".
fn hardened(path: &str) -> String {
    path.replace('\'', "h")
}

/// A long key shortened as the Krux shortens it: its ends round two dots.
fn shortened(key: &str) -> String {
    let chars: Vec<char> = key.chars().collect();
    if chars.len() <= 22 {
        return key.to_string();
    }
    let head: String = chars[..9].iter().collect();
    let tail: String = chars[chars.len() - 9..].iter().collect();
    format!("{head}..{tail}")
}

impl Pen<'_> {
    pub(super) fn krux(&mut self, u: f32, shot: &Shot, facts: &Facts, lit: bool) {
        let h = H * u;
        let body = rect(0.0, 0.0, u, h, R * u);
        self.frame
            .fill(&body, across(0.0, 0.0, u, h, 0.5, 1.0, &two(kx::BODY)));
        let inset = 0.035 * u;
        self.frame.fill(
            &rect(
                inset,
                inset,
                u - 2.0 * inset,
                h - 2.0 * inset,
                R * u - inset,
            ),
            kx::GLASS,
        );
        self.frame.stroke(
            &rect(0.5, 0.5, u - 1.0, h - 1.0, R * u),
            iced::widget::canvas::Stroke {
                style: iced::widget::canvas::Gradient::from(across(
                    0.0,
                    0.0,
                    u,
                    h,
                    0.0,
                    1.0,
                    &sheen_stops(kx::SHEEN, 0.4),
                ))
                .into(),
                width: 1.0,
                ..iced::widget::canvas::Stroke::default()
            },
        );
        // The camera.
        let lens = Point::new(u / 2.0, LENS.0 * u);
        self.frame.fill(&Path::circle(lens, LENS.1 * u), kx::LENS);
        self.frame
            .fill(&Path::circle(lens, LENS.1 * u * 0.45), kx::GLASS);
        if lit {
            self.lit(0.0, 0.0, u, h, R * u);
        }
        let [sx, sy, sw] = SCREEN.map(|k| k * u);
        let spot = self.krux_screen(sx, sy, sw / 320.0, shot, facts);
        if let Some(spot) = spot {
            for hint in &shot.hints {
                if hint.control == Control::Item {
                    self.hint(hint, spot);
                }
            }
        }
    }

    /// A row of the Krux's type, centred on the screen.
    fn kx_row(&mut self, x: f32, y: f32, f: f32, words: &str, top: f32, color: Color) {
        self.text(
            words,
            x + 160.0 * f,
            y + top * f,
            TYPE * f,
            ROW * f,
            font::MONO,
            color,
            Align::Center,
        );
    }

    /// Rows stacked from `top`; the next row's top.
    fn kx_rows(&mut self, x: f32, y: f32, f: f32, rows: &[(String, Color)], top: f32) -> f32 {
        for (i, (words, color)) in rows.iter().enumerate() {
            self.kx_row(x, y, f, words, top + i as f32 * ROW, *color);
        }
        top + rows.len() as f32 * ROW
    }

    /// An address in groups of four, white and cyan in turn, `per_row`
    /// groups a row; the next row's top.
    fn kx_address(&mut self, x: f32, y: f32, f: f32, address: &str, top: f32) -> f32 {
        let per_row = 5;
        let cell = TYPE * 0.6 * f;
        let rows = walk::groups(address, per_row);
        for (row, groups) in rows.iter().enumerate() {
            let width = groups.chars().count() as f32 * cell;
            let mut left = x + 160.0 * f - width / 2.0;
            for (i, group) in groups.split(' ').enumerate() {
                let color = if (row * per_row + i) % 2 == 0 {
                    kx::CYAN
                } else {
                    kx::TEXT
                };
                self.text(
                    group,
                    left,
                    y + (top + row as f32 * ROW) * f,
                    TYPE * f,
                    ROW * f,
                    font::MONO,
                    color,
                    Align::Left,
                );
                left += (group.chars().count() as f32 + 1.0) * cell;
            }
        }
        top + rows.len() as f32 * ROW
    }

    /// "No" and "Yes" under a question, Yes chosen: its place, to ring.
    fn kx_answers(&mut self, x: f32, y: f32, f: f32, top: f32) -> Spot {
        self.text(
            "No",
            x + 80.0 * f,
            y + top * f,
            TYPE * f,
            ROW * f,
            font::MONO,
            kx::RED,
            Align::Center,
        );
        let (left, width, tall) = (x + 166.0 * f, 136.0 * f, 30.0 * f);
        let frame_top = y + (top - 5.0) * f;
        self.frame.stroke(
            &Path::rectangle(Point::new(left, frame_top), Size::new(width, tall)),
            solid(kx::GREEN, f.max(0.8)),
        );
        self.text(
            "Yes",
            left + width / 2.0,
            y + top * f,
            TYPE * f,
            ROW * f,
            font::MONO,
            kx::GREEN,
            Align::Center,
        );
        Spot::boxed(left, frame_top, width, tall, 3.0 * f)
    }

    /// A bitcoin sign and an amount, centred as one row.
    fn kx_amount(&mut self, x: f32, y: f32, f: f32, label: &str, sats: u64, top: f32) {
        let cell = TYPE * 0.6 * f;
        let figure = amount(sats);
        let lead = if label.is_empty() {
            String::new()
        } else {
            format!("{label} ")
        };
        let count = (lead.chars().count() + 2 + figure.chars().count()) as f32;
        let left = x + 160.0 * f - count * cell / 2.0;
        let line = y + top * f;
        self.text(
            &lead,
            left,
            line,
            TYPE * f,
            ROW * f,
            font::MONO,
            kx::CYAN,
            Align::Left,
        );
        let sign = left + lead.chars().count() as f32 * cell;
        self.bitcoin(sign + cell * 0.6, line + 1.5 * f, TYPE * f, kx::TEXT);
        self.text(
            &figure,
            sign + 2.0 * cell,
            line,
            TYPE * f,
            ROW * f,
            font::MONO,
            kx::TEXT,
            Align::Left,
        );
    }

    /// The Krux's page, in its screen's own 320 by 480 pixels; the place
    /// of what is chosen on it.
    fn krux_screen(&mut self, x: f32, y: f32, f: f32, shot: &Shot, facts: &Facts) -> Option<Spot> {
        let Page::Krux(page) = shot.page else {
            return None;
        };
        let white = |words: &str| (words.to_string(), kx::TEXT);
        match page {
            Kx::Menu { menu, at } => {
                // The bar at the top: the network, once a seed is in.
                self.frame.fill_rectangle(
                    Point::new(x, y),
                    Size::new(320.0 * f, 28.0 * f),
                    kx::BAR,
                );
                if menu.bar() {
                    self.text(
                        if facts.testnet { "Test" } else { "Main" },
                        x + 14.0 * f,
                        y + 5.0 * f,
                        TYPE * f,
                        ROW * f,
                        font::MONO,
                        if facts.testnet { kx::GREEN } else { kx::CYAN },
                        Align::Left,
                    );
                }
                self.frame.fill(
                    &rect(x + 292.0 * f, y + 9.0 * f, 18.0 * f, 10.0 * f, 2.0 * f),
                    kx::GREEN,
                );
                // The wallet's settings in their box, over their menu.
                let mut top = 28.0;
                if let KxMenu::Wallet { set } = menu.settings(at) {
                    let rows = wallet_box(set, facts);
                    let tall = rows.len() as f32 * ROW + 12.0;
                    self.frame.fill(
                        &rect(x + 6.0 * f, y + 36.0 * f, 308.0 * f, tall * f, 8.0 * f),
                        kx::BAR,
                    );
                    self.kx_rows(x, y, f, &rows, 42.0);
                    top = 36.0 + tall + 6.0;
                }
                let rows = menu.rows(facts.testnet);
                let slot = (474.0 - top) / rows.len() as f32;
                let mut chosen = None;
                for (i, words) in rows.iter().enumerate() {
                    let middle = top + slot * (i as f32 + 0.5);
                    if i == at as usize {
                        let tall = slot.min(46.0);
                        let bar = (x + 20.0 * f, y + (middle - tall / 2.0) * f);
                        self.frame.fill_rectangle(
                            Point::new(bar.0, bar.1),
                            Size::new(280.0 * f, tall * f),
                            kx::TEXT,
                        );
                        chosen = Some(Spot::boxed(bar.0, bar.1, 280.0 * f, tall * f, 3.0 * f));
                        self.kx_row(x, y, f, words, middle - ROW / 2.0, kx::GLASS);
                    } else {
                        self.kx_row(x, y, f, words, middle - ROW / 2.0, kx::TEXT);
                    }
                }
                chosen
            }
            Kx::Scan { moving } => {
                // What its camera sees: the code on the computer's screen.
                self.frame.fill_rectangle(
                    Point::new(x + 20.0 * f, y + 30.0 * f),
                    Size::new(280.0 * f, 280.0 * f),
                    kx::BAR,
                );
                let frame = if moving {
                    (shot.ms / 300.0) as u32 % 5
                } else {
                    0
                };
                self.code(
                    x + 50.0 * f,
                    y + 60.0 * f,
                    220.0 * f,
                    31 + frame,
                    kx::GLASS,
                    kx::TEXT,
                );
                if moving {
                    // A part of the bar a frame read.
                    let parts = 6;
                    let read = (shot.scroll * parts as f32).ceil() as usize;
                    for part in 0..parts {
                        self.frame.fill_rectangle(
                            Point::new(x + (20.0 + part as f32 * 47.0) * f, y + 322.0 * f),
                            Size::new(45.0 * f, 8.0 * f),
                            if part < read { kx::CYAN } else { kx::BAR },
                        );
                    }
                }
                self.kx_row(x, y, f, "Press PAGE to toggle mode", 420.0, kx::TEXT);
                None
            }
            Kx::KeyQr => {
                self.code(x, y, 320.0 * f, 5, kx::GLASS, kx::TEXT);
                self.kx_row(
                    x,
                    y,
                    f,
                    if facts.testnet { "TPUB" } else { "XPUB" },
                    336.0,
                    kx::TEXT,
                );
                None
            }
            Kx::NotFound => {
                self.kx_rows(
                    x,
                    y,
                    f,
                    &[white("Wallet output descriptor"), white("not found.")],
                    150.0,
                );
                self.kx_row(x, y, f, "Load?", 236.0, kx::TEXT);
                Some(self.kx_answers(x, y, f, 262.0))
            }
            Kx::Vault => {
                // The vault it has read: its name, its keys by letter, its
                // script.
                let mut rows = Vec::new();
                if let Some(name) = &facts.name {
                    rows.push(white(name));
                }
                let mut script = facts.policy.clone().unwrap_or_default();
                for (i, signer) in facts.signers.iter().enumerate().take(3).collect::<Vec<_>>() {
                    let letter = (b'A' + i as u8) as char;
                    rows.push((format!("{letter}: {}", signer.fingerprint), kx::CYAN));
                    rows.push((hardened(&signer.derivation), kx::CYAN));
                    rows.push((shortened(&signer.xpub), kx::CYAN));
                }
                for i in (0..facts.signers.len().min(26)).rev() {
                    let letter = ((b'A' + i as u8) as char).to_string();
                    script = script
                        .replace(&format!("@{i}/**"), &letter)
                        .replace(&format!("@{i}"), &letter);
                }
                let chars: Vec<char> = script.chars().collect();
                rows.extend(
                    chars
                        .chunks(28)
                        .take(4)
                        .map(|line| white(&line.iter().collect::<String>())),
                );
                let tall = rows.len() as f32 * ROW;
                let top = ((400.0 - tall) / 2.0).max(4.0);
                let end = self.kx_rows(x, y, f, &rows, top);
                self.kx_row(x, y, f, "Load?", end + 14.0, kx::TEXT);
                Some(self.kx_answers(x, y, f, end + 42.0))
            }
            Kx::Loaded => {
                self.kx_rows(
                    x,
                    y,
                    f,
                    &[
                        ("Wallet output descriptor".to_string(), kx::GREEN),
                        ("loaded!".to_string(), kx::GREEN),
                    ],
                    220.0,
                );
                None
            }
            Kx::Review => {
                // Inputs, Spend, Self-transfer or Change, Fee: each printed
                // when the app knows it.
                let count = |n: Option<usize>| n.map_or(String::new(), |n| format!(" ({n})"));
                let change = match (facts.spent_sats, facts.pay_sats, facts.fee_sats) {
                    (Some(spent), Some(pay), Some(fee)) => spent.checked_sub(pay + fee),
                    _ => None,
                }
                .filter(|change| *change > 0);
                let mut top = 150.0;
                if let Some(spent) = facts.spent_sats {
                    self.kx_row(
                        x,
                        y,
                        f,
                        &format!("Inputs{}:", count(facts.inputs)),
                        top,
                        kx::CYAN,
                    );
                    self.kx_amount(x, y, f, "", spent, top + ROW);
                    top += 2.0 * ROW + 12.0;
                }
                if let Some(pay) = facts.pay_sats {
                    let label = format!("Spend{}:", count(facts.payments));
                    self.kx_amount(x, y, f, &label, pay, top);
                    top += ROW + 12.0;
                }
                if let Some(change) = change {
                    self.kx_row(x, y, f, "Self-transfer or Change", top, kx::CYAN);
                    self.kx_amount(x, y, f, "(1):", change, top + ROW);
                    top += 2.0 * ROW + 12.0;
                }
                if let Some(fee) = facts.fee_sats {
                    self.kx_amount(x, y, f, "Fee:", fee, top);
                }
                // The Krux goes on by its ENTER button, or a tap.
                Some(Spot::boxed(
                    x + 10.0 * f,
                    y + 138.0 * f,
                    300.0 * f,
                    (top + ROW + 12.0 - 138.0) * f,
                    4.0 * f,
                ))
            }
            Kx::Spend => {
                self.kx_row(x, y, f, "1. Spend:", 170.0, kx::CYAN);
                let mut end = 170.0 + ROW + 12.0;
                if let Some((_, to)) = &facts.payment {
                    end = self.kx_address(x, y, f, to, end);
                }
                if let Some(pay) = facts.pay_sats {
                    self.kx_amount(x, y, f, "", pay, end + 12.0);
                    end += ROW + 12.0;
                }
                Some(Spot::boxed(
                    x + 10.0 * f,
                    y + 160.0 * f,
                    300.0 * f,
                    (end + 10.0 - 160.0) * f,
                    4.0 * f,
                ))
            }
            Kx::SignedQr => {
                // The signed transaction, part by part.
                let part = (shot.ms / 1400.0) as u32 % 2;
                self.code(x, y, 320.0 * f, 61 + part, kx::GLASS, kx::TEXT);
                self.kx_row(x, y, f, "Part", 332.0, kx::TEXT);
                self.kx_row(x, y, f, &format!("{} / 2", part + 1), 332.0 + ROW, kx::TEXT);
                self.kx_row(x, y, f, "PAGE to toggle brightness", 410.0, kx::DIM);
                None
            }
            Kx::Done => {
                self.kx_row(x, y, f, "Done?", 236.0, kx::TEXT);
                Some(self.kx_answers(x, y, f, 262.0))
            }
            Kx::Address => {
                self.code(
                    x + 10.0 * f,
                    y + 8.0 * f,
                    300.0 * f,
                    83,
                    kx::GLASS,
                    kx::TEXT,
                );
                if let Some(address) = &facts.address {
                    self.kx_address(x, y, f, address, 322.0);
                }
                Some(Spot::boxed(
                    x + 10.0 * f,
                    y + 316.0 * f,
                    300.0 * f,
                    94.0 * f,
                    4.0 * f,
                ))
            }
            Kx::Check => {
                self.kx_rows(
                    x,
                    y,
                    f,
                    &[
                        white("Check that address"),
                        white("belongs to this wallet?"),
                    ],
                    196.0,
                );
                Some(self.kx_answers(x, y, f, 262.0))
            }
            Kx::Valid => {
                self.kx_row(
                    x,
                    y,
                    f,
                    &format!("{}.", facts.index.unwrap_or(0)),
                    168.0,
                    kx::TEXT,
                );
                let mut end = 168.0 + ROW + 12.0;
                if let Some(address) = &facts.address {
                    end = self.kx_address(x, y, f, address, end);
                }
                self.kx_row(x, y, f, "is a valid address!", end + 12.0, kx::TEXT);
                None
            }
        }
    }
}

impl KxMenu {
    /// The menu whose page carries the wallet's settings in a box: the
    /// settings' own menu shows them as they were until it is left.
    fn settings(self, at: u8) -> KxMenu {
        match self {
            KxMenu::Customize => KxMenu::Wallet { set: at == 4 },
            other => other,
        }
    }
}

/// The wallet's settings as the Krux boxes them: as a seed loads (the
/// Krux's own defaults), and once they are the vault's.
fn wallet_box(set: bool, facts: &Facts) -> Vec<(String, Color)> {
    let coin = u8::from(facts.testnet);
    if !set {
        return vec![
            ("Mainnet".to_string(), kx::CYAN),
            ("Single-sig".to_string(), kx::TEXT),
            ("m/84h/0h/0h".to_string(), kx::TEXT),
            ("No Passphrase".to_string(), kx::TEXT),
        ];
    }
    let (network, tone) = if facts.testnet {
        ("Testnet", kx::GREEN)
    } else {
        ("Mainnet", kx::CYAN)
    };
    let policy = if facts.taproot.unwrap_or(true) {
        "TR Miniscript"
    } else {
        "Miniscript"
    };
    vec![
        (network.to_string(), tone),
        (policy.to_string(), kx::TEXT),
        (format!("m/48h/{coin}h/0h/2h"), kx::TEXT),
        ("No Passphrase".to_string(), kx::TEXT),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_krux_prints_amounts_in_threes() {
        assert_eq!(amount(30_000), "0.00 030 000");
        assert_eq!(amount(100_000), "0.00 100 000");
        assert_eq!(amount(284), "0.00 000 284");
        assert_eq!(amount(123_456_789), "1.23 456 789");
        assert_eq!(hardened("m/48'/1'/0'/2'"), "m/48h/1h/0h/2h");
        assert_eq!(
            shortened("tpubDFH9dgzveyD8zTbPUFuLrGmCydNvxehyNdUXKJAQN8x4aZ4j6UZqGfnqFrD4NqyaTVGKbvEW54tsvPTK2UoSbCC1PJY8iCNiwTL3RWZEheQ"),
            "tpubDFH9d..L3RWZEheQ"
        );
    }
}
