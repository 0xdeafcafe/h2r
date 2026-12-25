//! Havok's readers: `hkBufferedStreamReader` over an inner
//! `hkStreamReader`, and `hkStreamReader::skip`. Calls stay guest calls, so
//! every loop returns to the dispatcher once per iteration. See
//! docs/recompiler/emit/lift-pruning.md.
//!
//! EIP is set to the retail instruction before each access, so a fault
//! reports it.

mod buffered;
mod lifetime;
mod position;
#[cfg(test)]
mod tests;

use crate::callback_abi::*;
use buffered::{read_bytes, refill, skip, skip_unbuffered};
use lifetime::{construct, destroy};
use position::{is_ok, mark_supported, rewind, seek, seek_tell_supported, set_mark, tell};
use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};

const REFILL: u32 = 0x2d_9850;
const COPY: u32 = 0x2d_8db0;
const MOVE: u32 = 0x2d_8dd0;
const DEBUG_RELEASE: u32 = 0x27_9740;

/// Every fixed callee and the bytes of arguments it pops.
pub(crate) const CALLEES: [(u32, u32); 4] = [(REFILL, 0), (COPY, 0), (MOVE, 0), (DEBUG_RELEASE, 0)];

/// The exception handler the constructor and destructor register.
const UNWIND: u32 = 0x37_3d68;
pub(crate) const REFERENCES: [u32; 1] = [UNWIND];

/// Byte offsets in `hkBufferedStreamReader`.
mod reader {
    pub(super) const REFERENCES: u32 = 6;
    pub(super) const INNER: u32 = 8;
    pub(super) const BUFFER: u32 = 0xc;
    pub(super) const CURRENT: u32 = 0x10;
    pub(super) const END: u32 = 0x14;
    pub(super) const CAPACITY: u32 = 0x18;
    pub(super) const MARK: u32 = 0x1c;
    pub(super) const MARK_LIMIT: u32 = 0x20;
}

/// `hkStreamReader`'s vtable offsets.
mod method {
    pub(super) const IS_OK: u32 = 4;
    pub(super) const READ: u32 = 8;
    pub(super) const SEEK_TELL_SUPPORTED: u32 = 0x1c;
    pub(super) const SEEK: u32 = 0x20;
    pub(super) const TELL: u32 = 0x24;
}

/// The global holding the Havok memory manager.
const MEMORY: u32 = 0x48_0118;

/// A virtual call through `table`.
fn vcall(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    pc: u32,
    table: u32,
    offset: u32,
    resume: u32,
) -> Result<TransferAbi, GuestFault> {
    let target = read(cpu, mem, pc, table.wrapping_add(offset))?;
    call(cpu, mem, pc, target, resume)
}

/// `cmp byte [eax], 0` on a returned `hkBool`.
fn returned_bool(cpu: &mut CpuAbi, mem: &Guest, pc: u32) -> Result<bool, GuestFault> {
    let value = byte(cpu, mem, pc, cpu.eax)?;
    sub_flags(cpu, value.into(), 0, 8);
    Ok(value != 0)
}

// In address order.
pub(crate) static SITES: [Site; 13] = [
    site(
        REFILL,
        240,
        0x272f787ae19650b7,
        refill,
        &[0x2d_9861, 0x2d_98d1, 0x2d_9919],
    ),
    site(
        0x2d_9940,
        134,
        0x8abd36842e06bcb7,
        read_bytes,
        &[0x2d_996d, 0x2d_9983, 0x2d_99a3],
    ),
    site(0x2d_99d0, 70, 0xe7059ea8efa9ea87, skip, &[0x2d_99ee]),
    site(0x2d_9a20, 51, 0x96672016a8bac318, is_ok, &[0x2d_9a36]),
    site(0x2d_9a60, 17, 0x0524174b74e51156, mark_supported, &[]),
    site(0x2d_9a80, 30, 0x14e9ece2a739b86b, set_mark, &[]),
    site(0x2d_9aa0, 19, 0xbb224403ca1241fc, rewind, &[]),
    site(
        0x2d_9ac0,
        49,
        0xdaf18991cc6ccc75,
        seek_tell_supported,
        &[0x2d_9ad4],
    ),
    site(0x2d_9b00, 25, 0x72dbfa118bf1c455, seek, &[]),
    site(0x2d_9b20, 30, 0x39adc85b3df6f003, tell, &[0x2d_9b31]),
    site(
        0x2d_9b40,
        129,
        0x40b3d1ecb03eab47,
        destroy,
        &[0x2d_9b84, 0x2d_9b9b, 0x2d_9baa],
    ),
    site(0x2d_9c00, 119, 0x26f151855fd1f683, construct, &[0x2d_9c60]),
    site(
        0x2d_9c80,
        84,
        0xe1e1ba9c2d71a808,
        skip_unbuffered,
        &[0x2d_9cbc],
    ),
];
