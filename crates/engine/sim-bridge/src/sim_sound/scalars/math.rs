//! The cone angle conversion.

use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};
use x87::abi::{self as fp, status};

use super::cpu::*;

/// Run `body` on the x87 state as the helpers hold it.
fn with_x87<T>(c: &mut CpuAbi, body: impl FnOnce(&mut fp::X87Abi) -> T) -> T {
    let r = &mut c.x87;
    let mut x = fp::X87Abi {
        st: r.st,
        control: r.control,
        status: r.status,
        tag: r.tag,
        opcode: r.opcode,
        instruction_pointer: r.instruction_pointer,
        data_pointer: r.data_pointer,
        instruction_selector: r.instruction_selector,
        data_selector: r.data_selector,
    };
    let result = body(&mut x);
    (r.st, r.control, r.status, r.tag, r.opcode) = (x.st, x.control, x.status, x.tag, x.opcode);
    (r.instruction_pointer, r.data_pointer) = (x.instruction_pointer, x.data_pointer);
    (r.instruction_selector, r.data_selector) = (x.instruction_selector, x.data_selector);
    result
}

/// `fistp m32`: ST(0) to memory, then pop.
fn store_pop(c: &mut CpuAbi, m: &mut Guest, at: u32) -> Result<(), GuestFault> {
    let (code, value, word) = with_x87(c, |x| {
        let (code, store) = fp::st_i32(x, 0);
        (code, store.value as u32, store.status)
    });
    if code == status::OK {
        m.set_u32(at, value)?;
    }
    with_x87(c, |x| fp::store_commit(x, word, code == status::OK));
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
    with_x87(c, |x| fp::ld_f32(x, bits));
    last_x87(c, 0x0018_87b8, 0x104, c.esp);
    store_pop(c, m, c.esp.wrapping_add(4))?;
    last_x87(c, 0x0018_87bb, 0x35c, c.esp.wrapping_add(4));
    c.eax = (c.eax & !0xffff) | u32::from(m.u16(c.esp.wrapping_add(4))?);
    add_flags(c, c.esp, 8);
    c.esp = entry_esp;
    m.ret(c, 0)
}
