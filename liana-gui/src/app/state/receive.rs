//! Talia: Receive in the iPhone app's shape (decided 2026-11-30). The page
//! shows one address: its QR code on a white tile, the address in large
//! mono groups, its note, and "Verify on signing device". It is the newest
//! address still waiting for coins, or the one picked from the short list
//! under it; the whole list lives on the Addresses page.
//!
//! What Liana's Receive did stays: a new address asks for its note first and
//! is only then revealed, every address is checked against the vault's
//! descriptor before it is shown, and a signing device can display it.
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use iced::{widget::qr_code, Subscription, Task};
use liana::miniscript::bitcoin::{
    bip32::{ChildNumber, Fingerprint},
    Address, Network,
};
use liana_ui::{component::form, widget::modal, widget::*};

use crate::daemon::model::LabelsLoader;
use crate::dir::LianaDirectory;
use crate::{
    app::{
        cache::Cache,
        error::Error,
        menu::Menu,
        message::Message,
        state::{
            addresses::{address_qr, device_name},
            label::LabelsEdited,
            State,
        },
        view,
        wallet::Wallet,
    },
    hw::{HardwareWallet, HardwareWallets},
};

use crate::daemon::{
    model::{LabelItem, Labelled},
    Daemon,
};

const PREV_ADDRESSES_PAGE_SIZE: usize = 20;

#[allow(clippy::large_enum_variant)]
pub enum Modal {
    VerifyAddress(VerifyAddressModal),
    ShowQrCode(ShowQrCodeModal),
    EditLabel(String),
    NewAddress(NewAddressModal),
    None,
}

#[derive(Debug, Default)]
pub struct Addresses {
    list: Vec<Address>,
    derivation_indexes: Vec<ChildNumber>,
    labels: HashMap<String, String>,
}

impl Addresses {
    pub fn is_empty(&self) -> bool {
        self.list.is_empty() && self.derivation_indexes.is_empty() && self.labels.is_empty()
    }
}

impl Labelled for Addresses {
    fn labelled(&self) -> Vec<LabelItem> {
        self.list
            .iter()
            .map(|a| LabelItem::Address(a.clone()))
            .collect()
    }
    fn labels(&mut self) -> &mut HashMap<String, String> {
        &mut self.labels
    }
}

pub struct ReceivePanel {
    data_dir: LianaDirectory,
    wallet: Arc<Wallet>,
    /// The addresses still waiting for coins, newest first.
    prev_addresses: Addresses,
    prev_continue_from: Option<ChildNumber>,
    /// The address the page shows, when it is not the newest: one picked
    /// from the list under it.
    selected: Option<ChildNumber>,
    /// The shown address's QR code, and the address it was made for.
    hero_qr: Option<(Address, qr_code::Data)>,
    /// The addresses a signing device has shown, and on which device.
    verified: HashMap<String, String>,
    labels_edited: LabelsEdited,
    modal: Modal,
    warning: Option<Error>,
}

impl ReceivePanel {
    pub fn new(data_dir: LianaDirectory, wallet: Arc<Wallet>) -> Self {
        Self {
            data_dir,
            wallet,
            prev_addresses: Addresses::default(),
            prev_continue_from: None,
            selected: None,
            hero_qr: None,
            verified: HashMap::new(),
            labels_edited: LabelsEdited::default(),
            modal: Modal::None,
            warning: None,
        }
    }

    pub fn address(&self, i: usize) -> Option<&Address> {
        self.prev_addresses.list.get(i)
    }

    pub fn derivation_index(&self, i: usize) -> Option<&ChildNumber> {
        self.prev_addresses.derivation_indexes.get(i)
    }

    /// Where in the list the shown address is: the picked one, or the
    /// newest. `None` while the vault has no address waiting for coins.
    fn hero_position(&self) -> Option<usize> {
        hero_position(&self.prev_addresses.derivation_indexes, self.selected)
    }

    /// Make the QR code of the address the page now shows.
    fn refresh_hero(&mut self) {
        let address = self.hero_position().and_then(|i| self.address(i)).cloned();
        if self.hero_qr.as_ref().map(|(a, _)| a) == address.as_ref() {
            return;
        }
        self.hero_qr = address.and_then(|a| address_qr(&a).map(|qr| (a, qr)));
    }

    fn update_labels(
        &mut self,
        daemon: Arc<dyn Daemon + Sync + Send>,
        message: Message,
    ) -> Task<Message> {
        match self.labels_edited.update(
            daemon,
            message,
            std::iter::once(&mut self.prev_addresses as &mut dyn LabelsLoader),
        ) {
            Ok(cmd) => cmd,
            Err(e) => {
                self.warning = Some(e);
                Task::none()
            }
        }
    }
}

/// The place of the address a page of one address shows, in a list ordered
/// newest first: the picked index if the list still has it, else the newest.
pub fn hero_position(indexes: &[ChildNumber], selected: Option<ChildNumber>) -> Option<usize> {
    selected
        .and_then(|s| indexes.iter().position(|i| *i == s))
        .or(if indexes.is_empty() { None } else { Some(0) })
}

impl State for ReceivePanel {
    fn view<'a>(&'a self, cache: &'a Cache) -> Element<'a, view::Message> {
        let position = self.hero_position();
        let hero = match (position, &self.hero_qr) {
            (Some(i), Some((address, qr))) => Some(view::receive::Shown {
                address,
                index: self.prev_addresses.derivation_indexes[i],
                qr,
                verified_on: self.verified.get(&address.to_string()).map(String::as_str),
                is_newest: i == 0,
            }),
            _ => None,
        };
        let content = view::dashboard(
            &Menu::Receive,
            cache,
            self.warning.as_ref(),
            view::receive::receive(
                hero,
                &self.prev_addresses.list,
                &self.prev_addresses.derivation_indexes,
                &self.prev_addresses.labels,
            ),
        );

        match &self.modal {
            Modal::VerifyAddress(m) => modal::Modal::new(content, m.view())
                .on_blur(Some(view::Message::Close))
                .into(),
            Modal::ShowQrCode(m) => modal::Modal::new(content, m.view())
                .on_blur(Some(view::Message::Close))
                .into(),
            Modal::EditLabel(addr) => {
                let value = self
                    .labels_edited
                    .cache()
                    .get(addr)
                    .expect("seeded when EditLabel modal opened");
                modal::Modal::new(content, view::receive::edit_label_modal(addr, value))
                    .on_blur(Some(view::Message::Label(
                        vec![addr.clone()],
                        view::LabelMessage::Cancel,
                    )))
                    .into()
            }
            Modal::NewAddress(m) => {
                // No blur-to-close while the label is saving and the address is revealing.
                let on_blur = (!m.is_processing())
                    .then_some(view::Message::NewAddress(view::NewAddressMessage::Close));
                modal::Modal::new(content, m.view()).on_blur(on_blur).into()
            }
            Modal::None => content,
        }
    }

    fn subscription(&self) -> Subscription<Message> {
        match &self.modal {
            Modal::VerifyAddress(modal) => modal.subscription(),
            _ => Subscription::none(),
        }
    }

    fn update(
        &mut self,
        daemon: Arc<dyn Daemon + Sync + Send>,
        cache: &Cache,
        message: Message,
    ) -> Task<Message> {
        match message {
            Message::View(view::Message::Label(items, view::LabelMessage::Edit)) => {
                let addr = items.into_iter().next().unwrap_or_default();
                let current = self
                    .prev_addresses
                    .labels
                    .get(&addr)
                    .cloned()
                    .unwrap_or_default();
                self.labels_edited.edit(addr.clone(), current);
                self.modal = Modal::EditLabel(addr);
                Task::none()
            }
            Message::View(view::Message::Label(_, view::LabelMessage::Confirm))
            | Message::View(view::Message::Label(_, view::LabelMessage::Cancel)) => {
                self.modal = Modal::None;
                self.update_labels(daemon, message)
            }
            Message::View(view::Message::Label(_, _)) | Message::LabelsUpdated(_) => {
                self.update_labels(daemon, message)
            }
            Message::ReceiveAddress(res) => {
                // Reveal-and-label completed: the new address is recorded
                // and becomes the one the page shows.
                match res {
                    Ok((address, index)) => {
                        self.warning = None;
                        if let Modal::NewAddress(m) = &mut self.modal {
                            if let Some(label) = m.revealed() {
                                let key = LabelItem::Address(address.clone()).to_string();
                                self.prev_addresses.list.insert(0, address);
                                self.prev_addresses.derivation_indexes.insert(0, index);
                                self.prev_addresses.labels.insert(key, label);
                                self.selected = None;
                                self.refresh_hero();
                            }
                        }
                    }
                    Err(e) => {
                        self.warning = Some(e);
                    }
                }
                self.modal = Modal::None;
                Task::none()
            }
            Message::View(view::Message::NewAddress(msg)) => match msg {
                view::NewAddressMessage::LabelEdited(s) => {
                    if let Modal::NewAddress(m) = &mut self.modal {
                        m.edit_label(s);
                    }
                    Task::none()
                }
                view::NewAddressMessage::Confirm => {
                    // Reveal first, then store the label on the address that was actually
                    // revealed. Labelling the revealed address (not a guessed one) makes a
                    // mislabel impossible; the worst case is a missing label.
                    let label = if let Modal::NewAddress(m) = &mut self.modal {
                        m.start_reveal()
                    } else {
                        None
                    };
                    if let Some(label) = label {
                        let daemon = daemon.clone();
                        let wallet = self.wallet.clone();
                        let network = cache.network;
                        Task::perform(
                            async move {
                                let res = daemon.get_new_address().await?;
                                check_receive_address(
                                    &wallet,
                                    &res.address,
                                    res.derivation_index,
                                    network,
                                )?;
                                let updates = HashMap::from([(
                                    LabelItem::Address(res.address.clone()),
                                    Some(label),
                                )]);
                                if let Err(e) = daemon.update_labels(&updates).await {
                                    // FIXME: should we add a retry or error mechanism here?
                                    tracing::warn!(
                                        "failed to store label for {}: {e}",
                                        res.address
                                    );
                                }
                                Ok((res.address, res.derivation_index))
                            },
                            Message::ReceiveAddress,
                        )
                    } else {
                        Task::none()
                    }
                }
                view::NewAddressMessage::Close => {
                    self.modal = Modal::None;
                    Task::none()
                }
            },
            Message::View(view::Message::Close) => {
                self.modal = Modal::None;
                Task::none()
            }
            Message::View(view::Message::Addresses(msg)) => {
                match msg {
                    // An address of the list under the shown one takes its place.
                    view::AddressesMessage::Open(index) => {
                        self.selected = Some(index);
                        self.refresh_hero();
                    }
                    view::AddressesMessage::Back => {
                        self.selected = None;
                        self.refresh_hero();
                    }
                    view::AddressesMessage::Verify => {
                        if let Some(i) = self.hero_position() {
                            self.modal = Modal::VerifyAddress(VerifyAddressModal::new(
                                self.data_dir.clone(),
                                self.wallet.clone(),
                                cache.network,
                                self.prev_addresses.list[i].clone(),
                                self.prev_addresses.derivation_indexes[i],
                            ));
                        }
                    }
                    view::AddressesMessage::Tab(_) | view::AddressesMessage::Search(_) => {}
                }
                Task::none()
            }
            Message::View(view::Message::NextReceiveAddress) => {
                self.modal = Modal::NewAddress(NewAddressModal::new());
                Task::none()
            }
            Message::RevealedAddresses(res, start_index) => {
                match res {
                    Ok(revealed) => {
                        self.warning = None;
                        // Make sure these results are for the expected continuation.
                        // The start index can only be None for the first request when there are no prev addresses saved.
                        if self.prev_continue_from == start_index
                            && (start_index.is_some() || self.prev_addresses.is_empty())
                        {
                            if let Err(e) = revealed.addresses.iter().try_for_each(|entry| {
                                check_receive_address(
                                    &self.wallet,
                                    &entry.address,
                                    entry.index,
                                    cache.network,
                                )
                            }) {
                                self.warning = Some(e);
                                return Task::none();
                            }
                            for entry in revealed.addresses.iter() {
                                // A new wallet always has index 0 "revealed", but we ignore it as
                                // it was not generated by the user.
                                if entry.index == 0.into() {
                                    continue;
                                }
                                self.prev_addresses.list.push(entry.address.clone());
                                self.prev_addresses.derivation_indexes.push(entry.index);
                                if let Some(label) = &entry.label {
                                    self.prev_addresses.labels.insert(
                                        LabelItem::from(entry.address.clone()).to_string(),
                                        label.clone(),
                                    );
                                }
                            }
                            self.prev_continue_from = revealed.continue_from;
                            self.refresh_hero();
                        }
                    }
                    Err(e) => {
                        self.warning = Some(e);
                    }
                };
                Task::none()
            }
            Message::Verified(fingerprint, Ok(())) => {
                // The device has shown the address: the page says so, and
                // the window that asked for the device has done its work.
                if let Modal::VerifyAddress(m) = &self.modal {
                    self.verified
                        .insert(m.address().to_string(), m.device_name(fingerprint));
                }
                self.modal = Modal::None;
                Task::none()
            }
            Message::View(view::Message::ShowAddressQrCode(view::AddressQrSource::WithIndex(
                address,
                i,
            ))) => {
                // Specter DIY devices need the derivation index in the QR code.
                if let Some(qr) = ShowQrCodeModal::new(&address, Some(i)) {
                    self.modal = Modal::ShowQrCode(qr);
                }
                Task::none()
            }
            Message::View(view::Message::ShowQrOptSection(open)) => {
                if let Modal::VerifyAddress(m) = &mut self.modal {
                    m.set_qr_section_open(open);
                }
                Task::none()
            }
            _ => match &mut self.modal {
                Modal::VerifyAddress(m) => m.update(daemon, cache, message),
                _ => Task::none(),
            },
        }
    }

    fn reload(
        &mut self,
        daemon: Arc<dyn Daemon + Sync + Send>,
        wallet: Arc<Wallet>,
    ) -> Task<Message> {
        let data_dir = self.data_dir.clone();
        *self = Self::new(data_dir, wallet);
        Task::perform(
            async move {
                daemon
                    .list_revealed_addresses(false, true, PREV_ADDRESSES_PAGE_SIZE, None)
                    .await
                    .map_err(|e| e.into())
            },
            |res| Message::RevealedAddresses(res, None),
        )
    }
}

impl From<ReceivePanel> for Box<dyn State> {
    fn from(s: ReceivePanel) -> Box<dyn State> {
        Box::new(s)
    }
}

pub struct VerifyAddressModal {
    warning: Option<Error>,
    chosen_hws: HashSet<Fingerprint>,
    hws: HardwareWallets,
    address: Address,
    derivation_index: ChildNumber,
    /// Whether the "Other options" (specter DIY QR code) section is open.
    qr_section_open: bool,
    /// Talia: the device the client picked while none is plugged in, and
    /// what a device's check of this address prints (decided 2026-11-30).
    picked: crate::view::device::Picked,
    facts: liana_ui::component::device::Facts,
    /// The address as a code, for a Krux's camera.
    krux: crate::talia_krux::Krux,
    /// Talia: the client's own keys to check the address with, and the one
    /// picked (decided 2026-11-30): every key of the vault's spending path
    /// but 21st Capital's and one kept on this computer. With one key there
    /// is nothing to pick.
    keys: Vec<view::receive::KeyChoice>,
    key: Option<Fingerprint>,
    /// The devices kept for the keys: the vault's own, and what this
    /// computer's other vaults keep (`settings::key_devices_everywhere`).
    known: HashMap<Fingerprint, liana_ui::component::device::Model>,
    elsewhere: HashMap<Fingerprint, liana_ui::component::device::Model>,
    /// The key's device was found and asked to show the address: once per
    /// pick, so a refusal is not asked again by itself.
    started: bool,
    wallet: Arc<Wallet>,
    data_dir: LianaDirectory,
    network: Network,
}

impl VerifyAddressModal {
    pub fn new(
        data_dir: LianaDirectory,
        wallet: Arc<Wallet>,
        network: Network,
        address: Address,
        derivation_index: ChildNumber,
    ) -> Self {
        let elsewhere = crate::app::settings::key_devices_everywhere(&data_dir);
        let known = wallet.key_devices.clone();
        let ours = crate::app::talia_cosign::our_keys();
        let hot = wallet.signer.as_ref().map(|signer| signer.fingerprint());
        let policy = wallet.main_descriptor.policy();
        let signers =
            view::signers::Signers::new(policy.primary_path(), &HashSet::new(), ours.as_ref());
        let fingerprints: Vec<Fingerprint> = signers
            .keys
            .iter()
            .filter(|key| key.owner == view::signers::Owner::Client)
            .map(|key| key.fingerprint)
            .filter(|fingerprint| Some(*fingerprint) != hot)
            .collect();
        let mut modal = Self {
            warning: None,
            chosen_hws: HashSet::new(),
            hws: HardwareWallets::new(data_dir.clone(), network).with_wallet(wallet.clone()),
            picked: Default::default(),
            krux: crate::talia_krux::Krux::showing(&[address.to_string()]),
            facts: liana_ui::component::device::Facts {
                testnet: crate::view::device::testnet(network),
                address: Some(address.to_string()),
                keys: crate::view::device::register_facts(&wallet.main_descriptor, network).keys,
                ..Default::default()
            },
            address,
            derivation_index,
            qr_section_open: false,
            keys: Vec::new(),
            key: None,
            known,
            elsewhere,
            started: false,
            wallet,
            data_dir,
            network,
        };
        modal.keys = fingerprints
            .into_iter()
            .map(|fingerprint| view::receive::KeyChoice {
                fingerprint,
                name: modal
                    .wallet
                    .keys_aliases
                    .get(&fingerprint)
                    .filter(|alias| !alias.trim().is_empty())
                    .cloned()
                    .unwrap_or_else(|| crate::t!("keys-vault-key")),
                model: modal.recorded(fingerprint),
            })
            .collect();
        // One key: nothing to pick, straight to its device.
        if let [only] = modal.keys.as_slice() {
            let fingerprint = only.fingerprint;
            modal.choose(fingerprint);
        }
        modal
    }

    /// The device the vault keeps for this key, or the one this computer's
    /// other vaults keep for it.
    fn recorded(&self, fingerprint: Fingerprint) -> Option<liana_ui::component::device::Model> {
        view::signers::KeptDevices {
            known: &self.known,
            registered: &self.wallet.hardware_wallets,
        }
        .recorded(fingerprint)
        .or_else(|| self.elsewhere.get(&fingerprint).copied())
    }

    /// The key picked: its device's steps straight when its model is known,
    /// a Ledger's models when only the brand is, "Which device?" otherwise.
    fn choose(&mut self, fingerprint: Fingerprint) {
        use liana_ui::component::device::Model;
        self.key = Some(fingerprint);
        self.started = false;
        self.picked = match self.recorded(fingerprint) {
            Some(Model::Ledger) => crate::view::device::Picked {
                brand: Some(liana_ui::component::device::Brand::Ledger),
                ..Default::default()
            },
            model => crate::view::device::Picked::of(model),
        };
    }

    /// Talia: the answer to "Which device?" for the key picked is kept at
    /// once, as signing keeps it (decided 2026-11-30): asked once per key.
    fn keep_answer(
        &mut self,
        daemon: &Arc<dyn Daemon + Sync + Send>,
        model: liana_ui::component::device::Model,
    ) -> Task<Message> {
        let Some(fingerprint) = self.key else {
            return Task::none();
        };
        if self.known.get(&fingerprint) == Some(&model) {
            return Task::none();
        }
        self.known.insert(fingerprint, model);
        if let Some(choice) = self.keys.iter_mut().find(|k| k.fingerprint == fingerprint) {
            choice.model = Some(model);
        }
        Task::perform(
            crate::app::state::settings::wallet::remember_key_devices(
                self.data_dir.clone(),
                self.network,
                self.wallet.clone(),
                self.known.clone().into_iter().collect(),
                daemon.backend() == crate::daemon::DaemonBackend::RemoteBackend,
            ),
            Message::WalletUpdated,
        )
    }

    /// The key's device plugged in and ready, its model known: it is asked
    /// to show the address at once, as signing starts by itself.
    fn start(&mut self) -> Task<Message> {
        let Some(fingerprint) = self.key else {
            return Task::none();
        };
        if self.started || !self.chosen_hws.is_empty() || self.picked.model.is_none() {
            return Task::none();
        }
        let found = self.hws.list.iter().position(|hw| {
            matches!(hw, HardwareWallet::Supported { fingerprint: fg, registered, .. }
                if *fg == fingerprint && *registered != Some(false))
        });
        match found {
            Some(i) => {
                self.started = true;
                self.verify(i)
            }
            None => Task::none(),
        }
    }

    fn verify(&mut self, i: usize) -> Task<Message> {
        if let Some(HardwareWallet::Supported {
            device,
            fingerprint,
            ..
        }) = self.hws.list.get(i)
        {
            self.warning = None;
            self.chosen_hws.insert(*fingerprint);
            let fg = *fingerprint;
            Task::perform(
                verify_address(device.clone(), self.derivation_index),
                move |res| Message::Verified(fg, res),
            )
        } else {
            Task::none()
        }
    }

    /// The address this window shows on a device.
    pub fn address(&self) -> &Address {
        &self.address
    }

    pub fn set_qr_section_open(&mut self, open: bool) {
        self.qr_section_open = open;
    }

    /// What to call the connected device with this fingerprint: its maker's
    /// name, or "signing device" when it is no longer in the list.
    pub fn device_name(&self, fingerprint: Fingerprint) -> String {
        self.hws
            .list
            .iter()
            .find_map(|hw| match hw {
                HardwareWallet::Supported {
                    kind,
                    fingerprint: fg,
                    ..
                } if *fg == fingerprint => Some(device_name(kind)),
                _ => None,
            })
            .unwrap_or_else(|| crate::t!("receive-verified-generic-device"))
    }

    pub fn view(&self) -> Element<'_, view::Message> {
        view::receive::verify_address_modal(
            self.warning.as_ref(),
            &self.hws.list,
            &self.chosen_hws,
            &self.address,
            self.derivation_index,
            self.qr_section_open,
            self.picked,
            &self.facts,
            &self.krux,
            match self.key {
                None => view::receive::VerifyStep::Keys(&self.keys),
                Some(_) => view::receive::VerifyStep::Device {
                    back: self.keys.len() > 1,
                },
            },
        )
    }

    pub fn subscription(&self) -> Subscription<Message> {
        self.hws.refresh().map(Message::HardwareWallets)
    }

    pub fn update(
        &mut self,
        daemon: Arc<dyn Daemon + Sync + Send>,
        _cache: &Cache,
        message: Message,
    ) -> Task<Message> {
        match message {
            Message::HardwareWallets(msg) => match self.hws.update(msg) {
                Ok(cmd) => Task::batch([cmd.map(Message::HardwareWallets), self.start()]),
                Err(e) => {
                    self.warning = Some(e.into());
                    Task::none()
                }
            },
            Message::View(view::Message::Device(view::DeviceMessage::Key(fingerprint))) => {
                self.choose(fingerprint);
                self.start()
            }
            Message::View(view::Message::Device(view::DeviceMessage::Back)) => {
                if self.keys.len() > 1 {
                    self.key = None;
                    self.picked = Default::default();
                }
                Task::none()
            }
            Message::View(view::Message::Device(view::DeviceMessage::Guide(answer))) => {
                self.picked.update(answer);
                match answer {
                    crate::view::device::Message::Pick(model) => {
                        let keep = self.keep_answer(&daemon, model);
                        Task::batch([keep, self.start()])
                    }
                    _ => Task::none(),
                }
            }
            Message::Verified(fg, res) => {
                self.chosen_hws.remove(&fg);
                if let Err(e) = res {
                    self.warning = Some(e);
                }
                Task::none()
            }
            Message::View(view::Message::SelectHardwareWallet(i)) => self.verify(i),
            _ => Task::none(),
        }
    }
}

/// The QR code a Specter DIY reads to show an address: plain, without the
/// Talia mark, because a device's small camera reads only a small code.
pub struct ShowQrCodeModal {
    qr_code: qr_code::Data,
    address: String,
}

impl ShowQrCodeModal {
    pub fn new(address: &Address, index: Option<ChildNumber>) -> Option<Self> {
        let index = index.map(|i| format!("?index={i}")).unwrap_or_default();
        qr_code::Data::new(format!("bitcoin:{address}{index}"))
            .ok()
            .map(|qr_code| Self {
                qr_code,
                address: address.to_string(),
            })
    }

    pub fn view(&self) -> Element<'_, view::Message> {
        view::receive::qr_modal(&self.qr_code, &self.address)
    }
}

/// Modal for a freshly generated address. The user enters a label, then the address
/// is revealed and its label stored. The address is never shown before it is revealed;
/// once it is, the modal closes and the page shows it.
pub struct NewAddressModal {
    step: Step,
}

enum Step {
    /// Entering the label. No address is revealed or displayed at this step.
    Label { label: form::Value<String> },
    /// Revealing the address and storing its label.
    Processing { label: String },
}

impl NewAddressModal {
    fn new() -> Self {
        Self {
            step: Step::Label {
                label: form::Value {
                    value: String::new(),
                    warning: None,
                    valid: true,
                },
            },
        }
    }

    fn edit_label(&mut self, value: String) {
        if let Step::Label { label, .. } = &mut self.step {
            // Empty is valid (no warning); the Generate button is gated on non-empty
            // by the modal itself.
            label.valid = super::label::is_valid_label_value(&value);
            label.value = value;
        }
    }

    /// Move to the reveal step, returning the label to persist. None if not at the
    /// label step or the label is empty.
    fn start_reveal(&mut self) -> Option<String> {
        let Step::Label { label } = &self.step else {
            return None;
        };
        if label.value.is_empty() {
            return None;
        }
        let label = label.value.clone();
        self.step = Step::Processing {
            label: label.clone(),
        };
        Some(label)
    }

    /// Complete the reveal, returning the stored label. None if not awaiting a reveal.
    fn revealed(&mut self) -> Option<String> {
        if let Step::Processing { label } = &mut self.step {
            Some(std::mem::take(label))
        } else {
            None
        }
    }

    fn is_processing(&self) -> bool {
        matches!(self.step, Step::Processing { .. })
    }

    fn view(&self) -> Element<'_, view::Message> {
        match &self.step {
            Step::Label { label, .. } => view::receive::new_address_label_modal(label),
            Step::Processing { .. } => view::receive::new_address_processing_modal(),
        }
    }
}

pub(super) fn check_receive_address(
    wallet: &Wallet,
    address: &Address,
    index: ChildNumber,
    network: Network,
) -> Result<(), Error> {
    if wallet.is_receive_address(address, index, network) {
        Ok(())
    } else {
        Err(Error::Unexpected(format!(
            "Address {address} does not match the wallet descriptor at index {index}"
        )))
    }
}

async fn verify_address(
    hw: std::sync::Arc<dyn async_hwi::HWI + Send + Sync>,
    index: ChildNumber,
) -> Result<(), Error> {
    hw.display_address(&async_hwi::AddressScript::Miniscript {
        change: false,
        index: index.into(),
    })
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        app::{cache::Cache, view::Message as viewMessage, Message},
        daemon::{
            client::{Lianad, Request},
            model::*,
        },
        utils::{mock::Daemon, sandbox::Sandbox},
    };

    use liana::{descriptors::LianaDescriptor, miniscript::bitcoin::secp256k1};
    use serde_json::json;
    use std::{path::PathBuf, str::FromStr};

    const DESC: &str = "wsh(or_d(multi(2,[ffd63c8d/48'/1'/0'/2']tpubDExA3EC3iAsPxPhFn4j6gMiVup6V2eH3qKyk69RcTc9TTNRfFYVPad8bJD5FCHVQxyBT4izKsvr7Btd2R4xmQ1hZkvsqGBaeE82J71uTK4N/<0;1>/*,[de6eb005/48'/1'/0'/2']tpubDFGuYfS2JwiUSEXiQuNGdT3R7WTDhbaE6jbUhgYSSdhmfQcSx7ZntMPPv7nrkvAqjpj3jX9wbhSGMeKVao4qAzhbNyBi7iQmv5xxQk6H6jz/<0;1>/*),and_v(v:pkh([ffd63c8d/48'/1'/0'/2']tpubDExA3EC3iAsPxPhFn4j6gMiVup6V2eH3qKyk69RcTc9TTNRfFYVPad8bJD5FCHVQxyBT4izKsvr7Btd2R4xmQ1hZkvsqGBaeE82J71uTK4N/<2;3>/*),older(3))))#p9ax3xxp";

    #[tokio::test]
    async fn test_receive_panel() {
        let wallet = Arc::new(Wallet::new(LianaDescriptor::from_str(DESC).unwrap()));
        // The reveal returns the next receive address; derive the same one here to build
        // the getnewaddress mock response.
        let secp = secp256k1::Secp256k1::verification_only();
        let index = ChildNumber::from_normal_idx(1).unwrap();
        let addr = wallet
            .main_descriptor
            .receive_descriptor()
            .derive(index, &secp)
            .address(Network::Bitcoin);
        let daemon = Daemon::new(vec![
            (
                Some(
                    json!({"method": "listrevealedaddresses", "params": [false, true, 20, Option::<ChildNumber>::None]}),
                ),
                Ok(json!(ListRevealedAddressesResult {
                    addresses: vec![],
                    continue_from: None,
                })),
            ),
            (
                // getnewaddress: reveal first.
                Some(json!({"method": "getnewaddress", "params": Option::<Request>::None})),
                Ok(json!(GetAddressResult::new(addr.clone(), index))),
            ),
            // updatelabels: store the label on the revealed address.
            (None, Ok(json!(null))),
        ]);
        let sandbox: Sandbox<ReceivePanel> = Sandbox::new(ReceivePanel::new(
            LianaDirectory::new(PathBuf::new()),
            wallet.clone(),
        ));
        let client = Arc::new(Lianad::new(daemon.run()));
        let cache = Cache::default();
        let sandbox = sandbox.load(client.clone(), &cache, wallet).await;
        let sandbox = sandbox
            .update(
                client.clone(),
                &cache,
                Message::View(viewMessage::NextReceiveAddress),
            )
            .await;

        // Generating opens the modal at the mandatory-label step, without revealing or
        // displaying any address.
        assert!(matches!(
            &sandbox.state().modal,
            Modal::NewAddress(m) if matches!(&m.step, Step::Label { .. })
        ));

        // Enter a label, then confirm: the address is revealed, then its label stored.
        let sandbox = sandbox
            .update(
                client.clone(),
                &cache,
                Message::View(viewMessage::NewAddress(
                    view::NewAddressMessage::LabelEdited("test".to_string()),
                )),
            )
            .await;
        let sandbox = sandbox
            .update(
                client,
                &cache,
                Message::View(viewMessage::NewAddress(view::NewAddressMessage::Confirm)),
            )
            .await;

        // After the reveal, the address is recorded with its label, the
        // window closes and the page shows the address with its QR code.
        let panel = sandbox.state();
        assert_eq!(panel.prev_addresses.list, vec![addr.clone()]);
        assert_eq!(
            panel.prev_addresses.labels.get(&addr.to_string()),
            Some(&"test".to_string())
        );
        assert!(matches!(&panel.modal, Modal::None));
        assert_eq!(panel.hero_position(), Some(0));
        assert_eq!(panel.hero_qr.as_ref().map(|(a, _)| a), Some(&addr));
    }

    #[test]
    fn the_page_shows_the_newest_address_unless_another_is_picked() {
        let idx = |i: u32| ChildNumber::from_normal_idx(i).unwrap();
        let indexes = [idx(7), idx(5), idx(2)];
        assert_eq!(hero_position(&[], None), None);
        assert_eq!(hero_position(&[], Some(idx(5))), None);
        assert_eq!(hero_position(&indexes, None), Some(0));
        assert_eq!(hero_position(&indexes, Some(idx(5))), Some(1));
        // A picked address that has left the list (it was paid) gives way
        // to the newest.
        assert_eq!(hero_position(&indexes, Some(idx(4))), Some(0));
    }

    #[tokio::test]
    async fn picking_an_earlier_address_shows_it_and_a_new_one_takes_over() {
        let wallet = Arc::new(Wallet::new(LianaDescriptor::from_str(DESC).unwrap()));
        let secp = secp256k1::Secp256k1::verification_only();
        let derive = |i: u32| {
            wallet
                .main_descriptor
                .receive_descriptor()
                .derive(ChildNumber::from_normal_idx(i).unwrap(), &secp)
                .address(Network::Bitcoin)
        };
        let entry = |index: u32| ListRevealedAddressesEntry {
            index: ChildNumber::from_normal_idx(index).unwrap(),
            address: derive(index),
            label: None,
            used_count: 0,
        };
        let daemon = Daemon::new(vec![
            (
                Some(
                    json!({"method": "listrevealedaddresses", "params": [false, true, 20, Option::<ChildNumber>::None]}),
                ),
                Ok(json!(ListRevealedAddressesResult {
                    addresses: vec![entry(3), entry(2), entry(0)],
                    continue_from: None,
                })),
            ),
            (
                Some(json!({"method": "getnewaddress", "params": Option::<Request>::None})),
                Ok(json!(GetAddressResult::new(
                    derive(4),
                    ChildNumber::from_normal_idx(4).unwrap()
                ))),
            ),
            (None, Ok(json!(null))),
        ]);
        let sandbox: Sandbox<ReceivePanel> = Sandbox::new(ReceivePanel::new(
            LianaDirectory::new(PathBuf::new()),
            wallet.clone(),
        ));
        let client = Arc::new(Lianad::new(daemon.run()));
        let cache = Cache::default();
        let sandbox = sandbox.load(client.clone(), &cache, wallet.clone()).await;

        // The newest waiting address is shown; index 0 was never asked for.
        let panel = sandbox.state();
        assert_eq!(panel.prev_addresses.list, vec![derive(3), derive(2)]);
        assert_eq!(panel.hero_qr.as_ref().map(|(a, _)| a), Some(&derive(3)));

        let sandbox = sandbox
            .update(
                client.clone(),
                &cache,
                Message::View(viewMessage::Addresses(view::AddressesMessage::Open(
                    ChildNumber::from_normal_idx(2).unwrap(),
                ))),
            )
            .await;
        let panel = sandbox.state();
        assert_eq!(panel.hero_position(), Some(1));
        assert_eq!(panel.hero_qr.as_ref().map(|(a, _)| a), Some(&derive(2)));

        // "Verify on signing device" opens the window for the shown address.
        let sandbox = sandbox
            .update(
                client.clone(),
                &cache,
                Message::View(viewMessage::Addresses(view::AddressesMessage::Verify)),
            )
            .await;
        assert!(matches!(
            &sandbox.state().modal,
            Modal::VerifyAddress(m) if m.address() == &derive(2)
        ));
        // The device has shown it: the window closes and the page remembers.
        let fingerprint = Fingerprint::from_str("ffd63c8d").unwrap();
        let sandbox = sandbox
            .update(
                client.clone(),
                &cache,
                Message::Verified(fingerprint, Ok(())),
            )
            .await;
        let panel = sandbox.state();
        assert!(matches!(&panel.modal, Modal::None));
        assert!(panel.verified.contains_key(&derive(2).to_string()));
        assert!(!panel.verified.contains_key(&derive(3).to_string()));

        // A new address becomes the one the page shows.
        let mut sandbox = sandbox;
        for message in [
            viewMessage::NextReceiveAddress,
            viewMessage::NewAddress(view::NewAddressMessage::LabelEdited("rent".to_string())),
            viewMessage::NewAddress(view::NewAddressMessage::Confirm),
        ] {
            sandbox = sandbox
                .update(client.clone(), &cache, Message::View(message))
                .await;
        }
        let panel = sandbox.state();
        assert_eq!(panel.hero_position(), Some(0));
        assert_eq!(panel.hero_qr.as_ref().map(|(a, _)| a), Some(&derive(4)));
    }

    #[tokio::test]
    async fn rejects_new_address_not_derived_at_its_index() {
        let wallet = Arc::new(Wallet::new(LianaDescriptor::from_str(DESC).unwrap()));
        let secp = secp256k1::Secp256k1::verification_only();
        // The daemon claims index 1 but returns the index 2 address.
        let addr = wallet
            .main_descriptor
            .receive_descriptor()
            .derive(ChildNumber::from_normal_idx(2).unwrap(), &secp)
            .address(Network::Bitcoin);
        let daemon = Daemon::new(vec![
            (
                Some(
                    json!({"method": "listrevealedaddresses", "params": [false, true, 20, Option::<ChildNumber>::None]}),
                ),
                Ok(json!(ListRevealedAddressesResult {
                    addresses: vec![],
                    continue_from: None,
                })),
            ),
            (
                Some(json!({"method": "getnewaddress", "params": Option::<Request>::None})),
                Ok(json!(GetAddressResult::new(
                    addr.clone(),
                    ChildNumber::from_normal_idx(1).unwrap(),
                ))),
            ),
        ]);
        let sandbox: Sandbox<ReceivePanel> = Sandbox::new(ReceivePanel::new(
            LianaDirectory::new(PathBuf::new()),
            wallet.clone(),
        ));
        let client = Arc::new(Lianad::new(daemon.run()));
        let cache = Cache::default();
        let sandbox = sandbox.load(client.clone(), &cache, wallet).await;
        let sandbox = sandbox
            .update(
                client.clone(),
                &cache,
                Message::View(viewMessage::NextReceiveAddress),
            )
            .await;
        let sandbox = sandbox
            .update(
                client.clone(),
                &cache,
                Message::View(viewMessage::NewAddress(
                    view::NewAddressMessage::LabelEdited("test".to_string()),
                )),
            )
            .await;
        let sandbox = sandbox
            .update(
                client,
                &cache,
                Message::View(viewMessage::NewAddress(view::NewAddressMessage::Confirm)),
            )
            .await;

        let panel = sandbox.state();
        assert!(panel.prev_addresses.list.is_empty());
        assert!(matches!(panel.modal, Modal::None));
        assert_eq!(
            panel.warning.as_ref().map(|e| e.to_string()),
            Some(format!(
                "Unexpected error: Address {addr} does not match the wallet descriptor at index 1"
            ))
        );
    }

    #[tokio::test]
    async fn rejects_revealed_addresses_not_derived_at_their_index() {
        let wallet = Arc::new(Wallet::new(LianaDescriptor::from_str(DESC).unwrap()));
        let secp = secp256k1::Secp256k1::verification_only();
        let derive = |i: u32| {
            wallet
                .main_descriptor
                .receive_descriptor()
                .derive(ChildNumber::from_normal_idx(i).unwrap(), &secp)
                .address(Network::Bitcoin)
        };
        let entry = |index: u32, address| ListRevealedAddressesEntry {
            index: ChildNumber::from_normal_idx(index).unwrap(),
            address,
            label: None,
            used_count: 0,
        };
        // Index 1 is genuine, index 2 carries the index 3 address.
        let daemon = Daemon::new(vec![(
            Some(
                json!({"method": "listrevealedaddresses", "params": [false, true, 20, Option::<ChildNumber>::None]}),
            ),
            Ok(json!(ListRevealedAddressesResult {
                addresses: vec![entry(2, derive(3)), entry(1, derive(1))],
                continue_from: None,
            })),
        )]);
        let sandbox: Sandbox<ReceivePanel> = Sandbox::new(ReceivePanel::new(
            LianaDirectory::new(PathBuf::new()),
            wallet.clone(),
        ));
        let client = Arc::new(Lianad::new(daemon.run()));
        let cache = Cache::default();
        let sandbox = sandbox.load(client, &cache, wallet.clone()).await;

        let panel = sandbox.state();
        assert!(panel.prev_addresses.list.is_empty());
        assert_eq!(
            panel.warning.as_ref().map(|e| e.to_string()),
            Some(format!(
                "Unexpected error: Address {} does not match the wallet descriptor at index 2",
                derive(3)
            ))
        );
    }

    /// The address check starts from the client's keys (decided
    /// 2026-11-30): several keys are listed, one key goes straight to its
    /// device, a known model skips "Which device?", a Ledger known by its
    /// brand alone asks only its model.
    #[test]
    fn the_address_check_starts_from_the_keys() {
        use liana_ui::component::device::{Brand, Model};
        let root = std::env::temp_dir().join(format!("talia-verify-keys-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let datadir = LianaDirectory::new(root.clone());
        let secp = secp256k1::Secp256k1::verification_only();
        let descriptor = LianaDescriptor::from_str(DESC).unwrap();
        let index = ChildNumber::from_normal_idx(1).unwrap();
        let address = descriptor
            .receive_descriptor()
            .derive(index, &secp)
            .address(Network::Signet);
        let first = Fingerprint::from_str("ffd63c8d").unwrap();
        let second = Fingerprint::from_str("de6eb005").unwrap();
        let modal = |devices: HashMap<Fingerprint, Model>| {
            let wallet = Arc::new(Wallet::new(descriptor.clone()).with_key_devices(devices));
            VerifyAddressModal::new(
                datadir.clone(),
                wallet,
                Network::Signet,
                address.clone(),
                index,
            )
        };

        // Two keys: the list, with each device the vault keeps.
        let both = modal(HashMap::from([(first, Model::LedgerFlex)]));
        assert_eq!(both.key, None);
        let listed: Vec<_> = both.keys.iter().map(|k| (k.fingerprint, k.model)).collect();
        assert_eq!(listed, [(first, Some(Model::LedgerFlex)), (second, None)]);

        // A key whose model is known: its device's steps, no question.
        let mut picked = both;
        picked.choose(first);
        assert_eq!(picked.picked.model, Some(Model::LedgerFlex));
        // A key whose device is not known: "Which device?".
        picked.choose(second);
        assert_eq!(picked.picked, crate::view::device::Picked::default());
        // A Ledger known by its brand alone: its models.
        let mut ledger = modal(HashMap::from([(second, Model::Ledger)]));
        ledger.choose(second);
        assert_eq!(ledger.picked.model, None);
        assert_eq!(ledger.picked.brand, Some(Brand::Ledger));
        let _ = std::fs::remove_dir_all(&root);
    }
}
