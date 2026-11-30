use iced::{
    widget::{column, progress_bar},
    Length,
};
use liana_ui::{
    component::{dialog, text::new},
    spacing::VSpacing,
    theme,
    widget::Element,
};

use crate::export::ImportExportState;
use crate::{
    export::{Error, ImportExportMessage, ImportExportType},
    t,
};

/// Return the modal view for an export task
pub fn export_modal<'a, Message: From<ImportExportMessage> + Clone + 'static>(
    state: &ImportExportState,
    error: Option<&'a Error>,
    title: &str,
    import_export_type: &ImportExportType,
) -> Element<'a, Message> {
    // Talia: the iPhone app's dialog (decided 2026-11-30): no close cross,
    // the buttons stacked. While it runs the one button stops it; once it is
    // over the white button closes it.
    let running = match state {
        ImportExportState::Started | ImportExportState::Progress(_) => vec![dialog::neutral(
            t!("btn-cancel"),
            Some(ImportExportMessage::UserStop.into()),
        )],
        ImportExportState::Ended | ImportExportState::TimedOut | ImportExportState::Aborted => {
            vec![dialog::primary(
                t!("btn-ok"),
                Some(ImportExportMessage::Close.into()),
            )]
        }
        _ => Vec::new(),
    };

    let msg = if let Some(error) = error {
        // Talia: in plain words (decided 2026-11-30); the error's own are
        // logged where it arrives.
        error.message()
    } else {
        match state {
            ImportExportState::Init => "".to_string(),
            ImportExportState::ChoosePath => {
                t!("export-select-path")
            }
            ImportExportState::Path(_) => "".into(),
            ImportExportState::Started => t!("export-starting"),
            ImportExportState::Progress(p) => t!("export-progress", progress = p.round()),
            ImportExportState::TimedOut => t!("export-timeout"),
            ImportExportState::Aborted => t!("export-canceled"),
            ImportExportState::Ended => import_export_type.end_message(),
            ImportExportState::Closed => "".into(),
        }
    };
    let conflict_buttons = || {
        vec![
            dialog::neutral(
                t!("btn-overwrite"),
                Some(ImportExportMessage::Overwrite.into()),
            ),
            dialog::neutral(t!("btn-ignore"), Some(ImportExportMessage::Ignore.into())),
        ]
    };
    let (msg, actions) = match import_export_type {
        ImportExportType::ImportBackup {
            overwrite_labels,
            overwrite_aliases,
            ..
        } => match (overwrite_labels, overwrite_aliases) {
            (Some(_), _) => (t!("export-labels-conflict"), conflict_buttons()),
            (_, Some(_)) => (t!("export-aliases-conflict"), conflict_buttons()),
            _ => (msg, running),
        },
        _ => (msg, running),
    };

    let mut p = match state {
        ImportExportState::Init => 0.0,
        ImportExportState::ChoosePath | ImportExportState::Path(_) | ImportExportState::Started => {
            5.0
        }
        ImportExportState::Progress(p) => *p,
        ImportExportState::TimedOut
        | ImportExportState::Aborted
        | ImportExportState::Ended
        | ImportExportState::Closed => 100.0,
    };
    // keep progress bar visible
    if p == 0.0 {
        p += 2.5;
    }
    let mut progress = progress_bar(0.0..=100.0, p);
    let mut msg = new::caption(msg).style(theme::text::secondary);
    if error.is_some() {
        progress = progress.style(theme::progress_bar::error);
        msg = msg.style(theme::text::warning)
    }
    let content = column![progress, msg]
        .spacing(VSpacing::S)
        .width(Length::Fill);

    dialog::dialog_with_body(title, Some(content.into()), actions)
}
