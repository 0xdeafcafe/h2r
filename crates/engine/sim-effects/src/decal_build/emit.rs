//! Emit (`0x180d80`): one link's clipped polygons into the store
//! (docs/engine/sim-effects/decal-builder-port.md, "The 18 functions"). In
//! retail order:
//!
//! 1. The refusals: no polygon or no vertex in the work list, no cluster.
//! 2. The lift: when the covered surfaces' normals spread no more than
//!    [`constants::HALF`] on every axis, the quads move [`constants::LIFT`]
//!    along their mean normal (normalised as the leaf `0x30bf0` does).
//! 3. The quad count, `(n - 1) / 2` a polygon, and the allocation of 64
//!    bytes a quad ([`Allocator::allocate`], `0x13d370`).
//! 4. The root record ([`Decals::record_new`]: the keep draw and any trim
//!    draws), then the allocation's vertex space ([`Allocator::vertex_space`],
//!    `0x439d0`). A failure of either releases the allocation.
//! 5. The shade, for a tag of layer 0 or 1: [`DecalShade::shade`]
//!    (`surface_shade`, `0x0d47d0`) and its luminance when it answers lit.
//! 6. Each vertex: the texture coordinates through the sprite rectangle,
//!    held to `[0, 1]`, packed with the shade ([`pack_vertex_word`],
//!    `0x180c60`); the position lifted; the greatest squared distance from
//!    the placement kept.
//! 7. The record: position, tick, image, the lifetime and decay draws (when
//!    the cache has none), quads, the tag, the colour draw and the colour
//!    (`0x131c20` and its leaves `0x1318d0`, `0x131a00`, then `0x131ed0`,
//!    absorbed here) with its opacity byte set.
//! 8. Each polygon fanned into quads `(v0, vj, vj+1, vj+2)` in the vertex
//!    space, the last of an odd polygon closing on `v0`; each quad's
//!    vertices moved by the object matrix when there is one.
//! 9. The cache's byte set to the tag's flag bit 0, then the spread
//!    ([`Decals::spread_clusters`]) by the greatest squared distance.
//!
//! It returns the tag's next link, and writes into the store, not guest
//! memory. Floats follow decal-builder-port.md "Float rules": SSE on
//! [`sim_core::det::Fp`] in instruction order with each instruction's
//! operand order, the x87 sequences (the normalise, the draws, the colour
//! pack) on [`sim_core::det::X87`]; `cvttss2si` and `cmpss` on the `simd`
//! model under the guest's MXCSR.

use sim_core::det::Fp;

use super::{Basis, DecalRng, DecalWorld, DrawCache, Fpu, Frame, Placement, Refusal, WorkList, above, below, equal, tuning};
use crate::decals::{Allocator, Decals, NONE};

#[cfg(test)]
mod tests;

/// The image's floats emit and its absorbed leaves read, beside the
/// builder's [`tuning`].
pub mod constants {
    /// `0.5`, `[0x45dbbc]`: the widest normal spread on an axis that still
    /// lifts the quads; in the colour interpolation, the hue distance past
    /// which the short way round is the wrap.
    pub const HALF: u32 = 0x3f00_0000;
    /// `1/256`, `[0x45dfa0]`: how far the quads move along the mean normal.
    pub const LIFT: u32 = 0x3b80_0000;
    /// `0.299`, `0.587`, `0.114`, `[0x45dcb4]`, `[0x45dcb8]`, `[0x45dcbc]`:
    /// the shade's luminance weights, red, green, blue.
    pub const LUMA: [u32; 3] = [0x3e99_1687, 0x3f16_45a2, 0x3de9_78d5];
    /// `1023.5`, `[0x45de2c]`: the packed word's two 11-bit lanes.
    pub const PACK_UV: u32 = 0x447f_e000;
    /// `511.5`, `[0x45de28]`: the packed word's 10-bit lane.
    pub const PACK_SHADE: u32 = 0x43ff_c000;
    /// `6.0`, `[0x45dbfc]`: the hue's sextants.
    pub const SIX: u32 = 0x40c0_0000;
    /// `2.0`, `[0x45dc0c]`, and `4.0`, `[0x45dc10]`: the hue's offsets when
    /// green or blue is the greatest channel.
    pub const TWO: u32 = 0x4000_0000;
    pub const FOUR: u32 = 0x4080_0000;
    /// `1/6`, `[0x45dca8]`.
    pub const SIXTH: u32 = 0x3e2a_aaab;
    /// `255.0`, `[0x45dc38]`: the colour pack's scale.
    pub const BYTE_SCALE: u32 = 0x437f_0000;

    /// Each constant with the address retail reads it from, for a check
    /// against the image.
    pub const IMAGE: [(u32, u32); 12] = [
        (0x0045_dbbc, HALF),
        (0x0045_dfa0, LIFT),
        (0x0045_dcb4, LUMA[0]),
        (0x0045_dcb8, LUMA[1]),
        (0x0045_dcbc, LUMA[2]),
        (0x0045_de2c, PACK_UV),
        (0x0045_de28, PACK_SHADE),
        (0x0045_dbfc, SIX),
        (0x0045_dc0c, TWO),
        (0x0045_dc10, FOUR),
        (0x0045_dca8, SIXTH),
        (0x0045_dc38, BYTE_SCALE),
    ];
}

use constants::{BYTE_SCALE, FOUR, HALF, LIFT, LUMA, PACK_SHADE, PACK_UV, SIX, SIXTH, TWO};

/// Bytes of a quad in the vertex pool: four vertices of a position and the
/// packed word.
pub const QUAD_BYTES: usize = 64;
/// Bytes of one vertex.
pub const VERTEX_BYTES: usize = 16;
/// The opacity byte (`+0x27`) emit sets over the packed colour.
pub const OPAQUE: u32 = 0xff00_0000;

/// What `surface_shade` (`0x0d47d0`) leaves: the colour it writes into
/// emit's frame and its AL.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shade {
    /// Red, green, blue (`f32` bits): the default `[[0x4686d4]+4]`, or the
    /// lightmap's sample under the placement, each channel held to `[0, 1]`.
    pub colour: [u32; 3],
    /// AL. Retail's is 0 on every path (`xor al,al` at `0x0d481b`), so the
    /// colour is never read and emit's shade stays 1.
    pub lit: bool,
}

/// The shade under a placement: `engine::sim_lightmap::decal` on a game,
/// a fixture in tests.
pub trait DecalShade {
    fn shade(&self, placement: &Placement) -> Shade;
}

/// What `add_chain` passes emit for one link, besides the frame, the work
/// list and the draw cache.
#[derive(Clone, Copy, Debug)]
pub struct EmitArgs<'a> {
    /// The link's `deca` tag datum (stack 1): [`DecalWorld::decal_tag`]'s key,
    /// stored whole in the record's `+0x2c`.
    pub tag: u32,
    /// Stack 2: its position (`+8`) and cluster (`+0x20`).
    pub placement: &'a Placement,
    /// Stack 0: the object matrix the quads are moved by; `None` for the
    /// level.
    pub matrix: Option<&'a Basis>,
    /// Stack 3: a scenario decal, whose root is permanent and draws no keep
    /// word.
    pub forced: bool,
}

/// `DECAL_EMIT` (`0x180d80`): the tag's next link (`deca +0xc`), or the
/// refusal. A refusal after the allocation has released it (and with it
/// any record made, through the owner callback).
#[allow(clippy::too_many_arguments)]
pub fn emit<W: DecalWorld + DecalShade + ?Sized>(
    world: &W,
    decals: &mut Decals,
    pool: &mut dyn Allocator,
    rng: &mut DecalRng,
    fpu: &mut Fpu,
    args: &EmitArgs<'_>,
    frame: &Frame,
    work: &WorkList,
    cache: &mut DrawCache,
) -> Result<u32, Refusal> {
    // `0x180d92..0x180dc7`: the counts are retail's `i16` words, which the
    // work list's limits keep positive.
    if work.polygons.is_empty() || work.vertices.is_empty() {
        return Err(Refusal::EmptyWorkList);
    }
    let placement = args.placement;
    if placement.cluster.is_none() {
        return Err(Refusal::NoCluster);
    }
    let Some(tag) = world.decal_tag(args.tag) else {
        return logging::gap!(Err(Refusal::Unresolved), "decal emit: tag {:#010x} does not resolve (0x180df7 reads it)", args.tag);
    };
    let lift = lift(fpu, frame);

    let mut quads: i32 = 0;
    let mut covered: usize = 0;
    for &n in &work.polygons {
        let n = i32::from(n as i16);
        quads = quads.wrapping_add((n - 1) / 2);
        covered += n.max(0) as usize;
    }
    if covered > work.vertices.len() {
        // Retail fans whatever its stack holds past the vertices.
        return logging::gap!(
            Err(Refusal::Unresolved),
            "decal emit: the work list's polygons cover {covered} vertices and it holds {} (0x181390 reads past them)",
            work.vertices.len()
        );
    }
    // `movsx eax, word [esp+0x14]`, `shl eax, 6`.
    let bytes = (i32::from(quads as i16) << 6) as u32;
    let allocation = pool.allocate(bytes);
    if allocation == NONE {
        return Err(Refusal::NoVertexSpace);
    }
    let handle = decals.record_new(rng, NONE, allocation, placement.cluster, tag.layer as i16, args.forced);
    if handle == NONE {
        decals.release(pool, allocation);
        return Err(Refusal::NoRecord);
    }
    let Some(base) = pool.vertex_space(allocation) else {
        decals.release(pool, allocation);
        return Err(Refusal::NoVertexSpace);
    };
    let end = base.saturating_add(quads.max(0) as usize * QUAD_BYTES);
    if end > decals.vertices().len() {
        decals.release(pool, allocation);
        return logging::gap!(
            Err(Refusal::NoVertexSpace),
            "decal emit: allocation {allocation:#x} at {base:#x} for {quads} quads runs past the {:#x}-byte pool (0x181390 writes past it)",
            decals.vertices().len()
        );
    }

    // `0x180f98..0x181010`.
    let mut shade = tuning::UNIT;
    if tag.layer == 0 || tag.layer == 1 {
        let s = world.shade(placement);
        if s.lit {
            let [r, g, b] = s.colour;
            let sse = &mut fpu.sse;
            let t = sse.mul(g, LUMA[1]);
            let u = sse.mul(b, LUMA[2]);
            let t = sse.add(t, u);
            let u = sse.mul(r, LUMA[0]);
            shade = sse.add(t, u);
        }
    }

    // `0x181040..0x1811dc`.
    let rect = frame.rect;
    let p = placement.position;
    let mut built: Vec<[u32; 4]> = Vec::with_capacity(work.vertices.len());
    let mut radius_sq = tuning::ZERO;
    for (i, w) in work.vertices.iter().enumerate() {
        let u = coordinate(&mut fpu.sse, rect[0], rect[1], w.u);
        let v = coordinate(&mut fpu.sse, rect[2], rect[3], w.v);
        let word = pack_vertex_word(fpu, [u, v, shade]);
        let s = &mut fpu.sse;
        let y = s.add(w.position[1], lift[1]);
        let x = s.add(w.position[0], lift[0]);
        let z = s.add(w.position[2], lift[2]);
        built.push([x, y, z, word]);
        let dy = s.sub(y, p[1]);
        let dz = s.sub(z, p[2]);
        let dx = s.sub(x, p[0]);
        let yy = s.mul(dy, dy);
        let zz = s.mul(dz, dz);
        let sum = s.add(zz, yy);
        let xx = s.mul(dx, dx);
        let d2 = s.add(sum, xx);
        if i == 0 || above(s.comiss(d2, radius_sq)) {
            radius_sq = d2;
        }
    }

    // `0x1811ea..0x181338`.
    let tick = match world.time() {
        Some(t) => t.tick as u32,
        None => logging::gap!(0, "decal emit: no game time (0x181207 reads [[0x510c54]+8])"),
    };
    if !cache.drawn {
        let x = &fpu.x87;
        let unit = rng.unit(x);
        cache.lifetime = x.store32(unit);
        let unit = rng.unit(x);
        cache.decay = x.store32(unit);
    }
    let s = &mut fpu.sse;
    let t = s.sub(tag.lifetime[1], tag.lifetime[0]);
    let t = s.mul(t, cache.lifetime);
    let lifetime = s.add(t, tag.lifetime[0]);
    let t = s.sub(tag.decay[1], tag.decay[0]);
    let t = s.mul(t, cache.decay);
    let decay = s.add(t, tag.decay[0]);
    if !cache.drawn {
        let x = &fpu.x87;
        let unit = rng.unit(x);
        cache.colour = x.store32(unit);
    }
    let mode = (u32::from(tag.flags as u8) >> 1) & 3;
    let rgb = interpolate_colour(fpu, mode, tag.colour[0], tag.colour[1], cache.colour);
    let colour = pack_colour(fpu, rgb) | OPAQUE;
    {
        let rec = decals.record_mut(handle);
        rec.position = placement.position;
        rec.tick = tick;
        rec.image = frame.image as u8;
        rec.lifetime = lifetime;
        rec.quads = quads as u16;
        rec.decay = decay;
        rec.bitmap = args.tag;
        rec.colour = colour;
    }

    // `0x181351..0x18178c`.
    let mut at = base;
    let mut first = 0usize;
    for &n in &work.polygons {
        let n = i32::from(n as i16);
        let mut j = 1;
        while n > 2 && j + 1 < n {
            let fourth = if j + 2 < n { first + j as usize + 2 } else { first };
            let quad = [built[first], built[first + j as usize], built[first + j as usize + 1], built[fourth]];
            for v in quad {
                let v = match args.matrix {
                    Some(m) => transform(&mut fpu.sse, m, v),
                    None => v,
                };
                put(decals.vertices_mut(), at, v);
                at += VERTEX_BYTES;
            }
            j += 2;
        }
        first += n.max(0) as usize;
    }

    // `0x181792..0x1817b9`.
    cache.drawn = tag.flags as u8 & 1 != 0;
    decals.spread_clusters(world, fpu, placement, radius_sq, handle);
    Ok(tag.next)
}

/// `0x180dd4..0x180ee0`: the lift, zero unless every axis's normal spread
/// (greatest less least) is at most [`HALF`]; then the sum of the two,
/// normalised, times [`LIFT`].
fn lift(fpu: &mut Fpu, frame: &Frame) -> [u32; 3] {
    let r = &frame.normal_range;
    let s = &mut fpu.sse;
    for axis in r {
        let spread = s.sub(axis[1], axis[0]);
        if below(s.comiss(HALF, spread)) {
            return [tuning::ZERO; 3];
        }
    }
    let mut n = [s.add(r[0][1], r[0][0]), s.add(r[1][1], r[1][0]), s.add(r[2][1], r[2][0])];
    normalise(fpu, &mut n);
    let s = &mut fpu.sse;
    [s.mul(n[0], LIFT), s.mul(n[1], LIFT), s.mul(n[2], LIFT)]
}

/// `0x30bf0`, absorbed: `v` scaled by its inverse length, the length on
/// the x87 (`(x^2 + y^2) + z^2`), stored; untouched when the unrounded
/// magnitude is below [`tuning::CLOSE`].
pub fn normalise(fpu: &mut Fpu, v: &mut [u32; 3]) {
    let x = &fpu.x87;
    let (a, b, c) = (x.load32(v[0]), x.load32(v[1]), x.load32(v[2]));
    let sum = x.add(x.add(x.mul(a, a), x.mul(b, b)), x.mul(c, c));
    let len = x.sqrt(sum);
    let len32 = x.store32(len);
    if above(x.compare(x.load32(tuning::CLOSE), x.abs(len), false)) {
        return;
    }
    let s = &mut fpu.sse;
    let inv = s.div(tuning::UNIT, len32);
    let nx = s.mul(v[0], inv);
    let ny = s.mul(inv, v[1]);
    let nz = s.mul(inv, v[2]);
    *v = [nx, ny, nz];
}

/// `0x18104c..0x1810c4` (and `0x1810ca..0x18113b` for v): `(hi - lo) * t +
/// lo`, 0 when below 0, 1 when above 1. Retail computes it again for each
/// compare it passes; so does this.
fn coordinate(s: &mut Fp, lo: u32, hi: u32, t: u32) -> u32 {
    let at = |s: &mut Fp| {
        let d = s.sub(hi, lo);
        let d = s.mul(d, t);
        s.add(d, lo)
    };
    let c = at(s);
    if above(s.comiss(tuning::ZERO, c)) {
        return tuning::ZERO;
    }
    let c = at(s);
    if above(s.comiss(c, tuning::UNIT)) {
        return tuning::UNIT;
    }
    at(s)
}

/// `0x181479..0x18173b` for one vertex: scaled first unless the scale is
/// exactly 1, then through the matrix's axes and position.
fn transform(s: &mut Fp, m: &Basis, v: [u32; 4]) -> [u32; 4] {
    let [mut x, mut y, mut z, word] = v;
    if !equal(s.ucomiss(m.scale, tuning::UNIT)) {
        x = s.mul(m.scale, x);
        y = s.mul(m.scale, y);
        z = s.mul(m.scale, z);
    }
    let a = s.mul(m.up[0], z);
    let b = s.mul(y, m.left[0]);
    let a = s.add(a, b);
    let b = s.mul(m.forward[0], x);
    let a = s.add(a, b);
    let nx = s.add(a, m.position[0]);
    let a = s.mul(m.forward[1], x);
    let b = s.mul(m.up[1], z);
    let a = s.add(a, b);
    let b = s.mul(m.left[1], y);
    let a = s.add(a, b);
    let ny = s.add(a, m.position[1]);
    let a = s.mul(m.forward[2], x);
    let b = s.mul(m.up[2], z);
    let a = s.add(a, b);
    let b = s.mul(m.left[2], y);
    let a = s.add(a, b);
    let nz = s.add(a, m.position[2]);
    [nx, ny, nz, word]
}

fn put(pool: &mut [u8], at: usize, v: [u32; 4]) {
    for (k, w) in v.into_iter().enumerate() {
        pool[at + 4 * k..at + 4 * k + 4].copy_from_slice(&w.to_le_bytes());
    }
}

/// An SSE instruction outside [`Fp`]'s arithmetic, on the `simd` model:
/// run with every exception masked so it completes, then the flags it
/// raised given to [`Fp::raise`] (which refuses an unmasked one as the
/// guest's `#XM` would).
fn sse_model<T>(fpu: &mut Fpu, op: impl FnOnce(&mut u32) -> Result<T, simd::Xm>) -> T {
    let before = fpu.sse.mxcsr().unwrap_or(0x1f80) | (0x3f << simd::MASK_SHIFT);
    let mut m = before;
    let Ok(r) = op(&mut m) else { unreachable!("decal emit: an SSE instruction refused with every exception masked") };
    fpu.sse.raise((m ^ before) & 0x3f);
    r
}

/// `cvttss2si`: toward zero; `0x8000_0000` and IE for a NaN or a value
/// past the `i32` range; PE when inexact.
pub fn cvttss2si(fpu: &mut Fpu, x: u32) -> i32 {
    sse_model(fpu, |m| simd::cvttss2si(m, x)) as i32
}

/// `cmpss a, b, pred` (`cmpltss` 1, `cmpneqss` 4): whether lane 0 is all
/// ones.
fn cmpss(fpu: &mut Fpu, a: u32, b: u32, pred: u8) -> bool {
    sse_model(fpu, |m| simd::cmpss(m, u128::from(a), b, pred)) as u32 != 0
}

/// One lane of [`pack_vertex_word`]: held to `[-1, 1]` (a NaN passes),
/// times `scale`, then floored as `0x180ca5..0x180cc1` floors: truncated,
/// less one when the truncation is not exact and the value is negative.
fn pack_lane(fpu: &mut Fpu, c: u32, scale: u32) -> u32 {
    let s = &mut fpu.sse;
    let c = if above(s.comiss(tuning::NEG_UNIT, c)) {
        tuning::NEG_UNIT
    } else if above(s.comiss(c, tuning::UNIT)) {
        tuning::UNIT
    } else {
        c
    };
    let x = s.mul(c, scale);
    let i = cvttss2si(fpu, x);
    let fi = fpu.cvtsi2ss(i);
    let inexact = cmpss(fpu, fi, x, 4);
    let negative = cmpss(fpu, x, tuning::ZERO, 1);
    i.wrapping_sub(i32::from(inexact && negative)) as u32
}

/// `0x180c60` (`edx` the three floats, `eax` out): `(u, v, shade)` held to
/// `[-1, 1]` and floored as 11:11:10 signed lanes, u in the low 11 bits,
/// v the next 11, the shade the top 10 (`NORMPACKED3`, which the draw binds
/// at `+12`). Emit's u and v are already in `[0, 1]`, so their lanes hold
/// 0 to 1023, and its shade 0 to 511.
pub fn pack_vertex_word(fpu: &mut Fpu, uvs: [u32; 3]) -> u32 {
    let u = pack_lane(fpu, uvs[0], PACK_UV) & 0x7ff;
    let v = pack_lane(fpu, uvs[1], PACK_UV) & 0x7ff;
    let s = pack_lane(fpu, uvs[2], PACK_SHADE);
    (((s << 11) | v) << 11) | u
}

/// `0x1318d0` (`ecx` in, `edx` out): red, green, blue to hue (`[0, 1)`
/// sextants over six), saturation and value. Hue and saturation are 0 for
/// a grey.
pub fn rgb_to_hsv(s: &mut Fp, c: [u32; 3]) -> [u32; 3] {
    let [r, g, b] = c;
    let gb_max = if above(s.comiss(g, b)) { g } else { b };
    let max = if above(s.comiss(r, gb_max)) {
        r
    } else if above(s.comiss(g, b)) {
        g
    } else {
        b
    };
    let gb_min = if above(s.comiss(g, b)) { b } else { g };
    let min = if above(s.comiss(r, gb_min)) {
        if above(s.comiss(g, b)) { b } else { g }
    } else {
        r
    };
    let delta = s.sub(max, min);
    let sat = if equal(s.ucomiss(max, tuning::ZERO)) { tuning::ZERO } else { s.div(delta, max) };
    if equal(s.ucomiss(sat, tuning::ZERO)) {
        return [tuning::ZERO, sat, max];
    }
    let h = if equal(s.ucomiss(r, max)) {
        let t = s.sub(g, b);
        s.div(t, delta)
    } else if equal(s.ucomiss(g, max)) {
        let t = s.sub(b, r);
        let t = s.div(t, delta);
        s.add(t, TWO)
    } else {
        let t = s.sub(r, g);
        let t = s.div(t, delta);
        s.add(t, FOUR)
    };
    let h = s.mul(h, SIXTH);
    let h = if above(s.comiss(tuning::ZERO, h)) { s.add(h, tuning::UNIT) } else { h };
    [h, sat, max]
}

/// `0x131a00` (`edx` in, `ecx` out): hue, saturation, value back to red,
/// green, blue. The sextant indexes a six-entry jump table (`0x131b00`)
/// unchecked; a hue of 1 or a NaN would jump outside it, a named gap here
/// that answers grey.
pub fn hsv_to_rgb(fpu: &mut Fpu, hsv: [u32; 3]) -> [u32; 3] {
    let [h, sat, v] = hsv;
    let s = &mut fpu.sse;
    let grey = equal(s.ucomiss(sat, tuning::ZERO));
    let h6 = s.mul(h, SIX);
    if grey {
        return [v, v, v];
    }
    let mut i = cvttss2si(fpu, h6);
    let fi = fpu.cvtsi2ss(i);
    if above(fpu.sse.comiss(fi, h6)) {
        i = i.wrapping_sub(1);
    }
    let fi = fpu.cvtsi2ss(i);
    let s = &mut fpu.sse;
    let f = s.sub(h6, fi);
    let sf = s.mul(sat, f);
    let q = s.sub(tuning::UNIT, sf);
    let q = s.mul(q, v);
    let p = s.sub(tuning::UNIT, sat);
    let p = s.mul(p, v);
    let t = s.sub(tuning::UNIT, f);
    let t = s.mul(t, sat);
    let t = s.sub(tuning::UNIT, t);
    let t = s.mul(t, v);
    match i {
        0 => [v, t, p],
        1 => [q, v, p],
        2 => [p, v, t],
        3 => [p, q, v],
        4 => [t, p, v],
        5 => [v, p, q],
        _ => logging::gap!([v, v, v], "decal emit: hue {h:#010x} gives sextant {i}, past the jump table at 0x131b00 (0x131a8c)"),
    }
}

/// `0x131c20` (`eax` mode, `ecx` `lo`, `esi` `hi`, `xmm5` `t`, `edi` out):
/// `lo (1 - t) + hi t` per channel; with mode bit 0, in hue, saturation and
/// value instead, the hue going the short way round unless mode bit 1 asks
/// for the long way (the two hues more than [`HALF`] apart is the wrap).
pub fn interpolate_colour(fpu: &mut Fpu, mode: u32, lo: [u32; 3], hi: [u32; 3], t: u32) -> [u32; 3] {
    let s = &mut fpu.sse;
    let rest = s.sub(tuning::UNIT, t);
    if mode & 1 == 0 {
        let mut out = [0; 3];
        for (k, o) in out.iter_mut().enumerate() {
            let a = s.mul(lo[k], rest);
            let b = s.mul(hi[k], t);
            *o = s.add(a, b);
        }
        return out;
    }
    let a = rgb_to_hsv(s, lo);
    let b = rgb_to_hsv(s, hi);
    let x = &fpu.x87;
    let apart = x.abs(x.sub(x.load32(a[0]), x.load32(b[0])));
    let wraps = above(x.compare(apart, x.load32(HALF), false));
    let s = &mut fpu.sse;
    let (mut ha, mut hb) = (a[0], b[0]);
    if wraps != ((mode >> 1) & 1 != 0) {
        if above(s.comiss(hb, ha)) {
            ha = s.add(ha, tuning::UNIT);
        } else {
            hb = s.add(hb, tuning::UNIT);
        }
    }
    let x0 = s.mul(ha, rest);
    let x1 = s.mul(hb, t);
    let mut h = s.add(x0, x1);
    if above(s.comiss(h, tuning::UNIT)) {
        h = s.sub(h, tuning::UNIT);
    }
    let x0 = s.mul(a[1], rest);
    let x1 = s.mul(b[1], t);
    let sat = s.add(x0, x1);
    let x0 = s.mul(a[2], rest);
    let x1 = s.mul(b[2], t);
    let v = s.add(x0, x1);
    hsv_to_rgb(fpu, [h, sat, v])
}

/// `0x131ed0`, absorbed: each channel times [`BYTE_SCALE`] on the x87,
/// `fistp`'d under the control word (blue first), masked to a byte and
/// packed `r << 16 | g << 8 | b`; no clamp and no alpha.
pub fn pack_colour(fpu: &Fpu, c: [u32; 3]) -> u32 {
    let x = &fpu.x87;
    let k = x.load32(BYTE_SCALE);
    let r = x.mul(x.load32(c[0]), k);
    let g = x.mul(x.load32(c[1]), k);
    let b = x.mul(x.load32(c[2]), k);
    let b = x.fist32(b) as u32 & 0xff;
    let g = x.fist32(g) as u32 & 0xff;
    let r = x.fist32(r) as u32 & 0xff;
    (r << 16) | (g << 8) | b
}
