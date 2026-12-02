//! The iPhone app's vault shapes: their introductions and their key editor.

use std::fmt;

use iced::{
    widget::{column, row, tooltip::Position, Space},
    Alignment, Length, Padding,
};
use liana::miniscript::bitcoin::Network;

use liana_ui::{
    component::{
        button::{self, btn_remove},
        key_slot::{self, KeySlot, Trailing},
        pick_list::pick_list,
        text::new,
        timeline::{spending_timeline, Template},
        tooltip::{help_text, tooltip_custom},
    },
    icon,
    spacing::{HSpacing, VSpacing},
    theme,
    widget::*,
};

use crate::installer::{
    descriptor::{Key, Path},
    message::{self, Message, TaliaMessage},
    step::descriptor::editor::talia::{
        BackupKind, KeysFlow, TaliaShape, TaliaTemplate, BACKUP_MONTHS, MAX_HEIRS, RESCUE_MONTHS,
    },
    view::{
        editor::{
            descriptor_type,
            template::{
                build_error, caption_block, key_legend, row_next, BOTTOM_PADDING,
                DESCRIPTION_BOTTOM_PADDING, FOOTER_SPACING, KEY_LEGEND_SPACING,
            },
        },
        layout,
    },
};
use crate::t;

fn title(template: TaliaTemplate) -> String {
    match template {
        TaliaTemplate::TwoOfThree => t!("installer-talia-multi-2-3"),
        TaliaTemplate::TwoOfTwo => t!("installer-talia-multi-2-2"),
        TaliaTemplate::SingleWithRescue => t!("installer-talia-single"),
    }
}

fn timeline(template: TaliaTemplate) -> Template {
    match template {
        TaliaTemplate::TwoOfThree => Template::TwoOfThree,
        TaliaTemplate::TwoOfTwo => Template::TwoOfTwo,
        TaliaTemplate::SingleWithRescue => Template::SingleWithRescue,
    }
}

pub fn talia_template_description(
    template: TaliaTemplate,
    progress: (usize, usize),
    network: Network,
) -> Element<'static, Message> {
    let intro = caption_block(match template {
        TaliaTemplate::TwoOfThree => t!("installer-talia-multi-2-3-description"),
        TaliaTemplate::TwoOfTwo => t!("installer-talia-multi-2-2-description"),
        TaliaTemplate::SingleWithRescue => t!("installer-talia-single-description"),
    });

    let keys = row![
        key_legend(theme::text::success, t!("installer-talia-legend-your-keys")),
        key_legend(theme::text::primary, t!("installer-talia-legend-heir-keys")),
        key_legend(theme::text::warning, t!("installer-talia-legend-21c-keys")),
    ]
    .spacing(KEY_LEGEND_SPACING);

    let explanation = caption_block(match template {
        TaliaTemplate::TwoOfThree => t!("installer-talia-explain-multi"),
        TaliaTemplate::TwoOfTwo => t!("installer-talia-explain-2-2"),
        TaliaTemplate::SingleWithRescue => t!("installer-talia-explain-single"),
    });

    let content = column![
        new::b4_bold(title(template)),
        intro,
        keys,
        explanation,
        spending_timeline(timeline(template)),
        row_next(),
        Space::with_height(DESCRIPTION_BOTTOM_PADDING),
    ]
    .align_x(Alignment::Start)
    .spacing(VSpacing::L);

    layout(
        progress,
        network,
        None,
        t!("installer-introduction"),
        content,
        Some(Message::Previous),
    )
}

/// What the key editor of a shape draws from.
pub struct TaliaEditor<'a> {
    pub shape: &'a TaliaShape,
    pub paths: &'a [Path],
    pub flow: &'a KeysFlow,
    /// The website was asked for this shape's keys: it no longer changes.
    pub locked: bool,
    /// 21st Capital issues keys on the wallet's network.
    pub keys_available: bool,
    /// Taproot or SegWit v0, the client's choice as in Liana's own templates.
    pub use_taproot: bool,
    pub editing_descriptor_type: bool,
    pub valid: bool,
    pub processing: bool,
    /// Why the vault could not be built, when it could not.
    pub error: Option<&'a String>,
}

fn talia(msg: TaliaMessage) -> Message {
    Message::DefineDescriptor(message::DefineDescriptor::Talia(msg))
}

/// A month count in the heir's wait picker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Months(u8);

/// A month count as the wait pickers write it.
pub fn months_label(months: u8) -> String {
    Months(months).to_string()
}

impl fmt::Display for Months {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let months = t!("duration-months", count = self.0);
        // Talia: a wait cut to the longest a lock can be (15 months is
        // 65535 blocks, about 14.9 months) says so (decided 2026-12-01).
        if crate::installer::step::descriptor::editor::talia::months_exact(self.0) {
            write!(f, "{months}")
        } else {
            write!(f, "{}", t!("policy-block-duration", duration = months))
        }
    }
}

// Talia: the key editor is the phone's vault overview card on its key step
// (decided 2026-12-01: "The key space has still a different design on mobile
// compared to the desktop. Can we please match it?"). One card, a quiet label
// over each group of rows, one row per key: an empty slot is a dashed green
// row reading "Add key", a key the vault holds is a glass row with its name
// and fingerprint, and the extra primary key is a choice between two rows
// with a radio mark each. The heirs, the backup way in and the Rescue Key
// are drawn the same way, so the card reads as one design.

/// An info dot, its words on hover.
fn info<'a>(help: String) -> Element<'a, Message> {
    tooltip_custom(
        help_text(help),
        icon::tooltip_icon().style(theme::text::muted),
        Position::Right,
    )
    .into()
}

/// A master fingerprint as the phone writes it.
fn fingerprint(key: &Key) -> String {
    key.fingerprint.to_string().to_uppercase()
}

/// One of the client's or an heir's key slots, edited as Liana edits keys:
/// empty, it reads "Add key" and opens the key window, as Set did; filled, it
/// shows the key's name and fingerprint and renames it, as Edit did.
fn key_slot<'a>(
    key: Option<&'a Key>,
    path: usize,
    index: usize,
    use_taproot: bool,
) -> KeySlot<'a, Message> {
    let msg = move |m| {
        Message::DefineDescriptor(message::DefineDescriptor::Path(
            path,
            message::DefinePath::Key(index, m),
        ))
    };
    match key {
        Some(key) => KeySlot::filled(&key.name)
            .trailing(Trailing::Fingerprint(fingerprint(key)))
            .info(
                use_taproot
                    .then(|| key.source.taproot_note())
                    .flatten()
                    .map(info),
            )
            .warning(use_taproot.then(|| key.source.taproot_warning()).flatten())
            .on_press_maybe(Some(msg(message::DefineKey::EditAlias))),
        None => KeySlot::add(t!("installer-talia-add-key"))
            .on_press_maybe(Some(msg(message::DefineKey::Edit))),
    }
}

/// One of 21st Capital's slots: filled by "Get my 21st Capital keys", never
/// by hand, so there is nothing on it to press.
fn our_slot<'a>(key: Option<&'a Key>) -> KeySlot<'a, Message> {
    match key {
        Some(key) => KeySlot::filled(&key.name).trailing(Trailing::Fingerprint(fingerprint(key))),
        None => KeySlot::filled(t!("installer-talia-holder-21c"))
            .trailing(Trailing::Note(t!("installer-talia-added-at-creation"))),
    }
}

/// A question's label, a little apart from the rows above it.
fn question<'a>(text: String) -> Element<'a, Message> {
    Container::new(key_slot::label(text, None))
        .padding(Padding::ZERO.top(QUESTION_GAP))
        .into()
}

/// The room a question keeps from the rows above it (the phone's `sm`).
const QUESTION_GAP: f32 = 8.0;

/// One part of the card: its rows, at the card's rhythm.
fn group<'a>() -> Column<'a, Message> {
    column![].spacing(key_slot::CARD_SPACING)
}

fn primary_path<'a>(e: &TaliaEditor<'a>) -> Column<'a, Message> {
    let template = e.shape.template;
    let primary = &e.paths[0];
    let own = template.own_keys();
    let total = primary.keys.len();
    let title = if total == 1 {
        t!("installer-talia-overview-primary-key")
    } else {
        t!(
            "installer-talia-overview-primary-keys",
            threshold = primary.threshold,
            total = total
        )
    };
    let mut col = group().push(key_slot::label(
        title,
        Some(info(t!("installer-able-to-move-any-time"))),
    ));
    for (j, key) in primary.keys.iter().enumerate().take(own) {
        col = col.push(key_slot(key.as_ref(), 0, j, e.use_taproot));
    }

    // The extra primary key, the client's slots first and it last: a choice
    // between 21st Capital and the client's own key, shown as two rows.
    if template.has_cosigner_slot() {
        let j = own;
        let extra = primary.keys.get(j).and_then(Option::as_ref);
        let ours = e.shape.cosigner_21c;
        col = col.push(question(if own == 2 {
            t!("installer-talia-who-holds-third")
        } else {
            t!("installer-talia-who-holds-second")
        }));
        let ours_row = if ours {
            our_slot(extra)
        } else {
            KeySlot::inactive(t!("installer-talia-holder-21c"))
                .on_press_maybe(Some(talia(TaliaMessage::CosignerOurs(true))))
        };
        let own_row = if ours {
            KeySlot::inactive(t!("installer-talia-holder-own"))
                .on_press_maybe(Some(talia(TaliaMessage::CosignerOurs(false))))
        } else {
            key_slot(extra, 0, j, e.use_taproot)
        };
        col = if e.locked {
            // The website was asked for this shape: the answer stands alone.
            col.push(if ours { ours_row } else { own_row })
        } else {
            col.push(ours_row.radio(ours)).push(own_row.radio(!ours))
        };
    }
    col
}

/// The 2 of 2's "What happens if you lose one of your two keys?": the
/// website configurator's backup way in, its rules, and as few words as
/// possible: the explanations sit behind the info dots, and the backup's keys
/// are drawn as an heir's, each key picked by the client (decided
/// 2026-11-15).
fn backup<'a>(e: &TaliaEditor<'a>) -> Option<Column<'a, Message>> {
    let shape = e.shape;
    if !shape.asks_backup() || (e.locked && !shape.backup_path) {
        return None;
    }
    let mut col = group().push(key_slot::label(
        t!("installer-talia-backup"),
        Some(info(t!("installer-talia-backup-help"))),
    ));
    if !e.locked {
        col = col
            .push(key_slot::choice(
                t!("installer-talia-backup-yes"),
                None,
                shape.backup_answer == Some(true),
                Some(talia(TaliaMessage::Backup(true))),
            ))
            .push(key_slot::choice(
                t!("installer-talia-backup-no"),
                None,
                shape.backup_answer == Some(false),
                Some(talia(TaliaMessage::Backup(false))),
            ));
    }
    if shape.backup_answer != Some(true) {
        return Some(col);
    }

    // Which kind.
    let kind = shape.backup.kind;
    if !e.locked {
        let mut kinds = group();
        for (k, title, help) in [
            (
                BackupKind::TwoOfThree,
                t!("installer-talia-backup-expand"),
                t!("installer-talia-backup-expand-help"),
            ),
            (
                BackupKind::OneKey,
                t!("installer-talia-backup-single"),
                t!("installer-talia-backup-single-help"),
            ),
        ] {
            kinds = kinds.push(key_slot::choice(
                title,
                Some(info(help)),
                kind == Some(k),
                Some(talia(TaliaMessage::BackupKind(k))),
            ));
        }
        // Apart from the answer above, as a second question would be.
        col = col.push(question_row(kinds));
    }
    if kind.is_none() {
        return Some(col);
    }

    // Who holds the 2 of 3's third key, where the client may choose: the
    // everyday path's own question and answers.
    if !e.locked && !shape.backup_holder_forced() {
        let holder = shape.backup_holder_21c();
        col = col
            .push(question(t!("installer-talia-who-holds-third")))
            .push(key_slot::choice(
                t!("installer-talia-holder-21c"),
                None,
                holder == Some(true),
                Some(talia(TaliaMessage::BackupHolderOurs(true))),
            ))
            .push(key_slot::choice(
                t!("installer-talia-holder-own"),
                None,
                holder == Some(false),
                Some(talia(TaliaMessage::BackupHolderOurs(false))),
            ));
    }
    if !shape.backup_path || shape.backup_holder_21c().is_none() {
        return Some(col);
    }

    // The backup way in itself: its wait and its keys, as an heir's.
    let months = shape.backup.months;
    let floor = *shape.heir_months_range().start();
    let picker: Element<'a, Message> = if e.locked {
        new::caption(months_label(months)).into()
    } else {
        pick_list(
            BACKUP_MONTHS.map(Months).collect::<Vec<_>>(),
            Some(Months(months)),
            |m: Months| talia(TaliaMessage::BackupMonths(m.0)),
        )
        .into()
    };
    let head = row![
        key_slot::label(t!("installer-talia-backup-path"), None),
        Space::fill_width(),
        new::caption(t!("installer-talia-heir-wait")).style(theme::text::muted),
        picker,
        info(t!(
            "installer-talia-backup-order",
            months = months,
            floor = floor,
            rescue = RESCUE_MONTHS
        )),
    ]
    .spacing(HSpacing::M)
    .align_y(Alignment::Center);
    let path = &e.paths[1];
    let ours = shape.backup_21c_slot().map(|(_, j)| j);
    col = col.push(question_row(head)).push_maybe(warning(path));
    for (j, key) in path.keys.iter().enumerate() {
        col = col.push(if Some(j) == ours {
            our_slot(key.as_ref())
        } else {
            key_slot(key.as_ref(), 1, j, e.use_taproot)
        });
    }
    Some(col)
}

/// A lane's head row, a little apart from the rows above it.
fn question_row<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    Container::new(content)
        .padding(Padding::ZERO.top(QUESTION_GAP))
        .into()
}

/// A path's warning, in red under its head.
fn warning<'a>(path: &Path) -> Option<Element<'a, Message>> {
    path.warning.map(|w| {
        new::small_caption(w.message())
            .style(theme::text::error)
            .into()
    })
}

fn heirs<'a>(e: &TaliaEditor<'a>) -> Option<Column<'a, Message>> {
    let count = e.shape.heirs(e.paths);
    // A vault that can no longer change and has no heir: nothing to show.
    if e.locked && count == 0 {
        return None;
    }
    let months = e.shape.heir_months();
    let mut col = group().push(key_slot::label(
        t!("installer-talia-heirs"),
        Some(info(t!("installer-talia-heirs-caption"))),
    ));

    for i in 0..count {
        let path_index = e.shape.heir_path(i);
        let path = &e.paths[path_index];
        let wait = months.get(i).copied();
        let picker: Element<'a, Message> = if e.locked {
            new::caption(wait.map(months_label).unwrap_or_default()).into()
        } else {
            pick_list(
                e.shape.heir_months_range().map(Months).collect::<Vec<_>>(),
                wait.map(Months),
                move |m: Months| talia(TaliaMessage::HeirMonths(i, m.0)),
            )
            .into()
        };
        let remove = (!e.locked).then(|| btn_remove(Some(talia(TaliaMessage::RemoveHeir(i)))));
        let head = row![
            key_slot::label(t!("installer-talia-heir-number", number = i + 1), None),
            Space::fill_width(),
            new::caption(t!("installer-talia-heir-wait")).style(theme::text::muted),
            picker,
        ]
        .push_maybe(remove)
        .spacing(HSpacing::M)
        .align_y(Alignment::Center);
        col = col.push(head).push_maybe(warning(path)).push(key_slot(
            path.keys.first().and_then(Option::as_ref),
            path_index,
            0,
            e.use_taproot,
        ));
    }

    if !e.locked && count < MAX_HEIRS {
        col = col.push(
            button::secondary(Some(icon::plus_icon()), t!("installer-talia-add-heir"))
                .on_press(talia(TaliaMessage::AddHeir)),
        );
    }
    Some(col)
}

fn rescue<'a>(e: &TaliaEditor<'a>) -> Column<'a, Message> {
    let template = e.shape.template;
    let heirs = e.shape.heirs(e.paths);
    let required = template != TaliaTemplate::SingleWithRescue && e.shape.rescue_required(heirs);

    // Everything there is to say about the Rescue Key, behind the info dot.
    let mut help = Vec::new();
    if required {
        help.push(format!("{}.", t!("installer-talia-rescue-required")));
        help.push(match template {
            TaliaTemplate::TwoOfTwo => t!("installer-talia-rescue-required-2-2"),
            _ => t!("installer-talia-rescue-required-2-3"),
        });
    }
    help.push(match template {
        TaliaTemplate::SingleWithRescue => t!("installer-talia-rescue-single"),
        _ => t!("installer-talia-rescue-caption"),
    });
    help.push(t!("installer-talia-rescue-opens", months = RESCUE_MONTHS));
    let mut col = group().push(key_slot::label(
        t!("installer-talia-overview-rescue"),
        Some(info(help.join(" "))),
    ));

    // Nothing to answer where it is required: the info dot says why.
    if template != TaliaTemplate::SingleWithRescue && !required && !e.locked {
        col = col
            .push(key_slot::choice(
                t!("installer-talia-rescue-yes"),
                None,
                e.shape.rescue_answer == Some(true),
                Some(talia(TaliaMessage::Rescue(true))),
            ))
            .push(key_slot::choice(
                t!("installer-talia-rescue-no"),
                None,
                e.shape.rescue_answer == Some(false),
                Some(talia(TaliaMessage::Rescue(false))),
            ));
    }

    if let Some(i) = e.shape.rescue_path_index(e.paths) {
        let path = &e.paths[i];
        col = col
            .push(our_slot(path.keys.first().and_then(Option::as_ref)))
            .push_maybe(warning(path));
    }
    col
}

/// The vault overview: the primary keys, the backup way in, the heirs and
/// the Rescue Key, one card.
fn overview<'a>(e: &TaliaEditor<'a>) -> Element<'a, Message> {
    let parts: Vec<Column<'a, Message>> =
        vec![Some(primary_path(e)), backup(e), heirs(e), Some(rescue(e))]
            .into_iter()
            .flatten()
            .collect();
    let mut col = column![key_slot::label(
        t!("installer-talia-overview"),
        Some(info(t!("installer-talia-overview-help"))),
    )]
    .spacing(key_slot::CARD_SPACING);
    for (n, part) in parts.into_iter().enumerate() {
        if n > 0 {
            col = col.push(separator());
        }
        col = col.push(part);
    }
    key_slot::card(col).into()
}

/// The hairline between two parts of the card.
fn separator<'a>() -> Element<'a, Message> {
    Container::new(Space::new())
        .width(Length::Fill)
        .height(Length::Fixed(1.0))
        .style(theme::card::hairline)
        .into()
}

fn our_keys<'a>(e: &TaliaEditor<'a>) -> Element<'a, Message> {
    let mut col = group().push(key_slot::label(
        t!("installer-talia-keys-title"),
        Some(info(t!("installer-talia-keys-caption"))),
    ));

    let get = |enabled: bool| {
        button::primary(None, t!("installer-talia-get-keys"))
            .on_press_maybe(enabled.then(|| talia(TaliaMessage::GetKeys)))
    };

    if !e.keys_available {
        col = col.push(
            new::caption(t!("installer-talia-keys-network-unsupported"))
                .style(theme::text::warning),
        );
        return key_slot::card(col).into();
    }

    match e.flow {
        KeysFlow::Waiting { .. } => {
            col = col
                .push(new::caption(t!("installer-talia-keys-waiting")))
                .push(
                    row![
                        button::secondary(None, t!("installer-talia-keys-open-again"))
                            .on_press(talia(TaliaMessage::OpenKeysPage)),
                        button::tertiary(None, t!("btn-cancel"))
                            .on_press(talia(TaliaMessage::CancelKeys)),
                    ]
                    .spacing(HSpacing::M),
                );
        }
        KeysFlow::Done if e.locked => {
            col = col.push(
                row![
                    new::caption(t!("installer-talia-keys-done"))
                        .style(theme::text::success)
                        .width(Length::Fill),
                    button::tertiary(None, t!("installer-talia-keys-change-shape"))
                        .on_press(talia(TaliaMessage::ChangeShape)),
                ]
                .spacing(HSpacing::M)
                .align_y(Alignment::Center),
            );
        }
        flow => {
            if let KeysFlow::Failed(error) = flow {
                col = col.push(new::caption(error.clone()).style(theme::text::error));
            }
            let complete = e.shape.complete(e.shape.heirs(e.paths));
            if !complete {
                col = col.push(
                    new::caption(if e.shape.backup_complete() {
                        t!("installer-talia-keys-answer-rescue-first")
                    } else {
                        t!("installer-talia-keys-answer-first")
                    })
                    .style(theme::text::secondary),
                );
            }
            col = col.push(get(complete));
        }
    }
    key_slot::card(col).into()
}

pub fn talia_template<'a>(
    progress: (usize, usize),
    network: Network,
    e: TaliaEditor<'a>,
) -> Element<'a, Message> {
    let ours = e.shape.uses_21c(e.paths).then(|| our_keys(&e));
    let footer = super::template_footer(e.valid, e.processing, false);

    // The address type is a property of the vault, not of a key, so it stays
    // outside the card, above it, as the phone keeps its network chooser
    // outside its card.
    let content = column![
        descriptor_type(e.use_taproot, e.editing_descriptor_type),
        overview(&e)
    ]
    .push_maybe(ours)
    .push_maybe(build_error(e.error))
    .push(Space::with_height(FOOTER_SPACING))
    .push(footer)
    .push(Space::with_height(BOTTOM_PADDING))
    .align_x(Alignment::Start)
    .spacing(VSpacing::L);

    layout(
        progress,
        network,
        None,
        t!("btn-set-keys"),
        content,
        Some(Message::Previous),
    )
}
