//! Talia: the address book as Talia for iPhone draws it (decided
//! 2026-11-30): the saved addresses on Send, the book's own page with a
//! "Private Address" and an "Exchange Address" section, and the pieces of
//! the page an address is added or edited on.
//!
//! A saved address is shown by its name and by the two ends of its address
//! in the mono face. A Private Address known to have spent coins carries the
//! gold line "Has spent coins before"; an address without the line is never
//! called safe. The phone's swipe for Edit and Remove is two small buttons
//! at the right of a card here.
use std::fmt::Display;

use iced::{
    widget::{column, row, Space},
    Alignment, Length,
};
use liana_i18n::t;

use crate::{
    component::{button, panels::spend::eyebrow, text::new},
    icon,
    spacing::{HSpacing, VSpacing},
    theme,
    widget::{Button, Column, Container, Element, SpaceExt},
};

const ROW_PADDING: [u16; 2] = [12 /* Top/Bottom */, 20 /* Left/Right */];
const CARD_PADDING: [u16; 2] = [14 /* Top/Bottom */, 20 /* Left/Right */];
const MARK_SIZE: u32 = 16;

/// The gold line of an address known to have spent coins.
pub fn spent_line<'a, M: 'a>() -> Element<'a, M> {
    row![
        icon::warning_icon()
            .size(MARK_SIZE)
            .style(theme::text::warning),
        new::small_caption(t!("address-book-has-spent")).style(theme::text::warning),
    ]
    .spacing(HSpacing::S)
    .align_y(Alignment::Center)
    .into()
}

fn name_and_address<'a, M: 'a>(name: String, address: String, spent: bool) -> Column<'a, M> {
    column![
        new::b5_bold(name).style(theme::text::hero),
        new::mono_small(address).style(theme::text::secondary),
        spent.then(spent_line),
    ]
    .spacing(3)
    .width(Length::Fill)
}

/// One saved address in Send's list.
pub struct SavedRow<M> {
    pub name: String,
    /// The address by its two ends.
    pub address: String,
    pub spent: bool,
    pub on_press: M,
}

/// Send's list of saved addresses: the eyebrow, "See all" at its right, and
/// one row per address. A click on a row fills the address as a paste does.
pub fn send_list<'a, M: Clone + 'a>(rows: Vec<SavedRow<M>>, on_see_all: M) -> Element<'a, M> {
    let head = row![
        eyebrow(t!("address-book-title")),
        Space::fill_width(),
        button::btn_text_link(t!("address-book-see-all"), Some(on_see_all)),
    ]
    .align_y(Alignment::Center);
    let count = rows.len();
    let mut list = Column::new();
    for (i, saved) in rows.into_iter().enumerate() {
        list = list.push(
            Button::new(
                row![
                    name_and_address(saved.name, saved.address, saved.spent),
                    icon::chevron_right()
                        .size(MARK_SIZE)
                        .style(theme::text::secondary),
                ]
                .align_y(Alignment::Center),
            )
            .padding(ROW_PADDING)
            .width(Length::Fill)
            .style(theme::button::bare)
            .on_press(saved.on_press),
        );
        if i + 1 < count {
            list = list.push(
                Container::new(iced::widget::rule::horizontal(1).style(theme::rule::separator))
                    .padding([0, ROW_PADDING[1]]),
            );
        }
    }
    let card = Container::new(list)
        .padding([4, 0])
        .width(Length::Fill)
        .style(theme::card::simple);
    column![head, card].spacing(VSpacing::S).into()
}

/// Under an address that is saved: the name it is saved under, and the gold
/// notice when it is known to have spent coins.
pub fn saved_as<'a, M: Clone + 'a>(name: impl Display, spent: bool) -> Element<'a, M> {
    let name = new::caption(t!("address-book-saved-as", name = name.to_string()))
        .style(theme::text::secondary);
    let notice = spent.then(|| {
        crate::component::notice::banner(
            crate::component::notice::warning(),
            t!("address-book-spent-notice"),
            None,
            None,
        )
    });
    column![name, notice].spacing(VSpacing::S).into()
}

/// Under an address that is not saved yet: the "Save address" link.
pub fn save_link<'a, M: Clone + 'a>(on_press: M) -> Element<'a, M> {
    button::btn_text_link(t!("address-book-save-address"), Some(on_press)).into()
}

/// One card of the Address book page. A click puts the address on Send;
/// the two buttons at its right edit and remove it.
pub fn entry_card<'a, M: Clone + 'a>(
    name: String,
    address: String,
    spent: bool,
    on_pick: M,
    on_edit: M,
    on_remove: M,
) -> Element<'a, M> {
    let pick = Button::new(name_and_address(name, address, spent))
        .padding(CARD_PADDING)
        .width(Length::Fill)
        .style(theme::button::bare)
        .on_press(on_pick);
    let tools = row![
        button::btn_icon_edit(Some(on_edit)),
        button::btn_icon_remove(Some(on_remove)),
    ]
    .spacing(HSpacing::S)
    .align_y(Alignment::Center);
    Container::new(
        row![pick, tools, Space::with_width(CARD_PADDING[1] as f32 - 8.0)]
            .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .style(theme::card::simple)
    .into()
}

/// A section of the page: its category as the heading, then its cards.
pub fn section<'a, M: 'a>(title: impl Display, cards: Vec<Element<'a, M>>) -> Element<'a, M> {
    column![
        new::h3_semi(title).style(theme::text::hero),
        Column::with_children(cards).spacing(VSpacing::S),
    ]
    .spacing(VSpacing::SM)
    .into()
}

/// The head of a page of the book: back at the left, the title, and at the
/// right what the page offers (the round plus that adds an address).
pub fn page_head<'a, M: Clone + 'a>(
    title: impl Display,
    on_back: M,
    on_add: Option<M>,
) -> Element<'a, M> {
    row![
        button::icon_btn(icon::previous_icon(), Some(on_back)),
        new::d3(title).style(theme::text::hero),
        Space::fill_width(),
        on_add.map(|on_add| button::icon_btn(icon::plus_icon(), Some(on_add))),
    ]
    .spacing(HSpacing::L)
    .align_y(Alignment::Center)
    .into()
}

/// The two categories as one control, the chosen one filled.
pub fn category_picker<'a, M: Clone + 'a>(choices: Vec<(String, bool, M)>) -> Element<'a, M> {
    let mut picker = iced::widget::Row::new().spacing(HSpacing::S);
    for (label, chosen, on_press) in choices {
        let face = Container::new(new::button_text(label))
            .padding([11, 16])
            .center_x(Length::Fill);
        picker = picker.push(
            Button::new(face)
                .padding(0)
                .width(Length::Fill)
                // The chosen one is the filled one; neither is the page's
                // forward button, so neither is white.
                .style(if chosen {
                    theme::button::secondary
                } else {
                    theme::button::tertiary
                })
                .on_press(on_press),
        );
    }
    picker.into()
}
