//! Talia: the lock screen's look, look B of the three drawn (decided
//! 2026-12-01).
//!
//! The whole page, calm, as the iPhone app's lock: the Talia mark, the
//! vault's name, "Locked", and one control under them. No card. The same
//! view serves the first open, with a way back to the vault list at the top
//! left, and the lock that comes back over the vault, without one.
//!
//! Self-contained: `view` takes what it shows and nothing else, so another
//! look can replace it alone.
use std::time::Duration;

use iced::{
    widget::{column, row, Space},
    Alignment, Length, Padding,
};
use liana_ui::{
    component::{
        button::{self, BtnWidth},
        dialog,
        text::{new, scale},
    },
    icon, image,
    spacing::{HSpacing, VSpacing},
    theme,
    widget::{Button, Column, Container, Element, SpaceExt, TextInput},
};

use super::{
    gate::{FormMessage, Message, NewPassword, Offer, OfferMessage, OfferStep},
    record::NewPasswordProblem,
    Secret,
};
use crate::t;

/// What the lock screen shows.
pub struct Lock<'a> {
    pub name: &'a str,
    pub way: Way<'a>,
    pub problem: Option<Problem>,
    /// "Forgot password?" was pressed.
    pub forgot: bool,
    /// Opened from the vault list: the way back to it stands at the top left.
    pub first_open: bool,
}

pub enum Way<'a> {
    /// `asking`: macOS's prompt is on screen.
    TouchId {
        asking: bool,
    },
    Password {
        value: &'a str,
        checking: bool,
    },
    /// No way in here: the line says why, and the vault list is offered.
    Closed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    Wrong,
    /// Too many wrong passwords: this long before the next.
    Wait(Duration),
    CouldNotCheck,
    /// The vault's settings could not be read.
    Unreadable,
    /// A lock a later version of Talia set.
    Newer,
    /// macOS cannot ask for Touch ID or the Mac's password now.
    NoTouchId,
}

/// The column under the vault's name.
const WIDTH: f32 = 340.0;
/// The top bar's height, kept below too so the middle is the window's.
const BAR: f32 = 44.0;
/// The Touch ID button's side.
const DISC: f32 = 64.0;
/// A field's height: that of the forms (`form::Form`).
const FIELD_HEIGHT: f32 = 40.0;

pub fn view<'a>(lock: Lock<'a>) -> Element<'a, Message> {
    let back: Element<'a, Message> = if lock.first_open {
        button::btn_back_to(t!("launcher-your-vaults"), Some(Message::BackToVaults)).into()
    } else {
        Space::with_height(BAR).into()
    };
    let top = Container::new(back)
        .padding([0, 24])
        .height(BAR)
        .align_y(Alignment::Center)
        .width(Length::Fill);

    let head = column![
        image::liana_green_logo().width(56).height(56),
        Space::with_height(VSpacing::M),
        new::d2(lock.name.to_string()).style(theme::text::hero),
        new::caption(t!("lock-locked")).style(theme::text::secondary),
    ]
    .spacing(VSpacing::XS)
    .align_x(Alignment::Center);

    let control: Element<'a, Message> = match lock.way {
        Way::TouchId { asking } => touch_id(asking),
        Way::Password { value, checking } => {
            password(value, checking, lock.problem, lock.forgot, lock.first_open)
        }
        Way::Closed => closed(lock.problem, lock.first_open),
    };

    let middle = column![head, control]
        .spacing(VSpacing::XXXL)
        .align_x(Alignment::Center);

    Container::new(column![
        top,
        Container::new(middle)
            .center_x(Length::Fill)
            .center_y(Length::Fill),
        Space::with_height(BAR),
    ])
    .width(Length::Fill)
    .height(Length::Fill)
    .style(theme::container::background)
    .into()
}

/// The round white button with the fingerprint, and what it does under it.
fn touch_id<'a>(asking: bool) -> Element<'a, Message> {
    let disc = Button::new(
        Container::new(icon::fingerprint_icon(30.0))
            .center_x(DISC)
            .center_y(DISC),
    )
    .padding(0)
    .style(|theme, status| {
        // While macOS asks, it stays as it is rather than greying.
        let status = match status {
            iced::widget::button::Status::Disabled => iced::widget::button::Status::Active,
            status => status,
        };
        let mut style = theme::button::primary(theme, status);
        style.border.radius = (DISC / 2.0).into();
        style
    })
    .on_press_maybe((!asking).then_some(Message::TouchId));
    column![
        disc,
        new::caption(t!("lock-unlock-touch-id")).style(theme::text::secondary)
    ]
    .spacing(VSpacing::SM)
    .align_x(Alignment::Center)
    .into()
}

/// A field whose letters are hidden, at the forms' size.
pub(crate) fn secret_field<'a, M: Clone + 'a>(
    placeholder: String,
    value: &str,
    on_input: Option<impl Fn(String) -> M + 'a>,
    on_submit: Option<M>,
    invalid: bool,
) -> TextInput<'a, M> {
    let size = scale::BODY as f32;
    let v = (FIELD_HEIGHT - size * 1.3) / 2.0;
    let input = TextInput::new(placeholder, value)
        .secure(true)
        .size(size)
        .padding(Padding {
            top: v,
            bottom: v,
            left: 10.0,
            right: 10.0,
        })
        .on_input_maybe(on_input)
        .on_submit_maybe(on_submit);
    if invalid {
        input.style(theme::text_input::invalid)
    } else {
        input.style(theme::text_input::form)
    }
}

/// No way in: why, and the vault list. Talia: on the first open the bar's
/// "Your vaults" is the way back, so it is not said twice (decided
/// 2026-12-02).
fn closed<'a>(problem: Option<Problem>, first_open: bool) -> Element<'a, Message> {
    column![
        problem.map(|p| {
            new::caption(problem_text(p))
                .style(theme::text::secondary)
                .align_x(iced::alignment::Horizontal::Center)
        }),
        (!first_open).then(|| {
            button::btn_text_link(t!("launcher-your-vaults"), Some(Message::BackToVaults))
        }),
    ]
    .spacing(VSpacing::SM)
    .align_x(Alignment::Center)
    .width(WIDTH)
    .into()
}

pub(crate) fn problem_text(problem: Problem) -> String {
    match problem {
        Problem::Wrong => t!("lock-wrong-password"),
        Problem::CouldNotCheck => t!("lock-could-not-check"),
        Problem::Unreadable => t!("lock-unreadable"),
        Problem::Newer => t!("lock-newer"),
        Problem::NoTouchId => t!("lock-no-touch-id"),
        Problem::Wait(left) => {
            let seconds = left.as_secs() + u64::from(left.subsec_nanos() > 0);
            if seconds < 60 {
                t!("lock-try-again-seconds", seconds = seconds)
            } else {
                t!("lock-try-again-minutes", minutes = seconds.div_ceil(60))
            }
        }
    }
}

fn password<'a>(
    value: &'a str,
    checking: bool,
    problem: Option<Problem>,
    forgot: bool,
    first_open: bool,
) -> Element<'a, Message> {
    let waiting = matches!(problem, Some(Problem::Wait(_)));
    let open = !waiting && !checking;
    let field = secret_field(
        t!("lock-password"),
        value,
        open.then_some(|s: String| Message::PasswordEdited(Secret::new(s))),
        open.then_some(Message::Unlock),
        matches!(problem, Some(Problem::Wrong)),
    )
    .id(super::password_field());
    let unlock = button::btn_primary(
        None,
        t!("lock-unlock"),
        BtnWidth::Auto,
        open.then_some(Message::Unlock),
    )
    // As tall as the field beside it.
    .height(FIELD_HEIGHT);

    let red_line = problem.map(|p| new::caption(problem_text(p)).style(theme::text::error));
    let forgot: Element<'a, Message> = if forgot {
        // Talia: the way out of a forgotten password is the vault's backup
        // (decided 2026-12-01); the Mac's password does not open it.
        column![
            new::caption(t!("lock-forgot-line"))
                .style(theme::text::secondary)
                .align_x(iced::alignment::Horizontal::Center),
            (!first_open).then(|| {
                button::btn_text_link(t!("launcher-your-vaults"), Some(Message::BackToVaults))
            }),
        ]
        .spacing(VSpacing::SM)
        .align_x(Alignment::Center)
        .into()
    } else {
        button::btn_text_link(t!("lock-forgot-password"), Some(Message::Forgot)).into()
    };

    Column::new()
        .push(
            row![field, unlock]
                .spacing(HSpacing::S)
                .align_y(Alignment::Center),
        )
        .push(red_line)
        .push(forgot)
        .spacing(VSpacing::SM)
        .align_x(Alignment::Center)
        .width(WIDTH)
        .into()
}

/// The two fields of a new password, in a dialog.
pub fn new_password_dialog<'a, M: Clone + 'a>(
    form: &'a NewPassword,
    wrap: fn(FormMessage) -> M,
) -> Element<'a, M> {
    let open = !form.saving;
    let problem = form.problem.map(|p| {
        new::caption(match p {
            NewPasswordProblem::TooShort => t!("lock-password-too-short"),
            NewPasswordProblem::NotTheSame => t!("lock-passwords-differ"),
        })
        .style(theme::text::error)
    });
    let first = secret_field(
        t!("lock-password"),
        form.first.as_str(),
        open.then_some(move |s: String| wrap(FormMessage::First(Secret::new(s)))),
        None,
        matches!(form.problem, Some(NewPasswordProblem::TooShort)),
    )
    .id(super::new_password_field());
    let second = secret_field(
        t!("lock-password-again"),
        form.second.as_str(),
        open.then_some(move |s: String| wrap(FormMessage::Second(Secret::new(s)))),
        open.then(|| wrap(FormMessage::Save)),
        matches!(form.problem, Some(NewPasswordProblem::NotTheSame)),
    );
    let body = Column::new()
        .push(first)
        .push(second)
        .push(problem)
        .spacing(VSpacing::S);
    dialog::dialog_with_body(
        t!("lock-set-password"),
        Some(body.into()),
        vec![
            dialog::primary(t!("btn-save"), open.then(|| wrap(FormMessage::Save))),
            dialog::neutral(t!("btn-cancel"), open.then(|| wrap(FormMessage::Cancel))),
        ],
    )
}

/// A dialog over the vault, on the dim the app's dialogs stand on.
pub fn over<'a>(dialog: Element<'a, Message>) -> Element<'a, Message> {
    Container::new(dialog)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .style(|theme: &theme::Theme| iced::widget::container::Style {
            background: Some(theme.colors.glass.scrim.into()),
            ..Default::default()
        })
        .into()
}

/// The offer made once after a vault is set up: a title and the ways to
/// lock it.
pub fn offer(offer: &Offer) -> Option<Element<'_, Message>> {
    match &offer.step {
        OfferStep::Choose => {
            let mut actions = Vec::new();
            if offer.touch_id {
                actions.push(dialog::primary(
                    t!("lock-touch-id"),
                    Some(Message::Offer(OfferMessage::TouchId)),
                ));
            }
            let password = Some(Message::Offer(OfferMessage::Password));
            actions.push(if offer.touch_id {
                dialog::neutral(t!("lock-password"), password)
            } else {
                dialog::primary(t!("lock-password"), password)
            });
            actions.push(dialog::neutral(
                t!("lock-not-now"),
                Some(Message::Offer(OfferMessage::NotNow)),
            ));
            // Talia: a way that did not turn the lock on says so, and the
            // choice stays (decided 2026-12-01).
            let failed = offer.failed.then(|| {
                new::caption(t!("lock-not-turned-on"))
                    .style(theme::text::error)
                    .into()
            });
            Some(dialog::dialog_with_body(
                t!("lock-offer-title"),
                failed,
                actions,
            ))
        }
        // macOS asks on its own; the lock is then saved.
        OfferStep::AskingMac | OfferStep::Saving => None,
        OfferStep::NewPassword(form) => Some(new_password_dialog(form, |m| {
            Message::Offer(OfferMessage::Form(m))
        })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(s: String) -> String {
        s.chars()
            .filter(|c| !matches!(c, '\u{2068}' | '\u{2069}'))
            .collect()
    }

    #[test]
    fn the_wait_is_said_in_seconds_then_minutes() {
        liana_i18n::set_locale(liana_i18n::SupportedLocale::En);
        let line = |d| plain(problem_text(Problem::Wait(d)));
        assert_eq!(line(Duration::from_millis(29_200)), "Try again in 30 s");
        assert_eq!(line(Duration::from_secs(59)), "Try again in 59 s");
        assert_eq!(line(Duration::from_secs(60)), "Try again in 1 min");
        assert_eq!(
            line(Duration::from_secs(14 * 60 + 1)),
            "Try again in 15 min"
        );
        assert_eq!(plain(problem_text(Problem::Wrong)), "Wrong password");
        assert_eq!(
            plain(problem_text(Problem::NoTouchId)),
            "Touch ID is not available on this Mac now."
        );
    }
}
