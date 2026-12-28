//! The colour of a level's lamps under a mood. A lamp keeps how bright it is
//! and only its hue goes some way to the mood's, so that a room still has the
//! light it was made with; the stronger its own colour, the less it goes, and a
//! red light by a red base stays red.

use serde::{Deserialize, Serialize};

use crate::kinds::{Rgb, mixed};

/// The two colours a light tag of the level goes between.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lamp {
    /// Its tag, by its group and its path.
    pub tag: String,
    pub lower: Rgb,
    pub upper: Rgb,
}

/// How far a lamp with no colour of its own goes under the whole of a mood.
const MOST: f32 = 0.8;

fn bright(c: Rgb) -> f32 {
    c.into_iter().fold(0.0, f32::max)
}

/// How strong a colour is, 0 grey to 1.
fn strong(c: Rgb) -> f32 {
    let most = bright(c);
    if most <= 0.0 { 0.0 } else { 1.0 - c.into_iter().fold(most, f32::min) / most }
}

/// `c` so far on the way to the hue of `to`, as bright as it was.
fn towards(c: Rgb, to: Rgb, t: f32) -> Rgb {
    let (most, whole) = (bright(c), bright(to));
    if most <= 0.0 || whole <= 0.0 {
        return c;
    }
    mixed(c, to.map(|v| v / whole * most), MOST * (1.0 - strong(c)) * t)
}

/// The lamps there are `now` as they were `before` any mood. One that came
/// since is as it is.
pub fn based(before: &[Lamp], now: &[Lamp]) -> Vec<Lamp> {
    now.iter().map(|lamp| before.iter().find(|had| had.tag == lamp.tag).unwrap_or(lamp).clone()).collect()
}

/// `lamps` so far on the way to the hue of `to`.
pub fn lit(lamps: &[Lamp], to: Rgb, t: f32) -> Vec<Lamp> {
    let lit = |lamp: &Lamp| Lamp { tag: lamp.tag.clone(), lower: towards(lamp.lower, to, t), upper: towards(lamp.upper, to, t) };
    lamps.iter().map(lit).collect()
}

/// The hue most of `lamps` have together, at its brightest. None with no lamp
/// that shines.
pub fn hue(lamps: &[Lamp]) -> Option<Rgb> {
    let shining = lamps.iter().filter(|lamp| bright(lamp.upper) > 0.0);
    let sum = shining.fold([0.0f32; 3], |sum, lamp| std::array::from_fn(|c| sum[c] + lamp.upper[c] / bright(lamp.upper)));
    let most = bright(sum);
    (most > 0.0).then(|| sum.map(|v| v / most))
}

/// Whether a lamp that both have is of another colour now.
pub(crate) fn differs(left: &[Lamp], now: &[Lamp]) -> bool {
    now.iter().any(|lamp| left.iter().any(|had| had.tag == lamp.tag && had != lamp))
}
