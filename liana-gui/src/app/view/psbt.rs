use std::collections::{HashMap, HashSet};

use iced::{
    widget::{column, row},
    Alignment,
};

use liana::{
    descriptors::LianaPolicy,
    miniscript::bitcoin::{bip32::Fingerprint, Txid},
};

use liana_ui::{
    component::{button, dialog, facts, form, keys, notice, notification, text::new},
    spacing::{HSpacing, VSpacing},
    theme,
    widget::{Column, Element},
};

use crate::{
    app::{
        cache::Cache,
        error::Error,
        menu::Menu,
        view::{
            dashboard,
            message::*,
            signers::{self, Devices, Requests, Signers},
            transaction::{tx_view, TxDetail},
            warning::warn,
            FiatAmountConverter,
        },
    },
    daemon::model::SpendTx,
    hw::HardwareWallet,
    t,
};

#[allow(clippy::too_many_arguments)]
pub fn psbt_view<'a>(
    cache: &'a Cache,
    tx: &'a SpendTx,
    saved: bool,
    desc_info: &'a LianaPolicy,
    key_aliases: &'a HashMap<Fingerprint, String>,
    kept: super::signers::KeptDevices<'a>,
    labels_editing: &'a HashMap<String, form::Value<String>>,
    currently_signing: bool,
    warning: Option<&'a Error>,
    fiat_converter: Option<FiatAmountConverter>,
    talia_cosign: bool,
    talia_layers: Option<crate::app::talia_layers::Card>,
    talia_rescue: bool,
) -> Element<'a, Message> {
    let detail = TxDetail::Psbt {
        tx,
        desc_info,
        key_aliases,
        saved,
        currently_signing,
        previous: false,
        warnings: Vec::new(),
        talia_cosign,
        talia_layers,
        talia_rescue,
        autosave: None,
        kept,
    };
    let content = tx_view(cache, detail, labels_editing, fiat_converter, None);
    dashboard(&Menu::PSBTs, cache, warning, content)
}

/// Return the modal view to broadcast a transaction.
///
/// `conflicting_txids` contains the IDs of any directly conflicting transactions
/// of the transaction to be broadcast.
///
/// Talia: the iPhone app's dialog (decided 2026-11-30). The title is the
/// question and Send the white button; a payment this one would undo is
/// named in a gold notice above the buttons.
pub fn broadcast_action<'a>(
    conflicting_txids: &HashSet<Txid>,
    warning: Option<&Error>,
    saved: bool,
    high_fee: Option<liana::miniscript::bitcoin::Amount>,
) -> Element<'a, Message> {
    if saved {
        return dialog::dialog(
            t!("psbt-transaction-broadcast"),
            None::<String>,
            vec![dialog::primary(
                t!("btn-ok"),
                Some(Message::Spend(SpendTxMessage::Cancel)),
            )],
        );
    }

    // Talia: the payment it undoes is named in the gold notice, with the
    // transactions dropped under it; why they are dropped sits behind the
    // info dot (decided 2026-12-01).
    let (invalidates, why) = if conflicting_txids.len() > 1 {
        (
            t!("psbt-broadcast-invalidates-some"),
            t!("psbt-broadcast-conflicts-some"),
        )
    } else {
        (
            t!("psbt-broadcast-invalidates-one"),
            t!("psbt-broadcast-conflicts-one"),
        )
    };
    let why = (!conflicting_txids.is_empty()).then_some(why);
    let conflicts = (!conflicting_txids.is_empty()).then(|| {
        let txids =
            conflicting_txids
                .iter()
                .fold(Column::new().spacing(VSpacing::XS), |col, txid| {
                    let copy = button::btn_copy(Some(Message::Clipboard(txid.to_string())));
                    col.push(
                        row![
                            new::mono_small(facts::short_txid(&txid.to_string()))
                                .style(theme::text::secondary),
                            copy
                        ]
                        .spacing(HSpacing::S)
                        .align_y(Alignment::Center),
                    )
                });
        column![
            notice::banner(notice::warning(), invalidates, None, None),
            txids
        ]
        .spacing(VSpacing::S)
    });
    let warning = warning.map(|w| warn(Some(w)));
    // Talia: a network fee out of all proportion, named before Send
    // (decided 2026-12-01).
    let high_fee = high_fee.map(|fee| {
        notice::banner(
            notice::warning(),
            t!(
                "psbt-broadcast-fee-high",
                fee = liana_ui::component::amount::sats_plain(&fee)
            ),
            None,
            None,
        )
    });
    let body = (conflicts.is_some() || warning.is_some() || high_fee.is_some()).then(|| {
        column![warning, high_fee, conflicts]
            .spacing(VSpacing::S)
            .into()
    });

    let buttons = vec![
        dialog::primary(
            t!("btn-broadcast"),
            Some(Message::Spend(SpendTxMessage::Confirm)),
        ),
        dialog::neutral(
            t!("btn-cancel"),
            Some(Message::Spend(SpendTxMessage::Cancel)),
        ),
    ];
    match why {
        Some(why) => dialog::dialog_with_info(t!("psbt-broadcast-transaction"), why, body, buttons),
        None => dialog::dialog_with_body(t!("psbt-broadcast-transaction"), body, buttons),
    }
}

/// Talia: the iPhone app's dialog (decided 2026-11-30). The title is the
/// question, so there is no "Are you sure?" under it; Delete is the one red
/// button and Cancel the neutral one, stacked at full width.
pub fn delete_action<'a>(warning: Option<&Error>, deleted: bool) -> Element<'a, Message> {
    let warning = warning.map(|w| warn(Some(w)).into());
    if deleted {
        dialog::dialog_with_body(
            t!("psbt-delete-success"),
            warning,
            vec![dialog::primary(
                t!("btn-go-back-to-psbts"),
                Some(Message::Close),
            )],
        )
    } else {
        dialog::dialog_with_body(
            t!("psbt-delete-this"),
            warning,
            vec![
                dialog::destructive(
                    t!("btn-delete"),
                    Some(Message::Spend(SpendTxMessage::Confirm)),
                ),
                dialog::neutral(
                    t!("btn-cancel"),
                    Some(Message::Spend(SpendTxMessage::Cancel)),
                ),
            ],
        )
    }
}

/// Talia: the signing window is the iPhone app's "Sign with the next key"
/// list (decided 2026-11-30): one row per key of the path the transaction is
/// on, with its device, its fingerprint and where it stands. A connected
/// device (or the key on this computer) is pressed to sign; a key whose
/// device is not plugged in waits; 21st Capital's key is the last row and
/// its request is its own step. Devices that hold no key of this path are
/// listed under it with what Liana says about them.
pub fn sign_action<'a>(
    warning: Option<&Error>,
    signers: &Signers,
    aliases: &HashMap<Fingerprint, String>,
    devices: Devices<'a>,
    requests: Requests,
) -> Element<'a, Message> {
    let warning = warning.map(|w| warn(Some(w)));
    let cancel = dialog::neutral(
        t!("btn-cancel"),
        Some(Message::Spend(SpendTxMessage::Cancel)),
    );
    // A device is signing: its own step, with what to approve on it.
    // The client asked about a key whose device is not plugged in: how to
    // start it, or which device it is (decided 2026-11-30).
    // Talia: once the transaction is on the device, waiting for the
    // client's signature or refusal there (or the device registers the
    // vault on its way), the window cannot be closed: the client finishes
    // on the device first (decided 2026-11-30). Not before: the steps to
    // start a device keep their Back.
    let on_the_device = !devices.signing.is_empty() || devices.registering.is_some();
    let guided = signers::signing_guide(aliases, &devices)
        .map(|(key, guide)| {
            let actions = if on_the_device {
                Vec::new()
            } else {
                vec![cancel.clone()]
            };
            (key, guide, actions)
        })
        .or_else(|| {
            signers::start_guide(signers, aliases, &devices).map(|(key, guide)| {
                // While the Krux's camera is open, its own Back is the one
                // way back (decided 2026-11-30).
                let scanning = devices.krux.is_some_and(|krux| krux.scanning());
                let back = (!scanning).then(|| {
                    dialog::neutral(t!("btn-back"), Some(Message::Device(DeviceMessage::Back)))
                });
                (key, guide, back.into_iter().collect())
            })
        });
    if let Some((key, guide, actions)) = guided {
        let content = dialog::dialog_wide(key, Some(guide), actions);
        return fits_the_window(
            column![warning, content]
                .spacing(VSpacing::S)
                .width(dialog::WIDTH_WIDE),
        );
    }
    let (title, line) = keys::heading(signers.progress());
    let rows = Column::with_children(signers::key_rows(
        signers,
        aliases,
        Some(&devices),
        requests,
        None,
    ))
    .spacing(keys::ROW_GAP);
    let others = signers::other_devices(devices.connected);
    let others = (!others.is_empty()).then(|| {
        column![
            keys::kicker(t!("keys-other-devices")),
            Column::with_children(others).spacing(keys::ROW_GAP)
        ]
        .spacing(keys::ROW_GAP)
    });
    let hint = new::small_caption(t!("keys-connect-hint")).style(theme::text::secondary);
    let body = column![
        new::caption(line).style(theme::text::secondary),
        rows,
        others,
        hint
    ]
    .spacing(VSpacing::M);
    let content = dialog::dialog_wide(title, Some(body.into()), vec![cancel]);

    fits_the_window(
        column![warning, content]
            .spacing(VSpacing::S)
            .width(dialog::WIDTH_WIDE),
    )
}

/// Talia: the signing window scrolls when it is taller than the app's
/// window (decided 2026-12-01): a device's code and the button under it,
/// the camera's included, stay within reach in a small window.
fn fits_the_window<'a>(window: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    liana_ui::component::scrollable::vertical_floating(window)
        .height(iced::Length::Shrink)
        .into()
}

pub fn sign_action_toasts<'a>(
    error: Option<&Error>,
    hws: &'a [HardwareWallet],
    signing: &HashSet<Fingerprint>,
) -> Vec<Element<'a, Message>> {
    let mut toasts: Vec<Element<'a, Message>> = hws
        .iter()
        .filter_map(|hw| match hw {
            HardwareWallet::Supported {
                kind,
                fingerprint,
                version,
                alias,
                ..
            } if signing.contains(fingerprint) => Some(
                notification::processing_hardware_wallet(
                    kind,
                    version.as_ref(),
                    fingerprint,
                    alias.as_deref(),
                )
                .max_width(400.0)
                .into(),
            ),
            _ => None,
        })
        .collect();

    toasts.extend(error.map(|e| {
        notification::processing_hardware_wallet_error(t!("psbt-device-sign-failed"), e.to_string())
            .max_width(400.0)
            .into()
    }));

    toasts
}
