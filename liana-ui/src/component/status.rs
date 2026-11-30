//! Talia: a status is a line of coloured text, as on the iPhone, not a pill
//! (decided 2026-11-30). "Waiting for confirmation" in grey, "Signed" in
//! green, "1 of 2 signatures" in gold.
//!
//! Use [`status_text`] wherever a list or a page states where something
//! stands. Pills stay for tags that name a kind of thing (a key's role).
use std::fmt::Display;

use iced::widget::text::Style;

use crate::{
    component::text::new,
    theme::{self, Theme},
    widget::Text,
};

/// What a status says about the thing it sits on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// Nothing to do: a date, "Waiting for confirmation".
    Quiet,
    /// Done or arrived: "Signed", "Confirmed".
    Positive,
    /// Waiting on the user: "1 of 2 signatures".
    Caution,
    /// Failed or lost.
    Negative,
}

impl Tone {
    pub fn style(self) -> fn(&Theme) -> Style {
        match self {
            Tone::Quiet => theme::text::secondary,
            Tone::Positive => theme::text::success,
            Tone::Caution => theme::text::warning,
            Tone::Negative => theme::text::error,
        }
    }
}

/// A status with its tone, before it is drawn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub text: String,
    pub tone: Tone,
}

impl Status {
    pub fn new(text: impl Display, tone: Tone) -> Self {
        Self {
            text: text.to_string(),
            tone,
        }
    }

    pub fn quiet(text: impl Display) -> Self {
        Self::new(text, Tone::Quiet)
    }
}

/// The status as one line of text in its tone's colour.
pub fn status_text<'a>(label: impl Display, tone: Tone) -> Text<'a> {
    new::caption(label).style(tone.style())
}
