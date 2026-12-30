//! Talia: the page something ends on (decided 2026-12-30), in the middle of
//! its room. A payment sent has what happened at the left and what it was at
//! the right, one under the other in a narrow pane; a vault built is one
//! column.
use iced::{
    widget::{column, row, Space},
    Alignment, Length,
};

use crate::{
    spacing::VSpacing,
    widget::{Container, Element, Row},
};

/// The two columns together, and the room between them.
const WIDTH: f32 = 760.0;
const GAP: f32 = VSpacing::XXXL as u32 as f32;
/// Under this width the columns stand one under the other, this wide.
const TWO_COLUMNS_FROM: f32 = 660.0;
const ONE_COLUMN: f32 = 420.0;

/// How wide each part is in the room there is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Columns {
    pub left: f32,
    pub right: f32,
    beside: bool,
}

impl Columns {
    /// `left_share`: the left column's part of what the gap leaves.
    pub fn of(room: f32, left_share: f32) -> Self {
        if room < TWO_COLUMNS_FROM {
            let width = one_column(room);
            return Self {
                left: width,
                right: width,
                beside: false,
            };
        }
        let both = room.min(WIDTH) - GAP;
        let left = (both * left_share).round();
        Self {
            left,
            right: both - left,
            beside: true,
        }
    }

    /// The page in a room so high, each part in the middle of it. A part that
    /// needs more goes on below, and the other stays where it is.
    pub fn page<'a, M: 'a>(
        self,
        left: impl Into<Element<'a, M>>,
        right: impl Into<Element<'a, M>>,
        height: f32,
    ) -> Element<'a, M> {
        let left = Container::new(left).width(self.left);
        let right = Container::new(right).width(self.right);
        let both = if self.beside {
            row![middle(left, height), middle(right, height)].spacing(GAP)
        } else {
            middle(column![left, right].spacing(VSpacing::XXL), height)
        };
        Container::new(both).center_x(Length::Fill).into()
    }
}

/// How wide a page of one column is.
pub fn one_column(room: f32) -> f32 {
    room.min(ONE_COLUMN)
}

/// A part in the middle of a room so high. It is as high as the room, or
/// higher when it needs more: then the page scrolls.
pub fn middle<'a, M: 'a>(part: impl Into<Element<'a, M>>, height: f32) -> Row<'a, M> {
    row![Space::new().height(height.max(0.0)), part.into()].align_y(Alignment::Center)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_smallest_window_has_the_columns_side_by_side() {
        // The page's width in a window of 1000 with the menu open.
        let columns = Columns::of(687.75, 11.0 / 27.0);
        assert_eq!((columns.left, columns.beside), (264.0, true));
        assert!(columns.right > 380.0);
    }

    #[test]
    fn a_wide_window_does_not_pull_them_apart() {
        let columns = Columns::of(1500.0, 0.5);
        assert_eq!(columns.left + GAP + columns.right, WIDTH);
        assert_eq!(columns.left, columns.right);
    }

    #[test]
    fn half_a_window_stacks_them() {
        for room in [280.0, 340.0, 500.0, 659.0] {
            let columns = Columns::of(room, 0.5);
            assert!(!columns.beside);
            assert!(columns.left <= room && columns.right <= ONE_COLUMN);
        }
    }
}
