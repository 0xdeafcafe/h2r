//! Scalar deleting destructors reached through a vtable. Destruction and
//! release both return to the original stack. The caller's flag is read
//! after destruction and bit zero alone requests release.
use anyhow::{Result, ensure};
use emit::pruned::Root;
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:deleting";
pub(crate) const NAME: &str = "Scalar deleting destructor";
const DELETE: u32 = 0x321379;
const SYSTEM: u32 = 0x480118;

struct Site {
    entry: u32,
    destructor: u32,
    size: usize,
    resumes: [u32; 2],
}

/// Body length of the one layout with `mov eax, esi` before the call.
const VIA_EAX_SIZE: usize = 30;
/// The prefix saves ESI or EDI and copies ECX into it. The EAX
/// variant also copies ESI into EAX before the relative call.
const PREFIX: u32 = 3;
const PREFIX_EAX: u32 = 5;
const CALL: u32 = 5;
/// The epilogue returns the saved pointer, restores ESI or EDI and pops four bytes.
const EPILOGUE: u32 = 6;
/// Plain delete also pops its argument into ECX after the call.
const POP_ARGUMENT: u32 = 1;

// Resume points are derived from the body length: sizes up to
// `VIA_EAX_SIZE` release through plain delete, longer ones through the
// pool. `bind` checks the bytes at these offsets and the tests lock them.
const fn site(entry: u32, destructor: u32, size: usize) -> Site {
    let end = entry + size as u32;
    let prefix = if size == VIA_EAX_SIZE { PREFIX_EAX } else { PREFIX };
    let destroy = entry + prefix + CALL;
    let release = end - EPILOGUE - if size <= VIA_EAX_SIZE { POP_ARGUMENT } else { 0 };
    Site {
        entry,
        destructor,
        size,
        resumes: [destroy, release],
    }
}

// Entry, destructor and complete body length, in address order.
static SITES: &[Site] = &[
    site(0x147494, 0x2b2877, 30),
    site(0x1475a9, 0x232519, 30),
    site(0x18f3d4, 0x18f40e, 28),
    site(0x18f517, 0x18f533, 28),
    site(0x19b895, 0x19b8d0, 28),
    site(0x19ba48, 0x19ba66, 30),
    site(0x19bbd9, 0x19bbf7, 30),
    site(0x1a2e63, 0x1a2e7f, 28),
    site(0x1c24a0, 0x2de7b0, 37),
    site(0x1c5970, 0x1c5910, 40),
    site(0x1ea930, 0x1eb4c0, 40),
    site(0x1eb320, 0x1eb350, 40),
    site(0x1eb3b0, 0x2df680, 40),
    site(0x1eb3e0, 0x2fc420, 40),
    site(0x1eb410, 0x1eb440, 40),
    site(0x1ee530, 0x1ee560, 40),
    site(0x22f1b2, 0x22f1ce, 28),
    site(0x230573, 0x1474b2, 30),
    site(0x23071a, 0x2326a7, 30),
    site(0x230e2f, 0x230e83, 30),
    site(0x23113d, 0x23115b, 30),
    site(0x23133f, 0x231393, 30),
    site(0x231425, 0x231479, 30),
    site(0x2317d2, 0x231826, 30),
    site(0x2318a0, 0x2318bc, 28),
    site(0x231a5d, 0x231a7b, 30),
    site(0x231e40, 0x14750b, 28),
    site(0x231f18, 0x231f36, 30),
    site(0x232091, 0x2320af, 30),
    site(0x2325a7, 0x2bb4bd, 30),
    site(0x233289, 0x2332bc, 30),
    site(0x233ce9, 0x2332a7, 30),
    site(0x234509, 0x233319, 30),
    site(0x237623, 0x19b8b1, 28),
    site(0x237958, 0x237976, 30),
    site(0x249f85, 0x18f3f0, 30),
    site(0x24aec6, 0x24aee4, 30),
    site(0x24b519, 0x24b537, 30),
    site(0x24bb44, 0x1474e8, 28),
    site(0x24fb86, 0x24fba2, 28),
    site(0x251497, 0x2514b5, 30),
    site(0x251a73, 0x251a91, 30),
    site(0x252280, 0x25229e, 30),
    site(0x252c0a, 0x252c28, 30),
    site(0x253268, 0x253286, 30),
    site(0x2acb48, 0x2acc9c, 28),
    site(0x2b13fe, 0x2b1452, 30),
    site(0x2b19a1, 0x2b19bd, 28),
    site(0x2b1a82, 0x2b1a9e, 28),
    site(0x2b1c61, 0x2b1cb5, 30),
    site(0x2b1eb0, 0x230e4d, 30),
    site(0x2b2494, 0x23135d, 30),
    site(0x2b2abb, 0x231443, 30),
    site(0x2b2dfd, 0x2316d0, 28),
    site(0x2b2e9f, 0x2b2ebd, 30),
    site(0x2b3a0a, 0x2317f0, 30),
    site(0x2b4688, 0x2b8bf0, 30),
    site(0x2b4789, 0x2b2902, 30),
    site(0x2b49c8, 0x2324e3, 30),
    site(0x2b4bd2, 0x2325c5, 30),
    site(0x2b52b7, 0x232671, 30),
    site(0x2b53ea, 0x2b53a7, 28),
    site(0x2b547f, 0x2b549d, 30),
    site(0x2b61b2, 0x2b6301, 28),
    site(0x2b7563, 0x2376c8, 30),
    site(0x2b778a, 0x2376fe, 30),
    site(0x2b781e, 0x2b7872, 30),
    site(0x2b7c6a, 0x2b7c86, 28),
    site(0x2b8186, 0x2b81a4, 30),
    site(0x2b85a6, 0x2b85c4, 30),
    site(0x2b8670, 0x2b862d, 30),
    site(0x2b86c7, 0x2b86e5, 30),
    site(0x2b8cb1, 0x2b83a5, 30),
    site(0x2ba744, 0x2ba762, 30),
    site(0x2bab6f, 0x2bab8d, 30),
    site(0x2bb384, 0x2bb3d8, 30),
    site(0x2bb731, 0x2b783c, 30),
    site(0x2bbb3a, 0x2bbb58, 30),
    site(0x2c4fd7, 0x2b141c, 30),
    site(0x2c573b, 0x2b1c7f, 30),
    site(0x2c5dca, 0x2b488c, 30),
    site(0x2c6a81, 0x2c6a3a, 30),
    site(0x2c72bd, 0x2c72db, 30),
    site(0x2c7b29, 0x2c7b47, 30),
    site(0x2c7e8d, 0x2c7eab, 30),
    site(0x2c883c, 0x1473d0, 28),
    site(0x2c8936, 0x2c8a7a, 30),
    site(0x2c8b32, 0x2c8b50, 30),
    site(0x2c918f, 0x2c91ad, 30),
    site(0x2c9a3a, 0x2bb3a2, 30),
    site(0x2c9e4b, 0x2c9e9f, 30),
    site(0x2c9f55, 0x2c9e69, 30),
    site(0x2d72c0, 0x2d72f0, 40),
    site(0x2d7670, 0x2d76a0, 40),
    site(0x2d7720, 0x318970, 40),
    site(0x2d7960, 0x2d7990, 40),
    site(0x2d7ba0, 0x2d7bd0, 40),
    site(0x2d84e0, 0x2d8510, 40),
    site(0x2d8960, 0x2d88a0, 40),
    site(0x2d90b0, 0x2d8e70, 40),
    site(0x2d97a0, 0x3192b0, 40),
    site(0x2d9bd0, 0x2d9b40, 40),
    site(0x2d9ed0, 0x2d9e40, 40),
    site(0x2da270, 0x318970, 40),
    site(0x2dbf90, 0x2dbc40, 40),
    site(0x2dc190, 0x2dc1c0, 40),
    site(0x2e5960, 0x2e4ff0, 40),
    site(0x2e6160, 0x2e6080, 40),
    site(0x2e7a50, 0x2e6390, 37),
    site(0x2e7a80, 0x2e6380, 37),
    site(0x2e8e60, 0x2e8c80, 40),
    site(0x2e8f80, 0x2e8fb0, 40),
    site(0x2e95a0, 0x2e9530, 40),
    site(0x2eca20, 0x2ec820, 40),
    site(0x2ecb40, 0x2ecb70, 40),
    site(0x2ee070, 0x2ede70, 40),
    site(0x2ee190, 0x2ee1c0, 40),
    site(0x2f4380, 0x318970, 40),
    site(0x2f9500, 0x2f9380, 40),
    site(0x2f9620, 0x2f9650, 40),
    site(0x2fb8e0, 0x2ebae0, 40),
    site(0x30b450, 0x315950, 40),
    site(0x30b590, 0x30b3a0, 40),
    site(0x30b5c0, 0x30b510, 40),
    site(0x30bc10, 0x30bb90, 40),
    site(0x30c0b0, 0x30bf50, 40),
    site(0x30c3b0, 0x318970, 40),
    site(0x30c610, 0x30c640, 37),
    site(0x30c730, 0x30c760, 40),
    site(0x30cea0, 0x318970, 40),
    site(0x30f2a0, 0x30dc80, 37),
    site(0x3110d0, 0x310a70, 40),
    site(0x311570, 0x311410, 40),
    site(0x3127d0, 0x30b700, 40),
    site(0x3146e0, 0x0dc370, 40),
    site(0x319190, 0x3190a0, 40),
    site(0x3192d0, 0x3192b0, 40),
    site(0x31a710, 0x31a740, 40),
    site(0x31a890, 0x318970, 40),
    site(0x3202ea, 0x3202df, 28),
    site(0x322efa, 0x322ed7, 28),
    site(0x322f5c, 0x322f16, 28),
    site(0x372730, 0x372680, 40),
    site(0x3727d0, 0x372800, 40),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

pub(crate) fn targets() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.destructor).chain([DELETE])
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Release {
    Delete,
    Pool { class: u32, size: Option<u32> },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Body {
    edi: bool,
    via_eax: bool,
    release: Release,
}

impl Site {
    fn bind(&self, bytes: &[u8]) -> Option<Body> {
        if bytes.len() != self.size {
            return None;
        }
        let call = (self.resumes[0] - self.entry - CALL) as usize;
        let (prefix, rest) = bytes.split_at_checked(call)?;
        let (edi, via_eax) = match *prefix {
            [0x56, 0x8b, 0xf1] => (false, false),
            [0x56, 0x8b, 0xf1, 0x8b, 0xc6] => (false, true),
            [0x57, 0x8b, 0xf9] => (true, false),
            _ => return None,
        };
        let target =
            |rel: &[u8], ret: u32| Some(ret.wrapping_add(u32::from_le_bytes(rel.try_into().ok()?)));
        if rest[0] != 0xe8 || target(&rest[1..5], self.resumes[0])? != self.destructor {
            return None;
        }
        let tail = if edi {
            [0x8b, 0xc7, 0x5f]
        } else {
            [0x8b, 0xc6, 0x5e]
        };
        let branch = rest[5..]
            .strip_prefix(&[0xf6, 0x44, 0x24, 8, 1, 0x74])?
            .strip_suffix(&[0xc2, 4, 0])?
            .strip_suffix(&tail)?;
        let (&len, body) = branch.split_first()?;
        if usize::from(len) != body.len() {
            return None;
        }
        let release = match *body {
            [reg, 0xe8, _, _, _, _, 0x59] if reg == if edi { 0x57 } else { 0x56 } => {
                if target(&body[2..6], self.resumes[1])? != DELETE {
                    return None;
                }
                Release::Delete
            }
            [
                0x8b,
                0x0d,
                0x18,
                1,
                0x48,
                0,
                0x8b,
                1,
                0x6a,
                class,
                0x6a,
                size,
                0x56,
                0xff,
                0x50,
                0x14,
            ] if !edi => Release::Pool {
                class: class as i8 as u32,
                size: Some(size as i8 as u32),
            },
            [
                0x0f,
                0xb7,
                0x56,
                4,
                0x8b,
                0x0d,
                0x18,
                1,
                0x48,
                0,
                0x8b,
                1,
                0x6a,
                class,
                0x52,
                0x56,
                0xff,
                0x50,
                0x14,
            ] if !edi => Release::Pool {
                class: class as i8 as u32,
                size: None,
            },
            _ => return None,
        };
        Some(Body {
            edi,
            via_eax,
            release,
        })
    }
}

fn push(cpu: &mut CpuAbi, mem: &mut Guest, word: u32) -> Result<(), GuestFault> {
    let addr = cpu.esp.wrapping_sub(4);
    mem.set_u32(addr, word)?;
    cpu.esp = addr;
    Ok(())
}

impl Body {
    fn destroy(
        self,
        site: &Site,
        cpu: &mut CpuAbi,
        mem: &mut Guest,
    ) -> Result<TransferAbi, GuestFault> {
        if self.edi {
            push(cpu, mem, cpu.edi)?;
            cpu.edi = cpu.ecx;
        } else {
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.ecx;
        }
        if self.via_eax {
            cpu.eax = cpu.ecx;
        }
        mem.call(cpu, site.destructor, site.resumes[0])
    }

    fn resume(
        self,
        site: &Site,
        pc: u32,
        cpu: &mut CpuAbi,
        mem: &mut Guest,
    ) -> Result<TransferAbi, GuestFault> {
        let object = if self.edi { cpu.edi } else { cpu.esi };
        if pc == site.resumes[0] {
            let delete = mem.u8(cpu.esp.wrapping_add(8))? & 1;
            engine::sim_native::logic_flags(cpu, u32::from(delete));
            if delete != 0 {
                let target = match self.release {
                    Release::Delete => {
                        push(cpu, mem, object)?;
                        DELETE
                    }
                    Release::Pool { class, size } => {
                        let amount = match size {
                            Some(n) => n,
                            None => {
                                cpu.edx = u32::from(u16::from_le_bytes(
                                    mem.read(object.wrapping_add(4))?,
                                ));
                                cpu.edx
                            }
                        };
                        cpu.ecx = mem.u32(SYSTEM)?;
                        cpu.eax = mem.u32(cpu.ecx)?;
                        push(cpu, mem, class)?;
                        push(cpu, mem, amount)?;
                        push(cpu, mem, object)?;
                        mem.u32(cpu.eax.wrapping_add(0x14))?
                    }
                };
                return mem.call(cpu, target, site.resumes[1]);
            }
        } else if self.release == Release::Delete {
            cpu.ecx = mem.u32(cpu.esp)?;
            cpu.esp = cpu.esp.wrapping_add(4);
        }
        cpu.eax = object;
        let saved = mem.u32(cpu.esp)?;
        if self.edi {
            cpu.edi = saved;
        } else {
            cpu.esi = saved;
        }
        cpu.esp = cpu.esp.wrapping_add(4);
        mem.ret(cpu, 4)
    }
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown deleting destructor at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate destructor or resume at {entry:#x}"
        );
        let body = site
            .bind(x.bytes_at(entry, site.size)?)
            .ok_or_else(|| anyhow::anyhow!("unexpected deleting destructor at {entry:#x}"))?;
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            body.destroy(site, cpu, &mut ctx.memory())
        });
        dispatch.implement_resumes(entry, &site.resumes, move |cpu, ctx, pc| {
            body.resume(site, pc, cpu, &mut ctx.memory())
        });
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
