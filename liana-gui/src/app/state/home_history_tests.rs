//! Talia: the Vault page's history is read in rows it lists, and what "See
//! more" opened stays open (decided 2026-12-11).
//!
//! A refresh is a transfer to oneself, which the Vault page does not list. A
//! vault refreshed coin by coin has a latest page of 20 transactions that
//! holds one payment: the page showed that one row and "See more" above an
//! empty window, and folded back to it each time one scrolled up to the top.

use std::{cell::RefCell, collections::HashMap, str::FromStr, sync::Arc};

use liana::{
    descriptors::LianaDescriptor,
    label::Label,
    miniscript::bitcoin::{
        absolute, consensus::encode::serialize_hex, transaction, Address, Amount, OutPoint,
        ScriptBuf, Sequence, Transaction, TxIn, TxOut, Txid, Witness,
    },
    transaction::PaymentKind,
};
use serde_json::{json, Value};

use super::{listed_rows, read_listed_payments, Home, HISTORY_EVENT_PAGE_SIZE};
use crate::{
    app::{
        cache::Cache,
        message::Message,
        view,
        wallet::{SyncStatus, Wallet},
    },
    daemon::{
        client::Lianad,
        model::{HistoryCursor, Payment, PaymentsPage},
        DaemonError,
    },
    utils::{mock::Daemon, sandbox::Sandbox},
};

const DESC: &str = "wsh(or_d(multi(2,[ffd63c8d/48'/1'/0'/2']tpubDExA3EC3iAsPxPhFn4j6gMiVup6V2eH3qKyk69RcTc9TTNRfFYVPad8bJD5FCHVQxyBT4izKsvr7Btd2R4xmQ1hZkvsqGBaeE82J71uTK4N/<0;1>/*,[de6eb005/48'/1'/0'/2']tpubDFGuYfS2JwiUSEXiQuNGdT3R7WTDhbaE6jbUhgYSSdhmfQcSx7ZntMPPv7nrkvAqjpj3jX9wbhSGMeKVao4qAzhbNyBi7iQmv5xxQk6H6jz/<0;1>/*),and_v(v:pkh([ffd63c8d/48'/1'/0'/2']tpubDExA3EC3iAsPxPhFn4j6gMiVup6V2eH3qKyk69RcTc9TTNRfFYVPad8bJD5FCHVQxyBT4izKsvr7Btd2R4xmQ1hZkvsqGBaeE82J71uTK4N/<2;3>/*),older(3))))#p9ax3xxp";
const OURS: &str = "bc1qvrl2849aggm6qry9ea7xqp2kk39j8vaa8r3cwg";
const PAGE: usize = HISTORY_EVENT_PAGE_SIZE as usize;
/// The newest transaction's block time; each one after it is a block older.
const NEWEST: u32 = 1_780_000_000;

fn txid(n: u32) -> Txid {
    Txid::from_str(&format!("{n:064x}")).unwrap()
}

// ---- The reading itself, over pages handed out by the test ----

fn payment(n: u32, kind: PaymentKind) -> Payment {
    Payment {
        label: None,
        address: None,
        default_label: Label::None,
        amount: Amount::from_sat(1_000),
        outpoint: OutPoint::new(txid(n), 0),
        time: chrono::DateTime::from_timestamp((NEWEST - n * 600) as i64, 0),
        kind,
    }
}

fn cursor(n: u32) -> HistoryCursor {
    HistoryCursor {
        time: NEWEST - n * 600,
        txid: txid(n),
    }
}

type Pages = HashMap<Option<Txid>, PaymentsPage>;

/// Reads `rows` rows from `pages`, keyed by the transaction a page starts
/// after, and tells which pages were asked for.
async fn read(
    pages: &Pages,
    rows: usize,
) -> (Result<PaymentsPage, DaemonError>, Vec<Option<Txid>>) {
    let asked = RefCell::new(Vec::new());
    let page = read_listed_payments(
        |_, before_txid| {
            asked.borrow_mut().push(before_txid);
            std::future::ready(
                pages
                    .get(&before_txid)
                    .cloned()
                    .ok_or(DaemonError::NoAnswer),
            )
        },
        NEWEST,
        None,
        rows,
    )
    .await;
    (page, asked.into_inner())
}

/// The vault this was found on: its latest 20 transactions are one payment
/// and 19 refreshes, the older payments come after.
fn refreshed_vault() -> Pages {
    let mut first = vec![payment(0, PaymentKind::Outgoing)];
    first.extend((1..20).map(|n| payment(n, PaymentKind::SendToSelf)));
    // The backend hands the last block of a page out again with the next.
    let mut second = vec![payment(19, PaymentKind::SendToSelf)];
    second.extend((20..26).map(|n| payment(n, PaymentKind::Incoming)));
    HashMap::from([
        (
            None,
            PaymentsPage {
                payments: first,
                next_cursor: Some(cursor(19)),
            },
        ),
        (
            Some(txid(19)),
            PaymentsPage {
                payments: second,
                next_cursor: None,
            },
        ),
    ])
}

#[tokio::test]
async fn a_page_of_refreshes_is_read_past() {
    let (page, asked) = read(&refreshed_vault(), PAGE).await;
    let page = page.unwrap();
    assert_eq!(asked, vec![None, Some(txid(19))]);
    // All seven payments, the refresh of both pages once, and no "See more".
    assert_eq!(listed_rows(&page.payments), 7);
    assert_eq!(page.payments.len(), 26);
    assert_eq!(page.next_cursor, None);
}

#[tokio::test]
async fn a_full_page_is_not_read_past() {
    let pages = HashMap::from([(
        None,
        PaymentsPage {
            payments: (0..20).map(|n| payment(n, PaymentKind::Incoming)).collect(),
            next_cursor: Some(cursor(19)),
        },
    )]);
    let (page, asked) = read(&pages, PAGE).await;
    let page = page.unwrap();
    assert_eq!(asked, vec![None]);
    assert_eq!(listed_rows(&page.payments), 20);
    assert_eq!(page.next_cursor, Some(cursor(19)));
}

#[tokio::test]
async fn a_page_that_ends_where_it_started_stops_the_reading() {
    let refreshes = |from: u32| PaymentsPage {
        payments: (from..from + 20)
            .map(|n| payment(n, PaymentKind::SendToSelf))
            .collect(),
        next_cursor: Some(cursor(19)),
    };
    let pages = HashMap::from([(None, refreshes(0)), (Some(txid(19)), refreshes(19))]);
    let (page, asked) = read(&pages, PAGE).await;
    assert_eq!(asked, vec![None, Some(txid(19))]);
    assert_eq!(page.unwrap().next_cursor, Some(cursor(19)));
}

#[tokio::test]
async fn a_failed_page_fails_the_reading() {
    let mut pages = refreshed_vault();
    pages.remove(&Some(txid(19)));
    let (page, asked) = read(&pages, PAGE).await;
    assert_eq!(asked, vec![None, Some(txid(19))]);
    assert!(page.is_err());
}

// ---- The Vault page, over a backend that answers as lianad does ----

/// A confirmed transaction and the coins of ours it spends and creates, as
/// lianad lists them.
struct Tx {
    tx: Transaction,
    time: u32,
    coins: Vec<Value>,
}

/// Transaction `n`, one block older per `n`, with one input and one output.
fn tx(n: u32, spends_ours: bool, pays_us: bool) -> Tx {
    let ours = Address::from_str(OURS).unwrap().assume_checked();
    let spent = OutPoint::new(txid(1_000_000 + n), 0);
    let tx = Transaction {
        version: transaction::Version::TWO,
        lock_time: absolute::LockTime::ZERO,
        input: vec![TxIn {
            previous_output: spent,
            script_sig: ScriptBuf::new(),
            sequence: Sequence::ENABLE_RBF_NO_LOCKTIME,
            witness: Witness::new(),
        }],
        output: vec![TxOut {
            value: Amount::from_sat(10_000),
            script_pubkey: if pays_us {
                ours.script_pubkey()
            } else {
                ScriptBuf::new_op_return([n as u8])
            },
        }],
    };
    let coin = |outpoint: OutPoint, spend_txid: Option<Txid>| {
        json!({
            "amount": 10_000,
            "outpoint": outpoint.to_string(),
            "address": OURS,
            "block_height": 100,
            "derivation_index": 0,
            "is_immature": false,
            "is_change": false,
            "is_from_self": false,
            "spend_info": spend_txid.map(|txid| json!({ "txid": txid, "height": 100 })),
        })
    };
    let mut coins = Vec::new();
    if spends_ours {
        coins.push(coin(spent, Some(tx.compute_txid())));
    }
    if pays_us {
        coins.push(coin(OutPoint::new(tx.compute_txid(), 0), None));
    }
    Tx {
        tx,
        time: NEWEST - n * 600,
        coins,
    }
}

fn sent(n: u32) -> Tx {
    tx(n, true, false)
}

fn refresh(n: u32) -> Tx {
    tx(n, true, true)
}

fn received(n: u32) -> Tx {
    tx(n, false, true)
}

type Reply = (Option<Value>, Result<Value, DaemonError>);

fn info_reply() -> Reply {
    (
        Some(json!({"method": "getinfo", "params": Option::<Value>::None})),
        Ok(json!({
            "version": "",
            "network": "bitcoin",
            "block_height": 1000,
            "sync": 1.0,
            "descriptors": { "main": LianaDescriptor::from_str(DESC).unwrap() },
            "receive_index": 4,
            "change_index": 3,
            "timestamp": 1000,
        })),
    )
}

/// lianad's answers to one page of the history: `txs`, asked for from
/// `before` on (`None`: from now on).
fn page_replies(before: Option<u32>, txs: &[Tx]) -> Vec<Reply> {
    vec![
        (
            before.map(|before| {
                json!({"method": "listconfirmed", "params": [0, before, HISTORY_EVENT_PAGE_SIZE]})
            }),
            Ok(json!({ "transactions": txs.iter().map(|tx| json!({
                "tx": serialize_hex(&tx.tx),
                "height": 100,
                "time": tx.time,
            })).collect::<Vec<_>>() })),
        ),
        info_reply(),
        (
            None,
            Ok(json!({ "coins": txs.iter().flat_map(|tx| tx.coins.clone()).collect::<Vec<_>>() })),
        ),
        (None, Ok(json!({ "labels": {} }))),
    ]
}

/// The end of a reload: nothing pending, then the coins for the balance.
fn reload_end() -> Vec<Reply> {
    let coins = |statuses: [&str; 2]| {
        (
            Some(json!({"method": "listcoins", "params": [statuses, Vec::<String>::new()]})),
            Ok(json!({ "coins": [] })),
        )
    };
    vec![
        info_reply(),
        coins(["unconfirmed", "spending"]),
        coins(["unconfirmed", "confirmed"]),
    ]
}

fn home() -> (Sandbox<Home>, Arc<Wallet>) {
    let wallet = Arc::new(Wallet::new(LianaDescriptor::from_str(DESC).unwrap()));
    let home = Home::new(wallet.clone(), &[], SyncStatus::Synced, 1000, None);
    (Sandbox::new(home), wallet)
}

#[tokio::test]
async fn a_refreshed_vault_opens_on_its_payments() {
    let mut txs = vec![sent(0)];
    txs.extend((1..20).map(refresh));
    txs.extend((20..26).map(received));
    let mut replies = page_replies(None, &txs[..20]);
    // The first page held one payment: the history is read on, from the
    // block of its last refresh.
    replies.extend(page_replies(Some(txs[19].time), &txs[19..]));
    replies.extend(reload_end());

    let (sandbox, wallet) = home();
    let client = Arc::new(Lianad::new(Daemon::new(replies).run()));
    let sandbox = sandbox.load(client, &Cache::default(), wallet).await;

    let payments = &sandbox.state().payments;
    assert_eq!(listed_rows(&payments.list), 7);
    assert!(payments.is_last_page);
}

#[tokio::test]
async fn back_at_the_top_see_more_stays_open() {
    let txs: Vec<Tx> = (0..45).map(received).collect();
    // Opening the page reads the first 20 payments.
    let mut replies = page_replies(None, &txs[..20]);
    replies.extend(reload_end());
    // "See more" reads 20 from the block of the last one on: 19 new ones.
    replies.extend(page_replies(Some(txs[19].time), &txs[19..39]));
    // Back at the top the page reloads, and reads all 39 again.
    replies.extend(page_replies(None, &txs[..20]));
    replies.extend(page_replies(Some(txs[19].time), &txs[19..39]));
    replies.extend(reload_end());

    let (sandbox, wallet) = home();
    let client = Arc::new(Lianad::new(Daemon::new(replies).run()));
    let cache = Cache::default();
    let sandbox = sandbox.load(client.clone(), &cache, wallet).await;
    assert_eq!(listed_rows(&sandbox.state().payments.list), 20);
    assert!(!sandbox.state().payments.is_last_page);

    let sandbox = sandbox
        .update(client.clone(), &cache, Message::View(view::Message::Next))
        .await;
    assert_eq!(listed_rows(&sandbox.state().payments.list), 39);

    let sandbox = sandbox
        .update(client, &cache, Message::View(view::Message::Scroll(0.0)))
        .await;
    let payments = &sandbox.state().payments;
    assert_eq!(listed_rows(&payments.list), 39);
    assert!(!payments.is_last_page);
    assert_eq!(
        payments.next_cursor.map(|cursor| cursor.time),
        Some(txs[38].time)
    );
}
