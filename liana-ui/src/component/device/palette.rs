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

/// Talia: the Coldcards (decided 2026-12-01), read off Coinkite's own
/// simulator: a smoked clear case over a black board, amber type; the Q's
/// colour screen prints amber on black, the keypad models' OLED white.
pub mod coldcard {
    use super::*;
    pub const CASE: [Color; 2] = [rgb(0x3B3C3F), rgb(0x1B1C1E)];
    pub const BOARD: Color = rgb(0x101112);
    pub const PANEL: [Color; 2] = [rgb(0x2B2C2E), rgb(0x1D1E20)];
    pub const KEY: [Color; 2] = [rgb(0x18191A), rgb(0x0B0B0C)];
    pub const KEY_EDGE: Color = rgb(0x4A4B4E);
    pub const LEGEND: Color = rgb(0xE6E6E6);
    pub const FRAME: [Color; 2] = [rgb(0x9A9C9F), rgb(0x5A5C5F)];
    pub const GLASS: Color = rgb(0x000000);
    pub const AMBER: Color = rgb(0xFFAE00);
    pub const AMBER_DIM: Color = rgb(0x523800);
    pub const STATUS: Color = rgb(0x424142);
    pub const SCAN: Color = rgb(0xE5241B);
    pub const PAPER: Color = rgb(0xFFFFFF);
    pub const OLED: Color = rgb(0xFFFFFF);
    pub const MK4_BODY: [Color; 2] = [rgb(0x202123), rgb(0x0E0E0F)];
    pub const MK4_KEY: Color = rgb(0x1A1B1C);
    pub const EDGE: f32 = 0.22;
}

/// Talia: the Blockstream Jades (decided 2026-12-01): a dark shell, a
/// colour screen whose chosen button is Blockstream's green.
pub mod jade {
    use super::*;
    pub const BODY: [Color; 2] = [rgb(0x30343A), rgb(0x121417)];
    pub const BUTTON: [Color; 2] = [rgb(0x45494F), rgb(0x1E2024)];
    pub const BUTTON_EDGE: Color = rgb(0x5A5E64);
    pub const GLASS: Color = rgb(0x000000);
    pub const GREEN: Color = rgb(0x008A63);
    pub const TILE: Color = rgb(0x4A494A);
    pub const LINE: Color = rgb(0x212021);
    pub const GREY: Color = rgb(0xB5B5B5);
    pub const TEXT: Color = rgb(0xFFFFFF);
    pub const SHEEN: [f32; 3] = [0.26, 0.04, 0.1];
}

/// Talia: the Krux (decided 2026-12-01), as its simulator draws it: a dark
/// slab, a camera over a screen of white, cyan, green and red type.
pub mod krux {
    use super::*;
    pub const BODY: [Color; 2] = [rgb(0x3A3B3D), rgb(0x1A1B1C)];
    pub const GLASS: Color = rgb(0x000000);
    pub const LENS: Color = rgb(0x2E2F31);
    pub const TEXT: Color = rgb(0xFFFFFF);
    pub const CYAN: Color = rgb(0x08D6EE);
    pub const GREEN: Color = rgb(0x00FF00);
    pub const RED: Color = rgb(0xFF0000);
    pub const BAR: Color = rgb(0x7B7D7B);
    pub const DIM: Color = rgb(0x9A9A9A);
    pub const SHEEN: [f32; 3] = [0.22, 0.03, 0.08];
}
