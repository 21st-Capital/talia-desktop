//! Talia: the lock drawn OVER the vault, never instead of it (decided
//! 2026-12-01).
//!
//! The vault's view is always the first child, whether the lock is up or
//! not, so iced keeps its widgets' state (a half-typed amount, a focused
//! field, a scrolled list, an open dialog) while the lock is up. While it
//! is up:
//! - only the lock is drawn: nothing of the vault shows, not even for a
//!   frame;
//! - no click, key, scroll or touch reaches the vault; only window events
//!   do, so its animations and dialogs keep their place;
//! - the vault's overlays (its dialogs, menus and tooltips) are not drawn
//!   and take nothing;
//! - operations (focus moves on Tab, a field focused by its id) reach the
//!   lock only.
//!
//! What runs in the background (a signing device at work, a refresh, a
//! sync) goes on: it lives in the vault's state and its subscriptions,
//! which the lock does not touch.
use iced::advanced::{
    layout::{self, Layout},
    mouse, overlay, renderer,
    widget::{Operation, Tree, Widget},
    Clipboard, Shell,
};
use iced::{Element, Event, Length, Rectangle, Size, Vector};

pub struct Cover<'a, Message, Theme, Renderer> {
    base: Element<'a, Message, Theme, Renderer>,
    cover: Option<Element<'a, Message, Theme, Renderer>>,
    /// The vault is drawn under the cover: a dialog over it, not the lock.
    see_through: bool,
}

impl<'a, Message, Theme, Renderer> Cover<'a, Message, Theme, Renderer> {
    pub fn new(
        base: impl Into<Element<'a, Message, Theme, Renderer>>,
        cover: Option<Element<'a, Message, Theme, Renderer>>,
    ) -> Self {
        Self {
            base: base.into(),
            cover,
            see_through: false,
        }
    }

    /// Draws the vault under the cover, which still takes all input: for a
    /// dialog over the vault, never for the lock.
    pub fn see_through(mut self, see_through: bool) -> Self {
        self.see_through = see_through;
        self
    }
}

impl<Message, Theme, Renderer> Widget<Message, Theme, Renderer>
    for Cover<'_, Message, Theme, Renderer>
where
    Renderer: iced::advanced::Renderer,
{
    fn children(&self) -> Vec<Tree> {
        let mut children = vec![Tree::new(&self.base)];
        if let Some(cover) = &self.cover {
            children.push(Tree::new(cover));
        }
        children
    }

    fn diff(&self, tree: &mut Tree) {
        // The vault keeps the first place, so its state is never rebuilt.
        if let Some(cover) = &self.cover {
            tree.diff_children(&[&self.base, cover]);
        } else {
            tree.diff_children(&[&self.base]);
        }
    }

    fn size(&self) -> Size<Length> {
        self.base.as_widget().size()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let base = self
            .base
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits);
        let size = base.size();
        let mut children = vec![base];
        if let Some(cover) = &mut self.cover {
            let limits = layout::Limits::new(Size::ZERO, size)
                .width(size.width)
                .height(size.height);
            children.push(
                cover
                    .as_widget_mut()
                    .layout(&mut tree.children[1], renderer, &limits),
            );
        }
        layout::Node::with_children(size, children)
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let mut layouts = layout.children();
        let base_layout = layouts.next().expect("the vault's layout");
        match (&mut self.cover, layouts.next()) {
            (Some(cover), Some(cover_layout)) => {
                cover.as_widget_mut().update(
                    &mut tree.children[1],
                    event,
                    cover_layout,
                    cursor,
                    renderer,
                    clipboard,
                    shell,
                    viewport,
                );
                // Window events only, and with no cursor: nothing the
                // person does reaches the vault.
                if matches!(event, Event::Window(_)) {
                    self.base.as_widget_mut().update(
                        &mut tree.children[0],
                        event,
                        base_layout,
                        mouse::Cursor::Unavailable,
                        renderer,
                        clipboard,
                        shell,
                        viewport,
                    );
                }
            }
            _ => self.base.as_widget_mut().update(
                &mut tree.children[0],
                event,
                base_layout,
                cursor,
                renderer,
                clipboard,
                shell,
                viewport,
            ),
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let mut layouts = layout.children();
        let base_layout = layouts.next().expect("the vault's layout");
        match (&self.cover, layouts.next()) {
            (Some(cover), Some(cover_layout)) => {
                if self.see_through {
                    self.base.as_widget().draw(
                        &tree.children[0],
                        renderer,
                        theme,
                        style,
                        base_layout,
                        mouse::Cursor::Unavailable,
                        viewport,
                    );
                    renderer.with_layer(layout.bounds(), |renderer| {
                        cover.as_widget().draw(
                            &tree.children[1],
                            renderer,
                            theme,
                            style,
                            cover_layout,
                            cursor,
                            viewport,
                        )
                    });
                } else {
                    cover.as_widget().draw(
                        &tree.children[1],
                        renderer,
                        theme,
                        style,
                        cover_layout,
                        cursor,
                        viewport,
                    )
                }
            }
            _ => self.base.as_widget().draw(
                &tree.children[0],
                renderer,
                theme,
                style,
                base_layout,
                cursor,
                viewport,
            ),
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        let mut layouts = layout.children();
        let base_layout = layouts.next().expect("the vault's layout");
        match (&self.cover, layouts.next()) {
            (Some(cover), Some(cover_layout)) => cover.as_widget().mouse_interaction(
                &tree.children[1],
                cover_layout,
                cursor,
                viewport,
                renderer,
            ),
            _ => self.base.as_widget().mouse_interaction(
                &tree.children[0],
                base_layout,
                cursor,
                viewport,
                renderer,
            ),
        }
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        let mut layouts = layout.children();
        let base_layout = layouts.next().expect("the vault's layout");
        match (&mut self.cover, layouts.next()) {
            (Some(cover), Some(cover_layout)) => cover.as_widget_mut().operate(
                &mut tree.children[1],
                cover_layout,
                renderer,
                operation,
            ),
            _ => self.base.as_widget_mut().operate(
                &mut tree.children[0],
                base_layout,
                renderer,
                operation,
            ),
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        let mut layouts = layout.children();
        let base_layout = layouts.next().expect("the vault's layout");
        let cover_layout = layouts.next();
        let (base_tree, cover_tree) = match tree.children.split_first_mut() {
            Some((base, rest)) => (base, rest.first_mut()),
            None => return None,
        };
        match (&mut self.cover, cover_layout, cover_tree) {
            (Some(cover), Some(cover_layout), Some(cover_tree)) => cover.as_widget_mut().overlay(
                cover_tree,
                cover_layout,
                renderer,
                viewport,
                translation,
            ),
            (Some(_), _, _) => None,
            (None, _, _) => self.base.as_widget_mut().overlay(
                base_tree,
                base_layout,
                renderer,
                viewport,
                translation,
            ),
        }
    }
}

impl<'a, Message, Theme, Renderer> From<Cover<'a, Message, Theme, Renderer>>
    for Element<'a, Message, Theme, Renderer>
where
    Message: 'a,
    Theme: 'a,
    Renderer: iced::advanced::Renderer + 'a,
{
    fn from(cover: Cover<'a, Message, Theme, Renderer>) -> Self {
        Element::new(cover)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::advanced::{clipboard, renderer::Headless, text, widget, widget::operation};
    use iced::widget::{button, column, text_input};
    use iced::{keyboard, Font, Pixels, Point};

    #[derive(Debug, Clone, PartialEq)]
    enum Msg {
        Vault,
        Typed(String),
        Lock,
    }

    // The app's own renderer, without a window. iced's stand-in renderer `()`
    // exists only in debug builds: with it, `cargo test --release` does not
    // compile (decided 2026-12-03).
    type El<'a> = Element<'a, Msg, iced::Theme, iced::Renderer>;
    type Paragraph = <iced::Renderer as text::Renderer>::Paragraph;

    fn renderer() -> iced::Renderer {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(<iced::Renderer as Headless>::new(
                Font::DEFAULT,
                Pixels(16.0),
                Some("tiny-skia"),
            ))
            .expect("a renderer without a window")
    }

    const FIELD: &str = "vault-field";

    fn vault<'a>() -> El<'a> {
        column![
            button("Send")
                .on_press(Msg::Vault)
                .width(Length::Fill)
                .height(200),
            text_input("Amount", "0.5").id(FIELD).on_input(Msg::Typed),
        ]
        .into()
    }

    fn lock<'a>() -> El<'a> {
        button("Unlock")
            .on_press(Msg::Lock)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    struct Window<'a> {
        element: El<'a>,
        layout: layout::Node,
        renderer: iced::Renderer,
    }

    impl<'a> Window<'a> {
        fn new(element: El<'a>, tree: &mut Tree) -> Self {
            let mut element = element;
            let renderer = renderer();
            tree.diff(&element);
            let limits = layout::Limits::new(Size::ZERO, Size::new(800.0, 600.0));
            let layout = element.as_widget_mut().layout(tree, &renderer, &limits);
            Self {
                element,
                layout,
                renderer,
            }
        }

        fn send(&mut self, tree: &mut Tree, event: Event, cursor: mouse::Cursor) -> Vec<Msg> {
            let mut messages = Vec::new();
            let mut shell = Shell::new(&mut messages);
            let viewport = Rectangle::new(Point::ORIGIN, Size::new(800.0, 600.0));
            self.element.as_widget_mut().update(
                tree,
                &event,
                Layout::new(&self.layout),
                cursor,
                &self.renderer,
                &mut clipboard::Null,
                &mut shell,
                &viewport,
            );
            messages
        }

        fn focus(&mut self, tree: &mut Tree, id: &'static str) {
            let mut op = operation::focusable::focus(widget::Id::new(id));
            self.element.as_widget_mut().operate(
                tree,
                Layout::new(&self.layout),
                &self.renderer,
                &mut op,
            );
        }
    }

    fn click(window: &mut Window, tree: &mut Tree) -> Vec<Msg> {
        let at = mouse::Cursor::Available(Point::new(100.0, 100.0));
        let mut got = window.send(
            tree,
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            at,
        );
        got.extend(window.send(
            tree,
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
            at,
        ));
        got
    }

    fn key(window: &mut Window, tree: &mut Tree, c: &str) -> Vec<Msg> {
        window.send(
            tree,
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: keyboard::Key::Character(c.into()),
                modified_key: keyboard::Key::Character(c.into()),
                physical_key: keyboard::key::Physical::Unidentified(
                    keyboard::key::NativeCode::Unidentified,
                ),
                location: keyboard::Location::Standard,
                modifiers: keyboard::Modifiers::default(),
                text: Some(c.into()),
                repeat: false,
            }),
            mouse::Cursor::Unavailable,
        )
    }

    fn field_focused(tree: &Tree) -> bool {
        // The column's second child is the field.
        tree.children[0].children[1]
            .state
            .downcast_ref::<text_input::State<Paragraph>>()
            .is_focused()
    }

    #[test]
    fn nothing_under_the_lock_takes_clicks_or_keys() {
        let mut tree = Tree::empty();
        // Open: the vault takes the click and the key.
        let mut open = Window::new(Cover::new(vault(), None).into(), &mut tree);
        assert_eq!(click(&mut open, &mut tree), vec![Msg::Vault]);
        open.focus(&mut tree, FIELD);
        assert!(field_focused(&tree));
        assert_eq!(
            key(&mut open, &mut tree, "1"),
            vec![Msg::Typed("0.51".into())]
        );

        // Locked: the same click and key reach only the lock.
        let mut locked = Window::new(Cover::new(vault(), Some(lock())).into(), &mut tree);
        assert_eq!(click(&mut locked, &mut tree), vec![Msg::Lock]);
        assert!(key(&mut locked, &mut tree, "1").is_empty());
        // A focus move reaches the lock only: the vault's field keeps its
        // focus for when the lock goes.
        locked.focus(&mut tree, "elsewhere");
        assert!(field_focused(&tree));
    }

    #[test]
    fn the_vaults_state_is_kept_under_the_lock() {
        let mut tree = Tree::empty();
        let mut open = Window::new(Cover::new(vault(), None).into(), &mut tree);
        open.focus(&mut tree, FIELD);
        assert!(field_focused(&tree));

        // The lock comes and goes: the vault's widgets are the same ones,
        // its field still focused, its typing carrying on.
        let _locked = Window::new(Cover::new(vault(), Some(lock())).into(), &mut tree);
        assert_eq!(tree.children.len(), 2);
        assert!(field_focused(&tree));
        let mut again = Window::new(Cover::new(vault(), None).into(), &mut tree);
        assert_eq!(tree.children.len(), 1);
        assert!(field_focused(&tree));
        assert_eq!(
            key(&mut again, &mut tree, "2"),
            vec![Msg::Typed("0.52".into())]
        );
    }
}
