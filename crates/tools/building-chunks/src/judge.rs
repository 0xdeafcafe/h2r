//! A building in numbers, so that ours can be held against the game's: how
//! much of its walls has depth, how often its skyline breaks, how many ways
//! it faces, its openings, and what is wrong with it.
//!
//! It is seen from eight ways round, far off, in squares a quarter of a
//! unit wide, and measured on what shows.

use std::collections::BTreeMap;

use building_kit::geom::{Vec3, dot, normalize, scale, sub};
use building_kit::{Material, MaterialKind};
use serde::Serialize;

use crate::mass::Mass;
use crate::stairs::{Stairs, stairs};

/// A square's side.
const CELL: f32 = 0.25;
/// Units in ten metres.
const TEN: f32 = 3.281;
/// The ways it is seen from: along its walls first, then between.
const DIAGONAL: f32 = std::f32::consts::FRAC_1_SQRT_2;
const FROM: [[f32; 2]; 8] = [
    [1.0, 0.0],
    [0.0, 1.0],
    [-1.0, 0.0],
    [0.0, -1.0],
    [DIAGONAL, DIAGONAL],
    [-DIAGONAL, DIAGONAL],
    [-DIAGONAL, -DIAGONAL],
    [DIAGONAL, -DIAGONAL],
];
/// Wall that has something this far in front of or behind it, less than the
/// second number, within a unit has depth.
const DEPTH: [f32; 2] = [0.08, 4.0];
/// How many squares a unit is.
const NEAR: usize = 4;
/// A skyline is a line of points no more than this off it.
const SKYLINE: f32 = 0.3;
/// Ways it faces are told apart by about this much, as a share of one.
const WAYS: f32 = 0.2;
/// A way counts when this share of what shows faces it.
const SHOWN: f32 = 0.005;
/// Openings are looked for at this height, this much deeper than what is on
/// both sides, and between these widths.
const EYES: f32 = 0.7;
const DEEPER: f32 = 0.7;
const OPENING: [f32; 2] = [0.5, 9.0];
/// What an opening may be high.
const LINTEL: f32 = 6.0;
/// The highest flight where a style has none to go by: one storey.
const STOREY: f32 = 5.0;
/// How much further out of step than the style's own a flight may be.
const UNEVEN: f32 = 0.05;
/// The most squares across a picture.
const WIDEST: usize = 1200;

/// What a building measures.
#[derive(Copy, Clone, Debug, Default, PartialEq, Serialize)]
pub struct Judged {
    /// Length, width and height above the ground, in units.
    pub size: Vec3,
    pub faces: usize,
    /// The share of its upright outside that has something standing out of
    /// it or set back in it within a unit.
    pub depth: f32,
    /// Corners of its skyline in ten metres, over all eight ways.
    pub breaks: f32,
    /// How many different ways its outside faces.
    pub ways: usize,
    /// The share of its walls that lean.
    pub leaning: f32,
    /// Openings at the height of someone's eyes, on its four sides.
    pub openings: usize,
    /// How evenly they are spaced, 1 for just as far apart, where a side
    /// has three or more.
    pub rhythm: Option<f32>,
    /// The share of what shows that is the back of a face: a wall with no
    /// body.
    pub backs: f32,
    /// The length of the holes, and of the foot that hangs over the ground.
    pub holes: f32,
    pub hanging: f32,
    pub stairs: Stairs,
}

impl Judged {
    /// The measures a building is held to its style by, with what a report
    /// calls each.
    pub fn measures(&self) -> [(&'static str, f32); 5] {
        [
            ("outside with depth", self.depth),
            ("skyline corners in 10 m", self.breaks),
            ("ways it faces", self.ways as f32),
            ("walls that lean", self.leaning),
            ("openings", self.openings as f32),
        ]
    }

    /// What is wrong with its stairs, in a sentence.
    pub fn missteps(&self, band: &Band) -> Option<String> {
        let (own, most) = (&self.stairs, &band.stairs);
        if own.flights == 0 {
            None
        } else if own.broken > most.broken {
            let says = "of its flights of stairs lead nowhere";
            Some(format!("{} {says}", own.broken))
        } else if own.rise > 1.02 * most.rise {
            let says = "units in one go, over a storey";
            Some(format!("Its stairs climb {:.1} {says}", own.rise))
        } else if own.even < most.even - UNEVEN {
            Some("The steps of its stairs are not alike".into())
        } else {
            None
        }
    }

    /// What must never be, in a sentence.
    pub fn wrong(&self, band: &Band) -> Option<String> {
        if self.holes > 0.0 {
            return Some(format!("{:.1} units of edge are open", self.holes));
        }
        if self.hanging > 0.0 {
            let says = "units of its foot do not reach the ground";
            return Some(format!("{:.1} {says}", self.hanging));
        }
        if self.backs > band.backs + 0.01 {
            let share = 100.0 * self.backs;
            return Some(format!("{share:.0}% of what shows is the back of a wall"));
        }
        None
    }
}

/// How far a style's own structures go, in each of [`Judged::measures`].
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Band {
    pub low: [f32; 5],
    pub middle: [f32; 5],
    pub high: [f32; 5],
    /// The most backs that show of any of them.
    pub backs: f32,
    /// The most flights of one that lead nowhere, the highest climb and the
    /// flight furthest out of step.
    pub stairs: Stairs,
}

impl Band {
    pub fn new(own: &[Judged]) -> Band {
        let mut out = Band::default();
        for k in 0..5 {
            let mut all: Vec<f32> = own.iter().map(|j| j.measures()[k].1).collect();
            all.sort_by(f32::total_cmp);
            let at = |share: f32| {
                let last = all.len().saturating_sub(1);
                all.get((share * last as f32).round() as usize).copied()
            };
            out.low[k] = at(0.0).unwrap_or(0.0);
            out.middle[k] = at(0.5).unwrap_or(0.0);
            out.high[k] = at(1.0).unwrap_or(0.0);
        }
        out.backs = own.iter().map(|j| j.backs).fold(0.0, f32::max);
        let has = own.iter().map(|j| j.stairs).filter(|s| s.flights > 0);
        let none = Stairs {
            even: 1.0,
            ..Stairs::default()
        };
        out.stairs = has.fold(none, |all, s| Stairs {
            flights: all.flights + s.flights,
            broken: all.broken.max(s.broken),
            rise: all.rise.max(s.rise),
            even: all.even.min(s.even),
        });
        if out.stairs.flights == 0 {
            out.stairs.rise = STOREY;
        }
        out
    }

    /// How far outside the style's own range a building is, 0 for inside in
    /// everything, and a little for being poorer than the middle of it.
    pub fn off(&self, judged: &Judged) -> f32 {
        let of = |(k, (_, x)): (usize, (&str, f32))| {
            let (low, middle, high) = (self.low[k], self.middle[k], self.high[k]);
            let whole = middle.abs().max(0.05);
            let outside = (low - x).max(x - high).max(0.0) / whole;
            outside + 0.25 * ((middle - x) / whole).clamp(0.0, 1.0)
        };
        judged.measures().into_iter().enumerate().map(of).sum()
    }
}

/// A building seen from far off.
struct Seen {
    wide: usize,
    high: usize,
    /// By square: how near, and into `faces`.
    cells: Vec<Option<(f32, u32)>>,
}

/// A face as one picture has it.
struct Shown {
    /// Its nearness is `flat[0]` + `flat[1]` across + `flat[2]` up.
    flat: Option<[f32; 3]>,
    normal: Vec3,
    back: bool,
}

impl Seen {
    fn at(&self, x: usize, y: usize) -> Option<(f32, u32)> {
        self.cells[y * self.wide + x]
    }

    /// The height of the skyline over each column, in units.
    fn skyline(&self) -> Vec<f32> {
        let top = |x: usize| (0..self.high).rev().find(|y| self.at(x, *y).is_some());
        (0..self.wide)
            .map(|x| top(x).map_or(0.0, |y| (y + 1) as f32 * CELL))
            .collect()
    }
}

/// Where a line keeps to fewer points without leaving any by more than
/// [`SKYLINE`]: how many corners it has between its ends.
fn corners(line: &[f32]) -> usize {
    let mut found = 0;
    let mut left = vec![[0, line.len().saturating_sub(1)]];
    while let Some([a, b]) = left.pop() {
        if b <= a + 1 {
            continue;
        }
        let straight = |i: usize| {
            let t = (i - a) as f32 / (b - a) as f32;
            line[a] + t * (line[b] - line[a])
        };
        let off = |i: usize| (line[i] - straight(i)).abs();
        let furthest = (a + 1..b).max_by(|i, k| off(*i).total_cmp(&off(*k)));
        if let Some(i) = furthest.filter(|i| off(*i) > SKYLINE) {
            found += 1;
            left.extend([[a, i], [i, b]]);
        }
    }
    found
}

fn see(mass: &Mass, clear: &[bool], from: [f32; 2], top: f32) -> (Seen, Vec<Shown>) {
    let eye: Vec3 = [from[0], from[1], 0.0];
    let right: Vec3 = [-from[1], from[0], 0.0];
    // From end to end of what stands above the ground, not of the box round
    // it: seen askew, that is wider.
    let mut across = [f32::INFINITY, f32::NEG_INFINITY];
    for p in mass.skins.iter().flat_map(|s| s.points()) {
        if p[2] > 0.0 {
            let x = dot(p, right);
            across = [across[0].min(x), across[1].max(x)];
        }
    }
    let wide = (((across[1] - across[0]) / CELL).round() as usize).clamp(1, WIDEST);
    let high = ((top / CELL).round().max(1.0) as usize).min(WIDEST);
    let mut seen = Seen {
        wide,
        high,
        cells: vec![None; wide * high],
    };
    let mut faces = Vec::with_capacity(mass.skins.len());
    for s in &mass.skins {
        let normal = normalize(s.normal());
        let to_eye = dot(normal, eye);
        // Across, up and near, the first two in squares.
        let p = s
            .points()
            .map(|p| [(dot(p, right) - across[0]) / CELL, p[2] / CELL, dot(p, eye)]);
        let number = faces.len() as u32;
        let flat = (to_eye.abs() > 0.1).then(|| {
            let across = -dot(normal, right) * CELL / to_eye;
            let up = -normal[2] * CELL / to_eye;
            [p[0][2] - across * p[0][0] - up * p[0][1], across, up]
        });
        faces.push(Shown {
            flat,
            normal,
            back: to_eye < 0.0,
        });
        if clear.get(usize::from(s.material)).copied().unwrap_or(false) || to_eye.abs() < 1e-4 {
            continue;
        }
        let area =
            (p[1][0] - p[0][0]) * (p[2][1] - p[0][1]) - (p[2][0] - p[0][0]) * (p[1][1] - p[0][1]);
        if area.abs() < 1e-9 {
            continue;
        }
        let span = |k: usize, most: usize| {
            let low = p.iter().map(|p| p[k]).fold(f32::INFINITY, f32::min);
            let high = p.iter().map(|p| p[k]).fold(f32::NEG_INFINITY, f32::max);
            let from = (low - 0.5).ceil().max(0.0) as usize;
            let to = (high - 0.5).floor();
            from..if to < 0.0 {
                0
            } else {
                (to as usize + 1).min(most)
            }
        };
        for y in span(1, high) {
            for x in span(0, wide) {
                let at = [x as f32 + 0.5, y as f32 + 0.5];
                let share = |a: Vec3, b: Vec3| {
                    ((b[0] - a[0]) * (at[1] - a[1]) - (b[1] - a[1]) * (at[0] - a[0])) / area
                };
                let w = [share(p[1], p[2]), share(p[2], p[0]), share(p[0], p[1])];
                if w.iter().any(|w| *w < 0.0) {
                    continue;
                }
                let near = w[0] * p[0][2] + w[1] * p[1][2] + w[2] * p[2][2];
                let cell = &mut seen.cells[y * wide + x];
                if cell.is_none_or(|(had, _)| near > had) {
                    *cell = Some((near, number));
                }
            }
        }
    }
    (seen, faces)
}

/// Whether something near a square stands before or behind the face in it.
fn has_depth(seen: &Seen, face: &[f32; 3], x: usize, y: usize) -> bool {
    let off = |x: usize, y: usize| {
        let Some((near, _)) = seen.at(x, y) else {
            return false;
        };
        let own = face[0] + face[1] * (x as f32 + 0.5) + face[2] * (y as f32 + 0.5);
        let off = (near - own).abs();
        off >= DEPTH[0] && off <= DEPTH[1]
    };
    let across = x.saturating_sub(NEAR)..(x + NEAR + 1).min(seen.wide);
    let up = y.saturating_sub(NEAR)..(y + NEAR + 1).min(seen.high);
    across.clone().any(|x| off(x, y)) || up.clone().any(|y| off(x, y))
}

/// The middles of the openings along one side, in units.
fn openings(seen: &Seen) -> Vec<f32> {
    let y = ((EYES / CELL) as usize).min(seen.high - 1);
    let near = |x: usize| seen.at(x, y).map_or(f32::NEG_INFINITY, |c| c.0);
    let mut out = Vec::new();
    let mut x = 1;
    while x < seen.wide {
        let jamb = near(x - 1);
        if !jamb.is_finite() || near(x) > jamb - DEEPER {
            x += 1;
            continue;
        }
        let end = (x..seen.wide).find(|x| near(*x) > jamb - DEEPER);
        let Some(end) = end else { break };
        let wide = (end - x) as f32 * CELL;
        let middle = (x + end) / 2;
        let above = y + 1..((LINTEL / CELL) as usize).min(seen.high);
        let mut lintel = above.filter_map(|y| seen.at(middle, y));
        if wide >= OPENING[0] && wide <= OPENING[1] && lintel.any(|(n, _)| n > jamb - DEEPER) {
            out.push(0.5 * (x + end) as f32 * CELL);
        }
        x = end + 1;
    }
    out
}

/// How evenly three or more places are spaced.
fn evenly(places: &[f32]) -> Option<f32> {
    let gaps: Vec<f32> = places.windows(2).map(|w| w[1] - w[0]).collect();
    if gaps.len() < 2 {
        return None;
    }
    let mean = gaps.iter().sum::<f32>() / gaps.len() as f32;
    let off = gaps.iter().map(|g| (g - mean) * (g - mean)).sum::<f32>() / gaps.len() as f32;
    Some((1.0 - off.sqrt() / mean.max(1e-6)).max(0.0))
}

/// Measures a building. `materials` are its palette's.
pub fn judge(mass: &Mass, materials: &[Material]) -> Judged {
    let clear: Vec<bool> = materials
        .iter()
        .map(|m| matches!(m.kind, MaterialKind::Clear | MaterialKind::Dressing))
        .collect();
    let bounds = mass.bounds();
    let [holes, hanging] = mass.gaping();
    let mut out = Judged {
        faces: mass.skins.len(),
        holes,
        hanging,
        stairs: stairs(mass),
        ..Judged::default()
    };
    if mass.skins.is_empty() || bounds[1][2] <= 0.0 {
        return out;
    }
    out.size = sub(
        bounds[1],
        [bounds[0][0], bounds[0][1], bounds[0][2].max(0.0)],
    );
    let (mut shown, mut backs) = (0usize, 0usize);
    let (mut upright, mut deep, mut lean) = (0usize, 0usize, 0usize);
    let (mut bends, mut width) = (0usize, 0.0);
    let mut ways: BTreeMap<[i8; 3], usize> = BTreeMap::new();
    let mut even: Vec<f32> = Vec::new();
    for (i, from) in FROM.into_iter().enumerate() {
        let (seen, faces) = see(mass, &clear, from, bounds[1][2]);
        bends += corners(&seen.skyline());
        width += seen.wide as f32 * CELL;
        for y in 0..seen.high {
            for x in 0..seen.wide {
                let Some((_, number)) = seen.at(x, y) else {
                    continue;
                };
                let face = &faces[number as usize];
                shown += 1;
                backs += usize::from(face.back);
                let way = scale(face.normal, 1.0 / WAYS).map(|x| x.round() as i8);
                *ways.entry(way).or_default() += 1;
                let up = face.normal[2].abs();
                // Along the walls only: seen askew, all of a wall has depth.
                if i < 4 && up < 0.7 {
                    upright += 1;
                    lean += usize::from(up > 0.05);
                    let flat = face.flat.as_ref();
                    deep += usize::from(flat.is_some_and(|f| has_depth(&seen, f, x, y)));
                }
            }
        }
        if i < 4 {
            let places = openings(&seen);
            out.openings += places.len();
            even.extend(evenly(&places));
        }
    }
    let share = |part: usize, all: usize| part as f32 / all.max(1) as f32;
    out.depth = share(deep, upright);
    out.leaning = share(lean, upright);
    out.backs = share(backs, shown);
    out.breaks = bends as f32 / (width / TEN).max(1e-6);
    out.ways = ways.values().filter(|n| share(**n, shown) >= SHOWN).count();
    out.rhythm = (!even.is_empty()).then(|| even.iter().sum::<f32>() / even.len() as f32);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{hall, quad};

    fn stone() -> Vec<Material> {
        vec![Material::new("stone_wall", false)]
    }

    #[test]
    fn a_hall_with_pilasters_has_more_depth_than_a_box() {
        let hall = judge(&hall(4), &stone());
        assert_eq!(hall.size[2], 3.0);
        assert!(hall.depth > 0.2 && hall.depth < 0.7, "{hall:?}");
        assert_eq!((hall.backs, hall.leaning, hall.openings), (0.0, 0.0, 0));
        assert_eq!(hall.ways, 4);
        assert_eq!(hall.breaks, 0.0);

        let mut plain = Mass::default();
        let (l, d, h) = (10.0, 6.0, 3.0);
        quad(
            &mut plain,
            [[0.0, 0.0, 0.0], [l, 0.0, 0.0], [l, 0.0, h], [0.0, 0.0, h]],
        );
        quad(
            &mut plain,
            [[l, d, 0.0], [0.0, d, 0.0], [0.0, d, h], [l, d, h]],
        );
        quad(
            &mut plain,
            [[0.0, d, 0.0], [0.0, 0.0, 0.0], [0.0, 0.0, h], [0.0, d, h]],
        );
        quad(
            &mut plain,
            [[l, 0.0, 0.0], [l, d, 0.0], [l, d, h], [l, 0.0, h]],
        );
        assert_eq!(judge(&plain, &stone()).depth, 0.0);
    }

    #[test]
    fn a_wall_with_no_body_shows_its_back() {
        let mut wall = Mass::default();
        quad(
            &mut wall,
            [
                [0.0, 0.0, 0.0],
                [8.0, 0.0, 0.0],
                [8.0, 0.0, 3.0],
                [0.0, 0.0, 3.0],
            ],
        );
        let judged = judge(&wall, &stone());
        assert!((judged.backs - 0.5).abs() < 0.05, "{judged:?}");
        let why = judged.wrong(&Band::default()).unwrap();
        assert!(why.ends_with("is the back of a wall"), "{why}");
    }

    #[test]
    fn openings_are_counted_with_how_evenly_they_stand() {
        // A wall with four openings a unit wide and two high, a room behind.
        let mut m = Mass::default();
        let front = |m: &mut Mass, x: [f32; 2], z: [f32; 2], y: f32| {
            let ([a, b], [c, d]) = (x, z);
            quad(m, [[a, y, c], [b, y, c], [b, y, d], [a, y, d]]);
        };
        for i in 0..5 {
            let x = 3.0 * i as f32;
            front(&mut m, [x, x + 2.0], [0.0, 3.0], 0.0);
            if i < 4 {
                front(&mut m, [x + 2.0, x + 3.0], [2.0, 3.0], 0.0);
            }
        }
        front(&mut m, [0.0, 14.0], [0.0, 3.0], 3.0);
        let judged = judge(&m, &stone());
        assert_eq!(judged.openings, 4, "{judged:?}");
        assert!(judged.rhythm.unwrap() > 0.95);
    }

    #[test]
    fn a_skylines_corners_are_counted() {
        let step = |x: usize| if (10..20).contains(&x) { 3.0 } else { 1.0 };
        let line: Vec<f32> = (0..30).map(step).collect();
        assert_eq!(corners(&line), 4);
        assert_eq!(corners(&[2.0; 30]), 0);
        assert_eq!(corners(&[]), 0);
    }

    #[test]
    fn stairs_are_held_to_the_styles_own() {
        let of = |rises: &[f32], landing| judge(&crate::fixtures::flight(rises, landing), &stone());
        let band = Band::new(&[of(&[0.2; 8], true)]);
        assert_eq!(of(&[0.2; 6], true).missteps(&band), None);
        let why = |j: Judged| j.missteps(&band).unwrap();
        assert!(why(of(&[0.2; 6], false)).ends_with("lead nowhere"));
        assert!(why(of(&[0.2; 16], true)).ends_with("over a storey"));
        assert!(why(of(&[0.2, 0.2, 0.1, 0.2, 0.2], true)).ends_with("not alike"));
    }

    #[test]
    fn a_style_is_a_range_and_being_outside_it_counts() {
        let of = |depth: f32| Judged {
            depth,
            ways: 10,
            ..Judged::default()
        };
        let band = Band::new(&[of(0.4), of(0.6), of(0.5)]);
        assert_eq!((band.low[0], band.middle[0], band.high[0]), (0.4, 0.5, 0.6));
        assert_eq!(band.off(&of(0.5)), 0.0);
        assert!(band.off(&of(0.1)) > band.off(&of(0.45)));
    }
}
