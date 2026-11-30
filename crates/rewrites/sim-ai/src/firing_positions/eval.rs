//! Firing positions, evaluation (lane 14): `26c120` to `26d570`, but for `26c590`, `26ccb0` and `26d570`.
//!
//! `26c590` and `26ccb0` are the path lane's traces (`x::path`); `26d570` is not ported yet.
//! The rows of this module are in `PORTS` as `firing_positions::eval`.

use sim_world::Handle;

use crate::cx::AiCx;
use crate::entry::{Entry, Port};
use crate::fp;
use crate::fx::{self, Fx};
use crate::l2::{self, NONE, rd8, rd32, wr8, wr16, wr32};
use crate::path::gm;
use crate::path::smooth::{TraceHit, TraceTo};
use crate::records::FiringSet;
use crate::{perception, x};

/// Guest address to Rust path, one row per ported function of this module.
pub const PORTS: &[Port] = &[
    (0x26c120, "firing_positions::eval::f26c120"),
    (0x26c240, "firing_positions::eval::f26c240"),
    (0x26c2d0, "firing_positions::eval::f26c2d0"),
    (0x26c380, "firing_positions::eval::f26c380"),
    (0x26c4e0, "firing_positions::eval::f26c4e0"),
    (0x26cbe0, "firing_positions::eval::f26cbe0"),
    (0x26d0e0, "firing_positions::eval::f26d0e0"),
    (0x26d100, "firing_positions::eval::f26d100"),
    (0x26d290, "firing_positions::eval::f26d290"),
    (0x26d370, "firing_positions::eval::f26d370"),
    (0x26d3f0, "firing_positions::eval::f26d3f0"),
    (0x26d500, "firing_positions::eval::f26d500"),
];

/// Functions of this module called from outside the AI.
pub const ENTRIES: &[Entry] = &[];

/// `[0x45dbdc]`: `1e-4`, the shortest length the traces normalise.
const EPSILON: u32 = 0x38d1_b717;
/// `[0x4687b0]`'s vector: up.
const UP: [f32; 3] = fp::UP;

/// `26c120` (`eax` an actor): whether the actor can report a notice (`al`). One that is not driving
/// (byte `+0x229` clear) and holds no object (`+0x26c` none) with a unit (`+0x18`) is asked at `26be60`
/// when the unit is a biped (header kind 0); every other actor can.
pub async fn f26c120(cx: &mut AiCx<'_>, actor: Handle) -> bool {
    let (flag, held, unit) = {
        let b = &cx.actor(actor).bytes;
        (rd8(b, 0x229), rd32(b, 0x26c), rd32(b, 0x18))
    };
    if flag != 0 || held != NONE || unit == NONE {
        return true;
    }
    if cx.obj(unit).kind != 0 {
        return true;
    }
    x::ai::f26be60(cx, unit).await
}

/// `26c240` (`eax` an observation block of `0x6a` bytes, `ecx` an object): the block's firing-position
/// fields. With an actor behind the object (`1e3480`) the actor takes its place (`26c180`) and the block's
/// word `+0x44` and point `+0x48` are the actor's `+0x28c` and `+0x27c`. Without, the place of the block's
/// object (`+0x3c`, else the given one) is made into them (`26bfa0`).
pub async fn f26c240(cx: &mut AiCx<'_>, block: &mut [u8], object: u32) {
    let owner = x::ai::f1e3480(cx, object).await;
    if owner != NONE {
        let actor = Handle::from_raw(owner);
        x::ai::f26c180(cx, actor).await;
        let a = &cx.actor(actor).bytes;
        wr32(block, 0x44, rd32(a, 0x28c));
        block[0x48..0x58].copy_from_slice(&a[0x27c..0x28c]);
        return;
    }
    let held = rd32(block, 0x3c);
    let place = if held != NONE { held } else { object };
    let point = [0, 4, 8, 12].map(|o| rd32(block, 0x48 + o));
    let (word, point) = x::ai::f26bfa0_with(cx, place, rd32(block, 0x44), point).await;
    wr32(block, 0x44, word);
    for (i, w) in point.iter().enumerate() {
        wr32(block, 0x48 + 4 * i, *w);
    }
}

/// `26c2d0` (`eax` a prop reference): the reference's observation (`25d690`) takes its firing position
/// once (byte `+0x58`). A reference of kind 1 or 2 takes it from its object (`26c240`) when the object
/// may be aimed at (`26be90`) or the observation has none yet; any other kind, when it has none, takes
/// the cast down from its point (`26d100`, from `+4`; the sector to `+0x44`, the point to `+0x48`).
/// Retail also asks `1fa7f0` for the structure bsp there and does not use it; the call is left out.
pub async fn f26c2d0(cx: &mut AiCx<'_>, reference: u32) {
    let (kind, object) = {
        let r = l2::prop_ref(&cx.ai, reference);
        (r.o24(), r.object())
    };
    let obs = perception::f25d690(cx, reference);
    let taken = rd8(obs.bytes(&cx.ai), 0x58) != 0;
    if (1..=2).contains(&kind) {
        if !perception::f26be90(cx, object) && taken {
            return;
        }
        let mut block = obs.bytes(&cx.ai).to_vec();
        f26c240(cx, &mut block, object).await;
        let b = obs.bytes_mut(&mut cx.ai);
        b[0x44..0x58].copy_from_slice(&block[0x44..0x58]);
        wr8(b, 0x58, 1);
        return;
    }
    if taken {
        return;
    }
    let (origin, out) = {
        let b = obs.bytes(&cx.ai);
        ([0, 4, 8].map(|o| rd32(b, 4 + o)), [0, 4, 8, 12].map(|o| rd32(b, 0x48 + o)))
    };
    let (sector, out) = cast(cx, UP, origin, Some(out)).await;
    let b = obs.bytes_mut(&mut cx.ai);
    wr32(b, 0x44, sector);
    if let Some(out) = out {
        for (i, w) in out.iter().enumerate() {
            wr32(b, 0x48 + 4 * i, *w);
        }
    }
    wr8(b, 0x58, 1);
}

/// The arguments of `26c380` in the order retail takes them.
#[derive(Clone, Copy, Debug)]
pub struct Cross {
    /// `cl`: a clear byte takes the second slot of the pair at the link.
    pub flag: bool,
    /// `edx`: the pathfinding element (a guest address).
    pub net: u32,
    /// `edi`: the point the ray starts at.
    pub from: [f32; 3],
    /// Stack 0, 1: the words the record keeps (`+0x10`) and the link number the sector is looked up by.
    pub a: u32,
    pub b: u32,
    /// Stack 2: the ray's direction (two floats).
    pub dir: [f32; 2],
    /// Stack 3 is not null: the sector is wanted.
    pub want_sector: bool,
    /// Stack 4: at most zero, else the cross answers none.
    pub lo: f32,
    /// Stack 5: at least zero, else the cross answers none.
    pub hi: f32,
    /// Stack 6, 7: the segment's end and start (two floats each).
    pub end: [f32; 2],
    pub base: [f32; 2],
}

/// What `26c380` writes when it answers true: the record (stack 8: `+0` the open byte, `+4` the point,
/// `+0x10`, `+0x14` the two words, `+0x18` the distance) and the sector word (stack 3).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CrossOut {
    pub open: u8,
    pub a: u32,
    pub b: u32,
    pub point: [f32; 3],
    pub t: f32,
    pub sector: Option<u32>,
}

/// `26c380` (see [`Cross`]): where a ray from a point meets a segment of a link, and whether the link is open
/// there. `None` is `al` clear, with nothing written. The sector of the link (the word of the table at `[net +
/// 0xc] + 0xc`, the second slot of the pair when `flag` is clear) is open when its record's word (`[net + 4]`,
/// eight bytes a sector) has bit 0 clear, or bits 0 and 1 set with the gate shut (`1fa6b0`); a none sector is
/// open. The distance is clamped to zero from below; a segment parallel to the ray (a zero cross) answers
/// the point itself.
pub async fn f26c380(cx: &mut AiCx<'_>, c: &Cross) -> Option<CrossOut> {
    if !(c.hi >= 0.0) || !(c.lo <= 0.0) {
        return None;
    }
    let slot = u32::from(!c.flag).wrapping_add(c.b.wrapping_mul(8));
    let table = gm::r32(cx, c.net.wrapping_add(0xc));
    let sector = u32::from(gm::r16(cx, table.wrapping_add(slot.wrapping_mul(2)).wrapping_add(0xc)));
    let open = if sector == 0xffff {
        1
    } else {
        let records = gm::r32(cx, c.net.wrapping_add(4));
        let word = gm::r16(cx, records.wrapping_add(sector.wrapping_mul(8)));
        if word & 1 == 0 {
            1
        } else if word & 2 == 0 {
            0
        } else {
            u8::from(x::path::f1fa6b0(cx, c.net, sector as u16).await)
        }
    };
    let (dx, dy) = (c.end[0] - c.base[0], c.end[1] - c.base[1]);
    let (wx, wy) = (c.from[0] - c.base[0], c.from[1] - c.base[1]);
    let cross = c.dir[0] * dy - c.dir[1] * dx;
    let (point, t) = if cross == 0.0 {
        (c.from, 0.0)
    } else {
        let t = (wy * dx - wx * dy) / cross;
        let point = [c.dir[0] * t + c.from[0], c.dir[1] * t + c.from[1], c.from[2]];
        (point, if 0.0 > t { 0.0 } else { t })
    };
    Some(CrossOut { open, a: c.a, b: c.b, point, t, sector: c.want_sector.then_some(sector) })
}

/// `26c4e0` (`eax` the start, `ecx` the end, `esi` the record; stack: the world, the sector, the end's tag, the
/// filter): the trace from a point to a point (`26c590` along their difference, as a unit vector and its
/// length, in the plane). A difference shorter than `1e-4` goes with its raw direction and a length of zero.
/// `al` and the record's first byte are whether it stopped; `+0x10` is the sector it ended in.
pub async fn f26c4e0(cx: &mut AiCx<'_>, c: &TraceTo) -> TraceHit {
    let mut f = Fx::new();
    f.fld(c.target[0]);
    f.fsub(c.from[0]);
    let dx = f.fstp();
    f.fld(c.target[1]);
    f.fsub(c.from[1]);
    let dy = f.fstp();
    f.fld(dy);
    f.fmul(dy);
    f.fld(dx);
    f.fmul(dx);
    f.faddp(1);
    f.fsqrt();
    let length = f.fst();
    f.fabs();
    f.fld_bits(EPSILON);
    let flags = f.fcomip(1);
    f.pop();
    let (dir, length) = if fx::ja(flags) {
        ([dx, dy, 0.0], 0.0)
    } else {
        let scale = 1.0f32 / length;
        ([scale * dx, dy * scale, scale * 0.0], length)
    };
    let (stopped, record) =
        x::path::f26c590_v(cx, c.sector, c.world, [c.from[0], c.from[1], 0.0], c.to, dir, length, c.filter).await;
    TraceHit { hit: record.hit, stopped, sector: record.aux }
}

/// `26cbe0` (`eax` the start, `ecx` the end; stack: the world, the aux word, the end's tag, the filter): the
/// trace from a point to a point in three dimensions: `26c590` along their difference as a unit vector, the
/// length the root of the squares summed z, y, x (the z term the x87's unrounded difference times its
/// stored one). False without a call when the length is under `1e-4` or not above zero. `al` is whether it stopped.
pub async fn f26cbe0(cx: &mut AiCx<'_>, from: [f32; 3], to: [f32; 3], world: u32, aux: u32, tag: u32, filter: u32) -> bool {
    let mut f = Fx::new();
    f.fld(to[0]);
    f.fsub(from[0]);
    let dx = f.fstp();
    f.fld(to[1]);
    f.fsub(from[1]);
    let dy = f.fstp();
    f.fld(to[2]);
    f.fsub(from[2]);
    let dz = f.fst();
    f.fmul(dz);
    f.fld(dy);
    f.fmul(dy);
    f.faddp(1);
    f.fld(dx);
    f.fmul(dx);
    f.faddp(1);
    f.fsqrt();
    let length = f.fst();
    f.fabs();
    f.fld_bits(EPSILON);
    let flags = f.fcomip(1);
    f.pop();
    if fx::ja(flags) {
        return false;
    }
    let scale = 1.0f32 / length;
    let dir = [scale * dx, dy * scale, dz * scale];
    if !(length > 0.0) {
        return false;
    }
    let (stopped, _) = x::path::f26c590_v(cx, aux, world, from, tag, dir, length, filter).await;
    stopped
}

/// `26d0e0` (`eax` a pointer to three floats read, `edx` a pointer to a point of four words, written; stack 0
/// a word retail leaves unused): the place a position has in the structure bsp: the cast down from it
/// (`26d100`, with the up vector). `eax` is its cluster word; the point comes back in the four words, which
/// start as zeros.
pub async fn f26d0e0(cx: &mut AiCx<'_>, position: [f32; 3], _bsp: u32) -> (u32, [u32; 4]) {
    let (sector, out) = cast(cx, UP, position.map(f32::to_bits), Some([0; 4])).await;
    (sector, out.expect("an out asked for comes back"))
}

/// `26d100` (`eax` a pointer to a vector, `ecx` a pointer to the `0x5c`-byte record, `edx` a pointer to the out
/// point or 0; stack 0 a pointer to the origin; the sector in `eax`): [`cast`] over the guest's memory: `up`
/// and `out_at` are guest addresses, the origin three words. The record's `+0x24` word is set by the caller and
/// the rest is the collision test's own.
pub async fn f26d100(cx: &mut AiCx<'_>, up: u32, out_at: u32, origin: [u32; 3]) -> u32 {
    let up = gm::rv3(cx, up);
    let out = (out_at != 0).then(|| [0, 4, 8, 12].map(|o| gm::r32(cx, out_at.wrapping_add(o))));
    let (sector, out) = cast(cx, up, origin, out).await;
    if let Some(out) = out {
        for (i, w) in out.iter().enumerate() {
            gm::w32(cx, out_at.wrapping_add(4 * i as u32), *w);
        }
    }
    sector
}

/// The word at `+0xc` of a point of four words: its low half replaced.
fn with_word(mut out: [u32; 4], word: u16) -> [u32; 4] {
    out[3] = out[3] & 0xffff_0000 | u32::from(word);
    out
}

/// The body of `26d100`: the vector `up * -4` is traced (`1697c0`, flags `0x84000d`) from `up * 0.5 + origin`.
/// A miss answers none (all ones) and the origin as the point, the word `0xffff`. A hit's sector word comes
/// from `1fa3a0`; the point is the hit's (`+8` of the record), moved into the frame of the region it lies in
/// (`210310`, `210690`) when it has one, the word that region's, else `0xffff`. `out` is the point of four
/// words the caller wants (`None` when it does not).
async fn cast(cx: &mut AiCx<'_>, up: [f32; 3], origin: [u32; 3], out: Option<[u32; 4]>) -> (u32, Option<[u32; 4]>) {
    let o = origin.map(f32::from_bits);
    let start = [up[0] * 0.5 + o[0], up[1] * 0.5 + o[1], up[2] * 0.5 + o[2]];
    let vector = [up[0] * -4.0, up[1] * -4.0, up[2] * -4.0];
    let mut record = [0u32; 24];
    record[9] = 0xffff;
    if !x::coll::f1697c0_record(cx, 0x0084_000d, start, vector, u32::MAX, &mut record).await {
        let out = out.map(|o4| with_word([origin[0], origin[1], origin[2], o4[3]], 0xffff));
        return (NONE, out);
    }
    let sector = x::coll::f1fa3a0(cx, record[15], record[16], record[20], record[18], start).await;
    let Some(o4) = out else {
        return (sector, None);
    };
    let point = [record[2], record[3], record[4]];
    if record[16] == NONE {
        return (sector, Some(with_word([point[0], point[1], point[2], o4[3]], 0xffff)));
    }
    let word = x::coll::f210310(cx, record[18], record[16]).await;
    if word == 0xffff {
        return (sector, Some(with_word([point[0], point[1], point[2], o4[3]], word)));
    }
    let (ok, moved) = x::path::f210690_ok(cx, word as i16, point.map(f32::from_bits), [o4[0], o4[1], o4[2]].map(f32::from_bits)).await;
    let out = if ok {
        with_word([moved[0].to_bits(), moved[1].to_bits(), moved[2].to_bits(), o4[3]], word)
    } else {
        with_word([point[0], point[1], point[2], o4[3]], 0xffff)
    };
    (sector, Some(out))
}

/// `26d290` (`ecx` the start, `edx` the end, `edi` a word; `ebx` a pointer to a word, written): whether a
/// straight path in the plane from the start to the end is clear in the structure bsp: `26c590` along the
/// difference as a unit vector, with the bsp's first element (`1fa7f0`) as the world, the word `edi` as its aux
/// word and no filter. A difference shorter than `1e-4`, or not longer than zero, is clear at once with the word
/// `edi`. The pair is (clear, the word written): a path that stops writes nothing.
pub async fn f26d290(cx: &mut AiCx<'_>, start: [f32; 3], end: [f32; 3], word: u32) -> (bool, Option<u32>) {
    let mut f = Fx::new();
    f.fld(end[0]);
    f.fsub(start[0]);
    let dx = f.fstp();
    f.fld(end[1]);
    f.fsub(start[1]);
    let dy = f.fstp();
    f.fld(dy);
    f.fmul(dy);
    f.fld(dx);
    f.fmul(dx);
    f.faddp(1);
    f.fsqrt();
    let length = f.fst();
    f.fabs();
    f.fld_bits(EPSILON);
    let flags = f.fcomip(1);
    f.pop();
    if fx::ja(flags) {
        return (true, Some(word));
    }
    let scale = 1.0f32 / length;
    let dir = [scale * dx, dy * scale, scale * 0.0];
    if !(length > 0.0) {
        return (true, Some(word));
    }
    let world = x::ai::f1fa7f0(cx).await;
    let (stopped, record) = x::path::f26c590_v(cx, word, world, start, NONE, dir, length, 0).await;
    if stopped { (false, None) } else { (true, Some(record.aux)) }
}

/// `26d370` (`ecx` a plane of four floats, `edx` a direction, `esi` a point: three floats each; stack 0 a float,
/// written): how far along the direction the point is from the plane: `-((point . normal - d) / (dir . normal))`,
/// the divisor summed on the x87 (z, y, x) and compared as the x87's double against `0.01` (not above: none),
/// the rest in single precision. `None` is `al` clear, nothing written.
pub fn f26d370(plane: [f32; 4], dir: [f32; 3], point: [f32; 3]) -> Option<f32> {
    let mut f = Fx::new();
    f.fld(dir[2]);
    f.fmul(plane[2]);
    f.fld(dir[1]);
    f.fmul(plane[1]);
    f.faddp(1);
    f.fld(dir[0]);
    f.fmul(plane[0]);
    f.faddp(1);
    let divisor = f.fst();
    f.fabs();
    f.fld64(0.01);
    f.fxch(1);
    let flags = f.fcomip(1);
    f.pop();
    if fx::jbe(flags) {
        return None;
    }
    let n = point[2] * plane[2] + point[1] * plane[1];
    let n = n + point[0] * plane[0];
    let n = n - plane[3];
    Some(0.0f32 - n / divisor)
}

/// `26d3f0` (stack 0 an object, stack 1 a word): a firing set for the object: the object's place (`26bfa0`)
/// must have a cluster (its word, none otherwise). The set is a new slot of the firing set array (`16b840`),
/// none (all ones) when the array is full: the object (`+4`), the words `+8` and `+0xa` zero, the word `+2` the
/// argument's low half, the object's up and forward (`b9fc0`) at `+0x1c` and `+0x28`, the place's point at `+0xc`
/// and its cluster at `+0x34`, the byte `+0x38` set and the tick at `+0x3c`. Returns the set's handle.
pub async fn f26d3f0(cx: &mut AiCx<'_>, object: u32, word: u32) -> u32 {
    let (cluster, point) = x::ai::f26bfa0_with(cx, object, NONE, [0; 4]).await;
    if cluster == NONE {
        return NONE;
    }
    let Some(set) = cx.ai.firing_sets.alloc(FiringSet::default()) else {
        return NONE;
    };
    let set = set.raw();
    {
        let b = &mut l2::firing_set_mut(&mut cx.ai, set).bytes;
        wr32(b, 4, object);
        wr16(b, 8, 0);
        wr16(b, 0xa, 0);
        wr16(b, 2, word as u16);
        wr32(b, 0x40, 0);
    }
    let (mut forward, mut up) = ([0f32; 3], [0f32; 3]);
    x::obj::fb9fc0(cx, Handle::from_raw(object), Some(&mut forward), Some(&mut up)).await;
    let tick = cx.tick.tick;
    let b = &mut l2::firing_set_mut(&mut cx.ai, set).bytes;
    for (i, w) in point.iter().enumerate() {
        wr32(b, 0xc + 4 * i, *w);
    }
    wr32(b, 0x34, cluster);
    l2::wr_vec(b, 0x1c, up);
    l2::wr_vec(b, 0x28, forward);
    wr8(b, 0x38, 1);
    wr32(b, 0x3c, tick);
    set
}

/// `26d500` (`edx` an object): a firing set for a unit whose definition's block at `+0x5c` has a first element
/// with bit 2 of its first byte (`26d3f0` with the word 1), its word `+8` made `0x20`. None (all ones) for any other,
/// or when the set is not made.
pub async fn f26d500(cx: &mut AiCx<'_>, object: u32) -> u32 {
    let definition = l2::body_u32(cx, object, 0);
    match cx.tags.unit_definition_dynamic(definition) {
        Some(first) if first & 4 != 0 => {}
        _ => return NONE,
    }
    let set = f26d3f0(cx, object, 1).await;
    if set == NONE {
        return NONE;
    }
    wr16(&mut l2::firing_set_mut(&mut cx.ai, set).bytes, 8, 0x20);
    set
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::l2::{rd16, rd_vec};

    #[test]
    fn a_plane_ray_distance() {
        // The plane z = 2 (normal up, d 2); a ray going down from z 5: three units to it.
        let t = f26d370([0.0, 0.0, 1.0, 2.0], [0.0, 0.0, -1.0], [0.0, 0.0, 5.0]);
        assert_eq!(t, Some(0.0 - (5.0 - 2.0) / -1.0));
        assert_eq!(t, Some(3.0));
    }

    #[test]
    fn a_ray_along_the_plane_is_none() {
        assert_eq!(f26d370([0.0, 0.0, 1.0, 2.0], [1.0, 0.0, 0.0], [0.0, 0.0, 5.0]), None);
        // The divisor is compared with 0.01 as a double: the float 0.01 is a hair under it.
        assert_eq!(f26d370([0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.01], [0.0, 0.0, 1.0]), None);
        assert_eq!(f26d370([0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.5], [0.0, 0.0, 1.0]), Some(-2.0));
    }

    #[test]
    fn the_word_keeps_the_high_half() {
        assert_eq!(with_word([1, 2, 3, 0xabcd_1234], 0xffff), [1, 2, 3, 0xabcd_ffff]);
    }

    #[test]
    fn a_stack_reads_the_vector() {
        assert_eq!(rd_vec(&[0, 0, 0x80, 0x3f, 0, 0, 0, 0, 0, 0, 0x80, 0x40], 0), [1.0, 0.0, 4.0]);
        assert_eq!(rd16(&[1, 2, 3, 4], 2), 0x0403);
    }
}
