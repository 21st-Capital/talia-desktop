//! Talia: the iPhone app's dialog (decided 2026-11-30).
//!
//! A glass panel with a title, a short line only when the title cannot carry
//! it alone, and the buttons stacked at full width. The button rule is the
//! app's: the white button moves the user forward and sits on top, the
//! neutral ones follow, and red is kept for the one button that deletes. No
//! close cross (the neutral button backs out) and no "Are you sure?" filler:
//! the title is the question.
//!
//! ```ignore
//! dialog::dialog(
//!     t!("psbt-delete-this"),
//!     None::<String>,
//!     vec![
//!         dialog::destructive(t!("btn-delete"), Some(Message::Confirm)),
//!         dialog::neutral(t!("btn-cancel"), Some(Message::Cancel)),
//!     ],
//! )
//! ```
use std::fmt::Display;

use iced::{alignment::Horizontal, widget::column, Length};

use crate::{
    component::text::new,
    spacing::VSpacing,
    theme,
    widget::{Button, Column, Container, Element},
};

/// The dialog's width: the phone's card, a little wider for a desktop line.
pub const WIDTH: u32 = 420;
const PADDING: u16 = 24;
const BUTTON_PADDING: [u16; 2] = [13 /* Top/Bottom */, 24 /* Left/Right */];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionKind {
    /// White: the one button that moves the user forward.
    Primary,
    /// Outlined: backing out, or a second choice.
    Neutral,
    /// Red: the button that itself deletes or discards.
    Destructive,
}

/// One button of a dialog. `msg` of `None` draws it disabled.
#[derive(Debug, Clone)]
pub struct Action<M> {
    pub label: String,
    pub kind: ActionKind,
    pub msg: Option<M>,
}

pub fn primary<M>(label: impl Display, msg: Option<M>) -> Action<M> {
    action(label, ActionKind::Primary, msg)
}

pub fn neutral<M>(label: impl Display, msg: Option<M>) -> Action<M> {
    action(label, ActionKind::Neutral, msg)
}

pub fn destructive<M>(label: impl Display, msg: Option<M>) -> Action<M> {
    action(label, ActionKind::Destructive, msg)
}

fn action<M>(label: impl Display, kind: ActionKind, msg: Option<M>) -> Action<M> {
    Action {
        label: label.to_string(),
        kind,
        msg,
    }
}

/// The order the buttons are stacked in, whatever order the caller listed
/// them: the forward button, then the one that deletes, then the neutral ones.
pub fn stacked<M>(mut actions: Vec<Action<M>>) -> Vec<Action<M>> {
    actions.sort_by_key(|a| match a.kind {
        ActionKind::Primary => 0,
        ActionKind::Destructive => 1,
        ActionKind::Neutral => 2,
    });
    actions
}

fn action_button<'a, M: Clone + 'a>(action: Action<M>) -> Button<'a, M> {
    let label = Container::new(new::button_text(action.label))
        .padding(BUTTON_PADDING)
        .center_x(Length::Fill);
    let button = Button::new(label).padding(0).width(Length::Fill);
    match action.kind {
        ActionKind::Primary => button.style(theme::button::primary),
        ActionKind::Neutral => button.style(theme::button::secondary),
        ActionKind::Destructive => button.style(theme::button::destructive),
    }
    .on_press_maybe(action.msg)
}

/// A dialog: title, an optional short line, stacked buttons.
pub fn dialog<'a, M: Clone + 'a>(
    title: impl Display,
    message: Option<impl Display>,
    actions: Vec<Action<M>>,
) -> Element<'a, M> {
    let message = message.map(|m| new::caption(m).style(theme::text::secondary).into());
    dialog_with_body(title, message, actions)
}

/// A dialog whose middle is more than a line: a checkbox, a warning, an
/// address. Keep it short; a dialog is not a page.
pub fn dialog_with_body<'a, M: Clone + 'a>(
    title: impl Display,
    body: Option<Element<'a, M>>,
    actions: Vec<Action<M>>,
) -> Element<'a, M> {
    let buttons = stacked(actions)
        .into_iter()
        .fold(Column::new().spacing(VSpacing::S), |col, a| {
            col.push(action_button(a))
        });
    let content = column![
        new::d4(title)
            .style(theme::text::hero)
            .align_x(Horizontal::Left),
        body,
        buttons,
    ]
    .spacing(VSpacing::M)
    .width(Length::Fill);
    Container::new(content)
        .padding(PADDING)
        .width(WIDTH)
        .style(theme::card::dialog)
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buttons_stack_forward_first_and_neutral_last() {
        let order = |actions: Vec<Action<()>>| -> Vec<String> {
            stacked(actions).into_iter().map(|a| a.label).collect()
        };
        assert_eq!(
            order(vec![neutral("Cancel", None), primary("Send", None)]),
            ["Send", "Cancel"]
        );
        assert_eq!(
            order(vec![neutral("Cancel", None), destructive("Delete", None)]),
            ["Delete", "Cancel"]
        );
        // Two neutral buttons keep the caller's order.
        assert_eq!(
            order(vec![
                neutral("Later", None),
                neutral("Never", None),
                primary("Now", None)
            ]),
            ["Now", "Later", "Never"]
        );
    }
}
