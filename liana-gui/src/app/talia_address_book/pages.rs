//! Talia Desktop: the address book on Send (decided 2026-11-30): what Send
//! shows under a recipient's address, the book's own page (opened from the
//! address field's button) and the page an address is added or edited on.
//! The pages open from Send and go back to it, as on the iPhone; the drawing
//! is in app/view/address_book.rs, the storage in the parent module.
//!
//! The spent-coins check (`super::check`) runs for a Private Address when it
//! is saved and when it is on a recipient of Send; its answer lands in the
//! book, so the pages only ever draw the stored mark.

use std::path::PathBuf;

use iced::Task;
use liana::miniscript::bitcoin::Network;
use liana_ui::{component::form, widget::Element};

use super::{check, BookError, Category, Entry, Saved};
use crate::app::{
    cache::Cache, error::Error, menu::Menu, message::Message, used_addresses::UsedAddresses, view,
};

/// The recipient index the scanner is opened with for the Add address page.
pub const FORM_SCAN: usize = usize::MAX;

/// What the address book's controls ask for.
#[derive(Debug, Clone)]
pub enum Action {
    /// The book's page, opened for this recipient from its address field's
    /// button.
    SeeAll(usize),
    /// "Save address" under a recipient's address.
    SaveFromSend(String),
    /// A card of the book's page picked.
    PickFromBook(String),
    Back,
    Add,
    Edit(String),
    AskRemove(String),
    Remove,
    CancelRemove,
    Paste,
    Pasted(Option<String>),
    /// Something was typed in the empty address field: never taken, the
    /// field says to paste instead (decided 2026-11-30).
    Typed,
    Scan,
    ReplaceAddress,
    NameEdited(String),
    CategoryPicked(Category),
    Save,
    DismissNotice,
    /// A spent-coins check ended: read the book again.
    Checked,
}

/// What Send has to do after an action.
pub enum Outcome {
    Nothing,
    Task(Task<Message>),
    /// Put this address on the recipient at this index, as a paste does.
    Fill(usize, String),
    /// Open the scanner for the Add address page.
    Scan,
}

/// What Send shows under one recipient's address. Talia: never a list of
/// saved addresses (decided 2026-12-01): the book opens from the address
/// field's button.
pub enum OnRecipient<'a> {
    Nothing,
    /// The address is not saved: "Save address".
    Unsaved,
    /// The address is saved under this name.
    Saved {
        name: &'a str,
        spent: bool,
    },
}

/// The book as Send reads it: every entry the vault's network can pay.
#[derive(Debug, Clone, Default)]
pub struct BookOnSend {
    payable: Vec<Entry>,
    /// The book's file could not be read: Send offers nothing from it and
    /// nothing is saved over it.
    unreadable: bool,
}

impl BookOnSend {
    pub fn new(entries: &[Entry], network: Network) -> Self {
        Self {
            payable: super::entries_for_network(entries, network),
            unreadable: false,
        }
    }

    fn unreadable() -> Self {
        Self {
            unreadable: true,
            ..Default::default()
        }
    }

    pub fn on_recipient<'a>(&'a self, address: &form::Value<String>) -> OnRecipient<'a> {
        if self.unreadable || address.value.is_empty() || !address.valid {
            return OnRecipient::Nothing;
        }
        match super::find(&self.payable, &address.value) {
            Some(entry) => OnRecipient::Saved {
                name: &entry.name,
                spent: super::shows_spent_mark(entry),
            },
            None => OnRecipient::Unsaved,
        }
    }

    /// The saved entries of these recipients' addresses.
    fn saved_on<'a, 'b>(
        &'a self,
        addresses: impl IntoIterator<Item = &'b form::Value<String>>,
    ) -> Vec<&'a Entry> {
        addresses
            .into_iter()
            .filter(|a| a.valid && !a.value.is_empty())
            .filter_map(|a| super::find(&self.payable, &a.value))
            .collect()
    }
}

/// The page an address is added or edited on.
#[derive(Debug, Clone)]
pub struct Form {
    /// The entry being edited; None while adding.
    pub editing: Option<Entry>,
    pub address: form::Value<String>,
    pub name: form::Value<String>,
    pub category: Category,
    /// Opened by "Save address" on Send: Save and Back return there.
    from_send: bool,
}

impl Form {
    pub fn adding(address: Option<String>, network: Network, from_send: bool) -> Self {
        let mut form = Self {
            editing: None,
            address: form::Value::default(),
            name: form::Value::default(),
            // Private Address first, so forgetting to choose keeps the
            // stricter category.
            category: Category::Private,
            from_send,
        };
        if let Some(address) = address {
            form.set_address(&address, network);
        }
        form
    }

    pub fn editing(entry: Entry) -> Self {
        Self {
            address: form::Value {
                value: entry.address.clone(),
                warning: None,
                valid: true,
            },
            name: form::Value {
                value: entry.name.clone(),
                warning: None,
                valid: true,
            },
            category: entry.category,
            editing: Some(entry),
            from_send: false,
        }
    }

    /// What was pasted or scanned, read as Send reads it. An address of
    /// another network than the vault's is shown and refused.
    fn set_address(&mut self, raw: &str, network: Network) {
        self.address.warning = None;
        match super::normalise(raw) {
            Some(address) => {
                self.address.valid = super::fits_network(&address, network);
                self.address.value = address;
            }
            None => {
                self.address.value = raw.lines().next().unwrap_or("").trim().to_string();
                self.address.valid = self.address.value.is_empty();
            }
        }
    }

    /// Talia: a new entry never holds a used address of the vault: it would
    /// only ever be paid again (decided 2026-12-07). A saved entry's page
    /// keeps its address, which Send refuses when picked.
    fn refuse_used(&mut self, used: &UsedAddresses) {
        if self.editing.is_none() {
            used.refuse(&mut self.address);
        }
    }

    pub fn can_save(&self) -> bool {
        !self.address.value.is_empty()
            && self.address.valid
            && super::stored_name(&self.name.value).is_some()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Notice {
    AlreadySaved,
    NotSaved,
}

enum Page {
    List,
    Form(Box<Form>),
}

pub struct Book {
    network: Network,
    path: Option<PathBuf>,
    /// The vault's own Electrum server: None on Bitcoin Core and Liana
    /// Connect, where nothing is checked.
    server: Option<check::Server>,
    entries: Result<Vec<Entry>, BookError>,
    on_send: BookOnSend,
    /// The recipient a pick from the book's page fills.
    recipient: usize,
    page: Option<Page>,
    removing: Option<Entry>,
    notice: Option<Notice>,
    /// Talia: the vault's used addresses, never saved to pay (decided
    /// 2026-12-07).
    used: UsedAddresses,
}

impl Book {
    pub fn new(network: Network) -> Self {
        Self {
            network,
            path: None,
            server: None,
            entries: Ok(Vec::new()),
            on_send: BookOnSend::default(),
            recipient: 0,
            page: None,
            removing: None,
            notice: None,
            used: UsedAddresses::default(),
        }
    }

    /// The vault's used addresses: an open Add address page refuses its
    /// address at once if it is one.
    pub fn set_used(&mut self, used: &UsedAddresses) {
        self.used = used.clone();
        if let Some(Page::Form(form)) = &mut self.page {
            form.refuse_used(&self.used);
        }
    }

    /// The Add address page as opened, its address checked.
    fn adding(&self, address: Option<String>, from_send: bool) -> Page {
        let mut form = Form::adding(address, self.network, from_send);
        form.refuse_used(&self.used);
        Page::Form(Box::new(form))
    }

    /// Read the book's file the first time Send hears from the app, and
    /// again after `forget`.
    pub fn ensure_loaded(&mut self, cache: &Cache) {
        if self.path.is_none() {
            self.path = Some(super::path_in(cache.datadir_path.path()));
            self.read();
        }
    }

    /// Send was opened again: another vault may have changed the book.
    pub fn forget(&mut self) {
        if self.page.is_none() {
            self.path = None;
        }
    }

    /// The vault's own Electrum server, from the daemon's settings.
    pub fn set_server(&mut self, server: Option<check::Server>) {
        self.server = server;
    }

    fn read(&mut self) {
        let Some(path) = &self.path else { return };
        self.entries = super::load(path);
        // Found spent this session though the book could not be written.
        if let Ok(entries) = &mut self.entries {
            let session = check::session();
            for entry in entries.iter_mut().filter(|e| e.spent_seen_at.is_none()) {
                entry.spent_seen_at = session.spent_at(&entry.address);
            }
        }
        self.on_send = match &self.entries {
            Ok(entries) => BookOnSend::new(entries, self.network),
            Err(_) => BookOnSend::unreadable(),
        };
    }

    pub fn on_send(&self) -> &BookOnSend {
        &self.on_send
    }

    pub fn is_open(&self) -> bool {
        self.page.is_some()
    }

    /// The spent-coins check for the saved Private Addresses on Send's
    /// recipients, the first time each is shown this session.
    pub fn check_shown<'a>(
        &mut self,
        addresses: impl IntoIterator<Item = &'a form::Value<String>>,
    ) -> Task<Message> {
        let due = check::due(
            self.server.as_ref(),
            &mut check::session(),
            self.on_send.saved_on(addresses),
        );
        self.start_checks(due)
    }

    fn start_checks(&self, due: Vec<String>) -> Task<Message> {
        let (Some(server), Some(path)) = (&self.server, &self.path) else {
            return Task::none();
        };
        Task::batch(due.into_iter().map(|address| {
            Task::perform(
                check::run(server.clone(), path.clone(), address, self.network),
                |_| Message::View(view::Message::TaliaAddressBook(Action::Checked)),
            )
        }))
    }

    /// The scanner read an address for the Add address page.
    pub fn address_scanned(&mut self, address: &str) {
        if let Some(Page::Form(form)) = &mut self.page {
            if form.editing.is_none() {
                form.set_address(address, self.network);
                form.refuse_used(&self.used);
            }
        }
    }

    fn entry(&self, id: &str) -> Option<Entry> {
        self.entries
            .as_ref()
            .ok()
            .and_then(|list| list.iter().find(|e| e.id == id))
            .cloned()
    }

    pub fn update(&mut self, action: Action) -> Outcome {
        let Some(path) = self.path.clone() else {
            return Outcome::Nothing;
        };
        match action {
            Action::PickFromBook(address) => {
                // Used last, listed first. A book that cannot be written
                // still fills the address.
                let _ = super::mark_used(&path, &address, super::now_ms());
                self.read();
                self.page = None;
                return Outcome::Fill(self.recipient, address);
            }
            Action::SeeAll(index) => {
                self.recipient = index;
                self.read();
                self.page = Some(Page::List);
            }
            Action::SaveFromSend(address) => {
                self.page = Some(self.adding(Some(address), true));
            }
            Action::Back => {
                self.page = match self.page.take() {
                    Some(Page::Form(form)) if !form.from_send => Some(Page::List),
                    _ => None,
                };
            }
            Action::Add => {
                self.page = Some(self.adding(None, false));
            }
            Action::Edit(id) => {
                if let Some(entry) = self.entry(&id) {
                    self.page = Some(Page::Form(Box::new(Form::editing(entry))));
                }
            }
            Action::AskRemove(id) => self.removing = self.entry(&id),
            Action::CancelRemove => self.removing = None,
            Action::Remove => {
                if let Some(entry) = self.removing.take() {
                    if super::remove_entry(&path, &entry.id).is_err() {
                        self.notice = Some(Notice::NotSaved);
                    }
                    self.read();
                }
            }
            Action::Paste => {
                return Outcome::Task(iced::clipboard::read().map(|text| {
                    Message::View(view::Message::TaliaAddressBook(Action::Pasted(text)))
                }));
            }
            Action::Pasted(text) => {
                if let (Some(Page::Form(form)), Some(text)) = (&mut self.page, text) {
                    if form.editing.is_none() && !text.trim().is_empty() {
                        form.set_address(&text, self.network);
                        form.refuse_used(&self.used);
                    }
                }
            }
            Action::Typed => {
                if let Some(Page::Form(form)) = &mut self.page {
                    if form.editing.is_none() {
                        form.address = super::typed_address();
                    }
                }
            }
            Action::Scan => {
                if matches!(&self.page, Some(Page::Form(form)) if form.editing.is_none()) {
                    return Outcome::Scan;
                }
            }
            Action::ReplaceAddress => {
                if let Some(Page::Form(form)) = &mut self.page {
                    if form.editing.is_none() {
                        form.address = form::Value::default();
                    }
                }
            }
            Action::NameEdited(name) => {
                if let Some(Page::Form(form)) = &mut self.page {
                    form.name.value = name.chars().take(super::MAX_NAME_LENGTH).collect();
                }
            }
            Action::CategoryPicked(category) => {
                if let Some(Page::Form(form)) = &mut self.page {
                    form.category = category;
                }
            }
            Action::Save => {
                if let Some(saved) = self.save(&path) {
                    let due = check::due(self.server.as_ref(), &mut check::session(), [&saved]);
                    if !due.is_empty() {
                        return Outcome::Task(self.start_checks(due));
                    }
                }
            }
            Action::DismissNotice => self.notice = None,
            Action::Checked => {
                self.read();
                // The page of an entry that was just found spent says so.
                let fresh = match &self.page {
                    Some(Page::Form(form)) => form.editing.as_ref().and_then(|e| self.entry(&e.id)),
                    _ => None,
                };
                if let (Some(Page::Form(form)), Some(fresh)) = (&mut self.page, fresh) {
                    if let Some(editing) = &mut form.editing {
                        editing.spent_seen_at = fresh.spent_seen_at;
                    }
                }
            }
        }
        Outcome::Nothing
    }

    /// Save the open page's address; the entry as saved, when it was.
    fn save(&mut self, path: &std::path::Path) -> Option<Entry> {
        let Some(Page::Form(form)) = &self.page else {
            return None;
        };
        if !form.can_save() {
            return None;
        }
        let from_send = form.from_send;
        let editing = form.editing.is_some();
        let result = match &form.editing {
            Some(entry) => super::update_entry(path, &entry.id, &form.name.value, form.category)
                .map(|edited| edited.ok_or(())),
            None => super::save_address(
                path,
                &form.address.value,
                &form.name.value,
                form.category,
                super::now_ms(),
            )
            .map(|saved| match saved {
                Saved::New(entry) => Ok(entry),
                Saved::AlreadySaved(_) => Err(()),
            }),
        };
        let saved = match result {
            Ok(Ok(entry)) => {
                self.page = if from_send { None } else { Some(Page::List) };
                Some(entry)
            }
            Ok(Err(())) if !editing => {
                self.notice = Some(Notice::AlreadySaved);
                None
            }
            // The entry was removed meanwhile: back as before.
            Ok(Err(())) => {
                self.page = Some(Page::List);
                None
            }
            Err(_) => {
                self.notice = Some(Notice::NotSaved);
                None
            }
        };
        self.read();
        saved
    }

    /// The open page of the book, if one is open, in the app's frame with
    /// Send lit in the sidebar.
    pub fn view<'a>(
        &'a self,
        cache: &'a Cache,
        warning: Option<&'a Error>,
    ) -> Option<Element<'a, view::Message>> {
        let page = self.page.as_ref()?;
        let content = match page {
            Page::List => match &self.entries {
                Ok(entries) => view::address_book::book_page(
                    &super::sections(entries, self.network),
                    !entries.is_empty(),
                    self.network,
                ),
                Err(_) => view::address_book::unreadable_page(),
            },
            Page::Form(form) => view::address_book::form_page(form, cfg!(target_os = "macos")),
        };
        let page = view::dashboard(&Menu::CreateSpendTx, cache, warning, content);
        Some(if let Some(entry) = &self.removing {
            view::address_book::over(page, view::address_book::remove_dialog(&entry.name))
        } else if let Some(notice) = self.notice {
            view::address_book::over(page, view::address_book::notice_dialog(notice))
        } else {
            page
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use liana::miniscript::bitcoin::{hashes::Hash, Address, ScriptBuf, WPubkeyHash};

    fn made_up(network: Network, byte: u8) -> String {
        let script = ScriptBuf::new_p2wpkh(&WPubkeyHash::from_byte_array([byte; 20]));
        Address::from_script(&script, network).unwrap().to_string()
    }

    fn entry(address: &str, name: &str, category: Category, spent: bool) -> Entry {
        Entry {
            id: name.to_string(),
            address: address.to_string(),
            name: name.to_string(),
            category,
            network: super::super::family(address).unwrap(),
            created_at: 1,
            last_used_at: None,
            spent_seen_at: spent.then_some(2),
        }
    }

    fn value(address: &str, valid: bool) -> form::Value<String> {
        form::Value {
            value: address.to_string(),
            warning: None,
            valid,
        }
    }

    #[test]
    fn send_offers_the_save_link_or_the_saved_name() {
        let mum = made_up(Network::Bitcoin, 1);
        let exchange = made_up(Network::Bitcoin, 2);
        let test = made_up(Network::Testnet, 3);
        let other = made_up(Network::Bitcoin, 4);
        let entries = vec![
            entry(&mum, "Mum", Category::Private, true),
            entry(&exchange, "Exchange", Category::Exchange, true),
            entry(&test, "Test", Category::Private, false),
        ];
        let book = BookOnSend::new(&entries, Network::Bitcoin);

        // An empty address: nothing, no list of saved addresses (decided
        // 2026-12-01); the book opens from the address field's button.
        assert!(matches!(
            book.on_recipient(&value("", true)),
            OnRecipient::Nothing
        ));
        // A saved Private Address known to have spent coins says so.
        assert!(matches!(
            book.on_recipient(&value(&mum.to_uppercase(), true)),
            OnRecipient::Saved {
                name: "Mum",
                spent: true
            }
        ));
        // An Exchange Address never does.
        assert!(matches!(
            book.on_recipient(&value(&exchange, true)),
            OnRecipient::Saved {
                name: "Exchange",
                spent: false
            }
        ));
        // Not saved: "Save address". Not valid: nothing.
        assert!(matches!(
            book.on_recipient(&value(&other, true)),
            OnRecipient::Unsaved
        ));
        assert!(matches!(
            book.on_recipient(&value("hello", false)),
            OnRecipient::Nothing
        ));
        // A book that cannot be read offers nothing.
        assert!(matches!(
            BookOnSend::unreadable().on_recipient(&value(&mum, true)),
            OnRecipient::Nothing
        ));
    }

    #[test]
    fn a_private_address_is_checked_when_saved_and_on_send_with_electrum_only() {
        let dir = std::env::temp_dir().join(format!(
            "talia-book-pages-test-{}-{}",
            std::process::id(),
            super::super::now_ms()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        // Bytes no other test uses: the app's one session is shared.
        let mum = made_up(Network::Testnet, 0xa1);
        let shop = made_up(Network::Testnet, 0xa2);
        let server = check::Server {
            addr: "tcp://127.0.0.1:1".to_string(),
            validate_domain: true,
        };
        let mut book = Book::new(Network::Testnet4);
        book.path = Some(super::super::path_in(&dir));
        book.read();
        let save = |book: &mut Book, address: &str, name: &str, category| {
            book.update(Action::SaveFromSend(address.to_string()));
            book.update(Action::NameEdited(name.to_string()));
            book.update(Action::CategoryPicked(category));
            book.update(Action::Save)
        };

        // Bitcoin Core or Liana Connect: saved, nothing asked.
        assert!(matches!(
            save(&mut book, &mum, "Mum", Category::Private),
            Outcome::Nothing
        ));
        assert!(!book.is_open());
        // Electrum: an Exchange Address is never asked about.
        book.set_server(Some(server.clone()));
        assert!(matches!(
            save(&mut book, &shop, "Shop", Category::Exchange),
            Outcome::Nothing
        ));
        // A Private Address is, once saved (here: saved again from its page).
        let id = super::super::find(book.entries.as_ref().unwrap(), &mum)
            .unwrap()
            .id
            .clone();
        book.update(Action::Edit(id));
        assert!(matches!(book.update(Action::Save), Outcome::Task(_)));
        assert!(!check::session().begin(&server, &mum), "in flight");

        // On Send: the saved Private Address of a recipient, never the
        // Exchange one, and never without the vault's Electrum server.
        let shown = [value(&mum, true), value(&shop, true), value("", true)];
        let saved: Vec<&str> = book
            .on_send()
            .saved_on(&shown)
            .iter()
            .map(|e| e.address.as_str())
            .collect();
        assert_eq!(saved, [mum.as_str(), shop.as_str()]);
        let mut fresh = check::Session::default();
        assert_eq!(
            check::due(Some(&server), &mut fresh, book.on_send().saved_on(&shown)),
            [mum.clone()]
        );
        assert!(check::due(None, &mut fresh, book.on_send().saved_on(&shown)).is_empty());

        // Found spent: once the book is read again, Send shows the mark.
        assert!(matches!(
            book.on_send().on_recipient(&value(&mum, true)),
            OnRecipient::Saved { spent: false, .. }
        ));
        super::super::mark_spent(book.path.as_ref().unwrap(), &mum, 5).unwrap();
        book.update(Action::Checked);
        assert!(matches!(
            book.on_send().on_recipient(&value(&mum, true)),
            OnRecipient::Saved { spent: true, .. }
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_add_page_refuses_an_address_of_another_network() {
        let main = made_up(Network::Bitcoin, 1);
        let test = made_up(Network::Testnet, 1);
        let mut form = Form::adding(
            Some(format!("bitcoin:{main}?amount=1")),
            Network::Bitcoin,
            true,
        );
        assert_eq!(form.address.value, main);
        assert!(form.address.valid);
        assert!(!form.can_save(), "a name is still missing");
        form.name.value = "Mum".to_string();
        assert!(form.can_save());
        assert_eq!(form.category, Category::Private);

        let form = Form::adding(Some(test.clone()), Network::Bitcoin, false);
        assert_eq!(form.address.value, test);
        assert!(!form.address.valid);
        assert!(!form.can_save());

        let mut form = Form::adding(Some("hello".to_string()), Network::Bitcoin, false);
        assert!(!form.address.valid);
        form.name.value = "x".to_string();
        assert!(!form.can_save());
    }

    /// Talia: no used address of the vault is saved to pay (decided
    /// 2026-12-07); its unused ones may be.
    #[test]
    fn the_add_page_refuses_a_used_address_of_the_vault() {
        let used_address = made_up(Network::Testnet, 0xb1);
        let unused_address = made_up(Network::Testnet, 0xb2);
        let coin: crate::daemon::model::Coin = serde_json::from_value(serde_json::json!({
            "amount": 10_000,
            "outpoint": format!("{:064x}:0", 0xb1),
            "address": used_address,
            "block_height": 100,
            "derivation_index": 1,
            "is_immature": false,
            "is_change": false,
            "is_from_self": false,
            "spend_info": { "txid": format!("{:064x}", 0xb2), "height": 101 },
        }))
        .unwrap();
        let used = UsedAddresses::from_coins(&[coin]);
        let mut book = Book::new(Network::Testnet4);
        // Never written: a refused page saves nothing.
        book.path = Some(std::env::temp_dir().join("talia-book-used-never-written"));
        book.set_used(&used);
        let form = |book: &Book| match &book.page {
            Some(Page::Form(form)) => form.as_ref().clone(),
            _ => panic!("the Add address page is open"),
        };

        // From Send: refused, the reason under the field.
        book.update(Action::SaveFromSend(used_address.to_uppercase()));
        book.update(Action::NameEdited("Old deposit".to_string()));
        assert!(!form(&book).address.valid);
        assert_eq!(
            form(&book).address.warning,
            Some(crate::t!("talia-address-used"))
        );
        assert!(!form(&book).can_save());
        assert!(matches!(book.update(Action::Save), Outcome::Nothing));
        assert!(book.is_open(), "still on the page");

        // Pasted on the Add address page: the same. An unused one is fine.
        book.update(Action::Back);
        book.update(Action::Add);
        book.update(Action::Pasted(Some(used_address.clone())));
        assert!(!form(&book).address.valid);
        book.update(Action::Pasted(Some(unused_address.clone())));
        assert!(form(&book).address.valid);
        assert_eq!(form(&book).address.warning, None);

        // The list read while the page is open refuses it at once.
        let mut fresh = Book::new(Network::Testnet4);
        fresh.path = book.path.clone();
        fresh.update(Action::Add);
        fresh.update(Action::Pasted(Some(used_address.clone())));
        assert!(form(&fresh).address.valid);
        fresh.set_used(&used);
        assert!(!form(&fresh).address.valid);
    }
}
