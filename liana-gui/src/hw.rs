use iced::Task;
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
};

use crate::{
    app::{settings, wallet::Wallet},
    dir::LianaDirectory,
};
use async_hwi::{
    bitbox::{api::runtime, BitBox02, PairingBitbox02},
    coldcard,
    jade::{self, Jade},
    ledger, specter, DeviceKind, Error as HWIError, Version, HWI,
};
use iced::futures::{SinkExt, Stream};
use liana::miniscript::bitcoin::{bip32::Fingerprint, hashes::hex::FromHex, Network};
use liana_ui::component::device::Model;
use serde::{Deserialize, Serialize};
use tracing::{debug, info, warn};

#[cfg(test)]
pub mod fake;

#[derive(Debug, Clone)]
pub enum UnsupportedReason {
    Version {
        minimal_supported_version: String,
    },
    Method(&'static str),
    NotPartOfWallet(Fingerprint),
    WrongNetwork,
    AppIsNotOpen,
    /// Talia: seen on its cable and still locked: it has not answered yet
    /// (decided 2026-11-30). A Ledger asking for its PIN, a BitBox before
    /// its password is in.
    DeviceLocked,
    /// Talia: seen on its cable, and another program holds it (decided
    /// 2026-12-01): Ledger Live, the BitBoxApp, Sparrow. macOS gives a
    /// device to one program at a time; the next poll opens it once the
    /// other program lets go.
    InUse,
}

// Todo drop the Clone, to remove the Mutex on HardwareWallet::Locked
#[derive(Debug, Clone)]
pub enum HardwareWallet {
    Unsupported {
        id: String,
        kind: DeviceKind,
        version: Option<Version>,
        reason: UnsupportedReason,
    },
    Locked {
        id: String,
        // None if the device is currently unlocking in a command.
        device: Arc<Mutex<Option<LockedDevice>>>,
        pairing_code: Option<String>,
        kind: DeviceKind,
    },
    Supported {
        id: String,
        device: Arc<dyn HWI + Sync + Send>,
        kind: DeviceKind,
        fingerprint: Fingerprint,
        version: Option<Version>,
        registered: Option<bool>,
        alias: Option<String>,
    },
}

pub enum LockedDevice {
    BitBox02(Box<PairingBitbox02<runtime::TokioRuntime>>),
    Jade(Jade<jade::SerialTransport>),
}

impl std::fmt::Debug for LockedDevice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WaitingConfirmBitBox").finish()
    }
}

impl HardwareWallet {
    async fn new(
        id: String,
        device: Arc<dyn HWI + Send + Sync>,
        aliases: Option<&HashMap<Fingerprint, String>>,
    ) -> Result<Self, HWIError> {
        let kind = device.device_kind();
        let fingerprint = device.get_master_fingerprint().await?;
        let version = device.get_version().await.ok();
        Ok(Self::Supported {
            id,
            device,
            kind,
            fingerprint,
            version,
            registered: None,
            alias: aliases.and_then(|aliases| aliases.get(&fingerprint).cloned()),
        })
    }

    fn id(&self) -> &String {
        match self {
            Self::Locked { id, .. } => id,
            Self::Unsupported { id, .. } => id,
            Self::Supported { id, .. } => id,
        }
    }

    pub fn kind(&self) -> &DeviceKind {
        match self {
            Self::Locked { kind, .. } => kind,
            Self::Unsupported { kind, .. } => kind,
            Self::Supported { kind, .. } => kind,
        }
    }

    pub fn fingerprint(&self) -> Option<Fingerprint> {
        match self {
            Self::Locked { .. } => None,
            Self::Unsupported { .. } => None,
            Self::Supported { fingerprint, .. } => Some(*fingerprint),
        }
    }

    pub fn is_supported(&self) -> bool {
        matches!(self, Self::Supported { .. })
    }

    /// Talia: which product this is, for its drawing and its guide (decided
    /// 2026-11-30). See [`model_of`].
    pub fn model(&self) -> Option<Model> {
        model_of(self.kind(), self.id())
    }
}

/// How long an unlocked BitBox takes at most to open its session: one
/// that has not answered by then is waiting for its password.
const BITBOX_ANSWERS_WITHIN: std::time::Duration = std::time::Duration::from_millis(1500);

/// Marks a BitBox02 Nova in a device's id: both BitBoxes share one USB
/// product id and differ in the product name they report.
const NOVA_MARK: &str = "-nova";

/// Talia: a Coldcard's id, its model at its end (decided 2026-12-01): the
/// device library does not say which Coldcard it is, its version does.
const COLDCARD_Q_MARK: &str = "-q1";

fn coldcard_id(base: &str, label: Option<&str>) -> String {
    match label {
        Some(label @ ("q1" | "mk4" | "mk5")) => format!("{base}-{label}"),
        _ => base.to_string(),
    }
}

/// Whether `id` is the Coldcard listed as `base`, its model read or not.
fn is_coldcard_id(id: &str, base: &str) -> bool {
    id == base
        || id
            .strip_prefix(base)
            .is_some_and(|rest| rest.starts_with('-') && !rest[1..].contains('-'))
}

/// Talia: the product behind a connected device (decided 2026-11-30). The
/// device library names the brand only; the id this module gives a device
/// ends with its USB product id, which names a Ledger's model, and with
/// [`NOVA_MARK`] for a BitBox02 Nova.
pub fn model_of(kind: &DeviceKind, id: &str) -> Option<Model> {
    match kind {
        DeviceKind::Ledger => Some(
            id.rsplit('-')
                .next()
                .and_then(|product| product.parse::<u16>().ok())
                .map(Model::of_ledger_product)
                .unwrap_or(Model::Ledger),
        ),
        DeviceKind::BitBox02 if id.ends_with(NOVA_MARK) => Some(Model::BitBoxNova),
        DeviceKind::Coldcard if id.ends_with(COLDCARD_Q_MARK) => Some(Model::ColdcardQ),
        DeviceKind::Coldcard if id.ends_with("-mk4") || id.ends_with("-mk5") => {
            Some(Model::ColdcardMk4)
        }
        other => Model::of_kind(&other.to_string()),
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct HardwareWalletConfig {
    pub kind: String,
    pub fingerprint: Fingerprint,
    pub token: String,
}

impl HardwareWalletConfig {
    pub fn new(kind: &async_hwi::DeviceKind, fingerprint: Fingerprint, token: &[u8; 32]) -> Self {
        Self {
            kind: kind.to_string(),
            fingerprint,
            token: hex::encode(token),
        }
    }

    fn token(&self) -> [u8; 32] {
        let mut res = [0x00; 32];
        res.copy_from_slice(&Vec::from_hex(&self.token).unwrap());
        res
    }
}

#[derive(Debug, Clone)]
pub enum HardwareWalletMessage {
    Error(String),
    List(ConnectedList),
    /// A device unlocked, and the names of the vaults a Jade holds when it
    /// said them.
    Unlocked(
        String,
        Result<HardwareWallet, async_hwi::Error>,
        Option<Vec<String>>,
    ),
    /// Talia: a device seen on its cable before it answers, so a window
    /// can show what it is waiting for (decided 2026-11-30). The next list
    /// replaces it with what it turned out to be.
    Seen(HardwareWallet),
}

#[derive(Debug, Clone)]
pub struct ConnectedList {
    pub new: Vec<HardwareWallet>,
    still: Vec<String>,
    /// Talia: the vaults each Coldcard just opened holds, by name and
    /// descriptor (decided 2026-12-01).
    pub coldcard_vaults: Vec<(Fingerprint, Vec<(String, String)>)>,
    /// Talia: the names of the vaults each Jade just opened holds (decided
    /// 2026-12-01).
    pub jade_names: Vec<(Fingerprint, Vec<String>)>,
}

pub struct HardwareWallets {
    network: Network,
    pub list: Vec<HardwareWallet>,
    pub aliases: HashMap<Fingerprint, String>,
    wallet: Option<Arc<Wallet>>,
    datadir_path: LianaDirectory,
    /// Talia: which poll fills this list (decided 2026-12-01). A list that
    /// starts empty again gets a poll of its own: the poll sends a device
    /// once and then only says it is "still" there, so a poll that kept
    /// running behind an emptied list never sent its devices again. A
    /// Coldcard that had just registered the vault was never asked to sign.
    epoch: u64,
    /// Talia: the vaults each Coldcard of this list holds, by name and
    /// descriptor, as it listed them when it was opened (decided
    /// 2026-12-01). A vault is registered on it under a name none of them
    /// has.
    coldcard_vaults: HashMap<Fingerprint, Vec<(String, String)>>,
    /// Talia: the names of the vaults each Jade of this list holds, as it
    /// said them when it was opened (decided 2026-12-01). A vault is
    /// registered on it under a name none of them has, as on a Coldcard.
    jade_names: HashMap<Fingerprint, Vec<String>>,
    /// Talia: whether this list already saved the vault under the name a
    /// connected Jade holds it under (decided 2026-12-20): see
    /// [`Self::name_for_liana`].
    named_for_liana: bool,
}

/// Talia: a new poll for each list that starts empty (decided 2026-12-01).
fn next_epoch() -> u64 {
    static EPOCH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    EPOCH.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

impl std::fmt::Debug for HardwareWallets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WaitingConfirmBitBox").finish()
    }
}

impl HardwareWallets {
    pub fn new(datadir_path: LianaDirectory, network: Network) -> Self {
        Self {
            network,
            list: Vec::new(),
            aliases: HashMap::new(),
            wallet: None,
            datadir_path,
            epoch: next_epoch(),
            coldcard_vaults: HashMap::new(),
            jade_names: HashMap::new(),
            named_for_liana: false,
        }
    }

    /// Talia: once a Jade connected to Talia holds this vault, the vault is
    /// saved under that name in the settings file Talia shares with Liana,
    /// so that Liana finds it on the Jade too (decided 2026-12-20). Only on
    /// this computer, once per list. See
    /// [`crate::app::wallet::Wallet::name_a_jade_holds`].
    fn name_for_liana(&mut self) -> Option<Task<HardwareWalletMessage>> {
        if self.named_for_liana {
            return None;
        }
        let wallet = self.wallet.as_ref()?;
        if wallet.remote_backend_auth.is_some() {
            return None;
        }
        let (fingerprint, name) = self.list.iter().find_map(|hw| match hw {
            HardwareWallet::Supported {
                kind: DeviceKind::Jade,
                fingerprint,
                registered: Some(true),
                ..
            } => wallet
                .name_a_jade_holds(*fingerprint)
                .map(|name| (*fingerprint, name)),
            _ => None,
        })?;
        self.named_for_liana = true;
        let network_dir = self.datadir_path.network_directory(self.network);
        let wallet_id = wallet.id();
        let saved = wallet.name.clone();
        Some(
            Task::perform(
                async move {
                    match crate::loader::save_name_a_jade_holds(
                        &network_dir,
                        wallet_id,
                        fingerprint,
                        saved,
                        name,
                    )
                    .await
                    {
                        Ok(()) => info!("The vault is now saved under the name its Jade holds"),
                        Err(e) => warn!("Could not save the vault's name its Jade holds: {}", e),
                    }
                },
                |_| (),
            )
            .discard(),
        )
    }

    /// The vaults the Coldcard with this fingerprint holds, by name and
    /// descriptor, when it said so.
    pub fn coldcard_vaults(&self, fingerprint: Fingerprint) -> Option<Vec<(String, String)>> {
        self.coldcard_vaults.get(&fingerprint).cloned()
    }

    /// Talia: the names of the vaults the Jade with this fingerprint holds,
    /// when it said them (decided 2026-12-01).
    pub fn jade_names(&self, fingerprint: Fingerprint) -> Option<Vec<String>> {
        self.jade_names.get(&fingerprint).cloned()
    }

    /// Talia: the names of the vaults a device of this kind holds, where it
    /// said them: a Coldcard's or a Jade's (decided 2026-12-01). A vault is
    /// registered on it under a name none of them has.
    pub fn names_held(&self, kind: &DeviceKind, fingerprint: Fingerprint) -> Option<Vec<String>> {
        match kind {
            DeviceKind::Coldcard => self
                .coldcard_vaults(fingerprint)
                .map(|stored| stored.into_iter().map(|(name, _)| name).collect()),
            DeviceKind::Jade => self.jade_names(fingerprint),
            _ => None,
        }
    }

    pub fn with_wallet(mut self, wallet: Arc<Wallet>) -> Self {
        self.aliases.clone_from(&wallet.keys_aliases);
        self.wallet = Some(wallet);
        self
    }

    /// Talia: the vault as it is now (decided 2026-12-01). Its registrations
    /// are part of the poll's name, so a device that has just registered it
    /// is read again with the name and token it now holds. The list starts
    /// empty then: a device this list still held could not be opened again
    /// (macOS gives one program, and one handle, a device at a time), and the
    /// new poll fills it at once.
    pub fn set_wallet(&mut self, wallet: Arc<Wallet>) {
        let changed = registrations_key(self.wallet.as_deref()) != registrations_key(Some(&wallet));
        self.aliases.clone_from(&wallet.keys_aliases);
        self.wallet = Some(wallet);
        if changed {
            self.list.clear();
            self.epoch = next_epoch();
        }
    }

    pub fn set_alias(&mut self, fg: Fingerprint, new_alias: String) {
        // remove all (fingerprint, alias) with same alias.
        self.aliases.retain(|_, a| *a != new_alias);
        for hw in &mut self.list {
            if let HardwareWallet::Supported {
                fingerprint, alias, ..
            } = hw
            {
                if *fingerprint == fg {
                    *alias = Some(new_alias.clone());
                } else if alias.as_ref() == Some(&new_alias) {
                    *alias = None;
                }
            }
        }
        self.aliases.insert(fg, new_alias);
    }

    pub fn reset_watch_list(&mut self) {
        self.list = Vec::new();
        self.epoch = next_epoch();
    }

    pub fn load_aliases(&mut self, aliases: HashMap<Fingerprint, String>) {
        self.aliases = aliases;
    }

    pub fn set_network(&mut self, network: Network) {
        self.network = network;
        self.list = Vec::new();
        self.epoch = next_epoch();
    }

    /// The name of the poll that fills this list: a new list, another
    /// network or new registrations each get a poll of their own.
    pub fn poll_id(&self) -> String {
        format!(
            "refresh-{}-{}-{}",
            self.network,
            registrations_key(self.wallet.as_deref()),
            self.epoch
        )
    }

    pub fn update(
        &mut self,
        message: HardwareWalletMessage,
    ) -> Result<Task<HardwareWalletMessage>, async_hwi::Error> {
        match message {
            HardwareWalletMessage::Error(e) => Err(async_hwi::Error::Device(e)),
            HardwareWalletMessage::Seen(hw) => {
                if !self.list.iter().any(|known| known.id() == hw.id()) {
                    self.list.push(hw);
                }
                Ok(Task::none())
            }
            HardwareWalletMessage::List(ConnectedList {
                still,
                mut new,
                coldcard_vaults,
                jade_names,
            }) => {
                self.coldcard_vaults.extend(coldcard_vaults);
                self.jade_names.extend(jade_names);
                // Talia: a device the poll says is still there must be in
                // this list (decided 2026-12-01); the log says so if not.
                for id in &still {
                    if !self.list.iter().any(|hw| hw.id() == id) {
                        warn!("Devices: the poll keeps {id}, which this list does not hold");
                    }
                }
                // remove disconnected
                self.list.retain(|hw| still.contains(hw.id()));
                self.list.append(&mut new);
                let mut cmds = Vec::new();
                for hw in &mut self.list {
                    match hw {
                        HardwareWallet::Supported {
                            fingerprint, alias, ..
                        } => {
                            *alias = self.aliases.get(fingerprint).cloned();
                        }
                        HardwareWallet::Locked { device, id, .. } => {
                            match device.lock().unwrap().take() {
                                None => {}
                                Some(LockedDevice::BitBox02(bb)) => {
                                    let id = id.to_string();
                                    let network = self.network;
                                    let wallet = self.wallet.clone();
                                    cmds.push(Task::perform(
                                        async move {
                                            (
                                                id.clone(),
                                                unlock_bitbox(id, network, bb, wallet).await,
                                            )
                                        },
                                        |(id, res)| HardwareWalletMessage::Unlocked(id, res, None),
                                    ));
                                }
                                Some(LockedDevice::Jade(device)) => {
                                    let id = id.clone();
                                    let id_cloned = id.clone();
                                    let network = self.network;
                                    let wallet = self.wallet.clone();
                                    cmds.push(Task::perform(
                                        async move {
                                            if let Err(e) = device.auth().await {
                                                return (id_cloned, Err(e.into()), None);
                                            }
                                            match open_jade(
                                                id,
                                                network,
                                                device,
                                                wallet.as_ref().map(|w| w.as_ref()),
                                                None,
                                            )
                                            .await
                                            {
                                                Ok((hw, names)) => (id_cloned, Ok(hw), names),
                                                Err(e) => (id_cloned, Err(e), None),
                                            }
                                        },
                                        |(id_cloned, res, names)| {
                                            HardwareWalletMessage::Unlocked(id_cloned, res, names)
                                        },
                                    ));
                                }
                            }
                        }
                        _ => {}
                    }
                }
                cmds.extend(self.name_for_liana());
                if cmds.is_empty() {
                    Ok(Task::none())
                } else {
                    Ok(Task::batch(cmds))
                }
            }
            HardwareWalletMessage::Unlocked(id, res, names) => {
                if let (Ok(HardwareWallet::Supported { fingerprint, .. }), Some(names)) =
                    (&res, names)
                {
                    self.jade_names.insert(*fingerprint, names);
                }
                match res {
                    Err(e) => {
                        warn!("Pairing failed with an external device {}", e);
                        self.list.retain(|hw| hw.id() != &id);
                    }
                    Ok(hw) => {
                        if let Some(h) = self.list.iter_mut().find(|hw1| {
                            if let HardwareWallet::Locked { id, .. } = hw1 {
                                id == hw.id()
                            } else {
                                false
                            }
                        }) {
                            *h = hw;
                            if let HardwareWallet::Supported {
                                fingerprint, alias, ..
                            } = h
                            {
                                *alias = self.aliases.get(fingerprint).cloned();
                            }
                        }
                    }
                }
                Ok(self.name_for_liana().unwrap_or_else(Task::none))
            }
        }
    }

    pub fn refresh(&self) -> iced::Subscription<HardwareWalletMessage> {
        crate::utils::subscription::run_with_id(
            // Talia: the vault's registrations are part of the name (decided
            // 2026-11-30): a device that has just registered the vault is
            // read again with it (a Ledger's token), on a new poll. And the
            // list's own epoch (decided 2026-12-01): see `epoch`.
            self.poll_id(),
            refresh(State {
                network: self.network,
                keys_aliases: self.aliases.clone(),
                wallet: self.wallet.clone(),
                connected_supported_hws: Vec::new(),
                api: None,
                datadir_path: self.datadir_path.clone(),
                ledger_asks: Arc::new(std::sync::Mutex::new(HashMap::new())),
                ledger_busy: Arc::new(std::sync::Mutex::new(HashSet::new())),
                ledger_notes: HashMap::new(),
                in_use_notes: HashSet::new(),
                ledger_opening: Arc::new(std::sync::Mutex::new(HashMap::new())),
            }),
        )
    }
}

/// Talia: what the vault's registrations are, as a short key for the
/// device poll's name.
fn registrations_key(wallet: Option<&Wallet>) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    if let Some(wallet) = wallet {
        for hw in &wallet.hardware_wallets {
            hw.fingerprint.hash(&mut hasher);
            hw.kind.hash(&mut hasher);
            hw.token.hash(&mut hasher);
        }
        // And the names the devices hold it under (decided 2026-12-01): a
        // Coldcard or a Jade that has just registered it is opened again
        // with its new name.
        for kept in &wallet.device_names {
            kept.fingerprint.hash(&mut hasher);
            kept.kind.hash(&mut hasher);
            kept.name.hash(&mut hasher);
        }
    }
    hasher.finish()
}

async fn unlock_bitbox(
    id: String,
    network: Network,
    bb: Box<PairingBitbox02<runtime::TokioRuntime>>,
    wallet: Option<Arc<Wallet>>,
) -> Result<HardwareWallet, async_hwi::Error> {
    let paired_bb = bb.wait_confirm().await?;
    let mut bitbox2 = BitBox02::from(paired_bb).with_network(network);
    let fingerprint = bitbox2.get_master_fingerprint().await?;
    let mut registered = false;
    let version = bitbox2.get_version().await.ok();
    if let Some(wallet) = &wallet {
        let desc = wallet.main_descriptor.to_string();
        bitbox2 = bitbox2.with_policy(&desc)?;
        registered = bitbox2.is_policy_registered(&desc).await?;
        if wallet.descriptor_keys().contains(&fingerprint) {
            Ok(HardwareWallet::Supported {
                id: id.clone(),
                kind: DeviceKind::BitBox02,
                fingerprint,
                device: bitbox2.into(),
                version,
                registered: Some(registered),
                alias: None,
            })
        } else {
            Ok(HardwareWallet::Unsupported {
                id: id.clone(),
                kind: DeviceKind::BitBox02,
                version,
                reason: UnsupportedReason::NotPartOfWallet(fingerprint),
            })
        }
    } else {
        Ok(HardwareWallet::Supported {
            id: id.clone(),
            kind: DeviceKind::BitBox02,
            fingerprint,
            device: bitbox2.into(),
            version,
            registered: Some(registered),
            alias: None,
        })
    }
}

struct State {
    network: Network,
    keys_aliases: HashMap<Fingerprint, String>,
    wallet: Option<Arc<Wallet>>,
    connected_supported_hws: Vec<String>,
    api: Option<ledger::HidApi>,
    datadir_path: LianaDirectory,
    /// Talia: the Ledgers on their dashboard already asked to open the
    /// Bitcoin app, and the ones whose "Open app?" is on screen now, with
    /// how they were listed (decided 2026-11-30).
    ledger_asks: Arc<std::sync::Mutex<HashMap<String, OpenAsk>>>,
    ledger_opening: Arc<std::sync::Mutex<HashMap<String, HardwareWallet>>>,
    /// Ledgers asked "get app and version" that have not answered yet, and
    /// the last thing logged of each Ledger.
    ledger_busy: Arc<std::sync::Mutex<HashSet<String>>>,
    ledger_notes: HashMap<String, String>,
    /// Talia: the devices last seen held by another program, for the log.
    in_use_notes: HashSet<String>,
}

/// Talia: what a Ledger says it is running (decided 2026-11-30), asked
/// with the one question every screen of a Ledger answers, its dashboard
/// included ("get app and version", B0 01): locked, its own dashboard or
/// another app, or a Bitcoin app. Only a Bitcoin app is then asked for its
/// fingerprint: asked of the dashboard or of the PIN screen, that question
/// left the device poll waiting, so the app never saw the Ledger unlocked.
#[derive(Debug, Clone, PartialEq, Eq)]
enum LedgerScreen {
    Locked,
    /// The dashboard ("BOLOS") or another app.
    Other(String),
    Bitcoin,
}

/// How long a Ledger has to answer "get app and version": no answer by
/// then is no answer, and the poll goes on.
const LEDGER_ANSWERS_WITHIN: std::time::Duration = std::time::Duration::from_secs(3);

/// The name in an answer to "get app and version": format 1, then the
/// name and the version, each after its length.
fn ledger_app_name(data: &[u8]) -> Option<String> {
    if data.first() != Some(&0x01) {
        return None;
    }
    let len = *data.get(1)? as usize;
    let name = data.get(2..2 + len)?;
    Some(String::from_utf8_lossy(name).to_string())
}

/// Talia: the Bitcoin app of the other network counts as another app
/// (decided 2026-11-30). "Bitcoin" signs for the main network only and
/// "Bitcoin Test" for the test networks: with the wrong one open the Ledger
/// was listed as ready and then refused the vault with a device error. Now
/// its step is to open the right app.
fn ledger_screen_of(code: u16, data: &[u8], network: Network) -> LedgerScreen {
    if code != 0x9000 {
        return LedgerScreen::Locked;
    }
    match ledger_app_name(data) {
        Some(name) if name.starts_with("Bitcoin") => {
            let test_app = name.starts_with("Bitcoin Test");
            if test_app == (network != Network::Bitcoin) {
                LedgerScreen::Bitcoin
            } else {
                LedgerScreen::Other(name)
            }
        }
        Some(name) => LedgerScreen::Other(name),
        None => LedgerScreen::Locked,
    }
}

/// Asks a Ledger what it is running, on a thread of its own so a Ledger
/// that does not answer cannot hold the poll; `busy` holds its id while the
/// question is out.
fn ledger_screen(
    api: &ledger::HidApi,
    device: &ledger::DeviceInfo,
    id: &str,
    network: Network,
    busy: Arc<std::sync::Mutex<HashSet<String>>>,
) -> Result<LedgerScreen, String> {
    let transport = ledger_transport_hidapi::TransportNativeHID::open_device(api, device)
        .map_err(|e| format!("could not open it: {e}"))?;
    if let Ok(mut busy) = busy.lock() {
        busy.insert(id.to_string());
    }
    let (sender, receiver) = std::sync::mpsc::channel();
    let thread_id = id.to_string();
    std::thread::spawn(move || {
        let command = ledger_apdu::APDUCommand {
            cla: 0xb0,
            ins: 0x01,
            p1: 0x00,
            p2: 0x00,
            data: Vec::<u8>::new(),
        };
        let answer = transport
            .exchange(&command)
            .map(|answer| (answer.retcode(), answer.data().to_vec()))
            .map_err(|e| e.to_string());
        drop(transport);
        if let Ok(mut busy) = busy.lock() {
            busy.remove(&thread_id);
        }
        let _ = sender.send(answer);
    });
    match receiver.recv_timeout(LEDGER_ANSWERS_WITHIN) {
        Ok(Ok((code, data))) => Ok(ledger_screen_of(code, &data, network)),
        Ok(Err(e)) => Err(format!("no answer: {e}")),
        Err(_) => Err(format!("no answer within {LEDGER_ANSWERS_WITHIN:?}")),
    }
}

/// Logs what the poll makes of a Ledger, once per change.
fn note_ledger(notes: &mut HashMap<String, String>, id: &str, what: String) {
    if notes.get(id) != Some(&what) {
        info!("Ledger {}: {what}", id.rsplit('-').next().unwrap_or(id));
        notes.insert(id.to_string(), what);
    }
}

/// Talia: a Ledger on its dashboard asked to open the Bitcoin app (decided
/// 2026-11-30): how many times, and whether to ask again.
#[derive(Debug, Clone, Copy)]
struct OpenAsk {
    attempts: u8,
    /// No more asking: the Ledger showed its "Open app?", the client said
    /// no, or the app is not installed.
    done: bool,
    /// Not asked again before this.
    next_at: std::time::Instant,
}

/// A Ledger right after its PIN may refuse a command for a moment: it is
/// asked again after this, a few times.
const OPEN_ASK_RETRY: std::time::Duration = std::time::Duration::from_secs(3);
const OPEN_ASK_ATTEMPTS: u8 = 5;
/// An answer that took longer than this came after the client's own: the
/// Ledger showed its "Open app?".
const OPEN_ASK_SHOWN: std::time::Duration = std::time::Duration::from_millis(1500);

/// Whether a Ledger on its dashboard is to be asked now.
fn open_ask_due(asks: &HashMap<String, OpenAsk>, id: &str) -> bool {
    asks.get(id).is_none_or(|ask| {
        !ask.done && ask.attempts < OPEN_ASK_ATTEMPTS && std::time::Instant::now() >= ask.next_at
    })
}

/// Talia: asks a Ledger on its dashboard to open the app that serves
/// `network`, as Talia for iPhone does once the PIN is in (decided
/// 2026-11-30): the Ledger shows "Open app?" and the drawing goes on to
/// that page. The Ledger answers only once the client has, so the request
/// waits on a thread of its own; while it waits the device stays listed
/// as it was. A refusal right after the PIN is asked again a few times;
/// every attempt and its answer go to the log.
fn ask_ledger_to_open_app(
    api: &ledger::HidApi,
    device: &ledger::DeviceInfo,
    network: Network,
    id: String,
    listed: HardwareWallet,
    opening: Arc<std::sync::Mutex<HashMap<String, HardwareWallet>>>,
    asks: Arc<std::sync::Mutex<HashMap<String, OpenAsk>>>,
) {
    let app = if network == Network::Bitcoin {
        "Bitcoin"
    } else {
        "Bitcoin Test"
    };
    let attempt = |done: bool| {
        if let Ok(mut asks) = asks.lock() {
            let ask = asks.entry(id.clone()).or_insert(OpenAsk {
                attempts: 0,
                done: false,
                next_at: std::time::Instant::now(),
            });
            ask.attempts += 1;
            ask.done = done;
            ask.next_at = std::time::Instant::now() + OPEN_ASK_RETRY;
        }
    };
    let transport = match ledger_transport_hidapi::TransportNativeHID::open_device(api, device) {
        Ok(transport) => transport,
        Err(e) => {
            warn!("Ledger on its dashboard: could not open it to ask for the {app} app: {e}");
            attempt(false);
            return;
        }
    };
    info!("Ledger on its dashboard: asking it to open the {app} app");
    attempt(false);
    if let Ok(mut opening) = opening.lock() {
        opening.insert(id.clone(), listed);
    }
    std::thread::spawn(move || {
        let command = ledger_apdu::APDUCommand {
            cla: 0xe0,
            ins: 0xd8,
            p1: 0x00,
            p2: 0x00,
            data: app.as_bytes().to_vec(),
        };
        let asked_at = std::time::Instant::now();
        let answer = transport.exchange(&command);
        let took = asked_at.elapsed();
        drop(transport);
        // 0x9000 opened, 0x5501 the client said no, 0x6807 no such app:
        // asked enough. A link that broke after the client answered is the
        // app opening (the Ledger starts it anew on the cable).
        let done = match &answer {
            Ok(answer) => {
                let code = answer.retcode();
                info!("Ledger open {app}: answered {code:#06x} after {took:?}");
                matches!(code, 0x9000 | 0x5501 | 0x6807) || took >= OPEN_ASK_SHOWN
            }
            Err(e) => {
                info!("Ledger open {app}: link ended after {took:?}: {e}");
                took >= OPEN_ASK_SHOWN
            }
        };
        if let Ok(mut asks) = asks.lock() {
            if let Some(ask) = asks.get_mut(&id) {
                ask.done = done;
                ask.next_at = std::time::Instant::now() + OPEN_ASK_RETRY;
            }
        }
        if let Ok(mut opening) = opening.lock() {
            opening.remove(&id);
        }
    });
}

fn refresh(mut state: State) -> impl Stream<Item = HardwareWalletMessage> {
    type Sender = iced::futures::channel::mpsc::Sender<HardwareWalletMessage>;
    iced::stream::channel(100, move |mut output: Sender| async move {
        // Talia: what this poll opened is lent to the window's list, and
        // closed when the poll stops (decided 2026-12-01): a window that is
        // no longer on screen never keeps a device from the next one.
        // Made here, in the running poll: a poll that never runs lends
        // nothing.
        let mut leases = Leases::default();
        loop {
            let api = if let Some(api) = &mut state.api {
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                if let Err(e) = api.refresh_devices() {
                    let _ = output
                        .send(HardwareWalletMessage::Error(e.to_string()))
                        .await;
                    continue;
                };
                api
            } else {
                match ledger::HidApi::new() {
                    Ok(api) => {
                        state.api = Some(api);
                        state.api.as_mut().unwrap()
                    }
                    Err(e) => {
                        let _ = output
                            .send(HardwareWalletMessage::Error(e.to_string()))
                            .await;
                        continue;
                    }
                }
            };

            let mut hws: Vec<HardwareWallet> = Vec::new();
            let mut still: Vec<String> = Vec::new();
            let mut coldcard_vaults: Vec<(Fingerprint, Vec<(String, String)>)> = Vec::new();
            let mut jade_names: Vec<(Fingerprint, Vec<String>)> = Vec::new();
            match specter::SpecterSimulator::try_connect().await {
                Ok(device) => {
                    let id = "specter-simulator".to_string();
                    if state.connected_supported_hws.contains(&id) {
                        still.push(id);
                    } else {
                        match HardwareWallet::new(id, Arc::new(device), Some(&state.keys_aliases))
                            .await
                        {
                            Ok(hw) => hws.push(hw),
                            Err(e) => {
                                debug!("{}", e);
                            }
                        }
                    }
                }
                Err(HWIError::DeviceNotFound) => {}
                Err(e) => {
                    debug!("{}", e);
                }
            }

            match specter::SerialTransport::enumerate_potential_ports().map(one_port_each) {
                Ok(ports) => {
                    for port in ports {
                        let id = format!("specter-{port}");
                        if state.connected_supported_hws.contains(&id) {
                            still.push(id);
                        } else {
                            match specter::Specter::<specter::SerialTransport>::new(port.clone()) {
                                Err(e) => {
                                    debug!("{}", e);
                                    hws.extend(in_use(&id, DeviceKind::Specter, &format!("{e:?}")));
                                }
                                Ok(device) => {
                                    if tokio::time::timeout(
                                        std::time::Duration::from_millis(500),
                                        device.fingerprint(),
                                    )
                                    .await
                                    .is_ok()
                                    {
                                        match HardwareWallet::new(
                                            id,
                                            Arc::new(device),
                                            Some(&state.keys_aliases),
                                        )
                                        .await
                                        {
                                            Ok(hw) => hws.push(hw),
                                            Err(e) => {
                                                debug!("{}", e);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                Err(e) => warn!("Error while listing specter wallets: {}", e),
            }

            match jade::SerialTransport::enumerate_potential_ports().map(one_port_each) {
                Ok(ports) => {
                    for port in ports {
                        let id = format!("jade-{port}");
                        if state.connected_supported_hws.contains(&id) {
                            still.push(id);
                        } else {
                            match jade::SerialTransport::new(port) {
                                Err(e) => {
                                    debug!("{:?}", e);
                                    hws.extend(in_use(&id, DeviceKind::Jade, &format!("{e:?}")));
                                }
                                Ok(device) => {
                                    match open_jade(
                                        id,
                                        state.network,
                                        Jade::new(device).with_network(state.network),
                                        state.wallet.as_ref().map(|w| w.as_ref()),
                                        Some(&state.keys_aliases),
                                    )
                                    .await
                                    {
                                        Ok((hw, names)) => {
                                            if let (
                                                HardwareWallet::Supported { fingerprint, .. },
                                                Some(names),
                                            ) = (&hw, names)
                                            {
                                                jade_names.push((*fingerprint, names));
                                            }
                                            hws.push(hw);
                                        }
                                        Err(e) => {
                                            warn!("{:?}", e);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                Err(e) => warn!("Error while listing jade devices: {}", e),
            }

            // Talia: the device simulators' test bench (decided 2026-12-01).
            #[cfg(feature = "device-sim")]
            if let Some(bench) = sim::DEVICES.get() {
                let (new, kept) = bench(sim::Poll {
                    network: state.network,
                    wallet: state.wallet.clone(),
                    aliases: state.keys_aliases.clone(),
                    connected: state.connected_supported_hws.clone(),
                })
                .await;
                hws.extend(new);
                still.extend(kept);
            }

            match ledger::LedgerSimulator::try_connect().await {
                Ok(device) => {
                    let id = "ledger-simulator".to_string();
                    if state.connected_supported_hws.contains(&id) {
                        still.push(id);
                    } else {
                        match handle_ledger_device(
                            id,
                            device,
                            state.wallet.as_ref().map(|w| w.as_ref()),
                            &state.keys_aliases,
                        )
                        .await
                        {
                            Ok(hw) => {
                                hws.push(hw);
                            }
                            Err(e) => {
                                warn!("{:?}", e);
                            }
                        }
                    }
                }
                Err(HWIError::DeviceNotFound) => {}
                Err(e) => {
                    debug!("{}", e);
                }
            }

            for device_info in api.device_list() {
                if async_hwi::bitbox::is_bitbox02(device_info) {
                    let nova = device_info
                        .product_string()
                        .is_some_and(|product| product.contains("Nova"));
                    let id = format!(
                        "bitbox-{:?}-{}-{}{}",
                        device_info.path(),
                        device_info.vendor_id(),
                        device_info.product_id(),
                        if nova { NOVA_MARK } else { "" }
                    );
                    if state.connected_supported_hws.contains(&id) {
                        still.push(id);
                        continue;
                    }
                    let opened = device_info.open_device(api);
                    if let Err(e) = &opened {
                        hws.extend(in_use(&id, DeviceKind::BitBox02, &e.to_string()));
                    }
                    if let Ok(device) = opened {
                        // Opening its session waits for the password on
                        // the device. An unlocked BitBox answers at once;
                        // only one that does not is said to be there and
                        // locked, so a device that is already started
                        // never flashes its password page (decided
                        // 2026-11-30).
                        let connect = PairingBitbox02::connect(
                            device,
                            Some(Box::new(settings::global::PersistedBitboxNoiseConfig::new(
                                &state.datadir_path,
                            ))),
                        );
                        tokio::pin!(connect);
                        let connected =
                            match tokio::time::timeout(BITBOX_ANSWERS_WITHIN, &mut connect).await {
                                Ok(connected) => connected,
                                Err(_) => {
                                    let _ = output
                                        .send(HardwareWalletMessage::Seen(
                                            HardwareWallet::Unsupported {
                                                id: id.clone(),
                                                kind: DeviceKind::BitBox02,
                                                version: None,
                                                reason: UnsupportedReason::DeviceLocked,
                                            },
                                        ))
                                        .await;
                                    connect.await
                                }
                            };
                        if let Ok(device) = connected {
                            hws.push(HardwareWallet::Locked {
                                id,
                                kind: DeviceKind::BitBox02,
                                pairing_code: device.pairing_code().map(|s| s.replace('\n', " ")),
                                device: Arc::new(Mutex::new(Some(LockedDevice::BitBox02(
                                    Box::new(device),
                                )))),
                            });
                        }
                    }
                }
                if device_info.vendor_id() == coldcard::api::COINKITE_VID
                    && device_info.product_id() == coldcard::api::CKCC_PID
                {
                    let base = format!(
                        "coldcard-{:?}-{}-{}",
                        device_info.path(),
                        device_info.vendor_id(),
                        device_info.product_id()
                    );
                    // Its id ends with its model once it is opened.
                    if let Some(known) = state
                        .connected_supported_hws
                        .iter()
                        .find(|id| is_coldcard_id(id, &base))
                    {
                        still.push(known.clone());
                        continue;
                    }
                    if let Some(sn) = device_info.serial_number() {
                        let opened =
                            coldcard::api::Coldcard::open(AsRefWrap { inner: api }, sn, None);
                        // Talia: a Coldcard that cannot be opened says so in
                        // the log, and another program holding it is a row
                        // of its own (decided 2026-12-01).
                        if let Err(e) = &opened {
                            debug!("Coldcard could not be opened: {e}");
                            hws.extend(in_use(&base, DeviceKind::Coldcard, &e.to_string()));
                        }
                        if let Ok((mut cc, _)) = opened {
                            // Talia: the vaults this Coldcard holds, read from
                            // the Coldcard itself (decided 2026-12-01): the one
                            // matching this vault's descriptor gives the name
                            // it is asked with, and a vault is registered on it
                            // under a name none of them has.
                            // Talia: when the list cannot be read, the names
                            // this vault may be held under are read alone
                            // (decided 2026-12-01).
                            let stored =
                                match (coldcard_vaults_of(&mut cc), state.wallet.as_deref()) {
                                    (None, Some(wallet)) => {
                                        coldcard_named_vaults(&coldcard_names_of(wallet), |name| {
                                            coldcard_vault_named(&mut cc, name)
                                        })
                                    }
                                    (stored, _) => stored,
                                };
                            if let (Some(wallet), Some(stored)) = (state.wallet.as_deref(), &stored)
                            {
                                info!(
                                    "Coldcard holds {} vaults, this one as {:?}",
                                    stored.len(),
                                    held_name(stored.iter().cloned(), &wallet.main_descriptor)
                                );
                            }
                            // Talia: which Coldcard it is, from the last line
                            // of its version: "q1", "mk4", "mk5" (decided
                            // 2026-12-01).
                            let label = cc.version().ok().and_then(|version| {
                                version.lines().last().map(|l| l.trim().to_lowercase())
                            });
                            let id = coldcard_id(&base, label.as_deref());
                            let cc = coldcard::Coldcard::from(cc);
                            match (cc.get_master_fingerprint().await, cc.get_version().await) {
                                (Ok(fingerprint), Ok(version)) => {
                                    if let Some(stored) = &stored {
                                        coldcard_vaults.push((fingerprint, stored.clone()));
                                    }
                                    let device: Arc<dyn HWI + Send + Sync> = if let Some(wallet) =
                                        &state.wallet
                                    {
                                        let name =
                                            coldcard_name(wallet, fingerprint, stored.as_deref());
                                        info!("Coldcard {fingerprint}: asked as {name:?}");
                                        cc.with_wallet_name(name).into()
                                    } else {
                                        cc.into()
                                    };
                                    if version
                                        >= (Version {
                                            major: 6,
                                            minor: 2,
                                            patch: 1,
                                            prerelease: None,
                                        })
                                    {
                                        hws.push(HardwareWallet::Supported {
                                            id,
                                            device,
                                            kind: DeviceKind::Coldcard,
                                            fingerprint,
                                            version: Some(version),
                                            registered: None,
                                            alias: state.keys_aliases.get(&fingerprint).cloned(),
                                        });
                                    } else {
                                        hws.push(HardwareWallet::Unsupported {
                                            id,
                                            kind: DeviceKind::Coldcard,
                                            version: Some(version),
                                            reason: UnsupportedReason::Version {
                                                minimal_supported_version: "Edge firmware v6.2.1"
                                                    .to_string(),
                                            },
                                        });
                                    }
                                }
                                _ => tracing::error!("Failed to connect to coldcard"),
                            }
                        }
                    }
                }
            }
            let mut on_dashboard: HashSet<String> = HashSet::new();
            for detected in ledger::Ledger::<ledger::TransportHID>::enumerate(api) {
                let id = format!(
                    "ledger-{:?}-{}-{}",
                    detected.path(),
                    detected.vendor_id(),
                    detected.product_id()
                );
                if state.connected_supported_hws.contains(&id) {
                    still.push(id);
                    continue;
                }
                // Its "Open app?" is on screen: listed as it was.
                let waiting = state
                    .ledger_opening
                    .lock()
                    .ok()
                    .and_then(|opening| opening.get(&id).cloned());
                if let Some(listed) = waiting {
                    on_dashboard.insert(id);
                    hws.push(listed);
                    continue;
                }
                // Still answering the last question: left alone.
                if state
                    .ledger_busy
                    .lock()
                    .is_ok_and(|busy| busy.contains(&id))
                {
                    continue;
                }
                // Talia: what the Ledger is running, first (decided
                // 2026-11-30): locked and its dashboard are told apart here,
                // and only a Bitcoin app is asked more.
                let unsupported = |reason| HardwareWallet::Unsupported {
                    id: id.clone(),
                    kind: DeviceKind::Ledger,
                    version: None,
                    reason,
                };
                match ledger_screen(api, detected, &id, state.network, state.ledger_busy.clone()) {
                    Ok(LedgerScreen::Bitcoin) => {
                        note_ledger(&mut state.ledger_notes, &id, "Bitcoin app open".into());
                    }
                    Ok(LedgerScreen::Locked) => {
                        note_ledger(&mut state.ledger_notes, &id, "locked".into());
                        hws.push(unsupported(UnsupportedReason::DeviceLocked));
                        continue;
                    }
                    Ok(LedgerScreen::Other(name)) => {
                        note_ledger(
                            &mut state.ledger_notes,
                            &id,
                            format!("unlocked, showing {name}"),
                        );
                        on_dashboard.insert(id.clone());
                        let hw = unsupported(UnsupportedReason::AppIsNotOpen);
                        let due = state
                            .ledger_asks
                            .lock()
                            .is_ok_and(|asks| open_ask_due(&asks, &id));
                        if due {
                            ask_ledger_to_open_app(
                                api,
                                detected,
                                state.network,
                                id.clone(),
                                hw.clone(),
                                state.ledger_opening.clone(),
                                state.ledger_asks.clone(),
                            );
                        }
                        hws.push(hw);
                        continue;
                    }
                    Err(e) => {
                        hws.extend(in_use(&id, DeviceKind::Ledger, &e));
                        note_ledger(&mut state.ledger_notes, &id, e);
                        continue;
                    }
                }

                match ledger::Ledger::<ledger::TransportHID>::connect(api, detected) {
                    Ok(device) => match handle_ledger_device(
                        id.clone(),
                        device,
                        state.wallet.as_ref().map(|w| w.as_ref()),
                        &state.keys_aliases,
                    )
                    .await
                    {
                        Ok(hw) => {
                            // On its dashboard: asked once to open the app.
                            if matches!(
                                hw,
                                HardwareWallet::Unsupported {
                                    reason: UnsupportedReason::AppIsNotOpen,
                                    ..
                                }
                            ) {
                                on_dashboard.insert(id.clone());
                                let due = state
                                    .ledger_asks
                                    .lock()
                                    .is_ok_and(|asks| open_ask_due(&asks, &id));
                                if due {
                                    ask_ledger_to_open_app(
                                        api,
                                        detected,
                                        state.network,
                                        id,
                                        hw.clone(),
                                        state.ledger_opening.clone(),
                                        state.ledger_asks.clone(),
                                    );
                                }
                            }
                            hws.push(hw);
                        }
                        Err(e) => {
                            warn!("{:?}", e);
                        }
                    },
                    Err(HWIError::DeviceNotFound) => {}
                    Err(e) => {
                        debug!("{}", e);
                        hws.extend(in_use(&id, DeviceKind::Ledger, &e.to_string()));
                    }
                }
            }

            // A Ledger that left its dashboard (its app open, or unplugged)
            // is asked again the next time it is there.
            if let Ok(mut asks) = state.ledger_asks.lock() {
                asks.retain(|id, _| on_dashboard.contains(id));
            }

            if let Some(wallet) = &state.wallet {
                let wallet_keys = wallet.descriptor_keys();
                for hw in &mut hws {
                    if let HardwareWallet::Supported {
                        fingerprint,
                        id,
                        kind,
                        version,
                        ..
                    } = &hw
                    {
                        if !wallet_keys.contains(fingerprint) {
                            *hw = HardwareWallet::Unsupported {
                                id: id.clone(),
                                kind: *kind,
                                version: version.clone(),
                                reason: UnsupportedReason::NotPartOfWallet(*fingerprint),
                            };
                        }
                    }
                }
            }

            leases.lend(&mut hws);
            note_in_use(&mut state.in_use_notes, &hws);
            state.connected_supported_hws = still
                .iter()
                .chain(hws.iter().filter_map(|hw| match hw {
                    HardwareWallet::Locked { id, .. } => Some(id),
                    HardwareWallet::Supported { id, .. } => Some(id),
                    HardwareWallet::Unsupported { .. } => None,
                }))
                .cloned()
                .collect();
            let _ = output
                .send(HardwareWalletMessage::List(ConnectedList {
                    new: hws,
                    still,
                    coldcard_vaults: std::mem::take(&mut coldcard_vaults),
                    jade_names: std::mem::take(&mut jade_names),
                }))
                .await;
        }
    })
}

async fn handle_ledger_device<'a, T: async_hwi::ledger::Transport + Sync + Send + 'static>(
    id: String,
    mut device: ledger::Ledger<T>,
    wallet: Option<&'a Wallet>,
    keys_aliases: &'a HashMap<Fingerprint, String>,
) -> Result<HardwareWallet, HWIError> {
    match (
        device.get_master_fingerprint().await,
        device.get_version().await,
    ) {
        (Ok(fingerprint), Ok(version)) => {
            if ledger_version_supported(&version) {
                let mut registered = false;
                if let Some(w) = &wallet {
                    if let Some(cfg) = w
                        .hardware_wallets
                        .iter()
                        .find(|cfg| cfg.fingerprint == fingerprint)
                    {
                        // Talia: with the name this Ledger registered
                        // the vault under, which its token holds (decided
                        // 2026-12-01).
                        let name = w.name_on(&cfg.kind, fingerprint);
                        device = device
                            .with_wallet(&name, &w.main_descriptor.to_string(), Some(cfg.token()))
                            .expect("Configuration must be correct");
                        registered = true;
                    }
                }
                Ok(HardwareWallet::Supported {
                    id,
                    kind: device.device_kind(),
                    fingerprint,
                    device: Arc::new(device),
                    version: Some(version),
                    registered: Some(registered),
                    alias: keys_aliases.get(&fingerprint).cloned(),
                })
            } else {
                Ok(HardwareWallet::Unsupported {
                    id,
                    kind: device.device_kind(),
                    version: Some(version),
                    reason: UnsupportedReason::Version {
                        minimal_supported_version: "2.1.0".to_string(),
                    },
                })
            }
        }
        // Talia: the Ledger itself answers the version (its own name and
        // version when no app is open) and only the Bitcoin app answers the
        // fingerprint. Unlocked with another app or none: the app is not
        // open. Answering neither: it is locked (decided 2026-11-30).
        (Err(_), Ok(_)) => Ok(HardwareWallet::Unsupported {
            id,
            kind: device.device_kind(),
            version: None,
            reason: UnsupportedReason::AppIsNotOpen,
        }),
        (_, _) => Ok(HardwareWallet::Unsupported {
            id,
            kind: device.device_kind(),
            version: None,
            reason: UnsupportedReason::DeviceLocked,
        }),
    }
}

/// Talia: how a Jade is reached (decided 2026-12-01): on its cable, kept
/// to be unlocked while it is locked; the device simulators' test bench
/// reaches its Jade by its own link.
pub trait JadeLink: jade::Transport + Sync + Send + Sized + 'static {
    fn locked(jade: Jade<Self>) -> Option<LockedDevice>;
}

impl JadeLink for jade::SerialTransport {
    fn locked(jade: Jade<Self>) -> Option<LockedDevice> {
        Some(LockedDevice::Jade(jade))
    }
}

/// A Jade opened, and the names of the vaults it holds once it is ready
/// and said them (decided 2026-12-01).
async fn open_jade<T: JadeLink>(
    id: String,
    network: Network,
    device: Jade<T>,
    wallet: Option<&Wallet>,
    keys_aliases: Option<&HashMap<Fingerprint, String>>,
) -> Result<(HardwareWallet, Option<Vec<String>>), HWIError> {
    let info = device.get_info().await?;
    let version = async_hwi::parse_version(&info.jade_version).ok();
    // Jade may not be setup for the current network
    if (network == Network::Bitcoin
        && info.jade_networks != jade::api::JadeNetworks::Main
        && info.jade_networks != jade::api::JadeNetworks::All)
        || (network != Network::Bitcoin && info.jade_networks == jade::api::JadeNetworks::Main)
    {
        Ok((
            HardwareWallet::Unsupported {
                id,
                kind: device.device_kind(),
                version,
                reason: UnsupportedReason::WrongNetwork,
            },
            None,
        ))
    } else {
        match info.jade_state {
            jade::api::JadeState::Locked
            | jade::api::JadeState::Temp
            | jade::api::JadeState::Uninit
            | jade::api::JadeState::Unsaved => Ok((
                HardwareWallet::Locked {
                    id,
                    kind: DeviceKind::Jade,
                    pairing_code: None,
                    device: Arc::new(Mutex::new(T::locked(device))),
                },
                None,
            )),
            jade::api::JadeState::Ready => {
                let kind = device.device_kind();
                let version = device.get_version().await.ok();
                let fingerprint = match device.get_master_fingerprint().await {
                    Err(HWIError::NetworkMismatch) => {
                        return Ok((
                            HardwareWallet::Unsupported {
                                id: id.clone(),
                                kind,
                                version,
                                reason: UnsupportedReason::WrongNetwork,
                            },
                            None,
                        ));
                    }
                    Err(e) => {
                        return Err(e);
                    }
                    Ok(fingerprint) => fingerprint,
                };
                let alias = keys_aliases.and_then(|aliases| aliases.get(&fingerprint).cloned());
                // Talia: the names of the vaults it holds, nothing when it
                // cannot say (decided 2026-12-01): a vault is registered on
                // it under a name none of them has.
                let names = device
                    .get_registered_descriptors()
                    .await
                    .ok()
                    .map(|held| held.into_keys().collect::<Vec<_>>());
                let hw = if let Some(wallet) = &wallet {
                    if wallet.descriptor_keys().contains(&fingerprint) {
                        let desc = wallet.main_descriptor.to_string();
                        // Talia: the name this Jade holds the vault
                        // under, where it was kept (decided 2026-12-01).
                        let name = wallet.name_on(&kind.to_string(), fingerprint);
                        let device = device.with_wallet(name.clone());
                        let registered = device.is_wallet_registered(&name, &desc).await?;
                        HardwareWallet::Supported {
                            id: id.clone(),
                            kind,
                            fingerprint,
                            device: Arc::new(device),
                            version,
                            registered: Some(registered),
                            alias,
                        }
                    } else {
                        HardwareWallet::Unsupported {
                            id: id.clone(),
                            kind,
                            version,
                            reason: UnsupportedReason::NotPartOfWallet(fingerprint),
                        }
                    }
                } else {
                    HardwareWallet::Supported {
                        id: id.clone(),
                        kind,
                        fingerprint,
                        device: Arc::new(device),
                        version,
                        registered: Some(false),
                        alias,
                    }
                };
                Ok((hw, names))
            }
        }
    }
}

/// Talia: the device simulators' test bench only, never in a release
/// (decided 2026-12-01). The bench adds its devices to the app's own device
/// poll, and reads its Jade with the app's own code.
#[cfg(feature = "device-sim")]
pub mod sim {
    use super::*;

    /// What the poll knows when it asks the bench.
    pub struct Poll {
        pub network: Network,
        pub wallet: Option<Arc<Wallet>>,
        pub aliases: HashMap<Fingerprint, String>,
        /// The ids of the devices the poll already holds.
        pub connected: Vec<String>,
    }

    /// The bench's devices new to the poll, and the ids still there.
    pub type Answer = (Vec<HardwareWallet>, Vec<String>);
    pub type Bench =
        Box<dyn Fn(Poll) -> iced::futures::future::BoxFuture<'static, Answer> + Send + Sync>;
    pub static DEVICES: std::sync::OnceLock<Bench> = std::sync::OnceLock::new();

    /// A Jade on the bench's link, read as the poll reads one on its cable.
    pub async fn jade<T: JadeLink>(
        id: String,
        network: Network,
        device: Jade<T>,
        wallet: Option<&Wallet>,
        aliases: Option<&HashMap<Fingerprint, String>>,
    ) -> Result<HardwareWallet, HWIError> {
        open_jade(id, network, device, wallet, aliases)
            .await
            .map(|(hw, _)| hw)
    }
}

struct AsRefWrap<'a, T> {
    inner: &'a T,
}

impl<T> AsRef<T> for AsRefWrap<'_, T> {
    fn as_ref(&self) -> &T {
        self.inner
    }
}

fn ledger_version_supported(version: &Version) -> bool {
    if version.major >= 2 {
        if version.major == 2 {
            version.minor >= 1
        } else {
            true
        }
    } else {
        false
    }
}

/// Talia: what a signing device's error means for the client, in plain
/// words (decided 2026-11-30). Every error used to read "Signing device
/// error", with the device library's own words behind "Learn more"; a
/// refusal on the device now says so, and an unplugged device asks to be
/// plugged in again. The device library words some errors only as text (a
/// Ledger's link, a BitBox's), which is read here; the rest keep the general
/// sentence.
pub fn error_message(error: &HWIError) -> String {
    match error {
        HWIError::UserRefused => crate::t!("hw-error-refused"),
        HWIError::DeviceDisconnected | HWIError::DeviceNotFound => {
            crate::t!("hw-error-disconnected")
        }
        HWIError::NetworkMismatch => crate::t!("hw-error-wrong-network"),
        HWIError::UnsupportedVersion => crate::t!("hw-error-update"),
        HWIError::UnimplementedMethod => crate::t!("hw-error-not-available"),
        HWIError::DeviceDidNotSign => crate::t!("hw-error-did-not-sign"),
        HWIError::Device(_) if holds_no_vault(error) => crate::t!("hw-error-vault-not-on-device"),
        HWIError::Device(_) if is_busy(error) => crate::t!("hw-error-busy"),
        HWIError::Device(said) if held_by_another(said) => crate::t!("hw-error-in-use"),
        HWIError::Device(said) => {
            let said = said.to_lowercase();
            if said.contains("pairing code rejected") {
                crate::t!("hw-error-refused")
            } else if said.starts_with("transport(")
                || said.starts_with("hid error")
                || said.starts_with("communication error")
            {
                crate::t!("hw-error-disconnected")
            } else if said.starts_with("firmware version") {
                crate::t!("hw-error-update")
            } else if said.contains("descriptor name") {
                // Talia: a Jade refuses a vault name it cannot take
                // ("Missing or invalid descriptor name parameter", -32602),
                // which Talia now fits to it (decided 2026-12-01).
                crate::t!("hw-error-vault-name")
            } else if said.contains("wrong chain") {
                // Talia: a Coldcard set to another network than the vault
                // (decided 2026-12-01).
                crate::t!("hw-error-wrong-network")
            } else {
                crate::t!("hw-error-other")
            }
        }
        _ => crate::t!("hw-error-other"),
    }
}

/// Talia: a Coldcard answers the vault it is sent at once, before the client
/// has confirmed it on the device (decided 2026-12-01). Until then it says it
/// is busy (a transaction) or does not hold the vault (an address), so the
/// signature or address asked right after is asked again every
/// `CONFIRM_RETRY`, for at most `CONFIRM_WAIT`.
pub const CONFIRM_RETRY: std::time::Duration = std::time::Duration::from_secs(2);
pub const CONFIRM_WAIT: std::time::Duration = std::time::Duration::from_secs(120);

/// Whether a device of this kind answers the vault it is sent before the
/// client confirms it.
pub fn confirms_later(kind: &DeviceKind) -> bool {
    matches!(kind, DeviceKind::Coldcard)
}

/// Talia: a Coldcard that was just sent the vault, while the client
/// confirms it on the device (decided 2026-12-01).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Confirming {
    pub fingerprint: Fingerprint,
    since: tokio::time::Instant,
    /// It said it was busy: its question was on screen.
    asked: bool,
}

/// What a device's answer means while it confirms the vault.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Confirm {
    /// Still on its question: asked again after `CONFIRM_RETRY`.
    Wait,
    /// Its question is gone and it holds no vault: refused, or refused as a
    /// duplicate, on the device.
    NotSaved,
    /// `CONFIRM_WAIT` is over.
    Expired,
    /// Another answer: it stands as it is.
    Other,
}

impl Confirming {
    pub fn new(fingerprint: Fingerprint) -> Self {
        Self {
            fingerprint,
            since: tokio::time::Instant::now(),
            asked: false,
        }
    }

    pub fn expired(&self) -> bool {
        self.since.elapsed() >= CONFIRM_WAIT
    }

    pub fn answer(&mut self, error: &HWIError) -> Confirm {
        if self.expired() {
            Confirm::Expired
        } else if is_busy(error) {
            self.asked = true;
            Confirm::Wait
        } else if holds_no_vault(error) {
            if self.asked {
                Confirm::NotSaved
            } else {
                Confirm::Wait
            }
        } else {
            Confirm::Other
        }
    }
}

/// Talia: a device's answer to a signature says it does not hold this vault
/// (decided 2026-12-01): a Coldcard's "Miniscript wallet not found", or a
/// Ledger asked without the vault's registration, which the device library
/// answers with "Unimplemented method", or with one it refuses.
pub fn needs_the_vault(kind: &DeviceKind, error: &HWIError) -> bool {
    holds_no_vault(error)
        || (matches!(kind, DeviceKind::Ledger)
            && (matches!(error, HWIError::UnimplementedMethod) || refuses_registration(error)))
}

/// Talia: a Ledger refuses the registration Talia kept for the vault
/// (decided 2026-12-01): it was made for another name or form of the vault.
/// The Bitcoin app answers a registration that does not match the vault it
/// is asked about with the status SignatureFail (0xB008), which the device
/// library passes on in its own words: "Device { command: 4, status:
/// SignatureFail }".
fn refuses_registration(error: &HWIError) -> bool {
    matches!(error, HWIError::Device(said) if said.contains("status: SignatureFail"))
}

/// Talia: the device says it does not hold this vault (decided 2026-12-01).
/// A Coldcard tells only when it is asked to sign or show an address
/// ("Miniscript wallet not found"): Liana never asks it beforehand.
pub fn holds_no_vault(error: &HWIError) -> bool {
    match error {
        HWIError::Device(said) => {
            let said = said.to_lowercase();
            said.contains("wallet not found") || said.contains("not registered")
        }
        _ => false,
    }
}

/// Talia: one port for each serial device (decided 2026-12-20). macOS lists
/// every serial device under two names, `/dev/cu.<name>` and
/// `/dev/tty.<name>`. The first opens the device; the second then answers
/// "busy", which read as a second device that another program holds. The
/// `tty.` twin of a listed `cu.` port is left out.
pub fn one_port_each(ports: Vec<String>) -> Vec<String> {
    let twins: HashSet<String> = ports
        .iter()
        .filter_map(|port| port.strip_prefix("/dev/cu."))
        .map(|name| format!("/dev/tty.{name}"))
        .collect();
    ports
        .into_iter()
        .filter(|port| !twins.contains(port))
        .collect()
}

/// Talia: whether a device could not be opened because another program
/// holds it (decided 2026-12-01), by what the system said: macOS refuses a
/// second program with "exclusive access" (kIOReturnExclusiveAccess,
/// 0xE00002C5), Linux and a serial port with "busy".
pub fn held_by_another(said: &str) -> bool {
    let said = said.to_lowercase();
    said.contains("exclusive access")
        || said.contains("e00002c5")
        || said.contains("already open")
        || said.contains("resource busy")
}

/// Talia: a device this app opened, lent to a window's list for as long as
/// the poll that opened it runs (decided 2026-12-01). When the poll stops
/// (its window closed, or no longer on screen) the device is closed, so the
/// next window's poll opens it; a call under way keeps it until it ends.
#[derive(Debug)]
pub struct Leased {
    kind: DeviceKind,
    device: Mutex<Option<Arc<dyn HWI + Send + Sync>>>,
}

impl Leased {
    fn get(&self) -> Result<Arc<dyn HWI + Send + Sync>, HWIError> {
        self.device
            .lock()
            .ok()
            .and_then(|device| device.clone())
            .ok_or(HWIError::DeviceDisconnected)
    }

    fn release(&self) {
        if let Ok(mut device) = self.device.lock() {
            device.take();
        }
    }
}

#[async_trait::async_trait]
impl HWI for Leased {
    fn device_kind(&self) -> DeviceKind {
        self.kind
    }
    async fn get_version(&self) -> Result<Version, HWIError> {
        self.get()?.get_version().await
    }
    async fn get_master_fingerprint(&self) -> Result<Fingerprint, HWIError> {
        self.get()?.get_master_fingerprint().await
    }
    async fn get_extended_pubkey(
        &self,
        path: &liana::miniscript::bitcoin::bip32::DerivationPath,
    ) -> Result<liana::miniscript::bitcoin::bip32::Xpub, HWIError> {
        self.get()?.get_extended_pubkey(path).await
    }
    fn display(&self, display: bool) {
        if let Ok(device) = self.get() {
            device.display(display)
        }
    }
    async fn register_wallet(
        &self,
        name: &str,
        policy: &str,
    ) -> Result<Option<[u8; 32]>, HWIError> {
        self.get()?.register_wallet(name, policy).await
    }
    async fn is_wallet_registered(&self, name: &str, policy: &str) -> Result<bool, HWIError> {
        self.get()?.is_wallet_registered(name, policy).await
    }
    async fn display_address(&self, script: &async_hwi::AddressScript) -> Result<(), HWIError> {
        self.get()?.display_address(script).await
    }
    async fn sign_tx(
        &self,
        tx: &mut liana::miniscript::bitcoin::psbt::Psbt,
    ) -> Result<(), HWIError> {
        self.get()?.sign_tx(tx).await
    }
}

/// What one poll lent: closed when the poll stops.
#[derive(Default)]
struct Leases {
    devices: Vec<std::sync::Weak<Leased>>,
    locked: Vec<std::sync::Weak<Mutex<Option<LockedDevice>>>>,
}

impl Leases {
    /// Lends the devices just opened: each in the list is a lease of it.
    fn lend(&mut self, hws: &mut [HardwareWallet]) {
        for hw in hws {
            match hw {
                HardwareWallet::Supported { id, device, .. } => {
                    let leased = Arc::new(Leased {
                        kind: device.device_kind(),
                        device: Mutex::new(Some(device.clone())),
                    });
                    hold(id, device);
                    self.devices.push(Arc::downgrade(&leased));
                    *device = leased;
                }
                HardwareWallet::Locked { device, .. } => {
                    self.locked.push(Arc::downgrade(device));
                }
                HardwareWallet::Unsupported { .. } => {}
            }
        }
    }
}

impl Drop for Leases {
    fn drop(&mut self) {
        for leased in self.devices.iter().filter_map(std::sync::Weak::upgrade) {
            leased.release();
        }
        for locked in self.locked.iter().filter_map(std::sync::Weak::upgrade) {
            if let Ok(mut device) = locked.lock() {
                device.take();
            }
        }
    }
}

/// Talia: the devices this app has open, by id, while they are (decided
/// 2026-12-01): a device that will not open because Talia itself still
/// holds it is never said to be in use by another program.
fn opened_here() -> &'static Mutex<HashMap<String, std::sync::Weak<dyn HWI + Send + Sync>>> {
    static OPEN: std::sync::OnceLock<
        Mutex<HashMap<String, std::sync::Weak<dyn HWI + Send + Sync>>>,
    > = std::sync::OnceLock::new();
    OPEN.get_or_init(|| Mutex::new(HashMap::new()))
}

fn hold(id: &str, device: &Arc<dyn HWI + Send + Sync>) {
    if let Ok(mut open) = opened_here().lock() {
        open.retain(|_, device| device.strong_count() > 0);
        open.insert(id.to_string(), Arc::downgrade(device));
    }
}

/// Whether Talia itself still has the device `id` open (a Coldcard by the
/// id it is listed with before its model is read).
fn held_here(id: &str) -> bool {
    opened_here().lock().is_ok_and(|open| {
        open.iter().any(|(held, device)| {
            device.strong_count() > 0 && (held == id || is_coldcard_id(held, id))
        })
    })
}

/// Talia: the row of a device another program holds, from the error its
/// opening gave (decided 2026-12-01). Nothing for any other error, and
/// nothing while Talia itself still holds it.
pub fn in_use(id: &str, kind: DeviceKind, said: &str) -> Option<HardwareWallet> {
    if !held_by_another(said) {
        return None;
    }
    if held_here(id) {
        debug!("{kind} {id}: still open in Talia");
        return None;
    }
    Some(HardwareWallet::Unsupported {
        id: id.to_string(),
        kind,
        version: None,
        reason: UnsupportedReason::InUse,
    })
}

/// Logs the devices another program holds, once each time it starts or
/// stops.
fn note_in_use(notes: &mut HashSet<String>, hws: &[HardwareWallet]) {
    let now: HashSet<String> = hws
        .iter()
        .filter_map(|hw| match hw {
            HardwareWallet::Unsupported {
                id,
                reason: UnsupportedReason::InUse,
                ..
            } => Some(id.clone()),
            _ => None,
        })
        .collect();
    for id in now.difference(notes) {
        info!("Devices: {id} is in use by another program");
    }
    for id in notes.difference(&now) {
        info!("Devices: {id} is no longer held by another program");
    }
    *notes = now;
}

/// Talia: the device is answering something else on its screen (decided
/// 2026-12-01). A Coldcard refuses a transaction with "busy" while it asks
/// the client to confirm the vault it was just sent.
pub fn is_busy(error: &HWIError) -> bool {
    // The device library's "UnexpectedResponse(Busy)", not a port another
    // program holds ("Resource busy").
    matches!(error, HWIError::Device(said)
        if said.to_lowercase().contains("response(busy)") || said.eq_ignore_ascii_case("busy"))
}

/// Talia: the name to ask a Coldcard with about the vault (decided
/// 2026-12-01), found by descriptor among the vaults it holds: the one it
/// holds this vault under, else the name it would register the vault under,
/// which none of its vaults has. A name kept for the vault is never taken on
/// its own: the Coldcard may hold another vault under it, and would sign or
/// show addresses for that vault. Only a Coldcard that cannot list its
/// vaults is asked with the kept name.
pub fn coldcard_name(
    wallet: &Wallet,
    fingerprint: Fingerprint,
    stored: Option<&[(String, String)]>,
) -> String {
    match stored {
        Some(stored) => coldcard_vault_name(wallet, wallet.remote_backend_auth.is_some(), stored),
        None => wallet.name_on(&DeviceKind::Coldcard.to_string(), fingerprint),
    }
}

/// Talia: the name a Coldcard holding `stored` has this vault under, or
/// would register it under (decided 2026-12-01): the vault's own name made
/// unique among the names its other vaults have.
pub fn coldcard_vault_name(wallet: &Wallet, remote: bool, stored: &[(String, String)]) -> String {
    held_name(stored.iter().cloned(), &wallet.main_descriptor).unwrap_or_else(|| {
        let taken: Vec<String> = stored.iter().map(|(name, _)| name.clone()).collect();
        crate::app::wallet::unique_device_name(
            &DeviceKind::Coldcard.to_string(),
            &wallet.registration_name_for(remote),
            &taken,
        )
    })
}

/// Talia: which of the vaults a Coldcard holds, by name and descriptor, is
/// this one (decided 2026-12-01). A Coldcard refuses the same vault under a
/// second name ("Duplicate wallet") on its screen alone, so a vault it holds
/// under a name Talia did not keep (Liana's "Liana-…", or one typed on the
/// device) is asked for by that name rather than registered again.
pub fn held_name(
    stored: impl IntoIterator<Item = (String, String)>,
    descriptor: &liana::descriptors::LianaDescriptor,
) -> Option<String> {
    stored
        .into_iter()
        .find(|(_, theirs)| same_descriptor(descriptor, theirs))
        .map(|(name, _)| name)
}

/// Whether a descriptor as a device writes it back is ours: the same text
/// once the checksum is dropped and hardened steps are spelled alike, or
/// the same descriptor once read. A Coldcard answers `{"name", "desc"}`.
pub fn same_descriptor(ours: &liana::descriptors::LianaDescriptor, theirs: &str) -> bool {
    use std::str::FromStr;
    let theirs = serde_json::from_str::<serde_json::Value>(theirs)
        .ok()
        .and_then(|json| json.get("desc")?.as_str().map(str::to_string))
        .unwrap_or_else(|| theirs.to_string());
    let plain = |desc: &str| -> String {
        desc.split('#')
            .next()
            .unwrap_or_default()
            .replace('\'', "h")
            .split_whitespace()
            .collect()
    };
    let ours_text = plain(&ours.to_string());
    if ours_text == plain(&theirs) {
        return true;
    }
    liana::miniscript::Descriptor::<liana::miniscript::DescriptorPublicKey>::from_str(
        theirs.split('#').next().unwrap_or_default().trim(),
    )
    .is_ok_and(|read| plain(&read.to_string()) == ours_text)
}

/// Asks a Coldcard just opened which vaults it holds, by name and
/// descriptor. Nothing when it cannot say (older firmware).
fn coldcard_vaults_of(cc: &mut coldcard::api::Coldcard) -> Option<Vec<(String, String)>> {
    // The device library reads the list by hand and would panic on a reply
    // shorter than "[]": the poll goes on without the names then.
    let names = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| cc.miniscript_list()))
        .ok()?
        .ok()?;
    let stored = names.into_iter().filter_map(|name| {
        let descriptor_name = coldcard::api::protocol::DescriptorName::new(&name).ok()?;
        let desc = cc.miniscript_get(descriptor_name).ok()??;
        Some((name, desc))
    });
    // Collected first: the closure above borrows the Coldcard.
    Some(stored.collect())
}

/// Talia: the names this vault may be held under on a Coldcard (decided
/// 2026-12-01): the names kept for it, the name it is asked with when none
/// is kept, and the name it would be registered under.
pub fn coldcard_names_of(wallet: &Wallet) -> Vec<String> {
    let kind = DeviceKind::Coldcard.to_string();
    let mut names: Vec<String> = wallet
        .device_names
        .iter()
        .filter(|kept| kept.kind == kind)
        .map(|kept| kept.name.clone())
        .collect();
    names.push(crate::app::wallet::fit_device_name(&kind, &wallet.name));
    names.push(crate::app::wallet::fit_device_name(
        &kind,
        &wallet.registration_name_for(wallet.remote_backend_auth.is_some()),
    ));
    let mut seen = HashSet::new();
    names.retain(|name| seen.insert(name.clone()));
    names
}

/// Talia: what stands for a Coldcard's list of vaults when the list cannot
/// be read (decided 2026-12-01): each of `names` read alone, `get` giving
/// the vault held under a name (`Some(None)` for none, `None` when it
/// cannot say). A kept name the Coldcard holds another vault under is then
/// never asked for this one. `None` when even that cannot be read.
pub fn coldcard_named_vaults(
    names: &[String],
    mut get: impl FnMut(&str) -> Option<Option<String>>,
) -> Option<Vec<(String, String)>> {
    let mut found = Vec::new();
    for name in names {
        if let Some(descriptor) = get(name)? {
            found.push((name.clone(), descriptor));
        }
    }
    Some(found)
}

/// The vault a Coldcard just opened holds under `name`, as
/// [`coldcard_named_vaults`] takes it.
fn coldcard_vault_named(cc: &mut coldcard::api::Coldcard, name: &str) -> Option<Option<String>> {
    // A name it cannot take is a name it holds nothing under.
    let Ok(descriptor_name) = coldcard::api::protocol::DescriptorName::new(name) else {
        return Some(None);
    };
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        cc.miniscript_get(descriptor_name)
    }))
    .ok()?
    .ok()
}

/// Talia: what an outdated device is to update (decided 2026-11-30). A
/// Ledger's version is its Bitcoin app's, not its firmware's: a Ledger with a
/// recent firmware and an old app was told to install a firmware it had.
pub fn outdated_message(kind: &DeviceKind, minimal_supported_version: &str) -> String {
    outdated_text(
        matches!(kind, DeviceKind::Ledger | DeviceKind::LedgerSimulator),
        minimal_supported_version,
    )
}

/// [`outdated_message`], for a device known by its brand alone.
pub fn outdated_text(ledger: bool, minimal_supported_version: &str) -> String {
    let version = minimal_supported_version.to_string();
    if ledger {
        crate::t!("device-update-ledger-app", version = version)
    } else {
        crate::t!(
            "device-install-firmware-version-or-later",
            version = version
        )
    }
}

// Kind and minimal version of devices supporting tapminiscript.
// We cannot use a lazy_static HashMap yet, because DeviceKind does not implement Hash.
const DEVICES_COMPATIBLE_WITH_TAPMINISCRIPT: [(DeviceKind, Option<Version>); 5] = [
    (
        DeviceKind::Ledger,
        Some(Version {
            major: 2,
            minor: 2,
            patch: 0,
            prerelease: None,
        }),
    ),
    (DeviceKind::Specter, None),
    (DeviceKind::SpecterSimulator, None),
    (
        DeviceKind::Coldcard,
        Some(Version {
            major: 6,
            minor: 3,
            patch: 3,
            prerelease: None,
        }),
    ),
    (
        DeviceKind::BitBox02,
        Some(Version {
            major: 9,
            minor: 21,
            patch: 0,
            prerelease: None,
        }),
    ),
];

pub fn min_taproot_version(kind: &DeviceKind) -> Option<Version> {
    let map: HashMap<DeviceKind, Option<Version>> = DEVICES_COMPATIBLE_WITH_TAPMINISCRIPT
        .iter()
        .cloned()
        .collect();
    map.get(kind).cloned().flatten()
}

/// Talia: whether a device is KNOWN not to sign a taproot vault (decided
/// 2026-11-30): its kind never does, or its firmware is older than the
/// first that does. A device whose version could not be read yet (locked,
/// or its app not open) is not known to be either, and is not said to be:
/// Liana told such a device "doesn't support Taproot" while it was only
/// waiting to be unlocked. (`is_compatible_with_tapminiscript` stays the
/// careful test; Talia's setup no longer needs either, since every new
/// vault is SegWit, decided 2026-12-07.)
pub fn is_known_incompatible_with_tapminiscript(
    device_kind: &DeviceKind,
    version: Option<&Version>,
) -> bool {
    match DEVICES_COMPATIBLE_WITH_TAPMINISCRIPT
        .iter()
        .find(|(kind, _)| kind == device_kind)
    {
        None => true,
        Some((_, None)) => false,
        Some((_, Some(minimal))) => version.is_some_and(|version| version < minimal),
    }
}

pub fn is_compatible_with_tapminiscript(
    device_kind: &DeviceKind,
    version: Option<&Version>,
) -> bool {
    DEVICES_COMPATIBLE_WITH_TAPMINISCRIPT
        .iter()
        .any(|(kind, minimal_version)| {
            device_kind == kind
                && match (version, minimal_version) {
                    (Some(v1), Some(v2)) => v1 >= v2,
                    (None, Some(_)) => false,
                    (Some(_), None) => true,
                    (None, None) => true,
                }
        })
}

#[cfg(test)]
mod model_tests {
    use super::*;

    #[test]
    fn a_connected_device_names_its_model() {
        // The ids as `refresh` builds them: path, vendor id, product id.
        let ledger = |product: u16| format!("ledger-\"DevSrvsID:4295\"-11415-{product}");
        assert_eq!(
            model_of(&DeviceKind::Ledger, &ledger(0x7011)),
            Some(Model::LedgerFlex)
        );
        assert_eq!(
            model_of(&DeviceKind::Ledger, &ledger(0x4015)),
            Some(Model::LedgerNanoX)
        );
        // No product id to read: still a Ledger, drawn as the plain slab.
        assert_eq!(
            model_of(&DeviceKind::Ledger, "made-up"),
            Some(Model::Ledger)
        );
        assert_eq!(
            model_of(&DeviceKind::LedgerSimulator, "ledger-simulator"),
            Some(Model::Ledger)
        );
        assert_eq!(
            model_of(&DeviceKind::BitBox02, "bitbox-\"x\"-1003-9219-nova"),
            Some(Model::BitBoxNova)
        );
        assert_eq!(
            model_of(&DeviceKind::BitBox02, "bitbox-\"x\"-1003-9219"),
            Some(Model::BitBox02)
        );
        assert_eq!(
            model_of(&DeviceKind::Jade, "jade-/dev/tty"),
            Some(Model::Jade)
        );
        assert_eq!(
            model_of(&DeviceKind::Coldcard, "coldcard-x-1-2"),
            Some(Model::Coldcard)
        );
        // A Coldcard's id ends with the model its version names.
        let base = "coldcard-\"DevSrvsID:4301\"-53566-52240";
        let q = coldcard_id(base, Some("q1"));
        assert_eq!(model_of(&DeviceKind::Coldcard, &q), Some(Model::ColdcardQ));
        for mk in ["mk4", "mk5"] {
            let id = coldcard_id(base, Some(mk));
            assert_eq!(
                model_of(&DeviceKind::Coldcard, &id),
                Some(Model::ColdcardMk4)
            );
        }
        assert_eq!(coldcard_id(base, Some("mk3")), base);
        assert_eq!(coldcard_id(base, None), base);
        // And it is the same device from one poll to the next.
        assert!(is_coldcard_id(&q, base));
        assert!(is_coldcard_id(base, base));
        assert!(!is_coldcard_id(
            &q,
            "coldcard-\"DevSrvsID:4302\"-53566-52240"
        ));
    }
}

#[cfg(test)]
mod open_ask_tests {
    use super::*;

    /// Talia: a Coldcard's "this vault is not on me", as it reached a
    /// client (decided 2026-12-01), is read as such, and only it.
    #[test]
    fn a_device_without_the_vault_says_so() {
        let said = |s: &str| HWIError::Device(s.to_string());
        let coldcard = said(r#"Decoding(Protocol("Miniscript wallet not found"))"#);
        assert!(holds_no_vault(&coldcard));
        assert_eq!(
            error_message(&coldcard),
            crate::t!("hw-error-vault-not-on-device")
        );
        assert!(holds_no_vault(&said("Wallet not registered")));
        // A Coldcard on another network says "wrong chain".
        assert_eq!(
            error_message(&said(r#"Decoding(Protocol("wrong chain"))"#)),
            crate::t!("hw-error-wrong-network")
        );
        assert!(!holds_no_vault(&said(
            r#"Decoding(Protocol("wrong chain"))"#
        )));
        assert!(!holds_no_vault(&said("Transport(Hid)")));
        assert!(!holds_no_vault(&HWIError::UserRefused));
        assert!(!holds_no_vault(&HWIError::DeviceDisconnected));
    }

    /// Talia: a Ledger that refuses the registration Talia kept for the
    /// vault is asked to register it again, as one without any (decided
    /// 2026-12-01). It answered "could not finish" every time.
    #[test]
    fn a_ledger_refusing_its_registration_needs_the_vault() {
        // As the device library words the Bitcoin app's status 0xB008.
        let refused = HWIError::Device(crate::hw::fake::SIGNATURE_FAIL.to_string());
        assert!(needs_the_vault(&DeviceKind::Ledger, &refused));
        assert!(needs_the_vault(
            &DeviceKind::Ledger,
            &HWIError::UnimplementedMethod
        ));
        // Any other answer of a Ledger stands as it is.
        let incorrect =
            HWIError::Device("Device {\n    command: 4,\n    status: IncorrectData,\n}".into());
        assert!(!needs_the_vault(&DeviceKind::Ledger, &incorrect));
        assert!(!needs_the_vault(
            &DeviceKind::Ledger,
            &HWIError::UserRefused
        ));
        // No other device answers so.
        assert!(!needs_the_vault(&DeviceKind::Jade, &refused));
    }

    /// Talia: a device is said not to sign a taproot vault only when that
    /// is known (decided 2026-11-30): not while its version is unread.
    #[test]
    fn an_unread_version_is_not_an_old_one() {
        let v = |major, minor| Version {
            major,
            minor,
            patch: 0,
            prerelease: None,
        };
        assert!(!is_known_incompatible_with_tapminiscript(
            &DeviceKind::Ledger,
            None
        ));
        assert!(is_known_incompatible_with_tapminiscript(
            &DeviceKind::Ledger,
            Some(&v(2, 1))
        ));
        assert!(!is_known_incompatible_with_tapminiscript(
            &DeviceKind::Ledger,
            Some(&v(2, 4))
        ));
        assert!(!is_known_incompatible_with_tapminiscript(
            &DeviceKind::Specter,
            None
        ));
        // A kind that never signs one is known not to, version or not.
        assert!(is_known_incompatible_with_tapminiscript(
            &DeviceKind::Jade,
            None
        ));
    }

    /// Talia: what a Ledger's answer to "get app and version" says
    /// (decided 2026-11-30).
    #[test]
    fn a_ledger_says_what_it_runs() {
        let answer = |name: &str| {
            let mut data = vec![0x01, name.len() as u8];
            data.extend_from_slice(name.as_bytes());
            data.extend_from_slice(&[5, b'2', b'.', b'4', b'.', b'1', 1, 0]);
            data
        };
        let main = Network::Bitcoin;
        let test = Network::Testnet4;
        assert_eq!(ledger_screen_of(0x5515, &[], main), LedgerScreen::Locked);
        assert_eq!(
            ledger_screen_of(0x9000, &answer("BOLOS"), main),
            LedgerScreen::Other("BOLOS".into())
        );
        assert_eq!(
            ledger_screen_of(0x9000, &answer("Bitcoin Test"), test),
            LedgerScreen::Bitcoin
        );
        assert_eq!(
            ledger_screen_of(0x9000, &answer("Bitcoin"), main),
            LedgerScreen::Bitcoin
        );
        assert_eq!(
            ledger_screen_of(0x9000, &answer("Ethereum"), main),
            LedgerScreen::Other("Ethereum".into())
        );
        assert_eq!(
            ledger_screen_of(0x9000, &[0x02, 0x00], main),
            LedgerScreen::Locked
        );
    }

    /// Talia: the Bitcoin app of the other network is not this vault's
    /// app (decided 2026-11-30): its step is to open the right one.
    #[test]
    fn the_other_networks_bitcoin_app_is_another_app() {
        let answer = |name: &str| {
            let mut data = vec![0x01, name.len() as u8];
            data.extend_from_slice(name.as_bytes());
            data
        };
        assert_eq!(
            ledger_screen_of(0x9000, &answer("Bitcoin Test"), Network::Bitcoin),
            LedgerScreen::Other("Bitcoin Test".into())
        );
        assert_eq!(
            ledger_screen_of(0x9000, &answer("Bitcoin"), Network::Testnet4),
            LedgerScreen::Other("Bitcoin".into())
        );
        assert_eq!(
            ledger_screen_of(0x9000, &answer("Bitcoin"), Network::Signet),
            LedgerScreen::Other("Bitcoin".into())
        );
        // The legacy apps go by the same names.
        assert_eq!(
            ledger_screen_of(0x9000, &answer("Bitcoin Legacy"), Network::Bitcoin),
            LedgerScreen::Bitcoin
        );
        assert_eq!(
            ledger_screen_of(0x9000, &answer("Bitcoin Test Legacy"), Network::Testnet),
            LedgerScreen::Bitcoin
        );
    }

    /// Talia: a Ledger on its dashboard is asked, asked again after a
    /// refusal a few times, and left alone once it showed "Open app?"
    /// (decided 2026-11-30).
    #[test]
    fn a_ledger_is_asked_again_after_a_refusal() {
        let now = std::time::Instant::now();
        let mut asks = HashMap::new();
        assert!(open_ask_due(&asks, "ledger"));
        let ask = |attempts, done, next_at| OpenAsk {
            attempts,
            done,
            next_at,
        };
        asks.insert("ledger".to_string(), ask(1, false, now + OPEN_ASK_RETRY));
        assert!(!open_ask_due(&asks, "ledger"), "waits before asking again");
        asks.insert("ledger".to_string(), ask(1, false, now));
        assert!(
            open_ask_due(&asks, "ledger"),
            "asks again once the wait is over"
        );
        asks.insert("ledger".to_string(), ask(1, true, now));
        assert!(!open_ask_due(&asks, "ledger"), "done: never again");
        asks.insert("ledger".to_string(), ask(OPEN_ASK_ATTEMPTS, false, now));
        assert!(!open_ask_due(&asks, "ledger"), "enough attempts");
    }
}

#[cfg(test)]
mod registration_tests {
    use super::*;
    use std::str::FromStr;

    const DESC: &str = "wsh(or_d(multi(2,[ffd63c8d/48'/1'/0'/2']tpubDExA3EC3iAsPxPhFn4j6gMiVup6V2eH3qKyk69RcTc9TTNRfFYVPad8bJD5FCHVQxyBT4izKsvr7Btd2R4xmQ1hZkvsqGBaeE82J71uTK4N/<0;1>/*,[de6eb005/48'/1'/0'/2']tpubDFGuYfS2JwiUSEXiQuNGdT3R7WTDhbaE6jbUhgYSSdhmfQcSx7ZntMPPv7nrkvAqjpj3jX9wbhSGMeKVao4qAzhbNyBi7iQmv5xxQk6H6jz/<0;1>/*),and_v(v:pkh([ffd63c8d/48'/1'/0'/2']tpubDExA3EC3iAsPxPhFn4j6gMiVup6V2eH3qKyk69RcTc9TTNRfFYVPad8bJD5FCHVQxyBT4izKsvr7Btd2R4xmQ1hZkvsqGBaeE82J71uTK4N/<2;3>/*),older(3))))#p9ax3xxp";

    /// Talia: a device that has just registered the vault under a new name
    /// starts a new poll, so a Coldcard is opened again with that name
    /// (decided 2026-12-01).
    #[test]
    fn a_new_device_name_reads_the_devices_again() {
        let wallet = Wallet::new(liana::descriptors::LianaDescriptor::from_str(DESC).unwrap())
            .with_name("Liana-vtyjf875".into());
        let before = registrations_key(Some(&wallet));
        let mut after = wallet.clone();
        crate::app::settings::DeviceName::record(
            &mut after.device_names,
            "coldcard",
            Fingerprint::from_str("de6eb005").unwrap(),
            "Testvault 1510",
        );
        assert_ne!(before, registrations_key(Some(&after)));
        assert_eq!(before, registrations_key(Some(&wallet)));
    }

    /// Talia: the vault a Coldcard holds is found by its descriptor, as the
    /// Coldcard writes it back, whatever its name (decided 2026-12-01).
    #[test]
    fn the_vault_on_a_coldcard_is_found_by_its_descriptor() {
        let ours = liana::descriptors::LianaDescriptor::from_str(DESC).unwrap();
        let plain = DESC.split('#').next().unwrap();
        // Its answer to "which vault is this name": JSON, "h" for hardened.
        let coldcard = serde_json::json!({
            "name": "Testvault 1510",
            "desc": plain.replace('\'', "h"),
        })
        .to_string();
        assert!(same_descriptor(&ours, &coldcard));
        assert!(same_descriptor(&ours, DESC));
        assert!(same_descriptor(&ours, plain));
        // Another wait, or another key, is another vault.
        assert!(!same_descriptor(
            &ours,
            &plain.replace("older(3)", "older(4)")
        ));
        assert!(!same_descriptor(
            &ours,
            &plain.replace("de6eb005", "de6eb006")
        ));
        assert!(!same_descriptor(&ours, "not a descriptor"));
        let stored = vec![
            (
                "Other vault".to_string(),
                plain.replace("older(3)", "older(4)"),
            ),
            ("Liana-vtyjf875".to_string(), coldcard),
        ];
        assert_eq!(held_name(stored, &ours).as_deref(), Some("Liana-vtyjf875"));
        assert_eq!(held_name(Vec::new(), &ours), None);
    }

    /// Talia: a Coldcard is asked about this vault only under a name it
    /// holds this vault's descriptor under, or one no vault of it has
    /// (decided 2026-12-01). A name kept for the vault that the Coldcard
    /// holds another vault under never reaches it: it would sign, or show
    /// an address, for that other vault.
    #[test]
    fn a_coldcard_is_never_asked_under_another_vaults_name() {
        let ours = liana::descriptors::LianaDescriptor::from_str(DESC).unwrap();
        let plain = DESC.split('#').next().unwrap();
        let other = plain.replace("older(3)", "older(4)");
        let coldcard = Fingerprint::from_str("de6eb005").unwrap();
        // The vault saved and kept under "Talia Test Vault", which the
        // Coldcard holds for another vault.
        let wallet = Wallet::new(ours.clone())
            .with_name("Talia Test Vault".into())
            .with_alias(Some("Talia Test Vault 2".into()))
            .with_device_names(vec![crate::app::settings::DeviceName {
                kind: "coldcard".into(),
                fingerprint: coldcard,
                name: "Talia Test Vault".into(),
            }]);
        let stored = vec![("Talia Test Vault".to_string(), other.clone())];
        let asked = coldcard_name(&wallet, coldcard, Some(&stored));
        assert_ne!(asked, "Talia Test Vault");
        assert_eq!(asked, "Talia Test Vau 2");
        // Once it holds this vault, under any name: that name.
        let holding = vec![
            ("Talia Test Vault".to_string(), other),
            ("Typed on it".to_string(), plain.replace('\'', "h")),
        ];
        assert_eq!(
            coldcard_name(&wallet, coldcard, Some(&holding)),
            "Typed on it"
        );
        // A Coldcard that cannot list its vaults: the kept name, as before.
        assert_eq!(coldcard_name(&wallet, coldcard, None), "Talia Test Vault");
    }

    /// Talia: a Coldcard that cannot list its vaults is asked, name by
    /// name, which vault it holds under the names this vault may have
    /// (decided 2026-12-01): a kept name it holds another vault under is
    /// never asked for this one. Only when it cannot say even that is the
    /// kept name asked, as before.
    #[test]
    fn a_coldcard_that_cannot_list_is_read_name_by_name() {
        let ours = liana::descriptors::LianaDescriptor::from_str(DESC).unwrap();
        let plain = DESC.split('#').next().unwrap();
        let other = plain.replace("older(3)", "older(4)");
        let coldcard = Fingerprint::from_str("de6eb005").unwrap();
        let wallet = Wallet::new(ours.clone())
            .with_alias(Some("Talia Test Vault 2".into()))
            .with_device_names(vec![crate::app::settings::DeviceName {
                kind: "coldcard".into(),
                fingerprint: coldcard,
                name: "Talia Test Vault".into(),
            }]);
        let names = coldcard_names_of(&wallet);
        assert_eq!(names.first().map(String::as_str), Some("Talia Test Vault"));
        let holding = |name: &str, descriptor: String| {
            let name = name.to_string();
            move |asked: &str| Some((asked == name).then(|| descriptor.clone()))
        };
        // The kept name holds another vault: never asked with it.
        let found = coldcard_named_vaults(&names, holding("Talia Test Vault", other));
        assert_eq!(found.as_ref().map(Vec::len), Some(1));
        let asked = coldcard_name(&wallet, coldcard, found.as_deref());
        assert_ne!(asked, "Talia Test Vault");
        // It holds this vault under the kept name: that name.
        let found = coldcard_named_vaults(
            &names,
            holding("Talia Test Vault", plain.replace('\'', "h")),
        );
        assert_eq!(
            coldcard_name(&wallet, coldcard, found.as_deref()),
            "Talia Test Vault"
        );
        // It cannot say: the kept name, as before.
        assert_eq!(coldcard_named_vaults(&names, |_| None), None);
        assert_eq!(coldcard_name(&wallet, coldcard, None), "Talia Test Vault");
    }

    /// Talia: a device another program holds is told apart from any other
    /// failure, by what the system said (decided 2026-12-01).
    #[test]
    fn a_device_another_program_holds_is_told_apart() {
        // macOS's own words, as hidapi passes them on, inside each
        // device library's error.
        let mac = "hid_open_path: failed to open IOHIDDevice from mach entry: \
                   (0xE00002C5) (iokit/common) exclusive access and device already open";
        for said in [
            mac.to_string(),
            format!("Hid(HidApiError {{ message: \"{mac}\" }})"),
            format!("could not open it: hidapi error: {mac}"),
            // A serial port another program holds (a Jade, a Specter).
            r#"Io(Os { code: 16, kind: ResourceBusy, message: "Resource busy" })"#.to_string(),
            "hid_open_path: failed to open device: Device or resource busy".to_string(),
        ] {
            assert!(held_by_another(&said), "{}", said);
            let row = in_use(
                "ledger-\"test-in-use\"-11415-16401",
                DeviceKind::Ledger,
                &said,
            );
            assert!(matches!(
                row,
                Some(HardwareWallet::Unsupported {
                    reason: UnsupportedReason::InUse,
                    kind: DeviceKind::Ledger,
                    ..
                })
            ));
            assert_eq!(
                error_message(&HWIError::Device(said.clone())),
                crate::t!("hw-error-in-use")
            );
        }
        for said in [
            "Transport(Hid)",
            "No such file or directory",
            "hid_open_path: failed to open IOHIDDevice from mach entry: (0xE00002E2) not permitted",
            // A Coldcard busy with a question on its screen is not held
            // by another program.
            "UnexpectedResponse(Busy)",
        ] {
            assert!(!held_by_another(said), "{}", said);
            assert!(in_use("x", DeviceKind::Coldcard, said).is_none());
        }
    }

    /// Talia: a serial device is listed once (decided 2026-12-20). macOS
    /// names each one twice; opened under its `cu.` name, its `tty.` name
    /// answered "busy" and the same Jade stood there a second time, "in use
    /// by another app".
    #[test]
    fn a_serial_device_is_listed_once() {
        let ports = |names: &[&str]| names.iter().map(|name| name.to_string()).collect();
        // A Jade Plus on a Mac, as the system lists it.
        assert_eq!(
            one_port_each(ports(&[
                "/dev/cu.usbmodem1234561",
                "/dev/tty.usbmodem1234561"
            ])),
            ["/dev/cu.usbmodem1234561"]
        );
        // Whatever the order, and two devices stay two.
        assert_eq!(
            one_port_each(ports(&[
                "/dev/tty.usbserial-0001",
                "/dev/cu.usbserial-0001",
                "/dev/cu.usbmodem1234561",
                "/dev/tty.usbmodem1234561",
            ])),
            ["/dev/cu.usbserial-0001", "/dev/cu.usbmodem1234561"]
        );
        // A port listed under one name only is kept: a `tty.` with no `cu.`
        // twin, Linux's and Windows' ports.
        for alone in [
            vec!["/dev/tty.usbserial-0001"],
            vec!["/dev/ttyACM0", "/dev/ttyUSB0"],
            vec!["COM3", "COM4"],
            vec![],
        ] {
            assert_eq!(one_port_each(ports(&alone)), alone);
        }
    }

    /// Talia: a device the poll lent closes when the poll stops, so the
    /// next window's poll opens it; while it is still open in Talia it is
    /// never said to be held by another program (decided 2026-12-01).
    #[test]
    fn our_own_handle_is_never_another_program() {
        use fake::{Bench, Poll};
        let wallet = Arc::new(
            Wallet::new(liana::descriptors::LianaDescriptor::from_str(DESC).unwrap())
                .with_name("Liana-vtyjf875".into()),
        );
        let dir = || LianaDirectory::new(std::env::temp_dir().join("talia-own-handle"));
        let coldcard = Bench::coldcard_on("de6eb005", "own-handle");
        let plugged = vec![coldcard.clone()];
        // A window lists it.
        let mut first = HardwareWallets::new(dir(), Network::Testnet4).with_wallet(wallet.clone());
        let mut first_poll = Poll::default();
        let _ = first.update(first_poll.tick(&first, &plugged));
        assert!(first.list[0].is_supported());
        // Another window's poll meanwhile: not opened, and no "in use" row.
        let mut second = HardwareWallets::new(dir(), Network::Testnet4).with_wallet(wallet);
        let mut second_poll = Poll::default();
        let _ = second.update(second_poll.tick(&second, &plugged));
        assert!(second.list.is_empty());
        // The first window's poll stops: the device closes, though its
        // list still holds it, and the second window's next round opens it.
        drop(first_poll);
        assert!(!coldcard.held());
        let _ = second.update(second_poll.tick(&second, &plugged));
        assert!(second.list[0].is_supported());
        let HardwareWallet::Supported { device, .. } = &first.list[0] else {
            unreachable!()
        };
        let closed = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(device.get_master_fingerprint());
        assert!(matches!(closed, Err(HWIError::DeviceDisconnected)));
    }

    /// Talia: a Coldcard's answers while the client confirms the vault on
    /// it (decided 2026-12-01).
    #[tokio::test(start_paused = true)]
    async fn a_coldcard_confirming_the_vault_is_waited_for() {
        let said = |s: &str| HWIError::Device(s.to_string());
        let busy = said("UnexpectedResponse(Busy)");
        let not_found = said(r#"Decoding(Protocol("Miniscript wallet not found"))"#);
        assert!(is_busy(&busy));
        assert!(!is_busy(&not_found));
        assert_eq!(error_message(&busy), crate::t!("hw-error-busy"));
        let fp = Fingerprint::from_str("de6eb005").unwrap();
        // Not found before its question was seen: maybe not up yet.
        let mut confirming = Confirming::new(fp);
        assert_eq!(confirming.answer(&not_found), Confirm::Wait);
        // Busy: its question is up. Not found after that: it was refused.
        assert_eq!(confirming.answer(&busy), Confirm::Wait);
        assert_eq!(confirming.answer(&not_found), Confirm::NotSaved);
        assert_eq!(confirming.answer(&HWIError::UserRefused), Confirm::Other);
        // Two minutes at most.
        let mut confirming = Confirming::new(fp);
        tokio::time::advance(CONFIRM_WAIT).await;
        assert_eq!(confirming.answer(&busy), Confirm::Expired);
    }
}
