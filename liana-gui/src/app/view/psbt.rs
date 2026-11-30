use std::collections::{BTreeMap, HashMap, HashSet};

use iced::{
    widget::{column, row},
    Alignment,
};

use liana::{
    descriptors::LianaPolicy,
    label::Label,
    miniscript::bitcoin::{
        bip32::Fingerprint, blockdata::transaction::TxOut, Address, Network, OutPoint, Transaction,
        Txid,
    },
};

use liana_ui::{
    component::{
        button, dialog, facts, form, keys, notice, notification, panels::psbts, text::new,
    },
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
            label::{self, LabelSize},
            message::*,
            signers::{self, Devices, Requests, Signers},
            transaction::{tx_view, TxDetail},
            warning::warn,
            FiatAmountConverter,
        },
    },
    daemon::model::{Coin, SpendTx},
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
    };
    let content = tx_view(cache, detail, labels_editing, fiat_converter, None);
    dashboard(&Menu::PSBTs, cache, warning, content)
}

/// Talia: saving a draft asks in the iPhone app's dialog (decided
/// 2026-11-30): the title is the question, Save is the white button, and
/// Cancel closes the dialog and stays on the transaction.
pub fn save_action<'a>(warning: Option<&Error>, saved: bool) -> Element<'a, Message> {
    let warning = warning.map(|w| warn(Some(w)).into());
    if saved {
        dialog::dialog_with_body(
            t!("psbt-transaction-saved"),
            warning,
            vec![dialog::primary(
                t!("btn-ok"),
                Some(Message::Spend(SpendTxMessage::Cancel)),
            )],
        )
    } else {
        dialog::dialog_with_body(
            t!("psbt-save-transaction"),
            warning,
            vec![
                dialog::primary(
                    t!("btn-save"),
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

    let conflicts = (!conflicting_txids.is_empty()).then(|| {
        let (invalidates, conflicts) = if conflicting_txids.len() > 1 {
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
            new::small_caption(conflicts).style(theme::text::secondary),
            txids
        ]
        .spacing(VSpacing::S)
    });
    let warning = warning.map(|w| warn(Some(w)));
    let body = (conflicts.is_some() || warning.is_some())
        .then(|| column![warning, conflicts].spacing(VSpacing::S).into());

    dialog::dialog_with_body(
        t!("psbt-broadcast-transaction"),
        body,
        vec![
            dialog::primary(
                t!("btn-broadcast"),
                Some(Message::Spend(SpendTxMessage::Confirm)),
            ),
            dialog::neutral(
                t!("btn-cancel"),
                Some(Message::Spend(SpendTxMessage::Cancel)),
            ),
        ],
    )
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

pub fn inputs_view<'a>(
    coins: &'a HashMap<OutPoint, Coin>,
    tx: &'a Transaction,
    labels: &'a HashMap<String, String>,
    labels_editing: &'a HashMap<String, form::Value<String>>,
) -> Element<'a, Message> {
    let title = t!("psbt-coins-spent", count = tx.input.len());

    let inputs = tx
        .input
        .iter()
        .map(|input| {
            input_view(
                &input.previous_output,
                coins.get(&input.previous_output),
                labels,
                labels_editing,
            )
        })
        .collect();

    psbts::collapsible_section(title, inputs)
}

pub fn outputs_view<'a>(
    tx: &'a Transaction,
    network: Network,
    change_indexes: &[usize],
    labels: &'a HashMap<String, String>,
    labels_editing: &'a HashMap<String, form::Value<String>>,
    is_external: bool,
    owned_default_labels: &BTreeMap<usize, Label>,
) -> Element<'a, Message> {
    let txid = tx.compute_txid();
    let label_field = |i: usize| {
        let outpoint = OutPoint::new(txid, i as u32).to_string();
        let default_label = owned_default_labels.get(&i).unwrap_or(&Label::None);
        let label = liana::label::resolve(labels.get(&outpoint).map(String::as_str), default_label);
        label::label_field(
            vec![outpoint.clone()],
            labels_editing.get(&outpoint),
            &label,
            LabelSize::Body,
        )
    };
    let is_payment = |i: &usize| is_external || !change_indexes.contains(i);
    let count = tx
        .output
        .iter()
        .enumerate()
        .filter(|(i, _)| is_payment(i))
        .count();

    let payments = (count > 0).then_some({
        let title = t!("psbt-payments", count = count);
        let rows = tx
            .output
            .iter()
            .enumerate()
            .filter(|(i, _)| is_payment(i))
            .map(|(i, output)| {
                let label = if !is_external || change_indexes.contains(&i) {
                    label_field(i)
                } else {
                    let outpoint = OutPoint::new(txid, i as u32).to_string();
                    label::label_non_editable(vec![outpoint], None, LabelSize::Body)
                };
                payment_view(label, output, network, labels)
            })
            .collect();

        psbts::collapsible_section(title, rows)
    });

    let change = (!is_external && !change_indexes.is_empty()).then(|| {
        let rows = tx
            .output
            .iter()
            .enumerate()
            .filter(|(i, _)| change_indexes.contains(i))
            .map(|(i, output)| change_view(label_field(i), output, network))
            .collect();

        psbts::collapsible_section(t!("psbt-change"), rows)
    });

    column![payments, change].spacing(VSpacing::L).into()
}

fn input_view<'a>(
    outpoint: &'a OutPoint,
    coin: Option<&'a Coin>,
    labels: &'a HashMap<String, String>,
    labels_editing: &'a HashMap<String, form::Value<String>>,
) -> Element<'a, Message> {
    let outpoint = outpoint.to_string();

    let default_label = coin.map_or(&Label::None, |c| &c.default_label);
    let label = liana::label::resolve(labels.get(&outpoint).map(String::as_str), default_label);
    let label_widget = label::label_field(
        vec![outpoint.clone()],
        labels_editing.get(&outpoint),
        &label,
        LabelSize::Body,
    );

    let address = coin.map(|c| c.address.to_string());
    let address_label = coin
        .and_then(|c| labels.get(&c.address.to_string()))
        .map(String::as_str);

    psbts::input_row(
        label_widget,
        coin.map(|c| c.amount),
        outpoint.clone(),
        Message::Clipboard(outpoint),
        address.clone(),
        address_label,
        address.map(Message::Clipboard),
    )
}

fn payment_view<'a>(
    label: Element<'a, Message>,
    output: &'a TxOut,
    network: Network,
    labels: &'a HashMap<String, String>,
) -> Element<'a, Message> {
    let addr = Address::from_script(&output.script_pubkey, network)
        .ok()
        .map(|a| a.to_string());

    let address_label = addr
        .as_ref()
        .and_then(|addr| labels.get(addr))
        .map(String::as_str);

    psbts::payment_row(
        label,
        output.value,
        addr.clone(),
        address_label,
        addr.map(Message::Clipboard),
    )
}

fn change_view<'a>(
    label: Element<'a, Message>,
    output: &TxOut,
    network: Network,
) -> Element<'a, Message> {
    let addr = Address::from_script(&output.script_pubkey, network)
        .unwrap()
        .to_string();

    psbts::change_row(label, output.value, addr.clone(), Message::Clipboard(addr))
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
    let guided = signers::signing_guide(aliases, &devices)
        .map(|(key, guide)| (key, guide, vec![cancel.clone()]))
        .or_else(|| {
            signers::start_guide(signers, aliases, &devices).map(|(key, guide)| {
                let back =
                    dialog::neutral(t!("btn-back"), Some(Message::Device(DeviceMessage::Back)));
                (key, guide, vec![back])
            })
        });
    if let Some((key, guide, actions)) = guided {
        let content = dialog::dialog_wide(key, Some(guide), actions);
        return column![warning, content]
            .spacing(VSpacing::S)
            .width(dialog::WIDTH_WIDE)
            .into();
    }
    let (title, line) = keys::heading(signers.progress());
    let rows = Column::with_children(signers::key_rows(
        signers,
        aliases,
        Some(&devices),
        requests,
    ))
    .spacing(VSpacing::S);
    let others = signers::other_devices(signers, devices.connected);
    let others = (!others.is_empty()).then(|| {
        column![
            keys::kicker(t!("keys-other-devices")),
            Column::with_children(others).spacing(VSpacing::S)
        ]
        .spacing(VSpacing::S)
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

    column![warning, content]
        .spacing(VSpacing::S)
        .width(dialog::WIDTH_WIDE)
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
