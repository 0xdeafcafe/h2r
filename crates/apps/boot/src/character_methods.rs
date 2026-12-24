//! `character_definitions`: the lookups up a character tag's parents that
//! `actor_definitions` does not own. Each leaves the registers, flags and stack
//! bytes retail's body leaves, and the combat properties call stays one guest
//! call. See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{fnv64, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{logic_flags, sub_flags};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

#[cfg(test)]
mod tests;

pub(crate) const FEATURE: &str = "host:character_method";
pub(crate) const NAME: &str = "Character method";

/// The actor data array; its `0x888`-byte actors are at `+0x44`.
const ACTORS: u32 = 0x004f_55f0;
const TAGS: u32 = 0x004e_3b44;
/// ECX an actor; answers its combat properties or null.
const COMBAT_PROPERTIES: u32 = 0x0027_2a00;

type Exit = Result<TransferAbi, GuestFault>;
type Run = fn(&mut CpuAbi, &mut Guest, u32) -> Exit;

struct Site {
    entry: u32,
    /// The retail extent.
    len: u32,
    /// FNV-1a of those bytes.
    hash: u64,
    run: Run,
    resumes: &'static [u32],
}

const fn site(entry: u32, len: u32, hash: u64, run: Run) -> Site {
    Site {
        entry,
        len,
        hash,
        run,
        resumes: &[],
    }
}

impl Site {
    const fn resuming(mut self, resumes: &'static [u32]) -> Self {
        self.resumes = resumes;
        self
    }
}

// In address order.
#[rustfmt::skip]
const SITES: &[Site] = &[
    site(0x1e4a90, 57, 0xa1df_9e1e_79ca_e63a, vocalization).resuming(&[0x1e4aa0]),
    site(0x1e4c70, 155, 0x4d57_39a3_fda6_b3d6, evasion).resuming(&[0x1e4ca9]),
    site(0x1e50c0, 155, 0xa93a_bd8a_8660_2cfb, idle).resuming(&[0x1e50f9]),
    site(0x1e5160, 51, 0x1f03_df51_3bf5_4485, look).resuming(&[0x1e5170]),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

/// The callee outside this group that the lift must keep.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    [COMBAT_PROPERTIES].into_iter()
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown character method at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate character method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, site.len as usize)?) == site.hash,
            "unexpected character method at {entry:#x}"
        );
        let run = site.run;
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            run(cpu, &mut ctx.memory(), entry)
        });
        if !site.resumes.is_empty() {
            dispatch.implement_resumes(entry, site.resumes, move |cpu, ctx, pc| {
                run(cpu, &mut ctx.memory(), pc)
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

fn vocalization(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    first_block(cpu, mem, 0xb4, pc, 0x1e4aa0)
}

fn look(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    first_block(cpu, mem, 0x54, pc, 0x1e5170)
}

fn evasion(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    const EVASION: Variant = Variant {
        entry: 0x1e_4c70,
        resume: 0x1e_4ca9,
        select: 0x29,
        count: 0x84,
        // LEA eax*5, then eax*4.
        size: 20,
    };
    EVASION.run(cpu, mem, pc)
}

fn idle(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    const IDLE: Variant = Variant {
        entry: 0x1e_50c0,
        resume: 0x1e_50f9,
        select: 0x30,
        count: 0xac,
        // LEA eax*3, then eax*4.
        size: 12,
    };
    IDLE.run(cpu, mem, pc)
}

/// AND followed by SHL. The masked index cannot shift a bit into CF.
fn tag_offset(cpu: &mut CpuAbi, index: u32) -> u32 {
    let offset = (index & 0xffff) << 4;
    logic_flags(cpu, offset);
    cpu.eflags_defined &= !0x800;
    offset
}

/// ECX a character tag. Return the first nonempty block up its parents.
/// A cycle yields at the AND, with ESI already saved on the stack.
fn first_block(cpu: &mut CpuAbi, mem: &mut Guest, count: u32, pc: u32, walk: u32) -> Exit {
    if pc != walk {
        cpu.eax = 0;
        sub_flags(cpu, cpu.ecx, u32::MAX, 32);
        if cpu.ecx == u32::MAX {
            return mem.ret(cpu, 0);
        }
        cpu.edx = mem.u32(TAGS)?;
        push(cpu, mem, cpu.esi)?;
    }
    for _ in 0..256 {
        cpu.ecx = tag_offset(cpu, cpu.ecx);
        cpu.ecx = mem.u32(cpu.ecx.wrapping_add(cpu.edx).wrapping_add(8))?;
        cpu.esi = mem.u32(cpu.ecx.wrapping_add(count))?;
        logic_flags(cpu, cpu.esi);
        if cpu.esi as i32 > 0 {
            cpu.eax = mem.u32(cpu.ecx.wrapping_add(count + 4))?;
        } else {
            cpu.ecx = mem.u32(cpu.ecx.wrapping_add(8))?;
            sub_flags(cpu, cpu.ecx, u32::MAX, 32);
            if cpu.ecx != u32::MAX {
                continue;
            }
        }
        cpu.esi = pop(cpu, mem)?;
        return mem.ret(cpu, 0);
    }
    Ok(TransferAbi::resume(walk))
}

/// EBX an actor. EAX is the element, of the first non-empty block at `count` up
/// its character's parents, that the byte at `select` of its combat properties
/// picks (one based), else the word at `+0x24`; element 0 if past the end.
#[derive(Clone, Copy)]
struct Variant {
    entry: u32,
    /// The return from the combat properties call.
    resume: u32,
    select: u32,
    count: u32,
    size: u32,
}

impl Variant {
    fn run(self, cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
        if pc == self.entry {
            return self.start(cpu, mem);
        }
        self.picked(cpu, mem)
    }

    fn start(self, cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
        cpu.ecx = mem.u32(ACTORS)?;
        cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
        cpu.eax = (cpu.ebx & 0xffff).wrapping_mul(0x888);
        // This signed IMUL always fits. Its flags survive a fault on PUSH.
        cpu.eflags &= !0x8d5;
        cpu.eflags_defined = (cpu.eflags_defined & !0x8d5) | 0x801;
        push(cpu, mem, cpu.esi)?;
        cpu.esi = mem.u32(cpu.eax.wrapping_add(cpu.edx).wrapping_add(0x54))?;
        cpu.eax = 0;
        logic_flags(cpu, 0);
        sub_flags(cpu, cpu.esi, u32::MAX, 32);
        if cpu.esi == u32::MAX {
            cpu.esi = pop(cpu, mem)?;
            return mem.ret(cpu, 0);
        }
        push(cpu, mem, cpu.ebp)?;
        cpu.ebp = mem.u32(TAGS)?;
        push(cpu, mem, cpu.edi)?;
        self.ask(cpu, mem)
    }

    /// The head of the walk: ask for the combat properties again.
    fn ask(self, cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
        cpu.ecx = cpu.ebx;
        cpu.edi = 0;
        logic_flags(cpu, 0);
        mem.call(cpu, COMBAT_PROPERTIES, self.resume)
    }

    fn picked(self, cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
        logic_flags(cpu, cpu.eax);
        if cpu.eax != 0 {
            let byte = mem.u8(cpu.eax.wrapping_add(self.select))?;
            cpu.ecx = cpu.ecx & !0xff | u32::from(byte);
            logic_flags(cpu, byte as i8 as u32);
            if byte != 0 {
                cpu.edi = cpu.edi & !0xffff | u32::from(byte as i8 as u16);
                // DEC keeps CF.
                let carry = cpu.eflags & 1;
                sub_flags(cpu, cpu.edi, 1, 32);
                cpu.eflags = cpu.eflags & !1 | carry;
                cpu.edi = cpu.edi.wrapping_sub(1);
            } else {
                let word = u16::from_le_bytes(mem.read(cpu.eax.wrapping_add(0x24))?);
                cpu.edi = cpu.edi & !0xffff | u32::from(word);
            }
        }
        cpu.esi = tag_offset(cpu, cpu.esi);
        let at = mem.u32(cpu.esi.wrapping_add(cpu.ebp).wrapping_add(8))?;
        cpu.esi = at;
        cpu.eax = mem.u32(at.wrapping_add(self.count))?;
        logic_flags(cpu, cpu.eax);
        if cpu.eax as i32 <= 0 {
            cpu.esi = mem.u32(at.wrapping_add(8))?;
            sub_flags(cpu, cpu.esi, u32::MAX, 32);
            if cpu.esi != u32::MAX {
                return self.ask(cpu, mem);
            }
            cpu.edi = pop(cpu, mem)?;
            cpu.ebp = pop(cpu, mem)?;
            cpu.eax = 0;
            logic_flags(cpu, 0);
        } else {
            cpu.ecx = mem.u32(at.wrapping_add(self.count))?;
            cpu.eax = cpu.edi as i16 as u32;
            sub_flags(cpu, cpu.eax, cpu.ecx, 32);
            let inside = (cpu.eax as i32) < cpu.ecx as i32;
            let base = mem.u32(at.wrapping_add(self.count + 4))?;
            if inside {
                cpu.ecx = base;
                cpu.edi = pop(cpu, mem)?;
                cpu.eax = cpu.eax.wrapping_mul(self.size / 4);
                cpu.ebp = pop(cpu, mem)?;
                cpu.eax = base.wrapping_add(cpu.eax.wrapping_mul(4));
            } else {
                cpu.eax = base;
                cpu.edi = pop(cpu, mem)?;
                cpu.ebp = pop(cpu, mem)?;
            }
        }
        cpu.esi = pop(cpu, mem)?;
        mem.ret(cpu, 0)
    }
}
