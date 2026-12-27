//! A building in a person's hand: what of it can be pulled longer or
//! shorter, what else fits at its ends, and what is wrong with it, in words.
//! Every change is a [`Step`], so it goes in the building's own file.

use building_kit::geom::{Vec2, Vec3};
use serde::Serialize;
use structure_pack::Joint;

use crate::chunk::Chunk;
use crate::form::Form;
use crate::grow::{End, FACES, Styled, Way, ends, mirrors};
use crate::judge::{APART, Judged, judge};
use crate::luck::Luck;
use crate::mass::{Axis, Mass, Side};
use crate::section::CLOSED;
use crate::step::{Seam, Step, apply};
use crate::wing::{Cuts, Place};
use crate::{Error, METRES, Result, chunks};

/// Wings whose cuts lie this near each other, across the wing, are one.
const WING: f32 = 1.5;
/// The most wings that get a handle, the ones with the most in them first.
const WINGS: usize = 8;
/// A stretch shorter than this comes last: it is a course of trim.
const SHORT: f32 = 1.0;
/// A texture that jumps on more of a seam than this comes last.
const JUMPS: f32 = 0.1;
/// How many stretches are tried for a handle before it is said not to pull.
const TRIED: usize = 3;
/// Stretches whose lengths are this near are as long as each other.
const AS_LONG: f32 = 0.02;
/// Nearer the middle than this is on it.
const ZERO: f32 = 1e-5;
/// Two that fit are alike when their sides, in units, and their area, as a
/// share, are this near.
const ALIKE: f32 = 0.05;

/// A building being worked on.
#[derive(Clone, Debug)]
pub struct Held {
    /// Into [`Styled::sources`].
    pub base: usize,
    pub steps: Vec<Step>,
    pub mass: Mass,
    /// Where each step put two cuts together, as it stood then.
    pub seams: Vec<Seam>,
    /// Still open, until another structure stands there.
    pub joints: Vec<Joint>,
    pub judged: Judged,
    pub(crate) cuts: Cuts,
    pub(crate) chunks: Vec<Chunk>,
}

/// What a handle pulls.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Pulls {
    Bay,
    Storey,
    /// Plain wall.
    Stretch,
    /// Nothing, but something else may fit there.
    Nothing,
    /// It is open there, and another structure can close it.
    Joint,
}

/// A place on a building that can be pulled, or changed for another.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Handle {
    /// `x-low`, `up`, `wing-2`, `joint-1`: the same as long as the building
    /// is.
    pub id: String,
    pub pulls: Pulls,
    pub axis: Axis,
    pub side: Side,
    pub wing: Option<Vec2>,
    /// On the outside of the building, in its own space.
    pub at: Vec3,
    /// Away from the building.
    pub out: Vec3,
    /// How far one more or one less moves it, in units.
    pub notch: f32,
    pub adds: bool,
    pub drops: bool,
}

/// One thing that is looked at, in words.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Check {
    pub name: &'static str,
    pub ok: bool,
    pub says: String,
}

/// Something else that fits at a handle.
#[derive(Clone, Debug)]
pub struct Fit {
    pub step: Step,
    pub held: Held,
}

/// Across a wing that reaches along `axis`: what tells it from another.
fn across(axis: Axis, p: Vec2) -> Vec2 {
    match axis {
        Axis::X => [p[1], 0.0],
        Axis::Y => [p[0], 0.0],
        Axis::Z => p,
    }
}

fn is_one_wing(axis: Axis, a: Option<Vec2>, b: Option<Vec2>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => {
            let (a, b) = (across(axis, a), across(axis, b));
            (0..2).all(|k| (a[k] - b[k]).abs() <= WING)
        }
        _ => false,
    }
}

/// The step that makes a stretch of a building `times` longer, or leaves it
/// out.
fn pulled(c: &Chunk, times: i32) -> Step {
    if times > 0 {
        Step::Repeat {
            cut: c.cut,
            to: c.to,
            times: times.unsigned_abs(),
        }
    } else {
        Step::Drop {
            cut: c.cut,
            to: c.to,
        }
    }
}

impl Held {
    /// What can be pulled at one end, the best first.
    fn stretches(&self, axis: Axis, side: Side, wing: Option<Vec2>) -> Vec<Chunk> {
        let turned = |c: &Chunk| {
            // A stretch right across is kept as it lies towards the high
            // end. Pulled at the low one, its other cut stays where it is.
            if c.cut.wing.is_none() && side == Side::Low {
                Chunk {
                    cut: Place::whole(axis, c.to, Side::Low),
                    to: c.cut.at,
                    ..*c
                }
            } else {
                *c
            }
        };
        let own = |c: &&Chunk| {
            c.cut.axis == axis
                && is_one_wing(axis, c.cut.wing, wing)
                && (wing.is_none() || c.cut.side == side)
        };
        let mut out: Vec<Chunk> = self.chunks.iter().filter(own).map(turned).collect();
        // One whole bay first, even where its texture jumps: anything shorter
        // would set what stands on the wall at another distance.
        let jumps = |c: &Chunk| c.texture > JUMPS;
        let last = |c: &Chunk| (c.plain, c.long() < SHORT, !c.again, !c.again && jumps(c));
        let long = |c: &Chunk| (c.long() / AS_LONG).round();
        out.sort_by(|a, b| {
            let far = |c: &Chunk| -c.cut.way() * c.to;
            last(a)
                .cmp(&last(b))
                .then(long(a).total_cmp(&long(b)))
                .then(jumps(a).cmp(&jumps(b)))
                .then(far(a).total_cmp(&far(b)))
        });
        out
    }

    /// Where the outside of an end is.
    fn tip(&self, axis: Axis, side: Side, wing: Option<&Place>) -> Option<Vec3> {
        let part = wing.map(|p| self.mass.split(p, &Default::default()));
        let part = part.map(|[_, beyond]| beyond);
        let ([low, high], _) = part.as_ref().unwrap_or(&self.mass).standing()?;
        let mut at: Vec3 = std::array::from_fn(|k| 0.5 * (low[k] + high[k]));
        let k = axis.index();
        at[k] = if side == Side::Low { low[k] } else { high[k] };
        Some(at)
    }
}

impl Styled {
    fn held(&self, base: usize, steps: Vec<Step>, mass: Mass, rest: Rest) -> Held {
        let cuts = Cuts::new(&mass);
        Held {
            base,
            steps,
            judged: judge(&mass, &self.materials),
            chunks: chunks(&cuts),
            cuts,
            mass,
            seams: rest.seams,
            joints: rest.joints,
        }
    }

    /// The building that `steps` make of the structure `base`.
    pub fn hold(&self, base: usize, steps: &[Step]) -> Result<Held> {
        let source = self
            .sources
            .get(base)
            .ok_or_else(|| Error::Missing(format!("structure {base}")))?;
        let mut mass = source.mass.clone();
        let mut rest = Rest {
            seams: Vec::new(),
            joints: source.joints.clone(),
        };
        for step in steps {
            let (next, made) = apply(&mass, step, &self.sources)?;
            rest.joints = self.left_open(&rest.joints, step, &next);
            rest.seams.extend(made);
            mass = next;
        }
        Ok(self.held(base, steps.to_vec(), mass, rest))
    }

    /// The building of a file.
    pub fn hold_form(&self, form: &Form) -> Result<Held> {
        let base = self.sources.iter().position(|s| s.key == form.base);
        let base = base.ok_or_else(|| Error::Missing(form.base.clone()))?;
        self.hold(base, &form.steps)
    }

    /// Its own file.
    pub fn form_of(&self, held: &Held, style: &str) -> Form {
        Form::new(style, 0, held.base, &held.steps, &self.sources)
    }

    /// Does `step` to a building in hand, or says why it cannot be done.
    pub fn take(&self, held: &Held, step: Step) -> Result<Held> {
        let (mass, made) = apply(&held.mass, &step, &self.sources)?;
        let open = made.iter().map(|s| s.open).fold(0.0, f32::max);
        if open > CLOSED {
            return Err(Error::Open(open));
        }
        if mass.skins.len() > FACES {
            return Err(Error::Faces(mass.skins.len()));
        }
        let rest = Rest {
            joints: self.left_open(&held.joints, &step, &mass),
            seams: held.seams.iter().copied().chain(made).collect(),
        };
        let mut steps = held.steps.clone();
        steps.push(step);
        Ok(self.held(held.base, steps, mass, rest))
    }

    /// Whether `step` could be done, without looking over what comes of it.
    fn can(&self, held: &Held, step: &Step) -> bool {
        apply(&held.mass, step, &self.sources).is_ok_and(|(mass, made)| {
            made.iter().all(|s| s.open <= CLOSED)
                && mass.skins.len() <= FACES
                && mass.standing().is_some()
        })
    }

    /// Every place of a building that can be pulled or changed.
    pub fn handles(&self, held: &Held) -> Vec<Handle> {
        let mut out = Vec::new();
        let mut add = |id: String, axis: Axis, side: Side, wing: Option<Place>| {
            let on = wing.and_then(|w| w.wing);
            let Some(at) = held.tip(axis, side, wing.as_ref()) else {
                return;
            };
            let found = held.stretches(axis, side, on);
            let first = |times: i32| {
                let mut tried = found.iter().take(TRIED);
                tried.find(|c| self.can(held, &pulled(c, times)))
            };
            let (more, less) = (first(1), first(-1));
            let pulls = match more.or(less) {
                None => Pulls::Nothing,
                Some(c) if c.plain => Pulls::Stretch,
                Some(_) if axis == Axis::Z => Pulls::Storey,
                Some(_) => Pulls::Bay,
            };
            if on.is_some() && pulls == Pulls::Nothing {
                return;
            }
            let way = if side == Side::Low { -1.0 } else { 1.0 };
            let clean = |x: f32| if x.abs() < ZERO { 0.0 } else { x };
            out.push(Handle {
                id,
                pulls,
                axis,
                side,
                wing: on,
                at: at.map(clean),
                out: axis.unit().map(|x| clean(x * way)),
                notch: more.or(less).map_or(0.0, Chunk::long),
                adds: more.is_some(),
                drops: less.is_some(),
            });
        };
        for (id, axis, side) in [
            ("x-low", Axis::X, Side::Low),
            ("x-high", Axis::X, Side::High),
            ("y-low", Axis::Y, Side::Low),
            ("y-high", Axis::Y, Side::High),
            ("up", Axis::Z, Side::High),
        ] {
            add(id.into(), axis, side, None);
        }
        for (i, place) in wings(held).into_iter().enumerate() {
            add(
                format!("wing-{}", i + 1),
                place.axis,
                place.side,
                Some(place),
            );
        }
        for (i, joint) in held.joints.iter().enumerate() {
            let along = |a: &Axis| joint.out[a.index()].abs() > 0.999;
            let Some(axis) = Axis::ALL.into_iter().find(along) else {
                continue;
            };
            let low = joint.out[axis.index()] < 0.0;
            out.push(Handle {
                id: format!("joint-{}", i + 1),
                pulls: Pulls::Joint,
                axis,
                side: if low { Side::Low } else { Side::High },
                wing: None,
                at: joint.at,
                out: joint.out,
                notch: 0.0,
                adds: false,
                drops: false,
            });
        }
        out
    }

    /// The handle of that name.
    pub fn handle(&self, held: &Held, id: &str) -> Result<Handle> {
        let found = self.handles(held).into_iter().find(|h| h.id == id);
        found.ok_or_else(|| Error::NoHandle(id.into()))
    }

    /// Pulls a handle out by `notches`, or in where they are below 0.
    pub fn pull(&self, held: &Held, handle: &Handle, notches: i32) -> Result<Held> {
        let no = |notches: i32| {
            Error::NoPull(if notches > 0 {
                "longer there"
            } else {
                "shorter there"
            })
        };
        let once = |from: &Held, times: i32| {
            let mut why = None;
            for c in from
                .stretches(handle.axis, handle.side, handle.wing)
                .iter()
                .take(TRIED)
            {
                match self.take(from, pulled(c, times)) {
                    Ok(done) => return Ok(done),
                    Err(e) => why = why.or(Some(e)),
                }
            }
            Err(why.unwrap_or_else(|| no(times)))
        };
        if notches >= 0 {
            return if notches == 0 {
                Ok(held.clone())
            } else {
                once(held, notches)
            };
        }
        let mut now = once(held, -1)?;
        for _ in 1..notches.unsigned_abs() {
            now = once(&now, -1)?;
        }
        Ok(now)
    }

    /// What else fits at a handle, nearest the game's own first: another
    /// structure's end, top or wing, this one's own end mirrored, or a
    /// structure that closes a joint. `seed` says where the looking starts.
    pub fn fits(&self, held: &Held, handle: &Handle, seed: u64, count: usize) -> Vec<Fit> {
        let whole = held.steps.is_empty().then_some(held.base);
        let ways = if handle.pulls == Pulls::Joint {
            let own: Vec<Joint> = held
                .joints
                .iter()
                .filter(|j| j.at == handle.at && j.out == handle.out)
                .cloned()
                .collect();
            self.attached(&own, held.base)
        } else {
            let mut own = ends(&held.cuts);
            let k = handle.axis.index();
            // Beyond the middle: what is changed is an end of it.
            let bounds = held.mass.standing().map_or([[0.0; 3]; 2], |s| s.0);
            let middle = 0.5 * (bounds[0][k] + bounds[1][k]);
            own.retain(|e: &End| {
                let p = &e.place;
                p.axis == handle.axis
                    && p.side == handle.side
                    && is_one_wing(p.axis, p.wing, handle.wing)
                    && (p.at - middle) * p.way() >= 0.0
            });
            let mut ways = self.joins(&mut Luck::new(seed), own, held.base, whole);
            if handle.wing.is_none() && handle.axis != Axis::Z {
                let images = mirrors(&held.cuts.across).into_iter().filter(|w| {
                    matches!(&w.step, Step::Mirror { axis, keep, .. }
                        if *axis == handle.axis && *keep == handle.side.other())
                });
                ways.extend(images);
            }
            ways
        };
        self.worth(held, ways, count)
    }

    /// What comes of the ways on that leave a building no worse, no two
    /// alike, nearest the game's own first.
    pub(crate) fn worth(&self, held: &Held, ways: Vec<Way>, count: usize) -> Vec<Fit> {
        let mut out: Vec<Fit> = Vec::new();
        for way in ways {
            let Ok(done) = self.take(held, way.step.clone()) else {
                continue;
            };
            let j = &done.judged;
            // One that opens a joint of its own is no worse than what it was.
            let most = self.band.apart.max(held.judged.apart + APART);
            if j.parted(most).is_some() || j.hanging > held.judged.hanging {
                continue;
            }
            let is_like = |a: &Held| {
                let (x, y) = (a.mass.area(), done.mass.area());
                (0..3).all(|k| (a.judged.size[k] - j.size[k]).abs() <= ALIKE)
                    && (x - y).abs() <= ALIKE * x
            };
            if is_like(held) || out.iter().any(|f| is_like(&f.held)) {
                continue;
            }
            out.push(Fit {
                step: way.step,
                held: done,
            });
        }
        let off = |f: &Fit| self.band.off(&f.held.judged);
        out.sort_by(|a, b| off(a).total_cmp(&off(b)));
        out.truncate(count);
        out
    }

    /// What is looked at before a building goes in a level.
    pub fn checks(&self, held: &Held) -> Vec<Check> {
        let j = &held.judged;
        let check = |name: &'static str, wrong: Option<String>, fine: &str| Check {
            name,
            ok: wrong.is_none(),
            says: wrong.unwrap_or_else(|| fine.into()),
        };
        let long = |units: f32| format!("{:.1} m", units * METRES);
        let open = (j.holes > 0.0).then(|| {
            let at: Vec<&str> = held.joints.iter().map(|j| j.name.as_str()).collect();
            let at = if at.is_empty() {
                String::new()
            } else {
                format!(", at {}", at.join(", "))
            };
            format!("{} of edge is open{at}", long(j.holes))
        });
        let hangs = (j.hanging > 0.0)
            .then(|| format!("{} of its foot does not reach the ground", long(j.hanging)));
        let base = self.studies[held.base].judged.apart + APART;
        let backs = (j.backs > self.band.backs + 0.01).then(|| {
            let share = 100.0 * j.backs;
            format!("{share:.0}% of what shows is the back of a wall")
        });
        vec![
            check("Closed", open, "No edge is open"),
            check("Ground", hangs, "It meets level ground all round"),
            check(
                "One body",
                j.parted(self.band.apart.max(base)),
                "All of it hangs together",
            ),
            check("Walls", backs, "Every wall has a body"),
            check(
                "Stairs",
                j.missteps(&self.band),
                match (j.stairs.flights, j.stairs.ramps) {
                    (0, 0) => "It has no stairs",
                    _ => "Its stairs lead somewhere and are even",
                },
            ),
            check(
                "Triangles",
                (j.faces > FACES)
                    .then(|| format!("{} triangles, over the {FACES} a level can hold", j.faces)),
                &format!("{} of the {FACES} a level can hold", j.faces),
            ),
        ]
    }
}

/// What a building has beside its faces.
struct Rest {
    seams: Vec<Seam>,
    joints: Vec<Joint>,
}

/// The wings that can be pulled, each by the cut of it that takes the most.
fn wings(held: &Held) -> Vec<Place> {
    let mut found: Vec<(Place, usize)> = Vec::new();
    for c in held.chunks.iter().filter(|c| c.cut.wing.is_some()) {
        let had = found.iter_mut().find(|(p, _)| {
            p.axis == c.cut.axis && p.side == c.cut.side && is_one_wing(p.axis, p.wing, c.cut.wing)
        });
        match had {
            Some((place, count)) => {
                *count += 1;
                if place.way() * (c.cut.at - place.at) < 0.0 {
                    *place = c.cut;
                }
            }
            None => found.push((c.cut, 1)),
        }
    }
    // The order they were found in, among those that are as good.
    found.sort_by(|a, b| b.1.cmp(&a.1));
    found.truncate(WINGS);
    found.into_iter().map(|(p, _)| p).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{BAY, comb, hall, source};
    use building_kit::Material;

    fn styled() -> Styled {
        let sources = vec![
            source("hall-1", hall(3)),
            source("hall-2", hall(5)),
            source("comb-1", comb()),
        ];
        Styled::new(sources, vec![Material::new("stone_wall", false)])
    }

    /// Along its bays. A hall of two is deeper than it is long.
    fn long(held: &Held) -> f32 {
        held.judged.size[0]
    }

    #[test]
    fn an_end_is_pulled_out_and_in_by_whole_bays() {
        let styled = styled();
        let held = styled.hold(0, &[]).unwrap();
        for id in ["x-low", "x-high"] {
            let handle = styled.handle(&held, id).unwrap();
            assert_eq!(handle.pulls, Pulls::Bay);
            assert!((handle.notch - BAY).abs() < 1e-3, "{handle:?}");
            assert!(handle.adds && handle.drops);
            assert_eq!(handle.out[0], if id == "x-low" { -1.0 } else { 1.0 });
            assert!((handle.at[0] - 1.5 * BAY * handle.out[0]).abs() < 1e-3);
            let more = styled.pull(&held, &handle, 2).unwrap();
            assert!((long(&more) - 5.0 * BAY).abs() < 1e-3);
            let less = styled.pull(&held, &handle, -1).unwrap();
            assert!((long(&less) - 2.0 * BAY).abs() < 1e-3);
            assert_eq!(less.judged.holes, 0.0);
            // The other end stays where it is.
            let k = usize::from(id == "x-low");
            let still = |h: &Held| h.mass.bounds()[k][0];
            assert!((still(&more) - still(&held)).abs() < 1e-3, "{id}");
        }
        assert!(
            styled
                .pull(&held, &styled.handle(&held, "x-high").unwrap(), -9)
                .is_err()
        );
        assert_eq!(
            styled.handle(&held, "door").unwrap_err(),
            Error::NoHandle("door".into())
        );
    }

    #[test]
    fn a_wing_has_a_handle_of_its_own() {
        let styled = styled();
        let held = styled.hold(2, &[]).unwrap();
        let handles = styled.handles(&held);
        let wing = handles.iter().find(|h| h.wing.is_some()).unwrap();
        let more = styled.pull(&held, wing, 1).unwrap();
        assert!(more.mass.area() > held.mass.area() + 1.0);
        assert!(matches!(&more.steps[..], [Step::Repeat { cut, .. }] if cut.wing.is_some()));
    }

    #[test]
    fn what_fits_at_an_end_is_new_and_closed() {
        let styled = styled();
        let held = styled.hold(0, &[]).unwrap();
        let handle = styled.handle(&held, "x-high").unwrap();
        let fits = styled.fits(&held, &handle, 1, 6);
        assert!(!fits.is_empty() && fits.len() <= 6);
        for f in &fits {
            assert_eq!(f.held.judged.holes, 0.0);
            assert_eq!(f.held.steps, std::slice::from_ref(&f.step));
        }
        // The same seed, the same ones.
        let again = styled.fits(&held, &handle, 1, 6);
        let steps = |f: &[Fit]| -> Vec<Step> { f.iter().map(|f| f.step.clone()).collect() };
        assert_eq!(steps(&fits), steps(&again));
    }

    #[test]
    fn the_file_gives_back_what_was_in_hand() {
        let styled = styled();
        let held = styled.hold(0, &[]).unwrap();
        let handle = styled.handle(&held, "x-high").unwrap();
        let more = styled.pull(&held, &handle, 1).unwrap();
        let text = styled.form_of(&more, "invented").to_yaml().unwrap();
        let again = styled.hold_form(&Form::parse(&text).unwrap()).unwrap();
        assert_eq!((&again.mass, &again.steps), (&more.mass, &more.steps));
    }

    #[test]
    fn the_checks_are_said_in_words() {
        let styled = styled();
        let mut held = styled.hold(0, &[]).unwrap();
        let checks = styled.checks(&held);
        assert!(checks.iter().all(|c| c.ok), "{checks:?}");
        held.judged.holes = 2.0;
        let checks = styled.checks(&held);
        let open = checks.iter().find(|c| c.name == "Closed").unwrap();
        assert_eq!(
            (open.ok, open.says.as_str()),
            (false, "6.1 m of edge is open")
        );
    }
}
