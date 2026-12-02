//! Talia: one tab's lock (decided 2026-12-01).
//!
//! The gate is the lock of the vault a tab opens. It is up from the start
//! when the vault is locked, and then nothing of the vault loads until it is
//! unlocked (`first_open`). Once the vault is open it comes back OVER the
//! vault: on coming back to Talia's window after the chosen time, at once
//! when the Mac sleeps or its screen locks, and, for a window left visible
//! in the background, on the tick once the time is up. The lessons of the
//! iPhone app's `AuthGate` are kept:
//! - the lock never replaces the vault, so a half-made payment, a signing
//!   window or a refresh is still there afterwards (`cover`);
//! - Touch ID asks by itself when the lock appears, but never while the
//!   Mac's own lock screen is up: it waits for the person to be back;
//! - Talia's own prompts take the window's focus without that counting as
//!   the person leaving, unless one stays up beyond the chosen time;
//! - the wrong passwords are counted before they are checked, with growing
//!   waits that survive quitting Talia.
//!
//! Every answer carries the number of the request it answers. Each new
//! gate and each time the lock comes up takes a new number, so an answer
//! arriving late (a password checked for another vault, or for the lock
//! before the Mac locked) never opens anything.
//!
//! After a vault is created or added, the gate offers the lock once.
use std::time::{Duration, Instant};

use liana_ui::widget::Element;

use super::{
    biometrics::{self, MacAnswer, Policy},
    next_tag, reason_open, reason_turn_on,
    record::{away_is_up, check_new_password, delay_after, Left, LockKind, NewPasswordProblem},
    screen,
    store::{self, Change, Check, LockError, PasswordAnswer, Vault},
    system::{Event, Now},
    Effect, Secret, VaultLock,
};

#[derive(Debug, Clone)]
pub enum Message {
    PasswordEdited(Secret),
    Unlock,
    Checked(u64, Result<PasswordAnswer, LockError>),
    TouchId,
    MacAnswered(u64, MacAnswer),
    Forgot,
    BackToVaults,
    Offer(OfferMessage),
}

/// The offer made once after a vault is set up.
#[derive(Debug, Clone)]
pub enum OfferMessage {
    TouchId,
    Password,
    NotNow,
    Form(FormMessage),
    MacAnswered(u64, MacAnswer),
    Saved(u64, Result<VaultLock, LockError>),
    /// "Not now" was written.
    Noted(u64, Result<VaultLock, LockError>),
}

/// A new password's two fields.
#[derive(Debug, Clone)]
pub enum FormMessage {
    First(Secret),
    Second(Secret),
    Save,
    Cancel,
}

/// A new password, typed twice.
#[derive(Debug, Default)]
pub struct NewPassword {
    pub first: Secret,
    pub second: Secret,
    pub problem: Option<NewPasswordProblem>,
    pub saving: bool,
}

/// What a new password's form asks for after a message.
pub enum FormStep {
    Stay,
    Cancel,
    Save(Secret),
}

impl NewPassword {
    pub fn update(&mut self, message: FormMessage) -> FormStep {
        if self.saving {
            return FormStep::Stay;
        }
        match message {
            FormMessage::First(s) => {
                self.first = s;
                self.problem = None;
            }
            FormMessage::Second(s) => {
                self.second = s;
                self.problem = None;
            }
            FormMessage::Cancel => return FormStep::Cancel,
            FormMessage::Save => {
                match check_new_password(self.first.as_str(), self.second.as_str()) {
                    Err(problem) => {
                        self.problem = Some(problem);
                        self.second = Secret::default();
                    }
                    Ok(()) => {
                        self.saving = true;
                        return FormStep::Save(self.first.clone());
                    }
                }
            }
        }
        FormStep::Stay
    }
}

#[derive(Debug)]
pub enum OfferStep {
    Choose,
    AskingMac,
    Saving,
    NewPassword(NewPassword),
}

#[derive(Debug)]
pub struct Offer {
    /// This Mac can use Touch ID.
    pub touch_id: bool,
    pub step: OfferStep,
    /// The last way chosen did not turn the lock on.
    pub failed: bool,
}

/// Why the lock offers no way in, only the vault list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Closed {
    /// The vault's settings could not be read when it was opened.
    Unreadable,
    /// A lock of a kind a later version wrote.
    Newer,
    /// macOS cannot ask for Touch ID or the Mac's password now.
    NoTouchId,
}

pub struct Gate {
    vault: Vault,
    lock: VaultLock,
    /// This gate's number, for the offer's answers.
    id: u64,
    /// The number of this time the lock is up, for the answers to it.
    generation: u64,
    /// The lock is up.
    covered: bool,
    /// Nothing of the vault is loaded yet.
    first_open: bool,
    /// Talia's window has the focus, as far as is known.
    focused: bool,
    /// The tab is the one its pane shows.
    visible: bool,
    /// When the window was left.
    left: Option<Left>,
    /// Touch ID was asked by itself for this time the lock is up.
    mac_asked: bool,
    /// A Touch ID prompt of this lock is on screen.
    mac_busy: bool,
    password: Secret,
    checking: bool,
    wrong: bool,
    check_failed: bool,
    forgot: bool,
    /// macOS answered that it cannot ask now.
    no_touch_id: bool,
    /// The settings could not be read when the vault was opened.
    unreadable: bool,
    /// The wait by the steady clock, so a clock set forward does not end it
    /// early in this session.
    steady_wait: Option<Instant>,
    offer_due: bool,
    offer: Option<Offer>,
}

fn reply_mac(tag: u64, answer: MacAnswer) -> Message {
    Message::MacAnswered(tag, answer)
}

fn reply_checked(tag: u64, result: Result<PasswordAnswer, LockError>) -> Message {
    Message::Checked(tag, result)
}

impl Gate {
    /// The lock of a vault that is open: the vault was just set up, or its
    /// lock is off. It comes over the vault later if the lock is switched on.
    pub fn open(vault: Vault, lock: VaultLock) -> Self {
        Self {
            vault,
            lock,
            id: next_tag(),
            generation: next_tag(),
            covered: false,
            first_open: false,
            focused: true,
            visible: true,
            left: None,
            mac_asked: false,
            mac_busy: false,
            password: Secret::default(),
            checking: false,
            wrong: false,
            check_failed: false,
            forgot: false,
            no_touch_id: false,
            unreadable: false,
            steady_wait: None,
            offer_due: false,
            offer: None,
        }
    }

    /// The lock of a vault being opened from the vault list: up from the
    /// start when the vault is locked, with Touch ID asked at once.
    pub fn opening(vault: Vault, lock: VaultLock, now: Now) -> (Self, Vec<Effect<Message>>) {
        let locked = lock.locks();
        let mut gate = Self::open(vault, lock);
        if !locked {
            return (gate, Vec::new());
        }
        gate.covered = true;
        gate.first_open = true;
        let effects = gate.prompt(now);
        (gate, effects)
    }

    /// A vault whose settings could not be read: it does not open, and the
    /// lock offers the vault list only.
    pub fn unreadable(vault: Vault) -> Self {
        let mut gate = Self::open(vault, VaultLock::default());
        gate.covered = true;
        gate.first_open = true;
        gate.unreadable = true;
        gate
    }

    pub fn vault(&self) -> &Vault {
        &self.vault
    }

    pub fn lock(&self) -> &VaultLock {
        &self.lock
    }

    /// The number the answers to this time the lock is up carry.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// The lock is up.
    pub fn covered(&self) -> bool {
        self.covered
    }

    /// The lock is up before anything of the vault was loaded.
    pub fn first_open(&self) -> bool {
        self.covered && self.first_open
    }

    /// Why the lock offers no way in, if it does not.
    pub fn closed(&self) -> Option<Closed> {
        if self.unreadable {
            Some(Closed::Unreadable)
        } else if self.lock.kind == LockKind::Unknown {
            Some(Closed::Newer)
        } else if self.no_touch_id && self.lock.kind == LockKind::TouchId {
            Some(Closed::NoTouchId)
        } else {
            None
        }
    }

    /// The vault was just created or added: the lock is to be offered once
    /// it shows.
    pub fn expect_offer(&mut self) {
        self.offer_due = true;
    }

    pub fn offer_due(&self) -> bool {
        self.offer_due
    }

    pub fn offer(&self) -> Option<&Offer> {
        self.offer.as_ref()
    }

    /// The vault is on screen: the offer, if it is due and was never made
    /// for this vault. It is marked made once it is answered: a lock turned
    /// on, or "Not now".
    pub fn start_offer(&mut self, touch_id: bool) -> Vec<Effect<Message>> {
        if !self.offer_due {
            return Vec::new();
        }
        self.offer_due = false;
        // Answered in this session already, even if that was not written.
        let offered = self.lock.offered;
        self.refresh();
        if offered || self.lock.offered || self.lock.locks() {
            return Vec::new();
        }
        self.offer = Some(Offer {
            touch_id,
            step: OfferStep::Choose,
            failed: false,
        });
        Vec::new()
    }

    /// The lock as the settings file holds it now: it may have been changed
    /// in Settings, or in another tab. `false` when it could not be read.
    fn refresh(&mut self) -> bool {
        match store::read(&self.vault) {
            Ok(lock) => {
                self.lock = lock;
                true
            }
            Err(e) => {
                tracing::warn!("Reading the vault's lock: {e}");
                false
            }
        }
    }

    /// The lock comes up, with a new number: whatever was asked before is
    /// answered to nobody.
    fn cover(&mut self) {
        self.covered = true;
        self.generation = next_tag();
        self.password = Secret::default();
        self.checking = false;
        self.mac_busy = false;
        self.mac_asked = false;
        self.wrong = false;
        self.check_failed = false;
        self.forgot = false;
        self.no_touch_id = false;
    }

    fn uncover(&mut self, now: Now) -> Vec<Effect<Message>> {
        self.covered = false;
        self.generation = next_tag();
        self.password = Secret::default();
        self.checking = false;
        self.mac_busy = false;
        self.wrong = false;
        self.check_failed = false;
        self.forgot = false;
        // Unlocked with the window elsewhere: the time away starts now,
        // and coming straight back is not leaving.
        self.left = (!self.focused).then_some(Left {
            wall_ms: now.wall_ms,
            steady: now.steady,
            in_prompt: false,
            grace: true,
        });
        if self.first_open {
            self.first_open = false;
            vec![Effect::Opened]
        } else {
            Vec::new()
        }
    }

    /// The lock is up and the person is here: Touch ID asks by itself once,
    /// a password gets the cursor.
    fn prompt(&mut self, _now: Now) -> Vec<Effect<Message>> {
        if !self.covered || !self.focused || !self.visible || self.closed().is_some() {
            return Vec::new();
        }
        match self.lock.kind {
            LockKind::TouchId if !self.mac_busy && !self.mac_asked => {
                self.mac_asked = true;
                self.ask_mac()
            }
            LockKind::Password => vec![Effect::Focus(super::password_field())],
            _ => Vec::new(),
        }
    }

    fn ask_mac(&mut self) -> Vec<Effect<Message>> {
        self.mac_busy = true;
        vec![Effect::AskMac {
            reason: reason_open(&self.vault.name),
            policy: Policy::TouchIdOrMacPassword,
            tag: self.generation,
            reply: reply_mac,
        }]
    }

    /// The tab came to the front of its pane, or went behind another: a
    /// lock that comes to the front asks as it would on appearing. Only the
    /// tab in front asks, so two locked tabs never prompt at once.
    pub fn set_visible(&mut self, visible: bool, now: Now) -> Vec<Effect<Message>> {
        let shown = visible && !self.visible;
        self.visible = visible;
        if shown {
            self.prompt(now)
        } else {
            Vec::new()
        }
    }

    /// The tab moved to another pane, or within one, and its answers go to
    /// a tab id that is gone: what was asked is dropped, and the lock can
    /// be tried again.
    pub fn moved(&mut self) {
        if self.checking || self.mac_busy {
            self.generation = next_tag();
            self.checking = false;
            self.mac_busy = false;
        }
        if let Some(offer) = self.offer.as_mut() {
            match &mut offer.step {
                OfferStep::AskingMac | OfferStep::Saving => offer.step = OfferStep::Choose,
                OfferStep::NewPassword(form) => form.saving = false,
                OfferStep::Choose => {}
            }
        }
    }

    /// The window or the Mac changed, or a second went by.
    pub fn on_event(&mut self, event: Event, now: Now) -> Vec<Effect<Message>> {
        match event {
            Event::WindowUnfocused => {
                self.focused = false;
                if self.left.is_none() {
                    self.left = Some(Left {
                        wall_ms: now.wall_ms,
                        steady: now.steady,
                        // A prompt of Talia's own took the focus.
                        in_prompt: self.mac_busy || biometrics::prompts().open,
                        grace: false,
                    });
                }
                Vec::new()
            }
            Event::WindowFocused => {
                self.focused = true;
                let left = self.left.take();
                if self.covered {
                    return self.prompt(now);
                }
                self.refresh();
                if self.lock.locks()
                    && away_is_up(
                        left,
                        biometrics::prompts(),
                        now.pair(),
                        self.lock.lock_after,
                    )
                {
                    self.cover();
                    return self.prompt(now);
                }
                Vec::new()
            }
            Event::MacLocked => {
                self.left = None;
                self.refresh();
                // Up again even if it was up: an answer to the lock as it
                // was before the Mac locked opens nothing.
                if self.lock.locks() {
                    self.cover();
                }
                Vec::new()
            }
            Event::MacUnlocked => self.prompt(now),
            // A window left visible behind others, or on another screen, is
            // covered once the time is up; it asks when it is back.
            Event::Tick => {
                if self.covered || self.focused || self.left.is_none() {
                    return Vec::new();
                }
                self.refresh();
                if self.lock.locks()
                    && away_is_up(
                        self.left,
                        biometrics::prompts(),
                        now.pair(),
                        self.lock.lock_after,
                    )
                {
                    self.cover();
                }
                Vec::new()
            }
        }
    }

    /// How long before another password is looked at.
    pub fn wait_left(&self, now: Now) -> Duration {
        let steady = self
            .steady_wait
            .map(|until| until.saturating_duration_since(now.steady))
            .unwrap_or_default();
        self.lock.wait_left(now.wall_ms).max(steady)
    }

    pub fn update(&mut self, message: Message, now: Now) -> Vec<Effect<Message>> {
        match message {
            Message::PasswordEdited(password) => {
                if self.covered && !self.checking && self.wait_left(now).is_zero() {
                    self.password = password;
                    self.wrong = false;
                    self.check_failed = false;
                }
                Vec::new()
            }
            Message::Unlock => {
                if !self.covered || self.checking || self.unreadable {
                    return Vec::new();
                }
                // The lock as it is now: switched off elsewhere (which asked
                // the lock there), the vault opens.
                self.refresh();
                if !self.lock.locks() {
                    return self.uncover(now);
                }
                if self.lock.kind != LockKind::Password
                    || self.password.is_empty()
                    || !self.wait_left(now).is_zero()
                {
                    return Vec::new();
                }
                self.checking = true;
                vec![Effect::CheckPassword {
                    password: self.password.clone(),
                    tag: self.generation,
                    reply: reply_checked,
                }]
            }
            Message::Checked(tag, result) => {
                if tag != self.generation || !self.checking {
                    return Vec::new();
                }
                self.checking = false;
                self.password = Secret::default();
                let check = match result {
                    Ok(answer) if answer.wallet_id == self.vault.wallet_id => answer.check,
                    Ok(_) => {
                        tracing::error!("A password answer for another vault was dropped");
                        return Vec::new();
                    }
                    Err(e) => {
                        tracing::error!("Checking the vault's password: {e}");
                        self.check_failed = true;
                        return Vec::new();
                    }
                };
                match check {
                    Check::Right => {
                        self.lock.after_right_try();
                        self.steady_wait = None;
                        if self.covered {
                            return self.uncover(now);
                        }
                        Vec::new()
                    }
                    Check::Wrong(lock) => {
                        let wait = delay_after(lock.wrong_tries);
                        self.steady_wait = (!wait.is_zero()).then(|| now.steady + wait);
                        self.lock = lock;
                        self.wrong = true;
                        vec![Effect::Focus(super::password_field())]
                    }
                    Check::Waiting(lock) => {
                        self.lock = lock;
                        self.wrong = true;
                        Vec::new()
                    }
                    Check::NotAPassword(lock) => {
                        self.lock = lock;
                        if !self.lock.locks() {
                            return self.uncover(now);
                        }
                        self.prompt(now)
                    }
                }
            }
            Message::TouchId => {
                if !self.covered || self.mac_busy || self.unreadable {
                    return Vec::new();
                }
                self.refresh();
                if !self.lock.locks() {
                    return self.uncover(now);
                }
                if self.lock.kind != LockKind::TouchId {
                    return Vec::new();
                }
                self.no_touch_id = false;
                self.mac_asked = true;
                self.ask_mac()
            }
            Message::MacAnswered(tag, answer) => {
                if tag != self.generation || !self.mac_busy {
                    return Vec::new();
                }
                self.mac_busy = false;
                match answer {
                    MacAnswer::Passed if self.covered && self.lock.kind == LockKind::TouchId => {
                        self.uncover(now)
                    }
                    MacAnswer::Unavailable => {
                        self.no_touch_id = true;
                        Vec::new()
                    }
                    _ => Vec::new(),
                }
            }
            Message::Forgot => {
                self.forgot = true;
                Vec::new()
            }
            Message::BackToVaults => vec![Effect::BackToVaults],
            Message::Offer(message) => self.update_offer(message),
        }
    }

    fn update_offer(&mut self, message: OfferMessage) -> Vec<Effect<Message>> {
        let id = self.id;
        match message {
            OfferMessage::Noted(tag, result) => {
                if tag == id {
                    match result {
                        Ok(lock) => self.lock = lock,
                        Err(e) => tracing::warn!("Keeping that the lock was offered: {e}"),
                    }
                }
                return Vec::new();
            }
            OfferMessage::Saved(tag, result) => {
                if tag != id {
                    return Vec::new();
                }
                match result {
                    Ok(lock) => {
                        self.lock = lock;
                        self.offer = None;
                    }
                    Err(e) => {
                        tracing::error!("Saving the vault's lock: {e}");
                        if let Some(offer) = self.offer.as_mut() {
                            offer.step = OfferStep::Choose;
                            offer.failed = true;
                        }
                    }
                }
                return Vec::new();
            }
            _ => {}
        }
        let Some(offer) = self.offer.as_mut() else {
            return Vec::new();
        };
        match (message, &mut offer.step) {
            (OfferMessage::NotNow, OfferStep::Choose) => {
                self.offer = None;
                self.lock.offered = true;
                vec![Effect::Save {
                    change: Change::Offered,
                    tag: id,
                    reply: |tag, r| Message::Offer(OfferMessage::Noted(tag, r)),
                }]
            }
            (OfferMessage::TouchId, OfferStep::Choose) if offer.touch_id => {
                offer.step = OfferStep::AskingMac;
                offer.failed = false;
                vec![Effect::AskMac {
                    reason: reason_turn_on(&self.vault.name),
                    policy: Policy::TouchIdOnly,
                    tag: id,
                    reply: |tag, answer| Message::Offer(OfferMessage::MacAnswered(tag, answer)),
                }]
            }
            (OfferMessage::MacAnswered(tag, answer), OfferStep::AskingMac) if tag == id => {
                // Only Touch ID that passed switches it on; anything else
                // goes back to the choice, saying the lock is not on.
                if answer == MacAnswer::Passed {
                    offer.step = OfferStep::Saving;
                    vec![Effect::Save {
                        change: Change::TouchId,
                        tag: id,
                        reply: |tag, r| Message::Offer(OfferMessage::Saved(tag, r)),
                    }]
                } else {
                    offer.step = OfferStep::Choose;
                    offer.failed = true;
                    Vec::new()
                }
            }
            (OfferMessage::Password, OfferStep::Choose) => {
                offer.step = OfferStep::NewPassword(NewPassword::default());
                offer.failed = false;
                vec![Effect::Focus(super::new_password_field())]
            }
            (OfferMessage::Form(message), OfferStep::NewPassword(form)) => {
                match form.update(message) {
                    FormStep::Stay => Vec::new(),
                    FormStep::Cancel => {
                        offer.step = OfferStep::Choose;
                        Vec::new()
                    }
                    FormStep::Save(password) => vec![Effect::Save {
                        change: Change::Password(password),
                        tag: id,
                        reply: |tag, r| Message::Offer(OfferMessage::Saved(tag, r)),
                    }],
                }
            }
            _ => Vec::new(),
        }
    }

    /// The lock screen, as it is now.
    pub fn view(&self, now: Now) -> Element<'_, Message> {
        if let Some(closed) = self.closed() {
            return screen::view(screen::Lock {
                name: &self.vault.name,
                way: screen::Way::Closed,
                problem: Some(match closed {
                    Closed::Unreadable => screen::Problem::Unreadable,
                    Closed::Newer => screen::Problem::Newer,
                    Closed::NoTouchId => screen::Problem::NoTouchId,
                }),
                forgot: false,
                first_open: self.first_open,
            });
        }
        let wait = self.wait_left(now);
        let problem = if !wait.is_zero() {
            Some(screen::Problem::Wait(wait))
        } else if self.check_failed {
            Some(screen::Problem::CouldNotCheck)
        } else if self.wrong {
            Some(screen::Problem::Wrong)
        } else {
            None
        };
        let way = match self.lock.kind {
            LockKind::TouchId => screen::Way::TouchId {
                asking: self.mac_busy,
            },
            _ => screen::Way::Password {
                value: self.password.as_str(),
                checking: self.checking,
            },
        };
        screen::view(screen::Lock {
            name: &self.vault.name,
            way,
            problem,
            forgot: self.forgot,
            first_open: self.first_open,
        })
    }

    /// The offer's dialog, while it is open.
    pub fn offer_view(&self) -> Option<Element<'_, Message>> {
        self.offer.as_ref().and_then(screen::offer)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::talia_lock::{
        biometrics::PromptHeld,
        record::LockAfter,
        store::tests::{quick_password, temp_vault},
    };

    fn password_lock(after: LockAfter) -> VaultLock {
        let mut lock = quick_password("correct horse");
        lock.lock_after = after;
        lock
    }

    fn touch_id_lock(after: LockAfter) -> VaultLock {
        VaultLock {
            kind: LockKind::TouchId,
            lock_after: after,
            ..VaultLock::default()
        }
    }

    fn asks_mac(effects: &[Effect<Message>]) -> bool {
        effects.iter().any(|e| {
            matches!(
                e,
                Effect::AskMac {
                    policy: Policy::TouchIdOrMacPassword,
                    ..
                }
            )
        })
    }

    /// The number the work in `effects` will answer with.
    pub(crate) fn tag_of<M>(effects: &[Effect<M>]) -> u64 {
        effects
            .iter()
            .find_map(|e| match e {
                Effect::AskMac { tag, .. }
                | Effect::CheckPassword { tag, .. }
                | Effect::Save { tag, .. } => Some(*tag),
                _ => None,
            })
            .expect("work with an answer")
    }

    fn answer(gate: &Gate, check: Check) -> Result<PasswordAnswer, LockError> {
        Ok(PasswordAnswer {
            wallet_id: gate.vault().wallet_id.clone(),
            check,
        })
    }

    /// An open vault whose lock is `lock`, on disk as well.
    fn open_gate(tag: &str, lock: VaultLock) -> Gate {
        let vault = temp_vault(tag, Some(lock.clone()));
        Gate::open(vault, lock)
    }

    fn cleanup(gate: &Gate) {
        let _ = std::fs::remove_dir_all(gate.vault().datadir.path());
    }

    fn set_file_lock(gate: &Gate, lock: Option<VaultLock>) {
        let path = gate
            .vault()
            .network_dir()
            .path()
            .join(crate::app::settings::SETTINGS_FILE_NAME);
        let mut settings: crate::app::settings::LianaSettings =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        settings.wallets[0].lock = lock;
        std::fs::write(&path, serde_json::to_vec(&settings).unwrap()).unwrap();
    }

    #[test]
    fn a_locked_vault_opens_behind_the_lock_and_touch_id_asks_at_once() {
        let vault = temp_vault("first-touch", Some(touch_id_lock(LockAfter::OneMinute)));
        let now = Now::current();
        let (mut gate, effects) = Gate::opening(vault, touch_id_lock(LockAfter::OneMinute), now);
        assert!(gate.first_open());
        assert!(asks_mac(&effects));
        let tag = tag_of(&effects);
        // A refused prompt: still locked, and the button asks again.
        assert!(gate
            .update(Message::MacAnswered(tag, MacAnswer::Refused), now)
            .is_empty());
        assert!(gate.first_open());
        let again = gate.update(Message::TouchId, now);
        assert!(asks_mac(&again));
        let opened = gate.update(Message::MacAnswered(tag_of(&again), MacAnswer::Passed), now);
        assert!(matches!(opened.as_slice(), [Effect::Opened]));
        assert!(!gate.covered());
        cleanup(&gate);
    }

    #[test]
    fn a_vault_without_a_lock_opens_at_once() {
        let vault = temp_vault("first-off", None);
        let (gate, effects) = Gate::opening(vault, VaultLock::default(), Now::current());
        assert!(!gate.covered());
        assert!(effects.is_empty());
        cleanup(&gate);
    }

    #[test]
    fn a_password_opens_only_when_right() {
        let vault = temp_vault("first-password", Some(password_lock(LockAfter::OneMinute)));
        let now = Now::current();
        let (mut gate, effects) = Gate::opening(vault, password_lock(LockAfter::OneMinute), now);
        assert!(matches!(effects.as_slice(), [Effect::Focus(_)]));
        // Nothing typed: nothing checked.
        assert!(gate.update(Message::Unlock, now).is_empty());
        gate.update(Message::PasswordEdited(Secret::new("guess".into())), now);
        let check = gate.update(Message::Unlock, now);
        assert!(matches!(check.as_slice(), [Effect::CheckPassword { .. }]));
        let tag = tag_of(&check);
        // A second press while it is checked asks nothing more.
        assert!(gate.update(Message::Unlock, now).is_empty());
        let mut counted = password_lock(LockAfter::OneMinute);
        counted.after_wrong_try(now.wall_ms);
        let wrong = answer(&gate, Check::Wrong(counted));
        gate.update(Message::Checked(tag, wrong), now);
        assert!(gate.first_open());
        gate.update(
            Message::PasswordEdited(Secret::new("correct horse".into())),
            now,
        );
        let check = gate.update(Message::Unlock, now);
        let right = answer(&gate, Check::Right);
        let opened = gate.update(Message::Checked(tag_of(&check), right), now);
        assert!(matches!(opened.as_slice(), [Effect::Opened]));
        cleanup(&gate);
    }

    #[test]
    fn a_late_answer_opens_nothing() {
        let now = Now::current();
        let mut gate = open_gate("late", password_lock(LockAfter::OneMinute));
        gate.on_event(Event::MacLocked, now);
        gate.update(
            Message::PasswordEdited(Secret::new("correct horse".into())),
            now,
        );
        let check = gate.update(Message::Unlock, now);
        let tag = tag_of(&check);
        // The Mac locks while the password is checked: the lock comes up
        // again, and the answer to the lock before opens nothing.
        gate.on_event(Event::MacLocked, now);
        let right = answer(&gate, Check::Right);
        assert!(gate.update(Message::Checked(tag, right), now).is_empty());
        assert!(gate.covered());
        // An answer nobody asked for is dropped too.
        let gen = gate.generation();
        let right = answer(&gate, Check::Right);
        assert!(gate.update(Message::Checked(gen, right), now).is_empty());
        assert!(gate.covered());
        // So is a right answer made for another vault.
        gate.update(
            Message::PasswordEdited(Secret::new("correct horse".into())),
            now,
        );
        let check = gate.update(Message::Unlock, now);
        let other = Ok(PasswordAnswer {
            wallet_id: crate::app::settings::WalletId::new("other".into(), Some(9)),
            check: Check::Right,
        });
        assert!(gate
            .update(Message::Checked(tag_of(&check), other), now)
            .is_empty());
        assert!(gate.covered());
        // And a Touch ID answer to the lock as it was.
        assert!(gate
            .update(Message::MacAnswered(tag, MacAnswer::Passed), now)
            .is_empty());
        assert!(gate.covered());
        cleanup(&gate);
    }

    #[test]
    fn the_wait_takes_no_password() {
        let vault = temp_vault("wait", Some(password_lock(LockAfter::OneMinute)));
        let now = Now::current();
        let (mut gate, _) = Gate::opening(vault, password_lock(LockAfter::OneMinute), now);
        let mut counted = password_lock(LockAfter::OneMinute);
        for _ in 0..5 {
            counted.after_wrong_try(now.wall_ms);
        }
        gate.update(Message::PasswordEdited(Secret::new("guess".into())), now);
        let check = gate.update(Message::Unlock, now);
        let wrong = answer(&gate, Check::Wrong(counted));
        gate.update(Message::Checked(tag_of(&check), wrong), now);
        assert_eq!(gate.wait_left(now), Duration::from_secs(30));
        // Typing and Unlock do nothing until the wait is over.
        gate.update(
            Message::PasswordEdited(Secret::new("correct horse".into())),
            now,
        );
        assert!(gate.update(Message::Unlock, now).is_empty());
        // A clock set forward does not end it in this session.
        let forward = Now {
            wall_ms: now.wall_ms + 3_600_000,
            steady: now.steady + Duration::from_secs(1),
        };
        assert_eq!(gate.wait_left(forward), Duration::from_secs(29));
        let later = now.plus_secs(30);
        assert!(gate.wait_left(later).is_zero());
        gate.update(
            Message::PasswordEdited(Secret::new("correct horse".into())),
            later,
        );
        assert!(matches!(
            gate.update(Message::Unlock, later).as_slice(),
            [Effect::CheckPassword { .. }]
        ));
        cleanup(&gate);
    }

    #[test]
    fn coming_back_after_the_chosen_time_locks_again() {
        for (after, seconds) in [
            (LockAfter::AtOnce, 0),
            (LockAfter::OneMinute, 60),
            (LockAfter::FiveMinutes, 300),
            (LockAfter::FifteenMinutes, 900),
        ] {
            let mut gate = open_gate("relock", password_lock(after));
            let left = Now::current();
            if seconds > 0 {
                gate.on_event(Event::WindowUnfocused, left);
                gate.on_event(Event::WindowFocused, left.plus_secs(seconds - 1));
                assert!(!gate.covered(), "{:?} before its time", after);
            }
            gate.on_event(Event::WindowUnfocused, left);
            let effects = gate.on_event(Event::WindowFocused, left.plus_secs(seconds));
            assert!(gate.covered(), "{:?} at its time", after);
            // Locked again over the vault: no way back to the list.
            assert!(!gate.first_open());
            // The password field gets the cursor.
            assert!(matches!(effects.as_slice(), [Effect::Focus(_)]));
            cleanup(&gate);
        }
    }

    #[test]
    fn a_window_left_in_the_background_is_covered_once_the_time_is_up() {
        let mut gate = open_gate("background", touch_id_lock(LockAfter::OneMinute));
        let left = Now::current();
        gate.on_event(Event::WindowUnfocused, left);
        assert!(gate.on_event(Event::Tick, left.plus_secs(59)).is_empty());
        assert!(!gate.covered());
        // Time up with the window still elsewhere: covered, nothing asked.
        assert!(gate.on_event(Event::Tick, left.plus_secs(60)).is_empty());
        assert!(gate.covered());
        // Touch ID asks once the person is back.
        assert!(asks_mac(
            &gate.on_event(Event::WindowFocused, left.plus_secs(90))
        ));
        cleanup(&gate);
    }

    #[test]
    fn touch_id_asks_by_itself_when_the_person_comes_back() {
        let mut gate = open_gate("relock-touch", touch_id_lock(LockAfter::OneMinute));
        let left = Now::current();
        gate.on_event(Event::WindowUnfocused, left);
        let effects = gate.on_event(Event::WindowFocused, left.plus_secs(61));
        assert!(gate.covered());
        assert!(asks_mac(&effects));
        // Talia's own prompt takes the focus: that is not leaving, and its
        // answer opens the vault without the lock coming straight back.
        gate.on_event(Event::WindowUnfocused, left.plus_secs(62));
        gate.update(
            Message::MacAnswered(tag_of(&effects), MacAnswer::Passed),
            left.plus_secs(63),
        );
        assert!(!gate.covered());
        assert!(gate
            .on_event(Event::WindowFocused, left.plus_secs(64))
            .is_empty());
        assert!(!gate.covered());
        cleanup(&gate);
    }

    #[test]
    fn unlocked_with_the_window_elsewhere_the_time_away_starts_then() {
        let mut gate = open_gate("unlock-away", touch_id_lock(LockAfter::OneMinute));
        let t = Now::current();
        gate.on_event(Event::MacLocked, t);
        gate.on_event(Event::WindowUnfocused, t);
        let ask = gate.update(Message::TouchId, t);
        gate.update(Message::MacAnswered(tag_of(&ask), MacAnswer::Passed), t);
        assert!(!gate.covered());
        // Never came back: covered a minute later.
        gate.on_event(Event::Tick, t.plus_secs(61));
        assert!(gate.covered());
        cleanup(&gate);
    }

    #[test]
    fn a_settings_prompt_left_up_for_an_hour_is_time_away() {
        let mut gate = open_gate("long-prompt", password_lock(LockAfter::OneMinute));
        let t = Now::current();
        // Settings > Lock asks Touch ID; the prompt takes the focus.
        let held = PromptHeld::start();
        gate.on_event(Event::WindowUnfocused, t);
        // While it is up the vault stays as it is for a while...
        gate.on_event(Event::Tick, t.plus_secs(30));
        assert!(!gate.covered());
        // ...but not for an hour.
        gate.on_event(Event::Tick, t.plus_secs(3600));
        assert!(gate.covered());
        drop(held);
        cleanup(&gate);

        // Up for an hour, then Cancel, then back: locked.
        let mut gate = open_gate("long-prompt-2", password_lock(LockAfter::OneMinute));
        let t = Now::current();
        let held = PromptHeld::start();
        gate.on_event(Event::WindowUnfocused, t);
        drop(held);
        // The prompt's end is read from the real clock; the return is an
        // hour later.
        gate.on_event(Event::WindowFocused, t.plus_secs(3600));
        assert!(gate.covered());
        cleanup(&gate);
    }

    #[test]
    fn a_settings_prompt_passed_is_not_leaving() {
        let mut gate = open_gate("short-prompt", password_lock(LockAfter::AtOnce));
        let t = Now::current();
        let mut held = PromptHeld::start();
        gate.on_event(Event::WindowUnfocused, t);
        held.passed();
        drop(held);
        // Straight back after it passed: still open, even at once.
        assert!(gate
            .on_event(Event::WindowFocused, Now::current())
            .is_empty());
        assert!(!gate.covered());
        cleanup(&gate);
    }

    #[test]
    fn sleep_or_a_screen_lock_locks_at_once_and_asks_once_back() {
        let mut gate = open_gate("sleep", touch_id_lock(LockAfter::FifteenMinutes));
        let now = Now::current();
        // Whatever the chosen time, at once; and no prompt behind the Mac's
        // own lock screen.
        assert!(gate.on_event(Event::MacLocked, now).is_empty());
        assert!(gate.covered());
        assert!(!gate.first_open());
        // Back: the screen unlocked with Talia in front.
        let ask = gate.on_event(Event::MacUnlocked, now.plus_secs(5));
        assert!(asks_mac(&ask));
        // Only once by itself.
        assert!(gate
            .on_event(Event::WindowFocused, now.plus_secs(6))
            .is_empty());
        gate.update(
            Message::MacAnswered(tag_of(&ask), MacAnswer::Refused),
            now.plus_secs(7),
        );
        assert!(gate.covered());
        // Another screen lock: asked again when the person is back, and only
        // if Talia's window is in front.
        gate.on_event(Event::MacLocked, now.plus_secs(8));
        gate.on_event(Event::WindowUnfocused, now.plus_secs(9));
        assert!(gate
            .on_event(Event::MacUnlocked, now.plus_secs(10))
            .is_empty());
        assert!(asks_mac(
            &gate.on_event(Event::WindowFocused, now.plus_secs(11))
        ));
        cleanup(&gate);
    }

    #[test]
    fn only_the_tab_in_front_asks_for_touch_id() {
        let mut gate = open_gate("hidden-tab", touch_id_lock(LockAfter::AtOnce));
        let now = Now::current();
        gate.set_visible(false, now);
        gate.on_event(Event::WindowUnfocused, now);
        assert!(gate
            .on_event(Event::WindowFocused, now.plus_secs(1))
            .is_empty());
        assert!(gate.covered());
        // Brought to the front: it asks then.
        assert!(asks_mac(&gate.set_visible(true, now.plus_secs(2))));
        cleanup(&gate);
    }

    #[test]
    fn a_moved_tab_can_try_again() {
        let now = Now::current();
        let mut gate = open_gate("moved", touch_id_lock(LockAfter::AtOnce));
        gate.on_event(Event::MacLocked, now);
        let ask = gate.update(Message::TouchId, now);
        // The tab moves while the prompt is up: its answer is lost on the way.
        gate.moved();
        // The lock is not stuck: Touch ID can be asked again, and the old
        // answer, should it come, opens nothing.
        let again = gate.update(Message::TouchId, now);
        assert!(asks_mac(&again));
        assert!(gate
            .update(Message::MacAnswered(tag_of(&ask), MacAnswer::Passed), now)
            .is_empty());
        assert!(gate.covered());
        cleanup(&gate);

        let mut gate = open_gate("moved-password", password_lock(LockAfter::AtOnce));
        gate.on_event(Event::MacLocked, now);
        gate.update(Message::PasswordEdited(Secret::new("guess".into())), now);
        gate.update(Message::Unlock, now);
        gate.moved();
        gate.update(
            Message::PasswordEdited(Secret::new("correct horse".into())),
            now,
        );
        assert!(matches!(
            gate.update(Message::Unlock, now).as_slice(),
            [Effect::CheckPassword { .. }]
        ));
        cleanup(&gate);
    }

    #[test]
    fn touch_id_that_cannot_ask_leaves_the_vault_list() {
        let now = Now::current();
        let mut gate = open_gate("no-touch", touch_id_lock(LockAfter::AtOnce));
        gate.on_event(Event::MacLocked, now);
        let ask = gate.update(Message::TouchId, now);
        gate.update(
            Message::MacAnswered(tag_of(&ask), MacAnswer::Unavailable),
            now,
        );
        assert_eq!(gate.closed(), Some(Closed::NoTouchId));
        assert!(matches!(
            gate.update(Message::BackToVaults, now).as_slice(),
            [Effect::BackToVaults]
        ));
        cleanup(&gate);
    }

    #[test]
    fn a_lock_switched_off_elsewhere_opens_on_the_next_try() {
        let now = Now::current();
        let mut gate = open_gate("off-elsewhere", password_lock(LockAfter::AtOnce));
        gate.on_event(Event::MacLocked, now);
        // Switched off in another tab, which asked the password there.
        set_file_lock(&gate, Some(VaultLock::default()));
        gate.update(Message::PasswordEdited(Secret::new("anything".into())), now);
        assert!(gate.update(Message::Unlock, now).is_empty());
        assert!(!gate.covered());
        cleanup(&gate);
    }

    #[test]
    fn a_lock_from_a_later_version_offers_the_vault_list_only() {
        let now = Now::current();
        let newer: VaultLock = serde_json::from_str(r#"{"kind":"passkey"}"#).unwrap();
        let vault = temp_vault("newer", Some(newer.clone()));
        let (mut gate, effects) = Gate::opening(vault, newer, now);
        assert!(gate.first_open());
        assert!(effects.is_empty());
        assert_eq!(gate.closed(), Some(Closed::Newer));
        gate.update(Message::PasswordEdited(Secret::new("anything".into())), now);
        assert!(gate.update(Message::Unlock, now).is_empty());
        assert!(gate.update(Message::TouchId, now).is_empty());
        assert!(gate.first_open());
        cleanup(&gate);
    }

    #[test]
    fn a_vault_without_a_lock_never_locks_again() {
        let mut gate = open_gate("never", VaultLock::default());
        let now = Now::current();
        gate.on_event(Event::MacLocked, now);
        gate.on_event(Event::WindowUnfocused, now);
        gate.on_event(Event::Tick, now.plus_secs(3600));
        gate.on_event(Event::WindowFocused, now.plus_secs(3600));
        assert!(!gate.covered());
        cleanup(&gate);
    }

    #[test]
    fn a_lock_switched_on_in_settings_applies_from_then_on() {
        let mut gate = open_gate("switched", VaultLock::default());
        let now = Now::current();
        set_file_lock(&gate, Some(password_lock(LockAfter::AtOnce)));
        gate.on_event(Event::WindowUnfocused, now);
        gate.on_event(Event::WindowFocused, now.plus_secs(1));
        assert!(gate.covered());
        cleanup(&gate);
    }

    #[test]
    fn forgot_password_leads_back_to_the_vault_list() {
        let mut gate = open_gate("forgot", password_lock(LockAfter::AtOnce));
        let now = Now::current();
        gate.on_event(Event::MacLocked, now);
        assert!(gate.update(Message::Forgot, now).is_empty());
        assert!(gate.forgot);
        assert!(matches!(
            gate.update(Message::BackToVaults, now).as_slice(),
            [Effect::BackToVaults]
        ));
        cleanup(&gate);
    }

    #[test]
    fn the_offer_after_setup_is_made_once() {
        let now = Now::current();
        let mut gate = open_gate("offer", VaultLock::default());
        // Not due: a vault opened from the list is never offered it.
        assert!(gate.start_offer(true).is_empty());
        assert!(gate.offer().is_none());
        gate.expect_offer();
        assert!(gate.start_offer(true).is_empty());
        assert!(gate.offer().is_some());
        // Not now: closed, written, and never again for this vault.
        let noted = gate.update(Message::Offer(OfferMessage::NotNow), now);
        assert!(matches!(
            noted.as_slice(),
            [Effect::Save {
                change: Change::Offered,
                ..
            }]
        ));
        assert!(gate.offer().is_none());
        gate.expect_offer();
        assert!(gate.start_offer(true).is_empty());
        assert!(gate.offer().is_none());
        // Nor in a later session, where the file says it was offered.
        let marked = VaultLock {
            offered: true,
            ..VaultLock::default()
        };
        let mut later = open_gate("offer-later", marked);
        later.expect_offer();
        later.start_offer(true);
        assert!(later.offer().is_none());
        cleanup(&gate);
        cleanup(&later);
    }

    #[test]
    fn the_offer_switches_touch_id_on_only_when_it_passed() {
        let now = Now::current();
        let mut gate = open_gate("offer-touch", VaultLock::default());
        gate.expect_offer();
        gate.start_offer(true);
        let ask = gate.update(Message::Offer(OfferMessage::TouchId), now);
        assert!(matches!(
            ask.as_slice(),
            [Effect::AskMac {
                policy: Policy::TouchIdOnly,
                ..
            }]
        ));
        // Turned down (or "Use Password…"): back to the choice, saying the
        // lock is not on, and not marked as offered.
        let refused = Message::Offer(OfferMessage::MacAnswered(tag_of(&ask), MacAnswer::Refused));
        assert!(gate.update(refused, now).is_empty());
        let offer = gate.offer().unwrap();
        assert!(matches!(offer.step, OfferStep::Choose));
        assert!(offer.failed);
        assert!(!gate.lock().offered);

        // Passed: saved; a failed save goes back to the choice too.
        let ask = gate.update(Message::Offer(OfferMessage::TouchId), now);
        let passed = Message::Offer(OfferMessage::MacAnswered(tag_of(&ask), MacAnswer::Passed));
        let saved = gate.update(passed, now);
        assert!(matches!(
            saved.as_slice(),
            [Effect::Save {
                change: Change::TouchId,
                ..
            }]
        ));
        let failed = Err(LockError::File("disk full".into()));
        gate.update(
            Message::Offer(OfferMessage::Saved(tag_of(&saved), failed)),
            now,
        );
        assert!(gate.offer().unwrap().failed);
        let ok = Ok(touch_id_lock(LockAfter::OneMinute));
        let ask = gate.update(Message::Offer(OfferMessage::TouchId), now);
        let passed = Message::Offer(OfferMessage::MacAnswered(tag_of(&ask), MacAnswer::Passed));
        let saved = gate.update(passed, now);
        gate.update(Message::Offer(OfferMessage::Saved(tag_of(&saved), ok)), now);
        assert!(gate.offer().is_none());
        cleanup(&gate);

        // A Mac without Touch ID is offered the password only.
        let mut gate = open_gate("offer-no-touch", VaultLock::default());
        gate.expect_offer();
        gate.start_offer(false);
        assert!(gate
            .update(Message::Offer(OfferMessage::TouchId), now)
            .is_empty());
        cleanup(&gate);
    }

    #[test]
    fn the_offers_password_is_typed_twice() {
        let mut gate = open_gate("offer-password", VaultLock::default());
        let now = Now::current();
        gate.expect_offer();
        gate.start_offer(false);
        gate.update(Message::Offer(OfferMessage::Password), now);
        let form = |m| Message::Offer(OfferMessage::Form(m));
        gate.update(form(FormMessage::First(Secret::new("short".into()))), now);
        gate.update(form(FormMessage::Second(Secret::new("short".into()))), now);
        assert!(gate.update(form(FormMessage::Save), now).is_empty());
        gate.update(
            form(FormMessage::First(Secret::new("correct horse".into()))),
            now,
        );
        gate.update(
            form(FormMessage::Second(Secret::new("correct hors".into()))),
            now,
        );
        assert!(gate.update(form(FormMessage::Save), now).is_empty());
        gate.update(
            form(FormMessage::Second(Secret::new("correct horse".into()))),
            now,
        );
        let saved = gate.update(form(FormMessage::Save), now);
        assert!(matches!(
            saved.as_slice(),
            [Effect::Save {
                change: Change::Password(_),
                ..
            }]
        ));
        // Cancel goes back to the choice, not away.
        let mut gate2 = open_gate("offer-password-2", VaultLock::default());
        gate2.expect_offer();
        gate2.start_offer(false);
        gate2.update(Message::Offer(OfferMessage::Password), now);
        gate2.update(form(FormMessage::Cancel), now);
        assert!(matches!(gate2.offer().unwrap().step, OfferStep::Choose));
        cleanup(&gate);
        cleanup(&gate2);
    }
}
