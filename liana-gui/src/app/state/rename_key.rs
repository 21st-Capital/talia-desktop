//! Talia: "Rename this key?" after "Replace device" (decided 2026-12-01).
//!
//! When the client replaces a key's signing device (a model picked through
//! "Replace device" that is not the one the key had), a small dialog offers
//! to rename the key: one field holding its label, "Save" and "Keep name".
//! Saving goes through the save Settings uses for key names, so the new
//! label shows everywhere at once.
//!
//! A device found by itself for a key that has another one asks first
//! (`ReplaceDevice`, decided 2026-12-02), and its "Replace" leads here.

use std::sync::Arc;

use iced::Task;
use liana::miniscript::bitcoin::{bip32::Fingerprint, Network};
use liana_ui::component::{device::Model, form};

use crate::{
    app::{error::Error, message::Message, wallet::Wallet},
    daemon::Daemon,
    dir::LianaDirectory,
};

/// The longest key label: the vault builder's, for the names of the keys.
pub const MAX_LENGTH: usize = crate::installer::step::descriptor::editor::key::MAX_ALIAS_LEN;

/// Whether `picked` replaces the device the key had: not when the key had
/// none, and not when a Ledger known by its brand alone is given its model.
pub fn replaces(previous: Option<Model>, picked: Model) -> bool {
    previous.is_some_and(|previous| {
        previous != picked && (previous.is_exact() || previous.brand() != picked.brand())
    })
}

/// The dialog, while it is open.
#[derive(Debug, Clone)]
pub struct RenameKey {
    pub fingerprint: Fingerprint,
    pub label: form::Value<String>,
    pub saving: bool,
}

impl RenameKey {
    /// The dialog for a model picked in a key's device list: offered when
    /// the list was opened again by "Replace device" (`asked`) and the
    /// model replaces the device the key had.
    pub fn offer(
        wallet: &Wallet,
        fingerprint: Fingerprint,
        asked: bool,
        previous: Option<Model>,
        picked: Model,
    ) -> Option<Self> {
        if !asked || !replaces(previous, picked) {
            return None;
        }
        Self::for_key(wallet, fingerprint)
    }

    /// The dialog for this key, its label in the field. Never for one of
    /// 21st Capital's keys, whose labels are fixed (decided 2026-12-01).
    pub fn for_key(wallet: &Wallet, fingerprint: Fingerprint) -> Option<Self> {
        if crate::app::talia_cosign::ours_in(wallet, None).contains(&fingerprint) {
            return None;
        }
        Some(Self {
            fingerprint,
            label: form::Value {
                value: wallet
                    .keys_aliases
                    .get(&fingerprint)
                    .cloned()
                    .unwrap_or_default(),
                warning: None,
                valid: true,
            },
            saving: false,
        })
    }

    /// The field as typed: never longer than a key label may be.
    pub fn edit(&mut self, value: String) {
        if value.chars().count() <= MAX_LENGTH {
            self.label.valid = !value.trim().is_empty();
            self.label.value = value;
        }
    }

    /// "Save" is pressed only for a label that is not empty.
    pub fn can_save(&self) -> bool {
        !self.saving && !self.label.value.trim().is_empty()
    }

    /// Writes the new label as Settings writes the keys' names. `wallet` is
    /// the vault as the window knows it now, its keys' devices included,
    /// which the same write keeps.
    pub fn save(
        &mut self,
        data_dir: LianaDirectory,
        network: Network,
        wallet: Arc<Wallet>,
        daemon: Arc<dyn Daemon + Sync + Send>,
    ) -> Task<Message> {
        if !self.can_save() {
            return Task::none();
        }
        self.saving = true;
        let fingerprint = self.fingerprint;
        let label = self.label.value.trim().to_string();
        let mut aliases: Vec<(Fingerprint, String)> = wallet
            .keys_aliases
            .iter()
            .filter(|(fp, _)| **fp != fingerprint)
            .map(|(fp, alias)| (*fp, alias.clone()))
            .chain(std::iter::once((fingerprint, label.clone())))
            .collect();
        aliases.sort_by(|(a, _), (b, _)| a.cmp(b));
        Task::perform(
            crate::app::state::settings::wallet::update_aliases(
                data_dir, network, wallet, None, aliases, daemon,
            ),
            move |res| Message::KeyRenamed(fingerprint, res.map(|_| label)),
        )
    }
}

/// Talia: "This key is on a Coldcard" (decided 2026-12-02): a plugged-in
/// device proved a key whose kept device is another one. Nothing is written
/// down before the client answers "Replace"; "Keep" writes nothing, and the
/// window does not ask again about that key and model while it is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReplaceDevice {
    pub fingerprint: Fingerprint,
    /// The device the vault keeps for the key.
    pub old: Model,
    /// The device that just proved the key.
    pub new: Model,
}

/// The vault with this key's new label.
pub fn renamed(wallet: &Arc<Wallet>, fingerprint: Fingerprint, label: &str) -> Arc<Wallet> {
    let mut wallet = wallet.as_ref().clone();
    wallet.keys_aliases.insert(fingerprint, label.to_string());
    Arc::new(wallet)
}

/// Talia: the result of a save, for a window holding the dialog (decided
/// 2026-12-01): the dialog closes on success, and stays with its "Save"
/// pressable again on failure, the reason handed back for the window to
/// show.
pub fn saved(rename: &mut Option<RenameKey>, result: Result<String, Error>) -> Option<Error> {
    match result {
        Ok(_) => {
            *rename = None;
            None
        }
        Err(e) => {
            if let Some(dialog) = rename.as_mut() {
                dialog.saving = false;
            }
            Some(e)
        }
    }
}

/// Talia: what the dialog's own messages do to it (decided 2026-12-01):
/// `Some(true)` for "Save", `Some(false)` once "Keep name" closed it, `None`
/// for typing or a message that is not the dialog's.
pub fn answer(
    rename: &mut Option<RenameKey>,
    message: &crate::app::view::DeviceMessage,
) -> Option<bool> {
    use crate::app::view::DeviceMessage;
    match message {
        DeviceMessage::Rename(value) => {
            if let Some(dialog) = rename.as_mut() {
                dialog.edit(value.clone());
            }
            None
        }
        DeviceMessage::SaveName => Some(rename.is_some()),
        DeviceMessage::KeepName => {
            *rename = None;
            Some(false)
        }
        _ => None,
    }
}

/// Whether a device-guide message is the rename dialog's.
pub fn is_dialogs(message: &crate::app::view::DeviceMessage) -> bool {
    use crate::app::view::DeviceMessage;
    matches!(
        message,
        DeviceMessage::Rename(_) | DeviceMessage::SaveName | DeviceMessage::KeepName
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use liana::descriptors::LianaDescriptor;
    use std::str::FromStr;

    const DESC: &str = "wsh(or_d(multi(2,[ffd63c8d/48'/1'/0'/2']tpubDExA3EC3iAsPxPhFn4j6gMiVup6V2eH3qKyk69RcTc9TTNRfFYVPad8bJD5FCHVQxyBT4izKsvr7Btd2R4xmQ1hZkvsqGBaeE82J71uTK4N/<0;1>/*,[de6eb005/48'/1'/0'/2']tpubDFGuYfS2JwiUSEXiQuNGdT3R7WTDhbaE6jbUhgYSSdhmfQcSx7ZntMPPv7nrkvAqjpj3jX9wbhSGMeKVao4qAzhbNyBi7iQmv5xxQk6H6jz/<0;1>/*),and_v(v:pkh([ffd63c8d/48'/1'/0'/2']tpubDExA3EC3iAsPxPhFn4j6gMiVup6V2eH3qKyk69RcTc9TTNRfFYVPad8bJD5FCHVQxyBT4izKsvr7Btd2R4xmQ1hZkvsqGBaeE82J71uTK4N/<2;3>/*),older(3))))#p9ax3xxp";

    /// Talia: the dialog follows a replaced device only (decided
    /// 2026-12-01).
    #[test]
    fn a_replaced_device_offers_to_rename_its_key() {
        let fp = Fingerprint::from_str("ffd63c8d").unwrap();
        let mut wallet = Wallet::new(LianaDescriptor::from_str(DESC).unwrap());
        wallet.keys_aliases.insert(fp, "Ledger in the safe".into());
        let offer =
            |asked, previous, picked| RenameKey::offer(&wallet, fp, asked, previous, picked);

        // Another device through "Replace device": offered, the label in it.
        let dialog = offer(true, Some(Model::LedgerNanoX), Model::Coldcard).unwrap();
        assert_eq!(dialog.label.value, "Ledger in the safe");
        assert!(offer(true, Some(Model::LedgerNanoX), Model::LedgerFlex).is_some());
        // The same device again, a key that had none, or a Ledger known by
        // its brand given its model: nothing is replaced.
        assert!(offer(true, Some(Model::Coldcard), Model::Coldcard).is_none());
        assert!(offer(true, None, Model::Coldcard).is_none());
        assert!(offer(true, Some(Model::Ledger), Model::LedgerFlex).is_none());
        assert!(offer(true, Some(Model::Ledger), Model::Jade).is_some());
        // Not through "Replace device": the list was the first question.
        assert!(offer(false, Some(Model::LedgerNanoX), Model::Coldcard).is_none());
    }

    /// An empty or blank label is never saved, and a label stays within
    /// the key labels' length.
    #[test]
    fn a_label_is_never_empty_nor_too_long() {
        let fp = Fingerprint::from_str("ffd63c8d").unwrap();
        let wallet = Wallet::new(LianaDescriptor::from_str(DESC).unwrap());
        let mut dialog =
            RenameKey::offer(&wallet, fp, true, Some(Model::Jade), Model::Coldcard).unwrap();
        // A key without a label: the field starts empty.
        assert_eq!(dialog.label.value, "");
        assert!(!dialog.can_save());
        dialog.edit("   ".into());
        assert!(!dialog.can_save());
        dialog.edit("Coldcard at home".into());
        assert!(dialog.can_save());
        dialog.edit("x".repeat(MAX_LENGTH + 1));
        assert_eq!(dialog.label.value, "Coldcard at home");
        dialog.edit("x".repeat(MAX_LENGTH));
        assert_eq!(dialog.label.value.chars().count(), MAX_LENGTH);
    }
}
