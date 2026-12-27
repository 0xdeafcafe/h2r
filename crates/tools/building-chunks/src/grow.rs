//! Many buildings tried from a style's own structures, and the best kept.
//!
//! Each begins as a real one and takes a few steps a seed decides: a bay or
//! a storey more or less, a wing longer or mirrored, an end, a tower or a
//! top of another structure that is cut the same. It is then measured as the
//! game's own are, thrown away when anything is wrong with it, and kept
//! when it holds its own among them.

use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::iter::Peekable;
use std::sync::OnceLock;

use building_kit::Material;
use building_kit::geom::{QUARTERS, Transform, Vec2, Vec3, dot, length, sub};
use building_kit::plan::{OUTSIDE, Plan};
use serde::Serialize;
use structure_pack::{Joint, JointKind};

use crate::Result;
use crate::chunk::{Chunk, chunks};
use crate::form::Form;
use crate::judge::{APART, Band, Class, Judged, judge};
use crate::luck::Luck;
use crate::mass::{Axis, Mass, Side};
use crate::parts::{Patch, Storey, patches, storeys};
use crate::section::{CLOSED, Section};
use crate::shape::Shape;
use crate::source::Source;
use crate::step::{Seam, Step, apply, closed_at, placed};
use crate::wing::{Cuts, Place};

/// How likely one, two, three or four steps are.
const STEPS: [f32; 4] = [3.0, 4.0, 2.0, 1.0];
/// The least a building measures each way, and how much larger than the
/// style's largest it may be.
const LEAST: f32 = 3.0;
/// Nothing is begun from a structure with more than this standing apart.
const HOPELESS: f32 = 0.3;
const LARGER: f32 = 1.6;
/// The most triangles: a level's collision numbers its faces in 15 bits.
pub(crate) const FACES: usize = 0x7fff;
/// A mirror image may meet what it mirrors in creases along this share.
const CREASED: f32 = 0.08;
/// The share of a cut whose material may change where structures of one
/// level join, and where no level has both.
pub(crate) const CHANGES: f32 = 0.2;
pub(crate) const FOREIGN: f32 = 0.01;
/// Cuts looked at for one step, and how many ways on are found among them.
const LOOKED: usize = 100;
const FOUND: usize = 12;
/// The most cuts compared line by line for one step.
const COMPARED: usize = 200;
/// How far apart the lengths of two cuts that are the same may be, and the
/// sizes of two joints.
const NEAR: f32 = 0.2;
const JOINT: f32 = 0.03;
/// The foot of a base may run this far down before it is a poor one, and a
/// poor one is begun from this often.
const BURIED: f32 = 1.5;
const POOR: f32 = 0.25;
/// Too few whole structures to say how far a style goes.
const FEW: usize = 3;
/// How many of the best may begin as the same structure or as parts of one.
pub(crate) const EACH: usize = 2;
/// Two of the best, one of them turned or mirrored, are as good as the same
/// when they are this near in shape, and one of them and a structure of the
/// game when they are nearer still ([`Shape::off`]).
const TWINS: f32 = 0.25;
const OWN: f32 = 0.12;
/// How likely a step is that puts on an end or a top: another structure's,
/// and its own where no other's fits.
const JOINED: [f32; 2] = [6.0, 2.0];
/// Two buildings are the same when they are this near in area, as a share,
/// and in every side, in units.
const AREA: f32 = 0.03;
const SIDE: f32 = 0.4;
/// Two of the best are alike when they are this near, as a share, in area
/// and in every side.
const ALIKE: f32 = 0.08;
/// What counts against a building beside being unlike its style.
const TEXTURE: f32 = 0.5;
const PLAIN: f32 = 0.25;
const ASKED: f32 = 2.0;

/// What a person asks of a building. What is `None` may be anything.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct Wish {
    /// The longer and the shorter side, and the height, in units.
    pub long: Option<f32>,
    pub wide: Option<f32>,
    pub high: Option<f32>,
    /// The least ways in.
    pub openings: Option<usize>,
}

impl Wish {
    /// What a drawn plan asks: the box round its rooms, its storeys and its
    /// doorways out.
    pub fn of(plan: &Plan) -> Wish {
        let corners = || {
            let rooms = plan.floors.iter().flat_map(|f| &f.rooms);
            rooms.flat_map(|r| &r.outline)
        };
        let side = |k: usize| {
            let low = corners().map(|p| p[k]).fold(f32::INFINITY, f32::min);
            corners().map(|p| p[k]).fold(f32::NEG_INFINITY, f32::max) - low
        };
        let (x, y) = (side(0), side(1));
        let out = |d: &&building_kit::plan::Doorway| d.between.iter().any(|b| b == OUTSIDE);
        Wish {
            long: Some(x.max(y)),
            wide: Some(x.min(y)),
            high: Some(plan.level(plan.floors.len())),
            openings: Some(plan.doorways.iter().filter(out).count()),
        }
    }

    /// How far a building is from it, 0 for just as asked.
    pub fn off(&self, judged: &Judged) -> f32 {
        let [x, y, z] = judged.size;
        let sides = [(self.long, x.max(y)), (self.wide, x.min(y)), (self.high, z)];
        let off = |(want, is): (Option<f32>, f32)| {
            want.map_or(0.0, |w| ((is - w).abs() / w.max(1.0)).min(2.0))
        };
        let ways = self.openings.unwrap_or(0).saturating_sub(judged.doors);
        sides.into_iter().map(off).sum::<f32>() + 0.25 * ways as f32
    }
}

/// Why a try gave nothing.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Miss {
    /// Nothing about the structure comes back or matches another.
    NoStep,
    /// Two cuts that looked the same did not close.
    Open,
    /// A wing ran into another.
    Crowded,
    /// Too large or too small.
    Size,
    /// The game has it already.
    Same,
    /// Something stays open: a hole its structure had, or a joint nothing
    /// was put against.
    Hole,
    /// Its foot does not reach the ground.
    Foot,
    /// A wall with no body.
    Backs,
    /// Not one body, or most of it under the ground.
    Apart,
    /// Stairs that lead nowhere, climb too high or are out of step.
    Stairs,
    /// Flat, or with too little to it, or not what was asked for
    /// ([`Judged::class`]).
    Plain,
    /// No way in that a player can walk to.
    Shut,
    /// Less than half of its outside has any depth.
    Flat,
}

impl Miss {
    pub fn says(self) -> &'static str {
        match self {
            Miss::NoStep => "no cut comes back or matches another",
            Miss::Open => "a seam did not close",
            Miss::Crowded => "a wing ran into another part",
            Miss::Size => "too large or too small",
            Miss::Same => "just like one of the game's",
            Miss::Hole => "a hole or a joint stays open",
            Miss::Foot => "a foot in the air",
            Miss::Backs => "a wall with no body",
            Miss::Apart => "parts in the air or apart, or most of it under the ground",
            Miss::Stairs => "stairs that lead nowhere, climb too high or are out of step",
            Miss::Plain => "flat walls, too few triangles or no opening",
            Miss::Shut => "no way in that a player can walk to",
            Miss::Flat => "no depth on most of its outside",
        }
    }
}

/// A new building.
#[derive(Clone, Debug, PartialEq)]
pub struct Made {
    pub seed: u64,
    /// Into [`Styled::sources`].
    pub base: usize,
    pub steps: Vec<Step>,
    pub mass: Mass,
    pub seams: Vec<Seam>,
    pub judged: Judged,
    /// How much of its seams' length shows a jump in the texture, together.
    pub texture: f32,
    /// Lower is better.
    pub score: f32,
}

/// The best of what was tried ([`Styled::pick`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Picked {
    pub best: Vec<Made>,
    /// How many were left out as near twins of a better one or of the
    /// structure they are made from, and how many since [`EACH`] of the best
    /// begin as the same structure.
    pub twins: usize,
    pub over: usize,
    /// The same two by the structure each began as.
    pub left: BTreeMap<usize, [usize; 2]>,
}

impl Picked {
    fn leave(&mut self, made: &Made, is_twin: bool) {
        let left = self.left.entry(made.base).or_default();
        if is_twin {
            self.twins += 1;
            left[0] += 1;
        } else {
            self.over += 1;
            left[1] += 1;
        }
    }
}

/// A step that may be taken, and what counts against it.
#[derive(Clone, Debug)]
pub(crate) struct Way {
    pub step: Step,
    texture: f32,
    plain: bool,
}

/// A structure's cuts across each axis, what comes back in them, and its
/// numbers. Each is worked out on its own, so a caller may do many at once.
#[derive(Clone, Debug)]
pub struct Study {
    pub cuts: Cuts,
    pub chunks: Vec<Chunk>,
    pub storeys: Vec<Storey>,
    pub judged: Judged,
}

impl Study {
    pub fn new(source: &Source, materials: &[Material]) -> Study {
        let cuts = Cuts::new(&source.mass);
        Study {
            chunks: chunks(&cuts),
            storeys: storeys(&source.mass),
            judged: judge(&source.mass, materials),
            cuts,
        }
    }
}

/// A style's structures, cut and measured.
#[derive(Clone, Debug)]
pub struct Styled {
    pub sources: Vec<Source>,
    pub materials: Vec<Material>,
    /// By source.
    pub studies: Vec<Study>,
    pub band: Band,
    /// Every end of every source.
    ends: Vec<Kept>,
    /// What each is good for, or why it is good for nothing.
    classes: Vec<std::result::Result<Class, &'static str>>,
    /// How often each is begun from.
    weights: Vec<f32>,
    areas: Vec<f32>,
    largest: [f32; 2],
    /// Whether some structure to begin a building from has a front.
    fronted: bool,
    /// Its openings and stairs, found when one is first asked for.
    patches: OnceLock<Vec<Patch>>,
}

impl Styled {
    pub fn new(sources: Vec<Source>, materials: Vec<Material>) -> Styled {
        let studies = sources.iter().map(|s| Study::new(s, &materials)).collect();
        Styled::studied(sources, materials, studies)
    }

    /// With each source studied already.
    pub fn studied(sources: Vec<Source>, materials: Vec<Material>, studies: Vec<Study>) -> Styled {
        let judged: Vec<Judged> = studies.iter().map(|s| s.judged).collect();
        let class = |(s, j): (&Source, &Judged)| {
            let doorways = s.joints.iter().filter(|j| j.kind == JointKind::Doorway);
            j.class(doorways.count())
        };
        let classes: Vec<_> = sources.iter().zip(&judged).map(class).collect();
        let sound = |i: &usize| !sources[*i].backdrop && judged[*i].is_sound();
        // What was made to be seen from afar says nothing of how a building
        // looks, unless the style has nothing else.
        let is_building = |i: &usize| classes[*i] == Ok(Class::Building);
        let has_any = (0..sources.len()).any(|i| !sources[i].backdrop && is_building(&i));
        // One closed off is another over again.
        let counts = |i: &usize| (!has_any || is_building(i)) && !sources[*i].is_shut();
        let all = (0..sources.len()).filter(counts);
        let mut own: Vec<usize> = all.filter(sound).collect();
        if own.len() < FEW {
            // Then those with the least wrong with them say as much as any.
            let wrong = |i: &usize| {
                let j = &judged[*i];
                [j.floating, j.backs, j.apart, j.holes + j.hanging]
            };
            let mut rest: Vec<usize> = (0..sources.len())
                .filter(|i| !sources[*i].backdrop && counts(i) && !own.contains(i))
                .collect();
            rest.sort_by(|a, b| {
                let (a, b) = (wrong(a), wrong(b));
                let sum = |x: [f32; 4]| x[0] + x[1] + x[2] + 0.01 * x[3];
                sum(a).total_cmp(&sum(b))
            });
            rest.truncate(FEW - own.len());
            own.extend(rest);
        }
        let band = Band::new(&own.iter().map(|i| judged[*i]).collect::<Vec<_>>());
        let weight = |(i, s): (usize, &Source)| {
            // A step or two never makes a building of these.
            let is_hopeless = judged[i].faces > FACES
                || judged[i].parted(HOPELESS).is_some()
                || s.backdrop
                || classes[i].is_err();
            if is_hopeless {
                0.0
            } else if sound(&i) && !s.hangs && s.buried <= BURIED {
                1.0
            } else {
                POOR
            }
        };
        let side = |k: usize| {
            let of = |j: &Judged| {
                if k == 0 {
                    j.size[0].max(j.size[1])
                } else {
                    j.size[2]
                }
            };
            judged.iter().map(of).fold(0.0, f32::max)
        };
        let weights: Vec<f32> = sources.iter().enumerate().map(weight).collect();
        let is_fronted = |i: usize| weights[i] > 0.0 && is_building(&i) && judged[i].has_front();
        Styled {
            fronted: (0..sources.len()).any(is_fronted),
            weights,
            areas: sources.iter().map(|s| s.mass.area()).collect(),
            largest: [side(0), side(1)],
            band,
            classes,
            ends: Kept::all(&studies),
            studies,
            sources,
            materials,
            patches: OnceLock::new(),
        }
    }

    /// Every opening and flight of its structures that may go in another.
    pub(crate) fn patches(&self) -> &[Patch] {
        self.patches
            .get_or_init(|| patches(&self.sources, &self.materials))
    }

    /// How often a structure is begun from: 1 for as often as any, 0 for
    /// never.
    pub fn weight(&self, source: usize) -> f32 {
        self.weights[source]
    }

    /// What a structure is good for, or why nothing is begun from it.
    pub fn class(&self, source: usize) -> std::result::Result<Class, &'static str> {
        self.classes[source]
    }

    /// Whether its buildings have to have a front ([`Judged::has_front`]).
    /// They do unless none of its structures has one: then the style is of
    /// solid blocks.
    pub fn wants_a_front(&self) -> bool {
        self.fronted
    }

    /// The structure a seed begins one of a class from. The structures that
    /// are whole, each with its parts, have their turns one after the other,
    /// so that none is left out for being one of many poor ones.
    pub fn begins(&self, class: Class, seed: u64) -> Option<usize> {
        let mut families: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
        for (i, s) in self.sources.iter().enumerate() {
            if self.weights[i] > 0.0 && self.classes[i] == Ok(class) {
                families.entry(family(s.own_key())).or_default().push(i);
            }
        }
        let turn = seed % families.len().max(1) as u64;
        let own = families.into_values().nth(turn as usize)?;
        let weights: Vec<f32> = own.iter().map(|i| self.weights[*i]).collect();
        Some(own[Luck::new(seed).weighed(&weights)?])
    }

    /// One building a seed decides, or why it came to nothing.
    pub fn attempt(&self, seed: u64, wish: &Wish) -> std::result::Result<Made, Miss> {
        self.attempt_of(Class::Building, seed, wish)
    }

    /// The same, of a class: a building or a spire.
    pub fn attempt_of(
        &self,
        class: Class,
        seed: u64,
        wish: &Wish,
    ) -> std::result::Result<Made, Miss> {
        let base = self.begins(class, seed).ok_or(Miss::NoStep)?;
        self.attempt_from(seed, wish, base, &[])
    }

    /// One building a seed decides that goes on from another: `first` is
    /// what was done to the structure `base` already. It stays what that is:
    /// a building or a spire.
    pub fn attempt_from(
        &self,
        seed: u64,
        wish: &Wish,
        base: usize,
        first: &[Step],
    ) -> std::result::Result<Made, Miss> {
        let mut luck = Luck::new(seed);
        // The first number drawn is what a base is chosen by.
        let _ = luck.below(1);
        let count = 1 + luck.weighed(&STEPS).unwrap_or(0);
        let mut mass = self.sources[base].mass.clone();
        let (mut steps, mut seams) = (first.to_vec(), Vec::new());
        let (mut texture, mut plain) = (0.0, 0);
        let mut joints = self.sources[base].joints.clone();
        for step in first {
            let done = apply(&mass, step, &self.sources);
            let (next, made) = done.map_err(|_| Miss::Crowded)?;
            joints = self.left_open(&joints, step, &next);
            mass = next;
            seams.extend(made);
        }
        let mut miss = Miss::NoStep;
        for _ in 0..count {
            let (cuts, chunks) = if steps.is_empty() {
                let study = &self.studies[base];
                (Cow::Borrowed(&study.cuts), Cow::Borrowed(&study.chunks))
            } else {
                let cuts = Cuts::new(&mass);
                let chunks = chunks(&cuts);
                (Cow::Owned(cuts), Cow::Owned(chunks))
            };
            let whole = steps.is_empty().then_some(base);
            let Some(way) = self.way(&mut luck, &cuts, &chunks, &joints, base, whole) else {
                continue;
            };
            let (next, made) = match apply(&mass, &way.step, &self.sources) {
                Ok(done) => done,
                Err(_) => {
                    miss = Miss::Crowded;
                    continue;
                }
            };
            if made.iter().any(|s| s.open > CLOSED) {
                miss = Miss::Open;
                continue;
            }
            if !self.is_sized(&next) {
                miss = Miss::Size;
                continue;
            }
            joints = self.left_open(&joints, &way.step, &next);
            mass = next;
            seams.extend(made);
            texture += way.texture;
            plain += usize::from(way.plain);
            steps.push(way.step);
        }
        if steps.len() == first.len() {
            return Err(miss);
        }
        if self.is_known(&mass) {
            return Err(Miss::Same);
        }
        // Quick to tell, and so told first.
        let [holes, hanging] = mass.gaping();
        if holes > 0.0 {
            return Err(Miss::Hole);
        }
        if hanging > 0.0 {
            return Err(Miss::Foot);
        }
        let judged = judge(&mass, &self.materials);
        // What stood apart in the game may still.
        let own = self.studies[base].judged.apart + APART;
        if judged.parted(self.band.apart.max(own)).is_some() {
            return Err(Miss::Apart);
        }
        if judged.wrong(&self.band).is_some() {
            return Err(Miss::Backs);
        }
        if judged.missteps(&self.band).is_some() {
            return Err(Miss::Stairs);
        }
        // Every doorway is closed or on its outside by here.
        if judged.class(0).ok() != self.classes[base].ok() {
            return Err(Miss::Plain);
        }
        if self.fronted && self.classes[base] == Ok(Class::Building) {
            if !judged.is_entered() {
                return Err(Miss::Shut);
            }
            if !judged.has_front() {
                return Err(Miss::Flat);
            }
        }
        let score = self.band.off(&judged)
            + ASKED * wish.off(&judged)
            + TEXTURE * texture
            + PLAIN * plain as f32;
        Ok(Made {
            seed,
            base,
            steps,
            mass,
            seams,
            judged,
            texture,
            score,
        })
    }

    fn is_sized(&self, mass: &Mass) -> bool {
        let [low, high] = mass.bounds();
        let (x, y) = (high[0] - low[0], high[1] - low[1]);
        mass.skins.len() <= FACES
            && x.min(y) >= LEAST
            && x.max(y) <= LARGER * self.largest[0]
            && high[2] >= 1.0
            && high[2] <= LARGER * self.largest[1]
    }

    /// Whether the game has it already.
    fn is_known(&self, mass: &Mass) -> bool {
        let area = mass.area();
        let size = |m: &Mass| {
            let [low, high] = m.bounds();
            let (x, y) = (high[0] - low[0], high[1] - low[1]);
            [x.min(y), x.max(y), high[2]]
        };
        let own = size(mass);
        self.sources.iter().zip(&self.areas).any(|(s, a)| {
            let theirs = size(&s.mass);
            (area - a).abs() <= AREA * a && (0..3).all(|k| (own[k] - theirs[k]).abs() <= SIDE)
        })
    }

    /// One step on from a building with these cuts, open at these joints.
    /// It began as the source `base`, and `whole` is the source it still is.
    fn way(
        &self,
        luck: &mut Luck,
        cuts: &Cuts,
        found: &[Chunk],
        joints: &[Joint],
        base: usize,
        whole: Option<usize>,
    ) -> Option<Way> {
        let repeat = |c: &Chunk, times: u32| Way {
            step: Step::Repeat {
                cut: c.cut,
                to: c.to,
                times,
            },
            texture: c.texture,
            plain: c.plain,
        };
        let drop = |c: &Chunk| Way {
            step: Step::Drop {
                cut: c.cut,
                to: c.to,
            },
            texture: c.texture,
            plain: false,
        };
        let twice = 1 + luck.below(2) as u32;
        let of = |plain: bool, upright: bool, wing: bool| {
            let kind = move |c: &&Chunk| {
                c.plain == plain
                    && (c.cut.axis == Axis::Z) == upright
                    && c.cut.wing.is_some() == wing
            };
            found.iter().filter(kind)
        };
        let bays: Vec<Way> = of(false, false, false).map(|c| repeat(c, twice)).collect();
        let storeys: Vec<Way> = of(false, true, false).map(|c| repeat(c, 1)).collect();
        let wings: Vec<Way> = of(false, false, true)
            .map(|c| repeat(c, twice))
            .chain(of(false, true, true).map(|c| repeat(c, 1)))
            .chain(of(true, false, true).map(|c| repeat(c, 1)))
            .collect();
        let longer: Vec<Way> = of(true, false, false)
            .chain(of(true, true, false))
            .map(|c| repeat(c, 1))
            .collect();
        let shorter: Vec<Way> = found.iter().filter(|c| !c.plain).map(drop).collect();
        let mirrors = mirrors(&cuts.across);
        let own = ends(cuts);
        let (tops, sides): (Vec<End>, Vec<End>) =
            own.into_iter().partition(|e| e.place.axis == Axis::Z);
        let (likely_top, mut tops) = self.joins_from_others(luck, tops, base, whole);
        let (likely_side, mut sides) = self.joins_from_others(luck, sides, base, whole);
        let mut kinds = [
            // What is open has to be closed first.
            (12.0, self.attached(joints, base)),
            (3.0, bays),
            (3.0, storeys),
            (3.0, wings),
            (0.5, longer),
            (1.5, shorter),
            (1.5, mirrors),
        ];
        let weight = |likely: f32, is_empty: bool| if is_empty { 0.0 } else { likely };
        let first = kinds.iter().map(|(w, ways)| weight(*w, ways.is_empty()));
        let mut weights: Vec<f32> = first.collect();
        // Whether there is one is enough to tell whether its turn comes. The
        // rest are laid on the building only once it does.
        let side = weights.len();
        weights.push(weight(likely_side, sides.peek().is_none()));
        weights.push(weight(likely_top, tops.peek().is_none()));
        let chosen = luck.weighed(&weights)?;
        let mut ways: Vec<Way> = match kinds.get_mut(chosen) {
            Some((_, ways)) => std::mem::take(ways),
            None if chosen == side => sides.collect(),
            None => tops.collect(),
        };
        Some(ways.swap_remove(luck.below(ways.len())))
    }

    /// [`Styled::joins`] of other structures, or its own ends where no
    /// other's fits, and how likely one is to be taken. Nothing comes off a
    /// structure that is good for nothing.
    fn joins_from_others<'s>(
        &'s self,
        luck: &mut Luck,
        own: Vec<End<'s>>,
        base: usize,
        whole: Option<usize>,
    ) -> (f32, Peekable<impl Iterator<Item = Way> + use<'s>>) {
        let is_other = |_: &Place, s: usize, _: &Place| s != base && self.classes[s].is_ok();
        let mut ways = self
            .joins_one_by_one(luck, own.clone(), base, whole, &is_other)
            .peekable();
        if ways.peek().is_some() {
            return (JOINED[0], ways);
        }
        let is_own = |_: &Place, s: usize, _: &Place| s == base;
        let ways = self.joins_one_by_one(luck, own, base, whole, &is_own);
        (JOINED[1], ways.peekable())
    }

    /// Ends, wings and tops of the style's structures that are cut the same
    /// as one of `own`. One of another level than the base has to match in
    /// its materials too, all the way round.
    pub(crate) fn joins(
        &self,
        luck: &mut Luck,
        own: Vec<End>,
        base: usize,
        whole: Option<usize>,
    ) -> Vec<Way> {
        self.joins_of(luck, own, base, whole, &|_, _, _| true)
    }

    /// Those of them that `may` lets by: an end of the building, a source
    /// and an end of that.
    pub(crate) fn joins_of(
        &self,
        luck: &mut Luck,
        own: Vec<End>,
        base: usize,
        whole: Option<usize>,
        may: &dyn Fn(&Place, usize, &Place) -> bool,
    ) -> Vec<Way> {
        self.joins_one_by_one(luck, own, base, whole, may).collect()
    }

    /// The same, each laid on the building when it is asked for. Which are
    /// tried, and in which order, is drawn at once.
    fn joins_one_by_one<'s>(
        &'s self,
        luck: &mut Luck,
        own: Vec<End<'s>>,
        base: usize,
        whole: Option<usize>,
        may: &dyn Fn(&Place, usize, &Place) -> bool,
    ) -> impl Iterator<Item = Way> + use<'s> {
        let mut pairs: Vec<(End, usize, Transform, End)> = Vec::new();
        for here in luck.some(own, LOOKED) {
            let long = here.section.long;
            let from = self.ends.partition_point(|e| e.long < long - NEAR);
            for e in &self.ends[from..] {
                if e.long > long + NEAR {
                    break;
                }
                let theirs = &self.sources[e.source];
                // What is closed off goes on nothing but itself: the same
                // structure is there as it was.
                let is_spare = theirs.is_shut() && e.source != base;
                if theirs.backdrop || is_spare || !may(&here.place, e.source, &e.place) {
                    continue;
                }
                let there = e.end(&self.studies[e.source].cuts);
                for turn in turns() {
                    if like(&here, &there, &turn) {
                        pairs.push((here, e.source, turn, there));
                    }
                }
            }
        }
        let laid = move |(here, s, turn, there): (End, usize, Transform, End)| {
            let axis = here.place.axis;
            let laid = there.section.moved(&turn);
            let mut by: Vec2 = [0, 1].map(|k| here.section.low[k] - laid.low[k]);
            if axis != Axis::Z {
                // Both stand on the ground.
                if by[1].abs() > 0.02 {
                    return None;
                }
                by[1] = 0.0;
            }
            let meeting = here.section.meets(&laid, by)?;
            let moved = placed(&turn, axis, here.place.at - laid.at, by);
            let itself = whole == Some(s) && turn == Transform::default();
            let changes = if self.sources[base].is_beside(&self.sources[s]) {
                CHANGES
            } else {
                FOREIGN
            };
            if meeting.material > changes || (itself && length(moved.offset) < SIDE) {
                return None;
            }
            Some(Way {
                step: Step::Join {
                    cut: here.place,
                    with: self.sources[s].key.clone(),
                    theirs: there.place,
                    moved,
                },
                texture: meeting.texture + meeting.material,
                plain: false,
            })
        };
        let pairs = luck.some(pairs, COMPARED);
        pairs.into_iter().filter_map(laid).take(FOUND)
    }

    /// Structures of the base's level that are open where this one is, at a
    /// joint of its size.
    pub(crate) fn attached(&self, joints: &[Joint], base: usize) -> Vec<Way> {
        let base = &self.sources[base];
        let mut out = Vec::new();
        for here in joints {
            let Some(axis) = Axis::ALL
                .into_iter()
                .find(|axis| here.out[axis.index()].abs() > 0.999)
            else {
                continue;
            };
            for s in self
                .sources
                .iter()
                .filter(|s| !s.backdrop && s.is_beside(base))
            {
                for there in s.joints.iter().filter(|j| fits(here, j)) {
                    for turn in turns() {
                        if dot(turn.vector(there.out), here.out) > -0.999 {
                            continue;
                        }
                        let offset = sub(here.at, turn.point(there.at));
                        // Both stand on the ground.
                        if axis != Axis::Z && offset[2].abs() > 0.02 {
                            continue;
                        }
                        let moved = Transform { offset, ..turn };
                        let edges = there.edges.iter();
                        let laid: Vec<[Vec3; 2]> =
                            edges.map(|e| e.map(|p| moved.point(p))).collect();
                        let at = here.at[axis.index()];
                        let (left, _) = closed_at(&here.edges, &laid, axis, at);
                        let open: f32 = left.iter().map(|[a, b]| length(sub(*b, *a))).sum();
                        if open > CLOSED {
                            continue;
                        }
                        out.push(Way {
                            step: Step::Attach {
                                axis,
                                at,
                                with: s.key.clone(),
                                moved,
                            },
                            texture: 0.0,
                            plain: false,
                        });
                    }
                }
            }
        }
        out
    }

    /// The joints still open after a step.
    pub(crate) fn left_open(&self, joints: &[Joint], step: &Step, mass: &Mass) -> Vec<Joint> {
        let is_open = |j: &Joint| {
            let first = j.edges.first();
            first.is_some_and(|e| mass.open.iter().any(|o| o == e))
        };
        let Step::Attach { with, moved, .. } = step else {
            // A cut moves or takes what a joint was at. A block leaves what
            // is beside it where it was.
            let stays = matches!(step, Step::Swap { .. });
            let left = joints.iter().filter(|j| stays && is_open(j));
            return left.cloned().collect();
        };
        let other = self.sources.iter().find(|s| s.key == *with);
        let theirs = other.iter().flat_map(|s| &s.joints).map(|j| Joint {
            at: moved.point(j.at),
            out: moved.vector(j.out),
            edges: j.edges.iter().map(|e| e.map(|p| moved.point(p))).collect(),
            ..j.clone()
        });
        let all = joints.iter().cloned().chain(theirs);
        all.filter(is_open).collect()
    }

    /// The best of [`Styled::pick`].
    pub fn best(&self, made: Vec<Made>, count: usize) -> Vec<Made> {
        self.pick(made, count).best
    }

    /// Up to `count` of what was tried, the best first, fewer where the rest
    /// are too alike: no two are near twins, turned or mirrored, none is a
    /// near twin of a structure it is made from, and no more than [`EACH`]
    /// begin as one structure or as parts of it. Up to half of them are the
    /// best of those that join different structures, before any other has
    /// its turn.
    pub fn pick(&self, mut made: Vec<Made>, count: usize) -> Picked {
        made.sort_by(by_score);
        let mut out = Picked::default();
        let mut own: BTreeMap<usize, Shape> = BTreeMap::new();
        let mut kept: Vec<Shape> = Vec::new();
        for (most, only_joined) in [(count.div_ceil(2), true), (count, false)] {
            let mut left = Vec::new();
            for m in made {
                if out.best.len() >= most || (only_joined && !self.is_joined(&m)) {
                    left.push(m);
                    continue;
                }
                let family = family(self.sources[m.base].own_key());
                let is_kin = |o: &&Made| self::family(self.sources[o.base].own_key()) == family;
                if out.best.iter().filter(is_kin).count() >= EACH {
                    out.leave(&m, false);
                    continue;
                }
                if out.best.iter().any(|o| is_alike(&m, o)) {
                    out.leave(&m, true);
                    continue;
                }
                let shape = Shape::new(&m.mass);
                let mirrored = Shape::new(&m.mass.moved(&Transform {
                    mirror: true,
                    ..Transform::default()
                }));
                let off = |s: &Shape| shape.off(s).0.min(mirrored.off(s).0);
                let is_twin = kept.iter().any(|k| off(k) < TWINS)
                    || self.used(&m).into_iter().any(|s| {
                        let theirs = own.entry(s);
                        let theirs = theirs.or_insert_with(|| Shape::new(&self.sources[s].mass));
                        off(&*theirs) < OWN
                    });
                if is_twin {
                    out.leave(&m, true);
                    continue;
                }
                kept.push(shape);
                out.best.push(m);
            }
            made = left;
        }
        out.best.sort_by(by_score);
        out
    }

    /// The structures a building is made from, the one it began as first.
    fn used(&self, made: &Made) -> Vec<usize> {
        let mut out = vec![made.base];
        for step in &made.steps {
            let with = match step {
                Step::Join { with, .. } | Step::Attach { with, .. } => Some(with),
                Step::Swap { with, .. } => with.as_ref(),
                Step::Repeat { .. } | Step::Drop { .. } | Step::Mirror { .. } => None,
            };
            let source = with.and_then(|key| self.sources.iter().position(|s| s.key == *key));
            out.extend(source.filter(|s| !out.contains(s)));
        }
        out
    }

    /// Whether it joins different structures.
    pub fn is_joined(&self, made: &Made) -> bool {
        self.used(made).len() > 1
    }

    /// A building's own file.
    pub fn form(&self, made: &Made, style: &str) -> Form {
        Form::new(style, made.seed, made.base, &made.steps, &self.sources)
    }

    /// A building from its file.
    pub fn build(&self, form: &Form) -> Result<(Mass, Vec<Seam>)> {
        form.build(&self.sources)
    }
}

pub(crate) fn by_score(a: &Made, b: &Made) -> Ordering {
    a.score.total_cmp(&b.score).then(a.seed.cmp(&b.seed))
}

/// Whether two are of nearly the same size and area.
pub(crate) fn is_alike(a: &Made, b: &Made) -> bool {
    let sides = |m: &Made| {
        let [x, y, z] = m.judged.size;
        [x.min(y), x.max(y), z]
    };
    let (own, theirs) = (sides(a), sides(b));
    let (area, other) = (a.mass.area(), b.mass.area());
    (0..3).all(|k| (own[k] - theirs[k]).abs() <= ALIKE * (1.0 + own[k]))
        && (area - other).abs() <= ALIKE * area
}

/// The key of the structure that one is part of, or its own: parts are
/// numbered after the whole, `tower-3-1` after `tower-3`.
fn family(key: &str) -> &str {
    let is_number = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let mut end = key.len();
    let mut whole = key;
    while let Some(at) = key[..end].rfind('-') {
        if !is_number(&key[at + 1..end]) {
            break;
        }
        whole = &key[..end];
        end = at;
    }
    whole
}

/// Quarter turns, as they are and mirrored.
pub(crate) fn turns() -> impl Iterator<Item = Transform> {
    [false, true].into_iter().flat_map(|mirror| {
        QUARTERS.into_iter().map(move |turn| Transform {
            mirror,
            turn,
            offset: [0.0; 3],
        })
    })
}

/// One side of a cut, or one wing there, that can come off or go on.
#[derive(Copy, Clone, Debug)]
pub(crate) struct End<'a> {
    pub place: Place,
    section: &'a Section,
}

/// Every end of a building. Nothing goes under it.
pub(crate) fn ends(cuts: &Cuts) -> Vec<End<'_>> {
    let across = cuts.across.iter().flatten().flat_map(|section| {
        [Side::Low, Side::High]
            .into_iter()
            .filter(move |side| section.axis != Axis::Z || *side == Side::High)
            .map(move |side| End {
                place: Place::whole(section.axis, section.at, side),
                section,
            })
    });
    let wings = cuts.wings.iter().map(|w| End {
        place: w.place,
        section: &w.section,
    });
    across.chain(wings).collect()
}

/// Where an end of a source is kept, by the length of the line in its cut.
#[derive(Copy, Clone, Debug)]
struct Kept {
    long: f32,
    source: usize,
    place: Place,
    /// Into [`Cuts::wings`], or into the cuts across its axis.
    index: usize,
}

impl Kept {
    fn end(self, cuts: &Cuts) -> End<'_> {
        let section = if self.place.wing.is_some() {
            &cuts.wings[self.index].section
        } else {
            &cuts.across[self.place.axis.index()][self.index]
        };
        End {
            place: self.place,
            section,
        }
    }

    /// The ends of every source, the shortest line first.
    fn all(studies: &[Study]) -> Vec<Kept> {
        let mut out = Vec::new();
        for (source, study) in studies.iter().enumerate() {
            for across in &study.cuts.across {
                for (index, section) in across.iter().enumerate() {
                    for side in [Side::Low, Side::High] {
                        if section.axis != Axis::Z || side == Side::High {
                            out.push(Kept {
                                long: section.long,
                                source,
                                place: Place::whole(section.axis, section.at, side),
                                index,
                            });
                        }
                    }
                }
            }
            for (index, wing) in study.cuts.wings.iter().enumerate() {
                out.push(Kept {
                    long: wing.section.long,
                    source,
                    place: wing.place,
                    index,
                });
            }
        }
        // Equal ones stay in the order they were found.
        out.sort_by(|a, b| a.long.total_cmp(&b.long));
        out
    }
}

/// Whether two joints may be the two sides of one.
fn fits(here: &Joint, there: &Joint) -> bool {
    let turned = here.kind == JointKind::Storey
        && here.kind == there.kind
        && here.out[2] * there.out[2] < 0.0
        && (0..2).all(|k| (here.size[k] - there.size[1 - k]).abs() <= JOINT);
    here.fits(there, JOINT) || turned
}

/// Whether two ends may be cut the same once one is turned, and lie on the
/// same side of the cut then.
fn like(here: &End, there: &End, turn: &Transform) -> bool {
    let along = turn.vector(there.place.axis.unit())[here.place.axis.index()];
    if along * here.place.way() * there.place.way() < 0.5 {
        return false;
    }
    let (a, b) = (here.section, there.section);
    let side = |s: &Section, k: usize| s.high[k] - s.low[k];
    let swapped = a.axis == Axis::Z && turn.turn[0] == 0.0;
    a.long > 0.0
        && (0..2).all(|k| {
            let other = if swapped { 1 - k } else { k };
            (side(a, k) - side(b, other)).abs() <= 0.02
        })
}

/// Where a building can be mirrored: cuts that nearly nothing leans into,
/// each side kept in turn, and neither side next to nothing.
pub(crate) fn mirrors(cuts: &[Vec<Section>; 3]) -> Vec<Way> {
    let mut out = Vec::new();
    for cuts in &cuts[..2] {
        let (Some(first), Some(last)) = (cuts.first(), cuts.last()) else {
            continue;
        };
        let long = last.at - first.at;
        for c in cuts {
            let share = (c.at - first.at) / long.max(1e-6);
            if !(0.3..=0.7).contains(&share) || c.creased() > CREASED {
                continue;
            }
            out.extend([Side::Low, Side::High].map(|keep| Way {
                step: Step::Mirror {
                    axis: c.axis,
                    at: c.at,
                    keep,
                },
                texture: 0.0,
                plain: false,
            }));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{BAY, comb, hall, source};

    fn halls() -> Styled {
        let sources = vec![source("hall-1", hall(3)), source("hall-2", hall(5))];
        Styled::new(sources, vec![Material::new("stone_wall", false)])
    }

    fn many(styled: &Styled, wish: &Wish) -> Vec<Made> {
        (0..60)
            .filter_map(|seed| styled.attempt(seed, wish).ok())
            .collect()
    }

    #[test]
    fn every_building_made_is_closed_and_new() {
        let styled = halls();
        let made = many(&styled, &Wish::default());
        assert!(made.len() > 10, "{}", made.len());
        for m in &made {
            assert!(m.seams.iter().all(|s| s.open <= CLOSED), "{:?}", m.steps);
            assert_eq!((m.judged.holes, m.judged.hanging), (0.0, 0.0));
            assert!(!styled.is_known(&m.mass));
            // Nothing is made up: all of it is stone of a hall.
            assert!(m.mass.skins.iter().all(|s| s.material == 0));
        }
    }

    #[test]
    fn each_structure_has_its_turn_and_its_parts_share_it() {
        let named = ["hall-1", "hall-2-1", "hall-2-2", "hall-2-1-shut", "hall-3"];
        let sources: Vec<Source> = named.iter().map(|n| source(n, hall(3))).collect();
        let styled = Styled::new(sources, vec![Material::new("stone_wall", false)]);
        let mut begun: BTreeMap<&str, usize> = BTreeMap::new();
        for seed in 0..300 {
            let base = styled.begins(Class::Building, seed).unwrap();
            assert_eq!(styled.begins(Class::Building, seed), Some(base));
            *begun.entry(named[base]).or_default() += 1;
        }
        assert_eq!((begun["hall-1"], begun["hall-3"]), (100, 100));
        assert!(begun.len() == 5 && begun["hall-2-1-shut"] > 10, "{begun:?}");
        assert_eq!(styled.begins(Class::Spire, 1), None);
    }

    /// A hall, with a porch 2.4 deep to walk into at one end if it is `open`.
    fn porched(bays: usize, open: bool) -> Mass {
        let mut m = hall(bays);
        // The end wall at x 0.
        m.skins.retain(|s| s.points().iter().any(|p| p[0] != 0.0));
        let mut end = |x: f32, y: [f32; 2], z: [f32; 2]| {
            let ([a, b], [c, d]) = (y, z);
            crate::fixtures::quad(&mut m, [[x, b, c], [x, a, c], [x, a, d], [x, b, d]]);
        };
        if !open {
            end(0.0, [0.0, 6.0], [0.0, 3.0]);
            return m;
        }
        end(0.0, [0.0, 2.0], [0.0, 3.0]);
        end(0.0, [4.0, 6.0], [0.0, 3.0]);
        end(0.0, [2.0, 4.0], [2.0, 3.0]);
        end(2.4, [2.0, 4.0], [0.0, 2.0]);
        // Its two sides and its ceiling, seen from in it.
        let (a, b, x, h) = (2.0, 4.0, 2.4, 2.0);
        for p in [
            [[x, a, 0.0], [0.0, a, 0.0], [0.0, a, h], [x, a, h]],
            [[0.0, b, 0.0], [x, b, 0.0], [x, b, h], [0.0, b, h]],
            [[0.0, b, h], [x, b, h], [x, a, h], [0.0, a, h]],
        ] {
            crate::fixtures::quad(&mut m, p);
        }
        m
    }

    #[test]
    fn a_building_has_a_way_in_where_its_style_has_one() {
        let stone = || vec![Material::new("stone_wall", false)];
        let shut = Styled::new(vec![source("hall-1", porched(4, false))], stone());
        assert!(!shut.wants_a_front());
        assert!(!many(&shut, &Wish::default()).is_empty());

        let sources = vec![
            source("hall-1", porched(4, true)),
            source("hall-2", porched(5, false)),
        ];
        let styled = Styled::new(sources, stone());
        let judged = styled.studies[0].judged;
        assert!(judged.is_entered(), "{judged:?}");
        // The walls of a hall are flat but for its pilasters.
        assert_eq!(styled.wants_a_front(), judged.has_front());
        let styled = Styled {
            fronted: true,
            ..styled
        };
        let tried = (0..80).map(|seed| styled.attempt(seed, &Wish::default()));
        let (mut refused, mut kept) = (0, 0);
        for t in tried {
            match t {
                Ok(m) => {
                    kept += 1;
                    assert!(m.judged.has_front(), "{:?}", m.judged);
                }
                Err(miss) => refused += usize::from(matches!(miss, Miss::Shut | Miss::Flat)),
            }
        }
        assert!(refused > 0, "{kept} kept");
    }

    #[test]
    fn a_seed_always_gives_the_same_building_and_its_file_gives_it_again() {
        let styled = halls();
        let made = many(&styled, &Wish::default());
        let one = &made[0];
        assert_eq!(styled.attempt(one.seed, &Wish::default()).as_ref(), Ok(one));
        let form = styled.form(one, "invented");
        let again = Form::parse(&form.to_yaml().unwrap()).unwrap();
        assert_eq!(again, form);
        let (mass, seams) = styled.build(&again).unwrap();
        assert_eq!((&mass, &seams), (&one.mass, &one.seams));
    }

    #[test]
    fn one_that_goes_on_from_another_begins_with_its_steps() {
        let styled = halls();
        let wish = Wish::default();
        let one = &many(&styled, &wish)[0];
        let more: Vec<Made> = (0..40)
            .filter_map(|seed| styled.attempt_from(seed, &wish, one.base, &one.steps).ok())
            .collect();
        assert!(!more.is_empty());
        for m in more {
            assert_eq!(m.base, one.base);
            assert!(m.steps.len() > one.steps.len() && m.steps.starts_with(&one.steps));
        }
    }

    #[test]
    fn what_is_asked_for_comes_first() {
        let styled = halls();
        let first = |long: Option<f32>| {
            let wish = Wish {
                long,
                ..Wish::default()
            };
            let best = styled.best(many(&styled, &wish), 4);
            assert!(!best.is_empty() && best.len() <= 4);
            assert!(best.windows(2).all(|w| w[0].score <= w[1].score));
            best[0].judged.size[0].max(best[0].judged.size[1])
        };
        // The seeds make the same buildings whatever is asked. Its length is
        // weighed with how like the style each is, so the first is nearer to
        // what is asked than it would be, and not always the nearest.
        let free = first(None);
        for long in [8.0, 20.0] {
            let asked = first(Some(long));
            assert!(
                (asked - long).abs() <= (free - long).abs(),
                "{asked}, {free}"
            );
        }
        assert!(first(Some(8.0)) < first(Some(20.0)));
    }

    #[test]
    fn another_structures_end_is_found_where_the_cuts_match() {
        let styled = halls();
        let mut luck = Luck::new(3);
        let mut sides = ends(&styled.studies[0].cuts);
        sides.retain(|e| e.place.axis != Axis::Z);
        let ways = styled.joins(&mut luck, sides, 0, Some(0));
        assert!(!ways.is_empty());
        for way in ways {
            let (_, seams) = apply(&styled.sources[0].mass, &way.step, &styled.sources).unwrap();
            assert!(seams[0].open <= CLOSED, "{:?}", way.step);
        }
    }

    #[test]
    fn ends_laid_one_by_one_are_those_laid_at_once() {
        let styled = halls();
        let sides = || {
            let mut sides = ends(&styled.studies[0].cuts);
            sides.retain(|e| e.place.axis != Axis::Z);
            sides
        };
        let steps = |ways: Vec<Way>| ways.into_iter().map(|w| w.step).collect::<Vec<_>>();
        for seed in 0..8 {
            let (mut luck, mut other) = (Luck::new(seed), Luck::new(seed));
            let all = steps(styled.joins(&mut luck, sides(), 0, Some(0)));
            assert!(!all.is_empty() && all.len() <= FOUND);
            let may = |_: &Place, _: usize, _: &Place| true;
            let mut ways = styled.joins_one_by_one(&mut other, sides(), 0, Some(0), &may);
            // What is drawn next is the same, however many were asked for.
            assert_eq!(luck.below(1000), other.below(1000));
            let first = ways.next().map(|w| w.step);
            assert_eq!(first.as_ref(), all.first());
            assert_eq!(steps(ways.collect()), all[1..]);
        }
    }

    #[test]
    fn another_levels_end_goes_on_only_in_the_same_materials() {
        let materials = ["stone_wall", "metal_trim"].map(|n| Material::new(n, false));
        let of = |level: &str, trim: bool| {
            let mut other = hall(5);
            for s in &mut other.skins {
                // The pilasters' fronts and the wall between them.
                let is_front = s.points().iter().all(|p| p[1] <= 0.0);
                s.material = u16::from(trim && is_front && s.points()[0][2] == 0.0);
            }
            let sources = vec![
                source("hall-1", hall(3)),
                Source {
                    levels: vec![level.into()],
                    ..source("hall-2", other)
                },
            ];
            let styled = Styled::new(sources, materials.to_vec());
            let mut sides = ends(&styled.studies[0].cuts);
            sides.retain(|e| e.place.axis != Axis::Z);
            let ways = styled.joins(&mut Luck::new(3), sides, 0, Some(0));
            let theirs = |w: &&Way| matches!(&w.step, Step::Join { with, .. } if with == "hall-2");
            ways.iter().filter(theirs).count()
        };
        assert!(of("elsewhere", false) > 0);
        assert_eq!(of("elsewhere", true), 0);
    }

    #[test]
    fn the_best_are_never_the_same_twice() {
        let styled = halls();
        let made = many(&styled, &Wish::default());
        let twice: Vec<Made> = made.iter().chain(&made).cloned().collect();
        let best = styled.best(twice, 12);
        assert!(best.len() > 1 && best.windows(2).all(|w| w[0].score <= w[1].score));
        for (i, a) in best.iter().enumerate() {
            for b in &best[i + 1..] {
                let long = |m: &Made| m.judged.size[0].max(m.judged.size[1]);
                assert!((long(a) - long(b)).abs() > 0.1 || a.mass.area() != b.mass.area());
            }
        }
    }

    #[test]
    fn the_best_are_few_of_each_structure_and_never_near_twins() {
        let styled = halls();
        let made = many(&styled, &Wish::default());
        let all = made.len();
        let picked = styled.pick(made, 12);
        let count = picked.best.len();
        // Two halls: no more than two begin as each, and it says how many
        // of the others were left out for what.
        assert!((1..=2 * EACH).contains(&count), "{count}");
        assert_eq!(count + picked.twins + picked.over, all);
        let left = picked.left.values().flatten().sum::<usize>();
        assert_eq!(left, picked.twins + picked.over);
        for (i, a) in picked.best.iter().enumerate() {
            let shape = Shape::new(&a.mass);
            for b in &picked.best[i + 1..] {
                // Which of the two is laid over the other changes it a hair.
                assert!(shape.off(&Shape::new(&b.mass)).0 >= 0.8 * TWINS);
            }
            assert!(shape.off(&Shape::new(&styled.sources[a.base].mass)).0 >= OWN);
        }
    }

    #[test]
    fn those_that_join_different_structures_have_the_first_turn() {
        let styled = halls();
        let made = many(&styled, &Wish::default());
        assert!(made.iter().any(|m| styled.is_joined(m)));
        assert!(made.iter().any(|m| !styled.is_joined(m)));
        let picked = styled.pick(made, 1).best;
        assert!(styled.is_joined(&picked[0]), "{:?}", picked[0].steps);
    }

    #[test]
    fn a_part_is_of_the_structure_it_is_part_of() {
        for (key, whole) in [
            ("ring-1", "ring-1"),
            ("ring-1-3-2", "ring-1"),
            ("05a-ring-4-1", "05a-ring-4"),
            ("ring", "ring"),
        ] {
            assert_eq!(family(key), whole);
        }
    }

    #[test]
    fn a_post_seen_from_afar_is_never_begun_from_nor_joined_on() {
        // A box 60 long of twelve triangles.
        let mut post = hall(3);
        for s in &mut post.skins {
            for c in &mut s.corners {
                c.position = c.position.map(|x| 20.0 * x);
            }
        }
        let sources = vec![source("hall-1", hall(3)), source("post-1", post)];
        let styled = Styled::new(sources, vec![Material::new("stone_wall", false)]);
        assert_eq!(styled.class(0), Ok(Class::Building));
        assert!(styled.class(1).is_err() && styled.weight(1) == 0.0);
        // Nor does it say how a building of the style looks.
        assert_eq!(styled.band.own.len(), 1);
        for m in many(&styled, &Wish::default()) {
            assert_eq!(styled.used(&m), [0]);
        }
        let none = styled.attempt_of(Class::Spire, 1, &Wish::default());
        assert_eq!(none, Err(Miss::NoStep));
    }

    #[test]
    fn one_wing_is_changed_and_the_file_says_which() {
        let sources = vec![source("comb-1", comb())];
        let styled = Styled::new(sources, vec![Material::new("stone_wall", false)]);
        assert!(
            styled.studies[0]
                .chunks
                .iter()
                .any(|c| c.cut.wing.is_some())
        );
        // Too plain to be tried by itself, and still changed when it is asked for.
        assert_eq!(styled.attempt(1, &Wish::default()), Err(Miss::NoStep));
        let made: Vec<Made> = (0..60)
            .filter_map(|seed| styled.attempt_from(seed, &Wish::default(), 0, &[]).ok())
            .collect();
        let of_wing = |m: &&Made| {
            let is_wing = |s: &Step| match s {
                Step::Repeat { cut, .. } | Step::Drop { cut, .. } | Step::Join { cut, .. } => {
                    cut.wing.is_some()
                }
                _ => false,
            };
            m.steps.iter().any(is_wing)
        };
        let one = made.iter().find(of_wing).unwrap();
        let text = styled.form(one, "invented").to_yaml().unwrap();
        assert!(text.contains("wing:"), "{text}");
        let (mass, _) = styled.build(&Form::parse(&text).unwrap()).unwrap();
        assert_eq!(mass, one.mass);
    }

    #[test]
    fn a_structure_open_at_a_joint_is_closed_by_another() {
        // A hall without its far end, there open at a joint.
        let end = 2.0 * BAY;
        let mut mass = hall(2);
        mass.skins
            .retain(|s| s.points().iter().any(|p| p[0] < end - 1e-3));
        let p = [
            [end, -0.3, 0.0],
            [end, -0.3, 3.0],
            [end, 6.0, 3.0],
            [end, 6.0, 0.0],
        ];
        mass.open = vec![[p[0], p[1]], [p[1], p[2]], [p[2], p[3]]];
        let mut half = source("half-1", mass);
        let joint = structure_pack::joint::of(&half.mass.open, [1.0, 0.0, 0.0]).unwrap();
        half.joints = vec![joint];
        let styled = Styled::new(vec![half], vec![Material::new("stone_wall", false)]);
        assert!(styled.studies[0].judged.holes > 10.0);

        let joints = &styled.sources[0].joints;
        let ways = styled.attached(joints, 0);
        assert!(!ways.is_empty());
        let (whole, seams) =
            apply(&styled.sources[0].mass, &ways[0].step, &styled.sources).unwrap();
        assert!(seams[0].open <= CLOSED && whole.open.is_empty());
        assert!(styled.left_open(joints, &ways[0].step, &whole).is_empty());
        for m in many(&styled, &Wish::default()) {
            assert_eq!(m.judged.holes, 0.0, "{:?}", m.steps);
        }
    }
}
