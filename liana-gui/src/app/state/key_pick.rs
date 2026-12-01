//! Talia: the client's keys first (decided 2026-11-30, as on the iPhone).
//!
//! A window that needs one of the client's signing devices (checking an
//! address, registering the vault) starts from the client's own keys, known
//! device or not: never 21st Capital's, nor a key kept on this computer.
//! With one key there is nothing to pick. A key whose device the vault
//! keeps goes straight to that device's steps; a Ledger known by its brand
//! alone asks its model; an unknown one asks "Which device?". Once a key is
//! picked, "Replace device" opens every device again. Whatever the client
//! answers becomes the key's device at once, so it is asked once.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use iced::Task;
use liana::miniscript::bitcoin::{bip32::Fingerprint, Network};
use liana_ui::component::device::{Brand, Model};

use crate::{
    app::{message::Message, view, wallet::Wallet},
    daemon::Daemon,
    dir::LianaDirectory,
    hw::HardwareWallet,
    view::device::{KeyChoice, KeyStep, Picked},
};

pub struct KeyPick {
    pub keys: Vec<KeyChoice>,
    pub key: Option<Fingerprint>,
    pub picked: Picked,
    /// Talia: "Rename this key?", after "Replace device" gave the key
    /// another device (decided 2026-12-01).
    pub rename: Option<super::rename_key::RenameKey>,
    /// The devices kept for the keys: the vault's own, and what this
    /// computer's other vaults keep (`settings::key_devices_everywhere`).
    known: HashMap<Fingerprint, Model>,
    elsewhere: HashMap<Fingerprint, Model>,
    wallet: Arc<Wallet>,
    data_dir: LianaDirectory,
    network: Network,
}

impl KeyPick {
    pub fn new(wallet: Arc<Wallet>, data_dir: LianaDirectory, network: Network) -> Self {
        let elsewhere = crate::app::settings::key_devices_everywhere(&data_dir);
        let known = wallet.key_devices.clone();
        let ours = crate::app::talia_cosign::our_keys_for(&wallet);
        let hot = wallet.signer.as_ref().map(|signer| signer.fingerprint());
        let policy = wallet.main_descriptor.policy();
        // Talia: the client's keys of every path, the primary path's first
        // (decided 2026-12-01): a backup or heir key's device could not be
        // picked, and "Replace device" wrote it onto a primary key instead.
        let mut fingerprints: Vec<Fingerprint> = Vec::new();
        for path in std::iter::once(policy.primary_path()).chain(policy.recovery_paths().values()) {
            let signers = view::signers::Signers::new(path, &HashSet::new(), ours.as_ref());
            for key in signers.keys {
                if key.owner == view::signers::Owner::Client
                    && Some(key.fingerprint) != hot
                    && !fingerprints.contains(&key.fingerprint)
                {
                    fingerprints.push(key.fingerprint);
                }
            }
        }
        let mut pick = Self {
            keys: Vec::new(),
            key: None,
            picked: Picked::default(),
            rename: None,
            known,
            elsewhere,
            wallet,
            data_dir,
            network,
        };
        pick.keys = fingerprints
            .into_iter()
            .map(|fingerprint| KeyChoice {
                fingerprint,
                name: pick
                    .wallet
                    .keys_aliases
                    .get(&fingerprint)
                    .filter(|alias| !alias.trim().is_empty())
                    .cloned()
                    .unwrap_or_else(|| crate::t!("keys-vault-key")),
                model: pick.recorded(fingerprint),
            })
            .collect();
        // One key: nothing to pick, straight to its device.
        if let [only] = pick.keys.as_slice() {
            let fingerprint = only.fingerprint;
            pick.choose(fingerprint);
        }
        pick
    }

    /// The device the vault keeps for this key, or the one this computer's
    /// other vaults keep for it.
    pub fn recorded(&self, fingerprint: Fingerprint) -> Option<Model> {
        view::signers::KeptDevices {
            known: &self.known,
            registered: &self.wallet.hardware_wallets,
        }
        .recorded(fingerprint)
        .or_else(|| self.elsewhere.get(&fingerprint).copied())
    }

    /// The key picked: its device's steps straight when its model is known,
    /// a Ledger's models when only the brand is, "Which device?" otherwise.
    pub fn choose(&mut self, fingerprint: Fingerprint) {
        self.key = Some(fingerprint);
        self.picked = match self.recorded(fingerprint) {
            Some(Model::Ledger) => Picked {
                brand: Some(Brand::Ledger),
                ..Default::default()
            },
            model => Picked::of(model),
        };
        self.picked.replace = true;
    }

    /// Back to the keys, when there was a choice of key.
    pub fn back(&mut self) {
        if self.keys.len() > 1 {
            self.key = None;
            self.picked = Picked::default();
        }
    }

    pub fn step(&self) -> KeyStep<'_> {
        match self.key {
            None => KeyStep::Keys(&self.keys),
            Some(_) => KeyStep::Device {
                back: self.keys.len() > 1,
            },
        }
    }

    /// An answer in the device list. A device picked becomes the key's at
    /// once (a replacement too): the task writes it down, and ends in
    /// `Message::WalletUpdated`. `None` when there is nothing to write.
    pub fn answer(
        &mut self,
        answer: crate::view::device::Message,
        daemon: &Arc<dyn Daemon + Sync + Send>,
    ) -> Option<Task<Message>> {
        self.picked.update(answer);
        let (crate::view::device::Message::Pick(model), Some(fingerprint)) = (answer, self.key)
        else {
            return None;
        };
        if self.known.get(&fingerprint) == Some(&model) {
            return None;
        }
        self.rename = super::rename_key::RenameKey::offer(
            &self.wallet,
            fingerprint,
            self.picked.asked,
            self.recorded(fingerprint),
            model,
        );
        self.known.insert(fingerprint, model);
        if let Some(choice) = self.keys.iter_mut().find(|k| k.fingerprint == fingerprint) {
            choice.model = Some(model);
        }
        Some(Task::perform(
            crate::app::state::settings::wallet::remember_key_devices(
                self.data_dir.clone(),
                self.network,
                self.wallet.clone(),
                self.known.clone().into_iter().collect(),
                daemon.backend() == crate::daemon::DaemonBackend::RemoteBackend,
            ),
            Message::WalletUpdated,
        ))
    }

    /// The vault as it is now (a registration adds to it).
    pub fn set_wallet(&mut self, wallet: Arc<Wallet>) {
        self.wallet = wallet;
    }

    /// Talia: the rename dialog's messages (decided 2026-12-01): typing,
    /// "Save" (its task writes the label) and "Keep name". `None` for a
    /// message that is not the dialog's.
    pub fn rename_answer(
        &mut self,
        message: &view::DeviceMessage,
        daemon: &Arc<dyn Daemon + Sync + Send>,
    ) -> Option<Task<Message>> {
        if !super::rename_key::is_dialogs(message) {
            return None;
        }
        if super::rename_key::answer(&mut self.rename, message) != Some(true) {
            return Some(Task::none());
        }
        // The vault as this window knows it, the device just picked in.
        let mut wallet = self.wallet.as_ref().clone();
        wallet.key_devices = self.known.clone();
        let wallet = Arc::new(wallet);
        let (data_dir, network) = (self.data_dir.clone(), self.network);
        Some(match self.rename.as_mut() {
            Some(dialog) => dialog.save(data_dir, network, wallet, daemon.clone()),
            None => Task::none(),
        })
    }

    /// Talia: a key's label saved (decided 2026-12-01): the list names it
    /// so, and the dialog closes. A failure is handed back to show.
    pub fn renamed(
        &mut self,
        fingerprint: Fingerprint,
        result: Result<String, crate::app::error::Error>,
    ) -> Option<crate::app::error::Error> {
        if let Ok(label) = &result {
            self.wallet = super::rename_key::renamed(&self.wallet, fingerprint, label);
            if let Some(choice) = self.keys.iter_mut().find(|k| k.fingerprint == fingerprint) {
                choice.name = label.clone();
            }
        }
        super::rename_key::saved(&mut self.rename, result)
    }

    /// The picked key's device, plugged in and ready, once its model is
    /// known: the window asks it at once. `ready` says whether the device's
    /// own state lets the job start.
    pub fn ready_device(
        &self,
        hws: &[HardwareWallet],
        ready: impl Fn(&HardwareWallet) -> bool,
    ) -> Option<usize> {
        let fingerprint = self.key?;
        self.picked.model?;
        hws.iter().position(|hw| {
            matches!(hw, HardwareWallet::Supported { fingerprint: fg, .. } if *fg == fingerprint)
                && ready(hw)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use liana::descriptors::LianaDescriptor;
    use std::str::FromStr;

    const DESC: &str = "wsh(or_d(multi(2,[ffd63c8d/48'/1'/0'/2']tpubDExA3EC3iAsPxPhFn4j6gMiVup6V2eH3qKyk69RcTc9TTNRfFYVPad8bJD5FCHVQxyBT4izKsvr7Btd2R4xmQ1hZkvsqGBaeE82J71uTK4N/<0;1>/*,[de6eb005/48'/1'/0'/2']tpubDFGuYfS2JwiUSEXiQuNGdT3R7WTDhbaE6jbUhgYSSdhmfQcSx7ZntMPPv7nrkvAqjpj3jX9wbhSGMeKVao4qAzhbNyBi7iQmv5xxQk6H6jz/<0;1>/*),and_v(v:pkh([ffd63c8d/48'/1'/0'/2']tpubDExA3EC3iAsPxPhFn4j6gMiVup6V2eH3qKyk69RcTc9TTNRfFYVPad8bJD5FCHVQxyBT4izKsvr7Btd2R4xmQ1hZkvsqGBaeE82J71uTK4N/<2;3>/*),older(3))))#p9ax3xxp";

    /// Talia: the keys of every path are listed, the primary path's first
    /// (decided 2026-12-01): an heir's or a backup key's device can check an
    /// address or register the vault too.
    #[test]
    fn every_paths_keys_are_listed() {
        use liana::descriptors::{LianaPolicy, PathInfo};
        use liana::miniscript::bitcoin::{
            bip32::{DerivationPath, Xpriv, Xpub},
            secp256k1::Secp256k1,
        };
        use liana::miniscript::DescriptorPublicKey;
        use std::collections::BTreeMap;
        let key = |seed: u8, n: u32| {
            let secp = Secp256k1::new();
            let master = Xpriv::new_master(Network::Testnet, &[seed; 32]).unwrap();
            let path = DerivationPath::from_str("m/48'/1'/0'/2'").unwrap();
            let xpub = Xpub::from_priv(&secp, &master.derive_priv(&secp, &path).unwrap());
            let fp = master.fingerprint(&secp);
            let text = format!("[{fp}/48'/1'/0'/2']{xpub}/<{};{}>/*", 2 * n, 2 * n + 1);
            (DescriptorPublicKey::from_str(&text).unwrap(), fp)
        };
        let (a, fa) = key(1, 0);
        let (b, fb) = key(2, 0);
        let (heir, fh) = key(3, 0);
        let (a_again, _) = key(1, 1);
        let (rescue, fr) = key(4, 0);
        let policy = LianaPolicy::new(
            PathInfo::Multi(2, vec![a, b]),
            BTreeMap::from([
                (4383 * 6, PathInfo::Multi(1, vec![a_again, heir])),
                (65_535, PathInfo::Single(rescue)),
            ]),
        )
        .unwrap();
        let root = std::env::temp_dir().join(format!("talia-key-pick-all-{}", std::process::id()));
        let wallet = Wallet::new(LianaDescriptor::new(policy));
        let pick = KeyPick::new(
            Arc::new(wallet),
            LianaDirectory::new(root.clone()),
            Network::Testnet4,
        );
        let listed: Vec<Fingerprint> = pick.keys.iter().map(|k| k.fingerprint).collect();
        // Made-up seeds, none of them 21st Capital's: each key once, the
        // primary path's first, then by wait.
        assert_eq!(listed, [fa, fb, fh, fr]);
        assert_eq!(pick.key, None);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The keys first (decided 2026-11-30): several keys are listed, a
    /// known model skips "Which device?", a Ledger known by its brand alone
    /// asks only its model, and "Replace device" opens every device again.
    #[tokio::test]
    async fn the_keys_come_first() {
        let root = std::env::temp_dir().join(format!("talia-key-pick-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let datadir = LianaDirectory::new(root.clone());
        let first = Fingerprint::from_str("ffd63c8d").unwrap();
        let second = Fingerprint::from_str("de6eb005").unwrap();
        let pick = |devices: HashMap<Fingerprint, Model>| {
            let wallet =
                Wallet::new(LianaDescriptor::from_str(DESC).unwrap()).with_key_devices(devices);
            KeyPick::new(Arc::new(wallet), datadir.clone(), Network::Signet)
        };

        let mut both = pick(HashMap::from([(first, Model::LedgerFlex)]));
        assert_eq!(both.key, None);
        let listed: Vec<_> = both.keys.iter().map(|k| (k.fingerprint, k.model)).collect();
        assert_eq!(listed, [(first, Some(Model::LedgerFlex)), (second, None)]);

        // Known: its device's steps, its link "Replace device".
        both.choose(first);
        assert_eq!(both.picked.model, Some(Model::LedgerFlex));
        assert!(both.picked.replace);
        // "Replace device": every device again, still for this key.
        both.picked.update(crate::view::device::Message::Another);
        assert_eq!(both.picked.model, None);
        assert!(both.picked.asked && both.picked.replace);
        // Unknown: "Which device?".
        both.choose(second);
        assert_eq!(both.picked.model, None);
        assert_eq!(both.picked.brand, None);
        // Back to the keys.
        both.back();
        assert_eq!(both.key, None);

        // Talia: another device for a known key through "Replace device"
        // asks "Rename this key?"; "Keep name" closes it (decided
        // 2026-12-01). A key whose device was unknown is not asked.
        let daemon: Arc<dyn Daemon + Sync + Send> = Arc::new(crate::daemon::client::Lianad::new(
            crate::utils::mock::Daemon::new(Vec::new()).run(),
        ));
        let mut replaced = pick(HashMap::from([(first, Model::LedgerFlex)]));
        replaced.choose(first);
        let _ = replaced.answer(crate::view::device::Message::Another, &daemon);
        let _ = replaced.answer(crate::view::device::Message::Pick(Model::Jade), &daemon);
        assert_eq!(replaced.rename.as_ref().map(|d| d.fingerprint), Some(first));
        let _ = replaced.rename_answer(&view::DeviceMessage::KeepName, &daemon);
        assert!(replaced.rename.is_none());
        replaced.choose(second);
        let _ = replaced.answer(crate::view::device::Message::Pick(Model::Coldcard), &daemon);
        assert!(replaced.rename.is_none());

        let mut ledger = pick(HashMap::from([(second, Model::Ledger)]));
        ledger.choose(second);
        assert_eq!(ledger.picked.model, None);
        assert_eq!(ledger.picked.brand, Some(Brand::Ledger));
        let _ = std::fs::remove_dir_all(&root);
    }
}
