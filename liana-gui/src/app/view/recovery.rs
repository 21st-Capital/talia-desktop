use std::collections::{HashMap, HashSet};

use iced::{
    widget::{column, row, Space},
    Length,
};

use liana::miniscript::bitcoin::{
    bip32::{DerivationPath, Fingerprint},
    Amount,
};

use liana_ui::{
    component::{
        button::{self, BtnWidth},
        panels::recovery,
        text::new,
    },
    spacing::VSpacing,
    theme,
    widget::*,
};

use crate::{
    app::{
        cache::Cache,
        menu::Menu,
        talia_rescue::{self, recovery_notice_text, RecoveryNotice},
        view::{
            dashboard,
            message::{CreateSpendMessage, Message},
        },
        Error,
    },
    t,
};

pub fn recovery<'a>(
    cache: &'a Cache,
    recovery_paths: Vec<Element<'a, Message>>,
    selected_path: Option<usize>,
    warning: Option<&'a Error>,
    notice: RecoveryNotice,
    fetching: bool,
) -> Element<'a, Message> {
    let no_recovery_paths = recovery_paths.is_empty();
    let title = new::d2(Menu::Recovery.title());
    // Talia: the 21st Capital Rescue Key's layer is the only one here
    // (decided 2026-11-29).
    // Talia: no invitation to a rescue the vault cannot have, and when the
    // Rescue Key is not open yet, when it opens (decided 2026-12-01).
    let info = (notice != RecoveryNotice::NoRescueKey)
        .then(|| new::caption(t!("recovery-talia-info")).style(theme::text::secondary));
    let header = column![title, info].spacing(VSpacing::S);

    let when = (notice == RecoveryNotice::NotYet)
        .then(|| new::caption(t!("recovery-talia-rescue-when")).style(theme::text::secondary));
    let paths_title = column![
        new::h3_semi(recovery_notice_text(notice)).width(Length::Fill),
        when
    ]
    .spacing(VSpacing::XS);
    let paths_spacer = (!no_recovery_paths).then_some(Space::with_height(VSpacing::M));
    let paths = Column::with_children(recovery_paths).spacing(VSpacing::M);
    let paths = column![paths_title, paths_spacer, paths];
    let next = (!no_recovery_paths).then_some(row![
        Space::fill_width(),
        button::btn_next(selected_path.map(|_| Message::Next))
    ]);
    // Talia: 21st Capital could not be reached: its keys are asked for
    // again here, not by leaving the page (decided 2026-12-01).
    let try_again = (notice == RecoveryNotice::Unknown).then(|| {
        button::btn_primary(
            None,
            t!("btn-try-again"),
            BtnWidth::L,
            (!fetching).then_some(Message::TaliaRescue(talia_rescue::Action::TryAgain)),
        )
    });

    let content = column![
        header,
        Space::with_height(VSpacing::XL),
        paths,
        Space::with_height(VSpacing::L),
        next,
        try_again
    ];

    dashboard(&Menu::Recovery, cache, warning, content)
}

pub fn recovery_path_entry<'a>(
    index: usize,
    threshold: usize,
    origins: &'a [(Fingerprint, HashSet<DerivationPath>)],
    total_amount: Amount,
    number_of_coins: usize,
    key_aliases: &'a HashMap<Fingerprint, String>,
    selected: bool,
) -> Element<'a, Message> {
    recovery::path_entry(
        threshold,
        origins,
        total_amount,
        number_of_coins,
        key_aliases,
        selected,
        Message::CreateSpend(CreateSpendMessage::SelectPath(index)),
    )
}
