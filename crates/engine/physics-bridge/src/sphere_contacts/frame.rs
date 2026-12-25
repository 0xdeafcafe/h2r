//! The C++ exception frame the constructors and queries link into `fs:[0]`.

use crate::shape_math::{M, R};

/// `push -1; push handler; mov eax, fs:[0]; push eax; mov fs:[0], esp`, the
/// 21 bytes from `at`.
pub(super) fn link(m: &mut M, at: u32, handler: u32) -> R {
    m.push(at, u32::MAX)?;
    m.push(at + 2, handler)?;
    m.c.eax = m.r32(at + 7, m.c.fs_base)?;
    m.push(at + 13, m.c.eax)?;
    m.w32(at + 14, m.c.fs_base, m.c.esp)
}

/// `mov ecx, [esp + slot]; mov fs:[0], ecx`, returning the next address.
pub(super) fn unlink(m: &mut M, at: u32, slot: u32) -> R<u32> {
    let next = at + if slot < 0x80 { 4 } else { 7 };
    m.c.ecx = m.stack(at, slot)?;
    m.w32(next, m.c.fs_base, m.c.ecx)?;
    Ok(next + 7)
}

/// `add esp, bytes`.
pub(super) fn drop_stack(m: &mut M, bytes: u32) {
    m.c.esp = m.add(m.c.esp, bytes);
}

/// `xor eax, eax`.
pub(super) fn clear_eax(m: &mut M) {
    m.test(0);
    m.c.eax = 0;
}
