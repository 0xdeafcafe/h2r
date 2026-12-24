//! Screen constructors from the retail UI. Each passes its screen id, the
//! three constructor arguments and its embedded list to the shared screen
//! constructor (`0x230451`, screen in EAX, `ret 0x14`), writes its vtable,
//! runs the list's constructor and stores a few members.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::push;
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::logic_flags;
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:ui_constructor";
pub(crate) const NAME: &str = "UI screen constructor";
/// The shared screen-with-list constructor.
const SCREEN: u32 = 0x230451;

/// A member store, at an offset from the screen.
#[derive(Debug, Clone, Copy)]
enum Store {
    /// `mov byte [edi+off], imm8`.
    Byte(u32, u8),
    /// `mov byte [edi+off], bl`.
    Bl(u32),
    /// `mov dword [edi+off], ebx`.
    Ebx(u32),
    /// `and dword [edi+off], 0`.
    Zero32(u32),
    /// `and word [edi+off], 0`.
    Zero16(u32),
    /// `or dword [edi+off], -1`.
    Ones32(u32),
}

use Store::{Bl, Byte, Ebx, Ones32, Zero16, Zero32};

struct Site {
    entry: u32,
    /// Offset of the embedded list.
    list: u32,
    id: u32,
    vtable: u32,
    /// The list's constructor.
    build: u32,
    /// The list constructor takes EBX as a second argument.
    takes_ebx: bool,
    /// Stores before the vtable, between it and the list constructor, and
    /// after that call.
    early: &'static [Store],
    mid: &'static [Store],
    late: &'static [Store],
    /// Where the two calls return to.
    resumes: [u32; 2],
}

#[allow(clippy::too_many_arguments)]
const fn site(
    entry: u32,
    list: u32,
    id: u32,
    vtable: u32,
    build: u32,
    takes_ebx: bool,
    early: &'static [Store],
    mid: &'static [Store],
    late: &'static [Store],
) -> Site {
    let id_push = if id as i32 >= -128 && id as i32 <= 127 {
        2
    } else {
        5
    };
    // 22 bytes up to the screen id, then the first call.
    let first = entry + 22 + id_push + 5;
    // The list argument, the stores, the vtable write and the second call.
    let argument = if takes_ebx { 5 } else { 4 };
    let second = first + argument + encoded_len(early) + 6 + encoded_len(mid) + 5;
    Site {
        entry,
        list,
        id,
        vtable,
        build,
        takes_ebx,
        early,
        mid,
        late,
        resumes: [first, second],
    }
}

const fn encoded_len(stores: &[Store]) -> u32 {
    let (mut i, mut len) = (0, 0);
    while i < stores.len() {
        len += match stores[i] {
            Bl(_) | Ebx(_) => 6,
            Byte(..) | Zero32(_) | Ones32(_) => 7,
            Zero16(_) => 8,
        };
        i += 1;
    }
    len
}

// Entry, list offset, screen id, vtable, list constructor, EBX argument and
// stores, in address order.
#[rustfmt::skip]
static SITES: &[Site] = &[
    site(0x147459, 0x614, 0xcb, 0x4537b8, 0x2304d2, false, &[], &[], &[]),
    site(0x14756a, 0x614, 0x6, 0x453828, 0x230738, false, &[], &[], &[Ones32(0x934)]),
    site(0x147605, 0x614, 0xc3, 0x453898, 0x232708, false, &[], &[], &[]),
    site(0x2310f9, 0x818, 0xba, 0x458ba0, 0x230ea2, false, &[], &[Byte(0x614, 0), Zero16(0x616)], &[]),
    site(0x231304, 0x614, 0xd9, 0x458d08, 0x2b233d, false, &[], &[], &[]),
    site(0x2313ea, 0x614, 0xd8, 0x458de8, 0x2b298d, false, &[], &[], &[]),
    site(0x231df3, 0x614, 0xc8, 0x4590b8, 0x2b48c2, false, &[], &[], &[]),
    site(0x232401, 0x614, 0x2d, 0x459228, 0x2b4b43, false, &[], &[], &[]),
    site(0x2324a8, 0x614, 0xc6, 0x459338, 0x2b4ce1, false, &[], &[], &[]),
    site(0x23256c, 0x614, 0xc4, 0x459148, 0x2b4f5c, false, &[], &[], &[]),
    site(0x232639, 0x614, 0x19, 0x4591b8, 0x2b51ee, false, &[], &[], &[]),
    site(0x23768d, 0x614, 0xb2, 0x459ae8, 0x2b74c3, false, &[], &[], &[]),
    site(0x237758, 0x614, 0x26, 0x459c10, 0x2b7900, false, &[], &[], &[Byte(0x9b4, 0)]),
    site(0x24b4e7, 0x614, 0x14, 0x459fb0, 0x24ae4b, false, &[], &[], &[]),
    site(0x253221, 0x614, 0xd, 0x45a558, 0x252b72, true, &[], &[], &[Bl(0x93c), Byte(0x93d, 0), Byte(0x93e, 0)]),
    site(0x2b283f, 0x614, 0x3a, 0x45b220, 0x2c5b35, false, &[], &[], &[]),
    site(0x2b28ca, 0x614, 0x36, 0x45b290, 0x2c5d34, false, &[], &[], &[]),
    site(0x2b2955, 0x614, 0x37, 0x45b300, 0x2c5ea7, false, &[], &[], &[]),
    site(0x2b441a, 0x614, 0x2a, 0x45b7d0, 0x2c61ce, false, &[], &[], &[]),
    site(0x2b4508, 0x614, 0x2b, 0x45b708, 0x2c635b, false, &[], &[], &[]),
    site(0x2b4729, 0x614, 0x2c, 0x45b5b8, 0x2c661f, false, &[], &[], &[]),
    site(0x2b482a, 0x614, 0xb7, 0x45b698, 0x2c6701, false, &[], &[], &[]),
    site(0x2b5444, 0x614, 0xec, 0x45bb08, 0x2c6824, false, &[], &[], &[]),
    site(0x2b7752, 0x614, 0x27, 0x45be30, 0x2c84b8, false, &[], &[], &[]),
    site(0x2b77e6, 0x614, 0x2f, 0x45bef8, 0x2c8b65, false, &[], &[], &[]),
    site(0x2b78c5, 0x614, 0xf2, 0x45bf68, 0x2c8ded, false, &[], &[], &[]),
    site(0x2b8143, 0x614, 0xd7, 0x45bff8, 0x2b7b48, false, &[], &[], &[Zero32(0xa50), Byte(0xa4c, 0)]),
    site(0x2b868e, 0x614, 0x22, 0x45c228, 0x2b86fa, true, &[], &[], &[Ebx(0x8bc)]),
    site(0x2b8b71, 0x614, 0xe6, 0x45c2a8, 0x2b8c51, false, &[], &[], &[Zero32(0x8b8)]),
    site(0x2bab33, 0x618, 0xc2, 0x45c3f8, 0x2ba6ae, false, &[Zero32(0x614)], &[], &[]),
    site(0x2bb477, 0x614, 0xc, 0x45c588, 0x2c9c12, false, &[], &[], &[]),
    site(0x2c7e5b, 0x614, 0xffffffff, 0x45d140, 0x2c7ac7, false, &[], &[], &[]),
    site(0x2c8252, 0x614, 0xdf, 0x45d0d0, 0x2c7f1d, false, &[], &[], &[]),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

pub(crate) fn targets() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.build).chain([SCREEN])
}

impl Store {
    fn encode(self, code: &mut Vec<u8>) {
        let (op, offset, imm): (&[u8], u32, Option<u8>) = match self {
            Byte(o, v) => (&[0xc6, 0x87], o, Some(v)),
            Bl(o) => (&[0x88, 0x9f], o, None),
            Ebx(o) => (&[0x89, 0x9f], o, None),
            Zero32(o) => (&[0x83, 0xa7], o, Some(0)),
            Zero16(o) => (&[0x66, 0x83, 0xa7], o, Some(0)),
            Ones32(o) => (&[0x83, 0x8f], o, Some(0xff)),
        };
        code.extend_from_slice(op);
        code.extend_from_slice(&offset.to_le_bytes());
        code.extend(imm);
    }

    fn run(self, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
        let base = cpu.edi;
        let at = |offset| base.wrapping_add(offset);
        match self {
            Byte(o, v) => mem.set_u8(at(o), v),
            Bl(o) => mem.set_u8(at(o), cpu.ebx as u8),
            Ebx(o) => mem.set_u32(at(o), cpu.ebx),
            Zero32(o) => {
                // AND and OR read the word before writing it.
                mem.u32(at(o))?;
                mem.set_u32(at(o), 0)?;
                logic_flags(cpu, 0);
                Ok(())
            }
            Zero16(o) => {
                mem.read::<2>(at(o))?;
                mem.write(at(o), [0; 2])?;
                logic_flags(cpu, 0);
                Ok(())
            }
            Ones32(o) => {
                mem.u32(at(o))?;
                mem.set_u32(at(o), u32::MAX)?;
                logic_flags(cpu, u32::MAX);
                Ok(())
            }
        }
    }
}

/// `push dword [esp+off]`.
fn push_stack(cpu: &mut CpuAbi, mem: &mut Guest, off: u32) -> Result<(), GuestFault> {
    let word = mem.u32(cpu.esp.wrapping_add(off))?;
    push(cpu, mem, word)
}

/// `call rel32` to `target`, returning to `resume`.
fn rel32(code: &mut Vec<u8>, resume: u32, target: u32) {
    code.push(0xe8);
    code.extend_from_slice(&target.wrapping_sub(resume).to_le_bytes());
}

impl Site {
    /// The expected retail body.
    fn body(&self) -> Vec<u8> {
        // push esi; lea esi,[edi+list]; push esi
        let mut code = vec![0x56, 0x8d, 0xb7];
        code.extend_from_slice(&self.list.to_le_bytes());
        code.push(0x56);
        // Three stack arguments, with `mov eax, edi` after the first.
        code.extend_from_slice(&[0xff, 0x74, 0x24, 0x14, 0x8b, 0xc7]);
        code.extend_from_slice(&[0xff, 0x74, 0x24, 0x14, 0xff, 0x74, 0x24, 0x14]);
        match i8::try_from(self.id as i32) {
            Ok(id) => code.extend_from_slice(&[0x6a, id as u8]),
            Err(_) => {
                code.push(0x68);
                code.extend_from_slice(&self.id.to_le_bytes());
            }
        }
        rel32(&mut code, self.resumes[0], SCREEN);
        if self.takes_ebx {
            code.extend_from_slice(&[0x53, 0xff, 0x74, 0x24, 0x14]);
        } else {
            code.extend_from_slice(&[0xff, 0x74, 0x24, 0x10]);
        }
        self.early.iter().for_each(|s| s.encode(&mut code));
        code.extend_from_slice(&[0xc7, 0x07]);
        code.extend_from_slice(&self.vtable.to_le_bytes());
        self.mid.iter().for_each(|s| s.encode(&mut code));
        rel32(&mut code, self.resumes[1], self.build);
        self.late.iter().for_each(|s| s.encode(&mut code));
        // mov eax,edi; pop esi; ret 0xc
        code.extend_from_slice(&[0x8b, 0xc7, 0x5e, 0xc2, 0x0c, 0x00]);
        code
    }

    fn enter(&self, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
        push(cpu, mem, cpu.esi)?;
        cpu.esi = cpu.edi.wrapping_add(self.list);
        push(cpu, mem, cpu.esi)?;
        push_stack(cpu, mem, 0x14)?;
        cpu.eax = cpu.edi;
        push_stack(cpu, mem, 0x14)?;
        push_stack(cpu, mem, 0x14)?;
        push(cpu, mem, self.id)?;
        mem.call(cpu, SCREEN, self.resumes[0])
    }

    fn resume(
        &self,
        pc: u32,
        cpu: &mut CpuAbi,
        mem: &mut Guest,
    ) -> Result<TransferAbi, GuestFault> {
        if pc == self.resumes[0] {
            if self.takes_ebx {
                push(cpu, mem, cpu.ebx)?;
                push_stack(cpu, mem, 0x14)?;
            } else {
                push_stack(cpu, mem, 0x10)?;
            }
            for store in self.early {
                store.run(cpu, mem)?;
            }
            mem.set_u32(cpu.edi, self.vtable)?;
            for store in self.mid {
                store.run(cpu, mem)?;
            }
            return mem.call(cpu, self.build, self.resumes[1]);
        }
        for store in self.late {
            store.run(cpu, mem)?;
        }
        cpu.eax = cpu.edi;
        cpu.esi = mem.u32(cpu.esp)?;
        cpu.esp = cpu.esp.wrapping_add(4);
        mem.ret(cpu, 0xc)
    }
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown UI constructor at {entry:#x}"))?;
        let site = &SITES[index];
        let body = site.body();
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate UI constructor or resume at {entry:#x}"
        );
        ensure!(
            x.bytes_at(entry, body.len())? == body.as_slice(),
            "unexpected UI constructor at {entry:#x}"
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
