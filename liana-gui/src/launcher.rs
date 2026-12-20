use iced::{
    alignment::Horizontal,
    widget::{checkbox, column, row},
    Alignment, Length, Subscription, Task,
};

use liana::miniscript::bitcoin::Network;
use liana_i18n::{self as i18n, SupportedLocale};
use liana_ui::{
    component::{
        badge::Tile,
        button::{btn_remove, EntryWidth, ENTRY_DELETE_GAP, ENTRY_DELETE_SLOT},
        card, dialog,
        installer::{self as installer_layout, network_display_name},
        list, notification,
        text::{new, short_email, truncate},
    },
    spacing::VSpacing,
    theme,
    widget::{modal::Modal, Column, Container, Element},
};
use lianad::config::ConfigError;
use tokio::runtime::Handle;

use crate::{
    app::{
        self,
        settings::{self, AuthConfig, WalletId, WalletSettings},
    },
    delete::{delete_wallet, DeleteError},
    dir::{LianaDirectory, NetworkDirectory},
    installer::UserFlow,
    services::connect::{
        client::{auth::AuthClient, backend::UserRole, get_service_config, BackendType},
        login::{connect_with_credentials, BackendState},
    },
    t,
};

const NETWORKS: [Network; 5] = [
    Network::Bitcoin,
    Network::Testnet,
    Network::Testnet4,
    Network::Signet,
    Network::Regtest,
];

#[derive(Debug, Clone)]
pub enum State {
    Unchecked,
    Wallets {
        wallets: Vec<WalletSettings>,
        add_wallet: bool,
    },
    NoWallet,
}

pub struct Launcher {
    state: State,
    displayed_networks: Vec<Network>,
    network: Network,
    pub datadir_path: LianaDirectory,
    error: Option<String>,
    delete_wallet_modal: Option<DeleteWalletModal>,
    backend_type: BackendType,
}

impl Launcher {
    pub fn new(
        datadir_path: LianaDirectory,
        network: Option<Network>,
        backend_type: BackendType,
    ) -> (Self, Task<Message>) {
        let network = network.unwrap_or(
            NETWORKS
                .iter()
                .find(|net| has_existing_wallet(&datadir_path, **net))
                .cloned()
                .unwrap_or(Network::Bitcoin),
        );
        let network_dir = datadir_path.network_directory(network);
        (
            Self {
                state: State::Unchecked,
                displayed_networks: displayed_networks(&datadir_path),
                network,
                datadir_path: datadir_path.clone(),
                error: None,
                delete_wallet_modal: None,
                backend_type,
            },
            Task::perform(check_network_datadir(network_dir), Message::Checked),
        )
    }

    pub fn reload(&self) -> Task<Message> {
        Task::perform(
            check_network_datadir(self.datadir_path.network_directory(self.network)),
            Message::Checked,
        )
    }

    pub fn stop(&mut self) {}

    pub fn subscription(&self) -> Subscription<Message> {
        Subscription::none()
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::View(ViewMessage::LanguageEdited(locale)) => {
                i18n::set_locale(locale);
                let path = settings::global::GlobalSettings::path(&self.datadir_path);
                if let Err(e) = settings::global::GlobalSettings::update_locale(&path, locale) {
                    tracing::error!("Failed to save language: {e}");
                }
                Task::none()
            }
            Message::View(ViewMessage::ImportWallet) => {
                let datadir_path = self.datadir_path.clone();
                let network = self.network;
                Task::perform(async move { (datadir_path, network) }, |(d, n)| {
                    Message::Install(d, n, UserFlow::AddWallet)
                })
            }
            Message::View(ViewMessage::CreateWallet) => {
                let datadir_path = self.datadir_path.clone();
                let network = self.network;
                Task::perform(async move { (datadir_path, network) }, |(d, n)| {
                    Message::Install(d, n, UserFlow::CreateWallet)
                })
            }
            Message::View(ViewMessage::ShareXpubs) => {
                let datadir_path = self.datadir_path.clone();
                let network = self.network;
                Task::perform(async move { (datadir_path, network) }, |(d, n)| {
                    Message::Install(d, n, UserFlow::ShareXpubs)
                })
            }
            Message::View(ViewMessage::DeleteWallet(DeleteWalletMessage::ShowModal(i))) => {
                if let State::Wallets { wallets, .. } = &self.state {
                    let wallet_datadir = self.datadir_path.network_directory(self.network);
                    let config_path = wallet_datadir.path().join(app::config::DEFAULT_FILE_NAME);
                    let internal_bitcoind = if wallets[i].remote_backend_auth.is_some() {
                        Some(false)
                    } else if wallets[i].start_internal_bitcoind.is_some() {
                        wallets[i].start_internal_bitcoind
                    } else if let Ok(cfg) = app::Config::from_file(&config_path) {
                        Some(cfg.start_internal_bitcoind)
                    } else {
                        None
                    };
                    self.delete_wallet_modal = Some(DeleteWalletModal::new(
                        self.network,
                        wallet_datadir,
                        wallets[i].clone(),
                        internal_bitcoind,
                        self.backend_type,
                    ));
                }
                Task::none()
            }
            Message::View(ViewMessage::SelectNetwork(network)) => {
                self.network = network;
                let network_dir = self.datadir_path.network_directory(self.network);
                Task::perform(check_network_datadir(network_dir), Message::Checked)
            }
            Message::View(ViewMessage::DeleteWallet(DeleteWalletMessage::Deleted)) => {
                self.state = State::NoWallet;
                let network_dir = self.datadir_path.network_directory(self.network);
                Task::perform(check_network_datadir(network_dir), Message::Checked)
            }

            Message::View(ViewMessage::DeleteWallet(DeleteWalletMessage::CloseModal)) => {
                self.delete_wallet_modal = None;
                if self.network == Network::Testnet
                    && !has_existing_wallet(&self.datadir_path, Network::Testnet)
                {
                    self.network = Network::Testnet4;
                }
                Task::none()
            }
            Message::Checked(res) => match res {
                Err(e) => {
                    self.error = Some(e);
                    Task::none()
                }
                Ok(state) => {
                    self.state = state;
                    Task::none()
                }
            },
            Message::View(ViewMessage::AddWalletToList(add)) => {
                if let State::Wallets { add_wallet, .. } = &mut self.state {
                    *add_wallet = add;
                }
                Task::none()
            }
            Message::View(ViewMessage::Run(index)) => {
                if let State::Wallets { wallets, .. } = &self.state {
                    if let Some(settings) = wallets.get(index) {
                        let datadir_path = self.datadir_path.clone();
                        let mut path = self
                            .datadir_path
                            .network_directory(self.network)
                            .path()
                            .to_path_buf();
                        path.push(app::config::DEFAULT_FILE_NAME);
                        let cfg = app::Config::from_file(&path).expect("Already checked");
                        let network = self.network;
                        let settings = settings.clone();
                        Task::perform(
                            async move { (datadir_path.clone(), cfg, network, settings) },
                            |m| Message::Run(m.0, m.1, m.2, m.3),
                        )
                    } else {
                        Task::none()
                    }
                } else {
                    Task::none()
                }
            }
            _ => {
                if let Some(modal) = &mut self.delete_wallet_modal {
                    return modal.update(message);
                }
                Task::none()
            }
        }
    }

    pub fn view(&self) -> Element<'_, Message> {
        // Talia: the launcher as the iPhone app's rows (decided 2026-11-30).
        // The vaults, each a row with its name, then "Add a vault" with the
        // two ways to get one, on the same page: no second page behind an
        // "Add" button, so there is nothing to go back from.
        let previous_message = None;

        let error = self.error.as_ref().map(|e| card::simple(new::caption(e)));

        // Talia: with no vault yet there is no delete cross to line up
        // with, so the two rows take the whole column and sit centred under
        // "Welcome" (decided 2026-11-30).
        let add_a_vault = |under_vaults: bool| {
            section(
                t!("launcher-add-a-vault"),
                column![add_wallet_menu(under_vaults).map(Message::View)],
            )
        };
        let footer = || {
            new::caption(t!("launcher-footer"))
                .style(theme::text::muted)
                .align_x(Horizontal::Center)
        };

        let body: Element<'_, Message> = match &self.state {
            State::Unchecked => column![error].into(),
            State::Wallets { wallets, .. } => {
                let list = wallets
                    .iter()
                    .enumerate()
                    .fold(Column::new(), |col, (i, settings)| {
                        // Talia: two vaults of the same name show their
                        // descriptor's ID, so the right one is opened or
                        // deleted (decided 2026-12-01).
                        let title = vault_title(self.network, settings);
                        let twin = wallets
                            .iter()
                            .enumerate()
                            .any(|(j, other)| j != i && vault_title(self.network, other) == title);
                        col.push(entry_wallet(self.network, settings, i, twin).map(Message::View))
                    });
                column![
                    error,
                    section(t!("launcher-your-vaults"), list),
                    add_a_vault(true),
                    footer()
                ]
                .align_x(Alignment::Center)
                .spacing(VSpacing::XXL)
                .into()
            }
            State::NoWallet => column![
                new::d2(t!("launcher-welcome")).style(theme::text::hero),
                error,
                add_a_vault(false),
                footer()
            ]
            .align_x(Alignment::Center)
            .spacing(VSpacing::XXL)
            .into(),
        };

        let content = launcher_layout(
            previous_message,
            self.displayed_networks.as_slice(),
            self.network,
            body,
        );

        if let Some(modal) = &self.delete_wallet_modal {
            Modal::new(Container::new(content).height(Length::Fill), modal.view())
                .on_blur(Some(Message::View(ViewMessage::DeleteWallet(
                    DeleteWalletMessage::CloseModal,
                ))))
                .into()
        } else {
            content
        }
    }
}

fn launcher_layout<'a>(
    previous_message: Option<Message>,
    networks: &'a [Network],
    selected_network: Network,
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    let content = Container::new(content).center_x(Length::Fill);

    installer_layout::layout(
        installer_layout::LayoutConfig {
            variant: liana_ui::Variant::Liana,
            network: selected_network,
            email: None,
            is_ws_admin: false,
            nav_bar: installer_layout::NavBar::Launcher {
                previous_message,
                share_xpubs_message: Some(Message::View(ViewMessage::ShareXpubs)),
                networks,
                selected_network,
                on_network_selected: |network| Message::View(ViewMessage::SelectNetwork(network)),
            },
            on_language_selected: Some(|locale| Message::View(ViewMessage::LanguageEdited(locale))),
            content_width: 800.0,
        },
        content,
    )
}

/// A quiet heading over a group of rows.
fn section<'a>(title: String, rows: Column<'a, Message>) -> Column<'a, Message> {
    column![
        new::d4(title).style(theme::text::secondary),
        rows.spacing(VSpacing::SM)
    ]
    .spacing(VSpacing::SM)
    .width(EntryWidth::Standard)
}

/// The two ways to get a vault, as rows: set up a new one, or add one that
/// exists already. Under the vaults they are as wide as a vault's row, whose
/// delete cross stands outside it, so the two groups line up.
fn add_wallet_menu<'a>(under_vaults: bool) -> Element<'a, ViewMessage> {
    let width = || {
        if under_vaults {
            EntryWidth::Deletable
        } else {
            EntryWidth::Standard
        }
    };
    column![
        list::entry_titled(
            Tile::Vault,
            t!("launcher-create-new-wallet"),
            Some(t!("launcher-create-new-wallet-line")),
            width(),
            Some(ViewMessage::CreateWallet),
        ),
        list::entry_titled(
            Tile::Import,
            t!("launcher-add-existing-wallet"),
            Some(t!("launcher-add-existing-wallet-line")),
            width(),
            Some(ViewMessage::ImportWallet),
        ),
    ]
    .spacing(VSpacing::SM)
    .into()
}

/// The name a vault row shows: the name its owner gave it, or "My Bitcoin
/// vault" for one never named. Never the engine's "Liana-xxxx" code.
fn vault_title(network: Network, settings: &WalletSettings) -> String {
    settings
        .alias
        .clone()
        .filter(|alias| !alias.trim().is_empty())
        .unwrap_or_else(|| {
            t!(
                "launcher-default-wallet-name",
                network = network_display_name(network)
            )
        })
}

/// The grey line under a vault's name: its network, how many keys it has
/// when the launcher knows, and the account of a remote backend. The launcher
/// opens no vault, so it has neither a balance nor the vault's policy to show.
#[cfg(test)]
fn vault_line(network: Network, key_count: usize, email: Option<&str>) -> String {
    vault_line_with_id(network, key_count, email, None)
}

/// The grey line, with the descriptor's ID when the name alone does not
/// tell the vault apart.
fn vault_line_with_id(
    network: Network,
    key_count: usize,
    email: Option<&str>,
    id: Option<&str>,
) -> String {
    let keys = (key_count > 0).then(|| t!("launcher-vault-keys", count = key_count));
    let email = email.map(|email| short_email(email, 35));
    let parts = vec![
        Some(network_display_name(network).to_string()),
        keys,
        email,
        id.map(str::to_string),
    ];
    let parts: Vec<String> = parts.into_iter().flatten().collect();
    parts.join(" \u{B7} ")
}

fn entry_wallet(
    network: Network,
    settings: &WalletSettings,
    i: usize,
    twin: bool,
) -> Element<'_, ViewMessage> {
    let line = vault_line_with_id(
        network,
        settings.listed_key_count(),
        settings
            .remote_backend_auth
            .as_ref()
            .map(|a| a.email.as_str()),
        twin.then_some(settings.descriptor_checksum.as_str()),
    );
    let entry = list::entry_titled(
        Tile::Vault,
        truncate(&vault_title(network, settings), 40),
        Some(line),
        EntryWidth::Deletable,
        Some(ViewMessage::Run(i)),
    );

    let delete_button = btn_remove(Some(ViewMessage::DeleteWallet(
        DeleteWalletMessage::ShowModal(i),
    )));

    row![
        entry,
        Container::new(delete_button).center_x(ENTRY_DELETE_SLOT)
    ]
    .spacing(ENTRY_DELETE_GAP)
    .align_y(Alignment::Center)
    .into()
}

/// Returns the list of displayed networks.
///
/// `Testnet` is not displayed if no wallet already exists as `Testnet4` should be available.
/// Talia: Signet and Regtest neither (decided 2026-12-01): Talia is Bitcoin
/// and Testnet4, as on the iPhone, and 21st Capital's keys cannot be had
/// there; a vault already kept on one stays reachable.
fn displayed_networks(dir: &LianaDirectory) -> Vec<Network> {
    let mut networks = NETWORKS.to_vec();

    networks.retain(|&n| match n {
        Network::Testnet | Network::Signet | Network::Regtest => has_existing_wallet(dir, n),
        _ => true,
    });

    networks
}

fn has_existing_wallet(data_dir: &LianaDirectory, network: Network) -> bool {
    data_dir
        .path()
        .join(network.to_string())
        .join(settings::SETTINGS_FILE_NAME)
        .exists()
}

#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone)]
pub enum Message {
    View(ViewMessage),
    Install(LianaDirectory, Network, UserFlow),
    Checked(Result<State, String>),
    Run(LianaDirectory, app::config::Config, Network, WalletSettings),
}

#[derive(Debug, Clone)]
pub enum ViewMessage {
    ImportWallet,
    CreateWallet,
    AddWalletToList(bool),
    ShareXpubs,
    SelectNetwork(Network),
    StartInstall(Network),
    Check,
    Run(usize),
    DeleteWallet(DeleteWalletMessage),
    LanguageEdited(SupportedLocale),
}

#[derive(Debug, Clone)]
pub enum DeleteWalletMessage {
    ShowModal(usize),
    CloseModal,
    Confirm(WalletId),
    DeleteLianaConnect(bool),
    Deleted,
}

struct DeleteWalletModal {
    network: Network,
    network_directory: NetworkDirectory,
    wallet_settings: WalletSettings,
    warning: Option<DeleteError>,
    deleted: bool,
    delete_liana_connect: bool,
    user_role: Option<UserRole>,
    // `None` means we were not able to determine whether wallet uses internal bitcoind.
    internal_bitcoind: Option<bool>,
    backend_type: BackendType,
    /// Talia: the choice to delete the vault on Liana Connect too. Not for a
    /// locked vault: the list signs in with the kept sign-in, which would
    /// get round the lock; removing the vault from this Mac stays, the way
    /// out of a forgotten password (decided 2026-12-01).
    server_delete: bool,
}

/// Talia: whether a vault is locked, by the list's copy or the file's; one
/// whose lock cannot be read counts as locked (decided 2026-12-01).
fn vault_is_locked(network_directory: &NetworkDirectory, wallet: &WalletSettings) -> bool {
    let listed = wallet.lock.as_ref().is_some_and(|lock| lock.locks());
    let in_file = crate::talia_lock::store::read_in(network_directory, &wallet.wallet_id())
        .map(|lock| lock.locks())
        .unwrap_or(true);
    listed || in_file
}

impl DeleteWalletModal {
    fn new(
        network: Network,
        network_directory: NetworkDirectory,
        wallet_settings: WalletSettings,
        internal_bitcoind: Option<bool>,
        backend_type: BackendType,
    ) -> Self {
        let mut modal = Self {
            network,
            wallet_settings,
            network_directory,
            warning: None,
            deleted: false,
            delete_liana_connect: false,
            internal_bitcoind,
            user_role: None,
            backend_type,
            server_delete: false,
        };
        modal.server_delete = modal.wallet_settings.remote_backend_auth.is_some()
            && !vault_is_locked(&modal.network_directory, &modal.wallet_settings);
        if let Some(auth) = modal
            .wallet_settings
            .remote_backend_auth
            .as_ref()
            .filter(|_| modal.server_delete)
        {
            match Handle::current().block_on(check_membership(
                modal.network,
                &modal.network_directory,
                auth,
                modal.backend_type,
            )) {
                Err(e) => {
                    modal.warning = Some(e);
                }
                Ok(user_role) => {
                    modal.user_role = user_role;
                }
            }
        }
        modal
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::View(ViewMessage::DeleteWallet(DeleteWalletMessage::Confirm(wallet_id))) => {
                if wallet_id != self.wallet_settings.wallet_id() {
                    return Task::none();
                }
                self.warning = None;
                if let Err(e) = Handle::current().block_on(delete_wallet(
                    self.network,
                    &self.network_directory,
                    &self.wallet_settings,
                    self.delete_liana_connect && self.server_delete,
                    self.backend_type,
                )) {
                    self.warning = Some(e);
                } else {
                    self.deleted = true;
                    return Task::perform(async {}, |_| {
                        Message::View(ViewMessage::DeleteWallet(DeleteWalletMessage::Deleted))
                    });
                };
            }
            Message::View(ViewMessage::DeleteWallet(DeleteWalletMessage::DeleteLianaConnect(
                delete,
            ))) => {
                self.delete_liana_connect = delete && self.server_delete;
            }
            _ => {}
        }
        Task::none()
    }

    /// Talia: the iPhone app's dialog (decided 2026-11-30). The title is the
    /// question; what is deleted is said once, in plain words; Delete is the
    /// one red button, Cancel the neutral one.
    fn view(&self) -> Element<'_, Message> {
        let confirm = self.warning.is_none().then_some(ViewMessage::DeleteWallet(
            DeleteWalletMessage::Confirm(self.wallet_settings.wallet_id()),
        ));
        let title = if self.deleted {
            t!("launcher-wallet-deleted")
        } else {
            t!(
                "launcher-delete-title-alias",
                alias = vault_title(self.network, &self.wallet_settings)
            )
        };
        let what = if self.wallet_settings.remote_backend_auth.is_some() {
            t!("launcher-delete-local-config-confirmation")
        } else {
            t!("launcher-delete-all-data-confirmation")
        };
        let node = match self.internal_bitcoind {
            Some(true) => Some(t!("launcher-delete-node-not-affected-this-network")),
            Some(false) => None,
            None => Some(t!("launcher-delete-node-not-affected")),
        };
        let liana_connect_delete = self
            .wallet_settings
            .remote_backend_auth
            .as_ref()
            .filter(|_| self.server_delete)
            .map(|a| {
                checkbox(self.delete_liana_connect)
                    .label(match self.user_role {
                        Some(UserRole::Owner) | None => {
                            t!("launcher-delete-connect-all-members")
                        }
                        Some(UserRole::Member) => {
                            t!("launcher-delete-connect-disassociate", email = a.email)
                        }
                    })
                    .on_toggle_maybe(if !self.deleted {
                        Some(|v| {
                            ViewMessage::DeleteWallet(DeleteWalletMessage::DeleteLianaConnect(v))
                        })
                    } else {
                        None
                    })
            });
        let warning = self
            .warning
            .as_ref()
            .map(|w| notification::warning(w.to_string(), w.to_string()).width(Length::Fill));
        let close = ViewMessage::DeleteWallet(DeleteWalletMessage::CloseModal);

        let dialog: Element<ViewMessage> = if self.deleted {
            dialog::dialog(
                title,
                None::<String>,
                vec![dialog::primary(t!("btn-ok"), Some(close))],
            )
        } else {
            // Talia: which vault, by its descriptor's ID too, and that its
            // coins stay where they are (decided 2026-12-01).
            let which = vault_line_with_id(
                self.network,
                self.wallet_settings.listed_key_count(),
                None,
                Some(&self.wallet_settings.descriptor_checksum),
            );
            // Talia: on the dialog only which vault and what the client must
            // know before pressing Delete; what is deleted, and that a node
            // stays, sit behind the info dot (decided 2026-12-01).
            let info = vec![
                Some(what),
                Some(t!("launcher-delete-warning-irreversible")),
                node,
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" ");
            let body = column![
                new::caption(which).style(theme::text::muted),
                new::caption(t!("launcher-delete-coins-stay")).style(theme::text::secondary),
                liana_connect_delete,
                warning,
            ]
            .spacing(VSpacing::S);
            dialog::dialog_with_info(
                title,
                info,
                Some(body.into()),
                vec![
                    dialog::destructive(t!("btn-delete-wallet"), confirm),
                    dialog::neutral(t!("btn-cancel"), Some(close)),
                ],
            )
        };
        dialog.map(Message::View)
    }
}

pub async fn check_membership(
    network: Network,
    network_dir: &NetworkDirectory,
    auth: &AuthConfig,
    backend_type: BackendType,
) -> Result<Option<UserRole>, DeleteError> {
    let service_config = get_service_config(network, backend_type)
        .await
        .map_err(|e| DeleteError::Connect(e.to_string()))?;

    if let BackendState::WalletExists(client, _, _, _) = connect_with_credentials(
        AuthClient::new(
            service_config.auth_api_url,
            service_config.auth_api_public_key,
            auth.email.to_string(),
            backend_type.user_agent(),
        ),
        auth.clone(),
        service_config.backend_api_url,
        network,
        network_dir,
    )
    .await
    .map_err(|e| DeleteError::Connect(e.to_string()))?
    {
        Ok(Some(
            client
                .user_wallet_membership()
                .await
                .map_err(|e| DeleteError::Connect(e.to_string()))?,
        ))
    } else {
        Ok(None)
    }
}

async fn check_network_datadir(path: NetworkDirectory) -> Result<State, String> {
    let mut config_path = path.clone().path().to_path_buf();
    config_path.push(app::config::DEFAULT_FILE_NAME);

    if let Err(e) = app::Config::from_file(&config_path) {
        if e == app::config::ConfigError::NotFound {
            return Ok(State::NoWallet);
        } else {
            return Err(t!(
                "launcher-read-gui-config-failed",
                path = path.path().to_string_lossy()
            ));
        }
    };

    let mut daemon_config_path = path.clone().path().to_path_buf();
    daemon_config_path.push("daemon.toml");

    if daemon_config_path.exists() {
        lianad::config::Config::from_file(Some(daemon_config_path.clone())).map_err(
            |e| match e {
                ConfigError::FileNotFound | ConfigError::DatadirNotFound => {
                    t!(
                        "launcher-read-daemon-config-failed",
                        path = daemon_config_path.to_string_lossy()
                    )
                }
                ConfigError::ReadingFile(e) => {
                    if e.starts_with("Parsing configuration file: Error parsing descriptor") {
                        t!("launcher-config-descriptor-origin-error")
                    } else {
                        t!(
                            "launcher-read-daemon-config-failed",
                            path = daemon_config_path.to_string_lossy()
                        )
                    }
                }
                ConfigError::UnexpectedDescriptor(_) => {
                    t!("launcher-config-descriptor-origin-error")
                }
                ConfigError::Unexpected(e) => {
                    t!("launcher-unexpected-error", error = e)
                }
            },
        )?;
    }

    match settings::Settings::from_file(&path) {
        Ok(s) => {
            if s.wallets.is_empty() {
                Ok(State::NoWallet)
            } else {
                Ok(State::Wallets {
                    wallets: s.wallets,
                    add_wallet: false,
                })
            }
        }
        Err(settings::SettingsError::NotFound) => Ok(State::NoWallet),
        Err(e) => Err(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(s: String) -> String {
        s.chars()
            .filter(|c| !matches!(c, '\u{2068}' | '\u{2069}'))
            .collect()
    }

    /// Talia: a locked Liana Connect vault is removed from this Mac only;
    /// the list neither signs in nor offers to delete it on the server
    /// (decided 2026-12-01).
    #[test]
    fn a_locked_vault_is_never_deleted_on_the_server_from_the_list() {
        use crate::talia_lock::store::tests::{quick_password, temp_vault};
        let vault = temp_vault("delete", Some(quick_password("correct horse")));
        let network_dir = vault.network_dir();
        let mut wallet = settings::Settings::from_file(&network_dir)
            .unwrap()
            .wallets
            .remove(0);
        wallet.remote_backend_auth = Some(AuthConfig::new(
            "user".into(),
            "a@example.com".into(),
            "wallet".into(),
        ));
        assert!(vault_is_locked(&network_dir, &wallet));
        // The list's copy may be older than the file: the file's lock counts.
        let mut listed_off = wallet.clone();
        listed_off.lock = None;
        assert!(vault_is_locked(&network_dir, &listed_off));
        let mut modal = DeleteWalletModal::new(
            vault.network,
            network_dir.clone(),
            listed_off,
            Some(false),
            BackendType::LianaConnect,
        );
        assert!(!modal.server_delete);
        assert!(modal.user_role.is_none() && modal.warning.is_none());
        let _ = modal.update(Message::View(ViewMessage::DeleteWallet(
            DeleteWalletMessage::DeleteLianaConnect(true),
        )));
        assert!(!modal.delete_liana_connect);
        // A lock that cannot be read counts as a lock.
        std::fs::write(network_dir.path().join(settings::SETTINGS_FILE_NAME), b"{").unwrap();
        let mut off = wallet.clone();
        off.lock = None;
        assert!(vault_is_locked(&network_dir, &off));
        let _ = std::fs::remove_dir_all(vault.datadir.path());
    }

    #[test]
    fn a_vault_row_says_its_network_and_what_else_is_known() {
        liana_i18n::set_locale(SupportedLocale::En);
        assert_eq!(vault_line(Network::Bitcoin, 0, None), "Bitcoin");
        assert_eq!(
            plain(vault_line(Network::Bitcoin, 3, None)),
            "Bitcoin \u{B7} 3 keys"
        );
        assert_eq!(
            plain(vault_line(Network::Testnet4, 1, Some("a@example.com"))),
            "Testnet4 \u{B7} 1 key \u{B7} a@example.com"
        );
    }
}
