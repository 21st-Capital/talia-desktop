use crate::widget::Svg;
use iced::{widget::svg::Handle, window::icon};

const LIANA_APP_ICON: &[u8] = include_bytes!("../static/logos/talia-desktop-app-icon.png");
const LIANA_BUSINESS_APP_ICON: &[u8] =
    include_bytes!("../static/logos/liana-business-app-icon.png");
const LIANA_LOGO_GREEN: &[u8] = include_bytes!("../static/logos/TALIA_SYMBOL.svg");
const LIANA_LOGO_BLUE: &[u8] = include_bytes!("../static/logos/LIANA_SYMBOL_Blue.svg");
const LIANA_BRAND_GREY: &[u8] = include_bytes!("../static/logos/LIANA_BRAND_Gray.svg");
const LIANA_WALLET_LOGO: &[u8] = include_bytes!("../static/logos/talia_logo.svg");
const LIANA_BUSINESS_LOGO: &[u8] = include_bytes!("../static/logos/liana_business.svg");
const WIZARDSARDINE_LETTERING: &[u8] = include_bytes!("../static/logos/logo-wizardsardine.svg");
/// Talia: 21st Capital's logo, white with its gold "CAPITAL": the iPhone
/// app's assets/21c_logo_white.png, trimmed to its letters (decided
/// 2026-11-30).
const TWENTY_FIRST_CAPITAL_LOGO: &[u8] = include_bytes!("../static/logos/21c_logo_white.png");
/// Talia: its black version for the light scheme, the iPhone app's
/// assets/21c_logo_black.png trimmed the same way (decided 2026-12-01).
const TWENTY_FIRST_CAPITAL_LOGO_BLACK: &[u8] = include_bytes!("../static/logos/21c_logo_black.png");
/// The logo's own width over its height (688 x 258 pixels).
pub const TWENTY_FIRST_CAPITAL_LOGO_RATIO: f32 = 688.0 / 258.0;

/// Talia: 21st Capital's logo, for the company's own pages such as
/// Support (decided 2026-11-30). Set its height; the width follows.
pub fn twenty_first_capital_logo(height: f32) -> iced::widget::Image {
    let logo = if crate::theme::appearance::is_light() {
        TWENTY_FIRST_CAPITAL_LOGO_BLACK
    } else {
        TWENTY_FIRST_CAPITAL_LOGO
    };
    iced::widget::image(iced::widget::image::Handle::from_bytes(logo))
        .height(height)
        .width(height * TWENTY_FIRST_CAPITAL_LOGO_RATIO)
}

pub fn liana_app_icon() -> icon::Icon {
    icon::from_file_data(LIANA_APP_ICON, None).unwrap()
}

pub fn liana_business_app_icon() -> icon::Icon {
    icon::from_file_data(LIANA_BUSINESS_APP_ICON, None).unwrap()
}

/// Talia: the logo's off-white strokes and words in ink, and its gold dot in
/// the deeper gold, on paper, as the iPhone app draws it in light mode
/// (decided 2026-12-01).
fn on_paper(svg: &[u8]) -> Vec<u8> {
    String::from_utf8_lossy(svg)
        .replace("#F4F1E8", "#13251F")
        .replace("#F2A900", "#C77F00")
        .into_bytes()
}

/// The logo for the scheme drawn now.
fn in_scheme(svg: &'static [u8], light: &'static std::sync::OnceLock<Vec<u8>>) -> Handle {
    if crate::theme::appearance::is_light() {
        Handle::from_memory(light.get_or_init(|| on_paper(svg)).clone())
    } else {
        Handle::from_memory(svg.to_vec())
    }
}

static LIANA_LOGO_GREEN_LIGHT: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
static LIANA_WALLET_LOGO_LIGHT: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();

pub fn liana_green_logo() -> Svg<'static> {
    Svg::new(in_scheme(LIANA_LOGO_GREEN, &LIANA_LOGO_GREEN_LIGHT))
}

/// Talia: the mark for a place that borrows, such as the middle of a QR
/// tile (decided 2026-11-30).
pub fn talia_mark<'a>() -> Svg<'a> {
    Svg::new(Handle::from_memory(LIANA_LOGO_GREEN.to_vec()))
}

pub fn liana_blue_logo() -> Svg<'static> {
    let h = Handle::from_memory(LIANA_LOGO_BLUE.to_vec());
    Svg::new(h)
}

pub fn liana_brand_grey() -> Svg<'static> {
    let h = Handle::from_memory(LIANA_BRAND_GREY.to_vec());
    Svg::new(h)
}

pub fn liana_wallet_logo() -> Svg<'static> {
    Svg::new(in_scheme(LIANA_WALLET_LOGO, &LIANA_WALLET_LOGO_LIGHT))
}

pub fn liana_business_logo() -> Svg<'static> {
    let h = Handle::from_memory(LIANA_BUSINESS_LOGO.to_vec());
    Svg::new(h)
}

pub fn wizardsardine() -> Svg<'static> {
    let h = Handle::from_memory(WIZARDSARDINE_LETTERING.to_vec());
    Svg::new(h)
}

const CREATE_NEW_WALLET_ICON: &[u8] = include_bytes!("../static/icons/blueprint.svg");

pub fn create_new_wallet_icon() -> Svg<'static> {
    let h = Handle::from_memory(CREATE_NEW_WALLET_ICON.to_vec());
    Svg::new(h)
}

const PARTICIPATE_IN_NEW_WALLET_ICON: &[u8] = include_bytes!("../static/icons/discussion.svg");

pub fn participate_in_new_wallet_icon() -> Svg<'static> {
    let h = Handle::from_memory(PARTICIPATE_IN_NEW_WALLET_ICON.to_vec());
    Svg::new(h)
}

const RESTORE_WALLET_ICON: &[u8] = include_bytes!("../static/icons/syncdata.svg");

pub fn restore_wallet_icon() -> Svg<'static> {
    let h = Handle::from_memory(RESTORE_WALLET_ICON.to_vec());
    Svg::new(h)
}

const SUCCESS_MARK_ICON: &[u8] = include_bytes!("../static/icons/success-mark.svg");

pub fn success_mark_icon() -> Svg<'static> {
    let h = Handle::from_memory(SUCCESS_MARK_ICON.to_vec());
    Svg::new(h)
}

const KEY_MARK_ICON: &[u8] = include_bytes!("../static/icons/key-mark.svg");

pub fn key_mark_icon() -> Svg<'static> {
    let h = Handle::from_memory(KEY_MARK_ICON.to_vec());
    Svg::new(h)
}
