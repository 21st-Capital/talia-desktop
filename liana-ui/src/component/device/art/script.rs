//! What a drawn device plays, on one clock (decided 2026-11-30): the iPhone
//! app's choreography (`deviceTurns`, `signingDevice`, `pressHintScript`),
//! the same pages in the same order at the same pace, round and round, with
//! the control to press ringed, filled at the press and named in one word.
//!
//! A demonstration on a timer: it never claims to show the page the device
//! is on. Pure: the page, the hint and the device's own progress at a
//! moment, so every pace is tested here and the drawing only draws.

use super::{
    walk::{self, Cc, Jd, Key, Kx},
    Facts, Screen,
};

/// Which set of pages a drawing has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    /// Nano Gen5, Flex, Stax: one E Ink, one set of pages.
    Touch,
    /// Nano X and Nano S Plus: the small OLED, two buttons.
    Nano,
    /// BitBox02 Nova.
    Nova,
    /// A Ledger of unknown model: it stands still.
    Slab,
    /// Talia: the Coldcard Q, the keypad Coldcards, the two Jades and the
    /// Krux (decided 2026-12-01): each walks its own pages (`walk`).
    Q,
    Mk4,
    Jade,
    JadePlus,
    Krux,
}

/// One page of a device, still.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Page {
    Off,
    /// `cursor` is the Nano's key under the cursor, -1 on a touchscreen;
    /// `pad` picks the touchscreens' shuffled keypad.
    Pin {
        entered: u8,
        cursor: i8,
        pad: usize,
    },
    OpenApp,
    AppHome,
    /// The first page of a signature, a registration or an address check.
    Intro(Screen),
    Output,
    Fees,
    /// The touchscreens' last page of a signature.
    HoldSign,
    /// "Signing transaction".
    Working,
    /// The device's word once it is done, under a tick.
    Done(&'static str),
    /// "Review co-signer public keys".
    Keys,
    /// "Register account?" over Approve.
    Approve,
    /// The address over Confirm.
    AddressPage,
    /// One of the Nano's items: a title over its value.
    Item(Item),
    /// The Nano's page that acts: a tick over its words.
    Act(&'static str),
    Side,
    Password {
        entered: u8,
        last: Option<char>,
        groups: [&'static str; 3],
        depth: u8,
    },
    Confirm {
        last: char,
    },
    Lock,
    Splash,
    /// The Nova's amount over the address it pays.
    NovaOutput,
    NovaTotal,
    /// The code of a first pairing.
    NovaPairing,
    /// The device's word once a transaction is signed, or refused.
    Signed(bool),
    /// "Register" over what the vault is.
    NovaItem,
    /// Talia: the Nova's first page of a signature ("Spend from") or of an
    /// address check ("Receive to"): its title over what the vault is, the
    /// ">" at the right edge to go on (decided 2026-11-30, as on the
    /// iPhone and the device itself).
    NovaPolicy(&'static str),
    NovaAddress,
    /// A page of a Coldcard, of a Jade, of the Krux.
    Cc(Cc),
    Jade(Jd),
    Krux(Kx),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Item {
    Amount,
    To,
    Fees,
    Address,
}

/// What the client presses.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Control {
    /// A touchscreen's footer ">".
    Next,
    /// Its "Hold to sign" tile.
    Tile,
    Open,
    Approve,
    Confirm,
    /// One of its twelve PIN keys, by cell.
    Pin(u8),
    /// The side button that turns it on.
    Side,
    /// The Nano's two buttons.
    Right,
    Left,
    /// The Nova's edges, and the slots along its lower edge.
    EdgeTop,
    EdgeBottom,
    EdgeMiddle,
    Slot(u8),
    /// The Nova's lower edge, swiped: where the finger is, 1 at its right
    /// end to -1 at its left.
    Along(f32),
    /// A key of a Coldcard.
    Key(Key),
    /// A Jade's wheel, rocker or right button, which moves what is chosen,
    /// and its front button, which presses it.
    Wheel,
    Front,
    /// The Krux's chosen row or answer, on its screen.
    Item,
}

/// The one word of a hint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Word {
    Tap,
    Press,
    Hold,
    PressBoth,
    HoldBoth,
    Swipe,
    Scroll,
    Choose,
}

/// A control, lit: its ring and its fill, 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hint {
    pub control: Control,
    pub ring: f32,
    pub fill: f32,
}

/// A device at a moment.
#[derive(Debug, Clone, PartialEq)]
pub struct Shot {
    pub page: Page,
    /// The page's place in its review, from 1, and how many there are.
    pub index: (usize, usize),
    pub hints: Vec<Hint>,
    pub word: Option<Word>,
    /// The touchscreens' hold: the line along the row, 0 to 1.
    pub line: f32,
    /// Their page ghosting into "Signing transaction", 0 to 1.
    pub ghost: f32,
    /// The Nova's side arrow: its turn in degrees, and which way it points.
    pub turn: f32,
    pub clockwise: bool,
    /// The Nova's two arrows sliding together, 0 to 1, and the up arrow shown.
    pub slide: f32,
    pub up: f32,
    /// The Nova's lock opening, 0 to 1.
    pub shackle: f32,
    /// A scrolled line carried to its end, 0 to 1.
    pub scroll: f32,
    /// The moment, for a mark that turns by itself.
    pub ms: f32,
}

impl Shot {
    pub(super) fn still(page: Page) -> Self {
        Self {
            page,
            index: (1, 1),
            hints: Vec::new(),
            word: None,
            line: 0.0,
            ghost: 0.0,
            turn: 0.0,
            clockwise: false,
            slide: 0.0,
            up: 0.0,
            shackle: 0.0,
            scroll: 0.0,
            ms: 0.0,
        }
    }
}

// ─── The paces, in ms (the iPhone app's) ─────────────────────────────────────

/// A tap or a press every `STEP`; the Nano's cursor a quick `RUN` per key;
/// the page gone `GONE` before the pass starts again; "Open app?" read
/// `READ`; the side button pressed `WAKE` into the pass.
const STEP: f32 = 1200.0;
const RUN: f32 = 170.0;
const GONE: f32 = 700.0;
const READ: f32 = 1500.0;
const WAKE: f32 = 1500.0;
/// Moving on: lit `LEAD` before the turn, pressed `PRESS` before it, the
/// light gone `FADE` after.
const LEAD: f32 = 700.0;
const PRESS: f32 = 150.0;
const FADE: f32 = 450.0;
/// The ring: in, a pulse (full to `RING_LOW` and back) every `RING_PULSE`, out.
const RING_IN: f32 = 150.0;
const RING_PULSE: f32 = 400.0;
const RING_LOW: f32 = 0.35;
const RING_OUT: f32 = 200.0;
/// The fill at the press: in, its strength, out.
const FILL_IN: f32 = 80.0;
const FILL_LEVEL: f32 = 0.55;
const FILL_OUT: f32 = 250.0;
/// The Nano's both buttons on its last page: lit, pressed, held, gone.
const BOTH: [f32; 4] = [500.0, 500.0, 400.0, 500.0];
/// The touchscreens' last page: read, the tile lit, the hold, "Signing".
const TOUCH_SIGN: [f32; 4] = [500.0, 350.0, 1500.0, 900.0];
/// The last page stays at least this long.
const HOLD_PAGE: f32 = 2600.0;
/// The Nova's Total: read, the top edge held, the bottom too, the arrows
/// meeting, "Transaction confirmed".
const NOVA_TOTAL: [f32; 5] = [850.0, 1000.0, 1000.0, 1200.0, 1000.0];
const EDGE_PRESS: f32 = 350.0;
/// The Nova's swiped line: read, each stroke lit `lead` before the finger
/// touches and `stroke` long, the finger off `lift`, its end read `settle`.
const SWIPE_READ: f32 = 900.0;
const SWIPE_LEAD: f32 = 350.0;
const SWIPE_STROKE: f32 = 1100.0;
const SWIPE_LIFT: f32 = 500.0;
const SWIPE_SETTLE: f32 = 1500.0;
const SWIPE_STROKES: usize = 2;
/// The Nova after it is plugged in.
const SIDE_STILL: f32 = 300.0;
const SIDE_TURN: f32 = 1100.0;
const SIDE_GONE: f32 = 500.0;
const UNLOCK_READ: f32 = 1200.0;
const UNLOCK_DONE: f32 = 1200.0;
const UNLOCK_CONFIRM: f32 = 700.0;
const UNLOCK_MEET: f32 = 1000.0;
const UNLOCK_MET: f32 = 500.0;
/// The reading pace of a page.
const TOUCH_INTRO: f32 = 1800.0;
const TOUCH_OUTPUT: f32 = 2600.0;
const TOUCH_FEES: f32 = 1600.0;
const TOUCH_KEYS: f32 = 1500.0;
const TOUCH_ADDRESS: f32 = 3200.0;
const NANO_PAGE: f32 = 1600.0;
const NANO_ADDRESS: f32 = 2600.0;
const NOVA_ITEM: f32 = 1800.0;
/// How long a device's last word stays before the window moves on.
pub const SAID: f32 = 1800.0;

/// The touchscreens' keypads, one per pass (the digits by cell), and the
/// cells the demonstration taps: never the same twice running.
pub const PIN_PADS: [&str; 4] = ["2640197583", "8305714269", "5917328046", "0472961835"];
const PIN_TAPS: [[u8; 4]; 4] = [[4, 1, 8, 10], [0, 7, 2, 5], [6, 3, 10, 1], [8, 4, 0, 7]];
/// The Nova's digit groups, and the pair the demonstration types each pass.
const NOVA_GROUPS: [&str; 3] = ["012", "345", "6789"];
const NOVA_TYPED: [(char, char); 4] = [('6', '3'), ('1', '7'), ('4', '0'), ('2', '5')];

fn in_out(x: f32) -> f32 {
    if x < 0.5 {
        2.0 * x * x
    } else {
        1.0 - (-2.0 * x + 2.0).powi(2) / 2.0
    }
}

fn ramp(ms: f32, from: f32, to: f32) -> f32 {
    ((ms - from) / (to - from)).clamp(0.0, 1.0)
}

/// A control's light: lit at `on`, pressed from `down` to `at`, gone at
/// `out`. `None` outside it.
fn light(control: Control, ms: f32, on: f32, down: f32, at: f32, out: f32) -> Option<Hint> {
    if ms < on || ms > out + RING_OUT {
        return None;
    }
    let pulse = if ms < down {
        let phase = ((ms - on) / RING_PULSE).fract();
        1.0 - (1.0 - RING_LOW) * (0.5 - 0.5 * (phase * std::f32::consts::TAU).cos())
    } else {
        1.0
    };
    let ring = pulse * ramp(ms, on, on + RING_IN) * (1.0 - ramp(ms, out, out + RING_OUT));
    let fill = FILL_LEVEL * ramp(ms, down, down + FILL_IN) * (1.0 - ramp(ms, at, at + FILL_OUT));
    Some(Hint {
        control,
        ring,
        fill,
    })
}

/// A tap that turns the page at `at`. `with_page`: its light goes with the
/// page that drew the control.
pub(super) fn tap(control: Control, ms: f32, at: f32, with_page: bool) -> Option<Hint> {
    let out = if with_page { at - RING_OUT } else { at + FADE };
    light(control, ms, at - LEAD, at - PRESS, at, out)
}

/// The frame on show: the last whose start has come.
fn frame(starts: &[f32], ms: f32) -> usize {
    starts.iter().rposition(|at| *at <= ms).unwrap_or(0)
}

/// How long one pass is; 0 for a scene that stands still.
pub fn cycle(family: Family, screen: Screen, facts: &Facts) -> f32 {
    if walk::walks(family) {
        return walk::cycle(family, screen, facts);
    }
    plan(family, screen, facts, 0.0).1
}

/// The device `ms` into the scene.
pub fn shot(family: Family, screen: Screen, facts: &Facts, ms: f32) -> Shot {
    if walk::walks(family) {
        return walk::shot(family, screen, facts, ms);
    }
    let length = plan(family, screen, facts, 0.0).1;
    if length <= 0.0 {
        return plan(family, screen, facts, 0.0).0;
    }
    let pass = (ms / length).floor().max(0.0);
    let mut shot = plan_pass(family, screen, facts, ms - pass * length, pass as usize);
    shot.ms = ms;
    shot
}

fn plan(family: Family, screen: Screen, facts: &Facts, ms: f32) -> (Shot, f32) {
    let shot = plan_pass(family, screen, facts, ms, 0);
    let length = match (family, screen) {
        (Family::Slab, _)
        | (
            _,
            Screen::Off
            | Screen::AppHome
            | Screen::Splash
            | Screen::Pairing
            | Screen::Signed
            | Screen::Registered
            | Screen::Verified
            | Screen::Rejected,
        ) => 0.0,
        (Family::Touch, Screen::Pin) => WAKE + 5.0 * STEP + GONE,
        (Family::Nano, Screen::Pin) => 4.0 * STEP + 7.0 * RUN + STEP + GONE,
        (Family::Touch | Family::Nano, Screen::OpenApp) => READ + LEAD + GONE,
        (Family::Touch, Screen::Sign) => {
            let last = touch_sign_starts(facts).last().copied().unwrap_or(0.0);
            last + TOUCH_SIGN.iter().sum::<f32>().max(HOLD_PAGE)
        }
        (Family::Touch, Screen::Register) => TOUCH_INTRO + TOUCH_KEYS + READ + LEAD + GONE,
        (Family::Touch, Screen::Address) => TOUCH_INTRO + TOUCH_ADDRESS + LEAD + GONE,
        (Family::Nano, Screen::Sign) => {
            nano_sign_pages(facts).len().saturating_sub(1) as f32 * NANO_PAGE + HOLD_PAGE
        }
        (Family::Nano, Screen::Register) => 2.0 * NANO_PAGE + BOTH[0] + BOTH[1] + BOTH[2] + GONE,
        (Family::Nano, Screen::Address) => {
            NANO_PAGE + NANO_ADDRESS + BOTH[0] + BOTH[1] + BOTH[2] + GONE
        }
        (Family::Nova, Screen::Side) => SIDE_STILL + 2.0 * SIDE_TURN + SIDE_GONE,
        (Family::Nova, Screen::Password) => {
            UNLOCK_READ
                + 3.0 * STEP
                + UNLOCK_DONE
                + UNLOCK_CONFIRM
                + UNLOCK_MEET
                + UNLOCK_MET
                + SIDE_GONE
        }
        (Family::Nova, Screen::Sign) => {
            let output = if facts.payment.is_some() {
                swipe_page()
            } else {
                0.0
            };
            nova_policy_page(facts) + output + NOVA_TOTAL.iter().sum::<f32>()
        }
        (Family::Nova, Screen::Register) => NOVA_ITEM + NOVA_TOTAL.iter().sum::<f32>(),
        (Family::Nova, Screen::Address) => nova_policy_page(facts) + swipe_page() + SIDE_GONE,
        (Family::Nova, Screen::Pin | Screen::OpenApp)
        | (Family::Touch | Family::Nano, Screen::Side | Screen::Password) => 0.0,
        // The scenes of a device that talks by QR codes are not theirs,
        // and the walks have their own clock.
        (_, Screen::Key | Screen::QrRegister | Screen::QrSign | Screen::QrAddress)
        | (Family::Q | Family::Mk4 | Family::Jade | Family::JadePlus | Family::Krux, _) => 0.0,
    };
    (shot, length)
}

/// Talia: how long the Nova's first page ("Spend from", "Receive to")
/// stays before its ">" is tapped: none when the vault's keys are not
/// known (decided 2026-11-30).
fn nova_policy_page(facts: &Facts) -> f32 {
    if facts.keys.is_some() {
        NOVA_ITEM
    } else {
        0.0
    }
}

/// A swiped page from its start to its turn.
fn swipe_page() -> f32 {
    let strokes = SWIPE_STROKES as f32;
    SWIPE_READ + strokes * (SWIPE_LEAD + SWIPE_STROKE) + (strokes - 1.0) * SWIPE_LIFT + SWIPE_SETTLE
}

/// The Nova's line swiped along its lower edge: how far it has been carried
/// and where the finger is.
fn swipe(shot: &mut Shot, ms: f32, from: f32) {
    let mut at = from + SWIPE_READ;
    for stroke in 0..SWIPE_STROKES {
        let down = at + SWIPE_LEAD;
        let up = down + SWIPE_STROKE;
        let done = in_out(ramp(ms, down, up));
        if ms >= down {
            shot.scroll = (stroke as f32 + done) / SWIPE_STROKES as f32;
        }
        if let Some(hint) = light(Control::Along(1.0 - 2.0 * done), ms, at, down, up, up) {
            shot.hints.push(hint);
            shot.word = Some(Word::Swipe);
        }
        at = up + SWIPE_LIFT;
    }
}

/// The Nova's two right edges held until its arrows meet: the top edge at
/// `from + read`, the bottom once the up arrow shows.
fn edges(shot: &mut Shot, ms: f32, down: f32, top: f32, both: f32, meet: f32) {
    let second = down + top;
    let slide = second + both;
    let met = slide + meet;
    shot.up = ramp(ms, second, second + 250.0);
    shot.slide = in_out(ramp(ms, slide, met));
    if let Some(hint) = light(
        Control::EdgeTop,
        ms,
        down - EDGE_PRESS,
        down,
        met,
        met + FADE,
    ) {
        shot.hints.push(hint);
        shot.word = Some(Word::Hold);
    }
    if let Some(hint) = light(
        Control::EdgeBottom,
        ms,
        second,
        second + EDGE_PRESS,
        met,
        met + FADE,
    ) {
        shot.hints.push(hint);
        shot.word = Some(Word::HoldBoth);
    }
}

fn touch_sign_pages(facts: &Facts) -> Vec<(Page, f32)> {
    let mut pages = vec![(Page::Intro(Screen::Sign), TOUCH_INTRO)];
    if facts.payment.is_some() {
        pages.push((Page::Output, TOUCH_OUTPUT));
    }
    if facts.fee.is_some() {
        pages.push((Page::Fees, TOUCH_FEES));
    }
    pages.push((Page::HoldSign, TOUCH_SIGN.iter().sum()));
    pages
}

fn touch_sign_starts(facts: &Facts) -> Vec<f32> {
    let mut at = 0.0;
    touch_sign_pages(facts)
        .iter()
        .map(|(_, dwell)| {
            let start = at;
            at += dwell;
            start
        })
        .collect()
}

fn nano_sign_pages(facts: &Facts) -> Vec<Page> {
    let mut pages = vec![Page::Intro(Screen::Sign)];
    if facts.payment.is_some() {
        pages.push(Page::Item(Item::Amount));
        pages.push(Page::Item(Item::To));
    }
    if facts.fee.is_some() {
        pages.push(Page::Item(Item::Fees));
    }
    pages.push(Page::Act("Sign transaction"));
    pages
}

/// Both of the Nano's buttons on its last page, from `from`.
fn both(shot: &mut Shot, ms: f32, from: f32) -> f32 {
    let on = from + BOTH[0];
    let down = on + BOTH[1];
    let at = down + BOTH[2];
    for control in [Control::Right, Control::Left] {
        if let Some(hint) = light(control, ms, on, down, at, at + BOTH[3]) {
            shot.hints.push(hint);
            shot.word = Some(Word::PressBoth);
        }
    }
    at
}

fn plan_pass(family: Family, screen: Screen, facts: &Facts, ms: f32, pass: usize) -> Shot {
    let mut shot = Shot::still(Page::Off);
    match (family, screen) {
        (_, Screen::Off) => {}
        (_, Screen::AppHome) => shot.page = Page::AppHome,
        (_, Screen::Splash) => shot.page = Page::Splash,
        // The end of a job: the device's own word, standing still. A page
        // of an animated scene never shows it, so the picture never says
        // "signed" before the device has.
        (_, Screen::Signed) => shot.page = Page::Signed(true),
        (_, Screen::Rejected) => shot.page = Page::Signed(false),
        (Family::Nova, Screen::Registered | Screen::Verified) => shot.page = Page::Splash,
        (_, Screen::Registered) => shot.page = Page::Done("Account registered"),
        (_, Screen::Verified) => shot.page = Page::Done("Address verified"),
        (Family::Nova, Screen::Pairing) => shot.page = Page::NovaPairing,
        (_, Screen::Pairing) => {}
        (Family::Slab, _) => {
            shot.page = match screen {
                Screen::Pin => Page::Pin {
                    entered: 0,
                    cursor: -1,
                    pad: 0,
                },
                Screen::OpenApp => Page::OpenApp,
                Screen::Sign | Screen::Register | Screen::Address => Page::Intro(screen),
                _ => Page::Off,
            }
        }
        // Off, the side button, four digits, the tick, gone.
        (Family::Touch, Screen::Pin) => {
            let pad = pass % PIN_PADS.len();
            let taps = PIN_TAPS[pad];
            let starts: Vec<f32> = [0.0, WAKE]
                .into_iter()
                .chain((1..=5).map(|k| WAKE + k as f32 * STEP))
                .collect();
            let at = frame(&starts, ms);
            shot.page = match at {
                0 | 6 => Page::Off,
                n => Page::Pin {
                    entered: n as u8 - 1,
                    cursor: -1,
                    pad,
                },
            };
            if let Some(hint) = tap(Control::Side, ms, WAKE, true) {
                shot.hints.push(hint);
                shot.word = Some(Word::Press);
            }
            for (k, cell) in taps.into_iter().enumerate() {
                if let Some(hint) = tap(Control::Pin(cell), ms, starts[k + 2], false) {
                    shot.hints.push(hint);
                    shot.word = Some(Word::Tap);
                }
            }
            if let Some(hint) = tap(Control::Pin(11), ms, starts[6], true) {
                shot.hints.push(hint);
                shot.word = Some(Word::Tap);
            }
        }
        // Three digits in: the cursor steps twice, both buttons take the
        // fourth, the cursor runs to the tick, both buttons again.
        (Family::Nano, Screen::Pin) => {
            let run_from = 4.0 * STEP;
            let run: Vec<f32> = (0..8).map(|k| run_from + k as f32 * RUN).collect();
            let done = run[7] + STEP;
            let starts: Vec<f32> = [0.0, STEP, 2.0 * STEP, 3.0 * STEP]
                .into_iter()
                .chain(run.iter().copied())
                .chain([done])
                .collect();
            let at = frame(&starts, ms);
            shot.page = match at {
                0..=2 => Page::Pin {
                    entered: 3,
                    cursor: at as i8,
                    pad: 0,
                },
                3 => Page::Pin {
                    entered: 4,
                    cursor: 2,
                    pad: 0,
                },
                4..=11 => Page::Pin {
                    entered: 4,
                    cursor: at as i8 - 1,
                    pad: 0,
                },
                _ => Page::Off,
            };
            for at in [STEP, 2.0 * STEP] {
                if let Some(hint) = tap(Control::Right, ms, at, false) {
                    shot.hints.push(hint);
                    shot.word = Some(Word::Press);
                }
            }
            for at in [3.0 * STEP, done] {
                for control in [Control::Right, Control::Left] {
                    if let Some(hint) = tap(control, ms, at, false) {
                        shot.hints.push(hint);
                        shot.word = Some(Word::PressBoth);
                    }
                }
            }
            if ms >= run_from - LEAD + PRESS && ms <= run[7] + FADE && shot.hints.is_empty() {
                let pressed = run.iter().any(|at| ms >= at - 60.0 && ms <= at + 90.0);
                shot.hints.push(Hint {
                    control: Control::Right,
                    ring: 1.0,
                    fill: if pressed { FILL_LEVEL } else { 0.0 },
                });
                shot.word = Some(Word::Press);
            }
        }
        // "Open app?" read, opened, the app's home, gone.
        (Family::Touch | Family::Nano, Screen::OpenApp) => {
            let at = READ + LEAD;
            shot.page = if ms < at { Page::OpenApp } else { Page::Off };
            if family == Family::Touch {
                if let Some(hint) = tap(Control::Open, ms, at, true) {
                    shot.hints.push(hint);
                    shot.word = Some(Word::Tap);
                }
            } else {
                for control in [Control::Right, Control::Left] {
                    if let Some(hint) = tap(control, ms, at, false) {
                        shot.hints.push(hint);
                        shot.word = Some(Word::PressBoth);
                    }
                }
            }
        }
        // The review, page by page, then the hold on its last page.
        (Family::Touch, Screen::Sign) => {
            let pages = touch_sign_pages(facts);
            let starts = touch_sign_starts(facts);
            let at = frame(&starts, ms);
            let last = pages.len() - 1;
            shot.page = pages[at].0;
            shot.index = (at + 1, pages.len());
            for (i, turn) in starts.iter().enumerate().skip(1) {
                if let Some(hint) = tap(Control::Next, ms, *turn, i == last) {
                    shot.hints.push(hint);
                    shot.word = Some(Word::Tap);
                }
            }
            let from = starts[last];
            let on = from + TOUCH_SIGN[0];
            let down = on + TOUCH_SIGN[1];
            let held = down + TOUCH_SIGN[2];
            shot.line = ramp(ms, down, held);
            shot.ghost = ramp(ms, held, held + 250.0);
            if let Some(hint) = light(Control::Tile, ms, on, down, held, held - RING_OUT) {
                shot.hints.push(hint);
                shot.word = Some(Word::Hold);
            }
        }
        (Family::Touch, Screen::Register) => {
            let approve = TOUCH_INTRO + TOUCH_KEYS;
            let at = approve + READ + LEAD;
            let starts = [0.0, TOUCH_INTRO, approve, at];
            let now = frame(&starts, ms);
            shot.page = [
                Page::Intro(Screen::Register),
                Page::Keys,
                Page::Approve,
                Page::Off,
            ][now];
            shot.index = (now.min(2) + 1, 3);
            for (turn, with_page) in [(TOUCH_INTRO, false), (approve, true)] {
                if let Some(hint) = tap(Control::Next, ms, turn, with_page) {
                    shot.hints.push(hint);
                    shot.word = Some(Word::Tap);
                }
            }
            if let Some(hint) = tap(Control::Approve, ms, at, true) {
                shot.hints.push(hint);
                shot.word = Some(Word::Tap);
            }
        }
        (Family::Touch, Screen::Address) => {
            let at = TOUCH_INTRO + TOUCH_ADDRESS + LEAD;
            let starts = [0.0, TOUCH_INTRO, at];
            let now = frame(&starts, ms);
            shot.page = [Page::Intro(Screen::Address), Page::AddressPage, Page::Off][now];
            shot.index = (now.min(1) + 1, 2);
            if let Some(hint) = tap(Control::Next, ms, TOUCH_INTRO, true) {
                shot.hints.push(hint);
                shot.word = Some(Word::Tap);
            }
            if let Some(hint) = tap(Control::Confirm, ms, at, true) {
                shot.hints.push(hint);
                shot.word = Some(Word::Tap);
            }
        }
        (Family::Nano, Screen::Sign) => {
            let pages = nano_sign_pages(facts);
            let last = pages.len() - 1;
            let starts: Vec<f32> = (0..pages.len()).map(|i| i as f32 * NANO_PAGE).collect();
            let at = frame(&starts, ms);
            shot.page = pages[at];
            shot.index = (at + 1, pages.len());
            for turn in starts.iter().skip(1) {
                if let Some(hint) = tap(Control::Right, ms, *turn, false) {
                    shot.hints.push(hint);
                    shot.word = Some(Word::Press);
                }
            }
            both(&mut shot, ms, starts[last]);
        }
        (Family::Nano, Screen::Register) => {
            let act = 2.0 * NANO_PAGE;
            let mut probe = Shot::still(Page::Off);
            let said = both(&mut probe, ms, act);
            let starts = [0.0, NANO_PAGE, act, said];
            let now = frame(&starts, ms);
            shot.page = [
                Page::Intro(Screen::Register),
                Page::Keys,
                Page::Act("Register account"),
                Page::Off,
            ][now];
            shot.index = (now.min(2) + 1, 3);
            for turn in [NANO_PAGE, act] {
                if let Some(hint) = tap(Control::Right, ms, turn, false) {
                    shot.hints.push(hint);
                    shot.word = Some(Word::Press);
                }
            }
            both(&mut shot, ms, act);
        }
        (Family::Nano, Screen::Address) => {
            let item = NANO_PAGE;
            let act = item + NANO_ADDRESS;
            let mut probe = Shot::still(Page::Off);
            let said = both(&mut probe, ms, act);
            let starts = [0.0, item, act, said];
            let now = frame(&starts, ms);
            shot.page = [
                Page::Intro(Screen::Address),
                Page::Item(Item::Address),
                Page::Act("Confirm"),
                Page::Off,
            ][now];
            shot.index = (now.min(2) + 1, 3);
            for turn in [item, act] {
                if let Some(hint) = tap(Control::Right, ms, turn, false) {
                    shot.hints.push(hint);
                    shot.word = Some(Word::Press);
                }
            }
            both(&mut shot, ms, act);
        }
        // The arrow turns one way and the other, then the tap.
        (Family::Nova, Screen::Side) => {
            let first = SIDE_STILL + SIDE_TURN;
            let at = first + SIDE_TURN;
            shot.page = if ms < at { Page::Side } else { Page::Off };
            shot.clockwise = ms >= first;
            shot.turn = if ms < first {
                -180.0 * in_out(ramp(ms, SIDE_STILL, first))
            } else {
                180.0 * in_out(ramp(ms, first, at))
            };
            if let Some(hint) = tap(Control::EdgeMiddle, ms, at, true) {
                shot.hints.push(hint);
                shot.word = Some(Word::Tap);
            }
        }
        // Two characters typed, the down arrow, both edges held until the
        // arrows meet, the lock opening, the splash, gone.
        (Family::Nova, Screen::Password) => {
            let (a, b) = NOVA_TYPED[pass % NOVA_TYPED.len()];
            let key = |ch: char| {
                let group = NOVA_GROUPS.iter().position(|g| g.contains(ch)).unwrap_or(0);
                let slot = split(NOVA_GROUPS[group])
                    .iter()
                    .position(|s| s.contains(ch))
                    .unwrap_or(0);
                (group, slot)
            };
            let (ka, kb) = (key(a), key(b));
            let taps: Vec<f32> = (0..4).map(|k| UNLOCK_READ + k as f32 * STEP).collect();
            let confirm = taps[3] + UNLOCK_DONE;
            let hold = confirm + UNLOCK_CONFIRM;
            let met = hold + UNLOCK_MEET;
            // The page gone once the arrows have met: what comes after
            // (the lock opening, the splash) is the next state's.
            let gone = met + UNLOCK_MET;
            let starts: Vec<f32> = [0.0]
                .into_iter()
                .chain(taps.iter().copied())
                .chain([confirm, gone])
                .collect();
            let password = |entered, last, groups, depth| Page::Password {
                entered,
                last,
                groups,
                depth,
            };
            shot.page = match frame(&starts, ms) {
                0 => password(0, None, NOVA_GROUPS, 0),
                1 => password(0, None, split(NOVA_GROUPS[ka.0]), 1),
                2 => password(1, Some(a), NOVA_GROUPS, 0),
                3 => password(1, Some(a), split(NOVA_GROUPS[kb.0]), 1),
                4 => password(2, Some(b), NOVA_GROUPS, 0),
                5 => Page::Confirm { last: b },
                _ => Page::Off,
            };
            for (slot, at) in [ka.0, ka.1, kb.0, kb.1].into_iter().zip(&taps) {
                if let Some(hint) = tap(Control::Slot(slot as u8), ms, *at, false) {
                    shot.hints.push(hint);
                    shot.word = Some(Word::Tap);
                }
            }
            if let Some(hint) = tap(Control::EdgeTop, ms, confirm, true) {
                shot.hints.push(hint);
                shot.word = Some(Word::Tap);
            }
            shot.slide = in_out(ramp(ms, hold, met));
            shot.up = 1.0;
            for control in [Control::EdgeTop, Control::EdgeBottom] {
                if let Some(hint) = light(control, ms, hold - EDGE_PRESS, hold, met, met + FADE) {
                    shot.hints.push(hint);
                    shot.word = Some(Word::HoldBoth);
                }
            }
        }
        (Family::Nova, Screen::Sign) => {
            // What the vault is, first; its ">" tapped to go on.
            let head = nova_policy_page(facts);
            if ms < head {
                shot.page = Page::NovaPolicy("Spend from");
                if let Some(hint) = tap(Control::EdgeTop, ms, head, true) {
                    shot.hints.push(hint);
                    shot.word = Some(Word::Tap);
                }
                return shot;
            }
            let ms = ms - head;
            let total = if facts.payment.is_some() {
                swipe_page()
            } else {
                0.0
            };
            if ms < total {
                shot.page = Page::NovaOutput;
                swipe(&mut shot, ms, 0.0);
                if let Some(hint) = tap(Control::EdgeTop, ms, total, false) {
                    shot.hints.push(hint);
                    shot.word = Some(Word::Tap);
                }
            } else {
                let down = total + NOVA_TOTAL[0];
                let met = down + NOVA_TOTAL[1] + NOVA_TOTAL[2] + NOVA_TOTAL[3];
                shot.page = if ms < met { Page::NovaTotal } else { Page::Off };
                edges(
                    &mut shot,
                    ms,
                    down,
                    NOVA_TOTAL[1],
                    NOVA_TOTAL[2],
                    NOVA_TOTAL[3],
                );
            }
        }
        (Family::Nova, Screen::Register) => {
            shot.page = Page::NovaItem;
            let down = NOVA_ITEM + NOVA_TOTAL[0];
            let met = down + NOVA_TOTAL[1] + NOVA_TOTAL[2] + NOVA_TOTAL[3];
            if ms >= met {
                shot.page = Page::Off;
            }
            edges(
                &mut shot,
                ms,
                down,
                NOVA_TOTAL[1],
                NOVA_TOTAL[2],
                NOVA_TOTAL[3],
            );
        }
        (Family::Nova, Screen::Address) => {
            let head = nova_policy_page(facts);
            if ms < head {
                shot.page = Page::NovaPolicy("Receive to");
                if let Some(hint) = tap(Control::EdgeTop, ms, head, true) {
                    shot.hints.push(hint);
                    shot.word = Some(Word::Tap);
                }
                return shot;
            }
            let ms = ms - head;
            let at = swipe_page();
            shot.page = if ms < at {
                Page::NovaAddress
            } else {
                Page::Off
            };
            if ms < at {
                swipe(&mut shot, ms, 0.0);
            } else {
                shot.scroll = 1.0;
            }
            if let Some(hint) = tap(Control::EdgeTop, ms, at, true) {
                shot.hints.push(hint);
                shot.word = Some(Word::Tap);
            }
        }
        (Family::Nova, Screen::Pin | Screen::OpenApp)
        | (Family::Touch | Family::Nano, Screen::Side | Screen::Password) => {}
        (_, Screen::Key | Screen::QrRegister | Screen::QrSign | Screen::QrAddress)
        | (Family::Q | Family::Mk4 | Family::Jade | Family::JadePlus | Family::Krux, _) => {}
    }
    shot
}

/// A tapped group opens over the same three slots: one character a slot,
/// the rest in the last ("6789" into "6", "7", "89").
fn split(group: &'static str) -> [&'static str; 3] {
    match group.len() {
        4 => [&group[0..1], &group[1..2], &group[2..4]],
        _ => [&group[0..1], &group[1..2], &group[2..3]],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts() -> Facts {
        Facts {
            payment: Some(("0.015 BTC".to_string(), "bc1qmadeup".to_string())),
            fee: Some("0.000011 BTC".to_string()),
            total: Some("0.015011 BTC".to_string()),
            ..Facts::default()
        }
    }

    #[test]
    fn the_touchscreens_pin_starts_off_and_takes_four_digits() {
        let at = |ms| shot(Family::Touch, Screen::Pin, &facts(), ms);
        assert_eq!(at(0.0).page, Page::Off);
        assert_eq!(at(0.0).word, None);
        // "Press" on the side button before the page comes on.
        assert_eq!(at(WAKE - 300.0).word, Some(Word::Press));
        assert!(matches!(at(WAKE + 10.0).page, Page::Pin { entered: 0, .. }));
        assert!(matches!(
            at(WAKE + 4.0 * STEP + 10.0).page,
            Page::Pin { entered: 4, .. }
        ));
        // The keypad is another one on the next pass.
        let length = cycle(Family::Touch, Screen::Pin, &facts());
        assert_eq!(length, 8200.0);
        let (Page::Pin { pad: first, .. }, Page::Pin { pad: second, .. }) =
            (at(WAKE + 10.0).page, at(length + WAKE + 10.0).page)
        else {
            panic!("the PIN page")
        };
        assert_ne!(first, second);
    }

    #[test]
    fn the_review_ends_on_the_hold() {
        let f = facts();
        let starts = touch_sign_starts(&f);
        assert_eq!(starts, [0.0, 1800.0, 4400.0, 6000.0]);
        let last = starts[3];
        let held = shot(Family::Touch, Screen::Sign, &f, last + 850.0 + 750.0);
        assert_eq!(held.page, Page::HoldSign);
        assert_eq!(held.index, (4, 4));
        assert_eq!(held.word, Some(Word::Hold));
        assert!((held.line - 0.5).abs() < 0.01);
        // The page ghosts into "Signing transaction" once the hold is over.
        assert_eq!(
            shot(Family::Touch, Screen::Sign, &f, last + 2700.0).ghost,
            1.0
        );
        // Without the transaction's facts: the intro and the hold alone.
        assert_eq!(touch_sign_starts(&Facts::default()), [0.0, 1800.0]);
    }

    #[test]
    fn the_nova_holds_one_edge_then_both() {
        let f = Facts::default();
        let at = |ms| shot(Family::Nova, Screen::Sign, &f, ms);
        assert_eq!(at(0.0).page, Page::NovaTotal);
        assert_eq!(at(900.0).word, Some(Word::Hold));
        assert_eq!(at(900.0).up, 0.0);
        assert_eq!(at(2300.0).word, Some(Word::HoldBoth));
        assert_eq!(at(2300.0).up, 1.0);
        assert_eq!(at(2300.0).slide, 0.0);
        // The arrows have met: the page is gone, and "confirmed" is the
        // next state's page, never the loop's.
        assert_eq!(at(4060.0).page, Page::Off);
        assert_eq!(cycle(Family::Nova, Screen::Sign, &f), 5050.0);
    }

    /// The Nova's first page names the vault before anything else (decided
    /// 2026-11-30): "Spend from" when signing, "Receive to" when checking an
    /// address, its ">" tapped to go on; none when the keys are not known.
    #[test]
    fn the_nova_says_what_it_spends_from_first() {
        let f = Facts {
            keys: Some(5),
            ..Facts::default()
        };
        let sign = |ms| shot(Family::Nova, Screen::Sign, &f, ms);
        assert_eq!(sign(0.0).page, Page::NovaPolicy("Spend from"));
        assert_eq!(sign(NOVA_ITEM - 200.0).word, Some(Word::Tap));
        assert_eq!(sign(NOVA_ITEM).page, Page::NovaTotal);
        assert_eq!(
            cycle(Family::Nova, Screen::Sign, &f),
            NOVA_ITEM + cycle(Family::Nova, Screen::Sign, &Facts::default())
        );
        let check = |ms| shot(Family::Nova, Screen::Address, &f, ms);
        assert_eq!(check(0.0).page, Page::NovaPolicy("Receive to"));
        assert_eq!(check(NOVA_ITEM + 10.0).page, Page::NovaAddress);
    }

    #[test]
    fn the_nova_swipes_its_address_to_the_end() {
        let f = Facts::default();
        let at = |ms| shot(Family::Nova, Screen::Address, &f, ms);
        assert_eq!(at(500.0).scroll, 0.0);
        assert_eq!(at(500.0).word, None);
        assert_eq!(at(1300.0).word, Some(Word::Swipe));
        assert!((at(swipe_page() - 100.0).scroll - 1.0).abs() < 0.001);
        assert_eq!(at(swipe_page() + 10.0).page, Page::Off);
    }

    #[test]
    fn the_password_opens_a_group_then_types_from_it() {
        let at = |ms| shot(Family::Nova, Screen::Password, &Facts::default(), ms);
        assert!(matches!(
            at(0.0).page,
            Page::Password {
                entered: 0,
                depth: 0,
                ..
            }
        ));
        let Page::Password { groups, depth, .. } = at(UNLOCK_READ + 10.0).page else {
            panic!("the password page")
        };
        assert_eq!((groups, depth), (["6", "7", "89"], 1));
        assert!(matches!(
            at(UNLOCK_READ + STEP + 10.0).page,
            Page::Password {
                entered: 1,
                last: Some('6'),
                ..
            }
        ));
    }

    #[test]
    fn a_scene_without_motion_has_no_cycle() {
        let f = Facts::default();
        assert_eq!(cycle(Family::Slab, Screen::Sign, &f), 0.0);
        assert_eq!(cycle(Family::Touch, Screen::AppHome, &f), 0.0);
        assert_eq!(cycle(Family::Nova, Screen::Splash, &f), 0.0);
        // Every scene that moves comes round again.
        for (family, screen) in [
            (Family::Touch, Screen::OpenApp),
            (Family::Touch, Screen::Register),
            (Family::Touch, Screen::Address),
            (Family::Nano, Screen::Pin),
            (Family::Nano, Screen::Sign),
            (Family::Nano, Screen::Register),
            (Family::Nano, Screen::Address),
            (Family::Nova, Screen::Side),
            (Family::Nova, Screen::Register),
        ] {
            let length = cycle(family, screen, &f);
            assert!(length > 0.0, "{family:?} {screen:?}");
            assert_eq!(
                shot(family, screen, &f, 100.0).page,
                shot(family, screen, &f, length + 100.0).page
            );
        }
    }
}
