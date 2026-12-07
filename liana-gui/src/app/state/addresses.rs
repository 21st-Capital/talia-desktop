//! Talia: the vault's addresses, a page of its own as on the iPhone (decided
//! 2026-11-30): a search, and a row per address that opens the address's own
//! page with its QR code.
//!
//! Talia: unused addresses only (decided 2026-12-07, app/used_addresses).
//! The list comes from the daemon each time the page opens and whenever the
//! cache changes (Liana's listrevealedaddresses without the used ones), and
//! the page checks the daemon's count itself, as a remote backend may list
//! used ones anyway. A payment that arrives while the page is open takes its
//! address off the list at once (the coins in the cache are read on every
//! draw), and nothing is listed while the vault is being checked. A used
//! address's note stays in the vault, as restore data, but is not shown here.
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use iced::{widget::qr_code, Subscription, Task};
use liana::miniscript::bitcoin::{bip32::ChildNumber, Address};
use liana_ui::{
    component::{form, qr},
    widget::{modal, Element},
};

use crate::{
    app::{
        cache::Cache,
        error::Error,
        menu::Menu,
        message::Message,
        state::{
            label::LabelsEdited,
            receive::{
                check_receive_address, reveal_new_address, NewAddressModal, ShowQrCodeModal,
                VerifyAddressModal,
            },
            State,
        },
        used_addresses::{vault_checked, ListGate, UnusedAddress},
        view::{self, AddressesMessage},
        wallet::Wallet,
    },
    daemon::{
        model::{Coin, LabelItem, Labelled, LabelsLoader, ListRevealedAddressesEntry},
        Daemon,
    },
    dir::LianaDirectory,
};

/// How many addresses one request asks the daemon for.
const PAGE_SIZE: usize = 100;
/// Where loading stops: more addresses than anyone scrolls through.
const MAX_ADDRESSES: usize = 2000;

/// One receive address the vault has given out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddressEntry {
    pub address: Address,
    pub index: ChildNumber,
    /// How many of the vault's coins, spent ones too, paid this address when
    /// the list was loaded.
    pub used_count: u32,
}

/// The vault's unused receive addresses, newest first, and their notes.
#[derive(Debug, Default)]
pub struct AddressList {
    pub entries: Vec<AddressEntry>,
    pub labels: HashMap<String, String>,
}

impl AddressList {
    /// The list as the daemon gave it, without any address it counted a coin
    /// on. The address at index 0 exists in every new vault without the user
    /// having asked for it, so it is left out too (Receive does the same).
    pub fn from_revealed(revealed: Vec<ListRevealedAddressesEntry>) -> Self {
        let mut list = Self::default();
        for entry in revealed {
            if entry.index == ChildNumber::from(0) || entry.used_count > 0 {
                continue;
            }
            if let Some(label) = entry.label {
                list.labels
                    .insert(LabelItem::from(entry.address.clone()).to_string(), label);
            }
            list.entries.push(AddressEntry {
                address: entry.address,
                index: entry.index,
                used_count: entry.used_count,
            });
        }
        list
    }

    pub fn get(&self, index: ChildNumber) -> Option<&AddressEntry> {
        self.entries.iter().find(|e| e.index == index)
    }

    pub fn label(&self, address: &Address) -> Option<&str> {
        self.labels.get(&address.to_string()).map(String::as_str)
    }
}

impl Labelled for AddressList {
    fn labelled(&self) -> Vec<LabelItem> {
        self.entries
            .iter()
            .map(|e| LabelItem::Address(e.address.clone()))
            .collect()
    }
    fn labels(&mut self) -> &mut HashMap<String, String> {
        &mut self.labels
    }
}

/// The addresses the vault's coins in the cache sit on: paid, whatever the
/// daemon counted when the list was loaded.
pub fn paid(coins: &[Coin]) -> HashSet<&Address> {
    coins.iter().map(|coin| &coin.address).collect()
}

impl AddressEntry {
    /// Whether a coin has paid this address: the daemon counted one, or one
    /// sits on it in the cache.
    pub fn is_used(&self, paid: &HashSet<&Address>) -> bool {
        self.used_count > 0 || paid.contains(&self.address)
    }

    /// The address as one a signing device may be asked to show, while no
    /// coin has paid it.
    pub fn unused(&self, coins: &[Coin]) -> Option<UnusedAddress> {
        UnusedAddress::check(self.address.clone(), self.index, self.used_count, coins)
    }
}

/// Whether an address is what the user typed: any part of the address or of
/// its note, in any case. Nothing typed finds everything.
pub fn matches_search(address: &str, label: Option<&str>, query: &str) -> bool {
    let query = query.trim().to_lowercase();
    query.is_empty()
        || address.to_lowercase().contains(&query)
        || label.is_some_and(|l| l.to_lowercase().contains(&query))
}

/// The unused addresses the search finds, newest first.
pub fn visible<'a>(
    list: &'a AddressList,
    paid: &HashSet<&Address>,
    query: &str,
) -> Vec<&'a AddressEntry> {
    list.entries
        .iter()
        .filter(|e| !e.is_used(paid))
        .filter(|e| matches_search(&e.address.to_string(), list.label(&e.address), query))
        .collect()
}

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

/// The QR code of an address's page: what a phone's camera opens as a
/// payment to it.
pub fn address_qr(address: &Address) -> Option<qr_code::Data> {
    qr::branded_data(format!("bitcoin:{address}"))
}

#[allow(clippy::large_enum_variant)]
enum Modal {
    None,
    Verify(VerifyAddressModal),
    ShowQrCode(ShowQrCodeModal),
    EditLabel(String),
    /// Talia: a new address, as Receive makes it (decided 2026-11-30).
    NewAddress(NewAddressModal),
}

pub struct AddressesPanel {
    data_dir: LianaDirectory,
    wallet: Arc<Wallet>,
    list: AddressList,
    search: form::Value<String>,
    /// The address whose page is open, and its QR code.
    opened: Option<(ChildNumber, qr_code::Data)>,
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

impl AddressesPanel {
    pub fn new(data_dir: LianaDirectory, wallet: Arc<Wallet>) -> Self {
        Self {
            data_dir,
            wallet,
            list: AddressList::default(),
            search: form::Value::default(),
            opened: None,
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

    /// The address whose page is open, while no coin has paid it.
    fn opened_entry(&self, coins: &[Coin]) -> Option<(&AddressEntry, &qr_code::Data)> {
        let (index, qr) = self.opened.as_ref()?;
        let entry = self.list.get(*index)?;
        (!entry.is_used(&paid(coins))).then_some((entry, qr))
    }

    /// Ask the daemon for the vault's unused addresses.
    fn ask_list(&mut self, daemon: Arc<dyn Daemon + Sync + Send>) -> Task<Message> {
        let number = self.gate.ask();
        Task::perform(
            async move { list_unused_addresses(daemon).await },
            move |res| Message::AddressList(res, number),
        )
    }

    /// Talia: an address paid while its page, its device's window or a
    /// Specter's code is open: they close (decided 2026-12-07).
    fn close_what_shows_a_used_address(&mut self, coins: &[Coin]) {
        if self.opened_entry(coins).is_none() {
            self.opened = None;
        }
        let paid = paid(coins);
        let unused = |address: &Address| {
            self.list
                .entries
                .iter()
                .any(|e| &e.address == address && !e.is_used(&paid))
        };
        let open = match &self.modal {
            Modal::Verify(m) => unused(m.address()),
            Modal::ShowQrCode(m) => unused(m.address()),
            _ => true,
        };
        if !open {
            self.modal = Modal::None;
        }
    }

    fn update_labels(
        &mut self,
        daemon: Arc<dyn Daemon + Sync + Send>,
        message: Message,
    ) -> Task<Message> {
        match self.labels_edited.update(
            daemon,
            message,
            std::iter::once(&mut self.list as &mut dyn LabelsLoader),
        ) {
            Ok(cmd) => cmd,
            Err(e) => {
                self.warning = Some(e);
                Task::none()
            }
        }
    }
}

impl State for AddressesPanel {
    fn view<'a>(&'a self, cache: &'a Cache) -> Element<'a, view::Message> {
        let shows = self.shows_addresses(cache);
        let paid = paid(cache.coins());
        let page = match self.opened_entry(cache.coins()).filter(|_| shows) {
            Some((entry, qr)) => view::addresses::address_page(
                entry,
                qr,
                self.list.label(&entry.address),
                self.verified
                    .get(&entry.address.to_string())
                    .map(String::as_str),
            ),
            None => view::addresses::addresses_view(&self.list, &paid, &self.search, !shows),
        };
        let content = view::dashboard(&Menu::Addresses, cache, self.warning.as_ref(), page);
        match &self.modal {
            Modal::None => content,
            Modal::Verify(m) => modal::Modal::new(content, m.view())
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
                // No blur-to-close while the label is saving and the address
                // is revealing.
                let on_blur = (!m.is_processing())
                    .then_some(view::Message::NewAddress(view::NewAddressMessage::Close));
                modal::Modal::new(content, m.view()).on_blur(on_blur).into()
            }
        }
    }

    fn subscription(&self) -> Subscription<Message> {
        match &self.modal {
            Modal::Verify(m) => m.subscription(),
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
            // Talia: a new address from Addresses too (decided 2026-11-30):
            // the note first, then the address, opened on its own page. Not
            // while the vault is being checked (decided 2026-12-07): the
            // next address may have been paid already.
            Message::View(view::Message::NextReceiveAddress) => {
                if self.shows_addresses(cache) {
                    self.modal = Modal::NewAddress(NewAddressModal::new());
                }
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
                    let label = match &mut self.modal {
                        Modal::NewAddress(m) => m.start_reveal(),
                        _ => None,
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
            Message::ReceiveAddress(res) => {
                let mut task = Task::none();
                match res {
                    Ok((address, index, saved)) => {
                        self.warning = super::receive::note_not_saved(saved);
                        self.warning_is_the_lists = false;
                        if let Modal::NewAddress(m) = &mut self.modal {
                            if let Some(label) = m.revealed() {
                                if saved {
                                    self.list.labels.insert(
                                        LabelItem::Address(address.clone()).to_string(),
                                        label,
                                    );
                                }
                                if self.list.get(index).is_none() {
                                    self.list.entries.insert(
                                        0,
                                        AddressEntry {
                                            address: address.clone(),
                                            index,
                                            used_count: 0,
                                        },
                                    );
                                }
                                self.opened = address_qr(&address).map(|qr| (index, qr));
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
            Message::AddressList(res, number) => {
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
                        if let Err(e) = revealed.iter().try_for_each(|entry| {
                            check_receive_address(
                                &self.wallet,
                                &entry.address,
                                entry.index,
                                cache.network,
                            )
                        }) {
                            self.gate.failed(number);
                            self.list = AddressList::default();
                            self.warning = Some(e);
                            self.warning_is_the_lists = true;
                        } else {
                            self.list = AddressList::from_revealed(revealed);
                        }
                        self.close_what_shows_a_used_address(cache.coins());
                    }
                    Err(e) => {
                        if self.gate.failed(number) {
                            self.warning = Some(e);
                            self.warning_is_the_lists = true;
                        }
                    }
                }
                Task::none()
            }
            Message::UpdatePanelCache(is_current) => {
                self.gate
                    .cache_updated(vault_checked(cache, daemon.backend()));
                self.close_what_shows_a_used_address(cache.coins());
                if is_current {
                    self.ask_list(daemon)
                } else {
                    Task::none()
                }
            }
            Message::View(view::Message::Addresses(msg)) => {
                match msg {
                    AddressesMessage::Search(query) => self.search.value = query,
                    // Talia: only an address the page lists and no coin has
                    // paid opens, or is shown on a device (decided
                    // 2026-12-07).
                    AddressesMessage::Open(index) => {
                        self.opened = self
                            .list
                            .get(index)
                            .filter(|_| self.shows_addresses(cache))
                            .and_then(|e| e.unused(cache.coins()))
                            .and_then(|unused| address_qr(unused.address()))
                            .map(|qr| (index, qr));
                    }
                    AddressesMessage::Back => {
                        self.opened = None;
                        self.modal = Modal::None;
                    }
                    AddressesMessage::Verify => {
                        let unused = self
                            .opened_entry(cache.coins())
                            .filter(|_| self.shows_addresses(cache))
                            .and_then(|(entry, _)| entry.unused(cache.coins()));
                        if let Some(unused) = unused {
                            self.modal = Modal::Verify(VerifyAddressModal::new(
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
            Message::View(view::Message::Label(items, view::LabelMessage::Edit)) => {
                let addr = items.into_iter().next().unwrap_or_default();
                let current = self.list.labels.get(&addr).cloned().unwrap_or_default();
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
            Message::Verified(fingerprint, address, Ok(())) => {
                // The device has shown the address: the window does its own
                // last work first (a Coldcard's confirmed name is kept), then
                // the page says so and the window closes. Talia: an answer
                // about another address than the window's is a late one from
                // an earlier window, and changes nothing (decided 2026-12-01).
                let Modal::Verify(m) = &mut self.modal else {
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
                index,
            ))) => {
                // Specter DIY devices need the derivation index in the QR code.
                // Talia: only the open window's address, which no coin has
                // paid (decided 2026-12-07).
                let window = match &self.modal {
                    Modal::Verify(m) => m.unpaid(cache.coins()),
                    _ => None,
                };
                if let Some(qr) = ShowQrCodeModal::for_window(window, &address, index) {
                    self.modal = Modal::ShowQrCode(qr);
                }
                Task::none()
            }
            Message::View(view::Message::ShowQrOptSection(open)) => {
                if let Modal::Verify(m) = &mut self.modal {
                    m.set_qr_section_open(open);
                }
                Task::none()
            }
            Message::View(view::Message::Close) => {
                self.modal = Modal::None;
                Task::none()
            }
            _ => match &mut self.modal {
                Modal::Verify(m) => m.update(daemon, cache, message),
                _ => Task::none(),
            },
        }
    }

    fn reload(
        &mut self,
        daemon: Arc<dyn Daemon + Sync + Send>,
        wallet: Arc<Wallet>,
    ) -> Task<Message> {
        let gate = self.gate.reopened();
        *self = Self::new(self.data_dir.clone(), wallet);
        self.gate = gate;
        self.ask_list(daemon)
    }
}

/// Every receive address the vault has given out that the daemon counted no
/// coin on, newest first: it answers a page at a time.
async fn list_unused_addresses(
    daemon: Arc<dyn Daemon + Sync + Send>,
) -> Result<Vec<ListRevealedAddressesEntry>, Error> {
    let mut all = Vec::new();
    let mut start_index = None;
    loop {
        let page = daemon
            .list_revealed_addresses(false, true, PAGE_SIZE, start_index)
            .await?;
        all.extend(page.addresses);
        start_index = page.continue_from;
        if start_index.is_none() || all.len() >= MAX_ADDRESSES {
            return Ok(all);
        }
    }
}

impl From<AddressesPanel> for Box<dyn State> {
    fn from(s: AddressesPanel) -> Box<dyn State> {
        Box::new(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        app::view::Message as viewMessage,
        daemon::{client::Lianad, model::ListRevealedAddressesResult},
        utils::{mock::Daemon, sandbox::Sandbox},
    };
    use liana::{
        descriptors::LianaDescriptor,
        miniscript::bitcoin::{secp256k1, Network},
    };
    use serde_json::json;
    use std::{path::PathBuf, str::FromStr};

    const DESC: &str = "wsh(or_d(multi(2,[ffd63c8d/48'/1'/0'/2']tpubDExA3EC3iAsPxPhFn4j6gMiVup6V2eH3qKyk69RcTc9TTNRfFYVPad8bJD5FCHVQxyBT4izKsvr7Btd2R4xmQ1hZkvsqGBaeE82J71uTK4N/<0;1>/*,[de6eb005/48'/1'/0'/2']tpubDFGuYfS2JwiUSEXiQuNGdT3R7WTDhbaE6jbUhgYSSdhmfQcSx7ZntMPPv7nrkvAqjpj3jX9wbhSGMeKVao4qAzhbNyBi7iQmv5xxQk6H6jz/<0;1>/*),and_v(v:pkh([ffd63c8d/48'/1'/0'/2']tpubDExA3EC3iAsPxPhFn4j6gMiVup6V2eH3qKyk69RcTc9TTNRfFYVPad8bJD5FCHVQxyBT4izKsvr7Btd2R4xmQ1hZkvsqGBaeE82J71uTK4N/<2;3>/*),older(3))))#p9ax3xxp";

    fn wallet() -> Arc<Wallet> {
        Arc::new(Wallet::new(LianaDescriptor::from_str(DESC).unwrap()))
    }

    fn address(wallet: &Wallet, index: u32) -> Address {
        let secp = secp256k1::Secp256k1::verification_only();
        wallet
            .main_descriptor
            .receive_descriptor()
            .derive(ChildNumber::from(index), &secp)
            .address(Network::Bitcoin)
    }

    fn revealed(
        wallet: &Wallet,
        index: u32,
        label: Option<&str>,
        used_count: u32,
    ) -> ListRevealedAddressesEntry {
        ListRevealedAddressesEntry {
            index: ChildNumber::from(index),
            address: address(wallet, index),
            label: label.map(str::to_string),
            used_count,
        }
    }

    fn coin(address: &Address, n: u32) -> Coin {
        serde_json::from_value(json!({
            "amount": 5_000,
            "outpoint": format!("{:064x}:{n}", 0xc0ffee),
            "address": address.to_string(),
            "block_height": 100,
            "derivation_index": 0,
            "is_immature": false,
            "is_change": false,
            "is_from_self": false,
        }))
        .unwrap()
    }

    /// Indexes 5 (unused, a note), 4 (paid twice, a note), 3 (paid once,
    /// spent), 2 (unused) and 0 (never asked for), as a backend that ignores
    /// `exclude_used` would list them.
    fn list(wallet: &Wallet) -> AddressList {
        AddressList::from_revealed(vec![
            revealed(wallet, 5, Some("Invoice 114"), 0),
            revealed(wallet, 4, Some("Savings"), 2),
            revealed(wallet, 3, None, 1),
            revealed(wallet, 2, None, 0),
            revealed(wallet, 0, None, 0),
        ])
    }

    fn indexes(entries: &[&AddressEntry]) -> Vec<u32> {
        entries.iter().map(|e| u32::from(e.index)).collect()
    }

    /// The daemon's answer to the page's request for unused addresses.
    fn listed(
        addresses: Vec<ListRevealedAddressesEntry>,
    ) -> (
        Option<serde_json::Value>,
        Result<serde_json::Value, crate::daemon::DaemonError>,
    ) {
        (
            Some(
                json!({"method": "listrevealedaddresses", "params": [false, true, PAGE_SIZE, Option::<ChildNumber>::None]}),
            ),
            Ok(json!(ListRevealedAddressesResult {
                addresses,
                continue_from: None,
            })),
        )
    }

    #[test]
    fn index_zero_and_used_addresses_are_never_listed() {
        let wallet = wallet();
        let list = list(&wallet);
        assert_eq!(
            list.entries
                .iter()
                .map(|e| u32::from(e.index))
                .collect::<Vec<_>>(),
            vec![5, 2]
        );
        // A used address's note is not kept on the page either.
        assert_eq!(list.label(&address(&wallet, 4)), None);
        assert_eq!(list.label(&address(&wallet, 5)), Some("Invoice 114"));
        // Index 0 paid is used: still not listed.
        let paid = AddressList::from_revealed(vec![revealed(&wallet, 0, None, 1)]);
        assert!(paid.entries.is_empty());
    }

    #[test]
    fn a_payment_seen_since_the_list_loaded_takes_the_address_off() {
        let wallet = wallet();
        let list = list(&wallet);
        assert_eq!(indexes(&visible(&list, &HashSet::new(), "")), vec![5, 2]);
        let coins = [coin(&address(&wallet, 2), 0)];
        assert_eq!(indexes(&visible(&list, &paid(&coins), "")), vec![5]);
        // Nor can a device be asked to show it.
        let two = list.get(ChildNumber::from(2)).unwrap();
        assert!(two.unused(&coins).is_none());
        assert!(two.unused(&[]).is_some());
    }

    #[test]
    fn search_reads_the_address_and_the_note_in_any_case() {
        let wallet = wallet();
        let list = list(&wallet);
        let none = HashSet::new();
        assert_eq!(indexes(&visible(&list, &none, "  invoice ")), vec![5]);
        let whole = address(&wallet, 2).to_string();
        let tail = &whole[whole.len() - 8..];
        assert_eq!(
            indexes(&visible(&list, &none, &tail.to_uppercase())),
            vec![2]
        );
        // A used address's note finds nothing.
        assert!(visible(&list, &none, "savings").is_empty());
        assert!(visible(&list, &none, "no such thing").is_empty());
        assert!(matches_search("bc1qabc", None, ""));
        assert!(!matches_search("bc1qabc", None, "xyz"));
    }

    #[tokio::test]
    async fn the_page_loads_every_page_of_unused_addresses_and_opens_one() {
        let wallet = wallet();
        let daemon = Daemon::new(vec![
            (
                Some(
                    json!({"method": "listrevealedaddresses", "params": [false, true, PAGE_SIZE, Option::<ChildNumber>::None]}),
                ),
                Ok(json!(ListRevealedAddressesResult {
                    addresses: vec![
                        revealed(&wallet, 5, Some("Invoice 114"), 0),
                        revealed(&wallet, 4, None, 0),
                    ],
                    continue_from: Some(ChildNumber::from(3)),
                })),
            ),
            (
                Some(
                    json!({"method": "listrevealedaddresses", "params": [false, true, PAGE_SIZE, Some(ChildNumber::from(3))]}),
                ),
                Ok(json!(ListRevealedAddressesResult {
                    addresses: vec![revealed(&wallet, 3, None, 0)],
                    continue_from: None,
                })),
            ),
        ]);
        let sandbox: Sandbox<AddressesPanel> = Sandbox::new(AddressesPanel::new(
            LianaDirectory::new(PathBuf::new()),
            wallet.clone(),
        ));
        let client = Arc::new(Lianad::new(daemon.run()));
        let cache = Cache::default();
        let sandbox = sandbox.load(client.clone(), &cache, wallet.clone()).await;
        let panel = sandbox.state();
        assert!(panel.gate.showable());
        assert!(panel.warning.is_none());
        assert_eq!(panel.list.entries.len(), 3);
        assert_eq!(panel.list.label(&address(&wallet, 5)), Some("Invoice 114"));

        let sandbox = sandbox
            .update(
                client.clone(),
                &cache,
                Message::View(viewMessage::Addresses(AddressesMessage::Open(
                    ChildNumber::from(4),
                ))),
            )
            .await;
        let (entry, _) = sandbox.state().opened_entry(&[]).expect("the page is open");
        assert_eq!(entry.address, address(&wallet, 4));

        let sandbox = sandbox
            .update(
                client,
                &cache,
                Message::View(viewMessage::Addresses(AddressesMessage::Back)),
            )
            .await;
        assert!(sandbox.state().opened_entry(&[]).is_none());
    }

    /// Talia: a used address never opens, never goes to a signing device, and
    /// an open one closes once a coin arrives on it (decided 2026-12-07).
    #[tokio::test]
    async fn a_used_address_is_never_opened_or_shown_on_a_device() {
        let wallet = wallet();
        // A backend that ignores `exclude_used`: index 4 was paid.
        let daemon = Daemon::new(vec![listed(vec![
            revealed(&wallet, 5, None, 0),
            revealed(&wallet, 4, Some("Savings"), 1),
        ])]);
        let client = Arc::new(Lianad::new(daemon.run()));
        let mut cache = Cache::default();
        let sandbox: Sandbox<AddressesPanel> = Sandbox::new(AddressesPanel::new(
            LianaDirectory::new(PathBuf::new()),
            wallet.clone(),
        ));
        let sandbox = sandbox.load(client.clone(), &cache, wallet.clone()).await;
        assert_eq!(sandbox.state().list.entries.len(), 1);
        let open = |index: u32| {
            Message::View(viewMessage::Addresses(AddressesMessage::Open(
                ChildNumber::from(index),
            )))
        };
        let verify = || Message::View(viewMessage::Addresses(AddressesMessage::Verify));

        // The used one does not open, nor can a device show it.
        let sandbox = sandbox.update(client.clone(), &cache, open(4)).await;
        assert!(sandbox.state().opened.is_none());
        let sandbox = sandbox.update(client.clone(), &cache, verify()).await;
        assert!(matches!(sandbox.state().modal, Modal::None));

        // The unused one does, and goes to a device.
        let sandbox = sandbox.update(client.clone(), &cache, open(5)).await;
        assert!(sandbox.state().opened_entry(cache.coins()).is_some());
        let sandbox = sandbox.update(client.clone(), &cache, verify()).await;
        assert!(matches!(
            &sandbox.state().modal,
            Modal::Verify(m) if m.address() == &address(&wallet, 5)
        ));
        // A Specter's code only for that window's address and index.
        let sandbox = sandbox
            .update(
                client.clone(),
                &cache,
                Message::View(viewMessage::ShowAddressQrCode(
                    view::AddressQrSource::WithIndex(address(&wallet, 4), ChildNumber::from(4)),
                )),
            )
            .await;
        assert!(matches!(&sandbox.state().modal, Modal::Verify(_)));

        // A coin arrives on it: its window and its page close, and it does
        // not open again.
        cache.daemon_cache.coins = vec![coin(&address(&wallet, 5), 0)];
        let sandbox = sandbox
            .update(client.clone(), &cache, Message::UpdatePanelCache(false))
            .await;
        assert!(matches!(sandbox.state().modal, Modal::None));
        assert!(sandbox.state().opened.is_none());
        let sandbox = sandbox.update(client, &cache, open(5)).await;
        assert!(sandbox.state().opened.is_none());
    }

    /// Talia: nothing is listed while the vault is being checked (decided
    /// 2026-12-07): an address it has not caught up on may have been paid.
    #[tokio::test]
    async fn nothing_is_listed_while_the_vault_is_being_checked() {
        let wallet = wallet();
        let daemon = Daemon::new(vec![
            listed(vec![revealed(&wallet, 5, None, 0)]),
            listed(vec![revealed(&wallet, 5, None, 0)]),
        ]);
        let client = Arc::new(Lianad::new(daemon.run()));
        let mut cache = Cache::default();
        cache.daemon_cache.sync_progress = 0.5;
        let sandbox: Sandbox<AddressesPanel> = Sandbox::new(AddressesPanel::new(
            LianaDirectory::new(PathBuf::new()),
            wallet.clone(),
        ));
        let sandbox = sandbox.load(client.clone(), &cache, wallet.clone()).await;
        assert!(!sandbox.state().gate.showable());
        // Nothing opens, and no new address is made.
        let sandbox = sandbox
            .update(
                client.clone(),
                &cache,
                Message::View(viewMessage::Addresses(AddressesMessage::Open(
                    ChildNumber::from(5),
                ))),
            )
            .await;
        assert!(sandbox.state().opened.is_none());
        let sandbox = sandbox
            .update(
                client.clone(),
                &cache,
                Message::View(viewMessage::NextReceiveAddress),
            )
            .await;
        assert!(matches!(sandbox.state().modal, Modal::None));
        // Synced: the list is asked for again, and shown.
        cache.daemon_cache.sync_progress = 1.0;
        let sandbox = sandbox
            .update(client, &cache, Message::UpdatePanelCache(true))
            .await;
        assert!(sandbox.state().gate.showable());
        assert_eq!(sandbox.state().list.entries.len(), 1);
    }

    #[tokio::test]
    async fn an_address_that_is_not_the_vaults_own_is_never_listed() {
        let wallet = wallet();
        let mut wrong = revealed(&wallet, 4, None, 0);
        wrong.address = address(&wallet, 9);
        let daemon = Daemon::new(vec![listed(vec![revealed(&wallet, 5, None, 0), wrong])]);
        let sandbox: Sandbox<AddressesPanel> = Sandbox::new(AddressesPanel::new(
            LianaDirectory::new(PathBuf::new()),
            wallet.clone(),
        ));
        let client = Arc::new(Lianad::new(daemon.run()));
        let sandbox = sandbox.load(client, &Cache::default(), wallet).await;
        assert!(sandbox.state().list.entries.is_empty());
        assert!(sandbox.state().warning.is_some());
        assert!(!sandbox.state().gate.showable());
    }
}
