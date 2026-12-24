//! Retail's channel codecs that only copy a stored value (`animation_codecs`):
//! the static translation and scale, and the current frame's rotation and
//! translation. They take no arguments; the sampler's globals name the
//! stream, the track, the frame and the output record. Registers, flags and
//! the order of memory accesses are retail's. A site binds only the whole
//! retail body.
//! See docs/recompiler/emit/lift-pruning.md and
//! docs/engine/sim-anim/anim-sampling.md "Codec functions".

use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::add_flags;
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

use crate::callback_abi::fnv64;

#[cfg(test)]
mod tests;

pub(crate) const FEATURE: &str = "host:animation_reader";
pub(crate) const NAME: &str = "Animation channel reader";

/// The stream being decoded.
const STREAM: u32 = 0x50_4480;
const FRAME: u32 = 0x50_4464;
const ROTATION_TRACK: u32 = 0x50_44b4;
const TRANSLATION_TRACK: u32 = 0x50_44b8;
const SCALE_TRACK: u32 = 0x50_44bc;
/// The output record: rotation at `+0`, translation `+10`, scale `+1c`.
const OUT: u32 = 0x50_44c0;

type Exit = Result<TransferAbi, GuestFault>;

struct Site {
    entry: u32,
    len: usize,
    /// FNV-1a of the retail body.
    hash: u64,
    run: fn(&mut CpuAbi, &mut Guest) -> Exit,
}

const fn site(entry: u32, len: usize, hash: u64, run: fn(&mut CpuAbi, &mut Guest) -> Exit) -> Site {
    Site {
        entry,
        len,
        hash,
        run,
    }
}

// In address order.
static SITES: &[Site] = &[
    site(0x28c4e0, 47, 0x7298_2b4b_da89_03aa, static_translation),
    site(0x28c510, 29, 0x25cf_3885_c4cf_87c6, static_scale),
    site(0x28c710, 60, 0x1b93_e11d_4e70_b535, frame_rotation),
    site(0x28c750, 59, 0xda93_04f6_84ed_c229, frame_translation),
];

fn add(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(cpu, a, b);
    a.wrapping_add(b)
}

/// `0x28c4e0`: the track's one translation.
fn static_translation(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.eax = mem.u32(TRANSLATION_TRACK)?;
    cpu.ecx = cpu.eax.wrapping_mul(3);
    cpu.eax = mem.u32(STREAM)?;
    cpu.edx = mem.u32(cpu.eax.wrapping_add(0xc))?;
    cpu.ecx = cpu.edx.wrapping_add(cpu.ecx.wrapping_mul(4));
    cpu.edx = mem.u32(OUT)?;
    cpu.ecx = add(cpu, cpu.ecx, cpu.eax);
    cpu.eax = mem.u32(cpu.ecx)?;
    cpu.edx = add(cpu, cpu.edx, 0x10);
    mem.set_u32(cpu.edx, cpu.eax)?;
    cpu.eax = mem.u32(cpu.ecx.wrapping_add(4))?;
    mem.set_u32(cpu.edx.wrapping_add(4), cpu.eax)?;
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(8))?;
    mem.set_u32(cpu.edx.wrapping_add(8), cpu.ecx)?;
    mem.ret(cpu, 0)
}

/// `0x28c510`: the track's one scale.
fn static_scale(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.eax = mem.u32(STREAM)?;
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x10))?;
    cpu.edx = mem.u32(SCALE_TRACK)?;
    cpu.ecx = cpu.ecx.wrapping_add(cpu.edx.wrapping_mul(4));
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(cpu.eax))?;
    cpu.eax = mem.u32(OUT)?;
    mem.set_u32(cpu.eax.wrapping_add(0x1c), cpu.edx)?;
    mem.ret(cpu, 0)
}

/// `0x28c710`: the track's four floats at the current frame.
fn frame_rotation(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.ecx = mem.u32(STREAM)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x14))?;
    cpu.edx = cpu.edx.wrapping_mul(mem.u32(ROTATION_TRACK)?);
    cpu.eax = mem.u32(FRAME)?;
    cpu.edx = cpu.edx.wrapping_add(cpu.ecx);
    cpu.ecx = mem.u32(OUT)?;
    // The header is two 16-byte units; `shl eax, 4` scales both.
    cpu.eax = cpu.eax.wrapping_add(2) << 4;
    cpu.eax = add(cpu, cpu.eax, cpu.edx);
    cpu.edx = mem.u32(cpu.eax)?;
    mem.set_u32(cpu.ecx, cpu.edx)?;
    cpu.edx = mem.u32(cpu.eax.wrapping_add(4))?;
    mem.set_u32(cpu.ecx.wrapping_add(4), cpu.edx)?;
    cpu.edx = mem.u32(cpu.eax.wrapping_add(8))?;
    mem.set_u32(cpu.ecx.wrapping_add(8), cpu.edx)?;
    cpu.eax = mem.u32(cpu.eax.wrapping_add(0xc))?;
    mem.set_u32(cpu.ecx.wrapping_add(0xc), cpu.eax)?;
    mem.ret(cpu, 0)
}

/// `0x28c750`: the track's translation at the current frame.
fn frame_translation(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.ecx = mem.u32(STREAM)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x18))?;
    cpu.edx = cpu.edx.wrapping_mul(mem.u32(TRANSLATION_TRACK)?);
    cpu.eax = mem.u32(FRAME)?;
    cpu.eax = cpu.eax.wrapping_mul(3);
    cpu.eax = cpu.edx.wrapping_add(cpu.eax.wrapping_mul(4));
    cpu.eax = add(cpu, cpu.eax, mem.u32(cpu.ecx.wrapping_add(0xc))?);
    cpu.edx = mem.u32(cpu.eax.wrapping_add(cpu.ecx))?;
    cpu.eax = add(cpu, cpu.eax, cpu.ecx);
    cpu.ecx = mem.u32(OUT)?;
    cpu.ecx = add(cpu, cpu.ecx, 0x10);
    mem.set_u32(cpu.ecx, cpu.edx)?;
    cpu.edx = mem.u32(cpu.eax.wrapping_add(4))?;
    mem.set_u32(cpu.ecx.wrapping_add(4), cpu.edx)?;
    cpu.eax = mem.u32(cpu.eax.wrapping_add(8))?;
    mem.set_u32(cpu.ecx.wrapping_add(8), cpu.eax)?;
    mem.ret(cpu, 0)
}

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

/// The readers call nothing.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    std::iter::empty()
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown animation reader at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none(),
            "duplicate animation reader at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, site.len)?) == site.hash,
            "unexpected animation reader at {entry:#x}"
        );
        let run = site.run;
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| run(cpu, &mut ctx.memory()));
        dispatch.mark_context_only(entry);
    }
    Ok(())
}
