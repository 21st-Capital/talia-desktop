pub use iced::widget::overlay::menu::Catalog;
use iced::widget::overlay::menu::{Style, StyleFn};

use super::Theme;

impl Catalog for Theme {
    type Class<'a> = StyleFn<'a, Self>;

    fn default<'a>() -> <Self as Catalog>::Class<'a> {
        Box::new(primary)
    }

    fn style(&self, class: &<Self as Catalog>::Class<'_>) -> Style {
        class(self)
    }
}

/// Talia: a menu that opens over the page (the right-click Copy / Paste
/// menu) looks like the app's dropdown menus: their fill, edge, corners and
/// shadow (decided 2026-11-30). It was a pill with the field's padding.
pub fn primary(theme: &Theme) -> Style {
    super::combobox::menu(theme)
}
