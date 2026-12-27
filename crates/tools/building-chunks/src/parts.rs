//! What of a building a person changes besides its length: how high a storey
//! is, its openings, its stairs and its roof.
//!
//! A storey is stretched where nothing changes on the way up. A roof is
//! another structure's, joined on where both are cut the same. An opening or
//! a flight comes with the wall round it, as a [`Block`] of the structure
//! that has it, and goes in only where that wall and this one meet all the
//! way round. Taking one away puts wall of the building's own there. So
//! nothing is ever made up, and what does not fit is not offered.

use building_kit::Material;
use building_kit::geom::{Transform, Vec2, Vec3, dot, length, normalize, sub};
use serde::Serialize;

use crate::grow::{CHANGES, End, FOREIGN, Styled, Way, ends, turns};
use crate::hold::{Fit, Held};
use crate::judge::{APART, Door, doors};
use crate::luck::Luck;
use crate::mass::{Axis, Mass, Side};
use crate::patch::{Block, rim};
use crate::section::{CLOSED, Section};
use crate::source::Source;
use crate::stairs::{Flight, flights};
use crate::step::{Puts, Step};
use crate::wing::Place;
use crate::{Error, Result};

/// The least a storey is high, and what stands over the last floor when it
/// is more than a parapet.
const LEAST: f32 = 1.0;
const PARAPET: f32 = 1.5;
/// The share of the box round a building that a floor of it covers.
const COVERS: f32 = 0.15;
/// Level faces this near in height are one floor.
const SAME: f32 = 0.1;
/// The shortest stretch a storey is pulled by, and how many times over.
const STRETCH: f32 = 0.2;
const TIMES: f32 = 4.0;
/// A roof may be this much higher or lower than the one it is for.
const LEVEL: f32 = 0.5;
/// The part of a wall that goes in with an opening: this far beyond it on
/// each side, this far before the wall and as far behind it.
const MARGINS: [f32; 3] = [0.25, 0.5, 0.9];
const PROUD: f32 = 0.6;
const DEEP: [f32; 3] = [0.4, 1.0, 2.0];
/// The deepest niche that goes in whole.
const NICHE: f32 = 4.0;
/// Over the head of a flight, and behind the wall it leans on.
const OVER: [f32; 2] = [0.3, 1.0];
const BEHIND: [f32; 2] = [0.15, 0.6];
/// A flight that climbs less is a doorstep.
const CLIMBS: f32 = 0.6;
/// A block that begins this low begins at the ground, just under it.
const LOW: f32 = 0.1;
const GROUND: f32 = -0.02;
/// How far along the wall from where it is asked for one may go in.
const SLIDES: [f32; 5] = [0.0, 0.25, -0.25, 0.5, -0.5];
/// Wall for an opening is looked for this far to each side, in quarters.
const SHIFTS: usize = 48;
const QUARTER: f32 = 0.25;
/// How many of the walls that meet are tried in its place.
const CLOSINGS: usize = 8;
/// A place this far from every wall is on none.
const REACH: f32 = 1.0;
/// Faces this far from the place are looked at.
const ROUND: f32 = 12.0;
/// A join as good as this is not looked further for.
const GOOD: f32 = 0.05;
/// Two openings this near in width and height look the same.
const ALIKE: f32 = 0.15;

/// From one floor to the next, or to the roof.
#[derive(Copy, Clone, Debug, PartialEq, Serialize)]
pub struct Storey {
    pub floor: f32,
    pub top: f32,
}

/// What a [`Part`] is.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Storey,
    Opening,
    Stairs,
    Roof,
}

/// A part of a building that can be changed by itself.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Part {
    /// `storey-1` from the ground up, `opening-1`, `stairs-1`, `roof`: the
    /// same as long as the building is.
    pub id: String,
    pub kind: Kind,
    pub block: Block,
    /// The wall it is in, for an opening.
    pub wall: Option<Wall>,
    /// The least and the most a storey can be high. The same where nothing
    /// of it can be stretched.
    pub ends: [f32; 2],
}

/// A place on a wall, at the height of its floor.
#[derive(Copy, Clone, Debug, PartialEq, Serialize)]
pub struct Wall {
    pub at: Vec3,
    /// The way it faces.
    pub axis: Axis,
    pub side: Side,
}

impl Wall {
    pub fn out(&self) -> Vec3 {
        out(self.axis, self.side)
    }
}

fn way(side: Side) -> f32 {
    match side {
        Side::Low => -1.0,
        Side::High => 1.0,
    }
}

fn out(axis: Axis, side: Side) -> Vec3 {
    axis.unit().map(|x| x * way(side))
}

/// The other level axis, as an index.
fn beside(axis: Axis) -> usize {
    1 - axis.index()
}

/// The storeys of a building from the ground up: its floors are the heights
/// where enough of it is level.
pub fn storeys(mass: &Mass) -> Vec<Storey> {
    let Some(([low, high], _)) = mass.standing() else {
        return Vec::new();
    };
    let covers = COVERS * (high[0] - low[0]) * (high[1] - low[1]);
    let mut level: Vec<(f32, f32)> = mass
        .skins
        .iter()
        .filter(|s| s.normal()[2] > 0.98 * length(s.normal()))
        .map(|s| s.height())
        .filter(|(z, _)| *z >= LEAST)
        .collect();
    level.sort_by(|a, b| a.0.total_cmp(&b.0).then(b.1.total_cmp(&a.1)));
    // Its height is that of the largest face, and what all cover together.
    let mut found: Vec<(f32, f32, f32)> = Vec::new();
    let mut first = f32::NEG_INFINITY;
    for (z, area) in level {
        match found.last_mut() {
            Some((at, largest, all)) if z - first <= SAME => {
                *all += area;
                if area > *largest {
                    (*at, *largest) = (z, area);
                }
            }
            _ => {
                first = z;
                found.push((z, area, area));
            }
        }
    }
    let mut floors = vec![0.0];
    for (z, _, all) in found {
        if all >= covers && z - floors[floors.len() - 1] >= LEAST {
            floors.push(z);
        }
    }
    let least = if floors.len() == 1 { 0.0 } else { PARAPET };
    if high[2] - floors[floors.len() - 1] >= least {
        floors.push(high[2]);
    }
    let pair = |w: &[f32]| Storey {
        floor: w[0],
        top: w[1],
    };
    floors.windows(2).map(pair).collect()
}

/// The floor something at a height is on.
fn floor(storeys: &[Storey], z: f32) -> f32 {
    let under = storeys.iter().rev().find(|s| s.floor <= z + 0.3);
    under.map_or(0.0, |s| s.floor)
}

/// The blocks an opening may go in or come out in, the smallest first.
fn blocks(own: &Block, wall: &Wall) -> Vec<Block> {
    let (k, o) = (wall.axis.index(), beside(wall.axis));
    let way = way(wall.side);
    let far = way * (wall.at[k] - if way > 0.0 { own.low[k] } else { own.high[k] });
    let niche = (far + 0.3 <= NICHE).then_some(far + 0.3);
    let mut out = Vec::new();
    for margin in MARGINS {
        for deep in niche.into_iter().chain(DEEP) {
            let (mut low, mut high) = (own.low, own.high);
            (low[o], high[o]) = (low[o] - margin, high[o] + margin);
            (low[2], high[2]) = (low[2] - margin, high[2] + margin);
            (low[k], high[k]) = (wall.at[k] - way * deep, wall.at[k] + way * PROUD);
            out.push(on_ground(Block::between(low, high)));
        }
    }
    out
}

/// The same for a flight that leans on `wall`.
fn blocks_of_stairs(own: &Block, wall: &Wall) -> Vec<Block> {
    let (k, o) = (wall.axis.index(), beside(wall.axis));
    let way = way(wall.side);
    let long = own.high[k] - own.low[k];
    let mut out = Vec::new();
    for margin in MARGINS {
        for over in OVER {
            for behind in BEHIND {
                let (mut low, mut high) = (own.low, own.high);
                (low[o], high[o]) = (low[o] - margin, high[o] + margin);
                (low[2], high[2]) = (low[2] - behind, high[2] + over);
                (low[k], high[k]) = (
                    wall.at[k] - way * behind,
                    wall.at[k] + way * (long + margin),
                );
                out.push(on_ground(Block::between(low, high)));
            }
        }
    }
    out
}

fn on_ground(mut block: Block) -> Block {
    if block.low[2] <= LOW {
        block.low[2] = GROUND;
    }
    block
}

/// An opening or a flight of one of the style's structures, with what is
/// round it.
#[derive(Clone, Debug)]
pub(crate) struct Patch {
    source: usize,
    puts: Puts,
    wall: Wall,
    size: Vec2,
    blocks: Vec<Block>,
    /// Round all of them.
    all: Block,
    near: Mass,
}

/// Where an opening is, on the floor under its middle.
fn wall_of(door: &Door, storeys: &[Storey]) -> Wall {
    let (k, o) = (door.axis.index(), beside(door.axis));
    let mut at = [0.0; 3];
    at[k] = door.wall;
    at[o] = 0.5 * (door.block.low[o] + door.block.high[o]);
    at[2] = floor(storeys, door.block.low[2]);
    Wall {
        at,
        axis: door.axis,
        side: door.side,
    }
}

/// The four ways a flight may lean on a wall: at its head, at its foot and
/// along each side.
fn walls_of(flight: &Flight) -> [Wall; 4] {
    let ways = [
        (Axis::X, Side::Low),
        (Axis::X, Side::High),
        (Axis::Y, Side::Low),
        (Axis::Y, Side::High),
    ];
    ways.map(|(axis, side)| {
        let (k, o) = (axis.index(), beside(axis));
        let mut at = [0.0; 3];
        at[k] = match side {
            Side::Low => flight.high[k],
            Side::High => flight.low[k],
        };
        at[o] = 0.5 * (flight.low[o] + flight.high[o]);
        at[2] = flight.low[2];
        Wall { at, axis, side }
    })
}

/// Every opening and flight of a style's structures.
pub(crate) fn patches(sources: &[Source], materials: &[Material]) -> Vec<Patch> {
    let mut out = Vec::new();
    for (source, s) in sources.iter().enumerate().filter(|(_, s)| !s.backdrop) {
        let mut add = |puts: Puts, wall: Wall, size: Vec2, blocks: Vec<Block>| {
            let all = blocks.iter().copied().reduce(|a, b| a.with(&b));
            let Some(all) = all else { return };
            out.push(Patch {
                source,
                puts,
                wall,
                size,
                blocks,
                all,
                near: s.mass.touching(&all.grown(0.1)),
            });
        };
        let storeys = storeys(&s.mass);
        for door in doors(&s.mass, materials) {
            let wall = wall_of(&door, &storeys);
            let blocks = blocks(&door.block, &wall);
            add(Puts::Opening, wall, door.size(), blocks);
        }
        for flight in flights(&s.mass) {
            let climbs = flight.high[2] - flight.low[2];
            if climbs < CLIMBS {
                continue;
            }
            let own = Block {
                low: flight.low,
                high: flight.high,
            };
            for wall in walls_of(&flight) {
                let o = beside(wall.axis);
                let size = [own.high[o] - own.low[o], climbs];
                add(Puts::Stairs, wall, size, blocks_of_stairs(&own, &wall));
            }
        }
    }
    out
}

/// The stretch of a storey, the longest, where nothing changes on the way
/// up.
fn stretch(held: &Held, storey: &Storey) -> Option<[f32; 2]> {
    let cuts = held.cuts.across[Axis::Z.index()].iter();
    let own: Vec<&Section> = cuts
        .filter(|c| c.at > storey.floor && c.at < storey.top)
        .collect();
    let same = |a: &Section, b: &Section| {
        a.alike(b) && a.meets(b, [0.0; 2]).is_some_and(|m| m.material == 0.0)
    };
    let (mut best, mut from) = ([0.0, STRETCH], 0);
    for i in 1..own.len() {
        if !same(own[from], own[i]) {
            from = i;
        }
        if own[i].at - own[from].at > best[1] - best[0] {
            best = [own[from].at, own[i].at];
        }
    }
    (best != [0.0, STRETCH]).then_some(best)
}

impl Styled {
    /// The parts of a building that can be changed by themselves: its
    /// storeys, its roof, its openings and its stairs.
    pub fn parts(&self, held: &Held) -> Vec<Part> {
        let mass = &held.mass;
        let [low, high] = mass.bounds();
        let storeys = storeys(mass);
        let mut out = Vec::new();
        let across = |s: &Storey| Block {
            low: [low[0], low[1], s.floor],
            high: [high[0], high[1], s.top],
        };
        for (i, s) in storeys.iter().enumerate() {
            let own = s.top - s.floor;
            let ends =
                stretch(held, s).map_or([own; 2], |[a, b]| [own - (b - a), own + TIMES * (b - a)]);
            out.push(Part {
                id: format!("storey-{}", i + 1),
                kind: Kind::Storey,
                block: across(s),
                wall: None,
                ends,
            });
        }
        if let Some(last) = storeys.last() {
            out.push(Part {
                id: "roof".into(),
                kind: Kind::Roof,
                block: across(last),
                wall: None,
                ends: [0.0; 2],
            });
        }
        for (i, door) in doors(mass, &self.materials).iter().enumerate() {
            out.push(Part {
                id: format!("opening-{}", i + 1),
                kind: Kind::Opening,
                block: door.block,
                wall: Some(wall_of(door, &storeys)),
                ends: [0.0; 2],
            });
        }
        let climbs = flights(mass).into_iter();
        let climbs = climbs.filter(|f| f.high[2] - f.low[2] >= CLIMBS);
        for (i, f) in climbs.enumerate() {
            out.push(Part {
                id: format!("stairs-{}", i + 1),
                kind: Kind::Stairs,
                block: Block {
                    low: f.low,
                    high: f.high,
                },
                wall: None,
                ends: [0.0; 2],
            });
        }
        out
    }

    /// Makes a storey `high` units high, by more or less of what does not
    /// change on the way up.
    pub fn raise(&self, held: &Held, part: &Part, high: f32) -> Result<Held> {
        let storey = Storey {
            floor: part.block.low[2],
            top: part.block.high[2],
        };
        let no = Error::NoPull("higher or lower in that storey");
        let [a, b] = stretch(held, &storey)
            .filter(|_| part.kind == Kind::Storey)
            .ok_or(no)?;
        let [least, most] = part.ends;
        if !(least - 1e-3..=most + 1e-3).contains(&high) {
            return Err(Error::Storey(least, most));
        }
        let by = high - (storey.top - storey.floor);
        let cut = Place::whole(Axis::Z, a, Side::High);
        if by.abs() < 1e-3 {
            return Ok(held.clone());
        }
        let step = if by > 0.0 {
            let times = (by / (b - a)).ceil().max(1.0);
            Step::Repeat {
                cut,
                to: a + by / times,
                times: times as u32,
            }
        } else {
            Step::Drop {
                cut,
                to: (a - by).min(b),
            }
        };
        self.take(held, step)
    }

    /// The wall nearest to a place of the building, and the floor it is on.
    pub fn wall_at(&self, held: &Held, p: Vec3) -> Option<Wall> {
        let mut best: Option<(f32, Wall)> = None;
        for s in &held.mass.skins {
            let normal = normalize(s.normal());
            let Some(axis) = [Axis::X, Axis::Y]
                .into_iter()
                .find(|a| normal[a.index()].abs() > 0.98)
            else {
                continue;
            };
            let k = axis.index();
            let plane = s.points()[0][k];
            let far = (p[k] - plane).abs();
            if far > REACH || best.is_some_and(|(had, _)| far >= had) {
                continue;
            }
            let [a, b, c] = s.points().map(|p| axis.flat(p));
            if !is_over([a, b, c], axis.flat(p)) {
                continue;
            }
            let mut at = p;
            at[k] = plane;
            let side = if normal[k] > 0.0 {
                Side::High
            } else {
                Side::Low
            };
            best = Some((far, Wall { at, axis, side }));
        }
        let (_, mut wall) = best?;
        wall.at[2] = floor(&storeys(&held.mass), p[2]);
        Some(wall)
    }

    /// The openings or stairs of the style's structures that go into a wall,
    /// the best first.
    pub fn fits_on(&self, held: &Held, wall: &Wall, puts: Puts, count: usize) -> Vec<Fit> {
        self.put_in(held, wall, puts, None, count)
    }

    /// What may take the place of a part: another roof, another opening or
    /// the wall beside it. A storey is only made higher or lower.
    pub fn fits_for(&self, held: &Held, part: &Part, seed: u64, count: usize) -> Vec<Fit> {
        match (part.kind, &part.wall) {
            (Kind::Roof, _) => self.roofs(held, part, seed, count),
            (Kind::Opening, Some(wall)) => {
                let mut out: Vec<Fit> = self.closed(held, part).into_iter().collect();
                let over = part.block.grown(MARGINS[0]);
                let left = count.saturating_sub(out.len());
                out.extend(self.put_in(held, wall, Puts::Opening, Some(&over), left));
                out
            }
            (Kind::Stairs, _) => self.closed(held, part).into_iter().collect(),
            _ => Vec::new(),
        }
    }

    /// Takes an opening or a flight away: the wall beside it goes on there.
    pub fn close(&self, held: &Held, part: &Part) -> Result<Held> {
        let done = self.closed(held, part);
        done.map(|fit| fit.held)
            .ok_or_else(|| Error::NoWall(part.id.clone()))
    }

    fn roofs(&self, held: &Held, part: &Part, seed: u64, count: usize) -> Vec<Fit> {
        let from = part.block.low[2];
        let mut own = ends(&held.cuts);
        own.retain(|e: &End| {
            let p = &e.place;
            p.axis == Axis::Z && p.wing.is_none() && p.at > from
        });
        let whole = held.steps.is_empty().then_some(held.base);
        // Of the last storey there, and as far under its top as here: the
        // storey stays as high as it was.
        let top = part.block.high[2];
        let is_roof = |here: &Place, source: usize, there: &Place| {
            let last = self.studies[source].storeys.last();
            there.wing.is_none()
                && last.is_some_and(|s| {
                    let under = (s.top - there.at) - (top - here.at);
                    there.at > s.floor && under.abs() <= LEVEL
                })
        };
        let mut luck = Luck::new(seed);
        let ways: Vec<Way> = self.joins_of(&mut luck, own, held.base, whole, &is_roof);
        self.worth(held, ways, count)
    }

    /// The wall beside a part carried on over it, when it meets all round.
    fn closed(&self, held: &Held, part: &Part) -> Option<Fit> {
        let own = &part.block;
        let walls = match &part.wall {
            Some(wall) => vec![*wall],
            None => {
                let flight = Flight {
                    low: own.low,
                    high: own.high,
                    ramp: false,
                };
                walls_of(&flight).to_vec()
            }
        };
        let near = held.mass.touching(&own.grown(ROUND + 1.0));
        let parts = self.parts(held).into_iter();
        let others: Vec<Block> = parts
            .filter(|p| matches!(p.kind, Kind::Opening | Kind::Stairs))
            .map(|p| p.block)
            .collect();
        let mut found: Vec<(f32, Step)> = Vec::new();
        for wall in &walls {
            let o = beside(wall.axis);
            let blocks = if part.wall.is_some() {
                blocks(own, wall)
            } else {
                blocks_of_stairs(own, wall)
            };
            for block in blocks {
                let [rest, _] = near.parted(&block);
                for n in 2..=2 * SHIFTS + 1 {
                    let by = (n / 2) as f32 * if n % 2 == 0 { QUARTER } else { -QUARTER };
                    let mut there = block;
                    (there.low[o], there.high[o]) = (block.low[o] + by, block.high[o] + by);
                    if others.iter().any(|b| b.meets(&there)) {
                        continue;
                    }
                    let mut moved = Transform::default();
                    moved.offset[o] = -by;
                    let wall_there = near.touching(&there.grown(0.1)).moved(&moved);
                    let [_, inside] = wall_there.parted(&block);
                    let rim = rim(&rest, &inside, &block);
                    if rim.open > CLOSED || rim.material > CHANGES {
                        continue;
                    }
                    let score = rim.material + rim.texture + 0.01 * by.abs();
                    let step = Step::Swap {
                        puts: Puts::Wall,
                        block,
                        with: None,
                        moved,
                    };
                    found.push((score, step));
                }
            }
        }
        // Equal ones stay in the order they were found, the smallest first.
        found.sort_by(|a, b| a.0.total_cmp(&b.0));
        let count = |h: &Held| {
            let j = &h.judged;
            match part.kind {
                Kind::Opening => j.openings,
                _ => j.stairs.flights + j.stairs.ramps,
            }
        };
        found.into_iter().take(CLOSINGS).find_map(|(_, step)| {
            let done = self.take(held, step.clone()).ok()?;
            let is_gone = count(&done) < count(held) && self.is_as_sound(held, &done);
            is_gone.then_some(Fit { step, held: done })
        })
    }

    /// Whether a change left a building as whole as it was.
    fn is_as_sound(&self, from: &Held, to: &Held) -> bool {
        let (was, is) = (&from.judged, &to.judged);
        is.parted(self.band.apart.max(was.apart + APART)).is_none()
            && is.hanging <= was.hanging + CLOSED
            && is.holes <= was.holes + CLOSED
            && is.backs <= self.band.backs.max(was.backs) + 0.01
            && is.stairs.broken <= was.stairs.broken
    }

    /// Openings or stairs that go in at `wall`, in blocks that hold `over`
    /// as well.
    fn put_in(
        &self,
        held: &Held,
        wall: &Wall,
        puts: Puts,
        over: Option<&Block>,
        count: usize,
    ) -> Vec<Fit> {
        if count == 0 {
            return Vec::new();
        }
        let o = beside(wall.axis);
        let here = Block {
            low: wall.at,
            high: wall.at,
        };
        let near = held.mass.touching(&here.grown(ROUND));
        let base = &self.sources[held.base];
        let patches = self.patches();
        let mut found: Vec<(f32, usize, Step)> = Vec::new();
        for (n, patch) in patches.iter().enumerate().filter(|(_, p)| p.puts == puts) {
            let source = &self.sources[patch.source];
            let changes = if base.is_beside(source) {
                CHANGES
            } else {
                FOREIGN
            };
            let mut best: Option<(f32, Step)> = None;
            // What takes the place of another goes where that was.
            let slides = if over.is_some() { 1 } else { SLIDES.len() };
            for slide in SLIDES.into_iter().take(slides) {
                if best.as_ref().is_some_and(|(had, _)| *had <= GOOD) {
                    break;
                }
                for turn in turns() {
                    if dot(turn.vector(patch.wall.out()), wall.out()) < 0.999 {
                        continue;
                    }
                    let mut to = wall.at;
                    to[o] += slide;
                    let moved = Transform {
                        offset: sub(to, turn.point(patch.wall.at)),
                        ..turn
                    };
                    let own = patch.near.moved(&moved);
                    let all = patch.all.moved(&moved);
                    let all = over.map_or(all, |over| all.with(over)).grown(0.1);
                    let near = near.touching(&all);
                    for block in &patch.blocks {
                        let mut block = block.moved(&moved);
                        if let Some(over) = over {
                            block = block.with(over);
                        }
                        let block = on_ground(block);
                        let [_, inside] = own.parted(&block);
                        if inside.skins.is_empty() {
                            continue;
                        }
                        let [rest, _] = near.parted(&block);
                        let rim = rim(&rest, &inside, &block);
                        if rim.open > CLOSED || rim.material > changes {
                            continue;
                        }
                        let mirrored = if moved.mirror { 0.03 } else { 0.0 };
                        let score = 2.0 * rim.material + rim.texture + 0.2 * slide.abs() + mirrored;
                        if best.as_ref().is_none_or(|(had, _)| score < *had) {
                            let step = Step::Swap {
                                puts,
                                block,
                                with: Some(source.key.clone()),
                                moved,
                            };
                            best = Some((score, step));
                        }
                    }
                }
            }
            found.extend(best.map(|(score, step)| (score, n, step)));
        }
        found.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let mut shown: Vec<&Patch> = Vec::new();
        let mut out: Vec<Fit> = Vec::new();
        for (_, n, step) in found {
            if out.len() == count {
                break;
            }
            let patch = &patches[n];
            let is_like = |p: &&Patch| {
                let (a, b) = (p.near.skins.len(), patch.near.skins.len());
                (0..2).all(|k| (p.size[k] - patch.size[k]).abs() <= ALIKE)
                    && a.abs_diff(b) <= a.max(b) / 10
            };
            if shown.iter().any(is_like) {
                continue;
            }
            let Ok(done) = self.take(held, step.clone()) else {
                continue;
            };
            let (was, is) = (&held.judged, &done.judged);
            let is_there = match puts {
                Puts::Opening if over.is_some() => is.openings >= was.openings,
                Puts::Opening => is.openings > was.openings,
                Puts::Stairs => {
                    let all = |s: &crate::Stairs| s.flights + s.ramps;
                    all(&is.stairs) > all(&was.stairs)
                }
                Puts::Wall => true,
            };
            if is_there && self.is_as_sound(held, &done) {
                shown.push(patch);
                out.push(Fit { step, held: done });
            }
        }
        out
    }
}

/// Whether a point is in a triangle, or just beside it.
fn is_over([a, b, c]: [Vec2; 3], p: Vec2) -> bool {
    let side =
        |a: Vec2, b: Vec2, p: Vec2| (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
    let all = side(a, b, c);
    if all.abs() < 1e-9 {
        return false;
    }
    [side(a, b, p), side(b, c, p), side(c, a, p)]
        .iter()
        .all(|x| x / all >= -1e-3)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{BAY, crowned, doored, hall, platform, source};

    fn styled(sources: Vec<Source>) -> Styled {
        Styled::new(sources, vec![Material::new("stone_wall", false)])
    }

    fn halls() -> Styled {
        styled(vec![
            source("hall-1", hall(3)),
            source("hall-2", doored(5, 2)),
        ])
    }

    fn part(styled: &Styled, held: &Held, id: &str) -> Part {
        let all = styled.parts(held);
        let found = all.iter().find(|p| p.id == id);
        found.unwrap_or_else(|| panic!("{id}: {all:?}")).clone()
    }

    /// The middle of the front of a hall's bay, as it stands.
    fn front(held: &Held, bay: usize) -> Vec3 {
        let [low, _] = held.mass.bounds();
        [low[0] + BAY * bay as f32 + 1.0, low[1] + 0.3, 1.2]
    }

    #[test]
    fn a_storey_is_as_high_as_it_is_asked_to_be() {
        let styled = halls();
        let held = styled.hold(0, &[]).unwrap();
        assert_eq!(
            storeys(&held.mass),
            [Storey {
                floor: 0.0,
                top: 3.0
            }]
        );
        let one = part(&styled, &held, "storey-1");
        for high in [4.0, 1.5, 7.2] {
            let done = styled.raise(&held, &one, high).unwrap();
            assert!((done.judged.size[2] - high).abs() < 1e-3, "{high}");
            assert_eq!(done.judged.holes, 0.0);
            assert_eq!(done.steps.len(), 1);
        }
        assert!(matches!(
            styled.raise(&held, &one, 20.0),
            Err(Error::Storey(..))
        ));
        assert!(
            styled
                .raise(&held, &part(&styled, &held, "roof"), 4.0)
                .is_err()
        );
    }

    #[test]
    fn a_doorway_goes_into_plain_wall_and_comes_out_again() {
        let styled = halls();
        let held = styled.hold(0, &[]).unwrap();
        let wall = styled.wall_at(&held, front(&held, 1)).unwrap();
        assert_eq!(
            (wall.axis, wall.side, wall.at[2]),
            (Axis::Y, Side::Low, 0.0)
        );
        let fits = styled.fits_on(&held, &wall, Puts::Opening, 4);
        assert_eq!(fits.len(), 1);
        let with = &fits[0].held;
        assert_eq!((with.judged.openings, with.judged.holes), (1, 0.0));
        assert!(with.seams.iter().all(|s| s.open <= CLOSED));
        assert_eq!(with.steps[0].says(), "An opening of hall-2 put in");
        // Its file gives the same building.
        let form = styled.form_of(with, "invented");
        let again = crate::Form::parse(&form.to_yaml().unwrap()).unwrap();
        assert_eq!(styled.hold_form(&again).unwrap().mass, with.mass);

        let door = part(&styled, with, "opening-1");
        let without = styled.close(with, &door).unwrap();
        assert_eq!((without.judged.openings, without.steps.len()), (0, 2));
        assert!((without.mass.area() - held.mass.area()).abs() < 1e-2);
    }

    #[test]
    fn nothing_goes_in_where_the_wall_is_not_its_own() {
        let styled = halls();
        let held = styled.hold(0, &[]).unwrap();
        // On a pilaster, and in the narrow end of the hall's roof.
        let mut on = front(&held, 1);
        on[0] += 1.25;
        on[1] -= 0.3;
        let wall = styled.wall_at(&held, on).unwrap();
        assert!(styled.fits_on(&held, &wall, Puts::Opening, 4).is_empty());
        assert_eq!(styled.wall_at(&held, [0.0, 0.0, 1.0]), None);
    }

    #[test]
    fn stairs_lead_up_to_a_floor_of_their_own_height() {
        let sources = vec![
            source("plain", platform(false, 1.6)),
            source("stairs", platform(true, 1.6)),
            source("higher", platform(false, 2.4)),
        ];
        let styled = styled(sources);
        let put = |base: usize| {
            let held = styled.hold(base, &[]).unwrap();
            let [low, high] = held.mass.bounds();
            let at = [low[0], 0.5 * (low[1] + high[1]), 0.8];
            let wall = styled.wall_at(&held, at).unwrap();
            styled.fits_on(&held, &wall, Puts::Stairs, 4)
        };
        let fits = put(0);
        assert!(!fits.is_empty());
        let stairs = fits[0].held.judged.stairs;
        assert_eq!((stairs.flights, stairs.broken), (1, 0));
        assert!(put(2).is_empty(), "they would end in its wall");
    }

    #[test]
    fn a_roof_is_another_structures() {
        let sources = vec![source("hall-1", hall(3)), source("hall-2", crowned())];
        let styled = styled(sources);
        let held = styled.hold(0, &[]).unwrap();
        let roof = part(&styled, &held, "roof");
        let fits = styled.fits_for(&held, &roof, 1, 4);
        assert!(!fits.is_empty());
        for fit in &fits {
            assert!(matches!(&fit.step, Step::Join { cut, .. } if cut.axis == Axis::Z));
            assert_eq!(fit.held.judged.holes, 0.0);
            assert!((fit.held.judged.size[2] - 4.0).abs() < 0.51);
        }
    }
}
