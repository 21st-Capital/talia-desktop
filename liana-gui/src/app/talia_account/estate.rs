//! The Estate Plan form, filled in from the open vault (decided 2026-11-30):
//! the plan is still written on our website, and the app hands the form
//! what it knows of the vault, as Talia for iPhone does: its shape (which
//! website template, our co-signer, our Rescue Key, the heirs' waits) and
//! the client's own keys with their names and fingerprints.
//!
//! It travels in the address's fragment, `#talia-plan=<payload>`, which a
//! browser never sends to a server: the website's page reads it there. The
//! payload is base64url (no padding) of this JSON, version 1:
//!
//! ```text
//! {"v":1,"network":"bitcoin"|"testnet4","vault_account":<n or null>,
//!  "config":"single-1-1"|"multi-2-2"|"multi-2-3"|"custom",
//!  "company_cosigner":bool,"rescue":bool,"heir_months":[int,..],
//!  "devices":[{"role":"primary"|"backup"|"heir"|"key","label":"..",
//!              "fingerprint":"8 lowercase hex","heir":<n or null>}]}
//! ```
//!
//! `config`, `company_cosigner`, `rescue` and `heir_months` mean what the
//! website's `DesktopBuild` means (lib/estate-plan-desktop-prefill.ts). The
//! devices are the client's keys only, never 21st Capital's co-signer or
//! Rescue Key: the primary path's first, then the 2 of 2's backup key, then
//! the heirs' by wait. A vault no template describes is "custom" and its
//! keys are plain "key"s: which of them is an heir's only the client knows.

use std::collections::HashMap;

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use liana::{
    descriptors::{LianaDescriptor, PathInfo},
    miniscript::{
        bitcoin::{
            bip32::{ChildNumber, Fingerprint},
            Network,
        },
        descriptor::DescriptorPublicKey,
    },
};
use serde::Serialize;

/// The website's month: blocks in a month (lib/desktop-keys.ts).
pub const BLOCKS_PER_MONTH: u32 = 4383;
/// A key's name on the form, at most.
pub const MAX_LABEL: usize = 40;
/// The fragment stays under this many characters.
pub const MAX_PAYLOAD: usize = 2048;
/// The website's Estate Plan form.
pub const FORM_PATH: &str = "/inheritance";
/// The shortest wait the form takes for an heir's path.
const MIN_HEIR_MONTHS: u32 = 8;
pub const FRAGMENT_KEY: &str = "talia-plan";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Device {
    pub role: &'static str,
    pub label: String,
    pub fingerprint: String,
    pub heir: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Payload {
    pub v: u8,
    pub network: &'static str,
    pub vault_account: Option<u32>,
    pub config: &'static str,
    pub company_cosigner: bool,
    pub rescue: bool,
    pub heir_months: Vec<u32>,
    pub devices: Vec<Device>,
}

/// Our keys, by fingerprint: the co-signers and the Rescue Keys.
#[derive(Debug, Clone, Default)]
pub struct OurKeys {
    pub cosigners: Vec<Fingerprint>,
    pub rescue: Vec<Fingerprint>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Holder {
    Own(Fingerprint),
    Cosigner,
    Rescue,
}

fn origin(
    key: &DescriptorPublicKey,
) -> Option<&(
    Fingerprint,
    liana::miniscript::bitcoin::bip32::DerivationPath,
)> {
    match key {
        DescriptorPublicKey::Single(k) => k.origin.as_ref(),
        DescriptorPublicKey::XPub(k) => k.origin.as_ref(),
        DescriptorPublicKey::MultiXPub(k) => k.origin.as_ref(),
    }
}

fn holder(key: &DescriptorPublicKey, ours: &OurKeys) -> Holder {
    let fp = key.master_fingerprint();
    if ours.cosigners.contains(&fp) {
        Holder::Cosigner
    } else if ours.rescue.contains(&fp) {
        Holder::Rescue
    } else {
        Holder::Own(fp)
    }
}

fn path_keys(path: &PathInfo) -> (usize, Vec<&DescriptorPublicKey>) {
    match path {
        PathInfo::Single(key) => (1, vec![key]),
        PathInfo::Multi(need, keys) => (*need, keys.iter().collect()),
    }
}

/// Months of a wait, rounded as the website rounds them.
pub fn months(blocks: u16) -> u32 {
    (blocks as u32 + BLOCKS_PER_MONTH / 2) / BLOCKS_PER_MONTH
}

/// The account number of our key in the vault: the third step of its
/// `48'/coin'/account'/2'` origin. The co-signer's first, else the Rescue
/// Key's.
fn our_account(desc: &LianaDescriptor, ours: &OurKeys) -> Option<u32> {
    let policy = desc.policy();
    let mut keys: Vec<&DescriptorPublicKey> = path_keys(policy.primary_path()).1;
    for path in policy.recovery_paths().values() {
        keys.extend(path_keys(path).1);
    }
    let account_of = |key: &&DescriptorPublicKey| {
        let (_, path) = origin(key)?;
        let steps: Vec<ChildNumber> = path.into_iter().copied().collect();
        match steps.as_slice() {
            [ChildNumber::Hardened { index: 48 }, ChildNumber::Hardened { .. }, ChildNumber::Hardened { index }, ChildNumber::Hardened { index: 2 }] => {
                Some(*index)
            }
            _ => None,
        }
    };
    let find = |of: &[Fingerprint]| {
        keys.iter()
            .filter(|k| of.contains(&k.master_fingerprint()))
            .find_map(account_of)
    };
    find(&ours.cosigners).or_else(|| find(&ours.rescue))
}

/// A key's name as the form takes it: "Heir <n>" would read as a reference
/// to that heir, so it becomes "Heir key <n>"; at most 40 characters.
pub fn form_label(name: &str) -> String {
    let chars: Vec<char> = name.trim().chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let word: String = chars[i..chars.len().min(i + 4)].iter().collect();
        let starts_word = i == 0 || !chars[i - 1].is_alphanumeric();
        if starts_word && word.eq_ignore_ascii_case("heir") {
            let mut j = i + 4;
            while j < chars.len() && chars[j] == ' ' {
                j += 1;
            }
            if j > i + 4 && j < chars.len() && chars[j].is_ascii_digit() {
                out.push_str(&word);
                out.push_str(" key ");
                i = j;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out.chars()
        .take(MAX_LABEL)
        .collect::<String>()
        .trim()
        .to_string()
}

/// The payload for a vault: its shape from its policy, our keys known by
/// their fingerprints, and the client's names for their keys.
pub fn payload(
    desc: &LianaDescriptor,
    network: Network,
    names: &HashMap<Fingerprint, String>,
    ours: &OurKeys,
) -> Payload {
    let policy = desc.policy();
    let (need, primary) = path_keys(policy.primary_path());
    let primary: Vec<Holder> = primary.into_iter().map(|k| holder(k, ours)).collect();
    let own_primary: Vec<Fingerprint> = dedup(primary.iter().filter_map(|h| match h {
        Holder::Own(fp) => Some(*fp),
        _ => None,
    }));
    let cosigner_on_primary = primary.contains(&Holder::Cosigner);
    let template = match (need, primary.len()) {
        _ if primary.contains(&Holder::Rescue) => None,
        (1, 1) if own_primary.len() == 1 => Some("single-1-1"),
        (2, 2) => Some("multi-2-2"),
        (2, 3) => Some("multi-2-3"),
        _ => None,
    };

    let mut rescue = false;
    let mut cosigner_anywhere = cosigner_on_primary;
    let mut heirs: Vec<(Fingerprint, u32)> = Vec::new();
    let mut backup: Vec<Fingerprint> = Vec::new();
    let mut backup_paths = 0;
    let mut fits = template.is_some();
    // Every key of the client's in the order the paths name them, for a
    // custom vault.
    let mut every_own = own_primary.clone();
    for (blocks, path) in policy.recovery_paths() {
        let (_, keys) = path_keys(path);
        let holders: Vec<Holder> = keys.into_iter().map(|k| holder(k, ours)).collect();
        for h in &holders {
            match h {
                Holder::Own(fp) => every_own.push(*fp),
                Holder::Cosigner => cosigner_anywhere = true,
                Holder::Rescue => {}
            }
        }
        let two_of_two_backup_free = template == Some("multi-2-2") && backup_paths == 0;
        match holders.as_slice() {
            [Holder::Rescue] => rescue = true,
            // A key of the client's alone after a wait is an heir's, unless
            // it is a 2 of 2's backup way in: that opens sooner than any
            // heir's path can (the form's heirs wait 8 to 15 months).
            [Holder::Own(fp)]
                if !own_primary.contains(fp)
                    && (!two_of_two_backup_free || months(*blocks) >= MIN_HEIR_MONTHS) =>
            {
                heirs.push((*fp, months(*blocks)))
            }
            // The 2 of 2's backup way in: a key alone, or the two with an
            // added key.
            _ if two_of_two_backup_free => {
                backup_paths += 1;
                let added: Vec<Fingerprint> = holders
                    .iter()
                    .filter_map(|h| match h {
                        Holder::Own(fp) if !own_primary.contains(fp) => Some(*fp),
                        _ => None,
                    })
                    .collect();
                if holders.contains(&Holder::Rescue) || added.len() > 1 {
                    fits = false;
                }
                backup.extend(added);
            }
            _ => fits = false,
        }
    }

    let label = |fp: &Fingerprint| form_label(names.get(fp).map(String::as_str).unwrap_or(""));
    let device = |role: &'static str, fp: &Fingerprint, heir: Option<u32>| Device {
        role,
        label: label(fp),
        fingerprint: fp.to_string().to_lowercase(),
        heir,
    };

    let (config, devices, heir_months, company_cosigner) = if fits {
        let mut devices: Vec<Device> = own_primary
            .iter()
            .map(|fp| device("primary", fp, None))
            .collect();
        let mut seen = own_primary.clone();
        for fp in &backup {
            if !seen.contains(fp) {
                seen.push(*fp);
                devices.push(device("backup", fp, None));
            }
        }
        let mut heir_months = Vec::new();
        for (fp, m) in &heirs {
            if !seen.contains(fp) {
                seen.push(*fp);
                heir_months.push(*m);
                devices.push(device("heir", fp, Some(heir_months.len() as u32)));
            }
        }
        (
            template.unwrap_or("custom"),
            devices,
            heir_months,
            cosigner_on_primary,
        )
    } else {
        let devices = dedup(every_own.into_iter())
            .iter()
            .map(|fp| device("key", fp, None))
            .collect();
        ("custom", devices, Vec::new(), cosigner_anywhere)
    };

    let mut payload = Payload {
        v: 1,
        network: if network == Network::Bitcoin {
            "bitcoin"
        } else {
            "testnet4"
        },
        vault_account: our_account(desc, ours),
        config,
        company_cosigner,
        rescue,
        heir_months,
        devices,
    };
    fit(&mut payload);
    payload
}

/// A key's name on the form, at the least, before devices are left out.
const MIN_LABEL: usize = 8;

/// Talia: under the size the form takes (decided 2026-12-01): the names
/// shorten first, then the last devices go, an heir's wait with its device.
/// The heirs' devices went and their waits stayed.
fn fit(payload: &mut Payload) {
    let mut limit = MAX_LABEL;
    while encode(payload).len() > MAX_PAYLOAD && limit > MIN_LABEL {
        limit = (limit - 4).max(MIN_LABEL);
        for device in &mut payload.devices {
            device.label = device
                .label
                .chars()
                .take(limit)
                .collect::<String>()
                .trim()
                .to_string();
        }
    }
    while encode(payload).len() > MAX_PAYLOAD {
        let Some(device) = payload.devices.pop() else {
            break;
        };
        if let Some(heir) = device.heir {
            payload
                .heir_months
                .truncate(heir.saturating_sub(1) as usize);
        }
    }
}

fn dedup(items: impl Iterator<Item = Fingerprint>) -> Vec<Fingerprint> {
    let mut out = Vec::new();
    for fp in items {
        if !out.contains(&fp) {
            out.push(fp);
        }
    }
    out
}

/// base64url, no padding, of the JSON.
pub fn encode(payload: &Payload) -> String {
    let json = serde_json::to_string(payload).unwrap_or_default();
    URL_SAFE_NO_PAD.encode(json.as_bytes())
}

/// The website's form, in German when the app is, with the payload in the
/// fragment (or the bare form when there is no vault to describe).
pub fn form_url(site: &str, german: bool, payload: Option<&Payload>) -> String {
    let lang = if german { "/de" } else { "" };
    match payload {
        Some(p) => format!("{site}{lang}{FORM_PATH}#{FRAGMENT_KEY}={}", encode(p)),
        None => format!("{site}{lang}{FORM_PATH}"),
    }
}

/// One vault of the Estate Plan list: our account number for it and, where
/// the server names it, its network (decided 2026-12-01).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub account: u64,
    pub network: Option<Network>,
}

/// Talia: a vault's network as the Estate Plan overview names it (decided
/// 2026-12-01).
pub fn overview_network(name: &str) -> Option<Network> {
    match name.trim().to_lowercase().as_str() {
        "mainnet" | "bitcoin" | "main" => Some(Network::Bitcoin),
        "testnet4" | "testnet" => Some(Network::Testnet4),
        _ => None,
    }
}

/// Talia: whether a row of the Estate Plan list is the open vault's
/// (decided 2026-12-01): the same account number on the same network.
/// Testnet4 vault N has account number N as Bitcoin vault N does. A row
/// the server names no network for matches by its number alone, as before:
/// the list holds one network's vaults, Bitcoin's when the client has any,
/// and a server that does not name it yet must not cut a test account off
/// its own rows.
pub fn is_open_vault(row: Row, account: Option<u32>, network: Network) -> bool {
    account.map(u64::from) == Some(row.account) && row.network.is_none_or(|row| row == network)
}

/// The open vault's network, as its payload names it.
fn payload_network(payload: &Payload) -> Network {
    if payload.network == "bitcoin" {
        Network::Bitcoin
    } else {
        Network::Testnet4
    }
}

/// The form for one vault of the Estate Plan list (decided 2026-11-30): its
/// account number in the query, as the website's own dashboard button sends
/// it, so the website picks that vault and does not ask which. The open
/// vault's names and fingerprints come along only when it is that vault,
/// on its network too (decided 2026-12-01).
pub fn vault_form_url(site: &str, german: bool, row: Row, payload: Option<&Payload>) -> String {
    let lang = if german { "/de" } else { "" };
    let fragment = payload
        .filter(|p| is_open_vault(row, p.vault_account, payload_network(p)))
        .map(|p| format!("#{FRAGMENT_KEY}={}", encode(p)))
        .unwrap_or_default();
    let account = row.account;
    format!("{site}{lang}{FORM_PATH}?account={account}{fragment}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use liana::descriptors::LianaPolicy;
    use liana::miniscript::bitcoin::{
        bip32::{DerivationPath, Xpriv, Xpub},
        secp256k1,
    };
    use std::collections::BTreeMap;
    use std::str::FromStr;

    /// A key from a fixed made-up seed at 48'/1'/account'/2'.
    fn key(seed: u8, account: u32) -> (DescriptorPublicKey, Fingerprint) {
        key_on(seed, account, 0)
    }

    /// The same key again on another path: Liana takes a key once per
    /// derivation, so each use has its own `<2n;2n+1>` steps.
    fn key_on(seed: u8, account: u32, n: u32) -> (DescriptorPublicKey, Fingerprint) {
        let secp = secp256k1::Secp256k1::new();
        let master = Xpriv::new_master(Network::Testnet, &[seed; 32]).unwrap();
        let fp = master.fingerprint(&secp);
        let path = DerivationPath::from_str(&format!("m/48'/1'/{account}'/2'")).unwrap();
        let xpub = Xpub::from_priv(&secp, &master.derive_priv(&secp, &path).unwrap());
        let s = format!(
            "[{fp}/48'/1'/{account}'/2']{xpub}/<{};{}>/*",
            2 * n,
            2 * n + 1
        );
        (DescriptorPublicKey::from_str(&s).unwrap(), fp)
    }

    fn vault(primary: PathInfo, recovery: Vec<(u16, PathInfo)>) -> LianaDescriptor {
        let policy =
            LianaPolicy::new(primary, recovery.into_iter().collect::<BTreeMap<_, _>>()).unwrap();
        LianaDescriptor::new(policy)
    }

    fn decode(url_payload: &str) -> serde_json::Value {
        let bytes = URL_SAFE_NO_PAD.decode(url_payload).unwrap();
        serde_json::from_slice(&bytes).unwrap()
    }

    const RESCUE_WAIT: u16 = 65_535;
    const HEIR_WAIT: u16 = 4383 * 12;

    #[test]
    fn a_two_of_three_with_our_cosigner_heir_and_rescue_key() {
        let (a, fa) = key(1, 0);
        let (b, fb) = key(2, 0);
        let (c, fc) = key(3, 1017);
        let (h, fh) = key(4, 0);
        let (r, fr) = key(5, 1017);
        let desc = vault(
            PathInfo::Multi(2, vec![a, b, c]),
            vec![
                (HEIR_WAIT, PathInfo::Single(h)),
                (RESCUE_WAIT, PathInfo::Single(r)),
            ],
        );
        let names = HashMap::from([
            (fa, "My Ledger".to_string()),
            (fb, "My BitBox".to_string()),
            (fc, "21st Capital Co-signer".to_string()),
            (fh, "Heir 1".to_string()),
            (fr, "21st Capital Rescue Key".to_string()),
        ]);
        let ours = OurKeys {
            cosigners: vec![fc],
            rescue: vec![fr],
        };
        let p = payload(&desc, Network::Bitcoin, &names, &ours);
        assert_eq!(p.config, "multi-2-3");
        assert!(p.company_cosigner);
        assert!(p.rescue);
        assert_eq!(p.heir_months, vec![12]);
        assert_eq!(p.vault_account, Some(1017));
        assert_eq!(p.network, "bitcoin");
        let roles: Vec<(&str, &str)> = p
            .devices
            .iter()
            .map(|d| (d.role, d.label.as_str()))
            .collect();
        assert_eq!(
            roles,
            vec![
                ("primary", "My Ledger"),
                ("primary", "My BitBox"),
                ("heir", "Heir key 1"),
            ]
        );
        assert_eq!(p.devices[2].heir, Some(1));
        assert_eq!(p.devices[0].heir, None);
        // Our keys never travel.
        let json = serde_json::to_string(&p).unwrap();
        assert!(!json.contains(&fc.to_string()));
        assert!(!json.contains(&fr.to_string()));
        assert!(!json.contains("21st Capital"));
        assert_eq!(p.devices[0].fingerprint, fa.to_string());
        assert_eq!(p.devices[0].fingerprint.len(), 8);
        assert!(p.devices[0]
            .fingerprint
            .chars()
            .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c)));
    }

    #[test]
    fn a_single_key_with_two_heirs_by_wait() {
        let (a, fa) = key(1, 0);
        let (h1, fh1) = key(4, 0);
        let (h2, fh2) = key(6, 0);
        let desc = vault(
            PathInfo::Single(a),
            vec![
                (65_000, PathInfo::Single(h2)),
                (4383 * 9, PathInfo::Single(h1)),
            ],
        );
        let p = payload(
            &desc,
            Network::Testnet4,
            &HashMap::new(),
            &OurKeys::default(),
        );
        assert_eq!(p.config, "single-1-1");
        assert!(!p.company_cosigner);
        assert!(!p.rescue);
        assert_eq!(p.vault_account, None);
        assert_eq!(p.network, "testnet4");
        assert_eq!(p.heir_months, vec![9, 15]);
        let fps: Vec<&str> = p.devices.iter().map(|d| d.fingerprint.as_str()).collect();
        assert_eq!(fps, vec![fa.to_string(), fh1.to_string(), fh2.to_string()]);
        assert_eq!(p.devices[2].heir, Some(2));
        assert_eq!(p.devices[1].label, "");
    }

    #[test]
    fn a_two_of_two_with_a_backup_key() {
        let (a, fa) = key(1, 0);
        let (b, fb) = key(2, 0);
        let (x, fx) = key(7, 0);
        let (r, fr) = key(5, 1003);
        let desc = vault(
            PathInfo::Multi(2, vec![a, b]),
            vec![
                (
                    4383 * 6,
                    PathInfo::Multi(2, vec![key_on(1, 0, 1).0, key_on(2, 0, 1).0, x]),
                ),
                (RESCUE_WAIT, PathInfo::Single(r)),
            ],
        );
        let ours = OurKeys {
            cosigners: vec![],
            rescue: vec![fr],
        };
        let p = payload(&desc, Network::Bitcoin, &HashMap::new(), &ours);
        assert_eq!(p.config, "multi-2-2");
        assert!(p.rescue);
        assert_eq!(p.vault_account, Some(1003));
        let roles: Vec<(&str, String)> = p
            .devices
            .iter()
            .map(|d| (d.role, d.fingerprint.clone()))
            .collect();
        assert_eq!(
            roles,
            vec![
                ("primary", fa.to_string()),
                ("primary", fb.to_string()),
                ("backup", fx.to_string()),
            ]
        );
        assert!(p.heir_months.is_empty());
    }

    #[test]
    fn a_two_of_two_whose_backup_key_spends_alone() {
        let (a, fa) = key(1, 0);
        let (b, fb) = key(2, 0);
        let (x, fx) = key(7, 0);
        let (h, fh) = key(8, 0);
        let desc = vault(
            PathInfo::Multi(2, vec![a, b]),
            vec![
                (4383 * 4, PathInfo::Single(x)),
                (4383 * 12, PathInfo::Single(h)),
            ],
        );
        let p = payload(
            &desc,
            Network::Bitcoin,
            &HashMap::new(),
            &OurKeys::default(),
        );
        assert_eq!(p.config, "multi-2-2");
        assert_eq!(p.heir_months, vec![12]);
        let roles: Vec<(&str, String, Option<u32>)> = p
            .devices
            .iter()
            .map(|d| (d.role, d.fingerprint.clone(), d.heir))
            .collect();
        assert_eq!(
            roles,
            vec![
                ("primary", fa.to_string(), None),
                ("primary", fb.to_string(), None),
                ("backup", fx.to_string(), None),
                ("heir", fh.to_string(), Some(1)),
            ]
        );
    }

    #[test]
    fn a_vault_no_template_describes_is_custom() {
        let (a, fa) = key(1, 0);
        let (b, fb) = key(2, 0);
        let (c, fc) = key(3, 0);
        let (d, fd) = key(4, 0);
        let (co, fco) = key(9, 1020);
        let desc = vault(
            PathInfo::Multi(3, vec![a, b, c]),
            vec![(
                4383 * 10,
                PathInfo::Multi(2, vec![key_on(3, 0, 1).0, d, co]),
            )],
        );
        let ours = OurKeys {
            cosigners: vec![fco],
            rescue: vec![],
        };
        let p = payload(&desc, Network::Bitcoin, &HashMap::new(), &ours);
        assert_eq!(p.config, "custom");
        // Our co-signer on a later layer counts, as the website's Build your
        // own does.
        assert!(p.company_cosigner);
        assert!(p.heir_months.is_empty());
        assert_eq!(p.vault_account, Some(1020));
        let devices: Vec<(&str, String)> = p
            .devices
            .iter()
            .map(|d| (d.role, d.fingerprint.clone()))
            .collect();
        assert_eq!(
            devices,
            vec![
                ("key", fa.to_string()),
                ("key", fb.to_string()),
                ("key", fc.to_string()),
                ("key", fd.to_string()),
            ]
        );
    }

    #[test]
    fn labels_never_read_as_an_heir_reference() {
        assert_eq!(form_label("Heir 1"), "Heir key 1");
        assert_eq!(form_label("heir  12 Ledger"), "heir key 12 Ledger");
        assert_eq!(form_label("Mum's Heir 2"), "Mum's Heir key 2");
        assert_eq!(form_label("Heir key 1"), "Heir key 1");
        assert_eq!(form_label("Their 2 keys"), "Their 2 keys");
        assert_eq!(form_label("Heirloom 3"), "Heirloom 3");
        assert_eq!(form_label("Heir"), "Heir");
        assert_eq!(form_label("  Trezor  "), "Trezor");
        let long = "Ä".repeat(60);
        assert_eq!(form_label(&long).chars().count(), MAX_LABEL);
    }

    #[test]
    fn a_row_of_the_list_opens_the_form_for_its_own_vault() {
        let (a, _) = key(1, 0);
        let (c, fc) = key(9, 1012);
        let (h, _) = key(4, 0);
        let desc = vault(
            PathInfo::Multi(2, vec![a, c]),
            vec![(HEIR_WAIT, PathInfo::Single(h))],
        );
        let ours = OurKeys {
            cosigners: vec![fc],
            rescue: vec![],
        };
        let p = payload(&desc, Network::Bitcoin, &HashMap::new(), &ours);
        assert_eq!(p.vault_account, Some(1012));
        // The open vault's row: its account and its details.
        let row = |account| Row {
            account,
            network: Some(Network::Bitcoin),
        };
        let url = vault_form_url("https://21stcapital.com", false, row(1012), Some(&p));
        let (head, fragment) = url.split_once("#talia-plan=").unwrap();
        assert_eq!(head, "https://21stcapital.com/inheritance?account=1012");
        assert_eq!(decode(fragment)["vault_account"], 1012);
        // Another vault's row: that vault only, nothing of the open one.
        assert_eq!(
            vault_form_url("https://21stcapital.com", true, row(1015), Some(&p)),
            "https://21stcapital.com/de/inheritance?account=1015"
        );
        // Our fingerprints unknown: the vault still.
        assert_eq!(
            vault_form_url("https://21stcapital.com", false, row(1012), None),
            "https://21stcapital.com/inheritance?account=1012"
        );
    }

    /// Talia: a row of the list is the open vault's only on its network
    /// too (decided 2026-12-01): Testnet4 vault 1012 is not Bitcoin vault
    /// 1012, and its keys never go in that row's form.
    #[test]
    fn a_row_is_the_open_vaults_on_its_network_only() {
        let (a, _) = key(1, 0);
        let (c, fc) = key(9, 1012);
        let (h, _) = key(4, 0);
        let desc = vault(
            PathInfo::Multi(2, vec![a, c]),
            vec![(HEIR_WAIT, PathInfo::Single(h))],
        );
        let ours = OurKeys {
            cosigners: vec![fc],
            rescue: vec![],
        };
        let testnet = payload(&desc, Network::Testnet4, &HashMap::new(), &ours);
        let bitcoin = payload(&desc, Network::Bitcoin, &HashMap::new(), &ours);
        let row = |network| Row {
            account: 1012,
            network,
        };
        let site = "https://21stcapital.com";
        let bare = "https://21stcapital.com/inheritance?account=1012";
        // A Bitcoin row: the Testnet4 vault is not it.
        let bitcoin_row = row(Some(Network::Bitcoin));
        assert_eq!(
            vault_form_url(site, false, bitcoin_row, Some(&testnet)),
            bare
        );
        assert!(!is_open_vault(bitcoin_row, Some(1012), Network::Testnet4));
        assert!(is_open_vault(bitcoin_row, Some(1012), Network::Bitcoin));
        assert!(vault_form_url(site, false, bitcoin_row, Some(&bitcoin)).contains('#'));
        // A row the server names no network for matches by number, on
        // either network, as before the server named it.
        assert!(is_open_vault(row(None), Some(1012), Network::Testnet4));
        assert!(is_open_vault(row(None), Some(1012), Network::Bitcoin));
        assert!(!is_open_vault(row(None), Some(1013), Network::Bitcoin));
        // A Testnet4 row: the Testnet4 vault is.
        let test_row = row(Some(Network::Testnet4));
        assert!(vault_form_url(site, false, test_row, Some(&testnet)).contains('#'));
        assert_eq!(vault_form_url(site, false, test_row, Some(&bitcoin)), bare);
        // The server's names for its networks.
        assert_eq!(overview_network("mainnet"), Some(Network::Bitcoin));
        assert_eq!(overview_network("testnet4"), Some(Network::Testnet4));
        assert_eq!(overview_network("signet"), None);
    }

    #[test]
    fn the_payload_is_base64url_json_in_the_fragment() {
        let (a, fa) = key(1, 0);
        let (h, _) = key(4, 0);
        let desc = vault(PathInfo::Single(a), vec![(HEIR_WAIT, PathInfo::Single(h))]);
        let names = HashMap::from([(fa, "Ledger ü/+?".to_string())]);
        let p = payload(&desc, Network::Bitcoin, &names, &OurKeys::default());
        let url = form_url("https://21stcapital.com", false, Some(&p));
        let (head, fragment) = url.split_once("#talia-plan=").unwrap();
        assert_eq!(head, "https://21stcapital.com/inheritance");
        assert!(fragment
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'));
        let json = decode(fragment);
        assert_eq!(json["v"], 1);
        assert_eq!(json["config"], "single-1-1");
        assert_eq!(json["vault_account"], serde_json::Value::Null);
        assert_eq!(json["devices"][0]["label"], "Ledger ü/+?");
        assert_eq!(json["devices"][0]["heir"], serde_json::Value::Null);
        assert_eq!(json["devices"][1]["heir"], 1);
        assert_eq!(
            form_url("https://21stcapital.com", true, None),
            "https://21stcapital.com/de/inheritance"
        );
    }

    #[test]
    fn a_large_vault_stays_under_two_kilobytes() {
        let keys: Vec<(DescriptorPublicKey, Fingerprint)> = (1..=12).map(|s| key(s, 0)).collect();
        let heirs: Vec<(DescriptorPublicKey, Fingerprint)> = (20..=24).map(|s| key(s, 0)).collect();
        let names: HashMap<Fingerprint, String> = keys
            .iter()
            .chain(heirs.iter())
            .map(|(_, fp)| (*fp, "W".repeat(80)))
            .collect();
        let desc = vault(
            PathInfo::Multi(7, keys.iter().map(|k| k.0.clone()).collect()),
            heirs
                .iter()
                .enumerate()
                .map(|(i, (k, _))| (4383 * (8 + i as u16), PathInfo::Single(k.clone())))
                .collect(),
        );
        let p = payload(&desc, Network::Bitcoin, &names, &OurKeys::default());
        assert!(encode(&p).len() <= MAX_PAYLOAD);
        assert!(!p.devices.is_empty());
        assert!(p
            .devices
            .iter()
            .all(|d| d.label.chars().count() <= MAX_LABEL));
    }

    /// Talia: a payload over the size the form takes shortens the names
    /// first, then leaves out the last devices, an heir's wait with its
    /// device (decided 2026-12-01): the heirs' waits stayed without them.
    #[test]
    fn a_payload_too_large_keeps_each_heirs_wait_with_its_device() {
        let device = |role: &'static str, n: usize, heir: Option<u32>| Device {
            role,
            label: format!("{n:02}").repeat(20),
            fingerprint: format!("{n:08x}"),
            heir,
        };
        let shaped = |keys: usize| Payload {
            v: 1,
            network: "bitcoin",
            vault_account: Some(1012),
            config: "multi-2-3",
            company_cosigner: true,
            rescue: true,
            heir_months: (0..5).map(|i| 8 + i).collect(),
            devices: (0..keys)
                .map(|n| device("primary", n, None))
                .chain((0..5).map(|i| device("heir", keys + i, Some(i as u32 + 1))))
                .collect(),
        };
        // Shorter names are enough: every device stays.
        let mut p = shaped(10);
        assert!(encode(&p).len() > MAX_PAYLOAD);
        fit(&mut p);
        assert!(encode(&p).len() <= MAX_PAYLOAD);
        assert_eq!(p.devices.len(), 15);
        assert_eq!(p.heir_months.len(), 5);
        assert!(p
            .devices
            .iter()
            .all(|d| d.label.chars().count() < MAX_LABEL));
        // Too many even then: the last heirs go with their waits.
        let mut p = shaped(15);
        fit(&mut p);
        assert!(encode(&p).len() <= MAX_PAYLOAD);
        let heirs = p.devices.iter().filter(|d| d.heir.is_some()).count();
        assert!(0 < heirs && heirs < 5, "{}", heirs);
        assert_eq!(
            p.heir_months,
            (0..heirs as u32).map(|i| 8 + i).collect::<Vec<_>>()
        );
        for (i, d) in p.devices.iter().filter(|d| d.heir.is_some()).enumerate() {
            assert_eq!(d.heir, Some(i as u32 + 1));
        }
        assert!(p
            .devices
            .iter()
            .all(|d| d.label.chars().count() >= MIN_LABEL));
    }

    #[test]
    fn waits_round_to_whole_months() {
        assert_eq!(months(4383 * 12), 12);
        assert_eq!(months(4383 * 12 + 2000), 12);
        assert_eq!(months(65_535), 15);
    }
}
