//! The installer's spending timeline, drawn as the Talia vault graph: one lane
//! per spending path, an amber key tile and a green key card on the left, and a
//! line that is dashed while the path waits and solid amber once it is open.

use iced::{
    advanced::text as advanced_text,
    alignment::Vertical,
    mouse,
    widget::canvas::{self, Canvas, Frame, LineDash, Path, Stroke},
    Color, Font, Pixels, Point, Rectangle, Renderer, Size,
};
use liana_i18n::t;

use crate::{font, theme::Theme, widget::Element};

/// A wallet shape the installer offers, with the policies it comes with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Template {
    Custom,
    /// Multi-Signature, 2 of 3, with an heir and the 21st Capital Rescue Key.
    TwoOfThree,
    /// Multi-Signature, 2 of 2, with an heir and the 21st Capital Rescue Key.
    TwoOfTwo,
    /// Single Signature, with an heir and the 21st Capital Rescue Key.
    SingleWithRescue,
}

/// The spending policies of a wallet template over time.
pub fn spending_timeline<'a, M: 'a>(template: Template) -> Element<'a, M> {
    let graph = Graph::of_template(template);
    let height = Rows::of(&graph).canvas_height();
    Canvas::<Graph, M, Theme, Renderer>::new(graph)
        .width(CANVAS_WIDTH)
        .height(height)
        .into()
}

/// Talia: one spending path of a real vault, for [`vault_graph`] (decided
/// 2026-11-30). The caller names it and its keys as the app names them.
#[derive(Debug, Clone, PartialEq)]
pub struct VaultLane {
    /// "Primary keys", "Rescue", "Later layer 1".
    pub name: String,
    pub threshold: usize,
    /// The keys' names, ours last.
    pub keys: Vec<String>,
    /// The label over the gridline where a later path opens ("After 15
    /// months*"); None for the path that always spends.
    pub opens: Option<String>,
}

/// Talia: the vault graph of a real vault's policy, the same drawing as the
/// setup screens' (decided 2026-11-30): the path that always spends first,
/// then each later path, soonest first. It takes the width it is given, up
/// to the setup graph's. None when the graph cannot draw the shape: no
/// lane, a lane without a key, a first lane that waits, or more later lanes
/// than its axis has room for.
pub fn vault_graph<'a, M: 'a>(lanes: Vec<VaultLane>, footnote: String) -> Option<Element<'a, M>> {
    let graph = Graph::of_vault(lanes, footnote)?;
    let height = Rows::of(&graph).canvas_height();
    Some(
        Canvas::<Graph, M, Theme, Renderer>::new(graph)
            .width(iced::Length::Fill)
            .height(height)
            .into(),
    )
}

/// Talia: the one container a vault graph lives in (decided 2026-11-30): the
/// graph's own dark ground, its corner and hairline, as wide as the page
/// gives it, holding the title, the graph and what follows.
pub fn ground_card<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
) -> crate::widget::Container<'a, M> {
    crate::widget::Container::new(content)
        .padding(PAD)
        .width(iced::Length::Fill)
        .style(|theme: &Theme| {
            let inks = Inks::of(theme);
            iced::widget::container::Style {
                background: Some(iced::Background::Color(inks.ground)),
                border: iced::Border {
                    color: inks.ground_border,
                    width: HAIRLINE,
                    radius: GROUND_RADIUS.into(),
                    ..Default::default()
                },
                ..Default::default()
            }
        })
}

/// The later lanes a vault's graph has room for on its axis.
pub const VAULT_GRAPH_LATER_LANES_MAX: usize = 4;

/// What the painter draws: lanes that each open at a point of the axis.
#[derive(Debug, Clone, PartialEq)]
struct Graph {
    lanes: Vec<GraphLane>,
    footnote: String,
    /// Drawn on a card that is its ground already (the vault's Spending
    /// Policy card): no panel of its own and no margin (decided 2026-11-30).
    bare: bool,
}

#[derive(Debug, Clone, PartialEq)]
struct GraphLane {
    title: String,
    keys: Vec<String>,
    /// The label over the gridline the lane opens at.
    axis: String,
    /// Where it opens, as a fraction of the timeline; 0 is the receipt.
    ratio: f32,
}

impl Graph {
    fn of_template(template: Template) -> Self {
        Self {
            lanes: template
                .policies()
                .into_iter()
                .map(|policy| GraphLane {
                    title: policy.title(),
                    axis: policy.opens.label(),
                    ratio: policy.opens.ratio(),
                    keys: policy.keys,
                })
                .collect(),
            footnote: template.footnote(),
            bare: false,
        }
    }

    fn of_vault(lanes: Vec<VaultLane>, footnote: String) -> Option<Self> {
        let later = lanes.len().checked_sub(1)?;
        if later > VAULT_GRAPH_LATER_LANES_MAX
            || lanes[0].opens.is_some()
            || lanes[1..].iter().any(|lane| lane.opens.is_none())
            || lanes
                .iter()
                .any(|lane| lane.keys.is_empty() || lane.threshold == 0)
        {
            return None;
        }
        // One later lane opens where the setup graph's does, two where its
        // heir and Rescue Key do; more share the axis evenly.
        let ratio = |i: usize| match later {
            1 => OPENING_RATIO,
            // A little earlier than the setup graph's, which is always at its
            // full width: this one may be narrow, and the last pill needs room.
            2 => [0.40, 0.68][i],
            _ => 0.30 + 0.52 * i as f32 / (later - 1) as f32,
        };
        let lanes = lanes
            .into_iter()
            .enumerate()
            .map(|(i, lane)| {
                let policy = Policy {
                    name: lane.name,
                    threshold: lane.threshold,
                    keys: lane.keys,
                    opens: Event::Receipt,
                };
                GraphLane {
                    title: policy.title(),
                    keys: policy.keys,
                    axis: lane.opens.unwrap_or_else(|| Event::Receipt.label()),
                    ratio: if i == 0 { 0.0 } else { ratio(i - 1) },
                }
            })
            .collect();
        Some(Self {
            lanes,
            footnote,
            bare: true,
        })
    }

    /// The gridlines, in time order: the receipt, then where each later lane
    /// opens.
    fn events(&self) -> Vec<(String, f32)> {
        let mut events = vec![(Event::Receipt.label(), 0.0)];
        for lane in &self.lanes {
            if !events.iter().any(|(_, ratio)| *ratio == lane.ratio) {
                events.push((lane.axis.clone(), lane.ratio));
            }
        }
        events.sort_by(|a, b| a.1.total_cmp(&b.1));
        events
    }
}

// The key card's green and its white words are pinned: the same in every
// drawing of the graph, the phone's and the Estate Plan's, on paper and on
// the dark ground alike.
const CARD_GREEN: Color = Color::from_rgb8(0x12, 0x4A, 0x38);
const WHITE: Color = Color::WHITE;
// The dark scheme's ground, amber and inks.
const AMBER: Color = Color::from_rgb8(0xF2, 0xA9, 0x00);
const GROUND: Color = Color::from_rgb8(0x0F, 0x15, 0x13);
/// A lane that is still waiting: its dashed line and its starting dot.
const WAITING: Color = Color::from_rgb8(0x5C, 0x60, 0x5F);
const AXIS_INK: Color = Color::from_rgba8(0xFF, 0xFF, 0xFF, 0.72);
const FOOTNOTE_INK: Color = Color::from_rgba8(0xFF, 0xFF, 0xFF, 0.50);
const GRIDLINE: Color = Color::from_rgba8(0xFF, 0xFF, 0xFF, 0.16);
const GROUND_BORDER: Color = Color::from_rgba8(0xFF, 0xFF, 0xFF, 0.08);
// The light scheme's waiting line and gridline (decided 2026-12-01).
const WAITING_ON_PAPER: Color = Color::from_rgb8(0xA9, 0xB2, 0xAE);
const GRIDLINE_ON_PAPER: Color = Color::from_rgba8(0x13, 0x25, 0x1F, 0.12);

/// Talia: the graph's colours in one scheme (decided 2026-12-01). As on the
/// phone, the ground, the amber and the quiet inks follow Light and Dark;
/// the key card keeps its green.
#[derive(Debug, Clone, Copy)]
struct Inks {
    amber: Color,
    ground: Color,
    ground_border: Color,
    waiting: Color,
    axis: Color,
    footnote: Color,
    gridline: Color,
}

impl Inks {
    fn of(theme: &Theme) -> Self {
        if theme.is_light() {
            Self {
                amber: theme.colors.glass.gold,
                ground: theme.colors.cards.simple.background,
                ground_border: theme
                    .colors
                    .cards
                    .simple
                    .border
                    .unwrap_or(GRIDLINE_ON_PAPER),
                waiting: WAITING_ON_PAPER,
                axis: theme.colors.text.secondary,
                footnote: theme.colors.text.muted,
                gridline: GRIDLINE_ON_PAPER,
            }
        } else {
            Self {
                amber: AMBER,
                ground: GROUND,
                ground_border: GROUND_BORDER,
                waiting: WAITING,
                axis: AXIS_INK,
                footnote: FOOTNOTE_INK,
                gridline: GRIDLINE,
            }
        }
    }
}

const CANVAS_WIDTH: f32 = 800.0;
const PAD: f32 = 28.0;
const GROUND_RADIUS: f32 = 16.0;
const HAIRLINE: f32 = 1.0;

/// Axis labels hang from here, centred on their gridline.
const AXIS_BOTTOM: f32 = 60.0;
const AXIS_WIDTH_MAX: f32 = 170.0;
/// An axis label keeps this much of the step between gridlines to itself.
const AXIS_STEP_INSET: f32 = 16.0;
/// Gridlines start under the axis text, never level with it.
const GRID_TOP: f32 = 68.0;
const GRID_WIDTH: f32 = 2.0;
const LANES_TOP: f32 = 76.0;
/// The room the lanes share at least; a template with more lanes or keys
/// grows the graph by what it needs beyond it.
const LANES_ROOM_MIN: f32 = 176.0;
const LANE_GAP_MAX: f32 = 36.0;
/// Lanes never sit closer than this when the graph grows for them.
const LANE_GAP_MIN: f32 = 14.0;
/// The gridlines reach this far below the lanes' room.
const GRID_OVERHANG: f32 = 6.0;
/// The footnote sits this far below the gridlines.
const FOOTNOTE_GAP: f32 = 12.0;
/// Room for two lines of footnote and the panel's bottom edge.
const FOOTNOTE_ROOM: f32 = 50.0;

const TILE_WIDTH: f32 = 36.0;
const TILE_GAP: f32 = 5.0;
const BOX_RADIUS: f32 = 6.0;
const CARD_WIDTH_MIN: f32 = 180.0;
const CARD_WIDTH_MAX: f32 = 270.0;
const CARD_INSET_LEFT: f32 = 11.0;
const CARD_INSET_RIGHT: f32 = 12.0;
/// The rhythm both columns are laid out from, so that a key's glyph always
/// sits on that key's name.
const CARD_PAD_V: f32 = 8.0;
const TEXT_LINE: f32 = 16.0;
const KEY_SPACE: f32 = 3.0;

/// Key card to the first gridline.
const LINE_GAP: f32 = 34.0;
/// Where the waiting path opens, as a fraction of the timeline.
const OPENING_RATIO: f32 = 0.52;
/// Where an heir's path opens, and the Rescue Key's after it.
const HEIR_RATIO: f32 = 0.46;
const RESCUE_RATIO: f32 = 0.76;
const LINE_WIDTH: f32 = 2.0;
const DASH: [f32; 2] = [6.0, 5.0];
const DOT_RADIUS: f32 = 5.0;
/// Ground-coloured ring that lifts a dot off its line.
const DOT_RING: f32 = 7.5;
const ARROW_LENGTH: f32 = 10.0;
const ARROW_HALF: f32 = 6.0;
const PILL_PAD_X: f32 = 10.0;
const PILL_PAD_Y: f32 = 5.0;
const PILL_RADIUS: f32 = 5.0;
/// A pill keeps this far from a dot or an arrowhead.
const PILL_CLEAR: f32 = 14.0;

/// The Talia icon font liana-ui registers for [`crate::icon`]: the key is the
/// iPhone app's own key glyph.
const ICONS: Font = Font::with_name("talia-icons");
const KEY_GLYPH: char = '\u{E000}';
const KEY_GLYPH_SIZE: f32 = 16.0;

const CARD_SIZES: &[f32] = &[13.0, 12.0, 11.0, 10.0];
const AXIS_SIZES: &[f32] = &[13.0, 12.0, 11.0];
const PILL_SIZES: &[f32] = &[10.0, 9.0];
const FOOTNOTE_SIZES: &[f32] = &[13.0, 12.0, 11.0];
const LINE_HEIGHT: f32 = 1.0;

/// Steps of the bisection that balances a wrapped text over its lines.
const BISECT_STEPS: usize = 8;
/// Slack absorbing the rounding of a laid-out line height.
const ROUNDING: f32 = 0.5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Event {
    Receipt,
    Timelock,
    /// An heir's wait: 8 to 15 months.
    Heir,
    /// The 21st Capital Rescue Key's wait: 15 months.
    Rescue,
}

impl Event {
    fn label(self) -> String {
        match self {
            Event::Receipt => t!("installer-template-event-receipt"),
            Event::Timelock => t!("installer-template-event-timelock"),
            Event::Heir => t!("installer-talia-event-heir"),
            Event::Rescue => t!("installer-talia-event-rescue"),
        }
    }

    /// Where the event sits, as a fraction of the timeline.
    fn ratio(self) -> f32 {
        match self {
            Event::Receipt => 0.0,
            Event::Timelock => OPENING_RATIO,
            Event::Heir => HEIR_RATIO,
            Event::Rescue => RESCUE_RATIO,
        }
    }
}

/// One spending path: the keys it names, how many of them must sign, and the
/// event that opens it.
struct Policy {
    name: String,
    threshold: usize,
    keys: Vec<String>,
    opens: Event,
}

impl Policy {
    /// The quorum goes in the title when there is one to state.
    fn title(&self) -> String {
        if self.keys.len() > 1 {
            format!("{} {}/{}:", self.name, self.threshold, self.keys.len())
        } else {
            format!("{}:", self.name)
        }
    }
}

impl Template {
    /// The path that always spends, then the ones a timelock opens, soonest
    /// first.
    fn policies(self) -> Vec<Policy> {
        let primary = |name: String, keys: Vec<String>| Policy {
            name,
            threshold: if keys.len() > 1 { 2 } else { 1 },
            keys,
            opens: Event::Receipt,
        };
        let single = |name: String, key: String, opens: Event| Policy {
            name,
            threshold: 1,
            keys: vec![key],
            opens,
        };
        // The heir's own path, then 21st Capital's: our keys always come last.
        let heir_and_rescue = || {
            [
                single(
                    t!("installer-talia-lane-heir"),
                    t!("installer-talia-heir-key"),
                    Event::Heir,
                ),
                single(
                    t!("installer-talia-lane-rescue"),
                    t!("installer-talia-rescue-key"),
                    Event::Rescue,
                ),
            ]
        };
        match self {
            Template::Custom => vec![
                primary(
                    t!("installer-template-policy-primary"),
                    vec![t!("installer-template-custom-primary")],
                ),
                single(
                    t!("installer-template-policy-recovery"),
                    t!("installer-template-custom-recovery"),
                    Event::Timelock,
                ),
            ],
            Template::TwoOfThree => std::iter::once(primary(
                t!("installer-talia-lane-primary-keys"),
                vec![
                    t!("installer-talia-your-key-number", number = 1),
                    t!("installer-talia-your-key-number", number = 2),
                    t!("installer-talia-cosigner"),
                ],
            ))
            .chain(heir_and_rescue())
            .collect(),
            Template::TwoOfTwo => std::iter::once(primary(
                t!("installer-talia-lane-primary-keys"),
                vec![
                    t!("installer-talia-your-key"),
                    t!("installer-talia-cosigner"),
                ],
            ))
            .chain(heir_and_rescue())
            .collect(),
            Template::SingleWithRescue => std::iter::once(primary(
                t!("installer-talia-lane-primary-key"),
                vec![t!("installer-talia-your-key")],
            ))
            .chain(heir_and_rescue())
            .collect(),
        }
    }

    fn footnote(self) -> String {
        match self {
            Template::Custom => t!("installer-template-footnote"),
            Template::SingleWithRescue => t!("installer-talia-footnote-single"),
            Template::TwoOfThree | Template::TwoOfTwo => t!("installer-talia-footnote-multi"),
        }
    }
}

/// The graph's vertical layout: the lanes' room grows with what a template
/// draws, and everything under it moves down with it.
struct Rows {
    room: f32,
}

impl Rows {
    fn of(graph: &Graph) -> Self {
        let policies = &graph.lanes;
        let taken: f32 = policies.iter().map(|p| lane_height(p.keys.len())).sum();
        let gaps = LANE_GAP_MIN * (policies.len() as f32 - 1.0);
        Self {
            room: LANES_ROOM_MIN.max((taken + gaps).ceil()),
        }
    }

    fn lanes_bottom(&self) -> f32 {
        LANES_TOP + self.room
    }

    fn grid_bottom(&self) -> f32 {
        self.lanes_bottom() + GRID_OVERHANG
    }

    fn footnote_top(&self) -> f32 {
        self.grid_bottom() + FOOTNOTE_GAP
    }

    fn canvas_height(&self) -> f32 {
        self.footnote_top() + FOOTNOTE_ROOM
    }
}

/// A lane's height: its title line, then one line per key.
fn lane_height(keys: usize) -> f32 {
    2.0 * CARD_PAD_V + TEXT_LINE + (KEY_SPACE + TEXT_LINE) * keys as f32
}

/// A policy laid out: its texts at the size they fit, and the height its card
/// takes.
struct Lane {
    title: Fitted,
    names: Vec<Fitted>,
    /// Where the lane opens, as a fraction of the timeline.
    opens: f32,
    height: f32,
}

/// A text laid out at the largest size that fits, with the bounds it takes.
struct Fitted {
    text: canvas::Text,
    bounds: Size,
}

impl<M> canvas::Program<M, Theme, Renderer> for Graph {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        Painter {
            width: bounds.width,
            pad: if self.bare { 0.0 } else { PAD },
            frame: &mut frame,
            inks: Inks::of(theme),
        }
        .draw(self);
        vec![frame.into_geometry()]
    }
}

struct Painter<'a> {
    /// The graph's own width: the setup graph's, or what a page gives it.
    width: f32,
    /// Its margin inside its own panel; none when drawn bare.
    pad: f32,
    frame: &'a mut Frame,
    inks: Inks,
}

impl Painter<'_> {
    fn draw(&mut self, graph: &Graph) {
        let rows = Rows::of(graph);
        let lanes = lanes(graph);
        let card_width = lanes
            .iter()
            .flat_map(|lane| std::iter::once(&lane.title).chain(&lane.names))
            .map(|text| text.bounds.width + CARD_INSET_LEFT + CARD_INSET_RIGHT)
            .fold(CARD_WIDTH_MIN, f32::max)
            .min(CARD_WIDTH_MAX);
        let x_start = self.pad + TILE_WIDTH + TILE_GAP + card_width + LINE_GAP;
        let x_end = self.width - self.pad;
        let x_of = |ratio: f32| x_start + ((x_end - x_start) * ratio).round();

        if !graph.bare {
            self.ground();
        }
        let events = graph.events();
        // Every label keeps to the narrowest step between two gridlines.
        let step = events
            .windows(2)
            .map(|pair| x_of(pair[1].1) - x_of(pair[0].1))
            .fold(f32::INFINITY, f32::min);
        let axis_width = (step - AXIS_STEP_INSET).min(AXIS_WIDTH_MAX);
        for (label, ratio) in &events {
            self.gridline(x_of(*ratio), rows.grid_bottom());
            self.axis_label(x_of(*ratio), label.clone(), axis_width);
        }
        // A lane open from the start wears its pill before the next gridline.
        let x_next = events
            .iter()
            .map(|(_, ratio)| x_of(*ratio))
            .filter(|x| *x > x_start)
            .fold(x_end, f32::min);

        // The lanes share the room evenly, stacked around its middle.
        let taken: f32 = lanes.iter().map(|lane| lane.height).sum();
        let room = rows.room;
        let gap = ((room - taken) / (lanes.len() as f32 - 1.0)).clamp(0.0, LANE_GAP_MAX);
        let stack = taken + gap * (lanes.len() as f32 - 1.0);
        let mut top = (LANES_TOP + (room - stack) / 2.0).round();
        for lane in &lanes {
            let y = (top + lane.height / 2.0).round();
            self.key_tile(top, lane);
            self.key_card(top, card_width, lane);
            self.timeline(x_start, x_of(lane.opens), x_next, x_end, y);
            top += lane.height + gap;
        }
        self.footnote(graph.footnote.clone(), rows.footnote_top());
    }

    /// The panel the graph sits on. It keeps its own dark ground so the green
    /// cards and the amber read the same whatever surrounds it.
    fn ground(&mut self) {
        let ground = Path::rounded_rectangle(
            Point::new(HAIRLINE / 2.0, HAIRLINE / 2.0),
            Size::new(self.width - HAIRLINE, self.frame.height() - HAIRLINE),
            GROUND_RADIUS.into(),
        );
        self.frame.fill(&ground, self.inks.ground);
        self.frame.stroke(
            &ground,
            Stroke::default()
                .with_color(self.inks.ground_border)
                .with_width(HAIRLINE),
        );
    }

    /// One flat colour from top to bottom: nothing in the graph fades.
    fn gridline(&mut self, x: f32, bottom: f32) {
        self.frame.fill_rectangle(
            Point::new(x - GRID_WIDTH / 2.0, GRID_TOP),
            Size::new(GRID_WIDTH, bottom - GRID_TOP),
            self.inks.gridline,
        );
    }

    fn axis_label(&mut self, x: f32, text: String, width: f32) {
        let header = fit(
            label(text, font::MEDIUM, self.inks.axis),
            AXIS_SIZES,
            width,
            3,
        );
        self.text(
            &header.text,
            Point::new(x, AXIS_BOTTOM),
            advanced_text::Alignment::Center,
            Vertical::Bottom,
        );
    }

    /// The amber tile: one white key per key of the lane, each level with its
    /// name. A lane with a single key centres it.
    fn key_tile(&mut self, top: f32, lane: &Lane) {
        let tile = Path::rounded_rectangle(
            Point::new(self.pad, top),
            Size::new(TILE_WIDTH, lane.height),
            BOX_RADIUS.into(),
        );
        self.frame.fill(&tile, self.inks.amber);

        let key = glyph(KEY_GLYPH, KEY_GLYPH_SIZE, WHITE);
        let x = self.pad + TILE_WIDTH / 2.0;
        for i in 0..lane.names.len() {
            let y = if lane.names.len() == 1 {
                top + lane.height / 2.0
            } else {
                name_center(top, i)
            };
            self.text(
                &key,
                Point::new(x, y),
                advanced_text::Alignment::Center,
                Vertical::Center,
            );
        }
    }

    /// The green card: the lane's title in bold, then each key's name on its
    /// own line. Hard edges all round.
    fn key_card(&mut self, top: f32, width: f32, lane: &Lane) {
        let left = self.pad + TILE_WIDTH + TILE_GAP;
        let card = Path::rounded_rectangle(
            Point::new(left, top),
            Size::new(width, lane.height),
            BOX_RADIUS.into(),
        );
        self.frame.fill(&card, CARD_GREEN);

        let x = left + CARD_INSET_LEFT;
        self.text(
            &lane.title.text,
            Point::new(x, top + CARD_PAD_V + TEXT_LINE / 2.0),
            advanced_text::Alignment::Left,
            Vertical::Center,
        );
        for (i, name) in lane.names.iter().enumerate() {
            self.text(
                &name.text,
                Point::new(x, name_center(top, i)),
                advanced_text::Alignment::Left,
                Vertical::Center,
            );
        }
    }

    /// Dashed grey while the path waits, then solid amber from the opening dot
    /// to the arrowhead, with the ACTIVE pill where it opens.
    fn timeline(&mut self, x_start: f32, x_open: f32, x_next: f32, x_end: f32, y: f32) {
        if x_open > x_start {
            self.frame.stroke(
                &Path::line(Point::new(x_start, y), Point::new(x_open, y)),
                Stroke {
                    line_dash: LineDash {
                        segments: &DASH,
                        offset: 0,
                    },
                    ..Stroke::default()
                        .with_color(self.inks.waiting)
                        .with_width(LINE_WIDTH)
                },
            );
            self.dot(x_start, y, self.inks.waiting);
        }

        let x_arrow = x_end - ARROW_LENGTH;
        self.frame.fill_rectangle(
            Point::new(x_open, y - LINE_WIDTH / 2.0),
            Size::new(x_arrow - x_open + 1.0, LINE_WIDTH),
            self.inks.amber,
        );
        let arrow = Path::new(|path| {
            path.move_to(Point::new(x_end, y));
            path.line_to(Point::new(x_arrow, y - ARROW_HALF));
            path.line_to(Point::new(x_arrow, y + ARROW_HALF));
            path.close();
        });
        self.frame.fill(&arrow, self.inks.amber);
        self.dot(x_open, y, self.inks.amber);

        // A path open from the start wears its pill before the next gridline;
        // one that opens later wears it between its dot and its arrowhead.
        let x_until = if x_open > x_start { x_arrow } else { x_next };
        self.active_pill(x_open + PILL_CLEAR, x_until - PILL_CLEAR, y);
    }

    fn dot(&mut self, x: f32, y: f32, color: Color) {
        let center = Point::new(x, y);
        self.frame
            .fill(&Path::circle(center, DOT_RING), self.inks.ground);
        self.frame.fill(&Path::circle(center, DOT_RADIUS), color);
    }

    /// White on amber, centred on the line between `x1` and `x2`.
    fn active_pill(&mut self, x1: f32, x2: f32, y: f32) {
        let state = fit(
            label(t!("pill-active").to_uppercase(), font::BOLD, WHITE),
            PILL_SIZES,
            x2 - x1 - 2.0 * PILL_PAD_X,
            1,
        );
        // A lane that opens close to the arrowhead (a narrow graph) has no
        // room for the pill: its amber line says it alone.
        if state.bounds.width > x2 - x1 - 2.0 * PILL_PAD_X {
            return;
        }
        let size = Size::new(
            (2.0 * PILL_PAD_X + state.bounds.width).round(),
            (2.0 * PILL_PAD_Y + state.bounds.height).round(),
        );
        let left = ((x1 + x2 - size.width) / 2.0).round();
        let pill = Path::rounded_rectangle(
            Point::new(left, y - size.height / 2.0),
            size,
            PILL_RADIUS.into(),
        );
        self.frame.fill(&pill, self.inks.amber);
        self.text(
            &state.text,
            Point::new(left + size.width / 2.0, y),
            advanced_text::Alignment::Center,
            Vertical::Center,
        );
    }

    fn footnote(&mut self, footnote: String, top: f32) {
        let note = fit(
            label(footnote, font::REGULAR, self.inks.footnote),
            FOOTNOTE_SIZES,
            self.width - 2.0 * self.pad,
            2,
        );
        self.text(
            &note.text,
            Point::new(self.pad, top),
            advanced_text::Alignment::Left,
            Vertical::Top,
        );
    }

    fn text(
        &mut self,
        text: &canvas::Text,
        position: Point,
        align_x: advanced_text::Alignment,
        align_y: Vertical,
    ) {
        self.frame.fill_text(canvas::Text {
            position,
            align_x,
            align_y,
            ..text.clone()
        });
    }
}

/// Each policy with its texts fitted to the widest card the graph allows.
fn lanes(graph: &Graph) -> Vec<Lane> {
    let text_max = CARD_WIDTH_MAX - CARD_INSET_LEFT - CARD_INSET_RIGHT;
    graph
        .lanes
        .iter()
        .map(|policy| {
            let title = fit(
                label(policy.title.clone(), font::BOLD, WHITE),
                CARD_SIZES,
                text_max,
                1,
            );
            let last = policy.keys.len() - 1;
            let names: Vec<Fitted> = policy
                .keys
                .iter()
                .enumerate()
                .map(|(i, key)| {
                    // Keys that sign together are joined by a plus.
                    let name = if i < last {
                        format!("{key} +")
                    } else {
                        key.clone()
                    };
                    fit(label(name, font::REGULAR, WHITE), CARD_SIZES, text_max, 1)
                })
                .collect();
            let height = lane_height(names.len());
            Lane {
                title,
                names,
                opens: policy.ratio,
                height,
            }
        })
        .collect()
}

/// Middle of the line the `index`th key's name sits on, in a lane starting at
/// `top`. The tile and the card both read it, so glyph and name stay level.
fn name_center(top: f32, index: usize) -> f32 {
    top + CARD_PAD_V
        + TEXT_LINE
        + (KEY_SPACE + TEXT_LINE) * index as f32
        + KEY_SPACE
        + TEXT_LINE / 2.0
}

fn label(content: String, font: Font, color: Color) -> canvas::Text {
    canvas::Text {
        content,
        color,
        font,
        line_height: advanced_text::LineHeight::Relative(LINE_HEIGHT),
        shaping: advanced_text::Shaping::Advanced,
        ..canvas::Text::default()
    }
}

fn glyph(code: char, size: f32, color: Color) -> canvas::Text {
    let mut glyph = label(code.to_string(), ICONS, color);
    glyph.size = Pixels(size);
    glyph
}

/// Largest of `sizes` that fits on one line, else on up to `max_lines`
/// balanced lines, else the smallest size in the box it is given.
fn fit(mut text: canvas::Text, sizes: &[f32], max_width: f32, max_lines: usize) -> Fitted {
    for size in sizes {
        text.size = Pixels(*size);
        text.max_width = f32::INFINITY;
        let single = measure(&text);
        if single.width <= max_width {
            return Fitted {
                text,
                bounds: single,
            };
        }
        if max_lines > 1 {
            text.max_width = max_width;
            let wrapped = measure(&text);
            if wrapped.height <= size * LINE_HEIGHT * max_lines as f32 + ROUNDING {
                text.max_width = balanced_width(&text, wrapped.height);
                let bounds = measure(&text);
                return Fitted { text, bounds };
            }
        }
    }
    text.max_width = max_width;
    let bounds = measure(&text);
    Fitted { text, bounds }
}

/// Narrowest box that keeps the wrapped line count, so the lines come out
/// balanced rather than one long line and a stub.
fn balanced_width(text: &canvas::Text, wrapped_height: f32) -> f32 {
    let mut probe = text.clone();
    let (mut low, mut high) = (widest_word(text), text.max_width);
    if low >= high {
        return high;
    }
    for _ in 0..BISECT_STEPS {
        let mid = (low + high) / 2.0;
        probe.max_width = mid;
        if measure(&probe).height <= wrapped_height {
            high = mid;
        } else {
            low = mid;
        }
    }
    high
}

/// No box narrower than this can hold the text without breaking a word.
fn widest_word(text: &canvas::Text) -> f32 {
    let mut probe = text.clone();
    probe.max_width = f32::INFINITY;
    text.content
        .split_whitespace()
        .map(|word| {
            probe.content = word.to_owned();
            measure(&probe).width
        })
        .fold(0.0, f32::max)
}

/// The bounds `Frame::fill_text` will lay the text out in.
fn measure(text: &canvas::Text) -> Size {
    use advanced_text::Paragraph as _;

    type Layout = <Renderer as advanced_text::Renderer>::Paragraph;
    Layout::with_text(advanced_text::Text {
        content: text.content.as_str(),
        bounds: Size::new(text.max_width, f32::INFINITY),
        size: text.size,
        line_height: text.line_height,
        font: text.font,
        align_x: text.align_x,
        align_y: text.align_y,
        shaping: text.shaping,
        wrapping: advanced_text::Wrapping::default(),
    })
    .min_bounds()
}
