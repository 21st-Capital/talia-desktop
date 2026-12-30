//! Talia: the page a transaction ends on once it is on its way (decided
//! 2026-12-30), the iPhone app's Sent page in two columns: the drawn tick,
//! what was sent and Done at the left, the receipt and the link to follow it
//! by at the right. In a narrow pane the two stand one under the other.
//!
//! The pen draws the tick, then the words settle in, then the cards
//! ([`pen_mark`], [`crate::motion::settle`]).
use iced::{
    alignment::Horizontal,
    widget::{column, qr_code, row, Space},
    Alignment, Length, Size,
};

use crate::{
    component::{
        button::web_link,
        card::CardPadding,
        panels::ending::Columns,
        pen_mark, qr,
        text::{fit, new},
    },
    motion::{settle, Scene},
    spacing::{HSpacing, VSpacing},
    theme,
    widget::{Container, Element},
};

/// The left column's share of the page.
const LEFT_SHARE: f32 = 11.0 / 27.0;
/// Under this width the link stands under its code, not beside it.
const LINK_BESIDE_FROM: f32 = 340.0;

/// What the page says.
pub struct Sent<'a, M> {
    pub scene: Scene,
    /// "Sent".
    pub title: String,
    /// The amount and its value in money; `None` when it is not known.
    pub amount: Option<String>,
    pub fiat: Option<String>,
    /// "On its way. It shows as pending in the vault until it confirms."
    pub line: String,
    pub done: Element<'a, M>,
    /// The receipt.
    pub card: Element<'a, M>,
    pub track: Option<Follow<'a, M>>,
}

/// The "Track it" card: of one transaction, or of several.
pub enum Follow<'a, M> {
    One(Track<'a, M>),
    Each(Tracks<M>),
}

/// The card of one transaction.
pub struct Track<'a, M> {
    pub title: String,
    /// The link as it is read: its site, and the transaction shortened.
    pub link: [String; 2],
    /// The whole link as a code ([`qr::compact_data`]).
    pub code: Option<&'a qr_code::Data>,
    /// What pressing the link does, and the copy icon next to it.
    pub open: M,
    pub copy: M,
}

/// The card of several: a row per coin, each with its own link.
pub struct Tracks<M> {
    pub title: String,
    /// Where the links lead: "mempool.space".
    pub site: String,
    pub coins: Vec<Coin<M>>,
}

pub struct Coin<M> {
    /// "Coin 1".
    pub name: String,
    pub amount: String,
    /// The transaction shortened: the link of this coin.
    pub transaction: String,
    pub open: M,
    pub copy: M,
}

/// The page in `room`, in the middle of it when it is shorter.
pub fn page<'a, M: Clone + 'a>(sent: Sent<'a, M>, room: Size) -> Element<'a, M> {
    let columns = Columns::of(room.width, LEFT_SHARE);
    let scene = sent.scene;

    let amount = sent
        .amount
        .map(|amount| fit::hero(amount, columns.left).style(theme::text::hero));
    let fiat = sent
        .fiat
        .map(|fiat| new::caption(fiat).style(theme::text::secondary));
    let title = column![
        new::d2(sent.title)
            .style(theme::text::hero)
            .align_x(Horizontal::Center),
        amount,
        fiat
    ]
    .spacing(VSpacing::XS)
    .align_x(Horizontal::Center)
    .width(Length::Fill);
    let line = column![
        new::caption(sent.line)
            .style(theme::text::secondary)
            .align_x(Horizontal::Center),
        sent.done
    ]
    .spacing(VSpacing::L)
    .align_x(Horizontal::Center)
    .width(Length::Fill);
    let left = column![
        pen_mark::tick(scene),
        Space::new().height(VSpacing::SM),
        settle(scene, pen_mark::WORDS, title),
        Space::new().height(VSpacing::L),
        settle(scene, pen_mark::CARDS, line)
    ]
    .align_x(Horizontal::Center)
    .width(columns.left);

    let track = sent.track.map(|track| match track {
        Follow::One(track) => track_card(track, columns.right),
        Follow::Each(tracks) => tracks_card(tracks),
    });
    let cards = column![sent.card, track].spacing(VSpacing::L);
    columns.page(left, settle(scene, pen_mark::CARDS, cards), room.height)
}

fn track_card<'a, M: Clone + 'a>(track: Track<'a, M>, width: f32) -> Element<'a, M> {
    let beside = width >= LINK_BESIDE_FROM;
    let align = if beside {
        Horizontal::Left
    } else {
        Horizontal::Center
    };
    let words = column![
        new::h3_semi(track.title).style(theme::text::hero),
        web_link(track.link, align, track.open, track.copy)
    ]
    .spacing(VSpacing::S)
    .align_x(align)
    .width(Length::Fill);
    let code = track.code.map(|code| qr::compact(code));
    let content: Element<'a, M> = if beside {
        row![code, words]
            .spacing(HSpacing::L)
            .align_y(Alignment::Center)
            .into()
    } else {
        column![code, words]
            .spacing(VSpacing::M)
            .align_x(Horizontal::Center)
            .width(Length::Fill)
            .into()
    };
    Container::new(content)
        .padding(CardPadding::Soft)
        .width(Length::Fill)
        .style(theme::card::simple)
        .into()
}

fn tracks_card<'a, M: Clone + 'a>(tracks: Tracks<M>) -> Element<'a, M> {
    let title = row![
        new::h3_semi(tracks.title)
            .style(theme::text::hero)
            .width(Length::Fill),
        new::caption(tracks.site).style(theme::text::secondary)
    ]
    .spacing(HSpacing::M)
    .align_y(Alignment::Center);
    let coins = tracks.coins.into_iter().map(|coin| {
        let name = row![
            new::caption(coin.name)
                .style(theme::text::secondary)
                .width(Length::Fill),
            new::b5_medium(coin.amount).style(theme::text::hero)
        ];
        column![
            name.spacing(HSpacing::M).align_y(Alignment::Center),
            web_link([coin.transaction], Horizontal::Left, coin.open, coin.copy)
        ]
        .spacing(2)
        .into()
    });
    let coins = std::iter::once(title.into()).chain(coins);
    Container::new(column(coins).spacing(VSpacing::SM))
        .padding(CardPadding::Soft)
        .width(Length::Fill)
        .style(theme::card::simple)
        .into()
}
