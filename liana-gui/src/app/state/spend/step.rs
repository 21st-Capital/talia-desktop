#![allow(clippy::result_large_err)]

use std::{
    cmp::Ordering,
    collections::{HashMap, HashSet},
    convert::TryInto,
    iter::FromIterator,
    str::FromStr,
    sync::Arc,
};

use iced::{Subscription, Task};
use liana::{
    miniscript::bitcoin::{
        address,
        bip32::{DerivationPath, Fingerprint},
        psbt::Psbt,
        secp256k1, Address, Amount, Denomination, Network, OutPoint,
    },
    spend::{SpendCreationError, DUST_OUTPUT_SATS, MAX_FEERATE_VB, MIN_FEERATE_VB},
};
use lianad::commands::{CreateRecoveryWarning, ListCoinsEntry};

use liana_ui::{
    component::{
        form,
        panels::spend::{AmountUnit, DustWarning, FeeLevel},
    },
    widget::Element,
};

use crate::{
    app::{
        cache::Cache,
        error::Error,
        message::Message,
        state::{fiat_converter_for_wallet, psbt},
        used_addresses::{self, UsedAddresses},
        view,
        wallet::Wallet,
    },
    daemon::{
        model::{
            coin_is_owned, remaining_sequence, spend_status_from_coins, Coin, CreateSpendResult,
            SpendTx,
        },
        Daemon,
    },
};
pub use liana_ui::component::amount::FiatAmount;

#[derive(Clone)]
pub struct TransactionDraft {
    network: Network,
    inputs: Vec<Coin>,
    recipients: Vec<Recipient>,
    generated: Option<(Psbt, Vec<CreateRecoveryWarning>)>,
    tx_label: Option<String>,
    labels: HashMap<String, String>,
    /// The timelock of the recovery path to use for spending.
    ///
    /// If the primary path will be used, this value will remain as `None`.
    /// Otherwise, its value should always be set to a recovery path,
    /// which may change from one to another.
    recovery_timelock: Option<u16>,
    /// Talia: the recipient "Use all" gives the rest to (decided 2026-12-01).
    send_all_to: Option<Address<address::NetworkUnchecked>>,
}

impl TransactionDraft {
    pub fn new(network: Network, recovery_timelock: Option<u16>) -> Self {
        Self {
            network,
            inputs: Vec::new(),
            recipients: Vec::new(),
            generated: None,
            tx_label: None,
            labels: HashMap::new(),
            recovery_timelock,
            send_all_to: None,
        }
    }

    pub fn is_recovery(&self) -> bool {
        self.recovery_timelock.is_some()
    }
}

pub trait Step {
    fn view<'a>(&'a self, cache: &'a Cache) -> Element<'a, view::Message>;
    fn update(
        &mut self,
        daemon: Arc<dyn Daemon + Sync + Send>,
        cache: &Cache,
        message: Message,
    ) -> Task<Message>;
    /// Talia: which of its own pages the step shows (decided 2026-12-28).
    fn page(&self) -> usize {
        0
    }
    fn apply(&self, _draft: &mut TransactionDraft) {}
    fn interrupt(&mut self) {}
    fn load(&mut self, _coins: &[Coin], _tip_height: i32, _draft: &TransactionDraft) {}
    fn reload_wallet(&mut self, _wallet: Arc<Wallet>) {}
    fn subscription(&self) -> Subscription<Message> {
        Subscription::none()
    }
    /// Talia: the client left Send: the attempt is over (app/talia_autosave).
    fn end_attempt(&mut self) {}
    /// Talia: Back is held while the step finishes something it would lose
    /// (decided 2026-12-01).
    fn holds_back(&self) -> bool {
        false
    }
    /// Talia: the vault's used addresses, read once Send opens: none is paid
    /// again (decided 2026-12-07).
    fn set_used(&mut self, _used: &UsedAddresses) {}
}

/// Filter the coins that should be available for selection.
///
/// `selected` will be `None` if the coins are being filtered for the first time.
/// In that case, all suitable coins will be selected for a recovery spend,
/// while for a primary path spend, no coins will be selected.
fn filter_coins(
    coins: &[Coin],
    recovery_timelock: Option<u16>,
    tip_height: i32,
    selected: Option<HashSet<OutPoint>>,
) -> Vec<(Coin, bool)> {
    coins
        .iter()
        .filter_map(|c| {
            if c.spend_info.is_none() && !c.is_immature {
                if let Some(recovery_timelock) = recovery_timelock {
                    c.block_height
                        .filter(|bh| {
                            tip_height + 1 >= bh + <u16 as Into<i32>>::into(recovery_timelock)
                        })
                        .map(|_| {
                            (
                                c.clone(),
                                selected
                                    .as_ref()
                                    .map(|sel| sel.contains(&c.outpoint))
                                    .unwrap_or(true),
                            )
                        })
                } else {
                    Some((
                        c.clone(),
                        selected
                            .as_ref()
                            .map(|sel| sel.contains(&c.outpoint))
                            .unwrap_or(false),
                    ))
                }
            } else {
                None
            }
        })
        .collect()
}

#[derive(Debug, Clone, Copy)]
pub enum FeeMode {
    Manual,
    Smart(FeeLevel),
}

pub struct DefineSpend {
    recipients: Vec<Recipient>,
    /// If set, this is the index of a recipient that should
    /// receive the max amount.
    send_max_to_recipient: Option<usize>,
    /// Will be `true` if coins for spend were manually selected by user.
    /// Otherwise, will be `false` (including for self-send & recovery).
    is_user_coin_selection: bool,
    is_valid: bool,
    is_duplicate: bool,

    network: Network,
    wallet: Arc<Wallet>,
    curve: secp256k1::Secp256k1<secp256k1::VerifyOnly>,
    /// Leave as `None` for a primary path spend. Otherwise, this is the timelock
    /// corresponding to the recovery path to use for the spend.
    ///
    /// For a recovery path spend, this value can change from one timelock to another, but
    /// it must never be set to `None`.
    recovery_timelock: Option<u16>,
    tip_height: u32,
    coins: Vec<(Coin, bool)>,
    coins_labels: HashMap<String, String>,
    tx_label: form::Value<String>,
    amount_left_to_select: Option<Amount>,
    feerate: form::Value<String>,
    fee_mode: FeeMode,
    fee_amount: Option<Amount>,
    generated: Option<(Psbt, Vec<CreateRecoveryWarning>)>,
    warning: Option<Error>,
    /// Whether this is the first step of the spend creation.
    /// Required in order to know whether the user can navigate to a previous step.
    is_first_step: bool,
    /// Talia: which of Send's two pages shows (decided 2026-12-28).
    page: view::SendPage,
    /// Talia: the camera reading a recipient's address (decided 2026-11-30).
    scan: Option<crate::app::talia_send_scan::SendScan>,
    /// Talia: Coin Control is folded under its own row until it is asked
    /// for, or needed (a self-transfer, a recovery) (decided 2026-11-30).
    coin_control_open: bool,
    /// Talia: the vault's used addresses, never paid again (decided
    /// 2026-12-07): those of its coins at first, then every one the daemon
    /// knows, spent coins' too.
    used: UsedAddresses,
}

impl DefineSpend {
    /// Talia: a scanned or pasted payment into the recipient at `index`:
    /// its address, and a payment request's amount and label (decided
    /// 2026-11-30). The fields check them as if they had been entered.
    fn fill_recipient(
        &self,
        index: usize,
        payment: crate::app::talia_send_scan::Payment,
    ) -> Task<Message> {
        Task::batch(
            self.payment_edits(index, payment)
                .into_iter()
                .map(|msg| Task::done(Message::View(view::Message::CreateSpend(msg)))),
        )
    }

    /// The edits a scanned or pasted payment makes to the recipient at
    /// `index`. Talia: a payment request's amount is in BTC and shows in
    /// BTC, as on the iPhone; ⇅ shows it in money (decided 2026-11-30).
    fn payment_edits(
        &self,
        index: usize,
        payment: crate::app::talia_send_scan::Payment,
    ) -> Vec<view::CreateSpendMessage> {
        let Some(recipient) = self.recipients.get(index) else {
            return Vec::new();
        };
        // Talia: a payment request's amount is what gets paid, even when
        // "Use all" was on for this recipient: the amount edit turns "Use
        // all" off, as a typed amount does (decided 2026-12-01: it was
        // dropped, and the whole vault went to an address that asked for a
        // set amount).
        let takes_amount = !recipient.is_recovery;
        let edits = crate::app::talia_send_scan::edits(payment, takes_amount);
        let in_btc = edits
            .iter()
            .any(|(field, _)| *field == "amount")
            .then_some(view::CreateSpendMessage::ShowAmountInBtc(index));
        edits
            .into_iter()
            .map(|(field, value)| view::CreateSpendMessage::RecipientEdited(index, field, value))
            .chain(in_btc)
            .collect()
    }

    pub fn new(
        network: Network,
        wallet: Arc<Wallet>,
        coins: &[Coin],
        tip_height: u32,
        recovery_timelock: Option<u16>,
        is_first_step: bool,
    ) -> Self {
        let used = UsedAddresses::from_coins(coins);
        let coins = filter_coins(
            coins,
            recovery_timelock,
            tip_height.try_into().expect("i32 by consensus"),
            None,
        );

        Self {
            network,
            wallet,
            curve: secp256k1::Secp256k1::verification_only(),
            recovery_timelock,
            tip_height,
            generated: None,
            coins,
            coins_labels: HashMap::new(),
            tx_label: form::Value::default(),
            recipients: vec![Recipient::new(recovery_timelock.is_some())],
            // For recovery, send max to the (single) recipient.
            send_max_to_recipient: recovery_timelock.map(|_| 0),
            is_user_coin_selection: false,
            is_valid: false,
            is_duplicate: false,
            feerate: form::Value::default(),
            // Talia: Medium first, as on the iPhone.
            fee_mode: FeeMode::Smart(FeeLevel::Medium),
            fee_amount: None,
            amount_left_to_select: None,
            warning: None,
            is_first_step,
            page: view::SendPage::Payments,
            scan: None,
            coin_control_open: recovery_timelock.is_some(),
            used,
        }
    }

    /// Talia: refuse every recipient paying a used address of the vault
    /// (decided 2026-12-07).
    fn refuse_used_recipients(&mut self) {
        for recipient in &mut self.recipients {
            self.used.refuse(&mut recipient.address);
        }
    }

    /// Talia: what "Use all" would send before the fee: the coins picked by
    /// hand, or every coin the vault can send.
    fn use_all_amount(&self) -> Option<Amount> {
        let total: Amount = self
            .coins
            .iter()
            .filter(|(coin, selected)| {
                if self.is_user_coin_selection || self.recovery_timelock.is_some() {
                    *selected
                } else {
                    coin_is_owned(coin)
                }
            })
            .map(|(coin, _)| coin.amount)
            .sum();
        (total.to_sat() > 0).then_some(total)
    }

    /// Talia: what the coins of "Use all" hold beside the other payments
    /// (decided 2026-12-28).
    fn coins_left(&self) -> Option<Amount> {
        let others = self
            .recipients
            .iter()
            .enumerate()
            .filter(|(i, _)| self.send_max_to_recipient != Some(*i))
            .filter_map(|(_, recipient)| recipient.amount().ok())
            .sum();
        self.use_all_amount()?.checked_sub(Amount::from_sat(others))
    }

    /// Talia: the size in vbytes of a usual payment from this vault (one
    /// coin in, the payment and the change out), to price the Priority
    /// choices before the payment itself is known.
    fn typical_vsize(&self) -> u64 {
        // Version, counts, locktime and the segwit marker; two outputs.
        const OVERHEAD: u64 = 11;
        const OUTPUT: u64 = 43;
        let input = self
            .wallet
            .main_descriptor
            .spender_input_size(self.recovery_timelock.is_none()) as u64;
        OVERHEAD + input + 2 * OUTPUT
    }

    /// Talia: start again with an empty form.
    fn cleared(&self, recovery_timelock: Option<u16>, coins: &[Coin]) -> Self {
        Self::new(
            self.network,
            self.wallet.clone(),
            coins,
            self.tip_height,
            recovery_timelock,
            self.is_first_step,
        )
    }

    pub fn with_preselected_coins(mut self, preselected_coins: &[OutPoint]) -> Self {
        for (coin, selected) in &mut self.coins {
            *selected = preselected_coins.contains(&coin.outpoint);
        }
        self.coin_control_open = true;
        self
    }

    /// Talia: exactly these coins, picked on Coins, all of them to the first
    /// payment (decided 2026-12-28).
    pub fn with_picked_coins(mut self, picked: &[OutPoint]) -> Self {
        for (coin, selected) in &mut self.coins {
            *selected = picked.contains(&coin.outpoint);
        }
        self.is_user_coin_selection = true;
        self.send_max_to_recipient = Some(0);
        self
    }

    pub fn with_coins_sorted(mut self, blockheight: u32) -> Self {
        self.sort_coins(blockheight);
        self
    }

    fn sort_coins(&mut self, blockheight: u32) {
        let timelock = self.timelock();
        self.coins.sort_by(|(a, a_selected), (b, b_selected)| {
            if *a_selected && !b_selected || !a_selected && *b_selected {
                b_selected.cmp(a_selected)
            } else if remaining_sequence(a, blockheight, timelock)
                == remaining_sequence(b, blockheight, timelock)
            {
                // bigger amount first
                b.amount.cmp(&a.amount)
            } else {
                // smallest blockheight (remaining_sequence) first
                a.block_height.cmp(&b.block_height)
            }
        });
    }

    pub fn self_send(mut self) -> Self {
        self.recipients = Vec::new();
        self.is_user_coin_selection = true;
        self.coin_control_open = true;
        // Nobody to pay: there is nothing to ask on the first page.
        self.page = view::SendPage::Fee;
        self
    }

    /// This is used for calculating a coin's remaining sequence.
    ///
    /// Use the first timelock if this is a primary path spend and otherwise the same
    /// timelock as used for the recovery.
    pub fn timelock(&self) -> u16 {
        self.recovery_timelock
            .unwrap_or_else(|| self.wallet.main_descriptor.first_timelock_value())
    }

    // If `is_redraft`, the validation of recipients will take into account
    // whether any should receive the max amount. Otherwise, all recipients
    // will be fully validated.
    fn form_values_are_valid(&self, is_redraft: bool) -> bool {
        self.feerate.valid
            && !self.feerate.value.is_empty()
            && (self.tx_label.valid || !self.needs_tx_label())
            // Recipients will be empty for self-send.
            && self.recipients.iter().enumerate().all(|(i, r)|
            r.valid() || (is_redraft && self.send_max_to_recipient == Some(i) && r.address_valid()))
    }

    fn needs_tx_label(&self) -> bool {
        let is_consolidation = self.recipients.is_empty()
            && self.coins.iter().filter(|(_, selected)| *selected).count() > 1;
        self.recipients.len() > 1 || is_consolidation
    }

    fn exists_duplicate(&self) -> bool {
        for (i, recipient) in self.recipients.iter().enumerate() {
            if !recipient.address.value.is_empty()
                && self.recipients[..i]
                    .iter()
                    .any(|r| r.address.value == recipient.address.value)
            {
                return true;
            }
        }
        false
    }

    /// Puts the chosen preset's rate in the feerate box when a preset is selected.
    /// Returns whether the box changed.
    fn apply_fee_preset(&mut self, cache: &Cache) -> bool {
        let (FeeMode::Smart(level), Some(est)) = (self.fee_mode, cache.feerate_estimate) else {
            return false;
        };
        let value = match level {
            FeeLevel::Low => est.low,
            FeeLevel::Medium => est.medium.unwrap_or(est.low),
            FeeLevel::High => est.high,
        };
        let text = value.to_string();
        let changed = self.feerate.value != text;
        self.feerate.value = text;
        self.feerate.valid = (MIN_FEERATE_VB..=MAX_FEERATE_VB).contains(&value);
        changed
    }

    fn check_valid(&mut self) {
        self.is_valid =
            self.form_values_are_valid(false) && self.coins.iter().any(|(_, selected)| *selected);
        self.is_duplicate = self.exists_duplicate();
    }
    /// redraft calculates the amount left to select and auto selects coins
    /// if the user did not select a coin manually
    fn redraft(&mut self, daemon: Arc<dyn Daemon + Sync + Send>) {
        if !self.form_values_are_valid(true) || self.exists_duplicate() {
            // The current form details are not valid to draft a spend, so remove any previously
            // calculated amount as it will no longer be valid and could be misleading, e.g. if
            // the user removes the amount from one of the recipients.
            // We can leave any coins selected as they will either be automatically updated
            // as soon as the form is valid or the user has selected these specific coins and
            // so we should not touch them.
            self.amount_left_to_select = None;
            // Remove any max amount from a recipient as it could be misleading.
            if let Some(i) = self.send_max_to_recipient {
                self.recipients
                    .get_mut(i)
                    .expect("max has been requested for this recipient so it must exist")
                    .update(
                        self.network,
                        view::CreateSpendMessage::RecipientEdited(i, "amount", "".to_string()),
                    );
            }
            self.fee_amount = None;
            return;
        }
        let is_self_transfer = self.recipients.is_empty();
        // Define the destinations for a primary path spend from all non-max recipients.
        // TODO: Set this variable only in the non-recovery case. For now, we use it later below
        // for setting `amount_left_to_select`, which is only required in the non-recovery case.
        let destinations: HashMap<Address<address::NetworkUnchecked>, u64> = self
            .recipients
            .iter()
            .enumerate()
            .filter_map(|(i, recipient)| {
                // A recipient that receives the max should be treated as change for coin selection.
                // Note that we only give a change output if its value is above the dust
                // threshold, but a user can only send payments above the same dust threshold,
                // so using change output to determine the max amount for a recipient will
                // not prevent a value that could otherwise be entered manually by the user.
                if self.send_max_to_recipient == Some(i) {
                    None
                } else {
                    Some((
                        Address::from_str(&recipient.address.value).expect("Checked before"),
                        recipient.amount().expect("Checked before"),
                    ))
                }
            })
            .collect();

        // we drop dust warning
        self.recipients.iter_mut().for_each(|r| {
            r.dust_warning = None;
            r.estimated_max = None;
        });

        let total_recipients = self.recipients.len();

        let recipient_with_max = if let Some(i) = self.send_max_to_recipient {
            Some((
                i,
                self.recipients
                    .get_mut(i)
                    .expect("max has been requested for this recipient so it must exist"),
            ))
        } else {
            None
        };
        let outpoints = if self.is_user_coin_selection
            || is_self_transfer
            || self.recovery_timelock.is_some()
        {
            // If user has edited selection, or otherwise for self-transfers and recovery spends, we pass the outpoints list.
            // (We could also in principle pass an empty outpoints list for a recovery spend if all should
            // be selected, i.e. not user edited, but this way we don't need to worry about checking selected
            // coins match those used in the recovery).
            let outpoints: Vec<_> = self
                .coins
                .iter()
                .filter_map(
                    |(c, selected)| {
                        if *selected {
                            Some(c.outpoint)
                        } else {
                            None
                        }
                    },
                )
                .collect();
            if outpoints.is_empty() {
                // If the user has deselected all coins, set any recipient's max amount to 0.
                if let Some((i, recipient)) = recipient_with_max {
                    recipient.update(
                        self.network,
                        view::CreateSpendMessage::RecipientEdited(i, "amount", "0".to_string()),
                    );
                }
                // Simply set the amount left to select as the total destination value. Note this
                // doesn't take account of the fee, but passing an empty list to `create_spend_tx`
                // would use auto-selection and so we settle for this approximation.
                // Note that for a recovery, the amount left to select is ignored by the view.
                self.amount_left_to_select = Some(Amount::from_sat(destinations.values().sum()));
                self.fee_amount = None;
                return;
            }
            outpoints
        } else if !self.is_user_coin_selection && self.send_max_to_recipient.is_some() {
            // If user has not selected coins, send the max available from all owned coins.
            let owned: Vec<_> = self
                .coins
                .iter()
                .filter_map(|(c, _)| coin_is_owned(c).then_some(c.outpoint))
                .collect();
            if owned.is_empty() {
                // Talia: no owned coin to send (e.g. the only coin is an unconfirmed
                // deposit from someone else). Asking the daemon anyway sends no coins and,
                // when the max recipient is the only one, no destinations either, which it
                // reads as a self-transfer without coins ("No provided outpoint for
                // self-send"). Show the same state as a balance below the dust limit.
                handle_max_under_dust(
                    &mut self.fee_amount,
                    self.is_user_coin_selection,
                    self.recovery_timelock.is_none(),
                    &mut self.coins,
                    recipient_with_max,
                    &mut self.amount_left_to_select,
                    &mut self.warning,
                    None,
                    total_recipients,
                    self.network,
                );
                return;
            }
            owned
        } else {
            Vec::new() // pass empty list for auto-selection
        };

        // If sending the max to a recipient, use that recipient's address as the
        // change/recovery address.
        // Otherwise, for a primary path spend, use a fixed change address from the user's
        // own wallet so that we don't increment the change index.
        let max_address = if let Some((_, recipient)) = &recipient_with_max {
            Address::from_str(&recipient.address.value)
                .expect("Checked before")
                .as_unchecked()
                .clone()
        } else {
            self.wallet
                .main_descriptor
                .change_descriptor()
                .derive(0.into(), &self.curve)
                .address(self.network)
                .as_unchecked()
                .clone()
        };

        let feerate_vb = self.feerate.value.parse::<u64>().expect("Checked before");
        let recovery_timelock = self.recovery_timelock;
        match tokio::runtime::Handle::current().block_on(async {
            // If recovery timelock is set, create a recovery transaction. Otherwise, a regular spend.
            if let Some(reco_tl) = recovery_timelock {
                daemon
                    .create_recovery(max_address.clone(), &outpoints, feerate_vb, Some(reco_tl))
                    .await
                    // Map the PSBT to `CreateSpendResult` result. We only need the PSBT below.
                    .map(|(psbt, warnings)| CreateSpendResult::Success {
                        psbt,
                        warnings: warnings.iter().map(|w| w.to_string()).collect(),
                    })
            } else {
                daemon
                    .create_spend_tx(
                        &outpoints,
                        &destinations,
                        feerate_vb,
                        Some(max_address.clone()),
                    )
                    .await
            }
        }) {
            Ok(CreateSpendResult::Success { psbt, .. }) => {
                // Talia: the draft went through, so an error banner left by an earlier
                // attempt is out of date. Kept, it blocked Continue until the fee setting
                // was touched (its handlers are the ones that clear the banner).
                self.warning = None;
                self.fee_amount = Some(psbt.fee().expect("Valid fees"));
                // Update selected coins for auto-selection (non-recovery case).
                if !self.is_user_coin_selection && self.recovery_timelock.is_none() {
                    let selected_coins: Vec<OutPoint> = psbt
                        .unsigned_tx
                        .input
                        .iter()
                        .map(|c| c.previous_output)
                        .collect();
                    // Mark coins as selected.
                    for (coin, selected) in &mut self.coins {
                        *selected = selected_coins.contains(&coin.outpoint);
                    }
                }
                // As coin selection was successful, we can assume there is nothing left to select.
                self.amount_left_to_select = Some(Amount::from_sat(0));
                if let Some((i, recipient)) = recipient_with_max {
                    // If there's no change output, any excess must be below the dust threshold
                    // and so the max available for this recipient is 0.
                    let amount = psbt
                        .unsigned_tx
                        .output
                        .iter()
                        .find(|o| {
                            o.script_pubkey == max_address.clone().assume_checked().script_pubkey()
                        })
                        .map(|change_output| change_output.value.to_btc())
                        .unwrap_or(0.0)
                        .to_string();
                    recipient.update(
                        self.network,
                        view::CreateSpendMessage::RecipientEdited(i, "amount", amount),
                    );
                }
            }
            Ok(CreateSpendResult::InsufficientFunds { missing }) => handle_max_under_dust(
                &mut self.fee_amount,
                self.is_user_coin_selection,
                self.recovery_timelock.is_none(),
                &mut self.coins,
                recipient_with_max,
                &mut self.amount_left_to_select,
                &mut self.warning,
                Some(missing),
                total_recipients,
                self.network,
            ),
            Err(e) => {
                self.warning = Some(e.into());
                self.fee_amount = None;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_max_under_dust(
    fee_amount: &mut Option<Amount>,
    is_user_coin_selection: bool,
    recovery_timelock_none: bool,
    coins: &mut [(Coin, bool)],
    recipient_with_max: Option<(usize, &mut Recipient)>,
    amount_left_to_select: &mut Option<Amount>,
    warning: &mut Option<Error>,
    missing: Option<u64>,
    total_recipients: usize,
    network: Network,
) {
    *fee_amount = None;
    // Talia: the screen shows why it cannot continue (dust warning or amount left to
    // select), so an older error banner is out of date in both cases.
    *warning = None;
    let missing = missing.unwrap_or(DUST_OUTPUT_SATS);
    let mut selected_coins = 0;
    // To be sure, we exclude recovery transactions here, although they
    // can't currently reach this part of code.
    if !is_user_coin_selection && recovery_timelock_none {
        // The missing amount is based on all candidates for coin selection
        // being used, which are all owned coins.
        coins.iter_mut().for_each(|(coin, selected)| {
            *selected = coin_is_owned(coin);
            if *selected {
                selected_coins += 1;
            }
        })
    }
    let all_selected = selected_coins == coins.len();
    if let Some((i, recipient)) = recipient_with_max {
        *amount_left_to_select = None;
        // In this case an output has MAX selected, but the available amount
        // is lower than the dust limit.
        recipient.dust_warning = Some(if all_selected {
            DustWarning::AddFunds
        } else {
            DustWarning::SelectMoreCoins
        });
        let amount = String::new();
        recipient.update(
            network,
            view::CreateSpendMessage::RecipientEdited(i, "amount", amount),
        );
        *amount_left_to_select = None;
        if total_recipients > 1 {
            recipient.estimated_max = None;
        } else if missing > DUST_OUTPUT_SATS {
            // NOTE: Not reachable in theory
        } else {
            recipient.estimated_max = Some(Amount::from_sat(DUST_OUTPUT_SATS - missing));
        }
    } else {
        *amount_left_to_select = Some(Amount::from_sat(missing));
    }
}

impl Step for DefineSpend {
    fn page(&self) -> usize {
        self.page as usize
    }

    fn set_used(&mut self, used: &UsedAddresses) {
        self.used.extend(used);
        self.refuse_used_recipients();
        self.check_valid();
    }

    fn load(&mut self, coins: &[Coin], tip_height: i32, draft: &TransactionDraft) {
        self.tip_height = tip_height as u32;
        match (self.recovery_timelock, draft.recovery_timelock) {
            (Some(old_tl), Some(new_tl)) => {
                if old_tl != new_tl {
                    // If the timelock has changed, reinitialise this step.
                    let mut new = Self::new(
                        self.network,
                        self.wallet.clone(),
                        coins,
                        tip_height as u32,
                        Some(new_tl),
                        self.is_first_step,
                    );
                    std::mem::swap(&mut new.used, &mut self.used);
                    *self = new;
                    return;
                } else {
                    // If the timelock has not changed, we keep the existing coins selection if it has already been edited
                    // by the user or otherwise if the form values are valid. The form values being valid means a redraft has
                    // been performed and so we keep the currently selected coins in order that the recipient amount displayed
                    // matches the selection.
                    let selected = (self.is_user_coin_selection
                        || self.form_values_are_valid(true))
                    .then_some(
                        self.coins
                            .iter()
                            .filter_map(|(coin, sel)| sel.then_some(coin.outpoint))
                            .collect(),
                    );
                    self.coins = filter_coins(coins, self.recovery_timelock, tip_height, selected);
                }
            }
            _ => {
                // We don't handle the case of a recovery timelock being added or removed:
                // A spend is either primary or recovery and cannot change from one to the other.
            }
        }
        self.check_valid();
    }

    fn update(
        &mut self,
        daemon: Arc<dyn Daemon + Sync + Send>,
        cache: &Cache,
        message: Message,
    ) -> Task<Message> {
        // Talia: the scanner window on Send (decided 2026-11-30).
        if matches!(
            message,
            Message::TaliaSendScan(_) | Message::View(view::Message::TaliaSendScan(_))
        ) {
            use crate::app::talia_send_scan::Outcome;
            let Some(scan) = self.scan.as_mut() else {
                return Task::none();
            };
            let index = scan.index;
            return match scan.update(message) {
                Outcome::Stay(task) => task,
                Outcome::Closed => {
                    self.scan = None;
                    Task::none()
                }
                Outcome::Read(payment) => {
                    self.scan = None;
                    self.fill_recipient(index, payment)
                }
            };
        }
        match message {
            Message::View(view::Message::CreateSpend(msg)) => {
                match msg {
                    view::CreateSpendMessage::ScanAddress(index) => {
                        if self.scan.is_none() && index < self.recipients.len() {
                            let (scan, task) = crate::app::talia_send_scan::SendScan::open(index);
                            self.scan = Some(scan);
                            return task;
                        }
                    }
                    // Talia: Paste on the address field (decided 2026-11-30).
                    view::CreateSpendMessage::PasteAddress(index) => {
                        return iced::clipboard::read().map(move |text| {
                            Message::View(view::Message::CreateSpend(
                                view::CreateSpendMessage::AddressPasted(index, text),
                            ))
                        });
                    }
                    view::CreateSpendMessage::AddressTyped(index) => {
                        if let Some(recipient) = self.recipients.get_mut(index) {
                            if recipient.address.value.is_empty() {
                                recipient.address = crate::app::talia_send_scan::typed_address();
                            }
                        }
                    }
                    view::CreateSpendMessage::AddressPasted(index, text) => {
                        let payment = text
                            .as_deref()
                            .and_then(crate::app::talia_send_scan::read_pasted);
                        if let Some(payment) = payment {
                            return self.fill_recipient(index, payment);
                        }
                    }
                    view::CreateSpendMessage::TxLabelEdited(label) => {
                        self.tx_label.valid =
                            crate::app::state::label::is_valid_label_value(&label);
                        self.tx_label.value = label;
                    }
                    view::CreateSpendMessage::Clear => {
                        let mut new = self.cleared(
                            self.recovery_timelock,
                            self.coins
                                .iter()
                                .map(|(c, _)| c.clone())
                                .collect::<Vec<ListCoinsEntry>>()
                                .as_slice(),
                        );
                        std::mem::swap(&mut new.used, &mut self.used);
                        *self = new;
                        return Task::none();
                    }
                    // Talia: the page starts at its top, wherever the other
                    // one was scrolled to (decided 2026-12-28).
                    view::CreateSpendMessage::ShowPage(page) => {
                        self.page = page;
                        return iced::widget::operation::snap_to(
                            view::DASHBOARD_SCROLLABLE,
                            iced::widget::operation::RelativeOffset::START,
                        );
                    }
                    view::CreateSpendMessage::ToggleCoinControl => {
                        self.coin_control_open = !self.coin_control_open;
                        return Task::none();
                    }
                    view::CreateSpendMessage::AddRecipient => {
                        self.recipients.push(Recipient::default());
                    }
                    view::CreateSpendMessage::DeleteRecipient(i) => {
                        self.recipients.remove(i);
                        if self.recipients.len() < 2 {
                            self.tx_label.valid = true;
                            self.tx_label.value = "".to_string();
                        }
                        if let Some(j) = self.send_max_to_recipient {
                            match j.cmp(&i) {
                                Ordering::Equal => {
                                    self.send_max_to_recipient = None;
                                }
                                Ordering::Greater => {
                                    self.send_max_to_recipient = Some(
                                        j.checked_sub(1)
                                            .expect("j must be greater than 0 in this case"),
                                    );
                                }
                                _ => {}
                            }
                        }
                    }
                    view::CreateSpendMessage::SelfTransfer => {
                        self.recipients.clear();
                        self.send_max_to_recipient = None;
                        self.tx_label.valid = true;
                        self.tx_label.value = String::new();
                    }
                    view::CreateSpendMessage::RecipientEdited(i, _, _)
                    | view::CreateSpendMessage::RecipientFiatAmountEdited(i, _, _) => {
                        // Talia: a figure typed while "Use all" is on turns
                        // it off, as on the iPhone (decided 2026-11-30). A
                        // recovery always sends everything.
                        let is_amount = !matches!(
                            msg,
                            view::CreateSpendMessage::RecipientEdited(_, "address" | "label", _)
                        );
                        if is_amount
                            && self.send_max_to_recipient == Some(i)
                            && self.recovery_timelock.is_none()
                        {
                            self.send_max_to_recipient = None;
                            if let Some(recipient) = self.recipients.get_mut(i) {
                                recipient.dust_warning = None;
                                recipient.estimated_max = None;
                            }
                        }
                        // Talia: a figure stays in the unit it was typed in,
                        // even if the price comes in later (decided
                        // 2026-11-30).
                        if is_amount {
                            let has_fiat = fiat_converter_for_wallet(&self.wallet, cache).is_some();
                            let recipient = self.recipients.get_mut(i).unwrap();
                            recipient.unit = Some(recipient.shown_unit(has_fiat));
                        }
                        let recipient = self.recipients.get_mut(i).unwrap();
                        recipient.update(cache.network, msg);
                        // Talia: never a used address of the vault (decided
                        // 2026-12-07).
                        self.used.refuse(&mut recipient.address);
                    }
                    view::CreateSpendMessage::SwapAmountUnit(i) => {
                        let has_fiat = fiat_converter_for_wallet(&self.wallet, cache).is_some();
                        if let Some(recipient) = self.recipients.get_mut(i) {
                            recipient.swap_unit(has_fiat);
                        }
                    }
                    view::CreateSpendMessage::ShowAmountInBtc(i) => {
                        if let Some(recipient) = self.recipients.get_mut(i) {
                            recipient.unit = Some(AmountUnit::Btc);
                        }
                    }
                    view::CreateSpendMessage::FeerateEdited(s) => {
                        if let Ok(value) = s.parse::<u64>() {
                            self.feerate.value = s;
                            self.feerate.valid = (MIN_FEERATE_VB..=MAX_FEERATE_VB).contains(&value);
                        } else if s.is_empty() {
                            self.feerate.value = "".to_string();
                            self.feerate.valid = true;
                        } else {
                            // Talia: the engine takes whole sats per vbyte
                            // only. What was typed stays, red, with the
                            // line saying so (decided 2026-12-01): "1.5"
                            // showed the old "1" in red.
                            self.feerate.value = s;
                            self.feerate.valid = false;
                        }
                        self.warning = None;
                    }
                    view::CreateSpendMessage::FeeModeManual => {
                        self.fee_mode = FeeMode::Manual;
                        self.warning = None;
                    }
                    view::CreateSpendMessage::FeeModeSmart => {
                        self.fee_mode = FeeMode::Smart(FeeLevel::Medium);
                        self.warning = None;
                    }
                    view::CreateSpendMessage::SelectFeeLevel(level) => {
                        self.fee_mode = FeeMode::Smart(level);
                        self.warning = None;
                    }
                    view::CreateSpendMessage::Generate => {
                        let inputs: Vec<OutPoint> = self
                            .coins
                            .iter()
                            .filter_map(
                                |(coin, selected)| {
                                    if *selected {
                                        Some(coin.outpoint)
                                    } else {
                                        None
                                    }
                                },
                            )
                            .collect();
                        let mut outputs: HashMap<Address<address::NetworkUnchecked>, u64> =
                            HashMap::new();
                        let feerate_vb = self.feerate.value.parse::<u64>().unwrap_or(0);
                        self.warning = None;
                        // Talia: the last check before the transaction is
                        // made, on every used address the daemon knows: a
                        // used address of the vault is never paid (decided
                        // 2026-12-07). It fails closed: no list, no
                        // transaction.
                        let used = used_addresses::load(daemon.clone());
                        if let Some(reco_tl) = self.recovery_timelock {
                            let recovery_address = Address::from_str(
                                &self
                                    .recipients
                                    .first()
                                    .expect("recovery spend has a recipient")
                                    .address
                                    .value,
                            )
                            .expect("Checked before");
                            return Task::perform(
                                async move {
                                    refuse_paying_used(
                                        used.await?,
                                        [recovery_address.assume_checked_ref()],
                                    )?;
                                    daemon
                                        .create_recovery(
                                            recovery_address,
                                            &inputs,
                                            feerate_vb,
                                            Some(reco_tl),
                                        )
                                        .await
                                        .map_err(|e| e.into())
                                },
                                Message::Psbt,
                            );
                        } else {
                            for recipient in &self.recipients {
                                let address = Address::from_str(&recipient.address.value)
                                    .expect("Checked before");
                                outputs
                                    .insert(address, recipient.amount().expect("Checked before"));
                            }
                            return Task::perform(
                                async move {
                                    refuse_paying_used(
                                        used.await?,
                                        outputs.keys().map(|a| a.assume_checked_ref()),
                                    )?;
                                    daemon
                                        .create_spend_tx(&inputs, &outputs, feerate_vb, None)
                                        .await
                                        .map_err(|e| e.into())
                                        .and_then(|res| match res {
                                            CreateSpendResult::Success { psbt, warnings } => {
                                                // The daemon returns these already worded, so
                                                // they pass through untranslated.
                                                Ok((
                                                    psbt,
                                                    warnings
                                                        .into_iter()
                                                        .map(CreateRecoveryWarning::String)
                                                        .collect(),
                                                ))
                                            }
                                            CreateSpendResult::InsufficientFunds { missing } => {
                                                Err(SpendCreationError::CoinSelection(
                                                    liana::spend::InsufficientFunds { missing },
                                                )
                                                .into())
                                            }
                                        })
                                },
                                Message::Psbt,
                            );
                        }
                    }
                    view::CreateSpendMessage::SelectCoin(i) => {
                        if let Some(coin) = self.coins.get_mut(i) {
                            coin.1 = !coin.1;
                            // Once user edits selection, auto-selection can no longer be used.
                            self.is_user_coin_selection = true;
                        }
                    }
                    view::CreateSpendMessage::SendMaxToRecipient(i) => {
                        if let Some(recipient) = self.recipients.get_mut(i) {
                            if self.send_max_to_recipient == Some(i) {
                                // If already set to this recipient, then unset it.
                                self.send_max_to_recipient = None;
                                recipient.dust_warning = None;
                                recipient.estimated_max = None;
                            } else {
                                // Either it's set to some other recipient or not at all.
                                self.send_max_to_recipient = Some(i);
                            };
                        }
                    }
                    _ => {}
                }

                self.apply_fee_preset(cache);

                // Attempt to select coins automatically if:
                // - all form values have been added and validated
                // - not a self-send
                // - user has not yet selected coins manually
                self.redraft(daemon);
                self.check_valid();
            }
            Message::Psbt(res) => match res {
                Ok(psbt) => {
                    self.generated = Some(psbt);
                    // Talia: the transaction's screen opens and saves it
                    // (app/talia_autosave).
                    return Task::perform(async {}, |_| Message::View(view::Message::Next));
                }
                Err(e) => self.warning = Some(e),
            },
            Message::Labels(res) => match res {
                Ok(labels) => {
                    self.coins_labels = labels;
                }
                Err(e) => self.warning = Some(e),
            },
            Message::CoinsTipHeight(res_coins, res_tip) => match (res_coins, res_tip) {
                (Ok(coins), Ok(tip)) => {
                    self.tip_height = tip as u32;
                    // If it's a recovery spend and user has never edited the selection, then we won't pass
                    // any selection and will let `filter_coins` select all by default.
                    let selected = (self.recovery_timelock.is_none()
                        || self.is_user_coin_selection)
                        .then_some(HashSet::from_iter(self.coins.iter().filter_map(
                            |(c, selected)| {
                                if *selected {
                                    Some(c.outpoint)
                                } else {
                                    None
                                }
                            },
                        )));
                    self.coins = filter_coins(&coins, self.recovery_timelock, tip, selected);
                    self.sort_coins(tip as u32);
                    // In case some selected coins are not spendable anymore and
                    // new coins make more sense to be selected. A redraft is triggered
                    // if all forms are valid (checked in the redraft method)
                    self.redraft(daemon);
                    self.check_valid();
                }
                (Err(e), _) | (Ok(_), Err(e)) => self.warning = Some(e),
            },
            // Talia: presets that arrive (or change) while the screen is open fill the
            // feerate box at once, without waiting for the next edit.
            Message::FeePresetsUpdated => {
                if self.apply_fee_preset(cache) {
                    self.redraft(daemon);
                    self.check_valid();
                }
            }
            _ => {}
        };
        Task::none()
    }

    fn apply(&self, draft: &mut TransactionDraft) {
        draft.inputs = self
            .coins
            .iter()
            .filter_map(|(coin, selected)| if *selected { Some(coin) } else { None })
            .cloned()
            .collect();
        if let Some((psbt, _)) = &self.generated {
            draft.labels.clone_from(&self.coins_labels);
            for (i, output) in psbt.unsigned_tx.output.iter().enumerate() {
                if let Some(label) = self
                    .recipients
                    .iter()
                    .find(|recipient| {
                        !recipient.label.value.is_empty()
                            && Address::from_str(&recipient.address.value)
                                .unwrap()
                                .assume_checked()
                                .matches_script_pubkey(&output.script_pubkey)
                            && output.value.to_sat() == recipient.amount().unwrap()
                    })
                    .map(|recipient| recipient.label.value.to_string())
                {
                    draft.labels.insert(
                        OutPoint {
                            txid: psbt.unsigned_tx.compute_txid(),
                            vout: i as u32,
                        }
                        .to_string(),
                        label,
                    );
                }
            }
        }
        draft.recipients.clone_from(&self.recipients);
        // Talia: "Use all" is kept with the payment, so a later layer's
        // rebuild changes only its amount (decided 2026-12-01).
        draft.send_all_to = self
            .send_max_to_recipient
            .and_then(|i| self.recipients.get(i))
            .and_then(|recipient| Address::from_str(&recipient.address.value).ok());
        // An empty note is no note: nothing is written for it.
        draft.tx_label = (self.needs_tx_label() && !self.tx_label.value.is_empty())
            .then(|| self.tx_label.value.clone());
        draft.generated.clone_from(&self.generated);
    }

    fn view<'a>(&'a self, cache: &'a Cache) -> Element<'a, view::Message> {
        let converter = fiat_converter_for_wallet(&self.wallet, cache);
        let max_under_dust = self
            .recipients
            .iter()
            .any(|r| r.estimated_max.is_some() || r.dust_warning.is_some());
        let content = view::spend::create_spend_tx(
            cache,
            converter.as_ref(),
            &self.recipients,
            self.send_max_to_recipient,
            self.is_duplicate,
            self.timelock(),
            self.recovery_timelock,
            &self.coins,
            &self.coins_labels,
            self.needs_tx_label().then_some(&self.tx_label),
            self.amount_left_to_select.as_ref(),
            &self.feerate,
            self.fee_mode,
            self.fee_amount.as_ref(),
            self.warning.as_ref(),
            self.is_first_step,
            max_under_dust,
            view::spend::SendExtras {
                page: self.page,
                vault_name: self
                    .wallet
                    .alias
                    .clone()
                    .filter(|alias| !alias.trim().is_empty()),
                use_all_amount: self.use_all_amount(),
                coins_chosen: self
                    .is_user_coin_selection
                    .then(|| self.coins.iter().filter(|(_, selected)| *selected).count()),
                coin_control_open: self.coin_control_open,
                typical_vsize: self.typical_vsize(),
                coins_left: self.coins_left(),
            },
        );
        match &self.scan {
            Some(scan) => scan.view(content),
            None => content,
        }
    }

    fn subscription(&self) -> Subscription<Message> {
        match &self.scan {
            Some(scan) => scan.subscription(),
            None => Subscription::none(),
        }
    }

    fn reload_wallet(&mut self, wallet: Arc<Wallet>) {
        self.wallet = wallet;
    }
}

/// Talia: a BTC amount as it was pasted, read as the field reads a typed
/// one (decided 2026-12-01): every space dropped, a no-break space too, and
/// a comma read as the point.
fn pasted_amount(pasted: &str) -> String {
    pasted
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| if c == ',' { '.' } else { c })
        .collect()
}

/// Talia: Send's last check: no transaction pays a used address of the vault
/// (decided 2026-12-07).
fn refuse_paying_used<'a>(
    used: UsedAddresses,
    addresses: impl IntoIterator<Item = &'a Address>,
) -> Result<(), Error> {
    if addresses.into_iter().any(|address| used.contains(address)) {
        return Err(Error::Message(crate::t!("talia-address-used")));
    }
    Ok(())
}

#[derive(Debug, Default, Clone)]
pub struct Recipient {
    pub label: form::Value<String>,
    pub address: form::Value<String>,
    pub amount: form::Value<String>,
    pub estimated_max: Option<Amount>,
    // This is only `Some` if the user has entered a fiat amount directly.
    pub fiat_amount: Option<form::Value<String>>,
    pub fiat_converter: Option<view::FiatAmountConverter>,
    pub is_recovery: bool,
    pub dust_warning: Option<DustWarning>,
    /// Talia: the unit the amount card shows (decided 2026-11-30). None
    /// until the client picks one or types a figure: money when the vault
    /// shows money, BTC otherwise.
    pub unit: Option<AmountUnit>,
}

impl Recipient {
    fn new(is_recovery: bool) -> Self {
        Self {
            is_recovery,
            ..Default::default()
        }
    }

    /// Talia: the unit the amount card shows: BTC when the vault shows BTC
    /// only (or has no price yet), else the one picked, money first
    /// (decided 2026-11-30).
    pub fn shown_unit(&self, has_fiat: bool) -> AmountUnit {
        if has_fiat {
            self.unit.unwrap_or_default()
        } else {
            AmountUnit::Btc
        }
    }

    /// Talia: ⇅ on the amount chip (decided 2026-11-30). Both figures are
    /// kept in step as they are typed, so nothing is converted here: the
    /// BTC amount stays exactly what it was, and a figure typed in money
    /// shows again as typed.
    fn swap_unit(&mut self, has_fiat: bool) {
        if has_fiat {
            self.unit = Some(self.shown_unit(true).other());
        }
    }

    fn amount(&self) -> Result<u64, Error> {
        if self.amount.value.is_empty() {
            return Err(Error::Unexpected("Amount should be non-zero".to_string()));
        }

        let amount = Amount::from_str_in(&self.amount.value, Denomination::Bitcoin)
            .map_err(|_| Error::Unexpected("cannot parse output amount".to_string()))?;

        if amount.to_sat() == 0 {
            return Err(Error::Unexpected("Amount should be non-zero".to_string()));
        }

        if amount.to_sat() < DUST_OUTPUT_SATS {
            return Err(Error::Unexpected("Amount should be non-zero".to_string()));
        }

        if let Ok(address) = Address::from_str(&self.address.value) {
            if amount <= address.assume_checked().script_pubkey().minimal_non_dust() {
                return Err(Error::Unexpected(
                    "Amount must be superior to script dust value".to_string(),
                ));
            }
        }

        Ok(amount.to_sat())
    }

    fn address_valid(&self) -> bool {
        !self.address.value.is_empty() && self.address.valid
    }

    /// Talia: the note is optional, as on the iPhone (decided 2026-11-30). A
    /// note is the vault's own bookkeeping and no part of the payment, so an
    /// empty one never holds a payment back; one over the length limit does.
    fn valid(&self) -> bool {
        self.address_valid()
            && !self.amount.value.is_empty()
            && self.amount.valid
            && self.label.valid
    }

    fn update(&mut self, network: Network, message: view::CreateSpendMessage) {
        match message {
            view::CreateSpendMessage::RecipientEdited(_, "address", address) => {
                // A pasted or picked address replaces "paste instead".
                self.address.warning = None;
                self.address.value = address;
                if let Ok(address) = Address::from_str(&self.address.value) {
                    self.address.valid = address.is_valid_for_network(network);
                    if !self.amount.value.is_empty() {
                        self.amount.valid = self.amount().is_ok();
                    }
                } else if self.address.value.is_empty() {
                    // Make the error disappear if we deleted the invalid address
                    self.address.valid = true;
                } else {
                    self.address.valid = false;
                }
            }
            view::CreateSpendMessage::RecipientFiatAmountEdited(_, fiat_amt_str, converter) => {
                // Talia: digits and one point, a comma read as the point, as
                // the iPhone's field takes them (decided 2026-11-30). A pasted
                // amount can have its thousands signs (decided 2026-12-28).
                let Some(fiat_amt_str) = liana_ui::component::amount::read_money(&fiat_amt_str)
                else {
                    return;
                };
                if fiat_amt_str
                    .chars()
                    .any(|c| !c.is_ascii_digit() && c != '.')
                    || fiat_amt_str.matches('.').count() > 1
                {
                    return;
                }
                self.amount.warning = None; // Clear any warning on the BTC amount as it is no longer the last edited field.
                self.fiat_converter = Some(converter);
                if fiat_amt_str.is_empty() {
                    self.fiat_amount = Some(form::Value::default());
                    self.amount = form::Value::default(); // reset the BTC amount to be consistent
                    return;
                }
                // Don't allow more than currency's decimal places for fiat amounts.
                if fiat_amt_str
                    .split_once(".")
                    .filter(|(_, decimals)| {
                        converter.currency().decimals() == 0
                            || decimals.len() > converter.currency().decimals()
                    })
                    .is_some()
                {
                    return;
                }
                let Ok(fiat_amount) = FiatAmount::from_str_in(&fiat_amt_str, converter.currency())
                else {
                    // We don't save the invalid fiat amount.
                    return;
                };
                match converter.convert_to_btc(&fiat_amount) {
                    Ok(btc_amount) => {
                        // Update both BTC and fiat amounts.
                        self.amount.value = btc_amount.to_btc().to_string();
                        self.amount.valid = self.amount().is_ok();
                        self.fiat_amount = Some(form::Value {
                            value: fiat_amt_str,
                            valid: true,
                            warning: None,
                        });
                    }
                    Err(e) => {
                        // Probably the BTC amount is too large.
                        tracing::debug!("Could not convert fiat to BTC: {e}");
                        self.fiat_amount = Some(form::Value {
                            value: fiat_amt_str,
                            valid: false,
                            warning: Some(crate::t!("spend-could-not-convert-btc")),
                        });
                    }
                }
            }
            view::CreateSpendMessage::RecipientEdited(_, "amount", amount) => {
                self.fiat_amount = None; // Clear any fiat amount to indicate BTC amount is now primary.
                self.fiat_converter = None;
                self.amount.warning = None;
                // Talia: a pasted amount is read as a typed one (decided
                // 2026-12-01): spaces are dropped, a comma is the point.
                // "0,5" or " 0.5 " pasted read "invalid amount".
                let amount = pasted_amount(&amount);

                // If a float has been passed with more than 8 decimal places, and truncating it
                // to 8 decimal places would result in a valid BTC amount, we truncate it and show a warning.
                // This can only happen if the user pastes an amount, as the input only allows up to 8 decimal places.
                // Otherwise, keep the full string value.
                self.amount.value = f64::from_str(&amount)
                    .ok()
                    .and_then(|_| amount.split_once('.'))
                    .filter(|(_, fraction)| fraction.len() > 8)
                    .map(|(integer, fraction)| format!("{}.{}", integer, &fraction[..8]))
                    .filter(|truncated| {
                        Amount::from_str_in(truncated, Denomination::Bitcoin).is_ok()
                    })
                    .inspect(|_| {
                        self.amount.warning = Some(crate::t!("spend-amount-truncated"));
                    })
                    .unwrap_or(amount);

                if !self.amount.value.is_empty() {
                    self.amount.valid = self.amount().is_ok();
                } else {
                    // Make the error disappear if we deleted the invalid amount
                    self.amount.valid = true;
                }
            }
            view::CreateSpendMessage::RecipientEdited(_, "label", label) => {
                self.label.valid = super::super::label::is_valid_label_value(&label);
                self.label.value = label;
            }
            _ => {}
        };
    }

    #[allow(clippy::too_many_arguments)]
    pub fn view<'a>(
        &'a self,
        i: usize,
        is_max_selected: bool,
        fiat_converter: Option<&view::FiatAmountConverter>,
        can_delete: bool,
        title: String,
        from: Option<String>,
        use_all_amount: Option<Amount>,
        coins_left: Option<Amount>,
    ) -> Element<'a, view::CreateSpendMessage> {
        let mut fiat_form_value = self.fiat_amount.as_ref();

        // If we have a fiat converter, check if it has changed since the last time we set
        // the fiat amount. If it has changed, we may need to update the fiat amount
        // depending on whether the currency or price has changed.
        if let (Some(current_conv), Some(prev_conv)) =
            (fiat_converter, self.fiat_converter.as_ref())
        {
            if current_conv.currency() != prev_conv.currency() {
                fiat_form_value = None; // convert any BTC amount to fiat in the new currency
            } else if current_conv.price_per_btc() != prev_conv.price_per_btc() {
                // If the fiat amount is not valid, keep it as is so the user can correct it.
                // Else, convert any BTC amount to fiat at the new price.
                if self.fiat_amount.as_ref().is_some_and(|fa| fa.valid) {
                    fiat_form_value = None;
                }
            }
        }

        view::spend::recipient_view(
            i,
            &self.address,
            &self.amount,
            fiat_form_value,
            fiat_converter,
            self.shown_unit(fiat_converter.is_some()),
            &self.label,
            is_max_selected,
            self.is_recovery,
            can_delete,
            self.dust_warning,
            self.estimated_max,
            title,
            from,
            use_all_amount,
            coins_left,
        )
    }
}

pub struct SaveSpend {
    wallet: Arc<Wallet>,
    spend: Option<(psbt::PsbtState, Vec<CreateRecoveryWarning>)>,
    curve: secp256k1::Secp256k1<secp256k1::VerifyOnly>,
    /// Talia: the client left Send since `spend` was built: its draft is his
    /// now, in Drafts, and the next build never replaces it
    /// (app/talia_autosave).
    attempt_over: bool,
}

impl SaveSpend {
    pub fn new(wallet: Arc<Wallet>) -> Self {
        Self {
            wallet,
            spend: None,
            curve: secp256k1::Secp256k1::verification_only(),
            attempt_over: false,
        }
    }
}

impl Step for SaveSpend {
    fn load(&mut self, _coins: &[Coin], tip_height: i32, draft: &TransactionDraft) {
        let (psbt, warnings) = draft.generated.clone().unwrap();
        let status = spend_status_from_coins(
            &psbt,
            &draft.inputs,
            &self.wallet.main_descriptor,
            tip_height,
        );
        let mut tx = SpendTx::new_with_status(
            None,
            psbt,
            draft.inputs.clone(),
            status,
            &self.wallet.main_descriptor,
            &self.curve,
            draft.network,
        );
        tx.labels.clone_from(&draft.labels);

        if let Some(label) = &draft.tx_label {
            let txid = tx.psbt.unsigned_tx.compute_txid();
            tx.labels.insert(txid.to_string(), label.clone());
            // A single input change inherits the label of its coin.
            if tx.is_send_to_self() && tx.psbt.unsigned_tx.input.len() > 1 {
                for index in tx.change_address_indexes() {
                    tx.labels
                        .insert(OutPoint::new(txid, index as u32).to_string(), label.clone());
                }
            }
        }

        // Talia: one attempt, one draft (app/talia_autosave): the draft this
        // attempt saved before is replaced once this one is saved.
        let replaces = self
            .spend
            .as_ref()
            .filter(|_| !self.attempt_over)
            .and_then(|(old, _)| old.draft_to_replace());
        self.attempt_over = false;
        let mut state = psbt::PsbtState::new(self.wallet.clone(), tx, false);
        state.autosave.replaces = replaces;
        state.send_all_to.clone_from(&draft.send_all_to);
        self.spend = Some((state, warnings));
    }

    fn reload_wallet(&mut self, wallet: Arc<Wallet>) {
        self.wallet = wallet;
    }

    fn interrupt(&mut self) {
        if let Some((psbt_state, _)) = &mut self.spend {
            psbt_state.interrupt()
        }
    }

    fn end_attempt(&mut self) {
        self.attempt_over = true;
    }

    /// Talia: the Sent page is a page of its own (decided 2026-12-30).
    fn page(&self) -> usize {
        usize::from(
            self.spend
                .as_ref()
                .is_some_and(|(psbt, _)| psbt.sent.is_some()),
        )
    }

    /// Talia: not while the draft saves itself, nor while "Use this layer"
    /// builds the payment again (decided 2026-12-01): the rebuild saves a
    /// new draft and deletes this one, and its answer went to the Send form
    /// and was lost, leaving a draft the client never saw.
    fn holds_back(&self) -> bool {
        self.spend
            .as_ref()
            .is_some_and(|(psbt, _)| psbt.layer_busy.is_some() || psbt.autosave.saving())
    }

    fn subscription(&self) -> Subscription<Message> {
        if let Some((psbt_state, _)) = &self.spend {
            psbt_state.subscription()
        } else {
            Subscription::none()
        }
    }

    fn update(
        &mut self,
        daemon: Arc<dyn Daemon + Sync + Send>,
        cache: &Cache,
        message: Message,
    ) -> Task<Message> {
        if let Some((psbt_state, _)) = &mut self.spend {
            // Talia: the payment saves itself as its screen opens
            // (app/talia_autosave, decided 2026-11-30).
            if matches!(message, Message::View(view::Message::Next))
                && psbt_state.autosave.status.is_none()
            {
                return psbt_state.autosave(daemon);
            }
            psbt_state.update(daemon, cache, message)
        } else {
            Task::none()
        }
    }

    fn view<'a>(&'a self, cache: &'a Cache) -> Element<'a, view::Message> {
        let (psbt_state, warnings) = self.spend.as_ref().unwrap();
        let menu = view::spend::menu_of(&psbt_state.tx, psbt_state.rebuilt_for_layer);
        if let Some(sent) = psbt_state.sent_view(menu, cache) {
            return sent;
        }
        let content = view::spend::spend_view(
            cache,
            &psbt_state.tx,
            warnings,
            psbt_state.saved,
            &psbt_state.desc_policy,
            &psbt_state.wallet.keys_aliases,
            psbt_state.kept(),
            psbt_state.labels_edited.cache(),
            if let Some(psbt::PsbtModal::Sign(m)) = &psbt_state.modal {
                m.is_signing()
            } else {
                false
            },
            psbt_state.warning.as_ref(),
            fiat_converter_for_wallet(&psbt_state.wallet, cache),
            psbt_state.talia_cosign_offered(),
            psbt_state.talia_layers_card(cache),
            psbt_state.rebuilt_for_layer,
            psbt_state.talia_rescue_offered(),
            psbt_state.autosave.status,
        );
        if let Some(modal) = &psbt_state.modal {
            modal.as_ref().view(content)
        } else {
            content
        }
    }
}

pub struct SelectRecoveryPath {
    wallet: Arc<Wallet>,
    recovery_paths: Vec<RecoveryPath>,
    selected_path: Option<usize>,
    warning: Option<Error>,
    /// Talia: 21st Capital's keys are being fetched again (decided
    /// 2026-12-01).
    fetching: bool,
}

impl SelectRecoveryPath {
    pub fn new(wallet: Arc<Wallet>, coins: &[Coin], tip_height: i32) -> Self {
        Self {
            recovery_paths: recovery_paths(&wallet, coins, tip_height),
            wallet,
            selected_path: None,
            warning: None,
            fetching: false,
        }
    }

    pub fn load_from_coins_and_tip_height(&mut self, coins: &[Coin], tip_height: i32) {
        self.warning = None;
        // Update the available recovery paths, maintaining any selected path.
        let selected_seq = self.selected_path.and_then(|selected| {
            self.recovery_paths
                .get(selected)
                .map(|reco_path| reco_path.sequence)
        });
        self.recovery_paths = recovery_paths(&self.wallet, coins, tip_height);
        self.selected_path = selected_seq.and_then(|seq| {
            self.recovery_paths
                .iter()
                .enumerate()
                .find_map(|(i, path)| (path.sequence == seq).then_some(i))
        });
        self.pick_the_only_one(crate::app::talia_rescue::rescue_keys().as_deref());
    }

    /// Talia: the Rescue Key's layers open for a coin, the ones the page
    /// offers (decided 2026-11-29).
    fn offered(&self, rescue: Option<&[Fingerprint]>) -> Vec<usize> {
        let Some(rescue) = rescue else {
            return Vec::new();
        };
        self.recovery_paths
            .iter()
            .enumerate()
            .filter(|(_, path)| {
                path.number_of_coins > 0
                    && crate::app::talia_rescue::is_rescue_layer(
                        path.origins.iter().map(|(fp, _)| *fp),
                        rescue,
                    )
            })
            .map(|(i, _)| i)
            .collect()
    }

    /// Talia: one layer offered is picked already (decided 2026-12-01):
    /// Next waited for a tick on the only choice there was.
    fn pick_the_only_one(&mut self, rescue: Option<&[Fingerprint]>) {
        if self.selected_path.is_none() {
            if let [only] = self.offered(rescue).as_slice() {
                self.selected_path = Some(*only);
            }
        }
    }
}

impl Step for SelectRecoveryPath {
    fn load(&mut self, coins: &[Coin], tip_height: i32, _draft: &TransactionDraft) {
        self.load_from_coins_and_tip_height(coins, tip_height);
    }

    fn reload_wallet(&mut self, wallet: Arc<Wallet>) {
        self.wallet = wallet;
    }

    /// Talia: our Rescue Key fingerprints, to tell the Rescue Key's layer
    /// apart (decided 2026-11-29).
    fn subscription(&self) -> Subscription<Message> {
        crate::app::talia_cosign::subscription()
    }

    fn view<'a>(&'a self, cache: &'a Cache) -> Element<'a, view::Message> {
        // Talia: the Rescue Key's layer is the only one here; every other
        // later layer is used from Send (decided 2026-11-29).
        let rescue = crate::app::talia_rescue::rescue_keys();
        let keys_of = |path: &RecoveryPath| -> Vec<Fingerprint> {
            path.origins.iter().map(|(fp, _)| *fp).collect()
        };
        let notice = crate::app::talia_rescue::recovery_notice(
            self.recovery_paths
                .iter()
                .map(|path| (keys_of(path), path.number_of_coins > 0)),
            rescue.as_deref(),
        );
        view::recovery::recovery(
            cache,
            self.recovery_paths
                .iter()
                .enumerate()
                .filter_map(|(i, path)| {
                    let rescue_layer = rescue.as_deref().is_some_and(|rescue| {
                        crate::app::talia_rescue::is_rescue_layer(keys_of(path), rescue)
                    });
                    if path.number_of_coins > 0 && rescue_layer {
                        Some(view::recovery::recovery_path_entry(
                            i,
                            path.threshold,
                            &path.origins,
                            path.total_amount,
                            path.number_of_coins,
                            &self.wallet.keys_aliases,
                            self.selected_path == Some(i),
                        ))
                    } else {
                        None
                    }
                })
                .collect(),
            self.selected_path,
            self.warning.as_ref(),
            notice,
            self.fetching,
        )
    }

    fn update(
        &mut self,
        _daemon: Arc<dyn Daemon + Sync + Send>,
        _cache: &Cache,
        message: Message,
    ) -> Task<Message> {
        match message {
            Message::CoinsTipHeight(res_coins, res_tip) => match (res_coins, res_tip) {
                (Ok(coins), Ok(tip)) => {
                    self.load_from_coins_and_tip_height(&coins, tip);
                }
                (Err(e), _) | (Ok(_), Err(e)) => {
                    self.warning = Some(e);
                }
            },
            Message::View(view::Message::CreateSpend(view::CreateSpendMessage::SelectPath(
                index,
            ))) => {
                if Some(index) == self.selected_path {
                    self.selected_path = None;
                } else {
                    self.selected_path = Some(index);
                }
            }
            // Talia: "Try again" when 21st Capital could not be reached: its
            // keys are fetched again, once at a time (decided 2026-12-01).
            Message::View(view::Message::TaliaRescue(
                crate::app::talia_rescue::Action::TryAgain,
            )) => {
                if !self.fetching {
                    self.fetching = true;
                    return Task::perform(crate::app::talia_cosign::fetch_cosigners(), |_| {
                        Message::TaliaCosign(crate::app::talia_cosign::Event::Cosigners)
                    });
                }
            }
            Message::TaliaCosign(crate::app::talia_cosign::Event::Cosigners) => {
                self.fetching = false;
                self.pick_the_only_one(crate::app::talia_rescue::rescue_keys().as_deref());
            }
            _ => {}
        };
        Task::none()
    }

    fn apply(&self, draft: &mut TransactionDraft) {
        if let Some(selected_path) = self.selected_path {
            if let Some(path) = self.recovery_paths.get(selected_path) {
                draft.recovery_timelock = Some(path.sequence);
            }
        }
    }
}

pub struct RecoveryPath {
    threshold: usize,
    sequence: u16,
    origins: Vec<(Fingerprint, HashSet<DerivationPath>)>,
    total_amount: Amount,
    number_of_coins: usize,
}

fn recovery_paths(wallet: &Wallet, coins: &[Coin], tip_height: i32) -> Vec<RecoveryPath> {
    wallet
        .main_descriptor
        .policy()
        .recovery_paths()
        .iter()
        .map(|(&sequence, path)| {
            let (number_of_coins, total_amount) = coins
                .iter()
                .filter(|coin| {
                    coin.block_height.is_some() // only confirmed coins are included in a recovery transaction
                        && coin.spend_info.is_none()
                        && remaining_sequence(coin, tip_height as u32, sequence) <= 1
                })
                .fold(
                    (0, Amount::from_sat(0)),
                    |(number_of_coins, total_amount), coin| {
                        (number_of_coins + 1, total_amount + coin.amount)
                    },
                );

            let (threshold, origins) = path.thresh_origins();
            RecoveryPath {
                total_amount,
                number_of_coins,
                sequence,
                threshold,
                origins: origins.into_iter().collect(),
            }
        })
        .collect()
}

/// Talia: a new payment saves itself (app/talia_autosave).
#[cfg(test)]
#[path = "autosave_tests.rs"]
mod autosave_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        daemon::{client::Lianad, DaemonError, FeerateEstimate},
        utils::mock::Daemon as MockDaemon,
    };

    use liana::descriptors::LianaDescriptor;
    use serde_json::json;

    const DESC: &str = "wsh(or_d(multi(2,[f714c228/48'/1'/0'/2']tpubDEwJnTwfKoMvu8AXXBPydBVWDpzNP5tatjjZ56q4TQioGL7iL9xzTbMoCCQ3tfGihtff7vtR4xsjcRuhZ7HWARVAkGZ1HZcpBhVdou76k7j/<0;1>/*,[2522f23c/48'/1'/0'/2']tpubDEoTU4bDW1EXN1rnLXnRfue1a7DeqjJcs39PkEeLcVXhVKzCnFo9yQX2EeeXJ6kh4hgbz5o9v7YAc1EE97AEJpJbKNmDxE3ZQo4msGPSp2J/<0;1>/*),and_v(v:thresh(1,pkh([f714c228/48'/1'/0'/2']tpubDEwJnTwfKoMvu8AXXBPydBVWDpzNP5tatjjZ56q4TQioGL7iL9xzTbMoCCQ3tfGihtff7vtR4xsjcRuhZ7HWARVAkGZ1HZcpBhVdou76k7j/<2;3>/*),a:pkh([2522f23c/48'/1'/0'/2']tpubDEoTU4bDW1EXN1rnLXnRfue1a7DeqjJcs39PkEeLcVXhVKzCnFo9yQX2EeeXJ6kh4hgbz5o9v7YAc1EE97AEJpJbKNmDxE3ZQo4msGPSp2J/<2;3>/*)),older(65535))))#9s8ekrce";

    fn send_message(msg: view::CreateSpendMessage) -> Message {
        Message::View(view::Message::CreateSpend(msg))
    }

    /// Send asks who and how much, then the fee (decided 2026-12-28). What
    /// was filled in stays while the pages turn; Clear is back on the first
    /// one, and a self-transfer, which pays nobody, has only the second.
    #[test]
    fn send_turns_its_two_pages_and_keeps_the_form() {
        let daemon: Arc<dyn Daemon + Sync + Send> =
            Arc::new(Lianad::new(MockDaemon::new(Vec::new()).run()));
        let wallet = Arc::new(Wallet::new(LianaDescriptor::from_str(DESC).unwrap()));
        let new = || DefineSpend::new(Network::Testnet, wallet.clone(), &[], 1000, None, true);
        let cache = Cache {
            network: Network::Testnet,
            ..Cache::default()
        };
        let mut step = new();
        assert_eq!(step.page, view::SendPage::Payments);
        let send = |step: &mut DefineSpend, msg| {
            let _ = step.update(daemon.clone(), &cache, send_message(msg));
        };
        send(
            &mut step,
            view::CreateSpendMessage::RecipientEdited(0, "amount", "0.25".to_string()),
        );
        let pages = [view::SendPage::Fee, view::SendPage::Payments];
        for page in pages.iter().copied().chain([view::SendPage::Fee]) {
            send(&mut step, view::CreateSpendMessage::ShowPage(page));
            assert_eq!(step.page, page);
            assert_eq!(step.recipients[0].amount.value, "0.25");
        }
        assert_eq!(Step::page(&step), 1);
        send(&mut step, view::CreateSpendMessage::Clear);
        assert_eq!(step.page, view::SendPage::Payments);
        assert_eq!(Step::page(&step), 0);
        assert_eq!(step.recipients[0].amount.value, "");

        assert_eq!(new().self_send().page, view::SendPage::Fee);
    }

    /// Coins picked on Coins: exactly those, all of them until an amount is
    /// entered (decided 2026-12-28).
    #[test]
    fn picked_coins_are_the_ones_sent() {
        let coin = |vout: u32| -> Coin {
            serde_json::from_value(json!({
                "amount": 100_000,
                "outpoint":
                    format!("f7bd1b2a995b689d326e51eb742eb1088c4a8f110d9cb56128fd553acc9f88e5:{vout}"),
                "address": "tb1qjeqflw8e3rn60mc6x6c2ece3ekufv4xeytjtu35hwpctrmgn4w0s3dcxh5",
                "block_height": 900,
                "derivation_index": vout,
                "is_immature": false,
                "is_change": false,
                "is_from_self": false,
            }))
            .unwrap()
        };
        let daemon: Arc<dyn Daemon + Sync + Send> =
            Arc::new(Lianad::new(MockDaemon::new(Vec::new()).run()));
        let wallet = Arc::new(Wallet::new(LianaDescriptor::from_str(DESC).unwrap()));
        let cache = Cache {
            network: Network::Testnet,
            ..Cache::default()
        };
        let coins = [coin(0), coin(1), coin(2)];
        let picked = [coins[2].outpoint, coins[0].outpoint];
        let mut step = DefineSpend::new(Network::Testnet, wallet, &coins, 1000, None, true)
            .with_picked_coins(&picked)
            .with_coins_sorted(1000);
        let selected = |step: &DefineSpend| -> HashSet<OutPoint> {
            let selected = step.coins.iter().filter(|(_, selected)| *selected);
            selected.map(|(coin, _)| coin.outpoint).collect()
        };
        assert_eq!(selected(&step), HashSet::from(picked));
        assert_eq!(step.send_max_to_recipient, Some(0));
        assert_eq!(step.page, view::SendPage::Payments);
        // Before an address is in, the payment shows all they hold.
        assert_eq!(step.coins_left(), Some(Amount::from_sat(200_000)));

        let _ = step.update(
            daemon,
            &cache,
            send_message(view::CreateSpendMessage::RecipientEdited(
                0,
                "amount",
                "0.0005".to_string(),
            )),
        );
        assert_eq!(selected(&step), HashSet::from(picked));
    }

    /// "Use all" before there is an address (decided 2026-12-28): all the
    /// coins hold, less the other payments, and still no payment to go on
    /// with.
    #[test]
    fn use_all_shows_the_coins_before_an_address() {
        let daemon: Arc<dyn Daemon + Sync + Send> =
            Arc::new(Lianad::new(MockDaemon::new(Vec::new()).run()));
        let wallet = Arc::new(Wallet::new(LianaDescriptor::from_str(DESC).unwrap()));
        let cache = Cache {
            network: Network::Testnet,
            ..Cache::default()
        };
        let mut step = DefineSpend::new(
            Network::Testnet,
            wallet,
            &[confirmed_coin()],
            1000,
            None,
            true,
        );
        let say = |step: &mut DefineSpend, msg| {
            let _ = step.update(daemon.clone(), &cache, send_message(msg));
        };
        let all = Amount::from_sat(22_570_000);
        say(&mut step, view::CreateSpendMessage::SendMaxToRecipient(0));
        assert_eq!(step.coins_left(), Some(all));
        // The sum is only shown: nothing is entered, and nothing is valid.
        assert!(step.recipients[0].amount.value.is_empty());
        assert!(!step.is_valid);
        // Another payment's amount is not in it; one still empty is.
        say(&mut step, view::CreateSpendMessage::AddRecipient);
        assert_eq!(step.coins_left(), Some(all));
        let other = |amount: &str| {
            view::CreateSpendMessage::RecipientEdited(1, "amount", amount.to_string())
        };
        say(&mut step, other("0.1"));
        assert_eq!(step.coins_left(), Some(Amount::from_sat(12_570_000)));
        // More than there is: nothing is left, and no figure is made up.
        say(&mut step, other("5"));
        assert_eq!(step.coins_left(), None);
        // The only coin taken away by hand: nothing to show.
        say(&mut step, other("0.1"));
        step.coins[0].1 = true;
        say(&mut step, view::CreateSpendMessage::SelectCoin(0));
        assert_eq!(step.coins_left(), None);
    }

    /// An address is pasted, never typed (decided 2026-11-30): the field
    /// keeps nothing typed and says to paste; a paste then takes its place.
    #[test]
    fn a_typed_address_is_refused_and_a_paste_clears_the_line() {
        let typed = crate::app::talia_send_scan::typed_address();
        assert!(typed.value.is_empty());
        assert!(!typed.valid);
        assert!(typed.warning.is_some());

        let mut recipient = Recipient::new(false);
        recipient.address = typed;
        recipient.update(
            Network::Testnet,
            view::CreateSpendMessage::RecipientEdited(
                0,
                "address",
                "tb1qvt5s0v2uhuna2sjnn84ldu8m2r4m3rcclfw5ch".to_string(),
            ),
        );
        assert!(recipient.address.valid);
        assert_eq!(recipient.address.warning, None);
    }

    /// "Send max" (Alles versenden) when the wallet's only coin is an unconfirmed deposit from
    /// someone else: there is no owned coin to send, so the screen shows the dust warning and
    /// never asks the daemon (it used to answer "No provided outpoint for self-send").
    #[test]
    fn send_max_without_owned_coins_asks_no_spend() {
        // `redraft` blocks on the current runtime, so the test runs outside of one.
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let _guard = rt.enter();
        // No request is mocked: any call to the daemon fails the test.
        let daemon: Arc<dyn Daemon + Sync + Send> =
            Arc::new(Lianad::new(MockDaemon::new(Vec::new()).run()));

        let unconfirmed_from_others: Coin = serde_json::from_value(json!({
            "amount": 8944,
            "outpoint": "fa5bf9974ae9ab08b64da24f17e80a5689540a7e73335faea05bbc563bfe31cd:1",
            "address": "tb1qjeqflw8e3rn60mc6x6c2ece3ekufv4xeytjtu35hwpctrmgn4w0s3dcxh5",
            "block_height": null,
            "derivation_index": 0,
            "is_immature": false,
            "is_change": false,
            "is_from_self": false,
        }))
        .unwrap();
        let wallet = Arc::new(Wallet::new(LianaDescriptor::from_str(DESC).unwrap()));
        let mut step = DefineSpend::new(
            Network::Testnet,
            wallet,
            &[unconfirmed_from_others],
            1000,
            None,
            true,
        );
        let cache = Cache {
            network: Network::Testnet,
            feerate_estimate: Some(FeerateEstimate {
                low: 1,
                medium: Some(1),
                high: 1,
            }),
            ..Cache::default()
        };

        let _ = step.update(
            daemon.clone(),
            &cache,
            send_message(view::CreateSpendMessage::RecipientEdited(
                0,
                "address",
                "tb1qk59m7lq0ljkssjws36c99qzr8d9u66mevzcy53pz8m45ece8qhzs6alndx".to_string(),
            )),
        );
        let _ = step.update(
            daemon.clone(),
            &cache,
            send_message(view::CreateSpendMessage::SendMaxToRecipient(0)),
        );

        assert!(step.warning.is_none(), "{:?}", step.warning);
        assert_eq!(
            step.recipients[0].dust_warning,
            Some(DustWarning::SelectMoreCoins)
        );
        assert!(!step.is_valid);
    }

    /// An error banner from one draft attempt goes once a later draft works. It used to
    /// stay, and with it Continue stayed off, until the fee setting was touched.
    #[test]
    fn a_working_draft_clears_an_earlier_error() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let _guard = rt.enter();
        let psbt = "cHNidP8BAIkCAAAAAc0x/jtWvFugrl8zc34KVIlWCugXT6JNtgir6UqX+Vv6AQAAAAD9////AkBCDwAAAAAAIgAgtQu/fA/8rQhJ0I6wUoBDO0vNa3lgsEpEIj7rTOMnBcXuIEkBAAAAACIAIOdCiXh7yL2V/f6S6KMTOzgqKkqyIXgmFuwDnmXbIiosAAAAAAABAP04AQIAAAAAAQKYYriMs/PtSqm6LPNWWFYskTL6nWZegJdwxYcVCRn8vwEAAAAA/f///87D7dkdgMd1Laj/v6xspNRtrQXGP+8BPFMLqkeBb6MRAQAAAAD9////AuGQDgAAAAAAIlEg7DgdNxI7WybaPUZXcMCh+uN1E4X8E5DzJIlj83S+tIMQZFgBAAAAACIAIJZAn7j5iOen7xo2sKzjMc24llTZIuS+RpdwcLHtE6ufAUCksqYUJBbHB9x8eHdoRvRqiGzG4wQXpmY96vh14zAJEM2CS/oZaNVC4Wj8rY2cdjAvZj9dlVZFPbOxx9g5tFxUAUA24s2KJ7sjSHUAcUSd4yqRK/G3CZM8qhkhyHhGDSS0zZvZaIcgoqOPe23gH32wAI9Aax1gJUDv4kKOqOx64ltg9BADAAEBKxBkWAEAAAAAIgAglkCfuPmI56fvGjawrOMxzbiWVNki5L5Gl3Bwse0Tq58BBYZSIQIeYxzruE4/cvi6zbRmB1asJO0bMfUutoH0bpubw1zAZSEDLZSmORZKW/k5A+4QxJR2/H+vcV8U0WPX9SvS+MRMffNSrnNkdqkUmNf1mL657o/oxxnHkIrtdNkbge+IrGt2qRSIigBO15eaB9dj93ihNpAX9HHDuoisbJNRiAP//wCyaCIGAh5jHOu4Tj9y+LrNtGYHVqwk7Rsx9S62gfRum5vDXMBlHPcUwigwAACAAQAAgAAAAIACAACAAAAAAAAAAAAiBgIr7HqsyKEvERWQsmsv6FleMuXThpI77+TVkQ3TSOOLURz3FMIoMAAAgAEAAIAAAACAAgAAgAIAAAAAAAAAIgYDLZSmORZKW/k5A+4QxJR2/H+vcV8U0WPX9SvS+MRMffMcJSLyPDAAAIABAACAAAAAgAIAAIAAAAAAAAAAACIGA/h0pUXGHq1+kSuTYVTO8RHKfQLJlhfNtm+qdcIIr09jHCUi8jwwAACAAQAAgAAAAIACAACAAgAAAAAAAAAAIgICGAO/4xFiX/S5DXTV6uARFTcMwP1hto8BtPkdn3gIjf0c9xTCKDAAAIABAACAAAAAgAIAAIACAAAAAgAAACICAuNOSbsNRv31XkF2ygwCOuCnsJNRLhV0isJ/VRdj1k7IHPcUwigwAACAAQAAgAAAAIACAACAAAAAAAIAAAAiAgOpBJHEchNOeXuQwuLHlwOfkAyfoGvrYfb4pCFLKEPw2hwlIvI8MAAAgAEAAIAAAACAAgAAgAIAAAACAAAAIgIDyLkJiZTjLCysDOQotYs9us5CEYev4kyTYW2uL2r5H1McJSLyPDAAAIABAACAAAAAgAIAAIAAAAAAAgAAAAAiAgIlvGBvHRPmmVP6sn9g/akW2VJAvbJagMnZ/24gLdITsxz3FMIoMAAAgAEAAIAAAACAAgAAgAMAAAADAAAAIgIDNmVQOMMezQgABjk1zjfc3I2eKFJ4xLqT55jG4BP4p0Ec9xTCKDAAAIABAACAAAAAgAIAAIABAAAAAwAAACICA4Subm7T6yYCMWLgDtMy92hOgjanJefukbCOSVEHlX0IHCUi8jwwAACAAQAAgAAAAIACAACAAQAAAAMAAAAiAgPpsETw12nxLEM6OSOPfxp4YYj8NtRcLdqBpi3S4/BTuRwlIvI8MAAAgAEAAIAAAACAAgAAgAMAAAADAAAAAA==";
        let daemon: Arc<dyn Daemon + Sync + Send> = Arc::new(Lianad::new(
            MockDaemon::new(vec![
                (
                    None,
                    Err(DaemonError::Unexpected("a passing error".to_string())),
                ),
                (None, Ok(json!({ "psbt": psbt, "warnings": [] }))),
            ])
            .run(),
        ));

        let confirmed: Coin = serde_json::from_value(json!({
            "amount": 22570000,
            "outpoint": "fa5bf9974ae9ab08b64da24f17e80a5689540a7e73335faea05bbc563bfe31cd:1",
            "address": "tb1qjeqflw8e3rn60mc6x6c2ece3ekufv4xeytjtu35hwpctrmgn4w0s3dcxh5",
            "block_height": 900,
            "derivation_index": 0,
            "is_immature": false,
            "is_change": false,
            "is_from_self": false,
        }))
        .unwrap();
        let wallet = Arc::new(Wallet::new(LianaDescriptor::from_str(DESC).unwrap()));
        let mut step = DefineSpend::new(Network::Testnet, wallet, &[confirmed], 1000, None, true);
        let cache = Cache {
            network: Network::Testnet,
            feerate_estimate: Some(FeerateEstimate {
                low: 1,
                medium: Some(1),
                high: 1,
            }),
            ..Cache::default()
        };
        for (field, value) in [
            (
                "address",
                "tb1qk59m7lq0ljkssjws36c99qzr8d9u66mevzcy53pz8m45ece8qhzs6alndx",
            ),
            ("label", "Rent"),
            ("amount", "0.001"),
        ] {
            let _ = step.update(
                daemon.clone(),
                &cache,
                send_message(view::CreateSpendMessage::RecipientEdited(
                    0,
                    field,
                    value.to_string(),
                )),
            );
        }
        // The first draft failed: banner up.
        assert!(step.warning.is_some());

        // Automatic fees untouched; the amount is edited and the draft works.
        let _ = step.update(
            daemon.clone(),
            &cache,
            send_message(view::CreateSpendMessage::RecipientEdited(
                0,
                "amount",
                "0.002".to_string(),
            )),
        );
        assert!(matches!(step.fee_mode, FeeMode::Smart(FeeLevel::Medium)));
        assert!(step.warning.is_none(), "{:?}", step.warning);
        assert_eq!(step.amount_left_to_select, Some(Amount::from_sat(0)));
        assert!(step.is_valid);
    }

    fn confirmed_coin() -> Coin {
        serde_json::from_value(json!({
            "amount": 22570000,
            "outpoint": "fa5bf9974ae9ab08b64da24f17e80a5689540a7e73335faea05bbc563bfe31cd:1",
            "address": "tb1qjeqflw8e3rn60mc6x6c2ece3ekufv4xeytjtu35hwpctrmgn4w0s3dcxh5",
            "block_height": 900,
            "derivation_index": 0,
            "is_immature": false,
            "is_change": false,
            "is_from_self": false,
        }))
        .unwrap()
    }

    /// Talia: a pasted BTC amount is read as a typed one (decided
    /// 2026-12-01): spaces dropped, a comma read as the point.
    #[test]
    fn a_pasted_amount_reads_as_a_typed_one() {
        let paste = |pasted: &str| {
            let mut recipient = Recipient::new(false);
            recipient.update(
                Network::Testnet,
                view::CreateSpendMessage::RecipientEdited(0, "amount", pasted.to_string()),
            );
            recipient.amount
        };
        for (pasted, read) in [
            (" 0.5 ", "0.5"),
            ("0,5", "0.5"),
            ("0,001 000\u{a0}00", "0.00100000"),
            ("\t1.25\n", "1.25"),
        ] {
            let amount = paste(pasted);
            assert_eq!(amount.value, read, "{pasted:?}");
            assert!(amount.valid, "{:?}", pasted);
        }
        // What is not an amount stays refused.
        assert!(!paste("1,000.5").valid);
        assert!(!paste("0.5 BTC").valid);
    }

    /// Talia: the engine takes whole sats per vbyte only (decided
    /// 2026-12-01): a rate with a point stays as typed, red, and the payment
    /// waits; the old figure did not come back in its place.
    #[test]
    fn a_fee_rate_with_a_point_stays_as_typed() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let _guard = rt.enter();
        let daemon = no_daemon();
        let wallet = Arc::new(Wallet::new(LianaDescriptor::from_str(DESC).unwrap()));
        let cache = Cache {
            network: Network::Testnet,
            ..Cache::default()
        };
        let mut step = DefineSpend::new(
            Network::Testnet,
            wallet,
            &[confirmed_coin()],
            1000,
            None,
            true,
        );
        let say = |step: &mut DefineSpend, msg| {
            let _ = step.update(daemon.clone(), &cache, send_message(msg));
        };
        say(&mut step, view::CreateSpendMessage::FeeModeManual);
        say(
            &mut step,
            view::CreateSpendMessage::FeerateEdited("1".to_string()),
        );
        assert!(step.feerate.valid);
        for typed in ["1.", "1.5", "1,5"] {
            say(
                &mut step,
                view::CreateSpendMessage::FeerateEdited(typed.to_string()),
            );
            assert_eq!(step.feerate.value, typed);
            assert!(!step.feerate.valid);
            assert!(!step.form_values_are_valid(false));
        }
        say(
            &mut step,
            view::CreateSpendMessage::FeerateEdited("2".to_string()),
        );
        assert_eq!(step.feerate.value, "2");
        assert!(step.feerate.valid);
    }

    /// "Use all" does what the MAX tick box did, and a figure typed while it
    /// is on turns it off, as on the iPhone. A recovery always sends
    /// everything, so typing there changes nothing.
    #[test]
    fn use_all_is_the_max_switch_and_typing_turns_it_off() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let _guard = rt.enter();
        // No request is mocked: any call to the daemon fails the test.
        let daemon: Arc<dyn Daemon + Sync + Send> =
            Arc::new(Lianad::new(MockDaemon::new(Vec::new()).run()));
        let wallet = Arc::new(Wallet::new(LianaDescriptor::from_str(DESC).unwrap()));
        let cache = Cache {
            network: Network::Testnet,
            ..Cache::default()
        };
        let mut step = DefineSpend::new(
            Network::Testnet,
            wallet.clone(),
            &[confirmed_coin()],
            1000,
            None,
            true,
        );
        // What "Use all" offers: every coin the vault can send.
        assert_eq!(step.use_all_amount(), Some(Amount::from_sat(22_570_000)));

        let say = |step: &mut DefineSpend, msg| {
            let _ = step.update(daemon.clone(), &cache, send_message(msg));
        };
        say(&mut step, view::CreateSpendMessage::SendMaxToRecipient(0));
        assert_eq!(step.send_max_to_recipient, Some(0));
        // Pressed again it is off, as the tick box was.
        say(&mut step, view::CreateSpendMessage::SendMaxToRecipient(0));
        assert_eq!(step.send_max_to_recipient, None);

        say(&mut step, view::CreateSpendMessage::SendMaxToRecipient(0));
        // The note and the address leave it on.
        say(
            &mut step,
            view::CreateSpendMessage::RecipientEdited(0, "label", "Rent".to_string()),
        );
        assert_eq!(step.send_max_to_recipient, Some(0));
        say(
            &mut step,
            view::CreateSpendMessage::RecipientEdited(0, "amount", "0.5".to_string()),
        );
        assert_eq!(step.send_max_to_recipient, None);
        assert_eq!(step.recipients[0].amount.value, "0.5");

        // Coins picked by hand: "Use all" offers those, and nothing with none.
        say(&mut step, view::CreateSpendMessage::SelectCoin(0));
        assert_eq!(step.use_all_amount(), Some(Amount::from_sat(22_570_000)));
        say(&mut step, view::CreateSpendMessage::SelectCoin(0));
        assert_eq!(step.use_all_amount(), None);

        // A recovery sends everything, whatever is typed.
        let mut recovery = DefineSpend::new(
            Network::Testnet,
            wallet,
            &[confirmed_coin()],
            70_000,
            Some(65_535),
            false,
        );
        assert_eq!(recovery.send_max_to_recipient, Some(0));
        say(
            &mut recovery,
            view::CreateSpendMessage::RecipientEdited(0, "amount", "0.5".to_string()),
        );
        assert_eq!(recovery.send_max_to_recipient, Some(0));
    }

    /// Coin Control is folded on a plain Send, open where coins must be
    /// picked, and its row folds and unfolds it. Clear folds it.
    #[test]
    fn coin_control_folds() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let _guard = rt.enter();
        let daemon: Arc<dyn Daemon + Sync + Send> =
            Arc::new(Lianad::new(MockDaemon::new(Vec::new()).run()));
        let wallet = Arc::new(Wallet::new(LianaDescriptor::from_str(DESC).unwrap()));
        let cache = Cache {
            network: Network::Testnet,
            ..Cache::default()
        };
        let new = |recovery: Option<u16>| {
            DefineSpend::new(
                Network::Testnet,
                wallet.clone(),
                &[confirmed_coin()],
                70_000,
                recovery,
                true,
            )
        };
        assert!(!new(None).coin_control_open);
        assert!(new(Some(65_535)).coin_control_open);
        assert!(new(None).self_send().coin_control_open);

        let mut step = new(None);
        let _ = step.update(
            daemon.clone(),
            &cache,
            send_message(view::CreateSpendMessage::ToggleCoinControl),
        );
        assert!(step.coin_control_open);
        let _ = step.update(
            daemon,
            &cache,
            send_message(view::CreateSpendMessage::Clear),
        );
        assert!(!step.coin_control_open);
    }

    /// The note is optional, as on the iPhone: an empty one never holds a
    /// payment back, one over the length limit does.
    #[test]
    fn an_empty_note_does_not_hold_a_payment_back() {
        let value = |v: &str| form::Value {
            value: v.to_string(),
            warning: None,
            valid: true,
        };
        let mut recipient = Recipient {
            address: value("tb1qk59m7lq0ljkssjws36c99qzr8d9u66mevzcy53pz8m45ece8qhzs6alndx"),
            amount: value("0.0015"),
            ..Default::default()
        };
        assert!(recipient.label.value.is_empty());
        assert!(recipient.valid());

        let edit = |recipient: &mut Recipient, note: String| {
            recipient.update(
                Network::Testnet,
                view::CreateSpendMessage::RecipientEdited(0, "label", note),
            )
        };
        edit(&mut recipient, "Rent November".to_string());
        assert!(recipient.valid());
        // The length limit stays.
        edit(
            &mut recipient,
            "n".repeat(liana_ui::component::label::LABEL_MAX_LENGTH + 1),
        );
        assert!(!recipient.valid());
        // Taking the note out again frees the payment.
        edit(&mut recipient, String::new());
        assert!(recipient.valid());
    }

    /// Several payments need no note for the transaction either, and an
    /// empty one is not written into the draft.
    #[test]
    fn several_payments_need_no_note() {
        let wallet = Arc::new(Wallet::new(LianaDescriptor::from_str(DESC).unwrap()));
        let mut step = DefineSpend::new(
            Network::Testnet,
            wallet,
            &[confirmed_coin()],
            70_000,
            None,
            true,
        );
        let value = |v: &str| form::Value {
            value: v.to_string(),
            warning: None,
            valid: true,
        };
        let payment = |amount: &str| Recipient {
            address: value("tb1qk59m7lq0ljkssjws36c99qzr8d9u66mevzcy53pz8m45ece8qhzs6alndx"),
            amount: value(amount),
            ..Default::default()
        };
        step.recipients = vec![payment("0.0015"), payment("0.002")];
        step.feerate = value("3");
        assert!(step.needs_tx_label());
        assert!(step.tx_label.value.is_empty());
        assert!(step.form_values_are_valid(false));

        let mut draft = TransactionDraft::new(Network::Testnet, None);
        step.apply(&mut draft);
        assert_eq!(draft.tx_label, None);
    }

    /// A vault that shows money (US dollars at 100,000 a coin) and a Send
    /// step on it, nothing typed.
    fn money_step() -> (DefineSpend, Cache, view::FiatAmountConverter) {
        use crate::app::{
            cache::{FiatPrice, FiatPriceRequest},
            settings::fiat::PriceSetting,
        };
        use crate::services::fiat::{api::GetPriceResult, Currency, PriceSource};

        let wallet = Arc::new(
            Wallet::new(LianaDescriptor::from_str(DESC).unwrap())
                .with_fiat_price_setting(Some(PriceSetting::in_use(None))),
        );
        let cache = Cache {
            network: Network::Testnet,
            fiat_price: Some(FiatPrice {
                res: Ok(GetPriceResult {
                    value: 100_000.0,
                    updated_at: None,
                }),
                request: FiatPriceRequest::new(PriceSource::MempoolSpace, Currency::USD),
            }),
            ..Cache::default()
        };
        let converter = fiat_converter_for_wallet(&wallet, &cache).expect("the price is in");
        let step = DefineSpend::new(
            Network::Testnet,
            wallet,
            &[confirmed_coin()],
            1000,
            None,
            true,
        );
        (step, cache, converter)
    }

    fn no_daemon() -> Arc<dyn Daemon + Sync + Send> {
        // No request is mocked: any call to the daemon fails the test.
        Arc::new(Lianad::new(MockDaemon::new(Vec::new()).run()))
    }

    /// Send opens in money, as on the iPhone; a figure typed in money keeps
    /// the BTC amount in step, ⇅ switches without changing what is sent, and
    /// a figure typed in BTC keeps the money in step.
    #[test]
    fn send_opens_in_money_and_keeps_btc_in_step() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let _guard = rt.enter();
        let daemon = no_daemon();
        let (mut step, cache, conv) = money_step();
        let say = |step: &mut DefineSpend, msg| {
            let _ = step.update(daemon.clone(), &cache, send_message(msg));
        };
        assert_eq!(step.recipients[0].shown_unit(true), AmountUnit::Fiat);

        say(
            &mut step,
            view::CreateSpendMessage::RecipientFiatAmountEdited(0, "100".to_string(), conv),
        );
        assert_eq!(step.recipients[0].amount.value, "0.001");
        assert_eq!(
            step.recipients[0]
                .fiat_amount
                .as_ref()
                .map(|f| f.value.as_str()),
            Some("100")
        );

        // ⇅: BTC, the amount to the sat as it was; ⇅ again: the figure as
        // typed.
        say(&mut step, view::CreateSpendMessage::SwapAmountUnit(0));
        assert_eq!(step.recipients[0].shown_unit(true), AmountUnit::Btc);
        assert_eq!(step.recipients[0].amount.value, "0.001");
        say(&mut step, view::CreateSpendMessage::SwapAmountUnit(0));
        assert_eq!(step.recipients[0].shown_unit(true), AmountUnit::Fiat);
        assert_eq!(
            step.recipients[0]
                .fiat_amount
                .as_ref()
                .map(|f| f.value.as_str()),
            Some("100")
        );

        // A comma is the point; letters are refused.
        say(
            &mut step,
            view::CreateSpendMessage::RecipientFiatAmountEdited(0, "12,5".to_string(), conv),
        );
        assert_eq!(step.recipients[0].amount.value, "0.000125");
        say(
            &mut step,
            view::CreateSpendMessage::RecipientFiatAmountEdited(0, "12,5x".to_string(), conv),
        );
        assert_eq!(step.recipients[0].amount.value, "0.000125");

        // An amount pasted with its thousands signs, from here or from
        // anywhere else (decided 2026-12-28); kept as a plain number.
        for pasted in ["1,250.50", "1.250,50", "1'250.50", " 1 250.50"] {
            say(
                &mut step,
                view::CreateSpendMessage::RecipientFiatAmountEdited(0, "1".to_string(), conv),
            );
            say(
                &mut step,
                view::CreateSpendMessage::RecipientFiatAmountEdited(0, pasted.to_string(), conv),
            );
            let recipient = &step.recipients[0];
            assert_eq!(recipient.amount.value, "0.012505", "{pasted}");
            assert_eq!(recipient.fiat_amount.as_ref().unwrap().value, "1250.50");
        }
        // More cents than there are is no amount in thousands: refused.
        say(
            &mut step,
            view::CreateSpendMessage::RecipientFiatAmountEdited(0, "43.981".to_string(), conv),
        );
        assert_eq!(step.recipients[0].amount.value, "0.012505");

        // Typed in BTC: money follows from the BTC amount.
        say(&mut step, view::CreateSpendMessage::SwapAmountUnit(0));
        say(
            &mut step,
            view::CreateSpendMessage::RecipientEdited(0, "amount", "0.002".to_string()),
        );
        assert_eq!(step.recipients[0].shown_unit(true), AmountUnit::Btc);
        assert!(step.recipients[0].fiat_amount.is_none());
        let btc =
            Amount::from_str_in(&step.recipients[0].amount.value, Denomination::Bitcoin).unwrap();
        assert_eq!(conv.convert(btc).to_rounded_string(), "200.00");
    }

    /// BTC only (money switched off, or no price yet): the card shows BTC
    /// and ⇅ switches nothing. A figure typed in BTC before the price comes
    /// in stays in BTC once it is in.
    #[test]
    fn btc_only_shows_btc_and_does_not_switch() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let _guard = rt.enter();
        let daemon = no_daemon();
        let (mut step, cache, _) = money_step();
        let no_price = Cache {
            fiat_price: None,
            ..cache.clone()
        };
        assert!(fiat_converter_for_wallet(&step.wallet, &no_price).is_none());
        assert_eq!(step.recipients[0].shown_unit(false), AmountUnit::Btc);
        let _ = step.update(
            daemon.clone(),
            &no_price,
            send_message(view::CreateSpendMessage::SwapAmountUnit(0)),
        );
        assert_eq!(step.recipients[0].unit, None);

        let _ = step.update(
            daemon.clone(),
            &no_price,
            send_message(view::CreateSpendMessage::RecipientEdited(
                0,
                "amount",
                "0.0005".to_string(),
            )),
        );
        // The price comes in: the figure stays in BTC.
        assert_eq!(step.recipients[0].shown_unit(true), AmountUnit::Btc);

        // Money switched off in Settings: no converter, BTC only.
        let off = crate::app::settings::fiat::PriceSetting {
            chosen: true,
            ..Default::default()
        };
        let wallet = Wallet::new(LianaDescriptor::from_str(DESC).unwrap())
            .with_fiat_price_setting(Some(off));
        assert!(fiat_converter_for_wallet(&wallet, &cache).is_none());
    }

    /// A payment request's amount (BIP 21, in BTC) fills the BTC figure and
    /// shows in BTC, as on the iPhone; ⇅ shows it in money.
    #[test]
    fn a_payment_request_amount_shows_in_btc() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let _guard = rt.enter();
        let daemon = no_daemon();
        let (mut step, cache, conv) = money_step();
        let payment = crate::app::talia_send_scan::read_payment(
            "bitcoin:tb1qk59m7lq0ljkssjws36c99qzr8d9u66mevzcy53pz8m45ece8qhzs6alndx?amount=0.0025&label=Rent",
        )
        .unwrap();
        let edits = step.payment_edits(0, payment);
        assert!(edits
            .iter()
            .any(|m| matches!(m, view::CreateSpendMessage::ShowAmountInBtc(0))));
        // The address would draft the payment (a call to the daemon); the
        // amount, the label and the unit are what is tested here.
        for msg in edits {
            if !matches!(
                msg,
                view::CreateSpendMessage::RecipientEdited(_, "address", _)
            ) {
                let _ = step.update(daemon.clone(), &cache, send_message(msg));
            }
        }
        let recipient = &step.recipients[0];
        assert_eq!(recipient.amount.value, "0.0025");
        assert_eq!(recipient.shown_unit(true), AmountUnit::Btc);
        let btc = Amount::from_str_in(&recipient.amount.value, Denomination::Bitcoin).unwrap();
        assert_eq!(conv.convert(btc).to_rounded_string(), "250.00");
        let _ = step.update(
            daemon.clone(),
            &cache,
            send_message(view::CreateSpendMessage::SwapAmountUnit(0)),
        );
        assert_eq!(step.recipients[0].shown_unit(true), AmountUnit::Fiat);
        assert_eq!(step.recipients[0].amount.value, "0.0025");

        // A request with no amount leaves the unit alone.
        let bare = crate::app::talia_send_scan::read_payment(
            "tb1qk59m7lq0ljkssjws36c99qzr8d9u66mevzcy53pz8m45ece8qhzs6alndx",
        )
        .unwrap();
        assert!(!step
            .payment_edits(0, bare)
            .iter()
            .any(|m| matches!(m, view::CreateSpendMessage::ShowAmountInBtc(_))));
    }

    /// Talia: a payment request pasted while "Use all" is on pays the
    /// amount it asks for: "Use all" goes off (decided 2026-12-01).
    #[test]
    fn a_payment_request_under_use_all_pays_its_amount() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let _guard = rt.enter();
        let (mut step, _cache, _conv) = money_step();
        step.send_max_to_recipient = Some(0);
        let payment = crate::app::talia_send_scan::read_payment(
            "bitcoin:tb1qk59m7lq0ljkssjws36c99qzr8d9u66mevzcy53pz8m45ece8qhzs6alndx?amount=0.0025",
        )
        .unwrap();
        let edits = step.payment_edits(0, payment);
        assert!(edits.iter().any(|m| matches!(
            m,
            view::CreateSpendMessage::RecipientEdited(0, "amount", a) if a == "0.0025"
        )));
        // Applied as the page applies them: "Use all" is off and the
        // amount asked for is the one paid.
        let daemon: Arc<dyn Daemon + Sync + Send> = Arc::new(crate::daemon::client::Lianad::new(
            crate::utils::mock::Daemon::new(Vec::new()).run(),
        ));
        for edit in edits {
            let _ = step.update(
                daemon.clone(),
                &_cache,
                Message::View(view::Message::CreateSpend(edit)),
            );
        }
        assert_eq!(step.send_max_to_recipient, None);
        assert_eq!(step.recipients[0].amount.value, "0.0025");
    }

    /// Talia: "Use all" is kept with the payment for "Use this layer", which
    /// changes only that payment's amount (decided 2026-12-01). A payment of
    /// an exact amount keeps none.
    #[test]
    fn use_all_is_kept_with_the_payment() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let _guard = rt.enter();
        let (mut step, _cache, _conv) = money_step();
        let to = "tb1qk59m7lq0ljkssjws36c99qzr8d9u66mevzcy53pz8m45ece8qhzs6alndx";
        step.recipients[0].address.value = to.to_string();
        step.send_max_to_recipient = Some(0);
        let mut draft = TransactionDraft::new(Network::Testnet, None);
        step.apply(&mut draft);
        assert_eq!(draft.send_all_to, Some(Address::from_str(to).unwrap()));
        // The transaction's screen keeps it.
        draft.generated = Some((crate::app::talia_autosave::tests::psbt(1), Vec::new()));
        draft.inputs = vec![confirmed_coin()];
        let mut screen = SaveSpend::new(step.wallet.clone());
        screen.load(&[], 1000, &draft);
        assert_eq!(
            screen
                .spend
                .as_ref()
                .map(|(state, _)| state.send_all_to.clone()),
            Some(Some(Address::from_str(to).unwrap()))
        );
        // An exact amount: nothing kept.
        step.send_max_to_recipient = None;
        step.apply(&mut draft);
        assert_eq!(draft.send_all_to, None);
    }

    /// Talia: the only Rescue Key layer open for a coin is picked already,
    /// so Next is on at once (decided 2026-12-01). With two, or none open,
    /// nothing is picked.
    #[test]
    fn the_only_open_rescue_layer_is_picked() {
        let wallet = Arc::new(Wallet::new(LianaDescriptor::from_str(DESC).unwrap()));
        let mut step = SelectRecoveryPath::new(wallet, &[], 0);
        let path = |sequence: u16, coins: usize, fp: &str| RecoveryPath {
            threshold: 1,
            sequence,
            origins: vec![(Fingerprint::from_str(fp).unwrap(), HashSet::new())],
            total_amount: Amount::from_sat(1000 * coins as u64),
            number_of_coins: coins,
        };
        let rescue = [Fingerprint::from_str("aaaaaaaa").unwrap()];
        // An heir's layer and the Rescue Key's, open: the Rescue Key's.
        step.recovery_paths = vec![path(100, 1, "bbbbbbbb"), path(65_535, 2, "aaaaaaaa")];
        step.pick_the_only_one(Some(&rescue));
        assert_eq!(step.selected_path, Some(1));
        // None open: nothing picked.
        step.selected_path = None;
        step.recovery_paths[1].number_of_coins = 0;
        step.pick_the_only_one(Some(&rescue));
        assert_eq!(step.selected_path, None);
        // Two Rescue Key layers open: the client picks.
        step.recovery_paths = vec![path(65_534, 1, "aaaaaaaa"), path(65_535, 1, "aaaaaaaa")];
        step.pick_the_only_one(Some(&rescue));
        assert_eq!(step.selected_path, None);
        // Our Rescue Keys not known: nothing offered, nothing picked.
        step.recovery_paths = vec![path(65_535, 1, "aaaaaaaa")];
        step.pick_the_only_one(None);
        assert_eq!(step.selected_path, None);
    }

    /// Talia: "Try again" on the Rescue page asks 21st Capital for its keys
    /// again, once at a time, until their answer (decided 2026-12-01). The
    /// fetch is never run here.
    #[test]
    fn try_again_fetches_our_keys_once_at_a_time() {
        let daemon: Arc<dyn Daemon + Sync + Send> =
            Arc::new(Lianad::new(MockDaemon::new(Vec::new()).run()));
        let wallet = Arc::new(Wallet::new(LianaDescriptor::from_str(DESC).unwrap()));
        let mut step = SelectRecoveryPath::new(wallet, &[], 0);
        let cache = Cache::default();
        let try_again = || {
            Message::View(view::Message::TaliaRescue(
                crate::app::talia_rescue::Action::TryAgain,
            ))
        };
        let task = step.update(daemon.clone(), &cache, try_again());
        assert!(step.fetching);
        assert!(iced_runtime::task::into_stream(task).is_some());
        // Pressed again while the first is on its way: nothing more.
        let task = step.update(daemon.clone(), &cache, try_again());
        assert!(iced_runtime::task::into_stream(task).is_none());
        // The answer, whatever it was: the button is back.
        let _ = step.update(
            daemon.clone(),
            &cache,
            Message::TaliaCosign(crate::app::talia_cosign::Event::Cosigners),
        );
        assert!(!step.fetching);
        let task = step.update(daemon, &cache, try_again());
        assert!(iced_runtime::task::into_stream(task).is_some());
    }

    /// Talia: a used address of the vault is never paid again (decided
    /// 2026-12-07): refused as it is pasted, and once the daemon's list of
    /// used addresses comes, a spent coin's address too. An address no coin
    /// has paid stays payable.
    #[test]
    fn a_used_address_of_the_vault_is_refused_on_send() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let _guard = rt.enter();
        // No request is mocked: a refused address asks the daemon nothing.
        let daemon: Arc<dyn Daemon + Sync + Send> =
            Arc::new(Lianad::new(MockDaemon::new(Vec::new()).run()));
        let wallet = Arc::new(Wallet::new(LianaDescriptor::from_str(DESC).unwrap()));
        let cache = Cache {
            network: Network::Testnet,
            ..Cache::default()
        };
        let held = confirmed_coin();
        let mut step =
            DefineSpend::new(Network::Testnet, wallet, &[held.clone()], 1000, None, true);
        let paste = |step: &mut DefineSpend, address: String| {
            let _ = step.update(
                daemon.clone(),
                &cache,
                send_message(view::CreateSpendMessage::RecipientEdited(
                    0, "address", address,
                )),
            );
        };

        // The address of a coin the vault holds, in capitals.
        paste(&mut step, held.address.to_string().to_uppercase());
        assert!(!step.recipients[0].address.valid);
        assert_eq!(
            step.recipients[0].address.warning,
            Some(crate::t!("talia-address-used"))
        );
        // An address no coin has paid.
        let other = "tb1qk59m7lq0ljkssjws36c99qzr8d9u66mevzcy53pz8m45ece8qhzs6alndx";
        paste(&mut step, other.to_string());
        assert!(step.recipients[0].address.valid);
        assert_eq!(step.recipients[0].address.warning, None);
        // The daemon's list: a coin since spent paid it once.
        let mut spent: Coin = serde_json::from_value(json!({
            "amount": 10_000,
            "outpoint": format!("{:064x}:0", 0xd0),
            "address": other,
            "block_height": 800,
            "derivation_index": 1,
            "is_immature": false,
            "is_change": false,
            "is_from_self": false,
        }))
        .unwrap();
        spent.spend_info = Some(lianad::commands::LCSpendInfo {
            txid: held.outpoint.txid,
            height: Some(801),
        });
        step.set_used(&UsedAddresses::from_coins(&[spent]));
        assert!(!step.recipients[0].address.valid);
        assert!(!step.is_valid);
    }

    /// Talia: Send's last check reads every used address before the
    /// transaction is made: one the list on Send missed is still refused,
    /// and nothing is made (decided 2026-12-07).
    #[tokio::test]
    async fn a_transaction_to_a_used_address_of_the_vault_is_never_made() {
        use iced::futures::StreamExt;
        let held = confirmed_coin();
        let mut spent = held.clone();
        spent.address =
            Address::from_str("tb1qk59m7lq0ljkssjws36c99qzr8d9u66mevzcy53pz8m45ece8qhzs6alndx")
                .unwrap()
                .assume_checked();
        // The list of every coin; no transaction is asked for after it.
        let daemon: Arc<dyn Daemon + Sync + Send> = Arc::new(Lianad::new(
            MockDaemon::new(vec![(
                None,
                Ok(json!({ "coins": [held.clone(), spent.clone()] })),
            )])
            .run(),
        ));
        let wallet = Arc::new(Wallet::new(LianaDescriptor::from_str(DESC).unwrap()));
        let cache = Cache {
            network: Network::Testnet,
            ..Cache::default()
        };
        let mut step = DefineSpend::new(Network::Testnet, wallet, &[held], 1000, None, true);
        step.recipients[0].address.value = spent.address.to_string();
        step.recipients[0].amount.value = "0.001".to_string();
        let task = step.update(
            daemon,
            &cache,
            send_message(view::CreateSpendMessage::Generate),
        );
        let mut out = Vec::new();
        if let Some(mut stream) = iced_runtime::task::into_stream(task) {
            while let Some(action) = stream.next().await {
                if let iced_runtime::Action::Output(message) = action {
                    out.push(message);
                }
            }
        }
        assert!(
            matches!(
                out.as_slice(),
                [Message::Psbt(Err(Error::Message(text)))] if *text == crate::t!("talia-address-used")
            ),
            "{:?}",
            out
        );
    }

    /// Talia: a Liana Connect vault can send (its server refuses to list
    /// spent coins, which stopped every payment until 2026-12-26), and the
    /// address of a spent coin is still refused.
    #[tokio::test]
    async fn a_connect_vault_sends_and_never_to_a_used_address() {
        use crate::utils::mock_connect::{MockConnect, Pays};
        use iced::futures::StreamExt;
        use liana::miniscript::bitcoin::hashes::Hash;
        let held = confirmed_coin();
        let address = |byte: u8| {
            let hash = bitcoin::WPubkeyHash::from_byte_array([byte; 20]);
            Address::from_script(&bitcoin::ScriptBuf::new_p2wpkh(&hash), Network::Testnet).unwrap()
        };
        let (spent, shop) = (address(1), address(2));
        let (daemon, requests) = MockConnect::default()
            .coin("confirmed", &held.address, held.outpoint)
            .transaction(1_000, &[(Pays::Deposit, &spent)])
            .open(DESC, Network::Testnet)
            .await;
        let cache = Cache {
            network: Network::Testnet,
            ..Cache::default()
        };
        let mut results = Vec::new();
        for to in [&shop, &spent] {
            let wallet = Arc::new(Wallet::new(LianaDescriptor::from_str(DESC).unwrap()));
            let mut step =
                DefineSpend::new(Network::Testnet, wallet, &[held.clone()], 1000, None, true);
            step.recipients[0].address.value = to.to_string();
            step.recipients[0].amount.value = "0.001".to_string();
            let task = step.update(
                daemon.clone(),
                &cache,
                send_message(view::CreateSpendMessage::Generate),
            );
            let mut stream = iced_runtime::task::into_stream(task).unwrap();
            while let Some(action) = stream.next().await {
                if let iced_runtime::Action::Output(message) = action {
                    results.push(message);
                }
            }
        }
        assert!(
            matches!(
                results.as_slice(),
                [Message::Psbt(Ok(_)), Message::Psbt(Err(Error::Message(text)))]
                    if *text == crate::t!("talia-address-used")
            ),
            "{:?}",
            results
        );
        let made = requests
            .lock()
            .unwrap()
            .iter()
            .filter(|request| request.contains("/psbts/generate"))
            .count();
        assert_eq!(made, 1);
    }

    #[test]
    fn the_last_check_refuses_any_used_address_of_the_vault() {
        let held = confirmed_coin();
        let used = UsedAddresses::from_coins(&[held.clone()]);
        let other =
            Address::from_str("tb1qk59m7lq0ljkssjws36c99qzr8d9u66mevzcy53pz8m45ece8qhzs6alndx")
                .unwrap()
                .assume_checked();
        assert!(refuse_paying_used(used.clone(), [&other, &held.address]).is_err());
        assert!(refuse_paying_used(used, [&other]).is_ok());
    }
}
