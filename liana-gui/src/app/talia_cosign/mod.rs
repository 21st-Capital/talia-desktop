//! "Ask 21st Capital to co-sign" (decided 2026-11-28).
//!
//! A spend from a vault with a 21st Capital co-signer goes to our website
//! instead of by email: the app cuts the PSBT down to the co-signing request
//! ([`trim`], nothing else leaves the computer), sends it to our backend, which
//! checks it (inside what we co-sign, cut down, signed by the client first)
//! and answers a one-time token, and opens our website with the token in the
//! address's fragment, which no server receives. On the website the client
//! signs in, checks the transaction, pays the co-signing fee if one is due and
//! confirms with their authenticator code. Our signed file comes back by email
//! and is imported on this screen with Import, as any signed PSBT.
//!
//! Nothing of Liana's own logic changes: no descriptor, signing, spend or
//! daemon code. The screen gains one button and one modal.

pub mod requested;
pub mod trim;

use std::{str::FromStr, sync::RwLock, time::Duration};

use iced::{Subscription, Task};
use liana::miniscript::bitcoin::{bip32::Fingerprint, psbt::Psbt};
use liana_i18n::SupportedLocale;
use liana_ui::{
    component::{dialog, text::new},
    theme,
    widget::{modal, Element},
};
use serde::Deserialize;

use crate::{
    app::{message::Message, view},
    installer::talia_keys::{Endpoints, HandoffError},
    services::http::{json_capped, read_capped, server_words, MAX_ANSWER_BYTES},
    t,
};

/// The backend's address for this flow: GET our co-signer fingerprints,
/// POST a request.
const API_PATH: &str = "/api/vaults/desktop-cosign/";
/// The website's page that takes over.
const SITE_PATH: &str = "/desktop/cosign";
const TIMEOUT: Duration = Duration::from_secs(30);

/// Our co-signer fingerprints, once fetched in this run.
static COSIGNERS: RwLock<Option<Vec<Fingerprint>>> = RwLock::new(None);
/// Our Rescue Key fingerprints, once known in this run (decided 2026-11-29):
/// the backend's own list when it sends one, otherwise every key we issued
/// (the public known-fingerprints list) that is not a co-signer.
static RESCUE_KEYS: RwLock<Option<Vec<Fingerprint>>> = RwLock::new(None);
/// The public list of every key 21st Capital issued, co-signer and rescue.
const KNOWN_PATH: &str = "/api/vaults/known-fingerprints/";

/// What the screen's buttons ask for.
#[derive(Debug, Clone)]
pub enum Action {
    Ask,
    OpenAgain,
    Close,
}

/// What comes back from the network.
#[derive(Debug)]
pub enum Event {
    /// The fingerprint list was fetched (or not); the screen draws again.
    Cosigners,
    /// The request was sent: the website's address, or why not.
    Sent(Result<String, CosignError>),
}

/// Why the request did not reach the website.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CosignError {
    /// An override of the website or backend address is not an https address.
    BadSetting(&'static str),
    /// The transaction names none of our co-signer keys.
    NoCosigner,
    /// The request could not be cut down, or the backend found it was not.
    NotPrepared,
    /// The client's own signature is not on it yet.
    ClientNotSigned,
    /// Outside what 21st Capital co-signs.
    Outside,
    TooMany,
    Unreachable,
    /// A refusal this version does not know, in the backend's own words.
    Server(String),
}

impl CosignError {
    /// What the client reads.
    pub fn message(&self) -> String {
        match self {
            Self::BadSetting(name) => t!("installer-talia-keys-bad-setting", name = *name),
            Self::NoCosigner => t!("psbt-talia-cosign-no-cosigner"),
            Self::NotPrepared => t!("psbt-talia-cosign-not-prepared"),
            Self::ClientNotSigned => t!("psbt-talia-cosign-client-not-signed"),
            Self::Outside => t!("psbt-talia-cosign-outside"),
            Self::TooMany => t!("psbt-talia-cosign-too-many"),
            Self::Unreachable => t!("installer-talia-keys-unreachable"),
            Self::Server(message) => message.clone(),
        }
    }
}

fn cached() -> Option<Vec<Fingerprint>> {
    COSIGNERS.read().ok().and_then(|c| c.clone())
}

/// Talia: our keys as last fetched, kept on this computer, so a draft's page
/// knows them from its first frame (decided 2026-12-01). Until the fetch
/// answered, our co-signer read as the client's own key, with its "Sign",
/// for a moment. Public fingerprints only. The list is still fetched once
/// in each run, and the file follows it.
const KEPT_FILE: &str = "talia-21c-keys.json";
static KEPT_PATH: RwLock<Option<std::path::PathBuf>> = RwLock::new(None);
/// Whether this run has fetched the list (the kept one may be old).
static FETCHED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[derive(serde::Serialize, Deserialize)]
struct Kept {
    cosigners: Vec<String>,
    #[serde(default)]
    rescue: Option<Vec<String>>,
}

/// Reads the kept list into this run, unless the run already has one.
pub fn load_kept(datadir: &crate::dir::LianaDirectory) {
    let path = datadir.path().join(KEPT_FILE);
    if let Ok(mut kept) = KEPT_PATH.write() {
        *kept = Some(path.clone());
    }
    if cached().is_some() {
        return;
    }
    let Some(kept) = std::fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str::<Kept>(&text).ok())
    else {
        return;
    };
    remember_in_run(
        parse_fingerprints(&kept.cosigners),
        kept.rescue.as_deref().map(parse_fingerprints),
    );
}

fn keep(cosigners: &[Fingerprint], rescue: Option<&[Fingerprint]>) {
    let Some(path) = KEPT_PATH.read().ok().and_then(|p| p.clone()) else {
        return;
    };
    let words = |fps: &[Fingerprint]| fps.iter().map(|fp| fp.to_string()).collect();
    let kept = Kept {
        cosigners: words(cosigners),
        rescue: rescue.map(words),
    };
    if let Ok(text) = serde_json::to_string(&kept) {
        if let Err(e) = std::fs::write(&path, text) {
            tracing::warn!("21st Capital key list not kept: {e}");
        }
    }
}

fn endpoints() -> Result<Endpoints, CosignError> {
    Endpoints::from_env().map_err(|e| match e {
        HandoffError::BadSetting(name) => CosignError::BadSetting(name),
        _ => CosignError::Unreachable,
    })
}

fn client() -> Option<reqwest::Client> {
    reqwest::Client::builder()
        .timeout(TIMEOUT)
        // Our backend's one address, never elsewhere.
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .ok()
}

#[derive(Deserialize)]
struct FingerprintsAnswer {
    cosigner_fingerprints: Vec<String>,
    #[serde(default)]
    rescue_fingerprints: Option<Vec<String>>,
}

#[derive(Deserialize)]
struct KnownAnswer {
    fingerprints: Vec<String>,
}

fn parse_fingerprints(list: &[String]) -> Vec<Fingerprint> {
    list.iter()
        .filter_map(|f| Fingerprint::from_str(f).ok())
        .collect()
}

/// Our Rescue Key fingerprints: the backend's list, or, from a backend that
/// sends none, every key we issued that is not a co-signer.
fn rescue_keys_of(
    rescue: Option<Vec<Fingerprint>>,
    known: Option<Vec<Fingerprint>>,
    cosigners: &[Fingerprint],
) -> Option<Vec<Fingerprint>> {
    rescue.or_else(|| {
        known.map(|known| {
            known
                .into_iter()
                .filter(|fp| !cosigners.contains(fp))
                .collect()
        })
    })
}

async fn fetch_known(client: &reqwest::Client, api: &str) -> Option<Vec<Fingerprint>> {
    let response = client
        .get(format!("{api}{KNOWN_PATH}"))
        .send()
        .await
        .map_err(|e| tracing::warn!("21st Capital key list: {e}"))
        .ok()?;
    if !response.status().is_success() {
        tracing::warn!("21st Capital key list answered {}", response.status());
        return None;
    }
    let answer: KnownAnswer = json_capped(response, MAX_ANSWER_BYTES).await?;
    Some(parse_fingerprints(&answer.fingerprints))
}

/// Our co-signer and Rescue Key fingerprints as known in this run: `None`
/// until the co-signer list arrived; the rescue list may still be unknown.
pub fn our_keys() -> Option<(Vec<Fingerprint>, Option<Vec<Fingerprint>>)> {
    let cosigners = cached()?;
    let rescue = RESCUE_KEYS.read().ok().and_then(|r| r.clone());
    Some((cosigners, rescue))
}

/// Talia: our keys, without any the vault knows as the client's (decided
/// 2026-12-01). A list from our server, or the one kept from it, never takes
/// a client's key away: a key with a signing device recorded for it,
/// registered on one, or with a way of signing kept for it keeps its Sign.
pub fn our_keys_for(
    wallet: &crate::app::wallet::Wallet,
) -> Option<(Vec<Fingerprint>, Option<Vec<Fingerprint>>)> {
    let (cosigners, rescue) = our_keys()?;
    Some(without_clients(cosigners, rescue, |fp| {
        is_clients(wallet, fp)
    }))
}

/// Our keys, without those `clients` says are the client's.
pub fn without_clients(
    cosigners: Vec<Fingerprint>,
    rescue: Option<Vec<Fingerprint>>,
    clients: impl Fn(Fingerprint) -> bool,
) -> (Vec<Fingerprint>, Option<Vec<Fingerprint>>) {
    let keep = |list: Vec<Fingerprint>| -> Vec<Fingerprint> {
        list.into_iter()
            .filter(|fp| {
                let clients = clients(*fp);
                if clients {
                    tracing::warn!("{fp} is named as 21st Capital's but the vault knows it as the client's: kept as the client's");
                }
                !clients
            })
            .collect()
    };
    (keep(cosigners), rescue.map(keep))
}

/// Whether the vault knows `fingerprint` as the client's key.
pub fn is_clients(wallet: &crate::app::wallet::Wallet, fingerprint: Fingerprint) -> bool {
    wallet.key_devices.contains_key(&fingerprint)
        || wallet.key_links.contains_key(&fingerprint)
        || wallet
            .hardware_wallets
            .iter()
            .any(|device| device.fingerprint == fingerprint)
}

/// Talia: our keys as this run knows them, else as kept on this computer
/// (decided 2026-12-01): the list the app loaded at start, read again from
/// the data folder when this run has none yet. `None` when neither knows.
pub fn our_keys_or_kept(
    datadir: Option<&crate::dir::LianaDirectory>,
) -> Option<(Vec<Fingerprint>, Option<Vec<Fingerprint>>)> {
    our_keys().or_else(|| {
        let path = match datadir {
            Some(datadir) => datadir.path().join(KEPT_FILE),
            None => KEPT_PATH.read().ok().and_then(|p| p.clone())?,
        };
        let kept: Kept = serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()?;
        Some((
            parse_fingerprints(&kept.cosigners),
            kept.rescue.as_deref().map(parse_fingerprints),
        ))
    })
}

/// Which of 21st Capital's keys a fingerprint is, as `our_keys_or_kept`
/// knows them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OurKey {
    Cosigner,
    Rescue,
}

pub fn our_key(
    fingerprint: Fingerprint,
    datadir: Option<&crate::dir::LianaDirectory>,
) -> Option<OurKey> {
    our_key_in(&our_keys_or_kept(datadir)?, fingerprint)
}

/// Which of these lists of our keys (co-signers, Rescue Keys) holds a
/// fingerprint.
pub fn our_key_in(
    (cosigners, rescue): &(Vec<Fingerprint>, Option<Vec<Fingerprint>>),
    fingerprint: Fingerprint,
) -> Option<OurKey> {
    if cosigners.contains(&fingerprint) {
        Some(OurKey::Cosigner)
    } else if rescue
        .as_ref()
        .is_some_and(|rescue| rescue.contains(&fingerprint))
    {
        Some(OurKey::Rescue)
    } else {
        None
    }
}

/// Talia: the vault's keys that are 21st Capital's (decided 2026-12-01):
/// our co-signers and Rescue Keys among its keys, and any key the vault
/// keeps as a provider's. Their labels are fixed: never a field, never in
/// what a save changes.
pub fn ours_in(
    wallet: &crate::app::wallet::Wallet,
    datadir: Option<&crate::dir::LianaDirectory>,
) -> std::collections::HashSet<Fingerprint> {
    let mut ours: std::collections::HashSet<Fingerprint> =
        wallet.provider_keys.keys().copied().collect();
    if let Some((cosigners, rescue)) = our_keys_or_kept(datadir) {
        let (cosigners, rescue) = without_clients(cosigners, rescue, |fp| is_clients(wallet, fp));
        ours.extend(wallet.descriptor_keys().into_iter().filter(|fp| {
            cosigners.contains(fp) || rescue.as_ref().is_some_and(|rescue| rescue.contains(fp))
        }));
    }
    ours
}

/// Fetch our co-signer fingerprints and keep them for this run. The request
/// carries nothing about the wallet.
pub async fn fetch_cosigners() -> Option<Vec<Fingerprint>> {
    let api = endpoints().ok()?.api;
    let response = client()?
        .get(format!("{api}{API_PATH}"))
        .send()
        .await
        .map_err(|e| tracing::warn!("21st Capital co-signer list: {e}"))
        .ok()?;
    if !response.status().is_success() {
        tracing::warn!("21st Capital co-signer list answered {}", response.status());
        return None;
    }
    let answer: FingerprintsAnswer = json_capped(response, MAX_ANSWER_BYTES).await?;
    let fingerprints = parse_fingerprints(&answer.cosigner_fingerprints);
    let rescue = answer
        .rescue_fingerprints
        .as_deref()
        .map(parse_fingerprints);
    let known = if rescue.is_none() {
        match client() {
            Some(client) => fetch_known(&client, &api).await,
            None => None,
        }
    } else {
        None
    };
    let rescue = rescue_keys_of(rescue, known, &fingerprints);
    keep(&fingerprints, rescue.as_deref());
    remember(fingerprints.clone(), rescue);
    FETCHED.store(true, std::sync::atomic::Ordering::Relaxed);
    Some(fingerprints)
}

/// Keep our keys for this run: the co-signers, and the Rescue Keys when they
/// are known. The fetch above ends here; an offscreen render of the screens
/// uses it with made-up keys.
pub fn remember(cosigners: Vec<Fingerprint>, rescue: Option<Vec<Fingerprint>>) {
    remember_in_run(cosigners, rescue);
}

fn remember_in_run(cosigners: Vec<Fingerprint>, rescue: Option<Vec<Fingerprint>>) {
    if let Some(rescue) = rescue {
        if let Ok(mut cache) = RESCUE_KEYS.write() {
            *cache = Some(rescue);
        }
    }
    if let Ok(mut cache) = COSIGNERS.write() {
        *cache = Some(cosigners);
    }
}

fn fetch_once() -> impl iced::futures::Stream<Item = Event> {
    iced::futures::stream::once(async {
        fetch_cosigners().await;
        Event::Cosigners
    })
}

/// Fetches the fingerprint list while a PSBT screen is open and the list is
/// not known yet. A failed fetch is tried again the next time a PSBT opens.
pub fn subscription() -> Subscription<Message> {
    // A list kept from an earlier run shows at once, and is fetched again
    // once in this one.
    if FETCHED.load(std::sync::atomic::Ordering::Relaxed) {
        return Subscription::none();
    }
    Subscription::run(fetch_once).map(Message::TaliaCosign)
}

/// Does this PSBT still need a signature from one of our co-signer keys?
pub fn needs_our_signature(psbt: &Psbt, cosigners: &[Fingerprint]) -> bool {
    psbt.inputs.iter().any(|input| {
        if input.final_script_witness.is_some() {
            return false;
        }
        let taproot = input
            .tap_key_origins
            .iter()
            .any(|(key, (_leaves, (fingerprint, _path)))| {
                cosigners.contains(fingerprint)
                    && !input
                        .tap_script_sigs
                        .keys()
                        .any(|(signer, _)| signer == key)
            });
        let segwit = input
            .bip32_derivation
            .iter()
            .any(|(key, (fingerprint, _path))| {
                cosigners.contains(fingerprint)
                    && !input.partial_sigs.keys().any(|signer| signer.inner == *key)
            });
        taproot || segwit
    })
}

/// Whether the screen offers "Ask 21st Capital to co-sign": the PSBT is
/// saved, waiting for signatures, and missing one from our co-signer key on
/// the path it is on (`path_keys`: the everyday keys, or the keys of the
/// later layer its inputs wait for; decided 2026-11-29). A vault whose
/// co-signer sits only in a later layer does not ask us for an everyday
/// payment.
pub fn offered(psbt: &Psbt, saved: bool, unsigned: bool, path_keys: &[Fingerprint]) -> bool {
    saved
        && unsigned
        && cached().is_some_and(|cosigners| {
            let on_path: Vec<Fingerprint> = cosigners
                .into_iter()
                .filter(|fp| path_keys.contains(fp))
                .collect();
            needs_our_signature(psbt, &on_path)
        })
}

/// Our website's page for this token: the token only in the fragment, the
/// German page for the German app.
pub fn website_url(site: &str, german: bool, token: &str) -> String {
    let prefix = if german { "/de" } else { "" };
    format!("{site}{prefix}{SITE_PATH}#{token}")
}

fn valid_token(token: &str) -> bool {
    token.len() == 43
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

#[derive(Deserialize)]
struct Refusal {
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    message: Option<String>,
}

/// The client's words for a refusal: this app's own for the codes it knows,
/// the backend's for a code it does not.
fn refusal(status: u16, body: &str) -> CosignError {
    if status == 429 {
        return CosignError::TooMany;
    }
    if !(400..500).contains(&status) {
        return CosignError::Unreachable;
    }
    let Ok(answer) = serde_json::from_str::<Refusal>(body) else {
        return CosignError::NotPrepared;
    };
    match answer.error.as_deref() {
        Some("CLIENT_NOT_SIGNED") => CosignError::ClientNotSigned,
        Some("NOT_TRIMMED" | "XPUBS_NOT_ACCEPTED") => CosignError::NotPrepared,
        Some("OUT_OF_POLICY") => CosignError::Outside,
        // Talia: the backend's words, as one short line of plain text
        // (decided 2026-12-01).
        Some(_) => match answer.message.as_deref().and_then(server_words) {
            Some(message) => CosignError::Server(message),
            None => CosignError::Outside,
        },
        // A field the backend could not read: the file was not as it expects.
        None => CosignError::NotPrepared,
    }
}

#[derive(Deserialize)]
struct Accepted {
    token: String,
}

async fn upload(api: &str, request: &trim::Trimmed) -> Result<String, CosignError> {
    use base64::{engine::general_purpose::STANDARD, Engine};

    let response = client()
        .ok_or(CosignError::Unreachable)?
        .post(format!("{api}{API_PATH}"))
        .json(&serde_json::json!({
            "request_psbt": STANDARD.encode(&request.psbt),
            "own_outputs": request.own_outputs,
        }))
        .send()
        .await
        .map_err(|e| {
            tracing::warn!("21st Capital co-signing request: {e}");
            CosignError::Unreachable
        })?;
    let status = response.status();
    let body = read_capped(response, MAX_ANSWER_BYTES)
        .await
        .map_err(|_| CosignError::Unreachable)?;
    let body = String::from_utf8_lossy(&body);
    if !status.is_success() {
        tracing::warn!("21st Capital co-signing request answered {status}");
        return Err(refusal(status.as_u16(), &body));
    }
    let accepted: Accepted = serde_json::from_str(&body).map_err(|_| CosignError::Unreachable)?;
    if !valid_token(&accepted.token) {
        tracing::warn!("21st Capital co-signing request: unexpected token");
        return Err(CosignError::Unreachable);
    }
    Ok(accepted.token)
}

/// Cut the PSBT down, send it, and return the website's address.
pub async fn send(psbt: Vec<u8>, german: bool) -> Result<String, CosignError> {
    let endpoints = endpoints()?;
    let cosigners = match cached() {
        Some(list) => list,
        None => fetch_cosigners().await.ok_or(CosignError::Unreachable)?,
    };
    let cosigners: Vec<String> = cosigners.iter().map(|f| f.to_string()).collect();
    let request = trim::trim_for_cosign(&psbt, &cosigners).map_err(|e| match e {
        trim::TrimError::NoCosigner => CosignError::NoCosigner,
        trim::TrimError::Unreadable => CosignError::NotPrepared,
    })?;
    let token = upload(&endpoints.api, &request).await?;
    Ok(website_url(&endpoints.site, german, &token))
}

/// The task the button starts.
pub fn send_task(psbt: &Psbt) -> Task<Message> {
    let german = liana_i18n::current_locale() == SupportedLocale::De;
    Task::perform(send(psbt.serialize(), german), |res| {
        Message::TaliaCosign(Event::Sent(res))
    })
}

/// The modal over the PSBT screen while the request goes out and after.
pub enum CosignModal {
    Sending,
    Open { url: String },
    Failed(CosignError),
}

impl CosignModal {
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::TaliaCosign(Event::Sent(res)) if matches!(self, Self::Sending) => match res {
                Ok(url) => {
                    *self = Self::Open { url: url.clone() };
                    Task::done(Message::View(view::Message::OpenUrl(url)))
                }
                Err(e) => {
                    *self = Self::Failed(e);
                    Task::none()
                }
            },
            Message::View(view::Message::TaliaCosign(Action::OpenAgain)) => match self {
                Self::Open { url } => {
                    Task::done(Message::View(view::Message::OpenUrl(url.clone())))
                }
                _ => Task::none(),
            },
            _ => Task::none(),
        }
    }

    pub fn view<'a>(&'a self, content: Element<'a, view::Message>) -> Element<'a, view::Message> {
        let close = view::Message::TaliaCosign(Action::Close);
        // Not closed while the request is on its way: its answer is what opens
        // the website.
        let close_msg = (!matches!(self, Self::Sending)).then(|| close.clone());
        // Talia: the iPhone app's dialog (decided 2026-11-30): the title says
        // where things stand, the buttons are stacked, and while the request
        // is on its way there is nothing to press.
        let panel = match self {
            Self::Sending => {
                dialog::dialog(t!("psbt-talia-cosign-sending"), None::<String>, Vec::new())
            }
            // Talia: a title and buttons; what comes next sits behind the
            // info dot and on the draft's row (decided 2026-12-01).
            Self::Open { .. } => dialog::dialog_with_info(
                t!("psbt-talia-cosign-continue"),
                t!("psbt-talia-cosign-by-email"),
                None,
                vec![
                    dialog::primary(t!("btn-ok"), Some(close.clone())),
                    dialog::neutral(
                        t!("psbt-talia-cosign-open-again"),
                        Some(view::Message::TaliaCosign(Action::OpenAgain)),
                    ),
                ],
            ),
            Self::Failed(e) => dialog::dialog_with_body(
                t!("psbt-talia-cosign-title"),
                Some(new::caption(e.message()).style(theme::text::warning).into()),
                vec![dialog::primary(t!("btn-ok"), Some(close.clone()))],
            ),
        };
        modal::Modal::new(content, panel).on_blur(close_msg).into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{engine::general_purpose::STANDARD, Engine};

    #[test]
    fn our_rescue_keys_come_from_the_backend_or_from_every_key_we_issued() {
        let fp = |s: &str| Fingerprint::from_str(s).unwrap();
        let cosigner = fp("0c5bbb9a");
        let rescue = fp("fdcd357b");
        // The backend's own list wins.
        assert_eq!(
            rescue_keys_of(Some(vec![rescue]), Some(vec![cosigner]), &[cosigner]),
            Some(vec![rescue])
        );
        // Without it: every key we issued that is not a co-signer.
        assert_eq!(
            rescue_keys_of(None, Some(vec![cosigner, rescue]), &[cosigner]),
            Some(vec![rescue])
        );
        // Neither list: unknown, never a guess.
        assert_eq!(rescue_keys_of(None, None, &[cosigner]), None);
    }

    #[test]
    fn the_website_gets_the_token_in_the_fragment_only() {
        let token = "A".repeat(43);
        assert_eq!(
            website_url("https://21stcapital.com", false, &token),
            format!("https://21stcapital.com/desktop/cosign#{token}")
        );
        assert_eq!(
            website_url("https://21stcapital.com", true, &token),
            format!("https://21stcapital.com/de/desktop/cosign#{token}")
        );
        let url =
            reqwest::Url::parse(&website_url("https://21stcapital.com", true, &token)).unwrap();
        assert_eq!(url.path(), "/de/desktop/cosign");
        assert_eq!(url.query(), None);
        assert_eq!(url.fragment(), Some(token.as_str()));
    }

    #[test]
    fn only_a_token_of_the_right_shape_is_put_in_an_address() {
        assert!(valid_token(&"aZ09_-".repeat(8)[..43]));
        assert!(!valid_token("short"));
        assert!(!valid_token(&format!("{}#", "a".repeat(42))));
        assert!(!valid_token(&format!("{}/", "a".repeat(42))));
    }

    #[test]
    fn refusals_read_in_this_apps_own_words() {
        let body = |code: &str| format!(r#"{{"error":"{code}","message":"Server words."}}"#);
        assert_eq!(
            refusal(400, &body("CLIENT_NOT_SIGNED")),
            CosignError::ClientNotSigned
        );
        assert_eq!(refusal(400, &body("NOT_TRIMMED")), CosignError::NotPrepared);
        assert_eq!(
            refusal(400, &body("XPUBS_NOT_ACCEPTED")),
            CosignError::NotPrepared
        );
        assert_eq!(refusal(400, &body("OUT_OF_POLICY")), CosignError::Outside);
        // A code this version does not know: the backend's own sentence.
        assert_eq!(
            refusal(400, &body("SOMETHING_NEW")),
            CosignError::Server("Server words.".to_string())
        );
        assert_eq!(
            refusal(400, r#"{"error":"SOMETHING_NEW"}"#),
            CosignError::Outside
        );
        // One short line of plain text, whatever the backend sends.
        let long = format!(
            r#"{{"error":"SOMETHING_NEW","message":"Send\u202e to\n{}"}}"#,
            "y".repeat(5000)
        );
        let CosignError::Server(shown) = refusal(400, &long) else {
            panic!("the backend's words");
        };
        assert!(shown.starts_with("Send to y"));
        assert_eq!(
            shown.chars().count(),
            crate::services::http::MAX_SERVER_WORDS
        );
        assert_eq!(
            refusal(400, r#"{"request_psbt":["too long"]}"#),
            CosignError::NotPrepared
        );
        assert_eq!(refusal(429, ""), CosignError::TooMany);
        assert_eq!(refusal(502, "<html>"), CosignError::Unreachable);
    }

    // The staff dashboard's taproot vector (see trim.rs): the client's key and
    // our co-signer 49578625 in one leaf, the client's signature on it.
    const LIANA: &str = "cHNidP8BAF4CAAAAAS7oK8taDQOySidrvAw1wpEzXh+ag+ZrWAeXlptCq8usAQAAAAD9////AVDDAAAAAAAAIlEg4i++FcCvjMxXgMBzX4Tb6aeQut7oJFwGx8o3MxyzaYAAAAAATwEENYfPAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAUSVeGJTAAAIABAACAYgQAgAIAAIAAAQErYOoAAAAAAAAiUSAOwIoGUvQNFHMEdYJ7lRnysN0GCbXrsLaguaDIjYy/5SIVwVy98GRuXbTqo5jzZfLqeg49QZt+AzDjnOkr3e3KxPm8RyAkZT6sQ0SIACzAa7+38Q/hiZHjX5/kMC2+ptI1PcCrHKwgjXUA3UwSaF0fVotMK1BI6FNLhzMZ86japhK0aRMux/e6UpzAARcgXL3wZG5dtOqjmPNl8up6Dj1Bm34DMOOc6Svd7crE+bxBFCRlPqxDRIgALMBrv7fxD+GJkeNfn+QwLb6m0jU9wKscYtxh4q0Cp840thg4UJ2YEb7hK617Eo9c7XMLTq3rLlxAuyYT3qCIsKMSFopANM7MmqsywYFw15V+ZBxMqrUthf4ykxfaU8SgNhF0GZ2adHhqcxvOSdKWXH1kTwDDm1OqDCEWjXUA3UwSaF0fVotMK1BI6FNLhzMZ86japhK0aRMux/c9AWLcYeKtAqfONLYYOFCdmBG+4SutexKPXO1zC06t6y5cSVeGJTAAAIABAACAYgQAgAIAAIAAAAAAAwAAACEWJGU+rENEiAAswGu/t/EP4YmR41+f5DAtvqbSNT3Aqxw9AWLcYeKtAqfONLYYOFCdmBG+4SutexKPXO1zC06t6y5cmrgv/TAAAIABAACAYgQAgAIAAIAAAAAAAwAAAEIVwSIiIiIiIiIiIiIiIiIiIiIiIiIiIiIiIiIiIiIiIiIiMzMzMzMzMzMzMzMzMzMzMzMzMzMzMzMzMzMzMzMzMzMoIFnb9G+MlHWbohJ3wzeE9BZF97RPbFlqWM6S5mYZGr4+rQN0zQCywCEWWdv0b4yUdZuiEnfDN4T0FkX3tE9sWWpYzpLmZhkavj49AYjSiHHL96NLxEJs+ydJGiRbQw/JSK2S0j81dsqx7VCJ/c01ezAAAIABAACAYgQAgAIAAIAAAAAAAwAAAAEYIEREREREREREREREREREREREREREREREREREREREREREAAEFIKzUhOLwx/ZTCa0Xip9Vmr3gl5aXTFfnFMNfEQ38J8y+IQes1ITi8Mf2UwmtF4qfVZq94JeWl0xX5xTDXxEN/CfMvh0ASVeGJTAAAIABAACAYgQAgAIAAIAAAAAAAwAAAAA=";

    #[test]
    fn only_a_spend_still_missing_our_signature_asks_for_it() {
        // The request Talia Desktop cuts from it: our key and the client's in
        // one leaf, the client's signature on it, ours missing.
        let request =
            trim::trim_for_cosign(&STANDARD.decode(LIANA).unwrap(), &["49578625".to_string()])
                .unwrap();
        let psbt = Psbt::deserialize(&request.psbt).unwrap();
        let ours = Fingerprint::from_str("49578625").unwrap();
        let rescue = Fingerprint::from_str("fdcd357b").unwrap();
        assert!(needs_our_signature(&psbt, &[ours]));
        assert!(!needs_our_signature(&psbt, &[]));
        assert!(!needs_our_signature(
            &psbt,
            &[Fingerprint::from_str("00000000").unwrap()]
        ));
        // Once our key has signed the leaf, nothing is missing.
        let mut signed = psbt.clone();
        let input = &mut signed.inputs[0];
        let our_key = input
            .tap_key_origins
            .iter()
            .find(|(_, (_, (fp, _)))| *fp == ours)
            .map(|(k, (leaves, _))| (*k, leaves[0]))
            .unwrap();
        let some_sig = *input.tap_script_sigs.values().next().unwrap();
        input.tap_script_sigs.insert(our_key, some_sig);
        assert!(!needs_our_signature(&signed, &[ours]));
        // The rescue key's path was cut away with the rest of the vault: it
        // is not ours to sign here.
        assert!(!needs_our_signature(&psbt, &[rescue]));
    }
}

/// Talia: a list of ours never takes a key the vault knows as the client's
/// (decided 2026-12-01).
#[cfg(test)]
mod clients_keys_tests {
    use super::*;
    use std::str::FromStr;

    fn fp(hex: &str) -> Fingerprint {
        Fingerprint::from_str(hex).unwrap()
    }

    #[test]
    fn a_key_with_the_clients_device_stays_theirs() {
        let desc = "wsh(or_d(multi(2,[ffd63c8d/48'/1'/0'/2']tpubDExA3EC3iAsPxPhFn4j6gMiVup6V2eH3qKyk69RcTc9TTNRfFYVPad8bJD5FCHVQxyBT4izKsvr7Btd2R4xmQ1hZkvsqGBaeE82J71uTK4N/<0;1>/*,[de6eb005/48'/1'/0'/2']tpubDFGuYfS2JwiUSEXiQuNGdT3R7WTDhbaE6jbUhgYSSdhmfQcSx7ZntMPPv7nrkvAqjpj3jX9wbhSGMeKVao4qAzhbNyBi7iQmv5xxQk6H6jz/<0;1>/*),and_v(v:pkh([ffd63c8d/48'/1'/0'/2']tpubDExA3EC3iAsPxPhFn4j6gMiVup6V2eH3qKyk69RcTc9TTNRfFYVPad8bJD5FCHVQxyBT4izKsvr7Btd2R4xmQ1hZkvsqGBaeE82J71uTK4N/<2;3>/*),older(3))))#p9ax3xxp";
        let mut wallet = crate::app::wallet::Wallet::new(
            liana::descriptors::LianaDescriptor::from_str(desc).unwrap(),
        );
        // A list naming both keys as ours: the one with the client's device
        // recorded stays the client's; the other is ours.
        wallet.key_devices.insert(
            fp("ffd63c8d"),
            liana_ui::component::device::Model::LedgerNanoX,
        );
        let (cosigners, rescue) = without_clients(
            vec![fp("ffd63c8d"), fp("de6eb005")],
            Some(vec![fp("ffd63c8d")]),
            |f| is_clients(&wallet, f),
        );
        assert_eq!(cosigners, vec![fp("de6eb005")]);
        assert_eq!(rescue, Some(vec![]));
        // A registration or a kept way of signing counts too.
        let mut registered = crate::app::wallet::Wallet::new(
            liana::descriptors::LianaDescriptor::from_str(desc).unwrap(),
        );
        registered
            .key_links
            .insert(fp("de6eb005"), liana_ui::component::device::Link::Usb);
        assert!(is_clients(&registered, fp("de6eb005")));
        assert!(!is_clients(&registered, fp("ffd63c8d")));
    }
}
