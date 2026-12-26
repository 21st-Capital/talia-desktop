//! Talia: "Liana Connect" in Settings > Server: the account a vault on this
//! computer goes to (decided 2026-12-26). A sign-in kept here is used as it is,
//! any other account signs in with the code from its email.

use iced::Task;
use liana::miniscript::bitcoin::Network;
use liana_ui::{component::form, widget::Element};

use crate::{
    app::{
        error::Error,
        message::Message,
        talia_server::{
            sign_in::{self, CodeSent, SignedIn, Sought},
            Left,
        },
        view::{
            settings::node::{connect_form, Confirm, ConnectPage},
            ConnectFormMessage,
        },
        wallet::Wallet,
    },
    dir::{LianaDirectory, NetworkDirectory},
};

const CODE_LENGTH: usize = 6;

#[derive(Debug)]
pub struct ConnectForm {
    network: Network,
    network_dir: NetworkDirectory,
    vault: Sought,
    /// The emails of the sign-ins kept on this computer.
    accounts: Vec<String>,
    /// The one of them that is picked, `None` for another email.
    account: Option<String>,
    email: form::Value<String>,
    step: Step,
}

#[derive(Debug)]
enum Step {
    Account,
    Code {
        sent: CodeSent,
        code: form::Value<String>,
    },
    SignedIn(Box<SignedIn>),
}

impl ConnectForm {
    /// It starts with the account the vault was on, where that is known.
    pub fn new(network: Network, datadir: &LianaDirectory, wallet: &Wallet) -> Self {
        let network_dir = datadir.network_directory(network);
        let left = Left::read(network_dir.lianad_data_directory(&wallet.id()).path());
        let accounts = sign_in::kept_accounts(&network_dir);
        let account = match &left {
            Some(left) => accounts.iter().find(|email| **email == left.email),
            None => accounts.first(),
        };
        Self {
            network,
            vault: Sought {
                descriptor: wallet.main_descriptor.clone(),
                wallet_id: left.as_ref().map(|left| left.wallet_id.clone()),
            },
            account: account.cloned(),
            accounts,
            email: form::Value {
                value: left.map(|left| left.email).unwrap_or_default(),
                valid: true,
                warning: None,
            },
            network_dir,
            step: Step::Account,
        }
    }

    /// Back to the start, the email kept.
    pub fn restart(&mut self) {
        self.step = Step::Account;
    }

    /// The request to Liana Connect this leads to, if any.
    pub fn edit(&mut self, message: ConnectFormMessage) -> Option<Task<Message>> {
        match (message, &mut self.step) {
            (ConnectFormMessage::Pick(account), Step::Account) => self.account = account,
            (ConnectFormMessage::EmailEdited(email), Step::Account) => {
                self.email.valid = email.is_empty() || is_email(&email);
                self.email.value = email;
            }
            (ConnectFormMessage::CodeEdited(typed), Step::Code { code, .. }) => {
                code.value = typed;
                code.valid = true;
                return self.confirm();
            }
            (ConnectFormMessage::ResendCode, Step::Code { code, .. }) => {
                *code = form::Value::default();
                return Some(self.send_code());
            }
            (ConnectFormMessage::ChangeEmail, _) => {
                self.account = None;
                self.restart();
            }
            (ConnectFormMessage::Submit, _) => return self.confirm(),
            _ => {}
        }
        None
    }

    fn can_confirm(&self) -> bool {
        match &self.step {
            Step::Account => self.account.is_some() || is_email(&self.email.value),
            Step::Code { code, .. } => code.value.len() == CODE_LENGTH,
            Step::SignedIn(_) => true,
        }
    }

    pub fn confirm(&mut self) -> Option<Task<Message>> {
        if !self.can_confirm() {
            return None;
        }
        let vault = self.vault.clone();
        let signed_in = |res: Result<_, _>| Message::ConnectSignedIn(res.map(Box::new));
        Some(match &self.step {
            Step::Account => match &self.account {
                Some(account) => Task::perform(
                    sign_in::with_kept_account(
                        account.clone(),
                        self.network,
                        self.network_dir.clone(),
                        vault,
                    ),
                    signed_in,
                ),
                None => self.send_code(),
            },
            Step::Code { sent, code } => Task::perform(
                sign_in::with_code(sent.clone(), code.value.clone(), self.network, vault),
                signed_in,
            ),
            Step::SignedIn(signed_in) => Task::done(Message::JoinConnect(signed_in.clone())),
        })
    }

    fn send_code(&self) -> Task<Message> {
        Task::perform(
            sign_in::send_code(self.email.value.clone(), self.network),
            Message::ConnectCodeSent,
        )
    }

    pub fn code_sent(&mut self, res: Result<CodeSent, sign_in::Error>) -> Result<(), Error> {
        match res {
            Ok(sent) => {
                self.step = Step::Code {
                    sent,
                    code: form::Value::default(),
                };
                Ok(())
            }
            Err(e) => Err(failed(e)),
        }
    }

    /// The vault goes to the copy it has on the account at once. An account
    /// without one is shown first: it may be another than the vault was on.
    pub fn signed_in(
        &mut self,
        res: Result<Box<SignedIn>, sign_in::Error>,
    ) -> Result<Option<Task<Message>>, Error> {
        match res {
            Ok(signed_in) => {
                let has_copy = signed_in.copy.is_some();
                self.step = Step::SignedIn(signed_in);
                Ok(has_copy.then(|| self.confirm()).flatten())
            }
            Err(sign_in::Error::SessionOver) => {
                if let Some(account) = self.account.take() {
                    self.email.value = account;
                    self.email.valid = true;
                }
                Ok(Some(self.send_code()))
            }
            Err(e) => Err(failed(e)),
        }
    }

    /// The button that goes on, and whether it can be pressed.
    pub fn next(&self) -> (Confirm, bool) {
        let confirm = match (&self.step, &self.account) {
            (Step::Account, None) => Confirm::SendCode,
            (Step::Code { .. }, _) => Confirm::SignIn,
            _ => Confirm::Save,
        };
        (confirm, self.can_confirm())
    }

    pub fn view(&self, processing: bool) -> Element<'_, ConnectFormMessage> {
        let page = match &self.step {
            Step::Account => ConnectPage::Account {
                accounts: &self.accounts,
                account: self.account.as_deref(),
                email: &self.email,
            },
            Step::Code { sent, code } => ConnectPage::Code {
                email: &sent.auth.email,
                code,
            },
            Step::SignedIn(signed_in) => ConnectPage::SignedIn {
                email: signed_in.account.user_email(),
                has_copy: signed_in.copy.is_some(),
            },
        };
        connect_form(page, processing)
    }
}

fn is_email(value: &str) -> bool {
    let options = email_address::Options::default().with_required_tld();
    email_address::EmailAddress::parse_with_options(value, options).is_ok()
}

fn failed(e: sign_in::Error) -> Error {
    match e {
        sign_in::Error::Failed(e) => e,
        sign_in::Error::SessionOver => Error::Unexpected("The sign-in is over.".to_string()),
    }
}
