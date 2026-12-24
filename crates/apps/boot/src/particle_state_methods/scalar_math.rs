//! Particle randomness and shader functions use the x87 stack, including
//! its pending exception and status word across calls.
use super::*;
use iced_x86::{Instruction, OpKind};
use ir::x87::{GUEST_CS, GUEST_DS, SW_ES};
struct Operand<'a> {
    mem: &'a mut Guest,
    fault: Option<GuestFault>,
}

impl recomp::x87::Mem for Operand<'_> {
    fn read(&mut self, addr: u32, buf: &mut [u8]) -> Result<(), u32> {
        self.mem.read_bytes(addr, buf, 1).map_err(|fault| {
            self.fault = Some(fault);
            addr
        })
    }
    fn write(&mut self, addr: u32, buf: &[u8]) -> Result<(), u32> {
        match buf.len() {
            4 => self.mem.write::<4>(addr, buf.try_into().unwrap()),
            8 => self.mem.write::<8>(addr, buf.try_into().unwrap()),
            _ => unreachable!(),
        }
        .map_err(|fault| {
            self.fault = Some(fault);
            addr
        })
    }
}

// Use the runtime's scalar x87 operations with already resolved operands.
// No instruction stream is read. A pending #MF precedes any operand access.
pub(super) fn fp(
    c: &mut CpuAbi,
    m: &mut Guest,
    pc: u32,
    fop: u16,
    code: Code,
    addr: u32,
) -> Result<(), GuestFault> {
    let fault = GuestFault {
        addr: pc,
        len: 1,
        access: Access::Execute,
        reason: FaultReason::InvalidOperation,
    };
    if c.x87.status & SW_ES != 0 {
        return Err(fault);
    }
    let mut op = Instruction::default();
    op.set_code(code);
    op.set_op0_kind(OpKind::Memory);
    op.set_memory_displacement32(addr);
    op.set_memory_displ_size(4);
    let mut state = lifted::cpu::to_interp(c);
    let mut io = Operand {
        mem: m,
        fault: None,
    };
    if recomp::x87::exec(&mut state, &mut io, &op).is_err() {
        return Err(io.fault.unwrap_or(fault));
    }
    let after = lifted::cpu::from_interp(&state);
    c.x87 = after.x87;
    c.eflags = after.eflags;
    c.eflags_defined = after.eflags_defined;
    c.x87.instruction_pointer = pc;
    c.x87.instruction_selector = GUEST_CS;
    c.x87.opcode = fop;
    c.x87.data_pointer = addr;
    c.x87.data_selector = GUEST_DS;
    Ok(())
}
