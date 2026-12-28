//! How a flock goes about, for the preview in the World: the game's own flock
//! step (E `0x294380`, and `0x293130` for what comes in), rewritten from what
//! it does. What is left out is in docs/apps/studio/creatures.md, "Limits":
//! the game runs a creature only in a part of the level that is loaded and
//! near, moves it with its own physics, and has it hear noises.
//!
//! Each step a creature has [`BUDGET`] of attention. Its rules pull at it in
//! a fixed order, and one that comes late gets what is left.

use std::f32::consts::{PI, TAU};

use ::content::creatures_doc::{Flock, N, Source};
use scenario_edit::geometry::{Vec3, add, cross, dot, normalize, scale, sub};
use scenario_edit::volumes::Frame;

/// The time of one step, seconds: the game's own.
pub const STEP: f32 = 1.0 / 30.0;
/// The most all the rules together can pull.
const BUDGET: f32 = 3.0;
/// Once it turns, a creature goes on turning down to this part of
/// [`N::TurnsOver`].
const STILL_TURNS: f32 = 0.7;

/// What of a creature's own tag the step reads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Body {
    pub flies: bool,
    /// Its full speed, units a second.
    pub speed: f32,
    /// How fast it turns, radians a second.
    pub turn: f32,
    /// How fast it gains and loses speed, units a second a second.
    pub quickens: f32,
}

/// One creature.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Animal {
    /// Stable within one seeded run, even as earlier animals leave.
    pub(super) birth: u64,
    pub at: Vec3,
    /// The way it goes, of length 1.
    pub forward: Vec3,
    pub size: f32,
    speed: f32,
    turns: bool,
    /// The sink it was given when it came.
    sink: Option<usize>,
    /// Its drift: from the one to the other over the time between.
    drift: [Vec3; 2],
    drifted: f32,
    drifts: f32,
}

/// Numbers from a seed: the same preview every time.
#[derive(Clone, Copy, Debug)]
struct Dice(u64);

impl Dice {
    /// From 0 to 1.
    fn part(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) >> 40) as f32 / (1u64 << 24) as f32
    }

    fn between(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.part()
    }

    /// A way to go, level for what walks.
    fn way(&mut self, flies: bool) -> Vec3 {
        let turn = self.between(0.0, TAU);
        let z = if flies { self.between(-1.0, 1.0) } else { 0.0 };
        let flat = (1.0 - z * z).max(0.0).sqrt();
        [flat * turn.cos(), flat * turn.sin(), z]
    }
}

/// A flock as it is at a moment.
#[derive(Clone, Debug)]
pub struct Life {
    pub animals: Vec<Animal>,
    /// Until the next one comes, seconds.
    due: f32,
    dice: Dice,
    births: u64,
}

/// How far off `n` is, and the way there.
fn towards(from: Vec3, to: Vec3) -> (f32, Vec3) {
    let d = sub(to, from);
    let far = dot(d, d).sqrt();
    (far, if far > 1e-5 { scale(d, 1.0 / far) } else { [0.0; 3] })
}

fn length(v: Vec3) -> f32 {
    dot(v, v).sqrt()
}

/// `v`, no longer than `most`.
fn within(v: Vec3, most: f32) -> Vec3 {
    let l = length(v);
    if l > most { scale(v, most / l) } else { v }
}

/// `forward` turned toward `want`, by `most` radians at the most.
fn turned(forward: Vec3, want: Vec3, most: f32) -> Vec3 {
    let along = dot(forward, want).clamp(-1.0, 1.0);
    if along.acos() <= most {
        return want;
    }
    let mut side = normalize(sub(want, scale(forward, along)));
    if dot(side, side) < 0.5 {
        // Straight behind it: either way is as near.
        side = normalize(cross([0.0, 0.0, 1.0], forward));
    }
    let (s, c) = most.sin_cos();
    normalize(add(scale(forward, c), scale(side, s)))
}

/// What the walls of `area` do to one at `at`: how much each pushes, into
/// the box. A creature that walks minds the four at its sides.
fn walls(area: &Frame, margin: f32, flies: bool, at: Vec3) -> Vec3 {
    let Some(axes) = area.axes() else { return [0.0; 3] };
    let off = sub(at, area.origin);
    let mut push = [0.0; 3];
    for (axis, size) in axes.iter().zip(area.size).take(if flies { 3 } else { 2 }) {
        let from = dot(off, *axis);
        for (gap, way) in [(from, 1.0), (size - from, -1.0)] {
            if gap < margin {
                let strength = (BUDGET * (1.0 - gap / margin)).min(BUDGET);
                push = add(push, scale(*axis, way * strength));
            }
        }
    }
    push
}

/// `at` brought back into `area`.
fn held(area: &Frame, flies: bool, at: Vec3) -> Vec3 {
    let Some(axes) = area.axes() else { return at };
    let off = sub(at, area.origin);
    let mut out = at;
    for (axis, size) in axes.iter().zip(area.size).take(if flies { 3 } else { 2 }) {
        let from = dot(off, *axis);
        out = add(out, scale(*axis, from.clamp(0.0, size) - from));
    }
    out
}

/// A number the game takes another for when it is 0.
fn or(v: f32, other: f32) -> f32 {
    if v == 0.0 { other } else { v }
}

impl Life {
    pub fn new(seed: u64) -> Self {
        Self { animals: Vec::new(), due: 0.0, dice: Dice(seed), births: 0 }
    }

    /// `flock` as it is after `seconds` of going about.
    pub fn after(seconds: f32, seed: u64, flock: &Flock, area: Option<&Frame>, body: &Body) -> Self {
        let mut life = Self::new(seed);
        for _ in 0..(seconds / STEP) as usize {
            life.step(flock, area, body, &[]);
        }
        life
    }

    /// The source the next one comes from, by their weights.
    fn source<'a>(&mut self, flock: &'a Flock) -> Option<&'a Source> {
        let all: f32 = flock.sources.iter().map(|s| s.weight).sum();
        if all <= 0.0 {
            let n = (self.dice.part() * flock.sources.len() as f32) as usize;
            return flock.sources.get(n);
        }
        let mut left = self.dice.part() * all;
        flock.sources.iter().find(|s| {
            left -= s.weight;
            left < 0.0
        })
    }

    fn come(&mut self, flock: &Flock, body: &Body) {
        let n = &flock.numbers;
        let Some(source) = self.source(flock).copied() else { return };
        let mut at = source.at;
        for (k, v) in at.iter_mut().enumerate() {
            if k < 2 || body.flies {
                *v += self.dice.between(-source.radius, source.radius);
            }
        }
        let size = if n[N::SizeLow] > 0.0 && n[N::SizeHigh] > 0.0 { self.dice.between(n[N::SizeLow], n[N::SizeHigh]) } else { 1.0 };
        let sink = (!flock.sinks.is_empty()).then(|| (self.dice.part() * flock.sinks.len() as f32) as usize);
        let drift = [self.dice.way(body.flies), self.dice.way(body.flies)];
        let drifts = self.drifts(flock);
        self.births += 1;
        self.animals.push(Animal {
            birth: self.births,
            at,
            forward: [source.yaw.cos(), source.yaw.sin(), 0.0],
            size,
            speed: body.speed * n[N::Throttle],
            turns: false,
            sink,
            drift,
            drifted: 0.0,
            drifts,
        });
    }

    fn drifts(&mut self, flock: &Flock) -> f32 {
        let [low, high] = [N::WanderLow, N::WanderHigh].map(|n| flock.numbers[n]);
        self.dice.between(low, high.max(low)).max(STEP)
    }

    /// One [`STEP`] on. `feared` are the players it would flee.
    pub fn step(&mut self, flock: &Flock, area: Option<&Frame>, body: &Body, feared: &[Vec3]) {
        let most = usize::try_from(flock.count[1]).unwrap_or(0);
        self.animals.truncate(most);
        self.due -= STEP;
        if self.due <= 0.0 && self.animals.len() < most {
            self.come(flock, body);
            self.due = self.dice.between(1.0, 1.5) / or(flock.numbers[N::Rate], 1.0).max(0.01);
        }
        let was = self.animals.clone();
        let mut gone = Vec::new();
        for i in 0..was.len() {
            if self.one(i, &was, flock, area, body, feared) {
                gone.push(i);
            }
        }
        for i in gone.into_iter().rev() {
            self.animals.remove(i);
        }
    }

    /// Creature `i` one step on. Whether it is at its sink, and gone.
    fn one(&mut self, i: usize, was: &[Animal], flock: &Flock, area: Option<&Frame>, body: &Body, feared: &[Vec3]) -> bool {
        let n = &flock.numbers;
        let me = was[i];
        let level = |v: Vec3| if body.flies { v } else { [v[0], v[1], 0.0] };
        let (easy, hurry) = (n[N::Throttle], n[N::MaxThrottle]);
        let mut pull = scale(me.forward, n[N::Forward]);
        let mut spent = 0.0f32;
        let mut throttle = easy;

        // The drift: what walks spends attention on it.
        let to = (me.drifted / me.drifts).clamp(0.0, 1.0);
        let smooth = to * to * (3.0 - 2.0 * to);
        let drift = add(scale(me.drift[0], 1.0 - smooth), scale(me.drift[1], smooth));
        let drift = within(scale(drift, n[N::Wander]), BUDGET);
        pull = add(pull, drift);
        if !body.flies {
            spent += length(drift);
        }

        // The walls of its area.
        let wall = area.map_or([0.0; 3], |a| walls(a, or(n[N::Margin], 1.0).abs(), body.flies, me.at));
        let push = length(wall);
        if push > 0.0 {
            pull = add(pull, within(wall, BUDGET));
            spent = (spent + push).min(BUDGET);
        } else if body.flies {
            pull[2] -= me.forward[2] * n[N::Level];
        }

        // What it fears.
        let near = or(n[N::DangerWithin], 3.0);
        let mut fear = 0.0f32;
        if n[N::Danger] > 0.0 {
            for from in feared {
                let (far, away) = towards(*from, me.at);
                let afraid = (2.0 - far / near).clamp(0.0, 1.0);
                if afraid > 0.0 {
                    let strength = afraid * n[N::Danger];
                    pull = add(pull, scale(level(away), strength));
                    spent = (spent + strength).min(BUDGET);
                    fear = fear.max(afraid);
                }
            }
        }

        // The others.
        let sees = n[N::Sees];
        if sees > 0.0 {
            let side = n[N::Angle].min(PI).cos();
            let (mut align, mut aligned) = ([0.0; 3], 0.0);
            let (mut apart, mut parted) = ([0.0; 3], 0.0);
            let (mut middle, mut count) = ([0.0; 3], 0u32);
            let mut outside: Option<(f32, Vec3)> = None;
            for (j, other) in was.iter().enumerate() {
                let (far, way) = towards(me.at, other.at);
                if j == i || dot(me.forward, way) <= side {
                    continue;
                }
                if far >= sees {
                    if outside.is_none_or(|(d, _)| far < d) {
                        outside = Some((far, way));
                    }
                    continue;
                }
                let k = 1.0 / (far * far).max(1e-4);
                align = add(align, scale(other.forward, n[N::Align] * k));
                aligned += n[N::Align] * k;
                let keeps = n[N::ApartWithin];
                if far < keeps {
                    let a = (k - 1.0 / (keeps * keeps)) * n[N::Apart];
                    apart = sub(apart, scale(way, a));
                    parted += a;
                }
                middle = add(middle, other.at);
                count += 1;
            }
            let mut give = |v: Vec3, strength: f32, spent: &mut f32| {
                let part = strength.min(BUDGET - *spent).max(0.0);
                if strength > 0.0 && part > 0.0 {
                    pull = add(pull, scale(level(v), part / strength));
                    *spent += part;
                }
            };
            if count > 0 {
                give(apart, parted, &mut spent);
                give(align, aligned, &mut spent);
                let (far, way) = towards(me.at, scale(middle, 1.0 / count as f32));
                let (low, high) = (n[N::MiddleNear], n[N::MiddleFar]);
                if far > low {
                    let part = if high > low { ((far - low) / (high - low)).min(1.0) } else { 1.0 };
                    let strength = (n[N::Middle] * part * (BUDGET - spent)).min(BUDGET - spent).max(0.0);
                    give(scale(way, strength), strength, &mut spent);
                }
                if far > sees {
                    throttle = hurry;
                } else if far > sees * 0.5 {
                    throttle = easy + (hurry - easy) * (far / sees * 2.0 - 1.0);
                }
            } else if let Some((_, way)) = outside {
                give(scale(way, n[N::Middle]), n[N::Middle], &mut spent);
                throttle = hurry;
            }
        }

        // The end it goes to.
        if let Some(sink) = me.sink.and_then(|s| flock.sinks.get(s)) {
            let (far, way) = towards(me.at, sink.at);
            if far < or(sink.radius, 1.0) {
                return true;
            }
            if spent < BUDGET {
                let strength = n[N::Sink].min(BUDGET - spent);
                pull = add(pull, scale(level(way), strength));
                spent += strength;
            }
        }

        throttle = throttle.max(easy + (hurry - easy) * fear);
        let one = &mut self.animals[i];
        let least = n[N::TurnsOver] * if me.turns { STILL_TURNS } else { 1.0 };
        let want = normalize(level(pull));
        one.turns = spent >= least && dot(want, want) > 0.5;
        if one.turns {
            one.forward = turned(me.forward, want, body.turn * STEP);
        }
        let speed = body.speed * throttle.clamp(0.0, 1.0);
        let most = body.quickens * STEP;
        one.speed += (speed - me.speed).clamp(-most, most);
        one.at = add(me.at, scale(one.forward, one.speed * STEP));
        if flock.is(Flock::HELD) && let Some(area) = area {
            one.at = held(area, body.flies, one.at);
        }
        one.drifted += STEP;
        if one.drifted >= one.drifts {
            let next = self.dice.way(body.flies);
            let drifts = self.drifts(flock);
            let one = &mut self.animals[i];
            one.drift = [one.drift[1], next];
            (one.drifted, one.drifts) = (0.0, drifts);
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use ::content::creatures_doc::{MANNERS, Manner, Rule, Sink};

    use super::*;

    const BIRD: Body = Body { flies: true, speed: 3.0, turn: 2.0, quickens: 6.0 };
    const DEER: Body = Body { flies: false, speed: 1.0, turn: 2.0, quickens: 2.0 };

    fn area() -> Frame {
        Frame { origin: [-10.0, -10.0, 0.0], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0], size: [20.0, 20.0, 8.0] }
    }

    fn flock(manner: &str, at: Vec3) -> Flock {
        let manner = Manner::from_id(manner).unwrap();
        let mut f = Flock { count: manner.count, sources: vec![Source { at, radius: 1.0, ..Source::default() }], ..Flock::default() };
        f.go_about(manner);
        f
    }

    fn spread(life: &Life) -> f32 {
        let n = life.animals.len() as f32;
        let mid = scale(life.animals.iter().fold([0.0; 3], |a, b| add(a, b.at)), 1.0 / n);
        life.animals.iter().map(|a| towards(a.at, mid).0).sum::<f32>() / n
    }

    #[test]
    fn a_flock_fills_up_and_stays_by_its_area() {
        for manner in &MANNERS[..4] {
            let (body, z) = if manner.id == "herd" { (DEER, 0.0) } else { (BIRD, 4.0) };
            let f = flock(manner.id, [0.0, 0.0, z]);
            let life = Life::after(40.0, 7, &f, Some(&area()), &body);
            assert_eq!(life.animals.len(), usize::try_from(f.count[1]).unwrap(), "{}", manner.id);
            for a in &life.animals {
                let out = walls(&area(), 0.001, body.flies, a.at);
                let past = towards(a.at, held(&area(), body.flies, a.at)).0;
                assert!(past < 3.0, "{} is {past} out of its area: {:?} {out:?}", manner.id, a.at);
                assert!((length(a.forward) - 1.0).abs() < 1e-3);
            }
        }
    }

    #[test]
    fn what_walks_stays_on_its_height() {
        let life = Life::after(20.0, 3, &flock("herd", [0.0, 0.0, 1.5]), Some(&area()), &DEER);
        assert!(life.animals.iter().all(|a| a.at[2] == 1.5 && a.forward[2] == 0.0));
    }

    #[test]
    fn the_same_seed_is_the_same_flock() {
        let f = flock("birds", [0.0, 0.0, 4.0]);
        let run = |seed| Life::after(10.0, seed, &f, Some(&area()), &BIRD).animals;
        assert_eq!(run(5), run(5));
        assert_ne!(run(5), run(6));
    }

    #[test]
    fn staying_together_keeps_them_nearer_than_wandering_off() {
        let together = flock("birds", [0.0, 0.0, 4.0]);
        let mut alone = together.clone();
        alone.rule(Rule::Middle, false);
        alone.rule(Rule::Align, false);
        // Over several flocks: any one can be the odd one.
        let far = |f: &Flock| (0..8).map(|s| spread(&Life::after(20.0, s, f, Some(&area()), &BIRD))).sum::<f32>();
        assert!(far(&together) < far(&alone), "{} {}", far(&together), far(&alone));
    }

    #[test]
    fn what_is_held_never_leaves_its_area() {
        let mut f = flock("swarm", [9.0, 9.0, 4.0]);
        f.set(Flock::HELD, true);
        let mut life = Life::new(1);
        for _ in 0..900 {
            life.step(&f, Some(&area()), &BIRD, &[]);
            for a in &life.animals {
                assert!(towards(a.at, held(&area(), true, a.at)).0 < 1e-3, "{:?}", a.at);
            }
        }
    }

    #[test]
    fn one_at_its_end_is_gone() {
        let mut f = flock("passing", [0.0, 0.0, 4.0]);
        f.count = [1, 1];
        f.sinks = vec![Sink { at: [8.0, 0.0, 4.0], radius: 1.0 }];
        let mut life = Life::new(2);
        life.step(&f, None, &BIRD, &[]);
        assert_eq!(life.animals.len(), 1);
        // The next one takes a second or more to come.
        let left = (0..600).any(|_| {
            life.step(&f, None, &BIRD, &[]);
            life.animals.is_empty()
        });
        assert!(left, "it never got there: {:?}", life.animals);
    }

    #[test]
    fn a_flock_flees_what_it_fears() {
        let mut f = flock("herd", [0.0; 3]);
        f.count = [1, 1];
        f.rule(Rule::Wander, false);
        let mut life = Life::new(2);
        life.step(&f, None, &DEER, &[]);
        // It goes along x, and what it fears is ahead.
        let feared = [5.0, 0.5, 0.0];
        for _ in 0..240 {
            life.step(&f, None, &DEER, &[feared]);
        }
        let a = life.animals[0];
        assert!(a.forward[0] < 0.0, "it turned back: {:?}", a.forward);
    }

    #[test]
    fn too_weak_a_pull_turns_nothing() {
        let mut f = flock("passing", [0.0, 0.0, 4.0]);
        f.count = [1, 1];
        f.sinks = vec![Sink { at: [0.0, 50.0, 4.0], radius: 1.0 }];
        f.numbers[N::TurnsOver] = 2.9;
        let ahead = |f: &Flock| Life::after(2.0, 1, f, None, &BIRD).animals[0].forward;
        assert_eq!(ahead(&f), [1.0, 0.0, 0.0]);
        f.numbers[N::TurnsOver] = 0.0;
        assert!(ahead(&f)[1] > 0.5);
    }
}
