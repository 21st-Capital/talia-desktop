//! Talia: "Rename this key?" (decided 2026-12-01), the dialog after
//! "Replace device": the key's label in one field, "Save" and "Keep name".
//! No paragraph: the title is the question.

use liana_ui::component::{dialog, form};

use crate::app::view::{DeviceMessage, Message};
use crate::t;

pub fn rename_key_dialog<'a>(label: &'a form::Value<String>, saving: bool) -> Element<'a> {
    let save = (!saving && !label.value.trim().is_empty())
        .then_some(Message::Device(DeviceMessage::SaveName));
    let field = form::Form::new(t!("settings-key-label"), label, |value| {
        Message::Device(DeviceMessage::Rename(value))
    })
    .on_submit_maybe(save.clone());
    dialog::dialog_with_body(
        t!("rename-key-title"),
        Some(field.into()),
        vec![
            dialog::primary(t!("btn-save"), save),
            dialog::neutral(
                t!("rename-key-keep"),
                Some(Message::Device(DeviceMessage::KeepName)),
            ),
        ],
    )
}

/// Talia: "This key is on a Coldcard" (decided 2026-12-02): a plugged-in
/// device proved a key the vault keeps on another device. One line names
/// the kept one; "Replace" leads to "Rename this key?", "Keep" keeps it.
pub fn replace_device_dialog<'a>(
    old: liana_ui::component::device::Model,
    new: liana_ui::component::device::Model,
) -> Element<'a> {
    // Without the isolation marks Fluent sets around a name, which keep
    // a line from wrapping before it.
    let plain = crate::app::talia_account::plain;
    dialog::dialog(
        plain(t!("replace-device-title", device = new.name())),
        Some(plain(t!(
            "replace-device-line",
            old = old.name(),
            new = new.name()
        ))),
        vec![
            dialog::primary(
                t!("btn-replace"),
                Some(Message::Device(DeviceMessage::ReplaceDevice)),
            ),
            dialog::neutral(
                plain(t!("replace-device-keep", device = old.name())),
                Some(Message::Device(DeviceMessage::KeepDevice)),
            ),
        ],
    )
}

type Element<'a> = liana_ui::widget::Element<'a, Message>;
