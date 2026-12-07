//! The signing device on the client's desk, drawn (decided 2026-11-30): the
//! iPhone app's drawings ("The courier"), the same shapes, proportions and
//! colours, with what the device's screen shows at a step.
//!
//!   Nano Gen5, Flex, Stax   one E Ink, one set of pages
//!   Nano X, Nano S Plus     the stick with its swivel cover and OLED; the
//!                           S Plus has its two buttons on the top edge
//!   BitBox02 Nova           the slab with its plug and OLED
//!   a Ledger of no model    a plain slab in the app's own colours
//!   Coldcard Q              the keyboard under its colour screen
//!   Coldcard Mk4, Mk5       the keypad under its OLED
//!   Jade, Jade Plus         the wheel or the two buttons, the front button
//!   Krux                    a slab, its camera over its screen
//!
//! The last five are not on the iPhone (decided 2026-12-01): their shapes
//! and their pages are read off the makers' own simulators.
//!
//! The pages move as on the iPhone: each scene plays the device's own pages
//! round and round on one clock, with the control to press ringed and named
//! (`script`). The clock runs only while a drawing is on screen: the drawing
//! asks for its own next frame. The words on a drawn screen are the DEVICE's
//! own, in the language the device prints them, so they are not in the
//! catalogs; the words around a drawing are the app's and translated.
//!
//! ```ignore
//! art::art(Drawing::Flex, art::Screen::Sign, &facts, art::width(Drawing::Flex), true, art::Clock::Live)
//! ```

mod coldcard;
mod jade;
mod krux;
mod pages;
pub mod policy;
pub mod script;
pub mod walk;

use std::time::{Duration, Instant};

use iced::{
    advanced::text as advanced_text,
    alignment::Vertical,
    mouse,
    widget::canvas::{
        self, gradient::Linear, path::Builder, Canvas, Frame, LineCap, LineDash, LineJoin, Path,
        Stroke,
    },
    window, Color, Font, Pixels, Point, Radians, Rectangle, Renderer, Size, Vector,
};

use self::{
    pages::Spot,
    script::{Control, Family, Page, Shot},
};
use super::{
    model::{ledger_app, Drawing},
    palette::{eink, flex, gen5, nano_x, nova, sheen, stax},
};
use crate::{color, font, theme::Theme, widget::Element};

/// What the device's screen shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    /// Dark.
    Off,
    /// A Ledger asks for its PIN.
    Pin,
    /// A Ledger's Bitcoin app, to open.
    OpenApp,
    /// A Ledger's Bitcoin app, open.
    AppHome,
    /// A BitBox asks which side faces the client.
    Side,
    /// A BitBox asks for its password.
    Password,
    /// A BitBox showing the code of its first pairing.
    Pairing,
    /// A BitBox, unlocked.
    Splash,
    /// The pages of a signature, while the device waits for its owner.
    Sign,
    /// The pages of a vault's registration.
    Register,
    /// The pages of an address check.
    Address,
    /// The device's word once it has signed, registered or checked.
    Signed,
    Registered,
    Verified,
    /// Its word when its owner refused to sign.
    Rejected,
    /// Talia: a device that talks by QR codes alone (decided 2026-12-01):
    /// the Krux showing its key as a code; a vault read from a code (the
    /// Krux, a Coldcard Q); a transaction read from a code, signed and
    /// shown back as one; an address read from a code and checked.
    Key,
    QrRegister,
    QrSign,
    QrAddress,
}

/// What the app knows that a page prints. Everything is optional: a page
/// prints only what it was given.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Facts {
    /// A test network: a Ledger's app is "Bitcoin Test".
    pub testnet: bool,
    /// The address being checked.
    pub address: Option<String>,
    /// What a payment sends with its fee, and the fee, as a device prints
    /// amounts ("0.0015 BTC").
    pub total: Option<String>,
    pub fee: Option<String>,
    /// How many amounts the transaction pays: the review's page count.
    pub payments: Option<usize>,
    /// How many keys the vault has.
    pub keys: Option<usize>,
    /// The first amount a payment sends and the address it pays, for the
    /// review's own pages.
    pub payment: Option<(String, String)>,
    /// The code a BitBox shows at its first pairing.
    pub code: Option<String>,
    /// Talia: what the pages of a Coldcard, a Jade or the Krux print
    /// (decided 2026-12-01). The name the device holds the vault under.
    pub name: Option<String>,
    /// The vault's script with its keys numbered, as the devices print it
    /// ("tr(@0/**,and_v(v:pk(@1/**),older(52560)))"), and whether it is a
    /// taproot one.
    pub policy: Option<String>,
    pub taproot: Option<bool>,
    /// The vault's keys, in the script's order.
    pub signers: Vec<Signer>,
    /// The first amount paid and the fee, in sats: each device prints
    /// amounts its own way.
    pub pay_sats: Option<u64>,
    pub fee_sats: Option<u64>,
    /// What the coins it spends hold together.
    pub spent_sats: Option<u64>,
    /// How many coins the transaction spends and how many it makes.
    pub inputs: Option<usize>,
    pub outputs: Option<usize>,
    /// The checked address's place among the vault's.
    pub index: Option<u32>,
}

/// One of a vault's keys, as a device lists it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Signer {
    pub fingerprint: String,
    /// "m/48'/1'/0'/2'".
    pub derivation: String,
    pub xpub: String,
}

/// The clock a drawing plays on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Clock {
    /// From the moment the scene comes on screen.
    Live,
    /// Standing still, this many milliseconds into the scene: a picture.
    At(f32),
}

/// A moment every live drawing stands still at, for a picture of a window
/// (an offscreen render has no clock of its own). `None`, the default, lets
/// the drawings play.
pub fn hold_at(ms: Option<f32>) {
    *HELD.lock().expect("no panic while held") = ms;
}

static HELD: std::sync::Mutex<Option<f32>> = std::sync::Mutex::new(None);

/// The body's width each device is drawn at (the iPhone app's sizes).
pub fn width(drawing: Drawing) -> f32 {
    match drawing {
        Drawing::Gen5 | Drawing::Flex | Drawing::Stax | Drawing::Slab => 176.0,
        Drawing::NanoX | Drawing::NanoSPlus => 250.0,
        Drawing::Nova | Drawing::BitBox02 => 205.0,
        Drawing::ColdcardQ => 226.0,
        Drawing::ColdcardMk4 => 190.0,
        Drawing::Jade => 240.0,
        Drawing::JadePlus => 250.0,
        Drawing::Krux => 190.0,
    }
}

/// The room a drawing takes at `width`: side button, plug and open cover
/// included.
pub fn size(drawing: Drawing, width: f32) -> Size {
    let body = body_size(drawing, width);
    // A drawing that moves keeps room under it for the hint's word.
    let word = if drawing == Drawing::Slab {
        0.0
    } else {
        pages::WORD_ROOM
    };
    Size::new(body.width, body.height + word)
}

fn body_size(drawing: Drawing, width: f32) -> Size {
    match drawing {
        Drawing::Gen5 => Size::new(width * (1.0 + G5.side.w), width * G5.h),
        Drawing::Flex => Size::new(width * (1.0 + FX.side.w), width * FX.h),
        Drawing::Stax => Size::new(width * (1.0 + SX.side.w), width * SX.h),
        Drawing::NanoX | Drawing::NanoSPlus => {
            let h = width / NX_BOX;
            Size::new(width, (NX_RISE + 1.0 + NX_HANG) * h)
        }
        Drawing::Nova | Drawing::BitBox02 => Size::new(width * (1.0 + BB_PLUG.0), width * BB_H),
        Drawing::Slab => Size::new(width, width * 108.0 / 160.0),
        Drawing::ColdcardQ => Size::new(width, width * coldcard::Q_H),
        Drawing::ColdcardMk4 => Size::new(width, width * coldcard::MK4_H),
        Drawing::Jade => Size::new(width, width * (jade::CLASSIC.h + jade::RISE)),
        Drawing::JadePlus => Size::new(width, width * (jade::PLUS.h + jade::RISE)),
        Drawing::Krux => Size::new(width, width * krux::H),
    }
}

/// Whether a drawing stands taller than it is wide: it sits beside its
/// steps, a wide one above them.
pub fn is_portrait(drawing: Drawing) -> bool {
    matches!(
        drawing,
        Drawing::Gen5
            | Drawing::Flex
            | Drawing::Stax
            | Drawing::ColdcardQ
            | Drawing::ColdcardMk4
            | Drawing::Krux
    )
}

/// The drawing. `lit` rings the device in the one green: it is the client's
/// turn on it.
pub fn art<'a, M: 'a>(
    drawing: Drawing,
    screen: Screen,
    facts: &Facts,
    width: f32,
    lit: bool,
    clock: Clock,
) -> Element<'a, M> {
    let size = size(drawing, width);
    Canvas::<Art, M, Theme, Renderer>::new(Art {
        drawing,
        screen,
        facts: facts.clone(),
        width,
        lit,
        clock,
    })
    .width(size.width)
    .height(size.height)
    .into()
}

struct Art {
    drawing: Drawing,
    screen: Screen,
    facts: Facts,
    width: f32,
    lit: bool,
    clock: Clock,
}

impl Art {
    fn family(&self) -> Family {
        match self.drawing {
            Drawing::Gen5 | Drawing::Flex | Drawing::Stax => Family::Touch,
            Drawing::NanoX | Drawing::NanoSPlus => Family::Nano,
            Drawing::Nova | Drawing::BitBox02 => Family::Nova,
            Drawing::Slab => Family::Slab,
            Drawing::ColdcardQ => Family::Q,
            Drawing::ColdcardMk4 => Family::Mk4,
            Drawing::Jade => Family::Jade,
            Drawing::JadePlus => Family::JadePlus,
            Drawing::Krux => Family::Krux,
        }
    }
}

/// The scene a drawing plays and when it came on: a new scene starts its
/// clock again.
#[derive(Default)]
struct Playing {
    scene: Option<(Drawing, Screen)>,
    since: Option<Instant>,
    now: Option<Instant>,
}

/// The pace the drawing asks its next frame at.
const FRAME: Duration = Duration::from_millis(33);

impl<M> canvas::Program<M, Theme, Renderer> for Art {
    type State = Playing;

    fn update(
        &self,
        state: &mut Self::State,
        event: &canvas::Event,
        _bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Option<canvas::Action<M>> {
        // The clock runs only while the drawing is on screen and moves:
        // each frame drawn asks for the next.
        let canvas::Event::Window(window::Event::RedrawRequested(now)) = event else {
            return None;
        };
        if self.clock != Clock::Live
            || script::cycle(self.family(), self.screen, &self.facts) <= 0.0
        {
            return None;
        }
        let scene = Some((self.drawing, self.screen));
        if state.scene != scene || state.since.is_none() {
            state.scene = scene;
            state.since = Some(*now);
        }
        state.now = Some(*now);
        Some(canvas::Action::request_redraw_at(*now + FRAME))
    }

    fn draw(
        &self,
        state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let held = *HELD.lock().expect("no panic while held");
        let ms = match (self.clock, held) {
            (Clock::At(ms), _) | (Clock::Live, Some(ms)) => ms,
            (Clock::Live, None) => match (state.since, state.now) {
                (Some(since), Some(now)) if state.scene == Some((self.drawing, self.screen)) => {
                    now.saturating_duration_since(since).as_secs_f32() * 1000.0
                }
                _ => 0.0,
            },
        };
        let shot = script::shot(self.family(), self.screen, &self.facts, ms);
        let mut pen = Pen { frame: &mut frame };
        let u = self.width;
        let facts = &self.facts;
        match self.drawing {
            Drawing::Gen5 => pen.gen5(u, &shot, facts, self.lit),
            Drawing::Flex => pen.flex(u, &shot, facts, self.lit),
            Drawing::Stax => pen.stax(u, &shot, facts, self.lit),
            Drawing::NanoX => pen.nano_x(u, false, &shot, facts, self.lit),
            Drawing::NanoSPlus => pen.nano_x(u, true, &shot, facts, self.lit),
            Drawing::Nova => pen.nova(u, "BitBox02 Nova", &shot, facts, self.lit),
            Drawing::BitBox02 => pen.nova(u, "BitBox02", &shot, facts, self.lit),
            Drawing::Slab => pen.slab(u, &shot, facts, self.lit),
            Drawing::ColdcardQ => pen.coldcard_q(u, &shot, facts, self.lit),
            Drawing::ColdcardMk4 => pen.coldcard_mk4(u, &shot, facts, self.lit),
            Drawing::Jade => pen.jade(u, &jade::CLASSIC, &shot, facts, self.lit),
            Drawing::JadePlus => pen.jade(u, &jade::PLUS, &shot, facts, self.lit),
            Drawing::Krux => pen.krux(u, &shot, facts, self.lit),
        }
        let body = body_size(self.drawing, u);
        pen.word(&shot, body.width / 2.0, body.height + 6.0);
        vec![frame.into_geometry()]
    }
}

// ─── Proportions, in units of the body's width ───────────────────────────────

struct Side {
    y: f32,
    h: f32,
    w: f32,
    r: f32,
}

struct Mark {
    cx: f32,
    cy: f32,
    half: f32,
    arm: f32,
    sw: f32,
}

struct Touch {
    h: f32,
    r: f32,
    /// The E Ink: x, y, w, h, corner.
    screen: [f32; 5],
    side: Side,
    type_scale: f32,
}

/// The Nano Gen5: a portrait card, the E Ink over a chin with the bracket
/// mark and the silver button.
const G5: Touch = Touch {
    h: 1.488,
    r: 0.095,
    screen: [0.093, 0.072, 0.814, 1.085, 0.012],
    side: Side {
        y: 0.2,
        h: 0.17,
        w: 0.03,
        r: 0.012,
    },
    type_scale: 1.0,
};
const G5_BUTTON: [f32; 5] = [0.71, 1.23, 0.23, 0.22, 0.055];
const G5_MARK: Mark = Mark {
    cx: 0.18,
    cy: 1.34,
    half: 0.062,
    arm: 0.036,
    sw: 0.011,
};
/// The pixel mascot on the Gen5's button.
const MASCOT: [(f32, f32); 26] = [
    (1.0, 0.0),
    (2.0, 0.0),
    (3.0, 0.0),
    (0.0, 1.0),
    (1.0, 1.0),
    (2.0, 1.0),
    (3.0, 1.0),
    (4.0, 1.0),
    (0.0, 2.0),
    (2.0, 2.0),
    (4.0, 2.0),
    (0.0, 3.0),
    (1.0, 3.0),
    (2.0, 3.0),
    (3.0, 3.0),
    (4.0, 3.0),
    (0.0, 4.0),
    (2.0, 4.0),
    (4.0, 4.0),
    (1.0, 5.0),
    (3.0, 5.0),
    (1.0, 6.0),
    (2.0, 6.0),
    (3.0, 6.0),
    (2.0, 7.0),
    (2.0, 8.0),
];

/// The Ledger Flex: graphite, the E Ink in a black bezel, the copper chin.
const FX: Touch = Touch {
    h: 1.388,
    r: 0.09,
    screen: [0.06, 0.075, 0.88, 1.1, 0.018],
    side: Side {
        y: 0.2,
        h: 0.15,
        w: 0.034,
        r: 0.012,
    },
    type_scale: 0.9,
};
const FX_CHIN: f32 = 1.19;
const FX_MARK: Mark = Mark {
    cx: 0.13,
    cy: 1.29,
    half: 0.048,
    arm: 0.028,
    sw: 0.009,
};

/// The Ledger Stax: the E Ink almost edge to edge, curving round the right.
const SX: Touch = Touch {
    h: 1.574,
    r: 0.08,
    screen: [0.035, 0.045, 0.86, 1.46, 0.05],
    side: Side {
        y: 0.16,
        h: 0.24,
        w: 0.024,
        r: 0.01,
    },
    type_scale: 0.95,
};
const SX_SPINE: (f32, f32) = (0.895, 0.075);

/// The L inside the Ledger mark, in units of the mark's half width.
const MARK_L: [f32; 4] = [0.24, 0.42, 0.42, 0.24];

/// The Nano X, in units of the stick's height: its length, the round
/// button, the OLED, the pivot of the cover and the cover's arm.
const NX_BOX: f32 = 5.0;
const NX_RISE: f32 = 0.95;
const NX_HANG: f32 = 0.26;
const NX_LEN: f32 = 3.9;
const NX_R: f32 = 0.14;
const NX_BUTTON: (f32, f32, f32) = (0.52, 0.5, 0.3);
const NX_OLED: [f32; 4] = [1.05, 0.105, 1.58, 0.79];
const NX_PIVOT: (f32, f32) = (3.45, 0.5);
const NX_ARM: (f32, f32, f32, f32) = (0.55, 1.6, 0.5, -40.0);
const NX_CAP: f32 = 0.3;
/// The Nano S Plus's two buttons along its top edge: where each starts.
const NX_PLUS_BUTTONS: (f32, f32) = (0.3, 2.3);

/// The BitBox02 Nova: height, corner, rim, the OLED (x, w, h), the plug
/// (w, h, r) and the mark on the glass (cx, cy, r).
const BB_H: f32 = 0.54;
const BB_R: f32 = 0.07;
const BB_RIM: f32 = 0.02;
const BB_OLED: (f32, f32, f32) = (0.17, 0.66, 0.33);
const BB_PLUG: (f32, f32, f32) = (0.1, 0.14, 0.03);
const BB_MARK: (f32, f32, f32) = (0.905, 0.5, 0.03);

/// Both OLEDs are 128 by 64 pixels.
const OLED_W: f32 = 128.0;
const OLED_H: f32 = 64.0;

// ─── The pen ─────────────────────────────────────────────────────────────────

#[derive(Clone, Copy, PartialEq, Eq)]
enum Align {
    Left,
    Center,
}

struct Pen<'a> {
    frame: &'a mut Frame,
}

fn rect(x: f32, y: f32, w: f32, h: f32, r: f32) -> Path {
    Path::rounded_rectangle(Point::new(x, y), Size::new(w, h), r.max(0.0).into())
}

/// A gradient across a box, from its top left toward (dx, dy) of its size.
fn across(x: f32, y: f32, w: f32, h: f32, dx: f32, dy: f32, stops: &[(f32, Color)]) -> Linear {
    stops.iter().fold(
        Linear::new(Point::new(x, y), Point::new(x + dx * w, y + dy * h)),
        |gradient, (offset, color)| gradient.add_stop(*offset, *color),
    )
}

fn two(colors: [Color; 2]) -> [(f32, Color); 2] {
    [(0.0, colors[0]), (1.0, colors[1])]
}

fn sheen_stops(strengths: [f32; 3], middle: f32) -> [(f32, Color); 3] {
    [
        (0.0, sheen(strengths[0])),
        (middle, sheen(strengths[1])),
        (1.0, sheen(strengths[2])),
    ]
}

fn solid(color: Color, width: f32) -> Stroke<'static> {
    Stroke::default().with_color(color).with_width(width)
}

impl Pen<'_> {
    #[allow(clippy::too_many_arguments)]
    fn text(
        &mut self,
        content: &str,
        x: f32,
        top: f32,
        size: f32,
        line: f32,
        font: Font,
        color: Color,
        align: Align,
    ) {
        self.frame.fill_text(canvas::Text {
            content: content.to_string(),
            position: Point::new(x, top),
            color,
            size: Pixels(size),
            line_height: advanced_text::LineHeight::Absolute(Pixels(line)),
            font,
            align_x: match align {
                Align::Left => advanced_text::Alignment::Left,
                Align::Center => advanced_text::Alignment::Center,
            },
            align_y: Vertical::Top,
            shaping: advanced_text::Shaping::Advanced,
            ..canvas::Text::default()
        });
    }

    /// Lines stacked from `top`, each centred on `x`.
    #[allow(clippy::too_many_arguments)]
    fn lines(
        &mut self,
        lines: &[&str],
        x: f32,
        top: f32,
        size: f32,
        line: f32,
        font: Font,
        color: Color,
    ) {
        for (i, words) in lines.iter().enumerate() {
            self.text(
                words,
                x,
                top + i as f32 * line,
                size,
                line,
                font,
                color,
                Align::Center,
            );
        }
    }

    fn dotted(&mut self, from: Point, to: Point) {
        self.frame.stroke(
            &Path::line(from, to),
            Stroke {
                line_dash: LineDash {
                    segments: &[1.0, 2.6],
                    offset: 0,
                },
                ..solid(eink::DOTS, 1.0)
            },
        );
    }

    fn polyline(&mut self, points: &[(f32, f32)], color: Color, width: f32, round: bool) {
        let path = Path::new(|b| {
            for (i, (x, y)) in points.iter().enumerate() {
                if i == 0 {
                    b.move_to(Point::new(*x, *y));
                } else {
                    b.line_to(Point::new(*x, *y));
                }
            }
        });
        self.frame.stroke(
            &path,
            Stroke {
                line_cap: if round {
                    LineCap::Round
                } else {
                    LineCap::Square
                },
                line_join: if round {
                    LineJoin::Round
                } else {
                    LineJoin::Miter
                },
                ..solid(color, width)
            },
        );
    }

    fn polygon(&mut self, points: &[(f32, f32)], color: Color) {
        let path = Path::new(|b| {
            for (i, (x, y)) in points.iter().enumerate() {
                if i == 0 {
                    b.move_to(Point::new(*x, *y));
                } else {
                    b.line_to(Point::new(*x, *y));
                }
            }
            b.close();
        });
        self.frame.fill(&path, color);
    }

    /// The tick of a done page, in a box `size` square at (x, y).
    fn tick(&mut self, x: f32, y: f32, size: f32, color: Color, width: f32, square: bool) {
        let k = size / 24.0;
        let points = if square {
            [(4.0, 12.5), (10.0, 18.5), (20.0, 6.0)]
        } else {
            [(5.0, 12.5), (10.0, 17.5), (19.0, 7.0)]
        };
        let points: Vec<(f32, f32)> = points
            .iter()
            .map(|(px, py)| (x + px * k, y + py * k))
            .collect();
        self.polyline(&points, color, width * k, !square);
    }

    /// The Ledger mark: four corners round an L.
    fn bracket_mark(&mut self, mark: &Mark, u: f32, color: Color) {
        let m = mark;
        let at = |dx: f32, dy: f32| ((m.cx + dx) * u, (m.cy + dy) * u);
        for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            let corner = [
                at(sx * m.half, sy * (m.half - m.arm)),
                at(sx * m.half, sy * m.half),
                at(sx * (m.half - m.arm), sy * m.half),
            ];
            self.polyline(&corner, color, m.sw * u, false);
        }
        let [stem, top, foot, right] = MARK_L;
        let ell = [
            at(-stem * m.half, -top * m.half),
            at(-stem * m.half, foot * m.half),
            at(right * m.half, foot * m.half),
        ];
        self.polyline(&ell, color, m.sw * u, false);
    }

    fn lit(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32) {
        self.frame.stroke(
            &rect(x + 0.75, y + 0.75, w - 1.5, h - 1.5, r),
            solid(color::GREEN, 1.5),
        );
    }

    // ─── The touchscreen Ledgers ─────────────────────────────────────────────

    fn gen5(&mut self, u: f32, shot: &Shot, facts: &Facts, lit: bool) {
        let h = G5.h * u;
        let [sx, sy, sw, sh, sr] = G5.screen.map(|k| k * u);
        let inset = 0.012 * u;
        let side = &G5.side;
        let body = across(0.0, 0.0, u, h, 0.6, 1.0, &two(gen5::BODY));
        let lip = across(0.0, 0.0, u, h, 0.0, 1.0, &sheen_stops(gen5::SHEEN, 0.35));
        // The side button first, so the body's edge sits over its root.
        self.frame.fill(
            &rect(
                u - 0.01 * u,
                side.y * u,
                (side.w + 0.01) * u,
                side.h * u,
                side.r * u,
            ),
            body,
        );
        self.frame.fill(&rect(0.0, 0.0, u, h, G5.r * u), body);
        self.frame.stroke(
            &rect(
                inset / 2.0,
                inset / 2.0,
                u - inset,
                h - inset,
                G5.r * u - inset / 2.0,
            ),
            Stroke {
                style: canvas::Gradient::from(lip).into(),
                width: inset,
                ..Stroke::default()
            },
        );
        // The screen: a dark seam, then the E Ink.
        let seam = 0.01 * u;
        self.frame.fill(
            &rect(
                sx - seam,
                sy - seam,
                sw + 2.0 * seam,
                sh + 2.0 * seam,
                sr + seam,
            ),
            gen5::SEAM,
        );
        self.frame.fill(&rect(sx, sy, sw, sh, sr), eink::PAPER);
        // The bracket mark and the button on the chin.
        self.bracket_mark(&G5_MARK, u, sheen(gen5::MARK));
        let [bx, by, bw, bh, br] = G5_BUTTON.map(|k| k * u);
        let silver = across(bx, by, bw, bh, 0.4, 1.0, &two(gen5::SILVER));
        self.frame.fill(&rect(bx, by, bw, bh, br), silver);
        self.frame
            .stroke(&rect(bx, by, bw, bh, br), solid(gen5::SILVER_EDGE, 0.5));
        let p = bh / 13.0;
        let (mx, my) = (bx + (bw - 5.0 * p) / 2.0, by + (bh - 9.0 * p) / 2.0);
        for (cx, cy) in MASCOT {
            self.frame.fill_rectangle(
                Point::new(mx + cx * p, my + cy * p),
                Size::new(p * 0.92, p * 0.92),
                gen5::PIXEL,
            );
        }
        if lit {
            self.lit(0.0, 0.0, u, h, G5.r * u);
        }
        let button = Spot::boxed(u, side.y * u, side.w * u, side.h * u, side.r * u);
        self.eink(sx, sy, sw, sh, G5.type_scale, button, shot, facts);
    }

    fn flex(&mut self, u: f32, shot: &Shot, facts: &Facts, lit: bool) {
        let h = FX.h * u;
        let [sx, sy, sw, sh, sr] = FX.screen.map(|k| k * u);
        let inset = 0.012 * u;
        let side = &FX.side;
        let chin = FX_CHIN * u;
        let orange = |y: f32, height: f32| across(0.0, y, u, height, 0.3, 1.0, &two(flex::ORANGE));
        self.frame.fill(
            &rect(
                u - 0.01 * u,
                side.y * u,
                (side.w + 0.01) * u,
                side.h * u,
                side.r * u,
            ),
            across(
                u,
                side.y * u,
                side.w * u,
                side.h * u,
                0.3,
                1.0,
                &two(flex::ORANGE),
            ),
        );
        self.frame.fill(
            &rect(0.0, 0.0, u, h, FX.r * u),
            across(0.0, 0.0, u, h, 0.6, 1.0, &two(flex::BODY)),
        );
        // The copper chin: the body's own bottom corners, squared at its top.
        self.frame.fill(
            &rect(0.0, chin, u, h - chin, FX.r * u),
            orange(chin, h - chin),
        );
        self.frame.fill(
            &Path::rectangle(Point::new(0.0, chin), Size::new(u, 0.1 * u)),
            orange(chin, h - chin),
        );
        self.frame.stroke(
            &Path::line(Point::new(0.0, chin), Point::new(u, chin)),
            solid(sheen(flex::CHIN_EDGE), 1.0),
        );
        self.frame.stroke(
            &rect(
                inset / 2.0,
                inset / 2.0,
                u - inset,
                h - inset,
                FX.r * u - inset / 2.0,
            ),
            Stroke {
                style: canvas::Gradient::from(across(
                    0.0,
                    0.0,
                    u,
                    h,
                    0.0,
                    1.0,
                    &sheen_stops(flex::SHEEN, 0.4),
                ))
                .into(),
                width: inset,
                ..Stroke::default()
            },
        );
        // The bezel, then the E Ink.
        let bezel = 0.018 * u;
        self.frame.fill(
            &rect(
                sx - bezel,
                sy - bezel,
                sw + 2.0 * bezel,
                sh + 2.0 * bezel,
                sr + bezel,
            ),
            flex::BEZEL,
        );
        self.frame.fill(&rect(sx, sy, sw, sh, sr), eink::PAPER);
        self.bracket_mark(&FX_MARK, u, flex::MARK_INK);
        if lit {
            self.lit(0.0, 0.0, u, h, FX.r * u);
        }
        let button = Spot::boxed(u, side.y * u, side.w * u, side.h * u, side.r * u);
        self.eink(sx, sy, sw, sh, FX.type_scale, button, shot, facts);
    }

    fn stax(&mut self, u: f32, shot: &Shot, facts: &Facts, lit: bool) {
        let h = SX.h * u;
        let [sx, sy, sw, sh, sr] = SX.screen.map(|k| k * u);
        let inset = 0.01 * u;
        let side = &SX.side;
        let (spine_x, spine_w) = (SX_SPINE.0 * u, SX_SPINE.1 * u);
        self.frame.fill(
            &rect(
                u - 0.01 * u,
                side.y * u,
                (side.w + 0.01) * u,
                side.h * u,
                side.r * u,
            ),
            across(
                u - 0.01 * u,
                side.y * u,
                (side.w + 0.01) * u,
                side.h * u,
                1.0,
                0.0,
                &two(stax::BUTTON),
            ),
        );
        self.frame.fill(
            &rect(0.0, 0.0, u, h, SX.r * u),
            across(0.0, 0.0, u, h, 0.6, 1.0, &two(stax::FRAME)),
        );
        self.frame.stroke(
            &rect(
                inset / 2.0,
                inset / 2.0,
                u - inset,
                h - inset,
                SX.r * u - inset / 2.0,
            ),
            Stroke {
                style: canvas::Gradient::from(across(
                    0.0,
                    0.0,
                    u,
                    h,
                    0.0,
                    1.0,
                    &sheen_stops(stax::SHEEN, 0.5),
                ))
                .into(),
                width: inset,
                ..Stroke::default()
            },
        );
        // The bezel, the flat E Ink, then the curved strip beside it.
        let bezel = 0.012 * u;
        self.frame.fill(
            &rect(
                sx - bezel,
                sy - bezel,
                spine_x + spine_w - sx + 2.0 * bezel,
                sh + 2.0 * bezel,
                sr + bezel,
            ),
            stax::BEZEL,
        );
        self.frame
            .fill(&rect(sx, sy, sw + 0.02 * u, sh, sr), eink::PAPER);
        self.frame.fill(
            &rect(spine_x, sy, spine_w, sh, 0.02 * u),
            across(
                spine_x,
                sy,
                spine_w,
                sh,
                1.0,
                0.0,
                &[
                    (0.0, eink::PAPER),
                    (0.55, stax::SPINE[0]),
                    (1.0, stax::SPINE[1]),
                ],
            ),
        );
        self.frame.fill_rectangle(
            Point::new(spine_x, sy),
            Size::new(0.012 * u, sh),
            eink::PAPER,
        );
        if lit {
            self.lit(0.0, 0.0, u, h, SX.r * u);
        }
        let button = Spot::boxed(u, side.y * u, side.w * u, side.h * u, side.r * u);
        self.eink(sx, sy, sw, sh, SX.type_scale, button, shot, facts);
    }

    /// The black bitcoin disc the Bitcoin app's pages carry, centred on `cx`.
    fn bitcoin_disc(&mut self, cx: f32, top: f32, d: f32, disc: Color, ink: Color) {
        self.frame
            .fill(&Path::circle(Point::new(cx, top + d / 2.0), d / 2.0), disc);
        self.bitcoin(cx, top + d * 0.13, d * 0.74, ink);
    }

    /// The bitcoin sign from the app's icons, `size` square, centred on `cx`.
    fn bitcoin(&mut self, cx: f32, top: f32, size: f32, color: Color) {
        self.text(
            BITCOIN_SIGN,
            cx,
            top,
            size,
            size,
            ICONS,
            color,
            Align::Center,
        );
    }

    /// The dotted box at the top right of two of the app's pages, with the
    /// "i" of "Open app?" or the gear of the app's home.
    fn corner_box(&mut self, x: f32, y: f32, w: f32, h: f32, letter: &str, small: (f32, f32)) {
        let (bw, bh) = (0.19 * w, 0.14 * h);
        let (bx, by) = (x + w - 0.03 * w - bw, y + 0.04 * h);
        self.frame.stroke(
            &Path::rectangle(Point::new(bx, by), Size::new(bw, bh)),
            Stroke {
                line_dash: LineDash {
                    segments: &[1.0, 2.6],
                    offset: 0,
                },
                ..solid(eink::DOTS, 1.0)
            },
        );
        let (cx, cy) = (bx + bw / 2.0, by + bh / 2.0);
        if letter.is_empty() {
            // The gear: eight teeth round a ring.
            let r = small.0 * 0.62;
            let teeth: Vec<(f32, f32)> = (0..16)
                .map(|i| {
                    let a = (i as f32 + 0.5) / 16.0 * std::f32::consts::TAU;
                    let radius = if i % 2 == 0 { r } else { r * 0.76 };
                    (cx + radius * a.cos(), cy + radius * a.sin())
                })
                .collect();
            self.polygon(&teeth, eink::INK);
            self.frame
                .fill(&Path::circle(Point::new(cx, cy), r * 0.32), eink::PAPER);
        } else {
            self.text(
                letter,
                cx,
                cy - small.1 / 2.0,
                small.0,
                small.1,
                font::MEDIUM,
                eink::INK,
                Align::Center,
            );
        }
    }

    // ─── The Nano X ──────────────────────────────────────────────────────────

    fn nano_x(&mut self, width: f32, plus: bool, shot: &Shot, facts: &Facts, lit: bool) {
        let h = width / NX_BOX;
        let y0 = NX_RISE * h;
        let len = NX_LEN * h;
        // The body: black glass with a faint edge.
        self.frame.fill(
            &rect(0.0, y0, len, h, NX_R * h),
            across(0.0, y0, len, h, 0.2, 1.0, &two(nano_x::GLASS)),
        );
        self.frame.stroke(
            &rect(0.5, y0 + 0.5, len - 1.0, h - 1.0, NX_R * h),
            solid(sheen(nano_x::EDGE), 1.0),
        );
        let (bx, by, br) = (NX_BUTTON.0 * h, y0 + NX_BUTTON.1 * h, NX_BUTTON.2 * h);
        // The Nano S Plus's two buttons, on the top edge.
        let top_button = |x: f32| Spot::boxed(x * h, y0 - 0.1 * h, 0.62 * h, 0.2 * h, 0.06 * h);
        let (top_left, top_right) = (top_button(NX_PLUS_BUTTONS.0), top_button(NX_PLUS_BUTTONS.1));
        if plus {
            for spot in [top_left, top_right] {
                let button = rect(spot.x - 0.31 * h, y0 - 0.1 * h, 0.62 * h, 0.2 * h, 0.06 * h);
                self.frame.fill(&button, nano_x::BUTTON_RIM);
                self.frame.stroke(&button, solid(sheen(nano_x::EDGE), 1.0));
            }
            // The body again, over the buttons' roots.
            self.frame.fill(
                &rect(0.0, y0, len, h, NX_R * h),
                across(0.0, y0, len, h, 0.2, 1.0, &two(nano_x::GLASS)),
            );
            self.frame.stroke(
                &rect(0.5, y0 + 0.5, len - 1.0, h - 1.0, NX_R * h),
                solid(sheen(nano_x::EDGE), 1.0),
            );
        } else {
            // The Nano X's round button set into the glass.
            let button = Path::circle(Point::new(bx, by), br);
            self.frame.fill(&button, nano_x::BUTTON_FILL);
            self.frame
                .stroke(&button, solid(nano_x::BUTTON_RIM, 0.03 * h));
            self.frame.stroke(
                &Path::circle(Point::new(bx, by), br - 0.06 * h),
                solid(sheen(nano_x::BUTTON_RING), 0.02 * h),
            );
        }
        // The swivel cover over the right end, swung open, and its cap.
        let (px, py) = (NX_PIVOT.0 * h, y0 + NX_PIVOT.1 * h);
        let (back, fwd, half, angle) = NX_ARM;
        self.frame.with_save(|frame| {
            frame.translate(Vector::new(px, py));
            frame.rotate(Radians(angle.to_radians()));
            let cover = rect(
                -back * h,
                -half * h,
                (back + fwd) * h,
                2.0 * half * h,
                half * h,
            );
            frame.fill(
                &cover,
                across(
                    -back * h,
                    -half * h,
                    (back + fwd) * h,
                    2.0 * half * h,
                    0.3,
                    1.0,
                    &two(nano_x::METAL),
                ),
            );
            frame.stroke(&cover, solid(nano_x::METAL_EDGE, 0.5));
            frame.stroke(
                &Path::line(
                    Point::new((0.3 - back) * h, (0.12 - half) * h),
                    Point::new((fwd - 0.3) * h, (0.12 - half) * h),
                ),
                solid(sheen(nano_x::COVER_LINE), 0.02 * h),
            );
        });
        let cap = Path::circle(Point::new(px, py), NX_CAP * h);
        self.frame.fill(&cap, nano_x::CAP);
        self.frame.stroke(&cap, solid(nano_x::CAP_RIM, 0.03 * h));
        self.frame.fill(
            &Path::circle(Point::new(px, py), (NX_CAP - 0.08) * h),
            nano_x::CAP_INNER,
        );
        if lit {
            self.lit(0.0, y0, len, h, NX_R * h);
        }
        let [ox, oy, ow, _] = NX_OLED.map(|k| k * h);
        self.nano_screen(ox, y0 + oy, ow / OLED_W, shot, facts);
        // The Nano X is pressed on its face: the cap on the pivot and the
        // button in the glass. The Nano S Plus on its top edge.
        for hint in &shot.hints {
            let spot = match (hint.control, plus) {
                (Control::Right, false) => Spot::round(px, py, NX_CAP * h),
                (Control::Left, false) => Spot::round(bx, by, br),
                (Control::Right, true) => top_right,
                (Control::Left, true) => top_left,
                _ => continue,
            };
            self.hint(hint, spot);
        }
    }

    /// The battery at the top right of the Nano X's screen.
    fn battery(&mut self, x: f32, y: f32, f: f32) {
        let (left, top) = (x + (OLED_W - 10.0) * f, y + 3.0 * f);
        self.frame.stroke(
            &rect(left, top, 5.0 * f, 8.0 * f, 1.0),
            solid(nano_x::PIXEL, 1.0),
        );
        self.frame.fill_rectangle(
            Point::new(left + 1.0, top + 5.0 * f - 1.0),
            Size::new(5.0 * f - 2.0, 3.0 * f),
            nano_x::PIXEL,
        );
    }

    // ─── The BitBox02 Nova ───────────────────────────────────────────────────

    /// `name` is what the start page says: the Nova and the BitBox02 are
    /// drawn alike.
    fn nova(&mut self, u: f32, name: &str, shot: &Shot, facts: &Facts, lit: bool) {
        let plug = BB_PLUG.0 * u;
        let h = BB_H * u;
        let rim = BB_RIM * u;
        let (ow, oh) = (BB_OLED.1 * u, BB_OLED.2 * u);
        let (ox, oy) = (plug + BB_OLED.0 * u, (h - oh) / 2.0);
        // The USB-C plug on the left end, then the body, the glass face and
        // its sheen.
        let plug_h = BB_PLUG.1 * u;
        self.frame.fill(
            &rect(0.0, (h - plug_h) / 2.0, plug + rim, plug_h, BB_PLUG.2 * u),
            across(
                0.0,
                (h - plug_h) / 2.0,
                plug + rim,
                plug_h,
                0.0,
                1.0,
                &two(nova::PLUG),
            ),
        );
        self.frame.fill(
            &rect(plug, 0.0, u, h, BB_R * u),
            across(plug, 0.0, u, h, 0.4, 1.0, &two(nova::BODY)),
        );
        let glass = rect(
            plug + rim,
            rim,
            u - 2.0 * rim,
            h - 2.0 * rim,
            (BB_R - 0.015) * u,
        );
        self.frame.fill(
            &glass,
            across(plug + rim, rim, u, h, 0.5, 1.0, &two(nova::GLASS)),
        );
        self.frame.fill(
            &glass,
            across(
                plug + rim,
                rim,
                u,
                h,
                1.0,
                1.0,
                &sheen_stops(nova::SHEEN, 0.45),
            ),
        );
        // The faint BitBox mark on the glass.
        let (mx, my, mr) = (plug + BB_MARK.0 * u, BB_MARK.1 * h, BB_MARK.2 * u);
        let hexagon = Path::new(|b: &mut Builder| {
            for (i, (dx, dy)) in [
                (0.0, -1.0),
                (0.87, -0.5),
                (0.87, 0.5),
                (0.0, 1.0),
                (-0.87, 0.5),
                (-0.87, -0.5),
            ]
            .into_iter()
            .enumerate()
            {
                let point = Point::new(mx + dx * mr, my + dy * mr);
                if i == 0 {
                    b.move_to(point);
                } else {
                    b.line_to(point);
                }
            }
            b.close();
        });
        self.frame.stroke(
            &hexagon,
            solid(
                Color {
                    a: nova::MARK,
                    ..nova::OLED
                },
                0.8,
            ),
        );
        if lit {
            self.lit(plug, 0.0, u, h, BB_R * u);
        }
        let f = ow / OLED_W;
        self.nova_screen(ox, oy, f, name, shot, facts);
        // The Nova is touched on its edges: above and under the screen's
        // right end, the middle of the lower edge, under each group of the
        // password, and along the lower edge for a line it scrolls.
        let right = ox + ow - 9.5 * f;
        let middle = plug + u / 2.0;
        for hint in &shot.hints {
            let spot = match hint.control {
                Control::EdgeTop => Spot::round(right, 1.0, 9.0),
                Control::EdgeBottom => Spot::round(right, h - 1.0, 9.0),
                Control::EdgeMiddle => Spot::round(middle, h - 1.0, 9.0),
                Control::Slot(slot) => Spot::round(
                    ox + (slot as f32 * 2.0 + 1.0) * OLED_W / 6.0 * f,
                    h - 1.0,
                    9.0,
                ),
                Control::Along(at) => Spot::boxed(
                    middle + at * (u / 2.0 - 26.0) - 19.0,
                    h - 4.0,
                    38.0,
                    6.0,
                    3.0,
                ),
                _ => continue,
            };
            self.hint(hint, spot);
        }
    }

    // ─── A Ledger of unknown model ───────────────────────────────────────────

    fn slab(&mut self, width: f32, shot: &Shot, facts: &Facts, lit: bool) {
        let s = width / 160.0;
        let body = rect(4.0 * s, 4.0 * s, 152.0 * s, 100.0 * s, 14.0 * s);
        self.frame.fill(&body, color::GREY_4);
        self.frame.stroke(
            &body,
            solid(if lit { color::GREEN } else { color::GREY_3 }, 1.5),
        );
        let (sx, sy, sw, sh) = (16.0 * s, 12.0 * s, 112.0 * s, 84.0 * s);
        self.frame
            .fill(&rect(sx, sy, sw, sh, 4.0 * s), color::GREY_1);
        let app = ledger_app(facts.testnet);
        let lines: Vec<&str> = match shot.page {
            Page::Pin { .. } => vec!["Enter PIN"],
            Page::OpenApp => vec!["Open app", app],
            Page::AppHome => vec![app],
            Page::Intro(Screen::Register) => vec!["Review account", "to register"],
            Page::Intro(Screen::Address) => vec!["Verify bitcoin", "address"],
            Page::Intro(_) => vec!["Review transaction", "to send bitcoin"],
            Page::Signed(true) => vec!["Transaction signed"],
            Page::Signed(false) => vec!["Transaction rejected"],
            Page::Done(words) => vec![words],
            _ => vec![],
        };
        let size = (sh * 0.13).min(sw / 7.0).clamp(7.0, 12.0);
        let line = (size * 1.25).round();
        let top = sy + (sh - line * lines.len() as f32) / 2.0;
        self.lines(
            &lines,
            sx + sw / 2.0,
            top,
            size,
            line,
            font::MEDIUM,
            color::LIGHT_BLACK,
        );
    }
}

/// The app's icon font and its bitcoin sign (Tabler: currency-bitcoin).
const ICONS: Font = Font::with_name("talia-icons");
const BITCOIN_SIGN: &str = "\u{EBAB}";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_drawing_has_its_room() {
        for drawing in [
            Drawing::Gen5,
            Drawing::Flex,
            Drawing::Stax,
            Drawing::NanoX,
            Drawing::NanoSPlus,
            Drawing::Nova,
            Drawing::BitBox02,
            Drawing::Slab,
            Drawing::ColdcardQ,
            Drawing::ColdcardMk4,
            Drawing::Jade,
            Drawing::JadePlus,
            Drawing::Krux,
        ] {
            let size = size(drawing, width(drawing));
            assert!(size.width >= width(drawing), "{drawing:?}");
            assert!(size.height > 40.0, "{drawing:?}");
            assert_eq!(
                is_portrait(drawing),
                size.height > size.width,
                "{drawing:?}"
            );
        }
    }

    #[test]
    fn the_room_includes_what_stands_out_of_the_body() {
        // The Gen5's side button, the Nova's plug, the Nano X's open cover.
        assert!(size(Drawing::Gen5, 100.0).width > 100.0);
        assert!((size(Drawing::Nova, 100.0).width - 110.0).abs() < 0.01);
        assert!(size(Drawing::NanoX, 250.0).height > 250.0 / NX_BOX);
    }
}
