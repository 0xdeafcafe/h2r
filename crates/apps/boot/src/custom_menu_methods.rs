//! The Slayer variant list's loaders: settings, lobby and pick. Retained
//! calls stay guest calls, so the screen's constructor and show run as the
//! lift left them. See docs/recompiler/emit/lift-pruning.md.

use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::logic_flags;
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

use crate::callback_abi::{fnv64, pop, push};

pub(crate) const FEATURE: &str = "host:custom_menu_methods";
pub(crate) const NAME: &str = "Custom game menu method";

const ALLOCATE: u32 = 0x1a_47fd;
const CONSTRUCT: u32 = 0x2c_9ddb;
const SHOW_SCREEN: u32 = 0x14_7f6d;

struct Loader {
    entry: u32,
    /// The retail body's length and fingerprint.
    len: usize,
    hash: u64,
    /// The screen id the constructor takes.
    screen: u32,
    /// The mode bytes at `+0x4fdc` and `+0x4fdd`.
    mode: [u8; 2],
    /// Where the three calls return, in order.
    resumes: [u32; 3],
}

// In address order.
static LOADERS: [Loader; 3] = [
    Loader {
        entry: 0x2c_a4cd,
        len: 88,
        hash: 0x9b0c_c8d5_d56f_f4c1,
        screen: 0xf,
        mode: [1, 0],
        resumes: [0x2c_a4d9, 0x2c_a4f7, 0x2c_a51e],
    },
    Loader {
        entry: 0x2c_a525,
        len: 91,
        hash: 0x4ee3_d763_7663_bcda,
        screen: 0xd0,
        mode: [0, 0],
        resumes: [0x2c_a531, 0x2c_a552, 0x2c_a579],
    },
    Loader {
        entry: 0x2c_a580,
        len: 88,
        hash: 0xc77e_bafe_9f85_69a6,
        screen: 0xf,
        mode: [0, 1],
        resumes: [0x2c_a58c, 0x2c_a5aa, 0x2c_a5d1],
    },
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    LOADERS.iter().map(|l| l.entry)
}

pub(crate) fn targets() -> impl Iterator<Item = u32> {
    CALLEES.into_iter().map(|(target, _)| target)
}

/// Every fixed callee and the bytes of arguments it pops.
const CALLEES: [(u32, u32); 3] = [(SHOW_SCREEN, 0), (ALLOCATE, 4), (CONSTRUCT, 16)];

/// Runs a loader from its entry or from one of its continuations.
fn run(l: &Loader, pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let [allocated, constructed, shown] = l.resumes;
    if pc == l.entry {
        push(cpu, mem, cpu.ebx)?;
        push(cpu, mem, cpu.edi)?;
        push(cpu, mem, 0x4fe0)?;
        return mem.call(cpu, ALLOCATE, allocated);
    }
    if pc == shown {
        cpu.eax = cpu.edi;
        cpu.edi = pop(cpu, mem)?;
        cpu.ebx = pop(cpu, mem)?;
        return mem.ret(cpu, 4);
    }
    if pc == allocated {
        logic_flags(cpu, cpu.eax);
        cpu.ebx = mem.u32(cpu.esp.wrapping_add(0xc))?;
        if cpu.eax != 0 {
            cpu.ecx = 0;
            logic_flags(cpu, 0);
            let player = mem.read(cpu.ebx.wrapping_add(2))?;
            cpu.ecx = u16::from_le_bytes(player).into();
            cpu.edi = cpu.eax;
            push(cpu, mem, cpu.ecx)?;
            for offset in [8, 4] {
                let value = mem.u32(cpu.ebx.wrapping_add(offset))?;
                push(cpu, mem, value)?;
            }
            push(cpu, mem, l.screen)?;
            return mem.call(cpu, CONSTRUCT, constructed);
        }
        cpu.edi = 0;
        logic_flags(cpu, 0);
    } else {
        cpu.edi = cpu.eax;
    }
    mem.set_u8(cpu.edi.wrapping_add(0x6c), 1)?;
    // The list's category: Slayer.
    mem.set_u32(cpu.edi.wrapping_add(0x4fd8), 1)?;
    for (offset, value) in (0x4fdc..).zip(l.mode) {
        mem.set_u8(cpu.edi.wrapping_add(offset), value)?;
    }
    mem.call(cpu, SHOW_SCREEN, shown)
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let l = LOADERS
            .iter()
            .find(|l| l.entry == entry)
            .ok_or_else(|| anyhow::anyhow!("unknown custom menu method at {entry:#x}"))?;
        ensure!(
            dispatch.override_name(entry).is_none()
                && !l.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate custom menu method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, l.len)?) == l.hash,
            "unexpected custom menu method at {entry:#x}"
        );
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            run(l, entry, cpu, &mut ctx.memory())
        });
        dispatch.implement_resumes(entry, &l.resumes, move |cpu, ctx, pc| {
            run(l, pc, cpu, &mut ctx.memory())
        });
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
