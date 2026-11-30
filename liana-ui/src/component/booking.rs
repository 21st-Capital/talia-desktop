//! Talia: the pieces of the iPhone app's booking sheet (decided 2026-11-30),
//! for booking a meeting with 21st Capital: a day card (the short weekday,
//! the day's number, the short month), a time chip, and the grid both sit
//! in. The dialog around them is the shared `dialog`.
//!
//! ```ignore
//! booking::grid(days.iter().map(|d| booking::day_card(wd, n, mon, msg).into()).collect(), 7)
//! booking::time_chip("02:30 PM", chosen, msg)
//! ```
use iced::{alignment::Horizontal, widget::column, Alignment, Length};

use crate::{
    component::text::new,
    spacing::{HSpacing, VSpacing},
    theme,
    widget::{Button, Column, Container, Element, Row},
};

/// A day card's width.
const DAY_WIDTH: f32 = 64.0;
/// A time chip's width: "02:30 PM" with room.
const TIME_WIDTH: f32 = 112.0;

/// One free day: "Mon", "7", "Dec".
pub fn day_card<'a, M: Clone + 'a>(
    weekday: String,
    day: String,
    month: String,
    on_press: M,
) -> Button<'a, M> {
    let face = column![
        new::small_caption(weekday).style(theme::text::secondary),
        new::h3_semi(day).style(theme::text::hero),
        new::small_caption(month).style(theme::text::secondary),
    ]
    .spacing(2)
    .align_x(Alignment::Center);
    Button::new(Container::new(face).center_x(Length::Fill))
        .padding([10, 4])
        .width(DAY_WIDTH)
        .style(theme::button::tertiary)
        .on_press(on_press)
}

/// One free time; the chosen one is filled.
pub fn time_chip<'a, M: Clone + 'a>(label: String, chosen: bool, on_press: M) -> Button<'a, M> {
    let face = new::button_text(label)
        .align_x(Horizontal::Center)
        .width(Length::Fill);
    Button::new(face)
        .padding([10, 8])
        .width(TIME_WIDTH)
        .style(if chosen {
            theme::button::secondary
        } else {
            theme::button::tertiary
        })
        .on_press(on_press)
}

/// Cards in rows of `per_row`.
pub fn grid<'a, M: 'a>(items: Vec<Element<'a, M>>, per_row: usize) -> Element<'a, M> {
    let mut rows = Column::new().spacing(VSpacing::S);
    let mut current = Row::new().spacing(HSpacing::S);
    let mut count = 0;
    for item in items {
        current = current.push(item);
        count += 1;
        if count == per_row.max(1) {
            rows = rows.push(current);
            current = Row::new().spacing(HSpacing::S);
            count = 0;
        }
    }
    if count > 0 {
        rows = rows.push(current);
    }
    rows.into()
}
