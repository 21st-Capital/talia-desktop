//! Talia: Settings > Lock, the vault's lock (decided 2026-12-01).
//!
//! "Lock": Off, Touch ID or Password. "Lock again after": At once, 1, 5 or
//! 15 minutes. As on the iPhone, weakening a lock asks the current one
//! first: turning it off, changing it, a new password, or a longer time
//! before it locks again. Tightening never asks. Turning Touch ID on proves
//! the sensor itself; a password is typed twice. What to ask is decided on
//! the lock as the settings file holds it at that moment: another tab may
//! have changed it, and one that cannot be read is not changed.
use std::{sync::Arc, time::Instant};

use iced::{Length, Task};
use liana_ui::{
    component::{
        button, card, dialog,
        panels::setting::{header, page, setting_row},
        segmented,
        text::new,
        tooltip::help_text,
        tooltip_custom,
    },
    icon,
    spacing::VSpacing,
    theme,
    widget::{modal::Modal, Column, Container, Element},
};

use super::{
    biometrics::{self, Biometrics, MacAnswer, Policy},
    gate::{FormMessage, FormStep, NewPassword},
    next_tag, reason_change, reason_turn_on,
    record::{delay_after, LockAfter, LockKind},
    screen::{self, secret_field, Problem},
    store::{self, Change, Check, LockError, PasswordAnswer, Vault},
    vault_name, Effect, Now, Secret, VaultLock,
};
use crate::{
    app::{
        cache::Cache,
        menu::Menu,
        message::Message as AppMessage,
        state::State,
        view::{self, dashboard, SettingsMessage},
        wallet::Wallet,
    },
    daemon::Daemon,
    t,
};

#[derive(Debug, Clone)]
pub enum Message {
    Pick(LockKind),
    PickAfter(LockAfter),
    ChangePassword,
    CurrentEdited(Secret),
    CurrentSubmit,
    Cancel,
    Checked(u64, Result<PasswordAnswer, LockError>),
    MacAnswered(u64, MacAnswer),
    Form(FormMessage),
    Saved(u64, Result<VaultLock, LockError>),
}

/// What the person asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Goal {
    Kind(LockKind),
    ChangePassword,
    After(LockAfter),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MacFor {
    /// The current lock, before a change.
    Current,
    /// Touch ID itself, before it is switched on.
    Prove,
}

#[derive(Debug, Default)]
struct Current {
    password: Secret,
    checking: bool,
    wrong: bool,
    unreadable: bool,
    steady_wait: Option<Instant>,
}

#[derive(Debug)]
enum Step {
    Idle,
    Current(Current),
    Mac(MacFor),
    NewPassword(NewPassword),
    Saving,
}

/// Why the last change did not happen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SettingsProblem {
    NotSaved,
    /// The lock could not be read, or is a kind this version does not know.
    CannotChange,
    NoTouchId,
}

pub struct LockSettings {
    vault: Vault,
    lock: VaultLock,
    /// This Mac can use Touch ID.
    touch_id: bool,
    goal: Option<Goal>,
    step: Step,
    /// The number of the step under way: an answer to an earlier one is
    /// dropped.
    tag: u64,
    problem: Option<SettingsProblem>,
}

fn current_field() -> liana_ui::widget::text_input::Id {
    liana_ui::widget::text_input::Id::new("talia-lock-current")
}

impl LockSettings {
    pub fn new(vault: Vault, lock: VaultLock, touch_id: bool) -> Self {
        Self {
            vault,
            lock,
            touch_id,
            goal: None,
            step: Step::Idle,
            tag: next_tag(),
            problem: None,
        }
    }

    /// Settings > Lock for the open vault, as the settings file holds it.
    pub fn for_wallet(cache: &Cache, wallet: &Wallet, biometrics: &dyn Biometrics) -> Self {
        let vault = Vault::new(
            cache.datadir_path.clone(),
            cache.network,
            wallet.id(),
            vault_name(wallet.alias.as_deref(), cache.network),
        );
        let mut settings = Self::new(vault, VaultLock::default(), biometrics.available());
        settings.fresh();
        settings
    }

    pub fn lock(&self) -> &VaultLock {
        &self.lock
    }

    /// Reads the lock again; `false` when it cannot be changed now.
    fn fresh(&mut self) -> bool {
        match store::read(&self.vault) {
            Ok(lock) if lock.kind != LockKind::Unknown => {
                self.lock = lock;
                true
            }
            Ok(lock) => {
                self.lock = lock;
                self.problem = Some(SettingsProblem::CannotChange);
                false
            }
            Err(e) => {
                tracing::warn!("Reading the vault's lock: {e}");
                self.problem = Some(SettingsProblem::CannotChange);
                false
            }
        }
    }

    fn idle(&mut self) {
        self.step = Step::Idle;
        self.goal = None;
        self.tag = next_tag();
    }

    fn save(&mut self, change: Change) -> Vec<Effect<Message>> {
        if !matches!(self.step, Step::NewPassword(_)) {
            self.step = Step::Saving;
        }
        vec![Effect::Save {
            change,
            tag: self.tag,
            reply: Message::Saved,
        }]
    }

    /// Asks the current lock before `goal`; a vault without one goes on.
    fn ask_current(&mut self, goal: Goal) -> Vec<Effect<Message>> {
        self.goal = Some(goal);
        self.tag = next_tag();
        match self.lock.kind {
            LockKind::Off => self.proceed(),
            LockKind::TouchId => {
                self.step = Step::Mac(MacFor::Current);
                vec![Effect::AskMac {
                    reason: reason_change(&self.vault.name),
                    policy: Policy::TouchIdOrMacPassword,
                    tag: self.tag,
                    reply: Message::MacAnswered,
                }]
            }
            LockKind::Password => {
                self.step = Step::Current(Current::default());
                vec![Effect::Focus(current_field())]
            }
            LockKind::Unknown => {
                self.problem = Some(SettingsProblem::CannotChange);
                self.idle();
                Vec::new()
            }
        }
    }

    /// The current lock answered, or there was none: do what was asked.
    fn proceed(&mut self) -> Vec<Effect<Message>> {
        match self.goal {
            Some(Goal::Kind(LockKind::Off)) => self.save(Change::Off),
            Some(Goal::Kind(LockKind::TouchId)) => {
                self.step = Step::Mac(MacFor::Prove);
                vec![Effect::AskMac {
                    reason: reason_turn_on(&self.vault.name),
                    policy: Policy::TouchIdOnly,
                    tag: self.tag,
                    reply: Message::MacAnswered,
                }]
            }
            Some(Goal::Kind(LockKind::Password)) | Some(Goal::ChangePassword) => {
                self.step = Step::NewPassword(NewPassword::default());
                vec![Effect::Focus(super::new_password_field())]
            }
            Some(Goal::After(after)) => self.save(Change::LockAfter(after)),
            Some(Goal::Kind(LockKind::Unknown)) | None => {
                self.idle();
                Vec::new()
            }
        }
    }

    fn wait_left(&self, current: &Current, now: Now) -> std::time::Duration {
        let steady = current
            .steady_wait
            .map(|until| until.saturating_duration_since(now.steady))
            .unwrap_or_default();
        self.lock.wait_left(now.wall_ms).max(steady)
    }

    pub fn update(&mut self, message: Message, now: Now) -> Vec<Effect<Message>> {
        let idle = matches!(self.step, Step::Idle);
        match message {
            Message::Pick(kind) => {
                if !idle || kind == LockKind::Unknown {
                    return Vec::new();
                }
                self.problem = None;
                if !self.fresh() || kind == self.lock.kind {
                    return Vec::new();
                }
                if kind == LockKind::TouchId && !self.touch_id {
                    return Vec::new();
                }
                self.ask_current(Goal::Kind(kind))
            }
            Message::PickAfter(after) => {
                if !idle {
                    return Vec::new();
                }
                self.problem = None;
                if !self.fresh() || after == self.lock.lock_after {
                    return Vec::new();
                }
                if self.lock.locks() && after > self.lock.lock_after {
                    self.ask_current(Goal::After(after))
                } else {
                    self.goal = Some(Goal::After(after));
                    self.tag = next_tag();
                    self.save(Change::LockAfter(after))
                }
            }
            Message::ChangePassword => {
                if !idle {
                    return Vec::new();
                }
                self.problem = None;
                if !self.fresh() || self.lock.kind != LockKind::Password {
                    return Vec::new();
                }
                self.ask_current(Goal::ChangePassword)
            }
            Message::CurrentEdited(password) => {
                let wait = match &self.step {
                    Step::Current(current) => self.wait_left(current, now),
                    _ => return Vec::new(),
                };
                if let Step::Current(current) = &mut self.step {
                    if !current.checking && wait.is_zero() {
                        current.password = password;
                        current.wrong = false;
                        current.unreadable = false;
                    }
                }
                Vec::new()
            }
            Message::CurrentSubmit => {
                let wait = match &self.step {
                    Step::Current(current) => self.wait_left(current, now),
                    _ => return Vec::new(),
                };
                let tag = self.tag;
                if let Step::Current(current) = &mut self.step {
                    if !current.checking && !current.password.is_empty() && wait.is_zero() {
                        current.checking = true;
                        return vec![Effect::CheckPassword {
                            password: current.password.clone(),
                            tag,
                            reply: Message::Checked,
                        }];
                    }
                }
                Vec::new()
            }
            Message::Checked(tag, result) => {
                if tag != self.tag {
                    return Vec::new();
                }
                let Step::Current(current) = &mut self.step else {
                    return Vec::new();
                };
                if !current.checking {
                    return Vec::new();
                }
                current.checking = false;
                current.password = Secret::default();
                let check = match result {
                    Ok(answer) if answer.wallet_id == self.vault.wallet_id => answer.check,
                    Ok(_) => return Vec::new(),
                    Err(e) => {
                        tracing::error!("Checking the vault's password: {e}");
                        current.unreadable = true;
                        return Vec::new();
                    }
                };
                match check {
                    Check::Right => {
                        self.lock.after_right_try();
                        self.proceed()
                    }
                    Check::Wrong(lock) => {
                        let wait = delay_after(lock.wrong_tries);
                        current.steady_wait = (!wait.is_zero()).then(|| now.steady + wait);
                        current.wrong = true;
                        self.lock = lock;
                        vec![Effect::Focus(current_field())]
                    }
                    Check::Waiting(lock) => {
                        current.wrong = true;
                        self.lock = lock;
                        Vec::new()
                    }
                    // Changed elsewhere meanwhile: start again from it.
                    Check::NotAPassword(lock) => {
                        self.lock = lock;
                        self.problem = Some(SettingsProblem::CannotChange);
                        self.idle();
                        Vec::new()
                    }
                }
            }
            Message::MacAnswered(tag, answer) => {
                if tag != self.tag {
                    return Vec::new();
                }
                match (&self.step, answer) {
                    (Step::Mac(MacFor::Current), MacAnswer::Passed) => self.proceed(),
                    (Step::Mac(MacFor::Prove), MacAnswer::Passed) => self.save(Change::TouchId),
                    (Step::Mac(_), MacAnswer::Unavailable) => {
                        self.problem = Some(SettingsProblem::NoTouchId);
                        self.idle();
                        Vec::new()
                    }
                    (Step::Mac(_), MacAnswer::Refused) => {
                        self.idle();
                        Vec::new()
                    }
                    _ => Vec::new(),
                }
            }
            Message::Form(message) => {
                let Step::NewPassword(form) = &mut self.step else {
                    return Vec::new();
                };
                match form.update(message) {
                    FormStep::Stay => Vec::new(),
                    FormStep::Cancel => {
                        self.idle();
                        Vec::new()
                    }
                    FormStep::Save(password) => self.save(Change::Password(password)),
                }
            }
            Message::Cancel => {
                if matches!(self.step, Step::Current(_)) {
                    self.idle();
                }
                Vec::new()
            }
            Message::Saved(tag, result) => {
                if tag != self.tag {
                    return Vec::new();
                }
                match result {
                    Ok(lock) => self.lock = lock,
                    Err(e) => {
                        tracing::error!("Saving the vault's lock: {e}");
                        self.problem = Some(SettingsProblem::NotSaved);
                    }
                }
                self.idle();
                Vec::new()
            }
        }
    }

    fn kind_choice(&self) -> Element<'_, Message> {
        let mut options = vec![(LockKind::Off, t!("lock-off"))];
        if self.touch_id || self.lock.kind == LockKind::TouchId {
            options.push((LockKind::TouchId, t!("lock-touch-id")));
        }
        options.push((LockKind::Password, t!("lock-password")));
        segmented::segmented(&options, &self.lock.kind, |kind| Message::Pick(*kind))
    }

    fn after_choice(&self) -> Element<'_, Message> {
        let options: Vec<(LockAfter, String)> = LockAfter::ALL
            .iter()
            .map(|after| {
                let label = match after {
                    LockAfter::AtOnce => t!("lock-after-at-once"),
                    other => t!("lock-after-minutes", minutes = other.seconds() / 60),
                };
                (*after, label)
            })
            .collect();
        segmented::segmented(&options, &self.lock.lock_after, |after| {
            Message::PickAfter(*after)
        })
    }

    /// The page's cards.
    pub fn cards(&self) -> Vec<Element<'_, Message>> {
        // Talia: what the lock does, said where it is chosen, and no more:
        // it keeps people out of Talia; it encrypts nothing (decided
        // 2026-12-01).
        let info = tooltip_custom(
            help_text(t!("lock-setting-tooltip")),
            icon::tooltip_icon().style(theme::text::secondary),
            iced::widget::tooltip::Position::Bottom,
        );
        let change_password = (self.lock.kind == LockKind::Password).then(|| {
            button::btn_text_link(t!("lock-change-password"), Some(Message::ChangePassword))
        });
        let problem = self.problem.map(|problem| {
            new::caption(match problem {
                SettingsProblem::NotSaved => t!("lock-not-saved"),
                SettingsProblem::CannotChange => t!("lock-cannot-change"),
                SettingsProblem::NoTouchId => t!("lock-no-touch-id"),
            })
            .style(theme::text::error)
        });
        let lock = card::simple(
            Column::new()
                .push(setting_row(
                    t!("lock-setting"),
                    Some(info.into()),
                    self.kind_choice(),
                ))
                .push(change_password)
                .push(problem)
                .spacing(VSpacing::S),
        )
        .width(Length::Fill);
        let after = self.lock.locks().then(|| {
            card::simple(setting_row(
                t!("lock-again-after"),
                None,
                self.after_choice(),
            ))
            .width(Length::Fill)
            .into()
        });
        let mut cards = vec![lock.into()];
        cards.extend(after);
        cards
    }

    /// The dialog of the step under way, if it has one.
    pub fn dialog(&self, now: Now) -> Option<Element<'_, Message>> {
        match &self.step {
            Step::Current(current) => {
                let wait = self.wait_left(current, now);
                let open = wait.is_zero() && !current.checking;
                let problem = if !wait.is_zero() {
                    Some(Problem::Wait(wait))
                } else if current.unreadable {
                    Some(Problem::CouldNotCheck)
                } else if current.wrong {
                    Some(Problem::Wrong)
                } else {
                    None
                };
                let field = secret_field(
                    t!("lock-password"),
                    current.password.as_str(),
                    open.then_some(|s: String| Message::CurrentEdited(Secret::new(s))),
                    open.then_some(Message::CurrentSubmit),
                    problem == Some(Problem::Wrong),
                )
                .id(current_field());
                let line = problem
                    .map(|p| new::caption(screen::problem_text(p)).style(theme::text::error));
                let body = Column::new().push(field).push(line).spacing(VSpacing::S);
                Some(dialog::dialog_with_body(
                    t!("lock-current-password"),
                    Some(body.into()),
                    vec![
                        dialog::primary(
                            t!("lock-continue"),
                            (open && !current.password.is_empty())
                                .then_some(Message::CurrentSubmit),
                        ),
                        dialog::neutral(t!("btn-cancel"), Some(Message::Cancel)),
                    ],
                ))
            }
            Step::NewPassword(form) => Some(screen::new_password_dialog(form, Message::Form)),
            _ => None,
        }
    }
}

/// The vault's Settings > Lock, as a panel of the vault's Settings.
pub struct LockSettingsState {
    settings: LockSettings,
    biometrics: Arc<dyn Biometrics>,
}

impl LockSettingsState {
    pub fn new(cache: &Cache, wallet: &Wallet) -> Self {
        let biometrics = biometrics::system();
        Self {
            settings: LockSettings::for_wallet(cache, wallet, biometrics.as_ref()),
            biometrics,
        }
    }
}

fn wrap(message: Message) -> AppMessage {
    AppMessage::View(view::Message::Settings(SettingsMessage::Lock(message)))
}

impl State for LockSettingsState {
    fn view<'a>(&'a self, cache: &'a Cache) -> Element<'a, view::Message> {
        let header = header(
            Some(view::Message::Menu(Menu::Settings)),
            Some(t!("settings-section-lock")),
            Some(SettingsMessage::LockSection.into()),
        );
        let cards = self
            .settings
            .cards()
            .into_iter()
            .map(|card| card.map(|m| view::Message::Settings(SettingsMessage::Lock(m))))
            .collect();
        let content = dashboard(&Menu::Settings, cache, None, page(header, cards));
        match self.settings.dialog(Now::current()) {
            Some(dialog) => Modal::new(
                Container::new(content).height(Length::Fill),
                dialog.map(|m| view::Message::Settings(SettingsMessage::Lock(m))),
            )
            .into(),
            None => content,
        }
    }

    fn update(
        &mut self,
        _daemon: Arc<dyn Daemon + Sync + Send>,
        _cache: &Cache,
        message: AppMessage,
    ) -> Task<AppMessage> {
        let AppMessage::View(view::Message::Settings(SettingsMessage::Lock(message))) = message
        else {
            return Task::none();
        };
        let effects = self.settings.update(message, Now::current());
        super::run_all(&self.settings.vault, &self.biometrics, effects).map(wrap)
    }
}

impl From<LockSettingsState> for Box<dyn State> {
    fn from(s: LockSettingsState) -> Box<dyn State> {
        Box::new(s)
    }
}

/// The Settings list's row for the lock.
pub fn section_row<'a>() -> Element<'a, view::Message> {
    liana_ui::component::list::entry_section(
        liana_ui::component::badge::Tile::Lock,
        t!("settings-section-lock"),
        None::<String>,
        liana_ui::component::button::EntryWidth::Fill,
        Some(view::Message::Settings(SettingsMessage::LockSection)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::talia_lock::{
        gate::tests::tag_of,
        store::tests::{quick_password, temp_vault},
    };

    /// Settings > Lock on a vault kept on disk with `lock`.
    fn settings(lock: VaultLock, touch_id: bool) -> LockSettings {
        let vault = temp_vault("settings", Some(lock.clone()));
        LockSettings::new(vault, lock, touch_id)
    }

    fn cleanup(s: &LockSettings) {
        let _ = std::fs::remove_dir_all(s.vault.datadir.path());
    }

    fn saves(effects: &[Effect<Message>]) -> Option<&Change> {
        effects.iter().find_map(|e| match e {
            Effect::Save { change, .. } => Some(change),
            _ => None,
        })
    }

    fn asks_mac(effects: &[Effect<Message>], wanted: Policy) -> bool {
        effects
            .iter()
            .any(|e| matches!(e, Effect::AskMac { policy, .. } if *policy == wanted))
    }

    fn answer(s: &LockSettings, check: Check) -> Result<PasswordAnswer, LockError> {
        Ok(PasswordAnswer {
            wallet_id: s.vault.wallet_id.clone(),
            check,
        })
    }

    fn write_lock(s: &LockSettings, lock: Option<VaultLock>) {
        let path = s
            .vault
            .network_dir()
            .path()
            .join(crate::app::settings::SETTINGS_FILE_NAME);
        let mut file: crate::app::settings::LianaSettings =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        file.wallets[0].lock = lock;
        std::fs::write(&path, serde_json::to_vec(&file).unwrap()).unwrap();
    }

    #[test]
    fn turning_a_password_off_asks_it_first() {
        let now = Now::current();
        let mut s = settings(quick_password("correct horse"), true);
        let effects = s.update(Message::Pick(LockKind::Off), now);
        assert!(saves(&effects).is_none());
        assert!(s.dialog(now).is_some());
        s.update(Message::CurrentEdited(Secret::new("guess".into())), now);
        let check = s.update(Message::CurrentSubmit, now);
        assert!(matches!(check.as_slice(), [Effect::CheckPassword { .. }]));
        let mut counted = quick_password("correct horse");
        counted.after_wrong_try(now.wall_ms);
        let wrong = answer(&s, Check::Wrong(counted));
        let wrong = s.update(Message::Checked(tag_of(&check), wrong), now);
        assert!(saves(&wrong).is_none());
        // Right this time: only now is it switched off.
        s.update(
            Message::CurrentEdited(Secret::new("correct horse".into())),
            now,
        );
        let check = s.update(Message::CurrentSubmit, now);
        let right = answer(&s, Check::Right);
        let right = s.update(Message::Checked(tag_of(&check), right), now);
        assert_eq!(saves(&right), Some(&Change::Off));
        cleanup(&s);
    }

    #[test]
    fn changing_touch_id_asks_touch_id_or_the_mac_password_first() {
        let now = Now::current();
        let touch = VaultLock {
            kind: LockKind::TouchId,
            ..VaultLock::default()
        };
        let mut s = settings(touch.clone(), true);
        let effects = s.update(Message::Pick(LockKind::Off), now);
        assert!(asks_mac(&effects, Policy::TouchIdOrMacPassword));
        assert!(saves(&effects).is_none());
        // Turned down: nothing changes.
        assert!(s
            .update(
                Message::MacAnswered(tag_of(&effects), MacAnswer::Refused),
                now
            )
            .is_empty());
        assert_eq!(s.lock().kind, LockKind::TouchId);
        // Passed: switched off. An answer to the earlier, turned-down
        // request changes nothing.
        let effects = s.update(Message::Pick(LockKind::Off), now);
        let late = s.update(
            Message::MacAnswered(tag_of(&effects) - 1, MacAnswer::Passed),
            now,
        );
        assert!(saves(&late).is_none());
        assert_eq!(
            saves(&s.update(
                Message::MacAnswered(tag_of(&effects), MacAnswer::Passed),
                now
            )),
            Some(&Change::Off)
        );
        cleanup(&s);

        // To a password: Touch ID first, then the new password twice.
        let mut s = settings(touch, true);
        let effects = s.update(Message::Pick(LockKind::Password), now);
        s.update(
            Message::MacAnswered(tag_of(&effects), MacAnswer::Passed),
            now,
        );
        assert!(s.dialog(now).is_some());
        s.update(
            Message::Form(FormMessage::First(Secret::new("correct horse".into()))),
            now,
        );
        s.update(
            Message::Form(FormMessage::Second(Secret::new("correct horse".into()))),
            now,
        );
        assert!(matches!(
            saves(&s.update(Message::Form(FormMessage::Save), now)),
            Some(Change::Password(_))
        ));
        cleanup(&s);
    }

    #[test]
    fn switching_on_asks_nothing_but_proves_touch_id() {
        let now = Now::current();
        let mut s = settings(VaultLock::default(), true);
        let effects = s.update(Message::Pick(LockKind::TouchId), now);
        assert!(asks_mac(&effects, Policy::TouchIdOnly));
        assert_eq!(
            saves(&s.update(
                Message::MacAnswered(tag_of(&effects), MacAnswer::Passed),
                now
            )),
            Some(&Change::TouchId)
        );
        cleanup(&s);
        // A password: straight to the new password.
        let mut s = settings(VaultLock::default(), true);
        s.update(Message::Pick(LockKind::Password), now);
        assert!(matches!(s.step, Step::NewPassword(_)));
        cleanup(&s);
        // No Touch ID on this Mac: not offered.
        let mut s = settings(VaultLock::default(), false);
        assert!(s.update(Message::Pick(LockKind::TouchId), now).is_empty());
        cleanup(&s);
    }

    #[test]
    fn a_new_password_asks_the_current_one() {
        let now = Now::current();
        let mut s = settings(quick_password("correct horse"), true);
        s.update(Message::ChangePassword, now);
        assert!(matches!(s.step, Step::Current(_)));
        s.update(Message::Cancel, now);
        assert!(matches!(s.step, Step::Idle));
        cleanup(&s);
    }

    #[test]
    fn a_longer_time_asks_first_a_shorter_one_does_not() {
        let now = Now::current();
        let mut s = settings(quick_password("correct horse"), true);
        // One minute to fifteen: weaker, asked.
        let effects = s.update(Message::PickAfter(LockAfter::FifteenMinutes), now);
        assert!(saves(&effects).is_none());
        assert!(matches!(s.step, Step::Current(_)));
        s.update(Message::Cancel, now);
        // One minute to at once: stronger, saved at once.
        assert_eq!(
            saves(&s.update(Message::PickAfter(LockAfter::AtOnce), now)),
            Some(&Change::LockAfter(LockAfter::AtOnce))
        );
        cleanup(&s);
        // Without a lock nothing is asked.
        let mut s = settings(VaultLock::default(), true);
        assert_eq!(
            saves(&s.update(Message::PickAfter(LockAfter::FifteenMinutes), now)),
            Some(&Change::LockAfter(LockAfter::FifteenMinutes))
        );
        cleanup(&s);
    }

    #[test]
    fn what_to_ask_is_decided_on_the_lock_as_it_is_now() {
        let now = Now::current();
        // The page was opened when the vault had no lock; another tab has
        // set a password since. Touch ID now asks that password first.
        let mut s = settings(VaultLock::default(), true);
        write_lock(&s, Some(quick_password("correct horse")));
        let effects = s.update(Message::Pick(LockKind::TouchId), now);
        assert!(!asks_mac(&effects, Policy::TouchIdOnly));
        assert!(matches!(s.step, Step::Current(_)));
        s.update(Message::Cancel, now);
        // A lock that cannot be read is not changed.
        let path = s
            .vault
            .network_dir()
            .path()
            .join(crate::app::settings::SETTINGS_FILE_NAME);
        std::fs::write(&path, b"{ not json").unwrap();
        assert!(s.update(Message::Pick(LockKind::Off), now).is_empty());
        assert_eq!(s.problem, Some(SettingsProblem::CannotChange));
        cleanup(&s);
    }
}
