use iced::{
    widget::{column, row},
    Alignment, Length,
};

use liana_ui::{
    component::{
        button::{btn_import, btn_new},
        empty::empty_state,
        panels::{
            psbts::{self, PsbtSigs},
            READING_WIDTH,
        },
        text::new,
    },
    spacing::{HSpacing, VSpacing},
    widget::{Column, Container, Element},
};

use crate::{
    app::{menu::Menu, view::Message},
    daemon::model::{SpendStatus, SpendTx},
};

/// `layer_word` names the later layer a draft spends through, if it does:
/// "Rescue" for the Rescue Key's, "Later layer" for any other
/// (`talia_rescue::layer_word`).
pub fn psbts_view<'a>(
    spend_txs: &'a [SpendTx],
    hide_confirmed: bool,
    layer_word: &dyn Fn(&SpendTx) -> Option<String>,
) -> Element<'a, Message> {
    let title = Container::new(new::d2(Menu::PSBTs.title())).width(Length::Fill);
    let import = btn_import(Some(Message::ImportPsbt));
    let new_tx = btn_new(Some(Message::Menu(Menu::CreateSpendTx)));
    let header = row![title, import, new_tx]
        .align_y(Alignment::Center)
        .spacing(HSpacing::M);

    let has_confirmed = spend_txs
        .iter()
        .any(|tx| tx.status == SpendStatus::Confirmed);
    let filter = has_confirmed
        .then(|| psbts::hide_confirmed_row(hide_confirmed, Message::ToggleHideConfirmedPsbts));

    // Talia: the shared history row with the draft's own state; an empty
    // page says so (decided 2026-11-30).
    let shown: Vec<(usize, &SpendTx)> = spend_txs
        .iter()
        .enumerate()
        .filter(|(_, tx)| !(hide_confirmed && tx.status == SpendStatus::Confirmed))
        .collect();
    let list: Element<'_, Message> = if shown.is_empty() {
        empty_state(crate::t!("psbts-empty")).into()
    } else {
        shown
            .into_iter()
            .fold(Column::new().spacing(VSpacing::XS), |col, (i, tx)| {
                col.push(psbt_list_entry(i, tx, layer_word(tx)))
            })
            .into()
    };

    let page = column![header, filter, list]
        .align_x(Alignment::Center)
        .spacing(VSpacing::XL)
        .max_width(READING_WIDTH);
    Container::new(page).center_x(Length::Fill).into()
}

fn psbt_list_entry(i: usize, tx: &SpendTx, layer: Option<String>) -> Element<'_, Message> {
    let info = if tx.sigs.recovery_paths().is_empty() {
        tx.sigs.primary_path()
    } else {
        tx.sigs
            .recovery_paths()
            .last_key_value()
            .expect("not empty")
            .1
    };
    let sigs = PsbtSigs {
        count: info.sigs_count,
        threshold: info.threshold,
    };

    psbts::list_entry(
        &tx.label(),
        tx.is_send_to_self(),
        tx.is_batch(),
        layer,
        tx.status,
        sigs,
        tx.moved_amount(),
        None,
        Some(Message::Select(i)),
    )
}
