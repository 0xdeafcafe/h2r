//! `x::path_build`: the guest functions the path build's first half (`26f150` to `270640`,
//! [`crate::path::build`]) leaves for, as its ports call them. Each wrapper's doc comment names the
//! register or stack slot of every argument, read from the callee's prologue and its callers' pushes.
//!
//! A matrix is the 13 words the callees write (a scale, a 3 by 3 rotation, a position); a pointer into
//! the guest's own memory is passed as the address it is, a block the port owns is a [`Mem`] the host
//! puts in scratch and reads back.

use super::{call_mem, vec3};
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
