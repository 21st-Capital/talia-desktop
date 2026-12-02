use iced::{widget::Id, Length, Subscription, Task};
use liana_ui::{theme, widget::*};
use std::marker::PhantomData;

use crate::{
    app::{self, settings::SettingsTrait},
    gui::Config,
    installer::{self},
};

use super::{tab, tab_strip};

#[allow(clippy::large_enum_variant)]
#[derive(Debug)]
pub enum Message<M>
where
    M: Clone + Send + 'static,
{
    Tab(usize, tab::Message<M>),
    View(ViewMessage),
}

#[derive(Debug, Clone)]
pub enum ViewMessage {
    FocusTab(usize),
    CloseTab(usize),
    SplitTab(usize),
    AddTab,
}

pub struct Pane<I, S, M>
where
    I: for<'a> installer::Installer<'a, M>,
    S: SettingsTrait,
    M: Clone + Send + 'static,
{
    pub tabs: Vec<tab::Tab<I, S, M>>,

    // this is an index in the tabs array
    pub focused_tab: usize,

    // used to generate tabs ids.
    tabs_created: usize,
    /// The id of the strip's row of tabs, which scrolls when they no longer
    /// fit.
    strip: Id,
    _phantom: PhantomData<M>,
}

impl<I, S, M> Pane<I, S, M>
where
    M: Clone + Send + 'static,
    I: for<'a> installer::Installer<'a, M>,
    S: SettingsTrait,
{
    pub fn new(cfg: &Config) -> (Self, Task<Message<M>>) {
        let (state, task) = tab::State::<I, S, M>::new(cfg.liana_directory.clone(), cfg.network);
        (
            Self {
                tabs: vec![tab::Tab::new(1, state)],
                focused_tab: 0,
                tabs_created: 1,
                strip: Id::unique(),
                _phantom: PhantomData,
            },
            task.map(|msg| Message::Tab(1, msg)),
        )
    }

    /// Talia: the whole tab moves, its vault's lock with it (decided
    /// 2026-12-01).
    pub fn new_with_tab(mut tab: tab::Tab<I, S, M>) -> Self {
        tab.id = 1;
        tab.lock_moved();
        Self {
            tabs: vec![tab],
            focused_tab: 0,
            tabs_created: 1,
            strip: Id::unique(),
            _phantom: PhantomData,
        }
    }

    fn add_tab(&mut self, cfg: &Config) -> Task<Message<M>> {
        let (state, task) = tab::State::<I, S, M>::new(cfg.liana_directory.clone(), cfg.network);
        if let Some(front) = self.tabs.get_mut(self.focused_tab) {
            front.lock_hidden();
        }
        self.tabs_created += 1;
        let id = self.tabs_created;
        self.tabs.push(tab::Tab::new(id, state));
        self.focused_tab = self.tabs.len() - 1;
        // Talia: the new tab shows even when the strip scrolls (decided
        // 2026-12-02).
        Task::batch([
            task.map(move |msg| Message::Tab(id, msg)),
            iced::widget::operation::snap_to_end(self.strip.clone()),
        ])
    }

    pub fn close_tab(&mut self, i: usize) {
        if let Some(mut tab) = self.remove_tab(i) {
            tab.stop();
        }
    }

    pub fn remove_tab(&mut self, i: usize) -> Option<tab::Tab<I, S, M>> {
        if i >= self.tabs.len() {
            return None;
        }
        let tab = self.tabs.remove(i);

        if self.focused_tab >= i {
            self.focused_tab = self.focused_tab.saturating_sub(1);
        }

        Some(tab)
    }

    pub fn add_tabs(&mut self, tabs: Vec<tab::Tab<I, S, M>>, focused_tab: usize) {
        for mut tab in tabs {
            self.tabs_created += 1;
            let id = self.tabs_created;
            tab.id = id;
            // Talia: answers to the old id are lost (decided 2026-12-01).
            tab.lock_moved();
            self.tabs.push(tab);
        }
        if self.focused_tab + focused_tab + 1 < self.tabs.len() {
            self.focused_tab += focused_tab + 1;
        }
    }

    /// Talia: Talia's window or the Mac changed; only the tab in front may
    /// ask for Touch ID (decided 2026-12-01).
    pub fn on_lock_event(&mut self, event: crate::talia_lock::Event) -> Task<Message<M>> {
        let focused = self.focused_tab;
        Task::batch(self.tabs.iter_mut().enumerate().map(|(i, t)| {
            let id = t.id;
            t.on_lock_event(event, i == focused)
                .map(move |msg| Message::Tab(id, msg))
        }))
    }

    pub fn on_tick(&mut self) -> Task<Message<M>> {
        Task::batch(self.tabs.iter_mut().map(|t| {
            let id = t.id;
            t.on_tick().map(move |msg| Message::Tab(id, msg))
        }))
    }

    /// Helper to update a tab with an app message.
    pub fn update_tab_with_app_msg(
        &mut self,
        tab_id: usize,
        app_msg: impl Into<app::Message>,
        cfg: &Config,
    ) -> Task<Message<M>> {
        self.update(
            Message::Tab(tab_id, tab::Message::Run(Box::new(app_msg.into()))),
            cfg,
        )
    }

    pub fn update(&mut self, message: Message<M>, cfg: &Config) -> Task<Message<M>> {
        match message {
            Message::Tab(id, msg) => self
                .tabs
                .iter_mut()
                .find(|t| t.id == id)
                .map(|t| t.update(msg).map(move |msg| Message::Tab(id, msg)))
                .unwrap_or(Task::none()),
            Message::View(ViewMessage::FocusTab(i)) => {
                if i < self.tabs.len() && i != self.focused_tab {
                    if let Some(behind) = self.tabs.get_mut(self.focused_tab) {
                        behind.lock_hidden();
                    }
                    self.focused_tab = i;
                    let tab = &mut self.tabs[i];
                    let id = tab.id;
                    return tab.lock_shown().map(move |msg| Message::Tab(id, msg));
                }
                Task::none()
            }
            Message::View(ViewMessage::AddTab) => self.add_tab(cfg),
            Message::View(ViewMessage::CloseTab(i)) => {
                self.close_tab(i);
                Task::none()
            }
            // handle by the pane grid update.
            Message::View(ViewMessage::SplitTab(_)) => Task::none(),
        }
    }

    pub fn subscription(&self) -> Subscription<Message<M>> {
        let subs: Vec<Subscription<Message<M>>> = self
            .tabs
            .iter()
            .map(|t| {
                t.subscription()
                    .with(t.id)
                    .map(|(id, msg)| Message::Tab(id, msg))
            })
            .collect();
        Subscription::batch(subs)
    }

    pub fn stop(&mut self) {
        self.tabs.iter_mut().for_each(|t| t.stop());
    }

    /// Talia: the pane's tab strip, look B (decided 2026-12-02).
    pub fn tab_strip_view(&self) -> Element<'_, Message<M>> {
        let titles = self.tabs.iter().map(|t| t.title()).collect();
        tab_strip::view(titles, self.focused_tab, self.strip.clone()).map(Message::View)
    }

    pub fn view(&self) -> Element<'_, Message<M>> {
        Container::new(if let Some(t) = self.tabs.get(self.focused_tab) {
            let id = t.id;
            t.view().map(move |msg| Message::Tab(id, msg))
        } else {
            Row::new().into()
        })
        .style(theme::container::background)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    }
}
