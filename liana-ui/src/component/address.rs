use std::fmt::Display;

use iced::{
    advanced::{
        layout, mouse, renderer,
        widget::{tree, Tree, Widget},
        Clipboard, Layout, Shell,
    },
    widget::row,
    Alignment, Element, Event, Length, Rectangle, Size,
};

use crate::{
    component::{button::btn_copy, text::new},
    theme,
    widget::{Element as LianaElement, Row},
};

pub fn copyable_address<'a, M: Clone + 'a>(
    address: impl Display,
    clipboard: M,
) -> LianaElement<'a, M> {
    let addr = Address::new(address.to_string());
    let cpy = btn_copy(Some(clipboard));
    row![addr, cpy]
        .align_y(Alignment::Center)
        .spacing(12)
        .wrap()
        .into()
}

/// Renderings the address cycles through on each click; `None` is a single run.
/// Signing devices vary: some group the address by 4 characters, some by 6.
const CHUNK_SIZES: [Option<usize>; 3] = [Some(4), Some(6), None];

#[derive(Debug, Clone)]
struct AddressState {
    addr: String,
    /// Index into `CHUNK_SIZES` of the currently displayed rendering.
    mode: usize,
}

pub struct Address<'a, Message> {
    addr: String,
    size: Option<u32>,
    children: Vec<Element<'a, Message, theme::Theme, iced::Renderer>>,
}

/// Address display; clicking cycles through 4-char chunks, 6-char chunks, and a single run.
pub fn address<'a, Message: 'a>(addr: impl Into<String>) -> Address<'a, Message> {
    Address::new(addr)
}

impl<'a, Message: 'a> Address<'a, Message> {
    pub fn new(addr: impl Into<String>) -> Self {
        Self::with_size(addr, None)
    }

    pub fn size(mut self, size: u32) -> Self {
        self.size = Some(size);
        self.rebuild_children();
        self
    }

    fn with_size(addr: impl Into<String>, size: Option<u32>) -> Self {
        let addr = addr.into();
        let children = render_modes(&addr, size);
        Self {
            addr,
            size,
            children,
        }
    }

    fn rebuild_children(&mut self) {
        self.children = render_modes(&self.addr, self.size);
    }
}

fn render_modes<'a, Message: 'a>(
    addr: &str,
    size: Option<u32>,
) -> Vec<Element<'a, Message, theme::Theme, iced::Renderer>> {
    CHUNK_SIZES
        .iter()
        .map(|&chunk| match chunk {
            Some(n) => chunked_address(addr, size, n),
            None => plain_address(addr, size),
        })
        .collect()
}

fn plain_address<'a, Message: 'a>(
    addr: &str,
    size: Option<u32>,
) -> Element<'a, Message, theme::Theme, iced::Renderer> {
    let mut text = new::mono(addr.to_owned()).style(theme::text::address);
    if let Some(size) = size {
        text = text.size(size);
    }
    text.into()
}

fn chunked_address<'a, Message: 'a>(
    addr: &str,
    size: Option<u32>,
    chunk_size: usize,
) -> Element<'a, Message, theme::Theme, iced::Renderer> {
    addr.chars()
        .collect::<Vec<_>>()
        .chunks(chunk_size)
        .enumerate()
        .fold(
            Row::new().align_y(Alignment::Center).spacing(5),
            |row, (i, chunk)| {
                let text = chunk.iter().collect::<String>();
                let style = if i % 2 == 0 {
                    theme::text::address
                } else {
                    theme::text::address_dimmed
                };

                let mut text = new::mono(text).style(style);
                if let Some(size) = size {
                    text = text.size(size);
                }

                row.push(text)
            },
        )
        .width(Length::Shrink)
        .wrap()
        .into()
}

impl<'a, Message: 'a> Widget<Message, theme::Theme, iced::Renderer> for Address<'a, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<AddressState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(AddressState {
            addr: self.addr.clone(),
            mode: 0,
        })
    }

    fn children(&self) -> Vec<Tree> {
        self.children.iter().map(|c| Tree::new(c)).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        let state = tree.state.downcast_mut::<AddressState>();
        if state.addr != self.addr {
            state.addr.clone_from(&self.addr);
            state.mode = 0;
        }

        tree.diff_children(&self.children);
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Shrink, Length::Shrink)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let mode = tree.state.downcast_ref::<AddressState>().mode;

        self.child_mut(mode)
            .layout(&mut tree.children[mode], renderer, limits)
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &iced::Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _viewport: &Rectangle,
    ) {
        if let Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) = event {
            if cursor.is_over(layout.bounds()) {
                let state = tree.state.downcast_mut::<AddressState>();
                state.mode = (state.mode + 1) % self.children.len();
                shell.invalidate_layout();
                shell.request_redraw();
                shell.capture_event();
            }
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &theme::Theme,
        defaults: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let mode = tree.state.downcast_ref::<AddressState>().mode;

        self.child(mode).draw(
            &tree.children[mode],
            renderer,
            theme,
            defaults,
            layout,
            cursor,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        _tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        if cursor.is_over(layout.bounds()) {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::default()
        }
    }
}

impl<'a, Message> Address<'a, Message> {
    fn child(&self, mode: usize) -> &dyn Widget<Message, theme::Theme, iced::Renderer> {
        self.children[mode].as_widget()
    }

    fn child_mut(&mut self, mode: usize) -> &mut dyn Widget<Message, theme::Theme, iced::Renderer> {
        self.children[mode].as_widget_mut()
    }
}

impl<'a, Message: 'a> From<Address<'a, Message>> for LianaElement<'a, Message> {
    fn from(address: Address<'a, Message>) -> Self {
        LianaElement::new(address)
    }
}

/// Talia: a stretch of an address that is all digits or has none (decided
/// 2026-11-30).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DigitRun {
    pub text: String,
    pub digit: bool,
}

/// Talia: an address cut where digits and letters meet, so a list can draw
/// the digits in gold as the iPhone's Addresses page does (decided
/// 2026-11-30). The numbers are what the eye compares first.
pub fn digit_runs(address: &str) -> Vec<DigitRun> {
    let mut runs: Vec<DigitRun> = Vec::new();
    for ch in address.chars() {
        let digit = ch.is_ascii_digit();
        match runs.last_mut() {
            Some(last) if last.digit == digit => last.text.push(ch),
            _ => runs.push(DigitRun {
                text: ch.to_string(),
                digit,
            }),
        }
    }
    runs
}

/// Talia: an address in groups of `size` characters, the last one shorter
/// when the address does not divide evenly (decided 2026-11-30).
pub fn chunks(address: &str, size: usize) -> Vec<String> {
    address
        .chars()
        .collect::<Vec<_>>()
        .chunks(size.max(1))
        .map(|chunk| chunk.iter().collect())
        .collect()
}

/// The gap between two groups of [`address_chunks`], and between its lines.
const CHUNK_GAP: f32 = 18.0;
const CHUNK_LINE_GAP: f32 = 8.0;

/// Talia: the address of a page that is about one address, Receive and an
/// address's own page (decided 2026-11-30): the large mono face in groups of
/// four, off-white and gold in turn, as the iPhone's Receive draws it, so it
/// is easy to compare with a signing device's screen. Nothing here can be
/// clicked: copying is the page's own button.
pub fn address_chunks<'a, M: 'a>(address: &str) -> LianaElement<'a, M> {
    chunks(address, 4)
        .into_iter()
        .enumerate()
        .fold(Row::new().spacing(CHUNK_GAP), |row, (i, chunk)| {
            let style = if i % 2 == 0 {
                theme::text::hero
            } else {
                theme::text::warning
            };
            row.push(new::mono_large(chunk).style(style))
        })
        .wrap()
        .vertical_spacing(CHUNK_LINE_GAP)
        .into()
}

/// Talia: an address in a list, whole and in the mono face with its digits
/// in gold (decided 2026-11-30). `dimmed` draws all of it in grey: a used
/// address, which should not be handed out again.
pub fn address_digits<'a, M: 'a>(address: &str, dimmed: bool) -> LianaElement<'a, M> {
    digit_runs(address)
        .into_iter()
        .fold(Row::new(), |row, run| {
            let style = if dimmed {
                theme::text::secondary
            } else if run.digit {
                theme::text::warning
            } else {
                theme::text::hero
            };
            row.push(new::mono_small(run.text).style(style))
        })
        .wrap()
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(text: &str, digit: bool) -> DigitRun {
        DigitRun {
            text: text.to_string(),
            digit,
        }
    }

    #[test]
    fn digit_runs_split_where_digits_and_letters_meet() {
        assert_eq!(
            digit_runs("bc1q9a33qpk"),
            vec![
                run("bc", false),
                run("1", true),
                run("q", false),
                run("9", true),
                run("a", false),
                run("33", true),
                run("qpk", false),
            ]
        );
    }

    #[test]
    fn digit_runs_of_nothing_and_of_one_kind() {
        assert_eq!(digit_runs(""), vec![]);
        assert_eq!(digit_runs("2048"), vec![run("2048", true)]);
        assert_eq!(digit_runs("tbqp"), vec![run("tbqp", false)]);
    }

    #[test]
    fn digit_runs_put_the_address_back_together() {
        let address = "tb1p8lv6c09gsyryzc4lvstd2q5wn0w37krnhphn3rhe7njkhdjwegrqcn3kqk";
        let joined: String = digit_runs(address).into_iter().map(|r| r.text).collect();
        assert_eq!(joined, address);
    }

    #[test]
    fn chunks_of_four_keep_the_short_tail() {
        assert_eq!(
            chunks("tb1p8lv6c0", 4),
            vec!["tb1p".to_string(), "8lv6".to_string(), "c0".to_string()]
        );
        assert_eq!(chunks("", 4), Vec::<String>::new());
        assert_eq!(chunks("abc", 0), vec!["a", "b", "c"]);
    }
}
