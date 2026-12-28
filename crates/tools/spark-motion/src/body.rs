//! Springs. Time goes in fixed steps, so the pose does not depend on how
//! often a frame is drawn.

/// The most often he asks to be drawn, in seconds between two frames.
pub const FRAME: f32 = 1.0 / 30.0;

const STEP: f32 = 1.0 / 120.0;
/// The longest a single call moves him: after a stall he does not race.
const LONGEST: f32 = 0.25;
/// How long he goes on hanging about with nothing to do.
const RESTLESS: f32 = 6.0;
/// How long the last of the swing takes to die down.
const SETTLE: f32 = 1.5;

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
    /// The system's Reduce Motion: he is where he belongs, and still.
    pub still: bool,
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

/// His springs, and how long ago something last happened.
#[derive(Clone, Debug, Default)]
pub struct Body {
    at: [Spring; 2],
    yaw: Spring,
    pitch: Spring,
    roll: Spring,
    glow: Spring,
    open: Spring,
    red: Spring,
    /// How much he bobs, 0 at rest.
    sway: Spring,
    time: f32,
    left: f32,
    quiet: f32,
    want: Option<Want>,
}

impl Body {
    /// Go on by `dt` seconds towards `want`, and say how he is.
    pub fn step(&mut self, want: Want, dt: f32) -> Pose {
        let first = self.want.is_none();
        let changed = self.want.is_none_or(|was| {
            let far = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() + (a[1] - b[1]).abs() > 0.5;
            far(was.at, want.at) || was.mood != want.mood || was.still != want.still || match (was.look, want.look) {
                (Some(a), Some(b)) => far(a, b),
                (None, None) => false,
                _ => true,
            }
        });
        if changed || want.mood == Mood::Speaking || want.mood == Mood::Thinking {
            self.quiet = 0.0;
        }
        self.want = Some(want);
        if first || want.still {
            self.rest_at(&want);
            return self.pose();
        }
        self.left += dt.clamp(0.0, LONGEST);
        while self.left >= STEP {
            self.left -= STEP;
            self.once(&want);
        }
        self.pose()
    }

    /// Something happened near him: he is awake again.
    pub fn wake(&mut self) {
        self.quiet = 0.0;
    }

    /// Whether he is still moving, and wants another frame.
    pub fn moves(&self) -> bool {
        self.want.is_some_and(|w| !w.still) && self.quiet < RESTLESS + SETTLE
    }

    /// Let him come in from `from`, instead of being there at once.
    pub fn enter(&mut self, from: [f32; 2], want: Want) {
        self.want = Some(want);
        self.rest_at(&want);
        if !want.still {
            self.at[0].put(from[0]);
            self.at[1].put(from[1]);
        }
        self.quiet = 0.0;
    }

    fn aims(&self, want: &Want) -> [f32; 2] {
        let Some(look) = want.look else { return [0.0, 0.0] };
        let [dx, dy] = [look[0] - self.at[0].x, look[1] - self.at[1].x];
        // The person sits this far in front of the glass, in points.
        [(dx / 420.0).atan().clamp(-1.1, 1.1), (dy / 420.0).atan().clamp(-0.6, 0.6)]
    }

    fn eye(want: &Want) -> [f32; 3] {
        match want.mood {
            Mood::Calm => [0.8, 0.85, 0.0],
            Mood::Speaking => [1.0, 1.0, 0.0],
            Mood::Thinking => [0.7, 0.35, 0.0],
            Mood::Wrong => [1.0, 0.7, 1.0],
        }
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
    }

    fn once(&mut self, want: &Want) {
        self.time += STEP;
        self.quiet += STEP;
        self.at[0].step(want.at[0], 5.0, 0.9);
        self.at[1].step(want.at[1], 5.0, 0.9);
        let [yaw, pitch] = self.aims(want);
        self.yaw.step(yaw, 7.0, 0.8);
        self.pitch.step(pitch, 7.0, 0.8);
        // He hangs: he leans against the way he goes, and swings out of it.
        self.roll.step((self.at[0].v / 900.0).clamp(-0.5, 0.5), 6.0, 0.35);
        let [glow, open, red] = Self::eye(want);
        self.glow.step(glow, 9.0, 0.9);
        self.open.step(open, 9.0, 0.9);
        self.red.step(red, 6.0, 1.0);
        self.sway.step(if self.quiet < RESTLESS { 1.0 } else { 0.0 }, 4.0, 1.0);
    }

    fn pose(&self) -> Pose {
        let (t, sway) = (self.time, self.sway.x.clamp(0.0, 1.0));
        let speaking = self.want.is_some_and(|w| w.mood == Mood::Speaking && !w.still);
        // Three slow waves that do not meet again for minutes.
        let flicker = (t * 23.0).sin() * 0.5 + (t * 37.3).sin() * 0.3 + (t * 11.9).sin() * 0.2;
        Pose {
            at: [
                self.at[0].x + 1.6 * sway * (t * 0.71).sin(),
                self.at[1].x + 3.2 * sway * (t * 1.7).sin(),
            ],
            yaw: self.yaw.x + 0.07 * sway * (t * 0.53).sin(),
            pitch: self.pitch.x,
            roll: self.roll.x + 0.045 * sway * (t * 1.13).sin(),
            glow: (self.glow.x + flicker * if speaking { 0.2 } else { 0.05 * sway }).clamp(0.0, 1.3),
            open: self.open.x.clamp(0.0, 1.0),
            red: self.red.x.clamp(0.0, 1.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn want(at: [f32; 2]) -> Want {
        Want { at, look: None, mood: Mood::Calm, still: false }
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
    fn he_settles_and_wakes() {
        let mut b = Body::default();
        for _ in 0..30 * 9 {
            b.step(want([10.0, 10.0]), FRAME);
        }
        assert!(!b.moves(), "he never stops");
        b.wake();
        assert!(b.moves());
        let talks = Want { mood: Mood::Speaking, ..want([10.0, 10.0]) };
        for _ in 0..30 * 9 {
            b.step(talks, FRAME);
        }
        assert!(b.moves(), "he stopped in the middle of a word");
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
