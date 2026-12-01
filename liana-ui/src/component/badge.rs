use iced::widget::container::Style;
use iced::{Background, Border};

use crate::{
    component::text::{self, Text},
    icon, theme,
    widget::*,
};

const BADGE_SIZE: u32 = 40;
pub const AVATAR_SIZE: u32 = 30;
const AVATAR_TEXT_SIZE: u32 = crate::component::text::scale::CAPTION;
const ICON_SIZE: u32 = BADGE_SIZE / 2;

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Tile {
    Org,
    Wallet,
    /// Talia: a vault, the safe of the iPhone app's Vault tab.
    Vault,
    Setting,
    About,
    KeyInternal,
    KeyExternal,
    KeyService,
    KeyImported,
    KeyHot,
    Device,
    Account,
    /// Talia: the 21st Capital account's Delete account row.
    Delete,
    /// Talia: the 21st Capital account's Log out row.
    LogOut,
    /// Talia: Elite Services, the iPhone app's crown.
    Elite,
    /// Talia: the iPhone app's people (Estate Plan, Vault owners, Setup
    /// meeting), star (Membership, a one-vault plan), diamond (a plan of
    /// three vaults or more), headset (Support) and limit gauge (Co-signing
    /// limits) (decided 2026-11-30).
    People,
    Star,
    Diamond,
    Support,
    Gauge,
    /// Talia: Support's "Schedule a meeting", the iPhone app's phone.
    Phone,
    DeviceMuted,
    Registering,
    RegFailed,
    Restricted,
    Import,
    Paste,
    /// Talia Desktop: reading a QR code with the camera.
    ScanQr,
    EnterToken,
    Mnemonic,
    Bitcoin,
    Network,
    Block,
    Backup,
    /// Talia: the Rescue Key, a rescue and the account's Rescue row: the
    /// parachute (decided 2026-11-30).
    Rescue,
    /// Talia: a timelocked layer that is open.
    Layer,
    /// Talia: a timelocked layer still waiting.
    LayerLocked,
    /// Talia: a vault's lock, in its Settings (decided 2026-12-01).
    Lock,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
enum TileStyle {
    Accent,
    Neutral,
    Muted,
    Danger,
}

#[derive(Debug, Copy, Clone, PartialEq)]
struct TileSize {
    size: u32,
    radius: f32,
    icon_size: u32,
}

/// Talia: the side of a row's tile, for a row that is sized after it
/// (decided 2026-11-30).
pub const TILE_SIZE: u32 = TileSize::DEFAULT.size;

impl TileSize {
    const DEFAULT: Self = Self {
        size: 44,
        radius: 12.0,
        icon_size: 20,
    };

    const L: Self = Self {
        size: 48,
        radius: 14.0,
        icon_size: 24,
    };

    const XL: Self = Self {
        size: 56,
        radius: 16.0,
        icon_size: 26,
    };
}

struct TileSpec<'a> {
    icon: crate::widget::Text<'a>,
    tone: TileStyle,
    size: TileSize,
}

pub fn badge_with_style<T, S>(icon: crate::widget::Text<'static>, style: S) -> Container<'static, T>
where
    S: Fn(&theme::Theme) -> Style + 'static,
{
    Container::new(icon.width(ICON_SIZE))
        .style(style)
        .center_x(BADGE_SIZE)
        .center_y(BADGE_SIZE)
}

macro_rules! icon_badge {
    ($name:ident, $icon:ident, $style:ident) => {
        pub fn $name<T>() -> Container<'static, T> {
            badge_with_style(icon::$icon(), theme::badge::$style)
        }
    };
}

icon_badge!(receive, receive_icon, simple);
icon_badge!(cycle, arrow_repeat, simple);
icon_badge!(spend, send_icon, simple);
icon_badge!(success, check_icon, success);

pub fn tile<'a, M>(tile: Tile) -> Container<'a, M> {
    let tone = tile_spec(tile).tone;
    let tone = if tone == TileStyle::Neutral {
        None
    } else {
        Some(tone)
    };
    tile_with_tone(tile, tone)
}

/// Talia: the same tile holding a drawing instead of an icon: a signing
/// device's own outline (`component::device::mark`; decided 2026-11-30).
pub fn tile_holding<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> Container<'a, M> {
    tile_holding_sized(content, TileSize::DEFAULT)
}

/// Talia: the tile of a row in a long list in a small window: a little
/// smaller, so six rows fit (the "Which device?" list; decided 2026-11-30).
pub fn tile_holding_compact<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> Container<'a, M> {
    tile_holding_sized(content, COMPACT)
}

fn tile_holding_sized<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    size: TileSize,
) -> Container<'a, M> {
    Container::new(content)
        .style(move |theme| tile_style(theme, TileStyle::Accent, size.radius))
        .center_x(size.size)
        .center_y(size.size)
}

pub fn tile_accent<'a, M>(tile: Tile) -> Container<'a, M> {
    tile_with_tone(tile, Some(TileStyle::Accent))
}

/// The size of `tile_holding_compact`.
const COMPACT: TileSize = TileSize {
    size: 36,
    radius: 10.0,
    icon_size: 20,
};

/// Talia: a tile beside a field, the size of a compact device outline (a
/// key's device on Settings > Vault; decided 2026-12-01).
pub fn tile_compact<'a, M>(tile: Tile) -> Container<'a, M> {
    let tone = tile_spec(tile).tone;
    let tone = (tone != TileStyle::Neutral).then_some(tone);
    tile_sized(tile, tone, COMPACT)
}

fn tile_with_tone<'a, M>(name: Tile, tone: Option<TileStyle>) -> Container<'a, M> {
    let size = tile_spec(name).size;
    tile_sized(name, tone, size)
}

fn tile_sized<'a, M>(name: Tile, tone: Option<TileStyle>, size: TileSize) -> Container<'a, M> {
    let none = tone.is_none();
    let spec = tile_spec(name);
    let tone = tone.unwrap_or(spec.tone);
    let icon =
        spec.icon
            .width(size.size)
            .size(size.icon_size)
            .style(move |theme: &theme::Theme| {
                let tone = if !theme.is_business() && none {
                    TileStyle::Accent
                } else {
                    tone
                };
                iced::widget::text::Style {
                    color: Some(tile_tone(theme, tone).fg),
                }
            });

    Container::new(icon)
        .style(move |theme| tile_style(theme, tone, size.radius))
        .center_x(size.size)
        .center_y(size.size)
}

pub fn avatar<'a, M: 'a>(initials: String) -> Container<'a, M> {
    Container::new(
        text::new::small_caption(initials)
            .size(AVATAR_TEXT_SIZE)
            .bold(),
    )
    .center_x(AVATAR_SIZE)
    .center_y(AVATAR_SIZE)
    .style(theme::badge::avatar)
}

macro_rules! tile_specs {
    ($(($variant:ident, $icon:ident, $tone:ident, $size:ident)),* $(,)?) => {
        fn tile_spec<'a>(name: Tile) -> TileSpec<'a> {
            match name {
                $(Tile::$variant => TileSpec {
                    icon: icon::$icon(),
                    tone: TileStyle::$tone,
                    size: TileSize::$size,
                },)*
            }
        }
    };
}

tile_specs! {
    (Org, org_icon, Accent, DEFAULT),
    (Wallet, wallet_icon, Accent, DEFAULT),
    (Vault, home_icon, Accent, DEFAULT),
    (Setting, wrench_icon, Accent, DEFAULT),
    (About, tooltip_icon, Accent, DEFAULT),
    (KeyInternal, round_key_icon, Neutral, DEFAULT),
    (KeyExternal, scale_icon, Neutral, DEFAULT),
    (KeyService, shield_icon, Neutral, DEFAULT),
    (KeyImported, file_icon, Neutral, DEFAULT),
    (KeyHot, round_key_icon, Danger, DEFAULT),
    (Device, usb_icon, Neutral, DEFAULT),
    (Account, person_icon, Neutral, DEFAULT),
    (Delete, trash_icon, Neutral, DEFAULT),
    (LogOut, logout_icon, Neutral, DEFAULT),
    (Elite, crown_icon, Neutral, DEFAULT),
    (People, users_group_icon, Neutral, DEFAULT),
    (Star, star_icon, Neutral, DEFAULT),
    (Diamond, diamond_icon, Neutral, DEFAULT),
    (Support, headset_icon, Neutral, DEFAULT),
    (Gauge, limit_gauge_icon, Neutral, DEFAULT),
    (Phone, phone_icon, Neutral, DEFAULT),
    (DeviceMuted, usb_icon, Muted, DEFAULT),
    (Registering, usb_icon, Accent, L),
    (RegFailed, warning_icon, Danger, L),
    (Restricted, lock_icon, Muted, XL),
    (Import, import_icon, Neutral, DEFAULT),
    (Paste, paste_icon, Neutral, DEFAULT),
    (ScanQr, scan_icon, Neutral, DEFAULT),
    (EnterToken, enter_box_icon, Neutral, DEFAULT),
    (Mnemonic, edit_icon, Neutral, DEFAULT),
    (Bitcoin, bitcoin_icon, Accent, DEFAULT),
    (Network, network_icon, Neutral, DEFAULT),
    (Block, block_icon, Neutral, DEFAULT),
    (Backup, backup_icon, Neutral, DEFAULT),
    (Rescue, parachute_icon, Neutral, DEFAULT),
    (Layer, clock_icon, Neutral, DEFAULT),
    (LayerLocked, lock_icon, Muted, DEFAULT),
    (Lock, lock_icon, Accent, DEFAULT),
}

fn tile_tone(theme: &theme::Theme, tone: TileStyle) -> theme::palette::Tile {
    match tone {
        TileStyle::Accent => theme.colors.tile_tones.accent,
        TileStyle::Neutral => theme.colors.tile_tones.neutral,
        TileStyle::Muted => theme.colors.tile_tones.muted,
        TileStyle::Danger => theme.colors.tile_tones.danger,
    }
}

fn tile_style(theme: &theme::Theme, tone: TileStyle, radius: f32) -> Style {
    let tone = tile_tone(theme, tone);

    Style {
        background: Some(Background::Color(
            tone.bg.unwrap_or(theme.colors.tile_tones.background),
        )),
        text_color: Some(tone.fg),
        border: Border {
            radius: radius.into(),
            width: 0.0,
            color: iced::Color::TRANSPARENT,
            ..Default::default()
        },
        ..Default::default()
    }
}
