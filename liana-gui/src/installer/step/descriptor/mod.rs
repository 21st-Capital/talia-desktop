pub mod editor;

use std::{
    collections::{HashMap, HashSet},
    str::FromStr,
};

use iced::{Subscription, Task};
use liana::{
    descriptors::LianaDescriptor,
    miniscript::bitcoin::{bip32::Fingerprint, Network},
};

use liana_ui::{component::form, widget::Element};

use async_hwi::DeviceKind;

use crate::{
    app::{settings::KeySetting, state::export::ExportModal},
    backup::Backup,
    export::{ImportExportMessage, ImportExportType, Progress},
    hw::{HardwareWallet, HardwareWallets},
    installer::{
        decrypt::{Decrypt, DecryptModal},
        message::{self, Message},
        step::import_descriptor::ImportDescriptorModal,
        step::talia_scan::{Importer, ScanMessage, ScanWindow},
        step::{Context, Step},
        view, Error,
    },
};

pub struct ImportDescriptor {
    network: Network,
    wrong_network: bool,
    error: Option<String>,
    modal: ImportDescriptorModal,
    imported_descriptor: form::Value<String>,
    imported_backup: Option<Backup>,
    imported_aliases: Option<HashMap<Fingerprint, KeySetting>>,
    paste_descriptor_expanded: bool,
    /// Talia Desktop: the camera window reading a vault's QR code.
    scan: Option<ScanWindow>,
    /// Talia Desktop: a public server was chosen before this step, so the
    /// vault will not use a Bitcoin Core node (decided 2026-11-30).
    public_server: bool,
}

impl ImportDescriptor {
    pub fn new(network: Network) -> Self {
        Self {
            network,
            imported_descriptor: form::Value::default(),
            wrong_network: false,
            error: None,
            modal: ImportDescriptorModal::None,
            imported_backup: None,
            imported_aliases: None,
            paste_descriptor_expanded: false,
            scan: None,
            public_server: false,
        }
    }

    fn check_descriptor(&mut self, network: Network) -> Option<LianaDescriptor> {
        if !self.imported_descriptor.value.is_empty() {
            if let Ok(desc) = LianaDescriptor::from_str(&self.imported_descriptor.value) {
                if network == Network::Bitcoin {
                    self.imported_descriptor.valid = desc.all_xpubs_net_is(network);
                } else {
                    self.imported_descriptor.valid = desc.all_xpubs_net_is(Network::Testnet);
                }
                if self.imported_descriptor.valid {
                    self.wrong_network = false;
                    Some(desc)
                } else {
                    self.wrong_network = true;
                    None
                }
            } else {
                self.imported_descriptor.valid = false;
                self.wrong_network = false;
                None
            }
        } else {
            self.wrong_network = false;
            self.imported_descriptor.valid = true;
            None
        }
    }
}

impl Step for ImportDescriptor {
    // ImportRemoteWallet is used instead
    fn skip(&self, ctx: &Context) -> bool {
        ctx.remote_backend.is_some()
    }

    fn load_context(&mut self, ctx: &Context) {
        self.public_server = ctx.public_server;
    }

    fn subscription(&self, hws: &HardwareWallets) -> Subscription<Message> {
        match &self.scan {
            Some(scan) => Subscription::batch([self.modal.subscriptions(hws), scan.subscription()]),
            None => self.modal.subscriptions(hws),
        }
    }

    fn update(&mut self, hws: &mut HardwareWallets, message: Message) -> Task<Message> {
        let task = match message {
            Message::TaliaScan(ScanMessage::Open) => {
                if self.scan.is_none() {
                    self.error = None;
                    let (scan, task) = ScanWindow::open(Importer::Backup);
                    self.scan = Some(scan);
                    Some(task)
                } else {
                    None
                }
            }
            Message::TaliaScan(msg) => match self.scan.as_mut() {
                Some(scan) => {
                    let (task, open) = scan.update(msg, self.network);
                    if !open {
                        self.scan = None;
                    }
                    Some(task)
                }
                None => None,
            },
            Message::DefineDescriptor(message::DefineDescriptor::ImportDescriptor(desc)) => {
                // If user manually change the descriptor, then the imported backup
                // becomes invalid;
                if desc != self.imported_descriptor.value {
                    self.imported_backup = None;
                    self.imported_aliases = None;
                }
                self.imported_descriptor.value = desc;
                self.check_descriptor(self.network);
                None
            }
            Message::DefineDescriptor(message::DefineDescriptor::ShowImportDescriptor(
                expanded,
            )) => {
                self.paste_descriptor_expanded = expanded;
                None
            }
            Message::ImportBackup => {
                self.imported_backup = None;
                let modal = ExportModal::new(None, ImportExportType::FromBackup(self.network));
                let launch = modal.launch(false);
                self.modal = ImportDescriptorModal::Export(modal);
                Some(launch)
            }
            Message::ImportExport(ImportExportMessage::Close) => {
                self.modal = ImportDescriptorModal::None;
                None
            }
            Message::ImportExport(ImportExportMessage::Progress(Progress::WalletFromBackup(r))) => {
                let (descriptor, network, aliases, backup) = r;
                if let Some(n) = network {
                    if self.network == n {
                        self.imported_backup = Some(backup);
                        self.imported_descriptor.value = descriptor.to_string();
                        self.imported_aliases = Some(aliases);
                    } else {
                        self.error = Some(crate::t!("installer-backup-network-mismatch"));
                    }
                } else {
                    // The backup have been inferred from a bare descriptor, we check whether
                    // the descriptor match any test network
                    if self.network != Network::Bitcoin {
                        self.imported_backup = Some(backup);
                        self.imported_descriptor.value = descriptor.to_string();
                        self.imported_aliases = Some(aliases);
                    } else {
                        self.error = Some(crate::t!("installer-backup-network-mismatch"));
                    }
                }
                None
            }
            Message::ImportExport(ImportExportMessage::Progress(Progress::EncryptedFile(
                bytes,
            ))) => {
                self.modal = ImportDescriptorModal::Decrypt(DecryptModal::new(bytes, self.network));
                None
            }
            Message::ImportExport(m) => Some(self.modal.update(Message::ImportExport(m))),
            Message::HardwareWalletUpdate => {
                if let ImportDescriptorModal::Decrypt(modal) = &mut self.modal {
                    modal.update_devices(hws)
                } else {
                    None
                }
            }
            Message::Decrypt(Decrypt::Close) => {
                if matches!(self.modal, ImportDescriptorModal::Decrypt(_)) {
                    self.modal = ImportDescriptorModal::None;
                }
                None
            }
            Message::Decrypt(Decrypt::Backup(mut backup))
                if matches!(self.modal, ImportDescriptorModal::Decrypt(_)) =>
            {
                let descriptor = backup.accounts.first().map(|acc| acc.descriptor.clone());
                if let Some(desc) = descriptor {
                    let network_matches = if self.network == Network::Bitcoin {
                        backup.network == Network::Bitcoin
                    } else {
                        backup.network != Network::Bitcoin
                    };
                    if network_matches {
                        // NOTE: we need to overwrite w/ correct network for testnets
                        // as non Mainnet keys / descriptor are parsed as Signet
                        backup.network = self.network;

                        self.imported_descriptor.value = desc;
                        self.imported_backup = Some(backup);
                        self.imported_aliases = None;
                        self.modal = ImportDescriptorModal::None;
                    } else {
                        self.modal = ImportDescriptorModal::None;
                        self.error = Some(crate::t!("installer-backup-network-mismatch"));
                    }
                } else {
                    self.modal = ImportDescriptorModal::None;
                    self.error = Some(crate::t!("installer-backup-descriptor-missing"));
                }
                None
            }
            Message::Decrypt(msg) => Some(self.modal.update(Message::Decrypt(msg))),
            _ => None,
        };
        task.unwrap_or(Task::none())
    }

    fn apply(&mut self, ctx: &mut Context) -> bool {
        ctx.bitcoin_config.network = self.network;
        // Set to true in order to force the registration process to be shown to user.
        ctx.hw_is_used = true;
        // descriptor forms for import or creation cannot be both empty or filled.
        if let Some(desc) = self.check_descriptor(self.network) {
            ctx.descriptor = Some(desc.clone());
            ctx.backup = Some(match &self.imported_backup {
                Some(backup) => backup.clone(),
                None => Backup::from_descriptor(desc, self.network),
            });
        } else {
            return false;
        }

        if let Some(aliases) = &self.imported_aliases {
            ctx.keys = aliases.clone();
        }

        if let Some(wallet_alias) = self.imported_backup.as_ref().and_then(|b| b.alias.clone()) {
            ctx.wallet_alias = wallet_alias;
        }
        true
    }

    fn revert(&self, ctx: &mut Context) {
        ctx.keys = HashMap::new();
        ctx.backup = None;
        ctx.descriptor = None;
        ctx.wallet_alias = String::new();
    }

    fn view<'a>(
        &'a self,
        _hws: &'a HardwareWallets,
        progress: (usize, usize),
        network: Network,
        email: Option<&'a str>,
    ) -> Element<'a, Message> {
        let content = view::import_descriptor(
            progress,
            network,
            email,
            &self.imported_descriptor,
            self.imported_backup.is_some(),
            self.wrong_network,
            self.error.as_ref(),
            self.paste_descriptor_expanded,
            !self.public_server,
        );
        let content = self.modal.view(content);
        match &self.scan {
            Some(scan) => scan.view(content),
            None => content,
        }
    }
}

impl From<ImportDescriptor> for Box<dyn Step> {
    fn from(s: ImportDescriptor) -> Box<dyn Step> {
        Box::new(s)
    }
}

pub struct RegisterDescriptor {
    descriptor: Option<LianaDescriptor>,
    processing: bool,
    chosen_hw: Option<usize>,
    hmacs: Vec<(Fingerprint, DeviceKind, Option<[u8; 32]>)>,
    registered: HashSet<Fingerprint>,
    error: Option<Error>,
    done: bool,
    /// Whether this step is part of the descriptor creation process. This is used to detect when
    /// it's instead shown as part of the descriptor *import* process, where we can't detect
    /// whether a signing device is used, to explicit this step is not required if the user isn't
    /// using a signing device.
    created_desc: bool,
    /// Talia: the client's keys whose devices register the vault, each
    /// with the device it was read from (decided 2026-12-08, as the signing
    /// window and Talia for iPhone list them). The devices were picked when
    /// the keys were added: the step never asks "Which device?" again.
    keys: Vec<crate::view::device::KeyChoice>,
    /// The key whose device's steps show: its row was pressed, or its
    /// device was just plugged in and has not started yet.
    guide: Option<Fingerprint>,
    /// "Another device" in the steps of the key shown.
    picked: crate::view::device::Picked,
    /// The keys whose device was asked already: a refusal or a failure is
    /// not asked again by itself. Its row asks again.
    asked: HashSet<Fingerprint>,
    /// The models of the devices on their cables that have not started
    /// yet, as last seen: a new one shows its key's steps.
    starting: Vec<liana_ui::component::device::Model>,
    /// The vault as a moving code, for a Krux.
    krux: crate::talia_krux::Krux,
    /// The key whose device just registered the vault or refused, while
    /// its last word shows.
    ended: crate::view::device::Ended,
    /// Talia: the vault's name on the devices, from the name the client
    /// chose (decided 2026-12-01).
    name: String,
    /// Talia: the name each device registered the vault under (decided
    /// 2026-12-01), kept in the vault's settings: the vault is talked to
    /// with it afterwards. A Coldcard or a Jade may hold another vault under
    /// the vault's own name, and gets a name of its own.
    names: Vec<crate::app::settings::DeviceName>,
    /// Talia: the model of each device that registered the vault (decided
    /// 2026-12-20): it holds that key, and the vault keeps it as the key's
    /// device where it knew none. A vault added from a backup, a
    /// descriptor or the phone knows no key's device: after the setup each
    /// key read "Not set", but a Ledger's, known by its registration.
    models: Vec<(Fingerprint, liana_ui::component::device::Model)>,
}

impl RegisterDescriptor {
    fn new(created_desc: bool) -> Self {
        Self {
            created_desc,
            descriptor: Default::default(),
            processing: Default::default(),
            chosen_hw: Default::default(),
            hmacs: Default::default(),
            registered: Default::default(),
            error: Default::default(),
            done: Default::default(),
            keys: Vec::new(),
            guide: None,
            picked: Default::default(),
            asked: HashSet::new(),
            starting: Vec::new(),
            krux: Default::default(),
            ended: None,
            name: String::new(),
            names: Vec::new(),
            models: Vec::new(),
        }
    }

    pub fn new_create_wallet() -> Self {
        Self::new(true)
    }

    pub fn new_import_wallet() -> Self {
        Self::new(false)
    }

    fn is_key(&self, fingerprint: Fingerprint) -> bool {
        self.keys.iter().any(|key| key.fingerprint == fingerprint)
    }

    /// Talia: the device of one of the vault's keys, plugged in and
    /// started, that has neither registered the vault nor been asked to
    /// (decided 2026-12-08): it is asked at once, the key shown first.
    /// Nothing while a device is at work or its last word shows.
    fn ready(&self, hws: &HardwareWallets) -> Option<usize> {
        if self.processing || self.ended.is_some() {
            return None;
        }
        let wanted = |fingerprint: Fingerprint, only: Option<Fingerprint>| {
            self.is_key(fingerprint)
                && !self.registered.contains(&fingerprint)
                && !self.asked.contains(&fingerprint)
                && only.is_none_or(|only| only == fingerprint)
        };
        let position = |only: Option<Fingerprint>| {
            hws.list.iter().position(|hw| {
                matches!(hw, HardwareWallet::Supported { fingerprint, .. }
                    if wanted(*fingerprint, only))
            })
        };
        self.guide
            .and_then(|guide| position(Some(guide)))
            .or_else(|| position(None))
    }

    /// Talia: a device of one of the keys' models was just plugged in and
    /// has not started (locked, its app closed): that key's steps show, so
    /// the client sees what to do on it (decided 2026-12-08). Liana cannot
    /// read its key yet, so the first key of that model still to register
    /// is the one shown.
    fn follow_starting(&mut self, hws: &HardwareWallets) {
        use crate::view::device::{state_of, Phase};
        let starting: Vec<liana_ui::component::device::Model> = hws
            .list
            .iter()
            .filter(|hw| !hw.is_supported() && state_of(hw, Phase::Idle).is_some())
            .filter_map(|hw| hw.model())
            .collect();
        let new: Vec<_> = starting
            .iter()
            .filter(|model| !self.starting.contains(model))
            .copied()
            .collect();
        self.starting = starting;
        if self.guide.is_some() || self.processing || self.ended.is_some() {
            return;
        }
        let plugged = |fingerprint: Fingerprint| {
            hws.list
                .iter()
                .any(|hw| hw.is_supported() && hw.fingerprint() == Some(fingerprint))
        };
        let key = self.keys.iter().find(|key| {
            !self.registered.contains(&key.fingerprint)
                && !plugged(key.fingerprint)
                && key
                    .model
                    .is_some_and(|model| new.iter().any(|seen| model.is(*seen)))
        });
        if let Some(key) = key {
            self.guide = Some(key.fingerprint);
            self.picked = Default::default();
        }
    }

    /// The vault goes to the device at `i`.
    fn register(&mut self, hws: &HardwareWallets, i: usize) -> Task<Message> {
        let Some(HardwareWallet::Supported {
            device,
            fingerprint,
            kind,
            ..
        }) = hws.list.get(i)
        else {
            return Task::none();
        };
        if self.registered.contains(fingerprint) {
            return Task::none();
        }
        let Some(descriptor) = self.descriptor.as_ref() else {
            return Task::none();
        };
        // Talia: the name as this device takes it, and on a Coldcard or a
        // Jade one none of its vaults has (decided 2026-12-01).
        let name = match hws.names_held(kind, *fingerprint) {
            Some(taken) => {
                crate::app::wallet::unique_device_name(&kind.to_string(), &self.name, &taken)
            }
            None => crate::app::wallet::fit_device_name(&kind.to_string(), &self.name),
        };
        tracing::info!("Registering the vault on {kind} {fingerprint}");
        self.asked.insert(*fingerprint);
        self.chosen_hw = Some(i);
        self.processing = true;
        self.ended = None;
        self.error = None;
        Task::perform(
            register_wallet(device.clone(), *fingerprint, name, descriptor.to_string()),
            Message::WalletRegistered,
        )
    }

    /// The next device ready, if any, is asked.
    fn next(&mut self, hws: &HardwareWallets) -> Task<Message> {
        match self.ready(hws) {
            Some(i) => self.register(hws, i),
            None => Task::none(),
        }
    }
}

/// Talia: the keys whose devices register the vault (decided 2026-12-08):
/// the ones the vault builder read from the client's own devices; for a
/// vault being imported, every key of its descriptor but 21st Capital's and
/// one kept on this computer. Each with its name and the device recorded
/// for it.
fn device_keys(ctx: &Context) -> Vec<crate::view::device::KeyChoice> {
    let fingerprints = if !ctx.device_keys.is_empty() {
        ctx.device_keys.clone()
    } else if let Some(descriptor) = &ctx.descriptor {
        use crate::app::view::signers::{Owner, Signers};
        let policy = descriptor.policy();
        let ours = crate::app::talia_cosign::our_keys();
        let hot = ctx
            .recovered_signer
            .as_ref()
            .map(|signer| signer.fingerprint());
        let mut fingerprints: Vec<Fingerprint> = Vec::new();
        for path in std::iter::once(policy.primary_path()).chain(policy.recovery_paths().values()) {
            for key in Signers::new(path, &HashSet::new(), ours.as_ref()).keys {
                let provider = ctx
                    .keys
                    .get(&key.fingerprint)
                    .is_some_and(|setting| setting.provider_key.is_some());
                if key.owner == Owner::Client
                    && Some(key.fingerprint) != hot
                    && !provider
                    && !fingerprints.contains(&key.fingerprint)
                {
                    fingerprints.push(key.fingerprint);
                }
            }
        }
        fingerprints
    } else {
        Vec::new()
    };
    fingerprints
        .into_iter()
        .map(|fingerprint| {
            let setting = ctx.keys.get(&fingerprint);
            crate::view::device::KeyChoice {
                fingerprint,
                name: setting
                    .map(|setting| setting.name.trim())
                    .filter(|name| !name.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| crate::t!("keys-vault-key")),
                model: setting
                    .and_then(|setting| setting.device.as_ref())
                    .and_then(|device| device.model()),
            }
        })
        .collect()
}

impl Step for RegisterDescriptor {
    fn load_context(&mut self, ctx: &Context) {
        // Talia: the name the client chose, as the devices take it (decided
        // 2026-12-01). A device registered under another name, before the
        // client went back and renamed the vault, registers it again. A
        // remote backend's vault being imported keeps its saved name.
        let name = ctx.vault_device_name();
        // we reset device registered set if the descriptor have changed.
        if self.descriptor != ctx.descriptor || self.name != name {
            self.registered = Default::default();
            self.hmacs = Default::default();
            self.names = Default::default();
            self.models = Default::default();
            self.asked = Default::default();
            self.done = false;
        }
        self.name = name;
        self.descriptor.clone_from(&ctx.descriptor);
        // The vault as the Krux loads it: its code, under the name the
        // devices are given.
        if let Some(descriptor) = &self.descriptor {
            self.krux = crate::talia_krux::Krux::showing(
                &crate::talia_krux::vault_frames(&descriptor.to_string(), &self.name)
                    .unwrap_or_default(),
            );
        }
        self.keys = device_keys(ctx);
        self.picked = Default::default();
        // One key: nothing to pick, straight to its device (as the
        // signing window).
        self.guide = match self.keys.as_slice() {
            [only] if !self.registered.contains(&only.fingerprint) => Some(only.fingerprint),
            _ => None,
        };
    }
    fn update(&mut self, hws: &mut HardwareWallets, message: Message) -> Task<Message> {
        match message {
            // A connected device's row: asked again, after a refusal too.
            Message::Select(i) => {
                if !self.processing {
                    return self.register(hws, i);
                }
            }
            // Talia: a key's row (decided 2026-12-08): its device asked
            // again when plugged in, its steps otherwise.
            Message::RegisterKey(fingerprint) => {
                if self.processing {
                    return Task::none();
                }
                let plugged = hws.list.iter().position(|hw| {
                    matches!(hw, HardwareWallet::Supported { fingerprint: f, .. }
                        if *f == fingerprint)
                });
                match plugged {
                    Some(i) if !self.registered.contains(&fingerprint) => {
                        return self.register(hws, i);
                    }
                    _ => {
                        self.guide = Some(fingerprint);
                        self.picked = Default::default();
                    }
                }
            }
            Message::RegisterKeys => {
                self.guide = None;
                self.picked = Default::default();
            }
            Message::HardwareWalletUpdate => {
                self.follow_starting(hws);
                return self.next(hws);
            }
            Message::DeviceEnded => {
                self.ended = None;
                return self.next(hws);
            }
            Message::WalletRegistered(res) => {
                self.processing = false;
                // The device's last word shows a moment: registered, or
                // refused.
                let chosen = self
                    .chosen_hw
                    .and_then(|i| hws.list.get(i))
                    .and_then(|hw| hw.fingerprint());
                let refused = matches!(
                    res,
                    Err(Error::HardwareWallet(async_hwi::Error::UserRefused))
                );
                self.ended = chosen
                    .filter(|_| res.is_ok() || refused)
                    .map(|fingerprint| (fingerprint, res.is_ok()));
                // Back to the keys once the device has answered.
                if chosen.is_some() && chosen == self.guide {
                    self.guide = None;
                    self.picked = Default::default();
                }
                let shown = match self.ended {
                    Some(_) => crate::view::device::end_shown(|| Message::DeviceEnded),
                    None => Task::none(),
                };
                self.chosen_hw = None;
                match res {
                    Ok((fingerprint, hmac, name)) => {
                        if let Some(hw_h) = hws
                            .list
                            .iter()
                            .find(|hw_h| hw_h.fingerprint() == Some(fingerprint))
                        {
                            self.registered.insert(fingerprint);
                            self.hmacs.push((fingerprint, *hw_h.kind(), hmac));
                            if let Some(model) = hw_h.model() {
                                self.models.retain(|(key, _)| *key != fingerprint);
                                self.models.push((fingerprint, model));
                            }
                            crate::app::settings::DeviceName::record(
                                &mut self.names,
                                &hw_h.kind().to_string(),
                                fingerprint,
                                &name,
                            );
                        }
                    }
                    Err(e) => {
                        if !matches!(e, Error::HardwareWallet(async_hwi::Error::UserRefused)) {
                            tracing::warn!("Registering the vault on the signing device: {e}");
                            self.error = Some(e)
                        }
                    }
                }
                return shown;
            }
            Message::Reload => {
                return self.load();
            }
            Message::Device(answer) => self.picked.update(answer),
            Message::Krux(message) => return self.krux.update(message).0.map(Message::Krux),
            Message::UserActionDone(done) => {
                self.done = done;
            }
            _ => {}
        };
        Task::none()
    }
    fn skip(&self, ctx: &Context) -> bool {
        !ctx.hw_is_used
    }
    fn apply(&mut self, ctx: &mut Context) -> bool {
        for (fingerprint, kind, token) in &self.hmacs {
            ctx.hws.push((*kind, *fingerprint, *token));
        }
        ctx.device_names.clone_from(&self.names);
        // Talia: a device that registered the vault holds that key
        // (decided 2026-12-20). Written down where the vault knows none,
        // or only the brand; a device the client named in the vault
        // builder stays as named.
        use crate::app::state::settings::wallet::{device_news, DeviceNews};
        for (fingerprint, model) in &self.models {
            let key = ctx.keys.entry(*fingerprint).or_insert_with(|| KeySetting {
                name: String::new(),
                master_fingerprint: *fingerprint,
                provider_key: None,
                device: None,
            });
            let kept = key.device.as_ref().and_then(|device| device.model());
            if device_news(kept, *model) == DeviceNews::Record {
                key.device = Some(crate::app::settings::KeyDevice::of(*model));
            }
        }
        true
    }
    fn subscription(&self, hws: &HardwareWallets) -> Subscription<Message> {
        let devices = hws.refresh().map(Message::HardwareWallets);
        // The code's clock, only while a Krux's steps show it.
        if view::register_shows_krux(&self.registration(hws)) {
            Subscription::batch([devices, self.krux.subscription().map(Message::Krux)])
        } else {
            devices
        }
    }
    fn load(&self) -> Task<Message> {
        Task::none()
    }
    fn view<'a>(
        &'a self,
        hws: &'a HardwareWallets,
        progress: (usize, usize),
        network: Network,
        email: Option<&'a str>,
    ) -> Element<'a, Message> {
        let desc = self.descriptor.as_ref().unwrap();

        view::register_descriptor(
            progress,
            network,
            email,
            desc,
            self.registration(hws),
            self.error.as_ref(),
            self.done,
            self.created_desc,
        )
    }
}

impl RegisterDescriptor {
    /// What the step's devices part draws.
    fn registration<'a>(&'a self, hws: &'a HardwareWallets) -> view::Registration<'a> {
        view::Registration {
            keys: &self.keys,
            hws: &hws.list,
            registered: &self.registered,
            processing: self.processing,
            chosen_hw: self.chosen_hw,
            ended: self.ended,
            guide: self.guide,
            picked: self.picked,
            krux: &self.krux,
        }
    }
}

async fn register_wallet(
    hw: std::sync::Arc<dyn async_hwi::HWI + Send + Sync>,
    fingerprint: Fingerprint,
    name: String,
    descriptor: String,
) -> Result<(Fingerprint, Option<[u8; 32]>, String), Error> {
    let hmac = hw
        .register_wallet(&name, &descriptor)
        .await
        .map_err(Error::from)?;
    Ok((fingerprint, hmac, name))
}

impl From<RegisterDescriptor> for Box<dyn Step> {
    fn from(s: RegisterDescriptor) -> Box<dyn Step> {
        Box::new(s)
    }
}

#[derive(Default)]
pub struct BackupDescriptor {
    done: bool,
    descriptor: Option<LianaDescriptor>,
    keys: HashMap<Fingerprint, KeySetting>,
    modal: Option<ExportModal>,
    error: Option<Error>,
    context: Option<Context>,
    help_open: bool,
    privacy_mode: bool,
}

impl Step for BackupDescriptor {
    fn subscription(&self, _hws: &HardwareWallets) -> Subscription<Message> {
        if let Some(modal) = &self.modal {
            if let Some(sub) = modal.subscription() {
                sub.map(|m| Message::ImportExport(ImportExportMessage::Progress(m)))
            } else {
                Subscription::none()
            }
        } else {
            Subscription::none()
        }
    }
    fn update(&mut self, _hws: &mut HardwareWallets, message: Message) -> Task<Message> {
        match message {
            Message::ImportExport(ImportExportMessage::Close) => {
                self.modal = None;
            }
            Message::ImportExport(m) => {
                if let Some(modal) = self.modal.as_mut() {
                    let task: Task<Message> = modal.update(m);
                    return task;
                };
            }
            Message::BackupDescriptor => {
                if let (None, Some(ctx)) = (&self.modal, self.context.as_ref()) {
                    let descriptor = ctx.descriptor.clone();
                    return Task::perform(
                        async move {
                            let descriptor = descriptor.ok_or(bip138::Error::String(Box::new(
                                crate::t!("installer-descriptor-missing"),
                            )))?;
                            Ok(Box::new(descriptor))
                        },
                        Message::ExportEncryptedDescriptor,
                    );
                }
            }
            Message::ExportEncryptedDescriptor(bytes) => {
                if self.modal.is_none() {
                    let bytes = match bytes {
                        Ok(b) => b,
                        Err(e) => {
                            tracing::error!("{e:?}");
                            self.error = Some(Error::Backup(e));
                            return Task::none();
                        }
                    };
                    let modal = ExportModal::new(
                        None,
                        ImportExportType::ExportEncryptedDescriptor {
                            descriptor: bytes,
                            store_common_paths: !self.privacy_mode,
                        },
                    );
                    let launch = modal.launch(true);
                    self.modal = Some(modal);
                    return launch;
                }
            }
            Message::UserActionDone(done) => {
                self.done = done;
            }
            Message::ShowBackupDescriptorHelp(open) => {
                self.help_open = open;
            }
            Message::BackupPrivacyMode(privacy_mode) => {
                self.privacy_mode = privacy_mode;
            }
            _ => {}
        }
        Task::none()
    }
    fn apply(&mut self, ctx: &mut Context) -> bool {
        ctx.encrypted_backup_privacy_mode = self.privacy_mode;
        true
    }
    fn load_context(&mut self, ctx: &Context) {
        self.context = Some(ctx.clone());
        if self.descriptor != ctx.descriptor {
            self.descriptor.clone_from(&ctx.descriptor);
            self.done = false;
        }
        self.keys = ctx
            .keys
            .values()
            .map(|k| (k.master_fingerprint, k.clone()))
            .collect();
    }
    fn view<'a>(
        &'a self,
        _hws: &'a HardwareWallets,
        progress: (usize, usize),
        network: Network,
        email: Option<&'a str>,
    ) -> Element<'a, Message> {
        let content = view::backup_descriptor(
            progress,
            network,
            email,
            self.descriptor.as_ref().expect("Must be a descriptor"),
            &self.keys,
            self.error.as_ref(),
            self.done,
            self.help_open,
            self.privacy_mode,
        );
        if let Some(modal) = &self.modal {
            modal.view(content)
        } else {
            content
        }
    }
}

impl From<BackupDescriptor> for Box<dyn Step> {
    fn from(s: BackupDescriptor) -> Box<dyn Step> {
        Box::new(s)
    }
}

#[cfg(test)]
mod register_tests {
    use super::*;
    use crate::{
        app::{settings::WalletId, wallet::Wallet},
        dir::LianaDirectory,
        hw::fake::{Bench, Poll},
        installer::context::RemoteBackend,
    };
    use iced::futures::StreamExt;
    use std::sync::Arc;

    const DESC: &str = "wsh(or_d(multi(2,[ffd63c8d/48'/1'/0'/2']tpubDExA3EC3iAsPxPhFn4j6gMiVup6V2eH3qKyk69RcTc9TTNRfFYVPad8bJD5FCHVQxyBT4izKsvr7Btd2R4xmQ1hZkvsqGBaeE82J71uTK4N/<0;1>/*,[de6eb005/48'/1'/0'/2']tpubDFGuYfS2JwiUSEXiQuNGdT3R7WTDhbaE6jbUhgYSSdhmfQcSx7ZntMPPv7nrkvAqjpj3jX9wbhSGMeKVao4qAzhbNyBi7iQmv5xxQk6H6jz/<0;1>/*),and_v(v:pkh([ffd63c8d/48'/1'/0'/2']tpubDExA3EC3iAsPxPhFn4j6gMiVup6V2eH3qKyk69RcTc9TTNRfFYVPad8bJD5FCHVQxyBT4izKsvr7Btd2R4xmQ1hZkvsqGBaeE82J71uTK4N/<2;3>/*),older(3))))#p9ax3xxp";
    /// Another vault, already on the devices.
    const OTHER: &str = "wsh(multi(1,[aabbccdd/48'/1'/0'/2']tpubDExA3EC3iAsPxPhFn4j6gMiVup6V2eH3qKyk69RcTc9TTNRfFYVPad8bJD5FCHVQxyBT4izKsvr7Btd2R4xmQ1hZkvsqGBaeE82J71uTK4N/<0;1>/*))";

    fn context(alias: &str) -> Context {
        let mut ctx = Context::new(
            Network::Testnet4,
            LianaDirectory::new(std::path::PathBuf::from("/")),
            RemoteBackend::None,
        );
        ctx.wallet_alias = alias.to_string();
        ctx.descriptor = Some(LianaDescriptor::from_str(DESC).unwrap());
        ctx
    }

    /// These devices plugged in, as the installer's device poll lists them;
    /// the poll lends them while it lives.
    fn plugged(benches: &[Arc<Bench>]) -> (HardwareWallets, Poll) {
        let mut hws = HardwareWallets::new(
            LianaDirectory::new(std::path::PathBuf::from("/")),
            Network::Testnet4,
        );
        let mut poll = Poll::default();
        let list = poll.tick(&hws, benches);
        let _ = hws.update(list);
        assert_eq!(hws.list.len(), benches.len());
        (hws, poll)
    }

    /// The client presses each device's row in turn; each registers.
    async fn register_all(step: &mut RegisterDescriptor, hws: &mut HardwareWallets) {
        for i in 0..hws.list.len() {
            let task = step.update(hws, Message::Select(i));
            let mut sent = Vec::new();
            if let Some(mut stream) = iced_runtime::task::into_stream(task) {
                while let Some(action) = stream.next().await {
                    if let iced_runtime::Action::Output(message) = action {
                        sent.push(message);
                    }
                }
            }
            for message in sent {
                let _ = step.update(hws, message);
            }
        }
    }

    /// The vault's keys as the vault builder hands them on: read from these
    /// devices.
    fn with_device_keys(
        ctx: &mut Context,
        keys: &[(&str, &str, liana_ui::component::device::Model)],
    ) {
        for (fingerprint, name, model) in keys {
            let fingerprint = Fingerprint::from_str(fingerprint).unwrap();
            ctx.device_keys.push(fingerprint);
            ctx.keys.insert(
                fingerprint,
                KeySetting {
                    name: name.to_string(),
                    master_fingerprint: fingerprint,
                    provider_key: None,
                    device: Some(crate::app::settings::KeyDevice::of(*model)),
                },
            );
        }
    }

    /// What a task sends back, as the installer hands it to the step.
    async fn sent(task: Task<Message>) -> Vec<Message> {
        let mut sent = Vec::new();
        if let Some(mut stream) = iced_runtime::task::into_stream(task) {
            while let Some(action) = stream.next().await {
                if let iced_runtime::Action::Output(message) = action {
                    sent.push(message);
                }
            }
        }
        sent
    }

    /// The step's answer to `message`, and what its task sends, handed back.
    async fn answer(step: &mut RegisterDescriptor, hws: &mut HardwareWallets, message: Message) {
        for message in sent(step.update(hws, message)).await {
            let _ = step.update(hws, message);
        }
    }

    /// Talia: the step lists the keys read from the client's own devices,
    /// each with its device, and asks no "Which device?" again (decided
    /// 2026-12-08). A key's device registers the vault as soon as the
    /// device list shows it plugged in and started, one device after the
    /// other, without a click, and only once.
    #[tokio::test]
    async fn each_keys_device_registers_the_vault_once_plugged_in() {
        use liana_ui::component::device::Model;
        let ledger = Bench::ledger("ffd63c8d");
        let jade = Bench::jade("de6eb005");
        let (mut hws, _poll) = plugged(&[ledger.clone(), jade.clone()]);
        let mut ctx = context("Family vault");
        with_device_keys(
            &mut ctx,
            &[
                ("ffd63c8d", "Ledger_Seed-A", Model::LedgerFlex),
                ("de6eb005", "Jade_Seed-B", Model::JadePlus),
            ],
        );
        let mut step = RegisterDescriptor::new_create_wallet();
        step.load_context(&ctx);
        let listed: Vec<_> = step
            .keys
            .iter()
            .map(|key| (key.name.as_str(), key.model))
            .collect();
        assert_eq!(
            listed,
            [
                ("Ledger_Seed-A", Some(Model::LedgerFlex)),
                ("Jade_Seed-B", Some(Model::JadePlus))
            ]
        );
        assert_eq!(step.guide, None);

        // The list comes in: the first key's device is asked at once.
        answer(&mut step, &mut hws, Message::HardwareWalletUpdate).await;
        assert_eq!(ledger.enrolled().len(), 1);
        assert!(jade.enrolled().is_empty());
        // Nothing else while the Ledger's last word shows.
        assert!(sent(step.update(&mut hws, Message::HardwareWalletUpdate))
            .await
            .is_empty());
        // Then the next device.
        answer(&mut step, &mut hws, Message::DeviceEnded).await;
        assert_eq!(jade.enrolled().len(), 1);
        let _ = step.update(&mut hws, Message::DeviceEnded);
        // Never asked twice.
        assert!(sent(step.update(&mut hws, Message::HardwareWalletUpdate))
            .await
            .is_empty());
        assert_eq!(ledger.enrolled().len(), 1);
        assert_eq!(jade.enrolled().len(), 1);
        assert_eq!(step.registered.len(), 2);
    }

    /// Talia: a device that failed is not asked again by itself, and its
    /// key's row asks it again (decided 2026-12-08). With one key, its
    /// device's steps show from the start.
    #[tokio::test]
    async fn a_failure_is_asked_again_by_its_row_only() {
        use crate::hw::fake::Mode;
        use liana_ui::component::device::Model;
        let ledger = Bench::ledger("ffd63c8d");
        ledger.set_mode(Mode::WrongChain);
        let (mut hws, _poll) = plugged(&[ledger.clone()]);
        let mut ctx = context("Family vault");
        with_device_keys(
            &mut ctx,
            &[("ffd63c8d", "Ledger_Seed-A", Model::LedgerFlex)],
        );
        let mut step = RegisterDescriptor::new_create_wallet();
        step.load_context(&ctx);
        assert_eq!(step.guide, Some(ledger.fingerprint));

        answer(&mut step, &mut hws, Message::HardwareWalletUpdate).await;
        assert!(step.error.is_some());
        assert!(step.registered.is_empty());
        assert!(sent(step.update(&mut hws, Message::HardwareWalletUpdate))
            .await
            .is_empty());

        ledger.set_mode(Mode::Normal);
        answer(
            &mut step,
            &mut hws,
            Message::RegisterKey(ledger.fingerprint),
        )
        .await;
        assert_eq!(ledger.enrolled().len(), 1);
        assert!(step.registered.contains(&ledger.fingerprint));
        assert!(step.error.is_none());
    }

    /// Talia: a device that holds no key of the vault is never asked
    /// (decided 2026-12-08). A vault being imported lists its descriptor's
    /// keys, whose devices are not known.
    #[tokio::test]
    async fn only_the_vaults_keys_devices_are_asked() {
        let stranger = Bench::ledger("aabbccdd");
        let (mut hws, _poll) = plugged(&[stranger.clone()]);
        let ctx = context("Family vault");
        let mut step = RegisterDescriptor::new_import_wallet();
        step.load_context(&ctx);
        let listed: Vec<_> = step
            .keys
            .iter()
            .map(|key| (key.fingerprint.to_string(), key.model))
            .collect();
        assert_eq!(
            listed,
            [
                ("ffd63c8d".to_string(), None),
                ("de6eb005".to_string(), None)
            ]
        );
        answer(&mut step, &mut hws, Message::HardwareWalletUpdate).await;
        assert!(stranger.enrolled().is_empty());
    }

    /// Talia: the names the devices registered the vault under at its
    /// setup are kept in its settings, and the vault talks to each device
    /// with its own (decided 2026-12-01). A Coldcard or a Jade holding
    /// another vault under the vault's name gets a name of its own, and is
    /// never asked under the other vault's.
    #[tokio::test]
    async fn the_names_devices_got_at_setup_are_kept() {
        let coldcard = Bench::coldcard("ffd63c8d").holding("Family-vault", OTHER);
        let jade = Bench::jade("de6eb005").holding("Family-vault", OTHER);
        let ledger = Bench::ledger("aabbccdd");
        let (mut hws, _poll) = plugged(&[coldcard.clone(), jade.clone(), ledger.clone()]);
        let mut ctx = context("Family vault");
        let mut step = RegisterDescriptor::new_create_wallet();
        step.load_context(&ctx);
        register_all(&mut step, &mut hws).await;
        // The vault's name as a Jade takes it, for every device (decided
        // 2026-12-20).
        assert_eq!(coldcard.enrolled(), ["Family-vault 2"]);
        assert_eq!(jade.enrolled(), ["Family-vault-2"]);
        assert_eq!(ledger.enrolled(), ["Family-vault"]);
        assert!(step.apply(&mut ctx));

        // The vault as the app loads it from its settings.
        let descriptor = LianaDescriptor::from_str(DESC).unwrap();
        let id = WalletId::new(
            descriptor
                .to_string()
                .split_once('#')
                .unwrap()
                .1
                .to_string(),
            Some(1),
        );
        let settings = crate::installer::local_wallet_settings(&ctx, &id);
        let wallet = Wallet::new(descriptor)
            .load_from_settings(settings)
            .unwrap();
        assert_eq!(
            wallet.name_on("coldcard", coldcard.fingerprint),
            "Family-vault 2"
        );
        assert_eq!(wallet.name_on("jade", jade.fingerprint), "Family-vault-2");
        assert_eq!(wallet.name_on("ledger", ledger.fingerprint), "Family-vault");
        // Its devices hold it under two names: no one saved name serves
        // Liana, and the vault keeps the client's.
        assert_eq!(wallet.name, "Family-vault");
    }

    /// Talia: a vault whose only device holding it by name took another
    /// name at setup (its Jade held the vault's name for another vault) is
    /// saved under the name the Jade holds, the one Liana asks it for
    /// (decided 2026-12-20).
    #[tokio::test]
    async fn a_vault_is_saved_under_the_name_its_jade_took() {
        let jade = Bench::jade("de6eb005").holding("Family-vault", OTHER);
        let (mut hws, _poll) = plugged(&[jade.clone()]);
        let mut ctx = context("Family vault");
        let mut step = RegisterDescriptor::new_create_wallet();
        step.load_context(&ctx);
        register_all(&mut step, &mut hws).await;
        assert_eq!(jade.enrolled(), ["Family-vault-2"]);
        assert!(step.apply(&mut ctx));
        let id = WalletId::new("p9ax3xxp".to_string(), Some(1));
        let settings = crate::installer::local_wallet_settings(&ctx, &id);
        assert_eq!(settings.name, "Family-vault-2");
    }

    /// Talia: a device that registers the vault at setup is kept as its
    /// key's device (decided 2026-12-20). A vault added from a backup, a
    /// descriptor or the phone knew no key's device, so after the setup
    /// each key read "Not set", but a Ledger's, known by its registration.
    /// For a vault on the client's own node and on a remote backend.
    #[tokio::test]
    async fn the_devices_that_register_a_vault_are_kept_as_its_keys_devices() {
        use liana_ui::component::device::Model;
        let descriptor = || LianaDescriptor::from_str(DESC).unwrap();
        let id = WalletId::new(
            descriptor()
                .to_string()
                .split_once('#')
                .unwrap()
                .1
                .to_string(),
            Some(1),
        );
        let (a, b) = (
            Fingerprint::from_str("ffd63c8d").unwrap(),
            Fingerprint::from_str("de6eb005").unwrap(),
        );
        // Every kind of device that plugs in, two at a time.
        let pairs = [
            (Bench::ledger("ffd63c8d"), Bench::bitbox("de6eb005")),
            (Bench::jade("ffd63c8d"), Bench::coldcard("de6eb005")),
        ];
        let mut models = Vec::new();
        for (first, second) in pairs {
            let (mut hws, _poll) = plugged(&[first.clone(), second.clone()]);
            let seen: Vec<Model> = hws.list.iter().filter_map(|hw| hw.model()).collect();
            assert_eq!(seen.len(), 2);
            models.extend(seen.clone());
            // The vault as a backup or a descriptor brings it: no device.
            let mut ctx = context("Family vault");
            let mut step = RegisterDescriptor::new_import_wallet();
            step.load_context(&ctx);
            register_all(&mut step, &mut hws).await;
            assert_eq!(step.registered.len(), 2);
            assert!(step.apply(&mut ctx));

            let settings = crate::installer::local_wallet_settings(&ctx, &id);
            // The list of vaults names no number of keys, as before: the
            // file knows the keys of the devices it saw, not the vault's.
            assert_eq!(settings.listed_key_count(), 0);
            let wallet = Wallet::new(descriptor())
                .load_from_settings(settings)
                .unwrap();
            assert_eq!(wallet.key_devices.get(&a), Some(&seen[0]));
            assert_eq!(wallet.key_devices.get(&b), Some(&seen[1]));
            // On a remote backend: the same two, kept on this computer.
            let remote: Vec<_> = crate::installer::remote_key_devices(&ctx)
                .iter()
                .map(|key| {
                    (
                        key.master_fingerprint,
                        key.device.as_ref().and_then(|device| device.model()),
                    )
                })
                .collect();
            assert!(remote.contains(&(a, Some(seen[0]))));
            assert!(remote.contains(&(b, Some(seen[1]))));
            assert_eq!(remote.len(), 2);
            // The names stay as they were: none is made up.
            assert!(ctx.keys.values().all(|key| key.name.is_empty()));
        }
        // The four brands, as their cables name them.
        assert_eq!(
            models[..3],
            [Model::LedgerNanoX, Model::BitBox02, Model::Jade]
        );
        assert_eq!(
            models[3].brand(),
            liana_ui::component::device::Brand::Coldcard
        );

        // What the vault builder recorded stays: the client named a Jade
        // Plus there, and its cable only says "Jade". A brand alone learns
        // its model.
        let (jade, ledger) = (Bench::jade("ffd63c8d"), Bench::ledger("de6eb005"));
        let (mut hws, _poll) = plugged(&[jade.clone(), ledger.clone()]);
        let mut ctx = context("Family vault");
        with_device_keys(
            &mut ctx,
            &[
                ("ffd63c8d", "Jade_Seed-A", Model::JadePlus),
                ("de6eb005", "Ledger_Seed-B", Model::Ledger),
            ],
        );
        let mut step = RegisterDescriptor::new_create_wallet();
        step.load_context(&ctx);
        register_all(&mut step, &mut hws).await;
        assert!(step.apply(&mut ctx));
        let kept = |ctx: &Context, key: &Fingerprint| {
            ctx.keys[key]
                .device
                .as_ref()
                .and_then(|device| device.model())
        };
        assert_eq!(kept(&ctx, &a), Some(Model::JadePlus));
        assert_eq!(kept(&ctx, &b), Some(Model::LedgerNanoX));
        assert_eq!(ctx.keys[&a].name, "Jade_Seed-A");
        assert_eq!(
            crate::installer::local_wallet_settings(&ctx, &id).listed_key_count(),
            2
        );
    }

    /// Talia: a vault made on the remote backend is saved under the name
    /// its devices were registered with, the one the app talks to them
    /// with (decided 2026-12-01): a Ledger or a Jade was registered under
    /// the client's name and asked as "Liana-<checksum>".
    #[tokio::test]
    async fn a_remote_vaults_devices_hold_its_saved_name() {
        let ledger = Bench::ledger("ffd63c8d");
        let jade = Bench::jade("de6eb005");
        let (mut hws, _poll) = plugged(&[ledger.clone(), jade.clone()]);
        // The backend is chosen after the devices register.
        let mut ctx = context("Family vault");
        let mut step = RegisterDescriptor::new_create_wallet();
        step.load_context(&ctx);
        register_all(&mut step, &mut hws).await;
        assert!(step.apply(&mut ctx));

        // What `create_remote_wallet` saves the vault under, on the backend
        // and here; the app loads a remote vault with the backend's name.
        let saved = ctx.vault_device_name();
        let wallet = Wallet::new(LianaDescriptor::from_str(DESC).unwrap())
            .with_name(saved)
            .with_alias(Some(ctx.wallet_alias.clone()));
        assert_eq!(
            [wallet.name_on("ledger", ledger.fingerprint)],
            ledger.enrolled().as_slice()
        );
        assert_eq!(
            [wallet.name_on("jade", jade.fingerprint)],
            jade.enrolled().as_slice()
        );
        // A remote vault being imported keeps its saved name only once the
        // backend's vault is chosen.
        ctx.remote_wallet_name = Some("Liana-p9ax3xxp".to_string());
        assert_eq!(ctx.vault_device_name(), "Family-vault");
    }
}
