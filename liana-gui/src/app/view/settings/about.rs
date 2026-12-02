use liana_ui::{
    component::panels::setting::{header, page, version_card, SectionKind},
    widget::Element,
};

use crate::app::{
    cache::Cache,
    error::Error,
    menu::Menu,
    view::{
        dashboard,
        message::{Message, SettingsMessage},
        settings::SETTING_MSG,
    },
};

pub fn about_section<'a>(
    cache: &'a Cache,
    warning: Option<&'a Error>,
    lianad_version: Option<&String>,
) -> Element<'a, Message> {
    let header = header(
        Some(SETTING_MSG),
        Some(SectionKind::About.title()),
        Some(SettingsMessage::AboutSection.into()),
    );

    let versions = vec![
        format!("Talia Desktop v{}", crate::VERSION),
        "Based on Liana by Wizardsardine".to_string(),
        format!("liana-gui v{}", crate::VERSION),
    ]
    .into_iter()
    .chain(lianad_version.map(|version| format!("lianad v{version}")))
    .collect();
    let version_card = version_card(versions);

    let content = page(header, vec![version_card.into()]);

    dashboard(&Menu::Settings, cache, warning, content)
}
