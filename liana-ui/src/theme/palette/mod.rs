use crate::{color, theme::card::CARD_SHADOW};
use iced::Shadow;

pub mod liana;
pub mod liana_business;
pub mod talia_light;

#[derive(Debug, Copy, Clone)]
pub struct Palette {
    pub general: General,
    pub text: Text,
    pub price: Price,
    pub buttons: Buttons,
    pub cards: Cards,
    pub banners: Banners,
    pub badges: Badges,
    pub tile_tones: Tiles,
    pub pills: Pills,
    pub tabs: Tabs,
    pub notifications: Notifications,
    pub text_inputs: TextInputs,
    pub combobox: Combobox,
    pub checkboxes: Checkboxes,
    pub radio_buttons: RadioButtons,
    pub sliders: Sliders,
    pub progress_bars: ProgressBars,
    pub rule: iced::Color,
    pub pane_grid: PaneGrid,
    pub togglers: Togglers,
    pub menus: Menus,
    pub spinner: Spinner,
    pub timeline: Timeline,
    pub glass: Glass,
}

/// Talia: the iPhone app's own tokens that Liana's palette has no field for,
/// one set per scheme (decided 2026-12-01). A new widget reads these, or the
/// fields above, and never a `crate::color` constant, so it follows Light and
/// Dark.
#[derive(Debug, Copy, Clone, PartialEq)]
pub struct Glass {
    /// Every balance and headline (the phone's `offWhite`).
    pub hero: iced::Color,
    /// A flat row's lift under the pointer, and pressed (the phone's
    /// `surface` and `surfaceRaised`). See-through, so they lift whatever
    /// they sit on.
    pub surface: iced::Color,
    pub surface_raised: iced::Color,
    /// A history row under the pointer, and pressed, inside its day's card:
    /// solid lifts of the card's own ground.
    pub row_hover: iced::Color,
    pub row_pressed: iced::Color,
    /// The round marks of the history: money in, money out, on the page.
    pub tx_in_tint: iced::Color,
    pub tx_out_tint: iced::Color,
    /// The same marks inside a card, stronger so they show on its ground.
    pub tx_in_tint_card: iced::Color,
    pub tx_out_tint_card: iced::Color,
    /// The gold-framed notice: its fill and its frame.
    pub notice_fill: iced::Color,
    pub notice_edge: iced::Color,
    /// A dialog's panel, and its edge.
    pub dialog: iced::Color,
    pub dialog_edge: iced::Color,
    /// The dim behind every dialog (the phone's `scrim`): dark in both
    /// schemes, or it cannot dim.
    pub scrim: iced::Color,
    /// The glass finish: the brand glow, the light that catches it, the
    /// shade it falls into, and the glow at the top of a page.
    pub glow: iced::Color,
    pub light: iced::Color,
    pub shade: iced::Color,
    pub page_glow: iced::Color,
    /// Ink on the accent green (the phone's `accentInk`).
    pub on_accent: iced::Color,
    /// A card's shadow, and a raised panel's (dialogs, an open card).
    pub shadow: Shadow,
    pub shadow_raised: Shadow,
    /// The round arrow on the menu's edge: its ground, lit, and its rim.
    pub toggle: iced::Color,
    pub toggle_lit: iced::Color,
    pub toggle_rim: iced::Color,
    /// The brand gold (the phone's `gold`): the logo's dot, icon tiles.
    pub gold: iced::Color,
    /// The rim of a white tile (a QR code) on this ground.
    pub tile_rim: iced::Color,
}

#[derive(Debug, Copy, Clone, PartialEq)]
pub struct Text {
    pub primary: iced::Color,
    pub secondary: iced::Color,
    pub muted: iced::Color,
    pub border: iced::Color,
    pub warning: iced::Color,
    pub success: iced::Color,
    pub error: iced::Color,
    pub accent: iced::Color,
    pub card_secondary: iced::Color,
    /// Even chunks of a chunked address display.
    pub address: iced::Color,
    /// Odd chunks of a chunked address display, dimmed so the eye can group them.
    pub address_dimmed: iced::Color,
}

#[derive(Debug, Copy, Clone, PartialEq)]
pub struct Price {
    pub zeroes: iced::Color,
    pub sats: iced::Color,
    pub blink_zeroes: iced::Color,
    pub blink_sats: iced::Color,
    pub receive: iced::Color,
    pub send: iced::Color,
    pub refresh: iced::Color,
}

#[derive(Debug, Copy, Clone, PartialEq)]
pub struct General {
    pub background: iced::Color,
    pub menu_background: iced::Color,
    pub foreground: iced::Color,
    pub scrollable: iced::Color,
    /// Talia: the scroll handle under the pointer or being dragged
    /// (decided 2026-11-30).
    pub scrollable_hovered: iced::Color,
    pub accent: iced::Color,
    pub form_field_background: iced::Color,
}

#[derive(Debug, Copy, Clone, PartialEq)]
pub struct Buttons {
    pub transparent: Button,
    /// Transparent icon button that keeps its active look while inert (e.g. the remove cross).
    pub remove: Button,
    pub transparent_border: Button,
    pub list_entry: Button,
    pub list_entry_radius: Option<f32>,
    pub list_entry_hover_border_width: Option<f32>,
    pub primary: Button,
    pub secondary: Button,
    pub auxiliary: Button,
    pub feerate: Button,
    pub feerate_unselected: Button,
    pub tertiary: Button,
    pub destructive: Button,
    pub container: Button,
    pub container_border: Button,
    pub menu: Button,
    pub tab_menu: Button,
    pub tab: Button,
    pub link: Button,
    pub link_subtle: Button,
    pub pick_list: Button,
    pub signing_devices: Button,
    pub optional_section: Button,
    pub border_width: f32,
}

#[derive(Debug, Copy, Clone, PartialEq)]
pub struct Button {
    pub active: ButtonPalette,
    pub hovered: ButtonPalette,
    pub pressed: Option<ButtonPalette>,
    pub disabled: Option<ButtonPalette>,
}

#[derive(Debug, Copy, Clone, PartialEq)]
pub struct ButtonPalette {
    pub background: iced::Color,
    pub text: iced::Color,
    pub border: Option<iced::Color>,
    pub shadow: Shadow,
}

fn feerate_button(background: iced::Color, text: iced::Color) -> Button {
    let face = ButtonPalette {
        background,
        text,
        border: background.into(),
        shadow: Default::default(),
    };
    Button {
        active: face,
        hovered: face,
        pressed: Some(face),
        disabled: None,
    }
}

fn feerate_unselected_button(
    background: iced::Color,
    text: iced::Color,
    border: iced::Color,
) -> Button {
    let face = ButtonPalette {
        background,
        text,
        border: border.into(),
        shadow: Default::default(),
    };
    Button {
        active: face,
        hovered: ButtonPalette {
            shadow: CARD_SHADOW,
            ..face
        },
        pressed: Some(face),
        disabled: None,
    }
}

#[derive(Debug, Copy, Clone, PartialEq)]
pub struct Containers {
    pub border: ContainerPalette,
}

#[derive(Debug, Copy, Clone, PartialEq)]
pub struct ContainerPalette {
    pub background: iced::Color,
    pub text: Option<iced::Color>,
    pub border: Option<iced::Color>,
}

#[derive(Debug, Copy, Clone, PartialEq)]
pub struct Cards {
    pub simple: ContainerPalette,
    pub transparent: ContainerPalette,
    pub modal: ContainerPalette,
    pub border: ContainerPalette,
    pub invalid: ContainerPalette,
    pub legacy_warning: ContainerPalette,
    pub warning: ContainerPalette,
    pub soft_warning: ContainerPalette,
    pub info: ContainerPalette,
    pub success: Option<ContainerPalette>,
    pub error: ContainerPalette,
    /// Section header card: no shadow, accent background.
    pub section: ContainerPalette,
    /// Flat card: no shadow.
    pub flat: ContainerPalette,
}

#[derive(Debug, Copy, Clone, PartialEq)]
pub struct Banners {
    pub network: ContainerPalette,
    pub warning: ContainerPalette,
}

#[derive(Debug, Copy, Clone, PartialEq)]
pub struct Badges {
    pub simple: ContainerPalette,
    pub bitcoin: ContainerPalette,
    pub success: ContainerPalette,
    pub avatar: ContainerPalette,
    pub danger: Option<ContainerPalette>,
}

#[derive(Debug, Copy, Clone, PartialEq)]
pub struct Tiles {
    pub background: iced::Color,
    pub accent: Tile,
    pub neutral: Tile,
    pub muted: Tile,
    pub danger: Tile,
}

#[derive(Debug, Copy, Clone, PartialEq)]
pub struct Tile {
    pub fg: iced::Color,
    pub bg: Option<iced::Color>,
}

#[derive(Debug, Copy, Clone, PartialEq)]
pub struct Pills {
    pub simple: ContainerPalette,
    pub simple_fill: ContainerPalette,
    pub success: ContainerPalette,
    pub warning: ContainerPalette,
    pub soft_warning: ContainerPalette,
    pub role_manager: ContainerPalette,
    pub role_participant: ContainerPalette,
    pub internal: ContainerPalette,
    pub external: ContainerPalette,
    pub safety_net: ContainerPalette,
    pub fingerprint: ContainerPalette,
}

#[derive(Debug, Copy, Clone, PartialEq)]
pub struct Tabs {
    pub active: iced::Color,
    pub inactive: iced::Color,
    pub strip: iced::Color,
    pub dot_ready: iced::Color,
    pub dot_pending: iced::Color,
}

#[derive(Debug, Copy, Clone, PartialEq)]
pub struct Notifications {
    pub pending: ContainerPalette,
    pub error: ContainerPalette,
}

#[derive(Debug, Copy, Clone, PartialEq)]
pub struct TextInputs {
    pub primary: TextInput,
    pub invalid: TextInput,
}

#[derive(Debug, Copy, Clone, PartialEq)]
pub struct TextInput {
    pub active: TextInputPalette,
    pub disabled: TextInputPalette,
}

#[derive(Debug, Copy, Clone, PartialEq)]
pub struct TextInputPalette {
    pub background: iced::Color,
    pub icon: iced::Color,
    pub placeholder: iced::Color,
    pub value: iced::Color,
    pub selection: iced::Color,
    pub border: Option<iced::Color>,
}

#[derive(Debug, Copy, Clone, PartialEq)]
pub struct Combobox {
    pub selected: iced::Color,
    /// Talia: the words on the row under the pointer (decided 2026-11-30):
    /// light on Talia's dark `selected`, never the pick list's black.
    pub selected_text: iced::Color,
    pub header: iced::Color,
}

#[derive(Debug, Copy, Clone, PartialEq)]
pub struct Checkboxes {
    pub icon: iced::Color,
    pub text: iced::Color,
    pub background: iced::Color,
    pub border: Option<iced::Color>,
}

#[derive(Debug, Copy, Clone, PartialEq)]
pub struct RadioButtons {
    pub dot: iced::Color,
    pub text: iced::Color,
    pub border: iced::Color,
}

#[derive(Debug, Copy, Clone, PartialEq)]
pub struct Sliders {
    pub background: iced::Color,
    pub border: iced::Color,
    pub rail_border: Option<iced::Color>,
    pub rail_backgrounds: (iced::Color, iced::Color),
}

#[derive(Debug, Copy, Clone, PartialEq)]
pub struct ProgressBars {
    pub background: iced::Color,
    pub bar: iced::Color,
    pub border: Option<iced::Color>,
}

/// Tints of the installer's spending timeline.
#[derive(Debug, Copy, Clone)]
pub struct Timeline {
    pub primary: TimelineTone,
    pub recovery: TimelineTone,
    pub inheritance: TimelineTone,
    pub spendable: TimelineTone,
    pub locked: TimelineTone,
    /// The rail and its markers while a policy can spend, and while it cannot.
    pub rail_spend: TimelineRail,
    pub rail_locked: TimelineRail,
    /// Ink on a key's coloured number badge.
    pub badge_ink: iced::Color,
}

/// How a rail is drawn: its colour and whether it is a solid or a broken line.
#[derive(Debug, Copy, Clone)]
pub struct TimelineRail {
    pub color: iced::Color,
    /// `None` draws a solid line.
    pub dash: Option<iced::widget::canvas::LineDash<'static>>,
}

/// A tinted surface, its rim, and the ink drawn on it.
#[derive(Debug, Copy, Clone, PartialEq)]
pub struct TimelineTone {
    pub ink: iced::Color,
    pub fill: iced::Color,
    pub rim: iced::Color,
}

#[derive(Debug, Copy, Clone, PartialEq)]
pub struct Spinner {
    pub track: iced::Color,
    pub arc: iced::Color,
}

#[derive(Debug, Copy, Clone, PartialEq)]
pub struct PaneGrid {
    pub background: iced::Color,
    pub highlight_border: iced::Color,
    pub highlight_background: iced::Color,
    pub picked_split: iced::Color,
    pub hovered_split: iced::Color,
}

#[derive(Debug, Copy, Clone, PartialEq)]
pub struct Togglers {
    pub on: Toggler,
    pub off: Toggler,
}

#[derive(Debug, Copy, Clone, PartialEq)]
pub struct Toggler {
    pub background: iced::Color,
    pub background_border: iced::Color,
    pub foreground: iced::Color,
    pub foreground_border: iced::Color,
}

#[derive(Debug, Copy, Clone, PartialEq)]
pub struct Menus {
    pub pick_list: Menu,
}

#[derive(Debug, Copy, Clone, PartialEq)]
pub struct Menu {
    pub border: iced::Color,
    pub text: iced::Color,
    pub selected_text: iced::Color,
    pub background: iced::Color,
    pub selected_background: iced::Color,
}
