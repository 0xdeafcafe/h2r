//! The view cone uses extended precision. Keep x87 stack and exception
//! state in the CPU across normalization, including the saved instruction
//! and data pointers for each operation.
use super::*;
use iced_x86::{Code, Instruction, OpKind, Register};
use ir::x87::{GUEST_CS, GUEST_DS, SW_ES};

pub(super) fn direction(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let center = c.edi.wrapping_add(0x30);
    let eye = c.esp.wrapping_add(0x20);
    let delta = c.esp.wrapping_add(0x2c);
    fp(c, m, 0xbbd13, 0x147, Code::Fld_m32fp, Some(center))?;
    c.esi = m.u32(c.esi.wrapping_add(0x2c))?;
    fp(c, m, 0xbbd19, 0x064, Code::Fsub_m32fp, Some(eye))?;
    c.eax = m.u32(OBJECTS)?;
    c.ecx = m.u32(c.eax.wrapping_add(0x44))?;
    c.esi &= 0xffff;
    logic_flags(c, c.esi);
    fp(c, m, 0xbbd2b, 0x15c, Code::Fstp_m32fp, Some(delta))?;
    c.edx = c.esi * 3;
    fp(
        c,
        m,
        0xbbd32,
        0x147,
        Code::Fld_m32fp,
        Some(center.wrapping_add(4)),
    )?;
    c.esi = from_offset(m, c.ecx, c.edx)?;
    fp(
        c,
        m,
        0xbbd39,
        0x064,
        Code::Fsub_m32fp,
        Some(eye.wrapping_add(4)),
    )?;
    c.eax = delta;
    c.esi = add(c, c.esi, 0x15c);
    fp(
        c,
        m,
        0xbbd47,
        0x15c,
        Code::Fstp_m32fp,
        Some(delta.wrapping_add(4)),
    )?;
    fp(
        c,
        m,
        0xbbd4b,
        0x147,
        Code::Fld_m32fp,
        Some(center.wrapping_add(8)),
    )?;
    fp(
        c,
        m,
        0xbbd4e,
        0x064,
        Code::Fsub_m32fp,
        Some(eye.wrapping_add(8)),
    )?;
    fp(
        c,
        m,
        0xbbd52,
        0x15c,
        Code::Fstp_m32fp,
        Some(delta.wrapping_add(8)),
    )?;
    fp(
        c,
        m,
        0xbbd56,
        0x147,
        Code::Fld_m32fp,
        Some(center.wrapping_add(12)),
    )?;
    fp(
        c,
        m,
        0xbbd59,
        0x55c,
        Code::Fstp_m64fp,
        Some(c.esp.wrapping_add(0x48)),
    )?;
    m.call(c, 0x30bf0, 0xbbd62)
}

pub(super) fn visible(c: &mut CpuAbi, m: &mut Guest) -> Result<bool, GuestFault> {
    // Increase the field of view by the sphere's apparent angular radius.
    let distance = c.esp.wrapping_add(0x38);
    m.set_u32(distance, scalar(c, 0))?;
    fp(c, m, 0xbbd68, 0x144, Code::Fld_m32fp, Some(distance))?;
    fp(
        c,
        m,
        0xbbd6c,
        0x544,
        Code::Fld_m64fp,
        Some(c.esp.wrapping_add(0x48)),
    )?;
    fp(c, m, 0xbbd70, 0x1c9, Code::Fxch_st0_sti, None)?;
    fp(c, m, 0xbbd72, 0x1f3, Code::Fpatan, None)?;
    fp(c, m, 0xbbd74, 0x005, Code::Fadd_m32fp, Some(0x45e01c))?;

    // Dot product of the normalized direction with the unit's view axis.
    for (load_pc, mul_pc, offset) in [
        (0xbbd7a, 0xbbd7e, 8),
        (0xbbd81, 0xbbd85, 4),
        (0xbbd8a, 0xbbd8e, 0),
    ] {
        fp(
            c,
            m,
            load_pc,
            0x144,
            Code::Fld_m32fp,
            Some(c.esp.wrapping_add(0x2c + offset)),
        )?;
        fp(
            c,
            m,
            mul_pc,
            if offset == 0 { 0x00e } else { 0x04e },
            Code::Fmul_m32fp,
            Some(c.esi.wrapping_add(offset)),
        )?;
        if offset != 8 {
            fp(
                c,
                m,
                if offset == 4 { 0xbbd88 } else { 0xbbd90 },
                0x6c1,
                Code::Faddp_sti_st0,
                None,
            )?;
        }
    }
    fp(c, m, 0xbbd92, 0x1c9, Code::Fxch_st0_sti, None)?;
    fp(c, m, 0xbbd94, 0x1ff, Code::Fcos, None)?;
    fp(c, m, 0xbbd96, 0x1c9, Code::Fxch_st0_sti, None)?;
    fp(c, m, 0xbbd98, 0x7f1, Code::Fcomip_st0_sti, None)?;
    fp(c, m, 0xbbd9a, 0x5d8, Code::Fstp_sti, None)?;
    Ok(c.eflags & 0x41 == 0)
}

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
fn fp(
    c: &mut CpuAbi,
    m: &mut Guest,
    pc: u32,
    fop: u16,
    code: Code,
    address: Option<u32>,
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
    if let Some(addr) = address {
        op.set_op0_kind(OpKind::Memory);
        op.set_memory_displacement32(addr);
        op.set_memory_displ_size(4);
    } else {
        match code {
            Code::Faddp_sti_st0 => {
                op.set_op0_register(Register::ST1);
                op.set_op1_register(Register::ST0);
            }
            Code::Fxch_st0_sti | Code::Fcomip_st0_sti => {
                op.set_op0_register(Register::ST0);
                op.set_op1_register(Register::ST1);
            }
            Code::Fstp_sti => op.set_op0_register(Register::ST0),
            _ => {}
        }
    }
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
    if let Some(addr) = address {
        c.x87.data_pointer = addr;
        c.x87.data_selector = GUEST_DS;
    }
    Ok(())
}
