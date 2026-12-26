use std::{
    collections::HashMap,
    net::TcpListener,
    process::{Child, Command, Stdio},
    time::Instant,
};

use liana::{
    descriptors::LianaDescriptor,
    miniscript::bitcoin::{
        absolute,
        bip32::{ChildNumber, Fingerprint, Xpriv, Xpub},
        consensus::encode::deserialize_hex,
        hashes::Hash,
        secp256k1::Secp256k1,
        transaction::Version,
        Address, Amount, Block, OutPoint, Transaction, TxIn, TxOut, Txid,
    },
    temp_dir::TempDir,
};
use lianad::{
    commands::{CoinStatus, LabelItem},
    config::{BitcoindConfig, BitcoindRpcAuth},
};
use serde_json::{json, Value};

use super::*;
use crate::{
    app::{
        settings::{AuthConfig, KeyLink, Provider, ProviderKey, WalletId},
        App,
    },
    daemon::embedded::test_vault::{bitcoind_away, electrum_away, DESCRIPTOR},
    dir::NetworkDirectory,
    hw::HardwareWalletConfig,
    loader::start_bitcoind_and_daemon,
    talia_lock::VaultLock,
    utils::{
        mock_connect::{MockConnect, Pays},
        mock_electrum::MockElectrum,
    },
};

const NETWORK: Network = Network::Regtest;
const PINNED_AT: i64 = 1_766_000_000;
const DAY: u32 = 24 * 60 * 60;

/// A vault on Liana Connect as this computer keeps it, beside another vault.
struct Saved {
    _dir: TempDir,
    datadir: LianaDirectory,
    wallet: Arc<Wallet>,
}

impl Saved {
    fn new(descriptor: &str, pinned_at: Option<i64>) -> Self {
        let dir = TempDir::new();
        // The way the engine is told of it: Bitcoin Core opens its wallet by it.
        let datadir = LianaDirectory::new(dir.path().canonicalize().unwrap());
        datadir.network_directory(NETWORK).init().unwrap();
        let auth = AuthConfig::new("user".into(), "test@example.com".into(), "wallet".into());
        let key = Fingerprint::from([1; 4]);
        let mut wallet = Wallet::new(LianaDescriptor::from_str(descriptor).unwrap())
            .with_name("Family vault".to_string())
            .with_alias(Some("Family".to_string()))
            .with_pinned_at(pinned_at)
            .with_remote_backend_auth(auth.clone());
        wallet.keys_aliases = HashMap::from([(key, "Ledger at home".to_string())]);
        wallet.provider_keys = HashMap::from([(
            Fingerprint::from([2; 4]),
            ProviderKey {
                uuid: "key".to_string(),
                token: "token".to_string(),
                provider: Provider {
                    uuid: "provider".to_string(),
                    name: "21st Capital".to_string(),
                },
            },
        )]);
        wallet.hardware_wallets = vec![HardwareWalletConfig {
            kind: "ledger".to_string(),
            fingerprint: key,
            token: "11".repeat(32),
        }];
        let vault = LianaWalletSettings {
            name: "old name".to_string(),
            alias: Some("Family".to_string()),
            descriptor_checksum: wallet.descriptor_checksum.clone(),
            pinned_at,
            keys: Vec::new(),
            hardware_wallets: Vec::new(),
            remote_backend_auth: Some(auth),
            start_internal_bitcoind: None,
            fiat_price: None,
            encrypted_backup_privacy_mode: true,
            device_names: Vec::new(),
            key_links: vec![KeyLink {
                fingerprint: key,
                link: "usb".to_string(),
            }],
            lock: Some(VaultLock {
                wrong_tries: 3,
                ..VaultLock::default()
            }),
        };
        let mut other = vault.clone();
        other.descriptor_checksum = "zzzzzzzz".to_string();
        let settings = LianaSettings {
            wallets: vec![other, vault],
        };
        fs::write(
            datadir
                .network_directory(NETWORK)
                .path()
                .join("settings.json"),
            serde_json::to_vec_pretty(&settings).unwrap(),
        )
        .unwrap();
        Self {
            _dir: dir,
            datadir,
            wallet: Arc::new(wallet),
        }
    }

    fn network_dir(&self) -> NetworkDirectory {
        self.datadir.network_directory(NETWORK)
    }

    fn vault_dir(&self) -> DataDirectory {
        self.network_dir().lianad_data_directory(&self.id())
    }

    fn id(&self) -> WalletId {
        self.wallet.id()
    }

    fn file(&self) -> Value {
        let settings = LianaSettings::from_file(&self.network_dir()).unwrap();
        serde_json::to_value(settings).unwrap()
    }

    fn entry(&self) -> LianaWalletSettings {
        LianaWalletSettings::from_file(&self.network_dir(), |w| w.wallet_id() == self.id())
            .unwrap()
            .unwrap()
    }

    fn saved_server(&self) -> BitcoinBackend {
        DaemonConfig::from_file(Some(self.vault_dir().path().join("daemon.toml")))
            .unwrap()
            .bitcoin_backend
            .unwrap()
    }

    async fn leave(
        &self,
        connect: Arc<dyn Daemon + Sync + Send>,
        server: BitcoinBackend,
    ) -> Result<Opened, Error> {
        leave_connect(
            self.datadir.clone(),
            NETWORK,
            Config::new(false),
            self.wallet.clone(),
            connect,
            server,
        )
        .await
    }
}

fn assert_same(a: &BitcoinBackend, b: &BitcoinBackend) {
    assert_eq!(format!("{a:?}"), format!("{b:?}"));
}

fn address(descriptor: &str, index: u32) -> Address {
    LianaDescriptor::from_str(descriptor)
        .unwrap()
        .receive_descriptor()
        .derive(
            ChildNumber::from_normal_idx(index).unwrap(),
            &Secp256k1::verification_only(),
        )
        .address(NETWORK)
}

fn pay(address: &Address, from: u8) -> Transaction {
    Transaction {
        version: Version::TWO,
        lock_time: absolute::LockTime::ZERO,
        input: vec![TxIn {
            previous_output: OutPoint::new(Txid::from_byte_array([from; 32]), 0),
            ..Default::default()
        }],
        output: vec![TxOut {
            value: Amount::from_sat(100_000),
            script_pubkey: address.script_pubkey(),
        }],
    }
}

fn draft_of(coin: OutPoint, to: &Address) -> Psbt {
    let mut tx = pay(to, 0);
    tx.input[0].previous_output = coin;
    tx.output[0].value = Amount::from_sat(90_000);
    Psbt::from_unsigned_tx(tx).unwrap()
}

/// The vault's coins once there are `count` of them with this status.
async fn coins(
    daemon: &Arc<dyn Daemon + Sync + Send>,
    status: CoinStatus,
    count: usize,
) -> Vec<OutPoint> {
    let start = Instant::now();
    loop {
        let coins = daemon.list_coins(&[status], &[]).await.unwrap().coins;
        if coins.len() == count {
            return coins.into_iter().map(|coin| coin.outpoint).collect();
        }
        assert!(
            start.elapsed() < Duration::from_secs(80),
            "{} coins {:?}, not {}",
            coins.len(),
            status,
            count
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

#[tokio::test]
async fn a_connect_vault_moves_to_another_server_with_all_it_has() {
    let saved = Saved::new(DESCRIPTOR, Some(PINNED_AT));
    let before = saved.file();
    // The coin is past the first addresses, as in a vault in use.
    let (paid, note) = (address(DESCRIPTOR, 14), address(DESCRIPTOR, 3));
    let tx = pay(&paid, 7);
    let coin = OutPoint::new(tx.compute_txid(), 0);
    let time = 1_700_000_000;
    let mut connect = MockConnect::default().with_transaction(time, &tx, &[(Pays::Deposit, &paid)]);
    connect.notes = [(note.to_string(), "Rent".to_string())].into();
    connect.drafts = vec![draft_of(coin, &note)];
    let (connect, _) = connect.open(DESCRIPTOR, NETWORK).await;
    let server = MockElectrum::new(NETWORK)
        .block(time, vec![tx])
        .block(time + 600, vec![pay(&address(DESCRIPTOR, 0), 8)])
        .open();

    let opened = saved.leave(connect, server.clone()).await.unwrap();

    // It runs here, with its coins, its note, its addresses and its draft.
    let daemon = opened.daemon;
    assert!(daemon.backend().is_embedded());
    assert!(coins(&daemon, CoinStatus::Confirmed, 2)
        .await
        .contains(&coin));
    let item = LabelItem::Address(note.clone());
    let labels = daemon.get_labels(&[item].into()).await.unwrap();
    assert_eq!(labels.get(&note.to_string()).unwrap(), "Rent");
    assert!(daemon.get_info().await.unwrap().receive_index >= 10);
    restore_waiting_drafts(&daemon, saved.vault_dir().path()).await;
    let drafts = daemon.list_spend_txs().await.unwrap().spend_txs;
    assert_eq!(drafts.len(), 1);
    assert!(!saved.vault_dir().path().join(DRAFTS_FILE).exists());
    assert_eq!(opened.wallet.id(), saved.id());
    assert!(opened.wallet.remote_backend_auth.is_none());

    // Only its own entry changed, and there only what the move changes.
    let after = saved.file();
    assert_eq!(before["wallets"][0], after["wallets"][0]);
    let entry = &after["wallets"][1];
    for same in [
        "alias",
        "descriptor_checksum",
        "pinned_at",
        "lock",
        "key_links",
        "encrypted_backup_privacy_mode",
    ] {
        assert_eq!(before["wallets"][1][same], entry[same], "{same}");
    }
    let entry = saved.entry();
    assert_eq!(entry.name, "Family vault");
    assert!(entry.remote_backend_auth.is_none());
    assert_eq!(entry.start_internal_bitcoind, Some(false));
    assert_eq!(
        format!("{:?}", entry.hardware_wallets),
        format!("{:?}", saved.wallet.hardware_wallets)
    );
    assert_eq!(
        entry.keys_aliases()[&Fingerprint::from([1; 4])],
        "Ledger at home"
    );
    assert_eq!(
        entry.provider_keys()[&Fingerprint::from([2; 4])].uuid,
        "key"
    );
    assert_same(&saved.saved_server(), &server);

    // And it opens again as any vault does.
    daemon.stop().await.unwrap();
    let (daemon, ..) =
        start_bitcoind_and_daemon(saved.datadir.clone(), false, NETWORK, saved.entry())
            .await
            .unwrap();
    assert!(daemon.node_unreachable().is_none());
    coins(&daemon, CoinStatus::Confirmed, 2).await;
}

#[tokio::test]
async fn a_draft_waits_until_its_coin_is_found() {
    let saved = Saved::new(DESCRIPTOR, Some(PINNED_AT));
    let (connect, _) = MockConnect::default().open(DESCRIPTOR, NETWORK).await;
    let tx = pay(&address(DESCRIPTOR, 0), 7);
    let known = OutPoint::new(tx.compute_txid(), 0);
    let unknown = OutPoint::new(Txid::from_byte_array([9; 32]), 0);
    let server = MockElectrum::new(NETWORK).block(1_700_000_000, vec![tx]);
    let opened = saved.leave(connect, server.open()).await.unwrap();
    coins(&opened.daemon, CoinStatus::Confirmed, 1).await;

    let dir = saved.vault_dir();
    let to = address(DESCRIPTOR, 5);
    let waiting = draft_of(unknown, &to);
    let drafts = vec![draft_of(known, &to), waiting.clone()];
    restore_drafts(&opened.daemon, dir.path(), drafts)
        .await
        .unwrap();
    for _ in 0..2 {
        let drafts = opened.daemon.list_spend_txs().await.unwrap().spend_txs;
        assert_eq!(drafts.len(), 1);
        let kept = fs::read(dir.path().join(DRAFTS_FILE)).unwrap();
        let kept: Vec<String> = serde_json::from_slice(&kept).unwrap();
        assert_eq!(kept, [waiting.to_string()]);
        restore_waiting_drafts(&opened.daemon, dir.path()).await;
    }
}

#[tokio::test]
async fn a_vault_stays_on_connect_when_the_server_does_not_answer() {
    // An old vault's folder is the network's own, with every vault's settings.
    for pinned_at in [Some(PINNED_AT), None] {
        let saved = Saved::new(DESCRIPTOR, pinned_at);
        let kept = saved.network_dir().path().join("kept.txt");
        fs::write(&kept, "kept").unwrap();
        let before = saved.file();
        for server in [electrum_away(), bitcoind_away(saved.datadir.path())] {
            let (connect, _) = MockConnect::default().open(DESCRIPTOR, NETWORK).await;
            let e = saved.leave(connect, server).await.unwrap_err();
            assert!(
                matches!(e, Error::Daemon(DaemonError::NodeUnreachable(_))),
                "{:?}",
                e
            );
            assert_eq!(saved.file(), before);
            assert!(!saved.vault_dir().sqlite_db_file_path().exists());
            assert!(!saved.vault_dir().path().join("daemon.toml").exists());
            assert_eq!(saved.vault_dir().path().exists(), pinned_at.is_none());
            assert_eq!(fs::read_to_string(&kept).unwrap(), "kept");
        }
    }
}

#[tokio::test]
async fn only_a_vault_on_connect_leaves_it() {
    // Moved already, by another window: its data here is the vault's own.
    let saved = Saved::new(DESCRIPTOR, Some(PINNED_AT));
    let (connect, _) = MockConnect::default().open(DESCRIPTOR, NETWORK).await;
    let server = || MockElectrum::new(NETWORK).open();
    saved.leave(connect.clone(), server()).await.unwrap();
    let before = saved.file();
    saved.leave(connect, server()).await.unwrap_err();
    assert_eq!(saved.file(), before);
    assert!(saved.vault_dir().sqlite_db_file_path().exists());

    // Another old vault's data in the folder both would use.
    let saved = Saved::new(DESCRIPTOR, None);
    fs::write(saved.vault_dir().sqlite_db_file_path(), "another vault").unwrap();
    let (connect, _) = MockConnect::default().open(DESCRIPTOR, NETWORK).await;
    saved.leave(connect, server()).await.unwrap_err();
    assert_eq!(
        fs::read_to_string(saved.vault_dir().sqlite_db_file_path()).unwrap(),
        "another vault"
    );
}

#[tokio::test]
async fn a_node_looks_from_before_the_oldest_transaction() {
    let paid = address(DESCRIPTOR, 0);
    let (connect, _) = MockConnect::default()
        .transaction(1_700_000_000, &[(Pays::Deposit, &paid)])
        .transaction(1_600_000_000, &[(Pays::Deposit, &paid)])
        .open(DESCRIPTOR, NETWORK)
        .await;
    assert_eq!(history_start(&connect).await.unwrap(), 1_600_000_000 - DAY);

    // Without any, from yesterday: one may be on its way.
    let (connect, _) = MockConnect::default().open(DESCRIPTOR, NETWORK).await;
    let since = history_start(&connect).await.unwrap();
    let now = now().as_secs() as u32;
    assert!((now - DAY - 60..=now - DAY).contains(&since), "{}", since);

    // Unknown history is not taken for none.
    let mut connect = MockConnect::default();
    connect.no_transactions = true;
    let (connect, _) = connect.open(DESCRIPTOR, NETWORK).await;
    assert!(history_start(&connect).await.is_err());
}

/// A Bitcoin Core node of the test's own, with a vault's keys in it.
struct Core {
    process: Child,
    dir: TempDir,
    port: u16,
    descriptor: String,
}

impl Drop for Core {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

impl Core {
    /// Its clock starts at this time: a wallet passes over blocks older than itself.
    async fn start(seed: u8, time: u32, args: &[&str]) -> Self {
        let _ = rustls::crypto::ring::default_provider().install_default();
        let bitcoind = std::env::var("TALIA_TEST_BITCOIND").expect("the path of bitcoind");
        let dir = TempDir::new();
        let port = TcpListener::bind("127.0.0.1:0")
            .and_then(|listener| listener.local_addr())
            .unwrap()
            .port();
        let process = Command::new(bitcoind)
            .arg("-regtest")
            .arg(format!("-datadir={}", dir.path().display()))
            .arg(format!("-rpcport={port}"))
            .args(["-listen=0", "-fallbackfee=0.0001"])
            .args(args)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let secp = Secp256k1::new();
        let keys = [seed, seed + 1].map(|b| Xpriv::new_master(NETWORK, &[b; 32]).unwrap());
        let public = keys.map(|key| {
            let xpub = Xpub::from_priv(&secp, &key);
            format!("[{}]{}/<0;1>/*", xpub.fingerprint(), xpub)
        });
        let script =
            |a: &str, b: &str| format!("wsh(or_d(pk({a}),and_v(v:pkh({b}),older(65535))))");
        let core = Self {
            process,
            dir,
            port,
            descriptor: LianaDescriptor::from_str(&script(&public[0], &public[1]))
                .unwrap()
                .to_string(),
        };
        let start = Instant::now();
        while core.ask("", "getblockchaininfo", json!([])).await.is_err() {
            assert!(start.elapsed() < Duration::from_secs(30), "no bitcoind");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        core.rpc("", "setmocktime", json!([time])).await;
        core.rpc("", "createwallet", json!(["miner"])).await;
        core.rpc("", "createwallet", json!(["keys", false, true]))
            .await;
        let private = script(&format!("{}/0/*", keys[0]), &format!("{}/0/*", keys[1]));
        let info = core.rpc("", "getdescriptorinfo", json!([private])).await;
        let desc = format!("{private}#{}", info["checksum"].as_str().unwrap());
        let import = json!([[{ "desc": desc, "timestamp": 0, "range": 100 }]]);
        let imported = core.rpc("keys", "importdescriptors", import).await;
        assert_eq!(imported[0]["success"], true, "{imported}");
        core
    }

    async fn ask(&self, wallet: &str, method: &str, params: Value) -> Result<Value, String> {
        let cookie = std::fs::read_to_string(self.cookie()).map_err(|e| e.to_string())?;
        let (user, password) = cookie.split_once(':').unwrap();
        let path = if wallet.is_empty() {
            String::new()
        } else {
            format!("wallet/{wallet}")
        };
        let answer: Value = reqwest::Client::new()
            .post(format!("http://127.0.0.1:{}/{path}", self.port))
            .basic_auth(user, Some(password))
            .json(&json!({ "id": 1, "method": method, "params": params }))
            .send()
            .await
            .map_err(|e| e.to_string())?
            .json()
            .await
            .map_err(|e| e.to_string())?;
        match &answer["error"] {
            Value::Null => Ok(answer["result"].clone()),
            e => Err(e.to_string()),
        }
    }

    async fn rpc(&self, wallet: &str, method: &str, params: Value) -> Value {
        self.ask(wallet, method, params)
            .await
            .unwrap_or_else(|e| panic!("{}: {}", method, e))
    }

    fn cookie(&self) -> PathBuf {
        self.dir.path().join("regtest").join(".cookie")
    }

    fn server(&self) -> BitcoinBackend {
        BitcoinBackend::Bitcoind(BitcoindConfig {
            rpc_auth: BitcoindRpcAuth::CookieFile(self.cookie()),
            addr: ([127, 0, 0, 1], self.port).into(),
        })
    }

    async fn mine(&self, blocks: u32) {
        let to = self.rpc("miner", "getnewaddress", json!([])).await;
        self.rpc("", "generatetoaddress", json!([blocks, to])).await;
    }

    /// A payment into the vault, in a block of this time. Zero for now.
    async fn deposit(&self, index: u32, time: u32) -> Transaction {
        self.rpc("", "setmocktime", json!([time])).await;
        let to = address(&self.descriptor, index).to_string();
        let txid = self.rpc("miner", "sendtoaddress", json!([to, 0.5])).await;
        self.mine(1).await;
        let tx = self.rpc("miner", "gettransaction", json!([txid])).await;
        deserialize_hex(tx["hex"].as_str().unwrap()).unwrap()
    }

    /// The vault's coin of this payment is spent, signed with its key.
    async fn spend(&self, tx: &Transaction, index: u32) {
        let script = address(&self.descriptor, index).script_pubkey();
        let vout = tx.output.iter().position(|o| o.script_pubkey == script);
        let to = self.rpc("miner", "getnewaddress", json!([])).await;
        let input = json!([{ "txid": tx.compute_txid().to_string(), "vout": vout.unwrap() }]);
        let options = json!({ "inputs": input, "add_to_wallet": true });
        let sent = self
            .rpc("keys", "sendall", json!([[to], null, "unset", 2, options]))
            .await;
        assert_eq!(sent["complete"], true, "{sent}");
        self.mine(1).await;
    }

    /// The same chain, as an Electrum server serves it.
    async fn electrum(&self) -> BitcoinBackend {
        let count = self.rpc("", "getblockcount", json!([])).await;
        let mut blocks: Vec<Block> = Vec::new();
        for height in 0..=count.as_u64().unwrap() {
            let hash = self.rpc("", "getblockhash", json!([height])).await;
            let block = self.rpc("", "getblock", json!([hash, 0])).await;
            blocks.push(deserialize_hex(block.as_str().unwrap()).unwrap());
        }
        MockElectrum::with_blocks(blocks).open()
    }

    /// The vault on Liana Connect, which knows of these payments.
    async fn connect(&self, paid: &[(u32, u32, &Transaction)]) -> Arc<dyn Daemon + Sync + Send> {
        let mut connect = MockConnect::default();
        for (time, index, tx) in paid {
            let to = address(&self.descriptor, *index);
            let outputs: Vec<_> = tx
                .output
                .iter()
                .map(|output| {
                    if output.script_pubkey == to.script_pubkey() {
                        (Pays::Deposit, to.clone())
                    } else {
                        let other = Address::from_script(&output.script_pubkey, NETWORK);
                        (Pays::External, other.unwrap())
                    }
                })
                .collect();
            let outputs: Vec<_> = outputs.iter().map(|(pays, to)| (*pays, to)).collect();
            connect = connect.with_transaction(*time, tx, &outputs);
        }
        let rent = address(&self.descriptor, 0).to_string();
        connect.notes = [(rent, "Rent".to_string())].into();
        connect.open(&self.descriptor, NETWORK).await.0
    }
}

fn app(opened: Opened) -> App {
    let Opened {
        cache,
        wallet,
        config,
        daemon,
        datadir,
    } = opened;
    App::new(cache, wallet, config, daemon, datadir, None, None).0
}

fn change(app: &mut App, server: BitcoinBackend) -> Result<(), Error> {
    let mut config = app.daemon.config().cloned().unwrap();
    config.bitcoin_backend = Some(server);
    app.load_daemon_config(app.cache.datadir_path.clone(), config)
}

#[test]
#[ignore = "run with TALIA_TEST_BITCOIND=/path/to/bitcoind"]
fn a_connect_vault_moves_to_core_then_to_electrum() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let _guard = runtime.enter();
    let old = now().as_secs() as u32 - 40 * DAY;
    let (core, first, second) = runtime.block_on(async {
        let core = Core::start(10, old, &[]).await;
        core.mine(101).await;
        let first = core.deposit(0, old + DAY).await;
        let second = core.deposit(1, old + 20 * DAY).await;
        core.rpc("", "setmocktime", json!([0])).await;
        core.mine(1).await;
        (core, first, second)
    });
    let saved = Saved::new(&core.descriptor, Some(PINNED_AT));

    // The node had never seen the vault, and its coins are weeks old.
    let opened = runtime.block_on(async {
        let paid = [(old + DAY, 0, &first), (old + 20 * DAY, 1, &second)];
        let connect = core.connect(&paid).await;
        let opened = saved.leave(connect, core.server()).await.unwrap();
        coins(&opened.daemon, CoinStatus::Confirmed, 2).await;
        core.spend(&first, 0).await;
        coins(&opened.daemon, CoinStatus::Spent, 1).await;
        opened
    });
    assert_same(&saved.saved_server(), &core.server());

    // As if Talia Desktop ran that node.
    let mut app = app(opened);
    runtime.block_on(app.daemon.stop()).unwrap();
    let config = app.daemon.config().cloned().unwrap();
    app.daemon = Arc::new(
        EmbeddedDaemon::start(config)
            .unwrap()
            .with_managed_node(true),
    );
    let electrum = runtime.block_on(async {
        core.deposit(2, 0).await;
        core.electrum().await
    });
    change(&mut app, electrum.clone()).unwrap();
    assert!(!app.daemon.managed_node());
    assert_same(&saved.saved_server(), &electrum);
    assert_eq!(saved.entry().start_internal_bitcoind, Some(false));
    runtime.block_on(async {
        coins(&app.daemon, CoinStatus::Confirmed, 2).await;
        coins(&app.daemon, CoinStatus::Spent, 1).await;
        app.daemon.stop().await.unwrap();
    });
}

#[test]
#[ignore = "run with TALIA_TEST_BITCOIND=/path/to/bitcoind"]
fn an_electrum_vault_moves_to_a_node_that_never_saw_it_and_back() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let _guard = runtime.enter();
    let old = now().as_secs() as u32 - 40 * DAY;
    let (core, first, saved, opened) = runtime.block_on(async {
        let core = Core::start(20, old, &[]).await;
        core.mine(101).await;
        let first = core.deposit(0, old + DAY).await;
        core.deposit(1, old + 20 * DAY).await;
        core.rpc("", "setmocktime", json!([0])).await;
        core.mine(1).await;
        let saved = Saved::new(&core.descriptor, Some(PINNED_AT));
        let connect = core.connect(&[(old + DAY, 0, &first)]).await;
        let opened = saved.leave(connect, core.electrum().await).await.unwrap();
        coins(&opened.daemon, CoinStatus::Confirmed, 2).await;
        (core, first, saved, opened)
    });
    let electrum = saved.saved_server();
    let mut app = app(opened);

    // Before the vault's last scan is over, it may not know its oldest coin.
    let polled = Instant::now();
    while runtime
        .block_on(app.daemon.get_info())
        .unwrap()
        .last_poll_timestamp
        .is_none()
    {
        assert!(polled.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(100));
    }
    change(&mut app, core.server()).unwrap();
    assert_same(&saved.saved_server(), &core.server());
    runtime.block_on(async {
        // An old coin's spend is seen only by a node that knows the coin.
        core.spend(&first, 0).await;
        core.deposit(2, 0).await;
        coins(&app.daemon, CoinStatus::Spent, 1).await;
        coins(&app.daemon, CoinStatus::Confirmed, 2).await;
        let note = address(&core.descriptor, 0);
        let item = LabelItem::Address(note.clone());
        let labels = app.daemon.get_labels(&[item].into()).await.unwrap();
        assert_eq!(labels.get(&note.to_string()).unwrap(), "Rent");
    });

    // Back to the server, then to the node, which holds the vault by now.
    change(&mut app, electrum).unwrap();
    change(&mut app, core.server()).unwrap();
    runtime.block_on(async {
        coins(&app.daemon, CoinStatus::Confirmed, 2).await;
        app.daemon.stop().await.unwrap();
    });
}

#[test]
#[ignore = "run with TALIA_TEST_BITCOIND=/path/to/bitcoind"]
fn a_vault_does_not_move_to_a_node_without_its_blocks() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let _guard = runtime.enter();
    let old = now().as_secs() as u32 - 40 * DAY;
    let (core, connect, saved, opened, other) = runtime.block_on(async {
        let core = Core::start(30, old, &["-prune=1", "-fastprune"]).await;
        core.mine(101).await;
        let first = core.deposit(0, old + DAY).await;
        let electrum = core.electrum().await;
        for day in 2..12 {
            core.rpc("", "setmocktime", json!([old + day * DAY])).await;
            core.mine(100).await;
        }
        core.rpc("", "pruneblockchain", json!([600])).await;
        let paid = [(old + DAY, 0, &first)];
        let saved = Saved::new(&core.descriptor, Some(PINNED_AT));
        let opened = saved
            .leave(core.connect(&paid).await, electrum)
            .await
            .unwrap();
        coins(&opened.daemon, CoinStatus::Confirmed, 1).await;
        let connect = core.connect(&paid).await;
        let other = Saved::new(&core.descriptor, Some(PINNED_AT));
        (core, connect, saved, opened, other)
    });
    let refused = |e: Error| {
        assert!(
            matches!(&e, Error::Message(text) if *text == t!("settings-server-no-history")),
            "{:?}",
            e
        )
    };

    // One on this computer goes on with the server it had.
    let electrum = saved.saved_server();
    let mut app = app(opened);
    refused(change(&mut app, core.server()).unwrap_err());
    assert_same(&saved.saved_server(), &electrum);
    assert!(!saved.vault_dir().lianad_watchonly_wallet_path().exists());
    assert!(app.daemon.node_unreachable().is_none());
    runtime.block_on(async {
        coins(&app.daemon, CoinStatus::Confirmed, 1).await;
        app.daemon.stop().await.unwrap();
    });

    // One on Liana Connect stays there.
    let before = other.file();
    refused(
        runtime
            .block_on(other.leave(connect, core.server()))
            .unwrap_err(),
    );
    assert_eq!(other.file(), before);
    assert!(!other.vault_dir().path().exists());
}

mod to_connect;
