use std::convert::From;
use std::fs::File;
use std::io::{BufRead, BufReader, ErrorKind, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use iced::time::Instant;

use iced::{
    futures::{SinkExt, Stream},
    stream::channel,
    Alignment, Length, Subscription, Task,
};
use tokio::runtime::Handle;
use tracing::{debug, info, warn};

use liana::miniscript::bitcoin;
use liana_ui::{
    component::{button, loading, notification, panels::home::WalletOrigin, text::*},
    icon, theme,
    widget::*,
};
use lianad::{
    config::{BitcoinBackend, Config, ConfigError},
    StartupError,
};

use crate::app;
use crate::app::cache::DaemonCache;
use crate::app::settings::WalletSettings;
use crate::backup::Backup;
use crate::dir::LianaDirectory;
use crate::export::RestoreBackupError;
use crate::{
    app::{
        cache::{coins_to_cache, Cache},
        config::Config as GUIConfig,
        wallet::{Wallet, WalletError},
    },
    daemon::{
        client, embedded::EmbeddedDaemon, model::*, stand_in::vault_has_database, Daemon,
        DaemonError,
    },
    node::{
        bitcoind::{internal_bitcoind_debug_log_path, Bitcoind, StartInternalBitcoindError},
        NodeType,
    },
    t,
};

type Lianad = client::Lianad<client::jsonrpc::JsonRPCClient>;
type StartedResult = Result<
    (
        Arc<dyn Daemon + Sync + Send>,
        Option<Bitcoind>,
        GetInfoResult,
    ),
    Error,
>;

/// Progress bar value of the node upgrade screen while its daemon starts.
pub const DAEMON_START_PROGRESS: f32 = 0.95;

/// Talia: the bar while the vault opens (decided 2026-11-30). The daemon
/// says nothing while it starts, so the bar runs on the clock, paced on how
/// long this vault took last time: it eases towards `OPENING_CAP` and is
/// full only once the vault is open. It stood at 95% and then jumped.
const OPENING_CAP: f32 = 0.97;
/// The pace of a vault never opened here.
const OPENING_FIRST_MS: u64 = 8_000;

/// The bar `elapsed` into an opening expected to take `expected`: about
/// 86% at the expected time, never past the cap.
pub fn opening_progress(elapsed: Duration, expected_ms: u64) -> f32 {
    let tau = (expected_ms.max(500) as f32 / 1000.0) / 2.2;
    OPENING_CAP * (1.0 - (-elapsed.as_secs_f32() / tau).exp())
}

#[derive(Debug)]
pub struct Loader {
    pub datadir_path: LianaDirectory,
    pub network: bitcoin::Network,
    pub gui_config: GUIConfig,
    pub daemon_started: bool,
    pub internal_bitcoind: Option<Bitcoind>,
    pub waiting_daemon_bitcoind: bool,
    pub backup: Option<Backup>,
    pub wallet_settings: WalletSettings,
    step: Step,
    /// Talia: when the opening began, the clock's last tick, and how long
    /// this vault took to open last time.
    opened_at: Instant,
    now: Instant,
    expected_ms: u64,
}

#[derive(Debug)]
pub enum Step {
    Connecting,
    StartingDaemon,
    Syncing {
        daemon: Arc<dyn Daemon + Sync + Send>,
        progress: f64,
        bitcoind_logs: String,
    },
    Error(Box<Error>),
}

#[allow(clippy::type_complexity)]
#[derive(Debug)]
pub enum Message {
    View(ViewMessage),
    Syncing(Result<GetInfoResult, DaemonError>),
    Synced(
        Result<
            (
                Arc<Wallet>,
                Cache,
                Arc<dyn Daemon + Sync + Send>,
                Option<Bitcoind>,
                Option<Backup>,
            ),
            Error,
        >,
    ),
    App(
        Result<
            (
                Cache,
                Arc<Wallet>,
                app::Config,
                Arc<dyn Daemon + Sync + Send>,
                LianaDirectory,
                Option<Bitcoind>,
            ),
            Error,
        >,
        Option<WalletOrigin>,
    ),
    Started(StartedResult),
    Loaded(Result<(Arc<dyn Daemon + Sync + Send>, GetInfoResult), Error>),
    BitcoindLog(Option<String>),
    Failure(DaemonError),
    /// Talia: the opening bar's clock.
    Tick(Instant),
    None,
}

impl Loader {
    pub fn new(
        datadir_path: LianaDirectory,
        gui_config: GUIConfig,
        network: bitcoin::Network,
        internal_bitcoind: Option<Bitcoind>,
        backup: Option<Backup>,
        wallet_settings: WalletSettings,
    ) -> (Self, Task<Message>) {
        let socket_path = datadir_path
            .network_directory(network)
            .lianad_data_directory(&wallet_settings.wallet_id())
            .lianad_rpc_socket_path();
        let expected_ms = crate::app::settings::global::GlobalSettings::load_open_ms(
            &crate::app::settings::global::GlobalSettings::path(&datadir_path),
            &wallet_settings.descriptor_checksum,
        )
        .unwrap_or(OPENING_FIRST_MS);
        (
            Loader {
                opened_at: Instant::now(),
                now: Instant::now(),
                expected_ms,
                network,
                datadir_path,
                gui_config,
                step: Step::Connecting,
                daemon_started: false,
                internal_bitcoind,
                waiting_daemon_bitcoind: false,
                wallet_settings,
                backup,
            },
            Task::perform(connect(socket_path), Message::Loaded),
        )
    }

    fn start_bitcoind(&self) -> bool {
        if self.internal_bitcoind.is_some() {
            false
        } else if let Some(start) = self.wallet_settings.start_internal_bitcoind {
            start
        } else {
            self.gui_config.start_internal_bitcoind
        }
    }

    fn maybe_skip_syncing(
        &mut self,
        daemon: Arc<dyn Daemon + Sync + Send>,
        info: GetInfoResult,
    ) -> Task<Message> {
        // Talia: the vault's daemon answers: how long it took is the pace of
        // the next opening (decided 2026-11-30).
        let took = self.opened_at.elapsed().as_millis() as u64;
        if let Err(e) = crate::app::settings::global::GlobalSettings::update_open_ms(
            &crate::app::settings::global::GlobalSettings::path(&self.datadir_path),
            &self.wallet_settings.descriptor_checksum,
            took,
        ) {
            tracing::error!("Failed to save the opening time: {e}");
        }
        // If the node is not Bitcoin Core or otherwise the wallet was previously synced (blockheight > 0),
        // load the application directly. Talia: so is a vault open without its node,
        // which has no sync to wait for (decided 2026-11-30).
        if daemon.backend().node_type() != Some(NodeType::Bitcoind)
            || info.block_height > 0
            || daemon.node_unreachable().is_some()
        {
            return Task::perform(
                load_application(
                    self.wallet_settings.clone(),
                    daemon,
                    info,
                    self.datadir_path.clone(),
                    self.network,
                    self.internal_bitcoind.clone(),
                    self.backup.clone(),
                ),
                Message::Synced,
            );
        }
        // Otherwise, show the sync progress on the loading screen.
        self.step = Step::Syncing {
            daemon: daemon.clone(),
            progress: 0.0,
            bitcoind_logs: String::new(),
        };
        Task::perform(sync(daemon, false), Message::Syncing)
    }

    fn on_load(
        &mut self,
        res: Result<(Arc<dyn Daemon + Sync + Send>, GetInfoResult), Error>,
    ) -> Task<Message> {
        match res {
            Ok((daemon, info)) => {
                if self.start_bitcoind() {
                    warn!("Lianad is external, gui will not start internal bitcoind");
                }
                return self.maybe_skip_syncing(daemon, info);
            }
            Err(e) => match e {
                Error::Config(_) => {
                    self.step = Step::Error(Box::new(e));
                }
                Error::Daemon(DaemonError::ClientNotSupported)
                | Error::Daemon(DaemonError::RpcSocket(Some(ErrorKind::ConnectionRefused), _))
                | Error::Daemon(DaemonError::RpcSocket(Some(ErrorKind::NotFound), _)) => {
                    self.step = Step::StartingDaemon;
                    self.daemon_started = true;
                    self.waiting_daemon_bitcoind = true;
                    return Task::perform(
                        start_bitcoind_and_daemon(
                            self.datadir_path.clone(),
                            self.start_bitcoind(),
                            self.network,
                            self.wallet_settings.clone(),
                        ),
                        Message::Started,
                    );
                }
                _ => {
                    self.step = Step::Error(Box::new(e));
                }
            },
        }
        Task::none()
    }

    fn on_log(&mut self, log: Option<String>) -> Task<Message> {
        if let Step::Syncing { bitcoind_logs, .. } = &mut self.step {
            if let Some(l) = log {
                *bitcoind_logs = l;
            }
        }
        Task::none()
    }

    fn on_start(&mut self, res: StartedResult) -> Task<Message> {
        self.waiting_daemon_bitcoind = false;
        match res {
            Ok((daemon, bitcoind, info)) => {
                // bitcoind may have been already started and given to the loader
                // We should not override with None the loader bitcoind field
                if let Some(bitcoind) = bitcoind {
                    self.internal_bitcoind = Some(bitcoind);
                }
                self.maybe_skip_syncing(daemon, info)
            }
            Err(e) => {
                self.step = Step::Error(Box::new(e));
                Task::none()
            }
        }
    }

    fn on_sync(&mut self, res: Result<GetInfoResult, DaemonError>) -> Task<Message> {
        match &mut self.step {
            Step::Syncing {
                daemon, progress, ..
            } => {
                match res {
                    Ok(info) => {
                        if (info.sync - 1.0_f64).abs() < f64::EPSILON {
                            return Task::perform(
                                load_application(
                                    self.wallet_settings.clone(),
                                    daemon.clone(),
                                    info,
                                    self.datadir_path.clone(),
                                    self.network,
                                    self.internal_bitcoind.clone(),
                                    self.backup.clone(),
                                ),
                                Message::Synced,
                            );
                        } else {
                            *progress = info.sync
                        }
                    }
                    Err(e) => {
                        self.step = Step::Error(Box::new(e.into()));
                        return Task::none();
                    }
                };
                Task::perform(sync(daemon.clone(), true), Message::Syncing)
            }
            _ => Task::none(),
        }
    }

    pub fn stop(&mut self) {
        info!("Close requested");
        if let Step::Syncing { daemon, .. } = &mut self.step {
            if daemon.backend().is_embedded() {
                info!("Stopping internal daemon...");
                if let Err(e) = Handle::current().block_on(async { daemon.stop().await }) {
                    warn!("Internal daemon failed to stop: {}", e);
                } else {
                    info!("Internal daemon stopped");
                }
            }
        }

        // NOTE: we take() the internal_bitcoind here to make sure the debug.log reader
        // subscription is dropped.
        if let Some(bitcoind) = self.internal_bitcoind.take() {
            bitcoind.stop();
        }
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::View(ViewMessage::Retry) => {
                let (loader, cmd) = Self::new(
                    self.datadir_path.clone(),
                    self.gui_config.clone(),
                    self.network,
                    self.internal_bitcoind.clone(),
                    self.backup.clone(),
                    self.wallet_settings.clone(),
                );
                *self = loader;
                cmd
            }
            Message::Started(res) => self.on_start(res),
            Message::Loaded(res) => self.on_load(res),
            Message::Syncing(res) => self.on_sync(res),
            Message::BitcoindLog(log) => self.on_log(log),
            Message::Synced(Err(e)) => {
                self.step = Step::Error(Box::new(e));
                Task::none()
            }
            Message::Failure(_) => {
                self.daemon_started = false;
                Task::none()
            }
            Message::Tick(now) => {
                self.now = now;
                Task::none()
            }
            Message::None => Task::none(),
            _ => Task::none(),
        }
    }

    pub fn subscription(&self) -> Subscription<Message> {
        // Talia: the opening bar's clock, while the vault opens.
        let clock = if matches!(self.step, Step::Connecting | Step::StartingDaemon) {
            iced::time::every(Duration::from_millis(100)).map(Message::Tick)
        } else {
            Subscription::none()
        };
        let logs = if self.internal_bitcoind.is_some() {
            let log_path = internal_bitcoind_debug_log_path(&self.datadir_path, self.network);
            crate::utils::subscription::run_with_id("bitcoind_log", get_bitcoind_log(log_path))
                .map(Message::BitcoindLog)
        } else {
            Subscription::none()
        };
        Subscription::batch([clock, logs])
    }

    pub fn view(&self) -> Element<'_, Message> {
        let opening = opening_progress(
            self.now.saturating_duration_since(self.opened_at),
            self.expected_ms,
        );
        view(&self.step, opening).map(Message::View)
    }
}

fn get_bitcoind_log(log_path: PathBuf) -> impl Stream<Item = Option<String>> {
    type Sender = iced::futures::channel::mpsc::Sender<Option<String>>;
    channel(5, move |mut output: Sender| async move {
        loop {
            // Reduce the io load.
            tokio::time::sleep(Duration::from_millis(500)).await;

            // Open the log file and seek to its end, with some breathing room to make sure
            // we don't skip all "UpdateTip" lines. This is to avoid making BufReader read
            // the whole file every single time below.
            let mut file = match File::open(&log_path) {
                Ok(file) => file,
                Err(e) => {
                    log::warn!("Opening bitcoind log file: {}", e);
                    continue;
                }
            };
            match file.metadata() {
                Ok(m) => {
                    let file_len = m.len();
                    let offset = 1024 * 1024;
                    if file_len > offset {
                        if let Err(e) = file.seek(SeekFrom::Start(file_len.saturating_sub(offset)))
                        {
                            log::error!("Seeking to end of bitcoind log file: {}", e);
                        }
                    }
                }
                Err(e) => {
                    log::error!("Getting bitcoind log file metadata: {}", e);
                }
            };

            // Find the latest tip update line in bitcoind's debug.log. BufReader is only
            // used to facilitates searching through the lines.
            let reader = BufReader::new(file);
            let last_update_tip = reader
                .lines()
                .filter(|l| {
                    l.as_ref()
                        .map(|l| l.contains("UpdateTip") || l.contains("blockheaders"))
                        .unwrap_or(false)
                })
                .last();
            match last_update_tip {
                Some(Ok(line)) => {
                    let _ = output.send(Some(line)).await;
                }
                res => {
                    if let Some(Err(e)) = res {
                        log::error!("Reading bitcoind log file: {}", e);
                    } else {
                        log::warn!("Couldn't find an UpdateTip line in bitcoind log file.");
                    }
                }
            }
        }
    })
}

pub async fn load_application(
    wallet_settings: WalletSettings,
    daemon: Arc<dyn Daemon + Sync + Send>,
    info: GetInfoResult,
    datadir_path: LianaDirectory,
    network: bitcoin::Network,
    internal_bitcoind: Option<Bitcoind>,
    backup: Option<Backup>,
) -> Result<
    (
        Arc<Wallet>,
        Cache,
        Arc<dyn Daemon + Sync + Send>,
        Option<Bitcoind>,
        Option<Backup>,
    ),
    Error,
> {
    let wallet = Wallet::new(info.descriptors.main)
        .load_from_settings(wallet_settings)?
        .load_hotsigners(&datadir_path, network)?;

    let coins = coins_to_cache(daemon.clone()).await.map(|res| res.coins)?;

    // Both last poll fields start with the same value.
    let sidebar_collapsed = crate::app::settings::global::GlobalSettings::load_sidebar_collapsed(
        &crate::app::settings::global::GlobalSettings::path(&datadir_path),
    );
    let cache = Cache {
        variant: liana_ui::Variant::Liana,
        datadir_path,
        network: info.network,
        last_poll_at_startup: info.last_poll_timestamp,
        daemon_cache: DaemonCache {
            blockheight: info.block_height,
            coins,
            sync_progress: info.sync,
            last_poll_timestamp: info.last_poll_timestamp,
            node_unreachable: daemon.node_unreachable(),
            ..Default::default()
        },
        fiat_price: None,
        feerate_estimate: None,
        pane_size: std::cell::Cell::new(iced::window::Settings::default().size),
        sidebar_collapsed,
    };

    Ok((Arc::new(wallet), cache, daemon, internal_bitcoind, backup))
}

#[derive(Clone, Debug)]
pub enum ViewMessage {
    Retry,
    SwitchNetwork,
}

pub fn view(step: &Step, opening: f32) -> Element<'_, ViewMessage> {
    match &step {
        Step::StartingDaemon => loading::progress(t!("loader-starting-daemon"), opening, None),
        Step::Connecting => loading::progress(t!("loader-connecting-daemon"), opening, None),
        Step::Syncing {
            progress,
            bitcoind_logs,
            ..
        } => loading::layout(
            Column::new()
                .width(Length::Fill)
                .spacing(5)
                .push(text(t!(
                    "loader-progress",
                    progress = format!("{:.2}", 100.0 * *progress)
                )))
                .push(ProgressBar::new(0.0..=1.0, *progress as f32).length(Length::Fill))
                .push(text(if *progress > 0.98 {
                    t!("loader-sync-progress-3")
                } else if *progress > 0.9 {
                    t!("loader-sync-progress-2")
                } else {
                    t!("loader-sync-progress-1")
                }))
                .push(p2_regular(bitcoind_logs).style(theme::text::secondary)),
            None,
        ),
        Step::Error(error) => loading::layout(
            Column::new()
                .spacing(20)
                .width(Length::Fill)
                .align_x(Alignment::Center)
                .push(icon::plug_icon().size(100).width(Length::Fixed(300.0)))
                .push(
                    if matches!(
                        error.as_ref(),
                        Error::Daemon(DaemonError::Start(StartupError::Bitcoind(_)))
                    ) {
                        text(t!("loader-failed-bitcoind"))
                    } else {
                        text(t!("loader-failed"))
                    },
                )
                .push(
                    Row::new()
                        .spacing(10)
                        .push(
                            button::secondary(None, t!("btn-back"))
                                .width(Length::Fixed(200.0))
                                .on_press(ViewMessage::SwitchNetwork),
                        )
                        .push(
                            button::primary(None, t!("btn-retry"))
                                .width(Length::Fixed(200.0))
                                .on_press(ViewMessage::Retry),
                        ),
                ),
            Some(
                notification::warning(t!("loader-internal-daemon-error"), error.to_string()).into(),
            ),
        ),
    }
}

async fn connect(
    socket_path: PathBuf,
) -> Result<(Arc<dyn Daemon + Sync + Send>, GetInfoResult), Error> {
    let client = client::jsonrpc::JsonRPCClient::new(socket_path);
    let daemon = Lianad::new(client);

    debug!("Searching for external daemon");
    let info = daemon.get_info().await?;
    info!("Connected to external daemon");

    Ok((Arc::new(daemon), info))
}

// Daemon can start only if a config path is given.
pub async fn start_bitcoind_and_daemon(
    liana_datadir_path: LianaDirectory,
    start_internal_bitcoind: bool,
    network: bitcoin::Network,
    settings: WalletSettings,
) -> StartedResult {
    let mut config_path = liana_datadir_path
        .network_directory(network)
        .lianad_data_directory(&settings.wallet_id())
        .path()
        .to_path_buf();
    config_path.push("daemon.toml");
    let config = Config::from_file(Some(config_path)).map_err(Error::Config)?;
    let managed_node = start_internal_bitcoind
        && matches!(config.bitcoin_backend, Some(BitcoinBackend::Bitcoind(_)));
    let (bitcoind, managed_node_error) = match (start_internal_bitcoind, &config.bitcoin_backend) {
        (true, Some(BitcoinBackend::Bitcoind(bitcoind_config))) => match Bitcoind::maybe_start(
            config.bitcoin_config.network,
            bitcoind_config.clone(),
            &liana_datadir_path,
        ) {
            Ok(bitcoind) => (Some(bitcoind), None),
            Err(e) => (None, Some(e)),
        },
        _ => (None, None),
    };

    debug!("starting liana daemon");

    // Talia: a node that cannot be reached, the managed one included, leaves a vault
    // that has its own data open without it, with a notice and a way to reconnect
    // (decided 2026-11-30). Any other failure stops here as before. A Testnet4 vault
    // on a listed public server first tries the next one of that list; Bitcoin
    // never does (decided 2026-11-30).
    let daemon = match managed_node_error {
        Some(e) if vault_has_database(&config) => {
            warn!(
                "The managed node did not start, opening the vault without it: {}",
                e
            );
            EmbeddedDaemon::start_offline(config, e.to_string()).map_err(|offline| {
                warn!("Could not open the vault without its node: {}", offline);
                Error::Bitcoind(e)
            })?
        }
        Some(e) => return Err(Error::Bitcoind(e)),
        None => {
            crate::talia_servers::start_with_fallback(config.clone(), EmbeddedDaemon::start, |e| {
                matches!(e, DaemonError::Start(StartupError::Electrum(_)))
            })
            .or_else(|e| EmbeddedDaemon::offline_after(config, e))?
        }
    }
    .with_managed_node(managed_node);
    let info = daemon.get_info().await?;

    Ok((Arc::new(daemon), bitcoind, info))
}

async fn sync(
    daemon: Arc<dyn Daemon + Sync + Send>,
    sleep: bool,
) -> Result<GetInfoResult, DaemonError> {
    if sleep {
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
    daemon.get_info().await
}

#[allow(clippy::large_enum_variant)]
#[derive(Debug)]
pub enum Error {
    Wallet(WalletError),
    Config(ConfigError),
    Daemon(DaemonError),
    Bitcoind(StartInternalBitcoindError),
    BitcoindLogs(std::io::Error),
    RestoreBackup(RestoreBackupError),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Self::Config(e) => write!(f, "Config error: {e}"),
            Self::Wallet(e) => write!(f, "Wallet error: {e}"),
            Self::Daemon(e) => write!(f, "Liana daemon error: {e}"),
            Self::Bitcoind(e) => write!(f, "Bitcoind error: {e}"),
            Self::BitcoindLogs(e) => write!(f, "Bitcoind logs error: {e}"),
            Self::RestoreBackup(e) => write!(f, "Restore backup: {e}"),
        }
    }
}

impl From<WalletError> for Error {
    fn from(error: WalletError) -> Self {
        Error::Wallet(error)
    }
}

impl From<ConfigError> for Error {
    fn from(error: ConfigError) -> Self {
        Error::Config(error)
    }
}

impl From<DaemonError> for Error {
    fn from(error: DaemonError) -> Self {
        Error::Daemon(error)
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use liana::temp_dir::TempDir;
    use lianad::StartupError;

    use super::*;
    use crate::daemon::embedded::test_vault;

    /// A vault in a Talia Desktop directory, its engine settings saved as the
    /// installer saves them, opened with its node before if `synced_before`.
    fn vault(
        dir: &TempDir,
        backend: BitcoinBackend,
        synced_before: bool,
    ) -> (LianaDirectory, WalletSettings) {
        let liana_dir = LianaDirectory::new(dir.path().to_path_buf());
        let settings = WalletSettings {
            name: "Vault".to_string(),
            alias: None,
            descriptor_checksum: "jz5sm0xn".to_string(),
            pinned_at: Some(1),
            keys: Vec::new(),
            hardware_wallets: Vec::new(),
            remote_backend_auth: None,
            start_internal_bitcoind: None,
            fiat_price: None,
            encrypted_backup_privacy_mode: false,
            device_names: Vec::new(),
            key_links: Vec::new(),
            lock: None,
        };
        let data_dir = liana_dir
            .network_directory(bitcoin::Network::Regtest)
            .lianad_data_directory(&settings.wallet_id());
        std::fs::create_dir_all(data_dir.path()).unwrap();
        let config = test_vault::config(data_dir.path(), backend);
        if synced_before {
            test_vault::create(&config);
        }
        std::fs::write(
            data_dir.path().join("daemon.toml"),
            toml::to_string(&config).unwrap(),
        )
        .unwrap();
        (liana_dir, settings)
    }

    fn no_node(dir: &Path) -> BitcoinBackend {
        test_vault::bitcoind_away(dir)
    }

    #[tokio::test]
    async fn a_vault_whose_node_is_away_opens_without_it() {
        for backend in ["electrum", "bitcoind"] {
            let dir = TempDir::new();
            let backend = match backend {
                "electrum" => test_vault::electrum_away(),
                _ => no_node(dir.path()),
            };
            let (liana_dir, settings) = vault(&dir, backend, true);
            let (daemon, bitcoind, info) =
                start_bitcoind_and_daemon(liana_dir, false, bitcoin::Network::Regtest, settings)
                    .await
                    .unwrap();
            assert!(daemon.node_unreachable().is_some());
            assert!(!daemon.managed_node());
            assert!(bitcoind.is_none());
            assert_eq!(info.block_height, test_vault::TIP_HEIGHT);
            daemon.stop().await.unwrap();
        }
    }

    #[tokio::test]
    async fn a_vault_whose_managed_node_did_not_start_opens_without_it() {
        let dir = TempDir::new();
        let (liana_dir, settings) = vault(&dir, no_node(dir.path()), true);
        // No managed node is installed in the test directory, so it cannot start.
        let (daemon, bitcoind, info) =
            start_bitcoind_and_daemon(liana_dir, true, bitcoin::Network::Regtest, settings)
                .await
                .unwrap();
        let reason = daemon.node_unreachable().unwrap();
        assert!(reason.contains("not found"), "{}", reason);
        assert!(daemon.managed_node());
        assert!(bitcoind.is_none());
        assert_eq!(info.block_height, test_vault::TIP_HEIGHT);
        daemon.stop().await.unwrap();
    }

    #[tokio::test]
    async fn a_vault_that_never_opened_still_needs_its_node() {
        let dir = TempDir::new();
        let (liana_dir, settings) = vault(&dir, no_node(dir.path()), false);
        assert!(matches!(
            start_bitcoind_and_daemon(
                liana_dir.clone(),
                false,
                bitcoin::Network::Regtest,
                settings.clone()
            )
            .await,
            Err(Error::Daemon(DaemonError::Start(StartupError::Bitcoind(_))))
        ));
        assert!(matches!(
            start_bitcoind_and_daemon(liana_dir, true, bitcoin::Network::Regtest, settings).await,
            Err(Error::Bitcoind(
                StartInternalBitcoindError::ExecutableNotFound
            ))
        ));
    }
}

#[cfg(test)]
mod opening_tests {
    use super::*;

    /// Talia: the opening bar runs on the clock, paced on the last opening
    /// (decided 2026-11-30): it starts empty, is about 86% at the time the
    /// vault took last time, keeps moving, and is never full on its own.
    #[test]
    fn the_opening_bar_runs_on_the_clock() {
        let at = |ms: u64| opening_progress(Duration::from_millis(ms), 6_000);
        assert_eq!(at(0), 0.0);
        assert!((at(6_000) - 0.86).abs() < 0.01, "{}", at(6_000));
        let mut last = 0.0;
        for ms in (0..60_000).step_by(500) {
            let p = at(ms);
            assert!(p >= last && p <= OPENING_CAP, "{}: {}", ms, p);
            last = p;
        }
        // A vault that opens fast fills fast.
        assert!(opening_progress(Duration::from_millis(1_000), 1_000) > 0.8);
    }

    #[test]
    fn the_opening_time_is_kept_by_vault() {
        use crate::app::settings::global::GlobalSettings;
        let path = std::env::temp_dir().join(format!(
            "talia-opening-{}/global_settings.json",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(path.parent().unwrap());
        let _ = std::fs::remove_file(&path);
        assert_eq!(GlobalSettings::load_open_ms(&path, "abc"), None);
        GlobalSettings::update_open_ms(&path, "abc", 4_200).unwrap();
        GlobalSettings::update_open_ms(&path, "def", 9_000).unwrap();
        assert_eq!(GlobalSettings::load_open_ms(&path, "abc"), Some(4_200));
        assert_eq!(GlobalSettings::load_open_ms(&path, "def"), Some(9_000));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
