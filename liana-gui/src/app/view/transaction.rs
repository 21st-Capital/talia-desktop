use std::collections::{HashMap, HashSet};

use iced::{
    widget::{column, row, Space},
    Alignment, Length,
};

use liana::{
    descriptors::LianaPolicy,
    label::Label,
    miniscript::bitcoin::{Address, Amount, Network, Transaction},
};
use liana_ui::{
    component::{
        amount::{btc_exact, btc_plain, or_hidden, or_hidden_small, sats_plain, HIDDEN_SMALL},
        button::{
            self, btn_bump_fee, btn_cancel_transaction, btn_delete, btn_previous, btn_try_again,
        },
        dialog, facts, form, keys, ledger, notice,
        panels::{psbts, transactions},
        status::{status_text, Status, Tone},
        text::{format_datetime, new},
        tx_diagram,
    },
    spacing::{HSpacing, VSpacing},
    theme,
    widget::{Column, Container, Element, SpaceExt},
};

use crate::{
    app::{
        cache::Cache,
        error::Error,
        menu::Menu,
        talia_autosave, talia_cosign,
        view::{
            label,
            message::{CreateRbfMessage, LabelMessage, Message, SpendTxMessage},
            signers::{self, Requests, Signers},
            tx_advanced,
            warning::warn,
            FiatAmountConverter,
        },
    },
    daemon::model::{CheckRbfResult, Fingerprint, HistoryTransaction, SpendStatus, SpendTx, Txid},
    t,
};

/// The window that replaces an unconfirmed transaction: a speed-up (a higher
/// fee) or a cancel (the coins back to the vault).
///
/// `descendant_txids` contains the IDs of any transactions from this wallet that are
/// direct descendants of the transaction to be replaced.
///
/// Talia: the iPhone app's dialog (decided 2026-11-30). The title is the
/// question, what a replacement is sits behind the info dot, and the buttons
/// are stacked: the white one speeds up, the red one cancels the payment,
/// the neutral one backs out.
pub fn create_rbf_modal<'a>(
    is_cancel: bool,
    descendant_txids: &HashSet<Txid>,
    feerate: &form::Value<String>,
    replacement_txid: Option<Txid>,
    warning: Option<&'a Error>,
    processing: bool,
    rates: RbfRates,
) -> Element<'a, Message> {
    let close = (!processing).then_some(Message::CreateRbf(CreateRbfMessage::Cancel));
    if let Some(id) = replacement_txid {
        return dialog::dialog(
            t!("transactions-rbf-created"),
            None::<String>,
            vec![
                dialog::primary(
                    t!("btn-go-to-replacement"),
                    Some(Message::Menu(Menu::PsbtPreSelected(id))),
                ),
                dialog::neutral(t!("btn-close-tab"), close),
            ],
        );
    }
    let confirm = ((feerate.valid || is_cancel) && !processing)
        .then_some(Message::CreateRbf(CreateRbfMessage::Confirm));
    // Talia: the payment it undoes is named in the gold notice, with the
    // transactions dropped under it; why they are dropped joins the help
    // behind the info dot (decided 2026-12-01).
    let (invalidates, why) = if descendant_txids.len() > 1 {
        (
            t!("transactions-rbf-invalidates-some"),
            t!("transactions-rbf-descendants-some"),
        )
    } else {
        (
            t!("transactions-rbf-invalidates-one"),
            t!("transactions-rbf-descendants-one"),
        )
    };
    let with_why = |help: String| {
        if descendant_txids.is_empty() {
            help
        } else {
            format!("{help} {why}")
        }
    };
    let descendants = (!descendant_txids.is_empty()).then(|| {
        let txids =
            descendant_txids
                .iter()
                .fold(Column::new().spacing(VSpacing::XS), |col, txid| {
                    col.push(
                        row![
                            new::mono_small(facts::short_txid(&txid.to_string()))
                                .style(theme::text::secondary),
                            button::btn_copy(Some(Message::Clipboard(txid.to_string())))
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
    let feerate = (!is_cancel).then(|| {
        column![
            new::caption(t!("transactions-rbf-feerate")).style(theme::text::secondary),
            form::Form::new_trimmed("", feerate, move |msg| {
                Message::CreateRbf(CreateRbfMessage::FeerateEdited(msg))
            })
            .warning(t!("transactions-rbf-feerate-warning")),
            new::small_caption(rates.line()).style(theme::text::secondary),
        ]
        .spacing(VSpacing::XS)
    });
    let warning = warning.map(|w| warn(Some(w)));
    let body = column![descendants, feerate, warning].spacing(VSpacing::S);
    if is_cancel {
        dialog::dialog_with_info(
            t!("transactions-rbf-cancel-title"),
            with_why(t!("transactions-rbf-cancel-help")),
            Some(body.into()),
            vec![
                dialog::destructive(t!("btn-cancel-transaction"), confirm),
                dialog::neutral(t!("transactions-rbf-keep"), close),
            ],
        )
    } else {
        dialog::dialog_with_info(
            t!("transactions-rbf-bump-title"),
            with_why(t!("transactions-rbf-bump-help")),
            Some(body.into()),
            vec![
                dialog::primary(t!("btn-bump-fee"), confirm),
                dialog::neutral(t!("btn-cancel"), close),
            ],
        )
    }
}

/// Talia: the line under Speed up's field (decided 2026-12-01): the rate
/// the transaction pays now and, for a rate that can be used, the network
/// fee at it, about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RbfRates {
    pub now: u64,
    pub new_fee: Option<Amount>,
}

impl RbfRates {
    pub fn line(&self) -> String {
        match self.new_fee {
            Some(fee) => t!(
                "transactions-rbf-rate-and-fee",
                rate = self.now,
                fee = liana_ui::component::amount::sats_plain(&fee)
            ),
            None => t!("transactions-rbf-rate-now", rate = self.now),
        }
    }
}

pub enum TxDetail<'a> {
    Transaction(&'a HistoryTransaction),
    Psbt {
        tx: &'a SpendTx,
        desc_info: &'a LianaPolicy,
        key_aliases: &'a HashMap<Fingerprint, String>,
        saved: bool,
        currently_signing: bool,
        previous: bool,
        warnings: Vec<String>,
        /// Talia: whether to offer "Ask 21st Capital to co-sign"
        /// (app/talia_cosign).
        talia_cosign: bool,
        /// Talia: the vault's later layers, when the screen offers them
        /// (app/talia_layers).
        talia_layers: Option<crate::app::talia_layers::Card>,
        /// Talia: whether to offer "Ask 21st Capital to rescue"
        /// (app/talia_rescue).
        talia_rescue: bool,
        /// Talia: where a new payment's draft stands (app/talia_autosave);
        /// None for a draft opened from Drafts.
        autosave: Option<talia_autosave::Status>,
        /// Talia: the device the vault keeps for each key (decided
        /// 2026-11-30), for the way each key signs.
        kept: signers::KeptDevices<'a>,
    },
}

/// From this width of the window on, the keys sit beside the transaction's
/// facts instead of under them.
const TWO_COLUMNS_FROM: f32 = 1700.0;
/// The room the two columns share.
const TWO_COLUMNS_WIDTH: f32 = 1400.0;
const COLUMN_GAP: u32 = 40;
/// Below this height of the window the diagram is Sparrow's shorter one.
const REDUCED_DIAGRAM_BELOW: f32 = 800.0;

/// Who a transaction pays, for its "To" row.
#[derive(Debug, Clone, PartialEq, Eq)]
enum PaidTo {
    /// The vault itself: a payment received. Talia: its address is used, so
    /// it is never shown (decided 2026-12-07).
    ThisVault,
    /// The addresses of the outputs that are not the vault's, when it sends.
    Others(Vec<Option<String>>),
}

/// Who a transaction pays: the vault when it receives, else the outputs that
/// are not ours.
fn paid_to(tx: &Transaction, network: Network, owned: &[usize], is_incoming: bool) -> PaidTo {
    if is_incoming {
        return PaidTo::ThisVault;
    }
    PaidTo::Others(
        tx.output
            .iter()
            .enumerate()
            .filter(|(i, _)| !owned.contains(i))
            .map(|(_, output)| {
                Address::from_script(&output.script_pubkey, network)
                    .ok()
                    .map(|address| address.to_string())
            })
            .collect(),
    )
}

/// The "To" row: "This vault" for a payment received, one address shortened
/// with the whole of it behind the copy button, or how many payments there
/// are.
fn to_fact<'a>(paid: PaidTo) -> Option<facts::Fact<'a, Message>> {
    let paid = match paid {
        PaidTo::ThisVault => return Some(facts::text(t!("tx-to"), t!("tx-this-vault"))),
        PaidTo::Others(paid) => paid,
    };
    match paid.as_slice() {
        [] => None,
        [Some(address)] => Some(
            facts::mono(t!("tx-to"), facts::short_address(address))
                .copy(Message::Clipboard(address.clone())),
        ),
        [None] => Some(facts::text(t!("tx-to"), t!("tx-unrecognised-destination"))),
        many => Some(facts::text(
            t!("tx-to"),
            t!("psbt-payments", count = many.len()),
        )),
    }
}

/// The "Network fee" row: the fee in sats, its value in money, and the rate
/// as the quiet line under it.
/// Talia: dots while balances are `hidden` (decided 2026-12-02).
pub(crate) fn fee_fact<'a>(
    fee: Option<Amount>,
    rate: Option<String>,
    fiat_converter: Option<FiatAmountConverter>,
    hidden: bool,
) -> Option<facts::Fact<'a, Message>> {
    let fee = fee?;
    let value = match fiat_converter {
        Some(_) if hidden => HIDDEN_SMALL.to_string(),
        Some(converter) => format!(
            "{} / {}",
            sats_plain(&fee),
            converter.convert(fee).to_display_string()
        ),
        None => or_hidden_small(sats_plain(&fee), hidden),
    };
    let fact = facts::text(t!("tx-network-fee"), value);
    Some(match rate {
        Some(rate) => fact.under(rate),
        None => fact,
    })
}

/// The "Note" row and, while the note is edited, its field under the rows.
/// `txid` is what the note is kept under: a transaction's ID, or a payment's
/// outpoint.
pub(crate) fn note_fact<'a>(
    txid: &str,
    label: &Label,
    editing: Option<&'a form::Value<String>>,
) -> (facts::Fact<'a, Message>, Option<Element<'a, Message>>) {
    let note = ledger::note(label);
    let own = match label {
        Label::Own(own) => own.clone(),
        _ => String::new(),
    };
    let word = if own.is_empty() {
        t!("tx-note-add")
    } else {
        t!("tx-note-edit")
    };
    let edit = editing
        .is_none()
        .then(|| Message::Label(vec![txid.to_string()], LabelMessage::Edited(own)));
    let fact = facts::text(t!("tx-note"), note.unwrap_or_default()).link(word, edit);
    let field = editing.map(|value| label::label_editing(vec![txid.to_string()], value));
    (fact, field)
}

/// Talia: the way from a transaction's page to mempool.space, at the end of
/// its Details card's title as on the iPhone (decided 2026-12-28). None on a
/// network without a public explorer.
pub(crate) fn explorer_link<'a>(network: Network, txid: &Txid) -> Option<Element<'a, Message>> {
    crate::services::explorer::tx_url(network, txid)
        .map(|url| button::btn_view_on_mempool(Some(Message::OpenUrl(url))).into())
}

/// The white button of a page at the width of its column, and its neutral
/// companions: the dialog's own buttons, so a page and a dialog match.
fn wide_button<'a>(action: dialog::Action<Message>) -> Element<'a, Message> {
    dialog::action_button(action).into()
}

pub fn tx_view<'a>(
    cache: &'a Cache,
    detail: TxDetail<'a>,
    labels_editing: &'a HashMap<String, form::Value<String>>,
    fiat_converter: Option<FiatAmountConverter>,
    rbf_check: Option<&'a Result<CheckRbfResult, String>>,
) -> Element<'a, Message> {
    let (txid, unsigned_tx, wallet_tx, labels, coins, label) = match &detail {
        TxDetail::Transaction(tx) => (
            tx.txid,
            &tx.tx,
            &tx.wallet_tx,
            &tx.labels,
            &tx.coins,
            tx.label(),
        ),
        TxDetail::Psbt { tx, .. } => (
            tx.psbt.unsigned_tx.compute_txid(),
            &tx.psbt.unsigned_tx,
            &tx.wallet_tx,
            &tx.labels,
            &tx.coins,
            tx.label(),
        ),
    };
    let txid = txid.to_string();
    if matches!(detail, TxDetail::Psbt { .. }) && wallet_tx.fee().is_none() {
        log::error!("Spend {} has an unknown fee", txid);
    }

    let (is_incoming, owned_indexes, owned_default_labels) = match &detail {
        TxDetail::Transaction(tx) => (
            tx.is_incoming(),
            tx.owned_output_indexes(),
            tx.owned_outputs.clone(),
        ),
        TxDetail::Psbt { tx, .. } => (
            false,
            tx.change_indexes(),
            tx.owned_outputs_default_labels(),
        ),
    };
    let is_send_to_self = wallet_tx.kind().is_send_to_self();

    // The hero: what it is and its note, the amount, where it stands.
    let kind = match &detail {
        TxDetail::Transaction(_) if is_send_to_self => t!("ledger-refresh"),
        TxDetail::Transaction(_) if is_incoming => t!("ledger-received"),
        TxDetail::Transaction(_) => t!("ledger-sent"),
        TxDetail::Psbt { tx, .. } => psbts::entry_title(tx.status, is_send_to_self),
    };
    let statuses = match &detail {
        TxDetail::Transaction(tx) if tx.time.is_some() => {
            vec![Status::new(t!("pill-confirmed"), Tone::Positive)]
        }
        TxDetail::Transaction(_) => vec![Status::quiet(t!("ledger-waiting"))],
        TxDetail::Psbt { tx, desc_info, .. } => draft_statuses(tx, desc_info),
    };
    let note = ledger::note(&label);
    let amount = wallet_tx.amount();
    // Talia: a transaction's amounts are hidden with the Vault page's eye; a
    // draft's never, as it is checked against the signing device (decided
    // 2026-12-02).
    let hidden =
        matches!(detail, TxDetail::Transaction(_)) && liana_ui::component::amount::amounts_hidden();
    let (kicker, figure) = if is_send_to_self {
        (note.clone(), kind)
    } else {
        (
            Some(transactions::hero_kicker(kind, note.as_deref())),
            // A draft is checked against the signing device: every digit.
            match &detail {
                TxDetail::Psbt { .. } => btc_exact(&amount),
                TxDetail::Transaction(_) => or_hidden(btc_plain(&amount), hidden),
            },
        )
    };
    let fiat = fiat_converter
        .filter(|_| !is_send_to_self)
        .map(|converter| or_hidden_small(converter.convert(amount).to_display_string(), hidden));
    let hero = transactions::hero(kicker, figure, fiat, statuses);

    // "Details": to, network fee, date, ID, note.
    let rate = match &detail {
        TxDetail::Transaction(tx) => tx.feerate().map(|rate| t!("tx-fee-rate", rate = rate)),
        TxDetail::Psbt { tx, .. } => tx
            .min_feerate_vb()
            .map(|rate| t!("tx-fee-rate-approx", rate = rate)),
    };
    let date = match &detail {
        TxDetail::Transaction(tx) => tx
            .datetime()
            .map(|time| facts::text(t!("tx-date"), format_datetime(time))),
        TxDetail::Psbt { .. } => None,
    };
    let (note_row, note_field) = note_fact(&txid, &label, labels_editing.get(&txid));
    let rows: Vec<facts::Fact<'a, Message>> = vec![
        to_fact(paid_to(
            unsigned_tx,
            cache.network,
            &owned_indexes,
            is_incoming,
        )),
        fee_fact(wallet_tx.fee(), rate, fiat_converter, hidden),
        date,
        Some(facts::mono(t!("tx-id"), facts::short_txid(&txid)).copy(Message::Clipboard(txid))),
        Some(note_row),
    ]
    .into_iter()
    .flatten()
    .collect();
    let figures = match &detail {
        TxDetail::Transaction(tx) => tx_advanced::figures_of(&tx.tx, tx.wallet_tx.fee()),
        TxDetail::Psbt { tx, .. } => tx_advanced::figures_of_draft(tx),
    };
    // Talia: a draft's Details open with Sparrow Wallet's diagram of where
    // each coin goes (decided 2026-12-01).
    let diagram = match &detail {
        TxDetail::Psbt { tx, .. } => {
            let diagram = tx_advanced::diagram_of(tx, cache.network, tx_advanced::about(&figures));
            let reduced = cache.pane_size.get().height < REDUCED_DIAGRAM_BELOW;
            Some(tx_diagram::diagram(diagram, reduced, Message::Clipboard))
        }
        TxDetail::Transaction(_) => None,
    };
    // Talia: a draft is on no chain yet, so only a transaction has the way
    // to mempool.space (decided 2026-12-28).
    let explorer = match &detail {
        TxDetail::Transaction(tx) => explorer_link(cache.network, &tx.txid),
        TxDetail::Psbt { .. } => None,
    };
    let details = facts::card_with(Some(t!("tx-details")), explorer, diagram, rows, note_field);

    let warnings = match &detail {
        TxDetail::Psbt { warnings, .. } if !warnings.is_empty() => Some(
            warnings
                .iter()
                .fold(Column::new().spacing(VSpacing::S), |col, text| {
                    col.push(notice::banner(notice::warning(), text, None, None))
                }),
        ),
        _ => None,
    };

    // If unconfirmed, give option to use RBF.
    // Check fee amount is some as otherwise we may be missing coins for this transaction.
    // If the replacement candidate fails the daemon sanity check, the actions are disabled
    // and the user is warned: there is no point offering to replace a transaction which may
    // be malicious.
    let rbf: Option<Element<'_, Message>> = match &detail {
        TxDetail::Transaction(tx) => {
            (tx.time.is_none() && tx.wallet_tx.fee().is_some()).then(|| {
                let can_replace = match rbf_check {
                    // Not before the check answered, it may be malicious.
                    None => false,
                    Some(Ok(res)) => res.replaceable,
                    // No verdict, e.g. from a backend which does not run the check.
                    Some(Err(_)) => true,
                };
                let is_forged = matches!(rbf_check, Some(Ok(res)) if !res.replaceable);
                let disabled_notice = is_forged.then(|| {
                    column![
                        new::b5_bold(t!("transactions-rbf-disabled-title"))
                            .style(theme::text::error),
                        new::caption(t!("transactions-rbf-disabled-body"))
                            .style(theme::text::error),
                    ]
                    .spacing(VSpacing::XS)
                });
                column![
                    row![
                        btn_bump_fee(
                            can_replace.then(|| Message::CreateRbf(CreateRbfMessage::New(false)))
                        ),
                        btn_cancel_transaction(
                            can_replace.then(|| Message::CreateRbf(CreateRbfMessage::New(true)))
                        ),
                    ]
                    .spacing(HSpacing::M),
                    disabled_notice,
                ]
                .spacing(VSpacing::S)
                .into()
            })
        }
        TxDetail::Psbt { .. } => None,
    };

    // Talia: "Advanced" is the iPhone app's card, closed until clicked
    // (decided 2026-12-01): the fee rate, the sizes, the hex, then the coins
    // spent and created, each with its label, address and ID as before.
    let advanced = tx_advanced::advanced_card(
        &figures,
        tx_advanced::Coins {
            tx: unsigned_tx,
            coins,
            labels,
            labels_editing,
            network: cache.network,
            owned: &owned_indexes,
            owned_default_labels: &owned_default_labels,
            is_incoming,
            hidden,
        },
    );

    let signing = signing_section(&detail);
    let footer = match detail {
        TxDetail::Transaction(_) => None,
        TxDetail::Psbt {
            saved,
            currently_signing,
            previous,
            autosave,
            ref talia_layers,
            ..
        } => {
            let msg = |msg| (!currently_signing).then_some(msg);
            Some(
                if previous {
                    // Talia: a new payment saves itself (decided
                    // 2026-11-30): where Save was, a quiet line says where
                    // its draft stands. Back to Send waits for the save,
                    // and for "Use this layer" (decided 2026-12-01).
                    let saving = autosave == Some(talia_autosave::Status::Saving)
                        || talia_layers
                            .as_ref()
                            .is_some_and(|card| card.busy.is_some());
                    let previous = btn_previous(msg(Message::Previous).filter(|_| !saving));
                    let line = autosave_line(autosave, msg(Message::Spend(SpendTxMessage::Save)));
                    row![previous, Space::fill_width(), line]
                } else {
                    row![saved.then(|| btn_delete(msg(Message::Spend(SpendTxMessage::Delete))))]
                }
                .align_y(Alignment::Center)
                .width(Length::Fill),
            )
        }
    };

    // Talia: the page's own bottom room (`PAGE_BOTTOM`) is the only room
    // under the last button (decided 2026-11-30).
    let rest = column![advanced, footer].spacing(VSpacing::L);
    // Talia: a draft is signed first (decided 2026-12-01): its keys come
    // right under the amount and its signatures, the Details and the rest
    // below them. In a wide window the keys take the left column.
    let content: Element<'a, Message> = match signing {
        Some(signing) if cache.pane_size.get().width >= TWO_COLUMNS_FROM => {
            let top = column![hero, warnings].spacing(VSpacing::XL);
            let right = column![details, rest].spacing(VSpacing::XXL);
            Container::new(
                column![
                    top,
                    row![
                        Container::new(signing).width(Length::FillPortion(1)),
                        Container::new(right).width(Length::FillPortion(1)),
                    ]
                    .spacing(COLUMN_GAP),
                ]
                .spacing(VSpacing::XXL),
            )
            .max_width(TWO_COLUMNS_WIDTH)
            .into()
        }
        Some(signing) => {
            let top = column![hero, warnings].spacing(VSpacing::XL);
            Container::new(column![top, signing, details, rest].spacing(VSpacing::XXL)).into()
        }
        None => {
            let facts = column![hero, details, rbf].spacing(VSpacing::XL);
            Container::new(column![facts, rest].spacing(VSpacing::XXL)).into()
        }
    };
    Container::new(content).center_x(Length::Fill).into()
}

/// Talia: where a new payment's draft stands, in its screen's footer
/// (app/talia_autosave): quiet while it saves and once it is saved, the
/// error tone and "Try again" when the save failed.
fn autosave_line<'a>(
    status: Option<talia_autosave::Status>,
    try_again: Option<Message>,
) -> Option<Element<'a, Message>> {
    let line = match status? {
        talia_autosave::Status::Saving => {
            status_text(t!("psbt-autosave-saving"), Tone::Quiet).into()
        }
        talia_autosave::Status::Saved => status_text(t!("psbt-autosave-saved"), Tone::Quiet).into(),
        talia_autosave::Status::Failed => row![
            status_text(t!("psbt-autosave-failed"), Tone::Negative),
            btn_try_again(try_again),
        ]
        .spacing(HSpacing::M)
        .align_y(Alignment::Center)
        .into(),
    };
    Some(line)
}

/// Where a draft stands, as the lines under its amount: its signatures while
/// it waits for them, then its own state, and whether it is a recovery.
fn draft_statuses(tx: &SpendTx, policy: &LianaPolicy) -> Vec<Status> {
    let mut statuses = Vec::new();
    let sent = matches!(tx.status, SpendStatus::Broadcast | SpendStatus::Confirmed);
    if !sent {
        let signers = draft_signers(tx, policy, None);
        let (count, threshold) = (signers.signed().min(signers.needed), signers.needed);
        statuses.push(Status::new(
            t!(
                "psbts-signatures-collected",
                count = count,
                threshold = threshold
            ),
            if count >= threshold {
                Tone::Positive
            } else {
                Tone::Caution
            },
        ));
    }
    statuses.extend(psbts::status_text(tx.status));
    // "Rescue" only on the Rescue Key's layer; any other later layer is no
    // rescue (decided 2026-11-30).
    let rescue = crate::app::talia_rescue::rescue_keys();
    if let Some(word) =
        crate::app::talia_rescue::layer_word(tx.recovery_timelock(), policy, rescue.as_deref())
    {
        statuses.push(Status::quiet(word));
    }
    statuses
}

/// The keys of the path a draft is on: the layer its coins wait for, or the
/// everyday keys.
pub fn draft_signers(
    tx: &SpendTx,
    policy: &LianaPolicy,
    ours: Option<&signers::OurKeys>,
) -> Signers {
    let signed: HashSet<Fingerprint> = tx.signers();
    match tx.recovery_timelock() {
        Some(timelock) => match policy.recovery_paths().get(&timelock) {
            Some(path) => Signers::new(path, &signed, ours),
            None => Signers::new(policy.primary_path(), &signed, ours),
        },
        None => Signers::new(policy.primary_path(), &signed, ours),
    }
}

/// Talia: a draft's keys as the iPhone app's "Sign with the next key" list,
/// 21st Capital's key last with its request as its own step, then the page's
/// buttons and the vault's later layers (decided 2026-11-30).
fn signing_section<'a>(detail: &TxDetail<'a>) -> Option<Element<'a, Message>> {
    let TxDetail::Psbt {
        tx,
        desc_info,
        key_aliases,
        saved,
        currently_signing,
        talia_cosign,
        talia_layers,
        talia_rescue,
        kept,
        ..
    } = detail
    else {
        return None;
    };
    // Talia: a key the vault knows as the client's stays theirs, whatever
    // a list of ours says (decided 2026-12-01).
    let ours = talia_cosign::our_keys().map(|(cosigners, rescue)| {
        talia_cosign::without_clients(cosigners, rescue, |fp| kept.recorded(fp).is_some())
    });
    let signers = draft_signers(tx, desc_info, ours.as_ref());
    let progress = signers.progress();
    let waiting = tx.status == SpendStatus::Unsigned;
    // Talia: nothing is signed, by device, file or request, while "Use this
    // layer" builds the payment again (decided 2026-12-01).
    let currently_signing = *currently_signing
        || talia_layers
            .as_ref()
            .is_some_and(|card| card.busy.is_some());
    let requests = Requests {
        cosign: *talia_cosign && !currently_signing,
        rescue: *talia_rescue && !currently_signing,
        sign: waiting && !currently_signing,
        cosign_requested: talia_cosign::requested::was_requested(
            &tx.psbt.unsigned_tx.compute_txid(),
        ),
    };
    let (title, line) = if waiting || tx.status == SpendStatus::Broadcastable {
        let (title, line) = keys::heading(progress);
        (title, Some(line))
    } else {
        (t!("psbt-signatures"), None)
    };
    let enabled = *saved && !currently_signing;
    // Each of the client's keys has its own Sign in its row (decided
    // 2026-11-30): there is no Sign under the list.
    let send = (tx.status == SpendStatus::Broadcastable).then(|| {
        wide_button(dialog::primary(
            t!("btn-broadcast"),
            Some(Message::Spend(SpendTxMessage::Broadcast)),
        ))
    });
    // Talia: the file is no longer a way to sign from the page (decided
    // 2026-11-30): each key signs from its own row. Export and Import stay
    // only under the rows that sign by file (`Signers::by_file`): a Krux
    // key, our co-signer once it is next, and our Rescue Key (decided
    // 2026-12-01).
    let files = || -> Element<'a, Message> {
        let export = wide_button(dialog::neutral(
            t!("tx-export-file"),
            enabled.then_some(Message::ExportPsbt),
        ));
        let export: Element<'a, Message> = if *saved {
            export
        } else {
            liana_ui::component::tooltip_custom(
                liana_ui::component::tooltip::help_text(t!("psbt-sign-save-before-export")),
                export,
                iced::widget::tooltip::Position::Top,
            )
            .width(Length::Fill)
            .into()
        };
        let import = wide_button(dialog::neutral(
            t!("tx-import-file"),
            enabled.then_some(Message::ImportPsbt),
        ));
        row![
            Container::new(export).width(Length::FillPortion(1)),
            Container::new(import).width(Length::FillPortion(1)),
        ]
        .spacing(HSpacing::M)
        .into()
    };
    let by_file = |key: &signers::Signer| signers.by_file(key, waiting, *kept);
    // Talia: a key of the client's whose device signs by file (an SD
    // card, a device Talia does not drive) always has a way to sign
    // (decided 2026-12-01): two quiet links under the keys while one of the
    // client's keys still has to sign, unless a row already shows the pair.
    let own_to_sign = waiting
        && signers
            .keys
            .iter()
            .any(|key| key.owner == signers::Owner::Client && !key.signed);
    let pair_shown = signers.keys.iter().any(&by_file);
    let file_links: Option<Element<'a, Message>> = (own_to_sign && !pair_shown).then(|| {
        row![
            liana_ui::component::button::btn_text_link(
                t!("tx-export-file"),
                (enabled && *saved).then_some(Message::ExportPsbt),
            ),
            liana_ui::component::button::btn_text_link(
                t!("tx-import-file"),
                enabled.then_some(Message::ImportPsbt),
            ),
        ]
        .spacing(HSpacing::L)
        .into()
    });
    let rows = signers::key_rows(&signers, key_aliases, None, requests, Some(*kept));
    let rows = signers
        .keys
        .iter()
        .zip(rows)
        .flat_map(|(key, row)| [Some(row), by_file(key).then(files)])
        .flatten()
        .chain(file_links)
        .collect();
    let list = keys::list(title, line, rows);
    let layers = talia_layers
        .as_ref()
        .map(|card| crate::app::talia_layers::card_view(card, key_aliases));
    Some(column![list, send, layers].spacing(VSpacing::L).into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use liana::miniscript::bitcoin::{absolute::LockTime, transaction::Version, ScriptBuf, TxOut};

    fn tx(outputs: &[&str]) -> Transaction {
        Transaction {
            version: Version::TWO,
            lock_time: LockTime::ZERO,
            input: Vec::new(),
            output: outputs
                .iter()
                .map(|script| TxOut {
                    value: Amount::from_sat(1_000),
                    script_pubkey: ScriptBuf::from_hex(script).unwrap(),
                })
                .collect(),
        }
    }

    const A: &str = "00140707070707070707070707070707070707070707";
    const B: &str = "00140808080808080808080808080808080808080808";

    fn others(paid: PaidTo) -> Vec<Option<String>> {
        match paid {
            PaidTo::Others(paid) => paid,
            PaidTo::ThisVault => panic!("a payment sent pays others"),
        }
    }

    #[test]
    fn a_payment_names_the_addresses_that_are_not_ours() {
        // Output 1 is our change: sending pays output 0 only.
        let paid = others(paid_to(&tx(&[A, B]), Network::Testnet, &[1], false));
        assert_eq!(paid.len(), 1);
        assert!(paid[0].as_deref().unwrap().starts_with("tb1q"));
        // A self-transfer pays nobody else.
        assert!(others(paid_to(&tx(&[A]), Network::Testnet, &[0], false)).is_empty());
    }

    /// Talia: a payment received names the vault, never the address it
    /// paid, which is used now (decided 2026-12-07).
    #[test]
    fn a_payment_received_is_to_this_vault_without_its_address() {
        assert_eq!(
            paid_to(&tx(&[A, B]), Network::Testnet, &[1], true),
            PaidTo::ThisVault
        );
        assert!(to_fact(PaidTo::ThisVault).is_some());
    }

    #[test]
    fn an_output_without_an_address_is_still_counted() {
        // OP_RETURN: no address, but a destination all the same.
        let paid = others(paid_to(
            &tx(&["6a0548656c6c6f"]),
            Network::Testnet,
            &[],
            false,
        ));
        assert_eq!(paid, [None]);
    }
}
