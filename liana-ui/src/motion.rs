//! Talia: how things arrive on screen (decided 2026-12-01).
//!
//! A page, an installer step and a dialog no longer appear within one frame:
//! they fade in over a few pixels of travel, as the iPhone app's screens do.
//! Everything that moves goes through this file, so "faster", "slower" or
//! "further" is one line in the tokens below.
//!
//! The rules every motion here keeps:
//!
//! - **No overshoot.** What arrives has one easing, [`ease_out`], and the pen
//!   that draws a mark sketches with [`ease_in_out`]; both only ever rise from
//!   0 to 1. Nothing is sized by them: only a draw offset, an opacity and how
//!   much of a line is drawn.
//! - **Sharp text.** Offsets are whole pixels and nothing is scaled.
//! - **The last frame is the page as it always was.** At rest a motion widget
//!   draws its content untouched, with no layer, offset or veil around it.
//! - **No stuck frame.** Progress is read from the clock when a frame is
//!   drawn, and frames are asked for only while something moves.
//! - **A change in the middle goes on from where things are** ([`begin`]).
//!
//! How a fade is drawn: the renderer cannot draw a subtree at an opacity.
//! A page stands on a known ground (its panel), so its fade is the ground
//! drawn again over it and thinning out ([`ground`], [`arrive`]): pixel for
//! pixel a fade of everything on the page. A dialog stands on the dimmed
//! page, which cannot be drawn again, so its panel is drawn with every
//! colour of the theme thinned ([`crate::theme::Theme::opacity`]).
//!
//! Motion is off until the app turns it on ([`set_enabled`]): a view built
//! in a test or drawn to a picture is at rest. The app leaves it off when
//! the computer asks for reduced motion.
//!
//! To draw a motion to a picture, [`pin`] holds it at one moment of its run,
//! 0 to 1. So does the environment: TALIA_MOTION_PIN=page:0.5 (or step:,
//! dialog:, close:, scene:; a bare 0.5 holds pages, steps and opening
//! dialogs).
//! Whatever is not held is at rest.

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Mutex, Once};

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{self, tree, Tree, Widget};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Renderer as _, Shell};
use iced::widget::container;
use iced::{window, Border, Color, Event, Length, Rectangle, Size, Vector};
use iced_core::time::{Duration, Instant};

use crate::theme::Theme;
use crate::widget::{Element, Renderer};

// ---------------------------------------------------------------------------
// Tokens
// ---------------------------------------------------------------------------

/// A page's content arriving: menu items, a draft opened from a list, Back.
pub const PAGE: Duration = Duration::from_millis(200);
/// How far under its place a page starts.
pub const PAGE_RISE: f32 = 10.0;

/// An installer step arriving.
pub const STEP: Duration = Duration::from_millis(200);
/// How far to the side of its place a step starts: right of it after Next,
/// left of it after Previous.
pub const STEP_SLIDE: f32 = 12.0;

/// A dialog opening: its panel, and the dim behind it.
pub const DIALOG_IN: Duration = Duration::from_millis(180);
/// How far under its place a dialog's panel starts.
pub const DIALOG_RISE: f32 = 8.0;
/// A dialog closing: the dim lifting. Quicker than the opening.
pub const DIALOG_OUT: Duration = Duration::from_millis(120);

/// How far under its place a part of a [`Scene`] starts.
pub const SETTLE_RISE: f32 = 12.0;

/// The one easing: quick at first, settling into place (the iPhone app's
/// `Easing.out(Easing.cubic)`). It rises from 0 to 1 and never passes 1.
pub fn ease_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// The pen's easing while it sketches: slow, quick, slow (the iPhone app's
/// `Easing.inOut(Easing.cubic)`). It rises from 0 to 1 and never passes 1.
pub fn ease_in_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 {
        4.0 * t.powi(3)
    } else {
        1.0 - (2.0 - 2.0 * t).powi(3) / 2.0
    }
}

// ---------------------------------------------------------------------------
// On, off, held
// ---------------------------------------------------------------------------

static ENABLED: AtomicBool = AtomicBool::new(false);

/// Turns motion on or off for the whole app. Off, everything is at rest.
pub fn set_enabled(enabled: bool) {
    ENABLED.store(enabled, Ordering::Relaxed);
}

fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// What a picture holds still.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Held {
    /// Pages, steps and opening dialogs.
    Arrivals,
    Page,
    Step,
    /// A dialog opening.
    DialogIn,
    /// A dialog closing: every dialog in the view is drawn as just closed.
    DialogOut,
    /// A page's own [`Scene`].
    Scene,
}

impl Held {
    const ALL: [Held; 6] = [
        Held::Arrivals,
        Held::Page,
        Held::Step,
        Held::DialogIn,
        Held::DialogOut,
        Held::Scene,
    ];

    fn holds(self, what: Held) -> bool {
        self == what
            || (self == Held::Arrivals && matches!(what, Held::Page | Held::Step | Held::DialogIn))
    }
}

/// The bits of the pinned moment; `NOT_PINNED` when the clock runs.
static PIN: AtomicU32 = AtomicU32::new(NOT_PINNED);
/// Which motions the pin holds: an index into `Held::ALL`.
static PIN_HOLDS: AtomicU32 = AtomicU32::new(0);
static PIN_FROM_ENV: Once = Once::new();
const NOT_PINNED: u32 = u32::MAX;

/// Holds motions at one moment of their run, 0 to 1, or lets the clock run
/// again. For drawing a motion to a picture: the motions held are drawn at
/// that moment, every other one at rest.
pub fn pin(held: Option<(Held, f32)>) {
    PIN_FROM_ENV.call_once(|| {});
    store_pin(held);
}

fn store_pin(held: Option<(Held, f32)>) {
    match held {
        Some((what, moment)) => {
            let index = Held::ALL.iter().position(|held| *held == what).unwrap_or(0);
            PIN_HOLDS.store(index as u32, Ordering::Relaxed);
            PIN.store(moment.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
        }
        None => PIN.store(NOT_PINNED, Ordering::Relaxed),
    }
}

fn pin_from_env(spec: &str) -> Option<(Held, f32)> {
    let (what, moment) = match spec.split_once(':') {
        Some((what, moment)) => (what, moment),
        None => ("", spec),
    };
    let what = match what {
        "" => Held::Arrivals,
        "page" => Held::Page,
        "step" => Held::Step,
        "dialog" => Held::DialogIn,
        "close" => Held::DialogOut,
        "scene" => Held::Scene,
        _ => return None,
    };
    Some((what, moment.parse().ok()?))
}

/// Whether a picture is being drawn: the clock is not running.
pub fn pinned() -> bool {
    // Talia: read only where the render rig asks for it (its `motion-pin`
    // feature), never in the app (decided 2026-12-01).
    PIN_FROM_ENV.call_once(|| {
        if !cfg!(feature = "motion-pin") {
            return;
        }
        if let Ok(spec) = std::env::var("TALIA_MOTION_PIN") {
            store_pin(pin_from_env(&spec));
        }
    });
    PIN.load(Ordering::Relaxed) != NOT_PINNED
}

/// The moment `what` is drawn at while a picture is being drawn: the pinned
/// one if the pin holds it, its last one (rest) if not. `None` while the
/// clock runs.
fn held(what: Held) -> Option<f32> {
    if !pinned() {
        return None;
    }
    let holds = Held::ALL[PIN_HOLDS.load(Ordering::Relaxed) as usize % Held::ALL.len()];
    Some(if holds.holds(what) {
        f32::from_bits(PIN.load(Ordering::Relaxed))
    } else {
        1.0
    })
}

/// Whether a picture of closing dialogs is being drawn.
pub fn closing_held() -> bool {
    pinned()
        && Held::ALL[PIN_HOLDS.load(Ordering::Relaxed) as usize % Held::ALL.len()]
            == Held::DialogOut
}

/// How far a run that started at `started` is, 0 to 1 in time (not eased).
fn moment(what: Held, started: Instant, lasts: Duration) -> f32 {
    if let Some(held) = held(what) {
        return held;
    }
    let elapsed = Instant::now().saturating_duration_since(started);
    (elapsed.as_secs_f32() / lasts.as_secs_f32()).clamp(0.0, 1.0)
}

// ---------------------------------------------------------------------------
// Pages and steps
// ---------------------------------------------------------------------------

/// What arrives. One run at a time each.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    /// The page right of the menu.
    Page,
    /// The installer's step under its title bar.
    Step,
}

/// Where the content comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Entry {
    Below,
    Right,
    Left,
}

impl Slot {
    fn index(self) -> usize {
        match self {
            Slot::Page => 0,
            Slot::Step => 1,
        }
    }

    fn lasts(self) -> Duration {
        match self {
            Slot::Page => PAGE,
            Slot::Step => STEP,
        }
    }

    fn travel(self) -> f32 {
        match self {
            Slot::Page => PAGE_RISE,
            Slot::Step => STEP_SLIDE,
        }
    }

    fn held(self) -> Held {
        match self {
            Slot::Page => Held::Page,
            Slot::Step => Held::Step,
        }
    }

    /// Where a held picture of this slot comes from.
    fn usual_entry(self) -> Entry {
        match self {
            Slot::Page => Entry::Below,
            Slot::Step => Entry::Right,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Run {
    started: Instant,
    entry: Entry,
}

static RUNS: Mutex<[Option<Run>; 2]> = Mutex::new([None, None]);

fn runs() -> std::sync::MutexGuard<'static, [Option<Run>; 2]> {
    RUNS.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The content of `slot` just changed: let the new content arrive.
///
/// A change in the middle of a run goes on from the moment that run had
/// reached: the new content takes over at the same opacity and distance, so
/// nothing falls back to the start.
pub fn begin(slot: Slot, entry: Entry) {
    if !enabled() {
        return;
    }
    let now = Instant::now();
    let lasts = slot.lasts();
    let mut runs = runs();
    let reached = runs[slot.index()]
        .map(|run| moment(slot.held(), run.started, lasts))
        .filter(|reached| *reached < 1.0)
        .unwrap_or(0.0);
    runs[slot.index()] = Some(Run {
        started: now.checked_sub(lasts.mul_f32(reached)).unwrap_or(now),
        entry,
    });
}

/// One frame of an arrival: how solid the content is and how far from its
/// place it is drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    pub opacity: f32,
    pub offset: Vector,
}

fn frame_at(moment: f32, travel: f32, entry: Entry) -> Option<Frame> {
    if moment >= 1.0 {
        return None;
    }
    let eased = ease_out(moment);
    // Whole pixels, so a line of text is never drawn between two rows.
    let left = ((1.0 - eased) * travel).round();
    Some(Frame {
        opacity: eased,
        offset: match entry {
            Entry::Below => Vector::new(0.0, left),
            Entry::Right => Vector::new(left, 0.0),
            Entry::Left => Vector::new(-left, 0.0),
        },
    })
}

/// The frame `slot` is at now; `None` when it is at rest.
pub fn frame(slot: Slot) -> Option<Frame> {
    if let Some(held) = held(slot.held()) {
        let entry = runs()[slot.index()].map_or(slot.usual_entry(), |run| run.entry);
        return frame_at(held, slot.travel(), entry);
    }
    if !enabled() {
        return None;
    }
    let mut runs = runs();
    let run = runs[slot.index()]?;
    let frame = frame_at(
        moment(slot.held(), run.started, slot.lasts()),
        slot.travel(),
        run.entry,
    );
    if frame.is_none() {
        runs[slot.index()] = None;
    }
    frame
}

// ---------------------------------------------------------------------------
// Dialogs
// ---------------------------------------------------------------------------

/// The frame of a dialog that opened at `opened`; `None` when it is at rest.
/// A dialog whose opening was never seen is at rest.
pub fn dialog_frame(opened: Option<Instant>) -> Option<Frame> {
    if let Some(held) = held(Held::DialogIn) {
        return frame_at(held, DIALOG_RISE, Entry::Below);
    }
    if !enabled() {
        return None;
    }
    frame_at(
        moment(Held::DialogIn, opened?, DIALOG_IN),
        DIALOG_RISE,
        Entry::Below,
    )
}

/// A dialog seen in the page during one pass over the widgets.
#[derive(Debug, Clone, Copy)]
struct Seen {
    bounds: Rectangle,
    backdrop: Option<Color>,
    /// How much of the dim is there, 0 to 1.
    dim: f32,
}

thread_local! {
    /// The grounds around the widget being drawn, innermost last.
    static GROUNDS: RefCell<Vec<(Rectangle, container::Style)>> = const { RefCell::new(Vec::new()) };
    /// The dialog met during this pass, for the [`stage`].
    static SEEN: Cell<Option<Seen>> = const { Cell::new(None) };
}

/// A dialog tells the [`stage`] it is open: where its dim lies, its own dim
/// colour if it has one, and how much of the dim is there.
pub fn dialog_seen(bounds: Rectangle, backdrop: Option<Color>, dim: f32) {
    SEEN.with(|seen| {
        seen.set(Some(Seen {
            bounds,
            backdrop,
            dim,
        }))
    });
}

// ---------------------------------------------------------------------------
// The ground a page stands on
// ---------------------------------------------------------------------------

/// Marks `content` as the ground of what arrives inside it: the container
/// whose background is `style`. An [`arrive`] inside fades its content in by
/// thinning this ground out over it.
pub fn ground<'a, M: 'a>(
    style: fn(&Theme) -> container::Style,
    content: impl Into<Element<'a, M>>,
) -> Element<'a, M> {
    Element::new(Ground {
        style,
        content: content.into(),
    })
}

struct Ground<'a, M> {
    style: fn(&Theme) -> container::Style,
    content: Element<'a, M>,
}

/// Lets `content` arrive whenever `slot` begins: it fades in while it slides
/// the last few pixels into place. At rest it is drawn untouched.
///
/// Place it around a scrollable, not inside one, and inside a [`ground`].
pub fn arrive<'a, M: 'a>(slot: Slot, content: impl Into<Element<'a, M>>) -> Element<'a, M> {
    Element::new(Arrive {
        slot,
        content: content.into(),
    })
}

struct Arrive<'a, M> {
    slot: Slot,
    content: Element<'a, M>,
}

/// Draws `content` on its way: `frame` says how far from its place and how
/// solid. `clip` is the room it is drawn in, its place included.
#[allow(clippy::too_many_arguments)]
fn draw_on_its_way<M>(
    content: &Element<'_, M>,
    frame: Frame,
    clip: Rectangle,
    tree: &Tree,
    renderer: &mut Renderer,
    theme: &Theme,
    style: &renderer::Style,
    layout: Layout<'_>,
    cursor: mouse::Cursor,
    viewport: &Rectangle,
) {
    let ground = GROUNDS.with(|grounds| grounds.borrow().last().copied());

    // The content, a few pixels from its place, cut at its own edges.
    renderer.with_layer(clip, |renderer| {
        renderer.with_translation(frame.offset, |renderer| {
            content.as_widget().draw(
                tree,
                renderer,
                theme,
                style,
                layout,
                cursor,
                &(*viewport - frame.offset),
            );
        });
    });

    // The ground again over it, thinning out: the content's fade.
    if let Some((ground_bounds, ground)) = ground {
        if let Some(background) = ground.background {
            renderer.with_layer(clip, |renderer| {
                renderer.fill_quad(
                    renderer::Quad {
                        bounds: ground_bounds,
                        border: Border {
                            radius: ground.border.radius,
                            ..Border::default()
                        },
                        ..renderer::Quad::default()
                    },
                    background.scale_alpha(1.0 - frame.opacity),
                );
            });
        }
    }
}

/// The wrappers are invisible to the widget tree: they hand their content's
/// own tag, state and children on, so wrapping a view moves nothing in it.
macro_rules! transparent {
    () => {
        fn tag(&self) -> tree::Tag {
            self.content.as_widget().tag()
        }

        fn state(&self) -> tree::State {
            self.content.as_widget().state()
        }

        fn children(&self) -> Vec<Tree> {
            self.content.as_widget().children()
        }

        fn diff(&self, tree: &mut Tree) {
            self.content.as_widget().diff(tree);
        }

        fn size(&self) -> Size<Length> {
            self.content.as_widget().size()
        }

        fn size_hint(&self) -> Size<Length> {
            self.content.as_widget().size_hint()
        }

        fn layout(
            &mut self,
            tree: &mut Tree,
            renderer: &Renderer,
            limits: &layout::Limits,
        ) -> layout::Node {
            self.content.as_widget_mut().layout(tree, renderer, limits)
        }

        fn operate(
            &mut self,
            tree: &mut Tree,
            layout: Layout<'_>,
            renderer: &Renderer,
            operation: &mut dyn widget::Operation,
        ) {
            self.content
                .as_widget_mut()
                .operate(tree, layout, renderer, operation);
        }

        fn overlay<'b>(
            &'b mut self,
            tree: &'b mut Tree,
            layout: Layout<'b>,
            renderer: &Renderer,
            viewport: &Rectangle,
            translation: Vector,
        ) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
            self.content
                .as_widget_mut()
                .overlay(tree, layout, renderer, viewport, translation)
        }
    };
}

/// The pointer over the content, as the content has it.
macro_rules! same_pointer {
    () => {
        fn mouse_interaction(
            &self,
            tree: &Tree,
            layout: Layout<'_>,
            cursor: mouse::Cursor,
            viewport: &Rectangle,
            renderer: &Renderer,
        ) -> mouse::Interaction {
            self.content
                .as_widget()
                .mouse_interaction(tree, layout, cursor, viewport, renderer)
        }
    };
}

impl<M> Widget<M, Theme, Renderer> for Ground<'_, M> {
    transparent!();
    same_pointer!();

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        self.content.as_widget_mut().update(
            tree, event, layout, cursor, renderer, clipboard, shell, viewport,
        );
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
        GROUNDS.with(|grounds| {
            grounds
                .borrow_mut()
                .push((layout.bounds(), (self.style)(theme)))
        });
        self.content
            .as_widget()
            .draw(tree, renderer, theme, style, layout, cursor, viewport);
        GROUNDS.with(|grounds| grounds.borrow_mut().pop());
    }
}

impl<M> Widget<M, Theme, Renderer> for Arrive<'_, M> {
    transparent!();
    same_pointer!();

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        self.content.as_widget_mut().update(
            tree, event, layout, cursor, renderer, clipboard, shell, viewport,
        );
        // Frames are asked for only while the content is on its way.
        if matches!(event, Event::Window(window::Event::RedrawRequested(_)))
            && !pinned()
            && frame(self.slot).is_some()
        {
            shell.request_redraw();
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
        let Some(frame) = frame(self.slot) else {
            // At rest: the content exactly as it is drawn without this.
            return self
                .content
                .as_widget()
                .draw(tree, renderer, theme, style, layout, cursor, viewport);
        };
        let bounds = layout.bounds();
        let Some(clip) = bounds.intersection(viewport) else {
            return;
        };
        draw_on_its_way(
            &self.content,
            frame,
            clip,
            tree,
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }
}

// ---------------------------------------------------------------------------
// Scenes: a mark a pen draws, and what settles in after it
// ---------------------------------------------------------------------------

/// The run of a page with a scene of its own, from the moment it opened: the
/// Sent page's pen draws the tick, then its words and its cards settle in
/// (decided 2026-12-30). The page keeps its scene, so of two pages open side
/// by side each plays its own, once.
#[derive(Debug, Clone, Copy, Default)]
pub struct Scene {
    started: Option<Instant>,
    lasts: Duration,
}

impl Scene {
    /// The scene starts now. With motion off it is over before it starts.
    pub fn begin(lasts: Duration) -> Self {
        Self {
            started: enabled().then(Instant::now),
            lasts,
        }
    }

    /// How far into the scene it is, in milliseconds; `None` once it is over
    /// and everything rests in its place.
    pub fn at(&self) -> Option<f32> {
        let moment = match held(Held::Scene) {
            Some(held) => held,
            None if enabled() => moment(Held::Scene, self.started?, self.lasts),
            None => return None,
        };
        (moment < 1.0).then_some(moment * self.lasts.as_secs_f32() * 1000.0)
    }

    /// Whether the next frame differs from this one.
    pub fn runs(&self) -> bool {
        !pinned() && self.at().is_some()
    }
}

/// When one part of a [`Scene`] moves, in milliseconds from its start.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Track {
    pub from: f32,
    pub to: f32,
}

impl Track {
    pub const fn new(from: f32, to: f32) -> Self {
        Self { from, to }
    }

    /// How far the part is, 0 to 1 in time (not eased), `at` this moment.
    pub fn moment(&self, at: f32) -> f32 {
        ((at - self.from) / (self.to - self.from).max(1.0)).clamp(0.0, 1.0)
    }
}

/// The frame a part of `scene` is at; `None` when it is at rest.
fn settling(scene: &Scene, track: Track) -> Option<Frame> {
    frame_at(track.moment(scene.at()?), SETTLE_RISE, Entry::Below)
}

/// Lets `content` settle into its place during `track` of `scene`: nothing
/// of it shows before, and it cannot be pressed until it is there. At rest
/// it is drawn untouched. Place it inside a [`ground`], on a page that is
/// not scrolled while the scene plays.
pub fn settle<'a, M: 'a>(
    scene: Scene,
    track: Track,
    content: impl Into<Element<'a, M>>,
) -> Element<'a, M> {
    Element::new(Settle {
        scene,
        track,
        content: content.into(),
    })
}

struct Settle<'a, M> {
    scene: Scene,
    track: Track,
    content: Element<'a, M>,
}

impl<M> Widget<M, Theme, Renderer> for Settle<'_, M> {
    transparent!();

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        let on_its_way = settling(&self.scene, self.track).is_some();
        if !on_its_way || matches!(event, Event::Window(_)) {
            self.content.as_widget_mut().update(
                tree, event, layout, cursor, renderer, clipboard, shell, viewport,
            );
        }
        if on_its_way
            && self.scene.runs()
            && matches!(event, Event::Window(window::Event::RedrawRequested(_)))
        {
            shell.request_redraw();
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
        let Some(frame) = settling(&self.scene, self.track) else {
            return self
                .content
                .as_widget()
                .draw(tree, renderer, theme, style, layout, cursor, viewport);
        };
        if frame.opacity <= 0.0 {
            return;
        }
        // Room for the rise under its place, or its last line is cut.
        let bounds = layout.bounds();
        let room = Rectangle {
            height: bounds.height + SETTLE_RISE,
            ..bounds
        };
        let Some(clip) = room.intersection(viewport) else {
            return;
        };
        draw_on_its_way(
            &self.content,
            frame,
            clip,
            tree,
            renderer,
            theme,
            style,
            layout,
            mouse::Cursor::Unavailable,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        if settling(&self.scene, self.track).is_some() {
            return mouse::Interaction::default();
        }
        self.content
            .as_widget()
            .mouse_interaction(tree, layout, cursor, viewport, renderer)
    }
}

// ---------------------------------------------------------------------------
// The stage: the app's whole view
// ---------------------------------------------------------------------------

/// Wraps the app's whole view. It keeps frames coming while a page or a step
/// is on its way, and when a dialog closes it lets the dim lift instead of
/// vanishing: the dialog's view is gone by then, the dim is drawn here.
pub fn stage<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> Element<'a, M> {
    Element::new(Stage {
        content: content.into(),
    })
}

struct Stage<'a, M> {
    content: Element<'a, M>,
}

#[derive(Debug, Default)]
struct StageState {
    /// The dialog open at the last pass.
    open: Option<Seen>,
    /// The dim of a dialog that closed, and when it did.
    lifting: Option<(Seen, Instant)>,
}

impl StageState {
    /// How much of the closed dialog's dim is left, 0 to 1.
    fn dim_left(&self) -> Option<(Seen, f32)> {
        let (seen, closed) = self.lifting?;
        let moment = moment(Held::DialogOut, closed, DIALOG_OUT);
        (moment < 1.0).then(|| (seen, seen.dim * (1.0 - ease_out(moment))))
    }
}

impl<M> Widget<M, Theme, Renderer> for Stage<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<StageState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(StageState::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn widget::Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        let redraw = matches!(event, Event::Window(window::Event::RedrawRequested(_)));
        if redraw {
            SEEN.with(|seen| seen.set(None));
        }
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
        if !redraw {
            return;
        }
        let state = tree.state.downcast_mut::<StageState>();
        let seen = SEEN.with(|seen| seen.take());
        if closing_held() {
            // A picture of the closing: the dialog in the view is not
            // drawn, its dim is, as far lifted as the picture asks.
            state.lifting = seen.map(|seen| (Seen { dim: 1.0, ..seen }, Instant::now()));
            state.open = None;
            return;
        }
        if let (Some(was_open), None) = (state.open, seen) {
            if enabled() || pinned() {
                state.lifting = Some((was_open, Instant::now()));
            }
        }
        state.open = seen;
        if pinned() {
            return;
        }
        if state.lifting.is_some() && state.dim_left().is_none() {
            state.lifting = None;
        }
        if state.lifting.is_some() || frame(Slot::Page).is_some() || frame(Slot::Step).is_some() {
            shell.request_redraw();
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
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
        let state = tree.state.downcast_ref::<StageState>();
        if let Some((seen, left)) = state.dim_left() {
            if left > 0.0 {
                let dim = seen.backdrop.unwrap_or(theme.colors.glass.scrim);
                renderer.with_layer(seen.bounds, |renderer| {
                    renderer.fill_quad(
                        renderer::Quad {
                            bounds: seen.bounds,
                            ..renderer::Quad::default()
                        },
                        dim.scale_alpha(left),
                    );
                });
            }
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
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_easing_never_overshoots_and_never_goes_back() {
        let mut last = 0.0_f32;
        for step in 0..=1000 {
            let eased = ease_out(step as f32 / 1000.0);
            assert!((0.0..=1.0).contains(&eased));
            assert!(eased >= last);
            last = eased;
        }
        assert_eq!(ease_out(0.0), 0.0);
        assert_eq!(ease_out(1.0), 1.0);
        assert_eq!(ease_out(-3.0), 0.0);
        assert_eq!(ease_out(7.0), 1.0);
    }

    #[test]
    fn the_pens_easing_never_overshoots_and_never_goes_back() {
        let mut last = 0.0_f32;
        for step in 0..=1000 {
            let eased = ease_in_out(step as f32 / 1000.0);
            assert!((0.0..=1.0).contains(&eased));
            assert!(eased >= last);
            last = eased;
        }
        assert_eq!(ease_in_out(0.0), 0.0);
        assert_eq!(ease_in_out(0.5), 0.5);
        assert_eq!(ease_in_out(1.0), 1.0);
        assert_eq!(ease_in_out(7.0), 1.0);
    }

    #[test]
    fn a_track_waits_runs_and_stays() {
        let track = Track::new(1000.0, 1300.0);
        assert_eq!(track.moment(0.0), 0.0);
        assert_eq!(track.moment(1000.0), 0.0);
        assert_eq!(track.moment(1150.0), 0.5);
        assert_eq!(track.moment(1300.0), 1.0);
        assert_eq!(track.moment(9000.0), 1.0);
    }

    #[test]
    fn a_scene_with_motion_off_is_over_before_it_starts() {
        if !pinned() && !enabled() {
            let scene = Scene::begin(Duration::from_millis(1450));
            assert_eq!(scene.at(), None);
            assert!(!scene.runs());
            assert_eq!(settling(&scene, Track::new(0.0, 100.0)), None);
        }
    }

    #[test]
    fn a_bare_moment_holds_arrivals_and_no_scene() {
        assert!(Held::Arrivals.holds(Held::Page));
        assert!(Held::Arrivals.holds(Held::DialogIn));
        assert!(!Held::Arrivals.holds(Held::DialogOut));
        assert!(!Held::Arrivals.holds(Held::Scene));
        assert_eq!(pin_from_env("scene:0.4"), Some((Held::Scene, 0.4)));
    }

    #[test]
    fn a_frame_stays_between_its_start_and_its_place() {
        for entry in [Entry::Below, Entry::Right, Entry::Left] {
            for step in 0..1000 {
                let frame = frame_at(step as f32 / 1000.0, PAGE_RISE, entry).unwrap();
                assert!((0.0..=1.0).contains(&frame.opacity));
                let (along, across) = match entry {
                    Entry::Below => (frame.offset.y, frame.offset.x),
                    Entry::Right => (frame.offset.x, frame.offset.y),
                    Entry::Left => (-frame.offset.x, frame.offset.y),
                };
                // Never past its place, never further than where it began,
                // and always on a whole pixel.
                assert!((0.0..=PAGE_RISE).contains(&along));
                assert_eq!(across, 0.0);
                assert_eq!(along, along.round());
            }
        }
    }

    #[test]
    fn the_last_frame_is_rest() {
        assert_eq!(frame_at(1.0, PAGE_RISE, Entry::Below), None);
        assert_eq!(frame_at(1.5, STEP_SLIDE, Entry::Left), None);
    }

    #[test]
    fn a_dialog_never_seen_opening_is_at_rest() {
        // No pin and motion off: nothing moves.
        if !pinned() && !enabled() {
            assert_eq!(dialog_frame(Some(Instant::now())), None);
            assert_eq!(dialog_frame(None), None);
            assert_eq!(frame(Slot::Page), None);
        }
    }
}
