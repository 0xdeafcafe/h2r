//! The x87 instructions of the azimuth image, each with the wait, outcome and
//! last-instruction record retail's has. A [`Site`] is its address and the low
//! eleven opcode bits. A memory source waits before its load, and a faulting
//! store leaves the x87 state as it was.

use super::Stop;
use crate::sim_sound::callback_abi::cpu::{x87_pending, x87_unmodelled};
use runtime::{CpuAbi, Guest};
use x87::abi::{self as fp, status};

pub(super) use fp::{arith_op, unary_op};

pub(super) type Site = (u32, u16);

/// Source kinds of `arith`.
const ST: u32 = 0;
const M32: u32 = 1;

/// Run `body` on the x87 state as the helpers hold it.
fn with<T>(c: &mut CpuAbi, body: impl FnOnce(&mut fp::X87Abi) -> T) -> T {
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
    (r.st, r.control, r.status, r.tag) = (x.st, x.control, x.status, x.tag);
    result
}

fn pending(c: &mut CpuAbi, pc: u32) -> Stop {
    c.eip = pc;
    Stop::Transfer(x87_pending())
}

fn wait(c: &mut CpuAbi, pc: u32) -> Result<(), Stop> {
    if c.x87.status & 0x80 != 0 {
        return Err(pending(c, pc));
    }
    Ok(())
}

/// Stop on a helper's status, if the instruction did not complete.
fn check(c: &mut CpuAbi, pc: u32, code: u32) -> Result<(), Stop> {
    match code & status::MASK {
        status::MF => Err(pending(c, pc)),
        status::UNMODELLED => {
            c.eip = pc;
            Err(Stop::Transfer(x87_unmodelled()))
        }
        _ => Ok(()),
    }
}

/// Record the instruction, with the flat selectors. A register form keeps the
/// last operand address.
fn mark(c: &mut CpuAbi, (pc, opcode): Site, operand: Option<u32>) {
    c.x87.instruction_pointer = pc;
    c.x87.instruction_selector = 8;
    c.x87.opcode = opcode;
    if let Some(at) = operand {
        c.x87.data_pointer = at;
        c.x87.data_selector = 16;
    }
}

fn run(
    c: &mut CpuAbi,
    site: Site,
    operand: Option<u32>,
    body: impl FnOnce(&mut fp::X87Abi) -> u32,
) -> Result<(), Stop> {
    let code = with(c, body);
    check(c, site.0, code)?;
    mark(c, site, operand);
    Ok(())
}

/// `fld dword [at]`.
pub(super) fn fld(c: &mut CpuAbi, m: &Guest, site: Site, at: u32) -> Result<(), Stop> {
    wait(c, site.0)?;
    let value = m.u32(at)?;
    run(c, site, Some(at), |x| fp::ld_f32(x, value))
}

/// `fld st(i)`.
pub(super) fn fld_st(c: &mut CpuAbi, site: Site, i: u32) -> Result<(), Stop> {
    run(c, site, None, |x| fp::ld_st(x, i))
}

/// `op st, dword [at]`.
pub(super) fn arith(c: &mut CpuAbi, m: &Guest, site: Site, op: u32, at: u32) -> Result<(), Stop> {
    wait(c, site.0)?;
    let value = m.u32(at)?;
    run(c, site, Some(at), |x| fp::arith(x, op, 0, M32, u64::from(value)))
}

/// `op st(dst), st(src)`.
pub(super) fn arith_st(c: &mut CpuAbi, site: Site, op: u32, dst: u32, src: u32) -> Result<(), Stop> {
    run(c, site, None, |x| fp::arith(x, op, dst, ST, u64::from(src)))
}

pub(super) fn unary(c: &mut CpuAbi, site: Site, op: u32) -> Result<(), Stop> {
    run(c, site, None, |x| fp::unary(x, op))
}

/// `fstp st(dst)`.
pub(super) fn fstp_st(c: &mut CpuAbi, site: Site, dst: u32) -> Result<(), Stop> {
    run(c, site, None, |x| fp::st_st(x, dst, true))
}

/// `fst`/`fstp dword [at]`. A suppressed store writes nothing and keeps the
/// stack.
pub(super) fn fst(c: &mut CpuAbi, m: &mut Guest, site: Site, at: u32, pop: bool) -> Result<(), Stop> {
    let (code, store) = with(c, |x| fp::st_f32(x, 0));
    check(c, site.0, code)?;
    let written = code == status::OK;
    if written {
        m.set_u32(at, store.value)?;
    }
    with(c, |x| {
        fp::store_commit(x, store.status, pop && written);
    });
    mark(c, site, Some(at));
    Ok(())
}

/// `fcomip st, st(1)`: ZF, PF and CF from the compare, or as they were if it
/// was suppressed, and OF, SF and AF clear.
pub(super) fn fcomip(c: &mut CpuAbi, site: Site) -> Result<(), Stop> {
    const COMPARED: u32 = fp::EFL_ZF | fp::EFL_PF | fp::EFL_CF;
    let code = with(c, |x| fp::cmp(x, 0, ST, 1, 1, true));
    check(c, site.0, code)?;
    if code & status::MASK != status::SUPPRESS {
        c.eflags = (c.eflags & !COMPARED) | (code & COMPARED);
    }
    c.eflags &= !0x890;
    c.eflags_defined |= 0x8d5;
    mark(c, site, None);
    Ok(())
}
