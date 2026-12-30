//! Talia: the tick a pen draws on the Sent page (decided 2026-12-30), the
//! iPhone app's "sketch and ink": a pen dot appears at the far end of the
//! tick, sketches it faintly backwards, turns at its start, inks it in the one
//! green over its own sketch, and lifts off. Then the page's words settle in,
//! and after them its cards ([`WORDS`], [`CARDS`]).
//!
//! The clock is the page's [`Scene`]; the mark asks for its own next frame
//! only while that runs. With motion off the tick is simply there.
//!
//! ```ignore
//! let scene = Scene::begin(pen_mark::LASTS); // kept by the page
//! pen_mark::tick(scene)
//! motion::settle(scene, pen_mark::WORDS, title)
//! ```
use iced::{
    mouse,
    widget::canvas::{self, Canvas, Frame, LineCap, LineJoin, Path, Stroke},
    window, Point, Rectangle, Renderer, Size, Vector,
};
use iced_core::time::Duration;

use crate::{
    motion::{ease_in_out, ease_out, Scene, Track},
    theme::Theme,
    widget::Element,
};

// The iPhone app's timeline, in milliseconds.
const PEN_IN: Track = Track::new(0.0, 150.0);
const SKETCH: Track = Track::new(150.0, 650.0);
const INK: Track = Track::new(650.0, 1100.0);
const PEN_OUT: Track = Track::new(1100.0, 1250.0);
/// When the page's title and amount settle in.
pub const WORDS: Track = Track::new(1000.0, 1300.0);
/// When its cards, its sentence and its button do.
pub const CARDS: Track = Track::new(1150.0, 1450.0);
/// The whole of it.
pub const LASTS: Duration = Duration::from_millis(1450);

/// The tick on the iPhone's grid of 100, from its short end to its long one.
const TICK: [Point; 3] = [
    Point::new(22.0, 52.0),
    Point::new(42.0, 72.0),
    Point::new(80.0, 30.0),
];
/// The part of the grid it is drawn on: the tick with room for the pen.
const FROM: Vector = Vector::new(14.0, 22.0);
const GRID: Size = Size::new(74.0, 58.0);
const INK_WIDTH: f32 = 6.0;
const SKETCH_WIDTH: f32 = 1.0;
/// The pen's dot: the iPhone's 14 over a grid of 220.
const PEN_RADIUS: f32 = 7.0 / 220.0 * 100.0;
/// How large one step of the grid is on the page.
const SCALE: f32 = 1.28;

/// The tick, drawn by the pen while `scene` plays.
pub fn tick<'a, M: 'a>(scene: Scene) -> Element<'a, M> {
    Canvas::<Mark, M, Theme, Renderer>::new(Mark { scene })
        .width((GRID.width * SCALE).round())
        .height((GRID.height * SCALE).round())
        .into()
}

struct Mark {
    scene: Scene,
}

/// What of the tick is there at one moment.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Drawn {
    /// The share of the tick sketched, from its long end.
    sketch: f32,
    /// The share inked, from its short end.
    ink: f32,
    /// Where the pen stands, as a share from the short end, and its size.
    pen: Option<(f32, f32)>,
}

impl Drawn {
    const DONE: Self = Self {
        sketch: 0.0,
        ink: 1.0,
        pen: None,
    };

    fn at(ms: Option<f32>) -> Self {
        let Some(ms) = ms else {
            return Self::DONE;
        };
        let sketch = ease_in_out(SKETCH.moment(ms));
        let ink = ease_out(INK.moment(ms));
        let size = ease_out(PEN_IN.moment(ms)) * (1.0 - ease_out(PEN_OUT.moment(ms)));
        // Back along the sketch, then forward again with the ink.
        let place = if ink > 0.0 { ink } else { 1.0 - sketch };
        Self {
            sketch,
            ink,
            pen: (size > 0.0).then_some((place, size)),
        }
    }
}

/// The first `share` of the line through `points`, and where it ends.
pub(super) fn part(points: &[Point], share: f32) -> Vec<Point> {
    let lengths: Vec<f32> = points.windows(2).map(|p| p[0].distance(p[1])).collect();
    let mut left = lengths.iter().sum::<f32>() * share.clamp(0.0, 1.0);
    let mut line = vec![points[0]];
    for (ends, length) in points.windows(2).zip(lengths) {
        let along = (left / length).min(1.0);
        line.push(ends[0] + (ends[1] - ends[0]) * along);
        left -= length;
        if left <= 0.0 {
            break;
        }
    }
    line
}

fn end_of(points: &[Point], share: f32) -> Point {
    *part(points, share)
        .last()
        .expect("a line has its first point")
}

pub(super) fn path(line: &[Point]) -> Path {
    Path::new(|path| {
        path.move_to(line[0]);
        for point in &line[1..] {
            path.line_to(*point);
        }
    })
}

impl<M> canvas::Program<M, Theme, Renderer> for Mark {
    type State = ();

    fn update(
        &self,
        _state: &mut Self::State,
        event: &canvas::Event,
        _bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Option<canvas::Action<M>> {
        let frame = matches!(
            event,
            canvas::Event::Window(window::Event::RedrawRequested(_))
        );
        (frame && self.scene.runs()).then(canvas::Action::request_redraw)
    }

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let drawn = Drawn::at(self.scene.at());
        let mut frame = Frame::new(renderer, bounds.size());
        frame.scale(SCALE);
        frame.translate(FROM * -1.0);
        let text = &theme.colors.text;
        let stroke = |color, width: f32| Stroke {
            // A stroke's width is in pixels of the page, not of the grid.
            width: width * SCALE,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default().with_color(color)
        };
        if drawn.sketch > 0.0 {
            let back: Vec<Point> = TICK.iter().rev().copied().collect();
            frame.stroke(
                &path(&part(&back, drawn.sketch)),
                stroke(text.muted, SKETCH_WIDTH),
            );
        }
        if drawn.ink > 0.0 {
            frame.stroke(
                &path(&part(&TICK, drawn.ink)),
                stroke(text.success, INK_WIDTH),
            );
        }
        if let Some((place, size)) = drawn.pen {
            frame.fill(
                &Path::circle(end_of(&TICK, place), PEN_RADIUS * size),
                text.primary,
            );
        }
        vec![frame.into_geometry()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn at_rest_the_whole_tick_is_there_and_no_pen() {
        assert_eq!(Drawn::at(None), Drawn::DONE);
        let whole = part(&TICK, Drawn::DONE.ink);
        assert_eq!(whole.len(), TICK.len());
        for (drawn, point) in whole.iter().zip(TICK) {
            assert!(drawn.distance(point) < 0.01);
        }
    }

    #[test]
    fn the_pen_sketches_back_then_inks_forward_and_lifts_off() {
        let start = Drawn::at(Some(0.0));
        assert_eq!((start.sketch, start.ink, start.pen), (0.0, 0.0, None));
        // It stands at the long end before it sketches.
        let there = Drawn::at(Some(150.0));
        assert_eq!((there.sketch, there.pen), (0.0, Some((1.0, 1.0))));
        // Sketched to the short end, nothing inked yet.
        let turned = Drawn::at(Some(650.0));
        assert_eq!((turned.sketch, turned.ink), (1.0, 0.0));
        assert_eq!(turned.pen, Some((0.0, 1.0)));
        // Inked back to the long end, the pen still there; then it is gone.
        let inked = Drawn::at(Some(1100.0));
        assert_eq!((inked.ink, inked.pen), (1.0, Some((1.0, 1.0))));
        assert_eq!(Drawn::at(Some(1250.0)).pen, None);
    }

    #[test]
    fn the_pen_never_jumps() {
        let mut last = Drawn::at(Some(150.0)).pen.unwrap().0;
        for ms in 151..1250 {
            let (place, _) = Drawn::at(Some(ms as f32)).pen.unwrap();
            assert!((0.0..=1.0).contains(&place));
            assert!((place - last).abs() < 0.02, "at {ms}: {last} to {place}");
            last = place;
        }
    }

    #[test]
    fn a_part_of_the_line_ends_on_the_line() {
        assert_eq!(part(&TICK, 0.0), vec![TICK[0], TICK[0]]);
        // The corner is a third of the way.
        let corner = 28.284 / 84.923;
        assert!(end_of(&TICK, corner).distance(TICK[1]) < 0.05);
        assert_eq!(part(&TICK, 0.9).len(), 3);
        assert_eq!(part(&TICK, 0.2).len(), 2);
    }

    #[test]
    fn the_mark_has_room_for_the_pen_everywhere() {
        for step in 0..=100 {
            let at = end_of(&TICK, step as f32 / 100.0) - FROM;
            let reach = PEN_RADIUS.max(INK_WIDTH / 2.0);
            assert!(at.x >= reach && at.x <= GRID.width - reach);
            assert!(at.y >= reach && at.y <= GRID.height - reach);
        }
    }

    #[test]
    fn everything_rests_when_the_scene_ends() {
        assert_eq!(CARDS.to, LASTS.as_millis() as f32);
        const { assert!(WORDS.to <= CARDS.to && PEN_OUT.to <= CARDS.to) };
    }
}
