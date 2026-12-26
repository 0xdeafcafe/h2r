//! The brush: what a scatter lays and where it may
//! (docs/apps/studio/editor-scenario.md, "The brush"). [`lay`] throws the
//! darts for [`super::scatter::scatter`], which is a brush with nothing
//! set, and for a stroke of several things from a palette.
//!
//! Pure over the level's triangles and what the caller hands in: the
//! things ([`Piece`]) with how often, how big and how wide each is; the
//! limits of slope and height; and what is kept clear ([`Keep`] spawns and
//! paths, [`Water`], walls).

use scenario_edit::geometry::{self, Ray, Tri, Vec3};

use super::placing::{self, Hit};
use super::scatter::{ATTEMPTS, DROP_ABOVE, MAX_JITTER, Point, Region, Rng, Scatter, Spec, Yaw, floor_dist2, wanted};

/// A surface whose up component is less than this is a wall: steeper than
/// 60 degrees.
const WALL_UP: f32 = 0.5;
/// How far over the ground the brush looks for walls: under a player's eye,
/// over a kerb.
const LOOK: f32 = 0.6;
/// How far over the ground a thing's own sides are looked for walls.
const SIDE: f32 = 0.3;
/// The directions round a thing that are looked along.
const SIDES: usize = 8;
/// Floors over one another that are looked through for the brushed one.
const FLOORS: usize = 8;
/// A kept place on another floor than a point does not keep it away.
const SAME_FLOOR: f32 = 3.0;
/// Ground this little over water still counts as under it: water drawn as a
/// solid surface is the ground a dart meets.
const SHORE: f32 = 0.05;

/// One of the things a brush lays.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Piece {
    /// How often it comes, against the others.
    pub weight: f32,
    /// The room it takes across the floor at its own size, world units (0:
    /// only the spacing holds). Two never overlap and none stands in a wall.
    pub radius: f32,
    /// Its least and most scale.
    pub scale: [f32; 2],
}

impl Default for Piece {
    fn default() -> Self {
        Self { weight: 1.0, radius: 0.0, scale: [1.0; 2] }
    }
}

/// A place kept clear: a point (a spawn), or a line (a path).
#[derive(Clone, Debug, PartialEq)]
pub struct Keep {
    pub line: Vec<Vec3>,
    /// How far to either side.
    pub radius: f32,
}

/// Water lying level over a rectangle `[x0, y0, x1, y1]`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pool {
    pub rect: [f32; 4],
    pub height: f32,
}

/// The water a brush keeps out of.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Water {
    pub pools: Vec<Pool>,
    /// Surfaces of any outline: a level's own pools and lakes.
    pub surfaces: Vec<Tri>,
}

/// What a brush lays and what it keeps to. The default lays one thing of no
/// size, anywhere.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Brush {
    pub pieces: Vec<Piece>,
    /// The least and most slope of the ground, degrees from flat.
    pub slope: Option<[f32; 2]>,
    /// The lowest and highest the ground may be, world units.
    pub height: Option<[f32; 2]>,
    /// Never past a wall from where the brush is, nor standing in one.
    pub walls: bool,
    pub keep: Vec<Keep>,
    pub water: Water,
}

impl Brush {
    /// Why it cannot be used, if it cannot.
    pub fn problem(&self) -> Option<String> {
        let range = |what: &str, r: Option<[f32; 2]>| match r {
            Some([lo, hi]) if !(lo.is_finite() && hi.is_finite() && lo <= hi) => {
                Some(format!("{what}: a lowest and a highest, in that order"))
            }
            _ => None,
        };
        range("slope", self.slope).or_else(|| range("height", self.height)).or_else(|| {
            for p in &self.pieces {
                if !(p.weight.is_finite() && p.weight >= 0.0) {
                    return Some("weight: 0 or more".into());
                }
                if !(p.radius.is_finite() && p.radius >= 0.0) {
                    return Some("radius: 0 or more".into());
                }
                if !(p.scale[0] > 0.0 && p.scale[0] <= p.scale[1] && p.scale[1].is_finite()) {
                    return Some("size: a smallest above 0 and a largest, in that order".into());
                }
            }
            (!self.pieces.is_empty() && self.pieces.iter().all(|p| p.weight <= 0.0))
                .then(|| "every weight is 0: nothing would be placed".into())
        })
    }

    /// The piece at `u` (0 to 1) of all the weights.
    fn pick(&self, u: f32) -> usize {
        let total: f32 = self.pieces.iter().map(|p| p.weight).sum();
        let mut left = u * total;
        for (i, p) in self.pieces.iter().enumerate() {
            if p.weight > 0.0 && left < p.weight {
                return i;
            }
            left -= p.weight;
        }
        self.pieces.iter().rposition(|p| p.weight > 0.0).unwrap_or(0)
    }
}

/// Lays `brush` over `region` of `world`, keeping clear of `others` (the
/// other placements' positions) by [`Spec::avoid`]. The same seed lays the
/// same points.
pub fn lay(spec: &Spec, brush: &Brush, region: &Region, world: &[Tri], others: &[Vec3]) -> Scatter {
    let wanted = wanted(spec.amount, region);
    let mut out = Scatter { wanted, ..Scatter::default() };
    if wanted == 0 {
        return out;
    }
    let (bottom, top) = region.z_range();
    let [lo, hi] = region.across();
    let widest = brush.pieces.iter().map(|p| p.radius * p.scale[1]).fold(0.0, f32::max);
    let near = if spec.ground {
        within(world, lo, hi, 0.0, [bottom - DROP_ABOVE, top + DROP_ABOVE])
    } else {
        Vec::new()
    };
    let walls: Vec<Tri> = if brush.walls {
        within(world, lo, hi, widest, [bottom, top + LOOK])
            .into_iter()
            .filter(|t| geometry::normalize(t.n)[2].abs() < WALL_UP)
            .collect()
    } else {
        Vec::new()
    };
    let water = Wet::near(&brush.water, world, lo, hi, bottom - DROP_ABOVE);
    let reach = spec.avoid.max(0.0) + widest;
    let others: Vec<[f32; 2]> = others
        .iter()
        .filter(|p| p[0] >= lo[0] - reach && p[0] <= hi[0] + reach && p[1] >= lo[1] - reach && p[1] <= hi[1] + reach)
        .map(|p| [p[0], p[1]])
        .collect();
    let spacing = spec.spacing.max(0.0);
    let jitter = spec.scale_jitter.clamp(0.0, MAX_JITTER);
    // Each point's own radius, beside `out.points`.
    let mut radii: Vec<f32> = Vec::new();
    let mut rng = Rng(spec.seed);
    for _ in 0..wanted * ATTEMPTS {
        if out.points.len() >= wanted {
            break;
        }
        let (u, v) = (rng.unit(), rng.unit());
        // Nothing more is drawn for one plain thing, so a seed's points stay
        // what they are.
        let which = if brush.pieces.len() > 1 { brush.pick(rng.unit()) } else { 0 };
        let piece = brush.pieces.get(which).copied().unwrap_or_default();
        let [least, most] = piece.scale;
        let size = if most > least { least + rng.unit() * (most - least) } else { least };
        let radius = piece.radius * size;
        let Some(xy) = region.sample(u, v) else { continue };
        let crowds = |(p, r): (&Point, &f32)| {
            floor_dist2([p.at[0], p.at[1]], xy) < spacing.max(radius + r).powi(2)
        };
        let avoid = if spec.avoid > 0.0 { spec.avoid + radius } else { 0.0 };
        if out.points.iter().zip(&radii).any(crowds)
            || (avoid > 0.0 && others.iter().any(|o| floor_dist2(*o, xy) < avoid * avoid))
        {
            out.crowded += 1;
            continue;
        }
        let from = region.held_at(xy).filter(|_| brush.walls);
        let (at, normal) = if spec.ground {
            let column = region.column(xy);
            match ground(&near, xy, column, from.map(|f| f[2])) {
                Some(hit) => (hit.point, hit.normal),
                None => {
                    out.no_ground += 1;
                    continue;
                }
            }
        } else {
            ([xy[0], xy[1], region.rest_z()], [0.0, 0.0, 1.0])
        };
        if brush.slope.is_some_and(|[lo, hi]| {
            let slope = normal[2].clamp(-1.0, 1.0).acos().to_degrees();
            // A flat floor's normal is not always exactly up.
            slope < lo - 0.01 || slope > hi + 0.01
        }) {
            out.steep += 1;
            continue;
        }
        if brush.height.is_some_and(|[lo, hi]| at[2] < lo || at[2] > hi) {
            out.outside += 1;
            continue;
        }
        if water.over(at) {
            out.wet += 1;
            continue;
        }
        if brush.keep.iter().any(|k| k.holds(at, radius)) {
            out.kept += 1;
            continue;
        }
        if brush.walls && (from.is_some_and(|f| past_a_wall(&walls, f, at)) || in_a_wall(&walls, at, radius)) {
            out.walled += 1;
            continue;
        }
        let yaw = match spec.yaw {
            Yaw::Random => rng.unit() * std::f32::consts::TAU,
            Yaw::Fixed(y) => y,
        };
        let [pitch, roll] = if spec.align { placing::tilt_to_normal(yaw, normal).unwrap_or([0.0; 2]) } else { [0.0; 2] };
        let scale = if jitter > 0.0 { size * (1.0 + (rng.unit() * 2.0 - 1.0) * jitter) } else { size };
        out.points.push(Point { at, ypr: [yaw, pitch, roll], scale, normal });
        out.pieces.push(which);
        radii.push(radius);
    }
    out
}

/// The triangles of `world` that reach into a box across the floor, `more`
/// wider each way, and between two heights.
fn within(world: &[Tri], lo: [f32; 2], hi: [f32; 2], more: f32, z: [f32; 2]) -> Vec<Tri> {
    let spans = |t: &Tri, k: usize, from: f32, to: f32| {
        let on = t.p.iter().map(|p| p[k]);
        on.clone().fold(f32::MAX, f32::min) <= to && on.fold(f32::MIN, f32::max) >= from
    };
    world
        .iter()
        .filter(|t| {
            spans(t, 0, lo[0] - more, hi[0] + more) && spans(t, 1, lo[1] - more, hi[1] + more) && spans(t, 2, z[0], z[1])
        })
        .copied()
        .collect()
}

/// The ground at `xy` between `bottom` and `top`: the first surface down,
/// or with `floor`, the height the brush is held at, the nearest to it. A
/// roof or a walkway over a brushed floor is not where a rock goes.
fn ground(near: &[Tri], xy: [f32; 2], (bottom, top): (f32, f32), floor: Option<f32>) -> Option<Hit> {
    let mut from = top + DROP_ABOVE;
    let mut best: Option<Hit> = None;
    let floors = if floor.is_some() { FLOORS } else { 1 };
    for _ in 0..floors {
        let ray = Ray { origin: [xy[0], xy[1], from], dir: [0.0, 0.0, -1.0] };
        let Some(hit) = placing::surface_hit(near, &ray).filter(|h| h.point[2] >= bottom - DROP_ABOVE) else { break };
        let off = |h: &Hit| (h.point[2] - floor.unwrap_or(h.point[2])).abs();
        if best.as_ref().is_none_or(|b| off(&hit) < off(b)) {
            best = Some(hit);
        }
        from = hit.point[2] - DROP_ABOVE;
    }
    best
}

/// The nearest of `walls` along `dir` (a unit) from `origin`.
fn wall_along(walls: &[Tri], origin: Vec3, dir: Vec3) -> Option<f32> {
    let ray = Ray { origin, dir };
    walls.iter().filter_map(|t| ray.triangle(&t.p)).min_by(f32::total_cmp)
}

/// Whether a wall stands between where the brush is held and `at`.
fn past_a_wall(walls: &[Tri], from: Vec3, at: Vec3) -> bool {
    let up = |p: Vec3| [p[0], p[1], p[2] + LOOK];
    let to = geometry::sub(up(at), up(from));
    let far = geometry::dot(to, to).sqrt();
    far > 1e-3 && wall_along(walls, up(from), geometry::scale(to, 1.0 / far)).is_some_and(|t| t < far)
}

/// Whether something `radius` wide standing at `at` would reach into a wall.
fn in_a_wall(walls: &[Tri], at: Vec3, radius: f32) -> bool {
    radius > 0.0
        && (0..SIDES).any(|i| {
            let (s, c) = (std::f32::consts::TAU * i as f32 / SIDES as f32).sin_cos();
            wall_along(walls, [at[0], at[1], at[2] + SIDE], [c, s, 0.0]).is_some_and(|t| t < radius)
        })
}

/// The water near a brushed area, and what may hold it off the ground there.
struct Wet<'a> {
    pools: &'a [Pool],
    surfaces: Vec<Tri>,
    solid: Vec<Tri>,
}

impl<'a> Wet<'a> {
    fn near(water: &'a Water, world: &[Tri], lo: [f32; 2], hi: [f32; 2], bottom: f32) -> Self {
        let surfaces = within(&water.surfaces, lo, hi, 0.0, [bottom, f32::MAX]);
        let top = water.pools.iter().map(|p| p.height).chain(surfaces.iter().flat_map(|t| t.p.map(|p| p[2])));
        let top = top.fold(f32::MIN, f32::max);
        let solid = if top > bottom { within(world, lo, hi, 0.0, [bottom, top]) } else { Vec::new() };
        Self { pools: &water.pools, surfaces, solid }
    }

    /// Whether `at` lies under water with nothing solid between: a room under
    /// a pool, or below the height of the sea outside, is dry.
    fn over(&self, at: Vec3) -> bool {
        let up = |z: f32| Ray { origin: [at[0], at[1], z], dir: [0.0, 0.0, 1.0] };
        let low = up(at[2] - SHORE);
        let pools = self.pools.iter().filter_map(|p| p.height_at([at[0], at[1]]));
        let surfaces = self.surfaces.iter().filter_map(|t| low.triangle(&t.p)).map(|d| low.origin[2] + d);
        let clear = up(at[2] + SHORE);
        let roof = |height: f32| {
            self.solid.iter().filter_map(|t| clear.triangle(&t.p)).any(|d| clear.origin[2] + d < height - SHORE)
        };
        pools.chain(surfaces).any(|height| height > low.origin[2] && !roof(height))
    }
}

impl Pool {
    /// How high it lies at `xy`, where it does.
    fn height_at(&self, xy: [f32; 2]) -> Option<f32> {
        let [x0, y0, x1, y1] = self.rect;
        let inside = xy[0] >= x0.min(x1) && xy[0] <= x0.max(x1) && xy[1] >= y0.min(y1) && xy[1] <= y0.max(y1);
        inside.then_some(self.height)
    }
}

impl Keep {
    fn holds(&self, at: Vec3, radius: f32) -> bool {
        nearest(&self.line, [at[0], at[1]]).is_some_and(|(p, d2)| {
            d2 < (self.radius + radius).powi(2) && (p[2] - at[2]).abs() <= SAME_FLOOR
        })
    }
}

/// The point of the line through `line` nearest `xy` across the floor, and
/// how far it is, squared.
pub fn nearest(line: &[Vec3], xy: [f32; 2]) -> Option<(Vec3, f32)> {
    let alone = line.first().map(|p| (*p, floor_dist2([p[0], p[1]], xy)));
    line.windows(2)
        .map(|w| {
            let (a, d) = (w[0], geometry::sub(w[1], w[0]));
            let long2 = d[0] * d[0] + d[1] * d[1];
            let t = if long2 > 0.0 { (((xy[0] - a[0]) * d[0] + (xy[1] - a[1]) * d[1]) / long2).clamp(0.0, 1.0) } else { 0.0 };
            let p = geometry::add(a, geometry::scale(d, t));
            (p, floor_dist2([p[0], p[1]], xy))
        })
        .chain(alone)
        .min_by(|a, b| a.1.total_cmp(&b.1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::viewport::scatter::{Amount, scatter};

    /// A flat square of floor from `lo` to `hi` at height `z`.
    fn floor(lo: [f32; 2], hi: [f32; 2], z: f32) -> Vec<Tri> {
        let c = |x: f32, y: f32| [x, y, z];
        let n = [0.0, 0.0, 1.0];
        vec![
            Tri { p: [c(lo[0], lo[1]), c(hi[0], lo[1]), c(hi[0], hi[1])], n },
            Tri { p: [c(lo[0], lo[1]), c(hi[0], hi[1]), c(lo[0], hi[1])], n },
        ]
    }

    /// A wall along y at `x`, `height` high.
    fn wall(x: f32, height: f32) -> Vec<Tri> {
        let n = [-1.0, 0.0, 0.0];
        vec![
            Tri { p: [[x, -50.0, 0.0], [x, 50.0, 0.0], [x, 50.0, height]], n },
            Tri { p: [[x, -50.0, 0.0], [x, 50.0, height], [x, -50.0, height]], n },
        ]
    }

    const WIDE: ([f32; 2], [f32; 2]) = ([-50.0; 2], [50.0; 2]);

    fn spec(n: usize) -> Spec {
        Spec { amount: Amount::Count(n), spacing: 0.2, ..Spec::default() }
    }

    fn stroke() -> Region {
        Region::stroke(&[[0.0, 0.0, 0.0], [10.0, 0.0, 0.0]], 3.0, 2.0)
    }

    #[test]
    fn a_plain_brush_is_the_scatter() {
        let area = Region::Box { min: [0.0, 0.0, -1.0], max: [20.0, 20.0, 5.0] };
        let world = floor(WIDE.0, WIDE.1, 0.0);
        let spec = Spec { scale_jitter: 0.3, ..spec(30) };
        assert_eq!(lay(&spec, &Brush::default(), &area, &world, &[]), scatter(&spec, &area, &world, &[]));
    }

    #[test]
    fn weights_say_how_often_each_comes() {
        let world = floor(WIDE.0, WIDE.1, 0.0);
        let piece = |weight| Piece { weight, ..Piece::default() };
        let brush = Brush { pieces: vec![piece(3.0), piece(0.0), piece(1.0)], ..Brush::default() };
        let area = Region::Box { min: [-40.0, -40.0, -1.0], max: [40.0, 40.0, 5.0] };
        let s = lay(&Spec { spacing: 0.0, ..spec(400) }, &brush, &area, &world, &[]);
        let times = |k| s.pieces.iter().filter(|p| **p == k).count();
        assert_eq!((s.points.len(), s.pieces.len(), times(1)), (400, 400, 0));
        assert!((240..=360).contains(&times(0)), "{}", times(0));
    }

    #[test]
    fn things_of_a_size_do_not_overlap() {
        let world = floor(WIDE.0, WIDE.1, 0.0);
        let brush = Brush {
            pieces: vec![
                Piece { radius: 1.5, scale: [1.0, 1.0], ..Piece::default() },
                Piece { radius: 0.5, scale: [1.0, 1.0], ..Piece::default() },
            ],
            ..Brush::default()
        };
        let area = Region::Box { min: [-20.0, -20.0, -1.0], max: [20.0, 20.0, 5.0] };
        let s = lay(&spec(60), &brush, &area, &world, &[]);
        assert!(s.points.len() > 20);
        let radius = |i: usize| brush.pieces[s.pieces[i]].radius;
        for i in 0..s.points.len() {
            for j in i + 1..s.points.len() {
                let (a, b) = (s.points[i].at, s.points[j].at);
                assert!((a[0] - b[0]).hypot(a[1] - b[1]) >= radius(i) + radius(j) - 1e-4);
            }
        }
    }

    #[test]
    fn sizes_stay_between_the_least_and_the_most() {
        let world = floor(WIDE.0, WIDE.1, 0.0);
        let brush = Brush { pieces: vec![Piece { scale: [0.5, 2.0], ..Piece::default() }], ..Brush::default() };
        let s = lay(&spec(40), &brush, &stroke(), &world, &[]);
        assert!(s.points.iter().all(|p| (0.5..=2.0).contains(&p.scale)));
        assert!(s.points.iter().any(|p| p.scale < 0.9) && s.points.iter().any(|p| p.scale > 1.4));
    }

    #[test]
    fn slope_and_height_keep_it_to_the_hillside_asked_for() {
        // Flat to x = 0, then rising 45 degrees to x = 20.
        let mut world = floor([-20.0, -20.0], [0.0, 20.0], 0.0);
        let n = geometry::normalize([-1.0, 0.0, 1.0]);
        world.push(Tri { p: [[0.0, -20.0, 0.0], [20.0, -20.0, 20.0], [20.0, 20.0, 20.0]], n });
        world.push(Tri { p: [[0.0, -20.0, 0.0], [20.0, 20.0, 20.0], [0.0, 20.0, 0.0]], n });
        let area = Region::Box { min: [-20.0, -20.0, -1.0], max: [20.0, 20.0, 25.0] };
        let flat = Brush { slope: Some([0.0, 30.0]), ..Brush::default() };
        let s = lay(&spec(40), &flat, &area, &world, &[]);
        assert_eq!(s.points.len(), 40, "{:?}", s.short());
        assert!(s.points.iter().all(|p| p.at[0] <= 0.0) && s.steep > 0);
        let high = Brush { slope: Some([30.0, 60.0]), height: Some([5.0, 10.0]), ..Brush::default() };
        let s = lay(&spec(20), &high, &area, &world, &[]);
        assert!(!s.points.is_empty() && s.outside > 0);
        assert!(s.points.iter().all(|p| (5.0..=10.0).contains(&p.at[2])));
    }

    #[test]
    fn a_stroke_never_reaches_through_a_wall_nor_stands_in_one() {
        let mut world = floor(WIDE.0, WIDE.1, 0.0);
        world.extend(wall(4.0, 3.0));
        // Up along the wall, whose far side is in the brush's reach.
        let along = Region::stroke(&[[3.0, -8.0, 0.0], [3.0, 8.0, 0.0]], 3.0, 2.0);
        let open = lay(&spec(60), &Brush::default(), &along, &world, &[]);
        assert!(open.points.iter().any(|p| p.at[0] > 4.0), "the test needs a far side");
        let brush = Brush { walls: true, pieces: vec![Piece { radius: 0.5, ..Piece::default() }], ..Brush::default() };
        let s = lay(&spec(60), &brush, &along, &world, &[]);
        assert!(!s.points.is_empty() && s.walled > 0);
        assert!(s.points.iter().all(|p| p.at[0] <= 3.5 + 1e-3), "{:?}", s.points);
    }

    #[test]
    fn a_floor_is_brushed_under_its_roof() {
        let mut world = floor(WIDE.0, WIDE.1, 0.0);
        world.extend(floor(WIDE.0, WIDE.1, 1.5));
        let brush = Brush { walls: true, ..Brush::default() };
        let s = lay(&spec(20), &brush, &stroke(), &world, &[]);
        assert_eq!(s.points.len(), 20);
        assert!(s.points.iter().all(|p| p.at[2].abs() < 1e-3));
    }

    #[test]
    fn spawns_paths_and_water_are_kept_clear() {
        let world = floor(WIDE.0, WIDE.1, 0.0);
        let area = Region::Box { min: [-10.0, -10.0, -1.0], max: [10.0, 10.0, 5.0] };
        let brush = Brush {
            keep: vec![
                Keep { line: vec![[5.0, 5.0, 0.0]], radius: 2.0 },
                Keep { line: vec![[-10.0, -5.0, 0.0], [10.0, -5.0, 0.0]], radius: 1.0 },
                // A path on a bridge far over it changes nothing here.
                Keep { line: vec![[0.0, 0.0, 9.0]], radius: 50.0 },
            ],
            water: Water { pools: vec![Pool { rect: [-10.0, 0.0, 0.0, 10.0], height: 0.5 }], ..Water::default() },
            ..Brush::default()
        };
        let s = lay(&spec(80), &brush, &area, &world, &[]);
        assert!(!s.points.is_empty() && s.kept > 0 && s.wet > 0);
        for p in &s.points {
            assert!((p.at[0] - 5.0).hypot(p.at[1] - 5.0) >= 2.0, "{p:?}");
            assert!((p.at[1] + 5.0).abs() >= 1.0, "{p:?}");
            assert!(p.at[0] > 0.0 || p.at[1] < 0.0, "{p:?}");
        }
        assert!(s.short().is_none_or(|why| why.contains("water")));
    }

    #[test]
    fn a_lake_of_any_outline_is_kept_clear_and_a_room_under_it_is_not() {
        let mut world = floor(WIDE.0, WIDE.1, 0.0);
        // Half the lake lies on a roof 2 over the floor.
        world.extend(floor([-10.0, 0.0], [10.0, 10.0], 2.0));
        let n = [0.0, 0.0, 1.0];
        // The triangle under the diagonal, west of it.
        let surfaces = vec![Tri { p: [[-10.0, -10.0, 3.0], [10.0, 10.0, 3.0], [-10.0, 10.0, 3.0]], n }];
        let brush = Brush { water: Water { surfaces, ..Water::default() }, ..Brush::default() };
        let area = Region::Box { min: [-10.0, -10.0, -1.0], max: [10.0, 10.0, 1.0] };
        let s = lay(&spec(80), &brush, &area, &world, &[]);
        assert!(s.wet > 0);
        for p in &s.points {
            assert!(p.at[1] >= 0.0 || p.at[1] <= p.at[0], "under the lake: {p:?}");
        }
        assert!(s.points.iter().any(|p| p.at[1] > 0.0 && p.at[1] > p.at[0]), "the room under it is dry");
    }

    #[test]
    fn water_drawn_as_solid_ground_takes_nothing() {
        // The dart meets the water itself, at its own height.
        let world = floor(WIDE.0, WIDE.1, 1.0);
        let area = Region::Box { min: [-10.0, -10.0, 0.0], max: [10.0, 10.0, 5.0] };
        let pools = vec![Pool { rect: [-10.0, -10.0, 10.0, 10.0], height: 1.0 }];
        let brush = Brush { water: Water { pools, ..Water::default() }, ..Brush::default() };
        let s = lay(&spec(10), &brush, &area, &world, &[]);
        assert!(s.points.is_empty() && s.wet > 0);
        assert_eq!(lay(&spec(10), &Brush::default(), &area, &world, &[]).points.len(), 10);
    }

    #[test]
    fn a_stroke_covers_its_path_evenly() {
        let world = floor(WIDE.0, WIDE.1, 0.0);
        // Out and back over itself, with a corner.
        let line = [[-10.0, 0.0, 0.0], [10.0, 0.0, 0.0], [10.0, 10.0, 0.0], [-10.0, 0.0, 0.0]];
        let region = Region::stroke(&line, 2.0, 1.0);
        let s = lay(&Spec { spacing: 0.0, ..spec(400) }, &Brush::default(), &region, &world, &[]);
        assert_eq!(s.points.len(), 400);
        for p in &s.points {
            let (_, d2) = nearest(&line, [p.at[0], p.at[1]]).expect("a line");
            assert!(d2.sqrt() <= 2.0 + 1e-3, "{p:?}");
        }
        // A straight stroke's floor is a rectangle and two half discs.
        let want = 10.0 * 6.0 + std::f32::consts::PI * 9.0;
        assert!((stroke().floor() - want).abs() < want * 0.03, "{} not {want}", stroke().floor());
        // A click is a disc.
        let click = Region::stroke(&[[1.0, 1.0, 0.0]], 2.0, 1.0);
        assert!((click.floor() - std::f32::consts::PI * 4.0).abs() < 0.5);
    }

    #[test]
    fn a_brush_that_cannot_be_used_says_why() {
        assert_eq!(Brush::default().problem(), None);
        let of = |p: Piece| Brush { pieces: vec![p], ..Brush::default() }.problem();
        assert!(of(Piece { weight: 0.0, ..Piece::default() }).unwrap().contains("weight"));
        assert!(of(Piece { scale: [2.0, 1.0], ..Piece::default() }).unwrap().contains("size"));
        assert!(of(Piece { radius: f32::NAN, ..Piece::default() }).unwrap().contains("radius"));
        let b = Brush { slope: Some([40.0, 10.0]), ..Brush::default() };
        assert!(b.problem().unwrap().contains("slope"));
    }
}
