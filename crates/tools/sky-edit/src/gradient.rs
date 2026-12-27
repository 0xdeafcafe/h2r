//! Colours from straight up to straight down: the horizon's, any number of
//! stops over it, and the one overhead.

use serde::{Deserialize, Serialize};

use crate::{Colour, Number, Result, Vec3, bad, day, mix3, smooth};

/// The most stops there are between the horizon and straight up.
pub const MAX_STOPS: usize = 8;
/// How low and how high a stop may be, in degrees.
pub const STOP_UP: [f32; 2] = [0.5, 89.5];

/// Colours from straight up to straight down.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Gradient {
    pub top: Colour,
    /// Colours on the way up, in any order: they are drawn by how far up
    /// each is. A low one keeps the horizon's colour in a narrow band.
    pub stops: Vec<Stop>,
    pub horizon: Colour,
    /// Under the horizon.
    pub below: Colour,
    pub strength: Number,
    /// How much of it goes when the sun does, 0 to 1. 0 leaves the night to
    /// the keys.
    pub darkens: Number,
}

/// A colour part of the way up.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stop {
    /// Degrees over the horizon.
    pub up: Number,
    pub colour: Colour,
}

impl Stop {
    pub fn new(up: f32, colour: Vec3) -> Stop {
        Stop { up: up.into(), colour: colour.into() }
    }
}

impl Default for Gradient {
    fn default() -> Gradient {
        Gradient {
            top: [0.05, 0.14, 0.4].into(),
            stops: vec![Stop::new(30.0, [0.16, 0.32, 0.62])],
            horizon: [0.5, 0.6, 0.72].into(),
            below: [0.12, 0.11, 0.1].into(),
            strength: 1.0.into(),
            darkens: 1.0.into(),
        }
    }
}

impl Gradient {
    /// Its own colour so far up at an hour, before its strength and the
    /// night.
    pub fn colour(&self, up: f32, hour: f32) -> Vec3 {
        Rise::new(self, hour, 1.0).at(up)
    }

    /// It with a stop more, in the colour that is there at `hour`, so that it
    /// looks as it did.
    pub fn with_stop(&self, up: f32, hour: f32) -> Result<Gradient> {
        if self.stops.len() >= MAX_STOPS {
            return Err(bad("sky's colours", format!("it has {MAX_STOPS} on the way up, and that is the most")));
        }
        let up = up.clamp(STOP_UP[0], STOP_UP[1]);
        let mut next = self.clone();
        next.stops.push(Stop::new(up, self.colour(up, hour)));
        Ok(next)
    }

    /// It without the stop `at`, counted from 0.
    pub fn without_stop(&self, at: usize) -> Result<Gradient> {
        if at >= self.stops.len() {
            return Err(bad("sky's colours", format!("it has no stop {}", at + 1)));
        }
        let mut next = self.clone();
        next.stops.remove(at);
        Ok(next)
    }

    pub(crate) fn check(&self) -> Result<()> {
        if self.stops.len() > MAX_STOPS {
            return Err(bad("sky's colours", format!("{} on the way up; it holds {MAX_STOPS}", self.stops.len())));
        }
        Ok(())
    }
}

/// A colour the gradient goes through, and how fast it changes there, a
/// degree.
struct Knot {
    up: f32,
    colour: Vec3,
    slope: Vec3,
}

/// A gradient at one hour. It goes through every colour with no corner in
/// it, which would be seen as a line across the sky, and never past one.
pub(crate) struct Rise {
    knots: Vec<Knot>,
    below: Vec3,
}

impl Rise {
    /// `by` is what every colour is multiplied by.
    pub fn new(g: &Gradient, hour: f32, by: f32) -> Rise {
        let of = |c: &Colour| day::at(c, hour).map(|v| v * by);
        let mut stops: Vec<(f32, Vec3)> =
            g.stops.iter().map(|s| (day::at(&s.up, hour).clamp(STOP_UP[0], STOP_UP[1]), of(&s.colour))).collect();
        stops.sort_by(|a, b| a.0.total_cmp(&b.0));
        // Two at one height are as good as there: the lower first.
        let mut all = vec![(0.0, of(&g.horizon))];
        for (up, colour) in stops {
            let least = all.last().map_or(0.0, |k| k.0) + 0.05;
            all.push((up.max(least), colour));
        }
        all.push((90.0, of(&g.top)));
        Rise { knots: knots(&all), below: of(&g.below) }
    }

    /// One colour all round.
    pub fn even(colour: Vec3) -> Rise {
        let knot = |up: f32| Knot { up, colour, slope: [0.0; 3] };
        Rise { knots: vec![knot(0.0), knot(90.0)], below: colour }
    }

    pub fn at(&self, up: f32) -> Vec3 {
        let (Some(first), Some(last)) = (self.knots.first(), self.knots.last()) else { return self.below };
        if up < 0.0 {
            return mix3(first.colour, self.below, smooth(-up / 6.0));
        }
        let Some(k) = self.knots.windows(2).find(|k| up < k[1].up) else { return last.colour };
        let (a, b) = (&k[0], &k[1]);
        let wide = b.up - a.up;
        let t = (up - a.up) / wide;
        let (t2, t3) = (t * t, t * t * t);
        std::array::from_fn(|i| {
            a.colour[i] * (2.0 * t3 - 3.0 * t2 + 1.0)
                + a.slope[i] * wide * (t3 - 2.0 * t2 + t)
                + b.colour[i] * (3.0 * t2 - 2.0 * t3)
                + b.slope[i] * wide * (t3 - t2)
        })
    }
}

/// Slopes that keep every stretch between its two colours: Fritsch and
/// Butland's at a stop, twice the first stretch's at the horizon, where air is
/// thickest, and none overhead.
fn knots(all: &[(f32, Vec3)]) -> Vec<Knot> {
    let rises: Vec<Vec3> = all
        .windows(2)
        .map(|k| std::array::from_fn(|i| (k[1].1[i] - k[0].1[i]) / (k[1].0 - k[0].0).max(1e-3)))
        .collect();
    let slope = |at: usize| -> Vec3 {
        if at == 0 {
            return rises[0].map(|r| r * 2.0);
        }
        let (Some(a), Some(b)) = (rises.get(at - 1), rises.get(at)) else { return [0.0; 3] };
        std::array::from_fn(|i| if a[i] * b[i] > 0.0 { 2.0 * a[i] * b[i] / (a[i] + b[i]) } else { 0.0 })
    };
    all.iter().enumerate().map(|(i, &(up, colour))| Knot { up, colour, slope: slope(i) }).collect()
}
