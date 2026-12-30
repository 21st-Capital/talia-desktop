use std::fmt::Display;

use super::{
    modal::BTN_W,
    text::{
        new::{
            button_text, button_text_compact, button_text_wide, caption, d2, small_caption,
            BUTTON_TEXT_COMPACT_SPEC,
        },
        scale, text,
    },
    tooltip,
};
use crate::{
    component::list::STANDARD_ENTRY_WIDTH,
    font::{MANROPE_SEMIBOLD, MEDIUM},
    icon,
    spacing::HSpacing,
    theme::{self, button::round_icon_btn, Theme},
    widget::*,
};
use iced::{
    alignment::{Horizontal, Vertical},
    widget::{
        button::{Status, Style},
        container, row,
        tooltip::Position,
        Space,
    },
    Background, Border, Color, Length, Padding,
};
use liana_i18n::t;

// Talia: the menu is navigation, not content (decided 2026-11-30). Its
// numbers come from the type scale. An entry is a tile (the icon over its
// label, as the iPhone's tab bar sets them) or a row (the icon beside its
// label); without a label it is the collapsed rail's icon.
const MENU_BTN_PADDING: [u16; 2] = [8 /* Top/Bottom */, 12 /* Left/Right */];
/// Talia: the menu's words one step up the scale from the pages' body,
/// and its icons with them (decided 2026-11-30): at BODY they read small
/// beside the pages.
const MENU_TEXT_SIZE: u32 = scale::HEADING;
const MENU_ICON_SIZE: u32 = 22;
const MENU_ICON_GAP: u32 = 10;
/// A tile's label is the small step: the icon over it carries the entry.
const MENU_TILE_TEXT_SIZE: u32 = scale::SMALL;
const MENU_TILE_ICON_SIZE: u32 = 22;
const MENU_TILE_GAP: u32 = 6;
/// The room a tile keeps at each side of its label.
pub const MENU_TILE_PADDING: f32 = 6.0;
/// The height of a menu row: its line and its padding.
pub const MENU_ROW_HEIGHT: f32 = 44.0;
/// What a menu row needs beside its label: its padding at both ends, the
/// icon and the gap after it.
pub const MENU_ROW_CHROME: f32 =
    2.0 * MENU_BTN_PADDING[1] as f32 + MENU_ICON_SIZE as f32 + MENU_ICON_GAP as f32;

/// How one entry of the menu is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuShape {
    /// The icon over its label, the tile as tall as the menu gives it.
    Tile,
    /// The icon beside its label, in a row of one height.
    Row,
}

/// The width a menu label takes in this shape.
pub fn menu_label_width(label: &str, shape: MenuShape) -> f32 {
    let size = match shape {
        MenuShape::Tile => MENU_TILE_TEXT_SIZE,
        MenuShape::Row => MENU_TEXT_SIZE,
    };
    super::text::width(label, MEDIUM, size as f32)
}
const AUXILIARY_PADDING: [u16; 2] = [14 /* Top/Bottom */, 20 /* Left/Right */];
pub(crate) const LIST_ENTRY_ACCENT_WIDTH: f32 = 4.0;
pub const LIST_ENTRY_PADDING: [u16; 2] = [14 /* Top/Bottom */, 20 /* Left/Right */];

const ICON_BTN_SIZE: f32 = 40.0;
const ICON_BTN_PADDING: f32 = 10.0;
pub const DEVICE_BTN_H: u32 = 40;

const BTN_PADDING: [u16; 2] = [9 /* Top/Bottom */, 14 /* Left/Right */];
const BTN_PADDING_COMPACT: [u16; 2] = [7 /* Top/Bottom */, 12 /* Left/Right */];

pub type ListEntryAccent = fn(&Theme) -> Color;
pub type ButtonStyle = fn(&theme::Theme, Status) -> Style;

/// Talia: one entry of the menu (decided 2026-11-30). Its states are calm:
/// one weight and the button's own off-white in every state, so a label
/// never changes width; the pointer adds a faint ground, the selected entry
/// has its fill, and only its icon takes the accent. `label` is None on the
/// collapsed rail, where the icon stands alone.
pub fn menu_item<'a, T: 'a>(
    icon: Text<'a>,
    label: Option<String>,
    shape: MenuShape,
    selected: bool,
) -> Button<'a, T> {
    let icon = if selected {
        icon.style(theme::text::accent)
    } else {
        icon
    };
    let label = |size: u32| {
        label.clone().map(|label| {
            text(label)
                .size(size)
                .font(MEDIUM)
                .wrapping(iced::widget::text::Wrapping::None)
        })
    };
    let content: Container<'a, T> = match shape {
        MenuShape::Tile => container(
            iced::widget::column![icon.size(MENU_TILE_ICON_SIZE), label(MENU_TILE_TEXT_SIZE)]
                .spacing(MENU_TILE_GAP)
                .align_x(Horizontal::Center),
        )
        .center(Length::Fill),
        MenuShape::Row => {
            let row = container(
                row![icon.size(MENU_ICON_SIZE), label(MENU_TEXT_SIZE)]
                    .spacing(MENU_ICON_GAP)
                    .align_y(Vertical::Center),
            )
            .height(MENU_ROW_HEIGHT)
            .align_y(Vertical::Center);
            if label(0).is_some() {
                row.padding([0, MENU_BTN_PADDING[1]]).width(Length::Fill)
            } else {
                row.center_x(Length::Fill)
            }
        }
    };
    Button::new(content)
        .style(if selected {
            theme::button::menu_pressed
        } else {
            theme::button::menu
        })
        .padding(0)
        .width(Length::Fill)
}

/// Talia: the small round arrow on the menu's edge that collapses the menu
/// to its icons and opens it again (decided 2026-11-30). `collapsed` is the
/// menu's state: the arrow points to where the menu's edge will go.
pub fn menu_toggle<'a, T: Clone + 'static>(collapsed: bool, msg: T) -> Element<'a, T> {
    let (arrow, help) = if collapsed {
        (icon::chevron_right(), t!("menu-show"))
    } else {
        (icon::previous_icon(), t!("menu-hide"))
    };
    let button = Button::new(
        container(
            arrow
                .size(MENU_TOGGLE_ICON_SIZE)
                .width(Length::Shrink)
                .line_height(iced::widget::text::LineHeight::Relative(1.0)),
        )
        .center(MENU_TOGGLE_SIZE),
    )
    .padding(0)
    .style(theme::button::menu_toggle)
    .on_press(msg);
    iced::widget::tooltip::Tooltip::new(
        button,
        container(small_caption(help)).padding([4, 8]),
        Position::Right,
    )
    .gap(6)
    .style(theme::card::simple)
    .into()
}

/// The name of a rail's icon, shown beside it under the pointer.
pub fn menu_item_tooltip<'a, T: 'a>(
    item: impl Into<Element<'a, T>>,
    label: impl Display,
) -> Element<'a, T> {
    iced::widget::tooltip::Tooltip::new(
        item,
        container(small_caption(label)).padding([4, 8]),
        Position::Right,
    )
    .gap(6)
    .style(theme::card::simple)
    .into()
}

/// Talia: the "!" beside a title (decided 2026-11-30): pressing it opens what
/// the title needs explained, so the page itself stays a title and buttons.
/// A small round mark, as calm as the menu's arrow.
pub fn btn_info_mark<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    Button::new(
        container(
            text("!")
                .size(scale::SMALL)
                .font(MANROPE_SEMIBOLD)
                .line_height(iced::widget::text::LineHeight::Relative(1.0)),
        )
        .center(INFO_MARK_SIZE),
    )
    .padding(0)
    .style(theme::button::menu_toggle)
    .on_press_maybe(msg)
}

/// The info mark's diameter.
pub const INFO_MARK_SIZE: f32 = 24.0;

/// The menu toggle's diameter.
pub const MENU_TOGGLE_SIZE: f32 = 22.0;
const MENU_TOGGLE_ICON_SIZE: u32 = scale::CAPTION;

pub fn button_with_theme<'a, T: 'a>(
    icon: Option<Text<'a>>,
    text: impl Display,
    style: impl Fn(&Theme, Status) -> Style + 'a,
    compact: bool,
) -> Button<'a, T> {
    let (text, icon) = if compact {
        (
            button_text_compact(text),
            icon.map(|i| i.size(BUTTON_TEXT_COMPACT_SPEC.size.expect("size"))),
        )
    } else {
        (
            button_text(text),
            icon.map(|i| i.size(BUTTON_TEXT_COMPACT_SPEC.size.expect("size"))),
        )
    };
    Button::new(content(icon, text, compact))
        .style(style)
        .padding(0)
}

pub fn button_compact<'a, T: 'a>(
    text: impl Display,
    style: impl Fn(&Theme, Status) -> Style + 'a,
    msg: Option<T>,
) -> Button<'a, T> {
    button_with_theme(None, text, style, true).on_press_maybe(msg)
}

macro_rules! button_helpers {
    ($($entry:tt),* $(,)?) => {
        $( button_helpers!(@one $entry); )*
    };
    (@one ($name:ident, $style:ident)) => {
        pub fn $name<'a, T: 'a>(icon: Option<Text<'a>>, t: impl Display) -> Button<'a, T> {
        button_with_theme(icon, t,theme::button::$style, false)
        }
    };
    (@one $name:ident) => {
        button_helpers!(@one ($name, $name));
    };
}

button_helpers!(
    (alert, destructive),
    destructive,
    primary,
    (transparent, container),
    transparent_primary_text,
    (flat, transparent),
    secondary,
    tertiary,
    (border, secondary),
    (transparent_border, container_border),
    link,
);

pub fn auxiliary<'a, T: 'a + Clone>(
    icon: Option<Text<'a>>,
    t: impl Display,
    msg: Option<T>,
) -> Button<'a, T> {
    Button::new(auxiliary_content(icon, t))
        .style(theme::button::auxiliary)
        .on_press_maybe(msg)
        .width(STANDARD_ENTRY_WIDTH)
        .padding(0)
}

pub fn breadcrumb<'a, T: 'a>(t: impl Display) -> Button<'a, T> {
    Button::new(d2(t))
        .style(theme::button::breadcrumb)
        .padding(0)
}

/// Talia: the arrow between two parts of a breadcrumb. It takes the title's
/// own line, so a breadcrumb is as tall as a page's plain title and every
/// page's content starts at the same height (decided 2026-11-30).
pub fn breadcrumb_chevron() -> iced::widget::Text<'static, theme::Theme> {
    icon::chevron_right()
        .size(BREADCRUMB_CHEVRON_SIZE)
        .line_height(iced::widget::text::LineHeight::Absolute(
            (crate::component::text::scale::TITLE as f32 * 1.3).into(),
        ))
}

const BREADCRUMB_CHEVRON_SIZE: u32 = 30;

pub fn list_entry<'a, M: 'a + Clone, T: Into<Element<'a, M>>>(
    content: T,
    accent: Option<ListEntryAccent>,
    width: EntryWidth,
    msg: Option<M>,
) -> Element<'a, M> {
    list_entry_with_state(content, accent, width, msg.is_some(), msg.is_some(), msg)
}

pub fn list_entry_with_enabled<'a, M: 'a + Clone, T: Into<Element<'a, M>>>(
    content: T,
    accent: Option<ListEntryAccent>,
    width: EntryWidth,
    enabled: bool,
    msg: Option<M>,
) -> Element<'a, M> {
    list_entry_with_state(content, accent, width, enabled, msg.is_some(), msg)
}

pub fn list_entry_with_state<'a, M: 'a + Clone, T: Into<Element<'a, M>>>(
    content: T,
    accent: Option<ListEntryAccent>,
    width: EntryWidth,
    enabled: bool,
    clickable: bool,
    msg: Option<M>,
) -> Element<'a, M> {
    let clickable = enabled && clickable;
    let msg = clickable.then_some(msg).flatten();
    let button = Button::new(
        container(content.into())
            .padding(LIST_ENTRY_PADDING)
            .width(Length::Fill),
    )
    .style(move |theme, status| list_entry_style(theme, status, accent, clickable))
    .on_press_maybe(msg)
    .padding(0)
    .width(Length::Fill);

    list_entry_card(button, accent, width)
}

pub fn list_entry_style(
    theme: &Theme,
    status: Status,
    accent: Option<ListEntryAccent>,
    clickable: bool,
) -> Style {
    let status = if !clickable && status == Status::Disabled {
        Status::Active
    } else {
        status
    };
    let mut style = theme::button::list_entry(theme, status);
    if let Some(color) = accent {
        // The accent card behind carries the shadow; keep the inner card flat.
        style.shadow = Default::default();
        if status == Status::Hovered {
            // Hover border matches the entry's accent stripe.
            style.border.color = color(theme);
        }
    }
    style
}

pub fn list_entry_card<'a, M: 'a>(
    entry: impl Into<Element<'a, M>>,
    accent: Option<ListEntryAccent>,
    width: EntryWidth,
) -> Element<'a, M> {
    let entry = entry.into();
    let entry: Element<'a, M> = if let Some(color) = accent {
        let accent_card = Container::new(Space::with_height(Length::Fill))
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |theme| container::Style {
                background: Some(Background::Color(color(theme))),
                border: Border {
                    radius: theme
                        .colors
                        .buttons
                        .list_entry_radius
                        .unwrap_or(theme::button::BUTTON_RADIUS)
                        .into(),
                    ..Default::default()
                },
                shadow: theme.colors.buttons.list_entry.active.shadow,
                ..Default::default()
            });
        let accent_card = Container::new(accent_card)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(Padding {
                top: 1.0,
                right: 1.0,
                bottom: 1.0,
                left: 0.0,
            });
        // White card inset on the left by the accent width so the accent card behind shows as a
        // stripe that wraps the left rounded corners.
        Stack::new()
            .width(Length::Fill)
            .push(Container::new(entry).padding(Padding {
                left: LIST_ENTRY_ACCENT_WIDTH,
                ..Padding::ZERO
            }))
            .push_under(accent_card)
            .into()
    } else {
        entry
    };

    container(entry).width(width).into()
}

fn content<'a, T: 'a>(icon: Option<Text<'a>>, text: Text<'a>, compact: bool) -> Container<'a, T> {
    content_with_tooltip(icon, text, None, compact)
}

fn auxiliary_content<'a, T: 'a>(icon: Option<Text<'a>>, t: impl Display) -> Container<'a, T> {
    let text = Text::new(t.to_string())
        .size(scale::BODY)
        .font(MANROPE_SEMIBOLD);
    container(
        row![icon.map(|icon| icon.size(scale::BODY)), text]
            .spacing(10)
            .align_y(Vertical::Center),
    )
    .align_x(Horizontal::Center)
    .padding(AUXILIARY_PADDING)
    .width(Length::Fill)
}

fn content_with_tooltip<'a, T: 'a>(
    icon: Option<Text<'a>>,
    text: Text<'a>,
    tooltip: Option<String>,
    compact: bool,
) -> Container<'a, T> {
    let content = row![icon, text, tooltip.map(tooltip::tooltip)]
        .spacing(10)
        .align_y(Vertical::Center);
    let padding = if compact {
        BTN_PADDING_COMPACT
    } else {
        BTN_PADDING
    };
    container(content)
        .align_x(Horizontal::Center)
        .padding(padding)
}

pub fn device<'a, T: 'a + std::clone::Clone, C: Into<Element<'a, T>>>(
    content: C,
    msg: Option<T>,
) -> Element<'a, T> {
    device_with_height(content, msg, DEVICE_BTN_H)
}

pub fn device_with_height<'a, T: 'a + std::clone::Clone, C: Into<Element<'a, T>>>(
    content: C,
    msg: Option<T>,
    height: u32,
) -> Element<'a, T> {
    device_with_height_clickable(content, msg, Some(height), true)
}

pub fn device_with_height_clickable<'a, T: 'a + std::clone::Clone, C: Into<Element<'a, T>>>(
    content: C,
    msg: Option<T>,
    height: Option<u32>,
    clickable: bool,
) -> Element<'a, T> {
    let mut content = Container::new(content).width(BTN_W);
    if let Some(h) = height {
        content = content.center_y(h);
    }
    let style = if clickable {
        theme::button::signing_devices
    } else {
        theme::button::signing_devices_non_clickable
    };
    Button::new(content)
        .style(style)
        .on_press_maybe(msg)
        .padding(10)
        .width(Length::Shrink)
        .height(Length::Shrink)
        .into()
}

/// Button width presets.
#[derive(Debug, Clone, Copy)]
pub enum BtnWidth {
    S = 100,
    M = 140,
    L = 180,
    Modal = 200,
    XL = 230,
    XXL = 330,
    /// Default to Length::Shrink
    Auto,
    Fill,
}

impl From<BtnWidth> for Length {
    fn from(value: BtnWidth) -> Self {
        match value {
            BtnWidth::Auto => Length::Shrink,
            BtnWidth::Fill => Length::Fill,
            v => (v as u16 as u32).into(),
        }
    }
}

pub const ENTRY_DELETE_SLOT: f32 = 40.0;
pub const ENTRY_DELETE_GAP: f32 = 10.0;

pub enum EntryWidth {
    Standard,
    Deletable,
    Fill,
    Shrink,
    Custom(f32),
}

impl From<EntryWidth> for Length {
    fn from(value: EntryWidth) -> Self {
        match value {
            EntryWidth::Standard => Length::Fixed(STANDARD_ENTRY_WIDTH),
            // A deletable row matches the standard width, reserving room for its delete button.
            EntryWidth::Deletable => {
                Length::Fixed(STANDARD_ENTRY_WIDTH - ENTRY_DELETE_SLOT - ENTRY_DELETE_GAP)
            }
            EntryWidth::Fill => Length::Fill,
            EntryWidth::Shrink => Length::Shrink,
            EntryWidth::Custom(v) => Length::Fixed(v),
        }
    }
}

pub fn icon_btn<'a, T: 'a + Clone>(icon: Text<'a>, message: Option<T>) -> Button<'a, T> {
    let inner = ICON_BTN_SIZE - 2.0 * ICON_BTN_PADDING;
    Button::new(
        Container::new(icon)
            .center_x(Length::Fixed(inner))
            .center_y(Length::Fixed(inner)),
    )
    .padding(ICON_BTN_PADDING)
    .on_press_maybe(message)
    .style(|t, s| round_icon_btn(t, s, ICON_BTN_SIZE / 2.0))
}

pub fn clickable_icon_with_size<'a, T: 'a + Clone>(
    icon: Text<'a>,
    message: Option<T>,
    size: u32,
) -> Button<'a, T> {
    Button::new(icon.size(size))
        .on_press_maybe(message)
        .style(theme::button::transparent)
}

/// Primary button with preset width.
pub fn btn_primary<'a, T: Clone + 'a>(
    icon: Option<Text<'a>>,
    label: impl Display,
    width: BtnWidth,
    msg: Option<T>,
) -> Button<'a, T> {
    let mut btn = primary(icon, label).width(width);
    if let Some(m) = msg {
        btn = btn.on_press(m);
    }
    btn
}

/// Secondary button with preset width.
pub fn btn_secondary<'a, T: Clone + 'a>(
    icon: Option<Text<'a>>,
    label: impl Display,
    width: BtnWidth,
    msg: Option<T>,
) -> Button<'a, T> {
    let mut btn = secondary(icon, label).width(width);
    if let Some(m) = msg {
        btn = btn.on_press(m);
    }
    btn
}

/// Talia: a fee preset shows its rate under its name, as Talia on the iPhone
/// does (decided 2026-11-20). Without a rate it is Liana's one-line button.
const FEERATE_BTN_PADDING: [u16; 2] = [5 /* Top/Bottom */, 8 /* Left/Right */];

fn btn_feerate<'a, T: Clone + 'a>(
    label: impl Display,
    rate: Option<u64>,
    selected: bool,
    msg: Option<T>,
) -> Button<'a, T> {
    let style: fn(&Theme, Status) -> Style = if selected {
        theme::button::feerate
    } else {
        theme::button::feerate_unselected
    };
    let Some(rate) = rate else {
        return button_compact(label, style, msg).width(BtnWidth::S);
    };
    let face = iced::widget::column![
        button_text_compact(label),
        small_caption(t!("spend-fee-level-rate", rate = rate.to_string())),
    ]
    .align_x(Horizontal::Center);
    Button::new(
        container(face)
            .align_x(Horizontal::Center)
            .width(Length::Fill)
            .padding(FEERATE_BTN_PADDING),
    )
    .style(style)
    .padding(0)
    .on_press_maybe(msg)
    .width(BtnWidth::S)
}

pub fn btn_low<'a, T: Clone + 'a>(
    selected: bool,
    rate: Option<u64>,
    msg: Option<T>,
) -> Button<'a, T> {
    btn_feerate(t!("btn-fee-level-low"), rate, selected, msg)
}

pub fn btn_medium<'a, T: Clone + 'a>(
    selected: bool,
    rate: Option<u64>,
    msg: Option<T>,
) -> Button<'a, T> {
    btn_feerate(t!("btn-fee-level-medium"), rate, selected, msg)
}

pub fn btn_high<'a, T: Clone + 'a>(
    selected: bool,
    rate: Option<u64>,
    msg: Option<T>,
) -> Button<'a, T> {
    btn_feerate(t!("btn-fee-level-high"), rate, selected, msg)
}

fn btn_with_tooltip<'a, T: Clone + 'a>(
    icon: Option<Text<'a>>,
    label: impl Display,
    tooltip: Option<impl Into<String>>,
    width: BtnWidth,
    msg: Option<T>,
    style: ButtonStyle,
) -> Button<'a, T> {
    Button::new(content_with_tooltip(
        icon,
        button_text(label),
        tooltip.map(Into::into),
        false,
    ))
    .width(width)
    .style(style)
    .on_press_maybe(msg)
    .padding(0)
}

/// Tertiary button with preset width.
pub fn btn_tertiary<'a, T: Clone + 'a>(
    icon: Option<Text<'a>>,
    label: impl Display,
    width: BtnWidth,
    msg: Option<T>,
) -> Button<'a, T> {
    let mut btn = tertiary(icon, label).width(width);
    if let Some(m) = msg {
        btn = btn.on_press(m);
    }
    btn
}

/// Destructive button with preset width.
pub fn btn_destructive<'a, T: Clone + 'a>(
    icon: Option<Text<'a>>,
    label: impl Display,
    width: BtnWidth,
    msg: Option<T>,
) -> Button<'a, T> {
    let mut btn = destructive(icon, label).width(width);
    if let Some(m) = msg {
        btn = btn.on_press(m);
    }
    btn
}

/// Flat button with preset width.
pub fn btn_flat<'a, T: Clone + 'a>(
    icon: Option<Text<'a>>,
    label: impl Display,
    width: BtnWidth,
    msg: Option<T>,
) -> Button<'a, T> {
    let mut btn = flat(icon, label).width(width);
    if let Some(m) = msg {
        btn = btn.on_press(m);
    }
    btn
}

/// Save button: primary or secondary. Width M.
pub fn btn_save<'a, T: Clone + 'a>(msg: Option<T>, primary: bool) -> Button<'a, T> {
    if primary {
        btn_primary(None, t!("btn-save"), BtnWidth::M, msg)
    } else {
        btn_secondary(None, t!("btn-save"), BtnWidth::M, msg)
    }
}

/// Cancel button: destructive. Width M.
// Talia: red is kept for the button that itself deletes or discards. Backing
// out of a dialog is a neutral, outlined button (decided 2026-11-30).
pub fn btn_cancel<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    btn_secondary(None, t!("btn-cancel"), BtnWidth::M, msg)
}

/// OK button: primary. Width M.
pub fn btn_ok<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    btn_primary(None, t!("btn-ok"), BtnWidth::M, msg)
}

pub fn btn_overwrite<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    btn_secondary(None, t!("btn-overwrite"), BtnWidth::M, msg)
}

pub fn btn_ignore<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    btn_secondary(None, t!("btn-ignore"), BtnWidth::M, msg)
}

pub fn btn_go_back_to_psbts<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    btn_secondary(None, t!("btn-go-back-to-psbts"), BtnWidth::L, msg)
}

pub fn btn_email_wizardsardine<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    btn_primary(None, t!("btn-email-wizardsardine"), BtnWidth::Auto, msg)
}

pub fn btn_modal_close<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    Button::new(icon::cross_icon().size(40))
        .padding(0)
        .style(theme::button::transparent)
        .on_press_maybe(msg)
}

pub fn btn_generate<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    btn_primary(None, t!("btn-generate"), BtnWidth::M, msg)
}

/// Clear button: destructive. Width M.
// Talia: emptying a form deletes nothing that was saved, so it is neutral
// like `btn_clear_all` (decided 2026-11-30).
pub fn btn_clear<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    btn_tertiary(None, t!("btn-clear"), BtnWidth::M, msg)
}

/// Retry button: secondary. Width M.
// Talia: after a failure, trying again is the one white action
// (decided 2026-11-30).
pub fn btn_retry<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    btn_primary(None, t!("btn-retry"), BtnWidth::M, msg)
}

/// Talia: "Try again" on a page whose white button is another step (a draft
/// that could not save itself): neutral (decided 2026-11-30).
pub fn btn_try_again<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    btn_secondary(None, t!("btn-try-again"), BtnWidth::L, msg)
}

pub fn btn_try_other_paths<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    btn_primary(None, t!("btn-try-other-paths"), BtnWidth::Auto, msg)
}

/// Yes button: primary. Width S.
pub fn btn_yes<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    btn_primary(None, t!("btn-yes"), BtnWidth::S, msg)
}

/// No button: secondary. Width S.
pub fn btn_no<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    btn_secondary(None, t!("btn-no"), BtnWidth::S, msg)
}

pub fn btn_reset_timelock<'a, T: Clone + 'a>(msg: Option<T>, primary: bool) -> Button<'a, T> {
    let icon = Some(icon::reload_icon());
    let label = t!("btn-reset-timelock");
    if primary {
        btn_primary(icon, label, BtnWidth::Auto, msg)
    } else {
        btn_tertiary(icon, label, BtnWidth::Auto, msg)
    }
}

pub fn btn_go_to_rescan<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    btn_secondary(None, t!("btn-go-to-rescan"), BtnWidth::XL, msg)
}

// Talia: closing a notice deletes nothing, so it is neutral and quiet
// (decided 2026-11-30).
pub fn btn_dismiss<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    btn_tertiary(
        Some(icon::big_cross_icon()),
        t!("btn-dismiss"),
        BtnWidth::L,
        msg,
    )
}

pub fn btn_customize<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    btn_tertiary(None, t!("btn-customize"), BtnWidth::M, msg)
}

pub fn btn_clear_all<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    btn_tertiary(None, t!("btn-clear-all"), BtnWidth::M, msg)
}

pub fn btn_unlock<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    btn_secondary(None, t!("btn-unlock-all"), BtnWidth::M, msg)
}

pub fn btn_reload<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    btn_primary(None, t!("btn-reload"), BtnWidth::M, msg)
}

pub fn btn_approve<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    btn_primary(None, t!("btn-approve"), BtnWidth::XL, msg)
}

pub fn btn_send_for_approval<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    btn_primary(None, t!("btn-send-for-approval"), BtnWidth::XL, msg)
}

pub fn btn_keep_changes<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    btn_secondary(None, t!("btn-keep-my-changes"), BtnWidth::XXL, msg)
}

pub fn btn_send_token<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    btn_primary(None, t!("btn-send-token"), BtnWidth::L, msg)
}

pub fn btn_paste_icon<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    clickable_icon_with_size(icon::paste_icon(), msg, 20)
}

pub fn subtle_link<'a, T: Clone + 'a>(label: impl Display, msg: Option<T>) -> Element<'a, T> {
    subtle_link_with_size(label, 14.0, msg)
}

/// A [`subtle_link`] sized to sit inline in a small caption.
pub fn subtle_link_small<'a, T: Clone + 'a>(label: impl Display, msg: Option<T>) -> Element<'a, T> {
    subtle_link_with_size(label, scale::SMALL as f32, msg)
}

fn subtle_link_with_size<'a, T: Clone + 'a>(
    label: impl Display,
    size: f32,
    msg: Option<T>,
) -> Element<'a, T> {
    let link = Button::new(caption(label).size(size))
        .padding(0)
        .style(theme::button::link_subtle)
        .on_press_maybe(msg);
    let underline =
        Container::new(iced::widget::rule::horizontal(1).style(theme::rule::link_underline))
            .width(Length::Fill)
            .height(Length::Fill)
            .align_y(Vertical::Bottom);
    Stack::new()
        .width(Length::Shrink)
        .push(link)
        .push(underline)
        .into()
}

pub fn btn_template_help<'a, T: Clone + 'a>(msg: Option<T>) -> Element<'a, T> {
    subtle_link(t!("btn-template-help"), msg)
}

pub fn btn_breadcrumb_previous<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    btn_flat(
        Some(icon::previous_icon()),
        t!("btn-previous"),
        BtnWidth::L,
        msg,
    )
}

pub fn btn_manage_keys<'a, T: Clone + 'a>(msg: Option<T>, primary: bool) -> Button<'a, T> {
    let width = BtnWidth::XL;
    let label = t!("btn-manage-keys");
    let icon = Some(icon::key_icon());
    if primary {
        btn_primary(icon, label, width, msg)
    } else {
        btn_secondary(icon, label, width, msg)
    }
}

pub fn btn_mark_keys_ready<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    btn_primary(None, t!("btn-mark-keys-ready"), BtnWidth::XXL, msg)
}

pub fn btn_edit_keys<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    btn_secondary(
        Some(icon::edit_icon()),
        t!("btn-edit-keys"),
        BtnWidth::L,
        msg,
    )
}

/// Generate-address button: a plus icon and "Generate address" label.
pub fn btn_generate_address<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    let icon = Some(icon::plus_icon());
    let label = t!("btn-generate-address");
    btn_primary(icon, label, BtnWidth::Auto, msg)
}

/// Talia: a button of a stack, as in the iPhone app and in
/// `dialog::dialog` (decided 2026-11-30): the width of its column, its
/// label centred, taller than a button in a row.
const STACKED_BTN_PADDING: [u16; 2] = [13 /* Top/Bottom */, 24 /* Left/Right */];

fn stacked<'a, T: Clone + 'a>(
    label: impl Display,
    style: fn(&Theme, Status) -> Style,
    msg: Option<T>,
) -> Button<'a, T> {
    Button::new(
        container(button_text_wide(label))
            .padding(STACKED_BTN_PADDING)
            .center_x(Length::Fill),
    )
    .padding(0)
    .width(Length::Fill)
    .style(style)
    .on_press_maybe(msg)
}

/// Talia: Receive's forward button (decided 2026-11-30): the address is
/// shown on a signing device to be compared. White, the width of its column.
pub fn btn_verify_address<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    stacked(t!("btn-verify-on-device"), theme::button::primary, msg)
}

/// Talia: Receive's second button, a fresh address (decided 2026-11-30).
/// Neutral under the white one, or white and on its own when it is the only
/// thing the page offers.
pub fn btn_new_address<'a, T: Clone + 'a>(msg: Option<T>, primary: bool) -> Button<'a, T> {
    if primary {
        btn_primary(None, t!("btn-new-address"), BtnWidth::XL, msg)
    } else {
        stacked(t!("btn-new-address"), theme::button::secondary, msg)
    }
}

/// Talia: from a page back to the list it was opened from, named by the
/// list (decided 2026-11-30). At the page's left edge, above its title.
pub fn btn_back_to<'a, T: Clone + 'a>(list: impl Display, msg: Option<T>) -> Button<'a, T> {
    // Talia: it has no ground of its own, so no room is kept at its left:
    // the arrow stands on the page's left edge, over the title's first
    // letter (decided 2026-11-30).
    let arrow = icon::previous_icon()
        .size(BUTTON_TEXT_COMPACT_SPEC.size.expect("size"))
        .width(Length::Shrink);
    let face = row![arrow, button_text(list)]
        .spacing(10)
        .align_y(Vertical::Center);
    Button::new(container(face).padding(Padding {
        left: 0.0,
        ..Padding::from(BTN_PADDING)
    }))
    .style(theme::button::transparent)
    .padding(0)
    .on_press_maybe(msg)
}

pub fn btn_add_key<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    auxiliary(Some(icon::plus_icon()), t!("btn-add-key"), msg)
}

pub fn btn_add_recovery_path<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    auxiliary(Some(icon::plus_icon()), t!("btn-add-recovery-path"), msg)
}

pub fn btn_skip<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    btn_secondary(None, t!("btn-skip"), BtnWidth::M, msg)
}

pub fn btn_skip_registration<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    btn_secondary(None, t!("btn-skip-registration"), BtnWidth::XL, msg)
}

pub fn btn_resend_token<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    btn_tertiary(None, t!("btn-resend-token"), BtnWidth::XL, msg)
}

pub fn btn_change_email<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    btn_tertiary(
        Some(icon::previous_icon()),
        t!("btn-change-email"),
        BtnWidth::XL,
        msg,
    )
}

pub fn btn_connect_another_email<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    auxiliary(None, t!("btn-connect-another-email"), msg)
}

pub fn btn_verify_compact<'a, T: Clone + 'a>(msg: T) -> Button<'a, T> {
    button_compact(
        t!("btn-verify-on-device"),
        theme::button::tertiary,
        Some(msg),
    )
}

pub fn btn_show_qr_compact<'a, T: Clone + 'a>(msg: T) -> Button<'a, T> {
    button_compact(t!("btn-show-qr"), theme::button::tertiary, Some(msg))
}

pub fn btn_show_qr<'a, T: Clone + 'a>(msg: T) -> Button<'a, T> {
    btn_tertiary(
        Some(icon::qr_icon()),
        t!("btn-show-qr"),
        BtnWidth::XL,
        Some(msg),
    )
}

pub fn btn_verify<'a, T: Clone + 'a>(msg: T) -> Button<'a, T> {
    btn_tertiary(
        Some(icon::usb_icon()),
        t!("btn-verify-on-device"),
        BtnWidth::Auto,
        Some(msg),
    )
}

pub fn btn_register_on_device<'a, T: Clone + 'a>(msg: T) -> Button<'a, T> {
    btn_tertiary(
        Some(icon::chip_icon()),
        t!("btn-register-on-device"),
        BtnWidth::Auto,
        Some(msg),
    )
}

pub fn btn_see_more_details<'a, T: Clone + 'a>(msg: T) -> Button<'a, T> {
    btn_tertiary(None, t!("btn-see-more-details"), BtnWidth::XL, Some(msg))
}

pub fn btn_export<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    btn_tertiary(
        Some(icon::backup_icon()),
        t!("btn-export"),
        BtnWidth::M,
        msg,
    )
}

pub fn btn_export_psbt<'a, T: Clone + 'a>(saved: bool, msg: Option<T>) -> Container<'a, T> {
    if saved {
        Container::new(btn_export(msg))
    } else {
        tooltip::tooltip_custom(
            caption(t!("psbt-sign-save-before-export")),
            btn_export(None),
            Position::Top,
        )
    }
}

pub fn btn_import<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    btn_tertiary(
        Some(icon::restore_icon()),
        t!("btn-import"),
        BtnWidth::M,
        msg,
    )
}

pub fn btn_sign<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    btn_primary(None, t!("btn-sign"), BtnWidth::M, msg)
}

pub fn btn_broadcast<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    btn_primary(None, t!("btn-broadcast"), BtnWidth::M, msg)
}

pub fn btn_new<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    btn_tertiary(Some(icon::plus_icon()), t!("btn-new"), BtnWidth::M, msg)
}

pub fn btn_processing<'a, T: Clone + 'a>() -> Button<'a, T> {
    btn_tertiary(None, t!("btn-processing"), BtnWidth::M, None)
}

pub fn btn_backup_encrypt_descriptor<'a, T: Clone + 'a>(msg: T) -> Button<'a, T> {
    let backup_label = t!("btn-backup-encrypted-descriptor");
    let backup_tooltip = t!("settings-backup-encrypted-descriptor-tooltip");
    btn_with_tooltip(
        Some(icon::backup_icon()),
        backup_label,
        Some(backup_tooltip),
        BtnWidth::Auto,
        Some(msg),
        theme::button::tertiary,
    )
}

/// Talia: the form's forward step, so it is the white button at Save's
/// width, and keeps that width while it works (decided 2026-11-30).
pub fn btn_update<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    if let Some(msg) = msg {
        btn_primary(None, t!("btn-update"), BtnWidth::M, Some(msg))
    } else {
        btn_primary(None, t!("btn-updating"), BtnWidth::M, None)
    }
}

pub fn btn_edit<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    btn_tertiary(Some(icon::edit_icon()), t!("btn-edit"), BtnWidth::S, msg)
}

pub fn btn_set<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    btn_primary(Some(icon::edit_icon()), t!("btn-set"), BtnWidth::S, msg)
}

pub fn btn_add_recovery_option<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    btn_tertiary(
        Some(icon::plus_icon()),
        t!("btn-add-recovery-option"),
        BtnWidth::Auto,
        msg,
    )
}

pub fn btn_add_safety_net<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    btn_with_tooltip(
        Some(icon::plus_icon()),
        t!("btn-add-safety-net"),
        Some(t!("installer-safety-net-description")),
        BtnWidth::Auto,
        msg,
        theme::button::tertiary,
    )
}

pub fn btn_select<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    btn_secondary(None, t!("btn-select"), BtnWidth::M, msg)
}

pub fn btn_share_xpubs<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    // Wide enough for the German line (decided 2026-11-30).
    btn_tertiary(None, t!("btn-share-xpubs"), BtnWidth::XXL, msg)
}

pub fn btn_add_wallet<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    auxiliary(Some(icon::plus_icon()), t!("btn-add-wallet"), msg)
}

/// Full-width "Show QR Code" button for an optional modal section, with an
/// optional tooltip.
pub fn btn_show_qr_section<'a, M: 'a + 'static>(
    tt: Option<impl Into<String>>,
    msg: Option<M>,
) -> Button<'a, M> {
    let mut btn = Button::new(
        Row::new()
            .push(icon::qr_icon().size(30))
            .push(button_text(t!("btn-show-qr")))
            .push_maybe(tt.map(tooltip))
            .spacing(20)
            .align_y(Vertical::Center)
            .padding(15),
    )
    .style(theme::button::tertiary)
    .width(Length::Fill);
    if let Some(msg) = msg {
        btn = btn.on_press(msg);
    }
    btn
}

const CLICKABLE_ICON_SIZE: u32 = 26;

pub fn btn_copy<'a, T: Clone + 'a>(msg: Option<T>) -> BistateButton<'a, T> {
    btn_copy_with_size(CLICKABLE_ICON_SIZE, msg)
}

fn btn_copy_with_size<'a, T: Clone + 'a>(icon_size: u32, msg: Option<T>) -> BistateButton<'a, T> {
    let size = Length::Fixed(icon_size as f32);
    BistateButton::new(
        Container::new(icon::copy_icon().size(icon_size))
            .center_x(size)
            .center_y(size),
        Container::new(icon::check_mark_icon().size(icon_size))
            .center_x(size)
            .center_y(size),
    )
    .on_press_maybe(msg)
    .style(move |theme, status| {
        let mut button_style = theme::button::transparent(theme, status);
        if status == Status::Hovered {
            button_style.text_color = theme.colors.general.accent;
        }
        button_style
    })
}

pub fn btn_icon_edit<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    clickable_icon_with_size(icon::edit_icon(), msg, CLICKABLE_ICON_SIZE)
}

pub fn btn_remove<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    Button::new(icon::cross_icon().size(CLICKABLE_ICON_SIZE))
        .on_press_maybe(msg)
        .style(theme::button::remove)
}

pub fn btn_delete<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    btn_destructive(None, t!("btn-delete"), BtnWidth::M, msg)
}

pub fn btn_previous<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    btn_tertiary(None, t!("btn-previous-arrow"), BtnWidth::M, msg)
}

pub fn btn_next<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    if msg.is_some() {
        btn_primary(None, t!("btn-next"), BtnWidth::S, msg)
    } else {
        btn_secondary(None, t!("btn-next"), BtnWidth::S, msg)
    }
}

pub fn btn_add_payment<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    btn_tertiary(
        Some(icon::plus_icon()),
        t!("btn-add-payment"),
        BtnWidth::Auto,
        msg,
    )
}

pub fn btn_delete_wallet<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    destructive(None, t!("btn-delete-wallet"))
        .width(BtnWidth::XL)
        .on_press_maybe(msg)
}

pub fn btn_optional_section<'a, T: Clone + 'a>(content: Row<'a, T>, msg: T) -> Button<'a, T> {
    Button::new(content)
        .style(theme::button::optional_section)
        .on_press(msg)
}

pub fn btn_backup_descriptor<'a, T: Clone + 'a>(msg: Option<T>, primary: bool) -> Button<'a, T> {
    let icon = Some(icon::backup_icon());
    let label = t!("btn-back-up-descriptor");
    let width = BtnWidth::Auto;
    if primary {
        btn_primary(icon, label, width, msg)
    } else {
        btn_secondary(icon, label, width, msg)
    }
}

pub fn btn_check_connection<'a, T: Clone + 'a>(msg: Option<T>, primary: bool) -> Button<'a, T> {
    let label = t!("btn-check-connection");
    let width = BtnWidth::XL;

    if primary {
        btn_primary(None, label, width, msg)
    } else {
        btn_secondary(None, label, width, msg)
    }
}

pub fn btn_accept<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    btn_primary(Some(icon::check_icon()), t!("btn-accept"), BtnWidth::M, msg)
}

pub fn btn_modal_previous<'a, T: Clone + 'a>(msg: T) -> Button<'a, T> {
    transparent(Some(icon::previous_icon().size(25)), "").on_press(msg)
}

pub fn btn_mnemonic_word<'a, T: Clone + 'a>(word: impl Display, msg: T) -> Button<'a, T> {
    button_compact(word, theme::button::tertiary, Some(msg)).width(BtnWidth::S)
}

pub fn btn_chevron<'a, T: Clone + 'a>(unfolded: bool, msg: T) -> Button<'a, T> {
    Button::new(if unfolded {
        icon::collapsed_icon()
    } else {
        icon::collapse_icon()
    })
    .padding(0)
    .style(theme::button::transparent)
    .on_press(msg)
}

// Talia: the only action of its dialog, so it is the white one
// (decided 2026-11-30).
pub fn btn_confirm<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    btn_primary(None, t!("btn-confirm"), BtnWidth::Modal, msg)
}

pub fn btn_go_to_replacement<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    btn_primary(None, t!("btn-go-to-replacement"), BtnWidth::Modal, msg)
}

pub fn btn_bump_fee<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    btn_secondary(None, t!("btn-bump-fee"), BtnWidth::Modal, msg)
}

pub fn btn_cancel_transaction<'a, T: Clone + 'a>(msg: Option<T>) -> Container<'a, T> {
    let button = btn_destructive(None, t!("btn-cancel-transaction"), BtnWidth::Modal, msg);
    tooltip::tooltip_custom(
        tooltip::help_text(t!("transactions-cancel-tooltip")),
        button,
        Position::Top,
    )
}

pub fn btn_see_more<'a, T: Clone + 'a>(processing: bool, msg: T) -> Button<'a, T> {
    let label = if processing {
        t!("common-fetching")
    } else {
        t!("common-see-more")
    };
    btn_secondary(None, label, BtnWidth::Fill, (!processing).then_some(msg))
}

pub fn btn_send_invitation<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    btn_tertiary(None, t!("btn-send-invitation"), BtnWidth::L, msg)
}

pub fn btn_start_rescan<'a, T: Clone + 'a>(processing: bool, msg: Option<T>) -> Button<'a, T> {
    let label = if processing {
        t!("btn-starting-rescan")
    } else {
        t!("btn-start-rescan")
    };
    if msg.is_some() {
        btn_primary(None, label, BtnWidth::XL, msg)
    } else {
        btn_secondary(None, label, BtnWidth::XL, msg)
    }
}

pub fn btn_help_link<T: Clone + 'static>(
    label: impl Display,
    msg: Option<T>,
) -> Button<'static, T> {
    link(Some(icon::link_icon()), label).on_press_maybe(msg)
}

/// Talia: the page's one forward button, as on the iPhone (decided
/// 2026-11-30): white, at the full width of its column. `None` draws it
/// greyed out.
const WIDE_BTN_PADDING: [u16; 2] = [14 /* Top/Bottom */, 24 /* Left/Right */];

fn wide<'a, T: Clone + 'a>(label: impl Display, msg: Option<T>) -> Button<'a, T> {
    Button::new(
        container(button_text_wide(label))
            .padding(WIDE_BTN_PADDING)
            .center_x(Length::Fill),
    )
    .padding(0)
    .width(Length::Fill)
    .on_press_maybe(msg)
}

pub fn btn_forward<'a, T: Clone + 'a>(label: impl Display, msg: Option<T>) -> Button<'a, T> {
    wide(label, msg).style(theme::button::primary)
}

/// Talia: the forward button with the sum it acts on at its left and its
/// words at the right, as the iPhone's "Send selected" (decided 2026-12-28).
pub fn btn_forward_with_sum<'a, T: Clone + 'a>(
    sum: impl Display,
    label: impl Display,
    msg: T,
) -> Button<'a, T> {
    Button::new(
        row![
            button_text_wide(sum),
            Space::fill_width(),
            button_text_wide(label)
        ]
        .padding(WIDE_BTN_PADDING),
    )
    .padding(0)
    .width(Length::Fill)
    .on_press(msg)
    .style(theme::button::primary)
}

/// Talia: the red button at the same width, for the one action that deletes
/// (decided 2026-11-30).
pub fn btn_wide_destructive<'a, T: Clone + 'a>(
    label: impl Display,
    msg: Option<T>,
) -> Button<'a, T> {
    wide(label, msg).style(theme::button::destructive)
}

/// Talia: the quiet second button under [`btn_forward`], at the same width.
pub fn btn_beside_forward<'a, T: Clone + 'a>(label: impl Display, msg: Option<T>) -> Button<'a, T> {
    wide(label, msg).style(theme::button::secondary)
}

/// Talia: the one action of a small window (a scanner's "Scan again" or
/// "Open Settings"): the white button at the right end, as a dialog's action
/// is (decided 2026-11-30).
pub fn btn_window_action<'a, T: Clone + 'a>(label: impl Display, msg: T) -> Row<'a, T> {
    row![
        Space::fill_width(),
        btn_primary(None, label, BtnWidth::Auto, Some(msg)),
    ]
}

/// Talia: a transaction's page on mempool.space, in the browser (decided
/// 2026-12-28).
pub fn btn_view_on_mempool<'a, T: Clone + 'a>(msg: Option<T>) -> Button<'a, T> {
    btn_text_link(t!("btn-view-on-mempool"), msg)
}

/// Talia: a web link that opens in the browser when it is pressed, with a
/// copy icon next to it (decided 2026-12-30). `lines`: the link as it is read.
pub fn web_link<'a, T: Clone + 'a>(
    lines: impl IntoIterator<Item = String>,
    align: iced::alignment::Horizontal,
    open: T,
    copy: T,
) -> Row<'a, T> {
    let lines = lines.into_iter().map(|line| {
        crate::component::text::new::mono_small(line)
            .align_x(align)
            .into()
    });
    let link = Button::new(iced::widget::column(lines).align_x(align))
        .padding(0)
        .style(theme::button::field_control)
        .on_press(open);
    row![link, btn_copy_with_size(16, Some(copy)).padding(0)]
        .spacing(HSpacing::S)
        .align_y(iced::Alignment::Center)
}

/// Talia: a link in the accent green with no box ("Use all", "See all",
/// "Save address"), as the iPhone app writes them (decided 2026-11-30).
pub fn btn_text_link<'a, T: Clone + 'a>(label: impl Display, msg: Option<T>) -> Button<'a, T> {
    Button::new(caption(label).font(crate::font::MEDIUM))
        .padding(0)
        .style(theme::button::field_control)
        .on_press_maybe(msg)
}
