//! The light he points with: a soft cone that shimmers, a bright core, motes
//! that drift in it and a pool where it lands.

use crate::{Shape, mix};

/// `[left, top, right, bottom]` in points.
pub type Rect = [f32; 4];

const BLUE: [f32; 3] = [0.30, 0.66, 1.0];
const CORE: [f32; 3] = [0.84, 0.95, 1.0];
const PARTS: usize = 10;
const MOTES: usize = 9;
/// How far the pool of light reaches round what it lands on.
pub const POOL: f32 = 16.0;

/// The light round a control he hovers beside. It comes and goes with his
/// `beat`, and is never quite out.
pub fn halo(on: Rect, beat: f32) -> Vec<Shape> {
    let mut out = Vec::new();
    pool(on, 0.5 + 2.0 * beat.clamp(0.0, 1.0), &mut out);
    out
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mote {
    pub at: [f32; 2],
    pub radius: f32,
    pub ink: [f32; 4],
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Beam {
    pub shapes: Vec<Shape>,
    pub motes: Vec<Mote>,
}

fn faded([r, g, b]: [f32; 3], a: f32) -> [f32; 4] {
    [r, g, b, a.clamp(0.0, 1.0)]
}

/// Half as wide as the light is where it lands: as the control is, seen
/// along `way`.
pub fn lands(way: [f32; 2], on: Rect) -> f32 {
    let long = way[0].hypot(way[1]).max(1.0);
    let [w, h] = [on[2] - on[0], on[3] - on[1]];
    ((w * way[1].abs() + h * way[0].abs()) / long * 0.5).clamp(7.0, 60.0)
}

/// The light from `from` onto `on`, `time` seconds in, `out` 0 to 1 of the
/// way there. `still` keeps the shimmer and the motes from moving.
pub fn shine(from: [f32; 2], on: Rect, time: f32, out: f32, still: bool) -> Beam {
    let mut beam = Beam::default();
    let out = out.clamp(0.0, 1.0);
    let to = [(on[0] + on[2]) * 0.5, (on[1] + on[3]) * 0.5];
    let way = [to[0] - from[0], to[1] - from[1]];
    let long = way[0].hypot(way[1]);
    if out == 0.0 || long < 1.0 || !long.is_finite() {
        return beam;
    }
    let time = if still { 0.0 } else { time };
    let dir = [way[0] / long, way[1] / long];
    let side = [-dir[1], dir[0]];
    let lands = lands(way, on);
    let at = |t: f32, off: f32| [from[0] + way[0] * t + side[0] * off, from[1] + way[1] * t + side[1] * off];
    let half = |t: f32| mix(1.5, lands, t);
    let shimmer = |t: f32| 1.0 + 0.16 * (t * 9.0 - time * 1.9).sin() + 0.08 * (t * 23.0 + time * 1.1).sin();
    for (width, solid, ink) in [(1.5, 0.10, BLUE), (1.0, 0.20, BLUE), (0.22, 0.42, CORE)] {
        for i in 0..PARTS {
            let [a, b] = [i, i + 1].map(|i| out * i as f32 / PARTS as f32);
            // It fades with the way, and its edges are clear.
            let [ia, ib] = [a, b].map(|t| faded(ink, solid * shimmer(t) * (1.0 - 0.55 * t)));
            for s in [-1.0, 1.0] {
                beam.shapes.push(Shape {
                    points: [at(a, 0.0), at(a, s * half(a) * width), at(b, s * half(b) * width), at(b, 0.0)],
                    inks: [ia, faded(ink, 0.0), faded(ink, 0.0), ib],
                });
            }
        }
    }
    for i in 0..MOTES {
        let seed = i as f32 * 0.618_034;
        let t = (seed + time * (0.035 + 0.02 * (seed * 7.0).sin().abs())).fract();
        if t > out {
            continue;
        }
        let off = ((seed * 31.0).sin() * 0.7 + 0.2 * (time * 0.8 + seed * 9.0).sin()) * half(t);
        // One is not there at once: it comes up and goes out.
        let solid = 0.75 * (t * std::f32::consts::PI).sin();
        beam.motes.push(Mote { at: at(t, off), radius: 0.8 + 0.7 * (seed * 13.0).sin().abs(), ink: faded(CORE, solid) });
    }
    if out >= 1.0 {
        pool(on, shimmer(1.0), &mut beam.shapes);
    }
    beam
}

/// The light round what it lands on: brightest at the edge of the control,
/// none on its words.
fn pool([l, t, r, b]: Rect, bright: f32, out: &mut Vec<Shape>) {
    let wide = POOL;
    let [near, far] = [faded(BLUE, 0.30 * bright), faded(BLUE, 0.0)];
    let inner = [[l, t], [r, t], [r, b], [l, b]];
    let outer = [[l - wide, t - wide], [r + wide, t - wide], [r + wide, b + wide], [l - wide, b + wide]];
    for i in 0..4 {
        let j = (i + 1) % 4;
        out.push(Shape { points: [inner[i], inner[j], outer[j], outer[i]], inks: [near, near, far, far] });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ON: Rect = [100.0, 100.0, 160.0, 124.0];

    #[test]
    fn it_reaches_the_control_and_goes_with_it() {
        let lands = |on| {
            let b = shine([500.0, 500.0], on, 1.0, 1.0, false);
            // The last part of the core ends in the middle of the control.
            b.shapes[PARTS * 6 - 1].points[3]
        };
        assert_eq!(lands(ON), [130.0, 112.0]);
        assert_eq!(lands([200.0, 100.0, 260.0, 124.0]), [230.0, 112.0]);
    }

    #[test]
    fn it_grows_from_him_and_lands_last() {
        let half = shine([500.0, 500.0], ON, 1.0, 0.5, false);
        let all = shine([500.0, 500.0], ON, 1.0, 1.0, false);
        assert_eq!(all.shapes.len(), half.shapes.len() + 4, "the pool is there before the light");
        assert!(half.motes.iter().all(|m| m.at[0] > 200.0), "a mote is ahead of the light");
        assert_eq!(shine([500.0, 500.0], ON, 1.0, 0.0, false), Beam::default());
    }

    #[test]
    fn held_still_it_is_the_same_picture() {
        let at = |t, still| shine([500.0, 500.0], ON, t, 1.0, still);
        assert_eq!(at(1.0, true), at(9.0, true));
        assert_ne!(at(1.0, false), at(9.0, false));
        assert_eq!(at(1.0, false), at(1.0, false));
    }

    #[test]
    fn a_control_under_him_gives_no_wild_light() {
        let b = shine([130.0, 112.0], ON, 1.0, 1.0, false);
        assert!(b.shapes.is_empty());
    }
}
