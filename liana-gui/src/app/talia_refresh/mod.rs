//! Refresh Coins: the private refresh as one sitting, on a page of its own
//! (decided 2026-11-30).
//!
//! A refresh moves coins back to this vault so that the clocks of its later
//! layers (heirs, Rescue) start again. This page does it as Talia for iPhone
//! does, whose logic was tested many times on real vaults and is ported here
//! as it is (`RefreshSessionScreen.tsx`, `SendScreen.tsx`'s separate
//! refresh, `PendingCosignScreen.tsx`'s `sendBatch`, `services/cosign.ts`):
//!
//!   1. Every coin gets its own transaction back to a fresh address of this
//!      vault, so nothing on the public chain ties the coins together. A
//!      coin that cannot get one (too small to pay its fee) is left out and
//!      named.
//!   2. ONE pass per signing device signs them all: the device asks once per
//!      transaction, the app never gets in between.
//!   3. The client's own keys finish alone whenever they can. Only when the
//!      path wants more, 21st Capital's co-signature is one way on: ONE
//!      emailed code and ONE authenticator code submit every request.
//!   4. ONE button sends them in turn, a breath apart. A failure is reported
//!      for its coin and kept; the others still go.
//!
//! Where the computer differs from the phone: the transactions are drafts in
//! the vault's own database from the moment they are built (as a payment
//! saves itself, app/talia_autosave), so nothing is lost when the window
//! closes; the signing device is the vault's own window ("Sign with the next
//! key"); and the refresh that waits for 21st Capital lives on this page,
//! since the computer has no "Pending transactions".
//!
//! Nothing of Liana's own logic changes: the daemon's create-spend,
//! update-spend and broadcast are the ones Send uses.

pub mod api;
pub mod plan;
pub mod store;
pub mod view;

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use iced::{Subscription, Task};
use liana::{
    descriptors::LianaDescriptor,
    miniscript::bitcoin::{
        bip32::Fingerprint, psbt::Psbt, Address, Amount, Network, OutPoint, Txid,
    },
    spend::{MAX_FEERATE_VB, MIN_FEERATE_VB},
};
use liana_ui::{
    component::{device, form, panels::spend::FeeLevel},
    widget::Element,
};
use lianad::commands::CoinStatus;

use crate::{
    app::{
        cache::Cache,
        error::Error,
        menu::Menu,
        message::Message,
        state::{self, FeeMode, State},
        talia_account::{
            self,
            client::{AccountError, Stored},
        },
        talia_autosave, talia_cosign,
        talia_sent::SessionSent,
        view::{self as app_view, plain_daemon_error},
        wallet::Wallet,
    },
    daemon::{
        model::{Coin, CreateSpendResult, LabelItem},
        Daemon, DaemonError,
    },
    hw::{HardwareWallet, HardwareWallets},
    t,
};

use api::{ServerRequest, ServerStatus, Submitted};
use plan::{Cast, Leg, RefreshPlan, RefreshPlanInput, SkipReason, Skipped};

/// How often the page asks 21st Capital where the requests stand while it
/// is open.
const POLL_EVERY: Duration = Duration::from_secs(60);

/// Which explanation is open behind an info mark.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Info {
    /// "What a refresh does".
    Refresh,
    /// "Why one transaction per coin".
    Separate,
    /// "What your device shows".
    Device,
    /// "Why more than one signature".
    Signatures,
    /// "What happens now".
    Sending,
    /// "What we send".
    WhatWeSend,
}

/// What the page's buttons ask for.
#[derive(Debug, Clone)]
pub enum Action {
    SelectCoin(usize),
    /// Pick every coin, or none when all are picked.
    SelectAll,
    FeeLevel(FeeLevel),
    FeeManual,
    FeerateEdited(String),
    Info(Option<Info>),
    /// "Sign refresh": build one transaction per picked coin.
    Build,
    /// "Some coins were skipped": go on with the others, or not.
    ContinueSkipped,
    CancelSkipped,
    /// "Sign all on your device".
    SignAll,
    /// One step back.
    Back,
    /// "Sign with another key".
    AnotherKey,
    /// "Ask 21st Capital to co-sign".
    AskCosign,
    /// "Email me the confirmation link", and "Resend the email".
    EmailLink,
    EmailCode(String),
    Totp(String),
    /// To Settings, to log in.
    LogIn,
    /// "Send all", "Try again", "Try the rest again".
    SendAll,
    SendAnyway,
    CloseFeeAsk,
    Done,
    /// "Refresh all coins", once every request is co-signed.
    RefreshAll,
    /// "Cancel the session": ask, then withdraw.
    CancelSession,
    ConfirmCancelSession,
    KeepSession,
    /// Talia: "Try again" when the drafts of the refresh with 21st Capital
    /// could not be read (decided 2026-12-01).
    ReadAgain,
}

/// What comes back from the daemon, a device or the network.
#[derive(Debug)]
pub enum Event {
    Built(Result<Built, String>),
    LegSigned {
        fingerprint: Fingerprint,
        index: usize,
        result: Result<Psbt, Error>,
    },
    /// One signed transaction was saved into its draft, or not.
    LegSaved(Txid, Result<(), String>),
    /// The working copies read back from the vault's database after a pass
    /// (`Some` key) or when the page was opened again.
    Absorbed(Option<Fingerprint>, Result<HashMap<Txid, Psbt>, String>),
    OurKeys,
    Account(Result<Stored, AccountError>),
    OtpSent(Result<(), AccountError>),
    Submitted(Result<Submitted, AccountError>),
    /// Talia: the requests looked up after a submit whose answer never
    /// arrived, with that submit's error (decided 2026-12-01).
    LookedUp(AccountError, Result<Vec<ServerRequest>, AccountError>),
    Mine(Result<Vec<ServerRequest>, AccountError>),
    /// The drafts of the refresh that waits for 21st Capital.
    WaitingDrafts(Result<HashMap<Txid, Psbt>, String>),
    LegSent {
        index: usize,
        result: Result<(), String>,
    },
    /// The ids of the requests withdrawn at 21st Capital, how many were
    /// asked, and whether the account was signed out.
    Withdrawn(Vec<String>, usize, bool),
    /// Talia: the vault registered on a key's device on the way to its pass
    /// (decided 2026-12-01), as in the signing window.
    RegisteredFirst(Fingerprint, Result<Arc<Wallet>, Error>),
    /// A Coldcard confirming the vault on its screen is asked again.
    AskAgain(Fingerprint),
}

/// What building answered.
#[derive(Debug, Clone)]
pub struct Built {
    pub legs: Vec<Leg>,
    pub skipped: Vec<Skipped>,
    /// How many coins were picked.
    pub total: usize,
}

/// The steps of the session, in the iPhone's order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// The coins, Priority and Confirm.
    Pick,
    /// "Refresh N coins in one session".
    Summary,
    /// "Sign the whole session on one device".
    Sign,
    /// "N more signatures to go": another own key, or 21st Capital.
    Choose,
    /// "Request 21st Capital co-signature".
    Cosign,
    /// "The session is with 21st Capital".
    Requested,
    /// "Ready to send", and the sending itself.
    Sending,
    Sent,
}

/// Where the co-signing request stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodeStep {
    Intro,
    Email,
    Authenticator,
}

/// The pass under way on ONE key: the transactions it has signed so far,
/// kept across a Try again on the same key, so a decline or a dropped cable
/// on the third never asks for the first two again.
#[derive(Debug, Clone)]
pub struct Pass {
    pub fingerprint: Fingerprint,
    pub signed: Vec<Option<Psbt>>,
}

/// The signing window of the session.
pub struct SignStep {
    pub hws: HardwareWallets,
    pub signing: HashSet<Fingerprint>,
    pub pass: Option<Pass>,
    /// The transaction on the device now.
    pub index: usize,
    pub error: Option<Error>,
    pub guide: Option<Fingerprint>,
    pub picked: HashMap<Fingerprint, device::Model>,
    /// The "Which device?" list of the key asked about, as the signing
    /// window keeps it.
    pub picking: crate::view::device::Picked,
    pub facts: device::Facts,
    /// Every transaction is back and the signatures are being checked.
    pub checking: bool,
    /// Talia: "Rename this key?", after "Replace device" gave the key
    /// another device (decided 2026-12-01).
    pub rename: Option<state::rename_key::RenameKey>,
    /// Talia: the key whose device is registering the vault on its way to
    /// its pass, as in the signing window (decided 2026-12-01).
    pub registering: Option<Fingerprint>,
    /// Keys whose device was asked to register the vault since the client
    /// last pressed it: asked once, so a refusal stays one.
    pub asked_to_register: HashSet<Fingerprint>,
    /// A key whose pass starts by itself once its device is read again,
    /// holding the vault.
    pub after_register: Option<Fingerprint>,
    /// A Coldcard that was sent the vault, while the client confirms it.
    pub confirming: Option<crate::hw::Confirming>,
}

impl SignStep {
    /// The key whose device is in view: signing, registering the vault,
    /// confirming it, or asked about.
    fn key_in_view(&self) -> Option<Fingerprint> {
        self.signing
            .iter()
            .next()
            .copied()
            .or(self.registering)
            .or(self.confirming.map(|confirming| confirming.fingerprint))
            .or(self.guide)
    }

    /// Talia: the vault's name in the device drawing is the name the device
    /// in view holds it under, as in the signing window (decided
    /// 2026-12-01): the one a Coldcard listed, the one kept for the device,
    /// and while it registers the vault the name it is sent.
    pub fn name_in_view(&self, wallet: &Wallet) -> String {
        let in_view = self.key_in_view();
        let remote = wallet.remote_backend_auth.is_some();
        let named = in_view.and_then(|fp| {
            let registering = self.registering == Some(fp)
                || self
                    .confirming
                    .is_some_and(|confirming| confirming.fingerprint == fp);
            let kind = self.hws.list.iter().find_map(|hw| match hw {
                HardwareWallet::Supported {
                    fingerprint, kind, ..
                } if *fingerprint == fp => Some(*kind),
                _ => None,
            });
            match kind {
                Some(kind) if registering => {
                    Some(crate::app::state::settings::wallet::name_to_register(
                        wallet,
                        &kind,
                        remote,
                        self.hws.coldcard_vaults(fp).as_deref(),
                        self.hws.jade_names(fp).as_deref(),
                    ))
                }
                Some(async_hwi::DeviceKind::Coldcard) => Some(crate::hw::coldcard_name(
                    wallet,
                    fp,
                    self.hws.coldcard_vaults(fp).as_deref(),
                )),
                Some(kind) => Some(wallet.name_on(&kind.to_string(), fp)),
                None => wallet
                    .device_names
                    .iter()
                    .find(|kept| kept.fingerprint == fp)
                    .map(|kept| kept.name.clone()),
            }
        });
        named.unwrap_or_else(|| wallet.registration_name())
    }
}

/// The codes of the co-signing request.
#[derive(Debug, Clone)]
pub struct CosignStep {
    pub step: CodeStep,
    pub email_code: form::Value<String>,
    pub totp: form::Value<String>,
    pub busy: bool,
    pub error: Option<String>,
    /// Signed in to the 21st Capital account; `None` until it was read.
    pub signed_in: Option<bool>,
    /// The account has no authenticator yet.
    pub two_factor_missing: bool,
    /// When the requests were last submitted, in seconds since 1970.
    pub sent_at: Option<i64>,
}

impl Default for CosignStep {
    fn default() -> Self {
        Self {
            step: CodeStep::Intro,
            email_code: form::Value::default(),
            totp: form::Value::default(),
            busy: false,
            error: None,
            signed_in: None,
            two_factor_missing: false,
            sent_at: None,
        }
    }
}

/// Talia: how long before a submit a batch found for it may have been filed,
/// for clocks that differ a little (decided 2026-12-01).
const CLOCK_SLACK_SECS: i64 = 600;

/// One transaction of the refresh at 21st Capital.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub id: String,
    pub status: ServerStatus,
    pub rejection_reason: String,
}

/// The refresh at 21st Capital: one request per leg, in the legs' order.
#[derive(Debug, Clone, Default)]
pub struct Requested {
    pub requests: Vec<Request>,
    /// The co-signed copies, by request id.
    pub signed: HashMap<String, Psbt>,
    /// The whole session was rejected on arrival, with the reason.
    pub rejected: Option<String>,
    /// The requests reached 21st Capital but could not be recorded here.
    pub warning: Option<String>,
    pub ask_cancel: bool,
    pub cancelling: bool,
    pub error: Option<String>,
    /// Talia: the account was signed out when 21st Capital was asked: the
    /// page offers to log in (decided 2026-12-01).
    pub signed_out: bool,
    pub checked_at: Option<Instant>,
    pub checking: bool,
}

impl Requested {
    pub fn ready(&self) -> usize {
        self.requests
            .iter()
            .filter(|r| r.status == ServerStatus::Signed && self.signed.contains_key(&r.id))
            .count()
    }

    pub fn all_ready(&self) -> bool {
        !self.requests.is_empty() && self.ready() == self.requests.len()
    }
}

pub struct RefreshPanel {
    pub wallet: Arc<Wallet>,
    pub network: Network,
    pub menu: Menu,
    store_path: PathBuf,
    datadir: crate::dir::LianaDirectory,
    /// The device each key is on in this computer's other vaults
    /// (`settings::key_devices_everywhere`), read when the page opens.
    pub elsewhere: HashMap<Fingerprint, liana_ui::component::device::Model>,
    pub coins: Vec<(Coin, bool)>,
    pub labels: HashMap<String, String>,
    pub tip_height: u32,
    pub feerate: form::Value<String>,
    pub fee_mode: FeeMode,
    pub phase: Phase,
    pub info: Option<Info>,
    pub building: bool,
    /// The coins left out of the last build, waiting for the client's word.
    pub skipped: Option<Built>,
    /// What the last build left out, for the page after the dialog.
    pub left_out: Vec<Skipped>,
    pub legs: Vec<Leg>,
    /// Client keys that have signed every leg.
    pub signed_fps: Vec<Fingerprint>,
    pub sign: Option<SignStep>,
    pub cosign: CosignStep,
    pub requested: Requested,
    /// The transaction being sent now, while "Send all" runs.
    pub sending: Option<usize>,
    /// The Sent page, once at least one transaction is on its way (decided
    /// 2026-12-30).
    pub ended: Option<SessionSent>,
    /// An unusually high fee waiting for the client's word.
    pub fee_ask: Option<Amount>,
    pub error: Option<String>,
    /// The drafts the last build saved, replaced by the next build of the
    /// same attempt unless they hold a signature.
    built_drafts: Vec<Txid>,
    /// The refresh this vault has at 21st Capital, as the app's file
    /// holds it, until its drafts are read.
    waiting: Option<store::Waiting>,
    /// Talia: why the drafts of the waiting refresh could not be read, with
    /// a way to try again (decided 2026-12-01).
    pub waiting_error: Option<String>,
    /// Talia: how many transactions of a session left without being sent
    /// stay in Drafts, said once on the first step (decided 2026-12-01).
    pub kept_in_drafts: usize,
}

impl RefreshPanel {
    pub fn new(
        wallet: Arc<Wallet>,
        cache: &Cache,
        preselected: &[OutPoint],
        network: Network,
    ) -> Self {
        let datadir = cache.datadir_path.clone();
        let mut panel = Self {
            network,
            menu: Menu::RefreshCoins(Vec::new()),
            store_path: store::path_in(datadir.path()),
            elsewhere: crate::app::settings::key_devices_everywhere(&datadir),
            datadir,
            coins: Vec::new(),
            labels: HashMap::new(),
            tip_height: cache.blockheight().max(0) as u32,
            feerate: form::Value::default(),
            // Medium first, as on the iPhone.
            fee_mode: FeeMode::Smart(FeeLevel::Medium),
            phase: Phase::Pick,
            info: None,
            building: false,
            skipped: None,
            left_out: Vec::new(),
            legs: Vec::new(),
            signed_fps: Vec::new(),
            sign: None,
            cosign: CosignStep::default(),
            requested: Requested::default(),
            sending: None,
            ended: None,
            fee_ask: None,
            error: None,
            built_drafts: Vec::new(),
            waiting: None,
            waiting_error: None,
            kept_in_drafts: 0,
            wallet,
        };
        panel.set_coins(cache.coins(), Some(preselected));
        panel.apply_fee_preset(cache);
        panel.load_waiting();
        panel
    }

    /// The session is under way: the menu's entry brings it back as it is.
    /// Once every transaction went out it is over, and the page opens fresh.
    pub fn keep_state(&self) -> bool {
        match self.phase {
            Phase::Pick => false,
            Phase::Sent => self.next_unsent(0).is_some(),
            _ => true,
        }
    }

    fn vault(&self) -> &str {
        &self.wallet.descriptor_checksum
    }

    fn descriptor(&self) -> &LianaDescriptor {
        &self.wallet.main_descriptor
    }

    pub fn timelock(&self) -> u16 {
        self.descriptor().first_timelock_value()
    }

    /// The coins that can be refreshed: confirmed, and not being spent. With
    /// `picked` they are the ones picked (all of them when it is empty);
    /// without, the picks made so far stand and a new coin is not picked.
    fn set_coins(&mut self, coins: &[Coin], picked: Option<&[OutPoint]>) {
        let before: HashSet<OutPoint> = self
            .coins
            .iter()
            .filter(|(_, picked)| *picked)
            .map(|(coin, _)| coin.outpoint)
            .collect();
        let mut next: Vec<(Coin, bool)> = coins
            .iter()
            .filter(|c| c.spend_info.is_none() && !c.is_immature && c.block_height.is_some())
            .map(|c| {
                let on = match picked {
                    Some([]) => true,
                    Some(list) => list.contains(&c.outpoint),
                    None => before.contains(&c.outpoint),
                };
                (c.clone(), on)
            })
            .collect();
        // The coin whose clock runs out first comes first.
        next.sort_by(|(a, _), (b, _)| {
            a.block_height
                .cmp(&b.block_height)
                .then(b.amount.cmp(&a.amount))
        });
        self.coins = next;
    }

    pub fn picked(&self) -> Vec<&Coin> {
        self.coins
            .iter()
            .filter(|(_, picked)| *picked)
            .map(|(coin, _)| coin)
            .collect()
    }

    pub fn feerate_vb(&self) -> Option<u64> {
        self.feerate
            .value
            .parse::<u64>()
            .ok()
            .filter(|rate| self.feerate.valid && (MIN_FEERATE_VB..=MAX_FEERATE_VB).contains(rate))
    }

    /// The size in vbytes of one coin's refresh: one coin in, one out.
    pub fn leg_vsize(&self) -> u64 {
        // Version, counts, locktime and the segwit marker; one output.
        const OVERHEAD: u64 = 11;
        const OUTPUT: u64 = 43;
        OVERHEAD + self.descriptor().spender_input_size(true) as u64 + OUTPUT
    }

    /// Puts the chosen preset's rate in the feerate box.
    fn apply_fee_preset(&mut self, cache: &Cache) {
        let (FeeMode::Smart(level), Some(est)) = (self.fee_mode, cache.feerate_estimate) else {
            return;
        };
        let value = match level {
            FeeLevel::Low => est.low,
            FeeLevel::Medium => est.medium.unwrap_or(est.low),
            FeeLevel::High => est.high,
        };
        self.feerate.value = value.to_string();
        self.feerate.valid = (MIN_FEERATE_VB..=MAX_FEERATE_VB).contains(&value);
    }

    /// 21st Capital's co-signer keys as this run knows them.
    fn cosigners(&self) -> Vec<Fingerprint> {
        talia_cosign::our_keys_for(&self.wallet)
            .map(|(cosigners, _)| cosigners)
            .unwrap_or_default()
    }

    /// The primary path's cast, computed again each time: the list of our
    /// keys may arrive while the page is open.
    pub fn cast(&self) -> Option<Cast> {
        plan::cast(self.descriptor().policy().primary_path(), &self.cosigners())
    }

    /// What this session can still do, by the one tested rule.
    pub fn plan(&self) -> RefreshPlan {
        let cast = self.cast();
        plan::refresh_plan(&RefreshPlanInput {
            finalized: self.legs.iter().map(|leg| leg.finalized).collect(),
            customer_fps: cast
                .as_ref()
                .map(|c| c.customer_fps.clone())
                .unwrap_or_default(),
            signed_fps: self.signed_fps.clone(),
            cosign_fp: cast.and_then(|c| c.cosign_fp),
        })
    }

    pub fn total_amount(&self) -> Amount {
        self.legs.iter().map(|leg| leg.amount).sum()
    }

    pub fn total_fee(&self) -> Amount {
        self.legs.iter().map(|leg| leg.fee).sum()
    }

    fn txids(&self) -> Vec<Txid> {
        self.legs
            .iter()
            .map(|leg| leg.psbt.unsigned_tx.compute_txid())
            .collect()
    }

    fn start_over(&mut self, cache: &Cache) {
        let fresh = Self::new(self.wallet.clone(), cache, &[], self.network);
        *self = fresh;
    }

    // ------------------------------------------------------------ waiting

    /// The refresh this vault has at 21st Capital, read from the app's
    /// file. Its transactions are read from the vault's drafts on `reload`.
    fn load_waiting(&mut self) {
        self.waiting = store::load(&self.store_path, self.vault(), &self.network.to_string());
        if self.waiting.is_some() {
            self.phase = Phase::Requested;
        }
    }

    /// The drafts of the waiting refresh arrived: one leg per request whose
    /// draft is still there. A request whose draft the client deleted is
    /// dropped here too.
    fn waiting_drafts(&mut self, drafts: HashMap<Txid, Psbt>) {
        let Some(waiting) = self.waiting.take() else {
            return;
        };
        let mut gone = Vec::new();
        self.legs.clear();
        self.requested = Requested::default();
        for row in &waiting.requests {
            let draft = row
                .txid
                .parse::<Txid>()
                .ok()
                .and_then(|txid| drafts.get(&txid).map(|psbt| (txid, psbt)));
            let (Some((txid, psbt)), Ok(outpoint)) = (draft, row.outpoint.parse::<OutPoint>())
            else {
                gone.push(row.id.clone());
                continue;
            };
            // Talia: a draft that is not this coin's refresh to the vault
            // itself is never taken back into the session (decided
            // 2026-12-01); its amounts are read from the transaction, not
            // from the file.
            if !plan::is_one_coin_refresh(psbt, &outpoint)
                || !plan::pays_the_vault(self.descriptor(), psbt)
            {
                tracing::warn!("Refresh: draft {txid} is not a refresh of {outpoint}: left out");
                gone.push(row.id.clone());
                continue;
            }
            self.legs.push(Leg {
                outpoint,
                txid,
                psbt: psbt.clone(),
                destination: row.destination.clone(),
                amount: psbt.unsigned_tx.output[0].value,
                fee: psbt.fee().unwrap_or(Amount::from_sat(row.fee_sats)),
                finalized: plan::finalized(self.descriptor(), psbt),
                sent: false,
                error: None,
            });
            self.requested.requests.push(Request {
                id: row.id.clone(),
                status: ServerStatus::Pending,
                rejection_reason: String::new(),
            });
        }
        if !gone.is_empty() {
            let network = self.network.to_string();
            if let Err(e) = store::remove(&self.store_path, self.vault(), &network, &gone) {
                tracing::warn!("Talia: the waiting refresh could not be updated: {e}");
            }
        }
        if self.legs.is_empty() {
            self.phase = Phase::Pick;
        }
    }

    /// The drafts of the waiting refresh, read from the vault's database.
    fn read_waiting(&self, daemon: Arc<dyn Daemon + Sync + Send>) -> Option<Task<Message>> {
        let txids: Vec<Txid> = self
            .waiting
            .as_ref()?
            .requests
            .iter()
            .filter_map(|r| r.txid.parse().ok())
            .collect();
        Some(Task::perform(drafts(daemon, txids), |res| {
            Message::TaliaRefresh(Event::WaitingDrafts(res))
        }))
    }

    /// Keep the submitted session in the app's file. `Err` when it could
    /// not be written: the requests are with 21st Capital all the same.
    fn save_waiting(&self, submitted: &Submitted) -> Result<(), String> {
        let requests = self
            .legs
            .iter()
            .zip(&submitted.ids)
            .map(|(leg, id)| store::Request {
                id: id.clone(),
                txid: leg.txid.to_string(),
                outpoint: leg.outpoint.to_string(),
                amount_sats: leg.amount.to_sat(),
                fee_sats: leg.fee.to_sat(),
                destination: leg.destination.clone(),
            })
            .collect();
        store::save(
            &self.store_path,
            &store::Waiting {
                vault: self.vault().to_string(),
                network: self.network.to_string(),
                batch_id: submitted.batch_id.clone(),
                created_at: chrono::Utc::now().timestamp(),
                requests,
            },
        )
    }

    fn forget_requests(&self, ids: &[String]) {
        if ids.is_empty() {
            return;
        }
        let network = self.network.to_string();
        if let Err(e) = store::remove(&self.store_path, self.vault(), &network, ids) {
            tracing::warn!("Talia: the waiting refresh could not be updated: {e}");
        }
    }

    fn poll(&mut self) -> Task<Message> {
        if self.requested.checking || self.requested.requests.is_empty() {
            return Task::none();
        }
        self.requested.checking = true;
        self.requested.checked_at = Some(Instant::now());
        with_account(|c| async move { api::fetch_mine(&c).await }, Event::Mine)
    }

    /// The server's word on our requests: where each stands, and the
    /// co-signed copies. A list that does not name a request leaves it as
    /// it was.
    fn mine(&mut self, list: Vec<ServerRequest>) {
        for (i, request) in self.requested.requests.iter_mut().enumerate() {
            let Some(server) = list.iter().find(|s| s.id == request.id) else {
                continue;
            };
            request.status = server.status;
            request.rejection_reason = server.rejection_reason.clone();
            if server.status == ServerStatus::Signed {
                if let Some(psbt) = api::signed_psbt(server) {
                    // Talia: the co-signed copy counts only for its own
                    // transaction (decided 2026-12-01): another one is
                    // never merged, saved or sent.
                    let ours = self.legs.get(i).map(|leg| leg.txid);
                    if ours == Some(psbt.unsigned_tx.compute_txid()) {
                        self.requested.signed.insert(request.id.clone(), psbt);
                    } else {
                        tracing::warn!(
                            "Refresh: 21st Capital's copy for {} is of another transaction",
                            request.id
                        );
                        request.status = ServerStatus::Rejected;
                        request.rejection_reason = t!("refresh-cosigned-other");
                    }
                }
            }
        }
    }

    // ------------------------------------------------------------ building

    fn build(&mut self, daemon: Arc<dyn Daemon + Sync + Send>) -> Task<Message> {
        let Some(feerate_vb) = self.feerate_vb() else {
            return Task::none();
        };
        let coins: Vec<(OutPoint, Amount)> = self
            .picked()
            .into_iter()
            .map(|coin| (coin.outpoint, coin.amount))
            .collect();
        if coins.is_empty() || self.building {
            return Task::none();
        }
        self.building = true;
        self.error = None;
        self.kept_in_drafts = 0;
        self.left_out.clear();
        let replaces = std::mem::take(&mut self.built_drafts);
        Task::perform(
            build(
                daemon,
                coins,
                feerate_vb,
                self.network,
                replaces,
                self.descriptor().clone(),
            ),
            |built| Message::TaliaRefresh(Event::Built(built)),
        )
    }

    /// Talia: back to the first step from a session that was not sent
    /// (decided 2026-12-01). Its transactions stay in Drafts, with the
    /// signatures given, and the page says so.
    fn leave_session(&mut self, cache: &Cache) {
        self.kept_in_drafts = self.legs.len();
        self.phase = Phase::Pick;
        self.legs.clear();
        self.signed_fps.clear();
        self.sign = None;
        self.set_coins(cache.coins(), None);
    }

    /// The session starts with these legs (the iPhone's route to the
    /// refresh session).
    fn start_session(&mut self, built: Built) {
        self.built_drafts = built.legs.iter().map(|leg| leg.txid).collect();
        self.left_out = built.skipped;
        self.legs = built.legs;
        for leg in self.legs.iter_mut() {
            leg.finalized = plan::finalized(&self.wallet.main_descriptor, &leg.psbt);
        }
        self.signed_fps.clear();
        self.sign = None;
        self.cosign = CosignStep::default();
        self.requested = Requested::default();
        self.phase = Phase::Summary;
    }

    // ------------------------------------------------------------- signing

    /// Talia: the maker of the device the refresh is signed on, as far as
    /// it is known (decided 2026-12-21, as the iPhone app's refresh): each
    /// maker shows a refresh its own way, so the page says what to look for
    /// on it. The device of the key in view (plugged in, picked, or kept for
    /// the key), else the one maker every own key of the primary path is
    /// kept on. `None` when it cannot be told.
    pub fn device_brand(&self) -> Option<device::Brand> {
        let step = self.sign.as_ref();
        let kept = |fingerprint: Fingerprint| {
            step.and_then(|step| step.picked.get(&fingerprint))
                .or_else(|| self.wallet.key_devices.get(&fingerprint))
                .or_else(|| self.elsewhere.get(&fingerprint))
                .map(|model| model.brand())
        };
        if let Some((step, fingerprint)) =
            step.and_then(|step| step.key_in_view().map(|fp| (step, fp)))
        {
            let plugged = step.hws.list.iter().find_map(|hw| match hw {
                HardwareWallet::Supported {
                    fingerprint: plugged,
                    kind,
                    ..
                } if *plugged == fingerprint => {
                    device::Model::of_kind(&kind.to_string()).map(device::Model::brand)
                }
                _ => None,
            });
            return plugged.or_else(|| kept(fingerprint));
        }
        let ours: HashSet<Fingerprint> = talia_cosign::our_keys_for(&self.wallet)
            .map(|(cosigners, rescue)| {
                cosigners
                    .into_iter()
                    .chain(rescue.into_iter().flatten())
                    .collect()
            })
            .unwrap_or_default();
        let (_, origins) = self
            .wallet
            .main_descriptor
            .policy()
            .primary_path()
            .thresh_origins();
        let mut brands = origins
            .keys()
            .filter(|fingerprint| !ours.contains(*fingerprint))
            .map(|fingerprint| kept(*fingerprint));
        let first = brands.next().flatten()?;
        brands.all(|brand| brand == Some(first)).then_some(first)
    }

    pub fn open_sign(&mut self) {
        let facts = self.leg_facts(0);
        let pass = self.sign.take().and_then(|step| step.pass);
        self.sign = Some(SignStep {
            hws: HardwareWallets::new(self.datadir.clone(), self.network)
                .with_wallet(self.wallet.clone()),
            signing: HashSet::new(),
            pass,
            index: 0,
            error: None,
            guide: None,
            picked: HashMap::new(),
            picking: Default::default(),
            facts,
            checking: false,
            rename: None,
            registering: None,
            asked_to_register: HashSet::new(),
            after_register: None,
            confirming: None,
        });
        self.phase = Phase::Sign;
    }

    /// What a device's review of one leg prints: a refresh pays the vault's
    /// own change address, so the device shows the fee alone.
    fn leg_facts(&self, index: usize) -> device::Facts {
        let testnet = crate::view::device::testnet(self.network);
        let fee = self.legs.get(index).map(|leg| {
            let plain = liana_ui::component::amount::btc_plain(&leg.fee);
            if testnet {
                plain.replace(" BTC", " TBTC")
            } else {
                plain
            }
        });
        // A BitBox's first page names how many keys the vault has; a
        // Coldcard, a Jade and a Krux name the vault.
        crate::view::device::about_vault(
            device::Facts {
                testnet,
                payments: Some(0),
                total: fee.clone(),
                fee,
                fee_sats: self.legs.get(index).map(|leg| leg.fee.to_sat()),
                ..device::Facts::default()
            },
            &self.wallet.main_descriptor,
            &self.wallet.registration_name(),
        )
    }

    /// Whether `psbt` carries a signature of `fingerprint` on the everyday
    /// keys' path.
    fn signed_on(&self, fingerprint: Fingerprint, psbt: &Psbt) -> bool {
        self.descriptor()
            .partial_spend_info(psbt)
            .is_ok_and(|info| {
                info.primary_path()
                    .signed_pubkeys
                    .contains_key(&fingerprint)
            })
    }

    /// Start, or go on with, the pass of `fingerprint`: the first leg it
    /// has not signed yet. A leg already signed on this key is not asked
    /// again. Talia: also when another key signed in between, or the
    /// signature was given in Drafts (decided 2026-12-01): a leg that
    /// carries this key's signature already counts for its pass.
    fn sign_next(
        &mut self,
        daemon: Arc<dyn Daemon + Sync + Send>,
        fingerprint: Fingerprint,
        device: Option<Arc<dyn async_hwi::HWI + Send + Sync>>,
    ) -> Task<Message> {
        let count = self.legs.len();
        let already: Vec<Option<Psbt>> = self
            .legs
            .iter()
            .map(|leg| {
                self.signed_on(fingerprint, &leg.psbt)
                    .then(|| leg.psbt.clone())
            })
            .collect();
        let Some(step) = self.sign.as_mut() else {
            return Task::none();
        };
        if step.pass.as_ref().map(|p| p.fingerprint) != Some(fingerprint) {
            step.pass = Some(Pass {
                fingerprint,
                signed: vec![None; count],
            });
        }
        let pass = step.pass.as_mut().expect("just set");
        for (slot, signed) in pass.signed.iter_mut().zip(already) {
            if slot.is_none() {
                *slot = signed;
            }
        }
        let Some(index) = pass.signed.iter().position(|signed| signed.is_none()) else {
            // Every leg is back: merge the pass into the session.
            let copies: Vec<Psbt> = pass.signed.iter().flatten().cloned().collect();
            step.signing.clear();
            step.checking = true;
            return Task::perform(absorb(daemon, copies), move |res| {
                Message::TaliaRefresh(Event::Absorbed(Some(fingerprint), res))
            });
        };
        step.index = index;
        step.error = None;
        step.guide = None;
        step.signing.insert(fingerprint);
        let psbt = self.legs[index].psbt.clone();
        let wallet = self.wallet.clone();
        let facts = self.leg_facts(index);
        if let Some(step) = self.sign.as_mut() {
            step.facts = facts;
        }
        match device {
            Some(device) => Task::perform(state::sign_psbt(wallet, device, psbt), move |result| {
                Message::TaliaRefresh(Event::LegSigned {
                    fingerprint,
                    index,
                    result,
                })
            }),
            None => Task::perform(
                state::sign_psbt_with_hot_signer(wallet, psbt),
                move |(_, result)| {
                    Message::TaliaRefresh(Event::LegSigned {
                        fingerprint,
                        index,
                        result,
                    })
                },
            ),
        }
    }
}

impl RefreshPanel {
    /// The connected device that holds `fingerprint`, or `None` for the key
    /// on this computer. `Err` when the key's device is no longer there.
    #[allow(clippy::type_complexity)]
    fn signer_of(
        &self,
        fingerprint: Fingerprint,
    ) -> Result<Option<Arc<dyn async_hwi::HWI + Send + Sync>>, ()> {
        if self.wallet.signer.as_ref().map(|s| s.fingerprint()) == Some(fingerprint) {
            return Ok(None);
        }
        self.sign
            .as_ref()
            .and_then(|step| {
                step.hws.list.iter().find_map(|hw| match hw {
                    HardwareWallet::Supported {
                        fingerprint: fp,
                        device,
                        ..
                    } if *fp == fingerprint => Some(device.clone()),
                    _ => None,
                })
            })
            .map(Some)
            .ok_or(())
    }

    /// A key was pressed in the signing window: it must be one of the
    /// client's own on this path, and not one that has signed already.
    fn start_pass(
        &mut self,
        daemon: Arc<dyn Daemon + Sync + Send>,
        fingerprint: Fingerprint,
    ) -> Task<Message> {
        let own = self
            .cast()
            .is_some_and(|cast| cast.customer_fps.contains(&fingerprint));
        if !own {
            return Task::none();
        }
        let busy = self.sign.as_ref().is_none_or(|step| {
            step.checking || !step.signing.is_empty() || step.registering.is_some()
        });
        if busy {
            return Task::none();
        }
        if self.signed_fps.contains(&fingerprint) {
            if let Some(step) = self.sign.as_mut() {
                step.error = Some(Error::Message(t!("refresh-key-already-signed")));
            }
            return Task::none();
        }
        // Talia: a device that does not hold the vault yet (a Ledger, a
        // BitBox, a Jade say so beforehand) registers it first, then signs
        // by itself, as in the signing window (decided 2026-12-01). The
        // client's own press asks again after a refusal.
        let unregistered = self.sign.as_mut().is_some_and(|step| {
            step.asked_to_register.remove(&fingerprint);
            step.after_register = None;
            step.hws.list.iter().any(|hw| {
                matches!(hw, HardwareWallet::Supported { fingerprint: f, registered: Some(false), .. }
                    if *f == fingerprint)
            })
        });
        if unregistered {
            return self.register_first(daemon, fingerprint);
        }
        match self.signer_of(fingerprint) {
            Ok(device) => self.sign_next(daemon, fingerprint, device),
            Err(()) => Task::none(),
        }
    }

    /// Talia: registers the vault on the device of `fingerprint`, on the way
    /// to its pass (decided 2026-12-01).
    fn register_first(
        &mut self,
        daemon: Arc<dyn Daemon + Sync + Send>,
        fingerprint: Fingerprint,
    ) -> Task<Message> {
        let (datadir, network, wallet) = (self.datadir.clone(), self.network, self.wallet.clone());
        let Some(step) = self.sign.as_mut() else {
            return Task::none();
        };
        let Some(device) = step.hws.list.iter().find_map(|hw| match hw {
            HardwareWallet::Supported {
                fingerprint: f,
                device,
                ..
            } if *f == fingerprint => Some(device.clone()),
            _ => None,
        }) else {
            return Task::none();
        };
        tracing::info!("Refresh: {fingerprint} is asked to register the vault first");
        step.registering = Some(fingerprint);
        step.asked_to_register.insert(fingerprint);
        step.guide = Some(fingerprint);
        step.error = None;
        let on_device = step.hws.coldcard_vaults(fingerprint);
        let jade_names = step.hws.jade_names(fingerprint);
        Task::perform(
            crate::app::state::settings::wallet::register_wallet(
                datadir,
                network,
                device,
                fingerprint,
                wallet,
                daemon,
                on_device,
                jade_names,
            ),
            move |res| Message::TaliaRefresh(Event::RegisteredFirst(fingerprint, res)),
        )
    }

    /// The vault is registered: the devices are read again with the vault
    /// they now hold (a Ledger's token) by a poll of a new list, and the
    /// key's pass starts by itself once its device answers.
    fn registered_first(
        &mut self,
        fingerprint: Fingerprint,
        res: Result<Arc<Wallet>, Error>,
    ) -> Task<Message> {
        let Some(step) = self.sign.as_mut() else {
            return Task::none();
        };
        step.registering = None;
        match res {
            Ok(wallet) => {
                tracing::info!("Refresh: {fingerprint} was sent the vault");
                // A Coldcard holds the vault only once the client confirms
                // it there: until then it is asked again.
                let confirms_later = step.hws.list.iter().any(|hw| {
                    matches!(hw, HardwareWallet::Supported { fingerprint: f, kind, .. }
                        if *f == fingerprint && crate::hw::confirms_later(kind))
                });
                step.hws = HardwareWallets::new(self.datadir.clone(), self.network)
                    .with_wallet(wallet.clone());
                step.after_register = Some(fingerprint);
                step.confirming = confirms_later.then(|| crate::hw::Confirming::new(fingerprint));
                self.wallet = wallet.clone();
                Task::done(Message::WalletUpdated(Ok(wallet)))
            }
            Err(e) => {
                tracing::info!("Refresh: {fingerprint} did not register: {e}");
                if !matches!(e, Error::HardwareWallet(async_hwi::Error::UserRefused)) {
                    step.error = Some(e);
                }
                Task::none()
            }
        }
    }

    /// The key whose device just registered the vault: its pass starts as
    /// soon as the new poll lists the device holding it.
    fn after_registration(&mut self, daemon: Arc<dyn Daemon + Sync + Send>) -> Task<Message> {
        if self.phase != Phase::Sign {
            return Task::none();
        }
        let Some(step) = self.sign.as_mut() else {
            return Task::none();
        };
        let Some(fingerprint) = step.after_register else {
            return Task::none();
        };
        if step.checking || !step.signing.is_empty() || step.registering.is_some() {
            return Task::none();
        }
        let Some(device) = step.hws.list.iter().find_map(|hw| match hw {
            HardwareWallet::Supported {
                fingerprint: f,
                device,
                registered,
                ..
            } if *f == fingerprint && *registered != Some(false) => Some(device.clone()),
            _ => None,
        }) else {
            return Task::none();
        };
        step.after_register = None;
        tracing::info!("Refresh: {fingerprint} holds the vault, its pass goes on");
        self.sign_next(daemon, fingerprint, Some(device))
    }

    /// A Coldcard that was sent the vault answers while the client has not
    /// confirmed it yet: asked again in a moment, or the reason it ended.
    fn while_confirming(
        &mut self,
        fingerprint: Fingerprint,
        error: &Error,
    ) -> Option<Task<Message>> {
        let step = self.sign.as_mut()?;
        let confirming = step
            .confirming
            .as_mut()
            .filter(|confirming| confirming.fingerprint == fingerprint)?;
        let answer = match error {
            Error::HardwareWallet(e) => confirming.answer(e),
            _ => crate::hw::Confirm::Other,
        };
        if answer == crate::hw::Confirm::Wait {
            tracing::info!("Refresh: {fingerprint} has not confirmed the vault yet, asked again");
            return Some(ask_again(fingerprint));
        }
        step.confirming = None;
        let reason = match answer {
            crate::hw::Confirm::NotSaved => t!("hw-error-vault-not-saved"),
            crate::hw::Confirm::Expired => t!("hw-error-vault-not-confirmed"),
            _ => return None,
        };
        tracing::info!("Refresh: {fingerprint} did not confirm the vault: {answer:?}");
        step.error = Some(Error::Message(reason));
        Some(Task::none())
    }

    /// Whether a device's answer to a signature says it does not hold the
    /// vault, and it was not asked to register it already.
    fn needs_the_vault(&self, fingerprint: Fingerprint, error: &Error) -> bool {
        let Error::HardwareWallet(e) = error else {
            return false;
        };
        self.sign.as_ref().is_some_and(|step| {
            !step.asked_to_register.contains(&fingerprint)
                && step.hws.list.iter().any(|hw| {
                    matches!(hw, HardwareWallet::Supported { fingerprint: f, kind, .. }
                        if *f == fingerprint && crate::hw::needs_the_vault(kind, e))
                })
        })
    }

    /// The Coldcard confirming the vault is asked again; while the new poll
    /// has not listed it yet, later.
    fn ask_device_again(
        &mut self,
        daemon: Arc<dyn Daemon + Sync + Send>,
        fingerprint: Fingerprint,
    ) -> Task<Message> {
        let on_page = self.phase == Phase::Sign;
        let Some(step) = self.sign.as_mut() else {
            return Task::none();
        };
        let Some(confirming) = step
            .confirming
            .filter(|confirming| confirming.fingerprint == fingerprint)
        else {
            return Task::none();
        };
        // A signature under way asks again with its answer.
        if !step.signing.is_empty() {
            return Task::none();
        }
        if !on_page {
            step.confirming = None;
            return Task::none();
        }
        if confirming.expired() {
            step.confirming = None;
            step.error = Some(Error::Message(t!("hw-error-vault-not-confirmed")));
            return Task::none();
        }
        match self.signer_of(fingerprint) {
            Ok(device) => self.sign_next(daemon, fingerprint, device),
            Err(()) => ask_again(fingerprint),
        }
    }

    /// Talia: a Coldcard that confirmed the vault and then signed holds it:
    /// its name is kept now (decided 2026-12-01).
    fn keep_confirmed_name(
        &mut self,
        daemon: &Arc<dyn Daemon + Sync + Send>,
        fingerprint: Fingerprint,
    ) -> Task<Message> {
        let Some(step) = self.sign.as_mut() else {
            return Task::none();
        };
        if step
            .confirming
            .take_if(|confirming| confirming.fingerprint == fingerprint)
            .is_none()
        {
            return Task::none();
        }
        let Some(device) = step.hws.list.iter().find_map(|hw| match hw {
            HardwareWallet::Supported {
                fingerprint: f,
                device,
                ..
            } if *f == fingerprint => Some(device.clone()),
            _ => None,
        }) else {
            return Task::none();
        };
        Task::perform(
            crate::app::state::settings::wallet::keep_confirmed_name(
                self.datadir.clone(),
                self.network,
                device,
                fingerprint,
                self.wallet.clone(),
                daemon.backend() == crate::daemon::DaemonBackend::RemoteBackend,
                step.hws.coldcard_vaults(fingerprint),
            ),
            Message::WalletUpdated,
        )
    }

    /// One device's (or key's) output for every leg came back from the
    /// vault's database, merged with what was there. Where the session goes
    /// next is the plan's word: straight to sending when the client's own
    /// keys have finished the job, otherwise the choice.
    fn absorbed(&mut self, fingerprint: Option<Fingerprint>, copies: HashMap<Txid, Psbt>) {
        for leg in self.legs.iter_mut() {
            if let Some(psbt) = copies.get(&leg.txid) {
                leg.psbt = psbt.clone();
            }
            leg.finalized = plan::finalized(&self.wallet.main_descriptor, &leg.psbt);
        }
        if let Some(fingerprint) = fingerprint {
            if !self.signed_fps.contains(&fingerprint) {
                self.signed_fps.push(fingerprint);
            }
            self.sign = None;
        }
        // Talia: a key of the client's whose signature is on every leg has
        // signed the session, wherever it signed (decided 2026-12-01): a
        // Krux signs each refresh transaction in Drafts, and the session
        // goes on from there when the page is opened again.
        let mut from_drafts = false;
        for key in self
            .cast()
            .map(|cast| cast.customer_fps)
            .unwrap_or_default()
        {
            let everywhere =
                !self.legs.is_empty() && self.legs.iter().all(|leg| self.signed_on(key, &leg.psbt));
            if everywhere && !self.signed_fps.contains(&key) {
                self.signed_fps.push(key);
                from_drafts = true;
            }
        }
        if self.plan().can_send {
            self.sign = None;
            self.phase = Phase::Sending;
        } else if fingerprint.is_some() || (from_drafts && self.phase == Phase::Summary) {
            self.phase = Phase::Choose;
        }
    }

    // ---------------------------------------------------------- co-signing

    fn check_account(&self) -> Task<Message> {
        with_account(|c| async move { c.check().await }, Event::Account)
    }

    fn send_otp(&mut self) -> Task<Message> {
        self.cosign.busy = true;
        self.cosign.error = None;
        with_account(|c| async move { api::send_otp(&c).await }, Event::OtpSent)
    }

    /// Submit every request under the one round of codes.
    fn submit(&mut self) -> Task<Message> {
        let cosigners: Vec<String> = self.cosigners().iter().map(|fp| fp.to_string()).collect();
        let legs: Vec<(Psbt, u64, String)> = self
            .legs
            .iter()
            .map(|leg| {
                (
                    leg.psbt.clone(),
                    leg.amount.to_sat(),
                    leg.destination.clone(),
                )
            })
            .collect();
        // All or nothing, as the server treats the batch.
        let Some(items) = api::batch_items(&legs, &cosigners) else {
            self.cosign.error = Some(t!("refresh-cosign-not-prepared"));
            return Task::none();
        };
        self.cosign.busy = true;
        self.cosign.error = None;
        self.cosign.sent_at = Some(chrono::Utc::now().timestamp());
        let email = self.cosign.email_code.value.clone();
        let totp = self.cosign.totp.value.clone();
        with_account(
            move |c| async move { api::submit_batch(&c, &items, &email, &totp).await },
            Event::Submitted,
        )
    }

    /// Talia: a submit whose answer never arrived (a timeout, a server
    /// error, an answer that could not be read) may have come after the
    /// server took the batch (decided 2026-12-01). The client's requests
    /// are looked up before anything can be submitted again: the page
    /// stays busy until they are.
    fn look_up(&mut self, error: AccountError) -> Task<Message> {
        self.cosign.busy = true;
        with_account(
            |c| async move { api::fetch_mine(&c).await },
            move |res| Event::LookedUp(error.clone(), res),
        )
    }

    /// The batch a submit created, from the requests looked up after it.
    fn found_batch(&self, list: &[ServerRequest]) -> Option<Submitted> {
        let since = self.cosign.sent_at? - CLOCK_SLACK_SECS;
        let legs: Vec<(String, u64)> = self
            .legs
            .iter()
            .map(|leg| (leg.destination.clone(), leg.amount.to_sat()))
            .collect();
        api::find_batch(list, &legs, since)
    }

    /// A refused or failed submit: said, and the codes asked again.
    fn not_submitted(&mut self, error: AccountError) {
        // Talia: a refused email code goes back to its own step (decided
        // 2026-12-01): it is never sent again with each new authenticator
        // code, each of which would count as a failed attempt.
        let email_refused = matches!(
            &error,
            AccountError::Refused { code: Some(code), .. } if code == "INVALID_EMAIL_OTP"
        );
        self.account_error(error);
        // A wrong code is typed again.
        self.cosign.totp = form::Value::default();
        if email_refused && self.cosign.step == CodeStep::Authenticator {
            self.cosign.step = CodeStep::Email;
            self.cosign.email_code = form::Value::default();
        }
    }

    fn account_error(&mut self, error: AccountError) {
        self.cosign.busy = false;
        match &error {
            AccountError::SignedOut | AccountError::Expired => {
                self.cosign.signed_in = Some(false);
                self.cosign.error =
                    matches!(error, AccountError::Expired).then(|| t!("account-expired"));
            }
            AccountError::Refused {
                code: Some(code), ..
            } if code == "2FA_REQUIRED" => {
                self.cosign.two_factor_missing = true;
                self.cosign.error = None;
            }
            AccountError::Refused {
                message: Some(message),
                ..
            } => self.cosign.error = Some(talia_account::plain(message.clone())),
            AccountError::Unreachable => self.cosign.error = Some(t!("refresh-unreachable")),
            _ => self.cosign.error = Some(t!("refresh-cosign-not-submitted")),
        }
    }

    // ------------------------------------------------------------- sending

    /// The next leg that has not gone out, from `from` on.
    fn next_unsent(&self, from: usize) -> Option<usize> {
        (from..self.legs.len()).find(|i| !self.legs[*i].sent)
    }

    /// Broadcast every leg in turn. One failure never stops the others:
    /// each coin is its own transaction and the client must not lose the
    /// rest.
    fn send_all(
        &mut self,
        daemon: Arc<dyn Daemon + Sync + Send>,
        fee_confirmed: bool,
    ) -> Task<Message> {
        if self.sending.is_some() {
            return Task::none();
        }
        // An absurd fee goes out only on the client's word.
        if !fee_confirmed {
            if let Some(fee) = plan::absurd_fee(&self.legs) {
                self.fee_ask = Some(fee);
                return Task::none();
            }
        }
        self.fee_ask = None;
        for leg in self.legs.iter_mut().filter(|leg| !leg.sent) {
            leg.error = None;
        }
        self.phase = Phase::Sending;
        match self.next_unsent(0) {
            Some(index) => self.send_leg(daemon, index, false),
            None => {
                self.end();
                Task::none()
            }
        }
    }

    fn send_leg(
        &mut self,
        daemon: Arc<dyn Daemon + Sync + Send>,
        index: usize,
        previous_went_out: bool,
    ) -> Task<Message> {
        self.sending = Some(index);
        let leg = &self.legs[index];
        // A leg of the refresh that was with 21st Capital goes out with
        // their co-signed copy merged in.
        let request = self.requested.requests.get(index);
        let cosigned = request.map(|r| self.requested.signed.get(&r.id).cloned());
        let pause = plan::pause_before(index, previous_went_out);
        Task::perform(
            send_one(
                daemon,
                self.wallet.main_descriptor.clone(),
                leg.txid,
                cosigned,
                pause,
            ),
            move |result| Message::TaliaRefresh(Event::LegSent { index, result }),
        )
    }

    fn leg_sent(
        &mut self,
        daemon: Arc<dyn Daemon + Sync + Send>,
        index: usize,
        result: Result<(), String>,
    ) -> Task<Message> {
        let went_out = result.is_ok();
        let mut tasks = Vec::new();
        if let Some(leg) = self.legs.get_mut(index) {
            match result {
                Ok(()) => {
                    leg.sent = true;
                    leg.error = None;
                }
                Err(e) => leg.error = Some(e),
            }
        }
        // It is out: tell 21st Capital and drop its record, beside the next
        // broadcast and never in its way.
        if went_out {
            if let Some(request) = self.requested.requests.get(index) {
                let id = request.id.clone();
                self.forget_requests(std::slice::from_ref(&id));
                tasks.push(Task::perform(
                    async move {
                        if let Some(client) = talia_account::shared() {
                            api::complete(&client, &id).await;
                        }
                    },
                    |_| Message::TaliaRefresh(Event::OurKeys),
                ));
            }
        }
        match self.next_unsent(index + 1) {
            Some(next) => tasks.push(self.send_leg(daemon, next, went_out)),
            None => {
                self.sending = None;
                self.end();
            }
        }
        Task::batch(tasks)
    }

    /// Every transaction was tried.
    fn end(&mut self) {
        let on_their_way: Vec<_> = self
            .legs
            .iter()
            .filter(|leg| leg.sent)
            .map(|leg| leg.txid)
            .collect();
        self.ended = SessionSent::new(self.network, &on_their_way);
        self.phase = Phase::Sent;
    }

    /// Done on the Sent page: a fresh page, or the refresh still waiting.
    fn done(&mut self, cache: &Cache) {
        self.start_over(cache);
    }
}

impl State for RefreshPanel {
    /// Talia: the Sent page is a page of its own (decided 2026-12-30).
    fn page_key(&self) -> usize {
        usize::from(self.phase == Phase::Sent && self.ended.is_some())
    }

    fn view<'a>(&'a self, cache: &'a Cache) -> Element<'a, app_view::Message> {
        view::page(self, cache)
    }

    fn subscription(&self) -> Subscription<Message> {
        match (&self.phase, &self.sign) {
            (Phase::Sign, Some(step)) => step.hws.refresh().map(Message::HardwareWallets),
            _ => Subscription::none(),
        }
    }

    fn interrupt(&mut self) {
        // Leaving the page while the signing window is open closes the
        // window; the pass's signed copies are kept for the same key.
        if self.phase == Phase::Sign {
            if let Some(step) = self.sign.as_mut() {
                step.signing.clear();
                step.guide = None;
                step.after_register = None;
                step.confirming = None;
            }
            self.phase = if self.signed_fps.is_empty() {
                Phase::Summary
            } else {
                Phase::Choose
            };
        }
        self.info = None;
    }

    fn reload(
        &mut self,
        daemon: Arc<dyn Daemon + Sync + Send>,
        wallet: Arc<Wallet>,
    ) -> Task<Message> {
        self.wallet = wallet;
        let mut tasks = Vec::new();
        let daemon1 = daemon.clone();
        tasks.push(Task::perform(
            async move {
                (
                    daemon1
                        .list_coins(&[CoinStatus::Confirmed], &[])
                        .await
                        .map(|res| res.coins)
                        .map_err(Error::from),
                    daemon1
                        .get_info()
                        .await
                        .map(|res| res.block_height)
                        .map_err(Error::from),
                )
            },
            |(coins, tip)| Message::CoinsTipHeight(coins, tip),
        ));
        let daemon2 = daemon.clone();
        tasks.push(Task::perform(
            async move {
                let coins = daemon2
                    .list_coins(&[CoinStatus::Confirmed], &[])
                    .await
                    .map(|res| res.coins)
                    .map_err(Error::from)?;
                let targets: HashSet<LabelItem> = coins
                    .iter()
                    .map(|coin| LabelItem::OutPoint(coin.outpoint))
                    .collect();
                daemon2.get_labels(&targets).await.map_err(Error::from)
            },
            Message::Labels,
        ));
        // Whose keys are ours decides whether co-signing is a way on.
        if talia_cosign::our_keys().is_none() {
            tasks.push(Task::perform(talia_cosign::fetch_cosigners(), |_| {
                Message::TaliaRefresh(Event::OurKeys)
            }));
        }
        if let Some(task) = self.read_waiting(daemon.clone()) {
            tasks.push(task);
        }
        match self.phase {
            // Signatures given in Drafts meanwhile count here too.
            Phase::Summary | Phase::Choose => {
                tasks.push(Task::perform(drafts(daemon, self.txids()), |res| {
                    Message::TaliaRefresh(Event::Absorbed(None, res))
                }));
            }
            Phase::Cosign => tasks.push(self.check_account()),
            Phase::Requested if self.waiting.is_none() => tasks.push(self.poll()),
            _ => {}
        }
        Task::batch(tasks)
    }

    fn update(
        &mut self,
        daemon: Arc<dyn Daemon + Sync + Send>,
        cache: &Cache,
        message: Message,
    ) -> Task<Message> {
        let task = self.on_message(daemon, cache, message);
        // Talia: the device drawing names the vault as the device in view
        // holds it, as in the signing window (decided 2026-12-01).
        if let Some(step) = self.sign.as_mut() {
            step.facts.name = Some(step.name_in_view(&self.wallet));
        }
        task
    }
}

impl RefreshPanel {
    fn on_message(
        &mut self,
        daemon: Arc<dyn Daemon + Sync + Send>,
        cache: &Cache,
        message: Message,
    ) -> Task<Message> {
        match message {
            Message::CoinsTipHeight(Ok(coins), Ok(tip)) => {
                self.tip_height = tip.max(0) as u32;
                if self.phase == Phase::Pick && !self.building {
                    self.set_coins(&coins, None);
                }
            }
            Message::Labels(Ok(labels)) => self.labels = labels,
            Message::FeePresetsUpdated => self.apply_fee_preset(cache),
            Message::Tick => {
                let due = self
                    .requested
                    .checked_at
                    .is_none_or(|at| at.elapsed() >= POLL_EVERY);
                if self.phase == Phase::Requested && self.waiting.is_none() && due {
                    return self.poll();
                }
            }
            Message::HardwareWallets(msg) => {
                if let Some(step) = self.sign.as_mut() {
                    match step.hws.update(msg) {
                        Ok(task) => {
                            let task = task.map(Message::HardwareWallets);
                            return Task::batch([task, self.after_registration(daemon)]);
                        }
                        Err(e) => step.error = Some(e.into()),
                    }
                }
            }
            // The signing window's own messages (app/view/signers).
            Message::View(app_view::Message::SelectHardwareWallet(i)) => {
                let fingerprint = self.sign.as_ref().and_then(|step| {
                    step.hws.list.get(i).and_then(|hw| match hw {
                        HardwareWallet::Supported { fingerprint, .. } => Some(*fingerprint),
                        _ => None,
                    })
                });
                if let Some(fingerprint) = fingerprint {
                    return self.start_pass(daemon, fingerprint);
                }
            }
            Message::View(app_view::Message::Spend(app_view::SpendTxMessage::SelectHotSigner)) => {
                if let Some(fingerprint) = self.wallet.signer.as_ref().map(|s| s.fingerprint()) {
                    return self.start_pass(daemon, fingerprint);
                }
            }
            Message::View(app_view::Message::Spend(app_view::SpendTxMessage::Cancel)) => {
                if self.phase == Phase::Sign {
                    self.interrupt();
                }
            }
            Message::View(app_view::Message::Device(message)) => {
                let mut answered = None;
                let mut save_name = false;
                if let Some(step) = self.sign.as_mut() {
                    match message {
                        app_view::DeviceMessage::Key(fingerprint) => {
                            step.guide = Some(fingerprint);
                            step.picking = Default::default();
                        }
                        app_view::DeviceMessage::Back => step.guide = None,
                        // The pass shows no last word: it goes on by itself.
                        // It never learns a device by itself, so it never
                        // asks to replace one.
                        app_view::DeviceMessage::Ended
                        | app_view::DeviceMessage::ReplaceDevice
                        | app_view::DeviceMessage::KeepDevice => {}
                        // It signs by cable alone: nothing asks how.
                        app_view::DeviceMessage::Link(_)
                        | app_view::DeviceMessage::ShowVault
                        | app_view::DeviceMessage::VaultSaved => {}
                        app_view::DeviceMessage::Rename(_)
                        | app_view::DeviceMessage::SaveName
                        | app_view::DeviceMessage::KeepName => {
                            save_name =
                                state::rename_key::answer(&mut step.rename, &message) == Some(true);
                        }
                        // As the signing window answers it.
                        app_view::DeviceMessage::Guide(answer) => {
                            step.picking.update(answer);
                            match (step.guide, answer) {
                                (Some(fingerprint), crate::view::device::Message::Pick(model)) => {
                                    // Talia: another device for the key
                                    // through "Replace device": its name is
                                    // asked about (decided 2026-12-01).
                                    let previous = app_view::signers::KeptDevices {
                                        known: &self.wallet.key_devices,
                                        registered: &self.wallet.hardware_wallets,
                                    }
                                    .recorded(fingerprint)
                                    .or(self.elsewhere.get(&fingerprint).copied());
                                    step.rename = state::rename_key::RenameKey::offer(
                                        &self.wallet,
                                        fingerprint,
                                        step.picking.asked,
                                        previous,
                                        model,
                                    );
                                    step.picked.insert(fingerprint, model);
                                    answered = Some((fingerprint, model));
                                }
                                (Some(fingerprint), crate::view::device::Message::Another) => {
                                    step.picked.remove(&fingerprint);
                                }
                                _ => {}
                            }
                        }
                    }
                }
                if let Some((fingerprint, model)) = answered {
                    return self.keep_answer(fingerprint, model);
                }
                if save_name {
                    let (datadir, network, wallet) =
                        (self.datadir.clone(), self.network, self.wallet.clone());
                    if let Some(dialog) = self.sign.as_mut().and_then(|step| step.rename.as_mut()) {
                        return dialog.save(datadir, network, wallet, daemon);
                    }
                }
            }
            // Talia: the key's new label (decided 2026-12-01).
            Message::KeyRenamed(fingerprint, res) => {
                if let Ok(label) = &res {
                    self.wallet = state::rename_key::renamed(&self.wallet, fingerprint, label);
                }
                if let Some(step) = self.sign.as_mut() {
                    if let Ok(label) = &res {
                        step.hws.set_alias(fingerprint, label.clone());
                    }
                    if let Some(e) = state::rename_key::saved(&mut step.rename, res) {
                        step.error = Some(e);
                    }
                }
            }
            Message::View(app_view::Message::TaliaRefresh(action)) => {
                return self.act(daemon, cache, action);
            }
            Message::TaliaRefresh(event) => return self.on_event(daemon, event),
            _ => {}
        }
        Task::none()
    }

    /// Talia: the client's answer to "Which device?" is kept at once, as
    /// the signing window keeps it (decided 2026-11-30): asked once per
    /// key, never again.
    fn keep_answer(
        &mut self,
        fingerprint: Fingerprint,
        model: liana_ui::component::device::Model,
    ) -> Task<Message> {
        if self.wallet.key_devices.get(&fingerprint) == Some(&model)
            || !self.wallet.descriptor_keys().contains(&fingerprint)
        {
            return Task::none();
        }
        let mut wallet = self.wallet.as_ref().clone();
        wallet.key_devices.insert(fingerprint, model);
        self.wallet = Arc::new(wallet);
        Task::perform(
            crate::app::state::settings::wallet::remember_key_devices(
                self.datadir.clone(),
                self.network,
                self.wallet.clone(),
                self.wallet.key_devices.clone().into_iter().collect(),
            ),
            Message::WalletUpdated,
        )
    }

    fn act(
        &mut self,
        daemon: Arc<dyn Daemon + Sync + Send>,
        cache: &Cache,
        action: Action,
    ) -> Task<Message> {
        match action {
            Action::SelectCoin(i) => {
                if let Some((_, picked)) = self.coins.get_mut(i) {
                    *picked = !*picked;
                }
            }
            Action::SelectAll => {
                let all = self.coins.iter().all(|(_, picked)| *picked);
                for (_, picked) in self.coins.iter_mut() {
                    *picked = !all;
                }
            }
            Action::FeeLevel(level) => {
                self.fee_mode = FeeMode::Smart(level);
                self.apply_fee_preset(cache);
            }
            Action::FeeManual => self.fee_mode = FeeMode::Manual,
            Action::FeerateEdited(value) => {
                self.fee_mode = FeeMode::Manual;
                if value.is_empty() {
                    self.feerate.value = value;
                    self.feerate.valid = true;
                } else if let Ok(rate) = value.parse::<u64>() {
                    self.feerate.value = value;
                    self.feerate.valid = (MIN_FEERATE_VB..=MAX_FEERATE_VB).contains(&rate);
                }
            }
            Action::Info(info) => self.info = info,
            Action::Build => return self.build(daemon),
            Action::ContinueSkipped => {
                if let Some(built) = self.skipped.take() {
                    self.start_session(built);
                }
            }
            Action::CancelSkipped => {
                // The transactions built for the others stay in Drafts
                // until the next build of this attempt replaces them.
                if let Some(built) = self.skipped.take() {
                    self.built_drafts = built.legs.iter().map(|leg| leg.txid).collect();
                    self.kept_in_drafts = built.legs.len();
                }
            }
            Action::SignAll | Action::AnotherKey => self.open_sign(),
            Action::Back => match self.phase {
                // The drafts stay in Drafts, with the signatures given.
                Phase::Summary | Phase::Choose => self.leave_session(cache),
                Phase::Sign => self.interrupt(),
                // Talia: "Ready to send" has a way back (decided 2026-12-01).
                // The drafts stay in Drafts with their signatures; a session
                // with 21st Capital goes back to its own page, where it can
                // be withdrawn.
                Phase::Sending if self.sending.is_none() => {
                    if self.requested.requests.is_empty() {
                        self.leave_session(cache);
                    } else {
                        self.phase = Phase::Requested;
                    }
                }
                Phase::Cosign => match self.cosign.step {
                    CodeStep::Authenticator if !self.cosign.busy => {
                        self.cosign.step = CodeStep::Email;
                        self.cosign.error = None;
                        self.cosign.totp = form::Value::default();
                    }
                    _ if !self.cosign.busy => {
                        self.cosign = CosignStep::default();
                        self.phase = Phase::Choose;
                    }
                    _ => {}
                },
                _ => {}
            },
            Action::AskCosign => {
                if self.plan().can_cosign {
                    self.cosign = CosignStep::default();
                    self.phase = Phase::Cosign;
                    return self.check_account();
                }
            }
            Action::EmailLink => {
                if !self.cosign.busy {
                    return self.send_otp();
                }
            }
            Action::EmailCode(value) => {
                if let Some(code) = code_of(&value) {
                    self.cosign.email_code.value = code;
                    self.cosign.error = None;
                    // Six digits move on by themselves, as on the iPhone.
                    if self.cosign.email_code.value.len() == CODE_LEN {
                        self.cosign.step = CodeStep::Authenticator;
                    }
                }
            }
            Action::Totp(value) => {
                if let Some(code) = code_of(&value) {
                    self.cosign.totp.value = code;
                    self.cosign.error = None;
                    if self.cosign.totp.value.len() == CODE_LEN && !self.cosign.busy {
                        return self.submit();
                    }
                }
            }
            // The 21st Capital account is under Services (decided 2026-11-30).
            Action::LogIn => return state::redirect(Menu::Services),
            Action::SendAll => return self.send_all(daemon, false),
            Action::SendAnyway => return self.send_all(daemon, true),
            Action::CloseFeeAsk => self.fee_ask = None,
            // As after a payment, Done leads to the vault.
            Action::Done => {
                self.done(cache);
                return state::redirect(Menu::Home);
            }
            Action::RefreshAll => {
                if self.requested.all_ready() {
                    return self.send_all(daemon, false);
                }
            }
            Action::CancelSession => self.requested.ask_cancel = true,
            Action::KeepSession => self.requested.ask_cancel = false,
            Action::ConfirmCancelSession => {
                self.requested.ask_cancel = false;
                self.requested.cancelling = true;
                self.requested.error = None;
                let ids: Vec<String> = self
                    .requested
                    .requests
                    .iter()
                    .map(|r| r.id.clone())
                    .collect();
                return Task::perform(withdraw(ids), |(done, asked, signed_out)| {
                    Message::TaliaRefresh(Event::Withdrawn(done, asked, signed_out))
                });
            }
            Action::ReadAgain => {
                self.waiting_error = None;
                if let Some(task) = self.read_waiting(daemon) {
                    return task;
                }
            }
        }
        Task::none()
    }

    fn on_event(&mut self, daemon: Arc<dyn Daemon + Sync + Send>, event: Event) -> Task<Message> {
        match event {
            Event::Built(Ok(mut built)) => {
                self.building = false;
                // Talia: a transaction whose one output is not this vault's
                // own address is left out, never signed (decided
                // 2026-12-01).
                let descriptor = self.descriptor().clone();
                let (legs, foreign): (Vec<_>, Vec<_>) = built
                    .legs
                    .into_iter()
                    .partition(|leg| plan::pays_the_vault(&descriptor, &leg.psbt));
                built.legs = legs;
                for leg in foreign {
                    tracing::warn!("Refresh: {} does not pay the vault: left out", leg.txid);
                    built.skipped.push(Skipped {
                        outpoint: leg.outpoint,
                        amount: leg.amount + leg.fee,
                        reason: SkipReason::Other(t!("refresh-skip-not-built")),
                    });
                }
                if built.legs.is_empty() {
                    // None of these coins can be refreshed right now.
                    self.left_out = built.skipped;
                    self.error = Some(t!("refresh-none-can"));
                } else if !built.skipped.is_empty() {
                    // The client's word before the session starts with the rest.
                    self.left_out = built.skipped.clone();
                    self.skipped = Some(built);
                } else {
                    self.start_session(built);
                }
            }
            Event::Built(Err(e)) => {
                self.building = false;
                self.error = Some(e);
            }
            Event::LegSigned {
                fingerprint,
                index,
                result,
            } => {
                let Some(step) = self.sign.as_mut() else {
                    return Task::none();
                };
                step.signing.remove(&fingerprint);
                // The page was left while the device was at work: its copy
                // is kept for the pass, and nothing more is asked of it.
                let on_page = self.phase == Phase::Sign;
                // Talia: a device that hands a transaction back with no new
                // signature of its key did not sign it (decided 2026-12-01),
                // as the signing window reads it.
                let result = result.and_then(|psbt| {
                    let asked = self.legs.get(index).map(|leg| &leg.psbt);
                    if asked.is_some_and(|asked| {
                        crate::talia_krux::new_signers(asked, &psbt).contains(&fingerprint)
                    }) {
                        Ok(psbt)
                    } else {
                        Err(Error::HardwareWallet(async_hwi::Error::DeviceDidNotSign))
                    }
                });
                match result {
                    Ok(psbt) => {
                        // Talia: what the device signed is saved into its
                        // draft at once, and is the session's from now on
                        // (decided 2026-12-01): pressing another key,
                        // leaving the page or closing the app never loses
                        // an approval given on the device.
                        let saved = save_signed(daemon.clone(), psbt.clone());
                        if let Some(leg) = self.legs.get_mut(index) {
                            state::merge_signatures(&mut leg.psbt, &psbt);
                        }
                        let Some(step) = self.sign.as_mut() else {
                            return saved;
                        };
                        if let Some(pass) = step
                            .pass
                            .as_mut()
                            .filter(|pass| pass.fingerprint == fingerprint)
                        {
                            if let Some(slot) = pass.signed.get_mut(index) {
                                *slot = Some(psbt);
                            }
                        }
                        let kept = self.keep_confirmed_name(&daemon, fingerprint);
                        if !on_page {
                            return Task::batch([saved, kept]);
                        }
                        // The next one, on the same device, with nothing to
                        // press in between.
                        let next = match self.signer_of(fingerprint) {
                            Ok(device) => self.sign_next(daemon, fingerprint, device),
                            Err(()) => {
                                if let Some(step) = self.sign.as_mut() {
                                    step.error = Some(Error::Message(t!("refresh-device-gone")));
                                }
                                Task::none()
                            }
                        };
                        return Task::batch([saved, kept, next]);
                    }
                    Err(e) => {
                        if let Some(task) = self.while_confirming(fingerprint, &e) {
                            return task;
                        }
                        // Talia: a device that answers "this vault is not on
                        // me" registers it, once, and signs right after
                        // (decided 2026-12-01). A Coldcard tells only now.
                        if on_page && self.needs_the_vault(fingerprint, &e) {
                            return self.register_first(daemon, fingerprint);
                        }
                        // A decline is the client's own word: no error. The
                        // copies signed so far are kept for Try again.
                        if let Some(step) = self.sign.as_mut() {
                            if !matches!(e, Error::HardwareWallet(async_hwi::Error::UserRefused)) {
                                step.error = Some(e);
                            }
                        }
                    }
                }
            }
            // A save that failed is said by the pass's own save at its end:
            // the copy stays with the pass meanwhile.
            Event::LegSaved(txid, Err(e)) => {
                tracing::warn!("Refresh: the signed {txid} could not be saved yet: {e}");
            }
            Event::LegSaved(_, Ok(())) => {}
            Event::RegisteredFirst(fingerprint, res) => {
                return self.registered_first(fingerprint, res);
            }
            Event::AskAgain(fingerprint) => return self.ask_device_again(daemon, fingerprint),
            Event::Absorbed(fingerprint, Ok(copies)) => self.absorbed(fingerprint, copies),
            Event::Absorbed(fingerprint, Err(e)) => {
                if let (Some(_), Some(step)) = (fingerprint, self.sign.as_mut()) {
                    // The copies stay with the pass: pressing the key again
                    // checks them again, with nothing to sign.
                    step.checking = false;
                    step.error = Some(Error::Message(e));
                }
            }
            Event::OurKeys => {}
            Event::Account(Ok(Stored::SignedIn(_))) => self.cosign.signed_in = Some(true),
            Event::Account(Ok(_)) => self.cosign.signed_in = Some(false),
            Event::Account(Err(_)) => self.cosign.signed_in = Some(false),
            Event::OtpSent(Ok(())) => {
                self.cosign.busy = false;
                self.cosign.step = CodeStep::Email;
                self.cosign.email_code = form::Value::default();
                self.cosign.totp = form::Value::default();
            }
            Event::OtpSent(Err(e)) => self.not_submitted(e),
            Event::Submitted(Err(e)) => {
                if matches!(e, AccountError::Unreachable | AccountError::Status(_))
                    && self.cosign.sent_at.is_some()
                {
                    return self.look_up(e);
                }
                self.not_submitted(e);
            }
            Event::LookedUp(error, Ok(list)) => match self.found_batch(&list) {
                Some(submitted) => {
                    tracing::info!(
                        "Refresh: the batch {} was taken after all",
                        submitted.batch_id
                    );
                    return self.on_event(daemon, Event::Submitted(Ok(submitted)));
                }
                None => self.not_submitted(error),
            },
            Event::LookedUp(error, Err(_)) => self.not_submitted(error),
            Event::Submitted(Ok(submitted)) => {
                self.cosign.busy = false;
                let mut requested = Requested {
                    requests: submitted
                        .ids
                        .iter()
                        .map(|id| Request {
                            id: id.clone(),
                            status: if submitted.rejected.is_some() {
                                ServerStatus::Rejected
                            } else {
                                ServerStatus::Pending
                            },
                            rejection_reason: String::new(),
                        })
                        .collect(),
                    rejected: submitted.rejected.clone().map(|reason| {
                        if reason.is_empty() {
                            t!("refresh-over-limit")
                        } else {
                            talia_account::plain(reason)
                        }
                    }),
                    checked_at: Some(Instant::now()),
                    ..Requested::default()
                };
                // The server HAS the batch now: a hiccup recording it here
                // must not read as an error, or the client submits the
                // whole session a second time. A rejected session holds
                // nothing to wait for.
                if requested.rejected.is_none() {
                    if let Err(e) = self.save_waiting(&submitted) {
                        tracing::warn!("Talia: the waiting refresh could not be recorded: {e}");
                        requested.warning = Some(t!("refresh-not-recorded"));
                    }
                }
                self.requested = requested;
                self.cosign = CosignStep::default();
                self.phase = Phase::Requested;
            }
            Event::Mine(Ok(list)) => {
                self.requested.checking = false;
                self.requested.error = None;
                self.requested.signed_out = false;
                self.mine(list);
            }
            Event::Mine(Err(e)) => {
                self.requested.checking = false;
                // The page keeps what it had.
                self.requested.signed_out =
                    matches!(e, AccountError::SignedOut | AccountError::Expired);
                self.requested.error = Some(if self.requested.signed_out {
                    t!("refresh-log-in-to-check")
                } else {
                    t!("refresh-requests-not-loaded")
                });
            }
            Event::WaitingDrafts(Ok(drafts)) => {
                self.waiting_error = None;
                self.waiting_drafts(drafts);
                if self.phase == Phase::Requested {
                    return self.poll();
                }
            }
            Event::WaitingDrafts(Err(e)) => {
                tracing::warn!("Talia: the waiting refresh's drafts could not be read: {e}");
                self.waiting_error = Some(e);
            }
            Event::LegSent { index, result } => return self.leg_sent(daemon, index, result),
            Event::Withdrawn(done, asked, signed_out) => {
                self.requested.cancelling = false;
                self.forget_requests(&done);
                if done.len() == asked {
                    // The drafts stay in Drafts with the client's signature.
                    self.requested = Requested::default();
                    self.kept_in_drafts = self.legs.len();
                    self.legs.clear();
                    self.signed_fps.clear();
                    self.phase = Phase::Pick;
                } else {
                    let kept: Vec<usize> = self
                        .requested
                        .requests
                        .iter()
                        .enumerate()
                        .filter(|(_, r)| !done.contains(&r.id))
                        .map(|(i, _)| i)
                        .collect();
                    self.legs = kept
                        .iter()
                        .filter_map(|i| self.legs.get(*i).cloned())
                        .collect();
                    self.requested.requests = kept
                        .iter()
                        .map(|i| self.requested.requests[*i].clone())
                        .collect();
                    // Talia: signed out, the page says to log in, with the
                    // button (decided 2026-12-01).
                    self.requested.signed_out = signed_out;
                    self.requested.error = Some(if signed_out {
                        t!("refresh-log-in-to-check")
                    } else {
                        t!("refresh-not-withdrawn")
                    });
                }
            }
        }
        Task::none()
    }
}

/// A code as its field takes it: digits only, at most six. `None` when the
/// text holds anything else.
const CODE_LEN: usize = 6;
fn code_of(value: &str) -> Option<String> {
    let code: String = value.chars().filter(|c| !c.is_whitespace()).collect();
    (code.len() <= CODE_LEN && code.chars().all(|c| c.is_ascii_digit())).then_some(code)
}

fn with_account<T: Send + 'static, F>(
    call: impl FnOnce(Arc<talia_account::client::Client>) -> F + Send + 'static,
    event: impl Fn(Result<T, AccountError>) -> Event + Send + 'static,
) -> Task<Message>
where
    F: std::future::Future<Output = Result<T, AccountError>> + Send + 'static,
{
    Task::perform(
        async move {
            match talia_account::shared() {
                Some(client) => call(client).await,
                None => Err(AccountError::Unreachable),
            }
        },
        move |out| Message::TaliaRefresh(event(out)),
    )
}

/// One transaction per coin: one coin in, one output at a fresh address of
/// this vault, the chosen rate on each. Each is saved as a draft at once, as
/// a payment saves itself, so nothing is lost if the window closes. A coin
/// that cannot get its own transaction is skipped with its reason instead of
/// blocking the rest. The drafts the same attempt built before are replaced,
/// unless they hold a signature by now.
pub async fn build(
    daemon: Arc<dyn Daemon + Sync + Send>,
    coins: Vec<(OutPoint, Amount)>,
    feerate_vb: u64,
    network: Network,
    replaces: Vec<Txid>,
    descriptor: LianaDescriptor,
) -> Result<Built, String> {
    let total = coins.len();
    let mut legs = Vec::new();
    let mut skipped = Vec::new();
    let earlier = earlier_addresses(daemon.as_ref(), &descriptor, network).await;
    for (outpoint, amount) in coins {
        let change = earlier.get(&outpoint).cloned();
        match build_one(daemon.as_ref(), outpoint, feerate_vb, network, change).await {
            Ok(leg) => legs.push(leg),
            Err(reason) => skipped.push(Skipped {
                outpoint,
                amount,
                reason,
            }),
        }
    }
    for old in replaces {
        if !legs.iter().any(|leg| leg.txid == old) {
            talia_autosave::replace(daemon.as_ref(), old).await;
        }
    }
    Ok(Built {
        legs,
        skipped,
        total,
    })
}

/// Talia: the change address each coin's earlier refresh pays, read from
/// the drafts that are still there (decided 2026-12-01). A build of the
/// daemon's moves its change index on by one per coin whether the
/// transaction is ever sent or not, and a restore finds coins only so many
/// unused addresses past the last used one (200 for this app's own scan,
/// fewer for other wallets). A coin built again pays the same address:
/// both transactions spend that one coin, so at most one of them can ever
/// reach the chain, and the address still receives one coin only. A server
/// that builds the transactions (Liana Connect) keeps its own addresses:
/// nothing is reused there.
async fn earlier_addresses(
    daemon: &(dyn Daemon + Sync + Send),
    descriptor: &LianaDescriptor,
    network: Network,
) -> HashMap<OutPoint, Address<liana::miniscript::bitcoin::address::NetworkUnchecked>> {
    let mut found = HashMap::new();
    if daemon.backend() == crate::daemon::DaemonBackend::RemoteBackend {
        return found;
    }
    let drafts = match daemon.list_spend_txs().await {
        Ok(res) => res.spend_txs,
        Err(e) => {
            tracing::warn!("Refresh: the drafts could not be read, new addresses are used: {e}");
            return found;
        }
    };
    for draft in drafts {
        let psbt = &draft.psbt;
        let [input] = psbt.unsigned_tx.input.as_slice() else {
            continue;
        };
        if !plan::is_one_coin_refresh(psbt, &input.previous_output)
            || !plan::pays_the_vault(descriptor, psbt)
        {
            continue;
        }
        if let Ok(address) =
            Address::from_script(&psbt.unsigned_tx.output[0].script_pubkey, network)
        {
            found
                .entry(input.previous_output)
                .or_insert_with(|| address.into_unchecked());
        }
    }
    found
}

async fn build_one(
    daemon: &(dyn Daemon + Sync + Send),
    outpoint: OutPoint,
    feerate_vb: u64,
    network: Network,
    change: Option<Address<liana::miniscript::bitcoin::address::NetworkUnchecked>>,
) -> Result<Leg, SkipReason> {
    // No destination: the coin goes to a change address of the vault. For
    // a coin refreshed for the first time, the daemon's next one, a new
    // address for every coin; for a coin with an earlier refresh still in
    // Drafts, that refresh's address (`earlier_addresses`). The change
    // branch on purpose (as on the iPhone): a signing device recognises its
    // own change address and shows the transaction as a transfer back to
    // the vault.
    let psbt = match daemon
        .create_spend_tx(&[outpoint], &HashMap::new(), feerate_vb, change)
        .await
    {
        Ok(CreateSpendResult::Success { psbt, .. }) => psbt,
        Ok(CreateSpendResult::InsufficientFunds { .. }) => return Err(SkipReason::TooSmall),
        Err(e) => return Err(SkipReason::Other(e.to_string())),
    };
    if psbt.unsigned_tx.output.is_empty() {
        return Err(SkipReason::TooSmall);
    }
    // Exactly this coin in and one output, or it is never signed.
    if !plan::is_one_coin_refresh(&psbt, &outpoint) {
        return Err(SkipReason::Other(t!("refresh-skip-not-built")));
    }
    let output = &psbt.unsigned_tx.output[0];
    let destination = Address::from_script(&output.script_pubkey, network)
        .map(|address| address.to_string())
        .map_err(|e| SkipReason::Other(e.to_string()))?;
    let fee = psbt.fee().map_err(|e| SkipReason::Other(e.to_string()))?;
    daemon
        .update_spend_tx(&psbt)
        .await
        .map_err(|e| SkipReason::Other(e.to_string()))?;
    Ok(Leg {
        outpoint,
        txid: psbt.unsigned_tx.compute_txid(),
        amount: output.value,
        fee,
        destination,
        psbt,
        finalized: false,
        sent: false,
        error: None,
    })
}

/// The drafts `txids` as the vault's database holds them now.
async fn drafts(
    daemon: Arc<dyn Daemon + Sync + Send>,
    txids: Vec<Txid>,
) -> Result<HashMap<Txid, Psbt>, String> {
    if txids.is_empty() {
        return Ok(HashMap::new());
    }
    let txs = daemon
        .list_spend_transactions(Some(&txids))
        .await
        .map_err(plain_daemon_error)?;
    Ok(txs
        .into_iter()
        .map(|tx| (tx.psbt.unsigned_tx.compute_txid(), tx.psbt))
        .collect())
}

/// Talia: the Coldcard confirming the vault, asked again in a moment
/// (decided 2026-12-01).
fn ask_again(fingerprint: Fingerprint) -> Task<Message> {
    Task::perform(tokio::time::sleep(crate::hw::CONFIRM_RETRY), move |_| {
        Message::TaliaRefresh(Event::AskAgain(fingerprint))
    })
}

/// Talia: one transaction a device just signed, saved into its draft
/// (decided 2026-12-01). The daemon merges its signatures into what the
/// draft holds, as at the end of a pass.
fn save_signed(daemon: Arc<dyn Daemon + Sync + Send>, psbt: Psbt) -> Task<Message> {
    let txid = psbt.unsigned_tx.compute_txid();
    Task::perform(
        async move {
            daemon
                .update_spend_tx(&psbt)
                .await
                .map_err(plain_daemon_error)
        },
        move |result| Message::TaliaRefresh(Event::LegSaved(txid, result)),
    )
}

/// Save one key's signed copies into the drafts (the daemon merges the
/// signatures into what it holds) and read every draft back. A gap is a
/// bug, never absorbed.
async fn absorb(
    daemon: Arc<dyn Daemon + Sync + Send>,
    copies: Vec<Psbt>,
) -> Result<HashMap<Txid, Psbt>, String> {
    let txids: Vec<Txid> = copies
        .iter()
        .map(|psbt| psbt.unsigned_tx.compute_txid())
        .collect();
    for psbt in &copies {
        daemon
            .update_spend_tx(psbt)
            .await
            .map_err(plain_daemon_error)?;
    }
    let read = drafts(daemon, txids.clone()).await?;
    if txids.iter().any(|txid| !read.contains_key(txid)) {
        return Err(t!("refresh-signed-missing"));
    }
    Ok(read)
}

/// The same wording as on the iPhone for a refused fee. Talia: any other
/// refusal in plain words too, the engine's own in the log (decided
/// 2026-11-30): it showed word for word.
fn plain_send_error(error: DaemonError) -> String {
    let lower = error.to_string().to_lowercase();
    if lower.contains("min relay fee not met")
        || lower.contains("mempool min fee not met")
        || (lower.contains("fee") && lower.contains("too low"))
    {
        tracing::warn!("{error}");
        return t!("refresh-fee-too-low");
    }
    plain_daemon_error(error)
}

/// Broadcast one leg after its pause. `cosigned` is `Some` for a leg of the
/// refresh that was with 21st Capital: their copy (`None` inside when it is
/// not co-signed yet) is merged into the draft first.
async fn send_one(
    daemon: Arc<dyn Daemon + Sync + Send>,
    descriptor: LianaDescriptor,
    txid: Txid,
    cosigned: Option<Option<Psbt>>,
    pause: Duration,
) -> Result<(), String> {
    if !pause.is_zero() {
        tokio::time::sleep(pause).await;
    }
    if let Some(cosigned) = cosigned {
        let signed = cosigned.ok_or_else(|| t!("refresh-not-cosigned-yet"))?;
        daemon
            .update_spend_tx(&signed)
            .await
            .map_err(plain_daemon_error)?;
    }
    let read = drafts(daemon.clone(), vec![txid]).await?;
    let complete = read
        .get(&txid)
        .is_some_and(|psbt| plan::finalized(&descriptor, psbt));
    if !complete {
        return Err(t!("refresh-not-assembled"));
    }
    daemon
        .broadcast_spend_tx(&txid)
        .await
        .map_err(plain_send_error)
}

/// Withdraw the requests at 21st Capital, one by one. A request leaves this
/// computer's record ONLY once the server has the withdrawal. Returns the
/// ids withdrawn, how many were asked, and whether the account was signed
/// out.
async fn withdraw(ids: Vec<String>) -> (Vec<String>, usize, bool) {
    let asked = ids.len();
    let Some(client) = talia_account::shared() else {
        return (Vec::new(), asked, false);
    };
    let mut done = Vec::new();
    let mut signed_out = false;
    for id in ids {
        match api::cancel(&client, &id).await {
            Ok(()) => done.push(id),
            Err(AccountError::SignedOut | AccountError::Expired) => signed_out = true,
            Err(_) => {}
        }
    }
    (done, asked, signed_out)
}

impl From<RefreshPanel> for Box<dyn State> {
    fn from(s: RefreshPanel) -> Box<dyn State> {
        Box::new(s)
    }
}

#[cfg(test)]
mod tests;
