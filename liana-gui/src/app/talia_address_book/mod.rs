//! Talia Desktop: the address book, addresses a client saved to pay again
//! (decided 2026-11-30), as Talia for iPhone keeps it.
//!
//! Each address sits under one of two categories, "Private Address" and
//! "Exchange Address". A Private Address known to have spent coins carries
//! the gold "Has spent coins before" mark; an Exchange Address never does,
//! because an exchange reuses its deposit addresses by design.
//!
//! Storage: ONE file for the whole app, `talia-address-book.json` in the
//! app's data folder, readable by its owner only. It is not per vault and it
//! is in no vault's backup or export. The book itself is never sent anywhere;
//! only the spent-coins check (`check`) names a saved Private Address to the
//! vault's own Electrum server, when the client saves that address or puts it
//! on Send, never in the background (decided 2026-12-01). Every change
//! reads the whole file and writes it back (a new file moved into place, so a
//! crash never leaves half a book). A file that is there but cannot be read
//! as a book is an ERROR, never an empty book, so nothing is written over it.
//!
//! Entries: one per address. The address is kept bare and normalised
//! (`normalise`: no "bitcoin:" link, no amount, a bech32 address in lower
//! case), the name trimmed and at most `MAX_NAME_LENGTH` characters. An
//! entry's network is its address's own (`Family`); Send lists only the
//! entries the sending vault's network can pay (`entries_for_network`).
//!
//! The mark: `spent_seen_at`, set by the spent-coins check (`check`) when the
//! vault's own Electrum server shows a saved Private Address has spent
//! coins, and kept once known. An address without the mark is never called
//! safe.

pub mod check;
pub mod pages;

use std::{
    io::Write,
    path::{Path, PathBuf},
    str::FromStr,
};

use liana::miniscript::bitcoin::{address::NetworkUnchecked, Address, Network};
use serde::{Deserialize, Serialize};

use crate::app::talia_send_scan;

/// The book's file in the app's data folder.
pub const FILE_NAME: &str = "talia-address-book.json";
/// The file's format.
const VERSION: u32 = 1;
/// The longest name, as on the iPhone.
pub const MAX_NAME_LENGTH: usize = 14;

/// `Private`: the category the spent-coins mark is for. `Exchange`: never
/// marked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Category {
    Private,
    Exchange,
}

/// In the order the book's sections are drawn.
pub const CATEGORIES: [Category; 2] = [Category::Private, Category::Exchange];

/// The network an address is for, as the address itself says it: a test
/// address is the same on every test network.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Family {
    Bitcoin,
    Test,
    Regtest,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Entry {
    pub id: String,
    /// Bare and normalised (`normalise`); one entry per address.
    pub address: String,
    /// Trimmed, never empty, at most `MAX_NAME_LENGTH` characters.
    pub name: String,
    pub category: Category,
    /// The address's own network.
    pub network: Family,
    /// Milliseconds since 1970.
    pub created_at: u64,
    /// When it was last put on Send from the book, if ever.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_used_at: Option<u64>,
    /// When it was first found to have spent coins. Kept once known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spent_seen_at: Option<u64>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct BookFile {
    version: u32,
    entries: Vec<Entry>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BookError {
    /// The file is there but is not a book: nothing may be written over it.
    Unreadable,
    /// The file could not be written.
    NotSaved,
    /// The text holds no Bitcoin address.
    NotAnAddress,
    /// Nothing is left of the name.
    NoName,
}

/// What Save did: the new entry, or the one already saved for that address
/// (nothing written then).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Saved {
    New(Entry),
    AlreadySaved(Entry),
}

// ─── pure ───────────────────────────────────────────────────────────────────

fn parse(address: &str) -> Option<Address<NetworkUnchecked>> {
    Address::<NetworkUnchecked>::from_str(address).ok()
}

/// The network an address is for. A test address is tried before regtest,
/// whose older address forms look the same.
pub fn family(address: &str) -> Option<Family> {
    let parsed = parse(address)?;
    if parsed.is_valid_for_network(Network::Bitcoin) {
        Some(Family::Bitcoin)
    } else if parsed.is_valid_for_network(Network::Testnet) {
        Some(Family::Test)
    } else if parsed.is_valid_for_network(Network::Regtest) {
        Some(Family::Regtest)
    } else {
        None
    }
}

/// Can a vault on `network` pay this address?
pub fn fits_network(address: &str, network: Network) -> bool {
    parse(address).is_some_and(|a| a.is_valid_for_network(network))
}

/// The address as the book keeps it, or None when `raw` holds no Bitcoin
/// address: spaces and line breaks taken out, a "bitcoin:" link read down to
/// its address (its amount and the rest dropped), a bech32 address in lower
/// case. The same reading Send gives a paste, so an address on Send and its
/// saved entry always compare equal.
pub fn normalise(raw: &str) -> Option<String> {
    let bare: String = raw.chars().filter(|c| !c.is_whitespace()).collect();
    let payment = talia_send_scan::read_payment(&bare)?;
    family(&payment.address)?;
    Some(payment.address)
}

/// An empty address field that says to paste instead of typing: what Send
/// and the Add address page show after a key is typed in it (decided
/// 2026-11-30). Pasting is safer: a typed address can carry a slip.
pub fn typed_address() -> liana_ui::component::form::Value<String> {
    liana_ui::component::form::Value {
        value: String::new(),
        warning: Some(crate::t!("talia-address-paste-only")),
        valid: false,
    }
}

/// The entry saved for this address (any spelling of it), if any.
pub fn find<'a>(list: &'a [Entry], address: &str) -> Option<&'a Entry> {
    let wanted = normalise(address)?;
    list.iter().find(|e| e.address == wanted)
}

/// The entries a vault on `network` can pay.
pub fn entries_for_network(list: &[Entry], network: Network) -> Vec<Entry> {
    list.iter()
        .filter(|e| fits_network(&e.address, network))
        .cloned()
        .collect()
}

/// Most recently used first, then the newest; the book's order everywhere.
fn by_recent_use(a: &Entry, b: &Entry) -> std::cmp::Ordering {
    b.last_used_at
        .cmp(&a.last_used_at)
        .then(b.created_at.cmp(&a.created_at))
        .then(a.id.cmp(&b.id))
}

/// One section of the Address book page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub category: Category,
    pub entries: Vec<Entry>,
}

/// The page's sections: Private Address, then Exchange Address, each in the
/// book's order, a section with no entries left out. Only entries the vault
/// on `network` can pay are listed.
pub fn sections(list: &[Entry], network: Network) -> Vec<Section> {
    let shown = entries_for_network(list, network);
    CATEGORIES
        .iter()
        .map(|category| {
            let mut entries: Vec<Entry> = shown
                .iter()
                .filter(|e| e.category == *category)
                .cloned()
                .collect();
            entries.sort_by(by_recent_use);
            Section {
                category: *category,
                entries,
            }
        })
        .filter(|s| !s.entries.is_empty())
        .collect()
}

/// The address as a row shows it: its first 10 and last 8 characters around
/// "…", so the start and the end a client compares are always whole.
pub fn short_address(address: &str) -> String {
    let chars: Vec<char> = address.chars().collect();
    if chars.len() > 19 {
        let head: String = chars[..10].iter().collect();
        let tail: String = chars[chars.len() - 8..].iter().collect();
        format!("{head}…{tail}")
    } else {
        address.to_string()
    }
}

/// Does this entry carry "Has spent coins before"? A Private Address found
/// spent; an Exchange Address never.
pub fn shows_spent_mark(entry: &Entry) -> bool {
    entry.category == Category::Private && entry.spent_seen_at.is_some()
}

/// The name as stored: trimmed and cut to `MAX_NAME_LENGTH`; None when
/// nothing is left of it.
pub fn stored_name(name: &str) -> Option<String> {
    let fitted: String = name.trim().chars().take(MAX_NAME_LENGTH).collect();
    let fitted = fitted.trim_end().to_string();
    (!fitted.is_empty()).then_some(fitted)
}

fn is_entry(entry: &Entry) -> bool {
    !entry.id.is_empty()
        && normalise(&entry.address).as_deref() == Some(entry.address.as_str())
        && family(&entry.address) == Some(entry.network)
        && !entry.name.trim().is_empty()
}

/// The file's text as entries; an error for anything else.
pub fn parse_book(raw: &str) -> Result<Vec<Entry>, BookError> {
    let file: BookFile = serde_json::from_str(raw).map_err(|_| BookError::Unreadable)?;
    if file.version != VERSION || !file.entries.iter().all(is_entry) {
        return Err(BookError::Unreadable);
    }
    Ok(file.entries)
}

fn new_entry_id(now: u64, list: &[Entry]) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    let mut n = 0u32;
    loop {
        let id = format!("ab_{now:x}_{:08x}", nanos.wrapping_add(n));
        if !list.iter().any(|e| e.id == id) {
            return id;
        }
        n += 1;
    }
}

/// Milliseconds since 1970, now.
pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

// ─── the file ───────────────────────────────────────────────────────────────

/// Where the book is kept under the app's data folder.
pub fn path_in(datadir: &Path) -> PathBuf {
    datadir.join(FILE_NAME)
}

/// Every saved entry, in the stored order. No file yet is an empty book; a
/// file that cannot be read as a book is an error, never an empty book.
pub fn load(path: &Path) -> Result<Vec<Entry>, BookError> {
    match std::fs::read_to_string(path) {
        Ok(raw) => parse_book(&raw),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(_) => Err(BookError::Unreadable),
    }
}

/// Talia: the names the book gives addresses, by address, for a
/// transaction's diagram (decided 2026-12-01). Read again only when the file
/// changed since, so a page can ask on every frame; no book, or one that
/// cannot be read, names nothing.
pub fn names(datadir: &Path) -> std::sync::Arc<std::collections::HashMap<String, String>> {
    use std::{
        collections::HashMap,
        sync::{Arc, Mutex},
        time::SystemTime,
    };
    type Read = (PathBuf, Option<SystemTime>, Arc<HashMap<String, String>>);
    static LAST: Mutex<Option<Read>> = Mutex::new(None);
    let path = path_in(datadir);
    let modified = std::fs::metadata(&path)
        .and_then(|meta| meta.modified())
        .ok();
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((read, at, names)) = last.as_ref() {
        if *read == path && *at == modified {
            return names.clone();
        }
    }
    let names: HashMap<String, String> = load(&path)
        .unwrap_or_default()
        .into_iter()
        .map(|entry| (entry.address, entry.name))
        .collect();
    let names = Arc::new(names);
    *last = Some((path, modified, names.clone()));
    names
}

fn write(path: &Path, list: &[Entry]) -> Result<(), BookError> {
    let file = BookFile {
        version: VERSION,
        entries: list.to_vec(),
    };
    let text = serde_json::to_string_pretty(&file).map_err(|_| BookError::NotSaved)?;
    let tmp = path.with_extension("json.tmp");
    let write_tmp = || -> std::io::Result<()> {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut out = options.open(&tmp)?;
        #[cfg(unix)]
        {
            // A file left over from an earlier try keeps its old rights.
            use std::os::unix::fs::PermissionsExt;
            out.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        }
        out.write_all(text.as_bytes())?;
        out.sync_all()?;
        std::fs::rename(&tmp, path)
    };
    write_tmp().map_err(|_| {
        let _ = std::fs::remove_file(&tmp);
        BookError::NotSaved
    })
}

/// One change: read the whole book, `edit` it, and write it back only when
/// `edit` hands a new list.
fn change<T>(
    path: &Path,
    edit: impl FnOnce(Vec<Entry>) -> (Option<Vec<Entry>>, T),
) -> Result<T, BookError> {
    let (list, result) = edit(load(path)?);
    if let Some(list) = list {
        write(path, &list)?;
    }
    Ok(result)
}

/// Save an address. One entry per address: an address already in the book
/// (in any spelling) comes back as `AlreadySaved` and nothing changes.
pub fn save_address(
    path: &Path,
    address: &str,
    name: &str,
    category: Category,
    now: u64,
) -> Result<Saved, BookError> {
    let address = normalise(address).ok_or(BookError::NotAnAddress)?;
    let network = family(&address).ok_or(BookError::NotAnAddress)?;
    let name = stored_name(name).ok_or(BookError::NoName)?;
    change(path, |mut list| {
        if let Some(known) = list.iter().find(|e| e.address == address) {
            return (None, Saved::AlreadySaved(known.clone()));
        }
        let entry = Entry {
            id: new_entry_id(now, &list),
            address,
            name,
            category,
            network,
            created_at: now,
            last_used_at: None,
            spent_seen_at: None,
        };
        list.insert(0, entry.clone());
        (Some(list), Saved::New(entry))
    })
}

/// Edit an entry's name and category in one write. The address itself never
/// changes (a different address is a new entry), and what is known about its
/// spent coins stays with it. None when the entry is gone.
pub fn update_entry(
    path: &Path,
    id: &str,
    name: &str,
    category: Category,
) -> Result<Option<Entry>, BookError> {
    let name = stored_name(name).ok_or(BookError::NoName)?;
    change(path, |mut list| {
        let Some(entry) = list.iter_mut().find(|e| e.id == id) else {
            return (None, None);
        };
        if entry.name == name && entry.category == category {
            return (None, Some(entry.clone()));
        }
        entry.name = name;
        entry.category = category;
        let changed = entry.clone();
        (Some(list), Some(changed))
    })
}

/// Remove an entry. True when it was there.
pub fn remove_entry(path: &Path, id: &str) -> Result<bool, BookError> {
    change(path, |list| {
        let before = list.len();
        let rest: Vec<Entry> = list.into_iter().filter(|e| e.id != id).collect();
        if rest.len() == before {
            (None, false)
        } else {
            (Some(rest), true)
        }
    })
}

/// A saved address was put on Send: it moves to the top of its section of
/// the book's page.
/// None when the address is not saved (nothing written then).
pub fn mark_used(path: &Path, address: &str, now: u64) -> Result<Option<Entry>, BookError> {
    let Some(wanted) = normalise(address) else {
        return Ok(None);
    };
    change(path, |mut list| {
        let Some(entry) = list.iter_mut().find(|e| e.address == wanted) else {
            return (None, None);
        };
        entry.last_used_at = Some(now);
        let used = entry.clone();
        (Some(list), Some(used))
    })
}

/// The check found this address has spent coins: kept as `spent_seen_at`,
/// the first time only. None when the address is not saved (nothing written
/// then).
pub fn mark_spent(path: &Path, address: &str, now: u64) -> Result<Option<Entry>, BookError> {
    let Some(wanted) = normalise(address) else {
        return Ok(None);
    };
    change(path, |mut list| {
        let Some(entry) = list.iter_mut().find(|e| e.address == wanted) else {
            return (None, None);
        };
        if entry.spent_seen_at.is_some() {
            return (None, Some(entry.clone()));
        }
        entry.spent_seen_at = Some(now);
        let marked = entry.clone();
        (Some(list), Some(marked))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A made-up address: fixed bytes, no one's coins.
    fn made_up(network: Network, byte: u8) -> String {
        use liana::miniscript::bitcoin::{hashes::Hash, ScriptBuf, WPubkeyHash};
        let mut bytes = [0u8; 20];
        for (i, b) in bytes.iter_mut().enumerate() {
            *b = byte.wrapping_add(i as u8);
        }
        let script = ScriptBuf::new_p2wpkh(&WPubkeyHash::from_byte_array(bytes));
        Address::from_script(&script, network).unwrap().to_string()
    }

    fn book() -> (tempdir::Dir, PathBuf) {
        let dir = tempdir::Dir::new();
        let path = path_in(&dir.0);
        (dir, path)
    }

    /// A folder of its own under the system's temp folder, removed on drop.
    mod tempdir {
        use std::path::PathBuf;
        pub struct Dir(pub PathBuf);
        impl Dir {
            pub fn new() -> Self {
                let nanos = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos();
                // Tests run side by side in one process and the clock can
                // repeat, so each folder also takes its own number.
                static NEXT: std::sync::atomic::AtomicUsize =
                    std::sync::atomic::AtomicUsize::new(0);
                let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let dir = std::env::temp_dir().join(format!(
                    "talia-book-test-{}-{nanos}-{n}",
                    std::process::id()
                ));
                std::fs::create_dir_all(&dir).unwrap();
                Self(dir)
            }
        }
        impl Drop for Dir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
    }

    #[test]
    fn an_address_says_its_own_network() {
        assert_eq!(family(&made_up(Network::Bitcoin, 0)), Some(Family::Bitcoin));
        assert_eq!(family(&made_up(Network::Testnet, 0)), Some(Family::Test));
        assert_eq!(family(&made_up(Network::Signet, 0)), Some(Family::Test));
        assert_eq!(family(&made_up(Network::Regtest, 0)), Some(Family::Regtest));
        assert_eq!(family("not an address"), None);
    }

    #[test]
    fn an_address_is_kept_bare_and_in_lower_case() {
        let main_a = made_up(Network::Bitcoin, 0);
        assert_eq!(normalise(&main_a).as_deref(), Some(main_a.as_str()));
        assert_eq!(
            normalise(&format!("  {}\n", main_a.to_uppercase())).as_deref(),
            Some(main_a.as_str())
        );
        assert_eq!(
            normalise(&format!("bitcoin:{main_a}?amount=0.5&label=Rent")).as_deref(),
            Some(main_a.as_str())
        );
        assert_eq!(normalise("hello"), None);
        assert_eq!(normalise(""), None);
    }

    #[test]
    fn a_book_is_saved_read_back_and_owner_only() {
        let main_a = made_up(Network::Bitcoin, 0);
        let (_dir, path) = book();
        assert_eq!(load(&path), Ok(vec![]));
        let saved = save_address(&path, &main_a, "  Mum  ", Category::Private, 1_000).unwrap();
        let Saved::New(entry) = saved else {
            panic!("a new address is saved");
        };
        assert_eq!(entry.name, "Mum");
        assert_eq!(entry.network, Family::Bitcoin);
        assert_eq!(load(&path), Ok(vec![entry.clone()]));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        // The same address again, in another spelling: nothing changes.
        let again = save_address(
            &path,
            &format!("bitcoin:{}", main_a.to_uppercase()),
            "Other",
            Category::Exchange,
            2_000,
        );
        assert_eq!(again, Ok(Saved::AlreadySaved(entry.clone())));
        assert_eq!(load(&path).unwrap().len(), 1);
    }

    #[test]
    fn a_save_needs_an_address_and_a_name() {
        let main_a = made_up(Network::Bitcoin, 0);
        let (_dir, path) = book();
        assert_eq!(
            save_address(&path, "hello", "Mum", Category::Private, 1),
            Err(BookError::NotAnAddress)
        );
        assert_eq!(
            save_address(&path, &main_a, "   ", Category::Private, 1),
            Err(BookError::NoName)
        );
        assert!(!path.exists());
        assert_eq!(
            stored_name("A name that is far too long").as_deref(),
            Some("A name that is")
        );
    }

    #[test]
    fn a_file_that_is_no_book_is_never_written_over() {
        let main_a = made_up(Network::Bitcoin, 0);
        let (_dir, path) = book();
        for bad in [
            "not json",
            "[]",
            r#"{"version":2,"entries":[]}"#,
            r#"{"version":1,"entries":[{"id":"x","address":"hello","name":"n","category":"private","network":"bitcoin","createdAt":1}]}"#,
        ] {
            std::fs::write(&path, bad).unwrap();
            assert_eq!(load(&path), Err(BookError::Unreadable));
            assert_eq!(
                save_address(&path, &main_a, "Mum", Category::Private, 1),
                Err(BookError::Unreadable)
            );
            assert_eq!(std::fs::read_to_string(&path).unwrap(), bad);
        }
        // An entry filed under a network that is not its address's own.
        let wrong = format!(
            r#"{{"version":1,"entries":[{{"id":"x","address":"{main_a}","name":"n","category":"private","network":"test","createdAt":1}}]}}"#
        );
        assert_eq!(parse_book(&wrong), Err(BookError::Unreadable));
    }

    #[test]
    fn the_book_lists_only_what_the_vaults_network_can_pay() {
        let main_a = made_up(Network::Bitcoin, 0);
        let main_b = made_up(Network::Bitcoin, 0x40);
        let test_a = made_up(Network::Testnet, 0);
        let (_dir, path) = book();
        save_address(&path, &main_a, "Mum", Category::Private, 1).unwrap();
        save_address(&path, &test_a, "Test", Category::Private, 2).unwrap();
        save_address(&path, &main_b, "Exchange", Category::Exchange, 3).unwrap();
        let list = load(&path).unwrap();

        let names =
            |entries: Vec<Entry>| -> Vec<String> { entries.into_iter().map(|e| e.name).collect() };
        assert_eq!(
            names(entries_for_network(&list, Network::Bitcoin)),
            ["Exchange", "Mum"]
        );
        // One test address pays on every test network, and never on Bitcoin.
        for network in [Network::Testnet, Network::Testnet4, Network::Signet] {
            assert_eq!(names(entries_for_network(&list, network)), ["Test"]);
        }
        assert!(entries_for_network(&list, Network::Regtest).is_empty());

        // The page: Private Address first, then Exchange Address.
        let page = sections(&list, Network::Bitcoin);
        assert_eq!(
            page.iter().map(|s| s.category).collect::<Vec<_>>(),
            [Category::Private, Category::Exchange]
        );
        assert_eq!(
            sections(&list, Network::Testnet4)
                .iter()
                .map(|s| s.category)
                .collect::<Vec<_>>(),
            [Category::Private]
        );
    }

    #[test]
    fn a_used_address_moves_to_the_top() {
        let main_a = made_up(Network::Bitcoin, 0);
        let main_b = made_up(Network::Bitcoin, 0x40);
        let test_a = made_up(Network::Testnet, 0);
        let (_dir, path) = book();
        save_address(&path, &main_a, "Mum", Category::Private, 1).unwrap();
        save_address(&path, &main_b, "Dad", Category::Private, 2).unwrap();
        // The newest first until one is used.
        let first = |path: &Path| {
            sections(&load(path).unwrap(), Network::Bitcoin)[0].entries[0]
                .name
                .clone()
        };
        assert_eq!(first(&path), "Dad");
        assert_eq!(
            mark_used(&path, &main_a.to_uppercase(), 10)
                .unwrap()
                .map(|e| e.name),
            Some("Mum".to_string())
        );
        assert_eq!(first(&path), "Mum");
        assert_eq!(mark_used(&path, &test_a, 11), Ok(None));
    }

    #[test]
    fn an_entry_is_edited_and_removed_but_its_address_stays() {
        let main_a = made_up(Network::Bitcoin, 0);
        let (_dir, path) = book();
        let Saved::New(entry) = save_address(&path, &main_a, "Mum", Category::Private, 1).unwrap()
        else {
            panic!()
        };
        let edited = update_entry(&path, &entry.id, "Mother", Category::Exchange)
            .unwrap()
            .unwrap();
        assert_eq!(edited.name, "Mother");
        assert_eq!(edited.category, Category::Exchange);
        assert_eq!(edited.address, entry.address);
        assert_eq!(
            update_entry(&path, &entry.id, " ", Category::Exchange),
            Err(BookError::NoName)
        );
        assert_eq!(
            update_entry(&path, "gone", "x", Category::Private),
            Ok(None)
        );
        assert_eq!(remove_entry(&path, &entry.id), Ok(true));
        assert_eq!(remove_entry(&path, &entry.id), Ok(false));
        assert_eq!(load(&path), Ok(vec![]));
    }

    #[test]
    fn the_spent_mark_is_for_a_private_address_only() {
        let main_a = made_up(Network::Bitcoin, 0);
        let mut entry = Entry {
            id: "a".into(),
            address: main_a.clone(),
            name: "Mum".into(),
            category: Category::Private,
            network: Family::Bitcoin,
            created_at: 1,
            last_used_at: None,
            spent_seen_at: None,
        };
        assert!(!shows_spent_mark(&entry));
        entry.spent_seen_at = Some(5);
        assert!(shows_spent_mark(&entry));
        entry.category = Category::Exchange;
        assert!(!shows_spent_mark(&entry));
        // The mark survives the file.
        let text = serde_json::to_string(&BookFile {
            version: VERSION,
            entries: vec![entry.clone()],
        })
        .unwrap();
        assert_eq!(parse_book(&text), Ok(vec![entry]));
    }

    #[test]
    fn a_row_shows_an_address_by_its_two_ends() {
        let address = made_up(Network::Bitcoin, 0);
        let short = short_address(&address);
        assert_eq!(short.chars().count(), 19);
        assert!(address.starts_with(short.split('…').next().unwrap()));
        assert!(address.ends_with(short.split('…').nth(1).unwrap()));
        assert_eq!(short_address("bc1qshort"), "bc1qshort");
    }
}
