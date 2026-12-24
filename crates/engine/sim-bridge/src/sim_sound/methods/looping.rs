//! Looping sound state: starts, stops and the scripted sounds' walk of the
//! looping data.

use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};
use x87::abi as fp;

use super::cpu::*;

const TAGS: u32 = 0x004e_3b44;
const LOOPING: u32 = 0x004e_d28c;
/// `0x18d1c0(owner)`: the looping sound a script's tag plays.
const SOUND_INDEX: u32 = 0x0018_d1c0;
/// `0x16bc00`: a data array's first index.
const DATA_NEXT: u32 = 0x0016_bc00;

/// `0x18a5a0(eax = tag, xmm0 = scale) -> eax`: a looping sound with no
/// owner.
pub(super) fn unattached_start(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let saved = c.esi;
    push(c, m, saved)?;
    c.esi = c.eax;
    c.eax = u32::MAX;
    sub_flags(c, c.esi, u32::MAX, 32);
    if c.esi == u32::MAX {
        c.esi = pop(c, m)?;
        return m.ret(c, 0);
    }
    push(c, m, 0)?;
    push(c, m, u32::MAX)?;
    m.call(c, 0x0018_8f90, 0x0018_a5b4)
}

pub(super) fn unattached_start_resume(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Result<TransferAbi, GuestFault> {
    sub_flags(c, c.eax, u32::MAX, 32);
    if c.eax != u32::MAX {
        c.edx = m.u32(LOOPING)?;
        c.edx = m.u32(c.edx.wrapping_add(0x44))?;
        c.ecx = (c.eax & 0xffff).wrapping_mul(3);
        let row = c.edx.wrapping_add(c.ecx.wrapping_mul(8));
        let flags = m.u8(row.wrapping_add(4))? | 1;
        m.set_u8(row.wrapping_add(4), flags)?;
        logic8(c, flags);
        c.ecx = row;
        m.set_u32(row.wrapping_add(8), low(c, 0))?;
    }
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

/// `0x18a600(eax = tag, xmm0 = scale) -> eax`: a music looping sound.
pub(super) fn music_start(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    c.esp = c.esp.wrapping_sub(8);
    let saved = c.edi;
    push(c, m, saved)?;
    c.edi = c.eax;
    c.eax = u32::MAX;
    sub_flags(c, c.edi, u32::MAX, 32);
    if c.edi == u32::MAX {
        return music_return(c, m);
    }
    c.edx = m.u32(LOOPING)?;
    m.call(c, 0x0016_b840, 0x0018_a61d)
}

fn music_return(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    c.edi = pop(c, m)?;
    add_flags(c, c.esp, 8);
    c.esp = c.esp.wrapping_add(8);
    m.ret(c, 0)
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

/// `fld dword [from]; fistp dword [to]`.
fn round(c: &mut CpuAbi, m: &mut Guest, from: u32, to: u32) -> Result<(), GuestFault> {
    let bits = m.u32(from)?;
    with_x87(c, |x| {
        fp::ld_f32(x, bits);
    });
    last_x87(c, 0x0018_a69b, 0x144, from);
    let (code, store) = with_x87(c, |x| fp::st_i32(x, 0));
    if code == fp::status::OK {
        m.set_u32(to, store.value as u32)?;
    }
    with_x87(c, |x| {
        fp::store_commit(x, store.status, code == fp::status::OK);
    });
    last_x87(c, 0x0018_a69f, 0x35c, to);
    Ok(())
}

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

pub(super) fn music_start_resume(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Result<TransferAbi, GuestFault> {
    sub_flags(c, c.eax, u32::MAX, 32);
    if c.eax == u32::MAX {
        return music_return(c, m);
    }
    c.edx = m.u32(c.edx.wrapping_add(0x44))?;
    c.ecx = (c.edi & 0xffff) << 4;
    let saved = c.esi;
    push(c, m, saved)?;
    c.esi = m.u32(TAGS)?;
    c.esi = m.u32(c.ecx.wrapping_add(c.esi).wrapping_add(8))?;
    c.ecx = (c.eax & 0xffff).wrapping_mul(3);
    c.ecx = c.edx.wrapping_add(c.ecx.wrapping_mul(8));
    let row = c.ecx;
    let at = |offset: u32| row.wrapping_add(offset);
    m.set_u8(at(3), 4)?;
    m.set_u8(at(2), 3)?;
    m.set_u16(at(4), 0)?;
    let flags = m.u8(at(5))? | 1;
    m.set_u8(at(5), flags)?;
    m.set_u32(at(8), low(c, 0))?;
    m.set_u32(at(0xc), c.edi)?;
    m.set_u16(at(6), 0xffff)?;
    let flags = m.u8(at(4))? | 1;
    m.set_u8(at(4), flags)?;
    load_ss(c, 0, m.u32(c.esi.wrapping_add(4))?);
    let floor = m.u32(0x0045_dbd8)?;
    let Some(flags) = comiss(c, 0x0018_a676, 0, floor) else {
        return Ok(TransferAbi::fault(0));
    };
    // `ja`.
    if flags & 0x41 == 0 {
        c.edx = m.u32(0x0051_0c54)?;
        c.edi = m.u32(c.edx.wrapping_add(8))?;
        c.edx = sx16(m, c.edx.wrapping_add(2))?;
        if !scalar(c, 0x0018_a68c, simd::cvtsi2ss, 0, c.edx) {
            return Ok(TransferAbi::fault(0));
        }
        let scale = m.u32(c.esi.wrapping_add(4))?;
        if !scalar(c, 0x0018_a690, simd::mulss, 0, scale) {
            return Ok(TransferAbi::fault(0));
        }
        let value = c.esp.wrapping_add(8);
        m.set_u32(value, low(c, 0))?;
        round(c, m, value, c.esp.wrapping_add(0xc))?;
        c.edx = m.u32(c.esp.wrapping_add(0xc))?.wrapping_add(c.edi);
        c.esi = pop(c, m)?;
        m.set_u32(at(0x10), c.edx)?;
    } else {
        m.set_u32(at(0x10), u32::MAX)?;
        c.esi = pop(c, m)?;
    }
    music_return(c, m)
}

/// `0x18d290(eax = new owner, edi = tag)`: moves the reset flag.
pub(super) fn reset_internal(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let saved = c.esi;
    push(c, m, saved)?;
    let tag = c.edi;
    push(c, m, tag)?;
    c.esi = c.eax;
    m.call(c, SOUND_INDEX, 0x0018_d299)
}

/// The looping sound of datum `index`, its address in EAX, when `tag` owns it.
fn owned_row(c: &mut CpuAbi, m: &Guest, rows: u32, index: u32) -> Result<bool, GuestFault> {
    c.eax = index.wrapping_mul(3);
    c.eax = rows.wrapping_add(c.eax.wrapping_mul(8));
    let owner = m.u32(c.eax.wrapping_add(0xc))?;
    sub_flags(c, owner, c.edi, 32);
    Ok(owner == c.edi)
}

/// `and byte [eax+4], ~clear` or `or byte [eax+4], set`.
fn mark(c: &mut CpuAbi, m: &mut Guest, row: u32, clear: u8, set: u8) -> Result<(), GuestFault> {
    let flags = m.u8(row.wrapping_add(4))? & !clear | set;
    m.set_u8(row.wrapping_add(4), flags)?;
    logic8(c, flags);
    Ok(())
}

pub(super) fn reset_internal_resume(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Result<TransferAbi, GuestFault> {
    sub_flags(c, c.eax, u32::MAX, 32);
    c.ecx = m.u32(LOOPING)?;
    if c.eax != u32::MAX {
        c.edx = m.u32(c.ecx.wrapping_add(0x44))?;
        if owned_row(c, m, c.edx, c.eax & 0xffff)? {
            mark(c, m, c.eax, 0x20, 0)?;
        }
    }
    sub_flags(c, c.esi, u32::MAX, 32);
    if c.esi != u32::MAX {
        c.ecx = m.u32(c.ecx.wrapping_add(0x44))?;
        c.esi &= 0xffff;
        if owned_row(c, m, c.ecx, c.esi)? {
            mark(c, m, c.eax, 0, 0x20)?;
        }
    }
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

/// `0x18d2e0(ebx = tag, mode)`: stops a scripted looping sound.
pub(super) fn stop_internal(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    sub_flags(c, c.ebx, u32::MAX, 32);
    if c.ebx == u32::MAX {
        return m.ret(c, 4);
    }
    let tag = c.ebx;
    push(c, m, tag)?;
    m.call(c, SOUND_INDEX, 0x0018_d2eb)
}

pub(super) fn stop_internal_resume(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Result<TransferAbi, GuestFault> {
    sub_flags(c, c.eax, u32::MAX, 32);
    if pc == 0x0018_d2eb {
        if c.eax == u32::MAX {
            return m.ret(c, 4);
        }
        let saved = c.esi;
        push(c, m, saved)?;
        c.eax &= 0xffff;
        let saved = c.edi;
        push(c, m, saved)?;
        c.edi = m.u32(LOOPING)?;
        c.esi = m.u32(c.edi.wrapping_add(0x44))?;
        c.eax = c.eax.wrapping_mul(3) << 3;
        mark(c, m, c.esi.wrapping_add(c.eax), 0x20, 0)?;
        c.ecx = m.u32(c.edi.wrapping_add(0x44))?;
        mark(c, m, c.eax.wrapping_add(c.ecx), 0, 2)?;
        add_flags(c, c.esi, c.eax);
        c.esi = c.esi.wrapping_add(c.eax);
        c.eax = c.eax.wrapping_add(c.ecx).wrapping_add(4);
        let tag = c.ebx;
        push(c, m, tag)?;
        return m.call(c, SOUND_INDEX, 0x0018_d31f);
    }
    if c.eax != u32::MAX {
        c.edx = (c.eax & 0xffff).wrapping_mul(3);
        c.eax = m.u32(c.edi.wrapping_add(0x44))?;
        let row = c.eax.wrapping_add(c.edx.wrapping_mul(8));
        c.ecx = m.u32(row.wrapping_add(0xc))?;
        sub_flags(c, c.ecx, c.ebx, 32);
        c.eax = row;
        if c.ecx == c.ebx {
            mark(c, m, row, 0x20, 0)?;
        }
    }
    c.eax = m.u32(c.esp.wrapping_add(0xc))?;
    c.eax = dec(c, c.eax);
    if c.eax == 0 {
        mark(c, m, c.esi, 0, 4)?;
    } else {
        c.eax = dec(c, c.eax);
        if c.eax == 0 {
            mark(c, m, c.esi, 0, 8)?;
        }
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    m.ret(c, 4)
}

/// The datum of index `index` into `eax`: its salt above the index.
fn datum(c: &CpuAbi, m: &Guest, index: u32) -> Result<u32, GuestFault> {
    let size = m.u32(c.ebp.wrapping_add(0x24))?;
    let rows = m.u32(c.ebp.wrapping_add(0x44))?;
    let salt = sx16(m, size.wrapping_mul(index).wrapping_add(rows))?;
    Ok(salt << 16 | index)
}

/// ECX to the walk's first datum, from the index in EAX.
fn first_datum(c: &mut CpuAbi, m: &Guest) -> Result<(), GuestFault> {
    c.ecx = u32::MAX;
    if c.eax != u32::MAX {
        c.edx = m.u32(c.ebp.wrapping_add(0x44))?;
        c.ecx = datum(c, m, c.eax)?;
    }
    sub_flags(c, c.ecx, u32::MAX, 32);
    Ok(())
}

/// EAX to the datum after index ESI of `current`, or -1, with retail's
/// scratch registers.
fn next_datum(c: &mut CpuAbi, m: &Guest, current: u32) -> Result<(), GuestFault> {
    c.eax = if current == u32::MAX { 0 } else { c.esi.wrapping_add(1) };
    c.esi = u32::MAX;
    if c.eax as i32 >= 0 {
        c.edi = m.u32(c.ebp.wrapping_add(0x38))?;
        if (c.eax as i32) < c.edi as i32 {
            c.edx = m.u32(c.ebp.wrapping_add(0x48))?;
            loop {
                c.ebx = 1 << (c.eax & 0x1f);
                c.ecx = (c.eax as i32 >> 5) as u32;
                if m.u32(c.edx.wrapping_add(c.ecx.wrapping_mul(4)))? & c.ebx != 0 {
                    c.esi = c.eax;
                    break;
                }
                c.eax = c.eax.wrapping_add(1);
                if c.eax as i32 >= c.edi as i32 {
                    break;
                }
            }
        }
    }
    c.eax = u32::MAX;
    if c.esi != u32::MAX {
        let size = m.u32(c.ebp.wrapping_add(0x24))?;
        c.eax = m.u32(c.ebp.wrapping_add(0x44))?;
        c.edx = size.wrapping_mul(c.esi);
        c.eax = sx16(m, c.edx.wrapping_add(c.eax))? << 16 | c.esi;
    }
    sub_flags(c, c.eax, u32::MAX, 32);
    Ok(())
}

/// `0x18d3d0()`: stops every scripted music looping sound.
pub(super) fn music_stop_all(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let saved = c.ebp;
    push(c, m, saved)?;
    c.ebp = m.u32(LOOPING)?;
    let saved = c.edi;
    push(c, m, saved)?;
    c.edx = 0;
    logic_flags(c, 0);
    c.ecx = c.ebp;
    m.call(c, DATA_NEXT, 0x0018_d3e1)
}

fn music_stop_walk(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    loop {
        c.ecx = m.u32(c.ebp.wrapping_add(0x44))?;
        c.esi = c.edi & 0xffff;
        c.eax = c.esi.wrapping_mul(3);
        c.ecx = c.ecx.wrapping_add(c.eax.wrapping_mul(8));
        set_al(c, m.u8(c.ecx.wrapping_add(3))?);
        let kind = c.eax as u8;
        if kind == 0 {
            logic8(c, 0);
        } else {
            sub_flags(c, u32::from(kind), 4, 8);
        }
        if kind == 0 || kind == 4 {
            c.ebx = m.u32(c.ecx.wrapping_add(0xc))?;
            c.ecx = c.ebx;
            return m.call(c, 0x0018_d360, 0x0018_d436);
        }
        next_datum(c, m, c.edi)?;
        c.edi = c.eax;
        if c.eax == u32::MAX {
            return music_stop_return(c, m);
        }
    }
}

fn music_stop_return(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.edi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    m.ret(c, 0)
}

pub(super) fn music_stop_all_resume(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Result<TransferAbi, GuestFault> {
    match pc {
        0x0018_d3e1 => {
            first_datum(c, m)?;
            c.edi = c.ecx;
            if c.ecx == u32::MAX {
                c.edi = pop(c, m)?;
                c.ebp = pop(c, m)?;
                return m.ret(c, 0);
            }
            let saved = c.ebx;
            push(c, m, saved)?;
            let saved = c.esi;
            push(c, m, saved)?;
            return music_stop_walk(c, m);
        }
        0x0018_d436 => {
            logic8(c, c.eax as u8);
            if c.eax as u8 != 0 {
                push(c, m, 1)?;
                return m.call(c, 0x0018_d2e0, 0x0018_d441);
            }
        }
        _ => {}
    }
    next_datum(c, m, c.edi)?;
    c.edi = c.eax;
    if c.eax == u32::MAX {
        return music_stop_return(c, m);
    }
    music_stop_walk(c, m)
}

/// `0x1889d0(_)`: clears the reset flag of every scripted looping sound.
pub(super) fn clear(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let saved = c.ebx;
    push(c, m, saved)?;
    let saved = c.ebp;
    push(c, m, saved)?;
    c.ebp = m.u32(LOOPING)?;
    c.edx = 0;
    logic_flags(c, 0);
    c.ecx = c.ebp;
    m.call(c, DATA_NEXT, 0x0018_89e1)
}

fn clear_visit(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    c.ecx = m.u32(c.ebp.wrapping_add(0x44))?;
    c.esi = c.ebx & 0xffff;
    logic_flags(c, c.esi);
    c.eax = c.esi.wrapping_mul(3);
    c.edi = c.ecx.wrapping_add(c.eax.wrapping_mul(8));
    c.edx = m.u32(c.edi.wrapping_add(0xc))?;
    let owner = c.edx;
    push(c, m, owner)?;
    m.call(c, SOUND_INDEX, 0x0018_8a2b)
}

fn clear_return(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 4)
}

pub(super) fn clear_resume(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Result<TransferAbi, GuestFault> {
    match pc {
        0x0018_89e1 => {
            first_datum(c, m)?;
            c.ebx = c.ecx;
            if c.ecx == u32::MAX {
                return clear_return(c, m);
            }
            let saved = c.esi;
            push(c, m, saved)?;
            let saved = c.edi;
            push(c, m, saved)?;
            return clear_visit(c, m);
        }
        0x0018_8a2b => {
            sub_flags(c, c.eax, c.ebx, 32);
            if c.eax == c.ebx {
                c.edi = m.u32(c.edi.wrapping_add(0xc))?;
                let owner = c.edi;
                push(c, m, owner)?;
                return m.call(c, SOUND_INDEX, 0x0018_8a38);
            }
        }
        _ => {
            sub_flags(c, c.eax, u32::MAX, 32);
            if c.eax != u32::MAX {
                c.ecx = m.u32(c.ebp.wrapping_add(0x44))?;
                if owned_row(c, m, c.ecx, c.eax & 0xffff)? {
                    mark(c, m, c.eax, 0x20, 0)?;
                }
            }
        }
    }
    next_datum(c, m, c.ebx)?;
    c.ebx = c.eax;
    if c.eax != u32::MAX {
        return clear_visit(c, m);
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    clear_return(c, m)
}
