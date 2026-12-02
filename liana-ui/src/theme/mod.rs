pub mod amount;
pub mod appearance;
pub mod badge;
pub mod banner;
pub mod button;
pub mod card;
pub mod checkbox;
pub mod combobox;
pub mod container;
pub mod context_menu;
mod fade;
pub mod gloss;
pub mod notification;
pub mod overlay;
pub mod palette;
pub mod pane_grid;
pub mod pick_list;
pub mod pill;
pub mod progress_bar;
pub mod qr_code;
pub mod radio;
pub mod rule;
pub mod scrollable;
pub mod slider;
pub mod svg;
pub mod text;
pub mod text_input;
pub mod toggler;

/// Generate the boilerplate `pub fn <variant>(&Theme) -> Style` style
/// functions for a theme submodule.
///
/// Most theme submodules (`pill`, `badge`, `banner`, `notification`, parts of
/// `card`, ...) follow the same shape: a private `<builder>(&ContainerPalette)
/// -> Style` constructor, and one public `pub fn <variant>(theme: &Theme) -> Style`
/// per variant that just looks up the matching palette and forwards it to the
/// builder. This macro emits those forwarders.
///
/// # Parameters
///
/// - `$builder`     — ident of the in-scope private builder fn taking the
///   palette and returning a `Style`.
/// - `$palette_group` — ident of the field on [`palette::Palette`] holding the
///   group of variants (e.g. `pills`, `badges`, `banners`).
/// - `[$name, ...]` — bracketed list of variant idents. Each must be both a
///   field on the palette group struct and the name of the
///   public function the macro will generate.
///
/// # Requirements at the call site
///
/// Only the `$builder` fn needs to be in scope (typically defined as a private
/// fn in the same module). `Theme` and `Style` are referenced through absolute
/// paths inside the macro — no extra `use`s required. Just import the macro
/// itself: `use super::styles;`.
///
/// # Example
///
/// ```ignore
/// // In theme/badge.rs
/// use super::styles;
/// use super::palette::ContainerPalette;
///
/// fn badge(palette: &ContainerPalette) -> iced::widget::container::Style { /* ... */ }
///
/// styles!(badge, badges, [simple, bitcoin]);
/// ```
///
/// expands to:
///
/// ```ignore
/// pub fn simple(theme: &crate::theme::Theme) -> iced::widget::container::Style {
///     badge(&theme.colors.badges.simple)
/// }
/// pub fn bitcoin(theme: &crate::theme::Theme) -> iced::widget::container::Style {
///     badge(&theme.colors.badges.bitcoin)
/// }
/// ```
macro_rules! styles {
    // Talia: a builder that also reads the theme (its scheme), as
    // `fn builder(&Theme, &ContainerPalette) -> Style` (decided 2026-12-01).
    (themed $builder:ident, $palette_group:ident, [$($name:ident),* $(,)?]) => {
        $(
            pub fn $name(theme: &$crate::theme::Theme) -> ::iced::widget::container::Style {
                $builder(theme, &theme.colors.$palette_group.$name)
            }
        )*
    };
    ($builder:ident, $palette_group:ident, [$($name:ident),* $(,)?]) => {
        $(
            pub fn $name(theme: &$crate::theme::Theme) -> ::iced::widget::container::Style {
                $builder(&theme.colors.$palette_group.$name)
            }
        )*
    };
}

pub(crate) use styles;

#[derive(Debug, Copy, Clone, PartialEq)]
pub enum ThemeVariant {
    Wallet,
    Business,
}

pub use appearance::{Appearance, Scheme};

#[derive(Debug, Copy, Clone)]
pub struct Theme {
    pub colors: palette::Palette,
    pub button_border_width: f32,
    pub variant: ThemeVariant,
    /// Talia: the palette drawn, dark or light (decided 2026-12-01).
    pub scheme: Scheme,
    /// Talia: the person chose System, so the window follows the computer's
    /// appearance too (its title bar), and this theme was picked from it.
    pub follows_system: bool,
    /// Talia: how solid everything is drawn, 1 everywhere but on a dialog's
    /// panel while it fades in (see `fade`, decided 2026-12-01).
    pub opacity: f32,
}

impl Default for Theme {
    fn default() -> Self {
        Self::talia(Scheme::Dark)
    }
}

impl Theme {
    /// Talia's theme in one scheme: the dark palette, or the light one
    /// mapped from the iPhone app's `lightPalette` (decided 2026-12-01).
    pub fn talia(scheme: Scheme) -> Self {
        Self {
            colors: match scheme {
                Scheme::Dark => palette::Palette::liana(),
                Scheme::Light => palette::Palette::talia_light(),
            },
            button_border_width: 1.0,
            variant: ThemeVariant::Wallet,
            scheme,
            follows_system: false,
            opacity: 1.0,
        }
    }

    /// Talia's theme as the person chose it in Settings: Light, Dark, or
    /// the computer's own appearance (see [`appearance`]).
    pub fn current() -> Self {
        Self {
            follows_system: appearance::get() == Appearance::System,
            ..Self::talia(appearance::scheme())
        }
    }

    /// Creates the Liana Business theme (light mode with cyan-blue accent)
    pub fn business() -> Self {
        Self {
            colors: palette::Palette::business(),
            button_border_width: 3.0,
            variant: ThemeVariant::Business,
            scheme: Scheme::Light,
            follows_system: false,
            opacity: 1.0,
        }
    }

    pub fn is_business(&self) -> bool {
        self.variant == ThemeVariant::Business
    }

    /// Talia's light scheme. Liana Business is light too, but draws its own
    /// way, so it is not counted here.
    pub fn is_light(&self) -> bool {
        !self.is_business() && self.scheme == Scheme::Light
    }
}

impl iced::theme::Base for Theme {
    fn default(preference: iced::theme::Mode) -> Self {
        match preference {
            iced::theme::Mode::Light => Self::talia(Scheme::Light),
            _ => <Self as Default>::default(),
        }
    }

    /// Talia: the window's own parts (its title bar) take the scheme; when
    /// the person chose System, the window follows the computer (decided
    /// 2026-12-01). Liana Business stays light.
    fn mode(&self) -> iced::theme::Mode {
        if self.is_business() {
            iced::theme::Mode::Light
        } else if self.follows_system {
            iced::theme::Mode::None
        } else {
            match self.scheme {
                Scheme::Dark => iced::theme::Mode::Dark,
                Scheme::Light => iced::theme::Mode::Light,
            }
        }
    }

    fn base(&self) -> iced::theme::Style {
        iced::theme::Style {
            background_color: self.colors.general.background,
            text_color: self.colors.text.primary,
        }
    }

    fn palette(&self) -> Option<iced::theme::Palette> {
        None
    }

    fn name(&self) -> &str {
        "Liana"
    }
}
