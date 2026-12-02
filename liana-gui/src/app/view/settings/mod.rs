pub mod about;
pub mod backend;
pub mod general;
pub mod import_export;
pub mod node;
pub mod talia_backup_qr;
pub mod wallet;

use liana_ui::{
    component::{
        self,
        panels::setting::{header, settings_section, SectionKind},
    },
    widget::*,
};

use super::{dashboard, message::*};

use crate::app::{cache::Cache, menu::Menu};

const SETTING_MSG: Message = Message::Menu(Menu::Settings);

pub fn list(cache: &Cache, is_remote_backend: bool) -> Element<'_, Message> {
    let general = settings_section(
        SectionKind::General,
        Message::Settings(SettingsMessage::GeneralSection),
    );

    let node = settings_section(
        SectionKind::Node,
        Message::Settings(SettingsMessage::EditBitcoindSettings),
    );

    let backend = settings_section(
        SectionKind::Backend,
        Message::Settings(SettingsMessage::EditRemoteBackendSettings),
    );

    let wallet = settings_section(
        SectionKind::Wallet,
        Message::Settings(SettingsMessage::EditWalletSettings),
    );

    let import_export = settings_section(
        SectionKind::ImportExport,
        Message::Settings(SettingsMessage::ImportExportSection),
    );

    let about = settings_section(
        SectionKind::About,
        Message::Settings(SettingsMessage::AboutSection),
    );

    let backend = if !is_remote_backend { node } else { backend };

    // Talia: the vault's lock, under General (decided 2026-12-01).
    let lock = crate::talia_lock::settings::section_row();

    #[rustfmt::skip]
    let entries = vec![
        general,
        lock,
        backend,
        wallet,
        import_export,
        about
    ];

    let content = component::panels::setting::section_list(entries);
    dashboard(&Menu::Settings, cache, None, content)
}
