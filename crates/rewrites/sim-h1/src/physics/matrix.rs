//! Halo 1's real matrix (`0x34` bytes: scale, forward, left, up, position)
//! and the three routines of it the staged path calls.

use super::{ld, st};

/// A scaled rigid transform as the executable lays it out: `+0x00` scale,
/// `+0x04` forward, `+0x10` left, `+0x1c` up (the rotation's columns, in
/// [`Matrix::rotation`] as nine words), `+0x28` position.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Matrix {
    pub scale: f32,
    /// Forward x, y, z, left x, y, z, up x, y, z.
    pub rotation: [f32; 9],
    pub position: [f32; 3],
}

/// The scale word `0xb5ea0` compares to skip its scaling: `1.0`.
const ONE: u32 = 0x3f80_0000;

impl Matrix {
    pub const ZERO: Matrix = Matrix { scale: 0.0, rotation: [0.0; 9], position: [0.0; 3] };

    pub fn forward(&self) -> [f32; 3] {
        [self.rotation[0], self.rotation[1], self.rotation[2]]
    }
    pub fn left(&self) -> [f32; 3] {
        [self.rotation[3], self.rotation[4], self.rotation[5]]
    }
    pub fn up(&self) -> [f32; 3] {
        [self.rotation[6], self.rotation[7], self.rotation[8]]
    }

    /// The thirteen words in memory order.
    pub fn words(&self) -> [u32; 13] {
        let mut w = [0u32; 13];
        w[0] = self.scale.to_bits();
        for (i, v) in self.rotation.iter().chain(&self.position).enumerate() {
            w[1 + i] = v.to_bits();
        }
        w
    }

    /// `0xb5ea0` (**E**): `p` scaled (unless the scale word is exactly
    /// `1.0`), rotated and moved, each component one chain
    /// `((z * up + y * left) + x * forward) + position`.
    pub fn transform(&self, p: [f32; 3]) -> [f32; 3] {
        let (mut x, mut y, mut z) = (ld(p[0]), ld(p[1]), ld(p[2]));
        if self.scale.to_bits() != ONE {
            let s = ld(self.scale);
            x *= s;
            y *= s;
            z *= s;
        }
        let r = self.rotation.map(ld);
        std::array::from_fn(|i| st(((z * r[6 + i] + y * r[3 + i]) + x * r[i]) + ld(self.position[i])))
    }

    /// The rotation alone, unscaled, in `0xb5ea0`'s order: how `0x83970`
    /// turns a mass point's forward and up into the world (`0x83a9b` to
    /// `0x83b4c` and `0x83b57` to `0x83be9`, **E**).
    pub fn rotate(&self, v: [f32; 3]) -> [f32; 3] {
        let (x, y, z) = (ld(v[0]), ld(v[1]), ld(v[2]));
        let r = self.rotation.map(ld);
        std::array::from_fn(|i| st((z * r[6 + i] + y * r[3 + i]) + x * r[i]))
    }

    /// `0xb5b40` (**E**, packed SSE: one `f32` rounding per operation):
    /// `inner` placed in this matrix's frame. Each column of the result is
    /// `(a * forward + b * left) + c * up` for the column `(a, b, c)` of
    /// `inner`; the position is that of `inner`'s position, times this
    /// scale, plus this position; the scales multiply (x87).
    pub fn compose(&self, inner: &Matrix) -> Matrix {
        let a = &self.rotation;
        let b = &inner.rotation;
        let column = |c: [f32; 3]| -> [f32; 3] {
            std::array::from_fn(|i| (c[0] * a[i] + c[1] * a[3 + i]) + c[2] * a[6 + i])
        };
        let f = column([b[0], b[1], b[2]]);
        let l = column([b[3], b[4], b[5]]);
        let u = column([b[6], b[7], b[8]]);
        let p = column(inner.position);
        Matrix {
            scale: st(ld(self.scale) * ld(inner.scale)),
            rotation: [f[0], f[1], f[2], l[0], l[1], l[2], u[0], u[1], u[2]],
            position: std::array::from_fn(|i| p[i] * self.scale + self.position[i]),
        }
    }

    /// `0xb5f60` (**E**): the matrix of the quaternion `(x, y, z, w)`,
    /// scaled by `2 / |q|^2` (zero for a zero quaternion), scale 1 and no
    /// position. Which products the routine stores to a dword and which it
    /// keeps on the stack is kept term by term.
    pub fn from_quaternion(q: [f32; 4]) -> Matrix {
        let [x, y, z, w] = q.map(ld);
        let n = ((x * x + y * y) + z * z) + w * w;
        let s = if n == 0.0 { 0.0 } else { 2.0 / n };
        let sx = s * x;
        let sy = st(s * y);
        let sz = st(s * z);
        let wx = st(sx * w);
        let wy = st(ld(sy) * w);
        let wz = st(ld(sz) * w);
        let xx = sx * x;
        let xy = ld(sy) * x;
        let xz = ld(sz) * x;
        let yy = st(ld(sy) * y);
        let yz = st(ld(sz) * y);
        let zz = ld(sz) * z;
        Matrix {
            scale: 1.0,
            rotation: [
                st(1.0 - (ld(yy) + zz)),
                st(xy - ld(wz)),
                st(xz + ld(wy)),
                st(xy + ld(wz)),
                st(1.0 - (zz + xx)),
                st(ld(yz) - ld(wx)),
                st(xz - ld(wy)),
                st(ld(yz) + ld(wx)),
                st(1.0 - (ld(yy) + xx)),
            ],
            position: [0.0; 3],
        }
    }
}
