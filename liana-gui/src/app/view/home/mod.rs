pub mod payment_details;

use iced::{widget::column, Alignment};
pub use payment_details::payment_details_view;

use liana::{miniscript::bitcoin, transaction::PaymentKind};
use liana_ui::{
    component::{
        button::btn_see_more,
        empty::empty_state,
        ledger,
        panels::home::{self, payment, OpeningLayer, SyncProgress, WalletOrigin},
        text::new,
    },
    spacing::VSpacing,
    theme,
    widget::{Column, ColumnExt, Container, Element},
};

use crate::{
    app::{
        menu::{self, Menu},
        view::{coins, message::Message, FiatAmountConverter},
        wallet::SyncStatus,
    },
    daemon::model::Payment,
};

/// A payment the Vault page lists: a transfer to oneself, a refresh for one,
/// is not. The page's history is read until enough of these are found.
pub fn is_listed(event: &Payment) -> bool {
    event.kind != PaymentKind::SendToSelf
}

/// Talia: Home as on the iPhone (decided 2026-11-30). The balance is the
/// hero, under the vault's name; the recovery notice is the gold banner under
/// it; the history is the shared row, grouped by day. Send and Receive stay in
/// the sidebar and are not repeated under the balance.
#[allow(clippy::too_many_arguments)]
pub fn home_view<'a>(
    vault_name: String,
    balance: &'a bitcoin::Amount,
    unconfirmed_balance: &'a bitcoin::Amount,
    remaining_sequence: &Option<u32>,
    fiat_converter: Option<FiatAmountConverter>,
    expiring_coins: &[bitcoin::OutPoint],
    // Talia: the later layer the notice names (decided 2026-12-01).
    opening_layer: OpeningLayer,
    events: &'a [Payment],
    is_last_page: bool,
    processing: bool,
    sync_status: &SyncStatus,
    rescan_warning: Option<WalletOrigin>,
) -> Element<'a, Message> {
    let fiat_unconfirmed = fiat_converter.map(|c| c.convert(*unconfirmed_balance));
    // Talia: the eye beside the balance hides every amount on the page
    // (decided 2026-12-02).
    let hidden = liana_ui::component::amount::amounts_hidden();
    let sync = (!sync_status.is_synced()).then_some(match sync_status {
        SyncStatus::BlockchainSync(progress) => SyncProgress::Blockchain(*progress),
        SyncStatus::WalletFullScan => SyncProgress::FullScan,
        _ => SyncProgress::Transactions,
    });
    let hero = Column::new()
        .spacing(VSpacing::S)
        .push(home::balance_hero(
            vault_name,
            balance,
            fiat_converter.map(|c| move |a| c.convert(a)),
            sync.is_some(),
            hidden,
            Some(Message::ToggleBalances),
        ))
        .push_maybe(sync.map(home::syncing))
        .push_maybe(
            (unconfirmed_balance.to_sat() != 0 && sync_status.is_synced()).then_some({
                home::unconfirmed_balance(
                    unconfirmed_balance,
                    fiat_unconfirmed.map(|fiat| fiat.to_display_string()),
                    hidden,
                )
            }),
        );

    fn recovery_warning<'a>(
        layer: OpeningLayer,
        expiring_coins: &[bitcoin::OutPoint],
    ) -> Element<'a, Message> {
        home::recovery_warning(
            layer,
            expiring_coins.len(),
            Message::Menu(Menu::RefreshCoins(expiring_coins.to_owned())),
        )
    }

    let expire_warning = if expiring_coins.is_empty() {
        remaining_sequence.map(|sequence| {
            home::recovery_hint(
                opening_layer,
                coins::expire_message_units(sequence).join(", "),
            )
        })
    } else {
        Some(recovery_warning(opening_layer, expiring_coins))
    };

    let rescan_warn = rescan_warning.map(|origin| {
        home::rescan_warning(
            origin,
            Message::Menu(Menu::SettingsPreSelected(menu::SettingsOption::Node)),
            Message::HideRescanWarning,
        )
    });

    let payments: Vec<&Payment> = events.iter().filter(|event| is_listed(event)).collect();
    let history: Element<'a, Message> = if payments.is_empty() {
        empty_state(crate::t!("home-no-transactions")).into()
    } else {
        ledger::grouped(
            ledger::group_by_day(payments, |event| event.time),
            |event| {
                payment::list_entry(
                    &event.label(),
                    event.time,
                    event.kind,
                    false,
                    false,
                    event.amount,
                    // Talia: what it was worth that day (decided 2026-11-30).
                    crate::app::view::fiat::value_at(
                        fiat_converter.as_ref(),
                        event.time,
                        event.amount,
                    ),
                    hidden,
                    Some(Message::SelectPayment(event.outpoint)),
                )
            },
        )
    };

    let see_more =
        (!is_last_page && !events.is_empty()).then(|| btn_see_more(processing, Message::Next));

    let payment_list = column![
        new::d4(crate::t!("menu-transactions")).style(theme::text::secondary),
        history,
        see_more
    ]
    .spacing(VSpacing::M);

    let page = column![hero, rescan_warn, expire_warning, payment_list].spacing(VSpacing::XXL);
    Container::new(page)
        .center_x(iced::Length::Fill)
        .align_y(Alignment::Start)
        .into()
}
