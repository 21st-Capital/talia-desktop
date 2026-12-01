use iced::{
    widget::text_input::{Catalog, Status, Style, StyleFn},
    Background, Border,
};

use super::{gloss, palette::TextInput, Theme};

const INPUT_RADIUS: f32 = 4.0;
/// Talia: a field has the buttons' corner and the glass finish, as on the
/// iPhone (decided 2026-11-30). Text fields, the address field and the
/// feerate box all read it here.
pub const FIELD_RADIUS: f32 = 12.0;

/// The corner of a field in this theme.
pub fn field_radius(theme: &Theme) -> f32 {
    if theme.is_business() {
        INPUT_RADIUS
    } else {
        FIELD_RADIUS
    }
}

/// The fill of a field in this theme: Talia's carries the finish.
pub fn field_fill(theme: &Theme, base: iced::Color) -> Background {
    if !theme.is_business() && gloss::is_glass(theme, base) {
        gloss::fill(theme, base, gloss::BUTTON)
    } else {
        Background::Color(base)
    }
}

impl Catalog for Theme {
    type Class<'a> = StyleFn<'a, Self>;

    fn default<'a>() -> Self::Class<'a> {
        Box::new(primary)
    }

    fn style(&self, class: &Self::Class<'_>, status: Status) -> Style {
        self.fade_text_input(class(self, status))
    }
}

pub fn primary(theme: &Theme, status: Status) -> Style {
    text_input(theme, &theme.colors.text_inputs.primary, status)
}

pub fn invalid(theme: &Theme, status: Status) -> Style {
    text_input(theme, &theme.colors.text_inputs.invalid, status)
}

/// Talia takes the placeholder from its field palette, so it stays readable on the
/// field fill; Liana Business keeps its own.
fn placeholder(theme: &Theme, style: Style) -> iced::Color {
    if theme.is_business() {
        crate::color::FORM_PLACEHOLDER
    } else {
        style.placeholder
    }
}

pub fn form(theme: &Theme, status: Status) -> Style {
    let style = primary(theme, status);
    Style {
        placeholder: placeholder(theme, style),
        ..style
    }
}

/// Talia: the amount card's figure: no box, the warm off-white of every
/// balance (decided 2026-11-30).
pub fn hero(theme: &Theme, status: Status) -> Style {
    let style = primary(theme, status);
    Style {
        background: Background::Color(crate::color::TRANSPARENT),
        border: Border::default(),
        placeholder: placeholder(theme, style),
        value: if theme.is_business() {
            style.value
        } else {
            theme.colors.glass.hero
        },
        ..style
    }
}

pub fn fee(theme: &Theme, status: Status) -> Style {
    let style = primary(theme, status);
    Style {
        background: Background::Color(crate::color::TRANSPARENT),
        border: Border::default(),
        placeholder: placeholder(theme, style),
        ..style
    }
}

fn text_input(theme: &Theme, c: &TextInput, status: Status) -> Style {
    let radius = field_radius(theme);
    let active = Style {
        background: field_fill(theme, c.active.background),
        border: if let Some(color) = c.active.border {
            Border {
                radius: radius.into(),
                width: 1.0,
                color,
                ..Default::default()
            }
        } else {
            Border::default()
        },
        icon: c.active.icon,
        placeholder: c.active.placeholder,
        value: c.active.value,
        selection: c.active.selection,
    };

    match status {
        Status::Active | Status::Hovered | Status::Focused { .. } => active,
        Status::Disabled => Style {
            background: field_fill(theme, c.disabled.background),
            border: if let Some(color) = c.disabled.border {
                Border {
                    radius: radius.into(),
                    width: 1.0,
                    color,
                    ..Default::default()
                }
            } else {
                Border::default()
            },
            icon: c.disabled.icon,
            placeholder: c.disabled.placeholder,
            value: c.disabled.value,
            selection: c.disabled.selection,
        },
    }
}
