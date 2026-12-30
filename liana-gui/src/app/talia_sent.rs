//! Talia: what the Sent page says once a transaction is on its way (decided
//! 2026-12-30), as the iPhone app says it.
//!
//! A payment reads "Sent" with what it paid; one that pays the same again
//! with a higher fee "Sped up"; one that takes a payment back "Cancel sent"
//! with the payment it cancels; one that pays nobody else "Refreshed" with
//! what it moved; one through the Rescue Key's layer "Rescue sent". What is
//! not known for sure is left out, and the words fall back to a plain "Sent",
//! which is always true.
//!
//! The link to follow it by is offered when somebody outside the vault was
//! paid, and for a refresh, so its owner sees it confirm; never for a cancel,
//! and only on a network with a public explorer. A refresh session has a
//! transaction per coin, so each coin has its own.

use std::collections::HashSet;

use iced::widget::qr_code;
use liana::{
    descriptors::LianaPolicy,
    miniscript::bitcoin::{bip32::Fingerprint, Address, Amount, Network, ScriptBuf, Txid},
};
use liana_ui::{
    component::{facts, pen_mark, qr},
    motion::Scene,
};

use crate::{
    app::talia_rescue,
    daemon::model::{HistoryTransaction, SpendTx},
    services::explorer,
    t,
};

/// The transactions on their way that a draft takes the place of once it is
/// sent.
#[derive(Debug, Clone, Default)]
pub struct Replaces {
    pub txids: HashSet<Txid>,
    /// The ones that could be read.
    pub transactions: Vec<HistoryTransaction>,
}

/// What a transaction just sent was.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Payment,
    SpedUp,
    Cancelled,
    Refreshed,
    Rescue,
}

impl Kind {
    /// `paid`: whom it pays outside the vault. `replaced`: whom each
    /// transaction it replaces paid, `None` when one could not be read.
    fn of(paid: &[ScriptBuf], replaced: Option<&[Vec<ScriptBuf>]>, rescue: bool) -> Self {
        if rescue {
            return Self::Rescue;
        }
        let same = |other: &[ScriptBuf]| {
            let sorted = |scripts: &[ScriptBuf]| {
                let mut scripts = scripts.to_vec();
                scripts.sort();
                scripts
            };
            sorted(paid) == sorted(other)
        };
        match replaced {
            None => Self::Payment,
            Some([]) if paid.is_empty() => Self::Refreshed,
            Some([one]) if same(one) => Self::SpedUp,
            Some(replaced) if paid.is_empty() && replaced.iter().any(|one| !one.is_empty()) => {
                Self::Cancelled
            }
            Some(_) => Self::Payment,
        }
    }

    pub fn title(self) -> String {
        match self {
            Self::Payment => t!("sent-title"),
            Self::SpedUp => t!("sent-sped-up"),
            Self::Cancelled => t!("sent-cancelled"),
            Self::Refreshed => t!("sent-refreshed"),
            Self::Rescue => t!("sent-rescue"),
        }
    }

    pub fn line(self) -> String {
        match self {
            Self::Payment | Self::SpedUp | Self::Refreshed => t!("sent-on-its-way"),
            Self::Cancelled => t!("sent-cancel-on-its-way"),
            Self::Rescue => t!("sent-rescue-on-its-way"),
        }
    }
}

/// The transaction's page on the public explorer.
pub struct Link {
    pub url: String,
    /// The link as a code a phone scans.
    pub code: Option<qr_code::Data>,
}

impl Link {
    fn to(network: Network, txid: &Txid) -> Option<Self> {
        let url = explorer::tx_url(network, txid)?;
        let code = qr::compact_data(&url);
        Some(Self { url, code })
    }

    /// The link as it is read: its site, and the transaction shortened.
    pub fn lines(&self) -> [String; 2] {
        let shown = self.url.trim_start_matches("https://");
        let (site, txid) = shown.split_at(shown.rfind('/').map_or(0, |slash| slash + 1));
        // A test network's name goes to a line of its own with "tx/".
        let site = match site.matches('/').count() {
            0..=2 => site.to_string(),
            _ => site.replacen('/', "/\n", 1),
        };
        // Shorter than on the receipt: the copy icon stands next to it.
        [site, facts::shorten(txid, 8, 8)]
    }
}

/// The site a link leads to: "mempool.space".
pub fn site_of(url: &str) -> String {
    let shown = url.trim_start_matches("https://");
    shown.split('/').next().unwrap_or(shown).to_string()
}

/// A transaction that was just sent, as its page shows it.
pub struct Sent {
    pub kind: Kind,
    pub txid: Txid,
    /// What it paid, moved or took back; `None` when that is not known.
    pub amount: Option<Amount>,
    pub fee: Option<Amount>,
    /// The addresses it pays outside the vault, `None` for a script that is
    /// no address.
    pub to: Vec<Option<String>>,
    pub link: Option<Link>,
    /// The page's own run, from the moment it was sent.
    pub scene: Scene,
}

impl Sent {
    pub fn new(
        tx: &SpendTx,
        replaces: &Replaces,
        policy: &LianaPolicy,
        rescue: Option<&[Fingerprint]>,
    ) -> Self {
        let txid = tx.psbt.unsigned_tx.compute_txid();
        let ours = tx.change_indexes();
        let paid = outside(&tx.psbt.unsigned_tx.output, &ours);
        let all_read = replaces.transactions.len() == replaces.txids.len();
        let replaced: Option<Vec<_>> = all_read.then(|| {
            replaces
                .transactions
                .iter()
                .map(|tx| outside(&tx.tx.output, &tx.owned_output_indexes()))
                .collect()
        });
        let on_rescue = tx.recovery_timelock().is_some_and(|timelock| {
            rescue.is_some_and(|keys| {
                talia_rescue::rescue_timelocks(policy, keys).contains(&timelock)
            })
        });
        let kind = Kind::of(&paid, replaced.as_deref(), on_rescue);
        let amount = match kind {
            Kind::Cancelled => Some(
                replaces
                    .transactions
                    .iter()
                    .map(|tx| tx.wallet_tx.amount())
                    .sum(),
            ),
            // It replaces something that could not be read: whether it is a
            // cancel is not known, so neither is what it is about.
            Kind::Payment if paid.is_empty() => None,
            _ => Some(tx.moved_amount()),
        };
        let followed = !paid.is_empty() || matches!(kind, Kind::Refreshed | Kind::SpedUp);
        let link = followed.then(|| Link::to(tx.network, &txid)).flatten();
        let to = paid
            .iter()
            .map(|script| {
                Address::from_script(script, tx.network)
                    .ok()
                    .map(|address| address.to_string())
            })
            .collect();
        Self {
            kind,
            txid,
            amount: amount.filter(|amount| *amount > Amount::ZERO),
            fee: tx.wallet_tx.fee(),
            to,
            link,
            scene: Scene::begin(pen_mark::LASTS),
        }
    }
}

/// The end of a refresh session that sent at least one of its transactions.
pub struct SessionSent {
    /// The link, when only one of them went out.
    pub link: Option<Link>,
    /// The page of each one that went out, in their order. Empty on a network
    /// without a public explorer.
    pub urls: Vec<String>,
    /// The page's own run, from the moment the last one was tried.
    pub scene: Scene,
}

impl SessionSent {
    /// `txids`: the ones on their way.
    pub fn new(network: Network, txids: &[Txid]) -> Option<Self> {
        let link = match txids {
            [] => return None,
            [txid] => Link::to(network, txid),
            _ => None,
        };
        Some(Self {
            link,
            urls: txids
                .iter()
                .filter_map(|txid| explorer::tx_url(network, txid))
                .collect(),
            scene: Scene::begin(pen_mark::LASTS),
        })
    }
}

/// The scripts of the outputs that are not the vault's own.
fn outside(outputs: &[liana::miniscript::bitcoin::TxOut], ours: &[usize]) -> Vec<ScriptBuf> {
    outputs
        .iter()
        .enumerate()
        .filter(|(index, _)| !ours.contains(index))
        .map(|(_, output)| output.script_pubkey.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use std::str::FromStr;

    use super::*;

    fn script(byte: u8) -> ScriptBuf {
        ScriptBuf::from_bytes(vec![0x51, byte])
    }

    #[test]
    fn each_kind_is_told_from_whom_it_pays() {
        let (anna, ben) = (script(1), script(2));
        let one = |scripts: &[&ScriptBuf]| -> Vec<ScriptBuf> {
            scripts.iter().map(|script| (*script).clone()).collect()
        };
        let paid = one(&[&anna]);
        // Nothing replaced: a payment, or coins refreshed.
        assert_eq!(Kind::of(&paid, Some(&[]), false), Kind::Payment);
        assert_eq!(Kind::of(&[], Some(&[]), false), Kind::Refreshed);
        // The same people paid again, in any order.
        let two = one(&[&anna, &ben]);
        let turned = one(&[&ben, &anna]);
        assert_eq!(Kind::of(&paid, Some(&[paid.clone()]), false), Kind::SpedUp);
        assert_eq!(Kind::of(&two, Some(&[turned]), false), Kind::SpedUp);
        // A refresh, or a cancel, sped up.
        assert_eq!(Kind::of(&[], Some(&[vec![]]), false), Kind::SpedUp);
        // The coins of a payment come back.
        assert_eq!(Kind::of(&[], Some(&[paid.clone()]), false), Kind::Cancelled);
        assert_eq!(
            Kind::of(&[], Some(&[vec![], paid.clone()]), false),
            Kind::Cancelled
        );
        // Someone else is paid with the same coins: a payment of its own.
        assert_eq!(
            Kind::of(&one(&[&ben]), Some(&[paid.clone()]), false),
            Kind::Payment
        );
        assert_eq!(
            Kind::of(&paid, Some(&[paid.clone(), two]), false),
            Kind::Payment
        );
        // What it replaces could not be read: only what is true is said.
        assert_eq!(Kind::of(&[], None, false), Kind::Payment);
        assert_eq!(Kind::of(&paid, None, false), Kind::Payment);
        // Through the Rescue Key's layer.
        assert_eq!(Kind::of(&paid, Some(&[]), true), Kind::Rescue);
        assert_eq!(Kind::of(&[], Some(&[]), true), Kind::Rescue);
    }

    #[test]
    fn the_link_is_read_in_two_lines() {
        let id = "86be47a5eca8e6b626233ff0260bfbdd8b38bdb67fdedea9d7e57eac1cd35e05";
        let txid = Txid::from_str(id).unwrap();
        let link = Link::to(Network::Bitcoin, &txid).unwrap();
        assert_eq!(link.lines(), ["mempool.space/tx/", "86be47a5…1cd35e05"]);
        assert!(link.code.is_some());
        assert_eq!(link.url, format!("https://mempool.space/tx/{id}"));
        let link = Link::to(Network::Testnet4, &txid).unwrap();
        assert_eq!(link.lines()[0], "mempool.space/\ntestnet4/tx/");
        // A chain on one computer has no page anyone could open.
        assert!(Link::to(Network::Regtest, &txid).is_none());
    }

    #[test]
    fn each_coin_of_a_refresh_has_its_own_link() {
        let id = |end: char| Txid::from_str(&end.to_string().repeat(64)).unwrap();
        let (one, two) = (id('a'), id('b'));
        let sent = |network, txids: &[Txid]| SessionSent::new(network, txids);
        // One: the link with its code, as after a payment.
        let ended = sent(Network::Bitcoin, &[one]).unwrap();
        assert!(ended.link.is_some_and(|link| link.code.is_some()));
        // Several: one each, and no code that would stand for only one.
        let ended = sent(Network::Testnet4, &[one, two]).unwrap();
        assert!(ended.link.is_none());
        let page = "https://mempool.space/testnet4/tx/";
        assert_eq!(ended.urls, [format!("{page}{one}"), format!("{page}{two}")]);
        assert_eq!(site_of(&ended.urls[0]), "mempool.space");
        let ended = sent(Network::Regtest, &[one, two]).unwrap();
        assert!(ended.link.is_none() && ended.urls.is_empty());
        // Nothing went out: nothing to follow, and no page.
        assert!(sent(Network::Bitcoin, &[]).is_none());
    }
}
