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
    component::{
        button::{self, BtnWidth},
        loading::{self, Opening},
        notification,
        panels::home::WalletOrigin,
        text::*,
    },
    spacing::{HSpacing, VSpacing},
    theme,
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

/// Talia: the width of the node's sync under the vault's name (decided
/// 2026-12-02).
const SYNC_WIDTH: f32 = 480.0;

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
    /// Talia: when the opening began and the clock's last tick: where the
    /// arc around the mark stands (decided 2026-12-02).
    opened_at: Instant,
    now: Instant,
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
    /// Talia: the clock of the arc around the mark.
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
        (
            Loader {
                opened_at: Instant::now(),
                now: Instant::now(),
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
                | Error::Daemon(DaemonError::RpcSocket(Some(ErrorKind::NotFound), _))
                // Talia: a path too long for a socket has nobody on it, and
                // the vault needs none (decided 2026-12-26).
                | Error::Daemon(DaemonError::RpcSocket(Some(ErrorKind::InvalidInput), _)) => {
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
        // Talia: the arc around the mark turns on the window's frames, only
        // while it turns (decided 2026-12-02).
        let clock = if matches!(ring(&self.step, 0.0), Opening::Turning(_)) {
            iced::window::frames().map(Message::Tick)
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
        // Talia: the vault's name, as its tab and its lock say it (decided
        // 2026-12-02).
        let name =
            crate::talia_lock::vault_name(self.wallet_settings.alias.as_deref(), self.network);
        let turn = loading::turn(self.now.saturating_duration_since(self.opened_at));
        view(&self.step, name, turn).map(Message::View)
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

/// Talia: `name` saved as the vault's name in this computer's settings file,
/// all else in it kept (decided 2026-12-20).
async fn save_name(
    network_dir: &crate::dir::NetworkDirectory,
    wallet_id: crate::app::settings::WalletId,
    name: String,
) -> Result<(), crate::app::settings::SettingsError> {
    crate::app::settings::update_settings_file(
        network_dir,
        move |mut settings: crate::app::settings::LianaSettings| {
            if let Some(kept) = settings
                .wallets
                .iter_mut()
                .find(|kept| kept.wallet_id() == wallet_id)
            {
                kept.name = name;
            }
            settings
        },
    )
    .await
}

/// Talia: the vault saved under the name the Jade with `fingerprint`
/// holds it under, and that name kept for the Jade (decided 2026-12-20),
/// while the file still has it under `saved`. See
/// [`crate::app::wallet::Wallet::name_a_jade_holds`].
pub async fn save_name_a_jade_holds(
    network_dir: &crate::dir::NetworkDirectory,
    wallet_id: crate::app::settings::WalletId,
    fingerprint: bitcoin::bip32::Fingerprint,
    saved: String,
    name: String,
) -> Result<(), crate::app::settings::SettingsError> {
    crate::app::settings::update_settings_file(
        network_dir,
        move |mut settings: crate::app::settings::LianaSettings| {
            if let Some(kept) = settings
                .wallets
                .iter_mut()
                .find(|kept| kept.wallet_id() == wallet_id && kept.name == saved)
            {
                crate::app::settings::DeviceName::record(
                    &mut kept.device_names,
                    "jade",
                    fingerprint,
                    &name,
                );
                kept.name = name;
            }
            settings
        },
    )
    .await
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
    let wallet_id = wallet_settings.wallet_id();
    let local = wallet_settings.remote_backend_auth.is_none();
    let mut wallet = Wallet::new(info.descriptors.main)
        .load_from_settings(wallet_settings)?
        .load_hotsigners(&datadir_path, network)?;

    // Talia: a vault saved under a name Liana does not find it under on its
    // Jade takes the name its devices hold (decided 2026-12-20). Talia and
    // Liana share this computer's settings file.
    if local {
        if let Some(name) = wallet.name_for_liana() {
            let network_dir = datadir_path.network_directory(network);
            match save_name(&network_dir, wallet_id, name.clone()).await {
                Ok(()) => {
                    info!("The vault is now saved under the name its devices hold");
                    wallet = wallet.with_name(name);
                }
                Err(e) => warn!("Could not save the vault's name its devices hold: {}", e),
            }
        }
    }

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

/// Talia: the ring around the mark (decided 2026-12-02). A quarter of it
/// turns while the vault opens or connects, with no claim of progress. It
/// stands still while the node syncs, whose own bar says how far it is, and
/// on the failure's page.
pub fn ring(step: &Step, turn: f32) -> Opening {
    match step {
        Step::Connecting | Step::StartingDaemon => Opening::Turning(turn),
        Step::Syncing { .. } => Opening::Waiting,
        Step::Error(_) => Opening::Failed,
    }
}

/// Talia: the page of a vault that opens, the vault lock's family (decided
/// 2026-12-02): the mark in its ring, the vault's `name`, one small line.
/// `turn` is where the arc stands, 0 to 1 of a turn.
pub fn view(step: &Step, name: String, turn: f32) -> Element<'_, ViewMessage> {
    let ring = ring(step, turn);
    match step {
        Step::StartingDaemon => loading::opening(name, t!("loader-opening"), ring, None, None),
        Step::Connecting => {
            loading::opening(name, t!("common-connecting-ellipsis"), ring, None, None)
        }
        Step::Syncing {
            progress,
            bitcoind_logs,
            ..
        } => loading::opening(
            name,
            t!(
                "loader-progress",
                progress = format!("{:.2}", 100.0 * *progress)
            ),
            ring,
            Some(
                Column::new()
                    .width(SYNC_WIDTH)
                    .spacing(VSpacing::SM)
                    .align_x(Alignment::Center)
                    .push(ProgressBar::new(0.0..=1.0, *progress as f32).length(Length::Fill))
                    .push(
                        new::caption(if *progress > 0.98 {
                            t!("loader-sync-progress-3")
                        } else if *progress > 0.9 {
                            t!("loader-sync-progress-2")
                        } else {
                            t!("loader-sync-progress-1")
                        })
                        .style(theme::text::secondary)
                        .align_x(iced::alignment::Horizontal::Center),
                    )
                    .push(
                        // Bitcoin Core's last line, its block hash broken
                        // where it must be to stay in the column.
                        new::small_caption(bitcoind_logs)
                            .style(theme::text::secondary)
                            .align_x(iced::alignment::Horizontal::Center)
                            .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
                    )
                    .into(),
            ),
            None,
        ),
        Step::Error(error) => loading::opening(
            name,
            if matches!(
                error.as_ref(),
                Error::Daemon(DaemonError::Start(StartupError::Bitcoind(_)))
            ) {
                t!("loader-failed-bitcoind")
            } else {
                t!("loader-failed")
            },
            ring,
            Some(
                Row::new()
                    .spacing(HSpacing::M)
                    .push(button::btn_secondary(
                        None,
                        t!("btn-back"),
                        BtnWidth::M,
                        Some(ViewMessage::SwitchNetwork),
                    ))
                    .push(button::btn_primary(
                        None,
                        t!("btn-retry"),
                        BtnWidth::M,
                        Some(ViewMessage::Retry),
                    ))
                    .into(),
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

    use iced::futures::StreamExt;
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
        vault_in(dir.path(), backend, synced_before)
    }

    fn vault_in(
        dir: &Path,
        backend: BitcoinBackend,
        synced_before: bool,
    ) -> (LianaDirectory, WalletSettings) {
        let liana_dir = LianaDirectory::new(dir.to_path_buf());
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

    /// Talia: a user name makes the vault's folder as long as it is, and a
    /// socket's path has a limit (decided 2026-12-26).
    #[tokio::test]
    async fn a_vault_opens_however_long_its_folders_name_is() {
        for name in ["short".to_string(), "long".repeat(30)] {
            let dir = TempDir::new();
            let dir = dir.path().join(&name);
            let (liana_dir, settings) = vault_in(&dir, test_vault::electrum_away(), true);
            let (mut loader, mut task) = Loader::new(
                liana_dir,
                GUIConfig::new(false),
                bitcoin::Network::Regtest,
                None,
                None,
                settings,
            );
            let daemon = 'open: loop {
                let mut stream = iced_runtime::task::into_stream(task).unwrap();
                task = Task::none();
                while let Some(action) = stream.next().await {
                    let iced_runtime::Action::Output(message) = action else {
                        continue;
                    };
                    if let Message::Synced(res) = message {
                        break 'open res.unwrap().2;
                    }
                    task = loader.update(message);
                    if let Step::Error(e) = &loader.step {
                        panic!("{}: {}", name, e);
                    }
                }
            };
            daemon.stop().await.unwrap();
        }
    }

    /// Talia: the arc around the mark turns while the vault opens or
    /// connects, and stands still while the node syncs and on the failure's
    /// page (decided 2026-12-02).
    #[tokio::test]
    async fn the_arc_turns_only_while_the_vault_opens() {
        assert_eq!(ring(&Step::Connecting, 0.3), Opening::Turning(0.3));
        assert_eq!(ring(&Step::StartingDaemon, 0.7), Opening::Turning(0.7));
        let failed = Step::Error(Box::new(Error::Daemon(DaemonError::NoAnswer)));
        assert_eq!(ring(&failed, 0.3), Opening::Failed);

        let dir = TempDir::new();
        let (liana_dir, settings) = vault(&dir, test_vault::electrum_away(), true);
        let (daemon, _, _) =
            start_bitcoind_and_daemon(liana_dir, false, bitcoin::Network::Regtest, settings)
                .await
                .unwrap();
        let syncing = Step::Syncing {
            daemon: daemon.clone(),
            progress: 0.4,
            bitcoind_logs: String::new(),
        };
        assert_eq!(ring(&syncing, 0.3), Opening::Waiting);
        daemon.stop().await.unwrap();
    }
}

#[cfg(test)]
mod save_name_tests {
    use super::*;

    /// Talia: the vault's corrected name is written for that vault alone,
    /// and what Talia keeps beside it (the names its devices hold) stays in
    /// the file (decided 2026-12-20).
    #[tokio::test]
    async fn only_the_vaults_name_changes() {
        let root = std::env::temp_dir().join(format!("talia-save-name-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let datadir = LianaDirectory::new(root.clone());
        let network_dir = datadir.network_directory(bitcoin::Network::Testnet4);
        std::fs::create_dir_all(network_dir.path()).unwrap();
        let vault = |checksum: &str, name: &str| {
            serde_json::json!({
                "name": name,
                "alias": "Family Vault",
                "descriptor_checksum": checksum,
                "pinned_at": 1,
                "keys": [],
                "hardware_wallets": [],
                "remote_backend_auth": null,
                "start_internal_bitcoind": null,
                "device_names": [{
                    "kind": "jade",
                    "fingerprint": "de6eb005",
                    "name": "Family-Vault",
                }],
            })
        };
        let file = network_dir
            .path()
            .join(crate::app::settings::SETTINGS_FILE_NAME);
        std::fs::write(
            &file,
            serde_json::json!({
                "wallets": [vault("aaaaaaaa", "Family Vault"), vault("bbbbbbbb", "Other Vault")]
            })
            .to_string(),
        )
        .unwrap();
        let id = crate::app::settings::WalletId::new("aaaaaaaa".to_string(), Some(1));
        save_name(&network_dir, id, "Family-Vault".to_string())
            .await
            .unwrap();
        let saved: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(saved["wallets"][0]["name"], "Family-Vault");
        assert_eq!(saved["wallets"][1]["name"], "Other Vault");
        assert_eq!(saved["wallets"][0]["alias"], "Family Vault");
        assert_eq!(
            saved["wallets"][0]["device_names"][0]["name"],
            "Family-Vault"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    /// Talia: a vault whose kept device names Liana erased is saved under
    /// the name its connected Jade holds, with that name kept for the Jade;
    /// a vault saved under another name since is left as it is (decided
    /// 2026-12-20).
    #[tokio::test]
    async fn a_vault_is_saved_under_the_name_its_jade_holds() {
        let root = std::env::temp_dir().join(format!("talia-jade-name-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let datadir = LianaDirectory::new(root.clone());
        let network_dir = datadir.network_directory(bitcoin::Network::Testnet4);
        std::fs::create_dir_all(network_dir.path()).unwrap();
        // As Liana writes it: no device names.
        let vault = |checksum: &str, name: &str| {
            serde_json::json!({
                "name": name,
                "alias": "Family Vault",
                "descriptor_checksum": checksum,
                "pinned_at": 1,
                "keys": [],
                "hardware_wallets": [],
                "remote_backend_auth": null,
                "start_internal_bitcoind": null,
            })
        };
        let file = network_dir
            .path()
            .join(crate::app::settings::SETTINGS_FILE_NAME);
        std::fs::write(
            &file,
            serde_json::json!({
                "wallets": [vault("aaaaaaaa", "Family Vault"), vault("bbbbbbbb", "Family Vault")]
            })
            .to_string(),
        )
        .unwrap();
        let jade: bitcoin::bip32::Fingerprint = "de6eb005".parse().unwrap();
        let id = crate::app::settings::WalletId::new("aaaaaaaa".to_string(), Some(1));
        save_name_a_jade_holds(
            &network_dir,
            id.clone(),
            jade,
            "Family Vault".to_string(),
            "Family-Vault".to_string(),
        )
        .await
        .unwrap();
        let saved: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(saved["wallets"][0]["name"], "Family-Vault");
        assert_eq!(saved["wallets"][0]["device_names"][0]["kind"], "jade");
        assert_eq!(
            saved["wallets"][0]["device_names"][0]["name"],
            "Family-Vault"
        );
        assert_eq!(saved["wallets"][1]["name"], "Family Vault");

        // Saved under another name since: left as it is.
        save_name_a_jade_holds(
            &network_dir,
            id,
            jade,
            "Family Vault".to_string(),
            "Other".to_string(),
        )
        .await
        .unwrap();
        let saved: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(saved["wallets"][0]["name"], "Family-Vault");
        let _ = std::fs::remove_dir_all(root);
    }
}
