//! Services, the menu's page for the 21st Capital account (decided
//! 2026-11-30): the log-in row signed out; signed in, the account's heading
//! and its rows. Its pages, dialogs and sign-in live here, apart from the
//! app's own Settings. The account keeps its state while other pages are
//! open; opening Services again goes back to its list and reads the store.

use std::sync::Arc;

use iced::Task;

use super::{view as account_view, Account, Event};
use crate::{
    app::{
        cache::Cache,
        message::Message,
        state::State,
        view::{self, Message as ViewMessage},
        wallet::Wallet,
    },
    daemon::Daemon,
};
use liana_ui::widget::Element;

pub struct ServicesPanel {
    pub account: Account,
    wallet: Arc<Wallet>,
}

impl ServicesPanel {
    pub fn new(wallet: Arc<Wallet>) -> Self {
        Self {
            account: Account::new(),
            wallet,
        }
    }
}

impl State for ServicesPanel {
    fn view<'a>(&'a self, cache: &'a Cache) -> Element<'a, ViewMessage> {
        match &self.account.page {
            Some(page) => account_view::page(cache, &self.account, page),
            None => account_view::services(cache, &self.account),
        }
    }

    fn update(
        &mut self,
        _daemon: Arc<dyn Daemon + Sync + Send>,
        cache: &Cache,
        message: Message,
    ) -> Task<Message> {
        match message {
            Message::View(view::Message::TaliaAccount(action)) => {
                self.account
                    .update_action(action, &self.wallet, cache.network)
            }
            // Our keys arrived: which Estate Plan row is the open vault's.
            Message::TaliaAccount(Event::FormReady) => {
                self.account.refresh_this_vault(&self.wallet, cache.network);
                Task::none()
            }
            Message::TaliaAccount(Event::OpenForm(account)) => {
                self.account.refresh_this_vault(&self.wallet, cache.network);
                let url = super::form_url(&self.wallet, cache.network, account);
                Task::done(Message::View(view::Message::OpenUrl(url)))
            }
            Message::TaliaAccount(event) => self.account.update_event(event),
            Message::WalletUpdated(Ok(wallet)) => {
                self.wallet = wallet;
                Task::none()
            }
            _ => Task::none(),
        }
    }

    fn reload(
        &mut self,
        _daemon: Arc<dyn Daemon + Sync + Send>,
        wallet: Arc<Wallet>,
    ) -> Task<Message> {
        self.wallet = wallet;
        self.account.reload()
    }
}

#[cfg(test)]
mod tests {
    use crate::app::menu::Menu;

    /// Services sits right above Settings, in the menu's second group.
    #[test]
    fn services_is_above_settings() {
        let at = |m: Menu| Menu::ENTRIES.iter().position(|e| *e == m).unwrap();
        assert_eq!(at(Menu::Services) + 1, at(Menu::Settings));
        assert_eq!(at(Menu::Coins) + 1, at(Menu::Services));
    }
}
