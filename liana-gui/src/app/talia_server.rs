//! Talia: a vault changes its server from inside the app, and keeps its
//! labels, drafts, keys and lock (decided 2026-12-26).
//!
//! A vault on this computer changes in place, on the data it has. It moves
//! from Bitcoin Core to an Electrum server as it is. The other way round the
//! node has never seen the vault, so its watch-only wallet is made first, and
//! the node looks through its older blocks for the vault's transactions.
//!
//! A vault on Liana Connect has no data here. It is built beside the open one,
//! and the settings file names the new server only once the vault runs on it:
//! until then a failure leaves the vault on Liana Connect as it was. The way
//! back is in `to_connect`.

use std::{
    fs, io,
    path::{Path, PathBuf},
    str::FromStr,
    sync::Arc,
    time::Duration,
};

use liana::miniscript::bitcoin::{constants::genesis_block, Network, Psbt};
use lianad::{
    config::{BitcoinBackend, BitcoinConfig, Config as DaemonConfig},
    datadir::DataDirectory,
    BitcoinD, BitcoindError, StartupError,
};
use tokio::{runtime::Handle, sync::mpsc::unbounded_channel};
use tracing::{info, warn};

use super::{
    cache::Cache,
    config::Config,
    error::Error,
    settings::{update_settings_file, KeySetting, LianaSettings, LianaWalletSettings},
    wallet::Wallet,
};
use crate::{
    backup::{get_transactions, Backup},
    daemon::{
        embedded::{node_error, EmbeddedDaemon},
        Daemon, DaemonError,
    },
    dir::LianaDirectory,
    export::restore_account,
    loader::load_application,
    t,
    utils::now,
};

pub mod sign_in;
mod to_connect;

pub use to_connect::{join_connect, Left};

/// How far before the vault's oldest known transaction a node starts to look.
/// Block times are not in order, and may be two hours off.
const LOOK_BEFORE: u32 = 24 * 60 * 60;

/// Drafts whose coins the vault does not know yet, in the vault's own folder.
const DRAFTS_FILE: &str = "drafts_to_restore.json";

/// What a change of server keeps in the vault's own folder.
pub const KEPT_FILES: [&str; 2] = [DRAFTS_FILE, to_connect::LEFT_FILE];

/// The vault, open on its new server.
#[derive(Debug)]
pub struct Opened {
    pub cache: Cache,
    pub wallet: Arc<Wallet>,
    pub config: Config,
    pub daemon: Arc<dyn Daemon + Sync + Send>,
    pub datadir: LianaDirectory,
}

/// From when on a node that never saw this vault must look for its
/// transactions. A vault that never finished a scan may have older ones than
/// it knows of, so the whole chain is looked through.
pub async fn history_start(daemon: &Arc<dyn Daemon + Sync + Send>) -> Result<u32, DaemonError> {
    let info = daemon.get_info().await?;
    let first = genesis_block(info.network).header.time + 1;
    let known_until = if daemon.backend().is_remote() {
        Some(now().as_secs() as u32)
    } else {
        info.last_poll_timestamp
    };
    let Some(known_until) = known_until else {
        return Ok(first);
    };
    let oldest = get_transactions(daemon)
        .await?
        .iter()
        .filter_map(|tx| tx.time)
        .fold(known_until, u32::min);
    Ok(oldest.saturating_sub(LOOK_BEFORE).max(first))
}

/// Starts a vault that has its data here, but ran on an Electrum server until
/// now, on a Bitcoin Core node. Nothing is left behind when it fails.
pub fn start_on_core(config: DaemonConfig, since: u32) -> Result<EmbeddedDaemon, Error> {
    let created = create_core_wallet(&config)
        .map_err(|e| DaemonError::Start(StartupError::Bitcoind(e)))
        .map_err(unreachable)?;
    let started = EmbeddedDaemon::start(config)
        .map_err(unreachable)
        .and_then(|daemon| {
            if created.is_none() {
                // The node held the vault before, and catches up by itself.
                return Ok(daemon);
            }
            match Handle::current().block_on(daemon.look_for_history(since)) {
                Ok(()) => Ok(daemon),
                Err(e) => {
                    let _ = Handle::current().block_on(daemon.stop());
                    Err(no_history(e))
                }
            }
        });
    if let (Err(_), Some(path)) = (&started, created) {
        remove(fs::remove_dir_all(path));
    }
    started
}

/// The vault's watch-only wallet on its node, unless it has one already.
/// Returns the folder of the one it made.
fn create_core_wallet(config: &DaemonConfig) -> Result<Option<PathBuf>, BitcoindError> {
    let (Some(BitcoinBackend::Bitcoind(node)), Some(dir)) =
        (&config.bitcoin_backend, config.data_directory())
    else {
        return Ok(None);
    };
    let path = dir.lianad_watchonly_wallet_path();
    if path.join("wallet.dat").exists() {
        return Ok(None);
    }
    let name = path.to_string_lossy().to_string();
    // As the engine names it, see `setup_bitcoind`.
    #[cfg(target_os = "windows")]
    let name = name.replace("\\\\?\\", "").replace("\\\\?", "");
    let node = BitcoinD::new(node, name)?;
    node.node_sanity_checks(
        config.bitcoin_config.network,
        config.main_descriptor.is_taproot(),
    )?;
    node.create_watchonly_wallet(&config.main_descriptor)?;
    Ok(Some(path))
}

/// Moves a vault from Liana Connect to `server`. Its copy on Liana Connect
/// stays there, for the people it is shared with.
pub async fn leave_connect(
    datadir: LianaDirectory,
    network: Network,
    config: Config,
    wallet: Arc<Wallet>,
    connect: Arc<dyn Daemon + Sync + Send>,
    server: BitcoinBackend,
) -> Result<Opened, Error> {
    let network_dir = datadir.network_directory(network);
    let id = wallet.id();
    let saved = LianaWalletSettings::from_file(&network_dir, |saved| saved.wallet_id() == id)
        .map_err(|e| Error::Unexpected(e.to_string()))?
        .filter(|saved| saved.remote_backend_auth.is_some())
        .ok_or_else(|| Error::Unexpected("The vault is not on Liana Connect.".to_string()))?;

    // All of it is read before anything is written.
    let (sender, _) = unbounded_channel();
    let backup = Backup::from_app(
        datadir.clone(),
        network,
        Arc::new(config.clone()),
        wallet.clone(),
        connect.clone(),
        &sender,
    )
    .await
    .map_err(|e| Error::Unexpected(e.to_string()))?;
    let since = match &server {
        BitcoinBackend::Bitcoind(_) => Some(history_start(&connect).await?),
        BitcoinBackend::Electrum(_) => None,
    };

    let dir = network_dir.lianad_data_directory(&id);
    if id.is_legacy() && dir.sqlite_db_file_path().exists() {
        // The folder such a vault would use holds another vault's data.
        return Err(Error::Unexpected(
            "Another vault's data is in the way.".to_string(),
        ));
    }
    // What a move that was cut short left: the vault is still on Liana
    // Connect, so nothing here is the only copy of anything.
    remove_vault_data(&dir);

    let moved = open_on(
        &datadir, network, &wallet, saved, &dir, &backup, server, since,
    )
    .await;
    match moved {
        Ok((wallet, cache, daemon)) => {
            info!("The vault moved from Liana Connect to its own server");
            Ok(Opened {
                cache,
                wallet,
                config,
                daemon,
                datadir,
            })
        }
        Err(e) => {
            warn!("The vault stays on Liana Connect: {}", e);
            remove_vault_data(&dir);
            Err(e)
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn open_on(
    datadir: &LianaDirectory,
    network: Network,
    wallet: &Wallet,
    saved: LianaWalletSettings,
    dir: &DataDirectory,
    backup: &Backup,
    server: BitcoinBackend,
    since: Option<u32>,
) -> Result<(Arc<Wallet>, Cache, Arc<dyn Daemon + Sync + Send>), Error> {
    dir.init().map_err(in_folder)?;
    let path = dir.path().canonicalize().map_err(in_folder)?;
    let config = DaemonConfig::new(
        BitcoinConfig {
            network,
            poll_interval_secs: Duration::from_secs(30),
        },
        Some(server),
        log::LevelFilter::Info,
        wallet.main_descriptor.clone(),
        DataDirectory::new(path),
    );
    let content = toml::to_string(&config).map_err(|e| Error::Config(e.to_string()))?;
    fs::write(dir.path().join("daemon.toml"), content).map_err(in_folder)?;

    let daemon = tokio::task::spawn_blocking(move || EmbeddedDaemon::start(config))
        .await
        .map_err(|e| Error::Unexpected(e.to_string()))?
        .map_err(unreachable)?;
    let looking = match since {
        Some(since) => daemon.look_for_history(since).await.map_err(no_history),
        None => Ok(()),
    };
    let daemon: Arc<dyn Daemon + Sync + Send> = Arc::new(daemon);
    let opened = match looking {
        Ok(()) => finish(datadir, network, wallet, saved, dir, backup, daemon.clone()).await,
        Err(e) => Err(e),
    };
    if opened.is_err() {
        let _ = daemon.stop().await;
    }
    let (wallet, cache) = opened?;
    Ok((wallet, cache, daemon))
}

/// Labels, drafts and addresses first, the settings file last.
async fn finish(
    datadir: &LianaDirectory,
    network: Network,
    wallet: &Wallet,
    mut saved: LianaWalletSettings,
    dir: &DataDirectory,
    backup: &Backup,
    daemon: Arc<dyn Daemon + Sync + Send>,
) -> Result<(Arc<Wallet>, Cache), Error> {
    let account = backup
        .accounts
        .first()
        .ok_or_else(|| Error::Unexpected("The vault has no account.".to_string()))?;
    let info = daemon.get_info().await?;
    restore_account(&daemon, account, &info, dir.path())
        .await
        .map_err(Error::RestoreBackup)?;
    Left::write(dir.path(), wallet, &daemon, &account.psbts).await?;

    move_into(&mut saved, wallet);
    let (opened, cache, ..) = load_application(
        saved.clone(),
        daemon.clone(),
        daemon.get_info().await?,
        datadir.clone(),
        network,
        None,
        None,
    )
    .await
    .map_err(|e| Error::Unexpected(e.to_string()))?;

    let id = wallet.id();
    let mut found = false;
    update_settings_file(
        &datadir.network_directory(network),
        |mut settings: LianaSettings| {
            // Only what the move changes: the lock and the devices stay as
            // the file has them now.
            if let Some(kept) = settings
                .wallets
                .iter_mut()
                .find(|kept| kept.wallet_id() == id)
            {
                move_into(kept, wallet);
                kept.name = opened.name.clone();
                found = true;
            }
            settings
        },
    )
    .await
    .map_err(|e| Error::Unexpected(e.to_string()))?;
    if !found {
        return Err(Error::Unexpected(
            "The vault is not in the settings file any more.".to_string(),
        ));
    }
    Ok((opened, cache))
}

/// What Liana Connect kept for the vault, into its entry of the settings file.
fn move_into(saved: &mut LianaWalletSettings, wallet: &Wallet) {
    let mut keys = wallet.keys();
    for (fingerprint, provider_key) in &wallet.provider_keys {
        // A key of a provider that was never named.
        keys.entry(*fingerprint).or_insert_with(|| KeySetting {
            name: String::new(),
            master_fingerprint: *fingerprint,
            provider_key: Some(provider_key.clone()),
            device: None,
        });
    }
    saved.name = wallet.name.clone();
    saved.alias = wallet.alias.clone();
    saved.keys = keys.into_values().collect();
    saved.hardware_wallets = wallet.hardware_wallets.clone();
    saved.remote_backend_auth = None;
    saved.start_internal_bitcoind = Some(false);
}

/// What this computer still has of a vault that moved to Liana Connect.
pub fn remove_left_behind(datadir: &LianaDirectory, network: Network, wallet: &Wallet) {
    let network_dir = datadir.network_directory(network);
    remove_vault_data(&network_dir.lianad_data_directory(&wallet.id()));
}

/// Only the files a vault's engine and its moves make: an old vault's folder
/// is the network's own, with the settings of every vault in it.
fn remove_vault_data(dir: &DataDirectory) {
    let database = dir.sqlite_db_file_path();
    for suffix in ["", "-journal", "-wal", "-shm"] {
        let mut name = database.clone().into_os_string();
        name.push(suffix);
        remove(fs::remove_file(name));
    }
    remove(fs::remove_dir_all(dir.lianad_watchonly_wallet_path()));
    remove(fs::remove_file(dir.path().join("daemon.toml")));
    for file in KEPT_FILES {
        remove(fs::remove_file(dir.path().join(file)));
    }
    // Gone only if nothing else is in it.
    let _ = fs::remove_dir(dir.path());
}

fn remove(result: io::Result<()>) {
    match result {
        Err(e) if e.kind() != io::ErrorKind::NotFound => {
            warn!("Removing what a change of server left: {}", e)
        }
        _ => {}
    }
}

/// Puts these drafts in the vault. One that spends a coin the vault has not
/// found yet is refused, so it is kept and tried again as the vault scans.
pub async fn restore_drafts(
    daemon: &Arc<dyn Daemon + Sync + Send>,
    dir: &Path,
    drafts: Vec<Psbt>,
) -> io::Result<()> {
    let mut waiting = Vec::new();
    for draft in drafts {
        if let Err(e) = daemon.update_spend_tx(&draft).await {
            tracing::debug!("A draft waits for its coins: {}", e);
            waiting.push(draft.to_string());
        }
    }
    let path = dir.join(DRAFTS_FILE);
    if waiting.is_empty() {
        remove(fs::remove_file(path));
        return Ok(());
    }
    fs::write(path, serde_json::to_vec(&waiting)?)
}

/// Tries again the drafts that wait for their coins, if there are any.
pub async fn restore_waiting_drafts(daemon: &Arc<dyn Daemon + Sync + Send>, dir: &Path) {
    let Ok(content) = fs::read(dir.join(DRAFTS_FILE)) else {
        return;
    };
    let drafts = serde_json::from_slice::<Vec<String>>(&content)
        .unwrap_or_default()
        .iter()
        .filter_map(|draft| Psbt::from_str(draft).ok())
        .collect();
    if let Err(e) = restore_drafts(daemon, dir, drafts).await {
        warn!("Keeping the drafts that wait for their coins: {}", e);
    }
}

/// A server that does not answer, or is not one for this vault, in the words
/// the page has for it.
fn unreachable(e: DaemonError) -> Error {
    match e {
        DaemonError::Start(e) if node_error(&e) => DaemonError::NodeUnreachable(e.to_string()),
        e => e,
    }
    .into()
}

fn no_history(e: DaemonError) -> Error {
    warn!("The node cannot look for the vault's transactions: {}", e);
    Error::Message(t!("settings-server-no-history"))
}

fn in_folder(e: io::Error) -> Error {
    Error::Config(e.to_string())
}

#[cfg(test)]
mod tests;
