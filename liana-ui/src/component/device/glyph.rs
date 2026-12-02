//! Each model's own outline, for the row that names it (decided 2026-11-30,
//! the iPhone app's `DeviceModelGlyph`): the shape of the product, so the
//! devices read apart at a glance. The Nano Gen5 is a slim slab with its
//! side button, the Flex squarer with its chin, the Stax tall with its
//! spine, the Nano X a stick with its two buttons, the Nova a stick on end
//! with its plug and touch edges, the Krux a box with its camera lens over a
//! small screen: the iPhone app's own. The BitBox02 and the BitBox brand's
//! row carry the Nova's outline, since the two look alike. The Nano S Plus,
//! the Coldcard, the Jade and the Specter are drawn in the same hand. A
//! Ledger of unknown model is the plain slab, and Ledger has a mark of its
//! own for its row in the list.
//!
//! Line drawings in the tile's own colour, never the products' colours.

use iced::{
    mouse,
    widget::canvas::{self, Canvas, Frame, LineCap, Path, Stroke},
    Color, Point, Rectangle, Renderer, Size,
};

use super::model::{Brand, Model};
use crate::{theme::Theme, widget::Element};

/// The outline's side, inside the row's tile.
pub const SIZE: f32 = 30.0;
const STROKE: f32 = 1.6;
/// The outlines are laid out in a 40 by 40 box.
const BOX: f32 = 40.0;

/// What an outline shows: a product, or a brand over its products.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Glyph {
    Model(Model),
    /// A brand with several products: its own mark, never one product's
    /// outline, which belongs to that product's row.
    Brand(Brand),
}

/// The outline. `muted` draws it in the quiet tile colour: a device that is
/// not connected.
pub fn glyph<'a, M: 'a>(glyph: Glyph, muted: bool) -> Element<'a, M> {
    Canvas::<Outline, M, Theme, Renderer>::new(Outline { glyph, muted })
        .width(SIZE)
        .height(SIZE)
        .into()
}

struct Outline {
    glyph: Glyph,
    muted: bool,
}

impl<M> canvas::Program<M, Theme, Renderer> for Outline {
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
        let tones = &theme.colors.tile_tones;
        let color = if self.muted {
            tones.muted.fg
        } else {
            tones.accent.fg
        };
        let mut pen = Pen {
            frame: &mut frame,
            k: bounds.width / BOX,
            color,
        };
        match self.glyph {
            Glyph::Model(model) => pen.model(model),
            Glyph::Brand(brand) => pen.brand(brand),
        }
        vec![frame.into_geometry()]
    }
}

struct Pen<'a> {
    frame: &'a mut Frame,
    k: f32,
    color: Color,
}

impl Pen<'_> {
    fn rect(&self, x: f32, y: f32, w: f32, h: f32, r: f32) -> Path {
        let k = self.k;
        Path::rounded_rectangle(
            Point::new(x * k, y * k),
            Size::new(w * k, h * k),
            (r * k).into(),
        )
    }

    /// The body, outlined.
    fn outline(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32) {
        let stroke = Stroke::default()
            .with_color(self.color)
            .with_width(STROKE * self.k);
        self.frame.stroke(&self.rect(x, y, w, h, r), stroke);
    }

    /// The screen, a tint.
    fn tint(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32) {
        let tint = Color {
            a: 0.3,
            ..self.color
        };
        self.frame.fill(&self.rect(x, y, w, h, r), tint);
    }

    /// A part that tells one model from another, filled.
    fn solid(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32) {
        self.frame.fill(&self.rect(x, y, w, h, r), self.color);
    }

    fn line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32) {
        let k = self.k;
        self.frame.stroke(
            &Path::line(Point::new(x1 * k, y1 * k), Point::new(x2 * k, y2 * k)),
            Stroke {
                line_cap: LineCap::Round,
                ..Stroke::default()
                    .with_color(self.color)
                    .with_width(STROKE * k)
            },
        );
    }
}

impl Pen<'_> {
    fn circle(&mut self, cx: f32, cy: f32, r: f32, filled: bool) {
        let k = self.k;
        let path = Path::circle(Point::new(cx * k, cy * k), r * k);
        if filled {
            self.frame.fill(&path, self.color);
        } else {
            self.frame.stroke(
                &path,
                Stroke::default()
                    .with_color(self.color)
                    .with_width(STROKE * k),
            );
        }
    }

    fn polyline(&mut self, points: &[(f32, f32)], close: bool) {
        let k = self.k;
        let path = Path::new(|b| {
            for (i, (x, y)) in points.iter().enumerate() {
                if i == 0 {
                    b.move_to(Point::new(x * k, y * k));
                } else {
                    b.line_to(Point::new(x * k, y * k));
                }
            }
            if close {
                b.close();
            }
        });
        self.frame.stroke(
            &path,
            Stroke {
                line_cap: LineCap::Square,
                ..Stroke::default()
                    .with_color(self.color)
                    .with_width(STROKE * k)
            },
        );
    }

    /// The first five are the iPhone app's outlines, and the Krux's; the
    /// others are drawn in the same hand (decided 2026-11-30).
    fn model(&mut self, model: Model) {
        match model {
            Model::LedgerGen5 => {
                self.outline(11.0, 4.0, 18.0, 32.0, 3.5);
                self.tint(13.5, 7.0, 13.0, 22.0, 1.5);
                self.solid(29.6, 12.0, 1.8, 6.0, 0.9);
            }
            Model::LedgerFlex => {
                self.outline(8.0, 5.0, 24.0, 30.0, 3.5);
                self.tint(10.5, 7.5, 19.0, 19.0, 1.5);
                self.solid(10.5, 28.5, 19.0, 4.0, 1.0);
            }
            Model::LedgerStax => {
                self.outline(9.0, 3.0, 22.0, 34.0, 3.5);
                self.tint(11.5, 5.5, 13.5, 29.0, 1.5);
                self.solid(26.0, 5.5, 2.6, 29.0, 1.3);
            }
            Model::LedgerNanoX => {
                self.outline(3.0, 14.0, 34.0, 12.0, 6.0);
                self.tint(13.0, 17.0, 12.0, 6.0, 1.0);
                self.solid(7.5, 12.2, 3.5, 2.2, 1.1);
                self.solid(29.0, 12.2, 3.5, 2.2, 1.1);
            }
            // The smaller stick: squarer ends, its two buttons wide on the
            // top edge.
            Model::LedgerNanoSPlus => {
                self.outline(5.0, 15.0, 30.0, 11.0, 2.5);
                self.tint(12.5, 18.0, 13.0, 5.0, 1.0);
                self.solid(8.0, 12.6, 6.0, 2.4, 1.0);
                self.solid(26.0, 12.6, 6.0, 2.4, 1.0);
            }
            Model::BitBoxNova => {
                self.outline(13.0, 3.0, 14.0, 28.0, 3.0);
                self.tint(15.5, 6.0, 9.0, 7.0, 1.0);
                self.line(12.2, 17.0, 12.2, 24.0);
                self.line(27.8, 17.0, 27.8, 24.0);
                self.outline(16.5, 31.0, 7.0, 5.0, 1.5);
            }
            // The same outline as the Nova's: the two look alike (decided
            // 2026-11-30).
            Model::BitBox02 => self.model(Model::BitBoxNova),
            Model::Ledger => {
                self.outline(5.0, 9.0, 30.0, 22.0, 4.0);
                self.tint(8.5, 12.5, 19.0, 15.0, 1.5);
            }
            // Talia: the Q, wide: its screen over a keyboard (decided
            // 2026-12-01).
            Model::ColdcardQ => {
                self.outline(5.0, 7.0, 30.0, 27.0, 3.0);
                self.tint(8.0, 10.0, 24.0, 9.0, 1.0);
                for cy in [23.0, 26.5, 30.0] {
                    for cx in [10.0, 14.0, 18.0, 22.0, 26.0, 30.0] {
                        self.circle(cx, cy, 0.9, true);
                    }
                }
            }
            // A calculator: a wide screen over four rows of keys. A
            // Coldcard of unknown model is drawn so too.
            Model::ColdcardMk4 | Model::Coldcard => {
                self.outline(11.0, 3.0, 18.0, 34.0, 3.0);
                self.tint(13.5, 6.0, 13.0, 8.0, 1.0);
                for cy in [18.5, 22.8, 27.1, 31.4] {
                    for cx in [15.6, 20.0, 24.4] {
                        self.circle(cx, cy, 1.1, true);
                    }
                }
            }
            // A small handset: its screen, the wheel under it.
            Model::Jade => {
                self.outline(10.0, 5.0, 20.0, 30.0, 4.5);
                self.tint(12.5, 8.0, 15.0, 14.0, 1.5);
                self.circle(20.0, 28.5, 3.0, false);
                self.circle(20.0, 28.5, 0.9, true);
            }
            // Talia: the Jade Plus, held as it is read: a wide screen, its
            // front button beside it, its two buttons on the top edge
            // (decided 2026-12-01).
            Model::JadePlus => {
                self.outline(4.0, 12.0, 32.0, 18.0, 3.5);
                self.tint(7.0, 15.0, 19.0, 12.0, 1.5);
                self.circle(31.0, 21.0, 2.2, false);
                self.solid(22.5, 9.8, 4.0, 2.2, 1.0);
                self.solid(28.0, 9.8, 4.0, 2.2, 1.0);
            }
            // A bare board: one large touchscreen, its plug at the foot.
            Model::Specter => {
                self.outline(8.0, 4.0, 24.0, 29.0, 2.0);
                self.tint(10.5, 6.5, 19.0, 24.0, 1.0);
                self.solid(16.5, 33.0, 7.0, 3.0, 1.0);
            }
            // A box with its camera lens over a small screen.
            Model::Krux => {
                self.outline(10.0, 4.0, 20.0, 32.0, 3.5);
                self.circle(20.0, 12.0, 4.4, false);
                self.circle(20.0, 12.0, 1.9, true);
                self.tint(12.5, 20.0, 15.0, 13.0, 1.5);
            }
        }
    }

    fn brand(&mut self, brand: Brand) {
        match brand {
            // Four corners round an L.
            Brand::Ledger => {
                let (c, half, arm) = (20.0, 11.0, 6.0);
                for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                    self.polyline(
                        &[
                            (c + sx * half, c + sy * (half - arm)),
                            (c + sx * half, c + sy * half),
                            (c + sx * (half - arm), c + sy * half),
                        ],
                        false,
                    );
                }
                self.polyline(&[(17.4, 15.4), (17.4, 24.6), (22.6, 24.6)], false);
            }
            // The Nova's outline, the iPhone app's: every BitBox looks
            // like it (decided 2026-11-30).
            Brand::BitBox => self.model(Model::BitBoxNova),
            Brand::Coldcard => self.model(Model::Coldcard),
            Brand::Jade => self.model(Model::Jade),
            Brand::Specter => self.model(Model::Specter),
            Brand::Krux => self.model(Model::Krux),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::model::MODELS;

    #[test]
    fn every_model_has_an_outline_of_its_own() {
        // Compiles only while `Pen::model` matches every model; the list,
        // the unknown Ledger and the unknown Coldcard are all drawn.
        assert_eq!(MODELS.len() + 2, 15);
    }
}
