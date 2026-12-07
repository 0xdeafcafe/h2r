//! Rays grouped for the walk (gpu-lightmaps.md, "The tracer"): a batch is
//! traced in the order of the octant of each ray's direction, then the
//! Morton code of its origin, so the 32 rays of a wave start in one corner
//! of the scene and go the same way, and share the nodes they visit. The
//! hits are put back in the order the rays came in.
use crate::V3;
use crate::flat::Ray;

/// The fewest rays worth grouping: under it the sort costs more than it
/// saves.
pub const MIN: usize = 4096;
/// Bits an axis of the origin's Morton code.
const BITS: u32 = 9;
/// Bits a key holds: three of octant, three axes of [`BITS`].
const KEY_BITS: u32 = 3 + 3 * BITS;

/// Every third bit of the low [`BITS`] of `x`.
fn spread(x: u32) -> u32 {
    let mut x = x & 0x3ff;
    x = (x | x << 16) & 0x0300_00ff;
    x = (x | x << 8) & 0x0300_f00f;
    x = (x | x << 4) & 0x030c_30c3;
    x = (x | x << 2) & 0x0924_9249;
    x
}

/// The ray's key under the scene box `lo..hi`: its direction's octant above
/// the Morton code of its origin.
pub fn key(ray: &Ray, lo: V3, hi: V3) -> u32 {
    let cells = (1u32 << BITS) as f32;
    let cell = |a: usize| {
        let extent = hi[a] - lo[a];
        let at = if extent > 0.0 {
            (ray.origin[a] - lo[a]) / extent * cells
        } else {
            0.0
        };
        // A float to an integer saturates, and a NaN is 0.
        (at as u32).min((1 << BITS) - 1)
    };
    let octant = (0..3).fold(0u32, |o, a| o | u32::from(ray.dir[a] < 0.0) << a);
    let morton = spread(cell(0)) | spread(cell(1)) << 1 | spread(cell(2)) << 2;
    octant << (3 * BITS) | morton
}

/// The order to trace `rays` in: entry `j` is the index of the `j`th ray.
/// The sort is stable, so the same rays give the same order.
pub fn order(rays: &[Ray], lo: V3, hi: V3) -> Vec<u32> {
    let mut a: Vec<(u32, u32)> = rays
        .iter()
        .enumerate()
        .map(|(i, r)| (key(r, lo, hi), i as u32))
        .collect();
    let mut b = vec![(0u32, 0u32); a.len()];
    // A least-significant-digit radix sort, a byte a pass.
    for shift in (0..KEY_BITS).step_by(8) {
        let mut at = [0usize; 257];
        for &(k, _) in &a {
            at[((k >> shift) & 0xff) as usize + 1] += 1;
        }
        for d in 0..256 {
            at[d + 1] += at[d];
        }
        for &e in &a {
            let d = ((e.0 >> shift) & 0xff) as usize;
            b[at[d]] = e;
            at[d] += 1;
        }
        std::mem::swap(&mut a, &mut b);
    }
    a.into_iter().map(|(_, i)| i).collect()
}

/// `rays` in `order`.
pub fn gather(rays: &[Ray], order: &[u32]) -> Vec<Ray> {
    order.iter().map(|&i| rays[i as usize]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rays;
    use crate::rooms;

    #[test]
    fn the_morton_code_interleaves() {
        assert_eq!(spread(0b1), 0b1);
        assert_eq!(spread(0b11), 0b1001);
        assert_eq!(spread(0b111), 0b1001001);
        assert_eq!(spread(0x1ff) & !0x0924_9249, 0);
    }

    /// The order is a permutation, sorted by key, and the same for the
    /// same rays; rays of one octant and one corner come together.
    #[test]
    fn the_order_is_a_stable_sort_by_key() {
        let level = rooms::level([4, 3], 3, 11);
        let (mut lo, mut hi) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
        for t in &level.tris {
            for p in t.p {
                for a in 0..3 {
                    lo[a] = lo[a].min(p[a]);
                    hi[a] = hi[a].max(p[a]);
                }
            }
        }
        let rays = rays::proof(&level.tris, 20_000, 9);
        let order = order(&rays, lo, hi);
        assert_eq!(order.len(), rays.len());
        let mut seen = order.clone();
        seen.sort_unstable();
        assert!(seen.iter().copied().eq(0..rays.len() as u32));
        for w in order.windows(2) {
            let (a, b) = (key(&rays[w[0] as usize], lo, hi), key(&rays[w[1] as usize], lo, hi));
            assert!(a < b || (a == b && w[0] < w[1]), "{a} {b}");
        }
        assert_eq!(gather(&rays, &order).len(), rays.len());
    }
}
