//! Talia: the lock a vault's keys go into, on the "Vault built" page (decided
//! 2026-12-30), the iPhone app's "Keys into the lock": a pen sketches the
//! lock's disc and inks it, glass settles in under the outline, the keyhole is
//! drawn, the vault's keys stand named in a row (the client's first, 21st
//! Capital's last), and one by one each goes into the keyhole while the lock
//! turns a notch for it. A green ring closes with the last notch. One dashed
//! ring round the lock per recovery path.
//!
//! Its clock is the page's [`Scene`], begun with [`Plan::lasts`]; what settles
//! in after it follows [`Plan::words`] and [`Plan::cards`]. With motion off the
//! lock is simply there, closed.
use std::f32::consts::{PI, TAU};

use iced::{
    alignment::Vertical,
    mouse,
    widget::{
        canvas::{self, Canvas, Frame, LineCap, LineDash, LineJoin, Path, Stroke, Text},
        text::Alignment,
    },
    window, Background, Color, Gradient, Length, Point, Rectangle, Renderer, Size, Vector,
};
use iced_core::time::Duration;

use super::{
    pen_mark::{part, path},
    text::{cut_to_width, scale, width},
};
use crate::{
    font,
    motion::{ease_in_out, ease_out, Scene, Track},
    theme::{gloss, Theme},
    widget::Element,
};

// ---------------------------------------------------------------------------
// The clock, in milliseconds: the iPhone app's
// ---------------------------------------------------------------------------

const PEN_IN: Track = Track::new(0.0, 150.0);
const SKETCH: Track = Track::new(150.0, 500.0);
const INK: Track = Track::new(500.0, 800.0);
const PEN_OUT: Track = Track::new(800.0, 950.0);
const APPEAR: Track = Track::new(300.0, 600.0);
const KEYHOLE: Track = Track::new(650.0, 850.0);
const RINGS: Track = Track::new(650.0, 900.0);
/// The first key leaves its place.
const KEYS_FROM: f32 = 820.0;
/// A key's way into the keyhole, the lock's turn for it, and the time from
/// one key to the next.
const TRAVEL: f32 = 640.0;
const NOTCH: f32 = 360.0;
const BEAT: f32 = 500.0;
/// The turn begins over the last fifth of the key's way.
const NOTCH_LEAD: f32 = 0.2;
/// More keys than this share its time, so the page never drags.
const UNHURRIED_KEYS: usize = 3;
/// The green ring closes with the last notch.
const GREEN: f32 = 300.0;
/// The lock's turn for one key.
const NOTCH_DEGREES: f32 = 40.0;

#[derive(Debug, Clone, Copy, PartialEq)]
struct Flight {
    way: Track,
    turn: Track,
}

/// When everything of the page happens, for a vault with so many keys.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    flights: Vec<Flight>,
    /// The last notch comes to rest.
    click: f32,
}

impl Plan {
    pub fn of(keys: usize) -> Self {
        let keys = keys.max(1);
        let pace = if keys <= UNHURRIED_KEYS {
            1.0
        } else {
            (UNHURRIED_KEYS - 1) as f32 / (keys - 1) as f32
        };
        let flights: Vec<Flight> = (0..keys)
            .map(|key| {
                let start = KEYS_FROM + key as f32 * BEAT * pace;
                let arrive = start + TRAVEL * pace;
                let turn = arrive - NOTCH_LEAD * TRAVEL * pace;
                Flight {
                    way: Track::new(start, arrive),
                    turn: Track::new(turn, turn + NOTCH * pace),
                }
            })
            .collect();
        let click = flights[keys - 1].turn.to;
        Self { flights, click }
    }

    /// When the page's title and the vault's name settle in.
    pub fn words(&self) -> Track {
        Track::new(self.click, self.click + 300.0)
    }

    /// When its card, its sentence and its button do.
    pub fn cards(&self) -> Track {
        Track::new(self.click + 150.0, self.click + 450.0)
    }

    /// The whole of it.
    pub fn lasts(&self) -> Duration {
        Duration::from_millis(self.cards().to.round() as u64)
    }

    fn green(&self) -> Track {
        Track::new(self.click - GREEN, self.click)
    }

    /// How far the lock has turned, in radians.
    fn turn(&self, ms: f32) -> f32 {
        let notches: f32 = self
            .flights
            .iter()
            .map(|flight| ease_in_out(flight.turn.moment(ms)))
            .sum();
        (notches * NOTCH_DEGREES).to_radians()
    }
}

// ---------------------------------------------------------------------------
// The drawing, on the iPhone's grid of 100
// ---------------------------------------------------------------------------

/// The iPhone's size of the lock's box: its other sizes are given for it.
pub const SIZE: f32 = 220.0;
const DISC: f32 = 30.0;
const INK_WIDTH: f32 = 2.4;
const SKETCH_WIDTH: f32 = 1.0;
const GREEN_WIDTH: f32 = 5.0;
const RING_WIDTH: f32 = 0.8;
/// The first ring stands this far out, the last at most [`RING_LAST`].
const RING_FIRST: f32 = DISC + 7.0;
const RING_STEP: f32 = 5.0;
const RING_LAST: f32 = 49.0;
/// A ring's dash and the gap after it.
const DASH: f32 = 2.0;
const DASH_GAP: f32 = 2.6;
/// The keyhole: its round eye, and the wedge under it.
const EYE: Point = Point::new(50.0, 44.0);
const EYE_RADIUS: f32 = 5.5;
const WEDGE: [Point; 4] = [
    Point::new(47.2, 48.6),
    Point::new(44.5, 61.0),
    Point::new(55.5, 61.0),
    Point::new(52.8, 48.6),
];
const MIDDLE: Point = Point::new(50.0, 50.0);
/// The glass grows into its place from this share of its size.
const GLASS_FROM: f32 = 0.92;

// In pixels of a lock of `SIZE`.
const PEN_RADIUS: f32 = 7.0;
const KEY: f32 = 30.0;
/// The row of keys stands this far under the lock's middle.
const ROW: f32 = 150.0;
const KEY_SPACING: f32 = 104.0;
const NAME_WIDTH: f32 = 120.0;
/// A name starts this far under its key's top.
const NAME_TOP: f32 = 34.0;
/// The least room between two names, and the narrowest name worth reading.
const NAME_SPACING: f32 = 8.0;
const NAME_MIN: f32 = 44.0;
/// A name's type never gets smaller than this share of a caption.
const NAME_MIN_SCALE: f32 = 10.0 / 12.0;
/// How small a key is as it enters the keyhole.
const KEY_AT_LOCK: f32 = 0.3;

/// The radius of each recovery path's ring: five apart, closer when more than
/// fit.
fn rings(paths: usize) -> Vec<f32> {
    let step = match paths {
        0 | 1 => 0.0,
        _ => RING_STEP.min((RING_LAST - RING_FIRST) / (paths - 1) as f32),
    };
    (0..paths)
        .map(|path| RING_FIRST + step * path as f32)
        .collect()
}

/// A ring's dash and gap, stretched so a whole number of them goes round.
fn dashes(radius: f32) -> [f32; 2] {
    let around = TAU * radius;
    let count = (around / (DASH + DASH_GAP)).round().max(1.0);
    let stretch = around / count / (DASH + DASH_GAP);
    [DASH * stretch, DASH_GAP * stretch]
}

/// The row of keys under a lock of `size`, on a page `room` wide.
#[derive(Debug, Clone, PartialEq)]
struct Row {
    /// Each key's place, from the middle.
    places: Vec<f32>,
    /// The room each name has; `None` when there is none for names.
    name: Option<f32>,
    name_scale: f32,
}

impl Row {
    fn of(keys: usize, room: f32, size: f32) -> Self {
        let scale = size / SIZE;
        let name_scale = scale.max(NAME_MIN_SCALE);
        let widest = NAME_WIDTH * scale;
        let between = keys.saturating_sub(1).max(1) as f32;
        let places = |spacing: f32| {
            (0..keys)
                .map(|key| (key as f32 - (keys as f32 - 1.0) / 2.0) * spacing)
                .collect()
        };
        if keys <= 1 {
            return Self {
                places: places(0.0),
                name: Some(widest.min(room)),
                name_scale,
            };
        }
        let spacing = (KEY_SPACING * scale).min((room - widest) / between);
        let name = widest.min(spacing - NAME_SPACING * name_scale);
        if name >= NAME_MIN * name_scale {
            return Self {
                places: places(spacing),
                name: Some(name),
                name_scale,
            };
        }
        // Too many to name: the keys alone.
        let spacing = (KEY_SPACING * scale)
            .min((room - KEY * scale) / between)
            .max(0.0);
        Self {
            places: places(spacing),
            name: None,
            name_scale,
        }
    }
}

/// The lock of one vault.
#[derive(Debug, Clone, PartialEq)]
pub struct Lock {
    /// The everyday keys by name: the client's first, 21st Capital's last.
    pub keys: Vec<String>,
    /// How many recovery paths the vault has.
    pub recovery_paths: usize,
    /// How large its box is, at most [`SIZE`].
    pub size: f32,
}

/// The lock, at the top of the room it is given and in its middle. The keys
/// stand under it before they go in, so lay it over the whole column
/// (`iced::widget::stack`) and leave its box free there: the words under it
/// settle in once the keys are gone.
pub fn lock<'a, M: 'a>(scene: Scene, lock: Lock) -> Element<'a, M> {
    let plan = Plan::of(lock.keys.len());
    Canvas::<Mark, M, Theme, Renderer>::new(Mark { scene, plan, lock })
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

struct Mark {
    scene: Scene,
    plan: Plan,
    lock: Lock,
}

fn seen(color: Color, opacity: f32) -> Color {
    color.scale_alpha(opacity)
}

fn between(from: f32, to: f32, moment: f32) -> f32 {
    from + (to - from) * moment
}

/// `share` of a circle from its top, clockwise, or the other way round.
fn arc(middle: Point, radius: f32, from: f32, share: f32, clockwise: bool) -> Path {
    let sweep = if clockwise { TAU } else { -TAU } * share.min(1.0);
    Path::new(|path| {
        path.arc(canvas::path::Arc {
            center: middle,
            radius,
            start_angle: iced::Radians(from),
            end_angle: iced::Radians(from + sweep),
        });
    })
}

const TOP: f32 = -PI / 2.0;

fn turned(point: Point, around: Point, angle: f32) -> Point {
    let from = point - around;
    let (sin, cos) = angle.sin_cos();
    around + Vector::new(from.x * cos - from.y * sin, from.x * sin + from.y * cos)
}

impl Mark {
    /// Everything of the lock, `ms` into the scene.
    fn draw_at(&self, frame: &mut Frame, theme: &Theme, ms: f32) {
        let size = self.lock.size;
        let unit = size / 100.0;
        let scale = size / SIZE;
        let room = frame.width();
        let middle = Point::new(room / 2.0, size / 2.0);
        let text = &theme.colors.text;
        let stroke = |color: Color, width: f32| Stroke {
            width: width * unit,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default().with_color(color)
        };
        let disc = DISC * unit;

        // The recovery paths.
        let shown = ease_out(RINGS.moment(ms));
        if shown > 0.0 {
            for radius in rings(self.lock.recovery_paths) {
                let segments = dashes(radius).map(|length| length * unit);
                frame.stroke(
                    &Path::circle(middle, radius * unit),
                    Stroke {
                        line_cap: LineCap::Butt,
                        line_dash: LineDash {
                            segments: &segments,
                            offset: 0,
                        },
                        ..stroke(seen(text.secondary, shown), RING_WIDTH)
                    },
                );
            }
        }

        // The glass, under the outline as it is inked.
        let ink = ease_out(INK.moment(ms));
        if ink > 0.0 {
            let radius = disc * between(GLASS_FROM, 1.0, ink);
            let bounds = Rectangle::new(
                Point::new(middle.x - radius, middle.y - radius),
                Size::new(2.0 * radius, 2.0 * radius),
            );
            let ground = theme.colors.cards.simple.background;
            let glass = gloss::fill(theme, ground, gloss::BUTTON);
            frame.fill(&Path::circle(middle, radius), laid_on(glass, bounds, ink));
        }

        // The outline: sketched faintly backwards, then inked.
        let sketch = ease_in_out(SKETCH.moment(ms));
        if sketch > 0.0 && ink < 1.0 {
            frame.stroke(
                &arc(middle, disc, TOP, sketch, false),
                stroke(text.muted, SKETCH_WIDTH),
            );
        }
        if ink > 0.0 {
            frame.stroke(
                &arc(middle, disc, TOP, ink, true),
                stroke(text.primary, INK_WIDTH),
            );
        }

        // The keyhole, turning with the lock.
        let keyhole = ease_out(KEYHOLE.moment(ms));
        if keyhole > 0.0 {
            let turn = self.plan.turn(ms);
            let place = |point: Point| {
                let turned = turned(point, MIDDLE, turn) - MIDDLE;
                middle + turned * unit
            };
            let ink = || stroke(text.primary, INK_WIDTH);
            frame.stroke(
                &arc(place(EYE), EYE_RADIUS * unit, TOP + turn, keyhole, true),
                ink(),
            );
            frame.stroke(&path(&part(&WEDGE.map(place), keyhole)), ink());
        }

        // The last notch closes it.
        let green = ease_out(self.plan.green().moment(ms));
        if green > 0.0 {
            frame.stroke(
                &arc(middle, disc, TOP, green, true),
                stroke(text.success, GREEN_WIDTH),
            );
        }

        // The pen, back along the sketch, then forward with the ink.
        let pen = ease_out(PEN_IN.moment(ms)) * (1.0 - ease_out(PEN_OUT.moment(ms)));
        if pen > 0.0 {
            let along = if ink > 0.0 { ink } else { -sketch };
            let at = turned(middle - Vector::new(0.0, disc), middle, along * TAU);
            frame.fill(&Path::circle(at, PEN_RADIUS * scale * pen), text.primary);
        }

        self.draw_keys(frame, theme, ms, middle);
    }

    fn draw_keys(&self, frame: &mut Frame, theme: &Theme, ms: f32, middle: Point) {
        let scale = self.lock.size / SIZE;
        let appear = ease_out(APPEAR.moment(ms));
        if appear <= 0.0 {
            return;
        }
        let row = Row::of(self.lock.keys.len(), frame.width(), self.lock.size);
        let type_size = scale::CAPTION as f32 * row.name_scale;
        for ((flight, place), name) in self
            .plan
            .flights
            .iter()
            .zip(&row.places)
            .zip(&self.lock.keys)
        {
            let way = ease_in_out(flight.way.moment(ms));
            let opacity = appear * (1.0 - ((way - 0.75) / 0.25).clamp(0.0, 1.0));
            if opacity <= 0.0 {
                continue;
            }
            let start = middle + Vector::new(*place, ROW * scale);
            let at = start + (middle - start) * way;
            let size = KEY * scale * between(1.0, KEY_AT_LOCK, way);
            draw_key(frame, at, size, seen(theme.colors.glass.gold, opacity));

            // The name lets go of its key as it sets off.
            let named = opacity * (1.0 - (way / 0.3).clamp(0.0, 1.0));
            if let (Some(room), true) = (row.name, named > 0.0) {
                let measure = |text: &str| width(text, font::REGULAR, type_size);
                let top = at.y - KEY * scale / 2.0 + NAME_TOP * scale;
                frame.fill_text(Text {
                    content: cut_to_width(name, room, &measure),
                    position: Point::new(at.x, top),
                    color: seen(theme.colors.text.secondary, named),
                    size: type_size.into(),
                    font: font::REGULAR,
                    align_x: Alignment::Center,
                    align_y: Vertical::Top,
                    ..Text::default()
                });
            }
        }
    }
}

/// The app's drawn key, `size` large around `at`, from its grid of 24.
fn draw_key(frame: &mut Frame, at: Point, size: f32, color: Color) {
    let unit = size / 24.0;
    let place = |x: f32, y: f32| at + Vector::new((x - 12.0) * unit, (y - 12.0) * unit);
    // One path, so what is half gone shows no crossing.
    let key = Path::new(|path| {
        path.circle(place(8.0, 12.0), 4.5 * unit);
        path.move_to(place(12.5, 12.0));
        path.line_to(place(20.5, 12.0));
        path.line_to(place(20.5, 15.0));
        path.move_to(place(17.0, 12.0));
        path.line_to(place(17.0, 16.0));
    });
    frame.stroke(
        &key,
        Stroke {
            width: 2.4 * unit,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default().with_color(color)
        },
    );
}

/// A widget's fill on a drawn shape that stands in `bounds`.
fn laid_on(fill: Background, bounds: Rectangle, opacity: f32) -> canvas::Fill {
    match fill {
        Background::Color(color) => seen(color, opacity).into(),
        Background::Gradient(Gradient::Linear(linear)) => {
            let (start, end) = linear.angle.to_distance(&bounds);
            linear
                .stops
                .iter()
                .flatten()
                .fold(canvas::gradient::Linear::new(start, end), |fill, stop| {
                    fill.add_stop(stop.offset, seen(stop.color, opacity))
                })
                .into()
        }
    }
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
        let mut frame = Frame::new(renderer, bounds.size());
        let ms = self.scene.at().unwrap_or(f32::INFINITY);
        self.draw_at(&mut frame, theme, ms);
        vec![frame.into_geometry()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_keeps_the_phones_time() {
        // One key, then three: the click, and everything at rest.
        for (keys, click, rest) in [(1, 1692.0, 2142), (3, 2692.0, 3142)] {
            let plan = Plan::of(keys);
            assert_eq!(plan.click, click);
            assert_eq!(plan.lasts(), Duration::from_millis(rest));
        }
        // More keys take no longer.
        for keys in 4..=20 {
            assert!(Plan::of(keys).click <= Plan::of(3).click + 1.0);
        }
    }

    #[test]
    fn a_key_is_in_before_the_lock_has_turned_for_it() {
        for keys in 1..=20 {
            let plan = Plan::of(keys);
            for (key, flight) in plan.flights.iter().enumerate() {
                assert!(flight.way.to < flight.turn.to);
                if let Some(next) = plan.flights.get(key + 1) {
                    assert!(flight.turn.to <= next.turn.from + 0.01);
                }
            }
            assert!(plan.green().from >= 0.0);
        }
    }

    #[test]
    fn the_lock_turns_a_notch_for_each_key_and_stays_there() {
        for keys in 1..=5 {
            let plan = Plan::of(keys);
            assert_eq!(plan.turn(KEYS_FROM), 0.0);
            let turned = plan.turn(plan.click).to_degrees();
            assert!((turned - keys as f32 * NOTCH_DEGREES).abs() < 0.01);
            // At rest it stands where the scene left it.
            assert_eq!(plan.turn(f32::INFINITY), plan.turn(plan.click));
        }
    }

    #[test]
    fn every_ring_stays_in_the_box() {
        assert!(rings(0).is_empty());
        assert_eq!(rings(1), vec![RING_FIRST]);
        for paths in 1..=12 {
            let rings = rings(paths);
            assert_eq!(rings.len(), paths);
            assert!(rings.iter().all(|r| *r > DISC && *r <= RING_LAST + 0.01));
            for radius in rings {
                let [dash, gap] = dashes(radius);
                let round = TAU * radius / (dash + gap);
                assert!((round - round.round()).abs() < 0.01);
            }
        }
    }

    #[test]
    fn names_never_meet_and_stay_on_the_page() {
        for keys in 1..=20 {
            for room in [260.0, 300.0, 360.0, 420.0] {
                for size in [140.0, 170.0, SIZE] {
                    let row = Row::of(keys, room, size);
                    assert_eq!(row.places.len(), keys);
                    let half = row.name.unwrap_or(KEY * size / SIZE) / 2.0;
                    let last = row.places[keys - 1];
                    assert!(last + half <= room / 2.0 + 0.01, "{keys} in {room}");
                    if let (Some(name), Some(second)) = (row.name, row.places.get(1)) {
                        assert!(second - row.places[0] > name);
                    }
                }
            }
        }
    }

    #[test]
    fn three_keys_are_named_in_the_smallest_window() {
        let row = Row::of(3, 340.0, 170.0);
        assert!(row.name.unwrap() > 70.0);
    }
}
