//! The refresh's building and sending, against a mock daemon and made-up
//! keys from fixed test seeds.

use std::{collections::BTreeMap, str::FromStr, sync::Arc};

use liana::{
    descriptors::{LianaDescriptor, LianaPolicy, PathInfo},
    miniscript::{
        bitcoin::{
            absolute::LockTime,
            bip32::{ChildNumber, DerivationPath, Xpriv, Xpub},
            secp256k1, Amount, Network, OutPoint, Sequence, Txid,
        },
        descriptor::DescriptorPublicKey,
    },
    spend::{create_spend, AddrInfo, CandidateCoin, SpendOutputAddress, SpendTxFees, TxGetter},
};
use serde_json::json;

use super::*;
use crate::{daemon::client::Lianad, utils::mock::Daemon as MockDaemon};

struct NoTx;
impl TxGetter for NoTx {
    fn get_tx(&mut self, _txid: &Txid) -> Option<liana::miniscript::bitcoin::Transaction> {
        None
    }
}

fn key(seed: u8) -> DescriptorPublicKey {
    let secp = secp256k1::Secp256k1::new();
    let master = Xpriv::new_master(Network::Testnet, &[seed; 32]).unwrap();
    let fp = master.fingerprint(&secp);
    let path = DerivationPath::from_str("m/48'/1'/0'/2'").unwrap();
    let xpub = Xpub::from_priv(&secp, &master.derive_priv(&secp, &path).unwrap());
    DescriptorPublicKey::from_str(&format!("[{fp}/48'/1'/0'/2']{xpub}/<0;1>/*")).unwrap()
}

/// Two keys of the client's, both needed, and a later layer.
fn descriptor() -> LianaDescriptor {
    let policy = LianaPolicy::new(
        PathInfo::Multi(2, vec![key(1), key(2)]),
        BTreeMap::from([(65_535, PathInfo::Single(key(3)))]),
    )
    .unwrap();
    LianaDescriptor::new(policy)
}

fn outpoint(i: u32) -> OutPoint {
    OutPoint::new(Txid::from_str(&format!("{:064x}", 0xa11ce + i)).unwrap(), 0)
}

/// What the daemon builds for one coin: the coin in, one output at the
/// change address `i` of the vault.
fn refresh_of(desc: &LianaDescriptor, coins: &[u32], sats: u64) -> Psbt {
    let secp = secp256k1::Secp256k1::verification_only();
    let candidates: Vec<CandidateCoin> = coins
        .iter()
        .map(|i| CandidateCoin {
            outpoint: outpoint(*i),
            amount: Amount::from_sat(sats),
            deriv_index: ChildNumber::from_normal_idx(*i).unwrap(),
            is_change: false,
            must_select: true,
            sequence: Some(Sequence::ENABLE_RBF_NO_LOCKTIME),
            ancestor_info: None,
        })
        .collect();
    let index = ChildNumber::from_normal_idx(100 + coins[0]).unwrap();
    let addr = desc
        .change_descriptor()
        .derive(index, &secp)
        .address(Network::Testnet);
    create_spend(
        desc,
        &secp,
        &mut NoTx,
        &[],
        &candidates,
        SpendTxFees::Regular(3),
        SpendOutputAddress {
            addr,
            info: Some(AddrInfo {
                index,
                is_change: true,
            }),
        },
        LockTime::from_height(80_000).unwrap(),
    )
    .unwrap()
    .psbt
}

fn ask(i: u32) -> Option<serde_json::Value> {
    // ONE coin, no destination and no change address: the daemon picks the
    // vault's next address, a new one for every coin.
    Some(json!({"method": "createspend", "params": [{}, [outpoint(i).to_string()], 3]}))
}

fn built(psbt: &Psbt) -> Result<serde_json::Value, crate::daemon::DaemonError> {
    Ok(json!({ "psbt": psbt.to_string(), "warnings": [] }))
}

type Answer = (
    Option<serde_json::Value>,
    Result<serde_json::Value, crate::daemon::DaemonError>,
);

/// The drafts the vault holds when a build starts.
fn drafts_held(psbts: &[&Psbt]) -> Answer {
    (
        Some(json!({"method": "listspendtxs", "params": null})),
        Ok(json!({ "spend_txs": psbts
            .iter()
            .map(|psbt| json!({ "psbt": psbt.to_string(), "updated_at": null }))
            .collect::<Vec<_>>() })),
    )
}

fn no_drafts() -> Answer {
    drafts_held(&[])
}

/// One transaction per coin, a fresh address each, each saved as a draft;
/// a coin too small to pay its own fee is left out and named, and the rest
/// go on.
#[tokio::test]
async fn one_transaction_per_coin_and_dust_is_left_out() {
    let desc = descriptor();
    let (first, third) = (
        refresh_of(&desc, &[1], 50_000),
        refresh_of(&desc, &[3], 70_000),
    );
    let daemon = MockDaemon::new(vec![
        no_drafts(),
        (ask(1), built(&first)),
        (None, Ok(json!({}))), // updatespend: the draft
        (ask(2), Ok(json!({ "missing": 212 }))),
        (ask(3), built(&third)),
        (None, Ok(json!({}))),
    ]);
    let daemon: Arc<dyn Daemon + Sync + Send> = Arc::new(Lianad::new(daemon.run()));
    let coins = vec![
        (outpoint(1), Amount::from_sat(50_000)),
        (outpoint(2), Amount::from_sat(300)),
        (outpoint(3), Amount::from_sat(70_000)),
    ];
    let built = build(daemon, coins, 3, Network::Testnet, Vec::new(), desc)
        .await
        .unwrap();
    assert_eq!(built.total, 3);
    assert_eq!(built.legs.len(), 2);
    for (leg, coin) in built.legs.iter().zip([1, 3]) {
        assert!(plan::is_one_coin_refresh(&leg.psbt, &outpoint(coin)));
        assert_eq!(leg.outpoint, outpoint(coin));
        // What arrives is the coin minus its own fee.
        assert_eq!(
            leg.amount + leg.fee,
            Amount::from_sat(if coin == 1 { 50_000 } else { 70_000 })
        );
    }
    assert_ne!(built.legs[0].destination, built.legs[1].destination);
    assert_eq!(
        built.skipped,
        vec![Skipped {
            outpoint: outpoint(2),
            amount: Amount::from_sat(300),
            reason: SkipReason::TooSmall,
        }]
    );
}

/// A transaction that is not exactly one coin in and one output is never a
/// leg of a refresh, and is not saved.
#[tokio::test]
async fn another_shape_is_never_signed() {
    let desc = descriptor();
    let two_coins = refresh_of(&desc, &[1, 2], 50_000);
    let daemon = MockDaemon::new(vec![no_drafts(), (ask(1), built(&two_coins))]);
    let daemon: Arc<dyn Daemon + Sync + Send> = Arc::new(Lianad::new(daemon.run()));
    let built = build(
        daemon,
        vec![(outpoint(1), Amount::from_sat(50_000))],
        3,
        Network::Testnet,
        Vec::new(),
        desc,
    )
    .await
    .unwrap();
    assert!(built.legs.is_empty());
    assert!(matches!(built.skipped[0].reason, SkipReason::Other(_)));
}

fn panel_with(legs: usize) -> (RefreshPanel, Arc<dyn Daemon + Sync + Send>) {
    let desc = descriptor();
    let wallet = Arc::new(Wallet::new(desc.clone()));
    let mut panel = RefreshPanel::new(wallet, &Cache::default(), &[], Network::Testnet);
    panel.waiting = None;
    panel.legs = (1..=legs as u32)
        .map(|i| {
            let psbt = refresh_of(&desc, &[i], 50_000);
            Leg {
                outpoint: outpoint(i),
                txid: psbt.unsigned_tx.compute_txid(),
                amount: psbt.unsigned_tx.output[0].value,
                fee: psbt.fee().unwrap(),
                destination: String::new(),
                psbt,
                finalized: false,
                sent: false,
                error: None,
            }
        })
        .collect();
    let daemon: Arc<dyn Daemon + Sync + Send> =
        Arc::new(Lianad::new(MockDaemon::new(Vec::new()).run()));
    (panel, daemon)
}

/// A failed broadcast is reported for its coin and kept; the others still
/// go, one after another.
#[test]
fn one_failure_never_stops_the_others() {
    let (mut panel, daemon) = panel_with(3);
    panel.phase = Phase::Sending;
    panel.sending = Some(0);
    let _ = panel.on_event(
        daemon.clone(),
        Event::LegSent {
            index: 0,
            result: Ok(()),
        },
    );
    assert_eq!(panel.sending, Some(1));
    let _ = panel.on_event(
        daemon.clone(),
        Event::LegSent {
            index: 1,
            result: Err("refused".into()),
        },
    );
    assert_eq!(panel.sending, Some(2));
    assert_eq!(panel.phase, Phase::Sending);
    let _ = panel.on_event(
        daemon,
        Event::LegSent {
            index: 2,
            result: Ok(()),
        },
    );
    assert_eq!(panel.sending, None);
    assert_eq!(panel.phase, Phase::Sent);
    assert_eq!(plan::outcome(&panel.legs), plan::Outcome::PartlySent);
    assert!(panel.legs[0].sent && panel.legs[2].sent);
    assert!(!panel.legs[1].sent);
    assert_eq!(panel.legs[1].error.as_deref(), Some("refused"));
    // "Try the rest again" asks only for the one that did not go out.
    assert_eq!(panel.next_unsent(0), Some(1));
}

/// Every transaction of the panel's session is answered in its turn: sent, or
/// refused by the network.
fn answer(panel: &mut RefreshPanel, daemon: &Arc<dyn Daemon + Sync + Send>, sent: &[bool]) {
    panel.phase = Phase::Sending;
    panel.sending = panel.next_unsent(0);
    for sent in sent {
        let index = panel.sending.expect("one is being sent");
        let result = sent.then_some(()).ok_or_else(|| "refused".to_string());
        let _ = panel.on_event(daemon.clone(), Event::LegSent { index, result });
    }
    assert_eq!(panel.phase, Phase::Sent);
}

/// The session ends on the Sent page: the link of one transaction with its
/// code, or a link for each of several.
#[test]
fn a_session_ends_on_the_sent_page() {
    for legs in [1, 3] {
        let (mut panel, daemon) = panel_with(legs);
        answer(&mut panel, &daemon, &vec![true; legs]);
        let ended = panel.ended.as_ref().unwrap();
        assert_eq!(ended.urls.len(), legs);
        assert_eq!(ended.link.is_some(), legs == 1);
        assert_eq!(panel.page_key(), 1);
        // It is over: the menu's entry opens a fresh page.
        assert!(!panel.keep_state());
        let _ = panel.view(&Cache::default());
        let _ = panel.act(daemon, &Cache::default(), Action::Done);
        assert_eq!(panel.phase, Phase::Pick);
        assert!(panel.ended.is_none() && panel.legs.is_empty());
        assert_eq!(panel.page_key(), 0);
    }
}

/// Partly sent: the page follows the ones on their way, and stays until the
/// rest went out too.
#[test]
fn a_partly_sent_session_waits_for_the_rest() {
    let (mut panel, daemon) = panel_with(3);
    answer(&mut panel, &daemon, &[true, false, false]);
    let first = panel.legs[0].txid.to_string();
    let ended = panel.ended.as_ref().unwrap();
    assert!(ended.urls.len() == 1 && ended.urls[0].ends_with(&first));
    assert!(ended.link.is_some());
    assert!(panel.keep_state());
    let _ = panel.view(&Cache::default());
    answer(&mut panel, &daemon, &[true, true]);
    assert_eq!(panel.ended.as_ref().unwrap().urls.len(), 3);
    assert!(!panel.keep_state());
}

/// Nothing went out: no Sent page and nothing to follow.
#[test]
fn nothing_sent_is_no_sent_page() {
    let (mut panel, daemon) = panel_with(2);
    answer(&mut panel, &daemon, &[false, false]);
    assert!(panel.ended.is_none());
    assert_eq!(plan::outcome(&panel.legs), plan::Outcome::NothingSent);
    assert!(panel.keep_state());
    let _ = panel.view(&Cache::default());
}

/// A vault with no key of 21st Capital on its primary path never goes to
/// us: after one of its two keys the way on is the other key, and asking
/// for a co-signature does nothing.
#[test]
fn a_vault_without_our_key_never_asks_us() {
    let (mut panel, daemon) = panel_with(2);
    let cast = panel.cast().expect("two keys of the client's");
    assert_eq!(cast.cosign_fp, None);
    assert_eq!(cast.customer_fps.len(), 2);
    panel.signed_fps = vec![cast.customer_fps[0]];
    panel.phase = Phase::Choose;
    let plan = panel.plan();
    assert!(!plan.can_cosign && !plan.stuck);
    assert_eq!(plan.own_keys_left, vec![cast.customer_fps[1]]);
    let _ = panel.act(daemon, &Cache::default(), Action::AskCosign);
    assert_eq!(panel.phase, Phase::Choose);
}

/// The codes' fields take six digits and nothing else; the sixth digit of
/// the email code moves on by itself.
#[test]
fn six_digits_move_on() {
    assert_eq!(code_of("12 34"), Some("1234".into()));
    assert_eq!(code_of("1234567"), None);
    assert_eq!(code_of("12a"), None);
    let (mut panel, daemon) = panel_with(1);
    panel.phase = Phase::Cosign;
    panel.cosign.step = CodeStep::Email;
    let _ = panel.act(
        daemon,
        &Cache::default(),
        Action::EmailCode("123456".into()),
    );
    assert_eq!(panel.cosign.step, CodeStep::Authenticator);
}

/// A fee out of all proportion waits for the client's word before anything
/// goes out.
#[test]
fn an_absurd_fee_is_asked_about_first() {
    let (mut panel, daemon) = panel_with(2);
    panel.legs[1].fee = Amount::from_sat(150_000);
    panel.legs[1].amount = Amount::from_sat(400_000);
    panel.phase = Phase::Sending;
    let _ = panel.send_all(daemon, false);
    assert_eq!(panel.fee_ask, Some(Amount::from_sat(150_000)));
    assert_eq!(panel.sending, None);
}

/// Talia: the refresh's signing window registers the vault on a device that
/// does not hold it yet, then signs every transaction by itself, as the
/// signing window does (decided 2026-12-01, after a phone test: a Ledger
/// Nano X without the vault answered "This signing device cannot do this").
/// Run as the app runs it: the poll every 2 seconds, each task's messages
/// fed back, devices on the bench answering in their library's own words.
mod register_first {
    use std::time::Duration;

    use super::*;
    use crate::{
        app::{cache::Cache, state::State},
        dir::LianaDirectory,
        hw::fake::{Bench, Harness, Window},
    };

    /// The vault's saved name, and the client's name for it.
    const SAVED: &str = "Liana-refresh1";
    const CLIENT: &str = "Testvault 1510";

    /// The master fingerprint of the client's first key.
    fn first_key() -> String {
        key_of(1)
    }

    /// The master fingerprint of the client's key from seed `seed`.
    fn key_of(seed: u8) -> String {
        let secp = secp256k1::Secp256k1::new();
        Xpriv::new_master(Network::Testnet, &[seed; 32])
            .unwrap()
            .fingerprint(&secp)
            .to_string()
    }

    /// The vault registered on a Ledger of each of `keys`: they sign at once.
    fn held_by(h: &mut Harness<Page>, keys: &[&str]) {
        let mut wallet = h.window.panel.wallet.as_ref().clone();
        for key in keys {
            wallet
                .hardware_wallets
                .push(crate::hw::HardwareWalletConfig {
                    kind: "ledger".to_string(),
                    token: hex::encode([7u8; 32]),
                    fingerprint: Fingerprint::from_str(key).unwrap(),
                });
        }
        let wallet = Arc::new(wallet);
        h.window.panel.wallet = wallet.clone();
        if let Some(step) = h.window.panel.sign.as_mut() {
            step.hws = HardwareWallets::new(h.window.panel.datadir.clone(), Network::Testnet4)
                .with_wallet(wallet);
        }
    }

    /// A daemon that keeps every transaction it is asked to save, and
    /// answers nothing else.
    #[derive(Debug, Clone, Default)]
    struct Saves(Arc<std::sync::Mutex<Vec<Psbt>>>);

    impl crate::daemon::client::Client for Saves {
        type Error = crate::daemon::DaemonError;
        fn request<
            S: serde::Serialize + std::fmt::Debug,
            D: serde::de::DeserializeOwned + std::fmt::Debug,
        >(
            &self,
            method: &str,
            params: Option<S>,
        ) -> Result<D, Self::Error> {
            if method != "updatespend" {
                return Err(crate::daemon::DaemonError::Unexpected(format!(
                    "{method} is not answered here"
                )));
            }
            let params = serde_json::to_value(params).unwrap();
            let psbt = Psbt::from_str(params[0].as_str().unwrap()).unwrap();
            self.0.lock().unwrap().push(psbt);
            Ok(serde_json::from_value(json!({})).unwrap())
        }
    }

    impl Saves {
        /// The transactions saved with a signature of `key` they did not
        /// have in `before`.
        fn signed_by(&self, key: &str, before: &[Psbt]) -> HashSet<Txid> {
            let key = Fingerprint::from_str(key).unwrap();
            self.0
                .lock()
                .unwrap()
                .iter()
                .filter(|saved| {
                    before.iter().any(|unsigned| {
                        crate::talia_krux::new_signers(unsigned, saved).contains(&key)
                    })
                })
                .map(|saved| saved.unsigned_tx.compute_txid())
                .collect()
        }
    }

    /// The refresh page with its signing window open, as the app runs it.
    struct Page {
        panel: RefreshPanel,
        daemon: Arc<dyn Daemon + Sync + Send>,
        cache: Cache,
    }

    impl Window for Page {
        fn devices(&self) -> Option<&HardwareWallets> {
            self.panel.sign.as_ref().map(|step| &step.hws)
        }
        fn update(&mut self, message: Message) -> Task<Message> {
            self.panel.update(self.daemon.clone(), &self.cache, message)
        }
    }

    impl Page {
        fn step(&self) -> &SignStep {
            self.panel
                .sign
                .as_ref()
                .expect("the signing window is open")
        }
        /// Every transaction of the session came back signed on this key.
        fn passed(&self, key: &str) -> bool {
            self.step().pass.as_ref().is_some_and(|pass| {
                pass.fingerprint.to_string() == key && pass.signed.iter().all(Option::is_some)
            })
        }
        /// What the window says went wrong about the device.
        fn device_said(&self) -> Option<String> {
            match &self.step().error {
                Some(Error::HardwareWallet(e)) => Some(crate::hw::error_message(e)),
                Some(Error::Message(m)) if m.contains("vault") => Some(m.clone()),
                _ => None,
            }
        }
        fn listed(&self, key: &str) -> Option<usize> {
            self.step().hws.list.iter().position(|hw| {
                matches!(hw, HardwareWallet::Supported { fingerprint, .. }
                    if fingerprint.to_string() == key)
            })
        }
    }

    /// The vault in a real settings file, its session of `legs` coins on
    /// the signing page, `plugged` on the desk.
    fn page(
        tag: &str,
        legs: usize,
        plugged: Vec<Arc<Bench>>,
    ) -> (Harness<Page>, std::path::PathBuf) {
        let root =
            std::env::temp_dir().join(format!("talia-refresh-reg-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let datadir = LianaDirectory::new(root.clone());
        let desc = descriptor();
        let wallet = Wallet::new(desc.clone())
            .with_name(SAVED.to_string())
            .with_alias(Some(CLIENT.to_string()));
        let network_dir = datadir.network_directory(Network::Testnet4);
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
                "keys": [],
                "hardware_wallets": [],
                "remote_backend_auth": null,
                "start_internal_bitcoind": null,
            }]})
            .to_string(),
        )
        .unwrap();
        let cache = Cache {
            datadir_path: datadir,
            network: Network::Testnet4,
            ..Cache::default()
        };
        let (mut panel, _) = panel_with(legs);
        let fresh = RefreshPanel::new(Arc::new(wallet), &cache, &[], Network::Testnet4);
        panel.wallet = fresh.wallet;
        panel.datadir = fresh.datadir;
        panel.network = Network::Testnet4;
        panel.open_sign();
        // Every answer the daemon gives while a pass is saved.
        let answers = (0..40).map(|_| (None, Ok(json!({})))).collect();
        let daemon: Arc<dyn Daemon + Sync + Send> =
            Arc::new(Lianad::new(MockDaemon::new(answers).run()));
        (
            Harness::new(
                Page {
                    panel,
                    daemon,
                    cache,
                },
                plugged,
            ),
            root,
        )
    }

    /// The client presses the key's device once it is listed.
    async fn press(h: &mut Harness<Page>, key: &str) {
        assert!(
            h.run_until(Duration::from_secs(10), |p| p.listed(key).is_some())
                .await,
            "never listed: {}",
            h.report()
        );
        let i = h.window.listed(key).unwrap();
        h.send(Message::View(app_view::Message::SelectHardwareWallet(i)));
    }

    /// A device that says beforehand it does not hold the vault: registered
    /// once, then every transaction signed with no other press.
    async fn registers_then_signs(tag: &str, device: Arc<Bench>) {
        let key = first_key();
        let (mut h, root) = page(tag, 3, vec![device.clone()]);
        press(&mut h, &key).await;
        assert!(
            h.run_until(Duration::from_secs(30), |p| p.passed(&key))
                .await,
            "{}",
            h.report()
        );
        assert_eq!(device.enrolled().len(), 1, "{}", h.report());
        assert_eq!(device.signed(), 3);
        assert_eq!(h.window.device_said(), None, "{}", h.report());
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test(start_paused = true)]
    async fn a_ledger_without_the_vault_registers_it_then_signs() {
        registers_then_signs("ledger", Bench::ledger(&first_key())).await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_jade_without_the_vault_registers_it_then_signs() {
        registers_then_signs("jade", Bench::jade(&first_key())).await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_bitbox_without_the_vault_registers_it_then_signs() {
        registers_then_signs("bitbox", Bench::bitbox(&first_key())).await;
    }

    /// A Coldcard tells only when asked to sign: "not found", the vault
    /// sent, asked again while the client confirms it, then ENTER, then
    /// every transaction.
    #[tokio::test(start_paused = true)]
    async fn a_coldcard_without_the_vault_registers_it_then_signs() {
        let key = first_key();
        let coldcard = Bench::coldcard(&key);
        let (mut h, root) = page("coldcard", 3, vec![coldcard.clone()]);
        press(&mut h, &key).await;
        assert!(
            h.run_until(Duration::from_secs(20), |_| coldcard.question_open())
                .await,
            "{}",
            h.report()
        );
        h.run_for(Duration::from_secs(10)).await;
        assert_eq!(h.window.device_said(), None, "{}", h.report());
        assert!(coldcard.press_enter());
        assert!(
            h.run_until(Duration::from_secs(30), |p| p.passed(&key))
                .await,
            "{}",
            h.report()
        );
        assert_eq!(coldcard.enrolled().len(), 1);
        assert_eq!(coldcard.signed(), 3);
        let _ = std::fs::remove_dir_all(root);
    }

    /// Talia: the drawing names the vault the way the Coldcard holds it,
    /// not by the client's name for it (decided 2026-12-01).
    #[tokio::test(start_paused = true)]
    async fn the_drawing_names_the_vault_as_the_coldcard_holds_it() {
        const HELD: &str = "Held-on-cc";
        let key = first_key();
        let as_coldcard_writes_it = descriptor()
            .to_string()
            .split('#')
            .next()
            .unwrap()
            .replace('\'', "h");
        let coldcard = Bench::coldcard(&key).holding(HELD, &as_coldcard_writes_it);
        coldcard.set_mode(crate::hw::fake::Mode::Hanging);
        let (mut h, root) = page("cc-name", 2, vec![coldcard.clone()]);
        press(&mut h, &key).await;
        assert!(
            h.run_until(Duration::from_secs(20), |p| !p.step().signing.is_empty())
                .await,
            "{}",
            h.report()
        );
        let wallet = h.window.panel.wallet.clone();
        assert_eq!(h.window.step().name_in_view(&wallet), HELD);
        let _ = std::fs::remove_dir_all(root);
    }

    /// A Ledger already holding the vault signs at once, nothing sent.
    #[tokio::test(start_paused = true)]
    async fn a_ledger_holding_the_vault_just_signs() {
        let key = first_key();
        let ledger = Bench::ledger(&key);
        let (mut h, root) = page("ledger-holds", 2, vec![ledger.clone()]);
        held_by(&mut h, &[&key]);
        press(&mut h, &key).await;
        assert!(
            h.run_until(Duration::from_secs(20), |p| p.passed(&key))
                .await,
            "{}",
            h.report()
        );
        assert!(ledger.enrolled().is_empty());
        assert_eq!(ledger.signed(), 2);
        let _ = std::fs::remove_dir_all(root);
    }

    /// A device that hands the transactions back with no signature of its
    /// key did not sign: the key is not counted, and it can be pressed
    /// again (decided 2026-12-01).
    #[tokio::test(start_paused = true)]
    async fn a_device_that_signs_nothing_is_not_counted() {
        let key = first_key();
        let ledger = Bench::ledger(&key);
        ledger.set_mode(crate::hw::fake::Mode::SignsNothing);
        let (mut h, root) = page("signs-nothing", 2, vec![ledger.clone()]);
        press(&mut h, &key).await;
        assert!(
            h.run_until(Duration::from_secs(30), |p| p.step().error.is_some())
                .await,
            "{}",
            h.report()
        );
        assert!(matches!(
            &h.window.step().error,
            Some(Error::HardwareWallet(async_hwi::Error::DeviceDidNotSign))
        ));
        assert!(!h.window.passed(&key));
        assert!(h.window.panel.signed_fps.is_empty());
        let _ = std::fs::remove_dir_all(root);
    }

    /// Talia: each transaction a key signs is saved into its draft as it
    /// comes back, and another key never throws it away (decided
    /// 2026-12-01): the first key, pressed again, is asked only for the
    /// rest.
    #[tokio::test(start_paused = true)]
    async fn a_signed_transaction_is_kept_when_another_key_signs() {
        let (a, b) = (first_key(), key_of(2));
        let (ledger_a, ledger_b) = (Bench::ledger(&a), Bench::ledger(&b));
        let (mut h, root) = page("keep-signed", 3, vec![ledger_a.clone(), ledger_b.clone()]);
        held_by(&mut h, &[&a, &b]);
        let saves = Saves::default();
        h.window.daemon = Arc::new(Lianad::new(saves.clone()));
        let unsigned: Vec<Psbt> = h.window.panel.legs.iter().map(|l| l.psbt.clone()).collect();
        let txids: Vec<Txid> = h.window.panel.legs.iter().map(|l| l.txid).collect();

        // Two approved on the device, the third declined.
        press(&mut h, &a).await;
        assert!(
            h.run_until(Duration::from_secs(20), |_| ledger_a.signed() == 2)
                .await,
            "{}",
            h.report()
        );
        ledger_a.set_mode(crate::hw::fake::Mode::Refusing);
        assert!(
            h.run_until(Duration::from_secs(20), |p| p.step().signing.is_empty())
                .await,
            "{}",
            h.report()
        );
        h.run_for(Duration::from_secs(1)).await;
        // Both approvals are in their drafts already.
        assert_eq!(
            saves.signed_by(&a, &unsigned),
            HashSet::from([txids[0], txids[1]]),
            "{}",
            h.report()
        );

        // The other key signs the whole session.
        press(&mut h, &b).await;
        assert!(
            h.run_until(Duration::from_secs(30), |p| p.passed(&b)
                && !p.step().checking)
                .await,
            "{}",
            h.report()
        );
        assert_eq!(ledger_b.signed(), 3);

        // The first key again: only the transaction it has not signed.
        ledger_a.set_mode(crate::hw::fake::Mode::Normal);
        press(&mut h, &a).await;
        assert!(
            h.run_until(Duration::from_secs(30), |p| p.passed(&a)).await,
            "{}",
            h.report()
        );
        assert_eq!(ledger_a.signed(), 3, "{}", h.report());
        let _ = std::fs::remove_dir_all(root);
    }
}

/// Talia: a signature given in Drafts counts for the session (decided
/// 2026-12-01): a Krux signs each refresh transaction there, and the page,
/// opened again, goes on to the next signature.
#[test]
fn signatures_given_in_drafts_count_for_the_session() {
    let (mut panel, daemon) = panel_with(2);
    panel.phase = Phase::Summary;
    let cast = panel.cast().unwrap();
    let (a, b) = (cast.customer_fps[0], cast.customer_fps[1]);
    let signed_on = |panel: &RefreshPanel, count: usize| -> HashMap<Txid, Psbt> {
        panel
            .legs
            .iter()
            .take(count)
            .map(|leg| {
                let mut psbt = leg.psbt.clone();
                crate::hw::fake::add_signature(&mut psbt, a);
                (leg.txid, psbt)
            })
            .collect()
    };
    // One transaction of two: the key has not signed the session yet.
    let one = signed_on(&panel, 1);
    let _ = panel.on_event(daemon.clone(), Event::Absorbed(None, Ok(one)));
    assert_eq!(panel.phase, Phase::Summary);
    assert!(panel.signed_fps.is_empty());
    // Both: it has, and the session asks for the next signature.
    let both = signed_on(&panel, 2);
    let _ = panel.on_event(daemon, Event::Absorbed(None, Ok(both)));
    assert_eq!(panel.signed_fps, vec![a]);
    assert_eq!(panel.phase, Phase::Choose);
    assert_eq!(panel.plan().own_keys_left, vec![b]);
}

/// Talia: "Ready to send" has a way back (decided 2026-12-01).
#[test]
fn ready_to_send_goes_back() {
    let (mut panel, daemon) = panel_with(2);
    panel.phase = Phase::Sending;
    let _ = panel.act(daemon, &Cache::default(), Action::Back);
    assert_eq!(panel.phase, Phase::Pick);
    assert!(panel.legs.is_empty());
}

/// Talia: 21st Capital's co-signed copy counts only for its own
/// transaction (decided 2026-12-01).
#[test]
fn a_cosigned_copy_of_another_transaction_never_counts() {
    use base64::Engine;
    let (mut panel, _) = panel_with(2);
    panel.requested.requests = vec![
        Request {
            id: "a".into(),
            status: ServerStatus::Pending,
            rejection_reason: String::new(),
        },
        Request {
            id: "b".into(),
            status: ServerStatus::Pending,
            rejection_reason: String::new(),
        },
    ];
    let encode = |psbt: &Psbt| base64::engine::general_purpose::STANDARD.encode(psbt.serialize());
    // "a" comes back with its own transaction, "b" with the first one's.
    let first = encode(&panel.legs[0].psbt);
    panel.mine(vec![
        ServerRequest {
            id: "a".into(),
            status: ServerStatus::Signed,
            signed_psbt: first.clone(),
            rejection_reason: String::new(),
            ..Default::default()
        },
        ServerRequest {
            id: "b".into(),
            status: ServerStatus::Signed,
            signed_psbt: first,
            rejection_reason: String::new(),
            ..Default::default()
        },
    ]);
    assert!(panel.requested.signed.contains_key("a"));
    assert!(!panel.requested.signed.contains_key("b"));
    assert_eq!(panel.requested.requests[1].status, ServerStatus::Rejected);
    assert_eq!(panel.requested.ready(), 1);
    assert!(!panel.requested.all_ready());
}

/// Talia: a refresh's one output is the vault's own address, or the leg is
/// never signed (decided 2026-12-01): one paying anyone else, as a server
/// building it could make it, is told apart.
#[test]
fn only_a_payment_to_the_vault_itself_is_a_refresh() {
    let desc = descriptor();
    let psbt = refresh_of(&desc, &[1], 50_000);
    assert!(plan::pays_the_vault(&desc, &psbt));
    // The same transaction paying another address.
    let mut elsewhere = psbt.clone();
    let stranger = liana::miniscript::bitcoin::Address::from_str(
        "tb1qk59m7lq0ljkssjws36c99qzr8d9u66mevzcy53pz8m45ece8qhzs6alndx",
    )
    .unwrap()
    .assume_checked();
    elsewhere.unsigned_tx.output[0].script_pubkey = stranger.script_pubkey();
    assert!(!plan::pays_the_vault(&desc, &elsewhere));
    // Another vault's descriptor does not own it either.
    let other = LianaDescriptor::new(
        LianaPolicy::new(
            PathInfo::Multi(2, vec![key(7), key(8)]),
            BTreeMap::from([(65_535, PathInfo::Single(key(9)))]),
        )
        .unwrap(),
    );
    assert!(!plan::pays_the_vault(&other, &psbt));
}

/// One transaction is one, not "1 transactions" (decided 2026-12-01).
#[test]
fn one_transaction_reads_in_the_singular() {
    let plain = |s: String| s.replace(['\u{2068}', '\u{2069}'], "");
    assert_eq!(
        plain(t!("refresh-tx-count", count = 1)),
        "1 transaction to sign"
    );
    assert_eq!(
        plain(t!("refresh-tx-count", count = 3)),
        "3 transactions to sign"
    );
}

/// Talia: a coin built again pays the change address of its refresh that is
/// still in Drafts, never a new one (decided 2026-12-01); a coin with none
/// gets the daemon's next address.
#[tokio::test]
async fn a_coin_built_again_reuses_its_earlier_address() {
    let desc = descriptor();
    let (earlier, second) = (
        refresh_of(&desc, &[1], 50_000),
        refresh_of(&desc, &[2], 70_000),
    );
    let address = Address::from_script(
        &earlier.unsigned_tx.output[0].script_pubkey,
        Network::Testnet,
    )
    .unwrap();
    // A payment in Drafts that is no refresh of the coin is not looked at.
    let other = refresh_of(&desc, &[1, 2], 50_000);
    let daemon = MockDaemon::new(vec![
        drafts_held(&[&other, &earlier]),
        (
            Some(json!({"method": "createspend",
                "params": [{}, [outpoint(1).to_string()], 3, address.to_string()]})),
            built(&earlier),
        ),
        (None, Ok(json!({}))),
        (ask(2), built(&second)),
        (None, Ok(json!({}))),
    ]);
    let daemon: Arc<dyn Daemon + Sync + Send> = Arc::new(Lianad::new(daemon.run()));
    let coins = vec![
        (outpoint(1), Amount::from_sat(50_000)),
        (outpoint(2), Amount::from_sat(70_000)),
    ];
    let built = build(daemon, coins, 3, Network::Testnet, Vec::new(), desc)
        .await
        .unwrap();
    assert_eq!(built.legs.len(), 2);
    assert_eq!(built.legs[0].destination, address.to_string());
    assert_ne!(built.legs[1].destination, address.to_string());
}

/// Talia: building the same coin again and again (Build, Cancel, Build)
/// uses one change address of the vault, on the real engine (decided
/// 2026-12-01). Offline: no node is reached.
#[tokio::test]
async fn builds_of_one_coin_use_one_change_address() {
    use crate::daemon::embedded::{test_vault::*, EmbeddedDaemon};
    use liana::temp_dir::TempDir;

    let dir = TempDir::new();
    let config = config(dir.path(), electrum_away());
    let coin = create(&config);
    let daemon: Arc<dyn Daemon + Sync + Send> =
        Arc::new(EmbeddedDaemon::start_or_offline(config.clone()).unwrap());
    let outpoint = OutPoint::new(coin, 0);
    let before = daemon.get_info().await.unwrap().change_index;
    let mut destinations = HashSet::new();
    let mut last: Vec<Txid> = Vec::new();
    for _ in 0..3 {
        let built = build(
            daemon.clone(),
            vec![(outpoint, Amount::from_sat(COIN_SAT))],
            2,
            Network::Regtest,
            last.clone(),
            config.main_descriptor.clone(),
        )
        .await
        .unwrap();
        assert_eq!(built.legs.len(), 1, "{:?}", built.skipped);
        destinations.insert(built.legs[0].destination.clone());
        last = built.legs.iter().map(|leg| leg.txid).collect();
    }
    let after = daemon.get_info().await.unwrap().change_index;
    assert_eq!(after, before + 1, "one change address for one coin");
    assert_eq!(destinations.len(), 1);
    daemon.stop().await.unwrap();
}

fn at_codes(panel: &mut RefreshPanel) {
    panel.phase = Phase::Cosign;
    panel.cosign.signed_in = Some(true);
    panel.cosign.step = CodeStep::Authenticator;
    panel.cosign.email_code.value = "123456".into();
    panel.cosign.totp.value = "654321".into();
    panel.cosign.busy = true;
    panel.cosign.sent_at = Some(chrono::Utc::now().timestamp());
}

fn refused(code: &str) -> AccountError {
    AccountError::Refused {
        status: 400,
        code: Some(code.into()),
        message: Some("No.".into()),
    }
}

/// Talia: a refused email code goes back to its own step, and is never sent
/// again with the next authenticator code (decided 2026-12-01). A refused
/// authenticator code keeps the email code.
#[test]
fn a_refused_email_code_goes_back_to_its_step() {
    let (mut panel, daemon) = panel_with(1);
    at_codes(&mut panel);
    let _ = panel.on_event(
        daemon.clone(),
        Event::Submitted(Err(refused("INVALID_TOTP"))),
    );
    assert_eq!(panel.cosign.step, CodeStep::Authenticator);
    assert_eq!(panel.cosign.email_code.value, "123456");
    assert!(panel.cosign.totp.value.is_empty());
    assert!(!panel.cosign.busy);

    at_codes(&mut panel);
    let _ = panel.on_event(daemon, Event::Submitted(Err(refused("INVALID_EMAIL_OTP"))));
    assert_eq!(panel.cosign.step, CodeStep::Email);
    assert!(panel.cosign.email_code.value.is_empty());
    assert!(panel.cosign.totp.value.is_empty());
    assert_eq!(panel.cosign.error.as_deref(), Some("No."));
}

/// Talia: a submit whose answer never arrived is looked up before anything
/// can be submitted again; the batch the server took is the session's
/// (decided 2026-12-01).
#[test]
fn a_batch_taken_before_a_timeout_is_found() {
    let (mut panel, daemon) = panel_with(2);
    let root = std::env::temp_dir().join(format!("talia-refresh-lost-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    panel.store_path = store::path_in(&root);
    for (i, leg) in panel.legs.iter_mut().enumerate() {
        leg.destination = format!("tb1qleg{i}");
    }
    at_codes(&mut panel);
    let task = panel.on_event(
        daemon.clone(),
        Event::Submitted(Err(AccountError::Unreachable)),
    );
    // Still busy: nothing can be submitted while it is looked up.
    assert!(panel.cosign.busy);
    assert!(iced_runtime::task::into_stream(task).is_some());
    assert_eq!(panel.phase, Phase::Cosign);

    let now = chrono::Utc::now().to_rfc3339();
    let row = |id: &str, leg: &Leg| ServerRequest {
        id: id.into(),
        batch_id: "b-1".into(),
        destination: leg.destination.clone(),
        amount_sats: Some(leg.amount.to_sat()),
        created_at: chrono::DateTime::parse_from_rfc3339(&now)
            .ok()
            .map(|at| at.timestamp()),
        ..Default::default()
    };
    // Listed in another order than sent.
    let list = vec![row("r-2", &panel.legs[1]), row("r-1", &panel.legs[0])];
    let _ = panel.on_event(
        daemon.clone(),
        Event::LookedUp(AccountError::Unreachable, Ok(list)),
    );
    assert_eq!(panel.phase, Phase::Requested);
    let ids: Vec<_> = panel
        .requested
        .requests
        .iter()
        .map(|r| r.id.as_str())
        .collect();
    assert_eq!(ids, ["r-1", "r-2"]);
    // Recorded, so the session can be withdrawn.
    let waiting = store::load(&panel.store_path, panel.vault(), "testnet").unwrap();
    assert_eq!(waiting.batch_id, "b-1");
    assert_eq!(waiting.requests.len(), 2);

    // Nothing taken: the error is said and the codes can be typed again.
    let (mut panel, daemon) = panel_with(2);
    at_codes(&mut panel);
    let _ = panel.on_event(
        daemon.clone(),
        Event::Submitted(Err(AccountError::Unreachable)),
    );
    let _ = panel.on_event(
        daemon,
        Event::LookedUp(AccountError::Unreachable, Ok(Vec::new())),
    );
    assert_eq!(panel.phase, Phase::Cosign);
    assert!(!panel.cosign.busy);
    assert_eq!(panel.cosign.error, Some(t!("refresh-unreachable")));
    let _ = std::fs::remove_dir_all(root);
}

fn waiting_for(panel: &RefreshPanel) -> store::Waiting {
    store::Waiting {
        vault: panel.vault().to_string(),
        network: "testnet".into(),
        batch_id: "b-1".into(),
        created_at: 0,
        requests: panel
            .legs
            .iter()
            .enumerate()
            .map(|(i, leg)| store::Request {
                id: format!("r-{i}"),
                txid: leg.txid.to_string(),
                outpoint: leg.outpoint.to_string(),
                amount_sats: leg.amount.to_sat(),
                fee_sats: leg.fee.to_sat(),
                destination: leg.destination.clone(),
            })
            .collect(),
    }
}

/// Talia: drafts of the refresh with 21st Capital that cannot be read are
/// said, with Try again (decided 2026-12-01).
#[test]
fn unread_drafts_of_a_waiting_refresh_can_be_read_again() {
    let (mut panel, daemon) = panel_with(2);
    panel.waiting = Some(waiting_for(&panel));
    panel.legs.clear();
    panel.phase = Phase::Requested;
    let _ = panel.on_event(daemon.clone(), Event::WaitingDrafts(Err("offline".into())));
    assert_eq!(panel.waiting_error.as_deref(), Some("offline"));
    assert!(panel.waiting.is_some());
    let task = panel.act(daemon, &Cache::default(), Action::ReadAgain);
    assert_eq!(panel.waiting_error, None);
    assert!(iced_runtime::task::into_stream(task).is_some());
}

/// Talia: signed out while a refresh waits, the page says so and offers to
/// log in, also when withdrawing it (decided 2026-12-01).
#[test]
fn signed_out_while_a_refresh_waits_offers_to_log_in() {
    let (mut panel, daemon) = panel_with(2);
    panel.phase = Phase::Requested;
    panel.requested.requests = (0..2)
        .map(|i| Request {
            id: format!("r-{i}"),
            status: ServerStatus::Pending,
            rejection_reason: String::new(),
        })
        .collect();
    let _ = panel.on_event(daemon.clone(), Event::Mine(Err(AccountError::SignedOut)));
    assert!(panel.requested.signed_out);
    assert_eq!(panel.requested.error, Some(t!("refresh-log-in-to-check")));
    let _ = panel.on_event(daemon.clone(), Event::Mine(Ok(Vec::new())));
    assert!(!panel.requested.signed_out);
    let _ = panel.on_event(daemon.clone(), Event::Withdrawn(Vec::new(), 2, true));
    assert!(panel.requested.signed_out);
    assert_eq!(panel.requested.error, Some(t!("refresh-log-in-to-check")));
    assert_eq!(panel.phase, Phase::Requested);
    let task = panel.act(daemon, &Cache::default(), Action::LogIn);
    assert!(iced_runtime::task::into_stream(task).is_some());
}

/// Talia: a session left without being sent says that its transactions
/// stay in Drafts; the next build no longer says it (decided 2026-12-01).
#[test]
fn a_cancelled_session_says_its_transactions_stay_in_drafts() {
    let (mut panel, daemon) = panel_with(3);
    panel.phase = Phase::Summary;
    let _ = panel.act(daemon.clone(), &Cache::default(), Action::Back);
    assert_eq!(panel.phase, Phase::Pick);
    assert_eq!(panel.kept_in_drafts, 3);
    let plain = |s: String| s.replace(['\u{2068}', '\u{2069}'], "");
    assert_eq!(
        plain(t!("refresh-kept-in-drafts", n = 3)),
        "The 3 transactions stay in Drafts"
    );
    assert_eq!(
        plain(t!("refresh-kept-in-drafts", n = 1)),
        "The transaction stays in Drafts"
    );

    // Some coins skipped, and the client does not go on.
    let (mut panel, daemon) = panel_with(2);
    let legs = panel.legs.clone();
    panel.skipped = Some(Built {
        legs,
        skipped: Vec::new(),
        total: 3,
    });
    let _ = panel.act(daemon.clone(), &Cache::default(), Action::CancelSkipped);
    assert_eq!(panel.kept_in_drafts, 2);
    panel.feerate.value = "3".into();
    panel.feerate.valid = true;
    let coin: Coin = serde_json::from_value(json!({
        "amount": 50_000,
        "outpoint": outpoint(1).to_string(),
        "address": "tb1qk59m7lq0ljkssjws36c99qzr8d9u66mevzcy53pz8m45ece8qhzs6alndx",
        "block_height": 100,
        "derivation_index": 1,
        "spend_info": null,
        "is_immature": false,
        "is_change": false,
        "is_from_self": false,
    }))
    .unwrap();
    panel.coins = vec![(coin, true)];
    let _ = panel.act(daemon, &Cache::default(), Action::Build);
    assert_eq!(panel.kept_in_drafts, 0);
}

/// Talia: the refresh says what the device it is signed on shows, by its
/// maker (decided 2026-12-21, as the iPhone app): the one maker the vault
/// keeps its own primary keys on, and once a key is asked about, that key's
/// device. A vault on two makers, or on devices not known, gets words true
/// for every device.
#[test]
fn the_refresh_tells_what_its_device_shows() {
    use device::{Brand, Model};
    let fp = |seed: u8| match key(seed) {
        DescriptorPublicKey::MultiXPub(xpub) => xpub.origin.unwrap().0,
        _ => unreachable!("a key with an origin"),
    };
    let with = |devices: &[(u8, Model)]| {
        let (mut panel, _) = panel_with(1);
        let wallet = Wallet::new(descriptor()).with_key_devices(
            devices
                .iter()
                .map(|(seed, model)| (fp(*seed), *model))
                .collect(),
        );
        panel.wallet = Arc::new(wallet);
        panel
    };

    assert_eq!(with(&[]).device_brand(), None);
    assert_eq!(
        with(&[(1, Model::Jade), (2, Model::JadePlus)]).device_brand(),
        Some(Brand::Jade)
    );
    // The later layer's key is not asked for a refresh.
    assert_eq!(
        with(&[
            (1, Model::BitBox02),
            (2, Model::BitBoxNova),
            (3, Model::Jade)
        ])
        .device_brand(),
        Some(Brand::BitBox)
    );
    assert_eq!(
        with(&[(1, Model::Jade), (2, Model::BitBox02)]).device_brand(),
        None
    );
    assert_eq!(with(&[(1, Model::Jade)]).device_brand(), None);

    // The key asked about tells, and a device picked for it wins.
    let mut panel = with(&[(1, Model::Jade), (2, Model::BitBox02)]);
    panel.open_sign();
    panel.sign.as_mut().unwrap().guide = Some(fp(2));
    assert_eq!(panel.device_brand(), Some(Brand::BitBox));
    panel
        .sign
        .as_mut()
        .unwrap()
        .picked
        .insert(fp(2), Model::ColdcardQ);
    assert_eq!(panel.device_brand(), Some(Brand::Coldcard));
}

/// Talia: a Jade, a Coldcard and a Krux show the vault's own addresses, so
/// their owners are never told to refuse "a full address" (decided
/// 2026-12-21, the iPhone app's words, its emulator bench of 2026-12-02).
#[test]
fn each_maker_is_told_what_to_refuse() {
    use super::view::{device_info, device_warning};
    use device::Brand;
    let jade = device_warning(Some(Brand::Jade));
    assert!(jade.contains("Verified wallet output") && !jade.contains("full address"));
    assert!(device_info(Some(Brand::Jade)).contains("Verified wallet output"));
    assert!(device_warning(Some(Brand::Coldcard)).contains("Consolidating within wallet"));
    assert!(device_warning(Some(Brand::Krux)).contains("Self-transfer or Change"));
    for brand in [Brand::BitBox, Brand::Ledger, Brand::Specter] {
        assert!(device_warning(Some(brand)).contains("full address"));
        assert!(device_info(Some(brand)).contains("only the network fee"));
    }
    assert!(!device_info(None).contains("only the network fee"));
    assert_eq!(device_warning(None), t!("refresh-device-warning"));
}
