//! Talia: the iPhone app's vault overview card on its key step, for the
//! desktop's vault builder (decided 2026-12-01): the card, its quiet labels,
//! and the one key container (the phone's `KeySlotRow`) with its radio mark.
//!
//! A row says four things and no more: whose key it is (the key), its name,
//! its fingerprint when known, and whether the slot is filled.
//!
//!   filled    the card's glass lifted once more, the key in gold, the
//!             fingerprint trailing quietly in mono.
//!   add       a dashed outline in the selection green reading "Add key" in
//!             that green, drawn so it can never pass for a key.
//!   inactive  a grey dashed outline naming an option not taken. It claims
//!             nothing, because that key is not in the vault.
//!
//! The row is the control: no pill beside it, no chevron. A row with nothing
//! to do is drawn the same and simply does nothing.
use std::fmt::Display;

use iced::{
    widget::{column, row, Space},
    Alignment, Length,
};

use crate::{
    component::text::new,
    icon,
    spacing::HSpacing,
    theme,
    widget::{Button, ColumnExt, Container, Element, RowExt, SpaceExt},
};

/// The phone's row: 48 points tall at the least, its padding and gaps.
const ROW_PADDING: [u16; 2] = [13 /* Top/Bottom */, 16 /* Left/Right */];
const KEY_SIZE: u32 = 20;
/// The card's inset and the room between the things in it.
pub const CARD_PADDING: u16 = 16;
pub const CARD_SPACING: u32 = 12;
/// The phone's radio mark.
const RADIO: f32 = 22.0;
const RADIO_DOT: f32 = 10.0;

/// How a key row is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Look {
    /// Holds a key, or one of 21st Capital's that is on its way.
    Filled,
    /// Empty and the client's to fill.
    Add,
    /// An option not taken.
    Inactive,
}

/// What a row says on its right, before the radio.
pub enum Trailing {
    None,
    /// A master fingerprint, in mono.
    Fingerprint(String),
    /// A short state, such as "added at creation".
    Note(String),
}

/// One key row of the vault overview.
pub struct KeySlot<'a, M> {
    look: Look,
    name: String,
    trailing: Trailing,
    info: Option<Element<'a, M>>,
    warning: Option<String>,
    radio: Option<bool>,
    on_press: Option<M>,
}

impl<'a, M: Clone + 'a> KeySlot<'a, M> {
    /// A slot holding a key, under its name.
    pub fn filled(name: impl Display) -> Self {
        Self::new(Look::Filled, name)
    }

    /// An empty slot; `label` is what the row says ("Add key").
    pub fn add(label: impl Display) -> Self {
        Self::new(Look::Add, label)
    }

    /// An option not taken, by its name.
    pub fn inactive(name: impl Display) -> Self {
        Self::new(Look::Inactive, name)
    }

    fn new(look: Look, name: impl Display) -> Self {
        Self {
            look,
            name: name.to_string(),
            trailing: Trailing::None,
            info: None,
            warning: None,
            radio: None,
            on_press: None,
        }
    }

    pub fn trailing(mut self, trailing: Trailing) -> Self {
        self.trailing = trailing;
        self
    }

    /// An info dot after the name.
    pub fn info(mut self, info: Option<impl Into<Element<'a, M>>>) -> Self {
        self.info = info.map(Into::into);
        self
    }

    /// A line under the name, in red.
    pub fn warning(mut self, warning: Option<String>) -> Self {
        self.warning = warning;
        self
    }

    /// The radio mark at the end of a row that is one of two options.
    pub fn radio(mut self, on: bool) -> Self {
        self.radio = Some(on);
        self
    }

    pub fn on_press_maybe(mut self, msg: Option<M>) -> Self {
        self.on_press = msg;
        self
    }
}

impl<'a, M: Clone + 'a> From<KeySlot<'a, M>> for Element<'a, M> {
    fn from(slot: KeySlot<'a, M>) -> Self {
        let (key, name): (theme::text::Tone, theme::text::Tone) = match slot.look {
            Look::Filled => (theme::text::gold, theme::text::hero),
            Look::Add => (theme::text::accent, theme::text::accent),
            Look::Inactive => (theme::text::muted, theme::text::muted),
        };
        let title = row![new::caption_semi(slot.name).style(name)]
            .push_maybe(slot.info)
            .spacing(HSpacing::S)
            .align_y(Alignment::Center);
        let body = column![title]
            .push_maybe(
                slot.warning
                    .map(|w| new::small_caption(w).style(theme::text::error)),
            )
            .spacing(2)
            .width(Length::Fill);
        let trailing: Option<Element<'a, M>> = match slot.trailing {
            Trailing::None => None,
            Trailing::Fingerprint(fp) => Some(new::mono_small(fp).style(theme::text::muted).into()),
            Trailing::Note(note) => Some(new::small_caption(note).style(theme::text::muted).into()),
        };
        let content = row![icon::key_icon().size(KEY_SIZE).style(key), body]
            .push_maybe(trailing)
            .push_maybe(slot.radio.map(radio_mark))
            .spacing(HSpacing::ML)
            .align_y(Alignment::Center)
            .width(Length::Fill);
        Button::new(content)
            .padding(ROW_PADDING)
            .width(Length::Fill)
            .style(match slot.look {
                Look::Filled => theme::button::key_slot_filled,
                Look::Add => theme::button::key_slot_add,
                Look::Inactive => theme::button::key_slot_inactive,
            })
            .on_press_maybe(slot.on_press)
            .into()
    }
}

/// One answer of a question on the card: the glass row with the answer, the
/// radio mark at its end, framed in green once chosen (the phone's compact
/// choice card). `info` sits after the answer.
pub fn choice<'a, M: Clone + 'a>(
    title: impl Display,
    info: Option<Element<'a, M>>,
    on: bool,
    on_press: Option<M>,
) -> Element<'a, M> {
    let content = row![new::caption_semi(title.to_string()).style(theme::text::hero)]
        .push_maybe(info)
        .push(Space::with_width(Length::Fill))
        .push(radio_mark(on))
        .spacing(HSpacing::S)
        .align_y(Alignment::Center)
        .width(Length::Fill);
    Button::new(content)
        .padding(ROW_PADDING)
        .width(Length::Fill)
        .style(if on {
            theme::button::key_slot_chosen
        } else {
            theme::button::key_slot_filled
        })
        .on_press_maybe(on_press)
        .into()
}

/// The radio circle: a ring, and the green dot inside it once chosen.
pub fn radio_mark<'a, M: 'a>(on: bool) -> Element<'a, M> {
    let dot: Element<'a, M> = if on {
        Container::new(Space::new())
            .width(Length::Fixed(RADIO_DOT))
            .height(Length::Fixed(RADIO_DOT))
            .style(theme::container::radio_dot)
            .into()
    } else {
        Space::new().into()
    };
    Container::new(dot)
        .width(Length::Fixed(RADIO))
        .height(Length::Fixed(RADIO))
        .center_x(Length::Fixed(RADIO))
        .center_y(Length::Fixed(RADIO))
        .style(if on {
            theme::container::radio_ring_on
        } else {
            theme::container::radio_ring
        })
        .into()
}

/// A quiet label over a group of rows: "Primary Keys 2/3:", "Heirs".
pub fn label<'a, M: 'a>(text: impl Display, info: Option<Element<'a, M>>) -> Element<'a, M> {
    row![new::label(text.to_string()).style(theme::text::muted)]
        .push_maybe(info)
        .spacing(HSpacing::S)
        .align_y(Alignment::Center)
        .into()
}

/// The card: the phone's glass, its larger corner, its inset.
pub fn card<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> Container<'a, M> {
    Container::new(content)
        .padding(CARD_PADDING)
        .width(Length::Fill)
        .style(theme::card::overview)
}
