//! Talia: the notice over every page while the vault is open without its node,
//! as Talia on the iPhone opens a vault without its server (decided
//! 2026-11-30). One sentence, why behind the info dot, Reconnect and the way to
//! the node's settings.

use iced::{widget::row, Alignment, Length};

use liana_ui::{
    component::{
        button::{btn_secondary, btn_tertiary, BtnWidth},
        notice, tooltip,
    },
    spacing::HSpacing,
    theme,
    widget::{Container, Element},
};

use crate::{
    app::{
        menu::{Menu, SettingsOption},
        view::Message,
    },
    t,
};

const PADDING: [u16; 2] = [8 /* Top/Bottom */, 16 /* Left/Right */];

pub fn banner<'a>(reason: &str, reconnecting: bool) -> Element<'a, Message> {
    let reconnect = if reconnecting {
        btn_secondary(None, t!("btn-reconnecting"), BtnWidth::L, None)
    } else {
        btn_secondary(
            None,
            t!("btn-reconnect"),
            BtnWidth::L,
            Some(Message::ReconnectNode),
        )
    };
    let settings = btn_tertiary(
        None,
        t!("menu-settings"),
        BtnWidth::M,
        Some(Message::Menu(Menu::SettingsPreSelected(
            SettingsOption::Node,
        ))),
    );
    let trailing = row![tooltip::tooltip(reason.to_string()), reconnect, settings]
        .spacing(HSpacing::S)
        .align_y(Alignment::Center);
    Container::new(notice::banner(
        notice::warning(),
        t!("node-offline-notice"),
        Some(trailing.into()),
        None,
    ))
    .padding(PADDING)
    .width(Length::Fill)
    .style(theme::container::sidebar)
    .into()
}
