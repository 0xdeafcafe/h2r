//! A building's picture, in its materials' average colours: as someone who
//! stands before it sees it, or from higher up.

use building_kit::geom::Vec3;
use building_kit::picture::{ANYWHERE, Paint, Pane, Rgb, View};

use crate::mass::{Axis, Mass};

/// How high the eyes of someone standing are.
const EYES: f32 = 0.62;
/// How far round a building its ground is drawn.
const ROUND: f32 = 60.0;

pub const SKY: Rgb = [112, 124, 138];
const EARTH: Rgb = [104, 98, 78];
const PAPER: Rgb = [30, 32, 36];
/// A material whose texture could not be read.
const PLAIN: Rgb = [176, 172, 164];
const OPEN: Rgb = [255, 70, 60];
const SEAM: Rgb = [250, 200, 70];

/// A building to be drawn.
#[derive(Copy, Clone, Debug)]
pub struct Card<'a> {
    pub mass: &'a Mass,
    /// The way its front looks.
    pub front: [f32; 2],
    /// By material.
    pub colours: &'a [Option<Rgb>],
}

impl Card<'_> {
    fn bounds(&self) -> [Vec3; 2] {
        // What is under the ground is not seen.
        let standing = self.mass.standing();
        standing.map_or_else(|| self.mass.bounds(), |(bounds, _)| bounds)
    }

    fn faces(&self, pane: &mut Pane, view: &View, lines: bool) {
        for s in &self.mass.skins {
            let own = self.colours.get(usize::from(s.material));
            let colour = own.copied().flatten().unwrap_or(PLAIN);
            let paint = Paint {
                colour,
                // The back of a face is the same thing in the dark.
                back: Some(colour.map(|c| (u16::from(c) * 2 / 5) as u8)),
                lines,
                within: ANYWHERE,
            };
            pane.face(view, s.points(), &paint);
        }
    }

    fn ground(&self, pane: &mut Pane, view: &View) {
        let [low, high] = self.bounds();
        let [x, y] = [low[0] - ROUND, low[1] - ROUND];
        let [u, v] = [high[0] + ROUND, high[1] + ROUND];
        let paint = Paint {
            colour: EARTH,
            back: None,
            lines: false,
            within: ANYWHERE,
        };
        pane.face(view, [[x, y, 0.0], [u, y, 0.0], [u, v, 0.0]], &paint);
        pane.face(view, [[x, y, 0.0], [u, v, 0.0], [x, v, 0.0]], &paint);
    }

    /// As someone who stands before it sees it.
    pub fn standing(&self, size: [usize; 2]) -> Pane {
        let mut pane = Pane::new(size, SKY);
        let [x, y] = self.front;
        let view = View::standing([x, y, 0.0], EYES, self.bounds(), size);
        self.ground(&mut pane, &view);
        self.faces(&mut pane, &view, false);
        pane
    }

    /// From higher up, a third of the way round from its front, with lines a
    /// unit apart, what is open in red and `seams` in yellow.
    pub fn above(&self, size: [usize; 2], seams: &[(Axis, f32)]) -> Pane {
        // The sine and cosine of 35 degrees.
        const TURN: [f32; 2] = [0.573_576_4, 0.819_152];
        let mut pane = Pane::new(size, PAPER);
        let ([x, y], [s, c]) = (self.front, TURN);
        let eye = [c * x - s * y, s * x + c * y, 0.5];
        let view = View::new(eye, self.bounds(), size);
        self.faces(&mut pane, &view, true);
        // Nothing under the ground shows.
        for [a, b] in &self.mass.open {
            if a[2].max(b[2]) > 0.0 {
                pane.line(&view, *a, *b, OPEN);
            }
        }
        for (axis, at) in seams {
            let sides = self.mass.at_cut(*axis, *at);
            for ([a, b], _) in &sides[0] {
                pane.line(&view, *a, *b, SEAM);
            }
        }
        pane
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Skin;
    use building_kit::Corner;

    #[test]
    fn a_building_is_drawn_on_the_ground_in_its_own_colours() {
        let corner = |position: Vec3| Corner {
            position,
            ..Default::default()
        };
        let mut mass = Mass::default();
        let wall = [[-4.0, 0.0, 0.0], [4.0, 0.0, 0.0], [0.0, 0.0, 6.0]];
        mass.skins.push(Skin {
            corners: wall.map(corner),
            material: 0,
            object: None,
        });
        let card = Card {
            mass: &mass,
            front: [0.0, -1.0],
            colours: &[Some([200, 40, 40])],
        };
        let size = [320, 200];
        let pane = card.standing(size);
        let middle = pane.pixel(size[0] / 2, size[1] / 2);
        assert!(middle[0] > 2 * middle[1], "{middle:?}");
        let ground = pane.pixel(size[0] / 2, size[1] - 4);
        assert!(ground[2] < ground[0] && ground != SKY, "{ground:?}");
        assert_eq!(pane.pixel(2, 2), SKY);
        assert_eq!(card.above(size, &[]).pixel(0, 0), PAPER);
    }
}
