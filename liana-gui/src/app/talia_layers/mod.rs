//! "Timelocked layers" on the transaction screen (decided 2026-11-29).
//!
//! Liana builds every payment from Send for the vault's everyday keys, and
//! reaches a later layer (a backup way in, an heir) only through its Recovery
//! page, which empties coins to one address. Talia for iPhone lets the client
//! pay normally and, on the signing screen, switch the same payment to a later
//! layer whose wait has passed. This does the same here: a card under the
//! signatures lists every later layer of the vault, and "Use this layer"
//! builds the same payment again for that layer.
//!
//! The rebuild uses Liana's own pieces and changes none of them: the daemon's
//! create-spend with the coins old enough for that layer, then every input
//! marked with that layer's wait (the nSequence Liana's Recovery page sets),
//! saved through the daemon's usual save. Liana then reads the transaction as
//! a spend on that layer and asks for that layer's signatures.
//!
//! Liana sizes a create-spend fee for the everyday keys. A later layer's
//! signatures can be larger, so the rate asked for is raised until the fee
//! covers the client's rate at the largest size any layer can take.
//!
//! The 21st Capital Rescue Key's layer is never used here: it signs only in a
//! rescue, which starts from the Recovery page.

use std::collections::{HashMap, HashSet};
use std::convert::TryFrom;
use std::sync::Arc;

use iced::{
    widget::{column, row, Column},
    Alignment, Task,
};
use liana::{
    descriptors::{LianaDescriptor, LianaPolicy, PathInfo},
    miniscript::bitcoin::{
        address::NetworkUnchecked, bip32::Fingerprint, psbt::Psbt, Address, Amount, Network,
        OutPoint, Sequence, Txid,
    },
};
use liana_ui::{
    component::{
        amount::btc_plain,
        badge::Tile,
        keys::{self, Key},
        status::{Status, Tone},
        text::new,
        tooltip::tooltip,
    },
    spacing::HSpacing,
    theme,
    widget::Element,
};

use crate::{
    app::{menu::Menu, message::Message, view, view::coins::expire_message_units},
    daemon::{
        model::{Coin, CreateSpendResult, LabelItem, SpendStatus, SpendTx},
        Daemon, DaemonError,
    },
    t,
};

/// What the card's buttons ask for.
#[derive(Debug, Clone)]
pub enum Action {
    /// Build this payment again for the layer with this wait (in blocks).
    Use(u16),
}

/// What comes back from a rebuild.
#[derive(Debug)]
pub enum Event {
    Rebuilt(Result<Box<Psbt>, LayerError>),
}

/// Why a payment could not be built for a layer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LayerError {
    /// The coins old enough for the layer do not cover the payment.
    NotEnough { available: Amount },
    /// The payment pays one address twice, which a rebuild cannot keep.
    NotRebuildable,
    /// The daemon refused or failed: what the client reads.
    Daemon(String),
}

/// Talia: the daemon's refusal in plain words, or this card's own sentence
/// when it has none; its own words go to the log (decided 2026-11-30). The
/// card read "Could not prepare the transaction for this layer: Daemon
/// unexpected error: ...".
fn daemon_failure(error: DaemonError) -> LayerError {
    tracing::warn!("Building a payment for a later layer: {error}");
    let plain = match &error {
        DaemonError::Unexpected(raw) | DaemonError::Rpc(_, raw) => view::command_message(raw),
        DaemonError::NodeUnreachable(_) => Some(t!("warning-node-unreachable")),
        _ => None,
    };
    LayerError::Daemon(plain.unwrap_or_else(|| t!("psbt-talia-layers-failed")))
}

impl LayerError {
    pub fn message(&self) -> String {
        match self {
            Self::NotEnough { available } => t!(
                "psbt-talia-layers-not-enough",
                amount = btc_plain(available)
            ),
            Self::NotRebuildable => t!("psbt-talia-layers-not-rebuildable"),
            // Talia: said once (decided 2026-11-30): the card's own sentence
            // read twice over, "...for this layer: ...for this layer".
            Self::Daemon(message) => message.clone(),
        }
    }
}

/// Whose a layer is, for this screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The client's or an heir's: whoever holds its keys may use it.
    Usable,
    /// 21st Capital's Rescue Key: signs only in a rescue.
    Rescue,
}

/// When a layer opens for this transaction's coins.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Open,
    /// Opens once the youngest coin has waited this many more blocks.
    OpensIn(u32),
    /// A coin has no confirmation yet, so its wait has not started: the
    /// layer's whole wait, in blocks.
    OpensAfter(u16),
}

/// One later layer of the vault, as the card shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layer {
    /// The layer's wait in blocks (its older() value).
    pub timelock: u16,
    pub kind: Kind,
    /// How many of `keys` must sign.
    pub threshold: usize,
    pub keys: Vec<Fingerprint>,
    pub state: State,
}

/// What the card draws.
#[derive(Debug, Clone, Default)]
pub struct Card {
    pub layers: Vec<Layer>,
    /// The layer being prepared.
    pub busy: Option<u16>,
    pub error: Option<String>,
    /// False while something else on the screen is running (signing).
    pub enabled: bool,
}

/// Whether a coin confirmed at `height` can be spent through a layer that
/// waits `timelock` blocks in the next block (Liana's own rule for its
/// Recovery page).
pub fn qualifies(height: Option<i32>, timelock: u16, tip: i32) -> bool {
    height.is_some_and(|h| tip + 1 >= h + i32::from(timelock))
}

/// When a layer opens for coins confirmed at `heights`: the youngest coin
/// decides. Any coin without a confirmation means its wait has not started.
pub fn state_for(heights: &[Option<i32>], timelock: u16, tip: i32) -> State {
    let mut worst: i64 = 0;
    for height in heights {
        let Some(h) = height else {
            return State::OpensAfter(timelock);
        };
        let left = i64::from(*h) + i64::from(timelock) - (i64::from(tip) + 1);
        worst = worst.max(left);
    }
    if worst <= 0 {
        State::Open
    } else {
        State::OpensIn(u32::try_from(worst).unwrap_or(u32::MAX))
    }
}

/// The rate to ask the daemon for, so that a fee Liana sizes for the
/// everyday keys (`primary_vb`) still pays `feerate` at the largest size any
/// layer can take (`any_path_vb`).
pub fn raised_feerate(feerate: u64, any_path_vb: u64, primary_vb: u64) -> u64 {
    if primary_vb == 0 || any_path_vb <= primary_vb {
        return feerate;
    }
    (feerate * any_path_vb).div_ceil(primary_vb)
}

/// Mark every input with the layer's wait, before anything is signed.
pub fn set_layer_sequence(psbt: &mut Psbt, timelock: u16) {
    for txin in &mut psbt.unsigned_tx.input {
        txin.sequence = Sequence::from_height(timelock);
    }
}

/// The fingerprints of a path's keys, and how many must sign.
fn path_keys(path: &PathInfo) -> (usize, Vec<Fingerprint>) {
    let (threshold, origins) = path.thresh_origins();
    let mut keys: Vec<Fingerprint> = origins.into_keys().collect();
    keys.sort();
    (threshold, keys)
}

/// Is this transaction a replacement (it spends coins another transaction
/// already spends)?
fn is_replacement(tx: &SpendTx) -> bool {
    let txid = tx.psbt.unsigned_tx.compute_txid();
    tx.coins
        .values()
        .any(|coin| coin.spend_info.is_some_and(|info| info.txid != txid))
}

/// Whether the screen offers the card: an everyday payment nobody signed yet,
/// not a replacement, from a vault with later layers.
pub fn offered(tx: &SpendTx, policy: &LianaPolicy) -> bool {
    tx.status == SpendStatus::Unsigned
        && tx.signers().is_empty()
        && tx.sigs.recovery_paths().is_empty()
        && !tx
            .psbt
            .unsigned_tx
            .input
            .iter()
            .any(|txin| txin.sequence.is_relative_lock_time())
        && !policy.recovery_paths().is_empty()
        && !is_replacement(tx)
}

/// What the payment pays, kept for the rebuild.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Payment {
    pub destinations: Vec<(Address<NetworkUnchecked>, u64)>,
    /// Where the rest goes: the payment's own change address or, for a send
    /// of everything to one address, that address (the way Send's "max"
    /// builds it).
    pub change: Option<Address<NetworkUnchecked>>,
}

impl Payment {
    pub fn total(&self) -> u64 {
        self.destinations.iter().map(|(_, sats)| sats).sum()
    }
}

/// The payment `tx` makes. `same_coins`: whether the rebuild spends the same
/// coins (only then can a payment be rebuilt as "send everything").
/// `send_all_to`: the recipient Send's "Use all" gave the rest to, when it
/// built this payment.
///
/// Talia: only a payment built with "Use all" is read as "send everything"
/// (decided 2026-12-01). A payment of an exact amount often has no change
/// (a small rest goes to the fee) and was read so too: its recipient was
/// then paid whatever the new fee left. Every other payment keeps each
/// recipient's exact amount.
pub fn payment_of(
    tx: &SpendTx,
    same_coins: bool,
    send_all_to: Option<&Address<NetworkUnchecked>>,
) -> Result<Payment, LayerError> {
    let change_indexes = tx.change_address_indexes();
    let outputs = &tx.psbt.unsigned_tx.output;
    let address = |i: usize| -> Result<Address<NetworkUnchecked>, LayerError> {
        Address::from_script(&outputs[i].script_pubkey, tx.network)
            .map(|a| a.as_unchecked().clone())
            .map_err(|_| LayerError::NotRebuildable)
    };
    let mut change = None;
    let mut max_recipient = None;
    if let Some(first) = change_indexes.first() {
        change = Some(*first);
    } else if let (true, Some(to)) = (same_coins, send_all_to) {
        // The recipient of "Use all" takes the rest.
        max_recipient = outputs.iter().position(|output| {
            to.assume_checked_ref()
                .matches_script_pubkey(&output.script_pubkey)
        });
    }
    let rest = change.or(max_recipient);
    let mut destinations = Vec::with_capacity(outputs.len());
    let mut seen = HashSet::new();
    for (i, output) in outputs.iter().enumerate() {
        if Some(i) == rest {
            continue;
        }
        let addr = address(i)?;
        if !seen.insert(addr.clone()) {
            return Err(LayerError::NotRebuildable);
        }
        destinations.push((addr, output.value.to_sat()));
    }
    let change = rest.map(address).transpose()?;
    if let Some(change) = &change {
        if seen.contains(change) {
            return Err(LayerError::NotRebuildable);
        }
    }
    Ok(Payment {
        destinations,
        change,
    })
}

/// Coins for the payment from `candidates` (all old enough), largest first,
/// until they cover `target` sats.
pub fn pick_coins(candidates: &[Coin], target: u64) -> Vec<OutPoint> {
    let mut sorted: Vec<&Coin> = candidates.iter().collect();
    sorted.sort_by(|a, b| b.amount.cmp(&a.amount).then(a.outpoint.cmp(&b.outpoint)));
    let mut picked = Vec::new();
    let mut sum = 0u64;
    for coin in sorted {
        if sum >= target && !picked.is_empty() {
            break;
        }
        sum += coin.amount.to_sat();
        picked.push(coin.outpoint);
    }
    picked
}

/// The coins of the wallet that a layer waiting `timelock` blocks can spend.
pub fn layer_coins(coins: &[Coin], timelock: u16, tip: i32) -> Vec<Coin> {
    coins
        .iter()
        .filter(|c| {
            c.spend_info.is_none() && !c.is_immature && qualifies(c.block_height, timelock, tip)
        })
        .cloned()
        .collect()
}

/// The vault's later layers as the card shows them for `tx`.
///
/// `ours`: our co-signer fingerprints and, when known, our Rescue Key
/// fingerprints. A layer holding one of our Rescue Keys is the rescue layer;
/// a layer holding our co-signer is a normal layer. Without the rescue list
/// no layer is marked as the rescue one.
pub fn layers(
    tx: &SpendTx,
    policy: &LianaPolicy,
    wallet_coins: &[Coin],
    tip: i32,
    rescue_keys: Option<&[Fingerprint]>,
) -> Vec<Layer> {
    let heights: Vec<Option<i32>> = tx
        .psbt
        .unsigned_tx
        .input
        .iter()
        .map(|txin| {
            tx.coins
                .get(&txin.previous_output)
                .and_then(|c| c.block_height)
        })
        .collect();
    let paid: u64 = {
        let wallet_outputs: HashSet<usize> = tx.change_address_indexes().into_iter().collect();
        tx.psbt
            .unsigned_tx
            .output
            .iter()
            .enumerate()
            .filter(|(i, _)| !wallet_outputs.contains(i))
            .map(|(_, o)| o.value.to_sat())
            .sum::<u64>()
            + tx.wallet_tx.fee().map(|f| f.to_sat()).unwrap_or(0)
    };
    policy
        .recovery_paths()
        .iter()
        .map(|(timelock, path)| {
            let (threshold, keys) = path_keys(path);
            let kind = match rescue_keys {
                Some(rescue) if keys.iter().any(|k| rescue.contains(k)) => Kind::Rescue,
                _ => Kind::Usable,
            };
            let mut state = state_for(&heights, *timelock, tip);
            if state != State::Open && kind == Kind::Usable {
                // Other coins old enough for this layer may pay it instead.
                let available: u64 = layer_coins(wallet_coins, *timelock, tip)
                    .iter()
                    .map(|c| c.amount.to_sat())
                    .sum();
                if available >= paid {
                    state = State::Open;
                }
            }
            Layer {
                timelock: *timelock,
                kind,
                threshold,
                keys,
                state,
            }
        })
        .collect()
}

/// Our co-signer keys on the path this transaction is on: the layer its
/// inputs wait for, or the everyday keys (decided 2026-11-29). The co-signing
/// button is offered only when one of them is ours.
pub fn path_in_play(tx: &SpendTx, policy: &LianaPolicy) -> Vec<Fingerprint> {
    match tx.recovery_timelock() {
        Some(timelock) => policy
            .recovery_paths()
            .get(&timelock)
            .map(|path| path_keys(path).1)
            .unwrap_or_default(),
        None => path_keys(policy.primary_path()).1,
    }
}

fn fee_of(psbt: &Psbt) -> Option<u64> {
    let mut inputs = 0u64;
    for input in &psbt.inputs {
        inputs += input.witness_utxo.as_ref()?.value.to_sat();
    }
    let outputs: u64 = psbt
        .unsigned_tx
        .output
        .iter()
        .map(|o| o.value.to_sat())
        .sum();
    inputs.checked_sub(outputs)
}

/// Build `tx`'s payment again for the layer waiting `timelock` blocks.
/// `candidates`: the wallet's coins old enough for that layer. When `saved`,
/// the new transaction replaces the old draft in the daemon.
/// `send_all_to`: see `payment_of`.
#[allow(clippy::too_many_arguments)]
pub async fn rebuild(
    daemon: Arc<dyn Daemon + Sync + Send>,
    desc: LianaDescriptor,
    tx: SpendTx,
    timelock: u16,
    candidates: Vec<Coin>,
    tip: i32,
    saved: bool,
    send_all_to: Option<Address<NetworkUnchecked>>,
) -> Result<Psbt, LayerError> {
    let old_txid: Txid = tx.psbt.unsigned_tx.compute_txid();
    let inputs: Vec<OutPoint> = tx
        .psbt
        .unsigned_tx
        .input
        .iter()
        .map(|txin| txin.previous_output)
        .collect();
    let same_coins = inputs.iter().all(|op| {
        tx.coins
            .get(op)
            .is_some_and(|c| qualifies(c.block_height, timelock, tip))
    });
    let payment = payment_of(&tx, same_coins, send_all_to.as_ref())?;
    let destinations: HashMap<Address<NetworkUnchecked>, u64> =
        payment.destinations.iter().cloned().collect();
    let available = Amount::from_sat(candidates.iter().map(|c| c.amount.to_sat()).sum());

    // The client's rate, as the draft pays it for the everyday keys.
    let feerate = tx.min_feerate_vb().unwrap_or(1).max(1);
    let primary_vb = desc.unsigned_tx_max_vbytes(&tx.psbt.unsigned_tx, true);
    let any_vb = desc.unsigned_tx_max_vbytes(&tx.psbt.unsigned_tx, false);
    let mut asked = raised_feerate(feerate, any_vb, primary_vb);

    let mut outpoints = if same_coins {
        inputs.clone()
    } else {
        let fee_guess = tx.wallet_tx.fee().map(|f| f.to_sat()).unwrap_or(0);
        pick_coins(&candidates, payment.total() + fee_guess)
    };
    let mut attempts = candidates.len() + 4;
    let psbt = loop {
        if attempts == 0 {
            return Err(LayerError::Daemon(t!("psbt-talia-layers-failed")));
        }
        attempts -= 1;
        let answer = daemon
            .create_spend_tx(&outpoints, &destinations, asked, payment.change.clone())
            .await
            .map_err(daemon_failure)?;
        match answer {
            CreateSpendResult::InsufficientFunds { missing } => {
                if same_coins {
                    return Err(LayerError::NotEnough { available });
                }
                let mut added = 0u64;
                let mut rest: Vec<&Coin> = candidates
                    .iter()
                    .filter(|c| !outpoints.contains(&c.outpoint))
                    .collect();
                rest.sort_by(|a, b| b.amount.cmp(&a.amount));
                for coin in rest {
                    if added >= missing {
                        break;
                    }
                    added += coin.amount.to_sat();
                    outpoints.push(coin.outpoint);
                }
                if added < missing {
                    return Err(LayerError::NotEnough { available });
                }
            }
            CreateSpendResult::Success { psbt, .. } => {
                let any_vb = desc.unsigned_tx_max_vbytes(&psbt.unsigned_tx, false);
                match fee_of(&psbt) {
                    Some(fee) if fee >= feerate * any_vb => break psbt,
                    Some(_) => asked += 1,
                    None => return Err(LayerError::Daemon(t!("psbt-talia-layers-failed"))),
                }
            }
        }
    };
    let mut psbt = psbt;
    set_layer_sequence(&mut psbt, timelock);

    if saved {
        daemon
            .update_spend_tx(&psbt)
            .await
            .map_err(daemon_failure)?;
        let new_txid = psbt.unsigned_tx.compute_txid();
        if let Some(label) = tx.labels.get(&old_txid.to_string()) {
            let mut labels = HashMap::new();
            labels.insert(LabelItem::Txid(new_txid), Some(label.clone()));
            // A label that did not carry over is not worth losing the rebuild.
            if let Err(e) = daemon.update_labels(&labels).await {
                tracing::warn!("Label of the rebuilt transaction: {e}");
            }
        }
        // Talia: the old draft goes only while it holds no signature, read
        // again from the daemon (decided 2026-12-01): one signed meanwhile
        // stays in Drafts.
        crate::app::talia_autosave::replace(daemon.as_ref(), old_txid).await;
    }
    Ok(psbt)
}

/// The task "Use this layer" starts.
#[allow(clippy::too_many_arguments)]
pub fn rebuild_task(
    daemon: Arc<dyn Daemon + Sync + Send>,
    desc: LianaDescriptor,
    tx: SpendTx,
    timelock: u16,
    candidates: Vec<Coin>,
    tip: i32,
    saved: bool,
    send_all_to: Option<Address<NetworkUnchecked>>,
) -> Task<Message> {
    Task::perform(
        rebuild(
            daemon,
            desc,
            tx,
            timelock,
            candidates,
            tip,
            saved,
            send_all_to,
        ),
        |res| Message::TaliaLayers(Event::Rebuilt(res.map(Box::new))),
    )
}

/// The rebuilt transaction as the screen holds it: its coins, the old
/// labels under the new txid, the status read from its signatures.
pub fn rebuilt_tx(
    old: &SpendTx,
    psbt: Psbt,
    wallet_coins: &[Coin],
    desc: &LianaDescriptor,
    network: Network,
    tip: i32,
) -> SpendTx {
    let inputs: HashSet<OutPoint> = psbt
        .unsigned_tx
        .input
        .iter()
        .map(|txin| txin.previous_output)
        .collect();
    let mut coins: Vec<Coin> = wallet_coins
        .iter()
        .filter(|c| inputs.contains(&c.outpoint))
        .cloned()
        .collect();
    for coin in old.coins.values() {
        if inputs.contains(&coin.outpoint) && !coins.iter().any(|c| c.outpoint == coin.outpoint) {
            coins.push(coin.clone());
        }
    }
    let secp = liana::miniscript::bitcoin::secp256k1::Secp256k1::verification_only();
    let mut tx = SpendTx::new(None, psbt, coins, desc, &secp, network);
    tx.refresh_status(desc, tip);
    let old_txid = old.psbt.unsigned_tx.compute_txid().to_string();
    let new_txid = tx.psbt.unsigned_tx.compute_txid().to_string();
    for (key, label) in &old.labels {
        if *key == old_txid {
            tx.labels.insert(new_txid.clone(), label.clone());
        } else if !key.starts_with(&old_txid) {
            tx.labels.insert(key.clone(), label.clone());
        }
    }
    tx
}

fn duration(blocks: u32) -> String {
    expire_message_units(blocks).join(" ")
}

/// The vault's later layers under the keys, as the iPhone app lists them
/// (decided 2026-11-30): a small heading, then one row per layer in the shape
/// of a key's row. An open layer has the clock and is pressed to use it; one
/// still waiting has the lock and says when it opens; the Rescue Key's layer
/// leads to Recovery. Everything in it is owned, so it borrows nothing from
/// the screen but the key names.
pub fn card_view<'a>(
    card: &Card,
    key_aliases: &'a HashMap<Fingerprint, String>,
) -> Element<'a, view::Message> {
    let name = |fp: &Fingerprint| -> String {
        key_aliases
            .get(fp)
            .cloned()
            .unwrap_or_else(|| keys::fingerprint(fp))
    };
    let header = row![
        keys::kicker(t!("psbt-talia-layers-title")),
        tooltip(t!("psbt-talia-layers-help")),
    ]
    .spacing(HSpacing::S)
    .align_y(Alignment::Center);

    let mut rows = Column::new().spacing(keys::ROW_GAP);
    for layer in &card.layers {
        rows = rows.push(keys::row(layer_row(card, layer, &name)));
    }
    let error = card
        .error
        .clone()
        .map(|e| new::caption(e).style(theme::text::warning));
    column![header, rows, error].spacing(keys::ROW_GAP).into()
}

/// One layer as a row: who signs it, when it opens, and what pressing it
/// does.
fn layer_row(
    card: &Card,
    layer: &Layer,
    name: &dyn Fn(&Fingerprint) -> String,
) -> Key<view::Message> {
    if layer.kind == Kind::Rescue {
        let state = if card.enabled {
            keys::State::Ready(view::Message::Menu(Menu::Recovery))
        } else {
            keys::State::Idle
        };
        return Key::new(Tile::Rescue, t!("installer-talia-rescue-key"))
            .text(t!("psbt-talia-layers-rescue-only"))
            .state(state);
    }
    let title = if layer.keys.len() == 1 {
        t!("psbt-talia-layers-alone", name = name(&layer.keys[0]))
    } else {
        t!(
            "psbt-talia-layers-any",
            k = layer.threshold,
            n = layer.keys.len()
        )
    };
    let names = (layer.keys.len() > 1).then(|| {
        layer
            .keys
            .iter()
            .map(name)
            .collect::<Vec<String>>()
            .join(", ")
    });
    let (tile, note, state) = if card.busy == Some(layer.timelock) {
        (
            Tile::Layer,
            None,
            keys::State::Busy(t!("psbt-talia-layers-preparing")),
        )
    } else {
        match layer.state {
            State::Open => (
                Tile::Layer,
                Some(Status::new(t!("psbt-talia-layers-open"), Tone::Positive)),
                if card.enabled && card.busy.is_none() {
                    keys::State::Ready(view::Message::TaliaLayers(Action::Use(layer.timelock)))
                } else {
                    keys::State::Idle
                },
            ),
            State::OpensIn(blocks) => (
                Tile::LayerLocked,
                Some(Status::quiet(t!(
                    "psbt-talia-layers-opens-in",
                    duration = duration(blocks)
                ))),
                keys::State::Idle,
            ),
            State::OpensAfter(blocks) => (
                Tile::LayerLocked,
                Some(Status::quiet(t!(
                    "psbt-talia-layers-opens-after",
                    duration = duration(u32::from(blocks))
                ))),
                keys::State::Idle,
            ),
        }
    };
    let mut key = Key::new(tile, title).state(state);
    if let Some(names) = names {
        key = key.text(names);
    }
    if let Some(note) = note {
        key = key.note(note);
    }
    key
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::str::FromStr;

    // The vault of the PSBT screen's own test (state/psbt.rs): a 2-of-2,
    // then after 65535 blocks either key alone.
    const DESC: &str = "wsh(or_d(multi(2,[f714c228/48'/1'/0'/2']tpubDEwJnTwfKoMvu8AXXBPydBVWDpzNP5tatjjZ56q4TQioGL7iL9xzTbMoCCQ3tfGihtff7vtR4xsjcRuhZ7HWARVAkGZ1HZcpBhVdou76k7j/<0;1>/*,[2522f23c/48'/1'/0'/2']tpubDEoTU4bDW1EXN1rnLXnRfue1a7DeqjJcs39PkEeLcVXhVKzCnFo9yQX2EeeXJ6kh4hgbz5o9v7YAc1EE97AEJpJbKNmDxE3ZQo4msGPSp2J/<0;1>/*),and_v(v:thresh(1,pkh([f714c228/48'/1'/0'/2']tpubDEwJnTwfKoMvu8AXXBPydBVWDpzNP5tatjjZ56q4TQioGL7iL9xzTbMoCCQ3tfGihtff7vtR4xsjcRuhZ7HWARVAkGZ1HZcpBhVdou76k7j/<2;3>/*),a:pkh([2522f23c/48'/1'/0'/2']tpubDEoTU4bDW1EXN1rnLXnRfue1a7DeqjJcs39PkEeLcVXhVKzCnFo9yQX2EeeXJ6kh4hgbz5o9v7YAc1EE97AEJpJbKNmDxE3ZQo4msGPSp2J/<2;3>/*)),older(65535))))#9s8ekrce";
    // An unsigned everyday spend from it (state/psbt.rs, signatures removed
    // in `unsigned_psbt`): one coin, a payment and a change output.
    const PSBT: &str = "cHNidP8BAIkCAAAAAc0x/jtWvFugrl8zc34KVIlWCugXT6JNtgir6UqX+Vv6AQAAAAD9////AkBCDwAAAAAAIgAgtQu/fA/8rQhJ0I6wUoBDO0vNa3lgsEpEIj7rTOMnBcXuIEkBAAAAACIAIOdCiXh7yL2V/f6S6KMTOzgqKkqyIXgmFuwDnmXbIiosAAAAAAABAP04AQIAAAAAAQKYYriMs/PtSqm6LPNWWFYskTL6nWZegJdwxYcVCRn8vwEAAAAA/f///87D7dkdgMd1Laj/v6xspNRtrQXGP+8BPFMLqkeBb6MRAQAAAAD9////AuGQDgAAAAAAIlEg7DgdNxI7WybaPUZXcMCh+uN1E4X8E5DzJIlj83S+tIMQZFgBAAAAACIAIJZAn7j5iOen7xo2sKzjMc24llTZIuS+RpdwcLHtE6ufAUCksqYUJBbHB9x8eHdoRvRqiGzG4wQXpmY96vh14zAJEM2CS/oZaNVC4Wj8rY2cdjAvZj9dlVZFPbOxx9g5tFxUAUA24s2KJ7sjSHUAcUSd4yqRK/G3CZM8qhkhyHhGDSS0zZvZaIcgoqOPe23gH32wAI9Aax1gJUDv4kKOqOx64ltg9BADAAEBKxBkWAEAAAAAIgAglkCfuPmI56fvGjawrOMxzbiWVNki5L5Gl3Bwse0Tq58BBYZSIQIeYxzruE4/cvi6zbRmB1asJO0bMfUutoH0bpubw1zAZSEDLZSmORZKW/k5A+4QxJR2/H+vcV8U0WPX9SvS+MRMffNSrnNkdqkUmNf1mL657o/oxxnHkIrtdNkbge+IrGt2qRSIigBO15eaB9dj93ihNpAX9HHDuoisbJNRiAP//wCyaCIGAh5jHOu4Tj9y+LrNtGYHVqwk7Rsx9S62gfRum5vDXMBlHPcUwigwAACAAQAAgAAAAIACAACAAAAAAAAAAAAiBgIr7HqsyKEvERWQsmsv6FleMuXThpI77+TVkQ3TSOOLURz3FMIoMAAAgAEAAIAAAACAAgAAgAIAAAAAAAAAIgYDLZSmORZKW/k5A+4QxJR2/H+vcV8U0WPX9SvS+MRMffMcJSLyPDAAAIABAACAAAAAgAIAAIAAAAAAAAAAACIGA/h0pUXGHq1+kSuTYVTO8RHKfQLJlhfNtm+qdcIIr09jHCUi8jwwAACAAQAAgAAAAIACAACAAgAAAAAAAAAAIgICGAO/4xFiX/S5DXTV6uARFTcMwP1hto8BtPkdn3gIjf0c9xTCKDAAAIABAACAAAAAgAIAAIACAAAAAgAAACICAuNOSbsNRv31XkF2ygwCOuCnsJNRLhV0isJ/VRdj1k7IHPcUwigwAACAAQAAgAAAAIACAACAAAAAAAIAAAAiAgOpBJHEchNOeXuQwuLHlwOfkAyfoGvrYfb4pCFLKEPw2hwlIvI8MAAAgAEAAIAAAACAAgAAgAIAAAACAAAAIgIDyLkJiZTjLCysDOQotYs9us5CEYev4kyTYW2uL2r5H1McJSLyPDAAAIABAACAAAAAgAIAAIAAAAAAAgAAAAAiAgIlvGBvHRPmmVP6sn9g/akW2VJAvbJagMnZ/24gLdITsxz3FMIoMAAAgAEAAIAAAACAAgAAgAMAAAADAAAAIgIDNmVQOMMezQgABjk1zjfc3I2eKFJ4xLqT55jG4BP4p0Ec9xTCKDAAAIABAACAAAAAgAIAAIABAAAAAwAAACICA4Subm7T6yYCMWLgDtMy92hOgjanJefukbCOSVEHlX0IHCUi8jwwAACAAQAAgAAAAIACAACAAQAAAAMAAAAiAgPpsETw12nxLEM6OSOPfxp4YYj8NtRcLdqBpi3S4/BTuRwlIvI8MAAAgAEAAIAAAACAAgAAgAMAAAADAAAAAA==";
    const COIN: &str = "fa5bf9974ae9ab08b64da24f17e80a5689540a7e73335faea05bbc563bfe31cd:1";

    fn desc() -> LianaDescriptor {
        LianaDescriptor::from_str(DESC).unwrap()
    }

    fn unsigned_psbt() -> Psbt {
        let mut psbt = Psbt::from_str(PSBT).unwrap();
        for input in &mut psbt.inputs {
            input.partial_sigs.clear();
        }
        psbt
    }

    fn coin(outpoint: &str, sats: u64, height: Option<i32>) -> Coin {
        serde_json::from_value(serde_json::json!({
            "amount": sats,
            "outpoint": outpoint,
            "address": "TB1QJEQFLW8E3RN60MC6X6C2ECE3EKUFV4XEYTJTU35HWPCTRMGN4W0S3DCXH5",
            "block_height": height,
            "derivation_index": 0,
            "is_immature": false,
            "is_change": false,
            "is_from_self": false,
        }))
        .unwrap()
    }

    /// A draft of the vault above: one payment and change.
    pub(crate) fn spend_tx(height: Option<i32>) -> SpendTx {
        let secp = liana::miniscript::bitcoin::secp256k1::Secp256k1::verification_only();
        let mut tx = SpendTx::new(
            None,
            unsigned_psbt(),
            vec![coin(COIN, 22_570_000, height)],
            &desc(),
            &secp,
            Network::Testnet,
        );
        tx.status = SpendStatus::Unsigned;
        tx
    }

    #[test]
    fn a_coin_qualifies_once_its_wait_has_passed() {
        // Liana's rule: spendable in the next block.
        assert!(qualifies(Some(100), 10, 109));
        assert!(!qualifies(Some(100), 10, 108));
        assert!(!qualifies(None, 10, 1_000_000));
    }

    #[test]
    fn the_youngest_coin_decides_when_a_layer_opens() {
        assert_eq!(state_for(&[Some(100), Some(90)], 10, 109), State::Open);
        assert_eq!(
            state_for(&[Some(100), Some(105)], 10, 109),
            State::OpensIn(5)
        );
        assert_eq!(
            state_for(&[Some(100), None], 10, 109),
            State::OpensAfter(10)
        );
    }

    #[test]
    fn only_unspent_old_enough_coins_pay_a_layer() {
        let mut spent = coin(
            "0000000000000000000000000000000000000000000000000000000000000001:0",
            5,
            Some(1),
        );
        spent.spend_info = Some(lianad::commands::LCSpendInfo {
            txid: Txid::from_str(
                "0000000000000000000000000000000000000000000000000000000000000002",
            )
            .unwrap(),
            height: None,
        });
        let old = coin(
            "0000000000000000000000000000000000000000000000000000000000000003:0",
            7,
            Some(1),
        );
        let young = coin(
            "0000000000000000000000000000000000000000000000000000000000000004:0",
            9,
            Some(95),
        );
        let picked = layer_coins(&[spent, old.clone(), young], 10, 100);
        assert_eq!(picked.len(), 1);
        assert_eq!(picked[0].outpoint, old.outpoint);
    }

    #[test]
    fn coins_are_picked_largest_first_until_they_cover_the_payment() {
        let a = coin(
            "0000000000000000000000000000000000000000000000000000000000000005:0",
            3_000,
            Some(1),
        );
        let b = coin(
            "0000000000000000000000000000000000000000000000000000000000000006:0",
            10_000,
            Some(1),
        );
        let c = coin(
            "0000000000000000000000000000000000000000000000000000000000000007:0",
            5_000,
            Some(1),
        );
        assert_eq!(
            pick_coins(&[a.clone(), b.clone(), c.clone()], 12_000),
            vec![b.outpoint, c.outpoint]
        );
        assert_eq!(pick_coins(&[a, b.clone(), c], 1), vec![b.outpoint]);
    }

    #[test]
    fn the_raised_rate_never_pays_less_than_asked_at_any_layers_size() {
        let desc = desc();
        let tx = unsigned_psbt().unsigned_tx;
        let primary = desc.unsigned_tx_max_vbytes(&tx, true);
        let any = desc.unsigned_tx_max_vbytes(&tx, false);
        assert!(primary > 0 && any > 0);
        for rate in [1u64, 2, 3, 7, 25, 120, 999] {
            let raised = raised_feerate(rate, any, primary);
            // Liana pays `raised` at the everyday size; the layer's size
            // must still get at least `rate`.
            assert!(raised * primary >= rate * any, "rate {}", rate);
            assert!(raised >= rate);
        }
        // A quiet day: 1 sat/vB with a layer 10% larger is asked as 2.
        assert_eq!(raised_feerate(1, 110, 100), 2);
        assert_eq!(raised_feerate(10, 110, 100), 11);
        // Never lowered, and nothing to raise when the layer is no larger.
        assert_eq!(raised_feerate(5, 100, 100), 5);
        assert_eq!(raised_feerate(5, 90, 100), 5);
    }

    #[test]
    fn the_layers_wait_puts_the_spend_on_that_layer() {
        let desc = desc();
        let mut psbt = unsigned_psbt();
        assert!(desc
            .partial_spend_info(&psbt)
            .unwrap()
            .recovery_paths()
            .is_empty());
        set_layer_sequence(&mut psbt, 65535);
        assert!(psbt
            .unsigned_tx
            .input
            .iter()
            .all(|txin| txin.sequence == Sequence::from_height(65535)));
        // Liana itself now reads it as a spend on that layer.
        let info = desc.partial_spend_info(&psbt).unwrap();
        assert!(info.recovery_paths().contains_key(&65535));
        // Still a transaction that can be replaced (BIP 125).
        assert!(psbt.unsigned_tx.is_explicitly_rbf());
    }

    #[test]
    fn the_card_shows_each_layer_and_when_it_opens() {
        let desc = desc();
        let policy = desc.policy();
        let tx = spend_tx(Some(200_949));
        assert!(offered(&tx, &policy));

        let open = layers(&tx, &policy, &[], 200_949 + 65_534, None);
        assert_eq!(open.len(), 1);
        assert_eq!(open[0].timelock, 65535);
        assert_eq!(open[0].kind, Kind::Usable);
        assert_eq!(open[0].threshold, 1);
        assert_eq!(open[0].keys.len(), 2);
        assert_eq!(open[0].state, State::Open);

        let waiting = layers(&tx, &policy, &[], 200_949 + 65_000, None);
        assert_eq!(waiting[0].state, State::OpensIn(534));

        let unconfirmed = layers(&spend_tx(None), &policy, &[], 300_000, None);
        assert_eq!(unconfirmed[0].state, State::OpensAfter(65535));

        // A layer holding one of our Rescue Keys is the rescue layer.
        let f714 = Fingerprint::from_str("f714c228").unwrap();
        let rescue = layers(&tx, &policy, &[], 300_000, Some(&[f714]));
        assert_eq!(rescue[0].kind, Kind::Rescue);
    }

    #[test]
    fn other_old_coins_can_open_a_layer_for_a_young_payment() {
        let desc = desc();
        let policy = desc.policy();
        let tip = 200_949 + 100;
        let tx = spend_tx(Some(200_949));
        let big_old = coin(
            "0000000000000000000000000000000000000000000000000000000000000008:0",
            30_000_000,
            Some(1),
        );
        let small_old = coin(
            "0000000000000000000000000000000000000000000000000000000000000009:0",
            1_000,
            Some(1),
        );
        assert_eq!(
            layers(&tx, &policy, &[big_old], tip, None)[0].state,
            State::Open
        );
        assert!(matches!(
            layers(&tx, &policy, &[small_old], tip, None)[0].state,
            State::OpensIn(_)
        ));
    }

    #[test]
    fn no_card_once_signed_on_a_layer_or_for_a_replacement() {
        let desc = desc();
        let policy = desc.policy();
        // Signed: one of the vault's keys has signed.
        let secp = liana::miniscript::bitcoin::secp256k1::Secp256k1::verification_only();
        let mut psbt = unsigned_psbt();
        let signer = *psbt.inputs[0].bip32_derivation.keys().next().unwrap();
        let signing = liana::miniscript::bitcoin::secp256k1::Secp256k1::signing_only();
        let secret =
            liana::miniscript::bitcoin::secp256k1::SecretKey::from_slice(&[7u8; 32]).unwrap();
        let message = liana::miniscript::bitcoin::secp256k1::Message::from_digest([1u8; 32]);
        psbt.inputs[0].partial_sigs.insert(
            liana::miniscript::bitcoin::PublicKey::new(signer),
            liana::miniscript::bitcoin::ecdsa::Signature::sighash_all(
                signing.sign_ecdsa(&message, &secret),
            ),
        );
        let mut signed = SpendTx::new(
            None,
            psbt,
            vec![coin(COIN, 22_570_000, Some(1))],
            &desc,
            &secp,
            Network::Testnet,
        );
        signed.status = SpendStatus::Unsigned;
        assert!(!signed.signers().is_empty());
        assert!(!offered(&signed, &policy));

        // Already on a layer.
        let mut psbt = unsigned_psbt();
        set_layer_sequence(&mut psbt, 65535);
        let mut on_layer = SpendTx::new(
            None,
            psbt,
            vec![coin(COIN, 22_570_000, Some(1))],
            &desc,
            &secp,
            Network::Testnet,
        );
        on_layer.status = SpendStatus::Unsigned;
        assert!(!offered(&on_layer, &policy));

        // A replacement: its coin is spent by another transaction.
        let mut replaced = coin(COIN, 22_570_000, Some(1));
        replaced.spend_info = Some(lianad::commands::LCSpendInfo {
            txid: Txid::from_str(
                "00000000000000000000000000000000000000000000000000000000000000aa",
            )
            .unwrap(),
            height: None,
        });
        let mut replacement = SpendTx::new(
            None,
            unsigned_psbt(),
            vec![replaced],
            &desc,
            &secp,
            Network::Testnet,
        );
        replacement.status = SpendStatus::Unsigned;
        assert!(!offered(&replacement, &policy));
    }

    #[test]
    fn the_payment_keeps_its_recipients_and_its_change() {
        let tx = spend_tx(Some(1));
        let payment = payment_of(&tx, true, None).unwrap();
        let change_indexes = tx.change_address_indexes();
        assert_eq!(change_indexes.len(), 1);
        assert!(payment.change.is_some());
        // Everything but the change output is a recipient, amount unchanged.
        assert_eq!(
            payment.destinations.len(),
            tx.psbt.unsigned_tx.output.len() - 1
        );
        let paid: u64 = tx
            .psbt
            .unsigned_tx
            .output
            .iter()
            .enumerate()
            .filter(|(i, _)| !change_indexes.contains(i))
            .map(|(_, o)| o.value.to_sat())
            .sum();
        assert_eq!(payment.total(), paid);
    }

    /// The address an output of `tx` pays.
    fn paid_to(tx: &SpendTx, i: usize) -> Address<NetworkUnchecked> {
        Address::from_script(&tx.psbt.unsigned_tx.output[i].script_pubkey, tx.network)
            .unwrap()
            .as_unchecked()
            .clone()
    }

    #[test]
    fn a_send_of_everything_to_the_vault_itself_stays_one() {
        // The fixture without its change output: its one output pays the
        // vault's own address, "Use all" on Send.
        let mut psbt = unsigned_psbt();
        let change = spend_tx(Some(1)).change_address_indexes()[0];
        psbt.unsigned_tx.output.remove(change);
        psbt.outputs.remove(change);
        let secp = liana::miniscript::bitcoin::secp256k1::Secp256k1::verification_only();
        let tx = SpendTx::new(
            None,
            psbt,
            vec![coin(COIN, 22_570_000, Some(1))],
            &desc(),
            &secp,
            Network::Testnet,
        );
        let payment = payment_of(&tx, true, Some(&paid_to(&tx, 0))).unwrap();
        assert!(payment.destinations.is_empty());
        assert!(payment.change.is_some());
    }

    /// The fixture without its change output, its other output paid to an
    /// address outside the vault: one recipient, no change.
    fn without_change() -> SpendTx {
        let mut psbt = unsigned_psbt();
        let change = spend_tx(Some(1)).change_address_indexes()[0];
        psbt.unsigned_tx.output.remove(change);
        psbt.outputs.remove(change);
        psbt.unsigned_tx.output[0].script_pubkey = liana::miniscript::bitcoin::ScriptBuf::from_hex(
            "00140707070707070707070707070707070707070707",
        )
        .unwrap();
        psbt.outputs[0] = Default::default();
        let secp = liana::miniscript::bitcoin::secp256k1::Secp256k1::verification_only();
        SpendTx::new(
            None,
            psbt,
            vec![coin(COIN, 22_570_000, Some(1))],
            &desc(),
            &secp,
            Network::Testnet,
        )
    }

    /// Talia: a payment built with "Use all" stays a send of everything
    /// (decided 2026-12-01).
    #[test]
    fn a_send_of_everything_stays_a_send_of_everything() {
        let tx = without_change();
        let to = paid_to(&tx, 0);
        let same = payment_of(&tx, true, Some(&to)).unwrap();
        assert!(same.destinations.is_empty());
        assert_eq!(same.change, Some(to.clone()));
        // With other coins it is paid as an exact amount instead.
        let other = payment_of(&tx, false, Some(&to)).unwrap();
        assert_eq!(other.destinations.len(), 1);
        assert!(other.change.is_none());
    }

    /// Talia: a payment of an exact amount without change (its small rest
    /// went to the fee) keeps its recipient's exact amount, and the rest
    /// goes to the vault's change as usual (decided 2026-12-01). It was read
    /// as a send of everything: the recipient got whatever the new fee left.
    #[test]
    fn a_payment_without_change_keeps_its_amount() {
        let tx = without_change();
        let amount = tx.psbt.unsigned_tx.output[0].value.to_sat();
        let payment = payment_of(&tx, true, None).unwrap();
        assert_eq!(payment.destinations, vec![(paid_to(&tx, 0), amount)]);
        assert!(payment.change.is_none());
        // "Use all" on another recipient does not touch this one.
        let elsewhere: Address<NetworkUnchecked> =
            "tb1qjeqflw8e3rn60mc6x6c2ece3ekufv4xeytjtu35hwpctrmgn4w0s3dcxh5"
                .parse()
                .unwrap();
        let payment = payment_of(&tx, true, Some(&elsewhere)).unwrap();
        assert_eq!(payment.destinations, vec![(paid_to(&tx, 0), amount)]);
        assert!(payment.change.is_none());
    }

    fn mock(
        requests: Vec<(
            Option<serde_json::Value>,
            Result<serde_json::Value, DaemonError>,
        )>,
    ) -> Arc<dyn Daemon + Sync + Send> {
        Arc::new(crate::daemon::client::Lianad::new(
            crate::utils::mock::Daemon::new(requests).run(),
        ))
    }

    /// The coins old enough for the layer after 65535 blocks, at this tip.
    const TIP: i32 = 70_000;

    /// Talia: "Use this layer" asks the daemon for the recipient's exact
    /// amount and no address for the rest, so a payment without change is
    /// never turned into a send of everything (decided 2026-12-01). Coins
    /// that cannot pay the new fee say so.
    #[tokio::test]
    async fn a_payment_without_change_is_built_again_with_its_amount() {
        // One coin of 22 570 000 sats pays 22 569 000: the rest, 1 000 sats,
        // is the fee, no change.
        let mut tx = without_change();
        tx.psbt.unsigned_tx.output[0].value = Amount::from_sat(22_569_000);
        let secp = liana::miniscript::bitcoin::secp256k1::Secp256k1::verification_only();
        let tx = SpendTx::new(
            None,
            tx.psbt,
            vec![coin(COIN, 22_570_000, Some(1))],
            &desc(),
            &secp,
            Network::Testnet,
        );
        let to = paid_to(&tx, 0);
        let feerate = tx.min_feerate_vb().unwrap().max(1);
        let asked = raised_feerate(
            feerate,
            desc().unsigned_tx_max_vbytes(&tx.psbt.unsigned_tx, false),
            desc().unsigned_tx_max_vbytes(&tx.psbt.unsigned_tx, true),
        );
        let daemon = mock(vec![(
            Some(serde_json::json!({
                "method": "createspend",
                "params": [{ to.assume_checked_ref().to_string(): 22_569_000 }, [COIN], asked],
            })),
            Ok(serde_json::json!({ "missing": 120 })),
        )]);
        let res = rebuild(
            daemon,
            desc(),
            tx,
            65535,
            vec![coin(COIN, 22_570_000, Some(1))],
            TIP,
            true,
            None,
        )
        .await;
        assert_eq!(
            res,
            Err(LayerError::NotEnough {
                available: Amount::from_sat(22_570_000)
            })
        );
    }

    /// Talia: the old draft goes after the rebuild only while it holds no
    /// signature, read again from the daemon (decided 2026-12-01): one
    /// signed meanwhile stays in Drafts.
    #[tokio::test]
    async fn a_draft_signed_meanwhile_is_not_deleted_by_the_rebuild() {
        use crate::app::talia_autosave::tests::{list_spend, signed};
        let tx = spend_tx(Some(1));
        let old = signed(tx.psbt.clone());
        // Asked only once every request listed was made, and none other.
        let nothing =
            Txid::from_str("0000000000000000000000000000000000000000000000000000000000000000")
                .unwrap();
        let finish = serde_json::json!({"method": "getlabels", "params": [[nothing.to_string()]]});
        let daemon = mock(vec![
            (
                None,
                Ok(serde_json::json!({ "psbt": unsigned_psbt().to_string(), "warnings": [] })),
            ),
            (None, Ok(serde_json::json!({}))),
            (
                Some(list_spend()),
                Ok(serde_json::json!({ "spend_txs": [{ "psbt": old.to_string() }] })),
            ),
            (Some(finish), Ok(serde_json::json!({ "labels": {} }))),
        ]);
        let rebuilt = rebuild(
            daemon.clone(),
            desc(),
            tx,
            65535,
            vec![coin(COIN, 22_570_000, Some(1))],
            TIP,
            true,
            None,
        )
        .await
        .unwrap();
        assert_eq!(
            rebuilt.unsigned_tx.input[0].sequence,
            Sequence::from_height(65535)
        );
        let finished = daemon
            .get_labels(&HashSet::from([LabelItem::Txid(nothing)]))
            .await;
        assert!(finished.is_ok(), "{:?}", finished);
    }

    /// Talia: a payment not built says why, once (decided 2026-11-30).
    #[test]
    fn a_layer_payment_not_built_says_why_once() {
        let failed = t!("psbt-talia-layers-failed");
        let message = |e| daemon_failure(e).message();
        assert_eq!(
            message(DaemonError::Unexpected(
                "Invalid feerate: 0 sats/vb.".to_string()
            )),
            t!("warning-fee-rate-invalid")
        );
        assert_eq!(
            message(DaemonError::Unexpected("Daemon panic: x".to_string())),
            failed
        );
        assert_eq!(message(DaemonError::DaemonStopped), failed);
        assert_eq!(LayerError::Daemon(failed.clone()).message(), failed);
    }
}
