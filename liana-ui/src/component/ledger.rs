//! Talia: the one history row, the iPhone app's (decided 2026-11-30).
//!
//! A round mark (green arrow down for coins arriving, red arrow up for coins
//! leaving), "Received" or "Sent" as the headline with the note under it, and
//! the amount at the right: green with a plus when received, with a minus
//! when sent. Rows are flat on the page and grouped under date lines. A row
//! never reads "(No label)": without a note the headline stands alone.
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
        amount::btc_plain,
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
const ROW_PADDING: [u16; 2] = [10 /* Top/Bottom */, 8 /* Left/Right */];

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

/// The round mark of a row.
pub fn mark<'a, M: 'a>(direction: Direction) -> Container<'a, M> {
    let (glyph, style): (_, fn(&theme::Theme) -> _) = match direction {
        Direction::In => (icon::arrow_down(), theme::badge::tx_in),
        Direction::Out => (icon::send_icon(), theme::badge::tx_out),
        Direction::Refresh => (icon::reload_icon(), theme::badge::tx_out),
    };
    Container::new(glyph.size(ARROW_SIZE))
        .center_x(MARK_SIZE)
        .center_y(MARK_SIZE)
        .style(style)
}

/// The headline of a row: "Received", "Sent" or "To this vault".
pub fn title(direction: Direction) -> String {
    match direction {
        Direction::In => t!("ledger-received"),
        Direction::Out => t!("ledger-sent"),
        Direction::Refresh => t!("common-self-transfer"),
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
    fiat: Option<String>,
}

impl Entry {
    pub fn new(direction: Direction) -> Self {
        Self {
            direction,
            title: title(direction),
            note: None,
            status: Vec::new(),
            amount: None,
            fiat: None,
        }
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
        self.amount.map(|a| signed_amount(self.direction, a))
    }
}

/// Talia: how the history list is drawn, a design trial (decided
/// 2026-12-01). `TALIA_LIST_OPTION=A|B|C` picks a look; without it the list
/// stays as it was. Read once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListLook {
    /// Rows flat on the page: the look before the trial.
    Flat,
    /// A: each day is one card, its rows parted by hairlines.
    DayCards,
    /// B: each row is its own card.
    RowCards,
    /// C: flat rows on alternating bands, in a narrower column.
    Bands,
}

impl ListLook {
    fn parse(value: Option<&str>) -> Self {
        match value.map(str::trim) {
            Some("A") | Some("a") => ListLook::DayCards,
            Some("B") | Some("b") => ListLook::RowCards,
            Some("C") | Some("c") => ListLook::Bands,
            _ => ListLook::Flat,
        }
    }
}

/// The look chosen for this run.
pub fn list_look() -> ListLook {
    static LOOK: std::sync::OnceLock<ListLook> = std::sync::OnceLock::new();
    *LOOK.get_or_init(|| ListLook::parse(std::env::var("TALIA_LIST_OPTION").ok().as_deref()))
}

/// Talia: the widest the banded list grows, so the amount stays within
/// reach of its row's words on a wide window (decided 2026-12-01).
const BANDS_MAX_WIDTH: f32 = 860.0;
/// Room between a day's card and its rows, so a row's highlight sits inside
/// the card's corner.
const DAY_CARD_PADDING: u16 = 6;
/// Where a hairline starts inside a day's card: under the headline, past the
/// mark.
const HAIRLINE_INSET: f32 = ROW_INSET as f32 + MARK_SIZE as f32 + HSpacing::L.pixels() as f32;
/// A row's room at its left and right inside a day's card or a band.
const ROW_INSET: u16 = 14;

/// One history row. `on_press` opens the transaction.
pub fn row<'a, M: Clone + 'a>(entry: Entry, on_press: Option<M>) -> Element<'a, M> {
    row_in(list_look(), entry, on_press)
}

fn row_in<'a, M: Clone + 'a>(look: ListLook, entry: Entry, on_press: Option<M>) -> Element<'a, M> {
    let padding = match look {
        ListLook::Flat => ROW_PADDING,
        ListLook::RowCards => return card_row(entry, on_press),
        ListLook::DayCards | ListLook::Bands => [ROW_PADDING[0], ROW_INSET],
    };
    Button::new(row_content(entry).padding(padding))
        .padding(0)
        .width(Length::Fill)
        .style(theme::button::ledger_row)
        .on_press_maybe(on_press)
        .into()
}

/// Talia: one row in its own card, the address book's card (decided
/// 2026-11-30): for Drafts, whose rows are things still to sign, not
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

/// Inside a row's card: the address book card's own room.
const CARD_ROW_PADDING: [u16; 2] = [14 /* Top/Bottom */, 20 /* Left/Right */];

/// The mark, the headline with its lines, and the amount, side by side.
fn row_content<'a, M: 'a>(entry: Entry) -> iced::widget::Row<'a, M, theme::Theme> {
    let amount_text = entry.amount_text();
    let Entry {
        direction,
        title,
        note,
        status,
        fiat,
        ..
    } = entry;

    let note = note.map(|note| new::caption(note).style(theme::text::secondary));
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
    let left = column![new::h3_semi(title).style(theme::text::hero), note, status]
        .spacing(2)
        .width(Length::Fill);

    let amount = amount_text.map(|text| {
        new::h3_semi(text).style(if direction == Direction::In {
            theme::amount::receive
        } else {
            theme::text::hero
        })
    });
    let fiat = fiat.map(|fiat| new::caption(fiat).style(theme::text::secondary));
    let right = column![amount, fiat].spacing(2).align_x(Horizontal::Right);

    iced::widget::row![mark(direction), left, right]
        .spacing(HSpacing::L)
        .align_y(Alignment::Center)
        .width(Length::Fill)
}

/// The day a group of rows belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
        .padding([0, ROW_PADDING[1]])
        .into()
}

/// The groups of [`group_by_day`] drawn as a list: a date line, then its rows.
pub fn grouped<'a, T, M: 'a>(
    groups: Vec<(Day, Vec<T>)>,
    row: impl Fn(T) -> Element<'a, M>,
) -> Element<'a, M> {
    grouped_in(list_look(), groups, row)
}

fn grouped_in<'a, T, M: 'a>(
    look: ListLook,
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
    // Talia: bands run on through the days, so they alternate down the
    // whole list (decided 2026-12-01).
    let mut nth = 0usize;
    let list = groups.into_iter().fold(
        Column::new().spacing(match look {
            ListLook::Flat | ListLook::Bands => VSpacing::L,
            ListLook::DayCards | ListLook::RowCards => VSpacing::XL,
        }),
        |list, (day, items)| {
            let gap = match look {
                ListLook::Flat => VSpacing::XS.pixels(),
                ListLook::RowCards => VSpacing::S.pixels(),
                ListLook::DayCards | ListLook::Bands => 0,
            };
            let mut rows = Column::new().spacing(gap);
            for (i, item) in items.into_iter().enumerate() {
                let item = row(item);
                rows = match look {
                    ListLook::DayCards if i > 0 => rows.push(hairline()).push(item),
                    ListLook::Bands => {
                        nth += 1;
                        let band = Container::new(item).width(Length::Fill);
                        rows.push(if nth % 2 == 1 {
                            band.style(theme::card::band)
                        } else {
                            band
                        })
                    }
                    _ => rows.push(item),
                };
            }
            let rows: Element<'a, M> = if look == ListLook::DayCards {
                Container::new(rows)
                    .padding(DAY_CARD_PADDING)
                    .width(Length::Fill)
                    .style(theme::card::simple)
                    .into()
            } else {
                rows.into()
            };
            let header = match look {
                ListLook::Flat => day_header(day),
                _ => Container::new(new::caption(day_label(day)).style(theme::text::muted))
                    .padding([
                        0,
                        if look == ListLook::RowCards {
                            CARD_ROW_PADDING[1]
                        } else {
                            ROW_INSET
                        },
                    ])
                    .into(),
            };
            list.push(column![header, rows].spacing(VSpacing::S))
        },
    );
    if look == ListLook::Bands {
        // The column keeps to the left, under the page's heading.
        Container::new(Container::new(list).max_width(BANDS_MAX_WIDTH))
            .width(Length::Fill)
            .into()
    } else {
        list.into()
    }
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

        // A draft keeps its own headline and state.
        let draft = Entry::new(Direction::Out)
            .title("Draft")
            .note(Some("Rent".to_string()))
            .status(Status::new("1 of 2 signatures", Tone::Caution));
        assert_eq!(draft.title, "Draft");
        assert_eq!(draft.lines(), ["Rent", "1 of 2 signatures"]);
        assert_eq!(draft.amount_text(), None);

        assert_eq!(title(Direction::Refresh), "To this vault");
    }

    #[test]
    fn the_list_option_is_a_letter_and_anything_else_keeps_the_old_look() {
        assert_eq!(ListLook::parse(None), ListLook::Flat);
        assert_eq!(ListLook::parse(Some("")), ListLook::Flat);
        assert_eq!(ListLook::parse(Some("D")), ListLook::Flat);
        assert_eq!(ListLook::parse(Some("A")), ListLook::DayCards);
        assert_eq!(ListLook::parse(Some("b")), ListLook::RowCards);
        assert_eq!(ListLook::parse(Some(" C ")), ListLook::Bands);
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
