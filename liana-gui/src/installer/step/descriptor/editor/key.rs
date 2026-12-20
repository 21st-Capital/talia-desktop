use std::{
    collections::HashMap,
    str::FromStr,
    sync::{Arc, Mutex},
};

use async_hwi::{DeviceKind, Version};
use iced::{
    alignment::{Horizontal, Vertical},
    clipboard,
    widget::{column, container, row, Column, Row, Space},
    Alignment, Length, Subscription, Task,
};
use liana::miniscript::{
    bitcoin::{
        bip32::{ChildNumber, DerivationPath, Fingerprint, Xpub},
        Network,
    },
    descriptor::{DerivPaths, DescriptorMultiXKey, DescriptorPublicKey, DescriptorXKey, Wildcard},
};

use liana_ui::{
    component::{
        button, card, form,
        modal::{self, KeySourceKind},
        pick_list,
        text::{p1_bold, p1_regular},
        tooltip,
    },
    widget::{text_input, ColumnExt, Container, Element, RowExt, SpaceExt},
};

use crate::{
    app::{settings::ProviderKey, state::export::ExportModal},
    export::{ImportExportMessage, ImportExportType},
    hw::{HardwareWallet, HardwareWallets, UnsupportedReason},
    installer::{
        descriptor::{Key, KeySource},
        message::{self, Message},
        Error, PathKind,
    },
    services::connect::client::BackendType,
    signer::Signer,
    utils::derivation_path,
};
use liana_connect::keys::{self, api::KeyKind};

pub(crate) const MAX_ALIAS_LEN: usize = 24;

/// Talia: the fixed label of one of 21st Capital's keys (decided
/// 2026-12-01): a key of ours, however it enters the vault (pasted,
/// scanned, from a file or a device), is never asked for a label; it takes
/// the name the app gives it, and keeps it. Ours as this run knows them,
/// else as the list kept on this computer does.
fn our_fixed_name(ours: &Option<OurKeys>, fingerprint: Fingerprint) -> Option<String> {
    use crate::app::talia_cosign::{our_key_in, OurKey};
    match our_key_in(ours.as_ref()?, fingerprint)? {
        OurKey::Cosigner => Some(crate::t!("installer-talia-cosigner")),
        OurKey::Rescue => Some(crate::t!("installer-talia-rescue-key")),
    }
}

/// 21st Capital's co-signers and Rescue Keys, as a window read them when it
/// opened.
type OurKeys = (Vec<Fingerprint>, Option<Vec<Fingerprint>>);

/// Talia: whether a key's origin fits the key itself (decided 2026-12-01):
/// as many steps as the key's depth, the last one its child number. A typo
/// in a pasted origin gave a vault its device could not sign for. The
/// fingerprint itself cannot be checked.
fn origin_fits(key: &DescriptorXKey<Xpub>) -> bool {
    let Some((_, path)) = &key.origin else {
        return true;
    };
    let steps: &[ChildNumber] = path.as_ref();
    steps.len() == usize::from(key.xkey.depth)
        && steps
            .last()
            .is_none_or(|last| *last == key.xkey.child_number)
}
pub const ALIAS_INPUT_ID: &str = "key_alias";

pub fn new_multixkey_from_xpub(
    xpub: DescriptorXKey<Xpub>,
    derivation_index: usize,
) -> DescriptorMultiXKey<Xpub> {
    DescriptorMultiXKey {
        origin: xpub.origin,
        xkey: xpub.xkey,
        derivation_paths: DerivPaths::new(vec![
            DerivationPath::from_str(&format!("m/{}", 2 * derivation_index)).unwrap(),
            DerivationPath::from_str(&format!("m/{}", 2 * derivation_index + 1)).unwrap(),
        ])
        .unwrap(),
        wildcard: Wildcard::Unhardened,
    }
}

pub fn check_key_network(key: &DescriptorPublicKey, network: Network) -> bool {
    match key {
        DescriptorPublicKey::XPub(key) => {
            if network == Network::Bitcoin {
                key.xkey.network == Network::Bitcoin.into()
            } else {
                key.xkey.network == Network::Testnet.into()
            }
        }
        DescriptorPublicKey::MultiXPub(key) => {
            if network == Network::Bitcoin {
                key.xkey.network == Network::Bitcoin.into()
            } else {
                key.xkey.network == Network::Testnet.into()
            }
        }
        _ => true,
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Step {
    Select,
    Details,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Focus {
    None,
    Key(Fingerprint),
    Device(Fingerprint),
    EnterXpub,
    LoadXpubFromFile,
    GenerateHotKey,
    EnterSafetyNetToken,
    EnterCosignerToken,
}

#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone)]
pub enum SelectKeySourceMessage {
    SelectDevice(Fingerprint),
    FetchFromDevice(Fingerprint, ChildNumber),
    SelectKey(Fingerprint),
    SelectLoadXpub,
    SelectEnterXpub,
    PasteXpub,
    Xpub(String),
    SelectGenerateHotKey,
    FetchFromHotSigner(ChildNumber),
    SelectEnterSafetyNetToken,
    SelectEnterCosignerToken,
    PasteToken,
    Token(String),
    Previous,
    Next,
    Alias(String),
    LoadKey(Result<Key, Error>),
    ProviderKey(Result<Key, Error>),
    ImportExport(ImportExportMessage),
    Account(ChildNumber),
    Collapse(bool),
    Retry,
    None,
}

/// This struct represent metadata about a spending path, including whether it's
/// a primary path or a timelocked recovery path, keys used
/// in this path, if safety-net feature is allowed for this path.
pub struct PathData {
    /// Coordinate of the key to edit/insert
    pub coordinates: Vec<(usize, usize)>,
    /// List of keys already used in this path
    pub keys: Vec<Fingerprint>,
    /// Whether safety-net or cosigner features are enabled for this path
    pub token_kind: Vec<KeyKind>,
    /// Build your own: the 21st Capital key this slot may take from our
    /// website, if any.
    pub ours: Option<OurKeyOffer>,
    /// Only a pasted or imported extended public key fits this slot (the
    /// Rescue Key's): no signing device, hot key or key used elsewhere.
    pub manual_only: bool,
}

/// One of 21st Capital's keys a Build your own slot can take from our website.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OurKeyOffer {
    /// The co-signer, on the primary path.
    Cosigner,
    /// The Rescue Key, alone on Liana's Safety Net path (65535 blocks).
    Rescue,
}

pub enum HwState {
    Supported,
    Locked { pairing_code: Option<String> },
    Unsupported(UnsupportedReason),
}

/// A plugged-in device as the list shows it: its name, its key's
/// fingerprint once it is unlocked, its state and its model.
pub type DetectedHw = (
    String,
    Option<Fingerprint>,
    HwState,
    Option<liana_ui::component::device::Model>,
    // What the device is doing, where it is a step of its guide.
    Option<liana_ui::component::device::State>,
    // The name of the key it holds that is already in this vault.
    Option<String>,
);

#[derive(Debug, Clone)]
pub enum SelectedKey {
    None,
    Existing(Fingerprint),
    New(Box<Key>),
}

impl SelectedKey {
    pub fn fingerprint(&self) -> Option<Fingerprint> {
        match self {
            SelectedKey::None => None,
            SelectedKey::Existing(fg) => Some(*fg),
            SelectedKey::New(key) => Some(key.fingerprint),
        }
    }
}

pub struct SelectKeySource {
    // state
    network: Network,
    /// List of keys already in use, including metadata about spending
    /// path they are used in.
    keys: HashMap<Fingerprint, (Vec<(usize, usize)>, Key)>,
    /// Accounts that are used for deriving keys
    accounts: HashMap<Fingerprint, ChildNumber>,
    /// Informations about the actual spending path.
    actual_path: PathData,
    hot_signer: Arc<Mutex<Signer>>,
    /// The currently selected key.
    selected_key: SelectedKey,
    step: Step,
    focus: Focus,
    modal: Option<ExportModal>,
    processing: bool,
    error: Option<String>,
    details_error: Option<String>,
    import_xpub_error: Option<String>,

    // fields
    form_alias: form::Value<String>,
    form_xpub: form::Value<String>,
    form_safety_net_token: form::Value<String>,
    form_cosigner_token: form::Value<String>,
    form_account: Option<ChildNumber>,

    options_collapsed: bool,
    /// Talia: the device the client picked while none is plugged in
    /// (decided 2026-11-30).
    picked_device: crate::view::device::Picked,
    /// The camera reading a Krux's key.
    krux: crate::talia_krux::Krux,
    /// Talia: the devices already taken by themselves while this window is
    /// open, so a device the client went back from is not taken again until
    /// it is plugged in anew (decided 2026-11-30).
    auto_picked: std::collections::HashSet<Fingerprint>,
    /// Talia: 21st Capital's keys, whose labels are fixed (decided
    /// 2026-12-01).
    ours: Option<OurKeys>,
}

impl SelectKeySource {
    pub fn new(
        network: Network,
        actual_path: PathData,
        keys: HashMap<Fingerprint, (Vec<(usize, usize)>, Key)>,
        accounts: HashMap<Fingerprint, ChildNumber>,
        hot_signer: Arc<Mutex<Signer>>,
    ) -> Self {
        Self {
            network,
            keys,
            accounts,
            actual_path,
            hot_signer,
            selected_key: SelectedKey::None,
            step: Step::Select,
            focus: Focus::None,
            modal: None,
            processing: false,
            error: None,
            details_error: None,
            import_xpub_error: None,
            form_alias: Default::default(),
            form_xpub: Default::default(),
            form_safety_net_token: Default::default(),
            form_cosigner_token: Default::default(),
            form_account: None,
            options_collapsed: false,
            picked_device: Default::default(),
            krux: Default::default(),
            auto_picked: Default::default(),
            ours: crate::app::talia_cosign::our_keys_or_kept(None),
        }
    }

    /// Talia: the device of the model the client picked, found and ready,
    /// is taken at once, as if its row was pressed; never a device before a
    /// model is picked, and never one of another model (decided
    /// 2026-11-30). Never while the client is busy elsewhere in the window,
    /// and once per plugging in.
    fn auto_pick(&mut self, hws: &HardwareWallets) -> Task<Message> {
        self.auto_picked
            .retain(|fg| hws.list.iter().any(|hw| hw.fingerprint() == Some(*fg)));
        let idle = self.step == Step::Select
            && !self.actual_path.manual_only
            && matches!(self.focus, Focus::None)
            && !self.processing
            && self.modal.is_none()
            && !self.picked_device.model.is_some_and(|model| model.by_qr());
        if !idle {
            return Task::none();
        }
        let detected = self.detected_hws(hws);
        // Never a device whose key is already in this vault: taking it
        // again is the client's own choice.
        let [(_, Some(fingerprint), HwState::Supported, _, _, None)] = detected.as_slice() else {
            return Task::none();
        };
        let fingerprint = *fingerprint;
        if !self.auto_picked.insert(fingerprint) {
            return Task::none();
        }
        self.on_select_device(fingerprint)
    }
    fn already_used_keys(
        &self,
    ) -> Vec<(
        KeySource,
        String, /* alias */
        Fingerprint,
        bool, /* available */
    )> {
        self.keys
            .iter()
            .map(|(fg, (_, key))| {
                let source = key.source.clone();
                let alias = key.name.clone();
                let mut available = true;
                if self.actual_path.keys.iter().any(|key_fg| key_fg == fg) {
                    available = false;
                }
                if let KeySource::Token(kind, _) = key.source {
                    if !self.actual_path.token_kind.contains(&kind) {
                        available = false;
                    }
                }
                (source, alias, *fg, available)
            })
            .collect()
    }
    fn detected_hws(&self, hws: &HardwareWallets) -> Vec<DetectedHw> {
        hws.list
            .iter()
            // Talia: only a device of the model the client picked, and
            // none before that: the window opens on the list whatever is
            // plugged in (decided 2026-11-30).
            .filter(|hw| crate::view::device::is_picked(hw, self.picked_device.model))
            .map(|hw| {
                // Talia: a device whose key is already in this vault stays
                // in the list, with the key's name: it was shown while it
                // was locked, and must not vanish once it answers (decided
                // 2026-11-30).
                let used = hw
                    .fingerprint()
                    .and_then(|fg| self.keys.get(&fg))
                    .map(|(_, key)| key.name.clone());
                {
                    let mut out = match hw {
                        HardwareWallet::Unsupported {
                            kind,
                            version,
                            reason,
                            ..
                        } => match version {
                            Some(v) => (
                                format!("{kind} {v}"),
                                None,
                                HwState::Unsupported(reason.clone()),
                            ),
                            None => (kind.to_string(), None, HwState::Unsupported(reason.clone())),
                        },
                        HardwareWallet::Locked {
                            kind, pairing_code, ..
                        } => (
                            kind.to_string(),
                            None,
                            HwState::Locked {
                                pairing_code: pairing_code.clone(),
                            },
                        ),
                        HardwareWallet::Supported {
                            kind,
                            fingerprint,
                            version,
                            ..
                        } => match version {
                            Some(v) => (
                                format!("{kind} {v}"),
                                Some(*fingerprint),
                                HwState::Supported,
                            ),
                            None => (kind.to_string(), Some(*fingerprint), HwState::Supported),
                        },
                    };

                    // Capitalize first letter
                    let alias = &mut out.0;
                    if let Some(first) = alias.get_mut(0..1) {
                        first.make_ascii_uppercase();
                    }
                    // Talia: the product's own name where it is known:
                    // "Ledger Flex 2.4.1" (decided 2026-11-30).
                    let model = hw.model();
                    if let Some(model) = model.filter(|model| model.is_exact()) {
                        let kind = hw.kind().to_string();
                        out.0 = format!("{}{}", model.name(), &out.0[kind.len()..]);
                    }

                    let state = crate::view::device::state_of(hw, crate::view::device::Phase::Idle);
                    (out.0, out.1, out.2, model, state, used)
                }
            })
            .collect()
    }
    pub fn route(msg: SelectKeySourceMessage) -> Message {
        Message::SelectKeySource(msg)
    }
    fn fetch_xpub(
        hw: std::sync::Arc<dyn async_hwi::HWI + Send + Sync>,
        device_version: Option<Version>,
        device_kind: DeviceKind,
        fingerprint: Fingerprint,
        network: Network,
        account: ChildNumber,
    ) -> Task<Message> {
        Task::perform(
            async move {
                (
                    device_version,
                    device_kind,
                    fingerprint,
                    network,
                    get_extended_pubkey(hw, fingerprint, network, account).await,
                )
            },
            move |(device_version, device_kind, fingerprint, network, res)| {
                let r = match res {
                    Err(e) => Err(e),
                    Ok(key) => {
                        if check_key_network(&key, network) {
                            Ok(Key {
                                source: KeySource::Device(device_kind, device_version),
                                fingerprint,
                                name: "".to_string(),
                                key,
                                account: Some(account),
                            })
                        } else {
                            Err(Error::Unexpected("installer-key-wrong-network".to_string()))
                        }
                    }
                };
                Self::route(SelectKeySourceMessage::LoadKey(r))
            },
        )
    }
    fn on_select_device(&mut self, fingerprint: Fingerprint) -> Task<Message> {
        self.focus = Focus::Device(fingerprint);
        let _ = self.on_next();
        self.processing = true;
        Task::batch([
            self.focus_alias(),
            Task::done(Self::route(SelectKeySourceMessage::Account(
                ChildNumber::from_hardened_idx(0).expect("hardcoded"),
            ))),
        ])
    }
    fn on_fetch_from_device(
        &mut self,
        fingerprint: Fingerprint,
        account: ChildNumber,
        hws: &mut HardwareWallets,
    ) -> Task<Message> {
        let hw_list = &hws.list;
        let mut i = None;
        for (i_hw, hw) in hw_list.iter().enumerate() {
            if hw.fingerprint() == Some(fingerprint) {
                i = Some(i_hw);
            }
        }
        let i = match i {
            None => {
                tracing::error!("SelectKeySource::on_select_device(): device with fingerprint {fingerprint} not found.");
                return Task::none();
            }
            Some(i) => i,
        };
        if let Some(HardwareWallet::Supported {
            device,
            fingerprint,
            kind,
            version,
            ..
        }) = hw_list.get(i)
        {
            self.processing = true;
            let device_version = version.clone();
            // The builder keeps which product the key was read from: the
            // one the client named where its cable cannot say (decided
            // 2026-12-20), so a Jade Plus is not kept as a Jade.
            let picked = self.picked_device.model;
            let learnt = hw_list[i].model().map(|seen| {
                Task::done(Message::KeyDevice(
                    *fingerprint,
                    crate::view::device::model_kept(seen, picked),
                ))
            });
            if self.accounts.contains_key(fingerprint) {
                // FIXME: here we're gonna overwrite an actual selected account, we should only
                // allow this if the key is only present in the current account.
            }
            let fingerprint = *fingerprint;
            let device_kind = *kind;
            let device_cloned = device.clone();
            let network = self.network;
            let fetch = Self::fetch_xpub(
                device_cloned,
                device_version,
                device_kind,
                fingerprint,
                network,
                account,
            );
            return match learnt {
                Some(learnt) => Task::batch([fetch, learnt]),
                None => fetch,
            };
        }
        Task::none()
    }
    fn fetch_provider(&mut self, token: String) -> Task<Message> {
        self.processing = true;
        let ua = BackendType::LianaConnect.user_agent();
        let url = (self.network != Network::Bitcoin)
            .then_some(std::env::var("LIANA_KEYS_SIGNET_API_URL").ok())
            .flatten();
        let client = keys::Client::new_with_optional_url(url.as_deref(), &ua);
        Task::perform(
            async move { (token.clone(), client.get_key_by_token(token).await) },
            |(token, res)| {
                Self::route(SelectKeySourceMessage::ProviderKey(match res {
                    Err(e) => Err(Error::Services(e)),
                    Ok(ref key) => Ok(Key {
                        source: KeySource::Token(
                            key.kind,
                            ProviderKey {
                                uuid: key.uuid.clone(),
                                token,
                                provider: key.provider.clone().into(),
                            },
                        ),
                        fingerprint: key.xpub.master_fingerprint(),
                        name: format!("{} - {}", key.provider.name.clone(), key.kind),
                        key: key.xpub.clone(),
                        account: None,
                    }),
                }))
            },
        )
    }
    fn on_select_key(&mut self, fingerprint: Fingerprint) -> Task<Message> {
        self.focus = Focus::Key(fingerprint);
        self.selected_key = SelectedKey::Existing(fingerprint);
        self.on_next()
    }
    fn on_select_load_xpub(&mut self) -> Task<Message> {
        self.focus = Focus::LoadXpubFromFile;
        self.import_xpub_error = None;
        if self.modal.is_none() {
            let modal = ExportModal::new(None, ImportExportType::ImportXpub(self.network));
            let launch = modal.launch(false);
            self.modal = Some(modal);
            return launch;
        }
        Task::none()
    }
    fn on_select_enter_xpub(&mut self) -> Task<Message> {
        self.focus = Focus::EnterXpub;
        Task::none()
    }
    fn on_select_generate_hot_key(&mut self) -> Task<Message> {
        if !crate::signer::hot_keys_allowed(self.network) {
            return Task::none();
        }
        self.focus = Focus::GenerateHotKey;
        let _ = self.on_next();
        self.processing = true;
        Task::batch([
            self.focus_alias(),
            Task::done(Self::route(SelectKeySourceMessage::Account(
                ChildNumber::from_hardened_idx(0).expect("hardcoded"),
            ))),
        ])
    }
    fn on_fetch_from_hotsigner(&mut self, account: ChildNumber) -> Task<Message> {
        self.processing = false;
        let fingerprint = self.hot_signer.lock().unwrap().fingerprint();

        if self.keys.contains_key(&fingerprint) {
            self.selected_key = SelectedKey::Existing(fingerprint);
            return Task::none();
        }

        self.form_alias.value = crate::t!("installer-hot-signer");
        self.form_alias.valid = true;

        let derivation_path = derivation_path(self.network, account);
        let key_str = format!(
            "[{}/{}]{}",
            fingerprint,
            derivation_path.to_string().trim_start_matches("m/"),
            self.hot_signer
                .lock()
                .expect("poisoned")
                .get_extended_pubkey(&derivation_path)
        );

        let key = DescriptorPublicKey::from_str(&key_str).expect("always ok");
        let key = Key {
            source: KeySource::HotSigner,
            name: self.form_alias.value.clone(),
            fingerprint,
            key,
            account: Some(account),
        };
        self.selected_key = SelectedKey::New(Box::new(key));
        Task::none()
    }
    fn on_select_enter_safety_net_token(&mut self) -> Task<Message> {
        self.focus = Focus::EnterSafetyNetToken;
        Task::none()
    }
    fn on_select_enter_cosigner_token(&mut self) -> Task<Message> {
        self.focus = Focus::EnterCosignerToken;
        Task::none()
    }
    fn on_provider_key(&mut self, key: Result<Key, Error>) -> Task<Message> {
        self.processing = false;
        let (warning, valid) = match self.focus {
            Focus::EnterSafetyNetToken => (
                &mut self.form_safety_net_token.warning,
                &mut self.form_safety_net_token.valid,
            ),
            Focus::EnterCosignerToken => (
                &mut self.form_cosigner_token.warning,
                &mut self.form_cosigner_token.valid,
            ),
            _ => return Task::none(),
        };
        match key {
            Ok(k) => {
                // If it is a provider key that has just been fetched, do some additional sanity checks.
                if let Some(key_kind) = k.source.provider_key_kind() {
                    // We don't need to check key's status as redeemed keys are not returned.
                    *warning = if !check_key_network(&k.key, self.network) {
                        Some(crate::t!("installer-key-wrong-network"))
                    } else if !self.actual_path.token_kind.contains(&key_kind) {
                        let warn = match key_kind {
                            KeyKind::SafetyNet => {
                                crate::t!("installer-safety-net-token-disallowed")
                            }
                            KeyKind::Cosigner => crate::t!("installer-cosigner-token-disallowed"),
                        };
                        Some(warn)
                    }
                    // Note that this checks all keys regardless of whether they are currently being used in a path.
                    else if self.keys.contains_key(&k.fingerprint) {
                        Some(crate::t!("installer-key-already-in-wallet"))
                    } else {
                        None
                    };
                    *valid = warning.is_none();
                    if *valid {
                        self.selected_key = SelectedKey::New(Box::new(k.clone()));
                        self.form_alias.value = k.name;
                        let _ = self.on_next();
                    }
                }
            }
            Err(e) => {
                self.error = Some(e.to_string());
            }
        }
        self.focus_alias()
    }
    fn on_load_key(&mut self, key: Result<Key, Error>) -> Task<Message> {
        self.processing = false;
        match key {
            Ok(mut key) => {
                key.account = self.accounts.get(&key.fingerprint).copied();
                // Talia: one of ours takes its fixed label at once, never
                // asked (decided 2026-12-01).
                let fixed = our_fixed_name(&self.ours, key.fingerprint);
                if let Some(name) = &fixed {
                    key.name = name.clone();
                }
                self.selected_key = SelectedKey::New(Box::new(key));
                self.details_error = None;
                if let Some(name) = fixed {
                    return self.apply_fixed_name(name);
                }
            }
            Err(e) => {
                self.details_error = match e {
                    Error::Unexpected(u) => match u {
                        u if u == "installer-key-wrong-network" => {
                            Some(crate::t!("installer-key-fetch-wrong-network"))
                        }
                        u => Some(u),
                    },
                    Error::HardwareWallet(eh) => match eh {
                        // error returned by ledger on wrong network
                        async_hwi::Error::Device(d)
                            if d == "Device {\n    command: 0,\n    status: NotSupported,\n}" =>
                        {
                            Some(crate::t!("installer-key-fetch-wrong-network"))
                        }
                        // Talia: the device's error in plain words, its own
                        // in the log (decided 2026-11-30).
                        _ => {
                            tracing::warn!("Reading a key from the signing device: {eh}");
                            Some(crate::hw::error_message(&eh))
                        }
                    },
                    _ => None,
                };
            }
        }
        Task::none()
    }
    fn on_update_xpub(&mut self, xpub: String) -> Task<Message> {
        self.form_xpub.warning = None;
        self.selected_key = SelectedKey::None;
        self.form_xpub.value = xpub.clone();
        if let Ok(DescriptorPublicKey::XPub(key)) = DescriptorPublicKey::from_str(&xpub) {
            if !key.derivation_path.is_master() {
                self.form_xpub.valid = false;
                self.form_xpub.warning = Some(crate::t!("installer-xpub-wrong-derivation-path"));
            } else if let Some((fingerprint, _)) = key.origin {
                self.form_xpub.valid = if self.network == Network::Bitcoin {
                    key.xkey.network == Network::Bitcoin.into()
                } else {
                    key.xkey.network == Network::Testnet.into()
                };
                if !self.form_xpub.valid {
                    self.form_xpub.warning = Some(crate::t!("installer-xpub-wrong-network"));
                    self.form_xpub.valid = false;
                } else if !origin_fits(&key) {
                    self.form_xpub.warning = Some(crate::t!("installer-xpub-origin-mismatch"));
                    self.form_xpub.valid = false;
                }
                if self.keys.contains_key(&fingerprint) || self.xpub_in_vault(&key.xkey) {
                    self.form_xpub.warning = Some(crate::t!("installer-key-already-used"));
                    self.form_xpub.valid = false;
                }

                if self.form_xpub.valid && self.ours_by_hand(fingerprint) {
                    self.form_xpub.valid = false;
                    self.form_xpub.warning = Some(crate::t!("installer-talia-ours-by-hand"));
                }
                if self.form_xpub.valid {
                    return self.xpub_valid(fingerprint, key);
                }
            } else {
                self.form_xpub.valid = false;
                self.form_xpub.warning = Some(crate::t!("installer-xpub-origin-missing"));
            }
        } else {
            self.form_xpub.valid = xpub.is_empty();
            if !self.form_xpub.valid {
                self.form_xpub.warning = Some(crate::t!("installer-xpub-invalid"));
            }
        }
        Task::none()
    }
    fn on_import_xpub(&mut self, xpub: String) -> Task<Message> {
        // Talia: a key file that cannot be taken says why, as a pasted key
        // does (decided 2026-12-01): one without its origin closed the
        // window and nothing happened.
        let refusal = match DescriptorPublicKey::from_str(&xpub) {
            Ok(DescriptorPublicKey::XPub(key)) if !key.derivation_path.is_master() => {
                Some(crate::t!("installer-xpub-wrong-derivation-path"))
            }
            Ok(DescriptorPublicKey::XPub(key)) if key.origin.is_none() => {
                Some(crate::t!("installer-xpub-origin-missing"))
            }
            Ok(DescriptorPublicKey::XPub(_)) => None,
            _ => Some(crate::t!("installer-xpub-invalid")),
        };
        if let Some(refusal) = refusal {
            self.import_xpub_error = Some(refusal);
            self.focus = Focus::None;
            return Task::none();
        }
        if let Ok(DescriptorPublicKey::XPub(key)) = DescriptorPublicKey::from_str(&xpub) {
            if let Some((fingerprint, _)) = key.origin {
                if !origin_fits(&key) {
                    self.import_xpub_error = Some(crate::t!("installer-xpub-origin-mismatch"));
                    self.focus = Focus::None;
                } else if self.keys.contains_key(&fingerprint) || self.xpub_in_vault(&key.xkey) {
                    self.import_xpub_error = Some(crate::t!("installer-imported-key-already-used"));
                    self.focus = Focus::None;
                } else if self.ours_by_hand(fingerprint) {
                    self.import_xpub_error = Some(crate::t!("installer-talia-ours-by-hand"));
                    self.focus = Focus::None;
                } else {
                    return self.xpub_valid(fingerprint, key);
                }
            }
        }
        Task::none()
    }
    /// Talia: whether this extended key is already one of the vault's keys,
    /// under any fingerprint (decided 2026-12-01). The same key twice made a
    /// vault that could not be built.
    fn xpub_in_vault(&self, xkey: &Xpub) -> bool {
        self.keys.values().any(|(_, key)| match &key.key {
            DescriptorPublicKey::XPub(held) => held.xkey == *xkey,
            DescriptorPublicKey::MultiXPub(held) => held.xkey == *xkey,
            DescriptorPublicKey::Single(_) => false,
        })
    }

    /// Talia: on Bitcoin, a key of 21st Capital's entered by hand (pasted,
    /// loaded from a file or scanned) is refused (decided 2026-12-01): only
    /// "Get my 21st Capital keys" adds one, and it checks each key's proof.
    /// A key that merely names our seed could be anyone's.
    fn ours_by_hand(&self, fingerprint: Fingerprint) -> bool {
        self.network == Network::Bitcoin
            && (our_fixed_name(&self.ours, fingerprint).is_some()
                || crate::installer::talia_keys::proof::is_our_mainnet_seed(
                    &fingerprint.to_string(),
                ))
    }

    fn xpub_valid(&mut self, fingerprint: Fingerprint, key: DescriptorXKey<Xpub>) -> Task<Message> {
        let fixed = our_fixed_name(&self.ours, fingerprint);
        let key = Key {
            source: KeySource::Manual,
            fingerprint,
            name: fixed.clone().unwrap_or_default(),
            key: DescriptorPublicKey::XPub(key),
            account: None,
        };
        if self.keys.contains_key(&fingerprint) {
            self.selected_key = SelectedKey::Existing(fingerprint);
        } else {
            self.selected_key = SelectedKey::New(Box::new(key));
        }
        self.form_alias.value = "".to_string();
        self.form_alias.valid = true;
        let _ = self.on_next();
        // Talia: one of ours is never asked for a label (decided
        // 2026-12-01): it takes its fixed one and goes in at once.
        if let (Some(name), SelectedKey::New(_)) = (fixed, &self.selected_key) {
            return self.apply_fixed_name(name);
        }
        self.focus_alias()
    }

    /// Talia: one of 21st Capital's keys goes into the vault under its fixed
    /// label, past the step that asks for one (decided 2026-12-01).
    fn apply_fixed_name(&mut self, name: String) -> Task<Message> {
        self.form_alias.value = name;
        self.form_alias.valid = true;
        self.form_alias.warning = None;
        self.step = Step::Details;
        self.processing = false;
        self.on_next()
    }
    fn on_paste_xpub(&mut self) -> Task<Message> {
        clipboard::read().map(|t| {
            Self::route(match t {
                Some(xpub) => SelectKeySourceMessage::Xpub(xpub),
                None => SelectKeySourceMessage::None,
            })
        })
    }
    fn on_update_token(&mut self, token: String) -> Task<Message> {
        let token = token.trim().to_string();
        self.selected_key = SelectedKey::None;
        let value = {
            let (value, valid, warning) = match self.focus {
                Focus::EnterSafetyNetToken => (
                    &mut self.form_safety_net_token.value,
                    &mut self.form_safety_net_token.valid,
                    &mut self.form_safety_net_token.warning,
                ),
                Focus::EnterCosignerToken => (
                    &mut self.form_cosigner_token.value,
                    &mut self.form_cosigner_token.valid,
                    &mut self.form_cosigner_token.warning,
                ),
                _ => {
                    log::error!(
                        "SelectKeySource.on_update_token() call with focus on {:?}",
                        self.focus
                    );
                    return Task::none();
                }
            };
            *value = token.clone();

            if keys::token::Token::from_str(&token).is_ok() {
                // We check if the token has already been fetched and saved regardless of its kind
                *warning = if self
                    .keys
                    .iter()
                    .any(|(_, (_, k))| k.source.token() == Some(&token))
                {
                    Some(crate::t!("installer-duplicate-token"))
                } else {
                    None
                };
                *valid = token.is_empty() || warning.is_none();
                if !*valid {
                    return Task::none();
                }
            } else {
                *valid = value.is_empty();
                *warning = if !*valid {
                    Some(crate::t!("installer-invalid-token"))
                } else {
                    None
                };
                return Task::none();
            }
            value.clone()
        };
        self.fetch_provider(value)
    }
    fn on_paste_token(&mut self) -> Task<Message> {
        clipboard::read().map(|t| {
            Self::route(match t {
                Some(token) => SelectKeySourceMessage::Token(token),
                None => SelectKeySourceMessage::None,
            })
        })
    }
    fn on_update_alias(&mut self, alias: String) -> Task<Message> {
        // We do not allow editing of existing key
        if let SelectedKey::Existing(_) = self.selected_key {
            tracing::error!(
                "SelectKeySource::on_update_alias(): alias of existing key cannot be edited"
            );
            return Task::none();
        }
        // Talia: nor the fixed label of one of ours (decided 2026-12-01).
        if self
            .selected_key
            .fingerprint()
            .and_then(|fg| our_fixed_name(&self.ours, fg))
            .is_some()
        {
            return Task::none();
        }
        self.form_alias.warning = None;
        self.form_alias.valid = true;

        if let Some(fg) = match &self.selected_key {
            SelectedKey::None => None,
            SelectedKey::Existing(fg) => Some(*fg),
            SelectedKey::New(k) => Some(k.fingerprint),
        } {
            if alias_already_exists(&alias, fg, &self.keys) {
                self.form_alias.warning = Some(crate::t!("installer-key-alias-already-used"));
                self.form_alias.valid = false;
            }
        }

        if alias.chars().count() <= MAX_ALIAS_LEN {
            self.form_alias.value = alias;
        }
        Task::none()
    }
    fn on_account(&mut self, index: ChildNumber) -> Task<Message> {
        self.form_account = Some(index);
        match self.focus {
            Focus::Device(fg) => Task::done(Self::route(SelectKeySourceMessage::FetchFromDevice(
                fg, index,
            ))),
            Focus::GenerateHotKey => self.on_fetch_from_hotsigner(index),
            _ => Task::none(),
        }
    }
    fn on_next(&mut self) -> Task<Message> {
        if !self.processing {
            match self.step {
                Step::Select => {
                    if let SelectedKey::Existing(_) = &self.selected_key {
                        return Task::done(Message::DefineDescriptor(
                            message::DefineDescriptor::KeysEdited(
                                self.actual_path.coordinates.clone(),
                                self.selected_key.clone(),
                            ),
                        ));
                    } else {
                        self.step = Step::Details;
                    }
                }
                Step::Details => {
                    if !self.form_alias.value.is_empty() {
                        if let SelectedKey::New(k) = &mut self.selected_key {
                            k.name = self.form_alias.value.clone();
                        }
                        return Task::done(Message::DefineDescriptor(
                            message::DefineDescriptor::KeysEdited(
                                self.actual_path.coordinates.clone(),
                                self.selected_key.clone(),
                            ),
                        ));
                    }
                }
            }
        }
        Task::none()
    }
    /// Focus the alias input if the modal is on the details step.
    fn focus_alias(&self) -> Task<Message> {
        if self.step == Step::Details {
            text_input::focus(ALIAS_INPUT_ID)
        } else {
            Task::none()
        }
    }
    fn on_previous(&mut self) -> Task<Message> {
        if self.step == Step::Details {
            self.step = Step::Select;
            self.focus = Focus::None;

            self.form_safety_net_token.value = "".to_string();
            self.form_safety_net_token.valid = true;
            self.form_safety_net_token.warning = None;

            self.form_xpub.value = "".to_string();
            self.form_xpub.valid = true;
            self.form_xpub.warning = None;
        }
        Task::none()
    }
    fn on_import_message(&mut self, msg: ImportExportMessage) -> Task<Message> {
        match msg {
            ImportExportMessage::Close => {
                if self.modal.is_some() {
                    self.modal = None;
                }
            }
            ImportExportMessage::Xpub(xpub_str) => {
                if self.modal.is_some() {
                    self.modal = None;
                    return Task::perform(async move { xpub_str }, |xpub_str| {
                        Self::route(SelectKeySourceMessage::Xpub(xpub_str))
                    });
                }
            }
            m => {
                if let Some(modal) = self.modal.as_mut() {
                    return modal.update(m);
                }
            }
        }
        Task::none()
    }
    fn on_collapse(&mut self, collapse: bool) -> Task<Message> {
        self.options_collapsed = collapse;
        Task::none()
    }
    fn on_retry(&mut self) -> Task<Message> {
        self.details_error = None;
        let account = self
            .form_account
            .unwrap_or(ChildNumber::from_hardened_idx(0).expect("hardcoded"));
        match self.focus {
            Focus::Device(fg) => Task::done(Self::route(SelectKeySourceMessage::FetchFromDevice(
                fg, account,
            ))),
            Focus::GenerateHotKey => Task::done(Self::route(
                SelectKeySourceMessage::FetchFromHotSigner(account),
            )),
            _ => Task::none(),
        }
    }
    fn main_view(&self, hws: Vec<DetectedHw>) -> Element<'_, Message> {
        let only_safety_net = self.actual_path.manual_only
            || (self.actual_path.token_kind.contains(&KeyKind::SafetyNet)
                && self.actual_path.token_kind.len() == 1);

        let no_devices = (hws.is_empty() && self.keys.is_empty() && !only_safety_net)
            .then_some(self.view_no_devices());

        let devices = ((!hws.is_empty() || !self.keys.is_empty()) && !only_safety_net)
            .then_some(self.view_signing_devices(&hws));

        // A key whose device is plugged in is listed once, by its device.
        let shown: Vec<Fingerprint> = hws
            .iter()
            .filter(|device| device.5.is_some())
            .filter_map(|device| device.1)
            .collect();
        let keys = (!only_safety_net && self.keys.keys().any(|fg| !shown.contains(fg)))
            .then(|| self.view_keys(&shown));

        let scrollable_content = column![
            no_devices,
            devices,
            keys,
            self.view_our_key(),
            self.view_other_options()
        ]
        .spacing(10)
        .align_x(Horizontal::Center)
        .width(modal::BTN_W);
        let scrollable = liana_ui::component::scrollable::vertical_thin(scrollable_content);

        liana_ui::component::modal::modal_view(
            Some(crate::t!("installer-select-key-source")),
            None,
            Some(Message::Close),
            modal::ModalWidth::XL,
            scrollable,
        )
    }
    fn details_view(&self) -> Element<'_, Message> {
        let apply = match (
            &self.selected_key,
            !self.processing && self.form_alias.valid && !self.form_alias.value.is_empty(),
        ) {
            (SelectedKey::None, _) => None,
            (_, true) => Some(Self::route(SelectKeySourceMessage::Next)),
            _ => None,
        };
        let fingerprint = match self.focus {
            Focus::Key(fg) | Focus::Device(fg) => fg,
            Focus::GenerateHotKey => self.hot_signer.lock().expect("poisoned").fingerprint(),
            _ => match &self.selected_key {
                SelectedKey::Existing(fg) => *fg,
                SelectedKey::New(key) => key.fingerprint,
                SelectedKey::None => unreachable!(),
            },
        };
        let header = modal::header(
            None::<String>,
            Some(Self::route(SelectKeySourceMessage::Previous)),
            Some(Message::Close),
        );

        let accounts: Vec<_> = (0..modal::LIANA_ACCOUNTS)
            .map(|i| {
                modal::Account::new(
                    ChildNumber::from_hardened_idx(i).expect("hardcoded"),
                    fingerprint,
                )
            })
            .collect();
        let child = self
            .form_account
            .unwrap_or(ChildNumber::Hardened { index: 0 });
        let account = modal::Account::new(child, fingerprint);

        let pick_enabled = !self.processing && matches!(self.focus, Focus::Device(_));

        let pick_account: Container<_> = if pick_enabled {
            container(pick_list::pick_list(
                accounts,
                Some(account.clone()),
                move |a| Self::route(SelectKeySourceMessage::Account(a.index)),
            ))
        } else {
            container(p1_regular(account.to_string()))
        };
        let edit_account = matches!(self.focus, Focus::Device(_));

        let pick_account = edit_account.then_some(pick_account);

        details_view(
            header,
            pick_account,
            &self.form_alias,
            self.details_error.clone(),
            Some(|s| Self::route(SelectKeySourceMessage::Alias(s))),
            apply,
            Some(Self::route(SelectKeySourceMessage::Retry)),
            None,
        )
    }
    /// Talia: the model first: every supported device, then how to
    /// start the one picked (decided 2026-11-30).
    fn view_no_devices(&self) -> Element<'_, Message> {
        crate::view::device::ask(
            self.picked_device,
            &liana_ui::component::device::MODELS,
            crate::t!("devices-which-add"),
            liana_ui::component::device::Job::Key,
            self.device_facts(),
            Message::Device,
            // A Krux shows its key as a code: the camera reads it like a
            // pasted key.
            Some(
                self.krux
                    .view(
                        // The Krux drawn from its seed to its key's code,
                        // set to the account this vault takes: SegWit, as
                        // every new vault is (decided 2026-12-07).
                        Some((
                            liana_ui::component::device::art::Screen::Key,
                            liana_ui::component::device::Facts {
                                taproot: Some(false),
                                ..self.device_facts()
                            },
                        )),
                        crate::talia_krux::key_steps(self.network),
                        None,
                        Some(crate::t!("krux-scan-key")),
                    )
                    .map(Message::Krux),
            ),
        )
    }
    /// What the camera read off a Krux: its key with its fingerprint and
    /// path, taken as a pasted key is, or the reason it is not.
    fn on_krux_key(&mut self, read: crate::talia_krux::Read) -> Task<Message> {
        let key = match &read {
            crate::talia_krux::Read::Text(text) => crate::talia_krux::parse_key(text),
            crate::talia_krux::Read::Bytes(_) => None,
        }
        .and_then(|text| match DescriptorPublicKey::from_str(&text) {
            Ok(DescriptorPublicKey::XPub(key)) => Some(key),
            _ => None,
        });
        let Some((key, fingerprint)) =
            key.and_then(|key| Some((key.clone(), key.origin.as_ref()?.0)))
        else {
            self.krux.refuse(crate::t!("krux-not-a-key"));
            return Task::none();
        };
        let network = if self.network == Network::Bitcoin {
            Network::Bitcoin
        } else {
            Network::Testnet
        };
        if key.xkey.network != network.into() {
            self.krux.refuse(crate::t!("installer-xpub-wrong-network"));
            return Task::none();
        }
        if !origin_fits(&key) {
            self.krux
                .refuse(crate::t!("installer-xpub-origin-mismatch"));
            return Task::none();
        }
        if self.keys.contains_key(&fingerprint) || self.xpub_in_vault(&key.xkey) {
            self.krux.refuse(crate::t!("installer-key-already-used"));
            return Task::none();
        }
        if self.ours_by_hand(fingerprint) {
            self.krux.refuse(crate::t!("installer-talia-ours-by-hand"));
            return Task::none();
        }
        self.krux.done();
        Task::batch([
            self.xpub_valid(fingerprint, key),
            Task::done(Message::KeyDevice(
                fingerprint,
                liana_ui::component::device::Model::Krux,
            )),
        ])
    }
    fn device_facts(&self) -> liana_ui::component::device::Facts {
        liana_ui::component::device::Facts {
            testnet: crate::view::device::testnet(self.network),
            ..Default::default()
        }
    }
    fn view_signing_devices(&self, hws: &[DetectedHw]) -> Element<'_, Message> {
        use crate::view::device::Message as Answer;
        let link = |label: String, answer: Answer| {
            liana_ui::component::button::btn_text_link(label, Some(Message::Device(answer)))
        };
        // No model picked yet, or its device is not plugged in: which
        // device, then its steps.
        if hws.is_empty() {
            return column![self.view_no_devices()]
                .spacing(5)
                .width(modal::BTN_W)
                .into();
        }
        let mut col = column![p1_bold(crate::t!("installer-detected-hardware"))]
            .spacing(5)
            .align_x(Alignment::Center)
            .width(modal::BTN_W);
        for hw in hws {
            col = col.push(self.widget_signing_device(hw));
        }
        col.push(link(crate::t!("devices-another"), Answer::Another))
            .into()
    }
    fn view_keys(&self, shown: &[Fingerprint]) -> Element<'_, Message> {
        let keys = self.already_used_keys();
        let mut col = column![p1_bold(crate::t!("installer-already-used-sources"))].spacing(5);
        for key in keys.into_iter().filter(|key| !shown.contains(&key.2)) {
            col = col.push(self.widget_key(key));
        }
        col.into()
    }
    fn safety_net_enabled(&self) -> bool {
        self.actual_path.token_kind.contains(&KeyKind::SafetyNet)
    }
    fn cosigner_enabled(&self) -> bool {
        self.actual_path.token_kind.contains(&KeyKind::Cosigner)
    }
    /// "21st Capital co-signer" / "21st Capital Rescue Key": closes this window
    /// and opens our website, which sends the key back.
    fn view_our_key(&self) -> Option<Element<'_, Message>> {
        let offer = self.actual_path.ours?;
        let (path, index) = *self.actual_path.coordinates.first()?;
        let label = match offer {
            OurKeyOffer::Cosigner => crate::t!("installer-talia-cosigner"),
            OurKeyOffer::Rescue => crate::t!("installer-talia-rescue-key"),
        };
        let msg = Message::DefineDescriptor(message::DefineDescriptor::Talia(
            message::TaliaMessage::OurKey(path, index),
        ));
        Some(modal::our_key_entry(
            label,
            crate::t!("installer-talia-our-key-help"),
            Some(move || msg.clone()),
        ))
    }
    fn view_other_options(&self) -> Element<'_, Message> {
        let import_xpub_error = self.import_xpub_error.clone();
        // No "Taproot selected" note: every new vault is SegWit (decided
        // 2026-12-07).
        let taproot_note = false;
        let safety_net_token = self.safety_net_enabled().then(|| {
            modal::safety_net_token_entry(
                self.focus == Focus::EnterSafetyNetToken,
                &self.form_safety_net_token,
                Some(|token| Self::route(SelectKeySourceMessage::Token(token))),
                Some(|| Self::route(SelectKeySourceMessage::PasteToken)),
                || Self::route(SelectKeySourceMessage::SelectEnterSafetyNetToken),
            )
        });

        let cosigner_token = self.cosigner_enabled().then(|| {
            modal::cosigner_token_entry(
                self.focus == Focus::EnterCosignerToken,
                &self.form_cosigner_token,
                Some(|token| Self::route(SelectKeySourceMessage::Token(token))),
                Some(|| Self::route(SelectKeySourceMessage::PasteToken)),
                || Self::route(SelectKeySourceMessage::SelectEnterCosignerToken),
            )
        });

        let paste_xpub = safety_net_token.is_none().then(|| {
            modal::paste_xpub_entry(
                self.focus == Focus::EnterXpub,
                self.network,
                &self.form_xpub,
                taproot_note,
                Some(|xpub| Self::route(SelectKeySourceMessage::Xpub(xpub))),
                Some(|| Self::route(SelectKeySourceMessage::PasteXpub)),
                || Self::route(SelectKeySourceMessage::SelectEnterXpub),
            )
        });

        let collapsed =
            self.options_collapsed || safety_net_token.is_some() || self.actual_path.manual_only;

        let option_section = modal::optional_section(
            collapsed,
            crate::t!("common-other-options"),
            || Self::route(SelectKeySourceMessage::Collapse(true)),
            || Self::route(SelectKeySourceMessage::Collapse(false)),
        );

        let hot_signer_fg = self.hot_signer.lock().expect("poisoned").fingerprint();
        // Talia: a key kept on this computer is offered on the test network
        // only (decided 2026-12-01).
        let hot_signer = (!self.keys.contains_key(&hot_signer_fg)
            && safety_net_token.is_none()
            && !self.actual_path.manual_only
            && crate::signer::hot_keys_allowed(self.network))
        .then(|| {
            modal::generate_hot_key_entry(Some(|| {
                Self::route(SelectKeySourceMessage::SelectGenerateHotKey)
            }))
        });

        let load_key = safety_net_token.is_none().then(|| {
            modal::import_xpub_entry(
                import_xpub_error,
                taproot_note,
                Some(|| Self::route(SelectKeySourceMessage::SelectLoadXpub)),
            )
        });

        let mut col = Column::new()
            .push(option_section)
            .spacing(modal::V_SPACING)
            .width(modal::BTN_W);
        if collapsed {
            col = col
                .push_maybe(load_key)
                .push_maybe(paste_xpub)
                .push_maybe(hot_signer)
                .push_maybe(cosigner_token)
                .push_maybe(safety_net_token);
        }
        col.into()
    }
    fn widget_signing_device(&self, device: &DetectedHw) -> Element<'_, Message> {
        let alias = device.0.clone();
        let fg = device.1;
        let state = &device.2;
        let mut enabled = true;
        let message = match state {
            HwState::Locked { pairing_code } => Some(match pairing_code {
                Some(code) => crate::t!("decrypt-pairing-code", code = code),
                None => crate::t!("device-unlock"),
            }),
            HwState::Unsupported(ur) => {
                enabled = false;
                match ur {
                    // Talia: the version named is the first that works,
                    // and a Ledger's is its Bitcoin app's (decided
                    // 2026-11-30): it read "upgrade to version > 2.1.0".
                    UnsupportedReason::Version {
                        minimal_supported_version,
                    } => {
                        enabled = true;
                        let ledger = device.3.map(|model| model.brand())
                            == Some(liana_ui::component::device::Brand::Ledger);
                        Some(crate::hw::outdated_text(ledger, minimal_supported_version))
                    }
                    UnsupportedReason::Method(m) => {
                        Some(crate::t!("installer-device-method-unsupported", method = m))
                    }
                    UnsupportedReason::NotPartOfWallet(_) => None, // unreachable
                    UnsupportedReason::WrongNetwork => {
                        Some(crate::t!("installer-device-wrong-network"))
                    }
                    UnsupportedReason::AppIsNotOpen => Some(crate::t!("device-open-app")),
                    UnsupportedReason::DeviceLocked => Some(crate::t!("device-unlock")),
                    // Talia: another program holds it (decided 2026-12-01).
                    UnsupportedReason::InUse => Some(crate::t!(
                        "device-in-use-info",
                        device = device
                            .3
                            .map(|model| model.brand().name().to_string())
                            .unwrap_or_else(|| alias.clone())
                    )),
                }
            }
            HwState::Supported => None,
        };
        enabled = enabled && fg.is_some();

        let mut msg = None;
        if enabled {
            if let Some(fg) = fg {
                msg = Some(Self::route(SelectKeySourceMessage::SelectDevice(fg)));
            }
        }
        // Talia: a device whose key is already in this vault says so, and
        // pressing it takes that same key again for this slot, as its row
        // under "Already used sources" did; not when the key is already on
        // this very path (decided 2026-11-30).
        let message = match (&device.5, fg) {
            (Some(name), Some(fg)) => {
                let free = self
                    .already_used_keys()
                    .into_iter()
                    .any(|key| key.2 == fg && key.3);
                msg = free.then(|| Self::route(SelectKeySourceMessage::SelectKey(fg)));
                Some(crate::t!(
                    "installer-device-key-in-vault",
                    name = name.clone()
                ))
            }
            _ => message,
        };
        // Talia: the device as it stands, its drawing on the page the device
        // is on and its steps ticked that far; under it its row, once it
        // has started and can be picked (decided 2026-11-30).
        let card = device.4.zip(device.3).map(|(standing, model)| {
            let code = match state {
                HwState::Locked { pairing_code } => pairing_code.clone(),
                _ => None,
            };
            let note = code
                .as_ref()
                .map(|code| crate::t!("device-locked-check-code", code = code.clone()));
            let mut facts = self.device_facts();
            facts.code = code;
            liana_ui::component::device::guide(
                liana_ui::component::device::Guide::new(
                    model,
                    liana_ui::component::device::Job::Key,
                    standing,
                )
                .facts(facts)
                .note(note),
            )
        });
        if card.is_some() && !matches!(state, HwState::Supported) {
            return column![card].into();
        }
        let row: Element<'_, Message> = {
            let fingerprint = fg.map(|fg| format!("#{fg}"));
            modal::key_entry_marked(
                liana_ui::component::device::mark(device.3, !matches!(state, HwState::Supported)),
                alias,
                fingerprint,
                None::<String>,
                None,
                message,
                msg,
            )
        };
        column![card, row].spacing(5).into()
    }
    fn widget_key(
        &self,
        key: (
            KeySource,
            String, /* alias */
            Fingerprint,
            bool, /* available */
        ),
    ) -> Element<'_, Message> {
        let (source, alias, fg, available) = key;
        let kind = match source {
            KeySource::Device(..) => KeySourceKind::Device,
            KeySource::HotSigner => KeySourceKind::HotKey,
            KeySource::Manual => KeySourceKind::Imported,
            KeySource::Token(..) => KeySourceKind::Token,
        };
        let message = if let KeySource::Token(kind, _) = source {
            if !self.actual_path.token_kind.contains(&kind) {
                Some(crate::t!("installer-token-type-disallowed"))
            } else {
                None
            }
        } else {
            (!available).then_some(crate::t!("installer-key-already-used-in-path"))
        };
        let fg_str = format!("#{fg}");
        let on_press = message
            .is_none()
            .then_some(Self::route(SelectKeySourceMessage::SelectKey(fg)));
        modal::key_entry(
            kind,
            alias,
            Some(fg_str),
            None::<String>,
            None,
            message,
            on_press,
        )
    }
}

impl super::DescriptorEditModal for SelectKeySource {
    fn processing(&self) -> bool {
        self.processing
    }
    fn update(&mut self, hws: &mut HardwareWallets, message: Message) -> Task<Message> {
        // step back if selected device disconnected
        if self.step == Step::Details {
            if let Focus::Device(fg) = self.focus {
                if !hws.list.iter().any(|d| d.fingerprint() == Some(fg)) {
                    self.step = Step::Select;
                    self.focus = Focus::None;
                    self.selected_key = SelectedKey::None;
                }
            }
        }
        match message {
            Message::Device(answer) => {
                self.picked_device.update(answer);
                // Back at the list: the next device picked is taken anew.
                if answer == crate::view::device::Message::Another {
                    self.auto_picked.clear();
                }
                // The model is known: its device may already be ready.
                self.auto_pick(hws)
            }
            Message::HardwareWalletUpdate => self.auto_pick(hws),
            Message::Krux(message) => {
                let (task, read) = self.krux.update(message);
                let task = task.map(Message::Krux);
                match read {
                    None => task,
                    Some(read) => Task::batch([task, self.on_krux_key(read)]),
                }
            }
            Message::ImportExport(ImportExportMessage::Close) => {
                self.modal = None;
                if self.step == Step::Select {
                    self.focus = Focus::None;
                }
                Task::none()
            }
            Message::ImportExport(ImportExportMessage::Xpub(xpub)) => {
                self.modal = None;
                self.on_import_xpub(xpub)
            }
            Message::ImportExport(iem) => {
                if let Some(modal) = &mut self.modal {
                    modal.update(iem)
                } else {
                    Task::none()
                }
            }
            Message::SelectKeySource(sksm) => match sksm {
                SelectKeySourceMessage::SelectDevice(fingerprint) => {
                    self.on_select_device(fingerprint)
                }
                SelectKeySourceMessage::FetchFromDevice(fingerprint, account) => {
                    self.on_fetch_from_device(fingerprint, account, hws)
                }
                SelectKeySourceMessage::SelectKey(fingerprint) => self.on_select_key(fingerprint),
                SelectKeySourceMessage::SelectLoadXpub => self.on_select_load_xpub(),
                SelectKeySourceMessage::LoadKey(key) => self.on_load_key(key),
                SelectKeySourceMessage::SelectEnterXpub => self.on_select_enter_xpub(),
                SelectKeySourceMessage::PasteXpub => self.on_paste_xpub(),
                SelectKeySourceMessage::Xpub(xpub) => self.on_update_xpub(xpub),
                SelectKeySourceMessage::SelectGenerateHotKey => self.on_select_generate_hot_key(),
                SelectKeySourceMessage::FetchFromHotSigner(account) => {
                    self.on_fetch_from_hotsigner(account)
                }
                SelectKeySourceMessage::SelectEnterCosignerToken => {
                    self.on_select_enter_cosigner_token()
                }
                SelectKeySourceMessage::SelectEnterSafetyNetToken => {
                    self.on_select_enter_safety_net_token()
                }
                SelectKeySourceMessage::PasteToken => self.on_paste_token(),
                SelectKeySourceMessage::Token(token) => self.on_update_token(token),
                SelectKeySourceMessage::Next => {
                    let next = self.on_next();
                    Task::batch([next, self.focus_alias()])
                }
                SelectKeySourceMessage::Previous => self.on_previous(),
                SelectKeySourceMessage::Alias(alias) => self.on_update_alias(alias),
                SelectKeySourceMessage::ImportExport(msg) => self.on_import_message(msg),
                SelectKeySourceMessage::Account(index) => self.on_account(index),
                SelectKeySourceMessage::ProviderKey(key) => self.on_provider_key(key),
                SelectKeySourceMessage::Collapse(collapse) => self.on_collapse(collapse),
                SelectKeySourceMessage::Retry => self.on_retry(),
                SelectKeySourceMessage::None => Task::none(),
            },
            _ => Task::none(),
        }
    }
    fn subscription(&self, hws: &HardwareWallets) -> Subscription<Message> {
        let hw = hws.refresh().map(Message::HardwareWallets);
        // The camera, only while it reads a Krux's key.
        let hw = if self.picked_device.model.is_some_and(|model| model.by_qr()) {
            Subscription::batch([hw, self.krux.subscription().map(Message::Krux)])
        } else {
            hw
        };
        if let Some(modal) = self.modal.as_ref() {
            if let Some(sub) = modal.subscription() {
                let import = sub.map(|m| {
                    Self::route(SelectKeySourceMessage::ImportExport(
                        ImportExportMessage::Progress(m),
                    ))
                });
                return Subscription::batch(vec![hw, import]);
            }
        }
        hw
    }
    fn view<'a>(&'a self, hws: &'a HardwareWallets) -> Element<'a, Message> {
        let detected_hws = self.detected_hws(hws);
        let content = match self.step {
            Step::Select => self.main_view(detected_hws),
            Step::Details => self.details_view(),
        };
        let content = Column::new()
            .push_maybe(
                self.error
                    .clone()
                    .map(|e| card::error(crate::t!("common-error"), e)),
            )
            .push(content)
            .into();
        if let Some(modal) = &self.modal {
            modal.view(content)
        } else {
            content
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn details_view<'a, Alias>(
    header: Element<'a, Message>,
    pick_account: Option<Container<'a, Message>>,
    alias: &'a form::Value<String>,
    error: Option<String>,
    // Talia: `None` for a fixed label (21st Capital's keys), shown as text
    // (decided 2026-12-01).
    alias_msg: Option<Alias>,
    apply_msg: Option<Message>,
    retry_msg: Option<Message>,
    replace_message: Option<Message>,
) -> Element<'a, Message>
where
    Alias: 'static + Fn(String) -> Message,
{
    let pick_account = pick_account
        .map(|pick_account| row![pick_account, Space::with_width(Length::Fill)].spacing(5));
    let info = crate::t!("installer-switch-account-help");

    let submit = error.is_none().then(|| apply_msg.clone()).flatten();
    let error = error
        .as_deref()
        .map(|e| p1_regular(e).style(liana_ui::theme::text::warning));

    let spacer = replace_message.is_some().then_some(Space::with_width(10));
    let replace_btn = replace_message.map(|m| {
        let mut btn = button::secondary(None, crate::t!("btn-replace"));
        if alias.valid {
            btn = btn.on_press(m);
        }
        btn
    });

    let btn_row = if error.is_none() {
        Row::new()
            .push(Space::with_width(Length::Fill))
            .push_maybe(replace_btn)
            .push_maybe(spacer)
            .push(button::primary(None, crate::t!("btn-apply")).on_press_maybe(apply_msg))
    } else if let Some(retry_msg) = retry_msg {
        row![
            Space::with_width(Length::Fill),
            button::primary(None, crate::t!("btn-retry")).on_press(retry_msg),
            button::secondary(None, crate::t!("btn-apply"))
        ]
        .spacing(5)
        .align_y(Vertical::Center)
    } else {
        Row::new()
            .push(Space::with_width(Length::Fill))
            .push_maybe(replace_btn)
            .push_maybe(spacer)
            .push(button::primary(None, crate::t!("btn-apply")))
    };
    let column = Column::new()
        .spacing(5)
        .push(header)
        .push(row![
            p1_bold(crate::t!("installer-key-name-alias")),
            Space::with_width(Length::Fill)
        ])
        .push(alias_msg.is_some().then(|| {
            row![
                p1_regular(crate::t!("installer-key-name-help")),
                Space::with_width(Length::Fill)
            ]
        }))
        .push(match alias_msg {
            Some(alias_msg) => container(
                form::Form::new(
                    &crate::t!("installer-key-alias-placeholder"),
                    alias,
                    alias_msg,
                )
                .padding(10)
                .id(ALIAS_INPUT_ID)
                .on_submit_maybe(submit),
            )
            .width(300),
            None => container(p1_regular(alias.value.clone())).width(300),
        })
        .push(Space::with_height(10))
        .push_maybe(if pick_account.is_some() {
            Some(
                row![
                    p1_bold(crate::t!("installer-key-path-account")),
                    tooltip(info)
                ]
                .align_y(Vertical::Center),
            )
        } else {
            None
        })
        .push_maybe(pick_account)
        .push_maybe(error)
        .push(btn_row)
        .width(410);
    card::modal(column).into()
}

#[derive(Debug, Clone)]
pub enum EditKeyAliasMessage {
    Alias(String),
    Save,
    Replace,
    DoReplace {
        path_kind: PathKind,
        coordinates: Vec<(usize, usize)>,
    },
    Close,
}

pub struct EditKeyAlias {
    keys: HashMap<Fingerprint, (Vec<(usize, usize)>, Key)>,
    fingerprint: Fingerprint,
    form_alias: form::Value<String>,
    path_kind: PathKind,
    coordinates: Vec<(usize, usize)>,
    /// Talia: one of 21st Capital's keys: its label is read, never edited
    /// (decided 2026-12-01).
    fixed: bool,
}

impl EditKeyAlias {
    pub fn new(
        keys: HashMap<Fingerprint, (Vec<(usize, usize)>, Key)>,
        fingerprint: Fingerprint,
        alias: String,
        path_kind: PathKind,
        coordinates: Vec<(usize, usize)>,
    ) -> Self {
        let fixed = our_fixed_name(
            &crate::app::talia_cosign::our_keys_or_kept(None),
            fingerprint,
        );
        let form_alias = form::Value {
            value: fixed.clone().unwrap_or(alias),
            warning: None,
            valid: true,
        };
        Self {
            keys,
            fingerprint,
            form_alias,
            path_kind,
            coordinates,
            fixed: fixed.is_some(),
        }
    }
}

impl super::DescriptorEditModal for EditKeyAlias {
    fn update(&mut self, _hws: &mut HardwareWallets, message: Message) -> Task<Message> {
        if let Message::EditKeyAlias(msg) = message {
            match msg {
                EditKeyAliasMessage::Alias(_) | EditKeyAliasMessage::Save if self.fixed => {}
                EditKeyAliasMessage::Alias(alias) => {
                    self.form_alias.warning = None;
                    self.form_alias.valid = true;

                    if alias_already_exists(&alias, self.fingerprint, &self.keys) {
                        self.form_alias.warning =
                            Some(crate::t!("installer-key-alias-already-used"));
                        self.form_alias.valid = false;
                    }
                    if alias.chars().count() <= MAX_ALIAS_LEN {
                        self.form_alias.value = alias
                    }
                }
                EditKeyAliasMessage::Save => {
                    return Task::done(Message::DefineDescriptor(
                        message::DefineDescriptor::AliasEdited(
                            self.fingerprint,
                            self.form_alias.value.clone(),
                        ),
                    ))
                }
                EditKeyAliasMessage::Replace => {
                    return Task::done(Message::EditKeyAlias(EditKeyAliasMessage::DoReplace {
                        path_kind: self.path_kind,
                        coordinates: self.coordinates.clone(),
                    }))
                }
                EditKeyAliasMessage::DoReplace { .. } | EditKeyAliasMessage::Close => { /* unreachable  */
                }
            }
        }
        Task::none()
    }

    fn view<'a>(&'a self, _hws: &'a HardwareWallets) -> Element<'a, Message> {
        let header = modal::header(None::<String>, None, Some(Message::Close));
        let apply = (!self.fixed && self.form_alias.valid && !self.form_alias.value.is_empty())
            .then(|| Message::EditKeyAlias(EditKeyAliasMessage::Save));
        details_view(
            header,
            None,
            &self.form_alias,
            None,
            (!self.fixed).then_some(|s| Message::EditKeyAlias(EditKeyAliasMessage::Alias(s))),
            apply,
            None,
            Some(Message::EditKeyAlias(EditKeyAliasMessage::Replace)),
        )
    }
}

#[allow(clippy::type_complexity)]
fn alias_already_exists(
    alias: &str,
    fingerprint: Fingerprint,
    keys: &HashMap<Fingerprint, (Vec<(usize, usize)>, Key)>,
) -> bool {
    for (fg, (_, key)) in keys {
        if *fg != fingerprint && alias == key.name {
            return true;
        }
    }
    false
}

/// LIANA_STANDARD_PATH: m/48'/0'/0'/2';
/// LIANA_TESTNET_STANDARD_PATH: m/48'/1'/0'/2';
pub async fn get_extended_pubkey(
    hw: std::sync::Arc<dyn async_hwi::HWI + Send + Sync>,
    fingerprint: Fingerprint,
    network: Network,
    account: ChildNumber,
) -> Result<DescriptorPublicKey, Error> {
    let derivation_path = derivation_path(network, account);
    let xkey = hw
        .get_extended_pubkey(&derivation_path)
        .await
        .map_err(Error::from)?;
    Ok(DescriptorPublicKey::XPub(DescriptorXKey {
        origin: Some((fingerprint, derivation_path)),
        derivation_path: DerivationPath::master(),
        wildcard: Wildcard::None,
        xkey,
    }))
}

#[cfg(test)]
mod auto_pick_tests {
    use super::*;
    use async_hwi::{AddressScript, Error as HWIError, HWI};
    use liana::miniscript::bitcoin::Psbt;

    #[derive(Debug)]
    struct Device;

    #[async_trait::async_trait]
    impl HWI for Device {
        fn device_kind(&self) -> DeviceKind {
            DeviceKind::BitBox02
        }
        async fn get_version(&self) -> Result<Version, HWIError> {
            unimplemented!()
        }
        async fn get_master_fingerprint(&self) -> Result<Fingerprint, HWIError> {
            unimplemented!()
        }
        async fn get_extended_pubkey(&self, _path: &DerivationPath) -> Result<Xpub, HWIError> {
            unimplemented!()
        }
        async fn register_wallet(
            &self,
            _name: &str,
            _policy: &str,
        ) -> Result<Option<[u8; 32]>, HWIError> {
            unimplemented!()
        }
        async fn is_wallet_registered(&self, _name: &str, _policy: &str) -> Result<bool, HWIError> {
            unimplemented!()
        }
        async fn display_address(&self, _script: &AddressScript) -> Result<(), HWIError> {
            unimplemented!()
        }
        async fn sign_tx(&self, _tx: &mut Psbt) -> Result<(), HWIError> {
            unimplemented!()
        }
    }

    fn ready(fp: &str) -> HardwareWallet {
        HardwareWallet::Supported {
            id: fp.to_string(),
            device: Arc::new(Device),
            kind: DeviceKind::BitBox02,
            fingerprint: Fingerprint::from_str(fp).unwrap(),
            version: None,
            registered: None,
            alias: None,
        }
    }

    fn window(manual_only: bool) -> SelectKeySource {
        SelectKeySource::new(
            Network::Testnet4,
            PathData {
                coordinates: vec![(0, 0)],
                keys: vec![],
                token_kind: vec![],
                ours: None,
                manual_only,
            },
            HashMap::new(),
            HashMap::new(),
            Arc::new(Mutex::new(Signer::generate(Network::Testnet4).unwrap())),
        )
    }

    fn hws(list: Vec<HardwareWallet>) -> HardwareWallets {
        let mut hws = HardwareWallets::new(
            crate::dir::LianaDirectory::new(std::path::PathBuf::from("/")),
            Network::Testnet4,
        );
        hws.list = list;
        hws
    }

    /// A Ledger Flex, by the product id its id ends with.
    fn ledger(fp: &str) -> HardwareWallet {
        HardwareWallet::Supported {
            id: format!("{fp}-28689"),
            device: Arc::new(Device),
            kind: DeviceKind::Ledger,
            fingerprint: Fingerprint::from_str(fp).unwrap(),
            version: None,
            registered: None,
            alias: None,
        }
    }

    fn pick(window: &mut SelectKeySource, model: liana_ui::component::device::Model) {
        window
            .picked_device
            .update(crate::view::device::Message::Pick(model));
    }

    /// What a task yields, the messages it would send at once.
    async fn yields(task: Task<Message>) -> Vec<Message> {
        use iced::futures::StreamExt;
        let mut out = Vec::new();
        if let Some(mut stream) = iced_runtime::task::into_stream(task) {
            while let Some(action) = stream.next().await {
                if let iced_runtime::Action::Output(message) = action {
                    out.push(message);
                }
            }
        }
        out
    }

    /// Talia: our co-signer's key pasted takes its fixed label and goes in
    /// at once: no label is asked, and none can be typed over it (decided
    /// 2026-12-01). A client's key pasted is still asked for one.
    #[tokio::test]
    async fn our_cosigner_pasted_takes_its_fixed_label() {
        let xpub = "[f714c228/48'/1'/0'/2']tpubDEwJnTwfKoMvu8AXXBPydBVWDpzNP5tatjjZ56q4TQioGL7iL9xzTbMoCCQ3tfGihtff7vtR4xsjcRuhZ7HWARVAkGZ1HZcpBhVdou76k7j";
        let cosigner = Fingerprint::from_str("f714c228").unwrap();
        let fixed = crate::t!("installer-talia-cosigner");

        let mut ours = window(false);
        ours.ours = Some((vec![cosigner], None));
        let sent = yields(ours.on_update_xpub(xpub.to_string())).await;
        let [Message::DefineDescriptor(message::DefineDescriptor::KeysEdited(_, key))] =
            sent.as_slice()
        else {
            panic!(
                "our key goes in at once, without its label asked: {:?}",
                sent
            );
        };
        assert!(matches!(key, SelectedKey::New(k) if k.name == fixed));
        let _ = ours.on_update_alias("My co-signer".into());
        assert_eq!(ours.form_alias.value, fixed);

        // The client's own key: the label is asked first.
        let mut client = window(false);
        client.ours = Some((vec![Fingerprint::from_str("aabbccdd").unwrap()], None));
        let sent = yields(client.on_update_xpub(xpub.to_string())).await;
        assert!(!sent.iter().any(|m| matches!(
            m,
            Message::DefineDescriptor(message::DefineDescriptor::KeysEdited(..))
        )));
        assert!(client.step == Step::Details);
        assert_eq!(client.form_alias.value, "");
    }

    /// The model comes first (decided 2026-11-30): with a device plugged
    /// in the window still opens on the list, and nothing is shown or
    /// taken until the client has picked a model.
    #[test]
    fn the_list_shows_with_a_device_plugged_in() {
        let mut window = window(false);
        let hws = hws(vec![ready("4a290600"), ledger("8dfc9b34")]);
        assert!(window.detected_hws(&hws).is_empty());
        let _ = window.auto_pick(&hws);
        assert!(window.step == Step::Select);
        assert!(matches!(window.focus, Focus::None));
    }

    /// Once a model is picked its device, found and ready, is taken at
    /// once, and only once while it stays plugged in.
    #[test]
    fn only_the_picked_model_is_taken() {
        use liana_ui::component::device::Model;
        let mut window = window(false);
        let mut hws = hws(vec![ready("4a290600"), ledger("8dfc9b34")]);
        pick(&mut window, Model::BitBoxNova);
        assert_eq!(window.detected_hws(&hws).len(), 1);
        let _ = window.auto_pick(&hws);
        assert!(window.step == Step::Details);
        assert!(matches!(window.focus, Focus::Device(fp) if fp.to_string() == "4a290600"));

        // Back to the list: the same device is not taken again...
        window.step = Step::Select;
        window.focus = Focus::None;
        window.processing = false;
        let _ = window.auto_pick(&hws);
        assert!(window.step == Step::Select);
        // ...until it is plugged in anew.
        hws.list.clear();
        let _ = window.auto_pick(&hws);
        hws.list.push(ready("4a290600"));
        let _ = window.auto_pick(&hws);
        assert!(window.step == Step::Details);
    }

    /// A device of another model is passed over: not shown, not taken.
    #[test]
    fn another_model_is_ignored() {
        use liana_ui::component::device::Model;
        let mut window = window(false);
        let hws = hws(vec![ready("4a290600")]);
        pick(&mut window, Model::LedgerFlex);
        assert!(window.detected_hws(&hws).is_empty());
        let _ = window.auto_pick(&hws);
        assert!(window.step == Step::Select);
        // A Ledger of another model is not the one picked either.
        pick(&mut window, Model::LedgerNanoX);
        let ledgers = self::hws(vec![ledger("8dfc9b34")]);
        assert!(window.detected_hws(&ledgers).is_empty());
        pick(&mut window, Model::LedgerFlex);
        assert_eq!(window.detected_hws(&ledgers).len(), 1);
    }

    /// Two devices of the model picked: both show, and the client picks.
    #[test]
    fn two_devices_are_listed() {
        let mut window = window(false);
        pick(&mut window, liana_ui::component::device::Model::BitBox02);
        let hws = hws(vec![ready("4a290600"), ready("8dfc9b34")]);
        let _ = window.auto_pick(&hws);
        assert!(window.step == Step::Select);
        assert!(matches!(window.focus, Focus::None));
    }

    /// The Rescue Key's slot takes a pasted key only: no device is taken.
    #[test]
    fn a_pasted_key_only_slot_takes_no_device() {
        let mut window = window(true);
        pick(&mut window, liana_ui::component::device::Model::BitBox02);
        let hws = hws(vec![ready("4a290600")]);
        let _ = window.auto_pick(&hws);
        assert!(window.step == Step::Select);
    }

    /// A key already in this vault, on `path`.
    fn used(fp: &str) -> (Fingerprint, (Vec<(usize, usize)>, Key)) {
        let fingerprint = Fingerprint::from_str(fp).unwrap();
        let key = Key {
            source: KeySource::Device(DeviceKind::BitBox02, None),
            fingerprint,
            name: "ngcngc".to_string(),
            key: DescriptorPublicKey::from_str(&format!(
                "[{fp}/48'/1'/0'/2']tpubDEwJnTwfKoMvu8AXXBPydBVWDpzNP5tatjjZ56q4TQioGL7iL9xzTbMoCCQ3tfGihtff7vtR4xsjcRuhZ7HWARVAkGZ1HZcpBhVdou76k7j"
            ))
            .unwrap(),
            account: None,
        };
        (fingerprint, (vec![(0, 0)], key))
    }

    /// The slot of a second path, in a vault that already has a key.
    fn second_path() -> SelectKeySource {
        SelectKeySource::new(
            Network::Testnet4,
            PathData {
                coordinates: vec![(1, 0)],
                keys: vec![],
                token_kind: vec![],
                ours: None,
                manual_only: false,
            },
            HashMap::from([used("4a290600")]),
            HashMap::new(),
            Arc::new(Mutex::new(Signer::generate(Network::Testnet4).unwrap())),
        )
    }

    /// A device whose key is already in this vault: shown while it is
    /// locked AND once it answers (it used to vanish as it unlocked), with
    /// the key's name, and never taken by itself (decided 2026-11-30).
    #[test]
    fn a_device_holding_a_key_of_this_vault_stays_and_is_not_taken() {
        let mut window = second_path();
        pick(&mut window, liana_ui::component::device::Model::BitBoxNova);
        let locked = HardwareWallet::Unsupported {
            id: "bitbox-nova".to_string(),
            kind: DeviceKind::BitBox02,
            version: None,
            reason: UnsupportedReason::DeviceLocked,
        };
        let seen = window.detected_hws(&hws(vec![locked]));
        assert_eq!(seen.len(), 1);
        assert!(seen[0].5.is_none());

        let unlocked = hws(vec![ready("4a290600")]);
        let seen = window.detected_hws(&unlocked);
        assert_eq!(seen.len(), 1, "the device vanished as it unlocked");
        assert!(matches!(seen[0].2, HwState::Supported));
        assert_eq!(seen[0].5.as_deref(), Some("ngcngc"));

        // Alone and ready, and still not taken by itself.
        let _ = window.auto_pick(&unlocked);
        assert!(window.step == Step::Select);
        assert!(matches!(window.focus, Focus::None));

        // A second device with a new key is not taken either: there are
        // two to choose from.
        let both = hws(vec![ready("4a290600"), ready("8dfc9b34")]);
        let _ = window.auto_pick(&both);
        assert!(window.step == Step::Select);

        // Its key is free for this other path: pressing its row takes it.
        assert!(window
            .already_used_keys()
            .iter()
            .any(|key| key.2.to_string() == "4a290600" && key.3));
    }

    /// Talia: on Bitcoin, a key that names one of 21st Capital's seeds is
    /// refused when pasted, whoever's xpub it really is (decided
    /// 2026-12-01): only "Get my 21st Capital keys" adds ours, checked.
    #[tokio::test]
    async fn a_pasted_key_naming_our_seed_is_refused_on_bitcoin() {
        use liana::miniscript::bitcoin::{
            bip32::{DerivationPath, Xpriv},
            secp256k1::Secp256k1,
            NetworkKind,
        };
        let secp = Secp256k1::new();
        let master = Xpriv::new_master(NetworkKind::Main, &[66u8; 32]).unwrap();
        let path = DerivationPath::from_str("m/48'/0'/1234'/2'").unwrap();
        let xpub = Xpub::from_priv(&secp, &master.derive_priv(&secp, &path).unwrap());
        // Named after our rescue seed, with this computer knowing no list
        // of ours at all: the seeds built into the app are enough.
        let pasted = format!("[fdcd357b/48'/0'/1234'/2']{xpub}");
        let mut w = window(true);
        w.network = Network::Bitcoin;
        w.ours = None;
        let sent = yields(w.on_update_xpub(pasted)).await;
        assert!(sent.is_empty(), "{:?}", sent);
        assert!(!w.form_xpub.valid);
        assert_eq!(
            w.form_xpub.warning.as_deref(),
            Some(crate::t!("installer-talia-ours-by-hand").as_str())
        );
        // A key of the client's own goes in as before.
        let own = format!("[aabbccdd/48'/0'/1234'/2']{xpub}");
        let mut w = window(true);
        w.network = Network::Bitcoin;
        let sent = yields(w.on_update_xpub(own)).await;
        assert!(w.form_xpub.valid, "{:?}", sent);
    }

    /// A throwaway test seed's master key, and its key at 48'/1'/0'/2'.
    fn seed_keys(seed: u8) -> (Fingerprint, Xpub, Xpub) {
        use liana::miniscript::bitcoin::{bip32::Xpriv, secp256k1::Secp256k1, NetworkKind};
        let secp = Secp256k1::new();
        let master = Xpriv::new_master(NetworkKind::Test, &[seed; 32]).unwrap();
        let path = DerivationPath::from_str("m/48'/1'/0'/2'").unwrap();
        let account = Xpub::from_priv(&secp, &master.derive_priv(&secp, &path).unwrap());
        (
            master.fingerprint(&secp),
            Xpub::from_priv(&secp, &master),
            account,
        )
    }

    /// Talia: a pasted, loaded or scanned key whose origin does not fit the
    /// key itself (as many steps as its depth, the last one its child
    /// number) is refused, and says why (decided 2026-12-01). A key whose
    /// origin fits goes in.
    #[tokio::test]
    async fn a_key_whose_origin_does_not_fit_it_is_refused() {
        let (fingerprint, master, account) = seed_keys(9);
        assert_eq!((master.depth, account.depth), (0, 4));
        let mismatch = crate::t!("installer-xpub-origin-mismatch");
        for text in [
            // A master key labelled as if it were at 48'/1'/0'/2'.
            format!("[aabbccdd/48'/1'/0'/2']{master}"),
            // One step missing.
            format!("[{fingerprint}/48'/1'/0']{account}"),
            // The last step is not the key's own.
            format!("[{fingerprint}/48'/1'/0'/1']{account}"),
        ] {
            // Pasted.
            let mut w = window(false);
            let sent = yields(w.on_update_xpub(text.clone())).await;
            assert!(sent.is_empty(), "{}: {:?}", text, sent);
            assert!(!w.form_xpub.valid, "{}", text);
            assert_eq!(w.form_xpub.warning.as_deref(), Some(mismatch.as_str()));
            assert!(matches!(w.selected_key, SelectedKey::None));
            // Loaded from a file.
            let mut w = window(false);
            w.focus = Focus::LoadXpubFromFile;
            let sent = yields(w.on_import_xpub(text.clone())).await;
            assert!(sent.is_empty(), "{}: {:?}", text, sent);
            assert_eq!(w.import_xpub_error.as_deref(), Some(mismatch.as_str()));
            assert!(matches!(w.selected_key, SelectedKey::None));
            // Scanned off a Krux.
            let mut w = window(false);
            let _ = w.on_krux_key(crate::talia_krux::Read::Text(text.replace('\'', "h")));
            assert!(matches!(w.selected_key, SelectedKey::None), "{}", text);
        }
        // The key with its own origin goes in, however it comes.
        let good = format!("[{fingerprint}/48'/1'/0'/2']{account}");
        let mut w = window(false);
        let _ = w.on_update_xpub(good.clone());
        assert!(w.form_xpub.valid, "{:?}", w.form_xpub.warning);
        assert!(matches!(&w.selected_key, SelectedKey::New(k) if k.fingerprint == fingerprint));
        let mut w = window(false);
        let _ = w.on_krux_key(crate::talia_krux::Read::Text(good.replace('\'', "h")));
        assert!(matches!(&w.selected_key, SelectedKey::New(k) if k.fingerprint == fingerprint));
    }

    /// Talia: a key file that cannot be taken says why, as a pasted key
    /// does (decided 2026-12-01): one without its origin closed the file
    /// window and nothing happened.
    #[tokio::test]
    async fn a_key_file_without_its_origin_says_why() {
        let (fingerprint, _, account) = seed_keys(9);
        for (text, why) in [
            (
                account.to_string(),
                crate::t!("installer-xpub-origin-missing"),
            ),
            (
                format!("[{fingerprint}/48'/1'/0'/2']{account}/0/*"),
                crate::t!("installer-xpub-wrong-derivation-path"),
            ),
        ] {
            let mut w = window(false);
            w.focus = Focus::LoadXpubFromFile;
            let sent = yields(w.on_import_xpub(text.clone())).await;
            assert!(sent.is_empty(), "{}: {:?}", text, sent);
            assert_eq!(w.import_xpub_error.as_deref(), Some(why.as_str()), "{text}");
            assert!(matches!(w.selected_key, SelectedKey::None));
        }
        // With its origin it goes in.
        let mut w = window(false);
        let _ = w.on_import_xpub(format!("[{fingerprint}/48'/1'/0'/2']{account}"));
        assert_eq!(w.import_xpub_error, None);
        assert!(matches!(&w.selected_key, SelectedKey::New(k) if k.fingerprint == fingerprint));
    }

    /// Talia: an extended key already in the vault is refused under another
    /// fingerprint too, pasted, loaded or scanned (decided 2026-12-01): the
    /// same key twice made a vault that could not be built.
    #[tokio::test]
    async fn the_same_key_under_another_fingerprint_is_refused() {
        let (fingerprint, _, account) = seed_keys(9);
        let held = format!("[{fingerprint}/48'/1'/0'/2']{account}");
        let in_vault = |w: &mut SelectKeySource| {
            let key = Key {
                source: KeySource::Manual,
                fingerprint,
                name: "Mine".to_string(),
                key: DescriptorPublicKey::from_str(&held).unwrap(),
                account: None,
            };
            w.keys.insert(fingerprint, (vec![(0, 0)], key));
        };
        let again = format!("[deadbeef/48'/1'/0'/2']{account}");
        let mut w = window(false);
        in_vault(&mut w);
        let sent = yields(w.on_update_xpub(again.clone())).await;
        assert!(sent.is_empty(), "{:?}", sent);
        assert!(!w.form_xpub.valid);
        assert_eq!(
            w.form_xpub.warning.as_deref(),
            Some(crate::t!("installer-key-already-used").as_str())
        );
        let mut w = window(false);
        in_vault(&mut w);
        w.focus = Focus::LoadXpubFromFile;
        assert!(yields(w.on_import_xpub(again.clone())).await.is_empty());
        assert_eq!(
            w.import_xpub_error.as_deref(),
            Some(crate::t!("installer-imported-key-already-used").as_str())
        );
        let mut w = window(false);
        in_vault(&mut w);
        let _ = w.on_krux_key(crate::talia_krux::Read::Text(again.replace('\'', "h")));
        assert!(matches!(w.selected_key, SelectedKey::None));
        // A key of another seed goes in.
        let (_, _, other) = seed_keys(10);
        let mut w = window(false);
        in_vault(&mut w);
        let _ = w.on_update_xpub(format!("[deadbeef/48'/1'/0'/2']{other}"));
        assert!(w.form_xpub.valid, "{:?}", w.form_xpub.warning);
    }
}
