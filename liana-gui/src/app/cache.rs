use crate::{
    app::wallet::{sync_status, SyncStatus},
    daemon::{
        model::{Coin, ListCoinsResult},
        Daemon, DaemonBackend, DaemonError, FeerateEstimate,
    },
    dir::LianaDirectory,
    services::fiat::{
        api::{GetPriceResult, PriceApi, PriceApiError},
        client::PriceClient,
        Currency, PriceSource,
    },
};
use iced::Size;
use liana::miniscript::bitcoin::Network;
use lianad::commands::CoinStatus;
use std::{cell::Cell, sync::Arc, time::Instant};

#[derive(Debug, Clone)]
pub struct Cache {
    pub variant: liana_ui::Variant,
    pub datadir_path: LianaDirectory,
    pub network: Network,
    /// The `last_poll_timestamp` when starting the application.
    pub last_poll_at_startup: Option<u32>,
    pub daemon_cache: DaemonCache,
    pub fiat_price: Option<FiatPrice>,
    pub feerate_estimate: Option<FeerateEstimate>,
    /// Last observed pane size
    pub pane_size: Cell<Size>,
    /// Talia: the user collapsed the menu to its icons with the arrow on
    /// its edge (decided 2026-11-30). Kept in the global settings, so it is
    /// the same after a restart.
    pub sidebar_collapsed: bool,
}

/// only used for tests.
impl std::default::Default for Cache {
    fn default() -> Self {
        Self {
            variant: liana_ui::Variant::Liana,
            datadir_path: LianaDirectory::new(std::path::PathBuf::new()),
            network: Network::Bitcoin,
            last_poll_at_startup: None,
            daemon_cache: DaemonCache::default(),
            fiat_price: None,
            feerate_estimate: None,
            pane_size: Cell::new(iced::window::Settings::default().size),
            sidebar_collapsed: false,
        }
    }
}

impl Cache {
    pub fn blockheight(&self) -> i32 {
        self.daemon_cache.blockheight
    }

    pub fn coins(&self) -> &[Coin] {
        &self.daemon_cache.coins
    }

    pub fn rescan_progress(&self) -> Option<f64> {
        self.daemon_cache.rescan_progress
    }

    pub fn sync_progress(&self) -> f64 {
        self.daemon_cache.sync_progress
    }

    pub fn last_poll_timestamp(&self) -> Option<u32> {
        self.daemon_cache.last_poll_timestamp
    }

    /// Talia: why the vault's node cannot be reached, while the vault is open
    /// without it (decided 2026-11-30).
    pub fn node_unreachable(&self) -> Option<&str> {
        self.daemon_cache.node_unreachable.as_deref()
    }

    /// The vault's sync status. Talia: a vault open without its node shows what it
    /// last knew as it is, with the notice over every page, rather than a sync
    /// that cannot progress (decided 2026-11-30).
    pub fn sync_status(&self, daemon_backend: DaemonBackend) -> SyncStatus {
        if self.node_unreachable().is_some() {
            return SyncStatus::Synced;
        }
        sync_status(
            daemon_backend,
            self.blockheight(),
            self.sync_progress(),
            self.last_poll_timestamp(),
            self.last_poll_at_startup,
        )
    }
}

/// The cache for dynamic daemon data.
#[derive(Debug, Clone)]
pub struct DaemonCache {
    pub blockheight: i32,
    pub coins: Vec<Coin>,
    pub rescan_progress: Option<f64>,
    pub sync_progress: f64,
    /// The most recent `last_poll_timestamp`.
    pub last_poll_timestamp: Option<u32>,
    pub last_tick: std::time::Instant,
    /// Talia: why the vault's node cannot be reached, while the vault is open
    /// without it.
    pub node_unreachable: Option<String>,
}

/// only used for tests.
impl std::default::Default for DaemonCache {
    fn default() -> Self {
        Self {
            blockheight: 0,
            coins: Vec::new(),
            rescan_progress: None,
            sync_progress: 1.0,
            last_poll_timestamp: None,
            last_tick: Instant::now(),
            node_unreachable: None,
        }
    }
}

/// Get the coins that should be cached.
pub async fn coins_to_cache(
    daemon: Arc<dyn Daemon + Sync + Send>,
) -> Result<ListCoinsResult, DaemonError> {
    daemon
        .list_coins(&[CoinStatus::Unconfirmed, CoinStatus::Confirmed], &[])
        .await
}

/// Represents a fiat price fetched from the API together with the request that was used to fetch it.
#[derive(Debug, Clone)]
pub struct FiatPrice {
    pub res: Result<GetPriceResult, PriceApiError>, // also store error in case we want to display it to user
    pub request: FiatPriceRequest,
}

impl FiatPrice {
    pub fn source(&self) -> PriceSource {
        self.request.source
    }

    pub fn currency(&self) -> Currency {
        self.request.currency
    }

    pub fn requested_at(&self) -> Instant {
        self.request.instant
    }
}

/// Represents a fiat price request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FiatPriceRequest {
    pub source: PriceSource,
    pub currency: Currency,
    pub instant: Instant,
}

impl FiatPriceRequest {
    pub fn new(source: PriceSource, currency: Currency) -> Self {
        Self {
            source,
            currency,
            instant: Instant::now(),
        }
    }

    /// Sends the request using the default client for the given source.
    pub async fn send_default(self) -> FiatPrice {
        let client = PriceClient::default_from_source(self.source);
        FiatPrice {
            res: client.get_price(self.currency).await,
            request: self,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::node::NodeType;

    #[test]
    fn a_vault_open_without_its_node_shows_what_it_last_knew() {
        let backend = DaemonBackend::EmbeddedLianad(Some(NodeType::Bitcoind));
        let mut cache = Cache::default();
        cache.daemon_cache.blockheight = 200;
        cache.daemon_cache.sync_progress = 0.0;
        cache.last_poll_at_startup = Some(1_700_000_000);
        cache.daemon_cache.last_poll_timestamp = Some(1_700_000_000);
        assert_eq!(
            cache.sync_status(backend.clone()),
            SyncStatus::BlockchainSync(0.0)
        );

        cache.daemon_cache.node_unreachable = Some("Connection refused".to_string());
        assert_eq!(cache.node_unreachable(), Some("Connection refused"));
        assert_eq!(cache.sync_status(backend.clone()), SyncStatus::Synced);

        // Once the node answers again, the first poll is awaited as at startup.
        cache.daemon_cache.node_unreachable = None;
        cache.daemon_cache.sync_progress = 1.0;
        assert_eq!(cache.sync_status(backend), SyncStatus::LatestWalletSync);
    }
}
