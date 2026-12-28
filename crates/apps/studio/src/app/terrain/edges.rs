//! The Edge tool of Ground (docs/apps/studio/ground.md, "Larger and
//! smaller"): a side or a corner of the sheet is dragged out for more ground,
//! or in, by whole blocks. Nothing changes until the button comes up; the
//! chip says how large it would be and what would go. What the sheet becomes
//! is `ground_edit::resize`'s.

use ground_edit::sheet::{MAX_BLOCKS, SIZE};
use ground_edit::{Ground, Lost, Op, Resize, Run};
use scenario_edit::geometry::Vec3;

use super::{Gesture, Halves, Holding, ShapeTool, TerrainTool, caves};
use crate::viewport::desk::DeskMut;

/// The names of its step: with new land, and with ground cut off.
const LARGER: &str = "Larger ground";
const SMALLER: &str = "Smaller ground";
/// A press this near a second side, or an eighth of the way across, has the
/// corner, in world units.
const CORNER: f32 = 16.0;

/// Which ends of the sheet are in hand, along x and along y: -1 the west or
/// the south one, 1 the east or the north one, 0 neither.
pub type Ends = [i8; 2];

/// Blocks to add along x and along y, at the west or south end and at the
/// east or north one; below 0 they go.
pub type Added = [[i32; 2]; 2];

/// What a sheet of another size takes away.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Loses {
    pub ground: Lost,
    /// Placements that stand on ground that goes. They stay where they are.
    pub things: usize,
}

impl Loses {
    fn none(&self) -> bool {
        *self == Loses::default()
    }

    /// `Takes away 3 blocks of ground and Cave 1. 4 things there would stand
    /// over nothing`.
    pub fn words(&self) -> String {
        let of = |n: usize, one: &str| if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") };
        let mut goes = vec![format!("{} of ground", of(self.ground.blocks, "block"))];
        goes.extend(self.ground.caves.iter().map(|id| caves::title(id)));
        goes.extend(self.ground.joins.iter().map(|id| format!("the opening at {id}")));
        let last = goes.pop().unwrap_or_default();
        let goes = if goes.is_empty() { last } else { format!("{} and {last}", goes.join(", ")) };
        let things = match self.things {
            0 => String::new(),
            n => format!(". {} there would stand over nothing", of(n, "thing")),
        };
        format!("Takes away {goes}{things}")
    }
}

/// The side of the sheet nearest `at`, on it or off it, or the corner.
pub(super) fn nearest(ground: &Ground, at: [f32; 2]) -> Ends {
    let [lo, hi] = Resize::of(ground).corners();
    // How far in from its nearer end `at` is; below 0 it is past that.
    let near = [0, 1].map(|a| {
        let (low, high) = (at[a] - lo[a], hi[a] - at[a]);
        if low < high { (low, -1) } else { (high, 1) }
    });
    let first = usize::from(near[1].0 < near[0].0);
    [0, 1].map(|a| {
        let reach = ((hi[a] - lo[a]) / 8.0).min(CORNER);
        if a == first || near[a].0 <= reach { near[a].1 } else { 0 }
    })
}

/// `was` with so many blocks added; `None` when none would be left.
pub fn with(was: Resize, added: Added) -> Option<Resize> {
    let mut to = was;
    for a in 0..2 {
        let [low, high] = added[a];
        let many = i64::from(low) + i64::from(high) + was.blocks[a] as i64;
        to.blocks[a] = usize::try_from(many).ok().filter(|n| *n > 0)?;
        to.at[a] = was.at[a].checked_sub(low)?;
    }
    Some(to)
}

/// The sheet with `ends` of it dragged by `by` world units, and with `halves`
/// the ends across from them as well; and whether it would go on if a sheet
/// could be larger.
fn dragged(was: Resize, ends: Ends, halves: Halves, by: [f32; 2]) -> (Resize, bool) {
    let both = [matches!(halves, Halves::EastWest | Halves::HalfTurn), matches!(halves, Halves::NorthSouth | Halves::HalfTurn)];
    let sides = [0, 1].map(|a| if both[a] { 2 } else { 1 });
    let mut out = [0, 1].map(|a| {
        let far = (by[a] * f32::from(ends[a]) / SIZE as f32).round() as i32;
        // One block always stays.
        far.clamp((1 - was.blocks[a] as i32) / sides[a], MAX_BLOCKS as i32)
    });
    let many = |out: [i32; 2]| (0..2).map(|a| was.blocks[a] as i32 + out[a] * sides[a]).product::<i32>();
    let mut full = false;
    while many(out) > MAX_BLOCKS as i32 {
        out[usize::from(out[1] > out[0])] -= 1;
        full = true;
    }
    let added = [0, 1].map(|a| match (ends[a], both[a]) {
        (0, _) => [0, 0],
        (_, true) => [out[a]; 2],
        (-1, _) => [out[a], 0],
        _ => [0, out[a]],
    });
    (with(was, added).unwrap_or(was), full)
}

/// `The north-east corner`.
fn called(ends: Ends) -> String {
    let (x, y) = (["west", "", "east"][(ends[0] + 1) as usize], ["south", "", "north"][(ends[1] + 1) as usize]);
    match (x, y) {
        ("", one) | (one, "") => format!("The {one} side"),
        _ => format!("The {y}-{x} corner"),
    }
}

/// `6 by 5 blocks, 192 by 160 units`.
fn sized(to: Resize) -> String {
    let [w, h] = to.blocks;
    let side = SIZE as usize;
    format!("{w} by {h} blocks, {} by {} units", w * side, h * side)
}

/// The sheet's edge as the picture shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Edge {
    pub now: Resize,
    /// What it would be if the button came up; the same with none down.
    pub to: Resize,
    /// The side or the corner in hand or under the pointer.
    pub ends: Ends,
}

impl TerrainTool {
    pub fn edging(&self) -> bool {
        self.holding == Holding::Shape && self.tool == ShapeTool::Edge
    }

    /// The edge, while the tool is in hand.
    pub fn edge(&self) -> Option<Edge> {
        if !self.edging() {
            return None;
        }
        let ground = self.sheet.as_ref()?.ground();
        let now = Resize::of(ground);
        match &self.gesture {
            Some(Gesture::Edge { ends, to, .. }) => Some(Edge { now, to: *to, ends: *ends }),
            Some(_) => None,
            None if self.busy() => None,
            None => Some(Edge { now, to: now, ends: self.cursor.map_or([0; 2], |at| nearest(ground, [at[0], at[1]])) }),
        }
    }

    /// What is said beside the pointer: the side it would take, or what the
    /// sheet would be. True when some of the ground would go, or it cannot be
    /// that size.
    pub fn edge_says(&self) -> Option<(String, bool)> {
        let edge = self.edge()?;
        let Some(Gesture::Edge { to, loses, full, .. }) = &self.gesture else {
            self.cursor?;
            return Some((format!("{}. {}", called(edge.ends), sized(edge.now)), false));
        };
        let most = if *full { format!(". A ground has {MAX_BLOCKS} blocks at most") } else { String::new() };
        Some(match loses {
            Err(why) => (why.clone(), true),
            Ok(loses) if loses.none() => (format!("{}{most}", sized(*to)), false),
            Ok(loses) => (format!("{}{most}. {}", sized(*to), loses.words()), true),
        })
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl DeskMut<'_> {
    /// What the ground would lose at another size. Refused when it cannot be
    /// that.
    pub(crate) fn terrain_loses(&self, to: Resize) -> Result<Loses, String> {
        let Some(sheet) = &self.terrain.sheet else { return Ok(Loses::default()) };
        let lost = to.lost(sheet.ground()).map_err(|e| e.to_string())?;
        if lost.blocks == 0 {
            return Ok(Loses { ground: lost, things: 0 });
        }
        let [lo, hi] = to.corners();
        let kept = |at: [f32; 2]| (0..2).all(|a| (lo[a]..=hi[a]).contains(&at[a]));
        let goes = |at: [f32; 2]| sheet.ground().at_place(at).filter(|_| !kept(at)).map(|p| p.z);
        Ok(Loses { ground: lost, things: self.session.standing(&goes) })
    }

    /// The pointer came to `at` with an end of the sheet in hand.
    pub(super) fn terrain_edge_to(&mut self, at: Vec3) {
        let g = &*self.terrain;
        let (Some(Gesture::Edge { from, ends, to, .. }), Some(sheet)) = (&g.gesture, &g.sheet) else { return };
        let by = [0, 1].map(|a| at[a] - from[a]);
        let (next, full) = dragged(Resize::of(sheet.ground()), *ends, g.ways.halves, by);
        let said = (next != *to).then(|| self.terrain_loses(next));
        if let Some(Gesture::Edge { to, loses, full: at_most, .. }) = &mut self.terrain.gesture {
            (*to, *at_most) = (next, full);
            if let Some(said) = said {
                *loses = said;
            }
        }
    }

    /// Makes the sheet another size, as one step: more of it is new land like
    /// the rest, made a step a frame where the rest was made from a seed.
    /// What stands on the ground stays where it is.
    pub(crate) fn terrain_resize(&mut self, to: Resize) -> Result<(), String> {
        self.terrain_ready()?;
        let Some(sheet) = self.terrain.sheet.as_mut() else { return Ok(()) };
        let was = Resize::of(sheet.ground());
        if to == was {
            return Ok(());
        }
        let ops = sheet.recipe().resized(to);
        let name = if to.past(&was) { LARGER } else { SMALLER };
        let [size, land @ Op::Regenerate(_)] = &ops[..] else { return self.terrain_do(name, ops) };
        let (edit, blocks) = sheet.attempt(std::slice::from_ref(size))?;
        let run = match Run::new(sheet.ground(), land) {
            Ok(run) => run,
            Err(why) => {
                sheet.put_back(&edit)?;
                return Err(why.to_string());
            }
        };
        self.terrain.changed(&blocks);
        self.terrain.grown = Some((size.clone(), edit));
        self.terrain.run = Some((name, run));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WAS: Resize = Resize { at: [-1, 2], blocks: [4, 2] };

    #[test]
    fn a_press_takes_the_nearest_side_or_a_corner() {
        let ground = Ground::flat(WAS.at, WAS.blocks, 0.0).unwrap();
        // From -32 to 96 east, 64 to 128 north.
        let of = |at| nearest(&ground, at);
        assert_eq!((of([-20.0, 96.0]), of([90.0, 96.0]), of([40.0, 70.0]), of([40.0, 100.0])), ([-1, 0], [1, 0], [0, -1], [0, 1]));
        assert_eq!((of([-30.0, 66.0]), of([95.0, 127.0])), ([-1, -1], [1, 1]), "corners");
        assert_eq!((of([200.0, 96.0]), of([40.0, 0.0]), of([200.0, 300.0])), ([1, 0], [0, -1], [1, 1]), "off the sheet");
        assert_eq!((called([1, 0]), called([-1, 1])), ("The east side".to_owned(), "The north-west corner".to_owned()));
    }

    #[test]
    fn a_side_goes_by_whole_blocks_and_one_always_stays() {
        let of = |ends, halves, by| dragged(WAS, ends, halves, by);
        let sheet = |at, blocks| Resize { at, blocks };
        assert_eq!(of([1, 0], Halves::One, [15.0, 90.0]), (WAS, false), "less than half a block, and north is not in hand");
        assert_eq!(of([1, 0], Halves::One, [40.0, 0.0]), (sheet([-1, 2], [5, 2]), false));
        assert_eq!(of([-1, 0], Halves::One, [-64.0, 0.0]), (sheet([-3, 2], [6, 2]), false));
        assert_eq!(of([-1, -1], Halves::One, [32.0, -32.0]), (sheet([0, 1], [3, 3]), false));
        assert_eq!(of([1, 0], Halves::One, [-900.0, 0.0]), (sheet([-1, 2], [1, 2]), false));
        assert_eq!(of([-1, 0], Halves::One, [900.0, 0.0]), (sheet([2, 2], [1, 2]), false));
        // The other end goes as far the other way, and the middle stays.
        assert_eq!(of([1, 0], Halves::EastWest, [32.0, 0.0]), (sheet([-2, 2], [6, 2]), false));
        assert_eq!(of([1, 0], Halves::EastWest, [-900.0, 0.0]), (sheet([0, 2], [2, 2]), false));
        assert_eq!(of([1, 0], Halves::NorthSouth, [32.0, 0.0]), (sheet([-1, 2], [5, 2]), false));
        assert_eq!(of([1, 1], Halves::HalfTurn, [32.0, 32.0]), (sheet([-2, 1], [6, 4]), false));
        // No more than the game has.
        let (most, full) = of([1, 1], Halves::One, [9_000.0, 9_000.0]);
        assert!(full && most.blocks[0] * most.blocks[1] <= MAX_BLOCKS && most.blocks[0] >= 15, "{most:?}");
        assert_eq!(of([1, 0], Halves::One, [f32::NAN, 0.0]), (WAS, false));
    }

    #[test]
    fn what_goes_is_said_by_name() {
        let ground = Lost { blocks: 1, caves: vec!["cave-1".into()], joins: vec!["hut".into()] };
        let said = |things| Loses { ground: ground.clone(), things }.words();
        assert_eq!(said(0), "Takes away 1 block of ground, Cave 1 and the opening at hut");
        assert!(said(1).ends_with(". 1 thing there would stand over nothing") && said(2).contains("2 things"));
        let only = Loses { ground: Lost { blocks: 3, ..Lost::default() }, things: 0 };
        assert_eq!(only.words(), "Takes away 3 blocks of ground");
    }

    #[test]
    fn a_sheet_with_nothing_left_is_none() {
        assert_eq!(with(WAS, [[0, 1], [2, 0]]), Some(Resize { at: [-1, 0], blocks: [5, 4] }));
        assert_eq!(with(WAS, [[-2, -2], [0, 0]]), None);
        assert_eq!(with(WAS, [[0, 0], [i32::MIN, 0]]), None);
    }
}
