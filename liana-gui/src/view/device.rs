//! Talia: the signing-device guide in the app's windows (decided
//! 2026-11-30): what `liana_ui::component::device` needs from the devices
//! Liana found, built once for the vault builder, the signing window, the
//! registration and the address check.
//!
//! The model comes first (decided 2026-11-30): a window opens on the list of
//! supported devices whatever is plugged in, and looks at the devices Liana
//! found only once the client has said which one it is, or where the key's
//! device is already known. From then on only a device of that model counts:
//! any other one that is plugged in is neither shown nor taken, so a window
//! never changes under the client.
//!
//! Nothing here talks to a device: these are the pictures and words around
//! what Liana already does.

use std::collections::HashSet;

use liana::{
    descriptors::{LianaDescriptor, PathInfo},
    miniscript::{
        bitcoin::{bip32::Fingerprint, Address, Amount, Network},
        descriptor::DescriptorPublicKey,
    },
};
use liana_ui::{
    component::{
        amount::btc_plain,
        button,
        device::{self, Brand, Facts, Guide, Job, Model, State},
    },
    spacing::VSpacing,
    widget::{Column, Element},
};

use crate::{
    daemon::model::SpendTx,
    hw::{HardwareWallet, UnsupportedReason},
    t,
};

/// What the client answers in "Which device?".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Message {
    /// This is the device.
    Pick(Model),
    /// A brand with several products: show its models.
    Open(Brand),
    /// Back from a brand's models to the brands.
    Brands,
    /// Back to the list.
    Another,
}

impl From<device::Choice> for Message {
    fn from(choice: device::Choice) -> Self {
        match choice {
            device::Choice::Brand(brand) => Message::Open(brand),
            device::Choice::Model(model) => Message::Pick(model),
            device::Choice::Brands => Message::Brands,
        }
    }
}

/// The device a window was told about, for as long as it is open, and the
/// brand whose models its list shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Picked {
    pub model: Option<Model>,
    pub brand: Option<Brand>,
    /// The list was asked for again, although the key's device is known.
    pub asked: bool,
    /// Talia: the list belongs to one of the vault's keys (decided
    /// 2026-11-30): its link reads "Replace device", and what is picked
    /// becomes that key's device.
    pub replace: bool,
}

impl Picked {
    pub fn of(model: Option<Model>) -> Self {
        Self {
            model,
            ..Self::default()
        }
    }

    pub fn update(&mut self, message: Message) {
        match message {
            Message::Pick(model) => self.model = Some(model),
            Message::Open(brand) => self.brand = Some(brand),
            Message::Brands => self.brand = None,
            Message::Another => {
                *self = Self {
                    asked: true,
                    replace: self.replace,
                    ..Self::default()
                }
            }
        }
    }
}

/// Talia: "Back" to the keys shows only over the list of devices (decided
/// 2026-12-01). Once a device is picked, its guide has "Another device",
/// and the two stacked did nearly the same thing.
pub fn back_to_keys(back: bool, picked: Picked) -> bool {
    back && picked.model.is_none()
}

/// The link back to every device: "Replace device" for one of the vault's
/// keys (decided 2026-11-30), "Another device" otherwise.
fn another_label(picked: Picked) -> String {
    if picked.replace {
        t!("devices-replace")
    } else {
        t!("devices-another")
    }
}

/// Talia: one of the client's keys a window can use, with the device the
/// vault keeps for it (decided 2026-11-30).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyChoice {
    pub fingerprint: Fingerprint,
    pub name: String,
    pub model: Option<Model>,
}

/// Talia: what a window that starts from the client's keys draws (decided
/// 2026-11-30): the keys to pick from, or the picked key's device. `back`
/// leads to the keys, when there was a choice of key.
pub enum KeyStep<'a> {
    Keys(&'a [KeyChoice]),
    Device { back: bool },
}

/// Talia: "Check with which key?", "Register on which key?": every key of
/// the client's own, its device's outline and model when known (decided
/// 2026-11-30, as on the iPhone).
pub fn key_list<'a, M: Clone + 'a>(
    question: String,
    choices: &[KeyChoice],
    on_key: impl Fn(Fingerprint) -> M,
) -> Element<'a, M> {
    use liana_ui::component::{
        badge::Tile,
        keys::{self, Key, State as KeyState},
        text::new,
    };
    let rows = choices.iter().fold(
        Column::new().spacing(liana_ui::component::device::LIST_GAP),
        |list, choice| {
            let key = match choice.model {
                Some(model) => Key::new(Tile::DeviceMuted, choice.name.clone())
                    .device(Some(model), true)
                    .text(model.name()),
                None => Key::new(Tile::Device, choice.name.clone()),
            };
            list.push(keys::row(
                key.mono(keys::fingerprint(choice.fingerprint))
                    .state(KeyState::Ready(on_key(choice.fingerprint))),
            ))
        },
    );
    // Talia: spaced as the list of devices that follows it in the same
    // window (decided 2026-11-30).
    Column::new()
        .push(new::h3_semi(question).style(liana_ui::theme::text::hero))
        .push(rows)
        .spacing(liana_ui::component::device::QUESTION_GAP)
        .into()
}

/// Whether a connected device is the one the client picked. A BitBox is
/// matched by its brand, a Ledger whose product is not known matches every
/// Ledger: Liana cannot always tell these apart, and a device the client
/// named must not be left waiting.
pub fn is_picked(hw: &HardwareWallet, picked: Option<Model>) -> bool {
    match (hw.model(), picked) {
        (Some(seen), Some(picked)) => picked.is(seen),
        _ => false,
    }
}

/// Talia: the model kept for a key read from a connected device (decided
/// 2026-12-20): the one its cable names, or the one the client named where
/// the cable cannot say. Both Jades answer alike, and a Ledger or a
/// Coldcard does not always say which it is; a BitBox says so itself.
pub fn model_kept(seen: Model, picked: Option<Model>) -> Model {
    let cable_says = seen.is_exact() && seen.brand() != Brand::Jade;
    match picked {
        Some(picked) if !cable_says && picked.is_exact() && picked.is(seen) => picked,
        _ => seen,
    }
}

/// Whether the device picked is among the connected ones: a window then
/// shows it, and the list or its start guide otherwise.
pub fn any_picked(hws: &[HardwareWallet], picked: Picked) -> bool {
    hws.iter().any(|hw| is_picked(hw, picked.model))
}

/// The devices that plug in: every model but the ones that talk by QR.
pub fn plugged() -> Vec<Model> {
    device::MODELS
        .iter()
        .copied()
        .filter(|model| !model.by_qr())
        .collect()
}

pub fn testnet(network: Network) -> bool {
    network != Network::Bitcoin
}

/// A connected device's own outline, for its row.
pub fn mark<'a, M: 'a>(hw: &HardwareWallet) -> Element<'a, M> {
    device::mark(hw.model(), !hw.is_supported())
}

/// The device picked is not plugged in: the list of supported devices, or,
/// once the client has said which one, how to start it. `models` is what the list
/// offers: every device, the ones that plug in, or one brand's models (a
/// Ledger whose model the vault never kept). `by_qr`
/// is the window's own page for a device that is never plugged in (a Krux),
/// when that is the device picked.
#[allow(clippy::too_many_arguments)]
pub fn ask<'a, M: Clone + 'a>(
    picked: Picked,
    models: &[Model],
    question: String,
    job: Job,
    facts: Facts,
    on: impl Fn(Message) -> M + 'a,
    by_qr: Option<Element<'a, M>>,
) -> Element<'a, M> {
    let another = |on: &dyn Fn(Message) -> M| {
        button::btn_text_link(another_label(picked), Some(on(Message::Another)))
    };
    match picked.model {
        None => device::picker(question, models, picked.brand, |choice| on(choice.into())),
        Some(model) if model.by_qr() => Column::new()
            .push(by_qr)
            .push(another(&on))
            .spacing(VSpacing::S)
            .into(),
        Some(model) => Column::new()
            .push(device::guide(
                Guide::new(model, job, State::Absent).facts(facts),
            ))
            .push(another(&on))
            .spacing(VSpacing::S)
            .into(),
    }
}

/// What a window is doing with a device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Nothing yet.
    Idle,
    /// The job is on the device.
    Working,
    /// The job just ended on it, well or refused: shown a moment.
    Done,
    Refused,
}

/// The key whose device just ended a job, and whether it did it: kept for
/// as long as the device's last word shows.
pub type Ended = Option<(Fingerprint, bool)>;

/// What a window is doing with this device, from what it knows itself.
pub fn phase(hw: &HardwareWallet, working: bool, ended: Ended) -> Phase {
    match ended.filter(|(fingerprint, _)| hw.fingerprint() == Some(*fingerprint)) {
        Some((_, true)) => Phase::Done,
        Some((_, false)) => Phase::Refused,
        None if working => Phase::Working,
        None => Phase::Idle,
    }
}

/// How long a device's last word shows before the window moves on.
pub fn end_shown<M: Send + 'static>(then: impl Fn() -> M + Send + 'static) -> iced::Task<M> {
    let wait = std::time::Duration::from_millis(device::art::script::SAID as u64);
    iced::Task::perform(tokio::time::sleep(wait), move |_| then())
}

/// What a device is doing, as far as Talia can tell (decided 2026-11-30):
/// the one place that reads it, so the drawing and its steps follow the
/// device in every window. `None` for a device with another trouble (the
/// wrong network, an old firmware, another vault's key): it keeps its row.
///
/// What can be seen on a cable, per brand:
///
///   Ledger    not answering (locked, or not plugged in); its Bitcoin app
///             closed; started
///   BitBox    plugged in and waiting for its password (its side is chosen
///             on the device and cannot be told from the password); the
///             code of a first pairing; started
///   Jade      locked; started
///   Coldcard, Specter    started only: they answer nothing while locked
pub fn state_of(hw: &HardwareWallet, phase: Phase) -> Option<State> {
    match hw {
        HardwareWallet::Supported { .. } => Some(match phase {
            Phase::Idle => State::Ready,
            Phase::Working => State::Working,
            Phase::Done => State::Done,
            Phase::Refused => State::Refused,
        }),
        HardwareWallet::Locked {
            pairing_code: Some(_),
            ..
        } => Some(State::Pairing),
        HardwareWallet::Locked { .. } => Some(State::Locked),
        HardwareWallet::Unsupported { reason, .. } => match reason {
            UnsupportedReason::DeviceLocked => Some(State::Locked),
            UnsupportedReason::AppIsNotOpen => Some(State::AppClosed),
            UnsupportedReason::InUse => Some(State::InUse),
            _ => None,
        },
    }
}

/// A plugged-in device as it stands: its drawing on the page the device is
/// on and its steps ticked that far, with the code a BitBox shows at its
/// first pairing. `None` for a device Talia cannot name or whose trouble is
/// not a step.
pub fn card<'a, M: 'a>(
    hw: &HardwareWallet,
    job: Job,
    facts: Facts,
    phase: Phase,
) -> Option<Element<'a, M>> {
    card_as(hw, None, job, facts, phase)
}

/// [`card`], for the model the window expects when the device cannot say
/// which of its brand's it is (a Coldcard another program holds).
pub fn card_as<'a, M: 'a>(
    hw: &HardwareWallet,
    expected: Option<Model>,
    job: Job,
    mut facts: Facts,
    phase: Phase,
) -> Option<Element<'a, M>> {
    let state = state_of(hw, phase)?;
    let seen = hw.model()?;
    // Talia: the model the client named, too, where a brand's models
    // answer alike on their cable: the two Jades (decided 2026-12-01).
    let model = expected
        .filter(|expected| (!seen.is_exact() || seen.brand() == Brand::Jade) && expected.is(seen))
        .unwrap_or(seen);
    let code = match hw {
        HardwareWallet::Locked { pairing_code, .. } => pairing_code.clone(),
        _ => None,
    };
    let note = code
        .as_ref()
        .map(|code| t!("device-locked-check-code", code = code.clone()))
        .or_else(|| (state == State::InUse).then(|| in_use_info(hw)));
    facts.code = code;
    Some(device::guide(
        Guide::new(model, job, state).facts(facts).note(note),
    ))
}

/// Talia: what to do about a device another program holds (decided
/// 2026-12-01), naming the device.
pub fn in_use_info(hw: &HardwareWallet) -> String {
    let device = hw.model().map_or_else(
        || hw.kind().to_string(),
        |model| model.brand().name().to_string(),
    );
    t!("device-in-use-info", device = device).replace(['\u{2068}', '\u{2069}'], "")
}

/// The devices of a window that works with a plugged-in device (adding a
/// key, registering the vault, checking an address): first "Which device?",
/// whatever is plugged in; then the device picked as it stands, from not
/// seen to done, with the window's own row under it while there is
/// something to press. A device of another model is passed over.
#[allow(clippy::too_many_arguments)]
pub fn station<'a, M: Clone + 'a>(
    hws: &'a [HardwareWallet],
    phase: impl Fn(usize, &HardwareWallet) -> Phase,
    row: impl Fn(usize, &'a HardwareWallet) -> Element<'a, M>,
    picked: Picked,
    question: String,
    job: Job,
    facts: Facts,
    on: impl Fn(Message) -> M + 'a,
    by_qr: Option<Element<'a, M>>,
) -> Element<'a, M> {
    if !any_picked(hws, picked) {
        return ask(picked, &device::MODELS, question, job, facts, on, by_qr);
    }
    let list = button::btn_text_link(another_label(picked), Some(on(Message::Another)));
    hws.iter()
        .enumerate()
        .filter(|(_, hw)| is_picked(hw, picked.model))
        .fold(Column::new().spacing(VSpacing::S), |devices, (i, hw)| {
            let phase = phase(i, hw);
            let card = card_as(hw, picked.model, job, facts.clone(), phase);
            // The row is what is pressed: a started device that is asked
            // nothing yet, or one whose trouble is not a step.
            let pressed = match &card {
                None => true,
                Some(_) => hw.is_supported() && phase == Phase::Idle,
            };
            devices.push(card).push(pressed.then(|| row(i, hw)))
        })
        .push(list)
        .into()
}

/// An amount as a BitBox prints it: no trailing zeros, "TBTC" off the main
/// network.
fn device_amount(amount: Amount, network: Network) -> String {
    let plain = btc_plain(&amount);
    if testnet(network) {
        plain.replace(" BTC", " TBTC")
    } else {
        plain
    }
}

/// What a device's review of this transaction prints: how many amounts it
/// pays and, when every coin it spends is known, the total and the fee.
pub fn sign_facts(tx: &SpendTx) -> Facts {
    let unsigned = &tx.psbt.unsigned_tx;
    let spent = unsigned
        .input
        .iter()
        .map(|input| tx.coins.get(&input.previous_output).map(|coin| coin.amount))
        .sum::<Option<Amount>>();
    let paid: Amount = unsigned.output.iter().map(|output| output.value).sum();
    let outside: Amount = tx
        .wallet_tx
        .external_outputs
        .iter()
        .map(|coin| coin.amount)
        .sum();
    let fee = spent.and_then(|spent| spent.checked_sub(paid));
    // The first amount it pays and where, for the review's own pages.
    let payment = tx.wallet_tx.external_outputs.first().and_then(|coin| {
        let output = unsigned.output.get(coin.outpoint.vout as usize)?;
        let address = Address::from_script(&output.script_pubkey, tx.network).ok()?;
        Some((device_amount(coin.amount, tx.network), address.to_string()))
    });
    Facts {
        testnet: testnet(tx.network),
        payment,
        payments: Some(tx.wallet_tx.external_outputs.len()),
        total: fee.map(|fee| device_amount(outside + fee, tx.network)),
        fee: fee.map(|fee| device_amount(fee, tx.network)),
        // Talia: in sats too, for the devices that print amounts their
        // own way, and the coins counted (decided 2026-12-01).
        pay_sats: tx
            .wallet_tx
            .external_outputs
            .first()
            .map(|coin| coin.amount.to_sat()),
        fee_sats: fee.map(Amount::to_sat),
        spent_sats: spent.map(Amount::to_sat),
        inputs: Some(unsigned.input.len()),
        outputs: Some(unsigned.output.len()),
        ..Facts::default()
    }
}

/// What a device's registration of this vault prints: how many keys it has.
pub fn register_facts(descriptor: &LianaDescriptor, network: Network) -> Facts {
    let policy = descriptor.policy();
    let mut keys = HashSet::new();
    let mut add = |key: &DescriptorPublicKey| {
        keys.insert(match key {
            DescriptorPublicKey::Single(key) => format!("{:?}", key.key),
            DescriptorPublicKey::XPub(key) => key.xkey.to_string(),
            DescriptorPublicKey::MultiXPub(key) => key.xkey.to_string(),
        });
    };
    for path in std::iter::once(policy.primary_path()).chain(policy.recovery_paths().values()) {
        match path {
            PathInfo::Single(key) => add(key),
            PathInfo::Multi(_, keys) => keys.iter().for_each(&mut add),
        }
    }
    // Talia: its script and its keys as a Coldcard, a Jade or a Krux
    // lists them (decided 2026-12-01).
    Facts {
        testnet: testnet(network),
        keys: Some(keys.len()),
        ..Facts::default()
    }
    .vault(&descriptor.to_string(), None)
}

/// Talia: `facts` with what a device prints of the vault itself (decided
/// 2026-12-01): its script, its keys, and the name it is registered under.
pub fn about_vault(facts: Facts, descriptor: &LianaDescriptor, name: &str) -> Facts {
    facts.vault(&descriptor.to_string(), Some(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Talia: "Back" to the keys over the list of devices only (decided
    /// 2026-12-01): a picked device's guide has "Another device".
    #[test]
    fn back_to_the_keys_shows_over_the_list_only() {
        let list = Picked::default();
        let picked = Picked::of(Some(Model::Krux));
        assert!(back_to_keys(true, list));
        assert!(!back_to_keys(true, picked));
        assert!(!back_to_keys(false, list));
        // "Another device" leads back to the list, and to Back with it.
        let mut again = picked;
        again.update(Message::Another);
        assert!(back_to_keys(true, again));
    }
    use async_hwi::DeviceKind;
    use std::sync::{Arc, Mutex};

    /// Talia: a key read from a device keeps the model the client named
    /// where the cable cannot say which it is (decided 2026-12-20): a Jade
    /// Plus was kept as a Jade. What the cable does say always stands.
    #[test]
    fn the_model_kept_is_the_one_named_where_the_cable_cannot_say() {
        // Nothing named: every model is kept as its cable names it.
        for model in liana_ui::component::device::MODELS {
            assert_eq!(model_kept(model, None), model);
            assert_eq!(model_kept(model, Some(model)), model);
        }
        // Both Jades answer as a Jade.
        assert_eq!(
            model_kept(Model::Jade, Some(Model::JadePlus)),
            Model::JadePlus
        );
        // A Ledger or a Coldcard that does not say which it is.
        assert_eq!(
            model_kept(Model::Ledger, Some(Model::LedgerFlex)),
            Model::LedgerFlex
        );
        assert_eq!(
            model_kept(Model::Coldcard, Some(Model::ColdcardQ)),
            Model::ColdcardQ
        );
        // The cable's word stands: a Ledger's product, a BitBox's name.
        assert_eq!(
            model_kept(Model::LedgerNanoX, Some(Model::LedgerFlex)),
            Model::LedgerNanoX
        );
        assert_eq!(
            model_kept(Model::BitBox02, Some(Model::BitBoxNova)),
            Model::BitBox02
        );
        assert_eq!(
            model_kept(Model::BitBoxNova, Some(Model::BitBox02)),
            Model::BitBoxNova
        );
        // Another brand named, or a brand's unknown model: as seen.
        assert_eq!(model_kept(Model::Jade, Some(Model::Krux)), Model::Jade);
        assert_eq!(
            model_kept(Model::Jade, Some(Model::LedgerFlex)),
            Model::Jade
        );
        assert_eq!(
            model_kept(Model::LedgerFlex, Some(Model::Ledger)),
            Model::LedgerFlex
        );
    }

    fn unsupported(kind: DeviceKind, reason: UnsupportedReason) -> HardwareWallet {
        HardwareWallet::Unsupported {
            id: "made-up-28689".to_string(),
            kind,
            version: None,
            reason,
        }
    }

    fn locked(kind: DeviceKind, code: Option<&str>) -> HardwareWallet {
        HardwareWallet::Locked {
            id: "made-up-nova".to_string(),
            device: Arc::new(Mutex::new(None)),
            pairing_code: code.map(str::to_string),
            kind,
        }
    }

    #[test]
    fn a_device_that_has_not_started_is_on_its_own_step() {
        let idle = |hw| state_of(&hw, Phase::Idle);
        // A Ledger that does not answer is locked; one that answers
        // without its app has the app to open.
        assert_eq!(
            idle(unsupported(
                DeviceKind::Ledger,
                UnsupportedReason::DeviceLocked
            )),
            Some(State::Locked)
        );
        assert_eq!(
            idle(unsupported(
                DeviceKind::Ledger,
                UnsupportedReason::AppIsNotOpen
            )),
            Some(State::AppClosed)
        );
        // A BitBox seen on its cable waits for its password, then shows
        // the code of its first pairing.
        assert_eq!(
            idle(unsupported(
                DeviceKind::BitBox02,
                UnsupportedReason::DeviceLocked
            )),
            Some(State::Locked)
        );
        assert_eq!(
            idle(locked(DeviceKind::BitBox02, None)),
            Some(State::Locked)
        );
        assert_eq!(
            idle(locked(DeviceKind::BitBox02, Some("K7QD 2MX9"))),
            Some(State::Pairing)
        );
        assert_eq!(idle(locked(DeviceKind::Jade, None)), Some(State::Locked));
        // Another trouble is not a step of the guide: the device keeps
        // its row.
        assert_eq!(
            idle(unsupported(
                DeviceKind::Jade,
                UnsupportedReason::WrongNetwork
            )),
            None
        );
        // Whatever the window is doing, a device that has not started
        // stays on its own step.
        assert_eq!(
            state_of(
                &unsupported(DeviceKind::Ledger, UnsupportedReason::AppIsNotOpen),
                Phase::Working
            ),
            Some(State::AppClosed)
        );
    }

    #[test]
    fn the_scene_follows_the_device_from_locked_to_done() {
        use liana_ui::component::device::art::Screen;
        // The Flex's product id, as the app's own ids end.
        let scene = |hw: &HardwareWallet, phase| {
            let state = state_of(hw, phase).unwrap();
            Guide::new(hw.model().unwrap(), Job::Sign, state).screen()
        };
        let flex = |reason| HardwareWallet::Unsupported {
            id: format!("ledger-x-11415-{}", 0x7011),
            kind: DeviceKind::Ledger,
            version: None,
            reason,
        };
        assert_eq!(
            scene(&flex(UnsupportedReason::DeviceLocked), Phase::Idle),
            Screen::Pin
        );
        assert_eq!(
            scene(&flex(UnsupportedReason::AppIsNotOpen), Phase::Idle),
            Screen::OpenApp
        );
        let nova = locked(DeviceKind::BitBox02, None);
        assert_eq!(scene(&nova, Phase::Idle), Screen::Password);
        assert_eq!(
            scene(&locked(DeviceKind::BitBox02, Some("K7QD")), Phase::Idle),
            Screen::Pairing
        );
    }

    /// The model comes first (decided 2026-11-30): nothing counts before
    /// one is picked, then only its own device.
    #[test]
    fn only_the_device_picked_counts() {
        let bitbox = locked(DeviceKind::BitBox02, None);
        let ledger = unsupported(DeviceKind::Ledger, UnsupportedReason::DeviceLocked);
        let both = [bitbox, ledger];
        assert!(!any_picked(&both, Picked::default()));
        // The made-up Ledger's id ends with a Flex's product id.
        assert_eq!(both[1].model(), Some(Model::LedgerFlex));
        let picked = |model| {
            (
                is_picked(&both[0], Some(model)),
                is_picked(&both[1], Some(model)),
            )
        };
        // Both BitBoxes answer alike: either one picked is the BitBox.
        assert_eq!(picked(Model::BitBoxNova), (true, false));
        assert_eq!(picked(Model::BitBox02), (true, false));
        assert_eq!(picked(Model::LedgerFlex), (false, true));
        assert_eq!(picked(Model::LedgerNanoX), (false, false));
        assert_eq!(picked(Model::Jade), (false, false));
        // A Ledger whose product is not known is every Ledger.
        let old = HardwareWallet::Unsupported {
            id: "made-up".to_string(),
            kind: DeviceKind::Ledger,
            version: None,
            reason: UnsupportedReason::DeviceLocked,
        };
        assert!(is_picked(&old, Some(Model::LedgerNanoX)));
        assert!(!is_picked(&old, Some(Model::BitBoxNova)));
    }

    #[test]
    fn a_window_knows_which_device_just_ended() {
        use std::str::FromStr;
        let fp = Fingerprint::from_str("aabbccdd").unwrap();
        let other = unsupported(DeviceKind::Ledger, UnsupportedReason::AppIsNotOpen);
        // A device without a key is never the one that ended.
        assert_eq!(phase(&other, false, Some((fp, true))), Phase::Idle);
        assert_eq!(phase(&other, true, None), Phase::Working);
    }
}
