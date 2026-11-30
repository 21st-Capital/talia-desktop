use iced::{
    widget::{column, row, Space},
    Alignment, Length,
};
use liana_ui::{
    component::{
        button::{btn_export, btn_see_more},
        empty::empty_state,
        ledger,
        panels::{home::payment, READING_WIDTH},
        text::new,
    },
    spacing::{HSpacing, VSpacing},
    widget::{Container, Element, SpaceExt},
};

use crate::{
    app::{menu::Menu, view::message::Message},
    daemon::model::HistoryTransaction,
    export::ImportExportMessage,
};

pub fn transactions_view(
    txs: &[HistoryTransaction],
    is_last_page: bool,
    processing: bool,
) -> Element<'_, Message> {
    let export = btn_export(Some(ImportExportMessage::Open.into()));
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
            |(i, tx)| tx_list_entry(i, tx),
        )
        .into()
    };

    let see_more =
        (!is_last_page && !txs.is_empty()).then(|| btn_see_more(processing, Message::Next));

    let page = column![header, list, see_more]
        .align_x(Alignment::Center)
        .spacing(VSpacing::XL)
        .max_width(READING_WIDTH);
    Container::new(page).center_x(Length::Fill).into()
}

fn tx_list_entry(i: usize, tx: &HistoryTransaction) -> Element<'_, Message> {
    payment::list_entry(
        &tx.label(),
        tx.datetime(),
        tx.wallet_tx.kind().payment_kind(),
        tx.is_batch(),
        tx.is_payjoin(),
        tx.wallet_tx.amount(),
        None,
        Some(Message::Select(i)),
    )
}
