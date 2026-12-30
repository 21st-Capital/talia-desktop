use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use iced::{widget::operation, Subscription, Task};
use liana::{
    descriptors::LianaPolicy,
    miniscript::bitcoin::{
        address::NetworkUnchecked, bip32::Fingerprint, psbt::Psbt, Address, Network, Txid,
    },
};
use lianad::commands::CoinStatus;

use liana_ui::component::toast;
use liana_ui::{widget::modal, widget::Element};

use crate::daemon::model::LabelsLoader;
use crate::export::{ImportExportMessage, ImportExportType, Progress};
use crate::{
    app::{
        cache::Cache,
        error::Error,
        menu::Menu,
        message::Message,
        state::{
            fiat_converter_for_wallet,
            label::{label_item_from_str, LabelsEdited},
        },
        talia_autosave::{self, AutoSave},
        talia_cosign::{self, CosignModal},
        talia_layers,
        talia_rescue::{self, RescueModal},
        talia_sent::{Replaces, Sent},
        view::{
            self,
            signers::{Devices, Requests, Signers},
        },
        wallet::{Wallet, WalletError},
    },
    daemon::{
        model::{LabelItem, Labelled, SpendStatus, SpendTx},
        Daemon,
    },
    dir::LianaDirectory,
    hw::{HardwareWallet, HardwareWallets},
};

use super::export::ExportModal;

pub trait Modal {
    fn load(&self, _daemon: Arc<dyn Daemon + Sync + Send>) -> Task<Message> {
        Task::none()
    }
    fn subscription(&self) -> Subscription<Message> {
        Subscription::none()
    }
    fn update(
        &mut self,
        _daemon: Arc<dyn Daemon + Sync + Send>,
        _message: Message,
        _tx: &mut SpendTx,
    ) -> Task<Message> {
        Task::none()
    }
    fn view<'a>(&'a self, content: Element<'a, view::Message>) -> Element<'a, view::Message>;
}

#[allow(clippy::large_enum_variant)]
pub enum PsbtModal {
    Sign(SignModal),
    Broadcast(BroadcastModal),
    Delete(DeleteModal),
    Export(ExportModal),
    TaliaCosign(CosignModal),
    TaliaRescue(RescueModal),
}

impl<'a> AsRef<dyn Modal + 'a> for PsbtModal {
    fn as_ref(&self) -> &(dyn Modal + 'a) {
        match &self {
            Self::Sign(a) => a,
            Self::Broadcast(a) => a,
            Self::Delete(a) => a,
            Self::Export(a) => a,
            Self::TaliaCosign(a) => a,
            Self::TaliaRescue(a) => a,
        }
    }
}

impl<'a> AsMut<dyn Modal + 'a> for PsbtModal {
    fn as_mut(&mut self) -> &mut (dyn Modal + 'a) {
        match self {
            Self::Sign(a) => a,
            Self::Broadcast(a) => a,
            Self::Delete(a) => a,
            Self::Export(a) => a,
            Self::TaliaCosign(a) => a,
            Self::TaliaRescue(a) => a,
        }
    }
}

impl Modal for RescueModal {
    fn update(
        &mut self,
        _daemon: Arc<dyn Daemon + Sync + Send>,
        message: Message,
        _tx: &mut SpendTx,
    ) -> Task<Message> {
        RescueModal::update(self, message)
    }
    fn view<'a>(&'a self, content: Element<'a, view::Message>) -> Element<'a, view::Message> {
        RescueModal::view(self, content)
    }
}

impl Modal for CosignModal {
    fn update(
        &mut self,
        _daemon: Arc<dyn Daemon + Sync + Send>,
        message: Message,
        _tx: &mut SpendTx,
    ) -> Task<Message> {
        CosignModal::update(self, message)
    }
    fn view<'a>(&'a self, content: Element<'a, view::Message>) -> Element<'a, view::Message> {
        CosignModal::view(self, content)
    }
}

pub struct PsbtState {
    pub wallet: Arc<Wallet>,
    pub desc_policy: LianaPolicy,
    pub tx: SpendTx,
    pub saved: bool,
    pub warning: Option<Error>,
    pub labels_edited: LabelsEdited,
    pub modal: Option<PsbtModal>,
    /// Talia: the later layer a rebuild is preparing (app/talia_layers).
    pub layer_busy: Option<u16>,
    pub layer_error: Option<String>,
    /// Talia: this payment from Send was built again for a later layer.
    pub rebuilt_for_layer: bool,
    /// Talia: a new payment's draft saves itself (app/talia_autosave).
    pub autosave: AutoSave,
    /// Talia: the recipient Send's "Use all" gave the rest to, when it built
    /// this payment; "Use this layer" keeps every other payment's amounts
    /// exact (decided 2026-12-01).
    pub send_all_to: Option<Address<NetworkUnchecked>>,
    /// Talia: it was just sent from here: its Sent page shows in the draft's
    /// place (app/talia_sent, decided 2026-12-30).
    pub sent: Option<Sent>,
}

impl PsbtState {
    pub fn new(wallet: Arc<Wallet>, tx: SpendTx, saved: bool) -> Self {
        Self {
            desc_policy: wallet.main_descriptor.policy(),
            wallet,
            labels_edited: LabelsEdited::default(),
            warning: None,
            modal: None,
            tx,
            saved,
            layer_busy: None,
            layer_error: None,
            rebuilt_for_layer: false,
            autosave: AutoSave::default(),
            send_all_to: None,
            sent: None,
        }
    }

    /// Talia: save this new payment's draft by itself, with its notes, as
    /// Liana's Save did (app/talia_autosave, decided 2026-11-30). Also "Try
    /// again" after a save that failed.
    pub fn autosave(&mut self, daemon: Arc<dyn Daemon + Sync + Send>) -> Task<Message> {
        self.autosave.status = Some(talia_autosave::Status::Saving);
        talia_autosave::save_task(
            daemon,
            self.tx.psbt.clone(),
            labels_to_save(&self.tx),
            self.autosave.replaces,
        )
    }

    /// Talia: the draft the next build of the same attempt replaces
    /// (app/talia_autosave): this one once saved, while nothing holds it;
    /// while it is not saved, the one this attempt saved before it.
    pub fn draft_to_replace(&self) -> Option<Txid> {
        if self.saved {
            talia_autosave::replaceable(&self.tx, self.autosave.asked_us)
        } else {
            self.autosave.replaces
        }
    }

    /// Talia: a rescue not saved yet is saved first, so the signed file can
    /// be opened into it later; one already saved, as a new payment saves
    /// itself, is not saved twice (decided 2026-11-30).
    pub fn rescue_save_first(
        &self,
        daemon: Arc<dyn Daemon + Sync + Send>,
    ) -> Option<talia_rescue::SaveFirst> {
        (!self.saved).then(|| talia_rescue::SaveFirst {
            daemon,
            psbt: self.tx.psbt.clone(),
            labels: labels_to_save(&self.tx),
        })
    }

    /// Talia: the draft was just saved another way (app/talia_autosave): it
    /// reads as saved, and the draft this attempt saved before goes.
    fn saved_now(&mut self, daemon: Arc<dyn Daemon + Sync + Send>) -> Task<Message> {
        if self.autosave.status.is_some() {
            self.autosave.status = Some(talia_autosave::Status::Saved);
        }
        match self.autosave.replaces.take() {
            Some(old) if old != self.tx.psbt.unsigned_tx.compute_txid() => {
                talia_autosave::replace_task(daemon, old)
            }
            _ => Task::none(),
        }
    }

    pub fn interrupt(&mut self) {
        self.modal = None;
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let modal = if let Some(modal) = &self.modal {
            modal.as_ref().subscription()
        } else {
            Subscription::none()
        };
        // Talia: our co-signer fingerprints, for the co-signing button.
        Subscription::batch([modal, talia_cosign::subscription()])
    }

    /// Talia: whether the screen offers "Ask 21st Capital to co-sign"
    /// (decided 2026-11-28).
    pub fn talia_cosign_offered(&self) -> bool {
        talia_cosign::offered(
            &self.tx.psbt,
            self.saved,
            self.tx.status == SpendStatus::Unsigned,
            &talia_layers::path_in_play(&self.tx, &self.desc_policy),
        )
    }

    /// Talia: whether the screen offers "Ask 21st Capital to rescue"
    /// (decided 2026-11-29).
    pub fn talia_rescue_offered(&self) -> bool {
        talia_rescue::offered(
            &self.tx,
            &self.desc_policy,
            talia_rescue::rescue_keys().as_deref(),
        )
    }

    /// Talia: the "Timelocked layers" card, when the screen offers it
    /// (decided 2026-11-29).
    pub fn talia_layers_card(&self, cache: &Cache) -> Option<talia_layers::Card> {
        let keep_showing = self.layer_busy.is_some() || self.layer_error.is_some();
        if !keep_showing && !talia_layers::offered(&self.tx, &self.desc_policy) {
            return None;
        }
        let rescue = talia_cosign::our_keys().and_then(|(_, rescue)| rescue);
        let layers = talia_layers::layers(
            &self.tx,
            &self.desc_policy,
            cache.coins(),
            cache.blockheight(),
            rescue.as_deref(),
        );
        if layers.is_empty() {
            return None;
        }
        let signing = matches!(&self.modal, Some(PsbtModal::Sign(m)) if m.is_signing());
        Some(talia_layers::Card {
            layers,
            busy: self.layer_busy,
            error: self.layer_error.clone(),
            enabled: self.modal.is_none() && !signing,
        })
    }

    pub fn load(&self, daemon: Arc<dyn Daemon + Sync + Send>) -> Task<Message> {
        if let Some(modal) = &self.modal {
            modal.as_ref().load(daemon)
        } else {
            Task::none()
        }
    }

    pub fn update(
        &mut self,
        daemon: Arc<dyn Daemon + Sync + Send>,
        cache: &Cache,
        message: Message,
    ) -> Task<Message> {
        let was_saved = self.saved;
        let task = self.update_inner(daemon.clone(), cache, message);
        // Talia: saved another way (signed, or a rescue saved on its way): the
        // draft this attempt saved before is replaced now (app/talia_autosave).
        let task = if !was_saved && self.saved {
            Task::batch([task, self.saved_now(daemon)])
        } else {
            task
        };
        // Talia: the signing window's last row offers what the screen offers.
        let requests = Requests {
            cosign: self.talia_cosign_offered(),
            rescue: self.talia_rescue_offered(),
            // The window has its own way to each key.
            sign: false,
            cosign_requested: talia_cosign::requested::was_requested(
                &self.tx.psbt.unsigned_tx.compute_txid(),
            ),
        };
        if let Some(PsbtModal::Sign(modal)) = &mut self.modal {
            modal.requests = requests;
            modal.facts.name = Some(modal.name_in_view());
        }
        task
    }

    /// Talia: whether one of our requests may start: nothing else is open,
    /// or only the signing window with no device at work (its last row is
    /// where the request is asked for; decided 2026-11-30).
    fn free_for_request(&self) -> bool {
        // Not while the draft saves itself: the request would save it twice.
        // Nor while a later layer's payment is built (decided 2026-12-01).
        if self.autosave.saving() || self.layer_busy.is_some() {
            return false;
        }
        match &self.modal {
            None => true,
            Some(PsbtModal::Sign(modal)) => !modal.is_signing(),
            Some(_) => false,
        }
    }

    fn update_inner(
        &mut self,
        daemon: Arc<dyn Daemon + Sync + Send>,
        cache: &Cache,
        message: Message,
    ) -> Task<Message> {
        // Talia: a rescue saved on its way to our website (decided 2026-11-30).
        if let Message::TaliaRescue(talia_rescue::Event::Sent { saved: true, .. }) = &message {
            self.saved = true;
        }
        // Talia: the co-sign request reached 21st Capital: the draft keeps
        // that mark, also after a restart (decided 2026-12-01).
        if let Message::TaliaCosign(talia_cosign::Event::Sent(Ok(_))) = &message {
            if matches!(
                self.modal,
                Some(PsbtModal::TaliaCosign(CosignModal::Sending))
            ) {
                talia_cosign::requested::mark(self.tx.psbt.unsigned_tx.compute_txid());
            }
        }
        // Talia: a key renamed in the signing window: the page names it so
        // too (decided 2026-12-01). The window itself is told below.
        if let Message::KeyRenamed(fingerprint, Ok(label)) = &message {
            self.wallet = super::rename_key::renamed(&self.wallet, *fingerprint, label);
        }
        match message {
            Message::View(view::Message::ExportPsbt) => {
                if self.modal.is_none() && self.layer_busy.is_none() {
                    let psbt_str = self.tx.psbt.to_string();
                    let modal = ExportModal::new(None, ImportExportType::ExportPsbt(psbt_str));
                    let launch = modal.launch(true);
                    self.modal = Some(PsbtModal::Export(modal));
                    return launch;
                }
            }
            Message::View(view::Message::ImportPsbt) => {
                if self.modal.is_none() && self.layer_busy.is_none() {
                    let modal = ExportModal::new(
                        Some(daemon.clone()),
                        ImportExportType::ImportPsbt(Some(self.tx.psbt.unsigned_tx.compute_txid())),
                    );
                    let launch = modal.launch(false);
                    self.modal = Some(PsbtModal::Export(modal));
                    return launch;
                }
            }
            Message::View(view::Message::ImportExport(ImportExportMessage::Close)) => {
                if matches!(self.modal, Some(PsbtModal::Export(_))) {
                    self.modal = None;
                }
            }
            Message::View(view::Message::ImportExport(m)) => {
                if let Some(PsbtModal::Export(modal)) = self.modal.as_mut() {
                    return modal.update(m);
                }
            }
            Message::View(view::Message::Spend(view::SpendTxMessage::Cancel)) => {
                // Talia: the transaction is on the device: the window stays
                // until the device has answered (decided 2026-11-30). It
                // used to hide, leaving the device waiting unseen.
                if let Some(PsbtModal::Sign(modal)) = &self.modal {
                    // Talia: unless the device has not answered for minutes
                    // (decided 2026-12-01): a device that froze left no way
                    // out but quitting the app.
                    if (modal.on_the_device() && !modal.silent()) || modal.saving() {
                        return Task::none();
                    }
                }

                self.modal = None;
            }
            Message::View(view::Message::Spend(view::SpendTxMessage::Delete)) => {
                self.modal = Some(PsbtModal::Delete(DeleteModal::default()));
            }
            // Talia: a key's device just kept (an answer to "Which device?",
            // or a device that signed): the page shows it at once (decided
            // 2026-11-30).
            Message::WalletUpdated(Ok(wallet)) if wallet.id() == self.wallet.id() => {
                self.wallet = wallet;
            }
            // Talia: a key's own Sign (decided 2026-11-30): the signing
            // window, open on that key as if it had been picked there.
            Message::View(view::Message::Spend(view::SpendTxMessage::SignWith(fingerprint))) => {
                if self.layer_busy.is_some() {
                    return Task::none();
                }
                let open = self.update_inner(
                    daemon.clone(),
                    cache,
                    Message::View(view::Message::Spend(view::SpendTxMessage::Sign)),
                );
                let key = self.update_inner(
                    daemon,
                    cache,
                    Message::View(view::Message::Device(view::DeviceMessage::Key(fingerprint))),
                );
                return Task::batch([open, key]);
            }
            Message::View(view::Message::Spend(view::SpendTxMessage::Sign)) => {
                // Talia: nothing is signed while "Use this layer" builds the
                // payment again (decided 2026-12-01): the rebuild replaces
                // the transaction, and the old draft.
                if self.layer_busy.is_some() {
                    return Task::none();
                }
                if let Some(PsbtModal::Sign(SignModal { display_modal, .. })) = &mut self.modal {
                    *display_modal = true;
                    return Task::none();
                }

                let modal = SignModal::new(
                    self.tx.signers(),
                    self.wallet.clone(),
                    cache.datadir_path.clone(),
                    cache.network,
                    self.saved,
                    self.tx.recovery_timelock(),
                    // A BitBox's first page names how many keys the vault
                    // has (decided 2026-11-30); a Coldcard, a Jade and a
                    // Krux name the vault and list its keys.
                    crate::view::device::about_vault(
                        crate::view::device::sign_facts(&self.tx),
                        &self.wallet.main_descriptor,
                        &self.wallet.registration_name(),
                    ),
                );
                let cmd = modal.load(daemon);
                self.modal = Some(PsbtModal::Sign(modal));
                return cmd;
            }
            Message::View(view::Message::Spend(view::SpendTxMessage::Broadcast)) => {
                let outpoints: Vec<_> = self.tx.coins.keys().cloned().collect();
                return Task::perform(
                    async move {
                        let txids: HashSet<Txid> = daemon
                            .list_coins(&[CoinStatus::Spending], &outpoints)
                            .await?
                            .coins
                            .iter()
                            .filter_map(|c| c.spend_info.map(|info| info.txid))
                            .collect();
                        // Talia: the Sent page tells a speed-up and a cancel
                        // by what they replace (decided 2026-12-30). Unread,
                        // it says "Sent", and sending goes on.
                        let transactions = if txids.is_empty() {
                            Vec::new()
                        } else {
                            let txids: Vec<Txid> = txids.iter().copied().collect();
                            daemon.get_history_txs(&txids).await.unwrap_or_else(|e| {
                                tracing::warn!("What the draft replaces could not be read: {e}");
                                Vec::new()
                            })
                        };
                        Ok(Replaces {
                            txids,
                            transactions,
                        })
                    },
                    Message::BroadcastModal,
                );
            }
            // Talia: "Try again" after a save that failed (app/talia_autosave).
            Message::View(view::Message::Spend(view::SpendTxMessage::Save)) => {
                if !self.saved && !self.autosave.saving() {
                    return self.autosave(daemon);
                }
            }
            Message::TaliaAutoSave(talia_autosave::Event::Saved { txid, result }) => {
                // Only the answer for the draft on screen, while it waits for one.
                if self.autosave.saving() && txid == self.tx.psbt.unsigned_tx.compute_txid() {
                    // A failed save is also said at the top of the screen,
                    // where errors show, and taken away once a save works
                    // (decided 2026-11-30).
                    let not_saved = crate::t!("psbt-autosave-failed");
                    match result {
                        Ok(()) => {
                            self.saved = true;
                            self.autosave.status = Some(talia_autosave::Status::Saved);
                            // The save replaced it already.
                            self.autosave.replaces = None;
                            if matches!(&self.warning, Some(Error::Message(m)) if *m == not_saved) {
                                self.warning = None;
                            }
                        }
                        Err(e) => {
                            tracing::warn!("Talia: the draft {txid} could not be saved: {e}");
                            self.autosave.status = Some(talia_autosave::Status::Failed);
                            // Talia: the sentence itself, not "Unknown
                            // error" (decided 2026-11-30).
                            self.warning = Some(Error::Message(not_saved));
                        }
                    }
                }
            }
            Message::View(view::Message::TaliaCosign(talia_cosign::Action::Ask)) => {
                if self.free_for_request() && self.talia_cosign_offered() {
                    // Never replaced from now on (app/talia_autosave).
                    self.autosave.asked_us = true;
                    self.modal = Some(PsbtModal::TaliaCosign(CosignModal::Sending));
                    return talia_cosign::send_task(&self.tx.psbt);
                }
            }
            Message::View(view::Message::TaliaRescue(talia_rescue::Action::Ask)) => {
                if self.free_for_request() && self.talia_rescue_offered() {
                    // Never replaced from now on (app/talia_autosave).
                    self.autosave.asked_us = true;
                    self.modal = Some(PsbtModal::TaliaRescue(RescueModal::Sending));
                    let label = self
                        .wallet
                        .alias
                        .clone()
                        .unwrap_or_else(|| self.wallet.name.clone());
                    let save = self.rescue_save_first(daemon.clone());
                    return talia_rescue::send_task(
                        talia_rescue::rescue_of(
                            &self.tx.psbt,
                            &self.wallet.main_descriptor,
                            &label,
                            cache.network,
                        ),
                        save,
                    );
                }
            }
            Message::View(view::Message::TaliaRescue(talia_rescue::Action::Close)) => {
                if matches!(self.modal, Some(PsbtModal::TaliaRescue(_))) {
                    self.modal = None;
                }
            }
            // Talia: "Book a meeting" closes the dialog on the way to Support
            // (decided 2026-12-01).
            Message::View(view::Message::TaliaRescue(talia_rescue::Action::BookMeeting)) => {
                if matches!(
                    &self.modal,
                    Some(PsbtModal::TaliaRescue(RescueModal::Failed(e))) if e.offers_meeting()
                ) {
                    self.modal = None;
                    return talia_rescue::book_meeting();
                }
            }
            Message::View(view::Message::TaliaLayers(talia_layers::Action::Use(timelock))) => {
                if self.modal.is_none()
                    && self.layer_busy.is_none()
                    && !self.autosave.saving()
                    && talia_layers::offered(&self.tx, &self.desc_policy)
                {
                    self.layer_busy = Some(timelock);
                    self.layer_error = None;
                    let tip = cache.blockheight();
                    return talia_layers::rebuild_task(
                        daemon,
                        self.wallet.main_descriptor.clone(),
                        self.tx.clone(),
                        timelock,
                        talia_layers::layer_coins(cache.coins(), timelock, tip),
                        tip,
                        self.saved,
                        self.send_all_to.clone(),
                    );
                }
            }
            Message::TaliaLayers(talia_layers::Event::Rebuilt(res)) => {
                self.layer_busy = None;
                match res {
                    Ok(psbt) => {
                        self.tx = talia_layers::rebuilt_tx(
                            &self.tx,
                            *psbt,
                            cache.coins(),
                            &self.wallet.main_descriptor,
                            cache.network,
                            cache.blockheight(),
                        );
                        self.layer_error = None;
                        self.rebuilt_for_layer = true;
                        // A saved draft was replaced by the rebuild itself;
                        // a new payment's draft not saved yet saves itself
                        // now (app/talia_autosave).
                        if !self.saved && self.autosave.status.is_some() {
                            return self.autosave(daemon);
                        }
                    }
                    Err(e) => self.layer_error = Some(e.message()),
                }
            }
            Message::View(view::Message::TaliaCosign(talia_cosign::Action::Close)) => {
                if matches!(self.modal, Some(PsbtModal::TaliaCosign(_))) {
                    self.modal = None;
                }
            }
            Message::View(view::Message::Label(_, _)) | Message::LabelsUpdated(_) => {
                match self.labels_edited.update(
                    daemon,
                    message,
                    std::iter::once(&mut self.tx).map(|tx| tx as &mut dyn LabelsLoader),
                ) {
                    Ok(cmd) => {
                        return cmd;
                    }
                    Err(e) => {
                        self.warning = Some(e);
                    }
                };
            }
            Message::Updated(Ok(_)) => {
                self.saved = true;
                if let Some(modal) = self.modal.as_mut() {
                    let cmd = modal.as_mut().update(daemon.clone(), message, &mut self.tx);
                    // The daemon gave us the status when it listed the psbt, signing here makes it
                    // stale. Not once broadcast: the coins only show the spend after the next poll.
                    if self.tx.status != SpendStatus::Broadcast {
                        self.tx
                            .refresh_status(&self.wallet.main_descriptor, cache.blockheight());
                    }
                    // if modal is only the pending notif then we remove it once the psbt was
                    // updated.
                    if let PsbtModal::Sign(SignModal { display_modal, .. }) = modal {
                        if !*display_modal {
                            self.modal = None;
                        }
                    }
                    return cmd;
                }
            }
            // Talia: a save that fails once no window is open is said on the
            // page (decided 2026-12-01), never dropped.
            Message::Updated(Err(e)) if self.modal.is_none() => {
                self.warning = Some(e);
            }
            // Talia: it is on its way: the Sent page opens in its place, also
            // when the window was closed meanwhile (decided 2026-12-30). A
            // failure is said in the window, or on the page without one.
            Message::Broadcast(txid, replaces, res) => {
                if txid != self.tx.psbt.unsigned_tx.compute_txid() || self.sent.is_some() {
                    return Task::none();
                }
                match (res, &mut self.modal) {
                    (Ok(()), _) => {
                        self.saved = true;
                        self.tx.status = SpendStatus::Broadcast;
                        self.modal = None;
                        self.warning = None;
                        self.sent = Some(Sent::new(
                            &self.tx,
                            &replaces,
                            &self.desc_policy,
                            talia_rescue::rescue_keys().as_deref(),
                        ));
                        // The draft may have been scrolled to its end.
                        return operation::snap_to(
                            view::DASHBOARD_SCROLLABLE,
                            operation::RelativeOffset::START,
                        );
                    }
                    (Err(e), Some(PsbtModal::Broadcast(modal))) => {
                        modal.sending = false;
                        modal.error = Some(e);
                    }
                    (Err(e), _) => self.warning = Some(e),
                }
            }
            Message::BroadcastModal(res) => match res {
                Ok(replaces) => {
                    // Talia: a fee out of all proportion is named before Send
                    // (decided 2026-12-01), as a refresh asks.
                    let spent = self
                        .tx
                        .psbt
                        .inputs
                        .iter()
                        .filter_map(|input| input.witness_utxo.as_ref().map(|utxo| utxo.value))
                        .sum();
                    let high_fee = self.tx.psbt.fee().ok().filter(|fee| {
                        crate::app::talia_refresh::plan::fee_looks_absurd(*fee, spent)
                    });
                    self.modal = Some(PsbtModal::Broadcast(BroadcastModal {
                        replaces,
                        high_fee,
                        ..Default::default()
                    }));
                }
                Err(e) => {
                    self.warning = Some(e);
                }
            },
            Message::Export(ImportExportMessage::Progress(Progress::Psbt(psbt))) => {
                // Talia: a file of another transaction is refused here too
                // (decided 2026-12-01): "Use this layer" may have replaced
                // the transaction since the file was checked.
                let mut merged = self.tx.psbt.clone();
                if !merge_signatures(&mut merged, &psbt) {
                    self.warning =
                        Some(Error::Message(crate::t!("export-error-other-transaction")));
                    return Task::none();
                }
                // Talia: the draft with the file's signatures is checked as
                // a whole before it is taken (decided 2026-12-01); a file
                // that broke it closed the app here.
                match self.wallet.main_descriptor.partial_spend_info(&merged) {
                    Ok(sigs) => {
                        self.tx.psbt = merged;
                        self.tx.sigs = sigs;
                        self.tx
                            .refresh_status(&self.wallet.main_descriptor, cache.blockheight());
                    }
                    Err(e) => {
                        tracing::warn!("Talia: the imported signatures do not fit the draft: {e}");
                        self.warning = Some(Error::Message(crate::t!("export-error-psbt")));
                    }
                }
            }
            _ => {
                if let Some(modal) = self.modal.as_mut() {
                    return modal.as_mut().update(daemon.clone(), message, &mut self.tx);
                }
            }
        };
        Task::none()
    }

    /// Talia: the device the vault keeps for each key, for the draft's page
    /// (decided 2026-11-30).
    pub fn kept(&self) -> view::signers::KeptDevices<'_> {
        view::signers::KeptDevices {
            known: &self.wallet.key_devices,
            registered: &self.wallet.hardware_wallets,
        }
    }

    /// Talia: the Sent page under `menu`, once it was sent from here.
    pub fn sent_view<'a>(
        &'a self,
        menu: &'a Menu,
        cache: &'a Cache,
    ) -> Option<Element<'a, view::Message>> {
        let sent = self.sent.as_ref()?;
        let fiat = fiat_converter_for_wallet(&self.wallet, cache);
        Some(view::sent::sent_view(menu, cache, sent, fiat))
    }

    pub fn view<'a>(&'a self, cache: &'a Cache) -> Element<'a, view::Message> {
        if let Some(sent) = self.sent_view(&Menu::PSBTs, cache) {
            return sent;
        }
        let content = view::psbt::psbt_view(
            cache,
            &self.tx,
            self.saved,
            &self.desc_policy,
            &self.wallet.keys_aliases,
            self.kept(),
            self.labels_edited.cache(),
            if let Some(PsbtModal::Sign(m)) = &self.modal {
                m.is_signing()
            } else {
                false
            },
            self.warning.as_ref(),
            fiat_converter_for_wallet(&self.wallet, cache),
            self.talia_cosign_offered(),
            self.talia_layers_card(cache),
            self.talia_rescue_offered(),
        );
        if let Some(modal) = &self.modal {
            modal.as_ref().view(content)
        } else {
            content
        }
    }
}

#[derive(Default)]
pub struct BroadcastModal {
    /// Talia: "Send" was pressed and the network has not answered (decided
    /// 2026-12-30): a second press sends nothing again.
    sending: bool,
    error: Option<Error>,
    /// Any directly conflicting transactions.
    replaces: Replaces,
    /// Talia: the network fee, when it is out of all proportion to what the
    /// transaction spends (decided 2026-12-01).
    high_fee: Option<liana::miniscript::bitcoin::Amount>,
}

impl Modal for BroadcastModal {
    fn update(
        &mut self,
        daemon: Arc<dyn Daemon + Sync + Send>,
        message: Message,
        tx: &mut SpendTx,
    ) -> Task<Message> {
        match message {
            Message::View(view::Message::Spend(view::SpendTxMessage::Confirm)) if !self.sending => {
                let daemon = daemon.clone();
                let txid = tx.psbt.unsigned_tx.compute_txid();
                let replaces = Box::new(self.replaces.clone());
                self.sending = true;
                self.error = None;
                return Task::perform(
                    async move { daemon.broadcast_spend_tx(&txid).await.map_err(|e| e.into()) },
                    move |res| Message::Broadcast(txid, replaces.clone(), res),
                );
            }
            // A save that fails behind the window.
            Message::Updated(Err(e)) => self.error = Some(e),
            _ => {}
        }
        Task::none()
    }
    fn view<'a>(&'a self, content: Element<'a, view::Message>) -> Element<'a, view::Message> {
        modal::Modal::new(
            content,
            view::psbt::broadcast_action(&self.replaces.txids, self.error.as_ref(), self.high_fee),
        )
        .on_blur(Some(view::Message::Spend(view::SpendTxMessage::Cancel)))
        .into()
    }
}

#[derive(Default)]
pub struct DeleteModal {
    deleted: bool,
    error: Option<Error>,
}

impl Modal for DeleteModal {
    fn update(
        &mut self,
        daemon: Arc<dyn Daemon + Sync + Send>,
        message: Message,
        tx: &mut SpendTx,
    ) -> Task<Message> {
        match message {
            Message::View(view::Message::Spend(view::SpendTxMessage::Confirm)) => {
                let daemon = daemon.clone();
                let psbt = tx.psbt.clone();
                self.error = None;
                return Task::perform(
                    async move {
                        daemon
                            .delete_spend_tx(&psbt.unsigned_tx.compute_txid())
                            .await
                            .map_err(|e| e.into())
                    },
                    Message::Updated,
                );
            }
            Message::Updated(res) => match res {
                Ok(()) => self.deleted = true,
                Err(e) => self.error = Some(e),
            },
            _ => {}
        }
        Task::none()
    }
    fn view<'a>(&'a self, content: Element<'a, view::Message>) -> Element<'a, view::Message> {
        modal::Modal::new(
            content,
            view::psbt::delete_action(self.error.as_ref(), self.deleted),
        )
        .on_blur(Some(view::Message::Spend(view::SpendTxMessage::Cancel)))
        .into()
    }
}

pub struct SignModal {
    wallet: Arc<Wallet>,
    /// Talia: the vault's policy, for the keys of the path being signed.
    policy: LianaPolicy,
    hws: HardwareWallets,
    error: Option<Error>,
    signing: HashSet<Fingerprint>,
    signed: HashSet<Fingerprint>,
    is_saved: bool,
    display_modal: bool,
    recovery_timelock: Option<u16>,
    /// Talia: which of our two requests the window's last row offers; the
    /// screen keeps it current (decided 2026-11-30).
    requests: Requests,
    /// Talia: the key whose device the client asked how to start, what the
    /// client answered in "Which device?" and what a device's review of
    /// this transaction prints (decided 2026-11-30).
    guide: Option<Fingerprint>,
    picked: HashMap<Fingerprint, liana_ui::component::device::Model>,
    facts: liana_ui::component::device::Facts,
    /// Always empty: no device's toast while the window shows its step.
    no_toast: HashSet<Fingerprint>,
    /// The list of the key asked about, the Krux's step while that key is
    /// on one, and the device each key is known to be on.
    picking: crate::view::device::Picked,
    krux: Option<crate::talia_krux::Krux>,
    known: HashMap<Fingerprint, liana_ui::component::device::Model>,
    /// The device each key is on in this computer's other vaults, read when
    /// the window opens.
    elsewhere: HashMap<Fingerprint, liana_ui::component::device::Model>,
    /// Talia: the key whose device is registering the vault on its way to
    /// signing, and the keys already asked to, so a refusal is not asked
    /// again by itself (decided 2026-11-30).
    registering: Option<Fingerprint>,
    asked_to_register: HashSet<Fingerprint>,
    /// Talia: a Coldcard that was just sent the vault, and when: it is asked
    /// to sign again until the client has confirmed the vault on it
    /// (decided 2026-12-01).
    confirming: Option<crate::hw::Confirming>,
    /// The state last written to the log.
    logged: String,
    datadir: LianaDirectory,
    network: Network,
    /// The key whose device just signed or refused, while its last word
    /// shows.
    ended: crate::view::device::Ended,
    /// Talia: "Rename this key?", after "Replace device" gave the key
    /// another device (decided 2026-12-01).
    rename: Option<super::rename_key::RenameKey>,
    /// Talia: "This key is on a Coldcard", while it waits for the client,
    /// and the keys and devices the client kept the old device for (decided
    /// 2026-12-02): not asked again while the window is open.
    replace: Option<super::rename_key::ReplaceDevice>,
    declined: HashSet<(Fingerprint, liana_ui::component::device::Model)>,
    /// The transaction was signed while a question was open: the window
    /// closes once it is answered.
    close_pending: bool,
    /// Talia: how each Coldcard Q key signs, as the client answered, and
    /// where its QR route stands (decided 2026-12-01).
    links: HashMap<Fingerprint, liana_ui::component::device::Link>,
    qr_stage: Option<view::signers::QrStage>,
    /// Talia: the signatures made here that the vault has not saved yet,
    /// oldest first (decided 2026-12-01). They count on the page once saved;
    /// a save that fails keeps the window open with the reason, and the key
    /// can sign again.
    unsaved: std::collections::VecDeque<(Fingerprint, Psbt)>,
    /// Talia: the name a Coldcard Q was shown the vault under by QR codes,
    /// until a signature proves it holds it (decided 2026-12-01).
    qr_saved: Option<(Fingerprint, String)>,
    /// Talia: the ask of a device under way, and whether it has gone
    /// unanswered so long that the window may be closed anyway (decided
    /// 2026-12-01).
    asks: u32,
    silent: bool,
}

impl SignModal {
    pub fn new(
        signed: HashSet<Fingerprint>,
        wallet: Arc<Wallet>,
        datadir_path: LianaDirectory,
        network: Network,
        is_saved: bool,
        recovery_timelock: Option<u16>,
        facts: liana_ui::component::device::Facts,
    ) -> Self {
        Self {
            signing: HashSet::new(),
            hws: HardwareWallets::new(datadir_path.clone(), network).with_wallet(wallet.clone()),
            picking: Default::default(),
            krux: None,
            known: wallet.key_devices.clone(),
            elsewhere: crate::app::settings::key_devices_everywhere(&datadir_path),
            registering: None,
            asked_to_register: HashSet::new(),
            confirming: None,
            logged: String::new(),
            datadir: datadir_path,
            network,
            ended: None,
            rename: None,
            replace: None,
            declined: HashSet::new(),
            close_pending: false,
            links: wallet.key_links.clone(),
            qr_stage: None,
            unsaved: Default::default(),
            qr_saved: None,
            asks: 0,
            silent: false,
            policy: wallet.main_descriptor.policy(),
            wallet,
            error: None,
            signed,
            is_saved,
            display_modal: true,
            recovery_timelock,
            requests: Requests::default(),
            guide: None,
            picked: HashMap::new(),
            facts,
            no_toast: HashSet::new(),
        }
    }

    /// Talia: the keys of the path this window signs, ours last.
    fn signers(&self) -> Signers {
        let ours = talia_cosign::our_keys_for(&self.wallet);
        let path = self
            .recovery_timelock
            .and_then(|timelock| self.policy.recovery_paths().get(&timelock))
            .unwrap_or_else(|| self.policy.primary_path());
        Signers::new(path, &self.signed, ours.as_ref())
    }

    pub fn is_signing(&self) -> bool {
        !self.signing.is_empty()
    }

    /// Talia: a signature made here is being saved: the window stays until
    /// the vault has answered (decided 2026-12-01).
    pub fn saving(&self) -> bool {
        !self.unsaved.is_empty()
    }

    /// Talia: the transaction is on a device, waiting for the client's
    /// signature or refusal there, or a device registers the vault on its
    /// way to it (decided 2026-11-30).
    pub fn on_the_device(&self) -> bool {
        !self.signing.is_empty() || self.registering.is_some()
    }

    fn devices(&self) -> Devices<'_> {
        Devices {
            connected: &self.hws.list,
            registered: &self.wallet.hardware_wallets,
            hot_signer: self.wallet.signer.as_ref().map(|s| s.fingerprint()),
            signing: &self.signing,
            guide: self.guide,
            picked: &self.picked,
            known: &self.known,
            elsewhere: &self.elsewhere,
            picking: self.picking,
            krux: self.krux.as_ref(),
            facts: &self.facts,
            ended: self.ended,
            // A Coldcard waiting for the client to confirm the vault shows
            // its registration step.
            registering: self
                .registering
                .or(self.confirming.map(|confirming| confirming.fingerprint)),
            links: Some(&self.links),
            qr_stage: self.qr_stage.as_ref(),
        }
    }

    /// Talia: the name the device in view holds the vault under, for its
    /// drawing (decided 2026-12-01): the name a Coldcard lists it under, or
    /// the one kept for the device, and while it registers the vault the
    /// name it is sent. The drawing showed the client's name for the vault
    /// while the device showed "Liana-...".
    pub fn name_in_view(&self) -> String {
        let in_view = self
            .signing
            .iter()
            .next()
            .copied()
            .or(self.registering)
            .or(self.confirming.map(|confirming| confirming.fingerprint))
            .or(self.ended.map(|(fp, _)| fp))
            .or(self.guide);
        let remote = self.wallet.remote_backend_auth.is_some();
        let named = in_view.and_then(|fp| {
            let registering = self.registering == Some(fp)
                || self
                    .confirming
                    .is_some_and(|confirming| confirming.fingerprint == fp);
            let kind = self.hws.list.iter().find_map(|hw| match hw {
                HardwareWallet::Supported {
                    fingerprint, kind, ..
                } if *fingerprint == fp => Some(*kind),
                _ => None,
            });
            match kind {
                Some(kind) if registering => {
                    Some(crate::app::state::settings::wallet::name_to_register(
                        &self.wallet,
                        &kind,
                        remote,
                        self.hws.coldcard_vaults(fp).as_deref(),
                        self.hws.jade_names(fp).as_deref(),
                    ))
                }
                Some(async_hwi::DeviceKind::Coldcard) => Some(crate::hw::coldcard_name(
                    &self.wallet,
                    fp,
                    self.hws.coldcard_vaults(fp).as_deref(),
                )),
                Some(kind) => Some(self.wallet.name_on(&kind.to_string(), fp)),
                None => self
                    .qr_saved
                    .as_ref()
                    .filter(|(saved, _)| *saved == fp)
                    .map(|(_, name)| name.clone())
                    .or_else(|| {
                        self.wallet
                            .device_names
                            .iter()
                            .find(|kept| kept.fingerprint == fp)
                            .map(|kept| kept.name.clone())
                    }),
            }
        });
        named.unwrap_or_else(|| self.wallet.registration_name())
    }

    /// Talia: a device is asked something: counted, and the window may be
    /// closed anyway once it has not answered for `SILENT_AFTER` (decided
    /// 2026-12-01).
    fn asked(&mut self, fingerprint: Fingerprint) -> Task<Message> {
        // Counted across windows: a window opened later never takes an
        // earlier window's ask for its own.
        static ASKS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        self.asks = ASKS.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        self.silent = false;
        let ask = self.asks;
        Task::perform(tokio::time::sleep(SILENT_AFTER), move |_| {
            Message::DeviceSilent(fingerprint, ask)
        })
    }

    /// Talia: whether the window may be closed although a device holds the
    /// transaction: it has not answered for minutes (decided 2026-12-01).
    pub fn silent(&self) -> bool {
        self.silent && self.on_the_device()
    }

    /// Talia: whether the key's device is to be asked on its cable (decided
    /// 2026-12-01): not a Coldcard Q before the client chose its cable.
    fn by_cable(&self, fp: Fingerprint) -> bool {
        self.devices().link(fp) == Some(liana_ui::component::device::Link::Usb)
    }

    /// Talia: the QR step of the key asked about (decided 2026-12-01): a
    /// Krux's code, or a Coldcard Q's on its QR route, its vault first when
    /// Talia never saw it hold the vault.
    fn set_qr(&mut self, tx: &SpendTx) {
        use liana_ui::component::device::Link;
        self.krux = None;
        self.qr_stage = None;
        let Some(fp) = self.guide else {
            return;
        };
        let Some(model) = self.devices().guided(fp) else {
            return;
        };
        if model.by_qr() {
            self.krux = Some(crate::talia_krux::Krux::transaction(
                crate::talia_krux::psbt_frames(&tx.psbt),
            ));
        } else if model.asks_link() && self.links.get(&fp) == Some(&Link::Qr) {
            if self.holds_vault(fp) {
                self.show_qr_sign(tx);
            } else {
                self.show_qr_vault();
            }
        }
    }

    /// Whether Talia saw this key's Coldcard hold the vault: it kept the
    /// name the Coldcard holds it under.
    fn holds_vault(&self, fp: Fingerprint) -> bool {
        self.qr_saved
            .as_ref()
            .is_some_and(|(saved, _)| *saved == fp)
            || self
                .wallet
                .device_names
                .iter()
                .any(|kept| kept.fingerprint == fp && kept.kind == "coldcard")
    }

    fn show_qr_sign(&mut self, tx: &SpendTx) {
        self.qr_stage = Some(view::signers::QrStage::Sign);
        self.krux = Some(crate::talia_coldcard::transaction(
            crate::talia_coldcard::psbt_frames(&tx.psbt),
        ));
    }

    /// Talia: the name a Coldcard Q is shown the vault under by QR codes
    /// (decided 2026-12-01): one none of its vaults has, by its own list
    /// when it was plugged in, else by the names this computer's other
    /// vaults keep for it. A Q holding another vault under the same name
    /// refused it, and the QR route went no further.
    fn qr_vault_name(&self, fp: Fingerprint) -> String {
        let remote = self.wallet.remote_backend_auth.is_some();
        match self.hws.coldcard_vaults(fp) {
            Some(stored) => crate::hw::coldcard_vault_name(&self.wallet, remote, &stored),
            None => crate::app::wallet::unique_device_name(
                "coldcard",
                &self.wallet.registration_name_for(remote),
                &crate::app::settings::names_held_elsewhere(
                    &self.datadir,
                    "coldcard",
                    fp,
                    &self.wallet.descriptor_checksum,
                ),
            ),
        }
    }

    /// Talia: the name a Coldcard Q was shown the vault under is kept once
    /// a signature by QR codes proves the Q holds it (decided 2026-12-01).
    /// "I saved it" kept it whatever the Q did.
    fn keep_qr_name(&mut self, fingerprint: Fingerprint) -> Task<Message> {
        let Some(name) = self
            .qr_saved
            .take_if(|(saved, _)| *saved == fingerprint)
            .map(|(_, name)| name)
        else {
            return Task::none();
        };
        let mut wallet = self.wallet.as_ref().clone();
        crate::app::settings::DeviceName::record(
            &mut wallet.device_names,
            "coldcard",
            fingerprint,
            &name,
        );
        let keep = Task::perform(
            crate::app::state::settings::wallet::keep_device_name(
                self.datadir.clone(),
                self.network,
                self.wallet.clone(),
                "coldcard".to_string(),
                fingerprint,
                name,
            ),
            Message::WalletUpdated,
        );
        self.wallet = Arc::new(wallet);
        keep
    }

    fn show_qr_vault(&mut self) {
        let Some(fp) = self.guide else {
            return;
        };
        let name = self.qr_vault_name(fp);
        self.krux = Some(crate::talia_coldcard::showing(
            &crate::talia_coldcard::vault_frames(&name, &self.wallet.main_descriptor.to_string())
                .unwrap_or_default(),
        ));
        self.qr_stage = Some(view::signers::QrStage::Vault { name });
    }

    /// Talia: what decides whether a device is asked, in the log each time
    /// it changes (decided 2026-12-01): devices plugged in, the key asked
    /// about and the device it is guided to, what is under way.
    fn log_state(&mut self) {
        let state =
            format!(
            "devices {:?}, key asked about {:?} guided to {:?}, signing {:?}, registering {:?}, \
             confirming {:?}, ended {:?}, signed {:?}, questions open {}",
            self.hws
                .list
                .iter()
                .map(|hw| (
                    hw.kind().to_string(),
                    hw.fingerprint().map(|fp| fp.to_string()),
                    hw.is_supported()
                ))
                .collect::<Vec<_>>(),
            self.guide.map(|fp| fp.to_string()),
            self.guide
                .and_then(|fp| self.devices().guided(fp))
                .map(|model| model.name()),
            self.signing.iter().map(|fp| fp.to_string()).collect::<Vec<_>>(),
            self.registering.map(|fp| fp.to_string()),
            self.confirming.map(|c| c.fingerprint.to_string()),
            self.ended.map(|(fp, ok)| (fp.to_string(), ok)),
            self.signed.iter().map(|fp| fp.to_string()).collect::<Vec<_>>(),
            self.replace.is_some() || self.rename.is_some(),
        );
        if state != self.logged {
            tracing::info!("Signing: {state}");
            self.logged = state;
        }
    }

    /// Talia: a Coldcard's answer while the client confirms the vault on it
    /// (decided 2026-12-01): asked again while its question is on screen,
    /// and a plain reason once it is over. `None` for any other answer.
    fn while_confirming(
        &mut self,
        fingerprint: Fingerprint,
        error: &Error,
    ) -> Option<Task<Message>> {
        let confirming = self
            .confirming
            .as_mut()
            .filter(|confirming| confirming.fingerprint == fingerprint)?;
        let answer = match error {
            Error::HardwareWallet(e) => confirming.answer(e),
            _ => crate::hw::Confirm::Other,
        };
        if answer == crate::hw::Confirm::Wait {
            tracing::info!("Signing: {fingerprint} has not confirmed the vault yet, asked again");
            self.guide = Some(fingerprint);
            return Some(ask_again(fingerprint));
        }
        self.confirming = None;
        let reason = match answer {
            crate::hw::Confirm::NotSaved => crate::t!("hw-error-vault-not-saved"),
            crate::hw::Confirm::Expired => crate::t!("hw-error-vault-not-confirmed"),
            _ => return None,
        };
        tracing::info!("Signing: {fingerprint} did not confirm the vault: {answer:?}");
        self.guide = None;
        self.display_modal = true;
        self.error = Some(Error::Message(reason));
        Some(Task::none())
    }

    /// Talia: the device of the key asked about, plugged in and ready, is
    /// asked at once (decided 2026-12-01): a click on the key does not wait
    /// for the device list to change.
    fn start_now(
        &mut self,
        tx: &mut SpendTx,
        daemon: &Arc<dyn Daemon + Sync + Send>,
    ) -> Task<Message> {
        match (self.started(), self.unregistered()) {
            (Some(i), _) => self.sign_with(i, tx),
            (None, Some(i)) => self.register_first(i, daemon),
            (None, None) => Task::none(),
        }
    }

    /// The transaction goes to this device: the window stays, on the
    /// device's own step.
    fn sign_with(&mut self, i: usize, tx: &SpendTx) -> Task<Message> {
        let Some(HardwareWallet::Supported {
            fingerprint,
            device,
            kind,
            ..
        }) = self.hws.list.get(i)
        else {
            return Task::none();
        };
        // Talia: each step of a signature in the log, without the
        // transaction (decided 2026-12-01).
        tracing::info!("Signing: {kind} {fingerprint} is asked to sign");
        self.guide = None;
        self.ended = None;
        self.signing.insert(*fingerprint);
        let psbt = tx.psbt.clone();
        let fingerprint = *fingerprint;
        let sign = Task::perform(
            sign_psbt(self.wallet.clone(), device.clone(), psbt),
            move |res| Message::Signed(fingerprint, res),
        );
        Task::batch([sign, self.asked(fingerprint)])
    }

    /// Talia: the device of the key asked about has started but does not
    /// hold this vault yet: it is asked to register it, and signs right
    /// after (decided 2026-11-30). Once per key, so a refusal stays one.
    fn unregistered(&self) -> Option<usize> {
        let fp = self.guide?;
        if !self.signing.is_empty()
            || self.registering.is_some()
            || self.ended.is_some()
            || self.signed.contains(&fp)
            || self.asked_to_register.contains(&fp)
        {
            return None;
        }
        self.devices().guided(fp)?;
        if !self.by_cable(fp) {
            return None;
        }
        self.hws.list.iter().position(|hw| {
            matches!(hw, HardwareWallet::Supported { fingerprint, registered: Some(false), .. }
                if *fingerprint == fp)
        })
    }

    /// Talia: a device that answers the signature with "this vault is not
    /// on me" registers it, once, and signs right after (decided
    /// 2026-12-01). A Coldcard tells only then: Liana never asks it
    /// beforehand, so its `registered` is unknown.
    fn register_on_refusal(&self, fingerprint: Fingerprint, error: &Error) -> Option<usize> {
        let Error::HardwareWallet(e) = error else {
            return None;
        };
        if self.asked_to_register.contains(&fingerprint) {
            return None;
        }
        self.hws.list.iter().position(|hw| {
            matches!(hw, HardwareWallet::Supported { fingerprint: f, kind, .. }
                if *f == fingerprint && crate::hw::needs_the_vault(kind, e))
        })
    }

    /// Talia: the name a Coldcard that was confirming the vault holds it
    /// under, kept once it signed (decided 2026-12-01).
    fn keep_confirmed_name(
        &self,
        fingerprint: Fingerprint,
        daemon: &Arc<dyn Daemon + Sync + Send>,
    ) -> Task<Message> {
        if self
            .confirming
            .is_none_or(|confirming| confirming.fingerprint != fingerprint)
        {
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
            return Task::none();
        };
        Task::perform(
            crate::app::state::settings::wallet::keep_confirmed_name(
                self.datadir.clone(),
                self.network,
                device,
                fingerprint,
                self.wallet.clone(),
                daemon.backend() == crate::daemon::DaemonBackend::RemoteBackend,
                self.hws.coldcard_vaults(fingerprint),
            ),
            Message::WalletUpdated,
        )
    }

    /// Registers the vault on the device at `i`, on the way to signing.
    fn register_first(
        &mut self,
        i: usize,
        daemon: &Arc<dyn Daemon + Sync + Send>,
    ) -> Task<Message> {
        let Some(HardwareWallet::Supported {
            fingerprint,
            device,
            ..
        }) = self.hws.list.get(i)
        else {
            return Task::none();
        };
        let fingerprint = *fingerprint;
        tracing::info!("Signing: {fingerprint} is asked to register the vault first");
        self.registering = Some(fingerprint);
        self.asked_to_register.insert(fingerprint);
        self.error = None;
        let register = Task::perform(
            crate::app::state::settings::wallet::register_wallet(
                self.datadir.clone(),
                self.network,
                device.clone(),
                fingerprint,
                self.wallet.clone(),
                daemon.clone(),
                self.hws.coldcard_vaults(fingerprint),
                self.hws.jade_names(fingerprint),
            ),
            move |res| Message::RegisteredFirst(fingerprint, res),
        );
        Task::batch([register, self.asked(fingerprint)])
    }

    /// The device of the key asked about has started: nothing is left to
    /// do on it but the signature the client asked for, so it is asked at
    /// once (decided 2026-11-30, as the iPhone goes on by itself).
    fn started(&self) -> Option<usize> {
        // A question about the key's device or name does not hold the
        // device's own work (decided 2026-12-02). A Coldcard confirming the
        // vault is asked by `AskDeviceAgain` alone (decided 2026-12-01).
        if self.registering.is_some() || self.confirming.is_some() {
            return None;
        }
        let fp = self.guide?;
        if !self.signing.is_empty() || self.ended.is_some() || self.signed.contains(&fp) {
            return None;
        }
        // Not before the client has said which device it is, or the vault
        // knows it: the list stays until it is answered. A Coldcard Q
        // signs on its cable once the client chose it (decided 2026-12-01).
        self.devices().guided(fp)?;
        if !self.by_cable(fp) {
            return None;
        }
        self.hws.list.iter().position(|hw| {
            matches!(hw, HardwareWallet::Supported { fingerprint, registered, .. }
                if *fingerprint == fp && *registered != Some(false))
        })
    }

    /// Keeps the device each of these keys was just found on, when it is
    /// not what Talia already knows: a device that proved a key writes its
    /// record, as on the iPhone.
    ///
    /// Talia: the client's answer to "Which device?" is kept at once
    /// (decided 2026-11-30): a key whose device the vault did not know is
    /// asked about once, and never again. A device that later proves the
    /// key with another model corrects it, as `remember` does.
    fn keep_answer(
        &mut self,
        fingerprint: Fingerprint,
        model: liana_ui::component::device::Model,
    ) -> Task<Message> {
        if self.known.get(&fingerprint) == Some(&model)
            || !self.wallet.descriptor_keys().contains(&fingerprint)
        {
            return Task::none();
        }
        self.known.insert(fingerprint, model);
        Task::perform(
            crate::app::state::settings::wallet::remember_key_devices(
                self.datadir.clone(),
                self.network,
                self.wallet.clone(),
                self.known.clone().into_iter().collect(),
            ),
            Message::WalletUpdated,
        )
    }

    ///
    /// Talia: a device that replaces the one kept for a key is asked about
    /// first, "This key is on a Coldcard" (decided 2026-12-02); only a key
    /// without a device, or a brand's model learnt, is written down by
    /// itself. 21st Capital's keys and the key on this computer are never
    /// asked about.
    fn remember(
        &mut self,
        found: Vec<(Fingerprint, liana_ui::component::device::Model)>,
    ) -> Task<Message> {
        let ours = crate::app::talia_cosign::ours_in(&self.wallet, None);
        let hot = self
            .wallet
            .signer
            .as_ref()
            .map(|signer| signer.fingerprint());
        let keys: HashSet<Fingerprint> = self
            .wallet
            .descriptor_keys()
            .into_iter()
            .filter(|fp| !ours.contains(fp) && Some(*fp) != hot)
            .collect();
        let (new, ask) = {
            let kept = view::signers::KeptDevices {
                known: &self.known,
                registered: &self.wallet.hardware_wallets,
            };
            crate::app::state::settings::wallet::devices_learnt(
                &keys,
                |fp| kept.recorded(fp),
                found,
            )
        };
        if self.replace.is_none() && self.rename.is_none() {
            self.replace = ask
                .into_iter()
                .find(|(fp, _, model)| !self.declined.contains(&(*fp, *model)))
                .map(|(fingerprint, old, new)| super::rename_key::ReplaceDevice {
                    fingerprint,
                    old,
                    new,
                });
        }
        if new.is_empty() {
            return Task::none();
        }
        self.known.extend(new.iter().copied());
        Task::perform(
            crate::app::state::settings::wallet::remember_key_devices(
                self.datadir.clone(),
                self.network,
                self.wallet.clone(),
                self.known.clone().into_iter().collect(),
            ),
            Message::WalletUpdated,
        )
    }
}

impl SignModal {
    /// The window closes now if it was signed while a question was open,
    /// and none is left.
    fn closes_now(&mut self) -> Task<Message> {
        if self.close_pending
            && self.replace.is_none()
            && self.rename.is_none()
            && self.unsaved.is_empty()
        {
            self.close_pending = false;
            return Task::done(Message::View(view::Message::Spend(
                view::SpendTxMessage::Cancel,
            )));
        }
        Task::none()
    }

    /// "Replace": the device found becomes the key's, written down as an
    /// answer to "Which device?" is, then "Rename this key?". "Keep":
    /// nothing is written, and the window does not ask again.
    fn answer_replace(&mut self, replace: bool) -> Task<Message> {
        let Some(asked) = self.replace.take() else {
            return Task::none();
        };
        if !replace {
            self.declined.insert((asked.fingerprint, asked.new));
            return self.closes_now();
        }
        self.known.insert(asked.fingerprint, asked.new);
        self.rename = super::rename_key::RenameKey::for_key(&self.wallet, asked.fingerprint);
        Task::perform(
            crate::app::state::settings::wallet::remember_key_devices(
                self.datadir.clone(),
                self.network,
                self.wallet.clone(),
                self.known.clone().into_iter().collect(),
            ),
            Message::WalletUpdated,
        )
    }
}

impl Modal for SignModal {
    fn subscription(&self) -> Subscription<Message> {
        let devices = self.hws.refresh().map(Message::HardwareWallets);
        match &self.krux {
            Some(krux) => Subscription::batch([
                devices,
                krux.subscription()
                    .map(|m| Message::View(view::Message::Krux(m))),
            ]),
            None => devices,
        }
    }

    fn update(
        &mut self,
        daemon: Arc<dyn Daemon + Sync + Send>,
        message: Message,
        tx: &mut SpendTx,
    ) -> Task<Message> {
        match message {
            Message::View(view::Message::Krux(message)) => {
                let Some(krux) = &mut self.krux else {
                    return Task::none();
                };
                let (task, read) = krux.update(message);
                let task = task.map(|m| Message::View(view::Message::Krux(m)));
                // What the camera read: the Krux's answer, or a Coldcard Q's,
                // is merged like an imported file, once it carries this
                // key's signature. A Coldcard Q answers a small transaction
                // with one code of hex, and a transaction its signature
                // completes with the final transaction, whose signatures are
                // taken back into the draft (decided 2026-12-01).
                let model = krux.model();
                let signed = match (read, self.guide) {
                    (Some(read), Some(fingerprint)) => {
                        crate::talia_coldcard::read_signed(&read, &tx.psbt).and_then(|signed| {
                            crate::talia_krux::new_signers(&tx.psbt, &signed)
                                .contains(&fingerprint)
                                .then_some((fingerprint, signed))
                        })
                    }
                    (None, _) => return task,
                    _ => None,
                };
                let Some((fingerprint, signed)) = signed else {
                    krux.refuse(crate::t!("krux-not-signed"));
                    return task;
                };
                let mut merged = tx.psbt.clone();
                merge_signatures(&mut merged, &signed);
                self.krux = None;
                self.qr_stage = None;
                self.guide = None;
                let kept = self.keep_qr_name(fingerprint);
                return Task::batch([
                    task,
                    Task::done(Message::Signed(fingerprint, Ok(merged))),
                    self.remember(vec![(fingerprint, model)]),
                    kept,
                ]);
            }
            Message::View(view::Message::SelectHardwareWallet(i)) => {
                // A device that does not hold the vault yet registers it
                // first, then signs.
                if matches!(
                    self.hws.list.get(i),
                    Some(HardwareWallet::Supported {
                        registered: Some(false),
                        ..
                    })
                ) {
                    return self.register_first(i, &daemon);
                }
                return self.sign_with(i, tx);
            }
            Message::RegisteredFirst(fingerprint, res) => {
                self.registering = None;
                match &res {
                    Ok(_) => tracing::info!("Signing: {fingerprint} was sent the vault"),
                    Err(e) => tracing::info!("Signing: {fingerprint} did not register: {e}"),
                }
                match res {
                    Ok(wallet) => {
                        // A Coldcard holds the vault only once the client
                        // confirms it there: until then it is asked again.
                        let confirms_later = self.hws.list.iter().any(|hw| {
                            matches!(hw, HardwareWallet::Supported { fingerprint: f, kind, .. }
                                if *f == fingerprint && crate::hw::confirms_later(kind))
                        });
                        // The devices are read again with the vault they now
                        // hold (a Ledger's token), by a poll of the new
                        // list's own: the device answers as registered, and
                        // signs by itself.
                        self.wallet = wallet.clone();
                        self.hws = HardwareWallets::new(self.datadir.clone(), self.network)
                            .with_wallet(wallet.clone());
                        self.guide = Some(fingerprint);
                        let updated = Task::done(Message::WalletUpdated(Ok(wallet)));
                        if confirms_later {
                            self.confirming = Some(crate::hw::Confirming::new(fingerprint));
                            return Task::batch([updated, ask_again(fingerprint)]);
                        }
                        return updated;
                    }
                    Err(e) => {
                        // Talia: back to the keys, the reason in view: the
                        // device is not asked again behind it, which would
                        // replace the reason with "does not hold this vault"
                        // (decided 2026-12-01).
                        self.guide = None;
                        if !matches!(e, Error::HardwareWallet(async_hwi::Error::UserRefused)) {
                            self.error = Some(e);
                        }
                    }
                }
            }
            Message::View(view::Message::Device(message)) => {
                match message {
                    view::DeviceMessage::Key(fingerprint) => {
                        // Talia: the client's own choice of the key asks
                        // its device to register the vault again, if it
                        // still needs to (decided 2026-12-01).
                        self.asked_to_register.remove(&fingerprint);
                        self.error = None;
                        self.guide = Some(fingerprint);
                        self.picking = Default::default();
                        self.set_qr(tx);
                        return self.start_now(tx, &daemon);
                    }
                    // Talia: a Coldcard Q's way to sign, kept for its key
                    // (decided 2026-12-01): on its cable it starts at once,
                    // by QR codes its code shows.
                    view::DeviceMessage::Link(link) => {
                        let Some(fingerprint) = self.guide else {
                            return Task::none();
                        };
                        self.links.insert(fingerprint, link);
                        self.error = None;
                        self.set_qr(tx);
                        // The window's vault knows it too, so a later write
                        // from this window keeps it.
                        let mut wallet = self.wallet.as_ref().clone();
                        wallet.key_links.insert(fingerprint, link);
                        wallet.key_devices.extend(self.known.clone());
                        self.wallet = Arc::new(wallet);
                        let keep = Task::perform(
                            crate::app::state::settings::wallet::remember_key_link(
                                self.datadir.clone(),
                                self.network,
                                self.wallet.clone(),
                                fingerprint,
                                link,
                            ),
                            Message::WalletUpdated,
                        );
                        return Task::batch([keep, self.start_now(tx, &daemon)]);
                    }
                    view::DeviceMessage::ShowVault => {
                        self.show_qr_vault();
                        return Task::none();
                    }
                    // The client saved the vault on the Coldcard Q: its
                    // name is kept, and its transaction shows.
                    view::DeviceMessage::VaultSaved => {
                        let (Some(fingerprint), Some(view::signers::QrStage::Vault { name })) =
                            (self.guide, self.qr_stage.clone())
                        else {
                            return Task::none();
                        };
                        // Talia: kept once its signature proves it
                        // (`keep_qr_name`, decided 2026-12-01).
                        self.qr_saved = Some((fingerprint, name));
                        self.show_qr_sign(tx);
                        return Task::none();
                    }
                    view::DeviceMessage::Back => self.guide = None,
                    view::DeviceMessage::Rename(_)
                    | view::DeviceMessage::SaveName
                    | view::DeviceMessage::KeepName => {
                        match super::rename_key::answer(&mut self.rename, &message) {
                            Some(true) => {
                                // The vault as this window knows it, the
                                // device just picked in.
                                let mut wallet = self.wallet.as_ref().clone();
                                wallet.key_devices = self.known.clone();
                                if let Some(dialog) = self.rename.as_mut() {
                                    return dialog.save(
                                        self.datadir.clone(),
                                        self.network,
                                        Arc::new(wallet),
                                        daemon.clone(),
                                    );
                                }
                            }
                            Some(false) => return self.closes_now(),
                            None => {}
                        }
                        return Task::none();
                    }
                    view::DeviceMessage::ReplaceDevice => {
                        return self.answer_replace(true);
                    }
                    view::DeviceMessage::KeepDevice => {
                        return self.answer_replace(false);
                    }
                    // The device's last word has shown: a signature closes
                    // the window as it always did, a refusal goes back to
                    // the keys.
                    view::DeviceMessage::Ended => {
                        if let Some((_, true)) = self.ended.take() {
                            // Talia: an open question is answered first
                            // (decided 2026-12-02).
                            self.close_pending = true;
                            return self.closes_now();
                        }
                        return Task::none();
                    }
                    view::DeviceMessage::Guide(answer) => {
                        self.picking.update(answer);
                        match (self.guide, answer) {
                            (Some(fingerprint), crate::view::device::Message::Pick(model)) => {
                                // Talia: another device for the key through
                                // "Replace device": its name is asked
                                // about first (decided 2026-12-01).
                                self.rename = super::rename_key::RenameKey::offer(
                                    &self.wallet,
                                    fingerprint,
                                    self.picking.asked,
                                    self.devices().recorded(fingerprint),
                                    model,
                                );
                                self.picked.insert(fingerprint, model);
                                self.set_qr(tx);
                                return Task::batch([
                                    self.keep_answer(fingerprint, model),
                                    self.start_now(tx, &daemon),
                                ]);
                            }
                            (Some(fingerprint), crate::view::device::Message::Another) => {
                                self.picked.remove(&fingerprint);
                            }
                            _ => {}
                        }
                    }
                }
                self.set_qr(tx);
            }
            // Talia: the key's new label (decided 2026-12-01): the window
            // names it so, and its device may start now.
            Message::KeyRenamed(fingerprint, res) => {
                if let Ok(label) = &res {
                    self.wallet = super::rename_key::renamed(&self.wallet, fingerprint, label);
                    self.hws.set_alias(fingerprint, label.clone());
                }
                if let Some(e) = super::rename_key::saved(&mut self.rename, res) {
                    self.error = Some(e);
                }
                return self.closes_now();
            }
            Message::View(view::Message::Spend(view::SpendTxMessage::SelectHotSigner)) => {
                return Task::perform(
                    sign_psbt_with_hot_signer(self.wallet.clone(), tx.psbt.clone()),
                    |(fg, res)| Message::Signed(fg, res),
                );
            }
            Message::Signed(fingerprint, res) => {
                // Talia: a device that gives the transaction back without a
                // new signature of its key did not sign (decided 2026-12-01),
                // whatever device it is: a Coldcard asked under another
                // vault's name approved and signed nothing, and the key was
                // counted as signed. As a QR code's answer is read.
                let res = res.and_then(|psbt| {
                    if crate::talia_krux::new_signers(&tx.psbt, &psbt).contains(&fingerprint) {
                        Ok(psbt)
                    } else {
                        Err(Error::HardwareWallet(async_hwi::Error::DeviceDidNotSign))
                    }
                });
                // Talia: the draft with the new signatures is what the vault
                // saves, never the device's own copy, and only once it reads
                // as one whole transaction (decided 2026-12-01). The device's
                // copy carried whatever else it changed; a signature on some
                // coins only was saved, and Drafts could no longer be listed.
                let res = res.and_then(|psbt| {
                    let mut merged = tx.psbt.clone();
                    merge_signatures(&mut merged, &psbt);
                    match self.wallet.main_descriptor.partial_spend_info(&merged) {
                        Ok(_) => Ok(merged),
                        Err(e) => {
                            tracing::warn!("Signing: {fingerprint} signed only part of it: {e}");
                            Err(Error::HardwareWallet(async_hwi::Error::DeviceDidNotSign))
                        }
                    }
                });
                match &res {
                    Ok(_) => tracing::info!("Signing: {fingerprint} signed"),
                    Err(e) => tracing::info!("Signing: {fingerprint} answered {e}"),
                }
                self.signing.remove(&fingerprint);
                // The last word shows a moment, signed or refused, and a
                // signature then closes the window. The key kept on this
                // computer does the same (decided 2026-12-30): its window
                // stayed open.
                let refused = matches!(
                    res,
                    Err(Error::HardwareWallet(async_hwi::Error::UserRefused))
                );
                let shown = if res.is_ok() || refused {
                    self.ended = Some((fingerprint, res.is_ok()));
                    crate::view::device::end_shown(|| {
                        Message::View(view::Message::Device(view::DeviceMessage::Ended))
                    })
                } else {
                    Task::none()
                };
                match res {
                    Err(e) => {
                        if let Some(task) = self.while_confirming(fingerprint, &e) {
                            return task;
                        }
                        if let Some(i) = self.register_on_refusal(fingerprint, &e) {
                            self.guide = Some(fingerprint);
                            return self.register_first(i, &daemon);
                        }
                        self.display_modal = true;
                        if !matches!(e, Error::HardwareWallet(async_hwi::Error::UserRefused)) {
                            self.error = Some(e)
                        }
                        return shown;
                    }
                    Ok(psbt) => {
                        self.error = None;
                        // Talia: a Coldcard that confirmed the vault and then
                        // signed holds it: its name is kept now (decided
                        // 2026-12-01).
                        let kept = self.keep_confirmed_name(fingerprint, &daemon);
                        self.confirming = None;
                        self.signed.insert(fingerprint);
                        let daemon = daemon.clone();
                        // Talia: taken into the page's transaction once the
                        // vault has saved it (decided 2026-12-01).
                        self.unsaved.push_back((fingerprint, psbt.clone()));
                        if self.is_saved {
                            return Task::batch([
                                Task::perform(
                                    async move {
                                        daemon.update_spend_tx(&psbt).await.map_err(|e| e.into())
                                    },
                                    Message::Updated,
                                ),
                                shown,
                                kept,
                            ]);
                        // If the spend transaction was never saved before, then both the psbt and
                        // labels attached to it must be updated.
                        } else {
                            let mut labels = HashMap::<LabelItem, Option<String>>::new();
                            for (item, label) in tx.labels() {
                                if !label.is_empty() {
                                    labels.insert(label_item_from_str(item), Some(label.clone()));
                                }
                            }
                            return Task::batch([
                                Task::perform(
                                    async move {
                                        daemon.update_spend_tx(&psbt).await?;
                                        daemon.update_labels(&labels).await.map_err(|e| e.into())
                                    },
                                    Message::Updated,
                                ),
                                shown,
                                kept,
                            ]);
                        }
                    }
                }
            }
            Message::Updated(res) => {
                let saved = self.unsaved.pop_front();
                match res {
                    Ok(()) => {
                        if let Some((_, psbt)) = &saved {
                            merge_signatures(&mut tx.psbt, psbt);
                        }
                        match self.wallet.main_descriptor.partial_spend_info(&tx.psbt) {
                            Ok(sigs) => tx.sigs = sigs,
                            Err(e) => self.error = Some(Error::Unexpected(e.to_string())),
                        }
                        return self.closes_now();
                    }
                    Err(e) => {
                        // Talia: a signature the vault could not save is not
                        // counted, and the window stays with the reason
                        // (decided 2026-12-01): it used to close, the
                        // signature in memory only, and the same key was
                        // then told it "did not sign".
                        self.close_pending = false;
                        self.display_modal = true;
                        let Some((fingerprint, _)) = saved else {
                            self.error = Some(e);
                            return Task::none();
                        };
                        // Its own words go to the log.
                        tracing::warn!(
                            "Signing: the signature of {fingerprint} was not saved: {e}"
                        );
                        self.signed.remove(&fingerprint);
                        if self.ended.is_some_and(|(fp, _)| fp == fingerprint) {
                            self.ended = None;
                        }
                        self.error = Some(Error::Message(crate::t!("psbt-signature-not-saved")));
                    }
                }
            }

            // Talia: the ask under way, still unanswered after minutes: the
            // window may be closed anyway (decided 2026-12-01).
            Message::DeviceSilent(fingerprint, ask) => {
                if ask == self.asks
                    && (self.signing.contains(&fingerprint)
                        || self.registering == Some(fingerprint))
                {
                    tracing::warn!("Signing: {fingerprint} has not answered for minutes");
                    self.silent = true;
                }
            }
            // Talia: the Coldcard confirming the vault is asked again
            // (decided 2026-12-01); while the new poll has not listed it yet,
            // later.
            Message::AskDeviceAgain(fingerprint) => {
                let Some(confirming) = self
                    .confirming
                    .filter(|confirming| confirming.fingerprint == fingerprint)
                else {
                    return Task::none();
                };
                // A signature under way asks again with its answer.
                if !self.signing.is_empty() {
                    return Task::none();
                }
                if self.guide != Some(fingerprint) {
                    self.confirming = None;
                    return Task::none();
                }
                if confirming.expired() {
                    self.confirming = None;
                    self.guide = None;
                    self.error = Some(Error::Message(crate::t!("hw-error-vault-not-confirmed")));
                    return Task::none();
                }
                return match self.hws.list.iter().position(|hw| {
                    matches!(hw, HardwareWallet::Supported { fingerprint: f, .. } if *f == fingerprint)
                }) {
                    Some(i) => self.sign_with(i, tx),
                    None => ask_again(fingerprint),
                };
            }
            Message::HardwareWallets(msg) => match self.hws.update(msg) {
                Ok(cmd) => {
                    self.log_state();
                    // A device found plugged in corrects what is kept
                    // for its key.
                    let found = self
                        .hws
                        .list
                        .iter()
                        .filter(|hw| hw.is_supported())
                        .filter_map(|hw| Some((hw.fingerprint()?, hw.model()?)))
                        .collect();
                    let sign = match (self.started(), self.unregistered()) {
                        (Some(i), _) => self.sign_with(i, tx),
                        (None, Some(i)) => self.register_first(i, &daemon),
                        (None, None) => Task::none(),
                    };
                    return Task::batch([
                        cmd.map(Message::HardwareWallets),
                        self.remember(found),
                        sign,
                    ]);
                }
                Err(e) => {
                    self.error = Some(e.into());
                }
            },
            _ => {}
        };
        Task::none()
    }
    fn view<'a>(&'a self, content: Element<'a, view::Message>) -> Element<'a, view::Message> {
        let content = toast::Manager::new(
            content,
            // The window itself shows the device's step while it is open,
            // and its error (decided 2026-12-01).
            view::psbt::sign_action_toasts(
                self.error.as_ref().filter(|_| !self.display_modal),
                &self.hws.list,
                if self.display_modal {
                    &self.no_toast
                } else {
                    &self.signing
                },
            ),
        )
        .into();
        if let (true, Some(asked)) = (self.display_modal, &self.replace) {
            // Talia: "This key is on a Coldcard" in the window's place; a
            // click beside it keeps the old device (decided 2026-12-02).
            return modal::Modal::new(
                content,
                view::rename_key::replace_device_dialog(asked.old, asked.new),
            )
            .on_blur(Some(view::Message::Device(view::DeviceMessage::KeepDevice)))
            .into();
        }
        if let (true, Some(rename)) = (self.display_modal, &self.rename) {
            // Talia: "Rename this key?" in the window's place; a click
            // beside it keeps the name (decided 2026-12-01).
            return modal::Modal::new(
                content,
                view::rename_key::rename_key_dialog(&rename.label, rename.saving),
            )
            .on_blur(Some(view::Message::Device(view::DeviceMessage::KeepName)))
            .into();
        }
        if self.display_modal {
            modal::Modal::new(
                content,
                view::psbt::sign_window(
                    self.error.as_ref(),
                    &self.signers(),
                    &self.wallet.keys_aliases,
                    self.devices(),
                    self.requests,
                    self.silent(),
                ),
            )
            // Talia: no closing by a click beside it while the transaction
            // is on the device (decided 2026-11-30).
            .on_blur(
                (!self.on_the_device() && !self.saving())
                    .then_some(view::Message::Spend(view::SpendTxMessage::Cancel)),
            )
            .into()
        } else {
            content
        }
    }
}

/// The notes saved with a draft: every label of the transaction that is not
/// empty, as Liana's Save wrote them.
fn labels_to_save(tx: &SpendTx) -> HashMap<LabelItem, Option<String>> {
    tx.labels
        .iter()
        .filter(|(_, label)| !label.is_empty())
        .map(|(item, label)| (label_item_from_str(item), Some(label.clone())))
        .collect()
}

/// Talia: how long a device may hold the transaction unanswered before its
/// window may be closed anyway (decided 2026-12-01).
pub const SILENT_AFTER: std::time::Duration = std::time::Duration::from_secs(180);

/// Talia: the Coldcard confirming the vault, asked again in a moment
/// (decided 2026-12-01).
fn ask_again(fingerprint: Fingerprint) -> Task<Message> {
    Task::perform(tokio::time::sleep(crate::hw::CONFIRM_RETRY), move |_| {
        Message::AskDeviceAgain(fingerprint)
    })
}

/// Talia: the signatures of `signed_psbt` taken into `psbt`, only when both
/// are the same transaction (decided 2026-12-01): they are merged by input
/// index. Whether they were.
pub(crate) fn merge_signatures(psbt: &mut Psbt, signed_psbt: &Psbt) -> bool {
    if psbt.unsigned_tx.compute_txid() != signed_psbt.unsigned_tx.compute_txid() {
        return false;
    }
    for i in 0..signed_psbt.inputs.len() {
        let psbtin = match psbt.inputs.get_mut(i) {
            Some(psbtin) => psbtin,
            None => continue,
        };
        let signed_psbtin = match signed_psbt.inputs.get(i) {
            Some(signed_psbtin) => signed_psbtin,
            None => continue,
        };
        psbtin
            .partial_sigs
            .extend(&mut signed_psbtin.partial_sigs.iter());
        psbtin
            .tap_script_sigs
            .extend(&mut signed_psbtin.tap_script_sigs.iter());
        if let Some(sig) = signed_psbtin.tap_key_sig {
            psbtin.tap_key_sig = Some(sig);
        }
    }
    true
}

pub(crate) async fn sign_psbt_with_hot_signer(
    wallet: Arc<Wallet>,
    psbt: Psbt,
) -> (Fingerprint, Result<Psbt, Error>) {
    if let Some(signer) = &wallet.signer {
        let res = signer
            .sign_psbt(psbt)
            .map_err(|e| WalletError::HotSigner(format!("Hot signer failed to sign psbt: {e}")))
            .map_err(|e| e.into());
        (signer.fingerprint(), res)
    } else {
        (
            Fingerprint::default(),
            Err(WalletError::HotSigner("Hot signer not loaded".to_string()).into()),
        )
    }
}

pub(crate) async fn sign_psbt(
    wallet: Arc<Wallet>,
    hw: std::sync::Arc<dyn async_hwi::HWI + Send + Sync>,
    mut psbt: Psbt,
) -> Result<Psbt, Error> {
    // The BitBox02 is only going to produce a signature for a single key in the Script. In order
    // to make sure it doesn't sign for a public key from another spending path we remove the BIP32
    // derivation for the other paths.
    if matches!(hw.device_kind(), async_hwi::DeviceKind::BitBox02) {
        // We need to make sure we don't prune the BIP32 derivations from the original PSBT (which
        // would end up being updated in the daemon's database and erase the previously unpruned
        // one). To this end we create a new, pruned, psbt we use for signing and then merge its
        // signatures back into the original PSBT.
        let mut pruned_psbt = wallet
            .main_descriptor
            .prune_bip32_derivs_last_avail(psbt.clone())
            .map_err(Error::Desc)?;
        hw.sign_tx(&mut pruned_psbt).await.map_err(Error::from)?;
        take_signatures(&mut psbt, pruned_psbt);
    } else if matches!(hw.device_kind(), async_hwi::DeviceKind::Jade) {
        // Talia: a Jade signs a copy whose outputs carry each key's path on
        // branch 0 or 1 only (decided 2026-12-20, see `jade_copy`); its
        // signatures are merged back, as the BitBox02's.
        let mut copy = jade_copy(psbt.clone());
        hw.sign_tx(&mut copy).await.map_err(Error::from)?;
        take_signatures(&mut psbt, copy);
    } else {
        hw.sign_tx(&mut psbt).await.map_err(Error::from)?;
    }
    Ok(psbt)
}

/// The signatures a device put in `signed`, a copy of `psbt` it signed,
/// added to `psbt`.
fn take_signatures(psbt: &mut Psbt, mut signed: Psbt) {
    for (i, psbt_in) in psbt.inputs.iter_mut().enumerate() {
        if let Some(signed_in) = signed.inputs.get_mut(i) {
            psbt_in.partial_sigs.append(&mut signed_in.partial_sigs);
            if let Some(tap_key_sig) = signed_in.tap_key_sig {
                psbt_in.tap_key_sig = Some(tap_key_sig);
            }
            psbt_in
                .tap_script_sigs
                .append(&mut signed_in.tap_script_sigs);
        } else {
            log::error!(
                "Not all PSBT inputs are present in the signed copy. Signed copy: '{}'.",
                &signed
            );
        }
    }
}

/// Talia: the copy of a PSBT a Jade signs (decided 2026-12-20). Where a key
/// sits in more than one spending path of the vault, Liana derives its later
/// uses on branches 2/3, 4/5, ..., and an output to the vault carries the
/// key's path on each of them. A Jade checks the output against the vault it
/// holds whichever it reads, but it reads the first of its paths it finds,
/// and on a branch other than 0 or 1 it shows "Unusual change path suffix"
/// under "Verified wallet output" (firmware 1.0.42, sign_psbt.c). In the
/// copy, a key's path on another branch is left out of an output that also
/// carries the same key's path on branch 0 or 1. Signatures do not cover
/// the paths of outputs, so the Jade's signatures are those of `psbt`.
pub(crate) fn jade_copy(mut psbt: Psbt) -> Psbt {
    use liana::miniscript::bitcoin::bip32::{ChildNumber, DerivationPath};
    // The account a path is on and its branch, for a path ending in two
    // unhardened steps.
    fn branch(path: &DerivationPath) -> Option<(DerivationPath, u32)> {
        let steps: Vec<ChildNumber> = path.into_iter().copied().collect();
        match steps.as_slice() {
            [account @ .., ChildNumber::Normal { index: branch }, ChildNumber::Normal { .. }] => {
                Some((DerivationPath::from(account.to_vec()), *branch))
            }
            _ => None,
        }
    }
    for output in psbt.outputs.iter_mut() {
        let standard: Vec<(Fingerprint, DerivationPath)> = output
            .bip32_derivation
            .values()
            .filter_map(|(fingerprint, path)| match branch(path) {
                Some((account, 0 | 1)) => Some((*fingerprint, account)),
                _ => None,
            })
            .collect();
        output
            .bip32_derivation
            .retain(|_, (fingerprint, path)| match branch(path) {
                Some((account, b)) if b > 1 => !standard.contains(&(*fingerprint, account)),
                _ => true,
            });
    }
    psbt
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        app::{cache::Cache, state::PsbtsPanel},
        daemon::client::{Lianad, Request},
        utils::{mock::Daemon, sandbox::Sandbox},
    };

    use liana::descriptors::LianaDescriptor;
    use serde_json::json;
    use std::str::FromStr;

    const DESC: &str = "wsh(or_d(multi(2,[f714c228/48'/1'/0'/2']tpubDEwJnTwfKoMvu8AXXBPydBVWDpzNP5tatjjZ56q4TQioGL7iL9xzTbMoCCQ3tfGihtff7vtR4xsjcRuhZ7HWARVAkGZ1HZcpBhVdou76k7j/<0;1>/*,[2522f23c/48'/1'/0'/2']tpubDEoTU4bDW1EXN1rnLXnRfue1a7DeqjJcs39PkEeLcVXhVKzCnFo9yQX2EeeXJ6kh4hgbz5o9v7YAc1EE97AEJpJbKNmDxE3ZQo4msGPSp2J/<0;1>/*),and_v(v:thresh(1,pkh([f714c228/48'/1'/0'/2']tpubDEwJnTwfKoMvu8AXXBPydBVWDpzNP5tatjjZ56q4TQioGL7iL9xzTbMoCCQ3tfGihtff7vtR4xsjcRuhZ7HWARVAkGZ1HZcpBhVdou76k7j/<2;3>/*),a:pkh([2522f23c/48'/1'/0'/2']tpubDEoTU4bDW1EXN1rnLXnRfue1a7DeqjJcs39PkEeLcVXhVKzCnFo9yQX2EeeXJ6kh4hgbz5o9v7YAc1EE97AEJpJbKNmDxE3ZQo4msGPSp2J/<2;3>/*)),older(65535))))#9s8ekrce";

    /// A spend of the vault above, with its signatures (`test_update_psbt`).
    const PSBT: &str = "cHNidP8BAIkCAAAAAc0x/jtWvFugrl8zc34KVIlWCugXT6JNtgir6UqX+Vv6AQAAAAD9////AkBCDwAAAAAAIgAgtQu/fA/8rQhJ0I6wUoBDO0vNa3lgsEpEIj7rTOMnBcXuIEkBAAAAACIAIOdCiXh7yL2V/f6S6KMTOzgqKkqyIXgmFuwDnmXbIiosAAAAAAABAP04AQIAAAAAAQKYYriMs/PtSqm6LPNWWFYskTL6nWZegJdwxYcVCRn8vwEAAAAA/f///87D7dkdgMd1Laj/v6xspNRtrQXGP+8BPFMLqkeBb6MRAQAAAAD9////AuGQDgAAAAAAIlEg7DgdNxI7WybaPUZXcMCh+uN1E4X8E5DzJIlj83S+tIMQZFgBAAAAACIAIJZAn7j5iOen7xo2sKzjMc24llTZIuS+RpdwcLHtE6ufAUCksqYUJBbHB9x8eHdoRvRqiGzG4wQXpmY96vh14zAJEM2CS/oZaNVC4Wj8rY2cdjAvZj9dlVZFPbOxx9g5tFxUAUA24s2KJ7sjSHUAcUSd4yqRK/G3CZM8qhkhyHhGDSS0zZvZaIcgoqOPe23gH32wAI9Aax1gJUDv4kKOqOx64ltg9BADAAEBKxBkWAEAAAAAIgAglkCfuPmI56fvGjawrOMxzbiWVNki5L5Gl3Bwse0Tq58BBYZSIQIeYxzruE4/cvi6zbRmB1asJO0bMfUutoH0bpubw1zAZSEDLZSmORZKW/k5A+4QxJR2/H+vcV8U0WPX9SvS+MRMffNSrnNkdqkUmNf1mL657o/oxxnHkIrtdNkbge+IrGt2qRSIigBO15eaB9dj93ihNpAX9HHDuoisbJNRiAP//wCyaCIGAh5jHOu4Tj9y+LrNtGYHVqwk7Rsx9S62gfRum5vDXMBlHPcUwigwAACAAQAAgAAAAIACAACAAAAAAAAAAAAiBgIr7HqsyKEvERWQsmsv6FleMuXThpI77+TVkQ3TSOOLURz3FMIoMAAAgAEAAIAAAACAAgAAgAIAAAAAAAAAIgYDLZSmORZKW/k5A+4QxJR2/H+vcV8U0WPX9SvS+MRMffMcJSLyPDAAAIABAACAAAAAgAIAAIAAAAAAAAAAACIGA/h0pUXGHq1+kSuTYVTO8RHKfQLJlhfNtm+qdcIIr09jHCUi8jwwAACAAQAAgAAAAIACAACAAgAAAAAAAAAAIgICGAO/4xFiX/S5DXTV6uARFTcMwP1hto8BtPkdn3gIjf0c9xTCKDAAAIABAACAAAAAgAIAAIACAAAAAgAAACICAuNOSbsNRv31XkF2ygwCOuCnsJNRLhV0isJ/VRdj1k7IHPcUwigwAACAAQAAgAAAAIACAACAAAAAAAIAAAAiAgOpBJHEchNOeXuQwuLHlwOfkAyfoGvrYfb4pCFLKEPw2hwlIvI8MAAAgAEAAIAAAACAAgAAgAIAAAACAAAAIgIDyLkJiZTjLCysDOQotYs9us5CEYev4kyTYW2uL2r5H1McJSLyPDAAAIABAACAAAAAgAIAAIAAAAAAAgAAAAAiAgIlvGBvHRPmmVP6sn9g/akW2VJAvbJagMnZ/24gLdITsxz3FMIoMAAAgAEAAIAAAACAAgAAgAMAAAADAAAAIgIDNmVQOMMezQgABjk1zjfc3I2eKFJ4xLqT55jG4BP4p0Ec9xTCKDAAAIABAACAAAAAgAIAAIABAAAAAwAAACICA4Subm7T6yYCMWLgDtMy92hOgjanJefukbCOSVEHlX0IHCUi8jwwAACAAQAAgAAAAIACAACAAQAAAAMAAAAiAgPpsETw12nxLEM6OSOPfxp4YYj8NtRcLdqBpi3S4/BTuRwlIvI8MAAAgAEAAIAAAACAAgAAgAMAAAADAAAAAA==";

    /// Talia: a Jade signs a copy whose outputs carry each key's path on
    /// branch 0 or 1 only, where the output has one (decided 2026-12-20):
    /// on branch 2 or 3 the Jade shows "Unusual change path suffix" under
    /// a verified output of the vault. Every key stays in each output, and
    /// nothing a signature covers changes.
    #[test]
    fn a_jade_reads_each_key_of_an_output_on_branch_0_or_1() {
        use liana::miniscript::bitcoin::bip32::{ChildNumber, DerivationPath};
        use std::collections::BTreeSet;
        let branch = |path: &DerivationPath| match path.into_iter().rev().nth(1) {
            Some(ChildNumber::Normal { index }) => *index,
            other => panic!("{:?}", other),
        };
        let keys = |output: &liana::miniscript::bitcoin::psbt::Output| {
            output
                .bip32_derivation
                .values()
                .map(|(fingerprint, _)| *fingerprint)
                .collect::<BTreeSet<_>>()
        };
        // Both keys of this vault sit in two spending paths: its outputs
        // carry each on branches 0/1 and 2/3.
        let psbt = Psbt::from_str(PSBT).unwrap();
        assert!(psbt
            .outputs
            .iter()
            .any(|output| output.bip32_derivation.values().any(|(_, p)| branch(p) > 1)));
        let copy = jade_copy(psbt.clone());
        for (output, read) in psbt.outputs.iter().zip(&copy.outputs) {
            assert_eq!(keys(output), keys(read));
            assert!(read.bip32_derivation.values().all(|(_, p)| branch(p) <= 1));
        }
        assert_eq!(copy.unsigned_tx, psbt.unsigned_tx);
        assert_eq!(copy.inputs, psbt.inputs);

        // An output carrying a key on branch 2 or 3 only keeps it.
        let mut later_only = psbt.clone();
        for output in later_only.outputs.iter_mut() {
            output.bip32_derivation.retain(|_, (_, p)| branch(p) > 1);
        }
        assert_eq!(jade_copy(later_only.clone()).outputs, later_only.outputs);
    }

    /// Talia: the signatures a device gives on a copy are added to the
    /// PSBT itself (decided 2026-12-20).
    #[test]
    fn the_signatures_on_a_copy_are_taken_back() {
        let unsigned = {
            let mut psbt = Psbt::from_str(PSBT).unwrap();
            for input in psbt.inputs.iter_mut() {
                input.partial_sigs.clear();
            }
            psbt
        };
        // A signature of the first key, as a device gives it.
        let mut signed = Psbt::from_str(PSBT).unwrap();
        let key = *signed.inputs[0].bip32_derivation.keys().next().unwrap();
        let sig = liana::miniscript::bitcoin::ecdsa::Signature::from_str(
            "3045022100a9e2a6eb8b1b8a8e4e0b1f1ac2b9e4d0c5cf2d33a6a4d3c5b0e0b2c6c6b8c2a1022045b4d1fbd6f2f8a3b7c9c2c0b7a3d6e3f1a2b4c5d6e7f8091a2b3c4d5e6f7a8b01",
        )
        .unwrap();
        signed.inputs[0]
            .partial_sigs
            .insert(liana::miniscript::bitcoin::PublicKey::new(key), sig);
        let mut psbt = unsigned.clone();
        take_signatures(&mut psbt, jade_copy(signed.clone()));
        for (input, signed) in psbt.inputs.iter().zip(&signed.inputs) {
            assert_eq!(input.partial_sigs, signed.partial_sigs);
        }
        // The outputs keep every path the vault gave them.
        assert_eq!(psbt.outputs, unsigned.outputs);
    }

    /// Talia: a rescue only our rescue team can take on (rescue mode not
    /// switched on, or a rescue of the vault already with us) offers a
    /// meeting: the dialog closes, and Support opens under Services
    /// (decided 2026-12-01). Any other refusal offers no meeting.
    #[tokio::test]
    async fn a_rescue_our_team_must_take_on_offers_a_meeting() {
        use iced::futures::StreamExt;
        use liana::miniscript::bitcoin::secp256k1;
        async fn yields(task: Task<Message>) -> Vec<Message> {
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
        let desc = LianaDescriptor::from_str(DESC).unwrap();
        let secp = secp256k1::Secp256k1::verification_only();
        let tx = SpendTx::new(
            None,
            Psbt::from_str(PSBT).unwrap(),
            Vec::new(),
            &desc,
            &secp,
            Network::Testnet,
        );
        let daemon: Arc<dyn crate::daemon::Daemon + Sync + Send> =
            Arc::new(Lianad::new(Daemon::new(Vec::new()).run()));
        let cache = Cache::default();
        let book = || {
            Message::View(view::Message::TaliaRescue(
                talia_rescue::Action::BookMeeting,
            ))
        };
        for error in [
            talia_rescue::RescueError::NotOn,
            talia_rescue::RescueError::AlreadyOpen,
        ] {
            assert!(error.offers_meeting());
            let mut state = PsbtState::new(Arc::new(Wallet::new(desc.clone())), tx.clone(), true);
            state.modal = Some(PsbtModal::TaliaRescue(RescueModal::Failed(error)));
            let task = state.update(daemon.clone(), &cache, book());
            assert!(state.modal.is_none());
            let messages = yields(task).await;
            assert!(matches!(
                messages.as_slice(),
                [
                    Message::View(view::Message::Menu(crate::app::menu::Menu::Services)),
                    Message::View(view::Message::TaliaAccount(
                        crate::app::talia_account::Action::Open(
                            crate::app::talia_account::PageKind::Support
                        )
                    )),
                ]
            ));
        }
        let unreachable = talia_rescue::RescueError::Unreachable;
        assert!(!unreachable.offers_meeting());
        let mut state = PsbtState::new(Arc::new(Wallet::new(desc)), tx, true);
        state.modal = Some(PsbtModal::TaliaRescue(RescueModal::Failed(unreachable)));
        let task = state.update(daemon, &cache, book());
        assert!(state.modal.is_some());
        assert!(yields(task).await.is_empty());
    }

    #[tokio::test]
    async fn test_update_psbt() {
        let daemon = Daemon::new(vec![
            (
                Some(json!({"method": "getinfo", "params": Option::<Request>::None})),
                Ok(json!({
                    "version": "",
                    "network": "signet",
                    "block_height": 1000,
                    "sync": 1.0,
                    "descriptors": { "main": LianaDescriptor::from_str(DESC).unwrap() },
                    "receive_index": 4,
                    "change_index": 3,
                    "timestamp": 1000,
                })),
            ),
            (
                Some(json!({"method": "listspendtxs", "params": Option::<Request>::None})),
                Ok(json!({ "spend_txs": [{
                    "psbt": PSBT,
                    "status": "broadcastable",
                }]})),
            ),
            (
                Some(
                    json!({"method": "listcoins", "params": vec![Vec::new(), vec!["fa5bf9974ae9ab08b64da24f17e80a5689540a7e73335faea05bbc563bfe31cd:1"]]}),
                ),
                Ok(json!({ "coins": [{
                    "amount": 10000,
                    "outpoint": "fa5bf9974ae9ab08b64da24f17e80a5689540a7e73335faea05bbc563bfe31cd:1",
                    "address": "TB1QJEQFLW8E3RN60MC6X6C2ECE3EKUFV4XEYTJTU35HWPCTRMGN4W0S3DCXH5",
                    "block_height": 200949,
                    "derivation_index": 0,
                    "is_immature": false,
                    "is_change": false,
                    "is_from_self": false,

                }]})),
            ),
            (
                Some(json!({"method": "getlabels", "params": vec![vec![
                    "4bc07e8fe753f7314b69da02a7cfbedc3e4e0d5fbee316a048240ae87b8aaa58",
                    "4bc07e8fe753f7314b69da02a7cfbedc3e4e0d5fbee316a048240ae87b8aaa58:0",
                    "4bc07e8fe753f7314b69da02a7cfbedc3e4e0d5fbee316a048240ae87b8aaa58:1",
                    "fa5bf9974ae9ab08b64da24f17e80a5689540a7e73335faea05bbc563bfe31cd:1",
                    "tb1qjeqflw8e3rn60mc6x6c2ece3ekufv4xeytjtu35hwpctrmgn4w0s3dcxh5",
                    "tb1qk59m7lq0ljkssjws36c99qzr8d9u66mevzcy53pz8m45ece8qhzs6alndx",
                    "tb1quapgj7rmez7etl07jt52xyem8q4z5j4jy9uzv9hvqw0xtkez9gkqaw7rgr",
                ]]})),
                Ok(json!({ "labels": {}})),
            ),
            (
                Some(json!({"method": "updatespend", "params": vec![vec![json!({})]]})),
                Ok(json!({})),
            ),
        ]);
        let wallet = Arc::new(Wallet::new(LianaDescriptor::from_str(DESC).unwrap()));
        let sandbox: Sandbox<PsbtsPanel> = Sandbox::new(PsbtsPanel::new(wallet.clone()));
        let client = Arc::new(Lianad::new(daemon.run()));
        let cache = Cache::default();
        let sandbox = sandbox
            .load(client.clone(), &Cache::default(), wallet)
            .await;
        let _sandbox = sandbox
            .update(
                client.clone(),
                &cache,
                Message::View(view::Message::Select(0)),
            )
            .await;
    }

    /// "Which device?" is asked once per key (decided 2026-11-30): the
    /// answer is kept in the vault's settings at once.
    #[tokio::test]
    async fn an_answer_to_which_device_is_kept() {
        use liana_ui::component::device::Model;
        let root = std::env::temp_dir().join(format!("talia-keep-answer-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let datadir = LianaDirectory::new(root.clone());
        let wallet = Arc::new(Wallet::new(LianaDescriptor::from_str(DESC).unwrap()));
        let network_dir = datadir.network_directory(Network::Signet);
        std::fs::create_dir_all(network_dir.path()).unwrap();
        std::fs::write(
            network_dir
                .path()
                .join(crate::app::settings::SETTINGS_FILE_NAME),
            json!({ "wallets": [{
                "name": "vault",
                "alias": null,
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
        let mut modal = SignModal::new(
            HashSet::new(),
            wallet.clone(),
            datadir.clone(),
            Network::Signet,
            true,
            None,
            Default::default(),
        );
        let ours = Fingerprint::from_str("f714c228").unwrap();
        let stranger = Fingerprint::from_str("aabbccdd").unwrap();

        // A key that is not this vault's is never written down.
        let _ = modal.keep_answer(stranger, Model::Jade);
        assert!(!modal.known.contains_key(&stranger));

        // The vault's key: kept in the window, and in the settings file.
        let _ = modal.keep_answer(ours, Model::BitBoxNova);
        assert_eq!(modal.known.get(&ours), Some(&Model::BitBoxNova));
        let saved = crate::app::state::settings::wallet::remember_key_devices(
            datadir.clone(),
            Network::Signet,
            wallet.clone(),
            modal.known.clone().into_iter().collect(),
        )
        .await
        .unwrap();
        assert_eq!(saved.key_devices.get(&ours), Some(&Model::BitBoxNova));
        let settings = crate::app::settings::WalletSettings::from_file(&network_dir, |w| {
            w.descriptor_checksum == wallet.descriptor_checksum
        })
        .unwrap()
        .unwrap();
        assert_eq!(settings.key_devices().get(&ours), Some(&Model::BitBoxNova));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Talia: a rescue's signed file loaded back from the Import under the
    /// Rescue Key's row (decided 2026-12-01): merged as the co-signer's
    /// file is, the draft has its 1 of 1 signature and can be sent.
    #[tokio::test]
    async fn a_rescue_signed_by_file_fills_its_signature() {
        use liana::miniscript::bitcoin::{
            bip32::ChildNumber, ecdsa, secp256k1, PublicKey, Sequence,
        };
        let desc = LianaDescriptor::from_str(DESC).unwrap();
        let wallet = Arc::new(Wallet::new(desc.clone()));
        // The layer after 65535 blocks, either key alone; one of them is
        // taken for our Rescue Key here.
        let rescue = Fingerprint::from_str("2522f23c").unwrap();
        let ours: view::signers::OurKeys = (Vec::new(), Some(vec![rescue]));
        let mut psbt = Psbt::from_str(PSBT).unwrap();
        for input in &mut psbt.inputs {
            input.partial_sigs.clear();
        }
        for txin in &mut psbt.unsigned_tx.input {
            txin.sequence = Sequence::from_height(65535);
        }
        let coin: crate::daemon::model::Coin = serde_json::from_value(json!({
            "amount": 22_570_000,
            "outpoint": "fa5bf9974ae9ab08b64da24f17e80a5689540a7e73335faea05bbc563bfe31cd:1",
            "address": "TB1QJEQFLW8E3RN60MC6X6C2ECE3EKUFV4XEYTJTU35HWPCTRMGN4W0S3DCXH5",
            "block_height": 1,
            "derivation_index": 0,
            "is_immature": false,
            "is_change": false,
            "is_from_self": false,
        }))
        .unwrap();
        let secp = secp256k1::Secp256k1::verification_only();
        let mut tx = SpendTx::new(
            None,
            psbt.clone(),
            vec![coin],
            &desc,
            &secp,
            Network::Testnet,
        );
        tx.status = SpendStatus::Unsigned;
        let mut state = PsbtState::new(wallet, tx, true);
        let signers = |state: &PsbtState| {
            view::transaction::draft_signers(&state.tx, &state.desc_policy, Some(&ours))
        };
        let kept = view::signers::KeptDevices {
            known: &HashMap::new(),
            registered: &[],
        };
        let on_rescue = |signers: &Signers| {
            signers
                .keys
                .iter()
                .find(|key| key.fingerprint == rescue)
                .map(|key| signers.by_file(key, true, kept))
        };
        let before = signers(&state);
        assert_eq!((before.signed(), before.needed), (0, 1));
        // The file pair is under the Rescue Key's row.
        assert_eq!(on_rescue(&before), Some(true));

        // The file as it comes back: signed by the Rescue Key on its layer
        // (the made-up signature is never checked here).
        let mut signed = psbt;
        let signature =
            ecdsa::Signature::sighash_all(secp256k1::Secp256k1::signing_only().sign_ecdsa(
                &secp256k1::Message::from_digest([1u8; 32]),
                &secp256k1::SecretKey::from_slice(&[7u8; 32]).unwrap(),
            ));
        for input in &mut signed.inputs {
            let on_layer: Vec<_> = input
                .bip32_derivation
                .iter()
                .filter(|(_, (fp, path))| {
                    *fp == rescue
                        && path.as_ref().iter().rev().nth(1)
                            == Some(&ChildNumber::from_normal_idx(2).unwrap())
                })
                .map(|(key, _)| *key)
                .collect();
            assert_eq!(on_layer.len(), 1);
            input
                .partial_sigs
                .insert(PublicKey::new(on_layer[0]), signature);
        }
        let daemon: Arc<dyn crate::daemon::Daemon + Sync + Send> =
            Arc::new(Lianad::new(Daemon::new(Vec::new()).run()));
        // Its wait has passed.
        let mut cache = Cache::default();
        cache.daemon_cache.blockheight = 70_000;
        let _ = state.update(
            daemon,
            &cache,
            Message::Export(ImportExportMessage::Progress(Progress::Psbt(signed))),
        );
        let after = signers(&state);
        assert_eq!((after.signed(), after.needed), (1, 1));
        assert_eq!(state.tx.status, SpendStatus::Broadcastable);
        // Signed: the pair is gone from its row.
        assert_eq!(on_rescue(&after), Some(false));
    }

    /// Talia: a key whose device is replaced through "Replace device" is
    /// offered a new name; nothing starts on the device behind the dialog,
    /// and "Keep name" closes it (decided 2026-12-01).
    #[tokio::test]
    async fn a_replaced_device_asks_to_rename_its_key() {
        use liana::miniscript::bitcoin::secp256k1;
        use liana_ui::component::device::Model;
        let desc = LianaDescriptor::from_str(DESC).unwrap();
        let key = Fingerprint::from_str("f714c228").unwrap();
        let mut wallet =
            Wallet::new(desc.clone()).with_key_devices(HashMap::from([(key, Model::LedgerNanoX)]));
        wallet.keys_aliases.insert(key, "Ledger in the safe".into());
        let root = std::env::temp_dir().join(format!("talia-rename-key-{}", std::process::id()));
        let mut modal = SignModal::new(
            HashSet::new(),
            Arc::new(wallet),
            LianaDirectory::new(root.clone()),
            Network::Signet,
            true,
            None,
            Default::default(),
        );
        let daemon: Arc<dyn crate::daemon::Daemon + Sync + Send> =
            Arc::new(Lianad::new(Daemon::new(Vec::new()).run()));
        let secp = secp256k1::Secp256k1::verification_only();
        let mut tx = SpendTx::new(
            None,
            Psbt::from_str(PSBT).unwrap(),
            Vec::new(),
            &desc,
            &secp,
            Network::Testnet,
        );
        let mut say = |modal: &mut SignModal, m: view::DeviceMessage| {
            let _ = modal.update(
                daemon.clone(),
                Message::View(view::Message::Device(m)),
                &mut tx,
            );
        };
        let pick = |model| view::DeviceMessage::Guide(crate::view::device::Message::Pick(model));
        let another = view::DeviceMessage::Guide(crate::view::device::Message::Another);

        say(&mut modal, view::DeviceMessage::Key(key));
        // The same device again: nothing to ask.
        say(&mut modal, another.clone());
        say(&mut modal, pick(Model::LedgerNanoX));
        assert!(modal.rename.is_none());
        // Another device: "Rename this key?", its label in the field.
        say(&mut modal, another.clone());
        say(&mut modal, pick(Model::Coldcard));
        let dialog = modal.rename.as_ref().unwrap();
        assert_eq!(dialog.label.value, "Ledger in the safe");
        say(
            &mut modal,
            view::DeviceMessage::Rename("Coldcard at home".into()),
        );
        assert_eq!(
            modal.rename.as_ref().unwrap().label.value,
            "Coldcard at home"
        );
        // A blank label cannot be saved.
        say(&mut modal, view::DeviceMessage::Rename("  ".into()));
        assert!(!modal.rename.as_ref().unwrap().can_save());
        say(&mut modal, view::DeviceMessage::SaveName);
        assert!(!modal.rename.as_ref().unwrap().saving);
        // "Keep name": closed, the name as it was.
        say(&mut modal, view::DeviceMessage::KeepName);
        assert!(modal.rename.is_none());
        assert_eq!(
            modal.wallet.keys_aliases.get(&key).map(String::as_str),
            Some("Ledger in the safe")
        );
        // Saved elsewhere: the window names the key so.
        let _ = modal.update(
            daemon.clone(),
            Message::KeyRenamed(key, Ok("Coldcard at home".into())),
            &mut tx,
        );
        assert_eq!(
            modal.wallet.keys_aliases.get(&key).map(String::as_str),
            Some("Coldcard at home")
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Talia: a device found by itself for a key the vault keeps on
    /// another device asks "This key is on a Coldcard" first; nothing is
    /// written before "Replace", "Keep" is not asked again, and a key
    /// without a device is written down by itself. "Replace" leads to
    /// "Rename this key?", and a transaction signed meanwhile closes the
    /// window only once the questions are answered (decided 2026-12-02).
    #[tokio::test]
    async fn another_device_for_a_key_is_asked_about_first() {
        use super::super::rename_key::ReplaceDevice;
        use iced::futures::StreamExt;
        use liana::miniscript::bitcoin::secp256k1;
        use liana_ui::component::device::Model;
        async fn yields(task: Task<Message>) -> Vec<Message> {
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
        let desc = LianaDescriptor::from_str(DESC).unwrap();
        let key = Fingerprint::from_str("f714c228").unwrap();
        let other = Fingerprint::from_str("2522f23c").unwrap();
        let mut wallet =
            Wallet::new(desc.clone()).with_key_devices(HashMap::from([(key, Model::LedgerNanoX)]));
        wallet.keys_aliases.insert(key, "Ledger in the safe".into());
        let root = std::env::temp_dir().join(format!("talia-replace-ask-{}", std::process::id()));
        let mut modal = SignModal::new(
            HashSet::new(),
            Arc::new(wallet),
            LianaDirectory::new(root.clone()),
            Network::Signet,
            true,
            None,
            Default::default(),
        );
        let daemon: Arc<dyn crate::daemon::Daemon + Sync + Send> =
            Arc::new(Lianad::new(Daemon::new(Vec::new()).run()));
        let secp = secp256k1::Secp256k1::verification_only();
        let mut tx = SpendTx::new(
            None,
            Psbt::from_str(PSBT).unwrap(),
            Vec::new(),
            &desc,
            &secp,
            Network::Testnet,
        );
        let device = |m| Message::View(view::Message::Device(m));

        // A Coldcard proves the Ledger's key: asked, nothing written.
        let _ = modal.remember(vec![(key, Model::Coldcard)]);
        assert_eq!(
            modal.replace,
            Some(ReplaceDevice {
                fingerprint: key,
                old: Model::LedgerNanoX,
                new: Model::Coldcard
            })
        );
        assert_eq!(modal.known.get(&key), Some(&Model::LedgerNanoX));
        // "Keep Ledger Nano X": nothing written, and not asked again.
        let _ = modal.update(
            daemon.clone(),
            device(view::DeviceMessage::KeepDevice),
            &mut tx,
        );
        assert_eq!(modal.replace, None);
        let _ = modal.remember(vec![(key, Model::Coldcard)]);
        assert_eq!(modal.replace, None);
        assert_eq!(modal.known.get(&key), Some(&Model::LedgerNanoX));
        // A key without a device: written down by itself.
        let _ = modal.remember(vec![(other, Model::Jade)]);
        assert_eq!(modal.known.get(&other), Some(&Model::Jade));
        assert_eq!(modal.replace, None);

        // Another Ledger: asked; "Replace" writes it and asks for a name.
        let _ = modal.remember(vec![(key, Model::LedgerFlex)]);
        assert!(modal
            .replace
            .is_some_and(|asked| asked.new == Model::LedgerFlex));
        let _ = modal.update(
            daemon.clone(),
            device(view::DeviceMessage::ReplaceDevice),
            &mut tx,
        );
        assert_eq!(modal.known.get(&key), Some(&Model::LedgerFlex));
        assert_eq!(
            modal.rename.as_ref().map(|r| r.label.value.as_str()),
            Some("Ledger in the safe")
        );
        // Signed meanwhile: the window waits for the name's answer.
        modal.ended = Some((key, true));
        let sent =
            yields(modal.update(daemon.clone(), device(view::DeviceMessage::Ended), &mut tx)).await;
        assert!(sent.is_empty());
        let sent = yields(modal.update(
            daemon.clone(),
            device(view::DeviceMessage::KeepName),
            &mut tx,
        ))
        .await;
        assert!(matches!(
            sent.as_slice(),
            [Message::View(view::Message::Spend(
                view::SpendTxMessage::Cancel
            ))]
        ));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Talia: a device that gives the transaction back without a new
    /// signature of its key did not sign (decided 2026-12-01): the key is
    /// not counted as signed, the window stays open with the reason, and a
    /// real signature is counted as before.
    #[tokio::test]
    async fn a_device_that_adds_no_signature_did_not_sign() {
        use liana::miniscript::bitcoin::{ecdsa, secp256k1, PublicKey};
        let desc = LianaDescriptor::from_str(DESC).unwrap();
        let key = Fingerprint::from_str("f714c228").unwrap();
        let root = std::env::temp_dir().join(format!("talia-no-signature-{}", std::process::id()));
        let mut modal = SignModal::new(
            HashSet::new(),
            Arc::new(Wallet::new(desc.clone())),
            LianaDirectory::new(root.clone()),
            Network::Signet,
            true,
            None,
            Default::default(),
        );
        let daemon: Arc<dyn crate::daemon::Daemon + Sync + Send> =
            Arc::new(Lianad::new(Daemon::new(Vec::new()).run()));
        let mut unsigned = Psbt::from_str(PSBT).unwrap();
        for input in &mut unsigned.inputs {
            input.partial_sigs.clear();
        }
        let secp = secp256k1::Secp256k1::verification_only();
        let mut tx = SpendTx::new(
            None,
            unsigned.clone(),
            Vec::new(),
            &desc,
            &secp,
            Network::Testnet,
        );

        // The same transaction back, nothing added.
        let _ = modal.update(
            daemon.clone(),
            Message::Signed(key, Ok(unsigned.clone())),
            &mut tx,
        );
        assert!(!modal.signed.contains(&key));
        assert!(modal.ended.is_none());
        assert!(matches!(
            modal.error,
            Some(Error::HardwareWallet(async_hwi::Error::DeviceDidNotSign))
        ));
        assert_eq!(
            crate::hw::error_message(&async_hwi::Error::DeviceDidNotSign),
            "The signing device did not sign."
        );

        // A signature of its key: signed.
        let mut signed = unsigned.clone();
        let signature =
            ecdsa::Signature::sighash_all(secp256k1::Secp256k1::signing_only().sign_ecdsa(
                &secp256k1::Message::from_digest([1u8; 32]),
                &secp256k1::SecretKey::from_slice(&[7u8; 32]).unwrap(),
            ));
        let pubkey = *signed.inputs[0]
            .bip32_derivation
            .iter()
            .find(|(_, (fp, _))| *fp == key)
            .unwrap()
            .0;
        signed.inputs[0]
            .partial_sigs
            .insert(PublicKey::new(pubkey), signature);
        let _ = modal.update(daemon.clone(), Message::Signed(key, Ok(signed)), &mut tx);
        assert!(modal.signed.contains(&key));
        assert!(modal.error.is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Talia: a Coldcard says it does not hold the vault only when asked to
    /// sign ("Miniscript wallet not found"). The window registers the vault
    /// on it, once, instead of showing an error (decided 2026-12-01).
    #[test]
    fn a_device_without_the_vault_is_asked_to_register_it_once() {
        use async_hwi::{AddressScript, DeviceKind, Version, HWI};
        use liana::miniscript::bitcoin::bip32::{DerivationPath, Xpub};

        #[derive(Debug)]
        struct NoVault;
        #[async_trait::async_trait]
        impl HWI for NoVault {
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
                _name: &str,
                _policy: &str,
            ) -> Result<Option<[u8; 32]>, async_hwi::Error> {
                unimplemented!()
            }
            async fn is_wallet_registered(
                &self,
                _name: &str,
                _policy: &str,
            ) -> Result<bool, async_hwi::Error> {
                unimplemented!()
            }
            async fn display_address(
                &self,
                _script: &AddressScript,
            ) -> Result<(), async_hwi::Error> {
                unimplemented!()
            }
            async fn sign_tx(&self, _tx: &mut Psbt) -> Result<(), async_hwi::Error> {
                unimplemented!()
            }
        }

        let root = std::env::temp_dir().join(format!("talia-no-vault-{}", std::process::id()));
        let wallet = Arc::new(Wallet::new(LianaDescriptor::from_str(DESC).unwrap()));
        let mut modal = SignModal::new(
            HashSet::new(),
            wallet,
            LianaDirectory::new(root),
            Network::Signet,
            true,
            None,
            Default::default(),
        );
        let coldcard = Fingerprint::from_str("f714c228").unwrap();
        modal.hws.list.push(HardwareWallet::Supported {
            id: "coldcard".to_string(),
            device: Arc::new(NoVault),
            kind: DeviceKind::Coldcard,
            fingerprint: coldcard,
            version: None,
            registered: None,
            alias: None,
        });
        let not_found = Error::HardwareWallet(async_hwi::Error::Device(
            r#"Decoding(Protocol("Miniscript wallet not found"))"#.to_string(),
        ));
        let other = Error::HardwareWallet(async_hwi::Error::Device("Transport(Hid)".to_string()));

        // Registered first, on the device that said so.
        assert_eq!(modal.register_on_refusal(coldcard, &not_found), Some(0));
        // Any other failure stays an error.
        assert_eq!(modal.register_on_refusal(coldcard, &other), None);
        // Once: a device that still says so after being asked shows the error.
        modal.asked_to_register.insert(coldcard);
        assert_eq!(modal.register_on_refusal(coldcard, &not_found), None);
    }

    /// Talia: the draft's page and its signatures around "Use this layer"
    /// (decided 2026-12-01).
    mod signatures {
        use super::*;
        use crate::daemon::DaemonError;
        use liana::miniscript::bitcoin::{secp256k1, Sequence};

        const KEY: &str = "f714c228";

        fn fp(hex: &str) -> Fingerprint {
            Fingerprint::from_str(hex).unwrap()
        }

        fn unsigned() -> Psbt {
            let mut psbt = Psbt::from_str(PSBT).unwrap();
            for input in &mut psbt.inputs {
                input.partial_sigs.clear();
            }
            psbt
        }

        /// The same payment, built again for the layer after 65535 blocks
        /// (as `talia_layers::set_layer_sequence` marks it): another txid.
        fn on_layer(mut psbt: Psbt) -> Psbt {
            for txin in &mut psbt.unsigned_tx.input {
                txin.sequence = Sequence::from_height(65535);
            }
            psbt
        }

        fn signed_by(mut psbt: Psbt, key: Fingerprint) -> Psbt {
            crate::hw::fake::add_signature(&mut psbt, key);
            psbt
        }

        type Answers = Vec<(
            Option<serde_json::Value>,
            Result<serde_json::Value, DaemonError>,
        )>;

        /// The draft's page, unsigned and saved, its daemon answering
        /// `answers` in order.
        fn page(
            tag: &str,
            answers: Answers,
        ) -> (
            PsbtState,
            Arc<dyn crate::daemon::Daemon + Sync + Send>,
            Cache,
        ) {
            page_of(tag, unsigned(), answers)
        }

        /// The page of the draft `psbt`.
        fn page_of(
            tag: &str,
            psbt: Psbt,
            answers: Answers,
        ) -> (
            PsbtState,
            Arc<dyn crate::daemon::Daemon + Sync + Send>,
            Cache,
        ) {
            let desc = LianaDescriptor::from_str(DESC).unwrap();
            let secp = secp256k1::Secp256k1::verification_only();
            let mut tx = SpendTx::new(None, psbt, Vec::new(), &desc, &secp, Network::Testnet);
            tx.status = SpendStatus::Unsigned;
            let root =
                std::env::temp_dir().join(format!("talia-signatures-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            let cache = Cache {
                datadir_path: LianaDirectory::new(root),
                network: Network::Testnet,
                ..Cache::default()
            };
            let daemon: Arc<dyn crate::daemon::Daemon + Sync + Send> =
                Arc::new(Lianad::new(Daemon::new(answers).run()));
            (
                PsbtState::new(Arc::new(Wallet::new(desc)), tx, true),
                daemon,
                cache,
            )
        }

        fn rebuilt(psbt: Psbt) -> Message {
            Message::TaliaLayers(talia_layers::Event::Rebuilt(Ok(Box::new(psbt))))
        }

        /// The page's payment from two coins: a device's or a file's
        /// signatures can then cover one coin and not the other.
        fn two_coins() -> Psbt {
            let mut psbt = unsigned();
            let mut txin = psbt.unsigned_tx.input[0].clone();
            txin.previous_output.vout += 1;
            psbt.unsigned_tx.input.push(txin);
            let input = psbt.inputs[0].clone();
            psbt.inputs.push(input);
            psbt
        }

        /// `psbt` signed by `key` on its first coin only.
        fn first_coin_signed_by(psbt: Psbt, key: Fingerprint) -> Psbt {
            let mut psbt = signed_by(psbt, key);
            psbt.inputs[1].partial_sigs.clear();
            psbt
        }

        /// `psbt` without its key paths, as a trimmed copy comes back.
        fn without_key_paths(mut psbt: Psbt) -> Psbt {
            for input in &mut psbt.inputs {
                input.bip32_derivation.clear();
            }
            for output in &mut psbt.outputs {
                output.bip32_derivation.clear();
            }
            psbt
        }

        fn getinfo() -> (
            Option<serde_json::Value>,
            Result<serde_json::Value, DaemonError>,
        ) {
            (
                Some(json!({"method": "getinfo", "params": Option::<Request>::None})),
                Ok(json!({
                    "version": "",
                    "network": "testnet",
                    "block_height": 1000,
                    "sync": 1.0,
                    "descriptors": { "main": LianaDescriptor::from_str(DESC).unwrap() },
                    "receive_index": 4,
                    "change_index": 3,
                    "timestamp": 1000,
                })),
            )
        }

        fn drafts(
            psbts: &[&Psbt],
        ) -> (
            Option<serde_json::Value>,
            Result<serde_json::Value, DaemonError>,
        ) {
            let spend_txs: Vec<_> = psbts
                .iter()
                .map(|psbt| json!({ "psbt": psbt.to_string() }))
                .collect();
            (
                Some(json!({"method": "listspendtxs", "params": Option::<Request>::None})),
                Ok(json!({ "spend_txs": spend_txs })),
            )
        }

        fn saves(
            psbt: &Psbt,
        ) -> (
            Option<serde_json::Value>,
            Result<serde_json::Value, DaemonError>,
        ) {
            (
                Some(json!({"method": "updatespend", "params": [psbt.to_string()]})),
                Ok(json!({})),
            )
        }

        /// Talia: the vault saves the draft with the device's signature,
        /// never the device's own copy (decided 2026-12-01): the copy
        /// carried whatever else the device changed, here its key paths
        /// dropped.
        #[tokio::test(start_paused = true)]
        async fn the_vault_saves_the_draft_with_the_signature() {
            let key = fp(KEY);
            let merged = signed_by(unsigned(), key);
            let (mut state, daemon, cache) = page("merged", vec![saves(&merged)]);
            let _ = state.update(daemon.clone(), &cache, sign_with(key));
            let copy = without_key_paths(merged.clone());
            let task = state.update(daemon.clone(), &cache, Message::Signed(key, Ok(copy)));
            for message in yields(task).await {
                let _ = state.update(daemon.clone(), &cache, message);
            }
            assert_eq!(state.tx.psbt, merged);
            assert!(state.tx.signers().contains(&key));
        }

        /// Talia: a device that signs some of the coins only did not sign
        /// (decided 2026-12-01): nothing is saved, and the draft stays as it
        /// was. Saved, it could no longer be listed in Drafts.
        #[tokio::test]
        async fn a_device_that_signs_some_coins_only_did_not_sign() {
            let key = fp(KEY);
            // No request is mocked: a save fails the test.
            let (mut state, daemon, cache) = page_of("part", two_coins(), Vec::new());
            let before = state.tx.psbt.clone();
            let _ = state.update(daemon.clone(), &cache, sign_with(key));
            let partial = first_coin_signed_by(two_coins(), key);
            let task = state.update(daemon.clone(), &cache, Message::Signed(key, Ok(partial)));
            assert!(yields(task).await.is_empty());
            let Some(PsbtModal::Sign(modal)) = &state.modal else {
                panic!("the window closed");
            };
            assert!(matches!(
                modal.error,
                Some(Error::HardwareWallet(async_hwi::Error::DeviceDidNotSign))
            ));
            assert!(!modal.saving());
            assert_eq!(state.tx.psbt, before);
        }

        /// Talia: a file whose signatures break the draft is refused with a
        /// reason, and the page stays as it was (decided 2026-12-01). The
        /// app closed on it.
        #[test]
        fn a_file_that_breaks_the_draft_is_refused() {
            let (mut state, daemon, cache) = page_of("file-part", two_coins(), Vec::new());
            let before = state.tx.psbt.clone();
            let file = first_coin_signed_by(two_coins(), fp(KEY));
            let _ = state.update(
                daemon,
                &cache,
                Message::Export(ImportExportMessage::Progress(Progress::Psbt(file))),
            );
            assert_eq!(state.tx.psbt, before);
            assert!(matches!(
                &state.warning,
                Some(Error::Message(m)) if *m == crate::t!("export-error-psbt")
            ));
        }

        /// Talia: an imported file is checked with the draft it joins,
        /// before the vault saves them together (decided 2026-12-01). A file
        /// with no key paths and a signature on one coin passed alone, and
        /// the draft it made crashed the app each time Drafts was listed. A
        /// file that signs every coin is saved with the draft's key paths.
        #[tokio::test]
        async fn an_imported_file_is_checked_with_the_draft_it_joins() {
            let key = fp(KEY);
            let saved = two_coins();
            let txid = saved.unsigned_tx.compute_txid();
            let desc = LianaDescriptor::from_str(DESC).unwrap();
            let import = |file: Psbt, answers: Answers| async move {
                let path = std::env::temp_dir().join(format!(
                    "talia-import-{}-{}.psbt",
                    file.inputs[1].partial_sigs.len(),
                    std::process::id()
                ));
                std::fs::write(&path, file.to_string()).unwrap();
                let daemon: Arc<dyn crate::daemon::Daemon + Sync + Send> =
                    Arc::new(Lianad::new(Daemon::new(answers).run()));
                let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
                let res =
                    crate::export::import_psbt(Some(daemon), &sender, path.clone(), Some(txid))
                        .await;
                let _ = std::fs::remove_file(path);
                let mut sent = None;
                while let Ok(progress) = receiver.try_recv() {
                    if let Progress::Psbt(psbt) = progress {
                        sent = Some(psbt);
                    }
                }
                (res, sent)
            };

            let part = without_key_paths(first_coin_signed_by(two_coins(), key));
            // Alone it reads as no signature at all.
            assert!(desc.partial_spend_info(&part).is_ok());
            // No save is mocked: a save fails the test.
            let (res, sent) = import(part, vec![getinfo(), drafts(&[&saved])]).await;
            assert!(matches!(res, Err(crate::export::Error::InsanePsbt)));
            assert!(sent.is_none());

            let whole = without_key_paths(signed_by(two_coins(), key));
            let merged = signed_by(two_coins(), key);
            let (res, sent) =
                import(whole, vec![getinfo(), drafts(&[&saved]), saves(&merged)]).await;
            assert!(res.is_ok(), "{:?}", res);
            assert_eq!(sent, Some(merged));
        }

        /// Talia: a draft saved before its signatures were checked as a
        /// whole is left out of Drafts, and the others listed (decided
        /// 2026-12-01). Every listing crashed the app.
        #[tokio::test]
        async fn a_draft_that_cannot_be_read_is_left_out_of_drafts() {
            let broken = first_coin_signed_by(two_coins(), fp(KEY));
            let fine = Psbt::from_str(PSBT).unwrap();
            let daemon: Arc<dyn crate::daemon::Daemon + Sync + Send> = Arc::new(Lianad::new(
                Daemon::new(vec![
                    getinfo(),
                    drafts(&[&broken, &fine]),
                    (None, Ok(json!({ "coins": [] }))),
                    (None, Ok(json!({ "labels": {} }))),
                ])
                .run(),
            ));
            let listed = daemon.list_spend_transactions(None).await.unwrap();
            assert_eq!(listed.len(), 1);
            assert_eq!(listed[0].psbt, fine);
        }

        fn sign_with(key: Fingerprint) -> Message {
            Message::View(view::Message::Spend(view::SpendTxMessage::SignWith(key)))
        }

        /// A file of the transaction "Use this layer" replaced is refused:
        /// its signatures were merged into the new transaction by input
        /// index, and the key read as signed on a transaction it never
        /// signed. A file of the transaction on the page is taken.
        #[test]
        fn a_file_for_the_old_transaction_is_refused() {
            let (mut state, daemon, cache) = page("import", Vec::new());
            let old = state.tx.psbt.clone();
            let _ = state.update(
                daemon.clone(),
                &cache,
                Message::View(view::Message::ImportPsbt),
            );
            assert!(matches!(state.modal, Some(PsbtModal::Export(_))));
            // The transaction is replaced while the file is read.
            let _ = state.update(daemon.clone(), &cache, rebuilt(on_layer(old.clone())));
            let new = state.tx.psbt.clone();
            assert_ne!(
                new.unsigned_tx.compute_txid(),
                old.unsigned_tx.compute_txid()
            );
            let file =
                |psbt: Psbt| Message::Export(ImportExportMessage::Progress(Progress::Psbt(psbt)));
            let _ = state.update(daemon.clone(), &cache, file(signed_by(old, fp(KEY))));
            assert_eq!(state.tx.psbt, new);
            assert!(!state.tx.signers().contains(&fp(KEY)));
            assert!(matches!(
                &state.warning,
                Some(Error::Message(m)) if *m == crate::t!("export-error-other-transaction")
            ));
            // The file of the transaction on the page.
            let _ = state.update(daemon, &cache, file(signed_by(new, fp(KEY))));
            assert!(state.tx.signers().contains(&fp(KEY)));
        }

        /// Nothing is signed while "Use this layer" builds the payment
        /// again: no signing window, no file. The rebuild replaces the
        /// transaction and deletes the old draft, so a window opened on it
        /// kept the everyday keys and a signature made there was lost.
        /// Once built, the window opens on the layer's keys.
        #[test]
        fn nothing_is_signed_while_a_layer_is_being_built() {
            let (mut state, daemon, cache) = page("busy", Vec::new());
            state.layer_busy = Some(65535);
            for message in [
                sign_with(fp(KEY)),
                Message::View(view::Message::Spend(view::SpendTxMessage::Sign)),
                Message::View(view::Message::ImportPsbt),
                Message::View(view::Message::ExportPsbt),
            ] {
                let _ = state.update(daemon.clone(), &cache, message);
                assert!(state.modal.is_none());
            }
            let shown = state.tx.psbt.clone();
            let _ = state.update(daemon.clone(), &cache, rebuilt(on_layer(shown)));
            assert_eq!(state.tx.recovery_timelock(), Some(65535));
            let _ = state.update(daemon, &cache, sign_with(fp(KEY)));
            let Some(PsbtModal::Sign(modal)) = &state.modal else {
                panic!("no signing window");
            };
            assert_eq!(modal.recovery_timelock, Some(65535));
        }

        /// What a task yields, run to its end.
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

        /// A signature the vault could not save: the window stays open
        /// with the reason, the key is not counted, and the same key signs
        /// again. The window used to close after the device's last word,
        /// the signature kept in memory only, and the same key was then
        /// told it "did not sign". Once saved, the signature counts and
        /// the window closes.
        #[tokio::test]
        async fn a_signature_not_saved_keeps_the_window_and_signs_again() {
            let (mut state, daemon, cache) = page("save-fails", Vec::new());
            let key = fp(KEY);
            let unsigned = state.tx.psbt.clone();
            let _ = state.update(daemon.clone(), &cache, sign_with(key));
            let _ = state.update(
                daemon.clone(),
                &cache,
                Message::Signed(key, Ok(signed_by(unsigned.clone(), key))),
            );
            // Not counted before the vault saved it.
            assert!(!state.tx.signers().contains(&key));
            // The device's last word is over, the save not yet: the window
            // stays, and cannot be closed.
            let ended = state.update(
                daemon.clone(),
                &cache,
                Message::View(view::Message::Device(view::DeviceMessage::Ended)),
            );
            assert!(yields(ended).await.is_empty());
            let _ = state.update(
                daemon.clone(),
                &cache,
                Message::View(view::Message::Spend(view::SpendTxMessage::Cancel)),
            );
            assert!(matches!(state.modal, Some(PsbtModal::Sign(_))));
            // The daemon's update-spend failed.
            let _ = state.update(
                daemon.clone(),
                &cache,
                Message::Updated(Err(Error::Unexpected("disk full".into()))),
            );
            let Some(PsbtModal::Sign(modal)) = &state.modal else {
                panic!("the window closed");
            };
            assert!(matches!(
                &modal.error,
                Some(Error::Message(m)) if *m == crate::t!("psbt-signature-not-saved")
            ));
            assert!(!modal.signed.contains(&key));
            assert!(!state.tx.signers().contains(&key));
            assert_eq!(state.tx.psbt, unsigned);

            // The same key signs again: taken, saved, counted, and the
            // window closes after the device's last word.
            let _ = state.update(
                daemon.clone(),
                &cache,
                Message::Signed(key, Ok(signed_by(unsigned.clone(), key))),
            );
            let Some(PsbtModal::Sign(modal)) = &state.modal else {
                panic!("the window closed");
            };
            assert!(modal.error.is_none());
            let _ = state.update(daemon.clone(), &cache, Message::Updated(Ok(())));
            assert!(state.tx.signers().contains(&key));
            let ended = state.update(
                daemon.clone(),
                &cache,
                Message::View(view::Message::Device(view::DeviceMessage::Ended)),
            );
            let out = yields(ended).await;
            assert!(matches!(
                out.as_slice(),
                [Message::View(view::Message::Spend(
                    view::SpendTxMessage::Cancel
                ))]
            ));
            for message in out {
                let _ = state.update(daemon.clone(), &cache, message);
            }
            assert!(state.modal.is_none());
        }

        /// The key kept on this computer shows "Signed" a moment and closes
        /// the window, as a device does. A signature that did not work keeps
        /// it open with the reason.
        #[tokio::test]
        async fn the_key_on_this_computer_closes_the_window_too() {
            let (mut state, daemon, cache) =
                page("hot-key", vec![(None, Ok(serde_json::json!({})))]);
            let key = fp(KEY);
            let mut signer = crate::signer::Signer::generate(Network::Testnet).unwrap();
            signer.fingerprint = key;
            let desc = LianaDescriptor::from_str(DESC).unwrap();
            state.wallet = Arc::new(Wallet::new(desc).with_signer(signer));
            let unsigned = state.tx.psbt.clone();
            let sign = Message::View(view::Message::Spend(view::SpendTxMessage::Sign));
            let _ = state.update(daemon.clone(), &cache, sign);

            // It gave the transaction back unsigned.
            let failed = Message::Signed(key, Ok(unsigned.clone()));
            let after = yields(state.update(daemon.clone(), &cache, failed)).await;
            assert!(after.is_empty());
            let Some(PsbtModal::Sign(modal)) = &state.modal else {
                panic!("the window closed");
            };
            assert!(modal.error.is_some());

            // Signed and saved: "Signed" shows, then the window closes.
            let signed = Message::Signed(key, Ok(signed_by(unsigned, key)));
            let mut messages = yields(state.update(daemon.clone(), &cache, signed)).await;
            let last = messages.pop();
            assert!(matches!(messages.as_slice(), [Message::Updated(Ok(()))]));
            let _ = state.update(daemon.clone(), &cache, messages.remove(0));
            assert!(state.tx.signers().contains(&key));
            assert!(matches!(state.modal, Some(PsbtModal::Sign(_))));
            let Some(Message::View(view::Message::Device(view::DeviceMessage::Ended))) = &last
            else {
                panic!("the window never closes");
            };
            let closes = yields(state.update(daemon.clone(), &cache, last.unwrap())).await;
            assert_eq!(closes.len(), 1);
            for message in closes {
                let _ = state.update(daemon.clone(), &cache, message);
            }
            assert!(state.modal.is_none());
        }
    }

    /// The Sent page a draft ends on (decided 2026-12-30).
    mod sent {
        use super::*;
        use crate::{
            app::{state::State, talia_sent::Kind},
            daemon::DaemonError,
        };
        use liana::miniscript::bitcoin::secp256k1;

        type Answers = Vec<(
            Option<serde_json::Value>,
            Result<serde_json::Value, DaemonError>,
        )>;
        type Engine = Arc<dyn crate::daemon::Daemon + Sync + Send>;

        fn draft() -> SpendTx {
            let desc = LianaDescriptor::from_str(DESC).unwrap();
            let secp = secp256k1::Secp256k1::verification_only();
            let psbt = Psbt::from_str(PSBT).unwrap();
            let mut tx = SpendTx::new(None, psbt, Vec::new(), &desc, &secp, Network::Testnet);
            tx.status = SpendStatus::Broadcastable;
            tx
        }

        fn wallet() -> Arc<Wallet> {
            Arc::new(Wallet::new(LianaDescriptor::from_str(DESC).unwrap()))
        }

        fn engine(answers: Answers) -> Engine {
            Arc::new(Lianad::new(Daemon::new(answers).run()))
        }

        fn page() -> (PsbtState, Cache) {
            let cache = Cache {
                network: Network::Testnet,
                ..Cache::default()
            };
            (PsbtState::new(wallet(), draft(), true), cache)
        }

        fn spend(message: view::SpendTxMessage) -> Message {
            Message::View(view::Message::Spend(message))
        }

        fn txid() -> Txid {
            draft().psbt.unsigned_tx.compute_txid()
        }

        fn sends(answer: Result<serde_json::Value, DaemonError>) -> Answers {
            vec![(
                Some(json!({"method": "broadcastspend", "params": [txid().to_string()]})),
                answer,
            )]
        }

        fn refused() -> DaemonError {
            DaemonError::Unexpected("refused".into())
        }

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

        fn asked(state: &PsbtState) -> &BroadcastModal {
            match &state.modal {
                Some(PsbtModal::Broadcast(modal)) => modal,
                _ => panic!("no question before sending"),
            }
        }

        /// Send, then the network's answer: the page takes the draft's
        /// place, and a second press meanwhile sends nothing again.
        #[tokio::test]
        async fn a_sent_draft_ends_on_its_page() {
            let (mut state, cache) = page();
            let daemon = engine(sends(Ok(json!({}))));
            let ready = Message::BroadcastModal(Ok(Replaces::default()));
            let _ = state.update(daemon.clone(), &cache, ready);
            assert!(asked(&state).error.is_none());
            let confirm = || spend(view::SpendTxMessage::Confirm);
            let first = state.update(daemon.clone(), &cache, confirm());
            let second = state.update(daemon.clone(), &cache, confirm());
            assert!(yields(second).await.is_empty());
            let mut answers = yields(first).await;
            assert_eq!(answers.len(), 1);
            assert!(state.sent.is_none());
            let _ = state.update(daemon, &cache, answers.remove(0));
            let sent = state.sent.as_ref().expect("its page");
            // The draft pays its own vault only.
            assert_eq!(sent.kind, Kind::Refreshed);
            assert_eq!(sent.txid, txid());
            assert_eq!(state.tx.status, SpendStatus::Broadcast);
            assert!(state.modal.is_none());
            assert!(state.sent_view(&Menu::PSBTs, &cache).is_some());
        }

        /// A refusal stays in the window, and Send can be pressed again.
        #[tokio::test]
        async fn a_refusal_is_said_in_the_window() {
            let (mut state, cache) = page();
            let daemon = engine(
                sends(Err(refused()))
                    .into_iter()
                    .chain(sends(Ok(json!({}))))
                    .collect(),
            );
            let ready = Message::BroadcastModal(Ok(Replaces::default()));
            let _ = state.update(daemon.clone(), &cache, ready);
            for sent in [false, true] {
                let confirm = spend(view::SpendTxMessage::Confirm);
                let task = state.update(daemon.clone(), &cache, confirm);
                assert!(asked(&state).error.is_none());
                for answer in yields(task).await {
                    let _ = state.update(daemon.clone(), &cache, answer);
                }
                assert_eq!(state.sent.is_some(), sent);
                if !sent {
                    assert!(asked(&state).error.is_some());
                    assert_eq!(state.tx.status, SpendStatus::Broadcastable);
                }
            }
        }

        /// The window closed before the answer: a success still opens the
        /// page, a failure is said on the draft.
        #[test]
        fn an_answer_counts_after_the_window_is_closed() {
            for ok in [true, false] {
                let (mut state, cache) = page();
                let daemon = engine(Vec::new());
                let ready = Message::BroadcastModal(Ok(Replaces::default()));
                let _ = state.update(daemon.clone(), &cache, ready);
                let close = spend(view::SpendTxMessage::Cancel);
                let _ = state.update(daemon.clone(), &cache, close);
                assert!(state.modal.is_none());
                let answer = if ok { Ok(()) } else { Err(refused().into()) };
                let answer = Message::Broadcast(txid(), Box::default(), answer);
                let _ = state.update(daemon, &cache, answer);
                assert_eq!(state.sent.is_some(), ok);
                assert_eq!(state.warning.is_some(), !ok);
            }
        }

        /// Another draft's late answer changes nothing here.
        #[test]
        fn another_drafts_answer_is_not_taken() {
            use liana::miniscript::bitcoin::hashes::Hash;
            let (mut state, cache) = page();
            let daemon = engine(Vec::new());
            for answer in [Ok(()), Err(refused().into())] {
                let answer = Message::Broadcast(Txid::all_zeros(), Box::default(), answer);
                let _ = state.update(daemon.clone(), &cache, answer);
            }
            assert!(state.sent.is_none());
            assert!(state.warning.is_none());
            assert_eq!(state.tx.status, SpendStatus::Broadcastable);
        }

        /// What the draft replaces cannot be read: it can still be sent, the
        /// window still warns, and the page says no more than is known.
        #[tokio::test]
        async fn sending_goes_on_when_the_replaced_one_cannot_be_read() {
            let (mut state, cache) = page();
            let spent_by = "86be47a5eca8e6b626233ff0260bfbdd8b38bdb67fdedea9d7e57eac1cd35e05";
            let coin = json!({
                "amount": 100_000,
                "outpoint": "fa5bf9974ae9ab08b64da24f17e80a5689540a7e73335faea05bbc563bfe31cd:1",
                "address": "tb1qw508d6qejxtdg4y5r3zarvary0c5xw7kxpjzsx",
                "block_height": 1,
                "derivation_index": 0,
                "is_immature": false,
                "is_change": false,
                "is_from_self": false,
                "spend_info": { "txid": spent_by, "height": null },
            });
            let daemon = engine(vec![
                (None, Ok(json!({ "coins": [coin] }))),
                (None, Err(refused())),
            ]);
            let task = state.update(
                daemon.clone(),
                &cache,
                spend(view::SpendTxMessage::Broadcast),
            );
            for ready in yields(task).await {
                let _ = state.update(daemon.clone(), &cache, ready);
            }
            let replaces = asked(&state).replaces.clone();
            assert_eq!(replaces.txids, HashSet::from([spent_by.parse().unwrap()]));
            assert!(replaces.transactions.is_empty());
            let answer = Message::Broadcast(txid(), Box::new(replaces), Ok(()));
            let _ = state.update(daemon, &cache, answer);
            assert_eq!(state.sent.as_ref().unwrap().kind, Kind::Payment);
        }

        /// Drafts loads its list again while the page shows: the page stays,
        /// until another menu row is opened.
        #[test]
        fn drafts_loading_again_keeps_the_page() {
            let cache = Cache::default();
            let daemon = engine(Vec::new());
            let mut panel = PsbtsPanel::new(wallet());
            assert_eq!(panel.page_key(), 0);
            panel.preselect(draft());
            assert_eq!(panel.page_key(), 1);
            let answer = Message::Broadcast(txid(), Box::default(), Ok(()));
            let _ = panel.update(daemon.clone(), &cache, answer);
            assert_eq!(panel.page_key(), 2);
            let _ = panel.update(daemon, &cache, Message::SpendTxs(Ok(vec![draft()])));
            assert_eq!(panel.page_key(), 2);
            panel.interrupt();
            assert_eq!(panel.page_key(), 0);
        }
    }

    /// Talia: the Coldcard end to end in the signing window (decided
    /// 2026-12-01), on the test bench of `hw::fake`: the window as the app
    /// runs it, its tasks on their own, the poll every 2 seconds, a client
    /// who presses ENTER when the test says so.
    mod coldcard {
        use super::*;
        use crate::hw::fake::{Bench, Harness, Mode, Window};
        use liana_ui::component::device::{Link, Model};
        use std::time::Duration;

        /// The cable, as the client answered for the key.
        const USB: Option<Link> = Some(Link::Usb);

        const COLDCARD: &str = "f714c228";
        /// The vault's saved name, as Liana named it: what a device
        /// registers it under, the name Liana asks every device for it by
        /// (decided 2026-12-20).
        const SAVED: &str = "Liana-vtyjf875";
        /// The client's name for it, what a Coldcard that registered it
        /// under Talia 16.5 or 16.6 holds it under.
        const CLIENT: &str = "Testvault 1510";

        fn fp(hex: &str) -> Fingerprint {
            Fingerprint::from_str(hex).unwrap()
        }

        /// The descriptor as a Coldcard writes it back: hardened steps with
        /// an "h", no checksum.
        fn as_coldcard_writes_it() -> String {
            DESC.split('#').next().unwrap().replace('\'', "h")
        }

        /// The draft's page with its signing window, as the app runs it.
        pub struct Draft {
            pub state: PsbtState,
            daemon: Arc<dyn crate::daemon::Daemon + Sync + Send>,
            cache: Cache,
        }

        impl Window for Draft {
            fn devices(&self) -> Option<&HardwareWallets> {
                self.modal().map(|modal| &modal.hws)
            }
            fn update(&mut self, message: Message) -> Task<Message> {
                self.state.update(self.daemon.clone(), &self.cache, message)
            }
        }

        impl Draft {
            fn modal(&self) -> Option<&SignModal> {
                match &self.state.modal {
                    Some(PsbtModal::Sign(modal)) => Some(modal),
                    _ => None,
                }
            }
            fn signed_by(&self, key: &str) -> bool {
                let key = fp(key);
                self.state.tx.psbt.inputs.iter().all(|input| {
                    input.partial_sigs.keys().any(|pk| {
                        input
                            .bip32_derivation
                            .get(&pk.inner)
                            .is_some_and(|(f, _)| *f == key)
                    })
                })
            }
            fn closed(&self) -> bool {
                self.state.modal.is_none()
            }
            /// What the window says went wrong, in the client's words.
            fn said(&self) -> Option<String> {
                match &self.modal()?.error {
                    Some(Error::HardwareWallet(e)) => Some(crate::hw::error_message(e)),
                    Some(Error::Message(m)) => Some(m.clone()),
                    Some(other) => Some(other.to_string()),
                    None => None,
                }
            }
        }

        /// A vault like RK's "Testvault 1510": its key on `device`, and the
        /// name Talia kept for the Coldcard, if any, in a real settings file.
        fn vault(
            tag: &str,
            device: Model,
            kept: Option<&str>,
            link: Option<Link>,
        ) -> (Arc<Wallet>, LianaDirectory, std::path::PathBuf) {
            let root =
                std::env::temp_dir().join(format!("talia-coldcard-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            let datadir = LianaDirectory::new(root.clone());
            let mut wallet = Wallet::new(LianaDescriptor::from_str(DESC).unwrap())
                .with_name(SAVED.to_string())
                .with_alias(Some(CLIENT.to_string()))
                .with_key_devices(HashMap::from([(fp(COLDCARD), device)]));
            wallet
                .keys_aliases
                .insert(fp(COLDCARD), "My key".to_string());
            let names = kept
                .map(|name| {
                    vec![crate::app::settings::DeviceName {
                        kind: "coldcard".to_string(),
                        fingerprint: fp(COLDCARD),
                        name: name.to_string(),
                    }]
                })
                .unwrap_or_default();
            wallet.device_names = names.clone();
            let links: Vec<crate::app::settings::KeyLink> = link
                .map(|link| {
                    vec![crate::app::settings::KeyLink {
                        fingerprint: fp(COLDCARD),
                        link: link.id().to_string(),
                    }]
                })
                .unwrap_or_default();
            wallet.key_links = link
                .map(|link| HashMap::from([(fp(COLDCARD), link)]))
                .unwrap_or_default();
            let network_dir = datadir.network_directory(Network::Testnet4);
            std::fs::create_dir_all(network_dir.path()).unwrap();
            std::fs::write(
                network_dir
                    .path()
                    .join(crate::app::settings::SETTINGS_FILE_NAME),
                json!({ "wallets": [{
                    "name": SAVED,
                    "alias": CLIENT,
                    "descriptor_checksum": wallet.descriptor_checksum,
                    "pinned_at": null,
                    "keys": [{
                        "name": "My key",
                        "master_fingerprint": COLDCARD,
                        "provider_key": null,
                        "device": crate::app::settings::KeyDevice::of(device),
                    }],
                    "hardware_wallets": [],
                    "remote_backend_auth": null,
                    "start_internal_bitcoind": null,
                    "device_names": names,
                    "key_links": links,
                }]})
                .to_string(),
            )
            .unwrap();
            (Arc::new(wallet), datadir, root)
        }

        /// The names the settings file keeps for the Coldcard.
        fn kept_names(datadir: &LianaDirectory, wallet: &Wallet) -> Vec<String> {
            let network_dir = datadir.network_directory(Network::Testnet4);
            crate::app::settings::WalletSettings::from_file(&network_dir, |w| {
                w.descriptor_checksum == wallet.descriptor_checksum
            })
            .unwrap()
            .unwrap()
            .device_names
            .into_iter()
            .map(|kept| kept.name)
            .collect()
        }

        /// The draft, unsigned, its page open; nothing plugged in yet.
        fn draft(
            wallet: Arc<Wallet>,
            datadir: LianaDirectory,
            plugged: Vec<Arc<Bench>>,
        ) -> Harness<Draft> {
            use liana::miniscript::bitcoin::secp256k1;
            let desc = LianaDescriptor::from_str(DESC).unwrap();
            let mut psbt = Psbt::from_str(PSBT).unwrap();
            for input in &mut psbt.inputs {
                input.partial_sigs.clear();
            }
            let secp = secp256k1::Secp256k1::verification_only();
            let tx = SpendTx::new(None, psbt, Vec::new(), &desc, &secp, Network::Testnet4);
            // Every answer the daemon gives when a signature is saved.
            let answers = (0..40).map(|_| (None, Ok(json!({})))).collect();
            let daemon: Arc<dyn crate::daemon::Daemon + Sync + Send> =
                Arc::new(Lianad::new(Daemon::new(answers).run()));
            let cache = Cache {
                datadir_path: datadir,
                network: Network::Testnet4,
                ..Cache::default()
            };
            Harness::new(
                Draft {
                    state: PsbtState::new(wallet, tx, true),
                    daemon,
                    cache,
                },
                plugged,
            )
        }

        /// "Sign" on the key's row of the draft's page.
        fn sign(h: &mut Harness<Draft>, key: &str) {
            h.send(Message::View(view::Message::Spend(
                view::SpendTxMessage::SignWith(fp(key)),
            )));
        }

        /// (a) The Coldcard holds the vault under the name Talia kept: Sign
        /// gives the signature, and the window closes.
        #[tokio::test(start_paused = true)]
        async fn a_coldcard_holding_the_vault_signs() {
            let (wallet, datadir, root) = vault("a", Model::ColdcardQ, Some(CLIENT), USB);
            let coldcard = Bench::coldcard(COLDCARD).holding(CLIENT, &as_coldcard_writes_it());
            let mut h = draft(wallet, datadir, vec![coldcard.clone()]);
            sign(&mut h, COLDCARD);
            assert!(
                h.run_until(Duration::from_secs(20), |d| d.signed_by(COLDCARD)
                    && d.closed())
                    .await,
                "{}",
                h.report()
            );
            assert_eq!(coldcard.asked(), [CLIENT]);
            assert!(coldcard.enrolled().is_empty());
            let _ = std::fs::remove_dir_all(root);
        }

        /// (b) It holds it under Liana's name and Talia kept none: it is
        /// asked by that name and signs.
        #[tokio::test(start_paused = true)]
        async fn a_coldcard_holding_it_under_the_old_name_signs() {
            let (wallet, datadir, root) = vault("b", Model::ColdcardQ, None, USB);
            let coldcard = Bench::coldcard(COLDCARD).holding(SAVED, &as_coldcard_writes_it());
            let mut h = draft(wallet, datadir, vec![coldcard.clone()]);
            sign(&mut h, COLDCARD);
            assert!(
                h.run_until(Duration::from_secs(20), |d| d.signed_by(COLDCARD)
                    && d.closed())
                    .await,
                "{}",
                h.report()
            );
            assert_eq!(coldcard.asked(), [SAVED]);
            assert!(coldcard.enrolled().is_empty());
            let _ = std::fs::remove_dir_all(root);
        }

        /// (b) And when Talia kept another name for it: the Coldcard's own
        /// list wins. Registering it again would be refused on the device
        /// as a duplicate, and nothing would ever sign.
        #[tokio::test(start_paused = true)]
        async fn the_name_the_coldcard_holds_wins_over_the_one_kept() {
            let (wallet, datadir, root) = vault("b2", Model::ColdcardQ, Some(CLIENT), USB);
            let coldcard = Bench::coldcard(COLDCARD).holding(SAVED, &as_coldcard_writes_it());
            let mut h = draft(wallet, datadir, vec![coldcard.clone()]);
            sign(&mut h, COLDCARD);
            assert!(
                h.run_until(Duration::from_secs(20), |d| d.signed_by(COLDCARD)
                    && d.closed())
                    .await,
                "{}",
                h.report()
            );
            assert_eq!(coldcard.asked(), [SAVED]);
            assert!(coldcard.enrolled().is_empty());
            let _ = std::fs::remove_dir_all(root);
        }

        /// (c) A Coldcard without the vault: "not found", the vault sent
        /// under its saved name, asked again while the client has not
        /// confirmed it, then ENTER, then the signature. With the name kept
        /// before (RK's settings) and without.
        async fn registers_then_signs(tag: &str, kept: Option<&str>) {
            let (wallet, datadir, root) = vault(tag, Model::ColdcardQ, kept, USB);
            let coldcard = Bench::coldcard(COLDCARD);
            let mut h = draft(wallet.clone(), datadir.clone(), vec![coldcard.clone()]);
            sign(&mut h, COLDCARD);
            // Sent the vault; its question is on its screen.
            assert!(
                h.run_until(Duration::from_secs(20), |_| coldcard.question_open())
                    .await,
                "{}",
                h.report()
            );
            assert_eq!(coldcard.enrolled(), [SAVED]);
            // The window shows the registration step meanwhile and asks
            // again; the client takes 10 seconds.
            h.run_for(Duration::from_secs(10)).await;
            let modal = h.window.modal().expect("the window stays open");
            assert!(modal.confirming.is_some(), "{}", h.report());
            assert_eq!(modal.devices().registering, Some(fp(COLDCARD)));
            assert_eq!(h.window.said(), None);
            let asked_meanwhile = coldcard.asked().len();
            assert!(asked_meanwhile >= 3, "asked {} times", asked_meanwhile);
            assert!(coldcard.press_enter());
            assert!(
                h.run_until(Duration::from_secs(20), |d| d.signed_by(COLDCARD)
                    && d.closed())
                    .await,
                "{}",
                h.report()
            );
            // Asked with the saved name from the registration on, and that
            // name kept in the settings file.
            let asked = coldcard.asked();
            assert_eq!(asked.last().map(String::as_str), Some(SAVED));
            assert_eq!(coldcard.enrolled(), [SAVED]);
            assert_eq!(kept_names(&datadir, &wallet), [SAVED]);
            assert_eq!(coldcard.signed(), 1);
            let _ = std::fs::remove_dir_all(root);
        }

        #[tokio::test(start_paused = true)]
        async fn a_coldcard_without_the_vault_registers_it_then_signs() {
            registers_then_signs("c1", None).await;
        }

        #[tokio::test(start_paused = true)]
        async fn a_coldcard_without_the_vault_under_a_kept_name_registers_then_signs() {
            registers_then_signs("c2", Some(CLIENT)).await;
        }

        /// (d) The client never confirms: after two minutes a plain reason,
        /// nothing asked any more, and the window closes.
        #[tokio::test(start_paused = true)]
        async fn a_vault_never_confirmed_ends_in_a_reason() {
            let (wallet, datadir, root) = vault("d", Model::ColdcardQ, Some(CLIENT), USB);
            let coldcard = Bench::coldcard(COLDCARD);
            let mut h = draft(wallet, datadir, vec![coldcard.clone()]);
            sign(&mut h, COLDCARD);
            assert!(
                h.run_until(Duration::from_secs(130), |d| d.said().is_some())
                    .await,
                "{}",
                h.report()
            );
            assert_eq!(
                h.window.said().as_deref(),
                Some(crate::t!("hw-error-vault-not-confirmed").as_str())
            );
            let asked = coldcard.asked().len();
            h.run_for(Duration::from_secs(30)).await;
            assert_eq!(coldcard.asked().len(), asked, "asked again: {}", h.report());
            assert!(!h.window.modal().unwrap().on_the_device());
            h.send(Message::View(view::Message::Spend(
                view::SpendTxMessage::Cancel,
            )));
            assert!(h.window.closed());
            let _ = std::fs::remove_dir_all(root);
        }

        /// (d) The client presses CANCEL on the device: said at once.
        #[tokio::test(start_paused = true)]
        async fn a_vault_refused_on_the_device_is_said_at_once() {
            let (wallet, datadir, root) = vault("d2", Model::ColdcardQ, None, USB);
            let coldcard = Bench::coldcard(COLDCARD);
            let mut h = draft(wallet, datadir, vec![coldcard.clone()]);
            sign(&mut h, COLDCARD);
            assert!(
                h.run_until(Duration::from_secs(20), |_| coldcard.question_open())
                    .await
            );
            h.run_for(Duration::from_secs(5)).await;
            coldcard.press_cancel();
            assert!(
                h.run_until(Duration::from_secs(10), |d| d.said().is_some())
                    .await,
                "{}",
                h.report()
            );
            assert_eq!(
                h.window.said().as_deref(),
                Some(crate::t!("hw-error-vault-not-saved").as_str())
            );
            let _ = std::fs::remove_dir_all(root);
        }

        /// (e) A Coldcard on another network refuses the vault: the network
        /// is named, and it is not asked again by itself.
        #[tokio::test(start_paused = true)]
        async fn a_coldcard_on_another_network_says_so_once() {
            let (wallet, datadir, root) = vault("e", Model::ColdcardQ, None, USB);
            let coldcard = Bench::coldcard(COLDCARD);
            coldcard.set_mode(Mode::WrongChain);
            let mut h = draft(wallet, datadir, vec![coldcard.clone()]);
            sign(&mut h, COLDCARD);
            assert!(
                h.run_until(Duration::from_secs(20), |d| d.said().is_some())
                    .await,
                "{}",
                h.report()
            );
            assert_eq!(
                h.window.said().as_deref(),
                Some(crate::t!("hw-error-wrong-network").as_str())
            );
            let asked = coldcard.asked().len();
            h.run_for(Duration::from_secs(30)).await;
            assert_eq!(coldcard.asked().len(), asked);
            assert!(h.window.modal().unwrap().confirming.is_none());
            let _ = std::fs::remove_dir_all(root);
        }

        /// (f) After an error, a click on the key asks the device at once,
        /// without waiting for the poll.
        #[tokio::test(start_paused = true)]
        async fn a_click_after_an_error_signs_at_once() {
            let (wallet, datadir, root) = vault("f", Model::ColdcardQ, Some(CLIENT), USB);
            let coldcard = Bench::coldcard(COLDCARD).holding(CLIENT, &as_coldcard_writes_it());
            coldcard.set_mode(Mode::Refusing);
            let mut h = draft(wallet, datadir, vec![coldcard.clone()]);
            sign(&mut h, COLDCARD);
            // Refused on the device: its last word, then back to the keys.
            assert!(
                h.run_until(Duration::from_secs(20), |d| d
                    .modal()
                    .is_some_and(|m| m.ended.is_some()))
                    .await
            );
            assert!(
                h.run_until(Duration::from_secs(20), |d| d
                    .modal()
                    .is_some_and(|m| m.ended.is_none() && m.signing.is_empty()))
                    .await
            );
            coldcard.set_mode(Mode::Normal);
            h.send(Message::View(view::Message::Device(
                view::DeviceMessage::Key(fp(COLDCARD)),
            )));
            assert!(
                h.window.modal().unwrap().signing.contains(&fp(COLDCARD)),
                "not asked at once: {}",
                h.report()
            );
            assert!(
                h.run_until(Duration::from_secs(20), |d| d.signed_by(COLDCARD)
                    && d.closed())
                    .await,
                "{}",
                h.report()
            );
            let _ = std::fs::remove_dir_all(root);
        }

        /// (g) "This key is on a Coldcard" and "Rename this key?" while it
        /// signs: the signature is made, and the window closes only once
        /// both are answered.
        #[tokio::test(start_paused = true)]
        async fn the_questions_about_the_key_do_not_hold_the_signature() {
            let (wallet, datadir, root) = vault("g", Model::LedgerNanoX, None, None);
            let coldcard = Bench::coldcard(COLDCARD).holding(SAVED, &as_coldcard_writes_it());
            let mut h = draft(wallet, datadir, vec![coldcard.clone()]);
            sign(&mut h, COLDCARD);
            assert!(
                h.run_until(Duration::from_secs(20), |d| d.signed_by(COLDCARD))
                    .await,
                "{}",
                h.report()
            );
            h.run_for(Duration::from_secs(5)).await;
            let modal = h.window.modal().expect("open while the question is");
            assert!(modal.replace.is_some());
            h.send(Message::View(view::Message::Device(
                view::DeviceMessage::ReplaceDevice,
            )));
            h.run_for(Duration::from_secs(2)).await;
            let modal = h.window.modal().expect("open while the name is asked");
            assert!(modal.rename.is_some());
            h.send(Message::View(view::Message::Device(
                view::DeviceMessage::KeepName,
            )));
            assert!(
                h.run_until(Duration::from_secs(5), |d| d.closed()).await,
                "{}",
                h.report()
            );
            assert_eq!(coldcard.signed(), 1);
            let _ = std::fs::remove_dir_all(root);
        }

        /// (h) A device that says it does not hold the vault (a Ledger)
        /// registers it first, then signs.
        #[tokio::test(start_paused = true)]
        async fn a_ledger_without_the_vault_registers_then_signs() {
            let (wallet, datadir, root) = vault("h", Model::LedgerNanoX, None, None);
            let ledger = Bench::ledger(COLDCARD);
            let mut h = draft(wallet, datadir, vec![ledger.clone()]);
            sign(&mut h, COLDCARD);
            assert!(
                h.run_until(Duration::from_secs(20), |d| d.signed_by(COLDCARD)
                    && d.closed())
                    .await,
                "{}",
                h.report()
            );
            assert_eq!(ledger.enrolled(), [SAVED]);
            assert_eq!(ledger.signed(), 1);
            let _ = std::fs::remove_dir_all(root);
        }

        /// (h) A Ledger that refuses the registration Talia kept for the
        /// vault (made for another name or form of it) registers it again,
        /// once, then signs. It answered "could not finish" every time, and
        /// the window never offered to register it again.
        #[tokio::test(start_paused = true)]
        async fn a_ledger_refusing_its_registration_registers_again_then_signs() {
            let (wallet, datadir, root) = vault("h2", Model::LedgerNanoX, None, None);
            let mut wallet = wallet.as_ref().clone();
            wallet
                .hardware_wallets
                .push(crate::hw::HardwareWalletConfig {
                    kind: "ledger".to_string(),
                    token: hex::encode([9u8; 32]),
                    fingerprint: fp(COLDCARD),
                });
            let ledger = Bench::ledger(COLDCARD);
            let mut h = draft(Arc::new(wallet), datadir, vec![ledger.clone()]);
            sign(&mut h, COLDCARD);
            assert!(
                h.run_until(Duration::from_secs(20), |d| d.signed_by(COLDCARD)
                    && d.closed())
                    .await,
                "{}",
                h.report()
            );
            assert_eq!(ledger.enrolled(), [SAVED]);
            assert_eq!(ledger.signed(), 1);
            let _ = std::fs::remove_dir_all(root);
        }

        /// (i) The poll lists the same device every 2 seconds while the
        /// transaction waits on it: it is never sent a second time.
        #[tokio::test(start_paused = true)]
        async fn one_signature_at_a_time() {
            let (wallet, datadir, root) = vault("i", Model::ColdcardQ, Some(CLIENT), USB);
            let coldcard = Bench::coldcard(COLDCARD).holding(CLIENT, &as_coldcard_writes_it());
            coldcard.set_mode(Mode::Hanging);
            let mut h = draft(wallet, datadir, vec![coldcard.clone()]);
            sign(&mut h, COLDCARD);
            h.run_for(Duration::from_secs(60)).await;
            assert_eq!(coldcard.asked().len(), 1, "{}", h.report());
            assert_eq!(coldcard.most_in_flight(), 1);
            assert!(h.window.modal().unwrap().on_the_device());
            // Its window stays while the transaction is on the device.
            h.send(Message::View(view::Message::Spend(
                view::SpendTxMessage::Cancel,
            )));
            assert!(!h.window.closed());
            let _ = std::fs::remove_dir_all(root);
        }

        /// Talia: a device that has not answered for minutes, frozen and
        /// still listed, lets its window be closed anyway (decided
        /// 2026-12-01): there was no way out but quitting the app.
        #[tokio::test(start_paused = true)]
        async fn a_device_silent_for_minutes_lets_the_window_close() {
            let (wallet, datadir, root) = vault("silent", Model::ColdcardQ, Some(CLIENT), USB);
            let coldcard = Bench::coldcard(COLDCARD).holding(CLIENT, &as_coldcard_writes_it());
            coldcard.set_mode(Mode::Hanging);
            let mut h = draft(wallet, datadir, vec![coldcard.clone()]);
            sign(&mut h, COLDCARD);
            let cancel = || Message::View(view::Message::Spend(view::SpendTxMessage::Cancel));
            h.run_for(Duration::from_secs(60)).await;
            assert!(!h.window.modal().unwrap().silent());
            h.send(cancel());
            assert!(!h.window.closed());
            h.run_for(SILENT_AFTER).await;
            assert!(h.window.modal().unwrap().silent(), "{}", h.report());
            assert_eq!(coldcard.asked().len(), 1);
            h.send(cancel());
            assert!(h.window.closed());
            let _ = std::fs::remove_dir_all(root);
        }

        /// The settings file as the app reads it when it opens the vault.
        fn reloaded(datadir: &LianaDirectory, wallet: &Wallet) -> Arc<Wallet> {
            let network_dir = datadir.network_directory(Network::Testnet4);
            let settings = crate::app::settings::WalletSettings::from_file(&network_dir, |w| {
                w.descriptor_checksum == wallet.descriptor_checksum
            })
            .unwrap()
            .unwrap();
            Arc::new(
                Wallet::new(LianaDescriptor::from_str(DESC).unwrap())
                    .load_from_settings(settings)
                    .unwrap(),
            )
        }

        fn link_of(h: &Harness<Draft>) -> Option<Link> {
            h.window.modal()?.devices().link(fp(COLDCARD))
        }

        /// Talia: a Coldcard Q asks "How do you want to sign?" before it is
        /// asked anything, even plugged in and ready (decided 2026-12-01).
        /// The cable answered: it signs at once, and the answer is kept, so
        /// the next signature does not ask.
        #[tokio::test(start_paused = true)]
        async fn a_coldcard_q_asks_how_it_signs_once() {
            let (wallet, datadir, root) = vault("m", Model::ColdcardQ, Some(CLIENT), None);
            let coldcard = Bench::coldcard(COLDCARD).holding(CLIENT, &as_coldcard_writes_it());
            let mut h = draft(wallet.clone(), datadir.clone(), vec![coldcard.clone()]);
            sign(&mut h, COLDCARD);
            h.run_for(Duration::from_secs(10)).await;
            assert!(coldcard.asked().is_empty(), "asked before the answer");
            assert_eq!(link_of(&h), None);
            assert!(!h.window.closed());
            h.send(Message::View(view::Message::Device(
                view::DeviceMessage::Link(Link::Usb),
            )));
            assert!(
                h.window.modal().unwrap().signing.contains(&fp(COLDCARD)),
                "the cable answered, it is asked at once: {}",
                h.report()
            );
            assert!(
                h.run_until(Duration::from_secs(20), |d| d.signed_by(COLDCARD)
                    && d.closed())
                    .await,
                "{}",
                h.report()
            );
            // Kept: the vault as the app reads it next time signs by cable.
            let again = reloaded(&datadir, &wallet);
            assert_eq!(again.key_links.get(&fp(COLDCARD)), Some(&Link::Usb));
            let mut h = draft(again, datadir, vec![coldcard.clone()]);
            sign(&mut h, COLDCARD);
            assert!(
                h.run_until(Duration::from_secs(20), |d| d.signed_by(COLDCARD)
                    && d.closed())
                    .await,
                "{}",
                h.report()
            );
            assert_eq!(coldcard.signed(), 2);
            let _ = std::fs::remove_dir_all(root);
        }

        /// The camera reads what the Coldcard Q shows: no camera is opened
        /// here, its frames are handed to the window as the camera would.
        fn camera_reads(h: &mut Harness<Draft>, codes: Vec<String>) {
            use crate::{talia_camera::Event, talia_krux::Message as Qr};
            let qr = |m| Message::View(view::Message::Krux(m));
            // "Scan the signed QR": the task asking for the camera is not run.
            let _ = h.window.update(qr(Qr::Scan));
            h.send(qr(Qr::Access(crate::talia_camera::Access::Granted)));
            h.send(qr(Qr::Camera(Event::Frame {
                preview: iced::widget::image::Handle::from_rgba(1, 1, vec![0; 4]),
                codes,
            })));
        }

        /// The transaction as the Coldcard Q shows it back, signed by it.
        fn signed_on_the_q(h: &Harness<Draft>) -> Psbt {
            let mut psbt = h.window.state.tx.psbt.clone();
            crate::hw::fake::add_signature(&mut psbt, fp(COLDCARD));
            psbt
        }

        /// Talia: a Coldcard Q by QR codes (decided 2026-12-01): the
        /// transaction shows as a moving code, the cable is never asked even
        /// with the Q plugged in, and the signed transaction the camera reads
        /// back, as a moving code or as one code of hex, is merged.
        #[tokio::test(start_paused = true)]
        async fn a_coldcard_q_signs_by_qr_codes() {
            for (tag, as_hex) in [("q-bbqr", false), ("q-hex", true)] {
                let (wallet, datadir, root) =
                    vault(tag, Model::ColdcardQ, Some(CLIENT), Some(Link::Qr));
                let coldcard = Bench::coldcard(COLDCARD).holding(CLIENT, &as_coldcard_writes_it());
                let mut h = draft(wallet, datadir, vec![coldcard.clone()]);
                sign(&mut h, COLDCARD);
                h.run_for(Duration::from_secs(6)).await;
                let modal = h.window.modal().unwrap();
                assert_eq!(modal.qr_stage, Some(view::signers::QrStage::Sign));
                assert!(modal.krux.is_some());
                assert!(coldcard.asked().is_empty(), "the cable was asked");
                let signed = signed_on_the_q(&h);
                let codes = if as_hex {
                    vec![hex::encode_upper(signed.serialize())]
                } else {
                    crate::talia_coldcard::psbt_frames(&signed).unwrap()
                };
                camera_reads(&mut h, codes);
                assert!(
                    h.run_until(Duration::from_secs(20), |d| d.signed_by(COLDCARD)
                        && d.closed())
                        .await,
                    "{tag}: {}",
                    h.report()
                );
                assert!(coldcard.asked().is_empty());
                let _ = std::fs::remove_dir_all(root);
            }
        }

        /// A code that is not this transaction signed by this key is refused,
        /// and the camera stays for another try.
        #[tokio::test(start_paused = true)]
        async fn another_code_is_not_taken_for_the_signature() {
            let (wallet, datadir, root) =
                vault("q-other", Model::ColdcardQ, Some(CLIENT), Some(Link::Qr));
            let mut h = draft(wallet, datadir, Vec::new());
            sign(&mut h, COLDCARD);
            h.run_for(Duration::from_secs(2)).await;
            // The transaction itself, unsigned, and the vault's own code.
            let unsigned = h.window.state.tx.psbt.clone();
            camera_reads(
                &mut h,
                crate::talia_coldcard::psbt_frames(&unsigned).unwrap(),
            );
            h.run_for(Duration::from_secs(2)).await;
            camera_reads(
                &mut h,
                vec![crate::talia_coldcard::vault_payload(CLIENT, DESC)],
            );
            h.run_for(Duration::from_secs(2)).await;
            assert!(!h.window.signed_by(COLDCARD));
            let modal = h.window.modal().expect("still open");
            assert!(modal.krux.as_ref().is_some_and(|krux| krux.scanning()));
            let _ = std::fs::remove_dir_all(root);
        }

        /// Talia: a Coldcard Q Talia never saw hold the vault is shown the
        /// vault first, under its saved name; "Saved" keeps that name and
        /// shows the transaction (decided 2026-12-01).
        #[tokio::test(start_paused = true)]
        async fn a_coldcard_q_by_qr_is_shown_the_vault_first() {
            let (wallet, datadir, root) = vault("q-vault", Model::ColdcardQ, None, Some(Link::Qr));
            let mut h = draft(wallet.clone(), datadir.clone(), Vec::new());
            sign(&mut h, COLDCARD);
            h.run_for(Duration::from_secs(2)).await;
            assert_eq!(
                h.window.modal().unwrap().qr_stage,
                Some(view::signers::QrStage::Vault {
                    name: SAVED.to_string()
                })
            );
            h.send(Message::View(view::Message::Device(
                view::DeviceMessage::VaultSaved,
            )));
            h.run_for(Duration::from_secs(2)).await;
            assert_eq!(
                h.window.modal().unwrap().qr_stage,
                Some(view::signers::QrStage::Sign)
            );
            // Talia: the name is kept once a signature proves the Q holds
            // the vault (decided 2026-12-01), not on "I saved it".
            assert!(kept_names(&datadir, &wallet).is_empty());
            // "Show the vault to the Coldcard" brings it back.
            h.send(Message::View(view::Message::Device(
                view::DeviceMessage::ShowVault,
            )));
            assert!(matches!(
                h.window.modal().unwrap().qr_stage,
                Some(view::signers::QrStage::Vault { .. })
            ));
            h.send(Message::View(view::Message::Device(
                view::DeviceMessage::VaultSaved,
            )));
            let signed = signed_on_the_q(&h);
            camera_reads(&mut h, crate::talia_coldcard::psbt_frames(&signed).unwrap());
            assert!(
                h.run_until(Duration::from_secs(20), |d| d.signed_by(COLDCARD)
                    && d.closed())
                    .await,
                "{}",
                h.report()
            );
            assert_eq!(kept_names(&datadir, &wallet), [SAVED]);
            let _ = std::fs::remove_dir_all(root);
        }

        /// Talia: a Coldcard Q is shown the vault under a name none of its
        /// vaults has (decided 2026-12-01): here another vault of this
        /// computer is on the same Q under this vault's saved name. The Q refused
        /// a second vault under it, and the QR route went no further.
        #[tokio::test(start_paused = true)]
        async fn a_coldcard_q_by_qr_is_shown_the_vault_under_a_name_it_does_not_hold() {
            let (wallet, datadir, root) = vault("q-unique", Model::ColdcardQ, None, Some(Link::Qr));
            let file = datadir
                .network_directory(Network::Testnet4)
                .path()
                .join(crate::app::settings::SETTINGS_FILE_NAME);
            let mut settings: serde_json::Value =
                serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
            settings["wallets"].as_array_mut().unwrap().push(json!({
                "name": "Liana-othervlt",
                "alias": CLIENT,
                "descriptor_checksum": "othervlt",
                "pinned_at": null,
                "keys": [],
                "hardware_wallets": [],
                "remote_backend_auth": null,
                "start_internal_bitcoind": null,
                "device_names": [{
                    "kind": "coldcard",
                    "fingerprint": COLDCARD,
                    "name": SAVED,
                }],
            }));
            std::fs::write(&file, settings.to_string()).unwrap();
            let mut h = draft(wallet, datadir, Vec::new());
            sign(&mut h, COLDCARD);
            h.run_for(Duration::from_secs(2)).await;
            assert_eq!(
                h.window.modal().unwrap().qr_stage,
                Some(view::signers::QrStage::Vault {
                    name: format!("{SAVED} 2")
                })
            );
            let _ = std::fs::remove_dir_all(root);
        }

        /// Talia: the device drawn shows the vault under the name the
        /// Coldcard holds it (decided 2026-12-01), Liana's here, not the
        /// client's name for it.
        #[tokio::test(start_paused = true)]
        async fn the_drawing_names_the_vault_as_the_coldcard_holds_it() {
            let (wallet, datadir, root) = vault("drawn", Model::ColdcardQ, None, USB);
            let coldcard = Bench::coldcard(COLDCARD).holding(SAVED, &as_coldcard_writes_it());
            coldcard.set_mode(Mode::Hanging);
            let mut h = draft(wallet, datadir, vec![coldcard.clone()]);
            sign(&mut h, COLDCARD);
            assert!(
                h.run_until(Duration::from_secs(20), |d| d
                    .modal()
                    .is_some_and(|modal| modal.on_the_device()))
                    .await,
                "{}",
                h.report()
            );
            let modal = h.window.modal().unwrap();
            assert_eq!(modal.devices().facts.name.as_deref(), Some(SAVED));
            let _ = std::fs::remove_dir_all(root);
        }

        /// From QR codes to the cable: the Q plugged in signs at once.
        #[tokio::test(start_paused = true)]
        async fn the_cable_instead_of_qr_codes_signs_at_once() {
            let (wallet, datadir, root) =
                vault("q-usb", Model::ColdcardQ, Some(CLIENT), Some(Link::Qr));
            let coldcard = Bench::coldcard(COLDCARD).holding(CLIENT, &as_coldcard_writes_it());
            let mut h = draft(wallet, datadir, vec![coldcard.clone()]);
            sign(&mut h, COLDCARD);
            h.run_for(Duration::from_secs(4)).await;
            assert!(coldcard.asked().is_empty());
            h.send(Message::View(view::Message::Device(
                view::DeviceMessage::Link(Link::Usb),
            )));
            assert!(h.window.modal().unwrap().krux.is_none());
            assert!(
                h.run_until(Duration::from_secs(20), |d| d.signed_by(COLDCARD)
                    && d.closed())
                    .await,
                "{}",
                h.report()
            );
            let _ = std::fs::remove_dir_all(root);
        }

        /// A key kept on "a Coldcard" before the two were told apart: the Q
        /// on its cable teaches its model, then it asks how it signs.
        #[tokio::test(start_paused = true)]
        async fn a_coldcard_of_unknown_model_learns_it_from_the_cable() {
            let (wallet, datadir, root) = vault("u", Model::Coldcard, Some(CLIENT), None);
            let coldcard = Bench::coldcard(COLDCARD).holding(CLIENT, &as_coldcard_writes_it());
            let mut h = draft(wallet, datadir, vec![coldcard.clone()]);
            sign(&mut h, COLDCARD);
            h.run_for(Duration::from_secs(6)).await;
            let modal = h.window.modal().unwrap();
            assert_eq!(modal.known.get(&fp(COLDCARD)), Some(&Model::ColdcardQ));
            assert_eq!(link_of(&h), None);
            assert!(coldcard.asked().is_empty());
            let _ = std::fs::remove_dir_all(root);
        }

        /// Talia: a Coldcard another program holds (decided 2026-12-01): its
        /// row says so, nothing is asked of it, and once the program lets go
        /// the next poll opens it and it signs.
        #[tokio::test(start_paused = true)]
        async fn a_coldcard_another_app_holds_signs_once_it_is_let_go() {
            let (wallet, datadir, root) = vault("in-use", Model::ColdcardQ, Some(CLIENT), USB);
            let coldcard =
                Bench::coldcard_on(COLDCARD, "in-use").holding(CLIENT, &as_coldcard_writes_it());
            assert!(coldcard.open_in_another_app());
            let mut h = draft(wallet, datadir, vec![coldcard.clone()]);
            sign(&mut h, COLDCARD);
            h.run_for(Duration::from_secs(6)).await;
            let modal = h.window.modal().unwrap();
            assert!(matches!(
                modal.hws.list.as_slice(),
                [HardwareWallet::Unsupported {
                    reason: crate::hw::UnsupportedReason::InUse,
                    ..
                }]
            ));
            // The key's step is that device's, held.
            let devices = modal.devices();
            let held = view::signers::starting(&devices, fp(COLDCARD)).expect("its step");
            assert_eq!(
                crate::view::device::state_of(held, crate::view::device::Phase::Idle),
                Some(liana_ui::component::device::State::InUse)
            );
            assert!(coldcard.asked().is_empty());
            coldcard.close_the_other_app();
            assert!(
                h.run_until(Duration::from_secs(10), |d| d.signed_by(COLDCARD)
                    && d.closed())
                    .await,
                "{}",
                h.report()
            );
            let _ = std::fs::remove_dir_all(root);
        }

        /// A poll keeps running while its list starts over: what it keeps
        /// is sent again, and our own handle never keeps a device closed.
        #[tokio::test(start_paused = true)]
        async fn a_new_list_gets_its_devices_again() {
            let (wallet, datadir, root) = vault("poll", Model::ColdcardQ, Some(CLIENT), USB);
            let coldcard = Bench::coldcard(COLDCARD).holding(CLIENT, &as_coldcard_writes_it());
            let mut hws = HardwareWallets::new(datadir, Network::Testnet4).with_wallet(wallet);
            let mut poll = crate::hw::fake::Poll::default();
            let plugged = vec![coldcard.clone()];
            let _ = hws.update(poll.tick(&hws, &plugged));
            assert_eq!(hws.list.len(), 1);
            let _ = hws.update(poll.tick(&hws, &plugged));
            assert_eq!(hws.list.len(), 1);
            // Emptied: the next round lists it again, opened anew.
            hws.reset_watch_list();
            let _ = hws.update(poll.tick(&hws, &plugged));
            assert_eq!(hws.list.len(), 1);
            assert_eq!(coldcard.opened(), 2);
            assert!(poll.refused.is_empty());
            let _ = std::fs::remove_dir_all(root);
        }
    }
}
