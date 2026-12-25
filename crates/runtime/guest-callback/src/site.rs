//! Registration and checked guest operations shared by native callback packages.
pub use crate::{add_flags, imul, inc_flags, leave, logic_flags, pop, push, sub_flags};
use runtime::events::ShimEvent;
use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};
pub type Run = fn(u32, &mut CpuAbi, &mut Guest) -> Result<TransferAbi, GuestFault>;

pub struct Site {
    pub entry: u32,
    /// The retail body's length and fingerprint.
    pub len: usize,
    pub hash: u64,
    pub run: Run,
    pub resumes: &'static [u32],
}

// A handler only borrows guest memory. These transfers stay inside
// the adapter until the memory borrow ends and the event can be published.
pub const GENERAL_PROTECTION: TransferAbi = TransferAbi::fault(ShimEvent::GENERAL_PROTECTION);
pub const DIVIDE_ERROR: TransferAbi = TransferAbi::fault(ShimEvent::DIVIDE_ERROR);
pub const SIMD_EXCEPTION: TransferAbi = TransferAbi::fault(ShimEvent::SIMD_EXCEPTION);
pub const X87_EXCEPTION: TransferAbi = TransferAbi::fault(ShimEvent::FP_ERROR);
pub const X87_UNMODELLED: TransferAbi = TransferAbi::stop(ShimEvent::UNMODELLED);
/// `rdtsc`: a handler sets `eip` to the instruction and returns this. The
/// adapter reads the counter into EDX:EAX with guest memory released, as
/// the clock takes the kernel lock, which comes first. It then runs the
/// handler again at `eip + 2`. This marker stays inside the adapter.
pub const READ_TSC: TransferAbi = TransferAbi::new(u32::MAX, 0, 0, 0, 0);

impl Site {
    pub fn invoke(
        &self,
        pc: u32,
        cpu: &mut CpuAbi,
        ctx: &mut runtime::ExecCtx,
    ) -> Result<TransferAbi, GuestFault> {
        use runtime::Event;
        use runtime::events::{GuestException, StopReason};

        // Each memory guard drops at the end of its statement.
        let mut transfer = (self.run)(pc, cpu, &mut ctx.memory())?;
        while transfer == READ_TSC {
            let now = ctx.runtime().read_tsc();
            (cpu.eax, cpu.edx) = (now as u32, (now >> 32) as u32);
            let next = cpu.eip.wrapping_add(2);
            transfer = (self.run)(next, cpu, &mut ctx.memory())?;
        }
        let pc = cpu.eip;
        let exception = match transfer {
            GENERAL_PROTECTION => GuestException::GeneralProtection,
            DIVIDE_ERROR => GuestException::DivideError,
            SIMD_EXCEPTION => GuestException::SimdException,
            X87_EXCEPTION => GuestException::FpError {
                status: cpu.x87.status,
            },
            X87_UNMODELLED => {
                return Ok(TransferAbi::stop(ctx.emit(Event::GeneratedStop {
                    pc,
                    saved_eip: pc,
                    reason: StopReason::Unmodelled,
                    backtrace: ctx.backtrace(pc),
                })));
            }
            _ => return Ok(transfer),
        };
        Ok(TransferAbi::fault(ctx.emit(Event::GuestException {
            pc,
            saved_eip: pc,
            exception,
            backtrace: ctx.backtrace(pc),
        })))
    }
}

pub const fn site(entry: u32, len: usize, hash: u64, run: Run, resumes: &'static [u32]) -> Site {
    Site {
        entry,
        len,
        hash,
        run,
        resumes,
    }
}
pub fn push_at(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32, value: u32) -> Result<(), GuestFault> {
    cpu.eip = pc;
    push(cpu, mem, value)
}

pub fn pop_at(cpu: &mut CpuAbi, mem: &Guest, pc: u32) -> Result<u32, GuestFault> {
    cpu.eip = pc;
    pop(cpu, mem)
}

pub fn read(cpu: &mut CpuAbi, mem: &Guest, pc: u32, at: u32) -> Result<u32, GuestFault> {
    cpu.eip = pc;
    mem.u32(at)
}

pub fn write(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    pc: u32,
    at: u32,
    value: u32,
) -> Result<(), GuestFault> {
    cpu.eip = pc;
    mem.set_u32(at, value)
}

/// `[esp + offset]`.
pub fn stack(cpu: &mut CpuAbi, mem: &Guest, pc: u32, offset: u32) -> Result<u32, GuestFault> {
    let at = cpu.esp.wrapping_add(offset);
    read(cpu, mem, pc, at)
}

pub fn call(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    pc: u32,
    target: u32,
    resume: u32,
) -> Result<TransferAbi, GuestFault> {
    cpu.eip = pc;
    mem.call(cpu, target, resume)
}

pub fn ret(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    pc: u32,
    pops: u32,
) -> Result<TransferAbi, GuestFault> {
    cpu.eip = pc;
    mem.ret(cpu, pops)
}

pub fn byte(cpu: &mut CpuAbi, mem: &Guest, pc: u32, at: u32) -> Result<u8, GuestFault> {
    cpu.eip = pc;
    mem.u8(at)
}

pub fn word(cpu: &mut CpuAbi, mem: &Guest, pc: u32, at: u32) -> Result<u16, GuestFault> {
    cpu.eip = pc;
    mem.u16(at)
}

pub fn set_byte(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    pc: u32,
    at: u32,
    value: u8,
) -> Result<(), GuestFault> {
    cpu.eip = pc;
    mem.set_u8(at, value)
}

pub fn set_word(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    pc: u32,
    at: u32,
    value: u16,
) -> Result<(), GuestFault> {
    cpu.eip = pc;
    mem.set_u16(at, value)
}

pub fn test(cpu: &mut CpuAbi, value: u32) -> bool {
    logic_flags(cpu, value);
    value != 0
}

pub fn zero(cpu: &mut CpuAbi) -> u32 {
    logic_flags(cpu, 0);
    0
}

/// `dec`, which keeps CF.
pub fn dec(cpu: &mut CpuAbi, a: u32) -> u32 {
    let (carry, defined) = (cpu.eflags & 1, cpu.eflags_defined & 1);
    sub_flags(cpu, a, 1, 32);
    cpu.eflags = cpu.eflags & !1 | carry;
    cpu.eflags_defined = cpu.eflags_defined & !1 | defined;
    a.wrapping_sub(1)
}

pub fn set_al(cpu: &mut CpuAbi, value: u8) {
    cpu.eax = cpu.eax & !0xff | u32::from(value);
}

/// A group of native routines selected together by a profile. Calls pass
/// control immediately. References are pointers saved for later dispatch.
pub struct Family {
    pub feature: &'static str,
    pub name: &'static str,
    pub sites: &'static [Site],
    pub callees: &'static [(u32, u32)],
    pub references: &'static [u32],
}

impl Family {
    pub fn entries(&self) -> impl Iterator<Item = u32> {
        self.sites.iter().map(|s| s.entry)
    }

    pub fn targets(&self) -> impl Iterator<Item = u32> {
        self.callees
            .iter()
            .map(|&(target, _)| target)
            .chain(self.references.iter().copied())
    }

    pub fn install<'a>(
        &self,
        dispatch: &mut runtime::Dispatch,
        bytes: impl Fn(u32, usize) -> Option<&'a [u8]>,
        selected: impl Iterator<Item = u32>,
    ) -> Result<(), String> {
        install(dispatch, self.name, self.sites, bytes, selected)
    }
}

/// Check the whole selection before changing dispatch. Entries and return
/// sites have separate namespaces. A return may also start another routine.
pub fn install<'a>(
    dispatch: &mut runtime::Dispatch,
    name: &'static str,
    sites: &'static [Site],
    bytes: impl Fn(u32, usize) -> Option<&'a [u8]>,
    selected: impl Iterator<Item = u32>,
) -> Result<(), String> {
    use std::collections::BTreeSet;

    let mut entries = BTreeSet::new();
    let mut resumes = BTreeSet::new();
    let mut ready = Vec::new();
    for entry in selected {
        let site = sites
            .iter()
            .find(|s| s.entry == entry)
            .ok_or_else(|| format!("unknown {name} at {entry:#x}"))?;
        if dispatch.override_name(entry).is_some() || !entries.insert(entry) {
            return Err(format!("duplicate {name} at {entry:#x}"));
        }
        for &pc in site.resumes {
            if dispatch.resume_claimed(pc) || !resumes.insert(pc) {
                return Err(format!("duplicate {name} resume at {pc:#x}"));
            }
        }
        if bytes(entry, site.len).map(crate::fnv64) != Some(site.hash) {
            return Err(format!("unexpected {name} at {entry:#x}"));
        }
        ready.push(site);
    }
    for site in ready {
        let entry = site.entry;
        dispatch.register_override(entry, name, move |cpu, ctx, _| site.invoke(entry, cpu, ctx));
        dispatch.implement_resumes(entry, site.resumes, move |cpu, ctx, pc| {
            site.invoke(pc, cpu, ctx)
        });
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
