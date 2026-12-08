//! Talia: the iPhone app's "Sign with the next key" list (decided
//! 2026-11-30).
//!
//! One row per key a transaction needs: an icon tile, the key's name, a grey
//! line with its device and its fingerprint (mono), and at the right where it
//! stands: "Signed" in green, "Waiting" in grey, or a chevron when the row is
//! the next step. A key of 21st Capital goes last in the list; the caller
//! orders the rows. The heading and its line say how far the signing is, in
//! the phone's words ([`heading`]).
//!
//! The same row draws a timelocked layer (a clock or a lock as its tile).
//!
//! ```ignore
//! let (title, line) = keys::heading(keys::Progress { signed: 1, needed: 2, ours_next: false });
//! keys::list(title, Some(line), vec![
//!     keys::row(keys::Key::new(Tile::Device, "Your Ledger").text("Ledger").mono("4BA43603").state(keys::State::Signed)),
//!     keys::row(keys::Key::new(Tile::Device, "Your BitBox").mono("8DFC9B34").state(keys::State::Ready(msg))),
//! ])
//! ```
use std::fmt::Display;

use iced::{widget::column, Alignment, Length};
use liana_i18n::t;

use crate::{
    component::{
        badge::{self, Tile},
        button::{self, EntryWidth},
        device::{self, Model},
        status::{status_text, Status, Tone},
        text::new,
    },
    icon,
    spacing::{HSpacing, VSpacing},
    theme,
    widget::{Column, Element, Row},
};

const CHEVRON_SIZE: u32 = 18;

/// Talia: the gap between two rows of a list of keys, and between a kicker
/// and its rows: the keys, the timelocked layers and the folds under
/// "Advanced" share it (decided 2026-11-30).
pub const ROW_GAP: VSpacing = VSpacing::S;

/// Talia: a row's height with one tile in it: the tile and the row's own
/// padding. A row without a tile (a fold under "Advanced") is as tall
/// (decided 2026-11-30).
pub const ROW_HEIGHT: f32 = badge::TILE_SIZE as f32 + 2.0 * button::LIST_ENTRY_PADDING[0] as f32;

/// Where a key stands, drawn at the right of its row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State<M> {
    /// Its signature is on the transaction.
    Signed,
    /// Talia: its device holds the vault now (decided 2026-12-08), on the
    /// step of the vault's setup that registers it.
    Registered,
    /// Not signed, and nothing to press here: its device is not connected.
    Waiting,
    /// The row is the next step: pressing it signs, or asks for the signature.
    Ready(M),
    /// Something is happening with it now: "Check your signing device".
    Busy(String),
    /// Nothing to say at the right.
    Idle,
    /// Talia: a button at the right with these words (decided 2026-11-30):
    /// a key's own Sign on the draft's page. The row itself is a card.
    Action(String, M),
}

/// A piece of the grey line under the name.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Detail {
    Text(String),
    Mono(String),
}

/// One row, before it is drawn.
#[derive(Debug, Clone)]
pub struct Key<M> {
    tile: Tile,
    /// A signing device's own outline in place of the tile's icon.
    device: Option<(Option<Model>, bool)>,
    name: String,
    details: Vec<Detail>,
    note: Option<Status>,
    /// Talia: the reason behind the note, behind an info dot (decided
    /// 2026-12-01).
    info: Option<String>,
    state: State<M>,
}

impl<M> Key<M> {
    pub fn new(tile: Tile, name: impl Display) -> Self {
        Self {
            tile,
            device: None,
            name: name.to_string(),
            details: Vec::new(),
            note: None,
            info: None,
            state: State::Idle,
        }
    }

    /// The key is on a signing device: its row carries the device's own
    /// outline (`device::mark`), muted while the device is not connected
    /// (decided 2026-11-30, as on the iPhone).
    pub fn device(mut self, model: Option<Model>, muted: bool) -> Self {
        self.device = Some((model, muted));
        self
    }

    /// A piece of the grey line in the text face: the device's model.
    pub fn text(mut self, text: impl Display) -> Self {
        self.details.push(Detail::Text(text.to_string()));
        self
    }

    /// A piece of the grey line in the mono face: the fingerprint.
    pub fn mono(mut self, text: impl Display) -> Self {
        self.details.push(Detail::Mono(text.to_string()));
        self
    }

    /// A second line in its tone's colour: why the row cannot be pressed,
    /// when a layer opens.
    pub fn note(mut self, note: Status) -> Self {
        self.note = Some(note);
        self
    }

    pub fn state(mut self, state: State<M>) -> Self {
        self.state = state;
        self
    }

    /// The reason behind the note, behind an info dot beside it.
    pub fn info(mut self, info: impl Display) -> Self {
        self.info = Some(info.to_string());
        self
    }
}

/// A fingerprint as the list writes it: "4BA43603".
pub fn fingerprint(fingerprint: impl Display) -> String {
    fingerprint.to_string().to_uppercase()
}

/// A row's own button: room for its longest words ("Mit QR signieren").
const ACTION_WIDTH: f32 = 160.0;

/// The row. A [`State::Ready`] row is a button; every other row is a card.
pub fn row<'a, M: Clone + 'a>(key: Key<M>) -> Element<'a, M> {
    let signed = matches!(key.state, State::Signed | State::Registered);
    let name = new::h3_semi(key.name).style(if signed {
        theme::text::secondary
    } else {
        theme::text::hero
    });
    let last = key.details.len().saturating_sub(1);
    let details = (!key.details.is_empty()).then(|| {
        key.details.into_iter().enumerate().fold(
            Row::new().spacing(HSpacing::S).align_y(Alignment::Center),
            |row, (i, detail)| {
                let row = row.push(match detail {
                    Detail::Text(text) => new::caption(text).style(theme::text::secondary),
                    Detail::Mono(text) => new::mono(text).style(theme::text::secondary),
                });
                if i < last {
                    row.push(new::caption("·").style(theme::text::secondary))
                } else {
                    row
                }
            },
        )
    });
    let info = key.info.map(|info| {
        crate::component::tooltip::tooltip_custom(
            crate::component::tooltip::help_text(info),
            icon::tooltip_icon()
                .size(crate::component::text::scale::ICON_SMALL)
                .style(theme::text::secondary),
            iced::widget::tooltip::Position::Bottom,
        )
    });
    let note = key.note.map(|note| {
        Row::new()
            .push(status_text(note.text, note.tone))
            .push(info)
            .spacing(HSpacing::S)
            .align_y(Alignment::Center)
    });
    let body = column![name, details, note].spacing(2).width(Length::Fill);
    let (trailing, msg): (Option<Element<'a, M>>, Option<M>) = match key.state {
        State::Signed => (
            Some(
                new::caption_semi(t!("device-signed"))
                    .style(theme::text::success)
                    .into(),
            ),
            None,
        ),
        State::Registered => (
            Some(
                new::caption_semi(t!("device-registered"))
                    .style(theme::text::success)
                    .into(),
            ),
            None,
        ),
        State::Waiting => (
            Some(status_text(t!("keys-waiting"), Tone::Quiet).into()),
            None,
        ),
        State::Ready(msg) => (
            Some(
                icon::chevron_right()
                    .size(CHEVRON_SIZE)
                    .style(theme::text::secondary)
                    .into(),
            ),
            Some(msg),
        ),
        State::Busy(text) => (Some(status_text(text, Tone::Caution).into()), None),
        State::Idle => (None, None),
        State::Action(label, msg) => (
            Some(
                // Talia: the app's own button size, as the white button of
                // Home's banner: the forward step is never the small one
                // (decided 2026-11-30).
                button::primary(None, label)
                    .on_press(msg)
                    .width(ACTION_WIDTH)
                    .into(),
            ),
            None,
        ),
    };
    let mark: Element<'a, M> = match key.device {
        Some((model, muted)) => device::mark(model, muted),
        None => badge::tile(key.tile).into(),
    };
    let content = iced::widget::row![mark, body, trailing]
        .spacing(HSpacing::L)
        .align_y(Alignment::Center)
        .width(Length::Fill);
    button::list_entry(content, None, EntryWidth::Fill, msg)
}

/// How far the signing of a transaction is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    /// Signatures that count for the keys in the list.
    pub signed: usize,
    /// Signatures the transaction needs.
    pub needed: usize,
    /// Every key still to sign is 21st Capital's.
    pub ours_next: bool,
}

impl Progress {
    pub fn enough(&self) -> bool {
        self.signed >= self.needed
    }
}

/// The list's title and the line under it, in the iPhone app's words.
pub fn heading(progress: Progress) -> (String, String) {
    let Progress {
        signed, ours_next, ..
    } = progress;
    if progress.enough() {
        return (
            t!("keys-title-enough"),
            t!("keys-line-enough", count = signed),
        );
    }
    // "Your device" only while a device of the client's can sign: a rescue,
    // signed by 21st Capital alone, is never signed with one.
    let title = if signed == 0 && !ours_next {
        t!("keys-title-first")
    } else {
        t!("keys-title-next")
    };
    let line = match (signed, ours_next) {
        (0, true) => t!("keys-line-ours-next"),
        (0, false) => t!("keys-line-pick-first"),
        (_, true) => t!("keys-line-so-far-ours", count = signed),
        (_, false) => t!("keys-line-so-far-pick", count = signed),
    };
    (title, line)
}

/// A small heading over a group of rows: "TIMELOCKED LAYERS".
pub fn kicker<'a, M: 'a>(label: impl Display) -> Element<'a, M> {
    new::small_caption(label.to_string().to_uppercase())
        .style(theme::text::secondary)
        .into()
}

/// The list: its title, the line under it, then the rows.
pub fn list<'a, M: Clone + 'a>(
    title: impl Display,
    line: Option<String>,
    rows: Vec<Element<'a, M>>,
) -> Element<'a, M> {
    let line = line.map(|line| new::caption(line).style(theme::text::secondary));
    let head = column![new::h2_semi(title).style(theme::text::hero), line].spacing(VSpacing::XS);
    let rows = Column::with_children(rows).spacing(ROW_GAP);
    column![head, rows]
        .spacing(VSpacing::M)
        .width(Length::Fill)
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(signed: usize, needed: usize, ours_next: bool) -> (String, String) {
        liana_i18n::set_locale(liana_i18n::SupportedLocale::En);
        let (title, line) = heading(Progress {
            signed,
            needed,
            ours_next,
        });
        // Without the marks the translation library puts around a number.
        (title, line.replace(['\u{2068}', '\u{2069}'], ""))
    }

    #[test]
    fn the_heading_speaks_the_phones_words() {
        assert_eq!(
            words(0, 2, false),
            (
                "Sign with your device".to_string(),
                "Pick the key you want to sign with.".to_string()
            )
        );
        assert_eq!(
            words(1, 2, false),
            (
                "Sign with the next key".to_string(),
                "1 signature so far. Pick which key signs next.".to_string()
            )
        );
        assert_eq!(
            words(2, 3, false).1,
            "2 signatures so far. Pick which key signs next."
        );
        assert_eq!(
            words(1, 2, true).1,
            "1 signature so far. 21st Capital signs next."
        );
        assert_eq!(
            words(0, 1, true),
            (
                "Sign with the next key".to_string(),
                "21st Capital signs next.".to_string()
            )
        );
    }

    #[test]
    fn enough_signatures_never_ask_for_another_key() {
        assert_eq!(
            words(2, 2, false),
            (
                "Enough signatures collected".to_string(),
                "2 signatures. This spend needs no more.".to_string()
            )
        );
        // More signatures than needed is still enough.
        assert_eq!(
            words(1, 1, true).1,
            "1 signature. This spend needs no more."
        );
        assert_eq!(words(3, 2, false).0, "Enough signatures collected");
    }

    #[test]
    fn a_fingerprint_is_written_in_capitals() {
        assert_eq!(fingerprint("4ba43603"), "4BA43603");
    }
}
