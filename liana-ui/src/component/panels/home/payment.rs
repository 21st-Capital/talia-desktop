use iced::Alignment;
use liana::{label::Label, transaction::PaymentKind};
use liana_i18n::t;

use crate::{
    component::{amount::FiatAmount, ledger, tooltip::tooltip_with_style},
    icon,
    theme::{self, amount},
    widget::{Container, Element},
};

const ICON_SIZE: u32 = 16;

pub fn kind_icon<'a, M: 'a>(kind: PaymentKind) -> Element<'a, M> {
    match kind {
        PaymentKind::Outgoing => minus(),
        PaymentKind::Incoming => plus(),
        PaymentKind::SendToSelf => refresh(),
    }
}

fn plus<'a, M: 'a>() -> Element<'a, M> {
    Container::new(icon::plus_icon().style(amount::receive).size(ICON_SIZE))
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .into()
}

fn minus<'a, M: 'a>() -> Element<'a, M> {
    Container::new(icon::minus_icon().style(amount::spend).size(ICON_SIZE))
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .into()
}

fn refresh<'a, M: 'a>() -> Element<'a, M> {
    Container::new(icon::reload_icon().style(amount::refresh).size(ICON_SIZE))
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .into()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FiatSource {
    User,
    Wizardsardine,
    Timestamp,
}

impl FiatSource {
    pub fn infotip<'a, M: 'a>(&self) -> Element<'a, M> {
        let txt = match self {
            FiatSource::User => t!("fiat-source-user"),
            FiatSource::Wizardsardine => t!("fiat-source-wizardsardine"),
            FiatSource::Timestamp => t!("fiat-source-timestamp"),
        };
        tooltip_with_style(txt, |t| theme::amount::zeroes(t, false)).into()
    }
}

#[derive(Debug, Clone, Copy)]
pub struct FiatPrice {
    pub amount: FiatAmount,
    pub source: FiatSource,
}

/// A row's value in money.
pub fn fiat_text(price: FiatPrice) -> String {
    price
        .amount
        .to_display_string_approx(price.source == FiatSource::Timestamp)
}

/// Payment or transaction list entry: the shared history row
/// (component::ledger), decided 2026-11-30. The label is the note under the
/// headline; "Batch", "Payjoin" and "Waiting for confirmation" are quiet words
/// under it instead of pills.
#[allow(clippy::too_many_arguments)]
pub fn list_entry<'a, M: 'a + Clone>(
    label: &Label,
    time: Option<chrono::DateTime<chrono::Utc>>,
    kind: PaymentKind,
    is_batch: bool,
    is_payjoin: bool,
    amount: bitcoin::Amount,
    fiat_price: Option<FiatPrice>,
    hidden: bool,
    msg: Option<M>,
) -> Element<'a, M> {
    let entry = ledger::Entry::new(kind.into());
    let entry = match kind {
        // What a refresh cost.
        PaymentKind::SendToSelf => entry.cost(amount),
        PaymentKind::Incoming | PaymentKind::Outgoing => entry.amount(amount),
    }
    .fiat(fiat_price.map(fiat_text))
    .note(ledger::note(label))
    .tag(is_batch, t!("pill-batch"))
    .tag(is_payjoin, t!("pill-payjoin"))
    .waiting(time.is_none())
    .hidden(hidden);
    ledger::row(entry, msg)
}
