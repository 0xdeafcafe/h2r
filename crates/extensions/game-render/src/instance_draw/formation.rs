//! Incursion's live route (Studio director/live/place;
//! docs/engine/native-render/objects/native-objects-programs.md, "Incursion
//! passage formation"). The patch set identifies a handover even if we miss
//! some of the subsequent gate cuts. Neither a lighting revision nor an
//! instance edit is a new destination.
//!
//! A handover drops dust on the outgoing webs, then paints the destination
//! in: once the road is open and the player approaches, a fill leaves the join and
//! crosses the new pieces in the order [`order::arrivals`] gives, drawn by
//! `models.wgsl` (`reveal_paint`). It is drawing only: the pieces, their
//! bodies and their collision are the agent's and stay as published.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, LazyLock, Mutex};

use agent::hot::instances::Instance;
use native_render::bodies::{InstanceGroup, RevealKeys};
use native_render::instance_models::ring_normal;
use timeline::host_clock::Instant;

mod order;
mod survey;
pub(super) mod batch;

/// The canyon's length and each place's, in world units (Studio
/// director/live/place.rs, `CANYON` and `WIDTH`): opening `i` joins place
/// `i` to place `i + 1` at x = `CANYON + WIDTH * i`, on the road's centre
/// line y = 0.
const CANYON: f32 = 224.;
const WIDTH: f32 = 256.;

fn join(opening: usize) -> [f32; 2] {
    [CANYON + WIDTH * opening as f32, 0.]
}

/// The noise on the fill's front and the time it takes the edge trace
/// to cool behind the panels (seconds).
const NOISE: f32 = 3.0;
const COOL: f32 = 1.5;
// The first valley is already playable. Its survey lasts this many seconds
// before the fill leaves the pad, regardless of render rate.
const SURVEY: f32 = 5.5;

fn launch_run(seed: u64) -> Run {
    // The furthest corner of the opening lies at (224, ±96). The shader
    // measures radial arrival directly. A negative lead marks the survey
    // and carries its duration instead of a wire distance.
    Run { span: CANYON.hypot(96.), speed: 94., ahead: -SURVEY, band: 18., seed: (seed & 0xffff) as f32 }
}

fn place(id: &str) -> Option<(u8, &str)> {
    let (slot, name) = id.strip_prefix("live.")?.split_once('.')?;
    let [digit @ b'0'..=b'4'] = *slot.as_bytes() else {
        return None;
    };
    (!name.is_empty()).then_some((digit - b'0', name))
}

pub(crate) fn ground(id: &str) -> Option<u8> {
    let (slot, name) = place(id)?;
    let (x, y) = name.strip_prefix("ground.")?.split_once('.')?;
    x.parse::<i32>().ok()?;
    y.parse::<i32>().ok()?;
    Some(slot)
}

/// The outgoing place of one of its three removable webs.
fn web(id: &str) -> Option<u8> {
    let (slot, name) = place(id)?;
    (slot < 4 && matches!(name, "web.0:0" | "web.1:0" | "web.2:0")).then_some(slot)
}

pub(super) fn instance(id: &str) -> Option<u8> {
    let (slot, name) = place(id)?;
    if slot == 4 {
        return None;
    }
    // The last bay's upper jambs can still shed dust if a slow frame
    // misses all three removable sections. Nothing on the new road moves.
    match name {
        "cut.7:0" => Some(1 + slot),
        "web.0:0" | "web.1:0" | "web.2:0" => Some(5 + slot),
        _ => None,
    }
}

/// One instance or ground patch as drawn: its vertices in model `model`
/// of group `group` of the frame's groups.
pub(super) struct Piece<'a> {
    pub id: &'a str,
    pub group: usize,
    pub model: usize,
    pub vertices: Range<usize>,
    /// The instance whose faces the vertices are, in build order; none for
    /// a ground patch.
    pub instance: Option<&'a Instance>,
}

/// Where an opening's paint-in is.
#[derive(Clone, Copy, Debug, Default)]
enum Phase {
    #[default]
    Idle,
    /// The destination is installed, with wire visible at the join.
    Waiting,
    /// The fill left the join. Backtracking never rewinds the effect.
    Running(Instant),
}

/// What [`Tracker::step`] found: the dust rows, and the newest opening
/// being painted with the seconds since its fill started (none while it
/// waits for the webs).
#[derive(Debug, Default)]
struct Step {
    front: [f32; 4],
    strength: [f32; 4],
    paint: Option<(usize, Option<f32>)>,
    launch: Option<f32>,
}

#[derive(Default)]
struct Tracker {
    player_x: Option<f32>,
    generation: u64,
    present: u8,
    seen: u8,
    started: [Option<Instant>; 4],
    paint: [Phase; 4],
    launch: Phase,
    preview: Option<Instant>,
    head_start: f32,
}

impl Tracker {
    // Reserve the entire settle onto real heights for the published
    // world, even on a slow installation. Never fill a retired slot.
    fn preview(&mut self, local: bool, now: Instant) -> Option<f32> {
        if !local || self.seen != 0 || !self.player_x.is_some_and(|x| x.abs() <= 24.) {
            return None;
        }
        let start = *self.preview.get_or_insert(now);
        self.head_start = now.duration_since(start).as_secs_f32().min(SURVEY - 2.);
        Some(self.head_start)
    }

    /// `present` has a bit a place with ground; `webs` counts each
    /// outgoing place's removable webs still in the set.
    fn step(&mut self, generation: u64, present: u8, webs: [u8; 4], now: Instant) -> Step {
        if self.generation != generation {
            *self = Self {
                generation,
                player_x: self.player_x,
                ..Default::default()
            };
        }
        let added = present & !self.seen;
        if self.seen == 0 && present == 1 {
            self.launch = Phase::Waiting;
        }
        self.seen |= present;
        let mut out = Step::default();
        if present != 1 {
            self.launch = Phase::Idle;
        } else if matches!(self.launch, Phase::Waiting) && let Some(x) = self.player_x {
            // A spectator can see the first patch before the local player
            // exists. Don't spend their preview during map setup or replay
            // it on returning to the pad from a running game.
            self.launch = if x.abs() <= 24. { Phase::Running(now) } else { Phase::Idle };
        }
        if let Phase::Running(at) = self.launch {
            let elapsed = now.duration_since(at).as_secs_f32() + self.head_start;
            if self.player_x.is_some() && launch_run(0).rows(elapsed).is_some() {
                out.launch = Some(elapsed);
            } else {
                self.launch = Phase::Idle;
            }
        }
        for (i, start) in self.started.iter_mut().enumerate() {
            let previous = 1u8 << i;
            let bit = previous << 1;
            // A populated first snapshot or a batch restore is a baseline.
            // Only a single addition to a visible predecessor can arm.
            if present & (bit | previous) != (bit | previous) {
                *start = None;
                self.paint[i] = Phase::Idle;
            } else if added == bit && self.present & present & previous != 0 {
                *start = Some(now);
                self.paint[i] = Phase::Waiting;
            }
            // The Director streams up to 132 units early. Save the short
            // fill for the final approach, even if the player stopped to
            // fight. A late first frame inside the site must show solid
            // ground underfoot. Spectator renders keep the clock path.
            let distance = self.player_x.map(|x| join(i)[0] - x);
            if matches!(self.paint[i], Phase::Waiting) && distance.is_some_and(|d| d < -4.) {
                self.paint[i] = Phase::Idle;
            } else if matches!(self.paint[i], Phase::Waiting) && webs[i] < 3
                && distance.is_none_or(|d| d <= 18.)
            {
                self.paint[i] = Phase::Running(now);
            }
            let Some(at) = *start else { continue };
            let t = now.duration_since(at).as_secs_f32();
            if t >= 0.6 {
                *start = None;
                continue;
            }
            // Fixed X of the last jamb, eight units before the join.
            out.front[i] = join(i)[0] - 8.;
            out.strength[i] = 1. - t / 0.6;
        }
        self.present = present;
        // Only the newest destination paints; an older one draws whole.
        if let Some(i) = (0..4).rev().find(|&i| !matches!(self.paint[i], Phase::Idle)) {
            for older in &mut self.paint[..i] {
                *older = Phase::Idle;
            }
            out.paint = Some((i, match self.paint[i] {
                Phase::Running(at) => Some(now.duration_since(at).as_secs_f32()),
                _ => None,
            }));
        }
        out
    }

    fn finish(&mut self, opening: usize) {
        self.paint[opening] = Phase::Idle;
    }
}

/// One fill's timing and shape, from the span of its arrivals.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Run {
    span: f32,
    speed: f32,
    ahead: f32,
    band: f32,
    seed: f32,
}

impl Run {
    /// The fill crosses the span in 2.5 to 4.5 seconds (60 units a
    /// second between). The wire leads it by about 0.45 seconds and the
    /// panels trail it by about 0.25.
    fn new(span: f32, seed: u32) -> Self {
        let span = span.max(1.0);
        let speed = (span + NOISE) / (span / 60.).clamp(2.5, 4.5);
        Self {
            span,
            speed,
            ahead: (speed * 0.45).clamp(6., 40.),
            band: (speed * 0.25).clamp(4., 24.),
            seed: (seed & 0xffff) as f32,
        }
    }

    /// The front's distance once every point is past the band and its
    /// trace has cooled.
    fn end(&self) -> f32 {
        self.span + NOISE + self.band + self.speed * COOL
    }

    /// The uniform rows (`bodies::Formation::reveal` and `shape`)
    /// `elapsed` seconds after the fill started; none once it has ended,
    /// however late the frame.
    fn rows(&self, elapsed: f32) -> Option<([f32; 4], [f32; 4])> {
        let front = self.speed * (elapsed.max(0.) + self.ahead.min(0.));
        (front < self.end()).then_some(([front, self.span, self.speed, self.seed], [self.ahead, self.band, NOISE, 0.]))
    }
}

/// A destination's paint-in: its keys a vertex, by piece id, fixed while
/// its pieces are.
struct Paint {
    slot: u8,
    print: u64,
    run: Run,
    keys: HashMap<String, Arc<[[u8; 2]]>>,
}

/// The pieces' ids and vertex counts, in order (FNV-1a).
fn fingerprint(pieces: &[&Piece]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for p in pieces {
        for b in p.id.bytes().chain([0xff]).chain((p.vertices.len() as u64).to_le_bytes()) {
            h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    h
}

/// The corner class of each vertex (`bodies::RevealKeys`): a face's ring
/// in build order is 0, 1, 3 .. 3, 2. Faces `instance_models::build` left
/// out are skipped; a piece whose faces do not add up is taken as quads.
fn corners(instance: Option<&Instance>, count: usize) -> Vec<u8> {
    let rings: Vec<usize> = instance
        .into_iter()
        .flat_map(|i| i.hulls.iter().flat_map(|h| h.faces.iter()))
        .filter(|f| f.ring.len() >= 3 && ring_normal(&f.ring) != [0.0; 3])
        .map(|f| f.ring.len())
        .collect();
    let rings = if rings.iter().sum::<usize>() == count { rings } else { vec![4; count.div_ceil(4)] };
    let mut out = Vec::with_capacity(count);
    for m in rings {
        out.extend((0..m).map(|v| match v {
            0 => 0,
            1 => 1,
            _ if v == m - 1 => 2,
            _ => 3,
        }));
    }
    out.truncate(count);
    out
}

/// A vertex's key: the square root of its arrival's share of the span,
/// in 128 steps, finer near the join where the player stands.
fn key(arrival: f32, span: f32) -> u8 {
    ((arrival / span).clamp(0., 1.).sqrt() * 127.).round() as u8
}

fn positions(piece: &Piece, groups: &[InstanceGroup]) -> Vec<[f32; 3]> {
    groups
        .get(piece.group)
        .and_then(|g| g.set.models.get(piece.model))
        .and_then(|m| m.model.vertices.get(piece.vertices.clone()))
        .map(|v| v.iter().map(|v| v.position).collect())
        .unwrap_or_default()
}

/// Place `slot`'s paint-in from its pieces, sorted by id.
fn paint(slot: u8, origin: [f32; 2], print: u64, mine: &[&Piece], groups: &[InstanceGroup]) -> Option<Paint> {
    let points: Vec<Vec<[f32; 3]>> = mine.iter().map(|p| positions(p, groups)).collect();
    if points.iter().all(Vec::is_empty) {
        return None;
    }
    let is_ground: Vec<bool> = mine.iter().map(|p| ground(p.id).is_some()).collect();
    let refs: Vec<&[[f32; 3]]> = points.iter().map(Vec::as_slice).collect();
    let arrivals = order::arrivals(origin, &refs, &is_ground);
    let span = arrivals.iter().flatten().copied().filter(|a| a.is_finite()).fold(0., f32::max);
    let run = Run::new(span, print as u32);
    let keys: HashMap<String, Arc<[[u8; 2]]>> = mine
        .iter()
        .zip(&arrivals)
        .map(|(piece, arrivals)| {
            let classes = corners(piece.instance, arrivals.len());
            let keys: Arc<[[u8; 2]]> = arrivals.iter().zip(classes).map(|(&a, class)| [class, key(a, run.span)]).collect();
            (piece.id.to_owned(), keys)
        })
        .collect();
    Some(Paint { slot, print, run, keys })
}

#[derive(Default)]
struct State {
    tracker: Tracker,
    paint: Option<Paint>,
}

impl State {
    /// One frame: the dust rows; the paint-in's keys on its pieces' light
    /// streams (each tagged light's change count moves with them, so the
    /// device uploads it again) and its rows. Nothing else in `groups`
    /// changes. Returns the slot whose water must still be withheld.
    fn step<'a>(
        &mut self,
        generation: u64,
        ground_ids: impl Iterator<Item = &'a str>,
        instance_ids: impl Iterator<Item = &'a str>,
        pieces: &[Piece],
        groups: &mut [InstanceGroup],
        now: Instant,
    ) -> Option<u8> {
        let mask = ground_ids.filter_map(ground).fold(0u8, |bits, i| bits | (1 << i));
        let mut webs = [0u8; 4];
        for slot in instance_ids.filter_map(web) {
            webs[usize::from(slot)] += 1;
        }
        let step = self.tracker.step(generation, mask, webs, now);
        for group in groups.iter_mut().filter(|g| !g.formation.spans.is_empty()) {
            group.formation.front = step.front;
            group.formation.strength = step.strength;
        }
        if let Some(t) = step.launch {
            let mut mine: Vec<_> = pieces.iter().filter(|p| place(p.id).is_some_and(|(s, _)| s == 0)).collect();
            mine.sort_by_key(|p| p.id);
            let print = fingerprint(&mine);
            if self.paint.as_ref().is_none_or(|p| p.slot != 0 || p.print != print) {
                self.paint = Some(Paint::launch(print, generation, &mine));
            }
            if let Some(p) = &self.paint {
                p.apply(p.run.rows(t), pieces, groups);
            }
            // The opening grid settles onto its published heights before
            // the front leaves the pad. Cover the bed with the validated
            // sea then, while the wire and panels keep sweeping outward.
            return (t < SURVEY).then_some(0);
        }
        let mut rows = None;
        match step.paint {
            None => self.paint = None,
            Some((opening, elapsed)) => {
                let slot = opening as u8 + 1;
                let mut mine: Vec<&Piece> = pieces.iter().filter(|p| place(p.id).is_some_and(|(s, _)| s == slot)).collect();
                mine.sort_by(|a, b| a.id.cmp(b.id));
                let print = fingerprint(&mine);
                if self.paint.as_ref().is_none_or(|p| p.slot != slot || p.print != print) {
                    self.paint = paint(slot, join(opening), print, &mine, groups);
                }
                match self.paint.as_ref().map(|p| elapsed.map(|t| p.run.rows(t))) {
                    None => self.tracker.finish(opening),
                    Some(None) => {
                        // Keep the first terrain lattice visible. Never
                        // show the whole destination and then blank it.
                        rows = self.paint.as_ref().and_then(|p| p.run.rows(0.));
                    }
                    Some(Some(Some(r))) => rows = Some(r),
                    Some(Some(None)) => {
                        self.tracker.finish(opening);
                        self.paint = None;
                    }
                }
            }
        }
        let p = self.paint.as_ref()?;
        p.apply(rows, pieces, groups);
        Some(p.slot)
    }
}

impl Paint {
    fn launch(print: u64, generation: u64, mine: &[&Piece]) -> Self {
        // No per-vertex pathfinding on the opening frame. Equal-sized
        // heightfield patches share the same tag array. Only walls need
        // polygon corner classes, so their outlines stay legible.
        let mut grids: HashMap<usize, Arc<[[u8; 2]]>> = HashMap::new();
        let mut keys = HashMap::new();
        for piece in mine {
            let n = piece.vertices.len();
            let tags = if piece.instance.is_none() {
                Arc::clone(grids.entry(n).or_insert_with(|| vec![[0, 0]; n].into()))
            } else {
                corners(piece.instance, n).into_iter().map(|class| [class, 0]).collect()
            };
            keys.insert(piece.id.to_owned(), tags);
        }
        // The provisional grid has no fingerprint. Keep the same phase
        // once the Director supplies the first pieces and their identities.
        Self { slot: 0, print, run: launch_run(generation), keys }
    }

    fn apply(&self, rows: Option<([f32; 4], [f32; 4])>, pieces: &[Piece], groups: &mut [InstanceGroup]) {
        let p = self;
        let stamp = (p.print ^ u64::from(p.slot).rotate_right(8)) | 1;
        let mut runs: Vec<Vec<RevealKeys>> = vec![Vec::new(); groups.len()];
        for piece in pieces {
            if let (Some(keys), Some(run)) = (p.keys.get(piece.id), runs.get_mut(piece.group))
                && keys.len() == piece.vertices.len()
                && !keys.is_empty()
            {
                run.push(RevealKeys { model: piece.model, first: piece.vertices.start, keys: Arc::clone(keys) });
            }
        }
        for (group, run) in groups.iter_mut().zip(runs) {
            if run.is_empty() {
                continue;
            }
            group.formation.keys = run.into();
            for light in &mut group.lights {
                light.rev ^= stamp;
            }
            if let Some((reveal, shape)) = rows {
                group.formation.reveal = reveal;
                group.formation.shape = shape;
            }
        }
    }
}

pub(super) fn frame<'a>(
    map: Option<&str>,
    player_x: Option<f32>,
    local_director: bool,
    ground_ids: impl Iterator<Item = &'a str>,
    instance_ids: impl Iterator<Item = &'a str>,
    pieces: &[Piece],
    groups: &mut Vec<InstanceGroup>,
) -> Option<u8> {
    static STATE: LazyLock<Mutex<State>> = LazyLock::new(Default::default);
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    if !agent::hot::region::is_incursion(map) {
        *state = State::default();
        return None;
    }
    state.tracker.player_x = player_x.filter(|x| x.is_finite());
    let now = Instant::now();
    let generation = render_bridge::native_map_work::generation();
    let withheld = state.step(
        generation,
        ground_ids,
        instance_ids,
        pieces,
        groups,
        now,
    );
    if groups.is_empty()
        && let Some(elapsed) = state.tracker.preview(local_director, now)
    {
        groups.push(survey::grid(generation, elapsed));
    }
    withheld
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// The dust rows of a step with every web standing.
    fn dust(tracker: &mut Tracker, generation: u64, mask: u8, now: Instant) -> ([f32; 4], [f32; 4]) {
        let s = tracker.step(generation, mask, [3; 4], now);
        (s.front, s.strength)
    }

    #[test]
    fn opening_grid_hands_the_same_clock_to_the_first_terrain_only() {
        let t = Instant::now();
        let mut tracker = Tracker::default();
        tracker.step(1, 0, [0; 4], t);
        assert_eq!(tracker.preview(true, t), None);
        tracker.player_x = Some(25.);
        assert_eq!(tracker.preview(true, t), None);
        tracker.player_x = Some(0.);
        assert_eq!(tracker.preview(false, t), None);
        assert_eq!(tracker.preview(true, t), Some(0.));
        let next = t + Duration::from_secs(2);
        let elapsed = tracker.preview(true, next).unwrap();
        let grid = survey::grid(1, elapsed);
        assert!(grid.sections.is_empty());
        assert_eq!(grid.lights[0].light.len(), grid.set.models[0].model.vertices.len());
        let launch = tracker.step(1, 1, [0; 4], next).launch.unwrap();
        assert_eq!(launch, 2.);
        let paint = Paint::launch(87, 1, &[]);
        assert_eq!(paint.run.rows(launch), Some((grid.formation.reveal, grid.formation.shape)));
        tracker.step(1, 0, [0; 4], next);
        assert_eq!(tracker.preview(true, next), None);
        tracker.step(2, 0, [0; 4], next);
        assert_eq!(tracker.preview(true, next), Some(0.));
        let slow = next + Duration::from_secs(12);
        assert_eq!(tracker.preview(true, slow), Some(SURVEY - 2.));
        assert_eq!(tracker.step(2, 1, [0; 4], slow).launch, Some(SURVEY - 2.));
    }

    #[test]
    fn survey_waits_for_the_local_player_then_fills_outward_once() {
        let t = Instant::now();
        let mut tracker = Tracker::default();
        let mut frame = |generation, player, at| {
            tracker.player_x = player;
            tracker.step(generation, 1, [3; 4], t + Duration::from_secs(at)).launch
        };
        assert_eq!(frame(1, None, 0), None);
        assert_eq!(frame(1, Some(0.), 60), Some(0.));
        assert_eq!(frame(1, Some(8.), 65), Some(5.));
        assert_eq!(frame(1, Some(12.), 68), Some(8.));
        assert_eq!(frame(1, Some(0.), 70), None);
        assert_eq!(frame(1, None, 71), None);
        assert_eq!(frame(1, Some(0.), 72), None, "respawn");
        assert_eq!(frame(2, Some(72.), 73), None, "joined down the road");
        assert_eq!(frame(2, Some(0.), 74), None, "return to pad");
        assert_eq!(frame(3, Some(-2.), 75), Some(0.));
        let run = launch_run(123);
        let (start, shape) = run.rows(0.).unwrap();
        assert_eq!(start[0] / start[2], -SURVEY);
        assert_eq!(shape[0], -SURVEY);
        assert_eq!(run.rows(SURVEY).unwrap().0[0], 0.);
        assert!(run.rows(8.25).unwrap().0[0] > CANYON.hypot(96.) + NOISE);
        assert!(run.rows(10.).is_none());
    }

    #[test]
    fn an_early_destination_preempts_the_survey_without_delaying_the_join() {
        let t = Instant::now();
        let mut tracker = Tracker { player_x: Some(0.), ..Default::default() };
        assert_eq!(tracker.step(1, 1, [3; 4], t).launch, Some(0.));
        tracker.player_x = Some(CANYON - 10.);
        let destination = tracker.step(1, 3, [0; 4], t + Duration::from_secs(1));
        assert_eq!(destination.launch, None);
        assert_eq!(destination.paint, Some((0, Some(0.))));
        assert_eq!(tracker.step(1, 1, [3; 4], t + Duration::from_secs(2)).launch, None);
        assert_eq!(tracker.step(2, 3, [0; 4], t + Duration::from_secs(3)).launch, None);
    }

    #[test]
    fn opening_water_returns_at_the_zero_crossing_while_paint_continues() {
        let t = Instant::now();
        for preview in [0., 8.] {
            let mut state = State::default();
            state.tracker.player_x = Some(0.);
            state.tracker.step(1, 0, [0; 4], t);
            assert_eq!(state.tracker.preview(true, t), Some(0.));
            let installed = t + Duration::from_secs_f32(preview);
            let lead = state.tracker.preview(true, installed).unwrap();
            let crossing = SURVEY - lead;
            let mut frame = |seconds| {
                let now = installed + Duration::from_secs_f32(seconds);
                let withheld = state.step(1, ["live.0.ground.0.0"].into_iter(), std::iter::empty(), &[], &mut [], now);
                (withheld, state.paint.is_some())
            };
            assert_eq!(frame(0.), (Some(0), true));
            assert_eq!(frame(crossing - 1. / 30.), (Some(0), true));
            assert_eq!(frame(crossing), (None, true));
            assert_eq!(frame(crossing + 3.), (None, true));
            assert_eq!(frame(crossing + 6.), (None, false));
        }
    }

    #[test]
    fn survey_shares_ground_tags_and_leaves_other_geometry_alone() {
        use native_render::bodies::ModelLight;
        use native_render::model_gpu::vertex_light;
        let all = [cuboid("live.0.hall:0", [0., 0., 0.], [2., 2., 2.])];
        let (_, mut group, _) = super::super::built_groups(1, &all, None, None, &|_| None).remove(0);
        let open = Arc::new(vec![vertex_light(1., 1.); 24]);
        group.lights = vec![ModelLight { model: 0, rev: 5, light: Arc::clone(&open) }];
        let pristine = group.clone();
        let ids = ["live.0.ground.-1.-1", "live.0.ground.0.0", "unrelated"];
        let pieces = ids.iter().enumerate().map(|(i, &id)| Piece {
            id, group: 0, model: 0, vertices: i * 8..i * 8 + 8, instance: None,
        }).collect::<Vec<_>>();
        let t = Instant::now();
        let mut state = State::default();
        state.tracker.player_x = Some(0.);
        let mut frame = |group: &mut InstanceGroup, at| {
            state.step(1, ids.into_iter(), std::iter::empty(), &pieces, std::slice::from_mut(group), t + Duration::from_secs(at))
        };
        assert_eq!(frame(&mut group, 0), Some(0));
        let keys = &group.formation.keys;
        assert_eq!(keys.len(), 2);
        assert!(Arc::ptr_eq(&keys[0].keys, &keys[1].keys));
        assert!(group.formation.reveal[0] < 0.);
        assert_eq!(group.formation.shape[0], -SURVEY);
        assert!(Arc::ptr_eq(&group.lights[0].light, &open));
        assert_eq!(group.set.bodies, pristine.set.bodies);
        assert!(Arc::ptr_eq(&group.set.models[0], &pristine.set.models[0]));
        let mut filling = pristine.clone();
        assert_eq!(frame(&mut filling, 6), None);
        assert!(filling.formation.reveal[0] > 0.);
        assert_eq!(filling.formation.keys.len(), 2);
        let mut late = pristine;
        assert_eq!(frame(&mut late, 12), None);
        assert!(late.formation.keys.is_empty());
        assert_eq!(late.formation.reveal, [0.; 4]);
        assert_eq!(late.lights[0].rev, 5);
    }

    #[test]
    fn only_the_outgoing_webs_and_their_last_jamb_can_shed_dust() {
        assert_eq!(ground("live.0.ground.-1.-3"), Some(0));
        assert_eq!(ground("live.4.ground.31.0"), Some(4));
        for id in [
            "live.1.ground",
            "live.1.ground.7.0.old",
            "live.01.ground.7.0",
            "live.5.ground.0.0",
        ] {
            assert_eq!(ground(id), None);
        }
        for id in [
            "live.0.web.3:0",
            "live.0.web.0:1",
            "live.0.cut.6:0",
            "live.0.door.left:0",
            "live.1.ground.7.0",
            "live.1.vault.6:0",
            "live.1.watch:0",
            "live.2.cut.7:1",
            "live.4.cut.7:0",
            "live.4.web.0:0",
            "live.4.terminal:0",
            "other.1.web.1:0",
        ] {
            assert_eq!(instance(id), None);
        }
        for i in 0..4 {
            assert_eq!(instance(&format!("live.{i}.cut.7:0")), Some(1 + i));
            for j in 0..3 {
                assert_eq!(instance(&format!("live.{i}.web.{j}:0")), Some(5 + i));
                assert_eq!(web(&format!("live.{i}.web.{j}:0")), Some(i));
            }
        }
        assert_eq!(web("live.4.web.0:0"), None);
        assert_eq!(web("live.1.cut.7:0"), None);
    }

    #[test]
    fn a_slow_frame_can_miss_all_cuts_and_still_see_the_jamb_settle() {
        let start = Instant::now();
        let mut tracker = Tracker::default();
        assert_eq!(dust(&mut tracker, 1, 1, start).1, [0.; 4]);
        let mut sample = |ms| dust(&mut tracker, 1, 3, start + Duration::from_millis(ms));
        let (x, a) = sample(0);
        assert_eq!((x[0], a), (216., [1., 0., 0., 0.]));
        let (jamb, half) = sample(300);
        assert_eq!(jamb, x);
        assert_eq!(half, [0.5, 0., 0., 0.]);
        assert!(sample(500).1[0] < half[0]);
        assert_eq!(sample(600), ([0.; 4], [0.; 4]));
        assert_eq!(sample(4000), ([0.; 4], [0.; 4]));
    }

    #[test]
    fn a_streamed_site_waits_for_the_driver_and_never_rewinds() {
        let t = Instant::now();
        let mut tracker = Tracker { player_x: Some(92.), ..Tracker::default() };
        tracker.step(1, 1, [3; 4], t);
        let mut sample = |x, seconds| {
            tracker.player_x = Some(x);
            tracker.step(1, 3, [0; 4], t + Duration::from_secs(seconds)).paint
        };
        assert_eq!(sample(92., 1), Some((0, None)));
        assert_eq!(sample(135., 90), Some((0, None)));
        assert_eq!(sample(206., 91), Some((0, Some(0.))));
        assert_eq!(sample(190., 92), Some((0, Some(1.))));
        assert_eq!(sample(230., 93), Some((0, Some(2.))));
    }

    #[test]
    fn restores_reloads_and_reused_slots_stay_quiet() {
        let mut tracker = Tracker::default();
        let t = Instant::now();
        for (generation, mask) in [(1, 0), (1, 3), (1, 1), (1, 3), (1, 15), (2, 7)] {
            let s = tracker.step(generation, mask, [0; 4], t);
            assert_eq!((s.strength, s.paint.is_none()), ([0.; 4], true), "{generation} {mask}");
        }
        assert_eq!(dust(&mut tracker, 2, 15, t).1, [0., 0., 1., 0.]);
        assert_eq!(dust(&mut tracker, 2, 7, t).1, [0.; 4]);
        assert_eq!(dust(&mut tracker, 2, 15, t).1, [0.; 4]);
        assert_eq!(dust(&mut tracker, 2, 31, t).1, [0., 0., 0., 1.]);
        assert_eq!(dust(&mut tracker, 3, 31, t).1, [0.; 4]);
    }

    #[test]
    fn the_fill_waits_for_the_first_web_and_a_slow_frame_skips_to_its_end() {
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_secs(s);
        let mut tracker = Tracker::default();
        assert!(tracker.step(1, 1, [3; 4], t0).paint.is_none(), "the canyon is a baseline");
        // The destination arrives behind three standing webs: drawn whole.
        assert!(matches!(tracker.step(1, 3, [3; 4], t0).paint, Some((0, None))));
        assert!(matches!(tracker.step(1, 3, [3; 4], at(5)).paint, Some((0, None))));
        // The first web down starts the fill; time runs from that frame.
        assert_eq!(tracker.step(1, 3, [2, 3, 3, 3], at(6)).paint, Some((0, Some(0.))));
        assert_eq!(tracker.step(1, 3, [0, 3, 3, 3], at(8)).paint, Some((0, Some(2.))));
        // Removing either place stops it.
        assert!(tracker.step(1, 2, [0; 4], at(9)).paint.is_none());

        let run = Run::new(240., 7);
        let front = |t: f32| run.rows(t).map(|(r, _)| r[0]);
        assert_eq!(front(0.), Some(0.));
        assert_eq!(run.rows(0.).unwrap().1, [run.ahead, run.band, NOISE, 0.]);
        // A few seconds to cross: every point is filled at 4 seconds.
        assert!((run.speed * 4. - (240. + NOISE)).abs() < 1e-3, "{run:?}");
        assert!(front(1.).unwrap() < front(2.).unwrap());
        // A frame long after the end draws whole: nothing waits on frames.
        assert_eq!(run.rows(4. + run.band / run.speed + COOL + 0.01), None);
        assert_eq!(run.rows(3600.), None);
        assert!(run.rows(4.).is_some(), "the panels and trace still cooling");
        // Small and large destinations stay within a few seconds.
        for span in [0., 20., 600., 4000.] {
            let r = Run::new(span, 0);
            let seconds = (r.span + NOISE) / r.speed;
            assert!((2.5..=4.5).contains(&seconds), "{span}: {seconds}");
        }
    }

    #[test]
    fn corners_outline_every_face_and_keys_are_finer_near_the_join() {
        use agent::hot::instances::{Face, Hull};
        let face = |n: usize| Face {
            ring: (0..n).map(|k| {
                let a = k as f32 * std::f32::consts::TAU / n as f32;
                [a.cos(), a.sin(), 0.]
            }).collect(),
            material: "dev".into(),
        };
        let flat = Face { ring: vec![[0.; 3]; 3], material: "dev".into() };
        let solid = Instance {
            id: "live.1.x:0".into(),
            light: "quick".into(),
            hulls: vec![Hull { faces: vec![face(3), flat, face(4), face(6)], planes: Vec::new() }],
        };
        assert_eq!(corners(Some(&solid), 13), [0, 1, 2, 0, 1, 3, 2, 0, 1, 3, 3, 3, 2]);
        assert_eq!(corners(None, 6), [0, 1, 3, 2, 0, 1], "ground: quads");
        assert_eq!(corners(Some(&solid), 5), [0, 1, 3, 2, 0], "a mismatch: quads");
        assert_eq!((key(0., 100.), key(100., 100.), key(400., 100.)), (0, 127, 127));
        assert_eq!(key(25., 100.), 64, "a quarter of the way is half the keys");
    }

    fn cuboid(id: &str, lo: [f32; 3], hi: [f32; 3]) -> Instance {
        use agent::hot::instances::{Face, Hull};
        let p = |c: usize| -> [f32; 3] { std::array::from_fn(|k| if c >> k & 1 == 0 { lo[k] } else { hi[k] }) };
        let q = |a, b, c, d| Face { ring: vec![p(a), p(b), p(c), p(d)], material: "dev".into() };
        Instance {
            id: id.into(),
            light: "quick".into(),
            hulls: vec![Hull {
                faces: vec![q(4, 5, 7, 6), q(0, 2, 3, 1), q(1, 3, 7, 5), q(0, 4, 6, 2), q(2, 6, 7, 3), q(0, 1, 5, 4)],
                planes: Vec::new(),
            }],
        }
    }

    #[test]
    fn the_paint_changes_only_light_tags_and_rows_never_a_piece_or_its_collision() {
        use native_render::bodies::ModelLight;
        use native_render::model_gpu::vertex_light;
        let all = vec![
            cuboid("live.0.road:0", [0., -5., 0.], [224., 5., 1.]),
            cuboid("live.0.web.0:0", [215., -5., 1.], [215.5, 5., 12.]),
            cuboid("live.0.web.1:0", [218., -5., 1.], [218.5, 5., 12.]),
            cuboid("live.0.web.2:0", [221., -5., 1.], [221.5, 5., 12.]),
            cuboid("live.1.deck:0", [224., -5., 0.], [300., 5., 1.]),
            cuboid("live.1.wall:0", [224., 4., 0.], [300., 5., 12.]),
        ];
        let (mut groups, ranges): (Vec<InstanceGroup>, Vec<_>) =
            super::super::built_groups(1, &all, None, None, &|_| None).into_iter().map(|(_, g, r)| (g, r)).unzip();
        let n = groups[0].set.models[0].model.vertices.len();
        let open = Arc::new(vec![vertex_light(1., 1.); n]);
        groups[0].lights = vec![ModelLight { model: 0, rev: 5, light: Arc::clone(&open) }];
        let before = groups[0].clone();
        let ground = ["live.0.ground.7.0", "live.1.ground.8.0"];
        let t0 = Instant::now();
        let mut state = State::default();
        let mut frame = |groups: &mut Vec<InstanceGroup>, ids: &[&str], grounds: &[&str], now: Instant| {
            let mut fresh = groups.clone();
            fresh[0].lights[0].rev = 5;
            fresh[0].formation = before.formation.clone();
            let pieces: Vec<Piece> = all
                .iter()
                .zip(ranges[0].iter())
                .filter(|(i, _)| ids.contains(&i.id.as_str()))
                .map(|(i, r)| Piece { id: &i.id, group: 0, model: 0, vertices: r.clone(), instance: Some(i) })
                .collect();
            let withheld = state.step(1, grounds.iter().copied(), ids.iter().copied(), &pieces, &mut fresh, now);
            *groups = fresh;
            withheld
        };
        let every: Vec<&str> = all.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(frame(&mut groups, &every[..4], &ground[..1], t0), None);
        assert!(groups[0].formation.keys.is_empty());
        // Installed behind three webs: tagged, wire at the join.
        assert_eq!(frame(&mut groups, &every, &ground, t0), Some(1));
        let g = &groups[0];
        assert_eq!(g.formation.reveal[0], 0.);
        assert!(g.formation.reveal[1] > 0.);
        let tagged: Vec<_> = g.formation.keys.iter().map(|k| (k.first, k.keys.len())).collect();
        let span = |i: usize| (ranges[0][i].start, ranges[0][i].len());
        assert_eq!(tagged, [span(4), span(5)], "only the destination's pieces");
        assert_ne!(g.lights[0].rev, 5, "the tagged stream uploads again");
        // The first web down: the fill runs.
        let cut = [&every[..1], &every[2..]].concat();
        assert_eq!(frame(&mut groups, &cut, &ground, t0 + Duration::from_secs(1)), Some(1));
        assert_eq!(frame(&mut groups, &cut, &ground, t0 + Duration::from_secs(2)), Some(1));
        let g = &groups[0];
        assert!(g.formation.reveal[0] > 0. && g.formation.reveal[1] > 70., "{:?}", g.formation.reveal);
        assert_eq!(g.formation.shape[2], NOISE);
        // The deck's keys rise away from the join.
        let deck = &g.formation.keys[0].keys;
        let model = &g.set.models[0].model;
        let x = |k: usize| model.vertices[ranges[0][4].start + k].position[0];
        let (near, far) = ((0..deck.len()).min_by(|&a, &b| x(a).total_cmp(&x(b))).unwrap(), (0..deck.len()).max_by(|&a, &b| x(a).total_cmp(&x(b))).unwrap());
        assert!(deck[near][1] < deck[far][1]);
        // Every frame: the same models, bodies, light bytes and draw state.
        let same = |g: &InstanceGroup| {
            assert!(Arc::ptr_eq(&g.set.models[0], &before.set.models[0]));
            assert_eq!(g.set.bodies, before.set.bodies);
            assert!(Arc::ptr_eq(&g.lights[0].light, &open));
            assert_eq!(g.formation.spans, before.formation.spans);
            assert_eq!((g.rev, g.depth_offset.is_some()), (before.rev, before.depth_offset.is_some()));
        };
        same(&groups[0]);
        // A slow frame long after: whole again, the stream untagged.
        assert_eq!(frame(&mut groups, &cut, &ground, t0 + Duration::from_secs(60)), None);
        let g = &groups[0];
        assert!(g.formation.keys.is_empty() && g.formation.reveal == [0.; 4]);
        assert_eq!(g.lights[0].rev, 5);
        same(g);
        // The agent's set is untouched: it is only read.
        assert_eq!(all[4].id, "live.1.deck:0");
    }
}
