//! The damage ports' instruction effects, plus the string moves, conversions
//! and x87 instructions only the projectile ports run.

pub(super) use crate::damage_math::cpu::*;
use runtime::{CpuAbi, Guest};
use x87::abi::{self as fp, ARITH_POP, arith_op, src_kind, status, unary_op};

/// `mov` of one dword from `from` to `to` through `register`.
pub(super) fn copy(g: &mut Guest, register: &mut u32, from: u32, to: u32) -> Fault {
    *register = g.u32(from)?;
    g.set_u32(to, *register).map_err(Into::into)
}

/// `rep movsd`, leaving `ecx`, `esi` and `edi` where a fault stopped it.
pub(super) fn movs(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    while c.ecx != 0 {
        let value = g.u32(c.esi)?;
        g.set_u32(c.edi, value)?;
        c.esi = step(c, c.esi);
        c.edi = step(c, c.edi);
        c.ecx -= 1;
    }
    Ok(())
}

pub(super) fn cvtsi2ss(c: &mut CpuAbi, pc: u32, r: usize, source: u32) -> Fault {
    let value = simd::cvtsi2ss(&mut c.mxcsr, u128::from_le_bytes(c.xmm[r]), source)
        .map_err(|_| Trap::Simd(pc))?;
    c.xmm[r] = value.to_le_bytes();
    Ok(())
}

// ---- x87 ----

/// Run `body` on the x87 state as the helpers hold it.
fn x87<T>(c: &mut CpuAbi, body: impl FnOnce(&mut fp::X87Abi) -> T) -> T {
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

/// Instruction address and low eleven opcode bits for the x87 environment.
type Site = (u32, u16);

fn check(pc: u32, code: u32) -> Fault {
    match code & status::MASK {
        status::OK | status::SUPPRESS => Ok(()),
        status::MF => Err(Trap::Pending(pc)),
        _ => Err(Trap::Unmodelled(pc)),
    }
}

fn mark(c: &mut CpuAbi, (pc, opcode): Site, operand: Option<u32>) {
    let x = &mut c.x87;
    (x.instruction_pointer, x.instruction_selector, x.opcode) = (pc, 8, opcode);
    if let Some(addr) = operand {
        (x.data_pointer, x.data_selector) = (addr, 16);
    }
}

fn register(c: &mut CpuAbi, site: Site, op: impl FnOnce(&mut fp::X87Abi) -> u32) -> Fault {
    check(site.0, x87(c, op))?;
    mark(c, site, None);
    Ok(())
}

fn read(
    c: &mut CpuAbi,
    g: &Guest,
    site: Site,
    addr: u32,
    op: impl FnOnce(&mut fp::X87Abi, u32) -> u32,
) -> Fault {
    // A pending exception has priority over the operand's page fault.
    if c.x87.status & 0x80 != 0 {
        return Err(Trap::Pending(site.0));
    }
    let bits = g.u32(addr)?;
    check(site.0, x87(c, |x| op(x, bits)))?;
    mark(c, site, Some(addr));
    Ok(())
}

pub(super) fn fld(c: &mut CpuAbi, g: &Guest, site: Site, addr: u32) -> Fault {
    read(c, g, site, addr, fp::ld_f32)
}

pub(super) fn fild(c: &mut CpuAbi, g: &Guest, site: Site, addr: u32) -> Fault {
    read(c, g, site, addr, |x, v| fp::ld_int(x, i64::from(v as i32)))
}

pub(super) fn fadd(c: &mut CpuAbi, g: &Guest, site: Site, addr: u32) -> Fault {
    read(c, g, site, addr, |x, v| {
        fp::arith(x, arith_op::ADD, 0, src_kind::F32, v.into())
    })
}

pub(super) fn fsub(c: &mut CpuAbi, g: &Guest, site: Site, addr: u32) -> Fault {
    read(c, g, site, addr, |x, v| {
        fp::arith(x, arith_op::SUB, 0, src_kind::F32, v.into())
    })
}

pub(super) fn fmul(c: &mut CpuAbi, g: &Guest, site: Site, addr: u32) -> Fault {
    read(c, g, site, addr, |x, v| {
        fp::arith(x, arith_op::MUL, 0, src_kind::F32, v.into())
    })
}

pub(super) fn fimul(c: &mut CpuAbi, g: &Guest, site: Site, addr: u32) -> Fault {
    read(c, g, site, addr, |x, v| {
        fp::arith(x, arith_op::MUL, 0, src_kind::I32, v.into())
    })
}

pub(super) fn fld_st(c: &mut CpuAbi, site: Site) -> Fault {
    register(c, site, |x| fp::ld_st(x, 0))
}

pub(super) fn faddp(c: &mut CpuAbi, site: Site) -> Fault {
    register(c, site, |x| {
        fp::arith(x, arith_op::ADD | ARITH_POP, 1, src_kind::ST, 0)
    })
}

pub(super) fn fsub_st(c: &mut CpuAbi, site: Site) -> Fault {
    register(c, site, |x| fp::arith(x, arith_op::SUB, 0, src_kind::ST, 1))
}

pub(super) fn fmulp_st2(c: &mut CpuAbi, site: Site) -> Fault {
    register(c, site, |x| {
        fp::arith(x, arith_op::MUL | ARITH_POP, 2, src_kind::ST, 0)
    })
}

pub(super) fn fadd_st(c: &mut CpuAbi, site: Site) -> Fault {
    register(c, site, |x| fp::arith(x, arith_op::ADD, 0, src_kind::ST, 1))
}

pub(super) fn fxch(c: &mut CpuAbi, site: Site, i: u32) -> Fault {
    register(c, site, |x| fp::xch(x, i))
}

pub(super) fn fsqrt(c: &mut CpuAbi, site: Site) -> Fault {
    register(c, site, |x| fp::unary(x, unary_op::SQRT))
}

pub(super) fn fabs(c: &mut CpuAbi, site: Site) -> Fault {
    register(c, site, |x| fp::unary(x, unary_op::ABS))
}

pub(super) fn fsin(c: &mut CpuAbi, site: Site) -> Fault {
    register(c, site, |x| fp::unary(x, unary_op::SIN))
}

pub(super) fn fcos(c: &mut CpuAbi, site: Site) -> Fault {
    register(c, site, |x| fp::unary(x, unary_op::COS))
}

pub(super) fn fdrop(c: &mut CpuAbi, site: Site) -> Fault {
    register(c, site, |x| fp::st_st(x, 0, true))
}

pub(super) fn fcompi(c: &mut CpuAbi, site: Site) -> Fault {
    let bits = x87(c, |x| fp::cmp(x, 0, src_kind::ST, 1, 1, true));
    check(site.0, bits)?;
    // A suppressed comparison preserves the three comparison flags.
    const COMPARED: u32 = 0x45; // ZF, PF, CF
    let written = if bits & status::MASK == status::SUPPRESS {
        STATUS & !COMPARED
    } else {
        STATUS
    };
    put(c, bits, written, 0);
    c.eflags_defined |= STATUS;
    mark(c, site, None);
    Ok(())
}

/// A failed store changes neither the x87 environment nor the stack.
fn store(c: &mut CpuAbi, g: &mut Guest, site: Site, addr: u32, pop: bool) -> Fault {
    let (code, out) = x87(c, |x| fp::st_f32(x, 0));
    check(site.0, code)?;
    let write = code & status::MASK != status::SUPPRESS;
    if write {
        g.set_u32(addr, out.value)?;
    }
    x87(c, |x| fp::store_commit(x, out.status, pop && write));
    mark(c, site, Some(addr));
    Ok(())
}

pub(super) fn fst(c: &mut CpuAbi, g: &mut Guest, site: Site, addr: u32) -> Fault {
    store(c, g, site, addr, false)
}

pub(super) fn fstp(c: &mut CpuAbi, g: &mut Guest, site: Site, addr: u32) -> Fault {
    store(c, g, site, addr, true)
}
