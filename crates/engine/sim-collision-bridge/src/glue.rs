//! Collision-specific memory views and floating-point preconditions.
pub use guest_callback::{
    Memory, Result, add_flags, at, call, inc_flags, logic_flags, pop, push, ret, sub_flags,
};
use runtime::{CpuAbi, Guest};

/// The fast-path float environment: masked SSE exceptions, all x87
/// exceptions masked, no stack fault pending, and no extended x87
/// precision.
pub fn supported(cpu: &CpuAbi) -> bool {
    cpu.mxcsr & 0x1f80 == 0x1f80
        && cpu.x87.control & 0x3f == 0x3f
        && cpu.x87.status & 0x80 == 0
        && cpu.x87.control & 0x300 != 0x100
}

const PAGE: u32 = 0x1000;

/// Every physical piece of a readable range, half-open, page by page:
/// the loader and the kernel map page by page onto unrelated storage, so
/// a range that crosses a page need not be contiguous. Contiguous pieces
/// merge.
pub fn physical_spans(g: &Guest, addr: u32, len: usize) -> Option<crate::preflight::Spans> {
    let end = u64::from(addr)
        .checked_add(len as u64)
        .filter(|&e| e <= 1 << 32)?;
    let mut spans = crate::preflight::Spans::new();
    let mut at = u64::from(addr);
    while at < end {
        let next = ((at | u64::from(PAGE - 1)) + 1).min(end);
        let lo = u64::from(g.physical_read(at as u32, (next - at) as usize)?);
        match spans.last_mut() {
            Some(last) if last.1 == lo => last.1 = lo + (next - at),
            _ => spans.push((lo, lo + (next - at))),
        }
        at = next;
    }
    Some(spans)
}

/// Guest memory as `sim_collision`'s readers take it ([`sim_collision::GuestRead`]):
/// the wide searches and key filters read a pane's mask word through it.
pub struct Words<'a, M: ?Sized>(pub &'a M);

impl<M: Memory + ?Sized> sim_collision::GuestRead for Words<'_, M> {
    fn read(&self, addr: u32, dst: &mut [u8]) -> std::result::Result<(), sim_collision::Fault> {
        self.0
            .read_bytes(addr, dst, 1)
            .map_err(|_| sim_collision::Fault { addr })
    }
}
