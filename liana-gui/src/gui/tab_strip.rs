//! Talia: the window's tab strip, look B (decided 2026-12-02).
//!
//! The open tab is a small glass card, the other tabs are their names, and
//! the + after them is a small quiet tile. Every tab is the same width,
//! [`TAB_WIDTH`], whatever its name; a name too long for it ends in "…".
//! An X at the right edge of every tab closes that tab. When the tabs no
//! longer fit the strip, all of them shrink alike, on one row, down to
//! [`TAB_MIN`]; past that they keep [`TAB_MIN`] and the strip scrolls
//! sideways (a new tab scrolls it to its end). With more than one tab,
//! Split sits at the strip's right end and gives the open tab a pane of
//! its own.

use iced::{
    widget::{
        responsive,
        scrollable::{Direction, Scrollbar},
        tooltip::Position,
        Id, Space,
    },
    Alignment, Length, Padding, Point,
};
use liana_ui::{
    component::{
        text::{self, scale},
        tooltip::tooltip_custom,
    },
    font, icon, theme,
    widget::{Button, Container, Element, Row, Scrollable},
};

use super::pane::ViewMessage;
use crate::t;

/// Every tab's width while the tabs fit the strip.
pub const TAB_WIDTH: f32 = 160.0;
/// The narrowest a tab gets: its X and three or four letters of its name.
pub const TAB_MIN: f32 = 80.0;

pub const STRIP_PAD_X: f32 = 10.0;
pub const STRIP_PAD_Y: f32 = 6.0;
pub const TAB_HEIGHT: f32 = 30.0;
pub const STRIP_HEIGHT: f32 = TAB_HEIGHT + 2.0 * STRIP_PAD_Y;
pub const TAB_GAP: f32 = 4.0;
/// The + and Split: square tiles of this side.
pub const TILE: f32 = 26.0;
/// The room that a tab's X takes, square.
pub const X_BOX: f32 = 20.0;
const TAB_PAD_LEFT: f32 = 12.0;
const TAB_PAD_RIGHT: f32 = 5.0;
const NAME_GAP: f32 = 6.0;
const X_ICON: u32 = 12;
const PLUS_ICON: u32 = 14;
/// The + stands a little further from the last tab than the tabs from
/// each other.
const PLUS_LEAD: f32 = 4.0;

/// The width of each of `n` tabs in a strip `strip_width` wide, with or
/// without Split at its right end: [`TAB_WIDTH`] while they fit, then all
/// alike narrower, never under [`TAB_MIN`].
pub fn tab_width(n: usize, strip_width: f32, split: bool) -> f32 {
    if n == 0 {
        return TAB_WIDTH;
    }
    let room = strip_width - 2.0 * STRIP_PAD_X - PLUS_LEAD - TILE - split_room(split);
    (room / n as f32 - TAB_GAP)
        .floor()
        .clamp(TAB_MIN, TAB_WIDTH)
}

/// The room Split takes at the strip's right end, with its gap.
fn split_room(split: bool) -> f32 {
    if split {
        TAB_GAP + TILE
    } else {
        0.0
    }
}

/// Where the middle of tab `i`'s X sits in the strip, for tabs `width` wide
/// and the strip not scrolled.
pub fn close_center(i: usize, width: f32) -> Point {
    Point::new(
        STRIP_PAD_X + i as f32 * (width + TAB_GAP) + width - TAB_PAD_RIGHT - X_BOX / 2.0,
        STRIP_PAD_Y + TAB_HEIGHT / 2.0,
    )
}

/// Where the middle of Split sits in a strip `strip_width` wide.
pub fn split_center(strip_width: f32) -> Point {
    Point::new(
        strip_width - STRIP_PAD_X - TILE / 2.0,
        STRIP_PAD_Y + TAB_HEIGHT / 2.0,
    )
}

/// The strip of a pane: its tabs' `titles`, the `open` one, and `id`, the
/// id of the row of tabs that scrolls when they no longer fit.
pub fn view<'a>(titles: Vec<String>, open: usize, id: Id) -> Element<'a, ViewMessage> {
    let strip = responsive(move |size| strip(&titles, open, &id, size.width)).height(STRIP_HEIGHT);
    Container::new(strip)
        .width(Length::Fill)
        .style(theme::container::sidebar)
        .into()
}

fn strip<'a>(
    titles: &[String],
    open: usize,
    id: &Id,
    strip_width: f32,
) -> Element<'a, ViewMessage> {
    let n = titles.len();
    let split = n > 1;
    let width = tab_width(n, strip_width, split);
    let mut tabs = Row::new().spacing(TAB_GAP);
    for (i, title) in titles.iter().enumerate() {
        tabs = tabs.push(tab(title, i, i == open, width));
    }
    // The tabs scroll inside their own room; the padding stays inside it so
    // the open tab's shadow is not cut at the room's edges.
    let content = STRIP_PAD_X + n as f32 * (width + TAB_GAP) + PLUS_LEAD;
    let room = strip_width - TILE - split_room(split) - STRIP_PAD_X;
    let tabs = Scrollable::new(Container::new(tabs).padding(Padding {
        top: STRIP_PAD_Y,
        bottom: STRIP_PAD_Y,
        left: STRIP_PAD_X,
        right: TAB_GAP + PLUS_LEAD,
    }))
    .direction(Direction::Horizontal(Scrollbar::hidden()))
    .width(content.min(room).max(0.0))
    .id(id.clone());
    let mut row = Row::new()
        .push(tabs)
        .push(Container::new(add_button()).center_y(STRIP_HEIGHT))
        .push(Space::new().width(Length::Fill));
    if split {
        row = row.push(Container::new(split_button(open)).center_y(STRIP_HEIGHT));
    }
    row.push(Space::new().width(STRIP_PAD_X)).into()
}

/// One tab: its name at the left, cut to fit, and its X at the right edge.
/// Clicking the X closes the tab and only that: the X takes the click, so
/// the tab under it is not opened first.
fn tab<'a>(title: &str, i: usize, open: bool, width: f32) -> Element<'a, ViewMessage> {
    let name_room = width - TAB_PAD_LEFT - NAME_GAP - X_BOX - TAB_PAD_RIGHT;
    let name = text::apply(
        text::cut_to_width(title, name_room, &|t| {
            text::width(t, font::MEDIUM, scale::TAB)
        }),
        text::TextSpec {
            size: Some(scale::TAB),
            font: font::MEDIUM,
        },
    )
    .wrapping(iced::widget::text::Wrapping::None);
    let face = Container::new(
        Row::new()
            .push(Container::new(name).width(Length::Fill))
            .push(close_button(i, open))
            .spacing(NAME_GAP)
            .align_y(Alignment::Center),
    )
    .width(width)
    .height(TAB_HEIGHT)
    .align_y(Alignment::Center)
    .padding(Padding {
        top: 0.0,
        bottom: 0.0,
        left: TAB_PAD_LEFT,
        right: TAB_PAD_RIGHT,
    });
    Button::new(face)
        .padding(0)
        .style(if open {
            theme::button::tab_active
        } else {
            theme::button::tab
        })
        .on_press(ViewMessage::FocusTab(i))
        .into()
}

/// The X, fainter on a tab that is not open.
fn close_button<'a>(i: usize, open: bool) -> Element<'a, ViewMessage> {
    let x = Button::new(
        Container::new(icon::cross_icon().size(X_ICON))
            .center_x(X_BOX)
            .center_y(X_BOX),
    )
    .padding(0)
    .style(if open {
        theme::button::tab_close
    } else {
        theme::button::tab_close_quiet
    })
    .on_press(ViewMessage::CloseTab(i));
    tooltip_custom(help(t!("tab-close")), x, Position::Bottom).into()
}

fn add_button<'a>() -> Element<'a, ViewMessage> {
    Button::new(
        Container::new(icon::plus_icon().size(PLUS_ICON))
            .center_x(TILE)
            .center_y(TILE),
    )
    .padding(0)
    .style(theme::button::tab_add)
    .on_press(ViewMessage::AddTab)
    .into()
}

/// Split: two small panes side by side. It splits the `open` tab.
fn split_button<'a>(open: usize) -> Element<'a, ViewMessage> {
    let pane =
        || Container::new(Space::new().width(5).height(11)).style(theme::container::tab_split_pane);
    let button = Button::new(
        Container::new(Row::new().push(pane()).push(pane()).spacing(2))
            .center_x(TILE)
            .center_y(TILE),
    )
    .padding(0)
    .style(theme::button::tab_split)
    .on_press(ViewMessage::SplitTab(open));
    tooltip_custom(help(t!("btn-split-tab")), button, Position::Bottom).into()
}

fn help<'a>(words: String) -> Container<'a, ViewMessage> {
    Container::new(text::new::small_caption(words)).padding([6, 10])
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::{
        advanced::{clipboard, renderer::Headless},
        mouse, Event, Font, Pixels, Size,
    };
    use iced_runtime::user_interface::{Cache, UserInterface};

    #[test]
    fn every_tab_is_160_wide_while_they_fit() {
        assert_eq!(tab_width(0, 1000.0, false), TAB_WIDTH);
        assert_eq!(tab_width(1, 1000.0, false), TAB_WIDTH);
        assert_eq!(tab_width(3, 1000.0, true), TAB_WIDTH);
        // The most that fit a 1000 pt window at full width.
        assert_eq!(tab_width(5, 1000.0, true), TAB_WIDTH);
        assert_eq!(tab_width(5, 1600.0, true), TAB_WIDTH);
    }

    #[test]
    fn tabs_that_do_not_fit_shrink_alike_down_to_the_minimum() {
        // (1000 - 20 - 4 - 26 - 30) / 6 - 4 = 149.33
        assert_eq!(tab_width(6, 1000.0, true), 149.0);
        // (1000 - 20 - 4 - 26 - 30) / 10 - 4 = 88
        assert_eq!(tab_width(10, 1000.0, true), 88.0);
        // Without Split the tabs have its room too.
        assert_eq!(tab_width(10, 1000.0, false), 91.0);
        // A split pane half the window wide.
        assert_eq!(tab_width(3, 495.0, true), 134.0);
        // Past the minimum they keep it, and the strip scrolls.
        assert_eq!(tab_width(11, 1000.0, true), TAB_MIN);
        assert_eq!(tab_width(20, 1000.0, true), TAB_MIN);
        assert_eq!(tab_width(3, 200.0, true), TAB_MIN);
        // The widths are whole points.
        for n in 1..40 {
            let w = tab_width(n, 1234.5, true);
            assert_eq!(w, w.floor());
            assert!((TAB_MIN..=TAB_WIDTH).contains(&w));
        }
    }

    const STRIP: Size = Size::new(1000.0, STRIP_HEIGHT);

    fn titles(n: usize) -> Vec<String> {
        (0..n).map(|i| format!("Vault {i}")).collect()
    }

    /// The messages a click at `at` sends, on the strip of `n` tabs, the
    /// second one open.
    fn click(n: usize, at: Point) -> Vec<ViewMessage> {
        let mut renderer = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(<iced::Renderer as Headless>::new(
                Font::DEFAULT,
                Pixels(16.0),
                Some("tiny-skia"),
            ))
            .expect("a renderer without a window");
        let mut ui = UserInterface::build(
            view(titles(n), n.min(2) - 1, Id::unique()),
            STRIP,
            Cache::default(),
            &mut renderer,
        );
        let mut messages = Vec::new();
        let _ = ui.update(
            &[
                Event::Mouse(mouse::Event::CursorMoved { position: at }),
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
            ],
            mouse::Cursor::Available(at),
            &mut renderer,
            &mut clipboard::Null,
            &mut messages,
        );
        messages
    }

    fn names(messages: &[ViewMessage]) -> Vec<String> {
        messages.iter().map(|m| format!("{m:?}")).collect()
    }

    #[test]
    fn the_x_closes_its_tab_and_does_not_open_it() {
        let x = close_center(2, TAB_WIDTH);
        assert_eq!(names(&click(3, x)), vec!["CloseTab(2)"]);
        // The open tab's X too.
        let x = close_center(1, TAB_WIDTH);
        assert_eq!(names(&click(3, x)), vec!["CloseTab(1)"]);
        // The X of the only tab.
        let x = close_center(0, TAB_WIDTH);
        assert_eq!(names(&click(1, x)), vec!["CloseTab(0)"]);
    }

    #[test]
    fn the_rest_of_a_tab_opens_it() {
        let name = Point::new(
            STRIP_PAD_X + 2.0 * (TAB_WIDTH + TAB_GAP) + 30.0,
            STRIP_HEIGHT / 2.0,
        );
        assert_eq!(names(&click(3, name)), vec!["FocusTab(2)"]);
        // Between the name and the X.
        let gap = close_center(2, TAB_WIDTH) - iced::Vector::new(X_BOX, 0.0);
        assert_eq!(names(&click(3, gap)), vec!["FocusTab(2)"]);
    }

    #[test]
    fn the_x_follows_the_tabs_when_they_shrink() {
        let width = tab_width(10, STRIP.width, true);
        assert_eq!(
            names(&click(10, close_center(7, width))),
            vec!["CloseTab(7)"]
        );
    }

    #[test]
    fn split_splits_the_open_tab_and_shows_with_two_tabs_or_more() {
        let split = split_center(STRIP.width);
        assert_eq!(names(&click(3, split)), vec!["SplitTab(1)"]);
        assert!(click(1, split).is_empty());
    }

    #[test]
    fn plus_adds_a_tab() {
        let plus = Point::new(
            STRIP_PAD_X + 3.0 * (TAB_WIDTH + TAB_GAP) + PLUS_LEAD + TILE / 2.0,
            STRIP_HEIGHT / 2.0,
        );
        assert_eq!(names(&click(3, plus)), vec!["AddTab"]);
    }
}
