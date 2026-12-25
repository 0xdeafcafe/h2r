//! What every body shares: the timer records, the epilogue and the loop that
//! moves a shape's vertices into world space.

use runtime::CpuAbi;

use crate::callback_abi::READ_TSC;
use crate::shape_math::{M, R, Step, Trap};

/// One of the guest's general registers.
pub(super) type Reg = fn(&mut CpuAbi) -> &mut u32;

pub(super) const EAX: Reg = |c| &mut c.eax;
pub(super) const EBX: Reg = |c| &mut c.ebx;
pub(super) const ECX: Reg = |c| &mut c.ecx;
pub(super) const EDX: Reg = |c| &mut c.edx;
pub(super) const ESI: Reg = |c| &mut c.esi;
pub(super) const EDI: Reg = |c| &mut c.edi;

/// The monitor stream's head and end.
pub(super) const HEAD: u32 = 0x48_0154;
pub(super) const END: u32 = 0x48_0158;

/// A timed point: `mov [head], label; rdtsc; mov [esp + slot], eax;
/// mov reload, [esp + slot]; mov [head + 4], reload; add head, 0Ch;
/// mov [480154h], head`, taken while the head is below the end.
#[derive(Clone, Copy)]
pub(super) struct Record {
    /// The store of the label.
    at: u32,
    slot: u32,
    head: Reg,
    reload: Reg,
}

impl Record {
    pub(super) const fn new(at: u32, slot: u32, head: Reg, reload: Reg) -> Self {
        Self {
            at,
            slot,
            head,
            reload,
        }
    }

    /// From the `jae` after `cmp head, end`: with room, store the label and
    /// yield at the `rdtsc` for the adapter to read the counter.
    pub(super) fn open(self, m: &mut M, label: u32) -> R {
        if m.c.eflags & 1 == 0 {
            return Ok(());
        }
        let head = *(self.head)(m.c);
        m.w32(self.at, head, label)?;
        m.c.eip = self.at + 0x6;
        Err(Trap::Signal(READ_TSC))
    }

    /// The rest of the record, from the instruction after the `rdtsc`, with
    /// the counter in EDX:EAX.
    pub(super) fn commit(self, m: &mut M) -> R {
        m.w32(self.at + 0x8, m.sp(self.slot), m.c.eax)?;
        *(self.reload)(m.c) = m.r32(self.at + 0xc, m.sp(self.slot))?;
        let time = *(self.reload)(m.c);
        let head = *(self.head)(m.c);
        m.w32(self.at + 0x10, head.wrapping_add(4), time)?;
        let next = m.add(head, 0xc);
        *(self.head)(m.c) = next;
        m.w32(self.at + 0x16, HEAD, next)
    }
}

/// A body's closing record, from its `mov ecx, [480154h]` at `at`, and the
/// `pop edi; pop esi; pop ebx; mov esp, ebp; pop ebp; ret pops` after it.
#[derive(Clone, Copy)]
pub(super) struct Close {
    at: u32,
    slot: u32,
    reload: Reg,
    pops: u32,
}

impl Close {
    pub(super) const fn new(at: u32, slot: u32, reload: Reg, pops: u32) -> Self {
        Self {
            at,
            slot,
            reload,
            pops,
        }
    }

    fn record(self) -> Record {
        Record::new(self.at + 0xe, self.slot, ECX, self.reload)
    }

    pub(super) fn run(self, m: &mut M) -> Step {
        m.c.ecx = m.r32(self.at, HEAD)?;
        let end = m.r32(self.at + 0x6, END)?;
        m.cmp(m.c.ecx, end);
        self.record().open(m, 0x41_22b4)?;
        self.epilogue(m)
    }

    /// From the instruction after the record's `rdtsc`.
    pub(super) fn resumed(self, m: &mut M) -> Step {
        self.record().commit(m)?;
        self.epilogue(m)
    }

    fn epilogue(self, m: &mut M) -> Step {
        m.c.edi = m.pop(self.at + 0x2a)?;
        m.c.esi = m.pop(self.at + 0x2b)?;
        m.c.ebx = m.pop(self.at + 0x2c)?;
        m.leave(self.at + 0x2d, self.pops)
    }
}

/// The loop at `top`: each local vertex at `[source]` through the transform
/// at `[eax]`, stored at `[source + delta]`, `count` times (2 or 3).
pub(super) fn transform(m: &mut M, top: u32, [source, delta, count]: [Reg; 3]) -> R {
    for _ in 0..*count(m.c) {
        let at = *source(m.c);
        m.load_ps(top, 0, at)?;
        m.load_ps(top + 0x3, 1, m.c.eax.wrapping_add(0x30))?;
        m.load_ps(top + 0x7, 3, m.c.eax.wrapping_add(0x20))?;
        m.pick(2, 0, 0xaa);
        m.mulps(top + 0x12, 3, 2)?;
        m.load_ps(top + 0x15, 2, m.c.eax.wrapping_add(0x10))?;
        m.addps(top + 0x19, 3, 1)?;
        m.pick(1, 0, 0x55);
        m.mulps(top + 0x23, 2, 1)?;
        m.pick(1, 0, 0);
        m.load_ps(top + 0x2d, 0, m.c.eax)?;
        m.mulps(top + 0x30, 0, 1)?;
        m.addps(top + 0x33, 0, 2)?;
        m.addps(top + 0x36, 0, 3)?;
        let to = delta(m.c).wrapping_add(at);
        m.store_ps(top + 0x39, 0, to)?;
        *source(m.c) = m.add(at, 0x10);
        let left = *count(m.c);
        *count(m.c) = m.dec(left);
    }
    Ok(())
}
