pub mod descriptor;
pub mod import_descriptor;
pub mod talia_scan;

mod backend;
mod mnemonic;
mod node;
mod share_xpubs;
mod wallet_alias;

pub(crate) use node::bitcoind::{
    bitcoind_default_address, bitcoind_default_cookie_path, install_bitcoind,
};
pub use node::{
    bitcoind::{DownloadState, InstallState, InternalBitcoindStep, SelectBitcoindTypeStep},
    DefineNode,
};

pub use descriptor::{
    editor::template::{ChooseDescriptorTemplate, DescriptorTemplateDescription},
    editor::DefineDescriptor,
    BackupDescriptor, ImportDescriptor, RegisterDescriptor,
};

pub use backend::{ChooseBackend, ImportRemoteWallet, RemoteBackendLogin};
pub use mnemonic::{BackupMnemonic, RecoverMnemonic};
pub use share_xpubs::ShareXpubs;
use tracing::warn;
pub use wallet_alias::WalletAlias;

use std::collections::HashMap;

use iced::{Subscription, Task};
use liana::miniscript::bitcoin::Network;

use liana_ui::widget::*;

use crate::{
    app::settings::{ProviderKey, WalletSettings},
    backup::Backup,
    hw::HardwareWallets,
    installer::{
        context::{Context, DescriptorTemplate},
        message::Message,
        talia_built::{Facts, VaultBuilt},
        view,
    },
    node::bitcoind::Bitcoind,
    services::connect::client::BackendType,
};

pub trait Step {
    fn update(&mut self, _hws: &mut HardwareWallets, _message: Message) -> Task<Message> {
        Task::none()
    }
    fn subscription(&self, _hws: &HardwareWallets) -> Subscription<Message> {
        Subscription::none()
    }
    fn view<'a>(
        &'a self,
        _hws: &'a HardwareWallets,
        progress: (usize, usize),
        network: Network,
        email: Option<&'a str>,
    ) -> Element<'a, Message>;

    fn load_context(&mut self, _ctx: &Context) {}
    fn load(&self) -> Task<Message> {
        Task::none()
    }
    fn skip(&self, _ctx: &Context) -> bool {
        false
    }
    fn apply(&mut self, _ctx: &mut Context) -> bool {
        true
    }
    fn revert(&self, _ctx: &mut Context) {}
    fn stop(&mut self) {}
    /// Talia: whether this step waits for 21st Capital's keys from the
    /// website (decided 2026-12-01). Their answer reaches it whichever step
    /// shows: the client may go back while the website is open.
    fn waits_for_keys(&self) -> bool {
        false
    }
    /// Talia: the template whose 21st Capital keys this step holds, fetched
    /// from the website (decided 2026-12-01). Picking another template
    /// drops them, and is asked first.
    fn our_keys_template(&self) -> Option<DescriptorTemplate> {
        None
    }
    /// Talia: told, before a template is picked, which template's 21st
    /// Capital keys are held (decided 2026-12-01).
    fn hold_our_keys_for(&mut self, _template: Option<DescriptorTemplate>) {}
}

pub struct Final {
    generating: bool,
    internal_bitcoind: Option<Bitcoind>,
    warning: Option<String>,
    wallet_settings: Option<WalletSettings>,
    key_redemptions: HashMap<ProviderKey, Option<Result<(), liana_connect::keys::Error>>>,
    backup: Option<Backup>,
    network: Network,
    /// Talia: a vault built here ends on a page of its own, which says what
    /// was built (decided 2026-12-30).
    new_vault: bool,
    facts: Option<Facts>,
    built: Option<VaultBuilt>,
}

impl Final {
    /// Talia: the end of a new vault's setup (decided 2026-12-30).
    pub fn for_a_new_vault() -> Self {
        Self {
            new_vault: true,
            ..Self::new()
        }
    }

    /// Leaves the setup for the vault.
    fn exit(&self) -> Task<Message> {
        let internal_bitcoind = self.internal_bitcoind.clone();
        let settings = self.wallet_settings.clone().expect("Install is done");
        Task::perform(
            async move { (settings, internal_bitcoind) },
            |(settings, internal_bitcoind)| Message::Exit(Box::new(settings), internal_bitcoind),
        )
    }

    pub fn new() -> Self {
        Self {
            internal_bitcoind: None,
            generating: false,
            warning: None,
            wallet_settings: None,
            key_redemptions: HashMap::new(),
            backup: None,
            network: Network::Bitcoin,
            new_vault: false,
            facts: None,
            built: None,
        }
    }
}

impl Default for Final {
    fn default() -> Self {
        Self::new()
    }
}

impl Step for Final {
    fn load_context(&mut self, ctx: &Context) {
        self.internal_bitcoind.clone_from(&ctx.internal_bitcoind);
        self.backup.clone_from(&ctx.backup);
        self.network = ctx.bitcoin_config.network;
        self.facts = self.new_vault.then(|| Facts::of(ctx)).flatten();
        self.key_redemptions = ctx
            .keys
            .values()
            .filter_map(|ks| ks.provider_key.as_ref().map(|pk| (pk.clone(), None)))
            .collect();
    }
    fn load(&self) -> Task<Message> {
        if !self.generating && self.wallet_settings.is_none() {
            Task::perform(async {}, |_| Message::Install)
        } else {
            Task::none()
        }
    }
    fn update(&mut self, _hws: &mut HardwareWallets, message: Message) -> Task<Message> {
        match message {
            Message::RedeemNextKey => {
                if let Some((pk, _)) = self.key_redemptions.iter().find(|(_, v)| v.is_none()) {
                    let ua = BackendType::LianaConnect.user_agent();
                    let url = (self.network != Network::Bitcoin)
                        .then_some(std::env::var("LIANA_KEYS_SIGNET_API_URL").ok())
                        .flatten();
                    let client =
                        liana_connect::keys::Client::new_with_optional_url(url.as_deref(), &ua);
                    let pk = pk.clone();
                    return Task::perform(
                        async move { (pk.clone(), client.redeem_key(pk.uuid, pk.token).await) },
                        |(pk, res)| Message::KeyRedeemed(pk, res.map(|_| ())),
                    );
                }
                return Task::perform(async move {}, |_| Message::AllKeysRedeemed);
            }
            Message::KeyRedeemed(pk, res) => {
                if let Some(v) = self.key_redemptions.get_mut(&pk) {
                    *v = Some(res);
                }
                return Task::perform(async move {}, |_| Message::RedeemNextKey);
            }
            Message::AllKeysRedeemed => {
                self.generating = false;
                // If any errors occurred redeeming tokens, add a warning to the log.
                for (pk, res) in &self.key_redemptions {
                    if let Some(res) = res {
                        if let Err(e) = res {
                            warn!("Error redeeming key for token '{}': '{}'.", pk.token, e);
                        }
                    } else {
                        // We expect to have all redemption results by now.
                        warn!("Missing redemption info for token '{}'.", pk.token);
                    }
                }
                // Now exit the installer whether or not any redemption errors occurred.
                // Talia: a new vault shows what was built first (decided
                // 2026-12-30), and opens from there.
                if let Some(facts) = self.facts.take() {
                    self.built = Some(VaultBuilt::new(facts));
                    return Task::none();
                }
                return self.exit();
            }
            Message::OpenVault if self.built.is_some() => return self.exit(),
            Message::Installed(_, res) => match res {
                Err(e) => {
                    self.generating = false;
                    self.wallet_settings = None;
                    tracing::warn!("The vault could not be installed: {e}");
                    self.warning = Some(e.message());
                }
                Ok(wallet_settings) => {
                    self.wallet_settings = Some(wallet_settings);
                    // Now redeem any provider keys.
                    return Task::perform(async move {}, |_| Message::RedeemNextKey);
                }
            },
            Message::Install => {
                self.generating = true;
                self.wallet_settings = None;
                self.warning = None;
            }
            _ => {}
        };
        Task::none()
    }

    fn view<'a>(
        &'a self,
        _hws: &'a HardwareWallets,
        progress: (usize, usize),
        network: Network,
        email: Option<&'a str>,
    ) -> Element<'a, Message> {
        if let Some(built) = &self.built {
            return view::vault_built(progress, network, email, built);
        }
        view::install(
            progress,
            network,
            email,
            self.generating,
            self.wallet_settings.is_some(),
            self.warning.as_ref(),
        )
    }
}

impl From<Final> for Box<dyn Step> {
    fn from(s: Final) -> Box<dyn Step> {
        Box::new(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        app::settings::WalletId,
        dir::LianaDirectory,
        installer::{context::RemoteBackend, local_wallet_settings, talia_built},
    };
    use liana::descriptors::LianaDescriptor;

    async fn yields(task: Task<Message>) -> Vec<Message> {
        use iced::futures::StreamExt;
        let mut out = Vec::new();
        if let Some(mut stream) = iced_runtime::task::into_stream(task) {
            while let Some(action) = stream.next().await {
                if let iced_runtime::Action::Output(message) = action {
                    out.push(message);
                }
            }
        }
        out
    }

    /// Talia: a vault built here stays on its page until "Open the vault"; an
    /// added one opens at once, as before (decided 2026-12-30).
    #[tokio::test]
    async fn a_new_vault_shows_its_page_before_it_opens() {
        let network = Network::Testnet;
        let root = std::env::temp_dir().join(format!("talia-built-{}", std::process::id()));
        let datadir = LianaDirectory::new(root);
        let mut ctx = Context::new(network, datadir.clone(), RemoteBackend::None);
        let descriptor = LianaDescriptor::new(talia_built::tests::policy());
        let id = WalletId::generate(&descriptor);
        ctx.descriptor = Some(descriptor);
        ctx.wallet_alias = "Savings".to_string();
        let settings = local_wallet_settings(&ctx, &id);
        let mut hws = HardwareWallets::new(datadir, network);

        for new_vault in [true, false] {
            let mut step = if new_vault {
                Final::for_a_new_vault()
            } else {
                Final::new()
            };
            step.load_context(&ctx);
            let _ = step.update(&mut hws, Message::Install);
            // Nothing opens before the vault is there.
            let early = step.update(&mut hws, Message::OpenVault);
            assert!(yields(early).await.is_empty());
            let installed = Message::Installed(id.clone(), Ok(settings.clone()));
            let _ = step.update(&mut hws, installed);
            let done = yields(step.update(&mut hws, Message::AllKeysRedeemed)).await;
            assert_eq!(step.built.is_some(), new_vault);
            let done = if new_vault {
                assert!(done.is_empty());
                yields(step.update(&mut hws, Message::OpenVault)).await
            } else {
                done
            };
            assert!(matches!(
                done.as_slice(),
                [Message::Exit(settings, None)] if settings.alias.as_deref() == Some("Savings")
            ));
        }
    }

    /// A setup that failed says why and shows no page.
    #[test]
    fn a_failed_setup_shows_no_page() {
        let mut step = Final::for_a_new_vault();
        let mut hws = HardwareWallets::new(
            LianaDirectory::new(std::env::temp_dir().join("talia-built-failed")),
            Network::Testnet,
        );
        let id = WalletId::generate(&LianaDescriptor::new(talia_built::tests::policy()));
        let failed = crate::installer::Error::Unexpected("no room".to_string());
        let _ = step.update(&mut hws, Message::Installed(id, Err(failed)));
        assert!(step.built.is_none() && step.warning.is_some());
    }
}
