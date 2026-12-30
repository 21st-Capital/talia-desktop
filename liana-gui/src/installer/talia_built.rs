//! Talia: what the page a new vault's setup ends on says (decided 2026-12-30),
//! as the iPhone app's "Vault built" page says it. It is read off the vault's
//! own policy: what the policy does not hold is never said.
//!
//! Only a vault built here ends on it. One that is added, from a backup or an
//! account, was built before and opens at once.

use std::collections::HashMap;

use iced::Size;
use liana::{
    descriptors::{LianaPolicy, PathInfo},
    miniscript::{bitcoin::bip32::Fingerprint, descriptor::DescriptorPublicKey},
};
use liana_ui::{
    component::{
        dialog, keys,
        panels::vault_built::{self, Key},
        vault_mark::Plan,
    },
    motion::Scene,
    widget::Element,
};

use crate::{
    app::{talia_cosign, view::coins::expire_message_units},
    installer::{context::Context, message::Message},
    t,
};

/// The vault as it was built.
#[derive(Debug, Clone, PartialEq)]
pub struct Facts {
    pub name: String,
    /// The everyday keys by name, the client's first, 21st Capital's last.
    pub everyday: Vec<String>,
    /// How many of them must sign.
    pub needed: usize,
    pub recovery_paths: usize,
    /// Every key once: the everyday ones, then each recovery path's, the
    /// soonest path first.
    pub keys: Vec<Key>,
}

impl Facts {
    pub fn of(ctx: &Context) -> Option<Self> {
        let policy = ctx.descriptor.as_ref()?.policy();
        let names = ctx
            .keys
            .iter()
            .map(|(fingerprint, key)| (*fingerprint, key.name.clone()))
            .collect();
        Some(Self::read(&policy, &ctx.wallet_alias, &names, |key| {
            talia_cosign::our_key(key, Some(&ctx.liana_directory)).is_some()
        }))
    }

    fn read(
        policy: &LianaPolicy,
        name: &str,
        names: &HashMap<Fingerprint, String>,
        ours: impl Fn(Fingerprint) -> bool,
    ) -> Self {
        let (needed, everyday) = keys_of(policy.primary_path(), &ours);
        let mut listed = everyday.clone();
        let mut later: Vec<(Fingerprint, u16)> = Vec::new();
        for (wait, path) in policy.recovery_paths() {
            for key in keys_of(path, &ours).1 {
                if !listed.contains(&key) {
                    listed.push(key);
                    later.push((key, *wait));
                }
            }
        }
        // The client's keys in the order they are listed, for one that has
        // no name.
        let own: Vec<Fingerprint> = listed.into_iter().filter(|key| !ours(*key)).collect();
        let named = |key: Fingerprint, recovery: bool| {
            if ours(key) {
                return if recovery {
                    t!("installer-talia-overview-rescue")
                } else {
                    t!("keys-ours-name")
                };
            }
            match names.get(&key).map(|name| name.trim()) {
                Some(name) if !name.is_empty() => name.to_string(),
                _ if own.len() > 1 => {
                    let number = own.iter().position(|own| *own == key).unwrap_or(0) + 1;
                    t!("installer-talia-your-key-number", number = number)
                }
                _ => t!("installer-talia-your-key"),
            }
        };
        let keys = everyday
            .iter()
            .map(|key| (*key, None))
            .chain(later.iter().map(|(key, wait)| (*key, Some(*wait))))
            .map(|(key, wait)| Key {
                name: named(key, wait.is_some()),
                after: wait.map(|wait| t!("built-after", wait = wait_words(wait))),
                fingerprint: keys::fingerprint(key),
            })
            .collect();
        Self {
            name: name.to_string(),
            everyday: everyday.iter().map(|key| named(*key, false)).collect(),
            needed,
            recovery_paths: policy.recovery_paths().len(),
            keys,
        }
    }

    /// "1 key", "2 of 3 keys", "2 of 3 keys · 3 recovery paths".
    fn shape(&self) -> String {
        let keys = match self.everyday.len() {
            1 => t!("built-one-key"),
            count => t!("built-keys-needed", needed = self.needed, count = count),
        };
        match self.recovery_paths {
            0 => keys,
            paths => format!("{keys} · {}", t!("built-recovery-paths", count = paths)),
        }
    }
}

/// How many keys a path needs and which it has, each once: the client's in
/// the order of the policy, then 21st Capital's.
fn keys_of(path: &PathInfo, ours: impl Fn(Fingerprint) -> bool) -> (usize, Vec<Fingerprint>) {
    let (needed, keys): (usize, Vec<&DescriptorPublicKey>) = match path {
        PathInfo::Single(key) => (1, vec![key]),
        PathInfo::Multi(needed, keys) => (*needed, keys.iter().collect()),
    };
    let mut listed: Vec<Fingerprint> = Vec::new();
    for key in keys.into_iter().map(|key| key.master_fingerprint()) {
        if !listed.contains(&key) {
            listed.push(key);
        }
    }
    listed.sort_by_key(|key| ours(*key));
    (needed, listed)
}

/// A wait as the iPhone app says it: in whole months, a shorter one in days
/// or hours.
fn wait_words(blocks: u16) -> String {
    const MINUTES_A_MONTH: u32 = 43_830;
    let months = (u32::from(blocks) * 10 + MINUTES_A_MONTH / 2) / MINUTES_A_MONTH;
    if months > 0 {
        t!("duration-months", count = months)
    } else {
        expire_message_units(u32::from(blocks)).join(" ")
    }
}

/// The page, from the moment the vault was built.
pub struct VaultBuilt {
    facts: Facts,
    scene: Scene,
}

impl VaultBuilt {
    pub fn new(facts: Facts) -> Self {
        let scene = Scene::begin(Plan::of(facts.everyday.len()).lasts());
        Self { facts, scene }
    }

    pub fn page<'a>(&self, room: Size) -> Element<'a, Message> {
        let facts = &self.facts;
        vault_built::page(
            vault_built::Built {
                scene: self.scene,
                everyday: facts.everyday.clone(),
                recovery_paths: facts.recovery_paths,
                title: t!("built-title"),
                name: facts.name.clone(),
                shape: facts.shape(),
                line: t!("built-ready"),
                open: dialog::action_button(dialog::primary(
                    t!("built-open"),
                    Some(Message::OpenVault),
                ))
                .into(),
                keys_title: t!("built-keys"),
                keys: facts.keys.clone(),
            },
            room,
        )
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::{collections::BTreeMap, str::FromStr};

    use liana::miniscript::bitcoin::{
        bip32::{DerivationPath, Xpriv, Xpub},
        secp256k1, Network,
    };

    use super::*;

    /// A made-up key, from a fixed test seed.
    fn key(seed: u8) -> DescriptorPublicKey {
        key_on(seed, "<0;1>")
    }

    /// The same key on another branch, as it stands in a second path.
    fn key_on(seed: u8, branch: &str) -> DescriptorPublicKey {
        let secp = secp256k1::Secp256k1::new();
        let master = Xpriv::new_master(Network::Testnet, &[seed; 32]).unwrap();
        let path = DerivationPath::from_str("m/48'/1'/0'/2'").unwrap();
        let account = Xpub::from_priv(&secp, &master.derive_priv(&secp, &path).unwrap());
        let fingerprint = master.fingerprint(&secp);
        DescriptorPublicKey::from_str(&format!("[{fingerprint}/48'/1'/0'/2']{account}/{branch}/*"))
            .unwrap()
    }

    /// Our co-signer listed first, and a rescue layer after an heir's.
    pub(crate) fn policy() -> LianaPolicy {
        LianaPolicy::new_legacy(
            PathInfo::Multi(2, vec![key(9), key(2), key(1)]),
            BTreeMap::from([
                (65_535, PathInfo::Single(key(8))),
                (52_596, PathInfo::Multi(2, vec![key_on(1, "<2;3>"), key(3)])),
            ]),
        )
        .unwrap()
    }

    fn read(policy: &LianaPolicy, names: &[(u8, &str)], ours: &[u8]) -> Facts {
        let names = names
            .iter()
            .map(|(seed, name)| (key(*seed).master_fingerprint(), name.to_string()))
            .collect();
        let ours: Vec<_> = ours
            .iter()
            .map(|seed| key(*seed).master_fingerprint())
            .collect();
        Facts::read(policy, "Savings", &names, |key| ours.contains(&key))
    }

    #[test]
    fn our_keys_stand_last_and_the_soonest_path_first() {
        let names = [(1, "Nova"), (2, "Ledger"), (3, "Anna"), (9, "typed")];
        let facts = read(&policy(), &names, &[8, 9]);
        assert_eq!(facts.everyday, ["Ledger", "Nova", "21st Capital"]);
        let keys: Vec<_> = facts
            .keys
            .iter()
            .map(|key| (key.name.as_str(), key.after.as_deref()))
            .collect();
        // Nova signs on the heir's path too, and is listed once.
        assert_eq!(
            keys,
            [
                ("Ledger", None),
                ("Nova", None),
                ("21st Capital", None),
                ("Anna", Some("after 12 months")),
                ("Rescue Key", Some("after 15 months")),
            ]
        );
        assert_eq!(facts.shape(), "2 of 3 keys · 2 recovery paths");
    }

    #[test]
    fn a_key_without_a_name_is_the_clients_own() {
        let one = LianaPolicy::new_legacy(
            PathInfo::Single(key(1)),
            BTreeMap::from([(65_535, PathInfo::Single(key(8)))]),
        )
        .unwrap();
        let facts = read(&one, &[], &[8]);
        assert_eq!(facts.everyday, ["Your key"]);
        assert_eq!(facts.shape(), "1 key · 1 recovery path");
        // Two of them are told apart.
        let facts = read(&one, &[(1, "  ")], &[]);
        assert_eq!(facts.keys[0].name, "Your key 1");
        assert_eq!(facts.keys[1].name, "Your key 2");
    }

    #[test]
    fn a_short_wait_is_said_in_days() {
        assert_eq!(wait_words(52_596), "12 months");
        assert_eq!(wait_words(4_383), "1 month");
        assert_eq!(wait_words(144), "1 day");
    }
}
