//! AI script actions on squads, actors and unit lists. Each iterator lives in
//! the original stack frame, so state remains observable at every callee.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{fnv64, imul, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, logic_flags, sub_flags};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

mod actors;
mod objects;
mod squads;
#[cfg(test)]
mod tests;

pub(crate) const FEATURE: &str = "host:ai_script_state_method";
pub(crate) const NAME: &str = "AI script state method";

const NONE: u32 = u32::MAX;
const ACTORS: u32 = 0x4f55f0;
const SCENARIO: u32 = 0x4e0350;
const SQUADS: u32 = 0x51e9d8;
const OBJECTS: u32 = 0x4e0300;
const AI: u32 = 0x4f55d0;
const ACTOR_OF: u32 = 0x272b70;
const ACTOR_NEW: u32 = 0x272d90;
const ACTOR_NEXT: u32 = 0x272e20;
const GROUP_NEW: u32 = 0x204db0;
const GROUP_NEXT: u32 = 0x204e10;
const SQUAD_NEW: u32 = 0x272d50;
const PLACE_SQUAD: u32 = 0x201520;
const LIST_NEXT: u32 = 0x1dee80;
const LISTS: u32 = 0x4f55d8;
const LINKS: u32 = 0x4f55d4;
const ACTION: u32 = 0xe6900;
const BSP: u32 = 0x4686c4;
const SWARMS: u32 = 0x5044c8;
const SCRIPT_ACTOR: u32 = 0x46fc80;
const DISPOSABLES: u32 = 0x502420;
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
    site(0x272d50, 53, 0x963e956b55467735, squads::iterator, &[], &[0x204db0]),
    site(0x273040, 121, 0x36fb309b27b68bd8, objects::attach, &[0x2730b1], &[0x1e0160, 0x201df0]),
    site(0x2730c0, 143, 0x24b8f3e60642489a, objects::attach_list, &[0x2730f2, 0x273107], &[0x1dee80, 0x273040]),
    site(0x273150, 174, 0xb788ff262cb477c9, objects::detach_list, &[0x27317d, 0x27318e, 0x2731b6], &[0x1dee80, 0x1e1a00]),
    site(0x273200, 219, 0xfdd7513c4555bcf2, actors::cannot_die, &[0x27320d, 0x273212, 0x273252, 0x273280], &[0x272d90, 0x272e20]),
    site(0x273480, 307, 0x5ed947c0ae78cd08, squads::place, &[0x273506, 0x273530, 0x273583, 0x27359c], &[0x201520, 0x204db0, 0x204e10]),
    site(0x2735c0, 165, 0xe88840d7b03b1380, squads::place_in_vehicle, &[0x2735f5, 0x27362c, 0x273645, 0x273651], &[0x272d50, 0x204e10, 0x201520, 0x204010]),
    site(0x273670, 72, 0xf5eccbbfd0816ce7, actors::kill, &[0x273682, 0x273687, 0x2736a5, 0x2736ae], &[0x272d90, 0x272e20, 0x1e2a00]),
    site(0x2738a0, 87, 0xef1f23efe44f3d7d, actors::disposable, &[0x2738b2, 0x2738b7, 0x2738ed], &[0x272d90, 0x272e20]),
    site(0x273900, 196, 0x5d64be1d19e5ad81, squads::deaf, &[0x273929, 0x273986], &[0x204db0, 0x204e10]),
    site(0x2739d0, 228, 0xf0309b77656b4a33, squads::blind, &[0x2739fb, 0x273a3b, 0x273a7b], &[0x272d50, 0x204e10, 0x272b70]),
    site(0x273eb0, 63, 0x848e23612e393fab, actors::active_camo, &[0x273ec2, 0x273ec7, 0x273eda, 0x273ee3], &[0x272d90, 0x272e20, 0x1e32e0]),
    site(0x273ef0, 56, 0x2b09ae9eef3e3552, actors::suppress, &[0x273efd, 0x273f02, 0x273f1f], &[0x272d90, 0x272e20]),
    site(0x274da0, 206, 0x085d2d8cc5a25bee, actors::exit_vehicle, &[0x274dad, 0x274db2, 0x274e0e, 0x274e54, 0x274e5d], &[0x272d90, 0x272e20, 0x211830, 0x0e6900]),
    site(0x274e70, 192, 0x53db4fe6914a5d1f, actors::braindead, &[0x274e86, 0x274e8b, 0x274eea, 0x274ef8, 0x274f20], &[0x272d90, 0x272e20, 0x290040, 0x1e31b0]),
    site(0x275160, 264, 0x354b6195906b1e78, objects::target_preference, &[0x27518e, 0x2751b0], &[0x1dee80]),
    site(0x275270, 264, 0xc6ee34f3c31fa255, objects::target_preference, &[0x27529e, 0x2752c0], &[0x1dee80]),
    site(0x275a50, 127, 0x92da0055c8a66ee0, squads::force_active, &[0x275a72, 0x275aa7], &[0x272d50, 0x204e10]),
    site(0x275ad0, 77, 0xdb4f24c51681780b, actors::force_unit, &[], &[]),
    site(0x275b20, 61, 0x361ddc4f1592f738, actors::berserk, &[0x275b32, 0x275b37, 0x275b4b, 0x275b54], &[0x272d90, 0x272e20, 0x1e4650]),
    site(0x275cb0, 91, 0xdc0911dea812faec, squads::set_orders, &[0x275cf9, 0x275d09], &[0x202e90, 0x203120]),
    site(0x275d10, 92, 0xf1a3e25929e68431, squads::trigger, &[0x275d21, 0x275d47, 0x275d60], &[0x291790, 0x290e20]),
    site(0x276380, 105, 0x0c11d22dea4391db, actors::wall_lean, &[0x27638b, 0x2763dc], &[0x272b70, 0x0e6900]),
    site(0x2763f0, 67, 0x0d8d7d9c19822e44, squads::flock, &[0x2763fb], &[0x295860, 0x2930c0]),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    SITES.iter().flat_map(|s| s.calls.iter().copied())
}
pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown AI script state method at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate AI script state method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, site.len)?) == site.hash,
            "unexpected AI script state method at {entry:#x}"
        );
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            (site.run)(entry, cpu, &mut ctx.memory())
        });
        if !site.resumes.is_empty() {
            dispatch.implement_resumes(entry, site.resumes, move |cpu, ctx, pc| {
                (site.run)(pc, cpu, &mut ctx.memory())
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

fn word(reg: &mut u32, v: u16) {
    *reg = (*reg & 0xffff0000) | u32::from(v);
}
fn test(c: &mut CpuAbi, v: u32) -> bool {
    logic_flags(c, v);
    v != 0
}
fn release(c: &mut CpuAbi, m: &Guest, n: u32, args: u32) -> Exit {
    c.esp = add(c, c.esp, n);
    m.ret(c, args)
}
fn triple(index: u32) -> u32 {
    (index & 0xffff) * 3
}
fn object(m: &Guest, base: u32, index3: u32) -> Result<u32, GuestFault> {
    m.u32(at(base, index3 * 4 + 8))
}
fn actor(c: &mut CpuAbi, id: u32) -> u32 {
    imul(c, id & 0xffff, 0x888)
}
fn toggle(
    c: &mut CpuAbi,
    m: &mut Guest,
    address: u32,
    mask: u8,
    enable: bool,
) -> Result<(), GuestFault> {
    let value = m.u8(address)?;
    let result = if enable { value | mask } else { value & !mask };
    m.set_u8(address, result)?;
    test_byte(c, result.into());
    Ok(())
}
