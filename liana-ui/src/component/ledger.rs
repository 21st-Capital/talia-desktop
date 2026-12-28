//! Talia: the one history row, the iPhone app's (decided 2026-11-30).
//!
//! A round mark (green arrow down for coins arriving, red arrow up for coins
//! leaving), "Received" or "Sent" as the headline with the note under it, and
//! the amount at the right: green with a plus when received, with a minus
//! when sent. Rows are grouped under date lines, each day one card with its
//! rows parted by hairlines (option A, picked 2026-12-01). A row never reads
//! "(No label)": without a note the headline stands alone.
//!
//! Home, Transactions and Drafts all draw this row, so a change here changes
//! all three. A page builds its rows like this:
//!
//! ```ignore
//! let groups = ledger::group_by_day(txs.iter().enumerate(), |(_, tx)| tx.time);
//! ledger::grouped(groups, |(i, tx)| {
//!     ledger::row(
//!         ledger::Entry::new(tx.kind.into())
//!             .note(ledger::note(&tx.label()))
//!             .amount(tx.amount)
//!             .waiting(tx.time.is_none()),
//!         Some(Message::Select(i)),
//!     )
//! })
//! ```
//!
//! Drafts keep their own state text: pass the headline with
//! [`Entry::title`] and the state with [`Entry::status`].
use std::fmt::Display;

use bitcoin::Amount;
use chrono::{DateTime, Datelike, Local, NaiveDate, TimeZone, Utc};
use iced::{
    alignment::Horizontal,
    widget::{column, Space},
    Alignment, Length,
};
use liana::{label::Label, transaction::PaymentKind};
use liana_i18n::t;

use crate::{
    component::{
        amount::{btc_plain, or_hidden, or_hidden_small},
        status::{status_text, Status, Tone},
        text::new,
    },
    icon,
    spacing::{HSpacing, VSpacing},
    theme,
    widget::{Button, Column, Container, Element},
};

/// The mark's diameter.
pub const MARK_SIZE: u32 = 44;
const ARROW_SIZE: u32 = 20;
/// A row's room above and below, and at its left and right inside a day's
/// card.
const ROW_PADDING: [u16; 2] = [10 /* Top/Bottom */, ROW_INSET /* Left/Right */];
const ROW_INSET: u16 = 14;

/// Which way the coins went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// Coins arriving: green, arrow down.
    In,
    /// Coins leaving: red, arrow up.
    Out,
    /// The vault paying itself: the circular arrow.
    Refresh,
}

impl From<PaymentKind> for Direction {
    fn from(kind: PaymentKind) -> Self {
        match kind {
            PaymentKind::Incoming => Direction::In,
            PaymentKind::Outgoing => Direction::Out,
            PaymentKind::SendToSelf => Direction::Refresh,
        }
    }
}

/// The round mark of a row, drawn on the page.
pub fn mark<'a, M: 'a>(direction: Direction) -> Container<'a, M> {
    let (glyph, style): (_, fn(&theme::Theme) -> _) = match direction {
        Direction::In => (icon::arrow_down(), theme::badge::tx_in),
        Direction::Out => (icon::send_icon(), theme::badge::tx_out),
        Direction::Refresh => (icon::reload_icon(), theme::badge::tx_refresh),
    };
    mark_with(glyph, style)
}

/// Talia: the round mark of a row inside a card (decided 2026-12-01): its
/// own tints, so the green and the red circle show on the card's ground in
/// Light and Dark; the page's tints melt into a dark card. Every history row
/// now sits in a card: a day's on Home and Transactions, its own on Drafts.
pub fn mark_on_card<'a, M: 'a>(direction: Direction) -> Container<'a, M> {
    let (glyph, style): (_, fn(&theme::Theme) -> _) = match direction {
        Direction::In => (icon::arrow_down(), theme::badge::tx_in_on_card),
        Direction::Out => (icon::send_icon(), theme::badge::tx_out_on_card),
        Direction::Refresh => (icon::reload_icon(), theme::badge::tx_refresh),
    };
    mark_with(glyph, style)
}

fn mark_with<'a, M: 'a>(
    glyph: crate::widget::Text<'a>,
    style: fn(&theme::Theme) -> iced::widget::container::Style,
) -> Container<'a, M> {
    Container::new(glyph.size(ARROW_SIZE))
        .center_x(MARK_SIZE)
        .center_y(MARK_SIZE)
        .style(style)
}

/// The headline of a row: "Received", "Sent" or "Refresh", as on the iPhone.
pub fn title(direction: Direction) -> String {
    match direction {
        Direction::In => t!("ledger-received"),
        Direction::Out => t!("ledger-sent"),
        Direction::Refresh => t!("ledger-refresh"),
    }
}

/// The amount as a row writes it: "+0.05 BTC" received,
/// "−0.03 BTC" sent, no sign when the vault paid itself.
pub fn signed_amount(direction: Direction, amount: Amount) -> String {
    let sign = match direction {
        Direction::In => "+",
        Direction::Out => "\u{2212}",
        Direction::Refresh => "",
    };
    format!("{sign}{}", btc_plain(&amount))
}

/// The note of a row: the label the user gave, or nothing. Never a
/// placeholder.
pub fn note(label: &Label) -> Option<String> {
    label
        .value()
        .map(str::trim)
        .filter(|note| !note.is_empty())
        .map(str::to_string)
}

/// What one row shows.
#[derive(Debug, Clone)]
pub struct Entry {
    direction: Direction,
    title: String,
    note: Option<String>,
    status: Vec<Status>,
    amount: Option<Amount>,
    is_cost: bool,
    fiat: Option<String>,
    hidden: bool,
    unfolded: Option<bool>,
}

impl Entry {
    pub fn new(direction: Direction) -> Self {
        Self {
            direction,
            title: title(direction),
            note: None,
            status: Vec::new(),
            amount: None,
            is_cost: false,
            fiat: None,
            hidden: false,
            unfolded: None,
        }
    }

    /// Talia: while balances are hidden, dots for the amount and its value
    /// in money (decided 2026-12-02).
    pub fn hidden(mut self, hidden: bool) -> Self {
        self.hidden = hidden;
        self
    }

    /// Talia: this row stands for several, shown under it when `unfolded`:
    /// an arrow beside the headline says so (decided 2026-12-28).
    pub fn folds(mut self, unfolded: bool) -> Self {
        self.unfolded = Some(unfolded);
        self
    }

    /// A headline other than "Sent" or "Received": a draft's.
    pub fn title(mut self, title: impl Display) -> Self {
        self.title = title.to_string();
        self
    }

    /// The user's note, the second line. See [`note`].
    pub fn note(mut self, note: Option<String>) -> Self {
        self.note = note;
        self
    }

    /// The amount at the right, signed and coloured by the direction.
    pub fn amount(mut self, amount: Amount) -> Self {
        self.amount = Some(amount);
        self
    }

    /// Talia: what the vault paid to pay itself: a refresh costs its network
    /// fee and nothing else, as the iPhone lists it (decided 2026-12-28).
    pub fn cost(mut self, fee: Amount) -> Self {
        self.is_cost = true;
        self.amount(fee)
    }

    /// The amount's value in money, the quiet line under it.
    pub fn fiat(mut self, fiat: Option<String>) -> Self {
        self.fiat = fiat;
        self
    }

    /// A line of state under the headline, in its tone's colour.
    pub fn status(mut self, status: Status) -> Self {
        self.status.push(status);
        self
    }

    /// A quiet word under the headline ("Batch", "Payjoin") when `shown`.
    pub fn tag(self, shown: bool, word: impl Display) -> Self {
        if shown {
            self.status(Status::quiet(word))
        } else {
            self
        }
    }

    /// "Waiting for confirmation" in grey, for a payment no block holds yet.
    pub fn waiting(self, waiting: bool) -> Self {
        self.tag(waiting, t!("ledger-waiting"))
    }

    /// The lines under the headline, in order: the note, then each status.
    /// Several statuses share one line, separated by a middle dot.
    pub fn lines(&self) -> Vec<String> {
        let mut lines: Vec<String> = self.note.iter().cloned().collect();
        if !self.status.is_empty() {
            let line: Vec<&str> = self.status.iter().map(|s| s.text.as_str()).collect();
            lines.push(line.join(" \u{B7} "));
        }
        lines
    }

    /// The amount's text, if the row has an amount.
    pub fn amount_text(&self) -> Option<String> {
        let signed_as = if self.is_cost {
            Direction::Out
        } else {
            self.direction
        };
        self.amount
            .map(|a| or_hidden(signed_amount(signed_as, a), self.hidden))
    }

    /// The value in money's text, if the row has one.
    pub fn fiat_text(&self) -> Option<String> {
        self.fiat
            .clone()
            .map(|fiat| or_hidden_small(fiat, self.hidden))
    }
}

/// Room between a day's card and its rows, so a row's highlight sits inside
/// the card's corner.
const DAY_CARD_PADDING: u16 = 6;
/// Where a hairline starts inside a day's card: under the headline, past the
/// mark.
const HAIRLINE_INSET: f32 = ROW_INSET as f32 + MARK_SIZE as f32 + HSpacing::L.pixels() as f32;

/// One history row, for a day's card (see [`grouped`]). `on_press` opens the
/// transaction.
pub fn row<'a, M: Clone + 'a>(entry: Entry, on_press: Option<M>) -> Element<'a, M> {
    Button::new(row_content(entry).padding(ROW_PADDING))
        .padding(0)
        .width(Length::Fill)
        .style(theme::button::ledger_row)
        .on_press_maybe(on_press)
        .into()
}

/// Talia: one row in its own card (decided 2026-11-30): for Drafts, whose rows are things still to sign, not
/// history. The whole card opens the draft.
pub fn card_row<'a, M: Clone + 'a>(entry: Entry, on_press: Option<M>) -> Element<'a, M> {
    Container::new(
        Button::new(row_content(entry).padding(CARD_ROW_PADDING))
            .padding(0)
            .width(Length::Fill)
            .style(theme::button::bare)
            .on_press_maybe(on_press),
    )
    .width(Length::Fill)
    .style(theme::card::simple)
    .into()
}

/// Inside a row's card.
const CARD_ROW_PADDING: [u16; 2] = [14 /* Top/Bottom */, 20 /* Left/Right */];

/// The mark, the headline with its lines, and the amount, side by side.
fn row_content<'a, M: 'a>(entry: Entry) -> iced::widget::Row<'a, M, theme::Theme> {
    let amount_text = entry.amount_text();
    let fiat = entry.fiat_text();
    let Entry {
        direction,
        title,
        note,
        status,
        unfolded,
        ..
    } = entry;

    let note = note.map(|note| {
        new::caption(note)
            .style(theme::text::secondary)
            // A word longer than the line breaks: it ran over the amount
            // (decided 2026-12-28).
            .wrapping(iced::widget::text::Wrapping::WordOrGlyph)
    });
    let status = (!status.is_empty()).then(|| {
        let mut line = iced::widget::row![]
            .spacing(HSpacing::M)
            .align_y(Alignment::Center);
        for (i, status) in status.into_iter().enumerate() {
            if i > 0 {
                line = line.push(status_text("\u{B7}", Tone::Quiet));
            }
            line = line.push(status_text(status.text, status.tone));
        }
        line.wrap()
    });
    let arrow = unfolded.map(|unfolded| {
        if unfolded {
            icon::up_icon()
        } else {
            icon::down_icon()
        }
        .size(ARROW_SIZE)
        .style(theme::text::secondary)
    });
    let title = iced::widget::row![new::h3_semi(title).style(theme::text::hero), arrow]
        .spacing(HSpacing::S)
        .align_y(Alignment::Center);
    let left = column![title, note, status].spacing(2).width(Length::Fill);

    let amount = amount_text.map(|text| {
        new::h3_semi(text).style(match direction {
            Direction::In => theme::amount::receive,
            Direction::Out => theme::text::hero,
            Direction::Refresh => theme::amount::refresh,
        })
    });
    let fiat = fiat.map(|fiat| new::caption(fiat).style(theme::text::secondary));
    let right = column![amount, fiat].spacing(2).align_x(Horizontal::Right);

    iced::widget::row![mark_on_card(direction), left, right]
        .spacing(HSpacing::L)
        .align_y(Alignment::Center)
        .width(Length::Fill)
}

/// The day a group of rows belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Day {
    /// No block holds these yet: they lead the list.
    Pending,
    Date(NaiveDate),
}

/// Split rows into runs of the same day, keeping their order. `time` is when
/// a row was confirmed; rows without a time form the pending group. The day
/// is the user's own, in local time.
pub fn group_by_day<T>(
    items: impl IntoIterator<Item = T>,
    time: impl Fn(&T) -> Option<DateTime<Utc>>,
) -> Vec<(Day, Vec<T>)> {
    group_by_day_in(items, time, &Local)
}

/// [`group_by_day`] in a given time zone.
pub fn group_by_day_in<T, Tz: TimeZone>(
    items: impl IntoIterator<Item = T>,
    time: impl Fn(&T) -> Option<DateTime<Utc>>,
    zone: &Tz,
) -> Vec<(Day, Vec<T>)> {
    let mut groups: Vec<(Day, Vec<T>)> = Vec::new();
    for item in items {
        let day = match time(&item) {
            Some(time) => Day::Date(time.with_timezone(zone).date_naive()),
            None => Day::Pending,
        };
        match groups.last_mut() {
            Some((last, rows)) if *last == day => rows.push(item),
            _ => groups.push((day, vec![item])),
        }
    }
    groups
}

fn month_name(month: u32) -> String {
    match month {
        1 => t!("date-month-1"),
        2 => t!("date-month-2"),
        3 => t!("date-month-3"),
        4 => t!("date-month-4"),
        5 => t!("date-month-5"),
        6 => t!("date-month-6"),
        7 => t!("date-month-7"),
        8 => t!("date-month-8"),
        9 => t!("date-month-9"),
        10 => t!("date-month-10"),
        11 => t!("date-month-11"),
        _ => t!("date-month-12"),
    }
}

/// The line over a group: "7 November 2026" (German: "7. November 2026"), or
/// "Pending" for payments no block holds yet.
pub fn day_label(day: Day) -> String {
    match day {
        Day::Pending => t!("ledger-pending"),
        Day::Date(date) => t!(
            "ledger-day",
            day = date.day().to_string(),
            month = month_name(date.month()),
            year = date.year().to_string()
        ),
    }
}

/// The quiet line over a group of rows.
pub fn day_header<'a, M: 'a>(day: Day) -> Element<'a, M> {
    Container::new(new::caption(day_label(day)).style(theme::text::muted))
        .padding([0, ROW_INSET])
        .into()
}

/// The groups of [`group_by_day`] drawn as a list: a date line, then the
/// day's rows in one card, parted by hairlines.
pub fn grouped<'a, T, M: 'a>(
    groups: Vec<(Day, Vec<T>)>,
    row: impl Fn(T) -> Element<'a, M>,
) -> Element<'a, M> {
    let hairline = || {
        iced::widget::row![
            Space::new().width(HAIRLINE_INSET),
            Container::new(Space::new().width(Length::Fill).height(1))
                .width(Length::Fill)
                .style(theme::card::hairline),
            Space::new().width(f32::from(ROW_INSET)),
        ]
    };
    groups
        .into_iter()
        .fold(Column::new().spacing(VSpacing::XL), |list, (day, items)| {
            let mut rows = Column::new();
            for (i, item) in items.into_iter().enumerate() {
                if i > 0 {
                    rows = rows.push(hairline());
                }
                rows = rows.push(row(item));
            }
            let card = Container::new(rows)
                .padding(DAY_CARD_PADDING)
                .width(Length::Fill)
                .style(theme::card::simple);
            list.push(column![day_header(day), card].spacing(VSpacing::S))
        })
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::FixedOffset;

    fn at(rfc3339: &str) -> Option<DateTime<Utc>> {
        Some(
            DateTime::parse_from_rfc3339(rfc3339)
                .unwrap()
                .with_timezone(&Utc),
        )
    }

    fn date(y: i32, m: u32, d: u32) -> Day {
        Day::Date(NaiveDate::from_ymd_opt(y, m, d).unwrap())
    }

    #[test]
    fn rows_group_by_day_in_their_order() {
        let rows = vec![
            ("waiting", None),
            ("a", at("2026-11-07T10:00:00Z")),
            ("b", at("2026-11-07T08:00:00Z")),
            ("c", at("2026-10-18T12:00:00Z")),
            ("d", at("2026-09-18T12:00:00Z")),
        ];
        let groups = group_by_day_in(rows, |(_, time)| *time, &Utc);
        let names: Vec<(Day, Vec<&str>)> = groups
            .into_iter()
            .map(|(day, rows)| (day, rows.into_iter().map(|(name, _)| name).collect()))
            .collect();
        assert_eq!(
            names,
            vec![
                (Day::Pending, vec!["waiting"]),
                (date(2026, 11, 7), vec!["a", "b"]),
                (date(2026, 10, 18), vec!["c"]),
                (date(2026, 9, 18), vec!["d"]),
            ]
        );
    }

    #[test]
    fn the_day_is_the_users_own_not_utc() {
        // 22:30 UTC on the 7th is already the 8th in Dubai (UTC+4).
        let dubai = FixedOffset::east_opt(4 * 3600).unwrap();
        let rows = vec![at("2026-11-07T22:30:00Z"), at("2026-11-07T19:00:00Z")];
        let groups = group_by_day_in(rows.clone(), |time| *time, &dubai);
        assert_eq!(
            groups.iter().map(|(day, _)| *day).collect::<Vec<_>>(),
            vec![date(2026, 11, 8), date(2026, 11, 7)]
        );
        let groups = group_by_day_in(rows, |time| *time, &Utc);
        assert_eq!(groups.len(), 1);
    }

    #[test]
    fn no_rows_no_groups() {
        let groups = group_by_day_in(Vec::<Option<DateTime<Utc>>>::new(), |time| *time, &Utc);
        assert!(groups.is_empty());
    }

    #[test]
    fn amounts_carry_the_sign_of_their_direction() {
        let amount = Amount::from_sat(5_000_000);
        assert_eq!(signed_amount(Direction::In, amount), "+0.05 BTC");
        assert_eq!(
            signed_amount(Direction::Out, Amount::from_sat(3_000_000)),
            "\u{2212}0.03 BTC"
        );
        assert_eq!(
            signed_amount(Direction::Refresh, Amount::from_sat(123_456_789)),
            "1.23456789 BTC"
        );
    }

    #[test]
    fn a_row_never_shows_a_placeholder_for_a_missing_note() {
        assert_eq!(note(&Label::None), None);
        assert_eq!(note(&Label::Own("  ".to_string())), None);
        assert_eq!(
            note(&Label::Own("Paid invoice".to_string())),
            Some("Paid invoice".to_string())
        );
        // A note inherited from the address still shows.
        assert_eq!(
            note(&Label::Address("From exchange".to_string())),
            Some("From exchange".to_string())
        );
        let bare = Entry::new(Direction::Out).note(note(&Label::None));
        assert!(bare.lines().is_empty());
    }

    #[test]
    fn row_text() {
        liana_i18n::set_locale(liana_i18n::SupportedLocale::En);
        let received = Entry::new(Direction::In)
            .note(Some("Monthly top-up".to_string()))
            .amount(Amount::from_sat(5_000_000));
        assert_eq!(received.title, "Received");
        assert_eq!(received.lines(), ["Monthly top-up"]);
        assert_eq!(received.amount_text().as_deref(), Some("+0.05 BTC"));

        let waiting = Entry::new(Direction::Out)
            .amount(Amount::from_sat(3_000_000))
            .tag(true, "Batch")
            .tag(false, "Payjoin")
            .waiting(true);
        assert_eq!(waiting.title, "Sent");
        assert_eq!(waiting.lines(), ["Batch \u{B7} Waiting for confirmation"]);

        // A refresh cost its fee; the row of several says it opens.
        let refresh = Entry::new(Direction::Refresh).cost(Amount::from_sat(212));
        assert_eq!(refresh.title, "Refresh");
        assert_eq!(
            refresh.amount_text().as_deref(),
            Some("\u{2212}0.00000212 BTC")
        );
        assert_eq!(refresh.unfolded, None);
        assert_eq!(refresh.folds(false).unfolded, Some(false));

        // A draft keeps its own headline and state.
        let draft = Entry::new(Direction::Out)
            .title("Draft")
            .note(Some("Rent".to_string()))
            .status(Status::new("1 of 2 signatures", Tone::Caution));
        assert_eq!(draft.title, "Draft");
        assert_eq!(draft.lines(), ["Rent", "1 of 2 signatures"]);
        assert_eq!(draft.amount_text(), None);

        assert_eq!(title(Direction::Refresh), "Refresh");
    }

    #[test]
    fn day_labels() {
        liana_i18n::set_locale(liana_i18n::SupportedLocale::En);
        // The translation layer wraps each inserted value in invisible
        // direction marks; they are not part of what is read.
        let label: String = day_label(date(2026, 11, 7))
            .chars()
            .filter(|c| !matches!(c, '\u{2068}' | '\u{2069}'))
            .collect();
        assert_eq!(label, "7 November 2026");
        assert_eq!(day_label(Day::Pending), "Pending");
    }
}
