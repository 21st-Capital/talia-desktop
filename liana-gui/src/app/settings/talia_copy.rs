//! Talia: Talia's own settings, copied beside Liana's files (decided
//! 2026-12-20).
//!
//! Talia and Liana share one data folder, so both apps open the same
//! vaults. Whenever Liana saves `settings.json` or `global_settings.json`,
//! it writes them in its own format and drops every field it does not
//! know, for every vault in the file: the vault's lock, the names its
//! devices hold it under, how each key's device signs and which device it
//! is, whether the client chose the money setting, and Talia's own
//! preferences. Liana saves `settings.json` when a key or the vault is
//! renamed, a device registered, a vault added or removed, the money
//! setting changed or General first opened, and `global_settings.json`
//! whenever its window closes.
//!
//! Talia keeps writing those fields into Liana's files, so an older Talia
//! still finds them, and keeps a copy of them in a file of its own beside
//! each, which Liana never opens.
//!
//! - Reading: a field Liana's file holds is taken from it, one it lacks
//!   from the copy. Liana only ever removes them, and an older Talia only
//!   ever changes them in Liana's file, so Liana's file is never older
//!   than the copy where it holds a field.
//! - Writing: the copy is written whole from what Talia writes to Liana's
//!   file, under that file's lock, just before it. A vault no longer in
//!   Liana's file is left out of the copy, so removing a vault removes its
//!   lock, as before.
//! - Talia's own fields of a later version, unknown here, are kept in the
//!   copy as they were.
//!
//! A vault whose lock is in neither file has none, as before: the lock
//! keeps people out of Talia, and Liana opens the same vault without it.
use std::path::{Path, PathBuf};

use liana::miniscript::bitcoin::{bip32::Fingerprint, Network};
use serde::{Deserialize, Serialize};

use super::{
    fiat::PriceSetting, global::GlobalSettings, update_settings_file, DeviceName, KeyDevice,
    KeyLink, LianaSettings, LianaWalletSettings, SettingsError, WalletId, SETTINGS_FILE_NAME,
};
use crate::{
    dir::{LianaDirectory, NetworkDirectory},
    talia_lock::VaultLock,
    utils::serde::ok_or_none,
};

/// The copy of Talia's own fields of a network's vaults, beside its
/// `settings.json`.
pub const VAULTS_COPY_FILE_NAME: &str = "talia-settings.json";

/// The copy of Talia's own preferences, beside `global_settings.json`.
pub const GLOBAL_COPY_FILE_NAME: &str = "talia-global-settings.json";

/// Fields a later version added, written back as they were.
type Extra = serde_json::Map<String, serde_json::Value>;

/// Talia's own fields of every vault of one network.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct VaultsCopy {
    #[serde(default)]
    pub wallets: Vec<VaultCopy>,
}

/// Talia's own fields of one vault, found by its wallet id.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VaultCopy {
    pub descriptor_checksum: String,
    #[serde(default)]
    pub pinned_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lock: Option<VaultLock>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub device_names: Vec<DeviceName>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub key_links: Vec<KeyLink>,
    /// The device each key is on (`KeySetting::device`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub key_devices: Vec<KeptKeyDevice>,
    /// The money setting, kept only when the client chose it: what tells
    /// it apart is the `chosen` mark Liana drops.
    #[serde(
        default,
        deserialize_with = "ok_or_none",
        skip_serializing_if = "Option::is_none"
    )]
    pub fiat_price: Option<PriceSetting>,
    #[serde(flatten)]
    pub extra: Extra,
}

/// The device one key is on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeptKeyDevice {
    pub fingerprint: Fingerprint,
    pub device: KeyDevice,
}

impl VaultCopy {
    pub fn wallet_id(&self) -> WalletId {
        WalletId::new(self.descriptor_checksum.clone(), self.pinned_at)
    }

    /// Talia's own fields of `wallet`, with what a later version added to
    /// its `previous` copy.
    fn of(wallet: &LianaWalletSettings, previous: Option<&VaultCopy>) -> Self {
        Self {
            descriptor_checksum: wallet.descriptor_checksum.clone(),
            pinned_at: wallet.pinned_at,
            lock: wallet.lock.clone(),
            device_names: wallet.device_names.clone(),
            key_links: wallet.key_links.clone(),
            key_devices: wallet
                .keys
                .iter()
                .filter_map(|key| {
                    Some(KeptKeyDevice {
                        fingerprint: key.master_fingerprint,
                        device: key.device.clone()?,
                    })
                })
                .collect(),
            fiat_price: wallet.fiat_price.clone().filter(|price| price.chosen),
            extra: previous.map(|copy| copy.extra.clone()).unwrap_or_default(),
        }
    }

    fn is_empty(&self) -> bool {
        self.lock.is_none()
            && self.device_names.is_empty()
            && self.key_links.is_empty()
            && self.key_devices.is_empty()
            && self.fiat_price.is_none()
            && self.extra.is_empty()
    }

    /// Fills in what `wallet` lacks.
    fn restore_into(&self, wallet: &mut LianaWalletSettings) {
        if wallet.lock.is_none() {
            wallet.lock = self.lock.clone();
        }
        if wallet.device_names.is_empty() {
            wallet.device_names = self.device_names.clone();
        }
        if wallet.key_links.is_empty() {
            wallet.key_links = self.key_links.clone();
        }
        for key in wallet.keys.iter_mut().filter(|key| key.device.is_none()) {
            key.device = self
                .key_devices
                .iter()
                .find(|kept| kept.fingerprint == key.master_fingerprint)
                .map(|kept| kept.device.clone());
        }
        // The mark only, and only on the setting it was given with: a
        // setting changed in Liana since is Liana's.
        if let (Some(price), Some(chosen)) = (wallet.fiat_price.as_mut(), &self.fiat_price) {
            if !price.chosen
                && price.source == chosen.source
                && price.currency == chosen.currency
                && price.is_enabled == chosen.is_enabled
            {
                price.chosen = true;
            }
        }
    }
}

impl VaultsCopy {
    /// Talia's own fields of every vault of `settings` that has any.
    pub fn of(settings: &LianaSettings, previous: Option<&VaultsCopy>) -> Self {
        Self {
            wallets: settings
                .wallets
                .iter()
                .map(|wallet| {
                    let id = wallet.wallet_id();
                    let before =
                        previous.and_then(|copy| copy.wallets.iter().find(|c| c.wallet_id() == id));
                    VaultCopy::of(wallet, before)
                })
                .filter(|copy| !copy.is_empty())
                .collect(),
        }
    }

    /// Fills in, for every vault of `settings`, what Liana's file lacks.
    pub fn restore_into(&self, settings: &mut LianaSettings) {
        for wallet in settings.wallets.iter_mut() {
            let id = wallet.wallet_id();
            if let Some(copy) = self.wallets.iter().find(|copy| copy.wallet_id() == id) {
                copy.restore_into(wallet);
            }
        }
    }

    pub fn path(network_dir: &NetworkDirectory) -> PathBuf {
        network_dir.path().join(VAULTS_COPY_FILE_NAME)
    }

    /// The copy beside `network_dir`'s settings, when there is one that
    /// reads.
    pub fn read(network_dir: &NetworkDirectory) -> Option<Self> {
        read_json(&Self::path(network_dir))
    }

    /// Writes the copy: when it holds anything, or to replace one.
    pub fn write(&self, network_dir: &NetworkDirectory) {
        let path = Self::path(network_dir);
        if self.wallets.is_empty() && !path.exists() {
            return;
        }
        write_json(&path, self);
    }

    pub fn remove(network_dir: &NetworkDirectory) {
        let path = Self::path(network_dir);
        if let Err(e) = std::fs::remove_file(&path) {
            if e.kind() != std::io::ErrorKind::NotFound {
                tracing::warn!("Talia's copy of the vault settings not removed: {e}");
            }
        }
    }
}

/// Talia's own preferences.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GlobalCopy {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidebar_collapsed: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update_notice: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub appearance: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amounts_hidden: Option<bool>,
    #[serde(flatten)]
    pub extra: Extra,
}

impl GlobalCopy {
    /// Talia's own preferences in `settings`, with what a later version
    /// added to the `previous` copy.
    pub fn of(settings: &GlobalSettings, previous: Option<&GlobalCopy>) -> Self {
        Self {
            sidebar_collapsed: settings.sidebar_collapsed,
            update_notice: settings.update_notice,
            appearance: settings.appearance.clone(),
            amounts_hidden: settings.amounts_hidden,
            extra: previous.map(|copy| copy.extra.clone()).unwrap_or_default(),
        }
    }

    fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Fills in what `settings` lacks.
    pub fn restore_into(&self, settings: &mut GlobalSettings) {
        if settings.sidebar_collapsed.is_none() {
            settings.sidebar_collapsed = self.sidebar_collapsed;
        }
        if settings.update_notice.is_none() {
            settings.update_notice = self.update_notice;
        }
        if settings.appearance.is_none() {
            settings.appearance = self.appearance.clone();
        }
        if settings.amounts_hidden.is_none() {
            settings.amounts_hidden = self.amounts_hidden;
        }
    }

    /// The copy beside the global settings file at `global_path`.
    pub fn path(global_path: &Path) -> PathBuf {
        global_path.with_file_name(GLOBAL_COPY_FILE_NAME)
    }

    pub fn read(global_path: &Path) -> Option<Self> {
        read_json(&Self::path(global_path))
    }

    /// Writes the copy: when it holds anything, or to replace one.
    pub fn write(&self, global_path: &Path) {
        let path = Self::path(global_path);
        if self.is_empty() && !path.exists() {
            return;
        }
        write_json(&path, self);
    }
}

/// Makes the copies current, once at launch: a vault or a preference
/// saved by an earlier version, or by an older Talia since, has its copy
/// before Liana next saves its files. Liana's files are written only where
/// a copy changes.
pub async fn keep_copies(datadir: &LianaDirectory) {
    let global = GlobalSettings::path(datadir);
    if let Err(e) = keep_global_copy(&global) {
        tracing::warn!("Talia's copy of the preferences not made: {e}");
    }
    for network in [
        Network::Bitcoin,
        Network::Testnet4,
        Network::Testnet,
        Network::Signet,
        Network::Regtest,
    ] {
        let network_dir = datadir.network_directory(network);
        if !network_dir.path().join(SETTINGS_FILE_NAME).exists() {
            // Liana removed the network's last vault: its copy goes too.
            VaultsCopy::remove(&network_dir);
            continue;
        }
        if let Err(e) = keep_vaults_copy(&network_dir).await {
            tracing::warn!("Talia's copy of the {network} vault settings not made: {e}");
        }
    }
}

/// Makes the copy of a network's vaults current.
pub async fn keep_vaults_copy(network_dir: &NetworkDirectory) -> Result<(), SettingsError> {
    let settings = LianaSettings::from_file(network_dir)?;
    let previous = VaultsCopy::read(network_dir);
    let copy = VaultsCopy::of(&settings, previous.as_ref());
    let current = match &previous {
        Some(previous) => *previous == copy,
        None => copy.wallets.is_empty(),
    };
    if current {
        return Ok(());
    }
    // Written under the file's lock, from the file as it is then.
    update_settings_file(network_dir, |settings: LianaSettings| settings).await
}

/// Makes the copy of the preferences current.
pub fn keep_global_copy(global_path: &PathBuf) -> Result<(), String> {
    let mut copy = None;
    GlobalSettings::update(global_path, |s| copy = Some(GlobalCopy::of(s, None)), false)?;
    let Some(mut copy) = copy else {
        return Ok(());
    };
    let previous = GlobalCopy::read(global_path);
    if let Some(previous) = &previous {
        copy.extra = previous.extra.clone();
    }
    let current = match &previous {
        Some(previous) => *previous == copy,
        None => copy.is_empty(),
    };
    if current {
        return Ok(());
    }
    // Written under the file's lock, from the file as it is then.
    GlobalSettings::update(global_path, |_| {}, true)
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    match std::fs::read(path) {
        Ok(content) => match serde_json::from_slice(&content) {
            Ok(copy) => Some(copy),
            Err(e) => {
                tracing::warn!("Talia's copy {} not read: {e}", path.display());
                None
            }
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => {
            tracing::warn!("Talia's copy {} not read: {e}", path.display());
            None
        }
    }
}

/// Writes `value` to `path` whole: to a file beside it, its owner's only,
/// flushed to disk, then renamed over it. A copy not written is logged and
/// left: Liana's file, written next, still holds every field, and the
/// next save writes the copy whole again.
fn write_json<T: Serialize>(path: &Path, value: &T) {
    if let Err(e) = replace(path, value) {
        tracing::warn!("Talia's copy {} not written: {e}", path.display());
    }
}

fn replace<T: Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    use std::io::Write;
    let content = serde_json::to_vec_pretty(value)?;
    let tmp = path.with_extension("json.tmp");
    let write = || -> std::io::Result<()> {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut out = options.open(&tmp)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            out.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        }
        out.write_all(&content)?;
        out.sync_all()?;
        drop(out);
        std::fs::rename(&tmp, path)?;
        if let Some(dir) = path.parent() {
            if let Ok(dir) = std::fs::File::open(dir) {
                let _ = dir.sync_all();
            }
        }
        Ok(())
    };
    let res = write();
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    res
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::settings::global::WindowConfig;
    use crate::talia_lock::{
        record::{LockKind, Secret},
        store::{
            self,
            tests::{quick_password, temp_vault},
            Check,
        },
    };
    use liana_ui::theme::Appearance;

    /// A Talia Desktop 16.6 settings file: two vaults, one locked by a
    /// password, one by Touch ID.
    const TALIA_16_6: &str = include_str!("../../../test_assets/talia-16.6-settings.json");

    /// That file once Liana v16.0's own `update_settings_file` saved it,
    /// renaming one key of the first vault: every Talia field of both
    /// vaults is gone. Made with upstream Liana's code at v16.0 (ad203b7f).
    const LIANA_16_0_SAVED: &str =
        include_str!("../../../test_assets/liana-16.0-saved-settings.json");

    /// Liana v16.0's settings formats, field for field
    /// (`liana-gui/src/app/settings/mod.rs` at ad203b7f): what Liana keeps
    /// when it saves.
    mod liana_v16 {
        use super::*;

        #[derive(Serialize, Deserialize)]
        pub struct Settings {
            pub wallets: Vec<Wallet>,
        }

        #[derive(Serialize, Deserialize)]
        pub struct Wallet {
            pub name: String,
            pub alias: Option<String>,
            pub descriptor_checksum: String,
            pub pinned_at: Option<i64>,
            #[serde(default)]
            pub keys: Vec<Key>,
            #[serde(default)]
            pub hardware_wallets: Vec<HardwareWallet>,
            pub remote_backend_auth: Option<Auth>,
            pub start_internal_bitcoind: Option<bool>,
            #[serde(default, deserialize_with = "ok_or_none")]
            pub fiat_price: Option<Price>,
            #[serde(default)]
            pub encrypted_backup_privacy_mode: bool,
        }

        #[derive(Serialize, Deserialize)]
        pub struct Key {
            pub name: String,
            pub master_fingerprint: Fingerprint,
            pub provider_key: Option<ProviderKey>,
        }

        #[derive(Serialize, Deserialize)]
        pub struct ProviderKey {
            pub uuid: String,
            pub token: String,
            pub provider: Provider,
        }

        #[derive(Serialize, Deserialize)]
        pub struct Provider {
            pub uuid: String,
            pub name: String,
        }

        #[derive(Serialize, Deserialize)]
        pub struct HardwareWallet {
            pub kind: String,
            pub fingerprint: Fingerprint,
            pub token: String,
        }

        #[derive(Serialize, Deserialize)]
        pub struct Auth {
            pub email: String,
            pub wallet_id: String,
            #[serde(default)]
            pub user_id: Option<String>,
            pub refresh_token: Option<String>,
        }

        #[derive(Serialize, Deserialize)]
        pub struct Price {
            pub source: String,
            pub currency: String,
            pub is_enabled: bool,
        }

        #[derive(Serialize, Deserialize)]
        pub struct Global {
            pub bitbox: Option<serde_json::Value>,
            pub window_config: Option<WindowConfig>,
            #[serde(skip_serializing_if = "Option::is_none")]
            pub locale: Option<String>,
        }

        /// Liana saving `settings.json` as `update_settings_file` does.
        pub fn save(network_dir: &NetworkDirectory, f: impl FnOnce(&mut Settings)) {
            let path = network_dir.path().join(SETTINGS_FILE_NAME);
            let mut settings: Settings =
                serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            f(&mut settings);
            std::fs::write(&path, serde_json::to_vec_pretty(&settings).unwrap()).unwrap();
        }

        /// Liana closing its window: `GlobalSettings::update_window_config`.
        pub fn close_window(global_path: &Path) {
            let mut settings: Global =
                serde_json::from_slice(&std::fs::read(global_path).unwrap()).unwrap();
            settings.window_config = Some(WindowConfig {
                width: 1200.0,
                height: 800.0,
            });
            std::fs::write(global_path, serde_json::to_vec_pretty(&settings).unwrap()).unwrap();
        }
    }

    fn temp_datadir(tag: &str) -> LianaDirectory {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let n = COUNT.fetch_add(1, Ordering::SeqCst);
        let root =
            std::env::temp_dir().join(format!("talia-copy-{tag}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        LianaDirectory::new(root)
    }

    /// A network folder holding `content` as its `settings.json`.
    fn network_with(tag: &str, content: &str) -> (LianaDirectory, NetworkDirectory) {
        let datadir = temp_datadir(tag);
        let network_dir = datadir.network_directory(Network::Bitcoin);
        std::fs::create_dir_all(network_dir.path()).unwrap();
        std::fs::write(network_dir.path().join(SETTINGS_FILE_NAME), content).unwrap();
        (datadir, network_dir)
    }

    fn raw(path: &Path) -> serde_json::Value {
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
    }

    fn settings_raw(network_dir: &NetworkDirectory) -> serde_json::Value {
        raw(&network_dir.path().join(SETTINGS_FILE_NAME))
    }

    /// The renaming Liana did to make `LIANA_16_0_SAVED`.
    fn rename_jade_in_liana(settings: &mut liana_v16::Settings) {
        let jade: Fingerprint = "aabbccdd".parse().unwrap();
        for key in settings.wallets[0].keys.iter_mut() {
            if key.master_fingerprint == jade {
                key.name = "Jade (renamed in Liana)".into();
            }
        }
    }

    #[cfg(unix)]
    fn inode(path: &Path) -> u64 {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata(path).unwrap().ino()
    }

    /// The copy of Liana's format these tests save with drops exactly what
    /// Liana v16.0's own code dropped.
    #[test]
    fn the_liana_format_here_is_liana_v16() {
        let (datadir, network_dir) = network_with("format", TALIA_16_6);
        liana_v16::save(&network_dir, rename_jade_in_liana);
        assert_eq!(
            settings_raw(&network_dir),
            serde_json::from_str::<serde_json::Value>(LIANA_16_0_SAVED).unwrap()
        );
        let _ = std::fs::remove_dir_all(datadir.path());
    }

    /// The incident: Liana saves the file, and Talia still reads every
    /// field of every vault; Liana's own change stays; Talia's next save
    /// puts the fields back into Liana's file.
    #[tokio::test]
    async fn every_talia_field_survives_liana_saving_the_file() {
        let (datadir, network_dir) = network_with("survive", TALIA_16_6);
        let talia: LianaSettings = serde_json::from_str(TALIA_16_6).unwrap();
        // Talia launched once: the copy is made.
        keep_vaults_copy(&network_dir).await.unwrap();
        assert!(VaultsCopy::path(&network_dir).exists());

        std::fs::write(
            network_dir.path().join(SETTINGS_FILE_NAME),
            LIANA_16_0_SAVED,
        )
        .unwrap();
        let read = LianaSettings::from_file(&network_dir).unwrap();
        assert_eq!(read.wallets.len(), 2);
        for (read, talia) in read.wallets.iter().zip(&talia.wallets) {
            assert!(read.lock.is_some());
            assert_eq!(read.lock, talia.lock);
            assert_eq!(read.device_names, talia.device_names);
            assert_eq!(read.key_links, talia.key_links);
            assert_eq!(read.key_devices(), talia.key_devices());
            assert_eq!(read.fiat_price, talia.fiat_price);
        }
        assert_eq!(
            read.wallets[0].lock.as_ref().unwrap().kind,
            LockKind::Password
        );
        assert_eq!(
            read.wallets[1].lock.as_ref().unwrap().kind,
            LockKind::TouchId
        );
        assert_eq!(read.wallets[0].keys[0].name, "Jade (renamed in Liana)");

        // Any save by Talia writes them into Liana's file again.
        update_settings_file(&network_dir, |s: LianaSettings| s)
            .await
            .unwrap();
        let saved = settings_raw(&network_dir);
        for wallet in saved["wallets"].as_array().unwrap() {
            for field in ["lock", "device_names", "key_links"] {
                assert!(wallet.get(field).is_some(), "{}", field);
            }
            assert!(wallet["keys"][0].get("device").is_some());
            assert_eq!(wallet["fiat_price"]["chosen"], true);
        }
        assert_eq!(
            saved["wallets"][0]["keys"][0]["name"],
            "Jade (renamed in Liana)"
        );
        let _ = std::fs::remove_dir_all(datadir.path());
    }

    /// The lock Liana dropped still asks for its password, and a wrong try
    /// is counted in both files.
    #[tokio::test]
    async fn a_lock_liana_dropped_still_asks_for_its_password() {
        let vault = temp_vault("copy", Some(quick_password("right horse")));
        let network_dir = vault.network_dir();
        keep_vaults_copy(&network_dir).await.unwrap();
        liana_v16::save(&network_dir, |s| {
            s.wallets[0].alias = Some("Renamed in Liana".into())
        });
        assert!(settings_raw(&network_dir)["wallets"][0]
            .get("lock")
            .is_none());

        assert_eq!(store::read(&vault).unwrap().kind, LockKind::Password);
        let now = 1_000_000;
        let answer = store::check_password(vault.clone(), Secret::new("wrong".into()), now)
            .await
            .unwrap();
        assert!(matches!(answer.check, Check::Wrong(_)));
        assert_eq!(
            settings_raw(&network_dir)["wallets"][0]["lock"]["wrong_tries"],
            1
        );
        assert_eq!(
            raw(&VaultsCopy::path(&network_dir))["wallets"][0]["lock"]["wrong_tries"],
            1
        );
        let later = now + 24 * 3600 * 1000;
        let answer = store::check_password(vault.clone(), Secret::new("right horse".into()), later)
            .await
            .unwrap();
        assert_eq!(answer.check, Check::Right);
        let _ = std::fs::remove_dir_all(vault.datadir.path());
    }

    /// Removing a vault removes its copy, its lock with it; removing the
    /// last removes the file.
    #[tokio::test]
    async fn removing_a_vault_removes_its_copy() {
        let (datadir, network_dir) = network_with("remove", TALIA_16_6);
        keep_vaults_copy(&network_dir).await.unwrap();
        let first = LianaSettings::from_file(&network_dir).unwrap().wallets[0].wallet_id();
        update_settings_file(&network_dir, |mut s: LianaSettings| {
            s.wallets.retain(|w| w.wallet_id() != first);
            s
        })
        .await
        .unwrap();
        let copy = VaultsCopy::read(&network_dir).unwrap();
        assert_eq!(copy.wallets.len(), 1);
        assert!(copy.wallets.iter().all(|c| c.wallet_id() != first));

        update_settings_file(&network_dir, |mut s: LianaSettings| {
            s.wallets.clear();
            s
        })
        .await
        .unwrap();
        assert!(!network_dir.path().join(SETTINGS_FILE_NAME).exists());
        assert!(!VaultsCopy::path(&network_dir).exists());
        let _ = std::fs::remove_dir_all(datadir.path());
    }

    /// A lock an older Talia changed in Liana's file is the one in use.
    #[tokio::test]
    async fn liana_s_file_wins_where_it_holds_the_field() {
        let (datadir, network_dir) = network_with("older", TALIA_16_6);
        keep_vaults_copy(&network_dir).await.unwrap();
        let mut settings = settings_raw(&network_dir);
        settings["wallets"][0]["lock"] = serde_json::json!({ "kind": "off", "offered": true });
        std::fs::write(
            network_dir.path().join(SETTINGS_FILE_NAME),
            serde_json::to_vec(&settings).unwrap(),
        )
        .unwrap();
        let read = LianaSettings::from_file(&network_dir).unwrap();
        assert_eq!(read.wallets[0].lock.as_ref().unwrap().kind, LockKind::Off);
        let _ = std::fs::remove_dir_all(datadir.path());
    }

    /// A copy that does not read is passed over, and the next save
    /// replaces it.
    #[tokio::test]
    async fn a_broken_copy_is_passed_over_and_replaced() {
        let (datadir, network_dir) = network_with("broken", TALIA_16_6);
        std::fs::write(VaultsCopy::path(&network_dir), b"{").unwrap();
        let read = LianaSettings::from_file(&network_dir).unwrap();
        assert_eq!(
            read.wallets[0].lock.as_ref().unwrap().kind,
            LockKind::Password
        );
        update_settings_file(&network_dir, |s: LianaSettings| s)
            .await
            .unwrap();
        assert_eq!(VaultsCopy::read(&network_dir).unwrap().wallets.len(), 2);
        let _ = std::fs::remove_dir_all(datadir.path());
    }

    /// At launch, Liana's file is written only to make a copy that is
    /// missing or behind; a Liana-only file gets none.
    #[cfg(unix)]
    #[tokio::test]
    async fn the_launch_copy_writes_only_when_needed() {
        let (datadir, network_dir) = network_with("launch", LIANA_16_0_SAVED);
        let path = network_dir.path().join(SETTINGS_FILE_NAME);
        let before = inode(&path);
        keep_copies(&datadir).await;
        assert!(!VaultsCopy::path(&network_dir).exists());
        assert_eq!(inode(&path), before);

        std::fs::write(&path, TALIA_16_6).unwrap();
        keep_copies(&datadir).await;
        assert!(VaultsCopy::path(&network_dir).exists());
        let made = inode(&path);
        keep_copies(&datadir).await;
        assert_eq!(inode(&path), made);

        // Liana saved since: the copy is current, nothing is written.
        liana_v16::save(&network_dir, rename_jade_in_liana);
        let stripped = inode(&path);
        keep_copies(&datadir).await;
        assert_eq!(inode(&path), stripped);
        assert!(settings_raw(&network_dir)["wallets"][0]
            .get("lock")
            .is_none());
        let _ = std::fs::remove_dir_all(datadir.path());
    }

    /// Talia saving the name a connected Jade holds, after Liana erased
    /// the device names: the copy takes the new device name, and never
    /// holds the vault's own name, which is Liana's field.
    #[tokio::test]
    async fn the_jade_s_name_saved_after_liana_lands_in_the_copy() {
        let (datadir, network_dir) = network_with("jade-name", TALIA_16_6);
        keep_vaults_copy(&network_dir).await.unwrap();
        liana_v16::save(&network_dir, rename_jade_in_liana);
        let id = LianaSettings::from_file(&network_dir).unwrap().wallets[0].wallet_id();
        let jade: Fingerprint = "aabbccdd".parse().unwrap();
        crate::loader::save_name_a_jade_holds(
            &network_dir,
            id,
            jade,
            "Family-Vault".into(),
            "Family-Jade".into(),
        )
        .await
        .unwrap();

        let saved = settings_raw(&network_dir);
        assert_eq!(saved["wallets"][0]["name"], "Family-Jade");
        let names = saved["wallets"][0]["device_names"].as_array().unwrap();
        assert_eq!(names.len(), 2);
        let copy = raw(&VaultsCopy::path(&network_dir));
        assert!(copy["wallets"][0].get("name").is_none());
        let kept = VaultsCopy::read(&network_dir).unwrap();
        assert!(kept.wallets[0]
            .device_names
            .iter()
            .any(|n| n.kind == "jade" && n.name == "Family-Jade"));

        // Liana saves again: its name stays, the device names come back.
        liana_v16::save(&network_dir, |_| {});
        let read = LianaSettings::from_file(&network_dir).unwrap();
        assert_eq!(read.wallets[0].name, "Family-Jade");
        assert!(read.wallets[0]
            .device_names
            .iter()
            .any(|n| n.kind == "jade" && n.fingerprint == jade && n.name == "Family-Jade"));
        let _ = std::fs::remove_dir_all(datadir.path());
    }

    /// A network whose last vault Liana removed loses its copy at launch,
    /// the lock's verifier with it.
    #[tokio::test]
    async fn the_copy_of_vaults_liana_removed_goes_at_launch() {
        let (datadir, network_dir) = network_with("liana-removed", TALIA_16_6);
        keep_copies(&datadir).await;
        assert!(VaultsCopy::path(&network_dir).exists());
        // Liana removing the last vault removes the file.
        std::fs::remove_file(network_dir.path().join(SETTINGS_FILE_NAME)).unwrap();
        keep_copies(&datadir).await;
        assert!(!VaultsCopy::path(&network_dir).exists());
        let _ = std::fs::remove_dir_all(datadir.path());
    }

    /// The money setting's mark comes back on the setting it was given
    /// with, not on one changed in Liana since.
    #[tokio::test]
    async fn the_money_mark_comes_back_on_its_own_setting_only() {
        let (datadir, network_dir) = network_with("money", TALIA_16_6);
        keep_vaults_copy(&network_dir).await.unwrap();
        liana_v16::save(&network_dir, |_| {});
        let read = LianaSettings::from_file(&network_dir).unwrap();
        assert!(read.wallets[1].fiat_price.as_ref().unwrap().chosen);

        liana_v16::save(&network_dir, |s| {
            s.wallets[1].fiat_price.as_mut().unwrap().currency = "CHF".into();
        });
        let read = LianaSettings::from_file(&network_dir).unwrap();
        let price = read.wallets[1].fiat_price.as_ref().unwrap();
        assert!(!price.chosen);
        assert_eq!(price.currency.to_string(), "CHF");
        let _ = std::fs::remove_dir_all(datadir.path());
    }

    /// What a later Talia added to a vault's copy is written back as it
    /// was.
    #[tokio::test]
    async fn a_later_version_s_fields_stay_in_the_copy() {
        let (datadir, network_dir) = network_with("later", TALIA_16_6);
        keep_vaults_copy(&network_dir).await.unwrap();
        let mut copy = raw(&VaultsCopy::path(&network_dir));
        copy["wallets"][0]["later_field"] = serde_json::json!({ "kept": true });
        std::fs::write(
            VaultsCopy::path(&network_dir),
            serde_json::to_vec(&copy).unwrap(),
        )
        .unwrap();
        update_settings_file(&network_dir, |s: LianaSettings| s)
            .await
            .unwrap();
        assert_eq!(
            raw(&VaultsCopy::path(&network_dir))["wallets"][0]["later_field"]["kept"],
            true
        );
        let _ = std::fs::remove_dir_all(datadir.path());
    }

    /// Talia's preferences survive Liana closing its window.
    #[test]
    fn talia_s_preferences_survive_liana_closing_its_window() {
        let datadir = temp_datadir("global");
        let path = GlobalSettings::path(&datadir);
        GlobalSettings::update_appearance(&path, Appearance::Dark).unwrap();
        GlobalSettings::update_amounts_hidden(&path, true).unwrap();
        GlobalSettings::update_sidebar_collapsed(&path, true).unwrap();
        GlobalSettings::update_update_notice(&path, false).unwrap();

        liana_v16::close_window(&path);
        assert!(raw(&path).get("appearance").is_none());

        assert_eq!(GlobalSettings::load_appearance(&path), Appearance::Dark);
        assert!(GlobalSettings::load_amounts_hidden(&path));
        assert!(GlobalSettings::load_sidebar_collapsed(&path));
        assert!(!GlobalSettings::load_update_notice(&path));
        assert_eq!(
            GlobalSettings::load_window_config(&path),
            Some(WindowConfig {
                width: 1200.0,
                height: 800.0
            })
        );
        let _ = std::fs::remove_dir_all(datadir.path());
    }

    /// Preferences saved by an earlier version get their copy at launch.
    #[tokio::test]
    async fn earlier_preferences_get_their_copy_at_launch() {
        let datadir = temp_datadir("global-launch");
        let path = GlobalSettings::path(&datadir);
        std::fs::write(
            &path,
            br#"{"bitbox":null,"window_config":null,"amounts_hidden":true}"#,
        )
        .unwrap();
        keep_copies(&datadir).await;
        assert_eq!(GlobalCopy::read(&path).unwrap().amounts_hidden, Some(true));
        liana_v16::close_window(&path);
        assert!(GlobalSettings::load_amounts_hidden(&path));
        let _ = std::fs::remove_dir_all(datadir.path());
    }

    /// The copies hold the lock's verifier: their owner's only.
    #[cfg(unix)]
    #[tokio::test]
    async fn the_copies_are_their_owner_s_only() {
        use std::os::unix::fs::PermissionsExt;
        let (datadir, network_dir) = network_with("private", TALIA_16_6);
        keep_vaults_copy(&network_dir).await.unwrap();
        let mode = std::fs::metadata(VaultsCopy::path(&network_dir))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
        let path = GlobalSettings::path(&datadir);
        GlobalSettings::update_amounts_hidden(&path, true).unwrap();
        let mode = std::fs::metadata(GlobalCopy::path(&path))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
        let _ = std::fs::remove_dir_all(datadir.path());
    }
}
