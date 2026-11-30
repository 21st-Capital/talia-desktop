use std::collections::HashMap;

use bitcoin::{bip32::Fingerprint, Amount};
use iced::{
    widget::{column, row, Space},
    Alignment, Length,
};
use liana::{
    descriptors::{PathInfo, PathSpendInfo},
    label::Label,
    spend::SpendStatus,
};
use liana_i18n::t;

use crate::{
    component::{
        address::address as address_view,
        amount::amount,
        button, card,
        checkbox::{self, TogglerSize},
        ledger,
        panels::{
            self,
            home::payment::{FiatPrice, FiatSource},
        },
        pill::{self, PillWidth},
        scrollable,
        status::{Status, Tone},
        text::new,
    },
    spacing::{HSpacing, VSpacing},
    theme,
    widget::{Column, Container, Element, Fit, Row, SpaceExt},
};

#[derive(Debug, Clone, Copy)]
pub struct PsbtSigs {
    pub count: usize,
    pub threshold: usize,
}

pub fn status_pill<'a, M: 'a>(status: SpendStatus) -> Option<Container<'a, M>> {
    match status {
        SpendStatus::Unsigned => Some(pill::unsigned().width(PillWidth::M)),
        SpendStatus::Timelocked => Some(pill::timelocked().width(PillWidth::SM)),
        SpendStatus::Broadcastable => Some(pill::signed().width(PillWidth::M)),
        SpendStatus::Broadcast => Some(pill::unconfirmed().width(PillWidth::SM)),
        SpendStatus::Confirmed => Some(pill::confirmed().width(PillWidth::SM)),
        SpendStatus::Deprecated => Some(pill::deprecated().width(PillWidth::SM)),
        SpendStatus::Unknown => None,
    }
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
/// stands, and whether it is a recovery or a batch (decided 2026-11-30).
#[allow(clippy::too_many_arguments)]
pub fn list_entry<'a, M: Clone + 'static>(
    label: &Label,
    is_send_to_self: bool,
    is_batch: bool,
    is_recovery: bool,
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
        .tag(is_recovery, t!("common-recovery"))
        .tag(is_batch, t!("pill-batch"));
    ledger::row(entry, msg)
}

pub fn collapsible_section<'a, M: Clone + 'static>(
    title: String,
    rows: Vec<Element<'a, M>>,
) -> Element<'a, M> {
    let rows = Column::with_children(rows)
        .spacing(VSpacing::S)
        .padding(card::CardPadding::Soft);

    let header = row![new::h3_semi(title)]
        .height(panels::ListEntryHeight::Standard)
        .align_y(Alignment::Center)
        .width(Length::Fill);
    card::foldable::FoldableCard::new(None, header, Some(rows.into()))
        .padding(panels::FOLDABLE_ENTRY_PADDING)
        .into()
}

pub enum Signatures<'a> {
    Ready(&'a PathSpendInfo),
    Missing(&'a PathInfo, &'a PathSpendInfo),
}

#[allow(clippy::too_many_arguments)]
pub fn signatures_card<'a, M: Clone + 'static>(
    signatures: Signatures<'a>,
    key_aliases: &'a HashMap<Fingerprint, String>,
    saved: bool,
    export: Option<M>,
    import: Option<M>,
    sign: Option<M>,
    broadcast: Option<M>,
) -> Element<'a, M> {
    let pills = |fingerprints: Vec<Fingerprint>| {
        fingerprints
            .into_iter()
            .fold(Row::new().spacing(HSpacing::S), |row, fg| {
                row.push(pill::fingerprint(
                    fg.to_string(),
                    key_aliases.get(&fg).map(String::as_str),
                ))
            })
    };
    let caption = |text: String| new::caption(text).style(theme::text::secondary);

    let sigs = match signatures {
        Signatures::Ready(sigs) | Signatures::Missing(_, sigs) => sigs,
    };
    let mut signed: Vec<Fingerprint> = sigs.signed_pubkeys.keys().copied().collect();
    signed.sort();
    let required = match signatures {
        Signatures::Ready(_) => row![caption(t!("psbt-fully-signed-by")), pills(signed)],
        Signatures::Missing(path, sigs) => {
            let mut unsigned: Vec<Fingerprint> = path
                .thresh_origins()
                .1
                .into_keys()
                .filter(|fg| !sigs.signed_pubkeys.contains_key(fg))
                .collect();
            unsigned.sort();
            let missing = sigs.threshold.saturating_sub(sigs.sigs_count);
            let already_signed = (!signed.is_empty()).then(|| {
                row![caption(t!("psbt-already-signed-by")), pills(signed)]
                    .spacing(HSpacing::S)
                    .align_y(Alignment::Center)
            });
            row![
                caption(t!("psbt-requires-signatures", count = missing)),
                pills(unsigned),
                already_signed
            ]
        }
    }
    .spacing(HSpacing::S)
    .align_y(Alignment::Center);

    let count = t!(
        "psbt-signatures-count",
        count = sigs.sigs_count.min(sigs.threshold),
        threshold = sigs.threshold
    );
    let header = row![
        new::b2_medium(t!("psbt-signatures")).style(theme::text::primary),
        new::b2(count).style(theme::text::secondary),
        Space::fill_width(),
        button::btn_export_psbt(saved, export),
        button::btn_import(import),
        sign.map(|msg| button::btn_sign(Some(msg))),
        broadcast.map(|msg| button::btn_broadcast(Some(msg))),
    ]
    .spacing(HSpacing::S)
    .align_y(Alignment::Center);

    let content = column![header, scrollable::horizontal_thin(required)].spacing(VSpacing::S);
    Container::new(content)
        .padding(card::CardPadding::Soft)
        .style(theme::card::button_simple)
        .into()
}

fn address_row<'a, M: Clone + 'static>(address: String, copy: M) -> Row<'a, M> {
    let title = new::b5_bold(t!("common-address-label")).style(theme::text::secondary);
    let copy = button::btn_copy(Some(copy));
    row![title, Fit::new(address_view(address)), copy]
        .align_y(Alignment::Center)
        .width(Length::Fill)
        .spacing(HSpacing::S)
}

fn address_label_row<'a, M: 'a>(label: &'a str) -> Row<'a, M> {
    let title = new::b5_bold(t!("coins-address-label")).style(theme::text::secondary);
    row![
        title,
        new::small_caption(label).style(theme::text::secondary)
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill)
    .spacing(HSpacing::S)
}

pub fn change_row<'a, M: Clone + 'static>(
    label: Element<'a, M>,
    value: Amount,
    address: String,
    copy: M,
) -> Element<'a, M> {
    let header = row![Container::new(label).width(Length::Fill), amount(&value)]
        .spacing(HSpacing::S)
        .align_y(Alignment::Center);

    column![header, address_row(address, copy)]
        .width(Length::Fill)
        .spacing(VSpacing::XS)
        .into()
}

#[allow(clippy::too_many_arguments)]
pub fn input_row<'a, M: Clone + 'static>(
    label: Element<'a, M>,
    value: Option<Amount>,
    outpoint: String,
    copy_outpoint: M,
    address: Option<String>,
    address_label: Option<&'a str>,
    copy_address: Option<M>,
) -> Element<'a, M> {
    let header = row![
        Container::new(label).width(Length::Fill),
        value.map(|value| amount(&value))
    ]
    .spacing(HSpacing::S)
    .align_y(Alignment::Center);

    let title = new::b5_bold(t!("coins-outpoint")).style(theme::text::secondary);
    let outpoint = row![
        title,
        new::mono_small(outpoint).style(theme::text::secondary),
        button::btn_copy(Some(copy_outpoint))
    ]
    .align_y(Alignment::Center)
    .spacing(HSpacing::S);

    let address = address
        .zip(copy_address)
        .map(|(address, copy)| address_row(address, copy));
    let details = column![outpoint, address, address_label.map(address_label_row)];

    column![header, details]
        .width(Length::Fill)
        .spacing(VSpacing::XS)
        .into()
}

pub fn payment_row<'a, M: Clone + 'static>(
    label: Element<'a, M>,
    value: Amount,
    address: Option<String>,
    address_label: Option<&'a str>,
    copy_address: Option<M>,
) -> Element<'a, M> {
    let header = row![Container::new(label).width(Length::Fill), amount(&value)]
        .spacing(HSpacing::S)
        .align_y(Alignment::Center);

    let address = address.zip(copy_address).map(|(address, copy)| {
        column![
            address_row(address, copy),
            address_label.map(address_label_row)
        ]
    });

    column![header, address]
        .width(Length::Fill)
        .spacing(VSpacing::XS)
        .into()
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
        assert_eq!(entry_title(SpendStatus::Unsigned, true), "Self-transfer");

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
