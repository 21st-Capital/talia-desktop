use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};

use iced::{Subscription, Task};
use liana_ui::{widget::modal::Modal, widget::Element};
use tokio::task::JoinHandle;

use crate::{
    app::{
        self,
        view::{export::export_modal, Close},
    },
    daemon::Daemon,
    export::{self, get_path, ImportExportMessage, ImportExportState, ImportExportType, Progress},
};

#[derive(Debug)]
pub struct ExportModal {
    path: Option<PathBuf>,
    handle: Option<Arc<Mutex<JoinHandle<()>>>>,
    state: ImportExportState,
    error: Option<export::Error>,
    daemon: Option<Arc<dyn Daemon + Sync + Send>>,
    import_export_type: ImportExportType,
}

impl app::state::psbt::Modal for ExportModal {
    fn subscription(&self) -> Subscription<app::Message> {
        self.subscription()
            .map(|s| s.map(|m| app::Message::Export(ImportExportMessage::Progress(m))))
            .unwrap_or(Subscription::none())
    }

    fn update(
        &mut self,
        _daemon: Arc<dyn Daemon + Sync + Send>,
        message: app::Message,
        _tx: &mut crate::daemon::model::SpendTx,
    ) -> Task<app::Message> {
        if let app::Message::Export(m) = message {
            self.update(m)
        } else {
            Task::none()
        }
    }

    fn view<'a>(
        &'a self,
        content: Element<'a, app::view::Message>,
    ) -> Element<'a, app::view::Message> {
        self.view(content)
    }
}

/// Talia: the name a save or open dialog offers, each a Talia name
/// (decided 2026-12-01). Opening a file reads what it holds, so a file
/// saved under a Liana name still imports.
fn default_file_name(kind: &ImportExportType, date: &str) -> String {
    let checksum = |descriptor: &liana::descriptors::LianaDescriptor| {
        descriptor
            .to_string()
            .split_once('#')
            .map(|(_, checksum)| checksum.to_string())
            .unwrap_or_default()
    };
    match kind {
        ImportExportType::Transactions => format!("talia-transactions-{date}.csv"),
        ImportExportType::ExportPsbt(_) => format!("talia-psbt-{date}.psbt"),
        ImportExportType::ExportXpub(_) | ImportExportType::ImportXpub(_) => "talia.pub".into(),
        ImportExportType::Descriptor(descriptor) => {
            format!("talia-descriptor-{}.txt", checksum(descriptor))
        }
        ImportExportType::ExportEncryptedDescriptor { descriptor, .. } => {
            match checksum(descriptor) {
                checksum if checksum.is_empty() => "talia.bip138".into(),
                checksum => format!("talia-{checksum}.bip138"),
            }
        }
        ImportExportType::ImportPsbt(_) => "psbt.psbt".into(),
        ImportExportType::ImportDescriptor(_) => "descriptor.txt".into(),
        ImportExportType::ExportLabels => format!("talia-labels-{date}.jsonl"),
        ImportExportType::ExportProcessBackup(..) => format!("talia-backup-{date}.json"),
        ImportExportType::FromBackup(_) | ImportExportType::ImportBackup { .. } => {
            "talia-backup.json".to_string()
        }
    }
}

impl ExportModal {
    #[allow(clippy::new_without_default)]
    pub fn new(
        daemon: Option<Arc<dyn Daemon + Sync + Send>>,
        export_type: ImportExportType,
    ) -> Self {
        Self {
            path: None,
            handle: None,
            state: ImportExportState::Init,
            error: None,
            daemon,
            import_export_type: export_type,
        }
    }

    pub fn modal_title(&self) -> String {
        match self.import_export_type {
            ImportExportType::Transactions => crate::t!("export-title-transactions"),
            ImportExportType::ExportPsbt(_) => crate::t!("export-title-export-psbt"),
            ImportExportType::ExportXpub(_) => crate::t!("export-title-export-xpub"),
            ImportExportType::ImportXpub(_) => crate::t!("export-title-import-xpub"),
            ImportExportType::ExportProcessBackup(..) => crate::t!("export-title-export-backup"),
            ImportExportType::ExportEncryptedDescriptor { .. } => {
                crate::t!("export-title-export-encrypted-descriptor")
            }
            ImportExportType::Descriptor(_) => crate::t!("export-title-export-descriptor"),
            ImportExportType::ExportLabels => crate::t!("export-title-export-labels"),
            ImportExportType::ImportPsbt(_) => crate::t!("export-title-import-psbt"),
            ImportExportType::ImportDescriptor(_) => crate::t!("export-title-import-descriptor"),
            ImportExportType::ImportBackup { .. } => crate::t!("export-title-restore-backup"),
            ImportExportType::FromBackup(_) => crate::t!("export-title-import-wallet-backup"),
        }
    }

    pub fn default_filename(&self) -> String {
        let date = chrono::Local::now().format("%Y-%m-%dT%H-%M-%S").to_string();
        default_file_name(&self.import_export_type, &date)
    }

    pub fn launch<M: From<ImportExportMessage> + Send + 'static>(&self, write: bool) -> Task<M> {
        Task::perform(get_path(self.default_filename(), write), move |m| {
            ImportExportMessage::Path(m).into()
        })
    }

    pub fn update<M: From<ImportExportMessage> + Send + 'static>(
        &mut self,
        message: ImportExportMessage,
    ) -> Task<M> {
        match message {
            ImportExportMessage::Progress(m) => match m {
                Progress::Started(handle) => {
                    self.handle = Some(handle);
                    self.state = ImportExportState::Progress(0.0);
                }
                Progress::Progress(p) => {
                    if let ImportExportState::Progress(_) = self.state {
                        self.state = ImportExportState::Progress(p);
                    }
                }
                Progress::Finished | Progress::Ended => self.state = ImportExportState::Ended,
                Progress::KeyAliasesConflict(ref sender) => {
                    if let ImportExportType::ImportBackup {
                        network_dir,
                        wallet,
                        ..
                    } = &self.import_export_type
                    {
                        self.import_export_type = ImportExportType::ImportBackup {
                            network_dir: network_dir.clone(),
                            wallet: wallet.clone(),
                            overwrite_labels: None,
                            overwrite_aliases: Some(sender.clone()),
                        };
                    }
                }
                Progress::LabelsConflict(ref sender) => {
                    if let ImportExportType::ImportBackup {
                        network_dir,
                        wallet,
                        ..
                    } = &self.import_export_type
                    {
                        self.import_export_type = ImportExportType::ImportBackup {
                            network_dir: network_dir.clone(),
                            wallet: wallet.clone(),
                            overwrite_labels: Some(sender.clone()),
                            overwrite_aliases: None,
                        };
                    }
                }
                Progress::Error(e) => {
                    tracing::warn!("Import or export: {e}");
                    self.error = Some(e.clone());
                }
                Progress::None => {}
                Progress::Xpub(xpub_str) => {
                    if matches!(self.import_export_type, ImportExportType::ExportXpub(_)) {
                        self.state = ImportExportState::Ended;
                    }
                    return Task::perform(async {}, move |_| {
                        ImportExportMessage::Xpub(xpub_str.clone()).into()
                    });
                }
                Progress::Descriptor(_) => {
                    if matches!(
                        self.import_export_type,
                        ImportExportType::ImportDescriptor(_)
                    ) {
                        self.state = ImportExportState::Ended;
                    }
                }
                Progress::UpdateAliases(map) => {
                    return Task::perform(async {}, move |_| {
                        ImportExportMessage::UpdateAliases(map.clone()).into()
                    });
                }
                Progress::WalletFromBackup(_) | Progress::EncryptedFile(_) | Progress::Psbt(_) => {}
            },
            ImportExportMessage::TimedOut => {
                self.stop(ImportExportState::TimedOut);
            }
            ImportExportMessage::UserStop => {
                self.stop(ImportExportState::Aborted);
            }
            ImportExportMessage::Path(p) => {
                if let Some(path) = p {
                    self.path = Some(path);
                    self.start();
                } else {
                    return Task::perform(async {}, |_| ImportExportMessage::Close.into());
                }
            }
            ImportExportMessage::Close | ImportExportMessage::Open => { /* unreachable */ }
            ImportExportMessage::Overwrite => {
                if let ImportExportType::ImportBackup {
                    overwrite_labels,
                    overwrite_aliases,
                    ..
                } = &mut self.import_export_type
                {
                    if let Some(sender) = overwrite_labels.take() {
                        return Task::perform(
                            async move {
                                if sender.send(true).await.is_err() {
                                    tracing::error!(
                                        "ExportModal.update(): fail to send labels NACK"
                                    );
                                }
                            },
                            |_| ImportExportMessage::Ignore.into(),
                        );
                    } else if let Some(sender) = overwrite_aliases.take() {
                        return Task::perform(
                            async move {
                                if sender.send(true).await.is_err() {
                                    tracing::error!(
                                        "ExportModal.update(): fail to send aliases NACK"
                                    );
                                }
                            },
                            |_| ImportExportMessage::Ignore.into(),
                        );
                    }
                }
            }
            ImportExportMessage::Ignore => {
                if let ImportExportType::ImportBackup {
                    overwrite_labels,
                    overwrite_aliases,
                    ..
                } = &mut self.import_export_type
                {
                    if let Some(sender) = overwrite_labels.take() {
                        return Task::perform(
                            async move {
                                if sender.send(false).await.is_err() {
                                    tracing::error!(
                                        "ExportModal.update(): fail to send labels NACK"
                                    );
                                }
                            },
                            |_| ImportExportMessage::Ignore.into(),
                        );
                    } else if let Some(sender) = overwrite_aliases.take() {
                        return Task::perform(
                            async move {
                                if sender.send(false).await.is_err() {
                                    tracing::error!(
                                        "ExportModal.update(): fail to send aliases NACK"
                                    );
                                }
                            },
                            |_| ImportExportMessage::Ignore.into(),
                        );
                    }
                }
            }
            ImportExportMessage::UpdateAliases(_) => { /* unexpected */ }
            ImportExportMessage::Xpub(_) => { /* unexpected */ }
        }
        Task::none()
    }

    pub fn view<'a, M>(&'a self, content: Element<'a, M>) -> Element<'a, M>
    where
        M: 'a + Close + Clone + From<export::ImportExportMessage> + 'static,
    {
        let modal = Modal::new(
            content,
            export_modal(
                &self.state,
                self.error.as_ref(),
                &self.modal_title(),
                &self.import_export_type,
            ),
        );
        match self.state {
            ImportExportState::TimedOut
            | ImportExportState::Aborted
            | ImportExportState::Ended
            | ImportExportState::Closed => modal.on_blur(Some(M::close())),
            _ => modal,
        }
        .into()
    }

    pub fn start(&mut self) {
        self.state = ImportExportState::Started;
    }

    pub fn stop(&mut self, state: ImportExportState) {
        if let Some(handle) = self.handle.take() {
            handle.lock().expect("poisoned").abort();
            self.state = state;
        }
    }

    pub fn subscription(&self) -> Option<Subscription<export::Progress>> {
        if let Some(path) = &self.path {
            match &self.state {
                ImportExportState::Started | ImportExportState::Progress(_) => {
                    Some(crate::utils::subscription::run_with_id(
                        self.modal_title(),
                        export::export_subscription(
                            self.daemon.clone(),
                            path.to_path_buf(),
                            self.import_export_type.clone(),
                        ),
                    ))
                }
                _ => None,
            }
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{str::FromStr, sync::Arc};

    use liana::{descriptors::LianaDescriptor, miniscript::bitcoin::Network};

    use super::default_file_name;
    use crate::{app::wallet::Wallet, dir::LianaDirectory, export::ImportExportType};

    const DESC: &str = "wsh(or_d(multi(2,[ffd63c8d/48'/1'/0'/2']tpubDExA3EC3iAsPxPhFn4j6gMiVup6V2eH3qKyk69RcTc9TTNRfFYVPad8bJD5FCHVQxyBT4izKsvr7Btd2R4xmQ1hZkvsqGBaeE82J71uTK4N/<0;1>/*,[de6eb005/48'/1'/0'/2']tpubDFGuYfS2JwiUSEXiQuNGdT3R7WTDhbaE6jbUhgYSSdhmfQcSx7ZntMPPv7nrkvAqjpj3jX9wbhSGMeKVao4qAzhbNyBi7iQmv5xxQk6H6jz/<0;1>/*),and_v(v:pkh([ffd63c8d/48'/1'/0'/2']tpubDExA3EC3iAsPxPhFn4j6gMiVup6V2eH3qKyk69RcTc9TTNRfFYVPad8bJD5FCHVQxyBT4izKsvr7Btd2R4xmQ1hZkvsqGBaeE82J71uTK4N/<2;3>/*),older(3))))#p9ax3xxp";

    /// Talia: every file the client saves is offered under a Talia name
    /// (decided 2026-12-01).
    #[test]
    fn every_saved_file_has_a_talia_name() {
        let date = "2026-12-01T12-05-38";
        let descriptor = LianaDescriptor::from_str(DESC).unwrap();
        let wallet = Arc::new(Wallet::new(descriptor.clone()));
        let config = Arc::new(crate::app::config::Config {
            log_level: None,
            debug: None,
            start_internal_bitcoind: false,
        });
        let name = |kind: ImportExportType| default_file_name(&kind, date);
        assert_eq!(
            name(ImportExportType::ExportProcessBackup(
                LianaDirectory::new(std::env::temp_dir()),
                Network::Testnet4,
                config,
                wallet,
            )),
            "talia-backup-2026-12-01T12-05-38.json"
        );
        assert_eq!(
            name(ImportExportType::Transactions),
            "talia-transactions-2026-12-01T12-05-38.csv"
        );
        assert_eq!(
            name(ImportExportType::ExportPsbt(String::new())),
            "talia-psbt-2026-12-01T12-05-38.psbt"
        );
        assert_eq!(
            name(ImportExportType::ExportXpub(String::new())),
            "talia.pub"
        );
        assert_eq!(
            name(ImportExportType::ImportXpub(Network::Bitcoin)),
            "talia.pub"
        );
        assert_eq!(
            name(ImportExportType::Descriptor(descriptor.clone())),
            "talia-descriptor-p9ax3xxp.txt"
        );
        assert_eq!(
            name(ImportExportType::ExportEncryptedDescriptor {
                descriptor: Box::new(descriptor),
                store_common_paths: true,
            }),
            "talia-p9ax3xxp.bip138"
        );
        assert_eq!(
            name(ImportExportType::ExportLabels),
            "talia-labels-2026-12-01T12-05-38.jsonl"
        );
        assert_eq!(
            name(ImportExportType::FromBackup(Network::Bitcoin)),
            "talia-backup.json"
        );
    }
}
