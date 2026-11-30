//! Booking a meeting in the app (decided 2026-11-30), as Talia for iPhone
//! books (src/services/booking.ts): against the backend's public
//! shareable-link endpoints, the ones the website's booking page uses. Pick a
//! day, then a time, then confirm; nothing leaves the app.
//!
//! The setup meeting of a vault somebody else pays for counts for that vault
//! only when booked signed in, so it is booked with the session or not at
//! all. A support meeting goes with the session when there is one, and
//! without it when the session is refused, so an expired login never stops
//! anybody booking it.

use chrono::{DateTime, NaiveDate, Utc};
use serde_json::{json, Value};

use super::client::{AccountError, Client, Request};

fn base(token: &str) -> String {
    format!("/api/appointments/public/shareable-links/{token}/")
}

/// The shareable-link token of a booking address: the uuid of its
/// book-appointment page, with any query, fragment or trailing slash
/// ignored. `None` for anything else, which then opens in the browser.
pub fn booking_token(url: &str) -> Option<String> {
    let path = url.trim().split(['?', '#']).next()?.trim_end_matches('/');
    let (head, token) = path.rsplit_once('/')?;
    if !head.ends_with("/book-appointment") {
        return None;
    }
    let groups: Vec<&str> = token.split('-').collect();
    let shape = [8, 4, 4, 4, 12];
    let ok = groups.len() == shape.len()
        && groups
            .iter()
            .zip(shape)
            .all(|(g, n)| g.len() == n && g.chars().all(|c| c.is_ascii_hexdigit()));
    ok.then(|| token.to_lowercase())
}

/// One free time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimeSlot {
    /// The instant to send back when booking.
    pub start: DateTime<Utc>,
    /// The time as the backend writes it in the asked time zone ("02:30 PM").
    pub display: String,
}

pub fn parse_days(body: &Value) -> Vec<NaiveDate> {
    body.get("available_days")
        .and_then(Value::as_array)
        .map(|days| {
            days.iter()
                .filter_map(|d| NaiveDate::parse_from_str(d.as_str()?, "%Y-%m-%d").ok())
                .collect()
        })
        .unwrap_or_default()
}

pub fn parse_slots(body: &Value) -> Vec<TimeSlot> {
    body.get("time_slots")
        .and_then(Value::as_array)
        .map(|slots| {
            slots
                .iter()
                .filter_map(|s| {
                    let start = DateTime::parse_from_rfc3339(s.get("start_utc")?.as_str()?)
                        .ok()?
                        .with_timezone(&Utc);
                    Some(TimeSlot {
                        start,
                        display: s.get("display_time")?.as_str()?.to_string(),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// This computer's time zone, as the backend names zones ("Europe/Zurich").
pub fn time_zone() -> String {
    iana_time_zone::get_timezone().unwrap_or_else(|_| "UTC".to_string())
}

/// Days with a free time, from today to a month ahead.
pub async fn days(client: &Client, token: &str) -> Result<Vec<NaiveDate>, AccountError> {
    let start = Utc::now().date_naive();
    let end = start + chrono::Duration::days(30);
    let r = client
        .public(Request::get(format!(
            "{}availability-days/?start_date={start}&end_date={end}",
            base(token)
        )))
        .await?;
    if !r.ok() {
        return Err(AccountError::Status(r.status));
    }
    Ok(parse_days(&r.json()))
}

/// The free times of one day, in this computer's time zone.
pub async fn times(
    client: &Client,
    token: &str,
    day: NaiveDate,
) -> Result<Vec<TimeSlot>, AccountError> {
    let zone = time_zone().replace('/', "%2F").replace('+', "%2B");
    let r = client
        .public(Request::get(format!(
            "{}time-slots/?date={day}&timezone={zone}",
            base(token)
        )))
        .await?;
    if !r.ok() {
        return Err(AccountError::Status(r.status));
    }
    Ok(parse_slots(&r.json()))
}

/// Who books, and what the booking tells our team (English: staff read it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Booking {
    pub first_name: String,
    pub last_name: String,
    pub email: String,
    pub start: DateTime<Utc>,
    pub details: String,
    /// The setup meeting: booked signed in, or not at all.
    pub signed_in_only: bool,
}

pub fn booking_body(b: &Booking) -> Value {
    json!({
        "first_name": b.first_name,
        "last_name": b.last_name,
        "email": b.email,
        "scheduled_at": b.start.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        "meeting_details": b.details,
    })
}

/// Book the time. Refused for want of a session: a support meeting goes
/// again without one; a setup meeting asks to sign in again.
pub async fn book(client: &Client, token: &str, booking: &Booking) -> Result<(), AccountError> {
    let path = format!("{}book/", base(token));
    let request = Request::post(&path, booking_body(booking));
    let answer = match client.authed(request.clone()).await {
        Err(e @ (AccountError::SignedOut | AccountError::Expired)) => {
            if booking.signed_in_only {
                return Err(e);
            }
            client.public(request).await?
        }
        Ok(r) if r.status == 403 && !booking.signed_in_only => client.public(request).await?,
        other => other?,
    };
    if !answer.ok() {
        return Err(super::elite::refusal(&answer));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::client::mock::*;
    use super::*;
    use chrono::TimeZone;

    const LINK: &str =
        "https://21stcapital.com/book-appointment/ca663fbb-4e29-4338-9fe2-94a00c07dc5d";

    #[test]
    fn only_a_booking_page_gives_a_token() {
        assert_eq!(
            booking_token(LINK).as_deref(),
            Some("ca663fbb-4e29-4338-9fe2-94a00c07dc5d")
        );
        assert!(booking_token(&format!("{LINK}/?x=1#y")).is_some());
        assert_eq!(
            booking_token("https://21stcapital.com/vaults/ca663fbb-4e29-4338-9fe2-94a00c07dc5d"),
            None
        );
        assert_eq!(
            booking_token("https://21stcapital.com/book-appointment/nope"),
            None
        );
        assert_eq!(booking_token(""), None);
    }

    #[test]
    fn days_and_times_are_read() {
        let days = parse_days(&json!({"available_days": ["2026-12-01", "bad", "2026-12-03"]}));
        assert_eq!(
            days,
            vec![
                NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(),
                NaiveDate::from_ymd_opt(2026, 12, 3).unwrap()
            ]
        );
        let slots = parse_slots(&json!({"time_slots": [
            {"start_utc": "2026-12-01T13:30:00Z", "display_time": "02:30 PM"},
            {"start_utc": "x", "display_time": "03:00 PM"}
        ]}));
        assert_eq!(slots.len(), 1);
        assert_eq!(
            slots[0].start,
            Utc.with_ymd_and_hms(2026, 12, 1, 13, 30, 0).unwrap()
        );
        assert!(parse_days(&json!({})).is_empty());
    }

    fn booking(signed_in_only: bool) -> Booking {
        Booking {
            first_name: "Ada".into(),
            last_name: "Example".into(),
            email: "ada@example.com".into(),
            start: Utc.with_ymd_and_hms(2026, 12, 1, 13, 30, 0).unwrap(),
            details: "Setup meeting for vault 2 (booked in Talia Desktop)".into(),
            signed_in_only,
        }
    }

    #[tokio::test]
    async fn a_setup_meeting_is_booked_signed_in_or_not_at_all() {
        let (client, server, store, _log) = rig();
        store.put(&session("a1", "r1", NOW + 1000));
        server.answer(201, json!({}));
        book(&client, "tok", &booking(true)).await.unwrap();
        let sent = server.requests();
        assert_eq!(
            sent[0].path,
            "/api/appointments/public/shareable-links/tok/book/"
        );
        assert_eq!(sent[0].bearer.as_deref(), Some("a1"));
        assert_eq!(
            sent[0].body.as_ref().unwrap()["scheduled_at"],
            "2026-12-01T13:30:00Z"
        );
        *store.value.lock().unwrap() = None;
        assert_eq!(
            book(&client, "tok", &booking(true)).await,
            Err(AccountError::SignedOut)
        );
        assert_eq!(server.requests().len(), 1);
    }

    #[tokio::test]
    async fn a_support_meeting_goes_without_a_session() {
        let (client, server, _store, _log) = rig();
        server.answer(201, json!({}));
        book(&client, "tok", &booking(false)).await.unwrap();
        assert_eq!(server.requests()[0].bearer, None);
        server.answer(400, json!({"message": "That time was just taken."}));
        assert_eq!(
            book(&client, "tok", &booking(false)).await,
            Err(AccountError::Refused {
                status: 400,
                code: None,
                message: Some("That time was just taken.".into())
            })
        );
    }
}
