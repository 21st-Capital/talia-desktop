use std::{
    f32::consts::{FRAC_PI_2, TAU},
    time::Duration,
};

use iced::{
    alignment::Horizontal,
    mouse,
    widget::{
        canvas::{self, path::Arc, Canvas, LineCap, Path, Stroke},
        column, Space, Stack,
    },
    Alignment, Length, Point, Radians, Rectangle,
};

use crate::{
    component::text,
    image,
    spacing::VSpacing,
    theme::{self, Theme},
    widget::{Container, Element, ProgressBar, Renderer, SpaceExt},
};

pub const CONTENT_WIDTH: f32 = 800.0;

/// Vertically centers `content`, the footer below it does not move it.
pub fn centered<'a, M: Clone + 'a>(
    content: impl Into<Element<'a, M>>,
    footer: Option<Element<'a, M>>,
) -> Element<'a, M> {
    let content = column![
        Space::fill_height(),
        content.into(),
        column![footer].height(Length::Fill),
    ]
    .spacing(VSpacing::XL)
    .width(Length::Fill)
    .max_width(CONTENT_WIDTH);

    Container::new(content)
        .center_x(Length::Fill)
        .height(Length::Fill)
        .padding(50)
        .into()
}

/// `value` ranges from 0.0 to 1.0.
pub fn progress<'a, M: Clone + 'a>(
    label: String,
    value: f32,
    footer: Option<Element<'a, M>>,
) -> Element<'a, M> {
    let bar = column![
        text::new::caption(label),
        ProgressBar::new(0.0..=1.0, value).length(Length::Fill)
    ]
    .spacing(VSpacing::M);

    centered(bar, footer)
}

// Talia: the page shown while a vault opens, in the vault lock's family
// (decided 2026-12-02): calm and centred, the Talia mark in a thin ring, the
// vault's name, one small line under it. While the vault opens a quarter of
// the ring turns at one steady pace; it claims no progress. When the vault
// could not open the ring stands still and empty and the line is red.

/// The ring around the mark.
const RING: f32 = 104.0;
const RING_STROKE: f32 = 2.5;
/// The mark, as on the lock page.
const MARK: f32 = 56.0;
/// The column under the vault's name, as on the lock page.
const WIDTH: f32 = 340.0;
/// The lock page's top bar, kept above and below so the middle stands where
/// the lock's does.
const BAR: f32 = 44.0;
/// One whole turn of the arc: slow and calm.
pub const TURN: Duration = Duration::from_millis(2_000);

/// Where the turning arc stands `elapsed` into the opening, 0 to 1 of a
/// turn. The same pace all the way round: nothing speeds up, slows down or
/// settles.
pub fn turn(elapsed: Duration) -> f32 {
    (elapsed.as_secs_f64() / TURN.as_secs_f64()).fract() as f32
}

/// Where the opening of a vault stands.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Opening {
    /// The vault is opening: a quarter of the ring turns. Where it stands,
    /// 0 to 1 of a turn ([`turn`]).
    Turning(f32),
    /// The vault waits on something that shows its own progress under the
    /// line: the ring stands still and empty.
    Waiting,
    /// The vault could not be opened: the ring stands still and empty and
    /// the line is red.
    Failed,
}

/// The page: the mark in its ring, the vault's `name`, `line` under it, then
/// `below` (the failure's buttons, or a progress of its own). `notice`
/// stands at the top, the full width of the page.
pub fn opening<'a, M: 'static>(
    name: String,
    line: String,
    state: Opening,
    below: Option<Element<'a, M>>,
    notice: Option<Element<'a, M>>,
) -> Element<'a, M> {
    let ring = Canvas::<RingArc, M, Theme, Renderer>::new(RingArc {
        turn: match state {
            Opening::Turning(turn) => Some(turn),
            Opening::Waiting | Opening::Failed => None,
        },
    })
    .width(RING)
    .height(RING);
    let mark = Stack::new().push(ring).push(
        Container::new(image::liana_green_logo().width(MARK).height(MARK))
            .center_x(RING)
            .center_y(RING),
    );
    let line =
        text::new::caption(line)
            .align_x(Horizontal::Center)
            .style(if state == Opening::Failed {
                theme::text::error
            } else {
                theme::text::secondary
            });
    let head = column![
        mark,
        Space::with_height(VSpacing::M),
        text::new::d2(name).style(theme::text::hero),
        Container::new(line).max_width(WIDTH),
    ]
    .spacing(VSpacing::XS)
    .align_x(Alignment::Center);

    let middle = column![head, below]
        .spacing(VSpacing::XXXL)
        .align_x(Alignment::Center);
    let top: Element<'a, M> = notice.unwrap_or_else(|| Space::with_height(BAR).into());

    Container::new(column![
        top,
        Container::new(middle)
            .center_x(Length::Fill)
            .center_y(Length::Fill),
        Space::with_height(BAR),
    ])
    .width(Length::Fill)
    .height(Length::Fill)
    .style(theme::container::background)
    .into()
}

/// The ring around the mark: a faint full circle, and a quarter of it in the
/// app's green standing at `turn`. `None`: the faint circle alone.
#[derive(Debug, Clone, Copy)]
struct RingArc {
    turn: Option<f32>,
}

impl<Message> canvas::Program<Message, Theme, Renderer> for RingArc {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let center = Point::new(bounds.width / 2.0, bounds.height / 2.0);
        let radius = (bounds.width - RING_STROKE) / 2.0 - 1.0;
        frame.stroke(
            &Path::circle(center, radius),
            Stroke::default()
                .with_color(theme.colors.spinner.track)
                .with_width(RING_STROKE),
        );
        if let Some(turn) = self.turn {
            // From twelve o'clock, clockwise.
            let start = turn * TAU - FRAC_PI_2;
            let arc = Path::new(|b| {
                b.arc(Arc {
                    center,
                    radius,
                    start_angle: Radians(start),
                    end_angle: Radians(start + FRAC_PI_2),
                });
            });
            frame.stroke(
                &arc,
                Stroke::default()
                    .with_color(theme.colors.spinner.arc)
                    .with_width(RING_STROKE)
                    .with_line_cap(LineCap::Round),
            );
        }
        vec![frame.into_geometry()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The arc turns at one steady pace: a quarter of a turn in a quarter of
    /// the time, wherever it stands, and round again after a whole turn.
    #[test]
    fn the_arc_turns_at_one_steady_pace() {
        let at = |ms: u64| turn(Duration::from_millis(ms));
        let whole = TURN.as_millis() as u64;
        assert_eq!(at(0), 0.0);
        assert!((at(whole / 4) - 0.25).abs() < 1e-4);
        assert!((at(whole / 2) - 0.5).abs() < 1e-4);
        assert!(at(whole) < 1e-4);
        // An opening that takes long still turns at the same pace.
        assert!((at(37 * whole + whole / 4) - 0.25).abs() < 1e-4);
        let step = whole / 40;
        for i in 0..39 {
            let moved = at((i + 1) * step) - at(i * step);
            assert!((moved - 1.0 / 40.0).abs() < 1e-4, "{i}: {moved}");
        }
        for ms in (0..10 * whole).step_by(7) {
            assert!((0.0..1.0).contains(&at(ms)), "{ms}");
        }
    }
}
