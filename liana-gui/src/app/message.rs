use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use lianad::commands::CreateRecoveryWarning;

use liana::miniscript::bitcoin::{
    bip32::{ChildNumber, Fingerprint},
    psbt::Psbt,
    Address, Txid,
};
use lianad::config::{BitcoinBackend, Config as DaemonConfig};

use crate::{
    app::{
        cache::{DaemonCache, FiatPrice},
        error::Error,
        talia_sent::Replaces,
        talia_server::{
            sign_in::{self, CodeSent, SignedIn},
            Opened,
        },
        view,
        wallet::Wallet,
    },
    daemon::{model::*, FeerateEstimate},
    export::ImportExportMessage,
    hw::HardwareWalletMessage,
    node::bitcoind::Bitcoind,
    services::fiat::{
        api::{ListCurrenciesResult, PriceApiError},
        PriceSource,
    },
};

#[derive(Debug)]
pub enum Message {
    Tick,
    RedirectLianaConnectLogin,
    UpdateDaemonCache(Result<DaemonCache, Error>),
    CacheUpdated,
    RbfChecked(Result<CheckRbfResult, String>),
    Fiat(FiatMessage),
    /// Talia: the Send screen's fee presets fetched from mempool.space (`None` = no answer).
    TaliaFees(Option<FeerateEstimate>),
    /// Talia: sent to the open panel when the fee presets in the cache changed.
    FeePresetsUpdated,
    /// Talia: a new payment's draft saved by itself (app/talia_autosave).
    TaliaAutoSave(crate::app::talia_autosave::Event),
    /// Talia: the 21st Capital account in Settings (app/talia_account).
    TaliaAccount(crate::app::talia_account::Event),
    /// Talia: "Ask 21st Capital to co-sign" (app/talia_cosign).
    TaliaCosign(crate::app::talia_cosign::Event),
    /// Talia: a payment built again for a later layer (app/talia_layers).
    TaliaLayers(crate::app::talia_layers::Event),
    /// Talia: "Ask 21st Capital to rescue" (app/talia_rescue).
    TaliaRescue(crate::app::talia_rescue::Event),
    /// Talia: Refresh Coins (app/talia_refresh).
    TaliaRefresh(crate::app::talia_refresh::Event),
    /// Talia: the camera on Send (app/talia_send_scan).
    TaliaSendScan(crate::app::talia_send_scan::Event),
    /// Talia: the account statement (app/talia_statement).
    TaliaStatement(crate::app::talia_statement::Event),
    UpdatePanelCache(/* is current panel */ bool),
    /// Talia: the node was tried again, with the managed node if it was started
    /// again (decided 2026-11-30).
    NodeReconnected(Option<Bitcoind>, Result<(), Error>),
    View(view::Message),
    /// Talia: a vault leaves Liana Connect for this server, or goes to this
    /// account there, and the vault open on it (decided 2026-12-26).
    LeaveConnect(Box<BitcoinBackend>),
    JoinConnect(Box<SignedIn>),
    ServerChanged(Result<Box<Opened>, Error>),
    /// Talia: signing in to Liana Connect in Settings > Server.
    ConnectCodeSent(Result<CodeSent, sign_in::Error>),
    ConnectSignedIn(Result<Box<SignedIn>, sign_in::Error>),
    LoadDaemonConfig(Box<DaemonConfig>),
    DaemonConfigLoaded(Result<(), Error>),
    LoadWallet(Box<Wallet>),
    Info(Result<GetInfoResult, Error>),
    /// A new address, its index, and whether its note was saved.
    ReceiveAddress(Result<(Address, ChildNumber, bool), Error>),
    /// The addresses Receive offers, and the number of the request
    /// (`used_addresses::ListGate`).
    RevealedAddresses(Result<ListRevealedAddressesResult, Error>, u64),
    /// Talia: every used address of the vault, for Send (decided
    /// 2026-12-07).
    UsedAddresses(Result<crate::app::used_addresses::UsedAddresses, Error>),
    Coins(Result<Vec<Coin>, Error>),
    /// When we want both coins and tip height together.
    CoinsTipHeight(Result<Vec<Coin>, Error>, Result<i32, Error>),
    Labels(Result<HashMap<String, String>, Error>),
    SpendTxs(Result<Vec<SpendTx>, Error>),
    Psbt(Result<(Psbt, Vec<CreateRecoveryWarning>), Error>),
    RbfPsbt(Result<Txid, Error>),
    Recovery(Result<SpendTx, Error>),
    Signed(Fingerprint, Result<Psbt, Error>),
    /// Talia: prices of past days arrived for the history's rows (decided
    /// 2026-11-30): the rows are drawn again. `HistoricalPricesNone`: none.
    HistoricalPrices,
    HistoricalPricesNone,
    /// Talia: a device registered the vault on its way to signing or to
    /// showing an address (decided 2026-11-30).
    RegisteredFirst(Fingerprint, Result<Arc<Wallet>, Error>),
    /// Talia: ask the device again, while a Coldcard waits for the client to
    /// confirm the vault it was just sent (decided 2026-12-01).
    AskDeviceAgain(Fingerprint),
    /// Talia: the device asked to sign or register has not answered this
    /// ask, counted by the window, for minutes (decided 2026-12-01).
    DeviceSilent(Fingerprint, u32),
    /// Talia: a key's new label, saved from the "Rename this key?" dialog
    /// (decided 2026-12-01).
    KeyRenamed(Fingerprint, Result<String, Error>),
    WalletUpdated(Result<Arc<Wallet>, Error>),
    /// Talia: whether a Coldcard that was sent the vault holds it now, the
    /// vault with its name kept when it does (decided 2026-12-01).
    VaultOnDevice(Fingerprint, Result<(Arc<Wallet>, bool), Error>),
    Updated(Result<(), Error>),
    Saved(Result<(), Error>),
    /// A device's answer to showing an address: the address it was asked to
    /// show travels with it, so a late answer about another address is
    /// never taken for this one (decided 2026-12-01).
    Verified(Fingerprint, Address, Result<(), Error>),
    StartRescan(Result<(), Error>),
    HardwareWallets(HardwareWalletMessage),
    HistoryTransactionsExtension(Result<HistoryPage, Error>),
    HistoryTransactions(Result<HistoryPage, Error>),
    Payments(Result<PaymentsPage, Error>),
    PaymentsExtension(Result<PaymentsPage, Error>),
    Payment(Result<(HistoryTransaction, usize), Error>),
    LabelsUpdated(Result<HashMap<String, Option<String>>, Error>),
    /// The transactions a draft would replace, before "Send" is asked.
    BroadcastModal(Result<Replaces, Error>),
    /// Talia: the network's answer to a transaction being sent, with what it
    /// replaces (decided 2026-12-30). It names its transaction, so a late
    /// answer is never taken for another draft's.
    Broadcast(Txid, Box<Replaces>, Result<(), Error>),
    RbfModal(Box<HistoryTransaction>, bool, Result<HashSet<Txid>, Error>),
    Export(ImportExportMessage),
}

impl From<ImportExportMessage> for Message {
    fn from(value: ImportExportMessage) -> Self {
        Message::View(view::Message::ImportExport(value))
    }
}

#[derive(Debug)]
pub enum FiatMessage {
    GetPriceResult(FiatPrice, Option<FeerateEstimate>),
    ListCurrencies(PriceSource),
    ListCurrenciesResult(PriceSource, Result<ListCurrenciesResult, PriceApiError>),
    SaveChanges,
    ValidateCurrencySetting,
}

impl From<FiatMessage> for Message {
    fn from(value: FiatMessage) -> Self {
        Message::Fiat(value)
    }
}
