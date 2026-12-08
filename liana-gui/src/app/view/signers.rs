//! Talia: the keys a transaction needs, as the iPhone app's "Sign with the
//! next key" list (decided 2026-11-30).
//!
//! The transaction's page shows the list as it stands (who signed, who is
//! still waiting); the signing window shows the same list with each key's
//! device: a connected one is the next step, a key whose device is not
//! plugged in waits. A key of 21st Capital is always the last row, with the
//! co-signing or rescue request as its own step.
//!
//! Nothing here signs: the rows send Liana's own messages (a device, the key
//! on this computer) and Talia's two requests.

use std::collections::{HashMap, HashSet};

use liana::{descriptors::PathInfo, miniscript::bitcoin::bip32::Fingerprint};
use liana_ui::{
    component::{
        badge::Tile,
        button,
        device::{Facts, Job, Link, Model},
        keys::{self, Key, Progress, State},
        status::Status,
    },
    widget::Element,
};

use crate::{
    app::{
        talia_cosign, talia_rescue,
        view::message::{DeviceMessage, Message, SpendTxMessage},
    },
    hw::{HardwareWallet, HardwareWalletConfig, UnsupportedReason},
    t,
    view::device,
};

/// Whose key a row is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Owner {
    /// The client's own: a signing device, or a key on this computer.
    Client,
    /// 21st Capital's co-signer.
    Cosigner,
    /// 21st Capital's Rescue Key.
    Rescue,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signer {
    pub fingerprint: Fingerprint,
    pub owner: Owner,
    pub signed: bool,
}

/// The keys of the path a transaction is on, the client's in the vault's own
/// order and 21st Capital's last, and how many of them must sign.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signers {
    pub needed: usize,
    pub keys: Vec<Signer>,
}

/// 21st Capital's keys as known in this run: co-signers, then Rescue Keys.
pub type OurKeys = (Vec<Fingerprint>, Option<Vec<Fingerprint>>);

/// A path's keys in the order the vault lists them.
fn ordered(path: &PathInfo) -> (usize, Vec<Fingerprint>) {
    let (needed, keys) = match path {
        PathInfo::Single(key) => (1, vec![key.master_fingerprint()]),
        PathInfo::Multi(needed, keys) => (
            *needed,
            keys.iter().map(|key| key.master_fingerprint()).collect(),
        ),
    };
    let mut seen = HashSet::new();
    let keys = keys.into_iter().filter(|fp| seen.insert(*fp)).collect();
    (needed, keys)
}

impl Signers {
    pub fn new(path: &PathInfo, signed: &HashSet<Fingerprint>, ours: Option<&OurKeys>) -> Self {
        let (needed, fingerprints) = ordered(path);
        let owner = |fp: &Fingerprint| match ours {
            Some((cosigners, _)) if cosigners.contains(fp) => Owner::Cosigner,
            Some((_, Some(rescue))) if rescue.contains(fp) => Owner::Rescue,
            _ => Owner::Client,
        };
        let mut keys: Vec<Signer> = fingerprints
            .into_iter()
            .map(|fingerprint| Signer {
                owner: owner(&fingerprint),
                signed: signed.contains(&fingerprint),
                fingerprint,
            })
            .collect();
        // Stable: the client's keys keep the vault's order, ours go last.
        keys.sort_by_key(|key| key.owner != Owner::Client);
        Self { needed, keys }
    }

    pub fn signed(&self) -> usize {
        self.keys.iter().filter(|key| key.signed).count()
    }

    /// Whether a key of the client's own has signed, or the path has none:
    /// 21st Capital signs only after the client (decided 2026-11-30, as on
    /// the iPhone).
    pub fn client_signed(&self) -> bool {
        let mut own = self
            .keys
            .iter()
            .filter(|key| key.owner == Owner::Client)
            .peekable();
        own.peek().is_none() || own.any(|key| key.signed)
    }

    pub fn progress(&self) -> Progress {
        let mut waiting = self.keys.iter().filter(|key| !key.signed).peekable();
        Progress {
            signed: self.signed(),
            needed: self.needed,
            ours_next: waiting.peek().is_some() && waiting.all(|key| key.owner != Owner::Client),
        }
    }

    pub fn contains(&self, fingerprint: &Fingerprint) -> bool {
        self.keys.iter().any(|key| key.fingerprint == *fingerprint)
    }

    /// Talia: whether this key's row has the file pair (Export, Import)
    /// under it on the draft's page, while the draft waits for signatures
    /// (decided 2026-11-30). Only the rows that sign by file: a Krux key
    /// while it has to sign (its SD card); 21st Capital's co-signer from
    /// the moment it is the next step, beside the request online, for the
    /// client who sends us the draft by hand; and the Rescue Key beside its
    /// rescue request online, so the client can send us the rescue and load
    /// the signed one back (decided 2026-12-01).
    pub fn by_file(&self, key: &Signer, waiting: bool, kept: KeptDevices<'_>) -> bool {
        waiting
            && !key.signed
            && match key.owner {
                Owner::Client => kept.recorded(key.fingerprint) == Some(Model::Krux),
                Owner::Cosigner => self.client_signed(),
                // As its row: the rescue request is offered at once.
                Owner::Rescue => true,
            }
    }
}

/// Which of Talia's two requests the screen offers right now
/// (app/talia_cosign, app/talia_rescue).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Requests {
    pub cosign: bool,
    pub rescue: bool,
    /// Talia: the draft's page gives each of the client's keys its own Sign
    /// (decided 2026-11-30), in place of one Sign under the list.
    pub sign: bool,
    /// Talia: 21st Capital was asked to co-sign this draft already
    /// (app/talia_cosign/requested, decided 2026-12-01).
    pub cosign_requested: bool,
}

/// Talia: the devices a vault keeps for its keys (decided 2026-11-30):
/// Talia's own record, then the brand a key was registered on. The draft's
/// page reads it to show each key's device and the way it signs.
#[derive(Debug, Clone, Copy)]
pub struct KeptDevices<'a> {
    pub known: &'a HashMap<Fingerprint, Model>,
    pub registered: &'a [HardwareWalletConfig],
}

impl KeptDevices<'_> {
    pub fn recorded(&self, fp: Fingerprint) -> Option<Model> {
        self.known.get(&fp).copied().or_else(|| {
            self.registered
                .iter()
                .find(|device| device.fingerprint == fp)
                .and_then(|device| Model::of_kind(&device.kind.to_lowercase()))
                // A BitBox of unknown model is not one or the other.
                .filter(|model| *model != Model::BitBox02)
        })
    }
}

/// The devices of the signing window. Without them (the transaction's page)
/// a key that has not signed simply waits.
pub struct Devices<'a> {
    pub connected: &'a [HardwareWallet],
    /// The devices this vault was registered on, for the model of a key
    /// whose device is not plugged in.
    pub registered: &'a [HardwareWalletConfig],
    /// The key kept on this computer, if the vault has one.
    pub hot_signer: Option<Fingerprint>,
    pub signing: &'a HashSet<Fingerprint>,
    /// The key whose device the client asked how to start (decided
    /// 2026-11-30).
    pub guide: Option<Fingerprint>,
    /// What the client answered in "Which device?", by key, for as long as
    /// the window is open.
    pub picked: &'a HashMap<Fingerprint, Model>,
    /// The device each key is known to be on (Talia's own settings).
    pub known: &'a HashMap<Fingerprint, Model>,
    /// The device each key is on as this computer's other vaults keep it
    /// (`settings::key_devices_everywhere`), for a vault that knows none.
    pub elsewhere: &'a HashMap<Fingerprint, Model>,
    /// The list of the key asked about: the model answered, the brand whose
    /// models show, and whether the whole list was asked for again.
    pub picking: device::Picked,
    /// The Krux's step, while the key asked about is on one.
    pub krux: Option<&'a crate::talia_krux::Krux>,
    /// What a device's review of this transaction prints.
    pub facts: &'a Facts,
    /// The key whose device just signed, or refused: its last word shows.
    pub ended: device::Ended,
    /// Talia: the key whose device is registering the vault on its way to
    /// signing (decided 2026-11-30).
    pub registering: Option<Fingerprint>,
    /// Talia: how each Coldcard Q key signs, as the client answered
    /// (decided 2026-12-01). `None` in a window that signs by cable alone,
    /// the refresh pass: it never asks.
    pub links: Option<&'a HashMap<Fingerprint, Link>>,
    /// The Coldcard Q's QR route of the key asked about.
    pub qr_stage: Option<&'a QrStage>,
}

/// Talia: where a Coldcard Q signing by QR codes stands (decided
/// 2026-12-01): shown the vault first, under this name, or the transaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QrStage {
    Vault { name: String },
    Sign,
}

impl Devices<'_> {
    fn connected(&self, fp: Fingerprint) -> Option<(usize, &HardwareWallet)> {
        self.connected
            .iter()
            .enumerate()
            .find(|(_, hw)| hw.is_supported() && hw.fingerprint() == Some(fp))
    }

    /// The device the vault knows for a key: the one Talia kept for it,
    /// or the brand it was registered on; failing both, the device the
    /// same key is on in another vault of this computer (decided
    /// 2026-11-30), so a vault made before Talia kept devices is not asked
    /// about a key the app already knows.
    pub fn recorded(&self, fp: Fingerprint) -> Option<Model> {
        KeptDevices {
            known: self.known,
            registered: self.registered,
        }
        .recorded(fp)
        .or_else(|| self.elsewhere.get(&fp).copied())
    }

    /// The model the guide of the key asked about is for: the answer just
    /// given, or the one the vault knows, unless the list was asked for.
    /// Until there is one, no connected device is looked at for this key
    /// (decided 2026-11-30).
    pub fn guided(&self, fp: Fingerprint) -> Option<Model> {
        let kept = || self.recorded(fp).filter(|model| model.is_exact());
        self.picking
            .model
            .or_else(|| (!self.picking.asked).then(kept).flatten())
    }

    /// Talia: how the key's device signs here (decided 2026-12-01): a
    /// Coldcard Q as the client answered, `None` until then; any other
    /// device its one way. A window without answers signs by cable.
    pub fn link(&self, fp: Fingerprint) -> Option<Link> {
        let model = self.guided(fp)?;
        if !model.asks_link() {
            return model.links().first().copied();
        }
        match self.links {
            Some(links) => links.get(&fp).copied(),
            None => Some(Link::Usb),
        }
    }
}

/// A device's model as a row writes it: "Ledger", not the "ledger" the
/// device library and the vault's settings spell.
pub fn model_name(kind: &str) -> String {
    match kind {
        "ledger" => "Ledger".to_string(),
        "ledger-simulator" => "Ledger simulator".to_string(),
        "bitbox02" => "BitBox02".to_string(),
        "jade" => "Jade".to_string(),
        "specter" => "Specter".to_string(),
        "specter-simulator" => "Specter simulator".to_string(),
        "coldcard" => "Coldcard".to_string(),
        other => other.to_string(),
    }
}

fn name(fingerprint: &Fingerprint, aliases: &HashMap<Fingerprint, String>, ours: bool) -> String {
    match aliases.get(fingerprint).map(|alias| alias.trim()) {
        Some(alias) if !alias.is_empty() => alias.to_string(),
        _ if ours => t!("keys-ours-name"),
        _ => t!("keys-vault-key"),
    }
}

/// The row of one of 21st Capital's keys.
fn our_row(
    signer: &Signer,
    aliases: &HashMap<Fingerprint, String>,
    client_signed: bool,
    requests: Requests,
    enabled: bool,
) -> Key<Message> {
    let key = Key::new(Tile::KeyService, name(&signer.fingerprint, aliases, true));
    if signer.signed {
        return key.text(t!("keys-ours-name")).state(State::Signed);
    }
    let (line, request) = match signer.owner {
        Owner::Rescue => (
            t!("keys-ours-rescue-online"),
            requests
                .rescue
                .then_some(Message::TaliaRescue(talia_rescue::Action::Ask)),
        ),
        _ if !client_signed => (t!("keys-ours-sign-first"), None),
        // Talia: a request sent says so, and the row still opens it again
        // (decided 2026-12-01).
        _ => (
            if requests.cosign_requested {
                t!("keys-ours-requested")
            } else {
                t!("keys-ours-request-online")
            },
            requests
                .cosign
                .then_some(Message::TaliaCosign(talia_cosign::Action::Ask)),
        ),
    };
    let state = match request {
        Some(msg) if enabled => State::Ready(msg),
        _ => State::Waiting,
    };
    key.text(line).state(state)
}

/// The row of one of the client's keys.
fn client_row(
    signer: &Signer,
    aliases: &HashMap<Fingerprint, String>,
    devices: Option<&Devices<'_>>,
    requests: Requests,
    kept: Option<KeptDevices<'_>>,
) -> Key<Message> {
    let fp = signer.fingerprint;
    let key = |tile| Key::new(tile, name(&fp, aliases, false));
    let print = keys::fingerprint(fp);
    let Some(devices) = devices else {
        // The draft's page (decided 2026-11-30): each key shows the device
        // the vault keeps for it, and its own button the way that device
        // signs, as Sparrow does: a Krux by QR, any other by its cable. A
        // key whose device is not known says "Sign" and is asked which
        // device it is on, once. Once the draft has enough, nothing.
        let model = kept.and_then(|kept| kept.recorded(fp));
        let key = match model {
            Some(model) => key(Tile::DeviceMuted)
                .device(Some(model), true)
                .text(model.name()),
            None => key(Tile::Device),
        };
        let label = if model == Some(Model::Krux) {
            t!("keys-sign-qr")
        } else {
            t!("btn-sign")
        };
        return key.mono(print).state(if signer.signed {
            State::Signed
        } else if requests.sign {
            State::Action(label, Message::Spend(SpendTxMessage::SignWith(fp)))
        } else {
            State::Idle
        });
    };
    if devices.hot_signer == Some(fp) {
        return key(Tile::KeyHot)
            .text(t!("keys-this-computer"))
            .mono(print)
            .state(if signer.signed {
                State::Signed
            } else {
                State::Ready(Message::Spend(SpendTxMessage::SelectHotSigner))
            });
    }
    let Some((index, hw)) = devices.connected(fp) else {
        // Not plugged in. The row is the way to its device: how to start
        // the one the vault knows, or which one it is (decided 2026-11-30:
        // the list of every device only when the hardware is not known).
        let model = devices.picked.get(&fp).copied().or(devices.recorded(fp));
        // A Krux is never "connected": its row is always the way to it.
        let key = key(Tile::DeviceMuted).device(model, true);
        let key = match model {
            Some(model) => key.text(model.name()),
            None => key.text(t!("devices-not-connected")),
        };
        return key.mono(print).state(if signer.signed {
            State::Signed
        } else if devices.signing.is_empty() {
            State::Ready(Message::Device(DeviceMessage::Key(fp)))
        } else {
            State::Waiting
        });
    };
    let HardwareWallet::Supported {
        kind, registered, ..
    } = hw
    else {
        unreachable!("`connected` returns supported devices")
    };
    let model = hw.model();
    let name = model.map_or_else(
        || model_name(&kind.to_string()),
        |model| model.name().to_string(),
    );
    let key = key(Tile::Device)
        .device(model, false)
        .text(name)
        .mono(print);
    if signer.signed {
        return key.state(State::Signed);
    }
    let key = key.text(t!("keys-connected"));
    if devices.signing.contains(&fp) || devices.registering == Some(fp) {
        key.state(State::Busy(t!("keys-check-device")))
    } else if *registered == Some(false) {
        // Talia: the vault is registered on the device here, then signed
        // (decided 2026-11-30): no detour through Settings.
        key.note(Status::quiet(t!("keys-registers-first")))
            .state(State::Ready(Message::SelectHardwareWallet(index)))
    } else {
        key.state(State::Ready(Message::SelectHardwareWallet(index)))
    }
}

/// The device that is signing now, on its own step: what to approve on it.
/// `None` when no device is signing, or it is one Talia cannot name.
pub fn signing_guide<'a>(
    aliases: &HashMap<Fingerprint, String>,
    devices: &Devices<'_>,
) -> Option<(String, Element<'a, Message>)> {
    // The device that is signing, or the one that just did or refused.
    let (fp, hw) = devices.connected.iter().find_map(|hw| {
        let fp = hw.fingerprint()?;
        let ended = devices.ended.is_some_and(|(key, _)| key == fp);
        let registering = devices.registering == Some(fp);
        (devices.signing.contains(&fp) || ended || registering).then_some((fp, hw))
    })?;
    // Registering the vault first: the device's registration pages.
    if devices.registering == Some(fp) {
        let phase = device::phase(hw, true, None);
        let guide = device::card_as(
            hw,
            devices.guided(fp),
            Job::Register,
            devices.facts.clone(),
            phase,
        )?;
        return Some((name(&fp, aliases, false), guide));
    }
    let phase = device::phase(hw, devices.signing.contains(&fp), devices.ended);
    let guide = device::card_as(
        hw,
        devices.guided(fp),
        Job::Sign,
        devices.facts.clone(),
        phase,
    )?;
    Some((name(&fp, aliases, false), guide))
}

/// The device of the key asked about, once it is on its cable and before it
/// has started: locked, or its app closed. Liana cannot read its key yet,
/// so it is known by the model the client picked or the vault kept; with
/// no model to go by, no device is looked at (decided 2026-11-30).
pub fn starting<'a>(devices: &'a Devices<'_>, fp: Fingerprint) -> Option<&'a HardwareWallet> {
    let expected = devices.guided(fp)?;
    devices.connected.iter().find(|hw| {
        !hw.is_supported()
            && device::is_picked(hw, Some(expected))
            && device::state_of(hw, device::Phase::Idle).is_some()
    })
}

/// The key the client asked about, while its device is not plugged in: how
/// to start the device the vault knows, or "Which device?" when it knows
/// none (a Ledger is asked for its model once). `None` as soon as the
/// device answers: its row is then the next step.
pub fn start_guide<'a>(
    signers: &Signers,
    aliases: &HashMap<Fingerprint, String>,
    devices: &Devices<'a>,
) -> Option<(String, Element<'a, Message>)> {
    let fp = devices.guide?;
    let waiting = signers
        .keys
        .iter()
        .any(|key| key.fingerprint == fp && !key.signed && key.owner == Owner::Client);
    if !waiting || devices.hot_signer == Some(fp) {
        return None;
    }
    // Talia: a Coldcard Q asks how it signs first, and its QR route stays
    // whatever is plugged in (decided 2026-12-01).
    if let Some(step) = coldcard_q_step(devices, fp) {
        return Some((name(&fp, aliases, false), step));
    }
    // The key's device answered: its row is the next step. Not while the
    // list is still asked: a device that is plugged in does not answer for
    // the client.
    if devices.connected(fp).is_some() && devices.guided(fp).is_some() {
        return None;
    }
    // On its cable and not started yet: the drawing follows the device
    // itself, whatever was picked (decided 2026-11-30).
    if let Some(guide) = starting(devices, fp).and_then(|hw| {
        device::card_as(
            hw,
            devices.guided(fp),
            Job::Sign,
            devices.facts.clone(),
            device::Phase::Idle,
        )
    }) {
        return Some((name(&fp, aliases, false), guide));
    }
    let on = |message| Message::Device(DeviceMessage::Guide(message));
    // A Ledger whose model was never kept is asked among the Ledgers.
    let among = (!devices.picking.asked)
        .then(|| devices.recorded(fp))
        .flatten()
        .filter(|model| !model.is_exact())
        .map_or(liana_ui::component::device::MODELS.to_vec(), |model| {
            model.brand().models()
        });
    // A Krux: the transaction as a code for its camera, and the camera for
    // the signed one it shows back.
    let krux = devices.krux.map(|krux| {
        krux.view(
            Some((
                liana_ui::component::device::art::Screen::QrSign,
                devices.facts.clone(),
            )),
            crate::talia_krux::sign_steps(),
            Some(t!("krux-load-reminder")),
            Some(t!("krux-scan-signed")),
        )
        .map(Message::Krux)
    });
    // The camera open: it alone, with its own Back, and no "Another
    // device" under it (decided 2026-11-30).
    if devices.krux.is_some_and(|krux| krux.scanning()) {
        return krux.map(|camera| (name(&fp, aliases, false), camera));
    }
    let guide = device::ask(
        // Talia: the list is this key's: its link is "Replace device", and
        // what is picked becomes the key's device (decided 2026-11-30).
        device::Picked {
            model: devices.guided(fp),
            replace: true,
            ..devices.picking
        },
        &among,
        t!("devices-which-key"),
        Job::Sign,
        devices.facts.clone(),
        on,
        krux,
    );
    // A Coldcard Q on its cable can switch to QR codes.
    let switch = devices
        .guided(fp)
        .filter(|model| model.asks_link() && devices.links.is_some())
        .map(|_| link_switch(Link::Qr));
    let guide = match switch {
        Some(switch) => liana_ui::widget::Column::new()
            .push(guide)
            .push(switch)
            .spacing(liana_ui::spacing::VSpacing::S)
            .into(),
        None => guide,
    };
    Some((name(&fp, aliases, false), guide))
}

/// "Sign with QR codes instead", "Sign with the USB cable instead".
fn link_switch<'a>(to: Link) -> Element<'a, Message> {
    let label = match to {
        Link::Qr => t!("devices-link-use-qr"),
        Link::Usb => t!("devices-link-use-usb"),
    };
    button::btn_text_link(label, Some(Message::Device(DeviceMessage::Link(to)))).into()
}

/// Talia: the key asked about is on a Coldcard Q (decided 2026-12-01):
/// "How do you want to sign?" until it is answered, then by QR codes its
/// vault or its transaction, with the camera for the signed one. `None` on
/// its cable, which goes on as every plugged-in device does.
fn coldcard_q_step<'a>(devices: &Devices<'a>, fp: Fingerprint) -> Option<Element<'a, Message>> {
    use liana_ui::{spacing::VSpacing, widget::Column};
    let model = devices.guided(fp).filter(|model| model.asks_link())?;
    devices.links?;
    let another = button::btn_text_link(
        t!("devices-replace"),
        Some(Message::Device(DeviceMessage::Guide(
            device::Message::Another,
        ))),
    );
    match devices.link(fp) {
        Some(Link::Usb) => None,
        None => Some(
            Column::new()
                .push(liana_ui::component::device::link_picker(
                    t!("devices-link-question"),
                    model,
                    |link| Message::Device(DeviceMessage::Link(link)),
                ))
                .push(another)
                .spacing(VSpacing::S)
                .into(),
        ),
        Some(Link::Qr) => {
            let krux = devices.krux?;
            // The camera open: it alone, with its own Back.
            if krux.scanning() {
                return Some(krux.view(None, Vec::new(), None, None).map(Message::Krux));
            }
            let (code, actions): (Element<'a, Message>, Vec<Element<'a, Message>>) =
                match devices.qr_stage? {
                    QrStage::Vault { name } => (
                        krux.view(
                            Some((
                                liana_ui::component::device::art::Screen::QrRegister,
                                liana_ui::component::device::Facts {
                                    name: Some(name.clone()),
                                    ..devices.facts.clone()
                                },
                            )),
                            crate::talia_coldcard::vault_steps(name),
                            Some(t!("coldcard-qr-register-reminder")),
                            None,
                        )
                        .map(Message::Krux),
                        vec![button::btn_forward(
                            t!("coldcard-qr-register-done"),
                            Some(Message::Device(DeviceMessage::VaultSaved)),
                        )
                        .into()],
                    ),
                    QrStage::Sign => (
                        krux.view(
                            Some((
                                liana_ui::component::device::art::Screen::QrSign,
                                devices.facts.clone(),
                            )),
                            crate::talia_coldcard::sign_steps(),
                            Some(t!("coldcard-qr-sign-reminder")),
                            Some(t!("krux-scan-signed")),
                        )
                        .map(Message::Krux),
                        vec![button::btn_text_link(
                            t!("coldcard-qr-show-vault"),
                            Some(Message::Device(DeviceMessage::ShowVault)),
                        )
                        .into()],
                    ),
                };
            Some(
                Column::new()
                    .push(code)
                    .extend(actions)
                    .push(link_switch(Link::Usb))
                    .push(another)
                    .spacing(VSpacing::S)
                    .into(),
            )
        }
    }
}

/// One row per key, 21st Capital's last.
pub fn key_rows<'a>(
    signers: &Signers,
    aliases: &HashMap<Fingerprint, String>,
    devices: Option<&Devices<'_>>,
    requests: Requests,
    kept: Option<KeptDevices<'_>>,
) -> Vec<Element<'a, Message>> {
    let client_signed = signers.client_signed();
    // Nothing else is started while a device is signing.
    let enabled = devices.is_none_or(|devices| devices.signing.is_empty());
    signers
        .keys
        .iter()
        .map(|signer| {
            keys::row(match signer.owner {
                Owner::Client => client_row(signer, aliases, devices, requests, kept),
                _ => our_row(signer, aliases, client_signed, requests, enabled),
            })
        })
        .collect()
}

fn in_use(hw: &HardwareWallet) -> bool {
    matches!(
        hw,
        HardwareWallet::Unsupported {
            reason: UnsupportedReason::InUse,
            ..
        }
    )
}

/// What Liana says about a connected device that cannot sign here, as one
/// line.
fn other_device_note(hw: &HardwareWallet) -> String {
    let note = match hw {
        HardwareWallet::Supported { .. } => t!("hw-not-in-spending-path"),
        HardwareWallet::Locked {
            pairing_code: Some(code),
            ..
        } => t!("device-locked-check-code", code = code.clone()),
        HardwareWallet::Locked { .. } => t!("device-locked"),
        HardwareWallet::Unsupported { kind, reason, .. } => match reason {
            UnsupportedReason::NotPartOfWallet(_) => t!("device-unrelated-wallet"),
            UnsupportedReason::WrongNetwork => t!("business-wrong-network-device"),
            UnsupportedReason::DeviceLocked => t!("device-locked"),
            UnsupportedReason::AppIsNotOpen => t!("device-open-app"),
            UnsupportedReason::InUse => t!("device-in-use"),
            // Talia: a Ledger's version is its Bitcoin app's (decided
            // 2026-11-30).
            UnsupportedReason::Version {
                minimal_supported_version,
            } => crate::hw::outdated_message(kind, minimal_supported_version),
            // Talia: what the device lacks, never "Connection error"
            // (decided 2026-11-30).
            UnsupportedReason::Method(method) => {
                t!("installer-device-method-unsupported", method = *method)
            }
        },
    };
    // The catalogue breaks some of these lines for Liana's narrow column.
    note.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The connected devices that cannot sign here for a reason the client has
/// to know (another vault's key, the wrong network, old firmware), each
/// with what Liana says about it. A device that is merely another one, or
/// that has not started, is passed over (decided 2026-11-30): the keys of
/// this transaction say which device is wanted.
pub fn other_devices<'a, M: Clone + 'a>(connected: &[HardwareWallet]) -> Vec<Element<'a, M>> {
    connected
        .iter()
        // Talia: a device another program holds is listed too, whichever
        // key it is (decided 2026-12-01).
        .filter(|hw| device::state_of(hw, device::Phase::Idle).is_none() || in_use(hw))
        .filter_map(|hw| {
            let (kind, fingerprint) = match hw {
                HardwareWallet::Supported { .. } => return None,
                HardwareWallet::Unsupported {
                    kind,
                    reason: UnsupportedReason::NotPartOfWallet(fingerprint),
                    ..
                } => (kind, Some(*fingerprint)),
                HardwareWallet::Unsupported { kind, .. } | HardwareWallet::Locked { kind, .. } => {
                    (kind, None)
                }
            };
            let key =
                Key::new(Tile::DeviceMuted, model_name(&kind.to_string())).device(hw.model(), true);
            let key = match fingerprint {
                Some(fingerprint) => key.mono(keys::fingerprint(fingerprint)),
                None => key,
            };
            let key = key.note(Status::quiet(other_device_note(hw)));
            let key = if in_use(hw) {
                key.info(device::in_use_info(hw))
            } else {
                key
            };
            Some(keys::row(key))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use liana::miniscript::descriptor::DescriptorPublicKey;
    use std::str::FromStr;

    const XPUB: &str = "tpubDEwJnTwfKoMvu8AXXBPydBVWDpzNP5tatjjZ56q4TQioGL7iL9xzTbMoCCQ3tfGihtff7vtR4xsjcRuhZ7HWARVAkGZ1HZcpBhVdou76k7j";

    fn fp(hex: &str) -> Fingerprint {
        Fingerprint::from_str(hex).unwrap()
    }

    fn key(hex: &str) -> DescriptorPublicKey {
        DescriptorPublicKey::from_str(&format!("[{hex}/48'/1'/0'/2']{XPUB}/<0;1>/*")).unwrap()
    }

    fn path() -> PathInfo {
        // Our co-signer is listed between the client's two keys.
        PathInfo::Multi(2, vec![key("aaaaaaaa"), key("c0c0c0c0"), key("bbbbbbbb")])
    }

    fn ours() -> OurKeys {
        (vec![fp("c0c0c0c0")], Some(vec![fp("d0d0d0d0")]))
    }

    fn signed(list: &[&str]) -> HashSet<Fingerprint> {
        list.iter().map(|hex| fp(hex)).collect()
    }

    #[test]
    fn our_key_is_always_the_last_row() {
        let signers = Signers::new(&path(), &signed(&[]), Some(&ours()));
        let order: Vec<(String, Owner)> = signers
            .keys
            .iter()
            .map(|key| (key.fingerprint.to_string(), key.owner))
            .collect();
        assert_eq!(
            order,
            [
                ("aaaaaaaa".to_string(), Owner::Client),
                ("bbbbbbbb".to_string(), Owner::Client),
                ("c0c0c0c0".to_string(), Owner::Cosigner),
            ]
        );
        assert_eq!(signers.needed, 2);
    }

    #[test]
    fn without_our_list_every_key_is_the_clients() {
        let signers = Signers::new(&path(), &signed(&[]), None);
        assert!(signers.keys.iter().all(|key| key.owner == Owner::Client));
        // The vault's own order is kept.
        assert_eq!(signers.keys[1].fingerprint, fp("c0c0c0c0"));
    }

    #[test]
    fn progress_counts_signatures_and_knows_when_only_ours_is_left() {
        let ours = ours();
        let none = Signers::new(&path(), &signed(&[]), Some(&ours));
        assert_eq!(
            none.progress(),
            Progress {
                signed: 0,
                needed: 2,
                ours_next: false
            }
        );
        assert!(!none.client_signed());

        // One of two own keys signed: the other own key may still sign.
        let one = Signers::new(&path(), &signed(&["aaaaaaaa"]), Some(&ours));
        assert_eq!(one.progress().signed, 1);
        assert!(!one.progress().ours_next);
        assert!(one.client_signed());

        // Both signed: enough, nothing is next.
        let both = Signers::new(&path(), &signed(&["aaaaaaaa", "bbbbbbbb"]), Some(&ours));
        assert!(both.progress().enough());

        // A 2-of-2 of one own key and ours: after the client, ours is next.
        let two = PathInfo::Multi(2, vec![key("c0c0c0c0"), key("aaaaaaaa")]);
        let waiting = Signers::new(&two, &signed(&["aaaaaaaa"]), Some(&ours));
        assert!(waiting.progress().ours_next);
        assert_eq!(waiting.keys[1].owner, Owner::Cosigner);
    }

    #[test]
    fn a_rescue_layer_is_ours_alone() {
        let layer = PathInfo::Single(key("d0d0d0d0"));
        let signers = Signers::new(&layer, &signed(&[]), Some(&ours()));
        assert_eq!(signers.needed, 1);
        assert_eq!(signers.keys[0].owner, Owner::Rescue);
        assert!(signers.progress().ours_next);
        // No key of the client's on this path, so nothing to sign first.
        assert!(signers.client_signed());
    }

    /// The file pair (Export, Import) under a row of the draft's page
    /// (decided 2026-11-30): a Krux key while it has to sign, our co-signer
    /// once it is next, and the Rescue Key beside its request (decided
    /// 2026-12-01). Never once signed, nor once the draft waits no more.
    #[test]
    fn the_file_pair_is_under_the_rows_that_sign_by_file() {
        let ours = ours();
        let (known, registered) = (HashMap::from([(fp("bbbbbbbb"), Model::Krux)]), Vec::new());
        let kept = KeptDevices {
            known: &known,
            registered: &registered,
        };
        let pairs = |signers: &Signers, waiting| -> Vec<(String, bool)> {
            signers
                .keys
                .iter()
                .map(|key| {
                    (
                        key.fingerprint.to_string(),
                        signers.by_file(key, waiting, kept),
                    )
                })
                .collect()
        };
        let row = |fp: &str, by_file| (fp.to_string(), by_file);

        // Nothing signed: the Krux key only; the co-signer is not next yet.
        let unsigned = Signers::new(&path(), &signed(&[]), Some(&ours));
        assert_eq!(
            pairs(&unsigned, true),
            [
                row("aaaaaaaa", false),
                row("bbbbbbbb", true),
                row("c0c0c0c0", false)
            ]
        );
        // The Ledger signed: the Krux key still, and the co-signer is next.
        let once = Signers::new(&path(), &signed(&["aaaaaaaa"]), Some(&ours));
        assert_eq!(
            pairs(&once, true),
            [
                row("aaaaaaaa", false),
                row("bbbbbbbb", true),
                row("c0c0c0c0", true)
            ]
        );
        // The Krux key signed: not under it any more.
        let krux = Signers::new(&path(), &signed(&["bbbbbbbb"]), Some(&ours));
        assert_eq!(pairs(&krux, true)[1], row("bbbbbbbb", false));
        // The draft waits no more (enough signatures, sent): no pair at all.
        assert!(pairs(&once, false).iter().all(|(_, by_file)| !by_file));

        // A rescue: the pair under the Rescue Key's row, beside its request,
        // until the signed rescue is loaded back.
        let layer = PathInfo::Single(key("d0d0d0d0"));
        let rescue = Signers::new(&layer, &signed(&[]), Some(&ours));
        assert_eq!(pairs(&rescue, true), [row("d0d0d0d0", true)]);
        let rescued = Signers::new(&layer, &signed(&["d0d0d0d0"]), Some(&ours));
        assert_eq!(pairs(&rescued, true), [row("d0d0d0d0", false)]);
        assert_eq!(pairs(&rescue, false), [row("d0d0d0d0", false)]);
    }

    #[test]
    fn our_row_asks_only_after_the_clients_signature() {
        liana_i18n::set_locale(liana_i18n::SupportedLocale::En);
        let ours = ours();
        let aliases = HashMap::new();
        let both = Requests {
            cosign: true,
            rescue: true,
            ..Default::default()
        };
        let row = |signers: &Signers, requests, enabled| {
            let signer = signers.keys.last().unwrap();
            format!(
                "{:?}",
                our_row(signer, &aliases, signers.client_signed(), requests, enabled)
            )
        };
        let unsigned = Signers::new(&path(), &signed(&[]), Some(&ours));
        let line = row(&unsigned, both, true);
        assert!(line.contains("sign your own key first"), "{}", line);
        assert!(line.contains("Waiting"), "{}", line);

        let signed_once = Signers::new(&path(), &signed(&["aaaaaaaa"]), Some(&ours));
        let line = row(&signed_once, both, true);
        assert!(line.contains("request online"), "{}", line);
        assert!(line.contains("Ready(TaliaCosign(Ask))"), "{}", line);
        // Not offered (not saved yet, or a device is signing): it waits.
        assert!(row(&signed_once, Requests::default(), true).contains("Waiting"));
        assert!(row(&signed_once, both, false).contains("Waiting"));

        let rescue = Signers::new(
            &PathInfo::Single(key("d0d0d0d0")),
            &signed(&[]),
            Some(&ours),
        );
        assert!(row(&rescue, both, true).contains("Ready(TaliaRescue(Ask))"));

        let done = Signers::new(&path(), &signed(&["aaaaaaaa", "c0c0c0c0"]), Some(&ours));
        assert!(row(&done, both, true).contains("Signed"));
    }

    /// Talia: a co-sign request sent is said on our row, which still opens
    /// it again (decided 2026-12-01).
    #[test]
    fn our_row_says_a_request_was_sent() {
        liana_i18n::set_locale(liana_i18n::SupportedLocale::En);
        let ours = ours();
        let aliases = HashMap::new();
        let signers = Signers::new(&path(), &signed(&["aaaaaaaa"]), Some(&ours));
        let signer = signers.keys.last().unwrap();
        let requested = Requests {
            cosign: true,
            cosign_requested: true,
            ..Default::default()
        };
        let line = format!(
            "{:?}",
            our_row(signer, &aliases, signers.client_signed(), requested, true)
        );
        assert!(
            line.contains("Requested · the signed file comes by email"),
            "{}",
            line
        );
        assert!(line.contains("Ready(TaliaCosign(Ask))"), "{}", line);
        // Once our signature is in, it is signed, whatever was asked.
        let done = Signers::new(&path(), &signed(&["aaaaaaaa", "c0c0c0c0"]), Some(&ours));
        let signer = done.keys.last().unwrap();
        let line = format!(
            "{:?}",
            our_row(signer, &aliases, done.client_signed(), requested, true)
        );
        assert!(
            line.contains("Signed") && !line.contains("Requested"),
            "{}",
            line
        );
    }

    /// The draft's page (decided 2026-11-30): each of the client's keys
    /// has its own Sign while the draft waits; 21st Capital's keep their
    /// status, and nothing is offered while a device signs.
    #[test]
    fn each_client_key_has_its_own_sign_on_the_page() {
        liana_i18n::set_locale(liana_i18n::SupportedLocale::En);
        let ours = ours();
        let aliases = HashMap::new();
        let page = |requests| {
            let signers = Signers::new(&path(), &signed(&["bbbbbbbb"]), Some(&ours));
            signers
                .keys
                .iter()
                .map(|signer| match signer.owner {
                    Owner::Client => {
                        format!("{:?}", client_row(signer, &aliases, None, requests, None))
                    }
                    _ => format!(
                        "{:?}",
                        our_row(signer, &aliases, signers.client_signed(), requests, true)
                    ),
                })
                .collect::<Vec<_>>()
        };
        let waiting = Requests {
            sign: true,
            ..Default::default()
        };
        let rows = page(waiting);
        assert!(
            rows[0].contains("Action(\"Sign\", Spend(SignWith(aaaaaaaa)))"),
            "{}",
            rows[0]
        );
        assert!(rows[1].contains("Signed"), "{}", rows[1]);
        assert!(!rows[1].contains("Action"), "{}", rows[1]);
        // 21st Capital's key, last: its own status, never a Sign.
        assert!(!rows[2].contains("Action"), "{}", rows[2]);
        // Enough signatures, or a device signing: no Sign, and no "Waiting".
        let rows = page(Requests::default());
        assert!(rows[0].contains("Idle"), "{}", rows[0]);
    }

    /// Signing a key whose device is not known (decided 2026-11-30): no
    /// plugged-in device is looked at before the client has said which
    /// one it is, and then only one of that model.
    #[test]
    fn a_key_looks_at_no_device_before_its_model_is_picked() {
        let fp = Fingerprint::from_str("a0a0a0a0").unwrap();
        let waiting = |kind, id: &str| HardwareWallet::Unsupported {
            id: id.to_string(),
            kind,
            version: None,
            reason: UnsupportedReason::DeviceLocked,
        };
        let connected = [
            waiting(async_hwi::DeviceKind::BitBox02, "made-up-nova"),
            waiting(async_hwi::DeviceKind::Ledger, "made-up-28689"),
        ];
        let (signing, picked, known, facts) = Default::default();
        let elsewhere = HashMap::new();
        let devices = |picking| Devices {
            connected: &connected,
            registered: &[],
            hot_signer: None,
            signing: &signing,
            guide: Some(fp),
            picked: &picked,
            known: &known,
            elsewhere: &elsewhere,
            picking,
            krux: None,
            facts: &facts,
            ended: None,
            registering: None,
            links: None,
            qr_stage: None,
        };
        let of = |model| device::Picked {
            model: Some(model),
            ..Default::default()
        };
        assert!(starting(&devices(Default::default()), fp).is_none());
        let seen = |model| starting(&devices(of(model)), fp).and_then(|hw| hw.model());
        assert_eq!(seen(Model::LedgerFlex), Some(Model::LedgerFlex));
        assert_eq!(seen(Model::BitBoxNova), Some(Model::BitBoxNova));
        assert_eq!(seen(Model::Jade), None);
        assert_eq!(seen(Model::LedgerNanoX), None);
    }

    #[test]
    fn a_device_model_is_written_as_a_name() {
        assert_eq!(model_name("ledger"), "Ledger");
        assert_eq!(model_name("bitbox02"), "BitBox02");
        assert_eq!(model_name(&async_hwi::DeviceKind::Jade.to_string()), "Jade");
        // A model this version does not know is shown as it comes.
        assert_eq!(model_name("Passport"), "Passport");
    }

    #[test]
    fn a_key_without_a_name_is_never_a_blank_row() {
        liana_i18n::set_locale(liana_i18n::SupportedLocale::En);
        let aliases = HashMap::from([(fp("aaaaaaaa"), "  ".to_string())]);
        assert_eq!(name(&fp("aaaaaaaa"), &aliases, false), "Vault key");
        assert_eq!(name(&fp("c0c0c0c0"), &aliases, true), "21st Capital");
    }
}
