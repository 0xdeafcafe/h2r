//! `x::path_build`: the guest functions the path state's setup and search loop (`path::build2`, lane 13)
//! leaves for. Each wrapper's doc comment names the register or stack slot of every argument, read from the
//! callee's prologue and its callers' pushes. A pointer into the path state is passed as the guest address it
//! is; a vector the port owns is a [`Mem`] block the host puts in scratch.

use super::{call, call_mem, vec3};
use crate::cx::AiCx;
use crate::entry::{Mem, Reg, Slot};

/// `272740` (`eax` a pointer to the segment's start, `edx` a pointer to its end, `esi` a pointer to a point, `ecx` a
/// pointer to the vector out): the point of the segment nearest the point (the end when the segment is a point).
pub async fn f272740(cx: &mut AiCx<'_>, start: [f32; 3], end: [f32; 3], near_at: u32) -> [f32; 3] {
    let mut mem = [vec3(Slot::Reg(Reg::Eax), start), vec3(Slot::Reg(Reg::Edx), end), Some(Mem::new(Slot::Reg(Reg::Ecx), &[0; 3]))];
    call_mem(cx, 0x272740, &[(Reg::Esi, near_at)], &[], &mut mem).await;
    mem[2].as_ref().expect("the block comes back").to_floats::<3>()
}

/// `210be0` (`eax` a pointer to the three floats out, `ecx` a pointer to the point `a`, `ebx` a pointer to the point
/// `b`; the points are guest memory of four words, the sector at `+0xc`): `b - a`, in `a`'s frame when it has one. The
/// vector is written where `out_at` points.
pub async fn f210be0(cx: &mut AiCx<'_>, out_at: u32, a_at: u32, b_at: u32) {
    call(cx, 0x210be0, &[(Reg::Eax, out_at), (Reg::Ecx, a_at), (Reg::Ebx, b_at)], &[]).await;
}

/// `271fd0` (`eax` the path state, stack 0 a record's number, stack 1 a word; `ret 8`): the record joins the open list
/// (at most `0x400` entries, `[+0x110b0]` counts them) and sifts up (`271e50`).
pub async fn f271fd0(cx: &mut AiCx<'_>, state: u32, record: u32, word: u32) {
    call(cx, 0x271fd0, &[(Reg::Eax, state)], &[record, word]).await;
}

/// `210be0` as the search loop calls it (`eax` a pointer to the three floats out, `ecx` a pointer to the point `a`, which
/// the port holds, `ebx` a pointer to the point `b` in the guest): `b - a`.
pub async fn f210be0_from(cx: &mut AiCx<'_>, a: [u32; 4], b_at: u32) -> [f32; 3] {
    let mut mem = [Some(Mem::new(Slot::Reg(Reg::Eax), &[0; 3])), Some(Mem::new(Slot::Reg(Reg::Ecx), &a))];
    call_mem(cx, 0x210be0, &[(Reg::Ebx, b_at)], &[], &mut mem).await;
    mem[0].as_ref().expect("the block comes back").to_floats::<3>()
}

/// `1fa6b0` (`ecx` the sector's record, `edx` the pathfinding element): whether the sector's gate is shut (`al`).
/// [`super::path::f1fa6b0`] takes the sector's number as a word; the search loop's is a dword.
pub async fn f1fa6b0_at(cx: &mut AiCx<'_>, net: u32, record_at: u32) -> bool {
    call(cx, 0x1fa6b0, &[(Reg::Ecx, record_at), (Reg::Edx, net)], &[]).await.eax as u8 != 0
}

/// `271ef0` (`eax` the path state, `ecx` a heap position, the word `bx`): sifts the open list's entry at the position
/// down.
pub async fn f271ef0(cx: &mut AiCx<'_>, state: u32, position: u32) {
    call(cx, 0x271ef0, &[(Reg::Eax, state), (Reg::Ecx, position)], &[]).await;
}

/// `271e50` (`eax` the path state, `dx` a heap position): sifts the open list's entry at the position up.
pub async fn f271e50(cx: &mut AiCx<'_>, state: u32, position: u16) {
    call(cx, 0x271e50, &[(Reg::Eax, state), (Reg::Edx, u32::from(position))], &[]).await;
}

/// The most edges `272020` writes: the 0x30-byte entries fit the search loop's frame (`0xc00` bytes).
pub const MAX_EDGES: usize = 64;

/// `272020` (stack: the pathfinding element, the record the search expands, a pointer to the edge array out, the path
/// state; `ret 0x10`; the count in `ax`): the ways out of the record, each of 0x30 bytes (twelve words): the sector
/// `+0`, the flags `+4`, the kind and a hint's number `+8` and `+0xc`, the edge's point `+0x10` (four words, the sector
/// at `+0x1c`), its direction `+0x20` and three flag bytes `+0x2c`. A count of zero or less is none.
pub async fn f272020(cx: &mut AiCx<'_>, net: u32, record_at: u32, state: u32) -> Vec<[u32; 12]> {
    let mut mem = [Some(Mem::new(Slot::Stack(2), &[0; MAX_EDGES * 12]))];
    let n = call_mem(cx, 0x272020, &[], &[net, record_at, 0, state], &mut mem).await.eax as u16 as i16;
    if n <= 0 {
        return Vec::new();
    }
    assert!(n as usize <= MAX_EDGES, "sim-ai: 272020 answered {n} edges, past its frame's {MAX_EDGES}");
    let words = &mem[0].as_ref().expect("the block comes back").words;
    (0..n as usize).map(|i| std::array::from_fn(|k| words[i * 12 + k])).collect()
}

/// `272810` (`esi` a pointer to the record's point, `edi` the path state, `ecx` a pointer to the edge's point, which the
/// port holds, stack 0 a pointer to the float out; `ret 4`; the float in `xmm0`): the way the extra goal changes the cost
/// of the step. Returns the `xmm0` and the float out.
pub async fn f272810(cx: &mut AiCx<'_>, from_at: u32, state: u32, to: [u32; 4]) -> (f32, f32) {
    let mut mem = [Some(Mem::new(Slot::Reg(Reg::Ecx), &to)), Some(Mem::new(Slot::Stack(0), &[0]))];
    let ret = call_mem(cx, 0x272810, &[(Reg::Esi, from_at), (Reg::Edi, state)], &[0], &mut mem).await;
    (ret.float, f32::from_bits(mem[1].as_ref().expect("the block comes back").words[0]))
}
