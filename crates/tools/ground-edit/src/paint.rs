//! What the ground is made of: its materials, the paint put on by hand, and
//! the weights the game draws.
//!
//! Two things are kept apart. The rules ([`crate::rules`]) say what a cell is
//! from the shape of the ground, and are worked out again whenever that
//! changes. Hand paint is stored on its own, a share of the cell for each
//! material, and lies over the rules: what it does not cover shows them. So a
//! rule never wipes hand paint, and taking hand paint off gives the cell back
//! to the rules.
//!
//! A cell's weights are whole numbers that always add up to [`FULL`]. The
//! game blends paint across the edge of two blocks only when both name the
//! same materials, so the whole ground has one list, of as many as a patch
//! holds, and every block names all of it.

use serde::{Deserialize, Serialize};

use surface_materials::Kind;
use surface_materials::lay::{self, Lay, MOST_TIMES};

use crate::area::Area;
use crate::rules::{MAX_RULES, Rule};
use crate::sheet::{Draft, Ground};
use crate::{Result, bad, within};

/// The most materials a ground has: what one of the game's patches blends.
pub const MAX_MATERIALS: usize = 4;
/// The longest name of a material the game takes.
pub const MAX_NAME: usize = 128;
/// What a cell's weights add up to.
pub const FULL: u8 = 255;

/// A share of a cell for each material, in the order of
/// [`Paint::materials`].
pub type Weights = [u8; MAX_MATERIALS];

fn one() -> f32 {
    1.0
}

pub(crate) fn yes() -> bool {
    true
}

/// A material of the ground.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Material {
    /// As the running game names it: `starter/<name>`, `shad:<tag path>` or
    /// `dev`.
    pub name: String,
    /// Off, the ground looks as if it had never been painted with this one.
    /// Its rules and hand paint are kept.
    #[serde(default = "yes")]
    pub shown: bool,
    /// How often its picture repeats along a square of ground
    /// ([`surface_materials::ground::TILE`]). `None` is as it comes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub times: Option<u8>,
    /// Quarter turns of its picture, 0 to 3.
    #[serde(default, skip_serializing_if = "no_turn")]
    pub turns: u8,
    /// What it sounds like underfoot in a built map. `None` is what it is a
    /// picture of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sounds: Option<Kind>,
}

fn no_turn(turns: &u8) -> bool {
    *turns == 0
}

impl Material {
    pub fn new(name: impl Into<String>) -> Material {
        Material { name: name.into(), shown: true, times: None, turns: 0, sounds: None }
    }

    /// Its name for what draws it, which says how its picture lies.
    pub fn drawn(&self) -> String {
        // The plain material is drawn with no picture.
        if self.name == "dev" {
            return self.name.clone();
        }
        lay::write(&self.name, Lay { times: self.times, turns: self.turns })
    }
}

/// The materials of a ground and the rules that lay them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Paint {
    /// 1 to [`MAX_MATERIALS`]. The first is everything no rule and no hand
    /// has painted.
    pub materials: Vec<Material>,
    /// From the bottom up: a later rule paints over an earlier one.
    #[serde(default)]
    pub rules: Vec<Rule>,
}

impl Default for Paint {
    /// The game's own plain material.
    fn default() -> Paint {
        Paint { materials: vec![Material::new("dev")], rules: Vec::new() }
    }
}

impl Paint {
    /// Materials with no rules.
    pub fn new(names: impl IntoIterator<Item = impl Into<String>>) -> Paint {
        Paint { materials: names.into_iter().map(Material::new).collect(), rules: Vec::new() }
    }

    /// A material's place in the list.
    pub fn find(&self, name: &str) -> Option<usize> {
        self.materials.iter().position(|m| m.name == name)
    }

    fn check(&self) -> Result<()> {
        let n = self.materials.len();
        if !(1..=MAX_MATERIALS).contains(&n) {
            return Err(bad("materials", format!("{n}; the game's ground holds 1 to {MAX_MATERIALS}")));
        }
        for (k, m) in self.materials.iter().enumerate() {
            if m.name.is_empty() || m.drawn().len() > MAX_NAME {
                return Err(bad("materials", format!("a name takes 1 to {MAX_NAME} characters")));
            }
            if m.times.is_some_and(|n| !(1..=MOST_TIMES).contains(&n)) {
                return Err(bad("texture size", format!("it repeats 1 to {MOST_TIMES} times in a square of ground")));
            }
            if m.turns > 3 {
                return Err(bad("texture turn", "it takes 0 to 3 quarter turns"));
            }
            if self.find(&m.name) != Some(k) {
                return Err(bad("materials", format!("\"{}\" is there twice", m.name)));
            }
        }
        if !self.materials[0].shown {
            return Err(bad("materials", format!("\"{}\" is what shows where nothing else does", self.materials[0].name)));
        }
        if self.rules.len() > MAX_RULES {
            return Err(bad("rules", format!("{}; a ground takes up to {MAX_RULES}", self.rules.len())));
        }
        self.rules.iter().try_for_each(|r| r.check(n))
    }

    /// The weights of a cell the rules make `ruled` (which adds up to 1) and
    /// a hand has painted with `hand`.
    pub(crate) fn mix(&self, ruled: [f64; MAX_MATERIALS], hand: Weights) -> Weights {
        let shown = |k: usize| self.materials.get(k).is_some_and(|m| m.shown);
        let hand: [f64; MAX_MATERIALS] = std::array::from_fn(|k| if shown(k) { f64::from(hand[k]) } else { 0.0 });
        let bare = f64::from(FULL) - hand.iter().sum::<f64>();
        share(std::array::from_fn(|k| hand[k] + ruled[k] * bare))
    }

    /// Hand paint of nothing but one material, or with `None` no hand paint.
    fn only(&self, material: Option<usize>) -> Result<Weights> {
        let mut out = Weights::default();
        let Some(k) = material else { return Ok(out) };
        let Some(m) = self.materials.get(k) else {
            return Err(bad("paint", format!("there is no material {k}; the ground has {}", self.materials.len())));
        };
        if !m.shown {
            return Err(bad("paint", format!("\"{}\" is hidden", m.name)));
        }
        out[k] = FULL;
        Ok(out)
    }
}

/// `values`, which add up to [`FULL`], as whole numbers that do too: each
/// rounded down, and what is left given to those that lost the most. Between
/// equals the first in the list gets it.
fn share<const N: usize>(values: [f64; N]) -> [u8; N] {
    let mut out = values.map(|v| v.max(0.0).floor() as u8);
    let mut lost: [f64; N] = std::array::from_fn(|k| values[k] - f64::from(out[k]));
    for _ in out.iter().map(|&v| u32::from(v)).sum::<u32>()..u32::from(FULL) {
        let most = (1..N).fold(0, |best, k| if lost[k] > lost[best] { k } else { best });
        out[most] = out[most].saturating_add(1);
        lost[most] -= 1.0;
    }
    out
}

/// Hand paint `w` of the way (0 to 1) from `a` to `b`.
pub(crate) fn toward(a: Weights, b: Weights, w: f64) -> Weights {
    // What the hand leaves to the rules moves with the rest.
    let whole = |v: Weights| -> [f64; MAX_MATERIALS + 1] {
        let left = f64::from(FULL) - v.iter().map(|&x| f64::from(x)).sum::<f64>();
        std::array::from_fn(|k| v.get(k).map_or(left, |&x| f64::from(x)))
    };
    let (a, b) = (whole(a), whole(b));
    let out = share::<{ MAX_MATERIALS + 1 }>(std::array::from_fn(|k| a[k] + (b[k] - a[k]) * w));
    std::array::from_fn(|k| out[k])
}

/// The paint of a [`Ground`].
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Coat {
    pub paint: Paint,
    /// A cell's hand paint. It adds up to [`FULL`] at most.
    pub hand: Vec<Weights>,
    /// What each cell is, rules and hand together. Follows everything else.
    pub mix: Vec<Weights>,
}

impl Coat {
    pub fn new(cells: usize) -> Coat {
        Coat { paint: Paint::default(), hand: vec![[0; MAX_MATERIALS]; cells], mix: vec![[FULL, 0, 0, 0]; cells] }
    }
}

/// Gives the ground its materials and rules. Hand paint stays with the
/// material it was made with, wherever that is in the new list, and goes with
/// one that is no longer there.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Repaint {
    pub paint: Paint,
    /// Pairs of names, one from the old list and one from the new: hand paint
    /// in the first becomes the second.
    #[serde(default)]
    pub swap: Vec<[String; 2]>,
}

impl Repaint {
    pub(crate) fn draft(&self, base: &Ground) -> Result<Draft> {
        self.paint.check()?;
        let old = &base.coat().paint;
        for [from, to] in &self.swap {
            if old.find(from).is_none() || self.paint.find(to).is_none() {
                return Err(bad("swap", format!("\"{from}\" is not on the ground, or \"{to}\" is not in the new list")));
            }
        }
        let to: Vec<Option<usize>> = old
            .materials
            .iter()
            .map(|m| {
                let name = self.swap.iter().find(|s| s[0] == m.name).map_or(&m.name, |s| &s[1]);
                self.paint.find(name)
            })
            .collect();
        let mut out = Draft { paint: Some(self.paint.clone()), visited: base.coat().hand.len(), ..Draft::default() };
        for (i, hand) in base.coat().hand.iter().enumerate() {
            let mut moved = Weights::default();
            for (k, to) in to.iter().enumerate() {
                if let Some(to) = to {
                    moved[*to] += hand[k];
                }
            }
            if moved != *hand {
                out.hand.push((i as u32, moved));
            }
        }
        Ok(out)
    }
}

/// Paints an area by hand.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fill {
    pub area: Area,
    /// How far in from the area's edge it fades, in world units.
    #[serde(default)]
    pub soft: f32,
    /// Its place in [`Paint::materials`]. With none, hand paint comes off and
    /// the rules show again.
    #[serde(default)]
    pub material: Option<usize>,
    /// 0 to 1.
    #[serde(default = "one")]
    pub strength: f32,
}

impl Fill {
    pub(crate) fn draft(&self, base: &Ground) -> Result<Draft> {
        let shape = self.area.shape()?;
        let soft = within("fill edge", self.soft, 0.0, 1_024.0)?;
        let strength = within("fill strength", self.strength, 0.0, 1.0)?;
        let full = base.only(self.material)?;
        let mut out = Draft::default();
        let (lo, hi) = shape.bounds(base);
        for [c, r] in base.cells_in(lo, hi) {
            out.visited += 1;
            let w = shape.weight(base.cell_middle([c, r]), soft) * strength;
            if w > 0.0 {
                let i = base.cell_index(c, r);
                out.hand.push((i as u32, toward(base.coat().hand[i], full, w)));
            }
        }
        Ok(out)
    }
}

impl Ground {
    /// The materials and rules.
    pub fn paint(&self) -> &Paint {
        &self.coat().paint
    }

    /// What cell `(c, r)` is made of. It adds up to [`FULL`].
    pub fn weights(&self, c: usize, r: usize) -> Weights {
        self.coat().mix[self.cell_index(c, r)]
    }

    /// What was painted on cell `(c, r)` by hand; the rest up to [`FULL`] is
    /// the rules'.
    pub fn hand_paint(&self, c: usize, r: usize) -> Weights {
        self.coat().hand[self.cell_index(c, r)]
    }

    /// The material a world place is most, as its place in
    /// [`Paint::materials`]: what the game takes for footsteps and bullet
    /// marks, and what [`crate::Built::polygons`] asks for. A cell that is a
    /// hole or a join's still has paint: the strip at a join is made of it.
    /// `None` off the sheet.
    pub fn material_at(&self, at: [f32; 2]) -> Option<usize> {
        let (_, [c, r]) = self.cell_and_part(at.map(f64::from))?;
        let w = self.weights(c, r);
        Some((1..MAX_MATERIALS).fold(0, |best, k| if w[k] > w[best] { k } else { best }))
    }

    /// What the cells up to `reach` from `(c, r)` are on average, nearer ones
    /// counting more. Whole-number sums, so the order of adding does not
    /// matter.
    pub(crate) fn paint_round(&self, c: usize, r: usize, reach: usize) -> Weights {
        let [wide, deep] = self.cells();
        let (mut sums, mut total) = ([0u32; MAX_MATERIALS], 0u32);
        for y in r.saturating_sub(reach)..=(r + reach).min(deep - 1) {
            for x in c.saturating_sub(reach)..=(c + reach).min(wide - 1) {
                let w = ((reach + 1 - x.abs_diff(c)) * (reach + 1 - y.abs_diff(r))) as u32;
                for (sum, part) in sums.iter_mut().zip(self.weights(x, y)) {
                    *sum += w * u32::from(part);
                }
                total += w;
            }
        }
        share(sums.map(|sum| f64::from(sum) / f64::from(total)))
    }

    pub(crate) fn only(&self, material: Option<usize>) -> Result<Weights> {
        self.coat().paint.only(material)
    }
}
