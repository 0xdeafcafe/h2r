//! The small bodies of the `0x2116xx`..`0x2135xx` family: four object
//! thunks that route on the object's `+0x134` word, the variant copy
//! helpers (`0x212bc0`, `0x212ec0`, `0x212f10`), the `0x213380` handle
//! close and the `0x2135c0` byte clear.
//!
//! Each body replays retail register and stack effect for effect, and makes
//! its guest calls as call transfers resumed at the retail site after each
//! (the pattern of [`super::bsp_switch`]). A tail `jmp` is a jump transfer
//! with the frame untouched.
use crate::glue::{Memory, Result, add_flags, call, logic_flags, pop, push, ret, sub_flags};
use runtime::{CpuAbi, GuestFault, TransferAbi};

type Fault<T> = std::result::Result<T, GuestFault>;

/// The game's object table header: `+0x44` is the datum array.
const OBJECTS: u32 = 0x004e_0300;
/// The object's state word the thunks route on.
const OBJECT_STATE: u32 = 0x134;
/// The variant record size, bytes.
const VARIANT: u32 = 0x130;

/// `dec r32`: the flags of `a - 1` with the carry flag kept.
fn dec_flags(c: &mut CpuAbi, a: u32) {
    let cf = c.eflags & 1;
    let defined = c.eflags_defined & 1;
    sub_flags(c, a, 1, 32);
    c.eflags = (c.eflags & !1) | cf;
    c.eflags_defined = (c.eflags_defined & !1) | defined;
}

/// `test r8, r8`: SF, ZF and PF of the byte, CF and OF clear, AF undefined.
fn test8_flags(c: &mut CpuAbi, v: u8) {
    logic_flags(c, u32::from(v));
    c.eflags = (c.eflags & !0x80) | (u32::from(v) & 0x80);
}

fn low8(reg: u32, v: u32) -> u32 {
    (reg & !0xff) | (v & 0xff)
}

/// `rep movsd` of one variant: ECX 0, ESI and EDI advanced past it.
fn copy_variant(c: &mut CpuAbi, g: &mut impl Memory) -> Fault<()> {
    for i in 0..VARIANT / 4 {
        let v = g.u32(c.esi.wrapping_add(4 * i))?;
        g.set_u32(c.edi.wrapping_add(4 * i), v)?;
    }
    c.esi = c.esi.wrapping_add(VARIANT);
    c.edi = c.edi.wrapping_add(VARIANT);
    c.ecx = 0;
    Ok(())
}

/// `0x211600`: EAX is the handle, one stack argument (`ret 4`).
pub mod object_a {
    use super::*;
    pub const ENTRY: u32 = 0x0021_1600;
    pub const SITES: &[u32] = &[AFTER_CALL];
    const AFTER_CALL: u32 = 0x0021_162e;
    const STATE_ZERO: u32 = 0x0028_fc50;
    const STATE_ONE: u32 = 0x0029_5210;

    pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result {
        match pc {
            ENTRY => {
                c.edx = g.u32(OBJECTS)?;
                c.edx = g.u32(c.edx.wrapping_add(0x44))?;
                c.ecx = object_of_array(g, c.edx, c.eax)?;
                c.ecx = g.u32(c.ecx.wrapping_add(OBJECT_STATE))?;
                sub_flags(c, c.ecx, 0, 32);
                if c.ecx == 0 {
                    return Ok(TransferAbi::jump(STATE_ZERO));
                }
                let before = c.ecx;
                c.ecx = c.ecx.wrapping_sub(1);
                dec_flags(c, before);
                if c.ecx != 0 {
                    return ret(g, c, 4);
                }
                push(c, g, c.ebx)?;
                c.ebx = c.eax;
                call(c, g, STATE_ONE, AFTER_CALL)
            }
            AFTER_CALL => {
                c.ebx = pop(c, g)?;
                ret(g, c, 4)
            }
            _ => unimplemented!("collision: object_a: entered at {pc:#x}"),
        }
    }
}

/// The object a handle names, given the datum array.
fn object_of_array(g: &impl Memory, array: u32, handle: u32) -> Fault<u32> {
    let slot = (handle & 0xffff).wrapping_mul(3).wrapping_mul(4);
    g.u32(array.wrapping_add(slot).wrapping_add(8))
}

/// `0x211640`: EDX is the handle, no stack argument.
pub mod object_b {
    use super::*;
    pub const ENTRY: u32 = 0x0021_1640;
    pub const SITES: &[u32] = &[AFTER_CALL];
    const AFTER_CALL: u32 = 0x0021_1672;
    const STATE_ZERO: u32 = 0x0028_fd00;
    const STATE_ONE: u32 = 0x0029_52e0;

    pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result {
        match pc {
            ENTRY => {
                c.ecx = g.u32(OBJECTS)?;
                c.ecx = g.u32(c.ecx.wrapping_add(0x44))?;
                c.eax = object_of_array(g, c.ecx, c.edx)?;
                c.eax = g.u32(c.eax.wrapping_add(OBJECT_STATE))?;
                sub_flags(c, c.eax, 0, 32);
                if c.eax == 0 {
                    push(c, g, c.esi)?;
                    c.esi = c.edx;
                    return call(c, g, STATE_ZERO, AFTER_CALL);
                }
                let before = c.eax;
                c.eax = c.eax.wrapping_sub(1);
                dec_flags(c, before);
                if c.eax == 0 {
                    return Ok(TransferAbi::jump(STATE_ONE));
                }
                ret(g, c, 0)
            }
            AFTER_CALL => {
                c.esi = pop(c, g)?;
                ret(g, c, 0)
            }
            _ => unimplemented!("collision: object_b: entered at {pc:#x}"),
        }
    }
}

/// `0x211680`: ECX is the handle, one stack argument (`ret 4`); AL is zero
/// unless the state is zero.
pub mod object_c {
    use super::*;
    pub const ENTRY: u32 = 0x0021_1680;
    pub const SITES: &[u32] = &[AFTER_CALL];
    const AFTER_CALL: u32 = 0x0021_16ae;
    const STATE_ZERO: u32 = 0x0029_0190;

    pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result {
        match pc {
            ENTRY => {
                push(c, g, c.esi)?;
                c.esi = g.u32(OBJECTS)?;
                c.esi = g.u32(c.esi.wrapping_add(0x44))?;
                c.edx = object_of_array(g, c.esi, c.ecx)?;
                c.esi = g.u32(c.edx.wrapping_add(OBJECT_STATE))?;
                c.eax &= !0xff;
                logic_flags(c, c.esi);
                if c.esi == 0 {
                    c.esi = g.u32(c.esp.wrapping_add(8))?;
                    return call(c, g, STATE_ZERO, AFTER_CALL);
                }
                c.esi = pop(c, g)?;
                ret(g, c, 4)
            }
            AFTER_CALL => {
                c.esi = pop(c, g)?;
                ret(g, c, 4)
            }
            _ => unimplemented!("collision: object_c: entered at {pc:#x}"),
        }
    }
}

/// `0x2116c0`: ECX is the handle, one stack argument and the callee's
/// (`ret 8`).
pub mod object_d {
    use super::*;
    pub const ENTRY: u32 = 0x0021_16c0;
    pub const SITES: &[u32] = &[AFTER_CALL];
    const AFTER_CALL: u32 = 0x0021_16e7;
    const STATE_ZERO: u32 = 0x0028_fe50;

    pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result {
        match pc {
            ENTRY => {
                c.edx = g.u32(OBJECTS)?;
                c.edx = g.u32(c.edx.wrapping_add(0x44))?;
                c.eax = object_of_array(g, c.edx, c.ecx)?;
                c.edx = g.u32(c.eax.wrapping_add(OBJECT_STATE))?;
                logic_flags(c, c.edx);
                if c.edx == 0 {
                    push(c, g, c.ecx)?;
                    return call(c, g, STATE_ZERO, AFTER_CALL);
                }
                ret(g, c, 8)
            }
            AFTER_CALL => ret(g, c, 8),
            _ => unimplemented!("collision: object_d: entered at {pc:#x}"),
        }
    }
}

/// The frame the two variant checks share: `push ebp; mov ebp, esp;
/// and esp, -8; sub esp, 0x134`.
fn variant_frame(c: &mut CpuAbi, g: &mut impl Memory) -> Fault<()> {
    push(c, g, c.ebp)?;
    c.ebp = c.esp;
    c.esp &= !7;
    logic_flags(c, c.esp);
    let before = c.esp;
    c.esp = c.esp.wrapping_sub(0x134);
    sub_flags(c, before, 0x134, 32);
    Ok(())
}

/// The frame's exit: `pop edi; pop esi; pop ebx; mov esp, ebp; pop ebp`.
fn variant_exit(c: &mut CpuAbi, g: &mut impl Memory, cleanup: u32) -> Result {
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebx = pop(c, g)?;
    c.esp = c.ebp;
    c.ebp = pop(c, g)?;
    ret(g, c, cleanup)
}

/// `0x212bc0`: EAX the source variant, EDX its index (`-1` for none).
/// Validates it, then re-checks a stack copy.
pub mod variant_check {
    use super::*;
    pub const ENTRY: u32 = 0x0021_2bc0;
    pub const SITES: &[u32] = &[AFTER_VALIDATE, AFTER_COPY];
    const AFTER_VALIDATE: u32 = 0x0021_2be8;
    const AFTER_COPY: u32 = 0x0021_2c00;
    const VALIDATE: u32 = 0x0021_61d0;
    const RECHECK: u32 = 0x0019_d650;

    pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result {
        match pc {
            ENTRY => {
                variant_frame(c, g)?;
                push(c, g, c.ebx)?;
                push(c, g, c.esi)?;
                c.esi = c.eax;
                c.eax &= !0xff;
                sub_flags(c, c.edx, u32::MAX, 32);
                push(c, g, c.edi)?;
                g.set_u8(c.esp.wrapping_add(0xf), 0)?;
                if c.edx == u32::MAX {
                    return variant_exit(c, g, 0);
                }
                push(c, g, VARIANT)?;
                c.ebx = c.esi;
                call(c, g, VALIDATE, AFTER_VALIDATE)
            }
            AFTER_VALIDATE => {
                test8_flags(c, c.eax as u8);
                if c.eax & 0xff == 0 {
                    c.eax = low8(c.eax, u32::from(g.u8(c.esp.wrapping_add(0xf))?));
                    return variant_exit(c, g, 0);
                }
                c.ecx = VARIANT / 4;
                c.edi = c.esp.wrapping_add(0x10);
                c.ebx = c.esp.wrapping_add(0x10);
                copy_variant(c, g)?;
                call(c, g, RECHECK, AFTER_COPY)
            }
            AFTER_COPY => variant_exit(c, g, 0),
            _ => unimplemented!("collision: variant_check: entered at {pc:#x}"),
        }
    }
}

/// `0x212ec0`: EAX the variant, one stack argument `index` (`ret 4`);
/// AL is 1 when the index is `-1`.
pub mod variant_save {
    use super::*;
    pub const ENTRY: u32 = 0x0021_2ec0;
    pub const SITES: &[u32] = &[AFTER_PREPARE, AFTER_STORE];
    const AFTER_PREPARE: u32 = 0x0021_2ede;
    const AFTER_STORE: u32 = 0x0021_2f00;
    const PREPARE: u32 = 0x0019_d650;
    const STORE: u32 = 0x0021_6240;

    pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result {
        match pc {
            ENTRY => {
                variant_frame(c, g)?;
                let index = g.u32(c.ebp.wrapping_add(8))?;
                sub_flags(c, index, u32::MAX, 32);
                push(c, g, c.ebx)?;
                push(c, g, c.esi)?;
                c.ebx = c.eax;
                push(c, g, c.edi)?;
                c.eax = low8(c.eax, 1);
                if index == u32::MAX {
                    return variant_exit(c, g, 4);
                }
                call(c, g, PREPARE, AFTER_PREPARE)
            }
            AFTER_PREPARE => {
                c.esi = c.ebx;
                c.ecx = VARIANT / 4;
                c.edi = c.esp.wrapping_add(0x10);
                copy_variant(c, g)?;
                c.edi = g.u32(c.ebp.wrapping_add(8))?;
                add_flags(c, c.ebx, 4);
                c.ebx = c.ebx.wrapping_add(4);
                push(c, g, c.ebx)?;
                c.ecx = VARIANT;
                c.edx = c.esp.wrapping_add(0x14);
                call(c, g, STORE, AFTER_STORE)
            }
            AFTER_STORE => variant_exit(c, g, 4),
            _ => unimplemented!("collision: variant_save: entered at {pc:#x}"),
        }
    }
}

/// `0x212f10`: EAX the variant, ECX the index (`-1` for none), one stack
/// argument (`ret 4`).
pub mod variant_load {
    use super::*;
    pub const ENTRY: u32 = 0x0021_2f10;
    pub const SITES: &[u32] = &[AFTER_PREPARE, AFTER_STORE];
    const AFTER_PREPARE: u32 = 0x0021_2f22;
    const AFTER_STORE: u32 = 0x0021_2f35;
    const PREPARE: u32 = 0x0019_d650;
    const STORE: u32 = 0x0021_73d0;

    fn exit(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
        c.edi = pop(c, g)?;
        c.ebx = pop(c, g)?;
        ret(g, c, 4)
    }

    pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result {
        match pc {
            ENTRY => {
                push(c, g, c.ebx)?;
                push(c, g, c.edi)?;
                c.edi = c.ecx;
                sub_flags(c, c.edi, u32::MAX, 32);
                c.ebx = c.eax;
                c.eax = low8(c.eax, 1);
                if c.edi == u32::MAX {
                    return exit(c, g);
                }
                call(c, g, PREPARE, AFTER_PREPARE)
            }
            AFTER_PREPARE => {
                c.eax = g.u32(c.esp.wrapping_add(0xc))?;
                push(c, g, c.eax)?;
                push(c, g, VARIANT)?;
                push(c, g, c.ebx)?;
                c.eax = c.ebx.wrapping_add(4);
                call(c, g, STORE, AFTER_STORE)
            }
            AFTER_STORE => exit(c, g),
            _ => unimplemented!("collision: variant_load: entered at {pc:#x}"),
        }
    }
}

/// `0x213380`: close the handle at `0x470024` (EAX its second argument);
/// AL is 1 when the close returned zero.
pub mod handle_close {
    use super::*;
    pub const ENTRY: u32 = 0x0021_3380;
    pub const SITES: &[u32] = &[AFTER_CLOSE];
    const AFTER_CLOSE: u32 = 0x0021_338d;
    const CLOSE: u32 = 0x002d_67c7;
    const HANDLE: u32 = 0x0047_0024;

    pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result {
        match pc {
            ENTRY => {
                c.ecx = g.u32(HANDLE)?;
                push(c, g, c.eax)?;
                push(c, g, c.ecx)?;
                call(c, g, CLOSE, AFTER_CLOSE)
            }
            AFTER_CLOSE => {
                logic_flags(c, c.eax);
                c.edx = u32::from(c.eax == 0);
                g.set_u32(HANDLE, u32::MAX)?;
                c.eax = low8(c.eax, c.edx);
                ret(g, c, 0)
            }
            _ => unimplemented!("collision: handle_close: entered at {pc:#x}"),
        }
    }
}

/// `0x2135c0`: EAX a record; clear its flag bytes. ECX ends on the last
/// row, DL on zero and the flags on the last `add`.
pub mod flag_clear {
    use super::*;
    pub const ENTRY: u32 = 0x0021_35c0;
    pub const SITES: &[u32] = &[];

    pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result {
        if pc != ENTRY {
            unimplemented!("collision: flag_clear: entered at {pc:#x}");
        }
        c.edx &= !0xff;
        logic_flags(c, 0);
        let base = c.eax;
        for at in [0x24, 0x124, 0x19c, 0x1c0, 0x828, 0x928, 0x9a0, 0x9c4] {
            g.set_u8(base.wrapping_add(at), 0)?;
        }
        // Four rows of 0x804; each row clears its own bytes.
        let rows: [&[u32]; 4] = [
            &[0x828, 0x928, 0x9a0, 0x9c4],
            &[0x828, 0x928, 0x9a0, 0x9c4],
            &[0x828, 0x928, 0x9a0],
            &[0x1c0, 0x828, 0x928, 0x9a0, 0x9c4],
        ];
        c.ecx = base.wrapping_add(0x804);
        for (i, row) in rows.iter().enumerate() {
            if i > 0 {
                add_flags(c, c.ecx, 0x804);
                c.ecx = c.ecx.wrapping_add(0x804);
            }
            for at in *row {
                g.set_u8(c.ecx.wrapping_add(*at), 0)?;
            }
        }
        // The second block: a 0x108 stride from 0x301c.
        g.set_u8(base.wrapping_add(0x301c), 0)?;
        c.ecx = base.wrapping_add(0x301c);
        // (adds before the store, offset of the store)
        let stores: [(u32, u32); 7] = [(0, 0x108), (1, 0x108), (2, 0x108), (4, 0), (5, 0), (6, 0), (6, 0x108)];
        let mut adds = 0;
        for (n, at) in stores {
            while adds < n {
                add_flags(c, c.ecx, 0x108);
                c.ecx = c.ecx.wrapping_add(0x108);
                adds += 1;
            }
            g.set_u8(c.ecx.wrapping_add(at), 0)?;
        }
        ret(g, c, 0)
    }
}

/// `0x211830`: does the object (EDX handle) carry the bit `arg` in the
/// bit table of the structure record that names it? ECX is the record
/// key (`-1`: any object passes), one stack argument the bit number
/// (`ret 4`); AL is the answer.
pub mod object_filter {
    use super::*;
    pub const ENTRY: u32 = 0x0021_1830;
    pub const SITES: &[u32] = &[];
    /// The scenario's record block; `+0x22c` is the 8-byte row array.
    const RECORDS: u32 = 0x004e_0350;

    fn done(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
        c.edi = pop(c, g)?;
        c.esi = pop(c, g)?;
        c.ebp = pop(c, g)?;
        ret(g, c, 4)
    }

    pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result {
        if pc != ENTRY {
            unimplemented!("collision: object_filter: entered at {pc:#x}");
        }
        push(c, g, c.ebp)?;
        c.ebp = g.u32(c.esp.wrapping_add(8))?;
        push(c, g, c.esi)?;
        c.esi = g.u32(OBJECTS)?;
        c.esi = g.u32(c.esi.wrapping_add(0x44))?;
        c.edx &= 0xffff;
        c.edx = object_of_array(g, c.esi, c.edx)?;
        c.eax = low8(c.eax, 0);
        sub_flags(c, c.ecx, u32::MAX, 32);
        push(c, g, c.edi)?;
        c.edi = g.u32(c.edx)?;
        if c.ecx == u32::MAX {
            c.edi = pop(c, g)?;
            c.esi = pop(c, g)?;
            c.eax = low8(c.eax, 1);
            c.ebp = pop(c, g)?;
            return ret(g, c, 4);
        }
        c.edx = c.ecx;
        c.ecx >>= 16;
        c.edx &= 0xffff;
        c.esi = 0;
        logic_flags(c, c.ecx);
        if (c.ecx as i32) <= 0 {
            return done(c, g);
        }
        push(c, g, c.ebx)?;
        c.ebx = g.u32(RECORDS)?;
        c.ebx = g.u32(c.ebx.wrapping_add(0x22c))?;
        c.edx = c.ebx.wrapping_add(c.edx.wrapping_mul(8));
        loop {
            let row = g.u32(c.edx)?;
            sub_flags(c, row, c.edi, 32);
            if row == c.edi {
                c.ecx = c.ebp & 0x1f;
                c.eax = 1u32 << c.ecx;
                c.ebp = ((c.ebp as i32) >> 5) as u32;
                c.ecx = g.u32(c.edx.wrapping_add(c.ebp.wrapping_mul(4)).wrapping_add(4))?;
                c.ebx = pop(c, g)?;
                logic_flags(c, c.ecx & c.eax);
                c.eax = low8(c.eax, u32::from(c.ecx & c.eax != 0));
                return done(c, g);
            }
            c.esi = c.esi.wrapping_add(1);
            add_flags(c, c.edx, 8);
            c.edx = c.edx.wrapping_add(8);
            sub_flags(c, c.esi, c.ecx, 32);
            if !((c.esi as i32) < (c.ecx as i32)) {
                break;
            }
        }
        c.ebx = pop(c, g)?;
        done(c, g)
    }
}
