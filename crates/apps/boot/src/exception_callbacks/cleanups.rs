//! Frame cleanups which call one destructor and return. The displaced
//! argument words and the retail return address live on the guest stack,
//! so a suspended destructor needs no host state to finish the cleanup.

use super::{signed, word};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:cleanup";
pub(crate) const NAME: &str = "C++ cleanup call";

struct Site {
    entry: u32,
    target: u32,
    resume: [u32; 1],
}

const fn site(entry: u32, target: u32, len: u32) -> Site {
    Site {
        entry,
        target,
        resume: [entry + len],
    }
}

// Entry, destructor and offset of the pop or stack adjustment after CALL.
static SITES: &[Site] = &[
    site(0x373bd0, 0x2d7100, 9),
    site(0x373c40, 0x2d7860, 9),
    site(0x373c4b, 0x2d7860, 9),
    site(0x373c60, 0x2d7860, 9),
    site(0x373c6b, 0x2d7860, 9),
    site(0x373ce0, 0x2d7100, 9),
    site(0x373d48, 0x2d7860, 9),
    site(0x373da0, 0x2da050, 9),
    site(0x373e20, 0x2da9d0, 9),
    site(0x373e40, 0x2dae10, 9),
    site(0x373e80, 0x1c2560, 9),
    site(0x373ea0, 0x175f40, 13),
    site(0x373f20, 0x1c2560, 9),
    site(0x373f40, 0x175f40, 13),
    site(0x373f60, 0x1c2560, 9),
    site(0x373f80, 0x175f40, 13),
    site(0x373fa0, 0x1c2480, 9),
    site(0x373fc0, 0x175f40, 16),
    site(0x374190, 0x1c24d0, 9),
    site(0x3742a0, 0x2dae10, 9),
    site(0x374380, 0x2dae10, 9),
    site(0x374540, 0x2dae10, 9),
    site(0x3746e0, 0x2dae10, 9),
    site(0x3746eb, 0x2dae10, 9),
    site(0x3747b0, 0x2dae10, 9),
    site(0x374810, 0x2dae10, 12),
    site(0x374880, 0x2dae10, 9),
    site(0x374940, 0x2dae10, 9),
    site(0x374980, 0x2dae10, 9),
    site(0x3749a0, 0x2dae10, 9),
    site(0x374a20, 0x2dae10, 9),
    site(0x374b00, 0x2dae10, 9),
    site(0x374b80, 0x2dae10, 9),
    site(0x374c40, 0x2dae10, 9),
    site(0x374ca0, 0x2dae10, 9),
    site(0x374dc0, 0x2dae10, 9),
    site(0x374e20, 0x1c2560, 9),
    site(0x374e40, 0x175f40, 13),
    site(0x374e60, 0x175f40, 13),
    site(0x374ed0, 0x1c2560, 9),
    site(0x374ef0, 0x175f40, 13),
    site(0x374f10, 0x175f40, 16),
    site(0x374f30, 0x1c2560, 9),
    site(0x374f50, 0x175f40, 13),
    site(0x374fc0, 0x1c2560, 9),
    site(0x374fe0, 0x175f40, 13),
    site(0x375020, 0x1c2560, 9),
    site(0x375040, 0x175f40, 13),
    site(0x375060, 0x1c2560, 9),
    site(0x375080, 0x175f40, 13),
    site(0x3750a0, 0x1c2560, 9),
    site(0x3750c0, 0x175f40, 13),
    site(0x3751e0, 0x30b620, 9),
    site(0x375200, 0x175f40, 13),
    site(0x375290, 0x318950, 9),
    site(0x37529b, 0x318950, 9),
    site(0x3752b0, 0x30c110, 9),
    site(0x3752bb, 0x30c110, 9),
    site(0x3754a1, 0x30c110, 12),
    site(0x37564e, 0x30c130, 12),
    site(0x37565c, 0x318950, 12),
    site(0x37566a, 0x1c2560, 12),
    site(0x375678, 0x30c110, 12),
    site(0x375691, 0x30c150, 12),
    site(0x3757c0, 0x311120, 9),
    site(0x3757e0, 0x30c150, 9),
    site(0x375800, 0x175f40, 13),
    site(0x375860, 0x1d8dd0, 9),
    site(0x375880, 0x3114b0, 9),
    site(0x37588b, 0x3114b0, 9),
    site(0x375896, 0x3114b0, 9),
    site(0x3758a1, 0x3114b0, 9),
    site(0x3758ac, 0x3114b0, 9),
    site(0x3758b7, 0x3114b0, 9),
    site(0x3758c2, 0x3114b0, 9),
    site(0x3758cd, 0x3114b0, 9),
    site(0x3758f8, 0x3114b0, 9),
    site(0x375938, 0x3114b0, 9),
    site(0x375943, 0x3114b0, 9),
    site(0x375960, 0x30b620, 9),
    site(0x375980, 0x175f40, 16),
    site(0x3759e0, 0x312900, 9),
    site(0x375a00, 0x175f40, 13),
    site(0x375a20, 0x312900, 9),
    site(0x375a40, 0x175f40, 13),
    site(0x375a80, 0x312900, 9),
    site(0x375aa0, 0x175f40, 16),
    site(0x375ae0, 0x312900, 9),
    site(0x375b00, 0x175f40, 16),
    site(0x375b20, 0x1d8dd0, 9),
    site(0x375b40, 0x175f40, 13),
    site(0x375b80, 0x312900, 9),
    site(0x375ba0, 0x175f40, 16),
    site(0x375bc0, 0x312900, 9),
    site(0x375be0, 0x175f40, 13),
    site(0x375e00, 0x318950, 9),
    site(0x375ec0, 0x175f40, 13),
    site(0x375ee0, 0x175f40, 16),
    site(0x375f31, 0x175f40, 16),
    site(0x375f53, 0x175f40, 16),
    site(0x375f67, 0x175f40, 16),
    site(0x375f7b, 0x175f40, 16),
    site(0x375fd3, 0x175f40, 16),
    site(0x375fe7, 0x175f40, 16),
    site(0x375ffb, 0x175f40, 16),
    site(0x376020, 0x175f40, 13),
    site(0x376031, 0x175f40, 13),
    site(0x3762c0, 0x175f40, 13),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

pub(crate) fn targets() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.target)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Args {
    One(u32),
    Pair(u32, u32),
    Member { base: u32, field: u32, other: u32 },
    MemberEdx { base: u32, field: u32, other: u32 },
    Adjusted { base: u32, add: u32, other: u32 },
}

impl Site {
    fn bind(&self, bytes: &[u8]) -> Option<Args> {
        let resume = self.resume[0];
        let call = (resume - self.entry) as usize - 5;
        let (prefix, rest) = bytes.split_at_checked(call)?;
        let disp = word(rest.strip_prefix(&[0xe8])?)?;
        if resume.wrapping_add(disp) != self.target {
            return None;
        }
        let args = match *prefix {
            [0x8b, 0x45, a, 0x50] => Args::One(signed(a)),
            [0x8b, 0x85, a, b, c, d, 0x50] => Args::One(u32::from_le_bytes([a, b, c, d])),
            [0x8b, 0x45, a, 0x50, 0x8b, 0x4d, b, 0x51] => Args::Pair(signed(a), signed(b)),
            [0x8b, 0x5d, a, 0x8b, 0x43, f, 0x50, 0x8b, 0x4d, b, 0x51] => Args::Member {
                base: signed(a),
                field: signed(f),
                other: signed(b),
            },
            [0x8b, 0x45, a, 0x8b, 0x48, f, 0x51, 0x8b, 0x55, b, 0x52] => Args::MemberEdx {
                base: signed(a),
                field: signed(f),
                other: signed(b),
            },
            [0x8b, 0x45, a, 0x83, 0xc0, k, 0x50, 0x8b, 0x4d, b, 0x51] => Args::Adjusted {
                base: signed(a),
                add: signed(k),
                other: signed(b),
            },
            _ => return None,
        };
        let suffix: &[u8] = match args {
            Args::One(_) => &[0x59, 0xc3], // pop ecx, ret
            _ => &[0x83, 0xc4, 8, 0xc3],   // add esp, 8, ret
        };
        rest[5..].starts_with(suffix).then_some(args)
    }
}

fn push(cpu: &mut CpuAbi, mem: &mut Guest, value: u32) -> Result<(), GuestFault> {
    let sp = cpu.esp.wrapping_sub(4);
    mem.set_u32(sp, value)?;
    cpu.esp = sp;
    Ok(())
}

impl Args {
    fn call(
        self,
        cpu: &mut CpuAbi,
        mem: &mut Guest,
        site: &Site,
    ) -> Result<TransferAbi, GuestFault> {
        let bp = cpu.ebp;
        let other = match self {
            Self::One(offset) => {
                cpu.eax = mem.u32(bp.wrapping_add(offset))?;
                push(cpu, mem, cpu.eax)?;
                return mem.call(cpu, site.target, site.resume[0]);
            }
            Self::Pair(a, b) => {
                cpu.eax = mem.u32(bp.wrapping_add(a))?;
                b
            }
            Self::Member { base, field, other } => {
                cpu.ebx = mem.u32(bp.wrapping_add(base))?;
                cpu.eax = mem.u32(cpu.ebx.wrapping_add(field))?;
                other
            }
            Self::MemberEdx { base, field, other } => {
                cpu.eax = mem.u32(bp.wrapping_add(base))?;
                cpu.ecx = mem.u32(cpu.eax.wrapping_add(field))?;
                push(cpu, mem, cpu.ecx)?;
                cpu.edx = mem.u32(bp.wrapping_add(other))?;
                push(cpu, mem, cpu.edx)?;
                return mem.call(cpu, site.target, site.resume[0]);
            }
            Self::Adjusted { base, add, other } => {
                let value = mem.u32(bp.wrapping_add(base))?;
                engine::sim_native::add_flags(cpu, value, add);
                cpu.eax = value.wrapping_add(add);
                other
            }
        };
        push(cpu, mem, cpu.eax)?;
        cpu.ecx = mem.u32(bp.wrapping_add(other))?;
        push(cpu, mem, cpu.ecx)?;
        mem.call(cpu, site.target, site.resume[0])
    }

    fn finish(self, cpu: &mut CpuAbi, mem: &Guest) -> Result<TransferAbi, GuestFault> {
        let sp = cpu.esp;
        if matches!(self, Self::One(_)) {
            cpu.ecx = mem.u32(sp)?;
            cpu.esp = sp.wrapping_add(4);
        } else {
            engine::sim_native::add_flags(cpu, sp, 8);
            cpu.esp = sp.wrapping_add(8);
        }
        mem.ret(cpu, 0)
    }
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|root| root.feature == FEATURE) {
        let entry = root.entry;
        let i = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown cleanup at {entry:#x}"))?;
        let site = &SITES[i];
        ensure!(
            dispatch.override_name(entry).is_none() && !dispatch.resume_claimed(site.resume[0]),
            "duplicate cleanup or return at {entry:#x}"
        );
        let bytes = x.bytes_at(entry, (site.resume[0] - entry + 4) as usize)?;
        let args = site
            .bind(bytes)
            .ok_or_else(|| anyhow::anyhow!("unexpected cleanup at {entry:#x}"))?;
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            args.call(cpu, &mut ctx.memory(), site)
        });
        dispatch.implement_resumes(entry, &site.resume, move |cpu, ctx, _| {
            args.finish(cpu, &ctx.memory())
        });
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
