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

/// The result of [`attach_point`]: the world point and the scalar
/// registers retail leaves behind (`xmm0` to `xmm4`, lane 0).
pub struct AttachPoint {
    pub point: Vec3,
    pub registers: [u32; 5],
}

/// An object's own point carried through the node matrix of the object it
/// is attached to (`0xb9dd0`). `matrix` holds the thirteen words at
/// offsets `0` to `0x30` of the node: scale at word 0, the rotation rows
/// at words 1 to 9 (`+4` to `+0x24`) and the translation at words 10 to
/// 12. The point is scaled first when the node's scale differs from
/// `unit` (an unordered compare counts as different).
pub fn attach_point(fp: &mut Fp, point: Vec3, matrix: &[u32; 13], unit: u32) -> AttachPoint {
    let [mut p0, mut p1, mut p2] = point.0;
    let scale = matrix[0];
    if fp.ucomiss(scale, unit) != Some(std::cmp::Ordering::Equal) {
        p0 = fp.mul(scale, p0);
        p1 = fp.mul(scale, p1);
        p2 = fp.mul(scale, p2);
    }
    let w = |offset: usize| matrix[offset / 4];
    let row = |fp: &mut Fp, a: usize, b: usize, c: usize, t: usize| {
        let l = fp.mul(w(a), p2);
        let m = fp.mul(w(b), p1);
        let lm = fp.add(l, m);
        let r = fp.mul(w(c), p0);
        let lmr = fp.add(lm, r);
        (fp.add(lmr, w(t)), r)
    };
    let (x, _) = row(fp, 0x1c, 0x10, 0x4, 0x28);
    let (y, y_term) = row(fp, 0x20, 0x14, 0x8, 0x2c);
    // The z row reuses xmm2 and xmm1 for its middle products.
    let z_l = fp.mul(w(0x24), p2);
    let z_m = fp.mul(w(0x18), p1);
    let z_r = fp.mul(w(0xc), p0);
    let z_lm = fp.add(z_l, z_m);
    let z_lmr = fp.add(z_lm, z_r);
    let z = fp.add(z_lmr, w(0x30));
    AttachPoint { point: Vec3([x, y, z]), registers: [p0, z_r, z_m, z, y_term] }
}

#[cfg(test)]
mod attach_tests {
    use super::*;

    fn f(x: f32) -> u32 {
        x.to_bits()
    }

    fn identity() -> [u32; 13] {
        let mut m = [0; 13];
        m[0] = f(1.0);
        // rows at +4.. : x row picks word 1 (x), y row word 5, z row word 9
        m[1] = f(1.0);
        m[5] = f(1.0);
        m[9] = f(1.0);
        m
    }

    #[test]
    fn identity_matrix_translates() {
        let mut m = identity();
        m[10] = f(10.0);
        m[11] = f(20.0);
        m[12] = f(30.0);
        let mut fp = Fp::new();
        let got = attach_point(&mut fp, Vec3([f(1.0), f(2.0), f(3.0)]), &m, f(1.0));
        assert_eq!(got.point.0, [f(11.0), f(22.0), f(33.0)]);
        assert!(fp.exact());
    }

    #[test]
    fn scale_applies_when_it_differs_from_unit() {
        let mut m = identity();
        m[0] = f(2.0);
        let mut fp = Fp::new();
        let got = attach_point(&mut fp, Vec3([f(1.0), f(2.0), f(3.0)]), &m, f(1.0));
        assert_eq!(got.point.0, [f(2.0), f(4.0), f(6.0)]);
        assert_eq!(got.registers[0], f(2.0));
    }

    #[test]
    fn rows_pick_their_own_words() {
        let mut m = identity();
        m[1] = 0;
        m[2] = f(1.0);
        let mut fp = Fp::new();
        let got = attach_point(&mut fp, Vec3([f(1.0), f(2.0), f(3.0)]), &m, f(1.0));
        // x row: words +4, +0x10 and +0x1c are all zero
        assert_eq!(got.point.0[0], 0);
        // y row: p0 * w(8) + p1 * w(0x14) = 1 + 2
        assert_eq!(got.point.0[1], f(3.0));
    }
}
