//! Springs. Time goes in fixed steps, so the pose does not depend on how
//! often a frame is drawn.

use crate::pulse::Pulse;

/// The most often he asks to be drawn, in seconds between two frames.
pub const FRAME: f32 = 1.0 / 30.0;

const STEP: f32 = 1.0 / 120.0;
/// How long one beat of his light takes, in seconds.
const BEAT: f64 = 1.6;
/// The longest a single call moves him: after a stall he does not race.
const LONGEST: f32 = 0.25;
/// He may look round once in each stretch of this many seconds.
const GLANCES: f64 = 9.0;
/// This long after anybody had to do with him he sends out no more rings by
/// himself, only while he thinks or flies.
const ALONE: f32 = 60.0;
/// He flies, and does not only settle, from this many points a second.
const FLIES: f32 = 90.0;
/// How long one look round takes.
const GLANCE: f32 = 2.6;
/// How far his float takes him from his place, right and down, in points.
pub const FLOAT: [f32; 2] = [2.6, 4.6];

/// What his eye says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mood {
    #[default]
    Calm,
    /// It flickers with the words.
    Speaking,
    /// His eye narrows.
    Thinking,
    /// It is red.
    Wrong,
}

/// What is asked of him now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Want {
    /// Where his middle belongs, in points.
    pub at: [f32; 2],
    /// What he looks at. None is the person.
    pub look: Option<[f32; 2]>,
    pub mood: Mood,
    /// The pointer is on him: his light comes up.
    pub met: bool,
    /// He hovers beside a control and means it: his light beats.
    pub points: bool,
    /// The system's Reduce Motion: he is where he belongs, and still.
    pub still: bool,
    /// His window is behind another, or put away: he stops as he is.
    pub away: bool,
    /// Somebody drags him: he keeps up with the pointer.
    pub carried: bool,
}

/// How he is now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub at: [f32; 2],
    /// Turned to the right, nodded down and leaning over, in radians.
    pub yaw: f32,
    pub pitch: f32,
    pub roll: f32,
    /// The light in his eye, 0 to about 1.2.
    pub glow: f32,
    /// How wide his eye is open, 0 to 1: it narrows as he thinks.
    pub open: f32,
    /// How red it is, 0 to 1.
    pub red: f32,
    /// How far the float has him from his place: his shadow goes the other
    /// way.
    pub float: [f32; 2],
}

#[derive(Clone, Copy, Debug, Default)]
struct Spring {
    x: f32,
    v: f32,
}

impl Spring {
    /// `speed` is how fast it answers, `damp` 1 is without overshoot.
    fn step(&mut self, to: f32, speed: f32, damp: f32) {
        let a = speed * speed * (to - self.x) - 2.0 * damp * speed * self.v;
        self.v += a * STEP;
        self.x += self.v * STEP;
    }

    fn put(&mut self, to: f32) {
        *self = Self { x: to, v: 0.0 };
    }
}

/// His springs.
#[derive(Clone, Debug, Default)]
pub struct Body {
    at: [Spring; 2],
    yaw: Spring,
    pitch: Spring,
    roll: Spring,
    glow: Spring,
    open: Spring,
    red: Spring,
    /// How much he floats: none as he comes, and none held still.
    sway: Spring,
    /// In double: he hangs there all day, and a step must not get lost.
    time: f64,
    left: f32,
    want: Option<Want>,
    pulse: Pulse,
    /// How long nobody had to do with him, in seconds, and whether he flies.
    alone: f32,
    flies: bool,
}

impl Body {
    /// Go on by `dt` seconds towards `want`, and say how he is.
    pub fn step(&mut self, want: Want, dt: f32) -> Pose {
        let first = self.want.is_none();
        self.want = Some(want);
        if first || want.still {
            self.rest_at(&want);
            return self.pose();
        }
        if want.away {
            return self.pose();
        }
        self.left += dt.clamp(0.0, LONGEST);
        while self.left >= STEP {
            self.left -= STEP;
            self.once(&want);
        }
        self.pose()
    }

    /// Whether he floats, and wants another picture of himself. He never
    /// stops of his own accord.
    pub fn moves(&self) -> bool {
        self.want.is_some_and(|w| !w.still && !w.away)
    }

    /// Go on by `dt` with nothing new asked.
    pub fn drift(&mut self, dt: f32) -> Option<Pose> {
        self.want.map(|want| self.step(want, dt))
    }

    /// How long he has been there, in seconds: the clock of his beam.
    pub fn time(&self) -> f32 {
        (self.time % 3600.0) as f32
    }

    /// How far up his light is in its beat, 0 to 1, for the line round what
    /// he means. Held still it stays up.
    pub fn beat(&self) -> f32 {
        if self.want.is_some_and(|w| w.still) {
            return 1.0;
        }
        (0.5 - 0.5 * (self.time * std::f64::consts::TAU / BEAT).cos()) as f32
    }

    /// The rings that go out from him. Held still he has none.
    pub fn pulse(&self) -> &Pulse {
        &self.pulse
    }

    /// Let him come in from `from`, instead of being there at once.
    pub fn enter(&mut self, from: [f32; 2], want: Want) {
        self.want = Some(want);
        self.rest_at(&want);
        if !want.still {
            self.at[0].put(from[0]);
            self.at[1].put(from[1]);
        }
    }

    fn aims(&self, want: &Want) -> [f32; 2] {
        let Some(look) = want.look else { return [0.0, 0.0] };
        let [dx, dy] = [look[0] - self.at[0].x, look[1] - self.at[1].x];
        // The person sits this far in front of the glass, in points.
        [(dx / 420.0).atan().clamp(-1.1, 1.1), (dy / 420.0).atan().clamp(-0.6, 0.6)]
    }

    fn eye(want: &Want) -> [f32; 3] {
        let [glow, open, red] = match want.mood {
            Mood::Calm => [0.8, 0.85, 0.0],
            Mood::Speaking => [1.0, 1.0, 0.0],
            Mood::Thinking => [0.7, 0.35, 0.0],
            Mood::Wrong => [1.0, 0.7, 1.0],
        };
        [if want.met { glow + 0.3 } else { glow }, open, red]
    }

    fn rest_at(&mut self, want: &Want) {
        self.at[0].put(want.at[0]);
        self.at[1].put(want.at[1]);
        let [yaw, pitch] = self.aims(want);
        let [glow, open, red] = Self::eye(want);
        for (spring, to) in [
            (&mut self.yaw, yaw), (&mut self.pitch, pitch), (&mut self.roll, 0.0), (&mut self.glow, glow),
            (&mut self.open, open), (&mut self.red, red), (&mut self.sway, 0.0),
        ] {
            spring.put(to);
        }
        (self.pulse, self.alone, self.flies) = (Pulse::default(), 0.0, false);
    }

    fn once(&mut self, want: &Want) {
        self.time += f64::from(STEP);
        let quick = if want.carried { 24.0 } else { 5.0 };
        self.at[0].step(want.at[0], quick, 0.9);
        self.at[1].step(want.at[1], quick, 0.9);
        let [yaw, pitch] = self.aims(want);
        self.yaw.step(yaw, 7.0, 0.8);
        self.pitch.step(pitch, 7.0, 0.8);
        // He hangs: he leans against the way he goes, and swings out of it.
        self.roll.step((self.at[0].v / 900.0).clamp(-0.5, 0.5), 6.0, 0.35);
        let [glow, open, red] = Self::eye(want);
        self.glow.step(glow, 9.0, 0.9);
        self.open.step(open, 9.0, 0.9);
        self.red.step(red, 6.0, 1.0);
        self.sway.step(1.0, 2.0, 1.0);
        self.alone = if want.met || want.mood == Mood::Speaking { 0.0 } else { (self.alone + STEP).min(ALONE) };
        let flies = self.at[0].v.hypot(self.at[1].v) > FLIES;
        let sets_off = flies && !std::mem::replace(&mut self.flies, flies);
        self.flies = flies;
        self.pulse.step(STEP, flies || want.mood == Mood::Thinking || self.alone < ALONE, sets_off);
    }

    /// A look round, to one side and back: not each time, and never twice
    /// alike.
    fn glance(&self) -> [f32; 2] {
        let turn = (self.time / GLANCES).floor();
        let any = |n: f64| ((turn * 12.9898 + n * 78.233).sin() * 43_758.545).rem_euclid(1.0) as f32;
        if turn < 1.0 || any(0.0) < 0.35 {
            return [0.0; 2];
        }
        let from = any(1.0) * (GLANCES as f32 - GLANCE);
        let t = ((self.time - turn * GLANCES) as f32 - from) / GLANCE;
        if !(0.0..=1.0).contains(&t) {
            return [0.0; 2];
        }
        // There quickly, a moment's stay, and back.
        let ease = |t: f32| t * t * (3.0 - 2.0 * t);
        let out = ease((t / 0.22).min(1.0)) * ease(((1.0 - t) / 0.30).min(1.0));
        let side = if any(2.0) < 0.5 { -1.0 } else { 1.0 };
        [side * (0.28 + 0.30 * any(3.0)) * out, (any(4.0) - 0.5) * 0.36 * out]
    }

    fn pose(&self) -> Pose {
        let sway = self.sway.x.clamp(0.0, 1.0);
        let wave = |speed: f64, from: f64| (self.time * speed + from).sin() as f32;
        let speaking = self.want.is_some_and(|w| w.mood == Mood::Speaking && !w.still);
        let flicker = wave(23.0, 0.0) * 0.5 + wave(37.3, 0.0) * 0.3 + wave(11.9, 0.0) * 0.2;
        // Slow waves whose lengths do not divide: the sum does not come
        // round again for minutes.
        let float = [
            sway * (1.7 * wave(0.47, 0.0) + 0.9 * wave(0.79, 0.0)),
            sway * (2.7 * wave(1.31, 0.0) + 1.3 * wave(0.83, 0.0) + 0.6 * wave(2.17, 0.0)),
        ];
        let round = if self.want.is_some_and(|w| w.look.is_none()) { self.glance() } else { [0.0; 2] };
        // It goes under his rest as well as over it, or it would not be seen
        // on an eye that is wide awake.
        let beats = if self.want.is_some_and(|w| w.points) { 0.5 * self.beat() - 0.18 } else { 0.0 };
        Pose {
            at: [self.at[0].x + float[0], self.at[1].x + float[1]],
            yaw: self.yaw.x + sway * (0.08 * wave(0.37, 0.0) + 0.05 * wave(0.61, 0.0) + round[0]),
            pitch: self.pitch.x + sway * (0.05 * wave(0.73, 0.0) + 0.03 * wave(1.31, 0.9) + round[1]),
            roll: self.roll.x + sway * (0.055 * wave(0.67, 0.0) + 0.03 * wave(1.07, 0.0)),
            glow: (self.glow.x + beats + flicker * if speaking { 0.2 } else { 0.05 * sway }).clamp(0.0, 1.3),
            open: self.open.x.clamp(0.0, 1.0),
            red: self.red.x.clamp(0.0, 1.0),
            float,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn want(at: [f32; 2]) -> Want {
        Want { at, look: None, mood: Mood::Calm, met: false, points: false, still: false, away: false, carried: false }
    }

    #[test]
    fn the_same_time_gives_the_same_pose_however_it_is_cut() {
        let run = |parts: u32| {
            let mut b = Body::default();
            b.enter([0.0, 0.0], want([300.0, 200.0]));
            let mut pose = None;
            for _ in 0..parts {
                pose = Some(b.step(want([300.0, 200.0]), 1.0 / parts as f32));
            }
            pose.unwrap()
        };
        assert_eq!(run(30), run(30));
        let (a, b) = (run(30), run(60));
        assert!((a.at[0] - b.at[0]).abs() < 1.5 && (a.yaw - b.yaw).abs() < 0.02, "{a:?} {b:?}");
    }

    #[test]
    fn he_flies_there_and_leans_on_the_way() {
        let mut b = Body::default();
        b.enter([0.0, 0.0], want([600.0, 0.0]));
        let early = b.step(want([600.0, 0.0]), FRAME);
        assert!(early.at[0] < 60.0, "he jumped: {early:?}");
        let mut leant = 0.0f32;
        let mut last = early;
        for _ in 0..90 {
            last = b.step(want([600.0, 0.0]), FRAME);
            leant = leant.max(last.roll);
        }
        assert!(leant > 0.1, "he did not lean: {leant}");
        assert!((last.at[0] - 600.0).abs() < 4.0, "{last:?}");
    }

    #[test]
    fn left_alone_he_pulses_only_while_he_thinks_or_flies() {
        let mut b = Body::default();
        let home = [300.0, 200.0];
        let rings = |b: &mut Body, want: Want, seconds: usize| {
            (0..seconds * 30).filter(|_| {
                b.step(want, FRAME);
                b.pulse().rings().next().is_some()
            }).count()
        };
        assert!(rings(&mut b, want(home), 50) > 300);
        rings(&mut b, want(home), 15);
        assert_eq!(rings(&mut b, want(home), 60), 0, "nobody is there to see it");
        assert!(rings(&mut b, Want { mood: Mood::Thinking, ..want(home) }, 10) > 50);
        rings(&mut b, want(home), 3);
        assert_eq!(rings(&mut b, want(home), 10), 0);
        assert!(rings(&mut b, want([900.0, 200.0]), 2) > 20, "he flies");
        rings(&mut b, Want { met: true, ..want([900.0, 200.0]) }, 1);
        assert!(rings(&mut b, want([900.0, 200.0]), 30) > 150);
        assert_eq!(rings(&mut b, Want { still: true, ..want(home) }, 5), 0);
    }

    #[test]
    fn he_looks_at_what_is_meant() {
        let mut b = Body::default();
        let left = Want { look: Some([0.0, 500.0]), ..want([800.0, 500.0]) };
        let mut pose = b.step(want([800.0, 500.0]), FRAME);
        assert!(pose.yaw.abs() < 0.1);
        for _ in 0..60 {
            pose = b.step(left, FRAME);
        }
        assert!(pose.yaw < -0.8, "{pose:?}");
    }

    #[test]
    fn his_light_comes_up_under_the_pointer_and_goes_down_again() {
        let mut b = Body::default();
        let here = want([10.0, 10.0]);
        let mut after = |want| (0..60).map(|_| b.step(want, FRAME).glow).last().unwrap();
        let [rest, met, again] = [after(here), after(Want { met: true, ..here }), after(here)];
        assert!(met > rest + 0.15 && again < met - 0.15, "{rest} {met} {again}");
    }

    #[test]
    fn his_light_beats_while_he_means_something() {
        let mut b = Body::default();
        let here = want([10.0, 10.0]);
        let mut range = |want| {
            let all: Vec<f32> = (0..30 * 4).map(|_| b.step(want, FRAME).glow).skip(40).collect();
            all.iter().fold(f32::MIN, |a, b| a.max(*b)) - all.iter().fold(f32::MAX, |a, b| a.min(*b))
        };
        assert!(range(here) < 0.15, "it beats with nothing to mean");
        assert!(range(Want { points: true, ..here }) > 0.35, "nobody would see it");
        let still = Want { points: true, still: true, ..here };
        let one = b.step(still, FRAME).glow;
        assert_eq!((one, b.beat()), (b.step(still, 0.7).glow, 1.0), "Reduce Motion holds it");
    }

    /// How far his place goes, up and down, in two seconds of frames.
    fn travel(b: &mut Body, want: Want) -> f32 {
        let all: Vec<f32> = (0..60).map(|_| b.step(want, FRAME).at[1]).collect();
        all.iter().fold(f32::MIN, |a, b| a.max(*b)) - all.iter().fold(f32::MAX, |a, b| a.min(*b))
    }

    #[test]
    fn he_floats_for_as_long_as_he_is_there() {
        let mut b = Body::default();
        let here = want([10.0, 10.0]);
        for _ in 0..30 * 60 {
            b.step(here, FRAME);
        }
        assert!(b.moves());
        assert!(travel(&mut b, here) > 1.5, "he hangs still after a minute");
        // And after a week of it, where a float would lose the step.
        b.time = 7.0 * 24.0 * 3600.0;
        assert!(travel(&mut b, here) > 1.5, "he hangs still after a week");
    }

    #[test]
    fn the_float_is_small_slow_and_never_a_loop() {
        let mut b = Body::default();
        let here = want([10.0, 10.0]);
        let path: Vec<Pose> = (0..30 * 180).map(|_| b.step(here, FRAME)).collect();
        for pair in path.windows(2) {
            let step = (pair[1].at[1] - pair[0].at[1]).abs();
            assert!(step < 0.3, "he jerks by {step} points");
            assert!((pair[1].yaw - pair[0].yaw).abs() < 0.08, "he jerks round");
        }
        for pose in &path {
            assert!(pose.float[0].abs() <= FLOAT[0] && pose.float[1].abs() <= FLOAT[1], "{:?}", pose.float);
            assert!((pose.at[1] - 10.0 - pose.float[1]).abs() < 1e-3);
        }
        // Moved along by any length up to a minute, the path does not lie on
        // itself.
        let tail = &path[30 * 5..];
        for by in 30..30 * 60 {
            let off = tail.iter().zip(&tail[by..]).map(|(a, b)| (a.at[1] - b.at[1]).abs()).fold(0.0, f32::max);
            assert!(off > 0.6, "it comes round after {} s", by as f32 / 30.0);
        }
        let looks = path.iter().filter(|p| p.yaw.abs() > 0.25).count();
        assert!((60..30 * 60).contains(&looks), "{looks} frames of looking round");
    }

    #[test]
    fn he_stops_where_he_is_when_his_window_is_behind() {
        let mut b = Body::default();
        let here = want([10.0, 10.0]);
        for _ in 0..200 {
            b.step(here, FRAME);
        }
        let last = b.step(here, FRAME);
        let away = Want { away: true, ..here };
        assert_eq!(b.step(away, FRAME), last);
        assert_eq!(b.step(away, 5.0), last);
        assert!(!b.moves());
        b.step(here, FRAME);
        assert!(b.moves());
    }

    #[test]
    fn reduced_motion_holds_him_still() {
        let mut b = Body::default();
        let still = Want { still: true, mood: Mood::Wrong, ..want([50.0, 60.0]) };
        let one = b.step(still, FRAME);
        let two = b.step(still, 0.2);
        assert_eq!(one, two);
        assert_eq!((one.at, one.red), ([50.0, 60.0], 1.0));
        assert!(!b.moves());
        assert_eq!(b.step(Want { at: [90.0, 60.0], ..still }, FRAME).at, [90.0, 60.0]);
    }

    #[test]
    fn a_stall_does_not_throw_him() {
        let mut b = Body::default();
        b.enter([0.0, 0.0], want([600.0, 0.0]));
        let pose = b.step(want([600.0, 0.0]), 30.0);
        assert!(pose.at[0].is_finite() && pose.at[0] < 700.0, "{pose:?}");
    }
}
