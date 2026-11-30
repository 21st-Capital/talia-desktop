//! The state of Elite Services and its pages (decided 2026-11-30): the page
//! itself, Co-signing limits, Vault owners and the booking dialog that books
//! the setup meeting (and the Support page's meeting). The calls and rules
//! are in [`super::elite`] and [`super::booking`]; the views in
//! `elite_view`.

use chrono::{DateTime, NaiveDate, Utc};
use iced::Task;
use liana::miniscript::bitcoin::Network;

use super::{
    booking::{self, Booking, TimeSlot},
    client::AccountError,
    elite::{self, EliteInfo, LimitChange, LimitSet, LimitsPage, PayerVault},
    error_message, estate, with_client, Account, Call, Event, Load, Page, PageKind,
};
use crate::app::{message::Message, view as app_view, wallet::Wallet};

/// What the Elite Services pages ask for.
#[derive(Debug, Clone)]
pub enum EliteAction {
    /// The setup meeting's row: the booking dialog, or the booking page.
    OpenMeeting,
    /// Support's "Schedule a meeting".
    BookSupport,
    Limits(LimitsAction),
    Owners(OwnersAction),
    Booking(BookingAction),
}

#[derive(Debug, Clone)]
pub enum LimitsAction {
    Edit(u64, String),
    CancelEdit,
    Monthly(LimitChoice),
    Yearly(LimitChoice),
    MonthlyTyped(String),
    YearlyTyped(String),
    Save,
    EmailCode(String),
    ResendCode,
    AuthenticatorCode(String),
    BackToEmail,
    CancelCodes,
    CancelPending(u64, String),
    CloseNotice,
}

#[derive(Debug, Clone)]
pub enum OwnersAction {
    Start(u64),
    Email(String),
    Cancel,
    /// "Assign": the dialog that asks.
    Ask,
    Confirm,
    CloseDialog,
    /// "Set up two-factor": the website's two-factor settings.
    SetUpTwoFactor,
}

#[derive(Debug, Clone)]
pub enum BookingAction {
    Day(NaiveDate),
    Time(usize),
    Back,
    Book,
    Close,
}

#[derive(Debug)]
pub enum EliteEvent {
    Info(Result<EliteInfo, AccountError>),
    Limits(Result<LimitsPage, AccountError>),
    CodeSent(Result<(), AccountError>),
    Changed(Result<LimitChange, AccountError>),
    Cancelled(Result<(), AccountError>),
    Owners(Result<Vec<PayerVault>, AccountError>),
    Assigned(Result<(), AccountError>),
    Days(Result<Vec<NaiveDate>, AccountError>),
    Times(NaiveDate, Result<Vec<TimeSlot>, AccountError>),
    Booked(Result<DateTime<Utc>, AccountError>),
}

/// One choice of a limit's list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LimitChoice {
    NoLimit,
    Preset(usize),
    Custom,
}

impl std::fmt::Display for LimitChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoLimit => f.write_str(&t!("account-limits-no-limit")),
            Self::Preset(i) => write!(f, "{} {}", elite::LIMIT_PRESETS[*i], elite::LIMIT_UNIT),
            Self::Custom => f.write_str(&t!("account-limits-custom")),
        }
    }
}

/// Every choice, in the list's order.
pub fn limit_choices() -> Vec<LimitChoice> {
    let mut all = vec![LimitChoice::NoLimit];
    all.extend((0..elite::LIMIT_PRESETS.len()).map(LimitChoice::Preset));
    all.push(LimitChoice::Custom);
    all
}

/// One limit being changed: what it holds, and whether its own amount is
/// being typed ("Custom amount").
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LimitField {
    pub value: String,
    pub typing: bool,
}

impl LimitField {
    fn from_value(value: &str) -> Self {
        let value = value.trim().to_string();
        // A stored amount that is no preset is shown as typed.
        let typing = !value.is_empty() && elite::matching_preset(&value).is_none();
        Self { value, typing }
    }

    pub fn choice(&self) -> LimitChoice {
        if self.typing {
            return LimitChoice::Custom;
        }
        if self.value.is_empty() {
            return LimitChoice::NoLimit;
        }
        match elite::matching_preset(&self.value) {
            Some(p) => LimitChoice::Preset(
                elite::LIMIT_PRESETS
                    .iter()
                    .position(|x| *x == p)
                    .unwrap_or_default(),
            ),
            None => LimitChoice::Custom,
        }
    }

    fn pick(&mut self, choice: LimitChoice) {
        match choice {
            LimitChoice::NoLimit => {
                self.typing = false;
                self.value.clear();
            }
            LimitChoice::Preset(i) => {
                self.typing = false;
                self.value = elite::LIMIT_PRESETS[i].to_string();
            }
            LimitChoice::Custom => self.typing = true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LimitEdit {
    pub account: u64,
    pub network: String,
    pub monthly: LimitField,
    pub yearly: LimitField,
}

impl LimitEdit {
    pub fn set(&self) -> LimitSet {
        LimitSet {
            monthly: self.monthly.value.trim().to_string(),
            yearly: self.yearly.value.trim().to_string(),
        }
    }

    pub fn contradicts(&self) -> bool {
        elite::limits_contradict(&self.monthly.value, &self.yearly.value)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodeStep {
    Email,
    Authenticator,
}

/// A dialog with a title, and a reason behind its info dot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub title: String,
    pub info: Option<String>,
}

#[derive(Debug, Clone)]
pub struct LimitsState {
    pub load: Load<LimitsPage>,
    pub edit: Option<LimitEdit>,
    pub step: Option<CodeStep>,
    pub email_code: String,
    pub authenticator_code: String,
    pub code_error: Option<String>,
    pub busy: bool,
    pub notice: Option<Notice>,
}

#[derive(Debug, Clone, Default)]
pub struct OwnersState {
    pub load: Option<Load<Vec<PayerVault>>>,
    pub assigning: Option<u64>,
    pub email: String,
    pub confirm: bool,
    pub busy: bool,
    pub two_factor: bool,
    pub notice: Option<Notice>,
}

impl OwnersState {
    pub fn vaults(&self) -> Option<&Vec<PayerVault>> {
        match &self.load {
            Some(Load::Ready(v)) => Some(v),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BookingFor {
    /// The setup meeting of this vault number.
    Setup(u64),
    Support,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BookingPhase {
    Days,
    Times,
    Confirm,
    Booked,
}

#[derive(Debug, Clone)]
pub struct BookingState {
    pub purpose: BookingFor,
    pub token: String,
    pub phase: BookingPhase,
    pub days: Option<Vec<NaiveDate>>,
    pub day: Option<NaiveDate>,
    pub times: Option<Vec<TimeSlot>>,
    pub slot: Option<TimeSlot>,
    pub busy: bool,
    pub error: Option<String>,
    pub first_name: String,
    pub last_name: String,
    pub email: String,
}

/// The open vault, as our records name it: our key's account number and
/// network, and its name here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalVault {
    pub account: u64,
    pub network: String,
    pub name: String,
}

/// The network as the backend names it.
pub fn backend_network(network: Network) -> &'static str {
    if network == Network::Bitcoin {
        "mainnet"
    } else {
        "testnet4"
    }
}

/// The open vault, when it holds a key of ours.
pub fn local_vault(
    wallet: &Wallet,
    network: Network,
    ours: &estate::OurKeys,
) -> Option<LocalVault> {
    let account = estate::payload(&wallet.main_descriptor, network, &wallet.keys_aliases, ours)
        .vault_account?;
    let name = wallet
        .alias
        .clone()
        .filter(|a| !a.trim().is_empty())
        .unwrap_or_else(|| wallet.name.clone());
    Some(LocalVault {
        account: account as u64,
        network: backend_network(network).to_string(),
        name,
    })
}

fn elite(action: EliteEvent) -> Event {
    Event::Elite(action)
}

/// "Co-signing limits, vault owners and setup meeting": what the page holds,
/// in a line. English lowers the later labels' first letter; German nouns
/// keep theirs.
pub fn summary(info: &EliteInfo, german: bool) -> String {
    let mut labels = vec![t!("account-elite-limits")];
    if info.own_plan_slots {
        labels.push(t!("account-elite-owners"));
    }
    if info.meeting.is_some() {
        labels.push(t!("account-elite-meeting"));
    }
    let words: Vec<String> = labels
        .into_iter()
        .enumerate()
        .map(|(i, l)| {
            if i == 0 || german {
                return l;
            }
            let mut chars = l.chars();
            match chars.next() {
                Some(c) => c.to_lowercase().chain(chars).collect(),
                None => l,
            }
        })
        .collect();
    match words.split_last() {
        Some((last, rest)) if !rest.is_empty() => {
            t!(
                "account-elite-list",
                list = rest.join(", "),
                last = last.clone()
            )
        }
        Some((last, _)) => last.clone(),
        None => String::new(),
    }
}

impl Account {
    /// Ask what Elite Services holds for this client (the Settings row's
    /// line and the page's rows).
    pub(super) fn refresh_elite(&self) -> Task<Message> {
        with_client(
            |c| async move { elite::elite_info(&c).await },
            |r| elite(EliteEvent::Info(r)),
        )
    }

    pub(super) fn load_elite(
        &mut self,
        kind: PageKind,
        wallet: &Wallet,
        network: Network,
    ) -> Task<Message> {
        self.local_vault = local_vault(wallet, network, &super::our_keys());
        match kind {
            PageKind::Elite => {
                self.page = Some(Page::Elite);
                Task::batch([self.refresh_elite(), super::fetch_our_keys()])
            }
            PageKind::Limits => {
                self.page = Some(Page::Limits(LimitsState {
                    load: Load::Loading,
                    edit: None,
                    step: None,
                    email_code: String::new(),
                    authenticator_code: String::new(),
                    code_error: None,
                    busy: false,
                    notice: None,
                }));
                load_limits()
            }
            PageKind::Owners => {
                self.page = Some(Page::Owners(OwnersState {
                    load: Some(Load::Loading),
                    ..OwnersState::default()
                }));
                load_owners()
            }
            _ => Task::none(),
        }
    }

    pub(super) fn update_elite(&mut self, action: EliteAction) -> Task<Message> {
        match action {
            EliteAction::OpenMeeting => {
                let Some(offer) = self.elite.meeting.clone() else {
                    return Task::none();
                };
                if self.meeting_booked().is_some() {
                    return Task::none();
                }
                match booking::booking_token(&offer.booking_url) {
                    Some(token) => self.open_booking(BookingFor::Setup(offer.vault_number), token),
                    // A link that is no booking page opens in the browser.
                    None if !offer.booking_url.is_empty() => {
                        Task::done(Message::View(app_view::Message::OpenUrl(offer.booking_url)))
                    }
                    None => Task::none(),
                }
            }
            EliteAction::BookSupport => {
                let url = super::meeting_url();
                match booking::booking_token(&url) {
                    Some(token) if self.signed_in().is_some() => {
                        self.open_booking(BookingFor::Support, token)
                    }
                    _ => Task::done(Message::View(app_view::Message::OpenUrl(url))),
                }
            }
            EliteAction::Limits(a) => self.update_limits(a),
            EliteAction::Owners(a) => self.update_owners(a),
            EliteAction::Booking(a) => self.update_booking(a),
        }
    }

    /// The setup meeting that stands: one booked right here wins, while it
    /// counts, for the vault it was booked for.
    pub fn meeting_booked(&self) -> Option<DateTime<Utc>> {
        let offer = self.elite.meeting.as_ref()?;
        if let Some((vault, at)) = self.just_booked {
            if vault == offer.vault_number && elite::is_upcoming(at, Utc::now()) {
                return Some(at);
            }
        }
        offer.booked_at
    }

    fn open_booking(&mut self, purpose: BookingFor, token: String) -> Task<Message> {
        let who = self.signed_in().cloned().unwrap_or_default();
        let local = who.email.split('@').next().unwrap_or_default().to_string();
        let first_name = if !who.first_name.is_empty() {
            who.first_name.clone()
        } else if !local.is_empty() {
            local
        } else {
            "Talia".to_string()
        };
        let last_name = if who.last_name.is_empty() {
            "(Talia Desktop)".to_string()
        } else {
            who.last_name.clone()
        };
        self.booking = Some(BookingState {
            purpose,
            token: token.clone(),
            phase: BookingPhase::Days,
            days: None,
            day: None,
            times: None,
            slot: None,
            busy: false,
            error: None,
            first_name,
            last_name,
            email: who.email,
        });
        with_client(
            move |c| async move { booking::days(&c, &token).await },
            |r| elite(EliteEvent::Days(r)),
        )
    }

    fn update_booking(&mut self, action: BookingAction) -> Task<Message> {
        let Some(b) = self.booking.as_mut() else {
            return Task::none();
        };
        match action {
            BookingAction::Close => {
                if !b.busy {
                    self.booking = None;
                }
                Task::none()
            }
            BookingAction::Day(day) => {
                b.day = Some(day);
                b.times = None;
                b.slot = None;
                b.error = None;
                b.phase = BookingPhase::Times;
                let token = b.token.clone();
                with_client(
                    move |c| async move { booking::times(&c, &token, day).await },
                    move |r| elite(EliteEvent::Times(day, r)),
                )
            }
            BookingAction::Time(i) => {
                if let Some(slot) = b.times.as_ref().and_then(|t| t.get(i)).cloned() {
                    b.slot = Some(slot);
                    b.phase = BookingPhase::Confirm;
                    b.error = None;
                }
                Task::none()
            }
            BookingAction::Back => {
                if !b.busy {
                    b.error = None;
                    b.phase = match b.phase {
                        BookingPhase::Confirm => BookingPhase::Times,
                        _ => BookingPhase::Days,
                    };
                }
                Task::none()
            }
            BookingAction::Book => {
                let Some(slot) = b.slot.clone() else {
                    return Task::none();
                };
                if b.busy {
                    return Task::none();
                }
                b.busy = true;
                b.error = None;
                let details = match b.purpose {
                    // What the booking tells our team: English, staff read it.
                    BookingFor::Setup(n) => {
                        format!("Setup meeting for vault {n} (booked in Talia Desktop)")
                    }
                    BookingFor::Support => "Support meeting booked in Talia Desktop".to_string(),
                };
                let request = Booking {
                    first_name: b.first_name.clone(),
                    last_name: b.last_name.clone(),
                    email: b.email.clone(),
                    start: slot.start,
                    details,
                    signed_in_only: matches!(b.purpose, BookingFor::Setup(_)),
                };
                let token = b.token.clone();
                with_client(
                    move |c| async move {
                        booking::book(&c, &token, &request)
                            .await
                            .map(|()| request.start)
                    },
                    |r| elite(EliteEvent::Booked(r)),
                )
            }
        }
    }

    fn limits_state(&mut self) -> Option<&mut LimitsState> {
        match self.page.as_mut() {
            Some(Page::Limits(s)) => Some(s),
            _ => None,
        }
    }

    fn update_limits(&mut self, action: LimitsAction) -> Task<Message> {
        let Some(s) = self.limits_state() else {
            return Task::none();
        };
        match action {
            LimitsAction::Edit(account, network) => {
                if s.busy {
                    return Task::none();
                }
                let Load::Ready(page) = &s.load else {
                    return Task::none();
                };
                if let Some(v) = page
                    .vaults
                    .iter()
                    .find(|v| v.account == account && v.network == network)
                {
                    s.edit = Some(LimitEdit {
                        account,
                        network,
                        monthly: LimitField::from_value(&v.limits.monthly),
                        yearly: LimitField::from_value(&v.limits.yearly),
                    });
                }
                Task::none()
            }
            LimitsAction::CancelEdit => {
                if !s.busy {
                    s.edit = None;
                }
                Task::none()
            }
            LimitsAction::Monthly(c) => {
                if let Some(e) = s.edit.as_mut() {
                    e.monthly.pick(c);
                }
                Task::none()
            }
            LimitsAction::Yearly(c) => {
                if let Some(e) = s.edit.as_mut() {
                    e.yearly.pick(c);
                }
                Task::none()
            }
            LimitsAction::MonthlyTyped(v) => {
                if let Some(e) = s.edit.as_mut() {
                    e.monthly.value = v.replace(',', ".");
                }
                Task::none()
            }
            LimitsAction::YearlyTyped(v) => {
                if let Some(e) = s.edit.as_mut() {
                    e.yearly.value = v.replace(',', ".");
                }
                Task::none()
            }
            LimitsAction::Save => {
                let Some(e) = s.edit.as_ref() else {
                    return Task::none();
                };
                if s.busy {
                    return Task::none();
                }
                if e.contradicts() {
                    s.notice = Some(Notice {
                        title: t!("account-limits-order"),
                        info: None,
                    });
                    return Task::none();
                }
                s.busy = true;
                send_limits_code()
            }
            LimitsAction::ResendCode => {
                if s.busy {
                    return Task::none();
                }
                s.code_error = None;
                s.email_code.clear();
                send_limits_code()
            }
            LimitsAction::EmailCode(code) => {
                s.code_error = None;
                s.email_code = code.chars().filter(char::is_ascii_digit).take(6).collect();
                // Six digits move on to the authenticator code, as on the
                // phone.
                if s.email_code.len() == 6 {
                    s.authenticator_code.clear();
                    s.step = Some(CodeStep::Authenticator);
                }
                Task::none()
            }
            LimitsAction::AuthenticatorCode(code) => {
                if s.busy {
                    return Task::none();
                }
                s.code_error = None;
                s.authenticator_code = code.chars().filter(char::is_ascii_digit).take(6).collect();
                if s.authenticator_code.len() < 6 {
                    return Task::none();
                }
                let Some(e) = s.edit.clone() else {
                    return Task::none();
                };
                s.busy = true;
                let (email_code, totp) = (s.email_code.clone(), s.authenticator_code.clone());
                with_client(
                    move |c| async move {
                        elite::change_limits(
                            &c,
                            e.account,
                            &e.network,
                            &e.set(),
                            &email_code,
                            &totp,
                        )
                        .await
                    },
                    |r| elite(EliteEvent::Changed(r)),
                )
            }
            LimitsAction::BackToEmail => {
                if !s.busy {
                    s.code_error = None;
                    s.step = Some(CodeStep::Email);
                }
                Task::none()
            }
            LimitsAction::CancelCodes => {
                if !s.busy {
                    s.code_error = None;
                    s.step = None;
                }
                Task::none()
            }
            LimitsAction::CancelPending(account, network) => {
                if s.busy {
                    return Task::none();
                }
                s.busy = true;
                with_client(
                    move |c| async move { elite::cancel_limits_change(&c, account, &network).await },
                    |r| elite(EliteEvent::Cancelled(r)),
                )
            }
            LimitsAction::CloseNotice => {
                s.notice = None;
                Task::none()
            }
        }
    }

    fn owners_state(&mut self) -> Option<&mut OwnersState> {
        match self.page.as_mut() {
            Some(Page::Owners(s)) => Some(s),
            _ => None,
        }
    }

    fn update_owners(&mut self, action: OwnersAction) -> Task<Message> {
        let german = super::german();
        let Some(s) = self.owners_state() else {
            return Task::none();
        };
        match action {
            OwnersAction::Start(n) => {
                if !s.busy {
                    s.assigning = Some(n);
                    s.email.clear();
                }
                Task::none()
            }
            OwnersAction::Email(email) => {
                if !s.busy {
                    s.email = email;
                }
                Task::none()
            }
            OwnersAction::Cancel => {
                if !s.busy {
                    s.assigning = None;
                }
                Task::none()
            }
            OwnersAction::Ask => {
                if s.assigning.is_some() && elite::email_looks_valid(&s.email) && !s.busy {
                    s.confirm = true;
                }
                Task::none()
            }
            OwnersAction::CloseDialog => {
                s.confirm = false;
                s.two_factor = false;
                s.notice = None;
                Task::none()
            }
            OwnersAction::Confirm => {
                s.confirm = false;
                let Some(n) = s.assigning else {
                    return Task::none();
                };
                s.busy = true;
                let email = s.email.trim().to_string();
                with_client(
                    move |c| async move { elite::assign(&c, n, &email).await },
                    |r| elite(EliteEvent::Assigned(r)),
                )
            }
            OwnersAction::SetUpTwoFactor => {
                s.two_factor = false;
                let lang = if german { "/de" } else { "" };
                let url = format!("{}{lang}/settings?tab=2fa", super::site());
                Task::done(Message::View(app_view::Message::OpenUrl(url)))
            }
        }
    }

    pub(super) fn update_elite_event(&mut self, event: EliteEvent) -> Task<Message> {
        match event {
            EliteEvent::Info(res) => {
                match res {
                    Ok(info) => self.elite = info,
                    Err(AccountError::Expired) => self.expire(),
                    // Offline: the row keeps what the last answer said.
                    Err(_) => {}
                }
                Task::none()
            }
            EliteEvent::Limits(res) => {
                if !matches!(self.page, Some(Page::Limits(_))) {
                    return Task::none();
                }
                let next = match res {
                    Ok(page) => Load::Ready(page),
                    Err(e) => match self.page_error(e, Call::LoadLimits) {
                        Some(m) => Load::Failed(m),
                        None => return Task::none(),
                    },
                };
                if let Some(s) = self.limits_state() {
                    s.load = next;
                    s.busy = false;
                }
                Task::none()
            }
            EliteEvent::CodeSent(res) => {
                let res = match res {
                    Err(e @ (AccountError::Expired | AccountError::SignedOut)) => {
                        self.page_error(e, Call::SendLimitsCode);
                        return Task::none();
                    }
                    other => other,
                };
                if let Some(s) = self.limits_state() {
                    s.busy = false;
                    match res {
                        Ok(()) => {
                            s.email_code.clear();
                            s.authenticator_code.clear();
                            if s.step.is_none() {
                                s.code_error = None;
                            }
                            s.step = Some(CodeStep::Email);
                        }
                        Err(e) => {
                            let message = error_message(&e, Call::SendLimitsCode);
                            if s.step.is_some() {
                                s.code_error = Some(message);
                            } else {
                                s.notice = Some(Notice {
                                    title: t!("account-limits-code-failed"),
                                    info: Some(message),
                                });
                            }
                        }
                    }
                }
                Task::none()
            }
            EliteEvent::Changed(res) => {
                let res = match res {
                    Err(e @ (AccountError::Expired | AccountError::SignedOut)) => {
                        self.page_error(e, Call::ChangeLimits);
                        return Task::none();
                    }
                    other => other,
                };
                let Some(s) = self.limits_state() else {
                    return Task::none();
                };
                s.busy = false;
                match res {
                    Ok(change) => {
                        s.edit = None;
                        s.step = None;
                        s.notice = Some(match change {
                            LimitChange::Applied => Notice {
                                title: t!("account-limits-changed"),
                                info: None,
                            },
                            LimitChange::Scheduled(at) => Notice {
                                title: t!("account-limits-in-24h"),
                                info: at.map(|at| {
                                    t!("account-limits-until", when = super::elite_view::when(at))
                                }),
                            },
                        });
                        load_limits()
                    }
                    Err(e) => {
                        let message = error_message(&e, Call::ChangeLimits);
                        let code = match &e {
                            AccountError::Refused { code, .. } => code.clone(),
                            _ => None,
                        };
                        match code.as_deref() {
                            // The email code was the wrong one: back to it.
                            Some("INVALID_EMAIL_OTP") => {
                                s.email_code.clear();
                                s.authenticator_code.clear();
                                s.step = Some(CodeStep::Email);
                                s.code_error = Some(message);
                            }
                            Some("INVALID_TOTP") => {
                                s.authenticator_code.clear();
                                s.code_error = Some(message);
                            }
                            _ => {
                                s.step = None;
                                s.notice = Some(Notice {
                                    title: t!("account-limits-change-failed"),
                                    info: Some(message),
                                });
                            }
                        }
                        Task::none()
                    }
                }
            }
            EliteEvent::Cancelled(res) => {
                let res = match res {
                    Err(e @ (AccountError::Expired | AccountError::SignedOut)) => {
                        self.page_error(e, Call::CancelLimits);
                        return Task::none();
                    }
                    other => other,
                };
                let Some(s) = self.limits_state() else {
                    return Task::none();
                };
                s.busy = false;
                match res {
                    Ok(()) => {
                        s.notice = Some(Notice {
                            title: t!("account-limits-cancelled"),
                            info: None,
                        });
                        load_limits()
                    }
                    Err(e) => {
                        s.notice = Some(Notice {
                            title: t!("account-limits-cancel-failed"),
                            info: Some(error_message(&e, Call::CancelLimits)),
                        });
                        Task::none()
                    }
                }
            }
            EliteEvent::Owners(res) => {
                if !matches!(self.page, Some(Page::Owners(_))) {
                    return Task::none();
                }
                let next = match res {
                    Ok(v) => Load::Ready(v),
                    Err(e) => match self.page_error(e, Call::LoadOwners) {
                        Some(m) => Load::Failed(m),
                        None => return Task::none(),
                    },
                };
                if let Some(s) = self.owners_state() {
                    s.load = Some(next);
                }
                Task::none()
            }
            EliteEvent::Assigned(res) => {
                let res = match res {
                    Err(e @ (AccountError::Expired | AccountError::SignedOut)) => {
                        self.page_error(e, Call::Assign);
                        return Task::none();
                    }
                    other => other,
                };
                let Some(s) = self.owners_state() else {
                    return Task::none();
                };
                s.busy = false;
                match res {
                    Ok(()) => {
                        s.assigning = None;
                        s.email.clear();
                        load_owners()
                    }
                    // The typed email and the open row stay, so Assign is one
                    // click away after the setup.
                    Err(e) if elite::needs_two_factor(&e) => {
                        s.two_factor = true;
                        Task::none()
                    }
                    Err(e) => {
                        s.notice = Some(Notice {
                            title: t!("account-owners-assign-failed"),
                            info: Some(error_message(&e, Call::Assign)),
                        });
                        Task::none()
                    }
                }
            }
            EliteEvent::Days(res) => {
                if let Some(b) = self.booking.as_mut() {
                    match res {
                        Ok(days) => b.days = Some(days),
                        Err(e) => b.error = Some(error_message(&e, Call::LoadDays)),
                    }
                }
                Task::none()
            }
            EliteEvent::Times(day, res) => {
                if let Some(b) = self.booking.as_mut() {
                    if b.day == Some(day) {
                        match res {
                            Ok(times) => b.times = Some(times),
                            Err(e) => b.error = Some(error_message(&e, Call::LoadTimes)),
                        }
                    }
                }
                Task::none()
            }
            EliteEvent::Booked(res) => {
                let Some(b) = self.booking.as_mut() else {
                    return Task::none();
                };
                b.busy = false;
                match res {
                    Ok(at) => {
                        b.phase = BookingPhase::Booked;
                        match b.purpose {
                            BookingFor::Setup(n) => {
                                self.just_booked = Some((n, at));
                                return self.refresh_elite();
                            }
                            BookingFor::Support => self.support_booked = Some(at),
                        }
                    }
                    Err(AccountError::Expired | AccountError::SignedOut) => {
                        b.error = Some(t!("account-booking-sign-in-again"));
                    }
                    Err(e) => b.error = Some(error_message(&e, Call::Book)),
                }
                Task::none()
            }
        }
    }
}

fn load_limits() -> Task<Message> {
    with_client(
        |c| async move { elite::limits(&c).await },
        |r| elite(EliteEvent::Limits(r)),
    )
}

fn load_owners() -> Task<Message> {
    with_client(
        |c| async move { elite::holders(&c).await },
        |r| elite(EliteEvent::Owners(r)),
    )
}

fn send_limits_code() -> Task<Message> {
    with_client(
        |c| async move { elite::request_limits_code(&c).await },
        |r| elite(EliteEvent::CodeSent(r)),
    )
}

#[cfg(test)]
mod tests {
    use super::super::client::Who;
    use super::super::Status;
    use super::*;

    fn signed_in() -> Account {
        let mut a = Account::new();
        a.status = Status::SignedIn(Who {
            email: "ada@example.com".into(),
            ..Who::default()
        });
        a
    }

    fn limits_page() -> LimitsPage {
        LimitsPage {
            elite: true,
            vaults: vec![elite::VaultLimits {
                account: 1017,
                network: "mainnet".into(),
                vault_number: 1,
                limits: LimitSet {
                    monthly: "0.01".into(),
                    yearly: "0.75".into(),
                },
                pending: None,
            }],
        }
    }

    fn on_limits(a: &mut Account) {
        a.page = Some(Page::Limits(LimitsState {
            load: Load::Ready(limits_page()),
            edit: None,
            step: None,
            email_code: String::new(),
            authenticator_code: String::new(),
            code_error: None,
            busy: false,
            notice: None,
        }));
    }

    fn limits(a: &Account) -> &LimitsState {
        match &a.page {
            Some(Page::Limits(s)) => s,
            _ => panic!("the limits page"),
        }
    }

    #[test]
    fn a_stored_limit_reads_as_its_choice() {
        let f = LimitField::from_value("0.50");
        assert_eq!(f.choice(), LimitChoice::Preset(4));
        assert!(!f.typing);
        let f = LimitField::from_value("0.75");
        assert_eq!(f.choice(), LimitChoice::Custom);
        assert!(f.typing);
        assert_eq!(LimitField::from_value("").choice(), LimitChoice::NoLimit);
        assert_eq!(limit_choices().len(), 11);
    }

    #[test]
    fn a_change_asks_for_both_codes() {
        let mut a = signed_in();
        on_limits(&mut a);
        let _ = a.update_limits(LimitsAction::Edit(1017, "mainnet".into()));
        assert_eq!(
            limits(&a).edit.as_ref().unwrap().yearly,
            LimitField {
                value: "0.75".into(),
                typing: true
            }
        );
        // A yearly limit under the monthly one is refused before any code.
        let _ = a.update_limits(LimitsAction::Monthly(LimitChoice::Preset(6)));
        let _ = a.update_limits(LimitsAction::Save);
        assert!(limits(&a).notice.is_some());
        assert!(!limits(&a).busy);
        let _ = a.update_limits(LimitsAction::CloseNotice);
        let _ = a.update_limits(LimitsAction::Monthly(LimitChoice::Preset(1)));
        let _ = a.update_limits(LimitsAction::Save);
        assert!(limits(&a).busy);
        let _ = a.update_elite_event(EliteEvent::CodeSent(Ok(())));
        assert_eq!(limits(&a).step, Some(CodeStep::Email));
        let _ = a.update_limits(LimitsAction::EmailCode("12 34 56".into()));
        assert_eq!(limits(&a).step, Some(CodeStep::Authenticator));
        let _ = a.update_limits(LimitsAction::AuthenticatorCode("65432".into()));
        assert!(!limits(&a).busy);
        let _ = a.update_limits(LimitsAction::AuthenticatorCode("654321".into()));
        assert!(limits(&a).busy);
        // A wrong email code goes back to its step, cleared.
        let _ = a.update_elite_event(EliteEvent::Changed(Err(AccountError::Refused {
            status: 400,
            code: Some("INVALID_EMAIL_OTP".into()),
            message: Some("Wrong email code.".into()),
        })));
        let s = limits(&a);
        assert_eq!(s.step, Some(CodeStep::Email));
        assert_eq!(s.email_code, "");
        assert_eq!(s.code_error.as_deref(), Some("Wrong email code."));
        // A raise waits 24 hours.
        let _ = a.update_elite_event(EliteEvent::Changed(Ok(LimitChange::Scheduled(None))));
        let s = limits(&a);
        assert_eq!(s.step, None);
        assert!(s.edit.is_none());
        assert!(s.notice.is_some());
    }

    #[test]
    fn assigning_needs_a_valid_email_and_a_yes() {
        let mut a = signed_in();
        a.page = Some(Page::Owners(OwnersState {
            load: Some(Load::Ready(vec![])),
            ..OwnersState::default()
        }));
        let owners = |a: &Account| match &a.page {
            Some(Page::Owners(s)) => s.clone(),
            _ => panic!(),
        };
        let _ = a.update_owners(OwnersAction::Start(3));
        let _ = a.update_owners(OwnersAction::Email("alex@".into()));
        let _ = a.update_owners(OwnersAction::Ask);
        assert!(!owners(&a).confirm);
        let _ = a.update_owners(OwnersAction::Email("alex@example.com".into()));
        let _ = a.update_owners(OwnersAction::Ask);
        assert!(owners(&a).confirm);
        let _ = a.update_owners(OwnersAction::Confirm);
        assert!(owners(&a).busy);
        let _ = a.update_elite_event(EliteEvent::Assigned(Err(AccountError::Refused {
            status: 403,
            code: Some("2FA_REQUIRED".into()),
            message: None,
        })));
        let s = owners(&a);
        assert!(s.two_factor);
        // The row and the typed email stay.
        assert_eq!(s.assigning, Some(3));
        assert_eq!(s.email, "alex@example.com");
    }

    #[test]
    fn the_summary_names_what_the_page_holds() {
        liana_i18n::set_locale(liana_i18n::SupportedLocale::En);
        let plain = |s: String| s.replace(['\u{2068}', '\u{2069}'], "");
        let mut info = EliteInfo::default();
        assert_eq!(plain(summary(&info, false)), "Co-signing limits");
        info.own_plan_slots = true;
        info.meeting = Some(elite::MeetingOffer {
            vault_number: 2,
            booking_url: "x".into(),
            booked_at: None,
        });
        assert_eq!(
            plain(summary(&info, false)),
            "Co-signing limits, vault owners and setup meeting"
        );
    }

    #[test]
    fn a_setup_meeting_booked_here_names_its_moment() {
        let mut a = signed_in();
        let soon = Utc::now() + chrono::Duration::days(2);
        a.elite.meeting = Some(elite::MeetingOffer {
            vault_number: 2,
            booking_url:
                "https://21stcapital.com/book-appointment/ca663fbb-4e29-4338-9fe2-94a00c07dc5d"
                    .into(),
            booked_at: None,
        });
        assert_eq!(a.meeting_booked(), None);
        a.just_booked = Some((3, soon));
        assert_eq!(a.meeting_booked(), None);
        a.just_booked = Some((2, soon));
        assert_eq!(a.meeting_booked(), Some(soon));
    }
}
