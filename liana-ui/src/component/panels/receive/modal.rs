use std::fmt::Display;

use iced::{
    widget::{
        column,
        qr_code::{self, QRCode},
        Space,
    },
    Alignment, Length,
};
use liana_i18n::t;

use crate::{
    component::{
        address::{address as address_view, address_chunks},
        text::new::caption,
    },
    spacing::VSpacing,
    theme,
    widget::*,
};

/// Talia: the top of the window that shows an address on a signing device
/// (decided 2026-11-30): the address in the same large groups as on the page
/// behind it, so it is compared with the device's screen group by group, and
/// its derivation index in a quiet line.
pub fn verify_address_modal<'a, M: Clone + 'static>(
    address: &bitcoin::Address,
    derivation_index: &bitcoin::bip32::ChildNumber,
) -> Element<'a, M> {
    let index = caption(t!(
        "receive-derivation-index",
        index = derivation_index.to_string()
    ))
    .style(theme::text::secondary);
    column![address_chunks(&address.to_string()), index]
        .spacing(VSpacing::S)
        .into()
}

/// QR code for an address, with the address shown below it.
pub fn qr_display<'a, M: 'a>(qr: &'a qr_code::Data, address: impl Display) -> Element<'a, M> {
    column![
        Container::new(QRCode::<theme::Theme>::new(qr).cell_size(8)).padding(10),
        Space::with_height(Length::Fixed(15.0)),
        Container::new(address_view(address.to_string())).center_x(Length::Fill),
    ]
    .align_x(Alignment::Center)
    .width(Length::Fill)
    .into()
}
