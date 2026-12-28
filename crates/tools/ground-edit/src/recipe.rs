//! A ground as a package keeps it: where the sheet is and the steps that made
//! it, not the heights. The same steps give the same bits on every machine, a
//! step is a few numbers where a map of heights is megabytes, and a person
//! can read what was done.

use serde::{Deserialize, Serialize};

use crate::area::Area;
use crate::cave::Cave;
use crate::look::{Look, Offer};
use crate::op::Op;
use crate::paint::Paint;
use crate::pools::Stretch;
use crate::regenerate::{Regenerate, Style};
use crate::resize::Resize;
use crate::sheet::{Ground, MAX_BLOCKS, SIZE};
use crate::{Result, bad};

/// Where a package keeps it: `sources/<map>/terrain.json`.
pub const FILE: &str = "terrain.json";
/// How far past the old edge new land is wholly its own, in world units.
const JOINED: f32 = 12.0;

/// One step of Undo: what it is called, and what it did. A step has more than
/// one op when both halves of a map change together.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Step {
    pub name: String,
    pub ops: Vec<Op>,
    /// The level was made with it, and nobody did it: Undo stops after it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub made: bool,
}

impl Step {
    pub fn new(name: impl Into<String>, ops: Vec<Op>) -> Step {
        Step { name: name.into(), ops, made: false }
    }
}

/// Level ground at a height, and every step since.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Recipe {
    /// The lattice cell of the block with the least x and y; a block is 32
    /// units.
    pub at: [i32; 2],
    /// Blocks along x and y.
    pub blocks: [usize; 2],
    /// The height it starts at, in world units.
    #[serde(default)]
    pub z: f32,
    #[serde(default)]
    pub steps: Vec<Step>,
    /// Where the level's lakes, rivers and pools stand on it when every step
    /// is done ([`Ground::set_pools`]). It follows from them and the steps;
    /// it is here for whoever has only this file.
    #[serde(default)]
    pub pools: Vec<Stretch>,
}

impl Recipe {
    /// Level ground under everything from `lo` to `hi`, at the lowest of it.
    /// Too much for one sheet is cut to the blocks round the middle.
    pub fn under(lo: [f32; 3], hi: [f32; 3]) -> Recipe {
        let side = (MAX_BLOCKS as f64).sqrt() as i32;
        let mut at = [0; 2];
        let mut blocks = [0; 2];
        for a in 0..2 {
            let first = (f64::from(lo[a]) / SIZE).floor() as i32;
            let last = ((f64::from(hi[a]) / SIZE).ceil() as i32).max(first + 1);
            let n = (last - first).min(side);
            at[a] = first + (last - first - n) / 2;
            blocks[a] = n as usize;
        }
        Recipe { at, blocks, z: lo[2], steps: Vec::new(), pools: Vec::new() }
    }

    /// The caves its steps leave. Where a mirror took some to the other half
    /// that takes making the ground.
    pub fn caves(&self) -> Vec<Cave> {
        let mut ops = self.steps.iter().flat_map(|s| &s.ops);
        if ops.any(|op| matches!(op, Op::Cave(_)))
            && ops.any(|op| matches!(op, Op::Mirror(_)))
            && let Ok(ground) = self.make()
        {
            return ground.caves().iter().map(|c| c.cave.clone()).collect();
        }
        let mut out: Vec<Cave> = Vec::new();
        for op in self.steps.iter().flat_map(|s| &s.ops) {
            let (id, dug) = match op {
                Op::Cave(c) => (&c.id, Some(c)),
                Op::Uncave { id } => (id, None),
                _ => continue,
            };
            out.retain(|c| c.id != *id);
            out.extend(dug.cloned());
        }
        out
    }

    /// What makes the sheet `to`: the new land is as the last new ground of
    /// the whole sheet was, of the same style and seed, going on from it. On
    /// ground that was never made anew it is as the ground at the edge.
    pub fn resized(&self, to: Resize) -> Vec<Op> {
        let mut lies = Resize { at: self.at, blocks: self.blocks };
        let mut made: Option<Regenerate> = None;
        for op in self.steps.iter().flat_map(|s| &s.ops) {
            match op {
                Op::Resize(r) => lies = *r,
                Op::Regenerate(r) if r.area == Area::All => {
                    // A coast's low ground is its sea, which is the sheet's.
                    let level = r.level.or((r.style != Style::Coast).then_some(self.z));
                    made = Some(Regenerate { level, laid_on: r.laid_on.or(Some(lies.corners())), ..r.clone() });
                }
                _ => {}
            }
        }
        let mut out = vec![Op::Resize(to)];
        if let Some(land) = made.filter(|_| to.past(&lies)) {
            let [from, end] = lies.corners();
            out.push(Op::Regenerate(Regenerate { area: Area::Outside { from, to: end }, soft: JOINED, ..land }));
        }
        out
    }

    /// The sheet before any step.
    pub fn bare(&self) -> Result<Ground> {
        Ground::flat(self.at, self.blocks, self.z)
    }

    /// The ground, every step done.
    pub fn make(&self) -> Result<Ground> {
        let mut ground = self.bare()?;
        self.go_on(&mut ground, 0)?;
        ground.set_pools(&self.pools)?;
        Ok(ground)
    }

    /// Does the steps from the one at `from` on `ground`, which has those
    /// before it, and says how many ops that was. For whoever adds step after
    /// step: the ground is that of [`Self::make`], short of the pools, with no
    /// step done twice. After a step that is refused it is of no use.
    pub fn go_on(&self, ground: &mut Ground, from: usize) -> Result<usize> {
        let mut done = 0;
        for (i, step) in self.steps.iter().enumerate().skip(from) {
            for op in &step.ops {
                ground.apply(op).map_err(|e| bad("steps", format!("step {} ({}): {e}", i + 1, step.name)))?;
                done += 1;
            }
        }
        Ok(done)
    }

    /// The same ground, as a new level starts with it: its steps so far are the
    /// level's own making ([`Step::made`]). One that has such steps already is
    /// as it was, with those done since a person's.
    #[must_use]
    pub fn as_made(mut self) -> Recipe {
        if !self.steps.iter().any(|s| s.made) {
            self.steps.iter_mut().for_each(|s| s.made = true);
        }
        self
    }

    /// The materials and rules its steps leave. Only a step of paint sets
    /// them, so the ground is not made to know them.
    fn paint(&self) -> Paint {
        let ops = self.steps.iter().flat_map(|s| &s.ops);
        let last = ops.rev().find_map(|op| match op {
            Op::Paint(p) => Some(p.paint.clone()),
            _ => None,
        });
        last.unwrap_or_default()
    }

    /// Lays `look`, of the disc's own ground, as the next step. The ground is
    /// not made for it: a step that cannot be done is refused by
    /// [`Self::make`].
    pub fn dressed(mut self, look: Look) -> Result<Recipe> {
        let offers: Vec<Offer> = look.offers();
        let dress = look.dress_over(&self.paint(), &offers)?;
        self.steps.push(Step::new("Look", vec![Op::Paint(dress.paint)]));
        Ok(self)
    }

    pub fn parse(text: &str) -> std::result::Result<Recipe, String> {
        serde_json::from_str(text).map_err(|e| e.to_string())
    }

    /// One step to a line, so two versions of a file compare step by step.
    pub fn text(&self) -> std::result::Result<String, String> {
        let line = |s: &Step| serde_json::to_string(s).map_err(|e| e.to_string());
        let steps: Vec<String> = self.steps.iter().map(line).collect::<std::result::Result<_, _>>()?;
        let (at, blocks, z) = (serde_json::json!(self.at), serde_json::json!(self.blocks), serde_json::json!(self.z));
        let body = if steps.is_empty() { String::new() } else { format!("\n{}\n", steps.join(",\n")) };
        let pools = if self.pools.is_empty() { String::new() } else { format!(",\"pools\":{}", serde_json::json!(self.pools)) };
        Ok(format!("{{\"at\":{at},\"blocks\":{blocks},\"z\":{z}{pools},\"steps\":[{body}]}}\n"))
    }
}
