use std::{collections::HashMap, marker::PhantomData, sync::Arc, time::Instant};

use iced::{Subscription, Task};
use tracing::{error, info};
extern crate serde;
extern crate serde_json;

use liana::miniscript::bitcoin;
use liana_ui::{component::panels::home::WalletOrigin, widget::Element};
use lianad::commands::ListCoinsResult;

use crate::{
    app::{
        self,
        cache::{Cache, DaemonCache},
        settings::{
            self, update_settings_file, LianaSettings, LianaWalletSettings, SettingsError,
            SettingsTrait,
        },
        wallet::{Wallet, WalletError},
    },
    dir::LianaDirectory,
    export::import_backup_at_launch,
    gui::bitcoind_upgrade::{self, Upgrade},
    hw::HardwareWalletConfig,
    installer::{self, Installer},
    launcher::{self, Launcher},
    loader::{self, Loader},
    node::bitcoind,
    services::connect::{
        client::{
            auth::AuthClient,
            backend::{api, BackendClient, BackendWalletClient},
            cache as connect_cache,
        },
        login,
    },
    t,
    talia_lock::{self, biometrics, cover::Cover, Effect, Gate, Now, Vault, VaultLock},
};

#[allow(clippy::large_enum_variant)]
pub enum State<I, S, M>
where
    M: Clone + Send + 'static,
    I: for<'a> Installer<'a, M>,
    S: SettingsTrait,
{
    Launcher(Box<Launcher>),
    Upgrade(Box<Upgrade>),
    Installer(I),
    Loader(Box<Loader>),
    Login(Box<login::LianaLiteLogin>),
    App(app::App<S>),
    /// Talia: a locked vault opened from the vault list, before it is
    /// unlocked: nothing of it is loaded yet (decided 2026-12-01).
    Locked(Box<PendingOpen>),
    #[doc(hidden)]
    _Phantom(PhantomData<M>),
}

impl<I, S, M> State<I, S, M>
where
    M: Clone + Send + 'static,
    I: for<'a> Installer<'a, M>,
    S: SettingsTrait,
{
    pub fn new(
        directory: LianaDirectory,
        network: Option<bitcoin::Network>,
    ) -> (Self, Task<Message<M>>) {
        if I::skip_launcher() {
            // Start directly with the Installer (e.g., for liana-business where auth is mandatory)
            let net = network.unwrap_or(bitcoin::Network::Signet);
            let (install, command) =
                I::new(directory, net, None, installer::UserFlow::CreateWallet);
            (
                State::Installer(*install),
                command.map(|msg| Message::Install(Box::new(msg))),
            )
        } else {
            // Normal flow: start with Launcher
            let (launcher, command) = Launcher::new(directory, network, I::backend_type());
            (
                State::Launcher(Box::new(launcher)),
                command.map(|msg| Message::Launch(Box::new(msg))),
            )
        }
    }
}

/// Talia: what opening a vault needs, kept while its lock is up (decided
/// 2026-12-01).
#[derive(Clone)]
pub struct PendingOpen {
    datadir: LianaDirectory,
    config: app::Config,
    network: bitcoin::Network,
    settings: LianaWalletSettings,
}

impl PendingOpen {
    pub fn wallet_id(&self) -> settings::WalletId {
        self.settings.wallet_id()
    }
}

#[allow(clippy::large_enum_variant)]
#[derive(Debug)]
pub enum Message<M>
where
    M: Clone + Send + 'static,
{
    Launch(Box<launcher::Message>),
    Upgrade(bitcoind_upgrade::Message),
    Install(Box<M>),
    Load(Box<loader::Message>),
    Run(Box<app::Message>),
    Login(Box<login::Message>),
    /// Result of connecting to backend for RunLianaBusiness flow
    BusinessConnected(BusinessConnectResult),
    /// Talia: the vault's lock (decided 2026-12-01).
    Lock(talia_lock::Message),
}

/// Result of attempting to connect to backend for liana-business
#[derive(Debug)]
pub struct BusinessConnectResult {
    pub datadir: LianaDirectory,
    pub network: bitcoin::Network,
    pub wallet_id: String,
    pub email: String,
    pub result: Result<
        (
            crate::services::connect::client::backend::BackendWalletClient,
            liana_connect::wallets::api::Wallet,
            lianad::commands::ListCoinsResult,
            liana_connect::wallets::api::UserSettings,
        ),
        login::Error,
    >,
}

pub struct Tab<I, S, M>
where
    M: Clone + Send + 'static,
    I: for<'a> Installer<'a, M>,
    S: SettingsTrait,
{
    pub id: usize,
    pub state: State<I, S, M>,
    /// Talia: the lock of the vault this tab opened (decided 2026-12-01).
    pub lock: Option<Gate>,
    _phantom: PhantomData<M>,
}

impl<I, S, M> Tab<I, S, M>
where
    M: Clone + Send + 'static,
    I: for<'a> Installer<'a, M>,
    S: SettingsTrait,
{
    pub fn new(id: usize, state: State<I, S, M>) -> Self {
        Tab {
            id,
            state,
            lock: None,
            _phantom: PhantomData,
        }
    }

    pub fn cache(&self) -> Option<&Cache> {
        if let State::App(ref app) = self.state {
            Some(app.cache())
        } else {
            None
        }
    }

    pub fn wallet(&self) -> Option<&Wallet> {
        if let State::App(ref app) = self.state {
            Some(app.wallet())
        } else {
            None
        }
    }

    pub fn title(&self) -> String {
        match &self.state {
            State::Installer(_) => t!("tab-installer"),
            State::Loader(_) => t!("common-loading"),
            State::Launcher(_) => t!("tab-launcher"),
            State::Upgrade(_) => t!("bitcoind-upgrade-title", version = bitcoind::VERSION),
            State::Login(_) => t!("common-login"),
            State::App(a) => a.title().to_string(),
            // Talia: only the vault's name shows (decided 2026-12-01).
            State::Locked(_) => self
                .lock
                .as_ref()
                .map(|gate| gate.vault().name.clone())
                .unwrap_or_default(),
            State::_Phantom(_) => unreachable!(),
        }
    }

    pub fn on_tick(&mut self) -> Task<Message<M>> {
        // currently the Tick is only used by the app
        if let State::App(app) = &mut self.state {
            let tick = app.on_tick().map(|msg| Message::Run(Box::new(msg)));
            // Talia: the lock is offered once, after a vault was created or
            // added, as soon as it shows (decided 2026-12-01).
            let offer = match self.lock.as_mut() {
                Some(gate) if gate.offer_due() && !gate.covered() => {
                    let effects = gate.start_offer(biometrics::system().available());
                    self.apply_lock(effects)
                }
                _ => Task::none(),
            };
            Task::batch([tick, offer])
        } else {
            Task::none()
        }
    }

    /// Talia: Talia's window or the Mac changed; `visible` says whether this
    /// tab is the one its pane shows (decided 2026-12-01).
    pub fn on_lock_event(&mut self, event: talia_lock::Event, visible: bool) -> Task<Message<M>> {
        let Some(gate) = self.lock.as_mut() else {
            return Task::none();
        };
        let now = Now::current();
        let mut effects = gate.set_visible(visible, now);
        effects.extend(gate.on_event(event, now));
        self.apply_lock(effects)
    }

    /// Talia: the tab was brought to the front of its pane.
    pub fn lock_shown(&mut self) -> Task<Message<M>> {
        let Some(gate) = self.lock.as_mut() else {
            return Task::none();
        };
        let effects = gate.set_visible(true, Now::current());
        self.apply_lock(effects)
    }

    /// Talia: the tab moved to another pane or place and took a new id:
    /// what its lock was waiting for is dropped, so it can be tried again.
    pub fn lock_moved(&mut self) {
        if let Some(gate) = self.lock.as_mut() {
            gate.moved();
        }
    }

    /// Talia: the tab went behind another of its pane.
    pub fn lock_hidden(&mut self) {
        if let Some(gate) = self.lock.as_mut() {
            let _ = gate.set_visible(false, Now::current());
        }
    }

    fn update_lock(&mut self, message: talia_lock::Message) -> Task<Message<M>> {
        let Some(gate) = self.lock.as_mut() else {
            return Task::none();
        };
        let effects = gate.update(message, Now::current());
        self.apply_lock(effects)
    }

    /// Runs what the lock asked for: the vault opens once its first lock is
    /// passed, or the tab goes back to the vault list.
    fn apply_lock(&mut self, effects: Vec<Effect<talia_lock::Message>>) -> Task<Message<M>> {
        let Some(vault) = self.lock.as_ref().map(|gate| gate.vault().clone()) else {
            return Task::none();
        };
        let biometrics = biometrics::system();
        let mut tasks = Vec::new();
        for effect in effects {
            match effect {
                Effect::Opened => tasks.push(self.open_unlocked()),
                Effect::BackToVaults => {
                    tasks.push(self.back_to_vaults());
                    break;
                }
                effect => {
                    tasks.push(talia_lock::run(&vault, &biometrics, effect).map(Message::Lock))
                }
            }
        }
        Task::batch(tasks)
    }

    /// Talia: a vault opened from the vault list. A locked vault waits
    /// behind its lock with nothing of it loaded; any other goes on as
    /// before (decided 2026-12-01).
    fn open_vault(
        &mut self,
        datadir: LianaDirectory,
        config: app::Config,
        network: bitcoin::Network,
        settings: LianaWalletSettings,
    ) -> Task<Message<M>> {
        let vault = Vault::new(
            datadir.clone(),
            network,
            settings.wallet_id(),
            talia_lock::vault_name(settings.alias.as_deref(), network),
        );
        // Talia: the lock as the file holds it now, as the list may be
        // older; if either locks, it locks. A file that cannot be read opens
        // nothing (decided 2026-12-01).
        let listed = VaultLock::of(settings.lock.as_ref());
        let (gate, effects) = match talia_lock::store::read(&vault) {
            Ok(file) => {
                let lock = if file.locks() || !listed.locks() {
                    file
                } else {
                    listed
                };
                Gate::opening(vault, lock, Now::current())
            }
            Err(e) => {
                error!("Reading the vault's lock before opening it: {}", e);
                (Gate::unreadable(vault), Vec::new())
            }
        };
        let locked = gate.first_open();
        self.lock = Some(gate);
        if locked {
            self.state = State::Locked(Box::new(PendingOpen {
                datadir,
                config,
                network,
                settings,
            }));
            return self.apply_lock(effects);
        }
        self.continue_open(datadir, config, network, settings)
    }

    /// The first lock was passed: the vault loads now.
    fn open_unlocked(&mut self) -> Task<Message<M>> {
        let State::Locked(pending) = &self.state else {
            return Task::none();
        };
        let PendingOpen {
            datadir,
            config,
            network,
            settings,
        } = pending.as_ref().clone();
        self.continue_open(datadir, config, network, settings)
    }

    fn continue_open(
        &mut self,
        datadir: LianaDirectory,
        config: app::Config,
        network: bitcoin::Network,
        settings: LianaWalletSettings,
    ) -> Task<Message<M>> {
        match Upgrade::new(&datadir, &config, network, &settings) {
            Some((upgrade, command)) => {
                self.state = State::Upgrade(Box::new(upgrade));
                command.map(Message::Upgrade)
            }
            None => self.open_wallet(datadir, config, network, settings),
        }
    }

    /// Talia: back to the vault list from the lock, closing the vault if it
    /// was open (decided 2026-12-01).
    fn back_to_vaults(&mut self) -> Task<Message<M>> {
        let Some(gate) = self.lock.take() else {
            return Task::none();
        };
        self.stop();
        let vault = gate.vault();
        let (launcher, command) = Launcher::new(
            vault.datadir.clone(),
            Some(vault.network),
            I::backend_type(),
        );
        self.state = State::Launcher(Box::new(launcher));
        command.map(|msg| Message::Launch(Box::new(msg)))
    }

    /// Talia: a vault just created or added is open, with its lock offered
    /// once it shows (decided 2026-12-01).
    fn set_up_lock(
        &mut self,
        datadir: &LianaDirectory,
        network: bitcoin::Network,
        wallet_id: settings::WalletId,
        alias: Option<&str>,
    ) {
        let vault = Vault::new(
            datadir.clone(),
            network,
            wallet_id,
            talia_lock::vault_name(alias, network),
        );
        let lock = talia_lock::store::read(&vault).unwrap_or_default();
        let mut gate = Gate::open(vault, lock);
        gate.expect_offer();
        self.lock = Some(gate);
    }

    pub fn update(&mut self, message: Message<M>) -> Task<Message<M>> {
        let message = match message {
            Message::Lock(message) => return self.update_lock(message),
            message => message,
        };
        match (&mut self.state, message) {
            (State::Launcher(l), Message::Launch(msg)) => match *msg {
                launcher::Message::Install(datadir, network, init) => {
                    if !datadir.exists() {
                        // datadir is created right before launching the installer
                        // so logs can go in <datadir_path>/installer.log
                        if let Err(e) = datadir.init() {
                            error!("Failed to create datadir: {}", e);
                        } else {
                            info!(
                                "Created a fresh data directory at {}",
                                &datadir.path().to_string_lossy()
                            );
                        }
                    }
                    let (install, command) = Installer::new(datadir, network, None, init);
                    self.state = State::Installer(*install);
                    command.map(|msg| Message::Install(Box::new(msg)))
                }
                launcher::Message::Run(datadir_path, cfg, network, settings) => {
                    self.open_vault(datadir_path, cfg, network, settings)
                }
                _ => l.update(*msg).map(|msg| Message::Launch(Box::new(msg))),
            },
            (State::Upgrade(upgrade), Message::Upgrade(message)) => match message {
                bitcoind_upgrade::Message::Continue | bitcoind_upgrade::Message::Skip => {
                    self.finish_upgrade()
                }
                other => upgrade.update(other).map(Message::Upgrade),
            },
            (State::Login(l), Message::Login(msg)) => match *msg {
                login::Message::View(login::ViewMessage::BackToLauncher(network)) => {
                    self.lock = None;
                    let (launcher, command) =
                        Launcher::new(l.datadir.clone(), Some(network), I::backend_type());
                    self.state = State::Launcher(Box::new(launcher));
                    command.map(|msg| Message::Launch(Box::new(msg)))
                }
                login::Message::Install(remote_backend) => {
                    let (install, command) = I::new(
                        l.datadir.clone(),
                        l.network,
                        remote_backend,
                        installer::UserFlow::CreateWallet,
                    );
                    self.state = State::Installer(*install);
                    command.map(|msg| Message::Install(Box::new(msg)))
                }
                login::Message::Run(Ok((backend_client, wallet, coins, user_settings))) => {
                    let config = app::Config::from_file(
                        &l.datadir
                            .network_directory(l.network)
                            .path()
                            .join(app::config::DEFAULT_FILE_NAME),
                    )
                    .expect("A gui configuration file must be present");

                    // Use the trait method - returns None if S doesn't support remote backend
                    let result = S::create_app_for_remote_backend(
                        l.directory_wallet_id.clone(),
                        backend_client,
                        wallet,
                        coins,
                        user_settings,
                        l.datadir.clone(),
                        l.network,
                        config,
                    );

                    let (app, command) = match result {
                        Some(Ok((app, command))) => (app, command),
                        Some(Err(e)) => {
                            tracing::error!("{}", e);
                            return Task::none();
                        }
                        None => {
                            // This should never happen - Login state only exists for LianaSettings
                            tracing::error!("Login state reached for settings type that doesn't support remote backend");
                            return Task::none();
                        }
                    };

                    self.state = State::App(app);
                    command.map(|msg| Message::Run(Box::new(msg)))
                }
                _ => l.update(*msg).map(|msg| Message::Login(Box::new(msg))),
            },
            (State::Installer(i), Message::Install(msg)) => {
                if let Some(next_state) = i.exit_maybe(&msg) {
                    match next_state {
                        installer::NextState::LoginLianaLite {
                            datadir,
                            network,
                            directory_wallet_id,
                            auth_cfg,
                        } => {
                            let alias = settings::LianaWalletSettings::from_file(
                                &datadir.network_directory(network),
                                |w| w.wallet_id() == directory_wallet_id,
                            )
                            .ok()
                            .flatten()
                            .and_then(|w| w.alias);
                            self.set_up_lock(
                                &datadir,
                                network,
                                directory_wallet_id.clone(),
                                alias.as_deref(),
                            );
                            let (login, command) = login::LianaLiteLogin::new(
                                datadir,
                                network,
                                directory_wallet_id,
                                auth_cfg,
                                I::backend_type(),
                            );
                            self.state = State::Login(Box::new(login));
                            command.map(|msg| Message::Login(Box::new(msg)))
                        }
                        installer::NextState::Loader {
                            datadir: datadir_path,
                            network,
                            internal_bitcoind,
                            backup,
                            wallet_settings,
                        } => {
                            self.set_up_lock(
                                &datadir_path,
                                network,
                                wallet_settings.wallet_id(),
                                wallet_settings.alias.as_deref(),
                            );
                            let cfg = app::Config::from_file(
                                &datadir_path
                                    .network_directory(network)
                                    .path()
                                    .join(app::config::DEFAULT_FILE_NAME),
                            )
                            .expect("A gui configuration file must be present");

                            let (loader, command) = Loader::new(
                                datadir_path,
                                cfg,
                                network,
                                internal_bitcoind,
                                backup,
                                wallet_settings,
                            );
                            self.state = State::Loader(Box::new(loader));
                            command.map(|msg| Message::Load(Box::new(msg)))
                        }
                        installer::NextState::Launcher { network, datadir } => {
                            let (launcher, command) =
                                Launcher::new(datadir, Some(network), I::backend_type());
                            self.state = State::Launcher(Box::new(launcher));
                            command.map(|msg| Message::Launch(Box::new(msg)))
                        }
                        installer::NextState::RunLianaBusiness {
                            datadir,
                            network,
                            wallet_id,
                            user_id,
                            email,
                        } => {
                            // Spawn async task to connect using cached tokens
                            let datadir_clone = datadir.clone();
                            let wallet_id_clone = wallet_id.clone();
                            let user_id_clone = user_id.clone();
                            let email_clone = email.clone();
                            Task::perform(
                                async move {
                                    connect_for_business(
                                        datadir_clone.clone(),
                                        network,
                                        wallet_id_clone.clone(),
                                        user_id_clone.clone(),
                                        email_clone.clone(),
                                        I::backend_type(),
                                    )
                                    .await
                                },
                                move |result| {
                                    Message::BusinessConnected(BusinessConnectResult {
                                        datadir: datadir.clone(),
                                        network,
                                        wallet_id: wallet_id.clone(),
                                        email: email.clone(),
                                        result,
                                    })
                                },
                            )
                        }
                    }
                } else {
                    i.update(*msg).map(|msg| Message::Install(Box::new(msg)))
                }
            }
            (State::Loader(loader), Message::Load(msg)) => match *msg {
                loader::Message::View(loader::ViewMessage::SwitchNetwork) => {
                    self.lock = None;
                    let (launcher, command) = Launcher::new(
                        loader.datadir_path.clone(),
                        Some(loader.network),
                        I::backend_type(),
                    );
                    self.state = State::Launcher(Box::new(launcher));
                    command.map(|msg| Message::Launch(Box::new(msg)))
                }
                loader::Message::Synced(Ok((wallet, cache, daemon, bitcoind, backup))) => {
                    if let Some(backup) = backup {
                        let config = loader.gui_config.clone();
                        let datadir = loader.datadir_path.clone();
                        let origin = if backup.descriptor_only {
                            WalletOrigin::Descriptor
                        } else {
                            WalletOrigin::Backup
                        };
                        Task::perform(
                            async move {
                                import_backup_at_launch(
                                    cache, wallet, config, daemon, datadir, bitcoind, backup,
                                )
                                .await
                            },
                            move |r| {
                                let r = r.map_err(loader::Error::RestoreBackup);
                                Message::Load(Box::new(loader::Message::App(r, Some(origin))))
                            },
                        )
                    } else {
                        let (app, command) = app::App::<S>::new(
                            cache,
                            wallet,
                            loader.gui_config.clone(),
                            daemon,
                            loader.datadir_path.clone(),
                            bitcoind,
                            None,
                        );
                        self.state = State::App(app);
                        command.map(|msg| Message::Run(Box::new(msg)))
                    }
                }
                loader::Message::App(
                    Ok((cache, wallet, config, daemon, datadir, bitcoind)),
                    wallet_origin,
                ) => {
                    let (app, command) = app::App::<S>::new(
                        cache,
                        wallet,
                        config,
                        daemon,
                        datadir,
                        bitcoind,
                        wallet_origin,
                    );
                    self.state = State::App(app);
                    command.map(|msg| Message::Run(Box::new(msg)))
                }
                loader::Message::App(Err(e), _) => {
                    tracing::error!("Failed to import backup: {e}");
                    Task::none()
                }

                _ => loader.update(*msg).map(|msg| Message::Load(Box::new(msg))),
            },
            (State::App(i), Message::Run(msg)) => {
                if matches!(*msg, app::Message::RedirectLianaConnectLogin) {
                    let (login, command) = login::LianaLiteLogin::new(
                        i.cache().datadir_path.clone(),
                        i.cache().network,
                        i.wallet_id(),
                        i.wallet()
                            .remote_backend_auth
                            .clone()
                            .expect("Must be a liana-connect wallet"),
                        I::backend_type(),
                    );
                    self.state = State::Login(Box::new(login));
                    command.map(|msg| Message::Login(Box::new(msg)))
                } else {
                    i.update(*msg).map(|msg| Message::Run(Box::new(msg)))
                }
            }
            // Handle result of RunLianaBusiness connection attempt
            (State::Installer(_), Message::BusinessConnected(conn_result)) => {
                let BusinessConnectResult {
                    datadir,
                    network,
                    wallet_id,
                    email,
                    result,
                } = conn_result;

                match result {
                    Ok((backend_client, wallet, coins, user_settings)) => {
                        // Success! Create App directly
                        let config_path = datadir
                            .network_directory(network)
                            .path()
                            .join(app::config::DEFAULT_FILE_NAME);
                        let config = match app::Config::from_file(&config_path) {
                            Ok(c) => c,
                            Err(e) => {
                                tracing::warn!(
                                    "Failed to load config from {:?}, creating default: {}",
                                    config_path,
                                    e
                                );
                                // Create a minimal config for remote backend (no bitcoind)
                                app::Config::new(false)
                            }
                        };

                        // Create WalletId for the directory
                        let directory_wallet_id =
                            crate::app::settings::WalletId::new(wallet_id.clone(), None);

                        // Capture user_id before moving the backend client.
                        let user_id = backend_client.user_id().to_string();

                        // Use the trait method to create App
                        let result = S::create_app_for_remote_backend(
                            directory_wallet_id,
                            backend_client,
                            wallet,
                            coins,
                            user_settings,
                            datadir.clone(),
                            network,
                            config,
                        );

                        match result {
                            Some(Ok((app, command))) => {
                                self.state = State::App(app);
                                command.map(|msg| Message::Run(Box::new(msg)))
                            }
                            Some(Err(e)) => {
                                tracing::error!("Failed to create app: {}", e);
                                // Fall back to login flow
                                let auth_cfg = crate::app::settings::AuthConfig {
                                    user_id: Some(user_id),
                                    email,
                                    wallet_id,
                                    refresh_token: None,
                                };
                                let directory_wallet_id = crate::app::settings::WalletId::new(
                                    auth_cfg.wallet_id.clone(),
                                    None,
                                );
                                let (login, command) = login::LianaLiteLogin::new(
                                    datadir,
                                    network,
                                    directory_wallet_id,
                                    auth_cfg,
                                    I::backend_type(),
                                );
                                self.state = State::Login(Box::new(login));
                                command.map(|msg| Message::Login(Box::new(msg)))
                            }
                            None => {
                                tracing::error!("Settings type doesn't support remote backend");
                                Task::none()
                            }
                        }
                    }
                    Err(e) => {
                        // Connection failed - show error in banner and let user go back to login
                        tracing::warn!("Business connection failed, falling back to login: {}", e);
                        if let State::Installer(installer) = &mut self.state {
                            installer.set_connection_error(e.to_string(), email);
                        }
                        Task::none()
                    }
                }
            }
            _ => Task::none(),
        }
    }

    /// Opens the wallet once the upgrade dialog is done.
    fn finish_upgrade(&mut self) -> Task<Message<M>> {
        let State::Upgrade(upgrade) = &self.state else {
            error!("Bitcoin Core upgrade finished outside of the upgrade screen");
            return Task::none();
        };
        let datadir = upgrade.datadir.clone();
        let config = upgrade.config.clone();
        let network = upgrade.network;
        let settings = upgrade.wallet.clone();
        self.open_wallet(datadir, config, network, settings)
    }

    fn open_wallet(
        &mut self,
        datadir: LianaDirectory,
        config: app::Config,
        network: bitcoin::Network,
        settings: LianaWalletSettings,
    ) -> Task<Message<M>> {
        let wallet_id = settings.wallet_id();
        if let Some(auth_cfg) = settings.remote_backend_auth {
            let (login, command) = login::LianaLiteLogin::new(
                datadir,
                network,
                wallet_id,
                auth_cfg,
                I::backend_type(),
            );
            self.state = State::Login(Box::new(login));
            command.map(|msg| Message::Login(Box::new(msg)))
        } else {
            let (loader, command) = Loader::new(datadir, config, network, None, None, settings);
            self.state = State::Loader(Box::new(loader));
            command.map(|msg| Message::Load(Box::new(msg)))
        }
    }

    pub fn subscription(&self) -> Subscription<Message<M>> {
        Subscription::batch(vec![match &self.state {
            State::Installer(v) => v.subscription().map(|msg| Message::Install(Box::new(msg))),
            State::Upgrade(v) => v.subscription().map(Message::Upgrade),
            State::Loader(v) => v.subscription().map(|msg| Message::Load(Box::new(msg))),
            State::App(v) => v.subscription().map(|msg| Message::Run(Box::new(msg))),
            State::Launcher(v) => v.subscription().map(|msg| Message::Launch(Box::new(msg))),
            State::Login(_) | State::Locked(_) => Subscription::none(),
            State::_Phantom(_) => unreachable!(),
        }])
    }

    pub fn view(&self) -> Element<'_, Message<M>> {
        let now = Now::current();
        let base = match &self.state {
            State::Installer(v) => v.view().map(|msg| Message::Install(Box::new(msg))),
            State::Upgrade(v) => v.view().map(Message::Upgrade),
            State::App(v) => v.view().map(|msg| Message::Run(Box::new(msg))),
            State::Launcher(v) => v.view().map(|msg| Message::Launch(Box::new(msg))),
            State::Loader(v) => v.view().map(|msg| Message::Load(Box::new(msg))),
            State::Login(v) => v.view().map(|msg| Message::Login(Box::new(msg))),
            // Talia: before the first unlock there is nothing of the vault to
            // draw, only its lock (decided 2026-12-01).
            State::Locked(_) => {
                return match &self.lock {
                    Some(gate) => gate.view(now).map(Message::Lock),
                    None => liana_ui::widget::Column::new().into(),
                };
            }
            State::_Phantom(_) => unreachable!(),
        };
        // Talia: the lock comes back OVER the vault, never instead of it; the
        // after-setup offer stands over it the same way (decided 2026-12-01).
        match &self.lock {
            Some(gate) => {
                let layer = if gate.covered() {
                    Some((gate.view(now).map(Message::Lock), false))
                } else {
                    gate.offer_view()
                        .map(|offer| (talia_lock::screen::over(offer).map(Message::Lock), true))
                };
                match layer {
                    Some((layer, see_through)) => Cover::new(base, Some(layer))
                        .see_through(see_through)
                        .into(),
                    None => Cover::new(base, None).into(),
                }
            }
            None => base,
        }
    }

    pub fn stop(&mut self) {
        match &mut self.state {
            State::Upgrade(_) => {}
            State::Loader(s) => s.stop(),
            State::Launcher(s) => s.stop(),
            State::Installer(s) => s.stop(),
            State::App(s) => s.stop(),
            State::Login(_) | State::Locked(_) => {}
            State::_Phantom(_) => unreachable!(),
        }
    }
}

pub fn create_app_with_remote_backend(
    wallet_id: settings::WalletId,
    remote_backend: BackendWalletClient,
    wallet: api::Wallet,
    coins: ListCoinsResult,
    liana_dir: LianaDirectory,
    network: bitcoin::Network,
    config: app::Config,
) -> Result<(app::App, iced::Task<app::Message>), settings::SettingsError> {
    let network_directory = liana_dir.network_directory(network);
    let wallet_settings =
        LianaWalletSettings::from_file(&network_directory, |w| w.wallet_id() == wallet_id)?
            .ok_or_else(|| SettingsError::Unexpected(crate::t!("launcher-wallet-not-found")))?;

    // If someone modified the wallet_alias on Liana-Connect,
    // then the new alias is imported and stored in the settings file.
    if wallet.metadata.wallet_alias != wallet_settings.alias {
        if let Err(e) = tokio::runtime::Handle::current().block_on(async {
            update_settings_file(&network_directory, |mut settings: LianaSettings| {
                if let Some(w) = settings
                    .wallets
                    .iter_mut()
                    .find(|w| w.wallet_id() == wallet_id)
                {
                    w.alias = wallet.metadata.wallet_alias.clone();
                    tracing::info!("Wallet alias was changed. Settings updated.");
                }
                settings
            })
            .await
        }) {
            tracing::error!("Failed to update wallet settings with remote alias: {}", e);
        }
    }

    let (cache, wallet) = remote_vault(
        wallet_settings,
        remote_backend.user_id(),
        wallet,
        coins,
        &liana_dir,
        network,
    )
    .expect("Datadir should be conform");
    Ok(app::App::new(
        cache,
        wallet,
        config,
        Arc::new(remote_backend),
        liana_dir,
        None,
        None,
    ))
}

/// A vault on a remote backend, as the backend and this computer's settings
/// file have it.
pub fn remote_vault(
    wallet_settings: LianaWalletSettings,
    user_id: &str,
    wallet: api::Wallet,
    coins: ListCoinsResult,
    liana_dir: &LianaDirectory,
    network: bitcoin::Network,
) -> Result<(Cache, Arc<Wallet>), WalletError> {
    let hws: Vec<HardwareWalletConfig> = wallet
        .metadata
        .ledger_hmacs
        .into_iter()
        .map(|ledger_hmac| HardwareWalletConfig {
            kind: async_hwi::DeviceKind::Ledger.to_string(),
            fingerprint: ledger_hmac.fingerprint,
            token: ledger_hmac.hmac,
        })
        .collect();

    let aliases: HashMap<bitcoin::bip32::Fingerprint, String> = wallet
        .metadata
        .fingerprint_aliases
        .into_iter()
        .filter_map(|a| {
            if a.user_id == user_id {
                Some((a.fingerprint, a.alias))
            } else {
                None
            }
        })
        .collect();

    let provider_keys: HashMap<_, _> = wallet
        .metadata
        .provider_keys
        .into_iter()
        .map(|pk| (pk.fingerprint, pk.into()))
        .collect();

    let cache = Cache {
        variant: liana_ui::Variant::Liana,
        network,
        datadir_path: liana_dir.clone(),
        // We ignore last poll fields for remote backend.
        last_poll_at_startup: None,
        daemon_cache: DaemonCache {
            coins: coins.coins,
            rescan_progress: None,
            sync_progress: 1.0, // Remote backend is always synced
            blockheight: wallet.tip_height.unwrap_or(0),
            // We ignore last poll fields for remote backend.
            last_poll_timestamp: None,
            last_tick: Instant::now(),
            node_unreachable: None,
        },
        fiat_price: None,
        feerate_estimate: None,
        pane_size: std::cell::Cell::new(iced::window::Settings::default().size),
        sidebar_collapsed: app::settings::global::GlobalSettings::load_sidebar_collapsed(
            &app::settings::global::GlobalSettings::path(liana_dir),
        ),
    };
    let wallet = Wallet::new(wallet.descriptor)
        .with_name(wallet.name)
        .with_alias(wallet.metadata.wallet_alias)
        .with_pinned_at(wallet_settings.pinned_at)
        .with_key_aliases(aliases)
        // Talia: each key's device, as this computer keeps it
        // (decided 2026-12-20). It was read for a vault on the
        // client's own node only.
        .with_devices_kept_here(&wallet_settings)
        .with_provider_keys(provider_keys)
        .with_hardware_wallets(hws)
        .with_remote_backend_auth(
            wallet_settings
                .remote_backend_auth
                .expect("This is a liana-connect wallet"),
        )
        // Talia: money on unless switched off (decided 2026-11-30).
        .with_fiat_price_setting(Some(crate::app::settings::fiat::PriceSetting::in_use(
            wallet_settings.fiat_price,
        )))
        .with_privacy_mode(wallet_settings.encrypted_backup_privacy_mode)
        .load_hotsigners(liana_dir, network)?;
    Ok((cache, Arc::new(wallet)))
}

/// Connect to backend for liana-business using cached tokens.
/// This is similar to `login::connect_with_credentials` but uses the liana-business API URLs.
async fn connect_for_business(
    datadir: LianaDirectory,
    network: bitcoin::Network,
    wallet_id: String,
    user_id: Option<String>,
    email: String,
    backend_type: crate::services::connect::client::BackendType,
) -> Result<
    (
        BackendWalletClient,
        api::Wallet,
        lianad::commands::ListCoinsResult,
        api::UserSettings,
    ),
    login::Error,
> {
    use crate::app::cache::coins_to_cache;

    // Get service config
    let service_config =
        crate::services::connect::client::get_service_config(network, backend_type)
            .await
            .map_err(|e| login::Error::Unexpected(e.to_string()))?;

    // Create auth client
    let auth_client = AuthClient::new(
        service_config.auth_api_url,
        service_config.auth_api_public_key,
        email.clone(),
        backend_type.user_agent(),
    );

    // Get tokens from cache: user_id-first, then legacy-email fallback.
    let network_dir = datadir.network_directory(network);
    let cached = connect_cache::Account::from_cache_by_uid_or_email(
        &network_dir,
        user_id.as_deref(),
        &email,
    )
    .map_err(|e| match e {
        connect_cache::ConnectCacheError::NotFound => login::Error::CredentialsMissing,
        _ => e.into(),
    })?
    .ok_or(login::Error::CredentialsMissing)?;
    let mut tokens = cached.tokens;

    // Refresh if expired
    if tokens.is_expired() {
        tokens = connect_cache::update_connect_cache(
            &network_dir,
            &tokens,
            &auth_client,
            true,
            user_id.as_deref(),
        )
        .await?;
    }

    // Connect to backend
    let client =
        BackendClient::connect(auth_client, service_config.backend_api_url, tokens, network)
            .await
            .map_err(|e| login::Error::Unexpected(e.to_string()))?;

    // Find the wallet
    let wallet = client
        .list_wallets()
        .await
        .map_err(|e| login::Error::Unexpected(e.to_string()))?
        .into_iter()
        .find(|w| w.id == wallet_id)
        .ok_or_else(|| {
            login::Error::Unexpected(crate::t!(
                "launcher-wallet-id-not-found",
                wallet_id = wallet_id
            ))
        })?;

    // Wallet confirmed to belong to the connected user — safe to stamp the
    // connect-token cache with the authoritative user_id/email. The by_email
    // fallback in the cache lookup above could otherwise have produced tokens
    // for a different sub. Business settings are backend-managed, so (unlike
    // the GUI path) there is no settings.json entry to backfill — only
    // connect.json.
    if let Err(e) = connect_cache::stamp_account_identity(
        &network_dir,
        user_id.as_deref(),
        &email,
        client.user_id(),
        client.user_email(),
    )
    .await
    {
        // Non-fatal: the wallet still works for this session.
        tracing::warn!("Failed to stamp Liana-Connect cache: {}", e);
    }

    // Create wallet client
    let (wallet_client, wallet) = client.connect_wallet(wallet);

    // Get coins
    let coins = coins_to_cache(std::sync::Arc::new(wallet_client.clone()))
        .await
        .map_err(|e| login::Error::Unexpected(e.to_string()))?;

    // Get settings
    let settings = wallet_client
        .get_wallet_settings()
        .await
        .map_err(|e| login::Error::Unexpected(e.to_string()))?;

    Ok((wallet_client, wallet, coins, settings))
}

/// Talia: the vault's lock, driven through the tab as the GUI drives it
/// (decided 2026-12-01).
#[cfg(test)]
mod lock_tests {
    use super::*;
    use crate::{
        installer::{LianaInstaller, Message as InstallerMessage},
        services::connect::client::BackendType,
        talia_lock::{
            biometrics::MacAnswer,
            store::{
                tests::{quick_password, temp_vault},
                Check, PasswordAnswer,
            },
            Event, LockKind, Secret,
        },
    };

    type TestTab = Tab<LianaInstaller, LianaSettings, InstallerMessage>;

    /// A tab on the vault list, and the listed vault's settings.
    fn on_the_list(lock: Option<VaultLock>) -> (TestTab, Vault, LianaWalletSettings) {
        let vault = temp_vault("tab", lock);
        let settings = LianaWalletSettings::from_file(&vault.network_dir(), |w| {
            w.wallet_id() == vault.wallet_id
        })
        .unwrap()
        .unwrap();
        let (launcher, _) = Launcher::new(
            vault.datadir.clone(),
            Some(vault.network),
            BackendType::LianaConnect,
        );
        (
            Tab::new(1, State::Launcher(Box::new(launcher))),
            vault,
            settings,
        )
    }

    fn open(tab: &mut TestTab, vault: &Vault, settings: LianaWalletSettings) {
        let _ = tab.update(Message::Launch(Box::new(launcher::Message::Run(
            vault.datadir.clone(),
            app::Config::new(false),
            vault.network,
            settings,
        ))));
    }

    fn lock_message(tab: &mut TestTab, message: talia_lock::Message) {
        let _ = tab.update(Message::Lock(message));
    }

    /// The number the tab's lock answers carry now.
    fn generation(tab: &TestTab) -> u64 {
        tab.lock.as_ref().unwrap().generation()
    }

    /// Types a password and presses Unlock; returns the number its answer
    /// will carry.
    fn unlock_with(tab: &mut TestTab, password: &str) -> u64 {
        lock_message(
            tab,
            talia_lock::Message::PasswordEdited(Secret::new(password.into())),
        );
        let tag = generation(tab);
        lock_message(tab, talia_lock::Message::Unlock);
        tag
    }

    fn answer(vault: &Vault, check: Check) -> Result<PasswordAnswer, talia_lock::store::LockError> {
        Ok(PasswordAnswer {
            wallet_id: vault.wallet_id.clone(),
            check,
        })
    }

    fn cleanup(vault: &Vault) {
        let _ = std::fs::remove_dir_all(vault.datadir.path());
    }

    #[test]
    fn a_locked_vault_loads_nothing_before_it_is_unlocked() {
        let (mut tab, vault, settings) = on_the_list(Some(quick_password("correct horse")));
        open(&mut tab, &vault, settings);
        // Only the lock: no loader, no daemon, no sync; the tab shows the
        // vault's name alone.
        assert!(matches!(tab.state, State::Locked(_)));
        assert_eq!(tab.title(), "Family Vault");
        assert!(tab.lock.as_ref().unwrap().first_open());
        assert!(tab.cache().is_none() && tab.wallet().is_none());
        let _ = tab.view();

        // A wrong password: still nothing.
        let tag = unlock_with(&mut tab, "guess");
        let mut counted = quick_password("correct horse");
        counted.after_wrong_try(talia_lock::record::now_ms());
        lock_message(
            &mut tab,
            talia_lock::Message::Checked(tag, answer(&vault, Check::Wrong(counted))),
        );
        assert!(matches!(tab.state, State::Locked(_)));
        // The window coming and going, the Mac locking: still nothing.
        let _ = tab.on_lock_event(Event::WindowUnfocused, true);
        let _ = tab.on_lock_event(Event::MacLocked, true);
        let _ = tab.on_lock_event(Event::WindowFocused, true);
        let _ = tab.on_lock_event(Event::Tick, true);
        assert!(matches!(tab.state, State::Locked(_)));

        // The right password: only now does the vault start loading.
        let tag = unlock_with(&mut tab, "correct horse");
        lock_message(
            &mut tab,
            talia_lock::Message::Checked(tag, answer(&vault, Check::Right)),
        );
        assert!(matches!(tab.state, State::Loader(_)));
        assert!(!tab.lock.as_ref().unwrap().covered());
        cleanup(&vault);
    }

    /// The race found in review: a password checked for one vault, its
    /// answer arriving after the tab went back to the list and opened
    /// another locked vault, opens nothing.
    #[test]
    fn a_late_answer_for_one_vault_never_opens_another() {
        let (mut tab, family, settings) = on_the_list(Some(quick_password("correct horse")));
        open(&mut tab, &family, settings);
        let family_tag = unlock_with(&mut tab, "correct horse");
        // "Your vaults" while it is checked, then another locked vault.
        lock_message(&mut tab, talia_lock::Message::BackToVaults);
        assert!(matches!(tab.state, State::Launcher(_)));
        // Savings, the other vault of the same list, locked too.
        let path = family
            .network_dir()
            .path()
            .join(crate::app::settings::SETTINGS_FILE_NAME);
        let mut file: LianaSettings =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        file.wallets[1].lock = Some(quick_password("other secret"));
        std::fs::write(&path, serde_json::to_vec(&file).unwrap()).unwrap();
        let savings_settings = file.wallets[1].clone();
        let savings = Vault::new(
            family.datadir.clone(),
            family.network,
            savings_settings.wallet_id(),
            "Savings".into(),
        );
        assert_ne!(savings.wallet_id, family.wallet_id);
        open(&mut tab, &savings, savings_settings);
        assert!(matches!(tab.state, State::Locked(_)));
        // Family's right answer lands: Savings stays locked.
        lock_message(
            &mut tab,
            talia_lock::Message::Checked(family_tag, answer(&family, Check::Right)),
        );
        assert!(matches!(tab.state, State::Locked(_)));
        // Even carrying Savings' own number, an answer for Family is not
        // Savings'.
        let tag = unlock_with(&mut tab, "correct horse");
        lock_message(
            &mut tab,
            talia_lock::Message::Checked(tag, answer(&family, Check::Right)),
        );
        assert!(matches!(tab.state, State::Locked(_)));
        cleanup(&family);
    }

    #[test]
    fn a_vault_locked_by_touch_id_waits_for_it() {
        let touch = VaultLock {
            kind: LockKind::TouchId,
            ..VaultLock::default()
        };
        let (mut tab, vault, settings) = on_the_list(Some(touch));
        open(&mut tab, &vault, settings);
        assert!(matches!(tab.state, State::Locked(_)));
        let tag = generation(&tab);
        lock_message(
            &mut tab,
            talia_lock::Message::MacAnswered(tag, MacAnswer::Refused),
        );
        assert!(matches!(tab.state, State::Locked(_)));
        lock_message(&mut tab, talia_lock::Message::TouchId);
        lock_message(
            &mut tab,
            talia_lock::Message::MacAnswered(tag, MacAnswer::Passed),
        );
        assert!(matches!(tab.state, State::Loader(_)));
        cleanup(&vault);
    }

    #[test]
    fn the_lock_in_the_file_wins_over_an_older_list() {
        // The list was read before the lock was switched on elsewhere.
        let (mut tab, vault, mut settings) = on_the_list(Some(quick_password("correct horse")));
        settings.lock = None;
        open(&mut tab, &vault, settings);
        assert!(matches!(tab.state, State::Locked(_)));
        cleanup(&vault);
    }

    #[test]
    fn the_lock_in_the_list_counts_too() {
        // The file says Off (switched off elsewhere after the list was
        // read): it still asks, and then finds it off.
        let (mut tab, vault, mut settings) = on_the_list(None);
        settings.lock = Some(quick_password("correct horse"));
        open(&mut tab, &vault, settings);
        assert!(matches!(tab.state, State::Locked(_)));
        unlock_with(&mut tab, "anything");
        assert!(matches!(tab.state, State::Loader(_)));
        cleanup(&vault);
    }

    #[test]
    fn a_vault_whose_settings_cannot_be_read_does_not_open() {
        let (mut tab, vault, settings) = on_the_list(None);
        let path = vault
            .network_dir()
            .path()
            .join(crate::app::settings::SETTINGS_FILE_NAME);
        std::fs::write(&path, b"{ not json").unwrap();
        open(&mut tab, &vault, settings);
        assert!(matches!(tab.state, State::Locked(_)));
        assert_eq!(
            tab.lock.as_ref().unwrap().closed(),
            Some(talia_lock::gate::Closed::Unreadable)
        );
        // Nothing opens it; the vault list is the way out.
        unlock_with(&mut tab, "anything");
        lock_message(&mut tab, talia_lock::Message::TouchId);
        assert!(matches!(tab.state, State::Locked(_)));
        let _ = tab.view();
        lock_message(&mut tab, talia_lock::Message::BackToVaults);
        assert!(matches!(tab.state, State::Launcher(_)));
        cleanup(&vault);
    }

    #[test]
    fn a_vault_without_a_lock_opens_as_before() {
        let (mut tab, vault, settings) = on_the_list(None);
        open(&mut tab, &vault, settings);
        assert!(matches!(tab.state, State::Loader(_)));
        assert!(!tab.lock.as_ref().unwrap().covered());
        cleanup(&vault);
    }

    #[test]
    fn the_lock_comes_back_over_the_vault_and_keeps_it() {
        let mut lock = quick_password("correct horse");
        lock.lock_after = talia_lock::LockAfter::AtOnce;
        let (mut tab, vault, settings) = on_the_list(Some(lock));
        open(&mut tab, &vault, settings);
        let tag = unlock_with(&mut tab, "correct horse");
        lock_message(
            &mut tab,
            talia_lock::Message::Checked(tag, answer(&vault, Check::Right)),
        );
        let loader = |tab: &TestTab| match &tab.state {
            State::Loader(l) => l.as_ref() as *const Loader,
            _ => std::ptr::null(),
        };
        let under = loader(&tab);
        assert!(!under.is_null());

        // The Mac locks its screen: the lock comes over the vault.
        let _ = tab.on_lock_event(Event::MacLocked, true);
        assert!(tab.lock.as_ref().unwrap().covered());
        assert!(!tab.lock.as_ref().unwrap().first_open());
        // The same vault, untouched, underneath; a message for it still
        // reaches it.
        assert_eq!(loader(&tab), under);
        let _ = tab.view();
        let _ = tab.update(Message::Load(Box::new(loader::Message::View(
            loader::ViewMessage::Retry,
        ))));
        assert_eq!(loader(&tab), under);

        // Unlocked: the very same vault.
        let tag = unlock_with(&mut tab, "correct horse");
        lock_message(
            &mut tab,
            talia_lock::Message::Checked(tag, answer(&vault, Check::Right)),
        );
        assert!(!tab.lock.as_ref().unwrap().covered());
        assert_eq!(loader(&tab), under);

        // Away from the window, back at once: locked again, over the vault.
        let _ = tab.on_lock_event(Event::WindowUnfocused, true);
        let _ = tab.on_lock_event(Event::WindowFocused, true);
        assert!(tab.lock.as_ref().unwrap().covered());
        assert_eq!(loader(&tab), under);
        cleanup(&vault);
    }

    #[test]
    fn a_tab_moved_while_its_lock_waits_is_not_stuck() {
        let touch = VaultLock {
            kind: LockKind::TouchId,
            ..VaultLock::default()
        };
        let (mut tab, vault, settings) = on_the_list(Some(touch));
        open(&mut tab, &vault, settings);
        let asked = generation(&tab);
        // Split or dragged: the tab takes a new id and the prompt's answer
        // is lost.
        tab.lock_moved();
        lock_message(&mut tab, talia_lock::Message::TouchId);
        let again = generation(&tab);
        assert_ne!(asked, again);
        lock_message(
            &mut tab,
            talia_lock::Message::MacAnswered(again, MacAnswer::Passed),
        );
        assert!(matches!(tab.state, State::Loader(_)));
        cleanup(&vault);
    }

    #[test]
    fn forgot_password_on_the_lock_goes_back_to_the_vault_list() {
        let (mut tab, vault, settings) = on_the_list(Some(quick_password("correct horse")));
        open(&mut tab, &vault, settings);
        lock_message(&mut tab, talia_lock::Message::Forgot);
        lock_message(&mut tab, talia_lock::Message::BackToVaults);
        assert!(matches!(tab.state, State::Launcher(_)));
        assert!(tab.lock.is_none());
        cleanup(&vault);
    }
}
