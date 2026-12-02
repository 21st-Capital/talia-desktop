pub mod payment;

use std::time::Duration;

use bitcoin::Amount;
use iced::{
    alignment::Horizontal,
    widget::{column, row},
    Alignment, Length,
};
use liana_i18n::t;

use crate::{
    component::{
        amount::{btc_plain, or_hidden, or_hidden_small, FiatAmount},
        button::{btn_dismiss, btn_go_to_rescan, btn_reset_timelock},
        notice, spinner,
        text::{new, text},
        tooltip::{help_text, tooltip_custom},
    },
    icon,
    spacing::{HSpacing, VSpacing},
    theme,
    widget::{Button, Container, Element},
};
use iced::widget::tooltip;

/// The eye beside the balance: the size of the menu's icons, and room around
/// it so it is easy to hit.
const EYE_SIZE: f32 = 22.0;
const EYE_PADDING: u16 = 6;

/// Which import brought an existing wallet in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WalletOrigin {
    Backup,
    Descriptor,
}

/// Notice prompting a rescan after importing an existing wallet.
pub fn rescan_warning<'a, M: Clone + 'static>(
    origin: WalletOrigin,
    go_to_rescan: M,
    dismiss: M,
) -> Element<'a, M> {
    let warning = match origin {
        WalletOrigin::Backup => t!("home-rescan-warning-backup"),
        WalletOrigin::Descriptor => t!("home-rescan-warning-descriptor"),
    };
    let buttons = row![
        btn_go_to_rescan(Some(go_to_rescan)),
        btn_dismiss(Some(dismiss)),
    ]
    .spacing(HSpacing::S);
    notice::banner(notice::warning(), warning, Some(buttons.into()), None)
}

/// Progress shown while the wallet is not yet synced.
pub enum SyncProgress {
    Blockchain(f64),
    FullScan,
    Transactions,
}

/// Talia: the balance is the hero of Home, as on the iPhone (decided
/// 2026-11-30). The vault's name in a quiet line, the balance under it in the
/// largest type on the page and in one weight, its value in money below. All
/// of it starts on the left, as the desktop page reads (decided 2026-11-30). While `syncing` the figure pulses and the money line is hidden;
/// pair it with [`syncing`] for the progress line.
///
/// Talia: `hidden` writes dots for both figures, and the eye beside the
/// balance (`on_eye`) hides or shows them (decided 2026-12-02).
pub fn balance_hero<'a, M: Clone + 'a, F: Fn(Amount) -> FiatAmount>(
    vault_name: impl std::fmt::Display,
    amount: &Amount,
    to_fiat: Option<F>,
    syncing: bool,
    hidden: bool,
    on_eye: Option<M>,
) -> Element<'a, M> {
    let name = new::caption_semi(vault_name).style(theme::text::secondary);
    let shown = or_hidden(btc_plain(amount), hidden);
    let figure = |style: fn(&theme::Theme) -> iced::widget::text::Style| {
        new::d0(shown.clone())
            .style(style)
            .align_x(Horizontal::Left)
    };
    let figure: Element<'a, M> = if syncing {
        spinner::Carousel::new(
            Duration::from_millis(1000),
            vec![figure(theme::text::hero), figure(theme::text::secondary)],
        )
        .into()
    } else {
        figure(theme::text::hero).into()
    };
    let eye = on_eye.map(|on_eye| {
        let words = if hidden {
            t!("balances-show")
        } else {
            t!("balances-hide")
        };
        tooltip_custom(
            help_text(words),
            Button::new(icon::eye_icon(hidden, EYE_SIZE))
                .padding(EYE_PADDING)
                .style(theme::button::bare)
                .on_press(on_eye),
            tooltip::Position::Bottom,
        )
    });
    // The eye keeps its room: the figure is laid out with that room taken
    // off and wraps before the eye would be squeezed, and the eye stands in
    // the room at its right.
    let figure: Element<'a, M> = match eye {
        Some(eye) => {
            let room = EYE_SIZE + 2.0 * EYE_PADDING as f32 + HSpacing::S.pixels() as f32;
            iced::widget::Stack::with_children(vec![
                Container::new(figure)
                    .padding(iced::Padding {
                        right: room,
                        ..Default::default()
                    })
                    .into(),
                Container::new(eye)
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .align_x(Horizontal::Right)
                    .align_y(iced::alignment::Vertical::Center)
                    .into(),
            ])
            .into()
        }
        None => figure,
    };
    let fiat = to_fiat.filter(|_| !syncing).map(|to_fiat| {
        new::b3(or_hidden_small(to_fiat(*amount).to_display_string(), hidden))
            .style(theme::text::secondary)
    });
    column![name, figure, fiat]
        .spacing(VSpacing::XS)
        .align_x(Horizontal::Left)
        .width(Length::Fill)
        .into()
}

/// The line under the hero for coins no block holds yet:
/// "+0.01 BTC waiting for confirmation", with their value in money.
///
/// Talia: while balances are `hidden`, dots for the amount and no money
/// (decided 2026-12-02).
pub fn unconfirmed_balance<'a, M: 'a>(
    amount: &Amount,
    fiat: Option<String>,
    hidden: bool,
) -> Element<'a, M> {
    let line = t!(
        "home-unconfirmed-amount",
        amount = or_hidden(format!("+{}", btc_plain(amount)), hidden)
    );
    let line = match fiat.filter(|_| !hidden) {
        Some(fiat) => format!("{line} ({fiat})"),
        None => line,
    };
    new::caption(line)
        .style(theme::text::secondary)
        .align_x(Horizontal::Left)
        .width(Length::Fill)
        .into()
}

/// Sync-progress line shown below the balance while the wallet catches up.
pub fn syncing<'a, M: Clone + 'a>(progress: SyncProgress) -> Element<'a, M> {
    let label = match progress {
        SyncProgress::Blockchain(progress) => {
            t!(
                "home-syncing-blockchain",
                progress = format!("{:.2}", 100.0 * progress)
            )
        }
        SyncProgress::FullScan => t!("home-syncing"),
        SyncProgress::Transactions => t!("home-checking-transactions"),
    };

    let line = row![
        new::caption(label).style(theme::text::secondary),
        spinner::typing_text_carousel("...", true, Duration::from_millis(2000), |content| text(
            content
        )
        .style(theme::text::secondary)),
    ]
    .align_y(Alignment::End);
    column![line]
        .align_x(Horizontal::Left)
        .width(Length::Fill)
        .into()
}

/// Talia: the later layer Home's notices are about, the first to open,
/// named as Settings > Vault names the layers (decided 2026-12-01).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpeningLayer {
    /// The vault's only later layer besides the Rescue Key's.
    Only,
    /// The first of several: "Later layer 1".
    First,
    /// 21st Capital's Rescue Key.
    RescueKey,
}

impl OpeningLayer {
    fn name(self) -> String {
        match self {
            Self::Only => t!("home-layer-only"),
            Self::First => t!("policy-later-layer-number", number = 1),
            Self::RescueKey => t!("home-layer-rescue"),
        }
    }
}

/// The gold notice saying how long until the first later layer opens.
pub fn recovery_hint<'a, M: Clone + 'a>(layer: OpeningLayer, time_left: String) -> Element<'a, M> {
    notice::banner(
        notice::clock(),
        t!(
            "home-recovery-left",
            layer = layer.name(),
            units = time_left
        ),
        None,
        None,
    )
}

/// The gold notice that the first later layer is or will soon be open, with
/// a button to reset the timelock for the affected coins.
pub fn recovery_warning<'a, M: Clone + 'static>(
    layer: OpeningLayer,
    coin_count: usize,
    reset: M,
) -> Element<'a, M> {
    notice::banner(
        notice::warning(),
        t!(
            "home-recovery-warning",
            layer = layer.name(),
            count = coin_count
        ),
        Some(btn_reset_timelock(Some(reset), true).into()),
        None,
    )
}
