//! The world an object's position is sent in: the grid its three
//! coordinates are cut into and the collision BSP the encode uses to keep a
//! snapped position inside the map. Retail reaches them through two
//! globals (`[0x4e0348] + 0x34` for the bounds, `[0x4e033c]` for the tree);
//! here they are a value the caller builds from the loaded map.
//!
//! ```text
//!  0x11f4f0  quantize     per axis: clamp to [lo, hi], (v - lo) / ((hi - lo) / (2^bits - 1)), round to even
//!  0x11f580  dequantize   per axis: 0 -> lo, >= 2^bits - 1 -> hi, else ((L - q) * lo + q * hi) / L
//!  0x14a280  leaf         descends the BSP from node 0 to a leaf; -1 is outside the map
//!  0x86d20   write        quantize; if asked, and the dequantized point is outside the map while the
//!                         real one is inside, the first of 14 neighbouring cells that is inside
//!                         replaces it; then 3 x `bits` bits
//!  0x86e40   read         3 x `bits` bits, dequantized
//! ```

use crate::quantize::fistp;
use crate::stream::Stream;

/// `0x47fe88`: the 14 neighbouring cells the snap tries, in order.
pub const NEIGHBOURS: [[i32; 3]; 14] = [
    [0, 0, 1],
    [1, 1, 1],
    [-1, 1, 1],
    [1, -1, 1],
    [-1, -1, 1],
    [1, 1, -1],
    [-1, 1, -1],
    [1, -1, -1],
    [-1, -1, -1],
    [1, 0, 0],
    [0, 1, 0],
    [-1, 0, 0],
    [0, -1, 0],
    [0, 0, -1],
];

/// The collision BSP (`[0x4e033c]`): nodes of 8 bytes (a signed 16-bit plane
/// index, then the back child and the front child as 24 bits each) and
/// planes of four floats (normal, then the offset).
#[derive(Clone, Copy, Debug)]
pub struct Bsp<'a> {
    pub nodes: &'a [[u8; 8]],
    pub planes: &'a [[f32; 4]],
}

impl Bsp<'_> {
    /// `0x14a280` from node 0: the leaf holding `p`, or -1 outside the map.
    /// A child with bit 23 clear is a node, set a leaf (all ones is none).
    /// Retail reads wherever the indices point; here an index outside the
    /// arrays is a panic by name (the tree is the loader's to validate).
    pub fn leaf(&self, p: [f32; 3]) -> i32 {
        let mut node = 0usize;
        loop {
            let n = self.nodes.get(node).unwrap_or_else(|| panic!("sim-net: BSP node {node} is past the tree"));
            let plane = i16::from_le_bytes([n[0], n[1]]);
            let pl = self
                .planes
                .get(plane as usize)
                .unwrap_or_else(|| panic!("sim-net: BSP plane {plane} is past the planes"));
            let dist = pl[2] * p[2] + pl[1] * p[1] + p[0] * pl[0] - pl[3];
            // jb: below zero or unordered is the back side.
            let front = dist >= 0.0;
            let at = if front { 4 } else { 1 };
            let child = i32::from_le_bytes([n[at], n[at + 1], n[at + 2], n[at + 3]]) >> 8;
            if child & 0x80_0000 != 0 {
                return if child == -1 { -1 } else { child & 0x7f_ffff };
            }
            node = (child & 0x7f_ffff) as usize;
        }
    }
}

/// What the position codec needs of the world.
#[derive(Clone, Copy, Debug)]
pub struct Space<'a> {
    /// `[0x4e0348] + 0x34`: (lo, hi) for x, y, z.
    pub bounds: [[f32; 2]; 3],
    pub bsp: Bsp<'a>,
}

impl Space<'_> {
    /// `0x11f4f0`.
    pub fn quantize(&self, p: [f32; 3], bits: u32) -> [i32; 3] {
        let levels = ((1u32 << bits) - 1) as i32 as f32;
        std::array::from_fn(|i| {
            let [lo, hi] = self.bounds[i];
            let v = p[i];
            let c = if lo > v {
                lo
            } else if v > hi {
                hi
            } else {
                v
            };
            let step = (hi - lo) / levels;
            fistp((c - lo) / step)
        })
    }

    /// `0x11f580`.
    pub fn dequantize(&self, q: [i32; 3], bits: u32) -> [f32; 3] {
        let levels = ((1u32 << bits) - 1) as i32;
        std::array::from_fn(|i| {
            let [lo, hi] = self.bounds[i];
            let q = q[i];
            if q == 0 {
                lo
            } else if q >= levels {
                hi
            } else {
                ((levels - q) as f32 * lo + q as f32 * hi) / levels as f32
            }
        })
    }

    /// `0x86d20`: writes `p` in `bits` bits an axis. `snap` is the caller's
    /// flag: when set and the cell `p` falls in dequantizes to a point
    /// outside the map while `p` itself is inside, the first of
    /// [`NEIGHBOURS`] whose cell is in range and inside the map is sent
    /// instead.
    pub fn write_position(&self, w: &mut Stream, p: [f32; 3], bits: u32, snap: bool) {
        let mut q = self.quantize(p, bits);
        if snap && self.bsp.leaf(self.dequantize(q, bits)) == -1 && self.bsp.leaf(p) != -1 {
            let limit = 1i32 << bits;
            for n in &NEIGHBOURS {
                let cand: [i32; 3] = std::array::from_fn(|i| q[i].wrapping_add(n[i]));
                if cand.iter().any(|c| *c < 0 || *c >= limit) {
                    continue;
                }
                if self.bsp.leaf(self.dequantize(cand, bits)) != -1 {
                    q = cand;
                    break;
                }
            }
        }
        for c in q {
            w.write_bits(c as u32, bits);
        }
    }

    /// `0x86e40`.
    pub fn read_position(&self, r: &mut Stream, bits: u32) -> [f32; 3] {
        let q: [i32; 3] = std::array::from_fn(|_| r.read_bits(bits) as i32);
        self.dequantize(q, bits)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One plane x = -0.001: front is the map (leaf 5), back is outside. The
    /// 16-bit cells of x are 0.003 wide with a boundary at 0, so the cell
    /// below it has its centre (-0.0015) outside while points up to -0.001 are in.
    fn half_space() -> (Vec<[u8; 8]>, Vec<[f32; 4]>) {
        let planes = vec![[1.0, 0.0, 0.0, -0.001]];
        let back = 0x00ff_ffffu32.to_le_bytes(); // all ones: outside
        let front = (0x80_0005u32).to_le_bytes();
        let node = [0, 0, back[0], back[1], back[2], front[0], front[1], front[2]];
        (vec![node], planes)
    }

    fn space<'a>(nodes: &'a [[u8; 8]], planes: &'a [[f32; 4]]) -> Space<'a> {
        Space { bounds: [[-100.0, 100.0], [-50.0, 50.0], [0.0, 20.0]], bsp: Bsp { nodes, planes } }
    }

    #[test]
    fn the_bsp_returns_the_leaf_or_minus_one() {
        let (n, p) = half_space();
        let s = space(&n, &p);
        assert_eq!(s.bsp.leaf([3.0, 0.0, 0.0]), 5);
        assert_eq!(s.bsp.leaf([-3.0, 0.0, 0.0]), -1);
        // On the plane is the front: the distance is not below zero.
        assert_eq!(s.bsp.leaf([-0.001, 0.0, 0.0]), 5);
    }

    #[test]
    fn a_position_goes_to_its_cell_and_back() {
        let (n, p) = half_space();
        let s = space(&n, &p);
        let q = s.quantize([0.0, 0.0, 10.0], 16);
        // The middle of the range is half a cell from two cells.
        assert!(q.iter().all(|c| (32767..=32768).contains(c)), "{q:?}");
        let back = s.dequantize(q, 16);
        assert!((back[2] - 10.0).abs() < 1e-3);
        assert_eq!(s.dequantize([0, 65535, 70000], 16), [-100.0, 50.0, 20.0]);
        // Clamped to the bounds.
        assert_eq!(s.quantize([-500.0, 500.0, 5.0], 16)[..2], [0, 65535]);
    }

    #[test]
    fn a_cell_outside_the_map_is_nudged_in_when_asked() {
        let (n, p) = half_space();
        let s = space(&n, &p);
        // x = -0.0005 is inside; its cell (centre -0.0015) is not.
        let pos = [-0.0005, 0.0, 10.0];
        let q = s.quantize(pos, 16);
        assert_eq!(s.bsp.leaf(s.dequantize(q, 16)), -1);
        let mut plain = Stream::writer(16);
        s.write_position(&mut plain, pos, 16, false);
        let mut snapped = Stream::writer(16);
        s.write_position(&mut snapped, pos, 16, true);
        assert_eq!(plain.pos, 48);
        assert_ne!(plain.bytes(), snapped.bytes());
        let got = s.read_position(&mut Stream::reader(snapped.bytes()), 16);
        assert_ne!(s.bsp.leaf(got), -1);
        // (0, 0, 1) stays below x = -0.001; (1, 1, 1) is the first neighbour that leaves it.
        assert_eq!(s.quantize(got, 16), [q[0] + 1, q[1] + 1, q[2] + 1]);
    }

    #[test]
    fn a_point_outside_the_map_is_sent_as_it_is() {
        let (n, p) = half_space();
        let s = space(&n, &p);
        let mut a = Stream::writer(16);
        let mut b = Stream::writer(16);
        s.write_position(&mut a, [-5.0, 0.0, 10.0], 16, false);
        s.write_position(&mut b, [-5.0, 0.0, 10.0], 16, true);
        assert_eq!(a.bytes(), b.bytes());
    }
}
