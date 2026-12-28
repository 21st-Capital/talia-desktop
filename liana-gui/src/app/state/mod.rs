mod coins;
pub mod export;
pub mod key_pick;
mod label;
mod psbt;
mod psbts;
mod receive;
pub mod rename_key;
pub mod settings;
mod spend;
mod transactions;

#[cfg(test)]
mod home_history_tests;

/// Talia: the sign window and the address window, for the device
/// simulators' test benches only (decided 2026-12-01). They drive them as
/// the app does, with their own device poll.
#[cfg(feature = "device-sim")]
pub mod sim {
    pub use super::psbt::{Modal, SignModal};
    pub use super::receive::VerifyAddressModal;
}

use std::collections::HashSet;
use std::convert::TryInto;
use std::future::Future;
use std::hash::Hash;
use std::sync::Arc;
use std::time::{Duration, Instant};

use iced::{Subscription, Task};
use liana::miniscript::bitcoin::{Amount, OutPoint, Txid};
use liana_ui::{component::panels::home::WalletOrigin, widget::*};
use lianad::commands::CoinStatus;

use super::{
    cache::Cache,
    error::Error,
    menu::Menu,
    message::Message,
    view,
    wallet::{SyncStatus, Wallet},
};

pub const HISTORY_EVENT_PAGE_SIZE: u64 = 20;
const HOME_RELOAD_MAX_TTL: Duration = Duration::from_secs(10);
const HOME_RELOAD_MIN_TTL: Duration = Duration::from_secs(3);

use crate::daemon::model::{coin_is_owned, LabelsLoader};
use crate::daemon::{
    model::{remaining_sequence, Coin, HistoryCursor, HistoryTransaction, Payment, PaymentsPage},
    Daemon,
};
use crate::utils::now;
pub use coins::CoinsPanel;
use label::LabelsEdited;
// Talia: Refresh Coins signs with the same two calls, and merges what a
// device signed as a draft's page does (app/talia_refresh).
pub(crate) use psbt::{merge_signatures, sign_psbt, sign_psbt_with_hot_signer};
pub use psbts::PsbtsPanel;
pub use receive::ReceivePanel;
pub use settings::{LianaSettingsUI, SettingsState};
pub use spend::{CreateSpendPanel, FeeMode, Recipient};
pub use transactions::TransactionsPanel;

pub trait State {
    fn view<'a>(&'a self, cache: &'a Cache) -> Element<'a, view::Message>;
    fn update(
        &mut self,
        _daemon: Arc<dyn Daemon + Sync + Send>,
        _cache: &Cache,
        _message: Message,
    ) -> Task<Message> {
        Task::none()
    }
    fn subscription(&self) -> Subscription<Message> {
        Subscription::none()
    }
    fn interrupt(&mut self) {}
    /// Talia: which of its pages the panel shows, for a panel with more
    /// than one (its list, and the page of one entry). The app lets a page
    /// arrive softly when this changes (`liana_ui::motion`, decided
    /// 2026-12-01). It decides nothing else.
    fn page_key(&self) -> usize {
        0
    }
    fn reload(
        &mut self,
        _daemon: Arc<dyn Daemon + Sync + Send>,
        _wallet: Arc<Wallet>,
    ) -> Task<Message> {
        Task::none()
    }
}

/// redirect to another state with a message menu
pub fn redirect(menu: Menu) -> Task<Message> {
    Task::perform(async { menu }, |menu| {
        Message::View(view::Message::Menu(menu))
    })
}

/// Returns fiat converter if the wallet setting is enabled and the cached price matches the setting.
pub fn fiat_converter_for_wallet(
    wallet: &Wallet,
    cache: &Cache,
) -> Option<view::FiatAmountConverter> {
    cache
        .fiat_price
        .as_ref()
        .filter(|p| wallet.fiat_price_is_relevant(p))
        .and_then(|p| p.try_into().ok())
}

/// Returns the confirmed and unconfirmed balances from `coins`, as well
/// as:
/// - the `OutPoint`s of those coins, if any, for which the current
///   `tip_height` is within 10% of the `timelock` expiring.
/// - the smallest number of blocks until the expiry of `timelock` among
///   all confirmed coins, if any.
///
/// The confirmed balance includes the values of any unconfirmed coins
/// from self.
fn coins_summary(
    coins: &[Coin],
    tip_height: u32,
    timelock: u16,
) -> (Amount, Amount, Vec<OutPoint>, Option<u32>) {
    let mut balance = Amount::from_sat(0);
    let mut unconfirmed_balance = Amount::from_sat(0);
    let mut expiring_coins = Vec::new();
    let mut remaining_seq = None;
    for coin in coins {
        if coin.spend_info.is_none() {
            // Include unconfirmed coins from self in confirmed balance.
            if coin_is_owned(coin) {
                balance += coin.amount;
                // Only consider confirmed coins for remaining seq
                // (they would not be considered as expiring so we can also skip that part)
                if coin.block_height.is_none() {
                    continue;
                }
                let seq = remaining_sequence(coin, tip_height, timelock);
                // Warn user for coins that are expiring in less than 10 percent of
                // the timelock.
                if seq <= timelock as u32 * 10 / 100 {
                    expiring_coins.push(coin.outpoint);
                }
                if let Some(last) = &mut remaining_seq {
                    if seq < *last {
                        *last = seq
                    }
                } else {
                    remaining_seq = Some(seq);
                }
            } else {
                unconfirmed_balance += coin.amount;
            }
        }
    }
    (balance, unconfirmed_balance, expiring_coins, remaining_seq)
}

#[derive(Default)]
pub struct Payments {
    list: Vec<Payment>,
    is_last_page: bool,
    next_cursor: Option<HistoryCursor>,
    loaded_page_count: usize,
    /// Talia: the confirmed rows "See more" has opened so far, which a
    /// reload reads again (decided 2026-12-11). Coming back to the top of the
    /// page reloads it, and that folded the history back to its first page.
    rows_opened: usize,
}

impl Payments {
    /// The rows a reload reads: a first page, or all that "See more" opened.
    fn rows_wanted(&self) -> usize {
        self.rows_opened.max(HISTORY_EVENT_PAGE_SIZE as usize)
    }
}

/// The confirmed payments of `payments` the Vault page lists.
fn listed_rows(payments: &[Payment]) -> usize {
    payments
        .iter()
        .filter(|payment| payment.time.is_some() && view::home::is_listed(payment))
        .count()
}

/// Adds a page to the rows read before it. A page may start with the rows of
/// the block the page before ended on (see `Daemon::list_history_page`):
/// they are not added twice.
fn extend_rows<T, K: Eq + Hash>(list: &mut Vec<T>, page: Vec<T>, key: impl Fn(&T) -> K) {
    let known: HashSet<K> = list.iter().map(&key).collect();
    list.extend(page.into_iter().filter(|row| !known.contains(&key(row))));
}

/// Talia: reads the confirmed history from `before` on, a page of
/// transactions at a time, until it is `enough` or ends (decided 2026-12-11).
async fn read_rows<T, K, F, Fut, E>(
    mut read_page: F,
    before: u32,
    before_txid: Option<Txid>,
    key: impl Fn(&T) -> K,
    enough: impl Fn(&[T]) -> bool,
) -> Result<(Vec<T>, Option<HistoryCursor>), E>
where
    K: Eq + Hash,
    F: FnMut(u32, Option<Txid>) -> Fut,
    Fut: Future<Output = Result<(Vec<T>, Option<HistoryCursor>), E>>,
{
    let mut rows = Vec::new();
    let mut read_from: Option<HistoryCursor> = None;
    let (mut before, mut before_txid) = (before, before_txid);
    loop {
        let (page, next_cursor) = read_page(before, before_txid).await?;
        extend_rows(&mut rows, page, &key);
        match next_cursor {
            // A page that ends where it started would be read forever.
            Some(next) if !enough(&rows) && read_from != Some(next) => {
                read_from = Some(next);
                (before, before_txid) = (next.time, Some(next.txid));
            }
            next_cursor => return Ok((rows, next_cursor)),
        }
    }
}

/// Talia: a page of the Vault's history, counted in the rows the page lists
/// (decided 2026-12-11). A transfer to oneself, a refresh for one, is not
/// listed, so a page of transactions may hold one row, or none: the history
/// then stopped at "See more" above an empty window.
async fn read_listed_payments<F, Fut, E>(
    mut read_page: F,
    before: u32,
    before_txid: Option<Txid>,
    rows: usize,
) -> Result<PaymentsPage, E>
where
    F: FnMut(u32, Option<Txid>) -> Fut,
    Fut: Future<Output = Result<PaymentsPage, E>>,
{
    let (payments, next_cursor) = read_rows(
        |before, before_txid| {
            let page = read_page(before, before_txid);
            async move { page.await.map(|page| (page.payments, page.next_cursor)) }
        },
        before,
        before_txid,
        |payment| payment.outpoint,
        |payments| listed_rows(payments) >= rows,
    )
    .await?;
    Ok(PaymentsPage {
        payments,
        next_cursor,
    })
}

pub struct Home {
    sync_status: SyncStatus,
    last_reload: Instant,

    wallet: Arc<Wallet>,
    balance: Amount,
    unconfirmed_balance: Amount,
    remaining_sequence: Option<u32>,
    expiring_coins: Vec<OutPoint>,
    payments: Payments,
    processing: bool,
    selected_event: Option<(HistoryTransaction, usize)>,
    labels_edited: LabelsEdited,

    warning: Option<Error>,
    rescan_warning: Option<WalletOrigin>,
}

impl Home {
    /// Talia: the prices of the days of the listed payments, looked up in
    /// the background (decided 2026-11-30).
    fn fetch_prices(&self, cache: &Cache) -> Task<Message> {
        view::fiat::fetch_prices(
            fiat_converter_for_wallet(&self.wallet, cache).as_ref(),
            &cache.datadir_path,
            self.payments.list.iter().filter_map(|payment| payment.time),
        )
    }

    pub fn new(
        wallet: Arc<Wallet>,
        coins: &[Coin],
        sync_status: SyncStatus,
        tip_height: i32,
        rescan_warning: Option<WalletOrigin>,
    ) -> Self {
        let (balance, unconfirmed_balance, expiring_coins, remaining_seq) = coins_summary(
            coins,
            tip_height as u32,
            wallet.main_descriptor.first_timelock_value(),
        );

        Self {
            wallet,
            sync_status,
            balance,
            unconfirmed_balance,
            remaining_sequence: remaining_seq,
            expiring_coins,
            selected_event: None,
            payments: Payments::default(),
            labels_edited: LabelsEdited::default(),
            warning: None,
            processing: false,
            rescan_warning,
            last_reload: Instant::now(),
        }
    }
}

impl State for Home {
    fn page_key(&self) -> usize {
        usize::from(self.selected_event.is_some())
    }

    fn view<'a>(&'a self, cache: &'a Cache) -> Element<'a, view::Message> {
        let converter = fiat_converter_for_wallet(&self.wallet, cache);
        if let Some((tx, output_index)) = &self.selected_event {
            view::home::payment_details_view(
                cache,
                tx,
                *output_index,
                self.labels_edited.cache(),
                self.warning.as_ref(),
                converter,
            )
        } else {
            view::dashboard(
                &Menu::Home,
                cache,
                None,
                view::home::home_view(
                    // The vault's own name; a vault never named reads "Vault".
                    self.wallet
                        .alias
                        .clone()
                        .filter(|alias| !alias.trim().is_empty())
                        .unwrap_or_else(|| Menu::Home.title()),
                    &self.balance,
                    &self.unconfirmed_balance,
                    &self.remaining_sequence,
                    converter,
                    &self.expiring_coins,
                    crate::app::talia_rescue::opening_layer(
                        &self.wallet.main_descriptor.policy(),
                        crate::app::talia_rescue::rescue_keys().as_deref(),
                    ),
                    &self.payments.list,
                    self.payments.is_last_page,
                    self.processing,
                    &self.sync_status,
                    self.rescan_warning,
                ),
            )
        }
    }

    fn update(
        &mut self,
        daemon: Arc<dyn Daemon + Sync + Send>,
        cache: &Cache,
        message: Message,
    ) -> Task<Message> {
        match message {
            Message::Tick => {
                // we reload the page only when the user is not exploring the history
                // looking at a selected event
                // or when the last reload was less than the defined TTL.
                if self.payments.loaded_page_count == 1
                    && self.selected_event.is_none()
                    && Instant::now() > self.last_reload + HOME_RELOAD_MAX_TTL
                {
                    return self.reload(daemon, self.wallet.clone());
                }
            }
            Message::Coins(res) => match res {
                Err(e) => self.warning = Some(e),
                Ok(coins) => {
                    self.warning = None;
                    (
                        self.balance,
                        self.unconfirmed_balance,
                        self.expiring_coins,
                        self.remaining_sequence,
                    ) = coins_summary(
                        &coins,
                        cache.blockheight() as u32,
                        self.wallet.main_descriptor.first_timelock_value(),
                    );
                }
            },
            Message::Payments(res) => match res {
                Err(e) => self.warning = Some(e),
                Ok(page) => {
                    self.warning = None;
                    self.payments.list = page.payments;
                    self.payments.loaded_page_count = 1;
                    self.payments.next_cursor = page.next_cursor;
                    self.payments.is_last_page = page.next_cursor.is_none();
                    return self.fetch_prices(cache);
                }
            },
            Message::PaymentsExtension(res) => match res {
                Err(e) => self.warning = Some(e),
                Ok(page) => {
                    self.processing = false;
                    self.warning = None;
                    self.payments.loaded_page_count += 1;
                    self.payments.next_cursor = page.next_cursor;
                    self.payments.is_last_page = page.next_cursor.is_none();
                    extend_rows(&mut self.payments.list, page.payments, |payment| {
                        payment.outpoint
                    });
                    self.payments.rows_opened = listed_rows(&self.payments.list);
                    return self.fetch_prices(cache);
                }
            },
            Message::UpdatePanelCache(is_current) => {
                let wallet_was_syncing = !self.sync_status.is_synced();
                self.sync_status = cache.sync_status(daemon.backend());
                // If this is the current panel, reload it if wallet is no longer syncing.
                if is_current && wallet_was_syncing && self.sync_status.is_synced() {
                    return self.reload(daemon, self.wallet.clone());
                }
            }
            Message::Payment(res) => match res {
                Ok(event) => {
                    self.selected_event = Some(event);
                }
                Err(e) => {
                    self.warning = Some(e);
                }
            },
            Message::View(view::Message::HideRescanWarning) => {
                self.rescan_warning = None;
            }
            Message::View(view::Message::SelectPayment(outpoint)) => {
                return Task::perform(
                    async move {
                        let tx = daemon.get_history_txs(&[outpoint.txid]).await?.remove(0);
                        Ok((tx, outpoint.vout as usize))
                    },
                    Message::Payment,
                );
            }
            Message::View(view::Message::Label(_, _)) | Message::LabelsUpdated(_) => {
                match self.labels_edited.update(
                    daemon,
                    message,
                    self.payments
                        .list
                        .iter_mut()
                        .map(|tx| tx as &mut dyn LabelsLoader)
                        .chain(
                            self.selected_event
                                .iter_mut()
                                .map(|(tx, _)| tx as &mut dyn LabelsLoader),
                        ),
                ) {
                    Ok(cmd) => {
                        return cmd;
                    }
                    Err(e) => {
                        self.warning = Some(e);
                    }
                };
            }
            Message::View(view::Message::Reload) => {
                return self.reload(daemon, self.wallet.clone());
            }
            Message::View(view::Message::Close) => {
                self.selected_event = None;
            }
            Message::View(view::Message::Scroll(offset)) => {
                if offset == 0.0
                    && (self.payments.loaded_page_count > 1
                        || Instant::now() > self.last_reload + HOME_RELOAD_MIN_TTL)
                {
                    return self.reload(daemon, self.wallet.clone());
                }
            }
            Message::View(view::Message::Next) => {
                if let Some(cursor) = self.payments.next_cursor {
                    let daemon = daemon.clone();
                    self.processing = true;
                    return Task::perform(
                        async move {
                            let page = read_listed_payments(
                                |before, before_txid| {
                                    daemon.list_confirmed_payments_page(
                                        before,
                                        before_txid,
                                        HISTORY_EVENT_PAGE_SIZE,
                                    )
                                },
                                cursor.time,
                                Some(cursor.txid),
                                HISTORY_EVENT_PAGE_SIZE as usize,
                            )
                            .await?;
                            Ok(page)
                        },
                        Message::PaymentsExtension,
                    );
                }
            }
            _ => {}
        };
        Task::none()
    }

    fn reload(
        &mut self,
        daemon: Arc<dyn Daemon + Sync + Send>,
        wallet: Arc<Wallet>,
    ) -> Task<Message> {
        // If the wallet is syncing, we expect it to finish soon and so better to wait for
        // updated data before reloading. Besides, if the wallet is syncing, the DB may be
        // locked if the poller is running and we wouldn't be able to reload data until
        // syncing completes anyway.
        if self.sync_status.wallet_is_syncing() {
            return Task::none();
        }
        self.selected_event = None;
        self.wallet = wallet;
        self.payments.loaded_page_count = 0;
        let rows = self.payments.rows_wanted();
        let daemon2 = daemon.clone();
        let now: u32 = now().as_secs().try_into().unwrap();
        self.last_reload = Instant::now();
        Task::batch(vec![
            Task::perform(
                async move {
                    let page = read_listed_payments(
                        |before, before_txid| {
                            daemon.list_confirmed_payments_page(
                                before,
                                before_txid,
                                HISTORY_EVENT_PAGE_SIZE,
                            )
                        },
                        now,
                        None,
                        rows,
                    )
                    .await?;

                    let mut payments = daemon.list_pending_payments().await?;
                    payments.extend(page.payments);
                    Ok(PaymentsPage {
                        payments,
                        next_cursor: page.next_cursor,
                    })
                },
                Message::Payments,
            ),
            Task::perform(
                async move {
                    daemon2
                        .list_coins(&[CoinStatus::Unconfirmed, CoinStatus::Confirmed], &[])
                        .await
                        .map(|res| res.coins)
                        .map_err(|e| e.into())
                },
                Message::Coins,
            ),
        ])
    }
}

impl From<Home> for Box<dyn State> {
    fn from(s: Home) -> Box<dyn State> {
        Box::new(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::daemon::model::Coin;
    use liana::{label::Label, miniscript::bitcoin};
    use lianad::commands::LCSpendInfo;
    use std::str::FromStr;
    #[tokio::test]
    async fn test_coins_summary() {
        // Will use the same address for all coins.
        let dummy_address =
            bitcoin::Address::from_str("bc1qvrl2849aggm6qry9ea7xqp2kk39j8vaa8r3cwg")
                .unwrap()
                .assume_checked();
        // Will use the same txid for all outpoints and spend info.
        let dummy_txid = bitcoin::Txid::from_str(
            "f7bd1b2a995b689d326e51eb742eb1088c4a8f110d9cb56128fd553acc9f88e5",
        )
        .unwrap();

        let tip_height = 800_000;
        let timelock = 10_000;
        let mut coins = Vec::new();
        // Without coins, all values are 0 / empty / None:
        assert_eq!(
            coins_summary(&coins, tip_height, timelock),
            (Amount::from_sat(0), Amount::from_sat(0), Vec::new(), None)
        );
        // Add a spending coin.
        coins.push(Coin {
            outpoint: OutPoint::new(dummy_txid, 0),
            amount: Amount::from_sat(100),
            address: dummy_address.clone(),
            derivation_index: bitcoin::bip32::ChildNumber::Normal { index: 0 },
            block_height: Some(1),
            is_immature: false,
            is_change: false,
            is_from_self: false,
            default_label: Label::None,
            spend_info: Some(LCSpendInfo {
                txid: dummy_txid,
                height: None,
            }),
        });
        // Spending coin is ignored.
        assert_eq!(
            coins_summary(&coins, tip_height, timelock),
            (Amount::from_sat(0), Amount::from_sat(0), Vec::new(), None)
        );
        // Add unconfirmed change coin not from self.
        coins.push(Coin {
            outpoint: OutPoint::new(dummy_txid, 1),
            amount: Amount::from_sat(109),
            address: dummy_address.clone(),
            derivation_index: bitcoin::bip32::ChildNumber::Normal { index: 1 },
            block_height: None,
            is_immature: false,
            is_change: true,
            is_from_self: false,
            default_label: Label::None,
            spend_info: None,
        });
        // Included in unconfirmed balance. Other values remain the same.
        assert_eq!(
            coins_summary(&coins, tip_height, timelock),
            (Amount::from_sat(0), Amount::from_sat(109), Vec::new(), None)
        );
        // Add unconfirmed coin from self.
        coins.push(Coin {
            outpoint: OutPoint::new(dummy_txid, 2),
            amount: Amount::from_sat(111),
            address: dummy_address.clone(),
            derivation_index: bitcoin::bip32::ChildNumber::Normal { index: 2 },
            block_height: None,
            is_immature: false,
            is_change: false,
            is_from_self: true,
            default_label: Label::None,
            spend_info: None,
        });
        // Included in confirmed balance. Other values remain the same.
        assert_eq!(
            coins_summary(&coins, tip_height, timelock),
            (
                Amount::from_sat(111),
                Amount::from_sat(109),
                Vec::new(),
                None
            )
        );
        // Add a confirmed coin 1 more than 10% from expiry:
        coins.push(Coin {
            outpoint: OutPoint::new(dummy_txid, 3),
            amount: Amount::from_sat(101),
            address: dummy_address.clone(),
            derivation_index: bitcoin::bip32::ChildNumber::Normal { index: 3 },
            block_height: Some(791_001), // 791_001 + timelock - tip_height = 1_001 > 1_000 = (timelock / 10)
            is_immature: false,
            is_change: false,
            is_from_self: false,
            default_label: Label::None,
            spend_info: None,
        });
        // Coin is added to confirmed balance. Not expiring, but remaining seq is set.
        assert_eq!(
            coins_summary(&coins, tip_height, timelock),
            (
                Amount::from_sat(212),
                Amount::from_sat(109),
                Vec::new(),
                Some(1_001)
            )
        );
        // Now decrease the last coin's confirmation height by 1 so that
        // it is within 10% of expiry:
        coins.last_mut().unwrap().block_height = Some(791_000);
        // Its outpoint has been added to expiring coins and remaining seq is lower.
        assert_eq!(
            coins_summary(&coins, tip_height, timelock),
            (
                Amount::from_sat(212),
                Amount::from_sat(109),
                vec![OutPoint::new(dummy_txid, 3)],
                Some(1_000)
            )
        );
        // Now add a confirmed coin that is not yet expiring.
        coins.push(Coin {
            outpoint: OutPoint::new(dummy_txid, 4),
            amount: Amount::from_sat(105),
            address: dummy_address.clone(),
            derivation_index: bitcoin::bip32::ChildNumber::Normal { index: 4 },
            block_height: Some(792_000),
            is_immature: false,
            is_change: false,
            is_from_self: false,
            default_label: Label::None,
            spend_info: None,
        });
        // Only confirmed balance has changed.
        assert_eq!(
            coins_summary(&coins, tip_height, timelock),
            (
                Amount::from_sat(317),
                Amount::from_sat(109),
                vec![OutPoint::new(dummy_txid, 3)],
                Some(1_000)
            )
        );
        // Now add another confirmed coin that is expiring.
        coins.push(Coin {
            outpoint: OutPoint::new(dummy_txid, 5),
            amount: Amount::from_sat(108),
            address: dummy_address.clone(),
            derivation_index: bitcoin::bip32::ChildNumber::Normal { index: 5 },
            block_height: Some(790_500),
            is_immature: false,
            is_change: false,
            is_from_self: false,
            default_label: Label::None,
            spend_info: None,
        });
        // Confirmed balance updated, as well as expiring coins and the remaining seq.
        assert_eq!(
            coins_summary(&coins, tip_height, timelock),
            (
                Amount::from_sat(425),
                Amount::from_sat(109),
                vec![OutPoint::new(dummy_txid, 3), OutPoint::new(dummy_txid, 5)],
                Some(500)
            )
        );
    }
}
