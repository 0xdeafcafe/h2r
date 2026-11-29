//! The direct-test block: `0x27a100` and the mode-4 evaluators' post-step
//! (docs/engine/anim-sampling.md, "Direct-test entries").
//!
//! An element with direct-test entries (`[element + 0x64]` of them, 28
//! bytes each at `[element + 0x68]`) overrides the children of named
//! nodes. For each entry the guest composes the named node's record with
//! its ancestors' (the pose the static stream left), inverts that, and
//! composes the inverse with the entry's own transform (a normalized
//! int16 quaternion, a translation and a scale). The result is stored in
//! a table slot for every child of the node below the skeleton's cap,
//! with the entry's three flag bits (rotation, translation, scale)
//! deciding which channels of the slot are live. If any slot was
//! written the animated stream runs in mode 4: mode 0, then each node
//! whose channel is live in its slot has the written value combined with
//! the slot's.
//!
//! This module is the arithmetic, lane for lane in the guest's order
//! through [`Fp`]. Reading the skeleton's links and the entries is the
//! adapter's ([`Direct`] is its result); the records are the kernel's.
use crate::kernel::{Record, Refusal};
use sim_core::det::{self, Fp};
use sim_core::lanes::Vec4;

/// Nodes the guest's three 32-byte node masks and the 32-byte-per-node
/// table address: a child at or past it would run into the next mask.
pub const MAX_NODES: usize = 256;

/// The image constants the composition and the inversion read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Constants {
    /// `[0x45dbc0]`, 1.0.
    pub one: u32,
    /// `[0x45dc0c]`, 2.0.
    pub two: u32,
    /// `[0x45dbcc]`, -1.0.
    pub minus_one: u32,
    /// `[0x45de38]`, 10000.0: the inversion's scale for a zero scale.
    pub huge: u32,
}

/// One entry of the element's block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Byte `+2`: bit 0 rotation, bit 1 translation, bit 2 scale.
    pub flags: u8,
    /// `+4`: the rotation as int16 x, y, z, w, normalized on use.
    pub rotation: [i16; 4],
    /// `+0xc`: the translation, as binary32 bits.
    pub translation: [u32; 3],
    /// `+0x18`: the scale, as binary32 bits.
    pub scale: u32,
}

/// One entry that reached a record: the record it named (after the remap
/// and the cap), the chain of that record's ancestors, nearest first, and
/// the children that get a slot (below the cap), in sibling order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub node: usize,
    pub ancestors: Vec<usize>,
    pub children: Vec<usize>,
    pub entry: Entry,
}

/// The block as the adapter read it: everything `0x27a100` reads except
/// the records.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Direct {
    pub constants: Constants,
    pub steps: Vec<Step>,
}

impl Direct {
    /// The records [`Direct::apply`] reads: the first `reach()`.
    pub fn reach(&self) -> usize {
        self.steps
            .iter()
            .flat_map(|s| s.ancestors.iter().copied().chain([s.node]))
            .map(|n| n + 1)
            .max()
            .unwrap_or(0)
    }

    /// `0x27a100` over `records` (as the static stream left them):
    /// `None` when no slot was written, which leaves the animated stream
    /// in mode 0.
    pub fn apply(&self, fp: &mut Fp, records: &[Record]) -> Result<Option<Overrides>, Refusal> {
        let k = &self.constants;
        let record = |i: usize| records.get(i).ok_or(Refusal::Records);
        let mut out = Overrides::default();
        let mut wrote = false;
        for step in &self.steps {
            let mut world = *record(step.node)?;
            for &parent in &step.ancestors {
                world = compose(fp, k, record(parent)?, &world);
            }
            let inverse = invert(fp, k, &world);
            let e = &step.entry;
            let q = unit(fp, e.rotation.map(|x| det::from_int(i32::from(x))));
            let local: Record = [
                q[0],
                q[1],
                q[2],
                q[3],
                e.translation[0],
                e.translation[1],
                e.translation[2],
                e.scale,
            ];
            let slot = Slot {
                record: compose(fp, k, &inverse, &local),
                rotation: e.flags & 1 != 0,
                translation: e.flags & 2 != 0,
                scale: e.flags & 4 != 0,
            };
            for &child in &step.children {
                if child >= MAX_NODES {
                    return Err(Refusal::Records);
                }
                if out.slots.len() <= child {
                    out.slots.resize(child + 1, None);
                }
                out.slots[child] = Some(slot);
                wrote = true;
            }
        }
        Ok(wrote.then_some(out))
    }
}

/// One node's slot: the table record and the channels the node masks
/// have live.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot {
    pub record: Record,
    pub rotation: bool,
    pub translation: bool,
    pub scale: bool,
}

/// The slots one call wrote, by record index.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Overrides {
    slots: Vec<Option<Slot>>,
}

impl Overrides {
    pub fn slot(&self, record: usize) -> Option<Slot> {
        self.slots.get(record).copied().flatten()
    }
}

/// `0x11d820`'s quaternion product with the child `q` first, then the
/// translation, scale and parent offset of `0x11dbb0`: `p` is the
/// parent's record, `q` the child's. The result is the child in the
/// parent's space.
fn compose(fp: &mut Fp, k: &Constants, p: &Record, q: &Record) -> Record {
    let (a, b) = (q, p);
    let mut d = [0u32; 8];

    let t0 = fp.mul(a[3], b[0]);
    let t1 = fp.mul(a[2], b[1]);
    let s = fp.add(t0, t1);
    let t = fp.mul(b[3], a[0]);
    let s = fp.add(s, t);
    let t = fp.mul(a[1], b[2]);
    d[0] = fp.sub(s, t);

    let t0 = fp.mul(b[2], a[0]);
    let t1 = fp.mul(a[3], b[1]);
    let s = fp.add(t0, t1);
    let t = fp.mul(b[3], a[1]);
    let s = fp.add(s, t);
    let t = fp.mul(b[0], a[2]);
    d[1] = fp.sub(s, t);

    let t0 = fp.mul(a[3], b[2]);
    let t1 = fp.mul(a[1], b[0]);
    let s = fp.add(t0, t1);
    let t = fp.mul(b[3], a[2]);
    let s = fp.add(s, t);
    let t = fp.mul(a[0], b[1]);
    d[2] = fp.sub(s, t);

    let s = fp.mul(a[3], b[3]);
    let t = fp.mul(b[0], a[0]);
    let s = fp.sub(s, t);
    let t = fp.mul(a[1], b[1]);
    let s = fp.sub(s, t);
    let t = fp.mul(b[2], a[2]);
    d[3] = fp.sub(s, t);

    // The child's translation rotated by the parent's rotation.
    let (px, py, pz, pw) = (p[0], p[1], p[2], p[3]);
    let (tx, ty, tz) = (q[4], q[5], q[6]);
    let t0 = fp.mul(py, ty);
    let t1 = fp.mul(tx, px);
    let a0 = fp.mul(py, tx);
    let b0 = fp.mul(ty, pz);
    let sum = fp.add(t0, t1);
    let t2 = fp.mul(tz, pz);
    let sum = fp.add(sum, t2);
    let c0 = fp.mul(px, tz);
    let w2 = fp.mul(pw, k.two);
    let dot2 = fp.mul(sum, k.two);
    let kk = fp.mul(pw, pw);
    let kk = fp.mul(kk, k.two);
    let yc = fp.mul(tx, pz);
    let yc = fp.sub(yc, c0);
    let zc = fp.mul(px, ty);
    let zc = fp.sub(zc, a0);
    let xc = fp.mul(py, tz);
    let xc = fp.sub(xc, b0);
    let xc = fp.mul(xc, w2);
    let kk = fp.sub(kk, k.one);
    let t = fp.mul(tx, kk);
    let xc = fp.add(xc, t);
    let t = fp.mul(px, dot2);
    d[4] = fp.add(xc, t);

    let u = fp.mul(py, dot2);
    let yc = fp.mul(yc, w2);
    let u = fp.add(u, yc);
    let v = fp.mul(kk, ty);
    d[5] = fp.add(u, v);

    let u = fp.mul(tz, kk);
    let dz = fp.mul(dot2, pz);
    let zc = fp.mul(zc, w2);
    let u = fp.add(u, zc);
    d[6] = fp.add(u, dz);

    // The parent's scale scales the result, unless it is exactly 1.
    if fp.ucomiss(p[7], k.one) == Some(std::cmp::Ordering::Equal) {
        d[7] = q[7];
    } else {
        for lane in &mut d[4..7] {
            *lane = fp.mul(*lane, p[7]);
        }
        d[7] = fp.mul(q[7], p[7]);
    }
    for i in 0..3 {
        d[4 + i] = fp.add(p[4 + i], d[4 + i]);
    }
    d
}

/// `0x11dd80`: the inverse of a record: the conjugate rotation, and the
/// translation rotated by it, scaled by the reciprocal scale and negated.
fn invert(fp: &mut Fp, k: &Constants, r: &Record) -> Record {
    let mut o = *r;
    o[3] = fp.mul(r[3], k.minus_one);
    let (qx, qy, qz, qw) = (o[0], o[1], o[2], o[3]);
    let (tx, ty, tz) = (r[4], r[5], r[6]);

    let m1 = fp.mul(tx, qx);
    let m4 = fp.mul(ty, qy);
    let a0 = fp.mul(tx, qy);
    let b0 = fp.mul(ty, qz);
    let m1 = fp.add(m1, m4);
    let m4 = fp.mul(qz, tz);
    let m1 = fp.add(m1, m4);
    let c0 = fp.mul(qx, tz);
    let dot2 = fp.mul(m1, k.two);
    let kk = fp.mul(qw, qw);
    let kk = fp.mul(kk, k.two);
    let w2 = fp.mul(qw, k.two);
    let yc = fp.mul(qz, tx);
    let yc = fp.sub(yc, c0);
    let zc = fp.mul(ty, qx);
    let zc = fp.sub(zc, a0);
    let xc = fp.mul(qy, tz);
    let xc = fp.sub(xc, b0);
    let xc = fp.mul(xc, w2);
    let kk = fp.sub(kk, k.one);
    let t = fp.mul(tx, kk);
    let xc = fp.add(xc, t);
    let t = fp.mul(qx, dot2);
    o[4] = fp.add(xc, t);

    let u = fp.mul(ty, kk);
    let v = fp.mul(qy, dot2);
    let yc = fp.mul(yc, w2);
    let u = fp.add(u, v);
    o[5] = fp.add(u, yc);

    let u = fp.mul(qz, dot2);
    let zc = fp.mul(zc, w2);
    let kz = fp.mul(kk, tz);
    let u = fp.add(u, zc);
    o[6] = fp.add(u, kz);

    // The reciprocal scale: 10000 for a zero scale, 1 for a scale of 1.
    let s = if fp.ucomiss(0, r[7]) == Some(std::cmp::Ordering::Equal) {
        k.huge
    } else if fp.ucomiss(k.one, r[7]) == Some(std::cmp::Ordering::Equal) {
        k.one
    } else {
        fp.div(k.one, r[7])
    };
    for lane in &mut o[4..7] {
        *lane = fp.mul(s, *lane);
    }
    for lane in &mut o[4..7] {
        *lane = fp.mul(*lane, k.minus_one);
    }
    o[7] = s;
    o
}

/// The entry's int16 quaternion, normalized as the codecs do: the sum of
/// squares, one `rsqrtps`, one multiply.
fn unit(fp: &mut Fp, v: Vec4) -> Vec4 {
    let sq = fp.mul4(v, v);
    let even = fp.add(sq[0], sq[2]);
    let odd = fp.add(sq[1], sq[3]);
    let n = fp.add(even, odd);
    fp.mul4(v, [det::rsqrt(n); 4])
}
