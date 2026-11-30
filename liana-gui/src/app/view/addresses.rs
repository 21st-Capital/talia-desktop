use iced::{widget::column, Length};
use liana_ui::{
    component::{empty::empty_state, panels::READING_WIDTH, text::new},
    spacing::VSpacing,
    widget::{Container, Element},
};

use crate::app::{menu::Menu, view::message::Message};

/// Talia: the Addresses page (decided 2026-11-30). Only its frame so far: the
/// title and the line an empty page shows. See app/state/addresses.rs.
pub fn addresses_view<'a>() -> Element<'a, Message> {
    let page = column![
        new::d2(Menu::Addresses.title()),
        empty_state(crate::t!("addresses-empty")),
    ]
    .spacing(VSpacing::XL)
    .max_width(READING_WIDTH);
    Container::new(page).center_x(Length::Fill).into()
}
