use serde::{Deserialize, Serialize};

use crate::services::fiat::{Currency, PriceSource};
use crate::utils::serde::{deser_fromstr, serialize_display};

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct PriceSetting {
    #[serde(
        deserialize_with = "deser_fromstr",
        serialize_with = "serialize_display"
    )]
    pub source: PriceSource,
    #[serde(
        deserialize_with = "deser_fromstr",
        serialize_with = "serialize_display"
    )]
    pub currency: Currency,
    pub is_enabled: bool,
    /// Talia: the client set this himself in Settings > General (decided
    /// 2026-11-30). A setting he never touched follows the app's default.
    #[serde(default)]
    pub chosen: bool,
}

impl PriceSetting {
    /// Talia: amounts in money first, in US dollars, as on the iPhone
    /// (decided 2026-11-30): Send opens in the currency, BTC a click away.
    pub fn talia_default() -> Self {
        Self {
            is_enabled: true,
            ..Self::default()
        }
    }

    /// Talia: the setting a vault works with (decided 2026-11-30). A vault
    /// with none saved takes the default, and so does the "off" earlier
    /// versions saved by themselves the first time General was opened
    /// (Liana's default, the default source and currency, never chosen).
    /// Whatever the client chose stays as he chose it, "off" included.
    pub fn in_use(saved: Option<Self>) -> Self {
        match saved {
            Some(saved) if saved.chosen || saved.is_enabled => saved,
            Some(saved)
                if saved.source != PriceSource::default()
                    || saved.currency != Currency::default() =>
            {
                saved
            }
            _ => Self::talia_default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh vault shows amounts in US dollars; an "off" the client chose
    /// stays off, and so does one he left on another currency or source.
    #[test]
    fn money_is_on_unless_the_client_switched_it_off() {
        assert_eq!(PriceSetting::in_use(None), PriceSetting::talia_default());
        assert!(PriceSetting::in_use(None).is_enabled);
        assert_eq!(PriceSetting::in_use(None).currency, Currency::USD);

        // Saved by itself on the first visit to General.
        let unseen = PriceSetting::default();
        assert!(PriceSetting::in_use(Some(unseen)).is_enabled);

        let switched_off = PriceSetting {
            chosen: true,
            ..PriceSetting::default()
        };
        assert_eq!(
            PriceSetting::in_use(Some(switched_off.clone())),
            switched_off
        );

        let left_on_euros = PriceSetting {
            currency: Currency::EUR,
            ..PriceSetting::default()
        };
        assert!(!PriceSetting::in_use(Some(left_on_euros)).is_enabled);

        let francs = PriceSetting {
            currency: Currency::CHF,
            is_enabled: true,
            ..PriceSetting::default()
        };
        assert_eq!(PriceSetting::in_use(Some(francs.clone())), francs);
    }

    /// A settings file written before the mark reads as never chosen.
    #[test]
    fn a_setting_saved_before_the_mark_reads() {
        let saved: PriceSetting = serde_json::from_str(
            r#"{"source":"mempool.space","currency":"USD","is_enabled":false}"#,
        )
        .unwrap();
        assert!(!saved.chosen);
        assert!(PriceSetting::in_use(Some(saved)).is_enabled);
    }
}
