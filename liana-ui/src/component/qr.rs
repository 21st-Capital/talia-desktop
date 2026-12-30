//! Talia: the QR code a person or a phone scans, as the iPhone app draws it
//! (decided 2026-11-30): dark on a rounded white tile, the Talia mark in its
//! middle. Receive and an address's own page show it on the page.
//!
//! Build the code with [`branded_data`], which asks for the strongest error
//! correction: the mark covers the middle, and only that level reads through
//! it. Codes a signing device reads keep the plain `QRCode`, because small
//! device cameras read only small codes.
use iced::{
    widget::qr_code::{self, QRCode},
    Background, Border, Length,
};

use crate::{
    color, image,
    theme::Theme,
    widget::{Container, Element, Stack},
};

/// The tile's corner and the white around the code, as on the iPhone.
const TILE_RADIUS: f32 = 20.0;
const TILE_PADDING: u16 = 16;
/// The mark's badge over the code's side: the iPhone's 52 over 240.
const BADGE_SHARE: f32 = 52.0 / 240.0;
const BADGE_RADIUS_SHARE: f32 = 0.22;
/// The mark inside its badge.
const MARK_SHARE: f32 = 0.56;
/// The small tile beside text: the side of one of its squares, whole pixels
/// so they stay sharp, the white around the code and the corner.
const COMPACT_CELL: f32 = 3.0;
const COMPACT_PADDING: u16 = 6;
const COMPACT_RADIUS: f32 = 8.0;

/// The data of a code that will carry the mark. `None` when the text is too
/// long for a QR code.
pub fn branded_data(text: impl AsRef<[u8]>) -> Option<qr_code::Data> {
    qr_code::Data::with_error_correction(text, qr_code::ErrorCorrection::High).ok()
}

/// The white tile with the code and the mark. `size` is the code's side.
pub fn branded<'a, M: 'a>(data: &'a qr_code::Data, size: f32) -> Element<'a, M> {
    let code = QRCode::<Theme>::new(data)
        .total_size(size)
        .style(|_| qr_code::Style {
            cell: color::LIGHT_BLACK,
            background: color::WHITE,
        });
    let badge_side = (size * BADGE_SHARE).round();
    let mark = image::talia_mark()
        .width(Length::Fixed(badge_side * MARK_SHARE))
        .height(Length::Fixed(badge_side * MARK_SHARE));
    let badge = Container::new(mark)
        .center_x(Length::Fixed(badge_side))
        .center_y(Length::Fixed(badge_side))
        .style(move |_| iced::widget::container::Style {
            background: Some(Background::Color(color::DIALOG_PANEL)),
            border: Border {
                radius: (badge_side * BADGE_RADIUS_SHARE).into(),
                width: 3.0,
                color: color::WHITE,
                ..Default::default()
            },
            ..Default::default()
        });
    let stack = Stack::new()
        .push(code)
        .push(Container::new(badge).center(Length::Fill));
    Container::new(stack)
        .padding(TILE_PADDING)
        .style(|theme: &Theme| tile(theme, TILE_RADIUS))
        .into()
}

/// The white tile under a code.
fn tile(theme: &Theme, radius: f32) -> iced::widget::container::Style {
    // Talia: on paper the white tile keeps a hairline, or it melts into the
    // page (decided 2026-12-01). The code stays dark on white in both.
    iced::widget::container::Style {
        background: Some(Background::Color(color::WHITE)),
        border: Border {
            radius: radius.into(),
            width: if theme.colors.glass.tile_rim.a > 0.0 {
                1.0
            } else {
                0.0
            },
            color: theme.colors.glass.tile_rim,
            ..Default::default()
        },
        ..Default::default()
    }
}

/// Talia: the data of a small code beside text (decided 2026-12-30), the
/// Sent page's link. It carries no mark, so it needs less correction and has
/// fewer, larger squares: a phone reads it off a screen at this size.
pub fn compact_data(text: impl AsRef<[u8]>) -> Option<qr_code::Data> {
    qr_code::Data::with_error_correction(text, qr_code::ErrorCorrection::Medium).ok()
}

/// The small white tile of [`compact_data`].
pub fn compact<'a, M: 'a>(data: &'a qr_code::Data) -> Element<'a, M> {
    let code = QRCode::<Theme>::new(data)
        .cell_size(COMPACT_CELL)
        .style(|_| qr_code::Style {
            cell: color::LIGHT_BLACK,
            background: color::WHITE,
        });
    Container::new(code)
        .padding(COMPACT_PADDING)
        .style(|theme: &Theme| tile(theme, COMPACT_RADIUS))
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tracking_link_fits_a_small_code() {
        let txid = "0123456789abcdef".repeat(4);
        for site in ["mempool.space", "mempool.space/testnet4"] {
            assert!(compact_data(format!("https://{site}/tx/{txid}")).is_some());
        }
    }

    #[test]
    fn an_address_fits_a_code_with_the_mark() {
        let uri = "bitcoin:tb1p8lv6c09gsyryzc4lvstd2q5wn0w37krnhphn3rhe7njkhdjwegrqcn3kqk";
        assert!(branded_data(uri).is_some());
    }
}
