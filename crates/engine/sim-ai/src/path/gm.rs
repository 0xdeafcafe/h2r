//! Typed reads and writes of the guest's own memory for the path request's island: the path state, the
//! pathfinding element and the actor are the guest's data until their writers are ported, so the island
//! reads and writes them where they are, as retail does.

use crate::cx::AiCx;

pub(crate) fn r8(cx: &mut AiCx<'_>, at: u32) -> u8 {
    let mut b = [0u8; 1];
    cx.mem_read(at, &mut b);
    b[0]
}

pub(crate) fn r16(cx: &mut AiCx<'_>, at: u32) -> u16 {
    let mut b = [0u8; 2];
    cx.mem_read(at, &mut b);
    u16::from_le_bytes(b)
}

pub(crate) fn r32(cx: &mut AiCx<'_>, at: u32) -> u32 {
    cx.mem_u32(at)
}

pub(crate) fn rf(cx: &mut AiCx<'_>, at: u32) -> f32 {
    f32::from_bits(r32(cx, at))
}

pub(crate) fn rv3(cx: &mut AiCx<'_>, at: u32) -> [f32; 3] {
    [rf(cx, at), rf(cx, at + 4), rf(cx, at + 8)]
}

pub(crate) fn w8(cx: &mut AiCx<'_>, at: u32, v: u8) {
    cx.mem_write(at, &[v]);
}

pub(crate) fn w16(cx: &mut AiCx<'_>, at: u32, v: u16) {
    cx.mem_write(at, &v.to_le_bytes());
}

pub(crate) fn w32(cx: &mut AiCx<'_>, at: u32, v: u32) {
    cx.set_mem_u32(at, v);
}

pub(crate) fn wf(cx: &mut AiCx<'_>, at: u32, v: f32) {
    w32(cx, at, v.to_bits());
}

/// `rep movsd` / `movsb`: `len` bytes from `from` to `to`.
pub(crate) fn copy(cx: &mut AiCx<'_>, to: u32, from: u32, len: usize) {
    let mut b = vec![0u8; len];
    cx.mem_read(from, &mut b);
    cx.mem_write(to, &b);
}

/// The actor's record in the guest: `[[0x4f55f0] + 0x44] + (handle & 0xffff) * 0x888`.
pub(crate) fn actor_at(cx: &mut AiCx<'_>, handle: u32) -> u32 {
    let array = r32(cx, 0x004f_55f0);
    let data = r32(cx, array + 0x44);
    data.wrapping_add((handle & 0xffff).wrapping_mul(0x888))
}
