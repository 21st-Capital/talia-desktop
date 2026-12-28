//! Talia: a Liana Connect server for the tests, on this machine only. It
//! refuses what the real one refuses: a list of spent coins (422, seen
//! 2026-12-26) and a page of more than `DEFAULT_LIMIT` transactions. One
//! account is on it, with one vault or none.

use std::{
    collections::BTreeMap,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    str::FromStr,
    sync::{Arc, Mutex},
    thread,
};

use liana::{
    descriptors::LianaDescriptor,
    miniscript::bitcoin::{
        absolute, bip32::ChildNumber, consensus::encode::serialize_hex, secp256k1::Secp256k1,
        transaction, Address, Amount, Network, OutPoint, Psbt, ScriptBuf, Sequence, Transaction,
        TxIn, TxOut, Txid, Witness,
    },
};
use serde_json::{json, Value};

use crate::{
    daemon::Daemon,
    services::connect::client::{
        auth::{AccessTokenResponse, AuthClient},
        backend::{BackendClient, DEFAULT_LIMIT},
    },
};

/// The id of the vault, of the account and its email.
pub const WALLET: &str = "wallet";
pub const USER: &str = "user";
pub const EMAIL: &str = "test@example.com";

/// The code in the account's email.
pub const CODE: &str = "123456";
/// The most addresses Liana Connect lists at once (422 above it, seen
/// 2026-12-28).
pub const MAX_ADDRESSES: usize = 50;

/// Whose address an output pays, as the server tells it.
#[derive(Clone, Copy)]
pub enum Pays {
    Deposit,
    Change,
    External,
}

pub struct MockConnect {
    /// The vault's coins, each with its status.
    coins: Vec<(&'static str, Value)>,
    /// The vault's confirmed transactions, each with its block time.
    txs: Vec<(u32, Txid, Value)>,
    /// The server answers no request for transactions.
    pub no_transactions: bool,
    /// The notes, by what they are on.
    pub notes: BTreeMap<String, String>,
    pub drafts: Vec<Psbt>,
    /// The account has no vault until one is made.
    pub no_vault: bool,
    /// The vaults made on the account.
    pub made: usize,
    pub name: String,
    pub alias: Option<String>,
    /// By the keys' fingerprints: their names, and the Ledgers' tokens.
    pub key_names: BTreeMap<String, String>,
    pub ledgers: BTreeMap<String, String>,
    /// The last address given out.
    pub index: u32,
    /// The request that fails, as "POST /v1/...".
    pub refuse: Option<String>,
    /// Only a new sign-in is taken.
    pub session_over: bool,
    /// Every request, as "GET /v1/...".
    pub requests: Arc<Mutex<Vec<String>>>,
    descriptor: String,
    network: Network,
    url: String,
}

impl Default for MockConnect {
    fn default() -> Self {
        Self {
            coins: Vec::new(),
            txs: Vec::new(),
            no_transactions: false,
            notes: BTreeMap::new(),
            drafts: Vec::new(),
            no_vault: false,
            made: 0,
            name: "Vault".to_string(),
            alias: None,
            key_names: BTreeMap::new(),
            ledgers: BTreeMap::new(),
            index: 10,
            refuse: None,
            session_over: false,
            requests: Arc::default(),
            descriptor: String::new(),
            network: Network::Regtest,
            url: String::new(),
        }
    }
}

impl MockConnect {
    /// A coin the vault still has.
    pub fn coin(mut self, status: &'static str, address: &Address, outpoint: OutPoint) -> Self {
        self.coins.push((
            status,
            json!({
                "address": address.to_string(),
                "amount": 22_570_000,
                "derivation_index": 1,
                "outpoint": outpoint.to_string(),
                "block_height": 900,
                "spend_info": null,
                "is_immature": false,
                "is_change_address": false,
                "is_from_self": false,
            }),
        ));
        self
    }

    /// A confirmed transaction of the vault paying these addresses.
    pub fn transaction(self, time: u32, outputs: &[(Pays, &Address)]) -> Self {
        let tx = Transaction {
            version: transaction::Version::TWO,
            // Its own time, so no two are the same transaction.
            lock_time: absolute::LockTime::from_consensus(time),
            input: vec![TxIn {
                previous_output: OutPoint::null(),
                script_sig: ScriptBuf::new(),
                sequence: Sequence::MAX,
                witness: Witness::new(),
            }],
            output: outputs
                .iter()
                .map(|(_, address)| TxOut {
                    value: Amount::from_sat(10_000),
                    script_pubkey: address.script_pubkey(),
                })
                .collect(),
        };
        self.with_transaction(time, &tx, outputs)
    }

    /// This transaction, confirmed.
    pub fn with_transaction(
        mut self,
        time: u32,
        tx: &Transaction,
        outputs: &[(Pays, &Address)],
    ) -> Self {
        let txid = tx.compute_txid();
        let entry = json!({
            "uuid": txid.to_string(),
            "txid": txid.to_string(),
            "fee": 200,
            "fee_rate": 1,
            "block_height": 900,
            "confirmed_at": time,
            "label": null,
            "raw": serialize_hex(tx),
            "inputs": [],
            "outputs": outputs.iter().map(|(pays, address)| json!({
                "address": address.to_string(),
                "label": null,
                "address_label": null,
                "amount": 10_000,
                "kind": match pays {
                    Pays::Deposit => "deposit",
                    Pays::Change => "change",
                    Pays::External => "external",
                },
                "coin": null,
            })).collect::<Vec<_>>(),
            "is_batch": false,
        });
        self.txs.push((time, txid, entry));
        self
    }

    /// The vault opened on this server, and every request it is asked.
    pub async fn open(
        self,
        descriptor: &str,
        network: Network,
    ) -> (Arc<dyn Daemon + Sync + Send>, Arc<Mutex<Vec<String>>>) {
        let requests = self.requests.clone();
        let (account, server) = self.start(descriptor, network).await;
        let wallet = serde_json::from_value(server.lock().unwrap().wallet()).unwrap();
        (Arc::new(account.connect_wallet(wallet).0), requests)
    }

    /// The server with the account signed in to, and what it has. It ends
    /// with the test's process.
    pub async fn start(
        mut self,
        descriptor: &str,
        network: Network,
    ) -> (BackendClient, Arc<Mutex<MockConnect>>) {
        self.txs
            .sort_by(|a, b| (b.0, b.1.to_string()).cmp(&(a.0, a.1.to_string())));
        self.descriptor = descriptor.to_string();
        self.network = network;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        self.url = url.clone();
        let server = Arc::new(Mutex::new(self));
        let serving = server.clone();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                Self::serve(&serving, stream);
            }
        });

        let _ = rustls::crypto::ring::default_provider().install_default();
        let auth = AuthClient::new(
            url.clone(),
            String::new(),
            EMAIL.to_string(),
            "test".to_string(),
        );
        let tokens = AccessTokenResponse {
            access_token: "test".to_string(),
            expires_at: i64::MAX,
            refresh_token: "test".to_string(),
        };
        let account = BackendClient::connect(auth, url, tokens, network)
            .await
            .unwrap();
        (account, server)
    }

    pub fn url(&self) -> String {
        self.url.clone()
    }

    /// A vault made anew has an id of its own.
    fn id(&self) -> String {
        match self.made {
            0 => WALLET.to_string(),
            made => format!("{WALLET}-{made}"),
        }
    }

    /// The vault, as the server tells it.
    fn wallet(&self) -> Value {
        json!({
            "id": self.id(),
            "org_id": USER,
            "name": self.name,
            "descriptor": self.descriptor,
            "deposit_derivation_index": self.index,
            "change_derivation_index": 10,
            "recovery_paths": [],
            "biggest_remaining_sequence": null,
            "smallest_remaining_sequence": null,
            "metadata": {
                "wallet_alias": self.alias,
                "ledger_hmacs": self.ledgers.iter().map(|(key, token)| json!({
                    "fingerprint": key, "user_id": USER, "hmac": token,
                })).collect::<Vec<_>>(),
                "fingerprint_aliases": self.key_names.iter().map(|(key, name)| json!({
                    "fingerprint": key, "user_id": USER, "alias": name,
                })).collect::<Vec<_>>(),
                "provider_keys": [],
            },
            "participants": { USER: "owner" },
            "created_at": 0,
            "balance": {
                "confirmed": 0, "unconfirmed": 0, "immature": 0, "unconfirmed_change": 0,
            },
            "status": "normal",
            "tip_height": 1000,
        })
    }

    fn address(&self, index: u32) -> Address {
        LianaDescriptor::from_str(&self.descriptor)
            .unwrap()
            .receive_descriptor()
            .derive(
                ChildNumber::from_normal_idx(index).unwrap(),
                &Secp256k1::verification_only(),
            )
            .address(self.network)
    }

    fn serve(server: &Mutex<Self>, mut stream: TcpStream) {
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut first = String::new();
        reader.read_line(&mut first).unwrap();
        let mut length = 0;
        let mut signed_in = false;
        loop {
            let mut header = String::new();
            reader.read_line(&mut header).unwrap();
            if header.trim().is_empty() {
                break;
            }
            if let Some((name, value)) = header.split_once(':') {
                if name.eq_ignore_ascii_case("content-length") {
                    length = value.trim().parse().unwrap();
                }
                if name.eq_ignore_ascii_case("authorization") {
                    signed_in = value.trim() == "Bearer signed-in";
                }
            }
        }
        let mut body = vec![0; length];
        reader.read_exact(&mut body).unwrap();
        let body = serde_json::from_slice(&body).unwrap_or_default();

        let mut words = first.split_whitespace();
        let (method, target) = (words.next().unwrap(), words.next().unwrap());
        let (status, answer) = {
            let mut server = server.lock().unwrap();
            let request = format!("{method} {target}");
            let refused = server
                .refuse
                .as_ref()
                .is_some_and(|refuse| request.starts_with(refuse));
            server.requests.lock().unwrap().push(request);
            let url = reqwest::Url::parse(&format!("http://localhost{target}")).unwrap();
            let private = target.starts_with("/v1/") && !target.starts_with("/v1/desktop");
            if refused {
                (500, json!({ "error": "refused" }))
            } else if private && server.session_over && !signed_in {
                (401, json!({ "error": "sign in" }))
            } else if method == "GET" {
                server.answer(&url)
            } else {
                server.change(method, &url, &body)
            }
        };
        let answer = answer.to_string();
        write!(
            stream,
            "HTTP/1.1 {status} Test\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
            answer.len()
        )
        .unwrap();
    }

    /// What signs in, or changes the vault. A draft takes the place of the
    /// one it was: nothing is merged here.
    fn change(&mut self, method: &str, url: &reqwest::Url, body: &Value) -> (u16, Value) {
        let text = |value: &Value| value.as_str().unwrap().to_string();
        let done = (200, json!({}));
        let vault = format!("/v1/wallets/{}", self.id());
        match (method, url.path()) {
            ("POST", "/auth/v1/otp") => done,
            ("POST", "/auth/v1/verify") if body["token"] == CODE => (
                200,
                json!({
                    "access_token": "signed-in", "expires_at": i64::MAX, "refresh_token": "test",
                }),
            ),
            ("POST", "/auth/v1/verify") => (403, json!({ "error_code": "otp_expired" })),
            ("POST", "/auth/v1/token") => (400, json!({ "error_code": "session_not_found" })),
            ("POST", "/v1/wallets") => {
                self.made += 1;
                self.no_vault = false;
                self.name = text(&body["name"]);
                assert_eq!(body["descriptor"], self.descriptor.as_str());
                (200, self.wallet())
            }
            ("PATCH", path) if path == vault => {
                if let Some(alias) = body["alias"].as_str() {
                    self.alias = Some(alias.to_string());
                }
                for name in body["fingerprint_aliases"].as_array().into_iter().flatten() {
                    self.key_names
                        .insert(text(&name["fingerprint"]), text(&name["alias"]));
                }
                if let Some(ledger) = body["ledger_hmac"].as_object() {
                    self.ledgers
                        .insert(text(&ledger["fingerprint"]), text(&ledger["hmac"]));
                }
                done
            }
            ("POST", path) => match path.strip_prefix(&vault) {
                Some("/labels") => {
                    for label in body["labels"].as_array().unwrap() {
                        let item = text(&label["item"]);
                        match label["value"].as_str() {
                            Some(note) => self.notes.insert(item, note.to_string()),
                            None => self.notes.remove(&item),
                        };
                    }
                    done
                }
                Some("/psbts") => {
                    let draft = Psbt::from_str(&text(&body["psbt"])).unwrap();
                    self.drafts
                        .retain(|kept| kept.unsigned_tx != draft.unsigned_tx);
                    self.drafts.push(draft);
                    done
                }
                Some("/addresses") => {
                    self.index += 1;
                    let address = self.address(self.index).to_string();
                    (
                        200,
                        json!({ "address": address, "derivation_index": self.index }),
                    )
                }
                Some("/psbts/generate") => self.answer(url),
                _ => not_mocked(url),
            },
            _ => not_mocked(url),
        }
    }

    fn answer(&self, url: &reqwest::Url) -> (u16, Value) {
        let query = |name: &str| {
            url.query_pairs()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.into_owned())
        };
        match url
            .path()
            .trim_start_matches(&format!("/v1/wallets/{}", self.id()))
        {
            "/v1/desktop" => (
                200,
                json!({ "auth_api_url": self.url, "auth_api_public_key": "" }),
            ),
            "/v1/me" => (200, json!({ "sub": USER, "email": EMAIL })),
            "/v1/wallets" if self.no_vault => (200, json!({ "wallets": [] })),
            "" | "/v1/wallets" => (200, json!({ "wallets": [self.wallet()] })),
            "/labels/bip329" => {
                let offset: usize = query("offset").unwrap().parse().unwrap();
                let notes: Vec<Value> = self
                    .notes
                    .iter()
                    .skip(offset)
                    .map(|(item, note)| {
                        let kind = match item {
                            item if item.contains(':') => "output",
                            item if Txid::from_str(item).is_ok() => "tx",
                            _ => "addr",
                        };
                        json!({ "type": kind, "ref": item, "label": note })
                    })
                    .collect();
                (200, json!({ "labels": notes }))
            }
            "/psbts" => {
                let drafts: Vec<Value> = self
                    .drafts
                    .iter()
                    .map(|draft| {
                        let txid = draft.unsigned_tx.compute_txid().to_string();
                        json!({
                            "uuid": txid,
                            "txid": txid,
                            "fee": 200,
                            "fee_rate": 1,
                            "label": null,
                            "raw": draft.to_string(),
                            "inputs": [],
                            "outputs": [],
                            "is_batch": false,
                            "updated_at": 0,
                        })
                    })
                    .collect();
                (200, json!({ "psbts": drafts }))
            }
            "/coins" => {
                let statuses = query("statuses").unwrap_or_default();
                let statuses: Vec<&str> = statuses.split(',').collect();
                if statuses.contains(&"spent") {
                    return (
                        422,
                        json!({ "error": "Filtering for status 'spent' is not currently supported." }),
                    );
                }
                let coins: Vec<&Value> = self
                    .coins
                    .iter()
                    .filter(|(status, _)| statuses.contains(status))
                    .map(|(_, coin)| coin)
                    .collect();
                (200, json!({ "coins": coins }))
            }
            "/transactions" => {
                if self.no_transactions {
                    return (500, json!({ "error": "no transactions" }));
                }
                let limit: usize = query("limit").unwrap().parse().unwrap();
                if limit > DEFAULT_LIMIT {
                    return (422, json!({ "error": "limit is too high" }));
                }
                let before: u32 = query("before").unwrap().parse().unwrap();
                let before_txid = query("before_txid");
                let page: Vec<_> = self
                    .txs
                    .iter()
                    .filter(|(time, txid, _)| match &before_txid {
                        Some(before_txid) => {
                            (*time, txid.to_string()) < (before, before_txid.clone())
                        }
                        None => *time <= before,
                    })
                    .take(limit)
                    .collect();
                let last = (page.len() == limit).then(|| page.last().unwrap());
                (
                    200,
                    json!({
                        "transactions": page.iter().map(|(_, _, tx)| tx).collect::<Vec<_>>(),
                        "next_cursor": last.map(|(time, _, _)| time),
                        "next_cursor_txid": last.map(|(_, txid, _)| txid.to_string()),
                    }),
                )
            }
            "/addresses" => {
                // As Liana Connect answered on 2026-12-28.
                let limit: usize = query("limit").unwrap().parse().unwrap();
                if limit > MAX_ADDRESSES {
                    return (422, json!({ "error": "`limit` cannot be bigger than 50." }));
                }
                let addresses: Vec<Value> = (1..=self.index)
                    .rev()
                    .take(limit)
                    .map(|index| {
                        json!({
                            "address": self.address(index).to_string(),
                            "derivation_index": index,
                            "label": null,
                            "used_count": 0,
                        })
                    })
                    .collect();
                (
                    200,
                    json!({ "addresses": addresses, "continue_from": null }),
                )
            }
            "/psbts/generate" => {
                let tx = Transaction {
                    version: transaction::Version::TWO,
                    lock_time: absolute::LockTime::ZERO,
                    input: vec![TxIn::default()],
                    output: vec![TxOut::NULL],
                };
                (
                    200,
                    json!({
                        "uuid": null,
                        "txid": tx.compute_txid().to_string(),
                        "fee": 200,
                        "fee_rate": 1,
                        "label": null,
                        "raw": Psbt::from_unsigned_tx(tx).unwrap().to_string(),
                        "inputs": [],
                        "outputs": [],
                        "warnings": [],
                    }),
                )
            }
            _ => not_mocked(url),
        }
    }
}

fn not_mocked(url: &reqwest::Url) -> (u16, Value) {
    (
        404,
        json!({ "error": format!("not mocked: {}", url.path()) }),
    )
}
