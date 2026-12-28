//! The open level's flocks as they go about in the World: each as [`steer`]
//! has it. Out of the hand they stand as they are after a while, so that a
//! picture taken twice is the same; with the tool in hand they move.

#[cfg(feature = "native")]
use std::collections::BTreeMap;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
#[cfg(feature = "native")]
use std::time::Instant;

use ::content::creatures_doc::Flock;
use map::TagId;
use scenario_edit::geometry::{Vec3, cross, normalize, scale};
use scenario_edit::volumes::Frame;
#[cfg(not(feature = "native"))]
use timeline::host_clock::Instant;

use super::super::App;
use super::super::interact::asset_tag;
use super::steer::{Animal, Body, Life as Going, STEP};
use super::flock_frame;

/// How long a flock went about before it is shown, seconds.
const SETTLED: f32 = 10.0;
/// The most time one frame catches up on.
const BEHIND: f32 = 0.2;
/// Five samples a second at 30 simulation steps a second.
const FLIGHT_STRIDE: u8 = 6;
const FLIGHT_SAMPLES: usize = 8 * 5;
/// The side of a square of the ground whose corners' heights are kept, and
/// the most new corners a frame looks for: each is a look over the whole
/// level.
const SQUARE: f32 = 1.0;
const NEW_CORNERS: usize = 24;

/// A creature as it is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shown {
    pub flock: usize,
    /// Its tag. None for one the open map has not got.
    pub tag: Option<TagId>,
    pub at: Vec3,
    /// Forward, left, up.
    pub axes: [Vec3; 3],
    pub size: f32,
}

/// One flock under way, and what it was set going with.
struct Way {
    flock: Flock,
    area: Option<Frame>,
    body: Body,
    tag: Option<TagId>,
    going: Going,
    flight: Flight,
}

/// The last eight seconds of one bird's flight, sampled in simulation time.
#[derive(Default)]
struct Flight {
    birth: Option<u64>,
    until_sample: u8,
    points: VecDeque<Vec3>,
}

impl Flight {
    fn clear(&mut self) {
        self.birth = None;
        self.until_sample = 0;
        self.points.clear();
    }

    fn step(&mut self, bird: Option<&Animal>) {
        let birth = bird.map(|bird| bird.birth);
        if birth != self.birth {
            self.clear();
            self.birth = birth;
        }
        let Some(bird) = bird else { return };
        if self.until_sample == 0 {
            if self.points.len() == FLIGHT_SAMPLES {
                let _ = self.points.pop_front();
            }
            self.points.push_back(bird.at);
            self.until_sample = FLIGHT_STRIDE;
        }
        self.until_sample -= 1;
    }
}

impl Way {
    fn step(&mut self) {
        self.going.step(&self.flock, self.area.as_ref(), &self.body, &[]);
        if self.body.flies {
            // New animals join at the back, so the first stays the example
            // until it leaves. Its birth distinguishes it from the next one.
            self.flight.step(self.going.animals.first());
        }
    }
}

/// The heights of the ground, by its corners.
#[derive(Default)]
struct Floor {
    /// The level's geometry they were read from.
    of: (usize, usize),
    corners: HashMap<(i32, i32, i32), Option<f32>>,
    /// How many more this frame looks for.
    left: usize,
}

/// The preview's state.
#[derive(Default)]
pub struct Life {
    /// The world, the placements and the tags the ways are of.
    of: Option<[u64; 3]>,
    ways: Vec<Way>,
    clock: Option<Instant>,
    due: f32,
    restarting: bool,
    floor: Floor,
    shown: Arc<Vec<Shown>>,
    #[cfg(feature = "native")]
    models: HashMap<TagId, crate::app::piece_models::Model>,
    /// Rises when what is shown does.
    serial: u64,
    model_rev: u64,
}

impl Life {
    pub fn shown(&self) -> &Arc<Vec<Shown>> {
        &self.shown
    }

    pub(crate) fn model(&self, tag: TagId) -> Option<&Arc<scenario_edit::native_view::preview::Piece>> {
        #[cfg(feature = "native")]
        if let Some(crate::app::piece_models::Model::Ready(piece)) = self.models.get(&tag) {
            return Some(piece);
        }
        let _ = tag;
        None
    }

    pub(crate) fn model_rev(&self) -> u64 {
        self.model_rev
    }

    pub fn serial(&self) -> u64 {
        self.serial
    }

    /// Positions from oldest to newest for the current example bird.
    pub fn flight(&self, index: usize) -> impl Iterator<Item = Vec3> + '_ {
        self.ways.get(index).into_iter().flat_map(|way| way.flight.points.iter().copied())
    }

    pub(super) fn clear_flight(&mut self, index: usize) {
        if let Some(way) = self.ways.get_mut(index) {
            way.flight.clear();
        }
    }

    pub(super) fn reset_clock(&mut self) {
        self.clock = None;
    }

    pub(super) fn restart(&mut self) {
        self.restarting = true;
        self.reset_clock();
        self.due = 0.0;
        for way in &mut self.ways {
            way.flight.clear();
        }
    }

    /// Whether flock `index` flies, as most do.
    pub fn flies(&self, index: usize) -> bool {
        self.ways.get(index).is_none_or(|w| w.body.flies)
    }

    /// Have them stand where they would after a while, and not where they
    /// were stopped.
    pub(super) fn rest(&mut self) {
        self.of = None;
        self.reset_clock();
    }

    /// How many of flock `index` there are.
    pub fn count(&self, index: usize) -> usize {
        self.ways.get(index).map_or(0, |w| w.going.animals.len())
    }
}

impl Floor {
    /// The height of the ground at `at`, seen from `top` down.
    fn height(&mut self, at: Vec3, top: f32, look: impl Fn(Vec3) -> Option<Vec3>) -> Option<f32> {
        let level = top.round() as i32;
        let (x, y) = (at[0] / SQUARE, at[1] / SQUARE);
        let (cx, cy) = (x.floor(), y.floor());
        let mut corner = |i: i32, j: i32| -> Option<f32> {
            let key = (cx as i32 + i, cy as i32 + j, level);
            if let Some(held) = self.corners.get(&key) {
                return *held;
            }
            if self.left == 0 {
                return None;
            }
            self.left -= 1;
            let found = look([key.0 as f32 * SQUARE, key.1 as f32 * SQUARE, top]).map(|p| p[2]);
            self.corners.insert(key, found);
            found
        };
        let all = [corner(0, 0), corner(1, 0), corner(0, 1), corner(1, 1)];
        let (fx, fy) = (x - cx, y - cy);
        let share = [(1.0 - fx) * (1.0 - fy), fx * (1.0 - fy), (1.0 - fx) * fy, fx * fy];
        // A corner off the ground says nothing: the others do.
        let (mut z, mut sum) = (0.0, 0.0);
        for (h, s) in all.into_iter().zip(share) {
            if let Some(h) = h {
                z += h * s;
                sum += s;
            }
        }
        (sum > 0.05).then(|| z / sum)
    }
}

/// The axes of one that goes `forward`, its back up.
fn axes(forward: Vec3) -> [Vec3; 3] {
    let left = normalize(cross([0.0, 0.0, 1.0], forward));
    // Straight up or down there is no left of its own.
    let left = if left == [0.0; 3] { [0.0, 1.0, 0.0] } else { left };
    [forward, left, cross(forward, left)]
}

fn put(flock: usize, tag: Option<TagId>, a: &Animal) -> Shown {
    Shown { flock, tag, at: a.at, axes: axes(a.forward), size: a.size }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The preview as it is now: once a frame, before the World is drawn.
    /// Answers whether it moves, and so wants another frame.
    pub fn creatures_go(&mut self, now: Instant) -> bool {
        let moves = self.creatures.moves();
        let life = &mut self.creatures.life;
        let clock = std::mem::replace(&mut life.clock, moves.then_some(now));
        if self.session.flocks().is_empty() && life.ways.is_empty() && !life.restarting {
            return false;
        }
        let mut changed = self.creatures_set_going(moves);
        if let Some(was) = clock.filter(|_| moves) {
            changed |= self.creatures_step(now.duration_since(was).as_secs_f32().min(BEHIND));
        }
        if changed {
            self.creatures_show();
        }
        #[cfg(feature = "native")]
        if self.creatures.on {
            self.creature_models();
        }
        moves && self.creatures.life.ways.iter().any(|w| !w.going.animals.is_empty() || w.flock.count[1] > 0)
    }

    /// Uses the same ready model reader as the placement and cast previews.
    #[cfg(feature = "native")]
    fn creature_models(&mut self) {
        use crate::app::piece_models::Model;
        let life = &mut self.creatures.life;
        let want: BTreeMap<_, _> = life.ways.iter().filter_map(|way| {
            let tag = way.tag?;
            Some((tag, way.flock.creature.as_str()))
        }).collect();
        life.models.retain(|tag, _| want.contains_key(tag));
        let ask = want.into_iter().find(|(tag, _)| {
            life.models.get(tag).is_none_or(|model| matches!(model, Model::Reading))
        }).map(|(tag, asset)| (tag, format!("tag:{}", asset.strip_prefix("tag:").unwrap_or(asset))));
        if let Some((tag, id)) = ask {
            let model = self.piece_model(&id);
            if matches!(model, Model::Ready(_)) {
                self.creatures.life.model_rev += 1;
            }
            self.creatures.life.models.insert(tag, model);
            crate::perf::keep_drawing("creature models");
        }
    }

    /// Set each flock that changed going as it is now. Keep the moving
    /// flock for steering edits, and start again for new entries or exits.
    fn creatures_set_going(&mut self, moves: bool) -> bool {
        let of = [self.session.world_rev(), self.session.placement_rev(), self.tags.rev()];
        let restart = self.creatures.life.restarting;
        // A drag of one that stands is shown when it ends.
        if !restart && (self.creatures.life.of == Some(of) || (!moves && self.creatures.in_gesture())) {
            return false;
        }
        self.creatures.life.restarting = false;
        let other = restart || self.creatures.life.of.is_none_or(|was| was[0] != of[0]);
        #[cfg(feature = "native")]
        if self.creatures.life.of.is_none_or(|was| (was[0], was[2]) != (of[0], of[2])) {
            self.creatures.life.models.clear();
        }
        self.creatures.life.of = Some(of);
        let mut old: Vec<Option<Way>> =
            if other { Vec::new() } else { std::mem::take(&mut self.creatures.life.ways).into_iter().map(Some).collect() };
        let flocks = self.session.flocks().to_vec();
        let same_list = old.len() == flocks.len();
        let mut changed = other || !same_list;
        let mut ways = Vec::with_capacity(flocks.len());
        for (i, flock) in flocks.into_iter().enumerate() {
            let area = flock_frame(&self.session, i);
            let body = self.creature_body(&flock.creature);
            let tag = asset_tag(&self.tags, &flock.creature).ok().map(|t| t.id);
            let was = old.iter_mut().find(|w| w.as_ref().is_some_and(|w| w.flock.name == flock.name && w.flock.creature == flock.creature));
            let was = was.and_then(Option::take);
            let same = was.as_ref().is_some_and(|w| w.flock == flock && w.area == area && w.body == body && w.tag == tag);
            changed |= !same;
            let ends_changed = was.as_ref().is_some_and(|w| w.flock.sources != flock.sources || w.flock.sinks != flock.sinks);
            let fresh = || {
                let seconds = if restart || (moves && ends_changed) { STEP } else { SETTLED };
                Going::after(seconds, i as u64 + 1, &flock, area.as_ref(), &body)
            };
            let (going, flight) = match was {
                Some(w) if same => (w.going, w.flight),
                Some(mut w) if moves && !ends_changed => {
                    w.flight.clear();
                    (w.going, w.flight)
                }
                _ => (fresh(), Flight::default()),
            };
            ways.push(Way { flock, area, body, tag, going, flight });
        }
        self.creatures.life.ways = ways;
        changed
    }

    fn creatures_step(&mut self, since: f32) -> bool {
        let life = &mut self.creatures.life;
        life.due += since;
        let steps = (life.due / STEP) as usize;
        life.due -= steps as f32 * STEP;
        for way in &mut life.ways {
            for _ in 0..steps {
                way.step();
            }
        }
        steps > 0
    }

    /// Put what walks on the ground, and all of them on the picture.
    fn creatures_show(&mut self) {
        let mut floor = std::mem::take(&mut self.creatures.life.floor);
        let world = self.session.world().0;
        let of = (world.as_ptr() as usize, world.len());
        if floor.of != of {
            floor = Floor { of, ..Floor::default() };
        }
        // One that stands is shown once, so all of it is looked for then.
        floor.left = if self.creatures.moves() { NEW_CORNERS } else { usize::MAX };
        let mut shown = Vec::new();
        for (i, way) in self.creatures.life.ways.iter().enumerate() {
            let top = way.area.and_then(|a| a.corners()).map(|c| c.iter().fold(f32::MIN, |z, p| z.max(p[2])));
            for a in &way.going.animals {
                let mut one = put(i, way.tag, a);
                if !way.body.flies {
                    let from = top.unwrap_or(a.at[2] + 1.0);
                    if let Some(z) = floor.height(a.at, from, |p| self.session.ground_below(p)) {
                        one.at[2] = z;
                    }
                }
                shown.push(one);
            }
        }
        let life = &mut self.creatures.life;
        life.floor = floor;
        life.shown = Arc::new(shown);
        life.serial += 1;
    }
}

/// The far tip of a mark for a creature the picture does not draw: ahead of
/// it by its size.
pub fn nose(one: &Shown) -> Vec3 {
    let ahead = scale(one.axes[0], 0.35 * one.size);
    std::array::from_fn(|k| one.at[k] + ahead[k])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ground_between_its_corners_is_level_with_them() {
        let mut floor = Floor { left: 100, ..Floor::default() };
        // A slope along x, and nothing past x 10.
        let look = |p: Vec3| (p[0] <= 10.0).then_some([p[0], p[1], p[0] * 0.5]);
        let at = |x: f32, floor: &mut Floor| floor.height([x, 0.3, 0.0], 9.0, look);
        assert!((at(2.5, &mut floor).unwrap() - 1.25).abs() < 1e-5);
        assert!(at(10.9, &mut floor).is_some_and(|z| (z - 5.0).abs() < 1e-5), "the corners that are there say it");
        assert_eq!(at(20.5, &mut floor), None);
        // With none left to look for, what is known still answers.
        floor.left = 0;
        assert!(at(2.5, &mut floor).is_some());
        assert_eq!(at(5.5, &mut floor), None);
    }

    #[test]
    fn flight_keeps_eight_seconds_of_one_bird_and_starts_fresh_when_it_leaves() {
        use ::content::creatures_doc::{Manner, Source};

        let mut flock = Flock {
            count: [1, 2],
            sources: vec![Source { at: [0.0, 0.0, 4.0], ..Source::default() }],
            ..Flock::default()
        };
        flock.go_about(Manner::from_id("birds").unwrap());
        let mut way = Way {
            flock,
            area: None,
            body: Body { flies: true, speed: 3.0, turn: 2.0, quickens: 6.0 },
            tag: None,
            going: Going::new(1),
            flight: Flight::default(),
        };

        way.step();
        let birth = way.going.animals[0].birth;
        let mut samples = vec![way.going.animals[0].at];
        for _ in 0..40 {
            for _ in 0..6 {
                way.step();
            }
            assert_eq!(way.going.animals[0].birth, birth);
            samples.push(way.going.animals[0].at);
        }
        assert_ne!(samples[0], samples[40]);
        assert_eq!(way.flight.points.iter().copied().collect::<Vec<_>>(), samples[1..]);

        way.going.animals.remove(0);
        way.step();
        let next = &way.going.animals[0];
        assert_ne!(next.birth, birth);
        assert_eq!(way.flight.points.iter().copied().collect::<Vec<_>>(), [next.at]);
    }

    #[test]
    fn one_stands_with_its_back_up() {
        for forward in [[1.0, 0.0, 0.0], [0.0, -1.0, 0.0], normalize([1.0, 1.0, 0.7])] {
            let [f, l, u] = axes(forward);
            assert_eq!(f, forward);
            assert!(l[2].abs() < 1e-6 && u[2] > 0.0, "{l:?} {u:?}");
        }
    }
}
