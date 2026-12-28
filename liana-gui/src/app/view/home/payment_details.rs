use std::collections::HashMap;

use iced::{widget::column, Length};

use liana::{miniscript::bitcoin, transaction::PaymentKind};
use liana_ui::{
    component::{
        amount::{btc_plain, or_hidden, or_hidden_small},
        dialog, facts, form, ledger,
        panels::transactions,
        status::{Status, Tone},
        text::format_datetime,
    },
    spacing::VSpacing,
    widget::{Container, Element},
};

use crate::{
    app::{
        cache::Cache,
        error::Error,
        menu::Menu,
        view::{
            dashboard,
            message::Message,
            transaction::{explorer_link, fee_fact, note_fact},
            FiatAmountConverter,
        },
    },
    daemon::model::{HistoryTransaction, Payment},
    t,
};

/// The "To" row of one payment. Talia: a payment received, or one to the
/// vault itself, names the vault and never its address, which is used now
/// (decided 2026-12-07); a payment sent shows the address it paid.
fn to_fact<'a>(payment: Payment) -> Option<facts::Fact<'a, Message>> {
    match payment.kind {
        PaymentKind::Incoming | PaymentKind::SendToSelf => {
            Some(facts::text(t!("tx-to"), t!("tx-this-vault")))
        }
        PaymentKind::Outgoing => shown_address(&payment).map(|address| {
            facts::mono(t!("tx-to"), facts::short_address(address))
                .copy(Message::Clipboard(address.to_string()))
        }),
    }
}

/// The address the "To" row shows and copies: only the one a payment sent
/// paid, never one of the vault's own.
fn shown_address(payment: &Payment) -> Option<&str> {
    match payment.kind {
        PaymentKind::Outgoing => payment.address.as_deref(),
        PaymentKind::Incoming | PaymentKind::SendToSelf => None,
    }
}

/// One payment of a transaction, opened from Home. Talia: the iPhone app's
/// layout (decided 2026-11-30): the amount is the hero with what it is and
/// its note over it and where it stands under it, the facts sit in a
/// "Details" card, and one neutral button leads to the whole transaction.
pub fn payment_details_view<'a>(
    cache: &'a Cache,
    tx: &'a HistoryTransaction,
    output_index: usize,
    labels_editing: &'a HashMap<String, form::Value<String>>,
    warning: Option<&'a Error>,
    fiat_converter: Option<FiatAmountConverter>,
) -> Element<'a, Message> {
    let txid = tx.txid.to_string();
    let outpoint = bitcoin::OutPoint::new(tx.txid, output_index as u32).to_string();

    let payment = Payment::from_tx_output(tx, output_index);
    let label = payment
        .as_ref()
        .map(|payment| payment.label())
        .unwrap_or_default();
    let kind = match payment.as_ref().map(|payment| payment.kind) {
        Some(PaymentKind::Incoming) => t!("ledger-received"),
        Some(PaymentKind::SendToSelf) => t!("ledger-refresh"),
        Some(PaymentKind::Outgoing) | None => t!("ledger-sent"),
    };
    let status = if tx.time.is_some() {
        Status::new(t!("pill-confirmed"), Tone::Positive)
    } else {
        Status::quiet(t!("ledger-waiting"))
    };
    let amount = tx.tx.output[output_index].value;
    // Talia: hidden with the Vault page's eye (decided 2026-12-02).
    let hidden = liana_ui::component::amount::amounts_hidden();
    let hero = transactions::hero(
        Some(transactions::hero_kicker(
            kind,
            ledger::note(&label).as_deref(),
        )),
        or_hidden(btc_plain(&amount), hidden),
        fiat_converter.map(|converter| {
            or_hidden_small(converter.convert(amount).to_display_string(), hidden)
        }),
        vec![status],
    );

    let rate = tx.feerate().map(|rate| t!("tx-fee-rate", rate = rate));
    let (note_row, note_field) = note_fact(&outpoint, &label, labels_editing.get(&outpoint));
    let rows: Vec<facts::Fact<'a, Message>> = vec![
        payment.and_then(to_fact),
        fee_fact(tx.wallet_tx.fee(), rate, fiat_converter, hidden),
        tx.datetime()
            .map(|time| facts::text(t!("tx-date"), format_datetime(time))),
        Some(facts::mono(t!("tx-id"), facts::short_txid(&txid)).copy(Message::Clipboard(txid))),
        Some(note_row),
    ]
    .into_iter()
    .flatten()
    .collect();
    let details = facts::card_with(
        Some(t!("tx-details")),
        explorer_link(cache.network, &tx.txid),
        None,
        rows,
        note_field,
    );

    let see_details = dialog::action_button(dialog::neutral(
        t!("btn-see-more-details"),
        Some(Message::Menu(Menu::TransactionPreSelected(tx.txid))),
    ));
    let content = Container::new(column![hero, details, see_details].spacing(VSpacing::XL));

    dashboard(
        &Menu::Home,
        cache,
        warning,
        Container::new(content).center_x(Length::Fill),
    )
}

#[cfg(test)]
mod tests {
    use liana::{
        label::Label,
        miniscript::bitcoin::{Amount, OutPoint},
    };

    use super::*;

    fn payment(kind: PaymentKind) -> Payment {
        Payment {
            label: None,
            address: Some("tb1qexampleaddress".to_string()),
            default_label: Label::None,
            amount: Amount::from_sat(1_000),
            outpoint: OutPoint::null(),
            time: None,
            kind,
        }
    }

    #[test]
    fn only_a_payment_sent_shows_its_address() {
        assert_eq!(
            shown_address(&payment(PaymentKind::Outgoing)),
            Some("tb1qexampleaddress")
        );
        assert_eq!(shown_address(&payment(PaymentKind::Incoming)), None);
        assert_eq!(shown_address(&payment(PaymentKind::SendToSelf)), None);
    }
}
