//! Rays grouped for the walk (gpu-lightmaps.md, "The tracer"): a batch is
//! traced in the order of the octant of each ray's direction, then the
//! Morton code of its origin, so the 32 rays of a wave start in one corner
//! of the scene and go the same way, and share the nodes they visit. The
//! hits are put back in the order the rays came in.
use crate::V3;
use crate::flat::Ray;
use crate::transport::{par_each, threads};

/// The fewest rays worth grouping: under it the sort costs more than it
/// saves.
pub const MIN: usize = 4096;
/// Bits an axis of the origin's Morton code.
const BITS: u32 = 9;
/// Bits a key holds: three of octant, three axes of [`BITS`].
#[cfg(test)]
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

/// Rays a worker keys and sorts at once.
const CHUNK: usize = 1 << 15;
/// Sorted chunks' samples taken for the bucket bounds, each.
const SAMPLES: usize = 8;

/// The order to trace `rays` in: entry `j` is the index of the `j`th ray.
/// The order is by key, ties by index (what a stable sort gives, so the
/// same rays give the same order), made on every core: each chunk's
/// `(key, index)` pairs are sorted in a worker, then the key range is cut
/// into buckets, and a worker takes its bucket's span of every chunk and
/// sorts it. The pairs are distinct, so the order is the same whatever the
/// cuts; the buckets are laid end to end.
pub fn order(rays: &[Ray], lo: V3, hi: V3) -> Vec<u32> {
    let chunks = rays.len().div_ceil(CHUNK);
    let sorted: Vec<Vec<u64>> = par_each(chunks, |c| {
        let from = c * CHUNK;
        let mut a: Vec<u64> = rays[from..(from + CHUNK).min(rays.len())]
            .iter()
            .enumerate()
            .map(|(i, r)| u64::from(key(r, lo, hi)) << 32 | (from + i) as u64)
            .collect();
        a.sort_unstable();
        a
    });
    let buckets = (threads() * 4).min(chunks * 4).max(1);
    let mut sample: Vec<u64> = sorted
        .iter()
        .flat_map(|a| (1..SAMPLES).filter_map(|k| a.get(a.len() * k / SAMPLES).copied()))
        .collect();
    sample.sort_unstable();
    // Bucket `b` holds the pairs from `cuts[b - 1]` (or the first) up to `cuts[b]`.
    let cuts: Vec<u64> = (1..buckets)
        .filter_map(|k| sample.get(sample.len() * k / buckets).copied())
        .collect();
    par_each(cuts.len() + 1, |b| {
        let span = |a: &Vec<u64>| {
            let start = if b == 0 { 0 } else { a.partition_point(|&x| x < cuts[b - 1]) };
            let end = cuts.get(b).map_or(a.len(), |&c| a.partition_point(|&x| x < c));
            start..end.max(start)
        };
        let mut mine: Vec<u64> = Vec::with_capacity(sorted.iter().map(|a| span(a).len()).sum());
        for a in &sorted {
            mine.extend_from_slice(&a[span(a)]);
        }
        mine.sort_unstable();
        mine.into_iter().map(|x| x as u32).collect::<Vec<u32>>()
    })
    .into_iter()
    .flatten()
    .collect()
}

/// [`order`] on one thread: a radix sort, a byte a pass, stable.
#[cfg(test)]
fn order_serial(rays: &[Ray], lo: V3, hi: V3) -> Vec<u32> {
    let mut a: Vec<(u32, u32)> = rays
        .iter()
        .enumerate()
        .map(|(i, r)| (key(r, lo, hi), i as u32))
        .collect();
    let mut b = vec![(0u32, 0u32); a.len()];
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

/// `rays` in `order`, copied on every core.
pub fn gather(rays: &[Ray], order: &[u32]) -> Vec<Ray> {
    par_each(order.len().div_ceil(CHUNK), |c| {
        order[c * CHUNK..((c + 1) * CHUNK).min(order.len())]
            .iter()
            .map(|&i| rays[i as usize])
            .collect::<Vec<Ray>>()
    })
    .into_iter()
    .flatten()
    .collect()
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

    /// The order made on every core is the serial radix sort's, at sizes
    /// from none to many chunks, and the gather puts each ray in its place.
    #[test]
    fn the_order_on_every_core_is_the_serial_order() {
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
        for n in [0, 1, 100, CHUNK - 1, CHUNK, CHUNK + 1, 300_000] {
            let rays = rays::proof(&level.tris, n, 5);
            let got = order(&rays, lo, hi);
            assert_eq!(got, order_serial(&rays, lo, hi), "{n}");
            let moved = gather(&rays, &got);
            assert_eq!(moved.len(), n);
            assert!(moved.iter().zip(&got).all(|(m, &i)| *m == rays[i as usize]), "{n}");
        }
    }
}
