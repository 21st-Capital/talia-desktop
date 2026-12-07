//! Talia: the Addresses page (decided 2026-11-30), the iPhone's: a search, a
//! row per address with its chip, and an address's own page with the QR
//! tile Receive draws. Unused addresses only (decided 2026-12-07): no "Used"
//! list. See app/state/addresses.rs for where the list comes from.
use std::collections::HashSet;

use iced::{
    widget::{column, qr_code},
    Length,
};
use liana::miniscript::bitcoin::Address;
use liana_ui::{
    component::{button, empty::empty_state, form, panels::receive, text::new},
    spacing::VSpacing,
    widget::{Column, Container, Element},
};

use crate::{
    app::{
        menu::Menu,
        state::addresses::{visible, AddressEntry, AddressList},
        view::{
            message::{AddressesMessage, Message},
            receive::{address_hero, Shown},
        },
    },
    t,
};

/// The line of a list with nothing in it: the vault still being checked,
/// what the search did not find, or that no address is waiting for coins.
fn empty_line(searching: bool, checking: bool) -> String {
    if checking {
        t!("addresses-checking")
    } else if searching {
        t!("addresses-empty-search")
    } else {
        t!("addresses-empty-unused")
    }
}

/// The list: the search and a row per unused address. While `checking`
/// (the vault is being checked, or its list is on its way) no address and
/// no "New address", only the one grey line.
pub fn addresses_view<'a>(
    list: &'a AddressList,
    paid: &HashSet<&Address>,
    search: &'a form::Value<String>,
    checking: bool,
) -> Element<'a, Message> {
    let search_field = form::Form::new(t!("addresses-search"), search, |query| {
        Message::Addresses(AddressesMessage::Search(query))
    });

    let entries = if checking {
        Vec::new()
    } else {
        visible(list, paid, &search.value)
    };
    let rows: Element<'a, Message> = if entries.is_empty() {
        empty_state(empty_line(!search.value.trim().is_empty(), checking)).into()
    } else {
        entries
            .into_iter()
            .fold(Column::new().spacing(VSpacing::S), |col, entry| {
                // Every address listed is waiting for its first coin: "0 TX".
                col.push(receive::address_row(
                    t!("addresses-chip-tx", count = 0),
                    &entry.address.to_string(),
                    list.label(&entry.address).map(str::to_string),
                    false,
                    Message::Addresses(AddressesMessage::Open(entry.index)),
                ))
            })
            .into()
    };

    // Talia: a new address from here too, as from Receive (decided
    // 2026-11-30).
    let header = iced::widget::row![
        new::d2(Menu::Addresses.title()),
        iced::widget::Space::new().width(Length::Fill),
        // The page's header button, as Drafts' "New".
        (!checking).then(|| {
            liana_ui::component::button::btn_tertiary(
                Some(liana_ui::icon::plus_icon()),
                t!("btn-new-address"),
                liana_ui::component::button::BtnWidth::L,
                Some(Message::NextReceiveAddress),
            )
        }),
    ]
    .align_y(iced::Alignment::Center);
    let page = column![header, search_field, rows].spacing(VSpacing::XL);
    Container::new(page).center_x(Length::Fill).into()
}

/// One address's own page: back to the list, then the QR tile and the
/// address as Receive draws them.
pub fn address_page<'a>(
    entry: &'a AddressEntry,
    qr: &'a qr_code::Data,
    note: Option<&str>,
    verified_on: Option<&'a str>,
) -> Element<'a, Message> {
    let back = button::btn_back_to(
        Menu::Addresses.title(),
        Some(Message::Addresses(AddressesMessage::Back)),
    );
    let shown = Shown {
        address: &entry.address,
        index: entry.index,
        qr,
        verified_on,
        is_newest: false,
    };
    let page = column![
        column![back, new::d2(t!("common-address"))].spacing(VSpacing::S),
        address_hero(&shown, note, t!("receive-fresh-address-hint"), None),
    ]
    // Talia: as far under the title as on Receive (decided 2026-11-30).
    .spacing(VSpacing::XL);
    Container::new(page).center_x(Length::Fill).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_grey_line_says_why_the_list_is_empty() {
        assert_eq!(empty_line(false, true), t!("addresses-checking"));
        // Checking wins over a search.
        assert_eq!(empty_line(true, true), t!("addresses-checking"));
        assert_eq!(empty_line(true, false), t!("addresses-empty-search"));
        assert_eq!(empty_line(false, false), t!("addresses-empty-unused"));
    }
}
