use std::collections::{HashMap, HashSet};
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
    /// Talia: "Which device holds your key?" for one key (decided
    /// 2026-12-01), and the brand whose models it shows.
    KeyDevice {
        fingerprint: Fingerprint,
        open: Option<liana_ui::component::device::Brand>,
    },
    /// Talia: "Rename this key?" after "Replace" gave a key another device
    /// (decided 2026-12-02).
    RenameKey(crate::app::state::rename_key::RenameKey),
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
    /// Talia: what holds each key, for the Device column (decided
    /// 2026-12-01).
    holders: HashMap<Fingerprint, view::settings::wallet::KeyHolder>,
    /// A key's device is being written down: its `WalletUpdated` leaves
    /// the labels as they are typed.
    saving_device: bool,
    _config: Arc<Config>,
}

impl WalletSettingsState {
    pub fn new(data_dir: LianaDirectory, wallet: Arc<Wallet>, config: Arc<Config>) -> Self {
        let holders = key_holders(&wallet, &data_dir);
        WalletSettingsState {
            keys_aliases: Self::keys_aliases(&wallet, &holders, &data_dir),
            holders,
            data_dir,
            descriptor: wallet.main_descriptor.clone(),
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
            saving_device: false,
            _config: config,
        }
    }

    /// The vault as it is now, and what holds each of its keys.
    fn set_wallet(&mut self, wallet: Arc<Wallet>) {
        self.holders = key_holders(&wallet, &self.data_dir);
        self.wallet = wallet;
    }

    /// The labels' fields, the client's keys first and 21st Capital's last
    /// (decided 2026-12-01). A key of ours always shows the name the app
    /// gives it, even one labelled before our keys were known here.
    fn keys_aliases(
        wallet: &Wallet,
        holders: &HashMap<Fingerprint, view::settings::wallet::KeyHolder>,
        data_dir: &LianaDirectory,
    ) -> Vec<(Fingerprint, form::Value<String>)> {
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

        ours_named_and_last(&mut keys_aliases, wallet, holders, data_dir);
        keys_aliases
    }

    /// Talia: 21st Capital's key list arrived while this page is open
    /// (decided 2026-12-20). On a computer that had never fetched it, our
    /// keys read as the client's own, with a device to choose. They take
    /// their fixed names and go last; the other labels stay as typed.
    fn learn_our_keys(&mut self) {
        self.holders = key_holders(&self.wallet, &self.data_dir);
        ours_named_and_last(
            &mut self.keys_aliases,
            &self.wallet,
            &self.holders,
            &self.data_dir,
        );
        let ours = |fg: &Fingerprint| {
            self.holders.get(fg) == Some(&view::settings::wallet::KeyHolder::Ours)
        };
        if matches!(&self.modal, Modal::KeyDevice { fingerprint, .. } if ours(fingerprint)) {
            self.modal = Modal::None;
        }
    }
}

/// 21st Capital's keys under the names the app gives them, after the
/// client's keys.
fn ours_named_and_last(
    keys_aliases: &mut [(Fingerprint, form::Value<String>)],
    wallet: &Wallet,
    holders: &HashMap<Fingerprint, view::settings::wallet::KeyHolder>,
    data_dir: &LianaDirectory,
) {
    let ours = |fg: &Fingerprint| holders.get(fg) == Some(&view::settings::wallet::KeyHolder::Ours);
    for (fg, name) in keys_aliases.iter_mut() {
        if ours(fg) {
            if let Some(fixed) = fixed_name(wallet, *fg, data_dir) {
                name.value = fixed;
            }
        }
    }
    keys_aliases.sort_by(|(fg1, _), (fg2, _)| (ours(fg1), fg1).cmp(&(ours(fg2), fg2)));
}

/// Talia: what holds each of the vault's keys (decided 2026-12-01): 21st
/// Capital, this computer, or the client's device the vault keeps (its
/// own record, else the brand it was registered on).
pub fn key_holders(
    wallet: &Wallet,
    data_dir: &LianaDirectory,
) -> HashMap<Fingerprint, view::settings::wallet::KeyHolder> {
    use view::settings::wallet::KeyHolder;
    let ours = crate::app::talia_cosign::ours_in(wallet, Some(data_dir));
    let hot = wallet.signer.as_ref().map(|signer| signer.fingerprint());
    let kept = view::signers::KeptDevices {
        known: &wallet.key_devices,
        registered: &wallet.hardware_wallets,
    };
    wallet
        .descriptor_keys()
        .into_iter()
        .map(|fg| {
            let holder = if ours.contains(&fg) {
                KeyHolder::Ours
            } else if Some(fg) == hot {
                KeyHolder::ThisComputer
            } else {
                KeyHolder::Device(kept.recorded(fg))
            };
            (fg, holder)
        })
        .collect()
}

/// The name the app gives one of 21st Capital's keys: our co-signer's, our
/// Rescue Key's, or a provider's own.
pub fn fixed_name(wallet: &Wallet, fg: Fingerprint, data_dir: &LianaDirectory) -> Option<String> {
    use crate::app::talia_cosign::{our_key, OurKey};
    match our_key(fg, Some(data_dir)) {
        Some(OurKey::Cosigner) => Some(crate::t!("installer-talia-cosigner")),
        Some(OurKey::Rescue) => Some(crate::t!("installer-talia-rescue-key")),
        None => wallet
            .provider_keys
            .get(&fg)
            .map(|key| key.provider.name.clone()),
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
            &self.holders,
            self.wallet.encrypted_backup_privacy_mode,
            self.processing,
            self.updated,
        );

        match &self.modal {
            Modal::None => content,
            Modal::RegisterWallet(m) => modal::Modal::new(content, m.view())
                // Talia: beside "Rename this key?", a click keeps the name
                // (decided 2026-12-01). Nothing while a device registers the
                // vault (decided 2026-12-01): the device kept asking with no
                // window behind it.
                .on_blur(if m.renaming() {
                    Some(view::Message::Device(view::DeviceMessage::KeepName))
                } else if m.registering() {
                    None
                } else {
                    Some(view::Message::Close)
                })
                .into(),
            Modal::ImportExport(m) => m.view(content),
            Modal::KeyDevice { fingerprint, open } => {
                let label = self
                    .keys_aliases
                    .iter()
                    .find(|(fg, _)| fg == fingerprint)
                    .map(|(_, name)| name.value.trim().to_string())
                    .filter(|name| !name.is_empty())
                    .unwrap_or_else(|| crate::t!("keys-vault-key"));
                modal::Modal::new(
                    content,
                    view::settings::wallet::key_device_dialog(cache, label, *open),
                )
                .on_blur(Some(view::Message::Close))
                .into()
            }
            Modal::RenameKey(rename) => modal::Modal::new(
                content,
                view::rename_key::rename_key_dialog(&rename.label, rename.saving),
            )
            .on_blur(Some(view::Message::Device(view::DeviceMessage::KeepName)))
            .into(),
        }
    }

    fn subscription(&self) -> Subscription<Message> {
        let modal = match &self.modal {
            Modal::None => Subscription::none(),
            Modal::RegisterWallet(modal) => modal.subscription(),
            Modal::ImportExport(modal) => super::export_progress(modal),
            Modal::KeyDevice { .. } | Modal::RenameKey(_) => Subscription::none(),
        };
        // Talia: 21st Capital's key list, fetched once in each run (decided
        // 2026-12-20): this page tells our keys from the client's by it.
        Subscription::batch([modal, crate::app::talia_cosign::subscription()])
    }

    fn update(
        &mut self,
        daemon: Arc<dyn Daemon + Sync + Send>,
        cache: &Cache,
        message: Message,
    ) -> Task<Message> {
        match message {
            // Talia: a key of ours is never offered a device (decided
            // 2026-12-20).
            Message::TaliaCosign(crate::app::talia_cosign::Event::Cosigners) => {
                self.learn_our_keys();
                Task::none()
            }
            // Talia: a key's device written down (decided 2026-12-01): the
            // Device column follows, the labels stay as typed.
            Message::WalletUpdated(res) if self.saving_device => {
                self.saving_device = false;
                match res {
                    Ok(wallet) => self.set_wallet(wallet),
                    Err(e) => self.warning = Some(e),
                }
                Task::none()
            }
            Message::WalletUpdated(res) => {
                self.processing = false;
                if let Modal::RegisterWallet(modal) = &mut self.modal {
                    modal.update(daemon, cache, Message::WalletUpdated(res))
                } else {
                    match res {
                        Ok(wallet) => {
                            self.set_wallet(wallet);
                            self.keys_aliases =
                                Self::keys_aliases(&self.wallet, &self.holders, &self.data_dir);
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
                // Talia: 21st Capital's keys keep their fixed label (decided
                // 2026-12-01).
                if self.holders.get(&fg) == Some(&view::settings::wallet::KeyHolder::Ours) {
                    return Task::none();
                }
                if let Some((_, name)) = self
                    .keys_aliases
                    .iter_mut()
                    .find(|(fingerprint, _)| fg == *fingerprint)
                {
                    name.value = value;
                }
                Task::none()
            }
            Message::View(view::Message::Settings(view::SettingsMessage::ChooseKeyDevice(
                fingerprint,
            ))) => {
                let client_key = matches!(
                    self.holders.get(&fingerprint),
                    Some(view::settings::wallet::KeyHolder::Device(_))
                );
                if self.modal.is_none() && client_key {
                    self.modal = Modal::KeyDevice {
                        fingerprint,
                        open: None,
                    };
                }
                Task::none()
            }
            // "Rename this key?" after a Replace here.
            Message::View(view::Message::Device(ref message))
                if matches!(self.modal, Modal::RenameKey(_))
                    && crate::app::state::rename_key::is_dialogs(message) =>
            {
                let Modal::RenameKey(dialog) = std::mem::replace(&mut self.modal, Modal::None)
                else {
                    return Task::none();
                };
                let mut rename = Some(dialog);
                let save = crate::app::state::rename_key::answer(&mut rename, message);
                let task = match (save, rename.as_mut()) {
                    (Some(true), Some(dialog)) => dialog.save(
                        self.data_dir.clone(),
                        cache.network,
                        self.wallet.clone(),
                        daemon,
                    ),
                    _ => Task::none(),
                };
                if let Some(dialog) = rename {
                    self.modal = Modal::RenameKey(dialog);
                }
                task
            }
            // The device list of one key: a brand opens its models, a model
            // becomes the key's device, as "Replace device" keeps it.
            Message::View(view::Message::Device(view::DeviceMessage::Guide(answer)))
                if matches!(self.modal, Modal::KeyDevice { .. }) =>
            {
                let Modal::KeyDevice { fingerprint, open } = &mut self.modal else {
                    return Task::none();
                };
                match answer {
                    crate::view::device::Message::Open(brand) => *open = Some(brand),
                    crate::view::device::Message::Brands => *open = None,
                    crate::view::device::Message::Pick(model) => {
                        let fingerprint = *fingerprint;
                        self.modal = Modal::None;
                        if self.wallet.key_devices.get(&fingerprint) == Some(&model) {
                            return Task::none();
                        }
                        let previous = match self.holders.get(&fingerprint) {
                            Some(view::settings::wallet::KeyHolder::Device(previous)) => *previous,
                            _ => None,
                        };
                        // The page shows the new device at once, and a name
                        // saved meanwhile keeps it.
                        let mut wallet = self.wallet.as_ref().clone();
                        wallet.key_devices.insert(fingerprint, model);
                        self.set_wallet(Arc::new(wallet));
                        // Talia: a device replaced here asks for the key's
                        // name too, as everywhere else (decided 2026-12-02).
                        if let Some(rename) = crate::app::state::rename_key::RenameKey::offer(
                            &self.wallet,
                            fingerprint,
                            true,
                            previous,
                            model,
                        ) {
                            self.modal = Modal::RenameKey(rename);
                        }
                        self.saving_device = true;
                        return Task::perform(
                            remember_key_devices(
                                self.data_dir.clone(),
                                cache.network,
                                self.wallet.clone(),
                                vec![(fingerprint, model)],
                            ),
                            Message::WalletUpdated,
                        );
                    }
                    crate::view::device::Message::Another => {}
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
                        // Talia: 21st Capital's keys are left out: their
                        // labels are fixed (decided 2026-12-01).
                        self.keys_aliases
                            .iter()
                            .filter(|(fg, _)| {
                                self.holders.get(fg)
                                    != Some(&view::settings::wallet::KeyHolder::Ours)
                            })
                            .map(|(fg, name)| (*fg, name.value.to_owned()))
                            .collect(),
                        daemon,
                    ),
                    Message::WalletUpdated,
                )
            }
            Message::View(view::Message::Close) => {
                // Talia: not while a device registers the vault (decided
                // 2026-12-01).
                if matches!(&self.modal, Modal::RegisterWallet(m) if m.registering()) {
                    return Task::none();
                }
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
                    self.set_wallet(crate::app::state::rename_key::renamed(
                        &self.wallet,
                        fingerprint,
                        label,
                    ));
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
                    Modal::RenameKey(_) => {
                        let Modal::RenameKey(dialog) =
                            std::mem::replace(&mut self.modal, Modal::None)
                        else {
                            return Task::none();
                        };
                        let mut rename = Some(dialog);
                        if let Some(e) = crate::app::state::rename_key::saved(&mut rename, res) {
                            self.warning = Some(e);
                        }
                        if let Some(dialog) = rename {
                            self.modal = Modal::RenameKey(dialog);
                        }
                        Task::none()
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
        self.set_wallet(wallet);
        self.keys_aliases = Self::keys_aliases(&self.wallet, &self.holders, &self.data_dir);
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
    /// Talia: a Coldcard that was sent the vault, while the client confirms
    /// it there (decided 2026-12-01): "registered" only once it holds it.
    confirming: Option<crate::hw::Confirming>,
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
            confirming: None,
            facts: crate::view::device::about_vault(
                crate::view::device::register_facts(&wallet.main_descriptor, network),
                &wallet.main_descriptor,
                &wallet.registration_name(),
            ),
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

    /// Talia: a device is registering the vault, or a Coldcard waits for
    /// the client to confirm it (decided 2026-12-01): the window stays.
    pub fn registering(&self) -> bool {
        self.processing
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
                    self.hws.coldcard_vaults(*fingerprint),
                    self.hws.jade_names(*fingerprint),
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
                match self.pick.answer(answer) {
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
                // Talia: a Coldcard returns before the client confirms the
                // vault on its screen: it is asked until it holds it
                // (decided 2026-12-01).
                let coldcard = self
                    .chosen_hw
                    .and_then(|i| self.hws.list.get(i))
                    .and_then(|hw| match hw {
                        HardwareWallet::Supported {
                            fingerprint, kind, ..
                        } if crate::hw::confirms_later(kind) => Some(*fingerprint),
                        _ => None,
                    });
                if let (Some(fingerprint), Ok(wallet), None) = (coldcard, &res, self.confirming) {
                    self.wallet = wallet.clone();
                    self.confirming = Some(crate::hw::Confirming::new(fingerprint));
                    return ask_again(fingerprint);
                }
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
                if chosen.is_some() {
                    self.ended = chosen
                        .filter(|_| res.is_ok() || refused)
                        .map(|fingerprint| (fingerprint, res.is_ok()));
                }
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
            Message::AskDeviceAgain(fingerprint) => self.ask_coldcard(fingerprint, &daemon),
            Message::VaultOnDevice(fingerprint, res) => {
                if self
                    .confirming
                    .is_none_or(|confirming| confirming.fingerprint != fingerprint)
                {
                    return Task::none();
                }
                match res {
                    Ok((wallet, true)) => {
                        tracing::info!("Coldcard {fingerprint} holds the vault: registered");
                        self.confirming = None;
                        self.processing = false;
                        self.chosen_hw = None;
                        self.ended = Some((fingerprint, true));
                        self.wallet = wallet.clone();
                        self.pick.set_wallet(wallet.clone());
                        self.hws.set_wallet(wallet.clone());
                        Task::batch([
                            crate::view::device::end_shown(|| {
                                Message::View(view::Message::Device(view::DeviceMessage::Ended))
                            }),
                            Task::done(Message::WalletUpdated(Ok(wallet))),
                        ])
                    }
                    // Not yet: asked again in a moment.
                    _ => ask_again(fingerprint),
                }
            }
            _ => Task::none(),
        }
    }

    /// Asks the Coldcard confirming the vault whether it holds it now; past
    /// the wait, the reason in plain words.
    fn ask_coldcard(
        &mut self,
        fingerprint: Fingerprint,
        daemon: &Arc<dyn Daemon + Sync + Send>,
    ) -> Task<Message> {
        let Some(confirming) = self
            .confirming
            .filter(|confirming| confirming.fingerprint == fingerprint)
        else {
            return Task::none();
        };
        if confirming.expired() {
            tracing::info!("Coldcard {fingerprint} did not confirm the vault in time");
            self.confirming = None;
            self.processing = false;
            self.chosen_hw = None;
            self.warning = Some(Error::Message(crate::t!("hw-error-vault-not-confirmed")));
            return Task::none();
        }
        let Some(device) = self.hws.list.iter().find_map(|hw| match hw {
            HardwareWallet::Supported {
                fingerprint: f,
                device,
                ..
            } if *f == fingerprint => Some(device.clone()),
            _ => None,
        }) else {
            return ask_again(fingerprint);
        };
        Task::perform(
            confirmed_on_device(
                self.data_dir.clone(),
                self.network,
                device,
                fingerprint,
                self.wallet.clone(),
                daemon.backend() == DaemonBackend::RemoteBackend,
                self.hws.coldcard_vaults(fingerprint),
            ),
            move |res| Message::VaultOnDevice(fingerprint, res),
        )
    }
}

/// Talia: the Coldcard confirming the vault, asked again in a moment
/// (decided 2026-12-01).
fn ask_again(fingerprint: Fingerprint) -> Task<Message> {
    Task::perform(tokio::time::sleep(crate::hw::CONFIRM_RETRY), move |_| {
        Message::AskDeviceAgain(fingerprint)
    })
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
/// Registers the vault on a device. `on_device` is what a Coldcard said it
/// holds, by name and descriptor, when it was opened; `jade_names` the names
/// of the vaults a Jade said it holds.
/// Talia: the name a device of this kind is sent the vault under (decided
/// 2026-12-01): on a Coldcard that listed its vaults, the one it holds it
/// under or a name none of them has; on a Jade that said its vaults' names,
/// a name none of them has, as on a Coldcard (two vaults whose names begin
/// alike shared one name on it); else the vault's name as the device takes
/// it.
pub fn name_to_register(
    wallet: &Wallet,
    device_kind: &async_hwi::DeviceKind,
    remote: bool,
    on_device: Option<&[(String, String)]>,
    jade_names: Option<&[String]>,
) -> String {
    match (device_kind, on_device, jade_names) {
        (async_hwi::DeviceKind::Coldcard, Some(stored), _) => {
            crate::hw::coldcard_vault_name(wallet, remote, stored)
        }
        (async_hwi::DeviceKind::Jade, _, Some(taken)) => crate::app::wallet::unique_device_name(
            &device_kind.to_string(),
            &wallet.registration_name_for(remote),
            taken,
        ),
        _ => wallet.registration_name_on(&device_kind.to_string(), remote),
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn register_wallet(
    data_dir: LianaDirectory,
    network: Network,
    hw: std::sync::Arc<dyn async_hwi::HWI + Send + Sync>,
    fingerprint: Fingerprint,
    wallet: Arc<Wallet>,
    daemon: Arc<dyn Daemon + Sync + Send>,
    on_device: Option<Vec<(String, String)>>,
    jade_names: Option<Vec<String>>,
) -> Result<Arc<Wallet>, Error> {
    let remote = daemon.backend() == DaemonBackend::RemoteBackend;
    let device_kind = hw.device_kind();
    let kind = device_kind.to_string();
    let descriptor = wallet.main_descriptor.to_string();
    // Talia: on a Coldcard that listed its vaults, the vault is found by its
    // descriptor, and registered under a name none of its other vaults has
    // (decided 2026-12-01). Any device takes the name as it can: a Jade's
    // without spaces, at most 15 characters.
    let listed = match (&device_kind, &on_device) {
        (async_hwi::DeviceKind::Coldcard, Some(stored)) => Some((
            crate::hw::held_name(stored.iter().cloned(), &wallet.main_descriptor),
            crate::hw::coldcard_vault_name(&wallet, remote, stored),
        )),
        _ => None,
    };
    let new_name = name_to_register(
        &wallet,
        &device_kind,
        remote,
        on_device.as_deref(),
        jade_names.as_deref(),
    );
    let held = wallet.name_on(&kind, fingerprint);
    let holds_it = match &listed {
        Some((held, _)) => held.is_some(),
        None => {
            // Talia: asked under the name it would be registered under too
            // (decided 2026-12-20): a vault's saved name is now the one every
            // device registers it under, so a device holding it under that
            // name is not sent it a second time.
            matches!(
                device_kind,
                async_hwi::DeviceKind::Coldcard | async_hwi::DeviceKind::Jade
            ) && hw
                .is_wallet_registered(&held, &descriptor)
                .await
                .unwrap_or(false)
        }
    };
    let (name, hmac) = if holds_it {
        (listed.and_then(|(held, _)| held).unwrap_or(held), None)
    } else {
        let hmac = hw
            .register_wallet(&new_name, &descriptor)
            .await
            .map_err(Error::from)?;
        // Talia: a Coldcard is sent the vault at once and the client
        // confirms it there afterwards (decided 2026-12-01): the name is kept
        // only once it holds this descriptor under it (`keep_confirmed_name`).
        // A refused vault leaves nothing behind.
        if crate::hw::confirms_later(&device_kind) {
            return Ok(wallet);
        }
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

/// Talia: keeps the name a Coldcard holds the vault under, once the client
/// confirmed it there (decided 2026-12-01): the name it was registered
/// under, and only when the Coldcard answers this vault's descriptor under
/// it. The vault as it was otherwise.
pub async fn keep_confirmed_name(
    data_dir: LianaDirectory,
    network: Network,
    hw: std::sync::Arc<dyn async_hwi::HWI + Send + Sync>,
    fingerprint: Fingerprint,
    wallet: Arc<Wallet>,
    remote: bool,
    on_device: Option<Vec<(String, String)>>,
) -> Result<Arc<Wallet>, Error> {
    confirmed_on_device(
        data_dir,
        network,
        hw,
        fingerprint,
        wallet,
        remote,
        on_device,
    )
    .await
    .map(|(wallet, _)| wallet)
}

/// Talia: whether the device holds this vault under the name it was sent,
/// with that name kept when it does (decided 2026-12-01).
pub async fn confirmed_on_device(
    data_dir: LianaDirectory,
    network: Network,
    hw: std::sync::Arc<dyn async_hwi::HWI + Send + Sync>,
    fingerprint: Fingerprint,
    wallet: Arc<Wallet>,
    remote: bool,
    on_device: Option<Vec<(String, String)>>,
) -> Result<(Arc<Wallet>, bool), Error> {
    let kind = hw.device_kind().to_string();
    let name = match &on_device {
        Some(stored) => crate::hw::coldcard_vault_name(&wallet, remote, stored),
        None => wallet.registration_name_on(&kind, remote),
    };
    let kept = wallet
        .device_names
        .iter()
        .any(|n| n.kind == kind && n.fingerprint == fingerprint && n.name == name);
    if kept {
        return Ok((wallet, true));
    }
    let holds = hw
        .is_wallet_registered(&name, &wallet.main_descriptor.to_string())
        .await
        .unwrap_or(false);
    if !holds {
        tracing::info!("{kind} {fingerprint} does not show this vault under {name:?}: not kept");
        return Ok((wallet, false));
    }
    tracing::info!("{kind} {fingerprint} holds this vault under {name:?}: kept");
    keep_device_name(data_dir, network, wallet, kind, fingerprint, name)
        .await
        .map(|wallet| (wallet, true))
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
    let keys_aliases = keep_our_labels(&wallet, keys_aliases, &data_dir);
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

/// Talia: 21st Capital's keys keep the label they have (decided
/// 2026-12-01): whatever a save is given for them (Settings' Update with a
/// stale value, a vault backup's names), and when it leaves them out. One
/// of ours without a label yet takes the one given.
fn keep_our_labels(
    wallet: &Wallet,
    keys_aliases: Vec<(Fingerprint, String)>,
    data_dir: &LianaDirectory,
) -> Vec<(Fingerprint, String)> {
    let ours = crate::app::talia_cosign::ours_in(wallet, Some(data_dir));
    let saved = |fg: &Fingerprint| {
        wallet
            .keys_aliases
            .get(fg)
            .filter(|label| !label.trim().is_empty())
            .filter(|_| ours.contains(fg))
            .cloned()
    };
    let mut kept: Vec<(Fingerprint, String)> = keys_aliases
        .into_iter()
        .filter(|(fg, _)| saved(fg).is_none())
        .collect();
    let mut fixed: Vec<Fingerprint> = ours.iter().copied().collect();
    fixed.sort();
    kept.extend(
        fixed
            .into_iter()
            .filter_map(|fg| saved(&fg).map(|label| (fg, label))),
    );
    kept
}

/// Talia: keeps the signing device each of these keys was just found on
/// (decided 2026-11-30, as Talia for iPhone does): a device that proved a
/// key writes its record, so the key is not asked about again and a device
/// found plugged in corrects what was kept. Talia's own settings only.
///
/// Whatever the vault's backend (decided 2026-12-20): a vault on a remote
/// backend keeps its keys' names there, but nothing there holds a key's
/// device. It was kept for the run only, and asked about again at the next
/// start.
pub async fn remember_key_devices(
    data_dir: LianaDirectory,
    network: Network,
    wallet: Arc<Wallet>,
    found: Vec<(Fingerprint, liana_ui::component::device::Model)>,
) -> Result<Arc<Wallet>, Error> {
    let mut updated = wallet.as_ref().clone();
    for (fingerprint, model) in &found {
        updated.key_devices.insert(*fingerprint, *model);
    }
    {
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

/// Talia: how a key's device signs, as the client answered (decided
/// 2026-12-01): kept in the vault's settings, so a Coldcard Q is asked once.
pub async fn remember_key_link(
    data_dir: LianaDirectory,
    network: Network,
    wallet: Arc<Wallet>,
    fingerprint: Fingerprint,
    link: liana_ui::component::device::Link,
) -> Result<Arc<Wallet>, Error> {
    let mut updated = wallet.as_ref().clone();
    updated.key_links.insert(fingerprint, link);
    // Whatever the vault's backend, as a key's device is (decided
    // 2026-12-20).
    {
        let network_dir = data_dir.network_directory(network);
        let wallet_id = wallet.id();
        update_settings_file(&network_dir, |mut settings: LianaSettings| {
            if let Some(wallet_setting) = settings
                .wallets
                .iter_mut()
                .find(|w| w.wallet_id() == wallet_id)
            {
                settings::KeyLink::record(&mut wallet_setting.key_links, fingerprint, link);
            }
            settings
        })
        .await?;
    }
    Ok(Arc::new(updated))
}

/// Talia: the name a device holds the vault under, kept once the client
/// says it saved the vault there (decided 2026-12-01): a Coldcard Q shown
/// the vault by QR code.
pub async fn keep_device_name(
    data_dir: LianaDirectory,
    network: Network,
    wallet: Arc<Wallet>,
    kind: String,
    fingerprint: Fingerprint,
    name: String,
) -> Result<Arc<Wallet>, Error> {
    let mut updated = wallet.as_ref().clone();
    settings::DeviceName::record(&mut updated.device_names, &kind, fingerprint, &name);
    // Whatever the vault's backend, as a key's device is (decided
    // 2026-12-20).
    {
        let network_dir = data_dir.network_directory(network);
        let wallet_id = wallet.id();
        update_settings_file(&network_dir, |mut settings: LianaSettings| {
            if let Some(wallet_setting) = settings
                .wallets
                .iter_mut()
                .find(|w| w.wallet_id() == wallet_id)
            {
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
    Ok(Arc::new(updated))
}

/// Talia: what a device that just proved a key says about the device the
/// vault keeps for it (decided 2026-12-02).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceNews {
    /// Nothing new: the record already says it, or says more.
    Known,
    /// Written down without a word: the key had no device, or a brand's
    /// model is learnt ("Ledger" to "Ledger Nano X").
    Record,
    /// Another device than the one kept (another brand, or another model of
    /// the same brand): the client is asked first. It holds the kept one.
    Ask(liana_ui::component::device::Model),
}

/// What `found` proving a key says, given the device kept for it. A Ledger
/// of unknown model never replaces a known one, and the two BitBoxes answer
/// alike: a BitBox02 kept learns it is a Nova, a Nova is never asked about
/// as a BitBox02.
pub fn device_news(
    kept: Option<liana_ui::component::device::Model>,
    found: liana_ui::component::device::Model,
) -> DeviceNews {
    use liana_ui::component::device::{Brand, Model};
    let Some(kept) = kept else {
        return DeviceNews::Record;
    };
    if kept == found || !found.is_exact() && kept.brand() == found.brand() {
        return DeviceNews::Known;
    }
    if kept.brand() != found.brand() {
        return DeviceNews::Ask(kept);
    }
    if !kept.is_exact() {
        return DeviceNews::Record;
    }
    // Talia: both Jades answer alike: the one kept is the one the client
    // named (decided 2026-12-01).
    if kept.brand() == Brand::Jade {
        return DeviceNews::Known;
    }
    if kept.brand() == Brand::BitBox {
        return if found == Model::BitBoxNova {
            DeviceNews::Record
        } else {
            DeviceNews::Known
        };
    }
    DeviceNews::Ask(kept)
}

/// What plugged-in or scanned devices teach about the vault's `keys`: the
/// keys to write down at once, and the ones to ask about (key, device kept,
/// device found). `kept` is the device the vault keeps for a key.
#[allow(clippy::type_complexity)]
pub fn devices_learnt(
    keys: &HashSet<Fingerprint>,
    kept: impl Fn(Fingerprint) -> Option<liana_ui::component::device::Model>,
    found: impl IntoIterator<Item = (Fingerprint, liana_ui::component::device::Model)>,
) -> (
    Vec<(Fingerprint, liana_ui::component::device::Model)>,
    Vec<(
        Fingerprint,
        liana_ui::component::device::Model,
        liana_ui::component::device::Model,
    )>,
) {
    let mut record = Vec::new();
    let mut ask = Vec::new();
    for (fingerprint, model) in found {
        if !keys.contains(&fingerprint) {
            continue;
        }
        match device_news(kept(fingerprint), model) {
            DeviceNews::Known => {}
            DeviceNews::Record => record.push((fingerprint, model)),
            DeviceNews::Ask(old) => ask.push((fingerprint, old, model)),
        }
    }
    (record, ask)
}

#[cfg(test)]
mod key_device_tests {
    use super::*;
    use liana_ui::component::device::Model;
    use std::{collections::HashMap, str::FromStr};

    fn fp(hex: &str) -> Fingerprint {
        Fingerprint::from_str(hex).unwrap()
    }

    /// Talia: a device found for a key is written down by itself only when
    /// it replaces nothing; another device is asked about first (decided
    /// 2026-12-02).
    #[test]
    fn another_device_for_a_key_is_asked_about_first() {
        use DeviceNews::*;
        // No device kept: first knowledge, written down.
        assert_eq!(device_news(None, Model::Coldcard), Record);
        // Both Jades answer alike: the one the client named is kept.
        assert_eq!(device_news(Some(Model::JadePlus), Model::Jade), Known);
        // The same again, or a Ledger of unknown model: nothing new.
        assert_eq!(device_news(Some(Model::Coldcard), Model::Coldcard), Known);
        assert_eq!(device_news(Some(Model::LedgerFlex), Model::Ledger), Known);
        // A brand's model learnt: written down without a word.
        assert_eq!(device_news(Some(Model::Ledger), Model::LedgerNanoX), Record);
        assert_eq!(
            device_news(Some(Model::BitBox02), Model::BitBoxNova),
            Record
        );
        assert_eq!(device_news(Some(Model::BitBoxNova), Model::BitBox02), Known);
        // Another device: asked, the kept one named.
        assert_eq!(
            device_news(Some(Model::LedgerNanoX), Model::Coldcard),
            Ask(Model::LedgerNanoX)
        );
        assert_eq!(
            device_news(Some(Model::LedgerNanoX), Model::LedgerFlex),
            Ask(Model::LedgerNanoX)
        );
        assert_eq!(
            device_news(Some(Model::Ledger), Model::Jade),
            Ask(Model::Ledger)
        );

        let keys = HashSet::from([fp("aaaaaaaa"), fp("bbbbbbbb")]);
        let known = HashMap::from([(fp("aaaaaaaa"), Model::LedgerNanoX)]);
        let (record, ask) = devices_learnt(
            &keys,
            |fg| known.get(&fg).copied(),
            [
                (fp("aaaaaaaa"), Model::Coldcard),
                (fp("bbbbbbbb"), Model::Jade),
                // A key that is not this vault's is never kept.
                (fp("cccccccc"), Model::Krux),
            ],
        );
        assert_eq!(record, [(fp("bbbbbbbb"), Model::Jade)]);
        assert_eq!(ask, [(fp("aaaaaaaa"), Model::LedgerNanoX, Model::Coldcard)]);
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
        holds: Mutex<Vec<String>>,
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
            Ok(self.holds.lock().unwrap().iter().any(|held| held == name))
        }
        async fn display_address(&self, _script: &AddressScript) -> Result<(), async_hwi::Error> {
            unimplemented!()
        }
        async fn sign_tx(&self, _tx: &mut Psbt) -> Result<(), async_hwi::Error> {
            unimplemented!()
        }
    }

    /// Talia: a device registers an old vault under its saved name, the one
    /// Liana asks every device for (decided 2026-12-20), and that name is
    /// kept for it; a Coldcard that already holds the vault keeps it
    /// (decided 2026-12-01).
    #[tokio::test]
    async fn a_device_registers_the_vault_under_its_saved_name() {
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

        // A Coldcard without the vault: registered under the vault's saved
        // name, the one Liana asks every device for (decided 2026-12-20),
        // which is kept only once the client confirmed it there and the
        // Coldcard shows the vault under it (decided 2026-12-01).
        let new = Arc::new(Coldcard {
            holds: Mutex::new(Vec::new()),
            registered: Mutex::new(Vec::new()),
        });
        let fingerprint = Fingerprint::from_str("de6eb005").unwrap();
        let updated = register_wallet(
            datadir.clone(),
            Network::Signet,
            new.clone(),
            fingerprint,
            wallet.clone(),
            daemon.clone(),
            Some(Vec::new()),
            None,
        )
        .await
        .unwrap();
        assert_eq!(*new.registered.lock().unwrap(), ["Liana-vtyjf875"]);
        // Sent, not confirmed: nothing kept, in the window or the file.
        assert!(updated.device_names.is_empty());
        assert!(saved(&updated).device_names.is_empty());
        let keep = |wallet: Arc<Wallet>, device: Arc<Coldcard>, fingerprint| {
            keep_confirmed_name(
                datadir.clone(),
                Network::Signet,
                device,
                fingerprint,
                wallet,
                false,
                Some(Vec::new()),
            )
        };
        // Refused on the Coldcard: still nothing.
        let updated = keep(updated, new.clone(), fingerprint).await.unwrap();
        assert!(updated.device_names.is_empty());
        // Confirmed: kept, and talked to with it from then on.
        new.holds.lock().unwrap().push("Liana-vtyjf875".into());
        let updated = keep(updated, new.clone(), fingerprint).await.unwrap();
        assert_eq!(updated.name_on("coldcard", fingerprint), "Liana-vtyjf875");
        assert_eq!(updated.name, "Liana-vtyjf875");
        assert_eq!(saved(&updated).device_names, updated.device_names);

        // A Coldcard that holds it under its saved name: not registered
        // again, and talked to with the name it holds.
        let old = Arc::new(Coldcard {
            holds: Mutex::new(vec!["Liana-vtyjf875".into()]),
            registered: Mutex::new(Vec::new()),
        });
        let other = Fingerprint::from_str("ffd63c8d").unwrap();
        let updated = register_wallet(
            datadir.clone(),
            Network::Signet,
            old.clone(),
            other,
            updated,
            daemon.clone(),
            None,
            None,
        )
        .await
        .unwrap();
        assert!(old.registered.lock().unwrap().is_empty());
        assert_eq!(updated.name_on("coldcard", other), "Liana-vtyjf875");
        assert_eq!(updated.name_on("coldcard", fingerprint), "Liana-vtyjf875");
        assert_eq!(saved(&updated).device_names.len(), 2);

        // A Coldcard holding another vault under this vault's name: this
        // one is registered under a name of its own (decided 2026-12-01).
        let taken = Arc::new(Coldcard {
            holds: Mutex::new(vec!["Liana-vtyjf875".into()]),
            registered: Mutex::new(Vec::new()),
        });
        let third = Fingerprint::from_str("aabbccdd").unwrap();
        let another_vault = vec![(
            "Liana-vtyjf875".to_string(),
            r#"{"name":"Liana-vtyjf875","desc":"tr(xpub/0/*)"}"#.to_string(),
        )];
        let unconfirmed = register_wallet(
            datadir.clone(),
            Network::Signet,
            taken.clone(),
            third,
            updated.clone(),
            daemon,
            Some(another_vault.clone()),
            None,
        )
        .await
        .unwrap();
        assert_eq!(*taken.registered.lock().unwrap(), ["Liana-vtyjf875 2"]);
        assert_eq!(unconfirmed.name_on("coldcard", third), "Liana-vtyjf875");
        taken.holds.lock().unwrap().push("Liana-vtyjf875 2".into());
        let confirmed = keep_confirmed_name(
            datadir.clone(),
            Network::Signet,
            taken,
            third,
            unconfirmed,
            false,
            Some(another_vault),
        )
        .await
        .unwrap();
        assert_eq!(confirmed.name_on("coldcard", third), "Liana-vtyjf875 2");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Talia: two vaults whose names begin alike are registered on a Jade
    /// under two names, as on a Coldcard (decided 2026-12-01): the second
    /// takes a name none of the Jade's vaults has, and is talked to with it.
    /// A Jade that holds the vault already keeps it under its name.
    #[tokio::test]
    async fn two_vaults_whose_names_begin_alike_get_two_names_on_a_jade() {
        use crate::hw::fake::Bench;
        let root = std::env::temp_dir().join(format!("talia-jade-names-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let datadir = LianaDirectory::new(root.clone());
        let network_dir = datadir.network_directory(Network::Signet);
        std::fs::create_dir_all(network_dir.path()).unwrap();
        let daemon: Arc<dyn Daemon + Sync + Send> =
            Arc::new(Lianad::new(MockDaemon::new(Vec::new()).run()));
        let named = |alias: &str| {
            Arc::new(
                Wallet::new(LianaDescriptor::from_str(DESC).unwrap())
                    .with_name(crate::app::wallet::device_name(alias))
                    .with_alias(Some(alias.to_string())),
            )
        };
        let main = named("Family vault 2026 main");
        let heirs = named("Family vault 2026 heirs");
        // The first vault is on the Jade under its name.
        let jade = Bench::jade("de6eb005").holding("Family-vault-20", "wsh(other)");
        let fingerprint = jade.fingerprint;
        let names = |jade: &Bench| jade.stored().into_iter().map(|(name, _)| name).collect();
        let updated = register_wallet(
            datadir.clone(),
            Network::Signet,
            jade.open(None, None).unwrap(),
            fingerprint,
            heirs,
            daemon.clone(),
            None,
            Some(names(&jade)),
        )
        .await
        .unwrap();
        assert_eq!(jade.enrolled(), ["Family-vault-2"]);
        assert_eq!(updated.name_on("jade", fingerprint), "Family-vault-2");
        assert_ne!(
            updated.name_on("jade", fingerprint),
            main.registration_name_on("jade", false)
        );
        // Asked again, it holds the vault already: nothing is registered.
        let again = register_wallet(
            datadir.clone(),
            Network::Signet,
            jade.open(None, None).unwrap(),
            fingerprint,
            updated,
            daemon,
            None,
            Some(names(&jade)),
        )
        .await
        .unwrap();
        assert_eq!(jade.enrolled(), ["Family-vault-2"]);
        assert_eq!(again.name_on("jade", fingerprint), "Family-vault-2");
        let _ = std::fs::remove_dir_all(&root);
    }
}

#[cfg(test)]
mod our_labels_tests {
    use super::*;
    use crate::{daemon::client::Lianad, utils::mock::Daemon as MockDaemon};
    use std::str::FromStr;

    const DESC: &str = "wsh(or_d(multi(2,[ffd63c8d/48'/1'/0'/2']tpubDExA3EC3iAsPxPhFn4j6gMiVup6V2eH3qKyk69RcTc9TTNRfFYVPad8bJD5FCHVQxyBT4izKsvr7Btd2R4xmQ1hZkvsqGBaeE82J71uTK4N/<0;1>/*,[de6eb005/48'/1'/0'/2']tpubDFGuYfS2JwiUSEXiQuNGdT3R7WTDhbaE6jbUhgYSSdhmfQcSx7ZntMPPv7nrkvAqjpj3jX9wbhSGMeKVao4qAzhbNyBi7iQmv5xxQk6H6jz/<0;1>/*),and_v(v:pkh([ffd63c8d/48'/1'/0'/2']tpubDExA3EC3iAsPxPhFn4j6gMiVup6V2eH3qKyk69RcTc9TTNRfFYVPad8bJD5FCHVQxyBT4izKsvr7Btd2R4xmQ1hZkvsqGBaeE82J71uTK4N/<2;3>/*),older(3))))#p9ax3xxp";

    /// Talia: our key's label stays as it was after an Update that tries
    /// to change it, or leaves it out; the client's key takes its new one
    /// (decided 2026-12-01). Ours is known from the list kept on this
    /// computer, as before the run has fetched it.
    #[tokio::test]
    async fn our_keys_label_stays_after_an_update() {
        let root = std::env::temp_dir().join(format!("talia-our-labels-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let datadir = LianaDirectory::new(root.clone());
        let network_dir = datadir.network_directory(Network::Signet);
        std::fs::create_dir_all(network_dir.path()).unwrap();
        let ours = Fingerprint::from_str("de6eb005").unwrap();
        let client = Fingerprint::from_str("ffd63c8d").unwrap();
        std::fs::write(
            root.join("talia-21c-keys.json"),
            serde_json::json!({ "cosigners": ["de6eb005"] }).to_string(),
        )
        .unwrap();
        let mut wallet = Wallet::new(LianaDescriptor::from_str(DESC).unwrap());
        wallet
            .keys_aliases
            .insert(ours, "21st Capital co-signer".into());
        wallet.keys_aliases.insert(client, "Ledger".into());
        std::fs::write(
            network_dir.path().join(settings::SETTINGS_FILE_NAME),
            serde_json::json!({ "wallets": [{
                "name": "vault",
                "alias": null,
                "descriptor_checksum": wallet.descriptor_checksum,
                "pinned_at": null,
                "keys": [
                    {"name": "21st Capital co-signer", "master_fingerprint": "de6eb005", "provider_key": null},
                    {"name": "Ledger", "master_fingerprint": "ffd63c8d", "provider_key": null},
                ],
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
        let saved = || {
            settings::WalletSettings::from_file(&network_dir, |w| {
                w.descriptor_checksum == wallet.descriptor_checksum
            })
            .unwrap()
            .unwrap()
            .keys_aliases()
        };

        // A stale value for ours, a new one for the client's key.
        let updated = update_aliases(
            datadir.clone(),
            Network::Signet,
            wallet.clone(),
            None,
            vec![
                (ours, "My co-signer".into()),
                (client, "Ledger Flex".into()),
            ],
            daemon.clone(),
        )
        .await
        .unwrap();
        assert_eq!(updated.keys_aliases[&ours], "21st Capital co-signer");
        assert_eq!(updated.keys_aliases[&client], "Ledger Flex");
        assert_eq!(saved()[&ours], "21st Capital co-signer");
        assert_eq!(saved()[&client], "Ledger Flex");

        // Ours left out of what is saved: still named.
        let updated = update_aliases(
            datadir.clone(),
            Network::Signet,
            updated,
            None,
            vec![(client, "Ledger Flex".into())],
            daemon,
        )
        .await
        .unwrap();
        assert_eq!(updated.keys_aliases[&ours], "21st Capital co-signer");
        assert_eq!(saved()[&ours], "21st Capital co-signer");
        let _ = std::fs::remove_dir_all(&root);
    }
}

#[cfg(test)]
mod key_holder_tests {
    use super::*;
    use crate::{daemon::client::Lianad, utils::mock::Daemon as MockDaemon};
    use liana_ui::component::device::Model;
    use std::str::FromStr;
    use view::settings::wallet::KeyHolder;

    const DESC: &str = "wsh(or_d(multi(2,[ffd63c8d/48'/1'/0'/2']tpubDExA3EC3iAsPxPhFn4j6gMiVup6V2eH3qKyk69RcTc9TTNRfFYVPad8bJD5FCHVQxyBT4izKsvr7Btd2R4xmQ1hZkvsqGBaeE82J71uTK4N/<0;1>/*,[de6eb005/48'/1'/0'/2']tpubDFGuYfS2JwiUSEXiQuNGdT3R7WTDhbaE6jbUhgYSSdhmfQcSx7ZntMPPv7nrkvAqjpj3jX9wbhSGMeKVao4qAzhbNyBi7iQmv5xxQk6H6jz/<0;1>/*),and_v(v:pkh([ffd63c8d/48'/1'/0'/2']tpubDExA3EC3iAsPxPhFn4j6gMiVup6V2eH3qKyk69RcTc9TTNRfFYVPad8bJD5FCHVQxyBT4izKsvr7Btd2R4xmQ1hZkvsqGBaeE82J71uTK4N/<2;3>/*),older(3))))#p9ax3xxp";

    /// Talia: each key's row on Settings > Vault names what holds it
    /// (decided 2026-12-01): the vault's own record, else the brand it was
    /// registered on, else nothing set; 21st Capital's keys are ours, their
    /// labels fixed and listed last.
    #[tokio::test]
    async fn each_key_shows_what_holds_it() {
        let root = std::env::temp_dir().join(format!("talia-key-holders-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let datadir = LianaDirectory::new(root.clone());
        let a = Fingerprint::from_str("ffd63c8d").unwrap();
        let b = Fingerprint::from_str("de6eb005").unwrap();
        let wallet = Wallet::new(LianaDescriptor::from_str(DESC).unwrap());
        let holders = |wallet: &Wallet| key_holders(wallet, &datadir);

        assert_eq!(holders(&wallet)[&a], KeyHolder::Device(None));
        let registered = wallet
            .clone()
            .with_hardware_wallets(vec![HardwareWalletConfig {
                kind: "ledger".into(),
                fingerprint: a,
                token: "00".repeat(32),
            }]);
        assert_eq!(
            holders(&registered)[&a],
            KeyHolder::Device(Some(Model::Ledger))
        );
        let kept = registered
            .clone()
            .with_key_devices(HashMap::from([(a, Model::LedgerFlex)]));
        assert_eq!(
            holders(&kept)[&a],
            KeyHolder::Device(Some(Model::LedgerFlex))
        );

        // Our co-signer, as the list kept on this computer names it: its
        // label is fixed, and it is listed last.
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            root.join("talia-21c-keys.json"),
            serde_json::json!({ "cosigners": ["ffd63c8d"] }).to_string(),
        )
        .unwrap();
        // A key the vault knows as the client's stays theirs, whatever the
        // list says (decided 2026-12-01); one it does not know is ours.
        assert_eq!(
            holders(&kept)[&a],
            KeyHolder::Device(Some(Model::LedgerFlex))
        );
        let kept = wallet.clone();
        assert_eq!(holders(&kept)[&a], KeyHolder::Ours);
        assert_eq!(holders(&kept)[&b], KeyHolder::Device(None));
        let config = Arc::new(Config {
            log_level: None,
            debug: None,
            start_internal_bitcoind: false,
        });
        let mut state = WalletSettingsState::new(datadir.clone(), Arc::new(kept), config);
        let order: Vec<_> = state.keys_aliases.iter().map(|(fg, _)| *fg).collect();
        assert_eq!(order, [b, a]);
        assert_eq!(
            state.keys_aliases[1].1.value,
            crate::t!("installer-talia-cosigner")
        );

        // Its label cannot be typed over; the client's key's can.
        let daemon: Arc<dyn Daemon + Sync + Send> =
            Arc::new(Lianad::new(MockDaemon::new(Vec::new()).run()));
        let cache = Cache::default();
        let say = |state: &mut WalletSettingsState, m: view::Message| {
            let _ = state.update(daemon.clone(), &cache, Message::View(m));
        };
        say(
            &mut state,
            view::Message::Settings(view::SettingsMessage::FingerprintAliasEdited(
                a,
                "Mine now".into(),
            )),
        );
        assert_eq!(
            state.keys_aliases[1].1.value,
            crate::t!("installer-talia-cosigner")
        );

        // "Choose" opens the device list for the client's key only, and a
        // model picked closes it, on its way to being kept.
        say(
            &mut state,
            view::Message::Settings(view::SettingsMessage::ChooseKeyDevice(a)),
        );
        assert!(state.modal.is_none());
        say(
            &mut state,
            view::Message::Settings(view::SettingsMessage::ChooseKeyDevice(b)),
        );
        assert!(
            matches!(state.modal, Modal::KeyDevice { fingerprint, open: None } if fingerprint == b)
        );
        let guide = |m| view::Message::Device(view::DeviceMessage::Guide(m));
        say(
            &mut state,
            guide(crate::view::device::Message::Open(
                liana_ui::component::device::Brand::Ledger,
            )),
        );
        assert!(matches!(
            state.modal,
            Modal::KeyDevice { open: Some(_), .. }
        ));
        say(
            &mut state,
            guide(crate::view::device::Message::Pick(Model::LedgerNanoX)),
        );
        // A key that had no device: nothing replaced, no name asked.
        assert!(state.modal.is_none());
        assert!(state.saving_device);
        assert_eq!(
            state.holders[&b],
            KeyHolder::Device(Some(Model::LedgerNanoX))
        );

        // Talia: "Replace" here asks for the key's name too (decided
        // 2026-12-02); "Keep name" closes it.
        state.saving_device = false;
        say(
            &mut state,
            view::Message::Settings(view::SettingsMessage::ChooseKeyDevice(b)),
        );
        say(
            &mut state,
            guide(crate::view::device::Message::Pick(Model::Coldcard)),
        );
        assert!(matches!(&state.modal, Modal::RenameKey(r) if r.fingerprint == b));
        assert_eq!(state.holders[&b], KeyHolder::Device(Some(Model::Coldcard)));
        let device = |m| view::Message::Device(m);
        say(
            &mut state,
            device(view::DeviceMessage::Rename("Coldcard at home".into())),
        );
        assert!(matches!(&state.modal, Modal::RenameKey(r) if r.label.value == "Coldcard at home"));
        say(&mut state, device(view::DeviceMessage::KeepName));
        assert!(state.modal.is_none());
        // Saved: the dialog closes and the field beside it shows the label.
        say(
            &mut state,
            view::Message::Settings(view::SettingsMessage::ChooseKeyDevice(b)),
        );
        say(
            &mut state,
            guide(crate::view::device::Message::Pick(Model::Jade)),
        );
        assert!(matches!(&state.modal, Modal::RenameKey(_)));
        let _ = state.update(
            daemon.clone(),
            &cache,
            Message::KeyRenamed(b, Ok("Jade at home".into())),
        );
        assert!(state.modal.is_none());
        assert_eq!(
            state
                .keys_aliases
                .iter()
                .find(|(fg, _)| *fg == b)
                .map(|(_, v)| v.value.as_str()),
            Some("Jade at home")
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Talia: a key of ours is never offered a device (decided 2026-12-20).
    /// On a computer that has not fetched 21st Capital's key list yet, our
    /// keys read as the client's until the list arrives: the page then
    /// names them, lists them last and takes "Choose" away, and what the
    /// client typed for their own keys stays.
    #[tokio::test]
    async fn a_key_of_ours_learnt_while_the_page_is_open_loses_its_choose() {
        let root = std::env::temp_dir().join(format!("talia-learn-ours-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let datadir = LianaDirectory::new(root.clone());
        let a = Fingerprint::from_str("ffd63c8d").unwrap();
        let b = Fingerprint::from_str("de6eb005").unwrap();
        let wallet = Wallet::new(LianaDescriptor::from_str(DESC).unwrap());
        let config = Arc::new(Config {
            log_level: None,
            debug: None,
            start_internal_bitcoind: false,
        });
        let mut state = WalletSettingsState::new(datadir.clone(), Arc::new(wallet), config);
        let daemon: Arc<dyn Daemon + Sync + Send> =
            Arc::new(Lianad::new(MockDaemon::new(Vec::new()).run()));
        let cache = Cache::default();
        let say = |state: &mut WalletSettingsState, m: Message| {
            let _ = state.update(daemon.clone(), &cache, m);
        };
        let choose = |fg| {
            Message::View(view::Message::Settings(
                view::SettingsMessage::ChooseKeyDevice(fg),
            ))
        };

        // Our list is not known here yet: both keys read as the client's.
        assert_eq!(state.holders[&a], KeyHolder::Device(None));
        assert_eq!(state.holders[&b], KeyHolder::Device(None));
        say(
            &mut state,
            Message::View(view::Message::Settings(
                view::SettingsMessage::FingerprintAliasEdited(a, "My Ledger".into()),
            )),
        );
        say(&mut state, choose(b));
        assert!(matches!(state.modal, Modal::KeyDevice { fingerprint, .. } if fingerprint == b));

        // The list arrives: the second key is our co-signer.
        std::fs::write(
            root.join("talia-21c-keys.json"),
            serde_json::json!({ "cosigners": ["de6eb005"] }).to_string(),
        )
        .unwrap();
        say(
            &mut state,
            Message::TaliaCosign(crate::app::talia_cosign::Event::Cosigners),
        );
        assert_eq!(state.holders[&b], KeyHolder::Ours);
        assert_eq!(state.holders[&a], KeyHolder::Device(None));
        // Its device list closed, and "Choose" no longer opens one.
        assert!(state.modal.is_none());
        say(&mut state, choose(b));
        assert!(state.modal.is_none());
        // Named by the app and listed last; the client's label as typed.
        let rows: Vec<(Fingerprint, &str)> = state
            .keys_aliases
            .iter()
            .map(|(fg, name)| (*fg, name.value.as_str()))
            .collect();
        let cosigner = crate::t!("installer-talia-cosigner");
        assert_eq!(rows, [(a, "My Ledger"), (b, cosigner.as_str())]);
        // The client's own key still opens its list.
        say(&mut state, choose(a));
        assert!(matches!(state.modal, Modal::KeyDevice { fingerprint, .. } if fingerprint == a));
        let _ = std::fs::remove_dir_all(&root);
    }
}

/// Talia: a vault on a remote backend keeps what this computer knows of its
/// keys' devices (decided 2026-12-20). Its key names stay on the backend,
/// so its settings here held no key, and nothing was written to them later
/// either: after the setup every key read "Not set".
#[cfg(test)]
mod remote_vault_tests {
    use super::*;
    use liana_ui::component::device::{Link, Model, MODELS};
    use std::str::FromStr;

    const DESC: &str = "wsh(or_d(multi(2,[ffd63c8d/48'/1'/0'/2']tpubDExA3EC3iAsPxPhFn4j6gMiVup6V2eH3qKyk69RcTc9TTNRfFYVPad8bJD5FCHVQxyBT4izKsvr7Btd2R4xmQ1hZkvsqGBaeE82J71uTK4N/<0;1>/*,[de6eb005/48'/1'/0'/2']tpubDFGuYfS2JwiUSEXiQuNGdT3R7WTDhbaE6jbUhgYSSdhmfQcSx7ZntMPPv7nrkvAqjpj3jX9wbhSGMeKVao4qAzhbNyBi7iQmv5xxQk6H6jz/<0;1>/*),and_v(v:pkh([ffd63c8d/48'/1'/0'/2']tpubDExA3EC3iAsPxPhFn4j6gMiVup6V2eH3qKyk69RcTc9TTNRfFYVPad8bJD5FCHVQxyBT4izKsvr7Btd2R4xmQ1hZkvsqGBaeE82J71uTK4N/<2;3>/*),older(3))))#p9ax3xxp";

    #[tokio::test]
    async fn a_remote_vault_keeps_its_keys_devices_on_this_computer() {
        let root =
            std::env::temp_dir().join(format!("talia-remote-devices-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let datadir = LianaDirectory::new(root.clone());
        let network_dir = datadir.network_directory(Network::Signet);
        std::fs::create_dir_all(network_dir.path()).unwrap();
        let a = Fingerprint::from_str("ffd63c8d").unwrap();
        let b = Fingerprint::from_str("de6eb005").unwrap();
        let mut wallet = Arc::new(Wallet::new(LianaDescriptor::from_str(DESC).unwrap()));
        // As the setup writes it: the devices of the keys it read, no name.
        std::fs::write(
            network_dir.path().join(settings::SETTINGS_FILE_NAME),
            serde_json::json!({ "wallets": [{
                "name": "vault",
                "alias": null,
                "descriptor_checksum": wallet.descriptor_checksum,
                "pinned_at": null,
                "keys": [{
                    "name": "",
                    "master_fingerprint": "ffd63c8d",
                    "provider_key": null,
                    "device": settings::KeyDevice::of(Model::JadePlus),
                }],
                "hardware_wallets": [],
                "remote_backend_auth": { "email": "client@example.test", "wallet_id": "made-up" },
                "start_internal_bitcoind": null,
            }]})
            .to_string(),
        )
        .unwrap();
        let checksum = wallet.descriptor_checksum.clone();
        let saved = || {
            settings::WalletSettings::from_file(&network_dir, |w| w.descriptor_checksum == checksum)
                .unwrap()
                .unwrap()
        };
        assert!(saved().remote_backend_auth.is_some());

        // Opened again, the vault knows the device the setup read the key
        // from. The names are the backend's: none is read from here.
        let opened = |saved: &settings::WalletSettings| {
            Wallet::new(LianaDescriptor::from_str(DESC).unwrap()).with_devices_kept_here(saved)
        };
        assert_eq!(opened(&saved()).key_devices.get(&a), Some(&Model::JadePlus));
        assert_eq!(opened(&saved()).key_devices.get(&b), None);
        assert!(saved().keys_aliases().is_empty());

        // A device that proves a key later is written down too: every
        // model Talia knows, on a key the file had and on one it had not.
        for model in MODELS {
            for key in [a, b] {
                wallet = remember_key_devices(
                    datadir.clone(),
                    Network::Signet,
                    wallet,
                    vec![(key, model)],
                )
                .await
                .unwrap();
                assert_eq!(wallet.key_devices.get(&key), Some(&model));
                assert_eq!(opened(&saved()).key_devices.get(&key), Some(&model));
            }
        }
        assert!(saved().keys_aliases().is_empty());

        // How a key's device signs, and the name it holds the vault under.
        let wallet = remember_key_link(datadir.clone(), Network::Signet, wallet, a, Link::Qr)
            .await
            .unwrap();
        let wallet = keep_device_name(
            datadir.clone(),
            Network::Signet,
            wallet,
            "coldcard".into(),
            a,
            "My vault".into(),
        )
        .await
        .unwrap();
        let opened = opened(&saved());
        assert_eq!(opened.key_links.get(&a), Some(&Link::Qr));
        assert_eq!(opened.key_links, wallet.key_links);
        assert_eq!(opened.device_names, wallet.device_names);
        assert_eq!(opened.device_names.len(), 1);
        assert!(saved().remote_backend_auth.is_some());
        // The list of vaults names no number of keys for it, as before:
        // the two kept here for their devices are not the vault's count.
        assert_eq!(saved().keys.len(), 2);
        assert_eq!(saved().listed_key_count(), 0);
        let _ = std::fs::remove_dir_all(&root);
    }
}

/// Talia: Settings > Vault > Register on a Coldcard says "registered" only
/// once the client confirmed the vault on the Coldcard (decided
/// 2026-12-01): it returns from being sent the vault before that, and a
/// CANCEL there left the window saying it was done.
#[cfg(test)]
mod register_coldcard_tests {
    use super::*;
    use crate::{
        daemon::client::Lianad,
        hw::fake::{Bench, Harness, Window},
        utils::mock::Daemon as MockDaemon,
    };
    use liana_ui::component::device::Model;
    use std::{str::FromStr, time::Duration};

    const DESC: &str = "wsh(or_d(multi(2,[f714c228/48'/1'/0'/2']tpubDEwJnTwfKoMvu8AXXBPydBVWDpzNP5tatjjZ56q4TQioGL7iL9xzTbMoCCQ3tfGihtff7vtR4xsjcRuhZ7HWARVAkGZ1HZcpBhVdou76k7j/<0;1>/*,[2522f23c/48'/1'/0'/2']tpubDEoTU4bDW1EXN1rnLXnRfue1a7DeqjJcs39PkEeLcVXhVKzCnFo9yQX2EeeXJ6kh4hgbz5o9v7YAc1EE97AEJpJbKNmDxE3ZQo4msGPSp2J/<0;1>/*),and_v(v:thresh(1,pkh([f714c228/48'/1'/0'/2']tpubDEwJnTwfKoMvu8AXXBPydBVWDpzNP5tatjjZ56q4TQioGL7iL9xzTbMoCCQ3tfGihtff7vtR4xsjcRuhZ7HWARVAkGZ1HZcpBhVdou76k7j/<2;3>/*),a:pkh([2522f23c/48'/1'/0'/2']tpubDEoTU4bDW1EXN1rnLXnRfue1a7DeqjJcs39PkEeLcVXhVKzCnFo9yQX2EeeXJ6kh4hgbz5o9v7YAc1EE97AEJpJbKNmDxE3ZQo4msGPSp2J/<2;3>/*)),older(65535))))#9s8ekrce";

    struct Reg {
        modal: RegisterWalletModal,
        daemon: Arc<dyn Daemon + Sync + Send>,
        cache: Cache,
        /// Every "registered" the window showed.
        said_registered: usize,
    }

    impl Window for Reg {
        fn devices(&self) -> Option<&HardwareWallets> {
            Some(&self.modal.hws)
        }
        fn update(&mut self, message: Message) -> Task<Message> {
            let task = self.modal.update(self.daemon.clone(), &self.cache, message);
            if matches!(self.modal.ended, Some((_, true))) {
                self.said_registered += 1;
            }
            task
        }
    }

    fn window(tag: &str, coldcard: &Arc<Bench>) -> (Harness<Reg>, std::path::PathBuf) {
        let root = std::env::temp_dir().join(format!(
            "talia-register-coldcard-{tag}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let datadir = LianaDirectory::new(root.clone());
        let fp = Fingerprint::from_str("f714c228").unwrap();
        let wallet = Wallet::new(LianaDescriptor::from_str(DESC).unwrap())
            .with_alias(Some("Testvault".into()))
            .with_key_devices(HashMap::from([(fp, Model::ColdcardQ)]));
        let network_dir = datadir.network_directory(Network::Testnet4);
        std::fs::create_dir_all(network_dir.path()).unwrap();
        std::fs::write(
            network_dir.path().join(settings::SETTINGS_FILE_NAME),
            serde_json::json!({ "wallets": [{
                "name": wallet.name, "alias": "Testvault",
                "descriptor_checksum": wallet.descriptor_checksum, "pinned_at": null,
                "keys": [], "hardware_wallets": [], "remote_backend_auth": null,
                "start_internal_bitcoind": null,
            }]})
            .to_string(),
        )
        .unwrap();
        let modal = RegisterWalletModal::new(datadir.clone(), Arc::new(wallet), Network::Testnet4);
        let answers = (0..20).map(|_| (None, Ok(serde_json::json!({})))).collect();
        let daemon: Arc<dyn Daemon + Sync + Send> =
            Arc::new(Lianad::new(MockDaemon::new(answers).run()));
        let cache = Cache {
            datadir_path: datadir,
            network: Network::Testnet4,
            ..Cache::default()
        };
        let mut h = Harness::new(
            Reg {
                modal,
                daemon,
                cache,
                said_registered: 0,
            },
            vec![coldcard.clone()],
        );
        h.send(Message::View(view::Message::Device(
            view::DeviceMessage::Key(fp),
        )));
        (h, root)
    }

    #[tokio::test(start_paused = true)]
    async fn registered_once_the_client_confirms_on_the_coldcard() {
        let coldcard = Bench::coldcard("f714c228");
        let (mut h, root) = window("confirm", &coldcard);
        assert!(
            h.run_until(Duration::from_secs(20), |_| coldcard.question_open())
                .await,
            "{}",
            h.report()
        );
        // While its question is open: nothing said yet.
        h.run_for(Duration::from_secs(10)).await;
        assert_eq!(h.window.said_registered, 0, "{}", h.report());
        assert!(h.window.modal.warning.is_none());
        assert!(coldcard.press_enter());
        assert!(
            h.run_until(Duration::from_secs(10), |r| r.said_registered > 0)
                .await,
            "{}",
            h.report()
        );
        assert!(h.window.modal.warning.is_none());
        let _ = std::fs::remove_dir_all(root);
    }

    /// Talia: the window stays while the device registers the vault, a
    /// click beside it included (decided 2026-12-01): the device kept
    /// asking with no window behind it. Once registered it closes again.
    #[tokio::test(start_paused = true)]
    async fn the_window_stays_while_the_device_registers() {
        let coldcard = Bench::coldcard("f714c228");
        let (mut h, root) = window("stays", &coldcard);
        assert!(
            h.run_until(Duration::from_secs(20), |_| coldcard.question_open())
                .await,
            "{}",
            h.report()
        );
        assert!(h.window.modal.registering());
        let config = Arc::new(Config {
            log_level: None,
            debug: None,
            start_internal_bitcoind: false,
        });
        let mut page = WalletSettingsState::new(
            h.window.cache.datadir_path.clone(),
            h.window.modal.wallet.clone(),
            config,
        );
        let wallet = h.window.modal.wallet.clone();
        let datadir = h.window.cache.datadir_path.clone();
        page.modal = Modal::RegisterWallet(std::mem::replace(
            &mut h.window.modal,
            RegisterWalletModal::new(datadir, wallet, Network::Testnet4),
        ));
        let close = || Message::View(view::Message::Close);
        let _ = page.update(h.window.daemon.clone(), &h.window.cache, close());
        assert!(matches!(page.modal, Modal::RegisterWallet(_)));
        if let Modal::RegisterWallet(modal) = &mut page.modal {
            modal.processing = false;
        }
        let _ = page.update(h.window.daemon.clone(), &h.window.cache, close());
        assert!(matches!(page.modal, Modal::None));
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test(start_paused = true)]
    async fn a_vault_cancelled_on_the_coldcard_is_never_called_registered() {
        let coldcard = Bench::coldcard("f714c228");
        let (mut h, root) = window("cancel", &coldcard);
        assert!(
            h.run_until(Duration::from_secs(20), |_| coldcard.question_open())
                .await,
            "{}",
            h.report()
        );
        coldcard.press_cancel();
        assert!(
            h.run_until(Duration::from_secs(130), |r| r.modal.warning.is_some())
                .await,
            "{}",
            h.report()
        );
        assert_eq!(h.window.said_registered, 0);
        assert!(matches!(
            &h.window.modal.warning,
            Some(Error::Message(m)) if *m == crate::t!("hw-error-vault-not-confirmed")
        ));
        assert!(!h.window.modal.processing);
        let _ = std::fs::remove_dir_all(root);
    }
}
