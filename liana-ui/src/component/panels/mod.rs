pub mod coins;
/// Talia: the two columns of a page something ends on (decided 2026-12-30).
pub mod ending;
pub mod home;
pub mod psbts;
pub mod receive;
pub mod recovery;
pub mod setting;
pub mod spend;
pub mod transactions;
/// Talia: the page a new vault's setup ends on (decided 2026-12-30).
pub mod vault_built;

use std::fmt::Display;

use iced::{widget::row, Alignment, Length};

use crate::{
    component::{button, text::new},
    icon,
    spacing::HSpacing,
    theme,
    widget::Element,
};

#[derive(Debug, Clone, Copy)]
#[repr(u32)]
pub enum ListEntryHeight {
    Standard = 90,
}

impl From<ListEntryHeight> for Length {
    fn from(value: ListEntryHeight) -> Self {
        (value as u32).into()
    }
}

pub const LIST_ENTRY_PADDING: [u16; 2] = [5 /* Top/Bottom */, 10 /* Left/Right */];

pub const FOLDABLE_ENTRY_PADDING: [u16; 2] = [5 /* Top/Bottom */, 20 /* Left/Right */];

/// The head of a page opened over another one: back at the left, then its
/// title.
pub fn page_head<'a, M: Clone + 'a>(title: impl Display, on_back: M) -> Element<'a, M> {
    row![
        button::icon_btn(icon::previous_icon(), Some(on_back)),
        new::d3(title).style(theme::text::hero),
    ]
    .spacing(HSpacing::L)
    .align_y(Alignment::Center)
    .into()
}
