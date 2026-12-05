//! The AI's marker lookups (`b8d30`) answered in Rust, with no guest call and so no seam around it
//! (docs/rewrites/engine/markers.md, "Callers in Rust"). The lookup is the port
//! [`crate::sim_native::marker::lookup`] run over a [`View`]: the objects as the AI's store holds
//! them now ([`PoolMem`], the table seen as guest memory), the guest's memory for everything else
//! (the tags, the model's marker groups, the image's constants), and two buffers the call writes
//! (its frame and its records). Nothing reaches the guest's object memory, so no scatter is owed
//! before the call and no import after it.

use guest_layout::Mem as _;
use guest_layout::memory::GuestMemory;
use runtime::GuestFault;
use runtime::guest::{Access, FaultReason};
use sim_objects::{ObjectTable, PoolMem};

use crate::sim_native::{Memory, marker};

/// The MXCSR the guest runs the AI under: round to nearest, every exception masked
/// (`hs_runtime::host::eye` takes the same). A lookup writes no MXCSR back: its sticky flags are
/// read by nothing.
const MXCSR: u32 = 0x1f80;
/// Bytes of the lookup's frame the view holds: the lookup writes 32 bytes below the return address
/// and reads its three arguments above it.
const FRAME_BELOW: u32 = 0x20;
const FRAME_BYTES: usize = 0x30;

fn fault(addr: u32, len: usize, access: Access) -> GuestFault {
    GuestFault { addr, len, access, reason: FaultReason::Unmapped }
}

/// A span of `bytes` placed at `base`: the part of `[addr, addr + len)` it holds, as an offset, when
/// it holds the whole.
fn within(base: u32, bytes: usize, addr: u32, len: usize) -> Option<usize> {
    let off = addr.checked_sub(base)? as usize;
    (off.checked_add(len)? <= bytes).then_some(off)
}

/// Whether `[addr, addr + len)` touches the span of `bytes` at `base`.
fn touches(base: u32, bytes: usize, addr: u32, len: usize) -> bool {
    u64::from(addr) < u64::from(base) + bytes as u64 && u64::from(addr) + len as u64 > u64::from(base)
}

/// The memory a lookup runs over.
struct View<'a> {
    guest: &'a dyn GuestMemory,
    pool: PoolMem<'a>,
    frame_at: u32,
    frame: [u8; FRAME_BYTES],
    out_at: u32,
    out: &'a mut [u8],
}

impl Memory for View<'_> {
    fn read_bytes(&self, addr: u32, dst: &mut [u8], _alignment: u32) -> Result<(), GuestFault> {
        let len = dst.len();
        if let Some(off) = within(self.out_at, self.out.len(), addr, len) {
            dst.copy_from_slice(&self.out[off..off + len]);
            return Ok(());
        }
        if let Some(off) = within(self.frame_at, FRAME_BYTES, addr, len) {
            dst.copy_from_slice(&self.frame[off..off + len]);
            return Ok(());
        }
        // A span half in a buffer, or half in a body, is a fault: the guest's copy of it is not
        // the lookup's.
        if touches(self.out_at, self.out.len(), addr, len) || touches(self.frame_at, FRAME_BYTES, addr, len) {
            return Err(fault(addr, len, Access::Read));
        }
        match self.pool.read_bytes(addr, dst) {
            Ok(()) => return Ok(()),
            Err(_) if self.pool.overlaps(addr, len) => return Err(fault(addr, len, Access::Read)),
            Err(_) => {}
        }
        self.guest.read(addr, dst).map_err(|f| fault(f.addr, f.len as usize, Access::Read))
    }

    fn write_bytes(&mut self, addr: u32, src: &[u8], _alignment: u32) -> Result<(), GuestFault> {
        let len = src.len();
        if let Some(off) = within(self.out_at, self.out.len(), addr, len) {
            self.out[off..off + len].copy_from_slice(src);
            return Ok(());
        }
        if let Some(off) = within(self.frame_at, FRAME_BYTES, addr, len) {
            self.frame[off..off + len].copy_from_slice(src);
            return Ok(());
        }
        Err(fault(addr, len, Access::Write))
    }
}

/// `b8d30(object, name, capacity)` with `cl` clear over the objects of `table`: `out` is the bytes
/// at the guest address `out_at` the records go to (what the caller holds there now; the lookup
/// writes the records, or the root frame, into it), `frame_at` the address of the call's frame in
/// the guest's stack scratch. The answer is `eax` whole.
///
/// `None`, with `out` unchanged, when the lookup cannot be answered
/// from the table and the guest's memory alone: it reads an object the table does not hold, it
/// writes past `out`, or the guest's memory refuses a read. The caller then makes the guest call,
/// which gives the answer (and the fault) the guest gives. A decline of the kernel panics by name,
/// as the guest call's does.
pub fn lookup(
    guest: &dyn GuestMemory,
    table: &ObjectTable,
    object: u32,
    name: u32,
    capacity: u32,
    frame_at: u32,
    out_at: u32,
    out: &mut [u8],
) -> Option<u32> {
    // The call writes a copy, so a refusal leaves the caller's bytes as they were.
    let mut work = out.to_vec();
    let mut view = View {
        guest,
        pool: PoolMem::new(table),
        frame_at: frame_at.wrapping_sub(FRAME_BELOW),
        frame: [0; FRAME_BYTES],
        out_at,
        out: &mut work,
    };
    let eax = marker::lookup(&mut view, MXCSR, frame_at, object, name, capacity, out_at).ok()?;
    out.copy_from_slice(&work);
    Some(eax)
}

#[cfg(test)]
mod tests;
