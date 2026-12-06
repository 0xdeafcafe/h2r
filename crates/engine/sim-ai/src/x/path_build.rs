//! `x::path_build`: the guest functions the path build's first half (`26f150` to `270640`,
//! [`crate::path::build`]) leaves for, as its ports call them. Each wrapper's doc comment names the
//! register or stack slot of every argument, read from the callee's prologue and its callers' pushes.
//!
//! A matrix is the 13 words the callees write (a scale, a 3 by 3 rotation, a position); a pointer into
//! the guest's own memory is passed as the address it is, a block the port owns is a [`Mem`] the host
//! puts in scratch and reads back.

use super::{call, call_mem, vec3};
use crate::cx::AiCx;
use crate::entry::{Mem, Reg, Slot};

/// The words of a matrix.
pub const MATRIX: usize = 13;

/// `fa1a0` (`eax` and `ecx` two points, `esi` a vector out whose third word the caller seeds with the limit; stack:
/// the limit, `1.0`, 0, 0, 0, 1, 0, 0, 0, 0, 0): the test of `ecx`'s point against `eax`'s under the table's limit.
/// `al` is the answer; the vector out is not read again.
pub async fn ffa1a0(cx: &mut AiCx<'_>, from: [f32; 3], to: [f32; 3], limit: f32) -> bool {
    let mut mem = [
        vec3(Slot::Reg(Reg::Eax), from),
        vec3(Slot::Reg(Reg::Ecx), to),
        Some(Mem::new(Slot::Reg(Reg::Esi), &[0, 0, limit.to_bits()])),
    ];
    let stack = [limit.to_bits(), 1.0f32.to_bits(), 0, 0, 0, 1, 0, 0, 0, 0, 0];
    call_mem(cx, 0xfa1a0, &[], &stack, &mut mem).await.eax as u8 != 0
}

/// `b8d30` (`ebx` the records out, `cl` zero; stack: the unit, the marker kind, the room in records): up to `count` records
/// of 28 words (0x70 bytes) the unit's model markers of that kind make, from the first of `dest`. The answer is `eax` whole
/// (the count in `ax`).
pub async fn fb8d30_records(cx: &mut AiCx<'_>, unit: u32, marker: u32, count: u32, dest: &mut [u32]) -> u32 {
    let mut bytes = super::obj::words_to_bytes(dest);
    if let Some(eax) = cx.host.marker_lookup(&*cx.objects, unit, marker, count, None, &mut bytes) {
        super::obj::bytes_to_words(&bytes, dest);
        return eax;
    }
    let mut mem = [Some(Mem::new(Slot::Reg(Reg::Ebx), dest))];
    let ret = call_mem(cx, 0xb8d30, &[(Reg::Ecx, 0)], &[unit, marker, count], &mut mem).await;
    dest.copy_from_slice(&mem[0].as_ref().expect("the block comes back").words);
    ret.eax
}

/// `10f9b0` (`ecx` the unit, `al` zero; stack: two words, 3, a pointer to the 13-word matrix out): the matrix of a
/// unit's node chain. `al` is whether it made one.
pub async fn f10f9b0(cx: &mut AiCx<'_>, unit: u32, a: u32, b: u32) -> Option<[u32; MATRIX]> {
    let mut mem = [Some(Mem::new(Slot::Stack(3), &[0; MATRIX]))];
    let ok = call_mem(cx, 0x10f9b0, &[(Reg::Ecx, unit), (Reg::Eax, 0)], &[a, b, 3, 0], &mut mem).await.eax as u8 != 0;
    ok.then(|| matrix_of(&mem[0]))
}

/// `1420f0` (`eax` a pointer to the up vector, `ecx` a pointer to the direction, `esi` a pointer to the origin, `edx` a
/// pointer to the 13-word matrix out): the matrix of a frame looking along the direction, at the origin.
pub async fn f1420f0(cx: &mut AiCx<'_>, up_at: u32, direction: [u32; 3], origin: [u32; 3]) -> [u32; MATRIX] {
    let mut mem = [
        Some(Mem::new(Slot::Reg(Reg::Ecx), &direction)),
        Some(Mem::new(Slot::Reg(Reg::Edx), &[0; MATRIX])),
        Some(Mem::new(Slot::Reg(Reg::Esi), &origin)),
    ];
    call_mem(cx, 0x1420f0, &[(Reg::Eax, up_at)], &[], &mut mem).await;
    matrix_of(&mem[1])
}

/// `141590` (`eax` a pointer to the 13-word matrix out, `ecx` a pointer to the matrix in): the inverse frame.
pub async fn f141590(cx: &mut AiCx<'_>, source: &[u32; MATRIX]) -> [u32; MATRIX] {
    let mut mem = [Some(Mem::new(Slot::Reg(Reg::Eax), &[0; MATRIX])), Some(Mem::new(Slot::Reg(Reg::Ecx), source))];
    call_mem(cx, 0x141590, &[], &[], &mut mem).await;
    matrix_of(&mem[0])
}

/// `142a60` (`ecx` a pointer to the first matrix, `edx` a pointer to the second, stack 0 a pointer to the 13-word matrix
/// out): the product of the two frames, into `out`.
pub async fn f142a60(cx: &mut AiCx<'_>, first: &[u32; MATRIX], second: &[u32; MATRIX], out: &mut [u32; MATRIX]) {
    let mut mem = [
        Some(Mem::new(Slot::Reg(Reg::Ecx), first)),
        Some(Mem::new(Slot::Reg(Reg::Edx), second)),
        Some(Mem::new(Slot::Stack(0), out)),
    ];
    call_mem(cx, 0x142a60, &[], &[0], &mut mem).await;
    *out = matrix_of(&mem[2]);
}

/// `26c4e0` (`eax` a pointer to the start, `ecx` a pointer to the end, `esi` a pointer to the 0x24-byte record; stack:
/// the world, the sector, the end's tag, the filter): the trace from a point to a point over guest points. `al` is whether
/// it stopped.
pub async fn f26c4e0_at(cx: &mut AiCx<'_>, from_at: u32, to_at: u32, world: u32, sector: u32, to: u32, filter: u32) -> bool {
    let mut mem = [Some(Mem::new(Slot::Reg(Reg::Esi), &[0; 9]))];
    call_mem(cx, 0x26c4e0, &[(Reg::Eax, from_at), (Reg::Ecx, to_at)], &[world, sector, to, filter], &mut mem).await.eax as u8 != 0
}

fn matrix_of(m: &Option<Mem>) -> [u32; MATRIX] {
    let m = m.as_ref().expect("the block comes back");
    std::array::from_fn(|i| m.words[i])
}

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
    crate::path::refs::f271fd0(cx, state, record as u16, word as i16);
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
    crate::path::refs::f271ef0(cx, state, position as i16);
}

/// `271e50` (`eax` the path state, `dx` a heap position): sifts the open list's entry at the position up.
pub async fn f271e50(cx: &mut AiCx<'_>, state: u32, position: u16) {
    crate::path::refs::f271e50(cx, state, position as i16);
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
