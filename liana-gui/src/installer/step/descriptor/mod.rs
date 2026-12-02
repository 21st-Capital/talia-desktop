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
    /// Talia: the device the client picked while none is plugged in
    /// (decided 2026-11-30).
    picked: crate::view::device::Picked,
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
            picked: Default::default(),
            krux: Default::default(),
            ended: None,
            name: String::new(),
            names: Vec::new(),
        }
    }

    pub fn new_create_wallet() -> Self {
        Self::new(true)
    }

    pub fn new_import_wallet() -> Self {
        Self::new(false)
    }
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
        let mut map = HashMap::new();
        for key in ctx.keys.values().filter(|k| !k.name.is_empty()) {
            map.insert(key.master_fingerprint, key.name.clone());
        }
    }
    fn update(&mut self, hws: &mut HardwareWallets, message: Message) -> Task<Message> {
        match message {
            Message::Select(i) => {
                if let Some(HardwareWallet::Supported {
                    device,
                    fingerprint,
                    kind,
                    ..
                }) = hws.list.get(i)
                {
                    if !self.registered.contains(fingerprint) {
                        let descriptor = self.descriptor.as_ref().unwrap();
                        // Talia: the name as this device takes it, and on a
                        // Coldcard or a Jade one none of its vaults has
                        // (decided 2026-12-01).
                        let name = match hws.names_held(kind, *fingerprint) {
                            Some(taken) => crate::app::wallet::unique_device_name(
                                &kind.to_string(),
                                &self.name,
                                &taken,
                            ),
                            None => {
                                crate::app::wallet::fit_device_name(&kind.to_string(), &self.name)
                            }
                        };
                        self.chosen_hw = Some(i);
                        self.processing = true;
                        self.error = None;
                        return Task::perform(
                            register_wallet(
                                device.clone(),
                                *fingerprint,
                                name,
                                descriptor.to_string(),
                            ),
                            Message::WalletRegistered,
                        );
                    }
                }
            }
            Message::DeviceEnded => self.ended = None,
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
        true
    }
    fn subscription(&self, hws: &HardwareWallets) -> Subscription<Message> {
        let devices = hws.refresh().map(Message::HardwareWallets);
        // The code's clock, only while the Krux's step shows it.
        if self.picked.model.is_some_and(|model| model.by_qr()) {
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
            &hws.list,
            &self.registered,
            self.error.as_ref(),
            self.processing,
            self.chosen_hw,
            self.done,
            self.created_desc,
            self.picked,
            &self.krux,
            self.ended,
        )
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

    /// Talia: the names the devices registered the vault under at its
    /// setup are kept in its settings, and the vault talks to each device
    /// with its own (decided 2026-12-01). A Coldcard or a Jade holding
    /// another vault under the vault's name gets a name of its own, and is
    /// never asked under the other vault's.
    #[tokio::test]
    async fn the_names_devices_got_at_setup_are_kept() {
        let coldcard = Bench::coldcard("ffd63c8d").holding("Family vault", OTHER);
        let jade = Bench::jade("de6eb005").holding("Family-vault", OTHER);
        let ledger = Bench::ledger("aabbccdd");
        let (mut hws, _poll) = plugged(&[coldcard.clone(), jade.clone(), ledger.clone()]);
        let mut ctx = context("Family vault");
        let mut step = RegisterDescriptor::new_create_wallet();
        step.load_context(&ctx);
        register_all(&mut step, &mut hws).await;
        assert_eq!(coldcard.enrolled(), ["Family vault 2"]);
        assert_eq!(jade.enrolled(), ["Family-vault-2"]);
        assert_eq!(ledger.enrolled(), ["Family vault"]);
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
            "Family vault 2"
        );
        assert_eq!(wallet.name_on("jade", jade.fingerprint), "Family-vault-2");
        assert_eq!(wallet.name_on("ledger", ledger.fingerprint), "Family vault");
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
        assert_eq!(ctx.vault_device_name(), "Family vault");
    }
}
