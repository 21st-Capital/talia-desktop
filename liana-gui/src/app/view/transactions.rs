use iced::{
    widget::{column, row, Space},
    Alignment, Length,
};
use liana_ui::{
    component::{
        button::{btn_export, btn_see_more},
        empty::empty_state,
        ledger,
        panels::home::payment,
        text::new,
    },
    spacing::{HSpacing, VSpacing},
    widget::{Container, Element, SpaceExt},
};

use crate::{
    app::{menu::Menu, talia_statement, view::message::Message},
    daemon::model::HistoryTransaction,
};

pub fn transactions_view(
    txs: &[HistoryTransaction],
    is_last_page: bool,
    processing: bool,
    fiat_converter: Option<crate::app::view::FiatAmountConverter>,
) -> Element<'_, Message> {
    // Talia: Export opens the account statement, as on the iPhone (decided
    // 2026-12-01).
    let export = btn_export(Some(Message::TaliaStatement(talia_statement::Action::Open)));
    let header = row![
        new::d2(Menu::Transactions.title()),
        Space::fill_width(),
        export
    ]
    .align_y(Alignment::Center)
    .spacing(HSpacing::M);

    // Talia: the shared history row, grouped by day; an empty page says so
    // (decided 2026-11-30).
    let list: Element<'_, Message> = if txs.is_empty() {
        empty_state(crate::t!("transactions-empty")).into()
    } else {
        ledger::grouped(
            ledger::group_by_day(txs.iter().enumerate(), |(_, tx)| tx.datetime()),
            |(i, tx)| tx_list_entry(i, tx, fiat_converter.as_ref()),
        )
    };

    let see_more =
        (!is_last_page && !txs.is_empty()).then(|| btn_see_more(processing, Message::Next));

    let page = column![header, list, see_more]
        .align_x(Alignment::Center)
        .spacing(VSpacing::XL);
    Container::new(page).center_x(Length::Fill).into()
}

fn tx_list_entry<'a>(
    i: usize,
    tx: &'a HistoryTransaction,
    fiat_converter: Option<&crate::app::view::FiatAmountConverter>,
) -> Element<'a, Message> {
    payment::list_entry(
        &tx.label(),
        tx.datetime(),
        tx.wallet_tx.kind().payment_kind(),
        tx.is_batch(),
        tx.is_payjoin(),
        tx.wallet_tx.amount(),
        // Talia: what it was worth that day (decided 2026-11-30).
        crate::app::view::fiat::value_at(fiat_converter, tx.datetime(), tx.wallet_tx.amount()),
        // Talia: hidden with the Vault page's eye (decided 2026-12-02).
        liana_ui::component::amount::amounts_hidden(),
        Some(Message::Select(i)),
    )
}
