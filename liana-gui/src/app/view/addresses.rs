//! Talia: the Addresses page (decided 2026-11-30), the iPhone's: "Used" and
//! "Unused" in a segmented control, a search, a row per address with its
//! chip, and an address's own page with the QR tile Receive draws. See
//! app/state/addresses.rs for where the lists come from.
use std::collections::HashMap;

use iced::{
    widget::{column, qr_code},
    Length,
};
use liana::miniscript::bitcoin::Address;
use liana_ui::{
    component::{
        amount::{btc_plain, or_hidden},
        button, empty::empty_state, form, panels::receive, segmented, text::new,
    },
    spacing::VSpacing,
    widget::{Column, Container, Element},
};

use crate::{
    app::{
        menu::Menu,
        state::addresses::{visible, AddressEntry, AddressList, Chip, Holding},
        view::{
            message::{AddressTab, AddressesMessage, Message},
            receive::{address_hero, Shown},
        },
    },
    t,
};

/// What a chip says, as on the iPhone's Addresses page (decided
/// 2026-11-30): the address's coins, "0 TX" for one never paid, "EMPTY" for
/// a used one that holds nothing now.
///
/// Talia: while balances are `hidden`, dots for what it holds (decided
/// 2026-12-02).
pub fn chip_label(chip: Chip, hidden: bool) -> String {
    match chip {
        Chip::Balance(amount) => or_hidden(btc_plain(&amount), hidden),
        Chip::Transactions(0) => t!("addresses-chip-tx", count = 0),
        Chip::Transactions(_) => t!("addresses-chip-empty"),
    }
}

/// The line of a list with nothing in it: what the search did not find, or
/// what the tab is waiting for.
fn empty_line(tab: AddressTab, searching: bool, loading: bool) -> String {
    if loading {
        t!("addresses-loading")
    } else if searching {
        t!("addresses-empty-search")
    } else {
        match tab {
            AddressTab::Unused => t!("addresses-empty-unused"),
            AddressTab::Used => t!("addresses-empty-used"),
        }
    }
}

/// The list: tabs, search and the rows of the chosen tab.
pub fn addresses_view<'a>(
    list: &'a AddressList,
    holdings: &HashMap<Address, Holding>,
    tab: AddressTab,
    search: &'a form::Value<String>,
    loading: bool,
) -> Element<'a, Message> {
    let tabs = segmented::segmented(
        &[
            (AddressTab::Used, t!("addresses-used")),
            (AddressTab::Unused, t!("addresses-unused")),
        ],
        &tab,
        |tab| Message::Addresses(AddressesMessage::Tab(*tab)),
    );
    let search_field = form::Form::new(t!("addresses-search"), search, |query| {
        Message::Addresses(AddressesMessage::Search(query))
    });

    let entries = visible(list, holdings, tab, &search.value);
    let hidden = liana_ui::component::amount::amounts_hidden();
    // A used address reads dimmed, as on the iPhone: it should not be handed
    // out again.
    let dimmed = tab == AddressTab::Used;
    let rows: Element<'a, Message> = if entries.is_empty() {
        empty_state(empty_line(tab, !search.value.trim().is_empty(), loading)).into()
    } else {
        entries
            .into_iter()
            .fold(Column::new().spacing(VSpacing::S), |col, entry| {
                let holding = holdings.get(&entry.address);
                col.push(receive::address_row(
                    chip_label(entry.chip(holding), hidden),
                    &entry.address.to_string(),
                    list.label(&entry.address).map(str::to_string),
                    dimmed,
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
        liana_ui::component::button::btn_tertiary(
            Some(liana_ui::icon::plus_icon()),
            t!("btn-new-address"),
            liana_ui::component::button::BtnWidth::L,
            Some(Message::NextReceiveAddress),
        ),
    ]
    .align_y(iced::Alignment::Center);
    let page = column![
        header,
        column![tabs, search_field].spacing(VSpacing::SM),
        rows,
    ]
    .spacing(VSpacing::XL);
    Container::new(page).center_x(Length::Fill).into()
}

/// One address's own page: back to the list, then the QR tile and the
/// address as Receive draws them.
pub fn address_page<'a>(
    entry: &'a AddressEntry,
    qr: &'a qr_code::Data,
    note: Option<&str>,
    holding: Option<&Holding>,
    verified_on: Option<&'a str>,
) -> Element<'a, Message> {
    let back = button::btn_back_to(
        Menu::Addresses.title(),
        Some(Message::Addresses(AddressesMessage::Back)),
    );
    let chip = entry.chip(holding);
    // What the address holds or how often it was paid; a used one says not
    // to hand it out again.
    let hint = match chip {
        Chip::Transactions(0) => t!("receive-fresh-address-hint"),
        Chip::Transactions(_) => t!("addresses-used-hint"),
        Chip::Balance(_) => format!(
            "{}. {}",
            chip_label(chip, liana_ui::component::amount::amounts_hidden()),
            t!("addresses-used-hint")
        ),
    };
    let shown = Shown {
        address: &entry.address,
        index: entry.index,
        qr,
        verified_on,
        is_newest: false,
    };
    let page = column![
        column![back, new::d2(t!("common-address"))].spacing(VSpacing::S),
        address_hero(&shown, note, hint, None),
    ]
    // Talia: as far under the title as on Receive (decided 2026-11-30).
    .spacing(VSpacing::XL);
    Container::new(page).center_x(Length::Fill).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chip_reads_as_on_the_phone() {
        let held = Chip::Balance(liana::miniscript::bitcoin::Amount::from_sat(150_000));
        assert_eq!(chip_label(held, false), "0.0015 BTC");
        // Hidden balances: dots, and the counts that say no amount stay.
        assert_eq!(chip_label(held, true), "\u{2022}".repeat(5));
        // "0 TX" with the isolation marks Fluent puts around a number.
        let unused: String = chip_label(Chip::Transactions(0), true)
            .chars()
            .filter(|c| !matches!(c, '\u{2068}' | '\u{2069}'))
            .collect();
        assert_eq!(unused, "0 TX");
        assert_eq!(chip_label(Chip::Transactions(3), false), "EMPTY");
    }
}
