//! Each model's own outline, for the row that names it (decided 2026-11-30,
//! the iPhone app's `DeviceModelGlyph`): the shape of the product, so the
//! Ledgers read apart at a glance. The Nano Gen5 is a slim slab with its
//! side button, the Flex squarer with its chin, the Stax tall with its
//! spine, the Nano X a stick with its two buttons, the Nova a stick on end
//! with its plug and touch edges. A Ledger of unknown model is the plain
//! slab.
//!
//! Line drawings in the tile's own colour, never the products' colours. A
//! model without an outline has none: its row shows its name alone.

use iced::{
    mouse,
    widget::canvas::{self, Canvas, Frame, LineCap, Path, Stroke},
    Color, Point, Rectangle, Renderer, Size,
};

use super::model::Model;
use crate::{theme::Theme, widget::Element};

/// The outline's side, inside the row's tile.
pub const SIZE: f32 = 30.0;
const STROKE: f32 = 1.6;
/// The outlines are laid out in a 40 by 40 box.
const BOX: f32 = 40.0;

/// Whether the iPhone app draws this model's outline.
pub fn has_glyph(model: Model) -> bool {
    !matches!(
        model,
        Model::LedgerNanoSPlus | Model::BitBox02 | Model::Coldcard | Model::Jade | Model::Specter
    )
}

/// The outline, or nothing for a model without one. `muted` draws it in the
/// quiet tile colour: a device that is not connected.
pub fn glyph<'a, M: 'a>(model: Model, muted: bool) -> Option<Element<'a, M>> {
    has_glyph(model).then(|| {
        Canvas::<Glyph, M, Theme, Renderer>::new(Glyph { model, muted })
            .width(SIZE)
            .height(SIZE)
            .into()
    })
}

struct Glyph {
    model: Model,
    muted: bool,
}

impl<M> canvas::Program<M, Theme, Renderer> for Glyph {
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
        match self.model {
            Model::LedgerGen5 => {
                pen.outline(11.0, 4.0, 18.0, 32.0, 3.5);
                pen.tint(13.5, 7.0, 13.0, 22.0, 1.5);
                pen.solid(29.6, 12.0, 1.8, 6.0, 0.9);
            }
            Model::LedgerFlex => {
                pen.outline(8.0, 5.0, 24.0, 30.0, 3.5);
                pen.tint(10.5, 7.5, 19.0, 19.0, 1.5);
                pen.solid(10.5, 28.5, 19.0, 4.0, 1.0);
            }
            Model::LedgerStax => {
                pen.outline(9.0, 3.0, 22.0, 34.0, 3.5);
                pen.tint(11.5, 5.5, 13.5, 29.0, 1.5);
                pen.solid(26.0, 5.5, 2.6, 29.0, 1.3);
            }
            Model::LedgerNanoX => {
                pen.outline(3.0, 14.0, 34.0, 12.0, 6.0);
                pen.tint(13.0, 17.0, 12.0, 6.0, 1.0);
                pen.solid(7.5, 12.2, 3.5, 2.2, 1.1);
                pen.solid(29.0, 12.2, 3.5, 2.2, 1.1);
            }
            Model::BitBoxNova => {
                pen.outline(13.0, 3.0, 14.0, 28.0, 3.0);
                pen.tint(15.5, 6.0, 9.0, 7.0, 1.0);
                pen.line(12.2, 17.0, 12.2, 24.0);
                pen.line(27.8, 17.0, 27.8, 24.0);
                pen.outline(16.5, 31.0, 7.0, 5.0, 1.5);
            }
            Model::Ledger => {
                pen.outline(5.0, 9.0, 30.0, 22.0, 4.0);
                pen.tint(8.5, 12.5, 19.0, 15.0, 1.5);
            }
            Model::LedgerNanoSPlus
            | Model::BitBox02
            | Model::Coldcard
            | Model::Jade
            | Model::Specter => {}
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

#[cfg(test)]
mod tests {
    use super::super::model::MODELS;
    use super::*;

    #[test]
    fn a_model_with_a_drawing_has_an_outline() {
        for model in MODELS.into_iter().chain([Model::Ledger]) {
            if model.drawing().is_some() {
                assert!(has_glyph(model), "{model:?}");
            }
        }
    }
}
