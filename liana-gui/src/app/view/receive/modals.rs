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
/// Talia: one of the client's keys the address can be checked with, with
/// the device the vault keeps for it (decided 2026-11-30).
#[derive(Debug, Clone)]
pub struct KeyChoice {
    pub fingerprint: Fingerprint,
    pub name: String,
    pub model: Option<liana_ui::component::device::Model>,
}

/// Talia: the step the address check is at (decided 2026-11-30, as on the
/// iPhone): the client's keys to pick from, or the picked key's device.
pub enum VerifyStep<'a> {
    /// "Check with which key?": every key of the client's own, known
    /// device or not.
    Keys(&'a [KeyChoice]),
    /// The key's device: straight to its steps when the vault knows it,
    /// "Which device?" first when not. `back` leads to the keys.
    Device { back: bool },
}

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
    step: VerifyStep<'a>,
) -> Element<'a, Message> {
    use liana_ui::component::{
        badge::Tile,
        keys::{self, Key, State},
    };
    let back =
        match step {
            VerifyStep::Keys(choices) => {
                let rows =
                    choices.iter().map(|choice| {
                        let key = match choice.model {
                            Some(model) => Key::new(Tile::DeviceMuted, choice.name.clone())
                                .device(Some(model), true)
                                .text(model.name()),
                            None => Key::new(Tile::Device, choice.name.clone()),
                        };
                        keys::row(key.mono(keys::fingerprint(choice.fingerprint)).state(
                            State::Ready(Message::Device(DeviceMessage::Key(choice.fingerprint))),
                        ))
                    });
                let list = Column::new()
                    .push(
                        liana_ui::component::text::new::h3_semi(t!("verify-which-key"))
                            .style(liana_ui::theme::text::hero),
                    )
                    .extend(rows)
                    .spacing(10);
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
            VerifyStep::Device { back } => back,
        };
    // Talia: the model is asked first. Then its own device showing the
    // address shows its own step (decided 2026-11-30).
    let chosen = |hw: &HardwareWallet| {
        hw.fingerprint()
            .is_some_and(|fingerprint| chosen_hws.contains(&fingerprint))
    };
    let mut devices = Column::new().spacing(10).push(crate::view::device::station(
        hws,
        |_, hw| crate::view::device::phase(hw, chosen(hw), None),
        |i, hw| hw::hw_list_view_verify_address(i, hw, chosen(hw)),
        picked,
        t!("devices-which-using"),
        liana_ui::component::device::Job::Address,
        facts.clone(),
        |answer| Message::Device(DeviceMessage::Guide(answer)),
        // A Krux reads the address as a code and says whether it is the
        // vault's.
        Some(
            krux.view(crate::talia_krux::address_steps(), None, None)
                .map(Message::Krux),
        ),
    ));
    // Back to the keys, when there was a choice of key.
    devices = devices.push_maybe(back.then(|| {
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
