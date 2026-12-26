//! Talia: a Liana Connect server for the tests, on this machine only. It
//! refuses what the real one refuses: a list of spent coins (422, seen
//! 2026-12-26) and a page of more than `DEFAULT_LIMIT` transactions.

use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    sync::{Arc, Mutex},
    thread,
};

use liana::miniscript::bitcoin::{
    absolute, consensus::encode::serialize_hex, transaction, Address, Amount, Network, OutPoint,
    Psbt, ScriptBuf, Sequence, Transaction, TxIn, TxOut, Txid, Witness,
};
use serde_json::{json, Value};

use crate::{
    daemon::Daemon,
    services::connect::client::{
        auth::{AccessTokenResponse, AuthClient},
        backend::{BackendClient, DEFAULT_LIMIT},
    },
};

const WALLET: &str = "wallet";

/// Whose address an output pays, as the server tells it.
#[derive(Clone, Copy)]
pub enum Pays {
    Deposit,
    Change,
    External,
}

#[derive(Default)]
pub struct MockConnect {
    /// The vault's coins, each with its status.
    coins: Vec<(&'static str, Value)>,
    /// The vault's confirmed transactions, each with its block time.
    txs: Vec<(u32, Txid, Value)>,
    /// The server answers no request for transactions.
    pub no_transactions: bool,
    /// The notes on the vault's addresses.
    pub notes: Vec<(Address, &'static str)>,
    pub drafts: Vec<Psbt>,
    /// The vault, as the server tells it once it is open.
    wallet: Value,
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

    /// The vault opened on this server, and every request it is asked, as
    /// "GET /v1/...".
    pub async fn open(
        mut self,
        descriptor: &str,
        network: Network,
    ) -> (Arc<dyn Daemon + Sync + Send>, Arc<Mutex<Vec<String>>>) {
        self.txs
            .sort_by(|a, b| (b.0, b.1.to_string()).cmp(&(a.0, a.1.to_string())));
        self.wallet = json!({
            "id": WALLET,
            "org_id": "org",
            "name": "Vault",
            "descriptor": descriptor,
            "deposit_derivation_index": 10,
            "change_derivation_index": 10,
            "recovery_paths": [],
            "biggest_remaining_sequence": null,
            "smallest_remaining_sequence": null,
            "metadata": {
                "wallet_alias": null,
                "ledger_hmacs": [],
                "fingerprint_aliases": [],
                "provider_keys": [],
            },
            "participants": {},
            "created_at": 0,
            "balance": {
                "confirmed": 0, "unconfirmed": 0, "immature": 0, "unconfirmed_change": 0,
            },
            "status": "normal",
            "tip_height": 1000,
        });
        let wallet = serde_json::from_value(self.wallet.clone()).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let seen = requests.clone();
        // Ends with the test's process.
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                self.serve(stream, &seen);
            }
        });

        let _ = rustls::crypto::ring::default_provider().install_default();
        let auth = AuthClient::new(
            url.clone(),
            String::new(),
            "test@example.com".to_string(),
            "test".to_string(),
        );
        let tokens = AccessTokenResponse {
            access_token: "test".to_string(),
            expires_at: i64::MAX,
            refresh_token: "test".to_string(),
        };
        let client = BackendClient::connect(auth, url, tokens, network)
            .await
            .unwrap();
        (Arc::new(client.connect_wallet(wallet).0), requests)
    }

    fn serve(&self, mut stream: TcpStream, seen: &Mutex<Vec<String>>) {
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut first = String::new();
        reader.read_line(&mut first).unwrap();
        let mut length = 0;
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
            }
        }
        let mut body = vec![0; length];
        reader.read_exact(&mut body).unwrap();

        let mut words = first.split_whitespace();
        let (method, target) = (words.next().unwrap(), words.next().unwrap());
        seen.lock().unwrap().push(format!("{method} {target}"));
        let url = reqwest::Url::parse(&format!("http://localhost{target}")).unwrap();
        let (status, answer) = self.answer(&url);
        let answer = answer.to_string();
        write!(
            stream,
            "HTTP/1.1 {status} Test\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
            answer.len()
        )
        .unwrap();
    }

    fn answer(&self, url: &reqwest::Url) -> (u16, Value) {
        let query = |name: &str| {
            url.query_pairs()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.into_owned())
        };
        match url
            .path()
            .trim_start_matches(&format!("/v1/wallets/{WALLET}"))
        {
            "/v1/me" => (200, json!({ "sub": "user", "email": "test@example.com" })),
            "" | "/v1/wallets" => (200, json!({ "wallets": [self.wallet] })),
            "/labels/bip329" => {
                let offset: usize = query("offset").unwrap().parse().unwrap();
                let notes: Vec<Value> = self
                    .notes
                    .iter()
                    .skip(offset)
                    .map(|(address, note)| {
                        json!({ "type": "addr", "ref": address.to_string(), "label": note })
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
            path => (404, json!({ "error": format!("not mocked: {path}") })),
        }
    }
}
