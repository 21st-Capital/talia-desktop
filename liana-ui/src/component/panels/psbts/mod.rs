use bitcoin::Amount;
use iced::{
    widget::{row, Space},
    Alignment,
};
use liana::{label::Label, spend::SpendStatus};
use liana_i18n::t;

use crate::{
    component::{
        checkbox::{self, TogglerSize},
        ledger,
        panels::home::payment::{FiatPrice, FiatSource},
        status::{Status, Tone},
        text::new,
    },
    spacing::HSpacing,
    widget::{Element, SpaceExt},
};

#[derive(Debug, Clone, Copy)]
pub struct PsbtSigs {
    pub count: usize,
    pub threshold: usize,
}

pub fn hide_confirmed_row<'a, M: Clone + 'static>(hidden: bool, toggle: M) -> Element<'a, M> {
    let label = new::b4_medium(t!("psbts-hide-confirmed"));
    let toggler = checkbox::toggler_button(hidden, TogglerSize::Large, move |_| toggle.clone());

    row![label, toggler, Space::fill_width()]
        .spacing(HSpacing::M)
        .align_y(Alignment::Center)
        .into()
}

/// Talia: where a draft stands, as a line of coloured text instead of a pill
/// (decided 2026-11-30). `None` when the state is not known.
pub fn status_text(status: SpendStatus) -> Option<Status> {
    match status {
        SpendStatus::Unsigned => None,
        SpendStatus::Timelocked => Some(Status::quiet(t!("pill-timelocked"))),
        SpendStatus::Broadcastable => Some(Status::new(t!("pill-signed"), Tone::Positive)),
        SpendStatus::Broadcast => Some(Status::quiet(t!("ledger-waiting"))),
        SpendStatus::Confirmed => Some(Status::new(t!("pill-confirmed"), Tone::Positive)),
        SpendStatus::Deprecated => Some(Status::quiet(t!("pill-deprecated"))),
        SpendStatus::Unknown => None,
    }
}

/// The headline of a draft's row: "Draft" until it is sent, then "Sent".
pub fn entry_title(status: SpendStatus, is_send_to_self: bool) -> String {
    if is_send_to_self {
        return t!("common-self-transfer");
    }
    match status {
        SpendStatus::Broadcast | SpendStatus::Confirmed => t!("ledger-sent"),
        _ => t!("ledger-draft"),
    }
}

/// A draft's row: the shared history row (component::ledger) with the
/// draft's own state under the headline: the signatures it has, where it
/// stands, the later layer it spends through if it does (`layer`: "Rescue"
/// or "Later layer", the caller's word) and whether it is a batch (decided
/// 2026-11-30).
#[allow(clippy::too_many_arguments)]
pub fn list_entry<'a, M: Clone + 'static>(
    label: &Label,
    is_send_to_self: bool,
    is_batch: bool,
    layer: Option<String>,
    status: SpendStatus,
    sigs: PsbtSigs,
    amount: Amount,
    fiat_price: Option<FiatPrice>,
    msg: Option<M>,
) -> Element<'a, M> {
    let PsbtSigs { count, threshold } = sigs;
    let signed = count >= threshold;
    let sigs = Status::new(
        t!(
            "psbts-signatures-collected",
            count = count.min(threshold),
            threshold = threshold
        ),
        if signed {
            Tone::Positive
        } else {
            Tone::Caution
        },
    );
    let direction = if is_send_to_self {
        ledger::Direction::Refresh
    } else {
        ledger::Direction::Out
    };
    let fiat = fiat_price.map(|fp| {
        fp.amount
            .to_display_string_approx(fp.source == FiatSource::Timestamp)
    });
    let mut entry = ledger::Entry::new(direction)
        .title(entry_title(status, is_send_to_self))
        .note(ledger::note(label))
        .amount(amount)
        .fiat(fiat);
    // A sent draft no longer waits for signatures: its state alone is enough.
    if !matches!(status, SpendStatus::Broadcast | SpendStatus::Confirmed) {
        entry = entry.status(sigs);
    }
    if let Some(status) = status_text(status) {
        entry = entry.status(status);
    }
    let entry = entry
        .tag(layer.is_some(), layer.unwrap_or_default())
        .tag(is_batch, t!("pill-batch"));
    // Talia: a draft is a card, as the address book's rows (decided
    // 2026-11-30).
    ledger::card_row(entry, msg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_draft_row_keeps_its_own_state_text() {
        liana_i18n::set_locale(liana_i18n::SupportedLocale::En);
        assert_eq!(entry_title(SpendStatus::Unsigned, false), "Draft");
        assert_eq!(entry_title(SpendStatus::Broadcastable, false), "Draft");
        assert_eq!(entry_title(SpendStatus::Broadcast, false), "Sent");
        assert_eq!(entry_title(SpendStatus::Confirmed, false), "Sent");
        assert_eq!(entry_title(SpendStatus::Unsigned, true), "To this vault");

        // The signature count already says an unsigned draft is unsigned.
        assert_eq!(status_text(SpendStatus::Unsigned), None);
        assert_eq!(
            status_text(SpendStatus::Broadcastable),
            Some(Status::new("Ready to send", Tone::Positive))
        );
        assert_eq!(
            status_text(SpendStatus::Broadcast),
            Some(Status::quiet("Waiting for confirmation"))
        );
        assert_eq!(
            status_text(SpendStatus::Confirmed),
            Some(Status::new("Confirmed", Tone::Positive))
        );
    }
}
