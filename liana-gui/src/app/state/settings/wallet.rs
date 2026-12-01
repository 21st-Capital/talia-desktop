use std::collections::HashSet;
use std::convert::From;
use std::sync::Arc;

use iced::{Subscription, Task};

use liana::{
    descriptors::LianaDescriptor,
    miniscript::bitcoin::{bip32::Fingerprint, Network},
};

use liana_ui::{
    component::form,
    widget::{modal, Element},
};

use crate::{
    app::{
        cache::Cache,
        error::Error,
        message::Message,
        settings::{self, update_settings_file, LianaSettings},
        state::{export::ExportModal, State},
        view,
        wallet::Wallet,
        Config,
    },
    daemon::{Daemon, DaemonBackend},
    dir::LianaDirectory,
    export::{ImportExportMessage, ImportExportType},
    hw::{HardwareWallet, HardwareWalletConfig, HardwareWallets},
    services::connect::client::backend::WALLET_ALIAS_MAXIMUM_LENGTH,
};

#[allow(clippy::large_enum_variant)]
enum Modal {
    None,
    RegisterWallet(RegisterWalletModal),
    ImportExport(ExportModal),
}

impl Modal {
    fn is_none(&self) -> bool {
        matches!(self, Modal::None)
    }
}

pub struct WalletSettingsState {
    data_dir: LianaDirectory,
    warning: Option<Error>,
    descriptor: LianaDescriptor,
    keys_aliases: Vec<(Fingerprint, form::Value<String>)>,
    wallet: Arc<Wallet>,
    wallet_alias: form::Value<String>,
    modal: Modal,
    processing: bool,
    updated: bool,
    _config: Arc<Config>,
}

impl WalletSettingsState {
    pub fn new(data_dir: LianaDirectory, wallet: Arc<Wallet>, config: Arc<Config>) -> Self {
        WalletSettingsState {
            data_dir,
            descriptor: wallet.main_descriptor.clone(),
            keys_aliases: Self::keys_aliases(&wallet),
            wallet_alias: form::Value {
                value: wallet.alias.clone().unwrap_or_default(),
                warning: None,
                valid: true,
            },
            wallet,
            warning: None,
            modal: Modal::None,
            processing: false,
            updated: false,
            _config: config,
        }
    }

    fn keys_aliases(wallet: &Wallet) -> Vec<(Fingerprint, form::Value<String>)> {
        let mut keys_aliases: Vec<(Fingerprint, form::Value<String>)> = wallet
            .keys_aliases
            .clone()
            .into_iter()
            .map(|(fg, name)| {
                (
                    fg,
                    form::Value {
                        value: name,
                        warning: None,
                        valid: true,
                    },
                )
            })
            .collect();

        for fingerprint in wallet.descriptor_keys().into_iter() {
            if !wallet.keys_aliases.contains_key(&fingerprint) {
                keys_aliases.push((fingerprint, form::Value::default()));
            }
        }

        keys_aliases.sort_by(|(fg1, _), (fg2, _)| fg1.cmp(fg2));
        keys_aliases
    }
}

impl State for WalletSettingsState {
    fn view<'a>(&'a self, cache: &'a Cache) -> Element<'a, view::Message> {
        let content = view::settings::wallet::wallet_settings(
            cache,
            self.warning.as_ref(),
            &self.descriptor,
            &self.wallet_alias,
            &self.keys_aliases,
            &self.wallet.provider_keys,
            self.wallet.encrypted_backup_privacy_mode,
            self.processing,
            self.updated,
        );

        match &self.modal {
            Modal::None => content,
            Modal::RegisterWallet(m) => modal::Modal::new(content, m.view())
                // Talia: beside "Rename this key?", a click keeps the name
                // (decided 2026-12-01).
                .on_blur(Some(if m.renaming() {
                    view::Message::Device(view::DeviceMessage::KeepName)
                } else {
                    view::Message::Close
                }))
                .into(),
            Modal::ImportExport(m) => m.view(content),
        }
    }

    fn subscription(&self) -> Subscription<Message> {
        match &self.modal {
            Modal::None => Subscription::none(),
            Modal::RegisterWallet(modal) => modal.subscription(),
            Modal::ImportExport(modal) => super::export_progress(modal),
        }
    }

    fn update(
        &mut self,
        daemon: Arc<dyn Daemon + Sync + Send>,
        cache: &Cache,
        message: Message,
    ) -> Task<Message> {
        match message {
            Message::WalletUpdated(res) => {
                self.processing = false;
                if let Modal::RegisterWallet(modal) = &mut self.modal {
                    modal.update(daemon, cache, Message::WalletUpdated(res))
                } else {
                    match res {
                        Ok(wallet) => {
                            self.keys_aliases = Self::keys_aliases(&wallet);
                            self.wallet = wallet;
                            self.updated = true;
                        }
                        Err(e) => self.warning = Some(e),
                    };
                    Task::none()
                }
            }
            Message::View(view::Message::Settings(view::SettingsMessage::WalletAliasEdited(
                alias,
            ))) => {
                self.wallet_alias.valid = alias.len() < WALLET_ALIAS_MAXIMUM_LENGTH;
                self.wallet_alias.value = alias;
                Task::none()
            }
            Message::View(view::Message::Settings(
                view::SettingsMessage::FingerprintAliasEdited(fg, value),
            )) => {
                if let Some((_, name)) = self
                    .keys_aliases
                    .iter_mut()
                    .find(|(fingerprint, _)| fg == *fingerprint)
                {
                    name.value = value;
                }
                Task::none()
            }
            Message::View(view::Message::Settings(view::SettingsMessage::Save)) => {
                self.modal = Modal::None;
                self.processing = true;
                self.updated = false;
                Task::perform(
                    update_aliases(
                        self.data_dir.clone(),
                        cache.network,
                        self.wallet.clone(),
                        match self
                            .wallet
                            .alias
                            .as_ref()
                            .map(|a| *a == self.wallet_alias.value)
                        {
                            Some(true) => None,
                            Some(false) => Some(self.wallet_alias.value.clone()),
                            None => {
                                if self.wallet_alias.value.is_empty() {
                                    None
                                } else {
                                    Some(self.wallet_alias.value.clone())
                                }
                            }
                        },
                        self.keys_aliases
                            .iter()
                            .map(|(fg, name)| (*fg, name.value.to_owned()))
                            .collect(),
                        daemon,
                    ),
                    Message::WalletUpdated,
                )
            }
            Message::View(view::Message::Close) => {
                self.modal = Modal::None;
                Task::none()
            }
            Message::View(view::Message::Settings(view::SettingsMessage::RegisterWallet)) => {
                self.modal = Modal::RegisterWallet(RegisterWalletModal::new(
                    self.data_dir.clone(),
                    self.wallet.clone(),
                    cache.network,
                ));
                Task::none()
            }

            Message::View(view::Message::ImportExport(ImportExportMessage::UpdateAliases(
                aliases,
            ))) => {
                self.processing = true;
                self.updated = false;
                Task::perform(
                    update_aliases(
                        self.data_dir.clone(),
                        cache.network,
                        self.wallet.clone(),
                        None,
                        aliases.into_iter().map(|(fg, ks)| (fg, ks.name)).collect(),
                        daemon,
                    ),
                    Message::WalletUpdated,
                )
            }
            Message::View(view::Message::ImportExport(ImportExportMessage::Close)) => {
                if let Modal::ImportExport(_) = &self.modal {
                    self.modal = Modal::None;
                }
                Task::none()
            }
            Message::View(view::Message::ImportExport(m)) => {
                if let Modal::ImportExport(modal) = &mut self.modal {
                    modal.update(m)
                } else {
                    Task::none()
                }
            }
            Message::View(view::Message::Settings(view::SettingsMessage::ImportExport(m))) => {
                if let Modal::ImportExport(modal) = &mut self.modal {
                    modal.update(m)
                } else {
                    Task::none()
                }
            }
            Message::View(view::Message::Settings(
                view::SettingsMessage::EncryptedBackupPrivacyMode(privacy_mode),
            )) => Task::perform(
                save_privacy_mode(
                    self.data_dir.clone(),
                    cache.network,
                    self.wallet.clone(),
                    privacy_mode,
                ),
                Message::WalletUpdated,
            ),
            Message::View(view::Message::Settings(
                view::SettingsMessage::ExportEncryptedDescriptor,
            )) => {
                if self.modal.is_none() {
                    let descriptor = self.wallet.main_descriptor.clone();
                    let modal = ExportModal::new(
                        Some(daemon),
                        ImportExportType::ExportEncryptedDescriptor {
                            descriptor: Box::new(descriptor),
                            store_common_paths: !self.wallet.encrypted_backup_privacy_mode,
                        },
                    );
                    let launch = modal.launch(true);
                    self.modal = Modal::ImportExport(modal);
                    return launch;
                }
                Task::none()
            }
            // Talia: a key renamed after "Replace device" (decided
            // 2026-12-01): its field here shows the new label at once.
            Message::KeyRenamed(fingerprint, res) => {
                if let Ok(label) = &res {
                    self.wallet =
                        crate::app::state::rename_key::renamed(&self.wallet, fingerprint, label);
                    if let Some((_, name)) = self
                        .keys_aliases
                        .iter_mut()
                        .find(|(fp, _)| *fp == fingerprint)
                    {
                        name.value = label.clone();
                    }
                }
                match &mut self.modal {
                    Modal::RegisterWallet(m) => {
                        m.update(daemon, cache, Message::KeyRenamed(fingerprint, res))
                    }
                    _ => Task::none(),
                }
            }
            _ => match &mut self.modal {
                Modal::RegisterWallet(m) => m.update(daemon, cache, message),
                _ => Task::none(),
            },
        }
    }

    fn reload(
        &mut self,
        daemon: Arc<dyn Daemon + Sync + Send>,
        wallet: Arc<Wallet>,
    ) -> Task<Message> {
        self.descriptor = wallet.main_descriptor.clone();
        self.keys_aliases = Self::keys_aliases(&wallet);
        self.wallet = wallet;
        Task::perform(
            async move { daemon.get_info().await.map_err(|e| e.into()) },
            Message::Info,
        )
    }
}

impl From<WalletSettingsState> for Box<dyn State> {
    fn from(s: WalletSettingsState) -> Box<dyn State> {
        Box::new(s)
    }
}

pub struct RegisterWalletModal {
    data_dir: LianaDirectory,
    wallet: Arc<Wallet>,
    warning: Option<Error>,
    chosen_hw: Option<usize>,
    hws: HardwareWallets,
    registered: HashSet<Fingerprint>,
    processing: bool,
    /// Talia: the client's keys first, then the picked key's device
    /// (decided 2026-11-30, app/state/key_pick), and what a device's
    /// registration of this vault prints.
    pick: crate::app::state::key_pick::KeyPick,
    facts: liana_ui::component::device::Facts,
    /// A key's device is being written down: its `WalletUpdated` is not a
    /// registration's, and nothing registers until it is in.
    saving: bool,
    /// The key's device was asked to register by itself: once per pick,
    /// so a refusal is not asked again.
    started: bool,
    network: Network,
    /// The vault as a moving code, for a Krux.
    krux: crate::talia_krux::Krux,
    /// The key whose device just registered the vault or refused, while
    /// its last word shows.
    ended: crate::view::device::Ended,
}

impl RegisterWalletModal {
    pub fn new(data_dir: LianaDirectory, wallet: Arc<Wallet>, network: Network) -> Self {
        let mut registered = HashSet::new();
        for hw in &wallet.hardware_wallets {
            registered.insert(hw.fingerprint);
        }
        Self {
            data_dir: data_dir.clone(),
            warning: None,
            chosen_hw: None,
            hws: HardwareWallets::new(data_dir.clone(), network).with_wallet(wallet.clone()),
            pick: crate::app::state::key_pick::KeyPick::new(wallet.clone(), data_dir, network),
            saving: false,
            started: false,
            network,
            ended: None,
            facts: crate::view::device::register_facts(&wallet.main_descriptor, network),
            krux: crate::talia_krux::Krux::showing(
                &crate::talia_krux::vault_frames(
                    &wallet.main_descriptor.to_string(),
                    wallet.alias.as_deref().unwrap_or(&wallet.name),
                )
                .unwrap_or_default(),
            ),
            wallet,
            processing: false,
            registered,
        }
    }
}

impl RegisterWalletModal {
    /// Talia: "Rename this key?" is open (decided 2026-12-01).
    pub fn renaming(&self) -> bool {
        self.pick.rename.is_some()
    }

    pub fn view(&self) -> Element<'_, view::Message> {
        if let Some(rename) = &self.pick.rename {
            return view::rename_key::rename_key_dialog(&rename.label, rename.saving);
        }
        view::settings::wallet::register_wallet_modal(
            self.warning.as_ref(),
            &self.hws.list,
            self.processing,
            self.chosen_hw,
            &self.registered,
            self.pick.picked,
            &self.facts,
            &self.krux,
            self.ended,
            self.pick.step(),
        )
    }

    /// Talia: the picked key's device, plugged in, ready and not holding
    /// this vault yet, is asked to register it at once (decided 2026-11-30).
    fn start(&mut self, daemon: Arc<dyn Daemon + Sync + Send>) -> Task<Message> {
        if self.started || self.saving || self.processing || self.pick.rename.is_some() {
            return Task::none();
        }
        let registered = &self.registered;
        let found = self.pick.ready_device(&self.hws.list, |hw| {
            !matches!(
                hw,
                HardwareWallet::Supported {
                    registered: Some(true),
                    ..
                }
            ) && hw.fingerprint().is_none_or(|fp| !registered.contains(&fp))
        });
        match found {
            Some(i) => {
                self.started = true;
                self.register(i, daemon)
            }
            None => Task::none(),
        }
    }

    fn register(&mut self, i: usize, daemon: Arc<dyn Daemon + Sync + Send>) -> Task<Message> {
        if let Some(HardwareWallet::Supported {
            fingerprint,
            device,
            ..
        }) = self.hws.list.get(i)
        {
            self.chosen_hw = Some(i);
            self.processing = true;
            self.ended = None;
            Task::perform(
                register_wallet(
                    self.data_dir.clone(),
                    self.network,
                    device.clone(),
                    *fingerprint,
                    self.wallet.clone(),
                    daemon,
                ),
                Message::WalletUpdated,
            )
        } else {
            Task::none()
        }
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let devices = self.hws.refresh().map(Message::HardwareWallets);
        // The code's clock, only while the Krux's step shows it.
        if self.pick.picked.model.is_some_and(|model| model.by_qr()) {
            Subscription::batch([
                devices,
                self.krux
                    .subscription()
                    .map(|m| Message::View(view::Message::Krux(m))),
            ])
        } else {
            devices
        }
    }

    pub fn update(
        &mut self,
        daemon: Arc<dyn Daemon + Sync + Send>,
        _cache: &Cache,
        message: Message,
    ) -> Task<Message> {
        match message {
            Message::View(view::Message::Device(view::DeviceMessage::Key(fingerprint))) => {
                self.pick.choose(fingerprint);
                self.started = false;
                self.start(daemon)
            }
            Message::View(view::Message::Device(view::DeviceMessage::Back)) => {
                self.pick.back();
                Task::none()
            }
            Message::View(view::Message::Device(view::DeviceMessage::Guide(answer))) => {
                self.started = false;
                match self.pick.answer(answer, &daemon) {
                    Some(keep) => {
                        self.saving = true;
                        keep
                    }
                    None => self.start(daemon),
                }
            }
            Message::View(view::Message::Device(ref message))
                if crate::app::state::rename_key::is_dialogs(message) =>
            {
                let task = self
                    .pick
                    .rename_answer(message, &daemon)
                    .unwrap_or(Task::none());
                Task::batch([task, self.start(daemon)])
            }
            Message::KeyRenamed(fingerprint, res) => {
                if let Ok(label) = &res {
                    self.wallet =
                        crate::app::state::rename_key::renamed(&self.wallet, fingerprint, label);
                    self.hws.set_alias(fingerprint, label.clone());
                }
                if let Some(e) = self.pick.renamed(fingerprint, res) {
                    self.warning = Some(e);
                }
                self.start(daemon)
            }
            // The key's device written down: on to its registration.
            Message::WalletUpdated(res) if self.saving => {
                self.saving = false;
                if let Ok(wallet) = res {
                    self.pick.set_wallet(wallet.clone());
                    self.wallet = wallet;
                }
                self.start(daemon)
            }
            Message::View(view::Message::Krux(message)) => self
                .krux
                .update(message)
                .0
                .map(|m| Message::View(view::Message::Krux(m))),
            Message::View(view::Message::Reload) => {
                self.chosen_hw = None;
                self.warning = None;
                Task::none()
            }
            Message::HardwareWallets(msg) => match self.hws.update(msg) {
                Ok(cmd) => Task::batch([cmd.map(Message::HardwareWallets), self.start(daemon)]),
                Err(e) => {
                    self.warning = Some(e.into());
                    Task::none()
                }
            },
            Message::View(view::Message::Device(view::DeviceMessage::Ended)) => {
                self.ended = None;
                Task::none()
            }
            Message::WalletUpdated(res) => {
                self.processing = false;
                // The device's last word shows a moment: registered, or
                // refused.
                let chosen = self
                    .chosen_hw
                    .and_then(|i| self.hws.list.get(i))
                    .and_then(|hw| hw.fingerprint());
                let refused = matches!(
                    res,
                    Err(Error::HardwareWallet(async_hwi::Error::UserRefused))
                );
                self.ended = chosen
                    .filter(|_| res.is_ok() || refused)
                    .map(|fingerprint| (fingerprint, res.is_ok()));
                let shown = match self.ended {
                    Some(_) => crate::view::device::end_shown(|| {
                        Message::View(view::Message::Device(view::DeviceMessage::Ended))
                    }),
                    None => Task::none(),
                };
                self.chosen_hw = None;
                match res {
                    Ok(wallet) => {
                        self.registered = HashSet::new();
                        for hw in &wallet.hardware_wallets {
                            self.registered.insert(hw.fingerprint);
                        }
                        self.pick.set_wallet(wallet.clone());
                        // The devices are read again with the name they
                        // now hold the vault under.
                        self.hws.set_wallet(wallet.clone());
                        self.wallet = wallet;
                    }
                    Err(e) => {
                        if !matches!(e, Error::HardwareWallet(async_hwi::Error::UserRefused)) {
                            self.warning = Some(e)
                        }
                    }
                }
                shown
            }
            Message::View(view::Message::SelectHardwareWallet(i)) => self.register(i, daemon),
            _ => Task::none(),
        }
    }
}

/// Registers the vault on a signing device.
///
/// Talia: a device registers the vault under the name the client chose
/// (`Wallet::registration_name`), and the name each device holds it under
/// is kept, whatever the device (decided 2026-12-01), so the device is
/// talked to with it afterwards (`Wallet::name_on`). A Coldcard or a Jade
/// that already holds the vault under the name it is talked to with keeps
/// it: registering it again under another name would leave it twice on the
/// device, or be refused there while the new name was kept. A vault on
/// Liana's remote backend keeps its one name: the backend shares a Ledger's
/// token across computers and has no place for a device's own name.
pub async fn register_wallet(
    data_dir: LianaDirectory,
    network: Network,
    hw: std::sync::Arc<dyn async_hwi::HWI + Send + Sync>,
    fingerprint: Fingerprint,
    wallet: Arc<Wallet>,
    daemon: Arc<dyn Daemon + Sync + Send>,
) -> Result<Arc<Wallet>, Error> {
    let remote = daemon.backend() == DaemonBackend::RemoteBackend;
    let device_kind = hw.device_kind();
    let kind = device_kind.to_string();
    let descriptor = wallet.main_descriptor.to_string();
    let new_name = if remote {
        wallet.name.clone()
    } else {
        wallet.registration_name()
    };
    let held = wallet.name_on(&kind, fingerprint);
    let holds_it = matches!(
        device_kind,
        async_hwi::DeviceKind::Coldcard | async_hwi::DeviceKind::Jade
    ) && held != new_name
        && hw
            .is_wallet_registered(&held, &descriptor)
            .await
            .unwrap_or(false);
    let (name, hmac) = if holds_it {
        (held, None)
    } else {
        let hmac = hw
            .register_wallet(&new_name, &descriptor)
            .await
            .map_err(Error::from)?;
        (new_name, hmac)
    };

    let hw_cfg = hmac.map(|hmac| HardwareWalletConfig {
        kind: kind.clone(),
        token: hex::encode(hmac),
        fingerprint,
    });
    let keep_token = |hardware_wallets: &mut Vec<HardwareWalletConfig>| {
        if let Some(hw_cfg) = &hw_cfg {
            if let Some(hw_config) = hardware_wallets
                .iter_mut()
                .find(|cfg| cfg.kind == kind && cfg.fingerprint == fingerprint)
            {
                *hw_config = hw_cfg.clone();
            } else {
                hardware_wallets.push(hw_cfg.clone())
            }
        }
    };

    if !remote {
        let network_dir = data_dir.network_directory(network);
        let wallet_id = wallet.id();
        update_settings_file(&network_dir, |mut settings: LianaSettings| {
            if let Some(wallet_setting) = settings
                .wallets
                .iter_mut()
                .find(|w| w.wallet_id() == wallet_id)
            {
                keep_token(&mut wallet_setting.hardware_wallets);
                settings::DeviceName::record(
                    &mut wallet_setting.device_names,
                    &kind,
                    fingerprint,
                    &name,
                );
            }
            settings
        })
        .await?;
    }

    let mut wallet = wallet.as_ref().clone();
    keep_token(&mut wallet.hardware_wallets);
    settings::DeviceName::record(&mut wallet.device_names, &kind, fingerprint, &name);
    if hw_cfg.is_some() {
        daemon
            .update_wallet_metadata(None, &wallet.keys_aliases, &wallet.hardware_wallets)
            .await?;
    }
    Ok(Arc::new(wallet))
}

pub async fn save_privacy_mode(
    data_dir: LianaDirectory,
    network: Network,
    wallet: Arc<Wallet>,
    privacy_mode: bool,
) -> Result<Arc<Wallet>, Error> {
    let wallet = wallet.as_ref().clone().with_privacy_mode(privacy_mode);
    let wallet_id = wallet.id();
    update_settings_file(
        &data_dir.network_directory(network),
        |mut settings: LianaSettings| {
            if let Some(wallet_setting) = settings
                .wallets
                .iter_mut()
                .find(|w| w.wallet_id() == wallet_id)
            {
                wallet_setting.encrypted_backup_privacy_mode = privacy_mode;
            }
            settings
        },
    )
    .await?;
    Ok(Arc::new(wallet))
}

pub async fn update_aliases(
    data_dir: LianaDirectory,
    network: Network,
    wallet: Arc<Wallet>,
    wallet_alias: Option<String>,
    keys_aliases: Vec<(Fingerprint, String)>,
    daemon: Arc<dyn Daemon + Sync + Send>,
) -> Result<Arc<Wallet>, Error> {
    let mut wallet = wallet.as_ref().clone();

    if let Some(wallet_alias) = wallet_alias.as_ref() {
        wallet = wallet.with_alias(Some(wallet_alias.clone()));
        let network_dir = data_dir.network_directory(network);
        let wallet_id = wallet.id();
        update_settings_file(&network_dir, |mut settings: LianaSettings| {
            if let Some(wallet_setting) = settings
                .wallets
                .iter_mut()
                .find(|w| w.wallet_id() == wallet_id)
            {
                wallet_setting.alias = Some(wallet_alias.clone());
            }

            settings
        })
        .await?;
    }

    if daemon.backend() != DaemonBackend::RemoteBackend {
        let network_dir = data_dir.network_directory(network);
        let wallet_id = wallet.id();
        update_settings_file(&network_dir, |mut settings: LianaSettings| {
            if let Some(wallet_setting) = settings
                .wallets
                .iter_mut()
                .find(|w| w.wallet_id() == wallet_id)
            {
                wallet_setting.keys = keys_aliases
                    .iter()
                    .map(|(master_fingerprint, name)| settings::KeySetting {
                        master_fingerprint: *master_fingerprint,
                        name: name.clone(),
                        provider_key: wallet.provider_keys.get(master_fingerprint).cloned(),
                        device: wallet
                            .key_devices
                            .get(master_fingerprint)
                            .map(|model| settings::KeyDevice::of(*model)),
                    })
                    .collect();
                // Talia: a key whose device is known keeps it even without
                // a name (decided 2026-11-30).
                for (fingerprint, model) in &wallet.key_devices {
                    if !keys_aliases.iter().any(|(named, _)| named == fingerprint) {
                        wallet_setting.keys.push(settings::KeySetting {
                            master_fingerprint: *fingerprint,
                            name: String::new(),
                            provider_key: wallet.provider_keys.get(fingerprint).cloned(),
                            device: Some(settings::KeyDevice::of(*model)),
                        });
                    }
                }
            }

            settings
        })
        .await?;
    }

    wallet.keys_aliases = keys_aliases.into_iter().collect();

    daemon
        .update_wallet_metadata(wallet_alias, &wallet.keys_aliases, &wallet.hardware_wallets)
        .await?;

    Ok(Arc::new(wallet))
}

/// Talia: keeps the signing device each of these keys was just found on
/// (decided 2026-11-30, as Talia for iPhone does): a device that proved a
/// key writes its record, so the key is not asked about again and a device
/// found plugged in corrects what was kept. Talia's own settings only.
pub async fn remember_key_devices(
    data_dir: LianaDirectory,
    network: Network,
    wallet: Arc<Wallet>,
    found: Vec<(Fingerprint, liana_ui::component::device::Model)>,
    remote: bool,
) -> Result<Arc<Wallet>, Error> {
    let mut updated = wallet.as_ref().clone();
    for (fingerprint, model) in &found {
        updated.key_devices.insert(*fingerprint, *model);
    }
    if !remote {
        let network_dir = data_dir.network_directory(network);
        let wallet_id = wallet.id();
        update_settings_file(&network_dir, |mut settings: LianaSettings| {
            if let Some(wallet_setting) = settings
                .wallets
                .iter_mut()
                .find(|w| w.wallet_id() == wallet_id)
            {
                for (fingerprint, model) in &found {
                    let device = Some(settings::KeyDevice::of(*model));
                    match wallet_setting
                        .keys
                        .iter_mut()
                        .find(|key| key.master_fingerprint == *fingerprint)
                    {
                        Some(key) => key.device = device,
                        None => wallet_setting.keys.push(settings::KeySetting {
                            master_fingerprint: *fingerprint,
                            name: String::new(),
                            provider_key: None,
                            device,
                        }),
                    }
                }
            }
            settings
        })
        .await?;
    }
    Ok(Arc::new(updated))
}

/// What a plugged-in or scanned device teaches about the vault's keys: each
/// key whose kept device differs from the one that just proved it. A Ledger
/// of unknown model never replaces a known one.
pub fn devices_to_remember(
    keys: &HashSet<Fingerprint>,
    known: &std::collections::HashMap<Fingerprint, liana_ui::component::device::Model>,
    found: impl IntoIterator<Item = (Fingerprint, liana_ui::component::device::Model)>,
) -> Vec<(Fingerprint, liana_ui::component::device::Model)> {
    found
        .into_iter()
        .filter(|(fingerprint, model)| {
            keys.contains(fingerprint)
                && match known.get(fingerprint) {
                    None => true,
                    Some(kept) => {
                        kept != model && (model.is_exact() || kept.brand() != model.brand())
                    }
                }
        })
        .collect()
}

#[cfg(test)]
mod key_device_tests {
    use super::*;
    use liana_ui::component::device::Model;
    use std::{collections::HashMap, str::FromStr};

    fn fp(hex: &str) -> Fingerprint {
        Fingerprint::from_str(hex).unwrap()
    }

    #[test]
    fn a_device_that_proved_a_key_corrects_its_record() {
        let keys = HashSet::from([fp("aaaaaaaa"), fp("bbbbbbbb")]);
        let mut known = HashMap::new();
        let found = |known: &HashMap<_, _>, model| {
            devices_to_remember(&keys, known, [(fp("aaaaaaaa"), model)])
        };
        // Never seen: kept.
        assert_eq!(found(&known, Model::Ledger).len(), 1);
        known.insert(fp("aaaaaaaa"), Model::Ledger);
        // Seen again as it is kept: nothing to write.
        assert!(found(&known, Model::Ledger).is_empty());
        // Its model learnt: corrected.
        assert_eq!(found(&known, Model::LedgerFlex).len(), 1);
        known.insert(fp("aaaaaaaa"), Model::LedgerFlex);
        // A Ledger of unknown model never replaces a known one.
        assert!(found(&known, Model::Ledger).is_empty());
        // Another device altogether: corrected.
        assert_eq!(found(&known, Model::Krux).len(), 1);
        // A key that is not this vault's is never kept.
        assert!(devices_to_remember(&keys, &known, [(fp("cccccccc"), Model::Jade)]).is_empty());
    }
}

#[cfg(test)]
mod registration_name_tests {
    use super::*;
    use crate::{daemon::client::Lianad, utils::mock::Daemon as MockDaemon};
    use async_hwi::{AddressScript, DeviceKind, Version, HWI};
    use liana::miniscript::bitcoin::{
        bip32::{DerivationPath, Xpub},
        Psbt,
    };
    use std::{str::FromStr, sync::Mutex};

    const DESC: &str = "wsh(or_d(multi(2,[ffd63c8d/48'/1'/0'/2']tpubDExA3EC3iAsPxPhFn4j6gMiVup6V2eH3qKyk69RcTc9TTNRfFYVPad8bJD5FCHVQxyBT4izKsvr7Btd2R4xmQ1hZkvsqGBaeE82J71uTK4N/<0;1>/*,[de6eb005/48'/1'/0'/2']tpubDFGuYfS2JwiUSEXiQuNGdT3R7WTDhbaE6jbUhgYSSdhmfQcSx7ZntMPPv7nrkvAqjpj3jX9wbhSGMeKVao4qAzhbNyBi7iQmv5xxQk6H6jz/<0;1>/*),and_v(v:pkh([ffd63c8d/48'/1'/0'/2']tpubDExA3EC3iAsPxPhFn4j6gMiVup6V2eH3qKyk69RcTc9TTNRfFYVPad8bJD5FCHVQxyBT4izKsvr7Btd2R4xmQ1hZkvsqGBaeE82J71uTK4N/<2;3>/*),older(3))))#p9ax3xxp";

    /// A Coldcard that holds the vaults named in `holds`, and writes down
    /// the names it is asked to register.
    #[derive(Debug)]
    struct Coldcard {
        holds: Vec<String>,
        registered: Mutex<Vec<String>>,
    }

    #[async_trait::async_trait]
    impl HWI for Coldcard {
        fn device_kind(&self) -> DeviceKind {
            DeviceKind::Coldcard
        }
        async fn get_version(&self) -> Result<Version, async_hwi::Error> {
            unimplemented!()
        }
        async fn get_master_fingerprint(&self) -> Result<Fingerprint, async_hwi::Error> {
            unimplemented!()
        }
        async fn get_extended_pubkey(
            &self,
            _path: &DerivationPath,
        ) -> Result<Xpub, async_hwi::Error> {
            unimplemented!()
        }
        async fn register_wallet(
            &self,
            name: &str,
            _policy: &str,
        ) -> Result<Option<[u8; 32]>, async_hwi::Error> {
            self.registered.lock().unwrap().push(name.to_string());
            Ok(None)
        }
        async fn is_wallet_registered(
            &self,
            name: &str,
            _policy: &str,
        ) -> Result<bool, async_hwi::Error> {
            Ok(self.holds.iter().any(|held| held == name))
        }
        async fn display_address(&self, _script: &AddressScript) -> Result<(), async_hwi::Error> {
            unimplemented!()
        }
        async fn sign_tx(&self, _tx: &mut Psbt) -> Result<(), async_hwi::Error> {
            unimplemented!()
        }
    }

    /// Talia: a device registers an old vault under the name the client
    /// chose, and that name is kept for it; a Coldcard that already holds
    /// the vault under its old name keeps it (decided 2026-12-01).
    #[tokio::test]
    async fn a_device_registers_the_vault_under_the_clients_name() {
        let root = std::env::temp_dir().join(format!("talia-register-name-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let datadir = LianaDirectory::new(root.clone());
        let network_dir = datadir.network_directory(Network::Signet);
        std::fs::create_dir_all(network_dir.path()).unwrap();
        let wallet = Wallet::new(LianaDescriptor::from_str(DESC).unwrap())
            .with_name("Liana-vtyjf875".into())
            .with_alias(Some("Testvault 1510".into()));
        std::fs::write(
            network_dir.path().join(settings::SETTINGS_FILE_NAME),
            serde_json::json!({ "wallets": [{
                "name": "Liana-vtyjf875",
                "alias": "Testvault 1510",
                "descriptor_checksum": wallet.descriptor_checksum,
                "pinned_at": null,
                "keys": [],
                "hardware_wallets": [],
                "remote_backend_auth": null,
                "start_internal_bitcoind": null,
            }]})
            .to_string(),
        )
        .unwrap();
        let wallet = Arc::new(wallet);
        let daemon: Arc<dyn Daemon + Sync + Send> =
            Arc::new(Lianad::new(MockDaemon::new(Vec::new()).run()));
        let saved = |wallet: &Wallet| {
            settings::WalletSettings::from_file(&network_dir, |w| {
                w.descriptor_checksum == wallet.descriptor_checksum
            })
            .unwrap()
            .unwrap()
        };

        // A Coldcard without the vault: registered under the client's name,
        // kept for it, and talked to with it from then on.
        let new = Coldcard {
            holds: Vec::new(),
            registered: Mutex::new(Vec::new()),
        };
        let new = Arc::new(new);
        let fingerprint = Fingerprint::from_str("de6eb005").unwrap();
        let updated = register_wallet(
            datadir.clone(),
            Network::Signet,
            new.clone(),
            fingerprint,
            wallet.clone(),
            daemon.clone(),
        )
        .await
        .unwrap();
        assert_eq!(*new.registered.lock().unwrap(), ["Testvault 1510"]);
        assert_eq!(updated.name_on("coldcard", fingerprint), "Testvault 1510");
        assert_eq!(updated.name, "Liana-vtyjf875");
        assert_eq!(saved(&updated).device_names, updated.device_names);

        // A Coldcard that holds it under the old name: not registered
        // again, and talked to with the name it holds.
        let old = Arc::new(Coldcard {
            holds: vec!["Liana-vtyjf875".into()],
            registered: Mutex::new(Vec::new()),
        });
        let other = Fingerprint::from_str("ffd63c8d").unwrap();
        let updated = register_wallet(
            datadir.clone(),
            Network::Signet,
            old.clone(),
            other,
            updated,
            daemon,
        )
        .await
        .unwrap();
        assert!(old.registered.lock().unwrap().is_empty());
        assert_eq!(updated.name_on("coldcard", other), "Liana-vtyjf875");
        assert_eq!(updated.name_on("coldcard", fingerprint), "Testvault 1510");
        assert_eq!(saved(&updated).device_names.len(), 2);
        let _ = std::fs::remove_dir_all(&root);
    }
}
