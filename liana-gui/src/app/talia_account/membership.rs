//! Renew and Upgrade on the Membership page (decided 2026-11-30). Nothing is
//! paid in the app: each button asks our backend for the website's own
//! checkout (the renewal page of a plan, or the Premium to Elite checkout
//! with the credit for unused Premium time) and opens it in the browser,
//! the one reason the app sends a client to the website.
//!
//! A button shows only where the backend says it may (`renewal_available`,
//! `elite_upgrade_available` on the plan's row; an older backend says
//! neither), and never on a Lifetime Elite membership or a plan somebody
//! else pays for, whatever a backend says.

use iced::Task;
use serde_json::{json, Value};

use super::{
    api::{self, Plan},
    client::{AccountError, Client, Request},
    elite::refusal,
    error_message, with_client, Account, Call, Event, Load, Page,
};
use crate::app::{message::Message, view as app_view};

pub fn renewal_path(id: &str) -> String {
    format!("{SUBSCRIPTIONS}{id}/renewal-link/")
}

pub fn upgrade_path(id: &str) -> String {
    format!("{SUBSCRIPTIONS}{id}/elite-upgrade/")
}

const SUBSCRIPTIONS: &str = "/api/billing/subscriptions/";

/// Renew shows on the client's own plan when the backend offers it.
pub fn can_renew(plan: &Plan) -> bool {
    plan.renewal_available && api::is_billed(plan)
}

/// Upgrade to Elite shows on the client's own Premium plan when the
/// backend offers it.
pub fn can_upgrade(plan: &Plan) -> bool {
    plan.elite_upgrade_available
        && api::is_billed(plan)
        && api::tier_vault_limit(plan.tier.as_deref(), plan.plan_name.as_deref()) == 1
}

/// A page our backend names, to open in the browser: https only, or plain
/// http on this computer for a test server.
pub fn browser_url(url: &str) -> Option<String> {
    let parsed = reqwest::Url::parse(url.trim()).ok()?;
    let local = matches!(parsed.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    match parsed.scheme() {
        "https" => Some(parsed.to_string()),
        "http" if local => Some(parsed.to_string()),
        _ => None,
    }
}

fn money(value: Option<&Value>) -> Option<f64> {
    let v = value?;
    v.as_f64()
        .or_else(|| v.as_str()?.trim().parse().ok())
        .filter(|a: &f64| a.is_finite())
}

/// The first of these fields that holds an amount: the offer's field names
/// are not final, so each figure is read under the names it may carry.
fn first_money(body: &Value, names: &[&str]) -> Option<f64> {
    names.iter().find_map(|n| money(body.get(*n)))
}

/// What the website's checkout will ask: the amount due and the credit for
/// unused Premium time, when the backend gives them.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct UpgradeOffer {
    /// `false` when the backend says the upgrade is not open to this plan.
    pub available: Option<bool>,
    pub elite_price: Option<f64>,
    pub credit: Option<f64>,
    pub due_now: Option<f64>,
    /// Why not, in the backend's words.
    pub reason: Option<String>,
}

pub fn parse_offer(body: &Value) -> UpgradeOffer {
    let text = |names: &[&str]| {
        names.iter().find_map(|n| {
            body.get(*n)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        })
    };
    UpgradeOffer {
        available: ["available", "can_upgrade", "elite_upgrade_available"]
            .iter()
            .find_map(|n| body.get(*n).and_then(Value::as_bool)),
        elite_price: first_money(body, &["elite_price", "price", "elite_amount"]),
        credit: first_money(body, &["credit", "premium_credit", "upgrade_credit"]),
        due_now: first_money(body, &["due_now", "amount_due", "due"]),
        reason: text(&["detail", "refusal", "reason", "message"]),
    }
}

/// The page a button opens, and whether we emailed it too.
#[derive(Debug, Clone, PartialEq)]
pub struct Opened {
    pub url: String,
    pub emailed: bool,
    /// The Elite checkout, not a renewal page.
    pub upgrade: bool,
}

fn opened(body: &Value, field: &str) -> Result<Opened, AccountError> {
    let url = body
        .get(field)
        .and_then(Value::as_str)
        .and_then(browser_url)
        .ok_or(AccountError::Status(200))?;
    Ok(Opened {
        url,
        emailed: body.get("emailed").and_then(Value::as_bool) == Some(true),
        upgrade: field == "checkout_url",
    })
}

/// The renewal page of a plan near its end or ended.
pub async fn renewal_link(client: &Client, id: &str) -> Result<Opened, AccountError> {
    let r = client
        .authed(Request::post(renewal_path(id), json!({})))
        .await?;
    if !r.ok() {
        return Err(refusal(&r));
    }
    opened(&r.json(), "url")
}

pub async fn upgrade_offer(client: &Client, id: &str) -> Result<UpgradeOffer, AccountError> {
    let r = client.authed(Request::get(upgrade_path(id))).await?;
    if !r.ok() {
        return Err(refusal(&r));
    }
    Ok(parse_offer(&r.json()))
}

/// The Elite checkout, with the credit for unused Premium time on it.
pub async fn start_upgrade(client: &Client, id: &str) -> Result<Opened, AccountError> {
    let r = client
        .authed(Request::post(upgrade_path(id), json!({})))
        .await?;
    if !r.ok() {
        return Err(refusal(&r));
    }
    opened(&r.json(), "checkout_url")
}

/// What was asked, for Try again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ask {
    Renew(String),
    Offer(String),
    Upgrade(String),
}

/// The upgrade's confirm dialog: the plan, and the offer once it came.
#[derive(Debug, Clone, PartialEq)]
pub struct Confirm {
    pub id: String,
    pub offer: Option<UpgradeOffer>,
}

#[derive(Debug, Clone)]
pub struct MembershipPage {
    pub load: Load<Vec<Plan>>,
    /// The plan whose button is waiting for the backend.
    pub busy: Option<String>,
    /// The website page that opened, for the quiet line under the plans.
    pub opened: Option<Opened>,
    /// What went wrong, and what Try again asks again (offline only).
    pub error: Option<(String, Option<Ask>)>,
    pub confirm: Option<Confirm>,
}

impl MembershipPage {
    pub fn new(load: Load<Vec<Plan>>) -> Self {
        Self {
            load,
            busy: None,
            opened: None,
            error: None,
            confirm: None,
        }
    }

    /// The buttons the page holds: one alone is the page's forward button.
    pub fn buttons(&self) -> usize {
        match &self.load {
            Load::Ready(plans) => plans
                .iter()
                .map(|p| usize::from(can_renew(p)) + usize::from(can_upgrade(p)))
                .sum(),
            _ => 0,
        }
    }
}

#[derive(Debug, Clone)]
pub enum MembershipAction {
    Renew(String),
    Upgrade(String),
    ConfirmUpgrade,
    CloseDialog,
    TryAgain,
}

#[derive(Debug)]
pub enum MembershipEvent {
    Renewal(String, Result<Opened, AccountError>),
    Offer(String, Result<UpgradeOffer, AccountError>),
    Upgrade(String, Result<Opened, AccountError>),
}

fn membership(event: MembershipEvent) -> Event {
    Event::Billing(event)
}

fn open(url: String) -> Task<Message> {
    Task::done(Message::View(app_view::Message::OpenUrl(url)))
}

impl Account {
    fn membership_page(&mut self) -> Option<&mut MembershipPage> {
        match self.page.as_mut() {
            Some(Page::Membership(p)) => Some(p),
            _ => None,
        }
    }

    fn plan(&self, id: &str) -> Option<Plan> {
        match &self.page {
            Some(Page::Membership(p)) => match &p.load {
                Load::Ready(plans) => plans.iter().find(|x| x.id == id).cloned(),
                _ => None,
            },
            _ => None,
        }
    }

    fn ask(&mut self, ask: Ask) -> Task<Message> {
        let Some(page) = self.membership_page() else {
            return Task::none();
        };
        page.error = None;
        page.opened = None;
        match ask {
            Ask::Renew(id) => {
                page.busy = Some(id.clone());
                let event_id = id.clone();
                with_client(
                    move |c| async move { renewal_link(&c, &id).await },
                    move |r| membership(MembershipEvent::Renewal(event_id.clone(), r)),
                )
            }
            Ask::Offer(id) => {
                page.busy = Some(id.clone());
                page.confirm = Some(Confirm {
                    id: id.clone(),
                    offer: None,
                });
                let event_id = id.clone();
                with_client(
                    move |c| async move { upgrade_offer(&c, &id).await },
                    move |r| membership(MembershipEvent::Offer(event_id.clone(), r)),
                )
            }
            Ask::Upgrade(id) => {
                page.busy = Some(id.clone());
                let event_id = id.clone();
                with_client(
                    move |c| async move { start_upgrade(&c, &id).await },
                    move |r| membership(MembershipEvent::Upgrade(event_id.clone(), r)),
                )
            }
        }
    }

    pub(super) fn update_membership(&mut self, action: MembershipAction) -> Task<Message> {
        if self
            .membership_page()
            .is_some_and(|p| p.busy.is_some() && !matches!(action, MembershipAction::CloseDialog))
        {
            return Task::none();
        }
        match action {
            MembershipAction::Renew(id) => {
                if !self.plan(&id).is_some_and(|p| can_renew(&p)) {
                    return Task::none();
                }
                self.ask(Ask::Renew(id))
            }
            MembershipAction::Upgrade(id) => {
                if !self.plan(&id).is_some_and(|p| can_upgrade(&p)) {
                    return Task::none();
                }
                self.ask(Ask::Offer(id))
            }
            MembershipAction::ConfirmUpgrade => {
                let Some(id) = self
                    .membership_page()
                    .and_then(|p| p.confirm.as_ref().map(|c| c.id.clone()))
                else {
                    return Task::none();
                };
                self.ask(Ask::Upgrade(id))
            }
            MembershipAction::CloseDialog => {
                if let Some(page) = self.membership_page() {
                    if page.busy.is_none() {
                        page.confirm = None;
                    }
                }
                Task::none()
            }
            MembershipAction::TryAgain => {
                let Some(ask) = self
                    .membership_page()
                    .and_then(|p| p.error.as_ref().and_then(|(_, a)| a.clone()))
                else {
                    return Task::none();
                };
                self.ask(ask)
            }
        }
    }

    pub(super) fn update_membership_event(&mut self, event: MembershipEvent) -> Task<Message> {
        let (id, call, ask, result) = match event {
            MembershipEvent::Renewal(id, r) => {
                (id.clone(), Call::RenewalLink, Ask::Renew(id), r.map(Some))
            }
            MembershipEvent::Upgrade(id, r) => {
                (id.clone(), Call::Upgrade, Ask::Upgrade(id), r.map(Some))
            }
            MembershipEvent::Offer(id, r) => {
                let ask = Ask::Offer(id.clone());
                return self.offer_arrived(id, ask, r);
            }
        };
        let result = match result {
            Err(e @ (AccountError::Expired | AccountError::SignedOut)) => {
                self.page_error(e, call);
                return Task::none();
            }
            other => other,
        };
        let Some(page) = self.membership_page() else {
            return Task::none();
        };
        if page.busy.as_deref() != Some(id.as_str()) {
            return Task::none();
        }
        page.busy = None;
        match result {
            Ok(Some(o)) => {
                page.confirm = None;
                page.opened = Some(o.clone());
                open(o.url)
            }
            Ok(None) => Task::none(),
            Err(e) => {
                let again = (e == AccountError::Unreachable).then_some(ask);
                page.confirm = None;
                page.error = Some((error_message(&e, call), again));
                Task::none()
            }
        }
    }

    fn offer_arrived(
        &mut self,
        id: String,
        ask: Ask,
        result: Result<UpgradeOffer, AccountError>,
    ) -> Task<Message> {
        let result = match result {
            Err(e @ (AccountError::Expired | AccountError::SignedOut)) => {
                self.page_error(e, Call::UpgradeOffer);
                return Task::none();
            }
            other => other,
        };
        let Some(page) = self.membership_page() else {
            return Task::none();
        };
        if page.busy.as_deref() != Some(id.as_str()) {
            return Task::none();
        }
        page.busy = None;
        match result {
            // The backend says no after all: its reason, and no dialog.
            Ok(offer) if offer.available == Some(false) => {
                page.confirm = None;
                // The backend's reason is English only (decided 2026-11-30).
                page.error = Some((
                    offer
                        .reason
                        .filter(|_| !super::german())
                        .unwrap_or_else(|| t!("account-upgrade-not-available")),
                    None,
                ));
            }
            Ok(offer) => {
                if let Some(c) = page.confirm.as_mut() {
                    c.offer = Some(offer);
                }
            }
            Err(e) => {
                let again = (e == AccountError::Unreachable).then_some(ask);
                page.confirm = None;
                page.error = Some((error_message(&e, Call::UpgradeOffer), again));
            }
        }
        Task::none()
    }
}

#[cfg(test)]
mod tests {
    use super::super::client::{mock::*, Who};
    use super::super::Status;
    use super::*;

    fn row(json: Value) -> Plan {
        api::parse_subscriptions(&json!([json])).remove(0)
    }

    #[test]
    fn buttons_follow_the_flags_and_never_a_lifetime_or_held_plan() {
        let premium = row(
            json!({"id": "s1", "status": "ACTIVE", "plan_item_name": "Premium Annual",
            "renewal_available": true, "elite_upgrade_available": true}),
        );
        assert!(can_renew(&premium));
        assert!(can_upgrade(&premium));
        // An older backend says neither.
        let old = row(json!({"id": "s2", "status": "ACTIVE", "plan_item_name": "Premium Annual"}));
        assert!(!can_renew(&old));
        assert!(!can_upgrade(&old));
        // Elite is no Premium: no upgrade, whatever the flag.
        let elite = row(
            json!({"id": "s3", "status": "ACTIVE", "plan_item_name": "Elite Annual",
            "renewal_available": true, "elite_upgrade_available": true}),
        );
        assert!(can_renew(&elite));
        assert!(!can_upgrade(&elite));
        // Lifetime Elite and a plan somebody else pays for: never.
        let lifetime = row(json!({"id": "lifetime-elite", "status": "ACTIVE",
            "renewal_available": true, "elite_upgrade_available": true}));
        assert!(!can_renew(&lifetime) && !can_upgrade(&lifetime));
        let held = row(
            json!({"id": "held-2", "status": "ACTIVE", "plan_item_name": "Premium Annual",
            "metadata": {"held_of": "toni@example.com"},
            "renewal_available": true, "elite_upgrade_available": true}),
        );
        assert!(!can_renew(&held) && !can_upgrade(&held));
    }

    #[test]
    fn only_a_web_page_opens() {
        assert_eq!(
            browser_url("https://21stcapital.com/renewal?token=abc").as_deref(),
            Some("https://21stcapital.com/renewal?token=abc")
        );
        assert!(browser_url("http://localhost:3000/checkout/x/").is_some());
        assert_eq!(browser_url("http://21stcapital.com/x"), None);
        assert_eq!(browser_url("file:///etc/passwd"), None);
        assert_eq!(browser_url("javascript:alert(1)"), None);
        assert_eq!(browser_url(""), None);
    }

    #[test]
    fn the_offer_is_read_under_any_of_its_names() {
        let o = parse_offer(&json!({"can_upgrade": true, "elite_price": "995.00",
            "credit": "197.50", "due_now": "797.50"}));
        assert_eq!(o.available, Some(true));
        assert_eq!(o.elite_price, Some(995.0));
        assert_eq!(o.credit, Some(197.5));
        assert_eq!(o.due_now, Some(797.5));
        let o = parse_offer(
            &json!({"available": false, "amount_due": 995, "detail": "Already Elite."}),
        );
        assert_eq!(o.available, Some(false));
        assert_eq!(o.due_now, Some(995.0));
        assert_eq!(o.reason.as_deref(), Some("Already Elite."));
        assert_eq!(parse_offer(&json!({})), UpgradeOffer::default());
    }

    #[tokio::test]
    async fn the_renewal_link_answers() {
        let (client, server, store, _log) = rig();
        store.put(&session("a1", "r1", NOW + 1000));
        server.answer(
            200,
            json!({"url": "https://21stcapital.com/renewal?token=t", "emailed": true}),
        );
        let o = renewal_link(&client, "s1").await.unwrap();
        assert_eq!(o.url, "https://21stcapital.com/renewal?token=t");
        assert!(o.emailed);
        let sent = server.requests();
        assert_eq!(sent[0].path, "/api/billing/subscriptions/s1/renewal-link/");
        assert_eq!(sent[0].bearer.as_deref(), Some("a1"));
        server.answer(
            400,
            json!({"code": "NOT_RENEWABLE", "detail": "This plan renews by itself."}),
        );
        assert_eq!(
            renewal_link(&client, "s1").await,
            Err(AccountError::Refused {
                status: 400,
                code: Some("NOT_RENEWABLE".into()),
                message: Some("This plan renews by itself.".into())
            })
        );
        server.answer(404, json!({"detail": "Not found."}));
        assert!(matches!(
            renewal_link(&client, "s1").await,
            Err(AccountError::Refused { status: 404, .. })
        ));
        // An answer that names no web page opens nothing.
        server.answer(200, json!({"url": "ftp://x"}));
        assert_eq!(
            renewal_link(&client, "s1").await,
            Err(AccountError::Status(200))
        );
    }

    #[tokio::test]
    async fn the_upgrade_asks_the_offer_then_the_checkout() {
        let (client, server, store, _log) = rig();
        store.put(&session("a1", "r1", NOW + 1000));
        server.answer(
            200,
            json!({"can_upgrade": true, "due_now": "797.50", "credit": "197.50"}),
        );
        let offer = upgrade_offer(&client, "s1").await.unwrap();
        assert_eq!(offer.due_now, Some(797.5));
        server.answer(
            200,
            json!({"checkout_url": "https://21stcapital.com/checkout/q1/", "due_now": "797.50",
                   "credit": "197.50", "emailed": false}),
        );
        let o = start_upgrade(&client, "s1").await.unwrap();
        assert_eq!(o.url, "https://21stcapital.com/checkout/q1/");
        let sent = server.requests();
        assert_eq!(sent[0].path, "/api/billing/subscriptions/s1/elite-upgrade/");
        assert_eq!(sent[0].method, super::super::client::Method::Get);
        assert_eq!(sent[1].method, super::super::client::Method::Post);
        server.answer(
            400,
            json!({"code": "NOT_UPGRADABLE", "detail": "Your plan is already Elite."}),
        );
        assert!(matches!(
            start_upgrade(&client, "s1").await,
            Err(AccountError::Refused { code: Some(c), .. }) if c == "NOT_UPGRADABLE"
        ));
    }

    fn on_membership(plans: Vec<Plan>) -> Account {
        let mut a = Account::new();
        a.status = Status::SignedIn(Who::default());
        a.page = Some(Page::Membership(MembershipPage::new(Load::Ready(plans))));
        a
    }

    fn page(a: &Account) -> &MembershipPage {
        match &a.page {
            Some(Page::Membership(p)) => p,
            _ => panic!("the membership page"),
        }
    }

    #[test]
    fn renew_opens_the_page_and_says_so() {
        let plan = row(
            json!({"id": "s1", "status": "EXPIRED", "plan_item_name": "Elite Annual",
            "renewal_available": true}),
        );
        let mut a = on_membership(vec![plan]);
        let _ = a.update_membership(MembershipAction::Renew("s1".into()));
        assert_eq!(page(&a).busy.as_deref(), Some("s1"));
        // A second press while waiting does nothing.
        let _ = a.update_membership(MembershipAction::Renew("s1".into()));
        let browser = a.update_membership_event(MembershipEvent::Renewal(
            "s1".into(),
            Ok(Opened {
                url: "https://21stcapital.com/renewal?token=t".into(),
                emailed: true,
                upgrade: false,
            }),
        ));
        // One task: the browser opens the page.
        assert_eq!(browser.units(), 1);
        let p = page(&a);
        assert_eq!(p.busy, None);
        assert_eq!(p.opened.as_ref().map(|o| o.emailed), Some(true));
        assert!(p.error.is_none());
    }

    #[test]
    fn errors_read_as_the_account_writes_them() {
        let plan = row(
            json!({"id": "s1", "status": "ACTIVE", "plan_item_name": "Elite Annual",
            "renewal_available": true}),
        );
        let mut a = on_membership(vec![plan]);
        let _ = a.update_membership(MembershipAction::Renew("s1".into()));
        let _ = a.update_membership_event(MembershipEvent::Renewal(
            "s1".into(),
            Err(AccountError::Unreachable),
        ));
        // Offline: the sentence and Try again, and no browser.
        assert!(matches!(&page(&a).error, Some((_, Some(Ask::Renew(id)))) if id == "s1"));
        let _ = a.update_membership(MembershipAction::TryAgain);
        assert_eq!(page(&a).busy.as_deref(), Some("s1"));
        // A refusal: its words as given, no Try again.
        let _ = a.update_membership_event(MembershipEvent::Renewal(
            "s1".into(),
            Err(AccountError::Refused {
                status: 400,
                code: Some("NOT_RENEWABLE".into()),
                message: Some("This plan renews by itself.".into()),
            }),
        ));
        assert_eq!(
            page(&a).error,
            Some(("This plan renews by itself.".to_string(), None))
        );
    }

    #[test]
    fn the_upgrade_confirms_with_the_offer_first() {
        let plan = row(
            json!({"id": "s1", "status": "ACTIVE", "plan_item_name": "Premium Annual",
            "elite_upgrade_available": true}),
        );
        let mut a = on_membership(vec![plan]);
        let _ = a.update_membership(MembershipAction::Upgrade("s1".into()));
        assert!(page(&a).confirm.is_some());
        let _ = a.update_membership_event(MembershipEvent::Offer(
            "s1".into(),
            Ok(UpgradeOffer {
                due_now: Some(797.5),
                credit: Some(197.5),
                ..UpgradeOffer::default()
            }),
        ));
        assert_eq!(
            page(&a)
                .confirm
                .as_ref()
                .and_then(|c| c.offer.as_ref()?.due_now),
            Some(797.5)
        );
        let _ = a.update_membership(MembershipAction::ConfirmUpgrade);
        assert_eq!(page(&a).busy.as_deref(), Some("s1"));
        let browser = a.update_membership_event(MembershipEvent::Upgrade(
            "s1".into(),
            Ok(Opened {
                url: "https://21stcapital.com/checkout/q1/".into(),
                emailed: false,
                upgrade: true,
            }),
        ));
        assert_eq!(browser.units(), 1);
        let p = page(&a);
        assert!(p.confirm.is_none());
        assert!(p.opened.is_some());
    }

    #[test]
    fn no_button_works_on_a_lifetime_or_held_plan() {
        let lifetime = row(json!({"id": "lifetime-elite", "status": "ACTIVE",
            "renewal_available": true, "elite_upgrade_available": true}));
        let mut a = on_membership(vec![lifetime]);
        let _ = a.update_membership(MembershipAction::Renew("lifetime-elite".into()));
        let _ = a.update_membership(MembershipAction::Upgrade("lifetime-elite".into()));
        assert_eq!(page(&a).busy, None);
        assert_eq!(page(&a).buttons(), 0);
    }

    #[test]
    fn a_closed_offer_says_why_and_opens_no_dialog() {
        let plan = row(
            json!({"id": "s1", "status": "ACTIVE", "plan_item_name": "Premium Annual",
            "elite_upgrade_available": true}),
        );
        let mut a = on_membership(vec![plan]);
        let _ = a.update_membership(MembershipAction::Upgrade("s1".into()));
        let _ = a.update_membership_event(MembershipEvent::Offer(
            "s1".into(),
            Ok(UpgradeOffer {
                available: Some(false),
                reason: Some("Your plan is already Elite.".into()),
                ..UpgradeOffer::default()
            }),
        ));
        let p = page(&a);
        assert!(p.confirm.is_none());
        assert_eq!(
            p.error,
            Some(("Your plan is already Elite.".to_string(), None))
        );
    }
}
