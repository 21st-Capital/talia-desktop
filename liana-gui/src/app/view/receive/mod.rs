mod modals;
pub use modals::{
    edit_label_modal, new_address_label_modal, new_address_processing_modal, qr_modal,
    verify_address_modal,
};

use std::collections::HashMap;

use iced::{
    widget::{column, qr_code},
    Alignment, Length,
};

use liana::miniscript::bitcoin::{self, bip32::ChildNumber};

use liana_ui::{
    component::{button, empty::empty_state, panels::receive, text::new},
    spacing::VSpacing,
    widget::*,
};

use crate::{app::menu::Menu, t};

use super::message::{AddressesMessage, LabelMessage, Message};

/// How many other addresses Receive lists under the one it shows. The rest
/// are on the Addresses page.
pub const OTHER_ADDRESSES_SHOWN: usize = 3;

/// The address a page shows with its QR code.
pub struct Shown<'a> {
    pub address: &'a bitcoin::Address,
    pub index: ChildNumber,
    /// Made with `state::addresses::address_qr`.
    pub qr: &'a qr_code::Data,
    /// The signing device that has shown this address, if one has.
    pub verified_on: Option<&'a str>,
    /// Whether it is the vault's newest address.
    pub is_newest: bool,
}

/// The QR tile and the address beside it, for Receive and for an address's
/// page on Addresses. `hint` is the grey line; `on_new` is Receive's "New
/// address".
pub fn address_hero<'a>(
    shown: &Shown<'a>,
    note: Option<&str>,
    hint: String,
    on_new: Option<Message>,
) -> Element<'a, Message> {
    let addr = shown.address.to_string();
    receive::address_hero(receive::Hero {
        qr: shown.qr,
        address: addr.clone(),
        note: note.map(str::to_string),
        verified: shown
            .verified_on
            .map(|device| t!("receive-verified-on", device = device)),
        hint,
        on_copy: Message::Clipboard(addr.clone()),
        on_edit_note: Message::Label(vec![addr], LabelMessage::Edit),
        on_verify: Message::Addresses(AddressesMessage::Verify),
        on_new,
    })
}

/// Talia: Receive while the vault is being checked (decided 2026-12-07): no
/// address, and no "New address", only the one grey line. An address the
/// vault has not caught up on may have been paid already.
pub fn checking<'a>() -> Element<'a, Message> {
    let page = column![
        new::d2(Menu::Receive.title()),
        empty_state(t!("receive-checking")),
    ]
    .spacing(VSpacing::XL);
    Container::new(page).center_x(Length::Fill).into()
}

/// Talia: the signing device's window once a coin arrived on its address
/// (decided 2026-12-07): the address is no longer drawn, for a device's
/// camera or anyone.
pub fn address_used_dialog<'a>() -> Element<'a, Message> {
    liana_ui::component::dialog::dialog(
        t!("receive-address-used"),
        None::<String>,
        vec![liana_ui::component::dialog::neutral(
            t!("btn-close-tab"),
            Some(Message::Close),
        )],
    )
}

/// Receive: the address to hand out now, and under it a short list of the
/// other addresses still waiting for coins.
pub fn receive<'a>(
    shown: Option<Shown<'a>>,
    addresses: &'a [bitcoin::Address],
    indexes: &'a [ChildNumber],
    labels: &'a HashMap<String, String>,
) -> Element<'a, Message> {
    let title = new::d2(Menu::Receive.title());
    let Some(shown) = shown else {
        // No address is waiting for coins: the page offers the one thing
        // there is to do.
        let page = column![
            title,
            column![
                empty_state(t!("receive-empty")),
                button::btn_new_address(Some(Message::NextReceiveAddress), true),
            ]
            .align_x(Alignment::Center)
            .width(Length::Fill),
        ]
        .spacing(VSpacing::XL);
        return Container::new(page).center_x(Length::Fill).into();
    };

    let note = labels.get(&shown.address.to_string()).map(String::as_str);
    let hero = address_hero(
        &shown,
        note,
        t!("receive-fresh-address-hint"),
        Some(Message::NextReceiveAddress),
    );

    let others: Vec<Element<'a, Message>> = addresses
        .iter()
        .zip(indexes)
        .filter(|(address, _)| *address != shown.address)
        .take(OTHER_ADDRESSES_SHOWN)
        .map(|(address, index)| {
            let addr = address.to_string();
            receive::address_row(
                t!("addresses-chip-tx", count = 0),
                &addr,
                labels.get(&addr).cloned(),
                false,
                Message::Addresses(AddressesMessage::Open(*index)),
            )
        })
        .collect();
    let heading = (!others.is_empty()).then(|| {
        if shown.is_newest {
            t!("receive-previous-addresses")
        } else {
            t!("receive-other-addresses")
        }
    });
    let list = receive::address_list(
        heading,
        others,
        Some(receive::all_addresses_link(Message::Menu(Menu::Addresses))),
    );

    // Talia: the title stands over the page as on every list page; the
    // list keeps its distance from the address (decided 2026-11-30).
    let page = column![column![title, hero].spacing(VSpacing::XL), list].spacing(VSpacing::XXXL);
    Container::new(page).center_x(Length::Fill).into()
}
