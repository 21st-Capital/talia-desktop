use iced::{
    widget::{column, row, tooltip, Space},
    Alignment, Length,
};

use super::{header, SETTING_MSG};

use liana_ui::{
    component::{
        card,
        checkbox::{toggler_button, TogglerSize},
        panels::setting::{page, setting_row, SectionKind},
        pick_list, segmented,
        text::new,
        tooltip::help_text,
        tooltip_custom,
    },
    icon,
    spacing::VSpacing,
    theme::{self, Appearance},
    widget::*,
};

use crate::app::cache;
use crate::app::error::Error;
use crate::app::menu::Menu;
use crate::app::settings::fiat::PriceSetting;
use crate::app::view::dashboard;
use crate::app::view::message::*;
use crate::app::view::settings::SettingsMessage;
use crate::services::fiat::{Currency, ALL_PRICE_SOURCES};
use crate::t;
use liana_i18n::{self as i18n, SupportedLocale};

pub fn general_section<'a>(
    cache: &'a cache::Cache,
    new_price_setting: &'a PriceSetting,
    currencies_list: &'a [Currency],
    warning: Option<&'a Error>,
) -> Element<'a, Message> {
    let header = header(
        Some(SETTING_MSG),
        Some(SectionKind::General.title()),
        Some(SettingsMessage::GeneralSection.into()),
    );

    let language = language();
    let appearance = appearance();
    let fiat_price = fiat_price(new_price_setting, currencies_list);
    let update_notice = update_notice();

    let content = page(
        header,
        vec![language, appearance, fiat_price, update_notice],
    );

    dashboard(&Menu::Settings, cache, warning, content)
}

pub fn language<'a>() -> Element<'a, Message> {
    let picker = pick_list::pick_list(
        &SupportedLocale::OFFERED[..],
        Some(i18n::current_locale()),
        |locale| SettingsMessage::LanguageEdited(locale).into(),
    )
    .padding(pick_list::PICK_LIST_PADDING);
    let language = setting_row(t!("settings-language"), None, picker);
    let description =
        new::caption(t!("settings-language-description")).style(theme::text::secondary);

    card::simple(column![language, description].spacing(VSpacing::S))
        .width(Length::Fill)
        .into()
}

/// Talia: the iPhone's Theme choice, under the language as on the phone's
/// General page: System, Light or Dark (decided 2026-12-01). It changes the
/// app at once.
pub fn appearance<'a>() -> Element<'a, Message> {
    let options: Vec<(Appearance, String)> = Appearance::ALL
        .iter()
        .map(|&a| {
            let label = match a {
                Appearance::System => t!("settings-theme-system"),
                Appearance::Light => t!("settings-theme-light"),
                Appearance::Dark => t!("settings-theme-dark"),
            };
            (a, label)
        })
        .collect();
    let choice = segmented::segmented(&options, &theme::appearance::get(), |a| {
        SettingsMessage::AppearanceEdited(*a).into()
    });
    card::simple(setting_row(t!("settings-theme"), None, choice))
        .width(Length::Fill)
        .into()
}

/// The signed "new version" notice, on unless switched off (decided 2026-11-30).
pub fn update_notice<'a>() -> Element<'a, Message> {
    let help = tooltip_custom(
        help_text(t!("settings-update-notice-tooltip")),
        icon::tooltip_icon().style(theme::text::secondary),
        tooltip::Position::Bottom,
    );
    let toggler = toggler_button(
        crate::update_notice::is_enabled(),
        TogglerSize::Normal,
        |enabled| SettingsMessage::UpdateNoticeEdited(enabled).into(),
    );
    let row = setting_row(t!("settings-update-notice"), Some(help.into()), toggler);
    card::simple(row).width(Length::Fill).into()
}

/// Talia: the currency Send uses, or Bitcoin Only, as the iPhone's "Fiat
/// currency" offers it (decided 2026-11-30). On by default, in US dollars;
/// off, Send and the fee lines show BTC and sats only.
pub fn fiat_price<'a>(
    new_price_setting: &'a PriceSetting,
    currencies_list: &'a [Currency],
) -> Element<'a, Message> {
    let fiat_tooltip = tooltip_custom(
        help_text(t!("settings-fiat-price-tooltip")),
        icon::warning_icon().style(theme::text::warning),
        tooltip::Position::Bottom,
    );
    let toggler = toggler_button(
        new_price_setting.is_enabled,
        TogglerSize::Normal,
        |enabled| FiatMessage::Enable(enabled).into(),
    );
    let fiat = setting_row(
        t!("settings-fiat-currency"),
        Some(fiat_tooltip.into()),
        toggler,
    );
    let line = new::caption(if new_price_setting.is_enabled {
        t!("settings-fiat-currency-on")
    } else {
        t!("settings-fiat-currency-off")
    })
    .style(theme::text::secondary);

    let source_picker = pick_list::pick_list(
        &ALL_PRICE_SOURCES[..],
        Some(new_price_setting.source),
        |source| FiatMessage::SourceEdited(source).into(),
    )
    .padding(pick_list::PICK_LIST_PADDING);
    let source = new_price_setting
        .is_enabled
        .then(|| setting_row(t!("settings-exchange-rate-source"), None, source_picker));

    let currency_picker = pick_list::pick_list(
        currencies_list,
        Some(new_price_setting.currency),
        |currency| FiatMessage::CurrencyEdited(currency).into(),
    )
    .padding(pick_list::PICK_LIST_PADDING);
    let currency = new_price_setting
        .is_enabled
        .then(|| setting_row(t!("settings-currency"), None, currency_picker));

    let attribution = new_price_setting
        .source
        .attribution()
        .filter(|_| new_price_setting.is_enabled)
        .map(|s| {
            row![
                Space::fill_width(),
                new::caption(s).style(theme::text::secondary)
            ]
            .align_y(Alignment::Center)
        });

    // The currency first: it is what Send shows.
    let content = column![
        column![fiat, line].spacing(VSpacing::S),
        currency,
        source,
        attribution
    ]
    .spacing(VSpacing::L);

    card::simple(content).width(Length::Fill).into()
}
