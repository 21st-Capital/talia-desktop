pub mod modal;

use std::fmt::Display;

use iced::{
    widget::{column, qr_code, row},
    Alignment, Length,
};
use liana_i18n::t;

use crate::{
    component::{
        address::{address_chunks, address_digits},
        button::{self, btn_copy, btn_icon_edit, btn_new_address, btn_verify_address, EntryWidth},
        list, pill, qr,
        text::new,
    },
    spacing::{HSpacing, VSpacing},
    theme,
    widget::{Button, Column, Container, Element},
};

/// The QR code's side on Receive and on an address's own page.
pub const HERO_QR_SIZE: f32 = 240.0;
/// The gap between the QR tile and the address beside it.
const HERO_GAP: f32 = 36.0;
/// The widest the address column grows: six groups of four to a line.
const HERO_TEXT_WIDTH: f32 = 400.0;

/// Talia: what the page of one address shows (decided 2026-11-30). See
/// [`address_hero`].
pub struct Hero<'a, M> {
    /// Built with `qr::branded_data`, so the mark does not hide the code.
    pub qr: &'a qr_code::Data,
    pub address: String,
    /// The address's note (Liana's label), if it has one.
    pub note: Option<String>,
    /// The green line once a signing device has shown the address.
    pub verified: Option<String>,
    /// The grey line under the address.
    pub hint: String,
    pub on_copy: M,
    pub on_edit_note: M,
    pub on_verify: M,
    /// "New address", on Receive only.
    pub on_new: Option<M>,
}

/// Talia: one address as the iPhone's Receive shows it (decided 2026-11-30):
/// the white QR tile with the Talia mark, and beside it "YOUR ADDRESS" with
/// the copy button, the address in large mono groups, the line a signing
/// device's check leaves, the note, and the white "Verify on signing device".
/// Receive and the Addresses page's address page are both this, so the two
/// cannot drift apart.
pub fn address_hero<'a, M: Clone + 'a>(hero: Hero<'a, M>) -> Element<'a, M> {
    let heading = row![
        new::small_caption(t!("receive-your-address")).style(theme::text::secondary),
        btn_copy(Some(hero.on_copy)),
    ]
    .spacing(HSpacing::M)
    .align_y(Alignment::Center);
    let verified = hero
        .verified
        .map(|line| new::caption(line).style(theme::text::success));
    let has_note = hero.note.is_some();
    let note_text =
        new::b3(hero.note.unwrap_or_else(|| t!("receive-add-note"))).style(if has_note {
            theme::text::hero
        } else {
            theme::text::secondary
        });
    let note = row![note_text, btn_icon_edit(Some(hero.on_edit_note))]
        .spacing(HSpacing::S)
        .align_y(Alignment::Center);
    let hint = new::caption(hero.hint).style(theme::text::secondary);
    // Stacked at the column's width, the white one on top, as in a dialog.
    let buttons = column![
        btn_verify_address(Some(hero.on_verify)),
        hero.on_new.map(|msg| btn_new_address(Some(msg), false)),
    ]
    .spacing(VSpacing::S);
    let text = column![
        heading,
        address_chunks(&hero.address),
        verified,
        note,
        hint,
        buttons
    ]
    .spacing(VSpacing::M)
    .max_width(HERO_TEXT_WIDTH);
    row![qr::branded(hero.qr, HERO_QR_SIZE), text]
        .spacing(HERO_GAP)
        .align_y(Alignment::Center)
        .into()
}

/// Talia: an address in a list, as the iPhone's Addresses page draws it
/// (decided 2026-11-30): the chip with what it holds or how often it was
/// paid, its note, and the whole address in mono with the digits in gold.
/// The row opens the address's own page; there is no copy button on it,
/// because copying from a list is how the wrong address gets handed out.
pub fn address_row<'a, M: Clone + 'a>(
    chip: impl Display,
    address: &str,
    note: Option<String>,
    dimmed: bool,
    msg: M,
) -> Element<'a, M> {
    let note = note.map(|note| {
        new::caption_semi(note).style(if dimmed {
            theme::text::secondary
        } else {
            theme::text::hero
        })
    });
    let body = column![note, address_digits(address, dimmed)].spacing(VSpacing::XS);
    list::list_entry_chevron(
        Some(pill::address_chip(chip, dimmed).into()),
        body,
        None,
        None,
        EntryWidth::Fill,
        Some(msg),
    )
}

/// A list of [`address_row`]s under its heading, with what follows it (a
/// link to the whole list).
pub fn address_list<'a, M: Clone + 'a>(
    heading: Option<String>,
    rows: Vec<Element<'a, M>>,
    footer: Option<Button<'a, M>>,
) -> Element<'a, M> {
    let heading = heading.map(|h| new::h3_semi(h).style(theme::text::secondary));
    let rows = rows
        .into_iter()
        .fold(Column::new().spacing(VSpacing::S), |col, row| col.push(row));
    column![heading, rows, footer.map(Container::new)]
        .spacing(VSpacing::M)
        .width(Length::Fill)
        .into()
}

/// The link under Receive's short list to the Addresses page.
pub fn all_addresses_link<'a, M: Clone + 'a>(msg: M) -> Button<'a, M> {
    button::btn_all_addresses(Some(msg))
}
