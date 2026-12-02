//! Talia: the vault's addresses, a page of its own as on the iPhone (decided
//! 2026-11-30): "Used" and "Unused" lists, a search, and a row per address
//! that opens the address's own page with its QR code.
//!
//! The lists come from the daemon each time the page opens (Liana's
//! listrevealedaddresses: every receive address the vault has given out, and
//! how many of the vault's coins paid each one). What an address holds is
//! read from the coins in the cache on every draw, so a payment that arrives
//! while the page is open moves its address to "Used" at once and it stays
//! there: an address that was paid is never offered as unused again.
use std::collections::HashMap;
use std::sync::Arc;

use iced::{widget::qr_code, Subscription, Task};
use liana::miniscript::bitcoin::{bip32::ChildNumber, Address, Amount};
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
        view::{self, AddressTab, AddressesMessage},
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

/// The vault's receive addresses, newest first, and their notes.
#[derive(Debug, Default)]
pub struct AddressList {
    pub entries: Vec<AddressEntry>,
    pub labels: HashMap<String, String>,
}

impl AddressList {
    /// The list as the daemon gave it. The address at index 0 exists in
    /// every new vault without the user having asked for it, so it is left
    /// out until something pays it (Receive does the same).
    pub fn from_revealed(revealed: Vec<ListRevealedAddressesEntry>) -> Self {
        let mut list = Self::default();
        for entry in revealed {
            if entry.index == ChildNumber::from(0) && entry.used_count == 0 {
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

/// What the vault's coins say about one address right now.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Holding {
    /// The coins on the address that are not being spent.
    pub balance: Amount,
    /// How many unspent coins sit on the address.
    pub coins: u32,
}

/// Every address that holds coins, with what it holds. `coins` are the
/// vault's unspent coins (the cache's); one being spent counts as paid but
/// no longer as balance.
pub fn holdings(coins: &[Coin]) -> HashMap<Address, Holding> {
    let mut holdings: HashMap<Address, Holding> = HashMap::new();
    for coin in coins {
        let holding = holdings.entry(coin.address.clone()).or_default();
        holding.coins += 1;
        if coin.spend_info.is_none() {
            holding.balance += coin.amount;
        }
    }
    holdings
}

/// What an address's chip says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Chip {
    /// The address holds coins: their sum.
    Balance(Amount),
    /// It holds nothing: how many transactions paid it, 0 for an unused one.
    Transactions(u32),
}

impl AddressEntry {
    /// How many transactions paid this address: the daemon's count, or the
    /// coins seen on it since if those are more.
    pub fn tx_count(&self, holding: Option<&Holding>) -> u32 {
        self.used_count.max(holding.map(|h| h.coins).unwrap_or(0))
    }

    pub fn is_used(&self, holding: Option<&Holding>) -> bool {
        self.tx_count(holding) > 0
    }

    pub fn chip(&self, holding: Option<&Holding>) -> Chip {
        match holding {
            Some(h) if h.balance > Amount::ZERO => Chip::Balance(h.balance),
            _ => Chip::Transactions(self.tx_count(holding)),
        }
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

/// The addresses of one tab that the search finds, newest first.
pub fn visible<'a>(
    list: &'a AddressList,
    holdings: &HashMap<Address, Holding>,
    tab: AddressTab,
    query: &str,
) -> Vec<&'a AddressEntry> {
    list.entries
        .iter()
        .filter(|e| e.is_used(holdings.get(&e.address)) == (tab == AddressTab::Used))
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
    tab: AddressTab,
    search: form::Value<String>,
    loading: bool,
    /// The address whose page is open, and its QR code.
    opened: Option<(ChildNumber, qr_code::Data)>,
    /// The addresses a signing device has shown, and on which device.
    verified: HashMap<String, String>,
    labels_edited: LabelsEdited,
    modal: Modal,
    warning: Option<Error>,
}

impl AddressesPanel {
    pub fn new(data_dir: LianaDirectory, wallet: Arc<Wallet>) -> Self {
        Self {
            data_dir,
            wallet,
            list: AddressList::default(),
            tab: AddressTab::default(),
            search: form::Value::default(),
            loading: true,
            opened: None,
            verified: HashMap::new(),
            labels_edited: LabelsEdited::default(),
            modal: Modal::None,
            warning: None,
        }
    }

    fn opened_entry(&self) -> Option<(&AddressEntry, &qr_code::Data)> {
        let (index, qr) = self.opened.as_ref()?;
        Some((self.list.get(*index)?, qr))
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
        let holdings = holdings(cache.coins());
        let page = match self.opened_entry() {
            Some((entry, qr)) => view::addresses::address_page(
                entry,
                qr,
                self.list.label(&entry.address),
                holdings.get(&entry.address),
                self.verified
                    .get(&entry.address.to_string())
                    .map(String::as_str),
            ),
            None => view::addresses::addresses_view(
                &self.list,
                &holdings,
                self.tab,
                &self.search,
                self.loading,
            ),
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
            // the note first, then the address, opened on its own page.
            Message::View(view::Message::NextReceiveAddress) => {
                self.modal = Modal::NewAddress(NewAddressModal::new());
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
                match res {
                    Ok((address, index, saved)) => {
                        self.warning = super::receive::note_not_saved(saved);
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
                                self.tab = AddressTab::Unused;
                                self.opened = address_qr(&address).map(|qr| (index, qr));
                            }
                        }
                    }
                    Err(e) => self.warning = Some(e),
                }
                self.modal = Modal::None;
                Task::none()
            }
            Message::AddressList(res) => {
                self.loading = false;
                match res {
                    Ok(revealed) => {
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
                            self.warning = Some(e);
                            return Task::none();
                        }
                        self.warning = None;
                        self.list = AddressList::from_revealed(revealed);
                        if self.opened_entry().is_none() {
                            self.opened = None;
                        }
                    }
                    Err(e) => self.warning = Some(e),
                }
                Task::none()
            }
            Message::View(view::Message::Addresses(msg)) => {
                match msg {
                    AddressesMessage::Tab(tab) => self.tab = tab,
                    AddressesMessage::Search(query) => self.search.value = query,
                    AddressesMessage::Open(index) => {
                        self.opened = self
                            .list
                            .get(index)
                            .and_then(|e| address_qr(&e.address))
                            .map(|qr| (index, qr));
                    }
                    AddressesMessage::Back => {
                        self.opened = None;
                        self.modal = Modal::None;
                    }
                    AddressesMessage::Verify => {
                        if let Some((entry, _)) = self.opened_entry() {
                            self.modal = Modal::Verify(VerifyAddressModal::new(
                                self.data_dir.clone(),
                                self.wallet.clone(),
                                cache.network,
                                entry.address.clone(),
                                entry.index,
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
                if let Some(qr) = ShowQrCodeModal::new(&address, Some(index)) {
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
        // The page opens on its list again, on the tab it was left on.
        let tab = self.tab;
        *self = Self::new(self.data_dir.clone(), wallet);
        self.tab = tab;
        Task::perform(
            async move { list_all_addresses(daemon).await },
            Message::AddressList,
        )
    }
}

/// Every receive address the vault has given out, newest first: the daemon
/// answers a page at a time.
async fn list_all_addresses(
    daemon: Arc<dyn Daemon + Sync + Send>,
) -> Result<Vec<ListRevealedAddressesEntry>, Error> {
    let mut all = Vec::new();
    let mut start_index = None;
    loop {
        let page = daemon
            .list_revealed_addresses(false, false, PAGE_SIZE, start_index)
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
        daemon::{
            client::{Lianad, Request},
            model::ListRevealedAddressesResult,
        },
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

    fn coin(address: &Address, sats: u64, n: u32, spending: bool) -> Coin {
        let mut coin = json!({
            "amount": sats,
            "outpoint": format!("{:064x}:{n}", 0xc0ffee),
            "address": address.to_string(),
            "block_height": 100,
            "derivation_index": 0,
            "is_immature": false,
            "is_change": false,
            "is_from_self": false,
        });
        if spending {
            coin["spend_info"] = json!({ "txid": format!("{:064x}", 0xdead), "height": null });
        }
        serde_json::from_value(coin).unwrap()
    }

    /// Indexes 5 (unused, a note), 4 (paid twice, still holds coins), 3
    /// (paid once, spent), 2 (unused) and 0 (never asked for).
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

    #[test]
    fn index_zero_is_listed_only_once_it_was_paid() {
        let wallet = wallet();
        assert!(list(&wallet).get(ChildNumber::from(0)).is_none());
        let paid = AddressList::from_revealed(vec![revealed(&wallet, 0, None, 1)]);
        assert!(paid.get(ChildNumber::from(0)).is_some());
    }

    #[test]
    fn used_and_unused_are_split_by_payments() {
        let wallet = wallet();
        let list = list(&wallet);
        let none = HashMap::new();
        assert_eq!(
            indexes(&visible(&list, &none, AddressTab::Unused, "")),
            vec![5, 2]
        );
        assert_eq!(
            indexes(&visible(&list, &none, AddressTab::Used, "")),
            vec![4, 3]
        );
    }

    #[test]
    fn a_payment_seen_since_the_list_loaded_makes_the_address_used() {
        let wallet = wallet();
        let list = list(&wallet);
        let holdings = holdings(&[coin(&address(&wallet, 2), 5_000, 0, false)]);
        assert_eq!(
            indexes(&visible(&list, &holdings, AddressTab::Unused, "")),
            vec![5]
        );
        assert_eq!(
            indexes(&visible(&list, &holdings, AddressTab::Used, "")),
            vec![4, 3, 2]
        );
    }

    #[test]
    fn search_reads_the_address_and_the_note_in_any_case() {
        let wallet = wallet();
        let list = list(&wallet);
        let none = HashMap::new();
        assert_eq!(
            indexes(&visible(&list, &none, AddressTab::Unused, "  invoice ")),
            vec![5]
        );
        let whole = address(&wallet, 2).to_string();
        let tail = &whole[whole.len() - 8..];
        assert_eq!(
            indexes(&visible(
                &list,
                &none,
                AddressTab::Unused,
                &tail.to_uppercase()
            )),
            vec![2]
        );
        // A search stays inside its tab.
        assert!(visible(&list, &none, AddressTab::Used, "invoice").is_empty());
        assert!(visible(&list, &none, AddressTab::Unused, "no such thing").is_empty());
        assert!(matches_search("bc1qabc", None, ""));
        assert!(!matches_search("bc1qabc", None, "xyz"));
    }

    #[test]
    fn balance_and_transaction_count_per_address() {
        let wallet = wallet();
        let list = list(&wallet);
        let four = address(&wallet, 4);
        let three = address(&wallet, 3);
        let holdings = holdings(&[
            coin(&four, 1_500_000, 0, false),
            coin(&four, 250_000, 1, false),
            // Being spent: paid the address, but no longer its balance.
            coin(&three, 40_000, 2, true),
        ]);
        assert_eq!(
            holdings.get(&four),
            Some(&Holding {
                balance: Amount::from_sat(1_750_000),
                coins: 2
            })
        );
        assert_eq!(
            holdings.get(&three),
            Some(&Holding {
                balance: Amount::ZERO,
                coins: 1
            })
        );
        let entry = |i: u32| list.get(ChildNumber::from(i)).unwrap();
        assert_eq!(
            entry(4).chip(holdings.get(&four)),
            Chip::Balance(Amount::from_sat(1_750_000))
        );
        assert_eq!(entry(3).chip(holdings.get(&three)), Chip::Transactions(1));
        assert_eq!(entry(5).chip(None), Chip::Transactions(0));
        // The daemon counted two payments; the coins left are fewer.
        assert_eq!(entry(4).tx_count(None), 2);
        // Three coins seen on an address the daemon counted two for.
        let more = Holding {
            balance: Amount::ZERO,
            coins: 3,
        };
        assert_eq!(entry(4).tx_count(Some(&more)), 3);
    }

    #[tokio::test]
    async fn the_page_loads_every_page_of_addresses_and_opens_one() {
        let wallet = wallet();
        let daemon = Daemon::new(vec![
            (
                Some(
                    json!({"method": "listrevealedaddresses", "params": [false, false, PAGE_SIZE, Option::<ChildNumber>::None]}),
                ),
                Ok(json!(ListRevealedAddressesResult {
                    addresses: vec![
                        revealed(&wallet, 5, Some("Invoice 114"), 0),
                        revealed(&wallet, 4, None, 2),
                    ],
                    continue_from: Some(ChildNumber::from(3)),
                })),
            ),
            (
                Some(
                    json!({"method": "listrevealedaddresses", "params": [false, false, PAGE_SIZE, Some(ChildNumber::from(3))]}),
                ),
                Ok(json!(ListRevealedAddressesResult {
                    addresses: vec![revealed(&wallet, 3, None, 1)],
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
        assert!(!panel.loading);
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
        let (entry, _) = sandbox.state().opened_entry().expect("the page is open");
        assert_eq!(entry.address, address(&wallet, 4));

        let sandbox = sandbox
            .update(
                client,
                &cache,
                Message::View(viewMessage::Addresses(AddressesMessage::Back)),
            )
            .await;
        assert!(sandbox.state().opened_entry().is_none());
        let _ = Option::<Request>::None;
    }

    #[tokio::test]
    async fn an_address_that_is_not_the_vaults_own_is_never_listed() {
        let wallet = wallet();
        let mut wrong = revealed(&wallet, 4, None, 0);
        wrong.address = address(&wallet, 9);
        let daemon = Daemon::new(vec![(
            Some(
                json!({"method": "listrevealedaddresses", "params": [false, false, PAGE_SIZE, Option::<ChildNumber>::None]}),
            ),
            Ok(json!(ListRevealedAddressesResult {
                addresses: vec![revealed(&wallet, 5, None, 0), wrong],
                continue_from: None,
            })),
        )]);
        let sandbox: Sandbox<AddressesPanel> = Sandbox::new(AddressesPanel::new(
            LianaDirectory::new(PathBuf::new()),
            wallet.clone(),
        ));
        let client = Arc::new(Lianad::new(daemon.run()));
        let sandbox = sandbox.load(client, &Cache::default(), wallet).await;
        assert!(sandbox.state().list.entries.is_empty());
        assert!(sandbox.state().warning.is_some());
    }
}
