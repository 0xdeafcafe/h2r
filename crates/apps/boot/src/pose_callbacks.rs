//! The objects' after-pose callbacks, as native Rust: the dispatch along an
//! object type's chain of definitions, the unit's adjustment of its posed
//! node matrices, and the two inverse kinematics passes it runs. Every callee
//! runs at its original call and return site, guest memory is read and
//! written in the retail order, and registers, flags and x87 state are left
//! as the original leaves them. See docs/recompiler/emit/lift-pruning.md.
//!
//! Each body takes the address it starts or resumes at. Its state lives in
//! the guest's registers and stack, as in the original.

use crate::callback_abi::{fnv64, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, logic_flags, sub_flags};
use iced_x86::{Decoder, DecoderOptions};
use ir::x87::{GUEST_CS, GUEST_DS};
use runtime::{
    CpuAbi, Dispatch, Guest, GuestFault, TransferAbi,
    guest::{Access, FaultReason},
};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:pose-callback";
pub(crate) const NAME: &str = "Pose callback";

/// The object header table: 12-byte entries from the pointer at `+0x44`.
const OBJECTS: u32 = 0x4e0300;
/// The loaded tags: 16-byte entries, the definition at `+8`.
const TAGS: u32 = 0x4e3b44;
/// The thirteen object types' definitions.
const TYPES: u32 = 0x468630;
/// The two blend weights the unit passes on.
const WEIGHT_ON: u32 = 0x4454e4;
const WEIGHT_OFF: u32 = 0x45e4f4;
/// The smallest blend weight that runs inverse kinematics.
const EPSILON: u32 = 0x45dbdc;
/// A chain's index is sixteen bits, so a longer one is a cycle.
const MAX_LINKS: u32 = 0x1_0000;

type Step = Result<TransferAbi, GuestFault>;

#[derive(Clone, Copy)]
enum Body {
    TypeChain,
    Unit,
    /// One inverse kinematics pass: its weight channel's offset in the
    /// object's animation channels, and the mode it hands the solver.
    Kinematics {
        channel: u32,
        mode: u32,
    },
}

struct Site {
    entry: u32,
    /// The body's length and FNV-1a, so only the retail bytes bind.
    len: usize,
    hash: u64,
    body: Body,
    /// The return addresses of its calls.
    resumes: &'static [u32],
    /// The callees named in the body, or in the retail type tables.
    targets: &'static [u32],
}

// In address order.
#[rustfmt::skip]
static SITES: &[Site] = &[
    // The only retail type callback in this slot is 0x1130f0; whatever the
    // slot holds is called.
    Site { entry: 0x109140, len: 110, hash: 0xfb6f0dc7f2df2f9d, body: Body::TypeChain,
        resumes: &[0x109192], targets: &[0x1130f0] },
    Site { entry: 0x113ba0, len: 187, hash: 0xf8039fea90ee9e07,
        body: Body::Kinematics { channel: 0x80, mode: 1 },
        resumes: &[0x113c00, 0x113c52], targets: &[0x1d9370, 0x113980] },
    Site { entry: 0x113c60, len: 187, hash: 0x531eb0c20c3f4e04,
        body: Body::Kinematics { channel: 0x84, mode: 0 },
        resumes: &[0x113cc0, 0x113d12], targets: &[0x1d9370, 0x113980] },
    Site { entry: 0x1130f0, len: 360, hash: 0xe5b7510f22d389e9, body: Body::Unit,
        resumes: &[0x11317b, 0x113182, 0x11318d, 0x1131c6, 0x1131ea, 0x1131ff, 0x113244, 0x11324a],
        targets: &[0x111490, 0x1112f0, 0x0cd660, 0x1d9240, 0x113c60, 0x0cbd50, 0x113ba0] },
];

fn site_at(entry: u32) -> Option<&'static Site> {
    SITES.iter().find(|s| s.entry == entry)
}

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

pub(crate) fn targets() -> impl Iterator<Item = u32> {
    SITES.iter().flat_map(|s| s.targets.iter().copied())
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let site = site_at(entry)
            .ok_or_else(|| anyhow::anyhow!("unknown pose callback entry at {entry:#x}"))?;
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate pose callback entry or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, site.len)?) == site.hash,
            "unexpected pose callback entry at {entry:#x}"
        );
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            run(site, entry, cpu, &mut ctx.memory())
        });
        dispatch.implement_resumes(entry, site.resumes, move |cpu, ctx, pc| {
            run(site, pc, cpu, &mut ctx.memory())
        });
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

fn run(site: &Site, pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match site.body {
        Body::TypeChain => type_chain(pc, cpu, mem),
        Body::Unit => unit(pc, cpu, mem),
        Body::Kinematics { channel, mode } => kinematics(site.entry, channel, mode, pc, cpu, mem),
    }
}

fn invalid(addr: u32) -> GuestFault {
    GuestFault {
        addr,
        len: 4,
        access: Access::Read,
        reason: FaultReason::InvalidOperation,
    }
}

fn sx16(mem: &Guest, addr: u32) -> Result<u32, GuestFault> {
    Ok(i16::from_le_bytes(mem.read::<2>(addr)?) as u32)
}

fn half(mem: &Guest, addr: u32) -> Result<u32, GuestFault> {
    Ok(u32::from(u16::from_le_bytes(mem.read::<2>(addr)?)))
}

/// `movss xmm, dword`: the upper lanes are cleared.
fn load_ss(cpu: &mut CpuAbi, mem: &Guest, xmm: usize, addr: u32) -> Result<(), GuestFault> {
    let bytes = mem.read::<4>(addr)?;
    cpu.xmm[xmm] = [0; 16];
    cpu.xmm[xmm][..4].copy_from_slice(&bytes);
    Ok(())
}

fn store_ss(cpu: &CpuAbi, mem: &mut Guest, xmm: usize, addr: u32) -> Result<(), GuestFault> {
    let [a, b, c, d, ..] = cpu.xmm[xmm];
    mem.write(addr, [a, b, c, d])
}

/// `ebx` is the object; the two arguments are the node count and matrices.
fn type_chain(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x109140 {
        cpu.ecx = mem.u32(OBJECTS)?;
        cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
        let index = cpu.ebx & 0xffff;
        cpu.eax = mem.u32(cpu.edx.wrapping_add(index * 12 + 8))?;
        cpu.ecx = mem.u8(cpu.eax.wrapping_add(0xaa))? as i8 as u32;
        push(cpu, mem, cpu.ebp)?;
        cpu.ebp = mem.u32(cpu.esp.wrapping_add(0xc))?;
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, cpu.edi)?;
        cpu.edi = mem.u32(TYPES.wrapping_add(cpu.ecx.wrapping_mul(4)))?;
        cpu.ecx = mem.u32(cpu.edi.wrapping_add(0x84))?;
        cpu.eax = cpu.edi.wrapping_add(0x84);
        cpu.esi = 0;
        logic_flags(cpu, cpu.ecx);
    }
    let mut resumed = pc == 0x109192;
    for _ in 0..MAX_LINKS {
        if !resumed {
            if cpu.ecx == 0 {
                cpu.edi = pop(cpu, mem)?;
                cpu.esi = pop(cpu, mem)?;
                cpu.ebp = pop(cpu, mem)?;
                return mem.ret(cpu, 8);
            }
            cpu.eax = mem.u32(cpu.eax)?;
            cpu.eax = mem.u32(cpu.eax.wrapping_add(0x74))?;
            logic_flags(cpu, cpu.eax);
            if cpu.eax != 0 {
                cpu.edx = mem.u32(cpu.esp.wrapping_add(0x10))?;
                push(cpu, mem, cpu.ebp)?;
                push(cpu, mem, cpu.edx)?;
                push(cpu, mem, cpu.ebx)?;
                return mem.call(cpu, cpu.eax, 0x109192);
            }
        }
        resumed = false;
        cpu.esi = cpu.esi.wrapping_add(1);
        cpu.eax = cpu.esi as i16 as u32;
        let slot = cpu
            .edi
            .wrapping_add(cpu.eax.wrapping_mul(4))
            .wrapping_add(0x84);
        cpu.ecx = mem.u32(slot)?;
        logic_flags(cpu, cpu.ecx);
        cpu.eax = slot;
    }
    Err(invalid(cpu.eax))
}

/// The three arguments are the object, the node count and the matrices.
fn unit(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x1130f0 => unit_entry(cpu, mem),
        0x11317b => {
            cpu.ebx = (cpu.ebx & !0xff) | (cpu.eax & 0xff);
            mem.call(cpu, 0x1112f0, 0x113182)
        }
        0x113182 => {
            mem.write(cpu.esp.wrapping_add(0x20), [cpu.eax as u8])?;
            cpu.eax = cpu.edi;
            mem.call(cpu, 0x0cd660, 0x11318d)
        }
        0x11318d => {
            logic_flags(cpu, cpu.eax as i8 as u32);
            if cpu.eax as u8 != 0 {
                mem.write(cpu.esp.wrapping_add(0x20), [0])?;
            }
            logic_flags(cpu, cpu.ebx as i8 as u32);
            load_ss(cpu, mem, 3, WEIGHT_ON)?;
            load_ss(cpu, mem, 2, WEIGHT_OFF)?;
            let scratch = cpu.esp.wrapping_add(0x10);
            store_ss(cpu, mem, 3, scratch)?;
            if cpu.ebx as u8 == 0 {
                store_ss(cpu, mem, 2, scratch)?;
            }
            cpu.eax = mem.u32(scratch)?;
            push(cpu, mem, cpu.eax)?;
            cpu.ecx = cpu.ebp.wrapping_add(0x84);
            mem.call(cpu, 0x1d9240, 0x1131c6)
        }
        0x1131c6 => {
            let slot = cpu.esp.wrapping_add(0x20);
            cpu.ebx = (cpu.ebx & !0xff) | u32::from(mem.u8(slot)?);
            logic_flags(cpu, cpu.ebx as i8 as u32);
            // From the registers: the callee may have changed them.
            store_ss(cpu, mem, 3, slot)?;
            if cpu.ebx as u8 == 0 {
                store_ss(cpu, mem, 2, slot)?;
            }
            cpu.ecx = mem.u32(slot)?;
            push(cpu, mem, cpu.ecx)?;
            cpu.ecx = cpu.ebp.wrapping_add(0x80);
            mem.call(cpu, 0x1d9240, 0x1131ea)
        }
        0x1131ea => {
            cpu.edx = mem.u32(cpu.esp.wrapping_add(0x28))?;
            cpu.eax = mem.u32(cpu.esp.wrapping_add(0x24))?;
            cpu.ecx = mem.u32(cpu.esi.wrapping_add(0x14))?;
            push(cpu, mem, cpu.edx)?;
            push(cpu, mem, cpu.eax)?;
            push(cpu, mem, cpu.ecx)?;
            cpu.ebx = cpu.edi;
            mem.call(cpu, 0x113c60, 0x1131ff)
        }
        0x1131ff => unit_right_hand(cpu, mem),
        0x113244 => {
            push(cpu, mem, cpu.eax)?;
            mem.call(cpu, 0x113ba0, 0x11324a)
        }
        0x11324a => {
            let flags = mem.u8(cpu.ebp)? & 0xfe;
            mem.write(cpu.ebp, [flags])?;
            logic_flags(cpu, flags as i8 as u32);
            cpu.ebx = pop(cpu, mem)?;
            unit_exit(cpu, mem)
        }
        _ => Err(invalid(pc)),
    }
}

fn unit_entry(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    sub_flags(cpu, cpu.esp, 0xc, 32);
    cpu.esp = cpu.esp.wrapping_sub(0xc);
    cpu.ecx = mem.u32(OBJECTS)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    push(cpu, mem, cpu.ebp)?;
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(cpu.esp.wrapping_add(0x1c))?;
    cpu.eax = (cpu.edi & 0xffff) * 12;
    cpu.esi = mem.u32(cpu.edx.wrapping_add(cpu.eax).wrapping_add(8))?;
    cpu.ecx = mem.u32(cpu.esi)?;
    cpu.edx = mem.u32(TAGS)?;
    cpu.ebp = sx16(mem, cpu.esi.wrapping_add(0x33e))?;
    cpu.ecx = (cpu.ecx & 0xffff) << 4;
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(cpu.edx).wrapping_add(8))?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0xbc))?;
    mem.set_u32(cpu.esp.wrapping_add(0x14), cpu.eax)?;
    cpu.eax = sx16(mem, cpu.esi.wrapping_add(0x12a))?.wrapping_add(cpu.esi);
    cpu.edx >>= 11;
    cpu.ebp = cpu.ebp.wrapping_add(cpu.esi);
    logic_flags(cpu, (cpu.edx as u8 & 1).into());
    mem.set_u32(cpu.esp.wrapping_add(0x10), cpu.eax)?;
    if cpu.edx & 1 != 0 {
        return unit_exit(cpu, mem);
    }
    cpu.edx = mem.u32(cpu.eax.wrapping_add(0x68))?;
    cpu.ecx = u32::MAX;
    logic_flags(cpu, cpu.ecx);
    sub_flags(cpu, cpu.edx, cpu.ecx, 32);
    if cpu.edx == cpu.ecx {
        return unit_exit(cpu, mem);
    }
    let first = mem.u32(cpu.eax)?;
    sub_flags(cpu, first, cpu.ecx, 32);
    if first == cpu.ecx {
        return unit_exit(cpu, mem);
    }
    let kind = half(mem, cpu.eax.wrapping_add(6))?;
    sub_flags(cpu, kind, 0xffff, 16);
    if kind == 0xffff {
        return unit_exit(cpu, mem);
    }
    push(cpu, mem, cpu.ebx)?;
    mem.call(cpu, 0x111490, 0x11317b)
}

fn unit_right_hand(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let grip = mem.u8(cpu.esi.wrapping_add(0x212))?;
    cpu.ecx = (cpu.ecx & !0xff) | u32::from(grip);
    cpu.eax = u32::MAX;
    logic_flags(cpu, cpu.eax);
    sub_flags(cpu, grip.into(), 0xff, 8);
    let mut run = grip != 0xff;
    if run {
        cpu.ecx = mem.u32(cpu.esp.wrapping_add(0x14))?;
        for offset in [0x74, 0x78] {
            let value = mem.u32(cpu.ecx.wrapping_add(offset))?;
            sub_flags(cpu, value, cpu.eax, 32);
            if value == cpu.eax {
                run = false;
                break;
            }
        }
    }
    if !run {
        cpu.ebx = pop(cpu, mem)?;
        return unit_exit(cpu, mem);
    }
    cpu.edx = mem.u32(cpu.esp.wrapping_add(0x28))?;
    cpu.eax = mem.u32(cpu.esp.wrapping_add(0x24))?;
    cpu.ecx = mem.u32(OBJECTS)?;
    push(cpu, mem, cpu.edx)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    push(cpu, mem, cpu.eax)?;
    cpu.eax = mem.u32(cpu.esp.wrapping_add(0x20))?;
    cpu.ecx = mem.u32(cpu.edx.wrapping_add(cpu.eax).wrapping_add(8))?;
    let grip = mem.u8(cpu.ecx.wrapping_add(0x212))? as i8 as u16;
    cpu.ecx = (cpu.ecx & 0xffff_0000) | u32::from(grip);
    cpu.eax = cpu.edi;
    mem.call(cpu, 0x0cbd50, 0x113244)
}

fn unit_exit(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    add_flags(cpu, cpu.esp, 0xc);
    cpu.esp = cpu.esp.wrapping_add(0xc);
    mem.ret(cpu, 0xc)
}

/// `ebx` is the object; the arguments are the node, the node count and the
/// matrices.
fn kinematics(
    entry: u32,
    channel: u32,
    mode: u32,
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Step {
    let weighed = entry + 0x60;
    let solved = entry + 0xb2;
    if pc == entry {
        cpu.ecx = mem.u32(OBJECTS)?;
        cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
        sub_flags(cpu, cpu.esp, 0x14, 32);
        cpu.esp = cpu.esp.wrapping_sub(0x14);
        cpu.eax = cpu.ebx & 0xffff;
        push(cpu, mem, cpu.ebp)?;
        cpu.ebp = mem.u32(cpu.esp.wrapping_add(0x1c))?;
        cpu.eax = mem.u32(cpu.edx.wrapping_add(cpu.eax * 12 + 8))?;
        cpu.ecx = sx16(mem, cpu.eax.wrapping_add(0x33e))?;
        push(cpu, mem, cpu.esi)?;
        cpu.esi = sx16(mem, cpu.eax.wrapping_add(0x12a))?.wrapping_add(cpu.eax);
        add_flags(cpu, cpu.ecx, cpu.eax);
        cpu.ecx = cpu.ecx.wrapping_add(cpu.eax);
        cpu.eax = mem.u32(cpu.esi.wrapping_add(0x68))?;
        push(cpu, mem, cpu.edi)?;
        cpu.edi = u32::MAX;
        logic_flags(cpu, cpu.edi);
        sub_flags(cpu, cpu.eax, cpu.edi, 32);
        if cpu.eax == cpu.edi {
            return kinematics_exit(cpu, mem);
        }
        let first = mem.u32(cpu.esi)?;
        sub_flags(cpu, first, cpu.edi, 32);
        if first == cpu.edi {
            return kinematics_exit(cpu, mem);
        }
        let kind = half(mem, cpu.esi.wrapping_add(6))?;
        sub_flags(cpu, kind, 0xffff, 16);
        if kind == 0xffff {
            return kinematics_exit(cpu, mem);
        }
        sub_flags(cpu, cpu.ebp, cpu.edi, 32);
        if cpu.ebp == cpu.edi {
            return kinematics_exit(cpu, mem);
        }
        let active = mem.u8(cpu.ecx.wrapping_add(channel + 1))?;
        cpu.eax = (cpu.eax & !0xff) | u32::from(active);
        logic_flags(cpu, active as i8 as u32);
        if active == 0 {
            return kinematics_exit(cpu, mem);
        }
        cpu.eax = cpu.ecx.wrapping_add(channel);
        mem.call(cpu, 0x1d9370, weighed)
    } else if pc == weighed {
        store_ss(cpu, mem, 0, cpu.esp.wrapping_add(0x24))?;
        if below_epsilon(entry + 0x66, cpu, mem)? {
            return kinematics_exit(cpu, mem);
        }
        cpu.eax = mem.u32(cpu.esp.wrapping_add(0x2c))?;
        cpu.ecx = mem.u32(cpu.esp.wrapping_add(0x28))?;
        push(cpu, mem, cpu.eax)?;
        cpu.eax = mem.u32(cpu.esp.wrapping_add(0x28))?;
        push(cpu, mem, cpu.ecx)?;
        cpu.edx = cpu.esp.wrapping_add(0x14);
        for word in [cpu.edx, cpu.esi, cpu.eax, mode, cpu.ebp, cpu.ebx] {
            push(cpu, mem, word)?;
        }
        // The solver's state block, below the saved registers.
        let esp = cpu.esp;
        mem.set_u32(esp.wrapping_add(0x2c), cpu.edi)?;
        mem.set_u32(esp.wrapping_add(0x30), cpu.edi)?;
        mem.write(esp.wrapping_add(0x34), (cpu.edi as u16).to_le_bytes())?;
        mem.write(esp.wrapping_add(0x36), 0u16.to_le_bytes())?;
        mem.set_u32(esp.wrapping_add(0x38), cpu.edi)?;
        mem.set_u32(esp.wrapping_add(0x3c), cpu.edi)?;
        mem.call(cpu, 0x113980, solved)
    } else if pc == solved {
        kinematics_exit(cpu, mem)
    } else {
        Err(invalid(pc))
    }
}

fn kinematics_exit(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    add_flags(cpu, cpu.esp, 0x14);
    cpu.esp = cpu.esp.wrapping_add(0x14);
    mem.ret(cpu, 0xc)
}

struct Operands<'a> {
    mem: &'a Guest,
    fault: Option<GuestFault>,
}

impl recomp::x87::Mem for Operands<'_> {
    fn read(&mut self, addr: u32, buf: &mut [u8]) -> Result<(), u32> {
        self.mem.read_bytes(addr, buf, 1).map_err(|fault| {
            self.fault = Some(fault);
            addr
        })
    }

    // None of the comparison's instructions stores to memory.
    fn write(&mut self, addr: u32, _: &[u8]) -> Result<(), u32> {
        Err(addr)
    }
}

/// `fld [esp+24h]; fabs; fld [EPSILON]; fcomip; fstp st(0); ja`: whether the
/// weight's magnitude is below the threshold. An unordered weight is not.
/// `at` is the first instruction's address.
fn below_epsilon(at: u32, cpu: &mut CpuAbi, mem: &Guest) -> Result<bool, GuestFault> {
    const CODE: [(&[u8], u16); 5] = [
        (&[0xd9, 0x44, 0x24, 0x24], 0x144),
        (&[0xd9, 0xe1], 0x1e1),
        (&[0xd9, 0x05, 0xdc, 0xdb, 0x45, 0x00], 0x105),
        (&[0xdf, 0xf1], 0x7f1),
        (&[0xdd, 0xd8], 0x5d8),
    ];
    let operands = [
        Some(cpu.esp.wrapping_add(0x24)),
        None,
        Some(EPSILON),
        None,
        None,
    ];
    let mut interp = lifted::cpu::to_interp(cpu);
    let mut io = Operands { mem, fault: None };
    let mut pc = at;
    for ((bytes, fop), operand) in CODE.into_iter().zip(operands) {
        let ins = Decoder::with_ip(32, bytes, pc.into(), DecoderOptions::NONE).decode();
        if recomp::x87::exec(&mut interp, &mut io, &ins).is_err() {
            return Err(io.fault.unwrap_or_else(|| invalid(pc)));
        }
        // The last-instruction record, which `exec` leaves to its caller.
        interp.x87.instruction_pointer = pc;
        interp.x87.instruction_selector = GUEST_CS;
        interp.x87.opcode = fop;
        if let Some(address) = operand {
            interp.x87.data_pointer = address;
            interp.x87.data_selector = GUEST_DS;
        }
        pc += bytes.len() as u32;
    }
    let after = lifted::cpu::from_interp(&interp);
    cpu.x87 = after.x87;
    cpu.eflags = after.eflags;
    cpu.eflags_defined = after.eflags_defined;
    // CF and ZF clear: the threshold is above the magnitude.
    Ok(cpu.eflags & 0x41 == 0)
}

#[cfg(test)]
mod tests;
