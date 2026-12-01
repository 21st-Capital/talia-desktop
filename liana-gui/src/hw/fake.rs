//! Talia: signing devices on a test bench (decided 2026-12-01), and the
//! poll and the clock of a window that uses them.
//!
//! A bench device answers as the device library answers for the real one,
//! with the same words: a Coldcard returns from registering a vault before
//! the client confirms it on its screen, says "busy" to a transaction while
//! that question is up, and "Miniscript wallet not found" for a name it does
//! not hold. Its client presses ENTER or CANCEL when the test says so.
//!
//! The poll is `refresh` in `hw.rs` without the cable: it opens a device
//! once per run, under the name `refresh` gives it, and after that only says
//! it is still there; a new run starts when the poll's name changes. A device
//! opens once at a time, as on macOS: a second open while a handle lives
//! fails.
//!
//! The harness runs a window as the app does: every task it returns runs on
//! its own, its messages come back to the window, and the poll lists the
//! devices every 2 seconds. Under a paused clock (`start_paused`) the waits
//! pass at once.

use std::{
    collections::HashSet,
    sync::{Arc, Mutex, Weak},
    time::Duration,
};

use async_hwi::{AddressScript, DeviceKind, Error as HWIError, Version, HWI};
use iced::{
    futures::{channel::mpsc, StreamExt},
    Task,
};
use liana::miniscript::bitcoin::{
    bip32::{DerivationPath, Fingerprint, Xpub},
    ecdsa,
    psbt::Psbt,
    secp256k1, PublicKey,
};

use super::{ConnectedList, HardwareWallet, HardwareWalletMessage, HardwareWallets};
use crate::app::message::Message;

/// What the device library says for a Coldcard busy with another question.
pub const BUSY: &str = "UnexpectedResponse(Busy)";
/// A Coldcard asked with a name it does not hold.
pub const NOT_FOUND: &str = r#"Decoding(Protocol("Miniscript wallet not found"))"#;
/// A Coldcard set to another network than the vault.
pub const WRONG_CHAIN: &str = r#"Decoding(Protocol("wrong chain"))"#;
/// A Ledger asked to sign with a registration it does not accept for the
/// vault: the Bitcoin app's status 0xB008, as the device library words it.
pub const SIGNATURE_FAIL: &str = "Device {\n    command: 4,\n    status: SignatureFail,\n}";
/// The registration a bench Ledger gives a vault, and the only one it signs
/// with.
pub const LEDGER_TOKEN: [u8; 32] = [7u8; 32];

/// How the bench device's client behaves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Normal,
    /// Set to another network: it refuses the vault.
    WrongChain,
    /// The client refuses every transaction.
    Refusing,
    /// The transaction shows, and the client never answers.
    Hanging,
    /// The device answers with the transaction as it came, no signature
    /// added (a device asked under another vault's name).
    SignsNothing,
}

#[derive(Debug, Default)]
struct BenchState {
    /// The vaults it holds: name, descriptor.
    stored: Vec<(String, String)>,
    /// A vault sent to it, waiting for ENTER on its screen.
    pending: Option<(String, String)>,
    mode: Mode,
    /// The names it was sent vaults under.
    enrolled: Vec<String>,
    /// The name each transaction or address was asked with.
    asked: Vec<String>,
    signed: usize,
    /// Addresses it showed.
    shown: usize,
    in_flight: usize,
    most_in_flight: usize,
    opened: usize,
    handle: Weak<Handle>,
    /// Another program has it open (Ledger Live, Sparrow).
    other_app: Option<Arc<Handle>>,
}

/// The one open handle of a device.
#[derive(Debug)]
struct Handle;

/// A signing device on the bench.
#[derive(Debug)]
pub struct Bench {
    pub id: String,
    pub kind: DeviceKind,
    pub fingerprint: Fingerprint,
    state: Mutex<BenchState>,
}

impl Bench {
    fn new(id: String, kind: DeviceKind, fingerprint: &str) -> Arc<Self> {
        use std::str::FromStr;
        Arc::new(Self {
            id,
            kind,
            fingerprint: Fingerprint::from_str(fingerprint).unwrap(),
            state: Mutex::new(BenchState::default()),
        })
    }

    /// A Coldcard Q: its id ends with the model its version names, as
    /// `refresh` writes it.
    pub fn coldcard(fingerprint: &str) -> Arc<Self> {
        Self::new(
            format!("coldcard-\"fake-{fingerprint}\"-53566-52240-q1"),
            DeviceKind::Coldcard,
            fingerprint,
        )
    }

    /// A Coldcard Q on another port of its own: a test that looks at which
    /// devices Talia holds uses an id no other test uses.
    pub fn coldcard_on(fingerprint: &str, port: &str) -> Arc<Self> {
        Self::new(
            format!("coldcard-\"{port}\"-53566-52240-q1"),
            DeviceKind::Coldcard,
            fingerprint,
        )
    }

    /// A Jade: it holds a vault under a name, and answers whether it holds
    /// this vault under it.
    pub fn jade(fingerprint: &str) -> Arc<Self> {
        Self::new(
            format!("jade-fake-{fingerprint}"),
            DeviceKind::Jade,
            fingerprint,
        )
    }

    /// A BitBox02: it holds a vault by its descriptor, and answers whether
    /// it does.
    pub fn bitbox(fingerprint: &str) -> Arc<Self> {
        Self::new(
            format!("bitbox-fake-{fingerprint}"),
            DeviceKind::BitBox02,
            fingerprint,
        )
    }

    /// A Ledger Nano X: its USB product id ends its id, as `refresh` writes it.
    pub fn ledger(fingerprint: &str) -> Arc<Self> {
        Self::new(
            format!("ledger-\"fake-{fingerprint}\"-11415-{}", 0x4011),
            DeviceKind::Ledger,
            fingerprint,
        )
    }

    fn state(&self) -> std::sync::MutexGuard<'_, BenchState> {
        self.state.lock().unwrap()
    }

    /// It holds this vault under this name already.
    pub fn holding(self: Arc<Self>, name: &str, descriptor: &str) -> Arc<Self> {
        self.state()
            .stored
            .push((name.to_string(), descriptor.to_string()));
        self
    }

    pub fn set_mode(&self, mode: Mode) {
        self.state().mode = mode;
    }

    /// The client presses ENTER on "Create new miniscript wallet?". A vault
    /// it already holds under another name, or a name another vault has, is
    /// refused, as the Coldcard refuses them. Whether it saved one.
    pub fn press_enter(&self) -> bool {
        let mut state = self.state();
        let Some((name, descriptor)) = state.pending.take() else {
            return false;
        };
        if state
            .stored
            .iter()
            .any(|(held_name, held)| *held == descriptor || *held_name == name)
        {
            return false;
        }
        state.stored.push((name, descriptor));
        true
    }

    /// The client presses CANCEL on its question.
    pub fn press_cancel(&self) {
        self.state().pending = None;
    }

    pub fn question_open(&self) -> bool {
        self.state().pending.is_some()
    }

    pub fn stored(&self) -> Vec<(String, String)> {
        self.state().stored.clone()
    }

    pub fn enrolled(&self) -> Vec<String> {
        self.state().enrolled.clone()
    }

    pub fn asked(&self) -> Vec<String> {
        self.state().asked.clone()
    }

    pub fn signed(&self) -> usize {
        self.state().signed
    }

    pub fn shown(&self) -> usize {
        self.state().shown
    }

    pub fn most_in_flight(&self) -> usize {
        self.state().most_in_flight
    }

    pub fn opened(&self) -> usize {
        self.state().opened
    }

    /// Whether a handle on it is open.
    pub fn held(&self) -> bool {
        self.state().handle.upgrade().is_some()
    }

    /// Another program opens it, if no one holds it. Whether it could.
    pub fn open_in_another_app(&self) -> bool {
        let mut state = self.state();
        if state.handle.upgrade().is_some() {
            return false;
        }
        let handle = Arc::new(Handle);
        state.handle = Arc::downgrade(&handle);
        state.other_app = Some(handle);
        true
    }

    /// The other program lets go of it.
    pub fn close_the_other_app(&self) {
        self.state().other_app = None;
    }

    fn version(&self) -> Version {
        match self.kind {
            DeviceKind::Coldcard => Version {
                major: 6,
                minor: 3,
                patch: 3,
                prerelease: None,
            },
            _ => Version {
                major: 2,
                minor: 4,
                patch: 1,
                prerelease: None,
            },
        }
    }

    /// Opens it, as hidapi on macOS: once at a time.
    pub fn open(
        self: &Arc<Self>,
        name: Option<String>,
        token: Option<[u8; 32]>,
    ) -> Result<Arc<dyn HWI + Send + Sync>, String> {
        let mut state = self.state();
        if state.handle.upgrade().is_some() {
            return Err(
                "hid_open_path: failed to open IOHIDDevice from mach entry: (0xE00002C5) \
                 (iokit/common) exclusive access and device already open"
                    .to_string(),
            );
        }
        let handle = Arc::new(Handle);
        state.handle = Arc::downgrade(&handle);
        state.opened += 1;
        Ok(Arc::new(FakeDevice {
            bench: self.clone(),
            name,
            token,
            _handle: handle,
        }))
    }
}

/// An open handle on a bench device, with the name it was opened with.
#[derive(Debug)]
pub struct FakeDevice {
    bench: Arc<Bench>,
    name: Option<String>,
    token: Option<[u8; 32]>,
    _handle: Arc<Handle>,
}

/// Counts a transaction on the device for as long as it is there.
struct InFlight(Arc<Bench>);

impl InFlight {
    fn new(bench: &Arc<Bench>) -> Self {
        let mut state = bench.state();
        state.in_flight += 1;
        state.most_in_flight = state.most_in_flight.max(state.in_flight);
        Self(bench.clone())
    }
}

impl Drop for InFlight {
    fn drop(&mut self) {
        self.0.state().in_flight -= 1;
    }
}

/// A made-up signature of `fingerprint`'s keys on every input.
pub fn add_signature(psbt: &mut Psbt, fingerprint: Fingerprint) {
    let secp = secp256k1::Secp256k1::signing_only();
    let signature = ecdsa::Signature::sighash_all(secp.sign_ecdsa(
        &secp256k1::Message::from_digest([3u8; 32]),
        &secp256k1::SecretKey::from_slice(&[7u8; 32]).unwrap(),
    ));
    for input in &mut psbt.inputs {
        let keys: Vec<_> = input
            .bip32_derivation
            .iter()
            .filter(|(_, (fp, _))| *fp == fingerprint)
            .map(|(key, _)| *key)
            .collect();
        for key in keys {
            input.partial_sigs.insert(PublicKey::new(key), signature);
        }
        // A taproot input: a script signature for each leaf of the key.
        let tap: Vec<_> = input
            .tap_key_origins
            .iter()
            .filter(|(_, (_, (fp, _)))| *fp == fingerprint)
            .flat_map(|(key, (leaves, _))| leaves.iter().map(move |leaf| (*key, *leaf)))
            .collect();
        for at in tap {
            let secp = secp256k1::Secp256k1::new();
            let keypair = secp256k1::Keypair::from_seckey_slice(&secp, &[7u8; 32]).unwrap();
            let signature = secp
                .sign_schnorr_no_aux_rand(&secp256k1::Message::from_digest([3u8; 32]), &keypair);
            input.tap_script_sigs.insert(
                at,
                liana::miniscript::bitcoin::taproot::Signature {
                    signature,
                    sighash_type: liana::miniscript::bitcoin::TapSighashType::Default,
                },
            );
        }
    }
}

#[async_trait::async_trait]
impl HWI for FakeDevice {
    fn device_kind(&self) -> DeviceKind {
        self.bench.kind
    }

    async fn get_version(&self) -> Result<Version, HWIError> {
        Ok(self.bench.version())
    }

    async fn get_master_fingerprint(&self) -> Result<Fingerprint, HWIError> {
        Ok(self.bench.fingerprint)
    }

    async fn get_extended_pubkey(&self, _path: &DerivationPath) -> Result<Xpub, HWIError> {
        Err(HWIError::UnimplementedMethod)
    }

    async fn register_wallet(
        &self,
        name: &str,
        policy: &str,
    ) -> Result<Option<[u8; 32]>, HWIError> {
        let mut state = self.bench.state();
        if state.mode == Mode::WrongChain {
            return Err(HWIError::Device(WRONG_CHAIN.to_string()));
        }
        state.enrolled.push(name.to_string());
        match self.bench.kind {
            DeviceKind::Coldcard => {
                // Back at once: the question is on its screen now.
                state.pending = Some((name.to_string(), policy.to_string()));
                Ok(None)
            }
            DeviceKind::Ledger => {
                // A Ledger answers once the client has approved, with the
                // token it signs with from then on.
                state.stored.push((name.to_string(), policy.to_string()));
                Ok(Some(LEDGER_TOKEN))
            }
            _ => {
                // A Jade or a BitBox answers once the client has approved,
                // and keeps the vault itself.
                state.stored.push((name.to_string(), policy.to_string()));
                Ok(None)
            }
        }
    }

    async fn is_wallet_registered(&self, name: &str, policy: &str) -> Result<bool, HWIError> {
        // A Jade answers for the vault under that name, as the device
        // library compares it: another vault under the name is not it.
        let jade = self.bench.kind == DeviceKind::Jade;
        Ok(self
            .bench
            .state()
            .stored
            .iter()
            .any(|(held, theirs)| held == name && (!jade || theirs == policy)))
    }

    async fn display_address(&self, _script: &AddressScript) -> Result<(), HWIError> {
        let mut state = self.bench.state();
        let name = self.name.clone().unwrap_or_default();
        state.asked.push(name.clone());
        // The name first, then whether its screen is free.
        if !state.stored.iter().any(|(held, _)| *held == name) {
            return Err(HWIError::Device(NOT_FOUND.to_string()));
        }
        if state.pending.is_some() {
            return Err(HWIError::Device(BUSY.to_string()));
        }
        state.shown += 1;
        Ok(())
    }

    async fn sign_tx(&self, psbt: &mut Psbt) -> Result<(), HWIError> {
        let _on_device = InFlight::new(&self.bench);
        let mode = {
            let mut state = self.bench.state();
            let name = self.name.clone().unwrap_or_default();
            state.asked.push(name.clone());
            if self.bench.kind == DeviceKind::Coldcard {
                // The upload is refused while its question is up, before
                // the name is looked at.
                if state.pending.is_some() {
                    return Err(HWIError::Device(BUSY.to_string()));
                }
                if !state.stored.iter().any(|(held, _)| *held == name) {
                    return Err(HWIError::Device(NOT_FOUND.to_string()));
                }
            } else if self.bench.kind == DeviceKind::Ledger {
                // As the device library: a Ledger is never asked without
                // the vault's registration, and refuses one it did not give.
                match self.token {
                    None => return Err(HWIError::UnimplementedMethod),
                    Some(token) if token != LEDGER_TOKEN => {
                        return Err(HWIError::Device(SIGNATURE_FAIL.to_string()))
                    }
                    Some(_) => {}
                }
            } else if !state.stored.iter().any(|(held, policy)| {
                *held == name || (self.bench.kind == DeviceKind::BitBox02 && !policy.is_empty())
            }) {
                return Err(HWIError::Device("Wallet not registered".to_string()));
            }
            state.mode
        };
        match mode {
            Mode::Refusing => return Err(HWIError::UserRefused),
            Mode::Hanging => {
                iced::futures::future::pending::<()>().await;
            }
            Mode::SignsNothing => return Ok(()),
            Mode::Normal | Mode::WrongChain => {}
        }
        add_signature(psbt, self.bench.fingerprint);
        self.bench.state().signed += 1;
        Ok(())
    }
}

/// `refresh` without the cable.
#[derive(Default)]
pub struct Poll {
    id: Option<String>,
    connected: HashSet<String>,
    /// What this run lent, closed when a new run starts, as `refresh`
    /// closes it when its poll stops.
    leases: super::Leases,
    /// How many runs it started.
    pub runs: usize,
    /// The devices it could not open.
    pub refused: Vec<String>,
}

impl Poll {
    /// One round of the poll for this list.
    pub fn tick(&mut self, hws: &HardwareWallets, plugged: &[Arc<Bench>]) -> HardwareWalletMessage {
        let id = hws.poll_id();
        if self.id.as_deref() != Some(id.as_str()) {
            // A new name is a new run, from nothing.
            self.id = Some(id);
            self.connected.clear();
            self.leases = super::Leases::default();
            self.runs += 1;
        }
        let wallet = hws.wallet.clone();
        let mut new = Vec::new();
        let mut still = Vec::new();
        let mut coldcard_vaults = Vec::new();
        let mut jade_names = Vec::new();
        for bench in plugged {
            if self.connected.contains(&bench.id) {
                still.push(bench.id.clone());
                continue;
            }
            let fingerprint = bench.fingerprint;
            let (name, token, registered) = match bench.kind {
                // As `refresh`: the name it holds the vault under, else the
                // one kept.
                DeviceKind::Coldcard => {
                    let stored = bench.stored();
                    let name = wallet
                        .as_deref()
                        .map(|wallet| super::coldcard_name(wallet, fingerprint, Some(&stored)));
                    coldcard_vaults.push((fingerprint, stored));
                    (name, None, None)
                }
                // As the Jade and BitBox handlers: the device is asked
                // whether it holds the vault (a Jade under the name kept for
                // it, a BitBox by its descriptor).
                DeviceKind::Jade | DeviceKind::BitBox02 => {
                    // As `open_jade`: a Jade says the names of the vaults
                    // it holds.
                    if bench.kind == DeviceKind::Jade {
                        let names = bench.stored().into_iter().map(|(name, _)| name).collect();
                        jade_names.push((fingerprint, names));
                    }
                    match wallet.as_deref() {
                        Some(wallet) => {
                            let name = wallet.name_on(&bench.kind.to_string(), fingerprint);
                            let descriptor = wallet.main_descriptor.to_string();
                            let holds = bench.stored().iter().any(|(held, policy)| {
                                if bench.kind == DeviceKind::Jade {
                                    *held == name && *policy == descriptor
                                } else {
                                    *policy == descriptor
                                }
                            });
                            (Some(name), None, Some(holds))
                        }
                        None => (None, None, Some(false)),
                    }
                }
                // As `handle_ledger_device`: its registration, with its token.
                _ => match wallet.as_deref().and_then(|wallet| {
                    let cfg = wallet
                        .hardware_wallets
                        .iter()
                        .find(|cfg| cfg.fingerprint == fingerprint)?;
                    Some((wallet.name_on(&cfg.kind, fingerprint), cfg.token()))
                }) {
                    Some((name, token)) => (Some(name), Some(token), Some(true)),
                    None => (None, None, Some(false)),
                },
            };
            match bench.open(name, token) {
                Ok(device) => new.push(HardwareWallet::Supported {
                    id: bench.id.clone(),
                    device,
                    kind: bench.kind,
                    fingerprint,
                    version: Some(bench.version()),
                    registered,
                    alias: hws.aliases.get(&fingerprint).cloned(),
                }),
                Err(e) => {
                    tracing::info!("{} could not be opened: {e}", bench.id);
                    self.refused.push(bench.id.clone());
                    new.extend(super::in_use(&bench.id, bench.kind, &e));
                }
            }
        }
        if let Some(wallet) = &wallet {
            let keys = wallet.descriptor_keys();
            for hw in &mut new {
                if let HardwareWallet::Supported {
                    id,
                    kind,
                    fingerprint,
                    version,
                    ..
                } = hw
                {
                    if !keys.contains(fingerprint) {
                        *hw = HardwareWallet::Unsupported {
                            id: id.clone(),
                            kind: *kind,
                            version: version.clone(),
                            reason: super::UnsupportedReason::NotPartOfWallet(*fingerprint),
                        };
                    }
                }
            }
        }
        self.leases.lend(&mut new);
        self.connected = still
            .iter()
            .cloned()
            .chain(new.iter().filter_map(|hw| match hw {
                HardwareWallet::Unsupported { .. } => None,
                other => Some(other.id().clone()),
            }))
            .collect();
        HardwareWalletMessage::List(ConnectedList {
            new,
            still,
            coldcard_vaults,
            jade_names,
        })
    }
}

/// A window the harness runs: what it shows of the devices, and its update.
pub trait Window {
    /// The window's device list, while it polls.
    fn devices(&self) -> Option<&HardwareWallets>;
    fn update(&mut self, message: Message) -> Task<Message>;
}

/// The poll's pace in `refresh`.
pub const POLL_EVERY: Duration = Duration::from_secs(2);

/// A window, its devices and its clock.
pub struct Harness<W: Window> {
    pub window: W,
    pub plugged: Vec<Arc<Bench>>,
    pub poll: Poll,
    sender: mpsc::UnboundedSender<Message>,
    receiver: mpsc::UnboundedReceiver<Message>,
    next_poll: tokio::time::Instant,
    /// Every message the window was sent, shortened, for a failure's report.
    pub log: Vec<String>,
}

impl<W: Window> Harness<W> {
    pub fn new(window: W, plugged: Vec<Arc<Bench>>) -> Self {
        let (sender, receiver) = mpsc::unbounded();
        Self {
            window,
            plugged,
            poll: Poll::default(),
            sender,
            receiver,
            next_poll: tokio::time::Instant::now(),
            log: Vec::new(),
        }
    }

    /// The window is sent `message`; its task runs on its own.
    pub fn send(&mut self, message: Message) {
        let mut said = format!("{message:?}");
        said.truncate(120);
        self.log.push(said);
        let task = self.window.update(message);
        if let Some(mut stream) = iced_runtime::task::into_stream(task) {
            let sender = self.sender.clone();
            tokio::spawn(async move {
                while let Some(action) = stream.next().await {
                    if let iced_runtime::Action::Output(message) = action {
                        let _ = sender.unbounded_send(message);
                    }
                }
            });
        }
    }

    /// The next thing that happens before `until`: a task's message, or the
    /// poll. False once `until` is reached.
    async fn step(&mut self, until: tokio::time::Instant) -> bool {
        let poll_at = self.next_poll;
        tokio::select! {
            biased;
            Some(message) = self.receiver.next() => {
                self.send(message);
                true
            }
            _ = tokio::time::sleep_until(poll_at), if poll_at < until => {
                self.next_poll = poll_at + POLL_EVERY;
                if let Some(hws) = self.window.devices() {
                    let list = self.poll.tick(hws, &self.plugged);
                    self.send(Message::HardwareWallets(list));
                }
                true
            }
            _ = tokio::time::sleep_until(until) => false,
        }
    }

    /// Runs for this long.
    pub async fn run_for(&mut self, time: Duration) {
        let until = tokio::time::Instant::now() + time;
        while self.step(until).await {}
    }

    /// Runs until `done` holds, for at most `time`. Whether it came to hold.
    pub async fn run_until(&mut self, time: Duration, done: impl Fn(&W) -> bool) -> bool {
        let until = tokio::time::Instant::now() + time;
        loop {
            if done(&self.window) {
                return true;
            }
            if !self.step(until).await {
                return done(&self.window);
            }
        }
    }

    /// What the window was sent, for a failing test.
    pub fn report(&self) -> String {
        self.log.join("\n")
    }
}
