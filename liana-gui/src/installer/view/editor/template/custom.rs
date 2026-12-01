use iced::{
    widget::{column, row, Space},
    Alignment,
};
use liana::miniscript::bitcoin::Network;

use liana_ui::{
    component::{
        button::{self, btn_add_recovery_option, btn_add_safety_net, btn_remove},
        key_slot::{KeySlot, Trailing},
        text::{new, p1_bold},
        timeline::{spending_timeline, Template},
        tooltip::{self, tooltip},
    },
    spacing::{HSpacing, VSpacing},
    theme,
    widget::*,
};

use crate::installer::{
    descriptor::{min_threshold, Key, Path},
    message::{self, Message, TaliaMessage},
    step::descriptor::editor::talia::KeysFlow,
    view::{
        editor::{
            descriptor_type, path,
            template::{
                caption_block, row_next, BOTTOM_PADDING, DESCRIPTION_BOTTOM_PADDING, FOOTER_SPACING,
            },
        },
        layout,
    },
};
use crate::t;

pub fn custom_template_description(
    progress: (usize, usize),
    network: Network,
) -> Element<'static, Message> {
    let title = new::b4_bold(t!("installer-build-your-own"));

    let intro = caption_block(t!("installer-custom-template-description-1"));

    let explanation = caption_block(t!("installer-custom-template-description-2"));

    let diagram = spending_timeline(Template::Custom);

    let content = column![
        title,
        intro,
        explanation,
        diagram,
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

#[allow(clippy::too_many_arguments)]
pub fn custom_template<'a>(
    progress: (usize, usize),
    network: Network,
    use_taproot: bool,
    editing_descriptor_type: bool,
    primary_path: &'a Path,
    recovery_paths: &mut dyn Iterator<Item = (usize, &'a Path)>,
    safety_net_path: Option<(usize, &'a Path)>,
    num_non_primary_paths: usize,
    valid: bool,
    processing: bool,
    ours: Ours<'a>,
) -> Element<'a, Message> {
    let prim_keys_fixed = primary_path.keys.len() < 2; // can only delete a primary key if there are 2 or more

    let descriptor_type = descriptor_type(use_taproot, editing_descriptor_type);

    let primary = path(
        theme::text::accent,
        Some(t!("installer-primary-spending-option")),
        primary_path.sequence,
        primary_path.warning,
        primary_path.threshold,
        ours.min_threshold(0, primary_path),
        primary_path
            .keys
            .iter()
            .enumerate()
            .map(|(i, primary_key)| {
                if ours.cosigner_slot(0) == Some(i) {
                    our_slot(
                        primary_key.as_ref(),
                        t!("installer-talia-cosigner"),
                        !prim_keys_fixed,
                    )
                } else {
                    own_slot(primary_key.as_ref(), use_taproot, !prim_keys_fixed)
                }
                .map(move |msg| message::DefinePath::Key(i, msg))
            })
            .collect(),
        false,
    )
    .map(|msg| Message::DefineDescriptor(message::DefineDescriptor::Path(0, msg)));

    let recovery_paths = recovery_paths.into_iter().enumerate().fold(
        column![].spacing(VSpacing::L),
        |col, (i, (p_idx, p))| {
            col.push(
                path(
                    theme::text::gold,
                    Some(t!("installer-recovery-option", number = i + 1)),
                    p.sequence,
                    p.warning,
                    p.threshold,
                    ours.min_threshold(p_idx + 1, p),
                    p.keys
                        .iter()
                        .enumerate()
                        .map(|(j, recovery_key)| {
                            // We cannot delete a key if doing so would remove all recovery paths,
                            // i.e. if there is only 1 recovery path and it contains only 1 key,
                            // and there is no safety net path.
                            let fixed = num_non_primary_paths < 2 && p.keys.len() < 2;
                            if ours.cosigner_slot(p_idx + 1) == Some(j) {
                                our_slot(
                                    recovery_key.as_ref(),
                                    t!("installer-talia-cosigner"),
                                    !fixed,
                                )
                            } else {
                                own_slot(recovery_key.as_ref(), use_taproot, !fixed)
                            }
                            .map(move |msg| message::DefinePath::Key(j, msg))
                        })
                        .collect(),
                    false,
                )
                .map(move |msg| {
                    Message::DefineDescriptor(message::DefineDescriptor::Path(
                        p_idx + 1, // add one to index to account for primary path.
                        msg,
                    ))
                }),
            )
        },
    );

    let add_recov_option = Some(Message::DefineDescriptor(
        message::DefineDescriptor::AddRecoveryPath,
    ));

    let safety_net =
        safety_net_path
            .is_none()
            .then_some(btn_add_safety_net(Some(Message::DefineDescriptor(
                message::DefineDescriptor::AddSafetyNetPath,
            ))));

    let btn_row = row![btn_add_recovery_option(add_recov_option), safety_net].spacing(HSpacing::M);

    let safety_net = safety_net_path.map(|(sn_index, sn_path)| {
        path(
            theme::text::primary,
            Some(t!("installer-safety-net")),
            sn_path.sequence,
            sn_path.warning,
            sn_path.threshold,
            1,
            sn_path
                .keys
                .iter()
                .enumerate()
                .map(|(i, sn_key)| {
                    // Cannot delete safety net key if doing so would remove the safety net path
                    // and there are no other recovery paths.
                    let fixed = num_non_primary_paths < 2 && sn_path.keys.len() < 2;
                    if ours.rescue {
                        our_slot(sn_key.as_ref(), t!("installer-talia-rescue-key"), !fixed)
                    } else {
                        own_slot(sn_key.as_ref(), use_taproot, !fixed)
                    }
                    .map(move |msg| message::DefinePath::Key(i, msg))
                })
                .collect(),
            // The Rescue Key is one key: nothing to add next to it.
            true,
        )
        .map(move |msg| {
            // Add 1 to index to account for primary path.
            Message::DefineDescriptor(message::DefineDescriptor::Path(sn_index + 1, msg))
        })
    });

    let last_btn_row = super::template_footer(valid, processing, false);

    let content = column![
        descriptor_type,
        primary,
        recovery_paths,
        btn_row,
        safety_net,
        our_keys(&ours),
        Space::with_height(FOOTER_SPACING),
        last_btn_row,
        Space::with_height(BOTTOM_PADDING),
    ]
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

/// One of the client's key slots, in the key row the templates and the
/// phone use (decided 2026-12-01). The row is the control: empty, it reads
/// "Add key" and opens the key window, as Set did; filled, it shows the key's
/// name and fingerprint and renames it, as Edit did. The cross beside it
/// removes the slot where the path allows it.
fn own_slot<'a>(
    key: Option<&'a Key>,
    use_taproot: bool,
    removable: bool,
) -> Element<'a, message::DefineKey> {
    let slot = match key {
        Some(key) => KeySlot::filled(&key.name)
            .trailing(Trailing::Fingerprint(fingerprint(key)))
            .info(
                use_taproot
                    .then(|| key.source.taproot_note())
                    .flatten()
                    .map(note),
            )
            .warning(use_taproot.then(|| key.source.taproot_warning()).flatten())
            .on_press_maybe(Some(message::DefineKey::EditAlias)),
        None => KeySlot::add(t!("installer-talia-add-key"))
            .on_press_maybe(Some(message::DefineKey::Edit)),
    };
    with_cross(slot.into(), removable)
}

/// A slot reserved for one of 21st Capital's keys, drawn as the templates
/// draw ours: its fixed name, then its fingerprint once fetched or "added at
/// creation" until then. Pressing it puts another key there instead (a
/// pasted one, say); the cross gives the slot back.
fn our_slot<'a>(
    key: Option<&'a Key>,
    title: String,
    removable: bool,
) -> Element<'a, message::DefineKey> {
    let slot = match key {
        Some(key) => KeySlot::filled(&key.name).trailing(Trailing::Fingerprint(fingerprint(key))),
        None => {
            KeySlot::filled(title).trailing(Trailing::Note(t!("installer-talia-added-at-creation")))
        }
    }
    .on_press_maybe(Some(message::DefineKey::Edit));
    with_cross(slot.into(), removable)
}

/// The row, and the cross that removes its slot beside it, as an heir's.
fn with_cross<'a>(
    slot: Element<'a, message::DefineKey>,
    removable: bool,
) -> Element<'a, message::DefineKey> {
    if !removable {
        return slot;
    }
    row![
        Container::new(slot).width(iced::Length::Fill),
        btn_remove(Some(message::DefineKey::Delete))
    ]
    .spacing(HSpacing::M)
    .align_y(Alignment::Center)
    .into()
}

/// A master fingerprint as the phone writes it.
fn fingerprint(key: &Key) -> String {
    key.fingerprint.to_string().to_uppercase()
}

/// An info dot after a key's name, its note on hover.
fn note<'a>(text: String) -> Element<'a, message::DefineKey> {
    tooltip::tooltip_with_style(text, theme::text::secondary).into()
}

/// Build your own: the slots reserved for 21st Capital's keys and where
/// "Get my 21st Capital keys" stands.
pub struct Ours<'a> {
    /// Each (path, slot) reserved for our co-signer, one key for all of them.
    pub cosigner: Vec<(usize, usize)>,
    /// The Rescue Key path's slot is reserved for ours.
    pub rescue: bool,
    /// Every reserved slot holds its key.
    pub filled: bool,
    pub flow: &'a KeysFlow,
    /// 21st Capital issues keys on the wallet's network.
    pub keys_available: bool,
}

impl Ours<'_> {
    /// Our co-signer's slot on the path at `index`, when reserved.
    fn cosigner_slot(&self, index: usize) -> Option<usize> {
        self.cosigner
            .iter()
            .find(|(path, _)| *path == index)
            .map(|(_, slot)| *slot)
    }

    /// The fewest signatures the path at `index` may ask for.
    fn min_threshold(&self, index: usize, path: &Path) -> usize {
        min_threshold(self.cosigner_slot(index).is_some(), path.keys.len())
    }
}

/// "21st Capital keys": shown once a slot is reserved for one of ours, with
/// the one button that fetches them all.
fn our_keys<'a>(ours: &Ours<'a>) -> Option<Element<'a, Message>> {
    if ours.cosigner.is_empty() && !ours.rescue {
        return None;
    }
    let talia = |msg| Message::DefineDescriptor(message::DefineDescriptor::Talia(msg));

    let mut col = column![row![
        p1_bold(t!("installer-talia-keys-title")),
        tooltip(t!("installer-talia-keys-caption"))
    ]
    .spacing(6)
    .align_y(Alignment::Center)]
    .spacing(10);

    if !ours.keys_available {
        col = col.push(
            new::caption(t!("installer-talia-keys-network-unsupported"))
                .style(theme::text::warning),
        );
    } else {
        match ours.flow {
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
            KeysFlow::Done if ours.filled => {
                col = col.push(
                    new::caption(t!("installer-talia-keys-done")).style(theme::text::success),
                );
            }
            flow => {
                if let KeysFlow::Failed(error) = flow {
                    col = col.push(new::caption(error.clone()).style(theme::text::error));
                }
                col = col.push(
                    button::primary(None, t!("installer-talia-get-keys"))
                        .on_press(talia(TaliaMessage::GetKeys)),
                );
            }
        }
    }
    Some(
        Container::new(col)
            .padding(10)
            .width(iced::Length::Fill)
            .style(theme::card::border)
            .into(),
    )
}
