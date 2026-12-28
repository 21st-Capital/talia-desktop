mod step;

pub use step::{FeeMode, Recipient};

use std::collections::HashSet;
use std::convert::TryInto;
use std::sync::Arc;

use iced::Task;

use liana::miniscript::bitcoin::{Network, OutPoint};
use liana_ui::widget::Element;
use lianad::commands::CoinStatus;

use super::{redirect, State};
use crate::{
    app::{cache::Cache, error::Error, menu::Menu, message::Message, view, wallet::Wallet},
    daemon::{
        model::{Coin, LabelItem},
        Daemon,
    },
};

pub struct CreateSpendPanel {
    draft: step::TransactionDraft,
    current: usize,
    steps: Vec<Box<dyn step::Step>>,
    /// All coins that may be required by any of the steps in the panel.
    /// Additional filtering should be performed by individual steps.
    coins: Vec<Coin>,
    tip_height: i32,
}

impl CreateSpendPanel {
    /// Create a new instance to be used for a primary path spend.
    pub fn new(wallet: Arc<Wallet>, coins: &[Coin], blockheight: u32, network: Network) -> Self {
        Self {
            draft: step::TransactionDraft::new(network, None),
            current: 0,
            steps: vec![
                Box::new(
                    step::DefineSpend::new(network, wallet.clone(), coins, blockheight, None, true)
                        .with_coins_sorted(blockheight),
                ),
                Box::new(step::SaveSpend::new(wallet)),
            ],
            coins: coins.to_vec(),
            tip_height: blockheight.try_into().expect("i32 by consensus"),
        }
    }

    /// Talia: a payment from the coins picked on Coins, which sends all of
    /// them until another amount is entered, as on the iPhone (decided
    /// 2026-12-28).
    pub fn new_with_coins(
        wallet: Arc<Wallet>,
        coins: &[Coin],
        blockheight: u32,
        picked: &[OutPoint],
        network: Network,
    ) -> Self {
        let mut panel = Self::new(wallet.clone(), coins, blockheight, network);
        panel.steps[0] = Box::new(
            step::DefineSpend::new(network, wallet, coins, blockheight, None, true)
                .with_picked_coins(picked)
                .with_coins_sorted(blockheight),
        );
        panel
    }

    /// Create a new instance to be used for a recovery spend.
    ///
    /// By default, the wallet's first timelock value is used for `DefineSpend`.
    pub fn new_recovery(
        wallet: Arc<Wallet>,
        coins: &[Coin],
        blockheight: u32,
        network: Network,
    ) -> Self {
        let timelock = wallet.as_ref().main_descriptor.first_timelock_value();
        Self {
            draft: step::TransactionDraft::new(network, Some(timelock)),
            current: 0,
            steps: vec![
                Box::new(step::SelectRecoveryPath::new(
                    wallet.clone(),
                    coins,
                    blockheight.try_into().expect("i32 by consensus"),
                )),
                Box::new(
                    step::DefineSpend::new(
                        network,
                        wallet.clone(),
                        coins,
                        blockheight,
                        Some(timelock), // the recovery timelock must always be set to a value
                        false,
                    )
                    .with_coins_sorted(blockheight),
                ),
                Box::new(step::SaveSpend::new(wallet)),
            ],
            coins: coins.to_vec(),
            tip_height: blockheight.try_into().expect("i32 by consensus"),
        }
    }

    pub fn new_self_send(
        wallet: Arc<Wallet>,
        coins: &[Coin],
        blockheight: u32,
        preselected_coins: &[OutPoint],
        network: Network,
    ) -> Self {
        Self {
            draft: step::TransactionDraft::new(network, None),
            current: 0,
            steps: vec![
                Box::new(
                    step::DefineSpend::new(network, wallet.clone(), coins, blockheight, None, true)
                        .with_preselected_coins(preselected_coins)
                        .with_coins_sorted(blockheight)
                        .self_send(),
                ),
                Box::new(step::SaveSpend::new(wallet)),
            ],
            coins: coins.to_vec(),
            tip_height: blockheight.try_into().expect("i32 by consensus"),
        }
    }

    pub fn keep_state(&self) -> bool {
        if self.draft.is_recovery() {
            // For recovery spend, retain the state if user is on the first two steps
            // (choosing recovery path and defining spend)
            self.current < 2
        } else {
            self.current == 0
        }
    }
}

impl State for CreateSpendPanel {
    fn page_key(&self) -> usize {
        // Talia: Send's form has two pages of its own (decided 2026-12-28).
        let page = self.steps.get(self.current).map_or(0, |step| step.page());
        2 * self.current + page
    }

    fn view<'a>(&'a self, cache: &'a Cache) -> Element<'a, view::Message> {
        self.steps.get(self.current).unwrap().view(cache)
    }

    fn subscription(&self) -> iced::Subscription<Message> {
        self.steps.get(self.current).unwrap().subscription()
    }

    fn interrupt(&mut self) {
        self.steps.get_mut(self.current).unwrap().interrupt();
        // Talia: leaving Send ends the attempt: its draft stays in Drafts
        // and is never replaced (app/talia_autosave, decided 2026-11-30).
        for step in self.steps.iter_mut() {
            step.end_attempt();
        }
    }

    fn update(
        &mut self,
        daemon: Arc<dyn Daemon + Sync + Send>,
        cache: &Cache,
        message: Message,
    ) -> Task<Message> {
        if matches!(message, Message::View(view::Message::Close)) {
            return redirect(Menu::PSBTs);
        }

        // Talia: every step that takes an address hears of the vault's used
        // addresses (decided 2026-12-07). Unread, Send's last check still
        // reads them before a transaction is made.
        if let Message::UsedAddresses(res) = &message {
            match res {
                Ok(used) => {
                    for step in self.steps.iter_mut() {
                        step.set_used(used);
                    }
                }
                Err(e) => tracing::warn!("The vault's used addresses could not be read: {e}"),
            }
            return Task::none();
        }

        if matches!(message, Message::View(view::Message::Next)) {
            if let Some(step) = self.steps.get(self.current) {
                step.apply(&mut self.draft);
            }

            if let Some(step) = self.steps.get_mut(self.current + 1) {
                self.current += 1;
                step.load(&self.coins, self.tip_height, &self.draft);
            }
        }

        if matches!(message, Message::View(view::Message::Previous)) {
            // Talia: the step's work would be lost behind it (decided
            // 2026-12-01).
            if self
                .steps
                .get(self.current)
                .is_some_and(|step| step.holds_back())
            {
                return Task::none();
            }
            let previous = self.current.saturating_sub(1);
            if let Some(step) = self.steps.get_mut(previous) {
                self.current = previous;
                // For recovery spends, ensure all steps use the latest coins and tip height.
                // TODO: consider doing this for all spend kinds, not just recovery.
                if self.draft.is_recovery() {
                    step.load(&self.coins, self.tip_height, &self.draft);
                }
            }
        }

        if let Message::CoinsTipHeight(Ok(coins), Ok(tip)) = &message {
            // Save the coins and tip for use in the `load()` method.
            self.coins = coins.clone();
            self.tip_height = *tip;
            // We still send this message to the current step below to update the values directly.
        }

        if let Some(step) = self.steps.get_mut(self.current) {
            return step.update(daemon, cache, message);
        }

        Task::none()
    }

    fn reload(
        &mut self,
        daemon: Arc<dyn Daemon + Sync + Send>,
        wallet: Arc<Wallet>,
    ) -> Task<Message> {
        for step in self.steps.iter_mut() {
            step.reload_wallet(wallet.clone());
        }
        let daemon1 = daemon.clone();
        let daemon2 = daemon.clone();
        let coin_statuses_1 = if self.draft.is_recovery() {
            // only confirmed coins can be included in a recovery spend.
            vec![CoinStatus::Confirmed]
        } else {
            vec![CoinStatus::Unconfirmed, CoinStatus::Confirmed]
        };
        let coin_statuses_2 = coin_statuses_1.clone();
        Task::batch(vec![
            Task::perform(
                crate::app::used_addresses::load(daemon.clone()),
                Message::UsedAddresses,
            ),
            Task::perform(
                async move {
                    (
                        daemon1
                            .clone()
                            .list_coins(&coin_statuses_1, &[])
                            .await
                            .map(|res| res.coins)
                            .map_err(|e| e.into()),
                        daemon1
                            .get_info()
                            .await
                            .map(|res| res.block_height)
                            .map_err(|e| e.into()),
                    )
                },
                |(res_coins, res_tip)| Message::CoinsTipHeight(res_coins, res_tip),
            ),
            Task::perform(
                async move {
                    let coins = daemon
                        .list_coins(&coin_statuses_2, &[])
                        .await
                        .map(|res| res.coins)
                        .map_err(Error::from)?;
                    let mut targets = HashSet::<LabelItem>::new();
                    for coin in coins {
                        targets.insert(LabelItem::OutPoint(coin.outpoint));
                        targets.insert(LabelItem::Txid(coin.outpoint.txid));
                    }
                    daemon2.get_labels(&targets).await.map_err(|e| e.into())
                },
                Message::Labels,
            ),
        ])
    }
}

impl From<CreateSpendPanel> for Box<dyn State> {
    fn from(s: CreateSpendPanel) -> Box<dyn State> {
        Box::new(s)
    }
}
