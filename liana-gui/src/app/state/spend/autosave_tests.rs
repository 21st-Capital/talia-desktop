//! Talia: a new payment saves itself (app/talia_autosave, decided
//! 2026-11-30), on Send's steps, against a mock daemon that answers only the
//! requests listed, in their order. Each test ends with [`finish`]: a request
//! the steps made beyond those listed takes its place and fails the test.

use iced::futures::StreamExt;
use iced_runtime::{task::into_stream, Action};
use serde_json::{json, Value};

use super::*;
use crate::{
    app::{
        state::State,
        talia_autosave::{
            tests::{delete_spend, list_spend, psbt, signed, update_spend},
            Status,
        },
        talia_layers, talia_rescue,
    },
    daemon::{
        client::Lianad,
        model::{LabelItem, SpendStatus},
        DaemonError,
    },
    export::{ImportExportMessage, Progress},
    utils::mock::Daemon as MockDaemon,
};
use liana::{descriptors::LianaDescriptor, miniscript::bitcoin::Txid};

use super::super::CreateSpendPanel;

const DESC: &str = "wsh(or_d(multi(2,[f714c228/48'/1'/0'/2']tpubDEwJnTwfKoMvu8AXXBPydBVWDpzNP5tatjjZ56q4TQioGL7iL9xzTbMoCCQ3tfGihtff7vtR4xsjcRuhZ7HWARVAkGZ1HZcpBhVdou76k7j/<0;1>/*,[2522f23c/48'/1'/0'/2']tpubDEoTU4bDW1EXN1rnLXnRfue1a7DeqjJcs39PkEeLcVXhVKzCnFo9yQX2EeeXJ6kh4hgbz5o9v7YAc1EE97AEJpJbKNmDxE3ZQo4msGPSp2J/<0;1>/*),and_v(v:thresh(1,pkh([f714c228/48'/1'/0'/2']tpubDEwJnTwfKoMvu8AXXBPydBVWDpzNP5tatjjZ56q4TQioGL7iL9xzTbMoCCQ3tfGihtff7vtR4xsjcRuhZ7HWARVAkGZ1HZcpBhVdou76k7j/<2;3>/*),a:pkh([2522f23c/48'/1'/0'/2']tpubDEoTU4bDW1EXN1rnLXnRfue1a7DeqjJcs39PkEeLcVXhVKzCnFo9yQX2EeeXJ6kh4hgbz5o9v7YAc1EE97AEJpJbKNmDxE3ZQo4msGPSp2J/<2;3>/*)),older(65535))))#9s8ekrce";

type Request = (Option<Value>, Result<Value, DaemonError>);

fn wallet() -> Arc<Wallet> {
    Arc::new(Wallet::new(LianaDescriptor::from_str(DESC).unwrap()))
}

/// The coin the test transaction spends.
fn coin() -> Coin {
    serde_json::from_value(json!({
        "amount": 22570000,
        "outpoint": "fa5bf9974ae9ab08b64da24f17e80a5689540a7e73335faea05bbc563bfe31cd:1",
        "address": "tb1qjeqflw8e3rn60mc6x6c2ece3ekufv4xeytjtu35hwpctrmgn4w0s3dcxh5",
        "block_height": 900,
        "derivation_index": 0,
        "is_immature": false,
        "is_change": false,
        "is_from_self": false,
    }))
    .unwrap()
}

/// What Send hands the transaction's screen: the built transaction and its
/// note.
fn draft(psbt: Psbt, note: Option<&str>) -> TransactionDraft {
    let mut draft = TransactionDraft::new(Network::Testnet, None);
    draft.inputs = vec![coin()];
    draft.generated = Some((psbt, Vec::new()));
    draft.tx_label = note.map(str::to_string);
    draft
}

/// A transaction ID the steps never ask about, for [`finish`].
const FINISH: &str = "0000000000000000000000000000000000000000000000000000000000000000";

fn daemon(requests: Vec<Request>) -> Arc<dyn Daemon + Sync + Send> {
    let mut requests = requests;
    requests.push((
        Some(json!({"method": "getlabels", "params": [[FINISH]]})),
        Ok(json!({ "labels": {} })),
    ));
    Arc::new(Lianad::new(MockDaemon::new(requests).run()))
}

/// The request every test ends with: every request listed before it was
/// made, and none other.
async fn finish(daemon: &Arc<dyn Daemon + Sync + Send>) {
    let finish = LabelItem::Txid(Txid::from_str(FINISH).unwrap());
    let res = daemon
        .get_labels(&std::collections::HashSet::from([finish]))
        .await;
    assert!(res.is_ok(), "{:?}", res);
}

fn update_labels(labels: Value) -> Request {
    (
        Some(json!({"method": "updatelabels", "params": [labels]})),
        Ok(json!({})),
    )
}

fn ok(request: Value) -> Request {
    (Some(request), Ok(json!({})))
}

fn drafts(psbts: &[&Psbt]) -> Request {
    let spend_txs: Vec<Value> = psbts
        .iter()
        .map(|psbt| json!({ "psbt": psbt.to_string() }))
        .collect();
    (Some(list_spend()), Ok(json!({ "spend_txs": spend_txs })))
}

fn txid(psbt: &Psbt) -> Txid {
    psbt.unsigned_tx.compute_txid()
}

fn next() -> Message {
    Message::View(view::Message::Next)
}

/// Run `task` to its end as the app does: every message it yields goes back
/// through `update`, and so on.
async fn run(task: Task<Message>, update: &mut dyn FnMut(Message) -> Task<Message>) {
    let mut pending = vec![task];
    while let Some(task) = pending.pop() {
        let Some(mut stream) = into_stream(task) else {
            continue;
        };
        while let Some(action) = stream.next().await {
            if let Action::Output(message) = action {
                pending.push(update(message));
            }
        }
    }
}

fn state(step: &SaveSpend) -> &psbt::PsbtState {
    &step.spend.as_ref().expect("built").0
}

/// The screen opens on `built` and saves it.
async fn open(
    step: &mut SaveSpend,
    daemon: &Arc<dyn Daemon + Sync + Send>,
    cache: &Cache,
    built: TransactionDraft,
) {
    step.load(&[], 1000, &built);
    let task = step.update(daemon.clone(), cache, next());
    run(task, &mut |m| step.update(daemon.clone(), cache, m)).await;
}

/// Send as the app holds it: its form, then the transaction's screen.
fn send_panel() -> CreateSpendPanel {
    let wallet = wallet();
    let mut define = DefineSpend::new(
        Network::Testnet,
        wallet.clone(),
        &[coin()],
        1000,
        None,
        true,
    );
    define.coins = vec![(coin(), true)];
    CreateSpendPanel {
        draft: TransactionDraft::new(Network::Testnet, None),
        current: 0,
        steps: vec![Box::new(define), Box::new(SaveSpend::new(wallet))],
        coins: vec![coin()],
        tip_height: 1000,
    }
}

/// The daemon built `psbt` for Send's form: its screen opens.
async fn build(
    panel: &mut CreateSpendPanel,
    daemon: &Arc<dyn Daemon + Sync + Send>,
    cache: &Cache,
    psbt: Psbt,
) {
    let task = panel.update(daemon.clone(), cache, Message::Psbt(Ok((psbt, Vec::new()))));
    run(task, &mut |m| panel.update(daemon.clone(), cache, m)).await;
}

fn back(panel: &mut CreateSpendPanel, daemon: &Arc<dyn Daemon + Sync + Send>, cache: &Cache) {
    let _ = panel.update(
        daemon.clone(),
        cache,
        Message::View(view::Message::Previous),
    );
    assert_eq!(panel.current, 0);
}

/// Built and on its screen, the payment is saved at once, its note with
/// it, with nothing asked.
#[tokio::test]
async fn a_new_payment_is_saved_with_its_note() {
    let first = psbt(1);
    let daemon = daemon(vec![
        ok(update_spend(&first)),
        update_labels(json!({ txid(&first).to_string(): "Rent" })),
    ]);
    let cache = Cache::default();
    let mut step = SaveSpend::new(wallet());
    step.load(&[], 1000, &draft(first.clone(), Some("Rent")));
    assert!(!state(&step).saved);
    assert_eq!(state(&step).autosave.status, None);

    let task = step.update(daemon.clone(), &cache, next());
    assert_eq!(state(&step).autosave.status, Some(Status::Saving));
    run(task, &mut |m| step.update(daemon.clone(), &cache, m)).await;

    assert!(state(&step).saved);
    assert_eq!(state(&step).autosave.status, Some(Status::Saved));
    assert!(state(&step).modal.is_none());
    finish(&daemon).await;
}

/// Back to Send, a change, a new build: the new draft replaces the one the
/// first build saved, once it is saved itself.
#[tokio::test]
async fn back_and_a_new_build_replace_the_first_draft() {
    let (first, second) = (psbt(1), psbt(2));
    let daemon = daemon(vec![
        ok(update_spend(&first)),
        update_labels(json!({})),
        ok(update_spend(&second)),
        update_labels(json!({})),
        drafts(&[&first]),
        ok(delete_spend(txid(&first))),
    ]);
    let cache = Cache::default();
    let mut panel = send_panel();
    build(&mut panel, &daemon, &cache, first).await;
    assert_eq!(panel.current, 1);
    back(&mut panel, &daemon, &cache);
    build(&mut panel, &daemon, &cache, second).await;
    assert_eq!(panel.current, 1);
    finish(&daemon).await;
}

/// Leaving Send ends the attempt: its draft is the client's, in Drafts
/// (where he may open it), and the next build never replaces it.
#[tokio::test]
async fn a_draft_left_in_drafts_is_never_replaced() {
    let (first, second) = (psbt(1), psbt(2));
    let daemon = daemon(vec![
        ok(update_spend(&first)),
        update_labels(json!({})),
        ok(update_spend(&second)),
        update_labels(json!({})),
    ]);
    let cache = Cache::default();
    let mut panel = send_panel();
    build(&mut panel, &daemon, &cache, first).await;
    back(&mut panel, &daemon, &cache);
    // To Drafts and back: the app interrupts the panel it leaves.
    panel.interrupt();
    build(&mut panel, &daemon, &cache, second).await;
    finish(&daemon).await;
}

/// A draft opened from Drafts is saved already: it never saves itself and
/// never replaces anything.
#[tokio::test]
async fn a_draft_from_drafts_asks_nothing_of_the_daemon() {
    let daemon = daemon(vec![]);
    let cache = Cache::default();
    let mut tx = SpendTx::new(
        None,
        psbt(1),
        vec![coin()],
        &wallet().main_descriptor,
        &secp256k1::Secp256k1::verification_only(),
        Network::Testnet,
    );
    tx.status = SpendStatus::Unsigned;
    let mut opened = psbt::PsbtState::new(wallet(), tx, true);
    for message in [
        next(),
        Message::View(view::Message::Spend(view::SpendTxMessage::Save)),
        Message::TaliaAutoSave(crate::app::talia_autosave::Event::Saved {
            txid: txid(&psbt(1)),
            result: Ok(()),
        }),
    ] {
        let task = opened.update(daemon.clone(), &cache, message);
        run(task, &mut |m| opened.update(daemon.clone(), &cache, m)).await;
    }
    assert_eq!(opened.autosave.status, None);
    assert_eq!(opened.autosave.replaces, None);
    finish(&daemon).await;
}

/// A draft signed on its screen (here a signed file opened into it) stays
/// when the payment is built again.
#[tokio::test]
async fn a_signed_draft_is_never_replaced() {
    let (first, second) = (psbt(1), psbt(2));
    let daemon = daemon(vec![
        ok(update_spend(&first)),
        update_labels(json!({})),
        ok(update_spend(&second)),
        update_labels(json!({})),
    ]);
    let cache = Cache::default();
    let mut step = SaveSpend::new(wallet());
    open(&mut step, &daemon, &cache, draft(first.clone(), None)).await;
    let _ = step.update(
        daemon.clone(),
        &cache,
        Message::Export(ImportExportMessage::Progress(Progress::Psbt(signed(
            first.clone(),
        )))),
    );
    assert!(state(&step).draft_to_replace().is_none());

    open(&mut step, &daemon, &cache, draft(second, None)).await;
    assert_eq!(state(&step).autosave.replaces, None);
    assert!(state(&step).saved);
    finish(&daemon).await;
}

/// A save that fails keeps the payment on its screen, says so, and "Try
/// again" saves it.
#[tokio::test]
async fn a_failed_save_keeps_the_payment_and_tries_again() {
    let first = psbt(1);
    let daemon = daemon(vec![
        (
            Some(update_spend(&first)),
            Err(DaemonError::Unexpected("database is locked".to_string())),
        ),
        ok(update_spend(&first)),
        update_labels(json!({ txid(&first).to_string(): "Rent" })),
    ]);
    let cache = Cache::default();
    let mut step = SaveSpend::new(wallet());
    open(
        &mut step,
        &daemon,
        &cache,
        draft(first.clone(), Some("Rent")),
    )
    .await;
    assert!(!state(&step).saved);
    assert_eq!(state(&step).autosave.status, Some(Status::Failed));
    // Also said at the top of the screen.
    assert!(state(&step).warning.is_some());
    // The payment is all there, its note too.
    assert_eq!(txid(&state(&step).tx.psbt), txid(&first));
    assert_eq!(
        state(&step).tx.labels.get(&txid(&first).to_string()),
        Some(&"Rent".to_string())
    );

    let task = step.update(
        daemon.clone(),
        &cache,
        Message::View(view::Message::Spend(view::SpendTxMessage::Save)),
    );
    run(task, &mut |m| step.update(daemon.clone(), &cache, m)).await;
    assert!(state(&step).saved);
    assert_eq!(state(&step).autosave.status, Some(Status::Saved));
    assert!(state(&step).warning.is_none());
    finish(&daemon).await;
}

/// A build whose save failed still owes the replacement: the next build
/// replaces the draft the attempt saved first.
#[tokio::test]
async fn a_failed_save_passes_the_replacement_on() {
    let (first, second, third) = (psbt(1), psbt(2), psbt(3));
    let daemon = daemon(vec![
        ok(update_spend(&first)),
        update_labels(json!({})),
        (
            Some(update_spend(&second)),
            Err(DaemonError::Unexpected("database is locked".to_string())),
        ),
        ok(update_spend(&third)),
        update_labels(json!({})),
        drafts(&[&first]),
        ok(delete_spend(txid(&first))),
    ]);
    let cache = Cache::default();
    let mut step = SaveSpend::new(wallet());
    open(&mut step, &daemon, &cache, draft(first.clone(), None)).await;
    open(&mut step, &daemon, &cache, draft(second, None)).await;
    assert_eq!(state(&step).autosave.status, Some(Status::Failed));
    assert_eq!(state(&step).autosave.replaces, Some(txid(&first)));
    open(&mut step, &daemon, &cache, draft(third, None)).await;
    assert!(state(&step).saved);
    finish(&daemon).await;
}

/// The rescue request saves a rescue only when its screen has not: never
/// twice. While the screen saves, a request waits.
#[tokio::test]
async fn a_rescue_is_not_saved_twice() {
    let first = psbt(1);
    let daemon = daemon(vec![ok(update_spend(&first)), update_labels(json!({}))]);
    let cache = Cache::default();
    let mut step = SaveSpend::new(wallet());
    step.load(&[], 1000, &draft(first.clone(), None));
    let save = step.update(daemon.clone(), &cache, next());
    // Asked while it saves: nothing starts.
    for ask in [
        view::Message::TaliaRescue(talia_rescue::Action::Ask),
        view::Message::TaliaCosign(crate::app::talia_cosign::Action::Ask),
    ] {
        let task = step.update(daemon.clone(), &cache, Message::View(ask));
        run(task, &mut |m| step.update(daemon.clone(), &cache, m)).await;
        assert!(state(&step).modal.is_none());
        assert!(!state(&step).autosave.asked_us);
    }
    run(save, &mut |m| step.update(daemon.clone(), &cache, m)).await;
    assert!(state(&step).saved);
    assert!(state(&step).rescue_save_first(daemon.clone()).is_none());
    finish(&daemon).await;
}

/// After a failed save, a rescue saved on its way counts as the save: the
/// screen reads saved, and the draft the attempt saved first is replaced.
#[tokio::test]
async fn a_rescue_saved_on_its_way_replaces_the_first_draft() {
    let (first, second) = (psbt(1), psbt(2));
    let daemon = daemon(vec![
        ok(update_spend(&first)),
        update_labels(json!({})),
        (
            Some(update_spend(&second)),
            Err(DaemonError::Unexpected("database is locked".to_string())),
        ),
        drafts(&[&first]),
        ok(delete_spend(txid(&first))),
    ]);
    let cache = Cache::default();
    let mut step = SaveSpend::new(wallet());
    open(&mut step, &daemon, &cache, draft(first, None)).await;
    open(&mut step, &daemon, &cache, draft(second, None)).await;
    assert!(state(&step).rescue_save_first(daemon.clone()).is_some());
    // What the rescue request answers once it saved the rescue itself.
    let task = step.update(
        daemon.clone(),
        &cache,
        Message::TaliaRescue(talia_rescue::Event::Sent {
            result: Err(talia_rescue::RescueError::NotOn),
            saved: true,
        }),
    );
    run(task, &mut |m| step.update(daemon.clone(), &cache, m)).await;
    assert!(state(&step).saved);
    assert_eq!(state(&step).autosave.status, Some(Status::Saved));
    finish(&daemon).await;
}

/// "Use this layer" on a saved draft: the rebuild saved the new transaction
/// in place of the old one, so the screen saves nothing more.
#[tokio::test]
async fn a_layer_rebuild_of_a_saved_draft_is_not_saved_again() {
    let (first, rebuilt) = (psbt(1), psbt(2));
    let daemon = daemon(vec![ok(update_spend(&first)), update_labels(json!({}))]);
    let cache = Cache::default();
    let mut step = SaveSpend::new(wallet());
    open(&mut step, &daemon, &cache, draft(first, None)).await;
    let task = step.update(
        daemon.clone(),
        &cache,
        Message::TaliaLayers(talia_layers::Event::Rebuilt(Ok(Box::new(rebuilt.clone())))),
    );
    run(task, &mut |m| step.update(daemon.clone(), &cache, m)).await;
    assert_eq!(txid(&state(&step).tx.psbt), txid(&rebuilt));
    assert!(state(&step).saved);
    assert_eq!(state(&step).autosave.status, Some(Status::Saved));
    finish(&daemon).await;
}

/// "Use this layer" on a payment whose save failed: the rebuilt transaction
/// saves itself, once, with the note carried over.
#[tokio::test]
async fn a_layer_rebuild_of_an_unsaved_payment_saves_once() {
    let (first, rebuilt) = (psbt(1), psbt(2));
    let daemon = daemon(vec![
        (
            Some(update_spend(&first)),
            Err(DaemonError::Unexpected("database is locked".to_string())),
        ),
        ok(update_spend(&rebuilt)),
        update_labels(json!({ txid(&rebuilt).to_string(): "Rent" })),
    ]);
    let cache = Cache::default();
    let mut step = SaveSpend::new(wallet());
    open(&mut step, &daemon, &cache, draft(first, Some("Rent"))).await;
    assert_eq!(state(&step).autosave.status, Some(Status::Failed));
    let task = step.update(
        daemon.clone(),
        &cache,
        Message::TaliaLayers(talia_layers::Event::Rebuilt(Ok(Box::new(rebuilt.clone())))),
    );
    run(task, &mut |m| step.update(daemon.clone(), &cache, m)).await;
    assert!(state(&step).saved);
    assert_eq!(state(&step).autosave.status, Some(Status::Saved));
    finish(&daemon).await;
}

/// Talia: a co-sign request that reached 21st Capital marks its draft, so
/// its page says so when the client comes back (decided 2026-12-01). An
/// answer the draft did not ask for marks nothing.
#[tokio::test]
async fn a_cosign_request_sent_marks_its_draft() {
    use crate::app::talia_cosign::{requested::was_requested, CosignModal, Event};
    let daemon = daemon(vec![]);
    let cache = Cache::default();
    let mut tx = SpendTx::new(
        None,
        psbt(4242),
        vec![coin()],
        &wallet().main_descriptor,
        &secp256k1::Secp256k1::verification_only(),
        Network::Testnet,
    );
    tx.status = SpendStatus::Unsigned;
    let mut opened = psbt::PsbtState::new(wallet(), tx, true);
    let sent = || Message::TaliaCosign(Event::Sent(Ok("https://example.test/#token".into())));
    let _ = opened.update(daemon.clone(), &cache, sent());
    assert!(!was_requested(&txid(&psbt(4242))));
    opened.modal = Some(psbt::PsbtModal::TaliaCosign(CosignModal::Sending));
    let _ = opened.update(daemon.clone(), &cache, sent());
    assert!(was_requested(&txid(&psbt(4242))));
    finish(&daemon).await;
}

/// Talia: Back to Send waits while "Use this layer" builds the payment
/// again, and while the draft saves itself (decided 2026-12-01): the rebuild
/// saves a new draft and deletes this one, and its answer was lost behind
/// Back, leaving a draft the client never saw.
#[tokio::test]
async fn back_waits_while_a_later_layer_is_built() {
    let daemon = daemon(vec![]);
    let cache = Cache::default();
    for (layer_busy, saving) in [(true, false), (false, true)] {
        let mut save = SaveSpend::new(wallet());
        save.load(&[], 1000, &draft(psbt(1), None));
        let (state, _) = save.spend.as_mut().expect("built");
        if layer_busy {
            state.layer_busy = Some(65535);
        }
        if saving {
            state.autosave.status = Some(Status::Saving);
        }
        let mut panel = send_panel();
        panel.steps[1] = Box::new(save);
        panel.current = 1;
        let _ = panel.update(
            daemon.clone(),
            &cache,
            Message::View(view::Message::Previous),
        );
        assert_eq!(panel.current, 1, "busy {layer_busy}, saving {saving}");
    }
    // Nothing busy: Back goes back.
    let mut save = SaveSpend::new(wallet());
    save.load(&[], 1000, &draft(psbt(1), None));
    let mut panel = send_panel();
    panel.steps[1] = Box::new(save);
    panel.current = 1;
    back(&mut panel, &daemon, &cache);
    finish(&daemon).await;
}
