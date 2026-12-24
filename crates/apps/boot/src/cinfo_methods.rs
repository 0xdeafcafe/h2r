//! Havok class registration callbacks that construct in place or destroy.
//! An `init cinfo` callback runs under a C++ exception frame: unless the
//! pointer is null it calls the base constructor and writes the defaults.
//! Two frame layouts exist, one realigning the stack for SSE members. The
//! leaves clear a cinfo or tail-jump to a destructor.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:cinfo-methods";
pub(crate) const NAME: &str = "Havok class method";

/// One instruction after the base constructor. ESI holds the object.
#[derive(Clone, Copy)]
enum Op {
    /// `mov dword [esi+at], imm32`.
    Imm(u8, u32),
    /// `mov eax, imm32`.
    Eax(u32),
    /// `mov [esi+at], eax`.
    PutEax(u8),
    /// `mov [esi+at], edi`, which the prologue zeroed.
    PutEdi(u8),
    /// `xorps xmm0, xmm0`.
    Zero,
    /// `movaps [esi+at], xmm0`.
    PutXmm(u8),
}
use Op::{Eax, Imm, PutEax, PutEdi, PutXmm, Zero};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Frame {
    /// Saves ESI.
    Plain,
    /// Saves ESI and EDI, and tests the pointer against EDI.
    Edi,
    /// Realigns the stack to 16 bytes through EBX and EBP.
    Aligned,
}

#[derive(Clone, Copy)]
enum Kind {
    Init {
        frame: Frame,
        handler: u32,
        constructor: u32,
        ops: &'static [Op],
    },
    /// Zero the eight words of a cinfo, unless it is null.
    Clear,
    /// `mov ecx, [esp+4]` and a jump, after a null check if `checked`.
    Destroy { target: u32, checked: bool },
}

#[derive(Clone, Copy)]
struct Site {
    entry: u32,
    kind: Kind,
    resume: Option<u32>,
}

const fn init(
    entry: u32,
    frame: Frame,
    handler: u32,
    constructor: u32,
    ops: &'static [Op],
) -> Site {
    Site {
        entry,
        resume: Some(entry + match frame {
            Frame::Plain => 0x32,
            Frame::Edi => 0x31,
            Frame::Aligned => 0x48,
        }),
        kind: Kind::Init {
            frame,
            handler,
            constructor,
            ops,
        },
    }
}

const fn destroy(entry: u32, target: u32, checked: bool) -> Site {
    Site {
        entry,
        resume: None,
        kind: Kind::Destroy { target, checked },
    }
}

const ONE: u32 = 0x3f80_0000;
const EMPTY: u32 = 0x8000_0000;

// In address order.
#[rustfmt::skip]
static SITES: &[Site] = &[
    Site { entry: 0x2da010, kind: Kind::Clear, resume: None },
    init(0x2dc0e0, Frame::Plain, 0x373eb1, 0x2df1a0, &[
        Imm(8, 0), Imm(12, 0x41a0_0000), Imm(16, 0x40a0_0000),
    ]),
    init(0x2df380, Frame::Edi, 0x373f51, 0x2df1a0, &[
        PutEdi(16), PutEdi(20), PutEdi(24), PutEdi(28), Imm(32, ONE),
        PutEdi(36), PutEdi(40), PutEdi(44),
    ]),
    init(0x2df520, Frame::Aligned, 0x373fd4, 0x2df1e0, &[
        Imm(4, 0), Zero, PutXmm(16), PutXmm(32), PutXmm(48),
        Eax(ONE), PutEax(16), PutEax(36), PutEax(56), PutXmm(64),
    ]),
    init(0x2fbff0, Frame::Plain, 0x374e71, 0x2df1e0, &[Imm(4, 0)]),
    init(0x2fc5b0, Frame::Plain, 0x374f01, 0x2df1d0, &[
        Imm(4, 0), Imm(8, 0), Imm(12, EMPTY),
    ]),
    destroy(0x2fc640, 0x2fc610, false),
    init(0x2fca80, Frame::Aligned, 0x374f24, 0x2df1a0, &[
        Zero, PutXmm(16), PutXmm(32), PutXmm(48),
    ]),
    init(0x2fd110, Frame::Edi, 0x374f61, 0x2df1a0, &[
        Eax(EMPTY), PutEdi(8), PutEdi(12), PutEax(16), PutEdi(20), PutEdi(24), PutEax(28),
    ]),
    destroy(0x2fd200, 0x2fd170, false),
    init(0x2fdea0, Frame::Edi, 0x374ff1, 0x2df1d0, &[
        Eax(EMPTY), PutEdi(4), PutEdi(8), PutEax(12), PutEdi(16), PutEdi(20), PutEax(24),
    ]),
    destroy(0x2fdf90, 0x2fdf00, false),
    init(0x2fe050, Frame::Plain, 0x375051, 0x2fc500, &[Imm(8, 0)]),
    init(0x2fe120, Frame::Plain, 0x375091, 0x2df1e0, &[Imm(4, 0), Imm(8, 0)]),
    init(0x2fe2d0, Frame::Plain, 0x3750d1, 0x2df1a0, &[
        Eax(ONE), PutEax(16), PutEax(20), PutEax(24), Imm(28, 0),
    ]),
    destroy(0x3112a0, 0x3111d0, true),
    init(0x312330, Frame::Aligned, 0x375994, 0x315b80, &[Zero, PutXmm(32), PutXmm(48)]),
    init(0x313bc0, Frame::Aligned, 0x375ab4, 0x31b950, &[
        Zero, PutXmm(16), PutXmm(32), PutXmm(48), PutXmm(64), PutXmm(80),
    ]),
    init(0x314140, Frame::Aligned, 0x375b14, 0x31b950, &[Zero, PutXmm(16), PutXmm(32)]),
    init(0x3143e0, Frame::Plain, 0x375b51, 0x31bc60, &[
        Imm(0, 0xbf80_0000), Imm(4, 0x3c23_d70a), Imm(8, 0x3ba3_d70a),
        Imm(12, 0x3dcc_cccd), Imm(16, 0x3e4c_cccd),
    ]),
    init(0x3148e0, Frame::Aligned, 0x375bb4, 0x31b950, &[
        Zero, PutXmm(16), PutXmm(32), Imm(48, 0),
    ]),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

/// The constructors, exception handlers and destructors the lift must keep.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    SITES.iter().flat_map(|s| {
        let pair = match s.kind {
            Kind::Init {
                handler,
                constructor,
                ..
            } => [Some(constructor), Some(handler)],
            Kind::Destroy { target, .. } => [Some(target), None],
            Kind::Clear => [None, None],
        };
        pair.into_iter().flatten()
    })
}

impl Op {
    fn encode(self, out: &mut Vec<u8>) {
        match self {
            Imm(at, value) => {
                if at == 0 {
                    out.extend([0xc7, 0x06]);
                } else {
                    out.extend([0xc7, 0x46, at]);
                }
                out.extend(value.to_le_bytes());
            }
            Eax(value) => {
                out.push(0xb8);
                out.extend(value.to_le_bytes());
            }
            PutEax(at) => out.extend([0x89, 0x46, at]),
            PutEdi(at) => out.extend([0x89, 0x7e, at]),
            Zero => out.extend([0x0f, 0x57, 0xc0]),
            PutXmm(at) => out.extend([0x0f, 0x29, 0x46, at]),
        }
    }

    fn run(self, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
        let object = cpu.esi;
        let field = |at: u8| object.wrapping_add(u32::from(at));
        match self {
            Imm(at, value) => mem.set_u32(field(at), value)?,
            Eax(value) => cpu.eax = value,
            PutEax(at) => mem.set_u32(field(at), cpu.eax)?,
            PutEdi(at) => mem.set_u32(field(at), cpu.edi)?,
            Zero => cpu.xmm[0] = [0; 16],
            PutXmm(at) => mem.write_bytes(field(at), &cpu.xmm[0], 16)?,
        }
        Ok(())
    }
}

/// Push the three words of an exception frame and link it.
fn link(cpu: &mut CpuAbi, mem: &mut Guest, handler: u32) -> Result<(), GuestFault> {
    push(cpu, mem, u32::MAX)?;
    push(cpu, mem, handler)?;
    cpu.eax = mem.u32(cpu.fs_base)?;
    push(cpu, mem, cpu.eax)?;
    mem.set_u32(cpu.fs_base, cpu.esp)
}

/// Enter the frame and leave the object in ESI and the flags of its null test.
fn prologue(
    frame: Frame,
    handler: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<(), GuestFault> {
    if frame == Frame::Aligned {
        push(cpu, mem, cpu.ebx)?;
        cpu.ebx = cpu.esp;
        engine::sim_native::sub_flags(cpu, cpu.esp, 8, 32);
        cpu.esp = cpu.esp.wrapping_sub(8) & !15;
        engine::sim_native::logic_flags(cpu, cpu.esp);
        engine::sim_native::add_flags(cpu, cpu.esp, 4);
        cpu.esp = cpu.esp.wrapping_add(4);
        push(cpu, mem, cpu.ebp)?;
        cpu.ebp = mem.u32(cpu.ebx.wrapping_add(4))?;
        mem.set_u32(cpu.esp.wrapping_add(4), cpu.ebp)?;
        cpu.ebp = cpu.esp;
        link(cpu, mem, handler)?;
        push(cpu, mem, cpu.ebx)?;
        engine::sim_native::sub_flags(cpu, cpu.esp, 12, 32);
        cpu.esp = cpu.esp.wrapping_sub(12);
        push(cpu, mem, cpu.esi)?;
        cpu.esi = mem.u32(cpu.ebx.wrapping_add(8))?;
        mem.set_u32(cpu.ebp.wrapping_sub(20), cpu.esi)?;
        engine::sim_native::logic_flags(cpu, cpu.esi);
        return mem.set_u32(cpu.ebp.wrapping_sub(4), 0);
    }
    link(cpu, mem, handler)?;
    push(cpu, mem, cpu.ecx)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(cpu.esp.wrapping_add(0x18))?;
    if frame == Frame::Edi {
        push(cpu, mem, cpu.edi)?;
        mem.set_u32(cpu.esp.wrapping_add(8), cpu.esi)?;
        cpu.edi = 0;
        engine::sim_native::logic_flags(cpu, 0);
        engine::sim_native::sub_flags(cpu, cpu.esi, 0, 32);
        mem.set_u32(cpu.esp.wrapping_add(0x14), 0)
    } else {
        mem.set_u32(cpu.esp.wrapping_add(4), cpu.esi)?;
        engine::sim_native::logic_flags(cpu, cpu.esi);
        mem.set_u32(cpu.esp.wrapping_add(0x10), 0)
    }
}

fn leave(frame: Frame, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    if frame == Frame::Aligned {
        cpu.ecx = mem.u32(cpu.ebp.wrapping_sub(12))?;
        mem.set_u32(cpu.fs_base, cpu.ecx)?;
        cpu.esi = pop(cpu, mem)?;
        cpu.esp = cpu.ebp;
        cpu.ebp = pop(cpu, mem)?;
        cpu.esp = cpu.ebx;
        cpu.ebx = pop(cpu, mem)?;
    } else {
        let saved = if frame == Frame::Edi { 0xc } else { 8 };
        cpu.ecx = mem.u32(cpu.esp.wrapping_add(saved))?;
        if frame == Frame::Edi {
            cpu.edi = pop(cpu, mem)?;
        }
        cpu.esi = pop(cpu, mem)?;
        mem.set_u32(cpu.fs_base, cpu.ecx)?;
        engine::sim_native::add_flags(cpu, cpu.esp, 0x10);
        cpu.esp = cpu.esp.wrapping_add(0x10);
    }
    mem.ret(cpu, 0)
}

/// The defaults, then the epilogue: all that follows the constructor.
fn finish(
    frame: Frame,
    ops: &[Op],
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    for op in ops {
        op.run(cpu, mem)?;
    }
    leave(frame, cpu, mem)
}

impl Site {
    /// The complete retail body and, for an initializer, the offset of the
    /// instruction after its call.
    fn body(&self) -> (Vec<u8>, Option<u32>) {
        // A relative operand that ends the bytes so far.
        let relative = |out: &mut Vec<u8>, target: u32| {
            let next = self.entry.wrapping_add(out.len() as u32 + 4);
            out.extend(target.wrapping_sub(next).to_le_bytes());
        };
        match self.kind {
            Kind::Clear => {
                let mut out = vec![0x8b, 0x44, 0x24, 4, 0x33, 0xc9, 0x3b, 0xc1, 0x74, 0x17];
                out.extend([0x89, 0x08]);
                for at in (4..32).step_by(4) {
                    out.extend([0x89, 0x48, at]);
                }
                out.push(0xc3);
                (out, None)
            }
            Kind::Destroy { target, checked } => {
                let mut out = vec![0x8b, 0x4c, 0x24, 4];
                if checked {
                    out.extend([0x85, 0xc9, 0x74, 5]);
                }
                out.push(0xe9);
                relative(&mut out, target);
                if checked {
                    out.push(0xc3);
                }
                (out, None)
            }
            Kind::Init {
                frame,
                handler,
                constructor,
                ops,
            } => {
                let mut out = Vec::new();
                if frame == Frame::Aligned {
                    out.extend([0x53, 0x8b, 0xdc, 0x83, 0xec, 8, 0x83, 0xe4, 0xf0]);
                    out.extend([0x83, 0xc4, 4, 0x55, 0x8b, 0x6b, 4, 0x89, 0x6c, 0x24, 4]);
                    out.extend([0x8b, 0xec]);
                }
                out.extend([0x6a, 0xff, 0x68]);
                out.extend(handler.to_le_bytes());
                out.extend([0x64, 0xa1, 0, 0, 0, 0, 0x50, 0x64, 0x89, 0x25, 0, 0, 0, 0]);
                match frame {
                    Frame::Aligned => {
                        out.extend([0x53, 0x83, 0xec, 12, 0x56, 0x8b, 0x73, 8]);
                        out.extend([0x89, 0x75, 0xec, 0x85, 0xf6]);
                        out.extend([0xc7, 0x45, 0xfc, 0, 0, 0, 0]);
                    }
                    Frame::Edi => {
                        out.extend([0x51, 0x56, 0x8b, 0x74, 0x24, 0x18, 0x57]);
                        out.extend([0x89, 0x74, 0x24, 8, 0x33, 0xff, 0x3b, 0xf7]);
                        out.extend([0x89, 0x7c, 0x24, 0x14]);
                    }
                    Frame::Plain => {
                        out.extend([0x51, 0x56, 0x8b, 0x74, 0x24, 0x18]);
                        out.extend([0x89, 0x74, 0x24, 4, 0x85, 0xf6]);
                        out.extend([0xc7, 0x44, 0x24, 0x10, 0, 0, 0, 0]);
                    }
                }
                let mut stores = Vec::new();
                for op in ops {
                    op.encode(&mut stores);
                }
                // The branch skips `mov ecx, esi`, the call and the stores.
                out.extend([0x74, 7 + stores.len() as u8, 0x8b, 0xce, 0xe8]);
                relative(&mut out, constructor);
                let resume = out.len() as u32;
                out.extend(stores);
                match frame {
                    Frame::Aligned => out.extend([0x8b, 0x4d, 0xf4]),
                    Frame::Edi => out.extend([0x8b, 0x4c, 0x24, 0x0c, 0x5f, 0x5e]),
                    Frame::Plain => out.extend([0x8b, 0x4c, 0x24, 8, 0x5e]),
                }
                out.extend([0x64, 0x89, 0x0d, 0, 0, 0, 0]);
                if frame == Frame::Aligned {
                    out.extend([0x5e, 0x8b, 0xe5, 0x5d, 0x8b, 0xe3, 0x5b, 0xc3]);
                } else {
                    out.extend([0x83, 0xc4, 0x10, 0xc3]);
                }
                (out, Some(resume))
            }
        }
    }

    fn enter(&self, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
        match self.kind {
            Kind::Clear => {
                cpu.eax = mem.u32(cpu.esp.wrapping_add(4))?;
                cpu.ecx = 0;
                engine::sim_native::logic_flags(cpu, 0);
                engine::sim_native::sub_flags(cpu, cpu.eax, 0, 32);
                if cpu.eax != 0 {
                    for at in (0..32).step_by(4) {
                        mem.set_u32(cpu.eax.wrapping_add(at), 0)?;
                    }
                }
                mem.ret(cpu, 0)
            }
            Kind::Destroy { target, checked } => {
                cpu.ecx = mem.u32(cpu.esp.wrapping_add(4))?;
                if checked {
                    engine::sim_native::logic_flags(cpu, cpu.ecx);
                    if cpu.ecx == 0 {
                        return mem.ret(cpu, 0);
                    }
                }
                Ok(TransferAbi::jump(target))
            }
            Kind::Init {
                frame,
                handler,
                constructor,
                ..
            } => {
                prologue(frame, handler, cpu, mem)?;
                if cpu.esi == 0 {
                    return leave(frame, cpu, mem);
                }
                cpu.ecx = cpu.esi;
                let resume = self.resume.expect("initializer has a return site");
                mem.call(cpu, constructor, resume)
            }
        }
    }
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown class method at {entry:#x}"))?;
        let site = &SITES[index];
        let (body, offset) = site.body();
        let resume = offset.map(|offset| entry + offset);
        ensure!(resume == site.resume, "wrong constructor return site at {entry:#x}");
        ensure!(
            dispatch.override_name(entry).is_none()
                && !resume.is_some_and(|pc| dispatch.resume_claimed(pc)),
            "duplicate class method or resume at {entry:#x}"
        );
        ensure!(
            x.bytes_at(entry, body.len())? == body.as_slice(),
            "unexpected class method at {entry:#x}"
        );
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            site.enter(cpu, &mut ctx.memory())
        });
        if let Kind::Init { frame, ops, .. } = site.kind {
            dispatch.implement_resumes(entry, site.resume.as_slice(), move |cpu, ctx, _| {
                finish(frame, ops, cpu, &mut ctx.memory())
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
