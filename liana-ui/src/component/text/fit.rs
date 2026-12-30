//! Talia: an amount in the largest type its column allows (decided
//! 2026-12-30), as the iPhone app shrinks its hero: "0.005 BTC" is set at the
//! hero's own size, "0.04365817 BTC" a little smaller where the column is
//! narrow, and neither ever breaks in two.
use iced::advanced::text::Wrapping;

use super::{new, scale, width};
use crate::{font, theme::Theme};

/// `content` as [`new::d0`], at the largest whole size from
/// [`scale::HERO`] down to [`scale::TITLE`] that `room` holds on one line.
pub fn hero<'a>(content: String, room: f32) -> iced::widget::Text<'a, Theme> {
    let size = size_for(room, |size| {
        width(&content, font::MANROPE_BOLD, size).ceil()
    });
    new::d0(content).size(size).wrapping(Wrapping::None)
}

fn size_for(room: f32, width: impl Fn(u32) -> f32) -> u32 {
    (scale::TITLE..=scale::HERO)
        .rev()
        .find(|size| width(*size) <= room)
        .unwrap_or(scale::TITLE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_largest_size_that_fits_is_taken() {
        // A made-up face: every character half as wide as it is high.
        let of = |chars: usize| move |size: u32| chars as f32 * size as f32 / 2.0;
        assert_eq!(size_for(264.0, of(9)), scale::HERO);
        assert_eq!(size_for(264.0, of(15)), 35);
        // Never under a title, however little room there is.
        assert_eq!(size_for(10.0, of(15)), scale::TITLE);
    }

    #[test]
    fn a_longer_amount_is_wider() {
        let of = |amount| width(amount, font::MANROPE_BOLD, scale::HERO);
        assert!(of("0.04365817 BTC") > of("0.005 BTC"));
    }
}
