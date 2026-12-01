//! Talia: the light scheme (decided 2026-12-01), mapped from the iPhone
//! app's `lightPalette` (keel-wallet src/ui/theme/colors.ts): the warm paper
//! ground, white glass, ink text, the deeper green for accents and gains, the
//! deeper red for losses, black buttons with white words, a dim that stays
//! dark.
//!
//! The phone's see-through tokens (white at 72%, ink at 6% or 10%) are laid
//! over the paper or a white card here and kept as solid colours, as the dark
//! palette does: a see-through card shows whatever is drawn behind it.
use iced::widget::canvas::LineDash;
use iced::{Color, Shadow, Vector};

use crate::color::TRANSPARENT;

use super::{
    liana_business::{EXTERNAL, SAFETY_NET},
    *,
};

// The phone's tokens, as they are.
color!(PAPER, 0xF6F5F0); // hull
color!(INK, 0x0B1F1A); // ink: the words, the black button
color!(HERO, 0x13251F); // offWhite on paper: balances and headlines
color!(SLATE, 0x5C6B65); // slate: quiet words
color!(FAINT, 0x8A9590); // faint: what cannot be used
color!(GREEN, 0x109563); // accent, positive, glow
color!(RED, 0xCC3C3B); // negative
color!(GOLD, 0xC77F00); // gold
color!(GOLD_EDGE, 0xCB9B1B); // goldDark, the caution border
color!(ACTION_MUTED, 0x8C9590);
color!(ACTION_TEXT_MUTED, 0xC0C5C2);
color!(SWITCH_OFF, 0xCBC6B8);
color!(SCRIM, 0x13251F, 0.5);

// Worked out from them.
// Between ink and slate: Liana's "secondary" words, which the phone writes
// in ink. Readable at every size on paper and on a card.
color!(SECONDARY, 0x30413C);
// Gold as words on paper: the phone's gold is a highlight and too pale for
// a sentence.
color!(GOLD_TEXT, 0xA86A00);
// The phone's `surface` (white at 72%) over the paper.
color!(CARD, 0xFDFCFB);
// Ink at 10% over the paper: a card's edge, a rule.
color!(HAIRLINE, 0xDFE0DB);
color!(CARD_EDGE, 0xE0E2DE);
color!(CARD_HOVER, 0xF7F8F5);
color!(CARD_PRESSED, 0xF0F2EE);
color!(CARD_HOVER_EDGE, 0xC3CAC6);
// A history row under the pointer inside its white day card, and pressed.
color!(ROW_HOVER, 0xF1F3EF);
color!(ROW_PRESSED, 0xE7EAE5);
// Ink at 6% over the paper: a raised part, a section, a quiet button.
color!(RAISED, 0xE8E9E4);
color!(RAISED_HOVER, 0xDDE0DA);
color!(RAISED_PRESSED, 0xD2D6D0);
// A section's ground, and the hairline that parts the menu's two groups and
// the rows of a card: dark enough to show on the menu and on a white card.
color!(SECTION, 0xD8DBD5);
// A field: white, its edge ink at 22% so it shows on a card and on paper.
color!(FIELD, 0xFFFFFF);
color!(FIELD_EDGE, 0xC5CBC8);
color!(FIELD_PLACEHOLDER, 0x77837E);
color!(SELECTION, 0x109563, 0.25);
// The menu: a shade deeper than the page, so the page's rounded corner shows.
color!(MENU, 0xEDEBE4);
color!(MENU_HOVER, 0xE3E2DA);
color!(MENU_ACTIVE, 0xD5E3D8);
// The fingerprint's tint: green at 12% over white, its rim and its ink.
color!(FP_FILL, 0xE2F1E9);
color!(FP_RIM, 0xB9DDCB);
color!(FP_INK, 0x0B7A50);
color!(GREEN_HOVER, 0x0B7A50);
color!(GREEN_PRESSED, 0x086440);
color!(ACTION_HOVER, 0x22362F);
color!(ACTION_PRESSED, 0x34483F);
color!(SCROLL, 0xB4BCB8);
color!(SCROLL_HOVER, 0x7F8B86);
color!(TIMELINE_RECOVERY_FILL, 0xFBF0D9);
color!(TIMELINE_RECOVERY_RIM, 0xEBD3A0);
color!(TIMELINE_NEUTRAL_FILL, 0xEEF0EC);
color!(TIMELINE_LOCKED_INK, 0x6B7A74);
color!(TIMELINE_RAIL_LOCKED, 0xA9B2AE);
// The history's round marks: green at 14% and red at 12% over the paper.
color!(TX_IN_TINT, 0xD6E8DC);
color!(TX_OUT_TINT, 0xF1DFDA);
// The same marks on a white card: green at 18% and red at 16% over white.
color!(TX_IN_TINT_CARD, 0xD3EAE0);
color!(TX_OUT_TINT_CARD, 0xF7DEDE);
// The gold notice: gold at 10% over the paper.
color!(NOTICE_FILL, 0xF6EDD8);
// The glow at the top of a page: the green at 7% over the paper.
color!(PAGE_GLOW, 0xE6EEE6);
color!(SHADOW, 0x13251F, 0.08);
color!(SHADOW_RAISED, 0x13251F, 0.16);

const CARD_SHADOW: Shadow = Shadow {
    color: SHADOW,
    offset: Vector { x: 0.0, y: 2.0 },
    blur_radius: 8.0,
};

const RAISED_SHADOW: Shadow = Shadow {
    color: SHADOW_RAISED,
    offset: Vector { x: 0.0, y: 8.0 },
    blur_radius: 24.0,
};

fn face(background: Color, text: Color, border: Option<Color>) -> ButtonPalette {
    ButtonPalette {
        background,
        text,
        border,
        shadow: Default::default(),
    }
}

/// A button whose words and fill never change, only its frame under the
/// pointer.
fn quiet(text: Color, border: Option<Color>, hover_border: Option<Color>) -> Button {
    Button {
        active: face(TRANSPARENT, text, border),
        hovered: face(TRANSPARENT, text, hover_border),
        pressed: Some(face(TRANSPARENT, text, hover_border)),
        disabled: btn_disabled(),
    }
}

/// A word that lights up green under the pointer.
fn link(text: Color, hover: Color) -> Button {
    Button {
        active: face(TRANSPARENT, text, TRANSPARENT.into()),
        hovered: face(TRANSPARENT, hover, TRANSPARENT.into()),
        pressed: Some(face(TRANSPARENT, hover, TRANSPARENT.into())),
        disabled: Some(face(
            TRANSPARENT,
            Color { a: 0.5, ..text },
            TRANSPARENT.into(),
        )),
    }
}

/// White with an edge; the edge goes green under the pointer.
fn outlined(text: Color) -> Button {
    Button {
        active: face(FIELD, text, FIELD_EDGE.into()),
        hovered: face(FIELD, GREEN, GREEN.into()),
        pressed: Some(face(FIELD, GREEN, GREEN.into())),
        disabled: btn_disabled(),
    }
}

/// A button that cannot be pressed: a muted colour, never an opacity.
fn btn_action_disabled() -> Option<ButtonPalette> {
    Some(face(ACTION_MUTED, ACTION_TEXT_MUTED, Some(ACTION_MUTED)))
}

fn btn_disabled() -> Option<ButtonPalette> {
    Some(face(RAISED, FAINT, Some(HAIRLINE)))
}

fn container(background: Color, text: Option<Color>, border: Option<Color>) -> ContainerPalette {
    ContainerPalette {
        background,
        text,
        border,
    }
}

fn field(border: Color, value: Color) -> TextInputPalette {
    TextInputPalette {
        background: FIELD,
        icon: TRANSPARENT,
        placeholder: FIELD_PLACEHOLDER,
        value,
        selection: SELECTION,
        border: Some(border),
    }
}

impl Palette {
    pub fn talia_light() -> Self {
        let secondary_button = Button {
            active: face(FIELD, INK, FIELD_EDGE.into()),
            hovered: face(CARD_HOVER, INK, GREEN.into()),
            pressed: Some(face(CARD_PRESSED, INK, GREEN.into())),
            disabled: btn_action_disabled(),
        };
        let mut feerate_unselected = feerate_unselected_button(FIELD, INK, GREEN);
        feerate_unselected.hovered.shadow = CARD_SHADOW;
        Self {
            general: General {
                background: PAPER,
                menu_background: MENU,
                foreground: MENU,
                scrollable: SCROLL,
                scrollable_hovered: SCROLL_HOVER,
                accent: GREEN,
                form_field_background: FIELD,
            },
            text: Text {
                primary: INK,
                secondary: SECONDARY,
                muted: SLATE,
                border: FIELD_EDGE,
                warning: GOLD_TEXT,
                success: GREEN,
                error: RED,
                accent: GREEN,
                card_secondary: SLATE,
                address: SECONDARY,
                address_dimmed: GOLD_TEXT,
            },
            price: Price {
                zeroes: SLATE,
                sats: INK,
                blink_zeroes: FAINT,
                blink_sats: SLATE,
                receive: GREEN,
                send: RED,
                refresh: SECONDARY,
            },
            buttons: Buttons {
                border_width: 1.0,
                // Black with white words on paper (the phone's `action`).
                primary: Button {
                    active: face(INK, color::WHITE, TRANSPARENT.into()),
                    hovered: face(ACTION_HOVER, color::WHITE, TRANSPARENT.into()),
                    pressed: Some(face(ACTION_PRESSED, color::WHITE, TRANSPARENT.into())),
                    disabled: btn_action_disabled(),
                },
                secondary: secondary_button,
                auxiliary: Button {
                    active: face(TRANSPARENT, GREEN, FAINT.into()),
                    hovered: face(TRANSPARENT, GREEN_HOVER, GREEN.into()),
                    pressed: Some(face(TRANSPARENT, GREEN_PRESSED, GREEN.into())),
                    disabled: btn_disabled(),
                },
                feerate: feerate_button(GREEN, color::WHITE),
                feerate_unselected,
                tertiary: Button {
                    active: face(RAISED, INK, TRANSPARENT.into()),
                    hovered: face(RAISED_HOVER, INK, TRANSPARENT.into()),
                    pressed: Some(face(RAISED_PRESSED, SECONDARY, TRANSPARENT.into())),
                    disabled: btn_action_disabled(),
                },
                destructive: Button {
                    active: face(FIELD, RED, RED.into()),
                    hovered: face(RED, color::WHITE, RED.into()),
                    pressed: Some(face(RED, color::WHITE, RED.into())),
                    disabled: btn_action_disabled(),
                },
                transparent: Button {
                    active: face(TRANSPARENT, SECONDARY, None),
                    hovered: face(TRANSPARENT, SECONDARY, None),
                    pressed: Some(face(TRANSPARENT, SECONDARY, None)),
                    disabled: Some(face(
                        TRANSPARENT,
                        Color {
                            a: 0.5,
                            ..SECONDARY
                        },
                        None,
                    )),
                },
                remove: Button {
                    active: face(TRANSPARENT, SECONDARY, None),
                    hovered: face(TRANSPARENT, SECONDARY, None),
                    pressed: Some(face(TRANSPARENT, SECONDARY, None)),
                    disabled: Some(face(TRANSPARENT, SECONDARY, None)),
                },
                transparent_border: quiet(SECONDARY, TRANSPARENT.into(), GREEN.into()),
                list_entry: Button {
                    active: face(CARD, SECONDARY, CARD_EDGE.into()),
                    hovered: face(CARD_HOVER, SECONDARY, CARD_HOVER_EDGE.into()),
                    pressed: Some(face(CARD_PRESSED, SECONDARY, CARD_HOVER_EDGE.into())),
                    disabled: btn_disabled(),
                },
                list_entry_radius: None,
                list_entry_hover_border_width: None,
                container: Button {
                    active: face(TRANSPARENT, SECONDARY, None),
                    hovered: face(TRANSPARENT, SECONDARY, None),
                    pressed: Some(face(TRANSPARENT, SECONDARY, None)),
                    disabled: btn_disabled(),
                },
                container_border: quiet(SECONDARY, TRANSPARENT.into(), GREEN.into()),
                menu: Button {
                    active: face(TRANSPARENT, HERO, TRANSPARENT.into()),
                    hovered: face(MENU_HOVER, HERO, TRANSPARENT.into()),
                    pressed: Some(face(MENU_ACTIVE, HERO, TRANSPARENT.into())),
                    disabled: Some(face(
                        TRANSPARENT,
                        Color { a: 0.5, ..HERO },
                        TRANSPARENT.into(),
                    )),
                },
                tab_menu: Button {
                    disabled: Some(face(
                        FIELD,
                        Color {
                            a: 0.5,
                            ..SECONDARY
                        },
                        HAIRLINE.into(),
                    )),
                    ..outlined(SECONDARY)
                },
                tab: Button {
                    pressed: Some(face(PAPER, GREEN, GREEN.into())),
                    disabled: Some(face(
                        FIELD,
                        Color {
                            a: 0.5,
                            ..SECONDARY
                        },
                        HAIRLINE.into(),
                    )),
                    ..outlined(SECONDARY)
                },
                link: link(SECONDARY, GREEN),
                link_subtle: Button {
                    disabled: None,
                    ..link(SLATE, SECONDARY)
                },
                pick_list: outlined(SECONDARY),
                signing_devices: Button {
                    disabled: btn_disabled(),
                    ..secondary_button
                },
                optional_section: quiet(SECONDARY, TRANSPARENT.into(), GREEN.into()),
            },
            cards: Cards {
                simple: container(CARD, None, Some(CARD_EDGE)),
                transparent: container(TRANSPARENT, None, Some(TRANSPARENT)),
                modal: container(PAPER, None, CARD_EDGE.into()),
                border: container(TRANSPARENT, None, HAIRLINE.into()),
                invalid: container(CARD, RED.into(), RED.into()),
                legacy_warning: container(CARD, GOLD_TEXT.into(), GOLD_EDGE.into()),
                warning: container(CARD, GOLD_TEXT.into(), GOLD_EDGE.into()),
                soft_warning: container(TRANSPARENT, GOLD_TEXT.into(), HAIRLINE.into()),
                info: container(TRANSPARENT, INK.into(), HAIRLINE.into()),
                success: None,
                error: container(CARD, RED.into(), RED.into()),
                section: container(SECTION, None, Some(TRANSPARENT)),
                flat: container(CARD, None, Some(TRANSPARENT)),
            },
            // The amber banner reads on paper as it does on the dark ground.
            banners: Banners {
                network: container(color::ORANGE, color::LIGHT_BLACK.into(), None),
                warning: container(color::ORANGE, color::LIGHT_BLACK.into(), None),
            },
            badges: Badges {
                simple: container(RAISED, None, TRANSPARENT.into()),
                bitcoin: container(color::ORANGE, color::WHITE.into(), TRANSPARENT.into()),
                success: container(GREEN, color::WHITE.into(), TRANSPARENT.into()),
                avatar: container(FP_FILL, FP_INK.into(), TRANSPARENT.into()),
                danger: None,
            },
            tile_tones: Tiles {
                background: RAISED,
                accent: Tile { fg: GOLD, bg: None },
                neutral: Tile {
                    fg: SAFETY_NET,
                    bg: None,
                },
                muted: Tile {
                    fg: SLATE,
                    bg: None,
                },
                danger: Tile { fg: RED, bg: None },
            },
            pills: Pills {
                simple: container(TRANSPARENT, SLATE.into(), SLATE.into()),
                simple_fill: container(SLATE, color::WHITE.into(), SLATE.into()),
                success: container(GREEN, color::WHITE.into(), GREEN.into()),
                warning: container(
                    color::ORANGE,
                    color::DARK_TEXT_SECONDARY.into(),
                    color::ORANGE.into(),
                ),
                soft_warning: container(TRANSPARENT, GOLD_TEXT.into(), GOLD_TEXT.into()),
                role_manager: container(RAISED, SECONDARY.into(), RAISED.into()),
                role_participant: container(RAISED, SECONDARY.into(), RAISED.into()),
                internal: container(color::BLUE, color::LIGHT_BLACK.into(), color::BLUE.into()),
                external: container(EXTERNAL, color::WHITE.into(), EXTERNAL.into()),
                safety_net: container(SAFETY_NET, color::WHITE.into(), SAFETY_NET.into()),
                fingerprint: container(FP_FILL, FP_INK.into(), FP_RIM.into()),
            },
            tabs: Tabs {
                active: GREEN,
                inactive: SECONDARY,
                strip: HAIRLINE,
                dot_ready: GREEN,
                dot_pending: GOLD,
            },
            notifications: Notifications {
                pending: container(GREEN, color::WHITE.into(), Some(GREEN)),
                error: container(
                    color::ORANGE,
                    color::LIGHT_BLACK.into(),
                    Some(color::ORANGE),
                ),
            },
            text_inputs: TextInputs {
                primary: TextInput {
                    active: field(FIELD_EDGE, INK),
                    disabled: field(FIELD_EDGE, INK),
                },
                invalid: TextInput {
                    active: field(RED, INK),
                    disabled: field(RED, TRANSPARENT),
                },
            },
            combobox: Combobox {
                selected: FP_FILL,
                selected_text: INK,
                header: HAIRLINE,
            },
            checkboxes: Checkboxes {
                icon: GREEN,
                text: SECONDARY,
                background: TRANSPARENT,
                border: Some(FAINT),
            },
            radio_buttons: RadioButtons {
                dot: GREEN,
                text: SECONDARY,
                border: FAINT,
            },
            sliders: Sliders {
                background: GREEN,
                border: GREEN,
                rail_border: None,
                rail_backgrounds: (GREEN, HAIRLINE),
            },
            progress_bars: ProgressBars {
                bar: GREEN,
                border: TRANSPARENT.into(),
                background: RAISED,
            },
            rule: HAIRLINE,
            pane_grid: PaneGrid {
                background: MENU,
                highlight_border: GREEN,
                highlight_background: SELECTION,
                picked_split: GREEN,
                hovered_split: GREEN,
            },
            togglers: Togglers {
                on: Toggler {
                    background: GREEN,
                    background_border: GREEN,
                    foreground: color::WHITE,
                    foreground_border: color::WHITE,
                },
                // The phone's switchOff: visibly darker than the white cards.
                off: Toggler {
                    background: SWITCH_OFF,
                    background_border: SWITCH_OFF,
                    foreground: color::WHITE,
                    foreground_border: color::WHITE,
                },
            },
            menus: Menus {
                pick_list: Menu {
                    border: CARD_EDGE,
                    text: SECONDARY,
                    selected_text: color::WHITE,
                    background: FIELD,
                    selected_background: GREEN,
                },
            },
            spinner: Spinner {
                track: RAISED,
                arc: GREEN,
            },
            timeline: Timeline {
                primary: TimelineTone {
                    ink: GREEN,
                    fill: FP_FILL,
                    rim: FP_RIM,
                },
                recovery: TimelineTone {
                    ink: GOLD_TEXT,
                    fill: TIMELINE_RECOVERY_FILL,
                    rim: TIMELINE_RECOVERY_RIM,
                },
                inheritance: TimelineTone {
                    ink: SECONDARY,
                    fill: TIMELINE_NEUTRAL_FILL,
                    rim: HAIRLINE,
                },
                spendable: TimelineTone {
                    ink: GREEN,
                    fill: FP_FILL,
                    rim: FP_RIM,
                },
                locked: TimelineTone {
                    ink: TIMELINE_LOCKED_INK,
                    fill: TIMELINE_NEUTRAL_FILL,
                    rim: HAIRLINE,
                },
                rail_spend: TimelineRail {
                    color: GREEN,
                    dash: None,
                },
                rail_locked: TimelineRail {
                    color: TIMELINE_RAIL_LOCKED,
                    dash: Some(LineDash {
                        segments: &[3.0, 6.0],
                        offset: 0,
                    }),
                },
                badge_ink: color::WHITE,
            },
            glass: Glass {
                hero: HERO,
                surface: Color { a: 0.05, ..HERO },
                surface_raised: Color { a: 0.09, ..HERO },
                row_hover: ROW_HOVER,
                row_pressed: ROW_PRESSED,
                tx_in_tint: TX_IN_TINT,
                tx_out_tint: TX_OUT_TINT,
                tx_in_tint_card: TX_IN_TINT_CARD,
                tx_out_tint_card: TX_OUT_TINT_CARD,
                notice_fill: NOTICE_FILL,
                notice_edge: GOLD_EDGE,
                dialog: PAPER,
                dialog_edge: CARD_EDGE,
                scrim: SCRIM,
                glow: GREEN,
                light: color::WHITE,
                shade: HERO,
                page_glow: PAGE_GLOW,
                on_accent: color::WHITE,
                shadow: CARD_SHADOW,
                shadow_raised: RAISED_SHADOW,
                toggle: FIELD,
                toggle_lit: CARD_HOVER,
                toggle_rim: CARD_EDGE,
                gold: GOLD,
                tile_rim: CARD_EDGE,
            },
        }
    }
}
