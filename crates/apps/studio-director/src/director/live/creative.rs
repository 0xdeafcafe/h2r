//! Local composition for both the owner API and unpublished live destinations.
//! Studio brief 723de5383bf16760cbc73f9bbee1a3da9fddffa8fc14a8e5fc9a11973fe9df8f
//! supplies article guidance only. There are no approved cards.
pub mod policy;

use super::{
    gate::{Plan, Sequence},
    place::{self, Design, LIVE_PATCHES, MAX_INDEX, Place},
    watch::{MAX_GAP, Watch},
};
use crate::director::obs::Sample;
use serde_json::{Value, json};

const ATTEMPTS: u32 = 4;
type Signals = [f32; 6];

// Conservative totals, including the opening and all gates even when
// publication removes one. Trying another design never spends capacity.
#[derive(Clone, Copy, Debug, Default, serde::Serialize)]
pub struct Counts {
    patches: usize,
    instances: usize,
}

impl Counts {
    pub fn including(self, place: &Place) -> Result<Self, String> {
        let patches = self.patches + place.patches.len();
        let instances = self.instances + place.instances.len();
        if patches > LIVE_PATCHES || instances > 1024 {
            return Err(format!(
                "route capacity exceeded: {patches}/{LIVE_PATCHES} patches, {instances}/1024 instances"
            ));
        }
        Ok(Self { patches, instances })
    }

    pub fn checked(
        self,
        previous: &Place,
        index: u32,
        plan: &Plan,
    ) -> Result<(Place, Self), String> {
        plan.validate()?;
        let next = place::build(index, &plan.design)?;
        place::seam(previous, &next)?;
        let counts = self.including(&next)?;
        Ok((next, counts))
    }
}

/// Simpler designs a slot falls back to, tried in turn, when its proposal
/// can't be placed or published.
pub const FALLBACK_TRIES: usize = 3;

/// The fallback ladder for `slot` after the committed legs in `history`
/// (empty before the first leg): fixed terrain controls (`[128; 8]`) on
/// the gorge, then the ridge, then the seafront, compact before wide. The
/// gorge reserve is the known-good one; each later rung changes the
/// environment or the scale. Only designs that keep the route rules are
/// offered, and at least three always do.
pub fn fallbacks(slot: u32, history: &[Design], menu: super::MenuOptions) -> Vec<Plan> {
    use place::{Environment, Kind, Scale};
    let rungs = [Scale::Compact, Scale::Wide].into_iter().flat_map(|scale| {
        [
            (Environment::Gorge, Kind::Freight),
            (Environment::Ridge, Kind::Landing),
            (Environment::Seafront, Kind::Shore),
        ]
        .map(|(environment, kind)| (environment, kind, scale))
    });
    let mut plans: Vec<_> = rungs
        .filter_map(|(environment, kind, scale)| {
            let mut plan = Plan::default();
            plan.design = Design {
                environment: Some(environment),
                kind,
                scale,
                shape: Some([128; 8]),
                ..Design::default()
            };
            menu.apply(slot, &mut plan, None);
            policy::route_allows(&plan.design, slot, history).then_some(plan)
        })
        .collect();
    // A forced coast tries its seafront first, so destination 2 can still
    // raise the island after a fallback.
    if menu.forces_coast() && slot == 1 {
        plans.sort_by_key(|p| p.design.environment != Some(Environment::Seafront));
    }
    plans.truncate(FALLBACK_TRIES);
    plans
}

pub fn opening(seed: u32) -> Result<(Place, Design), String> {
    let mut rejected = Vec::new();
    for attempt in 0..ATTEMPTS {
        let (design, receipt) = policy::opening(seed, attempt);
        match place::opening(design) {
            Ok(mut place) => {
                place.report["policy"] = receipt;
                place.report["rejections"] = json!(rejected);
                return Ok((place, design));
            }
            Err(reason) => rejected.push(reason),
        }
    }
    Err(format!("opening rejected all proposals: {rejected:?}"))
}

pub fn compose(p: &Value) -> Result<Value, String> {
    let seed = p["seed"]
        .as_u64()
        .and_then(|n| u32::try_from(n).ok())
        .ok_or("seed must be an unsigned 32-bit integer")?;
    let rows = p["signals"]
        .as_array()
        .filter(|rows| (1..=MAX_INDEX as usize).contains(&rows.len()))
        .ok_or_else(|| format!("signals must contain 1..={MAX_INDEX} rows"))?;
    // Check the entire request before fitting or solving even the canyon.
    let mut inputs = Vec::with_capacity(rows.len());
    for (i, row) in rows.iter().enumerate() {
        let values = row
            .as_array()
            .filter(|v| v.len() == 6)
            .ok_or_else(|| format!("signals[{i}] must contain six numbers"))?;
        let mut signals = [0.; 6];
        for (j, value) in values.iter().enumerate() {
            signals[j] = value
                .as_f64()
                .filter(|v| (0.0..=1.0).contains(v))
                .ok_or_else(|| format!("signals[{i}][{j}] must be a number in [0,1]"))?
                as f32;
        }
        inputs.push(signals);
    }
    let (mut previous, start) = opening(seed)?;
    let opening_report = previous.report.clone();
    let mut counts = Counts::default().including(&previous)?;
    let mut history = Vec::new();
    let mut last_task = None;
    let mut journey = Vec::new();
    for signals in inputs {
        let index = history.len() as u32 + 1;
        let mut rejections = Vec::new();
        let mut accepted = None;
        for attempt in 0..ATTEMPTS {
            let (plan, receipt) = policy::propose_with_menu(
                seed,
                index,
                signals,
                if history.is_empty() { std::slice::from_ref(&start) } else { &history },
                attempt,
                super::MenuOptions::default(),
                last_task,
            );
            match counts.checked(&previous, index, &plan) {
                Ok((next, total)) => {
                    counts = total;
                    accepted = Some((plan, receipt, attempt, next));
                    break;
                }
                Err(reason) => rejections.push(json!({"attempt":attempt,"reason":reason})),
            }
        }
        // Rebuild the slot from a simpler design before giving up the run.
        let mut fallback = None;
        if accepted.is_none() {
            let menu = super::MenuOptions::default();
            for (rung, plan) in fallbacks(index, &history, menu).into_iter().enumerate() {
                match counts.checked(&previous, index, &plan) {
                    Ok((next, total)) => {
                        counts = total;
                        fallback = Some(rung);
                        accepted = Some((plan, Value::Null, ATTEMPTS, next));
                        break;
                    }
                    Err(reason) => rejections.push(json!({"fallback":rung,"reason":reason})),
                }
            }
        }
        let (plan, receipt, attempt, next) = accepted.ok_or_else(|| {
            format!(
                "destination {index} rejected all proposals and fallbacks: {}",
                json!(rejections)
            )
        })?;
        journey.push(
            json!({"index":index,"signals":signals,"plan":plan,"report":next.report,
            "policy":receipt,"attempt":attempt,"fallback":fallback,"rejections":rejections,"seam_checked":true}),
        );
        history.push(plan.design);
        last_task = Some(plan.sequence);
        previous = next;
    }
    Ok(json!({"source":"neural","seed":seed,"traversal":true,"opening":opening_report,"journey":journey,"counts":counts}))
}

// Interpolate the actual fork. Which route is high depends on the solved
// layout. A compass direction, a point on a ramp or a merged road says nothing.
fn road_offset(place: &Place, [x, y, z]: [f32; 3]) -> Option<(bool, f32)> {
    let lane = |line: &[[f32; 3]]| {
        let segment = line.windows(2).find(|p| p[0][0] <= x && x <= p[1][0])?;
        let [a, b, c] = segment[0];
        let [d, e, f] = segment[1];
        let t = (x - a) / (d - a);
        Some((b + t * (e - b), c + t * (f - c)))
    };
    let (a, za) = lane(&place.waypoints)?;
    let (b, zb) = lane(&place.alternative)?;
    if (a - b).abs() < 10. || (za - zb).abs() < 0.25 {
        return None;
    }
    let (near, floor, other) = if (a - y).abs() < (b - y).abs() {
        (a, za, zb)
    } else {
        (b, zb, za)
    };
    ((near - y).abs() <= 5. && (floor - z).abs() <= 2.).then_some((floor > other, y - near))
}

#[derive(Default)]
struct Evidence {
    // Tick of the last valid sample, position of the last counted step.
    anchor: Option<(u64, [f32; 3], bool)>,
    high: f32,
    low: f32,
    vehicle: f32,
    foot: f32,
    exploring: f32,
    yard: bool,
    deck: bool,
    returned: bool,
}

impl Evidence {
    fn signals(&self) -> Signals {
        // Withhold a vote until a few world units of travel rule out jitter.
        let share = |a: f32, b: f32| if a + b >= 3. { a / (a + b) } else { 0.5 };
        [
            share(self.high, self.low),
            share(self.vehicle, self.foot),
            (self.exploring / 32.).min(1.),
            u8::from(self.yard) as f32,
            u8::from(self.deck) as f32,
            u8::from(self.returned) as f32,
        ]
    }

    fn sample(
        &mut self,
        place: &Place,
        watch: &Watch,
        sample: &Sample,
        forced: bool,
        encounter: &Value,
    ) {
        let Some(pos) = sample
            .pos
            .filter(|p| !sample.dead && !forced && p[0] >= place.entry[0] && p[0] < place.reveal_x)
        else {
            self.anchor = None;
            return;
        };
        // Watch alone qualifies a visit, including the shorter return after
        // a real departure. Never accumulate dwell from distance or wall time.
        if let Some((zone, returning)) = watch.interest() {
            self.yard |= zone == "yard";
            self.deck |= matches!(zone, "deck" | "rim");
            self.returned |= returning;
        }
        let Some((tick, old, seated)) = self.anchor.replace((sample.tick, pos, sample.in_vehicle))
        else {
            return;
        };
        let dt = sample.tick.saturating_sub(tick);
        let distance = (pos[0] - old[0]).hypot(pos[1] - old[1]);
        if seated != sample.in_vehicle
            || !(1..=MAX_GAP).contains(&dt)
            || distance > dt as f32 * 1.5 + 0.5
        {
            return;
        }
        if distance < 0.5 {
            self.anchor = Some((sample.tick, old, seated));
            return;
        }
        if seated {
            self.vehicle += distance;
        } else {
            self.foot += distance;
            if discretionary(place, old, pos, encounter) {
                self.exploring += distance;
            }
        }
        // Both samples must follow the same road. Measure lateral drift
        // relative to its bends, so a crossing doesn't vote for a lane
        // but winding along it in either direction does.
        let progress = (pos[0] - old[0]).abs();
        if let Some((high, offset)) = road_offset(place, pos)
            && let Some((was_high, previous)) = road_offset(place, old)
            && high == was_high
            && progress > (offset - previous).abs()
        {
            if high {
                self.high += progress;
            } else {
                self.low += progress;
            }
        }
    }
}

// Keep mode share and road choice on required walks. Only credit exploration
// away from the order. The approach bends and the dispatch ramps can lead
// away from the control even while the player follows the shortest route.
fn discretionary(place: &Place, old: [f32; 3], pos: [f32; 3], status: &Value) -> bool {
    if status.is_null() || status["objective_complete"] == true {
        return true;
    }
    let away = |goal: [f32; 3]| {
        let distance = |p: [f32; 3]| (p[0] - goal[0]).hypot(p[1] - goal[1]);
        distance(pos) > distance(old)
    };
    let either = status["sequence"] == "either";
    let yard = either || status["objective"] == "yard";
    let deck = either || status["objective"] == "deck";
    if (!yard && !deck) || (yard && !away(place.yard)) || (deck && !away(place.deck)) {
        return false;
    }
    // Both branches feed the yard. A relay can require the same dispatch
    // access in reverse. Exclude its whole footprint, including the back stair.
    let [x, y, _] = place.deck;
    let ramp_start = place.to_deck.iter().map(|q| q[0]).fold(x, f32::min);
    let on_route = |p: [f32; 3]| {
        (p[0] <= place.yard[0]
            && [&place.waypoints, &place.alternative]
                .iter()
                .any(|line| line.iter().any(|q| (p[0] - q[0]).hypot(p[1] - q[1]) <= 6.)))
            || ((ramp_start - 4.0..=x + 14.).contains(&p[0])
                && (-5.0..=y.abs() + 12.).contains(&(p[1] * y.signum())))
    };
    !on_route(old) && !on_route(pos)
}

#[derive(Default)]
pub struct Director {
    pub opening: Option<Design>,
    pub menu: super::MenuOptions,
    pub history: Vec<Design>,
    last_task: Option<Sequence>,
    evidence: Evidence,
    last: Option<(Signals, u64)>,
    motion_rounds: u32,
    saw_fork: bool,
    attempt: u32,
}

impl Director {
    pub fn new(menu: super::MenuOptions) -> Self {
        Self {
            menu,
            ..Self::default()
        }
    }

    pub fn sample(
        &mut self,
        place: &Place,
        watch: &Watch,
        sample: &Sample,
        forced: bool,
        encounter: &Value,
    ) {
        self.evidence
            .sample(place, watch, sample, forced, encounter);
    }

    pub fn interrupt(&mut self) {
        self.evidence.anchor = None;
    }

    pub fn commit(&mut self, plan: &Plan) {
        self.history.push(plan.design);
        self.begin_visit(plan);
    }

    pub fn begin_visit(&mut self, plan: &Plan) {
        self.last_task = Some(plan.sequence);
        self.evidence = Evidence::default();
        self.last = None;
        self.motion_rounds = 0;
        self.saw_fork = false;
        self.attempt = 0;
    }

    pub fn signals(&self) -> Signals {
        self.evidence.signals()
    }

    // One proposal per observation at most. A failed geometry check spends
    // one attempt and keeps the previous checked destination in reserve.
    pub fn propose(&mut self, seed: u32, tick: u64) -> Option<(Plan, Value)> {
        let signals = self.signals();
        // Eight rounds at most. Reserve one for the first fork and three
        // for independent yard, deck and return evidence. These bits latch.
        let fork = !self.saw_fork && self.evidence.high + self.evidence.low >= 3.;
        let visit = self.last.is_some_and(|(last, _)| signals[3..] != last[3..]);
        let motion = self.motion_rounds < 4
            && self.last.is_none_or(|(last, when)| {
                tick.saturating_sub(when) >= 30
                    && signals.iter().zip(last).any(|(a, b)| (a - b).abs() >= 0.2)
            });
        if visit || fork || motion {
            self.saw_fork |= fork;
            self.motion_rounds += u32::from(!visit && !fork);
            self.last = Some((signals, tick));
            self.attempt = 0;
        }
        if self.attempt >= ATTEMPTS || self.history.len() >= MAX_INDEX as usize {
            return None;
        }
        let index = self.history.len() as u32 + 1;
        Some(policy::propose_with_menu(
            seed,
            index,
            signals,
            if self.history.is_empty() { self.opening.as_slice() } else { &self.history },
            self.attempt,
            self.menu,
            self.last_task,
        ))
    }

    pub fn applied(&mut self, accepted: bool) {
        self.attempt = if accepted { ATTEMPTS } else { self.attempt + 1 };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use place::{Environment, Scale};

    #[test]
    fn every_fallback_rung_builds_at_every_slot_and_keeps_the_route_rules() {
        let leg = |environment| Design {
            environment: Some(environment),
            shape: Some([128; 8]),
            ..Design::default()
        };
        let (gorge, ridge, seafront) = (
            leg(Environment::Gorge),
            leg(Environment::Ridge),
            leg(Environment::Seafront),
        );
        let menu = super::super::MenuOptions::default();
        let mut built = std::collections::BTreeSet::new();
        for history in [
            &[][..],
            &[gorge][..],
            &[ridge][..],
            &[seafront][..],
            &[ridge, gorge, seafront][..],
            &[gorge, ridge, gorge][..],
        ] {
            let slot = history.len() as u32 + 1;
            let ladder = fallbacks(slot, history, menu);
            assert_eq!(ladder.len(), FALLBACK_TRIES, "after {history:?}");
            for plan in &ladder {
                assert!(policy::route_allows(&plan.design, slot, history));
                let place = place::build(slot, &plan.design)
                    .unwrap_or_else(|e| panic!("slot {slot} {:?}: {e}", plan.design));
                if slot == 1 {
                    place::seam(&opening(7).unwrap().0, &place).unwrap();
                }
                built.insert(format!("{:?}", (plan.design.environment, plan.design.scale)));
            }
            // Each rung changes the environment or the scale.
            for pair in ladder.windows(2) {
                let [a, b] = [&pair[0].design, &pair[1].design];
                assert!(a.environment != b.environment || a.scale != b.scale);
            }
        }
        assert!(built.len() >= 4, "{built:?}");
        let first = fallbacks(1, &[], menu)[0].design;
        assert_eq!(
            (first.environment, first.scale),
            (Some(Environment::Gorge), Scale::Compact)
        );
    }

    // Seeds 7, 4242 and 123 broke the route rules on 2026-12-18: islands
    // after a gorge or ridge, and a near-identical ridge at legs 1 and 4.
    #[test]
    fn reported_seeds_compose_routes_that_keep_the_rules() {
        for seed in [7, 123, 4242] {
            let report = compose(&json!({"seed":seed,"signals":[
                [0.5,0.5,0,0,0,0], [1,1,0,0,0,0], [0.5,0.3,0.7,0,1,0], [0,1,0,1,0,1]
            ]}))
            .unwrap();
            let legs: Vec<Design> = report["journey"]
                .as_array()
                .unwrap()
                .iter()
                .map(|leg| serde_json::from_value(leg["plan"]["design"].clone()).unwrap())
                .collect();
            let envs: Vec<_> = legs.iter().map(|d| d.environment.unwrap()).collect();
            for i in 1..legs.len() {
                assert_ne!(envs[i], envs[i - 1], "seed {seed}: {envs:?}");
                if envs[i] == Environment::Island {
                    assert_eq!(envs[i - 1], Environment::Seafront, "seed {seed}: {envs:?}");
                    // Its mainland yard stands apart from the seafront's.
                    assert_ne!(policy::template(&legs[i]), policy::template(&legs[i - 1]), "seed {seed}");
                }
            }
            assert_ne!(envs[0], Environment::Island);
            let (first, last) = (&legs[0], &legs[3]);
            assert!(
                first.environment != last.environment
                    || policy::template(first) != policy::template(last),
                "seed {seed}: {legs:?}"
            );
        }
    }

    #[test]
    fn walking_an_order_counts_as_travel_but_exploration_requires_a_detour() {
        let place = place::build(1, &Design::default()).unwrap();
        let [x, _, z] = place.yard;
        let walk = |from, to, status: &Value| {
            let mut evidence = Evidence::default();
            for (tick, pos) in [(0, from), (6, to)] {
                let sample = Sample {
                    tick,
                    pos: Some(pos),
                    dead: false,
                    in_vehicle: false,
                };
                evidence.sample(&place, &Watch::default(), &sample, false, status);
            }
            evidence.signals()
        };
        let order = json!({"objective":"yard","objective_complete":false});
        let direct = walk([x - 12., 0., z], [x - 8., 0., z], &order);
        assert_eq!(direct[1], 0.);
        assert_eq!(direct[2], 0.);
        let deck = json!({"objective":"deck","sequence":"relay","objective_complete":false});
        // The front route initially turns away from dispatch.
        assert_eq!(walk([x, 0., z], [x - 6., 3., z], &deck)[2], 0.);
        let either = json!({"objective":"deck","sequence":"either","objective_complete":false});
        assert_eq!(walk([x + 20., -22., z], [x + 16., -22., z], &either)[2], 0.);
        assert!(walk([x + 16., -22., z], [x + 20., -22., z], &order)[2] > 0.);
        assert!(
            walk(
                [x - 12., 0., z],
                [x - 8., 0., z],
                &json!({"objective_complete":true})
            )[2] > 0.
        );
    }

    #[test]
    fn both_route_limits_are_inclusive_and_rejected_places_cost_nothing() {
        let canyon = place::canyon().unwrap();
        let before = Counts {
            patches: 256 - canyon.patches.len(),
            instances: 1024 - canyon.instances.len(),
        };
        let patch_over = Counts {
            patches: before.patches + 1,
            ..before
        };
        let instance_over = Counts {
            instances: before.instances + 1,
            ..before
        };
        assert!(
            patch_over
                .including(&canyon)
                .unwrap_err()
                .contains("257/256 patches")
        );
        assert!(
            instance_over
                .including(&canyon)
                .unwrap_err()
                .contains("1025/1024 instances")
        );
        assert_eq!(
            json!(before.including(&canyon).unwrap()),
            json!({"patches":256,"instances":1024})
        );
    }

    #[test]
    fn fork_credit_requires_progress_on_the_same_lane_in_either_direction() {
        let canyon = place::canyon().unwrap();
        let travel = |from, to| {
            let mut evidence = Evidence::default();
            for (tick, pos) in [(0, from), (6, to)] {
                let sample = Sample {
                    tick,
                    pos: Some(pos),
                    dead: false,
                    in_vehicle: false,
                };
                evidence.sample(&canyon, &Watch::default(), &sample, false, &Value::Null);
            }
            evidence
        };
        // Even sideways steps entirely on the rim, or cutting diagonally
        // across it, count only as foot exploration.
        for (from, to) in [
            ([88., 20., 9.], [88., 28., 9.]),
            ([88., 20., 9.], [92., 28., 9.]),
            ([84., 18., 9.], [88., 24., 9.]),
            ([88., -24., 1.], [88., -32., 1.]),
        ] {
            let evidence = travel(from, to);
            assert!(evidence.foot > 0.);
            assert_eq!(evidence.high + evidence.low, 0.);
            assert_eq!(evidence.signals()[0], 0.5);
        }
        for (lane, share) in [(&canyon.waypoints, 1.), (&canyon.alternative, 0.)] {
            let (a, b) = (lane[15], lane[16]);
            for evidence in [travel(a, b), travel(b, a)] {
                assert_eq!(evidence.high + evidence.low, 4.);
                assert_eq!(evidence.signals()[0], share);
            }
        }
    }

    #[test]
    fn a_settled_lookout_visit_informs_high_place_interest_without_road_motion() {
        let canyon = place::canyon().unwrap();
        let mut director = Director::default();
        let mut watch = Watch::default();
        for tick in (0..=120).step_by(6) {
            let sample = Sample {
                tick,
                pos: Some(canyon.deck),
                dead: false,
                in_vehicle: false,
            };
            watch.sample(&sample, "rim", false);
            director.sample(&canyon, &watch, &sample, false, &Value::Null);
            assert_eq!(
                director.signals(),
                [0.5, 0.5, 0., 0., if tick == 120 { 1. } else { 0. }, 0.]
            );
        }
    }

    #[test]
    fn slow_steps_accumulate_without_counting_jitter_gaps_or_stalls() {
        let canyon = place::canyon().unwrap();
        let mut director = Director::default();
        let mut watch = Watch::default();
        let mut step = |tick, x, vehicle, forced| {
            let sample = Sample {
                tick,
                pos: Some([x, 24., 9.]),
                dead: false,
                in_vehicle: vehicle,
            };
            watch.sample(&sample, "yard", forced);
            director.sample(&canyon, &watch, &sample, forced, &Value::Null);
            director.signals()
        };
        let neutral = [0.5, 0.5, 0., 0., 0., 0.];
        for tick in 0..=140 {
            let x = 80. + (tick % 2) as f32 * 0.1;
            assert_eq!(step(tick, x, true, false), neutral);
        }
        for tick in 141..=280 {
            assert_eq!(step(tick, 80., false, true), neutral);
        }
        assert_eq!(step(281, 80., false, false), neutral);
        assert_eq!(step(360, 85., false, false), neutral);
        // 1.5 wu/s at 30 Hz, with each individual step below the jitter floor.
        for tick in 361..=440 {
            step(tick, 85. + (tick - 360) as f32 / 20., false, false);
        }
        let signals = director.signals();
        assert_eq!(&signals[..2], &[1., 0.]);
        assert!((0.10..=0.13).contains(&signals[2]));
        assert_eq!(&signals[3..], &[0.; 3]);
    }

    #[test]
    fn voluntary_interest_requires_a_real_visit_and_departure() {
        let canyon = place::canyon().unwrap();
        let mut director = Director::default();
        let mut watch = Watch::default();
        for tick in (0..=192).step_by(6) {
            let away = (126..=156).contains(&tick);
            let sample = Sample {
                tick,
                pos: Some(if away { [130., 0., 4.] } else { canyon.yard }),
                dead: false,
                in_vehicle: false,
            };
            watch.sample(&sample, if away { "road" } else { "yard" }, false);
            director.sample(&canyon, &watch, &sample, false, &Value::Null);
            let signals = director.signals();
            assert_eq!(signals[3] == 1., tick >= 120);
            assert_eq!(signals[4], 0.);
            assert_eq!(signals[5] == 1., tick >= 192);
        }
    }

    #[test]
    fn motion_cannot_spend_fork_or_visit_rounds_and_rejections_are_bounded() {
        let mut director = Director::default();
        for n in 0..4 {
            director.evidence.exploring = n as f32 * 8.;
            assert!(director.propose(1, n * 30).is_some());
            director.applied(true);
        }
        director.evidence.exploring = 32.;
        assert!(director.propose(1, 120).is_none());
        director.evidence.low = 4.;
        assert!(director.propose(1, 121).is_some());
        director.applied(true);
        director.evidence.yard = true;
        assert!(director.propose(1, 122).is_some());
        director.applied(true);
        director.evidence.deck = true;
        assert!(director.propose(1, 123).is_some());
        director.applied(true);
        director.evidence.returned = true;
        for i in 0..ATTEMPTS {
            let (_, receipt) = director.propose(1, 124 + u64::from(i)).unwrap();
            assert_eq!(receipt["attempt"], i);
            director.applied(false);
        }
        assert!(director.propose(1, 200).is_none());
        assert!(director.history.is_empty());
    }
}
