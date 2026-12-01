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

type Element<'a> = liana_ui::widget::Element<'a, Message>;
