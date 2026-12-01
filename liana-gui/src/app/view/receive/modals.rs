use std::collections::HashSet;

use iced::{widget::qr_code, Length};

use liana::miniscript::bitcoin::{
    bip32::{ChildNumber, Fingerprint},
    Address,
};

use liana_ui::{
    component::{
        button::btn_show_qr_section,
        form, label,
        modal::{self, optional_section},
        panels::receive,
        text::text,
    },
    widget::*,
};

use crate::{
    app::{
        error::Error,
        view::{hw, warning::warn},
    },
    hw::HardwareWallet,
    t,
};

use crate::app::view::message::{
    AddressQrSource, DeviceMessage, LabelMessage, Message, NewAddressMessage,
};

#[allow(clippy::too_many_arguments)]
pub fn verify_address_modal<'a>(
    warning: Option<&Error>,
    hws: &'a [HardwareWallet],
    chosen_hws: &HashSet<Fingerprint>,
    address: &Address,
    derivation_index: ChildNumber,
    qr_section_open: bool,
    picked: crate::view::device::Picked,
    facts: &liana_ui::component::device::Facts,
    krux: &'a crate::talia_krux::Krux,
    step: crate::view::device::KeyStep<'a>,
    registering: Option<Fingerprint>,
) -> Element<'a, Message> {
    let back = match step {
        // Talia: the client's keys first (decided 2026-11-30).
        crate::view::device::KeyStep::Keys(choices) => {
            let list = crate::view::device::key_list(t!("verify-which-key"), choices, |fp| {
                Message::Device(DeviceMessage::Key(fp))
            });
            let content = Column::new()
                .push_maybe(warning.map(|w| warn(Some(w))))
                .push(receive::modal::verify_address_modal(
                    address,
                    &derivation_index,
                ))
                .push(list)
                .spacing(20)
                .width(Length::Fill);
            return modal::modal_view(
                Some(t!("btn-verify-on-device")),
                None,
                Some(Message::Close),
                modal::ModalWidth::L,
                liana_ui::component::scrollable::vertical_thin(content),
            );
        }
        crate::view::device::KeyStep::Device { back } => back,
    };
    // Talia: the model is asked first. Then its own device showing the
    // address shows its own step (decided 2026-11-30).
    // A device registering the vault on its way shows its registration
    // pages (decided 2026-11-30).
    let chosen = |hw: &HardwareWallet| {
        hw.fingerprint().is_some_and(|fingerprint| {
            chosen_hws.contains(&fingerprint) || registering == Some(fingerprint)
        })
    };
    let job = if registering.is_some() {
        liana_ui::component::device::Job::Register
    } else {
        liana_ui::component::device::Job::Address
    };
    let mut devices = Column::new().spacing(10).push(crate::view::device::station(
        hws,
        |_, hw| crate::view::device::phase(hw, chosen(hw), None),
        |i, hw| hw::hw_list_view_verify_address(i, hw, chosen(hw)),
        picked,
        t!("devices-which-using"),
        job,
        facts.clone(),
        |answer| Message::Device(DeviceMessage::Guide(answer)),
        // A Krux reads the address as a code and says whether it is the
        // vault's.
        Some(
            krux.view(
                Some((
                    liana_ui::component::device::art::Screen::QrAddress,
                    facts.clone(),
                )),
                crate::talia_krux::address_steps(),
                None,
                None,
            )
            .map(Message::Krux),
        ),
    ));
    // Back to the keys, when there was a choice of key.
    devices = devices.push_maybe(crate::view::device::back_to_keys(back, picked).then(|| {
        liana_ui::component::button::btn_text_link(
            t!("btn-back"),
            Some(Message::Device(DeviceMessage::Back)),
        )
    }));
    devices = devices.push(optional_section(
        qr_section_open,
        t!("common-other-options"),
        || Message::ShowQrOptSection(true),
        || Message::ShowQrOptSection(false),
    ));
    if qr_section_open {
        devices = devices.push(btn_show_qr_section(
            Some(t!("receive-specter-diy-tooltip")),
            Some(Message::ShowAddressQrCode(AddressQrSource::WithIndex(
                address.clone(),
                derivation_index,
            ))),
        ));
    }

    let content = Column::new()
        .push_maybe(warning.map(|w| warn(Some(w))))
        .push(receive::modal::verify_address_modal(
            address,
            &derivation_index,
        ))
        .push_maybe(
            crate::view::device::any_picked(hws, picked)
                .then(|| text(t!("receive-select-device")).width(Length::Fill)),
        )
        .push(devices)
        .spacing(20)
        .width(Length::Fill);
    // The list of devices, or a Krux's steps with its code, is taller than
    // a small window: it scrolls there (decided 2026-11-30).
    let content = liana_ui::component::scrollable::vertical_thin(content);
    modal::modal_view(
        Some(t!("btn-verify-on-device")),
        None,
        Some(Message::Close),
        modal::ModalWidth::L,
        content,
    )
}

pub fn qr_modal<'a>(qr: &'a qr_code::Data, address: &'a str) -> Element<'a, Message> {
    modal::modal_view(
        Some(t!("common-address")),
        None,
        Some(Message::Close),
        modal::ModalWidth::L,
        receive::modal::qr_display(qr, address),
    )
}

pub fn edit_label_modal<'a>(address: &str, value: &'a form::Value<String>) -> Element<'a, Message> {
    let addr = address.to_string();
    let on_change = {
        let addr = addr.clone();
        move |s| Message::Label(vec![addr.clone()], LabelMessage::Edited(s))
    };
    let confirm = Message::Label(vec![addr.clone()], LabelMessage::Confirm);
    let cancel = Message::Label(vec![addr], LabelMessage::Cancel);
    label::edit_label_modal(
        t!("label-edit"),
        t!("receive-address-label-placeholder"),
        value,
        on_change,
        confirm,
        cancel,
        false,
    )
}

pub fn new_address_label_modal<'a>(value: &'a form::Value<String>) -> Element<'a, Message> {
    label::edit_label_modal(
        t!("label-label"),
        t!("receive-address-label-placeholder"),
        value,
        |s| Message::NewAddress(NewAddressMessage::LabelEdited(s)),
        Message::NewAddress(NewAddressMessage::Confirm),
        Message::NewAddress(NewAddressMessage::Close),
        true,
    )
}

pub fn new_address_processing_modal<'a>() -> Element<'a, Message> {
    modal::modal_view(
        Some(t!("receive-generating-address-title")),
        None,
        None,
        modal::ModalWidth::M,
        Container::new(text(t!("receive-generating-address"))).center_x(Length::Fill),
    )
}
