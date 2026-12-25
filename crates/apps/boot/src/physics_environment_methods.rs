//! Short Havok module callbacks: bringing the module up and down, the level's
//! bodies and MOPP shape, and small queries, as native Rust. Guest memory is
//! read and written in the retail order, every register and flag is left as
//! the original leaves it, and every callee is still called.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{fnv64, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, logic_flags, sub_flags};
use runtime::events::GuestException;
use runtime::{CpuAbi, Dispatch, Event, ExecCtx, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:physics-environment";
pub(crate) const NAME: &str = "physics environment";

/// The world, its level body and level shape, and the body count.
const WORLD: u32 = 0x51e9a4;
const LEVEL_BODY: u32 = 0x47f048;
const LEVEL_SHAPE: u32 = 0x4f55b0;
const BODY_COUNT: u32 = 0x47f050;

enum Trap {
    Memory(GuestFault),
    /// A `movaps` through a misaligned address, at this instruction.
    Misaligned(u32),
}

impl From<GuestFault> for Trap {
    fn from(fault: GuestFault) -> Self {
        Self::Memory(fault)
    }
}

type Step = Result<TransferAbi, Trap>;
/// A body from its entry or one of its resume points, named by `pc`.
type Run = fn(u32, &mut CpuAbi, &mut Guest) -> Step;

struct Site {
    entry: u32,
    /// The body's length and FNV-1a, so only the retail bytes bind.
    len: usize,
    hash: u64,
    resumes: &'static [u32],
    run: Run,
}

const fn site(entry: u32, len: usize, hash: u64, resumes: &'static [u32], run: Run) -> Site {
    Site {
        entry,
        len,
        hash,
        resumes,
        run,
    }
}

// In address order.
static SITES: &[Site] = &[
    site(
        0x1c25a0,
        88,
        0x186791fddce541e4,
        &[0x1c25cf, 0x1c25e0, 0x1c25e5, 0x1c25ea, 0x1c25ef, 0x1c25f4],
        initialize,
    ),
    site(
        0x1c2600,
        98,
        0x8ccbb82f60514fae,
        &[0x1c2605, 0x1c261c, 0x1c2625, 0x1c2651],
        dispose,
    ),
    site(
        0x1c2890,
        125,
        0x8a2d103c80f78565,
        &[0x1c28af, 0x1c28c6, 0x1c28e5, 0x1c2903],
        dispose_level_body,
    ),
    site(
        0x1c29d0,
        59,
        0x643fd13201d35d8d,
        &[0x1c29e2, 0x1c2a04, 0x1c2a09],
        remove_level_body,
    ),
    site(
        0x1c39c0,
        124,
        0x0a2b27b944054be2,
        &[0x1c39fa, 0x1c3a15, 0x1c3a2d, 0x1c3a32],
        add_entity,
    ),
    site(
        0x1c3b20,
        68,
        0xb008e194d43710e5,
        &[0x1c3b30, 0x1c3b4d],
        build_mopp,
    ),
    site(0x1c4560, 41, 0xa63aaf154f2505d3, &[0x1c4582], stats_printf),
    site(0x1c51c0, 67, 0x9a28b558a90c140b, &[0x1c51e0], make_space),
    site(0x1c55b0, 48, 0x365869e36616320f, &[PARENT_LOOP], shape_key),
    site(0x1c58f0, 22, 0x1e969da5f3735d56, &[], splat_scalar),
];

/// The callees called directly, which the lift must keep.
const TARGETS: &[u32] = &[
    0x146b30, 0x146b80, 0x146de0, 0x163ba0, 0x1c4040, 0x1c51c0, 0x1cec30, 0x1edbc0, 0x2263c0,
    0x226440, 0x278f00, 0x279740, 0x2d1d3e, 0x2df760, 0x30bc90, 0x30bd50, 0x30f2d0, 0x30f800,
    0x321980, 0x3312fa,
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

/// The virtual callees come from the image's vtables, which the lift follows.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    TARGETS.iter().copied()
}

fn add(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(cpu, a, b);
    a.wrapping_add(b)
}

fn test(cpu: &mut CpuAbi, value: u32) {
    logic_flags(cpu, value);
}

fn test_al(cpu: &mut CpuAbi) {
    logic_flags(cpu, cpu.eax as u8 as i8 as u32);
}

/// `inc` or `dec`: CF keeps its value and its definedness.
fn keep_carry(cpu: &mut CpuAbi, flags: impl FnOnce(&mut CpuAbi)) {
    let (value, defined) = (cpu.eflags & 1, cpu.eflags_defined & 1);
    flags(cpu);
    cpu.eflags = (cpu.eflags & !1) | value;
    cpu.eflags_defined = (cpu.eflags_defined & !1) | defined;
}

fn inc(cpu: &mut CpuAbi, a: u32) -> u32 {
    keep_carry(cpu, |c| add_flags(c, a, 1));
    a.wrapping_add(1)
}

fn half(mem: &Guest, addr: u32) -> Result<u16, GuestFault> {
    Ok(u16::from_le_bytes(mem.read(addr)?))
}

/// `dec word ptr [addr]`.
fn release(cpu: &mut CpuAbi, mem: &mut Guest, addr: u32) -> Result<(), GuestFault> {
    let count = half(mem, addr)?;
    mem.write(addr, count.wrapping_sub(1).to_le_bytes())?;
    keep_carry(cpu, |c| sub_flags(c, count.into(), 1, 16));
    Ok(())
}

/// `inc word ptr [addr]`.
fn retain(cpu: &mut CpuAbi, mem: &mut Guest, addr: u32) -> Result<(), GuestFault> {
    let count = half(mem, addr)?;
    let next = count.wrapping_add(1);
    mem.write(addr, next.to_le_bytes())?;
    keep_carry(cpu, |c| {
        logic_flags(c, next as i16 as u32);
        let adjust = if count & 0xf == 0xf { 0x10 } else { 0 };
        let overflow = if count == 0x7fff { 0x800 } else { 0 };
        c.eflags = (c.eflags & !0x810) | adjust | overflow;
        c.eflags_defined |= 0x810;
    });
    Ok(())
}

/// `0x1c25a0`: allocate the module's word from the map arena and start the
/// parts that use Havok.
fn initialize(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    const ARENA_BASE: u32 = 0x4e6080;
    const ARENA_USED: u32 = 0x4e6084;
    Ok(match pc {
        0x1c25a0 => {
            push(cpu, mem, cpu.ecx)?;
            cpu.eax = mem.u32(ARENA_USED)?;
            cpu.ecx = mem.u32(ARENA_BASE)?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = 4;
            cpu.esi = cpu.eax.wrapping_add(cpu.ecx);
            cpu.eax = add(cpu, cpu.eax, cpu.edi);
            mem.set_u32(ARENA_USED, cpu.eax)?;
            push(cpu, mem, 0x4e608c)?;
            cpu.eax = cpu.esp.wrapping_add(0xc);
            mem.set_u32(cpu.esp.wrapping_add(0xc), cpu.edi)?;
            mem.call(cpu, 0x163ba0, 0x1c25cf)?
        }
        0x1c25cf => {
            mem.set_u32(0x51e9a0, cpu.esi)?;
            mem.set_u32(cpu.esi, 0)?;
            mem.call(cpu, 0x1edbc0, 0x1c25e0)?
        }
        0x1c25e0 => mem.call(cpu, 0x2263c0, 0x1c25e5)?,
        0x1c25e5 => mem.call(cpu, 0x1cec30, 0x1c25ea)?,
        0x1c25ea => mem.call(cpu, 0x146b30, 0x1c25ef)?,
        0x1c25ef => mem.call(cpu, 0x146b80, 0x1c25f4)?,
        _ => {
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            cpu.ecx = pop(cpu, mem)?;
            mem.ret(cpu, 0)?
        }
    })
}

/// `0x1c2600`: release the pages past the pool's mark, clear the component
/// table's header and free its storage.
fn dispose(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    const POOL_END: u32 = 0x479888;
    const COMPONENTS: u32 = 0x51e9b8;
    Ok(match pc {
        0x1c2600 => mem.call(cpu, 0x146de0, 0x1c2605)?,
        0x1c2605 => {
            cpu.eax = mem.u32(POOL_END)?;
            cpu.ecx = mem.u32(cpu.eax.wrapping_sub(4))?;
            push(cpu, mem, 0x8000)?;
            sub_flags(cpu, cpu.eax, cpu.ecx, 32);
            cpu.eax = cpu.eax.wrapping_sub(cpu.ecx);
            push(cpu, mem, 0)?;
            push(cpu, mem, cpu.eax)?;
            mem.call(cpu, 0x3312fa, 0x1c261c)?
        }
        0x1c261c => {
            test(cpu, cpu.eax);
            if cpu.eax == 0 {
                mem.call(cpu, 0x2d1d3e, 0x1c2625)?
            } else {
                return dispose(0x1c2625, cpu, mem);
            }
        }
        0x1c2625 => {
            push(cpu, mem, cpu.esi)?;
            cpu.esi = mem.u32(COMPONENTS)?;
            mem.set_u32(POOL_END, 0)?;
            cpu.edx = mem.u32(cpu.esi.wrapping_add(0x30))?;
            push(cpu, mem, cpu.edi)?;
            cpu.eax = 0;
            logic_flags(cpu, 0);
            test(cpu, cpu.edx);
            cpu.ecx = 0x13;
            cpu.edi = cpu.esi;
            let step = if cpu.eflags & 0x400 != 0 {
                4u32.wrapping_neg()
            } else {
                4
            };
            while cpu.ecx != 0 {
                mem.set_u32(cpu.edi, cpu.eax)?;
                cpu.edi = cpu.edi.wrapping_add(step);
                cpu.ecx -= 1;
            }
            if cpu.edx == 0 {
                return dispose(0x1c2651, cpu, mem);
            }
            cpu.eax = mem.u32(cpu.edx)?;
            push(cpu, mem, cpu.esi)?;
            cpu.ecx = cpu.edx;
            let method = mem.u32(cpu.eax.wrapping_add(4))?;
            mem.call(cpu, method, 0x1c2651)?
        }
        _ => {
            cpu.edi = pop(cpu, mem)?;
            mem.set_u32(COMPONENTS, 0)?;
            cpu.esi = pop(cpu, mem)?;
            TransferAbi::jump(0x226440)
        }
    })
}

/// `0x1c2890`: drop the module's reference to the level shape and level body,
/// destroying whichever nothing else holds.
fn dispose_level_body(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let mut at = pc;
    loop {
        match at {
            0x1c2890 => {
                push(cpu, mem, cpu.ebx)?;
                push(cpu, mem, cpu.esi)?;
                cpu.esi = mem.u32(LEVEL_SHAPE)?;
                cpu.ebx = 0;
                logic_flags(cpu, 0);
                sub_flags(cpu, cpu.esi, cpu.ebx, 32);
                push(cpu, mem, cpu.edi)?;
                if cpu.esi == cpu.ebx {
                    at = 0x1c28cc;
                    continue;
                }
                let count = cpu.esi.wrapping_add(6);
                release(cpu, mem, count)?;
                let left = half(mem, count)?;
                sub_flags(cpu, left.into(), cpu.ebx, 16);
                if left != cpu.ebx as u16 {
                    at = 0x1c28c6;
                    continue;
                }
                push(cpu, mem, cpu.esi)?;
                return Ok(mem.call(cpu, 0x279740, 0x1c28af)?);
            }
            0x1c28af => {
                cpu.esp = add(cpu, cpu.esp, 4);
                test_al(cpu);
                if cpu.eax as u8 != 0 {
                    mem.write(cpu.esi.wrapping_add(6), 1u16.to_le_bytes())?;
                    at = 0x1c28c6;
                    continue;
                }
                cpu.eax = mem.u32(cpu.esi)?;
                push(cpu, mem, 1)?;
                cpu.ecx = cpu.esi;
                let method = mem.u32(cpu.eax)?;
                return Ok(mem.call(cpu, method, 0x1c28c6)?);
            }
            0x1c28c6 => {
                mem.set_u32(LEVEL_SHAPE, cpu.ebx)?;
                at = 0x1c28cc;
            }
            0x1c28cc => {
                cpu.edi = mem.u32(LEVEL_BODY)?;
                let count = cpu.edi.wrapping_add(6);
                release(cpu, mem, count)?;
                let left = half(mem, count)?;
                sub_flags(cpu, left.into(), cpu.ebx, 16);
                cpu.esi = count;
                if left != cpu.ebx as u16 {
                    at = 0x1c2903;
                    continue;
                }
                push(cpu, mem, cpu.edi)?;
                return Ok(mem.call(cpu, 0x279740, 0x1c28e5)?);
            }
            0x1c28e5 => {
                cpu.esp = add(cpu, cpu.esp, 4);
                test_al(cpu);
                if cpu.eax as u8 != 0 {
                    cpu.edi = pop(cpu, mem)?;
                    mem.write(cpu.esi, 1u16.to_le_bytes())?;
                    break;
                }
                cpu.edx = mem.u32(cpu.edi)?;
                push(cpu, mem, 1)?;
                cpu.ecx = cpu.edi;
                let method = mem.u32(cpu.edx)?;
                return Ok(mem.call(cpu, method, 0x1c2903)?);
            }
            _ => {
                cpu.edi = pop(cpu, mem)?;
                break;
            }
        }
    }
    cpu.esi = pop(cpu, mem)?;
    mem.set_u32(LEVEL_BODY, cpu.ebx)?;
    cpu.ebx = pop(cpu, mem)?;
    Ok(mem.ret(cpu, 0)?)
}

/// `0x1c29d0`: take the level body out of the world.
fn remove_level_body(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    Ok(match pc {
        0x1c29d0 => {
            push(cpu, mem, cpu.ecx)?;
            cpu.eax = mem.u32(0x51ecac)?;
            cpu.ecx = mem.u32(LEVEL_BODY)?;
            push(cpu, mem, cpu.eax)?;
            mem.call(cpu, 0x30bd50, 0x1c29e2)?
        }
        0x1c29e2 => {
            cpu.ecx = mem.u32(LEVEL_BODY)?;
            cpu.eax = mem.u32(BODY_COUNT)?;
            push(cpu, mem, cpu.ecx)?;
            cpu.ecx = mem.u32(WORLD)?;
            cpu.edx = cpu.esp.wrapping_add(7);
            push(cpu, mem, cpu.edx)?;
            let count = cpu.eax;
            keep_carry(cpu, |c| sub_flags(c, count, 1, 32));
            cpu.eax = count.wrapping_sub(1);
            mem.set_u32(BODY_COUNT, cpu.eax)?;
            mem.call(cpu, 0x30f800, 0x1c2a04)?
        }
        0x1c2a04 => mem.call(cpu, 0x278f00, 0x1c2a09)?,
        _ => {
            cpu.ecx = pop(cpu, mem)?;
            mem.ret(cpu, 0)?
        }
    })
}

/// `0x1c39c0(entity, activate)`: add a body to the world, making room first
/// when the world is nearly full.
fn add_entity(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let mut at = pc;
    if at == 0x1c39c0 {
        let count = mem.u32(BODY_COUNT)?;
        sub_flags(cpu, count, 0x352, 32);
        push(cpu, mem, cpu.ebx)?;
        cpu.ebx = mem.u32(cpu.esp.wrapping_add(8))?;
        if (count as i32) < 0x352 {
            at = 0x1c39fc;
        } else {
            cpu.edx = mem.u32(cpu.ebx.wrapping_add(0x34))?;
            push(cpu, mem, cpu.esi)?;
            cpu.eax = 0;
            logic_flags(cpu, 0);
            test(cpu, cpu.edx);
            push(cpu, mem, cpu.edi)?;
            let mut found = false;
            if cpu.edx as i32 > 0 {
                cpu.esi = mem.u32(cpu.ebx.wrapping_add(0x30))?;
                cpu.ecx = cpu.esi;
                loop {
                    let key = mem.u32(cpu.ecx)?;
                    sub_flags(cpu, key, 0x2001, 32);
                    if key == 0x2001 {
                        found = true;
                        break;
                    }
                    cpu.eax = inc(cpu, cpu.eax);
                    cpu.ecx = add(cpu, cpu.ecx, 8);
                    sub_flags(cpu, cpu.eax, cpu.edx, 32);
                    if cpu.eax as i32 >= cpu.edx as i32 {
                        break;
                    }
                }
            }
            if found {
                let value = cpu
                    .esi
                    .wrapping_add(cpu.eax.wrapping_mul(8))
                    .wrapping_add(4);
                cpu.eax = mem.u32(value)?;
            } else {
                cpu.eax = 0;
                logic_flags(cpu, 0);
            }
            cpu.edi = cpu.eax;
            return Ok(mem.call(cpu, 0x1c51c0, 0x1c39fa)?);
        }
    }
    if at == 0x1c39fa {
        cpu.edi = pop(cpu, mem)?;
        cpu.esi = pop(cpu, mem)?;
        at = 0x1c39fc;
    }
    Ok(match at {
        0x1c39fc => {
            cpu.edx = mem.u32(BODY_COUNT)?;
            cpu.ecx = mem.u32(WORLD)?;
            cpu.edx = inc(cpu, cpu.edx);
            push(cpu, mem, cpu.ebx)?;
            mem.set_u32(BODY_COUNT, cpu.edx)?;
            mem.call(cpu, 0x30f2d0, 0x1c3a15)?
        }
        0x1c3a15 => {
            let activate = mem.u8(cpu.esp.wrapping_add(0xc))?;
            cpu.eax = (cpu.eax & !0xff) | u32::from(activate);
            test_al(cpu);
            if activate != 0 {
                cpu.eax = mem.u32(cpu.ebx.wrapping_add(0x44))?;
                let kind = mem.u32(cpu.eax.wrapping_add(0x40))?;
                sub_flags(cpu, kind, 1, 32);
                if kind == 1 {
                    cpu.ecx = cpu.ebx;
                    return Ok(mem.call(cpu, 0x30bc90, 0x1c3a2d)?);
                }
            }
            mem.call(cpu, 0x278f00, 0x1c3a32)?
        }
        0x1c3a2d => mem.call(cpu, 0x278f00, 0x1c3a32)?,
        _ => {
            cpu.ebx = pop(cpu, mem)?;
            mem.ret(cpu, 8)?
        }
    })
}

/// `0x1c3b20`, `edi` a level shape: wrap its MOPP code in a shape.
fn build_mopp(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    Ok(match pc {
        0x1c3b20 => {
            cpu.ecx = mem.u32(0x480118)?;
            cpu.eax = mem.u32(cpu.ecx)?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, 0x22)?;
            push(cpu, mem, 0x18)?;
            let allocate = mem.u32(cpu.eax.wrapping_add(0x10))?;
            mem.call(cpu, allocate, 0x1c3b30)?
        }
        0x1c3b30 => {
            cpu.ecx = mem.u32(0x4e0348)?;
            cpu.esi = cpu.eax;
            mem.write(cpu.esi.wrapping_add(4), 0x18u16.to_le_bytes())?;
            cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x1e4))?;
            push(cpu, mem, cpu.edx)?;
            push(cpu, mem, cpu.edi)?;
            cpu.ecx = cpu.esi;
            mem.call(cpu, 0x2df760, 0x1c3b4d)?
        }
        _ => {
            mem.set_u32(cpu.esi, 0x456160)?;
            mem.set_u32(cpu.esi.wrapping_add(0x14), cpu.edi)?;
            retain(cpu, mem, cpu.edi.wrapping_add(6))?;
            mem.set_u32(0x51e9d4, cpu.esi)?;
            cpu.eax = cpu.esi;
            cpu.esi = pop(cpu, mem)?;
            mem.ret(cpu, 0)?
        }
    })
}

/// `0x1c4560(format, ...)`: format a statistics line into a stack buffer.
fn stats_printf(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    Ok(if pc == 0x1c4560 {
        cpu.ecx = mem.u32(cpu.esp.wrapping_add(4))?;
        sub_flags(cpu, cpu.esp, 0x104, 32);
        cpu.esp = cpu.esp.wrapping_sub(0x104);
        cpu.eax = cpu.esp.wrapping_add(0x10c);
        push(cpu, mem, cpu.eax)?;
        push(cpu, mem, cpu.ecx)?;
        cpu.edx = cpu.esp.wrapping_add(8);
        push(cpu, mem, 0xfe)?;
        push(cpu, mem, cpu.edx)?;
        mem.call(cpu, 0x321980, 0x1c4582)?
    } else {
        cpu.esp = add(cpu, cpu.esp, 0x114);
        mem.ret(cpu, 0)?
    })
}

/// `0x1c51c0`, `edi` passed on: evict bodies until the world has room.
fn make_space(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    const LIMIT: u32 = 0x34e;
    if pc == 0x1c51c0 {
        cpu.eax = mem.u32(BODY_COUNT)?;
        push(cpu, mem, cpu.ebx)?;
        push(cpu, mem, cpu.esi)?;
        cpu.ebx &= !0xff;
        logic_flags(cpu, 0);
        cpu.esi = 0;
        logic_flags(cpu, 0);
        sub_flags(cpu, cpu.eax, LIMIT, 32);
        if cpu.eax as i32 <= LIMIT as i32 {
            cpu.esi = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            return Ok(mem.ret(cpu, 0)?);
        }
    } else {
        test_al(cpu);
        if cpu.eax as u8 == 0 {
            sub_flags(cpu, cpu.esi, 2, 32);
            if (cpu.esi as i32) < 2 {
                cpu.esi = inc(cpu, cpu.esi);
            } else {
                let low = cpu.ebx as u8;
                logic_flags(cpu, low as i8 as u32);
                if low == 0 {
                    cpu.ebx = (cpu.ebx & !0xff) | 1;
                    cpu.esi = 0;
                    logic_flags(cpu, 0);
                }
            }
        }
        let count = mem.u32(BODY_COUNT)?;
        sub_flags(cpu, count, LIMIT, 32);
        if count as i32 <= LIMIT as i32 {
            cpu.esi = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            return Ok(mem.ret(cpu, 0)?);
        }
    }
    push(cpu, mem, cpu.edi)?;
    push(cpu, mem, 1)?;
    push(cpu, mem, 0)?;
    cpu.eax = (cpu.eax & !0xff) | (cpu.ebx & 0xff);
    cpu.ecx = cpu.esi;
    Ok(mem.call(cpu, 0x1c4040, 0x1c51e0)?)
}

const PARENT_LOOP: u32 = 0x1c55c0;

/// Return the shape key immediately below the level body. A cyclic
/// parent chain yields with EDI still saved, just like a long valid chain.
fn shape_key(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    const LEVEL_MARKER: u32 = 0xcabc_abb0;
    if pc != PARENT_LOOP {
        cpu.ecx = mem.u32(cpu.edx.wrapping_add(0x0c))?;
        cpu.eax = u32::MAX;
        test(cpu, cpu.ecx);
        if cpu.ecx != 0 {
            push(cpu, mem, cpu.edi)?;
        }
    }
    if cpu.ecx != 0 {
        for i in 1..=256 {
            cpu.edi = mem.u32(cpu.ecx)?;
            let tag = mem.u32(cpu.edi.wrapping_add(8))?;
            sub_flags(cpu, tag, LEVEL_MARKER, 32);
            if tag == LEVEL_MARKER {
                break;
            }
            cpu.edx = cpu.ecx;
            cpu.ecx = mem.u32(cpu.edx.wrapping_add(0x0c))?;
            test(cpu, cpu.ecx);
            if cpu.ecx == 0 {
                break;
            }
            if i == 256 {
                return Ok(TransferAbi::resume(PARENT_LOOP));
            }
        }
        cpu.edi = pop(cpu, mem)?;
    }
    cpu.ecx = mem.u32(cpu.edx.wrapping_add(0x0c))?;
    test(cpu, cpu.ecx);
    if cpu.ecx != 0 {
        cpu.eax = mem.u32(cpu.edx.wrapping_add(4))?;
    }
    Ok(mem.ret(cpu, 0)?)
}

/// `0x1c58f0(value)`, `ecx` a vector: store `(value, 0, 0, 0)`.
fn splat_scalar(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = cpu.esp;
    let value = mem.u32(cpu.ebp.wrapping_add(8))?;
    cpu.xmm[0] = u128::from(value).to_le_bytes();
    cpu.eax = cpu.ecx;
    cpu.esp &= !0xf;
    logic_flags(cpu, cpu.esp);
    if cpu.eax & 0xf != 0 {
        return Err(Trap::Misaligned(0x1c58fd));
    }
    mem.write(cpu.eax, cpu.xmm[0])?;
    cpu.esp = cpu.ebp;
    cpu.ebp = pop(cpu, mem)?;
    Ok(mem.ret(cpu, 4)?)
}

fn execute(
    run: Run,
    pc: u32,
    cpu: &mut CpuAbi,
    ctx: &mut ExecCtx,
) -> Result<TransferAbi, GuestFault> {
    let result = run(pc, cpu, &mut ctx.memory());
    match result {
        Ok(transfer) => Ok(transfer),
        Err(Trap::Memory(fault)) => Err(fault),
        Err(Trap::Misaligned(pc)) => {
            cpu.eip = pc;
            Ok(TransferAbi::fault(ctx.emit(Event::GuestException {
                pc,
                saved_eip: pc,
                exception: GuestException::GeneralProtection,
                backtrace: ctx.backtrace(pc),
            })))
        }
    }
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown physics environment site at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate physics environment site or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, site.len)?) == site.hash,
            "unexpected physics environment bytes at {entry:#x}"
        );
        let run = site.run;
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            execute(run, entry, cpu, ctx)
        });
        if !site.resumes.is_empty() {
            dispatch.implement_resumes(entry, site.resumes, move |cpu, ctx, pc| {
                execute(run, pc, cpu, ctx)
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
