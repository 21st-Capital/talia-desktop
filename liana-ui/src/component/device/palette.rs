//! The colours of the signing devices Talia draws, in one place (decided
//! 2026-11-30, the iPhone app's `deviceArtPalette`).
//!
//! The one exception to "colours come from the theme": these are the
//! products' own colours, read off photos of the devices and the makers'
//! renders, and they do not change with the app's palette. An E Ink screen
//! is pale on a dark page too, a Nano X is black glass, a BitBox02 Nova is
//! orange. Everything else in the drawings (the lit outline, the plain slab
//! of a Ledger of unknown model, the outlines in a list row) uses the
//! theme's tokens.

use iced::Color;

const fn rgb(hex: u32) -> Color {
    rgba(hex, 1.0)
}

const fn rgba(hex: u32, a: f32) -> Color {
    Color {
        r: ((hex >> 16) & 0xFF) as f32 / 255.0,
        g: ((hex >> 8) & 0xFF) as f32 / 255.0,
        b: (hex & 0xFF) as f32 / 255.0,
        a,
    }
}

/// The white of every product sheen, at a strength.
pub const fn sheen(strength: f32) -> Color {
    rgba(0xFFFFFF, strength)
}

/// The E Ink of the touchscreen Ledgers (Nano Gen5, Flex, Stax).
pub mod eink {
    use super::*;
    pub const PAPER: Color = rgb(0xD2DAD5);
    pub const INK: Color = rgb(0x1A1C1B);
    pub const DOTS: Color = rgb(0x5C6662);
}

/// The Nano Gen5.
pub mod gen5 {
    use super::*;
    pub const BODY: [Color; 2] = [rgb(0x464B52), rgb(0x1D2023)];
    pub const SEAM: Color = rgb(0x101312);
    pub const SILVER: [Color; 2] = [rgb(0xE2E2E2), rgb(0xA3A3A3)];
    pub const SILVER_EDGE: Color = rgb(0x8F8F8F);
    pub const PIXEL: Color = rgb(0x2A2A2A);
    pub const MARK: f32 = 0.22;
    pub const SHEEN: [f32; 3] = [0.38, 0.06, 0.14];
}

/// The Ledger Flex: graphite with the copper chin.
pub mod flex {
    use super::*;
    pub const BODY: [Color; 2] = [rgb(0x3A3D41), rgb(0x1C1E21)];
    pub const BEZEL: Color = rgb(0x0C0D0E);
    pub const ORANGE: [Color; 2] = [rgb(0xF0803A), rgb(0xC9551A)];
    pub const MARK_INK: Color = rgb(0x3A1F0E);
    pub const CHIN_EDGE: f32 = 0.18;
    pub const SHEEN: [f32; 3] = [0.3, 0.05, 0.12];
}

/// The Ledger Stax: a dark green-black frame, the E Ink curving round the
/// right edge.
pub mod stax {
    use super::*;
    pub const FRAME: [Color; 2] = [rgb(0x2C3B35), rgb(0x0B1512)];
    pub const BEZEL: Color = rgb(0x0A0D0C);
    pub const SPINE: [Color; 2] = [rgb(0x9FA8A3), rgb(0x5E6964)];
    pub const BUTTON: [Color; 2] = [rgb(0x5C6B65), rgb(0x2B3632)];
    pub const SHEEN: [f32; 3] = [0.28, 0.05, 0.14];
}

/// The Nano X: black glass, a brushed-metal swivel cover.
pub mod nano_x {
    use super::*;
    pub const GLASS: [Color; 2] = [rgb(0x262729), rgb(0x09090A)];
    pub const BUTTON_FILL: Color = rgb(0x050505);
    pub const BUTTON_RIM: Color = rgb(0x303134);
    pub const METAL: [Color; 2] = [rgb(0xC9CACD), rgb(0x85878B)];
    pub const METAL_EDGE: Color = rgb(0xDEDFE1);
    pub const CAP: Color = rgb(0x9C9EA2);
    pub const CAP_RIM: Color = rgb(0xD4D5D8);
    pub const CAP_INNER: Color = rgb(0x8A8C90);
    /// The OLED's white.
    pub const PIXEL: Color = rgb(0xFFFFFF);
    pub const EDGE: f32 = 0.14;
    pub const BUTTON_RING: f32 = 0.08;
    pub const COVER_LINE: f32 = 0.35;
}

/// The BitBox02 Nova: orange, black glass, a pale cyan OLED.
pub mod nova {
    use super::*;
    pub const BODY: [Color; 2] = [rgb(0xF08A2A), rgb(0xC2621A)];
    pub const GLASS: [Color; 2] = [rgb(0x141516), rgb(0x050506)];
    pub const OLED: Color = rgb(0xCDEFEA);
    pub const PLUG: [Color; 2] = [rgb(0xCFCFD1), rgb(0x8E8F93)];
    pub const MARK: f32 = 0.22;
    pub const SHEEN: [f32; 3] = [0.16, 0.02, 0.0];
}
