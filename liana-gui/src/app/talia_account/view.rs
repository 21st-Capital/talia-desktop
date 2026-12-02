//! The 21st Capital account's rows, dialogs and pages in Settings (decided
//! 2026-11-30), drawn from liana-ui's shared pieces: the phone's menu row
//! (`list::entry_titled`), its dialog (`dialog`), the fields (`form::Form`)
//! and the page buttons (`button::btn_forward` and companions).

use chrono::Utc;
use iced::{
    widget::{column, row, Space},
    Alignment, Length,
};
use liana_ui::{
    component::{
        badge::Tile,
        button::{self, EntryWidth},
        card, checkbox, dialog, empty, form,
        list::{entry_titled, list_entry_row_static},
        panels::spend::eyebrow,
        status::{status_text, Tone},
        text::{format_date, new},
        tooltip::{help_text, tooltip_custom},
    },
    icon, image,
    spacing::{HSpacing, VSpacing, PAGE_CARD_GAP},
    theme,
    widget::{modal::Modal, Column, Container, Element, SpaceExt},
};

use super::{
    api::{self, EstateOverview, Membership, Plan},
    elite_page::EliteAction,
    membership::{can_renew, can_upgrade, Confirm, MembershipAction, MembershipPage},
    Account, Action, DeleteAction, DeleteForm, EstateAction, EstatePage, Load, Page, PageKind,
    ProfileAction, ProfileForm, SignInAction, SignInForm, SignInStep, Status,
};
use crate::app::{
    cache::Cache,
    menu::Menu,
    view::{dashboard, Message},
};

fn act(action: Action) -> Message {
    Message::TaliaAccount(action)
}

fn row_entry(
    tile: Tile,
    title: String,
    line: String,
    msg: Option<Message>,
) -> Element<'static, Message> {
    entry_titled(tile, title, Some(line), EntryWidth::Fill, msg)
}

/// A row that leads nowhere: the same shape, no chevron.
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

/// The account's rows at the top of the Settings list, the phone's order and
/// words. Signed out: the one log-in row. Nothing while the store is read.
pub fn section(account: &Account) -> Vec<Element<'static, Message>> {
    let rows = match &account.status {
        Status::Unknown => return Vec::new(),
        Status::SignedOut => {
            let note = account.expired.then(|| {
                new::caption(t!("account-expired"))
                    .style(theme::text::warning)
                    .into()
            });
            let login = row_entry(
                Tile::KeyService,
                t!("account-log-in"),
                t!("account-log-in-line"),
                Some(act(Action::LogIn)),
            );
            let mut rows = vec![login];
            rows.extend(note);
            rows
        }
        Status::SignedIn(who) => {
            let heading = if who.email.is_empty() {
                t!("account-section")
            } else {
                format!("{} \u{b7} {}", t!("account-section"), who.email)
            };
            vec![
                eyebrow(heading).into(),
                row_entry(
                    Tile::Account,
                    t!("account-profile"),
                    t!("account-profile-line"),
                    Some(act(Action::Open(PageKind::Profile))),
                ),
                row_entry(
                    Tile::People,
                    t!("account-estate"),
                    t!("account-estate-line"),
                    Some(act(Action::Open(PageKind::Estate))),
                ),
                // Talia Desktop's own Rescue page.
                row_entry(
                    Tile::Rescue,
                    t!("account-rescue"),
                    t!("account-rescue-line"),
                    Some(Message::Menu(Menu::Recovery)),
                ),
                row_entry(
                    Tile::Star,
                    t!("account-membership"),
                    t!("account-membership-line"),
                    Some(act(Action::Open(PageKind::Membership))),
                ),
                // Elite Services, after the plan as on the phone; its line
                // names what the page holds for this client.
                row_entry(
                    Tile::Elite,
                    t!("account-elite"),
                    super::elite_page::summary(&account.elite, super::german()),
                    Some(act(Action::Open(PageKind::Elite))),
                ),
                row_entry(
                    Tile::Support,
                    t!("account-support"),
                    t!("account-support-line"),
                    Some(act(Action::Open(PageKind::Support))),
                ),
                row_entry(
                    Tile::Delete,
                    t!("account-delete"),
                    t!("account-delete-line"),
                    Some(act(Action::Open(PageKind::Delete))),
                ),
                row_entry(
                    Tile::LogOut,
                    t!("account-log-out"),
                    t!("account-log-out-line"),
                    Some(act(Action::LogOut)),
                ),
            ]
        }
    };
    rows
}

/// The breadcrumb of the account's pages: "Services", then each page of
/// the trail ("Services > Elite Services > Co-signing limits"). Every part
/// goes back to its page.
pub(super) fn crumbs<'a>(trail: &[PageKind]) -> Element<'a, Message> {
    let mut head =
        row![button::breadcrumb(t!("menu-services")).on_press(Message::Menu(Menu::Services))]
            .spacing(HSpacing::M)
            .align_y(Alignment::Center);
    for kind in trail {
        head = head
            .push(button::breadcrumb_chevron())
            .push(button::breadcrumb(kind.title()).on_press(act(Action::Open(*kind))));
    }
    head.into()
}

/// Services, the menu's page for the 21st Capital account (decided
/// 2026-11-30): its title, then the log-in row signed out, or the account's
/// heading and rows signed in, with the sign-in or "Log out?" dialog over it.
pub fn services<'a>(cache: &'a Cache, account: &'a Account) -> Element<'a, Message> {
    let title = row![button::breadcrumb(t!("menu-services"))];
    let content = liana_ui::component::panels::setting::page(title, section(account));
    over_list(account, dashboard(&Menu::Services, cache, None, content))
}

/// The dialog over the Settings list, if one is open: the sign-in steps or
/// "Log out?".
pub fn over_list<'a>(account: &'a Account, list: Element<'a, Message>) -> Element<'a, Message> {
    if let Some(form) = &account.sign_in {
        let blur = (!form.busy).then(|| act(Action::SignIn(SignInAction::Cancel)));
        return Modal::new(list, sign_in_dialog(form)).on_blur(blur).into();
    }
    if account.ask_log_out {
        return Modal::new(list, log_out_dialog())
            .on_blur(Some(act(Action::CloseDialog)))
            .into();
    }
    list
}

/// "Log out?": the title is the question; red logs out.
pub fn log_out_dialog<'a>() -> Element<'a, Message> {
    dialog::dialog(
        t!("account-log-out-title"),
        None::<String>,
        vec![
            dialog::destructive(t!("account-log-out"), Some(act(Action::ConfirmLogOut))),
            dialog::neutral(t!("btn-cancel"), Some(act(Action::CloseDialog))),
        ],
    )
}

fn error_line<'a>(error: &Option<String>) -> Option<Element<'a, Message>> {
    error
        .as_ref()
        .map(|e| new::caption(e.clone()).style(theme::text::error).into())
}

fn val(value: &str) -> form::Value<String> {
    form::Value {
        value: value.to_string(),
        warning: None,
        valid: true,
    }
}

fn sign(action: SignInAction) -> Message {
    act(Action::SignIn(action))
}

/// The sign-in steps, in one dialog: the email, the emailed code, then the
/// authenticator code (or a recovery code) when the account has two-factor.
pub fn sign_in_dialog<'a>(form: &'a SignInForm) -> Element<'a, Message> {
    let cancel = dialog::neutral(
        t!("btn-cancel"),
        (!form.busy).then(|| sign(SignInAction::Cancel)),
    );
    let go = |label: String, ok: bool| {
        dialog::primary(
            label,
            (ok && !form.busy).then(|| sign(SignInAction::Continue)),
        )
    };
    match form.step {
        SignInStep::Email => {
            let field = form::Form::new(t!("account-email-placeholder"), &val(&form.email), |s| {
                sign(SignInAction::Email(s))
            })
            .label(t!("account-email"))
            .on_submit(sign(SignInAction::Continue));
            let body = column![field, error_line(&form.error)].spacing(VSpacing::S);
            let label = if form.busy {
                t!("account-sending-code")
            } else {
                t!("account-continue")
            };
            dialog::dialog_with_info(
                t!("account-sign-in-title"),
                t!("account-sign-in-info"),
                Some(body.into()),
                vec![go(label, form.email_ok()), cancel],
            )
        }
        SignInStep::Code => {
            let sent_to = new::caption(t!("account-code-sent-to", email = form.email.trim()))
                .style(theme::text::secondary);
            let field =
                form::Form::new("123456", &val(&form.code), |s| sign(SignInAction::Code(s)))
                    .label(t!("account-code-label"))
                    .on_submit(sign(SignInAction::Continue));
            let resend = row![
                Space::fill_width(),
                button::btn_text_link(
                    t!("account-resend"),
                    (!form.busy).then(|| sign(SignInAction::Resend)),
                )
            ];
            let body =
                column![sent_to, field, resend, error_line(&form.error)].spacing(VSpacing::S);
            let label = if form.busy {
                t!("account-verifying")
            } else {
                t!("account-continue")
            };
            dialog::dialog_with_body(
                t!("account-check-email"),
                Some(body.into()),
                vec![go(label, form.code_ok()), cancel],
            )
        }
        SignInStep::Authenticator => {
            let (line, label, placeholder, switch) = if form.use_recovery {
                (
                    t!("account-recovery-line"),
                    t!("account-recovery-label"),
                    "xxxx-xxxx",
                    button::btn_text_link(
                        t!("account-use-authenticator"),
                        (!form.busy).then(|| sign(SignInAction::UseRecovery(false))),
                    ),
                )
            } else {
                (
                    t!("account-mfa-line"),
                    t!("account-mfa-label"),
                    "123456",
                    button::btn_text_link(
                        t!("account-use-recovery"),
                        (!form.busy).then(|| sign(SignInAction::UseRecovery(true))),
                    ),
                )
            };
            let field = form::Form::new(placeholder, &val(&form.code), |s| {
                sign(SignInAction::Code(s))
            })
            .label(label)
            .on_submit(sign(SignInAction::Continue));
            let body = column![
                new::caption(line).style(theme::text::secondary),
                field,
                row![Space::fill_width(), switch],
                error_line(&form.error),
            ]
            .spacing(VSpacing::S);
            let label = if form.busy {
                t!("account-verifying")
            } else {
                t!("account-verify-sign-in")
            };
            dialog::dialog_with_info(
                t!("account-mfa-title"),
                t!("account-mfa-info"),
                Some(body.into()),
                vec![go(label, form.code_ok()), cancel],
            )
        }
    }
}

/// A page under Services: the breadcrumb, then the page.
fn framed<'a>(
    cache: &'a Cache,
    kind: PageKind,
    body: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    let head = crumbs(&[kind]);
    // Fills the page column, as Settings does (decided 2026-11-30).
    let content = column![head, Container::new(body).width(Length::Fill)]
        .spacing(liana_ui::spacing::PAGE_TITLE_GAP);
    dashboard(&Menu::Services, cache, None, content)
}

fn quiet<'a>(line: String) -> Element<'a, Message> {
    new::caption(line).style(theme::text::secondary).into()
}

/// A page that could not load: the sentence and Try again.
fn failed<'a>(message: &str) -> Element<'a, Message> {
    column![
        new::caption(message.to_string()).style(theme::text::warning),
        button::btn_forward(t!("account-try-again"), Some(act(Action::Retry))),
    ]
    .spacing(VSpacing::M)
    .into()
}

/// The page an account row opened, with its dialog.
pub fn page<'a>(cache: &'a Cache, account: &'a Account, page: &'a Page) -> Element<'a, Message> {
    match page {
        Page::Profile(load) => framed(cache, PageKind::Profile, profile(load)),
        Page::Support => super::elite_view::with_booking(
            account,
            framed(cache, PageKind::Support, support(account)),
        ),
        Page::Delete(form) => {
            let content = framed(cache, PageKind::Delete, delete(form));
            if form.sent {
                Modal::new(content, deletion_sent()).into()
            } else {
                content
            }
        }
        Page::Membership(m) => {
            let content = framed(cache, PageKind::Membership, membership(m));
            match &m.confirm {
                Some(confirm) => {
                    let close = membership_msg(MembershipAction::CloseDialog);
                    Modal::new(content, upgrade_dialog(confirm, m.busy.is_some()))
                        .on_blur(m.busy.is_none().then_some(close))
                        .into()
                }
                None => content,
            }
        }
        Page::Estate(estate_page) => framed(cache, PageKind::Estate, estate(estate_page)),
        Page::Elite => super::elite_view::elite_page(cache, account),
        Page::Limits(state) => super::elite_view::limits_page(cache, account, state),
        Page::Owners(state) => super::elite_view::owners_page(cache, account, state),
    }
}

fn profile_msg(action: ProfileAction) -> Message {
    act(Action::Profile(action))
}

/// Profile: name, phone and country, as on the phone; the email is the
/// account's and cannot change.
pub fn profile<'a>(load: &'a Load<ProfileForm>) -> Element<'a, Message> {
    let form = match load {
        Load::Loading => return quiet(t!("account-profile-loading")),
        Load::Failed(message) => return failed(message),
        Load::Ready(form) => form,
    };
    // Made-up examples, the same in every language, as on the phone.
    let first = form::Form::new("Sofia", &val(&form.first_name), |s| {
        profile_msg(ProfileAction::FirstName(s))
    })
    .label(t!("account-first-name"));
    let last = form::Form::new("Ramos", &val(&form.last_name), |s| {
        profile_msg(ProfileAction::LastName(s))
    })
    .label(t!("account-last-name"));
    let email = form::Form::new_disabled("", &val(&form.email)).label(t!("account-email-fixed"));
    let phone = form::Form::new("+1 202 555 0100", &val(&form.phone), |s| {
        profile_msg(ProfileAction::Phone(s))
    })
    .label(t!("account-phone"));
    let country_value = form::Value {
        value: form.country.clone(),
        warning: None,
        valid: form.country_ok() || !form.country_picked,
    };
    let country = form::Form::new(t!("account-country-placeholder"), &country_value, |s| {
        profile_msg(ProfileAction::Country(s))
    })
    .label(t!("account-country"));
    let suggestions = form.suggestions();
    let suggestions = (!suggestions.is_empty()).then(|| {
        let list =
            suggestions
                .into_iter()
                .fold(Column::new().spacing(VSpacing::XS), |col, name| {
                    col.push(button::btn_text_link(
                        name.clone(),
                        Some(profile_msg(ProfileAction::PickCountry(name))),
                    ))
                });
        // Talia: a list under its field, not a card inside the card
        // (decided 2026-11-30).
        Container::new(list)
            .padding([0, HSpacing::M.pixels() as u16])
            .width(Length::Fill)
    });
    let fields = card::simple(
        column![
            row![first, last].spacing(HSpacing::M),
            email,
            phone,
            country,
            suggestions,
        ]
        .spacing(VSpacing::M),
    )
    .width(Length::Fill);
    let note = if form.saved {
        Some(
            new::caption(t!("account-saved"))
                .style(theme::text::success)
                .into(),
        )
    } else {
        error_line(&form.error)
    };
    let save = button::btn_forward(
        if form.saving {
            t!("account-saving")
        } else {
            t!("account-save-changes")
        },
        form.can_save().then(|| profile_msg(ProfileAction::Save)),
    );
    column![fields, note, save].spacing(VSpacing::M).into()
}

/// Support: the phone's way to reach a person, a meeting booked on our
/// website, and its note on what 21st Capital can and cannot do.
/// Support, set to the left as every page is, under 21st Capital's own logo
/// (decided 2026-11-30).
pub fn support<'a>(account: &Account) -> Element<'a, Message> {
    let head = column![
        image::twenty_first_capital_logo(SUPPORT_LOGO_HEIGHT),
        Space::with_height(VSpacing::S.pixels()),
        new::h2_semi(t!("account-support-title")).style(theme::text::hero),
        new::caption(t!("account-support-subtitle")).style(theme::text::secondary),
    ]
    .spacing(VSpacing::S);
    // Booked in the app when signed in, as on the phone; otherwise the
    // website's booking page.
    let meeting = row_entry(
        Tile::Phone,
        t!("account-meeting"),
        t!("account-meeting-line"),
        Some(act(Action::Elite(EliteAction::BookSupport))),
    );
    let booked = account
        .support_booked
        .map(super::elite_view::support_booked);
    let footnote = new::caption(t!("account-support-footnote")).style(theme::text::secondary);
    column![
        head,
        Space::with_height(VSpacing::S.pixels()),
        meeting,
        booked,
        footnote
    ]
    .spacing(VSpacing::L)
    .into()
}

/// The logo's height on Support: about the headline's two lines.
const SUPPORT_LOGO_HEIGHT: f32 = 48.0;

fn delete_msg(action: DeleteAction) -> Message {
    act(Action::Delete(action))
}

/// Delete account: nothing is deleted here. We email a link, and the
/// deletion happens only when it is opened.
pub fn delete<'a>(form: &'a DeleteForm) -> Element<'a, Message> {
    let info = tooltip_custom(
        help_text(t!("account-delete-info")),
        icon::tooltip_icon().style(theme::text::secondary),
        iced::widget::tooltip::Position::Bottom,
    );
    let title = row![
        new::h3_semi(t!("account-delete-title")).style(theme::text::hero),
        info,
    ]
    .spacing(HSpacing::M)
    .align_y(Alignment::Center);
    let consent = checkbox::labelled_checkbox(
        new::caption(t!("account-delete-consent")).style(theme::text::secondary),
        form.understood,
        |on| delete_msg(DeleteAction::Understood(on)),
    );
    let send = button::btn_forward(
        if form.sending {
            t!("account-sending")
        } else {
            t!("account-delete-send")
        },
        (form.understood && !form.sending).then(|| delete_msg(DeleteAction::Send)),
    );
    let keep = button::btn_beside_forward(
        t!("account-delete-keep"),
        Some(Message::Menu(Menu::Services)),
    );
    column![
        title,
        quiet(t!("account-delete-body")),
        quiet(t!("account-delete-link")),
        consent,
        error_line(&form.error),
        column![send, keep].spacing(VSpacing::S),
    ]
    .spacing(VSpacing::M)
    .into()
}

/// "Confirmation email sent", what to do next behind the info dot.
pub fn deletion_sent<'a>() -> Element<'a, Message> {
    dialog::dialog_with_info(
        t!("account-delete-sent"),
        t!("account-delete-sent-info"),
        None,
        vec![dialog::primary(
            t!("account-done"),
            Some(delete_msg(DeleteAction::Done)),
        )],
    )
}

/// Membership: each plan's name, the line under it, its status and date,
/// and for the client's own plan its yearly price and how it renews ("Renews"
/// when the card renews it, the Bitcoin note when we email a link), as the
/// iPhone's full app shows them (decided 2026-11-30). Nothing is paid here:
/// the backend lets a client neither start a renewal nor an upgrade, so
/// neither has a button (renewal links and the Elite upgrade link come by
/// email from 21st Capital).
pub fn membership<'a>(page: &'a MembershipPage) -> Element<'a, Message> {
    let plans = match &page.load {
        Load::Loading => return quiet(t!("account-plans-loading")),
        Load::Failed(message) => return failed(message),
        Load::Ready(plans) => plans,
    };
    if plans.is_empty() {
        return empty::empty_state(t!("account-no-plan")).into();
    }
    let now = Utc::now();
    // One button on the page is its forward button; more are each neutral.
    let forward = page.buttons() == 1;
    let cards = plans
        .iter()
        .fold(Column::new().spacing(PAGE_CARD_GAP), |col, plan| {
            col.push(plan_card(plan, now, page, forward))
        });
    let opened = page.opened.as_ref().map(|o| {
        let mut line = if o.upgrade {
            t!("account-upgrade-opened")
        } else {
            t!("account-renewal-opened")
        };
        if o.emailed {
            line = format!("{line} {}", t!("account-link-emailed"));
        }
        new::caption(line).style(theme::text::secondary)
    });
    let error = page.error.as_ref().map(|(message, again)| {
        column![
            new::caption(message.clone()).style(theme::text::error),
            again.as_ref().map(|_| button::btn_beside_forward(
                t!("account-try-again"),
                Some(membership_msg(MembershipAction::TryAgain)),
            )),
        ]
        .spacing(VSpacing::S)
    });
    column![cards, opened, error].spacing(VSpacing::M).into()
}

fn membership_msg(action: MembershipAction) -> Message {
    act(Action::Membership(action))
}

/// "Upgrade to Elite?": the title is the question; the amount due and the
/// credit for unused Premium time are its line, once the offer came.
fn upgrade_dialog<'a>(confirm: &Confirm, busy: bool) -> Element<'a, Message> {
    let dollars = |a: f64| format!("${}", api::price_words(a));
    let line = confirm.offer.as_ref().and_then(|o| {
        let due = o.due_now?;
        Some(match o.credit.filter(|c| *c > 0.0) {
            Some(credit) => t!(
                "account-upgrade-due-credit",
                due = dollars(due),
                credit = dollars(credit)
            ),
            None => t!("account-upgrade-due", due = dollars(due)),
        })
    });
    let ready = confirm.offer.is_some() && !busy;
    dialog::dialog(
        t!("account-upgrade-title"),
        line,
        vec![
            dialog::primary(
                t!("account-continue-browser"),
                ready.then(|| membership_msg(MembershipAction::ConfirmUpgrade)),
            ),
            dialog::neutral(
                t!("btn-cancel"),
                (!busy).then(|| membership_msg(MembershipAction::CloseDialog)),
            ),
        ],
    )
}

fn plan_line(plan: &Plan) -> String {
    if plan.held {
        let mut parts = Vec::new();
        if let Some(n) = plan.vault_number {
            parts.push(t!("account-plan-vault", n = n.to_string()));
        }
        if let Some(who) = plan.payer_name.as_ref().or(plan.held_of.as_ref()) {
            parts.push(t!("account-paid-by", name = who.clone()));
        }
        return parts.join(" \u{b7} ");
    }
    if plan.lifetime {
        return t!("account-lifetime");
    }
    t!("account-your-plan")
}

/// The date under the status: "Renews" for the client's own plan that
/// renews itself, "Until" otherwise, "Ended" once it has.
fn plan_deadline(plan: &Plan, state: Membership) -> Option<String> {
    if plan.lifetime {
        return Some(t!("account-no-end"));
    }
    match state {
        Membership::Ended(at) => Some(t!("account-ended", date = format_date(at))),
        Membership::Inactive => None,
        Membership::Active => {
            let end = plan.end_at?;
            let date = format_date(end);
            Some(if plan.auto_renew && !plan.held {
                t!("account-renews", date = date)
            } else {
                t!("account-until", date = date)
            })
        }
    }
}

/// The plan's icon, as the iPhone app picks it (`billing.planIcon`, decided
/// 2026-11-30): a diamond for three vaults or more, a crown for two, a star
/// for one, else a shield. A lifetime membership counts as two at least.
fn plan_tile(plan: &Plan) -> Tile {
    let limit = api::tier_vault_limit(plan.tier.as_deref(), plan.plan_name.as_deref());
    let limit = if plan.lifetime { limit.max(2) } else { limit };
    match limit {
        3.. => Tile::Diamond,
        2 => Tile::Elite,
        1 => Tile::Star,
        _ => Tile::KeyService,
    }
}

/// The word at the top right: the billing status of the client's own plan,
/// as the iPhone's full app writes it ("Cancelled", "Pending"); whether it
/// runs for a lifetime membership and a plan somebody else pays for.
fn plan_status(plan: &Plan, state: Membership) -> (String, Tone) {
    let runs = |active: bool| {
        if active {
            (t!("account-active"), Tone::Positive)
        } else {
            (t!("account-not-active"), Tone::Quiet)
        }
    };
    if !api::is_billed(plan) {
        return runs(state == Membership::Active);
    }
    match plan.status.to_lowercase().as_str() {
        "active" => (t!("account-active"), Tone::Positive),
        "pending" => (t!("account-status-pending"), Tone::Quiet),
        "cancelled" | "canceled" => (t!("account-status-cancelled"), Tone::Quiet),
        "expired" => (t!("account-status-expired"), Tone::Quiet),
        "failed" => (t!("account-status-failed"), Tone::Negative),
        _ => runs(state == Membership::Active),
    }
}

fn plan_card<'a>(
    plan: &Plan,
    now: chrono::DateTime<Utc>,
    page: &MembershipPage,
    forward: bool,
) -> Element<'a, Message> {
    let state = api::membership_state(plan, now);
    let title = api::plan_title(plan).unwrap_or_else(|| t!("account-plan-fallback"));
    let (status, tone) = plan_status(plan, state);
    // The price and how the plan renews: the client's own plan only, never a
    // lifetime membership or a plan somebody else pays for.
    let billed = api::is_billed(plan);
    let price = plan.amount.filter(|_| billed).map(|a| {
        new::caption(t!("account-price-year", amount = api::price_words(a)))
            .style(theme::text::secondary)
    });
    let bitcoin = (billed && state == Membership::Active && api::paid_with_bitcoin(plan))
        .then(|| new::caption(t!("account-renewal-bitcoin")).style(theme::text::secondary));
    let left = column![
        new::h3_semi(title).style(theme::text::hero),
        new::caption(plan_line(plan)).style(theme::text::secondary),
    ]
    .spacing(2)
    .width(Length::Fill);
    let right = column![
        status_text(status, tone).size(18),
        plan_deadline(plan, state).map(|d| new::caption(d).style(theme::text::secondary)),
    ]
    .spacing(2)
    .align_x(Alignment::End);
    let head = row![
        liana_ui::component::badge::tile(plan_tile(plan)),
        left,
        right
    ]
    .spacing(HSpacing::L)
    .align_y(Alignment::Center);
    // Renew and Upgrade: where the backend offers them, never on a lifetime
    // membership or a plan somebody else pays for. They open our website.
    let busy = page.busy.is_some();
    let button = |label: String, action: MembershipAction| {
        let msg = (!busy).then(|| membership_msg(action));
        if forward {
            button::btn_forward(label, msg)
        } else {
            button::btn_beside_forward(label, msg)
        }
    };
    let renew = can_renew(plan).then(|| {
        button(
            t!("account-renew"),
            MembershipAction::Renew(plan.id.clone()),
        )
    });
    let upgrade = can_upgrade(plan).then(|| {
        button(
            t!("account-upgrade"),
            MembershipAction::Upgrade(plan.id.clone()),
        )
    });
    card::simple(column![head, price, bitcoin, renew, upgrade].spacing(VSpacing::S))
        .width(Length::Fill)
        .into()
}

fn estate_msg(action: EstateAction) -> Message {
    act(Action::Estate(action))
}

/// The Estate Plan: the filed plans to read (saved as a PDF and opened), and
/// the website's form to set one up, filled in from this vault.
pub fn estate<'a>(page: &'a EstatePage) -> Element<'a, Message> {
    let overview = match &page.load {
        Load::Loading => return quiet(t!("account-estate-loading")),
        Load::Failed(message) => return failed(message),
        Load::Ready(overview) => overview,
    };
    let rows = estate_rows(overview, page.saving);
    let rows_empty = rows.is_empty();
    let list: Element<'a, Message> = if rows.is_empty() {
        empty::empty_state(t!("account-estate-empty")).into()
    } else {
        rows.into_iter()
            .fold(Column::new().spacing(PAGE_CARD_GAP), |col, r| col.push(r))
            .into()
    };
    // Talia: on the open vault's network too (decided 2026-12-01).
    let filed_here = overview.vaults.iter().any(|v| {
        v.plan.is_some()
            && super::estate::is_open_vault(estate_row(v), page.this_vault, page.network)
    });
    // Talia: with no vault to write a plan for, nothing offers to set one
    // up (decided 2026-12-01): the line above says to set the vault up first.
    let nothing_to_plan = rows_empty && page.this_vault.is_none();
    let form = if filed_here {
        Some(button::btn_beside_forward(
            t!("account-estate-change"),
            Some(estate_msg(EstateAction::Form(None))),
        ))
    } else if nothing_to_plan {
        None
    } else {
        Some(button::btn_forward(
            t!("account-estate-set-up"),
            Some(estate_msg(EstateAction::Form(None))),
        ))
    };
    column![
        eyebrow(t!("account-estate-plans")),
        list,
        error_line(&page.error),
        Space::with_height(VSpacing::S.pixels()),
        form,
    ]
    .spacing(VSpacing::M)
    .into()
}

/// A row's vault, as the form and the open vault's match take it.
fn estate_row(vault: &super::api::EstateVault) -> super::estate::Row {
    super::estate::Row {
        account: vault.account,
        network: vault.network,
    }
}

fn estate_rows(overview: &EstateOverview, saving: bool) -> Vec<Element<'static, Message>> {
    let mut rows = Vec::new();
    let read = |id: u64, name: String| (!saving).then(|| estate_msg(EstateAction::Read(id, name)));
    if let Some(all) = &overview.all_vaults_plan {
        rows.push(row_entry(
            Tile::People,
            t!("account-estate-all"),
            t!("account-estate-read"),
            read(all.id, t!("account-estate-all")),
        ));
    }
    for vault in &overview.vaults {
        let title = match vault.vault_number {
            Some(n) => t!("account-plan-vault", n = n.to_string()),
            None => t!(
                "account-estate-account",
                account = vault.account.to_string()
            ),
        };
        if let Some(name) = &vault.held_by {
            let line = t!("account-estate-held", name = name.clone());
            rows.push(row_static(Tile::People, title, line));
            continue;
        }
        let (line, msg) = if let Some(plan) = &vault.plan {
            let line = if vault.covered_by_all_plan {
                t!("account-estate-covered")
            } else {
                t!("account-estate-filed")
            };
            (line, read(plan.id, title.clone()))
        } else if vault.can_submit {
            // This row's vault, whichever vault is open (decided 2026-11-30).
            (
                t!("account-estate-none"),
                Some(estate_msg(EstateAction::Form(Some(estate_row(vault))))),
            )
        } else {
            rows.push(row_static(
                Tile::People,
                title,
                t!("account-estate-waiting"),
            ));
            continue;
        };
        rows.push(row_entry(Tile::People, title, line, msg));
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::talia_account::client::Who;

    #[test]
    fn signed_out_is_one_row_and_signed_in_the_phone_menu() {
        let mut account = Account::new();
        assert!(section(&account).is_empty());
        account.status = Status::SignedOut;
        // The log-in row alone.
        assert_eq!(section(&account).len(), 1);
        // With "Please log in again" under it.
        account.expired = true;
        assert_eq!(section(&account).len(), 2);
        account.status = Status::SignedIn(Who::default());
        // The heading and eight rows; the app's own settings are not here.
        assert_eq!(section(&account).len(), 9);
    }
}
