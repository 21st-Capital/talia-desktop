#![allow(deprecated)]

pub mod template;

use iced::{
    alignment,
    widget::{column, row, slider, Space},
    Alignment, Length,
};

use liana_ui::component::{
    button::btn_chevron,
    text::{p1_bold, p2_regular, scale},
};
use std::borrow::Cow;
use std::str::FromStr;
use std::sync::atomic::{AtomicU8, Ordering};

use liana_ui::{
    component::{
        button, card,
        checkbox::labelled_radio,
        form, key_slot, modal,
        text::{new, p1_regular, text, Text},
        tooltip,
    },
    icon,
    spacing::{HSpacing, VSpacing},
    theme,
    widget::*,
};

use crate::installer::{
    descriptor::{PathKind, PathSequence, PathWarning},
    message::{self, Message},
    view::defined_sequence,
};
use crate::t;

use super::defined_threshold;

fn descriptor_type_label(use_taproot: bool) -> String {
    if use_taproot {
        t!("installer-descriptor-type-taproot")
    } else {
        t!("installer-descriptor-type-segwit")
    }
}

/// The descriptor type as a status line: the current choice with a tooltip, and
/// a chevron unfolding the two options.
pub fn descriptor_type<'a>(use_taproot: bool, editing: bool) -> Element<'a, Message> {
    let chevron = btn_chevron(editing, Message::ShowDescriptorTypeOptions(!editing));
    let status = row![
        new::caption(t!("installer-descriptor-type")).style(theme::text::secondary),
        tooltip::tooltip_with_style(
            t!("installer-descriptor-type-tooltip"),
            theme::text::secondary,
        ),
        new::b5_bold(descriptor_type_label(use_taproot)),
        Space::with_width(HSpacing::XS),
        chevron
    ]
    .spacing(HSpacing::M)
    .align_y(Alignment::Center);

    let taproot = labelled_radio(
        descriptor_type_label(true),
        use_taproot,
        Message::CreateTaprootDescriptor(true),
    );
    let segwit = labelled_radio(
        descriptor_type_label(false),
        !use_taproot,
        Message::CreateTaprootDescriptor(false),
    );
    let options = editing.then(|| column![taproot, segwit].spacing(HSpacing::M));

    column![status]
        .push_maybe(options)
        .spacing(VSpacing::SM)
        .into()
}

#[allow(clippy::too_many_arguments)]
pub fn path(
    color: theme::text::Tone,
    title: Option<String>,
    sequence: PathSequence,
    warning: Option<PathWarning>,
    threshold: usize,
    min_threshold: usize,
    keys: Vec<Element<message::DefinePath>>,
    fixed: bool,
) -> Element<message::DefinePath> {
    let keys_len = keys.len();
    Container::new(
        Column::new()
            .spacing(10)
            .push_maybe(title.map(|t| Row::new().push(Space::with_width(10)).push(p1_bold(t))))
            .push(defined_sequence(sequence, warning))
            .push(
                Column::new()
                    .spacing(5)
                    .align_x(Alignment::Center)
                    .push(Column::with_children(keys).spacing(key_slot::CARD_SPACING)),
            )
            .push_maybe(if fixed {
                if keys_len == 1 {
                    None
                } else {
                    Some(Row::new().push(defined_threshold(
                        color,
                        fixed,
                        (threshold, keys_len),
                        min_threshold,
                    )))
                }
            } else {
                Some(
                    Row::new()
                        .spacing(10)
                        .align_y(Alignment::Center)
                        .push(defined_threshold(
                            color,
                            fixed,
                            (threshold, keys_len),
                            min_threshold,
                        ))
                        .push(
                            button::secondary(
                                Some(icon::plus_icon()),
                                if sequence.path_kind() == PathKind::SafetyNet {
                                    t!("installer-add-safety-net-key")
                                } else {
                                    // Each empty slot reads "Add key"
                                    // (decided 2026-12-01).
                                    t!("installer-add-another-key")
                                },
                            )
                            .on_press(message::DefinePath::AddKey),
                        ),
                )
            }),
    )
    .padding(10)
    .style(theme::card::border)
    .into()
}

/// An info icon next to a key name, revealing the note on hover.
fn key_note<'a>(text: String) -> Element<'a, message::DefineKey> {
    tooltip::tooltip_with_style(text, theme::text::secondary).into()
}

#[allow(dead_code)] // Liana's; the Talia slots draw their filled row themselves
pub fn uneditable_defined_key<'a>(
    alias: &'a str,
    color: theme::text::Tone,
    title: impl Into<Cow<'a, str>> + std::fmt::Display,
    warning: Option<String>,
    note: Option<String>,
) -> Element<'a, message::DefineKey> {
    let valid = warning.is_none();
    card::simple(
        Row::new()
            .spacing(10)
            .width(Length::Fill)
            .align_y(Alignment::Center)
            .push(icon::round_key_icon().size(scale::ICON_LARGE).style(color))
            .push(
                Column::new()
                    .width(Length::Fill)
                    .spacing(5)
                    .push(
                        Row::new()
                            .spacing(10)
                            .push(p1_regular(title).style(theme::text::secondary))
                            .push(p1_bold(alias))
                            .push_maybe(note.map(key_note)),
                    )
                    .push_maybe(warning.map(|w| p2_regular(w).style(theme::text::error))),
            )
            .push_maybe(if valid {
                Some(icon::check_icon().style(theme::text::success))
            } else {
                None
            }),
    )
    .into()
}

/// returns y,m,d,h,m
fn duration_from_sequence(sequence: u16) -> (u32, u32, u32, u32, u32) {
    let mut n_minutes = sequence as u32 * 10;
    let n_years = n_minutes / 525960;
    n_minutes -= n_years * 525960;
    let n_months = n_minutes / 43830;
    n_minutes -= n_months * 43830;
    let n_days = n_minutes / 1440;
    n_minutes -= n_days * 1440;
    let n_hours = n_minutes / 60;
    n_minutes -= n_hours * 60;

    (n_years, n_months, n_days, n_hours, n_minutes)
}

/// Formats a Bitcoin sequence duration into readable units with smart truncation.
///
/// Converts block count to (value, unit) tuples and truncates precision based on duration:
/// - ≥ 1440 blocks (~10d): show up to days (e.g., "1m 10d")
/// - 144-1439 blocks (~1-10d): show up to hours (e.g., "2d 5h")
/// - < 144 blocks: show all units (e.g., "3h 45mn")
///
/// `short_format`: true = "y/m/d/h/mn", false = "year/month/day/hour/minute"
pub fn format_sequence_duration(sequence: u16, short_format: bool) -> Vec<(u32, String)> {
    let (n_years, n_months, n_days, n_hours, n_minutes) = duration_from_sequence(sequence);

    let mut formatted_duration = if short_format {
        vec![
            (n_years, t!("duration-years-compact", count = n_years)),
            (n_months, t!("duration-months-compact", count = n_months)),
            (n_days, t!("duration-days-compact", count = n_days)),
            (n_hours, t!("duration-hours-compact", count = n_hours)),
            (n_minutes, t!("duration-minutes-compact", count = n_minutes)),
        ]
    } else {
        vec![
            (n_years, t!("duration-years", count = n_years)),
            (n_months, t!("duration-months", count = n_months)),
            (n_days, t!("duration-days", count = n_days)),
            (n_hours, t!("duration-hours", count = n_hours)),
            (n_minutes, t!("duration-minutes", count = n_minutes)),
        ]
    };

    if sequence >= 1440 {
        formatted_duration.truncate(3);
    } else if sequence >= 144 {
        formatted_duration.truncate(4);
    }

    formatted_duration
}

pub fn edit_sequence_modal<'a>(sequence: &form::Value<String>) -> Element<'a, Message> {
    let mut col = Column::new()
        .width(Length::Fill)
        .spacing(20)
        .align_x(Alignment::Center)
        .push(text(t!("installer-keys-inactivity")))
        .push(
            Row::new()
                .push(
                    Container::new(
                        form::Form::new_trimmed("ex: 1000", sequence, |v| {
                            Message::DefineDescriptor(
                                message::DefineDescriptor::ThresholdSequenceModal(
                                    message::ThresholdSequenceModal::SequenceEdited(v),
                                ),
                            )
                        })
                        .warning(t!("installer-sequence-value-warning")),
                    )
                    .width(Length::Fixed(200.0)),
                )
                .spacing(10)
                .push(text(t!("common-blocks")).bold())
                .align_y(alignment::Vertical::Center),
        );

    if sequence.valid {
        if let Ok(sequence) = u16::from_str(&sequence.value) {
            col = col
                .push(format_sequence_duration(sequence, false).iter().fold(
                    Row::new().spacing(5).push(text("~ ").bold()),
                    |row, (n, unit)| {
                        row.push_maybe(if *n > 0 {
                            Some(text(unit).bold())
                        } else {
                            None
                        })
                    },
                ))
                .push(
                    Container::new(
                        slider(1..=u16::MAX, sequence, |v| {
                            Message::DefineDescriptor(
                                message::DefineDescriptor::ThresholdSequenceModal(
                                    message::ThresholdSequenceModal::SequenceEdited(
                                        // Since slider starts at 1, intermediate values are off by 1 from intended values.
                                        // Subtract 1 to align with expected sequence values, except for edge cases (1 and u16::MAX)
                                        (if v > 1 && v != u16::MAX { v - 1 } else { v })
                                            .to_string(),
                                    ),
                                ),
                            )
                        })
                        .step(4383_u16), // 4383 blocks per month
                    )
                    .width(Length::Fixed(500.0)),
                );
        }
    }

    card::modal(col.push(if sequence.valid {
        button::primary(None, t!("btn-apply"))
            .on_press(Message::DefineDescriptor(
                message::DefineDescriptor::ThresholdSequenceModal(
                    message::ThresholdSequenceModal::Confirm,
                ),
            ))
            .width(Length::Fixed(200.0))
    } else {
        button::primary(None, t!("btn-apply")).width(Length::Fixed(200.0))
    }))
    .width(Length::Fixed(800.0))
    .into()
}

/// The three designs of "how many keys must sign" on a path of Build your
/// own, kept side by side until one is picked (decided 2026-12-01).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThresholdDesign {
    /// A: a window with the phone's stepper, "2 of 3" between − and +.
    Stepper,
    /// B: a window with one row per answer; a click picks and closes.
    Choices,
    /// C: no window, the numbers sit on the path's card.
    Inline,
}

impl ThresholdDesign {
    /// The design the app draws. The pick merges by changing this line.
    pub const DEFAULT: Self = Self::Stepper;

    /// The design in use: `TALIA_THRESHOLD_DESIGN=a|b|c` when set, to try the
    /// three in the running app, else the default.
    pub fn current() -> Self {
        match CURRENT_DESIGN.load(Ordering::Relaxed) {
            1 => Self::Stepper,
            2 => Self::Choices,
            3 => Self::Inline,
            _ => {
                let design = match std::env::var("TALIA_THRESHOLD_DESIGN").as_deref() {
                    Ok("a") | Ok("A") => Self::Stepper,
                    Ok("b") | Ok("B") => Self::Choices,
                    Ok("c") | Ok("C") => Self::Inline,
                    _ => Self::DEFAULT,
                };
                design.set();
                design
            }
        }
    }

    /// Draws this design from now on.
    pub fn set(self) {
        let n = match self {
            Self::Stepper => 1,
            Self::Choices => 2,
            Self::Inline => 3,
        };
        CURRENT_DESIGN.store(n, Ordering::Relaxed);
    }
}

static CURRENT_DESIGN: AtomicU8 = AtomicU8::new(0);

fn threshold_modal_message(msg: message::ThresholdSequenceModal) -> Message {
    Message::DefineDescriptor(message::DefineDescriptor::ThresholdSequenceModal(msg))
}

/// What a number of signatures means, in one plain sentence.
pub fn threshold_meaning(threshold: usize, total: usize) -> String {
    if threshold >= total && total > 1 {
        t!("installer-threshold-means-all", total = total)
    } else {
        t!(
            "installer-threshold-means-any",
            threshold = threshold,
            total = total
        )
    }
}

/// The info dot saying why a path holding our co-signer cannot ask for 1.
fn cosigner_min_info<'a, M: 'a>(min: usize) -> Option<Element<'a, M>> {
    (min > 1).then(|| {
        tooltip::tooltip_with_style(
            t!("installer-threshold-cosigner-min"),
            theme::text::secondary,
        )
        .into()
    })
}

/// The path's keys as a row of marks, the ones that must sign lit.
fn threshold_keys<'a, M: 'a>(threshold: usize, total: usize, size: u32) -> Element<'a, M> {
    (0..total)
        .fold(Row::new().spacing(4), |row, i| {
            row.push(icon::round_key_icon().size(size).style(if i < threshold {
                theme::text::accent
            } else {
                theme::text::muted
            }))
        })
        .into()
}

/// The window behind a path's "2 out of 3 keys" pill: how many of the path's
/// keys must sign. `threshold` is (signatures, keys); `min` is the fewest the
/// path may ask for.
pub fn edit_threshold_modal<'a>(threshold: (usize, usize), min: usize) -> Element<'a, Message> {
    match ThresholdDesign::current() {
        ThresholdDesign::Choices => edit_threshold_choices(threshold, min),
        ThresholdDesign::Stepper | ThresholdDesign::Inline => {
            edit_threshold_stepper(threshold, min)
        }
    }
}

/// Design A: the phone's "SIGNATURES NEEDED" stepper. The number between a
/// round − and +, the path's keys under it with the signing ones lit, and
/// one sentence saying what the number means.
pub fn edit_threshold_stepper<'a>(
    (threshold, total): (usize, usize),
    min: usize,
) -> Element<'a, Message> {
    let step = |to: usize, allowed: bool| {
        allowed
            .then(|| threshold_modal_message(message::ThresholdSequenceModal::ThresholdEdited(to)))
    };
    let fewer = button::icon_btn(
        icon::minus_icon(),
        step(threshold.saturating_sub(1), threshold > min),
    );
    let more = button::icon_btn(icon::plus_icon(), step(threshold + 1, threshold < total));
    let value = new::d2(t!(
        "installer-threshold-of",
        threshold = threshold,
        total = total
    ))
    .style(theme::text::hero);
    let stepper = row![fewer, value, more]
        .spacing(HSpacing::XL)
        .align_y(Alignment::Center);
    let meaning = row![new::caption(threshold_meaning(threshold, total))
        .style(theme::text::secondary)
        .align_x(alignment::Horizontal::Center)]
    .push_maybe(cosigner_min_info(min))
    .spacing(HSpacing::S)
    .align_y(Alignment::Center);
    let content = column![
        stepper,
        threshold_keys(threshold, total, 22),
        meaning,
        button::btn_forward(
            t!("btn-apply"),
            Some(threshold_modal_message(
                message::ThresholdSequenceModal::Confirm
            )),
        ),
    ]
    .spacing(VSpacing::L)
    .align_x(Alignment::Center)
    .width(Length::Fill);
    modal::modal_view(
        Some(t!("installer-threshold-title")),
        None,
        Some(Message::Close),
        modal::ModalWidth::S,
        content,
    )
}

/// The most answers design B lists before its rows scroll.
const CHOICES_SHOWN: usize = 6;

/// Design B: the question with every answer as a row, each with the radio
/// mark and its keys lit. The path's own answer is chosen; a click picks
/// another and closes the window, so there is no Apply.
pub fn edit_threshold_choices<'a>(
    (threshold, total): (usize, usize),
    min: usize,
) -> Element<'a, Message> {
    let rows = (1..=total).fold(
        Column::new().spacing(key_slot::CARD_SPACING),
        |col, answer| {
            let title = if answer == total {
                t!("installer-threshold-choice-all", total = total)
            } else {
                t!(
                    "installer-threshold-choice-any",
                    threshold = answer,
                    total = total
                )
            };
            let allowed = answer >= min;
            let on = answer == threshold;
            let content = row![new::caption_semi(title).style(if allowed {
                theme::text::hero
            } else {
                theme::text::muted
            })]
            .push_maybe((!allowed).then(|| cosigner_min_info(min)).flatten())
            .push(Space::with_width(Length::Fill))
            .push_maybe(
                (allowed && total <= CHOICES_SHOWN).then(|| threshold_keys(answer, total, 16)),
            )
            .push_maybe(allowed.then(|| key_slot::radio_mark(on)))
            .spacing(HSpacing::ML)
            .align_y(Alignment::Center)
            .width(Length::Fill);
            col.push(
                Button::new(content)
                    .padding([13, 16])
                    .width(Length::Fill)
                    .style(if !allowed {
                        theme::button::key_slot_inactive
                    } else if on {
                        theme::button::key_slot_chosen
                    } else {
                        theme::button::key_slot_filled
                    })
                    .on_press_maybe(allowed.then(|| {
                        threshold_modal_message(message::ThresholdSequenceModal::ThresholdChosen(
                            answer,
                        ))
                    })),
            )
        },
    );
    let rows: Element<'a, Message> = if total > CHOICES_SHOWN {
        Container::new(liana_ui::component::scrollable::vertical_thin(rows))
            .max_height(360)
            .into()
    } else {
        rows.into()
    };
    modal::modal_view(
        Some(t!("installer-threshold-question")),
        None,
        Some(Message::Close),
        modal::ModalWidth::M,
        rows,
    )
}

/// The most keys design C draws a number for; past it the card carries the
/// stepper instead.
const INLINE_NUMBERS: usize = 6;

/// Design C: no window. The path's card asks "Signatures needed" under its
/// own keys and answers with one round number per key, the chosen one in
/// green. A click sets it.
pub fn inline_threshold<'a>(
    (threshold, total): (usize, usize),
    min: usize,
) -> Element<'a, message::DefinePath> {
    let pick =
        |to: usize, allowed: bool| allowed.then_some(message::DefinePath::ThresholdEdited(to));
    let control: Element<'a, message::DefinePath> = if total <= INLINE_NUMBERS {
        (1..=total)
            .fold(Row::new().spacing(HSpacing::S), |row, answer| {
                let on = answer == threshold;
                row.push(
                    Button::new(
                        Container::new(new::caption_semi(answer.to_string()))
                            .center_x(Length::Fixed(INLINE_NUMBER))
                            .center_y(Length::Fixed(INLINE_NUMBER)),
                    )
                    .padding(0)
                    .style(if on {
                        theme::button::step_number_on
                    } else if answer < min {
                        theme::button::step_number_off
                    } else {
                        theme::button::step_number
                    })
                    .on_press_maybe(pick(answer, answer >= min && !on)),
                )
            })
            .into()
    } else {
        row![
            button::icon_btn(
                icon::minus_icon(),
                pick(threshold.saturating_sub(1), threshold > min)
            ),
            new::caption_semi(threshold.to_string()).style(theme::text::hero),
            button::icon_btn(icon::plus_icon(), pick(threshold + 1, threshold < total)),
        ]
        .spacing(HSpacing::M)
        .align_y(Alignment::Center)
        .into()
    };
    Container::new(
        row![
            new::label(t!("installer-threshold-title")).style(theme::text::muted),
            control,
            new::caption(t!("installer-threshold-of-keys", total = total))
                .style(theme::text::secondary),
        ]
        .push_maybe(cosigner_min_info(min))
        .spacing(HSpacing::ML)
        .align_y(Alignment::Center),
    )
    .padding([6, 12])
    .style(theme::card::simple)
    .into()
}

/// The side of a number of design C.
const INLINE_NUMBER: f32 = 30.0;
