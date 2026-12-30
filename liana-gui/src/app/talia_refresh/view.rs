//! The Refresh Coins page (decided 2026-11-30).
//!
//! The coins are the centre of its first step: every coin that can be
//! refreshed, with its note, its amount and how long its clock still runs.
//! What a refresh is sits behind the "!" beside the title, never in a
//! paragraph on the page. The steps after it are the iPhone's, in its words.

use std::collections::HashSet;

use iced::{widget::Space, Alignment, Length, Size};
use liana::miniscript::bitcoin::Amount;
use liana_ui::{
    component::{
        amount::{
            amounts_hidden, btc_plain, or_hidden, or_hidden_small, sats_plain, DisplayAmount,
        },
        button,
        card::CardPadding,
        device::Brand,
        dialog,
        empty::empty_state,
        facts, form,
        panels::{spend, transactions::sent},
        status::{status_text, Tone},
        text::new,
    },
    spacing::{HSpacing, VSpacing},
    theme,
    widget::{modal::Modal, Column, ColumnExt, Container, Element, Row, RowExt, SpaceExt},
};

use super::{
    plan::{SkipReason, Skipped},
    Action, CodeStep, Info, Phase, RefreshPanel,
};
use crate::{
    app::{
        cache::Cache,
        state::{fiat_converter_for_wallet, FeeMode},
        talia_cosign,
        talia_sent::{site_of, SessionSent},
        view::{
            self as app_view, content_height, content_width, dashboard,
            signers::{Devices, Requests, Signers},
            transaction::fee_fact,
            FiatAmountConverter, Message,
        },
    },
    daemon::model::remaining_sequence,
    t,
};
use api::ServerStatus;

use super::api;

/// As Send: the Confirm card sits beside the coins from this width of the
/// page's column, and follows them under it.
const TWO_COLUMNS_FROM: f32 = 450.0 + COLUMN_GAP + CONFIRM_MIN_WIDTH;
const CONFIRM_MIN_WIDTH: f32 = 330.0;
const COLUMN_GAP: f32 = 40.0;
const ROW_PADDING: [u16; 2] = [12, 0];
const CARD_PADDING: [u16; 2] = [18, 20];

fn act(action: Action) -> Message {
    Message::TaliaRefresh(action)
}

/// A fee in money when the price is known, in sats otherwise (as Send).
fn price(fee: Amount, fiat: Option<&FiatAmountConverter>) -> String {
    match fiat {
        Some(conv) => {
            let fiat = conv.convert(fee);
            format!("{} {}", fiat.to_formatted_string(), fiat.currency())
        }
        None => t!("spend-fee-sats", sats = fee.to_sat()),
    }
}

/// A step's title with the "!" that opens its explanation.
fn title_with_info<'a>(title: String, info: Info) -> Element<'a, Message> {
    Row::new()
        .push(new::d3(title).style(theme::text::hero))
        .push(button::btn_info_mark(Some(act(Action::Info(Some(info))))))
        .spacing(HSpacing::M)
        .align_y(Alignment::Center)
        .into()
}

fn sentence<'a>(text: String) -> Element<'a, Message> {
    new::caption(text).style(theme::text::secondary).into()
}

fn rule<'a>() -> Element<'a, Message> {
    iced::widget::rule::horizontal(1)
        .style(theme::rule::separator)
        .into()
}

/// A card of "label ... value" rows, as the iPhone's session cards.
fn rows_card<'a>(
    rows: Vec<(String, String)>,
    totals: Vec<(String, String)>,
) -> Element<'a, Message> {
    let line = |(label, value): (String, String)| -> Element<'a, Message> {
        Row::new()
            .push(new::caption(label).style(theme::text::secondary))
            .push(Space::fill_width())
            .push(new::caption_semi(value).style(theme::text::hero))
            .align_y(Alignment::Center)
            .into()
    };
    let mut col = Column::new().spacing(VSpacing::SM);
    for row in rows {
        col = col.push(line(row));
    }
    if !totals.is_empty() {
        col = col.push(rule());
    }
    for row in totals {
        col = col.push(line(row));
    }
    Container::new(col)
        .padding(CARD_PADDING)
        .width(Length::Fill)
        .style(theme::card::simple)
        .into()
}

/// One column of a step: its head, its body, its buttons, at the width of a
/// dialog's sentences.
fn step<'a>(
    head: Element<'a, Message>,
    body: Vec<Option<Element<'a, Message>>>,
    buttons: Vec<Option<Element<'a, Message>>>,
) -> Element<'a, Message> {
    let mut col = Column::new().spacing(VSpacing::L).push(head);
    for part in body.into_iter().flatten() {
        col = col.push(part);
    }
    let mut actions = Column::new().spacing(VSpacing::S);
    for button in buttons.into_iter().flatten() {
        actions = actions.push(button);
    }
    col = col
        .push(Space::with_height(VSpacing::XS.pixels() as f32))
        .push(actions);
    // Fills the page column, as Settings does (decided 2026-11-30).
    Container::new(col).width(Length::Fill).into()
}

fn forward<'a>(label: String, action: Option<Action>) -> Option<Element<'a, Message>> {
    Some(button::btn_forward(label, action.map(act)).into())
}

fn beside<'a>(label: String, action: Option<Action>) -> Option<Element<'a, Message>> {
    Some(button::btn_beside_forward(label, action.map(act)).into())
}

fn coin_words(n: usize) -> String {
    if n == 1 {
        t!("refresh-one-coin")
    } else {
        t!("refresh-n-coins", n = n)
    }
}

fn skipped_line(skipped: &Skipped) -> String {
    let txid = skipped.outpoint.txid.to_string();
    let coin = format!("{}… ({})", &txid[..8], btc_plain(&skipped.amount));
    match &skipped.reason {
        SkipReason::TooSmall => t!("refresh-skip-too-small", coin = coin),
        SkipReason::Other(words) => format!("{coin}: {words}"),
    }
}

fn skipped_lines<'a>(skipped: &[Skipped]) -> Element<'a, Message> {
    skipped
        .iter()
        .fold(Column::new().spacing(VSpacing::XS), |col, s| {
            col.push(new::caption(format!("• {}", skipped_line(s))).style(theme::text::hero))
        })
        .into()
}

// ------------------------------------------------------------------- pick

fn pick<'a>(panel: &'a RefreshPanel, cache: &'a Cache) -> Element<'a, Message> {
    let fiat = fiat_converter_for_wallet(&panel.wallet, cache);
    let fiat = fiat.as_ref();
    let picked = panel.picked();
    let count = picked.len();
    let all = !panel.coins.is_empty() && count == panel.coins.len();
    let timelock = panel.timelock();

    let title = title_with_info(t!("refresh-title"), Info::Refresh);

    // The coins: all of them, never folded away.
    let select_all = (!panel.coins.is_empty()).then(|| {
        button::btn_text_link(
            if all {
                t!("btn-clear")
            } else {
                t!("refresh-select-all")
            },
            Some(act(Action::SelectAll)),
        )
    });
    let coins_head = Row::new()
        .push(spend::eyebrow(t!("refresh-coins")))
        .push(Space::fill_width())
        .push_maybe(select_all)
        .align_y(Alignment::Center);
    let width = cache.pane_size.get().width;
    let coins: Element<'a, Message> = if panel.coins.is_empty() {
        empty_state(t!("refresh-no-coins")).into()
    } else {
        let amount_width =
            spend::coin_amounts_width(panel.coins.iter().map(|(coin, _)| &coin.amount));
        let mut list = Column::new();
        for (i, (coin, on)) in panel.coins.iter().enumerate() {
            let own = panel
                .labels
                .get(&coin.outpoint.to_string())
                .map(String::as_str);
            let label = liana::label::resolve(own, &coin.default_label);
            if i > 0 {
                list = list.push(rule());
            }
            list = list.push(
                Container::new(spend::coin_row(
                    &label,
                    &coin.amount,
                    spend::CoinStatus::Sequence(remaining_sequence(
                        coin,
                        panel.tip_height,
                        timelock,
                    )),
                    *on,
                    act(Action::SelectCoin(i)),
                    width,
                    amount_width,
                ))
                .padding(ROW_PADDING)
                .width(Length::Fill),
            );
        }
        Container::new(list)
            .padding([6, 20])
            .width(Length::Fill)
            .style(theme::card::simple)
            .into()
    };

    // Priority, priced per transaction.
    let vsize = panel.leg_vsize();
    let fee_at = |rate: u64| Amount::from_sat(rate.saturating_mul(vsize));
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
                    price: Some(price(fee_at(rate), fiat)),
                    on_select: act(Action::FeeLevel(level)),
                })
                .collect()
        })
        .unwrap_or_default();
    let rate = panel.feerate_vb();
    let priority = spend::priority_card(
        choices,
        match panel.fee_mode {
            FeeMode::Smart(level) if rates.is_some() => Some(level),
            _ => None,
        },
        spend::CustomPriority {
            selected: matches!(panel.fee_mode, FeeMode::Manual),
            feerate: &panel.feerate,
            price: rate.map(|rate| price(fee_at(rate), fiat)),
            on_select: act(Action::FeeManual),
            max_feerate: liana::spend::MAX_FEERATE_VB,
        },
        |value| act(Action::FeerateEdited(value)),
    );

    // Confirm: how many coins, how many transactions, the total fee.
    let refreshing: Amount = picked.iter().map(|coin| coin.amount).sum();
    let per_tx = rate.map(fee_at);
    let total_fee = per_tx.map(|fee| Amount::from_sat(fee.to_sat() * count as u64));
    let fee_value = match (total_fee, count) {
        (Some(fee), n) if n > 0 => match fiat {
            Some(_) => format!("{} / {}", price(fee, fiat), sats_plain(&fee)),
            None => sats_plain(&fee),
        },
        _ => String::new(),
    };
    let fee_small = per_tx
        .filter(|_| count > 1)
        .map(|fee| t!("refresh-fee-each", count = count, fee = sats_plain(&fee)));
    let to = match count {
        0 => String::new(),
        1 => t!("refresh-to-one"),
        n => t!("refresh-to-separate", count = n),
    };
    let confirm = spend::confirm_card(vec![
        spend::ConfirmLine::new(
            t!("refresh-refreshing"),
            if count > 0 {
                btc_plain(&refreshing)
            } else {
                String::new()
            },
        )
        .small((count > 0).then(|| coin_words(count))),
        spend::ConfirmLine::new(t!("spend-confirm-to"), to),
        spend::ConfirmLine::new(t!("spend-network-fee"), fee_value).small(fee_small),
    ]);

    let reason = if count == 0 && !panel.coins.is_empty() {
        Some(t!("spend-select-one-coin"))
    } else if rate.is_none() {
        Some(t!("spend-feerate-missing-invalid"))
    } else {
        None
    };
    let can_build = reason.is_none() && count > 0 && !panel.building;
    let reason = reason.map(|text| {
        Container::new(new::caption(text).style(theme::text::card_secondary)).center_x(Length::Fill)
    });
    // None of the picked coins could be refreshed: said with each reason.
    let none = panel.error.as_ref().map(|error| {
        Column::new()
            .spacing(VSpacing::S)
            .push(new::caption(error.clone()).style(theme::text::warning))
            .push_maybe((!panel.left_out.is_empty()).then(|| skipped_lines(&panel.left_out)))
    });
    // Talia: a session left without being sent says where its
    // transactions are (decided 2026-12-01).
    let kept = (panel.kept_in_drafts > 0).then(|| {
        new::caption(t!("refresh-kept-in-drafts", n = panel.kept_in_drafts))
            .style(theme::text::secondary)
    });
    let forward = button::btn_forward(
        if panel.building {
            t!("refresh-preparing")
        } else {
            t!("refresh-sign")
        },
        can_build.then_some(act(Action::Build)),
    );

    let coins_column = Column::new()
        .spacing(VSpacing::L)
        .push(title)
        .push(
            Column::new()
                .spacing(VSpacing::S)
                .push(coins_head)
                .push(coins),
        )
        .push(priority);
    let confirm_column = Column::new()
        .spacing(VSpacing::SM)
        .push(new::d4(t!("spend-confirm")).style(theme::text::hero))
        .push(confirm)
        .push_maybe(kept)
        .push_maybe(none)
        .push(Space::with_height(VSpacing::S.pixels() as f32))
        .push_maybe(reason)
        .push(forward);

    let content_width = app_view::content_width(cache);
    if content_width >= TWO_COLUMNS_FROM {
        let confirm_width = ((content_width - COLUMN_GAP) * 0.4).max(CONFIRM_MIN_WIDTH);
        Row::new()
            .push(coins_column.width(Length::Fill))
            .push(confirm_column.width(confirm_width))
            .spacing(COLUMN_GAP)
            .into()
    } else {
        Column::new()
            .push(coins_column)
            .push(confirm_column)
            .spacing(VSpacing::XXL)
            .into()
    }
}

// ---------------------------------------------------------------- session

fn session_rows(panel: &RefreshPanel) -> Vec<(String, String)> {
    panel
        .legs
        .iter()
        .enumerate()
        .map(|(i, leg)| (t!("refresh-coin-n", n = i + 1), btc_plain(&leg.amount)))
        .collect()
}

fn summary<'a>(panel: &'a RefreshPanel) -> Element<'a, Message> {
    let n = panel.legs.len();
    let title = if n == 1 {
        t!("refresh-session-one")
    } else {
        t!("refresh-session-many", n = n)
    };
    step(
        title_with_info(title, Info::Separate),
        vec![
            Some(sentence(t!("refresh-session-line"))),
            Some(rows_card(
                session_rows(panel),
                vec![
                    (
                        t!("refresh-total-refreshed"),
                        btc_plain(&panel.total_amount()),
                    ),
                    (t!("refresh-total-fees"), sats_plain(&panel.total_fee())),
                ],
            )),
        ],
        vec![
            forward(t!("refresh-sign-all"), Some(Action::SignAll)),
            beside(t!("btn-cancel"), Some(Action::Back)),
        ],
    )
}

/// The page under the signing window.
fn sign_page<'a>(panel: &'a RefreshPanel) -> Element<'a, Message> {
    step(
        title_with_info(t!("refresh-sign-title"), Info::Device),
        vec![Some(sentence(device_warning(panel.device_brand())))],
        vec![beside(t!("btn-back"), Some(Action::Back))],
    )
}

/// The signing window: the vault's own "Sign with the next key" list, with
/// what the session adds under it (which transaction is on the device, and
/// what the device must never show).
fn sign_window<'a>(panel: &'a RefreshPanel) -> Option<Element<'a, Message>> {
    let step = panel.sign.as_ref()?;
    let count = panel.legs.len();
    // Talia: "Rename this key?" in the window's place (decided 2026-12-01).
    if let Some(rename) = &step.rename {
        return Some(app_view::rename_key::rename_key_dialog(
            &rename.label,
            rename.saving,
        ));
    }
    if step.checking {
        return Some(dialog::dialog(
            t!("refresh-all-signed", n = count),
            Some(t!("refresh-checking")),
            Vec::<dialog::Action<Message>>::new(),
        ));
    }
    let signed: HashSet<_> = panel.signed_fps.iter().copied().collect();
    let ours = talia_cosign::our_keys_for(&panel.wallet);
    let policy = panel.wallet.main_descriptor.policy();
    let signers = Signers::new(policy.primary_path(), &signed, ours.as_ref());
    let devices = Devices {
        connected: &step.hws.list,
        registered: &panel.wallet.hardware_wallets,
        hot_signer: panel.wallet.signer.as_ref().map(|s| s.fingerprint()),
        signing: &step.signing,
        guide: step.guide,
        picked: &step.picked,
        known: &panel.wallet.key_devices,
        elsewhere: &panel.elsewhere,
        picking: step.picking,
        // A device that signs by QR signs each refresh in Drafts.
        krux: None,
        facts: &step.facts,
        // The pass goes on to the next transaction by itself.
        ended: None,
        registering: step.registering,
        // Talia: the pass signs by cable alone (decided 2026-12-01).
        links: None,
        qr_stage: None,
    };
    // Talia: the key asked about is on a Krux: the window says where it
    // signs (decided 2026-12-01). What it signs in Drafts counts here when
    // the page is opened again.
    let in_drafts = step
        .guide
        .and_then(|fp| devices.guided(fp))
        .is_some_and(|model| model.by_qr());
    let window = app_view::psbt::sign_action(
        step.error.as_ref(),
        &signers,
        &panel.wallet.keys_aliases,
        devices,
        Requests::default(),
    );
    let signing = !step.signing.is_empty();
    let done = step
        .pass
        .as_ref()
        .map(|pass| pass.signed.iter().flatten().count())
        .unwrap_or(0);
    let counter = if signing {
        t!("refresh-tx-n-of", n = step.index + 1, count = count)
    } else if done > 0 {
        t!("refresh-tx-signed-of", n = done, count = count)
    } else {
        t!("refresh-tx-count", count = count)
    };
    let note = Container::new(
        Column::new()
            .spacing(VSpacing::XS)
            .push(new::h3_semi(counter).style(theme::text::hero))
            .push_maybe(in_drafts.then(|| {
                new::small_caption(t!("refresh-krux-in-drafts")).style(theme::text::secondary)
            }))
            .push(
                new::small_caption(device_warning(panel.device_brand()))
                    .style(theme::text::warning),
            ),
    )
    .padding(CARD_PADDING)
    .width(dialog::WIDTH_WIDE)
    .style(theme::card::dialog);
    Some(
        Column::new()
            .spacing(VSpacing::S)
            .push(window)
            .push(note)
            .into(),
    )
}

fn choose<'a>(panel: &'a RefreshPanel) -> Element<'a, Message> {
    let plan = panel.plan();
    let needed = panel
        .cast()
        .map(|cast| super::plan::still_needed(&cast, &panel.signed_fps));
    let title = match needed {
        Some(1) => t!("refresh-more-one"),
        Some(n) => t!("refresh-more-many", n = n),
        None => t!("refresh-more"),
    };
    let own_left = !plan.own_keys_left.is_empty();
    let n = panel.legs.len();
    let max = super::plan::COSIGN_BATCH_MAX;
    // The client's OWN key first, always. Co-signing is the white button
    // only when they hold no other key on this path.
    let own_line = own_left.then(|| sentence(t!("refresh-another-key-line")));
    let cosign_line = plan.can_cosign.then(|| {
        sentence(if own_left {
            t!("refresh-or-cosign-line")
        } else {
            t!("refresh-only-cosign-line")
        })
    });
    let over_line = (plan.cosign_over_batch_limit && own_left)
        .then(|| sentence(t!("refresh-over-limit-own", max = max, n = n)));
    let stuck_line = plan.stuck.then(|| {
        sentence(if plan.cosign_over_batch_limit {
            t!("refresh-over-limit-stuck", max = max, n = n)
        } else {
            t!("refresh-stuck")
        })
    });
    let own_button = own_left
        .then(|| forward(t!("refresh-sign-another"), Some(Action::AnotherKey)))
        .flatten();
    let cosign_button = plan
        .can_cosign
        .then(|| {
            if own_left {
                beside(t!("refresh-ask-cosign"), Some(Action::AskCosign))
            } else {
                forward(t!("refresh-ask-cosign"), Some(Action::AskCosign))
            }
        })
        .flatten();
    step(
        title_with_info(title, Info::Signatures),
        vec![own_line, cosign_line, over_line, stuck_line],
        vec![
            own_button,
            cosign_button,
            beside(t!("btn-cancel"), Some(Action::Back)),
        ],
    )
}

fn code_field<'a>(
    label: String,
    value: &'a form::Value<String>,
    on_change: fn(String) -> Action,
) -> Element<'a, Message> {
    form::Form::new("000000", value, move |text| act(on_change(text)))
        .label(label)
        .size(liana_ui::component::text::scale::HEADING)
        .padding(12)
        .into()
}

fn cosign<'a>(panel: &'a RefreshPanel) -> Element<'a, Message> {
    let cosign = &panel.cosign;
    let n = panel.legs.len();
    let head: Element<'a, Message> = new::d3(t!("refresh-cosign-title"))
        .style(theme::text::hero)
        .into();
    let back = beside(t!("btn-back"), (!cosign.busy).then_some(Action::Back));
    let error = cosign
        .error
        .as_ref()
        .map(|e| new::caption(e.clone()).style(theme::text::warning).into());
    match cosign.signed_in {
        // Not signed in: said by the one button that signs in.
        Some(false) => {
            return step(
                head,
                vec![error],
                vec![forward(t!("account-log-in"), Some(Action::LogIn)), back],
            )
        }
        None => return step(head, vec![], vec![back]),
        Some(true) => {}
    }
    if cosign.two_factor_missing {
        return step(
            new::d3(t!("account-owners-two-factor"))
                .style(theme::text::hero)
                .into(),
            vec![Some(sentence(t!("account-owners-two-factor-info")))],
            vec![back],
        );
    }
    let card = rows_card(
        vec![
            (
                t!("refresh-cosign-session"),
                if n == 1 {
                    t!("refresh-tx-back-one")
                } else {
                    t!("refresh-tx-back-many", n = n)
                },
            ),
            (t!("refresh-total"), btc_plain(&panel.total_amount())),
        ],
        Vec::new(),
    );
    match cosign.step {
        CodeStep::Intro => step(
            head,
            vec![
                Some(card),
                Some(
                    Row::new()
                        .push(
                            new::h3_semi(t!("refresh-two-codes", n = n))
                                .style(theme::text::hero)
                                .width(Length::Fill),
                        )
                        .push(button::btn_info_mark(Some(act(Action::Info(Some(
                            Info::WhatWeSend,
                        ))))))
                        .spacing(HSpacing::M)
                        .align_y(Alignment::Center)
                        .into(),
                ),
                error,
            ],
            vec![
                forward(
                    if cosign.busy {
                        t!("refresh-sending")
                    } else {
                        t!("refresh-email-link")
                    },
                    (!cosign.busy).then_some(Action::EmailLink),
                ),
                back,
            ],
        ),
        CodeStep::Email => step(
            head,
            vec![
                Some(card),
                Some(
                    Column::new()
                        .spacing(VSpacing::XS)
                        .push(spend::eyebrow(t!("refresh-step-email")))
                        .push(new::h3_semi(t!("refresh-email-title")).style(theme::text::hero))
                        .into(),
                ),
                Some(sentence(t!("refresh-email-line"))),
                Some(code_field(
                    t!("refresh-email-label"),
                    &cosign.email_code,
                    Action::EmailCode,
                )),
                error,
                Some(
                    button::btn_text_link(
                        t!("refresh-resend"),
                        (!cosign.busy).then_some(act(Action::EmailLink)),
                    )
                    .into(),
                ),
            ],
            vec![back],
        ),
        CodeStep::Authenticator => step(
            head,
            vec![
                Some(card),
                Some(
                    Column::new()
                        .spacing(VSpacing::XS)
                        .push(spend::eyebrow(t!("refresh-step-authenticator")))
                        .push(new::h3_semi(t!("account-mfa-label")).style(theme::text::hero))
                        .into(),
                ),
                Some(sentence(t!("account-mfa-line"))),
                Some(code_field(
                    t!("account-mfa-label"),
                    &cosign.totp,
                    Action::Totp,
                )),
                cosign.busy.then(|| sentence(t!("refresh-sending"))),
                error,
            ],
            vec![back],
        ),
    }
}

/// One coin's row while the refresh waits, is sent, or was sent.
fn coin_states<'a>(rows: Vec<(String, String, Tone)>) -> Element<'a, Message> {
    let mut col = Column::new().spacing(VSpacing::SM);
    for (label, state, tone) in rows {
        col = col.push(
            Row::new()
                .push(new::caption(label).style(theme::text::secondary))
                .push(Space::fill_width())
                .push(status_text(state, tone))
                .align_y(Alignment::Center),
        );
    }
    Container::new(col)
        .padding(CARD_PADDING)
        .width(Length::Fill)
        .style(theme::card::simple)
        .into()
}

fn coin_label(i: usize, amount: &Amount) -> String {
    format!(
        "{} · {}",
        t!("refresh-coin-n", n = i + 1),
        btc_plain(amount)
    )
}

fn requested<'a>(panel: &'a RefreshPanel) -> Element<'a, Message> {
    let requested = &panel.requested;
    // Talia: the refresh's drafts could not be read: said, with a way to
    // try again (decided 2026-12-01).
    if let Some(error) = &panel.waiting_error {
        return step(
            new::d3(t!("refresh-with-us-title"))
                .style(theme::text::hero)
                .into(),
            vec![Some(
                new::caption(error.clone())
                    .style(theme::text::warning)
                    .into(),
            )],
            vec![forward(t!("btn-try-again"), Some(Action::ReadAgain))],
        );
    }
    if let Some(reason) = &requested.rejected {
        return step(
            new::d3(t!("refresh-rejected-title"))
                .style(theme::text::hero)
                .into(),
            vec![Some(sentence(reason.clone()))],
            vec![forward(t!("refresh-done"), Some(Action::Done))],
        );
    }
    let total = requested.requests.len();
    let ready = requested.ready();
    let all_ready = requested.all_ready();
    // Nothing co-signed yet: the sentence under the title says it all.
    let state = if total == 0 || ready == 0 {
        None
    } else if all_ready {
        Some(status_text(t!("refresh-ready-all"), Tone::Positive))
    } else {
        Some(status_text(
            t!("refresh-ready-some", ready = ready, total = total),
            Tone::Caution,
        ))
    };
    let rows = panel
        .legs
        .iter()
        .zip(&requested.requests)
        .enumerate()
        .map(|(i, (leg, request))| {
            let (state, tone) = match request.status {
                ServerStatus::Signed if requested.signed.contains_key(&request.id) => {
                    (t!("refresh-state-cosigned"), Tone::Positive)
                }
                ServerStatus::Rejected => (
                    if request.rejection_reason.is_empty() {
                        t!("refresh-state-rejected")
                    } else {
                        request.rejection_reason.clone()
                    },
                    Tone::Negative,
                ),
                _ => (t!("refresh-state-waiting"), Tone::Quiet),
            };
            (coin_label(i, &leg.amount), state, tone)
        })
        .collect::<Vec<_>>();
    let rows = (!rows.is_empty()).then(|| coin_states(rows));
    let warning = requested
        .warning
        .as_ref()
        .or(requested.error.as_ref())
        .map(|w| new::caption(w.clone()).style(theme::text::warning).into());
    let idle = !requested.cancelling;
    // Talia: signed out, the way on is to log in (decided 2026-12-01).
    let first = if requested.signed_out && !all_ready {
        forward(t!("account-log-in"), Some(Action::LogIn))
    } else {
        forward(
            t!("refresh-all-coins"),
            (all_ready && idle).then_some(Action::RefreshAll),
        )
    };
    step(
        new::d3(t!("refresh-with-us-title"))
            .style(theme::text::hero)
            .into(),
        vec![
            state.map(Element::from),
            (ready == 0 && total > 0).then(|| sentence(t!("refresh-with-us-line", n = total))),
            rows,
            warning,
        ],
        vec![
            first,
            (total > 0)
                .then(|| {
                    beside(
                        t!("refresh-cancel-session"),
                        idle.then_some(Action::CancelSession),
                    )
                })
                .flatten(),
        ],
    )
}

fn sending<'a>(panel: &'a RefreshPanel) -> Element<'a, Message> {
    let n = panel.legs.len();
    let with_us = !panel.requested.requests.is_empty();
    let busy = panel.sending.is_some();
    let done = panel
        .legs
        .iter()
        .filter(|leg| leg.sent || leg.error.is_some())
        .count();
    let rows = busy.then(|| {
        coin_states(
            panel
                .legs
                .iter()
                .enumerate()
                .map(|(i, leg)| {
                    let (state, tone) = if leg.sent {
                        (t!("refresh-state-refreshed"), Tone::Positive)
                    } else if leg.error.is_some() {
                        (t!("refresh-state-failed"), Tone::Negative)
                    } else if panel.sending == Some(i) {
                        (t!("refresh-sending"), Tone::Caution)
                    } else {
                        (t!("refresh-state-waiting"), Tone::Quiet)
                    };
                    (coin_label(i, &leg.amount), state, tone)
                })
                .collect(),
        )
    });
    let label = if busy && with_us {
        t!("refresh-refreshing-n", done = (done + 1).min(n), total = n)
    } else if busy {
        t!("refresh-sending")
    } else {
        t!("refresh-send-all", n = n)
    };
    step(
        title_with_info(t!("refresh-ready-title"), Info::Sending),
        vec![
            (!with_us).then(|| sentence(t!("refresh-own-keys-line"))),
            Some(rows_card(
                vec![
                    (t!("refresh-transactions"), n.to_string()),
                    (
                        t!("refresh-total-refreshed"),
                        btc_plain(&panel.total_amount()),
                    ),
                    (t!("refresh-total-fees"), sats_plain(&panel.total_fee())),
                ],
                Vec::new(),
            )),
            rows,
        ],
        vec![
            forward(label, (!busy).then_some(Action::SendAll)),
            (!busy)
                .then(|| beside(t!("btn-back"), Some(Action::Back)))
                .flatten(),
        ],
    )
}

/// The Sent page of a session (decided 2026-12-30), as after a payment: the
/// tick, what was refreshed and Done, beside its details, the coins that did
/// not go out and the links to follow it by.
fn sent<'a>(
    panel: &'a RefreshPanel,
    ended: &'a SessionSent,
    cache: &'a Cache,
) -> Element<'a, Message> {
    let hidden = amounts_hidden();
    let total = panel.legs.len();
    let sent: Vec<_> = panel
        .legs
        .iter()
        .enumerate()
        .filter(|(_, leg)| leg.sent)
        .collect();
    let count = sent.len();
    let moved: Amount = sent.iter().map(|(_, leg)| leg.amount).sum();
    let fees: Amount = sent.iter().map(|(_, leg)| leg.fee).sum();
    let fiat = fiat_converter_for_wallet(&panel.wallet, cache)
        .map(|converter| or_hidden_small(converter.convert(moved).to_display_string(), hidden));
    let (title, line, done) = if count == total {
        (
            t!("refresh-sent-title"),
            if total == 1 {
                t!("refresh-sent-one")
            } else {
                t!("refresh-sent-all", total = total)
            },
            forward(t!("refresh-done"), Some(Action::Done)),
        )
    } else {
        let buttons = Column::new()
            .spacing(VSpacing::S)
            .push_maybe(forward(t!("refresh-try-rest"), Some(Action::SendAll)))
            .push_maybe(beside(t!("refresh-done"), Some(Action::Done)));
        (
            t!("refresh-partly-title"),
            t!("refresh-partly-line", sent = count, total = total),
            Some(buttons.into()),
        )
    };
    let which = match sent.as_slice() {
        [(_, leg)] => facts::mono(
            t!("sent-transaction-id"),
            facts::short_txid(&leg.txid.to_string()),
        ),
        _ => facts::text(t!("refresh-transactions"), count),
    };
    let rows = std::iter::once(which)
        .chain(fee_fact(Some(fees), None, None, hidden))
        .collect();
    let card = Column::new()
        .spacing(VSpacing::L)
        .push(facts::card(Some(t!("tx-details")), rows))
        .push_maybe(failures(panel, hidden));
    let coins = sent
        .iter()
        .zip(&ended.urls)
        .map(|((i, leg), url)| sent::Coin {
            name: t!("refresh-coin-n", n = i + 1),
            amount: or_hidden_small(btc_plain(&leg.amount), hidden),
            transaction: facts::short_txid(&leg.txid.to_string()),
            open: Message::OpenUrl(url.clone()),
            copy: Message::Clipboard(url.clone()),
        });
    let track = match (&ended.link, ended.urls.first()) {
        (Some(link), _) => Some(sent::Follow::One(app_view::sent::track(link))),
        (None, Some(url)) => Some(sent::Follow::Each(sent::Tracks {
            title: t!("sent-track"),
            site: site_of(url),
            coins: coins.collect(),
        })),
        (None, None) => None,
    };
    let page = sent::Sent {
        scene: ended.scene,
        title,
        amount: Some(or_hidden(btc_plain(&moved), hidden)),
        fiat,
        line,
        done: done.unwrap_or_else(|| Space::new().into()),
        card: card.into(),
        track,
    };
    let room = Size::new(content_width(cache), content_height(cache));
    sent::page(page, room)
}

/// The coins that did not go out, each with what the network said.
fn failures<'a>(panel: &'a RefreshPanel, hidden: bool) -> Option<Element<'a, Message>> {
    let mut failed = panel
        .legs
        .iter()
        .enumerate()
        .filter(|(_, leg)| !leg.sent)
        .peekable();
    failed.peek()?;
    let title = new::h3_semi(t!("refresh-failures-title")).style(theme::text::hero);
    let coins = failed.fold(
        Column::new().spacing(VSpacing::SM).push(title),
        |col, (i, leg)| {
            let coin = facts::text(
                t!("refresh-coin-n", n = i + 1),
                or_hidden_small(btc_plain(&leg.amount), hidden),
            );
            let said = leg
                .error
                .clone()
                .unwrap_or_else(|| t!("refresh-not-sent-title"));
            col.push(
                Column::new()
                    .spacing(2)
                    .push(facts::rows(vec![coin]))
                    .push(sentence(said)),
            )
        },
    );
    Some(
        Container::new(coins)
            .padding(CardPadding::Soft)
            .width(Length::Fill)
            .style(theme::card::simple)
            .into(),
    )
}

/// Nothing went out: no Sent page and no tick, but what the network said.
fn not_sent<'a>(panel: &'a RefreshPanel) -> Element<'a, Message> {
    let total = panel.legs.len();
    let line = if total == 1 {
        t!("refresh-not-sent-one")
    } else {
        t!("refresh-not-sent-all", total = total)
    };
    step(
        new::d3(t!("refresh-not-sent-title"))
            .style(theme::text::hero)
            .into(),
        vec![Some(sentence(line)), failures(panel, amounts_hidden())],
        vec![
            forward(t!("btn-try-again"), Some(Action::SendAll)),
            beside(t!("refresh-done"), Some(Action::Done)),
        ],
    )
}

// ---------------------------------------------------------------- dialogs

/// Talia: what the device of a refresh shows of it (decided 2026-12-21,
/// the iPhone app's words): each maker shows a refresh its own way. A
/// device not known yet gets words true for every device.
pub(super) fn device_info(brand: Option<Brand>) -> String {
    match brand {
        None => t!("refresh-device-info-text-any"),
        Some(Brand::Jade) => t!("refresh-device-info-text-jade"),
        Some(Brand::Coldcard) => t!("refresh-device-info-text-coldcard"),
        Some(Brand::Krux) => t!("refresh-device-info-text-krux"),
        Some(Brand::BitBox | Brand::Ledger | Brand::Specter) => t!("refresh-device-info-text"),
    }
}

/// Talia: what the device of a refresh must never show, by its maker
/// (decided 2026-12-21, the iPhone app's words): a Jade, a Coldcard and a
/// Krux show the vault's own addresses, so "a full address" would tell
/// their owners to refuse a correct refresh.
pub(super) fn device_warning(brand: Option<Brand>) -> String {
    match brand {
        None => t!("refresh-device-warning"),
        Some(Brand::Jade) => t!("refresh-device-warning-jade"),
        Some(Brand::Coldcard) => t!("refresh-device-warning-coldcard"),
        Some(Brand::Krux) => t!("refresh-device-warning-krux"),
        Some(Brand::BitBox | Brand::Ledger | Brand::Specter) => {
            t!("refresh-device-warning-other")
        }
    }
}

fn info_dialog<'a>(info: Info, brand: Option<Brand>) -> Element<'a, Message> {
    let (title, text) = match info {
        Info::Refresh => (t!("refresh-info-title"), t!("refresh-info-text")),
        Info::Separate => (
            t!("refresh-why-separate-title"),
            t!("refresh-why-separate-text"),
        ),
        Info::Device => (t!("refresh-device-info-title"), device_info(brand)),
        Info::Signatures => (t!("refresh-why-more-title"), t!("refresh-why-more-text")),
        Info::Sending => (t!("refresh-what-now-title"), t!("refresh-what-now-text")),
        Info::WhatWeSend => (
            t!("refresh-what-we-send-title"),
            t!("refresh-what-we-send-text"),
        ),
    };
    dialog::dialog(
        title,
        Some(text),
        vec![dialog::primary(t!("btn-ok"), Some(act(Action::Info(None))))],
    )
}

fn skipped_dialog<'a>(built: &super::Built) -> Element<'a, Message> {
    let body = Column::new()
        .spacing(VSpacing::SM)
        .push(
            new::caption(t!(
                "refresh-skipped-line",
                skipped = built.skipped.len(),
                total = built.total
            ))
            .style(theme::text::secondary),
        )
        .push(skipped_lines(&built.skipped))
        .push(
            new::caption(t!("refresh-skipped-continue", n = built.legs.len()))
                .style(theme::text::secondary),
        );
    dialog::dialog_with_body(
        t!("refresh-skipped-title"),
        Some(body.into()),
        vec![
            dialog::primary(t!("account-continue"), Some(act(Action::ContinueSkipped))),
            dialog::neutral(t!("btn-cancel"), Some(act(Action::CancelSkipped))),
        ],
    )
}

/// The page, with whatever is open over it.
pub fn page<'a>(panel: &'a RefreshPanel, cache: &'a Cache) -> Element<'a, Message> {
    let content: Element<'a, Message> = match panel.phase {
        Phase::Pick => pick(panel, cache),
        Phase::Summary => summary(panel),
        Phase::Sign => sign_page(panel),
        Phase::Choose => choose(panel),
        Phase::Cosign => cosign(panel),
        Phase::Requested => requested(panel),
        Phase::Sending => sending(panel),
        Phase::Sent => match &panel.ended {
            Some(ended) => sent(panel, ended, cache),
            None => not_sent(panel),
        },
    };
    // The Sent page stands in the middle of its room: nothing under it.
    let under = (panel.phase != Phase::Sent || panel.ended.is_none())
        .then(|| Space::with_height(VSpacing::L.pixels() as f32));
    let content = Column::new().push(content).push_maybe(under);
    let page = dashboard(&panel.menu, cache, None, content);

    // One thing at a time over the page.
    let (over, blur): (Option<Element<'a, Message>>, Option<Message>) =
        if let Some(info) = panel.info {
            (
                Some(info_dialog(info, panel.device_brand())),
                Some(act(Action::Info(None))),
            )
        } else if let Some(built) = &panel.skipped {
            (Some(skipped_dialog(built)), None)
        } else if let Some(fee) = panel.fee_ask {
            (
                Some(dialog::dialog(
                    t!("refresh-fee-high", fee = sats_plain(&fee)),
                    None::<String>,
                    vec![
                        dialog::primary(t!("refresh-send-anyway"), Some(act(Action::SendAnyway))),
                        dialog::neutral(t!("btn-cancel"), Some(act(Action::CloseFeeAsk))),
                    ],
                )),
                Some(act(Action::CloseFeeAsk)),
            )
        } else if panel.requested.ask_cancel {
            let some_signed = panel.requested.ready() > 0;
            (
                Some(dialog::dialog(
                    if some_signed {
                        t!("refresh-cancel-signed-title")
                    } else {
                        t!("refresh-cancel-title")
                    },
                    (!some_signed).then(|| t!("refresh-cancel-line")),
                    vec![
                        dialog::destructive(
                            t!("refresh-cancel-confirm"),
                            Some(act(Action::ConfirmCancelSession)),
                        ),
                        dialog::neutral(t!("refresh-keep"), Some(act(Action::KeepSession))),
                    ],
                )),
                Some(act(Action::KeepSession)),
            )
        } else if panel.phase == Phase::Sign {
            let busy = panel
                .sign
                .as_ref()
                .is_some_and(|step| step.checking || !step.signing.is_empty());
            let renaming = panel
                .sign
                .as_ref()
                .is_some_and(|step| step.rename.is_some());
            (
                sign_window(panel),
                if renaming {
                    // A click beside "Rename this key?" keeps the name.
                    Some(Message::Device(app_view::DeviceMessage::KeepName))
                } else {
                    (!busy).then_some(Message::Spend(app_view::SpendTxMessage::Cancel))
                },
            )
        } else {
            (None, None)
        };
    match over {
        Some(over) => Modal::new(page, over).on_blur(blur).into(),
        None => page,
    }
}
