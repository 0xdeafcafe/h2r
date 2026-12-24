//! Firing positions, evaluation (lane 14): `26c120` to `26d570`, but for `26c590` and `26ccb0`.
//!
//! `26c590` and `26ccb0` are the path lane's traces (`x::path`).
//! The rows of this module are in `PORTS` as `firing_positions::eval`.

use sim_world::Handle;

use crate::cx::AiCx;
use crate::entry::{Entry, Port};
use crate::fp;
use crate::fx::{self, Fx};
use crate::l2::{self, NONE, rd8, rd16, rd32, wr8, wr16, wr32};

/// Where the positions start in a set, and the words of use (`sets`).
const POSITIONS: usize = 0x44;
const USE: usize = 0x444;
use crate::path::gm;
use crate::path::smooth::{TraceHit, TraceTo};
use crate::records::FiringSet;
use crate::{perception, x};

/// Guest address to Rust path, one row per ported function of this module.
pub const PORTS: &[Port] = &[
    (0x26c120, "firing_positions::eval::actor_pathfinding_available"),
    (0x26c240, "firing_positions::eval::prop_find_pathfinding_location_internal"),
    (0x26c2d0, "firing_positions::eval::prop_find_pathfinding_location"),
    (0x26c380, "firing_positions::eval::pathfinding_test_ray2d_helper"),
    (0x26c4e0, "firing_positions::eval::pathfinding_test_line_segment2d"),
    (0x26cbe0, "firing_positions::eval::pill2d_verify_collision_helper"),
    (0x26d0e0, "firing_positions::eval::sector_index_from_point"),
    (0x26d100, "firing_positions::eval::f26d100"),
    (0x26d290, "firing_positions::eval::sector_index_from_point_and_sector"),
    (0x26d370, "firing_positions::eval::vector_plane_intersection"),
    (0x26d3f0, "firing_positions::eval::dynamic_firing_set_new_internal"),
    (0x26d500, "firing_positions::eval::dynamic_firing_set_new_cover_markers"),
    (0x26d570, "firing_positions::eval::dynamic_firing_set_new_automatic"),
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
pub async fn actor_pathfinding_available(cx: &mut AiCx<'_>, actor: Handle) -> bool {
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
    x::ai::biped_pathfinding_available(cx, unit).await
}

/// `26c240` (`eax` an observation block of `0x6a` bytes, `ecx` an object): the block's firing-position
/// fields. With an actor behind the object (`1e3480`) the actor takes its place (`26c180`) and the block's
/// word `+0x44` and point `+0x48` are the actor's `+0x28c` and `+0x27c`. Without, the place of the block's
/// object (`+0x3c`, else the given one) is made into them (`26bfa0`).
pub async fn prop_find_pathfinding_location_internal(cx: &mut AiCx<'_>, block: &mut [u8], object: u32) {
    let owner = crate::actor_helpers::actor_index_from_object(cx, object);
    if owner != NONE {
        let actor = Handle::from_raw(owner);
        x::ai::actor_find_pathfinding_location(cx, actor).await;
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
pub async fn prop_find_pathfinding_location(cx: &mut AiCx<'_>, reference: u32) {
    let (kind, object) = {
        let r = l2::prop_ref(cx.ai, reference);
        (r.o24(), r.object())
    };
    let obs = perception::f25d690(cx, reference);
    let taken = rd8(obs.bytes(cx.ai), 0x58) != 0;
    if (1..=2).contains(&kind) {
        if !perception::object_pathfinding_available(cx, object) && taken {
            return;
        }
        let mut block = obs.bytes(cx.ai).to_vec();
        prop_find_pathfinding_location_internal(cx, &mut block, object).await;
        let b = obs.bytes_mut(cx.ai);
        b[0x44..0x58].copy_from_slice(&block[0x44..0x58]);
        wr8(b, 0x58, 1);
        return;
    }
    if taken {
        return;
    }
    let (origin, out) = {
        let b = obs.bytes(cx.ai);
        ([0, 4, 8].map(|o| rd32(b, 4 + o)), [0, 4, 8, 12].map(|o| rd32(b, 0x48 + o)))
    };
    let (sector, out) = cast(cx, UP, origin, Some(out)).await;
    let b = obs.bytes_mut(cx.ai);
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
pub async fn pathfinding_test_ray2d_helper(cx: &mut AiCx<'_>, c: &Cross) -> Option<CrossOut> {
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
            u8::from(x::path::sector_broken(cx, c.net, sector as u16).await)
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
pub async fn pathfinding_test_line_segment2d(cx: &mut AiCx<'_>, c: &TraceTo) -> TraceHit {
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
pub async fn pill2d_verify_collision_helper(cx: &mut AiCx<'_>, from: [f32; 3], to: [f32; 3], world: u32, aux: u32, tag: u32, filter: u32) -> bool {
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
pub async fn sector_index_from_point(cx: &mut AiCx<'_>, position: [f32; 3], _bsp: u32) -> (u32, [u32; 4]) {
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
///
/// The flags carry the pathfinding bit (`0x40000`), so a hit on live ground (a terrain patch or a live hull)
/// comes back with the surface and placement of the level beneath it (`+0x50`, `+0x3c`) and no object (`+0x40`):
/// `1fa3a0` answers the sector under the live ground, and the point stays the live hit's
/// (docs/engine/sim-ai/actors-on-live-ground.md).
async fn cast(cx: &mut AiCx<'_>, up: [f32; 3], origin: [u32; 3], out: Option<[u32; 4]>) -> (u32, Option<[u32; 4]>) {
    let mut record = [0u32; 24];
    record[9] = 0xffff;
    cast_record(cx, up, origin, out, &mut record).await
}

/// [`cast`] over the caller's record (`0x5c` bytes on its stack): `1697c0` leaves the point (`+8`) untouched on a
/// miss, so a caller that casts again over the same record reads the last hit's.
async fn cast_record(
    cx: &mut AiCx<'_>,
    up: [f32; 3],
    origin: [u32; 3],
    out: Option<[u32; 4]>,
    record: &mut [u32; 24],
) -> (u32, Option<[u32; 4]>) {
    let o = origin.map(f32::from_bits);
    let start = [up[0] * 0.5 + o[0], up[1] * 0.5 + o[1], up[2] * 0.5 + o[2]];
    let vector = [up[0] * -4.0, up[1] * -4.0, up[2] * -4.0];
    if !x::coll::f1697c0_record(cx, 0x0084_000d, start, vector, u32::MAX, record).await {
        let out = out.map(|o4| with_word([origin[0], origin[1], origin[2], o4[3]], 0xffff));
        return (NONE, out);
    }
    let sector = x::coll::collision_surface_get_sector(cx, record[15], record[16], record[20], record[18], start).await;
    let Some(o4) = out else {
        return (sector, None);
    };
    let point = [record[2], record[3], record[4]];
    if record[16] == NONE {
        return (sector, Some(with_word([point[0], point[1], point[2], o4[3]], 0xffff)));
    }
    let word = x::coll::ai_reference_frame_get(cx, record[18], record[16]).await;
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
pub async fn sector_index_from_point_and_sector(cx: &mut AiCx<'_>, start: [f32; 3], end: [f32; 3], word: u32) -> (bool, Option<u32>) {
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
    let world = x::ai::global_pathfinding_data_get(cx).await;
    let (stopped, record) = x::path::f26c590_v(cx, word, world, start, NONE, dir, length, 0).await;
    if stopped { (false, None) } else { (true, Some(record.aux)) }
}

/// `26d370` (`ecx` a plane of four floats, `edx` a direction, `esi` a point: three floats each; stack 0 a float,
/// written): how far along the direction the point is from the plane: `-((point . normal - d) / (dir . normal))`,
/// the divisor summed on the x87 (z, y, x) and compared as the x87's double against `0.01` (not above: none),
/// the rest in single precision. `None` is `al` clear, nothing written.
pub fn vector_plane_intersection(plane: [f32; 4], dir: [f32; 3], point: [f32; 3]) -> Option<f32> {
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
pub async fn dynamic_firing_set_new_internal(cx: &mut AiCx<'_>, object: u32, word: u32) -> u32 {
    let (cluster, point) = x::ai::f26bfa0_with(cx, object, NONE, [0; 4]).await;
    if cluster == NONE {
        return NONE;
    }
    let Some(set) = cx.ai.firing_sets.alloc(FiringSet::default()) else {
        return NONE;
    };
    let set = set.raw();
    {
        let b = &mut l2::firing_set_mut(cx.ai, set).bytes;
        wr32(b, 4, object);
        wr16(b, 8, 0);
        wr16(b, 0xa, 0);
        wr16(b, 2, word as u16);
        wr32(b, 0x40, 0);
    }
    let (mut forward, mut up) = ([0f32; 3], [0f32; 3]);
    x::obj::object_get_orientation(cx, Handle::from_raw(object), Some(&mut forward), Some(&mut up)).await;
    let tick = cx.tick.tick;
    let b = &mut l2::firing_set_mut(cx.ai, set).bytes;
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
pub async fn dynamic_firing_set_new_cover_markers(cx: &mut AiCx<'_>, object: u32) -> u32 {
    let definition = l2::body_u32(cx, object, 0);
    match cx.tags.unit_definition_dynamic(definition) {
        Some(first) if first & 4 != 0 => {}
        _ => return NONE,
    }
    let set = dynamic_firing_set_new_internal(cx, object, 1).await;
    if set == NONE {
        return NONE;
    }
    wr16(&mut l2::firing_set_mut(cx.ai, set).bytes, 8, 0x20);
    set
}

/// `[0x45dc68]`: `0.1`, how far above the hit a position's point is moved to find its cluster.
const LIFT: f32 = f32::from_bits(0x3dcc_cccd);
/// `[0x45dbbc]`: `0.5`, how far above the trace's end the point it is carried to is.
const HALF: f32 = 0.5;
/// `[0x45e474]` and `[0x45e01c]`: `pi / 8` and `pi / 4`, the ring's angle at its second radius and its step.
const RING_OFFSET: f32 = f32::from_bits(0x3ec9_0fdb);
const RING_STEP: f32 = f32::from_bits(0x3f49_0fdb);
/// `[0x45e478]` (a double): `1.2`, the object's radius times it is the first ring's.
const RING_BASE: f64 = 1.2;
/// `[0x4123ec]`: `pi / 2`, the angle word a position made here keeps at `+0x1c`.
const HALF_PI: f32 = f32::from_bits(0x3fc9_0fdb);

/// The forward vector turned about the up vector by an angle of sine `s` and cosine `c`, as `26d570`'s SSE code
/// orders it: `forward * c + (up x forward) * s + up * (up . forward) * (1 - c)` with the sum and products in
/// its instruction order.
fn ring_direction(s: f32, c: f32) -> [f32; 3] {
    let (up, forward) = (fp::UP, fp::FORWARD);
    let dot = (up[1] * forward[1] + up[0] * forward[0]) + up[2] * forward[2];
    let k = dot * (1.0 - c);
    let m0 = up[2] * forward[1] - up[1] * forward[2];
    let m1 = up[0] * forward[2] - up[2] * forward[0];
    let m2 = up[1] * forward[0] - up[0] * forward[1];
    [(up[0] * k + forward[0] * c) - m0 * s, (up[1] * k + forward[1] * c) - m1 * s, (up[2] * k + forward[2] * c) - m2 * s]
}

/// `26d570` (`eax` an object): a firing set for the object (`26d3f0`, word 0) filled with positions on two rings
/// around its place, `i` of 0 and 1 at the radius `i * r + r * 1.2` (`r` the float `+0x3c` of its body), eight
/// angles `j * pi/4 + i * pi/8` each: the up vector turned about by `fsin`/`fcos` is the direction traced from the
/// set's point (`26c590`, the structure bsp's element as the world, the set's cluster as the aux word). A trace that
/// stops or hits nothing it stops at is skipped; the rest end `0.5` above the point the trace reaches, are carried
/// out of the set's reference (`2104b0`) and cast down (`26d100` over one record of the call's, so a miss keeps the
/// last hit's point), and the point `0.1` above the hit is looked up in the structure bsp (`14a280`): the position
/// is added to the set with that cluster, unless it has none (an old cluster word of the slot kept when the leaf is
/// none). The set's handle, none when `26d3f0` makes none.
pub async fn dynamic_firing_set_new_automatic(cx: &mut AiCx<'_>, object: u32) -> u32 {
    let set = dynamic_firing_set_new_internal(cx, object, 0).await;
    if set == NONE {
        return NONE;
    }
    let cluster = rd32(&l2::firing_set(cx.ai, set).bytes, 0x34);
    let radius = l2::body_f32(cx, object, 0x3c);
    let mut f = Fx::new();
    f.fld(radius);
    f.fmul64(RING_BASE);
    let base = f.fstp64();
    let up = fp::UP;
    let mut record = [0u32; 24];
    'rings: for i in 0..2i32 {
        let mut f = Fx::new();
        f.fld(i as f32);
        f.fmul(radius);
        f.fadd64(base);
        let length = f.fstp();
        let offset = i as f32 * RING_OFFSET;
        for j in 0..8i32 {
            let mut f = Fx::new();
            f.fild(j);
            f.fmul(RING_STEP);
            f.fadd(offset);
            f.fld_st(0);
            f.fsin();
            let s = f.fstp();
            f.fcos();
            let c = f.fstp();
            let direction = ring_direction(s, c);
            let bsp = cx.mem_u32(0x004e_0348);
            let world = if cx.mem_u32(bsp.wrapping_add(0xc4)) as i32 > 0 { cx.mem_u32(bsp.wrapping_add(0xc8)) } else { 0 };
            let point = l2::rd_vec(&l2::firing_set(cx.ai, set).bytes, 0xc);
            let (stopped, trace) = x::path::f26c590_v(cx, cluster, world, point, NONE, direction, length, 0).await;
            if stopped || trace.hit {
                continue;
            }
            let t = trace.along;
            let reached = [
                direction[0] * t + point[0],
                direction[1] * t + point[1],
                direction[2] * t + point[2],
            ];
            let ends = [up[0] * HALF + reached[0], up[1] * HALF + reached[1], up[2] * HALF + reached[2]];
            let (n, sector) = {
                let b = &l2::firing_set(cx.ai, set).bytes;
                (i32::from(rd16(b, 8) as i16), rd16(b, 0x18) as i16)
            };
            let slot = POSITIONS + ((n << 5) as usize);
            let (_, moved) = crate::path::refs::ai_reference_frame_transform_point(cx, sector, ends).await;
            let first: [u32; 4] = {
                let b = &l2::firing_set(cx.ai, set).bytes;
                std::array::from_fn(|k| rd32(b, slot + 4 * k))
            };
            record[9] = record[9] & 0xffff_0000 | 0xffff;
            let (found, out) = cast_record(cx, up, moved.map(f32::to_bits), Some(first), &mut record).await;
            {
                let b = &mut l2::firing_set_mut(cx.ai, set).bytes;
                for (k, w) in out.expect("an out asked for comes back").iter().enumerate() {
                    wr32(b, slot + 4 * k, *w);
                }
                wr32(b, slot + 0x14, found);
            }
            let above = [
                up[0] * LIFT + f32::from_bits(record[2]),
                up[1] * LIFT + f32::from_bits(record[3]),
                up[2] * LIFT + f32::from_bits(record[4]),
            ];
            let leaf = x::coll::bsp3d_test_point(cx, above).await;
            if leaf != NONE {
                let word = x::coll::bsp_leaf_cluster(cx, leaf);
                wr16(&mut l2::firing_set_mut(cx.ai, set).bytes, slot + 0x12, word);
            }
            let b = &mut l2::firing_set_mut(cx.ai, set).bytes;
            if rd16(b, slot + 0x12) == 0xffff {
                continue;
            }
            let flags = rd8(b, slot + 0xe) | 0x40;
            wr8(b, slot + 0xe, flags);
            wr32(b, slot + 0x18, 0f32.to_bits());
            wr16(b, slot + 0x10, 0xffff);
            wr32(b, slot + 0x1c, HALF_PI.to_bits());
            wr16(b, USE + 2 * n as usize, 0);
            let word = 0x40 + 4 * (n >> 5) as usize;
            let mask = rd32(b, word) | 1 << (n & 31);
            wr32(b, word, mask);
            let n = rd16(b, 8).wrapping_add(1);
            wr16(b, 8, n);
            if n == 0x20 {
                continue 'rings;
            }
        }
    }
    set
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::l2::rd_vec;

    #[test]
    fn unit_and_swarm_observations_take_the_owners_cached_location_without_callouts() {
        use crate::path::block_on;
        use crate::path::test_guest::{cx, world};
        use crate::records::Actor;
        use sim_objects::ObjectRecord;

        let mut w = world();
        let owner = w.ai.actors.alloc(Actor::default()).unwrap();
        let a = w.ai.actors.get_mut(owner).unwrap();
        a.bytes[0x278] = 1;
        let mut expected = [0xa5; l2::OBS_LEN];
        wr32(&mut a.bytes, 0x28c, 0x1234_5678);
        wr32(&mut expected, 0x44, 0x1234_5678);
        for (i, word) in [1, 2, 3, 0x4567_ffff].into_iter().enumerate() {
            wr32(&mut a.bytes, 0x27c + 4 * i, word);
            wr32(&mut expected, 0x48 + 4 * i, word);
        }
        for kind in [0, 1, 12] {
            let mut body = vec![0; 0x400];
            body[0xaa] = kind;
            if kind == 12 {
                wr16(&mut body, 0x13a, 0x180);
                wr32(&mut body, 0x184, owner.raw());
            } else {
                wr32(&mut body, 0x12c, owner.raw());
            }
            let object = w.objects.alloc(ObjectRecord { kind, body_size: 0x400, body, ..Default::default() }).unwrap();
            assert_eq!(crate::actor_helpers::actor_index_from_object(&mut cx!(w), object.raw()), owner.raw());
            let mut block = [0xa5; l2::OBS_LEN];
            block_on(prop_find_pathfinding_location_internal(&mut cx!(w), &mut block, object.raw()));
            assert_eq!(block, expected, "kind {kind}");
            if kind == 12 {
                wr32(&mut w.objects.get_mut(object).unwrap().body, 0x134, 1);
                assert_eq!(crate::actor_helpers::actor_index_from_object(&mut cx!(w), object.raw()), NONE);
            }
        }
        assert!(w.guest.calls.is_empty());
    }

    #[test]
    fn the_ring_turns_forward_about_up() {
        assert_eq!(ring_direction(0.0, 1.0), [1.0, 0.0, 0.0]);
        assert_eq!(ring_direction(1.0, 0.0), [0.0, 1.0, 0.0]);
        assert_eq!(ring_direction(0.0, -1.0), [-1.0, 0.0, 0.0]);
    }

    #[test]
    fn a_plane_ray_distance() {
        // The plane z = 2 (normal up, d 2); a ray going down from z 5: three units to it.
        let t = vector_plane_intersection([0.0, 0.0, 1.0, 2.0], [0.0, 0.0, -1.0], [0.0, 0.0, 5.0]);
        assert_eq!(t, Some(0.0 - (5.0 - 2.0) / -1.0));
        assert_eq!(t, Some(3.0));
    }

    #[test]
    fn a_ray_along_the_plane_is_none() {
        assert_eq!(vector_plane_intersection([0.0, 0.0, 1.0, 2.0], [1.0, 0.0, 0.0], [0.0, 0.0, 5.0]), None);
        // The divisor is compared with 0.01 as a double: the float 0.01 is a hair under it.
        assert_eq!(vector_plane_intersection([0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.01], [0.0, 0.0, 1.0]), None);
        assert_eq!(vector_plane_intersection([0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.5], [0.0, 0.0, 1.0]), Some(-2.0));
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
