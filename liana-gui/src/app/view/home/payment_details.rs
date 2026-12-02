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
            transaction::{fee_fact, note_fact},
            FiatAmountConverter,
        },
    },
    daemon::model::{HistoryTransaction, Payment},
    t,
};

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
        Some(PaymentKind::SendToSelf) => t!("common-self-transfer"),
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
        fiat_converter
            .map(|converter| or_hidden_small(converter.convert(amount).to_display_string(), hidden)),
        vec![status],
    );

    let rate = tx.feerate().map(|rate| t!("tx-fee-rate", rate = rate));
    let (note_row, note_field) = note_fact(&outpoint, &label, labels_editing.get(&outpoint));
    let rows: Vec<facts::Fact<'a, Message>> = vec![
        payment.and_then(|payment| payment.address).map(|address| {
            facts::mono(t!("tx-to"), facts::short_address(&address))
                .copy(Message::Clipboard(address))
        }),
        fee_fact(tx.wallet_tx.fee(), rate, fiat_converter, hidden),
        tx.datetime()
            .map(|time| facts::text(t!("tx-date"), format_datetime(time))),
        Some(facts::mono(t!("tx-id"), facts::short_txid(&txid)).copy(Message::Clipboard(txid))),
        Some(note_row),
    ]
    .into_iter()
    .flatten()
    .collect();
    let details = facts::card_with_footer(Some(t!("tx-details")), rows, note_field);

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
