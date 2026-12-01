use iced::Color;

#[macro_export]
macro_rules! color {
    ($name:ident, $hex:expr) => {
        color!($name, $hex, 1.0);
    };
    ($name:ident, $hex:expr, $a:expr) => {
        pub const $name: iced::Color = iced::Color {
            r: (($hex >> 16) & 0xFF) as f32 / 255.0,
            g: (($hex >> 8) & 0xFF) as f32 / 255.0,
            b: ($hex & 0xFF) as f32 / 255.0,
            a: $a,
        };
    };
}

pub const BLACK: Color = iced::Color::BLACK;
pub const TRANSPARENT: Color = iced::Color::TRANSPARENT;
pub const WHITE: Color = iced::Color::WHITE;

color!(LIGHT_BLACK, 0x01120F);
color!(BUSINESS_BLACK, 0x0F172A);
color!(GREY_7, 0x23312D);
color!(GREY_6, 0x12221E);
color!(GREY_5, 0x1E2D29);
color!(GREY_4, 0x2D3A36);
color!(GREY_3, 0x738983);
color!(GREY_2, 0xC9D1CE);
color!(GREY_1, 0xE5E9E8);
color!(GREEN, 0x16C784);
color!(SUCCESS_GREEN, 0x16C784);
color!(TRANSPARENT_GREEN, 0x16C784, 0.3);
color!(RED, 0xFF4C4C);
color!(ORANGE, 0xF2A900);
color!(BLUE, 0x3A91FF);
// Talia: the iPhone app's tokens the shared pieces draw with (decided
// 2026-11-30). Off-white is every balance and headline; the glass surface is
// the lift of a row under the pointer; the tints are the round history marks;
// the notice colours are the gold banner's fill and frame.
color!(OFF_WHITE, 0xF4F1E8);
color!(GLASS_SURFACE, 0xF4F1E8, 0.07);
color!(GLASS_SURFACE_RAISED, 0xF4F1E8, 0.12);
color!(GLASS_EDGE, 0xF4F1E8, 0.18);
// The tints and the notice fill are the app's see-through colours (green at
// 16%, red at 14%, gold at 10%) already laid over the page's ground: the
// renderer blends a see-through fill far stronger than the phone does.
color!(TX_IN_TINT, 0x0B3D2E);
color!(TX_OUT_TINT, 0x3A1F1F);
// Talia: the same marks on a card (decided 2026-12-01): green at about a
// quarter and red at about a fifth over the card's own ground, so the
// circle shows on the card as the page's does on the page.
color!(TX_IN_TINT_CARD, 0x16573F);
color!(TX_OUT_TINT_CARD, 0x52342F);
color!(NOTICE_FILL, 0x232C17);
color!(NOTICE_EDGE, 0xCB9B1B);
color!(DIALOG_PANEL, 0x0A2A23);
color!(FINGERPRINT_BACKGROUND, 0x062B24);
color!(FINGERPRINT_BORDER, 0x124A38);
color!(FINGERPRINT_TEXT, 0x16C784);
color!(FORM_PLACEHOLDER, 0x738983);
color!(CHECKBOX_BORDER, 0x556762);

// BUSINESS
color!(BUSINESS_BLUE, 0x00BDFF);
color!(BUSINESS_BLUE_50, 0x80DEFF);
color!(BUSINESS_BLUE_DARK, 0x0099CC);
color!(BUSINESS_LIGHT_BLUE, 0xE9F4FF);
color!(BUSINESS_BLUE_SECTION, 0xC1E9F7);
color!(BUSINESS_PILL_SIMPLE, 0x7E889F);
color!(BUSINESS_STEP_TRACK, 0xE2E8F0);
color!(BUSINESS_STEP_LABEL, 0x94A3B8);
color!(TRANSPARENT_BUSINESS_BLUE, 0x00BFFF, 0.15);
color!(LIGHT_BLUE_TINT, 0xE5F5FF);
color!(SOFT_BLUE, 0x66D4FF);
color!(DARK_GREEN, 0x007A33);
color!(LIGHT_BG, 0xF8F8F8);
color!(LIGHT_BG_SECONDARY, 0xE5E5E5);
color!(LIGHT_BG_TERTIARY, 0xD5D5D5);
color!(DARK_TEXT_SECONDARY, 0x101213);
color!(DARK_TEXT_TERTIARY, 0x6B6B6B);
color!(LIGHT_BORDER, 0xA5A5A5);
color!(LIGHT_BORDER_STRONG, 0x7A7A7A);
color!(AMBER, 0xFFC72C);
color!(BLACK_15, 0x000000, 0.15);
color!(BLACK_25, 0x000000, 0.25);
color!(BLACK_30, 0x000000, 0.3);
color!(BLACK_60, 0x000000, 0.6);
color!(BLACK_80, 0x000000, 0.80);

color!(MINUS_RED, 0xFF4C4C);
color!(BUSINESS_PRICE_ZEROES, 0x7E889F);
color!(BUSINESS_PRICE_ZEROES_BLINK, 0x7E889F, 0.8);
pub const BUSINESS_PRICE_SATS: iced::Color = BUSINESS_BLACK;
pub const BUSINESS_PRICE_SATS_BLINK: iced::Color = iced::Color {
    a: 0.95,
    ..BUSINESS_BLACK
};
color!(CARD_TEXT_SECONDARY, 0x738983);
