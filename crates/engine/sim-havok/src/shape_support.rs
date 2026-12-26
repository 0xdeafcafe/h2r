//! The convex shapes' support virtuals, `vt[+0x30]`, that the
//! closest-feature query calls for new support points
//! (docs/engine/sim-havok/havok-convex.md, "Support virtuals"). Each is thiscall
//! on the shape with the direction and the output vertex, `ret 8`, and
//! each is one guest function on a [`Journal`], every float operation one
//! guest instruction: packed and scalar SSE under the MXCSR, x87 through
//! the `x87::abi` helpers the lifted code runs.
//!
//! - [`capsule`] `0x002ddd30`, type 7: the end point the direction favours.
//! - [`biped`] `0x002dbd40`, type `0x17`: the child pill's support, moved
//!   by the shape's offset when the direction faces it.
//! - [`polygon`] `0x001ee350`, type `0x18`: the vertex with the largest
//!   dot product.
//!
//! - [`sphere`] `0x002decf0`, type 4: the zero vector.
//! - [`triangle`] `0x002fcfd0`, type 5: the vertex with the largest dot
//!   product, picked by x87 compares.
//! - [`box_support`] `0x002fe450`, type 6: the corner the direction's
//!   signs name.
//!
//! And three shapes' `vt[+0x34]`, which seed the query's simplex from the
//! cached vertex IDs (thiscall `(ids, count, out)`, `ret 0xc`):
//! [`capsule_vertices`] `0x002dddb0`, [`polygon_vertices`] `0x001ee3d0`
//! and [`biped_vertices`] `0x002dbdb0`; the triangle's is the capsule's
//! (`0x002dddb0`). [`sphere_vertices`] `0x002ded10` and
//! [`box_vertices`] `0x002fe490` are the same shape of call.
//!
//! On a [`Fallback`] the journal is discarded and the MXCSR and the x87
//! state are left as they came.
use crate::convex::Fallback;
use crate::fp::Exact;
use crate::gjk::{below, shuf2, signs};
use crate::jacobian::{Sse, lane, put_vector, splat, vector};
use crate::layout::{CAPSULE_A, CAPSULE_B};
use crate::mem::Journal;
use crate::structure;
use x87::abi::{self, X87Abi, src_kind, status};

pub const CAPSULE_SUPPORT: u32 = 0x002d_dd30;
pub const BIPED_SUPPORT: u32 = 0x002d_bd40;
pub const POLYGON_SUPPORT: u32 = 0x001e_e350;
pub const CAPSULE_VERTICES: u32 = 0x002d_ddb0;
pub const POLYGON_VERTICES: u32 = 0x001e_e3d0;
pub const BIPED_VERTICES: u32 = 0x002d_bdb0;
pub const SPHERE_SUPPORT: u32 = 0x002d_ecf0;
pub const SPHERE_VERTICES: u32 = 0x002d_ed10;
pub const TRIANGLE_SUPPORT: u32 = 0x002f_cfd0;
pub const BOX_SUPPORT: u32 = 0x002f_e450;
pub const BOX_VERTICES: u32 = 0x002f_e490;
pub const CONVEX_SUPPORT: u32 = 0x002f_d260;
pub const CONVEX_VERTICES: u32 = 0x002f_d430;
/// The convex vertices shape's `-FLT_MAX` starting best (an immediate).
const CONVEX_LOWEST: u32 = 0xff7f_ffff;
/// A convex vertices shape past this many groups of four declines.
const CONVEX_GROUPS: u32 = 1024;
/// The sign bits a box's support `and`s the direction with, and the
/// table of corner sign vectors its vertices multiply the half extents by
/// (16 bytes each).
pub const SIGN_MASK: u32 = 0x0041_24a0;
pub const BOX_CORNERS: u32 = 0x0041_3460;
/// The `0.0` the x87 compares the dot product with, and `-FLT_MAX`, the
/// polygon's starting best.
pub const ZERO: u32 = 0x0045_dbd8;
pub const LOWEST: u32 = 0x0044_09d4;
/// The high bits of a capsule's vertex ID; end B adds `0x10`.
pub const FEATURE_BITS: u32 = 0x3f00_0000;

/// The type-`0x17` wrapper's fields.
pub mod biped_field {
    /// The offset added to the child's support point.
    pub const OFFSET: u32 = 0x10;
    /// The child shape, the pill.
    pub const CHILD: u32 = 0x30;
}

/// The registers a support virtual leaves that its caller can see; ebx,
/// ebp, esi and edi are restored and esp is past the two arguments.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Exit {
    pub eax: u32,
    pub ecx: u32,
    pub edx: u32,
}

/// x87 status bits a compare sets: C3, C2, C0.
const CC: u32 = 0x4500;
const LESS: u32 = 0x0100;
#[cfg(test)]
const EQUAL: u32 = 0x4000;

fn sse(mxcsr: u32) -> Result<Sse, Fallback> {
    if mxcsr & 0x1f80 != 0x1f80 {
        return Err(Fallback::Float);
    }
    Ok(Sse { e: Exact::new(mxcsr) })
}

fn masked(x: &X87Abi) -> Result<(), Fallback> {
    if x.control & 0x3f == 0x3f { Ok(()) } else { Err(Fallback::Float) }
}

fn done(sse: &Sse) -> Result<u32, Fallback> {
    if sse.e.trapped { Err(Fallback::Float) } else { Ok(sse.e.mxcsr) }
}

fn vec(j: &Journal, at: u32) -> Result<u128, Fallback> {
    vector(j, at).ok_or(Fallback::Memory)
}

/// `movaps` store: 16-byte aligned, or the guest would fault.
fn put(j: &mut Journal, at: u32, v: u128) -> Result<(), Fallback> {
    if at & 15 != 0 {
        return Err(Fallback::Memory);
    }
    put_vector(j, at, v).ok_or(Fallback::Memory)
}

fn word(j: &Journal, at: u32) -> Result<u32, Fallback> {
    j.get(at).ok_or(Fallback::Memory)
}

fn ok(r: u32) -> Result<u32, Fallback> {
    if r & status::MASK == status::OK { Ok(r) } else { Err(Fallback::Float) }
}

/// `fld m32` of the dot product's spill, then `fcomp` with [`ZERO`]: the
/// condition bits C3, C2, C0 of the compare.
fn against_zero(j: &Journal, x: &mut X87Abi, dot: u32) -> Result<u32, Fallback> {
    let zero = word(j, ZERO)?;
    ok(abi::ld_f32(x, dot))?;
    Ok(ok(abi::cmp(x, 0, src_kind::F32, u64::from(zero), 1, false))? & CC)
}

/// `v . d`: `y + x` then `z + that`, the `w` product dropped.
fn dot(sse: &mut Sse, v: u128, d: u128) -> u32 {
    let p = sse.mul(v, d);
    sse.hsum(p)
}

/// Type 7, `0x002ddd30`: end A (`+0x10`) when `(B - A) . d` is below zero,
/// else end B (`+0x20`), equal and unordered included; the vertex goes to
/// `out` with its `w` the ID, `0x3f000000` for A and `0x3f000010` for B.
/// Returns eax, the ID; ecx is `out` and edx is kept.
pub fn capsule(
    j: &mut Journal,
    this: u32,
    dir: u32,
    out: u32,
    mxcsr: &mut u32,
    x: &mut X87Abi,
) -> Result<u32, Fallback> {
    masked(x)?;
    let mut sse = sse(*mxcsr)?;
    let mut fx = *x;
    let b = vec(j, this.wrapping_add(CAPSULE_B))?;
    let a = vec(j, this.wrapping_add(CAPSULE_A))?;
    let d = vec(j, dir)?;
    let axis = sse.sub(b, a);
    let along = dot(&mut sse, axis, d);
    let m = done(&sse)?;
    // 0x002ddd7d: `test ah, 5; jp` takes B on 000 (above), 100 (equal)
    // and 111 (unordered).
    let (v, id) = if against_zero(j, &mut fx, along)? == LESS {
        (a, FEATURE_BITS)
    } else {
        (b, FEATURE_BITS | 0x10)
    };
    put(j, out, v)?;
    j.put(out.wrapping_add(0xc), id).ok_or(Fallback::Memory)?;
    (*mxcsr, *x) = (m, fx);
    Ok(id)
}

/// Type `0x17`, `0x002dbd40`: the child at `+0x30` answers through its
/// own `vt[+0x30]` (`child`: the journal, the child, its entry esp, the
/// MXCSR and the x87 state); then, when `offset . d` is above zero, the
/// offset at `+0x10` is added to the child's point, all four lanes,
/// and the point's `w` is stored back through the x87 as the child left
/// it (`fld`, `fstp`: an SNaN comes back quiet).
///
/// `esp` is the entry stack pointer (at the return address). Returns ax
/// the x87 status word after the compare over the child's eax, ecx the
/// frame word `((esp - 4) & !15) - 4`, and the child's edx.
#[allow(clippy::too_many_arguments)]
pub fn biped(
    j: &mut Journal,
    this: u32,
    dir: u32,
    out: u32,
    esp: u32,
    mxcsr: &mut u32,
    x: &mut X87Abi,
    child: impl FnOnce(&mut Journal, u32, u32, &mut u32, &mut X87Abi) -> Result<Exit, Fallback>,
) -> Result<Exit, Fallback> {
    masked(x)?;
    sse(*mxcsr)?;
    let (mut m, mut fx) = (*mxcsr, *x);
    let frame = esp.wrapping_sub(4) & !15;
    let shape = word(j, this.wrapping_add(biped_field::CHILD))?;
    // ecx, ebx, esi, edi saved, then edi, ebx and the return address.
    let inner = child(j, shape, frame.wrapping_sub(28), &mut m, &mut fx)?;
    masked(&fx)?;
    let mut sse = sse(m)?;
    let offset = vec(j, this.wrapping_add(biped_field::OFFSET))?;
    let d = vec(j, dir)?;
    let along = dot(&mut sse, offset, d);
    let cc = against_zero(j, &mut fx, along)?;
    let eax = inner.eax & 0xffff_0000 | u32::from(fx.status);
    // 0x002dbd93: `test ah, 0x41; jne` moves the point only when above.
    if cc == 0 {
        let w = word(j, out.wrapping_add(0xc))?;
        ok(abi::ld_f32(&mut fx, w))?;
        let point = vec(j, out)?;
        let moved = sse.add(point, offset);
        put(j, out, moved)?;
        let (r, stored) = abi::st_f32(&fx, 0);
        ok(r)?;
        j.put(out.wrapping_add(0xc), stored.value).ok_or(Fallback::Memory)?;
        abi::store_commit(&mut fx, stored.status, true);
    }
    let m = done(&sse)?;
    (*mxcsr, *x) = (m, fx);
    Ok(Exit { eax, ecx: frame.wrapping_sub(4), edx: inner.edx })
}

/// Type `0x18`, `0x001ee350`: over the vertex count at `+0x14` (signed;
/// none reads vertex 0), the vertex at `+0x20` whose `v . d` is the
/// largest, the first on ties, `comiss` against a best that starts at
/// [`LOWEST`] ([`structure::support`]); the whole vertex goes to `out`.
/// Returns eax `out`, ecx the shape and edx the count.
pub fn polygon(j: &mut Journal, this: u32, dir: u32, out: u32, mxcsr: &mut u32) -> Result<Exit, Fallback> {
    sse(*mxcsr)?;
    let count = word(j, this.wrapping_add(structure::field::COUNT))?;
    let n = (count as i32).max(0) as u32;
    if n > structure::MAX_RING {
        return Err(Fallback::Memory);
    }
    let best = word(j, LOWEST)?;
    let d = vec(j, dir)?;
    let at = |i: u32| this.wrapping_add(structure::field::VERTICES).wrapping_add(16 * i);
    let vertices = (0..n)
        .map(|i| vec(j, at(i)).map(|v| std::array::from_fn(|k| lane(v, k))))
        .collect::<Result<Vec<_>, _>>()?;
    let mut m = *mxcsr;
    let d = std::array::from_fn(|k| lane(d, k));
    let selected = structure::support(&vertices, d, best, &mut m).map_err(|_| Fallback::Float)?;
    let v = vec(j, at(selected as u32))?;
    put(j, out, v)?;
    *mxcsr = m;
    Ok(Exit { eax: out, ecx: this, edx: count })
}

/// Type 4, `0x002decf0`: the zero vector, all four lanes, to `out`.
/// Returns eax `out`, ecx the shape; edx is kept (0 here).
pub fn sphere(j: &mut Journal, this: u32, out: u32) -> Result<Exit, Fallback> {
    put(j, out, 0)?;
    Ok(Exit { eax: out, ecx: this, edx: 0 })
}

/// Type 5, `0x002fcfd0`: the three vertices (`+0x10`, `+0x20`, `+0x30`)
/// dotted with the direction four at a time (`x` and `y` terms, then
/// `z`); the x87 picks the winner: vertex 1 when `d2 <= d1` or unordered
/// (else vertex 2), then vertex 0 only when `d0` is above that. The whole
/// vertex goes to `out`, its `w` the byte offset from `+0x10` with
/// [`FEATURE_BITS`]. Returns eax `out`, ecx the shape, edx that `w`.
pub fn triangle(j: &mut Journal, this: u32, dir: u32, out: u32, mxcsr: &mut u32, x: &mut X87Abi) -> Result<Exit, Fallback> {
    masked(x)?;
    let mut sse = sse(*mxcsr)?;
    let mut fx = *x;
    let at = |k: u32| this.wrapping_add(k);
    let v2 = vec(j, at(0x30))?;
    let v0 = vec(j, at(0x10))?;
    let v1 = vec(j, at(0x20))?;
    let d = vec(j, dir)?;
    let (xy, hi) = (shuf2(v2, v2, 0x44), shuf2(v2, v2, 0xee));
    let low = shuf2(v0, v1, 0x44);
    let high = shuf2(v0, v1, 0xee);
    let ys = sse.mul(shuf2(low, xy, 0xdd), splat(lane(d, 1)));
    let xs = sse.mul(shuf2(low, xy, 0x88), splat(lane(d, 0)));
    let zs = sse.mul(shuf2(high, hi, 0x88), splat(lane(d, 2)));
    let sum = sse.add(xs, ys);
    let dots = sse.add(sum, zs);
    let m = done(&sse)?;
    let (d0, d1, d2) = (lane(dots, 0), lane(dots, 1), lane(dots, 2));
    // `test ah, 0x41; jne`: below, equal or unordered.
    const BELOW_OR_EQUAL: u32 = 0x4100;
    ok(abi::ld_f32(&mut fx, d2))?;
    let first = ok(abi::cmp(&mut fx, 0, src_kind::F32, u64::from(d1), 1, false))?;
    let (mut offset, winner) = if first & BELOW_OR_EQUAL != 0 { (0x10, d1) } else { (0x20, d2) };
    ok(abi::ld_f32(&mut fx, winner))?;
    ok(abi::ld_f32(&mut fx, d0))?;
    let second = ok(abi::cmp(&mut fx, 0, src_kind::ST, 1, 1, false))?;
    ok(abi::st_st(&mut fx, 0, true))?;
    if second & BELOW_OR_EQUAL == 0 {
        offset = 0;
    }
    let v = vec(j, at(offset).wrapping_add(0x10))?;
    let id = offset | FEATURE_BITS;
    put(j, out, v)?;
    j.put(out.wrapping_add(0xc), id).ok_or(Fallback::Memory)?;
    (*mxcsr, *x) = (m, fx);
    Ok(Exit { eax: out, ecx: this, edx: id })
}

/// `fld a; fcomp b; test ah, 0x41`: `a` is below, equal to or unordered
/// with `b`.
fn at_most(x: &mut X87Abi, a: u32, b: u32) -> Result<bool, Fallback> {
    ok(abi::ld_f32(x, a))?;
    Ok(ok(abi::cmp(x, 0, src_kind::F32, u64::from(b), 1, false))? & 0x4100 != 0)
}

/// The lane of `l` the type 8 support's compare chains pick among the
/// lanes above the best (`mask`, `0x002fd3f8` and the table after it): a
/// lone lane, or a chain that moves on past a lane at most the next
/// candidate, so the later lane wins ties.
fn convex_lane(x: &mut X87Abi, l: [u32; 4], mask: u32) -> Result<usize, Fallback> {
    // 0x002fd37d: lane 2 against lane 3.
    fn two(x: &mut X87Abi, l: [u32; 4]) -> Result<usize, Fallback> {
        Ok(if at_most(x, l[2], l[3])? { 3 } else { 2 })
    }
    // 0x002fd32f and 0x002fd356: lane `k` against 2, then against 3.
    fn from(x: &mut X87Abi, l: [u32; 4], k: usize) -> Result<usize, Fallback> {
        if at_most(x, l[k], l[2])? {
            return two(x, l);
        }
        Ok(if at_most(x, l[k], l[3])? { 3 } else { k })
    }
    match mask {
        1 | 2 | 4 | 8 => Ok(mask.trailing_zeros() as usize),
        13 => from(x, l, 0),
        14 => from(x, l, 1),
        // 0x002fd320.
        _ => {
            if at_most(x, l[0], l[1])? {
                from(x, l, 1)
            } else {
                from(x, l, 0)
            }
        }
    }
}

/// Type 8, `0x002fd260`: the vertices `[+0x30]` holds in blocks of `0x30`
/// bytes (four x, four y, four z), `[+0x34]` blocks. Each block's four
/// dots (`x`, `y`, then `z` terms) are compared with the best so far,
/// `cmpltps`, starting at `-FLT_MAX`; when a lane is above, the x87 picks
/// the winner ([`convex_lane`]); its value through `fld`, `fstp` is the
/// new best and its index the answer. The vertex goes to `out`, its `w`
/// the index with [`FEATURE_BITS`]. Returns eax that `w`, ecx the z word
/// and edx the index's low two bits.
pub fn convex(j: &mut Journal, this: u32, dir: u32, out: u32, mxcsr: &mut u32, x: &mut X87Abi) -> Result<Exit, Fallback> {
    masked(x)?;
    let mut sse = sse(*mxcsr)?;
    let mut fx = *x;
    let blocks = word(j, this.wrapping_add(0x30))?;
    let span = word(j, this.wrapping_add(0x34))?.wrapping_shl(2) as i32;
    let mut best = splat(CONVEX_LOWEST);
    let mut index = 0u32;
    if span > 0 {
        let n = (span as u32).div_ceil(4);
        if n > CONVEX_GROUPS {
            return Err(Fallback::Memory);
        }
        let dx = splat(word(j, dir)?);
        let dy = splat(word(j, dir.wrapping_add(4))?);
        let dz = splat(word(j, dir.wrapping_add(8))?);
        for g in 0..n {
            let at = blocks.wrapping_add(0x30 * g);
            let vz = vec(j, at.wrapping_add(0x20))?;
            let vy = vec(j, at.wrapping_add(0x10))?;
            let vx = vec(j, at)?;
            let pz = sse.mul(dz, vz);
            let py = sse.mul(dy, vy);
            let px = sse.mul(dx, vx);
            let sum = sse.add(px, py);
            let dots = sse.add(sum, pz);
            let mask = signs(below(&mut sse, best, dots));
            if mask == 0 {
                continue;
            }
            let l = [0, 1, 2, 3].map(|k| lane(dots, k));
            let k = convex_lane(&mut fx, l, mask)?;
            ok(abi::ld_f32(&mut fx, l[k]))?;
            let (r, stored) = abi::st_f32(&fx, 0);
            ok(r)?;
            abi::store_commit(&mut fx, stored.status, true);
            best = splat(stored.value);
            index = 4 * g + k as u32;
        }
    }
    let block = blocks.wrapping_add(0x30 * (index >> 2));
    let lane_at = block.wrapping_add(4 * (index & 3));
    let mut z = 0;
    for (k, off) in [0, 0x10, 0x20].into_iter().enumerate() {
        let v = word(j, lane_at.wrapping_add(off))?;
        j.put(out.wrapping_add(4 * k as u32), v).ok_or(Fallback::Memory)?;
        z = v;
    }
    let id = index | FEATURE_BITS;
    j.put(out.wrapping_add(0xc), id).ok_or(Fallback::Memory)?;
    let m = done(&sse)?;
    (*mxcsr, *x) = (m, fx);
    Ok(Exit { eax: id, ecx: z, edx: index & 3 })
}

/// Type 6, `0x002fe450`: the half extents at `+0x10` with each lane's
/// sign flipped by the direction's (`xorps` with `dir & `[`SIGN_MASK`]);
/// the vector to `out`, its `w` the three sign bits with
/// [`FEATURE_BITS`]. The half extents go to `out` first, so a direction
/// at `out` reads them. Returns eax `out`, ecx `dir`, edx that `w`.
pub fn box_support(j: &mut Journal, this: u32, dir: u32, out: u32) -> Result<Exit, Fallback> {
    let half = vec(j, this.wrapping_add(0x10))?;
    put(j, out, half)?;
    let mask = vec(j, SIGN_MASK)?;
    let d = vec(j, dir)?;
    let v = half ^ (d & mask);
    let id = signs(v) & 7 | FEATURE_BITS;
    put(j, out, v)?;
    j.put(out.wrapping_add(0xc), id).ok_or(Fallback::Memory)?;
    Ok(Exit { eax: out, ecx: dir, edx: id })
}

/// `movzx r32, word ptr [at]`.
fn half(j: &Journal, at: u32) -> Result<u32, Fallback> {
    let lo = j.byte(at).ok_or(Fallback::Memory)?;
    let hi = j.byte(at.wrapping_add(1)).ok_or(Fallback::Memory)?;
    Ok(u32::from(lo) | u32::from(hi) << 8)
}

/// The vertex count a `vt[+0x34]` loops over: `count - 1` not below zero
/// runs `count` times, else none.
fn ids(count: u32) -> Result<u32, Fallback> {
    if (count.wrapping_sub(1) as i32) < 0 {
        return Ok(0);
    }
    if count > structure::MAX_RING {
        return Err(Fallback::Memory);
    }
    Ok(count)
}

/// Type 7's `vt[+0x34]`, `0x002dddb0`: for each 16-bit ID in turn, the
/// end at `+0x10 + id` to the next slot of `out`, its `w` the ID with
/// [`FEATURE_BITS`] (the ID read again after the vector's store). No
/// float work; the query reads no register it leaves.
pub fn capsule_vertices(j: &mut Journal, this: u32, ids_at: u32, count: u32, out: u32) -> Result<(), Fallback> {
    for i in 0..ids(count)? {
        let id_at = ids_at.wrapping_add(2 * i);
        let slot = out.wrapping_add(16 * i);
        let v = vec(j, this.wrapping_add(half(j, id_at)?).wrapping_add(0x10))?;
        put(j, slot, v)?;
        let id = half(j, id_at)?;
        j.put(slot.wrapping_add(0xc), id | FEATURE_BITS).ok_or(Fallback::Memory)?;
    }
    Ok(())
}

/// Type 4's `vt[+0x34]`, `0x002ded10`: `count` zero vectors to `out`.
pub fn sphere_vertices(j: &mut Journal, count: u32, out: u32) -> Result<(), Fallback> {
    for i in 0..ids(count)? {
        put(j, out.wrapping_add(16 * i), 0)?;
    }
    Ok(())
}

/// Type 6's `vt[+0x34]`, `0x002fe490`: for each 16-bit ID in turn, the
/// half extents times the sign vector at [`BOX_CORNERS`]` + 16 id`, its
/// `w` the ID with [`FEATURE_BITS`] (the ID read again after the store).
pub fn box_vertices(
    j: &mut Journal,
    this: u32,
    ids_at: u32,
    count: u32,
    out: u32,
    mxcsr: &mut u32,
) -> Result<(), Fallback> {
    let mut sse = sse(*mxcsr)?;
    for i in 0..ids(count)? {
        let id_at = ids_at.wrapping_add(2 * i);
        let slot = out.wrapping_add(16 * i);
        let corner = vec(j, BOX_CORNERS.wrapping_add(half(j, id_at)? << 4))?;
        let extents = vec(j, this.wrapping_add(0x10))?;
        let v = sse.mul(extents, corner);
        put(j, slot, v)?;
        let id = half(j, id_at)?;
        j.put(slot.wrapping_add(0xc), id | FEATURE_BITS).ok_or(Fallback::Memory)?;
    }
    *mxcsr = done(&sse)?;
    Ok(())
}

/// Type 8's `vt[+0x34]`, `0x002fd430`: for each 16-bit ID in turn, the
/// vertex's three words (block `id >> 2`, lane `id & 3`) to its slot of
/// `out`, one word at a time, then `w` the ID with [`FEATURE_BITS`].
pub fn convex_vertices(j: &mut Journal, this: u32, ids_at: u32, count: u32, out: u32) -> Result<(), Fallback> {
    for i in 0..ids(count)? {
        let id = half(j, ids_at.wrapping_add(2 * i))?;
        let slot = out.wrapping_add(16 * i);
        let blocks = word(j, this.wrapping_add(0x30))?;
        let at = blocks.wrapping_add(0x30 * (id >> 2)).wrapping_add(4 * (id & 3));
        for (k, off) in [0, 0x10, 0x20].into_iter().enumerate() {
            let v = word(j, at.wrapping_add(off))?;
            j.put(slot.wrapping_add(4 * k as u32), v).ok_or(Fallback::Memory)?;
        }
        j.put(slot.wrapping_add(0xc), id | FEATURE_BITS).ok_or(Fallback::Memory)?;
    }
    Ok(())
}

/// Type `0x18`'s `vt[+0x34]`, `0x001ee3d0`: from the last ID to the
/// first, the whole vertex `id` (`+0x20 + 16 id`) to its slot of `out`.
pub fn polygon_vertices(j: &mut Journal, this: u32, ids_at: u32, count: u32, out: u32) -> Result<(), Fallback> {
    for i in (0..ids(count)?).rev() {
        let id = half(j, ids_at.wrapping_add(2 * i))?;
        let v = vec(j, this.wrapping_add(id.wrapping_add(2) << 4))?;
        put(j, out.wrapping_add(16 * i), v)?;
    }
    Ok(())
}

/// Type `0x17`'s `vt[+0x34]`, `0x002dbdb0`: the child at `+0x30` fills
/// `out` through its own `vt[+0x34]` (`child`: the journal, the child,
/// its entry esp, the MXCSR and the x87 state), whatever the count; then each of the `count` vertices
/// (none when `count - 1` is below zero) has the offset at `+0x10` added,
/// all four lanes, with its `w` loaded on the x87 before the add and
/// stored back after it (`fld`, `fstp`: an SNaN comes back quiet).
///
/// `esp` is the entry stack pointer (at the return address). The query
/// reads no register it leaves.
#[allow(clippy::too_many_arguments)]
pub fn biped_vertices(
    j: &mut Journal,
    this: u32,
    _ids_at: u32,
    count: u32,
    out: u32,
    esp: u32,
    mxcsr: &mut u32,
    x: &mut X87Abi,
    child: impl FnOnce(&mut Journal, u32, u32, &mut u32, &mut X87Abi) -> Result<(), Fallback>,
) -> Result<(), Fallback> {
    masked(x)?;
    sse(*mxcsr)?;
    let (mut m, mut fx) = (*mxcsr, *x);
    let n = ids(count)?;
    let frame = esp.wrapping_sub(4) & !15;
    let shape = word(j, this.wrapping_add(biped_field::CHILD))?;
    // ecx, ebx, esi, edi saved, then out, count, ids and the return address.
    child(j, shape, frame.wrapping_sub(32), &mut m, &mut fx)?;
    masked(&fx)?;
    let mut sse = sse(m)?;
    for i in 0..n {
        let slot = out.wrapping_add(16 * i);
        let w = word(j, slot.wrapping_add(0xc))?;
        ok(abi::ld_f32(&mut fx, w))?;
        let v = vec(j, slot)?;
        let offset = vec(j, this.wrapping_add(biped_field::OFFSET))?;
        let moved = sse.add(v, offset);
        put(j, slot, moved)?;
        let (r, stored) = abi::st_f32(&fx, 0);
        ok(r)?;
        j.put(slot.wrapping_add(0xc), stored.value).ok_or(Fallback::Memory)?;
        abi::store_commit(&mut fx, stored.status, true);
    }
    let m = done(&sse)?;
    (*mxcsr, *x) = (m, fx);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mem::Words;
    use std::collections::HashMap;

    #[derive(Default)]
    struct Heap(HashMap<u32, u32>);

    impl Words for Heap {
        fn get(&self, addr: u32) -> Option<u32> {
            self.0.get(&addr).copied().or(Some(0))
        }
    }

    const SHAPE: u32 = 0x1000;
    const CHILD: u32 = 0x2000;
    const DIR: u32 = 0x3000;
    const OUT: u32 = 0x4000;
    const MXCSR: u32 = 0x1f80;

    fn put4(h: &mut Heap, at: u32, v: [f32; 4]) {
        for (i, x) in v.into_iter().enumerate() {
            h.0.insert(at + 4 * i as u32, x.to_bits());
        }
    }

    fn get4(j: &Journal, at: u32) -> [u32; 4] {
        std::array::from_fn(|i| j.get(at + 4 * i as u32).unwrap())
    }

    fn heap() -> Heap {
        let mut h = Heap::default();
        h.0.insert(LOWEST, f32::MIN.to_bits());
        h
    }

    fn fpu() -> X87Abi {
        let mut x = X87Abi::default();
        abi::init(&mut x);
        x.control = 0x027f;
        x
    }

    #[test]
    fn a_capsule_gives_the_end_the_direction_favours() {
        let mut h = heap();
        put4(&mut h, SHAPE + CAPSULE_A, [0.0, 0.0, -1.0, 0.25]);
        put4(&mut h, SHAPE + CAPSULE_B, [0.0, 0.0, 1.0, 0.25]);
        let mut cases = vec![([0.0, 0.0, -1.0, 0.0], CAPSULE_A, 0x3f00_0000), ([0.0, 0.0, 1.0, 0.0], CAPSULE_B, 0x3f00_0010)];
        // Perpendicular: exactly zero takes B; so does an unordered dot.
        cases.push(([1.0, 0.0, 0.0, 0.0], CAPSULE_B, 0x3f00_0010));
        cases.push(([0.0, 0.0, f32::NAN, 0.0], CAPSULE_B, 0x3f00_0010));
        for (d, end, id) in cases {
            put4(&mut h, DIR, d);
            let (mut m, mut x) = (MXCSR, fpu());
            let mut j = Journal::new(&h);
            assert_eq!(capsule(&mut j, SHAPE, DIR, OUT, &mut m, &mut x), Ok(id), "{d:?}");
            let mut want = get4(&Journal::new(&h), SHAPE + end);
            want[3] = id;
            assert_eq!(get4(&j, OUT), want);
            assert_eq!(x.tag, 0xffff, "the compare pops what it loaded");
        }
        // The NaN raised IE through the x87 compare.
        let (mut m, mut x) = (MXCSR, fpu());
        capsule(&mut Journal::new(&h), SHAPE, DIR, OUT, &mut m, &mut x).unwrap();
        assert_eq!(x.status & 1, 1);
        assert_eq!(capsule(&mut Journal::new(&h), SHAPE, DIR, OUT + 8, &mut m, &mut x), Err(Fallback::Memory));
        let mut unmasked = fpu();
        unmasked.control = 0x027e;
        assert_eq!(capsule(&mut Journal::new(&h), SHAPE, DIR, OUT, &mut m, &mut unmasked), Err(Fallback::Float));
    }

    #[test]
    fn a_biped_moves_the_childs_point_only_toward_its_offset() {
        let mut h = heap();
        put4(&mut h, SHAPE + biped_field::OFFSET, [0.0, 0.0, 0.5, 0.0]);
        h.0.insert(SHAPE + biped_field::CHILD, CHILD);
        let snan = 0x7f80_0001;
        for (dz, cc) in [(1.0f32, 0), (-1.0, LESS), (0.0, EQUAL)] {
            let moved = cc == 0;
            put4(&mut h, DIR, [0.0, 0.0, dz, 0.0]);
            let (mut m, mut x) = (MXCSR, fpu());
            let mut j = Journal::new(&h);
            let exit = biped(&mut j, SHAPE, DIR, OUT, 0x7f00_0000, &mut m, &mut x, |j, shape, esp, _, _| {
                assert_eq!((shape, esp), (CHILD, 0x7eff_fff0 - 28));
                put_vector(j, OUT, u128::from(snan) << 96 | u128::from(1.0f32.to_bits())).unwrap();
                Ok(Exit { eax: 0x3f00_0010, ecx: OUT, edx: 7 })
            })
            .unwrap();
            assert_eq!((exit.ecx, exit.edx, exit.eax >> 16), (0x7eff_ffec, 7, 0x3f00), "{dz}");
            let got = get4(&j, OUT);
            assert_eq!(got[2], if moved { 0.5f32.to_bits() } else { 0 }, "{dz}");
            assert_eq!(got[3], if moved { snan | 0x0040_0000 } else { snan }, "{dz}: w through the x87");
            assert_eq!(exit.eax & CC, cc, "{dz}");
        }
    }

    #[test]
    fn cached_ids_name_the_vertices() {
        let mut h = heap();
        put4(&mut h, SHAPE + CAPSULE_A, [0.0, 0.0, -1.0, 0.25]);
        put4(&mut h, SHAPE + CAPSULE_B, [0.0, 0.0, 1.0, 0.25]);
        // IDs 0x10 then 0: end B, then end A.
        h.0.insert(DIR, 0x0000_0010);
        let mut j = Journal::new(&h);
        capsule_vertices(&mut j, SHAPE, DIR, 2, OUT).unwrap();
        assert_eq!(get4(&j, OUT), [0, 0, 1.0f32.to_bits(), 0x3f00_0010]);
        assert_eq!(get4(&j, OUT + 0x10), [0, 0, (-1.0f32).to_bits(), 0x3f00_0000]);
        // A count below one reads nothing.
        let mut j = Journal::new(&h);
        capsule_vertices(&mut j, SHAPE, DIR, 0, OUT).unwrap();
        assert_eq!(get4(&j, OUT), [0; 4]);
        let v = SHAPE + structure::field::VERTICES;
        put4(&mut h, v + 0x20, [5.0, 6.0, 7.0, 2.0]);
        h.0.insert(DIR, 0x0002_0002);
        let mut j = Journal::new(&h);
        polygon_vertices(&mut j, SHAPE, DIR, 2, OUT).unwrap();
        assert_eq!(get4(&j, OUT + 0x10), get4(&j, v + 0x20));
        assert_eq!(polygon_vertices(&mut Journal::new(&h), SHAPE, DIR, 1, OUT + 8), Err(Fallback::Memory));
    }

    #[test]
    fn a_bipeds_cached_vertices_are_its_childs_moved_by_the_offset() {
        let mut h = heap();
        put4(&mut h, SHAPE + biped_field::OFFSET, [0.0, 0.0, 0.5, 2.0]);
        h.0.insert(SHAPE + biped_field::CHILD, CHILD);
        let snan = 0x7f80_0001;
        for count in [0u32, 2] {
            let (mut m, mut x) = (MXCSR, fpu());
            let mut j = Journal::new(&h);
            biped_vertices(&mut j, SHAPE, DIR, count, OUT, 0x7f00_0000, &mut m, &mut x, |j, shape, esp, _, _| {
                assert_eq!((shape, esp), (CHILD, 0x7eff_fff0 - 32));
                for i in 0..2 {
                    put_vector(j, OUT + 16 * i, u128::from(snan) << 96 | u128::from(1.0f32.to_bits())).unwrap();
                }
                Ok(())
            })
            .unwrap();
            for i in 0..2 {
                let got = get4(&j, OUT + 16 * i);
                let moved = i < count;
                assert_eq!(got[2], if moved { 0.5f32.to_bits() } else { 0 }, "{count} {i}");
                assert_eq!(got[3], if moved { snan | 0x0040_0000 } else { snan }, "{count} {i}: w through the x87");
            }
            assert_eq!(x.tag, 0xffff, "each load is stored and popped");
        }
        let mut x = fpu();
        let calls = |_: &mut Journal, _, _, _: &mut u32, _: &mut X87Abi| Ok(());
        let mut m = MXCSR;
        assert_eq!(biped_vertices(&mut Journal::new(&h), SHAPE, DIR, 1, OUT + 8, 0x7f00_0000, &mut m, &mut x, calls), Err(Fallback::Memory));
    }

    #[test]
    fn a_polygon_gives_its_first_farthest_vertex() {
        let mut h = heap();
        h.0.insert(SHAPE + structure::field::COUNT, 3);
        let v = SHAPE + structure::field::VERTICES;
        put4(&mut h, v, [1.0, 0.0, 0.0, 1.0]);
        put4(&mut h, v + 0x10, [0.0, 2.0, 0.0, 2.0]);
        put4(&mut h, v + 0x20, [0.0, 2.0, 0.0, 3.0]);
        put4(&mut h, DIR, [0.0, 1.0, 0.0, 0.0]);
        let mut m = MXCSR;
        let mut j = Journal::new(&h);
        let exit = polygon(&mut j, SHAPE, DIR, OUT, &mut m).unwrap();
        assert_eq!(exit, Exit { eax: OUT, ecx: SHAPE, edx: 3 });
        assert_eq!(get4(&j, OUT), get4(&Journal::new(&h), v + 0x10), "the first of two ties");
        // No vertices: vertex 0 all the same.
        h.0.insert(SHAPE + structure::field::COUNT, (-2i32) as u32);
        let mut j = Journal::new(&h);
        assert_eq!(polygon(&mut j, SHAPE, DIR, OUT, &mut m).map(|e| e.edx), Ok((-2i32) as u32));
        assert_eq!(get4(&j, OUT), get4(&Journal::new(&h), v));
        assert_eq!(polygon(&mut Journal::new(&h), SHAPE, DIR + 4, OUT, &mut m), Err(Fallback::Memory));
    }
}

/// Address of the inline collision spheres in a capsule or multisphere shape.
pub fn collision_spheres(shape: u32) -> u32 {
    shape.wrapping_add(CAPSULE_A)
}
