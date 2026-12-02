use iced::{widget::container::Style, Background, Border};

use super::{palette::ContainerPalette, styles};

fn builder(palette: &ContainerPalette) -> Style {
    Style {
        background: Some(Background::Color(palette.background)),
        text_color: palette.text,
        border: Border {
            radius: 25.0.into(),
            width: 2.0,
            color: palette.border.unwrap_or_default(),
            ..Default::default()
        },
        ..Default::default()
    }
}

#[rustfmt::skip]
styles!(
    builder,
    pills,
    [
        simple,
        simple_fill,
        success,
        warning,
        soft_warning,
        role_manager,
        role_participant,
        internal,
        external,
        safety_net,
    ]
);

pub fn fingerprint(theme: &crate::theme::Theme) -> ::iced::widget::container::Style {
    let palette = &theme.colors.pills.fingerprint;
    Style {
        background: Some(Background::Color(palette.background)),
        text_color: palette.text,
        border: Border {
            radius: 25.0.into(),
            width: 2.0,
            color: palette.border.unwrap_or_default(),
            ..Default::default()
        },
        shadow: theme.colors.glass.shadow,
        ..Default::default()
    }
}

/// Talia: the iPhone's GoldChip ("MOST POPULAR"): the brand gold at 14%
/// behind gold words, round ends, no edge (decided 2026-12-02).
pub fn gold_chip(theme: &crate::theme::Theme) -> Style {
    let gold = theme.colors.glass.gold;
    Style {
        background: Some(Background::Color(::iced::Color { a: 0.14, ..gold })),
        text_color: Some(gold),
        border: Border {
            radius: 25.0.into(),
            ..Default::default()
        },
        ..Default::default()
    }
}
