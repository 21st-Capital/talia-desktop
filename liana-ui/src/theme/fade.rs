//! Talia: a dialog's panel fading in (decided 2026-12-01).
//!
//! The renderer cannot draw a subtree at an opacity, so a fading panel is
//! drawn with a theme whose [`Theme::opacity`] is under 1: every style the
//! theme hands out is worked out as always, then its colours are thinned
//! here. At 1, which is every theme outside a fade, nothing is touched.
//!
//! A picture that brings its own colours (a multi-colour drawing, a photo)
//! has no style to thin and is there from the first frame.
use iced::widget::{
    button, checkbox, container, pick_list, progress_bar, qr_code, radio, rule, scrollable, svg,
    text, text_input, toggler,
};
use iced::{Border, Color, Shadow};

use super::Theme;

impl Theme {
    /// This theme, drawing everything at `opacity` (0 to 1).
    pub fn faded(&self, opacity: f32) -> Self {
        Self {
            opacity: (self.opacity * opacity).clamp(0.0, 1.0),
            ..*self
        }
    }

    /// Whether this theme draws at full strength: no fade is running.
    pub(super) fn is_solid(&self) -> bool {
        self.opacity >= 1.0
    }

    fn thin(&self, color: Color) -> Color {
        color.scale_alpha(self.opacity)
    }

    fn thin_border(&self, border: Border) -> Border {
        Border {
            color: self.thin(border.color),
            ..border
        }
    }

    fn thin_shadow(&self, shadow: Shadow) -> Shadow {
        Shadow {
            color: self.thin(shadow.color),
            ..shadow
        }
    }

    pub(super) fn fade_container(&self, style: container::Style) -> container::Style {
        if self.is_solid() {
            return style;
        }
        container::Style {
            text_color: style.text_color.map(|c| self.thin(c)),
            background: style.background.map(|b| b.scale_alpha(self.opacity)),
            border: self.thin_border(style.border),
            shadow: self.thin_shadow(style.shadow),
            ..style
        }
    }

    pub(super) fn fade_text(&self, style: text::Style) -> text::Style {
        if self.is_solid() {
            return style;
        }
        text::Style {
            color: style.color.map(|c| self.thin(c)),
        }
    }

    pub(super) fn fade_button(&self, style: button::Style) -> button::Style {
        if self.is_solid() {
            return style;
        }
        button::Style {
            background: style.background.map(|b| b.scale_alpha(self.opacity)),
            text_color: self.thin(style.text_color),
            border: self.thin_border(style.border),
            shadow: self.thin_shadow(style.shadow),
            ..style
        }
    }

    pub(super) fn fade_text_input(&self, style: text_input::Style) -> text_input::Style {
        if self.is_solid() {
            return style;
        }
        text_input::Style {
            background: style.background.scale_alpha(self.opacity),
            border: self.thin_border(style.border),
            icon: self.thin(style.icon),
            placeholder: self.thin(style.placeholder),
            value: self.thin(style.value),
            selection: self.thin(style.selection),
        }
    }

    pub(super) fn fade_svg(&self, style: svg::Style) -> svg::Style {
        if self.is_solid() {
            return style;
        }
        svg::Style {
            color: style.color.map(|c| self.thin(c)),
        }
    }

    pub(super) fn fade_checkbox(&self, style: checkbox::Style) -> checkbox::Style {
        if self.is_solid() {
            return style;
        }
        checkbox::Style {
            background: style.background.scale_alpha(self.opacity),
            icon_color: self.thin(style.icon_color),
            border: self.thin_border(style.border),
            text_color: style.text_color.map(|c| self.thin(c)),
        }
    }

    pub(super) fn fade_radio(&self, style: radio::Style) -> radio::Style {
        if self.is_solid() {
            return style;
        }
        radio::Style {
            background: style.background.scale_alpha(self.opacity),
            dot_color: self.thin(style.dot_color),
            border_color: self.thin(style.border_color),
            text_color: style.text_color.map(|c| self.thin(c)),
            ..style
        }
    }

    pub(super) fn fade_rule(&self, style: rule::Style) -> rule::Style {
        if self.is_solid() {
            return style;
        }
        rule::Style {
            color: self.thin(style.color),
            ..style
        }
    }

    pub(super) fn fade_scrollable(&self, style: scrollable::Style) -> scrollable::Style {
        if self.is_solid() {
            return style;
        }
        let rail = |rail: scrollable::Rail| scrollable::Rail {
            background: rail.background.map(|b| b.scale_alpha(self.opacity)),
            border: self.thin_border(rail.border),
            scroller: scrollable::Scroller {
                background: rail.scroller.background.scale_alpha(self.opacity),
                border: self.thin_border(rail.scroller.border),
            },
        };
        scrollable::Style {
            container: self.fade_container(style.container),
            vertical_rail: rail(style.vertical_rail),
            horizontal_rail: rail(style.horizontal_rail),
            gap: style.gap.map(|b| b.scale_alpha(self.opacity)),
            ..style
        }
    }

    pub(super) fn fade_progress_bar(&self, style: progress_bar::Style) -> progress_bar::Style {
        if self.is_solid() {
            return style;
        }
        progress_bar::Style {
            background: style.background.scale_alpha(self.opacity),
            bar: style.bar.scale_alpha(self.opacity),
            border: self.thin_border(style.border),
        }
    }

    pub(super) fn fade_toggler(&self, style: toggler::Style) -> toggler::Style {
        if self.is_solid() {
            return style;
        }
        toggler::Style {
            background: style.background.scale_alpha(self.opacity),
            background_border_color: self.thin(style.background_border_color),
            foreground: style.foreground.scale_alpha(self.opacity),
            foreground_border_color: self.thin(style.foreground_border_color),
            text_color: style.text_color.map(|c| self.thin(c)),
            ..style
        }
    }

    pub(super) fn fade_qr_code(&self, style: qr_code::Style) -> qr_code::Style {
        if self.is_solid() {
            return style;
        }
        qr_code::Style {
            cell: self.thin(style.cell),
            background: self.thin(style.background),
        }
    }

    pub(super) fn fade_pick_list(&self, style: pick_list::Style) -> pick_list::Style {
        if self.is_solid() {
            return style;
        }
        pick_list::Style {
            text_color: self.thin(style.text_color),
            placeholder_color: self.thin(style.placeholder_color),
            handle_color: self.thin(style.handle_color),
            background: style.background.scale_alpha(self.opacity),
            border: self.thin_border(style.border),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_solid_theme_hands_its_styles_out_untouched() {
        let theme = Theme::default();
        let style = crate::theme::card::simple(&theme);
        assert_eq!(theme.fade_container(style), style);
    }

    #[test]
    fn a_faded_theme_thins_every_colour_and_nothing_else() {
        let theme = Theme::default().faded(0.5);
        // As a widget asks: through the theme's catalog.
        let class: button::StyleFn<'_, Theme> = Box::new(crate::theme::button::primary);
        let status = button::Status::Active;
        let solid = button::Catalog::style(&Theme::default(), &class, status);
        let faded = button::Catalog::style(&theme, &class, status);
        assert_eq!(faded.text_color.a, solid.text_color.a * 0.5);
        assert_eq!(faded.border.radius, solid.border.radius);
        assert_eq!(faded.border.width, solid.border.width);
        // The style is worked out from the palette as always: only its
        // result is thinned.
        assert_eq!(
            (faded.text_color.r, faded.text_color.g, faded.text_color.b),
            (solid.text_color.r, solid.text_color.g, solid.text_color.b)
        );
    }

    #[test]
    fn fading_never_leaves_zero_to_one() {
        let theme = Theme::default();
        assert_eq!(theme.faded(7.0).opacity, 1.0);
        assert_eq!(theme.faded(-1.0).opacity, 0.0);
        assert_eq!(theme.faded(0.5).faded(0.5).opacity, 0.25);
    }
}
