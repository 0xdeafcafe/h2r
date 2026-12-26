//! Making a building (docs/apps/studio/building-tool.md, "Filling"): a plan
//! filled with the style's modules. Doorways and stairs go first, since the
//! rest works round them, then walls, floors and ceilings, the largest
//! pieces first, then whatever stands over a gap that is left. Nothing is
//! ever made to fit: what no module closes is a [`Gap`].
//!
//! A seed decides between pieces that do as well, so the same plan, seed
//! and library give the same building.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::cells::{Block, CELL, Cells};
use crate::check::{DEEP, Limits, STEP};
use crate::crowd::{meet, walls_of};
use crate::fit::{Ask, Grade, Target, fit};
use crate::form::{Flat, Flight, Form, Forms, faces, right, turned, xy};
use crate::geom::{
    EMPTY, QUARTERS, Transform, Vec2, Vec3, add, clipped, grow, length, normalize, sub,
};
use crate::need::{Need, Stood, What, clear_stairs, needs, open_ways};
use crate::pieces::Library;
use crate::plan::{Doorway, Placed, Plan, Stairs, holds};
use crate::profile::Door;
use crate::role::Role;
use crate::walk::{Entry, climbs, cuts, grounds, through};
use crate::{Error, Result};

/// What a piece costs. A run of wall is the cheapest row of pieces, so a
/// large one is worth more than two small ones.
const PIECE: f32 = 0.5;
/// By how well it closes with the last: exact, close, needs trim, and set
/// beside it with nothing in common.
pub(crate) const SEAM: [f32; 4] = [0.0, 0.1, 0.35, 0.8];
/// For each unit left open, and each unit's width a piece is too low by its
/// share of the height, too tall, or open in itself.
const LEFT: f32 = 4.0;
const SHORT: f32 = 0.5;
const TALL: f32 = 0.1;
const HOLES: f32 = 1.0;
/// The same piece twice running.
const AGAIN: f32 = 0.3;
/// A wall with a back closes two rooms.
const BACKED: f32 = -0.3;
/// How much moss and dirt, or a broken edge, count against what was asked.
const WORN: f32 = 0.3;
const BROKEN: f32 = 0.6;
/// Running into what stands out of the next wall. Less than the wall left
/// open would cost, since a person may move it.
const CROWDED: f32 = 3.0;
/// What the seed decides.
const LUCK: f32 = 0.4;

/// Rows of pieces kept while a wall is filled, and ways on from each.
const ROWS: usize = 8;
const WAYS: usize = 10;
/// The most pieces in a row, and the most rounds a sheet is worked over.
const LONGEST: usize = 40;
const ROUNDS: usize = 200;
/// How far a piece may run past where it should end.
pub(crate) const SPARE: f32 = 0.25;
/// A piece with less of its outline closed is not used as a wall.
pub(crate) const FULL: f32 = 0.6;
/// The least a stretch may measure to be worth a piece.
const LEAST: f32 = 0.5;
/// How far a floor may run under a wall.
const UNDER: f32 = 0.5;
/// A stretch that stops this near a corner goes on into it: what closes the
/// rest is the side of a pier on the next wall.
const CORNER: f32 = 1.0;
/// How high a floor's own parts may stand.
const KERB: f32 = 0.6;
/// How far a piece that stands over a gap may stand out.
pub(crate) const PROUD: f32 = 1.5;
/// Fewer cells than this are a seam, not a gap.
pub(crate) const SMALLEST: usize = 2;
/// How many flights may follow each other between two storeys.
const FLIGHTS: usize = 3;
/// How often a building is begun again without a piece that cuts a room up.
const AGAINS: usize = 6;

/// A place nothing closes.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Gap {
    /// What it is part of, as [`Placed::closes`].
    pub closes: String,
    /// Its middle.
    pub at: Vec3,
    /// Across and up, or along x and y.
    pub size: Vec2,
    /// The corners of the rectangle round it, in order.
    pub outline: [Vec3; 4],
    /// In square units.
    pub area: f32,
    pub why: String,
}

/// Two pieces beside each other whose edges do not meet closely.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Seam {
    pub closes: String,
    pub at: Vec3,
    pub height: f32,
    /// Whether trim over it would do.
    pub trim: bool,
}

/// A plan filled.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Building {
    pub placed: Vec<Placed>,
    pub gaps: Vec<Gap>,
    pub seams: Vec<Seam>,
}

/// A number from 0 to 1 that only these decide.
fn roll(words: &[u64]) -> f32 {
    let mixed = words.iter().fold(0x9e37_79b9_7f4a_7c15, |h: u64, w| {
        // SplitMix64's last step.
        let mut x = (h ^ w).wrapping_add(0x9e37_79b9_7f4a_7c15);
        x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        x ^ (x >> 31)
    });
    (mixed >> 40) as f32 / (1u64 << 24) as f32
}

/// A module that closes a join of another, and where.
type Next = (usize, Transform, Grade);

/// A library ready to build with.
struct Kit<'a> {
    library: &'a Library,
    forms: Forms,
    /// By module, its places in `forms.walls` and `forms.doors`.
    walls: BTreeMap<usize, Vec<usize>>,
    doors: BTreeMap<usize, Vec<usize>>,
    /// What closes each module's joins, found when first asked for.
    next: BTreeMap<usize, Vec<Next>>,
}

impl<'a> Kit<'a> {
    fn new(library: &'a Library) -> Kit<'a> {
        let forms = Forms::new(library);
        let by_module = |forms: &[Form]| {
            let mut out: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
            for (i, f) in forms.iter().enumerate() {
                out.entry(f.module).or_default().push(i);
            }
            out
        };
        Kit {
            library,
            walls: by_module(&forms.walls),
            doors: by_module(&forms.doors),
            forms,
            next: BTreeMap::new(),
        }
    }

    /// Finds what closes the joins of `module`, once. A wall goes on
    /// straight, so only square turns are tried.
    fn meet(&mut self, module: usize) {
        if self.next.contains_key(&module) {
            return;
        }
        let library = self.library;
        let m = &library.modules[module];
        let ask = Ask {
            roles: Vec::new(),
            whole: true,
        };
        let square = &library.turns[..library.turns.len().min(1)];
        let mut found: Vec<Next> = Vec::new();
        for join in 0..m.joins.len() {
            let Some(target) = Target::of(m, join, &Transform::default()) else {
                continue;
            };
            for &other in &self.forms.upright {
                let beside = &library.modules[other];
                if let Ok(fits) = fit(&target, beside, &library.style, square, &ask) {
                    found.extend(fits.into_iter().map(|f| (other, f.at, f.grade)));
                }
            }
        }
        self.next.insert(module, found);
    }

    /// The ways a module may be a wall.
    fn forms_of(&self, module: usize) -> impl Iterator<Item = &Form> {
        let of = |by: &BTreeMap<usize, Vec<usize>>| by.get(&module).cloned().unwrap_or_default();
        let walls = of(&self.walls)
            .into_iter()
            .map(move |i| &self.forms.walls[i]);
        let doors = of(&self.doors)
            .into_iter()
            .map(move |i| &self.forms.doors[i]);
        walls.chain(doors)
    }
}

/// A module in a building.
pub(crate) struct Stand {
    pub module: usize,
    pub faces: Vec<Stood>,
    pub bounds: [Vec3; 2],
    pub role: Role,
    pub placed: Placed,
    /// The walls it is part of, by their place in the needs.
    pub on: Vec<usize>,
}

impl Stand {
    pub fn new(library: &Library, module: usize, placed: Placed) -> Stand {
        let m = &library.modules[module];
        let faces = faces(m, &placed.at);
        let mut bounds = EMPTY;
        for &p in faces.iter().flatten() {
            grow(&mut bounds, p);
        }
        Stand {
            module,
            faces,
            bounds,
            role: m.role,
            placed,
            on: Vec::new(),
        }
    }
}

/// What of a need is closed. A flight in front of a wall does not close it:
/// it may stand clear of it.
pub(crate) fn drawn(need: &Need, stands: &[Stand]) -> Cells {
    let mut on = need.sheet();
    let hides = |s: &&Stand| need.what != What::Wall || s.role != Role::Stairs;
    for s in stands.iter().filter(hides) {
        need.draw(&s.faces, &mut on);
    }
    on
}

/// What of a need is still open.
pub(crate) fn still_open(need: &Need, stands: &[Stand]) -> Cells {
    let mut open = need.cells.clone();
    open.take_out(&drawn(need, stands));
    open
}

/// A place on a sheet that nothing closes.
pub(crate) struct Hole {
    pub at: Vec3,
    pub size: Vec2,
    pub outline: [Vec3; 4],
    pub area: f32,
}

/// The holes left in a need, each one that hangs together.
pub(crate) fn holes(need: &Need, stands: &[Stand]) -> Vec<Hole> {
    let parts = still_open(need, stands).parts().into_iter();
    parts
        .filter(|part| part.len() >= SMALLEST)
        .map(|part| {
            let [low, high] = need.units(&around(&part));
            let count = part.len() as f32;
            let sum = part.iter().fold([0.0; 2], |sum: Vec2, &[i, j]| {
                let c = crate::cells::middle(i, j);
                [sum[0] + c[0], sum[1] + c[1]]
            });
            Hole {
                at: need.point([sum[0] / count, sum[1] / count, 0.0]),
                size: [high[0] - low[0], high[1] - low[1]],
                outline: rectangle(need, low, high),
                area: count * CELL * CELL,
            }
        })
        .collect()
}

/// The holes left in all the needs, each with why nothing closes it.
pub(crate) fn gaps_of(
    library: &Library,
    forms: &Forms,
    needs: &[Need],
    stands: &[Stand],
) -> Vec<Gap> {
    let mut out = Vec::new();
    for need in needs {
        out.extend(holes(need, stands).into_iter().map(|hole| Gap {
            closes: need.name.clone(),
            why: why(library, forms, need, hole.size),
            at: hole.at,
            size: hole.size,
            outline: hole.outline,
            area: hole.area,
        }));
    }
    out
}

/// Why nothing closes a place `size` large.
fn why(library: &Library, forms: &Forms, need: &Need, size: Vec2) -> String {
    let style = &library.style.name;
    let [w, h] = size;
    let least = |sizes: &mut dyn Iterator<Item = f32>| sizes.fold(f32::INFINITY, f32::min);
    let (what, narrowest) = match need.what {
        What::Wall => {
            let is_wall = |f: &&Form| library.modules[f.module].role == Role::Wall;
            let walls = forms.walls.iter().filter(is_wall);
            ("wall", least(&mut walls.map(|f| f.width())))
        }
        What::Floor | What::Ceiling => {
            let (name, flats) = if need.what == What::Floor {
                ("floor", &forms.floors)
            } else {
                ("ceiling", &forms.ceilings)
            };
            let side = |f: &Flat| (f.high[0] - f.low[0]).min(f.high[1] - f.low[1]);
            (name, least(&mut flats.iter().map(side)))
        }
    };
    if !narrowest.is_finite() {
        format!("{style} has no {what}.")
    } else if w.min(h) < narrowest {
        format!("This is {w:.1} by {h:.1}, and the narrowest {what} of {style} is {narrowest:.1}.")
    } else {
        format!("No {what} of {style} fits {w:.1} by {h:.1} here.")
    }
}

/// The way through a doorway that already stands at `here`, a sill's middle.
pub(crate) fn way_at(library: &Library, stands: &[Stand], here: Vec3) -> Option<(Vec3, Door)> {
    stands.iter().find_map(|s| {
        let way = library.modules[s.module].door?;
        let at = s.placed.at.point(way.sill);
        (length(sub(at, here)) <= 1.0).then_some((at, way.size))
    })
}

/// Refuses a plan that cannot be built, or not from these modules.
pub(crate) fn agree(plan: &Plan, library: &Library) -> Result<()> {
    plan.check()?;
    if library.style.key != plan.style {
        return Err(Error::Plan(format!(
            "The plan is for {}, and these pieces are {}.",
            plan.style, library.style.key
        )));
    }
    Ok(())
}

/// One more piece of a row.
#[derive(Clone, Debug)]
struct Step {
    module: usize,
    at: Transform,
    /// Where it starts and ends along the wall.
    from: f32,
    to: f32,
    height: f32,
    /// How it closes with the last; the first of a row may have none.
    seam: Option<Meet>,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Meet {
    Joined(Grade),
    Beside,
}

impl Meet {
    fn cost(self) -> f32 {
        match self {
            Meet::Joined(Grade::Exact) => SEAM[0],
            Meet::Joined(Grade::Close) => SEAM[1],
            Meet::Joined(Grade::NeedsTrim) => SEAM[2],
            Meet::Beside => SEAM[3],
        }
    }
}

/// A row of pieces so far.
#[derive(Clone, Debug)]
struct Row {
    steps: Vec<Step>,
    at: f32,
    last: Option<(usize, Transform)>,
    cost: f32,
}

/// The stretch of a wall a row is to fill.
#[derive(Copy, Clone, Debug)]
struct Stretch {
    from: f32,
    to: f32,
    base: f32,
    high: f32,
    /// The tallest piece that may stand there.
    tallest: f32,
}

struct Maker<'k, 'l> {
    kit: &'k mut Kit<'l>,
    plan: &'k Plan,
    seed: u64,
    needs: Vec<Need>,
    stands: Vec<Stand>,
    gaps: Vec<Gap>,
    seams: Vec<Seam>,
    /// The ways into the rooms.
    entries: Vec<Entry>,
    barred: &'k [Barred],
}

/// A kind of module that may not stand in a place, since it cut a room up
/// there.
#[derive(Clone, Debug, PartialEq)]
struct Barred {
    closes: String,
    kind: usize,
}

/// `plan` filled with the modules of `library`. Its locked pieces stay, the
/// others are chosen again.
pub fn generate(plan: &Plan, library: &Library) -> Result<Building> {
    make(plan, &mut Kit::new(library), plan.seed)
}

/// Up to `count` other buildings for the same plan, no two alike and none
/// the plan's own, each with the seed that gives it.
pub fn vary(plan: &Plan, library: &Library, count: usize) -> Result<Vec<(u64, Building)>> {
    let mut kit = Kit::new(library);
    let mut out: Vec<(u64, Building)> = Vec::new();
    let own = make(plan, &mut kit, plan.seed)?;
    for i in 1..=(3 * count) as u64 {
        if out.len() == count {
            break;
        }
        // Short enough to read out.
        let seed = (roll(&[plan.seed, i]) * 1_000_000.0) as u64;
        let made = make(plan, &mut kit, seed)?;
        let is_new = |b: &Building| b.placed != made.placed;
        if is_new(&own) && out.iter().all(|(_, b)| is_new(b)) {
            out.push((seed, made));
        }
    }
    Ok(out)
}

/// Fills the plan, and again without the piece that keeps a person from part
/// of a room for as long as there is one.
fn make(plan: &Plan, kit: &mut Kit, seed: u64) -> Result<Building> {
    let mut barred: Vec<Barred> = Vec::new();
    loop {
        let maker = fill(plan, kit, seed, &barred)?;
        match maker.in_the_way() {
            Some(next) if barred.len() < AGAINS => barred.push(next),
            _ => return Ok(maker.done()),
        }
    }
}

fn fill<'k, 'l>(
    plan: &'k Plan,
    kit: &'k mut Kit<'l>,
    seed: u64,
    barred: &'k [Barred],
) -> Result<Maker<'k, 'l>> {
    let library = kit.library;
    agree(plan, library)?;
    let mut maker = Maker {
        kit,
        plan,
        seed,
        needs: needs(plan),
        stands: Vec::new(),
        gaps: Vec::new(),
        seams: Vec::new(),
        entries: Vec::new(),
        barred,
    };
    for p in plan.pieces.iter().filter(|p| p.locked) {
        let index = library.modules.iter().position(|m| m.id == p.module);
        let Some(index) = index else {
            return Err(Error::Plan(format!(
                "A locked piece, {}, is not in {}.",
                p.module, library.style.name
            )));
        };
        maker.stand(index, p.clone());
    }
    for d in &plan.doorways {
        maker.doorway(d);
    }
    for s in &plan.stairs {
        maker.stairs(s);
    }
    for what in [What::Wall, What::Floor, What::Ceiling] {
        for need in maker.order(what) {
            if what == What::Wall {
                maker.fill_wall(need);
            } else {
                maker.fill_level(need);
            }
        }
    }
    for need in maker.order(What::Wall) {
        maker.cover_gaps(need);
    }
    Ok(maker)
}

impl<'l> Maker<'_, 'l> {
    fn library(&self) -> &'l Library {
        self.kit.library
    }

    /// The needs of one kind: inside before outside, the largest first.
    fn order(&self, what: What) -> Vec<usize> {
        let mut out: Vec<usize> = (0..self.needs.len())
            .filter(|&n| self.needs[n].what == what)
            .collect();
        let size = |n: usize| self.needs[n].cells.count();
        out.sort_by_key(|&n| (self.needs[n].outside, std::cmp::Reverse(size(n)), n));
        out
    }

    /// Stands a module in the building.
    fn stand(&mut self, module: usize, placed: Placed) {
        let mut stand = Stand::new(self.library(), module, placed);
        stand.on = walls_of(&self.needs, &stand);
        self.stands.push(stand);
    }

    fn is_barred(&self, closes: &str, module: usize) -> bool {
        let kind = self.library().modules[module].kind;
        self.barred
            .iter()
            .any(|b| b.kind == kind && b.closes == closes)
    }

    /// A module as it would stand on wall `n`.
    fn tried(&self, n: usize, module: usize, at: &Transform) -> Stand {
        let placed = Placed {
            module: self.library().modules[module].id.clone(),
            at: *at,
            closes: String::new(),
            locked: false,
            lit: false,
        };
        let mut stand = Stand::new(self.library(), module, placed);
        stand.on = vec![n];
        stand
    }

    /// Whether a piece runs into what stands out of another wall.
    fn runs_into(&self, stand: &Stand) -> bool {
        self.stands
            .iter()
            .any(|s| meet(&self.needs, stand, s).is_some())
    }

    /// Whether a piece on wall `n` stands in front of a doorway in another.
    /// A piece may touch a doorway's sides.
    fn blocks_way(&self, n: usize, stand: &Stand) -> bool {
        self.needs.iter().enumerate().any(|(m, need)| {
            m != n
                && need.ways.iter().any(|[low, high]| {
                    let front = [
                        [low[0] + 0.06, low[1] + STEP, 0.02],
                        [high[0] - 0.06, high[1] - 0.06, DEEP],
                    ];
                    stand
                        .faces
                        .iter()
                        .any(|f| !clipped(&f.map(|p| need.place(p)), &front, 0..3).is_empty())
                })
        })
    }

    /// The piece to do without, when one keeps a person from part of a room.
    /// A locked piece and stairs stay.
    fn in_the_way(&self) -> Option<Barred> {
        let limits = Limits::default();
        let grounds = grounds(self.plan, &self.needs, &self.stands, &self.entries, &limits);
        let by = cuts(&grounds, &self.entries)
            .into_iter()
            .filter_map(|c| c.by);
        by.map(|k| &self.stands[k])
            .find(|s| !s.placed.locked && s.role != Role::Stairs)
            .map(|s| Barred {
                closes: s.placed.closes.clone(),
                kind: self.library().modules[s.module].kind,
            })
    }

    fn put(&mut self, module: usize, at: Transform, closes: String) {
        let placed = Placed {
            module: self.library().modules[module].id.clone(),
            at,
            closes,
            locked: false,
            lit: false,
        };
        self.stand(module, placed);
    }

    fn luck(&self, words: &[usize]) -> f32 {
        let mut all = vec![self.seed];
        all.extend(words.iter().map(|&w| w as u64));
        roll(&all)
    }

    /// How a module's moss, dirt and broken edges suit the plan.
    fn suits(&self, module: usize) -> f32 {
        let (w, forms) = (&self.plan.weathering, &self.kit.forms);
        let worn = (w.weathered - forms.worn[module]).abs();
        // With nothing collapsed a broken piece is the last choice.
        WORN * worn + BROKEN * forms.broken[module].min(1.0) * (1.0 - 2.0 * w.collapsed)
    }

    /// A gap as large as its outline.
    fn gap(&mut self, closes: String, outline: [Vec3; 4], why: String) {
        let [a, b, c, d] = outline;
        let size = [length(sub(b, a)), length(sub(d, a))];
        self.gaps.push(Gap {
            closes,
            at: [0, 1, 2].map(|k| 0.5 * (a[k] + c[k])),
            size,
            outline,
            area: size[0] * size[1],
            why,
        });
    }

    // Doorways.

    fn doorway(&mut self, d: &Doorway) {
        let closes = format!("Doorway between {} and {}", d.between[0], d.between[1]);
        let Some((room, side)) = self.plan.wall_of(d) else {
            return;
        };
        let wall = Some([d.floor, room, side]);
        let Some(n) = self.needs.iter().position(|n| n.wall == wall) else {
            return;
        };
        let need = &self.needs[n];
        let sill = need.place([d.at[0], d.at[1], need.origin[2]])[0];
        let here = need.point([sill, 0.0, 0.0]);
        let library = self.library();
        // A locked doorway is the doorway.
        if let Some((at, size)) = way_at(library, &self.stands, here) {
            open_ways(&mut self.needs, here, at, size);
            self.enter(through(self.plan, d, at));
            return;
        }

        let mut best: Option<(f32, usize, Transform)> = None;
        let mut widest: Vec2 = [0.0; 2];
        for (i, form) in self.kit.forms.doors.iter().enumerate() {
            let m = &library.modules[form.module];
            let Some(way) = m.door else { continue };
            let [wide, high] = [way.size.width, way.size.height];
            if wide * high > widest[0] * widest[1] {
                widest = [wide, high];
            }
            if self.is_barred(&closes, form.module) {
                continue;
            }
            if wide < d.width - 0.05 || high < d.height - 0.05 || way.sill[2].abs() > 0.3 {
                continue;
            }
            for mirror in [false, true] {
                let start = sill - form.along(mirror, way.sill);
                let base = -way.sill[2];
                let past = start < -SPARE || start + form.width() > need.size[0] + SPARE;
                let top = base + form.height > need.size[1] + need.over.max(SPARE);
                if past || top || (mirror && !m.mirrors) {
                    continue;
                }
                let taken = need.is_in_way([start, 0.1], [start + form.width(), 0.2]);
                if taken {
                    continue;
                }
                let cost = 0.5 * (wide - d.width).max(0.0)
                    + 0.3 * (high - d.height).max(0.0)
                    + if form.both { BACKED } else { 0.0 }
                    + self.suits(form.module)
                    + LUCK * self.luck(&[n, form.module, usize::from(mirror)]);
                if best.is_none_or(|b| cost < b.0) {
                    best = Some((cost, i, form.lay(need, mirror, start, base, 0.0)));
                }
            }
        }
        let Some((_, i, at)) = best else {
            let why = format!(
                "No doorway of {} is {:.1} wide and {:.1} high and fits this wall. The largest is {:.1} by {:.1}.",
                library.style.name, d.width, d.height, widest[0], widest[1]
            );
            let half = 0.5 * d.width;
            let outline = rectangle(need, [sill - half, 0.0], [sill + half, d.height]);
            let size = Door {
                width: d.width,
                height: d.height,
            };
            open_ways(&mut self.needs, here, here, size);
            self.enter(through(self.plan, d, here));
            self.gap(closes, outline, why);
            return;
        };
        let module = self.kit.forms.doors[i].module;
        self.put(module, at, closes);
        if let Some(way) = library.modules[module].door {
            let at = at.point(way.sill);
            open_ways(&mut self.needs, here, at, way.size);
            self.enter(through(self.plan, d, at));
        }
    }

    fn enter(&mut self, ends: [Option<Entry>; 2]) {
        self.entries.extend(ends.into_iter().flatten());
    }

    // Stairs.

    fn stairs(&mut self, s: &Stairs) {
        let closes = format!("Stairs from {} to {}", s.from, s.to);
        let foot = self.plan.level(s.floor);
        let rise = self.plan.level(s.floor + 1) - foot;
        let toward = normalize([s.toward[0], s.toward[1], 0.0]);
        let toward = [toward[0], toward[1]];
        let ring = self.plan.room(s.floor + 1, &s.to).map(|r| r.ring());
        let ring = ring.unwrap_or_default();
        let lands = |run: f32| {
            let past = run + 0.25;
            holds(
                &ring,
                [s.at[0] + toward[0] * past, s.at[1] + toward[1] * past],
            )
        };

        let flights = &self.kit.forms.flights;
        let mut best: Option<(f32, Vec<usize>)> = None;
        // The nearest any row comes to the storey's height.
        let mut nearest = f32::INFINITY;
        let mut rows: Vec<Vec<usize>> = vec![Vec::new()];
        for _ in 0..FLIGHTS {
            let mut longer: Vec<Vec<usize>> = Vec::new();
            for row in &rows {
                for (i, f) in flights.iter().enumerate() {
                    let sum = |of: fn(&Flight) -> f32| {
                        row.iter().map(|&k| of(&flights[k])).sum::<f32>() + of(f)
                    };
                    let (up, run) = (sum(|f| f.rise), sum(|f| f.run));
                    if (up - rise).abs() < (nearest - rise).abs() {
                        nearest = up;
                    }
                    let mut row = row.clone();
                    row.push(i);
                    if (up - rise).abs() <= SPARE && lands(run) {
                        let kinds: usize = row.iter().sum();
                        let cost = PIECE * row.len() as f32
                            + (up - rise).abs()
                            + row
                                .iter()
                                .map(|&k| self.suits(flights[k].module))
                                .sum::<f32>()
                            + LUCK * self.luck(&[row.len(), kinds, i]);
                        if best.as_ref().is_none_or(|b| cost < b.0) {
                            best = Some((cost, row));
                        }
                    } else if up < rise - SPARE {
                        longer.push(row);
                    }
                }
            }
            if best.is_some() {
                break;
            }
            // The highest so far, so a library of low steps stays quick.
            let high = |row: &Vec<usize>| -> f32 { row.iter().map(|&k| flights[k].rise).sum() };
            longer.sort_by(|a, b| high(b).total_cmp(&high(a)).then_with(|| a.cmp(b)));
            longer.truncate(200);
            rows = longer;
        }
        let Some((_, row)) = best else {
            let style = &self.library().style.name;
            let why = if nearest.is_finite() && (nearest - rise).abs() <= SPARE {
                format!(
                    "The stairs of {style} that climb {rise:.1} units end outside {}.",
                    s.to
                )
            } else if nearest.is_finite() {
                format!(
                    "No stairs of {style} climb {rise:.1} units. The nearest climb {nearest:.1}."
                )
            } else {
                format!("{style} has no stairs.")
            };
            let side = right(toward).map(|x| 0.5 * x);
            let corner = |by: f32, up: f32| {
                let [x, y] = [0, 1].map(|k| s.at[k] + by * side[k]);
                [x, y, foot + up]
            };
            let outline = [
                corner(-1.0, 0.0),
                corner(1.0, 0.0),
                corner(1.0, rise),
                corner(-1.0, rise),
            ];
            self.gap(closes, outline, why);
            return;
        };

        let mut start = [s.at[0], s.at[1], foot];
        let mut treads: Vec<Stood> = Vec::new();
        for i in row {
            let f = self.kit.forms.flights[i].clone();
            let mut at = Transform {
                mirror: false,
                turn: turned(f.toward, toward),
                offset: [0.0; 3],
            };
            at.offset = sub(start, at.vector([f.foot[0], f.foot[1], 0.0]));
            self.put(f.module, at, closes.clone());
            if let Some(stand) = self.stands.last() {
                treads.extend(crate::form::treads(&stand.faces));
            }
            start = add(start, [toward[0] * f.run, toward[1] * f.run, f.rise]);
        }
        clear_stairs(&mut self.needs, &treads, [foot, rise], self.plan.slab);
        self.enter(climbs(self.plan, s, [s.at[0], s.at[1], foot], start));
    }

    // Walls.

    fn fill_wall(&mut self, n: usize) {
        let need = self.needs[n].clone();
        let mut tried = need.sheet();
        for _ in 0..ROUNDS {
            let mut open = still_open(&need, &self.stands);
            let before = open.count();
            open.take_out(&tried);
            let Some(block) = open.largest() else { break };
            let row = self.row(n, &need, &block);
            let first = self.stands.len();
            let seams = self.seams.len();
            for step in &row {
                if let Some(seam) = step.seam {
                    self.seam(&need, step, seam);
                }
                self.put(step.module, step.at, need.name.clone());
            }
            if row.is_empty() || still_open(&need, &self.stands).count() >= before {
                self.stands.truncate(first);
                self.seams.truncate(seams);
                skip(&mut tried, &block);
            }
        }
    }

    fn seam(&mut self, need: &Need, step: &Step, seam: Meet) {
        let trim = match seam {
            Meet::Joined(Grade::Exact | Grade::Close) => return,
            Meet::Joined(Grade::NeedsTrim) => true,
            Meet::Beside => false,
        };
        let base = need.place(step.at.offset)[1];
        self.seams.push(Seam {
            closes: need.name.clone(),
            at: need.point([step.from, base + 0.5 * step.height, 0.0]),
            height: step.height,
            trim,
        });
    }

    /// The stretch of a wall a block stands for, its ends moved to the
    /// pieces beside it, and the piece it starts at.
    fn stretch(&self, need: &Need, block: &Block) -> (Stretch, Option<(usize, Transform)>) {
        let [low, high] = need.units(block);
        let far = need.size[0];
        let mut s = Stretch {
            from: if low[0] <= CORNER { 0.0 } else { low[0] },
            to: if high[0] >= far - CORNER {
                far
            } else {
                high[0]
            },
            base: low[1],
            high: high[1] - low[1],
            tallest: 0.0,
        };
        let mut last = None;
        for stand in &self.stands {
            for form in self.kit.forms_of(stand.module) {
                let Some([a, b, base, off]) = form.on(need, &stand.placed.at) else {
                    continue;
                };
                let top = base + form.height;
                if off.abs() > 0.3 {
                    continue;
                }
                if base < high[1] - 0.1 && top > low[1] + 0.1 {
                    if (b - low[0]).abs() <= CELL {
                        s.from = b;
                        last = Some((stand.module, stand.placed.at));
                    }
                    if (a - high[0]).abs() <= CELL {
                        s.to = a;
                    }
                }
                if a < high[0] - 0.1 && b > low[0] + 0.1 && (top - low[1]).abs() <= CELL {
                    s.base = top;
                }
            }
        }
        s.high = high[1] - s.base;
        let to_the_top = high[1] >= need.size[1] - 1e-3;
        s.tallest = s.high
            + if to_the_top {
                need.over.max(0.05)
            } else {
                0.05
            };
        (s, last)
    }

    /// The cheapest row of pieces for a block of wall.
    fn row(&mut self, n: usize, need: &Need, block: &Block) -> Vec<Step> {
        let (stretch, last) = self.stretch(need, block);
        if stretch.to - stretch.from < LEAST || stretch.high < LEAST {
            return Vec::new();
        }
        let mut rows = vec![Row {
            steps: Vec::new(),
            at: stretch.from,
            last,
            cost: 0.0,
        }];
        let mut best: Option<Row> = None;
        let left = |row: &Row| (stretch.to - row.at).max(0.0);
        for _ in 0..LONGEST {
            let mut longer: Vec<Row> = Vec::new();
            for row in &rows {
                if let Some((module, _)) = row.last {
                    self.kit.meet(module);
                }
                for (cost, step) in self.ways_on(n, need, &stretch, row) {
                    let mut next = row.clone();
                    next.at = step.to;
                    next.last = Some((step.module, step.at));
                    next.cost += cost;
                    next.steps.push(step);
                    longer.push(next);
                }
            }
            for row in &longer {
                let whole = |r: &Row| r.cost + LEFT * left(r);
                if best.as_ref().is_none_or(|b| whole(row) < whole(b)) {
                    best = Some(row.clone());
                }
            }
            // What is left will cost at least a large piece's share.
            let hope = |r: &Row| r.cost + PIECE * left(r);
            longer.sort_by(|a, b| hope(a).total_cmp(&hope(b)));
            longer.truncate(ROWS);
            longer.retain(|r| left(r) > SPARE);
            if longer.is_empty() {
                break;
            }
            rows = longer;
        }
        best.map(|r| r.steps).unwrap_or_default()
    }

    /// The best pieces to go on with, and what each costs.
    fn ways_on(&self, n: usize, need: &Need, s: &Stretch, row: &Row) -> Vec<(f32, Step)> {
        let library = self.library();
        let mut out: Vec<(f32, Step)> = Vec::new();
        let mut add = |form: &Form, at: Transform, from: f32, seam: Option<Meet>| {
            let (wide, to) = (form.width(), from + form.width());
            let suits = to <= s.to + SPARE
                && to > row.at + SPARE
                && form.height >= LEAST
                && form.height <= s.tallest
                && form.fill >= FULL
                && !self.is_barred(&need.name, form.module);
            if !suits || need.is_in_way([from, s.base], [to, s.base + form.height]) {
                return;
            }
            let again = row.last.is_some_and(|(last, _)| {
                library.modules[last].kind == library.modules[form.module].kind
            });
            let place = [
                n,
                form.module,
                usize::from(at.mirror),
                (4.0 * row.at) as usize,
            ];
            let cost = PIECE
                + seam.map_or(0.0, Meet::cost)
                + SHORT * wide * (1.0 - form.height / s.high).max(0.0)
                + TALL * wide * (form.height - s.high).max(0.0)
                + HOLES * wide * (1.0 - form.fill)
                + if again { AGAIN } else { 0.0 }
                + if form.both { BACKED } else { 0.0 }
                + self.suits(form.module)
                + LUCK * self.luck(&place);
            let step = Step {
                module: form.module,
                at,
                from,
                to,
                height: form.height,
                seam,
            };
            out.push((cost, step));
        };

        // What closes with the last one's own end.
        if let Some((last, at)) = row.last {
            for (other, inner, grade) in self.kit.next.get(&last).into_iter().flatten() {
                let at = at.of(inner);
                if at.mirror && !library.modules[*other].mirrors {
                    continue;
                }
                for form in self.kit.forms_of(*other) {
                    let Some([from, _, base, off]) = form.on(need, &at) else {
                        continue;
                    };
                    let here = (from - row.at).abs() <= SPARE
                        && (base - s.base).abs() <= 0.1
                        && off.abs() <= 0.1;
                    if here {
                        add(form, at, from, Some(Meet::Joined(*grade)));
                    }
                }
            }
        }
        // And what only stands beside it. A pier does not stand in for a
        // stretch of wall.
        let seam = row.last.map(|_| Meet::Beside);
        let is_wall = |f: &&Form| library.modules[f.module].role == Role::Wall;
        for form in self.kit.forms.walls.iter().filter(is_wall) {
            for mirror in [false, true] {
                if mirror && !library.modules[form.module].mirrors {
                    continue;
                }
                let at = form.lay(need, mirror, row.at, s.base, 0.0);
                add(form, at, row.at, seam);
            }
        }
        let worth = |(cost, step): &(f32, Step)| cost - PIECE * (step.to - row.at);
        let best_first = |a: &(f32, Step), b: &(f32, Step)| {
            worth(a)
                .total_cmp(&worth(b))
                .then(a.1.module.cmp(&b.1.module))
                .then(a.1.at.mirror.cmp(&b.1.at.mirror))
        };
        out.sort_by(best_first);
        // Only the best are held against what stands, which takes a while.
        let mut kept: Vec<(f32, Step)> = Vec::new();
        for (cost, step) in out {
            if kept.len() == 3 * WAYS {
                break;
            }
            let stand = self.tried(n, step.module, &step.at);
            if self.blocks_way(n, &stand) {
                continue;
            }
            let crowded = if self.runs_into(&stand) { CROWDED } else { 0.0 };
            kept.push((cost + crowded, step));
        }
        kept.sort_by(best_first);
        kept.truncate(WAYS);
        kept
    }

    /// Stands a pier or a buttress over what is still open. A stretch of
    /// wall would show its open ends.
    fn cover_gaps(&mut self, n: usize) {
        let need = self.needs[n].clone();
        for part in still_open(&need, &self.stands).parts() {
            if part.len() < SMALLEST {
                continue;
            }
            let [low, high] = need.units(&around(&part));
            let mut found: Vec<(f32, usize, Transform)> = Vec::new();
            for (i, form) in self.kit.forms.walls.iter().enumerate() {
                let out = form.front - form.rear;
                let wide = form.width();
                let covers = wide >= high[0] - low[0] && wide <= high[0] - low[0] + 3.0;
                let pier = self.library().modules[form.module].role == Role::Buttress;
                if !pier || !covers || !(0.05..=PROUD).contains(&out) || form.fill < FULL {
                    continue;
                }
                // From the floor when it reaches, else from the gap's own
                // foot.
                let base = if form.height >= high[1] - SPARE {
                    0.0
                } else {
                    low[1]
                };
                let top = base + form.height;
                let start = (0.5 * (low[0] + high[0] - wide))
                    .max(-SPARE)
                    .min(need.size[0] + SPARE - wide);
                if top < high[1] - SPARE
                    || top > need.size[1] + need.over
                    || need.is_in_way([start, base], [start + wide, top])
                {
                    continue;
                }
                let cost = wide
                    + 0.2 * form.height
                    + self.suits(form.module)
                    + LUCK * self.luck(&[n, form.module, part[0][0], part[0][1]]);
                found.push((cost, i, form.lay(&need, false, start, base, out)));
            }
            found.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            for (_, i, at) in found.into_iter().take(WAYS) {
                let module = self.kit.forms.walls[i].module;
                let stand = self.tried(n, module, &at);
                let bad = self.is_barred(&need.name, module)
                    || self.blocks_way(n, &stand)
                    || self.runs_into(&stand);
                if bad {
                    continue;
                }
                self.put(module, at, need.name.clone());
                let open = still_open(&need, &self.stands);
                let still = part.iter().filter(|[i, j]| open.get(*i, *j)).count();
                if 10 * still <= part.len() {
                    break;
                }
                self.stands.pop();
            }
        }
    }

    // Floors and ceilings.

    fn fill_level(&mut self, n: usize) {
        let need = self.needs[n].clone();
        let mut tried = need.sheet();
        for round in 0..ROUNDS {
            let mut open = still_open(&need, &self.stands);
            open.take_out(&tried);
            let Some(block) = open.largest() else { break };
            match self.slab(n, &need, &block, round) {
                Some((module, at)) => self.put(module, at, need.name.clone()),
                None => skip(&mut tried, &block),
            }
        }
    }

    /// A block's corners, moved to the pieces beside it.
    fn corners(&self, need: &Need, block: &Block) -> [Vec2; 2] {
        let [mut low, mut high] = need.units(block);
        let (was_low, was_high) = (low, high);
        let is_level = |s: &&Stand| matches!(s.role, Role::Floor | Role::Roof | Role::Bridge);
        for s in self.stands.iter().filter(is_level) {
            let far = (need.origin[2] - s.bounds[0][2])
                .abs()
                .min((need.origin[2] - s.bounds[1][2]).abs());
            if far > KERB {
                continue;
            }
            let [a, b] = s.bounds.map(|p| {
                let [u, v, _] = need.place(p);
                [u, v]
            });
            for k in 0..2 {
                let other = 1 - k;
                if a[other] > was_high[other] - 0.1 || b[other] < was_low[other] + 0.1 {
                    continue;
                }
                if (b[k] - was_low[k]).abs() <= CELL {
                    low[k] = b[k];
                }
                if (a[k] - was_high[k]).abs() <= CELL {
                    high[k] = a[k];
                }
            }
        }
        [low, high]
    }

    /// The piece that closes the most of a block of floor or ceiling, with
    /// one of its corners in one of the block's.
    fn slab(
        &self,
        n: usize,
        need: &Need,
        block: &Block,
        round: usize,
    ) -> Option<(usize, Transform)> {
        let library = self.library();
        let ceiling = need.what == What::Ceiling;
        let flats: &[Flat] = if ceiling {
            &self.kit.forms.ceilings
        } else {
            &self.kit.forms.floors
        };
        let [low, high] = self.corners(need, block);
        if (0..2).any(|k| high[k] - low[k] < LEAST) {
            return None;
        }
        // Under a wall it does not show.
        let spare = |free: bool| if free { UNDER } else { 0.05 };
        let before: [f32; 2] = std::array::from_fn(|k| spare(block.low[k] == 0));
        let after: [f32; 2] = std::array::from_fn(|k| spare(block.high[k] == need.cells.size[k]));

        let mut found: Vec<(f32, usize, Transform)> = Vec::new();
        for flat in flats {
            let m = &library.modules[flat.module];
            let (below, above) = (flat.level - m.bounds[0][2], m.bounds[1][2] - flat.level);
            let (shows, hides) = if ceiling {
                (below, above)
            } else {
                (above, below)
            };
            let is_barred = self.is_barred(&need.name, flat.module);
            if is_barred || shows > KERB || hides > need.over {
                continue;
            }
            for (q, turn) in QUARTERS.into_iter().enumerate() {
                let mut at = Transform {
                    mirror: false,
                    turn,
                    offset: [0.0; 3],
                };
                let ends = [flat.low, flat.high].map(|p| xy(at.vector([p[0], p[1], 0.0])));
                let least: Vec2 = std::array::from_fn(|k| ends[0][k].min(ends[1][k]));
                let size: Vec2 = std::array::from_fn(|k| (ends[1][k] - ends[0][k]).abs());
                let room = |k: usize| high[k] - low[k];
                let worth = flat.fill
                    * size[0].min(room(0))
                    * size[1].min(room(1))
                    * (1.0 - LUCK * self.luck(&[n, flat.module, q, round]))
                    * (1.0 - 0.5 * self.suits(flat.module).clamp(0.0, 1.0));
                for corner in 0..4 {
                    let from: Option<Vec<f32>> = (0..2)
                        .map(|k| {
                            let at_end = (corner >> k) & 1 == 1;
                            let past = size[k] - room(k);
                            let fits = past <= 1e-3 + if at_end { before[k] } else { after[k] };
                            let from = if at_end { high[k] - size[k] } else { low[k] };
                            fits.then_some(from)
                        })
                        .collect();
                    let Some(from) = from else { continue };
                    let to = need.point([from[0], from[1], 0.0]);
                    at.offset = [
                        to[0] - least[0],
                        to[1] - least[1],
                        need.origin[2] - flat.level,
                    ];
                    found.push((worth, flat.module, at));
                }
            }
        }
        found.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        found.truncate(4 * WAYS);

        let closed = drawn(need, &self.stands);
        let mut open = need.cells.clone();
        open.take_out(&closed);
        let mut best: Option<(f32, usize, Transform)> = None;
        for (worth, module, at) in found {
            let mut on = need.sheet();
            need.draw(&faces(&library.modules[module], &at), &mut on);
            if on.common(&need.keep) > 0 {
                continue;
            }
            let (gain, twice) = (on.common(&open), on.common(&closed));
            // Two faces in one place flicker.
            if gain < 4 || 10 * twice > gain {
                continue;
            }
            let share = gain as f32 / on.count().max(1) as f32;
            let worth = worth * share;
            if best.is_none_or(|b| worth > b.0) {
                best = Some((worth, module, at));
            }
        }
        best.map(|(_, module, at)| (module, at))
    }

    // The end.

    fn done(mut self) -> Building {
        let left = gaps_of(self.library(), &self.kit.forms, &self.needs, &self.stands);
        self.gaps.extend(left);
        let mut placed: Vec<Placed> = self.stands.into_iter().map(|s| s.placed).collect();
        // A strip a person turned on stays on when its piece comes back.
        for was in self.plan.pieces.iter().filter(|p| p.lit) {
            let same = |p: &&mut Placed| p.module == was.module && p.at.is_near(&was.at, 0.05);
            if let Some(p) = placed.iter_mut().find(same) {
                p.lit = true;
            }
        }
        Building {
            placed,
            gaps: self.gaps,
            seams: self.seams,
        }
    }
}

/// A rectangle on a sheet, by two corners in units along and up.
fn rectangle(need: &Need, low: Vec2, high: Vec2) -> [Vec3; 4] {
    [low, [high[0], low[1]], high, [low[0], high[1]]].map(|[u, v]| need.point([u, v, 0.0]))
}

/// The block round some cells.
pub(crate) fn around(part: &[[usize; 2]]) -> Block {
    let pick = |k: usize| part.iter().map(move |c| c[k]);
    Block {
        low: [0, 1].map(|k| pick(k).min().unwrap_or(0)),
        high: [0, 1].map(|k| pick(k).max().map_or(0, |x| x + 1)),
    }
}

/// Turns a block's cells on.
fn skip(tried: &mut Cells, block: &Block) {
    for j in block.low[1]..block.high[1] {
        for i in block.low[0]..block.high[0] {
            tried.set(i, j, true);
        }
    }
}

#[cfg(test)]
#[path = "make_tests.rs"]
mod tests;
