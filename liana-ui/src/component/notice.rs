//! Talia: the gold-framed notice of the iPhone app's home screen, as one
//! component, so every notice is the same container (decided 2026-11-30).
//!
//! An icon on the left, one sentence, then either buttons or, when the whole
//! notice can be clicked, a chevron. Use it for anything the user should know
//! but that is not an error: a recovery path opening, a rescan worth doing.
//! Errors keep the red warning card.
use std::fmt::Display;

use iced::{widget::row, Alignment, Length};

use crate::{
    component::text::new,
    icon,
    spacing::HSpacing,
    theme,
    widget::{Button, Container, Element, Text},
};

const ICON_SIZE: u32 = 20;
const PADDING: [u16; 2] = [12 /* Top/Bottom */, 16 /* Left/Right */];

/// The clock of a notice about time: a recovery path that opens later.
pub fn clock<'a>() -> Text<'a> {
    icon::clock_icon()
}

/// The triangle of a notice that asks for attention now.
pub fn warning<'a>() -> Text<'a> {
    icon::warning_icon()
}

/// The gold notice. `trailing` holds its buttons, if it has any. `on_press`
/// makes the whole notice clickable and adds the chevron.
pub fn banner<'a, M: Clone + 'a>(
    icon: Text<'a>,
    body: impl Display,
    trailing: Option<Element<'a, M>>,
    on_press: Option<M>,
) -> Element<'a, M> {
    let chevron = on_press.is_some().then(|| {
        icon::chevron_right()
            .size(ICON_SIZE)
            .style(theme::text::secondary)
    });
    let content = row![
        icon.size(ICON_SIZE).style(theme::text::warning),
        new::caption(body)
            .style(theme::text::hero)
            .width(Length::Fill),
        trailing,
        chevron,
    ]
    .spacing(HSpacing::ML)
    .align_y(Alignment::Center)
    .width(Length::Fill);
    let banner = Container::new(content)
        .padding(PADDING)
        .width(Length::Fill)
        .style(theme::card::notice);
    match on_press {
        Some(msg) => Button::new(banner)
            .padding(0)
            .width(Length::Fill)
            .style(theme::button::bare)
            .on_press(msg)
            .into(),
        None => banner.into(),
    }
}
