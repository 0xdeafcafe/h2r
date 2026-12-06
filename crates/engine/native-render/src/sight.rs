//! A gun's scope as a sight (docs/extensions/game/vr-head-look.md, "The
//! scope as a sight"): raise the gun so its eyepiece is close to an eye and
//! lined up with it, and that eye sees the zoomed view down the barrel
//! through a lens at the eyepiece. The other eye and the rest of the view
//! stay as they are.
//!
//! - **Data.** Where a weapon's eyepiece stands, which way it looks, how
//!   wide it is, its zoom and the distances it engages and releases at are
//!   one item per weapon, `content/vr/sights/*.sight.yaml`, next to the
//!   grips ([`SightSpec`], [`spec_for`]). What every weapon shares is
//!   `sight` of `frame_types::vr_tuning`.
//! - **Engagement.** [`engagement`] is 0 to 1 for one eye: 1 within the
//!   engage distance and the full-alignment angle, 0 past the release
//!   distance or the shut angle or with the eye in front of the eyepiece,
//!   eased between. It is a function of the pose alone, so the lens fades in
//!   and out with the hand and the head, one eye at a time.
//! - **The lens.** [`sight_scope`] is the eye's [`Scope`] for that
//!   engagement: a ring at the eyepiece's place in the eye, the eyepiece's
//!   size at its distance, opened from `min_iris` of it to all of it, showing
//!   the barrel's direction at its centre at the spec's zoom. The frame graph
//!   draws it like a zoom ring (a second walk of the eye, blitted inside the
//!   ring) at `lens_scale` of the eye's size and without the dimming a zoom
//!   ring puts around itself ([`Scope::dims`]).
//! - **The weapon.** [`over`] reads the weapon in the right hand
//!   (`hand_pose::grip_status`) and the root frame it was drawn at
//!   (`hand_pose::placed_root`), and replaces each eye's scope with the
//!   sight's while it engages. Presentation only: nothing here is read by the
//!   simulation.
use std::sync::OnceLock;

use frame_scene::{NodeMatrix, RenderCamera};
use frame_types::vr_tuning::Sight as Tuning;
use serde::{Deserialize, Serialize};

use crate::immersive::Scope;

/// The first and only `vr-sight` format.
pub const FORMAT: u32 = 1;

/// The frame an item's points are in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Frame {
    /// The weapon's root node, as the grips' points are.
    Root,
}

/// The eyepiece: the lens's rear end, where an eye looks in.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Eyepiece {
    pub from: Frame,
    /// Its centre, world units at scale 1 in the root's frame (the grips'
    /// units: centimetres divided by 304.8).
    pub p: [f32; 3],
    /// The way it looks, from the eye through it to the target, in the same
    /// frame; the barrel's direction on a gun that shoots where it sights.
    pub axis: [f32; 3],
    /// The lens's radius, metres.
    pub radius_m: f32,
}

/// One weapon's sight: `content/vr/sights/<weapon>.sight.yaml`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SightSpec {
    /// [`FORMAT`].
    pub format: u32,
    /// The weapon's tag path, as its grip's.
    pub weapon: String,
    pub eyepiece: Eyepiece,
    /// The magnification at the lens's centre (retail's zoom level for the
    /// weapon).
    pub zoom: f32,
    /// The eye-to-eyepiece distance within which the lens is fully open,
    /// metres.
    pub engage_m: f32,
    /// The distance at and past which it is shut, metres.
    pub release_m: f32,
}

impl SightSpec {
    /// An item's text, or why it is not a sight.
    pub fn parse(text: &str) -> Result<Self, String> {
        let spec: Self = serde_yaml_ng::from_str(text).map_err(|e| e.to_string())?;
        spec.check()?;
        Ok(spec)
    }

    /// Whether the numbers are ones the lens can be placed with.
    pub fn check(&self) -> Result<(), String> {
        if self.format != FORMAT {
            return Err(format!("format {} is not {FORMAT}", self.format));
        }
        let e = &self.eyepiece;
        if !e.p.iter().chain(&e.axis).all(|v| v.is_finite()) || e.axis.iter().all(|v| v.abs() < 1e-6) {
            return Err("eyepiece.p and eyepiece.axis must be finite, the axis not zero".into());
        }
        let positive = [
            ("eyepiece.radius_m", e.radius_m),
            ("engage_m", self.engage_m),
            ("release_m", self.release_m),
        ];
        for (name, v) in positive {
            if !(v.is_finite() && v > 0.0) {
                return Err(format!("{name} must be a number above 0, not {v}"));
            }
        }
        if self.engage_m >= self.release_m {
            return Err("engage_m is not below release_m".into());
        }
        if !(self.zoom.is_finite() && self.zoom > 1.0) {
            return Err(format!("zoom must be above 1, not {}", self.zoom));
        }
        Ok(())
    }
}

/// The shipped items, one per weapon with a scope.
const ITEMS: [&str; 4] = [
    include_str!("../../../../content/vr/sights/battle_rifle.sight.yaml"),
    include_str!("../../../../content/vr/sights/sniper_rifle.sight.yaml"),
    include_str!("../../../../content/vr/sights/covenant_carbine.sight.yaml"),
    include_str!("../../../../content/vr/sights/beam_rifle.sight.yaml"),
];

fn table() -> &'static [SightSpec] {
    static TABLE: OnceLock<Vec<SightSpec>> = OnceLock::new();
    TABLE.get_or_init(|| {
        ITEMS
            .iter()
            .filter_map(|text| match SightSpec::parse(text) {
                Ok(spec) => Some(spec),
                Err(why) => {
                    logging::error_once!(target: "native_render", "sight item refused: {why}");
                    None
                }
            })
            .collect()
    })
}

/// The sight of the weapon at tag path `weapon`, if it has one.
pub fn spec_for(weapon: &str) -> Option<&'static SightSpec> {
    table().iter().find(|s| s.weapon.eq_ignore_ascii_case(weapon))
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn unit(v: [f32; 3]) -> Option<[f32; 3]> {
    let l = dot(v, v).sqrt();
    (l.is_finite() && l > 1e-9).then(|| v.map(|c| c / l))
}

/// 0 at `a` and below, 1 at `b` and above, eased between.
fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// How far the sight is engaged for an eye at `eye`: the eyepiece at
/// `eyepiece` looking along the unit `axis` (world), with `unit_m` metres to
/// a world unit. The distance term is 1 within `engage_m` and 0 at
/// `release_m`; the alignment term is 1 within `align_full_deg` of the
/// axis (the angle between the axis and the line from the eye through the
/// eyepiece) and 0 at `align_zero_deg`; an eye in front of the eyepiece, or
/// on it, is 0. Their product.
pub fn engagement(eye: [f32; 3], eyepiece: [f32; 3], axis: [f32; 3], spec: &SightSpec, t: &Tuning, unit_m: f32) -> f32 {
    let to = sub(eyepiece, eye);
    let (Some(line), Some(axis)) = (unit(to), unit(axis)) else { return 0.0 };
    let metres = dot(to, to).sqrt() * unit_m;
    let along = dot(line, axis);
    if !t.enabled || !metres.is_finite() || along <= 0.0 {
        return 0.0;
    }
    let angle = along.clamp(-1.0, 1.0).acos().to_degrees();
    let near = 1.0 - smoothstep(spec.engage_m, spec.release_m, metres);
    let aligned = 1.0 - smoothstep(t.align_full_deg, t.align_zero_deg, angle);
    near * aligned
}

/// Where the world point `p` (a direction when `w` is 0) lands in `eye`'s clip
/// space, and how deep it is along the eye's forward; `None` behind the eye.
fn project(eye: &RenderCamera, p: [f32; 3], w: f32) -> Option<([f32; 2], f32)> {
    let clip = frame_scene::transform(&eye.view_projection(), [p[0], p[1], p[2], w]);
    (clip[3] > 1e-6 && clip[0].is_finite() && clip[1].is_finite()).then(|| ([clip[0] / clip[3], clip[1] / clip[3]], clip[3]))
}

/// The lens `eye` sees for an `amount` of engagement ([`engagement`]): the
/// ring at the eyepiece `eyepiece` (world), the eyepiece's radius at its
/// depth, opened from `min_iris` to 1 of it with the amount, showing the
/// direction `axis` at its centre magnified by the spec's zoom. `None` below
/// `floor`, or with the eyepiece not in front of the eye.
pub fn sight_scope(eye: &RenderCamera, eyepiece: [f32; 3], axis: [f32; 3], spec: &SightSpec, amount: f32, t: &Tuning, unit_m: f32) -> Option<Scope> {
    if !t.enabled || !(amount.is_finite() && amount > t.floor) {
        return None;
    }
    let (centre, depth) = project(eye, eyepiece, 1.0)?;
    let (look, _) = project(eye, axis, 0.0)?;
    let [xs, ys, ..] = eye.projection_xy?;
    let iris = t.min_iris + (1.0 - t.min_iris) * smoothstep(0.0, 1.0, amount.min(1.0));
    // The clip `w` is the view depth in world units.
    let r = spec.eyepiece.radius_m / unit_m * iris / depth;
    let radius = [xs * r, ys * r];
    (radius.iter().all(|v| v.is_finite() && *v > 0.0)).then_some(Scope { centre, radius, zoom: spec.zoom, look, lens_scale: t.lens_scale, dims: false })
}

/// Both eyes' lenses for the weapon whose root stands at `root` (world, as
/// drawn at the hand): an eye the sight does not engage has none.
pub fn sights(eyes: &[RenderCamera; 2], root: &NodeMatrix, spec: &SightSpec, t: &Tuning, unit_m: f32) -> [Option<Scope>; 2] {
    let e = &spec.eyepiece;
    let eyepiece = root.point(e.p);
    let Some(axis) = unit(root.vector(e.axis)) else { return [None; 2] };
    eyes.map(|eye| {
        let amount = engagement(eye.position, eyepiece, axis, spec, t, unit_m);
        sight_scope(&eye, eyepiece, axis, spec, amount, t, unit_m)
    })
}

/// `scopes` with each eye's sight lens in place of its scope while the weapon
/// in the right hand has a sight that engages that eye. Nothing changes with
/// no hand, no sight item for the weapon, a cinematic, or the sight off.
pub fn over(mut scopes: [Option<Scope>; 2], eyes: &[RenderCamera; 2]) -> [Option<Scope>; 2] {
    let t = frame_types::vr_tuning::get().sight;
    if !t.enabled || crate::immersive::drawn_cinematic() {
        return scopes;
    }
    let Some(root) = crate::hand_pose::placed_root() else { return scopes };
    let Some(weapon) = crate::hand_pose::grip_status().equipped_weapon else { return scopes };
    let Some(spec) = spec_for(&weapon) else { return scopes };
    let lenses = sights(eyes, &root, spec, &t, frame_types::world_scale::unit_m());
    for (scope, lens) in scopes.iter_mut().zip(lenses) {
        if lens.is_some() {
            *scope = lens;
        }
    }
    scopes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hand_pose::MEASURED_WEAPONS;

    const BR: &str = r"objects\weapons\rifle\battle_rifle\battle_rifle";

    /// One world unit is one metre here, so distances read directly.
    const M: f32 = 1.0;

    fn spec() -> SightSpec {
        SightSpec {
            format: FORMAT,
            weapon: BR.into(),
            eyepiece: Eyepiece { from: Frame::Root, p: [0.1, 0.0, 0.0], axis: [1.0, 0.0, 0.0], radius_m: 0.01 },
            zoom: 2.0,
            engage_m: 0.07,
            release_m: 0.30,
        }
    }

    /// An eye at `position` looking along +x with a square 90 degree lens.
    fn eye(position: [f32; 3]) -> RenderCamera {
        RenderCamera {
            position,
            forward: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            fov: std::f32::consts::FRAC_PI_2,
            projection_xy: Some([1.0, 1.0, 0.0, 0.0]),
            viewport: [0, 0, 640, 640],
            near: 0.01,
            far: 100.0,
        }
    }

    fn at(x: f32, y: f32, z: f32) -> f32 {
        engagement([x, y, z], [0.1, 0.0, 0.0], [1.0, 0.0, 0.0], &spec(), &Tuning::default(), M)
    }

    #[test]
    fn the_shipped_items_parse_and_name_measured_weapons() {
        assert_eq!(table().len(), ITEMS.len(), "every item parses");
        for s in table() {
            assert!(MEASURED_WEAPONS.contains(&s.weapon.as_str()), "{} has a grip item", s.weapon);
        }
        let br = spec_for(&BR.to_uppercase()).unwrap();
        assert_eq!(br.weapon, BR);
        assert!(br.zoom > 1.0 && br.engage_m < br.release_m);
        assert!(spec_for(r"objects\weapons\rifle\smg\smg").is_none());
    }

    #[test]
    fn an_item_with_unusable_numbers_is_refused() {
        let mut s = spec();
        s.engage_m = s.release_m;
        assert!(s.check().unwrap_err().contains("engage_m"));
        let mut s = spec();
        s.zoom = 1.0;
        assert!(s.check().is_err());
        let mut s = spec();
        s.eyepiece.axis = [0.0; 3];
        assert!(s.check().is_err());
        let text = serde_yaml_ng::to_string(&spec()).unwrap();
        assert_eq!(SightSpec::parse(&text).unwrap(), spec());
        assert!(SightSpec::parse(&text.replace("zoom", "zoomm")).is_err());
    }

    #[test]
    fn the_sight_engages_close_and_aligned_and_fades_with_distance() {
        // At the engage distance, on the axis: fully open.
        assert!((at(0.03, 0.0, 0.0) - 1.0).abs() < 1e-6);
        // Past the release distance: shut.
        assert_eq!(at(-0.3, 0.0, 0.0), 0.0);
        assert_eq!(at(-1.0, 0.0, 0.0), 0.0);
        // Between: eased, never rising as the eye backs away.
        let mut last = 1.0;
        for back in 0..=24 {
            let a = at(0.03 - back as f32 * 0.01, 0.0, 0.0);
            assert!(a <= last + 1e-6 && (0.0..=1.0).contains(&a), "{back}: {a}");
            assert!(last - a < 0.2, "a step of the fade is {}", last - a);
            last = a;
        }
    }

    #[test]
    fn the_sight_fades_with_misalignment_and_shuts_off_the_axis() {
        // 10 cm from the eyepiece, the eye `off` metres to the side: the line
        // to the eyepiece is tilted by atan(off / 0.1).
        let d = |off: f32| at(0.0, off, 0.0);
        let near = d(0.0);
        assert!(near > 0.9);
        // 3 degrees is inside the full angle.
        assert!((d(0.1 * 3f32.to_radians().tan()) - near).abs() < 2e-3);
        // 13 degrees, between 6 and 20: partly open.
        let mid = d(0.1 * 13f32.to_radians().tan());
        assert!(mid > 0.0 && mid < near, "{mid}");
        // 25 degrees: shut.
        assert_eq!(d(0.1 * 25f32.to_radians().tan()), 0.0);
        // Symmetric either side and above or below.
        assert!((d(0.02) - d(-0.02)).abs() < 1e-6 && (d(0.02) - at(0.0, 0.0, 0.02)).abs() < 1e-6);
    }

    #[test]
    fn an_eye_in_front_of_the_eyepiece_or_with_the_sight_off_sees_no_lens() {
        assert_eq!(at(0.2, 0.0, 0.0), 0.0, "ahead of the eyepiece");
        assert_eq!(at(0.1, 0.0, 0.0), 0.0, "on it");
        let off = Tuning { enabled: false, ..Tuning::default() };
        assert_eq!(engagement([0.03, 0.0, 0.0], [0.1, 0.0, 0.0], [1.0, 0.0, 0.0], &spec(), &off, M), 0.0);
        assert_eq!(engagement([f32::NAN, 0.0, 0.0], [0.1, 0.0, 0.0], [1.0, 0.0, 0.0], &spec(), &Tuning::default(), M), 0.0);
    }

    #[test]
    fn the_lens_stands_at_the_eyepiece_and_is_its_size_at_its_distance() {
        let t = Tuning::default();
        // The eye 5 cm behind the eyepiece on its axis: dead centre, and the
        // 1 cm lens at 5 cm is 0.2 of the half view across, opened fully.
        let e = eye([0.05, 0.0, 0.0]);
        let s = sight_scope(&e, [0.1, 0.0, 0.0], [1.0, 0.0, 0.0], &spec(), 1.0, &t, M).unwrap();
        assert!(s.centre[0].abs() < 1e-6 && s.centre[1].abs() < 1e-6, "{:?}", s.centre);
        assert!((s.radius[0] - 0.2).abs() < 1e-5 && (s.radius[1] - 0.2).abs() < 1e-5, "{:?}", s.radius);
        assert_eq!((s.zoom, s.lens_scale, s.dims), (2.0, t.lens_scale, false));
        assert!((s.look[0] - s.centre[0]).abs() < 1e-6 && (s.look[1] - s.centre[1]).abs() < 1e-6, "looking down the axis, the lens shows the middle");
        // The eyepiece 1 cm to the eye's right (-y here) stands right of centre.
        let right = sight_scope(&e, [0.1, -0.01, 0.0], [1.0, 0.0, 0.0], &spec(), 1.0, &t, M).unwrap();
        assert!((right.centre[0] - 0.2).abs() < 1e-5 && right.centre[1].abs() < 1e-6, "{:?}", right.centre);
        // Twice as far, half the size.
        let far = sight_scope(&eye([0.0, 0.0, 0.0]), [0.1, 0.0, 0.0], [1.0, 0.0, 0.0], &spec(), 1.0, &t, M).unwrap();
        assert!((far.radius[0] - 0.1).abs() < 1e-5, "{:?}", far.radius);
        // The world's scale is metres a unit: 0.5 m a unit makes the lens twice the units.
        let scaled = sight_scope(&eye([0.05, 0.0, 0.0]), [0.1, 0.0, 0.0], [1.0, 0.0, 0.0], &spec(), 1.0, &t, 0.5).unwrap();
        assert!((scaled.radius[0] - 0.4).abs() < 1e-5, "{:?}", scaled.radius);
    }

    #[test]
    fn the_lens_opens_with_the_engagement_and_is_none_below_the_floor() {
        let t = Tuning::default();
        let e = eye([0.05, 0.0, 0.0]);
        let r = |a: f32| sight_scope(&e, [0.1, 0.0, 0.0], [1.0, 0.0, 0.0], &spec(), a, &t, M).map(|s| s.radius[0]);
        assert_eq!(r(0.0), None);
        assert_eq!(r(t.floor), None);
        assert_eq!(r(f32::NAN), None);
        let (faint, half, full) = (r(t.floor + 1e-3).unwrap(), r(0.5).unwrap(), r(1.0).unwrap());
        assert!(faint < half && half < full, "{faint} {half} {full}");
        assert!((faint - t.min_iris * full).abs() < 0.02 * full, "{faint} against {}", t.min_iris * full);
        assert_eq!(r(7.0), r(1.0), "no more than open");
    }

    #[test]
    fn the_lens_shows_the_barrels_direction_at_its_centre_from_off_axis() {
        let t = Tuning::default();
        let axis = [1.0, 0.0, 0.0];
        // The eye 5 mm to the side of the axis, looking straight ahead: the
        // eyepiece is a little off its centre and the barrel's direction is
        // the middle of the view.
        let e = eye([0.05, 0.005, 0.0]);
        let s = sight_scope(&e, [0.1, 0.0, 0.0], axis, &spec(), 1.0, &t, M).unwrap();
        assert!(s.centre[0] > 0.05, "the ring is off the middle: {:?}", s.centre);
        assert!(s.look[0].abs() < 1e-6 && s.look[1].abs() < 1e-6, "the axis is the middle of the view: {:?}", s.look);
        assert!(s.contains(s.centre));
        // Through the lens the axis direction is drawn at the ring's centre.
        let seen = crate::immersive::seen(&e, Some(&s), axis).unwrap();
        assert!(s.contains(seen), "{seen:?}");
        assert!((seen[0] - s.centre[0]).abs() < 1e-5 && (seen[1] - s.centre[1]).abs() < 1e-5, "{seen:?} {:?}", s.centre);
        // A direction 0.01 rad off the axis, seen at twice the offset from it.
        let off = unit([1.0, 0.01, 0.0]).unwrap();
        let plain = crate::immersive::seen(&e, None, off).unwrap();
        let zoomed = crate::immersive::seen(&e, Some(&s), off).unwrap();
        let from_centre = |p: [f32; 2]| p[0] - s.centre[0];
        let from_look = |p: [f32; 2]| p[0] - s.look[0];
        assert!((from_centre(zoomed) - 2.0 * from_look(plain)).abs() < 1e-4, "{plain:?} {zoomed:?}");
    }

    #[test]
    fn a_sight_with_the_gun_raised_engages_one_eye_and_not_the_other() {
        let t = Tuning::default();
        // The weapon root at the origin looking along +x; the eyepiece 0.1 ahead.
        let root = NodeMatrix::IDENTITY;
        // The left eye 4 cm behind the eyepiece on the axis, the right eye 3 cm to its side.
        let eyes = [eye([0.06, 0.0, 0.0]), eye([0.06, -0.064, 0.0])];
        let [left, right] = sights(&eyes, &root, &spec(), &t, M);
        let left = left.expect("the eye at the eyepiece");
        assert!(right.is_none(), "{right:?}: the other eye is 64 mm off the axis");
        assert!(left.radius[0] > 0.0 && left.zoom == 2.0);
        // Lowered: the eyepiece 50 cm from both eyes, no lens.
        let lowered = NodeMatrix { position: [0.5, 0.0, -0.3], ..NodeMatrix::IDENTITY };
        assert_eq!(sights(&eyes, &lowered, &spec(), &t, M), [None, None]);
        // The gun turned to point back at the head: the eyes are ahead of the eyepiece.
        let turned = NodeMatrix { forward: [-1.0, 0.0, 0.0], left: [0.0, -1.0, 0.0], position: [0.2, 0.0, 0.0], ..NodeMatrix::IDENTITY };
        assert_eq!(sights(&eyes, &turned, &spec(), &t, M), [None, None]);
    }

    #[test]
    fn the_eyepiece_is_placed_by_the_root_it_is_drawn_at() {
        let t = Tuning::default();
        // The root turned a quarter about up (forward is +y) and moved: the
        // eyepiece's root-local x 0.1 is world y 0.1 from the root.
        let root = NodeMatrix { scale: 1.0, forward: [0.0, 1.0, 0.0], left: [-1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0], position: [1.0, 2.0, 3.0] };
        let behind = [1.0, 2.06, 3.0];
        let looking = RenderCamera { forward: [0.0, 1.0, 0.0], ..eye(behind) };
        let [lens, _] = sights(&[looking, looking], &root, &spec(), &t, M);
        let lens = lens.expect("an eye 4 cm behind the eyepiece on the turned root's axis");
        assert!(lens.centre[0].abs() < 1e-5 && lens.centre[1].abs() < 1e-5, "{:?}", lens.centre);
        // The same eye on the other side of the root sees nothing.
        let across = RenderCamera { position: [1.0, 2.3, 3.0], ..looking };
        assert_eq!(sights(&[across, across], &root, &spec(), &t, M), [None, None]);
    }
}
