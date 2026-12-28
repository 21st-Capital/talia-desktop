//! Talia: Receive in the iPhone app's shape (decided 2026-11-30). The page
//! shows one address: its QR code on a white tile, the address in large
//! mono groups, its note, and "Verify on signing device". It is the newest
//! address still waiting for coins, or the one picked from the list of the
//! others under it (decided 2026-12-28: no Addresses page beside it).
//!
//! What Liana's Receive did stays: a new address asks for its note first and
//! is only then revealed, every address is checked against the vault's
//! descriptor before it is shown, and a signing device can display it.
//!
//! Talia: no used address (decided 2026-12-07, app/used_addresses). The page
//! offers only addresses no coin has paid, checks the daemon's count itself,
//! asks for the list again whenever the cache changes, and shows no address
//! until the vault is checked (synced, its node reachable).
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use iced::{widget::qr_code, Subscription, Task};
use liana::miniscript::bitcoin::{
    bip32::{ChildNumber, Fingerprint},
    Address, Network,
};
use liana_ui::{
    component::{form, qr},
    widget::modal,
    widget::*,
};

use crate::daemon::model::{LabelsLoader, ListRevealedAddressesEntry};
use crate::dir::LianaDirectory;
use crate::{
    app::{
        cache::Cache,
        error::Error,
        menu::Menu,
        message::Message,
        state::{label::LabelsEdited, State},
        used_addresses::{vault_checked, ListGate, UnusedAddress},
        view,
        wallet::Wallet,
    },
    hw::{HardwareWallet, HardwareWallets},
};

use crate::daemon::{
    model::{Coin, LabelItem, Labelled},
    Daemon,
};

/// How many addresses one request asks for. Liana Connect refuses more than
/// 50 (422, seen 2026-12-28).
const PREV_ADDRESSES_PAGE_SIZE: usize = 20;

/// A signing device's name as its maker writes it.
pub fn device_name(kind: &async_hwi::DeviceKind) -> String {
    use async_hwi::DeviceKind;
    match kind {
        DeviceKind::BitBox02 => "BitBox02",
        DeviceKind::Coldcard => "Coldcard",
        DeviceKind::Specter | DeviceKind::SpecterSimulator => "Specter",
        DeviceKind::Ledger | DeviceKind::LedgerSimulator => "Ledger",
        DeviceKind::Jade => "Jade",
    }
    .to_string()
}

/// The QR code of the address: what a phone's camera opens as a payment to
/// it.
pub fn address_qr(address: &Address) -> Option<qr_code::Data> {
    qr::branded_data(format!("bitcoin:{address}"))
}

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
    /// The addresses still waiting for coins, newest first: none that the
    /// daemon counted a coin on or the cache holds one on.
    prev_addresses: Addresses,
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
    /// Talia: whether the list may be shown (decided 2026-12-07).
    gate: ListGate,
    /// The warning is the list's: the next list that arrives clears it.
    warning_is_the_lists: bool,
}

impl ReceivePanel {
    pub fn new(data_dir: LianaDirectory, wallet: Arc<Wallet>) -> Self {
        Self {
            data_dir,
            wallet,
            prev_addresses: Addresses::default(),
            selected: None,
            hero_qr: None,
            verified: HashMap::new(),
            labels_edited: LabelsEdited::default(),
            modal: Modal::None,
            warning: None,
            gate: ListGate::default(),
            warning_is_the_lists: false,
        }
    }

    /// Talia: whether the page shows addresses at all (decided 2026-12-07):
    /// a list asked for while the vault was checked, and still is.
    fn shows_addresses(&self, cache: &Cache) -> bool {
        self.gate.showable() && cache.node_unreachable().is_none()
    }

    /// Ask the daemon for the addresses still waiting for coins.
    fn ask_list(&mut self, daemon: Arc<dyn Daemon + Sync + Send>) -> Task<Message> {
        let number = self.gate.ask();
        Task::perform(
            async move {
                daemon
                    .list_revealed_addresses(false, true, PREV_ADDRESSES_PAGE_SIZE, None)
                    .await
                    .map_err(|e| e.into())
            },
            move |res| Message::RevealedAddresses(res, number),
        )
    }

    /// The list the daemon gave in place of the one shown, without any
    /// address a coin has paid: the daemon's count is checked here too, as
    /// a remote backend may ignore `exclude_used`, and so are the coins in
    /// the cache.
    fn take_list(&mut self, entries: Vec<ListRevealedAddressesEntry>, coins: &[Coin]) {
        let paid: HashSet<&Address> = coins.iter().map(|coin| &coin.address).collect();
        self.prev_addresses = Addresses::default();
        for entry in entries {
            // A new wallet always has index 0 "revealed", but we ignore it as
            // it was not generated by the user.
            if entry.index == 0.into() || entry.used_count > 0 || paid.contains(&entry.address) {
                continue;
            }
            if let Some(label) = entry.label {
                self.prev_addresses
                    .labels
                    .insert(LabelItem::from(entry.address.clone()).to_string(), label);
            }
            self.prev_addresses.list.push(entry.address);
            self.prev_addresses.derivation_indexes.push(entry.index);
        }
        self.refresh_hero();
        self.close_windows_of_unlisted();
    }

    /// Talia: a signing device's window, or a Specter's code, for an address
    /// that has left the list closes: it was paid (decided 2026-12-07).
    fn close_windows_of_unlisted(&mut self) {
        let listed = |address: &Address| self.prev_addresses.list.contains(address);
        let open = match &self.modal {
            Modal::VerifyAddress(m) => listed(m.address()),
            Modal::ShowQrCode(m) => listed(m.address()),
            _ => true,
        };
        if !open {
            self.modal = Modal::None;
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

    /// Talia: an address paid while the page is open leaves the list at
    /// once, and the page shows the next one still waiting for coins
    /// (decided 2026-12-01). The cache holds unspent coins only, so the list
    /// is asked for again too (decided 2026-12-07): a coin received and spent
    /// between two looks is in the daemon's count.
    fn drop_paid(&mut self, coins: &[Coin]) {
        let paid: HashSet<&Address> = coins.iter().map(|coin| &coin.address).collect();
        let waiting: Vec<bool> = self
            .prev_addresses
            .list
            .iter()
            .map(|address| !paid.contains(address))
            .collect();
        if waiting.iter().all(|w| *w) {
            return;
        }
        let mut list = waiting.iter();
        self.prev_addresses
            .list
            .retain(|_| list.next().copied().unwrap_or(true));
        let mut indexes = waiting.iter();
        self.prev_addresses
            .derivation_indexes
            .retain(|_| indexes.next().copied().unwrap_or(true));
        self.refresh_hero();
        self.close_windows_of_unlisted();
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
        let page = if self.shows_addresses(cache) {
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
            view::receive::receive(
                hero,
                &self.prev_addresses.list,
                &self.prev_addresses.derivation_indexes,
                &self.prev_addresses.labels,
            )
        } else {
            view::receive::checking()
        };
        let content = view::dashboard(&Menu::Receive, cache, self.warning.as_ref(), page);

        match &self.modal {
            Modal::VerifyAddress(m) => modal::Modal::new(content, m.view())
                // Talia: beside "Rename this key?", a click keeps the name
                // (decided 2026-12-01).
                .on_blur(Some(if m.renaming() {
                    view::Message::Device(view::DeviceMessage::KeepName)
                } else {
                    view::Message::Close
                }))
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
                let mut task = Task::none();
                match res {
                    Ok((address, index, saved)) => {
                        self.warning = note_not_saved(saved);
                        self.warning_is_the_lists = false;
                        if let Modal::NewAddress(m) = &mut self.modal {
                            if let Some(label) = m.revealed() {
                                let key = LabelItem::Address(address.clone()).to_string();
                                self.prev_addresses.list.insert(0, address);
                                self.prev_addresses.derivation_indexes.insert(0, index);
                                if saved {
                                    self.prev_addresses.labels.insert(key, label);
                                }
                                self.selected = None;
                                self.refresh_hero();
                                // A list asked for before the reveal would
                                // leave the new address out: asked again.
                                task = self.ask_list(daemon);
                            }
                        }
                    }
                    Err(e) => {
                        self.warning = Some(e);
                        self.warning_is_the_lists = false;
                    }
                }
                self.modal = Modal::None;
                task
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
                    match label {
                        Some(label) => reveal_new_address(
                            daemon.clone(),
                            self.wallet.clone(),
                            cache.network,
                            label,
                        ),
                        None => Task::none(),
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
            Message::UpdatePanelCache(is_current) => {
                self.gate
                    .cache_updated(vault_checked(cache, daemon.backend()));
                self.drop_paid(cache.coins());
                if is_current {
                    self.ask_list(daemon)
                } else {
                    Task::none()
                }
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
                        // Talia: only an address the page shows, and no coin
                        // has paid (decided 2026-12-07). The list holds none
                        // the daemon counted a coin on.
                        let unused = self
                            .hero_position()
                            .filter(|_| self.shows_addresses(cache))
                            .and_then(|i| {
                                UnusedAddress::check(
                                    self.prev_addresses.list[i].clone(),
                                    self.prev_addresses.derivation_indexes[i],
                                    0,
                                    cache.coins(),
                                )
                            });
                        if let Some(unused) = unused {
                            self.modal = Modal::VerifyAddress(VerifyAddressModal::new(
                                self.data_dir.clone(),
                                self.wallet.clone(),
                                cache.network,
                                unused,
                            ));
                        }
                    }
                }
                Task::none()
            }
            Message::View(view::Message::NextReceiveAddress) => {
                // Talia: not while the vault is being checked (decided
                // 2026-12-07): the next address may have been paid already.
                if self.shows_addresses(cache) {
                    self.modal = Modal::NewAddress(NewAddressModal::new());
                }
                Task::none()
            }
            Message::RevealedAddresses(res, number) => {
                let checked = vault_checked(cache, daemon.backend());
                match res {
                    Ok(revealed) => {
                        if !self.gate.answered(number, checked) {
                            return Task::none();
                        }
                        if self.warning_is_the_lists {
                            self.warning = None;
                            self.warning_is_the_lists = false;
                        }
                        // Nothing is listed unless every address is the
                        // vault's own at the index the daemon names.
                        if let Err(e) = revealed.addresses.iter().try_for_each(|entry| {
                            check_receive_address(
                                &self.wallet,
                                &entry.address,
                                entry.index,
                                cache.network,
                            )
                        }) {
                            self.gate.failed(number);
                            self.take_list(Vec::new(), cache.coins());
                            self.warning = Some(e);
                            self.warning_is_the_lists = true;
                            return Task::none();
                        }
                        self.take_list(revealed.addresses, cache.coins());
                    }
                    Err(e) => {
                        if self.gate.failed(number) {
                            self.warning = Some(e);
                            self.warning_is_the_lists = true;
                        }
                    }
                };
                Task::none()
            }
            Message::Verified(fingerprint, address, Ok(())) => {
                // The device has shown the address: the window does its own
                // last work first (a Coldcard's confirmed name is kept), then
                // the page says so and the window closes. Talia: an answer
                // about another address than the window's is a late one from
                // an earlier window, and changes nothing (decided 2026-12-01).
                let Modal::VerifyAddress(m) = &mut self.modal else {
                    return Task::none();
                };
                if m.address() != &address {
                    return Task::none();
                }
                let kept = m.update(
                    daemon,
                    cache,
                    Message::Verified(fingerprint, address.clone(), Ok(())),
                );
                self.verified
                    .insert(address.to_string(), m.device_name(fingerprint));
                self.modal = Modal::None;
                kept
            }
            Message::View(view::Message::ShowAddressQrCode(view::AddressQrSource::WithIndex(
                address,
                i,
            ))) => {
                // Specter DIY devices need the derivation index in the QR code.
                // Talia: only the open window's address, which no coin has
                // paid (decided 2026-12-07).
                let window = match &self.modal {
                    Modal::VerifyAddress(m) => m.unpaid(cache.coins()),
                    _ => None,
                };
                if let Some(qr) = ShowQrCodeModal::for_window(window, &address, i) {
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
        let gate = self.gate.reopened();
        *self = Self::new(data_dir, wallet);
        self.gate = gate;
        self.ask_list(daemon)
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
    /// Talia: the window exists for an address no coin has paid only
    /// (decided 2026-12-07).
    unused: UnusedAddress,
    address: Address,
    derivation_index: ChildNumber,
    /// Talia: a coin arrived on the address while the window was open: no
    /// device is asked to show it any more (decided 2026-12-07).
    paid: bool,
    /// Whether the "Other options" (specter DIY QR code) section is open.
    qr_section_open: bool,
    /// Talia: what a device's check of this address prints (decided
    /// 2026-11-30).
    facts: liana_ui::component::device::Facts,
    /// The address as a code, for a Krux's camera.
    krux: crate::talia_krux::Krux,
    /// Talia: the client's keys first, then the picked key's device
    /// (decided 2026-11-30, app/state/key_pick).
    pick: super::key_pick::KeyPick,
    /// The key's device was found and asked to show the address: once per
    /// pick, so a refusal is not asked again by itself.
    started: bool,
    /// Talia: the key whose device is registering the vault on its way to
    /// showing the address, and the keys already asked to (decided
    /// 2026-11-30): a device shows a vault's address only once it holds
    /// the vault.
    registering: Option<Fingerprint>,
    asked_to_register: HashSet<Fingerprint>,
    /// Talia: a Coldcard that was just sent the vault, and when: it is asked
    /// for the address again until the client has confirmed the vault on it
    /// (decided 2026-12-01).
    confirming: Option<crate::hw::Confirming>,
    wallet: Arc<Wallet>,
    data_dir: LianaDirectory,
    network: Network,
}

impl VerifyAddressModal {
    /// The window that asks a signing device to show `unused`, by cable or,
    /// for a Krux, by QR code.
    pub fn new(
        data_dir: LianaDirectory,
        wallet: Arc<Wallet>,
        network: Network,
        unused: UnusedAddress,
    ) -> Self {
        let address = unused.address().clone();
        let derivation_index = unused.index();
        let pick = super::key_pick::KeyPick::new(wallet.clone(), data_dir.clone(), network);
        Self {
            unused,
            paid: false,
            warning: None,
            chosen_hws: HashSet::new(),
            hws: HardwareWallets::new(data_dir.clone(), network).with_wallet(wallet.clone()),
            krux: crate::talia_krux::Krux::showing(&[address.to_string()]),
            facts: crate::view::device::about_vault(
                liana_ui::component::device::Facts {
                    testnet: crate::view::device::testnet(network),
                    address: Some(address.to_string()),
                    index: Some(u32::from(derivation_index)),
                    ..Default::default()
                },
                &wallet.main_descriptor,
                &wallet.registration_name(),
            ),
            address,
            derivation_index,
            qr_section_open: false,
            pick,
            started: false,
            registering: None,
            asked_to_register: HashSet::new(),
            confirming: None,
            wallet,
            data_dir,
            network,
        }
    }

    /// The key's device plugged in and ready, its model known: it is asked
    /// to show the address at once, as signing starts by itself.
    /// A device that does not hold the vault yet registers it first.
    fn start(&mut self, daemon: &Arc<dyn Daemon + Sync + Send>) -> Task<Message> {
        if self.started
            || !self.chosen_hws.is_empty()
            || self.registering.is_some()
            || self.pick.rename.is_some()
        {
            return Task::none();
        }
        let found = self.pick.ready_device(&self.hws.list, |hw| {
            matches!(hw, HardwareWallet::Supported { registered, .. } if *registered != Some(false))
        });
        if let Some(i) = found {
            self.started = true;
            return self.verify(i);
        }
        let asked = &self.asked_to_register;
        let unregistered = self.pick.ready_device(&self.hws.list, |hw| {
            matches!(
                hw,
                HardwareWallet::Supported {
                    registered: Some(false),
                    ..
                }
            ) && hw.fingerprint().is_some_and(|fp| !asked.contains(&fp))
        });
        match unregistered {
            Some(i) => self.register_first(i, daemon),
            None => Task::none(),
        }
    }

    /// The device at the index to register the vault on, when `error` is
    /// its "this vault is not on me" and it was not asked before.
    fn register_on_refusal(&self, fingerprint: Fingerprint, error: &Error) -> Option<usize> {
        let Error::HardwareWallet(e) = error else {
            return None;
        };
        if !crate::hw::holds_no_vault(e) || self.asked_to_register.contains(&fingerprint) {
            return None;
        }
        self.hws.list.iter().position(|hw| {
            matches!(hw, HardwareWallet::Supported { fingerprint: f, .. } if *f == fingerprint)
        })
    }

    fn register_first(
        &mut self,
        i: usize,
        daemon: &Arc<dyn Daemon + Sync + Send>,
    ) -> Task<Message> {
        let Some(HardwareWallet::Supported {
            fingerprint,
            device,
            ..
        }) = self.hws.list.get(i)
        else {
            return Task::none();
        };
        let fingerprint = *fingerprint;
        self.registering = Some(fingerprint);
        self.asked_to_register.insert(fingerprint);
        self.warning = None;
        Task::perform(
            crate::app::state::settings::wallet::register_wallet(
                self.data_dir.clone(),
                self.network,
                device.clone(),
                fingerprint,
                self.wallet.clone(),
                daemon.clone(),
                self.hws.coldcard_vaults(fingerprint),
                self.hws.jade_names(fingerprint),
            ),
            move |res| Message::RegisteredFirst(fingerprint, res),
        )
    }

    /// Talia: the name a Coldcard that was confirming the vault holds it
    /// under, kept once it showed the address (decided 2026-12-01).
    fn keep_confirmed_name(
        &self,
        fingerprint: Fingerprint,
        daemon: &Arc<dyn Daemon + Sync + Send>,
    ) -> Task<Message> {
        if self
            .confirming
            .is_none_or(|confirming| confirming.fingerprint != fingerprint)
        {
            return Task::none();
        }
        let Some(device) = self.hws.list.iter().find_map(|hw| match hw {
            HardwareWallet::Supported {
                fingerprint: f,
                device,
                ..
            } if *f == fingerprint => Some(device.clone()),
            _ => None,
        }) else {
            return Task::none();
        };
        Task::perform(
            crate::app::state::settings::wallet::keep_confirmed_name(
                self.data_dir.clone(),
                self.network,
                device,
                fingerprint,
                self.wallet.clone(),
                daemon.backend() == crate::daemon::DaemonBackend::RemoteBackend,
                self.hws.coldcard_vaults(fingerprint),
            ),
            Message::WalletUpdated,
        )
    }

    fn verify(&mut self, i: usize) -> Task<Message> {
        if self.paid {
            return Task::none();
        }
        if let Some(HardwareWallet::Supported {
            device,
            fingerprint,
            ..
        }) = self.hws.list.get(i)
        {
            self.warning = None;
            self.chosen_hws.insert(*fingerprint);
            let fg = *fingerprint;
            let address = self.address.clone();
            Task::perform(
                verify_address(device.clone(), self.derivation_index),
                move |res| Message::Verified(fg, address, res),
            )
        } else {
            Task::none()
        }
    }

    /// The address this window shows on a device.
    pub fn address(&self) -> &Address {
        &self.address
    }

    /// The address the window was opened for, unless a coin has paid it
    /// since: the only one a Specter's code is made for.
    pub fn unpaid(&self, coins: &[Coin]) -> Option<&UnusedAddress> {
        (!self.paid && !coins.iter().any(|coin| coin.address == self.address))
            .then_some(&self.unused)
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

    /// Talia: "Rename this key?" is open (decided 2026-12-01): a click
    /// beside it keeps the name, as its neutral button does.
    pub fn renaming(&self) -> bool {
        self.pick.rename.is_some()
    }

    pub fn view(&self) -> Element<'_, view::Message> {
        // Talia: a paid address is never drawn for a device's camera
        // (decided 2026-12-07).
        if self.paid {
            return view::receive::address_used_dialog();
        }
        if let Some(rename) = &self.pick.rename {
            return view::rename_key::rename_key_dialog(&rename.label, rename.saving);
        }
        view::receive::verify_address_modal(
            self.warning.as_ref(),
            &self.hws.list,
            &self.chosen_hws,
            &self.address,
            self.derivation_index,
            self.qr_section_open,
            self.pick.picked,
            &self.facts,
            &self.krux,
            self.pick.step(),
            self.registering
                .or(self.confirming.map(|confirming| confirming.fingerprint)),
        )
    }

    pub fn subscription(&self) -> Subscription<Message> {
        self.hws.refresh().map(Message::HardwareWallets)
    }

    pub fn update(
        &mut self,
        daemon: Arc<dyn Daemon + Sync + Send>,
        cache: &Cache,
        message: Message,
    ) -> Task<Message> {
        // Talia: a coin on the address since the window opened: the window
        // says so and asks no device (decided 2026-12-07). The page closes
        // it too once the address leaves its list.
        if self.paid
            || cache
                .coins()
                .iter()
                .any(|coin| coin.address == self.address)
        {
            self.paid = true;
            return Task::none();
        }
        match message {
            Message::HardwareWallets(msg) => match self.hws.update(msg) {
                Ok(cmd) => Task::batch([cmd.map(Message::HardwareWallets), self.start(&daemon)]),
                Err(e) => {
                    self.warning = Some(e.into());
                    Task::none()
                }
            },
            Message::View(view::Message::Device(view::DeviceMessage::Key(fingerprint))) => {
                // Talia: the client's own choice asks its device to register
                // the vault again, if it still needs to (decided 2026-12-01).
                self.asked_to_register.remove(&fingerprint);
                self.warning = None;
                self.pick.choose(fingerprint);
                // Talia: not while that key's device still shows the address
                // it was asked for (decided 2026-12-01): it was asked again
                // by the next poll once the client confirmed it.
                if !self.chosen_hws.contains(&fingerprint) {
                    self.started = false;
                }
                self.start(&daemon)
            }
            Message::View(view::Message::Device(view::DeviceMessage::Back)) => {
                self.pick.back();
                Task::none()
            }
            Message::View(view::Message::Device(view::DeviceMessage::Guide(answer))) => {
                let keep = self.pick.answer(answer).unwrap_or(Task::none());
                if self.chosen_hws.is_empty() {
                    self.started = false;
                }
                Task::batch([keep, self.start(&daemon)])
            }
            Message::View(view::Message::Device(ref message))
                if crate::app::state::rename_key::is_dialogs(message) =>
            {
                let task = self
                    .pick
                    .rename_answer(message, &daemon)
                    .unwrap_or(Task::none());
                Task::batch([task, self.start(&daemon)])
            }
            Message::KeyRenamed(fingerprint, res) => {
                if let Ok(label) = &res {
                    self.wallet =
                        crate::app::state::rename_key::renamed(&self.wallet, fingerprint, label);
                    self.hws.set_alias(fingerprint, label.clone());
                }
                if let Some(e) = self.pick.renamed(fingerprint, res) {
                    self.warning = Some(e);
                }
                self.start(&daemon)
            }
            // The vault is on the device now: the devices are read again
            // with it (a Ledger's token), and the address is asked for.
            Message::RegisteredFirst(fingerprint, res) => {
                self.registering = None;
                match res {
                    Ok(wallet) => {
                        // A Coldcard holds the vault only once the client
                        // confirms it there: until then it is asked again.
                        let confirms_later = self.hws.list.iter().any(|hw| {
                            matches!(hw, HardwareWallet::Supported { fingerprint: f, kind, .. }
                                if *f == fingerprint && crate::hw::confirms_later(kind))
                        });
                        self.wallet = wallet.clone();
                        self.pick.set_wallet(wallet.clone());
                        // Read again by a poll of the new list's own.
                        self.hws = HardwareWallets::new(self.data_dir.clone(), self.network)
                            .with_wallet(wallet.clone());
                        let updated = Task::done(Message::WalletUpdated(Ok(wallet)));
                        if confirms_later {
                            // Talia: asked by `AskDeviceAgain` alone until it
                            // holds the vault (decided 2026-12-01).
                            self.started = true;
                            self.confirming = Some(crate::hw::Confirming::new(fingerprint));
                            return Task::batch([updated, ask_again(fingerprint)]);
                        }
                        self.started = false;
                        updated
                    }
                    Err(e) => {
                        // Talia: the reason stays in view: the device is not
                        // asked again behind it (decided 2026-12-01).
                        self.started = true;
                        if !matches!(e, Error::HardwareWallet(async_hwi::Error::UserRefused)) {
                            self.warning = Some(e);
                        }
                        Task::none()
                    }
                }
            }
            // An answer about another address is a late one from an
            // earlier window (decided 2026-12-01).
            Message::Verified(_, address, _) if address != self.address => Task::none(),
            Message::Verified(fg, _, res) => {
                self.chosen_hws.remove(&fg);
                if res.is_ok() {
                    // Talia: a Coldcard that confirmed the vault and then
                    // showed the address holds it: its name is kept now
                    // (decided 2026-12-01).
                    let kept = self.keep_confirmed_name(fg, &daemon);
                    self.confirming = None;
                    return kept;
                }
                if let Err(e) = res {
                    // Talia: a Coldcard confirming the vault (decided
                    // 2026-12-01): asked again while its question is on
                    // screen, a plain reason once it is over.
                    if let Some(confirming) = self
                        .confirming
                        .as_mut()
                        .filter(|confirming| confirming.fingerprint == fg)
                    {
                        let answer = match &e {
                            Error::HardwareWallet(hw) => confirming.answer(hw),
                            _ => crate::hw::Confirm::Other,
                        };
                        if answer == crate::hw::Confirm::Wait {
                            return ask_again(fg);
                        }
                        self.confirming = None;
                        let reason = match answer {
                            crate::hw::Confirm::NotSaved => {
                                Some(crate::t!("hw-error-vault-not-saved"))
                            }
                            crate::hw::Confirm::Expired => {
                                Some(crate::t!("hw-error-vault-not-confirmed"))
                            }
                            _ => None,
                        };
                        if let Some(reason) = reason {
                            self.warning = Some(Error::Message(reason));
                            return Task::none();
                        }
                    }
                    // Talia: a device that says it does not hold the vault
                    // (a Coldcard tells only now) registers it, once, and
                    // shows the address right after (decided 2026-12-01).
                    if let Some(i) = self.register_on_refusal(fg, &e) {
                        self.started = false;
                        return self.register_first(i, &daemon);
                    }
                    self.warning = Some(e);
                }
                Task::none()
            }
            // Talia: the Coldcard confirming the vault is asked again
            // (decided 2026-12-01); while the new poll has not listed it yet,
            // later.
            Message::AskDeviceAgain(fingerprint) => {
                let Some(confirming) = self
                    .confirming
                    .filter(|confirming| confirming.fingerprint == fingerprint)
                else {
                    return Task::none();
                };
                if !self.chosen_hws.is_empty() {
                    return Task::none();
                }
                if confirming.expired() {
                    self.confirming = None;
                    self.warning = Some(Error::Message(crate::t!("hw-error-vault-not-confirmed")));
                    return Task::none();
                }
                match self.hws.list.iter().position(|hw| {
                    matches!(hw, HardwareWallet::Supported { fingerprint: f, .. } if *f == fingerprint)
                }) {
                    Some(i) => self.verify(i),
                    None => ask_again(fingerprint),
                }
            }
            Message::View(view::Message::SelectHardwareWallet(i)) => {
                // A device that does not hold the vault yet registers it
                // first, then shows the address.
                if matches!(
                    self.hws.list.get(i),
                    Some(HardwareWallet::Supported {
                        registered: Some(false),
                        ..
                    })
                ) {
                    return self.register_first(i, &daemon);
                }
                self.verify(i)
            }
            _ => Task::none(),
        }
    }
}

/// Talia: the Coldcard confirming the vault, asked again in a moment
/// (decided 2026-12-01).
fn ask_again(fingerprint: Fingerprint) -> Task<Message> {
    Task::perform(tokio::time::sleep(crate::hw::CONFIRM_RETRY), move |_| {
        Message::AskDeviceAgain(fingerprint)
    })
}

/// The QR code a Specter DIY reads to show an address: plain, without the
/// Talia mark, because a device's small camera reads only a small code.
pub struct ShowQrCodeModal {
    qr_code: qr_code::Data,
    address: Address,
    text: String,
}

impl ShowQrCodeModal {
    /// Talia: the code of an address no coin has paid only (decided
    /// 2026-12-07).
    pub fn new(unused: &UnusedAddress) -> Option<Self> {
        let address = unused.address();
        qr_code::Data::new(format!("bitcoin:{address}?index={}", unused.index()))
            .ok()
            .map(|qr_code| Self {
                qr_code,
                address: address.clone(),
                text: address.to_string(),
            })
    }

    /// The code asked for from a signing device's window: only for the
    /// address and index that window was opened for.
    pub fn for_window(
        window: Option<&UnusedAddress>,
        address: &Address,
        index: ChildNumber,
    ) -> Option<Self> {
        window
            .filter(|unused| unused.address() == address && unused.index() == index)
            .and_then(Self::new)
    }

    pub fn address(&self) -> &Address {
        &self.address
    }

    pub fn view(&self) -> Element<'_, view::Message> {
        view::receive::qr_modal(&self.qr_code, &self.text)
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
    pub(super) fn new() -> Self {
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

    pub(super) fn edit_label(&mut self, value: String) {
        if let Step::Label { label, .. } = &mut self.step {
            // Empty is valid (no warning); the Generate button is gated on non-empty
            // by the modal itself.
            label.valid = super::label::is_valid_label_value(&value);
            label.value = value;
        }
    }

    /// Move to the reveal step, returning the label to persist. None if not at the
    /// label step or the label is empty.
    pub(super) fn start_reveal(&mut self) -> Option<String> {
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
    pub(super) fn revealed(&mut self) -> Option<String> {
        if let Step::Processing { label } = &mut self.step {
            Some(std::mem::take(label))
        } else {
            None
        }
    }

    pub(super) fn is_processing(&self) -> bool {
        matches!(self.step, Step::Processing { .. })
    }

    pub(super) fn view(&self) -> Element<'_, view::Message> {
        match &self.step {
            Step::Label { label, .. } => view::receive::new_address_label_modal(label),
            Step::Processing { .. } => view::receive::new_address_processing_modal(),
        }
    }
}

/// Reveals the vault's next receive address and stores its label on it,
/// ending in `Message::ReceiveAddress`.
fn reveal_new_address(
    daemon: Arc<dyn Daemon + Sync + Send>,
    wallet: Arc<Wallet>,
    network: Network,
    label: String,
) -> Task<Message> {
    Task::perform(
        async move {
            let res = daemon.get_new_address().await?;
            check_receive_address(&wallet, &res.address, res.derivation_index, network)?;
            let updates = HashMap::from([(LabelItem::Address(res.address.clone()), Some(label))]);
            // Talia: a note that could not be saved is not shown as saved
            // (decided 2026-12-01): the page says so.
            let saved = match daemon.update_labels(&updates).await {
                Ok(()) => true,
                Err(e) => {
                    // Talia: never the address in the log (decided 2026-12-01).
                    tracing::warn!("failed to store the new address's label: {e}");
                    false
                }
            };
            Ok((res.address, res.derivation_index, saved))
        },
        Message::ReceiveAddress,
    )
}

/// Talia: what the page says when a new address's note could not be
/// saved (decided 2026-12-01).
pub(super) fn note_not_saved(saved: bool) -> Option<Error> {
    (!saved).then(|| Error::Message(crate::t!("receive-note-not-saved")))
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

    /// A panel filled by hand, as if its list had come while the vault was
    /// checked.
    fn shown(panel: &mut ReceivePanel) {
        let number = panel.gate.ask();
        assert!(panel.gate.answered(number, true));
    }

    fn listed(
        addresses: Vec<ListRevealedAddressesEntry>,
    ) -> (
        Option<serde_json::Value>,
        Result<serde_json::Value, crate::daemon::DaemonError>,
    ) {
        (
            Some(
                json!({"method": "listrevealedaddresses", "params": [false, true, 20, Option::<ChildNumber>::None]}),
            ),
            Ok(json!(ListRevealedAddressesResult {
                addresses,
                continue_from: None,
            })),
        )
    }

    fn coin_on(address: &Address) -> Coin {
        serde_json::from_value(json!({
            "amount": 10_000,
            "outpoint": format!("{:064x}:0", 0xc0ffee),
            "address": address.to_string(),
            "block_height": null,
            "derivation_index": 3,
            "is_immature": false,
            "is_change": false,
            "is_from_self": false,
        }))
        .unwrap()
    }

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

    /// Talia: an address paid while Receive shows it leaves the page, and
    /// the next address still waiting for coins takes its place (decided
    /// 2026-12-01): it kept offering it, to the next payer too.
    #[tokio::test]
    async fn a_paid_address_gives_way_to_the_next() {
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
        let coin = |address: &Address| -> Coin {
            serde_json::from_value(json!({
                "amount": 10_000,
                "outpoint": format!("{:064x}:0", 0xc0ffee),
                "address": address.to_string(),
                "block_height": null,
                "derivation_index": 3,
                "is_immature": false,
                "is_change": false,
                "is_from_self": false,
            }))
            .unwrap()
        };
        // The page opens; the cache changes while it is in front, and the
        // list is asked for again.
        let daemon = Daemon::new(vec![
            listed(vec![entry(3), entry(2)]),
            listed(vec![entry(3), entry(2)]),
        ]);
        let client = Arc::new(Lianad::new(daemon.run()));
        let mut cache = Cache::default();
        let sandbox: Sandbox<ReceivePanel> = Sandbox::new(ReceivePanel::new(
            LianaDirectory::new(PathBuf::new()),
            wallet.clone(),
        ));
        let sandbox = sandbox.load(client.clone(), &cache, wallet.clone()).await;
        assert_eq!(
            sandbox.state().hero_qr.as_ref().map(|(a, _)| a),
            Some(&derive(3))
        );
        // A coin elsewhere changes nothing.
        cache.daemon_cache.coins = vec![coin(&derive(7))];
        let sandbox = sandbox
            .update(client.clone(), &cache, Message::UpdatePanelCache(true))
            .await;
        assert_eq!(
            sandbox.state().prev_addresses.list,
            vec![derive(3), derive(2)]
        );
        // The shown address is paid.
        cache.daemon_cache.coins = vec![coin(&derive(3))];
        let sandbox = sandbox
            .update(client, &cache, Message::UpdatePanelCache(false))
            .await;
        let panel = sandbox.state();
        assert_eq!(panel.prev_addresses.list, vec![derive(2)]);
        assert_eq!(
            panel.prev_addresses.derivation_indexes,
            vec![ChildNumber::from_normal_idx(2).unwrap()]
        );
        assert_eq!(panel.hero_qr.as_ref().map(|(a, _)| a), Some(&derive(2)));
    }

    /// A vault on Liana Connect, which refuses to list more than 50
    /// addresses at once (422, seen 2026-12-28), shows its addresses.
    #[tokio::test]
    async fn a_connect_vault_lists_its_addresses() {
        use crate::utils::mock_connect::MockConnect;
        let (daemon, requests) = MockConnect::default().open(DESC, Network::Bitcoin).await;
        let wallet = Arc::new(Wallet::new(LianaDescriptor::from_str(DESC).unwrap()));
        let cache = Cache::default();
        let sandbox: Sandbox<ReceivePanel> = Sandbox::new(ReceivePanel::new(
            LianaDirectory::new(PathBuf::new()),
            wallet.clone(),
        ));
        let sandbox = sandbox.load(daemon, &cache, wallet).await;
        let panel = sandbox.state();
        assert!(panel.warning.is_none(), "{:?}", panel.warning);
        assert_eq!(panel.prev_addresses.list.len(), 10);
        let asked = requests.lock().unwrap();
        assert!(
            asked.iter().any(|r| r.contains("/addresses")),
            "{:?}",
            asked
        );
    }

    /// Talia: a new address's note that could not be saved is not shown
    /// as saved, and the page says so (decided 2026-12-01).
    #[tokio::test]
    async fn a_note_that_was_not_saved_says_so() {
        let wallet = Arc::new(Wallet::new(LianaDescriptor::from_str(DESC).unwrap()));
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
                Some(json!({"method": "getnewaddress", "params": Option::<Request>::None})),
                Ok(json!(GetAddressResult::new(addr.clone(), index))),
            ),
            // updatelabels fails.
            (
                None,
                Err(crate::daemon::DaemonError::Unexpected("busy".to_string())),
            ),
        ]);
        let client = Arc::new(Lianad::new(daemon.run()));
        let cache = Cache::default();
        let mut sandbox: Sandbox<ReceivePanel> = Sandbox::new(ReceivePanel::new(
            LianaDirectory::new(PathBuf::new()),
            wallet.clone(),
        ));
        sandbox = sandbox.load(client.clone(), &cache, wallet).await;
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
        // The address is there, its note is not.
        assert_eq!(panel.prev_addresses.list, vec![addr.clone()]);
        assert!(!panel.prev_addresses.labels.contains_key(&addr.to_string()));
        assert!(matches!(
            &panel.warning,
            Some(Error::Message(m)) if *m == crate::t!("receive-note-not-saved")
        ));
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
                Message::Verified(fingerprint, derive(2), Ok(())),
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

    /// Talia: a device's answer about an address whose window was closed
    /// never marks the address of the next window (decided 2026-12-01).
    #[tokio::test]
    async fn a_late_answer_for_another_address_changes_nothing() {
        let wallet = Arc::new(Wallet::new(LianaDescriptor::from_str(DESC).unwrap()));
        let secp = secp256k1::Secp256k1::verification_only();
        let derive = |i: u32| {
            wallet
                .main_descriptor
                .receive_descriptor()
                .derive(ChildNumber::from_normal_idx(i).unwrap(), &secp)
                .address(Network::Bitcoin)
        };
        let mut panel = ReceivePanel::new(LianaDirectory::new(PathBuf::new()), wallet.clone());
        for i in [3u32, 2] {
            panel.prev_addresses.list.push(derive(i));
            panel
                .prev_addresses
                .derivation_indexes
                .push(ChildNumber::from_normal_idx(i).unwrap());
        }
        panel.refresh_hero();
        shown(&mut panel);
        let daemon: Arc<dyn crate::daemon::Daemon + Sync + Send> =
            Arc::new(Lianad::new(Daemon::new(Vec::new()).run()));
        let cache = Cache::default();
        let fingerprint = Fingerprint::from_str("ffd63c8d").unwrap();
        let verify = || Message::View(viewMessage::Addresses(view::AddressesMessage::Verify));
        // The device is asked to show #3; the client closes the window,
        // picks #2 and asks again.
        let _ = State::update(&mut panel, daemon.clone(), &cache, verify());
        let _ = State::update(
            &mut panel,
            daemon.clone(),
            &cache,
            Message::View(viewMessage::Close),
        );
        let _ = State::update(
            &mut panel,
            daemon.clone(),
            &cache,
            Message::View(viewMessage::Addresses(view::AddressesMessage::Open(
                ChildNumber::from_normal_idx(2).unwrap(),
            ))),
        );
        let _ = State::update(&mut panel, daemon.clone(), &cache, verify());
        assert!(matches!(&panel.modal, Modal::VerifyAddress(m) if m.address() == &derive(2)));
        // The device's answer about #3 arrives: nothing is marked, the
        // window for #2 stays.
        let _ = State::update(
            &mut panel,
            daemon.clone(),
            &cache,
            Message::Verified(fingerprint, derive(3), Ok(())),
        );
        assert!(panel.verified.is_empty());
        assert!(matches!(&panel.modal, Modal::VerifyAddress(m) if m.address() == &derive(2)));
        // Its own answer marks it.
        let _ = State::update(
            &mut panel,
            daemon,
            &cache,
            Message::Verified(fingerprint, derive(2), Ok(())),
        );
        assert!(panel.verified.contains_key(&derive(2).to_string()));
        assert!(matches!(&panel.modal, Modal::None));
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

    /// Talia: no used address on Receive (decided 2026-12-07): none the
    /// daemon counted a coin on, though a remote backend lists it, none the
    /// cache holds a coin on, and one received and spent between two looks
    /// leaves once the list is asked for again with the cache.
    #[tokio::test]
    async fn a_used_address_never_shows_on_receive() {
        let wallet = Arc::new(Wallet::new(LianaDescriptor::from_str(DESC).unwrap()));
        let secp = secp256k1::Secp256k1::verification_only();
        let derive = |i: u32| {
            wallet
                .main_descriptor
                .receive_descriptor()
                .derive(ChildNumber::from_normal_idx(i).unwrap(), &secp)
                .address(Network::Bitcoin)
        };
        let entry = |index: u32, used_count: u32| ListRevealedAddressesEntry {
            index: ChildNumber::from_normal_idx(index).unwrap(),
            address: derive(index),
            label: None,
            used_count,
        };
        let daemon = Daemon::new(vec![
            listed(vec![entry(4, 1), entry(3, 0), entry(2, 0)]),
            // #3 was paid and the coin spent before the cache saw it.
            listed(vec![entry(3, 1), entry(2, 1)]),
        ]);
        let client = Arc::new(Lianad::new(daemon.run()));
        let mut cache = Cache::default();
        cache.daemon_cache.coins = vec![coin_on(&derive(2))];
        let sandbox: Sandbox<ReceivePanel> = Sandbox::new(ReceivePanel::new(
            LianaDirectory::new(PathBuf::new()),
            wallet.clone(),
        ));
        let sandbox = sandbox.load(client.clone(), &cache, wallet.clone()).await;
        let panel = sandbox.state();
        assert_eq!(panel.prev_addresses.list, vec![derive(3)]);
        assert_eq!(panel.hero_qr.as_ref().map(|(a, _)| a), Some(&derive(3)));

        cache.daemon_cache.coins = Vec::new();
        let sandbox = sandbox
            .update(client, &cache, Message::UpdatePanelCache(true))
            .await;
        let panel = sandbox.state();
        assert!(panel.prev_addresses.list.is_empty());
        assert!(panel.hero_qr.is_none());
    }

    /// Talia: no address while the vault is being checked (decided
    /// 2026-12-07): syncing, rescanning or without its node, an address the
    /// daemon calls unused may have been paid already. Neither "Verify" nor
    /// a new address works then; a list asked for once the vault is checked
    /// shows again.
    #[tokio::test]
    async fn nothing_is_shown_while_the_vault_is_being_checked() {
        let wallet = Arc::new(Wallet::new(LianaDescriptor::from_str(DESC).unwrap()));
        let secp = secp256k1::Secp256k1::verification_only();
        let derive = |i: u32| {
            wallet
                .main_descriptor
                .receive_descriptor()
                .derive(ChildNumber::from_normal_idx(i).unwrap(), &secp)
                .address(Network::Bitcoin)
        };
        let entry = ListRevealedAddressesEntry {
            index: ChildNumber::from_normal_idx(3).unwrap(),
            address: derive(3),
            label: None,
            used_count: 0,
        };
        let daemon = Daemon::new(vec![listed(vec![entry.clone()]), listed(vec![entry])]);
        let client = Arc::new(Lianad::new(daemon.run()));
        let mut syncing = Cache::default();
        syncing.daemon_cache.sync_progress = 0.5;
        let sandbox: Sandbox<ReceivePanel> = Sandbox::new(ReceivePanel::new(
            LianaDirectory::new(PathBuf::new()),
            wallet.clone(),
        ));
        let mut sandbox = sandbox.load(client.clone(), &syncing, wallet.clone()).await;
        assert!(!sandbox.state().shows_addresses(&syncing));
        for message in [
            viewMessage::Addresses(view::AddressesMessage::Verify),
            viewMessage::NextReceiveAddress,
        ] {
            sandbox = sandbox
                .update(client.clone(), &syncing, Message::View(message))
                .await;
            assert!(matches!(sandbox.state().modal, Modal::None));
        }

        // Synced: the list asked for now is shown.
        let checked = Cache::default();
        let sandbox = sandbox
            .update(client.clone(), &checked, Message::UpdatePanelCache(true))
            .await;
        assert!(sandbox.state().shows_addresses(&checked));
        assert_eq!(
            sandbox.state().hero_qr.as_ref().map(|(a, _)| a),
            Some(&derive(3))
        );

        // The node is gone: nothing at once, and after the cache's update.
        let mut unreachable = Cache::default();
        unreachable.daemon_cache.node_unreachable = Some("connection refused".to_string());
        assert!(!sandbox.state().shows_addresses(&unreachable));
        let sandbox = sandbox
            .update(client, &unreachable, Message::UpdatePanelCache(false))
            .await;
        assert!(!sandbox.state().shows_addresses(&checked));
    }

    /// Talia: a signing device is never asked to show an address a coin
    /// paid while its window was open, by cable or by a Specter's code; the
    /// window says so, and closes once the page drops the address (decided
    /// 2026-12-07).
    #[test]
    fn a_window_for_an_address_paid_meanwhile_shows_nothing() {
        let wallet = Arc::new(Wallet::new(LianaDescriptor::from_str(DESC).unwrap()));
        let secp = secp256k1::Secp256k1::verification_only();
        let index = ChildNumber::from_normal_idx(3).unwrap();
        let address = wallet
            .main_descriptor
            .receive_descriptor()
            .derive(index, &secp)
            .address(Network::Bitcoin);
        let mut panel = ReceivePanel::new(LianaDirectory::new(PathBuf::new()), wallet.clone());
        panel.prev_addresses.list.push(address.clone());
        panel.prev_addresses.derivation_indexes.push(index);
        panel.refresh_hero();
        shown(&mut panel);
        let daemon: Arc<dyn crate::daemon::Daemon + Sync + Send> =
            Arc::new(Lianad::new(Daemon::new(Vec::new()).run()));
        let cache = Cache::default();
        let specter = || {
            Message::View(viewMessage::ShowAddressQrCode(
                view::AddressQrSource::WithIndex(address.clone(), index),
            ))
        };
        // The window opens; a Specter's code is for its address only.
        let _ = State::update(
            &mut panel,
            daemon.clone(),
            &cache,
            Message::View(viewMessage::Addresses(view::AddressesMessage::Verify)),
        );
        assert!(matches!(&panel.modal, Modal::VerifyAddress(m) if m.address() == &address));
        let Modal::VerifyAddress(m) = &panel.modal else {
            unreachable!()
        };
        assert!(m.unpaid(cache.coins()).is_some());
        assert!(ShowQrCodeModal::for_window(
            m.unpaid(cache.coins()),
            &address,
            ChildNumber::from_normal_idx(4).unwrap()
        )
        .is_none());

        // A coin arrives on it: the window asks no device, and no code is
        // made.
        let mut paid = Cache::default();
        paid.daemon_cache.coins = vec![coin_on(&address)];
        let _ = State::update(
            &mut panel,
            daemon.clone(),
            &paid,
            Message::View(viewMessage::Device(crate::app::view::DeviceMessage::Key(
                Fingerprint::from_str("ffd63c8d").unwrap(),
            ))),
        );
        let Modal::VerifyAddress(m) = &panel.modal else {
            panic!("the window stays, saying the address was paid")
        };
        assert!(m.paid);
        assert!(m.unpaid(cache.coins()).is_none());
        let _ = State::update(&mut panel, daemon.clone(), &paid, specter());
        assert!(matches!(&panel.modal, Modal::VerifyAddress(_)));

        // The page drops the paid address, and the window with it.
        let _ = State::update(&mut panel, daemon, &paid, Message::UpdatePanelCache(false));
        assert!(panel.prev_addresses.list.is_empty());
        assert!(matches!(&panel.modal, Modal::None));
    }

    /// Talia: the Coldcard end to end in the address window (decided
    /// 2026-12-01), on the test bench of `hw::fake`.
    mod coldcard {
        use super::*;
        use crate::hw::{
            fake::{Bench, Harness, Window},
            HardwareWallets,
        };
        use liana_ui::component::device::Model;
        use std::{str::FromStr, time::Duration};

        const DESC: &str = "wsh(or_d(multi(2,[f714c228/48'/1'/0'/2']tpubDEwJnTwfKoMvu8AXXBPydBVWDpzNP5tatjjZ56q4TQioGL7iL9xzTbMoCCQ3tfGihtff7vtR4xsjcRuhZ7HWARVAkGZ1HZcpBhVdou76k7j/<0;1>/*,[2522f23c/48'/1'/0'/2']tpubDEoTU4bDW1EXN1rnLXnRfue1a7DeqjJcs39PkEeLcVXhVKzCnFo9yQX2EeeXJ6kh4hgbz5o9v7YAc1EE97AEJpJbKNmDxE3ZQo4msGPSp2J/<0;1>/*),and_v(v:thresh(1,pkh([f714c228/48'/1'/0'/2']tpubDEwJnTwfKoMvu8AXXBPydBVWDpzNP5tatjjZ56q4TQioGL7iL9xzTbMoCCQ3tfGihtff7vtR4xsjcRuhZ7HWARVAkGZ1HZcpBhVdou76k7j/<2;3>/*),a:pkh([2522f23c/48'/1'/0'/2']tpubDEoTU4bDW1EXN1rnLXnRfue1a7DeqjJcs39PkEeLcVXhVKzCnFo9yQX2EeeXJ6kh4hgbz5o9v7YAc1EE97AEJpJbKNmDxE3ZQo4msGPSp2J/<2;3>/*)),older(65535))))#9s8ekrce";
        const COLDCARD: &str = "f714c228";
        const SAVED: &str = "Liana-vtyjf875";
        const CLIENT: &str = "Testvault 1510";

        fn fp() -> Fingerprint {
            Fingerprint::from_str(COLDCARD).unwrap()
        }

        struct Check {
            modal: VerifyAddressModal,
            daemon: Arc<dyn crate::daemon::Daemon + Sync + Send>,
            cache: Cache,
        }

        impl Window for Check {
            fn devices(&self) -> Option<&HardwareWallets> {
                Some(&self.modal.hws)
            }
            fn update(&mut self, message: Message) -> Task<Message> {
                self.modal.update(self.daemon.clone(), &self.cache, message)
            }
        }

        /// The address window of a vault like RK's, its key on a Coldcard,
        /// the name Talia kept for it, if any, in a real settings file.
        fn window(
            tag: &str,
            kept: Option<&str>,
            coldcard: &Arc<Bench>,
        ) -> (Harness<Check>, std::path::PathBuf) {
            let root = std::env::temp_dir().join(format!(
                "talia-coldcard-address-{tag}-{}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&root);
            let data_dir = LianaDirectory::new(root.clone());
            let mut wallet = Wallet::new(LianaDescriptor::from_str(DESC).unwrap())
                .with_name(SAVED.to_string())
                .with_alias(Some(CLIENT.to_string()))
                .with_key_devices(HashMap::from([(fp(), Model::ColdcardQ)]));
            let names: Vec<crate::app::settings::DeviceName> = kept
                .map(|name| {
                    vec![crate::app::settings::DeviceName {
                        kind: "coldcard".to_string(),
                        fingerprint: fp(),
                        name: name.to_string(),
                    }]
                })
                .unwrap_or_default();
            wallet.device_names = names.clone();
            let network_dir = data_dir.network_directory(Network::Testnet4);
            std::fs::create_dir_all(network_dir.path()).unwrap();
            std::fs::write(
                network_dir
                    .path()
                    .join(crate::app::settings::SETTINGS_FILE_NAME),
                json!({ "wallets": [{
                    "name": SAVED,
                    "alias": CLIENT,
                    "descriptor_checksum": wallet.descriptor_checksum,
                    "pinned_at": null,
                    "keys": [{
                        "name": "My key",
                        "master_fingerprint": COLDCARD,
                        "provider_key": null,
                        "device": crate::app::settings::KeyDevice::of(Model::ColdcardQ),
                    }],
                    "hardware_wallets": [],
                    "remote_backend_auth": null,
                    "start_internal_bitcoind": null,
                    "device_names": names,
                }]})
                .to_string(),
            )
            .unwrap();
            let address =
                Address::from_str("tb1qjeqflw8e3rn60mc6x6c2ece3ekufv4xeytjtu35hwpctrmgn4w0s3dcxh5")
                    .unwrap()
                    .assume_checked();
            let daemon: Arc<dyn crate::daemon::Daemon + Sync + Send> =
                Arc::new(Lianad::new(Daemon::new(Vec::new()).run()));
            let modal = VerifyAddressModal::new(
                data_dir.clone(),
                Arc::new(wallet),
                Network::Testnet4,
                UnusedAddress::check(address, ChildNumber::from_normal_idx(0).unwrap(), 0, &[])
                    .unwrap(),
            );
            let cache = Cache {
                datadir_path: data_dir,
                network: Network::Testnet4,
                ..Cache::default()
            };
            (
                Harness::new(
                    Check {
                        modal,
                        daemon,
                        cache,
                    },
                    vec![coldcard.clone()],
                ),
                root,
            )
        }

        fn check_with_the_key(h: &mut Harness<Check>) {
            h.send(Message::View(viewMessage::Device(
                crate::app::view::DeviceMessage::Key(fp()),
            )));
        }

        /// (a) The Coldcard holds the vault: it shows the address.
        #[tokio::test(start_paused = true)]
        async fn a_coldcard_holding_the_vault_shows_the_address() {
            let coldcard = Bench::coldcard(COLDCARD)
                .holding(CLIENT, &DESC.split('#').next().unwrap().replace('\'', "h"));
            let (mut h, root) = window("a", Some(CLIENT), &coldcard);
            check_with_the_key(&mut h);
            assert!(
                h.run_until(Duration::from_secs(20), |_| coldcard.shown() == 1)
                    .await,
                "{}",
                h.report()
            );
            assert_eq!(coldcard.asked(), [CLIENT]);
            assert!(h.window.modal.warning.is_none());
            let _ = std::fs::remove_dir_all(root);
        }

        /// (c) Without the vault: it is sent the vault under its saved name
        /// (decided 2026-12-20, the one Liana asks every device for), asked
        /// again until the client confirms it, then shows the address.
        #[tokio::test(start_paused = true)]
        async fn a_coldcard_without_the_vault_registers_then_shows() {
            let coldcard = Bench::coldcard(COLDCARD);
            let (mut h, root) = window("c", Some(CLIENT), &coldcard);
            check_with_the_key(&mut h);
            assert!(
                h.run_until(Duration::from_secs(20), |_| coldcard.question_open())
                    .await,
                "{}",
                h.report()
            );
            h.run_for(Duration::from_secs(10)).await;
            assert!(h.window.modal.confirming.is_some(), "{}", h.report());
            assert!(h.window.modal.warning.is_none());
            assert!(coldcard.press_enter());
            assert!(
                h.run_until(Duration::from_secs(20), |_| coldcard.shown() == 1)
                    .await,
                "{}",
                h.report()
            );
            assert_eq!(coldcard.enrolled(), [SAVED]);
            assert_eq!(coldcard.asked().last().map(String::as_str), Some(SAVED));
            assert!(h.window.modal.warning.is_none());
            let _ = std::fs::remove_dir_all(root);
        }

        /// The Receive page, not the bare window: a Coldcard that confirmed
        /// the vault and then showed the address keeps its name there too
        /// (decided 2026-12-01: the page took the answer first and the name
        /// was never kept).
        struct Page {
            panel: ReceivePanel,
            daemon: Arc<dyn crate::daemon::Daemon + Sync + Send>,
            cache: Cache,
        }

        impl Window for Page {
            fn devices(&self) -> Option<&HardwareWallets> {
                match &self.panel.modal {
                    Modal::VerifyAddress(m) => Some(&m.hws),
                    _ => None,
                }
            }
            fn update(&mut self, message: Message) -> Task<Message> {
                State::update(&mut self.panel, self.daemon.clone(), &self.cache, message)
            }
        }

        #[tokio::test(start_paused = true)]
        async fn the_receive_page_keeps_a_coldcards_confirmed_name() {
            let coldcard = Bench::coldcard(COLDCARD);
            let (check, root) = window("page", None, &coldcard);
            let Check {
                modal,
                daemon,
                cache,
            } = check.window;
            let address = modal.address().clone();
            let mut panel = ReceivePanel::new(cache.datadir_path.clone(), modal.wallet.clone());
            panel.prev_addresses.list.push(address.clone());
            panel
                .prev_addresses
                .derivation_indexes
                .push(ChildNumber::from_normal_idx(0).unwrap());
            panel.refresh_hero();
            shown(&mut panel);
            let mut h = Harness::new(
                Page {
                    panel,
                    daemon,
                    cache,
                },
                vec![coldcard.clone()],
            );
            h.send(Message::View(viewMessage::Addresses(
                view::AddressesMessage::Verify,
            )));
            h.send(Message::View(viewMessage::Device(
                crate::app::view::DeviceMessage::Key(fp()),
            )));
            assert!(
                h.run_until(Duration::from_secs(20), |_| coldcard.question_open())
                    .await,
                "{}",
                h.report()
            );
            h.run_for(Duration::from_secs(5)).await;
            assert!(coldcard.press_enter());
            assert!(
                h.run_until(Duration::from_secs(20), |p| p
                    .panel
                    .verified
                    .contains_key(&address.to_string()))
                    .await,
                "{}",
                h.report()
            );
            h.run_for(Duration::from_secs(2)).await;
            let settings: serde_json::Value = serde_json::from_str(
                &std::fs::read_to_string(
                    root.join("testnet4")
                        .join(crate::app::settings::SETTINGS_FILE_NAME),
                )
                .unwrap(),
            )
            .unwrap();
            assert!(
                settings["wallets"][0]["device_names"]
                    .to_string()
                    .contains(SAVED),
                "{}",
                settings["wallets"][0]["device_names"]
            );
            let _ = std::fs::remove_dir_all(root);
        }

        /// (d) Never confirmed: a plain reason after two minutes, and no
        /// more asking.
        #[tokio::test(start_paused = true)]
        async fn a_vault_never_confirmed_ends_in_a_reason() {
            let coldcard = Bench::coldcard(COLDCARD);
            let (mut h, root) = window("d", Some(CLIENT), &coldcard);
            check_with_the_key(&mut h);
            assert!(
                h.run_until(Duration::from_secs(130), |c| c.modal.warning.is_some())
                    .await,
                "{}",
                h.report()
            );
            assert!(matches!(
                &h.window.modal.warning,
                Some(Error::Message(m)) if *m == crate::t!("hw-error-vault-not-confirmed")
            ));
            let asked = coldcard.asked().len();
            h.run_for(Duration::from_secs(30)).await;
            assert_eq!(coldcard.asked().len(), asked);
            let _ = std::fs::remove_dir_all(root);
        }
    }
}
