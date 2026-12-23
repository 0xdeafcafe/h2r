//! `euler_angles2d_from_vector3d` (`11df30 (eax out, ecx vector)`): a
//! vector's yaw and pitch. `112070`'s look track takes it of the look
//! direction's dots with the basis.
//!
//! Retail computes both on the x87 under the game's control word (53-bit
//! precision, round to nearest), each angle rounded to `f32` once, at its
//! store. The values here are [`sim_core::det::X87`]'s, which rounds as that
//! control word does, signed zeros and NaNs included.

use sim_core::det::X87;

use super::CONTROL_WORD;

/// `11df30`: the yaw `atan2(y, x)` and the pitch
/// `atan2(z, sqrt(y y + x x))`, the sum in that order.
pub fn euler_angles2d_from_vector3d(v: [f32; 3]) -> [f32; 2] {
    let f = X87::new(CONTROL_WORD);
    let [x, y, z] = v.map(|c| f.load32(c.to_bits()));
    let yaw = f.patan(y, x);
    let horizontal = f.sqrt(f.add(f.mul(y, y), f.mul(x, x)));
    let pitch = f.patan(z, horizontal);
    [f32::from_bits(f.store32(yaw)), f32::from_bits(f.store32(pitch))]
}

/// `112070`'s own inline yaw and pitch of the aim direction's dots with
/// the basis (`d = [forward, side, up]`): `atan2(side, forward)` and
/// `atan2(up, sqrt(forward forward + side side))`, the sum in that order.
pub fn aim_angles(d: [f32; 3]) -> [f32; 2] {
    let f = X87::new(CONTROL_WORD);
    let [forward, side, up] = d.map(|c| f.load32(c.to_bits()));
    let yaw = f.patan(side, forward);
    let horizontal = f.sqrt(f.add(f.mul(forward, forward), f.mul(side, side)));
    let pitch = f.patan(up, horizontal);
    [f32::from_bits(f.store32(yaw)), f32::from_bits(f.store32(pitch))]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_yaw_and_pitch_are_the_vectors_angles() {
        let [yaw, pitch] = euler_angles2d_from_vector3d([1.0, 0.0, 0.0]);
        assert_eq!((yaw, pitch), (0.0, 0.0));
        let [yaw, pitch] = euler_angles2d_from_vector3d([0.0, 2.0, 0.0]);
        assert_eq!(yaw, std::f32::consts::FRAC_PI_2);
        assert_eq!(pitch, 0.0);
        let [yaw, pitch] = euler_angles2d_from_vector3d([-1.0, 0.0, 0.0]);
        assert_eq!(yaw, std::f32::consts::PI);
        assert_eq!(pitch, 0.0);
        let [_, pitch] = euler_angles2d_from_vector3d([0.0, 0.0, -3.0]);
        assert_eq!(pitch, -std::f32::consts::FRAC_PI_2);
        let [yaw, pitch] = euler_angles2d_from_vector3d([1.0, 1.0, 2.0f32.sqrt()]);
        assert!((yaw - std::f32::consts::FRAC_PI_4).abs() < 1e-7);
        assert!((pitch - std::f32::consts::FRAC_PI_4).abs() < 1e-7);
    }

    #[test]
    fn the_pitch_is_over_the_horizontal_length() {
        // Within an `f32` step of the double-precision angles.
        let v = [0.3f32, -0.7, 0.2];
        let [x, y, z] = v.map(f64::from);
        let [yaw, pitch] = euler_angles2d_from_vector3d(v);
        let near = |got: f32, want: f64| (f64::from(got) - want).abs() <= want.abs() * f64::from(f32::EPSILON);
        assert!(near(yaw, y.atan2(x)), "{yaw}");
        assert!(near(pitch, z.atan2((y * y + x * x).sqrt())), "{pitch}");
    }

    #[test]
    fn signed_zeros_pick_the_angle_as_atan2_does() {
        // `atan2(-0, +0)` is `-0`, `atan2(+0, -0)` is pi, `atan2(-0, -0)`
        // is `-pi`; the horizontal length of zeros is `+0`.
        let [yaw, pitch] = euler_angles2d_from_vector3d([0.0, -0.0, -0.0]);
        assert_eq!(yaw.to_bits(), (-0.0f32).to_bits());
        assert_eq!(pitch.to_bits(), (-0.0f32).to_bits());
        let [yaw, pitch] = euler_angles2d_from_vector3d([-0.0, 0.0, 0.0]);
        assert_eq!(yaw, std::f32::consts::PI);
        assert_eq!(pitch.to_bits(), 0.0f32.to_bits());
        let [yaw, _] = euler_angles2d_from_vector3d([-0.0, -0.0, 0.0]);
        assert_eq!(yaw, -std::f32::consts::PI);
    }

    #[test]
    fn the_aim_angles_are_the_vectors_angles_of_the_dots() {
        // Only the sum's operand order differs, which no ordered value sees.
        for d in [[0.3f32, -0.7, 0.2], [1.0, 0.0, 0.0], [-0.0, 0.0, -0.0], [1e-30, 3e20, -2.5]] {
            let [a, b] = aim_angles(d);
            let [c, e] = euler_angles2d_from_vector3d(d);
            assert_eq!((a.to_bits(), b.to_bits()), (c.to_bits(), e.to_bits()), "{d:?}");
        }
    }

    #[test]
    fn a_nan_component_gives_nan_angles() {
        let [yaw, pitch] = euler_angles2d_from_vector3d([f32::NAN, 1.0, 1.0]);
        assert!(yaw.is_nan() && pitch.is_nan());
    }
}
