//! `x::path`: the guest functions the path request's island (`270930` and what it calls) leaves
//! for, as the island's ports call them (docs/rewrites/sim-ai/ai-port-plan.md, "Lane 3"). Each
//! wrapper's doc comment names the register or stack slot of every argument, read from the callee's
//! prologue and its callers' pushes.
//!
//! A pointer into the guest's own memory (the path state, the pathfinding element, an actor) is
//! passed as the address it is; a block the port owns (a disc set, a point, an output record) is a
//! [`Mem`] the host puts in scratch and reads back.

use super::{call, call_mem, vec3};
use crate::cx::AiCx;
use crate::entry::{Mem, Reg, Slot};
use crate::path::block::{Sweep, SweepOut, Trace, TraceOut};
use crate::path::route::DiscSet;
use crate::path::search::Disc;
use crate::path::smooth::{TraceHit, TraceTo};

/// A disc set as the words a callee reads: the header (`+0` the kind and `+2` the length, `+4` and
/// `+6` the counts, `+8` a word) and the 20-byte discs from `+0xc`.
pub(crate) fn set_words(d: &DiscSet) -> Vec<u32> {
    let mut w = vec![
        u32::from(d.kind) | (d.items.len() as u32) << 16,
        u32::from(d.counted_a as u16) | u32::from(d.counted_b as u16) << 16,
        0,
    ];
    for i in &d.items {
        w.extend([
            u32::from(i.flags) | u32::from(i.sector as u16) << 16,
            i.tag,
            i.x.to_bits(),
            i.y.to_bits(),
            i.radius.to_bits(),
        ]);
    }
    w
}

/// The inverse of [`set_words`]: what a callee left in the block.
pub(crate) fn set_of(m: &Mem) -> DiscSet {
    let w = &m.words;
    let n = (w[0] >> 16) as usize;
    assert!(n * 5 + 3 <= w.len(), "sim-ai: a disc set of {n} discs is longer than its block");
    DiscSet {
        kind: w[0] as u16,
        counted_a: w[1] as u16 as i16,
        counted_b: (w[1] >> 16) as u16 as i16,
        items: (0..n)
            .map(|i| {
                let d = &w[3 + i * 5..];
                Disc {
                    flags: d[0] as u16,
                    sector: (d[0] >> 16) as u16 as i16,
                    tag: d[1],
                    x: f32::from_bits(d[2]),
                    y: f32::from_bits(d[3]),
                    radius: f32::from_bits(d[4]),
                }
            })
            .collect(),
    }
}

/// `1fa6b0` (`ecx` the sector's record, `[P+4] + sector * 8`, `edx` the pathfinding element `P`): whether
/// the sector's gate is shut (`al`).
pub async fn f1fa6b0(cx: &mut AiCx<'_>, net: u32, sector: u16) -> bool {
    let records = cx.mem_u32(net + 4);
    call(cx, 0x1fa6b0, &[(Reg::Ecx, records.wrapping_add(u32::from(sector) * 8)), (Reg::Edx, net)], &[]).await.eax as u8 != 0
}

/// `272700` (`edx` the path state, `esi` a key): the number of the state's record with that key from
/// its table of 4096 hashes, `0xffff` for none (`ax`).
pub async fn f272700(cx: &mut AiCx<'_>, state: u32, key: u32) -> u16 {
    call(cx, 0x272700, &[(Reg::Edx, state), (Reg::Esi, key)], &[]).await.eax as u16
}

/// `2104b0` (`eax` a sector, zero extended; `edi` a vector out; stack 0 a pointer to the point): the
/// point in the sector's frame (`al` set), or the point itself (`al` clear).
pub async fn f2104b0(cx: &mut AiCx<'_>, sector: i16, from: [f32; 3]) -> Option<[f32; 3]> {
    let mut mem = [vec3(Slot::Reg(Reg::Edi), [0.0; 3]), vec3(Slot::Stack(0), from)];
    let ok = call_mem(cx, 0x2104b0, &[(Reg::Eax, u32::from(sector as u16))], &[0], &mut mem).await.eax as u8 != 0;
    ok.then(|| mem[0].as_ref().expect("the block comes back").to_floats::<3>())
}

/// `210690` (`eax` a sector, `ecx` a pointer to the source, `ebx` a pointer to the output: three floats each;
/// the output is written whether or not `al` is set): the vector in the sector's frame.
pub async fn f210690(cx: &mut AiCx<'_>, sector: i16, src: [f32; 3], dst: [f32; 3]) -> [f32; 3] {
    let mut mem = [vec3(Slot::Reg(Reg::Ecx), src), vec3(Slot::Reg(Reg::Ebx), dst)];
    call_mem(cx, 0x210690, &[(Reg::Eax, u32::from(sector as u16))], &[], &mut mem).await;
    mem[1].as_ref().expect("the block comes back").to_floats::<3>()
}

/// `210690` as [`f210690`] with `al`: whether the sector's frame took the vector.
pub async fn f210690_ok(cx: &mut AiCx<'_>, sector: i16, src: [f32; 3], dst: [f32; 3]) -> (bool, [f32; 3]) {
    let mut mem = [vec3(Slot::Reg(Reg::Ecx), src), vec3(Slot::Reg(Reg::Ebx), dst)];
    let ok = call_mem(cx, 0x210690, &[(Reg::Eax, u32::from(sector as u16))], &[], &mut mem).await.eax as u8 != 0;
    (ok, mem[1].as_ref().expect("the block comes back").to_floats::<3>())
}

/// `210690` as [`f210690`] with the output a guest pointer, as `26e180` holds it (`ebx` is the record's address):
/// whether the point is in the sector's frame (`al`); the output is written whether or not.
pub async fn f210690_to(cx: &mut AiCx<'_>, sector: i16, src: [f32; 3], dst: u32) -> bool {
    let mut mem = [vec3(Slot::Reg(Reg::Ecx), src)];
    call_mem(cx, 0x210690, &[(Reg::Eax, u32::from(sector as u16)), (Reg::Ebx, dst)], &[], &mut mem).await.eax as u8 != 0
}


/// `26ccb0` (fourteen stack words: the world, a pointer to the disc set, the disc it leaves, a pointer to the
/// origin, the aux word, the end's tag, a pointer to the direction, the margin, the reach, two flag bytes, the
/// strict byte, the filter, a pointer to the 16-byte output): the sweep of a ray over a disc set. `al` is set
/// when the ray was stopped; the output is written whole.
pub async fn f26ccb0(cx: &mut AiCx<'_>, c: &Sweep<'_>, filter: u32) -> (bool, SweepOut) {
    let set = DiscSet { items: c.discs.to_vec(), ..DiscSet::default() };
    let mut mem = [
        Some(Mem::new(Slot::Stack(1), &set_words(&set))),
        vec3(Slot::Stack(3), [c.origin[0], c.origin[1], 0.0]),
        vec3(Slot::Stack(6), [c.dir[0], c.dir[1], 0.0]),
        Some(Mem::new(Slot::Stack(13), &[0; 4])),
    ];
    let stack = [
        c.world,
        0,
        c.from as u32,
        0,
        c.aux,
        c.to,
        0,
        c.margin.to_bits(),
        c.reach.to_bits(),
        u32::from(c.flag_a),
        u32::from(c.flag_b),
        u32::from(c.strict),
        filter,
        0,
    ];
    let stopped = call_mem(cx, 0x26ccb0, &[], &stack, &mut mem).await.eax as u8 != 0;
    let o = &mem[3].as_ref().expect("the block comes back").words;
    (
        stopped,
        SweepOut { cost: f32::from_bits(o[0]), tag: o[1], word8: o[2], hit: o[3] as u16 as i16, sector: (o[3] >> 16) as u16 as i16 },
    )
}

/// What `26c590` leaves in its 0x24-byte record.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TraceRecord {
    /// `+0`.
    pub hit: bool,
    /// `+4`, `+8`, `+0xc`.
    pub point: [f32; 3],
    /// `+0x10`.
    pub aux: u32,
    /// `+0x18`: how far along the direction the trace went (the float `26d570` carries its point by).
    pub along: f32,
}

fn trace_record(m: &Mem) -> TraceRecord {
    let w = &m.words;
    TraceRecord { hit: w[0] as u8 != 0, point: [f32::from_bits(w[1]), f32::from_bits(w[2]), f32::from_bits(w[3])], aux: w[4], along: f32::from_bits(w[6]) }
}

/// `26c590` (`eax` the aux word, `esi` a pointer to the record; stack: the world, a pointer to the point, the
/// end's tag (-1), a pointer to the direction, the length, the filter): the trace from a point along a direction.
/// `al` is whether it stopped, which is not always the record's first byte. The point and the direction are
/// guest addresses.
pub async fn f26c590_at(
    cx: &mut AiCx<'_>,
    aux: u32,
    world: u32,
    point_at: u32,
    to: u32,
    dir_at: u32,
    length: f32,
    filter: u32,
) -> (bool, TraceRecord) {
    let mut mem = [Some(Mem::new(Slot::Reg(Reg::Esi), &[0; 9]))];
    let stack = [world, point_at, to, dir_at, length.to_bits(), filter];
    let stopped = call_mem(cx, 0x26c590, &[(Reg::Eax, aux)], &stack, &mut mem).await.eax as u8 != 0;
    (stopped, trace_record(&mem[0].as_ref().expect("the block comes back")))
}

/// `26c590` as [`f26c590_at`], over a point and a direction of three floats the port holds (stack 1 and 3).
pub async fn f26c590_v(
    cx: &mut AiCx<'_>,
    aux: u32,
    world: u32,
    point: [f32; 3],
    to: u32,
    dir: [f32; 3],
    length: f32,
    filter: u32,
) -> (bool, TraceRecord) {
    let mut mem = [Some(Mem::new(Slot::Reg(Reg::Esi), &[0; 9])), vec3(Slot::Stack(1), point), vec3(Slot::Stack(3), dir)];
    let stack = [world, 0, to, 0, length.to_bits(), filter];
    let stopped = call_mem(cx, 0x26c590, &[(Reg::Eax, aux)], &stack, &mut mem).await.eax as u8 != 0;
    (stopped, trace_record(&mem[0].as_ref().expect("the block comes back")))
}

/// `26c590` over a point and a direction the port holds.
pub async fn f26c590(cx: &mut AiCx<'_>, c: &Trace) -> TraceOut {
    let mut mem = [
        Some(Mem::new(Slot::Reg(Reg::Esi), &[0; 9])),
        vec3(Slot::Stack(1), [c.origin[0], c.origin[1], 0.0]),
        vec3(Slot::Stack(3), [c.dir[0], c.dir[1], 0.0]),
    ];
    let stack = [c.world, 0, u32::MAX, 0, c.length.to_bits(), 0];
    call_mem(cx, 0x26c590, &[(Reg::Eax, c.aux)], &stack, &mut mem).await;
    let r = trace_record(&mem[0].as_ref().expect("the block comes back"));
    TraceOut { point: [r.point[0], r.point[1]], aux: r.aux }
}

/// `26c590` as [`f26c590_at`], with the direction a block the port holds and the length given: the whole nine-word
/// record it leaves (word 0 the stopped byte, `+4` to `+0xc` the point, `+0x10` the aux, `+0x14` the sector it ended
/// in) with `al`. The point is a guest address, as retail passes it; the end's tag is all ones and the filter 0.
pub async fn f26c590_dir(
    cx: &mut AiCx<'_>,
    aux: u32,
    world: u32,
    point_at: u32,
    dir: [f32; 3],
    length: f32,
) -> (bool, [u32; 9]) {
    let mut mem = [Some(Mem::new(Slot::Reg(Reg::Esi), &[0; 9])), vec3(Slot::Stack(3), dir)];
    let stack = [world, point_at, u32::MAX, 0, length.to_bits(), 0];
    let stopped = call_mem(cx, 0x26c590, &[(Reg::Eax, aux)], &stack, &mut mem).await.eax as u8 != 0;
    let mut record = [0u32; 9];
    record.copy_from_slice(&mem[0].as_ref().expect("the block comes back").words[..9]);
    (stopped, record)
}

/// `210690` as [`f210690`], with its `al`: whether the callee placed the vector in the sector's frame.
pub async fn f210690_checked(cx: &mut AiCx<'_>, sector: i16, src: [f32; 3]) -> (bool, [f32; 3]) {
    let mut mem = [vec3(Slot::Reg(Reg::Ecx), src), vec3(Slot::Reg(Reg::Ebx), [0.0; 3])];
    let ok = call_mem(cx, 0x210690, &[(Reg::Eax, u32::from(sector as u16))], &[], &mut mem).await.eax as u8 != 0;
    (ok, mem[1].as_ref().expect("the block comes back").to_floats::<3>())
}

/// `210770` (`eax` a sector, zero extended; `ebx` a pointer to the vector, `edi` a pointer to the output: three
/// floats each; the output is written whether or not `al` is set, as the vector itself when not): the vector
/// taken out of the sector's frame, and `al`. Retail's callers pass one block for both pointers; the callee
/// reads the vector whole before it writes the output, so two blocks answer the same.
pub async fn f210770(cx: &mut AiCx<'_>, sector: i16, src: [f32; 3]) -> (bool, [f32; 3]) {
    let mut mem = [vec3(Slot::Reg(Reg::Ebx), src), vec3(Slot::Reg(Reg::Edi), src)];
    let ok = call_mem(cx, 0x210770, &[(Reg::Eax, u32::from(sector as u16))], &[], &mut mem).await.eax as u8 != 0;
    (ok, mem[1].as_ref().expect("the block comes back").to_floats::<3>())
}

/// What `29d7b0` leaves in its two out vectors and its out byte.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cut29 {
    /// `al`.
    pub ok: bool,
    /// The out vector at stack 3.
    pub b: [f32; 3],
    /// The out vector at stack 4.
    pub c: [f32; 3],
    /// The out byte at stack 5.
    pub flag: u8,
}

/// `29d7b0` (`eax` an index, zero extended; stack 0 the pathfinding element, stack 1 a pointer to the point's record
/// in guest memory, stack 2 a pointer to a vector read, stack 3 and 4 pointers to vectors written, stack 5 a pointer
/// to a byte written): the point's cut against the index's link.
pub async fn f29d7b0(cx: &mut AiCx<'_>, index: u32, world: u32, point_at: u32, dir: [f32; 3]) -> Cut29 {
    let mut mem = [
        vec3(Slot::Stack(2), dir),
        vec3(Slot::Stack(3), [0.0; 3]),
        vec3(Slot::Stack(4), [0.0; 3]),
        Some(Mem::new(Slot::Stack(5), &[0])),
    ];
    let ok = call_mem(cx, 0x29d7b0, &[(Reg::Eax, index)], &[world, point_at, 0, 0, 0, 0], &mut mem).await.eax as u8 != 0;
    Cut29 {
        ok,
        b: mem[1].as_ref().expect("the block comes back").to_floats::<3>(),
        c: mem[2].as_ref().expect("the block comes back").to_floats::<3>(),
        flag: mem[3].as_ref().expect("the block comes back").words[0] as u8,
    }
}

/// `272af0` (`eax` a pointer to the point's three floats, read; `esi` the structure bsp): the sector the point is
/// in, `ax` (`0xffff` for none).
pub async fn f272af0(cx: &mut AiCx<'_>, bsp: u32, point: [f32; 3]) -> i16 {
    let mut mem = [vec3(Slot::Reg(Reg::Eax), point), None];
    call_mem(cx, 0x272af0, &[(Reg::Esi, bsp)], &[], &mut mem).await.eax as u16 as i16
}

/// `26c4e0` (`eax` a pointer to the start, `ecx` a pointer to the end, `esi` a pointer to the 0x24-byte record; stack:
/// the world, the sector, the end's tag, the filter): the trace from a point to a point. `al` and the record's
/// first byte are both whether it stopped; `+0x10` is the sector it ended in.
pub async fn f26c4e0(cx: &mut AiCx<'_>, c: &TraceTo) -> TraceHit {
    crate::firing_positions::eval::f26c4e0(cx, c).await
}

/// `26d100` (`eax` a pointer to a vector, `ecx` a pointer to the 0x5c-byte record, `edx` a pointer to the out point or
/// 0; stack 0 a pointer to the origin; the sector in `eax`): the ray cast of `270400`'s point. The record's `+0x24`
/// word is set to `0xffff` by the caller and the rest of it is the callee's. `up` is the guest address `[0x4687b0]`.
pub async fn f26d100(cx: &mut AiCx<'_>, up: u32, out_at: u32, origin: [u32; 3]) -> u32 {
    crate::firing_positions::eval::f26d100(cx, up, out_at, origin).await
}

/// `26d100` as `26bfa0` calls it: the same cast with the out point a block of four words the call fills (`edx`), the
/// origin a point of three; the sector (`eax`) and the out point as the callee left it.
pub async fn f26d100_into(cx: &mut AiCx<'_>, up: u32, out: [u32; 4], origin: [u32; 3]) -> (u32, [u32; 4]) {
    let mut record = [0u32; 23];
    record[9] = 0xffff;
    let mut mem = [
        Some(Mem::new(Slot::Reg(Reg::Ecx), &record)),
        Some(Mem::new(Slot::Stack(0), &origin)),
        Some(Mem::new(Slot::Reg(Reg::Edx), &out)),
    ];
    let sector = call_mem(cx, 0x26d100, &[(Reg::Eax, up)], &[0], &mut mem).await.eax;
    let w = &mem[2].as_ref().expect("the point comes back").words;
    (sector, [w[0], w[1], w[2], w[3]])
}

/// `270240` (`edx` and `ecx` two words, stack: the unit, a pointer to the point, a pointer to the 13-word matrix out):
/// the actor's frame for a point, `al` set when it made one.
pub async fn f270240(cx: &mut AiCx<'_>, a: u32, b: u32, unit: u32, point: [f32; 3]) -> Option<[u32; 13]> {
    let mut mem = [vec3(Slot::Stack(1), point), Some(Mem::new(Slot::Stack(2), &[0; 13]))];
    let ok = call_mem(cx, 0x270240, &[(Reg::Edx, a), (Reg::Ecx, b)], &[unit, 0, 0], &mut mem).await.eax as u8 != 0;
    ok.then(|| {
        let m = mem[1].as_ref().expect("the block comes back");
        std::array::from_fn(|i| m.words[i])
    })
}
