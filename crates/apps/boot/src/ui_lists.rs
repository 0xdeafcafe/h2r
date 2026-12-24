//! Fixed-row list handler constructors from the retail UI (list in ESI, the
//! player on the stack, `ret 4`). Each runs the list base constructor,
//! constructs its embedded item widgets, fills in the embedded data source,
//! makes its "… list" datum array, adds one datum a row and registers the
//! data source with the list. Every callee stays a guest call with its
//! retail return address, which hooks on the datum array read.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{logic_flags, sub_flags};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:ui_list";
pub(crate) const NAME: &str = "UI list constructor";

/// The list handler base constructor (list in EAX, `ret 4`).
const BASE: u32 = 0x24bb00;
/// The vector constructor iterator (array, size, count, constructor).
const VECTOR: u32 = 0x20670;
/// The item widget constructor, passed to [`VECTOR`].
const ITEM_CTOR: u32 = 0x24abae;
/// The datum array constructor (count in EAX, `ret 8`: name, datum size).
const DATA_NEW: u32 = 0x1a480d;
/// `data_make_valid` (array in EAX).
const VALID: u32 = 0x16b790;
/// `datum_new` (array in EDX, handle in EAX).
const DATUM_NEW: u32 = 0x16b840;
/// Attaches the data source (EDX) to the list (ECX).
const ATTACH: u32 = 0x22f4cd;
/// The data source's vtable.
const SOURCE: u32 = 0x45bdb0;
const ITEM_SIZE: u32 = 0x80;
const DATUM_SIZE: u32 = 4;

/// Where a body differs from the common one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shape {
    /// The row counter is EBX. The listed bytes are zeroed with the data
    /// source.
    Plain(&'static [u32]),
    /// An EBP frame: the row counter is the argument slot, and the byte at
    /// `list+0x1a0` is cleared after the source is attached.
    Framed,
    /// Each new datum's word at `+2` is cleared.
    ClearRows,
    /// The items start at `list+0x8c`, after a cleared dword.
    ClearFirst,
}

use Shape::{ClearFirst, ClearRows, Framed, Plain};

struct Site {
    entry: u32,
    /// Body length and [`emit::fnv64`] of the whole body.
    len: usize,
    hash: u64,
    items: u32,
    rows: u32,
    vtable: u32,
    /// Offset of the embedded data source.
    source: u32,
    name: u32,
    /// The data source's row callback.
    callback: u32,
    /// The return addresses of the calls to [`BASE`], [`VECTOR`],
    /// [`DATA_NEW`], [`VALID`], [`DATUM_NEW`] and [`ATTACH`].
    resumes: [u32; 6],
    shape: Shape,
}

#[allow(clippy::too_many_arguments)]
const fn site(
    entry: u32,
    len: usize,
    hash: u64,
    items: u32,
    rows: u32,
    vtable: u32,
    source: u32,
    name: u32,
    callback: u32,
    offsets: [u32; 6],
    shape: Shape,
) -> Site {
    let mut resumes = offsets;
    let mut i = 0;
    while i < resumes.len() {
        resumes[i] += entry;
        i += 1;
    }
    Site {
        entry,
        len,
        hash,
        items,
        rows,
        vtable,
        source,
        name,
        callback,
        resumes,
        shape,
    }
}

// Entry, length, digest, items, rows, vtable, data source, array name, row
// callback, call return offsets and shape, in address order.
#[rustfmt::skip]
static SITES: &[Site] = &[
    site(0x2304d2, 161, 0x3b12_69f8_5b7c_ca35, 2, 2, 0x458988, 0x188, 0x4589e0, 0x2305d0, [0xf, 0x2d, 0x5d, 0x65, 0x78, 0x93], Framed),
    site(0x230738, 144, 0xa1ef_7216_bb7f_232c, 5, 5, 0x458a70, 0x308, 0x458b38, 0x230827, [0xd, 0x2b, 0x5b, 0x63, 0x73, 0x89], Plain(&[])),
    site(0x230ea2, 143, 0x9c81_f29d_0921_1e1f, 4, 4, 0x458b48, 0x288, 0x458c80, 0x230f92, [0xd, 0x2b, 0x5a, 0x62, 0x72, 0x88], Plain(&[])),
    site(0x2b4b43, 143, 0xed1f_e651_0cee_ceb5, 4, 4, 0x45b8d8, 0x288, 0x45b930, 0x2b4c45, [0xd, 0x2b, 0x5a, 0x62, 0x72, 0x88], Plain(&[])),
    site(0x2b74c3, 160, 0xdbdd_6d97_9478_e913, 6, 6, 0x45bdb8, 0x388, 0x45be10, 0x2b75e8, [0xd, 0x2b, 0x5b, 0x63, 0x73, 0x99], ClearRows),
    site(0x2b7900, 144, 0x3fc1_4c41_3f70_8ba4, 6, 6, 0x45bea0, 0x388, 0x45bfd8, 0x2b79f9, [0xd, 0x2b, 0x5b, 0x63, 0x73, 0x89], Plain(&[])),
    site(0x2ba6ae, 150, 0x913c_64f6_3b6c_15d5, 3, 3, 0x45c468, 0x20c, 0x45c4c0, 0x2ba7e3, [0xd, 0x33, 0x61, 0x69, 0x79, 0x8f], ClearFirst),
    site(0x2c5b35, 144, 0x8e3d_1ba5_ff05_b088, 2, 2, 0x45cb58, 0x188, 0x45cbb0, 0x2c5c63, [0xd, 0x2b, 0x5b, 0x63, 0x73, 0x89], Plain(&[])),
    site(0x2c5d34, 150, 0xb82d_76ff_06db_03c1, 2, 2, 0x45cbd0, 0x18c, 0x45cc28, 0x2c5e42, [0xd, 0x2b, 0x61, 0x69, 0x79, 0x8f], Plain(&[0x188])),
    site(0x2c5ea7, 149, 0xe422_5e03_1706_f154, 4, 4, 0x45cc38, 0x28c, 0x45cc90, 0x2c5fab, [0xd, 0x2b, 0x60, 0x68, 0x78, 0x8e], Plain(&[0x288])),
    site(0x2c61ce, 150, 0xf013_0f59_1b7f_ba21, 4, 10, 0x45cd20, 0x28c, 0x45cd78, 0x2c630e, [0xd, 0x2b, 0x61, 0x69, 0x79, 0x8f], Plain(&[0x288])),
    site(0x2c635b, 150, 0x156a_647a_56c7_5e7c, 2, 2, 0x45ce38, 0x18c, 0x45cd9c, 0x2c6431, [0xd, 0x2b, 0x61, 0x69, 0x79, 0x8f], Plain(&[0x188])),
    site(0x2c661f, 150, 0xdcf3_37c3_df3d_c97e, 2, 2, 0x45ce38, 0x18c, 0x45ce90, 0x2c66b5, [0xd, 0x2b, 0x61, 0x69, 0x79, 0x8f], Plain(&[0x188])),
    site(0x2c6701, 150, 0x80af_562a_6036_413e, 2, 2, 0x45ceb0, 0x18c, 0x45cf08, 0x2c67d7, [0xd, 0x2b, 0x61, 0x69, 0x79, 0x8f], Plain(&[0x188])),
    site(0x2c84b8, 144, 0x85ec_de84_3eae_0168, 6, 6, 0x45d240, 0x388, 0x45d298, 0x2c8719, [0xd, 0x2b, 0x5b, 0x63, 0x73, 0x89], Plain(&[])),
    site(0x2c8b65, 144, 0x6b60_eea3_a43c_c9f4, 7, 7, 0x45d478, 0x408, 0x45d4d0, 0x2c8cfc, [0xd, 0x2b, 0x5b, 0x63, 0x73, 0x89], Plain(&[])),
    site(0x2c8ded, 144, 0xd8a2_4ae6_62e2_959a, 3, 3, 0x45d4f0, 0x208, 0x45d548, 0x2c8ef5, [0xd, 0x2b, 0x5b, 0x63, 0x73, 0x89], Plain(&[])),
    site(0x2c9c12, 155, 0xb160_adf3_6a71_b0c9, 4, 4, 0x45d688, 0x288, 0x45d6e0, 0x2c9d38, [0xd, 0x2b, 0x66, 0x6e, 0x7e, 0x94], Plain(&[0x2a0, 0x2a1])),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

/// The callees, and the code pointers the bodies hand to them.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    [BASE, VECTOR, ITEM_CTOR, DATA_NEW, VALID, DATUM_NEW, ATTACH]
        .into_iter()
        .chain(SITES.iter().map(|s| s.callback))
}

impl Site {
    /// Accept only the whole pinned body.
    fn bind(&self, bytes: &[u8]) -> bool {
        bytes.len() == self.len && emit::fnv64(bytes) == self.hash
    }

    /// From the entry to the base constructor.
    fn enter(&self, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
        if self.shape == Framed {
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = cpu.esp;
        }
        push(cpu, mem, cpu.ebx)?;
        push(cpu, mem, cpu.edi)?;
        // The player, the only stack argument.
        let player = if self.shape == Framed {
            mem.u32(cpu.ebp.wrapping_add(8))?
        } else {
            mem.u32(cpu.esp.wrapping_add(0xc))?
        };
        push(cpu, mem, player)?;
        cpu.eax = cpu.esi;
        mem.call(cpu, BASE, self.resumes[0])
    }

    fn resume(
        &self,
        pc: u32,
        cpu: &mut CpuAbi,
        mem: &mut Guest,
    ) -> Result<TransferAbi, GuestFault> {
        let [based, built, made, valid, added, attached] = self.resumes;
        if pc == based {
            self.items(cpu, mem)?;
            mem.call(cpu, VECTOR, built)
        } else if pc == built {
            self.data_source(cpu, mem)?;
            mem.call(cpu, DATA_NEW, made)
        } else if pc == made {
            mem.set_u32(cpu.esi.wrapping_add(0x70), cpu.eax)?;
            mem.call(cpu, VALID, valid)
        } else if pc == valid {
            let count = self.count(cpu, mem)?;
            sub_flags(cpu, count, cpu.ebx, 32);
            if self.shape == Framed {
                mem.set_u32(cpu.ebp.wrapping_add(8), cpu.ebx)?;
            }
            if count as i32 > cpu.ebx as i32 {
                self.add_row(cpu, mem)
            } else {
                self.attach(cpu, mem)
            }
        } else if pc == added {
            self.next_row(cpu, mem)
        } else {
            debug_assert_eq!(pc, attached);
            self.leave(cpu, mem)
        }
    }

    /// The item widgets' constructor arguments, and the list's vtable.
    fn items(&self, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
        push(cpu, mem, ITEM_CTOR)?;
        push(cpu, mem, self.items)?;
        push(cpu, mem, ITEM_SIZE)?;
        let first = if self.shape == ClearFirst { 0x8c } else { 0x88 };
        cpu.eax = cpu.esi.wrapping_add(first);
        if self.shape == ClearFirst {
            cpu.ebx = 0;
            logic_flags(cpu, 0);
        }
        push(cpu, mem, cpu.eax)?;
        mem.set_u32(cpu.esi, self.vtable)?;
        if self.shape == ClearFirst {
            mem.set_u32(cpu.esi.wrapping_add(0x88), cpu.ebx)?;
        }
        Ok(())
    }

    fn data_source(&self, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
        push(cpu, mem, DATUM_SIZE)?;
        cpu.edi = cpu.esi.wrapping_add(self.source);
        // ClearFirst keeps the EBX it cleared before the items.
        if self.shape != ClearFirst {
            cpu.ebx = 0;
            logic_flags(cpu, 0);
        }
        for offset in [8, 4, 0xc] {
            mem.set_u32(cpu.edi.wrapping_add(offset), cpu.ebx)?;
        }
        mem.set_u32(cpu.edi, SOURCE)?;
        mem.set_u32(cpu.edi.wrapping_add(0x10), cpu.esi)?;
        mem.set_u32(cpu.edi.wrapping_add(0x14), self.callback)?;
        if let Plain(zeroed) = self.shape {
            for &offset in zeroed {
                mem.set_u8(cpu.esi.wrapping_add(offset), cpu.ebx as u8)?;
            }
        }
        cpu.eax = self.rows;
        push(cpu, mem, self.name)
    }

    /// The array's row count, with the array left in EAX.
    fn count(&self, cpu: &mut CpuAbi, mem: &Guest) -> Result<u32, GuestFault> {
        cpu.eax = mem.u32(cpu.esi.wrapping_add(0x70))?;
        mem.u32(cpu.eax.wrapping_add(0x20))
    }

    fn add_row(&self, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
        cpu.edx = mem.u32(cpu.esi.wrapping_add(0x70))?;
        mem.call(cpu, DATUM_NEW, self.resumes[4])
    }

    fn next_row(&self, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
        if self.shape == ClearRows {
            cpu.ecx = mem.u32(cpu.esi.wrapping_add(0x70))?;
            cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
            cpu.eax &= 0xffff;
            let word = cpu.ecx.wrapping_add(cpu.eax * 4).wrapping_add(2);
            mem.write(word, (cpu.ebx as u16).to_le_bytes())?;
        }
        let (index, count) = if self.shape == Framed {
            let slot = cpu.ebp.wrapping_add(8);
            let next = mem.u32(slot)?.wrapping_add(1);
            mem.set_u32(slot, next)?;
            cpu.eax = mem.u32(cpu.esi.wrapping_add(0x70))?;
            cpu.ecx = mem.u32(slot)?;
            (cpu.ecx, mem.u32(cpu.eax.wrapping_add(0x20))?)
        } else {
            cpu.eax = mem.u32(cpu.esi.wrapping_add(0x70))?;
            cpu.ebx = cpu.ebx.wrapping_add(1);
            (cpu.ebx, mem.u32(cpu.eax.wrapping_add(0x20))?)
        };
        sub_flags(cpu, index, count, 32);
        if (index as i32) < count as i32 {
            self.add_row(cpu, mem)
        } else {
            self.attach(cpu, mem)
        }
    }

    fn attach(&self, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
        cpu.ecx = cpu.esi.wrapping_add(0x84);
        cpu.edx = cpu.edi;
        mem.call(cpu, ATTACH, self.resumes[5])
    }

    fn leave(&self, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
        cpu.edi = pop(cpu, mem)?;
        if self.shape == Framed {
            mem.set_u8(cpu.esi.wrapping_add(0x1a0), cpu.ebx as u8)?;
        }
        cpu.eax = cpu.esi;
        cpu.ebx = pop(cpu, mem)?;
        if self.shape == Framed {
            cpu.ebp = pop(cpu, mem)?;
        }
        mem.ret(cpu, 4)
    }
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown UI list constructor at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate UI list constructor or resume at {entry:#x}"
        );
        ensure!(
            site.bind(x.bytes_at(entry, site.len)?),
            "unexpected UI list constructor at {entry:#x}"
        );
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            site.enter(cpu, &mut ctx.memory())
        });
        dispatch.implement_resumes(entry, &site.resumes, move |cpu, ctx, pc| {
            site.resume(pc, cpu, &mut ctx.memory())
        });
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
