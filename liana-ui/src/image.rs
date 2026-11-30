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
/// The logo's own width over its height (688 x 258 pixels).
pub const TWENTY_FIRST_CAPITAL_LOGO_RATIO: f32 = 688.0 / 258.0;

/// Talia: 21st Capital's logo, for the company's own pages such as
/// Support (decided 2026-11-30). Set its height; the width follows.
pub fn twenty_first_capital_logo(height: f32) -> iced::widget::Image {
    iced::widget::image(iced::widget::image::Handle::from_bytes(
        TWENTY_FIRST_CAPITAL_LOGO,
    ))
    .height(height)
    .width(height * TWENTY_FIRST_CAPITAL_LOGO_RATIO)
}

pub fn liana_app_icon() -> icon::Icon {
    icon::from_file_data(LIANA_APP_ICON, None).unwrap()
}

pub fn liana_business_app_icon() -> icon::Icon {
    icon::from_file_data(LIANA_BUSINESS_APP_ICON, None).unwrap()
}

pub fn liana_green_logo() -> Svg<'static> {
    let h = Handle::from_memory(LIANA_LOGO_GREEN.to_vec());
    Svg::new(h)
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
    let h = Handle::from_memory(LIANA_WALLET_LOGO.to_vec());
    Svg::new(h)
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
