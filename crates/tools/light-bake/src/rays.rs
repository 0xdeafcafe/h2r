//! Rays for the tracer's proof and its bench: incoherent, as a bake's
//! are. Each leaves a point on the level's surfaces (picked by area) from
//! its front face (counter-clockwise; a level's render triangles face the
//! space it is played in) in a cosine-weighted direction about the
//! normal. Nothing is random: ray `i` of seed `s` is a hash of the two.
use crate::flat::{FAR, Ray};
use crate::{Tri, V3, add, cross, scale, unit};

/// How far off its surface a ray starts (`transport`'s lift).
pub const LIFT: f32 = 1e-3;

/// A hash of `(seed, i, k)` in `[0, 1)`.
pub fn hash01(seed: u32, i: u32, k: u32) -> f32 {
    let mix = |mut x: u32| {
        x ^= x >> 16;
        x = x.wrapping_mul(0x7feb_352d);
        x ^= x >> 15;
        x = x.wrapping_mul(0x846c_a68b);
        x ^ (x >> 16)
    };
    let x = mix(mix(mix(seed ^ 0x9e37_79b9) ^ i) ^ k);
    (x >> 8) as f32 / (1u32 << 24) as f32
}

/// `count` surface rays over `tris`; none when the level has no area.
pub fn surface(tris: &[Tri], count: usize, seed: u32) -> Vec<Ray> {
    let mut total = 0.0f64;
    let cdf: Vec<f64> = tris
        .iter()
        .map(|t| {
            total += f64::from(t.area());
            total
        })
        .collect();
    if !(total > 0.0) {
        return Vec::new();
    }
    (0..count as u32)
        .map(|i| {
            let r = |k| hash01(seed, i, k);
            let pick = f64::from(r(0)) * total;
            let t = &tris[cdf.partition_point(|&c| c <= pick).min(tris.len() - 1)];
            let n = t.normal().unwrap_or([0.0, 0.0, 1.0]);
            let (s, w) = (r(1).sqrt(), r(2));
            let [a, b, c] = t.p;
            let p = add(
                add(scale(a, 1.0 - s), scale(b, s * (1.0 - w))),
                scale(c, s * w),
            );
            Ray::new(add(p, scale(n, LIFT)), cosine(n, r(4), r(5)), FAR)
        })
        .collect()
}

/// [`surface`] rays with the cases a level's rays rarely make mixed in:
/// of each 16, one runs along an axis (two direction components zero),
/// one has one component zero, and one is short (a limit of 0.5).
pub fn proof(tris: &[Tri], count: usize, seed: u32) -> Vec<Ray> {
    let mut rays = surface(tris, count, seed);
    for (i, ray) in rays.iter_mut().enumerate() {
        let d = ray.dir;
        match i % 16 {
            0 => {
                let k = (i / 16) % 3;
                let sign = if (i / 48) % 2 == 0 { 1.0 } else { -1.0 };
                let mut axis = [0.0; 3];
                axis[k] = sign;
                *ray = Ray::new(ray.origin, axis, ray.limit);
            }
            1 => {
                let mut flat = d;
                flat[(i / 16) % 3] = 0.0;
                if let Some(u) = unit(flat) {
                    *ray = Ray::new(ray.origin, u, ray.limit);
                }
            }
            2 => *ray = Ray::new(ray.origin, d, 0.5),
            _ => {}
        }
    }
    rays
}

/// A cosine-weighted direction about the unit `n` from two numbers in
/// `[0, 1)`.
pub fn cosine(n: V3, u1: f32, u2: f32) -> V3 {
    let helper = if n[0].abs() < 0.9 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let t = unit(cross(n, helper)).unwrap_or([0.0, 1.0, 0.0]);
    let b = cross(n, t);
    let (r, phi) = (u1.sqrt(), std::f32::consts::TAU * u2);
    let d = add(
        add(scale(t, r * phi.cos()), scale(b, r * phi.sin())),
        scale(n, (1.0 - u1).max(0.0).sqrt()),
    );
    unit(d).unwrap_or(n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dot;

    #[test]
    fn rays_leave_the_front_and_repeat_for_a_seed() {
        let level = crate::rooms::level([2, 2], 2, 1);
        let a = surface(&level.tris, 2000, 9);
        assert_eq!(a, surface(&level.tris, 2000, 9));
        assert_ne!(a, surface(&level.tris, 2000, 10));
        for r in &a {
            assert!((dot(r.dir, r.dir) - 1.0).abs() < 1e-5);
        }
        let n = [0.0, 0.0, 1.0];
        for i in 0..1000 {
            let d = cosine(n, hash01(1, i, 0), hash01(1, i, 1));
            assert!(dot(d, n) >= 0.0, "{d:?}");
        }
    }
}
