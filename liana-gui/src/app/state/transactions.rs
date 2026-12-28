use std::{
    collections::{HashMap, HashSet},
    convert::TryInto,
    sync::Arc,
};

use iced::Task;
use liana::{
    miniscript::bitcoin::{OutPoint, Txid},
    spend::{SpendCreationError, BITCOIN_CORE_INCREMENTAL_RELAY_FEERATE_VB, MAX_FEERATE_VB},
};
use liana_ui::{
    component::{form, ledger},
    widget::{modal::Modal, Element},
};
use lianad::commands::CoinStatus;

pub const HISTORY_EVENT_PAGE_SIZE: u64 = 20;

use crate::{
    app::{
        cache::Cache,
        error::Error,
        menu::Menu,
        message::Message,
        state::{fiat_converter_for_wallet, label::LabelsEdited, read_rows, State},
        talia_statement::{self, StatementPage},
        view,
        wallet::Wallet,
    },
    daemon::{
        model::{
            self, CheckRbfResult, CreateSpendResult, HistoryCursor, HistoryPage,
            HistoryTransaction, LabelItem, Labelled, LabelsLoader,
        },
        Daemon, DaemonError,
    },
    utils::now,
};

#[allow(clippy::large_enum_variant)]
#[derive(Debug)]
pub enum TransactionsModal {
    CreateRbf(CreateRbfModal),
    None,
}

pub struct TransactionsPanel {
    wallet: Arc<Wallet>,
    txs: Vec<HistoryTransaction>,
    labels_edited: LabelsEdited,
    selected_tx: Option<HistoryTransaction>,
    rbf_check: Option<Result<CheckRbfResult, String>>,
    warning: Option<Error>,
    modal: TransactionsModal,
    is_last_page: bool,
    next_cursor: Option<HistoryCursor>,
    processing: bool,
    /// Talia: the account statement's page, open over the list (decided
    /// 2026-12-01).
    statement: Option<StatementPage>,
    /// Talia: the days whose refreshes are shown one by one (decided
    /// 2026-12-28).
    unfolded: HashSet<ledger::Day>,
}

impl TransactionsPanel {
    pub fn new(wallet: Arc<Wallet>) -> Self {
        Self {
            wallet,
            statement: None,
            unfolded: HashSet::new(),
            selected_tx: None,
            txs: Vec::new(),
            labels_edited: LabelsEdited::default(),
            rbf_check: None,
            warning: None,
            modal: TransactionsModal::None,
            is_last_page: false,
            next_cursor: None,
            processing: false,
        }
    }

    pub fn preselect(&mut self, tx: HistoryTransaction) {
        self.selected_tx = Some(tx);
        self.statement = None;
        self.rbf_check = None;
        self.warning = None;
        self.modal = TransactionsModal::None;
    }

    pub fn set_rbf_check(&mut self, check: Result<CheckRbfResult, String>) {
        self.rbf_check = Some(check);
    }

    /// Sanity check the replacement candidate `txid`, to disable the replacement actions if
    /// it cannot be replaced.
    pub fn check_rbf_task(daemon: Arc<dyn Daemon + Sync + Send>, txid: Txid) -> Task<Message> {
        Task::perform(
            async move { daemon.check_rbf(txid).await.map_err(|e| e.to_string()) },
            Message::RbfChecked,
        )
    }

    fn tx_view<'a>(
        &'a self,
        cache: &'a Cache,
        tx: &'a HistoryTransaction,
    ) -> Element<'a, view::Message> {
        let content = view::dashboard(
            &Menu::Transactions,
            cache,
            self.warning.as_ref(),
            view::transaction::tx_view(
                cache,
                view::transaction::TxDetail::Transaction(tx),
                self.labels_edited.cache(),
                fiat_converter_for_wallet(&self.wallet, cache),
                self.rbf_check.as_ref(),
            ),
        );
        match &self.modal {
            TransactionsModal::CreateRbf(rbf) => rbf.view(content),
            _ => content,
        }
    }

    /// Talia: the prices of the days of the listed transactions, looked up
    /// in the background (decided 2026-11-30).
    fn fetch_prices(&self, cache: &Cache) -> Task<Message> {
        view::fiat::fetch_prices(
            super::fiat_converter_for_wallet(&self.wallet, cache).as_ref(),
            &cache.datadir_path,
            self.txs.iter().filter_map(|tx| tx.datetime()),
        )
    }

    fn list_view<'a>(&'a self, cache: &'a Cache) -> Element<'a, view::Message> {
        if let Some(page) = &self.statement {
            return view::statement::over(
                page,
                view::dashboard(
                    &Menu::Transactions,
                    cache,
                    self.warning.as_ref(),
                    view::statement::statement_page(page),
                ),
            );
        }
        view::dashboard(
            &Menu::Transactions,
            cache,
            self.warning.as_ref(),
            view::transactions::transactions_view(
                &self.txs,
                &self.unfolded,
                self.is_last_page,
                self.processing,
                super::fiat_converter_for_wallet(&self.wallet, cache),
            ),
        )
    }
}

/// Talia: a page of the history, counted in the rows the list shows: a day's
/// refreshes are one (decided 2026-12-28). It never ends within refreshes:
/// their row counts the whole day.
async fn read_listed_txs(
    daemon: &(dyn Daemon + Sync + Send),
    before: u32,
    before_txid: Option<Txid>,
) -> Result<HistoryPage, DaemonError> {
    let (txs, next_cursor) = read_rows(
        |before, before_txid| async move {
            let page = daemon
                .list_history_page(before, before_txid, HISTORY_EVENT_PAGE_SIZE)
                .await?;
            Ok::<_, DaemonError>((page.txs, page.next_cursor))
        },
        before,
        before_txid,
        |tx| tx.txid,
        |txs| {
            view::transactions::confirmed_rows(txs) >= HISTORY_EVENT_PAGE_SIZE as usize
                && !txs.last().is_some_and(view::transactions::is_refresh)
        },
    )
    .await?;
    Ok(HistoryPage { txs, next_cursor })
}

impl State for TransactionsPanel {
    fn page_key(&self) -> usize {
        usize::from(self.selected_tx.is_some())
    }

    fn view<'a>(&'a self, cache: &'a Cache) -> Element<'a, view::Message> {
        match &self.selected_tx {
            Some(tx) => self.tx_view(cache, tx),
            None => self.list_view(cache),
        }
    }

    fn update(
        &mut self,
        daemon: Arc<dyn Daemon + Sync + Send>,
        _cache: &Cache,
        message: Message,
    ) -> Task<Message> {
        match message {
            Message::HistoryTransactions(res) => match res {
                Err(e) => self.warning = Some(e),
                Ok(page) => {
                    self.warning = None;
                    self.txs = page.txs;
                    self.next_cursor = page.next_cursor;
                    self.is_last_page = page.next_cursor.is_none();
                    return self.fetch_prices(_cache);
                }
            },
            Message::HistoryTransactionsExtension(res) => match res {
                Err(e) => self.warning = Some(e),
                Ok(page) => {
                    self.processing = false;
                    self.warning = None;
                    self.next_cursor = page.next_cursor;
                    self.is_last_page = page.next_cursor.is_none();
                    let txs = page.txs;
                    if let Some(tx) = txs.first() {
                        if let Some(position) = self.txs.iter().position(|tx2| tx2.txid == tx.txid)
                        {
                            let len = self.txs.len();
                            for tx in txs {
                                if !self.txs[position..len]
                                    .iter()
                                    .any(|tx2| tx2.txid == tx.txid)
                                {
                                    self.txs.push(tx);
                                }
                            }
                        } else {
                            self.txs.extend(txs);
                        }
                    }
                    return self.fetch_prices(_cache);
                }
            },
            Message::RbfModal(tx, is_cancel, res) => match res {
                Ok(descendant_txids) => {
                    let modal = CreateRbfModal::new(*tx, is_cancel, descendant_txids);
                    self.modal = TransactionsModal::CreateRbf(modal);
                }
                Err(e) => {
                    self.warning = e.into();
                }
            },
            Message::View(view::Message::Reload) | Message::View(view::Message::Close) => {
                return self.reload(daemon, self.wallet.clone());
            }
            Message::View(view::Message::FoldRefreshes(day)) => {
                if !self.unfolded.remove(&day) {
                    self.unfolded.insert(day);
                }
            }
            Message::View(view::Message::Select(i)) => {
                self.selected_tx = self.txs.get(i).cloned();
                self.rbf_check = None;
                // Clear modal if it's for a different tx.
                if let TransactionsModal::CreateRbf(modal) = &self.modal {
                    if Some(modal.tx.tx.compute_txid())
                        != self
                            .selected_tx
                            .as_ref()
                            .map(|selected| selected.tx.compute_txid())
                    {
                        self.modal = TransactionsModal::None;
                    }
                }
                // Sanity check the replacement candidate while its details are displayed,
                // so that the replacement actions can be disabled if it cannot be
                // replaced.
                if let Some(tx) = self
                    .selected_tx
                    .as_ref()
                    .filter(|tx| tx.time.is_none() && tx.wallet_tx.fee().is_some())
                {
                    return Self::check_rbf_task(daemon, tx.txid);
                }
            }
            Message::View(view::Message::CreateRbf(view::CreateRbfMessage::Cancel)) => {
                self.modal = TransactionsModal::None;
            }
            Message::View(view::Message::CreateRbf(view::CreateRbfMessage::New(is_cancel))) => {
                if let Some(tx) = &self.selected_tx {
                    if tx.wallet_tx.fee().is_some() {
                        let tx = tx.clone();
                        let outpoints: Vec<_> = (0..tx.tx.output.len())
                            .map(|vout| {
                                OutPoint::new(
                                    tx.tx.compute_txid(),
                                    vout.try_into()
                                        .expect("number of transaction outputs must fit in u32"),
                                )
                            })
                            .collect();
                        return Task::perform(
                            async move {
                                let res = daemon
                                    .list_coins(&[CoinStatus::Spending], &outpoints)
                                    .await
                                    .map(|res| {
                                        res.coins
                                            .iter()
                                            .filter_map(|c| c.spend_info.map(|info| info.txid))
                                            .collect()
                                    })
                                    .map_err(|e| e.into());
                                (Box::new(tx), is_cancel, res)
                            },
                            |(tx, is_cancel, res)| Message::RbfModal(tx, is_cancel, res),
                        );
                    }
                }
            }
            Message::View(view::Message::Label(_, _)) | Message::LabelsUpdated(_) => {
                match self.labels_edited.update(
                    daemon,
                    message,
                    self.txs
                        .iter_mut()
                        .map(|tx| tx as &mut dyn LabelsLoader)
                        .chain(
                            self.selected_tx
                                .iter_mut()
                                .map(|tx| tx as &mut dyn LabelsLoader),
                        ),
                ) {
                    Ok(cmd) => {
                        return cmd;
                    }
                    Err(e) => {
                        self.warning = Some(e);
                    }
                };
            }
            Message::View(view::Message::Next) => {
                if let Some(cursor) = self.next_cursor {
                    let daemon = daemon.clone();
                    self.processing = true;
                    return Task::perform(
                        async move {
                            Ok(read_listed_txs(&*daemon, cursor.time, Some(cursor.txid)).await?)
                        },
                        Message::HistoryTransactionsExtension,
                    );
                }
            }
            Message::View(view::Message::TaliaStatement(talia_statement::Action::Open)) => {
                if self.statement.is_none() {
                    self.warning = None;
                    self.statement = Some(StatementPage::new(&self.wallet, _cache.network));
                    return StatementPage::load(daemon);
                }
            }
            Message::View(view::Message::TaliaStatement(action)) => {
                if let Some(page) = &mut self.statement {
                    let (task, done) = page.update(action);
                    if done {
                        self.statement = None;
                    }
                    return task;
                }
            }
            Message::TaliaStatement(event) => {
                if let Some(page) = &mut self.statement {
                    if let Some(e) = page.on_event(event) {
                        self.warning = Some(e);
                    }
                }
            }
            _ => {
                return match &mut self.modal {
                    TransactionsModal::CreateRbf(modal) => modal.update(daemon, _cache, message),
                    TransactionsModal::None => Task::none(),
                };
            }
        };
        Task::none()
    }

    fn reload(
        &mut self,
        daemon: Arc<dyn Daemon + Sync + Send>,
        _wallet: Arc<Wallet>,
    ) -> Task<Message> {
        self.selected_tx = None;
        self.statement = None;
        let now: u32 = now().as_secs().try_into().unwrap();
        Task::batch(vec![Task::perform(
            async move {
                let page = read_listed_txs(&*daemon, now, None).await?;

                let mut txs = daemon.list_pending_txs().await?;
                txs.extend(page.txs);
                Ok(HistoryPage {
                    txs,
                    next_cursor: page.next_cursor,
                })
            },
            Message::HistoryTransactions,
        )])
    }
}

impl From<TransactionsPanel> for Box<dyn State> {
    fn from(s: TransactionsPanel) -> Box<dyn State> {
        Box::new(s)
    }
}

#[derive(Debug)]
pub struct CreateRbfModal {
    /// Transaction to replace.
    tx: model::HistoryTransaction,
    /// Whether to cancel or bump fee.
    is_cancel: bool,
    /// Min feerate required for RBF.
    min_feerate_vb: u64,
    /// Talia: the rate the transaction pays now, and its size, for the
    /// dialog's line under the new rate (decided 2026-12-01).
    prev_feerate_vb: u64,
    vsize: u64,
    /// IDs of any transactions from this wallet that are direct descendants of
    /// the transaction to be replaced.
    descendant_txids: HashSet<Txid>,
    /// Feerate form value.
    feerate_val: form::Value<String>,
    /// Parsed feerate.
    feerate_vb: Option<u64>,
    /// Replacement transaction ID.
    replacement_txid: Option<Txid>,

    processing: bool,
    warning: Option<Error>,
}

impl CreateRbfModal {
    fn new(
        tx: model::HistoryTransaction,
        is_cancel: bool,
        descendant_txids: HashSet<Txid>,
    ) -> Self {
        let vsize: u64 = tx.tx.vsize().try_into().expect("vsize must fit in u64");
        let prev_feerate_vb = tx
            .wallet_tx
            .fee()
            .expect("rbf should only be used on a transaction with fee amount set")
            .to_sat()
            .checked_div(vsize)
            .expect("transaction vsize must be positive");
        let min_feerate_vb = prev_feerate_vb
            .checked_add(BITCOIN_CORE_INCREMENTAL_RELAY_FEERATE_VB)
            .unwrap();
        Self {
            tx,
            is_cancel,
            min_feerate_vb,
            prev_feerate_vb,
            vsize,
            descendant_txids,
            feerate_val: form::Value {
                valid: true,
                warning: None,
                value: min_feerate_vb.to_string(),
            },
            // For cancel, we let `rbfpsbt` set the feerate.
            feerate_vb: if is_cancel {
                None
            } else {
                Some(min_feerate_vb)
            },
            replacement_txid: None,
            warning: None,
            processing: false,
        }
    }

    /// Talia: what Speed up says under its field (decided 2026-12-01): the
    /// rate the transaction pays now, and the network fee at the rate typed,
    /// about: the replacement may take another coin. A typo of 120 for 12
    /// was only seen on the replacement draft's page.
    fn rates(&self) -> view::transaction::RbfRates {
        view::transaction::RbfRates {
            now: self.prev_feerate_vb,
            new_fee: self
                .feerate_vb
                .and_then(|rate| rate.checked_mul(self.vsize))
                .map(liana::miniscript::bitcoin::Amount::from_sat),
        }
    }

    fn update(
        &mut self,
        daemon: Arc<dyn Daemon + Sync + Send>,
        _cache: &Cache,
        message: Message,
    ) -> Task<Message> {
        match message {
            Message::View(view::Message::CreateRbf(view::CreateRbfMessage::FeerateEdited(s))) => {
                self.warning = None;
                if let Ok(value) = s.parse::<u64>() {
                    self.feerate_val.valid =
                        value >= self.min_feerate_vb && value <= MAX_FEERATE_VB;
                    if self.feerate_val.valid {
                        self.feerate_vb = Some(value);
                    }
                } else {
                    self.feerate_val.valid = false;
                }
                if !self.feerate_val.valid {
                    self.feerate_vb = None;
                }
                self.feerate_val.value = s; // save form value even if it cannot be parsed
            }
            Message::RbfPsbt(res) => {
                self.processing = false;
                match res {
                    Ok(txid) => {
                        self.replacement_txid = Some(txid);
                    }
                    Err(e) => self.warning = Some(e),
                }
            }
            Message::View(view::Message::CreateRbf(view::CreateRbfMessage::Confirm)) => {
                self.warning = None;
                self.processing = true;
                return Task::perform(
                    rbf(daemon, self.tx.clone(), self.is_cancel, self.feerate_vb),
                    Message::RbfPsbt,
                );
            }
            _ => {}
        }
        Task::none()
    }
    fn view<'a>(&'a self, content: Element<'a, view::Message>) -> Element<'a, view::Message> {
        let modal = Modal::new(
            content,
            view::transaction::create_rbf_modal(
                self.is_cancel,
                &self.descendant_txids,
                &self.feerate_val,
                self.replacement_txid,
                self.warning.as_ref(),
                self.processing,
                self.rates(),
            ),
        );
        if self.processing {
            modal
        } else {
            modal.on_blur(Some(view::Message::CreateRbf(
                view::CreateRbfMessage::Cancel,
            )))
        }
        .into()
    }
}

async fn rbf(
    daemon: Arc<dyn Daemon + Sync + Send>,
    previous_tx: model::HistoryTransaction,
    is_cancel: bool,
    feerate_vb: Option<u64>,
) -> Result<Txid, Error> {
    let previous_txid = previous_tx.tx.compute_txid();
    let psbt = match daemon
        .rbf_psbt(&previous_txid, is_cancel, feerate_vb)
        .await?
    {
        CreateSpendResult::Success { psbt, .. } => psbt,
        CreateSpendResult::InsufficientFunds { missing } => {
            return Err(
                SpendCreationError::CoinSelection(liana::spend::InsufficientFunds { missing })
                    .into(),
            );
        }
    };

    if !is_cancel {
        let mut labels = HashMap::<LabelItem, Option<String>>::new();
        let new_txid = psbt.unsigned_tx.compute_txid();
        for item in previous_tx.labelled() {
            if let Some(label) = previous_tx.labels.get(&item.to_string()) {
                match item {
                    LabelItem::Txid(_) => {
                        labels.insert(new_txid.into(), Some(label.to_string()));
                    }
                    LabelItem::OutPoint(o) => {
                        if let Some(previous_output) = previous_tx.tx.output.get(o.vout as usize) {
                            for (vout, output) in psbt.unsigned_tx.output.iter().enumerate() {
                                if output.script_pubkey == previous_output.script_pubkey {
                                    labels.insert(
                                        LabelItem::OutPoint(OutPoint {
                                            txid: new_txid,
                                            vout: vout as u32,
                                        }),
                                        Some(label.to_string()),
                                    );
                                }
                            }
                        }
                    }
                    // Address label is already in database
                    LabelItem::Address(_) => {}
                }
            }
        }

        daemon.update_labels(&labels).await?;
    }

    daemon.update_spend_tx(&psbt).await?;
    Ok(psbt.unsigned_tx.compute_txid())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::daemon::client::Lianad;
    use crate::utils::mock::Daemon as MockDaemon;
    use liana::miniscript::bitcoin::{
        absolute::LockTime, transaction::Version, Address, Amount, Network, ScriptBuf, Sequence,
        Transaction, TxIn, TxOut, Witness,
    };
    use std::{collections::BTreeMap, str::FromStr};

    /// Talia: Speed up says the rate the transaction pays now and, for a
    /// rate that can be used, the network fee at it (decided 2026-12-01).
    #[test]
    fn speed_up_says_the_rate_now_and_the_fee_at_the_new_one() {
        let outpoint = OutPoint::from_str(
            "fa5bf9974ae9ab08b64da24f17e80a5689540a7e73335faea05bbc563bfe31cd:1",
        )
        .unwrap();
        let coin: model::Coin = serde_json::from_value(serde_json::json!({
            "amount": 100_000,
            "outpoint": outpoint.to_string(),
            "address": "tb1qjeqflw8e3rn60mc6x6c2ece3ekufv4xeytjtu35hwpctrmgn4w0s3dcxh5",
            "block_height": 900,
            "derivation_index": 0,
            "is_immature": false,
            "is_change": false,
            "is_from_self": false,
        }))
        .unwrap();
        let to =
            Address::from_str("tb1qk59m7lq0ljkssjws36c99qzr8d9u66mevzcy53pz8m45ece8qhzs6alndx")
                .unwrap()
                .assume_checked();
        let tx = Transaction {
            version: Version::TWO,
            lock_time: LockTime::ZERO,
            input: vec![TxIn {
                previous_output: outpoint,
                script_sig: ScriptBuf::new(),
                sequence: Sequence::ENABLE_RBF_NO_LOCKTIME,
                witness: Witness::new(),
            }],
            output: vec![TxOut {
                value: Amount::from_sat(90_000),
                script_pubkey: to.script_pubkey(),
            }],
        };
        let vsize = tx.vsize() as u64;
        let history = model::HistoryTransaction::new(
            tx,
            Some(1),
            Some(1),
            vec![coin],
            BTreeMap::new(),
            Network::Testnet,
            liana::label::Label::None,
        );
        let mut modal = CreateRbfModal::new(history, false, HashSet::new());
        let now = 10_000 / vsize;
        // The rate typed at first is the least one that replaces it.
        assert_eq!(modal.rates().now, now);
        assert_eq!(
            modal.rates().new_fee,
            Some(Amount::from_sat((now + 1) * vsize))
        );

        let daemon: Arc<dyn Daemon + Sync + Send> =
            Arc::new(Lianad::new(MockDaemon::new(Vec::new()).run()));
        let cache = Cache::default();
        let mut typed = |rate: &str| {
            let _ = modal.update(
                daemon.clone(),
                &cache,
                Message::View(view::Message::CreateRbf(
                    view::CreateRbfMessage::FeerateEdited(rate.to_string()),
                )),
            );
            modal.rates()
        };
        let rates = typed("1200");
        assert_eq!(rates.new_fee, None);
        assert_eq!(rates.now, now);
        let rates = typed("900");
        assert_eq!(rates.new_fee, Some(Amount::from_sat(900 * vsize)));
        assert!(rates.line().contains(&now.to_string()));
        assert_eq!(typed("12x").new_fee, None);
    }
}
