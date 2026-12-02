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
    let trailing = row![tooltip::tooltip(plain_reason(reason)), reconnect, settings]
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

/// Talia: why the node is away, in the client's words (decided 2026-11-30).
/// The reason comes from the node's connection library and the engine, word
/// for word ("Error setting up Electrum interface: 'Electrum client error:
/// ...'"), so it is read for what it says; the log keeps it as it is.
pub fn plain_reason(reason: &str) -> String {
    let lower = reason.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| lower.contains(w));
    if has(&["still closing"]) {
        t!("node-reason-closing")
    } else if has(&["genesis hash mismatch", "network mismatch"]) {
        t!("node-reason-network")
    } else if has(&["cookie file"]) {
        t!("node-reason-cookie")
    } else if has(&["http error 401", "status code: 401", "unauthorized"]) {
        t!("node-reason-login")
    } else if has(&[
        "connection refused",
        "os error 61)",
        "os error 111)",
        "os error 10061)",
    ]) {
        t!("node-reason-refused")
    } else if has(&[
        "failed to lookup address",
        "nodename nor servname",
        "name or service not known",
        "no such host",
    ]) {
        t!("node-reason-address")
    } else if has(&[
        "network is unreachable",
        "no route to host",
        "os error 51)",
        "os error 65)",
        "os error 101)",
        "os error 113)",
    ]) {
        t!("node-reason-offline")
    } else if has(&[
        "timed out",
        "timeout",
        "temporarily unavailable",
        "would block",
    ]) {
        t!("node-reason-timeout")
    } else if has(&["certificate", "handshake", "tls", "ssl error"]) {
        t!("node-reason-certificate")
    } else {
        t!("node-reason-other")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Talia: the reason behind the info dot says what happened (decided
    /// 2026-11-30).
    #[test]
    fn the_reason_reads_plainly() {
        let cases = [
            (
                "Error setting up Electrum interface: 'Electrum client error: 'I/O error: Connection refused (os error 61)'.'.",
                t!("node-reason-refused"),
            ),
            (
                "I/O error: Resource temporarily unavailable (os error 35)",
                t!("node-reason-timeout"),
            ),
            (
                "I/O error: failed to lookup address information: nodename nor servname provided, or not known",
                t!("node-reason-address"),
            ),
            (
                "I/O error: Network is unreachable (os error 51)",
                t!("node-reason-offline"),
            ),
            (
                "Error setting up Electrum interface: 'Genesis hash mismatch. The genesis hash is expected to be 'a'.'.",
                t!("node-reason-network"),
            ),
            (
                "Error setting up bitcoind interface: 'Network mismatch. We are supposed to run on 'bitcoin' but bitcoind is on 'testnet4'.'.",
                t!("node-reason-network"),
            ),
            (
                "Error setting up bitcoind interface: 'Reading bitcoind cookie file: No such file or directory (os error 2)'.",
                t!("node-reason-cookie"),
            ),
            (
                "SSL error: certificate verify failed",
                t!("node-reason-certificate"),
            ),
            (
                "The last connection to the node is still closing.",
                t!("node-reason-closing"),
            ),
            ("Something new", t!("node-reason-other")),
        ];
        for (raw, plain) in cases {
            assert_eq!(plain_reason(raw), plain, "{raw}");
        }
    }
}
