//! Talia: one tab's lock (decided 2026-12-01).
//!
//! The gate is the lock of the vault a tab opens. It is up from the start
//! when the vault is locked, and then nothing of the vault loads until it is
//! unlocked (`first_open`). Once the vault is open it comes back OVER the
//! vault: on coming back to Talia's window after the chosen time, and at
//! once when the Mac sleeps or its screen locks. The lessons of the iPhone
//! app's `AuthGate` are kept:
//! - the lock never replaces the vault, so a half-made payment, a signing
//!   window or a refresh is still there afterwards (`cover`);
//! - Touch ID asks by itself when the lock appears, but never while the
//!   Mac's own lock screen is up: it waits for the person to be back;
//! - Talia's own prompts take the window's focus without that counting as
//!   the person leaving;
//! - the wrong passwords are counted before they are checked, with growing
//!   waits that survive quitting Talia.
//!
//! After a vault is created or added, the gate offers the lock once.
use std::time::{Duration, Instant};

use liana_ui::widget::Element;

use super::{
    biometrics::{self, Policy},
    reason_open, reason_turn_on,
    record::{check_new_password, delay_after, should_relock, LockKind, NewPasswordProblem},
    screen,
    store::{self, Change, Check, LockError, Vault},
    system::{Event, Now},
    Effect, Secret, VaultLock,
};

#[derive(Debug, Clone)]
pub enum Message {
    PasswordEdited(Secret),
    Unlock,
    Checked(Result<Check, LockError>),
    TouchId,
    MacAnswered(bool),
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
    MacAnswered(bool),
    Saved(Result<VaultLock, LockError>),
    Marked(Result<VaultLock, LockError>),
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
    NewPassword(NewPassword),
}

#[derive(Debug)]
pub struct Offer {
    /// This Mac can use Touch ID.
    pub touch_id: bool,
    pub step: OfferStep,
}

pub struct Gate {
    vault: Vault,
    lock: VaultLock,
    /// The lock is up.
    covered: bool,
    /// Nothing of the vault is loaded yet.
    first_open: bool,
    /// Talia's window has the focus, as far as is known.
    focused: bool,
    /// The tab is the one its pane shows.
    visible: bool,
    /// When the window was left: the wall clock and the steady clock.
    left_at: Option<(i64, Instant)>,
    /// Touch ID was asked by itself for this time the lock is up.
    mac_asked: bool,
    /// A Touch ID prompt of this lock is on screen.
    mac_busy: bool,
    password: Secret,
    checking: bool,
    wrong: bool,
    unreadable: bool,
    forgot: bool,
    /// The wait by the steady clock, so a clock set forward does not end it
    /// early in this session.
    steady_wait: Option<Instant>,
    offer_due: bool,
    offer: Option<Offer>,
}

fn reply_mac(passed: bool) -> Message {
    Message::MacAnswered(passed)
}

fn reply_checked(result: Result<Check, LockError>) -> Message {
    Message::Checked(result)
}

impl Gate {
    /// The lock of a vault that is open: the vault was just set up, or its
    /// lock is off. It comes over the vault later if the lock is switched on.
    pub fn open(vault: Vault, lock: VaultLock) -> Self {
        Self {
            vault,
            lock,
            covered: false,
            first_open: false,
            focused: true,
            visible: true,
            left_at: None,
            mac_asked: false,
            mac_busy: false,
            password: Secret::default(),
            checking: false,
            wrong: false,
            unreadable: false,
            forgot: false,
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

    pub fn vault(&self) -> &Vault {
        &self.vault
    }

    pub fn lock(&self) -> &VaultLock {
        &self.lock
    }

    /// The lock is up.
    pub fn covered(&self) -> bool {
        self.covered
    }

    /// The lock is up before anything of the vault was loaded.
    pub fn first_open(&self) -> bool {
        self.covered && self.first_open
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
    /// for this vault. Once means never again, whatever the answer.
    pub fn start_offer(&mut self, touch_id: bool) -> Vec<Effect<Message>> {
        if !self.offer_due {
            return Vec::new();
        }
        self.offer_due = false;
        // Offered in this session already, even if that was not written.
        let offered = self.lock.offered;
        self.refresh();
        if offered || self.lock.offered || self.lock.locks() {
            return Vec::new();
        }
        self.lock.offered = true;
        self.offer = Some(Offer {
            touch_id,
            step: OfferStep::Choose,
        });
        vec![Effect::Save {
            change: Change::Offered,
            reply: |r| Message::Offer(OfferMessage::Marked(r)),
        }]
    }

    /// The lock as the settings file holds it now: it may have been changed
    /// in Settings, or in another tab.
    fn refresh(&mut self) {
        match store::read(&self.vault) {
            Ok(lock) => self.lock = lock,
            Err(e) => tracing::warn!("Reading the vault's lock: {e}"),
        }
    }

    fn cover(&mut self) {
        self.covered = true;
        self.password = Secret::default();
        self.wrong = false;
        self.unreadable = false;
        self.forgot = false;
        self.mac_asked = false;
    }

    fn uncover(&mut self) -> Vec<Effect<Message>> {
        self.covered = false;
        self.password = Secret::default();
        self.wrong = false;
        self.unreadable = false;
        self.forgot = false;
        self.left_at = None;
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
        if !self.covered || !self.focused || !self.visible {
            return Vec::new();
        }
        match self.lock.kind.way_in() {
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

    /// The window or the Mac changed.
    pub fn on_event(&mut self, event: Event, now: Now) -> Vec<Effect<Message>> {
        match event {
            Event::WindowUnfocused => {
                self.focused = false;
                // A prompt of Talia's own takes the focus: not leaving.
                if !self.mac_busy && !biometrics::prompt_open() && self.left_at.is_none() {
                    self.left_at = Some(now.pair());
                }
                Vec::new()
            }
            Event::WindowFocused => {
                self.focused = true;
                let left_at = self.left_at.take();
                if self.covered {
                    return self.prompt(now);
                }
                self.refresh();
                if self.lock.locks() && should_relock(left_at, now.pair(), self.lock.lock_after) {
                    self.cover();
                    return self.prompt(now);
                }
                Vec::new()
            }
            Event::MacLocked => {
                self.left_at = None;
                self.refresh();
                if self.lock.locks() && !self.covered {
                    self.cover();
                }
                // Asked again once the person is back, not behind the Mac's
                // own lock screen.
                self.mac_asked = false;
                Vec::new()
            }
            Event::MacUnlocked => self.prompt(now),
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
                    self.unreadable = false;
                }
                Vec::new()
            }
            Message::Unlock => {
                if !self.covered
                    || self.lock.kind.way_in() != LockKind::Password
                    || self.checking
                    || self.password.is_empty()
                    || !self.wait_left(now).is_zero()
                {
                    return Vec::new();
                }
                self.checking = true;
                vec![Effect::CheckPassword {
                    password: self.password.clone(),
                    reply: reply_checked,
                }]
            }
            Message::Checked(result) => {
                self.checking = false;
                self.password = Secret::default();
                match result {
                    Ok(Check::Right) => {
                        self.lock.after_right_try();
                        self.steady_wait = None;
                        if self.covered {
                            return self.uncover();
                        }
                        Vec::new()
                    }
                    Ok(Check::Wrong(lock)) => {
                        let wait = delay_after(lock.wrong_tries);
                        self.steady_wait = (!wait.is_zero()).then(|| now.steady + wait);
                        self.lock = lock;
                        self.wrong = true;
                        vec![Effect::Focus(super::password_field())]
                    }
                    Ok(Check::Waiting(lock)) => {
                        self.lock = lock;
                        self.wrong = true;
                        Vec::new()
                    }
                    Err(e) => {
                        tracing::error!("Checking the vault's password: {e}");
                        self.unreadable = true;
                        Vec::new()
                    }
                }
            }
            Message::TouchId => {
                if self.covered && self.lock.kind.way_in() == LockKind::TouchId && !self.mac_busy {
                    self.mac_asked = true;
                    return self.ask_mac();
                }
                Vec::new()
            }
            Message::MacAnswered(passed) => {
                self.mac_busy = false;
                if passed && self.covered && self.lock.kind.way_in() == LockKind::TouchId {
                    return self.uncover();
                }
                Vec::new()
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
        match message {
            OfferMessage::Marked(result) => {
                match result {
                    Ok(_) => self.lock.offered = true,
                    Err(e) => tracing::warn!("Keeping that the lock was offered: {e}"),
                }
                return Vec::new();
            }
            OfferMessage::Saved(result) => {
                self.offer = None;
                match result {
                    Ok(lock) => self.lock = lock,
                    Err(e) => tracing::error!("Saving the vault's lock: {e}"),
                }
                return Vec::new();
            }
            _ => {}
        }
        let Some(offer) = self.offer.as_mut() else {
            return Vec::new();
        };
        match (message, &mut offer.step) {
            (OfferMessage::NotNow, _) => {
                self.offer = None;
                Vec::new()
            }
            (OfferMessage::TouchId, OfferStep::Choose) if offer.touch_id => {
                offer.step = OfferStep::AskingMac;
                vec![Effect::AskMac {
                    reason: reason_turn_on(&self.vault.name),
                    policy: Policy::TouchIdOnly,
                    reply: |passed| Message::Offer(OfferMessage::MacAnswered(passed)),
                }]
            }
            (OfferMessage::MacAnswered(passed), OfferStep::AskingMac) => {
                // Only Touch ID that passed switches it on; a prompt turned
                // down leaves the vault as it was.
                self.offer = None;
                if passed {
                    vec![Effect::Save {
                        change: Change::TouchId,
                        reply: |r| Message::Offer(OfferMessage::Saved(r)),
                    }]
                } else {
                    Vec::new()
                }
            }
            (OfferMessage::Password, OfferStep::Choose) => {
                offer.step = OfferStep::NewPassword(NewPassword::default());
                vec![Effect::Focus(super::new_password_field())]
            }
            (OfferMessage::Form(message), OfferStep::NewPassword(form)) => {
                match form.update(message) {
                    FormStep::Stay => Vec::new(),
                    FormStep::Cancel => {
                        self.offer = None;
                        Vec::new()
                    }
                    FormStep::Save(password) => vec![Effect::Save {
                        change: Change::Password(password),
                        reply: |r| Message::Offer(OfferMessage::Saved(r)),
                    }],
                }
            }
            _ => Vec::new(),
        }
    }

    /// The lock screen, as it is now.
    pub fn view(&self, now: Now) -> Element<'_, Message> {
        let wait = self.wait_left(now);
        let problem = if !wait.is_zero() {
            Some(screen::Problem::Wait(wait))
        } else if self.unreadable {
            Some(screen::Problem::CouldNotCheck)
        } else if self.wrong {
            Some(screen::Problem::Wrong)
        } else {
            None
        };
        let way = match self.lock.kind.way_in() {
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
mod tests {
    use super::*;
    use crate::talia_lock::{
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

    /// An open vault whose lock is `lock`, on disk as well.
    fn open_gate(tag: &str, lock: VaultLock) -> Gate {
        let vault = temp_vault(tag, Some(lock.clone()));
        Gate::open(vault, lock)
    }

    fn cleanup(gate: &Gate) {
        let _ = std::fs::remove_dir_all(gate.vault().datadir.path());
    }

    #[test]
    fn a_locked_vault_opens_behind_the_lock_and_touch_id_asks_at_once() {
        let vault = temp_vault("first-touch", Some(touch_id_lock(LockAfter::OneMinute)));
        let now = Now::current();
        let (mut gate, effects) = Gate::opening(vault, touch_id_lock(LockAfter::OneMinute), now);
        assert!(gate.first_open());
        assert!(asks_mac(&effects));
        // A refused prompt: still locked, and the button asks again.
        assert!(gate.update(Message::MacAnswered(false), now).is_empty());
        assert!(gate.first_open());
        assert!(asks_mac(&gate.update(Message::TouchId, now)));
        let opened = gate.update(Message::MacAnswered(true), now);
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
        // A second press while it is checked asks nothing more.
        assert!(gate.update(Message::Unlock, now).is_empty());
        let mut counted = password_lock(LockAfter::OneMinute);
        counted.after_wrong_try(now.wall_ms);
        gate.update(Message::Checked(Ok(Check::Wrong(counted))), now);
        assert!(gate.first_open());
        gate.update(
            Message::PasswordEdited(Secret::new("correct horse".into())),
            now,
        );
        gate.update(Message::Unlock, now);
        let opened = gate.update(Message::Checked(Ok(Check::Right)), now);
        assert!(matches!(opened.as_slice(), [Effect::Opened]));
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
        gate.update(Message::Checked(Ok(Check::Wrong(counted))), now);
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
        gate.update(Message::MacAnswered(true), left.plus_secs(63));
        assert!(!gate.covered());
        assert!(gate
            .on_event(Event::WindowFocused, left.plus_secs(500))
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
        assert!(asks_mac(
            &gate.on_event(Event::MacUnlocked, now.plus_secs(5))
        ));
        // Only once by itself.
        assert!(gate
            .on_event(Event::WindowFocused, now.plus_secs(6))
            .is_empty());
        gate.update(Message::MacAnswered(false), now.plus_secs(7));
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
    fn a_vault_without_a_lock_never_locks_again() {
        let mut gate = open_gate("never", VaultLock::default());
        let now = Now::current();
        gate.on_event(Event::MacLocked, now);
        gate.on_event(Event::WindowUnfocused, now);
        gate.on_event(Event::WindowFocused, now.plus_secs(3600));
        assert!(!gate.covered());
        cleanup(&gate);
    }

    #[test]
    fn a_lock_switched_on_in_settings_applies_from_then_on() {
        let mut gate = open_gate("switched", VaultLock::default());
        let now = Now::current();
        // Settings (another part of Talia) writes the lock to the file.
        let path = gate
            .vault()
            .network_dir()
            .path()
            .join(crate::app::settings::SETTINGS_FILE_NAME);
        let mut settings: crate::app::settings::LianaSettings =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        settings.wallets[0].lock = Some(password_lock(LockAfter::AtOnce));
        std::fs::write(&path, serde_json::to_vec(&settings).unwrap()).unwrap();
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
        let mut gate = open_gate("offer", VaultLock::default());
        // Not due: a vault opened from the list is never offered it.
        assert!(gate.start_offer(true).is_empty());
        assert!(gate.offer().is_none());
        gate.expect_offer();
        let effects = gate.start_offer(true);
        assert!(matches!(
            effects.as_slice(),
            [Effect::Save {
                change: Change::Offered,
                ..
            }]
        ));
        assert!(gate.offer().is_some());
        // Not now: closed, and never again for this vault.
        gate.update(Message::Offer(OfferMessage::NotNow), Now::current());
        assert!(gate.offer().is_none());
        gate.expect_offer();
        assert!(gate.start_offer(true).is_empty());
        // Nor in a later session, where the file says it was offered.
        let marked = VaultLock {
            offered: true,
            ..VaultLock::default()
        };
        let mut later = open_gate("offer-later", marked);
        later.expect_offer();
        assert!(later.start_offer(true).is_empty());
        cleanup(&gate);
        cleanup(&later);
    }

    #[test]
    fn the_offer_switches_touch_id_on_only_when_it_passed() {
        let mut gate = open_gate("offer-touch", VaultLock::default());
        let now = Now::current();
        gate.expect_offer();
        gate.start_offer(true);
        let effects = gate.update(Message::Offer(OfferMessage::TouchId), now);
        assert!(matches!(
            effects.as_slice(),
            [Effect::AskMac {
                policy: Policy::TouchIdOnly,
                ..
            }]
        ));
        assert!(gate
            .update(Message::Offer(OfferMessage::MacAnswered(false)), now)
            .is_empty());
        assert!(gate.offer().is_none());
        cleanup(&gate);

        let mut gate = open_gate("offer-touch-2", VaultLock::default());
        gate.expect_offer();
        gate.start_offer(true);
        gate.update(Message::Offer(OfferMessage::TouchId), now);
        let saved = gate.update(Message::Offer(OfferMessage::MacAnswered(true)), now);
        assert!(matches!(
            saved.as_slice(),
            [Effect::Save {
                change: Change::TouchId,
                ..
            }]
        ));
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
        cleanup(&gate);
    }
}
