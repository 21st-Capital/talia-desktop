//! Talia: the iPhone app's segmented control (decided 2026-11-30): a raised
//! pill holding two or more choices of equal width, the chosen one filled in
//! the accent green with dark text. Use it for one of a few choices of the
//! same kind (a file type: "PDF" or "CSV"); tabs that change the page's
//! subject keep `tab::tab_header`.
//!
//! ```ignore
//! segmented::segmented(
//!     &[(FileFormat::Pdf, "PDF".to_string()), (FileFormat::Csv, t!("statement-csv"))],
//!     &page.format,
//!     |f| act(Action::Format(*f)),
//! )
//! ```
use std::fmt::Display;

use iced::{
    widget::button::{Status, Style},
    Background, Border, Length,
};

use crate::{
    component::text::new,
    theme::{self, button::BUTTON_RADIUS, Theme},
    widget::{Button, Container, Element, Row},
};

/// The control's width when the page does not give it one.
pub const WIDTH: f32 = 360.0;
const RADIUS: f32 = 12.0;
const SEGMENT_RADIUS: f32 = 8.0;
const PADDING: u16 = 4;
const SEGMENT_PADDING: [u16; 2] = [8 /* Top/Bottom */, 16 /* Left/Right */];

fn segment_style(theme: &Theme, status: Status, active: bool) -> Style {
    let (background, text_color) = if active {
        (Some(theme.colors.text.accent), theme.colors.glass.on_accent)
    } else {
        match status {
            Status::Hovered | Status::Pressed => {
                (Some(theme.colors.glass.surface), theme.colors.text.primary)
            }
            _ => (None, theme.colors.text.secondary),
        }
    };
    Style {
        background: background.map(Background::Color),
        text_color,
        border: Border {
            radius: SEGMENT_RADIUS.into(),
            ..Default::default()
        },
        ..Default::default()
    }
}

pub fn segmented<'a, K: PartialEq, L: Display, M: Clone + 'a>(
    options: &[(K, L)],
    active: &K,
    on_select: impl Fn(&K) -> M,
) -> Element<'a, M> {
    let segments = options.iter().fold(Row::new(), |row, (key, label)| {
        let is_active = key == active;
        let face = Container::new(new::caption_semi(label.to_string()))
            .padding(SEGMENT_PADDING)
            .center_x(Length::Fill);
        row.push(
            Button::new(face)
                .padding(0)
                .width(Length::Fill)
                .style(move |theme, status| segment_style(theme, status, is_active))
                .on_press(on_select(key)),
        )
    });
    Container::new(segments)
        .padding(PADDING)
        .width(Length::Fixed(WIDTH))
        .style(|theme: &Theme| iced::widget::container::Style {
            background: Some(Background::Color(theme.colors.glass.surface_raised)),
            border: Border {
                radius: RADIUS.into(),
                ..Default::default()
            },
            ..Default::default()
        })
        .into()
}

/// Talia: a chosen choice that is a button of its own (a chip, a date
/// picker's day): filled in the accent green like a chosen segment, so it
/// stands out in Light and Dark alike (decided 2026-12-01).
pub fn chosen(theme: &Theme, status: Status) -> Style {
    let mut style = segment_style(theme, status, true);
    style.border = Border {
        radius: BUTTON_RADIUS.into(),
        width: 1.0,
        color: theme.colors.text.accent,
        ..Default::default()
    };
    style
}

/// Talia: one of several choices that wrap onto lines, the iPhone app's
/// chips over the statement's period (decided 2026-12-01). The chosen one is
/// filled like a chosen segment, the others are outlined.
pub fn chip<'a, M: Clone + 'a>(label: impl Display, active: bool, on_press: M) -> Element<'a, M> {
    Button::new(new::caption_semi(label.to_string()))
        .padding(SEGMENT_PADDING)
        .style(move |theme: &Theme, status| {
            if active {
                chosen(theme, status)
            } else {
                theme::button::tertiary(theme, status)
            }
        })
        .on_press(on_press)
        .into()
}
