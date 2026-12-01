//! Talia Desktop: the address book's spent-coins check (decided 2026-11-30),
//! as Talia for iPhone runs it: has a saved Private Address spent coins
//! before?
//!
//! - Only the vault's OWN Electrum server is asked, at the address and with
//!   the certificate check the vault itself uses (`server_of`). A vault on
//!   Bitcoin Core, on Liana Connect or run by a separate daemon has no such
//!   server here: nothing is asked and nothing is shown.
//! - Only a Private Address is asked about, and only while it is not known
//!   as spent; an Exchange Address never is (`due`).
//! - Only when the client saves the address or puts it on Send, never in the
//!   background and never the whole book (decided 2026-12-01).
//! - At most once per app session per address and server (`Session`): an
//!   answer is final for the session; a failed try (an error, a timeout) is
//!   not an answer, so the next time the address is saved or shown on Send
//!   it may be asked again.
//! - The rule (`verdict`): the address's history and the coins it holds now,
//!   two sets of transaction IDs. A CONFIRMED history transaction that holds
//!   none of the address's coins now has spent one of them, or spent from
//!   it: SPENT. A mempool entry proves nothing, because it can be gone
//!   between the two questions.
//! - What the client sees: the gold "Has spent coins before" once the
//!   address is found spent (kept as `spent_seen_at` in the book), and
//!   nothing at all otherwise: not while asking, not on an error, never a
//!   "safe" claim (a personal server may index only its own wallets).
//! - A few seconds at most, off the UI thread: an answer later than
//!   `DEADLINE` is an error and is not used.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    str::FromStr,
    sync::{LazyLock, Mutex},
    time::{Duration, Instant},
};

use liana::miniscript::bitcoin::{address::NetworkUnchecked, Address, Network, Script, Txid};
use lianad::config::BitcoinBackend;

use super::{Category, Entry};

/// How long one socket step (connecting, one question) may take.
const SOCKET_TIMEOUT_SECS: u8 = 4;
/// How long the whole check may take, connecting included.
pub const DEADLINE: Duration = Duration::from_secs(6);

/// The vault's own Electrum server, as the vault reaches it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Server {
    /// As the vault's settings keep it: "ssl://host:port", "tcp://host:port"
    /// or "host:port".
    pub addr: String,
    /// The vault's own setting for checking the server's certificate.
    pub validate_domain: bool,
}

/// The vault's own Electrum server, from its daemon's settings. None for
/// Bitcoin Core, and for no settings at all (Liana Connect, a separate
/// daemon): no check then.
pub fn server_of(backend: Option<&BitcoinBackend>) -> Option<Server> {
    match backend? {
        BitcoinBackend::Electrum(config) => Some(Server {
            addr: config.addr.clone(),
            validate_domain: config.validate_domain,
        }),
        BitcoinBackend::Bitcoind(_) => None,
    }
}

/// What the server's facts say. "Nothing found" is never "safe".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Spent,
    NothingFound,
}

/// The check could not be made: shown as nothing at all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckError {
    /// The address is not one the vault's network can pay.
    NotForThisVault,
    /// The server could not be reached or did not answer.
    Server(String),
    /// The answer came later than `DEADLINE`.
    TimedOut,
}

/// One entry of an address's history: its transaction and Electrum's height
/// (the block's height once confirmed, 0 or -1 while in the mempool).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HistoryItem {
    pub txid: Txid,
    pub height: i32,
}

/// The two questions the vault's server answers.
pub trait Lookup {
    /// Every transaction that paid or spent from the script.
    fn history(&self, script: &Script) -> Result<Vec<HistoryItem>, CheckError>;
    /// The transactions of the coins the script holds now.
    fn unspent(&self, script: &Script) -> Result<Vec<Txid>, CheckError>;
}

/// The rule, from two sets of transaction IDs (see the top of this file).
pub fn verdict(history: &[HistoryItem], unspent: &[Txid]) -> Answer {
    let held: HashSet<&Txid> = unspent.iter().collect();
    if history
        .iter()
        .any(|item| item.height > 0 && !held.contains(&item.txid))
    {
        Answer::Spent
    } else {
        Answer::NothingFound
    }
}

/// Ask `lookup` about `address`: its history FIRST, then the coins it holds
/// now, so a coin spent in between still reads as spent.
pub fn ask(
    lookup: &impl Lookup,
    address: &str,
    network: Network,
    deadline: Instant,
) -> Result<Answer, CheckError> {
    let script = Address::<NetworkUnchecked>::from_str(address)
        .ok()
        .and_then(|a| a.require_network(network).ok())
        .ok_or(CheckError::NotForThisVault)?
        .script_pubkey();
    let late = || Instant::now() > deadline;
    if late() {
        return Err(CheckError::TimedOut);
    }
    let history = lookup.history(&script)?;
    let unspent = lookup.unspent(&script)?;
    if late() {
        return Err(CheckError::TimedOut);
    }
    Ok(verdict(&history, &unspent))
}

/// One check, start to end: ask, and keep a spent address's mark in the
/// book (the first time only). A book that cannot be written still gets
/// the answer: the session keeps it.
pub fn ask_and_mark(
    lookup: &impl Lookup,
    path: &Path,
    address: &str,
    network: Network,
    deadline: Instant,
) -> Result<Answer, CheckError> {
    let answer = ask(lookup, address, network, deadline)?;
    if answer == Answer::Spent {
        let _ = super::mark_spent(path, address, super::now_ms());
    }
    Ok(answer)
}

// ─── the session ────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Asked {
    InFlight,
    /// With the time a spent address was found spent.
    Answered(Answer, u64),
}

/// What this app session has asked, by server and address.
#[derive(Debug, Default)]
pub struct Session {
    asked: HashMap<(Server, String), Asked>,
}

impl Session {
    /// May `address` be asked about now? If so it is in flight from here.
    pub fn begin(&mut self, server: &Server, address: &str) -> bool {
        let key = (server.clone(), address.to_string());
        if self.asked.contains_key(&key) {
            return false;
        }
        self.asked.insert(key, Asked::InFlight);
        true
    }

    /// The check ended: an answer is kept for the session, a failed try is
    /// forgotten.
    pub fn finish(
        &mut self,
        server: &Server,
        address: &str,
        result: &Result<Answer, CheckError>,
        now: u64,
    ) {
        let key = (server.clone(), address.to_string());
        match result {
            Ok(answer) => {
                self.asked.insert(key, Asked::Answered(*answer, now));
            }
            Err(_) => {
                self.asked.remove(&key);
            }
        }
    }

    /// When this session found `address` spent, on any server.
    pub fn spent_at(&self, address: &str) -> Option<u64> {
        self.asked.iter().find_map(|((_, a), asked)| match asked {
            Asked::Answered(Answer::Spent, at) if a == address => Some(*at),
            _ => None,
        })
    }
}

static SESSION: LazyLock<Mutex<Session>> = LazyLock::new(|| Mutex::new(Session::default()));

/// The app's one session.
pub fn session() -> std::sync::MutexGuard<'static, Session> {
    SESSION
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The addresses to ask about now, each marked in flight: saved Private
/// Addresses not known as spent and not asked this session. Nothing without
/// the vault's own Electrum server.
pub fn due<'a>(
    server: Option<&Server>,
    session: &mut Session,
    entries: impl IntoIterator<Item = &'a Entry>,
) -> Vec<String> {
    let Some(server) = server else {
        return Vec::new();
    };
    entries
        .into_iter()
        .filter(|e| e.category == Category::Private && e.spent_seen_at.is_none())
        .filter(|e| session.begin(server, &e.address))
        .map(|e| e.address.clone())
        .collect()
}

// ─── the vault's Electrum server ────────────────────────────────────────────

/// The vault's Electrum server, asked through `electrum_client` with the
/// vault's own address and certificate setting, no retries.
pub struct Electrum(electrum_client::Client);

impl Electrum {
    pub fn connect(server: &Server, timeout_secs: u8) -> Result<Self, CheckError> {
        let config = electrum_client::Config::builder()
            .retry(0)
            .timeout(Some(timeout_secs))
            .validate_domain(server.validate_domain)
            .build();
        electrum_client::Client::from_config(&server.addr, config)
            .map(Self)
            .map_err(|e| CheckError::Server(e.to_string()))
    }
}

impl Lookup for Electrum {
    fn history(&self, script: &Script) -> Result<Vec<HistoryItem>, CheckError> {
        use electrum_client::ElectrumApi;
        self.0
            .script_get_history(script)
            .map(|list| {
                list.into_iter()
                    .map(|h| HistoryItem {
                        txid: h.tx_hash,
                        height: h.height,
                    })
                    .collect()
            })
            .map_err(|e| CheckError::Server(e.to_string()))
    }

    fn unspent(&self, script: &Script) -> Result<Vec<Txid>, CheckError> {
        use electrum_client::ElectrumApi;
        self.0
            .script_list_unspent(script)
            .map(|list| list.into_iter().map(|u| u.tx_hash).collect())
            .map_err(|e| CheckError::Server(e.to_string()))
    }
}

/// One check of `address` on the vault's own server, off the UI thread: the
/// mark is kept in the book at `path` when it is found spent, whichever page
/// is open by then.
pub async fn run(
    server: Server,
    path: PathBuf,
    address: String,
    network: Network,
) -> Result<Answer, CheckError> {
    let deadline = Instant::now() + DEADLINE;
    let job = tokio::task::spawn_blocking(move || {
        let result = Electrum::connect(&server, SOCKET_TIMEOUT_SECS)
            .and_then(|electrum| ask_and_mark(&electrum, &path, &address, network, deadline));
        if let Err(e) = &result {
            tracing::debug!("Address book check not made: {:?}", e);
        }
        session().finish(&server, &address, &result, super::now_ms());
        result
    });
    // A little past the deadline: the job itself refuses a late answer.
    match tokio::time::timeout(DEADLINE + Duration::from_secs(1), job).await {
        Ok(Ok(result)) => result,
        _ => Err(CheckError::TimedOut),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::talia_address_book::{load, path_in, save_address, Family, Saved};
    use liana::miniscript::bitcoin::{hashes::Hash, ScriptBuf, WPubkeyHash};
    use lianad::config::{BitcoindConfig, BitcoindRpcAuth, ElectrumConfig};

    fn txid(byte: u8) -> Txid {
        Txid::from_byte_array([byte; 32])
    }

    fn confirmed(byte: u8) -> HistoryItem {
        HistoryItem {
            txid: txid(byte),
            height: 100 + byte as i32,
        }
    }

    fn in_mempool(byte: u8, height: i32) -> HistoryItem {
        HistoryItem {
            txid: txid(byte),
            height,
        }
    }

    /// A made-up address: fixed bytes, no one's coins.
    fn made_up(network: Network, byte: u8) -> String {
        let script = ScriptBuf::new_p2wpkh(&WPubkeyHash::from_byte_array([byte; 20]));
        Address::from_script(&script, network).unwrap().to_string()
    }

    fn server() -> Server {
        Server {
            addr: "ssl://electrum.example:50002".to_string(),
            validate_domain: true,
        }
    }

    fn entry(address: &str, category: Category, spent: bool) -> Entry {
        Entry {
            id: address.to_string(),
            address: address.to_string(),
            name: "Name".to_string(),
            category,
            network: Family::Test,
            created_at: 1,
            last_used_at: None,
            spent_seen_at: spent.then_some(7),
        }
    }

    /// The server's answers, as given; or an error; or slow ones.
    struct Fake {
        history: Result<Vec<HistoryItem>, CheckError>,
        unspent: Result<Vec<Txid>, CheckError>,
        delay: Duration,
    }

    impl Fake {
        fn answers(history: Vec<HistoryItem>, unspent: Vec<Txid>) -> Self {
            Self {
                history: Ok(history),
                unspent: Ok(unspent),
                delay: Duration::ZERO,
            }
        }
    }

    impl Lookup for Fake {
        fn history(&self, _: &Script) -> Result<Vec<HistoryItem>, CheckError> {
            std::thread::sleep(self.delay);
            self.history.clone()
        }
        fn unspent(&self, _: &Script) -> Result<Vec<Txid>, CheckError> {
            self.unspent.clone()
        }
    }

    fn later() -> Instant {
        Instant::now() + Duration::from_secs(60)
    }

    #[test]
    fn spent_is_a_confirmed_history_transaction_that_holds_no_coin_now() {
        // Nothing ever: nothing found, never "safe".
        assert_eq!(verdict(&[], &[]), Answer::NothingFound);
        // Paid once, the coin still held.
        assert_eq!(verdict(&[confirmed(1)], &[txid(1)]), Answer::NothingFound);
        // Paid twice, both coins still held.
        assert_eq!(
            verdict(&[confirmed(1), confirmed(2)], &[txid(2), txid(1)]),
            Answer::NothingFound
        );
        // Paid, then the coin spent: the paying transaction holds nothing.
        assert_eq!(verdict(&[confirmed(1), confirmed(2)], &[]), Answer::Spent);
        // Spent with the change back to the same address.
        assert_eq!(
            verdict(&[confirmed(1), confirmed(2)], &[txid(2)]),
            Answer::Spent
        );
        // One of two coins spent.
        assert_eq!(
            verdict(&[confirmed(1), confirmed(2), confirmed(3)], &[txid(2)]),
            Answer::Spent
        );
        // A mempool entry proves nothing: it can be gone between the two
        // questions (Electrum's 0 and -1).
        assert_eq!(verdict(&[in_mempool(1, 0)], &[]), Answer::NothingFound);
        assert_eq!(
            verdict(&[confirmed(1), in_mempool(2, -1)], &[txid(1)]),
            Answer::NothingFound
        );
        // A spend still in the mempool shows on the coin it took.
        assert_eq!(
            verdict(&[confirmed(1), in_mempool(2, 0)], &[]),
            Answer::Spent
        );
    }

    #[test]
    fn only_a_private_address_not_known_as_spent_is_asked_and_only_once() {
        let mum = made_up(Network::Testnet, 1);
        let shop = made_up(Network::Testnet, 2);
        let old = made_up(Network::Testnet, 3);
        let entries = [
            entry(&mum, Category::Private, false),
            entry(&shop, Category::Exchange, false),
            entry(&old, Category::Private, true),
        ];
        let mut session = Session::default();
        assert_eq!(due(Some(&server()), &mut session, &entries), [mum.clone()]);
        // In flight: not asked twice.
        assert!(due(Some(&server()), &mut session, &entries).is_empty());
        // A failed try is not an answer: the next showing may ask again.
        session.finish(
            &server(),
            &mum,
            &Err(CheckError::Server("refused".into())),
            9,
        );
        assert_eq!(due(Some(&server()), &mut session, &entries), [mum.clone()]);
        // An answer is final for the session, "nothing found" included.
        session.finish(&server(), &mum, &Ok(Answer::NothingFound), 9);
        assert!(due(Some(&server()), &mut session, &entries).is_empty());
        assert_eq!(session.spent_at(&mum), None);
        // Another server of the vault's is another question.
        let other = Server {
            addr: "tcp://10.0.0.2:50001".into(),
            validate_domain: false,
        };
        assert_eq!(due(Some(&other), &mut session, &entries), [mum.clone()]);
        session.finish(&other, &mum, &Ok(Answer::Spent), 11);
        assert_eq!(session.spent_at(&mum), Some(11));
    }

    #[test]
    fn bitcoin_core_and_liana_connect_ask_nothing() {
        let mum = made_up(Network::Testnet, 1);
        let entries = [entry(&mum, Category::Private, false)];
        // Liana Connect and a separate daemon: no settings at all.
        assert_eq!(server_of(None), None);
        // Bitcoin Core.
        let core = BitcoinBackend::Bitcoind(BitcoindConfig {
            rpc_auth: BitcoindRpcAuth::CookieFile("/nowhere/.cookie".into()),
            addr: "127.0.0.1:8332".parse().unwrap(),
        });
        assert_eq!(server_of(Some(&core)), None);
        let mut session = Session::default();
        assert!(due(server_of(Some(&core)).as_ref(), &mut session, &entries).is_empty());
        assert!(due(None, &mut session, &entries).is_empty());
        // Electrum: the vault's own server, with its own certificate setting.
        let electrum = BitcoinBackend::Electrum(ElectrumConfig {
            addr: "ssl://my.node:50002".into(),
            validate_domain: false,
        });
        assert_eq!(
            server_of(Some(&electrum)),
            Some(Server {
                addr: "ssl://my.node:50002".into(),
                validate_domain: false
            })
        );
        assert_eq!(
            due(server_of(Some(&electrum)).as_ref(), &mut session, &entries),
            [mum]
        );
    }

    #[test]
    fn an_error_or_a_late_answer_is_no_answer() {
        let mum = made_up(Network::Testnet, 1);
        let refused = Fake {
            history: Err(CheckError::Server("refused".into())),
            unspent: Ok(vec![]),
            delay: Duration::ZERO,
        };
        assert_eq!(
            ask(&refused, &mum, Network::Testnet4, later()),
            Err(CheckError::Server("refused".into()))
        );
        let half = Fake {
            history: Ok(vec![confirmed(1)]),
            unspent: Err(CheckError::Server("closed".into())),
            delay: Duration::ZERO,
        };
        assert!(ask(&half, &mum, Network::Testnet4, later()).is_err());
        // Spent, but too late: not used.
        let slow = Fake {
            delay: Duration::from_millis(30),
            ..Fake::answers(vec![confirmed(1)], vec![])
        };
        let deadline = Instant::now() + Duration::from_millis(5);
        assert_eq!(
            ask(&slow, &mum, Network::Testnet4, deadline),
            Err(CheckError::TimedOut)
        );
        // An address the vault's network cannot pay is not asked about.
        let spent = Fake::answers(vec![confirmed(1)], vec![]);
        assert_eq!(
            ask(&spent, &mum, Network::Bitcoin, later()),
            Err(CheckError::NotForThisVault)
        );
        assert_eq!(
            ask(&spent, &mum, Network::Testnet4, later()),
            Ok(Answer::Spent)
        );
    }

    #[test]
    fn a_server_that_never_answers_times_out() {
        // A server that takes the connection and never says a word.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let held = std::thread::spawn(move || {
            let (socket, _) = listener.accept().unwrap();
            std::thread::sleep(Duration::from_secs(2));
            drop(socket);
        });
        let silent = Server {
            addr: format!("tcp://127.0.0.1:{port}"),
            validate_domain: true,
        };
        let started = Instant::now();
        let result = Electrum::connect(&silent, 1).and_then(|electrum| {
            ask(
                &electrum,
                &made_up(Network::Testnet, 1),
                Network::Testnet4,
                later(),
            )
        });
        assert!(matches!(result, Err(CheckError::Server(_))), "{:?}", result);
        assert!(started.elapsed() < Duration::from_secs(2));
        held.join().unwrap();
    }

    #[test]
    fn a_spent_address_is_marked_in_the_book_once() {
        let dir = std::env::temp_dir().join(format!(
            "talia-book-check-test-{}-{}",
            std::process::id(),
            super::super::now_ms()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = path_in(&dir);
        let mum = made_up(Network::Testnet, 1);
        let shop = made_up(Network::Testnet, 2);
        let Saved::New(_) = save_address(&path, &mum, "Mum", Category::Private, 1).unwrap() else {
            panic!("saved");
        };
        save_address(&path, &shop, "Shop", Category::Exchange, 2).unwrap();

        // Nothing found: nothing written.
        let unused = Fake::answers(vec![confirmed(1)], vec![txid(1)]);
        assert_eq!(
            ask_and_mark(&unused, &path, &mum, Network::Testnet4, later()),
            Ok(Answer::NothingFound)
        );
        assert!(load(&path)
            .unwrap()
            .iter()
            .all(|e| e.spent_seen_at.is_none()));
        // An error: nothing written.
        let refused = Fake {
            history: Err(CheckError::Server("refused".into())),
            unspent: Ok(vec![]),
            delay: Duration::ZERO,
        };
        assert!(ask_and_mark(&refused, &path, &mum, Network::Testnet4, later()).is_err());
        assert!(load(&path)
            .unwrap()
            .iter()
            .all(|e| e.spent_seen_at.is_none()));

        // Spent: the mark is kept, on that entry only.
        let spent = Fake::answers(vec![confirmed(1), confirmed(2)], vec![]);
        assert_eq!(
            ask_and_mark(&spent, &path, &mum, Network::Testnet4, later()),
            Ok(Answer::Spent)
        );
        let book = load(&path).unwrap();
        let first = book
            .iter()
            .find(|e| e.address == mum)
            .unwrap()
            .spent_seen_at;
        assert!(first.is_some());
        assert!(book
            .iter()
            .find(|e| e.address == shop)
            .unwrap()
            .spent_seen_at
            .is_none());
        // Found again: the first time stays.
        assert_eq!(
            super::super::mark_spent(&path, &mum, u64::MAX)
                .unwrap()
                .unwrap()
                .spent_seen_at,
            first
        );
        // An address that is not saved: nothing written.
        assert_eq!(
            super::super::mark_spent(&path, &made_up(Network::Testnet, 9), 5),
            Ok(None)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
