//! The direct test (`0x27a100`) and the mode-4 evaluators it selects
//! (docs/rewrites/sim-anim/anim-sampling.md, "Direct test").
//!
//! An animation graph element lists entries (`element + 0x68`, `+0x64` of
//! them, `0x1c` bytes each) that pin a node's pose: a quaternion (four
//! i16), a translation and a scale, in the node's world space. After the
//! static stream and before the animated one, `0x27a100` turns each entry
//! into a local record for the node's children: the composition of the
//! record of the node and of its ancestors (as the stream left them), the
//! inverse of that, composed with the entry's pose. Each child's override
//! is that record and the channels the entry's flag byte enables
//! (bit 0 rotation, 1 translation, 2 scale); a later entry for the same
//! child replaces an earlier one.
//!
//! The animated stream then runs as mode 4: the codec's sample replaces
//! the record as in mode 0, and an overridden channel of an animated node
//! is combined with the override straight away. A rotation becomes the
//! product `override * sample`. A translation becomes the sum of the
//! override's three components and the sample's x, added one after the
//! other into x alone: retail's evaluators store the running sum back to x
//! at each step and leave y and z as the sample's. A scale is multiplied.
//!
//! The arithmetic is retail's in its order, through [`Fp`]. The scratch
//! globals the test leaves (`0x502430` and the three masks at `0x55e530`)
//! are read only by the evaluators of the same call and are not written.
use crate::kernel::{Record, Refusal, ROTATION, SCALE, TRANSLATION, product};
use sim_core::det::{self, Fp};
use std::cmp::Ordering;

/// The sign word the mode-4 rotation product flips lane 3 with.
const FLIP: u32 = 0x8000_0000;

/// The image constants the composition and the inverse read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Constants {
    /// `[0x45dbc0]`, 1.0.
    pub one: u32,
    /// `[0x45dc0c]`, 2.0.
    pub two: u32,
    /// `[0x45dbcc]`, -1.0.
    pub negative: u32,
    /// `[0x45de38]`: the inverse scale of a node whose scale is 0.
    pub zero_scale: u32,
}

/// One entry of the element, resolved by the adapter against the skeleton
/// and the remap.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The entry's record, then the records of its ancestors, nearest
    /// first, to the root.
    pub chain: Vec<usize>,
    /// The records the entry overrides, in the order the walk meets them:
    /// the children below the node cap.
    pub children: Vec<usize>,
    /// The pose, as stored: i16 quaternion, translation and scale bits.
    pub quaternion: [i16; 4],
    pub translation: [u32; 3],
    pub scale: u32,
    /// Bit 0 rotation, 1 translation, 2 scale.
    pub flags: u8,
}

/// The element's entries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Direct {
    pub constants: Constants,
    pub entries: Vec<Entry>,
}

impl Direct {
    /// The records the test reads: one past the highest in a chain.
    pub fn span(&self) -> usize {
        self.entries
            .iter()
            .flat_map(|e| e.chain.iter())
            .map(|&r| r + 1)
            .max()
            .unwrap_or(0)
    }
}

/// A record's override: the record and the channels it replaces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Override {
    pub record: Record,
    pub channels: u8,
}

/// The overrides per record.
pub struct Overrides(Vec<Option<Override>>);

impl Overrides {
    /// The override of `record`, when it has `channel`'s bit.
    pub(crate) fn of(&self, record: usize, channel: u8) -> Option<&Record> {
        match self.0.get(record) {
            Some(Some(o)) if o.channels & channel != 0 => Some(&o.record),
            _ => None,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.0.iter().all(Option::is_none)
    }

    /// The override of `record` as the test left it.
    pub fn get(&self, record: usize) -> Option<&Override> {
        self.0.get(record).and_then(Option::as_ref)
    }
}

/// `0x11d820`: the quaternion product of `a` and `b` in its order.
fn quaternion(fp: &mut Fp, a: &[u32], b: &[u32]) -> [u32; 4] {
    // Three products added in order, then one subtracted.
    let mut sum = |p: [(u32, u32); 3], minus: (u32, u32)| {
        let x = fp.mul(p[0].0, p[0].1);
        let y = fp.mul(p[1].0, p[1].1);
        let x = fp.add(x, y);
        let y = fp.mul(p[2].0, p[2].1);
        let x = fp.add(x, y);
        let y = fp.mul(minus.0, minus.1);
        fp.sub(x, y)
    };
    let x = sum([(b[3], a[0]), (b[2], a[1]), (a[3], b[0])], (b[1], a[2]));
    let y = sum([(a[2], b[0]), (b[3], a[1]), (a[3], b[1])], (a[0], b[2]));
    let z = sum([(b[3], a[2]), (b[1], a[0]), (a[3], b[2])], (b[0], a[1]));
    let w = fp.mul(b[3], a[3]);
    let t = fp.mul(a[0], b[0]);
    let w = fp.sub(w, t);
    let t = fp.mul(b[1], a[1]);
    let w = fp.sub(w, t);
    let t = fp.mul(a[2], b[2]);
    let w = fp.sub(w, t);
    [x, y, z, w]
}

/// `0x11dbb0(dest, a, b)`: the transform `a` applied after `b`'s parent
/// space, that is `b` expressed under `a`: the rotation `a * b`, the
/// translation rotated by `a`, scaled by `a`'s scale and offset by `a`'s
/// translation, and the scales multiplied (`b`'s alone when `a`'s is
/// exactly 1).
pub fn compose(fp: &mut Fp, k: &Constants, a: &Record, b: &Record) -> Record {
    let mut d: Record = [0; 8];
    d[0..4].copy_from_slice(&quaternion(fp, &a[0..4], &b[0..4]));

    let mut x0 = fp.mul(a[1], b[5]);
    let mut x3 = fp.mul(b[4], a[0]);
    let x6 = fp.mul(a[1], b[4]);
    let x7 = fp.mul(b[5], a[2]);
    x0 = fp.add(x0, x3);
    x3 = fp.mul(b[6], a[2]);
    let x4 = fp.mul(a[3], k.two);
    x0 = fp.add(x0, x3);
    x3 = fp.mul(a[0], b[6]);
    x0 = fp.mul(x0, k.two);
    let mut x1 = fp.mul(a[3], a[3]);
    x1 = fp.mul(x1, k.two);
    let mut x2 = fp.mul(b[4], a[2]);
    x2 = fp.sub(x2, x3);
    x3 = fp.mul(a[0], b[5]);
    x3 = fp.sub(x3, x6);
    let mut y6 = fp.mul(a[1], b[6]);
    y6 = fp.sub(y6, x7);
    y6 = fp.mul(y6, x4);
    x1 = fp.sub(x1, k.one);
    let mut y7 = fp.mul(b[4], x1);
    y6 = fp.add(y6, y7);
    y7 = fp.mul(a[0], x0);
    y6 = fp.add(y6, y7);
    d[4] = y6;

    y6 = fp.mul(a[1], x0);
    x2 = fp.mul(x2, x4);
    y6 = fp.add(y6, x2);
    let t = fp.mul(x1, b[5]);
    y6 = fp.add(y6, t);
    d[5] = y6;

    let mut z2 = fp.mul(b[6], x1);
    x0 = fp.mul(x0, a[2]);
    x3 = fp.mul(x3, x4);
    z2 = fp.add(z2, x3);
    z2 = fp.add(z2, x0);
    d[6] = z2;

    // `ucomiss a.scale, 1.0`: equal skips the scaling.
    if fp.ucomiss(a[7], k.one) == Some(Ordering::Equal) {
        d[7] = b[7];
    } else {
        for i in 4..7 {
            d[i] = fp.mul(d[i], a[7]);
        }
        d[7] = fp.mul(b[7], a[7]);
    }
    for i in 4..7 {
        d[i] = fp.add(a[i], d[i]);
    }
    d
}

/// `0x11dd80`: the inverse of `s`: the conjugate rotation (`w` times -1),
/// the translation carried through it, and the scale's reciprocal (the
/// image's constant for a scale of exactly 0, 1 for exactly 1).
pub fn inverse(fp: &mut Fp, k: &Constants, s: &Record) -> Record {
    let mut d: Record = [0; 8];
    d[0..3].copy_from_slice(&s[0..3]);
    d[3] = fp.mul(s[3], k.negative);
    let (d0, d1, d2, d3) = (d[0], d[1], d[2], d[3]);
    let (s4, s5, s6) = (s[4], s[5], s[6]);

    let mut x1 = fp.mul(s4, d0);
    let mut x4 = fp.mul(s5, d1);
    let x6 = fp.mul(s4, d1);
    let x7 = fp.mul(s5, d2);
    x1 = fp.add(x1, x4);
    x4 = fp.mul(d2, s6);
    x1 = fp.add(x1, x4);
    x4 = fp.mul(d0, s6);
    x1 = fp.mul(x1, k.two);
    let mut x0 = fp.mul(d3, d3);
    x0 = fp.mul(x0, k.two);
    let x2 = fp.mul(d3, k.two);
    let mut x3 = fp.mul(d2, s4);
    x3 = fp.sub(x3, x4);
    x4 = fp.mul(s5, d0);
    x4 = fp.sub(x4, x6);
    let mut y6 = fp.mul(d1, s6);
    y6 = fp.sub(y6, x7);
    y6 = fp.mul(y6, x2);
    x0 = fp.sub(x0, k.one);
    let mut y7 = fp.mul(s4, x0);
    y6 = fp.add(y6, y7);
    y7 = fp.mul(d0, x1);
    y6 = fp.add(y6, y7);
    d[4] = y6;

    y6 = fp.mul(s5, x0);
    x3 = fp.mul(x3, x2);
    y7 = fp.mul(d1, x1);
    y6 = fp.add(y6, y7);
    y6 = fp.add(y6, x3);
    d[5] = y6;

    let mut z3 = fp.mul(d2, x1);
    x0 = fp.mul(x0, s6);
    x4 = fp.mul(x4, x2);
    z3 = fp.add(z3, x4);
    z3 = fp.add(z3, x0);
    d[6] = z3;

    // `ucomiss 0, scale`, then `ucomiss 1, scale`; a division otherwise.
    let inverse = if fp.ucomiss(0, s[7]) == Some(Ordering::Equal) {
        k.zero_scale
    } else if fp.ucomiss(k.one, s[7]) == Some(Ordering::Equal) {
        k.one
    } else {
        fp.div(k.one, s[7])
    };
    for i in 4..7 {
        let t = fp.mul(inverse, d[i]);
        d[i] = fp.mul(t, k.negative);
    }
    d[7] = inverse;
    d
}

/// The entry's pose as a record: the quaternion's i16 lanes as floats,
/// normalized with one reciprocal square root, then the translation and
/// scale as stored.
fn pose(fp: &mut Fp, e: &Entry) -> Record {
    let q = e.quaternion.map(|x| det::from_int(i32::from(x)));
    let sq = fp.mul4(q, q);
    let even = fp.add(sq[0], sq[2]);
    let odd = fp.add(sq[1], sq[3]);
    let n = fp.add(even, odd);
    let q = fp.mul4(q, [det::rsqrt(n); 4]);
    [
        q[0],
        q[1],
        q[2],
        q[3],
        e.translation[0],
        e.translation[1],
        e.translation[2],
        e.scale,
    ]
}

/// The test over `records` (the guest's records after the static stream).
/// A chain past the records declines.
pub fn build(fp: &mut Fp, direct: &Direct, records: &[Record]) -> Result<Overrides, Refusal> {
    let k = &direct.constants;
    let mut table: Vec<Option<Override>> = vec![None; records.len()];
    for e in &direct.entries {
        let mut chain = e.chain.iter();
        let first = *chain.next().ok_or(Refusal::Records)?;
        let mut world = *records.get(first).ok_or(Refusal::Records)?;
        for &p in chain {
            let parent = records.get(p).ok_or(Refusal::Records)?;
            world = compose(fp, k, parent, &world);
        }
        let back = inverse(fp, k, &world);
        let local = pose(fp, e);
        let record = compose(fp, k, &back, &local);
        for &child in &e.children {
            if let Some(slot) = table.get_mut(child) {
                *slot = Some(Override {
                    record,
                    channels: e.flags & (ROTATION | TRANSLATION | SCALE),
                });
            }
        }
    }
    Ok(Overrides(table))
}

/// Mode 4's rotation: the override times the sample.
pub(crate) fn rotate(fp: &mut Fp, over: &Record, sample: [u32; 4]) -> [u32; 4] {
    product(fp, [over[0], over[1], over[2], over[3]], sample, FLIP)
}

/// Mode 4's translation: the sums run into x alone; y and z stay the
/// sample's.
pub(crate) fn translate(fp: &mut Fp, over: &Record, x: u32) -> u32 {
    let x = fp.add(over[4], x);
    let x = fp.add(over[5], x);
    fp.add(over[6], x)
}

/// Mode 4's scale: the override times the sample.
pub(crate) fn scale(fp: &mut Fp, over: &Record, s: u32) -> u32 {
    fp.mul(over[7], s)
}
