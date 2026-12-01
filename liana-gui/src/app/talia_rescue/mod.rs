//! "Ask 21st Capital to rescue" (decided 2026-11-29).
//!
//! The Recovery page shows one layer only: the 21st Capital Rescue Key's
//! (every other later layer is used from Send, app/talia_layers). Once its
//! wait has passed, Liana's own recovery flow builds the rescue there: every
//! coin whose wait has passed, to the one address the client gives. Only our
//! Rescue Key signs that layer, so the transaction goes to our website instead
//! of a signing device: the app sends it with the vault's descriptor (a rescue
//! shares it, as Talia for iPhone's does; our backend keeps it only while the
//! request is open), receives a one-time token and opens our website with the
//! token in the address's fragment, which no server receives. The website
//! files the rescue under every rule a rescue from Talia meets (rescue mode,
//! the waiting period, the email and authenticator codes). The signed rescue
//! comes back by email and on that page, and is opened on this screen with
//! Import, then Broadcast.
//!
//! Nothing of Liana's own logic changes: no descriptor, signing, spend or
//! daemon code.

use std::time::Duration;

use iced::Task;
use liana::{
    descriptors::{LianaDescriptor, LianaPolicy},
    miniscript::bitcoin::{bip32::Fingerprint, psbt::Psbt, Address, Network},
};
use liana_i18n::SupportedLocale;
use liana_ui::{
    component::{dialog, text::new},
    theme,
    widget::{modal, Element},
};
use serde::Deserialize;

use std::{collections::HashMap, sync::Arc};

use crate::{
    app::{message::Message, talia_cosign, view},
    daemon::{
        model::{LabelItem, SpendStatus, SpendTx},
        Daemon,
    },
    installer::talia_keys::{Endpoints, HandoffError},
    services::http::{read_capped, server_words, MAX_ANSWER_BYTES},
    t,
};

/// The backend's address for this flow.
const API_PATH: &str = "/api/vaults/desktop-rescue/";
/// The website's page that takes over.
const SITE_PATH: &str = "/desktop/rescue";
const TIMEOUT: Duration = Duration::from_secs(30);

/// What the screen's buttons ask for.
#[derive(Debug, Clone)]
pub enum Action {
    Ask,
    OpenAgain,
    Close,
    /// Talia: the Rescue page asks 21st Capital for its keys again, after
    /// they could not be fetched (decided 2026-12-01).
    TryAgain,
    /// Talia: "Book a meeting", when only our rescue team can take the
    /// rescue on (decided 2026-12-01).
    BookMeeting,
}

#[derive(Debug, Clone)]
pub enum Event {
    /// The website's address, or why not; `saved`: the rescue was saved to
    /// Drafts & approvals on the way (decided 2026-11-30).
    Sent {
        result: Result<String, RescueError>,
        saved: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RescueError {
    BadSetting(&'static str),
    /// Rescue mode is not switched on for this vault.
    NotOn,
    /// The vault holds none of our keys.
    NotOurs,
    /// Another rescue of this vault is open.
    AlreadyOpen,
    /// The transaction is not one rescue to one address.
    NotARescue,
    /// The rescue could not be saved to Drafts & approvals, where its signed
    /// file is later opened.
    NotSaved,
    TooMany,
    Unreachable,
    /// The backend's own words for a refusal this app has none for.
    Server(String),
}

impl RescueError {
    pub fn message(&self) -> String {
        match self {
            Self::BadSetting(name) => t!("installer-talia-keys-bad-setting", name = *name),
            Self::NotOn => t!("psbt-talia-rescue-not-on"),
            Self::NotOurs => t!("psbt-talia-rescue-not-ours"),
            Self::AlreadyOpen => t!("psbt-talia-rescue-already-open"),
            Self::NotARescue => t!("psbt-talia-rescue-not-a-rescue"),
            Self::NotSaved => t!("psbt-talia-rescue-not-saved"),
            Self::TooMany => t!("psbt-talia-cosign-too-many"),
            Self::Unreachable => t!("installer-talia-keys-unreachable"),
            Self::Server(message) => message.clone(),
        }
    }

    /// Talia: a refusal only our rescue team can resolve with the client
    /// offers a meeting with them (decided 2026-12-01): rescue mode is
    /// switched on with them, and a rescue already with us is changed or
    /// withdrawn with them.
    pub fn offers_meeting(&self) -> bool {
        matches!(self, Self::NotOn | Self::AlreadyOpen)
    }
}

/// Talia: "Book a meeting" opens Support under Services, where the meeting
/// is booked; signed out, Services asks to log in first (decided
/// 2026-12-01).
pub fn book_meeting() -> Task<Message> {
    use crate::app::{menu::Menu, talia_account};
    Task::done(Message::View(view::Message::Menu(Menu::Services))).chain(Task::done(Message::View(
        view::Message::TaliaAccount(talia_account::Action::Open(
            talia_account::PageKind::Support,
        )),
    )))
}

/// Our Rescue Key fingerprints, as known in this run (talia_cosign fetches
/// them with the co-signers). None until known.
pub fn rescue_keys() -> Option<Vec<Fingerprint>> {
    talia_cosign::our_keys().and_then(|(_, rescue)| rescue)
}

/// Whether a later layer is the Rescue Key's: one of its keys is a Rescue
/// Key of ours.
pub fn is_rescue_layer(
    keys: impl IntoIterator<Item = Fingerprint>,
    rescue: &[Fingerprint],
) -> bool {
    keys.into_iter().any(|fp| rescue.contains(&fp))
}

/// The waits (in blocks) of the vault's Rescue Key layers.
pub fn rescue_timelocks(policy: &LianaPolicy, rescue: &[Fingerprint]) -> Vec<u16> {
    policy
        .recovery_paths()
        .iter()
        .filter(|(_, path)| is_rescue_layer(path.thresh_origins().1.into_keys(), rescue))
        .map(|(timelock, _)| *timelock)
        .collect()
}

/// Talia: the later layer that opens first, the one Home's notices are
/// about, named as Settings > Vault names the layers (decided 2026-12-01):
/// the Rescue Key, the only other later layer, or the first of several.
/// While our keys are not known, no layer is the Rescue Key's.
pub fn opening_layer(
    policy: &LianaPolicy,
    rescue: Option<&[Fingerprint]>,
) -> liana_ui::component::panels::home::OpeningLayer {
    use liana_ui::component::panels::home::OpeningLayer;
    let is_rescue = |path: &liana::descriptors::PathInfo| {
        rescue.is_some_and(|rescue| is_rescue_layer(path.thresh_origins().1.into_keys(), rescue))
    };
    let layers = policy.recovery_paths();
    if layers.values().next().is_some_and(is_rescue) {
        OpeningLayer::RescueKey
    } else if layers.values().filter(|path| !is_rescue(path)).count() > 1 {
        OpeningLayer::First
    } else {
        OpeningLayer::Only
    }
}

/// The word for a transaction that spends through a later layer (decided
/// 2026-11-30): "Rescue" only when the layer is the Rescue Key's, "Later
/// layer" for any other (an heir's, a backup's), which is used from Send and
/// is no rescue. `rescue` is None while our keys are not known: the layer
/// cannot be told apart then, and the neutral word is never wrong.
pub fn layer_word(
    timelock: Option<u16>,
    policy: &LianaPolicy,
    rescue: Option<&[Fingerprint]>,
) -> Option<String> {
    let timelock = timelock?;
    let ours = rescue.is_some_and(|rescue| rescue_timelocks(policy, rescue).contains(&timelock));
    Some(if ours {
        t!("common-recovery")
    } else {
        t!("common-later-layer")
    })
}

/// Whether the screen offers "Ask 21st Capital to rescue": a rescue waiting
/// for signatures, on the Rescue Key's layer, to one address. Saved or not:
/// the button saves it first (decided 2026-11-30), so the signed file can be
/// opened into it later.
pub fn offered(tx: &SpendTx, policy: &LianaPolicy, rescue: Option<&[Fingerprint]>) -> bool {
    let Some(rescue) = rescue else {
        return false;
    };
    tx.status == SpendStatus::Unsigned
        && tx.psbt.unsigned_tx.output.len() == 1
        && tx
            .recovery_timelock()
            .is_some_and(|timelock| rescue_timelocks(policy, rescue).contains(&timelock))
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
fn refusal(status: u16, body: &str) -> RescueError {
    if status == 429 {
        return RescueError::TooMany;
    }
    if !(400..500).contains(&status) {
        return RescueError::Unreachable;
    }
    let Ok(answer) = serde_json::from_str::<Refusal>(body) else {
        return RescueError::NotARescue;
    };
    match answer.error.as_deref() {
        Some("RESCUE_MODE_REQUIRED") => RescueError::NotOn,
        Some("NOT_A_RESCUE_VAULT") => RescueError::NotOurs,
        Some("RESCUE_ALREADY_OPEN") => RescueError::AlreadyOpen,
        // Talia: the backend's words, as one short line of plain text
        // (decided 2026-12-01).
        Some(_) => match answer.message.as_deref().and_then(server_words) {
            Some(message) => RescueError::Server(message),
            None => RescueError::NotARescue,
        },
        // A field the backend could not read.
        None => RescueError::NotARescue,
    }
}

#[derive(Deserialize)]
struct Accepted {
    token: String,
}

/// What goes to our backend for one rescue.
#[derive(Debug, Clone)]
pub struct Rescue {
    pub descriptor: String,
    pub psbt: Vec<u8>,
    pub destination: String,
    pub amount_sats: u64,
    pub vault_label: String,
}

/// The rescue a saved transaction asks for: its one output's address and
/// amount, the vault's descriptor and name.
pub fn rescue_of(
    psbt: &Psbt,
    descriptor: &LianaDescriptor,
    vault_label: &str,
    network: Network,
) -> Result<Rescue, RescueError> {
    let [output] = psbt.unsigned_tx.output.as_slice() else {
        return Err(RescueError::NotARescue);
    };
    let destination = Address::from_script(&output.script_pubkey, network)
        .map_err(|_| RescueError::NotARescue)?
        .to_string();
    Ok(Rescue {
        descriptor: descriptor.to_string(),
        psbt: psbt.serialize(),
        destination,
        amount_sats: output.value.to_sat(),
        vault_label: vault_label.chars().take(120).collect(),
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

async fn upload(api: &str, rescue: &Rescue) -> Result<String, RescueError> {
    use base64::{engine::general_purpose::STANDARD, Engine};

    let response = client()
        .ok_or(RescueError::Unreachable)?
        .post(format!("{api}{API_PATH}"))
        .json(&serde_json::json!({
            "descriptor": rescue.descriptor,
            "request_psbt": STANDARD.encode(&rescue.psbt),
            "destination": rescue.destination,
            "amount_sats": rescue.amount_sats,
            "vault_label": rescue.vault_label,
        }))
        .send()
        .await
        .map_err(|e| {
            tracing::warn!("21st Capital rescue request: {e}");
            RescueError::Unreachable
        })?;
    let status = response.status();
    let body = read_capped(response, MAX_ANSWER_BYTES)
        .await
        .map_err(|_| RescueError::Unreachable)?;
    let body = String::from_utf8_lossy(&body);
    if !status.is_success() {
        tracing::warn!("21st Capital rescue request answered {status}");
        return Err(refusal(status.as_u16(), &body));
    }
    let accepted: Accepted = serde_json::from_str(&body).map_err(|_| RescueError::Unreachable)?;
    if !valid_token(&accepted.token) {
        tracing::warn!("21st Capital rescue request: unexpected token");
        return Err(RescueError::Unreachable);
    }
    Ok(accepted.token)
}

/// Send the rescue and return the website's address.
pub async fn send(rescue: Rescue, german: bool) -> Result<String, RescueError> {
    let endpoints = Endpoints::from_env().map_err(|e| match e {
        HandoffError::BadSetting(name) => RescueError::BadSetting(name),
        _ => RescueError::Unreachable,
    })?;
    let token = upload(&endpoints.api, &rescue).await?;
    Ok(website_url(&endpoints.site, german, &token))
}

/// The task the button starts.
pub fn send_task(rescue: Result<Rescue, RescueError>, save: Option<SaveFirst>) -> Task<Message> {
    let german = liana_i18n::current_locale() == SupportedLocale::De;
    let rescue = match rescue {
        Ok(rescue) => rescue,
        Err(e) => {
            return Task::done(Message::TaliaRescue(Event::Sent {
                result: Err(e),
                saved: false,
            }))
        }
    };
    Task::perform(
        async move {
            let mut saved = false;
            if let Some(save) = save {
                if let Err(e) = save.daemon.update_spend_tx(&save.psbt).await {
                    tracing::warn!("Talia rescue: could not save the rescue: {e}");
                    return (Err(RescueError::NotSaved), false);
                }
                if let Err(e) = save.daemon.update_labels(&save.labels).await {
                    tracing::warn!("Talia rescue: could not save the rescue's label: {e}");
                }
                saved = true;
            }
            (send(rescue, german).await, saved)
        },
        |(result, saved)| Message::TaliaRescue(Event::Sent { result, saved }),
    )
}

/// A rescue not saved yet, saved before it is sent: the transaction and its
/// labels, as Liana's own Save does.
pub struct SaveFirst {
    pub daemon: Arc<dyn Daemon + Sync + Send>,
    pub psbt: Psbt,
    pub labels: HashMap<LabelItem, Option<String>>,
}

/// The modal over the PSBT screen while the rescue goes out and after.
pub enum RescueModal {
    Sending,
    Open { url: String },
    Failed(RescueError),
}

impl RescueModal {
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::TaliaRescue(Event::Sent { result, .. }) if matches!(self, Self::Sending) => {
                match result {
                    Ok(url) => {
                        *self = Self::Open { url: url.clone() };
                        Task::done(Message::View(view::Message::OpenUrl(url)))
                    }
                    Err(e) => {
                        *self = Self::Failed(e);
                        Task::none()
                    }
                }
            }
            Message::View(view::Message::TaliaRescue(Action::OpenAgain)) => match self {
                Self::Open { url } => {
                    Task::done(Message::View(view::Message::OpenUrl(url.clone())))
                }
                _ => Task::none(),
            },
            _ => Task::none(),
        }
    }

    pub fn view<'a>(&'a self, content: Element<'a, view::Message>) -> Element<'a, view::Message> {
        let close = view::Message::TaliaRescue(Action::Close);
        // Not closed while the rescue is on its way: its answer is what opens
        // the website.
        let close_msg = (!matches!(self, Self::Sending)).then(|| close.clone());
        // Talia: the iPhone app's dialog (decided 2026-11-30): the title says
        // where things stand, the buttons are stacked, and while the request
        // is on its way there is nothing to press.
        let panel = match self {
            Self::Sending => {
                dialog::dialog(t!("psbt-talia-rescue-sending"), None::<String>, Vec::new())
            }
            // Talia: a title and buttons; what comes next sits behind the
            // info dot (decided 2026-12-01).
            Self::Open { .. } => dialog::dialog_with_info(
                t!("psbt-talia-rescue-continue"),
                t!("psbt-talia-rescue-by-email"),
                None,
                vec![
                    dialog::primary(t!("btn-ok"), Some(close.clone())),
                    dialog::neutral(
                        t!("psbt-talia-cosign-open-again"),
                        Some(view::Message::TaliaRescue(Action::OpenAgain)),
                    ),
                ],
            ),
            Self::Failed(e) => dialog::dialog_with_body(
                t!("psbt-talia-rescue-title"),
                Some(new::caption(e.message()).style(theme::text::warning).into()),
                if e.offers_meeting() {
                    vec![
                        dialog::primary(
                            t!("psbt-talia-rescue-book-meeting"),
                            Some(view::Message::TaliaRescue(Action::BookMeeting)),
                        ),
                        dialog::neutral(t!("btn-ok"), Some(close.clone())),
                    ]
                } else {
                    vec![dialog::primary(t!("btn-ok"), Some(close.clone()))]
                },
            ),
        };
        modal::Modal::new(content, panel).on_blur(close_msg).into()
    }
}

/// What the Recovery page says above its one layer (decided 2026-11-29).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryNotice {
    /// The Rescue Key's layer is open for at least one coin.
    Open,
    /// The vault has a Rescue Key, open for no coin yet.
    NotYet,
    /// The vault holds no Rescue Key of ours.
    NoRescueKey,
    /// Our keys could not be fetched, so the layer cannot be told apart.
    Unknown,
}

/// The Recovery page's notice, from the vault's layers (their keys, and
/// whether each is open for a coin) and our Rescue Keys.
pub fn recovery_notice<I>(layers: I, rescue: Option<&[Fingerprint]>) -> RecoveryNotice
where
    I: IntoIterator<Item = (Vec<Fingerprint>, bool)>,
{
    let Some(rescue) = rescue else {
        return RecoveryNotice::Unknown;
    };
    let mut any = false;
    for (keys, open) in layers {
        if is_rescue_layer(keys, rescue) {
            if open {
                return RecoveryNotice::Open;
            }
            any = true;
        }
    }
    if any {
        RecoveryNotice::NotYet
    } else {
        RecoveryNotice::NoRescueKey
    }
}

pub fn recovery_notice_text(notice: RecoveryNotice) -> String {
    match notice {
        RecoveryNotice::Open => t!("recovery-talia-rescue-open"),
        RecoveryNotice::NotYet => t!("recovery-talia-rescue-not-yet"),
        RecoveryNotice::NoRescueKey => t!("recovery-talia-no-rescue-key"),
        RecoveryNotice::Unknown => t!("recovery-talia-keys-unknown"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    fn fp(s: &str) -> Fingerprint {
        Fingerprint::from_str(s).unwrap()
    }

    #[test]
    fn website_url_keeps_the_token_in_the_fragment() {
        let token = "a".repeat(43);
        assert_eq!(
            website_url("https://21stcapital.com", false, &token),
            format!("https://21stcapital.com/desktop/rescue#{token}")
        );
        assert_eq!(
            website_url("https://21stcapital.com", true, &token),
            format!("https://21stcapital.com/de/desktop/rescue#{token}")
        );
    }

    #[test]
    fn refusals_in_the_apps_words() {
        assert_eq!(
            refusal(403, r#"{"error":"RESCUE_MODE_REQUIRED","message":"x"}"#),
            RescueError::NotOn
        );
        assert_eq!(
            refusal(400, r#"{"error":"NOT_A_RESCUE_VAULT"}"#),
            RescueError::NotOurs
        );
        assert_eq!(
            refusal(409, r#"{"error":"RESCUE_ALREADY_OPEN"}"#),
            RescueError::AlreadyOpen
        );
        assert_eq!(
            refusal(
                400,
                r#"{"error":"FEE_NOT_SANE","message":"We could not accept the fee."}"#
            ),
            RescueError::Server("We could not accept the fee.".into())
        );
        // The backend's words as one short line, never a page of them.
        let long = format!(
            r#"{{"error":"NEW","message":"Line one.\n{}"}}"#,
            "x".repeat(5000)
        );
        let RescueError::Server(shown) = refusal(400, &long) else {
            panic!("the backend's words");
        };
        assert!(shown.starts_with("Line one. x"));
        assert_eq!(
            shown.chars().count(),
            crate::services::http::MAX_SERVER_WORDS
        );
        assert_eq!(
            refusal(400, r#"{"error":"NEW","message":"\u202e \n"}"#),
            RescueError::NotARescue
        );
        assert_eq!(refusal(429, ""), RescueError::TooMany);
        assert_eq!(refusal(503, "{}"), RescueError::Unreachable);
        assert_eq!(refusal(400, "not json"), RescueError::NotARescue);
    }

    #[test]
    fn a_layer_is_the_rescue_when_it_holds_one_of_our_rescue_keys() {
        let rescue = [fp("fdcd357b")];
        assert!(is_rescue_layer([fp("fdcd357b")], &rescue));
        assert!(is_rescue_layer([fp("aaaaaaaa"), fp("fdcd357b")], &rescue));
        // Our co-signer in a later layer is not the rescue.
        assert!(!is_rescue_layer([fp("0c5bbb9a"), fp("aaaaaaaa")], &rescue));
    }

    #[test]
    fn the_recovery_page_says_what_it_can() {
        let rescue = [fp("fdcd357b")];
        let heir = (vec![fp("aaaaaaaa")], true);
        assert_eq!(
            recovery_notice([heir.clone(), (vec![fp("fdcd357b")], true)], Some(&rescue)),
            RecoveryNotice::Open
        );
        assert_eq!(
            recovery_notice([heir.clone(), (vec![fp("fdcd357b")], false)], Some(&rescue)),
            RecoveryNotice::NotYet
        );
        // An open heir layer is not shown here: it is used from Send.
        assert_eq!(
            recovery_notice([heir.clone()], Some(&rescue)),
            RecoveryNotice::NoRescueKey
        );
        assert_eq!(recovery_notice([heir], None), RecoveryNotice::Unknown);
    }

    /// Home names the later layer that opens first as Settings > Vault
    /// names it: the Rescue Key, the only other layer, or the first of
    /// several (made-up test keys).
    #[test]
    fn home_names_the_layer_that_opens_first() {
        use liana::descriptors::PathInfo;
        use liana::miniscript::{
            bitcoin::{
                bip32::{DerivationPath, Xpriv, Xpub},
                secp256k1,
            },
            descriptor::DescriptorPublicKey,
        };
        use liana_ui::component::panels::home::OpeningLayer;
        use std::collections::BTreeMap;
        let key = |seed: u8| {
            let secp = secp256k1::Secp256k1::new();
            let master = Xpriv::new_master(Network::Testnet, &[seed; 32]).unwrap();
            let fp = master.fingerprint(&secp);
            let path = DerivationPath::from_str("m/48'/1'/0'/2'").unwrap();
            let xpub = Xpub::from_priv(&secp, &master.derive_priv(&secp, &path).unwrap());
            let s = format!("[{fp}/48'/1'/0'/2']{xpub}/<0;1>/*");
            (DescriptorPublicKey::from_str(&s).unwrap(), fp)
        };
        let (own, heir, other, rescue) = (key(1), key(2), key(3), key(4));
        let opening = |later: Vec<(u16, &(DescriptorPublicKey, Fingerprint))>,
                       ours: Option<&[Fingerprint]>| {
            let later: BTreeMap<u16, PathInfo> = later
                .into_iter()
                .map(|(timelock, k)| (timelock, PathInfo::Single(k.0.clone())))
                .collect();
            let policy = LianaPolicy::new(PathInfo::Single(own.0.clone()), later).unwrap();
            opening_layer(&policy, ours)
        };
        let ours = [rescue.1];
        // Only the Rescue Key: Home names it, once our keys are known.
        assert_eq!(
            opening(vec![(65_535, &rescue)], Some(&ours)),
            OpeningLayer::RescueKey
        );
        assert_eq!(opening(vec![(65_535, &rescue)], None), OpeningLayer::Only);
        // An heir, then the Rescue Key: the heir's layer, the only other one.
        assert_eq!(
            opening(vec![(35_000, &heir), (65_535, &rescue)], Some(&ours)),
            OpeningLayer::Only
        );
        // Two layers besides the Rescue Key: the first of them.
        assert_eq!(
            opening(
                vec![(26_000, &other), (35_000, &heir), (65_535, &rescue)],
                Some(&ours)
            ),
            OpeningLayer::First
        );
        // Our keys not known: the Rescue Key's layer counts as one more.
        assert_eq!(
            opening(vec![(35_000, &heir), (65_535, &rescue)], None),
            OpeningLayer::First
        );
    }

    /// A transaction through a later layer is a "Rescue" only on the Rescue
    /// Key's layer; an heir's or a backup's layer is a "Later layer".
    #[test]
    fn only_the_rescue_keys_layer_is_called_a_rescue() {
        use liana::descriptors::LianaDescriptor;
        use std::str::FromStr;
        // Made-up test keys: two everyday keys, and a later layer after
        // 65535 blocks that holds f714c228 and 2522f23c.
        let desc = LianaDescriptor::from_str("wsh(or_d(multi(2,[f714c228/48'/1'/0'/2']tpubDEwJnTwfKoMvu8AXXBPydBVWDpzNP5tatjjZ56q4TQioGL7iL9xzTbMoCCQ3tfGihtff7vtR4xsjcRuhZ7HWARVAkGZ1HZcpBhVdou76k7j/<0;1>/*,[2522f23c/48'/1'/0'/2']tpubDEoTU4bDW1EXN1rnLXnRfue1a7DeqjJcs39PkEeLcVXhVKzCnFo9yQX2EeeXJ6kh4hgbz5o9v7YAc1EE97AEJpJbKNmDxE3ZQo4msGPSp2J/<0;1>/*),and_v(v:thresh(1,pkh([f714c228/48'/1'/0'/2']tpubDEwJnTwfKoMvu8AXXBPydBVWDpzNP5tatjjZ56q4TQioGL7iL9xzTbMoCCQ3tfGihtff7vtR4xsjcRuhZ7HWARVAkGZ1HZcpBhVdou76k7j/<2;3>/*),a:pkh([2522f23c/48'/1'/0'/2']tpubDEoTU4bDW1EXN1rnLXnRfue1a7DeqjJcs39PkEeLcVXhVKzCnFo9yQX2EeeXJ6kh4hgbz5o9v7YAc1EE97AEJpJbKNmDxE3ZQo4msGPSp2J/<2;3>/*)),older(65535))))#9s8ekrce").unwrap();
        let policy = desc.policy();
        let rescue = Some(t!("common-recovery"));
        let later = Some(t!("common-later-layer"));
        assert_ne!(rescue, later);
        // The layer holds one of our Rescue Keys: a rescue.
        let ours = [fp("2522f23c")];
        assert_eq!(layer_word(Some(65_535), &policy, Some(&ours)), rescue);
        // It holds none (an heir's layer): no rescue.
        let others = [fp("fdcd357b")];
        assert_eq!(layer_word(Some(65_535), &policy, Some(&others)), later);
        // Our keys are not known: the neutral word.
        assert_eq!(layer_word(Some(65_535), &policy, None), later);
        // The everyday keys: no word at all.
        assert_eq!(layer_word(None, &policy, Some(&ours)), None);
    }

    #[test]
    fn valid_tokens_only() {
        assert!(valid_token(
            &"A-_9"
                .repeat(10)
                .chars()
                .chain("abc".chars())
                .collect::<String>()
        ));
        assert!(!valid_token("short"));
        assert!(!valid_token(&"a/".repeat(22)[..43]));
    }
}
