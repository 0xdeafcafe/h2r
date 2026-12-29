//! The ring of light that goes out from him, again and again. Its size and
//! its life are the ones of his effect in Halo 1 (`characters\monitor\monitor
//! glow rings`); it comes less often than there, and its look is made here,
//! of flat shapes (docs/apps/studio/spark.md, "His pulse").

use crate::{Pose, Shape, mix};

/// How long one ring lasts, in seconds: the game's.
const LIVES: [f32; 2] = [1.0, 1.5];
/// How long after one the next comes. The game has 1.25 to 1.45.
const APART: [f32; 2] = [3.0, 4.0];
/// How far out it is as it comes and as it goes, in halves of him.
const GROWS: [f32; 2] = [0.77, 2.31];
/// How long it takes to come in sight, and to go.
const COMES: f32 = 0.1;
const GOES: f32 = 0.8;

/// From the middle in rings' radii, how solid, how nearly white, and how much
/// of it is rays.
static BANDS: [[f32; 4]; 9] = [
    [0.62, 0.00, 0.0, 0.0],
    [0.84, 0.05, 0.0, 0.26],
    [0.93, 0.26, 0.1, 0.22],
    [0.975, 0.78, 0.8, 0.0],
    [1.0, 0.95, 1.0, 0.0],
    [1.025, 0.78, 0.8, 0.0],
    [1.07, 0.26, 0.1, 0.0],
    [1.15, 0.07, 0.0, 0.0],
    [1.30, 0.00, 0.0, 0.0],
];
const ROUND: usize = 72;
/// Its own blue and the pale one of its line, and both as Penitent Tangent.
const INKS: [[f32; 3]; 2] = [[0.10, 0.42, 1.0], [0.52, 0.80, 1.0]];
const RED: [[f32; 3]; 2] = [[1.0, 0.087, 0.087], [1.0, 0.52, 0.48]];

/// One ring: how far out in halves of him, and how much of it shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ring {
    pub out: f32,
    pub seen: f32,
}

/// The rings there are now. No clock and no chance, as in the rest of him.
#[derive(Clone, Copy, Debug, Default)]
pub struct Pulse {
    /// The age and the life of each. A ring is gone before there are three.
    rings: [Option<[f32; 2]>; 2],
    wait: f32,
    count: u32,
}

impl Pulse {
    /// None goes out unless `goes`; those there are still end. The next one
    /// comes at once when he `sets_off`.
    pub(crate) fn step(&mut self, dt: f32, goes: bool, sets_off: bool) {
        for ring in &mut self.rings {
            let gone = ring.as_mut().is_some_and(|[age, life]| {
                *age += dt;
                *age >= *life
            });
            if gone {
                *ring = None;
            }
        }
        // Even over any few of them, and never the same twice running.
        let some = |[from, to]: [f32; 2], by: f32| mix(from, to, (self.count as f32 * by).fract());
        let (life, apart) = (some(LIVES, 0.618), some(APART, 0.382));
        self.wait = if sets_off { 0.0 } else { (self.wait - dt).max(0.0) };
        if self.wait > 0.0 || !goes {
            return;
        }
        if let Some(free) = self.rings.iter_mut().find(|r| r.is_none()) {
            *free = Some([0.0, life]);
            self.count = (self.count + 1) % 1000;
            self.wait = apart;
        }
    }

    pub fn rings(&self) -> impl Iterator<Item = Ring> + '_ {
        self.rings.iter().flatten().map(|[age, life]| Ring {
            out: mix(GROWS[0], GROWS[1], age / life),
            seen: (age / COMES).min(1.0) * ((life - age) / GOES).clamp(0.0, 1.0),
        })
    }
}

/// `ring` on the window round him at `pose`, `tall` points tall himself.
pub fn drawn(ring: Ring, pose: &Pose, tall: f32) -> impl Iterator<Item = Shape> {
    let radius = ring.out * tall * 0.5;
    let at = pose.at;
    let corner = move |[r, solid, pale, rays]: [f32; 4], n: usize| {
        let a = n as f32 / ROUND as f32 * std::f32::consts::TAU;
        let (sin, cos) = a.sin_cos();
        // Whole waves, or the ring would have a seam.
        let ray = 0.5 * (3.0 * a + 0.7).sin() + 0.35 * (5.0 * a + 2.1).sin() + 0.4 * (8.0 * a + 4.4).sin();
        let [r, solid] = [r * radius, (solid + rays * ray.max(0.0)) * ring.seen];
        let ink = |c: usize| mix(mix(INKS[0][c], INKS[1][c], pale), mix(RED[0][c], RED[1][c], pale), pose.red);
        ([at[0] + cos * r, at[1] + sin * r], [ink(0), ink(1), ink(2), solid.clamp(0.0, 1.0)])
    };
    BANDS.array_windows::<2>().flat_map(move |&[inner, outer]| {
        (0..ROUND).map(move |n| {
            let next = (n + 1) % ROUND;
            let [a, b, c, d] = [corner(inner, n), corner(outer, n), corner(outer, next), corner(inner, next)];
            Shape { points: [a.0, b.0, c.0, d.0], inks: [a.1, b.1, c.1, d.1] }
        })
    })
}

/// What is left of `all` round `hole`: his rings go behind his box.
pub fn around(all: [f32; 4], hole: Option<[f32; 4]>) -> impl Iterator<Item = [f32; 4]> {
    let [l, t, r, b] = all;
    let [hl, ht, hr, hb] = hole.map_or([l, b, r, b], |h| [h[0].clamp(l, r), h[1].clamp(t, b), h[2].clamp(l, r), h[3].clamp(t, b)]);
    [[l, t, r, ht], [l, hb, r, b], [l, ht, hl, hb], [hr, ht, r, hb]].into_iter().filter(|[l, t, r, b]| r > l && b > t)
}

#[cfg(test)]
mod tests {
    use super::*;

    const STEP: f32 = 1.0 / 120.0;

    /// How many come in `seconds`.
    fn born(pulse: &mut Pulse, seconds: f32, goes: bool) -> u32 {
        let before = pulse.count;
        for _ in 0..(seconds / STEP) as usize {
            pulse.step(STEP, goes, false);
            for ring in pulse.rings() {
                assert!((0.0..=1.0).contains(&ring.seen) && (GROWS[0]..=GROWS[1]).contains(&ring.out), "{ring:?}");
            }
        }
        pulse.count - before
    }

    #[test]
    fn a_ring_comes_every_few_seconds_and_none_when_none_should() {
        let mut pulse = Pulse::default();
        // The first at once.
        let most = born(&mut pulse, 60.0, true);
        assert!((16..=20).contains(&most), "{most}");
        assert_eq!(born(&mut pulse, 60.0, false), 0);
        assert_eq!(pulse.rings().count(), 0);
        // And at once again when there is a reason.
        assert_eq!(born(&mut pulse, 1.0, true), 1);
    }

    #[test]
    fn one_comes_as_he_sets_off() {
        let mut pulse = Pulse::default();
        assert_eq!(born(&mut pulse, 1.0, true), 1);
        pulse.step(STEP, true, true);
        assert_eq!(pulse.count, 2);
    }

    #[test]
    fn a_ring_is_closed_and_clear_at_both_its_edges() {
        let pose = Pose { at: [100.0, 80.0], yaw: 0.0, pitch: 0.0, roll: 0.0, glow: 1.0, open: 1.0, red: 0.0, float: [0.0; 2] };
        let shapes: Vec<Shape> = drawn(Ring { out: 2.0, seen: 1.0 }, &pose, 60.0).collect();
        assert_eq!(shapes.len(), (BANDS.len() - 1) * ROUND);
        for band in shapes.chunks(ROUND) {
            assert_eq!(band[ROUND - 1].points[2], band[0].points[1]);
            assert_eq!(band[ROUND - 1].inks[2], band[0].inks[1]);
        }
        assert!(shapes[..ROUND].iter().all(|s| s.inks[0][3] == 0.0) && shapes[7 * ROUND..].iter().all(|s| s.inks[1][3] == 0.0));
    }

    #[test]
    fn what_is_round_his_box_is_everything_but_it() {
        let area = |all: &[[f32; 4]]| all.iter().map(|[l, t, r, b]| (r - l) * (b - t)).sum::<f32>();
        let all = [0.0, 0.0, 100.0, 50.0];
        let of = |hole| around(all, hole).collect::<Vec<_>>();
        assert_eq!(of(None), [all]);
        assert_eq!(area(&of(Some([20.0, 10.0, 60.0, 30.0]))), 5000.0 - 800.0);
        // One that leaves the window, and one that is not on it.
        assert_eq!(area(&of(Some([80.0, 40.0, 160.0, 90.0]))), 5000.0 - 200.0);
        assert_eq!(area(&of(Some([200.0, 0.0, 300.0, 50.0]))), 5000.0);
    }
}
