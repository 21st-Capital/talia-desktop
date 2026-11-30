//! Talia: the signing device, wherever a window adds a key, signs, registers
//! the vault or checks an address (decided 2026-11-30, the iPhone app's
//! device-first screens).
//!
//! Three pieces, built once and used by every window, so a device looks the
//! same everywhere:
//!
//! - [`picker`]: "Which device?", every device Talia Desktop supports, shown
//!   only while the device is not known.
//! - [`guide`]: once it is known, that device's steps (what starts it, then
//!   the job) with the iPhone app's drawing of it and what its screen shows
//!   at the step. A model without a drawing gets the same steps in words.
//! - [`mark`]: the device's own outline in a row's tile.
//!
//! ```ignore
//! // Not known yet: ask.
//! device::picker(t!("devices-which-add"), &device::MODELS, Message::Pick)
//! // Known: guide.
//! device::guide(device::Guide::new(Model::LedgerFlex, Job::Sign, Stage::Job))
//! ```
//!
//! The registry is [`model`] (names, drawings, steps and their words), the
//! drawings [`art`], the outlines [`glyph`], the products' colours
//! [`palette`]. A device added to [`model`] is listed and guided everywhere.

pub mod art;
pub mod glyph;
pub mod model;
pub mod palette;

use std::fmt::Display;

use iced::{
    widget::{column, row, tooltip::Position, Space},
    Alignment, Length,
};

pub use art::Facts;
pub use model::{plan, words, Ask, Brand, Drawing, Job, Model, Stage, MODELS};

use crate::{
    component::{
        badge::{self, Tile},
        button::{self, EntryWidth},
        status::{status_text, Tone},
        text::{new, scale},
        tooltip,
    },
    icon,
    spacing::{HSpacing, VSpacing},
    theme,
    widget::{Column, Container, Element, Row, SpaceExt},
};

const GUIDE_PADDING: u16 = 20;

/// The device's mark in a row: its own outline in the row's tile, or the
/// plain device tile for a model without an outline or a device that is not
/// known. `muted` is a device that is not connected.
pub fn mark<'a, M: 'a>(model: Option<Model>, muted: bool) -> Element<'a, M> {
    match model.and_then(|model| glyph::glyph(model, muted)) {
        Some(outline) => badge::tile_holding(outline).into(),
        None => badge::tile(if muted {
            Tile::DeviceMuted
        } else {
            Tile::Device
        })
        .into(),
    }
}

/// "Which device?": every model the window offers, two to a line, each with
/// its outline where there is one and its name alone where there is none.
pub fn picker<'a, M: Clone + 'a>(
    question: impl Display,
    models: &[Model],
    on_pick: impl Fn(Model) -> M,
) -> Element<'a, M> {
    let tile = |model: Model| -> Element<'a, M> {
        // The outline alone, without a tile of its own: the row is the tile.
        let outline = glyph::glyph(model, false);
        let name = new::b5_bold(model.name()).style(theme::text::hero);
        let content = row![outline, Space::with_height(glyph::SIZE), name]
            .spacing(HSpacing::M)
            .align_y(Alignment::Center)
            .width(Length::Fill);
        button::list_entry(content, None, EntryWidth::Fill, Some(on_pick(model)))
    };
    let lines = models
        .chunks(2)
        .fold(Column::new().spacing(VSpacing::XS), |lines, pair| {
            let second: Element<'a, M> = match pair.get(1) {
                Some(model) => tile(*model),
                None => Space::fill_width().into(),
            };
            lines.push(row![tile(pair[0]), second].spacing(HSpacing::XS))
        });
    column![
        new::h3_semi(question).style(theme::text::hero),
        lines.width(Length::Fill)
    ]
    .spacing(VSpacing::M)
    .width(Length::Fill)
    .into()
}

/// A known device at a moment: which model, what the window asks of it and
/// how far it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Guide {
    pub model: Model,
    pub job: Job,
    pub stage: Stage,
    /// What the drawn screen may print (the address, the total).
    pub facts: Facts,
    /// A line for the current step that is not a reason: the code a BitBox
    /// shows at its first pairing.
    pub note: Option<String>,
}

impl Guide {
    pub fn new(model: Model, job: Job, stage: Stage) -> Self {
        Self {
            model,
            job,
            stage,
            facts: Facts::default(),
            note: None,
        }
    }

    pub fn facts(mut self, facts: Facts) -> Self {
        self.facts = facts;
        self
    }

    pub fn note(mut self, note: Option<String>) -> Self {
        self.note = note;
        self
    }

    /// What the drawn screen shows at the guide's step.
    pub fn screen(&self) -> art::Screen {
        let plan = plan(self.model, self.job);
        match plan.get(self.stage.current(&plan)) {
            Some(Ask::Pin) => art::Screen::Pin,
            Some(Ask::App) => art::Screen::OpenApp,
            Some(Ask::Side) => art::Screen::Side,
            Some(Ask::Password) => art::Screen::Password,
            Some(Ask::Job(Job::Sign)) => art::Screen::Sign,
            Some(Ask::Job(Job::Register)) => art::Screen::Register,
            Some(Ask::Job(Job::Address)) => art::Screen::Address,
            // Started, and the job asks nothing on the device.
            Some(Ask::Job(Job::Key)) | None => match self.model.brand() {
                Brand::Ledger => art::Screen::AppHome,
                Brand::BitBox => art::Screen::Splash,
                _ => art::Screen::Off,
            },
        }
    }
}

/// The guide: the device's name, its drawing with what its screen shows now,
/// and its steps, numbered, the current one in the headline's weight. The
/// current step's reason sits behind the info dot beside the name. A model
/// without a drawing is the same card without one.
pub fn guide<'a, M: 'a>(guide: Guide) -> Element<'a, M> {
    let plan = plan(guide.model, guide.job);
    let current = guide.stage.current(&plan);
    let name = new::small_caption(guide.model.name().to_uppercase()).style(theme::text::secondary);
    let mut note = guide.note.clone();
    // The current step's reason or gesture, behind the dot beside the name.
    let info = plan
        .get(current)
        .and_then(|ask| words(guide.model, *ask, guide.facts.testnet).info)
        .map(|info| {
            tooltip::tooltip_custom(
                tooltip::help_text(info),
                icon::tooltip_icon()
                    .size(scale::ICON_SMALL)
                    .style(theme::text::secondary),
                Position::Bottom,
            )
        });
    let head = row![name, info]
        .spacing(HSpacing::S)
        .align_y(Alignment::Center);
    let steps = plan.iter().enumerate().fold(
        Column::new().spacing(VSpacing::S).width(Length::Fill),
        |steps, (i, ask)| {
            let words = words(guide.model, *ask, guide.facts.testnet);
            let title = format!("{}. {}", i + 1, words.title);
            if i == current {
                let line = new::h3_semi(title)
                    .style(theme::text::hero)
                    .width(Length::Fill);
                let note = note.take().map(|note| status_text(note, Tone::Caution));
                steps.push(line).push(note)
            } else {
                let done = (i < current).then(|| {
                    icon::check_icon()
                        .size(scale::ICON_SMALL)
                        .style(theme::text::success)
                });
                steps.push(
                    Row::new()
                        .width(Length::Fill)
                        .push(
                            new::caption(title)
                                .style(theme::text::secondary)
                                .width(Length::Fill),
                        )
                        .push(done)
                        .spacing(HSpacing::S)
                        .align_y(Alignment::Center),
                )
            }
        },
    );
    let words = column![head, steps]
        .spacing(VSpacing::S)
        .width(Length::Fill);
    let lit = current < plan.len();
    let body: Element<'a, M> = match guide.model.drawing() {
        None => words.into(),
        Some(drawing) => {
            let picture = art::art(
                drawing,
                guide.screen(),
                &guide.facts,
                art::width(drawing),
                lit,
            );
            if art::is_portrait(drawing) {
                row![picture, words]
                    .spacing(HSpacing::L)
                    .align_y(Alignment::Center)
                    .into()
            } else {
                column![Container::new(picture).center_x(Length::Fill), words]
                    .spacing(VSpacing::M)
                    .into()
            }
        }
    };
    Container::new(body)
        .padding(GUIDE_PADDING)
        .width(Length::Fill)
        .style(theme::card::simple)
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_screen_follows_the_step() {
        let screen = |model, job, stage| Guide::new(model, job, stage).screen();
        assert_eq!(
            screen(Model::LedgerFlex, Job::Sign, Stage::Start),
            art::Screen::Pin
        );
        assert_eq!(
            screen(Model::LedgerFlex, Job::Sign, Stage::Job),
            art::Screen::Sign
        );
        assert_eq!(
            screen(Model::BitBoxNova, Job::Address, Stage::Start),
            art::Screen::Side
        );
        assert_eq!(
            screen(Model::BitBoxNova, Job::Address, Stage::Unlock),
            art::Screen::Password
        );
        assert_eq!(
            screen(Model::BitBoxNova, Job::Register, Stage::Job),
            art::Screen::Register
        );
        // Reading a key asks nothing once the device is started: it shows
        // what a started device shows.
        assert_eq!(
            screen(Model::LedgerNanoX, Job::Key, Stage::Job),
            art::Screen::AppHome
        );
        assert_eq!(
            screen(Model::BitBoxNova, Job::Key, Stage::Job),
            art::Screen::Splash
        );
    }
}
