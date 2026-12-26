//! A value that changes over time by keys.

use serde::{Deserialize, Serialize};

use crate::{
    bezier::{cubic, cubic_slope, solve, turns},
    is_default,
    key::{Ease, Handle, Key, Problem},
    value::{Value, nearest_turn},
};

/// What a curve does before its first key, or after its last.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Beyond {
    /// Holds the end key's value.
    #[default]
    Hold,
    /// Goes on in a straight line at the speed it had there.
    CarryOn,
    /// Plays again from the other end.
    Repeat,
    /// Plays again, each time from where the last one got to.
    RepeatAdd,
    /// Plays backwards, then forwards again.
    PingPong,
}

/// A value over time: at least one key, in time order, no two at one time.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    try_from = "Raw<V>",
    bound(deserialize = "V: Value + Deserialize<'de>")
)]
pub struct Curve<V> {
    pub(crate) keys: Vec<Key<V>>,
    /// Before the first key.
    #[serde(skip_serializing_if = "is_default")]
    pub before: Beyond,
    /// After the last key.
    #[serde(skip_serializing_if = "is_default")]
    pub after: Beyond,
}

/// A curve as the file has it, before it is checked.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw<V> {
    keys: Vec<Key<V>>,
    #[serde(default)]
    before: Beyond,
    #[serde(default)]
    after: Beyond,
}

impl<V: Value> TryFrom<Raw<V>> for Curve<V> {
    type Error = Problem;

    /// Keys out of order are refused, not sorted, so a file that opens is
    /// saved as it was.
    fn try_from(raw: Raw<V>) -> Result<Self, Problem> {
        check(&raw.keys)?;
        Ok(Self {
            keys: raw.keys,
            before: raw.before,
            after: raw.after,
        })
    }
}

fn check<V: Value>(keys: &[Key<V>]) -> Result<(), Problem> {
    if keys.is_empty() {
        return Err(Problem::Empty);
    }
    keys.iter().try_for_each(Key::check)?;
    for pair in keys.windows(2) {
        if pair[1].at == pair[0].at {
            return Err(Problem::Twice { at: pair[1].at });
        }
        if pair[1].at < pair[0].at {
            return Err(Problem::Order { at: pair[1].at });
        }
    }
    Ok(())
}

/// Where a time falls once the ends are dealt with.
struct Place {
    /// A time from the first key to the last.
    at: f64,
    /// Whole plays to add, for [`Beyond::RepeatAdd`].
    laps: f64,
    /// Time past the end, for [`Beyond::CarryOn`].
    past: f64,
    /// 1 forwards, -1 backwards, 0 held.
    way: f64,
}

impl<V: Value> Curve<V> {
    /// A curve with these keys, put in time order.
    pub fn new(mut keys: Vec<Key<V>>) -> Result<Self, Problem> {
        keys.sort_by(|a, b| a.at.total_cmp(&b.at));
        check(&keys)?;
        Ok(Self {
            keys,
            before: Beyond::Hold,
            after: Beyond::Hold,
        })
    }

    /// A curve with one key. The time and the value must be finite.
    pub fn one(at: f64, value: V) -> Result<Self, Problem> {
        Self::new(vec![Key::new(at, value)])
    }

    /// The keys in time order. There is always one.
    pub fn keys(&self) -> &[Key<V>] {
        &self.keys
    }

    /// The first key's time and the last's.
    pub fn span(&self) -> (f64, f64) {
        (self.keys[0].at, self.keys[self.keys.len() - 1].at)
    }

    /// The key at exactly `at`.
    pub fn key_at(&self, at: f64) -> Option<usize> {
        self.keys.iter().position(|k| k.at == at)
    }

    /// The value at a time. A key's own time gives the key's own value.
    pub fn at(&self, t: f64) -> V {
        let place = self.place(t);
        let value = self.inside(place.at);
        if place.laps == 0.0 && place.past == 0.0 {
            return value;
        }
        let (first, last) = (self.keys[0].value, self.keys[self.keys.len() - 1].value);
        V::from_parts(|p| {
            value.part(p)
                + place.laps * (last.part(p) - first.part(p))
                + if place.past == 0.0 {
                    0.0
                } else {
                    place.past * self.slope_inside(place.at, p)
                }
        })
    }

    /// How fast the value is changing at a time, a unit of time. At a key
    /// it is the speed it leaves at, and at the last key the speed it
    /// arrives at. Nought where it holds.
    pub fn slope(&self, t: f64) -> V {
        let place = self.place(t);
        V::from_parts(|p| {
            if place.way == 0.0 {
                0.0
            } else {
                place.way * self.slope_inside(place.at, p)
            }
        })
    }

    /// `count` values from `from` on, `step` apart. Each time is worked out
    /// from its number, so a long run doesn't drift.
    pub fn sample(&self, from: f64, step: f64, count: usize) -> impl Iterator<Item = V> + '_ {
        (0..count).map(move |i| self.at(from + step * i as f64))
    }

    /// The lowest and the highest each part gets between the first key and
    /// the last, for fitting a graph.
    pub fn bounds(&self) -> (V, V) {
        let of = |p: usize| {
            let first = self.keys[0].value.part(p);
            let mut range = (first, first);
            let mut take = |v: f64| range = (range.0.min(v), range.1.max(v));
            for (i, key) in self.keys.iter().enumerate() {
                let from = key.value.part(p);
                take(from);
                if i + 1 < self.keys.len() && key.ease != Ease::Step {
                    let c = self.controls(i, p);
                    for s in turns(c).into_iter().flatten() {
                        take(from + cubic(c, s));
                    }
                }
            }
            range
        };
        (V::from_parts(|p| of(p).0), V::from_parts(|p| of(p).1))
    }

    /// Turns each key's angle to the nearest one to the key before it, so
    /// the curve never goes the long way round. `turn` is a full circle.
    pub fn unwind(&mut self, part: usize, turn: f64) {
        for i in 1..self.keys.len() {
            let from = self.keys[i - 1].value.part(part);
            let was = self.keys[i].value;
            self.keys[i].value = V::from_parts(|p| {
                let v = was.part(p);
                if p == part {
                    nearest_turn(from, v, turn)
                } else {
                    v
                }
            });
        }
    }

    fn place(&self, t: f64) -> Place {
        let (first, last) = self.span();
        let held = |at| Place {
            at,
            laps: 0.0,
            past: 0.0,
            way: 0.0,
        };
        if t >= first && t <= last {
            return Place {
                way: 1.0,
                ..held(t)
            };
        }
        // A time that isn't a number reads as the first key.
        let late = t > last;
        let (end, beyond) = if late {
            (last, self.after)
        } else {
            (first, self.before)
        };
        let len = last - first;
        if len == 0.0 || !t.is_finite() {
            return held(end);
        }
        let from = t - first;
        match beyond {
            Beyond::Hold => held(end),
            Beyond::CarryOn => Place {
                at: end,
                laps: 0.0,
                past: t - end,
                way: 1.0,
            },
            Beyond::Repeat | Beyond::RepeatAdd => {
                let into = from.rem_euclid(len).min(len);
                let laps = if beyond == Beyond::Repeat {
                    0.0
                } else {
                    ((from - into) / len).round()
                };
                Place {
                    at: (first + into).min(last),
                    laps,
                    past: 0.0,
                    way: 1.0,
                }
            }
            Beyond::PingPong => {
                let into = from.rem_euclid(2.0 * len);
                let (into, way) = if into > len {
                    (2.0 * len - into, -1.0)
                } else {
                    (into, 1.0)
                };
                Place {
                    at: (first + into).clamp(first, last),
                    laps: 0.0,
                    past: 0.0,
                    way,
                }
            }
        }
    }

    /// The key at or before a time from the first key to the last.
    pub(crate) fn index(&self, t: f64) -> usize {
        self.keys.partition_point(|k| k.at <= t).max(1) - 1
    }

    fn inside(&self, t: f64) -> V {
        let i = self.index(t);
        let key = &self.keys[i];
        if t <= key.at || i + 1 == self.keys.len() || key.ease == Ease::Step {
            return key.value;
        }
        let u = (t - key.at) / self.run(i);
        let next = &self.keys[i + 1];
        let mix = |e: f64| {
            V::from_parts(|p| {
                let from = key.value.part(p);
                from + (next.value.part(p) - from) * e
            })
        };
        match key.ease {
            Ease::Step => key.value,
            Ease::Linear => mix(u),
            Ease::EaseIn => mix(u * u),
            Ease::EaseOut => mix(u * (2.0 - u)),
            Ease::EaseInOut => mix(u * u * (3.0 - 2.0 * u)),
            Ease::Smooth | Ease::Free => {
                let s = self.along(i, u);
                V::from_parts(|p| key.value.part(p) + cubic(self.controls(i, p), s))
            }
        }
    }

    /// The slope of one part, at a time from the first key to the last.
    fn slope_inside(&self, t: f64, p: usize) -> f64 {
        if self.keys.len() < 2 {
            return 0.0;
        }
        let i = self.index(t).min(self.keys.len() - 2);
        if self.keys[i].ease == Ease::Step {
            return 0.0;
        }
        let s = self.along(i, (t - self.keys[i].at) / self.run(i));
        let (x1, x2) = self.handle_times(i);
        let pace = cubic_slope([x1, x2, 1.0], s);
        if pace <= 1e-9 {
            // The curve stands upright here. The line between the keys is
            // the nearest thing to a speed.
            return self.straight(i, p);
        }
        cubic_slope(self.controls(i, p), s) / (pace * self.run(i))
    }

    /// The time from key `i` to the next.
    pub(crate) fn run(&self, i: usize) -> f64 {
        self.keys[i + 1].at - self.keys[i].at
    }

    /// The slope of the straight line from key `i` to the next.
    fn straight(&self, i: usize, p: usize) -> f64 {
        (self.keys[i + 1].value.part(p) - self.keys[i].value.part(p)) / self.run(i)
    }

    /// How far along the cubic after key `i` is, `u` of the time in.
    pub(crate) fn along(&self, i: usize, u: f64) -> f64 {
        if self.keys[i].ease == Ease::Free {
            let (x1, x2) = self.handle_times(i);
            solve(x1, x2, u)
        } else {
            u
        }
    }

    /// Where the two handles between key `i` and the next stand, as parts
    /// of the time between them. At thirds, time runs evenly.
    pub(crate) fn handle_times(&self, i: usize) -> (f64, f64) {
        let (mut x1, mut x2) = (1.0 / 3.0, 2.0 / 3.0);
        if self.keys[i].ease == Ease::Free {
            let run = self.run(i);
            if let Some(h) = self.keys[i].after {
                x1 = (h.at / run).clamp(0.0, 1.0);
            }
            if let Some(h) = self.keys[i + 1].before {
                x2 = (1.0 + h.at / run).clamp(0.0, 1.0);
            }
        }
        (x1, x2)
    }

    /// The cubic after key `i` for one part, measured from the key's value.
    pub(crate) fn controls(&self, i: usize, p: usize) -> [f64; 3] {
        let (key, next) = (&self.keys[i], &self.keys[i + 1]);
        let rise = next.value.part(p) - key.value.part(p);
        let run = self.run(i);
        let leave = || self.corner(i, p) * run / 3.0;
        let arrive = || rise - self.corner(i + 1, p) * run / 3.0;
        // A handle longer than the gap is shortened, and keeps its line.
        let pull = |h: &Handle<V>| {
            let reach = h.at.abs();
            h.value.part(p) * if reach > run { run / reach } else { 1.0 }
        };
        match key.ease {
            Ease::Linear => [rise / 3.0, rise * 2.0 / 3.0, rise],
            Ease::EaseIn => [0.0, rise / 3.0, rise],
            Ease::EaseOut => [rise * 2.0 / 3.0, rise, rise],
            Ease::Step | Ease::EaseInOut => [0.0, rise, rise],
            Ease::Smooth => [leave(), arrive(), rise],
            Ease::Free => [
                key.after.as_ref().map_or_else(leave, pull),
                next.before.as_ref().map_or_else(arrive, |h| rise + pull(h)),
                rise,
            ],
        }
    }

    /// The slope a smooth curve has at key `k`: Fritsch and Carlson's, which
    /// is flat at a peak and never makes the curve pass a key's value. A
    /// step ends the smooth run, as the first and last keys do.
    fn corner(&self, k: usize, p: usize) -> f64 {
        let moves = |i: usize| i + 1 < self.keys.len() && self.keys[i].ease != Ease::Step;
        let back = k.checked_sub(1).filter(|&i| moves(i));
        let ahead = Some(k).filter(|&i| moves(i));
        let line = |i: usize| (self.run(i), self.straight(i, p));
        match (back, ahead) {
            (Some(b), Some(a)) => {
                let ((h0, d0), (h1, d1)) = (line(b), line(a));
                if d0 * d1 <= 0.0 {
                    return 0.0;
                }
                let (w0, w1) = (2.0 * h1 + h0, h1 + 2.0 * h0);
                (w0 + w1) / (w0 / d0 + w1 / d1)
            }
            (None, Some(a)) => end(line(a), Some(a + 1).filter(|&i| moves(i)).map(line)),
            (Some(b), None) => end(line(b), b.checked_sub(1).filter(|&i| moves(i)).map(line)),
            (None, None) => 0.0,
        }
    }
}

/// The slope at the end of a smooth run, from the line there and the one
/// next to it, each a time and a slope.
fn end((h0, d0): (f64, f64), next: Option<(f64, f64)>) -> f64 {
    let Some((h1, d1)) = next else { return d0 };
    let d = ((2.0 * h0 + h1) * d0 - h0 * d1) / (h0 + h1);
    if d * d0 <= 0.0 {
        0.0
    } else if d0 * d1 <= 0.0 && d.abs() > 3.0 * d0.abs() {
        3.0 * d0
    } else {
        d
    }
}
