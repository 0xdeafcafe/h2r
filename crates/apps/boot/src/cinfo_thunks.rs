//! Havok's `get cinfo` and `update from cinfo` class callbacks. Each is a
//! `cdecl (object, argument)` shim over a member function: it loads the
//! argument into EAX and the object into ECX, pushes EAX, calls the member
//! (which pops it) and returns with a plain `ret`. No flags change.
//! See docs/recompiler/emit/lift-pruning.md.

use anyhow::{Result, ensure};
use emit::pruned::Root;
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:cinfo";
pub(crate) const NAME: &str = "Havok cinfo forwarder";

/// Body length, without the padding to the next function.
const SIZE: usize = 15;
/// The offset of the instruction after the call.
const RESUME: u32 = 14;

struct Site {
    entry: u32,
    target: u32,
    resumes: [u32; 1],
}

const fn site(entry: u32, target: u32) -> Site {
    Site {
        entry,
        target,
        resumes: [entry + RESUME],
    }
}

// Entry and member function, in address order. All are reached only through
// class registration tables.
static SITES: &[Site] = &[
    site(0x2da000, 0x2d9570),
    site(0x2dc0c0, 0x2dbcc0),
    site(0x2dc0d0, 0x2dbcf0),
    site(0x2df2f0, 0x2ddcd0),
    site(0x2df300, 0x2ddd00),
    site(0x2df3e0, 0x2decc0),
    site(0x2df4a0, 0x2de810),
    site(0x2fbaa0, 0x2df840),
    site(0x2fbab0, 0x2df870),
    site(0x2fbfd0, 0x2fc4e0),
    site(0x2fc530, 0x2fc820),
    site(0x2fca60, 0x2fcb70),
    site(0x2fd090, 0x2fd8d0),
    site(0x2fde10, 0x2fc200),
    site(0x2fde20, 0x2fc0e0),
    site(0x2fdfd0, 0x2df5b0),
    site(0x2fe0a0, 0x2fe170),
    site(0x2fe240, 0x2fe3f0),
    site(0x2fe250, 0x2df200),
    site(0x30b5f0, 0x3126b0),
    site(0x30b600, 0x312790),
    site(0x3111a0, 0x30c200),
    site(0x3111b0, 0x30c330),
    site(0x3112b0, 0x3115a0),
    site(0x3112c0, 0x312260),
    site(0x312280, 0x30afc0),
    site(0x312290, 0x30aff0),
    site(0x3128d0, 0x312ab0),
    site(0x3128e0, 0x312de0),
    site(0x3132f0, 0x3134a0),
    site(0x313300, 0x3137f0),
    site(0x313b00, 0x313c50),
    site(0x313b10, 0x313ea0),
    site(0x314090, 0x3141c0),
    site(0x3140a0, 0x3142f0),
    site(0x314350, 0x314450),
    site(0x314360, 0x314480),
    site(0x314830, 0x314980),
    site(0x314840, 0x314b50),
    site(0x314b80, 0x314d50),
    site(0x314b90, 0x314fa0),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

/// The member functions the lift must keep.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.target)
}

impl Site {
    /// Accept the whole body, and only with its call to the pinned member.
    fn bind(&self, bytes: &[u8]) -> bool {
        let [
            0x8b,
            0x44,
            0x24,
            8,
            0x8b,
            0x4c,
            0x24,
            4,
            0x50,
            0xe8,
            a,
            b,
            c,
            d,
            0xc3,
        ] = *bytes
        else {
            return false;
        };
        self.resumes[0].wrapping_add(u32::from_le_bytes([a, b, c, d])) == self.target
    }

    fn forward(&self, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
        cpu.eax = mem.u32(cpu.esp.wrapping_add(8))?;
        cpu.ecx = mem.u32(cpu.esp.wrapping_add(4))?;
        let esp = cpu.esp.wrapping_sub(4);
        mem.set_u32(esp, cpu.eax)?;
        cpu.esp = esp;
        mem.call(cpu, self.target, self.resumes[0])
    }
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown cinfo forwarder at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none() && !dispatch.resume_claimed(site.resumes[0]),
            "duplicate cinfo forwarder or resume at {entry:#x}"
        );
        ensure!(
            site.bind(x.bytes_at(entry, SIZE)?),
            "unexpected cinfo forwarder at {entry:#x}"
        );
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            site.forward(cpu, &mut ctx.memory())
        });
        dispatch.implement_resumes(entry, &site.resumes, |cpu, ctx, _| ctx.memory().ret(cpu, 0));
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
