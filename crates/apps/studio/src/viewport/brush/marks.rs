//! A brush of decals: they lie on whatever surface it is held against, a
//! wall and a ceiling as well as a floor
//! (docs/apps/studio/editor-scenario.md, "Decals"). Its darts fall along the
//! way that surface faces, where the others' fall straight down.

use super::*;

/// Sides of the ring it is shown with.
const RING: usize = 24;
/// How far off the surface the ring is shown.
const ON: f32 = geometry::ON_SURFACE;

fn far(a: Vec3, b: Vec3) -> f32 {
    let d = geometry::sub(a, b);
    geometry::dot(d, d).sqrt()
}

/// Two directions across `normal`, square to each other.
fn across(normal: Vec3) -> [Vec3; 2] {
    let side = if normal[2].abs() < 0.9 { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.0] };
    let u = geometry::normalize(geometry::cross(side, normal));
    [u, geometry::cross(normal, u)]
}

/// `at` moved `u` and `v` along `axes`.
fn aside(at: Vec3, axes: [Vec3; 2], u: f32, v: f32) -> Vec3 {
    geometry::add(at, geometry::add(geometry::scale(axes[0], u), geometry::scale(axes[1], v)))
}

/// The ring of a brush of `radius` held at `at` against what faces `normal`.
pub(super) fn ring(at: Vec3, normal: Vec3, radius: f32) -> Vec<Vec3> {
    let axes = across(normal);
    let at = geometry::add(at, geometry::scale(normal, ON));
    (0..RING)
        .map(|i| {
            let (s, c) = (std::f32::consts::TAU * i as f32 / RING as f32).sin_cos();
            aside(at, axes, radius * c, radius * s)
        })
        .collect()
}

impl Painting {
    /// [`Painting::to`] for a brush of decals.
    pub(super) fn mark(&mut self, at: Vec3, last: bool, spec: &Spec, brush: &Brush, world: &[Tri], others: &[Vec3]) -> bool {
        let moved = self.line.last().map(|from| far(*from, at));
        let least = if last { 0.0 } else { self.radius / 2.0 };
        if moved.is_some_and(|m| m <= least) {
            return false;
        }
        let radius = self.radius;
        let region = Region::Stroke { points: vec![at], radius, height: radius + LOOK };
        let ground = Ground::of(spec, brush, &region, world, others);
        let z = [at[2] - radius - LOOK, at[2] + radius + LOOK];
        let near = within(world, [at[0], at[1]], [at[0], at[1]], radius + LOOK, z);
        let held = Held { at, normal: geometry::facing(&near, at, self.eye), radius, near };
        let density = match spec.amount {
            Amount::Density(d) if d.is_finite() => d.max(0.0),
            _ => 0.0,
        };
        self.owed += density * std::f32::consts::PI * radius.powi(2) / DENSITY_FLOOR;
        self.full = false;
        while self.owed >= 1.0 {
            if self.laid.scatter.points.len() >= brush.most() {
                self.full = true;
                break;
            }
            self.owed -= 1.0;
            for throw in 0..ATTEMPTS {
                let dart = held.dart(&ground, &mut self.laid, &mut self.rng, &self.line, others);
                // As in `Painting::to`: ground the stroke has been over has
                // had this dart.
                if throw == 0 && dart == Dart::Off {
                    break;
                }
                if throw == 0 {
                    self.laid.scatter.wanted += 1;
                }
                if dart == Dart::Stands {
                    break;
                }
            }
        }
        self.line.push(at);
        self.normal = held.normal;
        true
    }
}

/// The brush held against a surface.
struct Held {
    at: Vec3,
    normal: Vec3,
    radius: f32,
    near: Vec<Tri>,
}

impl Held {
    fn dart(&self, ground: &Ground<'_>, laid: &mut Laid, rng: &mut Rng, painted: &[Vec3], others: &[Vec3]) -> Dart {
        let (spec, brush) = (ground.spec, ground.brush);
        let (u, v) = (rng.unit(), rng.unit());
        let which = if brush.pieces.len() > 1 { brush.pick(rng.unit()) } else { 0 };
        let room = brush.pieces.get(which).map_or(0.0, |p| p.radius);
        let (s, c) = (std::f32::consts::TAU * v).sin_cos();
        let out = self.radius * u.sqrt();
        // Over the surface, then down to it: not past a corner.
        let from = geometry::add(self.at, geometry::scale(self.normal, LOOK));
        let over = aside(from, across(self.normal), out * c, out * s);
        let reached = far(from, over);
        let to = geometry::scale(geometry::sub(over, from), 1.0 / reached.max(1e-6));
        let missed = &mut laid.scatter;
        if reached > 1e-3 && wall_along(&self.near, from, to).is_some_and(|t| t < reached) {
            missed.walled += 1;
            return Dart::Missed;
        }
        let down = Ray { origin: over, dir: geometry::scale(self.normal, -1.0) };
        let Some(hit) = placing::surface_hit(&self.near, &down).filter(|h| far(h.point, over) <= LOOK + self.radius) else {
            missed.no_ground += 1;
            return Dart::Missed;
        };
        if painted.iter().any(|p| far(*p, hit.point) < self.radius) {
            return Dart::Off;
        }
        let spacing = spec.spacing.max(0.0);
        let near = |(p, r): (&Point, &f32)| far(p.at, hit.point) < spacing.max(room + r);
        let avoid = if spec.avoid > 0.0 { spec.avoid + room } else { 0.0 };
        if missed.points.iter().zip(&laid.radii).any(near) || others.iter().any(|o| far(*o, hit.point) < avoid) {
            missed.crowded += 1;
            return Dart::Missed;
        }
        if ground.is_off_limits(missed, hit.point, hit.normal, room) {
            return Dart::Missed;
        }
        // Turned as it faces, for the line its dot is shown with.
        let ypr = [hit.normal[1].atan2(hit.normal[0]), hit.normal[2].clamp(-1.0, 1.0).asin(), 0.0];
        missed.points.push(Point { at: hit.point, ypr, scale: 1.0, normal: hit.normal });
        missed.pieces.push(which);
        laid.radii.push(room);
        Dart::Stands
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A square of `half` on each side round `at`, facing `n`.
    fn square(at: Vec3, n: Vec3, half: f32) -> Vec<Tri> {
        let axes = across(n);
        let c = [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]].map(|[u, v]| aside(at, axes, u * half, v * half));
        vec![Tri { p: [c[0], c[1], c[2]], n }, Tri { p: [c[0], c[2], c[3]], n }]
    }

    const WALL: Vec3 = [-1.0, 0.0, 0.0];

    /// A floor, and a wall over it at `x = 5` with a face to each side.
    fn room() -> Vec<Tri> {
        let mut world = square([0.0; 3], [0.0, 0.0, 1.0], 30.0);
        world.extend(square([5.0, 0.0, 20.0], WALL, 20.0));
        world.extend(square([5.2, 0.0, 20.0], [1.0, 0.0, 0.0], 20.0));
        world
    }

    fn paint(line: &[Vec3], eye: Vec3) -> Painting {
        let spec = Spec { amount: Amount::Density(80.0), spacing: 0.0, ..Spec::default() };
        let brush = Brush { marks: true, walls: true, ..Brush::default() };
        let mut p = Painting::new(3, 2.0, 2.0);
        p.look_from(Some(eye));
        for (i, at) in line.iter().enumerate() {
            p.to(*at, i + 1 == line.len(), &spec, &brush, &room(), &[]);
        }
        p
    }

    #[test]
    fn a_stroke_up_a_wall_lies_on_its_near_side() {
        let line: Vec<Vec3> = (0..=8).map(|i| [5.0, 0.0, 4.0 + i as f32]).collect();
        let p = paint(&line, [-5.0, 0.0, 5.0]);
        assert!(p.laid().points.len() > 15, "{}", p.laid().points.len());
        for at in &p.laid().points {
            assert!((at.at[0] - 5.0).abs() < 1e-3 && at.normal == WALL, "{at:?}");
        }
        let highest = p.laid().points.iter().map(|p| p.at[2]).fold(0.0, f32::max);
        assert!(highest > 11.0, "it goes up with the brush: {highest}");
        assert!(p.outline().iter().all(|q| (q[0] - 5.0).abs() < 0.1), "its ring lies on the wall");
    }

    #[test]
    fn a_stroke_along_the_floor_stops_at_the_wall() {
        let line: Vec<Vec3> = (0..=8).map(|i| [4.0, i as f32, 0.0]).collect();
        let p = paint(&line, [0.0, 0.0, 9.0]);
        assert!(!p.laid().points.is_empty());
        for at in &p.laid().points {
            assert!(at.at[0] < 5.0 && at.at[2].abs() < 1e-3 && at.normal == [0.0, 0.0, 1.0], "{at:?}");
        }
        assert!(p.laid().walled > 0);
    }
}
