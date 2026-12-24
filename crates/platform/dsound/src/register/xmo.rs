//! Synchronous XMO packet helpers shared by DirectSound and XPP. The
//! callback or kernel call runs with the guest frame intact and no locks
//! held. Its registers and flags pass through the common epilogue.
use super::override_name;
use crate::abi::XMEDIAPACKET_STATUS_PENDING;
use crate::overrides::Entry;
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};

const ACCEPT: Entry = Entry {
    va: 0x0037_f38a,
    name: "XMOAcceptPacket",
    argc: 1,
};
const COMPLETE: Entry = Entry {
    va: 0x0037_f3a8,
    name: "XMOCompletePacket",
    argc: 5,
};

/// DirectSound packet helpers installed on every profile, including clock-only.
pub const XMO_ENTRIES: &[Entry] = &[ACCEPT, COMPLETE];

const AFTER_CALLBACK: u32 = 0x0037_f3d6;
const AFTER_SET_EVENT: u32 = 0x0037_f3e8;
const NT_SET_EVENT_IMPORT: u32 = 0x0041_1640;

pub(super) fn install(dispatch: &mut Dispatch) {
    dispatch.register_override(ACCEPT.va, override_name(&ACCEPT), |cpu, ctx, _| {
        accept(cpu, &mut ctx.memory())
    });
    dispatch.register_override(COMPLETE.va, override_name(&COMPLETE), |cpu, ctx, _| {
        complete(cpu, &mut ctx.memory())
    });
    // Both return sites belong to Complete. The jump after the callback
    // goes straight to the same pop ebp / ret 20 as the event path.
    dispatch.implement_resumes(
        COMPLETE.va,
        &[AFTER_CALLBACK, AFTER_SET_EVENT],
        |cpu, ctx, _| finish(cpu, &ctx.memory()),
    );
    for entry in XMO_ENTRIES {
        dispatch.mark_context_only(entry.va);
    }
}

const AF: u32 = 0x10;

/// TEST r32,r32 clears carry and overflow and leaves AF undefined.
fn test(cpu: &mut CpuAbi, value: u32) {
    const STATUS: u32 = 0x8d5;
    let sign = (value >> 31) << 7;
    let zero = u32::from(value == 0) << 6;
    let parity = u32::from((value as u8).count_ones().is_multiple_of(2)) << 2;
    cpu.eflags = (cpu.eflags & !STATUS) | sign | zero | parity;
    cpu.eflags_defined = (cpu.eflags_defined | STATUS) & !AF;
}

fn accept(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.ecx = mem.u32(cpu.esp.wrapping_add(4))?;
    cpu.eax = mem.u32(cpu.ecx.wrapping_add(8))?;
    test(cpu, cpu.eax);
    if cpu.eax != 0 {
        // AND [eax],0 reads the old word before clearing it.
        mem.u32(cpu.eax)?;
        mem.set_u32(cpu.eax, 0)?;
        test(cpu, 0);
    }
    cpu.eax = mem.u32(cpu.ecx.wrapping_add(12))?;
    test(cpu, cpu.eax);
    if cpu.eax != 0 {
        mem.set_u32(cpu.eax, XMEDIAPACKET_STATUS_PENDING)?;
    }
    mem.ret(cpu, ACCEPT.argc * 4)
}

fn push(cpu: &mut CpuAbi, mem: &mut Guest, word: u32) -> Result<(), GuestFault> {
    let sp = cpu.esp.wrapping_sub(4);
    mem.set_u32(sp, word)?;
    cpu.esp = sp;
    Ok(())
}

fn complete(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = cpu.esp;
    let bp = cpu.ebp;
    // Outputs may alias later packet fields or stack arguments. Fetch
    // each word at its point of use, including the notification target.
    cpu.eax = mem.u32(bp.wrapping_add(8))?;
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(8))?;
    test(cpu, cpu.ecx);
    if cpu.ecx != 0 {
        cpu.edx = mem.u32(bp.wrapping_add(12))?;
        mem.set_u32(cpu.ecx, cpu.edx)?;
    }
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(12))?;
    test(cpu, cpu.ecx);
    cpu.edx = mem.u32(bp.wrapping_add(24))?;
    if cpu.ecx != 0 {
        mem.set_u32(cpu.ecx, cpu.edx)?;
    }

    let callback = mem.u32(bp.wrapping_add(16))?;
    test(cpu, callback);
    cpu.eflags_defined |= AF; // CMP callback,0 also defines AF (clear).
    if callback != 0 {
        push(cpu, mem, cpu.edx)?;
        let context = mem.u32(cpu.eax.wrapping_add(16))?;
        push(cpu, mem, context)?;
        let stream = mem.u32(bp.wrapping_add(20))?;
        push(cpu, mem, stream)?;
        let target = mem.u32(bp.wrapping_add(16))?;
        return mem.call(cpu, target, AFTER_CALLBACK);
    }

    cpu.eax = mem.u32(cpu.eax.wrapping_add(16))?;
    test(cpu, cpu.eax);
    if cpu.eax != 0 {
        push(cpu, mem, 0)?;
        push(cpu, mem, cpu.eax)?;
        let target = mem.u32(NT_SET_EVENT_IMPORT)?;
        return mem.call(cpu, target, AFTER_SET_EVENT);
    }
    finish(cpu, mem)
}

fn finish(cpu: &mut CpuAbi, mem: &Guest) -> Result<TransferAbi, GuestFault> {
    cpu.ebp = mem.u32(cpu.esp)?;
    cpu.esp = cpu.esp.wrapping_add(4);
    mem.ret(cpu, COMPLETE.argc * 4)
}

#[cfg(test)]
mod tests {
    use super::*;
    use runtime::guest::{Access, Permissions};

    const SP: u32 = 0x10f00;
    const RETURN: u32 = 0x1234;
    const PACKET: u32 = 0x10100;
    const STATUS: u32 = 0x10004;

    fn frame() -> (CpuAbi, Guest) {
        let mut m = Guest::new();
        m.map_zeroed(0x10000, 0x1000, Permissions::RW).unwrap();
        m.set_u32(SP, RETURN).unwrap();
        m.set_u32(SP + 4, PACKET).unwrap();
        let cpu = CpuAbi {
            esp: SP,
            ebp: 0x5555,
            edx: 0x7777,
            eflags: 0xed7,
            eflags_defined: 0x612,
            ..CpuAbi::xbox_thread()
        };
        (cpu, m)
    }

    #[test]
    fn accept_tests_the_status_pointer_after_clearing_size() {
        let (before, mut m) = frame();
        m.set_u32(PACKET + 12, STATUS).unwrap();
        let mut cpu = before;
        assert_eq!(accept(&mut cpu, &mut m).unwrap(), TransferAbi::ret(RETURN));
        assert_eq!(m.u32(STATUS).unwrap(), XMEDIAPACKET_STATUS_PENDING);
        assert_eq!(
            cpu,
            CpuAbi {
                esp: SP + 8,
                eax: STATUS,
                ecx: PACKET,
                eflags: 0x602,
                eflags_defined: 0xec7,
                ..before
            }
        );

        // The size output aliases the status pointer, making it null.
        m.set_u32(PACKET + 8, PACKET + 12).unwrap();
        m.set_u32(STATUS, 42).unwrap();
        cpu = before;
        assert_eq!(accept(&mut cpu, &mut m).unwrap(), TransferAbi::ret(RETURN));
        assert_eq!(m.u32(PACKET + 12).unwrap(), 0);
        assert_eq!(m.u32(STATUS).unwrap(), 42);
        assert_eq!((cpu.eax, cpu.ecx, cpu.edx), (0, PACKET, before.edx));
        assert_eq!((cpu.eflags, cpu.eflags_defined), (0x646, 0xec7));
    }

    #[test]
    fn complete_with_null_outputs_still_loads_status_and_tests_the_event() {
        let (mut cpu, mut m) = frame();
        let before = cpu;
        m.set_u32(SP + 20, 0x8000_0042).unwrap();
        assert_eq!(complete(&mut cpu, &mut m).unwrap(), TransferAbi::ret(RETURN));
        assert_eq!(m.u32(SP - 4).unwrap(), before.ebp);
        assert_eq!(
            cpu,
            CpuAbi {
                esp: SP + 24,
                edx: 0x8000_0042,
                eflags: 0x646,
                eflags_defined: 0xec7,
                ..before
            }
        );
    }

    #[test]
    fn complete_reads_the_event_and_return_word_after_both_writes() {
        let (mut cpu, mut m) = frame();
        m.set_u32(PACKET + 8, PACKET + 16).unwrap();
        m.set_u32(PACKET + 12, SP).unwrap();
        m.set_u32(PACKET + 16, 99).unwrap();
        m.set_u32(SP + 20, 0x4321).unwrap();
        assert_eq!(complete(&mut cpu, &mut m).unwrap(), TransferAbi::ret(0x4321));
        assert_eq!(m.u32(PACKET + 16).unwrap(), 0);
        assert_eq!((cpu.eax, cpu.ecx, cpu.edx), (0, SP, 0x4321));
    }

    #[test]
    fn status_fault_keeps_the_size_write_and_precedes_notification() {
        let (mut cpu, mut m) = frame();
        m.map_zeroed(0x20000, 0x1000, Permissions::READ).unwrap();
        m.set_u32(PACKET + 8, STATUS).unwrap();
        m.set_u32(PACKET + 12, 0x20000).unwrap();
        m.set_u32(SP + 8, 41).unwrap();
        m.set_u32(SP + 12, 0x1234).unwrap();
        m.set_u32(SP + 20, 29).unwrap();
        let fault = complete(&mut cpu, &mut m).unwrap_err();
        assert_eq!((fault.addr, fault.access), (0x20000, Access::Write));
        assert_eq!(m.u32(STATUS).unwrap(), 41);
        assert_eq!((cpu.esp, cpu.ebp, cpu.edx), (SP - 4, SP - 4, 29));
        assert_eq!(m.u32(SP - 8).unwrap(), 0);
    }
}
