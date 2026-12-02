use crate::{component::text::P1_SIZE, widget::*};
use iced::{alignment, Font, Length};
use iced_core::text::LineHeight;

pub const ICON_SIZE_L: u16 = 32;
pub const ICON_SIZE_M: u16 = 24;
pub const ICON_SIZE_S: u16 = 16;

// Talia Desktop: the Talia iPhone app's icons (decided 2026-11-14). One font,
// static/icons/talia-icons: the Tabler outline set the app draws (MIT), cut
// down to the glyphs below, plus the app's own key, vault and refresh marks.
// Every function keeps Liana's name, so no caller changes; the glyph behind
// it is ours. static/icons/talia-icons/build_font.py rebuilds the font.
const TALIA_ICONS: Font = Font::with_name("talia-icons");
pub(crate) const FONT_ICON_WIDTH: f32 = 20.0;

/// The app's own drawn key (KeyIcon), the one key icon everywhere.
const KEY: char = '\u{E000}';
/// The app's Vault tab icon (VaultIcon): a safe.
const VAULT: char = '\u{E001}';
/// The app's refresh arrow, its head at the top left.
const REFRESH: char = '\u{E002}';

fn font_icon<'a>(font: Font, unicode: char) -> Text<'a> {
    Text::new(unicode.to_string())
        .font(font)
        .width(Length::Fixed(FONT_ICON_WIDTH))
        .align_x(alignment::Horizontal::Center)
        .size(P1_SIZE)
}

fn font_icon_no_padding<'a>(font: Font, unicode: char) -> Text<'a> {
    Text::new(unicode.to_string())
        .font(font)
        .align_x(alignment::Horizontal::Center)
        .size(P1_SIZE)
        .line_height(LineHeight::Relative(1.0))
}

fn talia_icon<'a>(unicode: char) -> Text<'a> {
    font_icon(TALIA_ICONS, unicode)
}

fn talia_icon_no_padding<'a>(unicode: char) -> Text<'a> {
    font_icon_no_padding(TALIA_ICONS, unicode)
}

/// Tabler: x.
pub fn cross_icon<'a>() -> Text<'a> {
    talia_icon_no_padding('\u{EB55}')
}

/// Tabler: x.
pub fn big_cross_icon<'a>() -> Text<'a> {
    talia_icon('\u{EB55}')
}

/// Tabler: arrow-down.
pub fn arrow_down<'a>() -> Text<'a> {
    talia_icon('\u{EA16}')
}

/// Tabler: arrow-right.
pub fn arrow_right<'a>() -> Text<'a> {
    talia_icon('\u{EA1F}')
}

/// Tabler: corner-down-right.
pub fn arrow_return_right() -> Text<'static> {
    talia_icon('\u{EA7D}')
}

/// Tabler: chevron-right.
pub fn chevron_right() -> Text<'static> {
    talia_icon('\u{EA61}')
}

/// Talia: Rescue is the parachute, as in the iPhone app (Tabler: parachute,
/// drawn into our font by build_font.py; decided 2026-11-30). It took the
/// place of the three arrows chasing round a circle, which stay in the font
/// at E004.
pub fn recovery_icon<'a>() -> Text<'a> {
    parachute_icon()
}

/// Tabler: parachute. The Rescue icon.
pub fn parachute_icon<'a>() -> Text<'a> {
    talia_icon('\u{E005}')
}

/// Tabler: arrows-sort, the iPhone app's ⇅ on Send's amount chip that
/// switches between money and BTC (drawn into our font by build_font.py;
/// decided 2026-11-30).
pub fn arrows_sort_icon<'a>() -> Text<'a> {
    talia_icon('\u{E00F}')
}

/// Tabler: crown, the iPhone app's Elite Services icon (drawn into our font
/// by build_font.py; decided 2026-11-30).
pub fn crown_icon<'a>() -> Text<'a> {
    talia_icon('\u{E006}')
}

/// The iPhone app's own account and Elite Services icons, drawn into our font
/// from its paths by build_font.py (decided 2026-11-30).
/// Tabler: users-group. Estate Plan, Vault owners, Setup meeting.
pub fn users_group_icon<'a>() -> Text<'a> {
    talia_icon('\u{E008}')
}

/// Tabler: star. Membership, a one-vault plan.
pub fn star_icon<'a>() -> Text<'a> {
    talia_icon('\u{E009}')
}

/// Tabler: headset. Support.
pub fn headset_icon<'a>() -> Text<'a> {
    talia_icon('\u{E00A}')
}

/// Tabler: logout. Log out.
pub fn logout_icon<'a>() -> Text<'a> {
    talia_icon('\u{E00B}')
}

/// The iPhone app's limit gauge. Co-signing limits.
pub fn limit_gauge_icon<'a>() -> Text<'a> {
    talia_icon('\u{E00C}')
}

/// Tabler: phone. Support's "Schedule a meeting".
pub fn phone_icon<'a>() -> Text<'a> {
    talia_icon('\u{E00E}')
}

/// Tabler: diamond. A plan of three vaults or more.
pub fn diamond_icon<'a>() -> Text<'a> {
    talia_icon('\u{E00D}')
}

/// Tabler: address-book, drawn into our font by build_font.py (decided
/// 2026-11-30). The address book's control in Send's address field.
pub fn address_book_icon<'a>() -> Text<'a> {
    talia_icon('\u{E007}')
}

/// Tabler: plug.
pub fn plug_icon() -> Text<'static> {
    talia_icon('\u{EBD9}')
}

pub fn reload_icon<'a>() -> Text<'a> {
    talia_icon(REFRESH)
}

/// Tabler: download.
pub fn import_icon<'a>() -> Text<'a> {
    talia_icon('\u{EA96}')
}

/// Tabler: wallet.
pub fn wallet_icon<'a>() -> Text<'a> {
    talia_icon('\u{EB75}')
}

/// Tabler: currency-bitcoin.
pub fn bitcoin_icon<'a>() -> Text<'a> {
    talia_icon('\u{EBAB}')
}

/// Tabler: box.
pub fn block_icon<'a>() -> Text<'a> {
    talia_icon('\u{EA45}')
}

/// A solid dot, drawn for this font.
pub fn dot_icon() -> Text<'static> {
    talia_icon('\u{E003}')
}

/// Tabler: user.
pub fn person_icon<'a>() -> Text<'a> {
    talia_icon('\u{EB4D}')
}

/// Tabler: info-circle.
pub fn tooltip_icon<'a>() -> Text<'a> {
    talia_icon('\u{EAC5}')
}

/// Tabler: plus.
pub fn plus_icon<'a>() -> Text<'a> {
    talia_icon('\u{EB0B}')
}

/// Tabler: minus.
pub fn minus_icon<'a>() -> Text<'a> {
    talia_icon('\u{EAF2}')
}

/// Tabler: alert-triangle.
pub fn warning_icon<'a>() -> Text<'a> {
    talia_icon('\u{EA06}')
}

/// Tabler: shield.
pub fn shield_icon<'a>() -> Text<'a> {
    talia_icon('\u{EB24}')
}

/// Tabler: lock.
pub fn lock_icon<'a>() -> Text<'a> {
    talia_icon('\u{EAE2}')
}

/// Tabler: alert-triangle, solid.
pub fn warning_fill_icon() -> Text<'static> {
    talia_icon('\u{E011}')
}

/// Tabler: cpu.
pub fn chip_icon<'a>() -> Text<'a> {
    talia_icon('\u{EF8E}')
}

/// Tabler: trash.
pub fn trash_icon<'a>() -> Text<'a> {
    talia_icon('\u{EB41}')
}

/// Tabler: chevron-right.
pub fn collapse_icon<'a>() -> Text<'a> {
    talia_icon('\u{EA61}')
}

/// Tabler: chevron-down.
pub fn collapsed_icon<'a>() -> Text<'a> {
    talia_icon('\u{EA5F}')
}

/// Tabler: chevron-down.
pub fn down_icon() -> Text<'static> {
    talia_icon('\u{EA5F}')
}

/// Tabler: chevron-up.
pub fn up_icon() -> Text<'static> {
    talia_icon('\u{EA62}')
}

/// Tabler: network.
pub fn network_icon<'a>() -> Text<'a> {
    talia_icon('\u{F09F}')
}

/// Tabler: chevron-left.
pub fn previous_icon<'a>() -> Text<'a> {
    talia_icon('\u{EA60}')
}

/// Tabler: check.
pub fn check_icon<'a>() -> Text<'a> {
    talia_icon('\u{EA5E}')
}

/// Tabler: check.
pub fn check_mark_icon<'a>() -> Text<'a> {
    talia_icon_no_padding('\u{EA5E}')
}

pub fn round_key_icon<'a>() -> Text<'a> {
    talia_icon(KEY)
}

/// Tabler: file-export.
pub fn backup_icon<'a>() -> Text<'a> {
    talia_icon('\u{EDE9}')
}

/// Tabler: file-import.
pub fn restore_icon<'a>() -> Text<'a> {
    talia_icon('\u{EDEA}')
}

/// Tabler: tool.
pub fn wrench_icon<'a>() -> Text<'a> {
    talia_icon('\u{EB40}')
}

/// Tabler: link.
pub fn link_icon() -> Text<'static> {
    talia_icon('\u{EADE}')
}

/// Tabler: clipboard.
pub fn paste_icon<'a>() -> Text<'a> {
    talia_icon('\u{EA6F}')
}

/// Tabler: scan, the iPhone app's QR scan icon (ScanIcon).
pub fn scan_icon<'a>() -> Text<'a> {
    talia_icon('\u{EBC8}')
}

/// Tabler: usb.
pub fn usb_icon<'a>() -> Text<'a> {
    talia_icon('\u{F00C}')
}

/// Tabler: device-usb.
pub fn usb_drive_icon<'a>() -> Text<'a> {
    talia_icon('\u{FC59}')
}

/// Tabler: server.
pub fn hdd_icon() -> Text<'static> {
    talia_icon('\u{EB1F}')
}

/// Tabler: login-2.
pub fn enter_box_icon<'a>() -> Text<'a> {
    talia_icon('\u{FC76}')
}

/// Tabler: list-details.
pub fn collection_icon() -> Text<'static> {
    talia_icon('\u{EF40}')
}

/// Tabler: building.
pub fn org_icon<'a>() -> Text<'a> {
    talia_icon('\u{EA4F}')
}

/// Tabler: coins.
pub fn coins_icon() -> Text<'static> {
    talia_icon('\u{F65D}')
}

/// Tabler: arrow-down, the app's received arrow.
pub fn receive_icon() -> Text<'static> {
    talia_icon('\u{EA16}')
}

/// Tabler: arrow-up, the app's sent arrow.
pub fn send_icon<'a>() -> Text<'a> {
    talia_icon('\u{EA25}')
}

/// Tabler: settings.
pub fn settings_icon() -> Text<'static> {
    talia_icon('\u{EB20}')
}

/// Tabler: clock.
pub fn clock_icon<'a>() -> Text<'a> {
    talia_icon('\u{EA70}')
}

/// Tabler: clock, solid.
pub fn clock_fill_icon() -> Text<'static> {
    talia_icon('\u{E010}')
}

/// Tabler: pencil.
pub fn edit_icon_padding<'a>() -> Text<'a> {
    talia_icon('\u{EB04}')
}

/// Tabler: pencil.
pub fn edit_icon<'a>() -> Text<'a> {
    talia_icon_no_padding('\u{EB04}')
}

/// Tabler: qrcode.
pub fn qr_icon<'a>() -> Text<'a> {
    talia_icon('\u{EB11}')
}

/// Tabler: copy.
pub fn copy_icon<'a>() -> Text<'a> {
    talia_icon_no_padding('\u{EA7A}')
}

/// Tabler: file-export.
pub fn file_icon<'a>() -> Text<'a> {
    talia_icon('\u{EDE9}')
}

/// Tabler: repeat.
pub fn arrow_repeat() -> Text<'static> {
    talia_icon('\u{EB72}')
}

pub fn home_icon<'a>() -> Text<'a> {
    talia_icon(VAULT)
}

pub fn key_icon<'a>() -> Text<'a> {
    talia_icon(KEY)
}

/// Tabler: history.
pub fn history_icon() -> Text<'static> {
    talia_icon('\u{EBEA}')
}

/// Tabler: clipboard.
pub fn clipboard_icon<'a>() -> Text<'a> {
    talia_icon('\u{EA6F}')
}

/// Tabler: circle-check.
pub fn circle_check_icon() -> Text<'static> {
    talia_icon('\u{EA67}')
}

/// Tabler: circle-x.
pub fn circle_cross_icon() -> Text<'static> {
    talia_icon('\u{EA6A}')
}

/// Tabler: scale.
pub fn scale_icon<'a>() -> Text<'a> {
    talia_icon('\u{EBC2}')
}

/// Talia: Tabler's "fingerprint" outline (MIT), the set the icon font is cut
/// from, drawn from its SVG until the font has the glyph (decided
/// 2026-12-01). The lock screen's Touch ID button.
const FINGERPRINT: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="M18.9 7a8 8 0 0 1 1.1 5v1a6 6 0 0 0 .8 3"/><path d="M8 11a4 4 0 0 1 8 0v1a10 10 0 0 0 2 6"/><path d="M12 11v2a14 14 0 0 0 2.5 8"/><path d="M8 15a18 18 0 0 0 1.8 6"/><path d="M4.9 19a22 22 0 0 1 -.9 -7v-1a8 8 0 0 1 12 -6.950"/></svg>"##;

const EYE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="M10 12a2 2 0 1 0 4 0a2 2 0 0 0 -4 0"/><path d="M21 12c-2.4 4 -5.4 6 -9 6c-3.6 0 -6.6 -2 -9 -6c2.4 -4 5.4 -6 9 -6c3.6 0 6.6 2 9 6"/></svg>"##;

const EYE_OFF: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="M10.585 10.587a2 2 0 0 0 2.829 2.828"/><path d="M16.681 16.673a8.717 8.717 0 0 1 -4.681 1.327c-3.6 0 -6.6 -2 -9 -6c1.272 -2.12 2.712 -3.678 4.32 -4.674m2.86 -1.146a9.055 9.055 0 0 1 1.82 -.18c3.6 0 6.6 2 9 6c-.666 1.11 -1.379 2.067 -2.138 2.87"/><path d="M3 3l18 18"/></svg>"##;

const SPLIT: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="M12 5h7a2 2 0 0 1 2 2v10a2 2 0 0 1 -2 2h-7z" fill="#000000" fill-opacity="0.3" stroke="none"/><path d="M3 7a2 2 0 0 1 2 -2h14a2 2 0 0 1 2 2v10a2 2 0 0 1 -2 2h-14a2 2 0 0 1 -2 -2z"/><path d="M12 5v14"/></svg>"##;

/// Talia: Split, at the tab strip's right end (decided 2026-12-02): a
/// window with one divider, its right half tinted where the second pane
/// appears. In the quiet text colour, as the + beside it.
pub fn split_icon<'a>(size: f32) -> Svg<'a> {
    Svg::new(iced::widget::svg::Handle::from_memory(SPLIT.as_bytes()))
        .width(size)
        .height(size)
        .style(|theme: &crate::theme::Theme, _| iced::widget::svg::Style {
            color: Some(theme.colors.text.secondary),
        })
}

/// Talia: the eye beside the Vault page's balance (decided 2026-12-02),
/// Tabler's outline eye as the app's other icons: open while the balances
/// show, struck through while they are hidden. In the quiet text colour.
pub fn eye_icon<'a>(hidden: bool, size: f32) -> Svg<'a> {
    let svg = if hidden { EYE_OFF } else { EYE };
    Svg::new(iced::widget::svg::Handle::from_memory(svg.as_bytes()))
        .width(size)
        .height(size)
        .style(|theme: &crate::theme::Theme, _| iced::widget::svg::Style {
            color: Some(theme.colors.text.secondary),
        })
}

/// Talia: the fingerprint at `size`, in the colour of the white button's own
/// label, the button it stands on (decided 2026-12-01).
pub fn fingerprint_icon<'a>(size: f32) -> Svg<'a> {
    Svg::new(iced::widget::svg::Handle::from_memory(
        FINGERPRINT.as_bytes(),
    ))
    .width(size)
    .height(size)
    .style(|theme: &crate::theme::Theme, _| iced::widget::svg::Style {
        color: Some(theme.colors.buttons.primary.active.text),
    })
}
