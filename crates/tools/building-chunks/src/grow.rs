//! Many buildings tried from a style's own structures, and the best kept.
//!
//! Each begins as a real one and takes a few steps a seed decides: a bay or
//! a storey more or less, a wing mirrored, an end, a tower or a top of
//! another structure that is cut the same. It is then measured as the
//! game's own are, thrown away when anything is wrong with it, and kept
//! when it holds its own among them.

use std::borrow::Cow;

use building_kit::Material;
use building_kit::geom::{QUARTERS, Transform, Vec2, length};
use building_kit::plan::{OUTSIDE, Plan};
use serde::Serialize;

use crate::Result;
use crate::chunk::{Chunk, chunks};
use crate::form::Form;
use crate::judge::{Band, Judged, judge};
use crate::luck::Luck;
use crate::mass::{Axis, Mass, Side};
use crate::section::{CLOSED, Section, sections};
use crate::source::Source;
use crate::step::{Seam, Step, apply, placed};

/// How likely one, two, three or four steps are.
const STEPS: [f32; 4] = [3.0, 4.0, 2.0, 1.0];
/// The least a building measures each way, and how much larger than the
/// style's largest it may be.
const LEAST: f32 = 3.0;
const LARGER: f32 = 1.6;
/// The most triangles: a level's collision numbers its faces in 15 bits.
const FACES: usize = 0x7fff;
/// A mirror image may meet what it mirrors in creases along this share.
const CREASED: f32 = 0.08;
/// The share of a cut whose material may change where structures join.
const CHANGES: f32 = 0.2;
/// Cuts looked at for one step, and how many ways on are found among them.
const LOOKED: usize = 80;
const FOUND: usize = 12;
/// The most cuts compared line by line for one step.
const COMPARED: usize = 200;
/// The foot of a base may run this far down before it is a poor one, and a
/// poor one is begun from this often.
const BURIED: f32 = 1.5;
const POOR: f32 = 0.25;
/// Two buildings are the same when they are this near in area, as a share,
/// and in every side, in units.
const AREA: f32 = 0.03;
const SIDE: f32 = 0.4;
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
        let ways = self.openings.unwrap_or(0).saturating_sub(judged.openings);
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
    /// Too large or too small.
    Size,
    /// The game has it already.
    Same,
    /// A hole, a foot in the air, or a wall with no body.
    Wrong,
}

impl Miss {
    pub fn says(self) -> &'static str {
        match self {
            Miss::NoStep => "no cut comes back or matches another",
            Miss::Open => "a seam did not close",
            Miss::Size => "too large or too small",
            Miss::Same => "just like one of the game's",
            Miss::Wrong => "a hole, a foot in the air or a wall with no body",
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

/// A step that may be taken, and what counts against it.
#[derive(Clone, Debug)]
struct Way {
    step: Step,
    texture: f32,
    plain: bool,
}

/// A structure's cuts across each axis, what comes back in them, and its
/// numbers. Each is worked out on its own, so a caller may do many at once.
#[derive(Clone, Debug)]
pub struct Study {
    pub cuts: [Vec<Section>; 3],
    pub chunks: Vec<Chunk>,
    pub judged: Judged,
}

impl Study {
    pub fn new(source: &Source, materials: &[Material]) -> Study {
        let cuts = cuts(&source.mass);
        Study {
            chunks: all_chunks(&cuts),
            judged: judge(&source.mass, materials),
            cuts,
        }
    }
}

fn all_chunks(cuts: &[Vec<Section>; 3]) -> Vec<Chunk> {
    cuts.iter().flat_map(|c| chunks(c)).collect()
}

/// A style's structures, cut and measured.
#[derive(Clone, Debug)]
pub struct Styled {
    pub sources: Vec<Source>,
    pub materials: Vec<Material>,
    /// By source.
    pub studies: Vec<Study>,
    pub band: Band,
    /// How often each is begun from.
    weights: Vec<f32>,
    areas: Vec<f32>,
    largest: [f32; 2],
}

/// The cuts of a building across each axis.
pub fn cuts(mass: &Mass) -> [Vec<Section>; 3] {
    Axis::ALL.map(|axis| sections(mass, axis))
}

impl Styled {
    pub fn new(sources: Vec<Source>, materials: Vec<Material>) -> Styled {
        let studies = sources.iter().map(|s| Study::new(s, &materials)).collect();
        Styled::studied(sources, materials, studies)
    }

    /// With each source studied already.
    pub fn studied(sources: Vec<Source>, materials: Vec<Material>, studies: Vec<Study>) -> Styled {
        let judged: Vec<Judged> = studies.iter().map(|s| s.judged).collect();
        let sound = |i: &usize| {
            let j = &judged[*i];
            !sources[*i].backdrop && j.holes == 0.0 && j.hanging == 0.0
        };
        let mut own: Vec<usize> = (0..sources.len()).filter(sound).collect();
        if own.is_empty() {
            own = (0..sources.len()).collect();
        }
        let band = Band::new(&own.iter().map(|i| judged[*i]).collect::<Vec<_>>());
        let weight = |(i, s): (usize, &Source)| {
            if s.backdrop {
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
        Styled {
            weights: sources.iter().enumerate().map(weight).collect(),
            areas: sources.iter().map(|s| s.mass.area()).collect(),
            largest: [side(0), side(1)],
            band,
            studies,
            sources,
            materials,
        }
    }

    /// Whether a structure is begun from as often as any.
    pub fn is_good(&self, source: usize) -> bool {
        self.weights[source] >= 1.0
    }

    /// One building a seed decides, or why it came to nothing.
    pub fn attempt(&self, seed: u64, wish: &Wish) -> std::result::Result<Made, Miss> {
        let mut luck = Luck::new(seed);
        let base = luck.weighed(&self.weights).ok_or(Miss::NoStep)?;
        let count = 1 + luck.weighed(&STEPS).unwrap_or(0);
        let mut mass = self.sources[base].mass.clone();
        let (mut steps, mut seams) = (Vec::new(), Vec::new());
        let (mut texture, mut plain) = (0.0, 0);
        let mut miss = Miss::NoStep;
        for _ in 0..count {
            let (cuts, chunks) = if steps.is_empty() {
                let study = &self.studies[base];
                (Cow::Borrowed(&study.cuts), Cow::Borrowed(&study.chunks))
            } else {
                let cuts = cuts(&mass);
                let chunks = all_chunks(&cuts);
                (Cow::Owned(cuts), Cow::Owned(chunks))
            };
            let Some(way) = self.way(&mut luck, &cuts, &chunks, steps.is_empty().then_some(base))
            else {
                continue;
            };
            let Ok((next, made)) = apply(&mass, &way.step, &self.sources) else {
                continue;
            };
            if made.iter().any(|s| s.open > CLOSED) {
                miss = Miss::Open;
                continue;
            }
            if !self.fits(&next) {
                miss = Miss::Size;
                continue;
            }
            mass = next;
            seams.extend(made);
            texture += way.texture;
            plain += usize::from(way.plain);
            steps.push(way.step);
        }
        if steps.is_empty() {
            return Err(miss);
        }
        if self.is_known(&mass) {
            return Err(Miss::Same);
        }
        let judged = judge(&mass, &self.materials);
        if judged.wrong(&self.band).is_some() {
            return Err(Miss::Wrong);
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

    fn fits(&self, mass: &Mass) -> bool {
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

    /// One step on from a building with these cuts. `whole` is the source it
    /// still is.
    fn way(
        &self,
        luck: &mut Luck,
        cuts: &[Vec<Section>; 3],
        found: &[Chunk],
        whole: Option<usize>,
    ) -> Option<Way> {
        let repeat = |c: &Chunk, times: u32| Way {
            step: Step::Repeat {
                axis: c.axis,
                from: c.from,
                to: c.to,
                times,
            },
            texture: c.texture,
            plain: c.plain,
        };
        let drop = |c: &Chunk| Way {
            step: Step::Drop {
                axis: c.axis,
                from: c.from,
                to: c.to,
            },
            texture: c.texture,
            plain: false,
        };
        let twice = 1 + luck.below(2) as u32;
        let of = |plain: bool, upright: bool| {
            let kind = move |c: &&Chunk| c.plain == plain && (c.axis == Axis::Z) == upright;
            found.iter().filter(kind)
        };
        let bays: Vec<Way> = of(false, false).map(|c| repeat(c, twice)).collect();
        let storeys: Vec<Way> = of(false, true).map(|c| repeat(c, 1)).collect();
        let longer: Vec<Way> = of(true, false)
            .chain(of(true, true))
            .map(|c| repeat(c, 1))
            .collect();
        let shorter: Vec<Way> = of(false, false).chain(of(false, true)).map(drop).collect();
        let mirrors = mirrors(cuts);
        let ends = self.joins(luck, &[&cuts[0], &cuts[1]], whole);
        let tops = self.joins(luck, &[&cuts[2]], whole);
        let mut kinds = [
            (3.0, bays),
            (3.0, storeys),
            (0.5, longer),
            (1.5, shorter),
            (1.5, mirrors),
            (4.0, ends),
            (4.0, tops),
        ];
        let weights = kinds
            .each_ref()
            .map(|(w, ways)| if ways.is_empty() { 0.0 } else { *w });
        let (_, ways) = &mut kinds[luck.weighed(&weights)?];
        Some(ways.swap_remove(luck.below(ways.len())))
    }

    /// Ends and tops of the style's structures that are cut the same as one
    /// of `cuts`.
    fn joins(&self, luck: &mut Luck, cuts: &[&Vec<Section>], whole: Option<usize>) -> Vec<Way> {
        let all: Vec<&Section> = cuts.iter().flat_map(|c| c.iter()).collect();
        let mut pairs: Vec<(&Section, usize, Transform, &Section)> = Vec::new();
        for here in luck.some(all, LOOKED) {
            for (s, study) in self.studies.iter().enumerate() {
                if self.sources[s].backdrop {
                    continue;
                }
                for turn in turns() {
                    // Which of its axes ends up along this one's.
                    let odd = turn.turn[0] == 0.0;
                    let from = match (here.axis, odd) {
                        (Axis::X, false) | (Axis::Y, true) => 0,
                        (Axis::Y, false) | (Axis::X, true) => 1,
                        (Axis::Z, _) => 2,
                    };
                    for there in &study.cuts[from] {
                        if like(here, there, odd) {
                            pairs.push((here, s, turn, there));
                        }
                    }
                }
            }
        }
        let mut out = Vec::new();
        for (here, s, turn, there) in luck.some(pairs, COMPARED) {
            let laid = there.moved(&turn);
            let mut by: Vec2 = [here.low[0] - laid.low[0], here.low[1] - laid.low[1]];
            if here.axis != Axis::Z {
                // Both stand on the ground.
                if by[1].abs() > 0.02 {
                    continue;
                }
                by[1] = 0.0;
            }
            let Some(meeting) = here.meets(&laid, by) else {
                continue;
            };
            let moved = placed(&turn, here.axis, here.at - laid.at, by);
            let itself = whole == Some(s) && turn == Transform::default();
            if meeting.material > CHANGES || (itself && length(moved.offset) < SIDE) {
                continue;
            }
            let keep = if luck.below(2) == 0 || here.axis == Axis::Z {
                Side::Low
            } else {
                Side::High
            };
            out.push(Way {
                step: Step::Join {
                    axis: here.axis,
                    at: here.at,
                    keep,
                    with: self.sources[s].key.clone(),
                    moved,
                },
                texture: meeting.texture + meeting.material,
                plain: false,
            });
            if out.len() == FOUND {
                break;
            }
        }
        out
    }

    /// The best `count` of what was tried, no two alike, spread over the
    /// structures they began as.
    pub fn best(&self, mut made: Vec<Made>, count: usize) -> Vec<Made> {
        made.sort_by(|a, b| a.score.total_cmp(&b.score).then(a.seed.cmp(&b.seed)));
        let bases = (0..self.sources.len())
            .filter(|i| made.iter().any(|m| m.base == *i))
            .count();
        let each = count.div_ceil(bases.max(1)).max(1);
        let mut out: Vec<Made> = Vec::new();
        // First a fair share of each base, then whatever is best.
        for most in [each, count] {
            let mut left = Vec::new();
            for m in made {
                let same = |o: &Made| {
                    let near = |k: usize| (o.judged.size[k] - m.judged.size[k]).abs() <= 1.0;
                    let area = o.mass.area();
                    o.base == m.base
                        && (0..3).all(near)
                        && (area - m.mass.area()).abs() <= 0.08 * area
                };
                if out.iter().any(same) {
                    continue;
                }
                let of = out.iter().filter(|o| o.base == m.base).count();
                if out.len() < count && of < most {
                    out.push(m);
                } else {
                    left.push(m);
                }
            }
            made = left;
        }
        out.sort_by(|a, b| a.score.total_cmp(&b.score).then(a.seed.cmp(&b.seed)));
        out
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

/// Quarter turns, as they are and mirrored.
fn turns() -> impl Iterator<Item = Transform> {
    [false, true].into_iter().flat_map(|mirror| {
        QUARTERS.into_iter().map(move |turn| Transform {
            mirror,
            turn,
            offset: [0.0; 3],
        })
    })
}

/// Whether two cuts may be the same once one is turned.
fn like(here: &Section, there: &Section, odd: bool) -> bool {
    let side = |s: &Section, k: usize| s.high[k] - s.low[k];
    let swapped = here.axis == Axis::Z && odd;
    here.long > 0.0
        && (here.long - there.long).abs() <= 0.2
        && (0..2).all(|k| {
            let other = if swapped { 1 - k } else { k };
            (side(here, k) - side(there, other)).abs() <= 0.02
        })
}

/// Where a building can be mirrored: cuts that nearly nothing leans into,
/// each side kept in turn, and neither side next to nothing.
fn mirrors(cuts: &[Vec<Section>; 3]) -> Vec<Way> {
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
    use crate::fixtures::{hall, source};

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
    fn what_is_asked_for_comes_first() {
        let styled = halls();
        let wish = Wish {
            long: Some(20.0),
            ..Wish::default()
        };
        let best = styled.best(many(&styled, &wish), 4);
        assert!(!best.is_empty() && best.len() <= 4);
        assert!(best.windows(2).all(|w| w[0].score <= w[1].score));
        let long = |m: &Made| m.judged.size[0].max(m.judged.size[1]);
        assert!((long(&best[0]) - 20.0).abs() < 4.0, "{}", long(&best[0]));
    }

    #[test]
    fn another_structures_end_is_found_where_the_cuts_match() {
        let styled = halls();
        let mut luck = Luck::new(3);
        let cuts = &styled.studies[0].cuts;
        let ways = styled.joins(&mut luck, &[&cuts[0], &cuts[1]], Some(0));
        assert!(!ways.is_empty());
        for way in ways {
            let (_, seams) = apply(&styled.sources[0].mass, &way.step, &styled.sources).unwrap();
            assert!(seams[0].open <= CLOSED, "{:?}", way.step);
        }
    }
}
