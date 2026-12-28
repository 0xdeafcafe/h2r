//! One tint, temperature and brightness over a whole sky, with every piece of
//! it kept where and as it is.

use serde::{Deserialize, Serialize};

use crate::doc::{Backdrop, Kind, Sky};
use crate::now::luma;
use crate::{Colour, Vec3, times};

/// What all of a sky is multiplied by.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Wash {
    pub tint: Vec3,
    /// -100 is cold, 100 warm. It changes the hue and not how bright it is.
    pub warmth: f32,
    pub bright: f32,
}

impl Default for Wash {
    fn default() -> Wash {
        Wash { tint: [1.0; 3], warmth: 0.0, bright: 1.0 }
    }
}

/// How far red goes up and blue down at 100, in powers of two.
const WARMEST: f32 = 0.5;

impl Wash {
    /// It as one colour, in linear light.
    pub fn colour(&self) -> Vec3 {
        let by = self.warmth.clamp(-100.0, 100.0) / 100.0 * WARMEST;
        let warm = [by.exp2(), 1.0, (-by).exp2()];
        let even = self.bright.max(0.0) / luma(warm);
        times(self.tint, warm).map(|v| v.max(0.0) * even)
    }
}

/// `had` times `by`, at each hour it has.
fn dyed(had: &Colour, by: Vec3) -> Colour {
    let mut next = had.clone();
    match &mut next {
        Colour::Fixed(value) => *value = times(*value, by),
        Colour::Curve(curve) => {
            for n in 0..curve.keys().len() {
                let value = times(curve.keys()[n].value, by);
                // A finite colour is one a key takes.
                let _ = curve.set_value(n, value);
            }
        }
    }
    next
}

impl Sky {
    /// It with `wash` over its pieces, its picture, its ring and its planets. How much each hides stays, so nothing shows
    /// through that did not. Colours painted behind, clouds, stars and moons
    /// are left: those have the light of their own hour.
    pub fn washed(&self, wash: &Wash) -> Sky {
        let by = wash.colour();
        let mut next = self.clone();
        if by == [1.0; 3] {
            return next;
        }
        if let Backdrop::Picture(picture) = &mut next.backdrop {
            picture.tint = dyed(&picture.tint, by);
        }
        for layer in &mut next.layers {
            if let Kind::Piece(_) | Kind::Ring(_) | Kind::Planet(_) | Kind::Far(_) = layer.kind {
                layer.tint = dyed(&layer.tint, by);
            }
        }
        next
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Cut, Layer, Piece};

    fn with_a_piece() -> Sky {
        let hill = Piece::new(Cut::Own { mesh: "hill".into() }, [100.0, 0.0, 5.0]);
        let mut sky = Sky::default();
        sky.layers.push(Layer { tint: [0.5, 0.4, 0.2].into(), ..Layer::new("hill", Kind::Piece(hill)) });
        sky
    }

    #[test]
    fn a_plain_wash_changes_nothing() {
        assert_eq!(with_a_piece().washed(&Wash::default()), with_a_piece());
    }

    #[test]
    fn a_wash_keeps_every_piece_and_only_its_tint_moves() {
        let sky = with_a_piece();
        let half = Wash { bright: 0.5, ..Wash::default() };
        let next = sky.washed(&half);
        assert_eq!(next.layers.len(), sky.layers.len());
        let (was, is) = (sky.layer("hill").unwrap(), next.layer("hill").unwrap());
        assert_eq!((&was.kind, &was.strength), (&is.kind, &is.strength));
        assert_eq!(is.tint, Colour::from([0.25, 0.2, 0.1]));
        assert_eq!((next.layer("stars"), &next.backdrop), (sky.layer("stars"), &sky.backdrop));
    }

    #[test]
    fn warmth_changes_the_hue_and_not_how_bright_it_is() {
        for warmth in [-100.0, -30.0, 40.0, 100.0] {
            let [r, g, b] = Wash { warmth, ..Wash::default() }.colour();
            assert!((luma([r, g, b]) - 1.0).abs() < 1e-5);
            assert_eq!(warmth > 0.0, r > b);
        }
    }
}
