//! Settings is the module to handle the GUI settings file.
//! The settings file is used by the GUI to store useful information.
pub mod fiat;
pub mod talia_copy;
pub mod ui;

pub use ui::SettingsUI;

use liana_ui::component::device::{Brand, Link, Model};

use std::collections::HashMap;

use async_fd_lock::LockWrite;
use liana::descriptors::LianaDescriptor;
use serde::de::DeserializeOwned;
use std::io::SeekFrom;
use tokio::fs::OpenOptions;
use tokio::io::AsyncSeekExt;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use liana::miniscript::bitcoin::bip32::Fingerprint;
use liana_ui::component::form;
use serde::{Deserialize, Serialize};

use iced::Task;
use liana::miniscript::bitcoin;
use lianad::commands::ListCoinsResult;

use crate::{
    app::{self, state::State},
    backup::{Key, KeyRole, KeyType},
    dir::{LianaDirectory, NetworkDirectory},
    hw::HardwareWalletConfig,
    services::connect::client::backend::{api, BackendWalletClient},
    utils::serde::ok_or_none,
};

pub const SETTINGS_FILE_NAME: &str = "settings.json";

/// Trait for application-level settings.
///
/// This trait combines data operations with UI abstraction. Each implementation
/// specifies its own message type and UI component, following the Installer pattern.
pub trait SettingsTrait: Clone + Default + Serialize + DeserializeOwned + Send + 'static {
    /// The wallet settings type.
    type Wallet: WalletSettingsTrait;

    /// The message type used by the settings UI.
    type Message: Send + 'static;

    /// The settings UI component type.
    /// Must implement both SettingsUI (for settings-specific logic) and State
    /// (for the unified panel interface that App uses).
    type UI: SettingsUI<Self::Message> + State;

    /// Load settings from the network directory.
    fn from_file(network_dir: &NetworkDirectory) -> Result<Self, SettingsError>;

    /// Get the list of wallet settings.
    fn wallets(&self) -> &[Self::Wallet];

    /// Get mutable access to wallet settings.
    fn wallets_mut(&mut self) -> &mut Vec<Self::Wallet>;

    /// Create an App from Liana Connect remote backend data.
    ///
    /// Returns `None` if this settings type doesn't support Liana Connect login.
    /// Only `LianaSettings` implements this; other settings types return `None`.
    ///
    /// This method allows the generic `Tab<I, S, M>` to handle the Login -> App
    /// transition in a type-safe way without unsafe code.
    #[allow(unused_variables)]
    #[allow(clippy::type_complexity, clippy::too_many_arguments)]
    fn create_app_for_remote_backend(
        wallet_id: WalletId,
        remote_backend: BackendWalletClient,
        wallet: api::Wallet,
        coins: ListCoinsResult,
        user_settings: api::UserSettings,
        liana_dir: LianaDirectory,
        network: bitcoin::Network,
        config: app::Config,
    ) -> Option<Result<(app::App<Self>, Task<app::message::Message>), SettingsError>>
    where
        Self: Sized,
    {
        // Default implementation: not supported
        None
    }

    /// Talia: Talia's own fields of these settings, for the copy kept
    /// beside the file (decided 2026-12-20), with what a later version
    /// added to the `previous` copy. `None` for settings that keep none.
    fn talia_copy(
        &self,
        previous: Option<&talia_copy::VaultsCopy>,
    ) -> Option<talia_copy::VaultsCopy> {
        let _ = previous;
        None
    }

    /// Talia: fills in from the copy what Liana's format dropped.
    fn restore_talia_copy(&mut self, copy: &talia_copy::VaultsCopy) {
        let _ = copy;
    }
}

/// Trait for wallet-level settings.
pub trait WalletSettingsTrait: Clone + Serialize + DeserializeOwned + Send + 'static {
    /// Get the wallet's display name.
    fn name(&self) -> &str;
    /// Get an optional user-defined alias for the wallet.
    fn alias(&self) -> Option<&str>;
    /// Get the checksum portion of the wallet's descriptor.
    fn descriptor_checksum(&self) -> &str;
    /// Get the Unix timestamp when this wallet was created/pinned (used for wallet identification).
    fn pinned_at(&self) -> Option<i64>;
    /// Get the unique identifier for this wallet (combines checksum and timestamp).
    fn wallet_id(&self) -> WalletId;
    /// Get the list of key settings (aliases and provider metadata) for this wallet.
    fn keys(&self) -> &[KeySetting];
    /// Get the list of hardware wallet configurations registered with this wallet.
    fn hardware_wallets(&self) -> &[HardwareWalletConfig];
    /// Get the remote backend authentication config, if this wallet uses a remote backend.
    fn remote_backend_auth(&self) -> Option<&AuthConfig>;
    /// Get the fiat price conversion settings for this wallet.
    fn fiat_price(&self) -> Option<&fiat::PriceSetting>;
    /// Get a map of key fingerprints to their user-defined aliases.
    fn keys_aliases(&self) -> HashMap<Fingerprint, String>;
    /// Get a map of key fingerprints to their third-party provider information.
    fn provider_keys(&self) -> HashMap<Fingerprint, ProviderKey>;
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct LianaSettings {
    pub wallets: Vec<LianaWalletSettings>,
}

/// Talia: the signing device each key is on, as this computer's vaults
/// keep it, every network's (decided 2026-11-30). A vault made before
/// Talia kept devices knows none of its own; the same key in another vault
/// may. Talia's own record first, then the brand a vault was registered
/// on. Two records that disagree say nothing, but for two Ledgers: a
/// Ledger then, its model asked.
pub fn key_devices_everywhere(datadir: &LianaDirectory) -> HashMap<Fingerprint, Model> {
    let mut kept: HashMap<Fingerprint, Vec<Model>> = HashMap::new();
    let mut registered: HashMap<Fingerprint, Vec<Model>> = HashMap::new();
    for network in [
        bitcoin::Network::Bitcoin,
        bitcoin::Network::Testnet4,
        bitcoin::Network::Testnet,
        bitcoin::Network::Signet,
        bitcoin::Network::Regtest,
    ] {
        let Ok(settings) = LianaSettings::from_file(&datadir.network_directory(network)) else {
            continue;
        };
        for wallet in &settings.wallets {
            for (fingerprint, model) in wallet.key_devices() {
                kept.entry(fingerprint).or_default().push(model);
            }
            for (fingerprint, model) in wallet.registered_devices() {
                registered.entry(fingerprint).or_default().push(model);
            }
        }
    }
    let agreed = |models: Vec<Model>| -> Option<Model> {
        let first = *models.first()?;
        if models.iter().all(|model| *model == first) {
            Some(first)
        } else if models.iter().all(|model| model.brand() == Brand::Ledger) {
            Some(Model::Ledger)
        } else {
            None
        }
    };
    let mut devices: HashMap<Fingerprint, Model> = HashMap::new();
    for (fingerprint, models) in registered {
        if let Some(model) = agreed(models) {
            devices.insert(fingerprint, model);
        }
    }
    // Talia's own record names the model: it wins over a brand alone.
    for (fingerprint, models) in kept {
        if let Some(model) = agreed(models) {
            devices.insert(fingerprint, model);
        }
    }
    devices
}

/// Talia: the names this computer's other vaults keep for the device of
/// this kind and fingerprint, every network's (decided 2026-12-01): the
/// names it holds those vaults under. A Coldcard Q signing by QR codes
/// cannot list its vaults, and refuses a second vault under a name it
/// holds. The vault of `checksum` itself is left out.
pub fn names_held_elsewhere(
    datadir: &LianaDirectory,
    kind: &str,
    fingerprint: Fingerprint,
    checksum: &str,
) -> Vec<String> {
    let mut names = Vec::new();
    for network in [
        bitcoin::Network::Bitcoin,
        bitcoin::Network::Testnet4,
        bitcoin::Network::Testnet,
        bitcoin::Network::Signet,
        bitcoin::Network::Regtest,
    ] {
        let Ok(settings) = LianaSettings::from_file(&datadir.network_directory(network)) else {
            continue;
        };
        for wallet in settings
            .wallets
            .iter()
            .filter(|wallet| wallet.descriptor_checksum != checksum)
        {
            names.extend(
                wallet
                    .device_names
                    .iter()
                    .filter(|kept| kept.kind == kind && kept.fingerprint == fingerprint)
                    .map(|kept| kept.name.clone()),
            );
        }
    }
    names
}

impl LianaSettings {
    pub fn from_file(network_dir: &NetworkDirectory) -> Result<LianaSettings, SettingsError> {
        let mut path = network_dir.path().to_path_buf();
        path.push(SETTINGS_FILE_NAME);

        std::fs::read(path)
            .map_err(|e| match e.kind() {
                std::io::ErrorKind::NotFound => SettingsError::NotFound,
                _ => SettingsError::ReadingFile(format!("Reading settings file: {e}")),
            })
            .and_then(|file_content| {
                serde_json::from_slice::<LianaSettings>(&file_content)
                    .map_err(|e| SettingsError::ReadingFile(format!("Parsing settings file: {e}")))
            })
            .map(|mut settings| {
                // Talia: what Liana dropped, from Talia's copy (decided
                // 2026-12-20).
                if let Some(copy) = talia_copy::VaultsCopy::read(network_dir) {
                    copy.restore_into(&mut settings);
                }
                settings
            })
    }
}

impl SettingsTrait for LianaSettings {
    type Wallet = LianaWalletSettings;
    type Message = crate::app::message::Message;
    type UI = crate::app::state::LianaSettingsUI;

    fn from_file(network_dir: &NetworkDirectory) -> Result<Self, SettingsError> {
        LianaSettings::from_file(network_dir)
    }

    fn wallets(&self) -> &[Self::Wallet] {
        &self.wallets
    }

    fn wallets_mut(&mut self) -> &mut Vec<Self::Wallet> {
        &mut self.wallets
    }

    fn talia_copy(
        &self,
        previous: Option<&talia_copy::VaultsCopy>,
    ) -> Option<talia_copy::VaultsCopy> {
        Some(talia_copy::VaultsCopy::of(self, previous))
    }

    fn restore_talia_copy(&mut self, copy: &talia_copy::VaultsCopy) {
        copy.restore_into(self);
    }

    fn create_app_for_remote_backend(
        wallet_id: WalletId,
        remote_backend: BackendWalletClient,
        wallet: api::Wallet,
        coins: ListCoinsResult,
        _user_settings: api::UserSettings,
        liana_dir: LianaDirectory,
        network: bitcoin::Network,
        config: app::Config,
    ) -> Option<Result<(app::App<Self>, Task<app::message::Message>), SettingsError>> {
        Some(crate::gui::tab::create_app_with_remote_backend(
            wallet_id,
            remote_backend,
            wallet,
            coins,
            liana_dir,
            network,
            config,
        ))
    }
}

/// Backward compatibility type alias.
pub type Settings = LianaSettings;

pub async fn update_settings_file<S, F>(
    network_dir: &NetworkDirectory,
    updater: F,
) -> Result<(), SettingsError>
where
    S: SettingsTrait,
    F: FnOnce(S) -> S,
{
    let path = network_dir.path().join(SETTINGS_FILE_NAME);

    // Talia: the lock is taken on the file the path names now (decided
    // 2026-12-01). The file is replaced whole below, so a writer that
    // waited on the one it replaced opens it again.
    let (file_exists, mut file) = loop {
        let file_exists = tokio::fs::try_exists(&path).await.unwrap_or(false);
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .await
            .map_err(|e| SettingsError::ReadingFile(format!("Opening file: {e}")))?
            .lock_write()
            .await
            .map_err(|e| SettingsError::ReadingFile(format!("Locking file: {e:?}")))?;
        if still_at(file.inner(), &path).await {
            break (file_exists, file);
        }
    };

    let mut settings: S = if file_exists {
        let mut file_content = Vec::new();
        file.read_to_end(&mut file_content)
            .await
            .map_err(|e| SettingsError::ReadingFile(format!("Reading file content: {e}")))?;

        serde_json::from_slice::<S>(&file_content)
            .map_err(|e| SettingsError::ReadingFile(e.to_string()))?
    } else {
        S::default()
    };

    // Talia: what Liana dropped comes back from Talia's copy, and is
    // written to both below (decided 2026-12-20).
    let previous_copy = talia_copy::VaultsCopy::read(network_dir);
    if let Some(copy) = &previous_copy {
        settings.restore_talia_copy(copy);
    }

    let settings = updater(settings);

    if settings.wallets().is_empty() {
        tokio::fs::remove_file(&path)
            .await
            .map_err(|e| SettingsError::ReadingFile(e.to_string()))?;
        if settings.talia_copy(None).is_some() {
            talia_copy::VaultsCopy::remove(network_dir);
        }
        return Ok(());
    }

    let content = serde_json::to_vec_pretty(&settings)
        .map_err(|e| SettingsError::WritingFile(format!("Failed to serialize settings: {e}")))?;

    // Talia: the copy first, while this file is held (decided 2026-12-20).
    if let Some(copy) = settings.talia_copy(previous_copy.as_ref()) {
        copy.write(network_dir);
    }

    // Talia: the file is replaced whole, never rewritten in place (decided
    // 2026-12-01): a crash in the middle of a write left broken JSON, and
    // every vault of the network gone from the launcher. The new content
    // goes to a file beside it, with its permissions, reaches the disk,
    // then takes its name. Elsewhere than on Unix (no file there can be
    // renamed over while held open) and when that fails, it is written in
    // place as before.
    #[cfg(unix)]
    match replace_whole(&path, file.inner(), &content).await {
        Ok(()) => return Ok(()),
        Err(e) => tracing::warn!("Settings file not replaced whole, written in place: {e}"),
    }

    file.seek(SeekFrom::Start(0))
        .await
        .map_err(|e| SettingsError::WritingFile(format!("Failed to seek to start of file: {e}")))?;

    file.write_all(&content).await.map_err(|e| {
        tracing::warn!("failed to write to file: {:?}", e);
        SettingsError::WritingFile(e.to_string())
    })?;

    file.inner_mut()
        .set_len(content.len() as u64)
        .await
        .map_err(|e| SettingsError::WritingFile(format!("Failed to truncate file: {e}")))?;

    crate::talia_lock::keep_private(&path).await;
    Ok(())
}

/// Talia: whether an open file is still the one at `path` (decided
/// 2026-12-01): not replaced, nor removed, since it was opened.
async fn still_at(file: &tokio::fs::File, path: &std::path::Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        match (file.metadata().await, tokio::fs::metadata(path).await) {
            (Ok(open), Ok(named)) => open.dev() == named.dev() && open.ino() == named.ino(),
            _ => false,
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (file, path);
        true
    }
}

/// Talia: `content` written to a file beside `path`, with the permissions of
/// `current`, flushed to disk, then renamed over `path` (decided
/// 2026-12-01). The file beside it is removed when anything fails.
#[cfg(unix)]
async fn replace_whole(
    path: &std::path::Path,
    current: &tokio::fs::File,
    content: &[u8],
) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let tmp = path.with_extension("json.tmp");
    // Talia: the file holds the vaults' lock verifiers, so it is its
    // owner's only, whatever it was before (decided 2026-12-01).
    let mut permissions = current.metadata().await?.permissions();
    permissions.set_mode(permissions.mode() & 0o600);
    let write = async {
        let mut out = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp)
            .await?;
        out.set_permissions(permissions).await?;
        out.write_all(content).await?;
        out.sync_all().await?;
        drop(out);
        tokio::fs::rename(&tmp, path).await?;
        // The new name reaches the disk too.
        if let Some(dir) = path.parent() {
            if let Ok(dir) = std::fs::File::open(dir) {
                let _ = dir.sync_all();
            }
        }
        Ok(())
    };
    let res = write.await;
    if res.is_err() {
        let _ = tokio::fs::remove_file(&tmp).await;
    }
    res
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct AuthConfig {
    pub email: String,
    pub wallet_id: String,
    // Stable Liana-Connect user identifier (JWT `sub`). Optional only to allow
    // legacy settings files (pre user_id) to deserialize; populated on next login.
    #[serde(default)]
    pub user_id: Option<String>,
    // legacy field, refresh_token is now stored in the connect cache file
    // Keep it in case, user want to open the wallet with a previous Liana-GUI version.
    // Field cannot be ignored as the settings file is override during settings update.
    // TODO: remove later after multiple versions.
    pub refresh_token: Option<String>,
}

impl AuthConfig {
    pub fn new(user_id: String, email: String, wallet_id: String) -> Self {
        Self {
            email,
            wallet_id,
            user_id: Some(user_id),
            refresh_token: None,
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct LianaWalletSettings {
    pub name: String,
    pub alias: Option<String>,
    pub descriptor_checksum: String,
    pub pinned_at: Option<i64>,
    // if wallet is using remote backend, then this information is stored on the remote backend
    // wallet metadata
    #[serde(default)]
    pub keys: Vec<KeySetting>,
    // if wallet is using remote backend, then this information is stored on the remote backend
    // wallet metadata
    #[serde(default)]
    pub hardware_wallets: Vec<HardwareWalletConfig>,
    pub remote_backend_auth: Option<AuthConfig>,
    /// Start internal bitcoind executable.
    /// if None, the app must refer to the gui.toml start_internal_bitcoind field.
    pub start_internal_bitcoind: Option<bool>,
    // If the settings file contains a currency or source that is no longer supported, the price
    // setting will be set to None during deserialization and the user will need to reconfigure it.
    #[serde(default, deserialize_with = "ok_or_none")]
    pub fiat_price: Option<fiat::PriceSetting>,
    /// Leave the common derivation paths of BIP138 out of the encrypted descriptor backup.
    #[serde(default)]
    pub encrypted_backup_privacy_mode: bool,
    /// Talia: the name each signing device holds this vault under, kept
    /// when the device registers it (decided 2026-12-01). Left out of the
    /// file while empty, and unknown to a version that does not have it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub device_names: Vec<DeviceName>,
    /// Talia: how each key's device signs, where the client said (decided
    /// 2026-12-01): a Coldcard Q by its cable or by QR codes. Left out of
    /// the file while empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub key_links: Vec<KeyLink>,
    /// Talia: the vault's lock, Touch ID or a password (decided 2026-12-01).
    /// Kept with the vault, so removing the vault from this Mac removes its
    /// lock. Left out of the file while there is none; a file without it
    /// reads as Off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lock: Option<crate::talia_lock::VaultLock>,
}

/// Talia: how one key's device signs (decided 2026-12-01), by the ids of
/// `liana_ui::component::device::Link`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct KeyLink {
    pub fingerprint: Fingerprint,
    pub link: String,
}

impl KeyLink {
    /// Sets how `fingerprint`'s device signs, replacing what was kept.
    pub fn record(links: &mut Vec<KeyLink>, fingerprint: Fingerprint, link: Link) {
        links.retain(|kept| kept.fingerprint != fingerprint);
        links.push(KeyLink {
            fingerprint,
            link: link.id().to_string(),
        });
    }
}

/// Talia: the name one signing device registered a vault under (decided
/// 2026-12-01). A Coldcard and a Jade find the vault by it, and a Ledger's
/// registration token holds it. `kind` is the device kind as
/// `HardwareWalletConfig` writes it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct DeviceName {
    pub kind: String,
    pub fingerprint: Fingerprint,
    pub name: String,
}

impl DeviceName {
    /// Sets the name `kind` and `fingerprint` hold the vault under,
    /// replacing an older one.
    pub fn record(names: &mut Vec<DeviceName>, kind: &str, fingerprint: Fingerprint, name: &str) {
        match names
            .iter_mut()
            .find(|n| n.kind == kind && n.fingerprint == fingerprint)
        {
            Some(kept) => kept.name = name.to_string(),
            None => names.push(DeviceName {
                kind: kind.to_string(),
                fingerprint,
                name: name.to_string(),
            }),
        }
    }
}

impl LianaWalletSettings {
    pub fn from_file<F>(
        network_dir: &NetworkDirectory,
        selecter: F,
    ) -> Result<Option<Self>, SettingsError>
    where
        F: FnMut(&LianaWalletSettings) -> bool,
    {
        LianaSettings::from_file(network_dir).map(|cache| cache.wallets.into_iter().find(selecter))
    }

    pub fn keys_aliases(&self) -> HashMap<Fingerprint, String> {
        let mut map = HashMap::new();
        for key in self.keys.iter().filter(|k| !k.name.is_empty()) {
            map.insert(key.master_fingerprint, key.name.clone());
        }
        map
    }

    /// Talia: the number of keys the list of vaults names (decided
    /// 2026-12-20), as before the file kept a key's device without its
    /// name: none for a vault on a remote backend, whose keys are the
    /// backend's, and none for a vault added from a bare descriptor. This
    /// file then holds only the keys whose devices this computer saw,
    /// which is not the vault's count.
    pub fn listed_key_count(&self) -> usize {
        let named = self.keys.iter().any(|key| !key.name.is_empty());
        if self.remote_backend_auth.is_some() || !named {
            0
        } else {
            self.keys.len()
        }
    }

    /// Talia: the signing device each key is on, where it is known.
    pub fn key_devices(&self) -> HashMap<Fingerprint, Model> {
        self.keys
            .iter()
            .filter_map(|key| Some((key.master_fingerprint, key.device.as_ref()?.model()?)))
            .collect()
    }

    /// Talia: how each key's device signs, where it is known.
    pub fn key_links(&self) -> HashMap<Fingerprint, Link> {
        self.key_links
            .iter()
            .filter_map(|kept| Some((kept.fingerprint, Link::from_id(&kept.link)?)))
            .collect()
    }

    /// Talia: the brand each key was registered on (Liana's record of the
    /// devices the vault was shown to). A BitBox of unknown model is not
    /// one or the other.
    pub fn registered_devices(&self) -> HashMap<Fingerprint, Model> {
        self.hardware_wallets
            .iter()
            .filter_map(|device| {
                let model = Model::of_kind(&device.kind.to_lowercase())?;
                (model != Model::BitBox02).then_some((device.fingerprint, model))
            })
            .collect()
    }

    pub fn provider_keys(&self) -> HashMap<Fingerprint, ProviderKey> {
        let mut map = HashMap::new();
        for (fingerprint, provider_key) in self
            .keys
            .iter()
            .filter_map(|k| k.provider_key.as_ref().map(|pk| (k.master_fingerprint, pk)))
        {
            map.insert(fingerprint, provider_key.clone());
        }
        map
    }

    pub fn update_alias(&mut self, key: &Fingerprint, alias: &str) {
        let key_aliases = self.keys_aliases();
        if key_aliases.contains_key(key) {
            self.keys = self
                .keys
                .clone()
                .into_iter()
                .map(|mut ks| {
                    if ks.master_fingerprint == *key {
                        ks.name = alias.into();
                        ks
                    } else {
                        ks
                    }
                })
                .collect();
        }
    }

    pub fn wallet_id(&self) -> WalletId {
        WalletId {
            timestamp: self.pinned_at,
            descriptor_checksum: self.descriptor_checksum.clone(),
        }
    }
}

impl WalletSettingsTrait for LianaWalletSettings {
    fn name(&self) -> &str {
        &self.name
    }

    fn alias(&self) -> Option<&str> {
        self.alias.as_deref()
    }

    fn descriptor_checksum(&self) -> &str {
        &self.descriptor_checksum
    }

    fn pinned_at(&self) -> Option<i64> {
        self.pinned_at
    }

    fn wallet_id(&self) -> WalletId {
        LianaWalletSettings::wallet_id(self)
    }

    fn keys(&self) -> &[KeySetting] {
        &self.keys
    }

    fn hardware_wallets(&self) -> &[HardwareWalletConfig] {
        &self.hardware_wallets
    }

    fn remote_backend_auth(&self) -> Option<&AuthConfig> {
        self.remote_backend_auth.as_ref()
    }

    fn fiat_price(&self) -> Option<&fiat::PriceSetting> {
        self.fiat_price.as_ref()
    }

    fn keys_aliases(&self) -> HashMap<Fingerprint, String> {
        LianaWalletSettings::keys_aliases(self)
    }

    fn provider_keys(&self) -> HashMap<Fingerprint, ProviderKey> {
        LianaWalletSettings::provider_keys(self)
    }
}

/// Backward compatibility type alias.
pub type WalletSettings = LianaWalletSettings;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WalletId {
    pub timestamp: Option<i64>,
    pub descriptor_checksum: String,
}

impl WalletId {
    pub fn new(descriptor_checksum: String, timestamp: Option<i64>) -> Self {
        WalletId {
            timestamp,
            descriptor_checksum,
        }
    }
    pub fn generate(descriptor: &LianaDescriptor) -> Self {
        WalletId {
            timestamp: Some(chrono::Utc::now().timestamp()),
            descriptor_checksum: descriptor
                .to_string()
                .split_once('#')
                .map(|(_, checksum)| checksum)
                .expect("LianaDescriptor.to_string() always include the checksum")
                .to_string(),
        }
    }
    pub fn is_legacy(&self) -> bool {
        self.timestamp.is_none()
    }
}

impl std::fmt::Display for WalletId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(t) = self.timestamp {
            write!(f, "{}-{}", self.descriptor_checksum, t)
        } else {
            write!(f, "{}", self.descriptor_checksum)
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq, Hash)]
pub struct Provider {
    pub uuid: String,
    pub name: String,
}

impl From<liana_connect::wallets::api::Provider> for Provider {
    fn from(provider: liana_connect::wallets::api::Provider) -> Self {
        Self {
            uuid: provider.uuid,
            name: provider.name,
        }
    }
}

impl From<liana_connect::keys::api::Provider> for Provider {
    fn from(provider: liana_connect::keys::api::Provider) -> Self {
        Self {
            uuid: provider.uuid,
            name: provider.name,
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq, Hash)]
pub struct ProviderKey {
    pub uuid: String,
    pub token: String,
    pub provider: Provider,
}

impl From<liana_connect::wallets::api::ProviderKey> for ProviderKey {
    fn from(pk: liana_connect::wallets::api::ProviderKey) -> Self {
        Self {
            uuid: pk.uuid.clone(),
            token: pk.token.clone(),
            provider: pk.provider.into(),
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct KeySetting {
    pub name: String,
    pub master_fingerprint: Fingerprint,
    pub provider_key: Option<ProviderKey>,
    /// Talia: the signing device this key is on (decided 2026-11-30), as
    /// Talia for iPhone keeps it (`keyDevices`), so a key whose device is
    /// not plugged in is not asked about again. Left out of the file while
    /// unknown, and unknown to a version that does not have it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<KeyDevice>,
}

/// The signing device a key is on: its brand and, where known, its model,
/// by the ids of `liana_ui::component::device::Model`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct KeyDevice {
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

impl KeyDevice {
    pub fn of(model: Model) -> Self {
        Self {
            kind: model.brand().name().to_lowercase(),
            model: model.is_exact().then(|| model.id().to_string()),
        }
    }

    /// The model the record names: its own, or the brand's when the model
    /// was never kept or is one this version does not know.
    pub fn model(&self) -> Option<Model> {
        self.model
            .as_deref()
            .and_then(Model::from_id)
            .or(match self.kind.as_str() {
                "ledger" => Some(Model::Ledger),
                "krux" => Some(Model::Krux),
                "coldcard" => Some(Model::Coldcard),
                "jade" => Some(Model::Jade),
                "specter" => Some(Model::Specter),
                _ => None,
            })
    }
}

impl KeySetting {
    pub fn to_backup(&self) -> Key {
        if let Some(provider_key) = &self.provider_key {
            if let Ok(metadata) = serde_json::to_value(provider_key) {
                return Key {
                    key: self.master_fingerprint,
                    alias: Some(self.name.clone()),
                    role: None,
                    key_type: Some(KeyType::ThirdParty),
                    proprietary: metadata,
                };
            }
        }
        Key {
            key: self.master_fingerprint,
            alias: Some(self.name.clone()),
            role: None,
            key_type: None,
            proprietary: serde_json::Value::Null,
        }
    }

    pub fn from_backup(
        name: String,
        fg: Fingerprint,
        _role: Option<KeyRole>,
        key_type: Option<KeyType>,
        metadata: serde_json::Value,
    ) -> Option<Self> {
        if let Some(KeyType::ThirdParty) = key_type {
            let provider_key = serde_json::from_value(metadata).ok();
            Some(Self {
                name,
                master_fingerprint: fg,
                provider_key,
                device: None,
            })
        } else {
            Some(Self {
                name,
                master_fingerprint: fg,
                provider_key: None,
                device: None,
            })
        }
    }

    pub fn to_form(&self) -> form::Value<String> {
        form::Value {
            value: self.name.clone(),
            warning: None,
            valid: true,
        }
    }

    pub fn name(&self) -> String {
        self.name.clone()
    }

    pub fn has_name(&self) -> bool {
        !self.name.is_empty()
    }
}

#[derive(PartialEq, Eq, Debug, Clone)]
pub enum SettingsError {
    NotFound,
    ReadingFile(String),
    DeletingFile(String),
    WritingFile(String),
    Unexpected(String),
}
impl std::fmt::Display for SettingsError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Self::NotFound => write!(f, "Settings file not found"),
            Self::ReadingFile(e) => write!(f, "Error while reading file: {e}"),
            Self::DeletingFile(e) => write!(f, "Error while deleting file: {e}"),
            Self::WritingFile(e) => write!(f, "Error while writing file: {e}"),
            Self::Unexpected(e) => write!(f, "Unexpected error: {e}"),
        }
    }
}

/// global settings.
pub mod global {
    use super::talia_copy::GlobalCopy;
    use crate::dir::LianaDirectory;
    use async_hwi::bitbox::{ConfigError, NoiseConfig, NoiseConfigData};
    use fs2::FileExt;
    use liana_i18n::SupportedLocale;
    use liana_ui::theme::Appearance;
    use serde::{Deserialize, Serialize};
    use std::fs::OpenOptions;
    use std::io::{Read, Seek, SeekFrom, Write};
    use std::path::PathBuf;

    pub const DEFAULT_FILE_NAME: &str = "global_settings.json";

    #[derive(Debug, Deserialize, Serialize, Clone, PartialEq)]
    pub struct WindowConfig {
        pub width: f32,
        pub height: f32,
    }

    #[derive(Debug, Deserialize, Serialize, Default)]
    pub struct GlobalSettings {
        pub bitbox: Option<BitboxSettings>,
        pub window_config: Option<WindowConfig>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub locale: Option<String>,
        /// Talia: the menu is collapsed to its icons (decided 2026-11-30).
        /// It was first saved as `sidebar_hidden`, when the arrow hid the
        /// menu; a file from then is read the same.
        #[serde(
            default,
            alias = "sidebar_hidden",
            skip_serializing_if = "Option::is_none"
        )]
        pub sidebar_collapsed: Option<bool>,
        /// Look for a signed "new version" notice (decided 2026-11-30). On
        /// unless switched off in Settings.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub update_notice: Option<bool>,
        /// Talia: Light, Dark or the computer's own appearance, as chosen in
        /// Settings > General (decided 2026-12-01): "system", "light" or
        /// "dark". System when nothing is saved.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub appearance: Option<String>,
        /// Talia: balances hidden with the eye beside the Vault page's
        /// balance (decided 2026-12-02). Shown when nothing is saved.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub amounts_hidden: Option<bool>,
    }

    impl GlobalSettings {
        pub fn path(global_datadir: &LianaDirectory) -> PathBuf {
            global_datadir.path().join(DEFAULT_FILE_NAME)
        }

        pub fn load_window_config(path: &PathBuf) -> Option<WindowConfig> {
            let mut ret = None;
            if let Err(e) = Self::update(path, |s| ret = s.window_config.clone(), false) {
                tracing::error!("Failed to load window config: {e}");
            }
            ret
        }

        pub fn update_window_config(
            path: &PathBuf,
            window_config: &WindowConfig,
        ) -> Result<(), String> {
            Self::update(
                path,
                |s| s.window_config = Some(window_config.clone()),
                true,
            )
        }

        pub fn load_locale(path: &PathBuf) -> SupportedLocale {
            let mut ret = None;
            if let Err(e) = Self::update(path, |s| ret = s.locale.clone(), false) {
                tracing::error!("Failed to load locale: {e}");
            }
            ret.as_deref()
                .and_then(|locale| locale.parse().ok())
                .unwrap_or_else(SupportedLocale::from_system)
        }

        pub fn update_locale(path: &PathBuf, locale: SupportedLocale) -> Result<(), String> {
            Self::update(path, |s| s.locale = Some(locale.code().to_string()), true)
        }

        /// Whether the user collapsed the menu to its icons. Not collapsed
        /// when nothing is saved or the file cannot be read.
        pub fn load_sidebar_collapsed(path: &PathBuf) -> bool {
            let mut ret = None;
            if let Err(e) = Self::update(path, |s| ret = s.sidebar_collapsed, false) {
                tracing::error!("Failed to load the menu's state: {e}");
            }
            ret.unwrap_or(false)
        }

        pub fn update_sidebar_collapsed(path: &PathBuf, collapsed: bool) -> Result<(), String> {
            Self::update(path, |s| s.sidebar_collapsed = Some(collapsed), true)
        }

        /// Whether balances are hidden. Shown when nothing is saved or the
        /// file cannot be read.
        pub fn load_amounts_hidden(path: &PathBuf) -> bool {
            let mut ret = None;
            if let Err(e) = Self::update(path, |s| ret = s.amounts_hidden, false) {
                tracing::error!("Failed to load whether balances are hidden: {e}");
            }
            ret.unwrap_or(false)
        }

        pub fn update_amounts_hidden(path: &PathBuf, hidden: bool) -> Result<(), String> {
            Self::update(path, |s| s.amounts_hidden = Some(hidden), true)
        }

        pub fn load_update_notice(path: &PathBuf) -> bool {
            let mut ret = None;
            if let Err(e) = Self::update(path, |s| ret = s.update_notice, false) {
                tracing::error!("Failed to load the new version setting: {e}");
            }
            ret.unwrap_or(true)
        }

        pub fn update_update_notice(path: &PathBuf, enabled: bool) -> Result<(), String> {
            Self::update(path, |s| s.update_notice = Some(enabled), true)
        }

        /// Talia: the appearance chosen in Settings. System when nothing is
        /// saved, the value is unknown or the file cannot be read.
        pub fn load_appearance(path: &PathBuf) -> Appearance {
            let mut ret = None;
            if let Err(e) = Self::update(path, |s| ret = s.appearance.clone(), false) {
                tracing::error!("Failed to load the appearance: {e}");
            }
            ret.as_deref()
                .and_then(Appearance::from_code)
                .unwrap_or_default()
        }

        pub fn update_appearance(path: &PathBuf, appearance: Appearance) -> Result<(), String> {
            Self::update(
                path,
                |s| s.appearance = Some(appearance.code().to_string()),
                true,
            )
        }

        pub fn load_bitbox_settings(path: &PathBuf) -> Result<Option<BitboxSettings>, String> {
            let mut ret = None;
            Self::update(path, |s| ret = s.bitbox.clone(), false)?;
            Ok(ret)
        }

        pub fn update_bitbox_settings(
            path: &PathBuf,
            bitbox: &BitboxSettings,
        ) -> Result<(), String> {
            Self::update(path, |s| s.bitbox = Some(bitbox.clone()), true)
        }

        pub fn update<F>(path: &PathBuf, mut update: F, mut write: bool) -> Result<(), String>
        where
            F: FnMut(&mut GlobalSettings),
        {
            let exists = path.is_file();

            let (mut global_settings, file) = if exists {
                let mut file = OpenOptions::new()
                    .read(true)
                    .write(true)
                    .create(true)
                    .truncate(false)
                    .open(path)
                    .map_err(|e| format!("Opening file: {e}"))?;

                file.lock_exclusive()
                    .map_err(|e| format!("Locking file: {e}"))?;

                let mut content = String::new();
                file.read_to_string(&mut content)
                    .map_err(|e| format!("Reading file: {e}"))?;

                if !write {
                    fs2::FileExt::unlock(&file).map_err(|e| format!("Unlocking file: {e}"))?;
                }

                (
                    serde_json::from_str::<GlobalSettings>(&content).map_err(|e| e.to_string())?,
                    Some(file),
                )
            } else {
                (GlobalSettings::default(), None)
            };

            // Talia: Talia's preferences Liana dropped come back from
            // Talia's copy, and are written to both below (decided
            // 2026-12-20).
            let previous_copy = GlobalCopy::read(path);
            if let Some(copy) = &previous_copy {
                copy.restore_into(&mut global_settings);
            }

            update(&mut global_settings);

            if !exists
                && global_settings.bitbox.is_none()
                && global_settings.window_config.is_none()
                && global_settings.locale.is_none()
                && global_settings.sidebar_collapsed.is_none()
                && global_settings.update_notice.is_none()
                && global_settings.appearance.is_none()
                && global_settings.amounts_hidden.is_none()
            {
                write = false;
            }

            if write {
                let mut file = if let Some(file) = file {
                    file
                } else {
                    let file = OpenOptions::new()
                        .read(true)
                        .write(true)
                        .create(true)
                        .truncate(false)
                        .open(path)
                        .map_err(|e| format!("Opening file: {e}"))?;

                    file.lock_exclusive()
                        .map_err(|e| format!("Locking file: {e}"))?;
                    file
                };
                let content = serde_json::to_vec_pretty(&global_settings)
                    .map_err(|e| format!("Failed to serialize GlobalSettings: {e}"))?;

                // Talia: the copy first, while this file is held.
                GlobalCopy::of(&global_settings, previous_copy.as_ref()).write(path);

                file.seek(SeekFrom::Start(0))
                    .map_err(|e| format!("Failed to seek file: {e}"))?;

                file.write_all(&content)
                    .map_err(|e| format!("Failed to write file: {e}"))?;
                file.set_len(content.len() as u64)
                    .map_err(|e| format!("Failed to truncate file: {e}"))?;
                fs2::FileExt::unlock(&file).map_err(|e| format!("Unlocking file: {e}"))?;
            }

            Ok(())
        }
    }

    #[derive(Debug, Deserialize, Serialize, Clone)]
    pub struct BitboxSettings {
        pub noise_config: NoiseConfigData,
    }

    pub struct PersistedBitboxNoiseConfig {
        file_path: PathBuf,
    }

    impl async_hwi::bitbox::api::Threading for PersistedBitboxNoiseConfig {}

    impl PersistedBitboxNoiseConfig {
        /// Creates a new persisting noise config, which stores the pairing information in "bitbox.json"
        /// in the provided directory.
        pub fn new(global_datadir: &LianaDirectory) -> PersistedBitboxNoiseConfig {
            PersistedBitboxNoiseConfig {
                file_path: GlobalSettings::path(global_datadir),
            }
        }
    }

    impl NoiseConfig for PersistedBitboxNoiseConfig {
        fn read_config(&self) -> Result<NoiseConfigData, ConfigError> {
            let res = GlobalSettings::load_bitbox_settings(&self.file_path)
                .map_err(ConfigError)?
                .map(|s| s.noise_config)
                .unwrap_or_else(NoiseConfigData::default);
            Ok(res)
        }

        fn store_config(&self, conf: &NoiseConfigData) -> Result<(), ConfigError> {
            GlobalSettings::update(
                &self.file_path,
                |s| {
                    if let Some(bitbox) = s.bitbox.as_mut() {
                        bitbox.noise_config = conf.clone();
                    } else {
                        s.bitbox = Some(BitboxSettings {
                            noise_config: conf.clone(),
                        });
                    }
                },
                true,
            )
            .map_err(ConfigError)
        }
    }
}

#[cfg(test)]
mod test {
    use super::global::{GlobalSettings, WindowConfig};
    use crate::app::settings::LianaWalletSettings;
    use liana_ui::theme::Appearance;
    use std::env;

    #[test]
    fn hidden_balances_are_kept_and_shown_by_default() {
        let path = env::temp_dir().join(format!(
            "talia-amounts-hidden-{}/global_settings.json",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(path.parent().unwrap());
        let _ = std::fs::remove_file(&path);
        // Nothing saved: shown, and reading writes no file.
        assert!(!GlobalSettings::load_amounts_hidden(&path));
        assert!(!path.exists());
        GlobalSettings::update_amounts_hidden(&path, true).unwrap();
        assert!(GlobalSettings::load_amounts_hidden(&path));
        GlobalSettings::update_amounts_hidden(&path, false).unwrap();
        assert!(!GlobalSettings::load_amounts_hidden(&path));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn the_appearance_is_kept_and_system_by_default() {
        let path = env::temp_dir().join(format!(
            "talia-appearance-{}/global_settings.json",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(path.parent().unwrap());
        let _ = std::fs::remove_file(&path);
        // Nothing saved: System, and reading writes no file.
        assert_eq!(GlobalSettings::load_appearance(&path), Appearance::System);
        assert!(!path.exists());
        GlobalSettings::update_appearance(&path, Appearance::Light).unwrap();
        assert_eq!(GlobalSettings::load_appearance(&path), Appearance::Light);
        GlobalSettings::update_appearance(&path, Appearance::Dark).unwrap();
        assert_eq!(GlobalSettings::load_appearance(&path), Appearance::Dark);
        // A value this version does not know reads as System.
        std::fs::write(&path, r#"{"appearance":"sepia"}"#).unwrap();
        assert_eq!(GlobalSettings::load_appearance(&path), Appearance::System);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    const RAW_GLOBAL_SETTINGS: &str = r#"{
          "bitbox": {
            "noise_config": {
              "app_static_privkey": [
                84,
                118,
                69,
                7,
                5,
                246,
                50,
                252,
                79,
                62,
                233,
                118,
                54,
                46,
                247,
                143,
                255,
                152,
                11,
                96,
                7,
                213,
                209,
                42,
                219,
                58,
                237,
                22,
                53,
                221,
                227,
                228
              ],
              "device_static_pubkeys": [
                [
                  252,
                  78,
                  254,
                  112,
                  62,
                  72,
                  220,
                  22,
                  23,
                  147,
                  205,
                  166,
                  248,
                  39,
                  97,
                  46,
                  32,
                  255,
                  132,
                  125,
                  97,
                  142,
                  31,
                  146,
                  44,
                  186,
                  231,
                  1,
                  12,
                  190,
                  105,
                  11
                ]
              ]
            }
          },
          "window_config": {
            "width": 1248.0,
            "height": 688.0
          }
        }"#;

    #[test]
    fn test_parse_global_config() {
        let _ = serde_json::from_str::<GlobalSettings>(RAW_GLOBAL_SETTINGS).unwrap();
    }

    #[test]
    fn test_update_global_config() {
        let path = env::current_dir()
            .unwrap()
            .join("test_assets")
            .join("global_settings.json");
        assert!(path.exists());

        // read global config file
        GlobalSettings::update(
            &path,
            |s| {
                assert_eq!(
                    *s.window_config.as_ref().unwrap(),
                    WindowConfig {
                        width: 1248.0,
                        height: 688.0
                    }
                );
                assert!(s.bitbox.is_some());
                // this must not be written to the file as write == false
                s.window_config.as_mut().unwrap().height = 0.0;
            },
            false,
        )
        .unwrap();

        // re-read the global config file
        GlobalSettings::update(
            &path,
            |s| {
                // change have not been written
                assert_eq!(
                    *s.window_config.as_ref().unwrap(),
                    WindowConfig {
                        width: 1248.0,
                        height: 688.0
                    }
                );
            },
            true,
        )
        .unwrap();

        // edit the global config file
        GlobalSettings::update(
            &path,
            |s| {
                assert_eq!(
                    *s.window_config.as_ref().unwrap(),
                    WindowConfig {
                        width: 1248.0,
                        height: 688.0
                    }
                );
                assert!(s.bitbox.is_some());
                // this must be written to the file as write == true
                s.window_config.as_mut().unwrap().height = 0.0;
            },
            true,
        )
        .unwrap();

        // re-read the global config file
        GlobalSettings::update(
            &path,
            |s| {
                // change have been written
                assert_eq!(
                    *s.window_config.as_ref().unwrap(),
                    WindowConfig {
                        width: 1248.0,
                        height: 0.0
                    }
                );
                s.window_config.as_mut().unwrap().height = 688.0;
            },
            true,
        )
        .unwrap()
    }

    #[test]
    fn test_update_notice_setting() {
        let dir = env::temp_dir().join(format!("talia-update-notice-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("global_settings.json");
        let _ = std::fs::remove_file(&path);

        // No file yet: on, and reading writes nothing.
        assert!(GlobalSettings::load_update_notice(&path));
        assert!(!path.exists());

        // A file from an earlier version, without the field: on.
        std::fs::write(&path, r#"{"bitbox": null, "window_config": null}"#).unwrap();
        assert!(GlobalSettings::load_update_notice(&path));

        GlobalSettings::update_update_notice(&path, false).unwrap();
        assert!(!GlobalSettings::load_update_notice(&path));
        GlobalSettings::update_update_notice(&path, true).unwrap();
        assert!(GlobalSettings::load_update_notice(&path));

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn test_encrypted_backup_privacy_mode_default() {
        let raw = r#"{
            "name": "w1",
            "alias": null,
            "descriptor_checksum": "kvsc70ze",
            "pinned_at": null,
            "remote_backend_auth": null,
            "start_internal_bitcoind": null
        }"#;
        // a settings file written before the option existed is not in privacy mode
        let settings: LianaWalletSettings = serde_json::from_str(raw).unwrap();
        assert!(!settings.encrypted_backup_privacy_mode);

        let mut settings = settings;
        settings.encrypted_backup_privacy_mode = true;
        let raw = serde_json::to_string(&settings).unwrap();
        let settings: LianaWalletSettings = serde_json::from_str(&raw).unwrap();
        assert!(settings.encrypted_backup_privacy_mode);
    }

    /// Talia: a settings file from before the lock reads as Off, and is
    /// written back without it (decided 2026-12-01).
    #[test]
    fn an_old_settings_file_reads_as_unlocked() {
        let raw = r#"{
            "name": "w1",
            "alias": "Family Vault",
            "descriptor_checksum": "kvsc70ze",
            "pinned_at": 1,
            "remote_backend_auth": null,
            "start_internal_bitcoind": null
        }"#;
        let settings: LianaWalletSettings = serde_json::from_str(raw).unwrap();
        assert!(settings.lock.is_none());
        let lock = crate::talia_lock::VaultLock::of(settings.lock.as_ref());
        assert_eq!(lock.kind, crate::talia_lock::LockKind::Off);
        assert!(!lock.locks());
        assert_eq!(lock.lock_after, crate::talia_lock::LockAfter::OneMinute);
        let written = serde_json::to_value(&settings).unwrap();
        assert!(written.get("lock").is_none());
        // A lock that is set comes back as it was.
        let mut settings = settings;
        settings.lock = Some(crate::talia_lock::VaultLock {
            kind: crate::talia_lock::LockKind::TouchId,
            lock_after: crate::talia_lock::LockAfter::FiveMinutes,
            ..Default::default()
        });
        let raw = serde_json::to_string(&settings).unwrap();
        assert!(raw.contains(r#""lock":{"kind":"touch_id""#));
        assert!(raw.contains(r#""lock_after":300"#));
        let read: LianaWalletSettings = serde_json::from_str(&raw).unwrap();
        assert_eq!(read.lock, settings.lock);
    }
}

#[cfg(test)]
mod key_device_tests {
    use super::*;

    /// A vault's keys (fingerprint, model Talia kept) and registrations
    /// (fingerprint, kind as Liana writes it).
    type Vault<'a> = (&'a [(&'a str, Option<Model>)], &'a [(&'a str, &'a str)]);

    /// A settings file for `network` holding these wallets, each a list of
    /// keys (fingerprint, model as Talia keeps it) and registrations
    /// (fingerprint, kind as Liana writes it).
    fn write_vaults(datadir: &LianaDirectory, network: bitcoin::Network, vaults: &[Vault]) {
        let wallets: Vec<serde_json::Value> = vaults
            .iter()
            .enumerate()
            .map(|(i, (keys, registered))| {
                serde_json::json!({
                    "name": format!("vault {i}"),
                    "alias": null,
                    "descriptor_checksum": format!("checksum{i}"),
                    "pinned_at": null,
                    "keys": keys.iter().map(|(fp, model)| serde_json::json!({
                        "name": "",
                        "master_fingerprint": fp,
                        "provider_key": null,
                        "device": model.map(KeyDevice::of),
                    })).collect::<Vec<_>>(),
                    "hardware_wallets": registered.iter().map(|(fp, kind)| serde_json::json!({
                        "kind": kind, "fingerprint": fp, "token": "00",
                    })).collect::<Vec<_>>(),
                    "remote_backend_auth": null,
                    "start_internal_bitcoind": null,
                })
            })
            .collect();
        let dir = datadir.network_directory(network);
        std::fs::create_dir_all(dir.path()).unwrap();
        std::fs::write(
            dir.path().join(SETTINGS_FILE_NAME),
            serde_json::json!({ "wallets": wallets }).to_string(),
        )
        .unwrap();
    }

    #[test]
    fn a_key_known_in_another_vault_is_known_everywhere() {
        let root = std::env::temp_dir().join(format!("talia-key-devices-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let datadir = LianaDirectory::new(root.clone());
        let fp = |s: &str| Fingerprint::from_hex(s).unwrap();
        write_vaults(
            &datadir,
            bitcoin::Network::Testnet4,
            &[
                // The old vault: nothing kept, nothing registered.
                (&[("4a3725e0", None), ("4ab61c65", None)], &[]),
                // A newer vault with the same Ledger key, registered only.
                (&[("4ab61c65", None)], &[("4ab61c65", "ledger")]),
                // A BitBox registered: not one model or the other.
                (&[], &[("11111111", "bitbox02")]),
                // Two vaults that disagree.
                (&[("22222222", Some(Model::Coldcard))], &[]),
                (&[("22222222", Some(Model::Jade))], &[]),
                // Two Ledger models for one key: a Ledger.
                (&[("33333333", Some(Model::LedgerFlex))], &[]),
            ],
        );
        write_vaults(
            &datadir,
            bitcoin::Network::Bitcoin,
            &[
                (&[("33333333", Some(Model::LedgerNanoX))], &[]),
                // Talia's record names the model; a registration only the
                // brand.
                (
                    &[("44444444", Some(Model::LedgerGen5))],
                    &[("44444444", "ledger")],
                ),
                (&[("55555555", Some(Model::BitBoxNova))], &[]),
            ],
        );
        let devices = key_devices_everywhere(&datadir);
        assert_eq!(devices.get(&fp("4ab61c65")), Some(&Model::Ledger));
        assert_eq!(devices.get(&fp("4a3725e0")), None);
        assert_eq!(devices.get(&fp("11111111")), None);
        assert_eq!(devices.get(&fp("22222222")), None);
        assert_eq!(devices.get(&fp("33333333")), Some(&Model::Ledger));
        assert_eq!(devices.get(&fp("44444444")), Some(&Model::LedgerGen5));
        assert_eq!(devices.get(&fp("55555555")), Some(&Model::BitBoxNova));
        // A computer with no vaults knows nothing, and says so quietly.
        let empty = LianaDirectory::new(root.join("none"));
        assert!(key_devices_everywhere(&empty).is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Talia: settings.json is replaced whole, its permissions kept, nothing
    /// left beside it, and writers at once each find the others' changes
    /// (decided 2026-12-01): it was rewritten in place, and a crash in the
    /// middle left broken JSON.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn the_settings_file_is_replaced_whole() {
        let root =
            std::env::temp_dir().join(format!("talia-settings-whole-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let datadir = LianaDirectory::new(root.clone());
        let network = bitcoin::Network::Testnet4;
        let empty: Vault = (&[], &[]);
        write_vaults(&datadir, network, &[empty; 8]);
        let dir = datadir.network_directory(network);
        let path = dir.path().join(SETTINGS_FILE_NAME);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        }
        let writers = (0..8).map(|i| {
            let dir = datadir.network_directory(network);
            tokio::spawn(async move {
                update_settings_file::<LianaSettings, _>(&dir, move |mut settings| {
                    settings.wallets[i].alias = Some(format!("vault {i} renamed"));
                    settings
                })
                .await
            })
        });
        for writer in writers.collect::<Vec<_>>() {
            writer.await.unwrap().unwrap();
        }
        let settings: LianaSettings =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        for (i, wallet) in settings.wallets.iter().enumerate() {
            assert_eq!(wallet.alias, Some(format!("vault {i} renamed")));
        }
        assert!(!path.with_extension("json.tmp").exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    const OLD: &str = r#"{"name":"Ledger","master_fingerprint":"aabbccdd","provider_key":null}"#;

    /// The key as Talia Desktop 16.3 reads it: these three fields, and no
    /// refusal of a field it does not know.
    #[derive(Debug, Deserialize)]
    struct KeySettingBefore {
        name: String,
        master_fingerprint: Fingerprint,
        provider_key: Option<ProviderKey>,
    }

    #[test]
    fn a_file_without_the_device_still_loads() {
        let key: KeySetting = serde_json::from_str(OLD).unwrap();
        assert_eq!(key.name, "Ledger");
        assert_eq!(key.device, None);
        // And it is written back exactly as it was: nothing is added for a
        // key whose device is not known.
        assert_eq!(serde_json::to_string(&key).unwrap(), OLD);
    }

    #[test]
    fn an_older_version_reads_past_the_device() {
        let mut key: KeySetting = serde_json::from_str(OLD).unwrap();
        key.device = Some(KeyDevice::of(Model::LedgerFlex));
        let written = serde_json::to_string(&key).unwrap();
        assert!(written.contains(r#""device":{"kind":"ledger","model":"flex"}"#));
        let before: KeySettingBefore = serde_json::from_str(&written).unwrap();
        assert_eq!(before.name, "Ledger");
        assert_eq!(before.master_fingerprint.to_string(), "aabbccdd");
        assert!(before.provider_key.is_none());
        // The whole settings file, with a key that has a device, loads as
        // this version reads it and the device comes back.
        let again: KeySetting = serde_json::from_str(&written).unwrap();
        assert_eq!(again.device.unwrap().model(), Some(Model::LedgerFlex));
    }

    #[test]
    fn a_record_names_a_model_or_its_brand() {
        assert_eq!(
            KeyDevice::of(Model::Krux),
            KeyDevice {
                kind: "krux".to_string(),
                model: Some("krux".to_string())
            }
        );
        // A Ledger whose model is not known keeps its brand alone.
        let ledger = KeyDevice::of(Model::Ledger);
        assert_eq!(ledger.model, None);
        assert_eq!(ledger.model(), Some(Model::Ledger));
        // A model a later version added reads as its brand here.
        let later = KeyDevice {
            kind: "ledger".to_string(),
            model: Some("nanoGen9".to_string()),
        };
        assert_eq!(later.model(), Some(Model::Ledger));
        // A BitBox without a model is not one model or the other.
        let bitbox = KeyDevice {
            kind: "bitbox".to_string(),
            model: None,
        };
        assert_eq!(bitbox.model(), None);
    }
}

#[cfg(test)]
mod device_name_tests {
    use super::*;
    use std::str::FromStr;

    /// Talia: the name each device holds the vault under is kept, and a file
    /// without it, an older one, still reads (decided 2026-12-01).
    #[test]
    fn device_names_survive_the_settings_file() {
        let old = serde_json::json!({
            "name": "Liana-vtyjf875",
            "alias": "Testvault 1510",
            "descriptor_checksum": "vtyjf875",
            "pinned_at": 1,
            "keys": [],
            "hardware_wallets": [],
            "remote_backend_auth": null,
            "start_internal_bitcoind": null,
        });
        let mut wallet: LianaWalletSettings = serde_json::from_value(old).unwrap();
        assert!(wallet.device_names.is_empty());
        // Left out of the file while empty, so an older version reads it
        // as it wrote it.
        let written = serde_json::to_value(&wallet).unwrap();
        assert!(written.get("device_names").is_none());

        let coldcard = Fingerprint::from_str("aabbccdd").unwrap();
        DeviceName::record(
            &mut wallet.device_names,
            "coldcard",
            coldcard,
            "Liana-vtyjf875",
        );
        DeviceName::record(
            &mut wallet.device_names,
            "coldcard",
            coldcard,
            "Testvault 1510",
        );
        DeviceName::record(
            &mut wallet.device_names,
            "ledger",
            coldcard,
            "Testvault 1510",
        );
        // One name per device: a new registration replaces the old one.
        assert_eq!(wallet.device_names.len(), 2);
        let written = serde_json::to_string(&wallet).unwrap();
        let read: LianaWalletSettings = serde_json::from_str(&written).unwrap();
        assert_eq!(read.device_names, wallet.device_names);
        assert_eq!(
            read.device_names[0],
            DeviceName {
                kind: "coldcard".into(),
                fingerprint: coldcard,
                name: "Testvault 1510".into(),
            }
        );
    }

    /// Talia: how a key's device signs is kept beside it (decided
    /// 2026-12-01), left out while empty, the last answer kept, and a link
    /// this version does not know read as none.
    #[test]
    fn key_links_survive_the_settings_file() {
        let old = serde_json::json!({
            "name": "Liana-vtyjf875",
            "alias": "Testvault 1510",
            "descriptor_checksum": "vtyjf875",
            "pinned_at": 1,
            "keys": [],
            "hardware_wallets": [],
            "remote_backend_auth": null,
            "start_internal_bitcoind": null,
        });
        let mut wallet: LianaWalletSettings = serde_json::from_value(old).unwrap();
        assert!(wallet.key_links().is_empty());
        assert!(serde_json::to_value(&wallet)
            .unwrap()
            .get("key_links")
            .is_none());
        let q = Fingerprint::from_str("4a3725e0").unwrap();
        KeyLink::record(&mut wallet.key_links, q, Link::Qr);
        KeyLink::record(&mut wallet.key_links, q, Link::Usb);
        assert_eq!(wallet.key_links.len(), 1);
        let written = serde_json::to_string(&wallet).unwrap();
        assert!(written.contains(r#""key_links":[{"fingerprint":"4a3725e0","link":"usb"}]"#));
        let read: LianaWalletSettings = serde_json::from_str(&written).unwrap();
        assert_eq!(read.key_links(), HashMap::from([(q, Link::Usb)]));
        wallet.key_links[0].link = "nfc".into();
        assert!(wallet.key_links().is_empty());
    }
}
