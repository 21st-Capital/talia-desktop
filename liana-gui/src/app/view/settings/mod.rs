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

    let server = settings_section(
        SectionKind::Server,
        Message::Settings(SettingsMessage::EditBitcoindSettings),
    );

    // Talia: every vault has its server here. Only one on Liana Connect can be
    // shared through it (decided 2026-12-26).
    let share = is_remote_backend.then(|| {
        settings_section(
            SectionKind::ShareVault,
            Message::Settings(SettingsMessage::EditRemoteBackendSettings),
        )
    });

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

    // Talia: the vault's lock, under General (decided 2026-12-01).
    let lock = crate::talia_lock::settings::section_row();

    #[rustfmt::skip]
    let entries = vec![
        Some(general),
        Some(lock),
        Some(server),
        share,
        Some(wallet),
        Some(import_export),
        Some(about),
    ];
    let entries = entries.into_iter().flatten().collect();

    let content = component::panels::setting::section_list(entries);
    dashboard(&Menu::Settings, cache, None, content)
}
