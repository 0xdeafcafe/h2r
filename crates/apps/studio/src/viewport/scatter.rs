//! Scatter (docs/apps/studio/editor-scenario.md, "Scatter"): many entries
//! of one palette item over an area, as points first and then one undo
//! step (`app::place_tools`).
//!
//! The points are pure over the level's triangles: an area (a box, a
//! circle, a trigger volume or a netgame flag's area), how many (a count,
//! or a density per 100 square world units of the area's floor), the
//! least spacing between them (dart throwing, a Poisson disc across the
//! floor), and how each sits (random yaw, scale jitter, upright or on the
//! surface's normal, resting on the ground below or at the area's floor).
//! A seed makes a run repeat; re-roll draws a new one. The window's
//! Scatter section ([`crate::ui::place_tools`]) and `place.scatter`
//! ([`crate::api`]) call [`scatter`] with the same inputs.
//!
//! What is laid when there is more than one thing, and the limits of slope,
//! height, walls, water, spawns and paths, are the brush's
//! ([`super::brush`]), which throws the darts for both.

use scenario_edit::geometry::{self, Tri, Vec3};
use scenario_edit::marker_view::game_markers::{Area, Shape};
use scenario_edit::volumes::Frame;

use super::brush::{self, Brush};

/// The most points one scatter makes.
pub const MAX_POINTS: usize = 500;
/// The most of them when all are plants, which are no placements.
pub const MAX_PLANTS: usize = 4_000;
/// Darts thrown per point asked for before the scatter stops short.
pub const ATTEMPTS: usize = 30;
/// Density is counted per this many square world units of floor.
pub const DENSITY_FLOOR: f32 = 100.0;
/// The most scale jitter: a point's scale stays within 1 ± this.
pub const MAX_JITTER: f32 = 0.9;
/// How far above the area's top the drop to the ground starts.
pub(super) const DROP_ABOVE: f32 = 0.01;
/// Cells across a stroke's radius, and at most across the whole of it, when
/// its floor is counted.
const STROKE_CELLS: f32 = 8.0;
const MOST_CELLS: f32 = 256.0;

/// Where the points go.
#[derive(Clone, Debug, PartialEq)]
pub enum Region {
    /// An axis-aligned box: points across its floor, resting on ground
    /// between its bottom and top.
    Box { min: Vec3, max: Vec3 },
    /// A disc of `radius` round `center`, reaching `height` under and
    /// over it.
    Circle { center: Vec3, radius: f32, height: f32 },
    /// A trigger volume's box (its forward and left span the floor).
    Volume(Frame),
    /// A netgame flag's area round its marker at `centre`, facing `yaw`.
    Flag { centre: Vec3, yaw: f32, area: Area },
    /// Where a brush of `radius` was held along `points`, reaching `height`
    /// under and over it. Made by [`Region::stroke`].
    Stroke { points: Vec<Vec3>, radius: f32, height: f32 },
}

impl Region {
    /// The area of a brush drawn through `points`. Points nearer than half
    /// the brush to the last are left out, but for the end: a slow hand gives
    /// the same area as a quick one.
    pub fn stroke(points: &[Vec3], radius: f32, height: f32) -> Self {
        let mut kept: Vec<Vec3> = Vec::new();
        for (i, p) in points.iter().enumerate() {
            let near = kept.last().is_some_and(|l| floor_dist2([l[0], l[1]], [p[0], p[1]]) < (radius / 2.0).powi(2));
            if !near || (i + 1 == points.len() && kept.last() != Some(p)) {
                kept.push(*p);
            }
        }
        Self::Stroke { points: kept, radius, height }
    }

    /// Where the brush was held for the point at `xy`: the nearest of its
    /// path, or a circle's centre. `None` for an area nobody stands in.
    pub fn held_at(&self, xy: [f32; 2]) -> Option<Vec3> {
        match self {
            Self::Stroke { points, .. } => brush::nearest(points, xy).map(|(p, _)| p),
            Self::Circle { center, .. } => Some(*center),
            _ => None,
        }
    }

    /// The lowest and highest the ground may be at `xy`: a stroke goes up and
    /// down with the ground it was drawn over.
    pub fn column(&self, xy: [f32; 2]) -> (f32, f32) {
        match (self, self.held_at(xy)) {
            (Self::Stroke { height, .. }, Some(held)) => (held[2] - height, held[2] + height),
            _ => self.z_range(),
        }
    }

    /// The least and most x and y of its floor.
    pub fn across(&self) -> [[f32; 2]; 2] {
        let (corners, more) = match self {
            Self::Stroke { points, radius, .. } => (points.clone(), *radius),
            _ => (self.outline(), 0.0),
        };
        corners.iter().fold([[f32::MAX; 2], [f32::MIN; 2]], |[lo, hi], p| {
            [
                [lo[0].min(p[0] - more), lo[1].min(p[1] - more)],
                [hi[0].max(p[0] + more), hi[1].max(p[1] + more)],
            ]
        })
    }
    /// The lowest and highest points the ground may be at.
    pub fn z_range(&self) -> (f32, f32) {
        match self {
            Self::Box { min, max } => (min[2].min(max[2]), min[2].max(max[2])),
            Self::Circle { center, height, .. } => (center[2] - height, center[2] + height),
            Self::Volume(frame) => match frame.corners() {
                Some(c) => c.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| (lo.min(p[2]), hi.max(p[2]))),
                None => (frame.origin[2], frame.origin[2]),
            },
            Self::Flag { centre, area, .. } => match area.shape {
                Shape::Sphere(r) => (centre[2] - r, centre[2] + r),
                _ => (centre[2] - area.below, centre[2] + area.above),
            },
            Self::Stroke { points, height, .. } => {
                let z = points.iter().map(|p| p[2]);
                let (lo, hi) = z.fold((f32::MAX, f32::MIN), |(lo, hi), z| (lo.min(z), hi.max(z)));
                (lo - height, hi + height)
            }
        }
    }

    /// Where a point rests with the ground snap off: the box's and the
    /// volume's floor, the circle's and the flag's centre height.
    pub fn rest_z(&self) -> f32 {
        match self {
            Self::Box { .. } | Self::Volume(_) => self.z_range().0,
            Self::Circle { center, .. } => center[2],
            Self::Flag { centre, .. } => centre[2],
            Self::Stroke { points, .. } => points.first().map_or(0.0, |p| p[2]),
        }
    }

    /// The floor's area, in square world units.
    pub fn floor(&self) -> f32 {
        match self {
            Self::Box { min, max } => ((max[0] - min[0]) * (max[1] - min[1])).abs(),
            Self::Circle { radius, .. } => std::f32::consts::PI * radius * radius,
            Self::Volume(frame) => (frame.size[0] * frame.size[1]).abs(),
            Self::Flag { area, .. } => match &area.shape {
                Shape::Radius(r) | Shape::Sphere(r) => std::f32::consts::PI * r * r,
                Shape::Box { half } => 4.0 * half[0] * half[1],
                Shape::Path(points) => shoelace(points).abs(),
            },
            // A stroke crosses itself, so its floor is counted in cells.
            Self::Stroke { points, radius, .. } => {
                if points.is_empty() || *radius <= 0.0 {
                    return 0.0;
                }
                let [lo, hi] = self.across();
                let span = [hi[0] - lo[0], hi[1] - lo[1]];
                let cell = (radius / STROKE_CELLS).max(span[0].max(span[1]) / MOST_CELLS);
                let cells = |k: usize| (span[k] / cell).ceil() as usize;
                let middle = |i: usize, k: usize| lo[k] + (i as f32 + 0.5) * cell;
                let held = (0..cells(0))
                    .flat_map(|i| (0..cells(1)).map(move |j| (i, j)))
                    .filter(|(i, j)| {
                        brush::nearest(points, [middle(*i, 0), middle(*j, 1)]).is_some_and(|(_, d2)| d2 <= radius * radius)
                    })
                    .count();
                held as f32 * cell * cell
            }
        }
    }

    /// The point across the floor that `u`, `v` (each in 0..1) map to, or
    /// `None` when it falls outside (a path's corners).
    pub fn sample(&self, u: f32, v: f32) -> Option<[f32; 2]> {
        let disc = |c: Vec3, r: f32| {
            let (s, k) = (std::f32::consts::TAU * v).sin_cos();
            let d = r * u.sqrt();
            [c[0] + d * k, c[1] + d * s]
        };
        match self {
            Self::Box { min, max } => Some([min[0] + u * (max[0] - min[0]), min[1] + v * (max[1] - min[1])]),
            Self::Circle { center, radius, .. } => Some(disc(*center, *radius)),
            Self::Volume(frame) => {
                let [f, l, _] = frame.axes()?;
                let p = geometry::add(
                    frame.origin,
                    geometry::add(geometry::scale(f, u * frame.size[0]), geometry::scale(l, v * frame.size[1])),
                );
                Some([p[0], p[1]])
            }
            Self::Flag { centre, yaw, area } => match &area.shape {
                Shape::Radius(r) | Shape::Sphere(r) => Some(disc(*centre, *r)),
                Shape::Box { half } => {
                    let local = [(2.0 * u - 1.0) * half[0], (2.0 * v - 1.0) * half[1]];
                    let (s, c) = yaw.sin_cos();
                    Some([centre[0] + local[0] * c - local[1] * s, centre[1] + local[0] * s + local[1] * c])
                }
                Shape::Path(points) => {
                    let (lo, hi) = points.iter().fold(([f32::MAX; 2], [f32::MIN; 2]), |(lo, hi), p| {
                        ([lo[0].min(p[0]), lo[1].min(p[1])], [hi[0].max(p[0]), hi[1].max(p[1])])
                    });
                    let p = [centre[0] + lo[0] + u * (hi[0] - lo[0]), centre[1] + lo[1] + v * (hi[1] - lo[1])];
                    area.contains_turned(*centre, *yaw, [p[0], p[1], centre[2]]).then_some(p)
                }
            },
            Self::Stroke { points, radius, .. } => stroke_sample(points, *radius, u, v),
        }
    }

    /// The outline across the floor at the rest height, for the viewport.
    pub fn outline(&self) -> Vec<Vec3> {
        let z = self.rest_z();
        let ring = |c: Vec3, r: f32| -> Vec<Vec3> {
            (0..48)
                .map(|i| {
                    let (s, k) = (std::f32::consts::TAU * i as f32 / 48.0).sin_cos();
                    [c[0] + r * k, c[1] + r * s, z]
                })
                .collect()
        };
        match self {
            Self::Box { min, max } => {
                vec![[min[0], min[1], z], [max[0], min[1], z], [max[0], max[1], z], [min[0], max[1], z]]
            }
            Self::Circle { center, radius, .. } => ring(*center, *radius),
            Self::Volume(frame) => match frame.corners() {
                // Corners 0, 1, 3, 2: the floor's square in order.
                Some(c) => vec![c[0], c[1], c[3], c[2]],
                None => Vec::new(),
            },
            Self::Flag { centre, yaw, area } => match &area.shape {
                Shape::Radius(r) | Shape::Sphere(r) => ring(*centre, *r),
                _ => {
                    let (s, c) = yaw.sin_cos();
                    area.outline()
                        .into_iter()
                        .map(|[x, y]| [centre[0] + x * c - y * s, centre[1] + x * s + y * c, z])
                        .collect()
                }
            },
            Self::Stroke { points, radius, .. } => match points.as_slice() {
                [] => Vec::new(),
                [only] => ring(*only, *radius),
                // Down one side, round the end and back up the other.
                line => {
                    let turned: Vec<Vec3> = line.iter().rev().copied().collect();
                    let mut out = stroke_side(line, *radius);
                    out.extend(stroke_side(&turned, *radius));
                    out
                }
            },
        }
    }
}

/// The left side of a stroke as it runs, with the half ring round its end.
fn stroke_side(line: &[Vec3], radius: f32) -> Vec<Vec3> {
    let heading = |i: usize| {
        let (a, b) = (line[i.saturating_sub(1)], line[(i + 1).min(line.len() - 1)]);
        (b[1] - a[1]).atan2(b[0] - a[0])
    };
    let off = |p: Vec3, turn: f32| [p[0] + radius * turn.cos(), p[1] + radius * turn.sin(), p[2]];
    let quarter = std::f32::consts::FRAC_PI_2;
    let mut out: Vec<Vec3> = line.iter().enumerate().map(|(i, p)| off(*p, heading(i) + quarter)).collect();
    if let Some(end) = line.last() {
        let along = heading(line.len() - 1) + quarter;
        out.extend((1..12).map(|i| off(*end, along - std::f32::consts::PI * i as f32 / 12.0)));
    }
    out
}

/// The point of a stroke's floor that `u`, `v` map to. The stroke is a disc
/// at each point and a rectangle between each two. A point two of them hold
/// counts for the first only, so where the stroke crosses itself is no denser
/// than the rest.
fn stroke_sample(points: &[Vec3], radius: f32, u: f32, v: f32) -> Option<[f32; 2]> {
    if radius <= 0.0 {
        return None;
    }
    let disc = std::f32::consts::PI * radius * radius;
    let long = |i: usize| floor_dist2([points[i][0], points[i][1]], [points[i + 1][0], points[i + 1][1]]).sqrt();
    let n = points.len();
    // Part 2i is the disc at point i, 2i + 1 the rectangle after it.
    let parts = (2 * n).checked_sub(1)?;
    let area = |part: usize| if part % 2 == 0 { disc } else { 2.0 * radius * long(part / 2) };
    let mut left = u * (0..parts).map(area).sum::<f32>();
    let part = (0..parts)
        .find(|&part| {
            let here = left < area(part);
            if !here {
                left -= area(part);
            }
            here
        })
        .unwrap_or(parts - 1);
    let part_u = (left / area(part).max(f32::MIN_POSITIVE)).clamp(0.0, 1.0);
    let i = part / 2;
    let a = points[i];
    let at = if part % 2 == 0 {
        let (s, c) = (std::f32::consts::TAU * v).sin_cos();
        let d = radius * part_u.sqrt();
        [a[0] + d * c, a[1] + d * s]
    } else {
        let b = points[i + 1];
        let l = long(i).max(f32::MIN_POSITIVE);
        let (dx, dy) = ((b[0] - a[0]) / l, (b[1] - a[1]) / l);
        let (along, aside) = (part_u * l, (2.0 * v - 1.0) * radius);
        [a[0] + along * dx - aside * dy, a[1] + along * dy + aside * dx]
    };
    let held = |part: usize| {
        let p = points[part / 2];
        if part % 2 == 0 {
            return floor_dist2([p[0], p[1]], at) < radius * radius;
        }
        let q = points[part / 2 + 1];
        let d = [q[0] - p[0], q[1] - p[1]];
        let l2 = d[0] * d[0] + d[1] * d[1];
        let w = [at[0] - p[0], at[1] - p[1]];
        let along = w[0] * d[0] + w[1] * d[1];
        let across = w[0] * d[1] - w[1] * d[0];
        l2 > 0.0 && (0.0..=l2).contains(&along) && across * across <= radius * radius * l2
    };
    (!(0..part).any(held)).then_some(at)
}

fn shoelace(points: &[[f32; 2]]) -> f32 {
    let n = points.len();
    (0..n)
        .map(|i| {
            let (a, b) = (points[i], points[(i + 1) % n]);
            a[0] * b[1] - b[0] * a[1]
        })
        .sum::<f32>()
        / 2.0
}

/// How many points to ask for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Amount {
    Count(usize),
    /// Points per [`DENSITY_FLOOR`] square world units of the area's floor.
    Density(f32),
}

/// How each point turns about the vertical.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Yaw {
    /// A full turn at random.
    Random,
    /// This yaw, in radians.
    Fixed(f32),
}

/// The scatter's settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spec {
    pub amount: Amount,
    /// The least distance across the floor between two points, world
    /// units (0: any).
    pub spacing: f32,
    pub yaw: Yaw,
    /// Each point's scale is 1 ± up to this ([`MAX_JITTER`] at most);
    /// only a block with a scale field takes it.
    pub scale_jitter: f32,
    /// Tilt each point's up to the surface's normal (else upright).
    pub align: bool,
    /// Rest each point on the first surface below the area's top (a
    /// point with no ground in the area is dropped); off, points sit at
    /// [`Region::rest_z`].
    pub ground: bool,
    /// Keep this far across the floor from every other placement (0: off).
    pub avoid: f32,
    pub seed: u64,
}

impl Default for Spec {
    fn default() -> Self {
        Self {
            amount: Amount::Count(20),
            spacing: 1.0,
            yaw: Yaw::Random,
            scale_jitter: 0.0,
            align: false,
            ground: true,
            avoid: 0.0,
            seed: 1,
        }
    }
}

/// One point: where, how it turns (yaw, pitch, roll in radians), its
/// scale and the surface's normal under it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub at: Vec3,
    pub ypr: Vec3,
    pub scale: f32,
    pub normal: Vec3,
}

/// What a scatter made.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scatter {
    pub points: Vec<Point>,
    /// How many were asked for (after [`MAX_POINTS`]).
    pub wanted: usize,
    /// Darts with no ground below them in the area.
    pub no_ground: usize,
    /// Darts too near a point or another placement.
    pub crowded: usize,
    /// Which of the brush's things each point is ([`Brush::pieces`]).
    pub pieces: Vec<usize>,
    /// Darts on ground too steep or too flat.
    pub steep: usize,
    /// Darts on ground too low or too high.
    pub outside: usize,
    /// Darts past a wall, or whose thing would stand in one.
    pub walled: usize,
    /// Darts under water.
    pub wet: usize,
    /// Darts on a spawn or a path.
    pub kept: usize,
}

impl Scatter {
    /// Why fewer points came than were asked for, if they did.
    pub fn short(&self) -> Option<String> {
        (self.points.len() < self.wanted).then(|| {
            let mut why = format!(
                "{} of {} fit: {} darts found no ground in the area and {} were too near another",
                self.points.len(),
                self.wanted,
                self.no_ground,
                self.crowded
            );
            for (n, what) in [
                (self.steep, "the slope is not asked for"),
                (self.outside, "the height is not asked for"),
                (self.walled, "a wall is in the way"),
                (self.wet, "it is under water"),
                (self.kept, "a spawn or a path is kept clear"),
            ] {
                if n > 0 {
                    why.push_str(&format!("; {n} fell where {what}"));
                }
            }
            why
        })
    }
}

/// The count an amount asks for over `region`, at most `most`.
pub fn wanted(amount: Amount, region: &Region, most: usize) -> usize {
    let n = match amount {
        Amount::Count(n) => n,
        Amount::Density(d) if d.is_finite() && d > 0.0 => (d * region.floor() / DENSITY_FLOOR).round() as usize,
        Amount::Density(_) => 0,
    };
    n.min(most)
}

/// A new seed for **Re-roll**: the next of `seed`'s sequence.
pub fn reroll(seed: u64) -> u64 {
    Rng(seed).next_u64()
}

/// splitmix64: a seed gives the same run on every machine.
#[derive(Clone, Debug)]
pub(super) struct Rng(pub(super) u64);

impl Rng {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    /// A unit in [0, 1).
    pub(super) fn unit(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// The squared distance across the floor.
pub(super) fn floor_dist2(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)
}

/// The points of a scatter over `region` on `world`, keeping clear of
/// `others` (the other placements' positions) by [`Spec::avoid`].
pub fn scatter(spec: &Spec, region: &Region, world: &[Tri], others: &[Vec3]) -> Scatter {
    brush::lay(spec, &Brush::default(), region, world, others)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(z: f32) -> Vec<Tri> {
        let c = |x: f32, y: f32| [x, y, z];
        let n = [0.0, 0.0, 1.0];
        vec![
            Tri { p: [c(-100.0, -100.0), c(100.0, -100.0), c(100.0, 100.0)], n },
            Tri { p: [c(-100.0, -100.0), c(100.0, 100.0), c(-100.0, 100.0)], n },
        ]
    }

    fn square(size: f32) -> Region {
        Region::Box { min: [0.0, 0.0, -1.0], max: [size, size, 5.0] }
    }

    fn spec(n: usize, spacing: f32) -> Spec {
        Spec { amount: Amount::Count(n), spacing, ..Spec::default() }
    }

    #[test]
    fn poisson_spacing_holds_between_every_pair() {
        let s = scatter(&spec(60, 1.5), &square(20.0), &flat(0.0), &[]);
        assert_eq!(s.points.len(), 60, "{:?}", s.short());
        for (i, a) in s.points.iter().enumerate() {
            for b in &s.points[i + 1..] {
                let d = floor_dist2([a.at[0], a.at[1]], [b.at[0], b.at[1]]).sqrt();
                assert!(d >= 1.5, "{d}");
            }
        }
    }

    #[test]
    fn a_crowded_area_stops_short_and_says_why() {
        // A 4 by 4 floor holds few points 3 units apart.
        let s = scatter(&spec(50, 3.0), &square(4.0), &flat(0.0), &[]);
        assert!(s.points.len() < 50 && !s.points.is_empty());
        assert!(s.crowded > 0);
        assert!(s.short().unwrap().contains("too near"));
    }

    #[test]
    fn count_and_density_ask_for_their_numbers() {
        let region = square(20.0);
        assert_eq!(wanted(Amount::Count(12), &region, MAX_POINTS), 12);
        // 400 square units at 2 per 100.
        assert_eq!(wanted(Amount::Density(2.0), &region, MAX_POINTS), 8);
        assert_eq!(wanted(Amount::Count(10_000), &region, MAX_POINTS), MAX_POINTS);
        assert_eq!(wanted(Amount::Density(-1.0), &region, MAX_POINTS), 0);
        let s = scatter(&Spec { amount: Amount::Density(2.0), ..spec(0, 0.5) }, &region, &flat(0.0), &[]);
        assert_eq!(s.points.len(), 8);
        let circle = Region::Circle { center: [0.0; 3], radius: 10.0, height: 2.0 };
        assert_eq!(wanted(Amount::Density(1.0), &circle, MAX_POINTS), 3);
    }

    #[test]
    fn the_same_seed_repeats_and_a_reroll_differs() {
        let world = flat(0.0);
        let a = scatter(&Spec { seed: 7, scale_jitter: 0.2, ..spec(25, 1.0) }, &square(15.0), &world, &[]);
        let b = scatter(&Spec { seed: 7, scale_jitter: 0.2, ..spec(25, 1.0) }, &square(15.0), &world, &[]);
        assert_eq!(a, b);
        let c = scatter(&Spec { seed: reroll(7), scale_jitter: 0.2, ..spec(25, 1.0) }, &square(15.0), &world, &[]);
        assert_ne!(a.points, c.points);
        assert!(a.points.iter().all(|p| (0.8..=1.2).contains(&p.scale)));
    }

    #[test]
    fn ground_snap_rests_on_the_invented_floor_and_drops_points_off_it() {
        // The floor covers x < 10 only: half the square has no ground.
        let n = [0.0, 0.0, 1.0];
        let half = vec![
            Tri { p: [[0.0, 0.0, 2.0], [10.0, 0.0, 2.0], [10.0, 20.0, 2.0]], n },
            Tri { p: [[0.0, 0.0, 2.0], [10.0, 20.0, 2.0], [0.0, 20.0, 2.0]], n },
        ];
        let s = scatter(&spec(30, 0.5), &square(20.0), &half, &[]);
        assert!(!s.points.is_empty());
        assert!(s.points.iter().all(|p| (p.at[2] - 2.0).abs() < 1e-4 && p.at[0] <= 10.0));
        assert!(s.no_ground > 0);
        // Ground off: every point at the box's floor, wherever it is.
        let s = scatter(&Spec { ground: false, ..spec(30, 0.5) }, &square(20.0), &half, &[]);
        assert_eq!(s.points.len(), 30);
        assert!(s.points.iter().all(|p| p.at[2] == -1.0));
        // A floor above the box's top is not its ground.
        let s = scatter(&spec(5, 0.5), &square(20.0), &flat(9.0), &[]);
        assert!(s.points.is_empty());
    }

    #[test]
    fn align_tilts_to_a_ramp_and_upright_does_not() {
        let (s, c) = 30.0_f32.to_radians().sin_cos();
        let n = [-s, 0.0, c];
        let ramp = vec![
            Tri { p: [[0.0, -50.0, 0.0], [50.0 * c, -50.0, 50.0 * s], [50.0 * c, 50.0, 50.0 * s]], n },
            Tri { p: [[0.0, -50.0, 0.0], [50.0 * c, 50.0, 50.0 * s], [0.0, 50.0, 0.0]], n },
        ];
        let region = Region::Box { min: [5.0, -5.0, -1.0], max: [15.0, 5.0, 40.0] };
        let tilted = scatter(&Spec { align: true, ..spec(10, 0.5) }, &region, &ramp, &[]);
        for p in &tilted.points {
            let up = geometry::rotation(p.ypr)[2];
            assert!((0..3).all(|k| (up[k] - n[k]).abs() < 1e-3), "{up:?}");
        }
        let upright = scatter(&spec(10, 0.5), &region, &ramp, &[]);
        assert!(upright.points.iter().all(|p| p.ypr[1] == 0.0 && p.ypr[2] == 0.0));
    }

    #[test]
    fn points_keep_clear_of_other_placements() {
        let others = [[5.0, 5.0, 0.0], [12.0, 3.0, 0.0]];
        let s = scatter(&Spec { avoid: 3.0, ..spec(40, 0.5) }, &square(20.0), &flat(0.0), &others);
        assert!(!s.points.is_empty());
        for p in &s.points {
            for o in &others {
                assert!(floor_dist2([p.at[0], p.at[1]], [o[0], o[1]]) >= 9.0);
            }
        }
    }

    #[test]
    fn every_area_kind_keeps_its_points_inside() {
        let world = flat(0.0);
        let circle = Region::Circle { center: [3.0, 3.0, 0.5], radius: 4.0, height: 1.0 };
        for p in scatter(&spec(30, 0.3), &circle, &world, &[]).points {
            assert!(floor_dist2([p.at[0], p.at[1]], [3.0, 3.0]) <= 16.0 + 1e-3);
        }
        let frame = Frame { origin: [10.0, 10.0, -1.0], forward: [0.0, 1.0, 0.0], up: [0.0, 0.0, 1.0], size: [6.0, 2.0, 3.0] };
        let volume = Region::Volume(frame);
        // Forward +y, left -x: y in 10..16, x in 8..10.
        for p in scatter(&spec(20, 0.2), &volume, &world, &[]).points {
            assert!((8.0 - 1e-3..=10.0 + 1e-3).contains(&p.at[0]) && (10.0 - 1e-3..=16.0 + 1e-3).contains(&p.at[1]), "{p:?}");
        }
        let flag = Region::Flag { centre: [0.0, 0.0, 0.0], yaw: 0.0, area: Area::boxed([3.0, 1.0]) };
        for p in scatter(&spec(20, 0.2), &flag, &world, &[]).points {
            assert!(p.at[0].abs() <= 3.0 + 1e-3 && p.at[1].abs() <= 1.0 + 1e-3, "{p:?}");
        }
        let path = Area::path(vec![[0.0, 0.0], [6.0, 0.0], [0.0, 6.0]]);
        let flag = Region::Flag { centre: [0.0, 0.0, 0.0], yaw: 0.0, area: path };
        for p in scatter(&spec(15, 0.2), &flag, &world, &[]).points {
            assert!(p.at[0] + p.at[1] <= 6.0 + 1e-3 && p.at[0] >= -1e-3 && p.at[1] >= -1e-3, "{p:?}");
        }
    }
}
