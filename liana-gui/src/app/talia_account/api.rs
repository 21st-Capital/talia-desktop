//! The 21st Capital account calls Talia Desktop makes, the same endpoints
//! Talia for iPhone calls (src/services/companyAuth.ts, settingsApi.ts,
//! billing.ts, inheritance.ts), and pure readers of their answers.

use chrono::{DateTime, Utc};
use serde_json::{json, Value};

use super::client::{session_from_answer, AccountError, Client, Request, SignIn};

pub const OTP_PATH: &str = "/api/auth/login/otp/";
pub const VERIFY_OTP_PATH: &str = "/api/auth/login/verify-otp/";
pub const VERIFY_MFA_PATH: &str = "/api/auth/login/verify-mfa/";
pub const RECOVER_MFA_PATH: &str = "/api/auth/login/2fa/recover/";
pub const PROFILE_PATH: &str = "/api/auth/user/profile/";
pub const BASIC_INFO_PATH: &str = "/api/auth/user/basic-info/";
pub const PROFILE_UPDATE_PATH: &str = "/api/auth/user/profile/update/";
pub const REQUEST_DELETION_PATH: &str = "/api/auth/user/account/request-deletion/";
pub const SUBSCRIPTIONS_PATH: &str = "/api/billing/subscriptions/my/";
pub const ESTATE_OVERVIEW_PATH: &str = "/api/automations/estate-plan/overview/";

/// One filed plan's PDF.
pub fn estate_pdf_path(submission: u64) -> String {
    format!("/api/automations/inheritance-protocol/{submission}/pdf/")
}

// ------------------------------------------------------------------ sign-in

/// Ask for a 6-digit code by email (10 minutes, single use).
pub async fn request_code(client: &Client, email: &str) -> Result<(), AccountError> {
    let r = client
        .public(Request::post(OTP_PATH, json!({ "email": email })))
        .await?;
    match r.status {
        429 => Err(AccountError::TooManyAttempts),
        _ if r.ok() => Ok(()),
        s => Err(AccountError::Status(s)),
    }
}

/// What the emailed code answered: signed in, or the authenticator next.
pub fn read_code_answer(body: &Value, email: &str, now_ms: i64) -> Result<Answer, AccountError> {
    if body.get("requires_mfa").and_then(Value::as_bool) == Some(true) {
        let token = body
            .get("temp_token")
            .or_else(|| body.get("tempToken"))
            .and_then(Value::as_str)
            .filter(|t| !t.is_empty())
            .ok_or(AccountError::MfaWithoutToken)?;
        return Ok(Answer::NeedsAuthenticator(token.to_string()));
    }
    session_from_answer(body, email, now_ms)
        .map(Answer::Session)
        .ok_or(AccountError::NoAccessToken)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    Session(super::client::Session),
    NeedsAuthenticator(String),
}

async fn finish(client: &Client, answer: Answer) -> Result<SignIn, AccountError> {
    match answer {
        Answer::Session(session) => client.keep(session).await.map(SignIn::Done),
        Answer::NeedsAuthenticator(temp_token) => Ok(SignIn::NeedsAuthenticator { temp_token }),
    }
}

/// The emailed code.
pub async fn verify_code(client: &Client, email: &str, code: &str) -> Result<SignIn, AccountError> {
    let r = client
        .public(Request::post(
            VERIFY_OTP_PATH,
            json!({ "email": email, "code": code }),
        ))
        .await?;
    match r.status {
        401 => return Err(AccountError::InvalidCode),
        429 => return Err(AccountError::TooManyAttempts),
        _ if !r.ok() => return Err(AccountError::Status(r.status)),
        _ => {}
    }
    let answer = read_code_answer(&r.json(), email, client.now_ms())?;
    finish(client, answer).await
}

/// The authenticator code, with the temporary token of the emailed step.
pub async fn verify_authenticator(
    client: &Client,
    email: &str,
    temp_token: &str,
    code: &str,
) -> Result<SignIn, AccountError> {
    let r = client
        .public(Request::post(
            VERIFY_MFA_PATH,
            json!({ "temp_token": temp_token, "otp_code": code }),
        ))
        .await?;
    match r.status {
        400 | 401 => return Err(AccountError::WrongAuthenticatorCode),
        _ if !r.ok() => return Err(AccountError::Status(r.status)),
        _ => {}
    }
    let session = session_from_answer(&r.json(), email, client.now_ms())
        .ok_or(AccountError::NoAccessToken)?;
    finish(client, Answer::Session(session)).await
}

/// A one-time recovery code instead of the authenticator.
pub async fn verify_recovery_code(
    client: &Client,
    email: &str,
    temp_token: &str,
    code: &str,
) -> Result<SignIn, AccountError> {
    let r = client
        .public(
            Request::post(RECOVER_MFA_PATH, json!({ "recovery_code": code })).bearer(temp_token),
        )
        .await?;
    match r.status {
        400 | 401 => return Err(AccountError::WrongRecoveryCode),
        _ if !r.ok() => return Err(AccountError::Status(r.status)),
        _ => {}
    }
    let session = session_from_answer(&r.json(), email, client.now_ms())
        .ok_or(AccountError::NoAccessToken)?;
    finish(client, Answer::Session(session)).await
}

// ------------------------------------------------------------------ profile

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Profile {
    pub email: String,
    pub first_name: String,
    pub last_name: String,
    pub phone_number: String,
    /// The English name the backend stores.
    pub country: String,
    /// Staff-assigned Lifetime Elite: full Elite with no subscription row.
    pub lifetime_elite: bool,
}

fn text(value: Option<&Value>) -> String {
    value
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

pub fn parse_profile(body: &Value) -> Profile {
    let p = body.get("profile").unwrap_or(&Value::Null);
    Profile {
        email: text(p.get("email")),
        first_name: text(p.get("first_name")),
        last_name: text(p.get("last_name")),
        phone_number: text(p.get("phone_number")),
        country: text(p.get("country")),
        lifetime_elite: p.get("lifetime_elite").and_then(Value::as_bool) == Some(true),
    }
}

pub async fn profile(client: &Client) -> Result<Profile, AccountError> {
    let r = client.authed(Request::get(PROFILE_PATH)).await?;
    if !r.ok() {
        return Err(AccountError::Status(r.status));
    }
    Ok(parse_profile(&r.json()))
}

/// Which of the two saves failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveError {
    Name(AccountError),
    Details(AccountError),
}

/// Save name, phone and country: two PATCHes, as the website does. The
/// country goes as its English name.
pub async fn save_profile(
    client: &Client,
    first_name: &str,
    last_name: &str,
    phone_number: &str,
    country: Option<&str>,
) -> Result<(), SaveError> {
    let r = client
        .authed(Request::patch(
            BASIC_INFO_PATH,
            json!({ "first_name": first_name, "last_name": last_name }),
        ))
        .await
        .map_err(SaveError::Name)?;
    if !r.ok() {
        return Err(SaveError::Name(AccountError::Status(r.status)));
    }
    let phone = (!phone_number.is_empty()).then_some(phone_number);
    let r = client
        .authed(Request::patch(
            PROFILE_UPDATE_PATH,
            json!({ "phone_number": phone, "country": country }),
        ))
        .await
        .map_err(SaveError::Details)?;
    if !r.ok() {
        return Err(SaveError::Details(AccountError::Status(r.status)));
    }
    Ok(())
}

/// The deletion is confirmed by a link we email: nothing is deleted here.
pub async fn request_deletion(client: &Client) -> Result<(), AccountError> {
    let r = client
        .authed(Request::post(REQUEST_DELETION_PATH, json!({})))
        .await?;
    if !r.ok() {
        return Err(AccountError::Status(r.status));
    }
    Ok(())
}

// --------------------------------------------------------------- membership

/// One membership row (billing.ts `Subscription`). The desktop shows the
/// plan, its price and when it renews (decided 2026-11-30); never a renewal
/// switch or a cancellation, and payments only on our website.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Plan {
    pub id: String,
    pub plan_name: Option<String>,
    pub tier: Option<String>,
    pub status: String,
    pub end_at: Option<DateTime<Utc>>,
    /// The client's card plan renews itself.
    pub auto_renew: bool,
    /// The plan's yearly price: the row's own list price (the backend keeps
    /// `amount` as the plan's list price, promotions aside), else the plan
    /// item's price from the plans list.
    pub amount: Option<f64>,
    /// "STRIPE", "BTC", "APPLE".
    pub provider: Option<String>,
    /// The backend offers a renewal checkout for this plan (an older
    /// backend says nothing: none).
    pub renewal_available: bool,
    /// The backend offers this Premium plan the upgrade to Elite.
    pub elite_upgrade_available: bool,
    /// A staff-assigned Lifetime Elite membership.
    pub lifetime: bool,
    /// A plan somebody else pays for, for a vault of this client's.
    pub held: bool,
    pub held_of: Option<String>,
    pub payer_name: Option<String>,
    pub vault_number: Option<i64>,
}

/// What the app calls a Lifetime Elite membership, whatever the server sends.
pub const LIFETIME_PLAN_NAME: &str = "Lifetime Elite";

fn date(value: Option<&Value>) -> Option<DateTime<Utc>> {
    let s = value?.as_str()?;
    DateTime::parse_from_rfc3339(s)
        .map(|d| d.with_timezone(&Utc))
        .ok()
        .or_else(|| {
            chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d")
                .ok()
                .and_then(|d| d.and_hms_opt(0, 0, 0))
                .map(|d| d.and_utc())
        })
}

/// The list as the server sends it (a bare list or `results`); rows without
/// an id or a status are left out.
pub fn parse_subscriptions(body: &Value) -> Vec<Plan> {
    let list = body
        .as_array()
        .or_else(|| body.get("results").and_then(Value::as_array));
    let Some(list) = list else {
        return Vec::new();
    };
    list.iter()
        .filter_map(|o| {
            let id = o.get("id")?.as_str()?.to_string();
            let status = o.get("status")?.as_str()?.to_string();
            let nested = o
                .get("plan_item")
                .and_then(|p| p.get("name"))
                .and_then(Value::as_str);
            let raw_name = o
                .get("plan_item_name")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .or(nested)
                .map(str::to_string);
            let meta = o.get("metadata");
            let meta_str = |name: &str| {
                meta.and_then(|m| m.get(name))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
            };
            let lifetime = id == "lifetime-elite"
                || meta
                    .and_then(|m| m.get("lifetime_elite"))
                    .and_then(Value::as_bool)
                    == Some(true);
            let held_of = meta_str("held_of");
            let held = id.starts_with("held-") || held_of.is_some();
            Some(Plan {
                plan_name: if lifetime {
                    Some(LIFETIME_PLAN_NAME.to_string())
                } else {
                    raw_name
                },
                tier: o.get("tier").and_then(Value::as_str).map(str::to_string),
                status,
                end_at: date(o.get("end_at")),
                auto_renew: o.get("auto_renew").and_then(Value::as_bool) == Some(true),
                // DRF writes a decimal as a string ("995.00").
                amount: o
                    .get("amount")
                    .and_then(|a| a.as_f64().or_else(|| a.as_str()?.trim().parse().ok()))
                    .filter(|a: &f64| a.is_finite() && *a > 0.0),
                provider: o
                    .get("provider")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                renewal_available: o.get("renewal_available").and_then(Value::as_bool)
                    == Some(true),
                elite_upgrade_available: o.get("elite_upgrade_available").and_then(Value::as_bool)
                    == Some(true),
                lifetime,
                held,
                payer_name: if held { meta_str("payer_name") } else { None },
                held_of: if held { held_of } else { None },
                vault_number: meta
                    .and_then(|m| m.get("vault_number"))
                    .and_then(Value::as_i64),
                id,
            })
        })
        .collect()
}

/// The server adds its lifetime row only when a member has no other rows,
/// so the profile's flag supplies it, first.
pub fn with_lifetime_membership(plans: Vec<Plan>, lifetime_elite: bool) -> Vec<Plan> {
    if !lifetime_elite || plans.iter().any(|p| p.lifetime) {
        return plans;
    }
    let mut all = vec![Plan {
        id: "lifetime-elite".into(),
        plan_name: Some(LIFETIME_PLAN_NAME.into()),
        tier: Some("elite".into()),
        status: "ACTIVE".into(),
        lifetime: true,
        ..Plan::default()
    }];
    all.extend(plans);
    all
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Membership {
    Active,
    Ended(DateTime<Utc>),
    Inactive,
}

/// A row as a read-only status: active (status active and not past its
/// end), ended on a date, or not active.
pub fn membership_state(plan: &Plan, now: DateTime<Utc>) -> Membership {
    let active = plan.status.eq_ignore_ascii_case("active") && plan.end_at.is_none_or(|e| e > now);
    if plan.lifetime || active {
        return Membership::Active;
    }
    match plan.end_at {
        Some(end) if end <= now => Membership::Ended(end),
        _ => Membership::Inactive,
    }
}

/// The plan's own name, without an older backend's "(plan of x@y)" ending
/// or a "paid for by" ending (that goes on the line under it).
pub fn plan_title(plan: &Plan) -> Option<String> {
    let name = plan.plan_name.as_deref()?.trim();
    let mut name = name.to_string();
    if plan.held {
        for marker in ["(plan of ", ", paid for by ", ", bezahlt von "] {
            if let Some(at) = name.to_lowercase().find(marker) {
                name.truncate(at);
            }
        }
    }
    let name = name.trim().to_string();
    (!name.is_empty()).then_some(name)
}

/// The vaults a plan includes, by tier or name (Premium 1, Elite 2, Elite
/// Plus 3): the larger of the two.
pub fn tier_vault_limit(tier: Option<&str>, plan_name: Option<&str>) -> u8 {
    let key = tier
        .unwrap_or_default()
        .to_lowercase()
        .replace([' ', '_'], "-");
    let from_tier = match key.as_str() {
        "elite-plus" => 3,
        "elite" => 2,
        "premium" => 1,
        _ => 0,
    };
    let name = plan_name.unwrap_or_default().to_lowercase();
    let from_name = if name.contains("elite") && name.contains("plus") {
        3
    } else if name.contains("elite") {
        2
    } else if name.contains("premium") {
        1
    } else {
        0
    };
    from_tier.max(from_name)
}

pub async fn plans(client: &Client) -> Result<Vec<Plan>, AccountError> {
    let r = client.authed(Request::get(SUBSCRIPTIONS_PATH)).await?;
    if !r.ok() {
        return Err(AccountError::Status(r.status));
    }
    Ok(parse_subscriptions(&r.json()))
}

/// The membership as the page shows it: the plans, with the lifetime row
/// from the profile. A failed profile read leaves the list as it came.
pub async fn membership(client: &Client) -> Result<Vec<Plan>, AccountError> {
    let mut list = plans(client).await?;
    let lifetime = match profile(client).await {
        Ok(p) => p.lifetime_elite,
        Err(AccountError::Expired) => return Err(AccountError::Expired),
        Err(_) => false,
    };
    // A row without its price takes its plan item's from the plans list.
    // A list that cannot be read leaves the row without one.
    if list
        .iter()
        .any(|p| p.amount.is_none() && !p.lifetime && !p.held)
    {
        if let Ok(items) = plan_items(client).await {
            fill_prices(&mut list, &items);
        }
    }
    Ok(with_lifetime_membership(list, lifetime))
}

pub const PLANS_PATH: &str = "/api/billing/plans/";

/// One item of the plans 21st Capital sells, as `/api/billing/plans/` lists
/// it: its exact name, its type and its price.
#[derive(Debug, Clone, PartialEq)]
pub struct PlanItem {
    pub name: String,
    pub kind: String,
    pub base_price: Option<f64>,
}

/// Every item of every plan, as the iPhone app reads the list.
pub fn parse_plan_items(body: &Value) -> Vec<PlanItem> {
    body.as_array()
        .map(|plans| {
            plans
                .iter()
                .filter_map(|p| p.get("items")?.as_array())
                .flatten()
                .filter_map(|i| {
                    Some(PlanItem {
                        name: i.get("name")?.as_str()?.to_string(),
                        kind: i
                            .get("type")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string(),
                        base_price: i
                            .get("base_price")
                            .and_then(|b| b.as_f64().or_else(|| b.as_str()?.trim().parse().ok())),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The yearly price of a plan item, by its exact name.
pub fn list_price(items: &[PlanItem], name: &str) -> Option<f64> {
    items
        .iter()
        .find(|i| i.name == name && i.kind == "ANNUAL_SUBSCRIPTION")
        .and_then(|i| i.base_price)
        .filter(|p| p.is_finite() && *p > 0.0)
}

fn fill_prices(plans: &mut [Plan], items: &[PlanItem]) {
    for plan in plans.iter_mut().filter(|p| p.amount.is_none()) {
        if let Some(name) = &plan.plan_name {
            plan.amount = list_price(items, name);
        }
    }
}

/// The plans list is public: it needs no session.
pub async fn plan_items(client: &Client) -> Result<Vec<PlanItem>, AccountError> {
    let r = client.public(Request::get(PLANS_PATH)).await?;
    if !r.ok() {
        return Err(AccountError::Status(r.status));
    }
    Ok(parse_plan_items(&r.json()))
}

/// A price as money is written: "995", or "797.50" with cents.
pub fn price_words(amount: f64) -> String {
    let plain = if (amount - amount.round()).abs() < 0.005 {
        format!("{:.0}", amount.round())
    } else {
        format!("{amount:.2}")
    };
    liana_ui::component::amount::write_money(&plain)
}

/// The client's own plan, billed: a price and renewal to show. Never a
/// Lifetime Elite membership or a plan somebody else pays for.
pub fn is_billed(plan: &Plan) -> bool {
    !plan.lifetime && !plan.held
}

/// Paid in bitcoin: no card renews it, so we email a renewal link.
pub fn paid_with_bitcoin(plan: &Plan) -> bool {
    plan.provider
        .as_deref()
        .is_some_and(|p| p.eq_ignore_ascii_case("BTC"))
}

// --------------------------------------------------------------- Estate Plan

/// A filed plan as the overview names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanRef {
    pub id: u64,
    pub name: Option<String>,
    /// Filed and not reopened by staff: a replacement needs staff.
    pub locked: bool,
}

/// One of the client's vaults with us, and the plan covering it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EstateVault {
    /// 21st Capital's own number for the vault (our keys' account).
    pub account: u64,
    pub vault_number: Option<u64>,
    pub is_active: bool,
    pub plan: Option<PlanRef>,
    pub covered_by_all_plan: bool,
    pub can_submit: bool,
    /// The vault is for someone else, who files its plan themselves.
    pub held_by: Option<String>,
    /// Talia: the vault's network, where the server names it (decided
    /// 2026-12-01).
    pub network: Option<liana::miniscript::bitcoin::Network>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EstateOverview {
    pub vaults: Vec<EstateVault>,
    pub all_vaults_plan: Option<PlanRef>,
}

fn plan_ref(value: Option<&Value>) -> Option<PlanRef> {
    let o = value?;
    Some(PlanRef {
        id: o.get("id")?.as_u64()?,
        name: o
            .get("name")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        locked: o.get("locked").and_then(Value::as_bool) == Some(true),
    })
}

pub fn parse_estate_overview(body: &Value) -> EstateOverview {
    let mut vaults: Vec<EstateVault> = body
        .get("vaults")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|v| {
                    Some(EstateVault {
                        account: v.get("account")?.as_u64()?,
                        vault_number: v.get("vault_number").and_then(Value::as_u64),
                        is_active: v.get("is_active").and_then(Value::as_bool) == Some(true),
                        plan: plan_ref(v.get("plan")),
                        covered_by_all_plan: v.get("covered_by_all_plan").and_then(Value::as_bool)
                            == Some(true),
                        can_submit: v.get("can_submit").and_then(Value::as_bool) == Some(true),
                        held_by: v
                            .get("held_by")
                            .and_then(Value::as_str)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string),
                        network: v
                            .get("network")
                            .and_then(Value::as_str)
                            .and_then(super::estate::overview_network),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    vaults.sort_by_key(|v| v.vault_number.unwrap_or(99));
    EstateOverview {
        vaults,
        all_vaults_plan: plan_ref(body.get("all_vaults_plan")),
    }
}

pub async fn estate_overview(client: &Client) -> Result<EstateOverview, AccountError> {
    let r = client.authed(Request::get(ESTATE_OVERVIEW_PATH)).await?;
    if !r.ok() {
        return Err(AccountError::Status(r.status));
    }
    Ok(parse_estate_overview(&r.json()))
}

/// Talia: the largest Estate Plan PDF taken (decided 2026-12-01).
pub const MAX_PDF_BYTES: usize = 20 * 1024 * 1024;

/// A filed plan's PDF, as bytes. Only a PDF is taken.
pub async fn estate_pdf(client: &Client, submission: u64) -> Result<Vec<u8>, AccountError> {
    let mut request = Request::get(estate_pdf_path(submission));
    request.max_bytes = Some(MAX_PDF_BYTES);
    let r = client.authed(request).await?;
    if !r.ok() {
        return Err(AccountError::Status(r.status));
    }
    if !r.body.starts_with(b"%PDF") {
        return Err(AccountError::Status(r.status));
    }
    Ok(r.body)
}

#[cfg(test)]
mod tests {
    use super::super::client::mock::*;
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn the_code_answer_is_a_session_or_the_authenticator() {
        let body = json!({"requires_mfa": true, "temp_token": "t1"});
        assert_eq!(
            read_code_answer(&body, "a@b.c", NOW),
            Ok(Answer::NeedsAuthenticator("t1".into()))
        );
        let body = json!({"requires_mfa": true, "tempToken": "t2"});
        assert_eq!(
            read_code_answer(&body, "a@b.c", NOW),
            Ok(Answer::NeedsAuthenticator("t2".into()))
        );
        assert_eq!(
            read_code_answer(&json!({"requires_mfa": true}), "a@b.c", NOW),
            Err(AccountError::MfaWithoutToken)
        );
        assert_eq!(
            read_code_answer(&json!({}), "a@b.c", NOW),
            Err(AccountError::NoAccessToken)
        );
        let Ok(Answer::Session(s)) =
            read_code_answer(&json!({"access": "a", "refresh": "r"}), "a@b.c", NOW)
        else {
            panic!("a session");
        };
        assert_eq!(s.refresh_token.as_deref(), Some("r"));
    }

    #[tokio::test]
    async fn sign_in_by_code_then_authenticator_saves_the_session() {
        let (client, server, store, _log) = rig();
        server.answer(200, json!({}));
        request_code(&client, "ada@example.com").await.unwrap();
        assert_eq!(
            server.requests()[0].body,
            Some(json!({"email": "ada@example.com"}))
        );

        server.answer(200, json!({"requires_mfa": true, "temp_token": "tmp"}));
        let step = verify_code(&client, "ada@example.com", "123456")
            .await
            .unwrap();
        assert_eq!(
            step,
            SignIn::NeedsAuthenticator {
                temp_token: "tmp".into()
            }
        );
        assert!(store.session().is_none());

        server.answer(
            200,
            json!({"access_token": "a1", "refresh_token": "r1",
                   "user": {"email": "ada@example.com", "first_name": "Ada"}}),
        );
        let done = verify_authenticator(&client, "ada@example.com", "tmp", "654321")
            .await
            .unwrap();
        let SignIn::Done(who) = done else {
            panic!("signed in")
        };
        assert_eq!(who.first_name, "Ada");
        let sent = server.requests();
        assert_eq!(sent[2].path, VERIFY_MFA_PATH);
        assert_eq!(
            sent[2].body,
            Some(json!({"temp_token": "tmp", "otp_code": "654321"}))
        );
        assert_eq!(
            store.session().unwrap().refresh_token.as_deref(),
            Some("r1")
        );
    }

    #[tokio::test]
    async fn sign_in_refusals_read_as_the_phone_reads_them() {
        let (client, server, _store, _log) = rig();
        server.answer(429, json!({}));
        assert_eq!(
            request_code(&client, "a@b.c").await,
            Err(AccountError::TooManyAttempts)
        );
        server.answer(401, json!({}));
        assert_eq!(
            verify_code(&client, "a@b.c", "1").await,
            Err(AccountError::InvalidCode)
        );
        server.answer(400, json!({}));
        assert_eq!(
            verify_authenticator(&client, "a@b.c", "t", "1").await,
            Err(AccountError::WrongAuthenticatorCode)
        );
        server.answer(401, json!({}));
        assert_eq!(
            verify_recovery_code(&client, "a@b.c", "t", "x").await,
            Err(AccountError::WrongRecoveryCode)
        );
        assert_eq!(server.requests()[3].bearer.as_deref(), Some("t"));
        server.answer(503, json!({}));
        assert_eq!(
            request_code(&client, "a@b.c").await,
            Err(AccountError::Unreachable)
        );
        server.answer(404, json!({}));
        assert_eq!(
            request_code(&client, "a@b.c").await,
            Err(AccountError::Status(404))
        );
    }

    #[test]
    fn the_profile_is_read_with_missing_fields_empty() {
        let p = parse_profile(&json!({"profile": {
            "email": "ada@example.com", "first_name": "Ada", "last_name": "Example",
            "phone_number": null, "country": "Germany", "lifetime_elite": true,
            "two_factor_enabled": true
        }}));
        assert_eq!(p.phone_number, "");
        assert_eq!(p.country, "Germany");
        assert!(p.lifetime_elite);
        assert_eq!(parse_profile(&json!({})), Profile::default());
    }

    #[tokio::test]
    async fn the_profile_is_saved_in_two_patches() {
        let (client, server, store, _log) = rig();
        store.put(&session("a1", "r1", NOW + 1000));
        server.answer(200, json!({}));
        server.answer(200, json!({}));
        save_profile(&client, "Ada", "Example", "", Some("Germany"))
            .await
            .unwrap();
        let sent = server.requests();
        assert_eq!(sent[0].path, BASIC_INFO_PATH);
        assert_eq!(
            sent[0].body,
            Some(json!({"first_name": "Ada", "last_name": "Example"}))
        );
        assert_eq!(sent[1].path, PROFILE_UPDATE_PATH);
        assert_eq!(
            sent[1].body,
            Some(json!({"phone_number": null, "country": "Germany"}))
        );
        server.answer(400, json!({}));
        assert_eq!(
            save_profile(&client, "Ada", "", "1", None).await,
            Err(SaveError::Name(AccountError::Status(400)))
        );
    }

    #[test]
    fn subscriptions_are_read_as_the_phone_reads_them() {
        let body = json!({"results": [
            {"id": "s1", "status": "ACTIVE", "plan_item": 7, "plan_item_name": "Elite Annual",
             "tier": null, "end_at": "2027-10-12T00:00:00Z", "amount": "995.00"},
            {"id": "lifetime-elite", "status": "ACTIVE", "plan_item_name": "Elite \u{2014} Lifetime"},
            {"id": "held-3", "status": "ACTIVE", "plan_item_name": "Elite Plus Annual (plan of toni@example.com)",
             "metadata": {"held_of": "toni@example.com", "payer_name": "Toni", "vault_number": 2}},
            {"id": 5, "status": "ACTIVE"},
            {"id": "s9"}
        ]});
        let plans = parse_subscriptions(&body);
        assert_eq!(plans.len(), 3);
        assert_eq!(plans[0].plan_name.as_deref(), Some("Elite Annual"));
        assert_eq!(
            plans[0].end_at,
            Some(Utc.with_ymd_and_hms(2027, 10, 12, 0, 0, 0).unwrap())
        );
        assert!(plans[1].lifetime);
        assert_eq!(plans[1].plan_name.as_deref(), Some(LIFETIME_PLAN_NAME));
        assert!(plans[2].held);
        assert_eq!(plans[2].payer_name.as_deref(), Some("Toni"));
        assert_eq!(plans[2].vault_number, Some(2));
        assert_eq!(plan_title(&plans[2]).as_deref(), Some("Elite Plus Annual"));
        // A bare list reads the same.
        assert_eq!(
            parse_subscriptions(&json!([{"id": "a", "status": "x"}])).len(),
            1
        );
        assert!(parse_subscriptions(&json!({"detail": "x"})).is_empty());
    }

    #[test]
    fn prices_come_from_the_row_or_the_plans_list() {
        let plans = parse_subscriptions(&json!([
            {"id": "s1", "status": "ACTIVE", "plan_item_name": "Elite Annual",
             "amount": "995.00", "provider": "STRIPE", "auto_renew": true},
            {"id": "s2", "status": "ACTIVE", "plan_item_name": "Premium Annual",
             "provider": "BTC"},
            {"id": "s3", "status": "ACTIVE", "plan_item_name": "Elite Plus Annual", "amount": "0.00"}
        ]));
        assert_eq!(plans[0].amount, Some(995.0));
        assert!(plans[0].auto_renew);
        assert!(!paid_with_bitcoin(&plans[0]));
        assert_eq!(plans[1].amount, None);
        assert!(paid_with_bitcoin(&plans[1]));
        // A zero is no price.
        assert_eq!(plans[2].amount, None);
        let items = parse_plan_items(&json!([
            {"name": "Premium", "items": [
                {"id": "i1", "name": "Premium Annual", "type": "ANNUAL_SUBSCRIPTION", "base_price": "395.00"},
                {"id": "i2", "name": "Onboarding (1-on-1)", "type": "ONBOARDING", "base_price": "495.00"}
            ]},
            {"name": "Elite", "items": [
                {"id": "i3", "name": "Elite Annual", "type": "ANNUAL_SUBSCRIPTION", "base_price": "995.00"}
            ]}
        ]));
        assert_eq!(items.len(), 3);
        assert_eq!(list_price(&items, "Premium Annual"), Some(395.0));
        assert_eq!(list_price(&items, "Onboarding (1-on-1)"), None);
        let mut plans = plans;
        fill_prices(&mut plans, &items);
        assert_eq!(plans[1].amount, Some(395.0));
        assert_eq!(price_words(995.0), "995");
        assert_eq!(price_words(797.5), "797.50");
        assert_eq!(price_words(12_500.0), "12'500");
        assert!(!is_billed(&with_lifetime_membership(vec![], true)[0]));
    }

    #[test]
    fn membership_states() {
        let now = Utc.with_ymd_and_hms(2026, 11, 30, 0, 0, 0).unwrap();
        let mut plan = Plan {
            id: "s".into(),
            status: "ACTIVE".into(),
            end_at: Some(Utc.with_ymd_and_hms(2027, 1, 1, 0, 0, 0).unwrap()),
            ..Plan::default()
        };
        assert_eq!(membership_state(&plan, now), Membership::Active);
        let ended = Utc.with_ymd_and_hms(2026, 1, 3, 0, 0, 0).unwrap();
        plan.end_at = Some(ended);
        assert_eq!(membership_state(&plan, now), Membership::Ended(ended));
        plan.status = "CANCELLED".into();
        plan.end_at = Some(Utc.with_ymd_and_hms(2027, 1, 1, 0, 0, 0).unwrap());
        assert_eq!(membership_state(&plan, now), Membership::Inactive);
        plan.lifetime = true;
        assert_eq!(membership_state(&plan, now), Membership::Active);
    }

    #[test]
    fn the_lifetime_row_is_added_once() {
        let one = vec![Plan {
            id: "s".into(),
            status: "EXPIRED".into(),
            ..Plan::default()
        }];
        let with = with_lifetime_membership(one.clone(), true);
        assert_eq!(with.len(), 2);
        assert!(with[0].lifetime);
        assert_eq!(with_lifetime_membership(with.clone(), true).len(), 2);
        assert_eq!(with_lifetime_membership(one, false).len(), 1);
    }

    #[test]
    fn tiers() {
        assert_eq!(tier_vault_limit(Some("elite_plus"), None), 3);
        assert_eq!(tier_vault_limit(None, Some("Elite Annual")), 2);
        assert_eq!(tier_vault_limit(Some("premium"), Some("Elite Plus")), 3);
        assert_eq!(tier_vault_limit(None, None), 0);
    }

    #[test]
    fn the_estate_overview_is_read_and_sorted() {
        let body = json!({
            "vaults": [
                {"account": 1002, "vault_number": 2, "is_active": true, "plan": null, "can_submit": true,
                 "network": "testnet4"},
                {"account": 1001, "vault_number": 1, "is_active": true,
                 "plan": {"id": 44, "name": "Family", "locked": true}, "can_submit": false},
                {"account": "x"}
            ],
            "all_vaults_plan": {"id": 9}
        });
        let o = parse_estate_overview(&body);
        assert_eq!(o.vaults.len(), 2);
        assert_eq!(o.vaults[0].account, 1001);
        assert_eq!(
            o.vaults[0].plan,
            Some(PlanRef {
                id: 44,
                name: Some("Family".into()),
                locked: true
            })
        );
        assert!(o.vaults[1].can_submit);
        // Talia: a row's network, where the server names it (decided
        // 2026-12-01).
        assert_eq!(o.vaults[0].network, None);
        assert_eq!(
            o.vaults[1].network,
            Some(liana::miniscript::bitcoin::Network::Testnet4)
        );
        assert_eq!(o.all_vaults_plan.map(|p| p.id), Some(9));
        assert_eq!(parse_estate_overview(&json!({})), EstateOverview::default());
    }

    #[tokio::test]
    async fn only_a_pdf_is_taken_as_the_plan() {
        let (client, server, store, _log) = rig();
        store.put(&session("a1", "r1", NOW + 1000));
        server
            .answers
            .lock()
            .unwrap()
            .push_back(Some(super::super::client::Response {
                status: 200,
                body: b"%PDF-1.7 made up".to_vec(),
            }));
        assert!(estate_pdf(&client, 44).await.is_ok());
        assert_eq!(server.requests()[0].path, estate_pdf_path(44));
        // The PDF may be larger than an answer of JSON, and no more.
        assert_eq!(server.requests()[0].max_bytes, Some(MAX_PDF_BYTES));
        server.answer(200, json!({"detail": "html"}));
        assert!(estate_pdf(&client, 44).await.is_err());
        server.answer(200, json!({}));
        let _ = estate_overview(&client).await;
        assert_eq!(server.requests()[2].max_bytes, None);
    }
}
