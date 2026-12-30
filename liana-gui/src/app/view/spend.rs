use std::collections::HashMap;

use iced::{
    widget::{column, row, Space},
    Alignment, Length,
};

use liana::{
    descriptors::LianaPolicy,
    miniscript::bitcoin::{bip32::Fingerprint, Amount, Denomination},
};

use lianad::commands::CreateRecoveryWarning;

use liana_ui::{
    component::{
        amount::*,
        button, facts, form,
        panels::spend::{self, DustWarning},
        text::new,
    },
    icon,
    spacing::VSpacing,
    theme,
    widget::*,
};

use crate::{
    app::{
        cache::Cache,
        error::Error,
        menu::Menu,
        state::{FeeMode, Recipient},
        view::{
            dashboard,
            message::*,
            transaction::{tx_view, TxDetail},
            FiatAmountConverter,
        },
    },
    daemon::model::{remaining_sequence, Coin, SpendTx},
    t,
};

#[allow(clippy::too_many_arguments)]
pub fn spend_view<'a>(
    cache: &'a Cache,
    tx: &'a SpendTx,
    spend_warnings: &'a [CreateRecoveryWarning],
    saved: bool,
    desc_info: &'a LianaPolicy,
    key_aliases: &'a HashMap<Fingerprint, String>,
    kept: super::signers::KeptDevices<'a>,
    labels_editing: &'a HashMap<String, form::Value<String>>,
    currently_signing: bool,
    warning: Option<&'a Error>,
    fiat_converter: Option<FiatAmountConverter>,
    talia_cosign: bool,
    talia_layers: Option<crate::app::talia_layers::Card>,
    // Talia: a payment from Send built again for a later layer stays under
    // Send (decided 2026-11-29).
    from_send_on_layer: bool,
    talia_rescue: bool,
    // Talia: where the payment's draft stands (app/talia_autosave).
    autosave: Option<crate::app::talia_autosave::Status>,
) -> Element<'a, Message> {
    let warnings = spend_warnings
        .iter()
        .map(|warning| match warning {
            CreateRecoveryWarning::ToOwnAddress => t!("spend-warning-recovery-own-address"),
            // Worded by the daemon or the Connect API, so it stays as it comes.
            CreateRecoveryWarning::String(warning) => warning.clone(),
        })
        .collect();

    let detail = TxDetail::Psbt {
        tx,
        desc_info,
        key_aliases,
        saved,
        currently_signing,
        previous: true,
        warnings,
        talia_cosign,
        talia_layers,
        talia_rescue,
        autosave,
        kept,
    };
    let content = tx_view(cache, detail, labels_editing, fiat_converter, None);

    dashboard(menu_of(tx, from_send_on_layer), cache, warning, content)
}

/// Talia: the menu's entry a payment being made stands under: Rescue for one
/// through a later layer, unless Send built it again for that layer.
pub fn menu_of(tx: &SpendTx, from_send_on_layer: bool) -> &'static Menu {
    let is_recovery = !from_send_on_layer
        && tx
            .psbt
            .unsigned_tx
            .input
            .iter()
            .any(|txin| txin.sequence.is_relative_lock_time());
    if is_recovery {
        &Menu::Recovery
    } else {
        &Menu::CreateSpendTx
    }
}

/// Talia: what Send shows beyond Liana's own form (decided 2026-11-30).
pub struct SendExtras {
    /// Which of Send's two pages to draw (decided 2026-12-28).
    pub page: SendPage,
    /// The vault's name, for "From: ..." on the amount card.
    pub vault_name: Option<String>,
    /// What "Use all" would send before the fee: the coins picked, or every
    /// coin of the vault when none was picked by hand.
    pub use_all_amount: Option<Amount>,
    /// How many coins are picked, once they were picked by hand.
    pub coins_chosen: Option<usize>,
    pub coin_control_open: bool,
    /// The size of a usual payment from this vault, to price the Priority
    /// choices before the payment itself is known.
    pub typical_vsize: u64,
    /// What "Use all" holds beside the other payments, before the fee: its
    /// figure until the payment can be built (decided 2026-12-28).
    pub coins_left: Option<Amount>,
}

/// An address on the Confirm card: its first 10 and last 8 characters, so the
/// start and the end a client compares are always whole.
fn ends_of(address: &str) -> String {
    facts::shorten(address, 10, 8)
}

/// The page's content column must be at least this wide for the Confirm
/// card to sit beside the form; under it the card follows the form, so
/// neither is squeezed (decided 2026-11-30). The number is the two columns'
/// own needs: the form's address field with a whole address and "Replace"
/// (`FORM_MIN_WIDTH`), the Confirm card with its longest line on one line
/// (German "Netzwerkgebühr" and its figure: `CONFIRM_MIN_WIDTH`), and the
/// gap. At a window of 1000 that is one column with the menu shown (a
/// column of 701) and two with it hidden (855).
const TWO_COLUMNS_FROM: f32 = FORM_MIN_WIDTH + COLUMN_GAP + CONFIRM_MIN_WIDTH;
const FORM_MIN_WIDTH: f32 = 450.0;
/// The Confirm column is two parts of five, and never under this.
const CONFIRM_MIN_WIDTH: f32 = 330.0;
const COLUMN_GAP: f32 = 40.0;

/// What a payment costs at `rate`: the built payment's own size when there
/// is one (its fee over its rate), a usual payment's size before that.
pub fn fee_at_rate(rate: u64, drafted: Option<(Amount, u64)>, typical_vsize: u64) -> Amount {
    let vsize = match drafted {
        Some((fee, at_rate)) if at_rate > 0 => {
            if at_rate == rate {
                return fee;
            }
            fee.to_sat().div_ceil(at_rate)
        }
        _ => typical_vsize,
    };
    Amount::from_sat(vsize.saturating_mul(rate))
}

/// A fee as the Priority card prices it: in money when the price is known,
/// in sats otherwise.
fn price(fee: Amount, fiat_converter: Option<&FiatAmountConverter>) -> String {
    match fiat_converter {
        Some(conv) => {
            let fiat = conv.convert(fee);
            format!("{} {}", fiat.to_formatted_string(), fiat.currency())
        }
        None => t!("spend-fee-sats", sats = fee.to_sat()),
    }
}

#[allow(clippy::too_many_arguments)]
pub fn create_spend_tx<'a>(
    cache: &'a Cache,
    fiat_converter: Option<&FiatAmountConverter>,
    recipients: &'a [Recipient],
    send_max_to_recipient: Option<usize>,
    duplicate: bool,
    timelock: u16,
    recovery_timelock: Option<u16>,
    coins: &[(Coin, bool)],
    coins_labels: &'a HashMap<String, String>,
    tx_label: Option<&form::Value<String>>,
    amount_left: Option<&Amount>,
    feerate: &'a form::Value<String>,
    fee_mode: FeeMode,
    fee_amount: Option<&Amount>,
    error: Option<&'a Error>,
    is_first_step: bool,
    max_under_dust: bool,
    extras: SendExtras,
) -> Element<'a, Message> {
    let is_self_send = recipients.is_empty();
    let is_recovery = recovery_timelock.is_some();

    // The page says what it is only when it is not plain Send.
    let page_title = if is_recovery {
        Some(Menu::Recovery.title())
    } else if is_self_send {
        Some(t!("common-self-transfer"))
    } else {
        None
    }
    .map(|title| new::d3(title).style(theme::text::hero));
    let subtitle = is_self_send
        .then_some(new::caption(t!("spend-self-transfer-info")).style(theme::text::secondary));

    // Talia: with several payments the field names the whole batch, so it
    // has a title and an example in it (decided 2026-11-30). It is not a
    // note: it is the name the transaction is listed under.
    let tx_label_input = tx_label.map(|tx_label| -> Element<'a, Message> {
        let placeholder = if is_self_send {
            t!("spend-tx-description")
        } else {
            t!("spend-batch-label-placeholder")
        };
        let field = form::Form::new(placeholder, tx_label, |s| {
            Message::CreateSpend(CreateSpendMessage::TxLabelEdited(s))
        })
        .warning(t!("label-invalid-length"));
        if is_self_send {
            field.into()
        } else {
            column![
                new::d4(t!("spend-batch-label-title")).style(theme::text::hero),
                field,
            ]
            .spacing(12)
            .into()
        }
    });

    // Talia: coins picked by hand say so beside the vault's name and on the
    // folded Coin Control, as on the iPhone (decided 2026-12-28).
    let coins_chosen = extras
        .coins_chosen
        .filter(|_| !is_self_send && !is_recovery)
        .map(|count| t!("spend-coins-chosen", count = count));
    let from = match (&extras.vault_name, &coins_chosen) {
        (Some(name), Some(chosen)) => Some(format!("{name} · {chosen}")),
        (name, chosen) => name.clone().or_else(|| chosen.clone()),
    };

    let recipient_views = recipients.iter().enumerate().map(|(i, recipient)| {
        let title = if recipients.len() > 1 {
            t!("spend-payment-n", n = i + 1)
        } else {
            t!("spend-send-to")
        };
        recipient
            .view(
                i,
                send_max_to_recipient == Some(i),
                fiat_converter,
                recipients.len() > 1,
                title,
                from.clone(),
                extras.use_all_amount,
                extras.coins_left,
            )
            .map(Message::CreateSpend)
    });
    // Talia: from two payments on, each sits in its own container (decided
    // 2026-11-30).
    let recipients_cards = spend::payments(recipient_views.collect());

    let duplicates_warning = duplicate
        .then_some(new::caption(t!("spend-duplicate-addresses")).style(theme::text::warning));

    let menu = if is_recovery {
        &Menu::Recovery
    } else {
        &Menu::CreateSpendTx
    };
    // The reason is only worth a line once something is filled in: an empty
    // form does not need to be told it is empty. "Use all" fills in the
    // amount, so what is missing is named (decided 2026-12-28).
    let untouched = recipients
        .iter()
        .all(|r| r.address.value.is_empty() && r.amount.value.is_empty())
        && send_max_to_recipient.is_none()
        && !is_self_send;
    // Nothing is left in the vault to pick from.
    let every_coin_selected = coins.iter().all(|(_, selected)| *selected);

    // Talia: the first page asks who gets the coins and how much, and
    // nothing else (decided 2026-12-28). The way to Refresh Coins that stood
    // under the form is the menu's own entry.
    if extras.page == SendPage::Payments {
        let add_payment = (!is_recovery).then(|| {
            spend::add_row(
                t!("spend-add-another-payment"),
                icon::plus_icon(),
                Message::CreateSpend(CreateSpendMessage::AddRecipient),
            )
        });
        let blocker = payments_blocker(
            recipients,
            tx_label,
            send_max_to_recipient,
            amount_left,
            every_coin_selected,
        );
        let forward = button::btn_forward(
            t!("btn-next"),
            (blocker.is_none() && !duplicate).then_some(Message::CreateSpend(
                CreateSpendMessage::ShowPage(SendPage::Fee),
            )),
        );
        let reason = blocker
            .filter(|_| !untouched)
            .map(|blocker| blocker_line(blocker, amount_left));
        let previous = (!is_first_step).then_some(button::btn_previous(Some(Message::Previous)));
        let clear = button::btn_clear(Some(Message::CreateSpend(CreateSpendMessage::Clear)));
        let quiet_row = row![previous, Space::fill_width(), clear].align_y(Alignment::Center);
        let content = column![
            page_title,
            tx_label_input,
            recipients_cards,
            duplicates_warning,
            add_payment,
            column![reason, forward, quiet_row].spacing(VSpacing::SM),
        ]
        .spacing(spend::FORM_GAP);
        return dashboard(menu, cache, error, content);
    }

    // The second page: the network fee, Coin Control under it, and what is
    // about to be signed.
    // Priority: the presets with their time and price, then Custom.
    let drafted = fee_amount
        .copied()
        .zip(feerate.value.parse::<u64>().ok().filter(|_| feerate.valid));
    let price_at = |rate: u64| {
        price(
            fee_at_rate(rate, drafted, extras.typical_vsize),
            fiat_converter,
        )
    };
    let rates = cache.feerate_estimate.map(|est| spend::FeeRates {
        low: est.low,
        medium: est.medium,
        high: est.high,
    });
    let choices = rates
        .map(|rates| {
            spend::priority_levels(rates)
                .into_iter()
                .map(|(level, rate)| spend::PriorityChoice {
                    level,
                    rate,
                    price: Some(price_at(rate)),
                    on_select: Message::CreateSpend(CreateSpendMessage::SelectFeeLevel(level)),
                })
                .collect()
        })
        .unwrap_or_default();
    let own_rate = feerate
        .value
        .parse::<u64>()
        .ok()
        .filter(|rate| feerate.valid && *rate > 0);
    let priority = spend::priority_choices(
        choices,
        match fee_mode {
            FeeMode::Smart(level) if rates.is_some() => Some(level),
            _ => None,
        },
        spend::CustomPriority {
            selected: matches!(fee_mode, FeeMode::Manual),
            feerate,
            price: own_rate.map(price_at),
            on_select: Message::CreateSpend(CreateSpendMessage::FeeModeManual),
            max_feerate: liana::spend::MAX_FEERATE_VB,
        },
        |msg| Message::CreateSpend(CreateSpendMessage::FeerateEdited(msg)),
    );
    // The page's first card is headed as Confirm beside it is.
    let priority = column![
        new::d4(t!("spend-network-fee")).style(theme::text::hero),
        priority
    ]
    .spacing(VSpacing::SM);

    // Coin Control, folded under its own row.
    let amount_width = spend::coin_amounts_width(coins.iter().map(|(coin, _)| &coin.amount));
    let coin_rows = coins
        .iter()
        .enumerate()
        .map(|(i, (coin, selected))| {
            coin_list_view(
                i,
                coin,
                coins_labels,
                timelock,
                cache.blockheight() as u32,
                *selected,
                cache.pane_size.get().width,
                amount_width,
            )
        })
        .collect();
    let coin_control = spend::fold_row(
        t!("spend-coin-control"),
        coins_chosen.filter(|_| !extras.coin_control_open),
        extras.coin_control_open,
        Message::CreateSpend(CreateSpendMessage::ToggleCoinControl),
        spend::coin_selection(coin_rows, is_self_send),
    );

    // Single source of truth for whether the spend can proceed: the same blocker
    // that drives the displayed reason also gates the Next button. `duplicate`
    // and `error` have their own UI feedback, so they only gate the button.
    let next_blocker = next_disabled_reason(
        recipients,
        tx_label,
        feerate,
        amount_left,
        send_max_to_recipient,
        coins.iter().any(|(_, selected)| *selected),
        every_coin_selected,
        max_under_dust,
        is_self_send,
        recovery_timelock,
    );
    let next_enabled = next_blocker.is_none() && !duplicate && error.is_none();

    let next_reason = next_blocker
        .filter(|_| !untouched)
        .map(|blocker| blocker_line(blocker, amount_left));

    // The Confirm card: what the form says so far.
    let sending: Option<Amount> = if is_self_send {
        Some(
            coins
                .iter()
                .filter(|(_, s)| *s)
                .map(|(c, _)| c.amount)
                .sum(),
        )
        .filter(|a: &Amount| a.to_sat() > 0)
    } else {
        let amounts: Vec<Amount> = recipients
            .iter()
            .filter_map(|r| {
                r.estimated_max
                    .or_else(|| Amount::from_str_in(&r.amount.value, Denomination::Bitcoin).ok())
            })
            .collect();
        (!amounts.is_empty()).then(|| amounts.into_iter().sum())
    };
    let single = match recipients {
        [only] if only.address.valid && !only.address.value.is_empty() => Some(only),
        _ => None,
    };
    // Talia: the payments were filled in on the page before, so each is
    // listed here, and so is the note, as on the iPhone (decided 2026-12-28).
    let to_lines = if is_self_send {
        vec![spend::ConfirmLine::new(
            t!("spend-confirm-to"),
            t!("spend-to-this-vault"),
        )]
    } else if recipients.len() > 1 {
        recipients
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let amount = Amount::from_str_in(&r.amount.value, Denomination::Bitcoin).ok();
                spend::ConfirmLine::new(
                    t!("spend-payment-n", n = i + 1),
                    amount.map(|a| btc_exact(&a)).unwrap_or_default(),
                )
                .small(Some(ends_of(&r.address.value)))
            })
            .collect()
    } else {
        vec![spend::ConfirmLine::new(
            t!("spend-confirm-to"),
            single
                .map(|r| ends_of(&r.address.value))
                .unwrap_or_default(),
        )
        .mono()]
    };
    let note = match recipients {
        [only] => Some(&only.label.value),
        [] => None,
        _ => tx_label.map(|label| &label.value),
    }
    .filter(|note| !note.is_empty())
    .map(|note| spend::ConfirmLine::new(t!("tx-note"), note));
    let fee_line = {
        let value = fee_amount
            .map(|fee| match fiat_converter {
                Some(_) => format!(
                    "{} / {}",
                    price(*fee, fiat_converter),
                    t!("spend-fee-sats", sats = fee.to_sat())
                ),
                None => t!("spend-fee-sats", sats = fee.to_sat()),
            })
            .unwrap_or_default();
        let small = own_rate.map(|rate| match fee_mode {
            FeeMode::Smart(level) if rates.is_some() => {
                t!("spend-priority-line", priority = level.name(), rate = rate)
            }
            _ => t!("spend-priority-own-line", rate = rate),
        });
        spend::ConfirmLine::new(t!("spend-network-fee"), value).small(small)
    };
    let sending_line = spend::ConfirmLine::new(
        t!("spend-confirm-sending"),
        sending.map(|a| btc_exact(&a)).unwrap_or_default(),
    )
    .small(
        sending
            .zip(fiat_converter)
            .map(|(a, conv)| price(a, Some(conv))),
    );
    let confirm = spend::confirm_card(
        std::iter::once(sending_line)
            .chain(to_lines)
            .chain([fee_line])
            .chain(note)
            .collect(),
    );
    let verify = single.map(|r| spend::verify_address(&r.address.value));

    // Talia: a rescue is not signed here, only asked for: its step is "Next"
    // (decided 2026-12-01).
    let forward = button::btn_forward(
        if is_recovery {
            t!("btn-next")
        } else {
            t!("spend-sign-transaction")
        },
        next_enabled.then_some(Message::CreateSpend(CreateSpendMessage::Generate)),
    );
    // Back is the first page, where the form is cleared too; a self-transfer
    // has only this page.
    let (previous, clear) = if is_self_send {
        (
            (!is_first_step).then_some(Message::Previous),
            Some(Message::CreateSpend(CreateSpendMessage::Clear)),
        )
    } else {
        (
            Some(Message::CreateSpend(CreateSpendMessage::ShowPage(
                SendPage::Payments,
            ))),
            None,
        )
    };
    let quiet_row = row![
        previous.map(|msg| button::btn_previous(Some(msg))),
        Space::fill_width(),
        clear.map(|msg| button::btn_clear(Some(msg))),
    ]
    .align_y(Alignment::Center);

    let form_column = column![
        page_title,
        subtitle,
        is_self_send.then_some(tx_label_input).flatten(),
        priority,
        coin_control,
    ]
    .spacing(spend::FORM_GAP);
    let confirm_column = column![
        new::d4(t!("spend-confirm")).style(theme::text::hero),
        confirm,
        verify,
        Space::with_height(VSpacing::S.pixels() as f32),
        next_reason,
        forward,
        quiet_row,
    ]
    .spacing(VSpacing::SM);

    let content_width = crate::app::view::content_width(cache);
    if content_width >= TWO_COLUMNS_FROM {
        // Talia: Confirm stays in view beside the payments while they are
        // filled in and the page scrolls (decided 2026-11-30).
        let confirm_width = ((content_width - COLUMN_GAP) * 0.4).max(CONFIRM_MIN_WIDTH);
        return crate::app::view::dashboard_split(
            menu,
            cache,
            error,
            form_column.width(Length::Fill),
            confirm_column.width(Length::Fill),
            confirm_width,
            COLUMN_GAP,
        );
    }
    let content = column![form_column, confirm_column].spacing(VSpacing::XXL);
    dashboard(menu, cache, error, content)
}

#[derive(Debug, PartialEq, Eq)]
enum NextBlocker {
    RecipientAddress,
    PaymentDescription,
    Funds,
    RecipientAmount,
    Feerate,
    Coin,
    CoinsLeft,
    /// Every coin is picked and the amount is still not covered.
    NotEnough,
}

/// Why the first page cannot be left yet (decided 2026-12-28): what it asks
/// for itself, and an amount the whole vault does not cover. What the second
/// page can still put right (the rate, the coins) is left to it, so the
/// amount of "Use all", which depends on both, holds nothing back here.
fn payments_blocker(
    recipients: &[Recipient],
    tx_label: Option<&form::Value<String>>,
    send_max_to_recipient: Option<usize>,
    amount_left: Option<&Amount>,
    every_coin_selected: bool,
) -> Option<NextBlocker> {
    let empty_or_invalid = |v: &form::Value<String>| v.value.is_empty() || !v.valid;
    if recipients.iter().any(|r| empty_or_invalid(&r.address)) {
        Some(NextBlocker::RecipientAddress)
    } else if recipients.iter().any(|r| !r.label.valid)
        || tx_label.is_some_and(|tx_label| !tx_label.valid)
    {
        Some(NextBlocker::PaymentDescription)
    } else if recipients
        .iter()
        .enumerate()
        .any(|(i, r)| send_max_to_recipient != Some(i) && empty_or_invalid(&r.amount))
    {
        Some(NextBlocker::RecipientAmount)
    } else if recipients
        .iter()
        .any(|r| r.dust_warning == Some(DustWarning::AddFunds))
    {
        Some(NextBlocker::Funds)
    } else if every_coin_selected && amount_left.is_some_and(|left| left.to_sat() > 0) {
        Some(NextBlocker::NotEnough)
    } else {
        None
    }
}

/// The line over a page's button that says why it is off.
fn blocker_line<'a>(blocker: NextBlocker, amount_left: Option<&Amount>) -> Element<'a, Message> {
    let reason = |text: String| -> Element<Message> {
        new::caption(text).style(theme::text::card_secondary).into()
    };
    let content = match blocker {
        NextBlocker::RecipientAddress => reason(t!("spend-recipient-address-invalid")),
        NextBlocker::PaymentDescription => reason(t!("spend-payment-description-invalid")),
        NextBlocker::Funds => reason(t!("spend-select-or-add-funds")),
        NextBlocker::RecipientAmount => reason(t!("spend-recipient-amount-invalid")),
        NextBlocker::Feerate => reason(t!("spend-feerate-missing-invalid")),
        NextBlocker::Coin => reason(t!("spend-select-one-coin")),
        NextBlocker::NotEnough => reason(t!("spend-not-enough")),
        NextBlocker::CoinsLeft => match amount_left {
            Some(left) if left.to_sat() > 0 => row![
                amount_with_font(left, new::CAPTION_SPEC),
                reason(t!("spend-left-to-select")),
            ]
            .spacing(5)
            .into(),
            _ => reason(t!("spend-select-coins-to-cover-amount")),
        },
    };
    Container::new(content).center_x(Length::Fill).into()
}

#[allow(clippy::too_many_arguments)]
fn next_disabled_reason(
    recipients: &[Recipient],
    tx_label: Option<&form::Value<String>>,
    feerate: &form::Value<String>,
    amount_left: Option<&Amount>,
    send_max_to_recipient: Option<usize>,
    any_coin_selected: bool,
    every_coin_selected: bool,
    max_under_dust: bool,
    is_self_send: bool,
    recovery_timelock: Option<u16>,
) -> Option<NextBlocker> {
    let empty_or_invalid = |v: &form::Value<String>| v.value.is_empty() || !v.valid;
    if recipients.iter().any(|r| empty_or_invalid(&r.address)) {
        Some(NextBlocker::RecipientAddress)
    // Talia: an empty note is fine, as on the iPhone; only one over the
    // length limit holds the payment back (decided 2026-11-30).
    } else if recipients.iter().any(|r| !r.label.valid)
        || tx_label.is_some_and(|tx_label| !tx_label.valid)
    {
        Some(NextBlocker::PaymentDescription)
    // Talia: the rate and the coins are asked for on the same page as the
    // button, and the amount of "Use all" follows from them, so they are
    // named before it (decided 2026-12-28).
    } else if empty_or_invalid(feerate) {
        Some(NextBlocker::Feerate)
    } else if send_max_to_recipient.is_some() && !any_coin_selected {
        Some(NextBlocker::Coin)
    } else if recipients.iter().any(|r| empty_or_invalid(&r.amount)) {
        Some(if max_under_dust {
            NextBlocker::Funds
        } else {
            NextBlocker::RecipientAmount
        })
    } else if !any_coin_selected {
        Some(NextBlocker::Coin)
    } else if !is_self_send
        && recovery_timelock.is_none()
        && amount_left != Some(&Amount::from_sat(0))
    {
        let missing = amount_left.is_some_and(|left| left.to_sat() > 0);
        Some(if missing && every_coin_selected {
            NextBlocker::NotEnough
        } else {
            NextBlocker::CoinsLeft
        })
    } else {
        None
    }
}

#[allow(clippy::too_many_arguments)]
pub fn recipient_view<'a>(
    index: usize,
    address: &'a form::Value<String>,
    amount: &'a form::Value<String>,
    fiat_form_value: Option<&'a form::Value<String>>,
    fiat_converter: Option<&FiatAmountConverter>,
    unit: spend::AmountUnit,
    label: &'a form::Value<String>,
    is_max_selected: bool,
    is_recovery: bool,
    can_delete: bool,
    dust_warning: Option<DustWarning>,
    max_estimated_amount: Option<Amount>,
    title: String,
    from: Option<String>,
    use_all_amount: Option<Amount>,
    coins_left: Option<Amount>,
) -> Element<'a, CreateSpendMessage> {
    let fiat = fiat_converter.map(|conv| {
        let conv = *conv;
        spend::RecipientFiat {
            currency: conv.currency(),
            to_fiat: Box::new(move |a| conv.convert(a)),
            form_value: fiat_form_value,
            summary: conv.to_container_summary().into(),
            on_edit: Box::new(move |msg| {
                CreateSpendMessage::RecipientFiatAmountEdited(index, msg, conv)
            }),
            unit,
            on_swap: CreateSpendMessage::SwapAmountUnit(index),
        }
    });

    let on_max = (!is_recovery).then_some(CreateSpendMessage::SendMaxToRecipient(index));
    let on_delete =
        (can_delete && !is_recovery).then_some(CreateSpendMessage::DeleteRecipient(index));

    spend::recipient_card(
        title,
        address,
        label,
        amount,
        fiat,
        is_max_selected,
        dust_warning,
        max_estimated_amount,
        // Talia: the address is pasted or scanned, never typed (decided
        // 2026-11-30). A paste into the field is read like Paste; typing is
        // refused with a line saying to paste.
        CreateSpendMessage::PasteAddress(index),
        move |_| CreateSpendMessage::AddressTyped(index),
        move |text| CreateSpendMessage::AddressPasted(index, Some(text)),
        CreateSpendMessage::RecipientEdited(index, "address", String::new()),
        move |msg| CreateSpendMessage::RecipientEdited(index, "label", msg),
        move |msg| CreateSpendMessage::RecipientEdited(index, "amount", msg),
        on_max,
        on_delete,
        // Talia: Apple's camera reader, on the Mac (decided 2026-11-30).
        cfg!(target_os = "macos").then_some(CreateSpendMessage::ScanAddress(index)),
        from,
        use_all_amount,
        coins_left,
        // Talia: a payment that can be removed is one of several, and sits
        // in its own container (decided 2026-11-30).
        can_delete,
    )
}

#[allow(clippy::too_many_arguments)]
fn coin_list_view<'a>(
    i: usize,
    coin: &Coin,
    coins_labels: &'a HashMap<String, String>,
    timelock: u16,
    blockheight: u32,
    selected: bool,
    available_width: f32,
    amount_width: f32,
) -> Element<'a, Message> {
    let status = if coin.spend_info.is_some() {
        spend::CoinStatus::Spent
    } else if coin.block_height.is_none() {
        spend::CoinStatus::Unconfirmed
    } else {
        spend::CoinStatus::Sequence(remaining_sequence(coin, blockheight, timelock))
    };

    let own_label = coins_labels
        .get(&coin.outpoint.to_string())
        .map(String::as_str);
    let label = liana::label::resolve(own_label, &coin.default_label);
    spend::coin_row(
        &label,
        &coin.amount,
        status,
        selected,
        Message::CreateSpend(CreateSpendMessage::SelectCoin(i)),
        available_width,
        amount_width,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Priority choice is priced by the built payment's own size once
    /// there is one, and by a usual payment's size before that.
    #[test]
    fn a_priority_choice_is_priced_by_the_payments_size() {
        let sats = Amount::from_sat;
        // Nothing built yet: a usual payment of 190 vbytes.
        assert_eq!(fee_at_rate(3, None, 190), sats(570));
        assert_eq!(fee_at_rate(8, None, 190), sats(1_520));
        // Built at 3 sat/vB for 462 sats: 154 vbytes.
        let drafted = Some((sats(462), 3));
        assert_eq!(fee_at_rate(3, drafted, 190), sats(462));
        assert_eq!(fee_at_rate(1, drafted, 190), sats(154));
        assert_eq!(fee_at_rate(8, drafted, 190), sats(1_232));
        // The chosen rate shows the payment's own fee to the sat, even when
        // the fee is not a whole multiple of the rate.
        assert_eq!(fee_at_rate(3, Some((sats(463), 3)), 190), sats(463));
        // A higher rate is never priced under a lower one.
        assert!(fee_at_rate(4, Some((sats(463), 3)), 190) > sats(463));
        // A rate of zero cannot size anything: the usual size is used.
        assert_eq!(fee_at_rate(2, Some((sats(462), 0)), 190), sats(380));
    }

    /// The note is optional: an empty one does not grey out "Sign
    /// transaction", one over the length limit does.
    #[test]
    fn an_empty_note_is_no_reason_to_wait() {
        let value = |v: &str, valid: bool| form::Value {
            value: v.to_string(),
            warning: None,
            valid,
        };
        let recipient = |note: form::Value<String>| Recipient {
            address: value("bc1qf4vxxmnesj8e4fdsh0rdrh887t7ssyc72ggygn", true),
            amount: value("0.0015", true),
            label: note,
            ..Default::default()
        };
        let blocker = |recipients: &[Recipient], tx_note: Option<&form::Value<String>>| {
            next_disabled_reason(
                recipients,
                tx_note,
                &value("3", true),
                Some(&Amount::from_sat(0)),
                None,
                true,
                false,
                false,
                false,
                None,
            )
        };
        assert!(blocker(&[recipient(value("", true))], None).is_none());
        assert!(blocker(&[recipient(value("Rent November", true))], None).is_none());
        assert!(matches!(
            blocker(&[recipient(value("too long", false))], None),
            Some(NextBlocker::PaymentDescription)
        ));
        // Several payments: no note for the transaction is needed either.
        let two = [recipient(value("", true)), recipient(value("", true))];
        assert!(blocker(&two, Some(&value("", true))).is_none());
        assert!(matches!(
            blocker(&two, Some(&value("too long", false))),
            Some(NextBlocker::PaymentDescription)
        ));
    }

    /// Send's first page waits for what it asks itself and for an amount the
    /// vault covers; the rate and the coins are the second page's.
    #[test]
    fn the_first_page_waits_for_its_own_questions_only() {
        let value = |v: &str, valid: bool| form::Value {
            value: v.to_string(),
            warning: None,
            valid,
        };
        let recipient = |address: &str, amount: &str| Recipient {
            address: value(address, true),
            amount: value(amount, true),
            label: value("", true),
            ..Default::default()
        };
        const TO: &str = "bc1qf4vxxmnesj8e4fdsh0rdrh887t7ssyc72ggygn";
        let left = Amount::from_sat;
        let blocker = |r: Recipient, max: Option<usize>, left: Option<Amount>, every: bool| {
            payments_blocker(&[r], None, max, left.as_ref(), every)
        };

        let none = blocker(recipient(TO, "0.0015"), None, Some(left(0)), false);
        assert_eq!(none, None);
        // No figures for the fee yet: nothing was drafted, and the rate is
        // asked for on the next page.
        assert_eq!(blocker(recipient(TO, "0.0015"), None, None, false), None);
        assert_eq!(
            blocker(recipient("", "0.0015"), None, None, false),
            Some(NextBlocker::RecipientAddress)
        );
        assert_eq!(
            blocker(recipient(TO, ""), None, None, false),
            Some(NextBlocker::RecipientAmount)
        );
        // "Use all" has no amount until the rate is known.
        assert_eq!(blocker(recipient(TO, ""), Some(0), None, false), None);
        // More than the picked coins hold: others can still be picked.
        let more = Some(left(5_000));
        assert_eq!(blocker(recipient(TO, "0.5"), None, more, false), None);
        // More than the whole vault holds.
        assert_eq!(
            blocker(recipient(TO, "0.5"), None, more, true),
            Some(NextBlocker::NotEnough)
        );
        // "Use all" of a vault that holds too little to send.
        let dust = |warning| Recipient {
            dust_warning: Some(warning),
            ..recipient(TO, "")
        };
        assert_eq!(
            blocker(dust(DustWarning::AddFunds), Some(0), None, true),
            Some(NextBlocker::Funds)
        );
        assert_eq!(
            blocker(dust(DustWarning::SelectMoreCoins), Some(0), None, false),
            None
        );
    }

    /// The second page names what is missing on it, never the amount that
    /// only follows from it.
    #[test]
    fn the_second_page_names_the_rate_and_the_coins_first() {
        let value = |v: &str| form::Value {
            value: v.to_string(),
            warning: None,
            valid: true,
        };
        let recipient = |amount: &str| Recipient {
            address: value("bc1qf4vxxmnesj8e4fdsh0rdrh887t7ssyc72ggygn"),
            amount: value(amount),
            label: value(""),
            ..Default::default()
        };
        let sats = Amount::from_sat;
        let blocker = |amount: &str, max, rate: &str, left: Option<Amount>, any, every| {
            let recipients = [recipient(amount)];
            next_disabled_reason(
                &recipients,
                None,
                &value(rate),
                left.as_ref(),
                max,
                any,
                every,
                false,
                false,
                None,
            )
        };
        assert_eq!(blocker("0.1", None, "3", Some(sats(0)), true, false), None);
        assert_eq!(
            blocker("", Some(0), "", None, true, false),
            Some(NextBlocker::Feerate)
        );
        assert_eq!(
            blocker("0", Some(0), "3", Some(sats(0)), false, false),
            Some(NextBlocker::Coin)
        );
        assert_eq!(
            blocker("0.1", None, "3", Some(sats(700)), true, false),
            Some(NextBlocker::CoinsLeft)
        );
        assert_eq!(
            blocker("0.1", None, "3", Some(sats(700)), true, true),
            Some(NextBlocker::NotEnough)
        );
    }
}
