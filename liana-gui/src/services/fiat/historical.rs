//! Talia: the BTC price on the day a transaction happened, for the value
//! under each row of the history (decided 2026-11-30, as Talia for iPhone).
//!
//! Talia: the prices come from the price source the client chose, as one
//! series per currency, never one request per transaction day, so a request
//! says nothing about the vault (decided 2026-12-01). mempool.space gives its
//! whole history, CoinGecko its last year (all its free service gives). A
//! source with no history is not asked, and no other source is asked in its
//! place.
//!
//! A past day's price never changes, so it is kept: in memory, and in a small
//! file beside the global settings, and a day already kept is never replaced.
//! Everything is best-effort: a row with no price shows none. After an answer
//! the source is asked again an hour later at the earliest, after a failure
//! five minutes later, so a day the series lacks does not ask on every page.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};

use super::{Currency, PriceSource};
use crate::dir::LianaDirectory;

const FILE_NAME: &str = "talia-historical-prices.json";
/// A whole series is larger than one price.
const TIMEOUT: Duration = Duration::from_secs(20);
/// Talia: the largest series taken (decided 2026-12-01). mempool.space's
/// whole history in one currency, an hourly price since 2022, is about two
/// megabytes and grows by less than half a megabyte a year.
const MAX_SERIES_BYTES: usize = 8 * 1024 * 1024;
/// After a failure, the source is not asked again for this long.
const PAUSE: Duration = Duration::from_secs(5 * 60);
/// After an answer, the source is not asked again for this long.
const AGAIN: Duration = Duration::from_secs(60 * 60);
/// At most this many days are looked for on one page of history.
const MAX_DAYS: usize = 80;
/// CoinGecko's free service answers for this many days back, no more.
const COINGECKO_DAYS: u32 = 365;
/// The days before today whose kept price stands for the recent price.
const RECENT_DAYS: i64 = 7;

/// The prices known, by "CURRENCY:day" (days since 1970-01-01, UTC). `None`
/// until the file has been read.
static PRICES: Mutex<Option<HashMap<String, f64>>> = Mutex::new(None);
/// When a source may next be asked for a currency's series.
static NEXT_ASK: Mutex<Vec<(PriceSource, Currency, Instant)>> = Mutex::new(Vec::new());

fn day(time: DateTime<Utc>) -> i64 {
    time.timestamp().div_euclid(86_400)
}

fn key(currency: Currency, day: i64) -> String {
    format!("{currency}:{day}")
}

fn price_of_day(currency: Currency, day: i64) -> Option<f64> {
    PRICES
        .lock()
        .ok()?
        .as_ref()?
        .get(&key(currency, day))
        .copied()
}

/// How far from a day its price may come: mempool.space keeps one price a
/// week before 2022, so the nearest is at most 3 days away.
const NEAREST_DAYS: i64 = 3;

/// The price of one BTC in `currency` on the day of `time`, if known, else
/// the nearest day's within `NEAREST_DAYS`, as mempool.space answers a day
/// it has no price for (decided 2026-12-01: its series is weekly before
/// 2022).
pub fn price(currency: Currency, time: DateTime<Utc>) -> Option<f64> {
    let day = day(time);
    price_of_day(currency, day).or_else(|| {
        (1..=NEAREST_DAYS).find_map(|apart| {
            price_of_day(currency, day - apart).or_else(|| price_of_day(currency, day + apart))
        })
    })
}

/// Talia: the price kept for the latest of the last days before `now`, to
/// tell an absurd current price (decided 2026-12-01). None when none is
/// kept.
pub fn recent(currency: Currency, now: DateTime<Utc>) -> Option<f64> {
    let today = day(now);
    (1..=RECENT_DAYS).find_map(|back| price_of_day(currency, today - back))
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
pub fn load(datadir: &LianaDirectory) {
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

/// The address of `source`'s series of prices in `currency`. None for a
/// source with no history. It names the currency only, never a day.
fn series_url(source: PriceSource, currency: Currency) -> Option<String> {
    match source {
        PriceSource::MempoolSpace => Some(format!(
            "https://mempool.space/api/v1/historical-price?currency={currency}"
        )),
        PriceSource::CoinGecko => Some(format!(
            "https://api.coingecko.com/api/v3/coins/bitcoin/market_chart?vs_currency={}&days={COINGECKO_DAYS}",
            currency.to_string().to_lowercase()
        )),
        PriceSource::Wizardsardine => None,
    }
}

/// Whether `source` may be asked for `currency`'s series at `now`. When it
/// may, it is not asked again before `PAUSE` has passed, so two pages
/// opening together ask once.
fn claim(source: PriceSource, currency: Currency, now: Instant) -> bool {
    let Ok(mut next) = NEXT_ASK.lock() else {
        return false;
    };
    if next
        .iter()
        .any(|(s, c, at)| *s == source && *c == currency && now < *at)
    {
        return false;
    }
    next.retain(|(s, c, _)| !(*s == source && *c == currency));
    next.push((source, currency, now + PAUSE));
    true
}

fn ask_again_after(source: PriceSource, currency: Currency, wait: Duration) {
    if let Ok(mut next) = NEXT_ASK.lock() {
        next.retain(|(s, c, _)| !(*s == source && *c == currency));
        next.push((source, currency, Instant::now() + wait));
    }
}

/// Looks up the series of the chosen source when some of `days` is not
/// known yet, keeps the days it did not know, and says whether any of
/// `days` is known now.
pub async fn fetch(
    datadir: LianaDirectory,
    source: PriceSource,
    currency: Currency,
    days: Vec<i64>,
) -> bool {
    let Some(url) = series_url(source, currency) else {
        return false;
    };
    load(&datadir);
    if !claim(source, currency, Instant::now()) {
        return false;
    }
    let prices = match ask(&url, source).await {
        Some(json) => day_prices(series_from_json(source, currency, &json)),
        None => HashMap::new(),
    };
    if prices.is_empty() {
        return false;
    }
    ask_again_after(source, currency, AGAIN);
    if keep(currency, prices) {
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
    days.iter().any(|d| price_of_day(currency, *d).is_some())
}

/// Keeps the prices of the days not kept yet; a day kept is never replaced.
/// Says whether any day was new.
fn keep(currency: Currency, prices: HashMap<i64, f64>) -> bool {
    let Ok(mut kept) = PRICES.lock() else {
        return false;
    };
    let kept = kept.get_or_insert_with(HashMap::new);
    let mut new = false;
    for (day, rate) in prices {
        kept.entry(key(currency, day)).or_insert_with(|| {
            new = true;
            rate
        });
    }
    new
}

/// Talia: the source's own https address only, never a redirect elsewhere
/// (decided 2026-12-01).
fn client() -> Option<reqwest::Client> {
    reqwest::Client::builder()
        .timeout(TIMEOUT)
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .ok()
}

async fn ask(url: &str, source: PriceSource) -> Option<serde_json::Value> {
    let mut request = client()?.get(url);
    if let Some(user_agent) = source.user_agent() {
        request = request.header(reqwest::header::USER_AGENT, user_agent);
    }
    let response = request.send().await.ok()?;
    if !response.status().is_success() {
        return None;
    }
    crate::services::http::json_capped(response, MAX_SERIES_BYTES).await
}

/// The points of a series as (unix seconds, price). mempool.space:
/// `{"prices":[{"time":…,"USD":…},…],…}`; CoinGecko:
/// `{"prices":[[milliseconds, price],…],…}`.
fn series_from_json(
    source: PriceSource,
    currency: Currency,
    json: &serde_json::Value,
) -> Vec<(i64, f64)> {
    let Some(points) = json.get("prices").and_then(|p| p.as_array()) else {
        return Vec::new();
    };
    let name = currency.to_string();
    match source {
        PriceSource::MempoolSpace => points
            .iter()
            .filter_map(|p| Some((p.get("time")?.as_i64()?, p.get(&name)?.as_f64()?)))
            .collect(),
        PriceSource::CoinGecko => points
            .iter()
            .filter_map(|p| {
                let p = p.as_array()?;
                let millis = p.first()?.as_f64()?;
                Some(((millis / 1000.0) as i64, p.get(1)?.as_f64()?))
            })
            .collect(),
        PriceSource::Wizardsardine => Vec::new(),
    }
}

/// One price per day: the point nearest to noon (UTC) of that day. A point
/// with no positive price is no price (mempool.space writes -1 for one it
/// lacks).
fn day_prices(points: impl IntoIterator<Item = (i64, f64)>) -> HashMap<i64, f64> {
    let mut nearest: HashMap<i64, (i64, f64)> = HashMap::new();
    for (time, rate) in points {
        if rate <= 0.0 || !rate.is_finite() {
            continue;
        }
        let day = time.div_euclid(86_400);
        let from_noon = (time - (day * 86_400 + 43_200)).abs();
        if nearest
            .get(&day)
            .is_none_or(|(closest, _)| from_noon < *closest)
        {
            nearest.insert(day, (from_noon, rate));
        }
    }
    nearest
        .into_iter()
        .map(|(day, (_, rate))| (day, rate))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_plain_http_address_is_never_asked() {
        let _ = rustls::crypto::ring::default_provider().install_default();
        // Refused before anything is sent, as a redirect to http would be.
        let err = client()
            .unwrap()
            .get("http://127.0.0.1:9/")
            .send()
            .await
            .unwrap_err();
        assert!(err.is_builder(), "{}", err);
        for source in [PriceSource::MempoolSpace, PriceSource::CoinGecko] {
            let url = series_url(source, Currency::USD).unwrap();
            assert!(url.starts_with("https://"), "{}", url);
        }
    }

    /// The series is asked of the source the client chose, and its address
    /// names no day of the vault. A source with no history is not asked.
    #[test]
    fn the_series_is_asked_of_the_chosen_source_only() {
        let mempool = series_url(PriceSource::MempoolSpace, Currency::USD).unwrap();
        assert!(mempool.starts_with("https://mempool.space/"));
        assert!(mempool.ends_with("currency=USD"));
        let coingecko = series_url(PriceSource::CoinGecko, Currency::EUR).unwrap();
        assert!(coingecko.starts_with("https://api.coingecko.com/"));
        assert!(coingecko.contains("vs_currency=eur"));
        assert!(coingecko.ends_with("&days=365"));
        for url in [mempool, coingecko] {
            assert!(!url.contains("timestamp"));
        }
        assert_eq!(series_url(PriceSource::Wizardsardine, Currency::USD), None);
    }

    /// A source with no history is never asked, so nothing is fetched for it.
    #[tokio::test]
    async fn a_source_with_no_history_is_not_asked() {
        let datadir = LianaDirectory::new(std::env::temp_dir().join("talia-no-history-test"));
        assert!(!fetch(datadir, PriceSource::Wizardsardine, Currency::USD, vec![1]).await);
    }

    /// A made-up mempool.space series: hourly points, one per day for older
    /// days, and -1 where it lacks the currency.
    #[test]
    fn a_mempool_series_gives_one_price_a_day() {
        let json = serde_json::json!({
            "prices": [
                {"time": 172_800 + 39_600, "USD": 90.0, "EUR": -1},
                {"time": 172_800 + 43_200, "USD": 91.0, "EUR": 81.0},
                {"time": 172_800 + 46_800, "USD": 92.0, "EUR": 82.0},
                {"time": 86_400, "USD": 80.0, "EUR": -1},
                {"time": 0, "USD": 0, "EUR": 70.0}
            ],
            "exchangeRates": {}
        });
        let usd = day_prices(series_from_json(
            PriceSource::MempoolSpace,
            Currency::USD,
            &json,
        ));
        assert_eq!(usd, HashMap::from([(2, 91.0), (1, 80.0)]));
        let eur = day_prices(series_from_json(
            PriceSource::MempoolSpace,
            Currency::EUR,
            &json,
        ));
        assert_eq!(eur, HashMap::from([(2, 81.0), (0, 70.0)]));
    }

    /// A made-up CoinGecko series: a point at midnight each day, then now.
    #[test]
    fn a_coingecko_series_gives_one_price_a_day() {
        let json = serde_json::json!({
            "prices": [
                [0, 70.5],
                [86_400_000, 80.5],
                [86_400_000 + 3_600_000, 81.5],
                [172_800_000_u64, 90.5]
            ],
            "market_caps": [],
            "total_volumes": []
        });
        let usd = day_prices(series_from_json(
            PriceSource::CoinGecko,
            Currency::USD,
            &json,
        ));
        assert_eq!(usd, HashMap::from([(0, 70.5), (1, 81.5), (2, 90.5)]));
        assert!(series_from_json(
            PriceSource::CoinGecko,
            Currency::USD,
            &serde_json::json!({})
        )
        .is_empty());
    }

    /// Two pages opening together ask once; the source is asked again only
    /// after the pause.
    #[test]
    fn a_source_is_asked_once_at_a_time() {
        let now = Instant::now();
        assert!(claim(PriceSource::CoinGecko, Currency::NZD, now));
        assert!(!claim(PriceSource::CoinGecko, Currency::NZD, now));
        // Another source or currency is its own.
        assert!(claim(PriceSource::MempoolSpace, Currency::NZD, now));
        assert!(claim(PriceSource::CoinGecko, Currency::ZAR, now));
        assert!(claim(PriceSource::CoinGecko, Currency::NZD, now + PAUSE));
    }

    /// A day kept is never replaced by a later answer.
    #[test]
    fn a_kept_day_stays() {
        assert!(keep(Currency::SEK, HashMap::from([(10, 1.0), (11, 2.0)])));
        assert!(!keep(Currency::SEK, HashMap::from([(10, 9.0)])));
        assert!(keep(Currency::SEK, HashMap::from([(10, 9.0), (12, 3.0)])));
        assert_eq!(price_of_day(Currency::SEK, 10), Some(1.0));
        assert_eq!(price_of_day(Currency::SEK, 12), Some(3.0));
    }

    /// A day with no price of its own takes the nearest day's within three
    /// days, as mempool.space's weekly prices before 2022 need.
    #[test]
    fn a_day_without_a_price_takes_the_nearest() {
        let at = |day: i64| DateTime::from_timestamp(day * 86_400 + 43_200, 0).unwrap();
        keep(Currency::CHF, HashMap::from([(1_000, 7.0), (1_007, 8.0)]));
        assert_eq!(price(Currency::CHF, at(1_000)), Some(7.0));
        assert_eq!(price(Currency::CHF, at(1_003)), Some(7.0));
        assert_eq!(price(Currency::CHF, at(1_004)), Some(8.0));
        assert_eq!(price(Currency::CHF, at(990)), None);
    }

    /// The recent price is the latest kept of the days before today.
    #[test]
    fn the_recent_price_is_the_latest_day_before_today() {
        let now = DateTime::from_timestamp(20_000 * 86_400 + 600, 0).unwrap();
        assert_eq!(recent(Currency::NOK, now), None);
        keep(
            Currency::NOK,
            HashMap::from([(20_000, 5.0), (19_997, 3.0), (19_990, 1.0)]),
        );
        assert_eq!(recent(Currency::NOK, now), Some(3.0));
        keep(Currency::NOK, HashMap::from([(19_999, 4.0)]));
        assert_eq!(recent(Currency::NOK, now), Some(4.0));
    }

    #[test]
    fn days_are_asked_once() {
        let t = |s: i64| DateTime::from_timestamp(s, 0).unwrap();
        // Two transactions on one day, one the day before: two days.
        let days = missing(Currency::GBP, [t(90_000), t(100_000), t(10_000)]);
        assert_eq!(days, vec![1, 0]);
    }
}
