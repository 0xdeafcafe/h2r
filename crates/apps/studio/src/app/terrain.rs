//! Ground and Paint over the World (docs/apps/studio/ground.md, "In the
//! editor"): one height sheet for the open level, shaped with brushes, ramps,
//! cuts and weather, and painted in up to four materials.
//!
//! The sheet itself is `ground_edit`'s; what is here is which tool is in
//! hand and how it is set, the gesture under way, and the file. That file is
//! the recipe ([`sheet::Recipe`]), `sources/<map>/terrain.json`: in the map's
//! own package for a map made here, where a build reads it, and in the package
//! edits go to for any other level. A step is written before it counts: one
//! that cannot be written is taken back.
//!
//! The pointer is `viewport::terrain_tool`, the running game is
//! `play::terrain`, and `terrain.*` (`api::terrain`) calls the functions here.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use content::package::bare_map;
use ground_edit::brush::{MAX_BY, MAX_RADIUS};
use ground_edit::cave::partner;
use ground_edit::sheet::{BlockId, CELLS};
use ground_edit::{
    Area, Brush, Cave, Climber, Drag, Edit, Erode, Extrude, Falloff, Fill, Look, Mirror, Op, Ramp, Regenerate, Resize, Run, Side, Slice, Stamp, Stretch,
    Stroke, Style, Symmetry, Weights,
};
use scenario_edit::BlockKind;
use scenario_edit::geometry::{Ray, Vec3};
use timeline::host_clock::Instant;

use super::App;
#[cfg(feature = "native")]
use super::place_tools::AreaKind;
use super::rays::ground_hit;
use crate::viewport::desk::DeskMut;

mod along;
pub mod caves;
pub mod coat;
pub mod edges;
pub mod grips;
mod halves;
pub mod sheet;
mod stand;
#[cfg(test)]
mod tests;

use caves::CaveWays;
use edges::{Ends, Loses};
use grips::Which;
#[cfg(feature = "native")]
pub(crate) use along::{Count, Went};
#[cfg(feature = "native")]
pub(in crate::app) use along::{stood, turned};
pub(crate) use halves::Along;
use halves::Copies;
use sheet::{Opening, Recipe, Sheet, Step};
use stand::Stood;

/// What the pointer does to the sheet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Holding {
    #[default]
    Nothing,
    /// Ground: its shape.
    Shape,
    /// Paint, on the ground's layers.
    Coat,
}

/// The tools of Ground, in the order of its grid.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ShapeTool {
    #[default]
    Raise,
    Dig,
    CutOut,
    Cliff,
    Hole,
    Cave,
    Smooth,
    Flatten,
    Ramp,
    Roughen,
    Erode,
    Land,
    Copy,
    PullUp,
    Slice,
    Mirror,
    Water,
    Edge,
    Lock,
}

impl ShapeTool {
    pub const ALL: [ShapeTool; 19] = [
        ShapeTool::Raise,
        ShapeTool::Dig,
        ShapeTool::CutOut,
        ShapeTool::Cliff,
        ShapeTool::Hole,
        ShapeTool::Cave,
        ShapeTool::Smooth,
        ShapeTool::Flatten,
        ShapeTool::Ramp,
        ShapeTool::Roughen,
        ShapeTool::Erode,
        ShapeTool::Land,
        ShapeTool::Copy,
        ShapeTool::PullUp,
        ShapeTool::Slice,
        ShapeTool::Mirror,
        ShapeTool::Water,
        ShapeTool::Edge,
        ShapeTool::Lock,
    ];

    pub const fn id(self) -> &'static str {
        match self {
            ShapeTool::Raise => "raise",
            ShapeTool::Dig => "dig",
            ShapeTool::CutOut => "cut_out",
            ShapeTool::Cliff => "cliff",
            ShapeTool::Hole => "hole",
            ShapeTool::Cave => "cave",
            ShapeTool::Smooth => "smooth",
            ShapeTool::Flatten => "flatten",
            ShapeTool::Ramp => "ramp",
            ShapeTool::Roughen => "roughen",
            ShapeTool::Erode => "erode",
            ShapeTool::Land => "new_land",
            ShapeTool::Copy => "copy",
            ShapeTool::PullUp => "pull_up",
            ShapeTool::Slice => "slice",
            ShapeTool::Mirror => "mirror",
            ShapeTool::Water => "water",
            ShapeTool::Edge => "edge",
            ShapeTool::Lock => "lock",
        }
    }

    pub fn from_id(id: &str) -> Option<ShapeTool> {
        Self::ALL.into_iter().find(|t| t.id() == id)
    }

    pub const fn name(self) -> &'static str {
        match self {
            ShapeTool::Raise => "Raise",
            ShapeTool::Dig => "Dig",
            ShapeTool::CutOut => "Cut out",
            ShapeTool::Cliff => "Cliff",
            ShapeTool::Hole => "Hole",
            ShapeTool::Cave => "Cave",
            ShapeTool::Smooth => "Smooth",
            ShapeTool::Flatten => "Flatten",
            ShapeTool::Ramp => "Ramp",
            ShapeTool::Roughen => "Roughen",
            ShapeTool::Erode => "Erode",
            ShapeTool::Land => "New land",
            ShapeTool::Copy => "Copy",
            ShapeTool::PullUp => "Pull up",
            ShapeTool::Slice => "Slice",
            ShapeTool::Mirror => "Mirror",
            ShapeTool::Water => "Water",
            ShapeTool::Edge => "Edge",
            ShapeTool::Lock => "Lock",
        }
    }

    /// Whether it is drawn along the ground as a brush is.
    pub const fn brushes(self) -> bool {
        matches!(self, ShapeTool::Raise | ShapeTool::Dig | ShapeTool::Smooth | ShapeTool::Flatten | ShapeTool::Roughen)
    }

    /// Whether it is dragged from one place to another.
    pub const fn lines(self) -> bool {
        matches!(self, ShapeTool::Ramp | ShapeTool::Slice | ShapeTool::Mirror)
    }
}

/// The tools of Paint on the ground's layers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CoatTool {
    #[default]
    Brush,
    Eraser,
    Fill,
    /// Runs what is there together.
    Blend,
    /// Lays the paint of a picked place.
    Stamp,
    Pick,
}

impl CoatTool {
    /// In the bar's order, which is that of their keys.
    pub const ALL: [CoatTool; 6] = [CoatTool::Brush, CoatTool::Eraser, CoatTool::Fill, CoatTool::Blend, CoatTool::Stamp, CoatTool::Pick];

    pub const fn id(self) -> &'static str {
        match self {
            CoatTool::Brush => "brush",
            CoatTool::Eraser => "eraser",
            CoatTool::Fill => "fill",
            CoatTool::Blend => "blend",
            CoatTool::Stamp => "stamp",
            CoatTool::Pick => "pick",
        }
    }

    pub fn from_id(id: &str) -> Option<CoatTool> {
        Self::ALL.into_iter().find(|t| t.id() == id)
    }

    /// Whether a drag lays it, with a brush of a size.
    pub const fn brushes(self) -> bool {
        matches!(self, CoatTool::Brush | CoatTool::Eraser | CoatTool::Blend | CoatTool::Stamp)
    }
}

/// A brush's three numbers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bristles {
    /// World units from its middle to its edge.
    pub size: f32,
    /// 0 to 1.
    pub strength: f32,
    /// How much of the size is soft edge, 0 to 1.
    pub soft: f32,
}

/// The least a brush is across its middle.
pub const LEAST: f32 = 0.5;
/// How high a hill at full strength is, for each unit of the brush's size.
const STEEP: f32 = 1.6;
/// The names of the steps that run.
const NEW_GROUND: &str = "New ground";
const NEW_LAND: &str = "New land";
const WEAR: &str = "Wear it down";

/// How rough Roughen makes it at full strength, for each unit of size.
const ROUGH: f32 = 0.25;
/// The most steps of rain one press of Erode has.
const RAIN: f32 = 80.0;

impl Bristles {
    /// `[` and `]`: a tenth smaller or larger.
    pub fn resize(&mut self, up: bool) {
        let size = if up { self.size * 1.1 } else { self.size / 1.1 };
        self.size = ((size * 10.0).round() / 10.0).clamp(LEAST, MAX_RADIUS);
    }

    /// With Shift: a twentieth weaker or stronger.
    pub fn press_harder(&mut self, up: bool) {
        let by = if up { 0.05 } else { -0.05 };
        self.strength = (((self.strength + by) * 20.0).round() / 20.0).clamp(0.05, 1.0);
    }
}

/// Which other parts of the map change with the part being shaped.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Halves {
    #[default]
    One,
    /// East and west of the middle.
    EastWest,
    /// North and south of it.
    NorthSouth,
    /// Turned half round it.
    HalfTurn,
}

impl Halves {
    pub const ALL: [Halves; 4] = [Halves::One, Halves::EastWest, Halves::NorthSouth, Halves::HalfTurn];

    pub const fn id(self) -> &'static str {
        match self {
            Halves::One => "off",
            Halves::EastWest => "east_west",
            Halves::NorthSouth => "north_south",
            Halves::HalfTurn => "half_turn",
        }
    }

    pub fn from_id(id: &str) -> Option<Halves> {
        Self::ALL.into_iter().find(|h| h.id() == id)
    }

    /// The place across `middle` from `p`.
    fn across(self, middle: [f32; 2], p: [f32; 2]) -> [f32; 2] {
        let [x, y] = [0, 1].map(|a| 2.0 * middle[a] - p[a]);
        match self {
            Halves::One => p,
            Halves::EastWest => [x, p[1]],
            Halves::NorthSouth => [p[0], y],
            Halves::HalfTurn => [x, y],
        }
    }

    /// `op` on the other half; `None` for one that has no other half.
    fn other(self, middle: [f32; 2], op: &Op) -> Option<Op> {
        if self == Halves::One {
            return None;
        }
        let across = |p: &[f32; 2]| self.across(middle, *p);
        match op {
            Op::Stroke(s) => {
                let mut path: Vec<[f32; 2]> = s.path.iter().map(across).collect();
                // What a cliff has on its left a mirror has on its right.
                if matches!(s.brush, Brush::Cliff { .. }) && self != Halves::HalfTurn {
                    path.reverse();
                }
                let mut brush = s.brush;
                if let Brush::Flatten { lean, .. } = &mut brush {
                    *lean = self.across([0.0; 2], *lean);
                }
                Some(Op::Stroke(Stroke { brush, path, ..s.clone() }))
            }
            Op::Ramp(r) => {
                let to = |p: &[f32; 3]| {
                    let [x, y] = self.across(middle, [p[0], p[1]]);
                    [x, y, p[2]]
                };
                Some(Op::Ramp(Ramp { path: r.path.iter().map(to).collect(), ..r.clone() }))
            }
            Op::Extrude(e) => Some(Op::Extrude(Extrude { outline: e.outline.iter().map(across).collect(), ..e.clone() })),
            // The same ground lands on the other side, turned over as that is.
            Op::Stamp(s) => {
                let (turn, flip) = match self {
                    Halves::One => (s.turn, s.flip),
                    Halves::EastWest => (-s.turn, !s.flip),
                    Halves::NorthSouth => (180.0 - s.turn, !s.flip),
                    Halves::HalfTurn => (s.turn + 180.0, s.flip),
                };
                Some(Op::Stamp(Stamp { to: across(&s.to), turn: grips::half_turns(turn), flip, ..s.clone() }))
            }
            Op::Lock { area: Area::Circle { at, radius }, on } => {
                Some(Op::Lock { area: Area::Circle { at: across(at), radius: *radius }, on: *on })
            }
            Op::Cave(c) => {
                let to = |p: &[f32; 3]| {
                    let [x, y] = self.across(middle, [p[0], p[1]]);
                    [x, y, p[2]]
                };
                Some(Op::Cave(Cave { id: partner(&c.id), path: c.path.iter().map(to).collect(), ..c.clone() }))
            }
            _ => None,
        }
    }
}

fn next_seed(seed: u32) -> u32 {
    (seed + 1) % 1_000_000
}

/// `op` from the next seed, and that seed; `None` when it has none.
fn another(op: &Op) -> Option<(Op, u32)> {
    let mut op = op.clone();
    let seed = match &mut op {
        Op::Regenerate(r) => {
            // All of it, wherever the last was stopped.
            r.stop = None;
            &mut r.seed
        }
        Op::Erode(e) => &mut e.seed,
        Op::Cave(c) => &mut c.seed,
        Op::Stroke(Stroke { brush: Brush::Noise { seed, .. } | Brush::Cliff { seed, .. }, .. }) => seed,
        _ => return None,
    };
    *seed = next_seed(*seed);
    let seed = *seed;
    Some((op, seed))
}

/// How the tools of Ground are set beyond the brush.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ways {
    pub falloff: Falloff,
    /// Raise and Dig stop at this height.
    pub stop_at: Option<f32>,
    pub halves: Halves,
    /// The height Flatten goes to; where the stroke began when not given.
    pub level: Option<f32>,
    /// How steep the ground is that it leaves, and the way that rises:
    /// degrees from level, and round from east through north.
    pub angle: f32,
    pub way: f32,
    pub side: Side,
    /// The size of Roughen's largest bumps, and sharp crests in their place.
    pub bump: f32,
    pub ridged: bool,
    /// How deep Cut out goes, and whether its floor is level or as far under
    /// the ground everywhere.
    pub depth: f32,
    pub floor: bool,
    /// The next cave.
    pub cave: CaveWays,
    /// How high a Cliff is, and how far its line wanders.
    pub cliff: f32,
    pub ragged: f32,
    /// The wall of Cut out, Cliff, Pull up and Slice.
    pub wall: f32,
    /// Pull up leaves a level top.
    pub flat: bool,
    /// How far Slice moves the left of its line, and how far from the line
    /// that eases out; the whole side moves when not given.
    pub shift: f32,
    pub reach: Option<f32>,
    pub symmetry: Symmetry,
    pub seam: f32,
    /// Mirror takes what stands there along, and changes red and blue over.
    pub things: bool,
    pub swap: bool,
    /// And trigger volumes and squads, which a map's scripts can name by
    /// number.
    pub volumes: bool,
    pub squads: bool,
    /// How Copy lays the ground down: turned so many degrees, turned over,
    /// larger, and so much taller, or as much as it is larger.
    pub turn: f32,
    pub flip: bool,
    pub scale: f32,
    pub taller: Option<f32>,
    /// Weather, 0 to 1 each, and for how many steps Wear it down goes on.
    pub rain: f32,
    pub settle: f32,
    pub long: f32,
    /// New ground.
    pub style: Style,
    pub seed: u32,
    pub rise: Option<f32>,
}

impl Default for Ways {
    fn default() -> Self {
        Self {
            falloff: Falloff::default(),
            stop_at: None,
            halves: Halves::One,
            level: None,
            angle: 0.0,
            way: 0.0,
            side: Side::Both,
            bump: 3.0,
            ridged: false,
            depth: 3.0,
            floor: true,
            cave: CaveWays::default(),
            cliff: 4.0,
            ragged: 0.5,
            wall: 0.5,
            flat: false,
            shift: 2.0,
            reach: None,
            symmetry: Symmetry::Mirror,
            seam: 4.0,
            things: true,
            swap: true,
            volumes: false,
            squads: false,
            turn: 0.0,
            flip: false,
            scale: 1.0,
            taller: None,
            rain: 0.5,
            settle: 0.5,
            long: 40.0,
            style: Style::Hills,
            seed: 1,
            rise: None,
        }
    }
}

impl Ways {
    /// What Mirror takes along, when it takes anything.
    pub(crate) fn along(&self) -> Option<Along> {
        self.things.then_some(Along { swap: self.swap, volumes: self.volumes, squads: self.squads })
    }
}

/// The keys held with a press.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Held {
    /// Control: the other way round (dig, take paint off, unlock).
    pub other: bool,
    /// Shift: smooth.
    pub smooth: bool,
    /// Option: take what is under the pointer (a place to copy, a layer).
    pub take: bool,
}

/// What the button that is down is doing.
#[derive(Clone, Debug)]
enum Gesture {
    Stroke { name: &'static str, drag: Drag },
    /// The last hill's arrow: its stroke, taken up again.
    Lift { drag: Drag, from: f32, by: f32 },
    /// Something dragged from a place to another, on the ground as it would
    /// be now. With a `grip` it is one of the handles of what was there, from
    /// what that was: with `again` the last step is done again, and else a
    /// cave dug before that gets a new one.
    Trial { from: Vec3, grip: Option<(Which, Op)>, again: bool, ops: Vec<Op>, edit: Edit },
    /// A cave along the way the pointer went, or with `fill` what is taken
    /// away of those there are; and why there is none yet.
    Dig { trail: Vec<[f32; 2]>, fill: bool, ops: Vec<Op>, edit: Edit, why: Option<String> },
    /// An end of the sheet taken at `from`: what the sheet would be, what
    /// would go, or why it cannot be, and whether it would be larger still if
    /// it could.
    Edge { from: Vec3, ends: Ends, to: Resize, loses: Result<Loses, String>, full: bool },
    Lock { on: bool, last: [f32; 2], ops: Vec<Op>, edit: Edit },
}

/// What the ground is like under the brush.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Under {
    pub z: f32,
    /// Degrees from level.
    pub slope: f32,
    /// How high it stands above the ground round the brush, or how deep it
    /// lies below: "Hill, 3.4 high".
    pub shape: String,
    /// Who cannot climb it.
    pub blocks: Option<String>,
    /// How much of the cell there is each layer, 0 to 1.
    pub paint: [f32; 4],
}

/// What one block counts for in [`Tally`].
#[derive(Clone, Debug, Default, PartialEq)]
struct Counted {
    /// Cells each climber cannot pass; `None` where that is not known.
    steep: Vec<Option<u32>>,
    holes: u32,
    paint: [u32; 4],
}

/// What the whole ground comes to.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tally {
    pub blocks: usize,
    /// Every block is counted.
    pub whole: bool,
    /// Cells with no ground.
    pub holes: u64,
    /// The part of the ground each climber cannot pass, 0 to 1; `None` when
    /// what it climbs is not known.
    pub steep: Vec<(String, Option<f32>)>,
    /// The part of the ground each layer is, 0 to 1.
    pub paint: [f32; 4],
    /// Where people get to on it; none while that is being worked out.
    pub roam: Option<Roam>,
}

/// Where people get to on the whole ground, on foot or on wheels
/// (`ground_edit::roam`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Roam {
    /// Player starts that stand on the ground sheet's level.
    pub starts: usize,
    /// Where a player who begins at a start walks off the sheet's edge:
    /// `Some(None)` for nowhere, none when it cannot be told.
    pub off: Option<Option<[f64; 2]>>,
    /// How many places each climber cannot climb, none when not known.
    pub slopes: Vec<(String, Option<usize>)>,
}

/// Ground's and Paint's state, `App::terrain`.
#[derive(Debug)]
pub struct TerrainTool {
    pub holding: Holding,
    pub tool: ShapeTool,
    pub coat: CoatTool,
    pub shape: Bristles,
    pub flow: Bristles,
    pub ways: Ways,
    /// The layer Paint lays, its place among the ground's materials.
    pub layer: usize,
    /// Where Copy copies from.
    pub source: Option<[f32; 2]>,
    /// Where Paint's Stamp takes its paint from.
    pub stamp_from: Option<[f32; 2]>,
    /// The cave that was dug or pressed last, by its name.
    pub chosen: Option<String>,
    /// Where Water was pressed last, and how high it stood then: the ground
    /// there where it was dry.
    pub(super) pressed: Option<([f32; 2], f32)>,
    /// Where the pointer meets the ground.
    pub cursor: Option<Vec3>,
    /// The keys held, for what shows before a press.
    pub held: Held,
    /// Blocks the running game does not have as they are here.
    pub outbox: BTreeSet<BlockId>,
    /// Blocks the renderer's process does not have as they are here
    /// (`play::level_view::ground`).
    pub undrawn: BTreeSet<BlockId>,
    /// What the game said of the last blocks it was sent, when it refused.
    pub game_refused: Option<String>,
    /// Why the running game still has the ground its map was built with,
    /// besides the one it is sent.
    pub built_stays: Option<String>,
    /// Goes up when a map is built here: a game that runs one has it as it
    /// was when it loaded.
    pub builds: u64,
    /// Paint lays things from the palettes, not a layer of the ground. When
    /// nothing was chosen it does on a level without a sheet.
    pub things: Option<bool>,
    /// The things from the palettes a drag of Paint lays.
    pub(crate) picked: coat::Picked,
    /// Why the drag under way could not go on, so it is said once.
    said: Option<String>,
    sheet: Option<Sheet>,
    opening: Option<Opening>,
    /// Where the sheet is kept (`ToolStore::ground_home`), and its map.
    key: Option<(String, String)>,
    /// The ground that is in the built map.
    built: Option<Recipe>,
    /// Its caves.
    built_caves: Vec<Cave>,
    /// Why there is no sheet, when there should be one.
    problem: Option<String>,
    gesture: Option<Gesture>,
    run: Option<(&'static str, Run)>,
    /// The sheet was made larger and `run` makes the new land: that, and what
    /// it did, are in the same step.
    grown: Option<(Op, Edit)>,
    /// What things stood on before the ground there is, or is to be: they are
    /// stood on that when the step under way is laid or the sheet has opened.
    stood: Option<Stood>,
    /// The key of the level's step that moves what stands on the ground, so
    /// a row of them is one.
    carry: Option<u64>,
    /// What stood on one half of the map and went onto the other.
    copies: Copies,
    /// Where the things are that a standing structure brought into the level:
    /// its copy brings its own.
    brought: Vec<Vec3>,
    under: Option<((u64, [u32; 3], usize), Under)>,
    climbers: Vec<Climber>,
    counted: BTreeMap<BlockId, Counted>,
    uncounted: BTreeSet<BlockId>,
    /// Where people get to, for the sheet's revision and the starts it was
    /// worked out from.
    roam: Option<((u64, Vec<[u32; 2]>), Roam)>,
    /// The sheet the blocks of `outbox`, `undrawn` and these are of: at
    /// another size each has another number.
    laid: Option<Resize>,
}

impl Default for TerrainTool {
    fn default() -> Self {
        Self {
            holding: Holding::Nothing,
            tool: ShapeTool::Raise,
            coat: CoatTool::Brush,
            shape: Bristles { size: 6.0, strength: 0.35, soft: 0.6 },
            flow: Bristles { size: 4.0, strength: 0.5, soft: 0.7 },
            ways: Ways::default(),
            layer: 0,
            source: None,
            stamp_from: None,
            chosen: None,
            pressed: None,
            cursor: None,
            held: Held::default(),
            outbox: BTreeSet::new(),
            undrawn: BTreeSet::new(),
            game_refused: None,
            built_stays: None,
            builds: 0,
            things: None,
            picked: coat::Picked::default(),
            said: None,
            sheet: None,
            opening: None,
            key: None,
            built: None,
            built_caves: Vec::new(),
            problem: None,
            gesture: None,
            run: None,
            grown: None,
            stood: None,
            carry: None,
            copies: Copies::default(),
            brought: Vec::new(),
            under: None,
            climbers: Vec::new(),
            counted: BTreeMap::new(),
            uncounted: BTreeSet::new(),
            roam: None,
            laid: None,
        }
    }
}

impl TerrainTool {
    pub fn sheet(&self) -> Option<&Sheet> {
        self.sheet.as_ref()
    }

    /// Why the file did not read or could not be done again.
    pub fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }

    /// Steps of the file done, of how many, while it opens.
    pub fn opening(&self) -> Option<(usize, usize)> {
        self.opening.as_ref().map(Opening::progress)
    }

    /// The weather or new ground under way, and its steps.
    pub fn running(&self) -> Option<(&'static str, u32, u32)> {
        self.run.as_ref().map(|(name, run)| {
            let (done, of) = run.progress();
            (*name, done, of)
        })
    }

    /// A button is down, or steps are being done: nothing else may change it.
    pub fn busy(&self) -> bool {
        self.gesture.is_some() || self.run.is_some() || self.opening.is_some()
    }

    pub fn dragging(&self) -> bool {
        self.gesture.is_some()
    }

    /// The built map has a ground in it.
    pub fn in_map(&self) -> bool {
        self.built.is_some()
    }

    /// The ground is as the built map has it: a game that runs that map
    /// draws it without being sent any.
    pub fn as_built(&self) -> bool {
        let still = self.gesture.is_none() && self.run.is_none();
        still && self.sheet.as_ref().is_some_and(|s| self.built.as_ref() == Some(s.recipe()))
    }

    /// The caves of the kept half that the mirror among `ops` has no room for
    /// on the other.
    pub(crate) fn caves_left(&self, ops: &[Op]) -> Vec<String> {
        let mirror = ops.iter().rev().find_map(|op| if let Op::Mirror(m) = op { Some(m) } else { None });
        mirror.zip(self.sheet.as_ref()).map_or_else(Vec::new, |(m, sheet)| m.caves_left(sheet.ground()))
    }

    /// What a drag would do now: the line, area or path the picture shows.
    pub fn trial(&self) -> Option<&Op> {
        match self.gesture.as_ref()? {
            Gesture::Trial { ops, .. } => ops.first(),
            _ => None,
        }
    }

    /// The line straight up that the drag follows, by a point on it: an
    /// arrow, and Pull up. Other drags follow the ground.
    pub fn upright(&self) -> Option<Vec3> {
        match self.gesture.as_ref()? {
            Gesture::Lift { drag, from, .. } => drag.stroke().path.last().map(|p| [p[0], p[1], *from]),
            Gesture::Trial { from, grip: Some((which, _)), .. } => which.upright().then_some(*from),
            Gesture::Trial { from, .. } if matches!(self.tool, ShapeTool::PullUp | ShapeTool::Water) => Some(*from),
            _ => None,
        }
    }

    /// The height a handle is dragged over the level at. The ground would not
    /// do: it goes up and down under the handle.
    pub fn level(&self) -> Option<f32> {
        match self.gesture.as_ref()? {
            Gesture::Trial { from, grip: Some((which, _)), .. } if !which.upright() => Some(from[2]),
            Gesture::Edge { from, .. } => Some(from[2]),
            _ => None,
        }
    }

    /// `at` on the ground; `None` off the sheet.
    pub fn on_ground(&self, at: [f32; 2]) -> Option<Vec3> {
        Some([at[0], at[1], self.height(at)?])
    }

    /// The height of the ground at `at`. Hole and Cave go over holes, or they
    /// could not close one.
    fn height(&self, at: [f32; 2]) -> Option<f32> {
        let ground = self.sheet.as_ref()?.ground();
        let over = self.holding == Holding::Shape && matches!(self.tool, ShapeTool::Hole | ShapeTool::Cave);
        (if over { ground.sheet_at(at) } else { ground.at_place(at) }).map(|p| p.z)
    }

    /// Whether Undo and Redo are this tool's.
    pub fn takes_undo(&self) -> bool {
        self.holding != Holding::Nothing
    }

    pub fn can_undo(&self) -> bool {
        !self.busy() && (self.copies.has_alone(true) || self.sheet.as_ref().is_some_and(|s| s.undo_name().is_some()))
    }

    pub fn can_redo(&self) -> bool {
        !self.busy() && (self.copies.has_alone(false) || self.sheet.as_ref().is_some_and(|s| s.redo_name().is_some()))
    }

    /// The brush of the tool in hand.
    pub fn bristles(&self) -> Bristles {
        if self.holding == Holding::Coat { self.flow } else { self.shape }
    }

    pub fn bristles_mut(&mut self) -> &mut Bristles {
        if self.holding == Holding::Coat { &mut self.flow } else { &mut self.shape }
    }

    /// Whether the pointer shows a ring the size of the brush.
    pub fn rings(&self) -> bool {
        match self.holding {
            Holding::Nothing => false,
            Holding::Shape => {
                !matches!(self.tool, ShapeTool::Slice | ShapeTool::Mirror | ShapeTool::Water | ShapeTool::Cave | ShapeTool::Edge)
            }
            Holding::Coat => self.coat.brushes(),
        }
    }

    /// The top of the last hill, trench or cliff and how high its stroke made
    /// it, while a tool that makes them is in hand and nothing came after it.
    /// Its arrow stands there.
    pub fn hill(&self) -> Option<(Vec3, f32)> {
        if self.holding != Holding::Shape || !matches!(self.tool, ShapeTool::Raise | ShapeTool::Dig | ShapeTool::CutOut | ShapeTool::Cliff) {
            return None;
        }
        let sheet = self.sheet.as_ref()?;
        let stroke = match &self.gesture {
            Some(Gesture::Lift { drag, .. }) => drag.stroke(),
            Some(_) => return None,
            None if self.busy() => return None,
            None => last_hill(sheet)?,
        };
        let by = rise(&stroke.brush)?;
        let at = *stroke.path.last()?;
        Some(([at[0], at[1], sheet.ground().at_place(at)?.z], by))
    }

    /// What the ground is like under the brush, as last worked out.
    pub fn under(&self) -> Option<&Under> {
        self.cursor.and(self.under.as_ref()).map(|(_, u)| u)
    }

    pub fn tally(&self) -> Tally {
        let Some(sheet) = &self.sheet else { return Tally::default() };
        let blocks = sheet.ground().blocks().iter().product::<usize>();
        let cells = (self.counted.len() * CELLS * CELLS).max(1) as f32;
        let steep = self.climbers.iter().enumerate().map(|(k, who)| {
            let sum = self.counted.values().map(|c| c.steep.get(k).copied().flatten()).sum::<Option<u32>>();
            (who.name.clone(), sum.map(|n| n as f32 / cells))
        });
        let mut paint = [0.0; 4];
        for c in self.counted.values() {
            for (share, n) in paint.iter_mut().zip(c.paint) {
                *share += n as f32 / (cells * 255.0);
            }
        }
        Tally {
            blocks,
            whole: self.counted.len() == blocks && self.uncounted.is_empty(),
            holes: self.counted.values().map(|c| u64::from(c.holes)).sum(),
            steep: steep.collect(),
            paint,
            roam: self.roam.as_ref().filter(|((rev, _), _)| *rev == sheet.rev()).map(|(_, roam)| roam.clone()),
        }
    }

    fn changed(&mut self, blocks: &[BlockId]) {
        let size = self.sheet.as_ref().map(|s| Resize::of(s.ground()));
        if size != self.laid {
            self.laid = size;
            self.outbox.clear();
            self.undrawn.clear();
            self.uncounted.clear();
            self.counted.clear();
            return self.all_changed();
        }
        self.outbox.extend(blocks);
        self.undrawn.extend(blocks);
        self.uncounted.extend(blocks);
    }

    /// The whole ground is to be sent and counted again.
    pub fn all_changed(&mut self) {
        let Some(sheet) = &self.sheet else { return };
        let all: Vec<BlockId> = sheet.ground().block_ids().collect();
        self.changed(&all);
    }

    /// The whole ground is to be sent: a game that has none of it.
    pub fn send_all(&mut self) {
        self.outbox.extend(self.sheet.iter().flat_map(|s| s.ground().block_ids()));
    }

    /// The sheet `recipe` makes, as if its file had been opened.
    #[cfg(test)]
    pub(crate) fn lay_for_test(&mut self, recipe: Recipe) {
        let mut opening = Opening::new(recipe).unwrap();
        while !opening.advance().unwrap() {}
        self.sheet = Some(opening.finish());
        self.all_changed();
    }

    /// The open map is built with the ground as it is.
    #[cfg(test)]
    pub(crate) fn build_for_test(&mut self) {
        self.built = self.sheet.as_ref().map(|s| s.recipe().clone());
        self.built_caves = self.built.as_ref().map(Recipe::caves).unwrap_or_default();
    }

    fn middle(&self) -> [f32; 2] {
        let Some(sheet) = &self.sheet else { return [0.0; 2] };
        let (at, size) = (sheet.ground().at(), sheet.ground().size());
        [0, 1].map(|a| at[a] as f32 * ground_edit::sheet::SIZE as f32 + size[a] / 2.0)
    }

    /// `ops` with what they do to the other half of the map.
    fn on_both(&self, ops: Vec<Op>) -> Vec<Op> {
        let middle = self.middle();
        let other: Vec<Op> = ops.iter().filter_map(|op| self.ways.halves.other(middle, op)).collect();
        ops.into_iter().chain(other).collect()
    }

    /// The stroke a press at `at` starts, and what it is called.
    fn stroke_at(&self, at: [f32; 2], held: Held) -> Option<(&'static str, Stroke)> {
        let b = self.bristles();
        let up = (b.strength * b.size * STEEP).clamp(0.02, MAX_BY);
        // With a height to stop at, a hill is ground filled up to it.
        let hill = |sign: f32| match self.ways.stop_at {
            None => Brush::Raise { by: up * sign },
            Some(z) => Brush::Flatten { to: Some(z), amount: b.strength, side: if sign > 0.0 { Side::Fill } else { Side::Cut }, lean: [0.0; 2] },
        };
        let (name, brush) = match self.holding {
            Holding::Nothing => return None,
            Holding::Coat => match (self.coat, held.other) {
                (CoatTool::Brush, false) => ("Paint", Brush::Paint { material: Some(self.layer), strength: b.strength }),
                (CoatTool::Brush, true) | (CoatTool::Eraser, _) => ("Take paint off", Brush::Paint { material: None, strength: b.strength }),
                (CoatTool::Blend, _) => ("Blend paint", Brush::BlendPaint { amount: b.strength }),
                (CoatTool::Stamp, _) => ("Stamp paint", Brush::CopyPaint { from: self.stamp_from?, strength: b.strength }),
                _ => return None,
            },
            Holding::Shape if held.smooth && self.tool.brushes() => ("Smooth", Brush::Smooth { amount: b.strength }),
            Holding::Shape => match (self.tool, held.other) {
                (ShapeTool::Raise, false) | (ShapeTool::Dig, true) => ("Raise", hill(1.0)),
                (ShapeTool::Dig, false) | (ShapeTool::Raise, true) => ("Dig", hill(-1.0)),
                (ShapeTool::CutOut, _) => {
                    let depth = self.ways.depth;
                    ("Cut out", if self.ways.floor { Brush::CutOut { depth } } else { Brush::Raise { by: -depth } })
                }
                (ShapeTool::Cliff, down) => {
                    let w = &self.ways;
                    let by = if down { -w.cliff } else { w.cliff };
                    ("Cliff", Brush::Cliff { by, wall: w.wall, rough: w.ragged, seed: w.seed, facing: None })
                }
                (ShapeTool::Hole, fill) => (if fill { "Close a hole" } else { "Hole" }, Brush::Hole { fill }),
                (ShapeTool::Smooth, _) => ("Smooth", Brush::Smooth { amount: b.strength }),
                (ShapeTool::Flatten, _) => {
                    let w = &self.ways;
                    ("Flatten", Brush::Flatten { to: w.level, amount: b.strength, side: w.side, lean: grips::lean_of(w.angle, w.way) })
                }
                (ShapeTool::Roughen, _) => {
                    let by = (b.strength * b.size * ROUGH).clamp(0.02, MAX_BY);
                    let brush = Brush::Noise { by, scale: self.ways.bump, octaves: 4, seed: self.ways.seed, ridged: self.ways.ridged };
                    ("Roughen", brush)
                }
                _ => return None,
            },
        };
        let mut stroke = Stroke::new(brush, vec![at], b.size);
        (stroke.soft, stroke.falloff) = match (self.holding, self.tool) {
            // Its soft edge is its wall.
            (Holding::Shape, ShapeTool::CutOut) => ((self.ways.wall / b.size).min(1.0), Falloff::Linear),
            (Holding::Shape, ShapeTool::Cliff) => (b.soft, Falloff::Smooth),
            _ => (b.soft, self.ways.falloff),
        };
        Some((name, stroke))
    }

    /// What dragging the tool in hand from `from` to `to` does. Too short a
    /// drag does nothing.
    fn dragged(&self, from: Vec3, to: Vec3) -> Vec<Op> {
        let (w, b) = (&self.ways, self.shape);
        let on = [from[0], from[1]];
        let line = [on, grips::straight(on, [to[0], to[1]], self.held.smooth && self.tool.lines())];
        let to = [line[1][0], line[1][1], to[2]];
        let far = (to[0] - from[0]).hypot(to[1] - from[1]) >= LEAST;
        let op = match self.tool {
            ShapeTool::Ramp if far => {
                Op::Ramp(Ramp { path: vec![from, to], width: b.size, soft: b.size * b.soft, side: w.side })
            }
            ShapeTool::Slice if far => Op::Slice(Slice { line, by: w.shift, wall: w.wall, reach: w.reach }),
            ShapeTool::Mirror if far => Op::Mirror(Mirror { line, symmetry: w.symmetry, seam: w.seam }),
            ShapeTool::Water => {
                let base = self.pressed.map_or(from[2], |(_, z)| z);
                Op::Water { level: Some(grips::even(base + to[2] - from[2])) }
            }
            ShapeTool::PullUp if (to[2] - from[2]).abs() >= 0.05 => {
                let by = (to[2] - from[2]).clamp(-MAX_BY, MAX_BY);
                Op::Extrude(Extrude { outline: round(line[0], b.size), by, wall: w.wall, flat: w.flat })
            }
            ShapeTool::Copy => {
                let Some(source) = self.source else { return Vec::new() };
                let area = Area::Circle { at: source, radius: b.size };
                let soft = b.size * b.soft;
                Op::Stamp(Stamp { turn: w.turn, flip: w.flip, scale: w.scale, rise: w.taller, ..Stamp::new(area, line[1], soft) })
            }
            _ => return Vec::new(),
        };
        self.on_both(vec![op])
    }

    /// New land under the brush at `at`, no larger than it: hills of a whole
    /// map would be one slope there.
    fn new_land(&self, at: [f32; 2]) -> Op {
        let (b, w) = (self.shape, &self.ways);
        let (rise, scale) = w.style.size();
        let part = (b.size * 2.0 / scale).min(1.0);
        let area = Area::Circle { at, radius: b.size };
        let rise = w.rise.or(Some((rise * part).max(0.5)));
        let scale = Some((scale * part).max(8.0));
        Op::Regenerate(Regenerate { rise, scale, soft: b.size * b.soft, ..Regenerate::new(area, w.style, w.seed) })
    }

    /// Whether the last step is made from a seed, and so has another one.
    pub fn seeded(&self) -> bool {
        let last = self.sheet.as_ref().and_then(|s| s.recipe().steps.last());
        !self.busy() && last.is_some_and(|s| s.ops.iter().any(|op| another(op).is_some()))
    }

    /// What new land all over the sheet wears: its own country's ground, while
    /// the sheet has the look it was laid with. One that was chosen stays.
    fn land_look(&self, op: &Op) -> Option<Op> {
        let Op::Regenerate(Regenerate { area: Area::All, style, .. }) = op else { return None };
        let ground = self.sheet.as_ref()?.ground();
        let laid = |look: Look| look.dress(ground, &look.offers()).ok().map(|d| d.paint);
        let (first, own) = (laid(Look::FIRST)?, laid(style.look())?);
        (first.paint == *ground.paint() && own.paint != first.paint).then_some(Op::Paint(own))
    }

    /// Where `ray` meets the ground first. With Edge in hand it goes on past
    /// the sheet at the height that was laid at.
    pub fn hit(&self, ray: &Ray) -> Option<Vec3> {
        let past = || self.sheet.as_ref().filter(|_| self.edging()).and_then(|s| ground_hit(ray, s.recipe().z));
        self.meets(ray).or_else(past)
    }

    fn meets(&self, ray: &Ray) -> Option<Vec3> {
        let len = (0..3).map(|a| ray.dir[a] * ray.dir[a]).sum::<f32>().sqrt();
        if !(len > 0.0) {
            return None;
        }
        let dir = ray.dir.map(|v| v / len);
        let at = |t: f32| [0, 1, 2].map(|a| ray.origin[a] + dir[a] * t);
        // How far the ray is above the ground there; none off the sheet.
        let over = |t: f32| {
            let p = at(t);
            Some(p[2] - self.height([p[0], p[1]])?)
        };
        let mut last: Option<(f32, f32)> = None;
        let mut t = 0.0;
        while t < SIGHT {
            let now = over(t).map(|h| (t, h));
            if let (Some((from, was)), Some((_, h))) = (last, now)
                && (was > 0.0) != (h > 0.0)
            {
                let (mut lo, mut hi) = (from, t);
                for _ in 0..12 {
                    let mid = (lo + hi) / 2.0;
                    if over(mid).is_some_and(|m| (m > 0.0) == (was > 0.0)) { lo = mid } else { hi = mid }
                }
                let p = at(hi);
                return self.on_ground([p[0], p[1]]);
            }
            last = now;
            // Far above the ground a longer step still cannot pass a hill.
            t += now.map_or(1.0, |(_, h)| (h.abs() * 0.25).clamp(0.25, 4.0));
        }
        None
    }

    /// Works out what is under the brush again when it or the ground moved.
    pub(crate) fn look_under(&mut self) {
        let (Some(at), Some(sheet)) = (self.cursor, &self.sheet) else { return };
        let size = self.bristles().size;
        let key = (sheet.rev(), [at[0], at[1], size].map(f32::to_bits), self.climbers.len());
        if self.under.as_ref().is_some_and(|(was, _)| *was == key) {
            return;
        }
        let (ground, place) = (sheet.ground(), [at[0], at[1]]);
        let Some(point) = ground.at_place(place) else {
            self.under = None;
            return;
        };
        let shape = ground.relief(place, size).map(|r| {
            let (up, down) = (r.highest - r.round, r.round - r.lowest);
            match up.max(down) {
                most if most < 0.2 => "Level ground".to_owned(),
                _ if up >= down => format!("Hill, {up:.1} high"),
                _ => format!("Hollow, {down:.1} deep"),
            }
        });
        let cannot = self.climbers.iter().find(|who| ground.climb(place, size, who).is_ok_and(|c| c.ok == Some(false)));
        let blocks = cannot.map(|who| format!("{} can't climb it", a_climber(&who.name)));
        let paint = weights(sheet, place).map_or([0.0; 4], |w| w.map(|v| f32::from(v) / 255.0));
        self.under = Some((key, Under { z: point.z, slope: point.slope, shape: shape.unwrap_or_default(), blocks, paint }));
    }

    /// Counts a few of the blocks that changed.
    fn count(&mut self) {
        let Some(sheet) = &self.sheet else { return };
        for _ in 0..4 {
            let Some(block) = self.uncounted.pop_first() else { return };
            let ground = sheet.ground();
            let cells = || (0..CELLS * CELLS).map(move |i| [block[0] * CELLS + i % CELLS, block[1] * CELLS + i / CELLS]);
            let stuck = |who: &Climber| cells().map(|[c, r]| if ground.bare(c, r) { Some(0) } else { ground.passable(c, r, who).map(|ok| u32::from(!ok)) }).sum();
            let mut counted = Counted {
                steep: self.climbers.iter().map(stuck).collect(),
                holes: cells().filter(|&[c, r]| ground.bare(c, r)).count() as u32,
                paint: [0; 4],
            };
            if let Some(patch) = ground.patch(block) {
                for w in patch.weights.chunks_exact(4) {
                    for (n, v) in counted.paint.iter_mut().zip(w) {
                        *n += u32::from(*v);
                    }
                }
            }
            self.counted.insert(block, counted);
        }
    }
}

/// How far a pointer's ray is followed, in world units.
const SIGHT: f32 = 2_000.0;

/// The last step, if it is a hill or a hollow made by one stroke.
fn last_hill(sheet: &Sheet) -> Option<&Stroke> {
    match sheet.recipe().steps.last()?.ops.first()? {
        Op::Stroke(s) if rise(&s.brush).is_some() && sheet.undo_name().is_some() => Some(s),
        _ => None,
    }
}

/// How far up a stroke takes the ground, or down below 0, for one that goes
/// by a height.
fn rise(brush: &Brush) -> Option<f32> {
    match brush {
        Brush::Raise { by } | Brush::Cliff { by, .. } => Some(*by),
        Brush::CutOut { depth } => Some(-depth),
        _ => None,
    }
}

/// `brush` with another height. A trench goes no higher than the ground.
fn risen(brush: Brush, to: f32) -> Brush {
    match brush {
        Brush::Raise { .. } => Brush::Raise { by: to },
        Brush::Cliff { wall, rough, seed, facing, .. } => Brush::Cliff { by: to, wall, rough, seed, facing },
        Brush::CutOut { .. } => Brush::CutOut { depth: (-to).max(0.0) },
        other => other,
    }
}

/// What a cell of the ground is, a share of 255 for each layer.
fn weights(sheet: &Sheet, at: [f32; 2]) -> Option<Weights> {
    let ground = sheet.ground();
    ground.at_place(at)?;
    let cell = [0, 1].map(|a| {
        let from = f64::from(ground.at()[a]) * ground_edit::sheet::SIZE;
        let last = ground.blocks()[a] * CELLS - 1;
        (((f64::from(at[a]) - from) / ground_edit::sheet::CELL).max(0.0) as usize).min(last)
    });
    let patch = ground.patch(cell.map(|c| c / CELLS))?;
    let i = (cell[1] % CELLS * CELLS + cell[0] % CELLS) * 4;
    patch.weights.get(i..i + 4)?.try_into().ok()
}

/// Two dozen corners of a circle.
fn round(at: [f32; 2], radius: f32) -> Vec<[f32; 2]> {
    (0..24)
        .map(|k| {
            let (s, c) = (std::f32::consts::TAU * k as f32 / 24.0).sin_cos();
            [at[0] + radius * c, at[1] + radius * s]
        })
        .collect()
}

/// `A Warthog`, for a climber's own name.
pub fn a_climber(name: &str) -> String {
    let mut letters = name.chars();
    let first = letters.next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
    format!("A {first}{}", letters.as_str().replace('_', " "))
}

/// Why there is no ground here, as the pane and the calls say it.
pub fn no_sheet(map: &str) -> String {
    format!("{map} has no ground sheet: its ground is structure")
}

/// How long one frame spends on a file being opened.
const A_FRAME: Duration = Duration::from_millis(8);

#[cfg_attr(test, heard_macro::heard)]
impl DeskMut<'_> {
    fn terrain_target(&self) -> Result<(String, String), String> {
        if !self.session.is_open() {
            return Err("Open a level first".into());
        }
        let map = self.loaded_map.or_else(|| self.session.map_name()).map(bare_map).filter(|m| !m.is_empty());
        let map = map.ok_or("This level has no name to keep its ground under: save it first")?;
        Ok((self.store.ground_home(), map))
    }

    /// The ground of the open level, read when it is another than before.
    pub(crate) fn terrain_follow(&mut self) -> Result<(), String> {
        let key = match self.terrain_target() {
            Ok(key) => key,
            Err(why) => {
                if self.terrain.key.is_some() {
                    self.terrain_forget();
                }
                return Err(why);
            }
        };
        if self.terrain.key.as_ref() == Some(&key) {
            return Ok(());
        }
        self.terrain_forget();
        let opened = self.store.read_terrain(&key.0, &key.1).and_then(|text| {
            let Some(text) = text else { return Ok(None) };
            let recipe = Recipe::parse(&text).map_err(|e| format!("the ground of {} in {} does not read: {e}", key.1, key.0))?;
            Opening::new(recipe).map(Some)
        });
        self.terrain.key = Some(key);
        self.terrain_see_built();
        match opened {
            Ok(opening) => self.terrain.opening = opening,
            Err(why) => {
                self.terrain.problem = Some(why.clone());
                self.error(why);
            }
        }
        Ok(())
    }

    /// Reads what ground the built map has: it was built again, or another
    /// is open.
    pub(crate) fn terrain_see_built(&mut self) {
        self.terrain.built = self.store.built_ground();
        self.terrain.built_caves = self.terrain.built.as_ref().map(Recipe::caves).unwrap_or_default();
    }

    /// The next tick reads the open level's ground again.
    pub(crate) fn terrain_forget(&mut self) {
        let g = &mut *self.terrain;
        (g.sheet, g.opening, g.key, g.problem) = (None, None, None, None);
        (g.gesture, g.run, g.under, g.cursor, g.source, g.chosen) = (None, None, None, None, None, None);
        g.stamp_from = None;
        (g.game_refused, g.said, g.things, g.stood, g.grown, g.laid) = (None, None, None, None, None, None);
        g.outbox.clear();
        g.undrawn.clear();
        g.counted.clear();
        g.uncounted.clear();
        g.roam = None;
        g.layer = 0;
        g.picked = Default::default();
        g.copies = Copies::default();
    }

    /// Ground's or Paint's pointer on the sheet, or neither. What was under
    /// way ends as it would when the button comes up.
    pub(crate) fn terrain_hold(&mut self, holding: Holding) -> Result<(), String> {
        if self.terrain.holding != holding {
            self.terrain_up();
        }
        if holding != Holding::Nothing {
            self.terrain_follow()?;
            // One tool has the pointer.
            if self.path_tool.on {
                self.path_set_tool(false)?;
            }
            if self.water.on {
                self.water_set_tool(false)?;
            }
            self.terrain_see_climbers();
        }
        self.terrain.cursor = None;
        self.terrain.holding = holding;
        Ok(())
    }

    /// Who climbs what, by the block-out's gauges.
    fn terrain_see_climbers(&mut self) {
        let climbers = self.blockout.gauges.as_ref().map(|g| g.climbers()).unwrap_or_default();
        if climbers != self.terrain.climbers {
            self.terrain.climbers = climbers;
            self.terrain.roam = None;
            self.terrain.counted.clear();
            if let Some(sheet) = &self.terrain.sheet {
                self.terrain.uncounted = sheet.ground().block_ids().collect();
            }
        }
    }

    /// Once a frame: the file goes on opening, weather goes on a step, and
    /// what changed is counted.
    pub(crate) fn terrain_tick(&mut self) {
        if self.terrain_follow().is_err() {
            return;
        }
        if let Some(mut opening) = self.terrain.opening.take() {
            let began = Instant::now();
            loop {
                match opening.advance() {
                    Ok(false) if began.elapsed() < A_FRAME => {}
                    Ok(false) => {
                        self.terrain.opening = Some(opening);
                        crate::perf::keep_drawing("ground opening");
                        break;
                    }
                    Ok(true) => {
                        self.terrain.sheet = Some(opening.finish());
                        self.terrain.all_changed();
                        self.terrain_stand();
                        break;
                    }
                    Err(why) => {
                        self.terrain.problem = Some(why.clone());
                        self.error(why);
                        break;
                    }
                }
            }
        }
        self.terrain_step();
        self.terrain.count();
        if !self.terrain.uncounted.is_empty() {
            crate::perf::keep_drawing("ground counted");
        } else if self.terrain.holding == Holding::Shape && !self.terrain.busy() {
            self.terrain_roam();
        }
    }

    /// Works out where people get to when the ground or a player start moved.
    fn terrain_roam(&mut self) {
        let Some(sheet) = &self.terrain.sheet else { return };
        let block = BlockKind::StartingLocations;
        let starts: Vec<[f32; 2]> = self.session.scenario().map_or_else(Vec::new, |scn| {
            let at = |i| scn.get(block, i, "position").ok()?.as_vec3().map(|[x, y, _]| [x, y]);
            (0..scn.block(block).len()).filter_map(at).collect()
        });
        let key = (sheet.rev(), starts.iter().map(|at| at.map(f32::to_bits)).collect());
        if self.terrain.roam.as_ref().is_some_and(|(was, _)| *was == key) {
            return;
        }
        let (ground, climbers) = (sheet.ground(), &self.terrain.climbers);
        let roam = Roam {
            starts: starts.len(),
            // The player is the first of them.
            off: climbers.first().and_then(|player| ground.way_off(&starts, player)),
            slopes: climbers.iter().map(|who| (who.name.clone(), ground.slopes(who))).collect(),
        };
        self.terrain.roam = Some((key, roam));
        crate::perf::keep_drawing("ground counted");
    }

    /// The next step of the weather or the new ground.
    fn terrain_step(&mut self) {
        let Some((name, mut run)) = self.terrain.run.take() else { return };
        let Some(sheet) = self.terrain.sheet.as_mut() else { return };
        crate::perf::keep_drawing("ground run");
        match run.step(sheet.ground_mut()) {
            Ok(Some(change)) => {
                self.terrain.changed(&change.blocks);
                self.terrain.run = Some((name, run));
            }
            Ok(None) => self.terrain_ran(name, run),
            Err(why) => {
                self.error(format!("{name}: {why}"));
                self.terrain_ran(name, run);
            }
        }
    }

    fn terrain_ran(&mut self, name: &'static str, run: Run) {
        // Stopped before anything was done.
        let Some(op) = run.op() else { return self.terrain_give_up(run) };
        let (look, mut edit) = (self.terrain.land_look(&op), run.finish());
        let mut ops = vec![op];
        if let Some((size, first)) = self.terrain.grown.take() {
            edit = first.then(&edit);
            ops.insert(0, size);
        }
        if let (Some(look), Some(sheet)) = (look, self.terrain.sheet.as_mut()) {
            match sheet.attempt(std::slice::from_ref(&look)) {
                Ok((worn, blocks)) => {
                    edit = edit.then(&worn);
                    ops.push(look);
                    self.terrain.changed(&blocks);
                }
                Err(why) => self.error(format!("the ground keeps the look it had: {why}")),
            }
        }
        if let Err(why) = self.terrain_keep(Step::new(name, ops), edit) {
            self.error(why);
        }
    }

    /// Stops the weather or the new ground where it is: what is there is a
    /// step. False when nothing ran.
    pub(crate) fn terrain_stop(&mut self) -> bool {
        let Some((name, run)) = self.terrain.run.take() else { return false };
        self.terrain_ran(name, run);
        true
    }

    /// Gives up the weather or the new ground under way: the ground is as it
    /// was. False when nothing ran.
    pub(crate) fn terrain_cancel(&mut self) -> bool {
        let Some((_, run)) = self.terrain.run.take() else { return false };
        self.terrain_give_up(run);
        true
    }

    fn terrain_give_up(&mut self, run: Run) {
        // One in place of a step, which Redo has: that is done again.
        let instead = self.terrain.stood.take().is_some();
        let clock = self.session.step_clock();
        let Some(sheet) = self.terrain.sheet.as_mut() else { return };
        let mut blocks = Vec::new();
        let mut back = run.cancel(sheet.ground_mut()).map(|change| blocks.extend(change.blocks)).map_err(|e| e.to_string());
        let grown = self.terrain.grown.take();
        if back.is_ok()
            && let Some((_, edit)) = grown
        {
            back = sheet.put_back(&edit).map(|all| blocks = all);
        }
        if instead && back.is_ok() {
            back = sheet.redo(&clock).map(|change| blocks.extend(change.into_iter().flat_map(|c| c.blocks)));
        }
        self.terrain.changed(&blocks);
        if let Err(why) = back {
            self.error(why);
        }
    }

    /// The last step again from the next seed, in its place: other hills or
    /// other bumps, as far and as high. The step stays one step.
    pub(crate) fn terrain_again(&mut self) -> Result<(), String> {
        self.terrain_ready()?;
        let Some(step) = self.terrain.sheet.as_ref().and_then(|s| s.recipe().steps.last()) else {
            return Err("there is nothing to make again".into());
        };
        let name = step.name.clone();
        let mut seed = None;
        let mut next = |op: &Op| match another(op) {
            Some((op, from)) => {
                seed = Some(from);
                op
            }
            None => op.clone(),
        };
        let ops: Vec<Op> = step.ops.iter().map(&mut next).collect();
        let Some(seed) = seed else {
            return Err(format!("{name} is not made from a seed: new land, weather, Roughen, Cliff and Cave are"));
        };
        self.terrain_instead(&name, ops)?;
        self.terrain.ways.seed = seed;
        Ok(())
    }

    /// Does `ops` in place of the last step, as the same one step.
    fn terrain_instead(&mut self, name: &str, ops: Vec<Op>) -> Result<(), String> {
        self.terrain_ready()?;
        let clock = self.session.step_clock();
        let Some(sheet) = self.terrain.sheet.as_mut() else { return Ok(()) };
        // What stands there is measured from the ground as it was, not from
        // the ground without the step.
        let was = Stood::on(sheet.ground());
        let mut blocks = sheet.undo(&clock)?.map(|c| c.blocks).unwrap_or_default();
        let done = match ops.first() {
            Some(op @ (Op::Erode(_) | Op::Regenerate(_))) => Run::new(sheet.ground(), op).map(Err).map_err(|e| e.to_string()),
            _ => sheet.attempt(&ops).map(Ok),
        };
        match done {
            Ok(done) => {
                self.terrain.stood = Some(was);
                match done {
                    Ok((edit, more)) => {
                        blocks.extend(more);
                        self.terrain.changed(&blocks);
                        self.terrain_keep(Step::new(name, ops), edit)
                    }
                    Err(run) => {
                        self.terrain.changed(&blocks);
                        let name = [NEW_LAND, WEAR, "Erode"].into_iter().find(|n| *n == name).unwrap_or(NEW_GROUND);
                        self.terrain.run = Some((name, run));
                        Ok(())
                    }
                }
            }
            Err(why) => {
                let back = sheet.redo(&clock).err();
                Err(back.unwrap_or(why))
            }
        }
    }

    /// Whether the ground can be changed now, or why not.
    pub(crate) fn terrain_ready(&mut self) -> Result<(), String> {
        self.terrain_follow()?;
        if let Some(why) = &self.terrain.problem {
            return Err(why.clone());
        }
        if let Some((done, of)) = self.terrain.opening() {
            return Err(format!("the ground is still opening, {done} of {of} steps done"));
        }
        if let Some((name, done, of)) = self.terrain.running() {
            return Err(format!("{name} is at step {done} of {of}: stop it first"));
        }
        if self.terrain.gesture.is_some() {
            return Err("a stroke is being drawn".into());
        }
        if self.terrain.sheet.is_none() {
            return Err(no_sheet(self.terrain.key.as_ref().map_or("This level", |k| k.1.as_str())));
        }
        Ok(())
    }

    /// What is on the ground as `edit` becomes a step and goes in the file,
    /// and what stands on it goes with it. When it cannot be written it is
    /// taken back, and Redo tries again.
    fn terrain_keep(&mut self, step: Step, edit: Edit) -> Result<(), String> {
        let back = edit.moves_ground().then(|| edit.inverse());
        let clock = self.session.step_clock();
        let Some(sheet) = self.terrain.sheet.as_mut() else { return Ok(()) };
        let kept = sheet.keep(step, edit, Some(&clock));
        if kept {
            self.terrain.copies.undone.clear();
        }
        if !kept && self.terrain.stood.is_none() {
            return Ok(());
        }
        let Err(why) = self.terrain_write() else {
            if self.terrain.stood.is_some() {
                self.terrain_stand();
            } else if let Some(back) = &back {
                self.terrain_moved(back);
            }
            return Ok(());
        };
        self.terrain.stood = None;
        if !kept {
            return Err(why);
        }
        if let Some(Ok(Some(change))) = self.terrain.sheet.as_mut().map(|sheet| sheet.undo(&clock)) {
            self.terrain.changed(&change.blocks);
        }
        Err(why)
    }

    fn terrain_write(&mut self) -> Result<(), String> {
        let (_, map) = self.terrain_target()?;
        let Some(sheet) = &self.terrain.sheet else { return Ok(()) };
        let home = self.store.write_terrain(&map, &sheet.recipe().text()?)?;
        self.terrain.key = Some((home, map));
        Ok(())
    }

    /// Lays a new sheet under the level, as `recipe` says, in place of any it
    /// has. Its steps are done as a file's are.
    pub(crate) fn terrain_lay(&mut self, recipe: Recipe) -> Result<(), String> {
        self.terrain_follow()?;
        // A file that does not read may still be mended by hand.
        if let Some(why) = &self.terrain.problem {
            return Err(why.clone());
        }
        let text = recipe.text()?;
        let opening = Opening::new(recipe)?;
        let (_, map) = self.terrain_target()?;
        let home = self.store.write_terrain(&map, &text)?;
        let was = self.terrain.sheet.as_ref().map(|s| Stood::on(s.ground()));
        self.terrain_forget();
        self.terrain.key = Some((home, map));
        self.terrain.opening = Some(opening);
        self.terrain.stood = was;
        self.terrain_see_built();
        Ok(())
    }

    /// The sheet a level without one starts with: level ground under all of
    /// it.
    pub(crate) fn terrain_first(&self) -> Recipe {
        let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
        for p in self.session.world().0.iter().flat_map(|t| t.p) {
            for a in 0..3 {
                (lo[a], hi[a]) = (lo[a].min(p[a]), hi[a].max(p[a]));
            }
        }
        if lo[0] > hi[0] {
            (lo, hi) = ([-64.0, -64.0, 0.0], [64.0, 64.0, 0.0]);
        }
        Recipe::under(lo, hi)
    }

    /// Does `ops` as one step. Weather and new ground are done whole here;
    /// [`Self::terrain_run`] shows them happen.
    pub(crate) fn terrain_do(&mut self, name: &str, ops: Vec<Op>) -> Result<(), String> {
        self.terrain_ready()?;
        let Some(sheet) = self.terrain.sheet.as_mut() else { return Ok(()) };
        let dry = sheet.ground().water().is_none();
        let (edit, blocks) = sheet.attempt(&ops)?;
        self.water.flooded |= dry && sheet.ground().water().is_some();
        self.terrain.changed(&blocks);
        self.terrain_keep(Step::new(name, ops), edit)
    }

    /// The level's lakes, rivers and pools stand here now: their shores are
    /// painted, and the file says where they are for the build. Left for
    /// later while the ground is being changed.
    pub(crate) fn terrain_pools(&mut self, pools: Vec<Stretch>) -> Result<(), String> {
        if self.terrain.busy() {
            return Ok(());
        }
        let Some(sheet) = self.terrain.sheet.as_mut() else { return Ok(()) };
        let blocks = sheet.set_pools(pools)?;
        self.terrain.changed(&blocks);
        self.terrain_write()
    }

    /// Begins weather or new ground, a step a frame.
    pub(crate) fn terrain_run(&mut self, name: &'static str, op: &Op) -> Result<(), String> {
        self.terrain_ready()?;
        let Some(sheet) = &self.terrain.sheet else { return Ok(()) };
        let run = Run::new(sheet.ground(), op).map_err(|e| e.to_string())?;
        self.terrain.run = Some((name, run));
        Ok(())
    }

    /// Wear it down: weather over the whole ground.
    pub(crate) fn terrain_wear(&mut self) -> Result<(), String> {
        let w = self.terrain.ways;
        let time = w.long.round().max(1.0) as u32;
        let op = Op::Erode(Erode { rain: w.rain, settle: w.settle, seed: w.seed, time, ..Erode::new(Area::All) });
        self.terrain_run(WEAR, &op)
    }

    /// New ground, from the style and the seed.
    pub(crate) fn terrain_renew(&mut self) -> Result<(), String> {
        let w = self.terrain.ways;
        let op = Op::Regenerate(Regenerate { rise: w.rise, ..Regenerate::new(Area::All, w.style, w.seed) });
        self.terrain_run(NEW_GROUND, &op)
    }

    /// The button went down on the ground at `at`.
    pub(crate) fn terrain_down(&mut self, at: Vec3, held: Held) {
        if let Err(why) = self.terrain_ready() {
            return self.info(why);
        }
        let place = [at[0], at[1]];
        let g = &mut *self.terrain;
        let Some(sheet) = g.sheet.as_mut() else { return };
        // The first press says where the paint comes from, and so does one
        // with Ctrl after it.
        if g.holding == Holding::Coat && g.coat == CoatTool::Stamp && !held.take && (held.other || g.stamp_from.is_none()) {
            g.stamp_from = Some(place);
            return;
        }
        if g.holding == Holding::Coat && (held.take || g.coat == CoatTool::Pick) {
            if let Some(w) = weights(sheet, place) {
                g.layer = (0..w.len()).rev().max_by_key(|&k| w[k]).unwrap_or(0);
            }
            return;
        }
        if g.holding == Holding::Coat && g.coat == CoatTool::Fill {
            let material = (!held.other).then_some(g.layer);
            let fill = Op::Fill(Fill { area: Area::All, soft: 0.0, material, strength: 1.0 });
            if let Err(why) = self.terrain_do("Fill", vec![fill]) {
                self.error(why);
            }
            return;
        }
        if g.holding == Holding::Shape {
            match g.tool {
                // The height and the slope there are what it brings the rest to.
                ShapeTool::Flatten if held.take => {
                    if let Some(p) = sheet.ground().at_place(place) {
                        let [x, y, up] = p.normal;
                        (g.ways.angle, g.ways.way) = grips::angle_of([-x / up, -y / up]);
                        g.ways.level = Some(p.z);
                    }
                    return;
                }
                ShapeTool::Copy if held.take || g.source.is_none() => {
                    g.source = Some(place);
                    return;
                }
                ShapeTool::Erode => {
                    let (b, w) = (g.shape, g.ways);
                    let area = Area::Circle { at: place, radius: b.size };
                    let time = (b.strength * RAIN).round().max(1.0) as u32;
                    let op = Erode { soft: b.size * b.soft, rain: w.rain, settle: w.settle, seed: w.seed, time, ..Erode::new(area) };
                    if let Err(why) = self.terrain_run("Erode", &Op::Erode(op)) {
                        self.error(why);
                    }
                    return;
                }
                ShapeTool::Land => {
                    // There again is another one, in place of the last.
                    let there = |op: &Op| match op {
                        Op::Regenerate(Regenerate { area: Area::Circle { at, radius }, .. }) => {
                            (at[0] - place[0]).hypot(at[1] - place[1]) < radius * 0.5
                        }
                        _ => false,
                    };
                    let same = sheet.recipe().steps.last().and_then(|s| s.ops.first()).is_some_and(there);
                    let done = if same {
                        g.ways.seed = next_seed(g.ways.seed);
                        let op = g.new_land(place);
                        self.terrain_instead(NEW_LAND, vec![op])
                    } else {
                        let op = g.new_land(place);
                        self.terrain_run(NEW_LAND, &op)
                    };
                    if let Err(why) = done {
                        self.error(why);
                    }
                    return;
                }
                ShapeTool::Lock => {
                    g.gesture = Some(Gesture::Lock { on: !held.other, last: [f32::INFINITY; 2], ops: Vec::new(), edit: Edit::default() });
                    return self.terrain_drag(at);
                }
                ShapeTool::Cave => {
                    g.gesture =
                        Some(Gesture::Dig { trail: Vec::new(), fill: held.other, ops: Vec::new(), edit: Edit::default(), why: None });
                    return self.terrain_drag(at);
                }
                ShapeTool::Edge => {
                    let (to, ends) = (Resize::of(sheet.ground()), edges::nearest(sheet.ground(), place));
                    g.gesture = Some(Gesture::Edge { from: at, ends, to, loses: Ok(Loses::default()), full: false });
                    return;
                }
                ShapeTool::Water if held.other => {
                    if sheet.ground().water().is_some()
                        && let Err(why) = self.terrain_do("Take the water away", vec![Op::Water { level: None }])
                    {
                        self.error(why);
                    }
                    return;
                }
                ShapeTool::Ramp | ShapeTool::Slice | ShapeTool::Mirror | ShapeTool::PullUp | ShapeTool::Copy | ShapeTool::Water => {
                    // In the water it goes on from the height it has.
                    if g.tool == ShapeTool::Water {
                        self.water.flooded |= sheet.ground().water().is_none();
                        g.pressed = Some((place, sheet.ground().water().map_or(at[2], |level| level.max(at[2]))));
                    }
                    g.gesture = Some(Gesture::Trial { from: at, grip: None, again: false, ops: Vec::new(), edit: Edit::default() });
                    return self.terrain_drag(at);
                }
                _ => {}
            }
        }
        let Some((name, stroke)) = g.stroke_at(place, held) else { return };
        let Some(sheet) = g.sheet.as_mut() else { return };
        match Drag::begin(sheet.ground_mut(), stroke) {
            Ok((drag, change)) => {
                g.gesture = Some(Gesture::Stroke { name, drag });
                g.changed(&change.blocks);
            }
            Err(why) => self.error(why.to_string()),
        }
    }

    /// The button is down and the pointer at `at`: on the ground, or for Pull
    /// up on the line straight up from where it went down.
    pub(crate) fn terrain_drag(&mut self, at: Vec3) {
        if matches!(self.terrain.gesture, Some(Gesture::Edge { .. })) {
            return self.terrain_edge_to(at);
        }
        let g = &mut *self.terrain;
        let Some(mut gesture) = g.gesture.take() else { return };
        let place = [at[0], at[1]];
        let gap = (g.bristles().size * 0.1).max(0.1);
        let apart = |a: [f32; 2]| (a[0] - place[0]).hypot(a[1] - place[1]);
        let mut refused = None;
        match &mut gesture {
            // It went to its own above.
            Gesture::Edge { .. } => {}
            Gesture::Stroke { drag, .. } => {
                let still = drag.stroke().path.last().is_some_and(|&p| apart(p) < gap);
                if let (false, Some(sheet)) = (still, g.sheet.as_mut()) {
                    match drag.extend(sheet.ground_mut(), place) {
                        Ok(change) => g.changed(&change.blocks),
                        Err(why) => refused = Some(why.to_string()),
                    }
                }
            }
            Gesture::Lift { drag, from, by } => {
                let to = (*by + at[2] - *from).clamp(-MAX_BY, MAX_BY);
                let stroke = Stroke { brush: risen(drag.stroke().brush, to), ..drag.stroke().clone() };
                if let (true, Some(sheet)) = (stroke != *drag.stroke(), g.sheet.as_mut()) {
                    match drag.set(sheet.ground_mut(), stroke) {
                        Ok(change) => g.changed(&change.blocks),
                        Err(why) => refused = Some(why.to_string()),
                    }
                }
            }
            Gesture::Trial { from, grip, ops, edit, .. } => {
                let next = match (grip.as_ref(), &g.sheet) {
                    (Some((which, Op::Cave(was))), Some(sheet)) => {
                        g.on_both(vec![Op::Cave(caves::moved(sheet.ground(), was, *which, *from, at))])
                    }
                    (Some((which, was)), _) => g.on_both(vec![grips::moved(was, *which, *from, at, g.held.smooth)]),
                    (None, _) => g.dragged(*from, at),
                };
                if let (true, Some(sheet)) = (next != *ops, g.sheet.as_mut()) {
                    let back = sheet.put_back(edit);
                    let tried = sheet.attempt(&next);
                    if let Ok(blocks) = back {
                        g.changed(&blocks);
                    }
                    match tried {
                        Ok((now, blocks)) => {
                            (*ops, *edit) = (next, now);
                            g.changed(&blocks);
                        }
                        // A step taken by its handle stays as it last could be.
                        Err(why) => {
                            let kept = if grip.is_some() { std::mem::take(ops) } else { Vec::new() };
                            let (now, blocks) = g.sheet.as_mut().and_then(|s| s.attempt(&kept).ok()).unwrap_or_default();
                            (*ops, *edit) = (kept, now);
                            g.changed(&blocks);
                            refused = Some(why);
                        }
                    }
                }
            }
            Gesture::Dig { trail, fill, ops, edit, why } => {
                if caves::goes_on(trail, place, *fill) {
                    // Each is worked out on the ground as it was.
                    let back = g.sheet.as_mut().map(|sheet| sheet.put_back(&std::mem::take(edit)));
                    if let Some(Ok(blocks)) = back {
                        g.changed(&blocks);
                    }
                    let next = if *fill { Ok(g.filled(trail)) } else { g.burrowed(trail) };
                    let tried = next.and_then(|next| match g.sheet.as_mut() {
                        Some(sheet) => sheet.attempt(&next).map(|(now, blocks)| (next, now, blocks)),
                        None => Ok(Default::default()),
                    });
                    (*ops, *why) = match tried {
                        Ok((next, now, blocks)) => {
                            *edit = now;
                            g.changed(&blocks);
                            (next, None)
                        }
                        Err(why) => (Vec::new(), Some(why)),
                    };
                }
            }
            Gesture::Lock { on, last, ops, edit } => {
                if apart(*last) >= g.shape.size * 0.5 {
                    let next = g.on_both(vec![Op::Lock { area: Area::Circle { at: place, radius: g.shape.size }, on: *on }]);
                    if let Some(sheet) = g.sheet.as_mut() {
                        match sheet.attempt(&next) {
                            Ok((now, _)) => {
                                *edit = edit.then(&now);
                                ops.extend(next);
                                *last = place;
                            }
                            Err(why) => refused = Some(why),
                        }
                    }
                }
            }
        }
        self.terrain.gesture = Some(gesture);
        // Said once: the pointer goes on over the same place.
        if let Some(why) = refused
            && self.terrain.said.as_ref() != Some(&why)
        {
            self.info(why.clone());
            self.terrain.said = Some(why);
        }
    }

    /// The button came up: what was done is one step.
    pub(crate) fn terrain_up(&mut self) {
        let Some(gesture) = self.terrain.gesture.take() else { return };
        self.terrain.said = None;
        if let Gesture::Edge { to, .. } = gesture {
            if let Err(why) = self.terrain_resize(to) {
                self.error(why);
            }
            return;
        }
        // A mirror taken up again takes along what it did, else what is asked.
        let held = self.terrain.copies.held.take().map(|c| Along::of(&c.half));
        let things = match gesture {
            Gesture::Trial { grip: Some(_), .. } => held,
            _ => self.terrain.ways.along(),
        };
        if let Gesture::Dig { trail, fill, ops, why, .. } = &gesture {
            self.terrain_dug(trail, *fill, ops, why.as_deref());
        }
        let (name, ops, edit) = match gesture {
            Gesture::Dig { fill, ops, edit, .. } => (if fill { "Fill in a cave" } else { "Cave" }, ops, edit),
            Gesture::Stroke { name, drag } => (name, vec![Op::Stroke(drag.stroke().clone())], drag.finish()),
            Gesture::Lift { drag, .. } => {
                let name = match (self.terrain.tool, rise(&drag.stroke().brush)) {
                    (tool @ (ShapeTool::CutOut | ShapeTool::Cliff), _) => tool.name(),
                    (_, Some(by)) if by < 0.0 => "Dig",
                    _ => "Raise",
                };
                (name, vec![Op::Stroke(drag.stroke().clone())], drag.finish())
            }
            Gesture::Trial { ops, edit, .. } => (self.terrain.tool.name(), ops, edit),
            Gesture::Lock { on, ops, edit, .. } => (if on { "Lock" } else { "Unlock" }, ops, edit),
            Gesture::Edge { .. } => return,
        };
        // A stroke's other half is done when it is whole.
        let half = match (&ops[..], self.terrain.holding) {
            ([op @ Op::Stroke(_)], Holding::Shape) => self.terrain.ways.halves.other(self.terrain.middle(), op),
            _ => None,
        };
        let (mut ops, mut edit) = (ops, edit);
        if let (Some(half), Some(sheet)) = (half, self.terrain.sheet.as_mut()) {
            match sheet.attempt(std::slice::from_ref(&half)) {
                Ok((other, blocks)) => {
                    edit = edit.then(&other);
                    ops.push(half);
                    self.terrain.changed(&blocks);
                }
                Err(why) => self.error(format!("the other half stays as it was: {why}")),
            }
        }
        let mirrors = things.filter(|_| matches!(ops[..], [Op::Mirror(_)])).map(|along| (along, ops.clone()));
        let caves = self.terrain.caves_left(&ops);
        let before = self.terrain_steps();
        if let Err(why) = self.terrain_keep(Step::new(name, ops), edit) {
            return self.error(why);
        }
        if !caves.is_empty() {
            self.info(format!("no room on the other half for {}: it stays on this one alone", caves.join(", ")));
        }
        if let Some((along, ops)) = mirrors {
            let alone = self.terrain_steps() == before;
            self.terrain_copy_drawn(&ops, along, alone);
        }
    }

    /// Gives up what the button is doing. False when it does nothing.
    pub(crate) fn terrain_drop(&mut self) -> bool {
        let Some(gesture) = self.terrain.gesture.take() else { return false };
        (self.terrain.said, self.terrain.stood) = (None, None);
        let clock = self.session.step_clock();
        let Some(sheet) = self.terrain.sheet.as_mut() else { return true };
        let put = |done: ground_edit::Result<ground_edit::Change>| done.map(|c| c.blocks).map_err(|e| e.to_string());
        let back = match gesture {
            Gesture::Stroke { drag, .. } => put(drag.cancel(sheet.ground_mut())),
            // The hill as it was is the step Redo has.
            Gesture::Lift { drag, .. } => put(drag.cancel(sheet.ground_mut())).and_then(|mut blocks| {
                blocks.extend(sheet.redo(&clock)?.map(|c| c.blocks).unwrap_or_default());
                Ok(blocks)
            }),
            Gesture::Trial { grip: Some(_), again: true, edit, .. } => sheet.put_back(&edit).and_then(|mut blocks| {
                blocks.extend(sheet.redo(&clock)?.map(|c| c.blocks).unwrap_or_default());
                Ok(blocks)
            }),
            Gesture::Trial { edit, .. } | Gesture::Lock { edit, .. } | Gesture::Dig { edit, .. } => sheet.put_back(&edit),
            Gesture::Edge { .. } => Ok(Vec::new()),
        };
        match back {
            Ok(blocks) => self.terrain.changed(&blocks),
            Err(why) => self.error(why),
        }
        let held = self.terrain.copies.held.take();
        self.terrain_copy_again(held);
        true
    }

    /// The last hill's arrow was taken at height `from`: its stroke is drawn
    /// again as it is dragged.
    pub(crate) fn terrain_lift(&mut self, from: f32) {
        if self.terrain.busy() {
            return;
        }
        let clock = self.session.step_clock();
        let Some(sheet) = self.terrain.sheet.as_mut() else { return };
        let Some(stroke) = last_hill(sheet).cloned() else { return };
        let Some(by) = rise(&stroke.brush) else { return };
        // What stands on the hill is measured from it as it was, not from the
        // ground without it.
        let was = Stood::on(sheet.ground());
        let begun = sheet.undo(&clock).and_then(|undone| {
            let (drag, change) = Drag::begin(sheet.ground_mut(), stroke).map_err(|e| e.to_string())?;
            Ok((drag, [undone.map(|c| c.blocks).unwrap_or_default(), change.blocks].concat()))
        });
        match begun {
            Ok((drag, blocks)) => {
                self.terrain.gesture = Some(Gesture::Lift { drag, from, by });
                self.terrain.stood = Some(was);
                self.terrain.changed(&blocks);
            }
            Err(why) => self.error(why),
        }
    }

    /// Undo or redo one step of the ground.
    pub(crate) fn terrain_undo_redo(&mut self, undo: bool) {
        if self.terrain.busy() {
            return self.info("the ground is still changing");
        }
        if self.terrain_step_alone(undo) {
            return;
        }
        let clock = self.session.step_clock();
        let step = |sheet: &mut Sheet, undo: bool| if undo { sheet.undo(&clock) } else { sheet.redo(&clock) };
        let Some(sheet) = self.terrain.sheet.as_mut() else { return };
        let undone = halves::last_half(sheet).filter(|_| undo);
        let name = if undo { sheet.undo_name() } else { sheet.redo_name() }.unwrap_or_default().to_owned();
        let edit = match step(sheet, undo) {
            Ok(Some(change)) => {
                self.terrain.changed(&change.blocks);
                change.edit
            }
            Ok(None) => return self.info(if undo { "nothing to undo" } else { "nothing to redo" }),
            Err(why) => return self.error(why),
        };
        let layers = self.terrain.sheet.as_ref().map_or(1, |s| s.ground().paint().materials.len());
        self.terrain.layer = self.terrain.layer.min(layers - 1);
        if let Err(why) = self.terrain_write() {
            // The step goes back to where it was.
            if let Some(Ok(Some(change))) = self.terrain.sheet.as_mut().map(|s| step(s, !undo)) {
                self.terrain.changed(&change.blocks);
            }
            return self.error(why);
        }
        // What went onto the other half goes before the rest goes back with
        // the ground, and comes again after it.
        if let Some(copied) = self.terrain_uncopy(undone) {
            self.terrain.copies.undone.push(copied);
        }
        if edit.moves_ground() {
            self.terrain_moved(&edit.inverse());
        }
        if !undo {
            let again = self.terrain.sheet.as_ref().and_then(halves::last_half);
            self.terrain_recopy(again);
        }
        self.info(format!("{} {name} in the ground", if undo { "undid" } else { "redid" }));
    }
}

#[cfg(feature = "native")]
#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Ground's or Paint's pointer on the sheet, or neither.
    pub(crate) fn terrain_hold(&mut self, holding: Holding) -> Result<(), String> {
        if holding != Holding::Nothing {
            self.blockout_read_gauges();
            // The pane offers to take the floor plate away; a map whose
            // block-out does not read has none to offer.
            let _ = self.terrain_see_plates();
        }
        self.desk_mut().terrain_hold(holding)
    }

    /// Whether Paint lays things from the palettes, not the ground's layers.
    pub fn paints_things(&self) -> bool {
        self.terrain.things.unwrap_or(self.terrain.sheet.is_none() && self.terrain.opening.is_none())
    }

    /// Paint in hand, on things or on the ground's layers: `things` keeps the
    /// choice, `None` leaves it as it was.
    pub(crate) fn paint_hold(&mut self, things: Option<bool>) -> Result<(), String> {
        self.desk_mut().terrain_follow()?;
        self.terrain.things = things.or(self.terrain.things);
        let things = self.paints_things();
        self.terrain_hold(if things { Holding::Nothing } else { Holding::Coat })?;
        let scatter = &mut self.place_tools.scatter;
        if things {
            scatter.kind = AreaKind::Brush;
            self.terrain.picked.stale();
            self.paint_pieces();
        } else if scatter.brushing() {
            self.paint_things_away();
        }
        Ok(())
    }

    /// Ground or Paint put away.
    pub(crate) fn terrain_let_go(&mut self) -> Result<(), String> {
        if self.place_tools.scatter.brushing() {
            self.paint_things_away();
        }
        self.terrain_hold(Holding::Nothing)
    }
}

/// The browser's: Paint has the ground's layers, and the pane says why it
/// has no things (docs/apps/studio-web/viewport-desk.md, "The shell").
#[cfg(not(feature = "native"))]
#[cfg_attr(test, heard_macro::heard)]
impl App {
    pub(crate) fn terrain_hold(&mut self, holding: Holding) -> Result<(), String> {
        if holding != Holding::Nothing {
            // Another level may have another base.
            self.blockout.retry_gauges();
            self.blockout_read_gauges();
            let _ = self.terrain_see_plates();
        }
        self.desk_mut().terrain_hold(holding)
    }

    pub fn paints_things(&self) -> bool {
        self.terrain.things.unwrap_or(false)
    }

    pub(crate) fn paint_hold(&mut self, things: Option<bool>) -> Result<(), String> {
        self.terrain.things = things.or(self.terrain.things);
        self.terrain_hold(if self.paints_things() { Holding::Nothing } else { Holding::Coat })
    }

    pub(crate) fn terrain_let_go(&mut self) -> Result<(), String> {
        self.terrain_hold(Holding::Nothing)
    }
}
