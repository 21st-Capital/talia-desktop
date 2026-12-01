//! Talia: the stand-in node a vault opens with while its own node cannot be
//! reached, so the vault still opens and its node can be changed (decided
//! 2026-11-30).
//!
//! Liana's engine needs a Bitcoin backend to open a vault, and its interface to
//! one cannot be replaced from outside the engine. So Talia Desktop answers the
//! few calls the engine makes to a Bitcoin Core node itself, on this computer
//! only, and always says the node is still catching up with the network. The
//! engine waits for a node that has caught up before it asks anything about the
//! vault's coins, so while the stand-in answers it never updates them: the vault
//! shows what it last knew, drafts and signing keep working, and nothing the
//! engine would have to learn from the network is written. A send fails with a
//! clear error, and any call the stand-in does not know fails too, so the engine
//! never reads made-up data.

use std::{
    io::{self, BufRead, BufReader, Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    path::Path,
    sync::{
        atomic::{AtomicBool, AtomicI32, AtomicUsize, Ordering},
        Arc, Mutex,
    },
    thread,
    time::Duration,
};

use base64::Engine;
use liana::miniscript::bitcoin::{constants::genesis_block, Network};
use lianad::config::{BitcoinBackend, BitcoindConfig, BitcoindRpcAuth, Config};
use serde_json::{json, Value};

/// The Bitcoin Core version the stand-in reports: recent enough for every vault
/// the engine opens, Taproot ones included.
const VERSION: u64 = 290_000;

/// How long the stand-in waits for a request that started to arrive.
const READ_TIMEOUT: Duration = Duration::from_secs(5);

/// The largest request the stand-in reads. The engine's calls are a few hundred
/// bytes; a signed transaction to send is the largest.
const MAX_REQUEST: usize = 4 * 1024 * 1024;

/// Talia: the largest request line and headers the stand-in reads (decided
/// 2026-12-01). The engine's are a few hundred bytes.
const MAX_HEAD: usize = 8 * 1024;

/// Talia: the most callers the stand-in answers at once; another is closed
/// unanswered (decided 2026-12-01). The engine never has more than a few
/// calls on their way.
const MAX_OPEN: usize = 16;

/// What the engine reads when it tries to send while the node is away.
pub const NO_NODE: &str = "Talia Desktop has no connection to your node.";

/// The answers the stand-in gives, the same for every caller.
struct Answers {
    network: Network,
    /// The watch-only wallet the engine expects its node to hold.
    wallet: String,
    /// The vault's receive and change descriptors.
    descriptors: [String; 2],
    /// The last block height the vault knows.
    tip_height: AtomicI32,
    /// Every method asked for, in order, so tests can tell what the engine did.
    calls: Mutex<Vec<String>>,
    /// Only for tests: lets the engine create a vault's database from scratch.
    #[cfg(test)]
    creating: AtomicBool,
}

impl Answers {
    fn answer(&self, method: &str, params: &Value) -> Result<Value, (i64, String)> {
        if let Ok(mut calls) = self.calls.lock() {
            calls.push(method.to_string());
        }
        let genesis = genesis_block(self.network);
        let genesis_hash = genesis.block_hash().to_string();
        let first_param = params.as_array().and_then(|p| p.first());
        match method {
            "echo" => Ok(Value::Null),
            "getnetworkinfo" => Ok(json!({ "version": VERSION, "connections": 0 })),
            // Always one block behind: the engine reads this as a node that is still
            // catching up and so never polls the vault's coins.
            "getblockchaininfo" => {
                let height = self.tip_height.load(Ordering::SeqCst).max(0);
                Ok(json!({
                    "chain": chain_name(self.network),
                    "blocks": height,
                    "headers": height + 1,
                    "bestblockhash": genesis_hash,
                    "verificationprogress": 0.0,
                    "initialblockdownload": true,
                }))
            }
            "listwallets" => {
                #[cfg(test)]
                if self.creating.load(Ordering::SeqCst) {
                    return Ok(json!([]));
                }
                Ok(json!([self.wallet]))
            }
            "loadwallet" => Ok(json!({ "name": self.wallet, "warning": "" })),
            "listdescriptors" => Ok(json!({
                "wallet_name": self.wallet,
                // A timestamp no rescan can ask for, so a rescan never looks started.
                "descriptors": self.descriptors.iter().map(|desc| json!({
                    "desc": desc,
                    "timestamp": 0,
                    "active": false,
                    "range": [0, 999],
                })).collect::<Vec<_>>(),
            })),
            "getwalletinfo" => Ok(json!({ "walletname": self.wallet, "scanning": false })),
            // Only the genesis block is known, which is the same on every node.
            "getblockhash" if first_param.and_then(Value::as_i64) == Some(0) => {
                Ok(json!(genesis_hash))
            }
            "getblockhash" => Err((-8, "Block height out of range".to_string())),
            "getblockheader" if first_param.and_then(Value::as_str) == Some(&genesis_hash) => {
                Ok(json!({
                    "hash": genesis_hash,
                    "confirmations": 1,
                    "height": 0,
                    "time": genesis.header.time,
                    "mediantime": genesis.header.time,
                }))
            }
            "getblockheader" => Err((-5, "Block not found".to_string())),
            // Nothing is known to be waiting in the mempool.
            "getmempoolentry" => Err((-5, "Transaction not in mempool".to_string())),
            "gettxspendingprevout" => Ok(json!([])),
            "gettransaction" => Err((-5, "Invalid or non-wallet transaction id".to_string())),
            "sendrawtransaction" => Err((-1, NO_NODE.to_string())),
            #[cfg(test)]
            "createwallet" if self.creating.load(Ordering::SeqCst) => {
                self.creating.store(false, Ordering::SeqCst);
                Ok(json!({ "name": self.wallet, "warning": "" }))
            }
            #[cfg(test)]
            "importdescriptors"
                if !self.creating.load(Ordering::SeqCst)
                    && first_param
                        .and_then(Value::as_array)
                        .is_some_and(|descs| descs.iter().all(|d| d["timestamp"] == "now")) =>
            {
                Ok(json!([{ "success": true }, { "success": true }]))
            }
            "importdescriptors" => Err((-4, NO_NODE.to_string())),
            _ => Err((-32601, "Method not found".to_string())),
        }
    }
}

/// The name Bitcoin Core gives the network.
fn chain_name(network: Network) -> &'static str {
    match network {
        Network::Bitcoin => "main",
        Network::Testnet => "test",
        Network::Testnet4 => "testnet4",
        Network::Signet => "signet",
        _ => "regtest",
    }
}

/// The watch-only wallet name the engine asks its node for, built as the engine
/// builds it.
fn watchonly_wallet_name(path: &Path) -> Option<String> {
    let name = path.to_str()?.to_string();
    if cfg!(windows) {
        return Some(name.replace("\\\\?\\", "").replace("\\\\?", ""));
    }
    Some(name)
}

/// Whether the vault has its own database, the only thing it can open with
/// while its node is away. A vault that never opened has none: it needs its
/// node the first time.
pub fn vault_has_database(config: &Config) -> bool {
    config
        .data_directory()
        .is_some_and(|dir| dir.sqlite_db_file_path().is_file())
}

/// A stand-in node, listening on this computer only until it is dropped.
pub struct StandInNode {
    addr: SocketAddr,
    user: String,
    password: String,
    answers: Arc<Answers>,
    stop: Arc<AtomicBool>,
    /// Only for tests: hang up on every caller, as a node that went away.
    #[cfg(test)]
    down: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}

impl std::fmt::Debug for StandInNode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StandInNode")
            .field("addr", &self.addr)
            .finish()
    }
}

impl StandInNode {
    /// Start a stand-in for the vault of `config`. Refuses a vault without a
    /// database.
    pub fn start(config: &Config) -> io::Result<Self> {
        if !vault_has_database(config) {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "the vault has no database yet",
            ));
        }
        Self::listen(config)
    }

    /// Only for tests: a stand-in that also lets the engine create the vault's
    /// database, as a first opening with a real node does.
    #[cfg(test)]
    pub fn start_creating(config: &Config) -> io::Result<Self> {
        let node = Self::listen(config)?;
        node.answers.creating.store(true, Ordering::SeqCst);
        Ok(node)
    }

    fn listen(config: &Config) -> io::Result<Self> {
        let wallet = config
            .data_directory()
            .and_then(|dir| watchonly_wallet_name(&dir.lianad_watchonly_wallet_path()))
            .ok_or_else(|| io::Error::other("the vault has no data directory"))?;
        let descriptors = [
            config.main_descriptor.receive_descriptor().to_string(),
            config.main_descriptor.change_descriptor().to_string(),
        ];
        let answers = Arc::new(Answers {
            network: config.bitcoin_config.network,
            wallet,
            descriptors,
            tip_height: AtomicI32::new(0),
            calls: Mutex::new(Vec::new()),
            #[cfg(test)]
            creating: AtomicBool::new(false),
        });
        let random = liana::random::random_bytes().map_err(|e| io::Error::other(e.to_string()))?;
        let user = "talia".to_string();
        let password = hex::encode(random);
        let auth = format!(
            "Basic {}",
            base64::engine::general_purpose::STANDARD.encode(format!("{user}:{password}"))
        );

        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let addr = listener.local_addr()?;
        let stop = Arc::new(AtomicBool::new(false));
        let open = Arc::new(AtomicUsize::new(0));
        #[cfg(test)]
        let down = Arc::new(AtomicBool::new(false));
        let thread = thread::Builder::new()
            .name("Talia stand-in node".to_string())
            .spawn({
                let answers = answers.clone();
                let stop = stop.clone();
                #[cfg(test)]
                let down = down.clone();
                move || {
                    for stream in listener.incoming() {
                        if stop.load(Ordering::SeqCst) {
                            break;
                        }
                        let Ok(stream) = stream else { continue };
                        #[cfg(test)]
                        if down.load(Ordering::SeqCst) {
                            continue;
                        }
                        let Some(slot) = Slot::take(&open) else {
                            // Too many callers at once: this one is closed.
                            continue;
                        };
                        let answers = answers.clone();
                        let auth = auth.clone();
                        // One thread per request, so a slow caller holds up no other.
                        let _ = thread::Builder::new()
                            .name("Talia stand-in request".to_string())
                            .spawn(move || {
                                let _slot = slot;
                                if let Err(e) = serve(stream, &answers, &auth) {
                                    tracing::debug!("Stand-in node request: {}", e);
                                }
                            });
                    }
                }
            })?;
        tracing::info!("Stand-in node listening on {}", addr);

        Ok(Self {
            addr,
            user,
            password,
            answers,
            stop,
            #[cfg(test)]
            down,
            thread: Some(thread),
        })
    }

    /// The vault's engine settings pointed at this stand-in. Never saved: the
    /// vault's own settings stay as they are.
    pub fn daemon_config(&self, config: &Config) -> Config {
        let mut config = config.clone();
        config.bitcoin_backend = Some(BitcoinBackend::Bitcoind(BitcoindConfig {
            rpc_auth: BitcoindRpcAuth::UserPass(self.user.clone(), self.password.clone()),
            addr: self.addr,
        }));
        config
    }

    /// Report the last block height the vault knows, as the node's own height.
    pub fn set_tip_height(&self, height: i32) {
        self.answers.tip_height.store(height, Ordering::SeqCst);
    }

    /// Only for tests: hang up on every caller, or answer again.
    #[cfg(test)]
    pub fn set_down(&self, down: bool) {
        self.down.store(down, Ordering::SeqCst);
    }

    /// Every method the engine asked for so far.
    pub fn calls(&self) -> Vec<String> {
        self.answers
            .calls
            .lock()
            .map(|calls| calls.clone())
            .unwrap_or_default()
    }
}

impl Drop for StandInNode {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Wake the listener so it sees it is to stop.
        let _ = TcpStream::connect_timeout(&self.addr, Duration::from_secs(1));
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// One of the `MAX_OPEN` callers answered at once, given back when dropped.
struct Slot(Arc<AtomicUsize>);

impl Slot {
    fn take(open: &Arc<AtomicUsize>) -> Option<Self> {
        open.fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| {
            (n < MAX_OPEN).then_some(n + 1)
        })
        .ok()
        .map(|_| Self(open.clone()))
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// What a request's head says.
#[derive(Debug, Default, PartialEq, Eq)]
struct Head {
    content_length: usize,
    /// The last `Authorization` header's value.
    authorization: Option<String>,
}

#[derive(Debug)]
enum HeadError {
    /// More than `MAX_HEAD` bytes before the blank line.
    TooLarge,
    Io(io::Error),
}

/// The request line and headers, at most `MAX_HEAD` bytes of them. None
/// when the caller hung up before sending a request.
fn read_head(reader: impl BufRead) -> Result<Option<Head>, HeadError> {
    let mut head = reader.take(MAX_HEAD as u64);
    let mut parsed = Head::default();
    let mut request_line = true;
    loop {
        let mut line = String::new();
        let read = head.read_line(&mut line).map_err(HeadError::Io)?;
        // The cap reached before the blank line that ends the head.
        if head.limit() == 0 && (read == 0 || !line.ends_with('\n')) {
            return Err(HeadError::TooLarge);
        }
        if read == 0 {
            return Ok((!request_line).then_some(parsed));
        }
        if request_line {
            request_line = false;
            continue;
        }
        if line.trim().is_empty() {
            return Ok(Some(parsed));
        }
        if let Some((name, value)) = line.split_once(':') {
            match name.trim().to_ascii_lowercase().as_str() {
                "content-length" => parsed.content_length = value.trim().parse().unwrap_or(0),
                "authorization" => parsed.authorization = Some(value.trim().to_string()),
                _ => {}
            }
        }
    }
}

/// Answer one HTTP request carrying one JSON-RPC call.
fn serve(stream: TcpStream, answers: &Answers, auth: &str) -> io::Result<()> {
    stream.set_read_timeout(Some(READ_TIMEOUT))?;
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut writer = stream;

    let head = match read_head(&mut reader) {
        Ok(Some(head)) => head,
        Ok(None) => return Ok(()),
        Err(HeadError::TooLarge) => {
            return respond(&mut writer, "431 Request Header Fields Too Large", "")
        }
        Err(HeadError::Io(e)) => return Err(e),
    };
    let content_length = head.content_length;
    if head.authorization.as_deref() != Some(auth) {
        return respond(&mut writer, "401 Unauthorized", "");
    }
    if content_length > MAX_REQUEST {
        return respond(&mut writer, "413 Payload Too Large", "");
    }
    let mut body = vec![0; content_length];
    reader.read_exact(&mut body)?;
    let Ok(request) = serde_json::from_slice::<Value>(&body) else {
        return respond(&mut writer, "400 Bad Request", "");
    };
    let id = request.get("id").cloned().unwrap_or(Value::Null);
    let method = request.get("method").and_then(Value::as_str).unwrap_or("");
    let params = request.get("params").cloned().unwrap_or(Value::Null);
    let reply = match answers.answer(method, &params) {
        Ok(result) => json!({ "jsonrpc": "2.0", "result": result, "error": null, "id": id }),
        Err((code, message)) => json!({
            "jsonrpc": "2.0",
            "result": null,
            "error": { "code": code, "message": message },
            "id": id,
        }),
    };
    respond(&mut writer, "200 OK", &reply.to_string())
}

fn respond(stream: &mut TcpStream, status: &str, body: &str) -> io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )?;
    stream.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answers(network: Network) -> Answers {
        Answers {
            network,
            wallet: "/vault/lianad_watchonly_wallet".to_string(),
            descriptors: ["receive".to_string(), "change".to_string()],
            tip_height: AtomicI32::new(840_000),
            calls: Mutex::new(Vec::new()),
            creating: AtomicBool::new(false),
        }
    }

    #[test]
    fn the_node_is_always_catching_up() {
        let answers = answers(Network::Bitcoin);
        let info = answers.answer("getblockchaininfo", &Value::Null).unwrap();
        assert_eq!(info["chain"], "main");
        assert_eq!(info["blocks"], 840_000);
        // One header ahead and no progress: the engine never takes this for a
        // node that caught up (the engine-level tests in `embedded` show it).
        assert_eq!(info["headers"], 840_001);
        assert_eq!(info["verificationprogress"], 0.0);
    }

    #[test]
    fn only_the_genesis_block_is_known() {
        for network in [
            Network::Bitcoin,
            Network::Testnet,
            Network::Testnet4,
            Network::Signet,
            Network::Regtest,
        ] {
            let answers = answers(network);
            let genesis = genesis_block(network);
            let hash = answers.answer("getblockhash", &json!([0])).unwrap();
            assert_eq!(hash, json!(genesis.block_hash().to_string()));
            assert!(answers.answer("getblockhash", &json!([1])).is_err());
            let header = answers.answer("getblockheader", &json!([hash])).unwrap();
            assert_eq!(header["time"], genesis.header.time);
            assert_eq!(header["height"], 0);
            assert_eq!(
                answers.answer("getblockheader", &json!([format!("{:064}", 1)])),
                Err((-5, "Block not found".to_string()))
            );
        }
    }

    #[test]
    fn sending_and_reading_the_chain_fail() {
        let answers = answers(Network::Bitcoin);
        assert_eq!(
            answers.answer("sendrawtransaction", &json!(["00"])),
            Err((-1, NO_NODE.to_string()))
        );
        // The engine reads a missing mempool entry only from code -5.
        assert_eq!(
            answers
                .answer("getmempoolentry", &json!(["00"]))
                .unwrap_err()
                .0,
            -5
        );
        assert!(answers.answer("gettransaction", &json!(["00"])).is_err());
        assert!(answers
            .answer(
                "importdescriptors",
                &json!([[{"timestamp": 1_700_000_000}]])
            )
            .is_err());
        // The calls only a polling engine makes are unknown, so they fail loudly
        // instead of feeding it made-up coins.
        for method in ["listsinceblock", "listtransactions", "listunspent", "stop"] {
            assert_eq!(
                answers.answer(method, &Value::Null).unwrap_err().0,
                -32601,
                "{method}"
            );
        }
        assert_eq!(
            answers.answer("getwalletinfo", &Value::Null).unwrap()["scanning"],
            false
        );
        assert_eq!(
            answers.calls.lock().unwrap().first().map(String::as_str),
            Some("sendrawtransaction")
        );
    }

    #[test]
    fn a_request_head_is_read_up_to_its_cap() {
        let head = read_head(
            &b"POST / HTTP/1.1\r\nContent-Length: 42\r\nAuthorization: Basic abc\r\n\r\n{}"[..],
        )
        .unwrap();
        assert_eq!(
            head,
            Some(Head {
                content_length: 42,
                authorization: Some("Basic abc".to_string()),
            })
        );
        // Nothing sent: nothing to answer.
        assert!(matches!(read_head(&b""[..]), Ok(None)));
        // One endless header line is cut at the cap, never read whole.
        let mut endless = b"POST / HTTP/1.1\r\nX: ".to_vec();
        endless.extend(vec![b'a'; 1024 * 1024]);
        assert!(matches!(read_head(&endless[..]), Err(HeadError::TooLarge)));
        // Many short headers past the cap: refused too.
        let mut many = b"POST / HTTP/1.1\r\n".to_vec();
        for _ in 0..2_000 {
            many.extend(b"X: y\r\n");
        }
        many.extend(b"\r\n");
        assert!(matches!(read_head(&many[..]), Err(HeadError::TooLarge)));
    }

    #[test]
    fn only_a_few_callers_are_answered_at_once() {
        let open = Arc::new(AtomicUsize::new(0));
        let mut slots: Vec<Slot> = (0..MAX_OPEN).filter_map(|_| Slot::take(&open)).collect();
        assert_eq!(slots.len(), MAX_OPEN);
        assert!(Slot::take(&open).is_none());
        // A caller answered gives its place back.
        drop(slots.pop());
        assert_eq!(open.load(Ordering::SeqCst), MAX_OPEN - 1);
        let again = Slot::take(&open);
        assert!(again.is_some());
        assert!(Slot::take(&open).is_none());
        drop((slots, again));
        assert_eq!(open.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn the_wallet_is_the_one_the_engine_asks_for() {
        let answers = answers(Network::Testnet4);
        assert_eq!(
            answers.answer("listwallets", &Value::Null).unwrap(),
            json!(["/vault/lianad_watchonly_wallet"])
        );
        let descs = answers.answer("listdescriptors", &Value::Null).unwrap();
        assert_eq!(descs["descriptors"][0]["desc"], "receive");
        assert_eq!(descs["descriptors"][1]["desc"], "change");
        assert_eq!(descs["descriptors"][0]["timestamp"], 0);
    }
}
