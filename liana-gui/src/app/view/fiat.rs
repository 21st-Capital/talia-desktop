use std::convert::TryFrom;

use iced::widget::Column;
use liana::miniscript::bitcoin::Amount;
use liana_ui::{
    component::{
        amount::{DisplayAmount, FiatAmount},
        text::text,
    },
    theme,
    widget::Container,
};

use crate::{
    app::cache,
    services::fiat::{Currency, PriceSource},
    t,
    utils::now,
};
#[derive(Debug)]
pub enum AmountConverterError {
    NonPositivePrice,
    /// Talia: the price is older than `MAX_PRICE_AGE` (decided 2026-12-01).
    StalePrice,
    /// Talia: the price is far from the recent days' (decided 2026-12-01).
    AbsurdPrice,
    ParseError(String),
    CurrencyMismatch {
        expected: Currency,
        actual: Currency,
    },
    ConversionError(String),
}

impl std::fmt::Display for AmountConverterError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Self::NonPositivePrice => write!(f, "{}", t!("fiat-price-positive")),
            Self::StalePrice => write!(f, "The price is too old"),
            Self::AbsurdPrice => write!(f, "The price is far from the recent days' price"),
            Self::ParseError(e) => write!(f, "Parse error: {e}"),
            Self::CurrencyMismatch { expected, actual } => {
                write!(
                    f,
                    "{}",
                    t!(
                        "fiat-currency-mismatch",
                        expected = expected,
                        actual = actual
                    )
                )
            }
            Self::ConversionError(e) => write!(f, "Conversion error: {e}"),
        }
    }
}

/// Used to convert a bitcoin `Amount` to fiat.
///
/// The price per BTC is guaranteed to be positive.
#[derive(Debug, Clone, Copy)]
pub struct FiatAmountConverter {
    price_per_btc: f64,
    /// When the price was last updated at the source (as a unix timestamp in seconds).
    updated_at: Option<u64>,
    /// The request that was used to fetch the price.
    request: cache::FiatPriceRequest,
}

impl FiatAmountConverter {
    /// Create a new `FiatAmountConverter`.
    ///
    /// Returns an error if `price_per_btc` is not positive.
    pub fn new(
        price_per_btc: f64,
        updated_at: Option<u64>,
        request: cache::FiatPriceRequest,
    ) -> Result<Self, AmountConverterError> {
        if price_per_btc <= 0.0 {
            return Err(AmountConverterError::NonPositivePrice);
        }
        Ok(Self {
            price_per_btc,
            updated_at,
            request,
        })
    }

    /// Get the price as a `FiatAmount`.
    pub fn to_fiat_amount(&self) -> FiatAmount {
        FiatAmount::new(self.price_per_btc, self.request.currency)
            .expect("price_per_btc is guaranteed to be positive")
    }

    pub fn price_per_btc(&self) -> f64 {
        self.price_per_btc
    }

    pub fn updated_at(&self) -> Option<u64> {
        self.updated_at
    }

    pub fn source(&self) -> PriceSource {
        self.request.source
    }

    pub fn currency(&self) -> Currency {
        self.request.currency
    }

    pub fn requested_at(&self) -> std::time::Instant {
        self.request.instant
    }

    /// Convert a bitcoin `Amount` to a `FiatAmount`.
    pub fn convert(&self, btc_amount: Amount) -> FiatAmount {
        // Note that price_per_btc is guaranteed to be positive by FiatAmountConverter::new()
        // and a BTC `Amount` converted to f64 must be non-negative.
        let fiat_amt = btc_amount.to_btc() * self.price_per_btc();
        FiatAmount::new(fiat_amt, self.currency()).expect("fiat amount is non-negative")
    }

    /// Convert a `FiatAmount` to a bitcoin `Amount`.
    pub fn convert_to_btc(&self, fiat_amount: &FiatAmount) -> Result<Amount, AmountConverterError> {
        if fiat_amount.currency() != self.currency() {
            return Err(AmountConverterError::CurrencyMismatch {
                expected: self.currency(),
                actual: fiat_amount.currency(),
            });
        }
        // Note that price_per_btc is guaranteed to be positive by FiatAmountConverter::new().
        let btc_amt = fiat_amount.amount() / self.price_per_btc();
        // Round to 8 decimal places so that we can convert to a BTC `Amount`.
        let rounded = (btc_amt * 100_000_000.0).round() / 100_000_000.0;
        Amount::from_btc(rounded).map_err(|e| AmountConverterError::ConversionError(e.to_string()))
    }

    /// Create a container with summary information about the fiat price.
    pub fn to_container_summary<'a, M: 'a>(&self) -> Container<'a, M> {
        Container::new(
            Column::new()
                .push(text(t!(
                    "fiat-exchange-rate",
                    amount = self.to_fiat_amount().to_formatted_string(),
                    currency = self.currency()
                )))
                .push(text(t!("fiat-source", source = self.source())))
                .push(text(t!(
                    "fiat-last-updated-source",
                    time = self
                        .updated_at()
                        .map(|t| t!(
                            "time-seconds-ago",
                            count = now().as_secs().saturating_sub(t)
                        ))
                        .unwrap_or_else(|| t!("common-not-available"))
                )))
                .push(text(t!(
                    "fiat-last-requested",
                    time = t!(
                        "time-seconds-ago",
                        count = self.requested_at().elapsed().as_secs()
                    )
                ))),
        )
        .style(theme::card::simple)
        .padding(10)
    }
}

impl TryFrom<&cache::FiatPrice> for FiatAmountConverter {
    type Error = AmountConverterError;

    fn try_from(fiat_price: &cache::FiatPrice) -> Result<Self, Self::Error> {
        let cache::FiatPrice { res, request, .. } = fiat_price;
        res.as_ref()
            .map_err(|e| AmountConverterError::ParseError(e.to_string()))
            .and_then(|price| {
                check_price(
                    price.value,
                    price.updated_at,
                    request.instant.elapsed(),
                    now().as_secs(),
                    crate::services::fiat::historical::recent(request.currency, chrono::Utc::now()),
                )?;
                Self::new(price.value, price.updated_at, *request)
            })
    }
}

/// Talia: a price older than this is not used (decided 2026-12-01). The app
/// asks every five minutes, and mempool.space dates its price and renews it
/// at least every hour.
const MAX_PRICE_AGE: std::time::Duration = std::time::Duration::from_secs(3 * 60 * 60);
/// Talia: a price more than this many times above or below the one kept for
/// the latest of the last days is not used (decided 2026-12-01). Wide enough
/// for any day the market has had in years, narrow enough for a wrong unit or
/// currency.
const MAX_PRICE_JUMP: f64 = 2.0;

/// Talia: whether a price may show and convert amounts (decided 2026-12-01).
/// Send turns a figure typed in money into BTC with it, so a stale or absurd
/// price is not used at all: the vault then shows BTC only, as with no price.
/// Stale: dated by the source (`updated_at`, unix seconds) or asked by the
/// app (`asked` ago) more than `MAX_PRICE_AGE` before `now`. Absurd: more
/// than `MAX_PRICE_JUMP` times above or below `recent`, the price kept for
/// one of the last days, when one is kept.
fn check_price(
    price: f64,
    updated_at: Option<u64>,
    asked: std::time::Duration,
    now: u64,
    recent: Option<f64>,
) -> Result<(), AmountConverterError> {
    let dated = updated_at.map(|at| std::time::Duration::from_secs(now.saturating_sub(at)));
    if asked > MAX_PRICE_AGE || dated.is_some_and(|age| age > MAX_PRICE_AGE) {
        return Err(AmountConverterError::StalePrice);
    }
    if let Some(recent) = recent.filter(|recent| *recent > 0.0) {
        let ratio = price / recent;
        if !(1.0 / MAX_PRICE_JUMP..=MAX_PRICE_JUMP).contains(&ratio) {
            return Err(AmountConverterError::AbsurdPrice);
        }
    }
    Ok(())
}

/// Talia: what a transaction was worth when it happened, for its row of the
/// history (decided 2026-11-30, as Talia for iPhone): that day's price
/// (`services::fiat::historical`), shown as approximate; one no block holds
/// yet is worth today's price. None in BTC-only mode, or while the day's
/// price is not known.
pub fn value_at(
    converter: Option<&FiatAmountConverter>,
    time: Option<chrono::DateTime<chrono::Utc>>,
    amount: Amount,
) -> Option<liana_ui::component::panels::home::payment::FiatPrice> {
    use liana_ui::component::panels::home::payment::{FiatPrice, FiatSource};
    let converter = converter?;
    match time {
        Some(time) => {
            let rate = crate::services::fiat::historical::price(converter.currency(), time)?;
            Some(FiatPrice {
                amount: FiatAmount::new(amount.to_btc() * rate, converter.currency()).ok()?,
                source: FiatSource::Timestamp,
            })
        }
        None => Some(FiatPrice {
            amount: converter.convert(amount),
            source: FiatSource::User,
        }),
    }
}

/// Talia: the days of these transactions whose price is not known yet,
/// looked up in the background (decided 2026-11-30). The task ends in
/// `Message::HistoricalPrices` when it found any, which draws the rows again.
pub fn fetch_prices(
    converter: Option<&FiatAmountConverter>,
    datadir: &crate::dir::LianaDirectory,
    times: impl IntoIterator<Item = chrono::DateTime<chrono::Utc>>,
) -> iced::Task<crate::app::message::Message> {
    let Some(converter) = converter else {
        return iced::Task::none();
    };
    // Talia: the kept prices are read before any is looked for, so the
    // current price is checked against them from the start (decided
    // 2026-12-01).
    crate::services::fiat::historical::load(datadir);
    let currency = converter.currency();
    let days = crate::services::fiat::historical::missing(currency, times);
    if days.is_empty() {
        return iced::Task::none();
    }
    let datadir = datadir.clone();
    iced::Task::perform(
        // Talia: from the source the client chose (decided 2026-12-01).
        crate::services::fiat::historical::fetch(datadir, converter.source(), currency, days),
        |found| {
            if found {
                crate::app::message::Message::HistoricalPrices
            } else {
                crate::app::message::Message::HistoricalPricesNone
            }
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_new_fiat_amount_converter() {
        let request = cache::FiatPriceRequest {
            source: PriceSource::CoinGecko,
            currency: Currency::USD,
            instant: std::time::Instant::now(),
        };
        // Try with non-positive prices.
        for price in &[-1000.0, -10.5, -0.0, 0.0] {
            let result = FiatAmountConverter::new(*price, None, request);
            assert!(result.is_err());
            assert!(matches!(
                result.unwrap_err(),
                AmountConverterError::NonPositivePrice
            ));
        }

        // Check a positive price works.
        assert!(FiatAmountConverter::new(27.12, None, request).is_ok());
    }

    /// A price too old, or far from the recent days', is not used.
    #[test]
    fn a_stale_or_absurd_price_is_not_used() {
        use std::time::Duration;
        let now = 1_764_547_200;
        let fresh = Duration::from_secs(60);
        assert!(check_price(90_000.0, Some(now - 600), fresh, now, Some(91_000.0)).is_ok());
        // No date from the source, nothing kept: only the app's own age.
        assert!(check_price(90_000.0, None, fresh, now, None).is_ok());
        // A date in the future (a clock behind) is not old.
        assert!(check_price(90_000.0, Some(now + 600), fresh, now, None).is_ok());

        // Stale: dated by the source, or asked by the app, too long ago.
        let old = now - MAX_PRICE_AGE.as_secs() - 1;
        assert!(matches!(
            check_price(90_000.0, Some(old), fresh, now, None),
            Err(AmountConverterError::StalePrice)
        ));
        assert!(matches!(
            check_price(90_000.0, None, MAX_PRICE_AGE + fresh, now, None),
            Err(AmountConverterError::StalePrice)
        ));

        // Absurd: ten times, or a tenth of, the recent price; a wide day
        // still passes.
        for wrong in [900_000.0, 9_000.0] {
            assert!(matches!(
                check_price(wrong, None, fresh, now, Some(90_000.0)),
                Err(AmountConverterError::AbsurdPrice)
            ));
        }
        assert!(check_price(60_000.0, None, fresh, now, Some(90_000.0)).is_ok());
        assert!(check_price(150_000.0, None, fresh, now, Some(90_000.0)).is_ok());
    }

    /// The converter of a cached price is refused when the source dated it
    /// too long ago, so Send has no money figure to convert.
    #[test]
    fn no_converter_from_a_stale_price() {
        use crate::services::fiat::api::GetPriceResult;
        let request = cache::FiatPriceRequest::new(PriceSource::MempoolSpace, Currency::USD);
        let price = |updated_at| cache::FiatPrice {
            res: Ok(GetPriceResult {
                value: 90_000.0,
                updated_at,
            }),
            request,
        };
        assert!(FiatAmountConverter::try_from(&price(Some(now().as_secs()))).is_ok());
        assert!(matches!(
            FiatAmountConverter::try_from(&price(Some(1_000))),
            Err(AmountConverterError::StalePrice)
        ));
    }
}
