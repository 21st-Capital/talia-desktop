use liana_ui::component::panels::spend::FeeLevel;

use crate::{
    app::menu::Menu,
    app::view::FiatAmountConverter,
    export::ImportExportMessage,
    node::bitcoind::RpcAuthType,
    services::fiat::{Currency, PriceSource},
};
use liana::miniscript::bitcoin::{
    bip32::{ChildNumber, Fingerprint},
    Address, OutPoint,
};
use liana_i18n::SupportedLocale;

pub trait Close {
    fn close() -> Self;
}

/// Talia: what a window's signing-device guide is told (decided 2026-11-30).
#[derive(Debug, Clone)]
pub enum DeviceMessage {
    /// How to start the device of this key.
    Key(Fingerprint),
    /// An answer in "Which device?".
    Guide(crate::view::device::Message),
    /// Back to the window's own list.
    Back,
    /// The device's last word has shown long enough.
    Ended,
    /// Talia: the "Rename this key?" dialog after "Replace device" (decided
    /// 2026-12-01): the label typed, "Save", and "Keep name".
    Rename(String),
    SaveName,
    KeepName,
    /// Talia: "This key is on a Coldcard": "Replace" and "Keep" (decided
    /// 2026-12-02).
    ReplaceDevice,
    KeepDevice,
    /// Talia: how a Coldcard Q signs, as the client answers (decided
    /// 2026-12-01).
    Link(liana_ui::component::device::Link),
    /// Its QR route: show it the vault, and "Saved" once it holds it.
    ShowVault,
    VaultSaved,
}

#[derive(Debug, Clone)]
pub enum Message {
    Scroll(f32),
    Reload,
    Clipboard(String),
    Menu(Menu),
    /// Talia: the arrow on the menu's edge hides the menu or brings it back
    /// (decided 2026-11-30).
    ToggleSidebar,
    /// Talia: the eye beside the Vault page's balance (decided 2026-12-02).
    ToggleBalances,
    Close,
    Select(usize),
    SelectPayment(OutPoint),
    /// Talia: Transactions: a day's refreshes are shown one by one, or folded
    /// into one row again (decided 2026-12-28).
    FoldRefreshes(liana_ui::component::ledger::Day),
    /// Talia: Coins: this coin is picked, or no longer (decided 2026-12-28).
    PickCoin(OutPoint),
    /// Talia: Coins: Send opens with the picked coins (decided 2026-12-28).
    SendPickedCoins,
    Label(Vec<String>, LabelMessage),
    NextReceiveAddress,
    NewAddress(NewAddressMessage),
    ToggleHideConfirmedPsbts,
    Settings(SettingsMessage),
    CreateSpend(CreateSpendMessage),
    Spend(SpendTxMessage),
    Next,
    Previous,
    SelectHardwareWallet(usize),
    /// Talia: the signing-device guide (decided 2026-11-30).
    Device(DeviceMessage),
    /// Talia: a step with a Krux, its code and the camera.
    Krux(crate::talia_krux::Message),
    CreateRbf(CreateRbfMessage),
    ShowAddressQrCode(AddressQrSource),
    ShowQrOptSection(bool),
    ImportExport(ImportExportMessage),
    HideRescanWarning,
    ExportPsbt,
    ImportPsbt,
    OpenUrl(String),
    /// Talia: the 21st Capital account in Settings (app/talia_account).
    TaliaAccount(crate::app::talia_account::Action),
    /// Talia: "Ask 21st Capital to co-sign" (app/talia_cosign).
    TaliaCosign(crate::app::talia_cosign::Action),
    /// Talia: "Use this layer" (app/talia_layers).
    TaliaLayers(crate::app::talia_layers::Action),
    /// Talia: "Ask 21st Capital to rescue" (app/talia_rescue).
    TaliaRescue(crate::app::talia_rescue::Action),
    /// Talia: Refresh Coins (app/talia_refresh).
    TaliaRefresh(crate::app::talia_refresh::Action),
    /// Talia: the scanner window on Send (app/talia_send_scan).
    TaliaSendScan(crate::app::talia_send_scan::Action),
    /// Talia: the account statement's page (app/talia_statement).
    TaliaStatement(crate::app::talia_statement::Action),
    /// Talia: Settings > Import/Export opens the account statement on the
    /// Transactions page (decided 2026-12-01).
    OpenStatement,
    /// Talia: the address Receive shows (decided 2026-11-30).
    Addresses(AddressesMessage),
    /// Talia: Reconnect on the notice of a vault open without its node (decided
    /// 2026-11-30).
    ReconnectNode,
}

#[derive(Debug, Clone)]
pub enum AddressesMessage {
    /// Show this address, named by its derivation index, with its QR code.
    Open(ChildNumber),
    /// From an address picked in the list back to the newest.
    Back,
    /// Show the address on a signing device.
    Verify,
}

impl Close for Message {
    fn close() -> Self {
        Self::Close
    }
}

#[derive(Debug, Clone)]
pub enum LabelMessage {
    Edit,
    Edited(String),
    Cancel,
    Confirm,
}

#[derive(Debug, Clone)]
pub enum AddressQrSource {
    WithIndex(Address, ChildNumber), // specter DIY: QR includes the index
}

#[derive(Debug, Clone)]
pub enum NewAddressMessage {
    LabelEdited(String),
    Confirm,
    Close,
}

/// Talia: Send in two pages (decided 2026-12-28), as the iPhone asks one
/// thing after the other: who gets the coins and how much, then the network
/// fee and what is about to be signed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SendPage {
    #[default]
    Payments,
    Fee,
}

#[derive(Debug, Clone)]
pub enum CreateSpendMessage {
    /// Talia: to the other of Send's two pages (decided 2026-12-28).
    ShowPage(SendPage),
    AddRecipient,
    /// Talia: read this recipient's address with the camera (decided
    /// 2026-11-30).
    ScanAddress(usize),
    /// Talia: fill this recipient from the clipboard (decided 2026-11-30),
    /// and what the clipboard held.
    PasteAddress(usize),
    AddressPasted(usize, Option<String>),
    /// Talia: something was typed in this recipient's empty address field;
    /// it is never taken (decided 2026-11-30).
    AddressTyped(usize),
    TxLabelEdited(String),
    DeleteRecipient(usize),
    SelfTransfer,
    SelectCoin(usize),
    RecipientEdited(usize, &'static str, String),
    RecipientFiatAmountEdited(usize, String, FiatAmountConverter),
    /// Talia: ⇅ on the amount chip, money to BTC and back (decided
    /// 2026-11-30).
    SwapAmountUnit(usize),
    /// Talia: a payment request's amount, which is in BTC, shows in BTC
    /// (decided 2026-11-30).
    ShowAmountInBtc(usize),
    FeerateEdited(String),
    FeeModeManual,
    FeeModeSmart,
    SelectFeeLevel(FeeLevel),
    SelectPath(usize),
    Generate,
    SendMaxToRecipient(usize),
    Clear,
    /// Talia: fold or unfold Coin Control (decided 2026-11-30).
    ToggleCoinControl,
}

#[derive(Debug, Clone)]
pub enum SpendTxMessage {
    Delete,
    Sign,
    /// Talia: a key's own Sign on the draft's page (decided 2026-11-30):
    /// the signing window opens on that key.
    SignWith(Fingerprint),
    Broadcast,
    /// Talia: "Try again" after a new payment's draft could not save itself
    /// (app/talia_autosave).
    Save,
    Confirm,
    Cancel,
    SelectHotSigner,
}

/// Talia: the servers a vault can use (decided 2026-12-26).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerChoice {
    /// One of the public servers Talia lists.
    Public,
    /// The client's own Electrum server.
    Electrum,
    /// The client's own Bitcoin Core node.
    BitcoinCore,
    /// An account on Liana Connect.
    LianaConnect,
}

/// Talia: signing in to Liana Connect in Settings > Server (decided
/// 2026-12-26).
#[derive(Debug, Clone)]
pub enum ConnectFormMessage {
    /// A sign-in kept on this computer, or `None` for another email.
    Pick(Option<String>),
    EmailEdited(String),
    CodeEdited(String),
    ResendCode,
    ChangeEmail,
    Submit,
}

#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone)]
pub enum SettingsMessage {
    EditBitcoindSettings,
    /// Talia: Settings > Server, the kind of server picked for the vault
    /// (decided 2026-12-26).
    ChooseServer(ServerChoice),
    ConnectForm(ConnectFormMessage),
    BitcoindSettings(SettingsEditMessage),
    ElectrumSettings(SettingsEditMessage),
    RescanSettings(SettingsEditMessage),
    ImportExport(ImportExportMessage),
    EditRemoteBackendSettings,
    RemoteBackendSettings(RemoteBackendSettingsMessage),
    EditWalletSettings,
    ImportExportSection,
    ExportEncryptedDescriptor,
    EncryptedBackupPrivacyMode(bool),
    ExportPlaintextDescriptor,
    ExportTransactions,
    ExportLabels,
    ExportWallet,
    ImportWallet,
    AboutSection,
    RegisterWallet,
    FingerprintAliasEdited(Fingerprint, String),
    /// Talia: "Replace" or "Choose" beside a key on Settings > Vault: the
    /// device list for that key (decided 2026-12-01).
    ChooseKeyDevice(Fingerprint),
    WalletAliasEdited(String),
    Save,
    GeneralSection,
    Fiat(FiatMessage),
    LanguageEdited(SupportedLocale),
    /// The signed "new version" notice switched on or off (decided 2026-11-30).
    UpdateNoticeEdited(bool),
    /// Talia: System, Light or Dark picked in General (decided 2026-12-01).
    AppearanceEdited(liana_ui::theme::Appearance),
    /// Talia Desktop: the wallet backup as a QR code for Talia on the iPhone.
    TaliaBackupQr(crate::app::view::settings::talia_backup_qr::TaliaBackupQrMessage),
    /// Talia: Settings > Lock, the vault's lock (decided 2026-12-01).
    LockSection,
    Lock(crate::talia_lock::settings::Message),
}

impl From<SettingsMessage> for Message {
    fn from(value: SettingsMessage) -> Self {
        Message::Settings(value)
    }
}

#[derive(Debug, Clone)]
pub enum RemoteBackendSettingsMessage {
    EditInvitationEmail(String),
    SendInvitation,
}

#[derive(Debug, Clone)]
pub enum SettingsEditMessage {
    Select,
    FieldEdited(&'static str, String),
    ValidateDomainEdited(bool),
    BitcoindRpcAuthTypeSelected(RpcAuthType),
    Cancel,
    Confirm,
    Clipboard(String),
}

#[derive(Debug, Clone)]
pub enum CreateRbfMessage {
    New(bool),
    FeerateEdited(String),
    Cancel,
    Confirm,
}

#[derive(Debug, Clone)]
pub enum FiatMessage {
    Enable(bool),
    SourceEdited(PriceSource),
    CurrencyEdited(Currency),
}

impl From<FiatMessage> for Message {
    fn from(msg: FiatMessage) -> Self {
        Message::Settings(SettingsMessage::Fiat(msg))
    }
}
