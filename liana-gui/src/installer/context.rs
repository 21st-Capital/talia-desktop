use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
    time::Duration,
};

use crate::{
    app::settings::KeySetting,
    backup::Backup,
    dir::LianaDirectory,
    node::bitcoind::{Bitcoind, InternalBitcoindConfig},
    services::connect::client::backend::{BackendClient, BackendWalletClient},
    signer::Signer,
};
use async_hwi::DeviceKind;
use liana::{
    descriptors::{LianaDescriptor, LianaPolicy, PathInfo},
    miniscript::bitcoin,
};
use lianad::config::{BitcoinBackend, BitcoinConfig};

#[derive(Debug, Clone)]
pub struct CompileInputs {
    pub primary: PathInfo,
    pub recovery: BTreeMap<u16, PathInfo>,
}

impl CompileInputs {
    /// The new vault's descriptor, composed by Liana's own code. Every new
    /// vault is SegWit (`wsh`), never Taproot, and the setup offers no
    /// choice (decided 2026-12-07): a SegWit address shows none of the
    /// vault's keys until coins are spent from it.
    pub fn compile(self) -> Result<LianaDescriptor, String> {
        let policy =
            LianaPolicy::new_legacy(self.primary, self.recovery).map_err(|e| e.to_string())?;
        Ok(LianaDescriptor::new(policy))
    }
}

#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone)]
pub enum RemoteBackend {
    Undefined,
    None,
    // The installer will have to create a wallet from the created descriptor.
    WithoutWallet(BackendClient),
    // The installer will have to fetch the wallet and only install the missing configuration files.
    WithWallet(BackendWalletClient),
}

impl RemoteBackend {
    pub fn user_email(&self) -> Option<&str> {
        match self {
            Self::WithWallet(b) => Some(b.user_email()),
            Self::WithoutWallet(b) => Some(b.user_email()),
            _ => None,
        }
    }

    pub fn is_none(&self) -> bool {
        matches!(self, RemoteBackend::None)
    }
    pub fn is_some(&self) -> bool {
        matches!(
            self,
            RemoteBackend::WithoutWallet { .. } | RemoteBackend::WithWallet { .. }
        )
    }
}

/// The wallet shapes the installer offers: the iPhone app's three, built with
/// 21st Capital, and Liana's own "Build your own".
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum DescriptorTemplate {
    /// Multi-Signature, 2 of 3.
    #[default]
    TwoOfThree,
    /// Multi-Signature, 2 of 2.
    TwoOfTwo,
    /// Single Signature with the 21st Capital Rescue Key.
    SingleWithRescue,
    Custom,
}

impl DescriptorTemplate {
    /// Talia: whether this shape is offered on the network (decided
    /// 2026-12-01). The single key vault always needs 21st Capital's Rescue
    /// Key, issued on Bitcoin and Testnet4 only: elsewhere it could never
    /// be finished.
    pub fn offered_on(self, network: bitcoin::Network) -> bool {
        self != Self::SingleWithRescue
            || crate::installer::talia_keys::contract_network(network).is_some()
    }
}

#[derive(Clone)]
pub struct Context {
    pub bitcoin_config: BitcoinConfig,
    pub bitcoin_backend: Option<BitcoinBackend>,
    pub descriptor_template: DescriptorTemplate,
    pub descriptor: Option<LianaDescriptor>,
    pub keys: HashMap<bitcoin::bip32::Fingerprint, KeySetting>,
    pub hws: Vec<(DeviceKind, bitcoin::bip32::Fingerprint, Option<[u8; 32]>)>,
    pub liana_directory: LianaDirectory,
    pub network: bitcoin::Network,
    pub hw_is_used: bool,
    /// Talia: the client's keys on signing devices of their own, the
    /// primary path's first (decided 2026-12-08): the registration step
    /// lists these and asks each one's device. Empty for a vault being
    /// imported, whose keys are read from its descriptor there.
    pub device_keys: Vec<bitcoin::bip32::Fingerprint>,
    // In case a user entered a mnemonic,
    // we don't want to override the generated signer with it.
    pub recovered_signer: Option<Arc<Signer>>,
    pub bitcoind_is_external: bool,
    pub internal_bitcoind_config: Option<InternalBitcoindConfig>,
    pub internal_bitcoind: Option<Bitcoind>,
    pub remote_backend: RemoteBackend,
    /// The vault connects through a public Electrum server found at setup
    /// (`bitcoin_backend` holds it), so the own-node steps are skipped
    /// (decided 2026-11-30).
    pub public_server: bool,
    pub backup: Option<Backup>,
    pub wallet_alias: String,
    pub pending_compile: Option<CompileInputs>,
    pub encrypted_backup_privacy_mode: bool,
    /// Talia: the name each signing device registered the vault under at
    /// this setup (decided 2026-12-01), kept in the vault's settings.
    pub device_names: Vec<crate::app::settings::DeviceName>,
    /// Talia: the saved name of the remote backend's vault being imported
    /// (decided 2026-12-01): its devices are registered under it.
    pub remote_wallet_name: Option<String>,
}

impl Context {
    pub fn new(
        network: bitcoin::Network,
        liana_directory: LianaDirectory,
        remote_backend: RemoteBackend,
    ) -> Self {
        Self {
            descriptor_template: DescriptorTemplate::default(),
            bitcoin_config: BitcoinConfig {
                network,
                poll_interval_secs: Duration::from_secs(30),
            },
            hws: Vec::new(),
            keys: HashMap::new(),
            bitcoin_backend: None,
            descriptor: None,
            liana_directory,
            network,
            hw_is_used: false,
            device_keys: Vec::new(),
            recovered_signer: None,
            bitcoind_is_external: true,
            internal_bitcoind_config: None,
            internal_bitcoind: None,
            remote_backend,
            public_server: false,
            wallet_alias: String::new(),
            backup: None,
            pending_compile: None,
            encrypted_backup_privacy_mode: false,
            device_names: Vec::new(),
            remote_wallet_name: None,
        }
    }

    /// Talia: the vault's name on its signing devices (decided 2026-12-01):
    /// the saved name of a remote backend's vault being imported, which the
    /// app talks to its devices with; otherwise the name the client chose,
    /// which a vault made now is saved under, on this computer or on the
    /// remote backend.
    pub fn vault_device_name(&self) -> String {
        match (&self.remote_backend, &self.remote_wallet_name) {
            (RemoteBackend::WithWallet(_), Some(name)) => name.clone(),
            _ => crate::app::wallet::device_name(&self.wallet_alias),
        }
    }
}
