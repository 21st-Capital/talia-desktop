//! What the Coldcards, the Jades and the Krux play (decided 2026-12-01):
//! each scene is a walk through the device's own pages, read off the makers'
//! simulators (Coldcard Edge 6.6.2, Jade 1.0.42, Krux 26.09.0), one page
//! after the other, each left by the key, the button or the menu item that
//! leaves it on the device, ringed and named.
//!
//! Pure, as `script`: the page, the hint and the moment, so the paces are
//! tested here and the drawings only draw. A demonstration on a timer: it
//! never claims to show the page the device is on.

use super::{
    script::{tap, Control, Family, Page, Shot, Word},
    Facts, Screen,
};

/// A key of a Coldcard. The Q has every one; the keypad models page a long
/// text with their 9 and move down a menu with their 8.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Digit(u8),
    /// ENTER on the Q, the tick on the keypad.
    Ok,
    /// The Q's QR key, which opens its camera.
    Qr,
    /// Down a menu.
    Down,
    /// On through a long text.
    Page,
}

/// A Coldcard's menu: its rows, and the row with the tick, if one has it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CcMenu {
    Home,
    Settings,
    Hardware,
    UsbPort,
}

impl CcMenu {
    pub fn rows(self, q: bool) -> &'static [&'static str] {
        match (self, q) {
            (CcMenu::Home, true) => &[
                "Ready To Sign",
                "Passphrase",
                "Scan Any QR Code",
                "Address Explorer",
                "Advanced/Tools",
                "Settings",
            ],
            (CcMenu::Home, false) => &[
                "Ready To Sign",
                "Passphrase",
                "Address Explorer",
                "Advanced/Tools",
                "Settings",
            ],
            (CcMenu::Settings, _) => &[
                "Login Settings",
                "Hardware On/Off",
                "Multisig/Miniscript",
                "NFC Push Tx",
                "Display Units",
                "Max Network Fee",
                "Idle Timeout",
                "Idle Timeout (on battery)",
                "LCD Brightness (on battery)",
                "Delete PSBTs",
            ],
            (CcMenu::Hardware, _) => &["USB Port", "Virtual Disk", "NFC Sharing"],
            (CcMenu::UsbPort, _) => &["Default On", "Disable USB"],
        }
    }

    /// The row a tick stands beside.
    pub fn ticked(self) -> Option<usize> {
        match self {
            CcMenu::Hardware | CcMenu::UsbPort => Some(0),
            _ => None,
        }
    }
}

/// A long text of a Coldcard, scrolled a screen at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Story {
    /// "Create new miniscript wallet?"
    NewWallet,
    /// "OK TO SEND?"
    Send,
    /// "Address:"
    Address,
    /// "PSBT Signed"
    Signed,
    /// What the USB port's setting is for, before its two choices.
    UsbNote,
}

/// A page of a Coldcard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cc {
    /// Its PIN, in two parts: how many digits of the part are in. The Q
    /// shows its two words under the second part.
    Pin {
        second: bool,
        entered: u8,
    },
    /// The keypad models' own page for the two words.
    Words,
    Menu {
        menu: CcMenu,
        at: u8,
    },
    /// A long text from its row `top`.
    Story {
        story: Story,
        top: u8,
    },
    /// "Saved.", once a vault is kept.
    Saved,
    /// The Q's camera, waiting for a code.
    Scan,
    /// The Q showing the signed transaction as a moving code.
    Qr,
}

/// A page of a Jade. `right` and `tick` say whether the header's right
/// button is the one chosen: the front button presses the chosen one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Jd {
    Home,
    /// "Unlock Jade": the digits in, and the digit under the cursor.
    Pin {
        entered: u8,
        digit: u8,
    },
    /// "Register Descriptor": the name and the script.
    Register,
    /// "Signer 2/3": from 0.
    Signer(u8),
    /// "Register Descriptor" again, over the name: back, or the tick.
    Confirm {
        tick: bool,
    },
    /// "Output 1/1": the address and the amount.
    Output,
    /// "Sign Transaction": the fee; the cross, or the tick.
    Fee {
        tick: bool,
    },
    /// "Verify Address".
    Address {
        tick: bool,
    },
}

/// A menu of the Krux.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KxMenu {
    Login,
    LoadFrom,
    /// The wallet's settings, as loaded and once they are set.
    Wallet {
        set: bool,
    },
    Customize,
    Network,
    Policy,
    Script,
    Home,
    Key,
    WalletMenu,
    Load,
    SignWhat,
    SignTo,
    AddressMenu,
    AddressKind,
}

impl KxMenu {
    pub fn rows(self, testnet: bool) -> &'static [&'static str] {
        match self {
            KxMenu::Login => &[
                "Load Mnemonic",
                "New Mnemonic",
                "Settings",
                "Tools",
                "About",
                "Shutdown",
            ],
            KxMenu::LoadFrom => &[
                "QR Code",
                "Words",
                "From Storage",
                "Other Formats",
                "< Back",
            ],
            KxMenu::Wallet { .. } => &["Load Wallet", "Passphrase", "Customize", "< Back"],
            KxMenu::Customize => &[
                "Network",
                "Policy Type",
                "Script Type",
                "Derivation Path",
                "< Back",
            ],
            KxMenu::Network => &["Mainnet", "Testnet", "< Back"],
            KxMenu::Policy => &[
                "Single-sig",
                "Multisig",
                "Miniscript (Experimental)",
                "< Back",
            ],
            KxMenu::Script => &["Native Segwit - P2WSH", "Taproot - P2TR", "< Back"],
            KxMenu::Home => &[
                "Backup Mnemonic",
                "Extended Public Key",
                "Wallet",
                "Address",
                "Sign",
                "Shutdown",
            ],
            KxMenu::Key if testnet => &["TPUB - Text", "TPUB - QR Code", "< Back"],
            KxMenu::Key => &["XPUB - Text", "XPUB - QR Code", "< Back"],
            KxMenu::WalletMenu => &[
                "Wallet Descriptor",
                "Passphrase",
                "Customize",
                "BIP85",
                "Mnemonic XOR",
                "< Back",
            ],
            KxMenu::Load => &["Load from camera", "Load from SD card", "< Back"],
            KxMenu::SignWhat => &["PSBT", "Message", "< Back"],
            KxMenu::SignTo => &[
                "Review Again",
                "Sign to QR code",
                "Sign to SD card",
                "< Back",
            ],
            KxMenu::AddressMenu => &[
                "Scan Address",
                "List Addresses",
                "Export Addresses",
                "< Back",
            ],
            KxMenu::AddressKind => &["Receive", "Change", "< Back"],
        }
    }

    /// Whether the menu stands under the bar that names the network: every
    /// menu once a seed is loaded.
    pub fn bar(self) -> bool {
        matches!(
            self,
            KxMenu::Home
                | KxMenu::Key
                | KxMenu::WalletMenu
                | KxMenu::Load
                | KxMenu::SignWhat
                | KxMenu::SignTo
                | KxMenu::AddressMenu
                | KxMenu::AddressKind
        )
    }
}

/// A page of the Krux.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kx {
    Menu {
        menu: KxMenu,
        at: u8,
    },
    /// Its camera on a code. `moving`: a code in several frames, with the
    /// bar of the frames read.
    Scan {
        moving: bool,
    },
    /// Its key as a code.
    KeyQr,
    /// "Wallet output descriptor not found." over "Load?".
    NotFound,
    /// The vault it has read, over "Load?".
    Vault,
    /// "Wallet output descriptor loaded!"
    Loaded,
    /// Inputs, Spend, Self-transfer or Change, Fee.
    Review,
    /// "1. Spend:" with its address and amount.
    Spend,
    /// The signed transaction as a code, part by part.
    SignedQr,
    /// "Done?"
    Done,
    /// The address it has read: its code over its groups.
    Address,
    /// "Check that address belongs to this wallet?"
    Check,
    /// "is a valid address!"
    Valid,
}

/// One page of a walk: how long it is read, and what leaves it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Step {
    pub page: Page,
    pub dwell: f32,
    pub press: Option<(Control, Word)>,
}

fn step(page: Page, dwell: f32, control: Control, word: Word) -> Step {
    Step {
        page,
        dwell,
        press: Some((control, word)),
    }
}

/// A page that leaves by itself.
fn pause(page: Page, dwell: f32) -> Step {
    Step {
        page,
        dwell,
        press: None,
    }
}

// ─── The paces, in ms ────────────────────────────────────────────────────────

/// A menu row chosen, a key typed, a page of a text read, a code scanned or
/// shown, the page gone before the walk starts again.
const MENU: f32 = 1300.0;
const TYPE: f32 = 1100.0;
const READ: f32 = 2100.0;
const SHORT: f32 = 1500.0;
const SCAN: f32 = 2600.0;
const SHOW: f32 = 4200.0;
const GONE: f32 = 700.0;

/// Whether a family's scenes are walks.
pub fn walks(family: Family) -> bool {
    matches!(
        family,
        Family::Q | Family::Mk4 | Family::Jade | Family::JadePlus | Family::Krux
    )
}

/// The digits a Coldcard's demonstration types, one set a pass: a prefix of
/// two and a rest of three, never the same twice running.
const CC_PINS: [[u8; 5]; 4] = [
    [1, 2, 5, 8, 3],
    [7, 4, 9, 2, 6],
    [3, 8, 1, 6, 4],
    [9, 5, 2, 7, 1],
];
/// The digits a Jade's demonstration lands on.
const JADE_PINS: [[u8; 6]; 3] = [[4, 7, 1, 9, 2, 6], [8, 3, 5, 0, 7, 1], [2, 9, 6, 4, 0, 5]];

/// The columns and rows of a Coldcard's text screen.
pub fn cc_grid(q: bool) -> (usize, usize) {
    if q {
        (33, 10)
    } else {
        (17, 4)
    }
}

/// How a row of a Coldcard's text is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Style {
    Plain,
    /// The text's heading: reversed on the Q, large on the keypad models.
    Title,
    /// An address's groups: reversed on the Q.
    Boxed,
    /// The line under the text's end.
    Rule,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub text: String,
    pub style: Style,
}

fn row(text: impl Into<String>) -> Row {
    Row {
        text: text.into(),
        style: Style::Plain,
    }
}

/// Words wrapped at `cols`, a word longer than a row cut where the row ends,
/// as the device does.
fn wrap(text: &str, cols: usize) -> Vec<String> {
    let mut rows = Vec::new();
    let mut line = String::new();
    for word in text.split(' ') {
        let mut word = word.to_string();
        loop {
            let room = cols.saturating_sub(line.chars().count() + usize::from(!line.is_empty()));
            if word.chars().count() <= room {
                if !line.is_empty() {
                    line.push(' ');
                }
                line.push_str(&word);
                break;
            }
            if line.is_empty() {
                let head: String = word.chars().take(cols).collect();
                word = word.chars().skip(cols).collect();
                rows.push(head);
            } else {
                rows.push(std::mem::take(&mut line));
            }
        }
    }
    if !line.is_empty() {
        rows.push(line);
    }
    rows
}

/// An amount as a Coldcard prints it: eight decimals, "XTN" off the main
/// network.
pub fn cc_amount(sats: u64, testnet: bool) -> String {
    format!(
        "{}.{:08} {}",
        sats / 100_000_000,
        sats % 100_000_000,
        if testnet { "XTN" } else { "BTC" }
    )
}

/// An address in groups of four, `per_row` groups a row.
pub fn groups(address: &str, per_row: usize) -> Vec<String> {
    let chars: Vec<char> = address.chars().collect();
    let groups: Vec<String> = chars.chunks(4).map(|g| g.iter().collect()).collect();
    groups
        .chunks(per_row.max(1))
        .map(|row| row.join(" "))
        .collect()
}

/// A Coldcard's long text, row by row, as its screen breaks it.
pub fn story(q: bool, story: Story, facts: &Facts) -> Vec<Row> {
    let (cols, _) = cc_grid(q);
    let ok = if q { "ENTER" } else { "OK" };
    let cancel = if q { "CANCEL" } else { "X" };
    let mut rows: Vec<Row> = Vec::new();
    let title = |text: &str| Row {
        text: text.to_string(),
        style: Style::Title,
    };
    let blank = || row("");
    let prose = |rows: &mut Vec<Row>, text: &str| {
        rows.extend(wrap(text, cols).into_iter().map(row));
    };
    let address = |rows: &mut Vec<Row>, address: &str| {
        let per_row = if q { 6 } else { 3 };
        rows.extend(groups(address, per_row).into_iter().map(|text| Row {
            text,
            style: Style::Boxed,
        }));
    };
    match story {
        Story::NewWallet => {
            prose(&mut rows, "Create new miniscript wallet?");
            rows.push(blank());
            if let Some(name) = &facts.name {
                rows.push(row("Wallet Name:"));
                rows.extend(
                    wrap(name, cols - 2)
                        .into_iter()
                        .map(|l| row(format!("  {l}"))),
                );
                rows.push(blank());
            }
            if let Some(taproot) = facts.taproot {
                rows.push(row(if taproot {
                    "Taproot P2TR"
                } else {
                    "Segwit P2WSH"
                }));
                rows.push(blank());
            }
            if let Some(policy) = &facts.policy {
                let chars: Vec<char> = policy.chars().collect();
                rows.extend(
                    chars
                        .chunks(cols)
                        .map(|l| row(l.iter().collect::<String>())),
                );
                rows.push(blank());
            }
            prose(
                &mut rows,
                "Press (1) to see extended public keys, OK to approve, X to cancel.",
            );
        }
        Story::Send => {
            rows.push(title("OK TO SEND?"));
            rows.push(blank());
            if let Some(name) = &facts.name {
                prose(&mut rows, &format!("Wallet: {name}"));
                rows.push(blank());
            }
            let amount = facts
                .pay_sats
                .map(|sats| cc_amount(sats, facts.testnet))
                .or_else(|| facts.payment.as_ref().map(|(amount, _)| amount.clone()));
            let fee = facts
                .fee_sats
                .map(|sats| cc_amount(sats, facts.testnet))
                .or_else(|| facts.fee.clone());
            if let Some(amount) = &amount {
                prose(&mut rows, &format!("Sending {amount}"));
            }
            if let Some(fee) = &fee {
                prose(&mut rows, &format!("Network fee {fee}"));
            }
            if amount.is_some() || fee.is_some() {
                rows.push(blank());
            }
            let count =
                |n: usize, one: &str| format!(" {n} {one}{}", if n == 1 { "" } else { "s" });
            if let Some(inputs) = facts.inputs {
                rows.push(row(count(inputs, "input")));
            }
            if let Some(outputs) = facts.outputs {
                rows.push(row(count(outputs, "output")));
            }
            if facts.inputs.is_some() || facts.outputs.is_some() {
                rows.push(blank());
            }
            if let (Some(amount), Some((_, to))) = (&amount, &facts.payment) {
                rows.push(row(amount.clone()));
                rows.push(row(" - to address -"));
                address(&mut rows, to);
                rows.push(blank());
            }
            prose(
                &mut rows,
                &format!(
                    "Press {ok} to approve and sign transaction. Press (2) to explore transaction. {cancel} to abort."
                ),
            );
        }
        Story::Address => {
            rows.push(title("Address:"));
            rows.push(blank());
            if let Some(shown) = &facts.address {
                address(&mut rows, shown);
                rows.push(blank());
            }
            if let Some(name) = &facts.name {
                rows.push(row("Wallet:"));
                rows.extend(
                    wrap(name, cols - 2)
                        .into_iter()
                        .map(|l| row(format!("  {l}"))),
                );
                rows.push(blank());
            }
            if let Some(index) = facts.index {
                rows.push(row("Index:"));
                rows.push(row(format!("  {index}")));
                rows.push(blank());
                rows.push(row("Change:"));
                rows.push(row("  False"));
                rows.push(blank());
            }
            prose(
                &mut rows,
                "Compare this payment address to the one shown on your other, less-trusted, software.",
            );
        }
        Story::Signed => {
            rows.push(title("PSBT Signed"));
            rows.push(blank());
            prose(&mut rows, "Partly Signed PSBT shared via USB.");
            // The page ends here on the screen: no rule under it.
            return rows;
        }
        Story::UsbNote => {
            prose(
                &mut rows,
                "Blocks any data over USB port. Useful when your plan is air-gap usage.",
            );
        }
    }
    rows.push(Row {
        text: String::new(),
        style: Style::Rule,
    });
    rows
}

/// The rows each screen of a long text starts at: a screen at a time, the
/// last screen ending on the text's end.
pub fn story_tops(q: bool, kind: Story, facts: &Facts) -> Vec<u8> {
    let (_, rows) = cc_grid(q);
    let length = story(q, kind, facts).len();
    let mut tops = vec![0u8];
    let mut top = 0;
    while top + rows < length {
        top += rows;
        tops.push(top.min(length.saturating_sub(1)) as u8);
    }
    tops
}

/// A long text, read a screen at a time and left by its last key.
fn read_story(q: bool, kind: Story, facts: &Facts, last: Option<Key>) -> Vec<Step> {
    let tops = story_tops(q, kind, facts);
    let pace = if q { READ } else { SHORT };
    let count = tops.len();
    tops.into_iter()
        .enumerate()
        .map(|(i, top)| {
            let page = Page::Cc(Cc::Story { story: kind, top });
            if i + 1 < count {
                step(page, pace, Control::Key(Key::Page), Word::Press)
            } else {
                match last {
                    Some(key) => step(page, pace + 500.0, Control::Key(key), Word::Press),
                    None => pause(page, pace + 500.0),
                }
            }
        })
        .collect()
}

fn cc_menu(menu: CcMenu, from: u8, to: u8) -> Vec<Step> {
    let page = |at| Page::Cc(Cc::Menu { menu, at });
    let mut steps = Vec::new();
    if from != to {
        steps.push(step(page(from), MENU, Control::Key(Key::Down), Word::Press));
    }
    steps.push(step(page(to), MENU, Control::Key(Key::Ok), Word::Press));
    steps
}

fn coldcard(q: bool, screen: Screen, facts: &Facts, pass: usize) -> Vec<Step> {
    let menu = |menu, at| Page::Cc(Cc::Menu { menu, at });
    let home = menu(CcMenu::Home, 0);
    match screen {
        Screen::Off | Screen::Side | Screen::Password | Screen::Pairing | Screen::Splash => {
            Vec::new()
        }
        // The PIN in its two parts with the two words between, then the
        // USB port, off on a new Coldcard: it answers its cable only once
        // both are done.
        Screen::Pin | Screen::OpenApp => {
            let digits = CC_PINS[pass % CC_PINS.len()];
            let pin = |second, entered| Page::Cc(Cc::Pin { second, entered });
            let key = |digit| Control::Key(Key::Digit(digit));
            let mut steps = vec![
                step(pin(false, 0), SHORT, key(digits[0]), Word::Press),
                step(pin(false, 1), TYPE, key(digits[1]), Word::Press),
                step(pin(false, 2), TYPE, Control::Key(Key::Ok), Word::Press),
            ];
            if !q {
                steps.push(step(
                    Page::Cc(Cc::Words),
                    READ,
                    Control::Key(Key::Ok),
                    Word::Press,
                ));
            }
            steps.push(step(
                pin(true, 0),
                if q { READ } else { SHORT },
                key(digits[2]),
                Word::Press,
            ));
            steps.push(step(pin(true, 1), TYPE, key(digits[3]), Word::Press));
            steps.push(step(pin(true, 2), TYPE, key(digits[4]), Word::Press));
            steps.push(step(pin(true, 3), TYPE, Control::Key(Key::Ok), Word::Press));
            let settings = CcMenu::Home.rows(q).len() as u8 - 1;
            steps.extend(cc_menu(CcMenu::Home, 0, settings));
            steps.extend(cc_menu(CcMenu::Settings, 0, 1));
            steps.extend(cc_menu(CcMenu::Hardware, 0, 0));
            steps.extend(read_story(q, Story::UsbNote, facts, Some(Key::Ok)));
            steps.extend(cc_menu(CcMenu::UsbPort, 0, 0));
            steps
        }
        Screen::AppHome | Screen::Rejected | Screen::Verified => vec![pause(home, 0.0)],
        Screen::Signed => vec![pause(
            Page::Cc(Cc::Story {
                story: Story::Signed,
                top: 0,
            }),
            0.0,
        )],
        Screen::Registered => vec![pause(Page::Cc(Cc::Saved), 0.0)],
        Screen::Sign => read_story(q, Story::Send, facts, Some(Key::Ok)),
        Screen::Register => read_story(q, Story::NewWallet, facts, Some(Key::Ok)),
        Screen::Address => read_story(q, Story::Address, facts, Some(Key::Ok)),
        // By QR codes, the Q alone: its QR key, its camera on the code,
        // then the same pages as on its cable.
        Screen::QrRegister | Screen::QrSign | Screen::Key | Screen::QrAddress => {
            let mut steps = vec![
                step(home, MENU, Control::Key(Key::Qr), Word::Press),
                pause(Page::Cc(Cc::Scan), SCAN),
            ];
            if screen == Screen::QrSign {
                steps.extend(read_story(q, Story::Send, facts, Some(Key::Ok)));
                steps.push(pause(Page::Cc(Cc::Qr), SHOW));
            } else {
                steps.extend(read_story(q, Story::NewWallet, facts, Some(Key::Ok)));
                steps.push(pause(Page::Cc(Cc::Saved), SHORT));
            }
            steps
        }
    }
}

fn jade(screen: Screen, facts: &Facts, pass: usize) -> Vec<Step> {
    let page = Page::Jade;
    let front = |p: Jd, dwell: f32| step(page(p), dwell, Control::Front, Word::Press);
    let scroll = |p: Jd| step(page(p), SHORT, Control::Wheel, Word::Scroll);
    match screen {
        Screen::Off | Screen::Side | Screen::Password | Screen::Pairing | Screen::Splash => {
            Vec::new()
        }
        // Six digits: each is scrolled to, then pressed.
        Screen::Pin | Screen::OpenApp => {
            let digits = JADE_PINS[pass % JADE_PINS.len()];
            let mut steps = Vec::new();
            for (i, digit) in digits.into_iter().enumerate() {
                let entered = i as u8;
                // The cursor comes up on another digit: it is scrolled to
                // the one wanted.
                let first = (digit + 3 + i as u8) % 10;
                steps.push(step(
                    page(Jd::Pin {
                        entered,
                        digit: first,
                    }),
                    if i == 0 { MENU } else { TYPE },
                    Control::Wheel,
                    Word::Scroll,
                ));
                steps.push(front(Jd::Pin { entered, digit }, TYPE));
            }
            steps
        }
        Screen::AppHome
        | Screen::Signed
        | Screen::Registered
        | Screen::Verified
        | Screen::Rejected => vec![pause(page(Jd::Home), 0.0)],
        Screen::Register | Screen::QrRegister | Screen::Key => {
            let mut steps = vec![front(Jd::Register, READ)];
            for i in 0..facts.signers.len().min(9) {
                steps.push(front(Jd::Signer(i as u8), READ));
            }
            steps.push(scroll(Jd::Confirm { tick: false }));
            steps.push(front(Jd::Confirm { tick: true }, SHORT));
            steps
        }
        Screen::Sign | Screen::QrSign => {
            let mut steps = Vec::new();
            if facts.payment.is_some() {
                steps.push(front(Jd::Output, READ + 500.0));
            }
            steps.push(scroll(Jd::Fee { tick: false }));
            steps.push(front(Jd::Fee { tick: true }, SHORT));
            steps
        }
        Screen::Address | Screen::QrAddress => vec![
            step(
                page(Jd::Address { tick: false }),
                READ + 900.0,
                Control::Wheel,
                Word::Scroll,
            ),
            front(Jd::Address { tick: true }, SHORT),
        ],
    }
}

fn krux(screen: Screen, facts: &Facts) -> Vec<Step> {
    let page = Page::Krux;
    let choose = |p: Kx, dwell: f32| step(page(p), dwell, Control::Item, Word::Choose);
    let menu = |menu: KxMenu, at: u8| choose(Kx::Menu { menu, at }, MENU);
    match screen {
        // Its seed loaded, its wallet set to the vault's account, then its
        // key as a code.
        Screen::Key => {
            let mut steps = vec![
                menu(KxMenu::Login, 0),
                menu(KxMenu::LoadFrom, 0),
                pause(page(Kx::Scan { moving: false }), SCAN),
                menu(KxMenu::Wallet { set: false }, 2),
            ];
            if facts.testnet {
                steps.push(menu(KxMenu::Customize, 0));
                steps.push(menu(KxMenu::Network, 1));
            }
            steps.push(menu(KxMenu::Customize, 1));
            steps.push(menu(KxMenu::Policy, 2));
            steps.push(menu(KxMenu::Customize, 2));
            steps.push(menu(
                KxMenu::Script,
                u8::from(facts.taproot.unwrap_or(true)),
            ));
            steps.push(menu(KxMenu::Customize, 4));
            steps.push(menu(KxMenu::Wallet { set: true }, 0));
            steps.push(menu(KxMenu::Home, 1));
            steps.push(menu(KxMenu::Key, 1));
            steps.push(pause(page(Kx::KeyQr), SHOW));
            steps
        }
        Screen::Register | Screen::QrRegister => vec![
            menu(KxMenu::Home, 2),
            menu(KxMenu::WalletMenu, 0),
            choose(Kx::NotFound, SHORT),
            menu(KxMenu::Load, 0),
            pause(page(Kx::Scan { moving: true }), SCAN + 600.0),
            choose(Kx::Vault, READ + 900.0),
            pause(page(Kx::Loaded), SHORT),
        ],
        Screen::Sign | Screen::QrSign => vec![
            menu(KxMenu::Home, 4),
            menu(KxMenu::SignWhat, 0),
            menu(KxMenu::Load, 0),
            pause(page(Kx::Scan { moving: true }), SCAN + 600.0),
            choose(Kx::Review, READ + 600.0),
            choose(Kx::Spend, READ),
            menu(KxMenu::SignTo, 1),
            pause(page(Kx::SignedQr), SHOW),
            choose(Kx::Done, SHORT),
        ],
        Screen::Address | Screen::QrAddress => vec![
            menu(KxMenu::Home, 3),
            menu(KxMenu::AddressMenu, 0),
            menu(KxMenu::AddressKind, 0),
            pause(page(Kx::Scan { moving: false }), SCAN),
            choose(Kx::Address, READ),
            choose(Kx::Check, SHORT),
            pause(page(Kx::Valid), READ),
        ],
        _ => Vec::new(),
    }
}

/// The pages a scene walks, in order. One page that leaves by itself and
/// lasts no time stands still.
pub fn steps(family: Family, screen: Screen, facts: &Facts, pass: usize) -> Vec<Step> {
    match family {
        Family::Q => coldcard(true, screen, facts, pass),
        Family::Mk4 => match screen {
            // The keypad models have no camera.
            Screen::QrRegister => coldcard(false, Screen::Register, facts, pass),
            Screen::QrSign => coldcard(false, Screen::Sign, facts, pass),
            Screen::QrAddress => coldcard(false, Screen::Address, facts, pass),
            Screen::Key => Vec::new(),
            _ => coldcard(false, screen, facts, pass),
        },
        Family::Jade | Family::JadePlus => jade(screen, facts, pass),
        Family::Krux => krux(screen, facts),
        _ => Vec::new(),
    }
}

/// How long one pass is; 0 for a scene that stands still.
pub fn cycle(family: Family, screen: Screen, facts: &Facts) -> f32 {
    let total: f32 = steps(family, screen, facts, 0)
        .iter()
        .map(|step| step.dwell)
        .sum();
    if total <= 0.0 {
        0.0
    } else {
        total + GONE
    }
}

/// The device `ms` into the scene.
pub fn shot(family: Family, screen: Screen, facts: &Facts, ms: f32) -> Shot {
    let length = cycle(family, screen, facts);
    if length <= 0.0 {
        let page = steps(family, screen, facts, 0)
            .first()
            .map_or(Page::Off, |step| step.page);
        return Shot::still(page);
    }
    let pass = (ms / length).floor().max(0.0);
    let at = ms - pass * length;
    let steps = steps(family, screen, facts, pass as usize);
    let mut shot = Shot::still(Page::Off);
    let mut from = 0.0;
    for (i, step) in steps.iter().enumerate() {
        let until = from + step.dwell;
        if at >= from && at < until {
            shot.page = step.page;
            shot.index = (i + 1, steps.len());
            // How far into its own page, for a mark that moves by itself.
            shot.scroll = ((at - from) / step.dwell).clamp(0.0, 1.0);
        }
        if let Some((control, word)) = step.press {
            // A key stays lit a moment after the page turns; what is
            // drawn on the page goes with it.
            let with_page = control == Control::Item;
            if let Some(hint) = tap(control, at, until, with_page) {
                shot.hints.push(hint);
                shot.word = Some(word);
            }
        }
        from = until;
    }
    shot.ms = ms;
    shot
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts() -> Facts {
        Facts {
            testnet: true,
            name: Some("Talia Test Vault".to_string()),
            policy: Some("tr(@0/**,and_v(v:pk(@1/**),older(52560)))".to_string()),
            taproot: Some(true),
            payment: Some((
                "0.0003 TBTC".to_string(),
                "tb1qvux25709r4uw6rzc8wyl7wwecjdhrx0873q8sh".to_string(),
            )),
            pay_sats: Some(30_000),
            fee_sats: Some(284),
            inputs: Some(1),
            outputs: Some(2),
            address: Some(
                "tb1p3y39r2zhnyfltjzwduqvjtc2n2vnp53cn6t96rvj2q2ztwrshkgqmsfh15".to_string(),
            ),
            index: Some(3),
            ..Facts::default()
        }
    }

    fn texts(q: bool, kind: Story) -> Vec<String> {
        story(q, kind, &facts())
            .into_iter()
            .map(|row| row.text)
            .collect()
    }

    /// The Q breaks its pages as its simulator does (Edge 6.6.2).
    #[test]
    fn the_q_prints_its_own_rows() {
        assert_eq!(
            texts(true, Story::NewWallet),
            [
                "Create new miniscript wallet?",
                "",
                "Wallet Name:",
                "  Talia Test Vault",
                "",
                "Taproot P2TR",
                "",
                "tr(@0/**,and_v(v:pk(@1/**),older(",
                "52560)))",
                "",
                "Press (1) to see extended public",
                "keys, OK to approve, X to cancel.",
                ""
            ]
        );
        let send = texts(true, Story::Send);
        assert_eq!(
            send[..10],
            [
                "OK TO SEND?",
                "",
                "Wallet: Talia Test Vault",
                "",
                "Sending 0.00030000 XTN",
                "Network fee 0.00000284 XTN",
                "",
                " 1 input",
                " 2 outputs",
                ""
            ]
        );
        assert_eq!(
            send[10..14],
            [
                "0.00030000 XTN",
                " - to address -",
                "tb1q vux2 5709 r4uw 6rzc 8wyl",
                "7wwe cjdh rx08 73q8 sh"
            ]
        );
        assert_eq!(
            send[15..18],
            [
                "Press ENTER to approve and sign",
                "transaction. Press (2) to explore",
                "transaction. CANCEL to abort."
            ]
        );
        let address = texts(true, Story::Address);
        assert_eq!(address[2], "tb1p 3y39 r2zh nyfl tjzw duqv");
        assert!(address.contains(&"the one shown on your other,".to_string()));
    }

    /// The keypad models say OK and X, on a screen of four rows.
    #[test]
    fn the_mk4_says_ok_and_pages_by_four_rows() {
        let send = texts(false, Story::Send).join(" ");
        assert!(send.contains("Press OK to approve"), "{send}");
        assert!(send.contains("X to abort."), "{send}");
        assert!(texts(false, Story::Send)
            .iter()
            .all(|row| row.chars().count() <= 17));
        let tops = story_tops(false, Story::Send, &facts());
        assert!(tops.len() > 3);
        assert!(tops.windows(2).all(|pair| pair[1] - pair[0] <= 4));
        assert_eq!(story_tops(true, Story::Send, &facts()), [0, 10]);
    }

    #[test]
    fn a_coldcard_types_its_pin_in_two_parts_then_turns_usb_on() {
        let f = Facts::default();
        let pages: Vec<Page> = steps(Family::Q, Screen::Pin, &f, 0)
            .into_iter()
            .map(|step| step.page)
            .collect();
        assert_eq!(
            pages[0],
            Page::Cc(Cc::Pin {
                second: false,
                entered: 0
            })
        );
        assert!(pages.contains(&Page::Cc(Cc::Pin {
            second: true,
            entered: 3
        })));
        // The Q shows its words under the second part; the keypad models
        // on a page of their own.
        assert!(!pages.contains(&Page::Cc(Cc::Words)));
        assert!(steps(Family::Mk4, Screen::Pin, &f, 0)
            .iter()
            .any(|step| step.page == Page::Cc(Cc::Words)));
        assert_eq!(
            pages.last(),
            Some(&Page::Cc(Cc::Menu {
                menu: CcMenu::UsbPort,
                at: 0
            }))
        );
        // Another PIN on the next pass.
        let first = |pass| steps(Family::Q, Screen::Pin, &f, pass)[0].press;
        assert_ne!(first(0), first(1));
    }

    #[test]
    fn the_q_signs_by_qr_from_its_qr_key_to_the_signed_code() {
        let f = facts();
        let walk = steps(Family::Q, Screen::QrSign, &f, 0);
        assert_eq!(walk[0].press, Some((Control::Key(Key::Qr), Word::Press)));
        assert_eq!(walk[1].page, Page::Cc(Cc::Scan));
        assert_eq!(walk.last().unwrap().page, Page::Cc(Cc::Qr));
        // ENTER on the last screen of "OK TO SEND?", the page key before.
        let stories: Vec<&Step> = walk
            .iter()
            .filter(|step| matches!(step.page, Page::Cc(Cc::Story { .. })))
            .collect();
        assert_eq!(
            stories.first().unwrap().press,
            Some((Control::Key(Key::Page), Word::Press))
        );
        assert_eq!(
            stories.last().unwrap().press,
            Some((Control::Key(Key::Ok), Word::Press))
        );
        // The keypad models have no camera: the same scene is their cable's.
        assert!(steps(Family::Mk4, Screen::QrSign, &f, 0)
            .iter()
            .all(|step| !matches!(step.page, Page::Cc(Cc::Scan | Cc::Qr))));
    }

    /// A Jade's tick is never chosen when its page comes up: it is
    /// scrolled to, then the front button pressed.
    #[test]
    fn a_jade_scrolls_to_the_tick_before_it_presses() {
        let f = facts();
        for (screen, before, after) in [
            (
                Screen::Sign,
                Jd::Fee { tick: false },
                Jd::Fee { tick: true },
            ),
            (
                Screen::Address,
                Jd::Address { tick: false },
                Jd::Address { tick: true },
            ),
            (
                Screen::Register,
                Jd::Confirm { tick: false },
                Jd::Confirm { tick: true },
            ),
        ] {
            let walk = steps(Family::Jade, screen, &f, 0);
            let at = walk
                .iter()
                .position(|step| step.page == Page::Jade(before))
                .unwrap();
            assert_eq!(walk[at].press, Some((Control::Wheel, Word::Scroll)));
            assert_eq!(walk[at + 1].page, Page::Jade(after));
            assert_eq!(walk[at + 1].press, Some((Control::Front, Word::Press)));
        }
        // Six digits.
        assert_eq!(steps(Family::JadePlus, Screen::Pin, &f, 0).len(), 12);
    }

    #[test]
    fn the_krux_walks_its_own_menus() {
        let f = facts();
        let menus = |screen| -> Vec<(KxMenu, u8)> {
            steps(Family::Krux, screen, &f, 0)
                .into_iter()
                .filter_map(|step| match step.page {
                    Page::Krux(Kx::Menu { menu, at }) => Some((menu, at)),
                    _ => None,
                })
                .collect()
        };
        let named = |(menu, at): (KxMenu, u8)| menu.rows(true)[at as usize];
        let key: Vec<&str> = menus(Screen::Key).into_iter().map(named).collect();
        assert_eq!(
            key,
            [
                "Load Mnemonic",
                "QR Code",
                "Customize",
                "Network",
                "Testnet",
                "Policy Type",
                "Miniscript (Experimental)",
                "Script Type",
                "Taproot - P2TR",
                "< Back",
                "Load Wallet",
                "Extended Public Key",
                "TPUB - QR Code"
            ]
        );
        let sign: Vec<&str> = menus(Screen::QrSign).into_iter().map(named).collect();
        assert_eq!(
            sign,
            ["Sign", "PSBT", "Load from camera", "Sign to QR code"]
        );
        let address: Vec<&str> = menus(Screen::QrAddress).into_iter().map(named).collect();
        assert_eq!(address, ["Address", "Scan Address", "Receive"]);
        let load: Vec<&str> = menus(Screen::QrRegister).into_iter().map(named).collect();
        assert_eq!(load, ["Wallet", "Wallet Descriptor", "Load from camera"]);
        // On the main network its menu says XPUB, and the network is left.
        let main = Facts::default();
        assert!(steps(Family::Krux, Screen::Key, &main, 0)
            .iter()
            .all(|step| !matches!(
                step.page,
                Page::Krux(Kx::Menu {
                    menu: KxMenu::Network,
                    ..
                })
            )));
        assert_eq!(KxMenu::Key.rows(false)[1], "XPUB - QR Code");
    }

    #[test]
    fn every_walk_comes_round_and_names_what_is_pressed() {
        let f = facts();
        for family in [
            Family::Q,
            Family::Mk4,
            Family::Jade,
            Family::JadePlus,
            Family::Krux,
        ] {
            for screen in [
                Screen::Pin,
                Screen::Sign,
                Screen::Register,
                Screen::Address,
                Screen::Key,
                Screen::QrRegister,
                Screen::QrSign,
                Screen::QrAddress,
            ] {
                // The demonstration's PIN comes round after twelve passes.
                let length = cycle(family, screen, &f);
                if length <= 0.0 {
                    continue;
                }
                assert_eq!(
                    shot(family, screen, &f, 100.0).page,
                    shot(family, screen, &f, 12.0 * length + 100.0).page,
                    "{family:?} {screen:?}"
                );
                // The page is gone before the walk starts again.
                assert_eq!(
                    shot(family, screen, &f, length - 100.0).page,
                    Page::Off,
                    "{family:?} {screen:?}"
                );
                // A hint never comes without its word.
                let mut ms = 0.0;
                while ms < length {
                    let shot = shot(family, screen, &f, ms);
                    assert_eq!(
                        shot.hints.is_empty(),
                        shot.word.is_none(),
                        "{family:?} {screen:?} {ms}"
                    );
                    ms += 50.0;
                }
            }
            // At rest it stands still.
            assert_eq!(cycle(family, Screen::AppHome, &f), 0.0);
            assert_eq!(cycle(family, Screen::Signed, &f), 0.0);
        }
        assert_eq!(cycle(Family::Krux, Screen::Pin, &f), 0.0);
    }
}
