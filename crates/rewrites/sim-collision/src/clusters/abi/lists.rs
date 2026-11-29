//! The collision reference lists `0x1ded00`..`0x1defb0`: the list heads'
//! datum array (`[0x4f55d8]`), the node pool (`[0x4f55d4]`) and the eight
//! small functions over them (`docs/engine/collision-queries.md`, "Reference
//! lists"). Each body replays retail register, flag and stack effect for
//! effect; its guest calls (the pool's allocate and free, the array's
//! iteration, the list manager's vtable call) are call transfers resumed at
//! the retail site after each (the pattern of [`super::bsp_switch`]). The
//! calls between two of these bodies that cannot call out ([`next`]) run
//! inline with the return address pushed and popped, so the stack bytes are
//! retail's.
use crate::glue::{Memory, Result, add_flags, call, logic_flags, pop, push, ret, sub_flags};
use runtime::{CpuAbi, GuestFault};
use std::cmp::Ordering;

type Fault<T> = std::result::Result<T, GuestFault>;

/// The list heads' datum array pointer, and the node pool's.
const HEADS: u32 = 0x004f_55d8;
const POOL: u32 = 0x004f_55d4;
/// The object table (the count body reads each node's object flags).
const OBJECTS: u32 = 0x004e_0300;
/// The list manager's object pointer (`0x1ded00` allocates through it).
const MANAGER: u32 = 0x0051_0c2c;
const NONE: u32 = u32::MAX;

/// The guest functions the bodies call.
pub const POOL_ALLOCATE: u32 = 0x0016_b840;
pub const ARRAY_FIRST: u32 = 0x0016_bc00;
pub const ARRAY_FREE: u32 = 0x0016_ba40;
pub const ARRAY_INIT: u32 = 0x0016_b5f0;
pub const POOL_INIT: u32 = 0x0029_6270;
pub const POOL_FIND: u32 = 0x0029_6370;
pub const POOL_UNLINK: u32 = 0x0029_6330;
pub const POOL_FREE: u32 = 0x0029_63b0;

/// The status-flag helpers the bodies need beyond [`crate::glue`]'s.
pub(super) mod fl {
    use super::*;

    const STATUS: u32 = 0x8d5;
    const CF: u32 = 0x1;
    const PF: u32 = 0x4;
    const AF: u32 = 0x10;
    const ZF: u32 = 0x40;
    const SF: u32 = 0x80;
    const OF: u32 = 0x800;

    /// Write the status bits in `touched`: `value` and the defined `valid`.
    fn set(c: &mut CpuAbi, touched: u32, value: u32, valid: u32) {
        c.eflags = (c.eflags & !touched) | value;
        c.eflags_defined = (c.eflags_defined & !touched) | valid;
    }

    fn szp(v: u32, width: u32) -> u32 {
        let sign = 1 << (width - 1);
        let mask = u32::MAX >> (32 - width);
        (u32::from(v & sign != 0) << 7)
            | (u32::from(v & mask == 0) << 6)
            | (u32::from((v as u8).count_ones() % 2 == 0) << 2)
    }

    /// `test r8, r8` and `xor r8, r8`: the flags of a byte result.
    pub fn logic8(c: &mut CpuAbi, v: u8) {
        logic_flags(c, u32::from(v));
        c.eflags = (c.eflags & !SF) | (u32::from(v) & SF);
    }

    /// `inc`/`dec r/m` at `width` bits: CF is kept.
    pub fn incdec(c: &mut CpuAbi, a: u32, inc: bool, width: u32) -> u32 {
        let mask = u32::MAX >> (32 - width);
        let a = a & mask;
        let r = if inc { a.wrapping_add(1) } else { a.wrapping_sub(1) } & mask;
        let sign = 1 << (width - 1);
        let edge = if inc { sign - 1 } else { sign };
        let value = szp(r, width) | ((a ^ 1 ^ r) & AF) | (u32::from(a == edge) << 11);
        set(c, STATUS & !CF, value, STATUS & !CF);
        r
    }

    /// `imul r32, r/m32`: the truncated product; CF and OF say it did not
    /// fit, the rest are undefined.
    pub fn imul(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
        let p = i64::from(a as i32) * i64::from(b as i32);
        let r = p as i32;
        let over = u32::from(i64::from(r) != p);
        set(c, STATUS, over | (over << 11), CF | OF);
        r as u32
    }

    /// A shift by a constant count that is neither zero nor one: CF the
    /// last bit out, SF, ZF and PF of the result; OF and AF undefined.
    pub fn shift(c: &mut CpuAbi, res: u32, cf: bool) {
        set(c, STATUS, u32::from(cf) | szp(res, 32), CF | SF | ZF | PF);
    }

    /// `comiss`: ZF, PF and CF from the order, OF, SF and AF clear.
    pub fn comiss(c: &mut CpuAbi, order: Option<Ordering>) {
        let value = match order {
            None => ZF | PF | CF,
            Some(Ordering::Less) => CF,
            Some(Ordering::Equal) => ZF,
            Some(Ordering::Greater) => 0,
        };
        set(c, STATUS, value, STATUS);
    }

    pub fn low8(reg: u32, v: u32) -> u32 {
        (reg & !0xff) | (v & 0xff)
    }
}
use fl::{imul, low8};

fn times3(v: u32) -> u32 {
    v.wrapping_mul(3)
}

/// `0x1ded00`: no arguments. Allocates the heads' array through the list
/// manager's vtable, initialises it and the node pool.
pub mod init {
    use super::*;
    pub const ENTRY: u32 = 0x001d_ed00;
    pub const SITES: &[u32] = &[AFTER_NEW, AFTER_ARRAY_INIT, AFTER_POOL_INIT];
    const AFTER_NEW: u32 = 0x001d_ed14;
    const AFTER_ARRAY_INIT: u32 = 0x001d_ed32;
    const AFTER_POOL_INIT: u32 = 0x001d_ed4d;
    const ARRAY_STRING: u32 = 0x0045_5adc;
    const POOL_STRING: u32 = 0x0045_5ad0;

    fn pool(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
        push(c, g, 0)?;
        c.ebx = 0x80;
        c.eax = POOL_STRING;
        g.set_u32(HEADS, c.esi)?;
        call(c, g, POOL_INIT, AFTER_POOL_INIT)
    }

    pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result {
        match pc {
            ENTRY => {
                c.ecx = g.u32(MANAGER)?;
                c.eax = g.u32(c.ecx)?;
                push(c, g, c.ebx)?;
                push(c, g, c.esi)?;
                push(c, g, c.edi)?;
                push(c, g, 0x294)?;
                c.edi = c.ecx;
                let allocate = g.u32(c.eax)?;
                call(c, g, allocate, AFTER_NEW)
            }
            AFTER_NEW => {
                c.esi = c.eax;
                logic_flags(c, c.esi);
                if c.esi == 0 {
                    return pool(c, g);
                }
                push(c, g, c.edi)?;
                push(c, g, ARRAY_STRING)?;
                push(c, g, c.esi)?;
                c.ecx = 0;
                logic_flags(c, 0);
                c.edx = 0xc;
                c.ebx = 0x30;
                call(c, g, ARRAY_INIT, AFTER_ARRAY_INIT)
            }
            AFTER_ARRAY_INIT => {
                let v = g.u8(c.esi.wrapping_add(0x2a))? | 4;
                g.set_u8(c.esi.wrapping_add(0x2a), v)?;
                fl::logic8(c, v);
                pool(c, g)
            }
            AFTER_POOL_INIT => {
                c.edi = pop(c, g)?;
                c.esi = pop(c, g)?;
                g.set_u32(POOL, c.eax)?;
                c.ebx = pop(c, g)?;
                ret(g, c, 0)
            }
            _ => unimplemented!("collision: list_init: entered at {pc:#x}"),
        }
    }
}

/// `0x1ded60`: no arguments. Allocates a node (pruning the lists once when
/// the pool is full) and clears the head it returns.
pub mod reset {
    use super::*;
    pub const ENTRY: u32 = 0x001d_ed60;
    pub const SITES: &[u32] = &[AFTER_FIRST, AFTER_PRUNE, AFTER_SECOND];
    const AFTER_FIRST: u32 = 0x001d_ed6e;
    const AFTER_PRUNE: u32 = 0x001d_ed78;
    const AFTER_SECOND: u32 = 0x001d_ed7f;
    const PRUNE: u32 = 0x001d_eed0;

    fn exit(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
        c.esi = pop(c, g)?;
        ret(g, c, 0)
    }

    fn clear(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
        c.edx = g.u32(c.esi.wrapping_add(0x44))?;
        c.ecx = c.eax & 0xffff;
        logic_flags(c, c.ecx);
        c.ecx = c.edx.wrapping_add(times3(c.ecx).wrapping_mul(4));
        g.set_u16(c.ecx.wrapping_add(6), 0)?;
        g.set_u32(c.ecx.wrapping_add(8), NONE)?;
        exit(c, g)
    }

    pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result {
        match pc {
            ENTRY => {
                push(c, g, c.esi)?;
                c.esi = g.u32(HEADS)?;
                c.edx = c.esi;
                call(c, g, POOL_ALLOCATE, AFTER_FIRST)
            }
            AFTER_FIRST => {
                sub_flags(c, c.eax, NONE, 32);
                if c.eax != NONE {
                    return clear(c, g);
                }
                call(c, g, PRUNE, AFTER_PRUNE)
            }
            AFTER_PRUNE => {
                c.edx = c.esi;
                call(c, g, POOL_ALLOCATE, AFTER_SECOND)
            }
            AFTER_SECOND => {
                sub_flags(c, c.eax, NONE, 32);
                if c.eax == NONE {
                    return exit(c, g);
                }
                clear(c, g)
            }
            _ => unimplemented!("collision: list_reset: entered at {pc:#x}"),
        }
    }
}

/// `0x1dedb0`: EAX the head's handle, one stack argument (`ret 4`).
/// Allocates a node, links it at the head's front with the argument, and
/// counts it.
pub mod push_front {
    use super::*;
    pub const ENTRY: u32 = 0x001d_edb0;
    pub const SITES: &[u32] = &[AFTER_ALLOCATE];
    const AFTER_ALLOCATE: u32 = 0x001d_edd0;

    pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result {
        match pc {
            ENTRY => {
                c.ecx = g.u32(HEADS)?;
                c.edx = g.u32(c.ecx.wrapping_add(0x44))?;
                c.eax &= 0xffff;
                logic_flags(c, c.eax);
                c.eax = times3(c.eax);
                push(c, g, c.esi)?;
                c.esi = c.edx.wrapping_add(c.eax.wrapping_mul(4));
                c.edx = g.u32(POOL)?;
                call(c, g, POOL_ALLOCATE, AFTER_ALLOCATE)
            }
            AFTER_ALLOCATE => {
                sub_flags(c, c.eax, NONE, 32);
                if c.eax != NONE {
                    c.ecx = c.eax & 0xffff;
                    logic_flags(c, c.ecx);
                    let stride = g.u32(c.edx.wrapping_add(0x24))?;
                    c.ecx = imul(c, c.ecx, stride);
                    push(c, g, c.edi)?;
                    c.edi = g.u32(c.edx.wrapping_add(0x44))?;
                    c.edx = g.u32(c.esp.wrapping_add(0xc))?;
                    add_flags(c, c.ecx, c.edi);
                    c.ecx = c.ecx.wrapping_add(c.edi);
                    g.set_u32(c.ecx.wrapping_add(4), c.edx)?;
                    c.edx = g.u32(c.esi.wrapping_add(8))?;
                    g.set_u32(c.ecx.wrapping_add(8), c.edx)?;
                    g.set_u32(c.esi.wrapping_add(8), c.eax)?;
                    c.edi = pop(c, g)?;
                }
                let count = g.u16(c.esi.wrapping_add(6))?;
                let count = fl::incdec(c, u32::from(count), true, 16);
                g.set_u16(c.esi.wrapping_add(6), count as u16)?;
                c.esi = pop(c, g)?;
                ret(g, c, 4)
            }
            _ => unimplemented!("collision: list_push: entered at {pc:#x}"),
        }
    }
}

/// `0x1dee00`: EAX the head's handle, ECX the value. AL is 1 when the
/// value was found and unlinked.
pub mod remove {
    use super::*;
    pub const ENTRY: u32 = 0x001d_ee00;
    pub const SITES: &[u32] = &[AFTER_FIND, AFTER_UNLINK];
    const AFTER_FIND: u32 = 0x001d_ee2b;
    const AFTER_UNLINK: u32 = 0x001d_ee3e;

    fn exit(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
        c.edi = pop(c, g)?;
        c.esi = pop(c, g)?;
        c.ebp = pop(c, g)?;
        Ok(runtime::TransferAbi::jump(0)).and_then(|_| Ok(()))?;
        ret(g, c, 0)
    }

    pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result {
        match pc {
            ENTRY => {
                push(c, g, c.ebx)?;
                push(c, g, c.ebp)?;
                push(c, g, c.esi)?;
                push(c, g, c.edi)?;
                c.edi = c.ecx;
                c.ecx = g.u32(HEADS)?;
                c.edx = g.u32(c.ecx.wrapping_add(0x44))?;
                c.eax &= 0xffff;
                logic_flags(c, c.eax);
                c.eax = times3(c.eax);
                c.esi = c.edx.wrapping_add(c.eax.wrapping_mul(4));
                c.eax = g.u32(POOL)?;
                c.ebp = c.esi.wrapping_add(8);
                c.ecx = c.ebp;
                c.ebx &= !0xff;
                fl::logic8(c, 0);
                call(c, g, POOL_FIND, AFTER_FIND)
            }
            AFTER_FIND => {
                fl::logic8(c, c.eax as u8);
                if c.eax & 0xff == 0 {
                    c.edi = pop(c, g)?;
                    c.esi = pop(c, g)?;
                    c.ebp = pop(c, g)?;
                    c.eax = low8(c.eax, c.ebx);
                    c.ebx = pop(c, g)?;
                    return ret(g, c, 0);
                }
                c.edx = g.u32(POOL)?;
                c.ebx = c.edi;
                c.eax = c.ebp;
                call(c, g, POOL_UNLINK, AFTER_UNLINK)
            }
            AFTER_UNLINK => {
                let count = g.u16(c.esi.wrapping_add(6))?;
                let count = fl::incdec(c, u32::from(count), false, 16);
                g.set_u16(c.esi.wrapping_add(6), count as u16)?;
                c.edi = pop(c, g)?;
                c.esi = pop(c, g)?;
                c.ebp = pop(c, g)?;
                c.eax = low8(c.eax, 1);
                c.ebx = pop(c, g)?;
                ret(g, c, 0)
            }
            _ => unimplemented!("collision: list_remove: entered at {pc:#x}"),
        }
    }
}

/// `0x1dee80`: EBX points at a node handle; it advances to the node's
/// successor and EAX is the node's value (`-1` for none). No guest calls.
pub mod next {
    use super::*;
    pub const ENTRY: u32 = 0x001d_ee80;
    pub const SITES: &[u32] = &[];

    pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result {
        if pc != ENTRY {
            unimplemented!("collision: list_next: entered at {pc:#x}");
        }
        body(c, g)
    }

    /// The body, entered with its return address on the stack.
    pub(super) fn body(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
        c.eax = g.u32(c.ebx)?;
        sub_flags(c, c.eax, NONE, 32);
        if c.eax == NONE {
            c.eax |= NONE;
            logic_flags(c, c.eax);
            return ret(g, c, 0);
        }
        c.ecx = g.u32(POOL)?;
        push(c, g, c.esi)?;
        c.esi = g.u32(c.ecx.wrapping_add(0x24))?;
        c.eax &= 0xffff;
        logic_flags(c, c.eax);
        c.eax = imul(c, c.eax, c.esi);
        push(c, g, c.edi)?;
        c.edi = g.u32(c.ecx.wrapping_add(0x44))?;
        c.edx = g.u32(c.eax.wrapping_add(c.edi).wrapping_add(8))?;
        add_flags(c, c.eax, c.edi);
        c.eax = c.eax.wrapping_add(c.edi);
        sub_flags(c, c.edx, NONE, 32);
        if c.edx != NONE {
            c.ecx = c.edx & 0xffff;
            logic_flags(c, c.ecx);
            c.ecx = imul(c, c.ecx, c.esi);
            // prefetcht0 [ecx + edi]: no effect, never faults.
            add_flags(c, c.ecx, c.edi);
            c.ecx = c.ecx.wrapping_add(c.edi);
        }
        c.edi = pop(c, g)?;
        g.set_u32(c.ebx, c.edx)?;
        c.eax = g.u32(c.eax.wrapping_add(4))?;
        c.esi = pop(c, g)?;
        ret(g, c, 0)
    }

    /// `call 0x1dee80` made inline: the return address `site` goes on the
    /// stack and comes off again.
    pub(super) fn called(c: &mut CpuAbi, g: &mut impl Memory, site: u32) -> Fault<()> {
        push(c, g, site)?;
        body(c, g)?;
        Ok(())
    }
}

/// `0x1dee50`: EAX the output word, ECX a node handle (`-1` for none).
/// Stores the node's successor handle to the output and advances it.
pub mod first {
    use super::*;
    pub const ENTRY: u32 = 0x001d_ee50;
    pub const SITES: &[u32] = &[];
    const AFTER_NEXT: u32 = 0x001d_ee78;

    pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result {
        if pc != ENTRY {
            unimplemented!("collision: list_first: entered at {pc:#x}");
        }
        push(c, g, c.ebx)?;
        c.ebx = c.eax;
        c.eax = NONE;
        logic_flags(c, c.eax);
        sub_flags(c, c.ecx, NONE, 32);
        if c.ecx != NONE {
            c.ecx &= 0xffff;
            logic_flags(c, c.ecx);
            c.eax = times3(c.ecx);
            c.ecx = g.u32(HEADS)?;
            c.edx = g.u32(c.ecx.wrapping_add(0x44))?;
            c.eax = g.u32(c.edx.wrapping_add(c.eax.wrapping_mul(4)).wrapping_add(8))?;
            g.set_u32(c.ebx, c.eax)?;
            next::called(c, g, AFTER_NEXT)?;
        }
        c.ebx = pop(c, g)?;
        ret(g, c, 0)
    }
}

/// `0x1deed0`: no arguments. Walks every used node of the heads' array and
/// recycles the empty ones' lists.
pub mod prune {
    use super::*;
    pub const ENTRY: u32 = 0x001d_eed0;
    pub const SITES: &[u32] = &[AFTER_FIRST, AFTER_FREE, AFTER_RELEASE];
    const AFTER_FIRST: u32 = 0x001d_eee1;
    const AFTER_FREE: u32 = 0x001d_ef3c;
    const AFTER_RELEASE: u32 = 0x001d_ef45;

    /// `movsx r, word [array data + stride * index]` shifted left 16 and
    /// ORed with the index: the handle with its salt.
    fn handle(c: &mut CpuAbi, g: &impl Memory, index: u32, stride: u32, data: u32) -> Fault<u32> {
        let salt = g.u16(stride.wrapping_add(data))? as i16 as i32 as u32;
        let _ = index;
        let shifted = salt << 16;
        fl::shift(c, shifted, salt >> 16 & 1 != 0);
        Ok(shifted)
    }

    fn exit(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
        c.edi = pop(c, g)?;
        c.ebx = pop(c, g)?;
        ret(g, c, 0)
    }

    /// `0x1def10`: one cursor `edi`.
    fn visit(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
        c.ecx = g.u32(c.ebx.wrapping_add(0x44))?;
        c.esi = c.edi & 0xffff;
        logic_flags(c, c.esi);
        c.eax = times3(c.esi);
        let at = c.ecx.wrapping_add(c.eax.wrapping_mul(4));
        let used = g.u16(at.wrapping_add(4))?;
        sub_flags(c, u32::from(used), 0, 16);
        c.eax = at;
        if used != 0 {
            return checked(c, g);
        }
        sub_flags(c, c.edi, NONE, 32);
        if c.edi == NONE {
            return after_check(c, g, true);
        }
        c.eax = g.u32(c.eax.wrapping_add(8))?;
        c.edx = g.u32(POOL)?;
        call(c, g, POOL_FREE, AFTER_FREE)
    }

    /// `0x1def45`: the cursor's compare, then the next-slot search.
    fn checked(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
        sub_flags(c, c.edi, NONE, 32);
        after_check(c, g, c.edi == NONE)
    }

    fn after_check(c: &mut CpuAbi, g: &mut impl Memory, none: bool) -> Result {
        if none {
            c.eax = 0;
            logic_flags(c, 0);
        } else {
            c.eax = c.esi.wrapping_add(1);
        }
        c.esi = NONE;
        logic_flags(c, c.esi);
        logic_flags(c, c.eax);
        let mut found = false;
        if (c.eax as i32) >= 0 {
            c.edi = g.u32(c.ebx.wrapping_add(0x38))?;
            sub_flags(c, c.eax, c.edi, 32);
            if (c.eax as i32) < (c.edi as i32) {
                c.edx = g.u32(c.ebx.wrapping_add(0x48))?;
                loop {
                    c.ecx = c.eax & 0x1f;
                    c.ebp = 1u32 << c.ecx;
                    c.ecx = ((c.eax as i32) >> 5) as u32;
                    let word = g.u32(c.edx.wrapping_add(c.ecx.wrapping_mul(4)))?;
                    logic_flags(c, word & c.ebp);
                    if word & c.ebp != 0 {
                        c.esi = c.eax;
                        found = true;
                        break;
                    }
                    c.eax = c.eax.wrapping_add(1);
                    sub_flags(c, c.eax, c.edi, 32);
                    if (c.eax as i32) >= (c.edi as i32) {
                        break;
                    }
                }
            }
        }
        let _ = found;
        c.eax = NONE;
        logic_flags(c, c.eax);
        sub_flags(c, c.esi, NONE, 32);
        if c.esi != NONE {
            c.edx = g.u32(c.ebx.wrapping_add(0x24))?;
            c.eax = g.u32(c.ebx.wrapping_add(0x44))?;
            c.edx = imul(c, c.edx, c.esi);
            let salt = handle(c, g, c.esi, c.edx, c.eax)?;
            c.eax = salt;
            c.eax |= c.esi;
            logic_flags(c, c.eax);
        }
        sub_flags(c, c.eax, NONE, 32);
        c.edi = c.eax;
        if c.eax != NONE {
            return visit(c, g);
        }
        c.esi = pop(c, g)?;
        c.ebp = pop(c, g)?;
        exit(c, g)
    }

    pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result {
        match pc {
            ENTRY => {
                push(c, g, c.ebx)?;
                c.ebx = g.u32(HEADS)?;
                push(c, g, c.edi)?;
                c.edx = 0;
                logic_flags(c, 0);
                c.ecx = c.ebx;
                call(c, g, ARRAY_FIRST, AFTER_FIRST)
            }
            AFTER_FIRST => {
                c.edi = NONE;
                logic_flags(c, c.edi);
                sub_flags(c, c.eax, NONE, 32);
                if c.eax != NONE {
                    c.ecx = g.u32(c.ebx.wrapping_add(0x24))?;
                    c.edx = g.u32(c.ebx.wrapping_add(0x44))?;
                    c.ecx = imul(c, c.ecx, c.eax);
                    c.edi = handle(c, g, c.eax, c.ecx, c.edx)?;
                    c.edi |= c.eax;
                    logic_flags(c, c.edi);
                }
                sub_flags(c, c.edi, NONE, 32);
                if c.edi == NONE {
                    return exit(c, g);
                }
                push(c, g, c.ebp)?;
                push(c, g, c.esi)?;
                visit(c, g)
            }
            AFTER_FREE => {
                c.eax = c.edi;
                c.edx = c.ebx;
                call(c, g, ARRAY_FREE, AFTER_RELEASE)
            }
            AFTER_RELEASE => checked(c, g),
            _ => unimplemented!("collision: list_prune: entered at {pc:#x}"),
        }
    }
}

/// `0x1defb0`: EAX a head's handle. AX is the count of the head's objects
/// that do not have bit 2 of their flags byte (`+0x10a`) set.
pub mod count {
    use super::*;
    pub const ENTRY: u32 = 0x001d_efb0;
    pub const SITES: &[u32] = &[];
    const AFTER_NEXT: u32 = 0x001d_efe6;

    fn low16(reg: u32, v: u32) -> u32 {
        (reg & !0xffff) | (v & 0xffff)
    }

    /// `0x1df078`: the frame's exit with only ESI popped.
    fn exit_empty(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
        c.eax = low16(c.eax, c.esi);
        c.esi = pop(c, g)?;
        let before = c.esp;
        c.esp = c.esp.wrapping_add(8);
        add_flags(c, before, 8);
        ret(g, c, 0)
    }

    pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result {
        if pc != ENTRY {
            unimplemented!("collision: list_count: entered at {pc:#x}");
        }
        let before = c.esp;
        c.esp = c.esp.wrapping_sub(8);
        sub_flags(c, before, 8, 32);
        push(c, g, c.esi)?;
        c.esi = 0;
        logic_flags(c, 0);
        sub_flags(c, c.eax, NONE, 32);
        g.set_u32(c.esp.wrapping_add(8), c.esi)?;
        if c.eax == NONE {
            return exit_empty(c, g);
        }
        c.ecx = g.u32(HEADS)?;
        c.edx = g.u32(c.ecx.wrapping_add(0x44))?;
        c.eax &= 0xffff;
        logic_flags(c, c.eax);
        c.eax = times3(c.eax);
        c.eax = g.u32(c.edx.wrapping_add(c.eax.wrapping_mul(4)).wrapping_add(8))?;
        push(c, g, c.ebx)?;
        c.ebx = c.esp.wrapping_add(8);
        g.set_u32(c.esp.wrapping_add(8), c.eax)?;
        next::called(c, g, AFTER_NEXT)?;
        sub_flags(c, c.eax, NONE, 32);
        if c.eax == NONE {
            c.ebx = pop(c, g)?;
            return exit_empty(c, g);
        }
        c.ecx = g.u32(OBJECTS)?;
        c.ebx = g.u32(POOL)?;
        push(c, g, c.ebp)?;
        c.ebp = g.u32(c.ecx.wrapping_add(0x44))?;
        c.ecx = g.u32(c.esp.wrapping_add(0xc))?;
        push(c, g, c.edi)?;
        loop {
            c.eax &= 0xffff;
            logic_flags(c, c.eax);
            c.edx = times3(c.eax);
            c.eax = g.u32(c.ebp.wrapping_add(c.edx.wrapping_mul(4)).wrapping_add(8))?;
            let flags = g.u8(c.eax.wrapping_add(0x10a))?;
            c.edx = low8(c.edx, u32::from(flags));
            // shr dl, 2: CF the last bit out; OF is undefined for this
            // count, AF is too.
            let shifted = flags >> 2;
            c.edx = low8(c.edx, u32::from(shifted));
            fl::shift(c, u32::from(shifted), flags >> 1 & 1 != 0);
            c.eflags = (c.eflags & !0x80) | (u32::from(shifted) & 0x80);
            let z = shifted & 1;
            fl::logic8(c, z);
            if z == 0 {
                c.esi = c.esi.wrapping_add(1);
                fl::incdec(c, c.esi.wrapping_sub(1), true, 32);
                g.set_u32(c.esp.wrapping_add(0x14), c.esi)?;
            }
            sub_flags(c, c.ecx, NONE, 32);
            if c.ecx == NONE {
                c.eax = NONE;
                logic_flags(c, c.eax);
            } else {
                c.edx = g.u32(c.ebx.wrapping_add(0x24))?;
                c.esi = g.u32(c.ebx.wrapping_add(0x44))?;
                c.ecx &= 0xffff;
                logic_flags(c, c.ecx);
                c.ecx = imul(c, c.ecx, c.edx);
                add_flags(c, c.ecx, c.esi);
                c.ecx = c.ecx.wrapping_add(c.esi);
                c.edi = c.ecx;
                c.ecx = g.u32(c.edi.wrapping_add(8))?;
                sub_flags(c, c.ecx, NONE, 32);
                if c.ecx != NONE {
                    c.eax = c.ecx & 0xffff;
                    logic_flags(c, c.eax);
                    c.eax = imul(c, c.eax, c.edx);
                    add_flags(c, c.eax, c.esi);
                    c.eax = c.eax.wrapping_add(c.esi);
                }
                c.eax = g.u32(c.edi.wrapping_add(4))?;
                c.esi = g.u32(c.esp.wrapping_add(0x14))?;
            }
            sub_flags(c, c.eax, NONE, 32);
            if c.eax == NONE {
                break;
            }
        }
        c.edi = pop(c, g)?;
        c.ebp = pop(c, g)?;
        c.ebx = pop(c, g)?;
        exit_empty(c, g)
    }
}
