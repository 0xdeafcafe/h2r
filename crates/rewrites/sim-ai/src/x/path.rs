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
use crate::path::route::{BuildDiscs, DiscSet};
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

/// `2c0d60` (`ecx` a pointer to the actor's vector or 0; stack: the actor's handle, the flags, a pointer to the
/// movement words, the set the search uses, the report set, the point, the reach, the aim, two request
/// words): the discs around the way, into the two sets.
pub async fn f2c0d60(cx: &mut AiCx<'_>, call_: &mut BuildDiscs<'_>) {
    let mut mem = [
        Some(Mem::new(Slot::Stack(3), &set_words(call_.discs))),
        Some(Mem::new(Slot::Stack(4), &set_words(call_.report))),
        vec3(Slot::Stack(5), call_.point),
        vec3(Slot::Stack(7), call_.aim),
    ];
    let stack = [
        call_.handle,
        call_.flags,
        call_.movement_at,
        0,
        0,
        0,
        call_.reach.to_bits(),
        0,
        call_.args[0],
        call_.args[1],
    ];
    call_mem(cx, 0x2c0d60, &[(Reg::Ecx, call_.actor_at)], &stack, &mut mem).await;
    *call_.discs = set_of(&mem[0].as_ref().expect("the block comes back"));
    *call_.report = set_of(&mem[1].as_ref().expect("the block comes back"));
}

/// `2c1fb0` (`esi` a pointer to the set, stack 0 the margin): the set's discs widened and counted.
pub async fn f2c1fb0(cx: &mut AiCx<'_>, set: &mut DiscSet, margin: f32) {
    let mut mem = [Some(Mem::new(Slot::Reg(Reg::Esi), &set_words(set)))];
    call_mem(cx, 0x2c1fb0, &[], &[margin.to_bits()], &mut mem).await;
    *set = set_of(&mem[0].as_ref().expect("the block comes back"));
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
}

fn trace_record(m: &Mem) -> TraceRecord {
    let w = &m.words;
    TraceRecord { hit: w[0] as u8 != 0, point: [f32::from_bits(w[1]), f32::from_bits(w[2]), f32::from_bits(w[3])], aux: w[4] }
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
