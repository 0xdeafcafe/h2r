//! Sapien's tool options for placing and nudging
//! (docs/tools/scenario-edit/scenario-editor.md, "Tool options"): where a new entry
//! goes and how it sits, and what the nudge keys do to the selection.
//!
//! [`ToolOptions`] holds the switches; the functions here are pure over
//! the level's triangles and the markers, so the viewport's pointer
//! ([`super::tools`]), the nudge keys ([`crate::ui::tool_options`]) and the
//! `tool.*` agent methods ([`crate::api`]) all place and nudge the same
//! way.
//!
//! - **Gravity**: the entry drops to the first surface below it.
//! - **Snap to markers**: a point near a placement's marker goes onto it.
//! - **Snap to normal**: pitch and roll tilt the entry's up to the
//!   surface's normal.
//! - **Random yaw / pitch / roll**: a new entry is turned by chance.
//! - **Max nudge slope**: with gravity, a nudge onto a surface steeper
//!   than this is refused.

use scenario_edit::geometry::{self, Marker, Ray, Tri, Vec3};
use scenario_edit::{BlockKind, LabelKind, Scenario, Transform};

use super::StageAction;

/// A marker within this many world units of the point takes it.
pub const MARKER_SNAP_RADIUS: f32 = 1.0;
/// Pitch and roll jitter reach this many degrees either way: the yaw
/// turns a full circle, the tilt keeps an object near upright.
pub const RANDOM_TILT_DEGREES: f32 = 15.0;
/// How far above a point gravity starts the drop.
pub const DROP_LIFT: f32 = 0.5;

/// Measurements of the scenario picture from the latest UI frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewportSample {
    pub pixels: [u32; 2],
    pub eye: Option<Vec3>,
    pub hit: Option<Vec3>,
}

/// The tool options, one set for the Level viewport.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ToolOptions {
    /// Translate nudge: world units one key press moves the selection.
    pub nudge: f32,
    /// Angular nudge: degrees one key press turns the selection.
    pub angle_nudge: f32,
    /// With gravity, the steepest surface (degrees from flat) a nudge may
    /// land on.
    pub max_slope: f32,
    /// New entries and nudged ones rest on the surface below.
    pub gravity: bool,
    /// New entries near a placement's marker go onto it.
    pub snap_markers: bool,
    /// New entries tilt to the surface's normal.
    pub snap_normal: bool,
    /// Fraction of the surface tilt when snapping is enabled.
    pub lean: f32,
    /// Distance below the landing point, in world units.
    pub sink: f32,
    /// Scale range for a Library piece.
    pub piece_size: [f32; 2],
    /// Snap to ground and a slide tilt the placement to the surface's
    /// normal. Off: it keeps its own turn.
    pub ground_align: bool,
    /// The move gizmo slides the selection over the surface under the
    /// pointer instead of along its axes (holding Shift does it for one
    /// drag).
    pub slide: bool,
    /// Yaw, pitch and roll at random on create.
    pub random: [bool; 3],
    /// The footer's pointer, camera and speed readout.
    pub readout: bool,
    /// The random turns' generator state (settable, so a run repeats).
    seed: u64,
    /// The last hovered placement point, respecting grid snap, for Paste.
    pub pointer: Option<Vec3>,
    pub shown: Option<ViewportSample>,
}

impl Default for ToolOptions {
    fn default() -> Self {
        Self {
            nudge: 0.1,
            angle_nudge: 5.0,
            max_slope: 45.0,
            gravity: false,
            snap_markers: false,
            snap_normal: false,
            lean: 1.0,
            sink: 0.0,
            piece_size: [1.0; 2],
            ground_align: false,
            slide: false,
            random: [false; 3],
            readout: true,
            seed: 0x9e37_79b9_7f4a_7c15,
            pointer: None,
            shown: None,
        }
    }
}

impl ToolOptions {
    /// Restart the random turns from `seed`.
    pub fn set_seed(&mut self, seed: u64) {
        self.seed = seed | 1;
    }

    /// Whether a new entry is turned by chance.
    pub fn any_random(&self) -> bool {
        self.random.iter().any(|&on| on)
    }

    fn next(&mut self) -> f32 {
        // xorshift64*: a unit in [0, 1).
        let mut x = self.seed;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.seed = x;
        let r = x.wrapping_mul(0x2545_f491_4f6c_dd1d);
        (r >> 40) as f32 / (1u64 << 24) as f32
    }

    /// One of `count` by chance, from none.
    pub(crate) fn one_of(&mut self, count: usize) -> usize {
        ((self.next() * count as f32) as usize).min(count.saturating_sub(1))
    }

    /// One Library piece. A preview uses a copy of the generator, so it
    /// lands with exactly the same turn and size as the next click.
    pub fn piece(&mut self, world: &[Tri], markers: &[Marker], hit: Hit, keep_height: bool) -> Placed {
        let jitter = self.jitter();
        let mut options = *self;
        if keep_height {
            options.gravity = false;
            options.sink = 0.0;
        }
        let mut placed = resolve(&options, world, markers, hit, jitter);
        let [lo, hi] = self.piece_size;
        placed.scale = if lo == hi { lo } else { lo + self.next() * (hi - lo) };
        placed
    }

    /// The units in [0, 1) for a new entry's yaw, pitch and roll: drawn
    /// for the axes switched on (the others stay 0.5, no turn), so an
    /// entry with random off never moves the generator.
    pub fn jitter(&mut self) -> [f32; 3] {
        let mut out = [0.5; 3];
        for (axis, on) in self.random.into_iter().enumerate() {
            if on {
                out[axis] = self.next();
            }
        }
        out
    }
}

/// Where a ray met the level, and the way the surface faces (toward the
/// ray).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub point: Vec3,
    pub normal: Vec3,
}

/// The nearest surface of `world` that `ray` meets.
pub fn surface_hit(world: &[Tri], ray: &Ray) -> Option<Hit> {
    let (t, tri) = world
        .iter()
        .filter_map(|tri| ray.triangle(&tri.p).map(|t| (t, tri)))
        .min_by(|a, b| a.0.total_cmp(&b.0))?;
    let normal = geometry::normalize(tri.n);
    let normal = if geometry::dot(normal, ray.dir) > 0.0 {
        geometry::scale(normal, -1.0)
    } else {
        normal
    };
    Some(Hit {
        point: geometry::add(ray.origin, geometry::scale(ray.dir, t)),
        normal,
    })
}

/// Gravity: the first surface below `from`, starting the drop `lift`
/// above it (a point already on the surface finds it).
pub fn drop_to_surface(world: &[Tri], from: Vec3, lift: f32) -> Option<Hit> {
    let ray = Ray {
        origin: geometry::add(from, [0.0, 0.0, lift]),
        dir: [0.0, 0.0, -1.0],
    };
    surface_hit(world, &ray)
}

/// The marker nearest `point` within [`MARKER_SNAP_RADIUS`], if any.
pub fn nearest_marker(markers: &[Marker], point: Vec3) -> Option<&Marker> {
    markers
        .iter()
        .map(|m| {
            let d = geometry::sub(m.position, point);
            (geometry::dot(d, d).sqrt(), m)
        })
        .filter(|(d, _)| *d <= MARKER_SNAP_RADIUS)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, m)| m)
}

pub use scenario_edit::geometry::tilt_to_normal;

/// A new entry's resolved place: where, and how it is turned. `turned` is
/// false when no option turned it, so it keeps the entry's own rotation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub at: Vec3,
    pub ypr: Vec3,
    pub turned: bool,
    pub scale: f32,
}

impl Placed {
    /// A turn about a sloping floor keeps the object's up direction.
    pub(crate) fn turn_by(&mut self, degrees: f32, on_slope: bool) {
        let up = geometry::rotation(self.ypr)[2];
        self.ypr[0] += degrees.to_radians();
        if on_slope && let Some([pitch, roll]) = tilt_to_normal(self.ypr[0], up) {
            self.ypr[1] = pitch;
            self.ypr[2] = roll;
        }
        self.turned = true;
    }
}

/// Where a new entry goes and how it sits, from where the cursor met the
/// level (`hit`) and the generator's `jitter` ([`ToolOptions::jitter`]).
pub fn resolve(
    options: &ToolOptions,
    world: &[Tri],
    markers: &[Marker],
    hit: Hit,
    jitter: [f32; 3],
) -> Placed {
    let mut at = hit.point;
    let mut normal = hit.normal;
    let mut snapped = false;
    if options.snap_markers
        && let Some(marker) = nearest_marker(markers, at)
    {
        at = marker.position;
        snapped = true;
    }
    if options.gravity
        && !snapped
        && let Some(under) = drop_to_surface(world, at, DROP_LIFT)
    {
        at = under.point;
        normal = under.normal;
    }
    let tau = std::f32::consts::TAU;
    let tilt = RANDOM_TILT_DEGREES.to_radians();
    let yaw = if options.random[0] { jitter[0] * tau } else { 0.0 };
    let [mut pitch, mut roll] = if options.snap_normal && !snapped {
        tilt_to_normal(yaw, normal).unwrap_or([0.0; 2]).map(|angle| angle * options.lean)
    } else {
        [0.0; 2]
    };
    if options.random[1] {
        pitch += (jitter[1] * 2.0 - 1.0) * tilt;
    }
    if options.random[2] {
        roll += (jitter[2] * 2.0 - 1.0) * tilt;
    }
    if !snapped {
        at[2] -= options.sink;
    }
    Placed {
        at,
        scale: 1.0,
        ypr: [yaw, pitch, roll],
        turned: options.snap_normal && !snapped || options.any_random(),
    }
}

/// The actions that place a new entry: it is added where it goes, then
/// turned (selected by the add, so the gesture reaches it).
pub fn place_actions(kind: BlockKind, like: Option<usize>, placed: Placed) -> Vec<StageAction> {
    let mut actions = vec![StageAction::PlaceAt(kind, like, placed.at)];
    actions.extend(turn_actions(placed));
    actions
}

/// The turn of an entry just added, when the tool options give it one.
pub fn turn_actions(placed: Placed) -> Vec<StageAction> {
    if !placed.turned {
        return Vec::new();
    }
    vec![StageAction::GestureSet { position: placed.at, ypr: placed.ypr }, StageAction::EndGesture]
}

/// One nudge key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nudge {
    Forward,
    Back,
    Left,
    Right,
    Up,
    Down,
    YawLeft,
    YawRight,
    PitchUp,
    PitchDown,
    RollLeft,
    RollRight,
}

impl Nudge {
    pub const ALL: [Nudge; 12] = [
        Nudge::Forward,
        Nudge::Back,
        Nudge::Left,
        Nudge::Right,
        Nudge::Up,
        Nudge::Down,
        Nudge::YawLeft,
        Nudge::YawRight,
        Nudge::PitchUp,
        Nudge::PitchDown,
        Nudge::RollLeft,
        Nudge::RollRight,
    ];

    /// The API's name for the key.
    pub fn id(self) -> &'static str {
        match self {
            Nudge::Forward => "forward",
            Nudge::Back => "back",
            Nudge::Left => "left",
            Nudge::Right => "right",
            Nudge::Up => "up",
            Nudge::Down => "down",
            Nudge::YawLeft => "yaw_left",
            Nudge::YawRight => "yaw_right",
            Nudge::PitchUp => "pitch_up",
            Nudge::PitchDown => "pitch_down",
            Nudge::RollLeft => "roll_left",
            Nudge::RollRight => "roll_right",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|n| n.id() == id)
    }
}

/// The world axis nearest the camera's heading `yaw`: the nudge keys move
/// along the grid, whichever way the camera looks.
fn heading_axis(yaw: f32) -> Vec3 {
    let (s, c) = yaw.sin_cos();
    if c.abs() >= s.abs() {
        [c.signum(), 0.0, 0.0]
    } else {
        [0.0, s.signum(), 0.0]
    }
}

/// The transform a nudge key makes of `at`: moved a translate step along
/// the camera's heading axis (or the entry's own axes when `local`), or
/// turned an angular step. With gravity a move rests on the surface below
/// and is refused when that surface is steeper than
/// [`ToolOptions::max_slope`]. Returns the new position and yaw, pitch,
/// roll (radians).
pub fn nudge(
    options: &ToolOptions,
    world: &[Tri],
    at: &Transform,
    key: Nudge,
    camera_yaw: f32,
    local: bool,
) -> Result<(Vec3, Vec3), String> {
    let mut position = at.position;
    let mut ypr = at.ypr();
    let turn = options.angle_nudge.to_radians();
    match key {
        Nudge::YawLeft => ypr[0] += turn,
        Nudge::YawRight => ypr[0] -= turn,
        Nudge::PitchUp => ypr[1] += turn,
        Nudge::PitchDown => ypr[1] -= turn,
        Nudge::RollLeft => ypr[2] -= turn,
        Nudge::RollRight => ypr[2] += turn,
        _ => {
            let [forward, left, up] = if local {
                geometry::rotation(ypr)
            } else {
                let f = heading_axis(camera_yaw);
                [f, [-f[1], f[0], 0.0], [0.0, 0.0, 1.0]]
            };
            let (axis, sign) = match key {
                Nudge::Forward => (forward, 1.0),
                Nudge::Back => (forward, -1.0),
                Nudge::Left => (left, 1.0),
                Nudge::Right => (left, -1.0),
                Nudge::Up => (up, 1.0),
                _ => (up, -1.0),
            };
            position = geometry::add(position, geometry::scale(axis, sign * options.nudge));
            let vertical = matches!(key, Nudge::Up | Nudge::Down);
            if options.gravity
                && !vertical
                && let Some(under) = drop_to_surface(world, position, DROP_LIFT + options.nudge)
            {
                let slope = under.normal[2].clamp(-1.0, 1.0).acos().to_degrees();
                if slope > options.max_slope {
                    return Err(format!(
                        "the surface there slopes {slope:.0} degrees, past the {:.0} the nudge allows",
                        options.max_slope
                    ));
                }
                position = under.point;
            }
        }
    }
    Ok((position, ypr))
}

/// The team and phase the next label of `kind` takes in the window: a
/// base or a siege line takes the team the placed ones leave short (red,
/// then blue, as the build wants one base for each team), and a siege line
/// the phase its pair of sides is in. The same rule Forge's marker
/// placing has.
pub fn next_team_phase(scenario: &Scenario, kind: LabelKind) -> (u8, u16) {
    let placed = scenario
        .flag_labels()
        .iter()
        .filter(|(_, l)| l.kind == kind)
        .count();
    let team = if kind.has_team() {
        (placed % 2) as u8
    } else {
        0
    };
    let phase = if kind.has_phase() {
        (placed / 2) as u16
    } else {
        0
    };
    (team, phase)
}

#[cfg(all(test, feature = "native"))]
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

    /// A ramp rising along +x at `degrees`, over x in 0..10.
    fn ramp(degrees: f32) -> Vec<Tri> {
        let (s, c) = degrees.to_radians().sin_cos();
        let (x, z) = (10.0 * c, 10.0 * s);
        let n = [-s, 0.0, c];
        vec![
            Tri { p: [[0.0, -5.0, 0.0], [x, -5.0, z], [x, 5.0, z]], n },
            Tri { p: [[0.0, -5.0, 0.0], [x, 5.0, z], [0.0, 5.0, 0.0]], n },
        ]
    }

    fn down(at: Vec3) -> Ray {
        Ray { origin: at, dir: [0.0, 0.0, -1.0] }
    }

    #[test]
    fn one_of_a_few_is_each_of_them_and_the_same_again_from_the_same_seed() {
        let mut options = ToolOptions::default();
        let mut again = options;
        let picked: Vec<usize> = (0..200).map(|_| options.one_of(3)).collect();
        assert!((0..3).all(|n| picked.contains(&n)) && picked.iter().all(|n| *n < 3));
        assert_eq!(picked, (0..200).map(|_| again.one_of(3)).collect::<Vec<_>>());
        assert_eq!((options.one_of(1), options.one_of(0)), (0, 0));
    }

    fn at(position: Vec3) -> Transform {
        Transform {
            position,
            rotation: Some(scenario_edit::RotationField::Ypr([0.0; 3])),
        }
    }

    #[test]
    fn the_hit_carries_the_surface_normal_facing_the_ray() {
        let hit = surface_hit(&flat(2.0), &down([3.0, 4.0, 9.0])).unwrap();
        assert_eq!(hit.point, [3.0, 4.0, 2.0]);
        assert_eq!(hit.normal, [0.0, 0.0, 1.0]);
        // A floor seen from below faces down, toward the ray.
        let under = surface_hit(&flat(2.0), &Ray { origin: [0.0, 0.0, -3.0], dir: [0.0, 0.0, 1.0] }).unwrap();
        assert_eq!(under.normal, [0.0, 0.0, -1.0]);
    }

    #[test]
    fn gravity_drops_a_point_to_the_surface_below_it() {
        let hit = drop_to_surface(&flat(1.0), [2.0, 2.0, 7.5], DROP_LIFT).unwrap();
        assert_eq!(hit.point, [2.0, 2.0, 1.0]);
        // A point already on the floor stays there.
        assert_eq!(drop_to_surface(&flat(1.0), [2.0, 2.0, 1.0], DROP_LIFT).unwrap().point[2], 1.0);
        // Nothing below: no drop.
        assert_eq!(drop_to_surface(&flat(5.0), [2.0, 2.0, 1.0], DROP_LIFT), None);
    }

    #[test]
    fn the_tilt_turns_the_entrys_up_to_the_normal() {
        for yaw in [0.0_f32, 1.0, -2.2, 3.0] {
            for n in [[0.2, -0.1, 1.0], [-0.3, 0.25, 1.0], [0.0, 0.0, 1.0]] {
                let n = geometry::normalize(n);
                let [pitch, roll] = tilt_to_normal(yaw, n).unwrap();
                let up = geometry::rotation([yaw, pitch, roll])[2];
                for i in 0..3 {
                    assert!((up[i] - n[i]).abs() < 1e-4, "yaw {yaw} normal {n:?}: up {up:?}");
                }
            }
        }
        // A wall is no floor.
        assert_eq!(tilt_to_normal(0.0, [1.0, 0.0, 0.0]), None);
    }

    #[test]
    fn a_marker_within_reach_takes_the_point() {
        let marker = |position| Marker {
            block: BlockKind::Weapons,
            index: 0,
            position,
            axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            scale: 1.0,
            object: None,
        };
        let markers = [marker([5.0, 5.0, 1.0]), marker([5.4, 5.0, 1.0])];
        let near = nearest_marker(&markers, [5.3, 5.0, 1.0]).unwrap();
        assert_eq!(near.position, [5.4, 5.0, 1.0]);
        assert!(nearest_marker(&markers, [9.0, 5.0, 1.0]).is_none());

        let options = ToolOptions { snap_markers: true, ..ToolOptions::default() };
        let hit = Hit { point: [5.3, 5.0, 1.0], normal: [0.0, 0.0, 1.0] };
        let placed = resolve(&options, &flat(1.0), &markers, hit, [0.5; 3]);
        assert_eq!(placed.at, [5.4, 5.0, 1.0]);
        // Off, the point stays where the cursor met the level.
        let placed = resolve(&ToolOptions::default(), &flat(1.0), &markers, hit, [0.5; 3]);
        assert_eq!(placed.at, hit.point);
    }

    #[test]
    fn the_default_options_place_with_no_turn() {
        let hit = Hit { point: [1.0, 2.0, 3.0], normal: [0.0, 0.6, 0.8] };
        let placed = resolve(&ToolOptions::default(), &flat(3.0), &[], hit, [0.5; 3]);
        assert_eq!(placed, Placed { at: hit.point, ypr: [0.0; 3], turned: false, scale: 1.0 });
        assert_eq!(place_actions(BlockKind::Weapons, None, placed).len(), 1);
    }

    #[test]
    fn piece_preview_keeps_the_same_size_tilt_and_depth_as_the_click() {
        let world = ramp(20.0);
        let hit = surface_hit(&world, &down([3.0, 0.0, 9.0])).unwrap();
        let mut options = ToolOptions {
            snap_normal: true, lean: 0.4, sink: 0.1, piece_size: [0.85, 1.2], ..ToolOptions::default()
        };
        let mut preview = options;
        let expected = preview.piece(&world, &[], hit, false);
        assert_eq!(options.piece(&world, &[], hit, false), expected);
        assert!((0.85..=1.2).contains(&expected.scale));
        assert!((expected.ypr[1].to_degrees().abs() - 8.0).abs() < 1e-4);
        assert_eq!(expected.at[2], hit.point[2] - 0.1);
        assert_eq!(options.piece(&world, &[], hit, true).at, hit.point);
        let mut turned = expected;
        turned.turn_by(90.0, true);
        let up = |placed: Placed| geometry::rotation(placed.ypr)[2];
        for (now, before) in up(turned).into_iter().zip(up(expected)) {
            assert!((now - before).abs() < 1e-5);
        }
        assert_eq!((turned.at, turned.scale), (expected.at, expected.scale));
    }

    #[test]
    fn snap_to_normal_tilts_a_new_entry_onto_a_slope() {
        let world = ramp(20.0);
        let ray = down([3.0, 0.0, 9.0]);
        let hit = surface_hit(&world, &ray).unwrap();
        let options = ToolOptions { snap_normal: true, ..ToolOptions::default() };
        let placed = resolve(&options, &world, &[], hit, [0.5; 3]);
        assert!(placed.turned);
        let up = geometry::rotation(placed.ypr)[2];
        for i in 0..3 {
            assert!((up[i] - hit.normal[i]).abs() < 1e-4, "{up:?} {:?}", hit.normal);
        }
        let actions = place_actions(BlockKind::Weapons, None, placed);
        assert!(matches!(actions.as_slice(), [StageAction::PlaceAt(..), StageAction::GestureSet { .. }, StageAction::EndGesture]));
    }

    #[test]
    fn random_turns_only_the_axes_switched_on_and_repeat_from_a_seed() {
        let mut options = ToolOptions { random: [true, false, true], ..ToolOptions::default() };
        options.set_seed(7);
        let a = options.jitter();
        assert_eq!(a[1], 0.5);
        assert!(a[0] != 0.5 && a[2] != 0.5 && a.iter().all(|u| (0.0..1.0).contains(u)));
        options.set_seed(7);
        assert_eq!(options.jitter(), a);

        let hit = Hit { point: [0.0; 3], normal: [0.0, 0.0, 1.0] };
        let placed = resolve(&options, &flat(0.0), &[], hit, [0.25, 0.9, 1.0]);
        assert!((placed.ypr[0] - 0.25 * std::f32::consts::TAU).abs() < 1e-5);
        assert_eq!(placed.ypr[1], 0.0, "pitch is off");
        assert!((placed.ypr[2] - RANDOM_TILT_DEGREES.to_radians()).abs() < 1e-5);
        assert!(placed.turned);
        // Nothing on: the generator does not move.
        let mut quiet = ToolOptions::default();
        let seed = quiet;
        assert_eq!(quiet.jitter(), [0.5; 3]);
        assert_eq!(quiet, seed);
    }

    #[test]
    fn a_translate_nudge_moves_a_step_along_the_headings_axis() {
        let options = ToolOptions { nudge: 0.5, ..ToolOptions::default() };
        let here = at([1.0, 1.0, 1.0]);
        // Looking along +x: forward is +x, left is +y.
        let (p, _) = nudge(&options, &[], &here, Nudge::Forward, 0.1, false).unwrap();
        assert_eq!(p, [1.5, 1.0, 1.0]);
        let (p, _) = nudge(&options, &[], &here, Nudge::Left, 0.1, false).unwrap();
        assert_eq!(p, [1.0, 1.5, 1.0]);
        // Looking along +y: forward is +y, left is -x.
        let (p, _) = nudge(&options, &[], &here, Nudge::Forward, 1.5, false).unwrap();
        assert_eq!(p, [1.0, 1.5, 1.0]);
        let (p, _) = nudge(&options, &[], &here, Nudge::Left, 1.5, false).unwrap();
        assert_eq!(p, [0.5, 1.0, 1.0]);
        let (p, _) = nudge(&options, &[], &here, Nudge::Down, 0.1, false).unwrap();
        assert_eq!(p, [1.0, 1.0, 0.5]);
    }

    #[test]
    fn local_axes_nudge_along_the_entrys_own_heading() {
        let options = ToolOptions { nudge: 1.0, ..ToolOptions::default() };
        let mut turned = at([0.0; 3]);
        turned.rotation = Some(scenario_edit::RotationField::Ypr([std::f32::consts::FRAC_PI_2, 0.0, 0.0]));
        let (p, _) = nudge(&options, &[], &turned, Nudge::Forward, 0.0, true).unwrap();
        assert!(p[0].abs() < 1e-5 && (p[1] - 1.0).abs() < 1e-5, "{p:?}");
        let (p, _) = nudge(&options, &[], &turned, Nudge::Forward, 0.0, false).unwrap();
        assert_eq!(p, [1.0, 0.0, 0.0]);
    }

    #[test]
    fn an_angular_nudge_turns_a_step() {
        let options = ToolOptions { angle_nudge: 10.0, ..ToolOptions::default() };
        let (p, ypr) = nudge(&options, &[], &at([1.0; 3]), Nudge::YawLeft, 0.0, false).unwrap();
        assert_eq!(p, [1.0; 3]);
        assert!((ypr[0] - 10.0_f32.to_radians()).abs() < 1e-6);
        let (_, ypr) = nudge(&options, &[], &at([1.0; 3]), Nudge::PitchDown, 0.0, false).unwrap();
        assert!((ypr[1] + 10.0_f32.to_radians()).abs() < 1e-6);
        let (_, ypr) = nudge(&options, &[], &at([1.0; 3]), Nudge::RollRight, 0.0, false).unwrap();
        assert!((ypr[2] - 10.0_f32.to_radians()).abs() < 1e-6);
    }

    #[test]
    fn gravity_rests_a_nudge_on_the_surface_and_the_slope_limit_refuses_a_steep_one() {
        let world = ramp(30.0);
        let on = |x: f32| at([x, 0.0, x * 30.0_f32.to_radians().tan()]);
        let gentle = ToolOptions { nudge: 1.0, gravity: true, max_slope: 45.0, ..ToolOptions::default() };
        let (p, _) = nudge(&gentle, &world, &on(2.0), Nudge::Forward, 0.0, false).unwrap();
        // One step along x lands on the ramp, not in the air at the old z.
        let want = 3.0 * 30.0_f32.to_radians().tan();
        assert!((p[2] - want).abs() < 1e-3, "{p:?} want z {want}");
        let strict = ToolOptions { max_slope: 20.0, ..gentle };
        let why = nudge(&strict, &world, &on(2.0), Nudge::Forward, 0.0, false).unwrap_err();
        assert!(why.contains("30") && why.contains("20"), "{why}");
        // Without gravity the slope does not matter and nothing drops.
        let free = ToolOptions { gravity: false, ..strict };
        let (p, _) = nudge(&free, &world, &on(2.0), Nudge::Forward, 0.0, false).unwrap();
        assert!((p[2] - 2.0 * 30.0_f32.to_radians().tan()).abs() < 1e-5);
    }
}
