//! The account statement, as Talia for iPhone makes it (decided
//! 2026-12-01): the Transactions page's Export opens a page that asks a
//! bank's questions (which period, which file, how to show the refresh
//! fees, which language) and makes a branded PDF with the Talia logo or a
//! CSV for a spreadsheet, saved where the client chooses.
//!
//! The statement itself is the phone's code ported as it is, so the two
//! apps make the same document from the same vault: `report` (txReport.ts),
//! `period` (statementPeriod.ts), `text` (statementText.ts), `pdf`
//! (statementPdf.ts) and `pdf_kit` (pdfKit.ts). This module feeds it the
//! desktop's own data; `page` is the page.

#[cfg(test)]
mod golden;
pub mod page;
pub mod pdf;
pub mod pdf_kit;
pub mod period;
pub mod report;
pub mod text;

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use liana::{
    descriptors::{LianaDescriptor, PathInfo},
    miniscript::bitcoin::{Network, Txid},
};
use lianad::commands::CoinStatus;

use crate::{
    app::error::Error,
    daemon::{
        model::{HistoryCursor, HistoryTransaction},
        Daemon, DaemonBackend,
    },
    services::connect::client::backend::DEFAULT_LIMIT,
};

pub use page::{Action, Event, StatementPage};
use report::WalletTx;
use text::{strings, Lang};

/// A transaction of the vault as the statement reads it: what the vault's
/// own outputs received, what its own inputs spent, and the fee when the
/// vault paid it (a payment received was paid for by its sender).
pub fn wallet_tx(tx: &HistoryTransaction) -> WalletTx {
    let received: u64 = tx
        .wallet_tx
        .owned_outputs
        .iter()
        .map(|c| c.amount.to_sat())
        .sum();
    let sent: u64 = tx
        .wallet_tx
        .owned_inputs
        .iter()
        .map(|c| c.amount.to_sat())
        .sum();
    let (received, sent) = (received as i64, sent as i64);
    WalletTx {
        txid: tx.txid.to_string(),
        received,
        sent,
        net_amount: received - sent,
        fee: tx.wallet_tx.fee().map(|fee| fee.to_sat() as i64),
        confirmed: tx.height.is_some() || tx.time.is_some(),
        timestamp: tx.time.map(i64::from),
    }
}

/// The signing rule in one short phrase, for the statement's identity block:
/// "2 of 3 keys, 1 recovery path" (the phone's `policyLabel`).
pub fn policy_label(descriptor: &LianaDescriptor, lang: Lang) -> String {
    let s = strings(lang);
    let policy = descriptor.policy();
    let (needed, keys) = match policy.primary_path() {
        PathInfo::Single(_) => (1, 1),
        PathInfo::Multi(needed, keys) => (*needed, keys.len()),
    };
    let base = if keys <= 1 {
        s.single_key.to_string()
    } else {
        s.keys_needed(needed, keys)
    };
    match policy.recovery_paths().len() {
        0 => base,
        recoveries => format!("{base}, {}", s.recovery_paths(recoveries)),
    }
}

/// A vault with a recovery path has a clock, and only there is a send to
/// itself a refresh.
pub fn is_timelocked(descriptor: &LianaDescriptor) -> bool {
    !descriptor.policy().recovery_paths().is_empty()
}

/// The network's name as the statement prints it.
pub fn network_label(network: Network) -> &'static str {
    match network {
        Network::Bitcoin => "Bitcoin",
        Network::Testnet4 => "Testnet4",
        Network::Testnet => "Testnet",
        Network::Signet => "Signet",
        _ => "Regtest",
    }
}

/// A file name that survives every file system: the phone's `slugName`.
pub fn slug_name(label: &str) -> String {
    let mut out = String::new();
    let mut in_run = false;
    for ch in label.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
            out.push(ch.to_ascii_lowercase());
            in_run = false;
        } else if !in_run {
            out.push('-');
            in_run = true;
        }
    }
    if out.is_empty() {
        "vault".to_string()
    } else {
        out
    }
}

/// The vault's whole history, read for a statement.
#[derive(Debug, Clone, Default)]
pub struct History {
    pub txs: Vec<WalletTx>,
    /// The note of each transaction, by txid: the label its row shows on the
    /// Transactions page.
    pub notes: HashMap<String, String>,
    /// What the vault holds, read with the history.
    pub balance: i64,
}

impl History {
    /// A statement is only as complete as the history behind it: every
    /// transaction added up MUST be what the vault holds. When it is not,
    /// the stored history misses something and every balance on the
    /// document would be wrong.
    pub fn has_gap(&self) -> bool {
        self.txs.iter().map(|tx| tx.net_amount).sum::<i64>() != self.balance
    }

    pub fn from_transactions(txs: &[HistoryTransaction], balance: i64) -> Self {
        let mut notes = HashMap::new();
        for tx in txs {
            if let Some(note) = tx.label().value().filter(|n| !n.trim().is_empty()) {
                notes.insert(tx.txid.to_string(), note.to_string());
            }
        }
        Self {
            txs: txs.iter().map(wallet_tx).collect(),
            notes,
            balance,
        }
    }
}

/// Read every transaction of the vault, confirmed and pending, and what it
/// holds, as the Transactions page reads them, page after page.
pub async fn load_history(daemon: Arc<dyn Daemon + Sync + Send>) -> Result<History, Error> {
    // Two hours ahead: a block's time may be that far in the future.
    let end = (chrono::Utc::now() + chrono::Duration::hours(2)).timestamp() as u32;
    let limit = match daemon.backend() {
        DaemonBackend::RemoteBackend => DEFAULT_LIMIT as u64,
        _ => u32::MAX as u64,
    };
    let mut seen: HashSet<Txid> = HashSet::new();
    let mut txs: Vec<HistoryTransaction> = Vec::new();
    let mut cursor: Option<HistoryCursor> = None;
    loop {
        let (before, before_txid) = match cursor {
            Some(cursor) => (cursor.time, Some(cursor.txid)),
            None => (end, None),
        };
        let page = daemon.list_history_page(before, before_txid, limit).await?;
        for tx in page.txs {
            if seen.insert(tx.txid) {
                txs.push(tx);
            }
        }
        match page.next_cursor {
            Some(next) if Some(next) != cursor => cursor = Some(next),
            _ => break,
        }
    }
    for tx in daemon.list_pending_txs().await? {
        if seen.insert(tx.txid) {
            txs.push(tx);
        }
    }
    let balance: u64 = daemon
        .list_coins(&[CoinStatus::Unconfirmed, CoinStatus::Confirmed], &[])
        .await?
        .coins
        .iter()
        .filter(|coin| coin.spend_info.is_none())
        .map(|coin| coin.amount.to_sat())
        .sum();
    Ok(History::from_transactions(&txs, balance as i64))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names_survive_every_file_system() {
        assert_eq!(slug_name("Family Vault"), "family-vault");
        assert_eq!(
            slug_name("Grossmutters Vault für Übergabe"),
            "grossmutters-vault-f-r-bergabe"
        );
        assert_eq!(slug_name("a  /  b"), "a-b");
        assert_eq!(slug_name(""), "vault");
    }

    #[test]
    fn a_history_that_adds_up_to_the_balance_has_no_gap() {
        let tx = |net: i64| WalletTx {
            txid: String::new(),
            received: net.max(0),
            sent: (-net).max(0),
            net_amount: net,
            fee: None,
            confirmed: true,
            timestamp: None,
        };
        let history = History {
            txs: vec![tx(100_000), tx(-20_300)],
            notes: HashMap::new(),
            balance: 79_700,
        };
        assert!(!history.has_gap());
        let missing = History {
            balance: 179_700,
            ..history
        };
        assert!(missing.has_gap());
    }
}
