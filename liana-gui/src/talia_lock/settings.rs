//! Talia: Settings > Lock, the vault's lock (decided 2026-12-01).
//!
//! "Lock": Off, Touch ID or Password. "Lock again after": At once, 1, 5 or
//! 15 minutes. As on the iPhone, weakening a lock asks the current one
//! first: turning it off, changing it, a new password, or a longer time
//! before it locks again. Tightening never asks. Turning Touch ID on proves
//! the sensor itself; a password is typed twice.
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
    biometrics::{self, Biometrics, Policy},
    gate::{FormMessage, FormStep, NewPassword},
    reason_change, reason_turn_on,
    record::{delay_after, LockAfter, LockKind},
    screen::{self, secret_field, Problem},
    store::{Change, Check, LockError, Vault},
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
    Checked(Result<Check, LockError>),
    MacAnswered(bool),
    Form(FormMessage),
    Saved(Result<VaultLock, LockError>),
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

pub struct LockSettings {
    vault: Vault,
    lock: VaultLock,
    /// This Mac can use Touch ID.
    touch_id: bool,
    goal: Option<Goal>,
    step: Step,
    not_saved: bool,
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
            not_saved: false,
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
        let lock = super::store::read(&vault).unwrap_or_else(|e| {
            tracing::warn!("Reading the vault's lock: {e}");
            VaultLock::default()
        });
        Self::new(vault, lock, biometrics.available())
    }

    pub fn lock(&self) -> &VaultLock {
        &self.lock
    }

    fn idle(&mut self) {
        self.step = Step::Idle;
        self.goal = None;
    }

    fn save(&mut self, change: Change) -> Vec<Effect<Message>> {
        if !matches!(self.step, Step::NewPassword(_)) {
            self.step = Step::Saving;
        }
        vec![Effect::Save {
            change,
            reply: Message::Saved,
        }]
    }

    /// Asks the current lock before `goal`; a vault without one goes on.
    fn ask_current(&mut self, goal: Goal) -> Vec<Effect<Message>> {
        self.goal = Some(goal);
        match self.lock.kind {
            LockKind::Off => self.proceed(),
            LockKind::TouchId => {
                self.step = Step::Mac(MacFor::Current);
                vec![Effect::AskMac {
                    reason: reason_change(&self.vault.name),
                    policy: Policy::TouchIdOrMacPassword,
                    reply: Message::MacAnswered,
                }]
            }
            LockKind::Password | LockKind::Unknown => {
                self.step = Step::Current(Current::default());
                vec![Effect::Focus(current_field())]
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
                if !idle || kind == self.lock.kind || kind == LockKind::Unknown {
                    return Vec::new();
                }
                if kind == LockKind::TouchId && !self.touch_id {
                    return Vec::new();
                }
                self.not_saved = false;
                self.ask_current(Goal::Kind(kind))
            }
            Message::PickAfter(after) => {
                if !idle || after == self.lock.lock_after {
                    return Vec::new();
                }
                self.not_saved = false;
                if self.lock.locks() && after > self.lock.lock_after {
                    self.ask_current(Goal::After(after))
                } else {
                    self.goal = Some(Goal::After(after));
                    self.save(Change::LockAfter(after))
                }
            }
            Message::ChangePassword => {
                if !idle || self.lock.kind != LockKind::Password {
                    return Vec::new();
                }
                self.not_saved = false;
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
                if let Step::Current(current) = &mut self.step {
                    if !current.checking && !current.password.is_empty() && wait.is_zero() {
                        current.checking = true;
                        return vec![Effect::CheckPassword {
                            password: current.password.clone(),
                            reply: Message::Checked,
                        }];
                    }
                }
                Vec::new()
            }
            Message::Checked(result) => {
                let Step::Current(current) = &mut self.step else {
                    return Vec::new();
                };
                current.checking = false;
                current.password = Secret::default();
                match result {
                    Ok(Check::Right) => {
                        self.lock.after_right_try();
                        self.proceed()
                    }
                    Ok(Check::Wrong(lock)) => {
                        let wait = delay_after(lock.wrong_tries);
                        current.steady_wait = (!wait.is_zero()).then(|| now.steady + wait);
                        current.wrong = true;
                        self.lock = lock;
                        vec![Effect::Focus(current_field())]
                    }
                    Ok(Check::Waiting(lock)) => {
                        current.wrong = true;
                        self.lock = lock;
                        Vec::new()
                    }
                    Err(e) => {
                        tracing::error!("Checking the vault's password: {e}");
                        current.unreadable = true;
                        Vec::new()
                    }
                }
            }
            Message::MacAnswered(passed) => match (&self.step, passed) {
                (Step::Mac(MacFor::Current), true) => self.proceed(),
                (Step::Mac(MacFor::Prove), true) => self.save(Change::TouchId),
                (Step::Mac(_), false) => {
                    self.idle();
                    Vec::new()
                }
                _ => Vec::new(),
            },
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
            Message::Saved(result) => {
                match result {
                    Ok(lock) => self.lock = lock,
                    Err(e) => {
                        tracing::error!("Saving the vault's lock: {e}");
                        self.not_saved = true;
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
        let active = self.lock.kind.way_in();
        segmented::segmented(&options, &active, |kind| Message::Pick(*kind))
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
        let not_saved = self
            .not_saved
            .then(|| new::caption(t!("lock-not-saved")).style(theme::text::error));
        let lock = card::simple(
            Column::new()
                .push(setting_row(
                    t!("lock-setting"),
                    Some(info.into()),
                    self.kind_choice(),
                ))
                .push(change_password)
                .push(not_saved)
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
    use crate::talia_lock::store::tests::quick_password;
    use crate::{app::settings::WalletId, dir::LianaDirectory};
    use liana::miniscript::bitcoin::Network;

    /// Nothing is written: the work is only asked for.
    fn settings(lock: VaultLock, touch_id: bool) -> LockSettings {
        let vault = Vault::new(
            LianaDirectory::new(std::env::temp_dir().join("talia-lock-settings-unused")),
            Network::Testnet4,
            WalletId::new("abcdefgh".into(), Some(1)),
            "Family Vault".into(),
        );
        LockSettings::new(vault, lock, touch_id)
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
        let wrong = s.update(Message::Checked(Ok(Check::Wrong(counted))), now);
        assert!(saves(&wrong).is_none());
        // Right this time: only now is it switched off.
        s.update(
            Message::CurrentEdited(Secret::new("correct horse".into())),
            now,
        );
        s.update(Message::CurrentSubmit, now);
        let right = s.update(Message::Checked(Ok(Check::Right)), now);
        assert_eq!(saves(&right), Some(&Change::Off));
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
        assert!(s.update(Message::MacAnswered(false), now).is_empty());
        assert_eq!(s.lock().kind, LockKind::TouchId);
        // Passed: switched off.
        s.update(Message::Pick(LockKind::Off), now);
        assert_eq!(
            saves(&s.update(Message::MacAnswered(true), now)),
            Some(&Change::Off)
        );

        // To a password: Touch ID first, then the new password twice.
        let mut s = settings(touch, true);
        s.update(Message::Pick(LockKind::Password), now);
        s.update(Message::MacAnswered(true), now);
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
    }

    #[test]
    fn switching_on_asks_nothing_but_proves_touch_id() {
        let now = Now::current();
        let mut s = settings(VaultLock::default(), true);
        let effects = s.update(Message::Pick(LockKind::TouchId), now);
        assert!(asks_mac(&effects, Policy::TouchIdOnly));
        assert_eq!(
            saves(&s.update(Message::MacAnswered(true), now)),
            Some(&Change::TouchId)
        );
        // A password: straight to the new password.
        let mut s = settings(VaultLock::default(), true);
        s.update(Message::Pick(LockKind::Password), now);
        assert!(matches!(s.step, Step::NewPassword(_)));
        // No Touch ID on this Mac: not offered.
        let mut s = settings(VaultLock::default(), false);
        assert!(s.update(Message::Pick(LockKind::TouchId), now).is_empty());
    }

    #[test]
    fn a_new_password_asks_the_current_one() {
        let now = Now::current();
        let mut s = settings(quick_password("correct horse"), true);
        s.update(Message::ChangePassword, now);
        assert!(matches!(s.step, Step::Current(_)));
        s.update(Message::Cancel, now);
        assert!(matches!(s.step, Step::Idle));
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
        // Without a lock nothing is asked.
        let mut s = settings(VaultLock::default(), true);
        assert_eq!(
            saves(&s.update(Message::PickAfter(LockAfter::FifteenMinutes), now)),
            Some(&Change::LockAfter(LockAfter::FifteenMinutes))
        );
    }
}
