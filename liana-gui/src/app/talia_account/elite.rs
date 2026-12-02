//! Elite Services, as Talia for iPhone has them (decided 2026-11-30): one
//! page with the services this client has, each opening its own:
//!
//! - **Co-signing limits**, per vault, in BTC, monthly and yearly
//!   (src/services/cosignLimits.ts, limitPresets.ts). Every change asks for
//!   the code we email and then the authenticator code; the backend applies
//!   a lowered limit at once and a raised one after 24 hours, which can be
//!   cancelled until then. The backend enforces the limits at every co-sign
//!   request: the app never refuses a request because of a limit.
//! - **Vault owners**, the payer's list of the vaults their plan paid for
//!   and who each is for (vaultHolders.ts). A free slot nobody built can be
//!   given to someone else once, by email; after that only our team changes
//!   it, so there is nothing to take back here.
//! - **The setup meeting** of a vault somebody else pays for (setupMeeting.ts),
//!   booked in the app through the same public booking link ([`super::booking`]).
//!
//! The calls and the pure rules are here; the state is in the module above
//! and the pages in `elite_view`.

use chrono::{DateTime, Utc};
use serde_json::{json, Value};

use super::client::{AccountError, Client, Request, Response};

pub const LIMITS_PATH: &str = "/api/vaults/cosign/limits/";
pub const LIMITS_OTP_PATH: &str = "/api/vaults/cosign/limits/otp/";
pub const HOLDERS_PATH: &str = "/api/vaults/holders/";
pub const HOLDERS_INVITE_PATH: &str = "/api/vaults/holders/invite/";
pub const ENTITLEMENT_PATH: &str = "/api/vaults/entitlement/";

/// The one unit a limit is set in. Every change still names it: the backend
/// reads the field.
pub const LIMIT_UNIT: &str = "BTC";

/// The amounts a limit offers, smallest first. 0.01 BTC leads: the standard
/// limit of every Elite vault is 0.01 BTC a month and 0.1 BTC a year.
pub const LIMIT_PRESETS: [&str; 9] = ["0.01", "0.05", "0.1", "0.25", "0.5", "1", "2", "5", "10"];

/// A refusal with the backend's own code and sentence, when it sent them.
pub fn refusal(response: &Response) -> AccountError {
    let body = response.json();
    let text = |name: &str| {
        body.get(name)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    // The billing endpoints say `code` and `detail` where the others say
    // `error` and `message`. Talia: the sentence, which the client may
    // read, as one short line of plain text (decided 2026-12-01).
    AccountError::Refused {
        status: response.status,
        code: text("error").or_else(|| text("code")),
        message: text("message")
            .or_else(|| text("detail"))
            .and_then(|m| crate::services::http::server_words(&m)),
    }
}

// ------------------------------------------------------------------ limits

/// A vault's two limits in BTC, as the backend writes them; "" is no limit.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LimitSet {
    pub monthly: String,
    pub yearly: String,
}

/// A raised limit waiting for its 24 hours.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingLimits {
    pub limits: LimitSet,
    pub effective_at: DateTime<Utc>,
}

/// One vault of the client's and its limits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VaultLimits {
    /// 21st Capital's number for the vault, from our key's path.
    pub account: u64,
    pub network: String,
    /// The client's own number: "Vault 2".
    pub vault_number: u64,
    pub limits: LimitSet,
    pub pending: Option<PendingLimits>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LimitsPage {
    /// The plan is Elite (or Lifetime Elite): limits are its feature.
    pub elite: bool,
    pub vaults: Vec<VaultLimits>,
}

fn time(value: Option<&Value>) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(value?.as_str()?)
        .ok()
        .map(|d| d.with_timezone(&Utc))
}

fn limit_set(value: Option<&Value>) -> LimitSet {
    let field = |name: &str| {
        value
            .and_then(|v| v.get(name))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    LimitSet {
        monthly: field("monthly"),
        yearly: field("yearly"),
    }
}

fn pending(value: Option<&Value>) -> Option<PendingLimits> {
    let v = value.filter(|v| v.is_object())?;
    Some(PendingLimits {
        limits: limit_set(Some(v)),
        effective_at: time(v.get("effective_at"))?,
    })
}

/// The limits page as the backend sends it. A daily limit an older backend
/// still sends is not read: monthly and yearly only.
pub fn parse_limits(body: &Value) -> LimitsPage {
    let vaults = body
        .get("vaults")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|v| {
                    let account = v.get("account")?.as_u64()?;
                    Some(VaultLimits {
                        account,
                        network: v.get("network")?.as_str()?.to_string(),
                        vault_number: v
                            .get("vault_number")
                            .and_then(Value::as_u64)
                            .unwrap_or(account % 10),
                        limits: limit_set(v.get("limits")),
                        pending: pending(v.get("pending")),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    LimitsPage {
        elite: body.get("elite").and_then(Value::as_bool) == Some(true),
        vaults,
    }
}

/// What a change did: applied now, or waiting for its 24 hours.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LimitChange {
    Applied,
    Scheduled(Option<DateTime<Utc>>),
}

pub fn parse_limit_change(body: &Value) -> LimitChange {
    if body.get("status").and_then(Value::as_str) == Some("scheduled") {
        LimitChange::Scheduled(time(body.get("effective_at")))
    } else {
        LimitChange::Applied
    }
}

pub async fn limits(client: &Client) -> Result<LimitsPage, AccountError> {
    let r = client.authed(Request::get(LIMITS_PATH)).await?;
    if !r.ok() {
        return Err(refusal(&r));
    }
    Ok(parse_limits(&r.json()))
}

/// Step one of a change: we email a code.
pub async fn request_limits_code(client: &Client) -> Result<(), AccountError> {
    let r = client
        .authed(Request::post(LIMITS_OTP_PATH, json!({})))
        .await?;
    if !r.ok() {
        return Err(refusal(&r));
    }
    Ok(())
}

fn vault_path(account: u64, network: &str) -> String {
    format!("{LIMITS_PATH}{account}/{network}/")
}

/// The change, with both codes. No daily field: the backend reads a missing
/// one as none.
pub async fn change_limits(
    client: &Client,
    account: u64,
    network: &str,
    limits: &LimitSet,
    email_code: &str,
    authenticator_code: &str,
) -> Result<LimitChange, AccountError> {
    let r = client
        .authed(Request::put(
            vault_path(account, network),
            json!({
                "monthlyLimit": limits.monthly,
                "yearlyLimit": limits.yearly,
                "limitUnit": LIMIT_UNIT,
                "email_otp": email_code.trim(),
                "totp": authenticator_code.trim(),
            }),
        ))
        .await?;
    if !r.ok() {
        return Err(refusal(&r));
    }
    Ok(parse_limit_change(&r.json()))
}

/// Cancel a raise that waits for its 24 hours.
pub async fn cancel_limits_change(
    client: &Client,
    account: u64,
    network: &str,
) -> Result<(), AccountError> {
    let r = client
        .authed(Request::delete(vault_path(account, network)))
        .await?;
    if !r.ok() {
        return Err(refusal(&r));
    }
    Ok(())
}

/// The number a limit holds, or `None` for blank or not a number. A comma
/// is a decimal mark ("0,75" is 0.75 BTC, never 75).
pub fn limit_amount(text: &str) -> Option<f64> {
    let cleaned: String = text
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '\'')
        .map(|c| if c == ',' { '.' } else { c })
        .collect();
    let n: f64 = cleaned.parse().ok()?;
    (n.is_finite() && n > 0.0).then_some(n)
}

/// The preset a stored limit is, by value: the backend may keep "0.50" where
/// the list reads "0.5".
pub fn matching_preset(value: &str) -> Option<&'static str> {
    let n = limit_amount(value)?;
    LIMIT_PRESETS
        .iter()
        .copied()
        .find(|p| limit_amount(p).is_some_and(|p| (p - n).abs() < 1e-9))
}

/// "0.5 BTC", or `None` for no limit.
pub fn limit_text(value: &str) -> Option<String> {
    let n = limit_amount(value)?;
    let shown = match matching_preset(value) {
        Some(preset) => preset.to_string(),
        None => {
            let s = format!("{n:.8}");
            s.trim_end_matches('0').trim_end_matches('.').to_string()
        }
    };
    Some(format!("{shown} {LIMIT_UNIT}"))
}

/// The yearly limit may not be lower than the monthly one; a blank limit is
/// no limit and contradicts nothing.
pub fn limits_contradict(monthly: &str, yearly: &str) -> bool {
    matches!((limit_amount(monthly), limit_amount(yearly)), (Some(m), Some(y)) if y < m)
}

/// A vault of a test network says so: the same number exists on both.
pub fn is_test_network(network: &str) -> bool {
    !matches!(network, "mainnet" | "bitcoin" | "")
}

// ------------------------------------------------------------ vault owners

/// The person a vault of the payer's plan is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Holder {
    pub email: String,
    pub holder_email: Option<String>,
    pub holder_name: String,
    /// Their account is linked: they signed in with that email.
    pub signed_in: bool,
    /// They built the vault: it can never move to anyone else.
    pub built: bool,
}

/// One vault slot of the payer's plan, paid for whether built or not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PayerVault {
    pub vault_number: u64,
    pub account: Option<u64>,
    /// Somebody built it: it can no longer be assigned.
    pub claimed: bool,
    pub tested: bool,
    pub holder: Option<Holder>,
}

fn holder(value: Option<&Value>, built_fallback: bool) -> Option<Holder> {
    let o = value.filter(|v| v.is_object())?;
    o.get("id")?.as_str()?;
    o.get("vault_number")?.as_u64()?;
    let status = o.get("status").and_then(Value::as_str).unwrap_or("invited");
    Some(Holder {
        email: o
            .get("email")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        holder_email: o
            .get("holder_email")
            .and_then(Value::as_str)
            .map(str::to_string),
        holder_name: o
            .get("holder_name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        signed_in: o
            .get("signed_in")
            .and_then(Value::as_bool)
            .unwrap_or(status == "active"),
        built: o
            .get("built")
            .and_then(Value::as_bool)
            .unwrap_or(built_fallback),
    })
}

/// Every paid slot of the client's own plan. An older backend sends no
/// `claimed` and no `built`: a tested vault is what tells it was built.
pub fn parse_holders(body: &Value) -> Vec<PayerVault> {
    let mut vaults: Vec<PayerVault> = body
        .get("vaults")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|v| {
                    let vault_number = v.get("vault_number")?.as_u64()?;
                    let tested = v.get("tested_at").and_then(Value::as_str).is_some();
                    Some(PayerVault {
                        vault_number,
                        account: v.get("account").and_then(Value::as_u64),
                        claimed: v.get("claimed").and_then(Value::as_bool).unwrap_or(tested),
                        tested,
                        holder: holder(v.get("holder"), tested),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    vaults.sort_by_key(|v| v.vault_number);
    vaults
}

/// Who a row of the plan is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Slot {
    /// Somebody else's: their name, and how far they are.
    SomeoneElse { name: String, state: HolderState },
    /// The payer's own: its name here, and whether it is built.
    You { name: Option<String>, built: bool },
    /// Free: nobody built it and nobody was given it.
    NotAssigned,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HolderState {
    NotSignedIn,
    SignedIn,
    Built,
}

/// Their name, else the email the vault was given to.
pub fn holder_name(h: &Holder) -> String {
    let name = h.holder_name.trim();
    if !name.is_empty() {
        return name.to_string();
    }
    h.holder_email.clone().unwrap_or_else(|| h.email.clone())
}

/// What each slot is, the phone's `ownerSlotRows`. `local_name` answers the
/// name a slot carries on this computer.
pub fn slot_of(vault: &PayerVault, local_name: Option<&str>) -> Slot {
    if let Some(h) = &vault.holder {
        let state = if h.built {
            HolderState::Built
        } else if h.signed_in {
            HolderState::SignedIn
        } else {
            HolderState::NotSignedIn
        };
        return Slot::SomeoneElse {
            name: holder_name(h),
            state,
        };
    }
    let built = vault.claimed || vault.tested;
    if built || local_name.is_some() {
        return Slot::You {
            name: local_name.map(str::to_string),
            built,
        };
    }
    Slot::NotAssigned
}

pub fn email_looks_valid(email: &str) -> bool {
    let email = email.trim();
    let Some((user, domain)) = email.split_once('@') else {
        return false;
    };
    !user.is_empty()
        && !email.chars().any(char::is_whitespace)
        && !domain.contains('@')
        && domain
            .split_once('.')
            .is_some_and(|(a, b)| !a.is_empty() && !b.is_empty())
}

pub async fn holders(client: &Client) -> Result<Vec<PayerVault>, AccountError> {
    let r = client.authed(Request::get(HOLDERS_PATH)).await?;
    if !r.ok() {
        return Err(refusal(&r));
    }
    Ok(parse_holders(&r.json()))
}

/// Give a free slot to someone else, once. The backend asks for two-factor
/// on the payer's account (`2FA_REQUIRED`).
pub async fn assign(client: &Client, vault_number: u64, email: &str) -> Result<(), AccountError> {
    let r = client
        .authed(Request::post(
            HOLDERS_INVITE_PATH,
            json!({ "vault_number": vault_number, "email": email.trim() }),
        ))
        .await?;
    if !r.ok() {
        return Err(refusal(&r));
    }
    Ok(())
}

/// The refusal that asks for two-factor first.
pub fn needs_two_factor(error: &AccountError) -> bool {
    matches!(error, AccountError::Refused { code: Some(code), .. } if code == "2FA_REQUIRED")
}

// ----------------------------------------------------------- setup meeting

/// A setup meeting to book for a vault somebody else pays for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MeetingOffer {
    pub vault_number: u64,
    /// The booking link; "" once there is nothing to book.
    pub booking_url: String,
    /// The meeting that stands, while it counts.
    pub booked_at: Option<DateTime<Utc>>,
}

/// A booked meeting counts until two hours after its start.
pub const SESSION_GRACE_SECS: i64 = 2 * 60 * 60;

pub fn is_upcoming(start: DateTime<Utc>, now: DateTime<Utc>) -> bool {
    start.timestamp() + SESSION_GRACE_SECS > now.timestamp()
}

/// The meeting to offer from the entitlement's holdings: one that still
/// needs booking first, then the lowest vault number. Nothing when the
/// backend sends no link and no meeting.
pub fn meeting_offer(body: &Value, now: DateTime<Utc>) -> Option<MeetingOffer> {
    let holdings = body.get("holdings").and_then(Value::as_array)?;
    let mut offers: Vec<MeetingOffer> = holdings
        .iter()
        .filter_map(|h| {
            h.get("payer_id")?.as_u64()?;
            let vault_number = h.get("vault_number")?.as_u64()?;
            let m = h.get("setup_meeting").filter(|m| m.is_object())?;
            // Talia: a meeting link opens only as an https page (decided
            // 2026-12-01): anything else from the server is no link.
            let booking_url = m
                .get("booking_url")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
                .to_string();
            let booking_url = if booking_url.starts_with("https://") {
                booking_url
            } else {
                String::new()
            };
            let booked_at = time(m.get("booked_at")).filter(|t| is_upcoming(*t, now));
            if booking_url.is_empty() && booked_at.is_none() {
                return None;
            }
            Some(MeetingOffer {
                vault_number,
                booking_url,
                booked_at,
            })
        })
        .collect();
    offers.sort_by_key(|o| {
        let needs_booking = o.booked_at.is_none() && !o.booking_url.is_empty();
        (if needs_booking { 0 } else { 1 }, o.vault_number)
    });
    offers.into_iter().next()
}

/// The setup meeting of a vault somebody else pays for, if there is one.
pub async fn meeting(client: &Client) -> Result<Option<MeetingOffer>, AccountError> {
    let r = client
        .authed(Request::get(format!("{ENTITLEMENT_PATH}?network=mainnet")))
        .await?;
    if !r.ok() {
        return Err(refusal(&r));
    }
    Ok(meeting_offer(&r.json(), Utc::now()))
}

/// What the Elite Services row and page hold for this client.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EliteInfo {
    /// The client's plan has vault slots of their own: Vault owners shows.
    pub own_plan_slots: bool,
    pub meeting: Option<MeetingOffer>,
}

/// Both questions at once. Each that cannot be answered (offline, an older
/// backend) leaves its part out, as on the phone; only a refused session is
/// an error.
pub async fn elite_info(client: &Client) -> Result<EliteInfo, AccountError> {
    let slots = match holders(client).await {
        Ok(vaults) => !vaults.is_empty(),
        Err(AccountError::Expired) => return Err(AccountError::Expired),
        Err(_) => false,
    };
    let meeting = match meeting(client).await {
        Ok(m) => m,
        Err(AccountError::Expired) => return Err(AccountError::Expired),
        Err(_) => None,
    };
    Ok(EliteInfo {
        own_plan_slots: slots,
        meeting,
    })
}

#[cfg(test)]
mod tests {
    use super::super::client::mock::*;
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn limits_are_read_per_vault() {
        let body = json!({
            "elite": true,
            "vaults": [
                {"account": 1017, "network": "mainnet", "vault_number": 1,
                 "limits": {"monthly": "0.01", "yearly": "0.1", "daily": "", "unit": "BTC"},
                 "pending": null},
                {"account": 1022, "network": "testnet4",
                 "limits": {"monthly": "0.05", "yearly": ""},
                 "pending": {"monthly": "0.5", "yearly": "2", "requested_at": "2026-11-30T10:00:00Z",
                             "effective_at": "2026-12-01T10:00:00Z"}},
                {"account": "x", "network": "mainnet"}
            ]
        });
        let page = parse_limits(&body);
        assert!(page.elite);
        assert_eq!(page.vaults.len(), 2);
        assert_eq!(page.vaults[0].limits.monthly, "0.01");
        assert_eq!(page.vaults[0].pending, None);
        // A missing number reads from the account, as on the phone.
        assert_eq!(page.vaults[1].vault_number, 2);
        let p = page.vaults[1].pending.as_ref().unwrap();
        assert_eq!(p.limits.yearly, "2");
        assert_eq!(
            p.effective_at,
            Utc.with_ymd_and_hms(2026, 12, 1, 10, 0, 0).unwrap()
        );
        assert!(!parse_limits(&json!({})).elite);
    }

    #[test]
    fn a_change_is_applied_or_scheduled() {
        assert_eq!(
            parse_limit_change(&json!({"status": "applied"})),
            LimitChange::Applied
        );
        assert_eq!(
            parse_limit_change(
                &json!({"status": "scheduled", "effective_at": "2026-12-01T10:00:00Z"})
            ),
            LimitChange::Scheduled(Some(Utc.with_ymd_and_hms(2026, 12, 1, 10, 0, 0).unwrap()))
        );
    }

    #[tokio::test]
    async fn a_change_sends_both_codes_and_no_daily_limit() {
        let (client, server, store, _log) = rig();
        store.put(&session("a1", "r1", NOW + 1000));
        server.answer(200, json!({"status": "scheduled"}));
        let limits = LimitSet {
            monthly: "0.5".into(),
            yearly: "1".into(),
        };
        let change = change_limits(&client, 1017, "mainnet", &limits, " 123456", "654321 ")
            .await
            .unwrap();
        assert_eq!(change, LimitChange::Scheduled(None));
        let sent = server.requests();
        assert_eq!(sent[0].path, "/api/vaults/cosign/limits/1017/mainnet/");
        assert_eq!(sent[0].method, super::super::client::Method::Put);
        assert_eq!(
            sent[0].body,
            Some(
                json!({"monthlyLimit": "0.5", "yearlyLimit": "1", "limitUnit": "BTC",
                        "email_otp": "123456", "totp": "654321"})
            )
        );
        // A wrong code comes back with the backend's code and sentence.
        server.answer(
            400,
            json!({"error": "INVALID_TOTP", "message": "That authenticator code is not right."}),
        );
        let err = change_limits(&client, 1017, "mainnet", &limits, "1", "2")
            .await
            .unwrap_err();
        assert_eq!(
            err,
            AccountError::Refused {
                status: 400,
                code: Some("INVALID_TOTP".into()),
                message: Some("That authenticator code is not right.".into()),
            }
        );
        server.answer(200, json!({"limits": {"monthly": "0.01", "yearly": "0.1"}}));
        cancel_limits_change(&client, 1017, "mainnet")
            .await
            .unwrap();
        assert_eq!(
            server.requests()[2].method,
            super::super::client::Method::Delete
        );
    }

    #[test]
    fn limit_amounts_and_presets() {
        assert_eq!(limit_amount("0,75"), Some(0.75));
        assert_eq!(limit_amount(" 1 "), Some(1.0));
        assert_eq!(limit_amount(""), None);
        assert_eq!(limit_amount("0"), None);
        assert_eq!(limit_amount("abc"), None);
        assert_eq!(matching_preset("0.50"), Some("0.5"));
        assert_eq!(matching_preset("0.75"), None);
        assert_eq!(limit_text("0.10").as_deref(), Some("0.1 BTC"));
        assert_eq!(limit_text("0.75").as_deref(), Some("0.75 BTC"));
        assert_eq!(limit_text(""), None);
        assert!(limits_contradict("0.5", "0.1"));
        assert!(!limits_contradict("0.01", "0.1"));
        assert!(!limits_contradict("", "0.1"));
        assert!(!limits_contradict("0.5", ""));
        assert!(is_test_network("testnet4"));
        assert!(!is_test_network("mainnet"));
    }

    #[test]
    fn owners_rows_follow_the_phone() {
        let body = json!({"hosted": [], "held": [], "vaults": [
            {"vault_number": 3, "account": 1023, "claimed": false, "tested_at": null, "holder": null},
            {"vault_number": 1, "account": 1021, "claimed": true, "holder": null},
            {"vault_number": 2, "account": 1022, "claimed": false,
             "holder": {"id": "h1", "vault_number": 2, "email": "alex@example.com", "status": "invited",
                        "holder_name": "", "signed_in": true, "built": false}},
            {"vault_number": 4, "tested_at": "2026-10-01T00:00:00Z",
             "holder": {"id": "h2", "vault_number": 4, "email": "sam@example.com",
                        "holder_name": "Sam Example", "status": "active"}},
            {"account": 1}
        ]});
        let vaults = parse_holders(&body);
        assert_eq!(
            vaults.iter().map(|v| v.vault_number).collect::<Vec<_>>(),
            vec![1, 2, 3, 4]
        );
        assert_eq!(
            slot_of(&vaults[0], None),
            Slot::You {
                name: None,
                built: true
            }
        );
        assert_eq!(
            slot_of(&vaults[1], None),
            Slot::SomeoneElse {
                name: "alex@example.com".into(),
                state: HolderState::SignedIn
            }
        );
        assert_eq!(slot_of(&vaults[2], None), Slot::NotAssigned);
        // A free slot that is the vault open here is the payer's own.
        assert_eq!(
            slot_of(&vaults[2], Some("Savings")),
            Slot::You {
                name: Some("Savings".into()),
                built: false
            }
        );
        // An older backend: a tested vault was built.
        assert_eq!(
            slot_of(&vaults[3], None),
            Slot::SomeoneElse {
                name: "Sam Example".into(),
                state: HolderState::Built
            }
        );
    }

    #[test]
    fn two_factor_refusals_and_emails() {
        let r = Response {
            status: 403,
            body: serde_json::to_vec(&json!({"error": "2FA_REQUIRED", "message": "x"})).unwrap(),
        };
        assert!(needs_two_factor(&refusal(&r)));
        assert!(!needs_two_factor(&AccountError::Status(403)));
        // The backend's sentence reaches the client as one short line.
        let r = Response {
            status: 400,
            body: serde_json::to_vec(
                &json!({"detail": format!("Too\nlong \u{202e}{}", "z".repeat(900))}),
            )
            .unwrap(),
        };
        let AccountError::Refused {
            message: Some(message),
            ..
        } = refusal(&r)
        else {
            panic!("a refusal with its sentence");
        };
        assert!(message.starts_with("Too long z"));
        assert_eq!(
            message.chars().count(),
            crate::services::http::MAX_SERVER_WORDS
        );
        assert!(email_looks_valid("alex@example.com"));
        assert!(!email_looks_valid("alex@example"));
        assert!(!email_looks_valid("alex example@x.com"));
        assert!(!email_looks_valid("@example.com"));
    }

    #[test]
    fn the_meeting_to_offer() {
        let now = Utc.with_ymd_and_hms(2026, 11, 30, 12, 0, 0).unwrap();
        let link = "https://21stcapital.com/book-appointment/ca663fbb-4e29-4338-9fe2-94a00c07dc5d";
        let body = json!({"holdings": [
            {"payer_id": 1, "vault_number": 3, "setup_meeting": {"booking_url": link, "booked_at": null}},
            {"payer_id": 1, "vault_number": 2,
             "setup_meeting": {"booking_url": link, "booked_at": "2026-12-02T09:00:00Z"}},
            {"payer_id": 1, "vault_number": 1}
        ]});
        // One that still needs booking comes first.
        let offer = meeting_offer(&body, now).unwrap();
        assert_eq!(offer.vault_number, 3);
        assert_eq!(offer.booked_at, None);
        // A meeting long past counts no more; nothing to book: no offer.
        let body = json!({"holdings": [
            {"payer_id": 1, "vault_number": 2,
             "setup_meeting": {"booking_url": "", "booked_at": "2026-11-29T09:00:00Z"}}
        ]});
        assert_eq!(meeting_offer(&body, now), None);
        assert_eq!(meeting_offer(&json!({}), now), None);
        // Under two hours after its start, it still stands.
        let body = json!({"holdings": [
            {"payer_id": 1, "vault_number": 2,
             "setup_meeting": {"booking_url": "", "booked_at": "2026-11-30T11:00:00Z"}}
        ]});
        assert!(meeting_offer(&body, now).unwrap().booked_at.is_some());
    }
}
