use async_hwi::{DeviceKind, Version};
use liana::miniscript::{
    bitcoin::bip32::{ChildNumber, Fingerprint},
    descriptor::DescriptorPublicKey,
};

use crate::{
    app::settings::ProviderKey,
    hw::{
        is_compatible_with_tapminiscript, is_known_incompatible_with_tapminiscript,
        min_taproot_version,
    },
    t,
};
use liana_connect::keys::api::KeyKind;

/// Whether to enable cosigner keys on all paths (excluding safety net paths).
const ENABLE_COSIGNER_KEYS: bool = true;

/// The source of a descriptor public key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeySource {
    /// A hardware signing device with the given kind and version.
    Device(DeviceKind, Option<Version>),
    /// A hot signer on the user's computer.
    HotSigner,
    /// A manually inserted xpub.
    Manual,
    /// A token for a key with the given kind.
    Token(KeyKind, ProviderKey),
}

impl KeySource {
    pub fn device_kind(&self) -> Option<&DeviceKind> {
        if let KeySource::Device(ref device_kind, _) = self {
            Some(device_kind)
        } else {
            None
        }
    }

    pub fn device_version(&self) -> Option<&Version> {
        if let KeySource::Device(_, ref version) = self {
            version.as_ref()
        } else {
            None
        }
    }

    pub fn is_compatible_taproot(&self) -> bool {
        if let KeySource::Device(ref device_kind, ref version) = self {
            is_compatible_with_tapminiscript(device_kind, version.as_ref())
        } else {
            true
        }
    }

    /// Why this key cannot sign a taproot descriptor: either its firmware is
    /// too old, or its kind will never support tapminiscript.
    pub fn taproot_warning(&self) -> Option<String> {
        let KeySource::Device(device_kind, version) = self else {
            return None;
        };
        // Talia: said only of a device known not to (decided 2026-11-30).
        if !is_known_incompatible_with_tapminiscript(device_kind, version.as_ref()) {
            // Talia: a device whose version was not read is not taken for a
            // Taproot vault either, and the slot says why (decided
            // 2026-12-01): Next stayed off with no word.
            return (!self.is_compatible_taproot()).then(|| t!("hw-taproot-version-unknown"));
        }
        Some(match min_taproot_version(device_kind) {
            Some(required) => t!(
                "hw-taproot-firmware-outdated",
                version = required.to_string()
            ),
            None => t!("hw-no-taproot-miniscript"),
        })
    }

    /// For a key whose device we cannot inspect, the taproot support we have to
    /// take on trust, as a note.
    pub fn taproot_note(&self) -> Option<String> {
        matches!(self, KeySource::Manual).then(|| t!("installer-manual-xpub-taproot-note"))
    }

    pub fn is_manual(&self) -> bool {
        matches!(self, KeySource::Manual)
    }

    pub fn is_token(&self) -> bool {
        matches!(self, KeySource::Token(_, _))
    }

    pub fn kind(&self) -> KeySourceKind {
        match self {
            Self::Device(_, _) => KeySourceKind::Device,
            Self::HotSigner => KeySourceKind::HotSigner,
            Self::Manual => KeySourceKind::Manual,
            Self::Token(kind, _) => KeySourceKind::Token(*kind),
        }
    }

    pub fn token(&self) -> Option<&String> {
        if let KeySource::Token(_, ProviderKey { token, .. }) = self {
            Some(token)
        } else {
            None
        }
    }

    pub fn provider_key(&self) -> Option<ProviderKey> {
        if let KeySource::Token(_, provider_key) = self {
            Some(provider_key.clone())
        } else {
            None
        }
    }

    pub fn provider_key_kind(&self) -> Option<KeyKind> {
        if let KeySource::Token(key_kind, _) = self {
            Some(*key_kind)
        } else {
            None
        }
    }
}

/// The kind of `KeySource`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Copy)]
pub enum KeySourceKind {
    /// A hardware signing device.
    Device,
    /// A hot signer.
    HotSigner,
    /// A manually inserted xpub.
    Manual,
    /// A token for a key with the given kind.
    Token(KeyKind),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Key {
    pub source: KeySource,
    pub name: String,
    pub fingerprint: Fingerprint,
    pub key: DescriptorPublicKey,
    pub account: Option<ChildNumber>,
}

/// The fewest signatures a path of `keys` keys may ask for. It is 1, or 2 on
/// a path holding 21st Capital's co-signer, which never signs alone (decided
/// 2026-11-15), and never more than the path has keys.
pub fn min_threshold(holds_our_cosigner: bool, keys: usize) -> usize {
    let min = if holds_our_cosigner { 2 } else { 1 };
    min.min(keys.max(1))
}

pub struct Path {
    pub keys: Vec<Option<Key>>,
    pub threshold: usize,
    pub sequence: PathSequence,
    pub warning: Option<PathWarning>,
}

impl Path {
    pub fn new(kind: PathKind) -> Self {
        let sequence = match kind {
            PathKind::Primary => PathSequence::Primary,
            PathKind::Recovery => PathSequence::Recovery(52_596), // displays "1y" in GUI
            PathKind::SafetyNet => PathSequence::SafetyNet,
        };
        Self {
            keys: vec![None],
            threshold: 1,
            sequence,
            warning: None,
        }
    }

    pub fn new_primary_path() -> Self {
        Self::new(PathKind::Primary)
    }

    pub fn new_recovery_path() -> Self {
        Self::new(PathKind::Recovery)
    }

    pub fn new_safety_net_path() -> Self {
        Self::new(PathKind::SafetyNet)
    }

    pub fn with_n_keys(mut self, n: usize) -> Self {
        self.keys = Vec::new();
        for _i in 0..n {
            self.keys.push(None);
        }
        self
    }

    pub fn with_threshold(mut self, t: usize) -> Self {
        self.threshold = if t > self.keys.len() {
            self.keys.len()
        } else {
            t
        };
        self
    }

    pub fn kind(&self) -> PathKind {
        self.sequence.path_kind()
    }

    pub fn valid(&self) -> bool {
        !self.keys.is_empty() && !self.keys.iter().any(|k| k.is_none()) && self.warning.is_none()
    }
}

/// The kind of spending path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathKind {
    Primary,
    Recovery,
    SafetyNet,
}

impl PathKind {
    /// Whether a key with the given `KeySourceKind` can be chosen for this `PathKind`.
    pub fn can_choose_key_source_kind(&self, source_kind: &KeySourceKind) -> bool {
        match (self, source_kind) {
            // Talia Desktop: Liana's Safety Net path (65535 blocks) holds the
            // 21st Capital Rescue Key, an extended public key fetched from our
            // website or pasted from it (decided 2026-11-15). Never a signing
            // device, hot key or provider token.
            (Self::SafetyNet, KeySourceKind::Manual) => true,
            (Self::SafetyNet, _) => false,
            // Safety net keys cannot be used in any other path kind.
            (_, KeySourceKind::Token(KeyKind::SafetyNet)) => false,
            // Enable/disable cosigner keys.
            (_, KeySourceKind::Token(KeyKind::Cosigner)) => ENABLE_COSIGNER_KEYS,
            _ => true,
        }
    }
}

/// The sequence of a spending path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathSequence {
    Primary,
    Recovery(u16), // this excludes zero, but we don't enforce it here.
    SafetyNet,
}

impl PathSequence {
    pub fn as_u16(&self) -> u16 {
        match self {
            Self::Primary => 0,
            Self::Recovery(s) => *s,
            Self::SafetyNet => u16::MAX,
        }
    }

    pub fn path_kind(&self) -> PathKind {
        match self {
            Self::Primary => PathKind::Primary,
            Self::Recovery(_) => PathKind::Recovery,
            Self::SafetyNet => PathKind::SafetyNet,
        }
    }
}

impl From<PathSequence> for PathKind {
    fn from(value: PathSequence) -> Self {
        value.path_kind()
    }
}

/// A path warning.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathWarning {
    DuplicateSequence,
    OnlyCosignerKeys,
    KeySourceKindDisallowed,
    /// Talia Desktop: the 21st Capital co-signer could sign this path alone.
    OurCosignerAlone,
}

impl PathWarning {
    pub fn message(&self) -> String {
        match self {
            Self::DuplicateSequence => t!("installer-path-duplicate-sequence"),
            Self::OnlyCosignerKeys => t!("installer-path-only-cosigner-keys"),
            Self::KeySourceKindDisallowed => t!("installer-path-key-source-disallowed"),
            Self::OurCosignerAlone => t!("installer-talia-cosigner-alone"),
        }
        .to_string()
    }
}
