use lianad::{
    bip329::Labels,
    commands::{
        CoinStatus, CommandError, CreateRecoveryWarning, LabelItem, UpdateDerivIndexesResult,
    },
    config::{BitcoinBackend, Config},
    electrum_client::{self, ElectrumApi},
    DaemonControl, DaemonHandle, StartupError,
};
use std::sync::LazyLock;
use std::{
    collections::{HashMap, HashSet},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc, Arc,
    },
    thread::{self, ThreadId},
    time::{Duration, Instant},
};
use tokio::sync::Mutex;

use super::{
    model::*,
    node,
    stand_in::{self, StandInNode},
    Daemon, DaemonBackend, DaemonError,
};
use crate::dir::LianaDirectory;
use async_trait::async_trait;
use liana::miniscript::bitcoin::{
    address, bip32::ChildNumber, psbt::Psbt, Address, Network, OutPoint, Txid,
};

/// Talia: how long a stop waits for the engine before it finishes in the
/// background (decided 2026-11-30). An engine whose node went away mid-update
/// may only stop once the node answers again, and the app must not hang on it.
const STOP_WAIT: Duration = Duration::from_secs(5);

/// Talia: how often a vault open with an Electrum server checks it still
/// answers. A node on this computer or the network is checked at every refresh.
const ELECTRUM_CHECK_EVERY: Duration = Duration::from_secs(30);

/// Talia: seconds a check of an Electrum server waits for its answer. A
/// Bitcoin Core node gets the engine's own three seconds.
const ELECTRUM_CHECK_TIMEOUT: u8 = 10;

/// Talia: a Bitcoin Core node that just answered is not asked again before
/// this. Every call that reaches the node is checked first, as the engine's
/// own calls wait a minute on a node that went away, then end the app.
const BITCOIND_CHECKED_FOR: Duration = Duration::from_secs(2);

/// Talia: a node that does not answer is asked once more after this pause, so a
/// moment's hiccup does not close the vault's connection.
const NODE_CHECK_AGAIN_AFTER: Duration = Duration::from_secs(1);

/// Talia: what Reconnect says while the engine that lost the node still stops.
const STILL_STOPPING: &str = "The last connection to the node is still closing.";

pub struct EmbeddedDaemon {
    config: Config,
    handle: Mutex<Option<DaemonHandle>>,
    link: NodeLink,
}

/// Talia: how the vault reaches its node (decided 2026-11-30). While the node
/// cannot be reached the vault runs on its own data with a stand-in node (see
/// `stand_in`), and Reconnect, or the app's own retries, open it with the node
/// again.
#[derive(Default)]
struct NodeLink {
    /// The vault runs the node Talia Desktop starts itself.
    managed_node: bool,
    /// Why the node cannot be reached, while the vault runs without it.
    unreachable: std::sync::Mutex<Option<String>>,
    /// The stand-in the vault runs with meanwhile.
    stand_in: std::sync::Mutex<Option<StandInNode>>,
    /// One change of node at a time.
    busy: AtomicBool,
    /// One check of the node at a time: a second one waits for the first, so
    /// nothing goes on to ask a node that just went away.
    checking: Mutex<()>,
    /// Engines still stopping in the background. Reconnect waits for them: two
    /// engines updating the vault at once could store a coin twice.
    retiring: Arc<AtomicUsize>,
    last_check: std::sync::Mutex<Option<Instant>>,
}

/// Talia: a start that failed on the node, not on the vault: the node is away,
/// refuses the login, runs another network or version, or lost the vault's
/// watch-only wallet. The vault can open without it (decided 2026-11-30).
pub fn node_error(e: &StartupError) -> bool {
    matches!(e, StartupError::Bitcoind(_) | StartupError::Electrum(_))
}

/// Talia: open the vault on its own data, with a stand-in node.
fn open_offline(config: &Config) -> Result<(DaemonHandle, StandInNode), DaemonError> {
    prepare_for_stand_in(config);
    let stand_in = StandInNode::start(config)
        .map_err(|e| DaemonError::Unexpected(format!("Stand-in node: {e}")))?;
    let handle = DaemonHandle::start_default(stand_in.daemon_config(config), false)
        .map_err(DaemonError::Start)?;
    if let DaemonHandle::Controller { control, .. } = &handle {
        stand_in.set_tip_height(control.get_info().block_height);
    }
    Ok((handle, stand_in))
}

/// Talia: on Windows the engine opens a vault with a node only next to the
/// node's watch-only wallet folder. An Electrum vault never had one, so it gets
/// an empty one to open with the stand-in; nothing else reads it.
fn prepare_for_stand_in(config: &Config) {
    if !cfg!(windows) || matches!(config.bitcoin_backend, Some(BitcoinBackend::Bitcoind(_))) {
        return;
    }
    if let Some(dir) = config.data_directory() {
        let path = dir.lianad_watchonly_wallet_path();
        if !path.exists() {
            if let Err(e) = std::fs::create_dir_all(&path) {
                tracing::warn!("Creating '{}': {}", path.display(), e);
            }
        }
    }
}

/// Talia: stop an engine in the background, then drop the stand-in it ran
/// with. Waits up to `wait` for it.
fn retire(
    handle: DaemonHandle,
    stand_in: Option<StandInNode>,
    retiring: &Arc<AtomicUsize>,
    wait: Duration,
) {
    retiring.fetch_add(1, Ordering::SeqCst);
    let counter = retiring.clone();
    let (stopped, wait_for_stop) = mpsc::channel();
    thread::Builder::new()
        .name("Talia engine stop".to_string())
        .spawn(move || {
            stop_engine(handle);
            drop(stand_in);
            counter.fetch_sub(1, Ordering::SeqCst);
            let _ = stopped.send(());
        })
        .expect("Spawning a thread must never fail.");
    if !wait.is_zero() && wait_for_stop.recv_timeout(wait).is_err() {
        tracing::warn!("The internal daemon is still stopping, it finishes in the background.");
    }
}

/// Talia: the pollers of engines the app let go of (decided 2026-11-30). One
/// that was asking a node when the node went away keeps asking for a minute,
/// then the engine gives up with a panic. That panic ends only its own thread:
/// the app opened the vault without the node meanwhile.
static RETIRED_POLLERS: LazyLock<std::sync::Mutex<HashSet<ThreadId>>> =
    LazyLock::new(Default::default);

fn retired_pollers() -> std::sync::MutexGuard<'static, HashSet<ThreadId>> {
    RETIRED_POLLERS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Talia: whether the current thread is the poller of an engine the app let
/// go of. The app's panic hook lets such a thread end on its own.
pub fn is_retired_poller() -> bool {
    retired_pollers().contains(&thread::current().id())
}

/// Talia: stop an engine without counting on its poller: one stuck asking a
/// node that went away ends on its own, and nothing waits on it but the thread
/// that stops it.
fn stop_engine(handle: DaemonHandle) {
    match handle {
        DaemonHandle::Controller {
            poller_sender,
            poller_handle,
            control,
        } => {
            let poller = poller_handle.thread().id();
            retired_pollers().insert(poller);
            // Without anyone left to talk to it, the poller stops at its next wait.
            drop(control);
            drop(poller_sender);
            if poller_handle.join().is_err() {
                tracing::warn!("The poller of a stopped engine ended on a node that went away.");
            } else {
                tracing::info!("Bitcoin poller stopped.");
            }
            retired_pollers().remove(&poller);
        }
        server => {
            if let Err(e) = server.stop() {
                tracing::warn!("Internal daemon failed to stop: {}", e);
            }
        }
    }
}

/// Talia: whether the node answers, asked twice before it counts as gone.
fn node_answers(backend: &BitcoinBackend) -> Result<(), String> {
    ask_node(backend).or_else(|_| {
        thread::sleep(NODE_CHECK_AGAIN_AFTER);
        ask_node(backend)
    })
}

/// Talia: ask the node, as the engine asks when it starts.
fn ask_node(backend: &BitcoinBackend) -> Result<(), String> {
    match backend {
        BitcoinBackend::Bitcoind(config) => {
            lianad::BitcoinD::new(config, "talia_node_check".to_string())
                .map(|_| ())
                .map_err(|e| e.to_string())
        }
        BitcoinBackend::Electrum(config) => {
            let check = electrum_client::Config::builder()
                .retry(0)
                .validate_domain(config.validate_domain)
                .timeout(Some(ELECTRUM_CHECK_TIMEOUT))
                .build();
            electrum_client::Client::from_config(&config.addr, check)
                .and_then(|client| client.ping())
                .map_err(|e| e.to_string())
        }
    }
}

impl EmbeddedDaemon {
    /// Start the vault's engine with its node. Fails when the node cannot be
    /// reached.
    pub fn start(config: Config) -> Result<EmbeddedDaemon, DaemonError> {
        let handle =
            DaemonHandle::start_default(config.clone(), false).map_err(DaemonError::Start)?;
        Ok(Self::new(config, handle, None, None))
    }

    /// Talia: start with the node or, when it cannot be reached and the vault
    /// has its own data, without it (decided 2026-11-30). A failure that is not
    /// the node's, or a vault that never opened, fails as before.
    pub fn start_or_offline(config: Config) -> Result<EmbeddedDaemon, DaemonError> {
        Self::start(config.clone()).or_else(|e| Self::offline_after(config, e))
    }

    /// Talia: after `e` from starting with the node, open without it where
    /// [`Self::start_or_offline`] would; any other failure is returned as it
    /// came (decided 2026-11-30). For a start that first tries other public
    /// servers.
    pub fn offline_after(config: Config, e: DaemonError) -> Result<EmbeddedDaemon, DaemonError> {
        match e {
            DaemonError::Start(e) if node_error(&e) && stand_in::vault_has_database(&config) => {
                tracing::warn!(
                    "The vault's node cannot be reached, opening without it: {}",
                    e
                );
                let reason = e.to_string();
                Self::start_offline(config, reason).map_err(|offline| {
                    tracing::error!("Could not open the vault without its node: {}", offline);
                    DaemonError::Start(e)
                })
            }
            e => Err(e),
        }
    }

    /// Talia: open the vault on its own data, its node being away for `reason`.
    pub fn start_offline(config: Config, reason: String) -> Result<EmbeddedDaemon, DaemonError> {
        let (handle, stand_in) = open_offline(&config)?;
        Ok(Self::new(config, handle, Some(stand_in), Some(reason)))
    }

    /// Talia: mark a vault that runs the node Talia Desktop starts itself.
    pub fn with_managed_node(mut self, managed_node: bool) -> Self {
        self.link.managed_node = managed_node;
        self
    }

    fn new(
        config: Config,
        handle: DaemonHandle,
        stand_in: Option<StandInNode>,
        unreachable: Option<String>,
    ) -> Self {
        let link = NodeLink {
            unreachable: std::sync::Mutex::new(unreachable),
            stand_in: std::sync::Mutex::new(stand_in),
            ..Default::default()
        };
        Self {
            handle: Mutex::new(Some(handle)),
            config,
            link,
        }
    }

    pub async fn command<T, F>(&self, method: F) -> Result<T, DaemonError>
    where
        F: FnOnce(&mut DaemonControl) -> Result<T, DaemonError>,
    {
        match self.handle.lock().await.as_mut() {
            Some(DaemonHandle::Controller { control, .. }) => method(control),
            Some(_) => unreachable!("No lianad rpc server must be started"),
            None => Err(DaemonError::DaemonStopped),
        }
    }

    /// Talia: have a Bitcoin Core node that never saw this vault look for its
    /// transactions since `t` (decided 2026-12-26). A node that is not there
    /// yet finds them as it catches up.
    pub async fn look_for_history(&self, t: u32) -> Result<(), DaemonError> {
        self.command(|daemon| match daemon.start_rescan(t) {
            Ok(()) | Err(CommandError::InsaneRescanTimestamp(_)) => Ok(()),
            Err(e) => Err(DaemonError::Unexpected(e.to_string())),
        })
        .await
    }

    fn set_unreachable(&self, reason: Option<String>) {
        if let Ok(mut unreachable) = self.link.unreachable.lock() {
            *unreachable = reason;
        }
    }

    /// Talia: what needs the node fails at once while it is away, with words
    /// the user can act on, rather than after the engine's own long wait.
    fn needs_node(&self) -> Result<(), DaemonError> {
        match self.node_unreachable() {
            Some(reason) => Err(DaemonError::NodeUnreachable(reason)),
            None => Ok(()),
        }
    }

    /// Talia: the node stopped answering while the vault was open with it. Open
    /// the vault on its own data, and stop the engine that used the node in
    /// the background: it may wait for the node to answer before it stops.
    async fn go_offline(&self, reason: String) {
        if self.link.busy.swap(true, Ordering::SeqCst) {
            return;
        }
        let online = {
            let mut handle = self.handle.lock().await;
            match open_offline(&self.config) {
                Ok((offline, stand_in)) => {
                    if let Ok(mut current) = self.link.stand_in.lock() {
                        *current = Some(stand_in);
                    }
                    self.set_unreachable(Some(reason));
                    handle.replace(offline)
                }
                Err(e) => {
                    tracing::error!("Could not open the vault without its node: {}", e);
                    None
                }
            }
        };
        if let Some(online) = online {
            retire(online, None, &self.link.retiring, Duration::ZERO);
        }
        self.link.busy.store(false, Ordering::SeqCst);
    }

    async fn try_reconnect(&self) -> Result<(), DaemonError> {
        if self.link.retiring.load(Ordering::SeqCst) > 0 {
            return Err(DaemonError::NodeUnreachable(STILL_STOPPING.to_string()));
        }
        let config = self.config.clone();
        let started =
            tokio::task::spawn_blocking(move || DaemonHandle::start_default(config, false))
                .await
                .map_err(|e| DaemonError::Unexpected(e.to_string()))?;
        match started {
            Ok(online) => {
                let offline = self.handle.lock().await.replace(online);
                let stand_in = self.link.stand_in.lock().ok().and_then(|mut s| s.take());
                self.set_unreachable(None);
                if let Some(offline) = offline {
                    retire(offline, stand_in, &self.link.retiring, STOP_WAIT);
                }
                tracing::info!("The vault's node answers again.");
                Ok(())
            }
            Err(e) if node_error(&e) => {
                let reason = e.to_string();
                self.set_unreachable(Some(reason.clone()));
                Err(DaemonError::NodeUnreachable(reason))
            }
            Err(e) => Err(DaemonError::Start(e)),
        }
    }

    /// Only for tests: every method the engine asked the stand-in node for.
    #[cfg(test)]
    fn stand_in_calls(&self) -> Vec<String> {
        self.link
            .stand_in
            .lock()
            .ok()
            .and_then(|s| s.as_ref().map(|s| s.calls()))
            .unwrap_or_default()
    }
}

impl<T> From<std::sync::PoisonError<T>> for DaemonError {
    fn from(value: std::sync::PoisonError<T>) -> Self {
        DaemonError::Unexpected(format!("Daemon panic: {value}"))
    }
}

impl std::fmt::Debug for EmbeddedDaemon {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DaemonHandle").finish()
    }
}

#[async_trait]
impl Daemon for EmbeddedDaemon {
    fn backend(&self) -> DaemonBackend {
        let node_type = self
            .config
            .bitcoin_backend
            .as_ref()
            .map(node::NodeType::from);
        DaemonBackend::EmbeddedLianad(node_type)
    }

    fn config(&self) -> Option<&Config> {
        Some(&self.config)
    }

    fn node_unreachable(&self) -> Option<String> {
        self.link
            .unreachable
            .lock()
            .ok()
            .and_then(|reason| reason.clone())
    }

    fn managed_node(&self) -> bool {
        self.link.managed_node
    }

    async fn check_node(&self) -> Result<(), DaemonError> {
        let _checking = self.link.checking.lock().await;
        if self.node_unreachable().is_some() || self.link.busy.load(Ordering::SeqCst) {
            return Ok(());
        }
        let Some(backend) = self.config.bitcoin_backend.clone() else {
            return Ok(());
        };
        let checked_for = match backend {
            BitcoinBackend::Electrum(_) => ELECTRUM_CHECK_EVERY,
            BitcoinBackend::Bitcoind(_) => BITCOIND_CHECKED_FOR,
        };
        if let Ok(last_check) = self.link.last_check.lock() {
            if last_check.is_some_and(|at| at.elapsed() < checked_for) {
                return Ok(());
            }
        }
        let answer = tokio::task::spawn_blocking(move || node_answers(&backend)).await;
        match answer {
            Ok(Err(reason)) => {
                tracing::warn!("The vault's node stopped answering: {}", reason);
                self.go_offline(reason).await;
            }
            _ => {
                if let Ok(mut last_check) = self.link.last_check.lock() {
                    *last_check = Some(Instant::now());
                }
            }
        }
        Ok(())
    }

    async fn reconnect_node(&self) -> Result<(), DaemonError> {
        if self.node_unreachable().is_none() || self.link.busy.swap(true, Ordering::SeqCst) {
            return Ok(());
        }
        let res = self.try_reconnect().await;
        self.link.busy.store(false, Ordering::SeqCst);
        res
    }

    async fn is_alive(
        &self,
        _datadir: &LianaDirectory,
        _network: Network,
    ) -> Result<(), DaemonError> {
        let mut handle = self.handle.lock().await;
        if let Some(h) = handle.as_ref() {
            if h.is_alive() {
                return Ok(());
            }
        }
        // if the daemon poller is not alive, we try to terminate it to fetch the error.
        if let Some(h) = handle.take() {
            h.stop()
                .map_err(|e| DaemonError::Unexpected(e.to_string()))?;
        }
        Ok(())
    }

    async fn stop(&self) -> Result<(), DaemonError> {
        let handle = self.handle.lock().await.take();
        // Talia: the stand-in is dropped only after the engine that asks it
        // stopped, and a stop that waits for an absent node finishes in the
        // background (decided 2026-11-30).
        let stand_in = self.link.stand_in.lock().ok().and_then(|mut s| s.take());
        if let Some(h) = handle {
            retire(h, stand_in, &self.link.retiring, STOP_WAIT);
        }
        Ok(())
    }

    async fn get_info(&self) -> Result<GetInfoResult, DaemonError> {
        // Talia: the engine asks a Bitcoin Core node for its sync here.
        self.check_node().await?;
        self.command(|daemon| Ok(daemon.get_info())).await
    }

    async fn check_rbf(&self, txid: Txid) -> Result<CheckRbfResult, DaemonError> {
        self.command(|daemon| Ok(daemon.check_rbf(&txid))).await
    }

    async fn get_new_address(&self) -> Result<GetAddressResult, DaemonError> {
        self.command(|daemon| Ok(daemon.get_new_address())).await
    }

    async fn list_revealed_addresses(
        &self,
        is_change: bool,
        exclude_used: bool,
        limit: usize,
        start_index: Option<ChildNumber>,
    ) -> Result<ListRevealedAddressesResult, DaemonError> {
        self.command(|daemon| {
            daemon
                .list_revealed_addresses(is_change, exclude_used, limit, start_index)
                .map_err(|e| DaemonError::Unexpected(e.to_string()))
        })
        .await
    }

    async fn update_deriv_indexes(
        &self,
        receive: Option<u32>,
        change: Option<u32>,
    ) -> Result<UpdateDerivIndexesResult, DaemonError> {
        self.command(|daemon| {
            daemon
                .update_deriv_indexes(receive, change)
                .map_err(|e| DaemonError::Unexpected(e.to_string()))
        })
        .await
    }

    async fn list_coins(
        &self,
        statuses: &[CoinStatus],
        outpoints: &[OutPoint],
    ) -> Result<ListCoinsResult, DaemonError> {
        self.command(|daemon| Ok(daemon.list_coins(statuses, outpoints)))
            .await
    }

    async fn list_spend_txs(&self) -> Result<ListSpendResult, DaemonError> {
        self.command(|daemon| {
            daemon
                .list_spend(None)
                .map_err(|e| DaemonError::Unexpected(e.to_string()))
        })
        .await
    }

    async fn list_confirmed_txs(
        &self,
        start: u32,
        end: u32,
        limit: u64,
    ) -> Result<ListTransactionsResult, DaemonError> {
        self.command(|daemon| Ok(daemon.list_confirmed_transactions(start, end, limit)))
            .await
    }

    async fn list_txs(&self, txids: &[Txid]) -> Result<ListTransactionsResult, DaemonError> {
        self.command(|daemon| Ok(daemon.list_transactions(txids)))
            .await
    }

    async fn create_spend_tx(
        &self,
        coins_outpoints: &[OutPoint],
        destinations: &HashMap<Address<address::NetworkUnchecked>, u64>,
        feerate_vb: u64,
        change_address: Option<Address<address::NetworkUnchecked>>,
    ) -> Result<CreateSpendResult, DaemonError> {
        // Talia: a draft asks the node for its tip and mempool, so make sure it is
        // there first (decided 2026-11-30).
        self.check_node().await?;
        self.command(|daemon| {
            daemon
                .create_spend(destinations, coins_outpoints, feerate_vb, change_address)
                .map_err(|e| DaemonError::Unexpected(e.to_string()))
        })
        .await
    }

    async fn rbf_psbt(
        &self,
        txid: &Txid,
        is_cancel: bool,
        feerate_vb: Option<u64>,
    ) -> Result<CreateSpendResult, DaemonError> {
        // Talia: a replacement's fee depends on what the node's mempool holds.
        self.check_node().await?;
        self.needs_node()?;
        self.command(|daemon| {
            daemon
                .rbf_psbt(txid, is_cancel, feerate_vb)
                .map_err(|e| DaemonError::Unexpected(e.to_string()))
        })
        .await
    }

    async fn update_spend_tx(&self, psbt: &Psbt) -> Result<(), DaemonError> {
        self.command(|daemon| {
            daemon
                .update_spend(psbt.clone())
                .map_err(|e| DaemonError::Unexpected(e.to_string()))
        })
        .await
    }

    async fn delete_spend_tx(&self, txid: &Txid) -> Result<(), DaemonError> {
        self.command(|daemon| {
            daemon.delete_spend(txid);
            Ok(())
        })
        .await
    }

    async fn broadcast_spend_tx(&self, txid: &Txid) -> Result<(), DaemonError> {
        self.check_node().await?;
        self.needs_node()?;
        self.command(|daemon| {
            daemon
                .broadcast_spend(txid)
                .map_err(|e| DaemonError::Unexpected(e.to_string()))
        })
        .await
    }

    async fn start_rescan(&self, t: u32) -> Result<(), DaemonError> {
        self.check_node().await?;
        self.needs_node()?;
        self.command(|daemon| {
            daemon
                .start_rescan(t)
                .map_err(|e| DaemonError::Unexpected(e.to_string()))
        })
        .await
    }

    async fn create_recovery(
        &self,
        address: Address<address::NetworkUnchecked>,
        coins_outpoints: &[OutPoint],
        feerate_vb: u64,
        sequence: Option<u16>,
    ) -> Result<(Psbt, Vec<CreateRecoveryWarning>), DaemonError> {
        self.check_node().await?;
        self.command(|daemon| {
            daemon
                .create_recovery(address, coins_outpoints, feerate_vb, sequence)
                .map(|res| (res.psbt, res.warnings))
                .map_err(|e| DaemonError::Unexpected(e.to_string()))
        })
        .await
    }

    async fn get_labels(
        &self,
        items: &HashSet<LabelItem>,
    ) -> Result<HashMap<String, String>, DaemonError> {
        self.command(|daemon| Ok(daemon.get_labels(items).labels))
            .await
    }

    async fn update_labels(
        &self,
        items: &HashMap<LabelItem, Option<String>>,
    ) -> Result<(), DaemonError> {
        self.command(|daemon| {
            daemon.update_labels(items);
            Ok(())
        })
        .await
    }

    async fn get_labels_bip329(&self, offset: u32, limit: u32) -> Result<Labels, DaemonError> {
        self.command(|daemon| Ok(daemon.get_labels_bip329(offset, limit).labels))
            .await
    }
}

/// Talia: a test vault with an earlier sync's data in its database, for the
/// tests of a vault open without its node (decided 2026-11-30).
#[cfg(test)]
pub(crate) mod test_vault {
    use std::{net::TcpListener, path::Path, str::FromStr};

    use liana::{
        descriptors::LianaDescriptor,
        miniscript::bitcoin::{
            absolute, consensus::serialize, hashes::Hash, secp256k1, transaction::Version, Amount,
            Transaction, TxIn, TxOut,
        },
    };
    use lianad::{
        config::{BitcoinConfig, BitcoindRpcAuth, ElectrumConfig},
        datadir::DataDirectory,
    };

    use super::*;

    pub const DESCRIPTOR: &str = "wsh(or_d(pk([8a550171/48'/1'/0'/2']tpubDFnCs5ZaCqopaNhgLCiXAwbkaBdcnuMt1VFoPsRpUrpidyvzG67MYjkfxw6HnTBhHqeU3xw2ioNBVcWY3jXwGhSyppEQvtn38GsL7RH1eef/<0;1>/*),and_v(v:pkh([8a550171/48'/1'/0'/2']tpubDFnCs5ZaCqopaNhgLCiXAwbkaBdcnuMt1VFoPsRpUrpidyvzG67MYjkfxw6HnTBhHqeU3xw2ioNBVcWY3jXwGhSyppEQvtn38GsL7RH1eef/<2;3>/*),older(52596))))#jz5sm0xn";
    pub const TIP_HEIGHT: i32 = 200;
    pub const LAST_POLL: u32 = 1_700_000_000;
    pub const COIN_SAT: u64 = 100_000;

    /// An address nothing listens on.
    pub fn closed_port() -> std::net::SocketAddr {
        TcpListener::bind("127.0.0.1:0")
            .and_then(|listener| listener.local_addr())
            .expect("a free port")
    }

    pub fn electrum_away() -> BitcoinBackend {
        BitcoinBackend::Electrum(ElectrumConfig {
            addr: format!("tcp://{}", closed_port()),
            validate_domain: false,
        })
    }

    pub fn bitcoind_away(dir: &Path) -> BitcoinBackend {
        BitcoinBackend::Bitcoind(lianad::config::BitcoindConfig {
            rpc_auth: BitcoindRpcAuth::CookieFile(dir.join("no-node").join(".cookie")),
            addr: closed_port(),
        })
    }

    pub fn config(data_dir: &Path, backend: BitcoinBackend) -> Config {
        Config::new(
            BitcoinConfig {
                network: Network::Regtest,
                poll_interval_secs: Duration::from_secs(30),
            },
            Some(backend),
            log::LevelFilter::Off,
            LianaDescriptor::from_str(DESCRIPTOR).expect("descriptor"),
            DataDirectory::new(data_dir.to_path_buf()),
        )
    }

    fn db(config: &Config) -> rusqlite::Connection {
        rusqlite::Connection::open(
            config
                .data_directory()
                .expect("data directory")
                .sqlite_db_file_path(),
        )
        .expect("database")
    }

    /// Create the vault's database as a first opening with a node does, then put
    /// in it a confirmed coin, a tip and a last poll, as later syncs would have.
    /// Returns the coin's transaction id.
    pub fn create(config: &Config) -> Txid {
        let node = StandInNode::start_creating(config).expect("stand-in");
        let handle =
            DaemonHandle::start_default(node.daemon_config(config), false).expect("first opening");
        handle.stop().expect("stop");
        drop(node);

        let secp = secp256k1::Secp256k1::verification_only();
        let address = config
            .main_descriptor
            .receive_descriptor()
            .derive(ChildNumber::from_normal_idx(0).expect("index"), &secp)
            .address(Network::Regtest);
        let tx = Transaction {
            version: Version::TWO,
            lock_time: absolute::LockTime::ZERO,
            input: vec![TxIn {
                previous_output: OutPoint::new(Txid::from_byte_array([7; 32]), 0),
                ..Default::default()
            }],
            output: vec![TxOut {
                value: Amount::from_sat(COIN_SAT),
                script_pubkey: address.script_pubkey(),
            }],
        };
        let txid = tx.compute_txid();
        let db = db(config);
        db.execute(
            "UPDATE tip SET blockheight = ?1, blockhash = ?2",
            rusqlite::params![TIP_HEIGHT, [9u8; 32].to_vec()],
        )
        .expect("tip");
        db.execute(
            "UPDATE wallets SET last_poll_timestamp = ?1",
            rusqlite::params![LAST_POLL],
        )
        .expect("last poll");
        db.execute(
            "INSERT INTO transactions (txid, tx, num_inputs, num_outputs, is_coinbase) \
             VALUES (?1, ?2, 1, 1, 0)",
            rusqlite::params![txid[..].to_vec(), serialize(&tx)],
        )
        .expect("transaction");
        db.execute(
            "INSERT INTO coins (wallet_id, blockheight, blocktime, txid, vout, amount_sat, \
             derivation_index, is_change, is_immature) VALUES (1, 150, ?1, ?2, 0, ?3, 0, 0, 0)",
            rusqlite::params![LAST_POLL - 1_000, txid[..].to_vec(), COIN_SAT],
        )
        .expect("coin");
        txid
    }

    /// What the vault knows of the chain: its tip, its last poll and its coins.
    pub type ChainState = (
        i32,
        Option<u32>,
        Vec<(Vec<u8>, Option<i32>, Option<Vec<u8>>)>,
    );

    pub fn chain_state(config: &Config) -> ChainState {
        let db = db(config);
        let tip = db
            .query_row("SELECT blockheight FROM tip", [], |row| row.get(0))
            .expect("tip");
        let last_poll = db
            .query_row("SELECT last_poll_timestamp FROM wallets", [], |row| {
                row.get(0)
            })
            .expect("last poll");
        let mut coins = db
            .prepare("SELECT txid, blockheight, spend_txid FROM coins ORDER BY id")
            .expect("coins");
        let coins = coins
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .expect("coins")
            .collect::<Result<Vec<_>, _>>()
            .expect("coins");
        (tip, last_poll, coins)
    }

    pub fn saved_drafts(config: &Config) -> i64 {
        db(config)
            .query_row("SELECT COUNT(*) FROM spend_transactions", [], |row| {
                row.get(0)
            })
            .expect("drafts")
    }
}

#[cfg(test)]
mod tests {
    use std::str::FromStr;

    use liana::{miniscript::bitcoin::secp256k1, temp_dir::TempDir};

    use super::{test_vault::*, *};

    /// What an engine waiting for its node to catch up asks it. An engine that
    /// polled the vault's coins would ask more (`listsinceblock` first).
    const WAITING_ENGINE_CALLS: [&str; 7] = [
        "echo",
        "getnetworkinfo",
        "getblockchaininfo",
        "listwallets",
        "listdescriptors",
        "getblockhash",
        "getblockheader",
    ];

    fn destination() -> Address<address::NetworkUnchecked> {
        let config = config(std::path::Path::new("/unused"), electrum_away());
        let secp = secp256k1::Secp256k1::verification_only();
        let address = config
            .main_descriptor
            .receive_descriptor()
            .derive(ChildNumber::from_normal_idx(7).unwrap(), &secp)
            .address(Network::Regtest);
        Address::from_str(&address.to_string()).unwrap()
    }

    #[tokio::test]
    async fn a_vault_opens_without_its_node_and_its_chain_data_stays() {
        let dir = TempDir::new();
        let config = config(dir.path(), electrum_away());
        let txid = create(&config);
        let before = chain_state(&config);

        let daemon = EmbeddedDaemon::start_or_offline(config.clone()).unwrap();
        assert!(daemon.node_unreachable().is_some());

        // The vault shows what it last knew.
        let info = daemon.get_info().await.unwrap();
        assert_eq!(info.block_height, TIP_HEIGHT);
        assert_eq!(info.last_poll_timestamp, Some(LAST_POLL));
        let coins = daemon.list_coins(&[], &[]).await.unwrap().coins;
        assert_eq!(coins.len(), 1);
        assert_eq!(coins[0].amount.to_sat(), COIN_SAT);

        // New addresses, drafts and labels keep working.
        assert_eq!(
            u32::from(daemon.get_new_address().await.unwrap().derivation_index),
            1
        );
        let outpoint = OutPoint::new(txid, 0);
        let spend = daemon
            .create_spend_tx(
                &[outpoint],
                &HashMap::from([(destination(), 50_000)]),
                2,
                None,
            )
            .await
            .unwrap();
        let CreateSpendResult::Success { psbt, .. } = spend else {
            panic!("no draft: {:?}", spend);
        };
        // No recent block is known, so no anti fee sniping height.
        assert_eq!(psbt.unsigned_tx.lock_time.to_consensus_u32(), 0);
        daemon.update_spend_tx(&psbt).await.unwrap();
        assert_eq!(daemon.list_spend_txs().await.unwrap().spend_txs.len(), 1);
        daemon
            .update_labels(&HashMap::from([(
                LabelItem::Txid(txid),
                Some("Rent".to_string()),
            )]))
            .await
            .unwrap();

        // What needs the node fails at once, with words the user can act on.
        let draft = psbt.unsigned_tx.compute_txid();
        assert!(matches!(
            daemon.broadcast_spend_tx(&draft).await,
            Err(DaemonError::NodeUnreachable(_))
        ));
        assert!(matches!(
            daemon.rbf_psbt(&draft, true, None).await,
            Err(DaemonError::NodeUnreachable(_))
        ));
        assert!(matches!(
            daemon.start_rescan(LAST_POLL).await,
            Err(DaemonError::NodeUnreachable(_))
        ));

        // Give the engine's poller time for its first look at the node.
        tokio::time::sleep(Duration::from_millis(500)).await;
        let calls = daemon.stand_in_calls();
        daemon.stop().await.unwrap();

        assert!(calls.iter().any(|call| call == "getblockchaininfo"));
        assert!(
            calls
                .iter()
                .all(|call| WAITING_ENGINE_CALLS.contains(&call.as_str())),
            "{:?}",
            calls
        );
        assert_eq!(chain_state(&config), before);
        assert_eq!(saved_drafts(&config), 1);
    }

    #[tokio::test]
    async fn a_bitcoind_vault_opens_without_its_node() {
        let dir = TempDir::new();
        let config = config(&dir.path().join("vault"), bitcoind_away(dir.path()));
        create(&config);
        let before = chain_state(&config);

        let daemon = EmbeddedDaemon::start_or_offline(config.clone()).unwrap();
        let reason = daemon.node_unreachable().unwrap();
        assert!(reason.contains("bitcoind"), "{}", reason);
        assert_eq!(daemon.get_info().await.unwrap().block_height, TIP_HEIGHT);
        assert_eq!(daemon.backend().node_type(), Some(node::NodeType::Bitcoind));
        // The vault's own settings stay as they are.
        assert_eq!(
            daemon
                .config()
                .unwrap()
                .bitcoin_backend
                .as_ref()
                .map(|b| format!("{b:?}")),
            config.bitcoin_backend.as_ref().map(|b| format!("{b:?}"))
        );
        daemon.stop().await.unwrap();
        assert_eq!(chain_state(&config), before);
    }

    #[test]
    fn a_bitcoind_vault_that_never_opened_needs_its_node() {
        // Its first opening creates the vault's watch-only wallet on the node, so
        // it cannot happen without it.
        let dir = TempDir::new();
        let config = config(&dir.path().join("vault"), bitcoind_away(dir.path()));
        assert!(matches!(
            EmbeddedDaemon::start_or_offline(config.clone()),
            Err(DaemonError::Start(StartupError::Bitcoind(_)))
        ));
        assert!(!stand_in::vault_has_database(&config));
        assert!(StandInNode::start(&config).is_err());
    }

    #[tokio::test]
    async fn an_electrum_vault_whose_first_opening_failed_opens_without_its_node() {
        // The engine creates an Electrum vault's database before it reaches the
        // server, and needs nothing else from it to open the vault later.
        let dir = TempDir::new();
        let config = config(dir.path(), electrum_away());
        let daemon = EmbeddedDaemon::start_or_offline(config.clone()).unwrap();
        assert!(daemon.node_unreachable().is_some());
        let info = daemon.get_info().await.unwrap();
        assert_eq!(info.block_height, 0);
        assert_eq!(info.last_poll_timestamp, None);
        daemon.stop().await.unwrap();
    }

    #[test]
    fn only_node_errors_open_a_vault_without_its_node() {
        assert!(!node_error(&StartupError::MissingBitcoindConfig));
        assert!(!node_error(&StartupError::DefaultDataDirNotFound));
        assert!(!node_error(&StartupError::DbMigrateBitcoinTxs("old")));
        let dir = TempDir::new();
        let config = config(dir.path(), electrum_away());
        let Err(e) = DaemonHandle::start_default(config, false) else {
            panic!("no node, no start");
        };
        assert!(node_error(&e));
    }

    #[tokio::test]
    async fn reconnect_opens_the_vault_with_its_node_and_a_lost_node_closes_it() {
        let dir = TempDir::new();
        let vault = config(dir.path(), electrum_away());
        create(&vault);
        let before = chain_state(&vault);

        // The vault's node: a node still catching up, enough to open the vault
        // with it and one that never changes its coins.
        let node = StandInNode::start(&vault).unwrap();
        node.set_down(true);
        let config = node.daemon_config(&vault);
        let daemon = EmbeddedDaemon::start_or_offline(config).unwrap();
        assert!(daemon.node_unreachable().is_some());

        // Still away: Reconnect leaves the vault open without it.
        assert!(matches!(
            daemon.reconnect_node().await,
            Err(DaemonError::NodeUnreachable(_))
        ));
        assert!(daemon.node_unreachable().is_some());

        // Back: Reconnect opens the vault with it.
        node.set_down(false);
        daemon.reconnect_node().await.unwrap();
        assert!(daemon.node_unreachable().is_none());
        assert_eq!(daemon.get_info().await.unwrap().block_height, TIP_HEIGHT);
        assert!(daemon.stand_in_calls().is_empty());

        // Away again while open: the next check opens the vault without it. (A
        // node that just answered is not asked again for two seconds.)
        node.set_down(true);
        *daemon.link.last_check.lock().unwrap() = None;
        daemon.check_node().await.unwrap();
        assert!(daemon.node_unreachable().is_some());
        assert_eq!(daemon.list_coins(&[], &[]).await.unwrap().coins.len(), 1);

        // Back again, once the engine that lost it stopped.
        node.set_down(false);
        for _ in 0..50 {
            if daemon.link.retiring.load(Ordering::SeqCst) == 0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        daemon.reconnect_node().await.unwrap();
        assert!(daemon.node_unreachable().is_none());
        daemon.stop().await.unwrap();
        assert_eq!(chain_state(&vault), before);
    }
}
