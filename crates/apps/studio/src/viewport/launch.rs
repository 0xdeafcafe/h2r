//! Launchers (docs/apps/studio/editor-scenario.md, "Launchers"): the
//! velocity that carries a player from a launcher to a point under the
//! game's gravity, the arc it flies and whether the level is in its way.
//!
//! Pure over the level's triangles. The arc is stepped as the game steps
//! an airborne biped: 30 ticks a second, gravity taken off the vertical
//! velocity first, then the position moved by the new velocity
//! (docs/engine/sim-objects/object-update-bodies-units.md, "Air control").
//! [`solve`] picks the launch velocity so those steps pass through the
//! target, with the apex the given height over the higher end. The
//! launcher itself (which way its push points and how fast it is) is
//! written by `app::place_tools`.

use scenario_edit::geometry::{self, Ray, Tri, Vec3};

use super::placing;

/// Halo 2's standard gravity, world units a second squared (the float at
/// `0x4455d8`; docs/engine/sim-objects/object-update-bodies-units.md).
pub const GRAVITY: f32 = 4.171_259_4;
/// One game tick, seconds.
pub const TICK: f32 = 1.0 / 30.0;
/// The longest flight the arc is followed for, seconds.
pub const MAX_FLIGHT: f32 = 10.0;
/// The least apex height over the higher end, world units.
pub const MIN_APEX: f32 = 0.25;
/// A surface hit this near the target is the landing, not a block.
pub const LANDING_SLACK: f32 = 0.3;
/// A hit this near the launch point is the launcher's own floor.
const LAUNCH_SLACK: f32 = 0.05;

/// The launch that lands on a point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Launch {
    pub from: Vec3,
    pub to: Vec3,
    /// The arc's highest point's height, world units.
    pub apex: f32,
    /// The velocity at the launch tick, world units a second.
    pub velocity: Vec3,
    pub speed: f32,
    /// The unit direction of [`Launch::velocity`].
    pub dir: Vec3,
    /// Degrees above the horizontal.
    pub elevation: f32,
    /// Seconds from launch to landing.
    pub flight: f32,
    pub gravity: f32,
}

/// The default apex height over the higher end: a quarter of the
/// distance across the floor (a 45 degree launch on the flat), at least
/// [`MIN_APEX`].
pub fn default_apex(from: Vec3, to: Vec3) -> f32 {
    let across = (to[0] - from[0]).hypot(to[1] - from[1]);
    (across / 4.0).max(MIN_APEX)
}

/// The launch from `from` that lands on `to` with its apex `apex` world
/// units over the higher of the two (the default when `None`), under
/// `gravity`.
pub fn solve(from: Vec3, to: Vec3, apex: Option<f32>, gravity: f32) -> Result<Launch, String> {
    if !(gravity.is_finite() && gravity > 0.0) {
        return Err(format!("gravity must be above 0, not {gravity}"));
    }
    if !from.iter().chain(&to).all(|v| v.is_finite()) {
        return Err("the launch point and the target must be finite".into());
    }
    let over = apex.unwrap_or_else(|| default_apex(from, to));
    if !(over.is_finite() && over >= MIN_APEX) {
        return Err(format!("the apex must be at least {MIN_APEX} world units over the higher end, not {over}"));
    }
    let top = from[2].max(to[2]) + over;
    let g = gravity;
    // The continuous arc through both ends and the apex.
    let up = (2.0 * g * (top - from[2])).sqrt();
    let flight = up / g + (2.0 * (top - to[2]) / g).sqrt();
    if flight > MAX_FLIGHT {
        return Err(format!("the flight would take {flight:.1} s, past the {MAX_FLIGHT} s followed: lower the apex"));
    }
    let across = [to[0] - from[0], to[1] - from[1]];
    // Gravity comes off before the move, so n ticks fall g·dt² n(n+1)/2:
    // the continuous arc of a launch half a tick of gravity slower.
    let velocity = [across[0] / flight, across[1] / flight, up + g * TICK / 2.0];
    let speed = geometry::dot(velocity, velocity).sqrt();
    let dir = geometry::scale(velocity, 1.0 / speed);
    let elevation = velocity[2].atan2(velocity[0].hypot(velocity[1])).to_degrees();
    Ok(Launch { from, to, apex: top, velocity, speed, dir, elevation, flight, gravity })
}

/// The arc's positions, one a tick from the launch, up to the landing
/// tick past [`Launch::flight`] (at most [`MAX_FLIGHT`]).
pub fn path(launch: &Launch) -> Vec<Vec3> {
    let ticks = ((launch.flight / TICK).ceil() as usize + 1).min((MAX_FLIGHT / TICK) as usize);
    let mut p = launch.from;
    let mut v = launch.velocity;
    let mut out = vec![p];
    for _ in 0..ticks {
        v[2] -= launch.gravity * TICK;
        p = geometry::add(p, geometry::scale(v, TICK));
        out.push(p);
    }
    out
}

/// Where the arc meets the level.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clearance {
    /// The first segment (from point `i` to `i + 1` of the path) that
    /// meets a surface short of the landing, and where.
    pub blocked: Option<(usize, Vec3)>,
}

impl Clearance {
    pub fn clear(&self) -> bool {
        self.blocked.is_none()
    }
}

/// Sweep the arc's segments against `world`, stopping at the first
/// surface it meets: one within [`LANDING_SLACK`] of `target` is the
/// landing.
pub fn clearance(path: &[Vec3], world: &[Tri], target: Vec3) -> Clearance {
    for (i, seg) in path.windows(2).enumerate() {
        let d = geometry::sub(seg[1], seg[0]);
        let len = geometry::dot(d, d).sqrt();
        if len <= 1e-6 {
            continue;
        }
        let ray = Ray { origin: seg[0], dir: geometry::scale(d, 1.0 / len) };
        let skip = if i == 0 { LAUNCH_SLACK } else { 0.0 };
        let hit = world
            .iter()
            .filter_map(|t| ray.triangle(&t.p))
            .filter(|t| *t > skip && *t <= len)
            .min_by(f32::total_cmp);
        if let Some(t) = hit {
            let at = geometry::add(seg[0], geometry::scale(ray.dir, t));
            let off = geometry::sub(at, target);
            if geometry::dot(off, off).sqrt() <= LANDING_SLACK {
                return Clearance { blocked: None };
            }
            return Clearance { blocked: Some((i, at)) };
        }
    }
    Clearance { blocked: None }
}

/// Which of the launcher's own axes its push follows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Axis {
    /// Its up: a gravity lift stands upright and pushes up.
    #[default]
    Up,
    /// Its forward.
    Forward,
}

impl Axis {
    pub fn id(self) -> &'static str {
        match self {
            Self::Up => "up",
            Self::Forward => "forward",
        }
    }
    pub fn from_id(id: &str) -> Option<Self> {
        [Self::Up, Self::Forward].into_iter().find(|a| a.id() == id)
    }
}

/// The yaw, pitch, roll (radians) that turn the launcher's `axis` onto
/// `dir`, facing the launch across the floor. A straight-up launch keeps
/// `yaw`.
pub fn aim(dir: Vec3, axis: Axis, yaw: f32) -> Vec3 {
    let d = geometry::normalize(dir);
    let across = d[0].hypot(d[1]);
    let heading = if across > 1e-5 { d[1].atan2(d[0]) } else { yaw };
    match axis {
        // forward = (cy·cp, sy·cp, sp).
        Axis::Forward => [heading, d[2].clamp(-1.0, 1.0).asin(), 0.0],
        // With roll 0, up = (-sp·cy, -sp·sy, cp).
        Axis::Up => [heading, (-across).atan2(d[2]), 0.0],
    }
}

/// The launch point of a launcher at `position`: its own position, on
/// the floor under it when it hangs over one (`world`'s first surface
/// within half a unit below).
pub fn launch_point(world: &[Tri], position: Vec3) -> Vec3 {
    placing::drop_to_surface(world, position, 0.01)
        .filter(|h| position[2] - h.point[2] <= 0.5)
        .map_or(position, |h| h.point)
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

    /// A wall across x = `x`, from the floor to `height`.
    fn wall(x: f32, height: f32) -> Vec<Tri> {
        let n = [-1.0, 0.0, 0.0];
        vec![
            Tri { p: [[x, -50.0, 0.0], [x, 50.0, 0.0], [x, 50.0, height]], n },
            Tri { p: [[x, -50.0, 0.0], [x, 50.0, height], [x, -50.0, height]], n },
        ]
    }

    /// Where the stepped arc comes down through the target's height: the
    /// descending segment that crosses it, interpolated.
    fn landing(path: &[Vec3], z: f32) -> Vec3 {
        let seg = path
            .windows(2)
            .find(|s| s[1][2] < s[0][2] && s[0][2] >= z && s[1][2] <= z)
            .expect("the arc comes down through the target's height");
        let t = (seg[0][2] - z) / (seg[0][2] - seg[1][2]);
        geometry::add(seg[0], geometry::scale(geometry::sub(seg[1], seg[0]), t))
    }

    fn near(a: Vec3, b: Vec3, tol: f32) -> bool {
        (0..3).all(|k| (a[k] - b[k]).abs() <= tol)
    }

    #[test]
    fn the_stepped_arc_lands_on_the_target() {
        for (from, to, apex) in [
            ([0.0, 0.0, 0.0], [12.0, 5.0, 0.0], None),
            ([0.0, 0.0, 0.0], [-8.0, 3.0, 4.0], Some(2.0)),
            ([2.0, 2.0, 6.0], [20.0, -4.0, 1.0], Some(0.5)),
            ([0.0, 0.0, 0.0], [30.0, 0.0, 0.0], Some(9.0)),
        ] {
            let launch = solve(from, to, apex, GRAVITY).unwrap();
            let arc = path(&launch);
            let down = landing(&arc, to[2]);
            assert!(near(down, to, 0.02), "{from:?} -> {to:?}: landed at {down:?}");
            // The apex is where it was asked for (within a tick's rise).
            let top = arc.iter().map(|p| p[2]).fold(f32::MIN, f32::max);
            assert!((top - launch.apex).abs() < 0.05, "apex {top} want {}", launch.apex);
            assert!((geometry::dot(launch.dir, launch.dir) - 1.0).abs() < 1e-5);
        }
    }

    #[test]
    fn a_higher_apex_launches_steeper_and_flies_longer() {
        let low = solve([0.0; 3], [10.0, 0.0, 0.0], Some(1.0), GRAVITY).unwrap();
        let high = solve([0.0; 3], [10.0, 0.0, 0.0], Some(5.0), GRAVITY).unwrap();
        assert!(high.elevation > low.elevation && high.flight > low.flight);
        assert!(solve([0.0; 3], [10.0, 0.0, 0.0], Some(0.0), GRAVITY).is_err());
        assert!(solve([0.0; 3], [10.0, 0.0, 0.0], Some(500.0), GRAVITY).is_err());
        assert!(solve([0.0; 3], [10.0, 0.0, 0.0], None, 0.0).is_err());
    }

    #[test]
    fn clearance_finds_a_wall_in_the_way_and_the_landing_is_not_one() {
        let mut world = flat(0.0);
        let launch = solve([0.0; 3], [10.0, 0.0, 0.0], Some(1.0), GRAVITY).unwrap();
        let arc = path(&launch);
        assert!(clearance(&arc, &world, launch.to).clear());
        world.extend(wall(5.0, 3.0));
        let c = clearance(&arc, &world, launch.to);
        let (_, at) = c.blocked.expect("the wall is in the way");
        assert!((at[0] - 5.0).abs() < 1e-3 && at[2] < 3.0, "{at:?}");
        // Over the top of it.
        let over = solve([0.0; 3], [10.0, 0.0, 0.0], Some(4.0), GRAVITY).unwrap();
        assert!(clearance(&path(&over), &world, over.to).clear());
    }

    #[test]
    fn aim_turns_the_push_axis_onto_the_launch() {
        let launch = solve([0.0; 3], [6.0, 8.0, 2.0], Some(3.0), GRAVITY).unwrap();
        let up = geometry::rotation(aim(launch.dir, Axis::Up, 0.0))[2];
        assert!(near(up, launch.dir, 1e-4), "{up:?} {:?}", launch.dir);
        let forward = geometry::rotation(aim(launch.dir, Axis::Forward, 0.0))[0];
        assert!(near(forward, launch.dir, 1e-4), "{forward:?}");
        // Straight up keeps the yaw and stands upright.
        let ypr = aim([0.0, 0.0, 1.0], Axis::Up, 1.0);
        assert!(near(ypr, [1.0, 0.0, 0.0], 1e-6));
    }

    #[test]
    fn the_launch_point_rests_on_the_floor_under_the_launcher() {
        let world = flat(1.0);
        assert!(near(launch_point(&world, [3.0, 4.0, 1.2]), [3.0, 4.0, 1.0], 1e-5));
        // Far above the floor: its own position.
        assert!(near(launch_point(&world, [3.0, 4.0, 9.0]), [3.0, 4.0, 9.0], 1e-5));
    }
}
