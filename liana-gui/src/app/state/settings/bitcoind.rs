use std::convert::TryInto;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::str::FromStr;
use std::sync::Arc;

use chrono::{NaiveDate, Utc};
use iced::{clipboard, Task};
use tracing::info;

use liana::miniscript::bitcoin::Network;
use lianad::config::{BitcoinBackend, BitcoindConfig, BitcoindRpcAuth, Config, ElectrumConfig};

use liana_ui::{component::form, widget::Element};

use crate::{
    app::{
        cache::Cache,
        error::Error,
        message::Message,
        state::settings::{connect_form::ConnectForm, State},
        view::{self, settings::node::Confirm, ServerChoice},
        wallet::Wallet,
    },
    daemon::{Daemon, DaemonBackend},
    installer::step::{bitcoind_default_address, bitcoind_default_cookie_path},
    node::{
        bitcoind::{RpcAuthType, RpcAuthValues},
        electrum::is_electrum_address_valid,
        NodeType,
    },
    services::connect::client,
    talia_servers,
};

/// Talia: Settings > Server (decided 2026-12-26): the server a vault uses,
/// Liana Connect included, and the change to another one.
#[derive(Debug)]
pub struct BitcoindSettingsState {
    warning: Option<Error>,
    config_updated: bool,

    network: Network,
    /// The node of a vault on this computer.
    node: Option<NodeType>,
    on_connect: bool,
    bitcoind_is_internal: bool,
    daemon_is_external: bool,
    /// The kind of server picked, while the vault's server is being changed.
    edit: Option<ServerChoice>,
    processing: bool,

    bitcoind_settings: Option<BitcoindSettings>,
    electrum_settings: Option<ElectrumSettings>,
    /// The way to Liana Connect, of a vault that can go there.
    connect_form: Option<ConnectForm>,
    rescan_settings: RescanSetting,
}

impl BitcoindSettingsState {
    pub fn new(
        config: Option<Config>,
        cache: &Cache,
        backend: DaemonBackend,
        bitcoind_is_internal: bool,
        wallet: &Wallet,
    ) -> Self {
        let on_connect = backend.is_remote();
        let network = cache.network;
        let (bitcoind_config, electrum_config) = match config.and_then(|c| c.bitcoin_backend) {
            Some(BitcoinBackend::Bitcoind(config)) => (Some(config), None),
            Some(BitcoinBackend::Electrum(config)) => (None, Some(config)),
            None => (None, None),
        };
        let node = if bitcoind_config.is_some() {
            Some(NodeType::Bitcoind)
        } else {
            electrum_config.as_ref().map(|_| NodeType::Electrum)
        };
        let known = on_connect || node.is_some();
        BitcoindSettingsState {
            warning: None,
            config_updated: false,
            network,
            node,
            on_connect,
            bitcoind_is_internal,
            daemon_is_external: !on_connect && !backend.is_embedded(),
            edit: None,
            processing: false,
            bitcoind_settings: known.then(|| BitcoindSettings::new(network, bitcoind_config)),
            electrum_settings: known.then(|| ElectrumSettings::new(network, electrum_config)),
            connect_form: (!on_connect && client::is_on(network))
                .then(|| ConnectForm::new(network, &cache.datadir_path, wallet)),
            rescan_settings: RescanSetting::new(cache.rescan_progress()),
        }
    }

    /// The kinds of server this vault can go to. From the node Talia Desktop
    /// runs itself it goes to an Electrum server.
    fn choices(&self) -> Vec<ServerChoice> {
        let mut choices = Vec::new();
        if talia_servers::has_servers(self.network) {
            choices.push(ServerChoice::Public);
        }
        choices.push(ServerChoice::Electrum);
        if !self.bitcoind_is_internal {
            choices.push(ServerChoice::BitcoinCore);
        }
        if self.connect_form.is_some() {
            choices.push(ServerChoice::LianaConnect);
        }
        choices
    }

    /// What the change starts from: the kind of server the vault uses, where
    /// it can be picked.
    fn first_choice(&self) -> ServerChoice {
        let current = match self.node {
            Some(NodeType::Bitcoind) => Some(ServerChoice::BitcoinCore),
            Some(NodeType::Electrum)
                if self
                    .electrum_settings
                    .as_ref()
                    .is_some_and(|s| !s.is_public()) =>
            {
                Some(ServerChoice::Electrum)
            }
            _ => None,
        };
        let choices = self.choices();
        current
            .filter(|current| choices.contains(current))
            .unwrap_or(choices[0])
    }

    fn can_edit(&self) -> bool {
        !self.daemon_is_external && !self.rescan_settings.processing
    }

    /// The form of the picked server sent back its server: the vault goes to it.
    fn change(
        &mut self,
        daemon: &Arc<dyn Daemon + Sync + Send>,
        server: BitcoinBackend,
    ) -> Task<Message> {
        self.warning = None;
        if self.on_connect {
            self.processing = true;
            return Task::done(Message::LeaveConnect(Box::new(server)));
        }
        let Some(mut config) = daemon.config().cloned() else {
            return Task::none();
        };
        config.bitcoin_backend = Some(server);
        self.processing = true;
        Task::done(Message::LoadDaemonConfig(Box::new(config)))
    }
}

impl BitcoindSettingsState {
    /// Something is asked of Liana Connect: the page waits for the answer.
    fn ask_connect(&mut self, request: Option<Task<Message>>) -> Task<Message> {
        let Some(request) = request else {
            return Task::none();
        };
        self.warning = None;
        self.processing = true;
        request
    }
}

impl State for BitcoindSettingsState {
    fn update(
        &mut self,
        daemon: Arc<dyn Daemon + Sync + Send>,
        cache: &Cache,
        message: Message,
    ) -> Task<Message> {
        match message {
            Message::DaemonConfigLoaded(res) => {
                self.processing = false;
                match res {
                    Ok(()) => {
                        self.config_updated = true;
                        self.warning = None;
                        self.edit = None;
                        return Task::done(Message::View(view::Message::Settings(
                            view::SettingsMessage::EditBitcoindSettings,
                        )));
                    }
                    Err(e) => {
                        self.config_updated = false;
                        self.warning = Some(e);
                    }
                }
            }
            Message::ConnectCodeSent(res) => {
                self.processing = false;
                if let Some(form) = &mut self.connect_form {
                    self.warning = form.code_sent(res).err();
                }
            }
            Message::ConnectSignedIn(res) => {
                self.processing = false;
                match self.connect_form.as_mut().map(|form| form.signed_in(res)) {
                    Some(Ok(request)) => return self.ask_connect(request),
                    Some(Err(e)) => self.warning = Some(e),
                    None => {}
                }
            }
            Message::View(view::Message::Settings(view::SettingsMessage::ConnectForm(msg))) => {
                if !self.processing && self.edit == Some(ServerChoice::LianaConnect) {
                    let request = self.connect_form.as_mut().and_then(|form| form.edit(msg));
                    return self.ask_connect(request);
                }
            }
            Message::Info(res) => match res {
                Err(e) => self.warning = Some(e),
                Ok(info) => {
                    if info.rescan_progress == Some(1.0) {
                        self.rescan_settings.edited(true);
                    }
                }
            },
            Message::StartRescan(Err(_)) => {
                self.rescan_settings.past_possible_height = true;
                self.rescan_settings.processing = false;
            }
            Message::UpdatePanelCache(_) => {
                self.rescan_settings.processing = cache.rescan_progress().is_some_and(|p| p < 1.0);
            }
            Message::View(view::Message::Settings(view::SettingsMessage::ChooseServer(choice))) => {
                if !self.processing && self.can_edit() && self.choices().contains(&choice) {
                    self.edit = Some(choice);
                }
            }
            Message::View(view::Message::Settings(
                view::SettingsMessage::BitcoindSettings(msg)
                | view::SettingsMessage::ElectrumSettings(msg),
            )) => match msg {
                view::SettingsEditMessage::Clipboard(text) => return clipboard::write(text),
                _ if self.processing => {}
                view::SettingsEditMessage::Select => {
                    if self.can_edit() {
                        self.edit = Some(self.first_choice());
                    }
                }
                view::SettingsEditMessage::Cancel => {
                    self.edit = None;
                    self.warning = None;
                    if let Some(form) = &mut self.connect_form {
                        form.restart();
                    }
                }
                view::SettingsEditMessage::Confirm
                    if self.edit == Some(ServerChoice::LianaConnect) =>
                {
                    let request = self.connect_form.as_mut().and_then(ConnectForm::confirm);
                    return self.ask_connect(request);
                }
                view::SettingsEditMessage::Confirm => {
                    let server = match self.edit {
                        Some(ServerChoice::BitcoinCore) => self
                            .bitcoind_settings
                            .as_mut()
                            .and_then(BitcoindSettings::server),
                        Some(ServerChoice::Electrum) => self
                            .electrum_settings
                            .as_mut()
                            .and_then(ElectrumSettings::own_server),
                        Some(ServerChoice::Public) => self
                            .electrum_settings
                            .as_ref()
                            .and_then(ElectrumSettings::public_server),
                        Some(ServerChoice::LianaConnect) | None => None,
                    };
                    if let Some(server) = server {
                        return self.change(&daemon, server);
                    }
                }
                msg => match self.edit {
                    Some(ServerChoice::BitcoinCore) => {
                        if let Some(settings) = &mut self.bitcoind_settings {
                            settings.edit(msg);
                        }
                    }
                    Some(ServerChoice::Public | ServerChoice::Electrum) => {
                        if let Some(settings) = &mut self.electrum_settings {
                            settings.edit(msg);
                        }
                    }
                    Some(ServerChoice::LianaConnect) | None => {}
                },
            },
            Message::View(view::Message::Settings(view::SettingsMessage::RescanSettings(msg))) => {
                return self.rescan_settings.update(daemon, cache, msg);
            }
            _ => {}
        };
        Task::none()
    }

    fn view<'a>(&'a self, cache: &'a Cache) -> Element<'a, view::Message> {
        let electrum = |msg| view::Message::Settings(view::SettingsMessage::ElectrumSettings(msg));
        let bitcoind = |msg| view::Message::Settings(view::SettingsMessage::BitcoindSettings(msg));
        let connect = |msg| view::Message::Settings(view::SettingsMessage::ConnectForm(msg));
        let mut panels = Vec::new();
        if let (Some(core_settings), Some(electrum_settings)) =
            (&self.bitcoind_settings, &self.electrum_settings)
        {
            // Talia: a node that cannot be reached is not running.
            let running = Some(cache.blockheight() != 0 && cache.node_unreachable().is_none());
            panels.push(match (self.edit, self.node) {
                (Some(choice), _) => {
                    let form = match choice {
                        ServerChoice::Public => view::settings::node::public_form(
                            self.network,
                            electrum_settings.public,
                        )
                        .map(electrum),
                        ServerChoice::Electrum => view::settings::node::electrum_form(
                            &electrum_settings.addr,
                            electrum_settings.validate_domain,
                        )
                        .map(electrum),
                        ServerChoice::BitcoinCore => view::settings::node::bitcoind_form(
                            &core_settings.addr,
                            &core_settings.rpc_auth_vals,
                            &core_settings.selected_auth_type,
                        )
                        .map(bitcoind),
                        ServerChoice::LianaConnect => match &self.connect_form {
                            Some(form) => form.view(self.processing).map(connect),
                            None => iced::widget::Space::new().into(),
                        },
                    };
                    let confirm = match (choice, &self.connect_form) {
                        (ServerChoice::LianaConnect, Some(form)) => form.next(),
                        _ => (Confirm::Save, true),
                    };
                    view::settings::node::change_server(
                        &self.choices(),
                        choice,
                        form,
                        self.on_connect,
                        choice == ServerChoice::BitcoinCore
                            && self.node != Some(NodeType::Bitcoind),
                        confirm,
                        self.processing,
                    )
                }
                (None, Some(NodeType::Bitcoind)) => view::settings::node::bitcoind(
                    self.network,
                    core_settings.config.as_ref(),
                    cache.blockheight(),
                    running,
                    self.can_edit(),
                )
                .map(bitcoind),
                (None, Some(NodeType::Electrum)) => view::settings::node::electrum(
                    self.network,
                    electrum_settings.config.as_ref(),
                    cache.blockheight(),
                    running,
                    self.can_edit(),
                )
                .map(electrum),
                (None, None) => {
                    view::settings::node::liana_connect(self.network, cache.blockheight())
                        .map(electrum)
                }
            });
        }
        if !self.on_connect {
            // Talia: a rescan needs the node (decided 2026-11-30).
            let can_do_rescan = !self.rescan_settings.processing
                && self.edit.is_none()
                && cache.node_unreachable().is_none();
            panels.push(
                self.rescan_settings
                    .view(cache, can_do_rescan)
                    .map(|msg| view::Message::Settings(view::SettingsMessage::RescanSettings(msg))),
            );
        }
        view::settings::node::bitcoind_settings(cache, self.warning.as_ref(), panels)
    }
}

impl From<BitcoindSettingsState> for Box<dyn State> {
    fn from(s: BitcoindSettingsState) -> Box<dyn State> {
        Box::new(s)
    }
}

/// A Bitcoin Core node: the one the vault uses, if it does, and the form.
#[derive(Debug)]
pub struct BitcoindSettings {
    config: Option<BitcoindConfig>,
    rpc_auth_vals: RpcAuthValues,
    selected_auth_type: RpcAuthType,
    addr: form::Value<String>,
}

fn valid(value: String) -> form::Value<String> {
    form::Value {
        valid: true,
        warning: None,
        value,
    }
}

impl BitcoindSettings {
    /// Without a node of the vault, the form starts as setup's does.
    fn new(network: Network, config: Option<BitcoindConfig>) -> BitcoindSettings {
        let mut rpc_auth_vals = RpcAuthValues {
            cookie_path: form::Value::default(),
            user: form::Value::default(),
            password: form::Value::default(),
        };
        let selected_auth_type = match config.as_ref().map(|config| &config.rpc_auth) {
            Some(BitcoindRpcAuth::UserPass(user, password)) => {
                rpc_auth_vals.user = valid(user.clone());
                rpc_auth_vals.password = valid(password.clone());
                RpcAuthType::UserPass
            }
            Some(BitcoindRpcAuth::CookieFile(path)) => {
                rpc_auth_vals.cookie_path = valid(path.to_string_lossy().to_string());
                RpcAuthType::CookieFile
            }
            None => {
                rpc_auth_vals.cookie_path =
                    valid(bitcoind_default_cookie_path(&network).unwrap_or_default());
                RpcAuthType::CookieFile
            }
        };
        let addr = match &config {
            Some(config) => config.addr.to_string(),
            None => bitcoind_default_address(&network),
        };
        BitcoindSettings {
            config,
            rpc_auth_vals,
            selected_auth_type,
            addr: valid(addr),
        }
    }

    fn edit(&mut self, message: view::SettingsEditMessage) {
        match message {
            view::SettingsEditMessage::FieldEdited(field, value) => match field {
                "socket_address" => self.addr.value = value,
                "cookie_file_path" => self.rpc_auth_vals.cookie_path.value = value,
                "user" => self.rpc_auth_vals.user.value = value,
                "password" => self.rpc_auth_vals.password.value = value,
                _ => {}
            },
            view::SettingsEditMessage::BitcoindRpcAuthTypeSelected(auth_type) => {
                self.selected_auth_type = auth_type;
            }
            _ => {}
        }
    }

    /// The node as typed, if it can be one.
    fn server(&mut self) -> Option<BitcoinBackend> {
        let addr = SocketAddr::from_str(&self.addr.value);
        self.addr.valid = addr.is_ok();
        let rpc_auth = match self.selected_auth_type {
            RpcAuthType::CookieFile => {
                BitcoindRpcAuth::CookieFile(PathBuf::from(&self.rpc_auth_vals.cookie_path.value))
            }
            RpcAuthType::UserPass => BitcoindRpcAuth::UserPass(
                self.rpc_auth_vals.user.value.clone(),
                self.rpc_auth_vals.password.value.clone(),
            ),
        };
        Some(BitcoinBackend::Bitcoind(BitcoindConfig {
            rpc_auth,
            addr: addr.ok()?,
        }))
    }
}

/// An Electrum server: the one the vault uses, if it does, and the forms, one
/// of Talia's public servers or one's own.
#[derive(Debug)]
pub struct ElectrumSettings {
    config: Option<ElectrumConfig>,
    public: Option<&'static str>,
    addr: form::Value<String>,
    validate_domain: bool,
    network: Network,
}

impl ElectrumSettings {
    fn new(network: Network, config: Option<ElectrumConfig>) -> ElectrumSettings {
        let listed = config
            .as_ref()
            .and_then(|config| talia_servers::listed(network, &config.addr));
        let own = config.as_ref().filter(|_| listed.is_none());
        ElectrumSettings {
            public: listed.or_else(|| talia_servers::servers(network).first().copied()),
            addr: valid(own.map(|own| own.addr.clone()).unwrap_or_default()),
            validate_domain: own.is_none_or(|own| own.validate_domain),
            config,
            network,
        }
    }

    /// Whether the vault uses one of Talia's public servers now.
    fn is_public(&self) -> bool {
        self.config
            .as_ref()
            .is_some_and(|config| talia_servers::listed(self.network, &config.addr).is_some())
    }

    fn edit(&mut self, message: view::SettingsEditMessage) {
        match message {
            view::SettingsEditMessage::FieldEdited("address", value) => {
                self.addr.valid = is_electrum_address_valid(&value);
                self.addr.value = value;
            }
            view::SettingsEditMessage::FieldEdited("public_server", value) => {
                // One of the listed public servers, picked (decided 2026-11-30).
                self.public = talia_servers::listed(self.network, &value);
            }
            view::SettingsEditMessage::ValidateDomainEdited(b) => self.validate_domain = b,
            _ => {}
        }
    }

    fn public_server(&self) -> Option<BitcoinBackend> {
        self.public
            .map(|server| BitcoinBackend::Electrum(talia_servers::electrum_config(server)))
    }

    /// The server as typed, if it can be one. A listed public server is always
    /// saved with its certificate checked (decided 2026-11-30).
    fn own_server(&mut self) -> Option<BitcoinBackend> {
        self.addr.valid = is_electrum_address_valid(&self.addr.value);
        self.addr.valid.then(|| {
            BitcoinBackend::Electrum(
                match talia_servers::listed(self.network, &self.addr.value) {
                    Some(server) => talia_servers::electrum_config(server),
                    None => ElectrumConfig {
                        addr: self.addr.value.clone(),
                        validate_domain: self.validate_domain,
                    },
                },
            )
        })
    }
}

#[derive(Debug, Default)]
pub struct RescanSetting {
    processing: bool,
    success: bool,
    year: form::Value<String>,
    month: form::Value<String>,
    day: form::Value<String>,
    invalid_date: bool,
    future_date: bool,
    past_possible_height: bool,
}

impl RescanSetting {
    pub fn new(rescan_progress: Option<f64>) -> Self {
        Self {
            processing: if let Some(progress) = rescan_progress {
                progress < 1.0
            } else {
                false
            },
            ..Default::default()
        }
    }
}

impl RescanSetting {
    fn edited(&mut self, success: bool) {
        self.processing = false;
        self.success = success;
    }

    fn update(
        &mut self,
        daemon: Arc<dyn Daemon + Sync + Send>,
        cache: &Cache,
        message: view::SettingsEditMessage,
    ) -> Task<Message> {
        match message {
            view::SettingsEditMessage::FieldEdited(field, value) => {
                self.invalid_date = false;
                self.future_date = false;
                self.past_possible_height = false;
                if !self.processing && (value.is_empty() || u32::from_str(&value).is_ok()) {
                    match field {
                        "rescan_year" => self.year.value = value,
                        "rescan_month" => self.month.value = value,
                        "rescan_day" => self.day.value = value,
                        _ => {}
                    }
                }
            }
            view::SettingsEditMessage::Confirm => {
                let t = if let Some(date) = NaiveDate::from_ymd_opt(
                    i32::from_str(&self.year.value).unwrap_or(1),
                    u32::from_str(&self.month.value).unwrap_or(1),
                    u32::from_str(&self.day.value).unwrap_or(1),
                )
                .and_then(|d| d.and_hms_opt(0, 0, 0))
                .map(|d| d.and_utc().timestamp())
                {
                    match cache.network {
                        Network::Bitcoin => {
                            if date < MAINNET_GENESIS_BLOCK_TIMESTAMP {
                                info!("Date {} prior to genesis block, using genesis block timestamp {}", date, MAINNET_GENESIS_BLOCK_TIMESTAMP);

                                MAINNET_GENESIS_BLOCK_TIMESTAMP
                            } else {
                                date
                            }
                        }
                        Network::Testnet => {
                            if date < TESTNET3_GENESIS_BLOCK_TIMESTAMP {
                                info!("Date {} prior to genesis block, using genesis block timestamp {}", date, TESTNET3_GENESIS_BLOCK_TIMESTAMP);
                                TESTNET3_GENESIS_BLOCK_TIMESTAMP
                            } else {
                                date
                            }
                        }
                        Network::Testnet4 => {
                            if date < TESTNET4_GENESIS_BLOCK_TIMESTAMP {
                                info!("Date {} prior to genesis block, using genesis block timestamp {}", date, TESTNET4_GENESIS_BLOCK_TIMESTAMP);
                                TESTNET4_GENESIS_BLOCK_TIMESTAMP
                            } else {
                                date
                            }
                        }
                        Network::Signet => {
                            if date < SIGNET_GENESIS_BLOCK_TIMESTAMP {
                                info!("Date {} prior to genesis block, using genesis block timestamp {}", date, SIGNET_GENESIS_BLOCK_TIMESTAMP);
                                SIGNET_GENESIS_BLOCK_TIMESTAMP
                            } else {
                                date
                            }
                        }
                        // We expect regtest user to not use genesis block timestamp inferior to
                        // the mainnet one.
                        // Network is a non exhaustive enum, that is why the _.
                        _ => {
                            if date < MAINNET_GENESIS_BLOCK_TIMESTAMP {
                                info!("Date {} prior to genesis block, using genesis block timestamp {}", date, MAINNET_GENESIS_BLOCK_TIMESTAMP);
                                MAINNET_GENESIS_BLOCK_TIMESTAMP
                            } else {
                                date
                            }
                        }
                    }
                } else {
                    self.invalid_date = true;
                    return Task::none();
                };
                if t > Utc::now().timestamp() {
                    self.future_date = true;
                    return Task::none();
                }
                self.processing = true;
                info!("Asking daemon to rescan with timestamp: {}", t);
                return Task::perform(
                    async move {
                        daemon.start_rescan(t.try_into().expect("t cannot be inferior to 0 otherwise genesis block timestamp is chosen"))
                            .await
                            .map_err(|e| e.into())
                    },
                    Message::StartRescan,
                );
            }
            _ => {}
        };
        Task::none()
    }

    fn view<'a>(&self, cache: &'a Cache, can_edit: bool) -> Element<'a, view::SettingsEditMessage> {
        view::settings::node::rescan(
            &self.year,
            &self.month,
            &self.day,
            cache.rescan_progress(),
            self.success,
            self.processing,
            can_edit,
            self.invalid_date,
            self.past_possible_height,
            self.future_date,
        )
    }
}

/// Use bitcoin-cli getblock $(bitcoin-cli getblockhash 0) | jq .time
const MAINNET_GENESIS_BLOCK_TIMESTAMP: i64 = 1231006505;
const TESTNET3_GENESIS_BLOCK_TIMESTAMP: i64 = 1296688602;
const TESTNET4_GENESIS_BLOCK_TIMESTAMP: i64 = 1714777860;
const SIGNET_GENESIS_BLOCK_TIMESTAMP: i64 = 1598918400;

#[cfg(test)]
mod tests {
    use iced::futures::StreamExt;
    use iced_runtime::{task::into_stream, Action};
    use liana::{descriptors::LianaDescriptor, temp_dir::TempDir};
    use view::SettingsEditMessage as Edit;

    use super::*;
    use crate::{
        app::{talia_server::sign_in::SignedIn, view::ConnectFormMessage},
        daemon::embedded::{
            test_vault::{bitcoind_away, config, create, DESCRIPTOR},
            EmbeddedDaemon,
        },
        dir::LianaDirectory,
        t,
        utils::mock_connect::{MockConnect, CODE, EMAIL, USER, WALLET},
    };

    const OWN: &str = "ssl://electrum.example.com:50002";

    fn cache(network: Network) -> Cache {
        Cache {
            network,
            ..Cache::default()
        }
    }

    fn electrum(addr: &str, validate_domain: bool) -> BitcoinBackend {
        BitcoinBackend::Electrum(ElectrumConfig {
            addr: addr.to_string(),
            validate_domain,
        })
    }

    fn wallet() -> Wallet {
        Wallet::new(LianaDescriptor::from_str(DESCRIPTOR).unwrap())
    }

    /// The page of a vault on this computer that uses `server`.
    fn page(network: Network, server: BitcoinBackend, managed: bool) -> BitcoindSettingsState {
        let mut config = config(std::path::Path::new("/nowhere"), server);
        config.bitcoin_config.network = network;
        BitcoindSettingsState::new(
            Some(config),
            &cache(network),
            DaemonBackend::EmbeddedLianad(None),
            managed,
            &wallet(),
        )
    }

    fn connect_page(network: Network) -> BitcoindSettingsState {
        let remote = DaemonBackend::RemoteBackend;
        BitcoindSettingsState::new(None, &cache(network), remote, false, &wallet())
    }

    type Vault = Arc<dyn Daemon + Sync + Send>;

    async fn send(
        page: &mut BitcoindSettingsState,
        vault: &Vault,
        message: view::SettingsMessage,
    ) -> Vec<Message> {
        let message = Message::View(view::Message::Settings(message));
        let task = page.update(vault.clone(), &cache(page.network), message);
        let mut sent = Vec::new();
        if let Some(mut stream) = into_stream(task) {
            while let Some(action) = stream.next().await {
                if let Action::Output(message) = action {
                    sent.push(message);
                }
            }
        }
        sent
    }

    async fn edit(page: &mut BitcoindSettingsState, vault: &Vault, message: Edit) -> Vec<Message> {
        send(
            page,
            vault,
            view::SettingsMessage::ElectrumSettings(message),
        )
        .await
    }

    async fn choose(page: &mut BitcoindSettingsState, vault: &Vault, choice: ServerChoice) {
        let sent = send(page, vault, view::SettingsMessage::ChooseServer(choice)).await;
        assert!(sent.is_empty());
    }

    /// The server a vault on Liana Connect leaves for.
    fn leaves_for(sent: &[Message]) -> &BitcoinBackend {
        match sent {
            [Message::LeaveConnect(server)] => server,
            sent => panic!("{:?}", sent),
        }
    }

    #[test]
    fn every_vault_is_offered_the_servers_it_can_use() {
        use ServerChoice::{BitcoinCore, Electrum, LianaConnect, Public};
        let node = || bitcoind_away(std::path::Path::new("/nowhere"));
        let public = talia_servers::servers(Network::Bitcoin)[1];

        // Where the change starts from is what the vault uses.
        let page = |server, managed| page(Network::Bitcoin, server, managed);
        let on_connect = connect_page(Network::Bitcoin);
        assert_eq!(on_connect.choices(), [Public, Electrum, BitcoinCore]);
        assert_eq!(on_connect.first_choice(), Public);
        for (page, first) in [
            (page(electrum(public, true), false), Public),
            (page(electrum(OWN, true), false), Electrum),
            (page(node(), false), BitcoinCore),
        ] {
            assert_eq!(
                page.choices(),
                [Public, Electrum, BitcoinCore, LianaConnect]
            );
            assert_eq!(page.first_choice(), first);
            assert!(page.can_edit());
        }
        // The node Talia Desktop runs is not one to type in.
        let managed = page(node(), true);
        assert_eq!(managed.choices(), [Public, Electrum, LianaConnect]);
        assert_eq!(managed.first_choice(), Public);
        // A network without public servers.
        let regtest = connect_page(Network::Regtest);
        assert_eq!(regtest.choices(), [Electrum, BitcoinCore]);
        assert_eq!(regtest.first_choice(), Electrum);
    }

    #[tokio::test]
    async fn a_connect_vault_leaves_for_the_server_picked() {
        let (vault, _) = MockConnect::default()
            .open(DESCRIPTOR, Network::Bitcoin)
            .await;
        let vault: Vault = vault;
        let servers = talia_servers::servers(Network::Bitcoin);

        // The first public server is picked already, another one with a click.
        for (click, server) in [(None, servers[0]), (Some(servers[2]), servers[2])] {
            let mut page = connect_page(Network::Bitcoin);
            edit(&mut page, &vault, Edit::Select).await;
            if let Some(click) = click {
                let click = Edit::FieldEdited("public_server", click.to_string());
                edit(&mut page, &vault, click).await;
            }
            let sent = edit(&mut page, &vault, Edit::Confirm).await;
            assert_eq!(
                format!("{:?}", leaves_for(&sent)),
                format!("{:?}", electrum(server, true))
            );
            // Once is enough, and nothing changes while it moves.
            assert!(page.processing);
            assert!(edit(&mut page, &vault, Edit::Confirm).await.is_empty());
            choose(&mut page, &vault, ServerChoice::Electrum).await;
            edit(&mut page, &vault, Edit::Cancel).await;
            assert_eq!(page.edit, Some(ServerChoice::Public));
        }

        // An own server, once it can be one.
        let mut page = connect_page(Network::Bitcoin);
        edit(&mut page, &vault, Edit::Select).await;
        choose(&mut page, &vault, ServerChoice::Electrum).await;
        for not_one in ["", "electrum.example.com"] {
            let typed = Edit::FieldEdited("address", not_one.to_string());
            edit(&mut page, &vault, typed).await;
            assert!(edit(&mut page, &vault, Edit::Confirm).await.is_empty());
            assert!(!page.processing);
            assert!(!page.electrum_settings.as_ref().unwrap().addr.valid);
        }
        let typed = Edit::FieldEdited("address", OWN.to_string());
        edit(&mut page, &vault, typed).await;
        edit(&mut page, &vault, Edit::ValidateDomainEdited(false)).await;
        let sent = edit(&mut page, &vault, Edit::Confirm).await;
        assert_eq!(
            format!("{:?}", leaves_for(&sent)),
            format!("{:?}", electrum(OWN, false))
        );

        // An own node.
        let mut page = connect_page(Network::Bitcoin);
        edit(&mut page, &vault, Edit::Select).await;
        choose(&mut page, &vault, ServerChoice::BitcoinCore).await;
        let typed = Edit::FieldEdited("socket_address", "10.0.0.2".to_string());
        edit(&mut page, &vault, typed).await;
        assert!(edit(&mut page, &vault, Edit::Confirm).await.is_empty());
        for (field, value) in [
            ("socket_address", "10.0.0.2:8332"),
            ("user", "me"),
            ("password", "secret"),
        ] {
            let typed = Edit::FieldEdited(field, value.to_string());
            edit(&mut page, &vault, typed).await;
        }
        let password = Edit::BitcoindRpcAuthTypeSelected(RpcAuthType::UserPass);
        edit(&mut page, &vault, password).await;
        let sent = edit(&mut page, &vault, Edit::Confirm).await;
        let BitcoinBackend::Bitcoind(node) = leaves_for(&sent) else {
            panic!("not a node");
        };
        assert_eq!(node.addr.to_string(), "10.0.0.2:8332");
        assert!(node.rpc_auth == BitcoindRpcAuth::UserPass("me".into(), "secret".into()));
    }

    #[tokio::test]
    async fn a_vault_here_changes_only_its_server() {
        let dir = TempDir::new();
        let config = config(dir.path(), bitcoind_away(dir.path()));
        create(&config);
        let vault: Vault = Arc::new(EmbeddedDaemon::start_or_offline(config.clone()).unwrap());
        let mut page = BitcoindSettingsState::new(
            Some(config.clone()),
            &cache(Network::Bitcoin),
            vault.backend(),
            false,
            &wallet(),
        );
        edit(&mut page, &vault, Edit::Select).await;
        choose(&mut page, &vault, ServerChoice::Public).await;
        let sent = edit(&mut page, &vault, Edit::Confirm).await;
        let [Message::LoadDaemonConfig(new)] = &sent[..] else {
            panic!("{:?}", sent);
        };
        let mut expected = config;
        let public = talia_servers::servers(Network::Bitcoin)[0];
        expected.bitcoin_backend = Some(electrum(public, true));
        assert_eq!(format!("{new:?}"), format!("{expected:?}"));

        // A server that does not answer leaves the form as it was filled in.
        let failed = Message::DaemonConfigLoaded(Err(Error::Config("away".to_string())));
        let _ = page.update(vault.clone(), &cache(Network::Bitcoin), failed);
        assert!(!page.processing && page.warning.is_some());
        assert_eq!(page.edit, Some(ServerChoice::Public));
        // Cancelling goes back to the page without the message.
        edit(&mut page, &vault, Edit::Cancel).await;
        assert!(page.edit.is_none() && page.warning.is_none());
        vault.stop().await.unwrap();
    }
    /// A vault on this computer, and Liana Connect's answers to it.
    struct ToConnect {
        dir: TempDir,
        vault: Vault,
        page: BitcoindSettingsState,
    }

    impl ToConnect {
        /// The page with "Liana Connect" picked, and these sign-ins kept.
        async fn new(vault: &Vault, kept: &[i64]) -> Self {
            let dir = TempDir::new();
            let network_dir =
                LianaDirectory::new(dir.path().to_path_buf()).network_directory(Network::Signet);
            network_dir.init().unwrap();
            let accounts: Vec<_> = kept
                .iter()
                .map(|expires_at| {
                    serde_json::json!({ "user_id": USER, "email": EMAIL, "tokens": {
                        "access_token": "test", "expires_at": expires_at, "refresh_token": "test",
                    }})
                })
                .collect();
            let content = serde_json::json!({ "accounts": accounts }).to_string();
            std::fs::write(network_dir.path().join("connect.json"), content).unwrap();
            let mut cache = cache(Network::Signet);
            cache.datadir_path = LianaDirectory::new(dir.path().to_path_buf());
            let mut config = config(dir.path(), electrum(OWN, true));
            config.bitcoin_config.network = Network::Signet;
            let backend = DaemonBackend::EmbeddedLianad(None);
            let page = BitcoindSettingsState::new(Some(config), &cache, backend, false, &wallet());
            let mut to_connect = Self {
                dir,
                vault: vault.clone(),
                page,
            };
            to_connect.pick().await;
            to_connect
        }

        async fn pick(&mut self) {
            edit(&mut self.page, &self.vault, Edit::Select).await;
            choose(&mut self.page, &self.vault, ServerChoice::LianaConnect).await;
        }

        fn next(&self) -> (Confirm, bool) {
            self.page.connect_form.as_ref().unwrap().next()
        }

        /// What the page does with Liana Connect's answers, until it has
        /// nothing more to ask: the last message is not one for the page.
        async fn answered(&mut self, mut sent: Vec<Message>) -> Option<SignedIn> {
            while let Some(message) = sent.pop() {
                assert!(sent.is_empty() && self.page.processing);
                if let Message::JoinConnect(signed_in) = message {
                    return Some(*signed_in);
                }
                let task = self
                    .page
                    .update(self.vault.clone(), &cache(Network::Signet), message);
                if let Some(mut stream) = into_stream(task) {
                    while let Some(action) = stream.next().await {
                        if let Action::Output(message) = action {
                            sent.push(message);
                        }
                    }
                }
            }
            assert!(!self.page.processing);
            None
        }

        async fn form(&mut self, message: ConnectFormMessage) -> Option<SignedIn> {
            let message = view::SettingsMessage::ConnectForm(message);
            let sent = send(&mut self.page, &self.vault, message).await;
            self.answered(sent).await
        }

        async fn confirm(&mut self) -> Option<SignedIn> {
            let sent = edit(&mut self.page, &self.vault, Edit::Confirm).await;
            self.answered(sent).await
        }

        fn warning(&self) -> Option<String> {
            self.page.warning.as_ref().map(Error::to_string)
        }

        fn failed(&mut self) {
            let failed = Message::DaemonConfigLoaded(Err(Error::Config("away".to_string())));
            let _ = self
                .page
                .update(self.vault.clone(), &cache(Network::Signet), failed);
            assert!(!self.page.processing);
        }
    }

    #[tokio::test]
    async fn a_vault_signs_in_to_liana_connect() {
        use ConnectFormMessage::{ChangeEmail, CodeEdited, EmailEdited, Pick, ResendCode, Submit};
        let (account, server) = MockConnect::default()
            .start(DESCRIPTOR, Network::Signet)
            .await;
        let url = server.lock().unwrap().url();
        std::env::set_var("LIANALITE_SIGNET_API_URL", url);
        let copy = account.list_wallets().await.unwrap().remove(0);
        let vault: Vault = Arc::new(account.connect_wallet(copy).0);
        let codes_sent = || {
            let server = server.lock().unwrap();
            let mut requests = server.requests.lock().unwrap();
            let sent = requests.iter().filter(|r| r.contains("/otp")).count();
            requests.clear();
            sent
        };
        let expired = t!("lianalite-token-expired");

        // Nothing kept here: an email, then its code.
        let mut page = ToConnect::new(&vault, &[]).await;
        assert_eq!(page.next(), (Confirm::SendCode, false));
        for not_one in ["", "test", "test@example"] {
            page.form(EmailEdited(not_one.to_string())).await;
            assert_eq!(page.next(), (Confirm::SendCode, false));
            assert!(page.confirm().await.is_none());
        }
        assert_eq!(codes_sent(), 0);
        page.form(EmailEdited(EMAIL.to_string())).await;
        assert_eq!(page.next(), (Confirm::SendCode, true));
        // A code that cannot be sent leaves the page as it is.
        server.lock().unwrap().refuse = Some("POST /auth/v1/otp".to_string());
        assert!(page.confirm().await.is_none());
        assert!(page.warning().is_some());
        assert_eq!(page.next(), (Confirm::SendCode, true));
        server.lock().unwrap().refuse = None;
        assert!(page.confirm().await.is_none());
        assert_eq!(page.warning(), None);
        assert_eq!(page.next(), (Confirm::SignIn, false));
        assert!(page.form(CodeEdited("12345".to_string())).await.is_none());
        assert_eq!(page.warning(), None);
        // A wrong code, a new one, and the right one.
        assert!(page.form(CodeEdited("000000".to_string())).await.is_none());
        assert_eq!(page.warning(), Some(expired));
        assert_eq!(page.next(), (Confirm::SignIn, true));
        assert!(page.form(ResendCode).await.is_none());
        assert_eq!((page.warning(), codes_sent()), (None, 3));
        let signed_in = page.form(CodeEdited(CODE.to_string())).await.unwrap();
        assert_eq!(signed_in.copy.unwrap().id, WALLET);
        // The vault could not go: the next try takes no other code.
        page.failed();
        assert_eq!(page.next(), (Confirm::Save, true));
        assert!(page.confirm().await.unwrap().copy.is_some());
        assert_eq!(codes_sent(), 0);
        // It is on its way: nothing else is asked.
        assert!(page.page.processing);
        let sent = edit(&mut page.page, &vault, Edit::Confirm).await;
        assert!(sent.is_empty());
        // Cancelling starts anew, with the email that was typed.
        page.failed();
        edit(&mut page.page, &vault, Edit::Cancel).await;
        page.pick().await;
        assert_eq!(page.next(), (Confirm::SendCode, true));

        // An account without the vault is shown before anything is put there.
        server.lock().unwrap().no_vault = true;
        page.form(Submit).await;
        assert!(page.form(CodeEdited(CODE.to_string())).await.is_none());
        assert_eq!((page.warning(), page.next()), (None, (Confirm::Save, true)));
        assert!(page.confirm().await.unwrap().copy.is_none());
        page.failed();
        page.form(ChangeEmail).await;
        assert_eq!(page.next(), (Confirm::SendCode, true));
        server.lock().unwrap().no_vault = false;
        codes_sent();

        // A sign-in kept here needs no code.
        let mut page = ToConnect::new(&vault, &[i64::MAX]).await;
        assert_eq!(page.next(), (Confirm::Save, true));
        assert!(page.confirm().await.unwrap().copy.is_some());
        assert_eq!(codes_sent(), 0);
        page.failed();
        page.form(ChangeEmail).await;
        assert_eq!(page.next(), (Confirm::SendCode, false));
        page.form(Pick(Some(EMAIL.to_string()))).await;
        assert_eq!(page.next(), (Confirm::Save, true));

        // One that is over is asked for a code, of the same email.
        server.lock().unwrap().session_over = true;
        for expires_at in [i64::MAX, 0] {
            let mut page = ToConnect::new(&vault, &[expires_at]).await;
            assert!(page.confirm().await.is_none());
            assert_eq!((page.warning(), codes_sent()), (None, 1));
            assert_eq!(page.next(), (Confirm::SignIn, false));
            let signed_in = page.form(CodeEdited(CODE.to_string())).await.unwrap();
            assert_eq!(signed_in.account.user_email(), EMAIL);
            assert!(page.dir.path().exists());
        }
    }
}
