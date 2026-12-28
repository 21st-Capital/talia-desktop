//! Talia: the iPhone app's "Details" card (decided 2026-11-30).
//!
//! One fact per row: a grey label at the left and its value at the right,
//! never cut. An address, a transaction ID or a fingerprint is a mono fact
//! and is shortened in the middle ([`shorten`]), with the whole value behind
//! its copy button. A fact may carry a quiet second line (the fee's rate) and
//! one small control at its end (copy, "add").
//!
//! ```ignore
//! facts::card(
//!     Some(t!("tx-details")),
//!     vec![
//!         facts::mono(t!("tx-to"), facts::shorten(&address, 12, 6)).copy(Message::Clipboard(address)),
//!         facts::text(t!("tx-network-fee"), "1830 sats").under("5 sat/vB"),
//!     ],
//! )
//! ```
use std::fmt::Display;

use iced::{
    alignment::Horizontal,
    widget::{column, row},
    Alignment, Length,
};

use crate::{
    component::{button, card::CardPadding, text::new},
    spacing::{HSpacing, VSpacing},
    theme,
    widget::{Column, Container, Element},
};

/// What a fact's value is drawn as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Face {
    Text,
    /// An address, a transaction ID, a fingerprint.
    Mono,
    /// Done or arrived, in green.
    Positive,
}

/// One row of the card.
pub struct Fact<'a, M> {
    label: String,
    value: String,
    face: Face,
    sub: Option<String>,
    trailing: Option<Element<'a, M>>,
}

/// A fact in the text face.
pub fn text<'a, M>(label: impl Display, value: impl Display) -> Fact<'a, M> {
    Fact {
        label: label.to_string(),
        value: value.to_string(),
        face: Face::Text,
        sub: None,
        trailing: None,
    }
}

/// A fact in the mono face.
pub fn mono<'a, M>(label: impl Display, value: impl Display) -> Fact<'a, M> {
    Fact {
        face: Face::Mono,
        ..text(label, value)
    }
}

impl<'a, M: Clone + 'a> Fact<'a, M> {
    /// A quiet line under the value, at its side of the row.
    pub fn under(mut self, sub: impl Display) -> Self {
        self.sub = Some(sub.to_string());
        self
    }

    pub fn face(mut self, face: Face) -> Self {
        self.face = face;
        self
    }

    /// A copy button after the value.
    pub fn copy(mut self, msg: M) -> Self {
        self.trailing = Some(button::btn_copy(Some(msg)).into());
        self
    }

    /// A green word after the value that does something: "add", "edit".
    pub fn link(mut self, label: impl Display, msg: Option<M>) -> Self {
        self.trailing = Some(button::subtle_link(label, msg));
        self
    }

    fn view(self) -> Element<'a, M> {
        let has_value = !self.value.is_empty();
        let value = match self.face {
            Face::Text => new::b5_medium(self.value).style(theme::text::hero),
            Face::Mono => new::mono(self.value).style(theme::text::hero),
            Face::Positive => new::b5_medium(self.value).style(theme::text::success),
        };
        let sub = self
            .sub
            .map(|sub| new::small_caption(sub).style(theme::text::secondary));
        let value = has_value.then_some(value);
        let right = column![value, sub]
            .spacing(2)
            .align_x(Horizontal::Right)
            .width(Length::Fill);
        row![
            new::caption(self.label).style(theme::text::secondary),
            right,
            self.trailing,
        ]
        .spacing(HSpacing::M)
        .align_y(Alignment::Center)
        .width(Length::Fill)
        .into()
    }
}

/// The middle of a long value replaced by an ellipsis: its first `head` and
/// last `tail` characters. A value that would not get shorter is kept whole.
pub fn shorten(value: &str, head: usize, tail: usize) -> String {
    let chars: Vec<char> = value.chars().collect();
    if chars.len() <= head + tail + 1 {
        return value.to_string();
    }
    let start: String = chars[..head].iter().collect();
    let end: String = chars[chars.len() - tail..].iter().collect();
    format!("{start}…{end}")
}

/// A transaction ID as a fact shows it: "86be47a5ec…ac1cd35e05".
pub fn short_txid(txid: &str) -> String {
    shorten(txid, 10, 10)
}

/// An address as a fact shows it: "tb1qqurs0pc8…swpq8tv".
pub fn short_address(address: &str) -> String {
    shorten(address, 12, 6)
}

/// The facts alone, for a card that already exists (a coin's unfolded row).
pub fn rows<'a, M: Clone + 'a>(facts: Vec<Fact<'a, M>>) -> Column<'a, M> {
    facts
        .into_iter()
        .fold(Column::new().spacing(VSpacing::SM), |col, fact| {
            col.push(fact.view())
        })
}

/// The card: an optional title, the facts, and whatever follows them inside
/// the same card (a note being edited).
pub fn card_with_footer<'a, M: Clone + 'a>(
    title: Option<String>,
    facts: Vec<Fact<'a, M>>,
    footer: Option<Element<'a, M>>,
) -> Element<'a, M> {
    card_with(title, None, None, facts, footer)
}

/// Talia: the card with something drawn between its title and its facts,
/// a draft's diagram (decided 2026-12-01), and a link at the end of the
/// title's line, where the iPhone app has its own (decided 2026-12-28).
pub fn card_with<'a, M: Clone + 'a>(
    title: Option<String>,
    link: Option<Element<'a, M>>,
    top: Option<Element<'a, M>>,
    facts: Vec<Fact<'a, M>>,
    footer: Option<Element<'a, M>>,
) -> Element<'a, M> {
    let title = title.map(|title| {
        row![
            new::h3_semi(title)
                .style(theme::text::hero)
                .width(Length::Fill),
            link
        ]
        .spacing(HSpacing::M)
        .align_y(Alignment::Center)
    });
    Container::new(column![title, top, rows(facts), footer].spacing(VSpacing::M))
        .padding(CardPadding::Soft)
        .width(Length::Fill)
        .style(theme::card::simple)
        .into()
}

pub fn card<'a, M: Clone + 'a>(title: Option<String>, facts: Vec<Fact<'a, M>>) -> Element<'a, M> {
    card_with_footer(title, facts, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_value_keeps_its_two_ends() {
        let txid = "86be47a5eca8e6b626233ff0260bfbdd8b38bdb67fdedea9d7e57eac1cd35e05";
        assert_eq!(short_txid(txid), "86be47a5ec…ac1cd35e05");
        assert_eq!(
            short_address("tb1qqurswpc8qurswpc8qurswpc8qurswpc8swpq8tv"),
            "tb1qqurswpc8…wpq8tv"
        );
    }

    #[test]
    fn a_short_value_is_kept_whole() {
        assert_eq!(shorten("abcdef", 3, 3), "abcdef");
        assert_eq!(shorten("abcdefg", 3, 3), "abcdefg");
        assert_eq!(shorten("abcdefgh", 3, 3), "abc…fgh");
        assert_eq!(shorten("", 3, 3), "");
    }
}
