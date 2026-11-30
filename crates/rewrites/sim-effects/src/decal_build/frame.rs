//! The decal's frame and its kernels: `frame_build` `0x17d9a0`, `basis_from_plane` `0x142390`,
//! `plane_point` `0x120790`, and the leaves the island absorbs (docs/rewrites/sim-effects/decal-builder-port.md,
//! "Interfaces"): the dominant axis `0x120850`, the angle between unit vectors `0x11cf50`, the
//! in-place normalise `0x30bf0` and the perpendicular `0x11d000`.
//!
//! Every function takes its operands as `f32` bits and runs them on [`Fpu`] in retail's
//! instruction order, SSE sequences on `fpu.fp` and x87 ones on `fpu.x87`.

use super::{Fpu, Tuning};

/// The axis table `0x440b94`: entry `sign + axis * 2` holds three `s16`s. The first two are
/// the in-plane coordinates a point of the frame keeps when its dominant axis is dropped, and
/// the third is the axis itself.
pub const AXES: [[u16; 3]; 6] = [
    [2, 1, 0],
    [1, 2, 0],
    [0, 2, 1],
    [2, 0, 1],
    [1, 0, 2],
    [0, 1, 2],
];

/// The table's entry for a dominant `axis` (0 to 2) and its `sign` (1 when the plane's component
/// along it is positive).
pub fn axes(axis: u16, sign: u8) -> [u16; 3] {
    AXES[sign as usize + axis as usize * 2]
}

/// The 13 words `basis_from_plane` writes and `frame_build` copies: a scale, then four vec3s.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Basis {
    /// `+0`: the scale, 1.0.
    pub scale: u32,
    /// `+4`: a normalised vector perpendicular to the normal.
    pub perp: [u32; 3],
    /// `+0x10`: the normal crossed with `perp`.
    pub cross: [u32; 3],
    /// `+0x1c`: the plane's normal.
    pub normal: [u32; 3],
    /// `+0x28`: the normal times the plane's distance.
    pub origin: [u32; 3],
}

impl Basis {
    pub fn to_words(&self) -> [u32; 13] {
        let [p0, p1, p2] = self.perp;
        let [c0, c1, c2] = self.cross;
        let [n0, n1, n2] = self.normal;
        let [o0, o1, o2] = self.origin;
        [self.scale, p0, p1, p2, c0, c1, c2, n0, n1, n2, o0, o1, o2]
    }

    pub fn from_words(w: &[u32; 13]) -> Self {
        Self {
            scale: w[0],
            perp: [w[1], w[2], w[3]],
            cross: [w[4], w[5], w[6]],
            normal: [w[7], w[8], w[9]],
            origin: [w[10], w[11], w[12]],
        }
    }
}

/// The `0x110` bytes `add_chain` zeroes for each link and `setup`, `frame_build`, `gather`
/// and `emit` share, as named fields. Floats are `f32` bits, kept exactly. The fields from
/// `setup` down (offset `0x8c` on) are what `setup` stages before it calls `frame_build`;
/// lanes B to D name `setup_words` and `tail` as they read them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Frame {
    /// `+0x00`: a copy of the basis.
    pub basis: Basis,
    /// `+0x34`: the sprite's four extents.
    pub extents: [u32; 4],
    /// `+0x44`: the projection plane, `(a, b, c, d)`.
    pub plane: [u32; 4],
    /// `+0x54`: the plane normal's dominant axis, 0 to 2.
    pub axis: u16,
    /// `+0x56`: 1 when the normal's component along it is positive.
    pub sign: u8,
    /// `+0x57`: padding, kept so the frame round-trips.
    pub pad: u8,
    /// `+0x58`: the four sprite corners in the plane's two kept coordinates.
    pub corners: [[u32; 2]; 4],
    /// `+0x78`: the first edge, corner 1 minus corner 0.
    pub edge_a: [u32; 2],
    /// `+0x80`: the second edge, corner 3 minus corner 0.
    pub edge_b: [u32; 2],
    /// `+0x88`: one over the edges' determinant, or 0 when either edge is degenerate.
    pub inv_det: u32,
    /// `+0x8c..+0xa8`: seven words `setup` writes (`0x17fcbe..0x17fcff`).
    pub setup_words: [u32; 7],
    /// `+0xa8`: the basis `setup` builds, which `frame_build` is called with.
    pub basis_in: Basis,
    /// `+0xdc`: the extents `setup` builds, likewise.
    pub extents_in: [u32; 4],
    /// `+0xec`: the sprite's texture rectangle (`sprite_rect`'s first output).
    pub rect: [u32; 4],
    /// `+0xfc..+0x110`: the sequence and sprite word, the bitmap pointer and what follows.
    pub tail: [u32; 5],
}

impl Frame {
    /// The frame's size in the guest.
    pub const BYTES: u32 = 0x110;

    /// The 68 dwords as the guest holds them.
    pub fn to_words(&self) -> [u32; 0x44] {
        let mut w = [0u32; 0x44];
        w[0..13].copy_from_slice(&self.basis.to_words());
        w[13..17].copy_from_slice(&self.extents);
        w[17..21].copy_from_slice(&self.plane);
        w[21] = self.axis as u32 | (self.sign as u32) << 16 | (self.pad as u32) << 24;
        for (i, c) in self.corners.iter().enumerate() {
            w[22 + 2 * i] = c[0];
            w[23 + 2 * i] = c[1];
        }
        w[30..32].copy_from_slice(&self.edge_a);
        w[32..34].copy_from_slice(&self.edge_b);
        w[34] = self.inv_det;
        w[35..42].copy_from_slice(&self.setup_words);
        w[42..55].copy_from_slice(&self.basis_in.to_words());
        w[55..59].copy_from_slice(&self.extents_in);
        w[59..63].copy_from_slice(&self.rect);
        w[63..68].copy_from_slice(&self.tail);
        w
    }

    pub fn from_words(w: &[u32; 0x44]) -> Self {
        let basis: [u32; 13] = w[0..13].try_into().unwrap();
        let basis_in: [u32; 13] = w[42..55].try_into().unwrap();
        Self {
            basis: Basis::from_words(&basis),
            extents: w[13..17].try_into().unwrap(),
            plane: w[17..21].try_into().unwrap(),
            axis: w[21] as u16,
            sign: (w[21] >> 16) as u8,
            pad: (w[21] >> 24) as u8,
            corners: std::array::from_fn(|i| [w[22 + 2 * i], w[23 + 2 * i]]),
            edge_a: w[30..32].try_into().unwrap(),
            edge_b: w[32..34].try_into().unwrap(),
            inv_det: w[34],
            setup_words: w[35..42].try_into().unwrap(),
            basis_in: Basis::from_words(&basis_in),
            extents_in: w[55..59].try_into().unwrap(),
            rect: w[59..63].try_into().unwrap(),
            tail: w[63..68].try_into().unwrap(),
        }
    }
}

/// `0x120850`: the dominant axis of a vec3, `ax` out: 2 when `|z|` is not below `|y|` and not
/// below `|x|`, else 1 when `|y|` is not below `|x|`, else 0. A NaN compares as below, as
/// `fcomip` and `comiss` leave CF.
pub fn dominant_axis(fpu: &mut Fpu, v: &[u32; 3]) -> u16 {
    let x = |fpu: &Fpu, b: u32| fpu.x87.store32(fpu.x87.abs(fpu.x87.load32(b)));
    let ax = x(&*fpu, v[0]);
    let ay = x(&*fpu, v[1]);
    let az = x(&*fpu, v[2]);
    // `fld ay; fld az; fcomip st, st(1)`: az against ay.
    let (sz, sy) = (fpu.x87.load32(az), fpu.x87.load32(ay));
    if !fpu.fcomip(sz, sy).jb() && !fpu.comiss(az, ax).jb() {
        return 2;
    }
    if !fpu.comiss(ay, ax).jb() {
        return 1;
    }
    0
}

/// `0x11d000`, `VECTOR_PERPENDICULAR`: a vector perpendicular to `v`, from its smallest
/// component's axis (`(0, z, -y)` when `x` is smallest, `(-z, 0, x)` when `y` is, else
/// `(y, -x, 0)`). Not normalised.
pub fn vector_perpendicular(fpu: &mut Fpu, v: &[u32; 3]) -> [u32; 3] {
    let abs = |fpu: &Fpu, b: u32| fpu.x87.store32(fpu.x87.abs(fpu.x87.load32(b)));
    let (ax, ay, az) = (abs(&*fpu, v[0]), abs(&*fpu, v[1]), abs(&*fpu, v[2]));
    // `fld ax; fld ay; fcomip`: ay against ax; then `comiss az, ax`.
    let (sy, sx) = (fpu.x87.load32(ay), fpu.x87.load32(ax));
    if !fpu.fcomip(sy, sx).jb() && !fpu.comiss(az, ax).jb() {
        let neg_y = fpu.sub(0, v[1]);
        return [0, v[2], neg_y];
    }
    if !fpu.comiss(az, ay).jb() {
        let neg_z = fpu.sub(0, v[2]);
        return [neg_z, 0, v[0]];
    }
    let neg_x = fpu.sub(0, v[0]);
    [v[1], neg_x, 0]
}

/// `0x11cf50`: the angle between two unit vectors, `xmm0` out. 0 when the three words are
/// bit-equal, else `acos` of their dot product clamped to `[-1, 1]` (a NaN dot passes the
/// clamp), the dot summed `z`, then `y`, then `x`, the `acos` the CRT's under the x87 word.
pub fn angle_between(fpu: &mut Fpu, t: &Tuning, a: &[u32; 3], b: &[u32; 3]) -> u32 {
    if a == b {
        return 0;
    }
    let zz = fpu.mul(a[2], b[2]);
    let yy = fpu.mul(a[1], b[1]);
    let sum = fpu.add(zz, yy);
    let xx = fpu.mul(a[0], b[0]);
    let dot = fpu.add(sum, xx);
    let clamped = if fpu.comiss(t.neg_unit, dot).ja() {
        t.neg_unit
    } else if fpu.comiss(dot, t.unit).ja() {
        t.unit
    } else {
        dot
    };
    let x = &fpu.x87;
    x.store32(x.acos(x.load32(clamped)))
}

/// `0x30bf0`: `v` normalised in place, its length returned. The length is the x87
/// `sqrt(x*x + y*y + z*z)` at 53 bits, stored as an `f32`; below [`Tuning::close`] (compared
/// unrounded) the vector is left alone and the answer is 0. Else each component is multiplied
/// by `1 / length` (SSE, the stored length).
pub fn normalise(fpu: &mut Fpu, t: &Tuning, v: &mut [u32; 3]) -> u32 {
    let (len, root) = {
        let x = &fpu.x87;
        let ld = |b: u32| x.load32(b);
        let x2 = x.mul(ld(v[0]), ld(v[0]));
        let y2 = x.mul(ld(v[1]), ld(v[1]));
        let sum = x.add(x2, y2);
        let z2 = x.mul(ld(v[2]), ld(v[2]));
        let sum = x.add(sum, z2);
        let root = x.sqrt(sum);
        (x.store32(root), root)
    };
    let close = fpu.x87.load32(t.close);
    let abs = fpu.x87.abs(root);
    if fpu.fcomip(close, abs).ja() {
        return 0;
    }
    let inv = fpu.div(t.unit, len);
    v[0] = fpu.mul(v[0], inv);
    v[1] = fpu.mul(inv, v[1]);
    v[2] = fpu.mul(inv, v[2]);
    len
}

/// `0x142390`: the basis of a plane `(a, b, c, d)`: a scale of 1.0, a normalised perpendicular
/// to the normal, the normal crossed with it, the normal, and the normal times `d`. The length
/// is the x87 one of [`normalise`] (and leaves `perp` unscaled when it is below
/// [`Tuning::close`]).
pub fn basis_from_plane(fpu: &mut Fpu, t: &Tuning, plane: &[u32; 4]) -> Basis {
    let n = [plane[0], plane[1], plane[2]];
    let d = plane[3];
    let mut p = vector_perpendicular(fpu, &n);
    // `fld y; fmul y; fld x; fmul x; faddp; fld z; fmul z; faddp; fsqrt; fst m32`.
    let (len, root) = {
        let x = &fpu.x87;
        let ld = |b: u32| x.load32(b);
        let y2 = x.mul(ld(p[1]), ld(p[1]));
        let x2 = x.mul(ld(p[0]), ld(p[0]));
        let sum = x.add(y2, x2);
        let z2 = x.mul(ld(p[2]), ld(p[2]));
        let sum = x.add(sum, z2);
        let root = x.sqrt(sum);
        (x.store32(root), root)
    };
    let close = fpu.x87.load32(t.close);
    let abs = fpu.x87.abs(root);
    if !fpu.fcomip(close, abs).ja() {
        let inv = fpu.div(t.unit, len);
        p = [fpu.mul(inv, p[0]), fpu.mul(p[1], inv), fpu.mul(inv, p[2])];
    }
    let (dx, dy, dz) = (fpu.mul(d, n[0]), fpu.mul(n[1], d), fpu.mul(n[2], d));
    // c = n x p: each component a product, a product and a subtraction.
    let cz = {
        let a = fpu.mul(n[1], p[0]);
        let b = fpu.mul(n[0], p[1]);
        fpu.sub(b, a)
    };
    let cy = {
        let a = fpu.mul(n[2], p[0]);
        let b = fpu.mul(n[0], p[2]);
        fpu.sub(a, b)
    };
    let cx = {
        let a = fpu.mul(n[1], p[2]);
        let b = fpu.mul(n[2], p[1]);
        fpu.sub(a, b)
    };
    Basis {
        scale: t.unit,
        perp: p,
        cross: [cx, cy, cz],
        normal: n,
        origin: [dx, dy, dz],
    }
}

/// `0x120790`: the 3D point of a plane over two in-plane coordinates `uv`, the third solved
/// from the plane's equation along its dominant `axis`. With the plane's component along the
/// axis below [`Tuning::close`] in magnitude the solved coordinate is 0.
pub fn plane_point(
    fpu: &mut Fpu,
    t: &Tuning,
    plane: &[u32; 4],
    axis: u16,
    sign: u8,
    uv: &[u32; 2],
) -> [u32; 3] {
    let [a, b, _] = axes(axis, sign);
    let (a, b, axis) = (a as usize, b as usize, axis as usize);
    let mut out = [0u32; 3];
    out[a] = uv[0];
    out[b] = uv[1];
    let mag = fpu.x87.abs(fpu.x87.load32(plane[axis]));
    let close = fpu.x87.load32(t.close);
    if fpu.fcomip(close, mag).ja() {
        out[axis] = 0;
        return out;
    }
    let p0 = fpu.mul(plane[a], uv[0]);
    let q = fpu.sub(plane[3], p0);
    let p1 = fpu.mul(plane[b], uv[1]);
    let q = fpu.sub(q, p1);
    out[axis] = fpu.div(q, plane[axis]);
    out
}

/// `0x17d9a0`: builds the frame from the basis `setup` made and the sprite's four extents.
/// Copies the basis and the extents in, takes the basis's normal as the plane (its `d` the
/// normal dotted with the basis's origin), picks the dominant axis and sign, projects the four
/// sprite corners `(e0, e2)`, `(e1, e2)`, `(e1, e3)`, `(e0, e3)` onto the basis and keeps two of
/// their three coordinates by the axis table, then takes the two edge vectors from corner 0 and
/// the inverse determinant (0 when either edge's length squared is not above
/// [`Tuning::close`]). The fields from [`Frame::setup_words`] on are left as they are.
pub fn frame_build(
    fpu: &mut Fpu,
    t: &Tuning,
    basis: &Basis,
    extents: &[u32; 4],
    frame: &mut Frame,
) {
    frame.basis = *basis;
    frame.extents = *extents;
    let n = basis.normal;
    frame.plane = [n[0], n[1], n[2], 0];
    // d = n . origin, summed z, y, x.
    let zz = fpu.mul(n[2], basis.origin[2]);
    let yy = fpu.mul(n[1], basis.origin[1]);
    let sum = fpu.add(zz, yy);
    let xx = fpu.mul(n[0], basis.origin[0]);
    frame.plane[3] = fpu.add(sum, xx);

    let axis = dominant_axis(fpu, &[n[0], n[1], n[2]]);
    frame.axis = axis;
    frame.sign = fpu.comiss(frame.plane[axis as usize], t.zero).ja() as u8;

    // The four corners: u along `perp`, v along `cross`, from the origin.
    let e = extents;
    let corner = |fpu: &mut Fpu, u: u32, v: u32| -> [u32; 3] {
        std::array::from_fn(|k| {
            let pu = fpu.mul(basis.perp[k], u);
            let cv = fpu.mul(basis.cross[k], v);
            let s = fpu.add(pu, cv);
            fpu.add(s, basis.origin[k])
        })
    };
    let pick = axes(axis, frame.sign);
    for (slot, (u, v)) in [(e[0], e[2]), (e[1], e[2]), (e[1], e[3]), (e[0], e[3])]
        .into_iter()
        .enumerate()
    {
        let p = corner(fpu, u, v);
        frame.corners[slot] = [p[pick[0] as usize], p[pick[1] as usize]];
    }

    let c = frame.corners;
    frame.edge_a = [fpu.sub(c[1][0], c[0][0]), fpu.sub(c[1][1], c[0][1])];
    frame.edge_b = [fpu.sub(c[3][0], c[0][0]), fpu.sub(c[3][1], c[0][1])];
    let (a, b) = (frame.edge_a, frame.edge_b);

    let a2 = {
        let x = fpu.mul(a[0], a[0]);
        let y = fpu.mul(a[1], a[1]);
        fpu.add(x, y)
    };
    if !fpu.comiss(a2, t.close).ja() {
        frame.inv_det = t.zero;
        return;
    }
    let b2 = {
        let x = fpu.mul(b[0], b[0]);
        let y = fpu.mul(b[1], b[1]);
        fpu.add(x, y)
    };
    if !fpu.comiss(b2, t.close).ja() {
        frame.inv_det = t.zero;
        return;
    }
    let cross = fpu.mul(a[1], b[0]);
    let det = {
        let main = fpu.mul(b[1], a[0]);
        fpu.sub(main, cross)
    };
    frame.inv_det = fpu.div(t.unit, det);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b(v: f32) -> u32 {
        v.to_bits()
    }

    fn f(bits: u32) -> f32 {
        f32::from_bits(bits)
    }

    fn fpu() -> Fpu {
        Fpu::retail()
    }

    #[test]
    fn the_axis_table_names_the_two_kept_coordinates_and_the_axis() {
        for axis in 0..3u16 {
            for sign in 0..2u8 {
                let [u, v, a] = axes(axis, sign);
                assert_eq!(a, axis, "the third entry is the axis");
                assert_ne!(u, a);
                assert_ne!(v, a);
                assert_ne!(u, v);
            }
        }
        // The first entry, the six rows of the image.
        assert_eq!(AXES[0], [2, 1, 0]);
        assert_eq!(AXES[5], [0, 1, 2]);
    }

    #[test]
    fn the_dominant_axis_follows_the_largest_magnitude_and_ties_go_up() {
        let mut p = fpu();
        assert_eq!(dominant_axis(&mut p, &[b(3.0), b(-2.0), b(1.0)]), 0);
        assert_eq!(dominant_axis(&mut p, &[b(1.0), b(-5.0), b(2.0)]), 1);
        assert_eq!(dominant_axis(&mut p, &[b(1.0), b(2.0), b(-9.0)]), 2);
        // z is not below y or x on a tie: 2. y not below x on a tie: 1.
        assert_eq!(dominant_axis(&mut p, &[b(1.0), b(1.0), b(1.0)]), 2);
        assert_eq!(dominant_axis(&mut p, &[b(1.0), b(1.0), b(0.5)]), 1);
        // A NaN z reads as below y; a NaN y as below x.
        assert_eq!(dominant_axis(&mut p, &[b(1.0), b(2.0), 0x7fc0_0000]), 1);
        assert_eq!(dominant_axis(&mut p, &[b(1.0), 0x7fc0_0000, b(0.0)]), 0);
    }

    #[test]
    fn the_perpendicular_is_perpendicular_and_picks_by_the_smallest_axis() {
        let mut p = fpu();
        for v in [
            [1.0f32, 2.0, 3.0],
            [3.0, 1.0, 2.0],
            [2.0, 3.0, 1.0],
            [0.0, 0.0, 1.0],
            [-1.0, 0.5, 0.25],
        ] {
            let w = vector_perpendicular(&mut p, &v.map(b));
            let d = f(w[0]) * v[0] + f(w[1]) * v[1] + f(w[2]) * v[2];
            assert!(d.abs() < 1e-6, "{v:?} . {w:?} = {d}");
        }
        // x smallest: (0, z, -y). y smallest: (-z, 0, x). z smallest: (y, -x, 0).
        assert_eq!(
            vector_perpendicular(&mut p, &[b(1.0), b(2.0), b(3.0)]),
            [b(0.0), b(3.0), b(-2.0)]
        );
        assert_eq!(
            vector_perpendicular(&mut p, &[b(2.0), b(1.0), b(3.0)]),
            [b(-3.0), b(0.0), b(2.0)]
        );
        assert_eq!(
            vector_perpendicular(&mut p, &[b(2.0), b(3.0), b(1.0)]),
            [b(3.0), b(-2.0), b(0.0)]
        );
        // `0 - y` of a zero is +0, not -0: retail subtracts from a zero register.
        assert_eq!(
            vector_perpendicular(&mut p, &[b(0.0), b(0.0), b(1.0)])[2],
            b(0.0)
        );
    }

    #[test]
    fn the_angle_is_acos_of_the_clamped_dot_and_zero_for_equal_words() {
        let t = Tuning::RETAIL;
        let mut p = fpu();
        let up = [b(0.0), b(0.0), b(1.0)];
        assert_eq!(angle_between(&mut p, &t, &up, &up), 0);
        let side = [b(1.0), b(0.0), b(0.0)];
        let right = f(angle_between(&mut p, &t, &up, &side));
        assert!(
            (right - std::f32::consts::FRAC_PI_2).abs() < 1e-6,
            "{right}"
        );
        // Opposite vectors: pi; a dot a hair past -1 clamps to it and does not give NaN.
        let down = [b(0.0), b(0.0), b(-1.0)];
        assert_eq!(
            angle_between(&mut p, &t, &up, &down),
            b(std::f32::consts::PI)
        );
        let longer = [b(0.0), b(0.0), b(-1.0000001)];
        assert_eq!(
            angle_between(&mut p, &t, &up, &longer),
            b(std::f32::consts::PI)
        );
        let past = [b(0.0), b(0.0), b(1.0000001)];
        assert_eq!(
            angle_between(&mut p, &t, &up, &past),
            0,
            "1.0000001 . 1 clamps to 1: acos 0"
        );
        // 45 degrees.
        let r = std::f32::consts::FRAC_1_SQRT_2;
        let diag = [b(r), b(0.0), b(r)];
        assert!(
            (f(angle_between(&mut p, &t, &up, &diag)) - std::f32::consts::FRAC_PI_4).abs() < 1e-6
        );
    }

    #[test]
    fn normalise_scales_to_unit_and_leaves_a_short_vector_alone() {
        let t = Tuning::RETAIL;
        let mut p = fpu();
        let mut v = [b(3.0), b(0.0), b(4.0)];
        let len = normalise(&mut p, &t, &mut v);
        assert_eq!(f(len), 5.0);
        assert_eq!(v, [b(3.0 * (1.0 / 5.0)), b(0.0), b(4.0 * (1.0 / 5.0))]);
        let mut tiny = [b(1e-5), b(0.0), b(0.0)];
        assert_eq!(normalise(&mut p, &t, &mut tiny), 0);
        assert_eq!(tiny, [b(1e-5), b(0.0), b(0.0)], "left untouched under 1e-4");
        // Right at the limit the compare reads the unrounded root against the f32 limit.
        let mut edge = [t.close, 0, 0];
        assert_eq!(
            normalise(&mut p, &t, &mut edge),
            t.close,
            "length 1e-4 is not below 1e-4"
        );
    }

    #[test]
    fn the_basis_of_the_floor_is_a_frame_on_it() {
        let t = Tuning::RETAIL;
        let mut p = fpu();
        // The plane z = 2: normal (0, 0, 1), d = 2.
        let basis = basis_from_plane(&mut p, &t, &[b(0.0), b(0.0), b(1.0), b(2.0)]);
        assert_eq!(basis.scale, b(1.0));
        assert_eq!(basis.normal, [b(0.0), b(0.0), b(1.0)]);
        assert_eq!(basis.origin, [b(0.0), b(0.0), b(2.0)], "the normal times d");
        // perp is (y, -x, 0) normalised for x smaller: here x = y = 0 < z, so (0, 1, -0)...
        // Whatever the perpendicular, it is a unit vector, perpendicular, and cross = n x perp.
        let pp = basis.perp.map(f);
        assert!(
            (pp[0] * pp[0] + pp[1] * pp[1] + pp[2] * pp[2] - 1.0).abs() < 1e-6,
            "{pp:?}"
        );
        assert!(pp[2].abs() < 1e-6, "{pp:?} lies in the plane");
        let c = basis.cross.map(f);
        let dot = pp[0] * c[0] + pp[1] * c[1] + pp[2] * c[2];
        assert!(dot.abs() < 1e-6, "cross is perpendicular to perp");
        // A tilted plane too: the basis stays orthonormal.
        let basis = basis_from_plane(&mut p, &t, &[b(0.6), b(0.0), b(0.8), b(-1.5)]);
        let (pp, c, n) = (basis.perp.map(f), basis.cross.map(f), basis.normal.map(f));
        let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        assert!(dot(pp, n).abs() < 1e-6 && dot(c, n).abs() < 1e-6 && dot(pp, c).abs() < 1e-6);
        assert!((dot(pp, pp) - 1.0).abs() < 1e-6 && (dot(c, c) - 1.0).abs() < 1e-6);
        assert_eq!(basis.origin.map(f), [0.6 * -1.5, 0.0, 0.8 * -1.5]);
    }

    #[test]
    fn a_plane_point_lies_on_the_plane() {
        let t = Tuning::RETAIL;
        let mut p = fpu();
        // 2x + y + 4z = 8, solved along z (the dominant axis, positive).
        let plane = [b(2.0), b(1.0), b(4.0), b(8.0)];
        let axis = dominant_axis(&mut p, &[plane[0], plane[1], plane[2]]);
        assert_eq!(axis, 2);
        let [u, v, _] = axes(axis, 1);
        let pt = plane_point(&mut p, &t, &plane, axis, 1, &[b(1.0), b(2.0)]).map(f);
        assert_eq!(pt[u as usize], 1.0);
        assert_eq!(pt[v as usize], 2.0);
        let on = 2.0 * pt[0] + pt[1] + 4.0 * pt[2];
        assert!((on - 8.0).abs() < 1e-5, "{pt:?} -> {on}");
        // A plane edge-on to its axis solves to 0 rather than dividing by it.
        let flat = [b(0.0), b(0.0), b(1e-6), b(1.0)];
        assert_eq!(
            plane_point(&mut p, &t, &flat, 2, 1, &[b(3.0), b(4.0)])[2],
            b(0.0)
        );
    }

    #[test]
    fn frame_build_projects_a_unit_sprite_onto_the_floor() {
        let t = Tuning::RETAIL;
        let mut p = fpu();
        let basis = basis_from_plane(&mut p, &t, &[b(0.0), b(0.0), b(1.0), b(1.0)]);
        let mut frame = Frame {
            tail: [9; 5],
            setup_words: [7; 7],
            ..Frame::default()
        };
        // A sprite of extents (-1, 1) by (-2, 2).
        let extents = [b(-1.0), b(1.0), b(-2.0), b(2.0)];
        frame_build(&mut p, &t, &basis, &extents, &mut frame);
        assert_eq!(frame.basis, basis);
        assert_eq!(frame.extents, extents);
        assert_eq!(frame.plane, [b(0.0), b(0.0), b(1.0), b(1.0)]);
        assert_eq!((frame.axis, frame.sign), (2, 1), "the floor's normal is +z");
        // The corners, whatever the perpendicular's direction: opposite pairs are the same
        // distance from the origin and the two edges are 2 and 4 long.
        let c = frame.corners.map(|[x, y]| [f(x), f(y)]);
        let len = |e: [u32; 2]| (f(e[0]) * f(e[0]) + f(e[1]) * f(e[1])).sqrt();
        assert!((len(frame.edge_a) - 2.0).abs() < 1e-5, "{c:?}");
        assert!((len(frame.edge_b) - 4.0).abs() < 1e-5, "{c:?}");
        let det = f(frame.edge_a[0]) * f(frame.edge_b[1]) - f(frame.edge_a[1]) * f(frame.edge_b[0]);
        assert!((f(frame.inv_det) * det - 1.0).abs() < 1e-5);
        // What setup staged is not touched.
        assert_eq!((frame.tail, frame.setup_words), ([9; 5], [7; 7]));
    }

    #[test]
    fn a_degenerate_sprite_has_no_determinant() {
        let t = Tuning::RETAIL;
        let mut p = fpu();
        let basis = basis_from_plane(&mut p, &t, &[b(0.0), b(0.0), b(1.0), b(0.0)]);
        let mut frame = Frame::default();
        // The first edge has no length.
        frame_build(
            &mut p,
            &t,
            &basis,
            &[b(1.0), b(1.0), b(-1.0), b(1.0)],
            &mut frame,
        );
        assert_eq!(frame.inv_det, 0);
        // The second has none either.
        frame_build(
            &mut p,
            &t,
            &basis,
            &[b(-1.0), b(1.0), b(1.0), b(1.0)],
            &mut frame,
        );
        assert_eq!(frame.inv_det, 0);
    }

    #[test]
    fn the_frame_round_trips_through_its_dwords() {
        let mut w = [0u32; 0x44];
        for (i, v) in w.iter_mut().enumerate() {
            *v = 0x1000_0000 + i as u32;
        }
        let frame = Frame::from_words(&w);
        assert_eq!(frame.to_words(), w);
        assert_eq!(frame.basis.scale, 0x1000_0000);
        assert_eq!(
            frame.extents,
            [0x1000_000d, 0x1000_000e, 0x1000_000f, 0x1000_0010]
        );
        assert_eq!(frame.plane[0], 0x1000_0011);
        assert_eq!(frame.axis, 0x0015);
        assert_eq!((frame.sign, frame.pad), (0x00, 0x10));
        assert_eq!(frame.corners[0], [0x1000_0016, 0x1000_0017]);
        assert_eq!(frame.edge_a, [0x1000_001e, 0x1000_001f]);
        assert_eq!(frame.inv_det, 0x1000_0022);
        assert_eq!(frame.setup_words[0], 0x1000_0023);
        assert_eq!(frame.basis_in.scale, 0x1000_002a);
        assert_eq!(frame.extents_in[0], 0x1000_0037);
        assert_eq!(frame.rect[0], 0x1000_003b);
        assert_eq!(frame.tail[4], 0x1000_0043);
        assert_eq!(Frame::BYTES as usize, 4 * w.len());
    }
}
