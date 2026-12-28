use iced::widget::container::Style;
use iced::{Background, Border};

use super::palette::ContainerPalette;
use super::Theme;

fn badge(palette: &ContainerPalette) -> Style {
    Style {
        background: Some(Background::Color(palette.background)),
        text_color: palette.text,
        border: Border {
            radius: 25.0.into(),
            width: 1.0,
            color: iced::Color::TRANSPARENT,
            ..Default::default()
        },
        ..Default::default()
    }
}

pub fn simple(theme: &Theme) -> Style {
    badge(&theme.colors.badges.simple)
}

pub fn bitcoin(theme: &Theme) -> Style {
    badge(&theme.colors.badges.bitcoin)
}

pub fn success(theme: &Theme) -> Style {
    badge(&theme.colors.badges.success)
}

pub fn avatar(theme: &Theme) -> Style {
    let palette = &theme.colors.badges.avatar;
    Style {
        background: Some(Background::Color(palette.background)),
        text_color: palette.text,
        border: Border {
            radius: (crate::component::badge::AVATAR_SIZE as f32 / 2.0).into(),
            ..Default::default()
        },
        ..Default::default()
    }
}

/// Talia: the round mark of a history row (component::ledger): the money
/// green or red at a low strength, the arrow in the full colour (decided
/// 2026-11-30).
fn tx_mark(tint: iced::Color, ink: iced::Color) -> Style {
    Style {
        background: Some(Background::Color(tint)),
        text_color: Some(ink),
        border: Border {
            radius: 100.0.into(),
            ..Default::default()
        },
        ..Default::default()
    }
}

pub fn tx_in(theme: &Theme) -> Style {
    tx_mark(theme.colors.glass.tx_in_tint, theme.colors.price.receive)
}

pub fn tx_out(theme: &Theme) -> Style {
    tx_mark(theme.colors.glass.tx_out_tint, theme.colors.price.send)
}

/// Talia: the history marks inside a card (decided 2026-12-01).
pub fn tx_in_on_card(theme: &Theme) -> Style {
    tx_mark(
        theme.colors.glass.tx_in_tint_card,
        theme.colors.price.receive,
    )
}

pub fn tx_out_on_card(theme: &Theme) -> Style {
    tx_mark(theme.colors.glass.tx_out_tint_card, theme.colors.price.send)
}

/// Talia: a refresh is neither money in nor out, so its mark is quiet
/// (decided 2026-12-28): a day of refreshes was a wall of red.
pub fn tx_refresh(theme: &Theme) -> Style {
    tx_mark(
        theme.colors.glass.surface_raised,
        theme.colors.price.refresh,
    )
}
