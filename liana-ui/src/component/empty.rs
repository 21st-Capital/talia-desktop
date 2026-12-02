//! Talia: a page with nothing on it says so in one grey line, as on the
//! iPhone, instead of staying blank (decided 2026-11-30).
use std::fmt::Display;

use iced::{alignment::Horizontal, Length};

use crate::{component::text::new, spacing::VSpacing, theme, widget::Container};

/// One centred grey line for a page or a list with nothing to show yet:
/// what is missing and, where it helps, what to do about it.
pub fn empty_state<'a, M: 'a>(line: impl Display) -> Container<'a, M> {
    Container::new(
        new::b4(line)
            .style(theme::text::secondary)
            .align_x(Horizontal::Center),
    )
    .padding([VSpacing::XXXL as u16, 0])
    .center_x(Length::Fill)
}
