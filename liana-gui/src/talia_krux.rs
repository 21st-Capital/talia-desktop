//! Talia Desktop: the Krux (decided 2026-11-30), as on Talia for iPhone: a
//! signing device that is never plugged in. It talks by QR codes alone, both
//! ways: Talia shows it a code and reads the code it shows back with the
//! computer's camera.
//!
//!   - Its key: "Extended Public Key", then "XPUB - QR Code", one code of
//!     `[fingerprint/path]xpub`, read like a pasted key.
//!   - A vault: the descriptor and the vault's name as a moving code (BBQr)
//!     in frames small enough for the Krux's camera.
//!   - Signing: the transaction as a moving code, slimmed as the iPhone app
//!     slims it; the Krux answers in the same format, trimmed to its
//!     signatures, and what it answers is merged like an imported file.
//!
//! The Krux keeps nothing after it is switched off: the guide says so, in
//! the iPhone app's words. Nothing here signs or holds a key.

use std::{collections::HashSet, str::FromStr, time::Duration};

use iced::{
    widget::{column, image, qr_code, Space},
    Alignment, Length, Subscription, Task,
};
use liana::miniscript::{
    bitcoin::{bip32::Fingerprint, psbt::Psbt, Network},
    descriptor::DescriptorPublicKey,
};
use liana_ui::{
    component::{
        button,
        device::{self, art::Screen, Facts, Model},
        text::new,
    },
    spacing::VSpacing,
    theme,
    widget::{Column, Container, Element},
};

use crate::{
    bbqr, t,
    talia_camera::{self, Access, Event as CameraEvent},
};

/// Bytes per frame: the densest code the Krux's camera reads whole (the
/// iPhone app's `KRUX_FRAME_BYTES`).
pub const FRAME_BYTES: usize = 75;

/// The Krux reads a moving code at the iPhone app's own pace.
const FRAME_TIME: Duration = Duration::from_millis(300);

const QR_SIZE: f32 = 220.0;
const PREVIEW: (f32, f32) = (400.0, 225.0);

// ─── What the Krux is shown and what it shows ────────────────────────────────

/// A descriptor without its checksum, whose absence the Krux accepts and
/// whose presence ties the text to one spelling.
fn without_checksum(descriptor: &str) -> &str {
    descriptor
        .rsplit_once('#')
        .map_or(descriptor, |(body, _)| body)
        .trim()
}

/// The vault as the Krux loads it: JSON with the vault's name, which the
/// Krux shows and uses for the file it saves on its memory card, and the
/// descriptor.
pub fn vault_payload(descriptor: &str, label: &str) -> String {
    serde_json::json!({ "label": label, "descriptor": without_checksum(descriptor) }).to_string()
}

/// The vault's code for the Krux's camera.
pub fn vault_frames(descriptor: &str, label: &str) -> Result<Vec<String>, bbqr::Error> {
    bbqr::encode_in(
        vault_payload(descriptor, label).as_bytes(),
        bbqr::FileType::Text,
        FRAME_BYTES,
    )
}

/// A transaction as the Krux needs it: the parent transaction of an input
/// that pays to a taproot address is dropped, since a taproot signature
/// commits to the amounts themselves; every key's derivation is kept, which
/// the Krux matches against the vault.
pub fn slim(mut psbt: Psbt) -> Psbt {
    for input in &mut psbt.inputs {
        let taproot = input
            .witness_utxo
            .as_ref()
            .is_some_and(|utxo| utxo.script_pubkey.is_p2tr());
        if taproot {
            input.non_witness_utxo = None;
        }
    }
    psbt
}

/// The transaction's code for the Krux's camera.
pub fn psbt_frames(psbt: &Psbt) -> Result<Vec<String>, bbqr::Error> {
    bbqr::encode_in(
        &slim(psbt.clone()).serialize(),
        bbqr::FileType::Psbt,
        FRAME_BYTES,
    )
}

/// The Krux's key code, read: `[fingerprint/path]xpub`, as a key the vault
/// builder takes. A key without its fingerprint and path is not what the
/// Krux shows, and is refused: the vault needs both to be signed.
pub fn parse_key(text: &str) -> Option<String> {
    let typed = text.trim();
    let bytes = typed.as_bytes();
    let origin = bytes.first() == Some(&b'[')
        && bytes.len() > 10
        && bytes[1..9].iter().all(u8::is_ascii_hexdigit)
        && bytes[9] == b'/';
    if !origin {
        return None;
    }
    // Hardened steps as the builder writes them, in the origin alone: the
    // key itself has these letters too.
    let (origin, key) = typed.split_once(']')?;
    let typed = format!("{}]{key}", origin.replace(['h', 'H'], "'"));
    match DescriptorPublicKey::from_str(&typed) {
        Ok(DescriptorPublicKey::XPub(key)) if key.origin.is_some() => Some(typed),
        _ => None,
    }
}

/// Whose signatures `signed` carries that `ours` does not have yet, by the
/// key each signature is made with: the Krux answers trimmed to its
/// signatures, so the keys' fingerprints are read from our own copy.
pub fn new_signers(ours: &Psbt, signed: &Psbt) -> HashSet<Fingerprint> {
    let mut signers = HashSet::new();
    if ours.unsigned_tx.compute_txid() != signed.unsigned_tx.compute_txid() {
        return signers;
    }
    for (own, theirs) in ours.inputs.iter().zip(&signed.inputs) {
        for key in theirs.partial_sigs.keys() {
            if own.partial_sigs.contains_key(key) {
                continue;
            }
            if let Some((fingerprint, _)) = own.bip32_derivation.get(&key.inner) {
                signers.insert(*fingerprint);
            }
        }
        for at in theirs.tap_script_sigs.keys() {
            if own.tap_script_sigs.contains_key(at) {
                continue;
            }
            if let Some((_, (fingerprint, _))) = own.tap_key_origins.get(&at.0) {
                signers.insert(*fingerprint);
            }
        }
        if theirs.tap_key_sig.is_some() && own.tap_key_sig.is_none() {
            if let Some((_, (fingerprint, _))) = own
                .tap_internal_key
                .and_then(|key| own.tap_key_origins.get(&key))
            {
                signers.insert(*fingerprint);
            }
        }
    }
    signers
}

// ─── The words: the Krux's own screens, in the order it shows them ───────────

/// Reading a key for a vault being built: the Krux is first set to the
/// account the vault takes, SegWit miniscript (BIP-48 script type 2'), as
/// every new vault is SegWit (decided 2026-12-07).
pub fn key_steps(network: Network) -> Vec<String> {
    let test = network != Network::Bitcoin;
    let settings = if test {
        t!("krux-settings-segwit-test")
    } else {
        t!("krux-settings-segwit")
    };
    // Talia: the menu item as the Krux names it on this network (decided
    // 2026-12-01): "TPUB - QR Code" on testnet.
    let qr = if test {
        "TPUB - QR Code"
    } else {
        "XPUB - QR Code"
    };
    vec![
        t!("krux-key-step-seed"),
        t!("krux-key-step-settings", settings = settings),
        t!("krux-key-step-scan", qr = qr),
    ]
}

/// Loading the vault from the code Talia shows.
pub fn load_steps() -> Vec<String> {
    vec![t!("krux-load-step-camera"), t!("krux-load-step-scan")]
}

pub fn sign_steps() -> Vec<String> {
    vec![
        t!("krux-sign-step-load"),
        t!("krux-sign-step-check"),
        t!("krux-sign-step-scan"),
    ]
}

pub fn address_steps() -> Vec<String> {
    vec![
        t!("krux-load-reminder"),
        t!("krux-address-step-scan"),
        t!("krux-address-step-check"),
        t!("krux-address-step-result"),
    ]
}

// ─── The camera ──────────────────────────────────────────────────────────────

/// What a scan gave: a code's text, or the bytes of a moving code once all
/// its frames are in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Read {
    Text(String),
    Bytes(Vec<u8>),
}

enum Phase {
    Asking,
    Denied,
    NoCamera,
    Scanning {
        preview: Option<image::Handle>,
        parts: Option<(usize, usize)>,
    },
    Failed(String),
}

/// The computer's camera reading what the Krux shows.
pub struct Scanner {
    phase: Phase,
    joiner: bbqr::Joiner,
}

impl Scanner {
    fn open() -> (Self, Task<Message>) {
        (
            Self {
                phase: Phase::Asking,
                joiner: bbqr::Joiner::default(),
            },
            Task::perform(talia_camera::authorize(), Message::Access),
        )
    }

    fn frame(&mut self, preview: image::Handle, codes: Vec<String>) -> Option<Read> {
        let Phase::Scanning {
            preview: shown,
            parts,
        } = &mut self.phase
        else {
            return None;
        };
        *shown = Some(preview);
        for code in codes {
            if !bbqr::is_frame(&code) {
                return Some(Read::Text(code));
            }
            match self.joiner.add(&code) {
                Ok(have) => *parts = Some(have),
                // A frame of another code: start over with it.
                Err(_) => {
                    self.joiner = bbqr::Joiner::default();
                    *parts = self.joiner.add(&code).ok();
                }
            }
            if let Some(Ok(bytes)) = self.joiner.result() {
                return Some(Read::Bytes(bytes));
            }
        }
        None
    }
}

// ─── A Krux step in a window ─────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub enum Message {
    /// The next frame of the code on show.
    Tick,
    /// Open the camera.
    Scan,
    /// Back from the camera to the steps.
    StopScan,
    ScanAgain,
    OpenSettings,
    Access(Access),
    Camera(CameraEvent),
}

/// One Krux step of a window: the code it shows the Krux, if any, and the
/// camera when it reads the Krux's answer. Talia: a Coldcard Q's QR route is
/// the same step, with its name and a larger code (decided 2026-12-01).
pub struct Krux {
    frames: Vec<qr_code::Data>,
    shown: usize,
    scanner: Option<Scanner>,
    model: Model,
    size: f32,
    /// Talia: a transaction's step, which can also be signed by file, and
    /// whether the transaction was too large for QR codes (decided
    /// 2026-12-01): an empty code showed without a word.
    by_file: bool,
    too_large: bool,
}

impl Default for Krux {
    fn default() -> Self {
        Self::showing(&[])
    }
}

impl Krux {
    /// A step that shows the Krux a code: one frame, or a moving code.
    pub fn showing(frames: &[String]) -> Self {
        Self::showing_on(Model::Krux, QR_SIZE, frames)
    }

    /// The same step for another device that reads codes, at its size.
    pub fn showing_on(model: Model, size: f32, frames: &[String]) -> Self {
        Self {
            frames: frames
                .iter()
                .filter_map(|frame| {
                    qr_code::Data::with_error_correction(frame, qr_code::ErrorCorrection::Low).ok()
                })
                .collect(),
            shown: 0,
            scanner: None,
            model,
            size,
            by_file: false,
            too_large: false,
        }
    }

    /// Talia: a transaction's step on a device that reads codes (decided
    /// 2026-12-01). A transaction too large for QR codes says so, and points
    /// to the file, as a computer without a camera does.
    pub fn transaction_on(
        model: Model,
        size: f32,
        frames: Result<Vec<String>, bbqr::Error>,
    ) -> Self {
        let too_large = match &frames {
            Ok(_) => false,
            Err(e) => {
                tracing::warn!("Talia: the transaction cannot be shown as QR codes: {e}");
                true
            }
        };
        Self {
            by_file: true,
            too_large,
            ..Self::showing_on(model, size, &frames.unwrap_or_default())
        }
    }

    /// [`Self::transaction_on`] for the Krux.
    pub fn transaction(frames: Result<Vec<String>, bbqr::Error>) -> Self {
        Self::transaction_on(Model::Krux, QR_SIZE, frames)
    }

    /// Talia: what the step says about the file instead of its code or its
    /// camera (decided 2026-12-01): the transaction too large for QR codes,
    /// or no camera, then the way by file.
    fn file_lines(&self) -> Vec<String> {
        if !self.by_file {
            return Vec::new();
        }
        let no_camera = matches!(
            self.scanner,
            Some(Scanner {
                phase: Phase::NoCamera,
                ..
            })
        );
        match (self.too_large, no_camera) {
            (true, _) => vec![t!("qr-too-large"), t!("qr-sign-by-file")],
            (false, true) => vec![t!("qr-sign-by-file")],
            (false, false) => Vec::new(),
        }
    }

    /// The device the step is for.
    pub fn model(&self) -> Model {
        self.model
    }

    /// The camera did not read what the step needs: say why, and offer to
    /// scan again.
    pub fn refuse(&mut self, why: String) {
        if let Some(scanner) = &mut self.scanner {
            scanner.phase = Phase::Failed(why);
            scanner.joiner = bbqr::Joiner::default();
        }
    }

    /// The step read what it needed: the camera closes.
    pub fn done(&mut self) {
        self.scanner = None;
    }

    pub fn update(&mut self, message: Message) -> (Task<Message>, Option<Read>) {
        match message {
            Message::Tick => {
                if !self.frames.is_empty() {
                    self.shown = (self.shown + 1) % self.frames.len();
                }
            }
            Message::Scan | Message::ScanAgain => {
                let (scanner, task) = Scanner::open();
                self.scanner = Some(scanner);
                return (task, None);
            }
            Message::StopScan => self.scanner = None,
            Message::OpenSettings => talia_camera::open_privacy_settings(),
            Message::Access(access) => {
                if let Some(scanner) = &mut self.scanner {
                    scanner.phase = match access {
                        Access::Granted => Phase::Scanning {
                            preview: None,
                            parts: None,
                        },
                        Access::Denied => Phase::Denied,
                        Access::NoCamera => Phase::NoCamera,
                    }
                }
            }
            Message::Camera(CameraEvent::Failed(e)) => {
                if let Some(scanner) = &mut self.scanner {
                    scanner.phase = Phase::Failed(e)
                }
            }
            Message::Camera(CameraEvent::Frame { preview, codes }) => {
                if let Some(scanner) = &mut self.scanner {
                    return (Task::none(), scanner.frame(preview, codes));
                }
            }
        }
        (Task::none(), None)
    }

    /// The camera while it reads, the code's clock while a moving code
    /// shows: nothing runs otherwise.
    pub fn subscription(&self) -> Subscription<Message> {
        match &self.scanner {
            Some(Scanner {
                phase: Phase::Scanning { .. },
                ..
            }) => Subscription::run(talia_camera::events).map(Message::Camera),
            Some(_) => Subscription::none(),
            None if self.frames.len() > 1 => iced::time::every(FRAME_TIME).map(|_| Message::Tick),
            None => Subscription::none(),
        }
    }

    /// Whether the camera is open: the window then shows the camera alone,
    /// with the camera's own Back (decided 2026-11-30).
    pub fn scanning(&self) -> bool {
        self.scanner.is_some()
    }

    /// The step: the device drawn on the pages of `scene` beside its own
    /// steps in words, the code it scans under them, and the button that
    /// opens the camera for its answer. While the
    /// camera is open, what it sees takes the step's place.
    pub fn view<'a>(
        &'a self,
        scene: Option<(Screen, Facts)>,
        steps: Vec<String>,
        reminder: Option<String>,
        scan: Option<String>,
    ) -> Element<'a, Message> {
        if let Some(scanner) = &self.scanner {
            return self.camera(scanner);
        }
        // Talia: no steps to scan a code that cannot be shown (decided
        // 2026-12-01): what to do instead.
        if self.too_large {
            return self
                .file_lines()
                .into_iter()
                .fold(Column::new().spacing(VSpacing::XS), |lines, line| {
                    lines.push(new::caption(line).style(theme::text::warning))
                })
                .width(Length::Fill)
                .into();
        }
        let picture = scene.map(|(screen, facts)| device::Picture::new(screen, facts));
        let code = self.frames.get(self.shown).map(|data| {
            // Plain, without the Talia mark: a device's small camera reads
            // only a small, clean code.
            Container::new(qr_code::QRCode::<theme::Theme>::new(data).total_size(self.size))
                .center_x(Length::Fill)
        });
        let scan = scan.map(|label| button::btn_forward(label, Some(Message::Scan)));
        // Talia: the device drawn beside its steps, walking the same
        // menus (decided 2026-12-01).
        column![
            device::steps(self.model, steps, reminder, picture),
            code,
            scan
        ]
        .spacing(VSpacing::M)
        .width(Length::Fill)
        .into()
    }

    fn camera<'a>(&'a self, scanner: &'a Scanner) -> Element<'a, Message> {
        let line = |text: String| new::caption(text).style(theme::text::secondary);
        let body: Column<'a, Message> = match &scanner.phase {
            Phase::Asking => column![line(t!("talia-scan-asking"))],
            Phase::NoCamera => self
                .file_lines()
                .into_iter()
                .fold(column![line(t!("talia-scan-no-camera"))], |body, more| {
                    body.push(line(more))
                }),
            Phase::Denied => column![
                line(t!("talia-scan-denied")),
                button::btn_forward(t!("talia-scan-open-settings"), Some(Message::OpenSettings)),
            ],
            Phase::Failed(why) => column![
                new::caption(why.clone()).style(theme::text::error),
                button::btn_forward(t!("talia-scan-again"), Some(Message::ScanAgain)),
            ],
            Phase::Scanning { preview, parts } => {
                let picture: Element<'a, Message> = match preview {
                    Some(handle) => image::Image::new(handle.clone())
                        .width(PREVIEW.0)
                        .height(PREVIEW.1)
                        .into(),
                    None => Space::new().width(PREVIEW.0).height(PREVIEW.1).into(),
                };
                let parts = parts
                    .map(|(have, total)| line(t!("talia-scan-parts", have = have, total = total)));
                column![
                    line(t!("talia-scan-title")),
                    Container::new(picture).style(theme::card::simple),
                    parts
                ]
                .align_x(Alignment::Center)
            }
        };
        body.push(button::btn_beside_forward(
            t!("btn-back"),
            Some(Message::StopScan),
        ))
        .spacing(VSpacing::M)
        .width(Length::Fill)
        .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Talia: the steps name the Krux 26.09.0's own screens (decided
    /// 2026-12-01): "TPUB - QR Code" on testnet, the script type with its
    /// address type, the policy type as "Miniscript (Experimental)". The
    /// script type is always SegWit's, as every new vault is (decided
    /// 2026-12-07).
    #[test]
    fn the_steps_name_the_krux_screens() {
        liana_i18n::set_locale(liana_i18n::SupportedLocale::En);
        let steps = |network| key_steps(network).join(" ");
        let test = steps(Network::Testnet4);
        assert!(test.contains("TPUB - QR Code"), "{}", test);
        assert!(test.contains("Set Network to Testnet"), "{}", test);
        assert!(test.contains("Native Segwit - P2WSH"), "{}", test);
        assert!(test.contains("Miniscript (Experimental)"), "{}", test);
        assert!(!test.contains("XPUB"), "{}", test);
        assert!(!test.contains("Taproot"), "{}", test);
        let main = steps(Network::Bitcoin);
        assert!(main.contains("XPUB - QR Code"), "{}", main);
        assert!(main.contains("Native Segwit - P2WSH"), "{}", main);
        assert!(!main.contains("Taproot"), "{}", main);
        assert!(!main.contains("- 48"), "{}", main);
    }

    /// Talia: a transaction too large for QR codes says so and points to
    /// the file, and so does a computer without a camera (decided
    /// 2026-12-01). An empty code showed without a word.
    #[test]
    fn a_transaction_too_large_for_qr_codes_points_to_the_file() {
        liana_i18n::set_locale(liana_i18n::SupportedLocale::En);
        let large = Krux::transaction(Err(bbqr::Error::TooLarge));
        assert!(large.frames.is_empty());
        assert_eq!(
            large.file_lines(),
            [t!("qr-too-large"), t!("qr-sign-by-file")]
        );
        let mut fits = Krux::transaction(bbqr::encode_in(b"psbt", bbqr::FileType::Psbt, 75));
        assert_eq!(fits.frames.len(), 1);
        assert!(fits.file_lines().is_empty());
        let _ = fits.update(Message::Scan);
        let _ = fits.update(Message::Access(Access::NoCamera));
        assert_eq!(fits.file_lines(), [t!("qr-sign-by-file")]);
        // A step that is not a transaction's has no file to point to.
        let mut key = Krux::default();
        let _ = key.update(Message::Scan);
        let _ = key.update(Message::Access(Access::NoCamera));
        assert!(key.file_lines().is_empty());
    }

    const KEY: &str = "[aabbccdd/48'/1'/0'/2']tpubDEwJnTwfKoMvu8AXXBPydBVWDpzNP5tatjjZ56q4TQioGL7iL9xzTbMoCCQ3tfGihtff7vtR4xsjcRuhZ7HWARVAkGZ1HZcpBhVdou76k7j";

    #[test]
    fn the_krux_key_is_read_with_its_fingerprint_and_path() {
        assert_eq!(parse_key(&format!("  {KEY}\n")).as_deref(), Some(KEY));
        // The Krux may write a hardened step with an "h".
        assert_eq!(parse_key(&KEY.replace('\'', "h")).as_deref(), Some(KEY));
        // A key without its origin is not what the Krux shows.
        assert_eq!(parse_key(KEY.split_once(']').unwrap().1), None);
        assert_eq!(parse_key("bitcoin:bc1qmadeup"), None);
        assert_eq!(parse_key("[aabbccdd/48'/1'/0'/2']notakey"), None);
    }

    #[test]
    fn the_vault_goes_without_its_checksum_and_with_its_name() {
        let payload = vault_payload("tr(xpub.../<0;1>/*)#abcdefgh", "Family vault");
        let json: serde_json::Value = serde_json::from_str(&payload).unwrap();
        assert_eq!(json["label"], "Family vault");
        assert_eq!(json["descriptor"], "tr(xpub.../<0;1>/*)");
    }

    #[test]
    fn the_vault_travels_in_frames_the_krux_can_read() {
        let descriptor = format!("wsh(multi(2,{KEY}/<0;1>/*,{KEY}/<2;3>/*))#abcdefgh");
        let frames = vault_frames(&descriptor, "Family vault").unwrap();
        assert!(frames.len() > 1);
        // 75 bytes are 120 base-32 characters after the 8 of the header.
        assert!(frames.iter().all(|frame| frame.len() <= 128));
        assert!(frames.iter().all(|frame| frame.starts_with("B$2U")));
        // And the frames join back to the payload, in any order.
        let mut joiner = bbqr::Joiner::default();
        for frame in frames.iter().rev() {
            joiner.add(frame).unwrap();
        }
        assert_eq!(
            joiner.result().unwrap().unwrap(),
            vault_payload(&descriptor, "Family vault").into_bytes()
        );
    }
}
