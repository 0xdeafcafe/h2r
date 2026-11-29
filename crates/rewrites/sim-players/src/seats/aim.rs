//! Aim calculations over typed vectors and candidate indices. The caller
//! supplies the float environment and scene queries.

use sim_core::{det::Fp, math::Vec3};

/// The shared planar denominator and the target's relative velocity.
pub struct TargetMotion {
    pub relative_velocity: Vec3,
    pub planar_length_squared: u32,
    pub planar_y_squared: u32,
}

/// Relative motion of the aim target and the controlled unit.
pub fn target_motion(fp: &mut Fp, from: Vec3, target: Vec3, direction: Vec3) -> TargetMotion {
    let [unit_x, unit_y, unit_z] = from.0;
    let [target_x, target_y, target_z] = target.0;
    let [x, y, _] = direction.0;
    let dz = fp.sub(target_z, unit_z);
    let dx = fp.sub(target_x, unit_x);
    let dy = fp.sub(target_y, unit_y);
    let xx = fp.mul(x, x);
    let yy = fp.mul(y, y);
    TargetMotion {
        relative_velocity: Vec3([dx, dy, dz]),
        planar_length_squared: fp.add(xx, yy),
        planar_y_squared: yy,
    }
}

/// The yaw rate and the transverse component used to compute it.
pub fn yaw_rate(fp: &mut Fp, motion: &TargetMotion, direction: Vec3) -> (u32, u32) {
    let [x, y, _] = direction.0;
    let [dx, dy, _] = motion.relative_velocity.0;
    let x_component = fp.mul(x, dy);
    let y_component = fp.mul(y, dx);
    let cross = fp.sub(x_component, y_component);
    (fp.div(cross, motion.planar_length_squared), y_component)
}

/// The blended shot vector before normalisation, its squared length and
/// the last component squares. The retail caller leaves the squares live
/// across the clamp call.
pub struct ShotBlend {
    pub direction: Vec3,
    pub length_squared: u32,
    pub x_squared: u32,
    pub y_squared: u32,
}

/// Mix the obstruction ray and target pull. Square and add in z, y, x order.
pub fn blend_shot(fp: &mut Fp, ray: Vec3, target: Vec3, weight: u32, one: u32) -> ShotBlend {
    let [rx, ry, rz] = ray.0;
    let [tx, ty, tz] = target.0;
    let ray_weight = fp.sub(one, weight);

    let ray_x = fp.mul(ray_weight, rx);
    let pull_x = fp.mul(tx, weight);
    let x = fp.add(ray_x, pull_x);

    let ray_y = fp.mul(ry, ray_weight);
    let pull_y = fp.mul(ty, weight);
    let y = fp.add(ray_y, pull_y);

    let ray_z = fp.mul(rz, ray_weight);
    let pull_z = fp.mul(tz, weight);
    let z = fp.add(ray_z, pull_z);

    let zz = fp.mul(z, z);
    let yy = fp.mul(y, y);
    let yz = fp.add(zz, yy);
    let xx = fp.mul(x, x);
    ShotBlend {
        direction: Vec3([x, y, z]),
        length_squared: fp.add(yz, xx),
        x_squared: xx,
        y_squared: yy,
    }
}

/// Mount state of the firing player's unit.
pub struct ShotMount {
    pub has_parent: bool,
    pub has_seat: bool,
}

/// The maximum bend cone applies to an unbound player or a unit seated
/// in a parent. A unit with a parent and no seat uses the full blend.
pub fn clamp_shot(mount: Option<ShotMount>) -> bool {
    mount.is_none_or(|unit| unit.has_parent && unit.has_seat)
}

/// Decision after the visibility test of one ranked candidate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CandidateStep {
    Select,
    Advance,
    Exhausted,
}

pub fn scan_candidate(index: i32, count: i32, visible: bool) -> CandidateStep {
    if visible {
        CandidateStep::Select
    } else if index.wrapping_add(1) < count {
        CandidateStep::Advance
    } else {
        CandidateStep::Exhausted
    }
}
