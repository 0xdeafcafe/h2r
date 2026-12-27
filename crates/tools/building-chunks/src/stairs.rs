//! The stairs of a building: level faces that climb one after the other by a
//! step each, and its ramps. A cut may never leave a flight that is out of step, higher
//! than the game's own, or that ends in the air.

use std::collections::BTreeMap;

use building_kit::geom::{Vec2, Vec3, length};
use serde::Serialize;

use crate::mass::Mass;

/// From one tread to the next, in units.
const STEP: [f32; 2] = [0.04, 0.45];
/// How deep a tread is, and the least it is wide.
const TREAD: [f32; 2] = [0.06, 1.0];
const WIDE: f32 = 0.4;
/// How far apart level faces beside each other lie, and how far a tread may
/// reach under the next.
const BESIDE: f32 = 0.12;
const UNDER: f32 = 0.3;
/// The fewest treads of a flight.
const LEAST: usize = 3;
/// Treads this near in height are one.
const SAME: f32 = 0.02;
/// A ramp is no steeper than one in one and a half and no flatter than one
/// in six, as the cosines of its lean; is at least this large, climbs this
/// far, and ends this near something level.
const LEAN: [f32; 2] = [0.83, 0.987];
const LARGE: f32 = 1.5;
const CLIMB: [f32; 2] = [0.4, 6.0];
const LANDS: f32 = 0.15;

/// A building's flights, together.
#[derive(Copy, Clone, Debug, Default, PartialEq, Serialize)]
pub struct Stairs {
    pub flights: usize,
    /// Flights whose foot or head meets nothing level.
    pub broken: usize,
    /// How high the highest climbs, in units.
    pub rise: f32,
    /// The least step over the greatest, of the flight furthest out of step.
    pub even: f32,
    /// Slopes from the ground or something level to something level.
    pub ramps: usize,
}

/// One flight or ramp: the box from the level it leaves to the one it
/// leads to.
#[derive(Copy, Clone, Debug, PartialEq, Serialize)]
pub struct Flight {
    pub low: Vec3,
    pub high: Vec3,
    pub ramp: bool,
}

/// Level faces that hang together.
struct Level {
    z: f32,
    low: Vec2,
    high: Vec2,
}

impl Level {
    fn side(&self, k: usize) -> f32 {
        self.high[k] - self.low[k]
    }

    fn is_tread(&self) -> bool {
        let (a, b) = (self.side(0), self.side(1));
        a.min(b) >= TREAD[0] && a.min(b) <= TREAD[1] && a.max(b) >= WIDE
    }

    /// How far apart the two are along x or y, less than 0 when they overlap.
    fn gap(&self, other: &Level, k: usize) -> f32 {
        self.low[k].max(other.low[k]) - self.high[k].min(other.high[k])
    }

    fn touches(&self, other: &Level) -> bool {
        (0..2).all(|k| self.gap(other, k) <= BESIDE)
    }

    /// Whether `next` is the tread a step on, whichever way they climb.
    fn leads_to(&self, next: &Level) -> bool {
        (0..2).any(|k| {
            let gap = self.gap(next, k);
            let across = -self.gap(next, 1 - k);
            let (a, b) = (self.side(1 - k), next.side(1 - k));
            (-UNDER..=BESIDE).contains(&gap)
                && gap > -0.7 * self.side(k).min(next.side(k))
                && across >= 0.7 * a.max(b)
        })
    }
}

fn root(of: &mut [usize], mut i: usize) -> usize {
    while of[i] != i {
        of[i] = of[of[i]];
        i = of[i];
    }
    i
}

/// Every level face that can be stood on above the ground.
fn levels(mass: &Mass) -> Vec<Level> {
    let mut of: Vec<usize> = Vec::new();
    let mut boxes: Vec<Level> = Vec::new();
    let mut corners: BTreeMap<[i32; 3], usize> = BTreeMap::new();
    for s in &mass.skins {
        let normal = s.normal();
        let p = s.points();
        if normal[2] < 0.98 * length(normal) || p[0][2] < -SAME {
            continue;
        }
        let own = of.len();
        of.push(own);
        let side = |k: usize| p.map(|p| p[k]);
        let low = |k: usize| side(k).into_iter().fold(f32::INFINITY, f32::min);
        let high = |k: usize| side(k).into_iter().fold(f32::NEG_INFINITY, f32::max);
        boxes.push(Level {
            z: (p[0][2] + p[1][2] + p[2][2]) / 3.0,
            low: [low(0), low(1)],
            high: [high(0), high(1)],
        });
        for p in p {
            let there = *corners
                .entry(p.map(|x| (x * 64.0).round() as i32))
                .or_insert(own);
            let (a, b) = (root(&mut of, own), root(&mut of, there));
            of[a.max(b)] = a.min(b);
        }
    }
    let mut out: Vec<Level> = Vec::new();
    let mut places: BTreeMap<usize, usize> = BTreeMap::new();
    for (i, own) in boxes.into_iter().enumerate() {
        let first = root(&mut of, i);
        if let Some(there) = places.get(&first) {
            let all = &mut out[*there];
            for k in 0..2 {
                all.low[k] = all.low[k].min(own.low[k]);
                all.high[k] = all.high[k].max(own.high[k]);
            }
        } else {
            places.insert(first, out.len());
            out.push(own);
        }
    }
    out.sort_by(|a, b| a.z.total_cmp(&b.z));
    out
}

/// The boxes of the slopes that lead from the ground or something level up to
/// something level.
fn ramps(mass: &Mass, levels: &[Level]) -> Vec<[Vec3; 2]> {
    /// Faces of one slope that share corners.
    struct Slope {
        area: f32,
        low: Vec3,
        high: Vec3,
    }
    let mut slopes: Vec<Slope> = Vec::new();
    let mut of: Vec<usize> = Vec::new();
    // By corner and the way the face leans.
    let mut corners: BTreeMap<([i32; 3], [i32; 3]), usize> = BTreeMap::new();
    for s in &mass.skins {
        let normal = s.normal();
        let long = length(normal);
        let p = s.points();
        let is_sloping = (LEAN[0]..=LEAN[1]).contains(&(normal[2] / long.max(1e-9)));
        if !is_sloping || p.iter().all(|p| p[2] < SAME) {
            continue;
        }
        let own = of.len();
        of.push(own);
        let side = |best: fn(f32, f32) -> f32| -> Vec3 {
            std::array::from_fn(|k| best(best(p[0][k], p[1][k]), p[2][k]))
        };
        slopes.push(Slope {
            area: 0.5 * long,
            low: side(f32::min),
            high: side(f32::max),
        });
        let way = normal.map(|x| (x / long * 16.0).round() as i32);
        for p in p {
            let at = p.map(|x| (x * 64.0).round() as i32);
            let there = *corners.entry((at, way)).or_insert(own);
            let (a, b) = (root(&mut of, own), root(&mut of, there));
            of[a.max(b)] = a.min(b);
        }
    }
    let mut whole: BTreeMap<usize, Slope> = BTreeMap::new();
    for (i, own) in slopes.into_iter().enumerate() {
        let all = whole.entry(root(&mut of, i)).or_insert(Slope {
            area: 0.0,
            low: own.low,
            high: own.high,
        });
        all.area += own.area;
        for k in 0..3 {
            all.low[k] = all.low[k].min(own.low[k]);
            all.high[k] = all.high[k].max(own.high[k]);
        }
    }
    let is_ramp = |s: &&Slope| {
        let own = Level {
            z: s.high[2],
            low: [s.low[0], s.low[1]],
            high: [s.high[0], s.high[1]],
        };
        let lands = |z: f32| {
            let near = |l: &&Level| (l.z - z).abs() <= LANDS;
            levels.iter().filter(near).any(|l| l.touches(&own))
        };
        s.area >= LARGE
            && (CLIMB[0]..=CLIMB[1]).contains(&(s.high[2] - s.low[2].max(0.0)))
            && lands(s.high[2])
            && (s.low[2] <= LANDS || lands(s.low[2]))
    };
    let ramps = whole.values().filter(is_ramp);
    ramps.map(|s| [s.low, s.high]).collect()
}

/// Those of the levels, from the lowest up, between two heights.
fn between(levels: &[Level], low: f32, high: f32) -> std::ops::Range<usize> {
    let from = levels.partition_point(|l| l.z < low);
    let to = levels.partition_point(|l| l.z <= high);
    from..to.max(from)
}

/// The treads that climb one after the other, a flight at a time, and what
/// is level by itself.
fn climbs(levels: &[Level]) -> BTreeMap<usize, Vec<usize>> {
    let mut of: Vec<usize> = (0..levels.len()).collect();
    for (i, tread) in levels.iter().enumerate().filter(|(_, l)| l.is_tread()) {
        let next = between(levels, tread.z + STEP[0], tread.z + STEP[1])
            .find(|k| levels[*k].is_tread() && tread.leads_to(&levels[*k]));
        if let Some(next) = next {
            let (a, b) = (root(&mut of, i), root(&mut of, next));
            of[a.max(b)] = a.min(b);
        }
    }
    let mut out: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for i in 0..levels.len() {
        out.entry(root(&mut of, i)).or_default().push(i);
    }
    out
}

/// The flights and ramps of a building, each with where it is.
pub fn flights(mass: &Mass) -> Vec<Flight> {
    let levels = levels(mass);
    let mut out: Vec<Flight> = ramps(mass, &levels)
        .into_iter()
        .map(|[low, high]| Flight {
            low: [low[0], low[1], low[2].max(0.0)],
            high,
            ramp: true,
        })
        .collect();
    for flight in climbs(&levels).values() {
        let treads = || flight.iter().map(|i| &levels[*i]);
        let mut heights: Vec<f32> = treads().map(|l| l.z).collect();
        heights.dedup_by(|b, a| *b - *a < SAME);
        if heights.len() < LEAST {
            continue;
        }
        let (foot, head) = (heights[0], heights[heights.len() - 1]);
        // The level beside its first or last tread, within a step of it.
        let beside = |z: f32, low: f32, high: f32| {
            let ends: Vec<&Level> = treads().filter(|l| (l.z - z).abs() < SAME).collect();
            let near = between(&levels, low, high).filter(|k| !flight.contains(k));
            near.map(|k| &levels[k])
                .filter(|l| ends.iter().any(|e| l.touches(e)))
                .map(|l| l.z)
                .collect::<Vec<f32>>()
        };
        let from = if foot <= STEP[1] + SAME {
            0.0
        } else {
            let under = beside(foot, foot - STEP[1] - SAME, foot - STEP[0]);
            under.last().copied().unwrap_or(foot)
        };
        let to = beside(head, head + STEP[0], head + STEP[1] + SAME);
        let to = to.first().copied().unwrap_or(head);
        let low = |k: usize| treads().map(|l| l.low[k]).fold(f32::INFINITY, f32::min);
        let high = |k: usize| {
            treads()
                .map(|l| l.high[k])
                .fold(f32::NEG_INFINITY, f32::max)
        };
        out.push(Flight {
            low: [low(0), low(1), from],
            high: [high(0), high(1), to],
            ramp: false,
        });
    }
    out
}

/// Finds the flights and ramps of a building and measures them.
pub fn stairs(mass: &Mass) -> Stairs {
    let found = levels(mass);
    let levels = &found;
    let flights = climbs(levels);
    let mut out = Stairs {
        even: 1.0,
        ramps: ramps(mass, levels).len(),
        ..Stairs::default()
    };
    for flight in flights.values() {
        let mut heights: Vec<f32> = flight.iter().map(|i| levels[*i].z).collect();
        heights.dedup_by(|b, a| *b - *a < SAME);
        if heights.len() < LEAST {
            continue;
        }
        let steps = || heights.windows(2).map(|w| w[1] - w[0]);
        let least = steps().fold(f32::INFINITY, f32::min);
        let most = steps().fold(0.0, f32::max);
        let (foot, head) = (heights[0], heights[heights.len() - 1]);
        let meets = |tread: usize, low: f32, high: f32| {
            between(levels, low, high)
                .filter(|k| !flight.contains(k))
                .any(|k| levels[k].touches(&levels[tread]))
        };
        let at = |z: f32| {
            flight
                .iter()
                .filter(move |i| (levels[**i].z - z).abs() < SAME)
        };
        let is_led_to = foot <= STEP[1] + SAME
            || at(foot).any(|i| meets(*i, foot - STEP[1] - SAME, foot + SAME));
        let leads_on = at(head).any(|i| meets(*i, head - SAME, head + STEP[1] + SAME));
        out.flights += 1;
        out.broken += usize::from(!is_led_to || !leads_on);
        // One step more up to the lowest tread, and one to what it leads to.
        let ends = if leads_on { 2.0 } else { 1.0 };
        out.rise = out.rise.max(head - foot + ends * most);
        out.even = out.even.min(least / most);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{flight, quad};

    #[test]
    fn a_flight_is_found_with_its_rise_and_its_rhythm() {
        let found = stairs(&flight(&[0.2; 8], true));
        assert_eq!((found.flights, found.broken), (1, 0));
        assert!((found.rise - 1.6).abs() < 1e-3, "{found:?}");
        assert!(found.even > 0.99);
    }

    #[test]
    fn a_flight_is_told_with_the_levels_it_joins() {
        let found = flights(&flight(&[0.2; 8], true));
        assert_eq!(found.len(), 1, "{found:?}");
        let one = found[0];
        assert!(!one.ramp && one.low[2] == 0.0, "{one:?}");
        assert!((one.high[2] - 1.6).abs() < 1e-3, "{one:?}");
        assert_eq!((one.low[1], one.high[1]), (0.0, 2.0));
    }

    #[test]
    fn a_step_twice_as_high_is_out_of_step() {
        let found = stairs(&flight(&[0.2, 0.2, 0.2, 0.4, 0.2, 0.2], true));
        assert_eq!(found.flights, 1);
        assert!((found.even - 0.5).abs() < 0.02, "{found:?}");
    }

    #[test]
    fn a_slope_up_to_something_level_is_a_ramp_and_a_roof_is_not() {
        let slope = |landing: bool| {
            let mut m = Mass::default();
            let p = [
                [0.0, 0.0, 0.0],
                [4.0, 0.0, 1.2],
                [4.0, 2.0, 1.2],
                [0.0, 2.0, 0.0],
            ];
            quad(&mut m, p);
            if landing {
                let p = [
                    [4.0, 0.0, 1.2],
                    [7.0, 0.0, 1.2],
                    [7.0, 2.0, 1.2],
                    [4.0, 2.0, 1.2],
                ];
                quad(&mut m, p);
            }
            stairs(&m)
        };
        assert_eq!((slope(true).ramps, slope(true).flights), (1, 0));
        assert_eq!(slope(false).ramps, 0);
    }

    #[test]
    fn a_flight_that_ends_in_the_air_is_broken() {
        let found = stairs(&flight(&[0.2; 8], false));
        assert_eq!((found.flights, found.broken), (1, 1));
        assert_eq!(stairs(&crate::fixtures::hall(3)).flights, 0);
    }
}
