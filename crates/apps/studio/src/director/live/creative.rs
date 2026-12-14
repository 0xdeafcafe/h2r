//! Local composition for both the owner API and unpublished live destinations.
//! Studio brief 723de5383bf16760cbc73f9bbee1a3da9fddffa8fc14a8e5fc9a11973fe9df8f
//! supplies article guidance only. There are no approved cards.
pub(super) mod policy;

use super::{
    gate::Plan,
    place::{self, Design, MAX_INDEX, Place},
    watch::{MAX_GAP, Watch},
};
use crate::director::expedition::driver::Sample;
use serde_json::{Value, json};

const ATTEMPTS: u32 = 4;
type Signals = [f32; 6];

// Conservative totals, including the opening and all gates even when
// publication removes one. Trying another design never spends capacity.
#[derive(Clone, Copy, Debug, Default, serde::Serialize)]
pub(super) struct Counts {
    patches: usize,
    instances: usize,
}

impl Counts {
    pub fn including(self, place: &Place) -> Result<Self, String> {
        let patches = self.patches + place.patches.len();
        let instances = self.instances + place.instances.len();
        if patches > 256 || instances > 1024 {
            return Err(format!(
                "route capacity exceeded: {patches}/256 patches, {instances}/1024 instances"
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

pub(super) fn compose(p: &Value) -> Result<Value, String> {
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
    let mut previous = place::canyon()?;
    let mut counts = Counts::default().including(&previous)?;
    let mut history = Vec::new();
    let mut journey = Vec::new();
    for signals in inputs {
        let index = history.len() as u32 + 1;
        let mut rejections = Vec::new();
        let mut accepted = None;
        for attempt in 0..ATTEMPTS {
            let (plan, receipt) = policy::propose(seed, index, signals, &history, attempt);
            match counts.checked(&previous, index, &plan) {
                Ok((next, total)) => {
                    counts = total;
                    accepted = Some((plan, receipt, attempt, next));
                    break;
                }
                Err(reason) => rejections.push(json!({"attempt":attempt,"reason":reason})),
            }
        }
        let (plan, receipt, attempt, next) = accepted.ok_or_else(|| {
            format!(
                "destination {index} rejected all proposals: {}",
                json!(rejections)
            )
        })?;
        journey.push(
            json!({"index":index,"signals":signals,"plan":plan,"report":next.report,
            "policy":receipt,"attempt":attempt,"rejections":rejections,"seam_checked":true}),
        );
        history.push(plan.design);
        previous = next;
    }
    Ok(json!({"source":"neural","seed":seed,"traversal":true,"journey":journey,"counts":counts}))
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
            (self.foot / 32.).min(1.),
            u8::from(self.yard) as f32,
            u8::from(self.deck) as f32,
            u8::from(self.returned) as f32,
        ]
    }

    fn sample(&mut self, place: &Place, watch: &Watch, sample: &Sample, forced: bool) {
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

#[derive(Default)]
pub(super) struct Director {
    pub history: Vec<Design>,
    evidence: Evidence,
    last: Option<(Signals, u64)>,
    motion_rounds: u32,
    saw_fork: bool,
    attempt: u32,
}

impl Director {
    pub fn sample(&mut self, place: &Place, watch: &Watch, sample: &Sample, forced: bool) {
        self.evidence.sample(place, watch, sample, forced);
    }

    pub fn interrupt(&mut self) {
        self.evidence.anchor = None;
    }

    pub fn commit(&mut self, design: Design) {
        self.history.push(design);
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
        Some(policy::propose(
            seed,
            index,
            signals,
            &self.history,
            self.attempt,
        ))
    }

    pub fn applied(&mut self, accepted: bool) {
        self.attempt = if accepted { ATTEMPTS } else { self.attempt + 1 };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
                evidence.sample(&canyon, &Watch::default(), &sample, false);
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
            director.sample(&canyon, &watch, &sample, false);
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
            director.sample(&canyon, &watch, &sample, forced);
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
            director.sample(&canyon, &watch, &sample, false);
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
            director.evidence.foot = n as f32 * 8.;
            assert!(director.propose(1, n * 30).is_some());
            director.applied(true);
        }
        director.evidence.foot = 32.;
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
