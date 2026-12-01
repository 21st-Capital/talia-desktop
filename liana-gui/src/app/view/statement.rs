//! Talia: the account statement's page (decided 2026-12-01), Talia for
//! iPhone's statement screen in the app's own pieces: its questions in the
//! phone's order, each under its small capitals in a card, then what the
//! period holds and Generate. The state is in app/talia_statement.

use iced::{
    widget::{column, row, tooltip, Space},
    Alignment, Length,
};
use liana_ui::{
    component::{
        button, dialog, notice,
        panels::{
            address_book::page_head,
            spend::{eyebrow, EYEBROW_GAP},
        },
        segmented,
        text::new,
        tooltip::help_text,
    },
    icon,
    spacing::VSpacing,
    theme,
    widget::{modal::Modal, Button, Column, Container, Element, Row, SpaceExt},
};

use crate::{
    app::{
        talia_statement::{
            page::{
                days_in_month, monday_offset, Action, DateEnd, FeeStyle, FileFormat, Outcome,
                Picker, StatementPage,
            },
            period::{PeriodPreset, PRESETS},
            text::{parse_iso, Lang},
        },
        view::Message,
    },
    t,
};

fn act(action: Action) -> Message {
    Message::TaliaStatement(action)
}

/// The page's questions stay this wide at most: a card of chips and two
/// dates does not grow with the window.
const PAGE_WIDTH: f32 = 720.0;
const CARD_PADDING: [u16; 2] = [16 /* Top/Bottom */, 20 /* Left/Right */];
/// A date field's box: a text field's height.
const FIELD_HEIGHT: f32 = 40.0;
const GRID_GAP: f32 = 8.0;

pub fn preset_label(preset: PeriodPreset) -> String {
    match preset {
        PeriodPreset::Today => t!("statement-preset-today"),
        PeriodPreset::Yesterday => t!("statement-preset-yesterday"),
        PeriodPreset::LastMonth => t!("statement-preset-last-month"),
        PeriodPreset::LastQuarter => t!("statement-preset-last-quarter"),
        PeriodPreset::LastYear => t!("statement-preset-last-year"),
        PeriodPreset::All => t!("statement-preset-all"),
    }
}

fn month_long(month: u32) -> String {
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

/// Monday first: 0 is Monday.
fn weekday_short(from_monday: u32) -> String {
    match from_monday {
        0 => t!("account-weekday-short-1"),
        1 => t!("account-weekday-short-2"),
        2 => t!("account-weekday-short-3"),
        3 => t!("account-weekday-short-4"),
        4 => t!("account-weekday-short-5"),
        5 => t!("account-weekday-short-6"),
        _ => t!("account-weekday-short-0"),
    }
}

/// An ISO day as the app's language writes it: DD/MM/YYYY, DD.MM.YYYY in
/// German. Empty for anything that is not a day.
pub fn format_date(iso: &str) -> String {
    match parse_iso(iso) {
        Some(_) => t!(
            "statement-date",
            day = iso[8..10].to_string(),
            month = iso[5..7].to_string(),
            year = iso[0..4].to_string()
        ),
        None => String::new(),
    }
}

/// The (i) beside a heading: the reason behind it, on hover.
fn info_dot<'a>(body: Element<'a, Message>) -> Element<'a, Message> {
    tooltip::Tooltip::new(
        icon::tooltip_icon().style(theme::text::secondary),
        Container::new(body).padding(10).max_width(320),
        tooltip::Position::Bottom,
    )
    .style(theme::card::simple)
    .into()
}

fn info_text<'a>(text: String) -> Element<'a, Message> {
    help_text(text).padding(0).into()
}

/// One question: its small capitals, an (i) when it has a reason to give,
/// and its card.
fn group<'a>(
    title: String,
    info: Option<String>,
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    let head = row![eyebrow(title), info.map(|i| info_dot(info_text(i)))]
        .spacing(6)
        .align_y(Alignment::Center);
    let card = Container::new(content)
        .padding(CARD_PADDING)
        .width(Length::Fill)
        .style(theme::card::simple);
    column![head, card].spacing(EYEBROW_GAP).into()
}

fn hint<'a>(text: String) -> Element<'a, Message> {
    new::caption(text).style(theme::text::secondary).into()
}

/// A date that is picked, never typed: the phone's date field. A text
/// field's box, pressed to open the picker.
fn date_field<'a>(label: String, value: &str, on_press: Message) -> Element<'a, Message> {
    let shown: Element<'a, Message> = if value.is_empty() {
        new::caption(t!("statement-date-placeholder"))
            .style(theme::text::field_placeholder)
            .into()
    } else {
        new::caption(format_date(value))
            .style(theme::text::primary)
            .into()
    };
    let field = Button::new(Container::new(shown).center_y(Length::Fill))
        .padding([0, 10])
        .height(FIELD_HEIGHT)
        .width(Length::Fill)
        .style(theme::button::field)
        .on_press(on_press);
    column![hint(label), field].spacing(6).into()
}

/// What the window covers, in a line under the dates.
fn window_line(start: &str, end: &str) -> String {
    match (start.is_empty(), end.is_empty()) {
        (true, true) => t!("statement-window-all"),
        (true, false) => t!("statement-window-until", end = format_date(end)),
        (false, true) => t!("statement-window-from", start = format_date(start)),
        (false, false) => t!(
            "statement-window",
            start = format_date(start),
            end = format_date(end)
        ),
    }
}

/// The page: the period, the file, the refresh fees for a vault with a
/// clock, the language, then what the period holds and Generate.
pub fn statement_page(page: &StatementPage) -> Element<'_, Message> {
    let head = page_head(t!("statement-title"), act(Action::Back), None);

    let chips = PRESETS
        .iter()
        .fold(Row::new().spacing(GRID_GAP), |r, preset| {
            r.push(segmented::chip(
                preset_label(*preset),
                page.preset == Some(*preset),
                act(Action::Preset(*preset)),
            ))
        })
        .wrap()
        .vertical_spacing(GRID_GAP);
    let dates = row![
        date_field(
            t!("statement-start-date"),
            &page.start,
            act(Action::OpenDate(DateEnd::Start))
        ),
        date_field(
            t!("statement-end-date"),
            &page.end,
            act(Action::OpenDate(DateEnd::End))
        ),
    ]
    .spacing(VSpacing::M);
    let invalid = page
        .invalid_range()
        .then(|| new::caption(t!("statement-range-invalid")).style(theme::text::error));
    let period = group(
        t!("statement-period"),
        Some(t!("statement-period-info")),
        column![
            chips,
            dates,
            hint(window_line(&page.start, &page.end)),
            invalid
        ]
        .spacing(VSpacing::M),
    );

    let file = group(
        t!("statement-file-type"),
        None,
        segmented::segmented(
            &[
                // A file type, the same word in every language.
                (FileFormat::Pdf, "PDF".to_string()),
                (FileFormat::Csv, t!("statement-csv")),
            ],
            &page.format,
            |f| act(Action::Format(*f)),
        ),
    );

    let fees = page.timelocked.then(|| {
        group(
            t!("statement-refresh-fees"),
            Some(t!("statement-refresh-fees-info")),
            segmented::segmented(
                &[
                    (FeeStyle::Daily, t!("statement-one-line-per-day")),
                    (FeeStyle::Each, t!("statement-every-refresh")),
                ],
                &page.fee_style,
                |s| act(Action::FeeStyle(*s)),
            ),
        )
    });

    let language = group(
        t!("statement-language"),
        None,
        column![
            segmented::segmented(
                &[
                    // Each language in its own words.
                    (Lang::En, "English".to_string()),
                    (Lang::De, "Deutsch".to_string()),
                ],
                &page.lang,
                |l| act(Action::Lang(*l)),
            ),
            hint(t!("statement-language-hint")),
        ]
        .spacing(VSpacing::S),
    );

    let count = match page.count {
        None => t!("statement-reading"),
        Some(0) => t!("statement-count-none"),
        Some(n) => t!("statement-count", count = n),
    };
    let gap = page.history_gap().then(|| {
        notice::banner(
            notice::warning(),
            t!("statement-missing-line"),
            Some(info_dot(
                column![
                    new::b5_bold(t!("statement-missing")).style(theme::text::hero),
                    info_text(t!("statement-missing-info")),
                ]
                .spacing(6)
                .into(),
            )),
            None,
        )
    });
    let generate = button::btn_forward(
        if page.busy {
            t!("statement-preparing")
        } else {
            t!("statement-generate")
        },
        page.can_generate().then(|| act(Action::Generate)),
    );

    let content = column![
        head,
        period,
        file,
        fees,
        language,
        hint(count),
        gap,
        Space::with_height(VSpacing::S.pixels() as f32),
        generate,
    ]
    .spacing(VSpacing::L)
    .max_width(PAGE_WIDTH);
    Container::new(content).center_x(Length::Fill).into()
}

/// Lay `cells` out `columns` to a row, the last row filled with room.
fn grid<'a>(cells: Vec<Element<'a, Message>>, columns: usize) -> Element<'a, Message> {
    let mut rows = Column::new().spacing(GRID_GAP);
    let mut cells = cells.into_iter().peekable();
    while cells.peek().is_some() {
        let mut line = Row::new().spacing(GRID_GAP);
        for _ in 0..columns {
            line = match cells.next() {
                Some(cell) => line.push(Container::new(cell).width(Length::FillPortion(1))),
                None => line.push(Space::with_width(Length::FillPortion(1))),
            };
        }
        rows = rows.push(line);
    }
    rows.into()
}

/// One choice of the picker; the field's own date is filled, a day after
/// today cannot be pressed. Talia: the chosen one in the accent green, as a
/// chosen chip: the secondary button's rim did not show it on the dark
/// ground, nor its white on paper. A day that cannot be pressed is its
/// number alone, dimmed: the muted button's grey block stood out more than
/// the days that can (decided 2026-12-01).
fn cell<'a>(label: String, chosen: bool, on_press: Option<Message>) -> Element<'a, Message> {
    let mut b = Button::new(Container::new(new::caption(label)).center_x(Length::Fill))
        .padding([10, 4])
        .width(Length::Fill)
        .style(if chosen {
            segmented::chosen
        } else if on_press.is_none() {
            theme::button::transparent
        } else {
            theme::button::tertiary
        });
    if let Some(msg) = on_press {
        b = b.on_press(msg);
    }
    b.into()
}

/// The date picker: the phone's year, then month, then day, with Back and
/// Cancel. The day is a month's calendar, Monday first.
pub fn picker_dialog<'a>(page: &StatementPage, picker: &Picker) -> Element<'a, Message> {
    let chosen = parse_iso(page.date(picker.end));
    let (title, body): (String, Element<'a, Message>) = match (picker.year, picker.month) {
        (None, _) => (
            t!("statement-picker-year"),
            grid(
                page.years()
                    .into_iter()
                    .map(|y| {
                        cell(
                            y.to_string(),
                            chosen.is_some_and(|(cy, _, _)| cy == y),
                            Some(act(Action::PickYear(y))),
                        )
                    })
                    .collect(),
                4,
            ),
        ),
        (Some(year), None) => (
            t!("statement-picker-month", year = year.to_string()),
            grid(
                (1..=12)
                    .map(|m| {
                        cell(
                            month_long(m),
                            chosen.is_some_and(|(cy, cm, _)| (cy, cm) == (year, m)),
                            (!page.is_future(year, m, 1)).then(|| act(Action::PickMonth(m))),
                        )
                    })
                    .collect(),
                3,
            ),
        ),
        (Some(year), Some(month)) => {
            let header: Vec<Element<'a, Message>> = (0..7)
                .map(|d| {
                    Container::new(
                        new::small_caption(weekday_short(d)).style(theme::text::secondary),
                    )
                    .center_x(Length::Fill)
                    .into()
                })
                .collect();
            let blanks = (0..monday_offset(year, month)).map(|_| Space::fill_width().into());
            let days = (1..=days_in_month(year, month)).map(|d| {
                cell(
                    d.to_string(),
                    chosen == Some((year, month, d)),
                    (!page.is_future(year, month, d)).then(|| act(Action::PickDay(d))),
                )
            });
            (
                t!(
                    "statement-picker-day",
                    month = month_long(month),
                    year = year.to_string()
                ),
                grid(header.into_iter().chain(blanks).chain(days).collect(), 7),
            )
        }
    };
    let mut actions = Vec::new();
    if picker.year.is_some() {
        actions.push(dialog::neutral(
            t!("btn-back"),
            Some(act(Action::PickerBack)),
        ));
    }
    actions.push(dialog::neutral(
        t!("btn-cancel"),
        Some(act(Action::PickerCancel)),
    ));
    dialog::dialog_with_body(title, Some(body), actions)
}

/// A title and OK once the save is over.
pub fn outcome_dialog<'a>(outcome: Outcome) -> Element<'a, Message> {
    dialog::dialog(
        match outcome {
            Outcome::Saved => t!("statement-saved"),
            Outcome::NotSaved => t!("statement-not-saved"),
        },
        None::<String>,
        vec![dialog::primary(
            t!("btn-ok"),
            Some(act(Action::DismissOutcome)),
        )],
    )
}

/// The page in its frame, with the picker or the save's outcome over it.
pub fn over<'a>(page: &'a StatementPage, framed: Element<'a, Message>) -> Element<'a, Message> {
    if let Some(picker) = &page.picker {
        Modal::new(framed, picker_dialog(page, picker))
            .on_blur(Some(act(Action::PickerCancel)))
            .into()
    } else if let Some(outcome) = page.outcome {
        Modal::new(framed, outcome_dialog(outcome))
            .on_blur(Some(act(Action::DismissOutcome)))
            .into()
    } else {
        framed
    }
}
