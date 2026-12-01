use crate::installer::{
    decrypt::{Decrypt, DecryptModal},
    step::import_descriptor::ImportDescriptorModal,
    step::talia_scan::{Importer, ScanMessage, ScanWindow},
};
use std::str::FromStr;

use iced::Task;

use liana::{descriptors::LianaDescriptor, miniscript::bitcoin::Network};
use liana_ui::{component::form, widget::Element};
use lianad::config::BitcoinBackend;

use crate::{
    app::state::export::ExportModal,
    daemon::DaemonError,
    dir::NetworkDirectory,
    export::{ImportExportMessage, ImportExportType, Progress},
    hw::HardwareWallets,
    installer::{
        context::{self, Context, RemoteBackend},
        message::{self, Message},
        step::Step,
        view, Error,
    },
    services::connect::client::{
        self,
        auth::{AuthClient, AuthError},
        backend::{api, BackendClient},
        cache,
    },
    talia_servers,
};

pub struct ChooseBackend {
    network: Network,
    remote_backend_is_selected: bool,
    /// The public server found after "Use a public server", saved on Next.
    public_server: Option<String>,
    public_search: PublicSearch,
}

/// Where the search for a public server stands (decided 2026-11-30).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PublicSearch {
    Idle,
    Finding,
    NoneAnswered,
}

impl ChooseBackend {
    pub fn new(network: Network) -> Self {
        Self {
            network,
            remote_backend_is_selected: false,
            public_server: None,
            public_search: PublicSearch::Idle,
        }
    }

    /// Liana Connect serves Bitcoin and Signet only.
    fn offers_liana_connect(&self) -> bool {
        matches!(self.network, Network::Bitcoin | Network::Signet)
    }

    /// The "Use a public server" column: left out where Talia lists none.
    fn public_column(&self) -> view::PublicColumn {
        if !talia_servers::has_servers(self.network) {
            return view::PublicColumn::Hidden;
        }
        match self.public_search {
            PublicSearch::Idle => view::PublicColumn::Ready,
            PublicSearch::Finding => view::PublicColumn::Finding,
            PublicSearch::NoneAnswered => view::PublicColumn::NoneAnswered,
        }
    }
}

impl From<ChooseBackend> for Box<dyn Step> {
    fn from(s: ChooseBackend) -> Box<dyn Step> {
        Box::new(s)
    }
}
impl Step for ChooseBackend {
    fn skip(&self, _ctx: &Context) -> bool {
        !self.offers_liana_connect() && !talia_servers::has_servers(self.network)
    }
    fn update(&mut self, _hws: &mut HardwareWallets, message: Message) -> Task<Message> {
        let Message::SelectBackend(message) = message else {
            return Task::none();
        };
        match message {
            message::SelectBackend::ContinueWithLocalWallet(local_wallet) => {
                self.remote_backend_is_selected = !local_wallet;
                self.public_server = None;
                self.public_search = PublicSearch::Idle;
                Task::perform(async move {}, |_| Message::Next)
            }
            message::SelectBackend::UsePublicServer => {
                if self.public_search == PublicSearch::Finding {
                    return Task::none();
                }
                self.public_search = PublicSearch::Finding;
                Task::perform(talia_servers::find(self.network), |found| {
                    Message::SelectBackend(message::SelectBackend::PublicServerFound(found))
                })
            }
            message::SelectBackend::PublicServerFound(found) => {
                if self.public_search != PublicSearch::Finding {
                    return Task::none();
                }
                match found {
                    Some(server) => {
                        self.public_server = Some(server);
                        self.remote_backend_is_selected = false;
                        self.public_search = PublicSearch::Idle;
                        Task::perform(async move {}, |_| Message::Next)
                    }
                    None => {
                        self.public_search = PublicSearch::NoneAnswered;
                        Task::none()
                    }
                }
            }
            _ => Task::none(),
        }
    }

    /// Back on this page after leaving it mid-search: the answer went to
    /// another page, so the search starts again from the button.
    fn load_context(&mut self, _ctx: &Context) {
        if self.public_search == PublicSearch::Finding {
            self.public_search = PublicSearch::Idle;
        }
    }

    fn apply(&mut self, ctx: &mut Context) -> bool {
        if let Some(server) = &self.public_server {
            ctx.bitcoin_backend = Some(BitcoinBackend::Electrum(talia_servers::electrum_config(
                server,
            )));
            ctx.public_server = true;
            ctx.remote_backend = RemoteBackend::None;
            // A node the setup started before the user came back here is not needed.
            if let Some(bitcoind) = ctx.internal_bitcoind.take() {
                bitcoind.stop();
            }
            ctx.internal_bitcoind_config = None;
            ctx.bitcoind_is_external = true;
        } else if !self.remote_backend_is_selected {
            ctx.remote_backend = RemoteBackend::None;
        }
        true
    }

    /// If user clicks on previous to get back to the select backend, we revert the applied remote
    /// backend on the context.
    fn revert(&self, ctx: &mut Context) {
        ctx.remote_backend = if self.offers_liana_connect() {
            RemoteBackend::Undefined
        } else {
            RemoteBackend::None
        };
        if ctx.public_server {
            ctx.public_server = false;
            ctx.bitcoin_backend = None;
        }
    }

    fn view<'a>(
        &'a self,
        _hws: &'a HardwareWallets,
        progress: (usize, usize),
        network: Network,
        _email: Option<&'a str>,
    ) -> Element<'a, Message> {
        view::choose_backend(
            progress,
            network,
            self.offers_liana_connect(),
            self.public_column(),
        )
    }
}

#[allow(clippy::large_enum_variant)]
pub enum ConnectionStep {
    SelectAccount {
        selected_email: Option<String>,
    },
    EnterEmail {
        email: form::Value<String>,
    },
    EnterOtp {
        client: AuthClient,
        backend_api_url: String,
        email: String,
        otp: form::Value<String>,
    },
    Connected {
        email: String,
        remote_backend: context::RemoteBackend,
    },
}

pub struct RemoteBackendLogin {
    network: Network,
    network_dir: NetworkDirectory,
    connect_accounts: Vec<String>,
    processing: bool,
    step: ConnectionStep,
    connection_error: Option<Error>,
    auth_error: Option<view::AuthWarning>,
}

impl RemoteBackendLogin {
    pub fn new(network: Network, network_dir: NetworkDirectory) -> Self {
        Self {
            network,
            network_dir,
            connect_accounts: Vec::new(),
            step: ConnectionStep::EnterEmail {
                email: form::Value::default(),
            },
            connection_error: None,
            auth_error: None,
            processing: false,
        }
    }
}

impl From<RemoteBackendLogin> for Box<dyn Step> {
    fn from(s: RemoteBackendLogin) -> Box<dyn Step> {
        Box::new(s)
    }
}

impl Step for RemoteBackendLogin {
    fn skip(&self, ctx: &Context) -> bool {
        matches!(ctx.remote_backend, RemoteBackend::None)
            || (self.network != Network::Bitcoin && self.network != Network::Signet)
    }
    fn update(&mut self, _hws: &mut HardwareWallets, message: Message) -> Task<Message> {
        match &mut self.step {
            ConnectionStep::SelectAccount { selected_email } => match message {
                Message::SelectBackend(message::SelectBackend::ExistingConnectAccounts(
                    accounts,
                )) => {
                    self.connect_accounts = accounts;
                    if self.connect_accounts.is_empty() {
                        self.step = ConnectionStep::EnterEmail {
                            email: form::Value::default(),
                        };
                    }
                }
                Message::SelectBackend(message::SelectBackend::ConnectWithAnotherEmail) => {
                    if !self.processing {
                        self.step = ConnectionStep::EnterEmail {
                            email: form::Value::default(),
                        };
                    }
                }
                Message::SelectBackend(message::SelectBackend::SelectConnectAccount(email)) => {
                    *selected_email = Some(email.clone());
                    self.processing = true;
                    self.connection_error = None;
                    self.auth_error = None;
                    return Task::perform(
                        connect_with_existing_account(
                            email,
                            self.network,
                            self.network_dir.clone(),
                        ),
                        |msg| Message::SelectBackend(message::SelectBackend::Connected(msg)),
                    );
                }
                Message::SelectBackend(message::SelectBackend::Connected(res)) => {
                    self.processing = false;
                    match res {
                        Ok(remote_backend) => {
                            self.step = ConnectionStep::Connected {
                                email: remote_backend
                                    .user_email()
                                    .expect("Gui connected to Liana backend")
                                    .to_string(),
                                remote_backend,
                            };
                            return Task::perform(async move {}, |_| Message::Next);
                        }
                        Err(e) => {
                            if let Error::Auth(AuthError { http_status, .. }) = e {
                                if http_status == Some(403) {
                                    self.auth_error = Some(view::AuthWarning::TokenExpiredOrInvalid)
                                } else {
                                    self.connection_error = Some(e);
                                }
                            } else {
                                self.connection_error = Some(e);
                            }
                        }
                    }
                }
                _ => {}
            },
            ConnectionStep::EnterEmail { email } => match message {
                Message::SelectBackend(message::SelectBackend::EmailEdited(value)) => {
                    email.valid = value.is_empty()
                        || email_address::EmailAddress::parse_with_options(
                            &value,
                            email_address::Options::default().with_required_tld(),
                        )
                        .is_ok();
                    email.value = value;
                }
                Message::SelectBackend(message::SelectBackend::ExistingConnectAccounts(
                    accounts,
                )) => {
                    if !accounts.is_empty() && email.value.is_empty() {
                        self.step = ConnectionStep::SelectAccount {
                            selected_email: None,
                        };
                    }
                    self.connect_accounts = accounts;
                }
                Message::SelectBackend(message::SelectBackend::BackToConnectAccounts) => {
                    if !self.processing && !self.connect_accounts.is_empty() {
                        self.step = ConnectionStep::SelectAccount {
                            selected_email: None,
                        };
                    }
                }
                Message::SelectBackend(message::SelectBackend::RequestOTP) => {
                    if email.value.is_empty() {
                        email.valid = false;
                    } else if email.valid {
                        let email = email.value.clone();
                        let network = self.network;
                        self.processing = true;
                        self.connection_error = None;
                        self.auth_error = None;
                        return Task::perform(
                            async move {
                                let config = client::get_service_config(
                                    network,
                                    client::BackendType::LianaConnect,
                                )
                                .await
                                .map_err(|e| {
                                    if e.status() == Some(reqwest::StatusCode::NOT_FOUND) {
                                        Error::Unexpected(crate::t!(
                                            "connect-remote-servers-unresponsive"
                                        ))
                                    } else {
                                        Error::Unexpected(e.to_string())
                                    }
                                })?;
                                let client = AuthClient::new(
                                    config.auth_api_url,
                                    config.auth_api_public_key,
                                    email,
                                    client::BackendType::LianaConnect.user_agent(),
                                );
                                client.sign_in_otp().await?;
                                Ok((client, config.backend_api_url))
                            },
                            |res| Message::SelectBackend(message::SelectBackend::OTPRequested(res)),
                        );
                    }
                }
                Message::SelectBackend(message::SelectBackend::OTPRequested(res)) => {
                    self.processing = false;
                    match res {
                        Ok((client, backend_api_url)) => {
                            self.step = ConnectionStep::EnterOtp {
                                email: email.value.to_owned(),
                                otp: form::Value::default(),
                                client,
                                backend_api_url,
                            };
                        }
                        Err(e) => {
                            self.connection_error = Some(e);
                        }
                    }
                }
                Message::SelectBackend(message::SelectBackend::Connected(res)) => {
                    self.processing = false;
                    match res {
                        Ok(remote_backend) => {
                            self.step = ConnectionStep::Connected {
                                email: remote_backend
                                    .user_email()
                                    .expect("Gui connected to Liana backend")
                                    .to_string(),
                                remote_backend,
                            };
                            return Task::perform(async move {}, |_| Message::Next);
                        }
                        Err(e) => {
                            if let Error::Auth(AuthError { http_status, .. }) = e {
                                if http_status == Some(403) {
                                    self.auth_error = Some(view::AuthWarning::TokenExpiredOrInvalid)
                                } else {
                                    self.connection_error = Some(e);
                                }
                            } else {
                                self.connection_error = Some(e);
                            }
                        }
                    }
                }
                _ => {}
            },
            ConnectionStep::EnterOtp {
                client,
                email,
                otp,
                backend_api_url,
            } => match message {
                Message::SelectBackend(message::SelectBackend::EditEmail) => {
                    if !self.processing {
                        self.step = ConnectionStep::EnterEmail {
                            email: form::Value {
                                value: email.clone(),
                                warning: None,
                                valid: true,
                            },
                        };
                    }
                }
                Message::SelectBackend(message::SelectBackend::BackToConnectAccounts) => {
                    if !self.processing && !self.connect_accounts.is_empty() {
                        self.step = ConnectionStep::SelectAccount {
                            selected_email: None,
                        };
                    }
                }
                Message::SelectBackend(message::SelectBackend::RequestOTP) => {
                    *otp = form::Value::default();
                    let client = client.clone();
                    self.processing = true;
                    self.connection_error = None;
                    self.auth_error = None;
                    return Task::perform(
                        async move {
                            client.resend_otp().await?;
                            Ok(())
                        },
                        message::SelectBackend::OTPResent,
                    )
                    .map(Message::SelectBackend);
                }
                Message::SelectBackend(message::SelectBackend::OTPResent(res)) => {
                    self.processing = false;
                    if let Err(e) = res {
                        self.connection_error = Some(e);
                    }
                }
                Message::SelectBackend(message::SelectBackend::OTPEdited(value)) => {
                    otp.value = value.trim().to_string();
                    if otp.value.len() == 6 {
                        let client = client.clone();
                        let otp = otp.value.clone();
                        let backend_api_url = backend_api_url.clone();
                        self.processing = true;
                        self.connection_error = None;
                        self.auth_error = None;
                        let network = self.network;
                        return Task::perform(
                            async move { connect(client, otp, backend_api_url, network).await },
                            message::SelectBackend::Connected,
                        )
                        .map(Message::SelectBackend);
                    }
                }
                Message::SelectBackend(message::SelectBackend::Connected(res)) => {
                    self.processing = false;
                    match res {
                        Ok(remote_backend) => {
                            self.step = ConnectionStep::Connected {
                                email: email.clone(),
                                remote_backend,
                            };
                            return Task::perform(async move {}, |_| Message::Next);
                        }
                        Err(e) => {
                            if let Error::Auth(AuthError { http_status, .. }) = e {
                                if http_status == Some(403) {
                                    self.auth_error = Some(view::AuthWarning::TokenExpiredOrInvalid)
                                } else {
                                    self.connection_error = Some(e);
                                }
                            } else {
                                self.connection_error = Some(e);
                            }
                        }
                    }
                }
                _ => {}
            },
            ConnectionStep::Connected { .. } => match message {
                Message::SelectBackend(message::SelectBackend::EditEmail) => {
                    if !self.processing {
                        self.step = ConnectionStep::EnterEmail {
                            email: form::Value::default(),
                        }
                    }
                }
                Message::SelectBackend(message::SelectBackend::BackToConnectAccounts) => {
                    if !self.processing && !self.connect_accounts.is_empty() {
                        self.step = ConnectionStep::SelectAccount {
                            selected_email: None,
                        };
                    }
                }
                _ => {}
            },
        }

        Task::none()
    }

    fn load(&self) -> Task<Message> {
        if let Ok(cache) = cache::ConnectCache::from_file(&self.network_dir) {
            Task::perform(
                async move {
                    cache
                        .accounts
                        .into_iter()
                        .map(|a| a.email)
                        .collect::<Vec<String>>()
                },
                |accounts| {
                    Message::SelectBackend(message::SelectBackend::ExistingConnectAccounts(
                        accounts,
                    ))
                },
            )
        } else {
            Task::none()
        }
    }

    fn apply(&mut self, ctx: &mut Context) -> bool {
        if let ConnectionStep::Connected { remote_backend, .. } = &self.step {
            ctx.remote_backend = remote_backend.clone();
        } else {
            ctx.remote_backend = RemoteBackend::None;
        }

        true
    }

    /// If user clicks on previous to get back to the select backend, we revert the applied remote
    /// backend on the context.
    fn revert(&self, ctx: &mut Context) {
        ctx.remote_backend = RemoteBackend::Undefined;
    }

    fn view<'a>(
        &'a self,
        _hws: &'a HardwareWallets,
        progress: (usize, usize),
        network: Network,
        _email: Option<&'a str>,
    ) -> Element<'a, Message> {
        match &self.step {
            ConnectionStep::SelectAccount { selected_email } => {
                view::connection_step_select_account(
                    progress,
                    network,
                    &self.connect_accounts,
                    self.processing,
                    selected_email.as_deref(),
                    self.connection_error.as_ref(),
                    self.auth_error,
                )
            }
            ConnectionStep::EnterEmail { email } => view::connection_step_enter_email(
                progress,
                network,
                email,
                self.processing,
                self.connection_error.as_ref(),
                self.auth_error,
                !self.connect_accounts.is_empty(),
            ),
            ConnectionStep::EnterOtp { email, otp, .. } => view::connection_step_enter_otp(
                progress,
                network,
                email,
                otp,
                self.processing,
                self.connection_error.as_ref(),
                self.auth_error,
                !self.connect_accounts.is_empty(),
            ),
            ConnectionStep::Connected { email, .. } => view::connection_step_connected(
                progress,
                network,
                email,
                self.processing,
                self.connection_error.as_ref(),
                self.auth_error,
                !self.connect_accounts.is_empty(),
            ),
        }
    }
}

pub async fn connect_with_existing_account(
    email: String,
    network: Network,
    network_dir: NetworkDirectory,
) -> Result<context::RemoteBackend, Error> {
    let config = client::get_service_config(network, client::BackendType::LianaConnect)
        .await
        .map_err(|e| {
            if e.status() == Some(reqwest::StatusCode::NOT_FOUND) {
                Error::Unexpected(crate::t!("connect-remote-servers-unresponsive"))
            } else {
                Error::Unexpected(e.to_string())
            }
        })?;

    let client = AuthClient::new(
        config.auth_api_url,
        config.auth_api_public_key,
        email,
        client::BackendType::LianaConnect.user_agent(),
    );

    let mut tokens = cache::Account::from_cache_by_email(&network_dir, &client.email)
        .map_err(|_| Error::Unexpected(crate::t!("connect-account-missing-from-cache")))?
        .ok_or(Error::Unexpected(crate::t!(
            "connect-account-missing-from-cache"
        )))?
        .tokens;

    if tokens.is_expired() {
        // BackendClient::connect runs right after this, so we don't yet know
        // the user_id from the JWT. `upsert_credential` preserves whatever
        // user_id the existing row already carries.
        tokens = cache::update_connect_cache(&network_dir, &tokens, &client, true, None)
            .await
            .map_err(|e| Error::Unexpected(crate::t!("connect-cache-update-failed", error = e)))?;
    }

    let client = BackendClient::connect(client, config.backend_api_url, tokens, network).await?;
    Ok(RemoteBackend::WithoutWallet(client))
}

pub async fn connect(
    auth: AuthClient,
    token: String,
    backend_api_url: String,
    network: Network,
) -> Result<context::RemoteBackend, Error> {
    let access = auth.verify_otp(token.trim_end()).await?;
    let client = BackendClient::connect(auth, backend_api_url, access.clone(), network).await?;
    Ok(RemoteBackend::WithoutWallet(client))
}

pub struct ImportRemoteWallet {
    network: Network,
    invitation_token: form::Value<String>,
    invitation: Option<api::WalletInvitation>,
    options_expanded: bool,
    active_option: Option<message::ImportWalletOption>,
    imported_descriptor: form::Value<String>,
    descriptor: Option<LianaDescriptor>,
    error: Option<String>,
    backend: context::RemoteBackend,
    wallets: Vec<api::Wallet>,
    modal: ImportDescriptorModal,
    // wallet alias is stored here to be applied to context
    // and be modified in a following step
    wallet_alias: Option<String>,
    /// Talia: the chosen vault's saved name on the backend (decided
    /// 2026-12-01).
    wallet_name: Option<String>,
    /// Talia Desktop: the camera window reading a vault's QR code.
    scan: Option<ScanWindow>,
}

impl ImportRemoteWallet {
    pub fn new(network: Network) -> Self {
        Self {
            network,
            invitation_token: form::Value::default(),
            invitation: None,
            options_expanded: false,
            active_option: None,
            imported_descriptor: form::Value::default(),
            descriptor: None,
            error: None,
            backend: context::RemoteBackend::Undefined,
            wallets: Vec::new(),
            modal: ImportDescriptorModal::None,
            wallet_alias: None,
            wallet_name: None,
            scan: None,
        }
    }
}

impl Step for ImportRemoteWallet {
    fn skip(&self, ctx: &Context) -> bool {
        matches!(
            ctx.remote_backend,
            RemoteBackend::Undefined | RemoteBackend::None
        )
    }
    fn load_context(&mut self, ctx: &Context) {
        self.backend = ctx.remote_backend.clone();
    }
    fn load(&self) -> Task<Message> {
        let backend = self.backend.clone();
        Task::perform(
            async move {
                let wallets = match backend {
                    context::RemoteBackend::WithoutWallet(backend) => {
                        backend.list_wallets().await?
                    }
                    context::RemoteBackend::WithWallet(backend) => {
                        backend.inner_client().list_wallets().await?
                    }
                    _ => unreachable!("Step must be skipped otherwise"),
                };

                let wallets = wallets
                    .into_iter()
                    .filter(|w| w.is_personal())
                    .collect::<Vec<_>>();

                Ok(wallets)
            },
            |res| Message::ImportRemoteWallet(message::ImportRemoteWallet::RemoteWallets(res)),
        )
    }
    // form value is set as valid each time it is edited.
    // Verification of the values is happening when the user click on Next button.
    fn update(&mut self, hws: &mut HardwareWallets, message: Message) -> Task<Message> {
        match message {
            Message::TaliaScan(ScanMessage::Open) => {
                if self.scan.is_none() {
                    self.error = None;
                    let (scan, task) = ScanWindow::open(Importer::Descriptor);
                    self.scan = Some(scan);
                    return task;
                }
            }
            Message::TaliaScan(msg) => {
                if let Some(scan) = self.scan.as_mut() {
                    let (task, open) = scan.update(msg, self.network);
                    if !open {
                        self.scan = None;
                    }
                    return task;
                }
            }
            Message::ImportRemoteWallet(message::ImportRemoteWallet::ToggleOptions(expanded)) => {
                self.options_expanded = expanded;
            }
            Message::ImportRemoteWallet(message::ImportRemoteWallet::ToggleOption(option)) => {
                self.active_option = (self.active_option != Some(option)).then_some(option);
            }
            Message::ImportRemoteWallet(message::ImportRemoteWallet::ImportDescriptorFromFile) => {
                let modal =
                    ExportModal::new(None, ImportExportType::ImportDescriptor(self.network));
                let launch = modal.launch(false);
                self.modal = ImportDescriptorModal::Export(modal);
                return launch;
            }
            Message::ImportExport(ImportExportMessage::Path(p)) => {
                if self.modal.is_some() {
                    return self
                        .modal
                        .update(Message::ImportExport(ImportExportMessage::Path(p)));
                }
            }
            Message::ImportExport(ImportExportMessage::Close) => {
                self.modal = ImportDescriptorModal::None
            }
            Message::ImportExport(ImportExportMessage::Progress(Progress::EncryptedFile(
                bytes,
            ))) => {
                self.modal = ImportDescriptorModal::Decrypt(DecryptModal::new(bytes, self.network));
            }
            Message::ImportExport(ImportExportMessage::Progress(Progress::Descriptor(desc))) => {
                self.imported_descriptor.value = desc.to_string();
                self.modal = ImportDescriptorModal::None;
                return Task::done(Message::ImportRemoteWallet(
                    message::ImportRemoteWallet::ConfirmDescriptor,
                ));
            }
            Message::ImportExport(m) => return self.modal.update(Message::ImportExport(m)),
            Message::HardwareWalletUpdate => {
                if let ImportDescriptorModal::Decrypt(modal) = &mut self.modal {
                    return modal.update_devices(hws).unwrap_or(Task::none());
                }
            }
            Message::Decrypt(Decrypt::Close) => {
                if matches!(self.modal, ImportDescriptorModal::Decrypt(_)) {
                    self.modal = ImportDescriptorModal::None;
                }
            }
            Message::Decrypt(Decrypt::Backup(mut backup))
                if matches!(self.modal, ImportDescriptorModal::Decrypt(_)) =>
            {
                let descriptor = backup.accounts.first().map(|acc| acc.descriptor.clone());
                if let Some(desc) = descriptor {
                    let network_matches = if self.network == Network::Bitcoin {
                        backup.network == Network::Bitcoin
                    } else {
                        backup.network != Network::Bitcoin
                    };
                    if network_matches {
                        // NOTE: we need to overwrite w/ correct network for testnets
                        // as non Mainnet keys / descriptor are parsed as Signet
                        backup.network = self.network;

                        // NOTE: a check that the descriptor is a valid LianaDescriptor have
                        // already been processed at backup import.
                        self.descriptor = LianaDescriptor::from_str(&desc).ok();
                        self.imported_descriptor.value = desc;
                        self.modal = ImportDescriptorModal::None;
                        return Task::perform(async {}, |_| Message::Next);
                    } else {
                        self.modal = ImportDescriptorModal::None;
                        self.error = Some(crate::t!("installer-backup-network-mismatch"));
                    }
                } else {
                    self.modal = ImportDescriptorModal::None;
                    self.error = Some(crate::t!("installer-backup-descriptor-missing"));
                }
            }
            Message::Decrypt(m) => {
                if let ImportDescriptorModal::Decrypt(modal) = &mut self.modal {
                    return modal.update(m);
                }
            }
            Message::ImportRemoteWallet(message::ImportRemoteWallet::ImportDescriptor(desc)) => {
                self.imported_descriptor.value = desc;
                if !self.imported_descriptor.value.is_empty() {
                    if let Ok(desc) = LianaDescriptor::from_str(&self.imported_descriptor.value) {
                        if self.network == Network::Bitcoin {
                            self.imported_descriptor.valid = desc.all_xpubs_net_is(self.network);
                        } else {
                            self.imported_descriptor.valid =
                                desc.all_xpubs_net_is(Network::Testnet);
                        }
                    } else {
                        self.imported_descriptor.valid = false;
                    }
                } else {
                    self.imported_descriptor.valid = false;
                }
            }
            Message::ImportRemoteWallet(message::ImportRemoteWallet::ConfirmDescriptor) => {
                if let Ok(desc) = LianaDescriptor::from_str(&self.imported_descriptor.value) {
                    if self.network == Network::Bitcoin {
                        self.imported_descriptor.valid = desc.all_xpubs_net_is(self.network);
                    } else {
                        self.imported_descriptor.valid = desc.all_xpubs_net_is(Network::Testnet);
                    }
                    if self.imported_descriptor.valid {
                        if let context::RemoteBackend::WithWallet(backend) = self.backend.clone() {
                            self.backend =
                                context::RemoteBackend::WithoutWallet(backend.into_inner());
                        }
                        self.descriptor = Some(desc);
                        return Task::perform(async {}, |_| Message::Next);
                    }
                } else {
                    self.imported_descriptor.valid = false;
                }
            }
            Message::ImportRemoteWallet(message::ImportRemoteWallet::RemoteWallets(res)) => {
                match res {
                    Ok(wallets) => self.wallets = wallets,
                    Err(e) => self.error = Some(e.to_string()),
                }
            }
            Message::ImportRemoteWallet(message::ImportRemoteWallet::ImportInvitationToken(
                token,
            )) => {
                self.invitation_token.value = token;
            }
            Message::ImportRemoteWallet(message::ImportRemoteWallet::FetchInvitation) => {
                let backend = match self.backend.clone() {
                    context::RemoteBackend::WithoutWallet(b) => b,
                    context::RemoteBackend::WithWallet(b) => b.into_inner(),
                    _ => unreachable!("Must be a remote backend at this point"),
                };
                let token = self.invitation_token.value.clone();
                self.error = None;
                return Task::perform(
                    async move {
                        let invitation = backend.get_wallet_invitation(&token).await?;
                        Ok(invitation)
                    },
                    |res| {
                        Message::ImportRemoteWallet(message::ImportRemoteWallet::InvitationFetched(
                            res,
                        ))
                    },
                );
            }
            Message::ImportRemoteWallet(message::ImportRemoteWallet::InvitationFetched(res)) => {
                match res {
                    Err(_) => self.invitation_token.valid = false,
                    Ok(invitation) => self.invitation = Some(invitation),
                }
            }
            Message::ImportRemoteWallet(message::ImportRemoteWallet::AcceptInvitation) => {
                let backend = match self.backend.clone() {
                    context::RemoteBackend::WithoutWallet(b) => b,
                    context::RemoteBackend::WithWallet(b) => b.into_inner(),
                    _ => unreachable!("Must be a remote backend defined"),
                };
                let invitation = self.invitation.clone().expect("Invitation was fetched");
                self.error = None;
                return Task::perform(
                    async move {
                        backend.accept_wallet_invitation(&invitation.id).await?;
                        let wallets = backend.list_wallets().await?;
                        wallets
                            .into_iter()
                            .find(|w| w.id == invitation.wallet_id)
                            .ok_or(
                                DaemonError::Unexpected(crate::t!(
                                    "installer-accepted-wallet-not-found"
                                ))
                                .into(),
                            )
                    },
                    |res| {
                        Message::ImportRemoteWallet(
                            message::ImportRemoteWallet::InvitationAccepted(res),
                        )
                    },
                );
            }
            Message::ImportRemoteWallet(message::ImportRemoteWallet::InvitationAccepted(res)) => {
                match res {
                    Err(e) => self.error = Some(e.to_string()),
                    Ok(wallet) => {
                        self.invitation = None;
                        self.invitation_token = form::Value::default();
                        self.wallets.push(wallet);
                    }
                }
            }
            Message::Select(i) => {
                if let Some(wallet) = self.wallets.get(i).cloned() {
                    self.wallet_alias = wallet.metadata.wallet_alias.clone();
                    self.wallet_name = Some(wallet.name.clone());
                    self.backend = match self.backend.clone() {
                        context::RemoteBackend::WithoutWallet(backend) => {
                            context::RemoteBackend::WithWallet(
                                backend.connect_wallet(wallet.clone()).0,
                            )
                        }
                        context::RemoteBackend::WithWallet(backend) => {
                            context::RemoteBackend::WithWallet(
                                backend.into_inner().connect_wallet(wallet.clone()).0,
                            )
                        }
                        context::RemoteBackend::None => context::RemoteBackend::None,
                        context::RemoteBackend::Undefined => context::RemoteBackend::Undefined,
                    };
                    // ensure that no descriptor is imported.
                    self.imported_descriptor = form::Value::default();
                    self.descriptor = Some(wallet.descriptor);
                    return Task::perform(async {}, |_| Message::Next);
                }
            }
            _ => {}
        }

        Task::none()
    }

    fn subscription(&self, hws: &HardwareWallets) -> iced::Subscription<Message> {
        match &self.scan {
            Some(scan) => {
                iced::Subscription::batch([self.modal.subscriptions(hws), scan.subscription()])
            }
            None => self.modal.subscriptions(hws),
        }
    }

    fn apply(&mut self, ctx: &mut Context) -> bool {
        // Set to true in order to force the registration process to be shown to user.
        ctx.hw_is_used = true;
        ctx.descriptor.clone_from(&self.descriptor);
        ctx.remote_backend.clone_from(&self.backend);
        ctx.remote_wallet_name.clone_from(&self.wallet_name);

        if let Some(alias) = &self.wallet_alias {
            ctx.wallet_alias = alias.clone();
        }

        true
    }

    fn view<'a>(
        &'a self,
        _hws: &'a HardwareWallets,
        progress: (usize, usize),
        network: Network,
        email: Option<&'a str>,
    ) -> Element<'a, Message> {
        let content = view::import_wallet_or_descriptor(
            progress,
            network,
            email,
            &self.invitation_token,
            self.invitation
                .as_ref()
                .map(|invit| invit.wallet_name.as_str()),
            &self.imported_descriptor,
            self.error.as_ref(),
            self.options_expanded,
            self.active_option,
            self.wallets
                .iter()
                .map(|w| (&w.name, w.metadata.wallet_alias.as_ref()))
                .collect(),
        );
        let content = self.modal.view(content);
        match &self.scan {
            Some(scan) => scan.view(content),
            None => content,
        }
    }
}

impl From<ImportRemoteWallet> for Box<dyn Step> {
    fn from(s: ImportRemoteWallet) -> Box<dyn Step> {
        Box::new(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        dir::LianaDirectory,
        installer::step::{DefineNode, InternalBitcoindStep, SelectBitcoindTypeStep},
        talia_servers::{BITCOIN_SERVERS, TESTNET4_SERVERS},
    };

    fn dir() -> LianaDirectory {
        LianaDirectory::new(std::env::temp_dir().join("talia-public-server-test"))
    }

    fn context(network: Network) -> Context {
        Context::new(network, dir(), RemoteBackend::Undefined)
    }

    fn select(step: &mut ChooseBackend, msg: message::SelectBackend) {
        let mut hws = HardwareWallets::new(dir(), step.network);
        let _ = step.update(&mut hws, Message::SelectBackend(msg));
    }

    #[test]
    fn the_choice_and_its_columns_per_network() {
        for (network, shown, connect, public) in [
            (Network::Bitcoin, true, true, view::PublicColumn::Ready),
            (Network::Testnet4, true, false, view::PublicColumn::Ready),
            (Network::Signet, true, true, view::PublicColumn::Hidden),
            (Network::Regtest, false, false, view::PublicColumn::Hidden),
            (Network::Testnet, false, false, view::PublicColumn::Hidden),
        ] {
            let step = ChooseBackend::new(network);
            assert_eq!(!step.skip(&context(network)), shown, "{network}");
            assert_eq!(step.offers_liana_connect(), connect, "{network}");
            assert_eq!(step.public_column(), public, "{network}");
        }
    }

    #[test]
    fn a_found_server_is_saved_checked_and_skips_the_node_steps() {
        for (network, server) in [
            (Network::Bitcoin, BITCOIN_SERVERS[1]),
            (Network::Testnet4, TESTNET4_SERVERS[0]),
        ] {
            let mut step = ChooseBackend::new(network);
            select(&mut step, message::SelectBackend::UsePublicServer);
            assert_eq!(step.public_column(), view::PublicColumn::Finding);
            select(
                &mut step,
                message::SelectBackend::PublicServerFound(Some(server.to_string())),
            );
            assert_eq!(step.public_column(), view::PublicColumn::Ready);

            let mut ctx = context(network);
            assert!(step.apply(&mut ctx));
            assert!(ctx.public_server);
            assert!(ctx.remote_backend.is_none());
            match &ctx.bitcoin_backend {
                Some(BitcoinBackend::Electrum(cfg)) => {
                    assert_eq!(cfg.addr, server);
                    assert!(cfg.validate_domain);
                }
                other => panic!("an Electrum backend, not {:?}", other),
            }
            assert!(SelectBitcoindTypeStep::new().skip(&ctx));
            assert!(InternalBitcoindStep::new(&dir()).skip(&ctx));
            assert!(DefineNode::default().skip(&ctx));

            // Back on this page, nothing of the public server is left.
            step.revert(&mut ctx);
            assert!(!ctx.public_server);
            assert!(ctx.bitcoin_backend.is_none());
            assert!(!SelectBitcoindTypeStep::new().skip(&ctx));
        }
    }

    #[test]
    fn none_answering_says_so_and_saves_nothing() {
        let mut step = ChooseBackend::new(Network::Bitcoin);
        select(&mut step, message::SelectBackend::UsePublicServer);
        select(&mut step, message::SelectBackend::PublicServerFound(None));
        assert_eq!(step.public_column(), view::PublicColumn::NoneAnswered);
        liana_i18n::set_locale(liana_i18n::SupportedLocale::En);
        assert_eq!(
            crate::t!("installer-public-server-none-answered"),
            "No public server answered. Try again, or choose another way to connect."
        );

        // The other options stay open: the own node goes on without a server.
        select(
            &mut step,
            message::SelectBackend::ContinueWithLocalWallet(true),
        );
        let mut ctx = context(Network::Bitcoin);
        assert!(step.apply(&mut ctx));
        assert!(!ctx.public_server);
        assert!(ctx.bitcoin_backend.is_none());
        assert!(ctx.remote_backend.is_none());

        // An answer arriving after another choice changes nothing.
        select(
            &mut step,
            message::SelectBackend::PublicServerFound(Some(BITCOIN_SERVERS[0].to_string())),
        );
        assert!(step.public_server.is_none());
    }

    #[test]
    fn the_other_choices_stay_open_while_searching() {
        let mut step = ChooseBackend::new(Network::Bitcoin);
        select(&mut step, message::SelectBackend::UsePublicServer);
        select(
            &mut step,
            message::SelectBackend::ContinueWithLocalWallet(false),
        );
        assert!(step.remote_backend_is_selected);
        assert_eq!(step.public_column(), view::PublicColumn::Ready);

        // Leaving mid-search and coming back starts the search over.
        select(&mut step, message::SelectBackend::UsePublicServer);
        step.load_context(&context(Network::Bitcoin));
        assert_eq!(step.public_column(), view::PublicColumn::Ready);
    }

    #[test]
    fn testnet4_goes_back_to_no_remote_backend() {
        let step = ChooseBackend::new(Network::Testnet4);
        let mut ctx = Context::new(Network::Testnet4, dir(), RemoteBackend::None);
        step.revert(&mut ctx);
        assert!(ctx.remote_backend.is_none());
    }
}
