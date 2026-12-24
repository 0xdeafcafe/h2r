//! Havok class constructors reached through class registration tables, all
//! under a C++ exception frame. A `create` callback allocates from the
//! memory manager, stamps the size and constructs with the cinfo. An
//! `init cinfo` callback constructs in place when the pointer isn't null.
//! Allocation and construction run at the original calls and return sites.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::push;
use anyhow::{Result, ensure};
use emit::pruned::Root;
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:cinfo-create";
pub(crate) const NAME: &str = "Havok class constructor";

/// Where the image keeps the memory manager. Its vtable slot 0x14 is
/// `allocate(size, class)`, which pops both arguments.
const SYSTEM: u32 = 0x480118;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Create { class: u8, size: u16 },
    Init,
}

struct Site {
    entry: u32,
    handler: u32,
    constructor: u32,
    kind: Kind,
    resumes: [u32; 2],
}

/// Offsets of the instructions after the calls. A size over 127 needs the
/// long form of `push`, three bytes more.
const fn create(entry: u32, handler: u32, constructor: u32, class: u8, size: u16) -> Site {
    let long = if size < 0x80 { 0 } else { 3 };
    Site {
        entry,
        handler,
        constructor,
        kind: Kind::Create { class, size },
        resumes: [entry + 37 + long, entry + 66 + long],
    }
}

const fn init(entry: u32, handler: u32, constructor: u32) -> Site {
    Site {
        entry,
        handler,
        constructor,
        kind: Kind::Init,
        resumes: [entry + 46, 0],
    }
}

// Entry, exception handler, constructor and, to allocate, class and size.
// In address order.
#[rustfmt::skip]
static SITES: &[Site] = &[
    create(0x2da070, 0x373dab, 0x2d96c0, 0x19, 0x28), // hkclass
    create(0x2dc060, 0x373e8b, 0x2dbf10, 0x22, 0x40), // hkconvexsweepshape
    create(0x2df320, 0x373f2b, 0x2de750, 0x22, 0x30), // hkcapsuleshape
    create(0x2df400, 0x373f6b, 0x2deff0, 0x22, 0x10), // hksphereshape
    init(0x2df460, 0x373f91, 0x2df1a0), // hksphereshape
    create(0x2fba40, 0x374e2b, 0x2dfb30, 0x22, 0x9c), // hkgroupfilter
    create(0x2fc550, 0x374edb, 0x2fca10, 0x22, 0x90), // hkmultisphereshape
    create(0x2fd0b0, 0x374f3b, 0x2fdcf0, 0x22, 0xe0), // hkconvexverticesshape
    create(0x2fde40, 0x374fcb, 0x2fc390, 0x22, 0x38), // hklistshape
    create(0x2fdff0, 0x37502b, 0x2df7d0, 0x22, 0x14), // hkmoppbvtreeshape
    create(0x2fe0c0, 0x37506b, 0x2fe200, 0x22, 0x14), // hkbvshape
    create(0x2fe270, 0x3750ab, 0x2fe6d0, 0x22, 0x20), // hkboxshape
    create(0x30b640, 0x3751eb, 0x30bb50, 0x2c, 0xd0), // hksimpleshapephantom
    init(0x30b6b0, 0x375211, 0x315ba0), // hksimpleshapephantom
    create(0x3112e0, 0x3757eb, 0x311ba0, 0x28, 0xa0), // hkrigidbody
    init(0x3113d0, 0x375811, 0x311340), // hkrigidbody
    create(0x3122b0, 0x37596b, 0x30b480, 0x2c, 0x90), // hkaabbphantom
    create(0x312980, 0x3759eb, 0x312d50, 0x27, 0xe0), // hkragdollconstraint
    init(0x3129e0, 0x375a11, 0x312920), // hkragdollconstraint
    create(0x313370, 0x375a2b, 0x313550, 0x27, 0xe0), // hklimitedhingeconstraint
    init(0x3133d0, 0x375a51, 0x313320), // hklimitedhingeconstraint
    create(0x313b60, 0x375a8b, 0x313de0, 0x27, 0xa0), // hkhingeconstraint
    create(0x3140e0, 0x375aeb, 0x314270, 0x27, 0x60), // hkballandsocketconstraint
    create(0x314380, 0x375b2b, 0x3147c0, 0x26, 0x60), // hkspatialrigidbodydeactivator
    create(0x314880, 0x375b8b, 0x314b00, 0x27, 0x50), // hkstiffspringconstraint
    create(0x314c20, 0x375bcb, 0x314ef0, 0x27, 0xf0), // hkprismaticconstraint
    init(0x314c80, 0x375bf1, 0x314bb0), // hkprismaticconstraint
    init(0x31c4b0, 0x375ed1, 0x31bc60), // hkfakerigidbodydeactivator
    init(0x372bb0, 0x3762d1, 0x31bc70), // hknullcollisionfilter
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

/// The constructors and exception handlers the lift must keep.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    SITES.iter().flat_map(|s| [s.constructor, s.handler])
}

/// Unlink the exception frame, drop its four words and return.
fn leave(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.ecx = mem.u32(cpu.esp.wrapping_add(4))?;
    mem.set_u32(cpu.fs_base, cpu.ecx)?;
    engine::sim_native::add_flags(cpu, cpu.esp, 0x10);
    cpu.esp = cpu.esp.wrapping_add(0x10);
    mem.ret(cpu, 0)
}

impl Site {
    fn sites(&self) -> &[u32] {
        match self.kind {
            Kind::Create { .. } => &self.resumes,
            Kind::Init => &self.resumes[..1],
        }
    }

    /// The complete retail body this site stands for.
    fn body(&self) -> Vec<u8> {
        let mut out = vec![0x6a, 0xff, 0x68];
        out.extend(self.handler.to_le_bytes());
        out.extend([
            0x64, 0xa1, 0, 0, 0, 0, 0x50, 0x64, 0x89, 0x25, 0, 0, 0, 0, 0x51,
        ]);
        // Each call is relative to the address after it.
        let call = |out: &mut Vec<u8>, resume: u32| {
            out.push(0xe8);
            out.extend(self.constructor.wrapping_sub(resume).to_le_bytes());
        };
        match self.kind {
            Kind::Create { class, size } => {
                out.extend([0x8b, 0x0d]);
                out.extend(SYSTEM.to_le_bytes());
                out.extend([0x8b, 0x01, 0x6a, class]);
                if size < 0x80 {
                    out.extend([0x6a, size as u8]);
                } else {
                    out.push(0x68);
                    out.extend(u32::from(size).to_le_bytes());
                }
                out.extend([0xff, 0x50, 0x10, 0x66, 0xc7, 0x40, 0x04]);
                out.extend(size.to_le_bytes());
                out.extend([0x89, 0x04, 0x24, 0x8b, 0x4c, 0x24, 0x14, 0x51, 0x8b, 0xc8]);
                out.extend([0xc7, 0x44, 0x24, 0x10, 0, 0, 0, 0]);
                call(&mut out, self.resumes[1]);
            }
            Kind::Init => {
                out.extend([0x8b, 0x4c, 0x24, 0x14, 0x89, 0x0c, 0x24, 0x85, 0xc9]);
                out.extend([0xc7, 0x44, 0x24, 0x0c, 0, 0, 0, 0, 0x74, 0x05]);
                call(&mut out, self.resumes[0]);
            }
        }
        out.extend([0x8b, 0x4c, 0x24, 0x04, 0x64, 0x89, 0x0d, 0, 0, 0, 0]);
        out.extend([0x83, 0xc4, 0x10, 0xc3]);
        out
    }

    fn enter(&self, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
        push(cpu, mem, u32::MAX)?;
        push(cpu, mem, self.handler)?;
        cpu.eax = mem.u32(cpu.fs_base)?;
        push(cpu, mem, cpu.eax)?;
        mem.set_u32(cpu.fs_base, cpu.esp)?;
        push(cpu, mem, cpu.ecx)?;
        match self.kind {
            Kind::Create { class, size } => {
                cpu.ecx = mem.u32(SYSTEM)?;
                cpu.eax = mem.u32(cpu.ecx)?;
                // `push imm8` sign-extends.
                push(cpu, mem, class as i8 as u32)?;
                push(cpu, mem, u32::from(size))?;
                let allocate = mem.u32(cpu.eax.wrapping_add(0x10))?;
                mem.call(cpu, allocate, self.resumes[0])
            }
            Kind::Init => {
                cpu.ecx = mem.u32(cpu.esp.wrapping_add(0x14))?;
                mem.set_u32(cpu.esp, cpu.ecx)?;
                engine::sim_native::logic_flags(cpu, cpu.ecx);
                mem.set_u32(cpu.esp.wrapping_add(0xc), 0)?;
                if cpu.ecx == 0 {
                    leave(cpu, mem)
                } else {
                    mem.call(cpu, self.constructor, self.resumes[0])
                }
            }
        }
    }

    fn resume(
        &self,
        pc: u32,
        cpu: &mut CpuAbi,
        mem: &mut Guest,
    ) -> Result<TransferAbi, GuestFault> {
        match self.kind {
            Kind::Create { size, .. } if pc == self.resumes[0] => {
                mem.write(cpu.eax.wrapping_add(4), size.to_le_bytes())?;
                mem.set_u32(cpu.esp, cpu.eax)?;
                cpu.ecx = mem.u32(cpu.esp.wrapping_add(0x14))?;
                push(cpu, mem, cpu.ecx)?;
                cpu.ecx = cpu.eax;
                mem.set_u32(cpu.esp.wrapping_add(0x10), 0)?;
                mem.call(cpu, self.constructor, self.resumes[1])
            }
            _ => leave(cpu, mem),
        }
    }
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown class constructor at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.sites().iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate class constructor or resume at {entry:#x}"
        );
        let body = site.body();
        ensure!(
            x.bytes_at(entry, body.len())? == body.as_slice(),
            "unexpected class constructor at {entry:#x}"
        );
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            site.enter(cpu, &mut ctx.memory())
        });
        dispatch.implement_resumes(entry, site.sites(), move |cpu, ctx, pc| {
            site.resume(pc, cpu, &mut ctx.memory())
        });
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
