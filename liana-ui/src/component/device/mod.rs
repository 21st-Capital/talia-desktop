//! Talia: the signing device, wherever a window adds a key, signs, registers
//! the vault or checks an address (decided 2026-11-30, the iPhone app's
//! device-first screens).
//!
//! Built once and used by every window, so a device looks the same
//! everywhere:
//!
//! - [`picker`]: "Which device?", shown only while the device is not known.
//!   A list, two levels deep as on the iPhone: one row per brand, and a
//!   brand with several products opens its models.
//! - [`guide`]: once it is known, that device's steps (what starts it, then
//!   the job) with the iPhone app's drawing of it playing its own pages. A
//!   model without a drawing gets the same steps in words.
//! - [`steps`]: the steps of a device that has menus of its own to walk (a
//!   Krux), in its own words.
//! - [`mark`]: the device's own outline in a row's tile.
//!
//! ```ignore
//! // Not known yet: ask.
//! device::picker(t!("devices-which-add"), &device::MODELS, open, Message::Choice)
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
    widget::{column, row, tooltip::Position},
    Alignment, Length,
};

pub use art::Clock;
pub use art::Facts;
pub use glyph::Glyph;
pub use model::{plan, words, Ask, Brand, Drawing, Job, Model, Stage, BRANDS, MODELS};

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
    widget::{Column, Container, Element, Row},
};

const GUIDE_PADDING: u16 = 20;

/// The device's mark in a row: its own outline in the row's tile, or the
/// plain device tile for a device that is not known. `muted` is a device
/// that is not connected.
pub fn mark<'a, M: 'a>(model: Option<Model>, muted: bool) -> Element<'a, M> {
    match model {
        Some(model) => badge::tile_holding(glyph::glyph(Glyph::Model(model), muted)).into(),
        None => badge::tile(if muted {
            Tile::DeviceMuted
        } else {
            Tile::Device
        })
        .into(),
    }
}

/// What a "Which device?" list is told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    /// A brand with several products: open its models.
    Brand(Brand),
    /// This is the device.
    Model(Model),
    /// Back from a brand's models to the brands.
    Brands,
}

/// One row of the list: the mark, the name with its grey line, the chevron.
fn entry<'a, M: Clone + 'a>(
    mark: Glyph,
    name: &'static str,
    line: Option<String>,
    msg: M,
) -> Element<'a, M> {
    let line = line.map(|line| new::small_caption(line).style(theme::text::secondary));
    let body = column![new::h3_semi(name).style(theme::text::hero), line]
        .spacing(2)
        .width(Length::Fill);
    let chevron = icon::chevron_right()
        .size(scale::ICON)
        .style(theme::text::secondary);
    let content = row![
        badge::tile_holding_compact(glyph::glyph(mark, false)),
        body,
        chevron
    ]
    .spacing(HSpacing::L)
    .align_y(Alignment::Center)
    .width(Length::Fill);
    button::list_entry(content, None, EntryWidth::Fill, Some(msg))
}

/// The brands a list of `models` shows, in the registry's order.
pub fn brands(models: &[Model]) -> Vec<Brand> {
    BRANDS
        .into_iter()
        .filter(|brand| models.iter().any(|model| model.brand() == *brand))
        .collect()
}

/// The brand whose models the list shows: the one the client opened, or the
/// only brand of a list of one brand's models (a Ledger whose model is not
/// known). `None` while the brands show.
pub fn opened(models: &[Model], open: Option<Brand>) -> Option<Brand> {
    let brands = brands(models);
    let only = (brands.len() == 1).then(|| brands[0]);
    open.or(only).filter(|brand| {
        models
            .iter()
            .filter(|model| model.brand() == *brand)
            .count()
            > 1
    })
}

/// "Which device?": a list, two levels deep (decided 2026-11-30, as on the
/// iPhone, where a grid of tiles was turned down for a list of brands). One
/// row per brand with its mark, its name and a grey line naming its models;
/// a brand with one product goes straight on, one with several opens its
/// models, each with its own outline and the brand's name as the way back.
pub fn picker<'a, M: Clone + 'a>(
    question: impl Display,
    models: &[Model],
    open: Option<Brand>,
    on: impl Fn(Choice) -> M,
) -> Element<'a, M> {
    let question = new::h3_semi(question).style(theme::text::hero);
    let rows: Column<'a, M> = match opened(models, open) {
        Some(brand) => {
            // The brand over its models: the way back to the brands, when
            // there are brands to go back to.
            let back: Element<'a, M> = if brands(models).len() > 1 {
                button::btn_back_to(brand.title(), Some(on(Choice::Brands))).into()
            } else {
                new::caption_semi(brand.title())
                    .style(theme::text::secondary)
                    .into()
            };
            models.iter().filter(|model| model.brand() == brand).fold(
                Column::new().push(back),
                |rows, model| {
                    rows.push(entry(
                        Glyph::Model(*model),
                        model.short(),
                        None,
                        on(Choice::Model(*model)),
                    ))
                },
            )
        }
        None => brands(models)
            .into_iter()
            .fold(Column::new(), |rows, brand| {
                let own: Vec<Model> = models
                    .iter()
                    .copied()
                    .filter(|model| model.brand() == brand)
                    .collect();
                let (mark, msg) = match own.as_slice() {
                    [only] => (Glyph::Model(*only), on(Choice::Model(*only))),
                    _ => (Glyph::Brand(brand), on(Choice::Brand(brand))),
                };
                rows.push(entry(mark, brand.title(), brand.line(models), msg))
            }),
    };
    column![question, rows.spacing(VSpacing::XS).width(Length::Fill)]
        .spacing(VSpacing::M)
        .width(Length::Fill)
        .into()
}

/// The steps of a device that is walked through menus of its own (a Krux):
/// its name, then each step numbered, and a last line that is a reminder,
/// not a step.
pub fn steps<'a, M: 'a>(
    model: Model,
    lines: Vec<String>,
    reminder: Option<String>,
) -> Element<'a, M> {
    let name = new::small_caption(model.name().to_uppercase()).style(theme::text::secondary);
    let lines = lines.into_iter().enumerate().fold(
        Column::new().spacing(VSpacing::S).width(Length::Fill),
        |lines, (i, line)| {
            lines.push(
                new::caption(format!("{}. {}", i + 1, line))
                    .style(theme::text::hero)
                    .width(Length::Fill),
            )
        },
    );
    let reminder = reminder.map(|line| {
        new::small_caption(line)
            .style(theme::text::secondary)
            .width(Length::Fill)
    });
    Container::new(
        column![name, lines, reminder]
            .spacing(VSpacing::S)
            .width(Length::Fill),
    )
    .padding(GUIDE_PADDING)
    .width(Length::Fill)
    .style(theme::card::simple)
    .into()
}

/// A known device at a moment: which model, what the window asks of it and
/// how far it is.
#[derive(Debug, Clone, PartialEq)]
pub struct Guide {
    pub model: Model,
    pub job: Job,
    pub stage: Stage,
    /// What the drawn screen may print (the address, the total).
    pub facts: Facts,
    /// A line for the current step that is not a reason: the code a BitBox
    /// shows at its first pairing.
    pub note: Option<String>,
    /// The clock its drawing plays on: live, or still for a picture.
    pub clock: Clock,
}

impl Guide {
    pub fn new(model: Model, job: Job, stage: Stage) -> Self {
        Self {
            model,
            job,
            stage,
            facts: Facts::default(),
            note: None,
            clock: Clock::Live,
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

    /// A still picture, `ms` into the scene.
    pub fn at(mut self, ms: f32) -> Self {
        self.clock = Clock::At(ms);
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
                guide.clock,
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
