//! `0x0016b430`: the collision filter flags of an object, from its type
//! data. The body replays retail register for register, flag producer for
//! flag producer and push for push
//! (`guest_layout::points::OBJECT_COLLISION_FLAGS`).
use super::regs::low8;
use crate::glue::{Memory, logic_flags, pop, push, ret, sub_flags};
use runtime::{CpuAbi, GuestFault, TransferAbi};

/// The object table header pointer; `+0x44` is its data (12-byte slots).
const OBJECTS: u32 = 0x004e_0300;
pub const SITES: &[u32] = &[];

/// `or eax, bit` or `and eax, !bit` by a tested bit.
fn set(c: &mut CpuAbi, on: bool, bit: u32) {
    c.eax = if on { c.eax | bit } else { c.eax & (0xffff & !bit) };
    logic_flags(c, c.eax);
}

pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result<TransferAbi, GuestFault> {
    assert_eq!(pc, guest_layout::points::OBJECT_COLLISION_FLAGS.base, "object collision flags: entered at {pc:#x}");
    let table = g.u32(OBJECTS)?;
    c.ecx = table;
    c.edx = g.u32(table.wrapping_add(0x44))?;
    c.eax &= 0xffff;
    logic_flags(c, c.eax);
    c.eax = c.eax.wrapping_add(c.eax.wrapping_mul(2));
    c.ecx = c.edx.wrapping_add(c.eax.wrapping_mul(4));
    c.edx = g.u32(c.ecx.wrapping_add(8))?;
    push(c, g, c.ebx)?;
    let state = g.u8(c.ecx.wrapping_add(2))?;
    c.ebx = low8(c.ebx, state);
    c.eax = 0;
    logic_flags(c, 0);
    logic_flags(c, u32::from(state & 0x10));
    push(c, g, c.edi)?;
    c.edi = g.u8(c.edx.wrapping_add(0xaa))? as i8 as i32 as u32;
    let mut one = state & 0x10 != 0;
    if !one {
        let byte = g.u8(c.edx.wrapping_add(4))?;
        logic_flags(c, u32::from(byte & 1));
        one = byte & 1 != 0;
    }
    if one {
        c.eax = 1;
    }
    push(c, g, c.esi)?;
    c.esi = g.u32(c.edx.wrapping_add(4))?;
    // bit 20 set: bit 1; bit 22 clear: bit 2; bit 31 clear: bit 3.
    c.ecx = c.esi >> 0x14;
    logic_flags(c, c.ecx & 1);
    set(c, c.ecx & 1 != 0, 2);
    c.ecx = c.esi >> 0x16;
    logic_flags(c, c.ecx & 1);
    set(c, c.ecx & 1 == 0, 4);
    c.ecx = c.esi >> 0x1f;
    logic_flags(c, c.ecx & 1);
    c.esi = pop(c, g)?;
    if c.ecx & 1 == 0 {
        c.eax |= 8;
        logic_flags(c, c.eax);
    }
    logic_flags(c, c.edi);
    if c.edi == 0 {
        let byte = g.u8(c.edx.wrapping_add(0x10a))?;
        c.ecx = low8(c.ecx, byte >> 2);
        logic_flags(c, c.ecx & 1);
        set(c, c.ecx & 1 != 0, 0x10);
        let byte = g.u8(c.edx.wrapping_add(0x348))?;
        c.edx = low8(c.edx, byte >> 3);
        logic_flags(c, c.edx & 1);
        let on = c.edx & 1 != 0;
        c.edi = pop(c, g)?;
        set(c, on, 0x20);
        c.ebx = pop(c, g)?;
        return ret(g, c, 0);
    }
    sub_flags(c, c.edi, 0xb, 32);
    if c.edi == 0xb {
        c.ecx = g.u32(c.edx.wrapping_add(0x12c))? >> 1;
        logic_flags(c, c.ecx & 1);
        let on = c.ecx & 1 != 0;
        c.edi = pop(c, g)?;
        set(c, on, 0x40);
        c.ebx = pop(c, g)?;
        return ret(g, c, 0);
    }
    c.edi = pop(c, g)?;
    c.ebx = pop(c, g)?;
    ret(g, c, 0)
}
