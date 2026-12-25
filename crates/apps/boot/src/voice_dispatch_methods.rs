//! The XHV engine's short dispatch methods: the forwards to a talker's
//! processing mode, the stdcall wrappers over them, and the engine's mode
//! shutdown, device notification and local talker removal. Each runs natively
//! with retail's registers, flags, stack bytes, faults and calls.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{fnv32, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, inc_flags, logic_flags, sub_flags};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

#[cfg(test)]
mod tests;

pub(crate) const FEATURE: &str = "host:voice_dispatch";
pub(crate) const NAME: &str = "Voice dispatch";

type Out = Result<TransferAbi, GuestFault>;
type Body = fn(&mut CpuAbi, &mut Guest, u32) -> Out;

/// `E_FAIL`: the talker has no processing mode.
const E_FAIL: u32 = 0x8000_4005;
const DF: u32 = 0x400;

struct Port {
    entry: u32,
    len: usize,
    hash: u32,
    resumes: &'static [u32],
    calls: &'static [u32],
    run: Body,
}

const fn port(
    entry: u32,
    len: usize,
    hash: u32,
    resumes: &'static [u32],
    calls: &'static [u32],
    run: Body,
) -> Port {
    Port {
        entry,
        len,
        hash,
        resumes,
        calls,
        run,
    }
}

#[rustfmt::skip]
static PORTS: &[Port] = &[
    port(0x33_28ee, 44, 0xbb49_6c9c, &[0x33_290e], &[], register_remote),
    port(0x33_291a, 44, 0xbb14_b7b8, &[0x33_293a], &[], unregister_remote),
    port(0x33_296a, 52, 0x8405_5c62, &[0x33_2992], &[], submit_packet),
    port(0x33_299e, 38, 0x1927_ae0c, &[0x33_29bf], &[], is_talking),
    port(0x33_29c4, 52, 0x8b65_9472, &[0x33_29ec], &[], set_mixbins),
    port(0x33_29f8, 52, 0x1363_153e, &[0x33_2a20], &[], set_priority),
    port(0x33_2a4c, 83, 0x78db_454f, &[0x33_2a78, 0x33_2a88], &[], shutdown_modes),
    port(0x33_2c3c, 48, 0x4995_ddc9, &[0x33_2c60], &[0x33_54fe], notify_devices),
    port(0x33_2c6c, 48, 0x7638_b509, &[0x33_2c85, 0x33_2c8c], &[0x33_4b8b, 0x33_52e2], disable_local),
    port(0x33_2db7, 28, 0x0ccf_48b7, &[0x33_2dce], &[0x33_28ee], register_wrapper),
    port(0x33_2dd3, 28, 0x95a2_3d47, &[0x33_2dea], &[0x33_291a], unregister_wrapper),
    port(0x33_2df4, 36, 0xff52_295c, &[0x33_2e13], &[0x33_296a], submit_wrapper),
    port(0x33_2e18, 28, 0x34fd_976a, &[0x33_2e2f], &[0x33_299e], talking_wrapper),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    PORTS.iter().map(|port| port.entry)
}

/// The callees the lift must keep.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    PORTS.iter().flat_map(|port| port.calls.iter().copied())
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|root| root.feature == FEATURE) {
        let entry = root.entry;
        let port = PORTS
            .iter()
            .find(|port| port.entry == entry)
            .ok_or_else(|| anyhow::anyhow!("unknown voice dispatch method at {entry:#x}"))?;
        ensure!(
            dispatch.override_name(entry).is_none()
                && !port.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate voice dispatch method at {entry:#x}"
        );
        ensure!(
            fnv32(x.bytes_at(entry, port.len)?) == port.hash,
            "unexpected voice dispatch method at {entry:#x}"
        );
        let run = port.run;
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            run(cpu, &mut ctx.memory(), entry)
        });
        if !port.resumes.is_empty() {
            dispatch.implement_resumes(entry, port.resumes, move |cpu, ctx, pc| {
                run(cpu, &mut ctx.memory(), pc)
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

/// `[esp + offset]`.
fn stack(c: &CpuAbi, m: &Guest, offset: u32) -> Result<u32, GuestFault> {
    m.u32(c.esp.wrapping_add(offset))
}

/// `push dword ptr [esp + offset]`.
fn push_stack(c: &mut CpuAbi, m: &mut Guest, offset: u32) -> Result<(), GuestFault> {
    let value = stack(c, m, offset)?;
    push(c, m, value)
}

fn compare(c: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(c, a, b, 32);
}

fn zero(c: &mut CpuAbi) -> u32 {
    logic_flags(c, 0);
    0
}

fn sub_esp(c: &mut CpuAbi, bytes: u32) {
    sub_flags(c, c.esp, bytes, 32);
    c.esp = c.esp.wrapping_sub(bytes);
}

/// `inc` or `dec`: both keep CF.
fn count(c: &mut CpuAbi, value: u32, up: bool) -> u32 {
    if up {
        inc_flags(c, value);
        value.wrapping_add(1)
    } else {
        let (carry, defined) = (c.eflags & 1, c.eflags_defined & 1);
        sub_flags(c, value, 1, 32);
        c.eflags = c.eflags & !1 | carry;
        c.eflags_defined = c.eflags_defined & !1 | defined;
        value.wrapping_sub(1)
    }
}

/// The three `movsd` that copy an XUID, in the direction DF picks.
fn copy_xuid(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    let step = if c.eflags & DF == 0 {
        4
    } else {
        4_u32.wrapping_neg()
    };
    for _ in 0..3 {
        let value = m.u32(c.esi)?;
        m.set_u32(c.edi, value)?;
        c.esi = c.esi.wrapping_add(step);
        c.edi = c.edi.wrapping_add(step);
    }
    Ok(())
}

fn epilogue(c: &mut CpuAbi, m: &mut Guest, bytes: u32) -> Out {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    m.ret(c, bytes)
}

/// What a forward to the talker's processing mode does after the XUID.
struct Forward {
    /// The mode method's vtable slot.
    slot: u32,
    resume: u32,
    /// The arguments after the XUID.
    extra: u32,
}

/// The mode pointer is at `talker + 0x48`, held in `EAX` here.
fn forward(c: &mut CpuAbi, m: &mut Guest, pc: u32, f: Forward) -> Out {
    let ret = 0x10 + 4 * f.extra;
    if pc == f.resume {
        return epilogue(c, m, ret);
    }
    c.eax = stack(c, m, 4)?;
    let mode = m.u32(c.eax.wrapping_add(0x48))?;
    compare(c, mode, 0);
    push(c, m, c.esi)?;
    push(c, m, c.edi)?;
    if mode == 0 {
        c.eax = E_FAIL;
        return epilogue(c, m, ret);
    }
    if f.extra != 0 {
        push_stack(c, m, 0x20)?;
        c.ecx = m.u32(c.eax.wrapping_add(0x48))?;
        push_stack(c, m, 0x20)?;
    } else {
        c.ecx = m.u32(c.eax.wrapping_add(0x48))?;
    }
    c.eax = m.u32(c.ecx)?;
    sub_esp(c, 0xc);
    c.edi = c.esp;
    c.esi = c.esp.wrapping_add(0x1c + 4 * f.extra);
    copy_xuid(c, m)?;
    let target = m.u32(c.eax.wrapping_add(f.slot))?;
    m.call(c, target, f.resume)
}

fn register_remote(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    let f = Forward {
        slot: 0x1c,
        resume: 0x33_290e,
        extra: 0,
    };
    forward(c, m, pc, f)
}

fn unregister_remote(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    let f = Forward {
        slot: 0x20,
        resume: 0x33_293a,
        extra: 0,
    };
    forward(c, m, pc, f)
}

fn submit_packet(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    let f = Forward {
        slot: 0x3c,
        resume: 0x33_2992,
        extra: 2,
    };
    forward(c, m, pc, f)
}

fn set_mixbins(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    let f = Forward {
        slot: 0x4c,
        resume: 0x33_29ec,
        extra: 2,
    };
    forward(c, m, pc, f)
}

fn set_priority(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    let f = Forward {
        slot: 0x58,
        resume: 0x33_2a20,
        extra: 2,
    };
    forward(c, m, pc, f)
}

fn is_talking(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc != 0x33_29bf {
        c.ecx = stack(c, m, 4)?;
        c.eax = zero(c);
        let mode = m.u32(c.ecx.wrapping_add(0x48))?;
        compare(c, mode, 0);
        push(c, m, c.esi)?;
        push(c, m, c.edi)?;
        if mode != 0 {
            c.ecx = m.u32(c.ecx.wrapping_add(0x48))?;
            c.eax = m.u32(c.ecx)?;
            sub_esp(c, 0xc);
            c.edi = c.esp;
            c.esi = c.esp.wrapping_add(0x1c);
            copy_xuid(c, m)?;
            let target = m.u32(c.eax.wrapping_add(0x48))?;
            return m.call(c, target, 0x33_29bf);
        }
    }
    epilogue(c, m, 0x10)
}

/// Release every talker of the five processing modes, then each mode.
fn shutdown_modes(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    let mut talkers = match pc {
        0x33_2a4c => {
            push(c, m, c.ecx)?;
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            push(c, m, c.esi)?;
            c.esi = c.ecx;
            push(c, m, c.edi)?;
            m.set_u32(c.esp.wrapping_add(0x10), 4)?;
            c.edi = c.esi.wrapping_add(0x50);
            c.ebp = zero(c);
            None
        }
        0x33_2a78 => {
            c.ebx = count(c, c.ebx, true);
            add_flags(c, c.ebp, 0x7c);
            c.ebp = c.ebp.wrapping_add(0x7c);
            let total = m.u32(c.esi.wrapping_add(8))?;
            compare(c, c.ebx, total);
            Some(c.ebx < total)
        }
        _ => {
            if !next_mode(c, m)? {
                return leave(c, m);
            }
            None
        }
    };
    loop {
        let more = match talkers.take() {
            Some(more) => more,
            None => {
                let mode = m.u32(c.edi)?;
                compare(c, mode, c.ebp);
                if mode == c.ebp {
                    if !next_mode(c, m)? {
                        return leave(c, m);
                    }
                    continue;
                }
                c.ebx = zero(c);
                let total = m.u32(c.esi.wrapping_add(8))?;
                compare(c, total, c.ebp);
                total > c.ebp
            }
        };
        if more {
            c.edx = m.u32(c.esi.wrapping_add(0x38))?;
            c.ecx = m.u32(c.edi)?;
            c.eax = m.u32(c.ecx)?;
            add_flags(c, c.edx, c.ebp);
            c.edx = c.edx.wrapping_add(c.ebp);
            push(c, m, c.edx)?;
            let target = m.u32(c.eax.wrapping_add(0xc))?;
            return m.call(c, target, 0x33_2a78);
        }
        c.ecx = m.u32(c.edi)?;
        c.eax = m.u32(c.ecx)?;
        let target = m.u32(c.eax.wrapping_add(8))?;
        return m.call(c, target, 0x33_2a88);
    }
}

/// `0x332a88`: step down to the next mode, unless that was the last.
fn next_mode(c: &mut CpuAbi, m: &mut Guest) -> Result<bool, GuestFault> {
    c.ebp = zero(c);
    let left = stack(c, m, 0x10)?;
    compare(c, left, c.ebp);
    if left == c.ebp {
        return Ok(false);
    }
    let left = stack(c, m, 0x10)?;
    m.set_u32(c.esp.wrapping_add(0x10), left.wrapping_sub(1))?;
    count(c, left, false);
    sub_flags(c, c.edi, 4, 32);
    c.edi = c.edi.wrapping_sub(4);
    Ok(true)
}

fn leave(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.ecx = pop(c, m)?;
    m.ret(c, 0)
}

/// Tell each of the four local talkers' objects about the device change.
fn notify_devices(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x33_2c3c {
        push(c, m, c.edi)?;
        c.edi = c.ecx;
        let first = m.u32(c.edi)?;
        compare(c, first, 0);
        if first == 0 {
            c.eax = E_FAIL;
            c.edi = pop(c, m)?;
            return m.ret(c, 0);
        }
        push(c, m, c.ebx)?;
        push(c, m, c.esi)?;
        push(c, m, 4)?;
        c.esi = c.edi.wrapping_add(0x28);
        c.ebx = pop(c, m)?;
    }
    let mut called = pc != 0x33_2c3c;
    loop {
        if !called {
            c.ecx = m.u32(c.esi)?;
            logic_flags(c, c.ecx);
            if c.ecx != 0 {
                let argument = m.u32(c.edi)?;
                push(c, m, argument)?;
                return m.call(c, 0x33_54fe, 0x33_2c60);
            }
        }
        called = false;
        add_flags(c, c.esi, 4);
        c.esi = c.esi.wrapping_add(4);
        c.ebx = count(c, c.ebx, false);
        if c.ebx == 0 {
            break;
        }
    }
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.eax = zero(c);
    c.edi = pop(c, m)?;
    m.ret(c, 0)
}

fn disable_local(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x33_2c6c => {
            c.eax = stack(c, m, 4)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            let argument = m.u32(0x0041_7370)?;
            push(c, m, argument)?;
            c.edi = c.ecx;
            c.esi = c.edi.wrapping_add(c.eax.wrapping_mul(4)).wrapping_add(0x28);
            c.ecx = m.u32(c.esi)?;
            m.call(c, 0x33_4b8b, 0x33_2c85)
        }
        0x33_2c85 => {
            c.ecx = m.u32(c.esi)?;
            m.call(c, 0x33_52e2, 0x33_2c8c)
        }
        _ => {
            c.eax = m.u32(c.esi)?;
            m.u32(c.eax)?;
            m.set_u32(c.eax, u32::MAX)?;
            logic_flags(c, u32::MAX);
            m.u32(c.esi)?;
            m.set_u32(c.esi, 0)?;
            logic_flags(c, 0);
            let at = c.edi.wrapping_add(0x3c);
            let value = m.u32(at)?;
            m.set_u32(at, value.wrapping_sub(1))?;
            count(c, value, false);
            epilogue(c, m, 4)
        }
    }
}

/// The stdcall wrappers that pass the XUID on by value.
fn wrapper(c: &mut CpuAbi, m: &mut Guest, pc: u32, target: u32, resume: u32) -> Out {
    if pc == resume {
        return epilogue(c, m, 0x10);
    }
    push(c, m, c.esi)?;
    push(c, m, c.edi)?;
    sub_esp(c, 0xc);
    c.edi = c.esp;
    push_stack(c, m, 0x18)?;
    c.esi = c.esp.wrapping_add(0x20);
    copy_xuid(c, m)?;
    m.call(c, target, resume)
}

fn register_wrapper(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    wrapper(c, m, pc, 0x33_28ee, 0x33_2dce)
}

fn unregister_wrapper(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    wrapper(c, m, pc, 0x33_291a, 0x33_2dea)
}

fn talking_wrapper(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    wrapper(c, m, pc, 0x33_299e, 0x33_2e2f)
}

fn submit_wrapper(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x33_2e13 {
        return epilogue(c, m, 0x18);
    }
    push(c, m, c.esi)?;
    push(c, m, c.edi)?;
    push_stack(c, m, 0x20)?;
    c.esi = c.esp.wrapping_add(0x14);
    push_stack(c, m, 0x20)?;
    sub_esp(c, 0xc);
    c.edi = c.esp;
    push_stack(c, m, 0x20)?;
    copy_xuid(c, m)?;
    m.call(c, 0x33_296a, 0x33_2e13)
}
