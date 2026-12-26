//! Talia: signing in to Liana Connect for a vault that goes there from this
//! computer (decided 2026-12-26): with a sign-in kept on this computer, or
//! with the code Liana Connect sends by email.

use liana::{descriptors::LianaDescriptor, miniscript::bitcoin::Network};

use crate::{
    app::error::Error as AppError,
    daemon::DaemonError,
    dir::NetworkDirectory,
    services::connect::client::{
        auth::{AuthClient, AuthError},
        backend::{api, BackendClient},
        cache::{update_connect_cache, Account, ConnectCache, ConnectCacheError},
        get_service_config, BackendType,
    },
    t,
};

/// The vault, as its copy on Liana Connect is looked for.
#[derive(Debug, Clone)]
pub struct Sought {
    pub descriptor: LianaDescriptor,
    /// The copy the vault had, where it is known: an account may have two.
    pub wallet_id: Option<String>,
}

/// An account, and the vault's copy there if it has one.
#[derive(Debug, Clone)]
pub struct SignedIn {
    pub account: BackendClient,
    pub copy: Option<api::Wallet>,
}

/// A code is on its way to the email of `auth`.
#[derive(Debug, Clone)]
pub struct CodeSent {
    pub auth: AuthClient,
    url: String,
}

#[derive(Debug)]
pub enum Error {
    /// The sign-in kept here does not work any more: it takes a code.
    SessionOver,
    Failed(AppError),
}

impl From<AuthError> for Error {
    fn from(e: AuthError) -> Self {
        DaemonError::from(e).into()
    }
}

impl From<DaemonError> for Error {
    fn from(e: DaemonError) -> Self {
        Self::Failed(in_words(e))
    }
}

/// What went wrong with Liana Connect, in the words the page has for it.
pub fn in_words(e: DaemonError) -> AppError {
    match e {
        DaemonError::Http(None, _) | DaemonError::NoAnswer => no_answer(),
        e => e.into(),
    }
}

fn no_answer() -> AppError {
    AppError::Message(t!("connect-remote-servers-unresponsive"))
}

/// The emails of the sign-ins kept on this computer.
pub fn kept_accounts(network_dir: &NetworkDirectory) -> Vec<String> {
    ConnectCache::from_file(network_dir)
        .map(|cache| cache.accounts.into_iter().map(|a| a.email).collect())
        .unwrap_or_default()
}

async fn auth_client(email: String, network: Network) -> Result<(AuthClient, String), Error> {
    let backend = BackendType::LianaConnect;
    let config = get_service_config(network, backend).await.map_err(|e| {
        tracing::warn!("Asking Liana Connect where to sign in: {}", e);
        Error::Failed(no_answer())
    })?;
    let auth = AuthClient::new(
        config.auth_api_url,
        config.auth_api_public_key,
        email,
        backend.user_agent(),
    );
    Ok((auth, config.backend_api_url))
}

pub async fn with_kept_account(
    email: String,
    network: Network,
    network_dir: NetworkDirectory,
    vault: Sought,
) -> Result<SignedIn, Error> {
    let kept = Account::from_cache_by_email(&network_dir, &email)
        .ok()
        .flatten()
        .ok_or(Error::SessionOver)?;
    let (auth, url) = auth_client(email, network).await?;
    let mut tokens = kept.tokens;
    if tokens.is_expired() {
        tokens = update_connect_cache(&network_dir, &tokens, &auth, true, None)
            .await
            .map_err(|e| match e {
                ConnectCacheError::Updating(AuthError {
                    http_status: Some(400..=403),
                    ..
                }) => Error::SessionOver,
                ConnectCacheError::Updating(e) => e.into(),
                e => Error::Failed(AppError::Unexpected(e.to_string())),
            })?;
    }
    let account = BackendClient::connect(auth, url, tokens, network)
        .await
        .map_err(|e| match e {
            // The account was asked for with a sign-in it does not take.
            DaemonError::NoAnswer => Error::SessionOver,
            e => e.into(),
        })?;
    with_copy(account, vault).await
}

pub async fn send_code(email: String, network: Network) -> Result<CodeSent, Error> {
    let (auth, url) = auth_client(email, network).await?;
    auth.sign_in_otp().await?;
    Ok(CodeSent { auth, url })
}

pub async fn with_code(
    CodeSent { auth, url }: CodeSent,
    code: String,
    network: Network,
    vault: Sought,
) -> Result<SignedIn, Error> {
    let tokens = auth.verify_otp(&code).await.map_err(|e| {
        if matches!(e.http_status, Some(400..=403 | 422)) {
            Error::Failed(AppError::Message(t!("lianalite-token-expired")))
        } else {
            e.into()
        }
    })?;
    let account = BackendClient::connect(auth, url, tokens, network).await?;
    with_copy(account, vault).await
}

async fn with_copy(account: BackendClient, vault: Sought) -> Result<SignedIn, Error> {
    let copy = find_copy(&account, &vault.descriptor, vault.wallet_id.as_deref()).await?;
    Ok(SignedIn { account, copy })
}

/// The vault among those of the account, its own or shared with it: the copy
/// it had before, or else the first.
pub async fn find_copy(
    account: &BackendClient,
    descriptor: &LianaDescriptor,
    wallet_id: Option<&str>,
) -> Result<Option<api::Wallet>, DaemonError> {
    let mut copies: Vec<api::Wallet> = account
        .list_wallets()
        .await?
        .into_iter()
        .filter(|copy| copy.is_personal() && copy.descriptor == *descriptor)
        .collect();
    let known = copies
        .iter()
        .position(|copy| Some(copy.id.as_str()) == wallet_id)
        .unwrap_or(0);
    Ok((known < copies.len()).then(|| copies.swap_remove(known)))
}
