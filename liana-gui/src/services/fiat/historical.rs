//! Talia: the BTC price on the day a transaction happened, for the value
//! under each row of the history (decided 2026-11-30, as Talia for iPhone).
//!
//! The price comes from mempool.space's historical price, one per currency
//! and day, the same source the iPhone uses. A past day's price never
//! changes, so it is kept: in memory, and in a small file beside the global
//! settings, so each day is asked once. Everything is best-effort: a row
//! with no price shows none. After a failed lookup mempool.space is left
//! alone for a while, so a blocked host does not slow every page.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};

use super::Currency;
use crate::dir::LianaDirectory;

const FILE_NAME: &str = "talia-historical-prices.json";
const TIMEOUT: Duration = Duration::from_secs(6);
/// After a failure, mempool.space is not asked again for this long.
const PAUSE: Duration = Duration::from_secs(5 * 60);
/// At most this many days are looked up for one page of history.
const MAX_DAYS: usize = 80;

/// The prices known, by "CURRENCY:day" (days since 1970-01-01, UTC). `None`
/// until the file has been read.
static PRICES: Mutex<Option<HashMap<String, f64>>> = Mutex::new(None);
static PAUSED_UNTIL: Mutex<Option<Instant>> = Mutex::new(None);

fn day(time: DateTime<Utc>) -> i64 {
    time.timestamp().div_euclid(86_400)
}

fn key(currency: Currency, day: i64) -> String {
    format!("{currency}:{day}")
}

/// The price of one BTC in `currency` on the day of `time`, if known.
pub fn price(currency: Currency, time: DateTime<Utc>) -> Option<f64> {
    PRICES
        .lock()
        .ok()?
        .as_ref()?
        .get(&key(currency, day(time)))
        .copied()
}

/// The days of `times` whose price is not known yet, newest first, at most
/// `MAX_DAYS`.
pub fn missing(currency: Currency, times: impl IntoIterator<Item = DateTime<Utc>>) -> Vec<i64> {
    let known = PRICES
        .lock()
        .ok()
        .and_then(|p| p.clone())
        .unwrap_or_default();
    let mut seen = HashSet::new();
    times
        .into_iter()
        .map(day)
        .filter(|d| seen.insert(*d) && !known.contains_key(&key(currency, *d)))
        .take(MAX_DAYS)
        .collect()
}

fn path(datadir: &LianaDirectory) -> PathBuf {
    datadir.path().join(FILE_NAME)
}

/// Reads the kept prices once.
fn load(datadir: &LianaDirectory) {
    let Ok(mut prices) = PRICES.lock() else {
        return;
    };
    if prices.is_none() {
        let kept = std::fs::read(path(datadir))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<HashMap<String, f64>>(&bytes).ok())
            .unwrap_or_default();
        *prices = Some(kept);
    }
}

/// Looks up the prices of `days` the app does not know yet, keeps them,
/// and says whether any was found.
pub async fn fetch(datadir: LianaDirectory, currency: Currency, days: Vec<i64>) -> bool {
    load(&datadir);
    if PAUSED_UNTIL
        .lock()
        .ok()
        .and_then(|p| *p)
        .is_some_and(|until| Instant::now() < until)
    {
        return false;
    }
    let Ok(client) = reqwest::Client::builder().timeout(TIMEOUT).build() else {
        return false;
    };
    let mut found = false;
    for day in days {
        if price(
            currency,
            DateTime::from_timestamp(day * 86_400, 0).unwrap_or_default(),
        )
        .is_some()
        {
            continue;
        }
        // Noon of that day, UTC.
        let timestamp = day * 86_400 + 43_200;
        match lookup(&client, currency, timestamp).await {
            Some(rate) => {
                if let Ok(mut prices) = PRICES.lock() {
                    prices
                        .get_or_insert_with(HashMap::new)
                        .insert(key(currency, day), rate);
                }
                found = true;
            }
            None => {
                if let Ok(mut paused) = PAUSED_UNTIL.lock() {
                    *paused = Some(Instant::now() + PAUSE);
                }
                break;
            }
        }
    }
    if found {
        let kept = PRICES
            .lock()
            .ok()
            .and_then(|p| p.clone())
            .unwrap_or_default();
        if let Ok(bytes) = serde_json::to_vec(&kept) {
            if let Err(e) = std::fs::write(path(&datadir), bytes) {
                tracing::warn!("Failed to keep the historical prices: {e}");
            }
        }
    }
    found
}

async fn lookup(client: &reqwest::Client, currency: Currency, timestamp: i64) -> Option<f64> {
    let url = format!(
        "https://mempool.space/api/v1/historical-price?currency={currency}&timestamp={timestamp}"
    );
    let response = client.get(url).send().await.ok()?;
    if !response.status().is_success() {
        return None;
    }
    let json: serde_json::Value = response.json().await.ok()?;
    rate_from_json(&json, currency)
}

/// The price in an answer of the endpoint:
/// `{"prices":[{"time":…,"USD":…,…}],…}`.
fn rate_from_json(json: &serde_json::Value, currency: Currency) -> Option<f64> {
    let rate = json
        .get("prices")?
        .get(0)?
        .get(currency.to_string())?
        .as_f64()?;
    (rate > 0.0).then_some(rate)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_price_is_read_from_the_answer() {
        let json = serde_json::json!({
            "prices": [{"time": 1764460800, "USD": 91234.5, "EUR": 78000.0}],
            "exchangeRates": {}
        });
        assert_eq!(rate_from_json(&json, Currency::USD), Some(91234.5));
        assert_eq!(rate_from_json(&json, Currency::EUR), Some(78000.0));
        // A currency the answer does not have, or a zero, is no price.
        assert_eq!(rate_from_json(&json, Currency::CHF), None);
        let zero = serde_json::json!({"prices": [{"time": 1, "USD": 0}]});
        assert_eq!(rate_from_json(&zero, Currency::USD), None);
        assert_eq!(rate_from_json(&serde_json::json!({}), Currency::USD), None);
    }

    #[test]
    fn days_are_asked_once() {
        let t = |s: i64| DateTime::from_timestamp(s, 0).unwrap();
        // Two transactions on one day, one the day before: two days.
        let days = missing(Currency::GBP, [t(90_000), t(100_000), t(10_000)]);
        assert_eq!(days, vec![1, 0]);
    }
}
