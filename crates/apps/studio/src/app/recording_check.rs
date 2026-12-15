//! A recording played back in the game against the stream it was played
//! from (`recording.check`; docs/apps/studio/cinematics.md, "Checks
//! against the game"). The paired game's `unit.capture` samples of the unit
//! `recording.play` drove are lined up with the open map's stream decoded a
//! sample a tick (`hs::recording_curves::decode_samples`): each channel's
//! largest difference, and the first stream tick it is out of tolerance.

use hs::recording_capture::Sample;
use serde_json::{Value, json};

/// Throttle within this matches (the curves' tolerance).
pub const THROTTLE: f32 = 0.01;
/// A direction within this many degrees matches (the curves' tolerance;
/// the stream's unit is 0.18 degrees).
pub const DEGREES: f32 = 0.5;
/// The most captured samples taken before the play's first tick: the
/// capture starts first, and the play at the start of a later tick.
pub const MAX_LEAD: usize = 30;

/// One channel's comparison.
#[derive(Clone, Debug, PartialEq)]
pub struct Channel {
    pub name: &'static str,
    /// The largest difference: throttle units, degrees, differing flag
    /// bits, or 1 for a weapon slot that differs.
    pub max: f32,
    /// The first stream tick out of tolerance.
    pub first_off: Option<u32>,
}

/// The playback against the stream.
#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    /// The stream's ticks.
    pub expected: usize,
    /// The samples the game captured.
    pub captured: usize,
    /// Captured samples before the play's first tick.
    pub lead: usize,
    /// Ticks compared: the stream's, unless the capture ended first.
    pub compared: usize,
    pub channels: Vec<Channel>,
}

impl Report {
    /// Every tick of the stream was played and each channel is within
    /// its tolerance.
    pub fn matches(&self) -> bool {
        self.expected > 0 && self.compared == self.expected && self.channels.iter().all(|c| c.first_off.is_none())
    }

    pub fn json(&self) -> Value {
        json!({
            "matches": self.matches(),
            "captured": self.captured,
            "lead": self.lead,
            "compared": self.compared,
            "channels": self.channels.iter().map(|c| json!({
                "channel": c.name, "max": c.max, "first_off": c.first_off,
            })).collect::<Vec<_>>(),
        })
    }
}

fn angle(a: [f32; 3], b: [f32; 3]) -> f32 {
    let dot: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    let n = (a.iter().map(|x| x * x).sum::<f32>() * b.iter().map(|x| x * x).sum::<f32>()).sqrt();
    if n == 0.0 {
        return if a == b { 0.0 } else { 180.0 };
    }
    (dot / n).clamp(-1.0, 1.0).acos().to_degrees()
}

fn throttle(a: &Sample, b: &Sample) -> f32 {
    (a.throttle[0] - b.throttle[0]).abs().max((a.throttle[1] - b.throttle[1]).abs())
}
fn facing(a: &Sample, b: &Sample) -> f32 {
    angle(a.facing, b.facing)
}
fn aiming(a: &Sample, b: &Sample) -> f32 {
    angle(a.aiming, b.aiming)
}
fn looking(a: &Sample, b: &Sample) -> f32 {
    angle(a.looking, b.looking)
}
fn flags(a: &Sample, b: &Sample) -> f32 {
    (a.flags ^ b.flags).count_ones() as f32
}
fn weapon(a: &Sample, b: &Sample) -> f32 {
    f32::from(u8::from(a.weapon != b.weapon))
}
fn second_weapon(a: &Sample, b: &Sample) -> f32 {
    f32::from(u8::from(a.second_weapon != b.second_weapon))
}

type Measure = fn(&Sample, &Sample) -> f32;

/// Each channel: its name, its measure and its tolerance.
const CHANNELS: [(&str, Measure, f32); 7] = [
    ("throttle", throttle, THROTTLE),
    ("facing", facing, DEGREES),
    ("aiming", aiming, DEGREES),
    ("looking", looking, DEGREES),
    ("flags", flags, 0.0),
    ("weapon", weapon, 0.0),
    ("second_weapon", second_weapon, 0.0),
];

/// How many ticks of `expected` are out of tolerance in `captured` from
/// `lead`, over `len` ticks.
fn misses(expected: &[Sample], captured: &[Sample], lead: usize, len: usize) -> usize {
    (0..len)
        .filter(|&t| CHANNELS.iter().any(|&(_, m, tol)| m(&expected[t], &captured[lead + t]) > tol))
        .count()
}

/// Line `captured` up with `expected` (the lead with the fewest ticks out
/// of tolerance, the earliest of equals) and compare each channel.
pub fn compare(expected: &[Sample], captured: &[Sample]) -> Report {
    let window = |lead: usize| expected.len().min(captured.len().saturating_sub(lead));
    let lead = (0..=MAX_LEAD.min(captured.len()))
        .min_by_key(|&lead| {
            let len = window(lead);
            // A lead that compares fewer ticks counts them as missed.
            (misses(expected, captured, lead, len) + (expected.len() - len), lead)
        })
        .unwrap_or(0);
    let compared = window(lead);
    let channels = CHANNELS
        .iter()
        .map(|&(name, m, tol)| {
            let mut c = Channel { name, max: 0.0, first_off: None };
            for t in 0..compared {
                let d = m(&expected[t], &captured[lead + t]);
                c.max = c.max.max(d);
                if d > tol && c.first_off.is_none() {
                    c.first_off = Some(t as u32);
                }
            }
            c
        })
        .collect();
    Report { expected: expected.len(), captured: captured.len(), lead, compared, channels }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(t: usize) -> Sample {
        let a = t as f32 * 0.05;
        Sample {
            throttle: [(t as f32 * 0.1).min(1.0), 0.0],
            flags: if t >= 3 { 2 } else { 0 },
            facing: [a.cos(), a.sin(), 0.0],
            aiming: [a.cos(), a.sin(), 0.0],
            looking: [1.0, 0.0, 0.0],
            weapon: 0,
            second_weapon: -1,
        }
    }

    #[test]
    fn a_playback_that_follows_the_stream_matches_after_the_ticks_before_it() {
        let expected: Vec<Sample> = (0..20).map(sample).collect();
        // Three samples of the unit standing before the play's first tick.
        let idle = Sample { facing: [0.0, 1.0, 0.0], aiming: [0.0, 1.0, 0.0], ..Sample::default() };
        let mut captured = vec![idle; 3];
        captured.extend(expected.iter().copied());
        let r = compare(&expected, &captured);
        assert_eq!((r.lead, r.compared, r.expected, r.captured), (3, 20, 20, 23));
        assert!(r.matches(), "{r:?}");
        assert_eq!(r.json()["matches"], true);
    }

    #[test]
    fn a_channel_off_names_its_first_tick_and_a_short_capture_never_matches() {
        let expected: Vec<Sample> = (0..20).map(sample).collect();
        let mut captured = expected.clone();
        // From tick 12 the unit turns 10 degrees further than the stream.
        for s in &mut captured[12..] {
            let a = 10f32.to_radians();
            let [x, y, z] = s.facing;
            s.facing = [x * a.cos() - y * a.sin(), x * a.sin() + y * a.cos(), z];
        }
        captured[15].weapon = 1;
        let r = compare(&expected, &captured);
        let ch = |n: &str| r.channels.iter().find(|c| c.name == n).unwrap().clone();
        assert_eq!(r.lead, 0);
        assert_eq!(ch("facing").first_off, Some(12));
        assert!((ch("facing").max - 10.0).abs() < 0.01, "{}", ch("facing").max);
        assert_eq!((ch("weapon").first_off, ch("weapon").max), (Some(15), 1.0));
        assert_eq!(ch("throttle").first_off, None);
        assert!(!r.matches());
        // Stopped before the stream ended: fewer ticks compared.
        let r = compare(&expected, &expected[..10]);
        assert_eq!(r.compared, 10);
        assert!(!r.matches());
        assert!(!compare(&[], &[]).matches());
    }
}
