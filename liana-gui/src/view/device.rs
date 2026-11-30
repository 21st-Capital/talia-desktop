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
        bitcoin::{Amount, Network},
        descriptor::DescriptorPublicKey,
    },
};
use liana_ui::{
    component::{
        amount::btc_plain,
        button,
        device::{self, Brand, Facts, Guide, Job, Model, Stage},
    },
    spacing::VSpacing,
    widget::{Column, Element},
};

use crate::{daemon::model::SpendTx, hw::HardwareWallet, t};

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
                Guide::new(model, job, Stage::Start).facts(facts),
            ))
            .push(another(&on))
            .spacing(VSpacing::S)
            .into(),
    }
}

/// The devices of a window that works with whatever is plugged in (adding a
/// key, registering the vault, checking an address): nothing plugged in asks
/// "Which device?" and then shows how to start the one picked; a locked
/// device and a device doing the job show their own step; every other
/// device is the window's own row.
#[allow(clippy::too_many_arguments)]
pub fn station<'a, M: Clone + 'a>(
    hws: &'a [HardwareWallet],
    busy: impl Fn(usize, &HardwareWallet) -> bool,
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
            let guide = if busy(i, hw) {
                working(hw, job, facts.clone())
            } else {
                locked(hw, job, facts.clone())
            };
            devices.push(guide.unwrap_or_else(|| row(i, hw)))
        })
        .push(list)
        .into()
}

/// A plugged-in device that is still locked: its last step before the job,
/// with the code a BitBox shows at its first pairing. `None` for a device
/// that is not locked or that Talia cannot name.
pub fn locked<'a, M: 'a>(hw: &HardwareWallet, job: Job, facts: Facts) -> Option<Element<'a, M>> {
    let HardwareWallet::Locked { pairing_code, .. } = hw else {
        return None;
    };
    let note = pairing_code
        .as_ref()
        .map(|code| t!("device-locked-check-code", code = code.clone()));
    Some(device::guide(
        Guide::new(hw.model()?, job, Stage::Unlock)
            .facts(facts)
            .note(note),
    ))
}

/// A started device doing the job: the step to approve on it. `None` for a
/// device Talia cannot name.
pub fn working<'a, M: 'a>(hw: &HardwareWallet, job: Job, facts: Facts) -> Option<Element<'a, M>> {
    Some(device::guide(
        Guide::new(hw.model()?, job, Stage::Job).facts(facts),
    ))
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
    Facts {
        testnet: testnet(tx.network),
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
