//! Talia: the page a transaction ends on once it is on its way (decided
//! 2026-12-30). What it says is `app::talia_sent`; how it is drawn is
//! `liana_ui`'s `panels::transactions::sent`.

use iced::Size;
use liana_ui::{
    component::{
        amount::{amounts_hidden, btc_plain, or_hidden, or_hidden_small},
        dialog, facts,
        panels::transactions::sent,
    },
    widget::Element,
};

use crate::{
    app::{
        cache::Cache,
        menu::Menu,
        talia_sent::{Link, Sent},
        view::{
            content_height, content_width, dashboard, message::Message, transaction::fee_fact,
            FiatAmountConverter,
        },
    },
    t,
};

pub fn sent_view<'a>(
    menu: &'a Menu,
    cache: &'a Cache,
    sent: &'a Sent,
    fiat_converter: Option<FiatAmountConverter>,
) -> Element<'a, Message> {
    // It is a transaction now, no draft to check digit by digit: its amounts
    // are hidden with the Vault page's eye, as on Transactions.
    let hidden = amounts_hidden();
    let fiat = sent.amount.zip(fiat_converter).map(|(amount, converter)| {
        or_hidden_small(converter.convert(amount).to_display_string(), hidden)
    });
    let title = if sent.to.is_empty() {
        t!("tx-details")
    } else {
        t!("sent-receipt")
    };
    let rows = vec![
        to_fact(&sent.to),
        Some(facts::mono(
            t!("sent-transaction-id"),
            facts::short_txid(&sent.txid.to_string()),
        )),
        fee_fact(sent.fee, None, None, hidden),
    ];
    let page = sent::Sent {
        scene: sent.scene,
        title: sent.kind.title(),
        amount: sent
            .amount
            .map(|amount| or_hidden(btc_plain(&amount), hidden)),
        fiat,
        line: sent.kind.line(),
        done: dialog::action_button(dialog::primary(
            t!("sent-done"),
            Some(Message::Menu(Menu::Home)),
        ))
        .into(),
        card: facts::card(Some(title), rows.into_iter().flatten().collect()),
        track: sent.link.as_ref().map(track).map(sent::Follow::One),
    };
    let room = Size::new(content_width(cache), content_height(cache));
    dashboard(menu, cache, None, sent::page(page, room))
}

/// The "Track it" card of a link.
pub fn track(link: &Link) -> sent::Track<'_, Message> {
    sent::Track {
        title: t!("sent-track"),
        link: link.lines(),
        code: link.code.as_ref(),
        open: Message::OpenUrl(link.url.clone()),
        copy: Message::Clipboard(link.url.clone()),
    }
}

/// Whom it paid: one address shortened, or how many payments there are.
/// Nothing for a transaction that paid nobody outside the vault.
fn to_fact<'a>(to: &[Option<String>]) -> Option<facts::Fact<'a, Message>> {
    match to {
        [] => None,
        [Some(address)] => Some(facts::mono(t!("tx-to"), facts::short_address(address))),
        [None] => Some(facts::text(t!("tx-to"), t!("tx-unrecognised-destination"))),
        many => Some(facts::text(
            t!("tx-to"),
            t!("psbt-payments", count = many.len()),
        )),
    }
}
