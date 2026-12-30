#![allow(clippy::result_large_err)]

pub mod cache;
pub mod config;
pub mod menu;
pub mod message;
pub mod settings;
pub mod state;
pub mod talia_account;
pub mod talia_autosave;
/// Talia: "Ask 21st Capital to co-sign" (decided 2026-11-28).
pub mod talia_cosign;
pub mod talia_layers;
/// Talia: Refresh Coins, the private refresh on a page of its own (decided
/// 2026-11-30).
pub mod talia_refresh;
pub mod talia_rescue;
pub mod talia_send_scan;
/// Talia: what the Sent page says (decided 2026-12-30).
pub mod talia_sent;
/// Talia: a vault changes its server inside the app (decided 2026-12-26).
pub mod talia_server;
/// Talia: the account statement, as Talia for iPhone makes it (decided
/// 2026-12-01).
pub mod talia_statement;
/// Talia: no used address anywhere (decided 2026-12-07).
pub mod used_addresses;
pub mod view;
pub mod wallet;

mod error;

use std::fs::OpenOptions;
use std::io::Write;
use std::sync::Arc;
use std::time::Duration;

use iced::{clipboard, widget::operation, Subscription, Task};
use tokio::runtime::Handle;
use tracing::{error, info, warn};

pub use liana::miniscript::bitcoin;
use liana_ui::{
    component::{network_banner, panels::home::WalletOrigin},
    motion,
    widget::{Column, Element},
};
use lianad::config::{BitcoinBackend, BitcoindConfig};
pub use lianad::{commands::CoinStatus, config::Config as DaemonConfig};

pub use config::Config;
pub use message::Message;

use state::{
    CoinsPanel, CreateSpendPanel, Home, PsbtsPanel, ReceivePanel, State, TransactionsPanel,
};
use wallet::SyncStatus;

use crate::{
    app::{
        cache::{Cache, DaemonCache},
        error::Error,
        menu::Menu,
        message::FiatMessage,
        settings::{update_settings_file, LianaSettings, SettingsTrait, SettingsUI, WalletId},
        wallet::Wallet,
    },
    daemon::{
        embedded::{node_error, EmbeddedDaemon},
        Daemon, DaemonBackend, DaemonError, FeerateEstimate,
    },
    dir::LianaDirectory,
    node::{bitcoind::Bitcoind, NodeType},
};

struct Panels<S: SettingsTrait> {
    current: Menu,
    home: Home,
    coins: CoinsPanel,
    transactions: TransactionsPanel,
    psbts: PsbtsPanel,
    recovery: CreateSpendPanel,
    receive: ReceivePanel,
    create_spend: CreateSpendPanel,
    /// Talia: Refresh Coins (app/talia_refresh).
    refresh: talia_refresh::RefreshPanel,
    /// Talia: Services, the 21st Capital account (app/talia_account).
    services: talia_account::panel::ServicesPanel,
    settings: S::UI,
}

impl<S: SettingsTrait> Panels<S> {
    #[allow(clippy::too_many_arguments)]
    fn new(
        cache: &Cache,
        wallet: Arc<Wallet>,
        daemon: Arc<dyn Daemon + Sync + Send>,
        data_dir: LianaDirectory,
        daemon_backend: DaemonBackend,
        internal_bitcoind: Option<&Bitcoind>,
        config: Arc<Config>,
        wallet_origin: Option<WalletOrigin>,
    ) -> (Panels<S>, Task<S::Message>) {
        let rescan_warning = wallet_origin.filter(|_| {
            daemon_backend.is_lianad()
                && daemon_backend
                    .node_type()
                    .map(|nt| nt == NodeType::Bitcoind)
                    // We don't know the node type for external lianad so assume it's bitcoind.
                    .unwrap_or(true)
        });

        // Talia: a managed node that did not start is still the managed node.
        let managed_node = internal_bitcoind.is_some() || daemon.managed_node();
        let (settings_ui, settings_task) = S::UI::new(
            data_dir.clone(),
            wallet.clone(),
            daemon,
            daemon_backend.clone(),
            managed_node,
            config.clone(),
        );

        let panels = Self {
            current: Menu::Home,
            home: Home::new(
                wallet.clone(),
                cache.coins(),
                cache.sync_status(daemon_backend),
                cache.blockheight(),
                rescan_warning,
            ),
            coins: CoinsPanel::new(cache.coins(), wallet.main_descriptor.first_timelock_value()),
            transactions: TransactionsPanel::new(wallet.clone()),
            psbts: PsbtsPanel::new(wallet.clone()),
            recovery: new_recovery_panel(wallet.clone(), cache),
            receive: ReceivePanel::new(data_dir.clone(), wallet.clone()),
            create_spend: CreateSpendPanel::new(
                wallet.clone(),
                cache.coins(),
                cache.blockheight() as u32,
                cache.network,
            ),
            refresh: talia_refresh::RefreshPanel::new(wallet.clone(), cache, &[], cache.network),
            services: talia_account::panel::ServicesPanel::new(wallet.clone()),
            settings: settings_ui,
        };

        (panels, settings_task)
    }

    fn current(&self) -> &dyn State {
        match self.current {
            Menu::Home => &self.home,
            Menu::Receive => &self.receive,
            Menu::PSBTs => &self.psbts,
            Menu::Transactions => &self.transactions,
            Menu::TransactionPreSelected(_) => &self.transactions,
            Menu::Settings | Menu::SettingsPreSelected(_) => &self.settings,
            Menu::Coins => &self.coins,
            Menu::CreateSpendTx => &self.create_spend,
            Menu::Recovery => &self.recovery,
            Menu::RefreshCoins(_) => &self.refresh,
            Menu::Services => &self.services,
            Menu::PsbtPreSelected(_) => &self.psbts,
        }
    }

    fn current_mut(&mut self) -> &mut dyn State {
        match self.current {
            Menu::Home => &mut self.home,
            Menu::Receive => &mut self.receive,
            Menu::PSBTs => &mut self.psbts,
            Menu::Transactions => &mut self.transactions,
            Menu::TransactionPreSelected(_) => &mut self.transactions,
            Menu::Settings | Menu::SettingsPreSelected(_) => &mut self.settings,
            Menu::Coins => &mut self.coins,
            Menu::CreateSpendTx => &mut self.create_spend,
            Menu::Recovery => &mut self.recovery,
            Menu::RefreshCoins(_) => &mut self.refresh,
            Menu::Services => &mut self.services,
            Menu::PsbtPreSelected(_) => &mut self.psbts,
        }
    }
}

/// The main application state, generic over settings type.
///
/// This allows different applications (liana-gui, liana-business) to use
/// their own settings UI implementation.
pub struct App<S: SettingsTrait = LianaSettings> {
    cache: Cache,
    wallet: Arc<Wallet>,
    daemon: Arc<dyn Daemon + Sync + Send>,
    internal_bitcoind: Option<Bitcoind>,
    config: Arc<Config>,
    /// Talia: the vault is on its way to or from Liana Connect, which happens
    /// once however often it is asked for (decided 2026-12-26).
    moving: bool,

    panels: Panels<S>,

    /// Talia: Send fee presets from mempool.space (see `services::fees`), kept apart
    /// from Liana Connect's so a price update never wipes them.
    mempool_feerate: Option<FeerateEstimate>,
    mempool_feerate_asked: Option<std::time::Instant>,
    /// Whether a screen with a fee was open at the last tick.
    fee_screen_open: bool,
    backend_feerate: Option<FeerateEstimate>,

    /// Talia: the node is being tried again, and when it last was (decided
    /// 2026-11-30).
    node_reconnecting: bool,
    node_retried_at: std::time::Instant,
}

/// Talia: fee presets younger than this are not asked for again when a
/// Send screen opens (the iPhone app keeps them for a minute too).
const FEE_PRESETS_FRESH: Duration = Duration::from_secs(60);

/// Talia: how often the fee presets are asked for again while a Send screen
/// stays open (decided 2026-12-01).
const FEE_PRESETS_REFRESH: Duration = Duration::from_secs(5 * 60);

/// Talia: whether to ask for the fee presets now (decided 2026-12-01): when
/// a screen with a fee opens, unless they were asked for less than
/// `FEE_PRESETS_FRESH` ago, then every `FEE_PRESETS_REFRESH` while it stays
/// open. Never while no such screen is open. While none has arrived yet,
/// the screen says to try again in a minute, so they are asked each minute.
fn fee_presets_due(
    open: bool,
    was_open: bool,
    have_presets: bool,
    asked: Option<std::time::Instant>,
    now: std::time::Instant,
) -> bool {
    if !open {
        return false;
    }
    let Some(asked) = asked else {
        return true;
    };
    let wait = if was_open && have_presets {
        FEE_PRESETS_REFRESH
    } else {
        FEE_PRESETS_FRESH
    };
    now.saturating_duration_since(asked) >= wait
}

/// Talia: how often a vault open without its node tries the node again on its
/// own, as the iPhone app keeps trying its server (decided 2026-11-30).
const NODE_RETRY_EVERY: Duration = Duration::from_secs(30);

/// Type alias for the standard Liana application.
pub type LianaApp = App<LianaSettings>;

impl<S: SettingsTrait> App<S> {
    pub fn new(
        cache: Cache,
        wallet: Arc<Wallet>,
        config: Config,
        daemon: Arc<dyn Daemon + Sync + Send>,
        data_dir: LianaDirectory,
        internal_bitcoind: Option<Bitcoind>,
        wallet_origin: Option<WalletOrigin>,
    ) -> (App<S>, Task<Message>) {
        let config = Arc::new(config);
        // Talia: our keys as last fetched, so a draft's page knows them from
        // its first frame (decided 2026-12-01).
        crate::app::talia_cosign::load_kept(&data_dir);
        // Talia: the drafts 21st Capital was asked to co-sign (decided
        // 2026-12-01).
        crate::app::talia_cosign::requested::load(&data_dir);

        // TECHNICAL DEBT: Settings initialization task is dropped.
        //
        // The SettingsUI::new() method returns Task<S::Message>, but App::new()
        // returns Task<app::Message>. These are different types and cannot be
        // directly combined.
        //
        // Current impact: None - both LianaSettingsUI and BusinessSettingsUI
        // return Task::none() from new(), so dropping the task is harmless.
        //
        // Future fix (if settings init needs async tasks):
        // 1. Add message routing: Message::SettingsUI(Box<S::Message>)
        // 2. Map the task: settings_task.map(|msg| Message::SettingsUI(Box::new(msg)))
        // 3. Add handler in App::update() to unwrap and forward to settings.update()
        //
        // This follows the same pattern used for Installer messages in Tab.
        let (mut panels, _settings_task) = Panels::new(
            &cache,
            wallet.clone(),
            daemon.clone(),
            data_dir,
            daemon.backend(),
            internal_bitcoind.as_ref(),
            config.clone(),
            wallet_origin,
        );
        let cmd = panels.home.reload(daemon.clone(), wallet.clone());
        (
            Self {
                panels,
                cache,
                daemon,
                wallet,
                internal_bitcoind,
                config,
                moving: false,
                mempool_feerate: None,
                mempool_feerate_asked: None,
                fee_screen_open: false,
                backend_feerate: None,
                node_reconnecting: false,
                node_retried_at: std::time::Instant::now(),
            },
            cmd,
        )
    }

    pub fn wallet_id(&self) -> WalletId {
        self.wallet.id()
    }

    pub fn title(&self) -> &str {
        if let Some(alias) = &self.wallet.alias {
            if !alias.is_empty() {
                return alias;
            }
        }
        "Talia Desktop wallet"
    }

    pub fn cache(&self) -> &Cache {
        &self.cache
    }

    /// Talia: mempool.space's presets (as on the iPhone) win; Liana Connect's are the
    /// fallback. Returns whether the presets the screens see changed.
    fn refresh_feerate_estimate(&mut self) -> bool {
        let est = self.mempool_feerate.or(self.backend_feerate);
        let changed = self.cache.feerate_estimate != est;
        self.cache.feerate_estimate = est;
        changed
    }

    pub fn wallet(&self) -> &Wallet {
        &self.wallet
    }

    fn set_current_panel(&mut self, menu: Menu) -> Task<Message> {
        self.panels.current_mut().interrupt();

        match &menu {
            menu::Menu::TransactionPreSelected(txid) => {
                let txid = *txid;
                if let Ok(Some(tx)) = Handle::current().block_on(async {
                    self.daemon
                        .get_history_txs(&[txid])
                        .await
                        .map(|txs| txs.first().cloned())
                }) {
                    self.panels.transactions.preselect(tx);
                    self.panels.current = menu;
                    // Sanity check the replacement candidate while its details are
                    // displayed, so that the replacement actions can be disabled if it
                    // cannot be replaced.
                    return TransactionsPanel::check_rbf_task(self.daemon.clone(), txid);
                };
            }
            menu::Menu::PsbtPreSelected(txid) => {
                // Get preselected spend from DB in case it's not yet in the cache.
                // We only need this single spend as we will go straight to its view and not show the PSBTs list.
                // In case of any error loading the spend or if it doesn't exist, load PSBTs list in usual way.
                if let Ok(Some(spend_tx)) = Handle::current().block_on(async {
                    self.daemon
                        .list_spend_transactions(Some(&[*txid]))
                        .await
                        .map(|txs| txs.first().cloned())
                }) {
                    self.panels.psbts.preselect(spend_tx);
                    self.panels.current = menu;
                    return Task::none();
                };
            }
            menu::Menu::SettingsPreSelected(setting) => {
                self.panels.current = menu.clone();
                return self.panels.current_mut().update(
                    self.daemon.clone(),
                    &self.cache,
                    Message::View(view::Message::Settings(match setting {
                        &menu::SettingsOption::Node => view::SettingsMessage::EditBitcoindSettings,
                    })),
                );
            }
            menu::Menu::RefreshCoins(preselected) => {
                // Talia: a session under way comes back as it is; otherwise
                // the page opens with these coins picked, or with all of
                // them (decided 2026-11-30).
                if !self.panels.refresh.keep_state() {
                    self.panels.refresh = talia_refresh::RefreshPanel::new(
                        self.wallet.clone(),
                        &self.cache,
                        preselected,
                        self.cache.network,
                    );
                }
            }
            menu::Menu::CreateSpendTx => {
                // redo the process of spending only if user want to start a new one.
                if !self.panels.create_spend.keep_state() {
                    self.panels.create_spend = CreateSpendPanel::new(
                        self.wallet.clone(),
                        self.cache.coins(),
                        self.cache.blockheight() as u32,
                        self.cache.network,
                    );
                }
            }
            menu::Menu::Recovery => {
                if !self.panels.recovery.keep_state() {
                    self.panels.recovery = new_recovery_panel(self.wallet.clone(), &self.cache);
                }
            }
            _ => {}
        };

        self.panels.current = menu;
        self.panels
            .current_mut()
            .reload(self.daemon.clone(), self.wallet.clone())
    }

    pub fn subscription(&self) -> Subscription<Message> {
        self.panels.current().subscription()
    }

    pub fn stop(&mut self) {
        info!("Close requested");
        if self.daemon.backend().is_embedded() {
            if let Err(e) = Handle::current().block_on(async { self.daemon.stop().await }) {
                error!("{}", e);
            } else {
                info!("Internal daemon stopped");
            }
            if let Some(bitcoind) = self.internal_bitcoind.take() {
                bitcoind.stop();
            }
        }
    }

    pub fn on_tick(&mut self) -> Task<Message> {
        let tick = std::time::Instant::now();
        let mut tasks =
            vec![self
                .panels
                .current_mut()
                .update(self.daemon.clone(), &self.cache, Message::Tick)];

        // Check if we need to update the daemon cache.
        let duration = Duration::from_secs(match self.cache.sync_status(self.daemon.backend()) {
            SyncStatus::BlockchainSync(_) => 5, // Only applies to local backends
            SyncStatus::WalletFullScan if self.daemon.backend() == DaemonBackend::RemoteBackend => {
                10
            } // If remote backend, don't ping too often
            SyncStatus::WalletFullScan | SyncStatus::LatestWalletSync => 3,
            SyncStatus::Synced => {
                if self.daemon.backend() == DaemonBackend::RemoteBackend {
                    // Remote backend has no rescan feature. For a synced wallet,
                    // cache refresh is only used to warn user about recovery availability.
                    120
                } else {
                    // For the rescan feature, we refresh more often in order
                    // to give user an up-to-date view of the rescan progress.
                    10
                }
            }
        });
        if self.cache.daemon_cache.last_tick + duration <= tick {
            tasks.push(self.refresh_daemon_cache(tick));
        }

        if self.cache.node_unreachable().is_some()
            && !self.node_reconnecting
            && self.node_retried_at.elapsed() >= NODE_RETRY_EVERY
        {
            tasks.push(self.reconnect_node(false));
        }

        // Talia: Send fee presets from mempool.space when a Send, Rescue or
        // Refresh Coins screen opens, then every few minutes while it stays
        // open. The request carries no wallet data.
        let fee_screen_open = matches!(
            self.panels.current,
            Menu::CreateSpendTx | Menu::Recovery | Menu::RefreshCoins(_)
        ) && crate::services::fees::supported(self.cache.network);
        let was_open = std::mem::replace(&mut self.fee_screen_open, fee_screen_open);
        if fee_presets_due(
            fee_screen_open,
            was_open,
            self.mempool_feerate.is_some(),
            self.mempool_feerate_asked,
            tick,
        ) {
            self.mempool_feerate_asked = Some(tick);
            tasks.push(Task::perform(
                crate::services::fees::fetch(self.cache.network),
                Message::TaliaFees,
            ));
        }

        // Fiat price fetching from backend (for remote backend wallets).
        let is_remote = self.daemon.backend().is_remote();
        let has_fiat_setting = self
            .wallet
            .fiat_price_setting
            .as_ref()
            .is_some_and(|s| s.is_enabled);
        tracing::trace!(
            "Fiat check: is_remote={}, has_fiat_setting={}",
            is_remote,
            has_fiat_setting
        );
        if is_remote {
            if let Some(sett) = self
                .wallet
                .fiat_price_setting
                .as_ref()
                .filter(|s| s.is_enabled)
            {
                let currency = sett.currency;
                let is_stale = !self.cache.fiat_price.as_ref().is_some_and(|p| {
                    p.currency() == currency
                        && p.requested_at().elapsed() <= Duration::from_secs(300)
                });
                tracing::trace!(
                    "Fiat: enabled={}, currency={}, is_stale={}",
                    sett.is_enabled,
                    currency,
                    is_stale
                );
                if is_stale {
                    tracing::trace!("Fiat: fetching rates from backend");
                    let daemon = self.daemon.clone();
                    let source = sett.source;
                    tasks.push(Task::perform(
                        async move {
                            use crate::services::fiat::api::{GetPriceResult, PriceApiError};
                            let request = cache::FiatPriceRequest::new(source, currency);
                            match daemon.get_fiat_rates().await {
                                Ok((rates, feerate)) => {
                                    tracing::trace!("Fiat: got rates from backend: {:?}", rates);
                                    let key = format!("BTC{currency}");
                                    let res = rates
                                        .get(&key)
                                        .copied()
                                        .ok_or_else(|| {
                                            PriceApiError::CannotParseData(format!(
                                                "No rate for {key}"
                                            ))
                                        })
                                        .map(|value| GetPriceResult {
                                            value,
                                            updated_at: None,
                                        });
                                    (cache::FiatPrice { res, request }, feerate)
                                }
                                Err(e) => {
                                    tracing::trace!("Fiat: backend error: {}", e);
                                    (
                                        cache::FiatPrice {
                                            res: Err(PriceApiError::RequestFailed(e.to_string())),
                                            request,
                                        },
                                        None,
                                    )
                                }
                            }
                        },
                        |(fiat_price, feerate)| {
                            Message::Fiat(FiatMessage::GetPriceResult(fiat_price, feerate))
                        },
                    ));
                }
            }
        }

        Task::batch(tasks)
    }

    fn refresh_daemon_cache(&mut self, tick: std::time::Instant) -> Task<Message> {
        tracing::debug!("Updating daemon cache");

        // We have to update here the last_tick to prevent that during a burst of events
        // there is a race condition with the Task and too much tasks are triggered.
        self.cache.daemon_cache.last_tick = tick;

        let daemon = self.daemon.clone();
        let datadir_path = self.cache.datadir_path.clone();
        let network = self.cache.network;
        // Talia: where a vault on this computer keeps the drafts that wait for
        // their coins (decided 2026-12-26).
        let vault_dir = daemon.backend().is_lianad().then(|| {
            datadir_path
                .network_directory(network)
                .lianad_data_directory(&self.wallet.id())
                .path()
                .to_path_buf()
        });
        Task::perform(
            async move {
                // Talia: first make sure the node still answers. One that went away
                // leaves the vault open without it before anything waits on the node
                // (decided 2026-11-30).
                daemon.check_node().await?;
                if let Some(vault_dir) = vault_dir {
                    talia_server::restore_waiting_drafts(&daemon, &vault_dir).await;
                }

                // we check every 10 second if the daemon poller is alive
                // or if the access token is not expired.
                daemon.is_alive(&datadir_path, network).await?;

                let info = daemon.get_info().await?;
                let coins = cache::coins_to_cache(daemon.clone()).await?;
                Ok(DaemonCache {
                    blockheight: info.block_height,
                    coins: coins.coins,
                    rescan_progress: info.rescan_progress,
                    sync_progress: info.sync,
                    last_poll_timestamp: info.last_poll_timestamp,
                    last_tick: tick,
                    node_unreachable: daemon.node_unreachable(),
                })
            },
            Message::UpdateDaemonCache,
        )
    }

    /// Talia: try the vault's node again. Reconnect, the user's, also starts the
    /// managed node again if it stopped (decided 2026-11-30).
    fn reconnect_node(&mut self, by_user: bool) -> Task<Message> {
        if self.node_reconnecting {
            return Task::none();
        }
        self.node_reconnecting = true;
        self.node_retried_at = std::time::Instant::now();
        let daemon = self.daemon.clone();
        let managed = (by_user && (daemon.managed_node() || self.internal_bitcoind.is_some()))
            .then(|| {
                (
                    self.cache.datadir_path.clone(),
                    self.cache.network,
                    self.internal_bitcoind.take(),
                )
            });
        Task::perform(
            async move {
                let bitcoind = match managed {
                    Some((datadir, network, previous)) => {
                        let config = match daemon.config().and_then(|c| c.bitcoin_backend.clone()) {
                            Some(BitcoinBackend::Bitcoind(config)) => Some(config),
                            _ => None,
                        };
                        tokio::task::spawn_blocking(move || {
                            restart_managed_node(config, &datadir, network, previous)
                        })
                        .await
                        .unwrap_or(None)
                    }
                    None => None,
                };
                let res = daemon.reconnect_node().await.map_err(Error::from);
                (bitcoind, res)
            },
            |(bitcoind, res)| Message::NodeReconnected(bitcoind, res),
        )
    }

    /// Talia: which page is on screen: the menu's entry, and which of its
    /// pages that panel shows (decided 2026-12-01).
    fn page_shown(&self) -> (std::mem::Discriminant<Menu>, usize) {
        (
            std::mem::discriminant(&self.panels.current),
            self.panels.current().page_key(),
        )
    }

    /// Talia: whenever a message put another page on screen (a menu item, a
    /// draft opened from its list, Back), the new page arrives softly. The
    /// message itself is handled as ever (decided 2026-12-01).
    pub fn update(&mut self, message: Message) -> Task<Message> {
        let shown = self.page_shown();
        let task = self.update_page(message);
        if self.page_shown() != shown {
            motion::begin(motion::Slot::Page, motion::Entry::Below);
        }
        task
    }

    fn update_page(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::View(view::Message::ReconnectNode) => self.reconnect_node(true),
            Message::NodeReconnected(bitcoind, res) => {
                self.node_reconnecting = false;
                self.node_retried_at = std::time::Instant::now();
                if bitcoind.is_some() {
                    self.internal_bitcoind = bitcoind;
                }
                if let Err(e) = res {
                    warn!("The vault's node still cannot be reached: {}", e);
                }
                self.cache.daemon_cache.node_unreachable = self.daemon.node_unreachable();
                Task::batch([
                    self.refresh_daemon_cache(std::time::Instant::now()),
                    Task::perform(async {}, |_| Message::CacheUpdated),
                ])
            }
            Message::TaliaFees(est) => {
                // A failed refresh keeps the last presets that arrived.
                if est.is_some() {
                    self.mempool_feerate = est;
                }
                if self.refresh_feerate_estimate() {
                    return self.panels.current_mut().update(
                        self.daemon.clone(),
                        &self.cache,
                        Message::FeePresetsUpdated,
                    );
                }
                Task::none()
            }
            Message::Fiat(FiatMessage::GetPriceResult(fiat_price, feerate)) => {
                self.backend_feerate = feerate;
                let feerate_changed = self.refresh_feerate_estimate();
                let relevant = self.wallet.fiat_price_is_relevant(&fiat_price);
                tracing::trace!(
                    "Fiat: GetPriceResult received, relevant={}, res={:?}",
                    relevant,
                    fiat_price.res.as_ref().map(|r| r.value)
                );
                if relevant
                    // make sure we only update if the price is newer than the cached one
                    && !self.cache.fiat_price.as_ref().is_some_and(|cached| {
                        cached.source() == fiat_price.source()
                            && cached.currency() == fiat_price.currency()
                            && cached.requested_at() >= fiat_price.requested_at()
                    })
                {
                    tracing::trace!("Fiat: caching price");
                    self.cache.fiat_price = Some(fiat_price);
                    Task::perform(async {}, |_| Message::CacheUpdated)
                } else if feerate_changed {
                    Task::perform(async {}, |_| Message::CacheUpdated)
                } else {
                    Task::none()
                }
            }
            Message::UpdateDaemonCache(res) => {
                match res {
                    Ok(daemon_cache) => {
                        self.cache.daemon_cache = daemon_cache;
                        return Task::perform(async {}, |_| Message::CacheUpdated);
                    }
                    Err(e) => {
                        tracing::error!("Failed to update daemon cache: {}", e);
                        if let Error::Daemon(DaemonError::Http(Some(status), _)) = e {
                            // Talia: a late answer of the server a vault just left
                            // asks for no login (decided 2026-12-26).
                            if status == 401 && self.daemon.backend().is_remote() {
                                return Task::perform(async {}, |_| {
                                    Message::RedirectLianaConnectLogin
                                });
                            }
                        }
                    }
                }
                Task::none()
            }
            Message::CacheUpdated => {
                // These are the panels to update with the cache.
                // Talia: Receive too, which asks for its list again so an
                // address that was paid leaves it (decided 2026-12-07).
                let mut panels = [
                    (&mut self.panels.home as &mut dyn State, Menu::Home),
                    (&mut self.panels.settings as &mut dyn State, Menu::Settings),
                    (&mut self.panels.receive as &mut dyn State, Menu::Receive),
                ];
                let daemon = self.daemon.clone();
                let current = &self.panels.current;
                let cache = self.cache.clone();
                let commands: Vec<_> = panels
                    .iter_mut()
                    .map(|(panel, menu)| {
                        panel.update(
                            daemon.clone(),
                            &cache,
                            Message::UpdatePanelCache(current == menu),
                        )
                    })
                    .collect();
                Task::batch(commands)
            }
            Message::LeaveConnect(server) => {
                if self.moving {
                    return Task::none();
                }
                self.moving = true;
                Task::perform(
                    talia_server::leave_connect(
                        self.cache.datadir_path.clone(),
                        self.cache.network,
                        (*self.config).clone(),
                        self.wallet.clone(),
                        self.daemon.clone(),
                        *server,
                    ),
                    |res| Message::ServerChanged(res.map(Box::new)),
                )
            }
            Message::JoinConnect(signed_in) => {
                if self.moving {
                    return Task::none();
                }
                self.moving = true;
                Task::perform(
                    talia_server::join_connect(
                        self.cache.datadir_path.clone(),
                        self.cache.network,
                        (*self.config).clone(),
                        self.wallet.clone(),
                        self.daemon.clone(),
                        *signed_in,
                    ),
                    |res| Message::ServerChanged(res.map(Box::new)),
                )
            }
            Message::ServerChanged(Ok(opened)) => {
                // Talia: the vault opens anew, on its new server (decided
                // 2026-12-26). Liana Connect has all of it by now, so its
                // engine here ends, and what that kept goes.
                if opened.daemon.backend().is_remote() {
                    self.stop();
                    talia_server::remove_left_behind(
                        &opened.datadir,
                        self.cache.network,
                        &self.wallet,
                    );
                }
                let talia_server::Opened {
                    cache,
                    wallet,
                    config,
                    daemon,
                    datadir,
                } = *opened;
                let (app, task) = Self::new(cache, wallet, config, daemon, datadir, None, None);
                *self = app;
                task
            }
            Message::ServerChanged(Err(e)) => {
                self.moving = false;
                State::update(
                    &mut self.panels.settings,
                    self.daemon.clone(),
                    &self.cache,
                    Message::DaemonConfigLoaded(Err(e)),
                )
            }
            // Talia: not while the vault moves (decided 2026-12-26).
            Message::LoadDaemonConfig(_) if self.moving => Task::none(),
            Message::LoadDaemonConfig(cfg) => {
                let res = self.load_daemon_config(self.cache.datadir_path.clone(), *cfg);
                // Talia: the notice follows the node at once (decided 2026-11-30).
                self.cache.daemon_cache.node_unreachable = self.daemon.node_unreachable();
                Task::batch([
                    self.update(Message::DaemonConfigLoaded(res)),
                    self.refresh_daemon_cache(std::time::Instant::now()),
                ])
            }
            Message::WalletUpdated(Ok(wallet)) => {
                self.wallet = wallet.clone();
                self.panels.current_mut().update(
                    self.daemon.clone(),
                    &self.cache,
                    Message::WalletUpdated(Ok(wallet)),
                )
            }
            // Talia: a key renamed after "Replace device" (decided
            // 2026-12-01): every page opened from now on names it so; the
            // open one is told.
            Message::KeyRenamed(fingerprint, res) => {
                if let Ok(label) = &res {
                    self.wallet = state::rename_key::renamed(&self.wallet, fingerprint, label);
                }
                self.panels.current_mut().update(
                    self.daemon.clone(),
                    &self.cache,
                    Message::KeyRenamed(fingerprint, res),
                )
            }
            Message::View(view::Message::ToggleSidebar) => {
                self.cache.sidebar_collapsed = !self.cache.sidebar_collapsed;
                let path = settings::global::GlobalSettings::path(&self.cache.datadir_path);
                if let Err(e) = settings::global::GlobalSettings::update_sidebar_collapsed(
                    &path,
                    self.cache.sidebar_collapsed,
                ) {
                    tracing::error!("Failed to save the menu's state: {e}");
                }
                Task::none()
            }
            // Talia: balances hidden or shown in every open vault at once,
            // and the same after a restart (decided 2026-12-02).
            Message::View(view::Message::ToggleBalances) => {
                let hidden = !liana_ui::component::amount::amounts_hidden();
                liana_ui::component::amount::set_amounts_hidden(hidden);
                let path = settings::global::GlobalSettings::path(&self.cache.datadir_path);
                if let Err(e) =
                    settings::global::GlobalSettings::update_amounts_hidden(&path, hidden)
                {
                    tracing::error!("Failed to save whether balances are hidden: {e}");
                }
                Task::none()
            }
            Message::View(view::Message::Menu(menu)) => Task::batch([
                self.set_current_panel(menu),
                // Every panel shares the dashboard scrollable, which keeps its offset.
                operation::snap_to(view::DASHBOARD_SCROLLABLE, operation::RelativeOffset::START),
            ]),
            // Talia: Send opens on the coins picked on Coins, as on the
            // iPhone (decided 2026-12-28).
            Message::View(view::Message::SendPickedCoins) => {
                let (coins, picked) = self.panels.coins.picked();
                if picked.is_empty() {
                    return Task::none();
                }
                self.panels.create_spend = CreateSpendPanel::new_with_coins(
                    self.wallet.clone(),
                    coins,
                    self.cache.blockheight() as u32,
                    &picked,
                    self.cache.network,
                );
                Task::batch([
                    self.set_current_panel(menu::Menu::CreateSpendTx),
                    operation::snap_to(
                        view::DASHBOARD_SCROLLABLE,
                        operation::RelativeOffset::START,
                    ),
                ])
            }
            // Talia: the statement lives on Transactions; Settings opens it
            // there (decided 2026-12-01).
            Message::View(view::Message::OpenStatement) => Task::batch([
                self.set_current_panel(menu::Menu::Transactions),
                operation::snap_to(view::DASHBOARD_SCROLLABLE, operation::RelativeOffset::START),
                Task::done(Message::View(view::Message::TaliaStatement(
                    crate::app::talia_statement::Action::Open,
                ))),
            ]),
            Message::View(view::Message::OpenUrl(url)) => {
                if let Err(e) = open::that_detached(&url) {
                    tracing::error!(
                        "Error opening a page of {}: {}",
                        crate::utils::host_for_log(&url),
                        e
                    );
                }
                Task::none()
            }
            Message::View(view::Message::Clipboard(text)) => clipboard::write(text),
            Message::RbfChecked(res) => {
                self.panels.transactions.set_rbf_check(res);
                Task::none()
            }
            // Talia: a refresh goes on while another page is open: its
            // answers always reach its own page (decided 2026-11-30).
            Message::TaliaRefresh(_) => {
                self.panels
                    .refresh
                    .update(self.daemon.clone(), &self.cache, message)
            }
            _ => self
                .panels
                .current_mut()
                .update(self.daemon.clone(), &self.cache, message),
        }
    }

    pub fn load_daemon_config(
        &mut self,
        datadir_path: LianaDirectory,
        cfg: DaemonConfig,
    ) -> Result<(), Error> {
        let previous = self.daemon.config().cloned();
        let managed_node = self.daemon.managed_node();
        let unreachable = self.daemon.node_unreachable();
        // Talia: a vault that leaves its Electrum server for a Bitcoin Core
        // node, which may never have seen it (decided 2026-12-26).
        let to_core = matches!(cfg.bitcoin_backend, Some(BitcoinBackend::Bitcoind(_)));
        let since = if to_core && self.daemon.backend().node_type() == Some(NodeType::Electrum) {
            Some(Handle::current().block_on(talia_server::history_start(&self.daemon))?)
        } else {
            None
        };
        Handle::current().block_on(async { self.daemon.stop().await })?;
        let network = cfg.bitcoin_config.network;
        let started = match since {
            Some(since) => talia_server::start_on_core(cfg, since),
            None => EmbeddedDaemon::start(cfg).map_err(Error::from),
        };
        let daemon = match started {
            Ok(daemon) => daemon,
            Err(e) => {
                // Talia: settings whose node cannot be reached are not saved, and the
                // vault stays open on the ones it had, with or without their node
                // (decided 2026-11-30).
                if let Some(previous) = previous {
                    let reopened = match unreachable {
                        Some(reason) => EmbeddedDaemon::start_offline(previous, reason),
                        None => EmbeddedDaemon::start_or_offline(previous),
                    };
                    match reopened {
                        Ok(reopened) => {
                            self.daemon = Arc::new(reopened.with_managed_node(managed_node));
                        }
                        Err(e) => error!("Reopening the vault on its previous settings: {}", e),
                    }
                }
                return Err(match e {
                    Error::Daemon(DaemonError::Start(e)) if node_error(&e) => {
                        DaemonError::NodeUnreachable(e.to_string()).into()
                    }
                    e => e,
                });
            }
        };
        self.daemon = Arc::new(daemon.with_managed_node(managed_node && to_core));
        if !to_core && (managed_node || self.internal_bitcoind.is_some()) {
            self.leave_managed_node(&datadir_path, network);
        }
        let mut daemon_config_path = datadir_path
            .network_directory(network)
            .lianad_data_directory(&self.wallet.id())
            .path()
            .to_path_buf();
        daemon_config_path.push("daemon.toml");

        let content =
            toml::to_string(&self.daemon.config()).map_err(|e| Error::Config(e.to_string()))?;

        OpenOptions::new()
            .write(true)
            .truncate(true)
            .open(daemon_config_path)
            .map_err(|e| Error::Config(e.to_string()))?
            .write_all(content.as_bytes())
            .map_err(|e| {
                warn!("failed to write to file: {:?}", e);
                Error::Config(e.to_string())
            })
    }

    /// Talia: the vault does not use the node Talia Desktop runs any more
    /// (decided 2026-12-26). It stops, unless another vault uses it, and is not
    /// started for this vault again.
    fn leave_managed_node(&mut self, datadir: &LianaDirectory, network: bitcoin::Network) {
        if let Some(bitcoind) = self.internal_bitcoind.take() {
            bitcoind.stop();
        }
        let id = self.wallet.id();
        let saved = Handle::current().block_on(update_settings_file(
            &datadir.network_directory(network),
            |mut settings: LianaSettings| {
                for wallet in &mut settings.wallets {
                    if wallet.wallet_id() == id {
                        wallet.start_internal_bitcoind = Some(false);
                    }
                }
                settings
            },
        ));
        if let Err(e) = saved {
            error!("Saving that the vault left the managed node: {}", e);
        }
    }

    pub fn view(&self) -> Element<'_, Message> {
        let content = self.panels.current().view(&self.cache).map(Message::View);
        // Talia: every page carries the notice while the vault is open without its
        // node (decided 2026-11-30).
        let node_offline = self.cache.node_unreachable().map(|reason| {
            view::node_offline::banner(reason, self.node_reconnecting).map(Message::View)
        });
        if self.cache.network != bitcoin::Network::Bitcoin || node_offline.is_some() {
            Column::new()
                .push(
                    (self.cache.network != bitcoin::Network::Bitcoin)
                        .then(|| network_banner(self.cache.network)),
                )
                .push(node_offline)
                .push(content)
                .into()
        } else {
            content
        }
    }

    pub fn datadir_path(&self) -> &LianaDirectory {
        &self.cache.datadir_path
    }
}

/// Talia: the managed node, running again (decided 2026-11-30). One that still
/// answers is kept; one that stopped is started again.
fn restart_managed_node(
    config: Option<BitcoindConfig>,
    datadir: &LianaDirectory,
    network: bitcoin::Network,
    previous: Option<Bitcoind>,
) -> Option<Bitcoind> {
    if let Some(previous) = previous {
        if lianad::BitcoinD::new(&previous.config, "talia_node_check".to_string()).is_ok() {
            return Some(previous);
        }
        previous.stop();
    }
    match Bitcoind::maybe_start(network, config?, datadir) {
        Ok(bitcoind) => Some(bitcoind),
        Err(e) => {
            warn!("The managed node did not start: {}", e);
            None
        }
    }
}

fn new_recovery_panel(wallet: Arc<Wallet>, cache: &Cache) -> CreateSpendPanel {
    CreateSpendPanel::new_recovery(
        wallet,
        cache.coins(),
        cache.blockheight() as u32,
        cache.network,
    )
}

#[cfg(test)]
mod fee_preset_tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn fee_presets_are_asked_when_send_opens_then_every_few_minutes() {
        let start = Instant::now();
        let at = |secs: u64| start + Duration::from_secs(secs);
        // Never while no screen with a fee is open.
        assert!(!fee_presets_due(false, false, false, None, at(0)));
        assert!(!fee_presets_due(false, true, true, Some(start), at(3600)));
        // Send opens: asked at once.
        assert!(fee_presets_due(true, false, false, None, at(0)));
        // While it stays open: not each minute, every five.
        assert!(!fee_presets_due(true, true, true, Some(start), at(60)));
        assert!(!fee_presets_due(true, true, true, Some(start), at(299)));
        assert!(fee_presets_due(true, true, true, Some(start), at(300)));
        // Opened again: presets of the last minute are kept, older ones asked.
        assert!(!fee_presets_due(true, false, true, Some(start), at(30)));
        assert!(fee_presets_due(true, false, true, Some(start), at(60)));
        // None arrived yet: asked again each minute, as the screen says.
        assert!(!fee_presets_due(true, true, false, Some(start), at(59)));
        assert!(fee_presets_due(true, true, false, Some(start), at(60)));
    }
}
