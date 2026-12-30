//! Talia: the page a new vault's setup ends on (decided 2026-12-30), the
//! iPhone app's "Vault built" page, one column in the middle of the window:
//! the lock its keys go into, the vault's name, what it is made of, its keys
//! and the button.
//!
//! The lock plays first ([`vault_mark`]), then the words settle in, then the
//! card and the button ([`crate::motion::settle`]).
use iced::{
    alignment::Horizontal,
    widget::{column, stack, Space},
    Length, Size,
};

use super::ending::{middle, one_column};
use crate::{
    component::{
        card::CardPadding,
        facts,
        text::{cut_to_width, fit, new, scale, width},
        vault_mark::{self, Lock, Plan},
    },
    font,
    motion::{settle, Scene},
    spacing::{HSpacing, VSpacing},
    theme,
    widget::{Container, Element},
};

/// The heights of what stands under the lock: the words with the sentence and
/// the button, and the card, with one key and for each key more.
const WORDS: f32 = 232.0;
const CARD: f32 = 107.0;
const ONE_MORE_KEY: f32 = 32.0;
/// In a low window the lock gets smaller, but not under this.
const SMALLEST_LOCK: f32 = 130.0;

/// One key on the card.
#[derive(Debug, Clone, PartialEq)]
pub struct Key {
    pub name: String,
    /// "after 12 months", for a key of a recovery path.
    pub after: Option<String>,
    pub fingerprint: String,
}

/// What the page says.
pub struct Built<'a, M> {
    pub scene: Scene,
    /// The everyday keys by name, the client's first, 21st Capital's last.
    pub everyday: Vec<String>,
    pub recovery_paths: usize,
    /// "Vault built", and the vault's name under it.
    pub title: String,
    pub name: String,
    /// "2 of 3 keys · 3 recovery paths".
    pub shape: String,
    /// "Your vault is ready to receive."
    pub line: String,
    pub open: Element<'a, M>,
    /// The card: "Keys", and every key of the vault once.
    pub keys_title: String,
    pub keys: Vec<Key>,
}

/// The page in `room`, in the middle of it when it is shorter.
pub fn page<'a, M: Clone + 'a>(built: Built<'a, M>, room: Size) -> Element<'a, M> {
    let column_width = one_column(room.width);
    let plan = Plan::of(built.everyday.len());
    let scene = built.scene;
    let Shape { lock, keys_first } = Shape::of(room.height, built.keys.len());

    let words = column![
        // As the vault's name over the balance on Home.
        new::caption_semi(built.title)
            .style(theme::text::secondary)
            .align_x(Horizontal::Center),
        fit::hero(shown_name(&built.name, column_width), column_width).style(theme::text::hero),
        new::caption(built.shape)
            .style(theme::text::secondary)
            .align_x(Horizontal::Center),
    ]
    .spacing(VSpacing::XS)
    .align_x(Horizontal::Center)
    .width(Length::Fill);
    let next = column![
        new::caption(built.line)
            .style(theme::text::secondary)
            .align_x(Horizontal::Center),
        built.open
    ]
    .spacing(VSpacing::L)
    .align_x(Horizontal::Center)
    .width(Length::Fill);
    let rows = built
        .keys
        .into_iter()
        .map(|key| {
            let room = column_width - iced::Padding::from(CardPadding::Soft).x();
            facts::mono(key_label(&key, room), &key.fingerprint)
        })
        .collect();
    let card = facts::card(Some(built.keys_title), rows);
    let rest = if keys_first {
        column![card, next]
    } else {
        column![next, card]
    };
    let under = column![
        Space::new().height(lock),
        Space::new().height(VSpacing::SM),
        settle(scene, plan.words(), words),
        Space::new().height(VSpacing::XL),
        settle(scene, plan.cards(), rest.spacing(VSpacing::XL))
    ];
    let lock = vault_mark::lock(
        scene,
        Lock {
            keys: built.everyday,
            recovery_paths: built.recovery_paths,
            size: lock,
        },
    );
    let page = Container::new(stack![under, lock]).width(column_width);
    Container::new(middle(page, room.height))
        .center_x(Length::Fill)
        .into()
}

/// How the page uses the height it has.
#[derive(Debug, PartialEq)]
struct Shape {
    lock: f32,
    /// The keys stand over the button, as on the iPhone. Where they would push
    /// it out of sight, the button comes first.
    keys_first: bool,
}

impl Shape {
    fn of(height: f32, keys: usize) -> Self {
        let card = CARD + ONE_MORE_KEY * keys.saturating_sub(1) as f32;
        let lock = (height - WORDS - card).floor();
        Self {
            lock: lock.clamp(SMALLEST_LOCK, vault_mark::SIZE),
            keys_first: lock >= SMALLEST_LOCK,
        }
    }
}

/// The vault's name, cut when not even the smallest hero holds it.
fn shown_name(name: &str, room: f32) -> String {
    cut_to_width(name, room, &|text| {
        width(text, font::MANROPE_BOLD, scale::TITLE).ceil()
    })
}

/// "Anna · after 12 months": a long name is cut, never the wait or the
/// fingerprint beside it.
fn key_label(key: &Key, room: f32) -> String {
    let after = key
        .after
        .as_ref()
        .map_or(String::new(), |after| format!(" · {after}"));
    let label = |text: &str| width(text, font::REGULAR, scale::BODY).ceil();
    let taken = label(&after)
        + width(&key.fingerprint, font::MONO, scale::BODY).ceil()
        + HSpacing::M.pixels() as f32;
    let name = cut_to_width(&key.name, room - taken, &label);
    format!("{name}{after}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_button_always_shows() {
        // Room for everything, then with a smaller lock, then the button first.
        let shape = |height, keys| {
            let Shape { lock, keys_first } = Shape::of(height, keys);
            (lock, keys_first)
        };
        assert_eq!(shape(900.0, 5), (vault_mark::SIZE, true));
        assert_eq!(shape(532.0, 1), (193.0, true));
        assert_eq!(shape(532.0, 5), (SMALLEST_LOCK, false));
        assert_eq!(shape(200.0, 2), (SMALLEST_LOCK, false));
    }

    #[test]
    fn only_the_name_of_a_key_is_cut() {
        let key = |name: &str| Key {
            name: name.to_string(),
            after: Some("after 12 months".to_string()),
            fingerprint: "AABBCCDD".to_string(),
        };
        assert_eq!(key_label(&key("Anna"), 328.0), "Anna · after 12 months");
        let long = key_label(&key("The device in the drawer of the upstairs desk"), 328.0);
        assert!(long.starts_with("The dev") && long.ends_with("… · after 12 months"));
    }

    #[test]
    fn the_rescue_key_is_named_in_full_in_the_smallest_window() {
        let room = one_column(760.0) - iced::Padding::from(CardPadding::Soft).x();
        for (name, after) in [
            ("Rescue Key", "after 15 months"),
            ("Rescue-Schlüssel", "Wartezeit 15 Monate"),
        ] {
            let key = Key {
                name: name.to_string(),
                after: Some(after.to_string()),
                fingerprint: "AABBCCDD".to_string(),
            };
            assert_eq!(key_label(&key, room), format!("{name} · {after}"));
        }
    }

    #[test]
    fn a_long_vault_name_is_cut_to_one_line() {
        assert_eq!(shown_name("Family Vault", 360.0), "Family Vault");
        assert!(shown_name(&"Family ".repeat(12), 360.0).ends_with('…'));
    }
}
