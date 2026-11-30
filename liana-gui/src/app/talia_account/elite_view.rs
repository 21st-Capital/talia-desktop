//! Elite Services' pages and dialogs (decided 2026-11-30), drawn from
//! liana-ui's shared pieces as the rest of the account is: the phone's menu
//! row, its dialog, the fields and the page buttons, and the booking pieces
//! (`component::booking`).

use chrono::{DateTime, Datelike, Local, NaiveDate, Timelike, Utc};
use iced::{
    widget::{column, row, Space},
    Alignment, Length,
};
use liana_ui::{
    component::{
        badge::Tile,
        booking as parts,
        button::{self, EntryWidth},
        card, dialog, form,
        list::{entry_titled, list_entry_row_static},
        panels::spend::eyebrow,
        pick_list,
        text::new,
        tooltip::{help_text, tooltip_custom},
    },
    icon,
    spacing::{HSpacing, VSpacing},
    theme,
    widget::{modal::Modal, Column, Container, Element, SpaceExt},
};

use super::{
    booking::time_zone,
    elite::{self, HolderState, Slot, VaultLimits},
    elite_page::{
        limit_choices, BookingAction, BookingPhase, BookingState, CodeStep, EliteAction,
        LimitChoice, LimitEdit, LimitField, LimitsAction, LimitsState, Notice, OwnersAction,
        OwnersState,
    },
    Account, Action, Load, PageKind,
};
use crate::app::{
    cache::Cache,
    menu::Menu,
    view::{dashboard, Message},
};

fn act(action: EliteAction) -> Message {
    Message::TaliaAccount(Action::Elite(action))
}

fn limits_msg(a: LimitsAction) -> Message {
    act(EliteAction::Limits(a))
}

fn owners_msg(a: OwnersAction) -> Message {
    act(EliteAction::Owners(a))
}

fn booking_msg(a: BookingAction) -> Message {
    act(EliteAction::Booking(a))
}

fn open(kind: PageKind) -> Message {
    Message::TaliaAccount(Action::Open(kind))
}

// --------------------------------------------------------------- dates

fn weekday_short(n: u32) -> String {
    match n {
        0 => t!("account-weekday-short-0"),
        1 => t!("account-weekday-short-1"),
        2 => t!("account-weekday-short-2"),
        3 => t!("account-weekday-short-3"),
        4 => t!("account-weekday-short-4"),
        5 => t!("account-weekday-short-5"),
        _ => t!("account-weekday-short-6"),
    }
}

fn weekday_long(n: u32) -> String {
    match n {
        0 => t!("account-weekday-long-0"),
        1 => t!("account-weekday-long-1"),
        2 => t!("account-weekday-long-2"),
        3 => t!("account-weekday-long-3"),
        4 => t!("account-weekday-long-4"),
        5 => t!("account-weekday-long-5"),
        _ => t!("account-weekday-long-6"),
    }
}

fn month_short(n: u32) -> String {
    match n {
        1 => t!("account-month-short-1"),
        2 => t!("account-month-short-2"),
        3 => t!("account-month-short-3"),
        4 => t!("account-month-short-4"),
        5 => t!("account-month-short-5"),
        6 => t!("account-month-short-6"),
        7 => t!("account-month-short-7"),
        8 => t!("account-month-short-8"),
        9 => t!("account-month-short-9"),
        10 => t!("account-month-short-10"),
        11 => t!("account-month-short-11"),
        _ => t!("account-month-short-12"),
    }
}

fn month_long(n: u32) -> String {
    match n {
        1 => t!("date-month-1"),
        2 => t!("date-month-2"),
        3 => t!("date-month-3"),
        4 => t!("date-month-4"),
        5 => t!("date-month-5"),
        6 => t!("date-month-6"),
        7 => t!("date-month-7"),
        8 => t!("date-month-8"),
        9 => t!("date-month-9"),
        10 => t!("date-month-10"),
        11 => t!("date-month-11"),
        _ => t!("date-month-12"),
    }
}

fn clock(at: DateTime<Local>) -> String {
    format!("{:02}:{:02}", at.hour(), at.minute())
}

/// "1 Dec, 10:00" (German "1. Dez., 10:00"), in local time: when a raised
/// limit applies.
pub fn when(at: DateTime<Utc>) -> String {
    let at = at.with_timezone(&Local);
    t!(
        "account-when-short",
        day = at.day().to_string(),
        month = month_short(at.month()),
        time = clock(at)
    )
}

/// "Friday, 3 October at 14:30" (German "Freitag, 3. Oktober um 14:30"):
/// when a meeting is.
pub fn meeting_when(at: DateTime<Utc>) -> String {
    let at = at.with_timezone(&Local);
    t!(
        "account-when-long",
        weekday = weekday_long(at.weekday().num_days_from_sunday()),
        day = at.day().to_string(),
        month = month_long(at.month()),
        time = clock(at)
    )
}

// --------------------------------------------------------------- frame

/// A page under Elite Services: Settings, Elite Services, the page.
fn framed<'a>(
    cache: &'a Cache,
    kind: PageKind,
    body: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    let chevron = || icon::chevron_right().size(30);
    let mut head =
        row![button::breadcrumb(t!("menu-settings")).on_press(Message::Menu(Menu::Settings))]
            .spacing(HSpacing::M)
            .align_y(Alignment::Center);
    if kind != PageKind::Elite {
        head = head
            .push(chevron())
            .push(button::breadcrumb(PageKind::Elite.title()).on_press(open(PageKind::Elite)));
    }
    let head = head
        .push(chevron())
        .push(button::breadcrumb(kind.title()).on_press(open(kind)));
    // Fills the page column, as Settings does (decided 2026-11-30).
    let content = column![head, Container::new(body).width(Length::Fill)].spacing(VSpacing::L);
    dashboard(&Menu::Settings, cache, None, content)
}

fn row_entry(tile: Tile, title: String, line: String, msg: Message) -> Element<'static, Message> {
    entry_titled(tile, title, Some(line), EntryWidth::Fill, Some(msg))
}

fn row_static(tile: Tile, title: String, line: String) -> Element<'static, Message> {
    let body = column![
        new::h3_semi(title).style(theme::text::hero),
        new::caption(line).style(theme::text::secondary),
    ]
    .spacing(2)
    .width(Length::Fill);
    list_entry_row_static(
        Some(liana_ui::component::badge::tile(tile).into()),
        body,
        None,
        EntryWidth::Fill,
    )
}

fn quiet<'a>(line: String) -> Element<'a, Message> {
    new::caption(line).style(theme::text::secondary).into()
}

fn line<'a>(text: String) -> Element<'a, Message> {
    new::caption(text).style(theme::text::primary).into()
}

fn failed<'a>(message: &str) -> Element<'a, Message> {
    column![
        new::caption(message.to_string()).style(theme::text::warning),
        button::btn_forward(
            t!("account-try-again"),
            Some(Message::TaliaAccount(Action::Retry))
        ),
    ]
    .spacing(VSpacing::M)
    .into()
}

fn notice_dialog<'a>(notice: &Notice, close: Message) -> Element<'a, Message> {
    let ok = vec![dialog::primary(t!("btn-ok"), Some(close))];
    match &notice.info {
        Some(info) => dialog::dialog_with_info(notice.title.clone(), info.clone(), None, ok),
        None => dialog::dialog(notice.title.clone(), None::<String>, ok),
    }
}

// --------------------------------------------------------------- the page

/// Elite Services: the services this client has, each a row.
pub fn elite_page<'a>(cache: &'a Cache, account: &'a Account) -> Element<'a, Message> {
    let limits = row_entry(
        Tile::KeyExternal,
        t!("account-elite-limits"),
        t!("account-elite-limits-line"),
        open(PageKind::Limits),
    );
    let owners = account.elite.own_plan_slots.then(|| {
        row_entry(
            Tile::Account,
            t!("account-elite-owners"),
            t!("account-elite-owners-line"),
            open(PageKind::Owners),
        )
    });
    let meeting = account
        .elite
        .meeting
        .as_ref()
        .map(|_| match account.meeting_booked() {
            Some(at) => row_static(
                Tile::Layer,
                t!("account-elite-meeting"),
                t!("account-meeting-booked-for", when = meeting_when(at)),
            ),
            None => row_entry(
                Tile::Layer,
                t!("account-elite-meeting"),
                t!("account-elite-meeting-line"),
                act(EliteAction::OpenMeeting),
            ),
        });
    let content = framed(
        cache,
        PageKind::Elite,
        column![limits, owners, meeting].spacing(VSpacing::M),
    );
    with_booking(account, content)
}

/// The booking dialog over a page, while one is open.
pub fn with_booking<'a>(account: &'a Account, page: Element<'a, Message>) -> Element<'a, Message> {
    match &account.booking {
        Some(b) => {
            let blur = (!b.busy).then(|| booking_msg(BookingAction::Close));
            Modal::new(page, booking_dialog(b)).on_blur(blur).into()
        }
        None => page,
    }
}

// --------------------------------------------------------------- limits

fn vault_title(vault: &VaultLimits, account: &Account) -> String {
    let local = account
        .local_vault
        .as_ref()
        .filter(|l| l.account == vault.account && l.network == vault.network)
        .map(|l| l.name.clone());
    let name =
        local.unwrap_or_else(|| t!("account-plan-vault", n = vault.vault_number.to_string()));
    if elite::is_test_network(&vault.network) {
        t!("account-test-network", name = name)
    } else {
        name
    }
}

fn limit_words(amount: &str) -> String {
    elite::limit_text(amount).unwrap_or_else(|| t!("account-limits-none-lower"))
}

fn limit_lines<'a>(set: &elite::LimitSet) -> [Element<'a, Message>; 2] {
    [
        line(t!(
            "account-limits-monthly",
            limit = limit_words(&set.monthly)
        )),
        line(t!(
            "account-limits-yearly",
            limit = limit_words(&set.yearly)
        )),
    ]
}

fn limit_field<'a>(
    label: String,
    field: &LimitField,
    on_choice: fn(LimitChoice) -> LimitsAction,
    on_typed: fn(String) -> LimitsAction,
) -> Element<'a, Message> {
    let picker = pick_list::field_pick_list(limit_choices(), Some(field.choice()), move |c| {
        limits_msg(on_choice(c))
    });
    let typed = field.typing.then(|| {
        column![
            new::caption(t!("account-limits-amount-in", unit = elite::LIMIT_UNIT))
                .style(theme::text::secondary),
            form::Form::new(
                t!("account-limits-example"),
                &form::Value {
                    value: field.value.clone(),
                    warning: None,
                    valid: true,
                },
                move |s| limits_msg(on_typed(s)),
            ),
        ]
        .spacing(VSpacing::S)
    });
    column![
        new::caption(label).style(theme::text::secondary),
        picker,
        typed
    ]
    .spacing(VSpacing::S)
    .into()
}

fn limits_editor<'a>(edit: &LimitEdit, busy: bool) -> Element<'a, Message> {
    let problem: Option<Element<'a, Message>> = edit.contradicts().then(|| {
        new::caption(t!("account-limits-order"))
            .style(theme::text::error)
            .into()
    });
    let save = button::btn_forward(
        if busy {
            t!("account-limits-sending-code")
        } else {
            t!("btn-save")
        },
        (!busy && !edit.contradicts()).then(|| limits_msg(LimitsAction::Save)),
    );
    let cancel = button::btn_beside_forward(
        t!("btn-cancel"),
        (!busy).then(|| limits_msg(LimitsAction::CancelEdit)),
    );
    column![
        limit_field(
            t!("account-limits-monthly-label"),
            &edit.monthly,
            LimitsAction::Monthly,
            LimitsAction::MonthlyTyped
        ),
        limit_field(
            t!("account-limits-yearly-label"),
            &edit.yearly,
            LimitsAction::Yearly,
            LimitsAction::YearlyTyped
        ),
        problem,
        column![save, cancel].spacing(VSpacing::S),
    ]
    .spacing(VSpacing::M)
    .into()
}

fn limit_card<'a>(
    vault: &VaultLimits,
    state: &'a LimitsState,
    account: &Account,
) -> Element<'a, Message> {
    let title = new::h3_semi(vault_title(vault, account)).style(theme::text::hero);
    let editing = state
        .edit
        .as_ref()
        .filter(|e| e.account == vault.account && e.network == vault.network);
    let body: Element<'a, Message> = match editing {
        Some(edit) => limits_editor(edit, state.busy),
        None => {
            let [monthly, yearly] = limit_lines(&vault.limits);
            let pending = vault.pending.as_ref().map(|p| {
                let [m, y] = limit_lines(&p.limits);
                card::simple(
                    column![
                        new::caption(t!("account-limits-from", when = when(p.effective_at)))
                            .style(theme::text::warning),
                        m,
                        y,
                        button::btn_beside_forward(
                            t!("account-limits-cancel-change"),
                            (!state.busy).then(|| limits_msg(LimitsAction::CancelPending(
                                vault.account,
                                vault.network.clone()
                            ))),
                        ),
                    ]
                    .spacing(VSpacing::XS),
                )
                .width(Length::Fill)
            });
            let change = button::btn_beside_forward(
                t!("account-limits-change"),
                // As on the phone: another card's Change moves the editor.
                (!state.busy)
                    .then(|| limits_msg(LimitsAction::Edit(vault.account, vault.network.clone()))),
            );
            column![monthly, yearly, pending, change]
                .spacing(VSpacing::S)
                .into()
        }
    };
    card::simple(column![title, body].spacing(VSpacing::S))
        .width(Length::Fill)
        .into()
}

/// Co-signing limits: one card per vault of our records, its two limits,
/// a raise that waits and "Change".
pub fn limits_page<'a>(
    cache: &'a Cache,
    account: &'a Account,
    state: &'a LimitsState,
) -> Element<'a, Message> {
    let intro = quiet(t!("account-limits-intro"));
    let body: Element<'a, Message> = match &state.load {
        Load::Loading => quiet(t!("account-limits-loading")),
        Load::Failed(m) => failed(m),
        Load::Ready(page) if !page.elite => card::simple(quiet(t!("account-limits-elite-only")))
            .width(Length::Fill)
            .into(),
        Load::Ready(page) if page.vaults.is_empty() => {
            card::simple(quiet(t!("account-limits-no-vault")))
                .width(Length::Fill)
                .into()
        }
        Load::Ready(page) => page
            .vaults
            .iter()
            .fold(Column::new().spacing(VSpacing::M), |col, v| {
                col.push(limit_card(v, state, account))
            })
            .into(),
    };
    let content = framed(
        cache,
        PageKind::Limits,
        column![intro, body].spacing(VSpacing::L),
    );
    if let Some(step) = state.step {
        let blur = (!state.busy).then(|| limits_msg(LimitsAction::CancelCodes));
        let email = account
            .signed_in()
            .map(|w| w.email.clone())
            .unwrap_or_default();
        return Modal::new(content, code_dialog(step, state, email))
            .on_blur(blur)
            .into();
    }
    if let Some(notice) = &state.notice {
        return Modal::new(
            content,
            notice_dialog(notice, limits_msg(LimitsAction::CloseNotice)),
        )
        .on_blur(Some(limits_msg(LimitsAction::CloseNotice)))
        .into();
    }
    content
}

fn code_value(code: &str) -> form::Value<String> {
    form::Value {
        value: code.to_string(),
        warning: None,
        valid: true,
    }
}

/// The two codes a change asks for, each a step of its own: the code we
/// emailed, then the authenticator's. Six digits move on by themselves.
fn code_dialog<'a>(step: CodeStep, state: &'a LimitsState, email: String) -> Element<'a, Message> {
    let error: Option<Element<'a, Message>> = state
        .code_error
        .as_ref()
        .map(|e| new::caption(e.clone()).style(theme::text::error).into());
    match step {
        CodeStep::Email => {
            let sent_to = if email.is_empty() {
                t!("account-limits-code-sent")
            } else {
                t!("account-code-sent-to", email = email)
            };
            let field = form::Form::new("123456", &code_value(&state.email_code), |s| {
                limits_msg(LimitsAction::EmailCode(s))
            })
            .label(t!("account-code-label"));
            let resend = row![
                Space::fill_width(),
                button::btn_text_link(
                    t!("account-limits-new-code"),
                    (!state.busy).then(|| limits_msg(LimitsAction::ResendCode)),
                )
            ];
            let body = column![
                new::caption(sent_to).style(theme::text::secondary),
                field,
                resend,
                error
            ]
            .spacing(VSpacing::S);
            dialog::dialog_with_body(
                t!("account-check-email"),
                Some(body.into()),
                vec![dialog::neutral(
                    t!("btn-cancel"),
                    (!state.busy).then(|| limits_msg(LimitsAction::CancelCodes)),
                )],
            )
        }
        CodeStep::Authenticator => {
            let field = form::Form::new("123456", &code_value(&state.authenticator_code), |s| {
                limits_msg(LimitsAction::AuthenticatorCode(s))
            })
            .label(t!("account-mfa-label"));
            let saving = state.busy.then(|| quiet(t!("account-saving")));
            let body = column![
                new::caption(t!("account-limits-authenticator-line")).style(theme::text::secondary),
                field,
                saving,
                error
            ]
            .spacing(VSpacing::S);
            dialog::dialog_with_body(
                t!("account-mfa-title"),
                Some(body.into()),
                vec![dialog::neutral(
                    t!("account-back"),
                    (!state.busy).then(|| limits_msg(LimitsAction::BackToEmail)),
                )],
            )
        }
    }
}

// --------------------------------------------------------------- owners

fn slot_words(slot: &Slot, n: u64) -> (String, Option<String>) {
    let n = n.to_string();
    match slot {
        Slot::SomeoneElse { name, state } => (
            t!("account-owners-vault-of", n = n, name = name.clone()),
            Some(match state {
                HolderState::Built => t!("account-owners-built"),
                HolderState::SignedIn => t!("account-owners-signed-in"),
                HolderState::NotSignedIn => t!("account-owners-not-signed-in"),
            }),
        ),
        Slot::You { name, built } => {
            let parts: Vec<String> = name
                .iter()
                .cloned()
                .chain(built.then(|| t!("account-owners-built")))
                .collect();
            (
                t!("account-owners-vault-you", n = n),
                (!parts.is_empty()).then(|| parts.join(", ")),
            )
        }
        Slot::NotAssigned => (t!("account-owners-vault-free", n = n), None),
    }
}

/// Vault owners: every vault the payer's plan paid for and who it is for. A
/// free one can be given to someone else, once.
pub fn owners_page<'a>(
    cache: &'a Cache,
    account: &'a Account,
    state: &'a OwnersState,
) -> Element<'a, Message> {
    let intro = quiet(t!("account-owners-intro"));
    let body: Element<'a, Message> = match &state.load {
        None | Some(Load::Loading) => quiet(t!("account-owners-loading")),
        Some(Load::Failed(m)) => failed(m),
        Some(Load::Ready(vaults)) => {
            let heading = row![
                new::h3_semi(t!("account-owners-card")).style(theme::text::hero),
                tooltip_custom(
                    help_text(t!("account-owners-team-only")),
                    icon::tooltip_icon().style(theme::text::secondary),
                    iced::widget::tooltip::Position::Bottom,
                ),
            ]
            .spacing(HSpacing::M)
            .align_y(Alignment::Center);
            let mut rows = Column::new().spacing(VSpacing::M).push(heading);
            if vaults.is_empty() {
                rows = rows.push(quiet(t!("account-owners-no-slots")));
            }
            for v in vaults {
                let local = account
                    .local_vault
                    .as_ref()
                    .filter(|l| v.account == Some(l.account) && l.network == "mainnet")
                    .map(|l| l.name.as_str());
                let slot = elite::slot_of(v, local);
                let (title, sub) = slot_words(&slot, v.vault_number);
                let mut block = Column::new()
                    .spacing(VSpacing::XS)
                    .push(new::caption(title).style(theme::text::primary));
                if let Some(sub) = sub {
                    block = block.push(new::caption(sub).style(theme::text::secondary));
                }
                if slot == Slot::NotAssigned {
                    if state.assigning == Some(v.vault_number) {
                        let field =
                            form::Form::new("name@example.com", &code_value(&state.email), |s| {
                                owners_msg(OwnersAction::Email(s))
                            })
                            .label(t!("account-owners-their-email"))
                            .on_submit(owners_msg(OwnersAction::Ask));
                        let ready = elite::email_looks_valid(&state.email) && !state.busy;
                        block = block.push(
                            column![
                                field,
                                button::btn_forward(
                                    t!("account-owners-assign"),
                                    ready.then(|| owners_msg(OwnersAction::Ask)),
                                ),
                                button::btn_beside_forward(
                                    t!("btn-cancel"),
                                    (!state.busy).then(|| owners_msg(OwnersAction::Cancel)),
                                ),
                            ]
                            .spacing(VSpacing::S),
                        );
                    } else {
                        block = block.push(button::btn_beside_forward(
                            t!("account-owners-assign-action"),
                            (!state.busy && state.assigning.is_none())
                                .then(|| owners_msg(OwnersAction::Start(v.vault_number))),
                        ));
                    }
                }
                rows = rows.push(block);
            }
            card::simple(rows).width(Length::Fill).into()
        }
    };
    let content = framed(
        cache,
        PageKind::Owners,
        column![intro, body].spacing(VSpacing::L),
    );
    let close = owners_msg(OwnersAction::CloseDialog);
    let dialog: Option<Element<'a, Message>> = if state.confirm {
        let n = state.assigning.unwrap_or_default().to_string();
        Some(dialog::dialog(
            t!("account-owners-confirm", n = n, email = state.email.trim()),
            None::<String>,
            vec![
                dialog::primary(
                    t!("account-owners-assign"),
                    Some(owners_msg(OwnersAction::Confirm)),
                ),
                dialog::neutral(t!("btn-cancel"), Some(close.clone())),
            ],
        ))
    } else if state.two_factor {
        Some(dialog::dialog_with_info(
            t!("account-owners-two-factor"),
            t!("account-owners-two-factor-info"),
            None,
            vec![
                dialog::primary(
                    t!("account-owners-set-up-two-factor"),
                    Some(owners_msg(OwnersAction::SetUpTwoFactor)),
                ),
                dialog::neutral(t!("btn-cancel"), Some(close.clone())),
            ],
        ))
    } else {
        state
            .notice
            .as_ref()
            .map(|n| notice_dialog(n, close.clone()))
    };
    match dialog {
        Some(d) => Modal::new(content, d).on_blur(Some(close)).into(),
        None => content,
    }
}

// --------------------------------------------------------------- booking

fn day_card<'a>(day: NaiveDate) -> Element<'a, Message> {
    parts::day_card(
        weekday_short(day.weekday().num_days_from_sunday()),
        day.day().to_string(),
        month_short(day.month()),
        booking_msg(BookingAction::Day(day)),
    )
    .into()
}

/// The booking steps in one dialog: a day, a time, then confirm.
pub fn booking_dialog<'a>(b: &'a BookingState) -> Element<'a, Message> {
    let (title, subtitle) = match b.purpose {
        super::elite_page::BookingFor::Setup(_) => {
            (t!("account-elite-meeting"), t!("account-meeting-subtitle"))
        }
        super::elite_page::BookingFor::Support => (
            t!("account-booking-support-title"),
            t!("account-booking-support-line"),
        ),
    };
    let close = (!b.busy).then(|| booking_msg(BookingAction::Close));
    let error: Option<Element<'a, Message>> = b
        .error
        .as_ref()
        .map(|e| new::caption(e.clone()).style(theme::text::error).into());
    let slot_when = b
        .slot
        .as_ref()
        .map(|s| meeting_when(s.start))
        .unwrap_or_default();
    let (body, actions): (Element<'a, Message>, Vec<dialog::Action<Message>>) = match b.phase {
        BookingPhase::Days => {
            let days: Element<'a, Message> = match &b.days {
                None if b.error.is_none() => quiet(t!("account-booking-loading")),
                None => Space::new().into(),
                Some(days) if days.is_empty() => quiet(t!("account-booking-no-days")),
                Some(days) => parts::grid(days.iter().map(|d| day_card(*d)).collect(), 7),
            };
            (
                column![eyebrow(t!("account-booking-pick-day")), days]
                    .spacing(VSpacing::S)
                    .into(),
                vec![dialog::neutral(t!("btn-cancel"), close)],
            )
        }
        BookingPhase::Times => {
            let zone = time_zone().replace('_', " ");
            let times: Element<'a, Message> = match &b.times {
                None if b.error.is_none() => quiet(t!("account-booking-loading")),
                None => Space::new().into(),
                Some(times) if times.is_empty() => quiet(t!("account-booking-day-full")),
                Some(times) => parts::grid(
                    times
                        .iter()
                        .enumerate()
                        .map(|(i, s)| {
                            parts::time_chip(
                                s.display.clone(),
                                b.slot.as_ref() == Some(s),
                                booking_msg(BookingAction::Time(i)),
                            )
                            .into()
                        })
                        .collect(),
                    4,
                ),
            };
            (
                column![eyebrow(t!("account-booking-pick-time", zone = zone)), times]
                    .spacing(VSpacing::S)
                    .into(),
                vec![
                    dialog::neutral(t!("account-back"), Some(booking_msg(BookingAction::Back))),
                    dialog::neutral(t!("btn-cancel"), close),
                ],
            )
        }
        BookingPhase::Confirm => (
            column![
                eyebrow(t!("account-booking-confirm")),
                new::h3_semi(slot_when.clone()).style(theme::text::hero),
                quiet(t!(
                    "account-booking-as",
                    first = b.first_name.clone(),
                    last = b.last_name.clone(),
                    email = b.email.clone()
                )),
            ]
            .spacing(VSpacing::S)
            .into(),
            vec![
                dialog::primary(
                    if b.busy {
                        t!("account-booking-booking")
                    } else {
                        t!("account-booking-book")
                    },
                    (!b.busy).then(|| booking_msg(BookingAction::Book)),
                ),
                dialog::neutral(
                    t!("account-back"),
                    (!b.busy).then(|| booking_msg(BookingAction::Back)),
                ),
                dialog::neutral(t!("btn-cancel"), close),
            ],
        ),
        BookingPhase::Booked => (
            quiet(t!(
                "account-booking-booked-line",
                date = slot_when.clone(),
                email = b.email.clone()
            )),
            vec![dialog::primary(
                t!("account-done"),
                Some(booking_msg(BookingAction::Close)),
            )],
        ),
    };
    let head = (b.phase != BookingPhase::Booked).then(|| quiet(subtitle));
    let title = if b.phase == BookingPhase::Booked {
        t!("account-booking-booked")
    } else {
        title
    };
    dialog::dialog_wide(
        title,
        Some(
            column![head, body, error]
                .spacing(VSpacing::M)
                .width(Length::Fill)
                .into(),
        ),
        actions,
    )
}

/// The line under Support's meeting row once one is booked here.
pub fn support_booked<'a>(at: DateTime<Utc>) -> Element<'a, Message> {
    new::caption(t!("account-support-booked", date = meeting_when(at)))
        .style(theme::text::success)
        .into()
}
