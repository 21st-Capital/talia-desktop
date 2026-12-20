use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::app::cache::FiatPrice;
use crate::dir::LianaDirectory;
use crate::{
    app::settings, daemon::DaemonBackend, hw::HardwareWalletConfig, node::NodeType, signer::Signer,
};

use liana::{
    descriptors::LianaDescriptor,
    miniscript::bitcoin::{
        self,
        bip32::{ChildNumber, Fingerprint},
        secp256k1, Address,
    },
    signer::HotSigner,
};

use super::settings::{fiat, WalletId, WalletSettings};

const DEFAULT_WALLET_NAME: &str = "Liana";

pub fn wallet_name(main_descriptor: &LianaDescriptor) -> String {
    let desc = main_descriptor.to_string();
    let checksum = desc
        .split_once('#')
        .map(|(_, checksum)| checksum)
        .unwrap_or("");
    format!(
        "{}{}{}",
        DEFAULT_WALLET_NAME,
        if checksum.is_empty() { "" } else { "-" },
        checksum
    )
}

/// Talia: the vault's name on its signing devices (decided 2026-12-01, as on
/// Talia for iPhone): the name the client chose, in what every device takes.
/// Accents are taken off, then only A-Z, a-z, 0-9, space, "-" and "_" stay, at
/// most 16 characters; "Talia vault" when fewer than two are left. A
/// Coldcard and a Jade find the vault by this name, and a Ledger's
/// registration holds it, so it is kept in the vault's settings and never
/// changed afterwards: a vault named before keeps its "Liana-" name.
pub fn device_name(alias: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    let kept: String = alias
        .nfkd()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_'))
        .collect();
    let words = kept.split_whitespace().collect::<Vec<_>>().join(" ");
    let name: String = words.chars().take(DEVICE_NAME_LIMIT).collect();
    let name = name.trim().to_string();
    if name.chars().count() >= 2 {
        name
    } else {
        "Talia vault".to_string()
    }
}

/// The most characters of a vault's name on its signing devices.
pub const DEVICE_NAME_LIMIT: usize = 16;

/// The most characters of a vault's name on a Jade.
pub const JADE_NAME_LIMIT: usize = 15;

/// The longest name a device of this kind takes, and what stands for a
/// space in it.
fn name_rules(kind: &str) -> (usize, char) {
    if kind == "jade" {
        (JADE_NAME_LIMIT, '-')
    } else {
        (DEVICE_NAME_LIMIT, ' ')
    }
}

/// Talia: a vault's name as a device of this kind takes it (decided
/// 2026-12-01). A Jade takes printable characters without spaces (ASCII 33
/// to 126) and at most 15 of them: its spaces become "-", "Family vault"
/// is "Family-vault". It refused any other name with "Missing or invalid
/// descriptor name parameter". Other devices take the name as it is.
pub fn fit_device_name(kind: &str, name: &str) -> String {
    let (limit, space) = name_rules(kind);
    if space == ' ' {
        return name.to_string();
    }
    let fit: String = name
        .trim()
        .chars()
        .map(|c| if c == ' ' { space } else { c })
        .filter(|c| ('!'..='~').contains(c))
        .take(limit)
        .collect();
    if fit.chars().count() >= 2 {
        fit
    } else {
        "Talia-vault".to_string()
    }
}

/// Talia: a name for the vault on a device of this kind that none of the
/// `taken` names is, letters' case aside (decided 2026-12-01, as Talia for
/// iPhone's `uniqueVaultName`): `base` when it is free, else `base` shortened
/// so " 2", " 3", ... ("-2" on a Jade) fit within the device's limit. A
/// Coldcard refuses a second vault under a name it holds, and was then asked
/// to sign under the other vault's name.
pub fn unique_device_name(kind: &str, base: &str, taken: &[String]) -> String {
    let (limit, space) = name_rules(kind);
    let fit: String = fit_device_name(kind, base)
        .trim()
        .chars()
        .take(limit)
        .collect();
    let wanted = match fit.trim() {
        "" => fit_device_name(kind, "Talia vault"),
        fit => fit.to_string(),
    };
    let used: HashSet<String> = taken.iter().map(|t| t.trim().to_lowercase()).collect();
    if !used.contains(&wanted.to_lowercase()) {
        return wanted;
    }
    for n in 2..100 {
        let suffix = format!("{space}{n}");
        let cut: String = wanted.chars().take(limit - suffix.len()).collect();
        let candidate = format!("{}{suffix}", cut.trim().trim_end_matches(space));
        if !used.contains(&candidate.to_lowercase()) {
            return candidate;
        }
    }
    wanted
}

#[derive(Debug, Clone)]
pub struct Wallet {
    pub name: String,
    pub alias: Option<String>,
    pub main_descriptor: LianaDescriptor,
    pub descriptor_checksum: String,
    pub pinned_at: Option<i64>,
    // TODO: We could replace these two fields with `keys: HashMap<Fingerprint, settings::KeySetting>`.
    pub keys_aliases: HashMap<Fingerprint, String>,
    /// Talia: the signing device each key is on, where it is known
    /// (decided 2026-11-30).
    pub key_devices: HashMap<Fingerprint, liana_ui::component::device::Model>,
    pub provider_keys: HashMap<Fingerprint, settings::ProviderKey>,
    pub hardware_wallets: Vec<HardwareWalletConfig>,
    /// Talia: the name each signing device holds the vault under, where it
    /// was kept (decided 2026-12-01). See `name_on`.
    pub device_names: Vec<settings::DeviceName>,
    /// Talia: how each key's device signs, where the client said (decided
    /// 2026-12-01).
    pub key_links: HashMap<Fingerprint, liana_ui::component::device::Link>,
    pub signer: Option<Arc<Signer>>,
    pub fiat_price_setting: Option<fiat::PriceSetting>,
    pub encrypted_backup_privacy_mode: bool,
    pub remote_backend_auth: Option<settings::AuthConfig>,
}

impl Wallet {
    pub fn new(main_descriptor: LianaDescriptor) -> Self {
        Self {
            name: wallet_name(&main_descriptor),
            alias: None,
            descriptor_checksum: main_descriptor
                .to_string()
                .split_once('#')
                .map(|(_, checksum)| checksum)
                .unwrap()
                .to_string(),
            pinned_at: None,
            main_descriptor,
            keys_aliases: HashMap::new(),
            key_devices: HashMap::new(),
            provider_keys: HashMap::new(),
            hardware_wallets: Vec::new(),
            device_names: Vec::new(),
            key_links: HashMap::new(),
            signer: None,
            fiat_price_setting: None,
            encrypted_backup_privacy_mode: false,
            remote_backend_auth: None,
        }
    }

    pub fn with_name(mut self, name: String) -> Self {
        self.name = name;
        self
    }

    pub fn with_alias(mut self, alias: Option<String>) -> Self {
        self.alias = alias;
        self
    }

    // To match with WalletSettings.wallet_id
    pub fn id(&self) -> WalletId {
        WalletId::new(self.descriptor_checksum.clone(), self.pinned_at)
    }

    pub fn with_pinned_at(mut self, pinned_at: Option<i64>) -> Self {
        self.pinned_at = pinned_at;
        self
    }

    pub fn with_key_devices(
        mut self,
        devices: HashMap<Fingerprint, liana_ui::component::device::Model>,
    ) -> Self {
        self.key_devices = devices;
        self
    }

    pub fn with_key_aliases(mut self, aliases: HashMap<Fingerprint, String>) -> Self {
        self.keys_aliases = aliases;
        self
    }

    pub fn with_provider_keys(
        mut self,
        provider_keys: HashMap<Fingerprint, settings::ProviderKey>,
    ) -> Self {
        self.provider_keys = provider_keys;
        self
    }

    pub fn with_hardware_wallets(mut self, hardware_wallets: Vec<HardwareWalletConfig>) -> Self {
        self.hardware_wallets = hardware_wallets;
        self
    }

    pub fn with_device_names(mut self, device_names: Vec<settings::DeviceName>) -> Self {
        self.device_names = device_names;
        self
    }

    pub fn with_key_links(
        mut self,
        key_links: HashMap<Fingerprint, liana_ui::component::device::Link>,
    ) -> Self {
        self.key_links = key_links;
        self
    }

    /// Talia: what this computer keeps of the vault's keys (decided
    /// 2026-12-20): each key's device, how it signs, and the names the
    /// devices hold the vault under. A vault on a remote backend reads
    /// them here too: nothing on the backend holds them.
    pub fn with_devices_kept_here(self, wallet_settings: &WalletSettings) -> Self {
        self.with_key_devices(wallet_settings.key_devices())
            .with_key_links(wallet_settings.key_links())
            .with_device_names(wallet_settings.device_names.clone())
    }

    /// Talia: the name a signing device registers this vault under from now
    /// on (decided 2026-12-01): the name the client chose, as Talia for
    /// iPhone writes it, or the vault's saved name when it has none. A vault
    /// made before keeps "Liana-<checksum>" as its saved name, which the
    /// devices that already hold it know it by; a device that registers it
    /// now holds the client's name.
    /// [`Self::registration_name`], or the vault's saved name for a vault
    /// of the remote backend, which registers every device under it.
    pub fn registration_name_for(&self, remote: bool) -> String {
        if remote {
            self.name.clone()
        } else {
            self.registration_name()
        }
    }

    /// Talia: the name a device of this kind registers the vault under,
    /// as that device takes it (decided 2026-12-01): see [`fit_device_name`].
    pub fn registration_name_on(&self, kind: &str, remote: bool) -> String {
        fit_device_name(kind, &self.registration_name_for(remote))
    }

    pub fn registration_name(&self) -> String {
        device_name(
            self.alias
                .as_deref()
                .filter(|alias| !alias.trim().is_empty())
                .unwrap_or(&self.name),
        )
    }

    /// Talia: the name to talk to this device with about the vault (decided
    /// 2026-12-01): the name it registered the vault under when Talia kept
    /// it, else the vault's saved name, the one Liana and older Talia
    /// registered every device with. A Ledger's token and a Coldcard or
    /// Jade that already holds the vault keep working.
    pub fn name_on(&self, kind: &str, fingerprint: Fingerprint) -> String {
        self.device_names
            .iter()
            .find(|kept| kept.kind == kind && kept.fingerprint == fingerprint)
            .map(|kept| kept.name.clone())
            // As the device took it: a Jade, a vault's saved name with its
            // spaces made "-" (decided 2026-12-01).
            .unwrap_or_else(|| fit_device_name(kind, &self.name))
    }

    pub fn with_signer(mut self, signer: Signer) -> Self {
        self.signer = Some(Arc::new(signer));
        self
    }

    pub fn with_privacy_mode(mut self, privacy_mode: bool) -> Self {
        self.encrypted_backup_privacy_mode = privacy_mode;
        self
    }

    pub fn with_fiat_price_setting(
        mut self,
        fiat_price_setting: Option<fiat::PriceSetting>,
    ) -> Self {
        self.fiat_price_setting = fiat_price_setting;
        self
    }

    pub fn with_remote_backend_auth(mut self, auth_cfg: settings::AuthConfig) -> Self {
        self.remote_backend_auth = Some(auth_cfg);
        self
    }

    pub fn descriptor_keys(&self) -> HashSet<Fingerprint> {
        let info = self.main_descriptor.policy();
        let mut descriptor_keys = HashSet::new();
        for (fingerprint, _) in info.primary_path().thresh_origins().1.iter() {
            descriptor_keys.insert(*fingerprint);
        }
        for path in info.recovery_paths().values() {
            for (fingerprint, _) in path.thresh_origins().1.iter() {
                descriptor_keys.insert(*fingerprint);
            }
        }
        descriptor_keys
    }

    /// Whether `address` is the receive address of the descriptor at `index`.
    pub fn is_receive_address(
        &self,
        address: &Address,
        index: ChildNumber,
        network: bitcoin::Network,
    ) -> bool {
        if index.is_hardened() {
            return false;
        }
        let secp = secp256k1::Secp256k1::verification_only();
        self.main_descriptor
            .receive_descriptor()
            .derive(index, &secp)
            .address(network)
            == *address
    }

    pub fn load_from_settings(self, wallet_settings: WalletSettings) -> Result<Self, WalletError> {
        if wallet_settings.descriptor_checksum != self.descriptor_checksum {
            Err(WalletError::WrongWalletLoaded)
        } else {
            Ok(self
                .with_key_devices(wallet_settings.key_devices())
                .with_key_links(wallet_settings.key_links())
                .with_key_aliases(wallet_settings.keys_aliases())
                .with_provider_keys(wallet_settings.provider_keys())
                .with_alias(wallet_settings.alias)
                .with_name(wallet_settings.name)
                .with_pinned_at(wallet_settings.pinned_at)
                .with_hardware_wallets(wallet_settings.hardware_wallets)
                .with_device_names(wallet_settings.device_names)
                // Talia: money on unless switched off (decided 2026-11-30).
                .with_fiat_price_setting(Some(fiat::PriceSetting::in_use(
                    wallet_settings.fiat_price,
                )))
                .with_privacy_mode(wallet_settings.encrypted_backup_privacy_mode))
        }
    }

    pub fn load_hotsigners(
        self,
        datadir_path: &LianaDirectory,
        network: bitcoin::Network,
    ) -> Result<Self, WalletError> {
        let hot_signers = match HotSigner::from_datadir(datadir_path.path(), network) {
            Ok(signers) => signers,
            Err(e) => match e {
                liana::signer::SignerError::MnemonicStorage(e) => {
                    if e.kind() == std::io::ErrorKind::NotFound {
                        Vec::new()
                    } else {
                        return Err(WalletError::HotSigner(e.to_string()));
                    }
                }
                _ => return Err(WalletError::HotSigner(e.to_string())),
            },
        };

        let curve = bitcoin::secp256k1::Secp256k1::signing_only();
        let keys = self.descriptor_keys();
        if let Some(hot_signer) = hot_signers
            .into_iter()
            .find(|s| keys.contains(&s.fingerprint(&curve)))
        {
            Ok(self.with_signer(Signer::new(hot_signer)))
        } else {
            Ok(self)
        }
    }

    pub fn keys(&self) -> HashMap<Fingerprint, settings::KeySetting> {
        let mut map = HashMap::new();
        self.keys_aliases.iter().for_each(|(fg, alias)| {
            map.insert(
                *fg,
                settings::KeySetting {
                    name: alias.clone(),
                    master_fingerprint: *fg,
                    provider_key: None,
                    device: None,
                },
            );
        });
        // A key whose device is known keeps it, named or not.
        self.key_devices.iter().for_each(|(fg, model)| {
            map.entry(*fg)
                .or_insert_with(|| settings::KeySetting {
                    name: String::new(),
                    master_fingerprint: *fg,
                    provider_key: None,
                    device: None,
                })
                .device = Some(settings::KeyDevice::of(*model));
        });

        self.provider_keys.iter().for_each(|(fg, key)| {
            if let Some(entry) = map.get_mut(fg) {
                entry.provider_key = Some(key.clone())
            }
        });

        map
    }

    /// Whether the wallet's fiat price setting is enabled and matches
    /// the given fiat price's source and currency.
    pub fn fiat_price_is_relevant(&self, fiat_price: &FiatPrice) -> bool {
        self.fiat_price_setting.as_ref().is_some_and(|sett| {
            sett.is_enabled
                && sett.source == fiat_price.source()
                && sett.currency == fiat_price.currency()
        })
    }
}

#[allow(clippy::large_enum_variant)]
#[derive(Debug)]
pub enum WalletError {
    WrongWalletLoaded,
    Settings(settings::SettingsError),
    HotSigner(String),
}

impl std::fmt::Display for WalletError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Self::WrongWalletLoaded => write!(f, "Wrong wallet was loaded"),
            Self::Settings(e) => write!(f, "Failed to load settings: {e}"),
            Self::HotSigner(e) => write!(f, "Failed to load hot signer: {e}"),
        }
    }
}

impl From<settings::SettingsError> for WalletError {
    fn from(error: settings::SettingsError) -> Self {
        WalletError::Settings(error)
    }
}

/// The sync status of a wallet with respect to the blockchain.
#[derive(Debug, Clone, PartialEq)]
pub enum SyncStatus {
    /// Wallet and blockchain are fully synced.
    Synced,
    /// Wallet is performing a full scan of the blockchain.
    WalletFullScan,
    /// Wallet is syncing with latest transactions.
    LatestWalletSync,
    /// Blockchain is syncing with given progress between 0.0 and 1.0.
    BlockchainSync(f64),
}

impl SyncStatus {
    pub fn is_synced(&self) -> bool {
        self == &SyncStatus::Synced
    }

    /// Whether the wallet itself, and not the blockchain, is syncing.
    pub fn wallet_is_syncing(&self) -> bool {
        self == &SyncStatus::WalletFullScan || self == &SyncStatus::LatestWalletSync
    }
}

/// Get the [`SyncStatus`].
///
/// The `last_poll_at_startup` is the timestamp of the last poll
/// of the blockchain when the application was first loaded, while
/// `last_poll` refers to the most recent poll.
///
/// `sync_progress` is the blockchain synchronization progress as
/// a number between `0.0` and `1.0`.
pub fn sync_status(
    daemon_backend: DaemonBackend,
    blockheight: i32,
    sync_progress: f64,
    last_poll: Option<u32>,
    last_poll_at_startup: Option<u32>,
) -> SyncStatus {
    if sync_progress < 1.0 {
        return SyncStatus::BlockchainSync(sync_progress);
    } else if blockheight <= 0 {
        // If blockheight <= 0, then this is a newly created wallet.
        // If user imported descriptor and is using a local bitcoind, a rescan
        // will need to be performed in order to see past transactions and so the
        // syncing status could be misleading as it could suggest the rescan is
        // being performed.
        // For external daemon or if we otherwise don't know the node type,
        // treat it the same as bitcoind to be sure we don't mislead the user.
        if daemon_backend == DaemonBackend::RemoteBackend
            || daemon_backend == DaemonBackend::EmbeddedLianad(Some(NodeType::Electrum))
        {
            return SyncStatus::WalletFullScan;
        }
    }
    // For an existing wallet with any local node type, if the first poll has
    // not completed, then the wallet has not yet caught up with the tip.
    // An existing wallet with remote backend remains synced so we can ignore it.
    // If external daemon, we cannot be sure it will return last poll as it
    // depends on the version, so assume it won't unless the last poll at
    // startup is set.
    // TODO: should we check the daemon version at GUI startup?
    else if last_poll <= last_poll_at_startup
        && (daemon_backend.is_embedded()
            || (daemon_backend == DaemonBackend::ExternalLianad && last_poll_at_startup.is_some()))
    {
        return SyncStatus::LatestWalletSync;
    }
    SyncStatus::Synced
}

#[cfg(test)]
mod device_name_tests {
    use super::device_name;

    /// Talia: the client's own name on the device, as Talia for iPhone
    /// writes it on a Coldcard (decided 2026-12-01).
    #[test]
    fn the_vault_keeps_the_name_the_client_chose() {
        assert_eq!(device_name("Family Vault"), "Family Vault");
        assert_eq!(device_name("  Testvault 1510 "), "Testvault 1510");
        // Accents off, as the phone's NFKD does; what no device takes goes.
        assert_eq!(device_name("Müller Tresor"), "Muller Tresor");
        assert_eq!(device_name("Bob's vault!"), "Bobs vault");
        assert_eq!(device_name("My_vault-2"), "My_vault-2");
        // At most 16 characters, never ending on a space.
        assert_eq!(device_name("Grandmother's savings"), "Grandmothers sav");
        assert_eq!(device_name("Sixteen chars ab cd"), "Sixteen chars ab");
        assert_eq!(device_name("Fifteen chars a bcd"), "Fifteen chars a");
        // Too little left: the phone's own fallback.
        assert_eq!(device_name(""), "Talia vault");
        assert_eq!(device_name("€"), "Talia vault");
        assert_eq!(device_name("X"), "Talia vault");
    }
}

#[cfg(test)]
mod name_on_tests {
    use super::*;
    use crate::app::settings::DeviceName;
    use std::str::FromStr;

    const DESC: &str = "wsh(or_d(multi(2,[ffd63c8d/48'/1'/0'/2']tpubDExA3EC3iAsPxPhFn4j6gMiVup6V2eH3qKyk69RcTc9TTNRfFYVPad8bJD5FCHVQxyBT4izKsvr7Btd2R4xmQ1hZkvsqGBaeE82J71uTK4N/<0;1>/*,[de6eb005/48'/1'/0'/2']tpubDFGuYfS2JwiUSEXiQuNGdT3R7WTDhbaE6jbUhgYSSdhmfQcSx7ZntMPPv7nrkvAqjpj3jX9wbhSGMeKVao4qAzhbNyBi7iQmv5xxQk6H6jz/<0;1>/*),and_v(v:pkh([ffd63c8d/48'/1'/0'/2']tpubDExA3EC3iAsPxPhFn4j6gMiVup6V2eH3qKyk69RcTc9TTNRfFYVPad8bJD5FCHVQxyBT4izKsvr7Btd2R4xmQ1hZkvsqGBaeE82J71uTK4N/<2;3>/*),older(3))))#p9ax3xxp";

    /// A vault set up before Talia named its devices' vaults: saved as
    /// "Liana-<checksum>", named "Testvault 1510" by the client.
    fn legacy() -> Wallet {
        Wallet::new(LianaDescriptor::from_str(DESC).unwrap())
            .with_name("Liana-vtyjf875".into())
            .with_alias(Some("Testvault 1510".into()))
    }

    /// Talia: a device is talked to with the name it holds the vault
    /// under, kept when it registered it, else the vault's saved name
    /// (decided 2026-12-01).
    #[test]
    fn a_device_is_talked_to_with_the_name_it_holds() {
        let ledger = Fingerprint::from_str("ffd63c8d").unwrap();
        let coldcard = Fingerprint::from_str("de6eb005").unwrap();
        let stranger = Fingerprint::from_str("aabbccdd").unwrap();
        let wallet = legacy()
            .with_hardware_wallets(vec![HardwareWalletConfig {
                kind: "ledger".into(),
                fingerprint: ledger,
                token: "00".repeat(32),
            }])
            .with_device_names(vec![DeviceName {
                kind: "coldcard".into(),
                fingerprint: coldcard,
                name: "Testvault 1510".into(),
            }]);
        // The kept name wins.
        assert_eq!(wallet.name_on("coldcard", coldcard), "Testvault 1510");
        // A Ledger registered by Liana, its token without a kept name: the
        // name the token holds, the vault's saved one.
        assert_eq!(wallet.name_on("ledger", ledger), "Liana-vtyjf875");
        // Another kind of device with the same key: not this one's name.
        assert_eq!(wallet.name_on("jade", coldcard), "Liana-vtyjf875");
        // Unknown: the saved name, which a device that already holds the
        // vault knows it by.
        assert_eq!(wallet.name_on("coldcard", stranger), "Liana-vtyjf875");
    }

    /// Talia: a new registration carries the name the client chose, an
    /// old vault's too (decided 2026-12-01).
    #[test]
    fn a_new_registration_takes_the_clients_name() {
        assert_eq!(legacy().registration_name(), "Testvault 1510");
        assert_eq!(
            legacy()
                .with_alias(Some("Müller Tresor für die Kinder".into()))
                .registration_name(),
            "Muller Tresor fu"
        );
        // No name chosen, or only spaces: the saved one.
        assert_eq!(
            legacy().with_alias(None).registration_name(),
            "Liana-vtyjf875"
        );
        assert_eq!(
            legacy().with_alias(Some("  ".into())).registration_name(),
            "Liana-vtyjf875"
        );
        // A vault Talia set up: its saved name is already the client's.
        let new = Wallet::new(LianaDescriptor::from_str(DESC).unwrap())
            .with_name(device_name("Family Vault"))
            .with_alias(Some("Family Vault".into()));
        assert_eq!(new.registration_name(), new.name);
    }
}

#[cfg(test)]
mod device_kind_name_tests {
    use super::*;
    use crate::app::settings::DeviceName;
    use std::str::FromStr;

    const DESC: &str = "wsh(or_d(multi(2,[ffd63c8d/48'/1'/0'/2']tpubDExA3EC3iAsPxPhFn4j6gMiVup6V2eH3qKyk69RcTc9TTNRfFYVPad8bJD5FCHVQxyBT4izKsvr7Btd2R4xmQ1hZkvsqGBaeE82J71uTK4N/<0;1>/*,[de6eb005/48'/1'/0'/2']tpubDFGuYfS2JwiUSEXiQuNGdT3R7WTDhbaE6jbUhgYSSdhmfQcSx7ZntMPPv7nrkvAqjpj3jX9wbhSGMeKVao4qAzhbNyBi7iQmv5xxQk6H6jz/<0;1>/*),and_v(v:pkh([ffd63c8d/48'/1'/0'/2']tpubDExA3EC3iAsPxPhFn4j6gMiVup6V2eH3qKyk69RcTc9TTNRfFYVPad8bJD5FCHVQxyBT4izKsvr7Btd2R4xmQ1hZkvsqGBaeE82J71uTK4N/<2;3>/*),older(3))))#p9ax3xxp";

    /// Talia: a Jade takes a name without spaces, at most 15 characters
    /// (decided 2026-12-01); other devices take it as it is.
    #[test]
    fn a_jade_takes_the_name_without_spaces() {
        assert_eq!(fit_device_name("jade", "Family vault"), "Family-vault");
        assert_eq!(
            fit_device_name("jade", "Sixteen chars ab"),
            "Sixteen-chars-a"
        );
        assert_eq!(fit_device_name("jade", "Talia vault"), "Talia-vault");
        assert_eq!(fit_device_name("jade", "Liana-vtyjf875"), "Liana-vtyjf875");
        assert_eq!(fit_device_name("jade", " "), "Talia-vault");
        assert!(fit_device_name("jade", "Grandmothers sav")
            .chars()
            .all(|c| ('!'..='~').contains(&c)));
        assert_eq!(fit_device_name("coldcard", "Family vault"), "Family vault");
        assert_eq!(
            fit_device_name("ledger", "Sixteen chars ab"),
            "Sixteen chars ab"
        );

        // A vault named on this computer: its Jade registers it, and is
        // talked to, under the same fitted name, kept or not.
        let wallet = Wallet::new(LianaDescriptor::from_str(DESC).unwrap())
            .with_name(device_name("Family vault 2026"))
            .with_alias(Some("Family vault 2026".into()));
        let jade = Fingerprint::from_str("ffd63c8d").unwrap();
        let registered = wallet.registration_name_on("jade", false);
        assert_eq!(registered, "Family-vault-20");
        assert_eq!(wallet.name_on("jade", jade), registered);
        assert_eq!(
            wallet.registration_name_on("coldcard", false),
            "Family vault 202"
        );
        let kept = wallet.with_device_names(vec![DeviceName {
            kind: "jade".into(),
            fingerprint: jade,
            name: registered.clone(),
        }]);
        assert_eq!(kept.name_on("jade", jade), registered);
    }

    /// Talia: a name none of the device's vaults has, as Talia for iPhone's
    /// `uniqueVaultName` (decided 2026-12-01).
    #[test]
    fn a_taken_name_gets_a_number_within_the_limit() {
        let taken = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        assert_eq!(
            unique_device_name("coldcard", "Family vault", &taken(&[])),
            "Family vault"
        );
        assert_eq!(
            unique_device_name(
                "coldcard",
                "Talia Test Vault",
                &taken(&["talia test vault"])
            ),
            "Talia Test Vau 2"
        );
        assert_eq!(
            unique_device_name(
                "coldcard",
                "Talia Test Vault",
                &taken(&["Talia Test Vault", "Talia Test Vau 2"])
            ),
            "Talia Test Vau 3"
        );
        assert_eq!(
            unique_device_name("coldcard", "Short", &taken(&["Short"])),
            "Short 2"
        );
        // A Jade's own way: "-2", 15 characters at most.
        assert_eq!(
            unique_device_name("jade", "Family vault 2026", &taken(&["Family-vault-20"])),
            "Family-vault-2"
        );
        for name in [
            unique_device_name(
                "coldcard",
                "Talia Test Vault",
                &taken(&["Talia Test Vault"]),
            ),
            unique_device_name("jade", "Talia Test Vault", &taken(&["Talia-Test-Vaul"])),
        ] {
            assert!(name.chars().count() <= DEVICE_NAME_LIMIT, "{}", name);
            assert!(!name.ends_with(' '), "{}", name);
        }
    }
}
