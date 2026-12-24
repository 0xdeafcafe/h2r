//! AI command scripts. The active script keeps separate look, aim and fire
//! orders. Script changes and actor searches cross guest calls, so preserve
//! their stack frames and resume at the instruction following each call.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{finish_simd, fnv64, imul, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, inc_flags, logic_flags, sub_flags};
use runtime::{CpuAbi, Dispatch, ExecCtx, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

mod actors;
mod movement;
#[cfg(test)]
mod tests;

pub(crate) const FEATURE: &str = "host:ai_command_method";
pub(crate) const NAME: &str = "AI command method";

const NONE: u32 = u32::MAX;
const ACTORS: u32 = 0x4f55f0;
const SCENARIO: u32 = 0x4e0350;
const THREADS: u32 = 0x502404;
const SCRIPTS: u32 = 0x502408;
const ACTOR: u32 = 0x50240c;
const CURRENT: u32 = 0x502410;
const MODES: u32 = 0x46fca8;

const NEW: u32 = 0x272d90;
const NEXT: u32 = 0x272e20;
const QUEUE: u32 = 0x258040;
const STACK: u32 = 0x257fa0;
const ATTACH: u32 = 0x257ed0;
const JOINT: u32 = 0x2580c0;
const TRANSFER: u32 = 0x258230;
const SWITCH: u32 = 0x258340;
const RESOLVE: u32 = 0x210850;
const GO_TO: u32 = 0x276990;
const RESET: u32 = 0x259e70;
const PLAYER: u32 = 0x276dd0;

type Exit = Result<TransferAbi, GuestFault>;
type Method = fn(u32, &mut CpuAbi, &mut Guest) -> Exit;
struct Site {
    entry: u32,
    len: usize,
    hash: u64,
    run: Method,
    resumes: &'static [u32],
    calls: &'static [u32],
}

const fn site(
    entry: u32,
    len: usize,
    hash: u64,
    run: Method,
    resumes: &'static [u32],
    calls: &'static [u32],
) -> Site {
    Site {
        entry,
        len,
        hash,
        run,
        resumes,
        calls,
    }
}

// Hash the entire body including padding between basic blocks.
#[rustfmt::skip]
static SITES: &[Site] = &[
    site(0x276440, 53, 0x9317ef7a64b47d14, actors::queue, &[0x27644d, 0x276452, 0x276463, 0x27646c], &[NEW, NEXT, QUEUE]),
    site(0x276480, 57, 0x3ed9fa52a1d1669f, actors::stack, &[0x27648d, 0x276492, 0x2764a6, 0x2764af], &[NEW, NEXT, STACK]),
    site(0x2764c0, 54, 0x0c637b2036b13893, actors::attach, &[0x2764cd, 0x2764d2, 0x2764e4, 0x2764ed], &[NEW, NEXT, ATTACH]),
    site(0x276500, 92, 0x5d6ca755756399db, actors::joint, &[0x27650d, 0x276512, 0x276527, 0x27652c, 0x27654c], &[NEW, NEXT, JOINT]),
    site(0x276560, 118, 0xfcdce228a5a53466, actors::joint, &[0x27656d, 0x276572, 0x276587, 0x27658c, 0x2765a1, 0x2765a6, 0x2765c6], &[NEW, NEXT, JOINT]),
    site(0x276860, 102, 0x97acd9af2b43b763, actors::transfer, &[0x27689a, 0x27689f, 0x2768bf], &[NEW, NEXT, TRANSFER]),
    site(0x2768d0, 178, 0x1353ad6f7977c073, actors::switch, &[0x276960, 0x27697f], &[SWITCH]),
    site(0x276990, 56, 0xdb3490b8403666d9, movement::go_to, &[], &[]),
    site(0x2769d0, 367, 0x940841b85f74b599, movement::nearest, &[0x276a70, 0x276ab3, 0x276b37], &[RESOLVE, GO_TO]),
    site(0x276b40, 188, 0x73b29c9137d3e439, movement::approach, &[0x276b6f], &[RESET]),
    site(0x276c00, 180, 0x6285cdf7e129711e, movement::approach, &[], &[]),
    site(0x276cc0, 132, 0x25160735e71279da, movement::approach, &[0x276ce9], &[RESET]),
    site(0x276d50, 122, 0x223f27ca9cad1776, movement::approach, &[], &[]),
    site(0x276f80, 78, 0x5bd17584f0ebb518, aim, &[], &[]),
    site(0x276fd0, 132, 0x94a0b60a8075064e, aim_player, &[0x27700b], &[PLAYER]),
    site(0x277060, 82, 0x25ddf2d7dc8efee4, aim, &[], &[]),
    site(0x2770c0, 90, 0x3b4d5ee4a2d25ca7, look_player, &[0x2770fa], &[PLAYER]),
    site(0x2771d0, 64, 0x9491c0e033693136, shoot, &[], &[]),
    site(0x277210, 62, 0xa6a7ab666a5006d3, shoot, &[], &[]),
    site(0x2775d0, 69, 0x8b7eaf60f85c6e86, movement::mode, &[], &[]),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

pub(crate) fn targets() -> impl Iterator<Item = u32> {
    SITES.iter().flat_map(|s| s.calls.iter().copied())
}

fn execute(run: Method, pc: u32, cpu: &mut CpuAbi, ctx: &mut ExecCtx) -> Exit {
    let transfer = run(pc, cpu, &mut ctx.memory())?;
    Ok(finish_simd(cpu, ctx, transfer))
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown AI command method at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate AI command method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, site.len)?) == site.hash,
            "unexpected AI command method at {entry:#x}"
        );
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            execute(site.run, entry, cpu, ctx)
        });
        if !site.resumes.is_empty() {
            dispatch.implement_resumes(entry, site.resumes, move |cpu, ctx, pc| {
                execute(site.run, pc, cpu, ctx)
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

fn at(base: u32, offset: u32) -> u32 {
    base.wrapping_add(offset)
}
fn add(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(c, a, b);
    at(a, b)
}
fn reserve(c: &mut CpuAbi, n: u32) {
    sub_flags(c, c.esp, n, 32);
    c.esp = c.esp.wrapping_sub(n);
}
fn low(reg: &mut u32, byte: u8) {
    *reg = (*reg & !0xff) | u32::from(byte);
}
fn test_byte(c: &mut CpuAbi, v: u32) -> bool {
    logic_flags(c, v as i8 as u32);
    v as u8 != 0
}
fn missing(c: &mut CpuAbi, v: u32) -> bool {
    sub_flags(c, v, NONE, 32);
    v == NONE
}
fn records(m: &Guest, pool: u32) -> Result<u32, GuestFault> {
    m.u32(at(pool, 0x44))
}
fn script_offset(c: &mut CpuAbi, index: u32) -> u32 {
    imul(c, index & 0xffff, 0xd4)
}
fn aim_at(m: &mut Guest, script: u32, kind: u16, target: u32) -> Result<(), GuestFault> {
    m.set_u16(at(script, 0x54), kind)?;
    m.set_u32(at(script, 0x58), target)
}
fn look_at(m: &mut Guest, script: u32, kind: u16, target: u32) -> Result<(), GuestFault> {
    m.set_u16(at(script, 0x48), kind)?;
    m.set_u32(at(script, 0x4c), target)
}

fn aim(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Exit {
    let kind = if pc == 0x276f80 { 2 } else { 1 };
    c.ecx = m.u32(CURRENT)?;
    if !missing(c, c.ecx) {
        c.ecx = script_offset(c, c.ecx);
        push(c, m, c.esi)?;
        c.esi = m.u32(SCRIPTS)?;
        c.eax = records(m, c.esi)?;
        c.eax = add(c, c.eax, c.ecx);
        let enabled = test_byte(c, c.edx);
        m.set_u8(at(c.eax, 0x52), c.edx as u8)?;
        if enabled {
            if kind == 1 {
                m.set_u8(at(c.eax, 0x46), 0)?;
            }
            aim_at(m, c.eax, kind, c.edi)?;
            m.set_u8(at(c.eax, 0x51), 0)?;
        }
        c.eax = records(m, c.esi)?;
        c.eax = add(c, c.eax, c.ecx);
        test_byte(c, c.edx);
        m.set_u8(at(c.eax, 0x46), c.edx as u8)?;
        c.esi = pop(c, m)?;
        if enabled {
            look_at(m, c.eax, kind, c.edi)?;
        }
    }
    m.ret(c, 0)
}

fn aim_player(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Exit {
    if pc == 0x276fd0 {
        push(c, m, c.edi)?;
        c.edi = m.u32(CURRENT)?;
        if !missing(c, c.edi) {
            c.eax = m.u32(ACTOR)?;
            if !missing(c, c.eax) {
                c.edi = script_offset(c, c.edi);
                push(c, m, c.ebx)?;
                push(c, m, c.ebp)?;
                c.ebp = m.u32(SCRIPTS)?;
                push(c, m, c.esi)?;
                c.esi = records(m, c.ebp)?;
                low(&mut c.ebx, 0);
                c.esi = add(c, c.esi, c.edi);
                sub_flags(c, c.ecx, 0, 8);
                if c.ecx as u8 != 0 {
                    return m.call(c, PLAYER, 0x27700b);
                }
                m.set_u8(at(c.esi, 0x52), 0)?;
                c.ecx = records(m, c.ebp)?;
                c.esi = pop(c, m)?;
                c.ebp = pop(c, m)?;
                m.set_u8(at(at(c.edi, c.ecx), 0x46), 0)?;
                c.ebx = pop(c, m)?;
            }
        }
    } else {
        if missing(c, c.eax) {
            m.set_u8(at(c.esi, 0x52), c.ebx as u8)?;
            c.eax = records(m, c.ebp)?;
            c.esi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            m.set_u8(at(at(c.edi, c.eax), 0x46), c.ebx as u8)?;
        } else {
            c.edx = 1;
            m.set_u8(at(c.esi, 0x52), 1)?;
            aim_at(m, c.esi, 1, c.eax)?;
            c.ecx = records(m, c.ebp)?;
            c.ecx = add(c, c.ecx, c.edi);
            m.set_u8(at(c.ecx, 0x46), 1)?;
            look_at(m, c.ecx, 1, c.eax)?;
            m.set_u8(at(c.esi, 0x51), c.ebx as u8)?;
            c.esi = pop(c, m)?;
            c.ebp = pop(c, m)?;
        }
        c.ebx = pop(c, m)?;
    }
    c.edi = pop(c, m)?;
    m.ret(c, 0)
}

fn look_player(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Exit {
    if pc == 0x2770c0 {
        c.ecx = m.u32(CURRENT)?;
        if missing(c, c.ecx) {
            return m.ret(c, 4);
        }
        c.eax = m.u32(ACTOR)?;
        if missing(c, c.eax) {
            return m.ret(c, 4);
        }
        c.edx = m.u32(SCRIPTS)?;
        c.ecx = script_offset(c, c.ecx);
        push(c, m, c.esi)?;
        c.ecx = add(c, c.ecx, records(m, c.edx)?);
        c.esi = c.ecx;
        low(&mut c.ecx, m.u8(at(c.esp, 8))?);
        if test_byte(c, c.ecx) {
            return m.call(c, PLAYER, 0x2770fa);
        }
    }
    if pc == 0x2770fa && !missing(c, c.eax) {
        c.ecx = 1;
        m.set_u8(at(c.esi, 0x46), 1)?;
        look_at(m, c.esi, 1, c.eax)?;
    } else {
        m.set_u8(at(c.esi, 0x46), 0)?;
    }
    c.esi = pop(c, m)?;
    m.ret(c, 4)
}

fn shoot(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.eax = m.u32(CURRENT)?;
    if !missing(c, c.eax) {
        c.eax = script_offset(c, c.eax);
        push(c, m, c.esi)?;
        c.esi = m.u32(SCRIPTS)?;
        c.eax = add(c, c.eax, records(m, c.esi)?);
        let enabled = test_byte(c, c.ecx);
        m.set_u8(at(c.eax, 0x45), c.ecx as u8)?;
        c.esi = pop(c, m)?;
        if enabled && !missing(c, c.edx) {
            let kind = if pc == 0x2771d0 {
                c.ecx = 1;
                1
            } else {
                2
            };
            m.set_u8(at(c.eax, 0x52), 1)?;
            aim_at(m, c.eax, kind, c.edx)?;
            m.set_u8(at(c.eax, 0x46), 0)?;
        }
    }
    m.ret(c, 0)
}
