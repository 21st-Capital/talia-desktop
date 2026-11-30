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
    /// Back to the list.
    Another,
}

/// The device a window was told about, for as long as it is open. A device
/// that is plugged in needs no answer: Liana names it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Picked(pub Option<Model>);

impl Picked {
    pub fn update(&mut self, message: Message) {
        self.0 = match message {
            Message::Pick(model) => Some(model),
            Message::Another => None,
        };
    }
}

pub fn testnet(network: Network) -> bool {
    network != Network::Bitcoin
}

/// A connected device's own outline, for its row.
pub fn mark<'a, M: 'a>(hw: &HardwareWallet) -> Element<'a, M> {
    device::mark(hw.model(), !hw.is_supported())
}

/// Nothing is plugged in: the list of every supported device, or, once the
/// client has said which one, how to start it. `among` narrows the list to
/// one brand's models (a Ledger whose model the vault never kept).
pub fn ask<'a, M: Clone + 'a>(
    picked: Picked,
    among: Option<Brand>,
    question: String,
    job: Job,
    facts: Facts,
    on: impl Fn(Message) -> M + 'a,
) -> Element<'a, M> {
    match picked.0 {
        None => {
            let models = among.map_or(device::MODELS.to_vec(), Brand::models);
            device::picker(question, &models, |model| on(Message::Pick(model)))
        }
        Some(model) => Column::new()
            .push(device::guide(
                Guide::new(model, job, Stage::Start).facts(facts),
            ))
            .push(button::btn_text_link(
                t!("devices-another"),
                Some(on(Message::Another)),
            ))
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
) -> Element<'a, M> {
    if hws.is_empty() {
        return ask(picked, None, question, job, facts, on);
    }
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
