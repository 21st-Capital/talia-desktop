//! The 21st Capital account in Talia Desktop, as Talia for iPhone has it
//! (decided 2026-11-30): a "21st Capital" section at the top of Settings.
//! Signed out it is one row, "Log in to 21st Capital"; signed in it is the
//! phone's menu, in the phone's order and words: Profile, Estate Plan,
//! Rescue, Membership, Support, Delete account and Log out.
//!
//! Sign-in is the phone's: an email, the code we email, then the
//! authenticator code when the account has two-factor. The session lives in
//! the operating system's secure store ([`store`]), and its rules (a
//! single-use refresh token saved before use, a 401 refreshed once, a
//! refused refresh signing out) are in [`client`]. Nothing here touches a
//! vault: every vault works the same signed in or not, and the account is
//! only ever asked when one of its pages is open.
//!
//! The Settings panel owns one [`Account`] and routes [`Action`]s from its
//! views and [`Event`]s from the network to it.

/// The app's `t!`, without the Unicode isolation marks Fluent sets around
/// every placeholder: the text layout loses the space after one ("an
/// ada@example.comgesendet") and the line no longer wraps. Every language
/// the app offers reads left to right (decided 2026-11-30).
macro_rules! t {
    ($($arg:tt)*) => {
        $crate::app::talia_account::plain($crate::t!($($arg)*))
    };
}

/// A translated sentence without its isolation marks.
pub fn plain(text: String) -> String {
    text.replace(['\u{2068}', '\u{2069}'], "")
}

pub mod api;
pub mod booking;
pub mod client;
pub mod countries;
pub mod elite;
pub mod elite_page;
pub mod elite_view;
pub mod estate;
pub mod http;
pub mod membership;
pub mod panel;
pub mod store;
pub mod view;

use std::{
    path::PathBuf,
    sync::{Arc, OnceLock},
};

use chrono::{DateTime, Utc};
use iced::Task;
use liana::miniscript::bitcoin::Network;
use liana_i18n::SupportedLocale;

use crate::{
    app::{message::Message, wallet::Wallet},
    installer::talia_keys::Endpoints,
};

use api::{EstateOverview, Plan, Profile, SaveError};
use client::{AccountError, Client, SignIn, Stored, Who};
use elite::EliteInfo;
use elite_page::{BookingState, EliteAction, EliteEvent, LimitsState, LocalVault, OwnersState};
use membership::{MembershipAction, MembershipEvent, MembershipPage};

/// The website's support pages (the phone's src/config.ts).
pub const SCHEDULE_MEETING_PATH: &str = "/book-appointment/ca663fbb-4e29-4338-9fe2-94a00c07dc5d";

static CLIENT: OnceLock<Option<Arc<Client>>> = OnceLock::new();

/// The one client of this run: our backend (or its override) and the
/// computer's secure store. `None` when the override is no https address.
pub fn shared() -> Option<Arc<Client>> {
    CLIENT
        .get_or_init(|| {
            let endpoints = Endpoints::from_env().ok()?;
            let http = http::Http::new(endpoints.api)?;
            Some(Arc::new(Client::new(
                Arc::new(http),
                Arc::from(store::platform()),
            )))
        })
        .clone()
}

/// The website's address (or its override).
fn site() -> String {
    Endpoints::from_env()
        .map(|e| e.site)
        .unwrap_or_else(|_| crate::installer::talia_keys::DEFAULT_SITE.to_string())
}

fn german() -> bool {
    liana_i18n::current_locale() == SupportedLocale::De
}

/// The pages of the signed-in menu that open in Settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageKind {
    Profile,
    Estate,
    Membership,
    Support,
    Delete,
    /// Elite Services and the two pages it opens (decided 2026-11-30).
    Elite,
    Limits,
    Owners,
}

impl PageKind {
    pub fn title(self) -> String {
        match self {
            Self::Profile => t!("account-profile"),
            Self::Estate => t!("account-estate"),
            Self::Membership => t!("account-membership"),
            Self::Support => t!("account-support"),
            Self::Delete => t!("account-delete"),
            Self::Elite => t!("account-elite"),
            Self::Limits => t!("account-elite-limits"),
            Self::Owners => t!("account-elite-owners"),
        }
    }
}

/// What the account's views ask for.
#[derive(Debug, Clone)]
pub enum Action {
    LogIn,
    Open(PageKind),
    /// "Try again" on a page that could not load.
    Retry,
    LogOut,
    ConfirmLogOut,
    CloseDialog,
    SignIn(SignInAction),
    Profile(ProfileAction),
    Delete(DeleteAction),
    Estate(EstateAction),
    Elite(EliteAction),
    /// Renew and Upgrade on Membership (decided 2026-11-30).
    Membership(MembershipAction),
}

#[derive(Debug, Clone)]
pub enum SignInAction {
    Email(String),
    Code(String),
    Continue,
    Resend,
    UseRecovery(bool),
    Cancel,
}

#[derive(Debug, Clone)]
pub enum ProfileAction {
    FirstName(String),
    LastName(String),
    Phone(String),
    Country(String),
    PickCountry(String),
    Save,
}

#[derive(Debug, Clone)]
pub enum DeleteAction {
    Understood(bool),
    Send,
    Done,
}

#[derive(Debug, Clone)]
pub enum EstateAction {
    /// Save a filed plan's PDF and open it: its id and a name for the file.
    Read(u64, String),
    /// The website's form: for the vault of the list's row that was pressed,
    /// or for the open vault (None).
    Form(Option<estate::Row>),
}

/// What comes back from the network.
#[derive(Debug)]
pub enum Event {
    Checked(Result<Stored, AccountError>),
    CodeSent(Result<(), AccountError>),
    SignedIn(Result<SignIn, AccountError>),
    LoggedOut,
    Profile(Result<Profile, AccountError>),
    ProfileSaved(Result<(), SaveError>),
    DeletionRequested(Result<(), AccountError>),
    Membership(Result<Vec<Plan>, AccountError>),
    Estate(Result<EstateOverview, AccountError>),
    EstateSaved(Result<Option<PathBuf>, PdfError>),
    /// Our key fingerprints are known (or could not be fetched): open the form.
    FormReady,
    /// A row's button, "Set up" or "Change" was pressed and our fingerprints
    /// were asked for: open the form, for that row's vault or the open one.
    OpenForm(Option<estate::Row>),
    Elite(EliteEvent),
    /// What Renew and Upgrade asked of the backend.
    Billing(MembershipEvent),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PdfError {
    Account(AccountError),
    NotSaved,
}

/// Which call an error comes from, for its sentence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Call {
    RequestCode,
    Login,
    Verify,
    Recover,
    LoadProfile,
    SaveName,
    SaveDetails,
    StartDeletion,
    CheckPlan,
    CheckEstate,
    LoadEstate,
    LoadLimits,
    SendLimitsCode,
    ChangeLimits,
    CancelLimits,
    LoadOwners,
    Assign,
    LoadDays,
    LoadTimes,
    Book,
    RenewalLink,
    UpgradeOffer,
    Upgrade,
}

/// The sentence a client reads for an error, in the phone's words.
pub fn error_message(error: &AccountError, call: Call) -> String {
    match error {
        AccountError::Unreachable => t!("account-error-unreachable"),
        AccountError::SignedOut | AccountError::Expired => t!("account-expired"),
        AccountError::TooManyAttempts => t!("account-error-too-many"),
        AccountError::InvalidCode => t!("account-error-invalid-code"),
        AccountError::WrongAuthenticatorCode => t!("account-error-wrong-authenticator"),
        AccountError::WrongRecoveryCode => t!("account-error-wrong-recovery"),
        AccountError::MfaWithoutToken => t!("account-error-mfa-no-token"),
        AccountError::NoAccessToken => t!("account-error-no-access-token"),
        AccountError::Store => t!("account-error-store"),
        // Renew and Upgrade (decided 2026-11-30): the backend writes its
        // reasons in English only, so in German the app's own sentence; in
        // English the backend's, which says more.
        AccountError::Refused {
            code: Some(code),
            message,
            ..
        } if matches!(
            code.as_str(),
            "NOT_RENEWABLE" | "NOT_UPGRADABLE" | "RATE_LIMITED"
        ) =>
        {
            match (code.as_str(), message) {
                ("RATE_LIMITED", _) => t!("account-error-too-many"),
                (_, Some(message)) if !german() => message.clone(),
                ("NOT_RENEWABLE", _) => t!("account-renew-not-available"),
                _ => t!("account-upgrade-not-available"),
            }
        }
        // The backend's own sentence, when it sent one.
        AccountError::Refused {
            message: Some(message),
            ..
        } => message.clone(),
        AccountError::Refused { status, .. } | AccountError::Status(status) => {
            let status = status.to_string();
            match call {
                Call::RequestCode => t!("account-error-request-code", status = status),
                Call::Login => t!("account-error-login", status = status),
                Call::Verify => t!("account-error-verify", status = status),
                Call::Recover => t!("account-error-recover", status = status),
                Call::LoadProfile => t!("account-error-load-profile", status = status),
                Call::SaveName => t!("account-error-save-name", status = status),
                Call::SaveDetails => t!("account-error-save-details", status = status),
                Call::StartDeletion => t!("account-error-start-deletion", status = status),
                Call::CheckPlan => t!("account-error-check-plan", status = status),
                Call::CheckEstate => t!("account-error-check-estate", status = status),
                Call::LoadEstate => t!("account-error-load-estate", status = status),
                Call::LoadLimits => t!("account-error-load-limits", status = status),
                Call::SendLimitsCode => t!("account-error-send-code", status = status),
                Call::ChangeLimits => t!("account-error-change-limits", status = status),
                Call::CancelLimits => t!("account-error-cancel-change", status = status),
                Call::LoadOwners => t!("account-error-load-owners", status = status),
                Call::Assign => t!("account-error-assign", status = status),
                Call::LoadDays => t!("account-error-load-days"),
                Call::LoadTimes => t!("account-error-load-times"),
                Call::Book => t!("account-error-book"),
                Call::RenewalLink => t!("account-error-renewal", status = status),
                Call::UpgradeOffer => t!("account-error-upgrade-offer", status = status),
                Call::Upgrade => t!("account-error-upgrade", status = status),
            }
        }
    }
}

/// A page's content while it loads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Load<T> {
    Loading,
    Ready(T),
    /// The sentence to show, with Try again.
    Failed(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignInStep {
    Email,
    Code,
    Authenticator,
}

#[derive(Debug, Clone)]
pub struct SignInForm {
    pub step: SignInStep,
    pub email: String,
    pub code: String,
    pub temp_token: Option<String>,
    pub use_recovery: bool,
    pub busy: bool,
    pub error: Option<String>,
}

impl SignInForm {
    fn new() -> Self {
        Self {
            step: SignInStep::Email,
            email: String::new(),
            code: String::new(),
            temp_token: None,
            use_recovery: false,
            busy: false,
            error: None,
        }
    }

    pub fn email_ok(&self) -> bool {
        let email = self.email.trim();
        email.contains('@') && !email.contains(' ')
    }

    /// The code fields take digits only, six of them; a recovery code is
    /// free text.
    pub fn code_ok(&self) -> bool {
        if self.step == SignInStep::Authenticator && self.use_recovery {
            self.code.trim().len() >= 6
        } else {
            self.code.len() == 6
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ProfileForm {
    pub email: String,
    pub first_name: String,
    pub last_name: String,
    pub phone: String,
    pub country: String,
    /// The country was picked from the list (no suggestions then).
    pub country_picked: bool,
    pub saving: bool,
    pub saved: bool,
    pub error: Option<String>,
}

impl ProfileForm {
    fn from_profile(p: Profile) -> Self {
        Self {
            email: p.email,
            first_name: p.first_name,
            last_name: p.last_name,
            phone: p.phone_number,
            country: countries::shown(&p.country),
            country_picked: true,
            ..Self::default()
        }
    }

    pub fn suggestions(&self) -> Vec<String> {
        if self.country_picked {
            return Vec::new();
        }
        countries::matches(&self.country, 5)
    }

    pub fn country_ok(&self) -> bool {
        self.country.trim().is_empty() || countries::is_known(&self.country)
    }

    pub fn can_save(&self) -> bool {
        !self.saving
            && !self.first_name.trim().is_empty()
            && !self.last_name.trim().is_empty()
            && self.country_ok()
    }
}

#[derive(Debug, Clone, Default)]
pub struct DeleteForm {
    pub understood: bool,
    pub sending: bool,
    pub sent: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct EstatePage {
    pub load: Load<EstateOverview>,
    /// Our account number for the open vault, when it holds a key of ours.
    pub this_vault: Option<u32>,
    /// Talia: the open vault's network (decided 2026-12-01).
    pub network: Network,
    pub saving: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub enum Page {
    Profile(Load<ProfileForm>),
    Estate(EstatePage),
    Membership(MembershipPage),
    Support,
    Delete(DeleteForm),
    Elite,
    Limits(LimitsState),
    Owners(OwnersState),
}

impl Page {
    pub fn kind(&self) -> PageKind {
        match self {
            Self::Elite => PageKind::Elite,
            Self::Limits(_) => PageKind::Limits,
            Self::Owners(_) => PageKind::Owners,
            Self::Profile(_) => PageKind::Profile,
            Self::Estate(_) => PageKind::Estate,
            Self::Membership(_) => PageKind::Membership,
            Self::Support => PageKind::Support,
            Self::Delete(_) => PageKind::Delete,
        }
    }
}

/// Who is signed in, as last read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// The store was not read yet: the section draws nothing.
    Unknown,
    SignedOut,
    SignedIn(Who),
}

/// The account's part of the Settings panel.
pub struct Account {
    pub status: Status,
    /// "Your session has expired. Please log in again.", under the log-in
    /// row after the server refused the session.
    pub expired: bool,
    pub page: Option<Page>,
    pub sign_in: Option<SignInForm>,
    pub ask_log_out: bool,
    /// What Elite Services holds for this client, as last asked.
    pub elite: EliteInfo,
    /// The booking dialog over the page (the setup meeting, Support).
    pub booking: Option<BookingState>,
    /// A setup meeting booked here, until the backend reports it: its vault.
    pub just_booked: Option<(u64, DateTime<Utc>)>,
    /// A support meeting booked here.
    pub support_booked: Option<DateTime<Utc>>,
    /// The open vault as our records name it, when it holds a key of ours.
    pub local_vault: Option<LocalVault>,
}

impl Default for Account {
    fn default() -> Self {
        Self::new()
    }
}

fn run<T: Send + 'static>(
    future: impl std::future::Future<Output = T> + Send + 'static,
    event: impl Fn(T) -> Event + Send + 'static,
) -> Task<Message> {
    Task::perform(future, move |out| Message::TaliaAccount(event(out)))
}

fn with_client<T: Send + 'static, F>(
    call: impl FnOnce(Arc<Client>) -> F + Send + 'static,
    event: impl Fn(Result<T, AccountError>) -> Event + Send + 'static,
) -> Task<Message>
where
    F: std::future::Future<Output = Result<T, AccountError>> + Send + 'static,
{
    run(
        async move {
            match shared() {
                Some(client) => call(client).await,
                None => Err(AccountError::Unreachable),
            }
        },
        event,
    )
}

impl Account {
    pub fn new() -> Self {
        Self {
            status: Status::Unknown,
            expired: false,
            page: None,
            sign_in: None,
            ask_log_out: false,
            elite: EliteInfo::default(),
            booking: None,
            just_booked: None,
            support_booked: None,
            local_vault: None,
        }
    }

    pub fn signed_in(&self) -> Option<&Who> {
        match &self.status {
            Status::SignedIn(who) => Some(who),
            _ => None,
        }
    }

    /// Settings opened again: back to the list, and read the store.
    pub fn reload(&mut self) -> Task<Message> {
        self.page = None;
        self.sign_in = None;
        self.ask_log_out = false;
        self.booking = None;
        self.check()
    }

    /// Another Settings section opened.
    pub fn close_page(&mut self) {
        self.page = None;
        self.booking = None;
    }

    fn check(&self) -> Task<Message> {
        with_client(|c| async move { c.check().await }, Event::Checked)
    }

    /// The server no longer takes the session: back to the list, signed out,
    /// with the short note under the log-in row.
    fn expire(&mut self) {
        self.status = Status::SignedOut;
        self.expired = true;
        self.page = None;
        self.ask_log_out = false;
        self.booking = None;
        self.elite = EliteInfo::default();
    }

    /// An error for a page: a refused session signs out, anything else is
    /// the page's sentence.
    fn page_error(&mut self, error: AccountError, call: Call) -> Option<String> {
        if matches!(error, AccountError::Expired | AccountError::SignedOut) {
            self.expire();
            return None;
        }
        Some(error_message(&error, call))
    }

    fn load(&mut self, kind: PageKind, wallet: &Wallet, network: Network) -> Task<Message> {
        match kind {
            PageKind::Profile => {
                self.page = Some(Page::Profile(Load::Loading));
                with_client(|c| async move { api::profile(&c).await }, Event::Profile)
            }
            PageKind::Membership => {
                self.page = Some(Page::Membership(MembershipPage::new(Load::Loading)));
                with_client(
                    |c| async move { api::membership(&c).await },
                    Event::Membership,
                )
            }
            PageKind::Estate => {
                let ours = our_keys();
                let this_vault = estate::payload(
                    &wallet.main_descriptor,
                    network,
                    &wallet.keys_aliases,
                    &ours,
                )
                .vault_account;
                self.page = Some(Page::Estate(EstatePage {
                    load: Load::Loading,
                    this_vault,
                    network,
                    saving: false,
                    error: None,
                }));
                let overview = with_client(
                    |c| async move { api::estate_overview(&c).await },
                    Event::Estate,
                );
                // Our fingerprints tell our keys from the client's, for the
                // form and for which row is this vault's.
                Task::batch([overview, fetch_our_keys()])
            }
            PageKind::Support => {
                self.page = Some(Page::Support);
                Task::none()
            }
            PageKind::Delete => {
                self.page = Some(Page::Delete(DeleteForm::default()));
                Task::none()
            }
            PageKind::Elite | PageKind::Limits | PageKind::Owners => {
                self.load_elite(kind, wallet, network)
            }
        }
    }

    pub fn update_action(
        &mut self,
        action: Action,
        wallet: &Wallet,
        network: Network,
    ) -> Task<Message> {
        match action {
            Action::LogIn => {
                self.sign_in = Some(SignInForm::new());
                Task::none()
            }
            Action::Open(kind) => {
                if self.signed_in().is_none() {
                    return Task::none();
                }
                self.load(kind, wallet, network)
            }
            Action::Retry => match self.page.as_ref().map(Page::kind) {
                Some(kind) => self.load(kind, wallet, network),
                None => Task::none(),
            },
            Action::LogOut => {
                self.ask_log_out = true;
                Task::none()
            }
            Action::CloseDialog => {
                self.ask_log_out = false;
                Task::none()
            }
            Action::ConfirmLogOut => {
                self.ask_log_out = false;
                self.status = Status::SignedOut;
                self.expired = false;
                self.page = None;
                self.booking = None;
                self.elite = EliteInfo::default();
                run(
                    async {
                        if let Some(client) = shared() {
                            client.log_out().await;
                        }
                    },
                    |_| Event::LoggedOut,
                )
            }
            Action::SignIn(a) => self.update_sign_in(a),
            Action::Profile(a) => self.update_profile(a),
            Action::Delete(a) => self.update_delete(a),
            Action::Estate(a) => self.update_estate(a),
            Action::Elite(a) => self.update_elite(a),
            Action::Membership(a) => self.update_membership(a),
        }
    }

    fn update_sign_in(&mut self, action: SignInAction) -> Task<Message> {
        let Some(form) = self.sign_in.as_mut() else {
            return Task::none();
        };
        match action {
            SignInAction::Cancel => {
                self.sign_in = None;
                Task::none()
            }
            SignInAction::Email(email) => {
                if !form.busy {
                    form.email = email;
                    form.error = None;
                }
                Task::none()
            }
            SignInAction::Code(code) => {
                if form.busy {
                    return Task::none();
                }
                form.error = None;
                form.code = if form.step == SignInStep::Authenticator && form.use_recovery {
                    code.chars().take(32).collect()
                } else {
                    code.chars().filter(char::is_ascii_digit).take(6).collect()
                };
                // Six digits send themselves, as on the phone.
                if form.code_ok() && !form.use_recovery {
                    return self.update_sign_in(SignInAction::Continue);
                }
                Task::none()
            }
            SignInAction::UseRecovery(on) => {
                form.use_recovery = on;
                form.code.clear();
                form.error = None;
                Task::none()
            }
            SignInAction::Resend => {
                if form.busy {
                    return Task::none();
                }
                form.busy = true;
                form.error = None;
                form.code.clear();
                let email = form.email.trim().to_string();
                with_client(
                    move |c| async move { api::request_code(&c, &email).await },
                    Event::CodeSent,
                )
            }
            SignInAction::Continue => {
                if form.busy {
                    return Task::none();
                }
                let email = form.email.trim().to_string();
                match form.step {
                    SignInStep::Email => {
                        if !form.email_ok() {
                            return Task::none();
                        }
                        form.busy = true;
                        form.error = None;
                        with_client(
                            move |c| async move { api::request_code(&c, &email).await },
                            Event::CodeSent,
                        )
                    }
                    SignInStep::Code => {
                        if !form.code_ok() {
                            return Task::none();
                        }
                        form.busy = true;
                        let code = form.code.clone();
                        with_client(
                            move |c| async move { api::verify_code(&c, &email, &code).await },
                            Event::SignedIn,
                        )
                    }
                    SignInStep::Authenticator => {
                        if !form.code_ok() {
                            return Task::none();
                        }
                        form.busy = true;
                        let code = form.code.trim().to_string();
                        let token = form.temp_token.clone().unwrap_or_default();
                        if form.use_recovery {
                            with_client(
                                move |c| async move {
                                    api::verify_recovery_code(&c, &email, &token, &code).await
                                },
                                Event::SignedIn,
                            )
                        } else {
                            with_client(
                                move |c| async move {
                                    api::verify_authenticator(&c, &email, &token, &code).await
                                },
                                Event::SignedIn,
                            )
                        }
                    }
                }
            }
        }
    }

    fn update_profile(&mut self, action: ProfileAction) -> Task<Message> {
        let Some(Page::Profile(Load::Ready(form))) = self.page.as_mut() else {
            return Task::none();
        };
        if form.saving {
            return Task::none();
        }
        form.saved = false;
        match action {
            ProfileAction::FirstName(v) => form.first_name = v,
            ProfileAction::LastName(v) => form.last_name = v,
            ProfileAction::Phone(v) => form.phone = v,
            ProfileAction::Country(v) => {
                form.country = v;
                form.country_picked = false;
            }
            ProfileAction::PickCountry(v) => {
                form.country = v;
                form.country_picked = true;
            }
            ProfileAction::Save => {
                if !form.can_save() {
                    return Task::none();
                }
                form.saving = true;
                form.error = None;
                let first = form.first_name.trim().to_string();
                let last = form.last_name.trim().to_string();
                let phone = form.phone.trim().to_string();
                // The backend keeps the English name, whatever language it
                // was picked in.
                let country = countries::stored(&form.country).map(str::to_string);
                return run(
                    async move {
                        match shared() {
                            Some(c) => {
                                api::save_profile(&c, &first, &last, &phone, country.as_deref())
                                    .await
                            }
                            None => Err(SaveError::Name(AccountError::Unreachable)),
                        }
                    },
                    Event::ProfileSaved,
                );
            }
        }
        Task::none()
    }

    fn update_delete(&mut self, action: DeleteAction) -> Task<Message> {
        let Some(Page::Delete(form)) = self.page.as_mut() else {
            return Task::none();
        };
        match action {
            DeleteAction::Understood(on) => {
                if !form.sending {
                    form.understood = on;
                }
                Task::none()
            }
            DeleteAction::Send => {
                if !form.understood || form.sending {
                    return Task::none();
                }
                form.sending = true;
                form.error = None;
                with_client(
                    |c| async move { api::request_deletion(&c).await },
                    Event::DeletionRequested,
                )
            }
            DeleteAction::Done => {
                self.page = None;
                Task::none()
            }
        }
    }

    fn update_estate(&mut self, action: EstateAction) -> Task<Message> {
        let Some(Page::Estate(page)) = self.page.as_mut() else {
            return Task::none();
        };
        match action {
            EstateAction::Read(id, name) => {
                if page.saving {
                    return Task::none();
                }
                page.saving = true;
                page.error = None;
                let file_name = format!("{} - {}.pdf", t!("account-estate"), name);
                run(save_pdf(id, file_name), Event::EstateSaved)
            }
            EstateAction::Form(account) => {
                // Our keys must be known before the vault is described, or
                // they would travel as the client's.
                run(
                    async {
                        if !our_keys_known() {
                            crate::app::talia_cosign::fetch_cosigners().await;
                        }
                    },
                    move |_| Event::OpenForm(account),
                )
            }
        }
    }

    pub fn update_event(&mut self, event: Event) -> Task<Message> {
        match event {
            Event::Checked(res) => {
                match res {
                    Ok(Stored::SignedIn(who)) => {
                        self.status = Status::SignedIn(who);
                        return self.refresh_elite();
                    }
                    Ok(Stored::None) => {
                        if self.status != Status::SignedOut {
                            self.page = None;
                        }
                        self.status = Status::SignedOut;
                    }
                    Ok(Stored::Expired) => self.expire(),
                    // The store could not be read: signed out for now.
                    Err(_) => self.status = Status::SignedOut,
                }
                Task::none()
            }
            Event::CodeSent(res) => {
                if let Some(form) = self.sign_in.as_mut() {
                    form.busy = false;
                    match res {
                        Ok(()) => {
                            form.step = SignInStep::Code;
                            form.code.clear();
                        }
                        Err(e) => form.error = Some(error_message(&e, Call::RequestCode)),
                    }
                }
                Task::none()
            }
            Event::SignedIn(res) => {
                let Some(form) = self.sign_in.as_mut() else {
                    return Task::none();
                };
                form.busy = false;
                match res {
                    Ok(SignIn::Done(who)) => {
                        self.sign_in = None;
                        self.status = Status::SignedIn(who);
                        self.expired = false;
                        return self.refresh_elite();
                    }
                    Ok(SignIn::NeedsAuthenticator { temp_token }) => {
                        form.step = SignInStep::Authenticator;
                        form.temp_token = Some(temp_token);
                        form.code.clear();
                        form.use_recovery = false;
                    }
                    Err(e) => {
                        let call = match (form.step, form.use_recovery) {
                            (SignInStep::Authenticator, true) => Call::Recover,
                            (SignInStep::Authenticator, false) => Call::Verify,
                            _ => Call::Login,
                        };
                        form.error = Some(error_message(&e, call));
                        form.code.clear();
                    }
                }
                Task::none()
            }
            Event::LoggedOut => self.check(),
            Event::Profile(res) => {
                if !matches!(self.page, Some(Page::Profile(_))) {
                    return Task::none();
                }
                let next = match res {
                    Ok(profile) => Load::Ready(ProfileForm::from_profile(profile)),
                    Err(e) => match self.page_error(e, Call::LoadProfile) {
                        Some(message) => Load::Failed(message),
                        None => return Task::none(),
                    },
                };
                self.page = Some(Page::Profile(next));
                Task::none()
            }
            Event::ProfileSaved(res) => {
                let error = match res {
                    Ok(()) => None,
                    Err(SaveError::Name(e)) => Some((e, Call::SaveName)),
                    Err(SaveError::Details(e)) => Some((e, Call::SaveDetails)),
                };
                let message = match error {
                    Some((e, call)) => match self.page_error(e, call) {
                        Some(m) => Some(m),
                        None => return Task::none(),
                    },
                    None => None,
                };
                if let Some(Page::Profile(Load::Ready(form))) = self.page.as_mut() {
                    form.saving = false;
                    form.saved = message.is_none();
                    form.error = message;
                    if form.saved {
                        if let Status::SignedIn(who) = &mut self.status {
                            who.first_name = form.first_name.trim().to_string();
                            who.last_name = form.last_name.trim().to_string();
                        }
                    }
                }
                Task::none()
            }
            Event::DeletionRequested(res) => {
                let message = match res {
                    Ok(()) => None,
                    Err(e) => match self.page_error(e, Call::StartDeletion) {
                        Some(m) => Some(m),
                        None => return Task::none(),
                    },
                };
                if let Some(Page::Delete(form)) = self.page.as_mut() {
                    form.sending = false;
                    form.sent = message.is_none();
                    form.error = message;
                }
                Task::none()
            }
            Event::Membership(res) => {
                if !matches!(self.page, Some(Page::Membership(_))) {
                    return Task::none();
                }
                let next = match res {
                    Ok(plans) => Load::Ready(plans),
                    Err(e) => match self.page_error(e, Call::CheckPlan) {
                        Some(m) => Load::Failed(m),
                        None => return Task::none(),
                    },
                };
                if let Some(Page::Membership(page)) = self.page.as_mut() {
                    page.load = next;
                }
                Task::none()
            }
            Event::Estate(res) => {
                if !matches!(self.page, Some(Page::Estate(_))) {
                    return Task::none();
                }
                let next = match res {
                    Ok(overview) => Load::Ready(overview),
                    Err(e) => match self.page_error(e, Call::CheckEstate) {
                        Some(m) => Load::Failed(m),
                        None => return Task::none(),
                    },
                };
                if let Some(Page::Estate(page)) = self.page.as_mut() {
                    page.load = next;
                }
                Task::none()
            }
            Event::EstateSaved(res) => {
                let message = match res {
                    Ok(Some(path)) => {
                        if let Err(e) = open::that_detached(&path) {
                            tracing::warn!("Opening the Estate Plan: {e}");
                        }
                        None
                    }
                    // The save dialog was closed.
                    Ok(None) => None,
                    Err(PdfError::NotSaved) => Some(t!("account-error-save-file")),
                    Err(PdfError::Account(e)) => match self.page_error(e, Call::LoadEstate) {
                        Some(m) => Some(m),
                        None => return Task::none(),
                    },
                };
                if let Some(Page::Estate(page)) = self.page.as_mut() {
                    page.saving = false;
                    page.error = message;
                }
                Task::none()
            }
            // The Settings panel answers it with `refresh_this_vault`: it
            // holds the vault.
            Event::FormReady | Event::OpenForm(_) => Task::none(),
            Event::Elite(e) => self.update_elite_event(e),
            Event::Billing(e) => self.update_membership_event(e),
        }
    }

    /// Our keys arrived: which overview row is the open vault's.
    pub fn refresh_this_vault(&mut self, wallet: &Wallet, network: Network) {
        if let Some(Page::Estate(page)) = self.page.as_mut() {
            page.network = network;
            page.this_vault = estate::payload(
                &wallet.main_descriptor,
                network,
                &wallet.keys_aliases,
                &our_keys(),
            )
            .vault_account;
        }
    }
}

/// Our co-signer and Rescue Key fingerprints, as known in this run.
fn our_keys() -> estate::OurKeys {
    match crate::app::talia_cosign::our_keys() {
        Some((cosigners, rescue)) => estate::OurKeys {
            cosigners,
            rescue: rescue.unwrap_or_default(),
        },
        None => estate::OurKeys::default(),
    }
}

/// Both lists of our fingerprints are known in this run.
fn our_keys_known() -> bool {
    crate::app::talia_cosign::our_keys().is_some_and(|(_, rescue)| rescue.is_some())
}

/// Fetch our fingerprints when this run does not know them yet.
fn fetch_our_keys() -> Task<Message> {
    if our_keys_known() {
        return Task::none();
    }
    run(
        async {
            crate::app::talia_cosign::fetch_cosigners().await;
        },
        |_| Event::FormReady,
    )
}

/// The website's Estate Plan form, filled in from the open vault. Without
/// our fingerprints (offline) nothing of the vault travels: the app cannot
/// tell our keys from the client's then. A row of the list names its own
/// vault (`account`), and the website picks that vault (decided 2026-11-30).
pub fn form_url(wallet: &Wallet, network: Network, account: Option<estate::Row>) -> String {
    let payload = our_keys_known().then(|| {
        estate::payload(
            &wallet.main_descriptor,
            network,
            &wallet.keys_aliases,
            &our_keys(),
        )
    });
    match account {
        Some(account) => estate::vault_form_url(&site(), german(), account, payload.as_ref()),
        None => estate::form_url(&site(), german(), payload.as_ref()),
    }
}

/// The website's meeting booking page.
pub fn meeting_url() -> String {
    format!("{}{SCHEDULE_MEETING_PATH}", site())
}

async fn save_pdf(id: u64, file_name: String) -> Result<Option<PathBuf>, PdfError> {
    let client = shared().ok_or(PdfError::Account(AccountError::Unreachable))?;
    let bytes = api::estate_pdf(&client, id)
        .await
        .map_err(PdfError::Account)?;
    let Some(path) = crate::export::get_path(file_name, true).await else {
        return Ok(None);
    };
    tokio::fs::write(&path, bytes)
        .await
        .map_err(|_| PdfError::NotSaved)?;
    Ok(Some(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refused_session_closes_the_page_and_signs_out() {
        let mut account = Account::new();
        account.status = Status::SignedIn(Who::default());
        account.page = Some(Page::Membership(MembershipPage::new(Load::Loading)));
        let _ = account.update_event(Event::Membership(Err(AccountError::Expired)));
        assert_eq!(account.status, Status::SignedOut);
        assert!(account.expired);
        assert!(account.page.is_none());
    }

    #[test]
    fn offline_keeps_the_page_with_try_again() {
        let mut account = Account::new();
        account.status = Status::SignedIn(Who::default());
        account.page = Some(Page::Profile(Load::Loading));
        let _ = account.update_event(Event::Profile(Err(AccountError::Unreachable)));
        assert!(matches!(account.page, Some(Page::Profile(Load::Failed(_)))));
        assert!(matches!(account.status, Status::SignedIn(_)));
    }

    #[test]
    fn the_code_field_takes_six_digits() {
        let mut account = Account::new();
        account.sign_in = Some(SignInForm::new());
        let form = account.sign_in.as_mut().unwrap();
        form.step = SignInStep::Code;
        form.busy = true;
        let _ = account.update_sign_in(SignInAction::Code("12a3".into()));
        // Busy: nothing changes.
        assert_eq!(account.sign_in.as_ref().unwrap().code, "");
        account.sign_in.as_mut().unwrap().busy = false;
        let _ = account.update_sign_in(SignInAction::Code("12a3 4".into()));
        assert_eq!(account.sign_in.as_ref().unwrap().code, "1234");
    }

    #[test]
    fn a_two_factor_answer_moves_to_the_authenticator() {
        let mut account = Account::new();
        account.sign_in = Some(SignInForm::new());
        let _ = account.update_event(Event::SignedIn(Ok(SignIn::NeedsAuthenticator {
            temp_token: "t".into(),
        })));
        let form = account.sign_in.as_ref().unwrap();
        assert_eq!(form.step, SignInStep::Authenticator);
        assert_eq!(form.temp_token.as_deref(), Some("t"));
        let _ = account.update_event(Event::SignedIn(Ok(SignIn::Done(Who {
            email: "ada@example.com".into(),
            ..Who::default()
        }))));
        assert!(account.sign_in.is_none());
        assert!(account.signed_in().is_some());
    }

    #[test]
    fn sentences_keep_the_space_after_a_placeholder() {
        liana_i18n::set_locale(SupportedLocale::En);
        let line = t!("account-code-sent-to", email = "ada@example.com");
        assert_eq!(line, "We emailed a 6-digit code to ada@example.com.");
        assert!(!line.contains(['\u{2068}', '\u{2069}']));
    }

    #[test]
    fn statuses_read_with_their_call() {
        liana_i18n::set_locale(SupportedLocale::En);
        // Fluent sets a placeable between isolation marks.
        let plain = |s: String| s.replace(['\u{2068}', '\u{2069}'], "");
        assert_eq!(
            plain(error_message(&AccountError::Status(404), Call::LoadProfile)),
            "Could not load your profile (404)."
        );
        assert_eq!(
            error_message(&AccountError::Unreachable, Call::CheckPlan),
            "Could not reach 21st Capital. Check the connection and try again."
        );
    }
}
