//! Retail leaf methods of one operation and a return: load a field or a
//! global, store a class's vtable, or nothing. None changes a flag or calls.
//! See docs/recompiler/emit/lift-pruning.md.

use anyhow::{Result, ensure};
use emit::pruned::Root;
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:simple_method";
pub(crate) const NAME: &str = "Simple method";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Width {
    /// AL or AX: the load keeps the rest of EAX.
    Byte,
    Word,
    Dword,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Op {
    /// `mov al/eax, [ecx + offset]`.
    Field {
        offset: u32,
        width: Width,
    },
    /// `mov ax/eax, [addr]`.
    Global {
        addr: u32,
        width: Width,
    },
    /// `mov [ecx], vtable`, after `mov eax, ecx` when it returns `this`.
    Vtable {
        vtable: u32,
        returns_this: bool,
    },
    Nothing,
}

#[derive(Clone, Copy, Debug)]
struct Site {
    entry: u32,
    op: Op,
    /// Argument bytes the return pops.
    pop: u16,
}

const fn site(entry: u32, op: Op, pop: u16) -> Site {
    Site { entry, op, pop }
}

const fn byte(entry: u32, offset: u32) -> Site {
    let width = Width::Byte;
    site(entry, Op::Field { offset, width }, 0)
}

const fn dword(entry: u32, offset: u32) -> Site {
    let width = Width::Dword;
    site(entry, Op::Field { offset, width }, 0)
}

const fn global(entry: u32, addr: u32, width: Width, pop: u16) -> Site {
    site(entry, Op::Global { addr, width }, pop)
}

const fn vtable(entry: u32, vtable: u32, returns_this: bool) -> Site {
    let op = Op::Vtable {
        vtable,
        returns_this,
    };
    site(entry, op, 0)
}

const fn empty(entry: u32, pop: u16) -> Site {
    site(entry, Op::Nothing, pop)
}

// In address order.
#[rustfmt::skip]
const SITES: &[Site] = &[
    global(0x046220, 0x480118, Width::Dword, 0),
    empty(0x09cee0, 12),
    byte(0x1473c9, 0x5f4),
    dword(0x183d90, 0x0c),
    global(0x1b2300, 0x46fbe4, Width::Word, 8),
    global(0x1b2d90, 0x46fbe4, Width::Word, 12),
    global(0x1bced0, 0x46fbe8, Width::Word, 12),
    global(0x1c20f0, 0x47ffa8, Width::Word, 4),
    dword(0x23012c, 0x74),
    dword(0x230130, 0x78),
    dword(0x253aee, 0x70),
    vtable(0x2777f0, 0x45a77c, false),
    global(0x2d1529, 0x55f148, Width::Dword, 0),
    dword(0x2d95d0, 0x08),
    vtable(0x2e6380, 0x453b70, false),
    vtable(0x2e6390, 0x455580, false),
    dword(0x2fc1a0, 0x10),
    dword(0x30c170, 0x38),
    dword(0x30c180, 0xc0),
    dword(0x30c190, 0x250),
    vtable(0x30c640, 0x41387c, false),
    vtable(0x318970, 0x452c30, false),
    vtable(0x31b9b0, 0x415340, false),
    vtable(0x329d20, 0x41661c, true),
    vtable(0x329e10, 0x41661c, false),
    empty(0x3361a4, 0),
    dword(0x40b12a, 0x1c),
    byte(0x40b13b, 0x02),
    global(0x40b223, 0x48416c, Width::Dword, 0),
    dword(0x40b29f, 0x14),
];

impl Site {
    /// The only body this site stands for, as the compiler encodes it.
    fn code(self) -> Vec<u8> {
        let mut code = Vec::with_capacity(9);
        match self.op {
            Op::Field { offset, width } => {
                code.extend_from_slice(match width {
                    Width::Byte => &[0x8a],
                    Width::Word => &[0x66, 0x8b],
                    Width::Dword => &[0x8b],
                });
                match i8::try_from(offset as i32) {
                    Ok(short) => code.extend([0x41, short as u8]),
                    Err(_) => {
                        code.push(0x81);
                        code.extend(offset.to_le_bytes());
                    }
                }
            }
            Op::Global { addr, width } => {
                code.extend_from_slice(match width {
                    Width::Byte => &[0xa0],
                    Width::Word => &[0x66, 0xa1],
                    Width::Dword => &[0xa1],
                });
                code.extend(addr.to_le_bytes());
            }
            Op::Vtable {
                vtable,
                returns_this,
            } => {
                code.extend_from_slice(if returns_this {
                    &[0x8b, 0xc1, 0xc7, 0x00]
                } else {
                    &[0xc7, 0x01]
                });
                code.extend(vtable.to_le_bytes());
            }
            Op::Nothing => {}
        }
        if self.pop == 0 {
            code.push(0xc3);
        } else {
            code.push(0xc2);
            code.extend(self.pop.to_le_bytes());
        }
        code
    }

    // A faulting access leaves ESP and, for a load, EAX as they were.
    fn run(self, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
        match self.op {
            Op::Field { offset, width } => {
                let at = cpu.ecx.wrapping_add(offset);
                load(cpu, mem, at, width)?;
            }
            Op::Global { addr, width } => load(cpu, mem, addr, width)?,
            Op::Vtable {
                vtable,
                returns_this,
            } => {
                // Before the store: a faulting store leaves EAX as retail does.
                if returns_this {
                    cpu.eax = cpu.ecx;
                }
                mem.set_u32(cpu.ecx, vtable)?;
            }
            Op::Nothing => {}
        }
        mem.ret(cpu, self.pop.into())
    }
}

fn load(cpu: &mut CpuAbi, mem: &Guest, at: u32, width: Width) -> Result<(), GuestFault> {
    cpu.eax = match width {
        Width::Byte => cpu.eax & !0xff | u32::from(mem.u8(at)?),
        Width::Word => cpu.eax & !0xffff | u32::from(u16::from_le_bytes(mem.read(at)?)),
        Width::Dword => mem.u32(at)?,
    };
    Ok(())
}

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

/// These methods call and jump to nothing.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    std::iter::empty()
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|root| root.feature == FEATURE) {
        let entry = root.entry;
        let site = *SITES
            .iter()
            .find(|s| s.entry == entry)
            .ok_or_else(|| anyhow::anyhow!("unknown simple method at {entry:#x}"))?;
        ensure!(
            dispatch.override_name(entry).is_none(),
            "duplicate simple method at {entry:#x}"
        );
        let code = site.code();
        ensure!(
            x.bytes_at(entry, code.len())? == code,
            "unexpected simple method at {entry:#x}"
        );
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            site.run(cpu, &mut ctx.memory())
        });
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
