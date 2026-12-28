//! Talia: no used address anywhere (decided 2026-12-07). A new vault is
//! segwit: an address shows no key on chain until a coin is spent from it,
//! and paying it again throws that away. So the app never offers, shows to
//! copy, sends to a signing device or pays an address of the vault that has
//! ever received a coin, spent or not. The iPhone app keeps the same rules.
//!
//! "Used" is what the daemon knows: `used_count > 0` in
//! listrevealedaddresses, or any coin of the vault on the address, a spent
//! one too. A remote backend may ignore `exclude_used`, so the pages check
//! `used_count` themselves.
//!
//! Coins says which address each coin sits on, to read and not to copy
//! (decided 2026-12-28).
//!
//! Left as they are: the daemon's RPCs, the label export and the backups
//! (restore data), and the change a replacement, a refresh or a later layer
//! pays again (only one of the conflicting transactions can confirm).
//!
//! What is here: the vault's used addresses for Send (`UsedAddresses`), the
//! one kind of address a signing device is asked to
//! show (`UnusedAddress`), and when a page may show the addresses it loaded
//! (`vault_checked`, `ListGate`).

use std::collections::HashSet;
use std::str::FromStr;
use std::sync::Arc;

use liana::miniscript::bitcoin::{bip32::ChildNumber, Address, ScriptBuf};
use liana_ui::component::form;
use lianad::commands::CoinStatus;

use crate::{
    app::{cache::Cache, error::Error},
    backup,
    daemon::{
        model::{Coin, HistoryTransaction},
        Daemon, DaemonBackend,
    },
};

/// Every status a coin can have: a spent coin used its address too.
const EVERY_STATUS: [CoinStatus; 4] = [
    CoinStatus::Unconfirmed,
    CoinStatus::Confirmed,
    CoinStatus::Spending,
    CoinStatus::Spent,
];

/// The statuses Liana Connect lists: every coin but the spent ones.
const UNSPENT_STATUSES: [CoinStatus; 3] = [
    CoinStatus::Unconfirmed,
    CoinStatus::Confirmed,
    CoinStatus::Spending,
];

/// The addresses of the vault that have received a coin. Kept by their
/// script, so any spelling of an address (a bech32 one in capitals) is
/// found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UsedAddresses {
    scripts: HashSet<ScriptBuf>,
}

impl UsedAddresses {
    pub fn from_coins<'a>(coins: impl IntoIterator<Item = &'a Coin>) -> Self {
        let mut used = Self::default();
        used.add_coins(coins);
        used
    }

    /// The addresses of these coins are used too.
    pub fn add_coins<'a>(&mut self, coins: impl IntoIterator<Item = &'a Coin>) {
        self.scripts
            .extend(coins.into_iter().map(|coin| coin.address.script_pubkey()));
    }

    /// The addresses of the vault this transaction paid, or took a coin
    /// from, are used too. The other side's addresses are not the vault's.
    pub fn add_transaction(&mut self, tx: &HistoryTransaction) {
        self.add_coins(tx.coins.values());
        self.scripts.extend(
            tx.owned_outputs
                .keys()
                .filter_map(|index| tx.tx.output.get(*index))
                .map(|output| output.script_pubkey.clone()),
        );
    }

    pub fn contains(&self, address: &Address) -> bool {
        self.scripts.contains(&address.script_pubkey())
    }

    /// Whether this text is a used address of the vault: an address as Send
    /// holds it, bare. Text that is no address is not.
    pub fn contains_text(&self, address: &str) -> bool {
        Address::from_str(address.trim())
            .map(|address| self.contains(&address.assume_checked()))
            .unwrap_or(false)
    }

    /// The used addresses `other` knows are used here too.
    pub fn extend(&mut self, other: &UsedAddresses) {
        self.scripts.extend(other.scripts.iter().cloned());
    }

    /// A field holding a used address of the vault is refused, the reason
    /// under it. Whether it was.
    pub fn refuse(&self, field: &mut form::Value<String>) -> bool {
        let used = self.contains_text(&field.value);
        if used {
            field.valid = false;
            field.warning = Some(crate::t!("talia-address-used"));
        }
        used
    }
}

/// Every used address of the vault, read from its coins of every status.
/// Liana Connect refuses to list the spent ones (422, seen 2026-12-26), so
/// there they come from the vault's transactions.
pub async fn load(daemon: Arc<dyn Daemon + Sync + Send>) -> Result<UsedAddresses, Error> {
    if !daemon.backend().is_remote() {
        let coins = daemon.list_coins(&EVERY_STATUS, &[]).await?.coins;
        return Ok(UsedAddresses::from_coins(&coins));
    }
    let coins = daemon.list_coins(&UNSPENT_STATUSES, &[]).await?.coins;
    let mut used = UsedAddresses::from_coins(&coins);
    for tx in backup::get_transactions(&daemon).await? {
        used.add_transaction(&tx);
    }
    Ok(used)
}

/// Whether the vault knows every coin it has received: synced, its node
/// reachable, no rescan under way. Until then an address the daemon calls
/// unused may have been paid already.
pub fn vault_checked(cache: &Cache, backend: DaemonBackend) -> bool {
    cache.node_unreachable().is_none()
        && cache.rescan_progress().is_none()
        && cache.sync_status(backend).is_synced()
}

/// An address of the vault no coin has paid: the only kind a signing device
/// is asked to show, by cable or by QR code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnusedAddress {
    address: Address,
    index: ChildNumber,
}

impl UnusedAddress {
    /// None when the daemon counted a coin on the address (`used_count`) or
    /// one of the vault's coins in the cache is on it.
    pub fn check(
        address: Address,
        index: ChildNumber,
        used_count: u32,
        coins: &[Coin],
    ) -> Option<Self> {
        (used_count == 0 && !coins.iter().any(|coin| coin.address == address))
            .then_some(Self { address, index })
    }

    pub fn address(&self) -> &Address {
        &self.address
    }

    pub fn index(&self) -> ChildNumber {
        self.index
    }
}

/// Whether a page may show the addresses it loaded: only a list asked for
/// while the vault was checked (`vault_checked`), and only while it still
/// is. Every request has a number; only the answer to the last one is
/// taken, and one asked for before the vault was last checked is not shown.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ListGate {
    asked: u64,
    /// Requests up to this number were asked before the vault was checked.
    stale_up_to: u64,
    checked: bool,
    showable: bool,
}

impl ListGate {
    /// A new request: its number travels with the answer.
    pub fn ask(&mut self) -> u64 {
        self.asked += 1;
        self.asked
    }

    /// The cache changed; `checked` is `vault_checked` now. A vault that is
    /// not checked, or was not until now, needs its list asked for again.
    pub fn cache_updated(&mut self, checked: bool) {
        if !checked || !self.checked {
            self.showable = false;
            self.stale_up_to = self.asked;
        }
        self.checked = checked;
    }

    /// The answer to request `number` arrived, the vault `checked` now.
    /// Whether it answers the last request: only then is it taken.
    pub fn answered(&mut self, number: u64, checked: bool) -> bool {
        if number != self.asked {
            return false;
        }
        self.checked = checked;
        self.showable = checked && number > self.stale_up_to;
        true
    }

    /// Request `number` failed. Whether it was the last one: then nothing
    /// is shown until a request succeeds.
    pub fn failed(&mut self, number: u64) -> bool {
        if number != self.asked {
            return false;
        }
        self.showable = false;
        true
    }

    pub fn showable(&self) -> bool {
        self.showable
    }

    /// The page opened again: nothing is shown until its list is asked
    /// again, and the count goes on, so a late answer to an earlier request
    /// is never taken for a new one.
    pub fn reopened(&self) -> Self {
        Self {
            stale_up_to: self.asked,
            showable: false,
            ..*self
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::mock_connect::{MockConnect, Pays};
    use liana::miniscript::bitcoin::{hashes::Hash, Network, OutPoint, WPubkeyHash};
    use serde_json::json;

    const DESC: &str = "wsh(or_d(multi(2,[ffd63c8d/48'/1'/0'/2']tpubDExA3EC3iAsPxPhFn4j6gMiVup6V2eH3qKyk69RcTc9TTNRfFYVPad8bJD5FCHVQxyBT4izKsvr7Btd2R4xmQ1hZkvsqGBaeE82J71uTK4N/<0;1>/*,[de6eb005/48'/1'/0'/2']tpubDFGuYfS2JwiUSEXiQuNGdT3R7WTDhbaE6jbUhgYSSdhmfQcSx7ZntMPPv7nrkvAqjpj3jX9wbhSGMeKVao4qAzhbNyBi7iQmv5xxQk6H6jz/<0;1>/*),and_v(v:pkh([ffd63c8d/48'/1'/0'/2']tpubDExA3EC3iAsPxPhFn4j6gMiVup6V2eH3qKyk69RcTc9TTNRfFYVPad8bJD5FCHVQxyBT4izKsvr7Btd2R4xmQ1hZkvsqGBaeE82J71uTK4N/<2;3>/*),older(3))))#p9ax3xxp";

    fn made_up(byte: u8) -> Address {
        let script = ScriptBuf::new_p2wpkh(&WPubkeyHash::from_byte_array([byte; 20]));
        Address::from_script(&script, Network::Bitcoin).unwrap()
    }

    fn coin(address: &Address, spent: bool) -> Coin {
        let mut coin = json!({
            "amount": 10_000,
            "outpoint": format!("{:064x}:0", 0xc0ffee),
            "address": address.to_string(),
            "block_height": 100,
            "derivation_index": 1,
            "is_immature": false,
            "is_change": false,
            "is_from_self": false,
        });
        if spent {
            coin["spend_info"] = json!({ "txid": format!("{:064x}", 0xdead), "height": 101 });
        }
        serde_json::from_value(coin).unwrap()
    }

    #[test]
    fn a_spent_coin_used_its_address_too() {
        let (spent, held, fresh) = (made_up(1), made_up(2), made_up(3));
        let used = UsedAddresses::from_coins(&[coin(&spent, true), coin(&held, false)]);
        assert!(used.contains(&spent));
        assert!(used.contains(&held));
        assert!(!used.contains(&fresh));
        // Any spelling of the address, as pasted.
        assert!(used.contains_text(&spent.to_string().to_uppercase()));
        assert!(used.contains_text(&format!(" {held} ")));
        assert!(!used.contains_text(&fresh.to_string()));
        assert!(!used.contains_text("not an address"));
    }

    /// A Liana Connect vault: the server refuses to list spent coins, and
    /// the addresses they were on are still known, however old.
    #[tokio::test]
    async fn a_connect_vault_knows_the_addresses_of_its_spent_coins() {
        let (spent, change, held, pending) = (made_up(1), made_up(2), made_up(3), made_up(4));
        let (shop, fresh) = (made_up(5), made_up(6));
        let mut server = MockConnect::default()
            .coin("confirmed", &held, OutPoint::null())
            .coin("unconfirmed", &pending, OutPoint::null())
            // The oldest transactions: two pages of twenty come before them.
            .transaction(1_000, &[(Pays::Deposit, &spent)])
            .transaction(1_001, &[(Pays::External, &shop), (Pays::Change, &change)]);
        for time in 2_000..2_040 {
            server = server.transaction(time, &[(Pays::Deposit, &held)]);
        }
        let (daemon, _) = server.open(DESC, Network::Bitcoin).await;

        let refused = daemon.list_coins(&EVERY_STATUS, &[]).await.unwrap_err();
        assert!(refused.to_string().contains("'spent'"), "{}", refused);

        let used = load(daemon).await.unwrap();
        for address in [&spent, &change, &held, &pending] {
            assert!(used.contains(address), "{}", address);
        }
        // Somebody else's address is not the vault's, and stays payable.
        assert!(!used.contains(&shop));
        assert!(!used.contains(&fresh));
    }

    /// Without the vault's transactions nothing is known: an error, never a
    /// list with addresses missing.
    #[tokio::test]
    async fn a_connect_vault_without_its_transactions_has_no_list() {
        let mut server = MockConnect::default().coin("confirmed", &made_up(1), OutPoint::null());
        server.no_transactions = true;
        let (daemon, _) = server.open(DESC, Network::Bitcoin).await;
        assert!(load(daemon).await.is_err());
    }

    #[test]
    fn a_field_with_a_used_address_is_refused_with_the_reason() {
        let (spent, fresh) = (made_up(1), made_up(2));
        let mut used = UsedAddresses::default();
        used.extend(&UsedAddresses::from_coins(&[coin(&spent, true)]));
        let mut field = form::Value {
            value: spent.to_string(),
            warning: None,
            valid: true,
        };
        assert!(used.refuse(&mut field));
        assert!(!field.valid);
        assert_eq!(field.warning, Some(crate::t!("talia-address-used")));
        let mut field = form::Value {
            value: fresh.to_string(),
            warning: None,
            valid: true,
        };
        assert!(!used.refuse(&mut field));
        assert!(field.valid);
        assert_eq!(field.warning, None);
    }

    #[test]
    fn a_device_is_asked_to_show_an_unused_address_only() {
        let (paid, fresh) = (made_up(1), made_up(2));
        let index = ChildNumber::from(4);
        let coins = [coin(&paid, true)];
        assert!(UnusedAddress::check(paid.clone(), index, 0, &coins).is_none());
        assert!(UnusedAddress::check(fresh.clone(), index, 1, &coins).is_none());
        let unused = UnusedAddress::check(fresh.clone(), index, 0, &coins).unwrap();
        assert_eq!(unused.address(), &fresh);
        assert_eq!(unused.index(), index);
    }

    #[test]
    fn a_list_is_shown_only_once_asked_for_while_the_vault_is_checked() {
        let mut gate = ListGate::default();
        // The page opens while the vault catches up: its list is not shown.
        let first = gate.ask();
        assert!(gate.answered(first, false));
        assert!(!gate.showable());
        // The vault is checked now; the list asked for before is not shown,
        // even if its answer comes after.
        let late = gate.ask();
        gate.cache_updated(true);
        assert!(gate.answered(late, true));
        assert!(!gate.showable());
        let fresh = gate.ask();
        assert!(gate.answered(fresh, true));
        assert!(gate.showable());
        // While the vault stays checked, the list stays shown between
        // requests.
        gate.cache_updated(true);
        assert!(gate.showable());
        // An answer to any but the last request is dropped.
        let older = gate.ask();
        let newer = gate.ask();
        assert!(!gate.answered(older, true));
        assert!(gate.answered(newer, true));
        // A rescan, a node gone or a sync: nothing is shown.
        gate.cache_updated(false);
        assert!(!gate.showable());
        // A failed request shows nothing until one succeeds.
        gate.cache_updated(true);
        let failing = gate.ask();
        assert!(gate.failed(failing));
        assert!(!gate.showable());
        let again = gate.ask();
        assert!(!gate.failed(failing));
        assert!(gate.answered(again, true));
        assert!(gate.showable());
        // The page opened again: nothing until it asks, and an answer to a
        // request of before is not taken.
        let before = gate.ask();
        let mut reopened = gate.reopened();
        assert!(!reopened.showable());
        let after = reopened.ask();
        assert!(after > before);
        assert!(!reopened.answered(before, true));
        assert!(reopened.answered(after, true));
        assert!(reopened.showable());
    }
}
