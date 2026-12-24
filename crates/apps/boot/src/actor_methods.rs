//! The actor functions with no port elsewhere: spawning the character a dead
//! object leaves behind. It leaves retail's registers and stack writes, and
//! the status flags as they stand at every call and return.
//! See docs/recompiler/emit/lift-pruning.md.

use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, logic_flags, sub_flags};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

use crate::callback_abi::{fnv64, pop, push};

pub(crate) const FEATURE: &str = "host:actor_method";
pub(crate) const NAME: &str = "Actor method";

// Globals. The pools keep their records at `+0x44`.
const OBJECTS: u32 = 0x4e_0300;
const ACTORS: u32 = 0x4f_55f0;
const GAME_TIME: u32 = 0x51_0c54;

const ACTOR: u32 = 0x888;
const NONE: u32 = u32::MAX;

const SPAWN_DEATH_CHARACTER: u32 = 0x1e_0fe0;
const LEN: usize = 365;
/// FNV-1a of the retail body.
const HASH: u64 = 0xedd8_7fcf_abfc_a3e2;

// Retail functions it calls.
const INIT_LOCATION: u32 = 0x20_0e60;
const ACTOR_PLACE: u32 = 0x1e_0850;
const ACTOR_SET_ACTIVE: u32 = 0x1e_11b0;
const HAS_WEAPON_DROP: u32 = 0x0e_58e0;
const WEAPON_POINT: u32 = 0x10_9e00;
const POINT_UNIT: u32 = 0x29_01e0;

// The offsets after those calls, in order.
const LOCATED: u32 = 0x1e_101f;
const PLACED: u32 = 0x1e_10a4;
const ACTIVATED: u32 = 0x1e_10ed;
const CHECKED: u32 = 0x1e_1120;
const FOUND: u32 = 0x1e_1131;
const POINTED: u32 = 0x1e_1141;
const RESUMES: [u32; 6] = [LOCATED, PLACED, ACTIVATED, CHECKED, FOUND, POINTED];

type Step = Result<TransferAbi, GuestFault>;

fn set_low8(reg: &mut u32, value: u8) {
    *reg = *reg & !0xff | u32::from(value);
}

fn set_low16(reg: &mut u32, value: u16) {
    *reg = *reg & !0xffff | u32::from(value);
}

/// `test` of a byte.
fn logic8(cpu: &mut CpuAbi, value: u8) {
    logic_flags(cpu, value as i8 as u32);
}

fn add(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(cpu, a, b);
    a.wrapping_add(b)
}

/// The stack word `at` bytes above ESP.
fn local(cpu: &CpuAbi, at: u32) -> u32 {
    cpu.esp.wrapping_add(at)
}

/// EAX a position; on the stack the dead object, a character definition and a
/// word. Places a character there, and returns its actor or none.
fn spawn_death_character(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        SPAWN_DEATH_CHARACTER => locate(cpu, mem),
        LOCATED => place(cpu, mem),
        PLACED => placed(cpu, mem),
        ACTIVATED => armed(cpu, mem),
        CHECKED => {
            logic8(cpu, cpu.eax as u8);
            if cpu.eax & 0xff == 0 {
                return leave(cpu, mem);
            }
            push(cpu, mem, 1)?;
            cpu.ecx = local(cpu, 0x18);
            push(cpu, mem, cpu.ecx)?;
            push(cpu, mem, cpu.ebx)?;
            mem.call(cpu, WEAPON_POINT, FOUND)
        }
        FOUND => {
            logic8(cpu, cpu.eax as u8);
            if cpu.eax & 0xff == 0 {
                return leave(cpu, mem);
            }
            cpu.eax = mem.u32(cpu.esi.wrapping_add(0x1c))?;
            cpu.ecx = local(cpu, 0x14);
            mem.call(cpu, POINT_UNIT, POINTED)
        }
        _ => leave(cpu, mem),
    }
}

/// Builds the frame and empties the starting location at `esp + 0x20`.
fn locate(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esp = cpu.esp.wrapping_sub(0x74);
    cpu.ecx = mem.u32(OBJECTS)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.ebp)?;
    let kind = mem.u16(local(cpu, 0x88))?;
    set_low16(&mut cpu.ebp, kind);
    push(cpu, mem, cpu.esi)?;
    cpu.esi = cpu.eax;
    cpu.eax = (mem.u32(local(cpu, 0x84))? & 0xffff) * 3;
    cpu.eax = mem.u32(cpu.edx.wrapping_add(cpu.eax * 4 + 8))?;
    push(cpu, mem, cpu.edi)?;
    mem.set_u32(local(cpu, 0x10), cpu.eax)?;
    cpu.eax = local(cpu, 0x20);
    cpu.edi = NONE;
    set_low8(&mut cpu.ebx, 0);
    logic_flags(cpu, 0);
    mem.call(cpu, INIT_LOCATION, LOCATED)
}

/// Fills the location and places the character, on the dead unit's squad if
/// it had an actor.
fn place(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(cpu.esi)?;
    cpu.edx = mem.u32(cpu.esi.wrapping_add(4))?;
    cpu.eax = mem.u32(cpu.esi.wrapping_add(8))?;
    cpu.xmm[0] = [0; 16];
    mem.set_u32(local(cpu, 0x24), cpu.ecx)?;
    mem.set_u32(local(cpu, 0x28), cpu.edx)?;
    mem.set_u32(local(cpu, 0x2c), cpu.eax)?;
    mem.set_u16(local(cpu, 0x30), 0xffff)?;
    mem.set_u32(local(cpu, 0x34), 0)?;
    mem.set_u32(local(cpu, 0x38), 0)?;
    mem.set_u32(local(cpu, 0x3c), 2)?;
    mem.set_u16(local(cpu, 0x4e), cpu.ebp as u16)?;
    if cpu.ebp as u16 as i16 <= 0 {
        mem.set_u16(local(cpu, 0x4e), 3)?;
    }
    cpu.ecx = mem.u32(local(cpu, 0x10))?;
    cpu.eax = mem.u32(cpu.ecx.wrapping_add(0x12c))?;
    if cpu.eax == NONE {
        sub_flags(cpu, cpu.eax, NONE, 32);
    } else {
        cpu.edx = mem.u32(ACTORS)?;
        cpu.ecx = mem.u32(cpu.edx.wrapping_add(0x44))?;
        cpu.eax = (cpu.eax & 0xffff) * ACTOR;
        let actor = cpu.eax.wrapping_add(cpu.ecx);
        cpu.edi = mem.u32(actor.wrapping_add(0x30))?;
        let team = mem.u8(actor.wrapping_add(0xc))?;
        set_low8(&mut cpu.ebx, team);
        cpu.eax = add(cpu, cpu.eax, cpu.ecx);
    }
    cpu.ecx = mem.u32(local(cpu, 0x8c))?;
    push(cpu, mem, 0)?;
    cpu.eax = local(cpu, 0x24);
    push(cpu, mem, cpu.eax)?;
    push(cpu, mem, cpu.edi)?;
    push(cpu, mem, cpu.ecx)?;
    mem.call(cpu, ACTOR_PLACE, PLACED)
}

/// Activates a new actor that has no squad.
fn placed(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = cpu.eax;
    sub_flags(cpu, cpu.edi, NONE, 32);
    if cpu.edi == NONE {
        return leave(cpu, mem);
    }
    cpu.edx = mem.u32(ACTORS)?;
    cpu.ecx = mem.u32(cpu.edx.wrapping_add(0x44))?;
    cpu.esi = (cpu.edi & 0xffff) * ACTOR;
    cpu.eax = mem.u32(cpu.esi.wrapping_add(cpu.ecx).wrapping_add(0x30))?;
    cpu.esi = cpu.esi.wrapping_add(cpu.ecx);
    cpu.ebp = NONE;
    sub_flags(cpu, cpu.eax, cpu.ebp, 32);
    if cpu.eax != cpu.ebp {
        return armed(cpu, mem);
    }
    cpu.eax = mem.u32(GAME_TIME)?;
    let now = mem.u16(cpu.eax.wrapping_add(2))?;
    set_low16(&mut cpu.ecx, now);
    mem.set_u16(cpu.esi.wrapping_add(0x2c), now)?;
    set_low8(&mut cpu.ecx, 1);
    cpu.eax = cpu.edi;
    mem.set_u8(cpu.esi.wrapping_add(0x3c), 1)?;
    mem.call(cpu, ACTOR_SET_ACTIVE, ACTIVATED)
}

/// Gives the actor the old team, then asks about the dead object's weapon.
fn armed(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let flag = mem.u8(cpu.esi.wrapping_add(7))?;
    set_low8(&mut cpu.eax, flag);
    logic8(cpu, flag);
    mem.set_u8(cpu.esi.wrapping_add(0xc), cpu.ebx as u8)?;
    if flag == 0 {
        return leave(cpu, mem);
    }
    let unit = mem.u32(cpu.esi.wrapping_add(0x1c))?;
    sub_flags(cpu, unit, cpu.ebp, 32);
    if unit == cpu.ebp {
        return leave(cpu, mem);
    }
    cpu.eax = mem.u32(local(cpu, 0x10))?;
    let kind = mem.u8(cpu.eax.wrapping_add(0xaa))?;
    set_low8(&mut cpu.ecx, kind);
    cpu.edx = 1u32.wrapping_shl(cpu.ecx);
    logic8(cpu, cpu.edx as u8 & 1);
    if cpu.edx & 1 == 0 {
        return leave(cpu, mem);
    }
    cpu.ebx = mem.u32(local(cpu, 0x88))?;
    cpu.eax = cpu.ebx;
    mem.call(cpu, HAS_WEAPON_DROP, CHECKED)
}

fn leave(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = cpu.edi;
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0x74);
    mem.ret(cpu, 0xc)
}

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    [SPAWN_DEATH_CHARACTER].into_iter()
}

/// The callees the lift must keep.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    [
        INIT_LOCATION,
        ACTOR_PLACE,
        ACTOR_SET_ACTIVE,
        HAS_WEAPON_DROP,
        WEAPON_POINT,
        POINT_UNIT,
    ]
    .into_iter()
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|root| root.feature == FEATURE) {
        let entry = root.entry;
        ensure!(
            entry == SPAWN_DEATH_CHARACTER,
            "unknown actor method at {entry:#x}"
        );
        ensure!(
            dispatch.override_name(entry).is_none()
                && RESUMES.iter().all(|&pc| !dispatch.resume_claimed(pc)),
            "duplicate actor method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, LEN)?) == HASH,
            "unexpected actor method at {entry:#x}"
        );
        dispatch.register_override(entry, NAME, |cpu, ctx, _| {
            spawn_death_character(SPAWN_DEATH_CHARACTER, cpu, &mut ctx.memory())
        });
        dispatch.implement_resumes(entry, &RESUMES, |cpu, ctx, pc| {
            spawn_death_character(pc, cpu, &mut ctx.memory())
        });
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
