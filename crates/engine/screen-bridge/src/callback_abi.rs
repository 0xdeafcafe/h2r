//! The checked operations common to screen event handlers and constructors.
pub(crate) use guest_callback::{
    add_flags, imul, inc_flags, leave, logic_flags, pop, push, sub_flags,
};
use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};
pub(crate) type Run = fn(u32, &mut CpuAbi, &mut Guest) -> Result<TransferAbi, GuestFault>;

pub(crate) struct Site {
    pub(crate) entry: u32,
    /// The retail body's length and fingerprint.
    pub(crate) len: usize,
    pub(crate) hash: u64,
    pub(crate) run: Run,
    pub(crate) resumes: &'static [u32],
}

pub(crate) const fn site(
    entry: u32,
    len: usize,
    hash: u64,
    run: Run,
    resumes: &'static [u32],
) -> Site {
    Site {
        entry,
        len,
        hash,
        run,
        resumes,
    }
}
pub(crate) fn push_at(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    pc: u32,
    value: u32,
) -> Result<(), GuestFault> {
    cpu.eip = pc;
    push(cpu, mem, value)
}

pub(crate) fn pop_at(cpu: &mut CpuAbi, mem: &Guest, pc: u32) -> Result<u32, GuestFault> {
    cpu.eip = pc;
    pop(cpu, mem)
}

pub(crate) fn read(cpu: &mut CpuAbi, mem: &Guest, pc: u32, at: u32) -> Result<u32, GuestFault> {
    cpu.eip = pc;
    mem.u32(at)
}

pub(crate) fn write(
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
pub(crate) fn stack(
    cpu: &mut CpuAbi,
    mem: &Guest,
    pc: u32,
    offset: u32,
) -> Result<u32, GuestFault> {
    let at = cpu.esp.wrapping_add(offset);
    read(cpu, mem, pc, at)
}

pub(crate) fn call(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    pc: u32,
    target: u32,
    resume: u32,
) -> Result<TransferAbi, GuestFault> {
    cpu.eip = pc;
    mem.call(cpu, target, resume)
}

pub(crate) fn ret(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    pc: u32,
    pops: u32,
) -> Result<TransferAbi, GuestFault> {
    cpu.eip = pc;
    mem.ret(cpu, pops)
}

pub(crate) fn byte(cpu: &mut CpuAbi, mem: &Guest, pc: u32, at: u32) -> Result<u8, GuestFault> {
    cpu.eip = pc;
    mem.u8(at)
}

pub(crate) fn word(cpu: &mut CpuAbi, mem: &Guest, pc: u32, at: u32) -> Result<u16, GuestFault> {
    cpu.eip = pc;
    mem.u16(at)
}

pub(crate) fn set_byte(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    pc: u32,
    at: u32,
    value: u8,
) -> Result<(), GuestFault> {
    cpu.eip = pc;
    mem.set_u8(at, value)
}

pub(crate) fn set_word(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    pc: u32,
    at: u32,
    value: u16,
) -> Result<(), GuestFault> {
    cpu.eip = pc;
    mem.set_u16(at, value)
}

pub(crate) fn test(cpu: &mut CpuAbi, value: u32) -> bool {
    logic_flags(cpu, value);
    value != 0
}

pub(crate) fn zero(cpu: &mut CpuAbi) -> u32 {
    logic_flags(cpu, 0);
    0
}

/// `dec`, which keeps CF.
pub(crate) fn dec(cpu: &mut CpuAbi, a: u32) -> u32 {
    let (carry, defined) = (cpu.eflags & 1, cpu.eflags_defined & 1);
    sub_flags(cpu, a, 1, 32);
    cpu.eflags = cpu.eflags & !1 | carry;
    cpu.eflags_defined = cpu.eflags_defined & !1 | defined;
    a.wrapping_sub(1)
}

pub(crate) fn set_al(cpu: &mut CpuAbi, value: u8) {
    cpu.eax = cpu.eax & !0xff | u32::from(value);
}
