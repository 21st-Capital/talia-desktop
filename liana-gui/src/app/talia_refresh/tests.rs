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
    let built = build(daemon, coins, 3, Network::Testnet, Vec::new())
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
    let daemon = MockDaemon::new(vec![(ask(1), built(&two_coins))]);
    let daemon: Arc<dyn Daemon + Sync + Send> = Arc::new(Lianad::new(daemon.run()));
    let built = build(
        daemon,
        vec![(outpoint(1), Amount::from_sat(50_000))],
        3,
        Network::Testnet,
        Vec::new(),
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
