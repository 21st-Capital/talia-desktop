use iced::widget::container::Style;
use iced::{Background, Border, Shadow, Vector};

use super::button::BUTTON_RADIUS;
use super::gloss;
use super::palette::ContainerPalette;
use super::styles;
use super::Theme;

pub const CARD_RADIUS: f32 = 16.0;
const NOTE_CARD_RADIUS: f32 = 12.0;

pub const CARD_SHADOW: Shadow = Shadow {
    color: crate::color::BLACK_15,
    offset: Vector { x: 0.0, y: 4.0 },
    blur_radius: 4.0,
};

pub const CARD_SHADOW_HOVER: Shadow = Shadow {
    color: crate::color::BLACK_30,
    offset: Vector { x: 0.0, y: 4.0 },
    blur_radius: 4.0,
};

fn card(theme: &Theme, palette: &ContainerPalette) -> Style {
    Style {
        background: Some(gloss::fill(theme, palette.background, gloss::CARD)),
        text_color: palette.text,
        border: Border {
            radius: CARD_RADIUS.into(),
            width: palette.border.map(|_| 1.0).unwrap_or_default(),
            color: palette.border.unwrap_or_default(),
            ..Default::default()
        },
        ..Default::default()
    }
}

fn card_note(palette: &ContainerPalette) -> Style {
    Style {
        background: Some(Background::Color(palette.background)),
        text_color: palette.text,
        border: Border {
            radius: NOTE_CARD_RADIUS.into(),
            width: palette.border.map(|_| 1.0).unwrap_or_default(),
            color: palette.border.unwrap_or_default(),
            ..Default::default()
        },
        ..Default::default()
    }
}

fn card_with_shadow(theme: &Theme, palette: &ContainerPalette, btn: bool) -> Style {
    let radius = if btn { BUTTON_RADIUS } else { CARD_RADIUS }.into();
    let glass = gloss::is_glass(theme, palette.background);
    Style {
        background: Some(gloss::fill(theme, palette.background, gloss::CARD)),
        text_color: palette.text,
        border: if let Some(color) = palette.border {
            Border {
                radius,
                width: 1.0,
                // Talia: the pane's light edge replaces the hairline.
                color: if glass {
                    gloss::edge(theme, palette.background)
                } else {
                    color
                },
                ..Default::default()
            }
        } else {
            Border {
                radius,
                ..Default::default()
            }
        },
        shadow: theme.colors.glass.shadow,
        snap: false,
    }
}

pub fn simple(theme: &Theme) -> Style {
    card_with_shadow(theme, &theme.colors.cards.simple, false)
}

/// Talia: the hairline that parts a card in two, or two groups on the page:
/// the card's own edge colour, drawn as a one-pixel fill (decided
/// 2026-11-30).
pub fn hairline(theme: &Theme) -> Style {
    Style {
        background: theme.colors.cards.simple.border.map(Background::Color),
        ..Default::default()
    }
}

/// Talia: the band behind every other row of the history list: the card's
/// own colour at part strength, flat and without an edge, so it follows the
/// card in a light theme too (decided 2026-12-01).
pub fn band(theme: &Theme) -> Style {
    Style {
        background: Some(Background::Color(iced::Color {
            a: 0.6,
            ..theme.colors.cards.simple.background
        })),
        border: Border {
            radius: BUTTON_RADIUS.into(),
            ..Default::default()
        },
        ..Default::default()
    }
}

pub fn button_simple(theme: &Theme) -> Style {
    card_with_shadow(theme, &theme.colors.cards.simple, true)
}

fn note_or_callout(theme: &Theme, palette: &ContainerPalette) -> Style {
    if theme.is_business() {
        card_note(palette)
    } else {
        let mut c = card(theme, palette);
        c.border.width = theme.button_border_width;
        c
    }
}

pub fn soft_warning(theme: &Theme) -> Style {
    note_or_callout(theme, &theme.colors.cards.soft_warning)
}

pub fn info(theme: &Theme) -> Style {
    note_or_callout(theme, &theme.colors.cards.info)
}

pub fn success(theme: &Theme) -> Style {
    match theme.colors.cards.success {
        Some(palette) => card_note(&palette),
        None => card_with_shadow(theme, &theme.colors.cards.simple, false),
    }
}

/// Talia: the gold-framed notice (component::notice), the iPhone app's
/// NoticeBanner: gold at a tenth over the page, a darker gold frame
/// (decided 2026-11-30).
pub fn notice(theme: &Theme) -> Style {
    Style {
        background: Some(Background::Color(theme.colors.glass.notice_fill)),
        border: Border {
            radius: BUTTON_RADIUS.into(),
            width: 1.0,
            color: theme.colors.glass.notice_edge,
            ..Default::default()
        },
        ..Default::default()
    }
}

/// Talia: the panel of a dialog (component::dialog): the card's finish on a
/// solid ground, the phone's larger corner and its light edge (decided
/// 2026-11-30).
pub const DIALOG_RADIUS: f32 = 20.0;

pub fn dialog(theme: &Theme) -> Style {
    if theme.is_business() {
        return modal(theme);
    }
    let glass = &theme.colors.glass;
    Style {
        background: Some(gloss::fill(theme, glass.dialog, gloss::CARD)),
        border: Border {
            radius: DIALOG_RADIUS.into(),
            width: 1.0,
            color: glass.dialog_edge,
            ..Default::default()
        },
        shadow: glass.shadow_raised,
        ..Default::default()
    }
}

#[rustfmt::skip]
styles!(
    themed card,
    cards,
    [
        transparent,
        modal,
        border,
        invalid,
        legacy_warning,
        warning,
        error,
        section,
        flat,
    ]
);
