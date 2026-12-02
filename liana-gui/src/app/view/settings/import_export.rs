use iced::{
    alignment::Vertical,
    widget::{row, rule},
};

use liana_ui::{
    component::{
        checkbox::derivation_paths_checkbox,
        panels::setting::{
            export_section, export_section_with_footer, header, ImportExportKind, SectionKind,
        },
        text::new,
    },
    spacing::HSpacing,
    theme,
    widget::Element,
};

use crate::{
    app::{
        cache::Cache,
        error::Error,
        menu::Menu,
        view::{
            dashboard,
            message::{Message, SettingsMessage},
            settings::{talia_backup_qr, SETTING_MSG},
        },
    },
    t,
};

pub fn import_export<'a>(
    cache: &'a Cache,
    warning: Option<&'a Error>,
    encrypted_backup_privacy_mode: bool,
) -> Element<'a, Message> {
    let header = header(
        Some(SETTING_MSG),
        Some(SectionKind::ImportExport.title()),
        Some(SettingsMessage::ImportExportSection.into()),
    );

    let description =
        new::caption(t!("settings-import-export-description")).style(theme::text::secondary);

    let paths = derivation_paths_checkbox(encrypted_backup_privacy_mode, |privacy_mode| {
        SettingsMessage::EncryptedBackupPrivacyMode(privacy_mode).into()
    });
    let export_encrypted_descriptor = export_section_with_footer(
        ImportExportKind::ExportEncryptedDescriptor,
        Message::Settings(SettingsMessage::ExportEncryptedDescriptor),
        paths,
    );

    let export_descriptor = export_section(
        ImportExportKind::ExportDescriptor,
        Message::Settings(SettingsMessage::ExportPlaintextDescriptor),
    );

    // Talia: the phone's two exports (decided 2026-12-01): the account
    // statement, and the vault descriptor as plain text. Liana's BIP 329
    // labels and transactions table are gone: the vault backup and its QR
    // code carry the labels, the statement the transactions.
    let account_statement =
        export_section(ImportExportKind::AccountStatement, Message::OpenStatement);

    let export_wallet = export_section(
        ImportExportKind::ExportWallet,
        Message::Settings(SettingsMessage::ExportWallet),
    );

    let import_wallet = export_section(
        ImportExportKind::ImportWallet,
        Message::Settings(SettingsMessage::ImportWallet),
    );

    let separator = row![
        new::b4_medium(t!("settings-other-formats")).style(theme::text::secondary),
        rule::horizontal(1)
    ]
    .spacing(HSpacing::L)
    .align_y(Vertical::Center);

    let content = liana_ui::component::panels::setting::page(
        header,
        vec![
            description.into(),
            export_encrypted_descriptor,
            export_wallet,
            talia_backup_qr::entry(),
            import_wallet,
            separator.into(),
            account_statement,
            export_descriptor,
        ],
    );

    dashboard(&Menu::Settings, cache, warning, content)
}
