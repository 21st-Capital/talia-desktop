//! Talia: the iPhone app's glass finish, as far as iced can draw it.
//!
//! The app lays three layers over every tile, button and card: a brand-green
//! glow rising from the top edge, a sheen where the light catches the top-left,
//! and a pane edge. iced fills a widget with one colour or one linear gradient,
//! so the glow and the sheen become a single gradient from the top-left, and the
//! edge a single border colour. Every stop is a solid colour worked out from the
//! fill, so nothing behind the widget shows through.
//!
//! Talia: on the light paper the phone's glass is a white pane with the faint
//! green glow and a darker hairline, so the light scheme has its own recipe
//! below and keeps the palette's edges (decided 2026-12-01).
use crate::color;
use iced::{gradient, Background, Color, Radians};

use super::Theme;

color!(GLOW, 0x124A38);
color!(LIGHT, 0xF4F1E8);
color!(SHADE, 0x01120F);
// The glow at the top of a page, already laid over the ground.
color!(PAGE_GLOW, 0x0E3B2E);

/// How much of the finish a card or a list row carries: the app's own number.
pub const CARD: f32 = 0.3;
/// Buttons and fields are smaller than cards and larger than the app's icon tiles.
pub const BUTTON: f32 = 0.6;

fn mix(a: Color, b: Color, t: f32) -> Color {
    Color {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: 1.0,
    }
}

fn luma(c: Color) -> f32 {
    0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b
}

/// A dark, opaque fill: the only kind that carries the glow and the light
/// edge. On the light scheme nothing does: every pane keeps the palette's
/// own edge there.
pub fn is_glass(theme: &Theme, base: Color) -> bool {
    !theme.is_light() && base.a >= 1.0 && luma(base) < 0.3
}

/// The fill with the finish on it. See-through fills are left alone, a white
/// button only gets a faint shade, and a status colour gets the sheen but no glow.
pub fn fill(theme: &Theme, base: Color, strength: f32) -> Background {
    if base.a < 1.0 {
        return Background::Color(base);
    }
    let g = &theme.colors.glass;
    let (start, middle, end) = if theme.is_light() {
        light_stops(theme, base, strength)
    } else if luma(base) < 0.3 {
        (
            mix(mix(base, g.glow, 0.5 * strength), g.light, 0.16 * strength),
            mix(mix(base, g.glow, 0.3 * strength), g.light, 0.03 * strength),
            mix(base, g.glow, 0.1 * strength),
        )
    } else if luma(base) > 0.8 {
        (base, base, mix(base, g.shade, 0.07))
    } else {
        (
            mix(base, g.light, 0.16 * strength),
            mix(base, g.light, 0.03 * strength),
            base,
        )
    };
    // From the top-left corner to the bottom-right one.
    gradient::Linear::new(Radians(std::f32::consts::PI * 0.75))
        .add_stop(0.0, start)
        .add_stop(0.5, middle)
        .add_stop(1.0, end)
        .into()
}

/// Talia: the phone's glass on paper (decided 2026-12-01). A white pane
/// carries a breath of the brand green at its lit corner; a dark one (the
/// black button) a white sheen; a status colour the sheen alone.
fn light_stops(theme: &Theme, base: Color, strength: f32) -> (Color, Color, Color) {
    let g = &theme.colors.glass;
    if luma(base) > 0.8 {
        (
            mix(base, g.glow, 0.12 * strength),
            mix(base, g.glow, 0.02 * strength),
            mix(base, g.shade, 0.015),
        )
    } else {
        (
            mix(base, g.light, 0.14 * strength),
            mix(base, g.light, 0.03 * strength),
            base,
        )
    }
}

/// Talia: `amount` of `over` laid on `base`, as the phone lays a see-through
/// token over the card under it (decided 2026-12-01).
pub fn over(base: Color, over: Color, amount: f32) -> Color {
    mix(base, over, amount)
}

/// The light edge of a pane, between the app's bright top and dim bottom.
/// On paper, the darker hairline the phone's pane shows.
pub fn edge(theme: &Theme, base: Color) -> Color {
    if theme.is_light() {
        mix(base, theme.colors.glass.shade, 0.14)
    } else {
        mix(base, theme.colors.glass.light, 0.18)
    }
}

/// The dark scheme's pane edge, for a palette that is still being built.
pub fn dark_edge(base: Color) -> Color {
    mix(base, LIGHT, 0.18)
}

/// The soft brand glow at the top of a page, fading into the ground.
pub fn page(theme: &Theme, ground: Color) -> Background {
    gradient::Linear::new(Radians(std::f32::consts::PI))
        .add_stop(0.0, theme.colors.glass.page_glow)
        .add_stop(0.45, ground)
        .add_stop(1.0, ground)
        .into()
}
