use iced::Task;
use liana::miniscript::bitcoin::Network;

use liana_ui::widget::Element;

use crate::{
    hw::HardwareWallets,
    installer::{
        context::DescriptorTemplate,
        message::Message,
        step::{Context, Step},
        view,
    },
};

#[derive(Default)]
pub struct ChooseDescriptorTemplate {
    template: DescriptorTemplate,
    /// Talia: the vault's network, from the context (decided 2026-12-01).
    network: Option<Network>,
    /// Talia: the template whose 21st Capital keys the editor holds
    /// (decided 2026-12-01).
    ours_for: Option<DescriptorTemplate>,
    /// Talia: another template picked while those keys are held, until the
    /// client answers "Remove 21st Capital's keys?" (decided 2026-12-01).
    asking: Option<DescriptorTemplate>,
}

impl From<ChooseDescriptorTemplate> for Box<dyn Step> {
    fn from(s: ChooseDescriptorTemplate) -> Box<dyn Step> {
        Box::new(s)
    }
}
impl Step for ChooseDescriptorTemplate {
    fn load_context(&mut self, ctx: &Context) {
        self.network = Some(ctx.network);
    }

    fn update(&mut self, _hws: &mut HardwareWallets, message: Message) -> Task<Message> {
        match message {
            // Talia: a shape that cannot be finished on this network is
            // not taken (decided 2026-12-01).
            Message::SelectDescriptorTemplate(template)
                if self.network.is_some_and(|n| !template.offered_on(n)) =>
            {
                Task::none()
            }
            // Talia: another template drops the 21st Capital keys fetched
            // for the one before: asked first (decided 2026-12-01). The
            // dialog's "Remove" picks it again.
            Message::SelectDescriptorTemplate(template)
                if self.asking != Some(template)
                    && self.ours_for.is_some_and(|held| held != template) =>
            {
                self.asking = Some(template);
                Task::none()
            }
            Message::SelectDescriptorTemplate(template) => {
                self.asking = None;
                self.template = template;
                Task::perform(async move {}, |_| Message::Next)
            }
            Message::Close => {
                self.asking = None;
                Task::none()
            }
            _ => Task::none(),
        }
    }

    fn hold_our_keys_for(&mut self, template: Option<DescriptorTemplate>) {
        self.ours_for = template;
    }

    fn apply(&mut self, ctx: &mut Context) -> bool {
        ctx.descriptor_template = self.template;
        true
    }

    fn view<'a>(
        &'a self,
        _hws: &'a HardwareWallets,
        _progress: (usize, usize),
        network: Network,
        _email: Option<&'a str>,
    ) -> Element<'a, Message> {
        view::editor::template::choose_descriptor_template(network, self.asking)
    }
}

#[derive(Default)]
pub struct DescriptorTemplateDescription {
    template: DescriptorTemplate,
}

impl From<DescriptorTemplateDescription> for Box<dyn Step> {
    fn from(s: DescriptorTemplateDescription) -> Box<dyn Step> {
        Box::new(s)
    }
}

impl Step for DescriptorTemplateDescription {
    fn load_context(&mut self, ctx: &Context) {
        self.template = ctx.descriptor_template;
    }

    fn view<'a>(
        &'a self,
        _hws: &'a HardwareWallets,
        progress: (usize, usize),
        network: Network,
        _email: Option<&'a str>,
    ) -> Element<'a, Message> {
        match super::talia::TaliaTemplate::from_template(self.template) {
            Some(template) => view::editor::template::talia::talia_template_description(
                template, progress, network,
            ),
            None => view::editor::template::custom::custom_template_description(progress, network),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dir::LianaDirectory;
    use crate::installer::context::RemoteBackend;
    use std::path::PathBuf;

    /// Talia: "Single Signature with rescue" is offered, and taken, only
    /// where 21st Capital issues its Rescue Key (decided 2026-12-01): on
    /// Signet or Regtest it could never be finished.
    #[test]
    fn the_single_key_vault_needs_a_network_with_our_rescue_key() {
        for (network, offered) in [
            (Network::Bitcoin, true),
            (Network::Testnet4, true),
            (Network::Signet, false),
            (Network::Regtest, false),
            (Network::Testnet, false),
        ] {
            assert_eq!(
                DescriptorTemplate::SingleWithRescue.offered_on(network),
                offered,
                "{network}"
            );
            for other in [
                DescriptorTemplate::TwoOfThree,
                DescriptorTemplate::TwoOfTwo,
                DescriptorTemplate::Custom,
            ] {
                assert!(other.offered_on(network));
            }
            let datadir = LianaDirectory::new(PathBuf::from("/"));
            let mut hws = HardwareWallets::new(datadir.clone(), network);
            let mut chooser = ChooseDescriptorTemplate::default();
            chooser.load_context(&Context::new(network, datadir, RemoteBackend::None));
            let task = chooser.update(
                &mut hws,
                Message::SelectDescriptorTemplate(DescriptorTemplate::SingleWithRescue),
            );
            assert_eq!(
                iced_runtime::task::into_stream(task).is_some(),
                offered,
                "{network}"
            );
            let mut ctx = Context::new(
                network,
                LianaDirectory::new(PathBuf::from("/")),
                RemoteBackend::None,
            );
            chooser.apply(&mut ctx);
            assert_eq!(
                ctx.descriptor_template == DescriptorTemplate::SingleWithRescue,
                offered
            );
        }
    }
}
