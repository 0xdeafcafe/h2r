//! The cone angle conversion.

use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};
use x87::abi::{self as fp, status};

use super::cpu::*;

/// `fistp m32`: ST(0) to memory, then pop.
fn store_pop(c: &mut CpuAbi, m: &mut Guest, at: u32) -> Result<(), GuestFault> {
    let (code, store) = fp::st_i32(&c.x87, 0);
    if code == status::OK {
        m.set_u32(at, store.value as u32)?;
    }
    fp::store_commit(&mut c.x87, store.status, code == status::OK);
    Ok(())
}

/// What an x87 instruction with a memory operand leaves behind: its address,
/// opcode and operand, with the flat selectors.
fn last_x87(c: &mut CpuAbi, pc: u32, opcode: u16, data: u32) {
    c.x87.instruction_pointer = pc;
    c.x87.opcode = opcode;
    c.x87.data_pointer = data;
    c.x87.instruction_selector = 8;
    c.x87.data_selector = 16;
}

/// `0x188790(xmm1 = angle) -> ax`: the angle clamped to `[0, [0x45dddc]]`,
/// scaled by `[0x45e04c]` and rounded.
pub(super) fn quantize_cone_angle(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let entry_esp = c.esp;
    c.xmm[0] = [0; 16];
    c.esp = entry_esp.wrapping_sub(8);
    let Some(negative) = comiss(c, 0x0018_8796, 0, low_ss(c, 1)) else {
        return Ok(TransferAbi::fault(0));
    };
    if !negative {
        let limit = m.u32(0x0045_dddc)?;
        load_ss(c, 0, limit);
        let Some(above) = comiss(c, 0x0018_87a3, 1, limit) else {
            return Ok(TransferAbi::fault(0));
        };
        if !above {
            c.xmm[0] = c.xmm[1];
        }
    }
    let factor = m.u32(0x0045_e04c)?;
    if !sse(c, 0x0018_87ab, simd::mulss, 0, factor) {
        return Ok(TransferAbi::fault(0));
    }
    let scaled = low_ss(c, 0);
    m.set_u32(c.esp, scaled)?;
    let bits = m.u32(c.esp)?;
    fp::ld_f32(&mut c.x87, bits);
    last_x87(c, 0x0018_87b8, 0x104, c.esp);
    store_pop(c, m, c.esp.wrapping_add(4))?;
    last_x87(c, 0x0018_87bb, 0x35c, c.esp.wrapping_add(4));
    c.eax = (c.eax & !0xffff) | u32::from(m.u16(c.esp.wrapping_add(4))?);
    add_flags(c, c.esp, 8);
    c.esp = entry_esp;
    m.ret(c, 0)
}
