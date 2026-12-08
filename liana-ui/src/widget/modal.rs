/// modal widget from https://github.com/iced-rs/iced/blob/master/examples/modal/
use iced::advanced::layout::{self, Layout};
use iced::advanced::overlay;
use iced::advanced::renderer;
use iced::advanced::widget::{self, Tree, Widget};
use iced::advanced::{self, Clipboard, Shell};
use iced::alignment::Alignment;
use iced::mouse;
use iced::{window, Color, Element, Event, Length, Point, Rectangle, Size, Vector};
use iced_core::time::Instant;

use crate::motion;

/// Talia: the dim a theme lays behind a dialog, dark in Light and Dark alike
/// (decided 2026-12-01).
pub trait Scrim {
    fn scrim(&self) -> Color;

    /// Talia: this theme drawing everything at `opacity`, for a panel that
    /// fades in (decided 2026-12-01).
    fn faded(&self, opacity: f32) -> Self;
}

impl Scrim for crate::theme::Theme {
    fn scrim(&self) -> Color {
        self.colors.glass.scrim
    }

    fn faded(&self, opacity: f32) -> Self {
        crate::theme::Theme::faded(self, opacity)
    }
}

/// Talia: when the dialog was first seen open, so it can fade in (see
/// `motion`, decided 2026-12-01). `None` while there is none.
#[derive(Debug, Default)]
struct Opening {
    opened: Option<Instant>,
}

/// A widget that centers a modal element over some base element
pub struct Modal<'a, Message, Theme, Renderer> {
    base: Element<'a, Message, Theme, Renderer>,
    modal: Option<Element<'a, Message, Theme, Renderer>>,
    on_blur: Option<Message>,
    /// The theme's scrim unless set.
    backdrop: Option<Color>,
}

impl<'a, Message, Theme, Renderer> Modal<'a, Message, Theme, Renderer> {
    /// Returns a new [`Modal`]
    pub fn new(
        base: impl Into<Element<'a, Message, Theme, Renderer>>,
        modal: impl Into<Element<'a, Message, Theme, Renderer>>,
    ) -> Self {
        Self::with_optional(base, Some(modal))
    }

    /// Returns a new [`Modal`] with an optional modal element.
    pub fn with_optional(
        base: impl Into<Element<'a, Message, Theme, Renderer>>,
        modal: Option<impl Into<Element<'a, Message, Theme, Renderer>>>,
    ) -> Self {
        Self {
            base: base.into(),
            modal: modal.map(Into::into),
            on_blur: None,
            backdrop: None,
        }
    }

    /// Sets the message that will be produced when the background
    /// of the [`Modal`] is pressed
    pub fn on_blur(self, on_blur: Option<Message>) -> Self {
        Self { on_blur, ..self }
    }

    /// Sets the color used to dim the base element behind the modal.
    pub fn backdrop(self, backdrop: Color) -> Self {
        Self {
            backdrop: Some(backdrop),
            ..self
        }
    }
}

impl<Message, Theme, Renderer> Widget<Message, Theme, Renderer>
    for Modal<'_, Message, Theme, Renderer>
where
    Renderer: advanced::Renderer,
    Message: Clone,
    Theme: Scrim,
{
    fn tag(&self) -> widget::tree::Tag {
        widget::tree::Tag::of::<Opening>()
    }

    fn state(&self) -> widget::tree::State {
        widget::tree::State::new(Opening::default())
    }

    fn children(&self) -> Vec<Tree> {
        let mut children = vec![Tree::new(&self.base)];
        if let Some(modal) = &self.modal {
            children.push(Tree::new(modal));
        }
        children
    }

    fn diff(&self, tree: &mut Tree) {
        if let Some(modal) = &self.modal {
            tree.diff_children(&[&self.base, modal]);
        } else {
            tree.diff_children(&[&self.base]);
        }
    }

    fn size(&self) -> Size<Length> {
        self.base.as_widget().size()
    }

    fn layout(
        &mut self,
        tree: &mut widget::Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.base
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn update(
        &mut self,
        state: &mut widget::Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        // Talia: the dialog fades in from the first frame it is seen on, and
        // tells the stage it is there, so its dim can lift when it closes
        // (decided 2026-12-01).
        if matches!(event, Event::Window(window::Event::RedrawRequested(_))) {
            let opening = state.state.downcast_mut::<Opening>();
            if self.modal.is_some() {
                let opened = *opening.opened.get_or_insert_with(Instant::now);
                let frame = motion::dialog_frame(Some(opened));
                if frame.is_some() && !motion::pinned() {
                    shell.request_redraw();
                }
                motion::dialog_seen(
                    layout.bounds(),
                    self.backdrop,
                    frame.map_or(1.0, |frame| frame.opacity),
                );
            } else {
                opening.opened = None;
            }
        }
        self.base.as_widget_mut().update(
            &mut state.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        )
    }

    fn draw(
        &self,
        state: &widget::Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.base.as_widget().draw(
            &state.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn overlay<'b>(
        &'b mut self,
        state: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        // Talia: in a picture of the closing the dialog is already gone.
        let modal = self.modal.as_mut().filter(|_| !motion::closing_held());
        if let Some(modal) = modal {
            let opened = state.state.downcast_ref::<Opening>().opened;
            Some(overlay::Element::new(Box::new(Overlay {
                arriving: motion::dialog_frame(opened),
                position: layout.position() + translation,
                content: modal,
                tree: &mut state.children[1],
                size: layout.bounds().size(),
                on_blur: self.on_blur.clone(),
                backdrop: self.backdrop,
            })))
        } else {
            self.base.as_widget_mut().overlay(
                &mut state.children[0],
                layout,
                renderer,
                viewport,
                translation,
            )
        }
    }

    fn mouse_interaction(
        &self,
        state: &widget::Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.base.as_widget().mouse_interaction(
            &state.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn operate(
        &mut self,
        state: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn widget::Operation,
    ) {
        self.base
            .as_widget_mut()
            .operate(&mut state.children[0], layout, renderer, operation);
    }
}

struct Overlay<'a, 'b, Message, Theme, Renderer> {
    position: Point,
    content: &'b mut Element<'a, Message, Theme, Renderer>,
    tree: &'b mut Tree,
    size: Size,
    on_blur: Option<Message>,
    backdrop: Option<Color>,
    /// Talia: the frame of the dialog's fade-in; `None` at rest.
    arriving: Option<motion::Frame>,
}

impl<Message, Theme, Renderer> overlay::Overlay<Message, Theme, Renderer>
    for Overlay<'_, '_, Message, Theme, Renderer>
where
    Renderer: advanced::Renderer,
    Message: Clone,
    Theme: Scrim,
{
    fn layout(&mut self, renderer: &Renderer, _bounds: Size) -> layout::Node {
        let limits = layout::Limits::new(Size::ZERO, self.size)
            .width(Length::Fill)
            .height(Length::Fill);

        let child = self
            .content
            .as_widget_mut()
            .layout(self.tree, renderer, &limits)
            .align(Alignment::Center, Alignment::Center, limits.max());

        layout::Node::with_children(self.size, vec![child]).move_to(self.position)
    }

    fn update(
        &mut self,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
    ) {
        let content_bounds = layout.children().next().unwrap().bounds();

        // The modal must swallow every mouse press over its bounds so clicks never
        // fall through to the base view behind it. This mirrors iced's `opaque` widget.
        let is_mouse_press = matches!(event, Event::Mouse(mouse::Event::ButtonPressed(_)));

        if let Some(message) = self.on_blur.as_ref() {
            if let Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) = event {
                // Talia: a click outside the dialog, where the pointer is
                // known (decided 2026-12-08). A menu open over the dialog
                // (a field's "Paste", a list's choices) takes the pointer
                // away from it, and a click on that menu closed the dialog.
                let outside = cursor
                    .position()
                    .is_some_and(|position| !content_bounds.contains(position));
                if outside {
                    shell.publish(message.clone());
                    shell.capture_event();
                    return;
                }
            }
        }

        self.content.as_widget_mut().update(
            self.tree,
            event,
            layout.children().next().unwrap(),
            cursor,
            renderer,
            clipboard,
            shell,
            &layout.bounds(),
        );

        if is_mouse_press && cursor.is_over(layout.bounds()) {
            shell.capture_event();
        }
    }

    fn draw(
        &self,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
    ) {
        let backdrop = self.backdrop.unwrap_or_else(|| theme.scrim());

        // Talia: opening, the dim fades in and the panel with it, a few
        // pixels under its place (decided 2026-12-01). At rest the dialog
        // is drawn as it always was, below.
        if let Some(frame) = self.arriving {
            renderer.fill_quad(
                renderer::Quad {
                    bounds: layout.bounds(),
                    ..renderer::Quad::default()
                },
                backdrop.scale_alpha(frame.opacity),
            );
            // Nothing of the panel is there yet on the very first frame.
            if frame.opacity <= 0.0 {
                return;
            }
            let faded = theme.faded(frame.opacity);
            let style = renderer::Style {
                text_color: style.text_color.scale_alpha(frame.opacity),
            };
            renderer.with_layer(layout.bounds(), |renderer| {
                renderer.with_translation(frame.offset, |renderer| {
                    self.content.as_widget().draw(
                        self.tree,
                        renderer,
                        &faded,
                        &style,
                        layout.children().next().unwrap(),
                        cursor,
                        &(layout.bounds() - frame.offset),
                    );
                });
            });
            return;
        }

        renderer.fill_quad(
            renderer::Quad {
                bounds: layout.bounds(),
                ..renderer::Quad::default()
            },
            backdrop,
        );

        self.content.as_widget().draw(
            self.tree,
            renderer,
            theme,
            style,
            layout.children().next().unwrap(),
            cursor,
            &layout.bounds(),
        );
    }

    fn operate(
        &mut self,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn widget::Operation,
    ) {
        self.content.as_widget_mut().operate(
            self.tree,
            layout.children().next().unwrap(),
            renderer,
            operation,
        );
    }

    fn mouse_interaction(
        &self,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        let interaction = self.content.as_widget().mouse_interaction(
            self.tree,
            layout.children().next().unwrap(),
            cursor,
            &layout.bounds(),
            renderer,
        );

        // When the cursor is over the modal (including the dimmed backdrop) but
        // not over an interactive child, report `Idle` rather than `None`. This
        // makes the runtime mark the base view's cursor as unavailable, so
        // buttons behind the modal no longer light up on hover. Mirrors iced's
        // `opaque` widget.
        if interaction == mouse::Interaction::None && cursor.is_over(layout.bounds()) {
            mouse::Interaction::Idle
        } else {
            interaction
        }
    }

    fn overlay<'c>(
        &'c mut self,
        layout: Layout<'c>,
        renderer: &Renderer,
    ) -> Option<overlay::Element<'c, Message, Theme, Renderer>> {
        self.content.as_widget_mut().overlay(
            self.tree,
            layout.children().next().unwrap(),
            renderer,
            &layout.bounds(),
            Vector::ZERO,
        )
    }
}

impl<'a, Message, Theme, Renderer> From<Modal<'a, Message, Theme, Renderer>>
    for Element<'a, Message, Theme, Renderer>
where
    Renderer: 'a + advanced::Renderer,
    Message: 'a + Clone,
    Theme: 'a + Scrim,
{
    fn from(modal: Modal<'a, Message, Theme, Renderer>) -> Self {
        Element::new(modal)
    }
}
