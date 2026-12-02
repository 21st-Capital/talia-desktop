use iced::widget::text::{Catalog, Style, StyleFn};

use super::Theme;

impl Catalog for Theme {
    type Class<'a> = StyleFn<'a, Self>;

    fn default<'a>() -> Self::Class<'a> {
        Box::new(default)
    }

    fn style(&self, class: &Self::Class<'_>) -> Style {
        self.fade_text(class(self))
    }
}

/// Talia: a text colour that follows the scheme, for a view that hands one
/// colour to several pieces (decided 2026-12-01).
pub type Tone = fn(&Theme) -> Style;

pub fn default(_theme: &Theme) -> Style {
    Style { color: None }
}

pub fn primary(theme: &Theme) -> Style {
    Style {
        color: Some(theme.colors.text.primary),
    }
}

pub fn secondary(theme: &Theme) -> Style {
    Style {
        color: Some(theme.colors.text.secondary),
    }
}

pub fn muted(theme: &Theme) -> Style {
    Style {
        color: Some(theme.colors.text.muted),
    }
}

pub fn tertiary(theme: &Theme) -> Style {
    Style {
        color: Some(theme.colors.text.muted),
    }
}

pub fn border(theme: &Theme) -> Style {
    Style {
        color: Some(theme.colors.text.border),
    }
}

pub fn success(theme: &Theme) -> Style {
    Style {
        color: Some(theme.colors.text.success),
    }
}

pub fn warning(theme: &Theme) -> Style {
    Style {
        color: Some(theme.colors.text.warning),
    }
}

pub fn destructive(theme: &Theme) -> Style {
    Style {
        color: Some(theme.colors.text.warning),
    }
}

pub fn error(theme: &Theme) -> Style {
    Style {
        color: Some(theme.colors.text.error),
    }
}

/// Talia: a field's placeholder, for a field that is drawn and not typed in
/// (decided 2026-11-30).
pub fn field_placeholder(theme: &Theme) -> Style {
    Style {
        color: Some(theme.colors.text_inputs.primary.active.placeholder),
    }
}

/// Talia: the warm off-white of every balance and headline on the iPhone
/// (decided 2026-11-30), its dark ink on paper. Liana's other themes keep
/// their primary colour.
pub fn hero(theme: &Theme) -> Style {
    Style {
        color: Some(if theme.is_business() {
            theme.colors.text.primary
        } else {
            theme.colors.glass.hero
        }),
    }
}

/// Talia: the brand gold as words or an icon (decided 2026-12-01).
pub fn gold(theme: &Theme) -> Style {
    Style {
        color: Some(theme.colors.glass.gold),
    }
}

pub fn accent(theme: &Theme) -> Style {
    Style {
        color: Some(theme.colors.text.accent),
    }
}

pub fn network_banner(theme: &Theme) -> Style {
    Style {
        color: theme.colors.banners.network.text,
    }
}

pub fn card_secondary(theme: &Theme) -> Style {
    Style {
        color: Some(theme.colors.text.card_secondary),
    }
}

pub fn address(theme: &Theme) -> Style {
    Style {
        color: Some(theme.colors.text.address),
    }
}

pub fn address_dimmed(theme: &Theme) -> Style {
    Style {
        color: Some(theme.colors.text.address_dimmed),
    }
}

pub fn custom(color: iced::Color) -> Style {
    Style { color: Some(color) }
}
