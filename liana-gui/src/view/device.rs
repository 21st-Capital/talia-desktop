//! Talia: the signing-device guide in the app's windows (decided
//! 2026-11-30): what `liana_ui::component::device` needs from the devices
//! Liana found, built once for the vault builder, the signing window, the
//! registration and the address check.
//!
//! The rule is the iPhone app's: the list of every supported device shows
//! only while the device is not known. A device that is plugged in, or that
//! the client picked, is guided on its own steps with its own drawing.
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
    /// The list, although a device is plugged in: for one that never is.
    List,
    /// Back from that list to the devices plugged in.
    Rows,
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
/// brand whose models its list shows. A device that is plugged in needs no
/// answer: Liana names it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Picked {
    pub model: Option<Model>,
    pub brand: Option<Brand>,
    /// The list shows although a device is plugged in.
    pub listing: bool,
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
                    listing: self.listing && self.model.is_some(),
                    ..Self::default()
                }
            }
            Message::List => self.listing = true,
            Message::Rows => *self = Self::default(),
        }
    }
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

/// Nothing is plugged in: the list of supported devices, or, once the
/// client has said which one, how to start it. `models` is what the list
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
        button::btn_text_link(t!("devices-another"), Some(on(Message::Another)))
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
    mut facts: Facts,
    phase: Phase,
) -> Option<Element<'a, M>> {
    let state = state_of(hw, phase)?;
    let code = match hw {
        HardwareWallet::Locked { pairing_code, .. } => pairing_code.clone(),
        _ => None,
    };
    let note = code
        .as_ref()
        .map(|code| t!("device-locked-check-code", code = code.clone()));
    facts.code = code;
    Some(device::guide(
        Guide::new(hw.model()?, job, state).facts(facts).note(note),
    ))
}

/// The devices of a window that works with whatever is plugged in (adding a
/// key, registering the vault, checking an address): nothing plugged in asks
/// "Which device?" and then shows how to start the one picked; a device
/// that is plugged in shows as it stands, from locked to done, with the
/// window's own row under it while there is something to press.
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
    // A device that is never plugged in is picked from the list even while
    // another one is plugged in: the list stays reachable under the rows.
    if hws.is_empty() {
        return ask(picked, &device::MODELS, question, job, facts, on, by_qr);
    }
    if picked.listing {
        // The way back to the devices that are plugged in.
        let rows = picked
            .model
            .is_none()
            .then(|| button::btn_text_link(t!("btn-back"), Some(on(Message::Rows))));
        return Column::new()
            .push(ask(
                picked,
                &device::MODELS,
                question,
                job,
                facts,
                on,
                by_qr,
            ))
            .push(rows)
            .spacing(VSpacing::S)
            .into();
    }
    let list = button::btn_text_link(t!("devices-another"), Some(on(Message::List)));
    hws.iter()
        .enumerate()
        .fold(Column::new().spacing(VSpacing::S), |devices, (i, hw)| {
            let phase = phase(i, hw);
            let card = card(hw, job, facts.clone(), phase);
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
    Facts {
        testnet: testnet(network),
        keys: Some(keys.len()),
        ..Facts::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_hwi::DeviceKind;
    use std::sync::{Arc, Mutex};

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
