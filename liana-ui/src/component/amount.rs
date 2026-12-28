use std::num::ParseFloatError;

pub use bitcoin::Amount;
use iced::{widget::row, Alignment};
use liana_i18n::{t, SupportedLocale};

use crate::{component::text::*, theme::amount, widget::*};

pub trait DisplayAmount {
    fn to_formatted_string(&self) -> String;
}

impl DisplayAmount for Amount {
    fn to_formatted_string(&self) -> String {
        format_f64_as_string(self.to_btc(), " ", 8, true)
    }
}

/// Talia: an amount as the iPhone app writes it where it is the thing to
/// read, the balance and the history: every digit in one weight and colour,
/// no grouping, no trailing zeros (decided 2026-11-30). "0.43999604 BTC",
/// "0.0015 BTC", "2 BTC".
pub fn btc_plain(a: &Amount) -> String {
    let exact = btc_exact(a);
    let figure = exact.trim_end_matches(" BTC");
    let figure = figure.trim_end_matches('0').trim_end_matches('.');
    format!("{figure} BTC")
}

/// Talia: an amount with all eight decimals, "0.00150000 BTC", where the
/// figure is compared digit by digit with a signing device or is the text of
/// an amount field: the Confirm card and a draft being signed, as on the
/// iPhone (decided 2026-11-30). Everywhere else use [`btc_plain`].
pub fn btc_exact(a: &Amount) -> String {
    let sats = a.to_sat();
    format!("{}.{:08} BTC", sats / 100_000_000, sats % 100_000_000)
}

/// Talia: a small amount in sats, as the iPhone app writes a network fee:
/// "1830 sats", "12'345 sats" (decided 2026-11-30, the separator
/// 2026-12-28).
pub fn sats_plain(a: &Amount) -> String {
    format!("{} sats", write_money(&a.to_sat().to_string()))
}

/// Talia: between the thousands of an amount of money (decided 2026-12-28).
const THOUSANDS: char = '\'';
/// An amount has them from 10,000 on: this many digits.
const THOUSANDS_FROM: usize = 5;

/// Talia: a plain number as money is written, the same in every language:
/// "5000.00", "56'999.49" (decided 2026-12-28).
///
/// Amounts are kept and typed as plain numbers, "56999.49"; this is only how
/// they are drawn. Text that is not a number yet is left as it is.
pub fn write_money(plain: &str) -> String {
    let whole = plain.split('.').next().unwrap_or_default();
    if whole.len() < THOUSANDS_FROM || !whole.chars().all(|c| c.is_ascii_digit()) {
        return plain.to_string();
    }
    format!(
        "{}{}",
        format_amount_number_part(whole, &THOUSANDS.to_string()),
        &plain[whole.len()..]
    )
}

/// Where a place in the plain number is once it is written: after the same
/// digit, before a separator that follows it.
pub fn written_index(plain: &str, index: usize) -> usize {
    let written = write_money(plain);
    let mut left = index;
    for (i, c) in written.chars().enumerate() {
        if left == 0 {
            return i;
        }
        if c != THOUSANDS {
            left -= 1;
        }
    }
    written.chars().count()
}

/// The other way round: the place in the plain number.
pub fn plain_index(plain: &str, index: usize) -> usize {
    write_money(plain)
        .chars()
        .take(index)
        .filter(|c| *c != THOUSANDS)
        .count()
}

/// Talia: an amount of money as it was typed or pasted, as a plain number
/// (decided 2026-12-28).
///
/// One comma or point alone is the start of the cents, whichever the keyboard
/// has, except where the language writes its thousands with a comma and three
/// digits follow. With both, the last one is. None when it cannot be told: an
/// amount is never guessed.
pub fn read_money(text: &str) -> Option<String> {
    read_money_in(text, liana_i18n::current_locale())
}

fn read_money_in(text: &str, locale: SupportedLocale) -> Option<String> {
    let text: String = text
        .chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, '\'' | '\u{2019}'))
        .collect();
    let in_thousands = |whole: &str, sign: char| {
        whole.split(sign).enumerate().all(|(i, part)| {
            part.chars().all(|c| c.is_ascii_digit())
                && (part.len() == 3 || i == 0 && (1..=3).contains(&part.len()))
        })
    };
    match (text.rfind(','), text.rfind('.')) {
        (Some(comma), Some(point)) => {
            let (at, sign) = if comma > point {
                (comma, '.')
            } else {
                (point, ',')
            };
            let (whole, cents) = (&text[..at], &text[at + 1..]);
            (in_thousands(whole, sign) && !cents.is_empty())
                .then(|| format!("{}.{cents}", whole.replace(sign, "")))
        }
        (Some(_), None) if locale != SupportedLocale::De && in_thousands(&text, ',') => {
            Some(text.replace(',', ""))
        }
        (Some(first), None) => (text.find(',') == Some(first)).then(|| text.replace(',', ".")),
        (None, _) => Some(text),
    }
}

/// Talia: what stands for an amount while balances are hidden, as the
/// iPhone app writes it (decided 2026-12-02): five dots for an amount, its
/// unit too, and four for its value in money or a network fee.
pub const HIDDEN: &str = "\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}";
/// See [`HIDDEN`].
pub const HIDDEN_SMALL: &str = "\u{2022}\u{2022}\u{2022}\u{2022}";

static AMOUNTS_HIDDEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Talia: balances are hidden, with the eye beside the Vault page's balance
/// (decided 2026-12-02). One switch for every open vault, kept in the global
/// settings, as the iPhone app keeps it. Read once by each page that hides
/// its amounts (Vault, Transactions, a transaction, Coins, Addresses) and
/// passed down; Send, Drafts, Refresh and Rescue never read it, so a vault
/// is still used in full while its balances are hidden, as in Sparrow
/// Wallet.
pub fn amounts_hidden() -> bool {
    AMOUNTS_HIDDEN.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn set_amounts_hidden(hidden: bool) {
    AMOUNTS_HIDDEN.store(hidden, std::sync::atomic::Ordering::Relaxed);
}

/// `shown`, or [`HIDDEN`] while `hidden`.
pub fn or_hidden(shown: String, hidden: bool) -> String {
    if hidden {
        HIDDEN.to_string()
    } else {
        shown
    }
}

/// A value in money or a fee: `shown`, or [`HIDDEN_SMALL`] while `hidden`.
pub fn or_hidden_small(shown: String, hidden: bool) -> String {
    if hidden {
        HIDDEN_SMALL.to_string()
    } else {
        shown
    }
}

/// Amount with default size and colors.
pub fn amount<'a, T: 'a>(a: &Amount) -> Row<'a, T> {
    amount_with_font(a, crate::component::text::legacy::P1_REGULAR_SPEC)
}

/// Amount with default colors. Talia: written as the iPhone app writes it,
/// every digit in one weight and colour and no trailing zeros
/// ([`btc_plain`]), on every page (decided 2026-11-30).
pub fn amount_with_font<'a, T: 'a>(a: &Amount, font: TextSpec) -> Row<'a, T> {
    render_amount(a, font, false)
}

/// The same amount, pulsing while the vault syncs.
pub fn amount_with_font_blink<'a, T: 'a>(a: &Amount, font: TextSpec) -> Row<'a, T> {
    render_amount(a, font, true)
}

//
// Helpers
//

/// Formats an f64 as a string with a custom separator and number of decimals,
/// padding the decimal part with zeros if needed.
/// If `sep_decimals` is true, the separator is also applied to the decimal part,
/// grouping from the right.
pub fn format_f64_as_string(
    value: f64,
    sep: &str,
    num_decimals: usize,
    sep_decimals: bool,
) -> String {
    // Format with the requested number of decimals.
    let amount = format!("{value:.num_decimals$}");

    // Split into integer and fractional parts.
    let (integer, fraction) = match amount.split_once('.') {
        Some((i, f)) => (i, f),
        None => (amount.as_str(), ""), // num_decimals must be 0
    };

    let integer = format_amount_number_part(integer, sep);

    if num_decimals > 0 {
        let fraction = if sep_decimals {
            format_amount_number_part(fraction, sep)
        } else {
            fraction.to_string()
        };
        format!("{integer}.{fraction}")
    } else {
        integer
    }
}

// Format a "part" of a number string with spaces to fit display requirements.
// Currently using French formatting rules so digits are space-separated in groups
// of three, starting from the right side. Incidentally, this works for both the
// integer portion of the number as well as the fraction part.
// Ex:
//   1000 => 1 000
//   100000 => 100 000
fn format_amount_number_part(s: &str, sep: &str) -> String {
    let mut part = s
        .chars()
        .collect::<Vec<_>>()
        .rchunks(3)
        .map(|c| c.iter().collect::<String>())
        .collect::<Vec<_>>();
    part.reverse();

    part.join(sep)
}

fn render_amount<'a, T: 'a>(a: &Amount, font: TextSpec, blink: bool) -> Row<'a, T> {
    row![apply(btc_plain(a), font).style(move |theme| amount::sats(theme, blink))]
        .align_y(iced::Alignment::Center)
}

macro_rules! currency_enum {
    ($name:ident { $($variant:ident),* $(,)? }) => {
        #[derive(Debug, Clone, Copy, Hash, PartialEq, Eq, Default)]
        pub enum $name {
            #[default]
            $($variant,)*
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                match self {
                    $(Self::$variant => write!(f, stringify!($variant)),)*
                }
            }
        }

        impl std::str::FromStr for $name {
            type Err = String;

            fn from_str(s: &str) -> Result<Self, Self::Err> {
                match s.to_uppercase().as_str() {
                    $(stringify!($variant) => Ok(Self::$variant),)*
                    _ => Err(t!("fiat-invalid-currency")),
                }
            }
        }

    };
}

currency_enum!(Currency {
    USD, // macro sets first variant as the default
    AED,
    AMD,
    ARS,
    AUD,
    BAM,
    BDT,
    BHD,
    BMD,
    BRL,
    CAD,
    CHF,
    CLP,
    CNY,
    COP,
    CRC,
    CZK,
    DKK,
    DOP,
    EUR,
    GBP,
    GEL,
    GTQ,
    HKD,
    HNL,
    HUF,
    IDR,
    ILS,
    INR,
    JPY,
    KES,
    KRW,
    KWD,
    LKR,
    LBP,
    MMK,
    MXN,
    MYR,
    NGN,
    NOK,
    NZD,
    PEN,
    PHP,
    PKR,
    PLN,
    RON,
    RUB,
    SAR,
    SEK,
    SGD,
    SVC,
    THB,
    TRY,
    TWD,
    UAH,
    VEF,
    VND,
    ZAR,
    ZMW,
});

impl Currency {
    /// Talia: the sign Send's amount chip shows for the currency, the
    /// iPhone's where it has one (decided 2026-11-30); the code otherwise.
    pub fn sign(&self) -> String {
        match self {
            Currency::USD => "$",
            Currency::EUR => "€",
            Currency::GBP => "£",
            Currency::JPY | Currency::CNY => "¥",
            Currency::CAD => "C$",
            Currency::AUD => "A$",
            _ => return self.to_string(),
        }
        .to_string()
    }

    /// Returns the number of decimals required for the minor unit.
    pub fn decimals(&self) -> usize {
        match self {
            Currency::CLP | Currency::JPY | Currency::KRW | Currency::VND => 0,
            Currency::BHD | Currency::KWD => 3,
            _ => 2,
        }
    }
}

/// A non-negative fiat amount with a specific currency.
#[derive(Debug, Clone, Copy)]
pub struct FiatAmount {
    amount: f64,
    currency: Currency,
}

#[derive(Debug, Clone)]
pub enum AmountError {
    Negative,
    ParseError(String),
}

impl std::fmt::Display for AmountError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Self::Negative => write!(f, "{}", t!("fiat-amount-non-negative")),
            Self::ParseError(e) => write!(f, "Parse error: {e}"),
        }
    }
}

impl FiatAmount {
    pub fn new(amount: f64, currency: Currency) -> Result<Self, AmountError> {
        if amount < 0.0 {
            return Err(AmountError::Negative);
        }
        Ok(Self { amount, currency })
    }

    /// Parse a fiat amount from a string in the given currency.
    pub fn from_str_in(s: &str, currency: Currency) -> Result<Self, AmountError> {
        let amount: f64 = s
            .trim()
            .parse()
            .map_err(|e: ParseFloatError| AmountError::ParseError(e.to_string()))?;
        Self::new(amount, currency)
    }

    pub fn amount(&self) -> f64 {
        self.amount
    }

    pub fn currency(&self) -> Currency {
        self.currency
    }

    /// Format a fiat amount as a plain number with required decimal places for currency: no thousands
    /// separator.
    pub fn to_rounded_string(&self) -> String {
        format_f64_as_string(self.amount, "", self.currency().decimals(), false)
    }

    /// Format a fiat amount as a string with a tilde (~) prefix to indicate approximation.
    pub fn to_display_string(&self) -> String {
        self.to_display_string_approx(true)
    }

    /// Format a fiat amount as a string, with a tilde (~) prefix only when
    /// `approximate` (an exact, user-known price shows no `~`).
    pub fn to_display_string_approx(&self, approximate: bool) -> String {
        let prefix = if approximate { "~" } else { "" };
        format!("{prefix}{} {}", self.to_formatted_string(), self.currency())
    }
}

// Format a fiat amount as a string with required decimal places for currency. Talia: "5000.00",
// "56'999.49" (decided 2026-12-28).
impl DisplayAmount for FiatAmount {
    fn to_formatted_string(&self) -> String {
        write_money(&self.to_rounded_string())
    }
}

/// Size preset for [`amount_with_fiat`]: picks the BTC-amount and fiat text specs.
#[derive(Debug, Clone, Copy)]
pub enum AmountSize {
    S,
    M,
    L,
}

impl AmountSize {
    pub fn amount_spec(self) -> TextSpec {
        match self {
            AmountSize::S => new::CAPTION_SPEC,
            AmountSize::M => new::H2_SEMI_SPEC,
            AmountSize::L => new::D2_SPEC,
        }
    }

    fn fiat_spec(self) -> TextSpec {
        match self {
            AmountSize::S => new::CAPTION_SPEC,
            AmountSize::M => new::H3_SPEC,
            AmountSize::L => new::H1_SPEC,
        }
    }
}

/// Width of an amount column set in `spec` that fits each of these amounts on one line, so the amounts
/// of a list line up. Talia: no wider than this list needs, which leaves the rest to the names
/// (decided 2026-12-28).
pub fn amount_column_width<'a>(
    amounts: impl Iterator<Item = &'a Amount>,
    spec: TextSpec,
    hidden: bool,
) -> f32 {
    let width = |text: &str| {
        crate::component::text::width(text, spec.font, spec.size.unwrap_or(P1_SIZE)).ceil()
    };
    if hidden {
        return width(HIDDEN);
    }
    let longest = amounts
        .map(btc_plain)
        .max_by_key(|amount| amount.len())
        .unwrap_or_default();
    // Another amount as long can have wider digits.
    ('0'..='9')
        .map(|digit| width(&longest.replace(|c: char| c.is_ascii_digit(), &digit.to_string())))
        .fold(0.0, f32::max)
}

/// A BTC amount with an optional fiat value beside it and an optional trailing
/// element after the fiat (e.g. a price-source tooltip), in a consistent format.
///
/// `to_fiat` converts the amount to fiat (typically `|a| converter.convert(a)`);
/// when `None`, only the BTC amount is shown. The fiat value is rendered in the
/// amount colors with a `~` approximation prefix, to match the BTC amount.
pub fn amount_with_fiat_tooltip<'a, M: 'a, F: Fn(Amount) -> FiatAmount>(
    a: &Amount,
    to_fiat: Option<F>,
    size: AmountSize,
    approximate: bool,
    tooltip: Option<Element<'a, M>>,
) -> Element<'a, M> {
    amount_with_fiat_or_hidden(a, to_fiat, size, approximate, tooltip, false)
}

/// [`amount_with_fiat_tooltip`], with the dots in place of both figures
/// while balances are `hidden` (see [`amounts_hidden`]).
pub fn amount_with_fiat_or_hidden<'a, M: 'a, F: Fn(Amount) -> FiatAmount>(
    a: &Amount,
    to_fiat: Option<F>,
    size: AmountSize,
    approximate: bool,
    tooltip: Option<Element<'a, M>>,
    hidden: bool,
) -> Element<'a, M> {
    let btc = if hidden {
        row![apply(HIDDEN.to_string(), size.amount_spec())
            .style(move |theme| amount::sats(theme, false))]
        .align_y(Alignment::Center)
    } else {
        amount_with_font(a, size.amount_spec())
    };
    let fiat = to_fiat.map(|to_fiat| {
        apply(
            or_hidden_small(to_fiat(*a).to_display_string_approx(approximate), hidden),
            size.fiat_spec(),
        )
        .style(|t| amount::zeroes(t, false))
    });
    row![btc, fiat, tooltip]
        .spacing(10)
        .align_y(Alignment::Center)
        .wrap()
        .into()
}

/// A BTC amount with an optional fiat value beside it, in a consistent format.
/// The fiat is shown as an approximation (`~`). See [`amount_with_fiat_tooltip`]
/// for the variant with an exact/approximate flag and a trailing tooltip.
pub fn amount_with_fiat<'a, M: 'a, F: Fn(Amount) -> FiatAmount>(
    a: &Amount,
    to_fiat: Option<F>,
    size: AmountSize,
) -> Element<'a, M> {
    amount_with_fiat_tooltip(a, to_fiat, size, true, None)
}

#[cfg(test)]
mod plain_tests {
    use super::*;

    #[test]
    fn a_hidden_amount_is_dots_its_unit_too() {
        assert_eq!(or_hidden("0.0015 BTC".into(), true), "\u{2022}".repeat(5));
        assert_eq!(or_hidden("0.0015 BTC".into(), false), "0.0015 BTC");
        assert_eq!(
            or_hidden_small("~$150.00".into(), true),
            "\u{2022}".repeat(4)
        );
        assert_eq!(or_hidden_small("1830 sats".into(), false), "1830 sats");
    }

    #[test]
    fn plain_amounts_keep_eight_decimals_and_no_grouping() {
        assert_eq!(btc_plain(&Amount::from_sat(43_999_604)), "0.43999604 BTC");
        assert_eq!(btc_plain(&Amount::from_sat(0)), "0 BTC");
        assert_eq!(btc_plain(&Amount::from_sat(150_000)), "0.0015 BTC");
        assert_eq!(btc_plain(&Amount::from_sat(586_410)), "0.0058641 BTC");
        assert_eq!(btc_plain(&Amount::from_sat(1_000_000_000)), "10 BTC");
        assert_eq!(btc_exact(&Amount::from_sat(150_000)), "0.00150000 BTC");
        assert_eq!(btc_exact(&Amount::from_sat(0)), "0.00000000 BTC");
        assert_eq!(
            btc_plain(&Amount::from_sat(2_100_000_000_000_000)),
            "21000000 BTC"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Send's chip shows the iPhone's sign for a currency it has one for,
    /// the code for the others.
    #[test]
    fn a_currency_shows_the_iphones_sign_or_its_code() {
        assert_eq!(Currency::USD.sign(), "$");
        assert_eq!(Currency::EUR.sign(), "€");
        assert_eq!(Currency::GBP.sign(), "£");
        assert_eq!(Currency::CAD.sign(), "C$");
        assert_eq!(Currency::CHF.sign(), "CHF");
        assert_eq!(Currency::AED.sign(), "AED");
    }

    #[test]
    fn a_fee_in_sats_groups_its_thousands() {
        assert_eq!(sats_plain(&Amount::from_sat(0)), "0 sats");
        assert_eq!(sats_plain(&Amount::from_sat(120)), "120 sats");
        assert_eq!(sats_plain(&Amount::from_sat(1_830)), "1830 sats");
        assert_eq!(sats_plain(&Amount::from_sat(12_345)), "12'345 sats");
        assert_eq!(sats_plain(&Amount::from_sat(1_234_567)), "1'234'567 sats");
    }

    #[test]
    fn money_is_written_with_its_thousands_apart() {
        for (plain, written) in [
            ("", ""),
            ("0", "0"),
            ("250", "250"),
            ("9999.5", "9999.5"),
            ("10000", "10'000"),
            ("56999.49", "56'999.49"),
            ("123456.", "123'456."),
            ("1234567.10", "1'234'567.10"),
            // Being typed: left alone until it is a number.
            ("12345,", "12345,"),
        ] {
            assert_eq!(write_money(plain), written);
            // A place in the number and the same place once it is written.
            for index in 0..=plain.len() {
                let there = written_index(plain, index);
                assert_eq!(plain_index(plain, there), index, "{plain} {index}");
            }
            assert_eq!(written_index(plain, plain.len()), written.len());
        }
        // Either side of a separator is between the same two digits.
        assert_eq!(plain_index("56999.49", 2), 2);
        assert_eq!(plain_index("56999.49", 3), 2);
        let usd = |amount| FiatAmount::new(amount, Currency::USD).unwrap();
        assert_eq!(usd(5_000.0).to_formatted_string(), "5000.00");
        assert_eq!(usd(56_999.49).to_formatted_string(), "56'999.49");
    }

    #[test]
    fn money_is_read_and_never_guessed() {
        for locale in [SupportedLocale::En, SupportedLocale::De] {
            let read = |text: &str| read_money_in(text, locale);
            // What the app writes, and what other apps do.
            for text in [
                "56999.49",
                "56'999.49",
                "56,999.49",
                "56.999,49",
                "56\u{2019}999,49",
                "56 999,49",
                " 56999,49 ",
            ] {
                assert_eq!(read(text).as_deref(), Some("56999.49"), "{text}");
            }
            for text in ["12,5", "12.5"] {
                assert_eq!(read(text).as_deref(), Some("12.5"));
            }
            assert_eq!(read("12,").as_deref(), Some("12."));
            for text in ["1'234'567.10", "1,234,567.10", "1.234.567,10"] {
                assert_eq!(read(text).as_deref(), Some("1234567.10"));
            }
            // It cannot be told what is meant.
            for text in ["1,2,3", "12.5,", "1.23,4", "12,34.5", "56.999,", ",5.1"] {
                assert_eq!(read(text), None, "{text}");
            }
            // One digit too many behind the point is not a thousand: the
            // amount is refused by its number of cents.
            assert_eq!(read("43.981").as_deref(), Some("43.981"));
            // What it writes, it reads.
            for plain in ["250", "9999.5", "56999.49", "1234567.10"] {
                assert_eq!(read(&write_money(plain)).as_deref(), Some(plain));
            }
        }
        let read = |locale| read_money_in("43,981", locale);
        assert_eq!(read(SupportedLocale::En).as_deref(), Some("43981"));
        assert_eq!(read(SupportedLocale::De).as_deref(), Some("43.981"));
    }

    #[test]
    fn test_new_fiat_amount() {
        // Try with negative amounts.
        for amt in &[-1000.0, -10.5, -0.1] {
            let result = FiatAmount::new(*amt, Currency::USD);
            assert!(result.is_err());
            assert!(matches!(result.unwrap_err(), AmountError::Negative));
        }

        // Check non-negative amounts work.
        for amt in &[-0.0, 0.0, 0.1, 27.12] {
            let result = FiatAmount::new(*amt, Currency::USD);
            assert!(result.is_ok());
        }
    }

    #[test]
    fn test_amount_as_str() {
        assert_eq!(
            "0.00 799 800",
            bitcoin::Amount::from_btc(0.00799800)
                .unwrap()
                .to_formatted_string()
        );
        assert_eq!(
            "1 000.00 799 800",
            bitcoin::Amount::from_btc(1000.00799800)
                .unwrap()
                .to_formatted_string()
        );
        assert_eq!(
            "1 000.00 000 000",
            bitcoin::Amount::from_btc(1000.0)
                .unwrap()
                .to_formatted_string()
        );
        assert_eq!(
            "0.00 012 340",
            bitcoin::Amount::from_btc(0.00012340)
                .unwrap()
                .to_formatted_string()
        )
    }

    #[test]
    fn test_format_f64_as_string() {
        assert_eq!(
            format_f64_as_string(1234567.12345678, " ", 8, false),
            "1 234 567.12345678"
        );
        assert_eq!(
            format_f64_as_string(1234567.12345678, " ", 8, true),
            "1 234 567.12 345 678"
        );

        assert_eq!(
            format_f64_as_string(1234567.12345678, ",", 2, false),
            "1,234,567.12"
        );
        assert_eq!(
            format_f64_as_string(1234567.12345678, ",", 2, true),
            "1,234,567.12"
        );

        assert_eq!(
            format_f64_as_string(1234567.12345678, ",", 4, false),
            "1,234,567.1235"
        );
        assert_eq!(
            format_f64_as_string(1234567.12345678, ",", 4, true),
            "1,234,567.1,235"
        );

        assert_eq!(format_f64_as_string(0.000132, " ", 8, false), "0.00013200");
        assert_eq!(format_f64_as_string(0.000132, " ", 8, true), "0.00 013 200");

        assert_eq!(format_f64_as_string(0.0, " ", 8, false), "0.00000000");
        assert_eq!(format_f64_as_string(0.0, " ", 8, true), "0.00 000 000");

        assert_eq!(
            format_f64_as_string(1000.00799800, " ", 8, false),
            "1 000.00799800"
        );
        assert_eq!(
            format_f64_as_string(1000.00799800, " ", 8, true),
            "1 000.00 799 800"
        );

        assert_eq!(
            format_f64_as_string(1000.0, " ", 8, false),
            "1 000.00000000"
        );
        assert_eq!(
            format_f64_as_string(1000.0, " ", 8, true),
            "1 000.00 000 000"
        );

        assert_eq!(format_f64_as_string(1234567.0, " ", 0, false), "1 234 567");
        assert_eq!(format_f64_as_string(1234567.0, " ", 0, true), "1 234 567");

        assert_eq!(format_f64_as_string(1234567.0, ",", 0, false), "1,234,567");
        assert_eq!(format_f64_as_string(1234567.0, ",", 0, true), "1,234,567");

        assert_eq!(format_f64_as_string(0.0, " ", 0, false), "0");
        assert_eq!(format_f64_as_string(0.0, " ", 0, true), "0");

        assert_eq!(format_f64_as_string(0.0, ",", 0, false), "0");
        assert_eq!(format_f64_as_string(0.0, ",", 0, true), "0");
    }
}
