//! The "new version available" notice (decided 2026-11-30).
//!
//! Once a day Talia Desktop downloads one small file from the latest GitHub
//! release: a Bitcoin signed message that reads "Talia Desktop <version>".
//! The notice shows only when
//!
//! - the signature comes from one of [`SIGNING_ADDRESSES`], keys that are kept
//!   offline on a signing device and never on a server, and
//! - the signed version is newer than the running one.
//!
//! A server that has been broken into can therefore hide the notice, never
//! fake it. The link behind the notice is written here, never read from the
//! file, and the app downloads and installs nothing: a click opens our download
//! page in the browser, as a visit to the website would.
//!
//! The request carries nothing about the person: no version, no identifier, no
//! cookie, no user agent. It can be switched off in Settings.

use std::convert::TryFrom;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use bitcoin::{
    secp256k1::Secp256k1,
    sign_message::{signed_msg_hash, MessageSignature},
    Address, CompressedPublicKey, Network,
};

/// The notice of the release GitHub marks as latest. While that release has
/// no notice file GitHub answers 404 and nothing is shown.
pub const NOTICE_URL: &str =
    "https://github.com/21st-Capital/talia-desktop/releases/latest/download/talia-desktop-version.txt";

/// Name of the file to attach to each release.
pub const NOTICE_FILE_NAME: &str = "talia-desktop-version.txt";

/// Only these keys may announce a version, each the first native segwit
/// address ([`SIGNING_PATH`]) of a seed used for nothing else and kept on a
/// signing device.
pub const SIGNING_ADDRESSES: &[&str] = &[
    // Main key (made 2026-11-30).
    "bc1qgt6yez0v98x4v5ncpadw0zmxlw4grmk0st3r7t",
];

/// Where the keys above sign, on the signing device.
pub const SIGNING_PATH: &str = "m/84h/0h/0h/0/0";

/// Every signed message is this prefix followed by the version.
pub const MESSAGE_PREFIX: &str = "Talia Desktop ";

const MESSAGE_HEADER: &str = "-----BEGIN BITCOIN SIGNED MESSAGE-----";
const SIGNATURE_HEADER: &str = "-----BEGIN BITCOIN SIGNATURE-----";
const SIGNATURE_FOOTER: &str = "-----END BITCOIN SIGNATURE-----";

/// A real notice is about 230 bytes.
const MAX_NOTICE_BYTES: usize = 2048;
const TIMEOUT: Duration = Duration::from_secs(20);
const MAX_REDIRECTS: usize = 5;

/// After an answer, ask again a day later; after a failure, an hour later.
pub const CHECK_EVERY: Duration = Duration::from_secs(24 * 60 * 60);
pub const RETRY_AFTER: Duration = Duration::from_secs(60 * 60);

/// Talia: the first look waits for the window to be up, then this long, so
/// nothing is asked before the person sees the app and its switch in
/// Settings (decided 2026-12-01).
pub const FIRST_CHECK_AFTER_WINDOW: Duration = Duration::from_secs(30);

/// Whether to look for a new version now: switched on, not already looking,
/// and the time set for the next look has come. No time is set until the
/// window is up.
pub fn check_due(
    enabled: bool,
    running: bool,
    next: Option<std::time::Instant>,
    now: std::time::Instant,
) -> bool {
    enabled && !running && next.is_some_and(|at| now >= at)
}

/// The download page the notice opens. Never taken from the notice file.
pub fn download_page(german: bool) -> &'static str {
    if german {
        "https://21stcapital.com/de/app"
    } else {
        "https://21stcapital.com/app"
    }
}

static ENABLED: AtomicBool = AtomicBool::new(true);

/// Whether the person lets Talia Desktop look for new versions (Settings).
pub fn is_enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

pub fn set_enabled(enabled: bool) {
    ENABLED.store(enabled, Ordering::Relaxed);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl Version {
    /// "16.4" or "16.4.1": two or three groups of at most four digits.
    pub fn parse(s: &str) -> Option<Version> {
        let parts: Vec<&str> = s.split('.').collect();
        if !(2..=3).contains(&parts.len()) {
            return None;
        }
        let mut numbers = [0u32; 3];
        for (i, part) in parts.iter().enumerate() {
            if part.is_empty() || part.len() > 4 || !part.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            numbers[i] = part.parse().ok()?;
        }
        Some(Version {
            major: numbers[0],
            minor: numbers[1],
            patch: numbers[2],
        })
    }

    /// The version of this build.
    pub fn running() -> Version {
        Version::parse(env!("CARGO_PKG_VERSION")).expect("package version is major.minor.patch")
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.patch == 0 {
            write!(f, "{}.{}", self.major, self.minor)
        } else {
            write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoticeError {
    Download(String),
    TooLarge,
    Layout,
    Message,
    UnknownKey,
    Signature,
    WrongKey,
}

impl std::fmt::Display for NoticeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Download(e) => write!(f, "download failed: {e}"),
            Self::TooLarge => write!(f, "notice is too large"),
            Self::Layout => write!(f, "notice is not a Bitcoin signed message"),
            Self::Message => write!(f, "signed text is not \"{MESSAGE_PREFIX}<version>\""),
            Self::UnknownKey => write!(f, "notice names an address that may not sign"),
            Self::Signature => write!(f, "signature cannot be read"),
            Self::WrongKey => write!(f, "signature is not from the named address"),
        }
    }
}

/// Checks a notice file against `allowed` addresses and returns the version
/// it announces.
///
/// The file is the standard Bitcoin signed message layout, which a Krux
/// writes to its SD card and Sparrow or Electrum can verify:
///
/// ```text
/// -----BEGIN BITCOIN SIGNED MESSAGE-----
/// Talia Desktop 16.4
/// -----BEGIN BITCOIN SIGNATURE-----
/// bc1q...
/// H...=
/// -----END BITCOIN SIGNATURE-----
/// ```
pub fn verify(text: &str, allowed: &[&str]) -> Result<Version, NoticeError> {
    if text.len() > MAX_NOTICE_BYTES {
        return Err(NoticeError::TooLarge);
    }
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let [header, message, sig_header, address, signature, footer] = lines[..] else {
        return Err(NoticeError::Layout);
    };
    if header != MESSAGE_HEADER || sig_header != SIGNATURE_HEADER || footer != SIGNATURE_FOOTER {
        return Err(NoticeError::Layout);
    }

    let version = message
        .strip_prefix(MESSAGE_PREFIX)
        .and_then(Version::parse)
        .ok_or(NoticeError::Message)?;

    if !allowed.iter().any(|a| a.eq_ignore_ascii_case(address)) {
        return Err(NoticeError::UnknownKey);
    }

    let signature = MessageSignature::from_base64(signature).map_err(|_| NoticeError::Signature)?;
    if !signature.compressed {
        return Err(NoticeError::Signature);
    }
    let pubkey = signature
        .recover_pubkey(&Secp256k1::verification_only(), signed_msg_hash(message))
        .map_err(|_| NoticeError::Signature)?;
    let pubkey = CompressedPublicKey::try_from(pubkey).map_err(|_| NoticeError::Signature)?;
    let signer = Address::p2wpkh(&pubkey, Network::Bitcoin).to_string();
    if !signer.eq_ignore_ascii_case(address) {
        return Err(NoticeError::WrongKey);
    }
    Ok(version)
}

/// The version to announce, if the latest release carries a valid notice for
/// a version newer than this one.
pub async fn fetch_newer() -> Result<Option<Version>, NoticeError> {
    let text = match fetch_text().await? {
        Some(text) => text,
        None => return Ok(None),
    };
    let version = verify(&text, SIGNING_ADDRESSES)?;
    Ok((version > Version::running()).then_some(version))
}

async fn fetch_text() -> Result<Option<String>, NoticeError> {
    // Testing aid in debug builds only: read the notice from a local file.
    #[cfg(debug_assertions)]
    if let Ok(path) = std::env::var("TALIA_UPDATE_NOTICE_FILE") {
        return std::fs::read_to_string(path)
            .map(Some)
            .map_err(|e| NoticeError::Download(e.to_string()));
    }

    let download = |e: reqwest::Error| NoticeError::Download(e.to_string());
    let client = reqwest::Client::builder()
        .timeout(TIMEOUT)
        .https_only(true)
        // GitHub sends the latest release's file through a redirect to its
        // file storage. Follow only https, a few times.
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= MAX_REDIRECTS || attempt.url().scheme() != "https" {
                attempt.stop()
            } else {
                attempt.follow()
            }
        }))
        .build()
        .map_err(download)?;

    let mut response = client.get(NOTICE_URL).send().await.map_err(download)?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        // The latest release has no notice: nothing to announce.
        return Ok(None);
    }
    if !response.status().is_success() {
        return Err(NoticeError::Download(response.status().to_string()));
    }
    if response
        .content_length()
        .is_some_and(|len| len > MAX_NOTICE_BYTES as u64)
    {
        return Err(NoticeError::TooLarge);
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(download)? {
        body.extend_from_slice(&chunk);
        if body.len() > MAX_NOTICE_BYTES {
            return Err(NoticeError::TooLarge);
        }
    }
    String::from_utf8(body)
        .map(Some)
        .map_err(|_| NoticeError::Layout)
}

/// The notice file for `version`, from the address and base64 signature the
/// signing device showed. Used by the release helper.
pub fn notice_file(version: &str, address: &str, signature: &str) -> String {
    format!(
        "{MESSAGE_HEADER}\n{MESSAGE_PREFIX}{version}\n{SIGNATURE_HEADER}\n{address}\n{signature}\n{SIGNATURE_FOOTER}\n"
    )
}

/// What to show the signing device: a Krux scans this QR text, shows the
/// message and the address, and signs at that address.
pub fn signing_request(version: &str) -> String {
    format!("signmessage {SIGNING_PATH} ascii:{MESSAGE_PREFIX}{version}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_look_waits_for_the_window() {
        let now = std::time::Instant::now();
        // No window yet: never.
        assert!(!check_due(true, false, None, now));
        let first = now + FIRST_CHECK_AFTER_WINDOW;
        assert!(!check_due(true, false, Some(first), now));
        assert!(check_due(true, false, Some(first), first));
        // Switched off, or already looking: not now.
        assert!(!check_due(false, false, Some(first), first));
        assert!(!check_due(true, true, Some(first), first));
    }
    use bitcoin::secp256k1::{Message, SecretKey};

    /// A throwaway key for the tests, never used to sign a real notice.
    fn test_key(byte: u8) -> (SecretKey, String) {
        let secp = Secp256k1::new();
        let sk = SecretKey::from_slice(&[byte; 32]).unwrap();
        let pk = CompressedPublicKey(sk.public_key(&secp));
        (sk, Address::p2wpkh(&pk, Network::Bitcoin).to_string())
    }

    /// Signs the way a Krux does: header byte 27 + recovery id + 4.
    fn sign(sk: &SecretKey, message: &str) -> String {
        let secp = Secp256k1::new();
        let hash = signed_msg_hash(message);
        let sig = secp.sign_ecdsa_recoverable(&Message::from_digest(hash.to_byte_array()), sk);
        MessageSignature::new(sig, true).to_base64()
    }

    use bitcoin::hashes::Hash;

    fn notice(sk: &SecretKey, address: &str, version: &str) -> String {
        notice_file(
            version,
            address,
            &sign(sk, &format!("{MESSAGE_PREFIX}{version}")),
        )
    }

    #[test]
    fn accepts_a_notice_from_an_allowed_key() {
        let (sk, addr) = test_key(7);
        let text = notice(&sk, &addr, "16.4");
        assert_eq!(
            verify(&text, &[&addr]),
            Ok(Version {
                major: 16,
                minor: 4,
                patch: 0
            })
        );
        // Windows line endings and blank lines change nothing.
        let crlf = text.replace('\n', "\r\n\r\n");
        assert!(verify(&crlf, &[&addr]).is_ok());
    }

    /// Signed with embit, the library Krux runs, the way Krux's "Sign >
    /// Message" signs at an address, with the public test seed "abandon x11
    /// about" at m/84h/0h/0h/0/0 (BIP84's first test vector address).
    #[test]
    fn accepts_a_notice_signed_like_a_krux() {
        let address = "bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu";
        let text = notice_file(
            "16.4",
            address,
            "H/dtgZFLb/URBzN0VGaO5TA9GI+arT+Yt/arck2X4Z/DKmuRiXGgNPffjDLt1QbzBpS4BDHRIIbuSwaCb4eV9Hc=",
        );
        assert_eq!(
            verify(&text, &[address]),
            Ok(Version {
                major: 16,
                minor: 4,
                patch: 0
            })
        );
        // The test seed is public: it is not, and must never be, a signing key.
        assert!(!SIGNING_ADDRESSES.contains(&address));
    }

    /// The first real notice, signed on a Krux with the main key.
    #[test]
    fn accepts_the_real_16_4_notice() {
        let text = notice_file(
            "16.4",
            "bc1qgt6yez0v98x4v5ncpadw0zmxlw4grmk0st3r7t",
            "IB6QH+jkIiiVKFYJ5PTgBWcRdA//b/HyPZgX1H4FJ3wweVis0vYzTioYNLvL9XH+4xQlACMyZMmM+TDos9NrD9Y=",
        );
        assert_eq!(
            verify(&text, SIGNING_ADDRESSES),
            Ok(Version {
                major: 16,
                minor: 4,
                patch: 0
            })
        );
        // The same signature does not carry over to another version.
        let other = text.replace("Desktop 16.4", "Desktop 16.5");
        assert!(verify(&other, SIGNING_ADDRESSES).is_err());
    }

    #[test]
    fn accepts_any_of_several_keys() {
        let (sk_main, main) = test_key(7);
        let (sk_backup, backup) = test_key(8);
        let allowed = [main.as_str(), backup.as_str()];
        assert!(verify(&notice(&sk_main, &main, "16.4"), &allowed).is_ok());
        assert!(verify(&notice(&sk_backup, &backup, "16.4.1"), &allowed).is_ok());
    }

    #[test]
    fn refuses_a_key_that_is_not_allowed() {
        let (sk, addr) = test_key(7);
        let (_, other) = test_key(8);
        assert_eq!(
            verify(&notice(&sk, &addr, "16.4"), &[&other]),
            Err(NoticeError::UnknownKey)
        );
        // No addresses at all: nothing is ever shown.
        assert_eq!(
            verify(&notice(&sk, &addr, "16.4"), &[]),
            Err(NoticeError::UnknownKey)
        );
    }

    #[test]
    fn refuses_an_allowed_address_with_someone_elses_signature() {
        let (_, allowed) = test_key(7);
        let (sk_attacker, _) = test_key(9);
        let text = notice(&sk_attacker, &allowed, "16.4");
        assert_eq!(verify(&text, &[&allowed]), Err(NoticeError::WrongKey));
    }

    #[test]
    fn refuses_a_changed_version() {
        let (sk, addr) = test_key(7);
        let text = notice(&sk, &addr, "16.4").replace("Desktop 16.4", "Desktop 99.0");
        assert!(matches!(
            verify(&text, &[&addr]),
            Err(NoticeError::WrongKey | NoticeError::Signature)
        ));
    }

    #[test]
    fn refuses_other_texts_and_layouts() {
        let (sk, addr) = test_key(7);
        let sig = sign(&sk, "Talia Desktop 16.4 https://evil.example");
        let text = format!(
            "{MESSAGE_HEADER}\nTalia Desktop 16.4 https://evil.example\n{SIGNATURE_HEADER}\n{addr}\n{sig}\n{SIGNATURE_FOOTER}\n"
        );
        assert_eq!(verify(&text, &[&addr]), Err(NoticeError::Message));

        let sig = sign(&sk, "Liana 16.4");
        let text = format!(
            "{MESSAGE_HEADER}\nLiana 16.4\n{SIGNATURE_HEADER}\n{addr}\n{sig}\n{SIGNATURE_FOOTER}\n"
        );
        assert_eq!(verify(&text, &[&addr]), Err(NoticeError::Message));

        let good = notice(&sk, &addr, "16.4");
        let extra_line = good.replace(SIGNATURE_FOOTER, &format!("{SIGNATURE_FOOTER}\nmore"));
        assert_eq!(verify(&extra_line, &[&addr]), Err(NoticeError::Layout));
        assert_eq!(verify("", &[&addr]), Err(NoticeError::Layout));
        let huge = format!("{good}{}", " ".repeat(MAX_NOTICE_BYTES));
        assert_eq!(verify(&huge, &[&addr]), Err(NoticeError::TooLarge));
        let bad_sig = good.replace(&sign(&sk, "Talia Desktop 16.4"), "AAAA");
        assert_eq!(verify(&bad_sig, &[&addr]), Err(NoticeError::Signature));
    }

    #[test]
    fn versions() {
        assert_eq!(
            Version::parse("16.4"),
            Some(Version {
                major: 16,
                minor: 4,
                patch: 0
            })
        );
        assert_eq!(
            Version::parse("16.4.2"),
            Some(Version {
                major: 16,
                minor: 4,
                patch: 2
            })
        );
        for bad in [
            "16", "16.4.2.1", "16.", ".4", "16.x", "+16.4", "16.4 ", "16.04000", "",
        ] {
            assert_eq!(Version::parse(bad), None, "{bad}");
        }
        assert!(Version::parse("16.10").unwrap() > Version::parse("16.9").unwrap());
        assert!(Version::parse("16.4.1").unwrap() > Version::parse("16.4").unwrap());
        assert!(Version::parse("17.0").unwrap() > Version::parse("16.99.9").unwrap());
        assert_eq!(Version::parse("16.4").unwrap().to_string(), "16.4");
        assert_eq!(Version::parse("16.4.1").unwrap().to_string(), "16.4.1");
        let _ = Version::running();
    }

    /// Asks GitHub for real (network): `cargo test -- --ignored live_github`.
    #[tokio::test]
    #[ignore]
    async fn live_github() {
        let _ = rustls::crypto::ring::default_provider().install_default();
        // A release without a notice answers 404, which is "nothing to show".
        let res = fetch_newer().await;
        assert!(res.is_ok(), "{:?}", res);
        println!("latest release says: {res:?}");
    }

    #[test]
    fn links_are_fixed() {
        assert_eq!(download_page(false), "https://21stcapital.com/app");
        assert_eq!(download_page(true), "https://21stcapital.com/de/app");
        assert!(NOTICE_URL.starts_with("https://github.com/21st-Capital/talia-desktop/"));
        assert!(NOTICE_URL.ends_with(NOTICE_FILE_NAME));
    }

    #[test]
    fn signing_request_is_what_a_krux_reads() {
        assert_eq!(
            signing_request("16.4"),
            "signmessage m/84h/0h/0h/0/0 ascii:Talia Desktop 16.4"
        );
    }

    #[test]
    fn signing_addresses_are_mainnet_segwit() {
        for a in SIGNING_ADDRESSES {
            let parsed: Address<bitcoin::address::NetworkUnchecked> = a.parse().unwrap();
            let parsed = parsed.require_network(Network::Bitcoin).unwrap();
            assert_eq!(
                parsed.address_type(),
                Some(bitcoin::AddressType::P2wpkh),
                "{a}"
            );
        }
    }
}
