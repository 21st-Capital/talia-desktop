use super::{scale::*, text_roles};
use crate::font;

// Talia: every role is set at a step of the type scale (`super::scale`,
// decided 2026-11-30). The role names are Liana's, kept so shared code needs
// no change; what matters is the step each one resolves to:
//
//   HERO     d0
//   TITLE    d2 d3 d4, h1 h2 h2_semi, b0 b1 b1_bold b2 b2_medium
//   HEADING  h3 h3_semi, b3 b3_medium, b4 b4_medium b4_bold, mono_large, button_text_wide
//   BODY     b5_medium b5_bold, caption caption_semi, mono, button_text
//   SMALL    small_caption, label, mono_small, button_text_compact
//
// New code picks a role by its step: `d2` for a page's title, `h3_semi` for
// a heading, `caption` for a sentence, `small_caption` for a second line.
//
// Each entry expands to:
//
//     pub const D2_SPEC: TextSpec = TextSpec {
//         size: Some(32),
//         font: font::MANROPE_BOLD,
//     };
//
//     pub fn d2<'a>(content: impl Display) -> iced::widget::Text<'a, Theme> {
//         apply(content, D2_SPEC)
//     }
#[rustfmt::skip]
text_roles! {
    d0,                     D0_SPEC,                    font::MANROPE_BOLD,     HERO;
    d2,                     D2_SPEC,                    font::MANROPE_BOLD,     TITLE;
    d3,                     D3_SPEC,                    font::MANROPE_BOLD,     TITLE;
    d4,                     D4_SPEC,                    font::MANROPE_BOLD,     TITLE;
    h1,                     H1_SPEC,                    font::MANROPE_MEDIUM,   TITLE;
    h2,                     H2_SPEC,                    font::MANROPE_MEDIUM,   TITLE;
    h2_semi,                H2_SEMI_SPEC,               font::MANROPE_SEMIBOLD, TITLE;
    h3,                     H3_SPEC,                    font::MANROPE_MEDIUM,   HEADING;
    h3_semi,                H3_SEMI_SPEC,               font::MANROPE_SEMIBOLD, HEADING;
    b0,                     B0_SPEC,                    font::REGULAR,          TITLE;
    b1,                     B1_SPEC,                    font::REGULAR,          TITLE;
    b1_bold,                B1_BOLD_SPEC,               font::BOLD,             TITLE;
    b2,                     B2_SPEC,                    font::REGULAR,          TITLE;
    b2_medium,              B2_MEDIUM_SPEC,             font::MEDIUM,           TITLE;
    b3,                     B3_SPEC,                    font::REGULAR,          HEADING;
    b3_medium,              B3_MEDIUM_SPEC,             font::MEDIUM,           HEADING;
    b4,                     B4_SPEC,                    font::REGULAR,          HEADING;
    b4_medium,              B4_MEDIUM_SPEC,             font::MEDIUM,           HEADING;
    b4_bold,                B4_BOLD_SPEC,               font::BOLD,             HEADING;
    b5_medium,              B5_MEDIUM_SPEC,             font::MEDIUM,           BODY;
    b5_bold,                B5_BOLD_SPEC,               font::BOLD,             BODY;
    caption,                CAPTION_SPEC,               font::REGULAR,          BODY;
    caption_semi,           CAPTION_SEMI_SPEC,          font::MANROPE_SEMIBOLD, BODY;
    small_caption,          SMALL_CAPTION_SPEC,         font::REGULAR,          SMALL;
    // Talia: the phone's `label`, a quiet caption over a group of rows
    // (decided 2026-12-01).
    label,                  LABEL_SPEC,                 font::MANROPE_SEMIBOLD, SMALL;
    // Talia: addresses, transaction IDs and fingerprints (decided 2026-11-30).
    mono_large,             MONO_LARGE_SPEC,            font::MONO,             HEADING;
    mono,                   MONO_SPEC,                  font::MONO,             BODY;
    mono_small,             MONO_SMALL_SPEC,            font::MONO,             SMALL;
    // A button in a row is set like the text beside it; the one full-width
    // button of a page or a dialog is a heading (decided 2026-11-30).
    button_text,            BUTTON_TEXT_SPEC,           font::MEDIUM,           BODY;
    button_text_wide,       BUTTON_TEXT_WIDE_SPEC,      font::MEDIUM,           HEADING;
    button_text_compact,    BUTTON_TEXT_COMPACT_SPEC,   font::MEDIUM,           SMALL;
}
