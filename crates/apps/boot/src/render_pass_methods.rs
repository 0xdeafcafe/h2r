//! The shader pass submission walks as native Rust: shader setup, render
//! states, register constants, vertex animation records and the periodic
//! functions that drive them. Guest memory is read and written in the retail
//! order, callees stay guest calls with their retail return addresses, and
//! registers, flags, XMM, MXCSR and x87 state are left as the originals leave
//! them, pending and unmasked exceptions included. The instruction helpers are
//! `render_submission_methods`'s.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{fnv32, pop, push};
use crate::render_submission_methods::*;
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::sub_flags;
use iced_x86::{Decoder, DecoderOptions};
use ir::{
    SseOp,
    x87::{GUEST_CS, GUEST_DS},
};
use runtime::{
    CpuAbi, Dispatch, Event, ExecCtx, Guest, GuestFault, TransferAbi,
    events::{GuestException, StopReason},
    guest::{Access, FaultReason},
};
use xbe::Xbe;

mod constants;
mod params;
mod shader;
mod state;
mod vertex;

pub(crate) const FEATURE: &str = "host:render-pass";
pub(crate) const NAME: &str = "Render pass routine";

/// The render states with their own device call, in the order both state
/// walks compare them.
const CHAIN: [(u32, u32); 29] = [
    (0x89, 0x3f_5c70),
    (0x8a, 0x3f_5370),
    (0x8b, 0x3f_5ba0),
    (0x8c, 0x3f_5bf0),
    (0x8d, 0x3f_5c10),
    (0x8e, 0x3f_54a0),
    (0x8f, 0x3f_54f0),
    (0x90, 0x3f_5590),
    (0x91, 0x3f_5640),
    (0x93, 0x3f_53d0),
    (0x92, 0x3f_5450),
    (0x94, 0x3f_56c0),
    (0x95, 0x3f_59b0),
    (0x96, 0x3f_5b40),
    (0x97, 0x3f_52f0),
    (0x98, 0x3f_5ac0),
    (0x99, 0x3f_5b00),
    (0x9a, 0x3f_5a60),
    (0x9b, 0x3f_5a90),
    (0x9c, 0x3f_5330),
    (0x9d, 0x3f_5730),
    (0x9e, 0x3f_5b20),
    (0x9f, 0x3f_57a0),
    (0xa0, 0x3f_5830),
    (0xa1, 0x3f_5870),
    (0xa2, 0x3f_58e0),
    (0xa3, 0x3f_5950),
    (0xa4, 0x3f_5970),
    (0xa5, 0x3f_5990),
];

#[rustfmt::skip]
static SITES: &[Site] = &[
    site!(0x016b90, 972, 0xcb2bfa90, shader::setup, shader::setup_resume,
        [0x016bd1, 0x016bd8, 0x016d06, 0x016d0d, 0x016dca, 0x016dd8, 0x016dfa, 0x016e3b,
         0x016e49, 0x016e50, 0x016e8c, 0x016eae, 0x016ec4, 0x016ecf, 0x016ede, 0x016eef,
         0x016efe, 0x016f0d, 0x016f22, 0x016f27, 0x016f2c, 0x016f32, 0x016f37, 0x016f46,
         0x016f54],
        [0x137bd0, 0x016f60, 0x017000, 0x018900, 0x0189a0, 0x01ae70, 0x01ba00, 0x017170,
         0x0174d0, 0x018a90, 0x019be0, 0x019ca0, 0x01a170, 0x01ab50, 0x017420, 0x018d70,
         0x018e80, 0x01b0a0, 0x01cf50, 0x01b050, 0x018ee0,
         // `[vtable + 0x28]` of the `prt3` and `PRTM` objects.
         0x2242a0, 0x224d70]),
    leaf(0x017170, 675, 0xd36e2b1e, state::sampler_bits),
    site!(0x017b60, 2560, 0x0ecc27fc, params::states, params::states_resume,
        [0x017bf7, 0x017cd3, 0x017cea, 0x017d01, 0x017d18, 0x017d2f, 0x017d46, 0x017d5d,
         0x017d74, 0x017d8b, 0x017da2, 0x017db9, 0x017dd0, 0x017de7, 0x017dfe, 0x017e15,
         0x017e2c, 0x017e43, 0x017e5a, 0x017e71, 0x017e88, 0x017e9f, 0x017eb6, 0x017ecd,
         0x017ee4, 0x017efb, 0x017f12, 0x017f29, 0x017f40, 0x017fc0, 0x017fd7, 0x017fee,
         0x018005, 0x01801c, 0x018033, 0x01804a, 0x018061, 0x018078, 0x01808f, 0x0180a6,
         0x0180bd, 0x0180d4, 0x0180eb, 0x018102, 0x018119, 0x018130, 0x018147, 0x01815e,
         0x018175, 0x01818c, 0x0181a3, 0x0181ba, 0x0181d1, 0x0181e8, 0x0181ff, 0x018216,
         0x01822d, 0x01829c, 0x0182d4, 0x0182e6, 0x018339, 0x01834c, 0x01835f, 0x018372,
         0x018385, 0x018398, 0x0183ab, 0x0183be, 0x0183d1, 0x0183e4, 0x0183f7, 0x01840a,
         0x01841d, 0x018430, 0x018443, 0x018456, 0x018469, 0x01847c, 0x01848f, 0x0184a2,
         0x0184b5, 0x0184c8, 0x0184d8, 0x0184e8, 0x0184f8, 0x018508, 0x018518, 0x018528,
         0x018538],
        [0x01b230, 0x13bc00, 0x3f5cf0, 0x3f5c70, 0x3f5370, 0x3f5ba0, 0x3f5bf0, 0x3f5c10,
         0x3f54a0, 0x3f54f0, 0x3f5590, 0x3f5640, 0x3f53d0, 0x3f5450, 0x3f56c0, 0x3f59b0,
         0x3f5b40, 0x3f52f0, 0x3f5ac0, 0x3f5b00, 0x3f5a60, 0x3f5a90, 0x3f5330, 0x3f5730,
         0x3f5b20, 0x3f57a0, 0x3f5830, 0x3f5870, 0x3f58e0, 0x3f5950, 0x3f5970, 0x3f5990]),
    site!(0x018560, 922, 0x1241def5, params::pixel_constants, params::pixel_resume,
        [0x0185f6, 0x0186d4, 0x0186e7, 0x0186fa, 0x018771, 0x018784, 0x018797, 0x01880c,
         0x01881e, 0x0188ac, 0x0188b8, 0x0188c4, 0x0188d2],
        [0x01b230, 0x13bc00, 0x3f5d20, 0x3f5ea0, 0x3f5ef0, 0x3f5e30]),
    site!(0x018a90, 736, 0x97e0e0d1, vertex::pass_animations, vertex::animations_resume,
        [0x018bf3], [0x019530]),
    site!(0x019ca0, 1225, 0x5857faf1, vertex::colours, vertex::colours_resume,
        [0x019d38, 0x019e10, 0x019f98, 0x01a072], [0x01b2c0, 0x131e50]),
    site!(0x01ab50, 792, 0x54069f8d, params::stage_constants, params::stage_resume,
        [0x01ac53, 0x01ac66, 0x01ac79, 0x01acef, 0x01ad02, 0x01ad15, 0x01ad8a, 0x01ae1a,
         0x01ae26, 0x01ae32, 0x01ae40],
        [0x131ed0, 0x3f5d20, 0x3f5ea0, 0x3f5ef0, 0x3f5e30]),
    site!(0x01b0a0, 397, 0x46da3812, constants::animations, constants::animations_resume,
        [0x01b11d, 0x01b201], [0x373b6a, 0x0143c0]),
    leaf(0x01b2c0, 619, 0x11b39f7f, constants::periodic),
    site!(0x01b580, 507, 0xb2117000, constants::animated, constants::animated_resume,
        [0x01b59e, 0x01b725, 0x01b730], [0x01b230, 0x13bc00, 0x131bb0]),
    leaf(0x01b790, 551, 0x92907a7f, constants::transform_rows),
    site!(0x01bbf0, 352, 0xe865107e, state::extern_bitmap, state::extern_resume,
        [0x01bc0b, 0x01bc11, 0x01bc18, 0x01bc27, 0x01bc37, 0x01bc43, 0x01bc4f, 0x01bc5b,
         0x01bc6b, 0x01bc75, 0x01bd4c],
        [0x016b10, 0x3f5b40, 0x3f54f0, 0x3f5cf0, 0x3f59b0, 0x3f5b20, 0x3f53d0, 0x3f5450,
         0x016b90]),
    site!(0x01bf50, 377, 0xa1bc1cee, state::particle_count, state::particle_resume,
        [0x01bf94, 0x01bf9b, 0x01c048, 0x01c04f],
        // Their `[vtable + 0x28]`, and the shared `[vtable + 0x50]`.
        [0x137bd0, 0x2242a0, 0x224d70, 0x2243a0]),
    site!(0x0222d0, 542, 0x7aa9d79c, state::set_state, state::set_state_resume,
        [0x0222ea, 0x022349, 0x022358, 0x022367, 0x022376, 0x022385, 0x022394, 0x0223a3,
         0x0223b2, 0x0223c1, 0x0223d0, 0x0223df, 0x0223ee, 0x0223fd, 0x02240c, 0x02241b,
         0x02242a, 0x022439, 0x022448, 0x022457, 0x022466, 0x022475, 0x022484, 0x022493,
         0x0224a2, 0x0224b1, 0x0224c0, 0x0224cf, 0x0224de, 0x0224ed],
        [0x3f5cf0, 0x3f5c70, 0x3f5370, 0x3f5ba0, 0x3f5bf0, 0x3f5c10, 0x3f54a0, 0x3f54f0,
         0x3f5590, 0x3f5640, 0x3f53d0, 0x3f5450, 0x3f56c0, 0x3f59b0, 0x3f5b40, 0x3f52f0,
         0x3f5ac0, 0x3f5b00, 0x3f5a60, 0x3f5a90, 0x3f5330, 0x3f5730, 0x3f5b20, 0x3f57a0,
         0x3f5830, 0x3f5870, 0x3f58e0, 0x3f5950, 0x3f5970, 0x3f5990]),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

/// The bodies these routines call, which the lift must keep, the particle
/// objects' virtual methods included.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    SITES.iter().flat_map(|s| s.targets.iter().copied())
}

// What an instruction raises other than a memory fault travels as a
// zero-length fetch at it, which no memory access makes, until `finish`
// reports it. `render_submission_methods`'s helpers raise SIMD this way.

/// `#XM`: an unmasked SSE exception.
const SIMD: FaultReason = FaultReason::InvalidOperation;
/// `#MF`: a waiting x87 instruction with an unmasked exception pending.
const PENDING: FaultReason = FaultReason::UnsupportedDevice;
/// An unmasked x87 overflow, underflow or precision case, not modelled.
const UNMODELLED: FaultReason = FaultReason::InvalidBuffer;

fn raise(pc: u32, reason: FaultReason) -> GuestFault {
    GuestFault {
        addr: pc,
        len: 0,
        access: Access::Execute,
        reason,
    }
}

/// Turn what an instruction raised into the guest's exception or stop, with
/// `eip` at it. Memory faults pass through. Call with no memory guard held.
fn finish(c: &mut CpuAbi, ctx: &mut ExecCtx, step: Step) -> Step {
    let Err(fault) = &step else {
        return step;
    };
    if fault.len != 0 || fault.access != Access::Execute {
        return step;
    }
    let (pc, reason) = (fault.addr, fault.reason);
    let exception = match reason {
        SIMD => GuestException::SimdException,
        PENDING => GuestException::FpError {
            status: c.x87.status,
        },
        UNMODELLED => {
            c.eip = pc;
            return Ok(TransferAbi::stop(ctx.emit(Event::GeneratedStop {
                pc,
                saved_eip: pc,
                reason: StopReason::Unmodelled,
                backtrace: ctx.backtrace(pc),
            })));
        }
        _ => return step,
    };
    c.eip = pc;
    Ok(TransferAbi::fault(ctx.emit(Event::GuestException {
        pc,
        saved_eip: pc,
        exception,
        backtrace: ctx.backtrace(pc),
    })))
}

/// `install_sites` with x87 exceptions reported as well as SIMD ones.
pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown {NAME} at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.pcs.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate {NAME} or resume at {entry:#x}"
        );
        ensure!(
            fnv32(x.bytes_at(entry, site.len)?) == site.hash,
            "unexpected {NAME} at {entry:#x}"
        );
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            let step = (site.run)(cpu, &mut ctx.memory());
            finish(cpu, ctx, step)
        });
        if !site.pcs.is_empty() {
            dispatch.implement_resumes(entry, site.pcs, move |cpu, ctx, pc| {
                let step = (site.resume)(pc, cpu, &mut ctx.memory());
                finish(cpu, ctx, step)
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

// ---- instructions ----

// OR with a memory destination publishes flags only after a successful store.
fn or_memory(c: &mut CpuAbi, g: &mut Guest, addr: u32, mask: u32) -> Fault {
    let value = g.u32(addr)? | mask;
    g.set_u32(addr, value)?;
    test(c, value);
    Ok(())
}

struct Operands<'a> {
    g: &'a mut Guest,
    fault: Option<GuestFault>,
}

impl recomp::x87::Mem for Operands<'_> {
    fn read(&mut self, addr: u32, buf: &mut [u8]) -> Result<(), u32> {
        self.g.read_bytes(addr, buf, 1).map_err(|fault| {
            self.fault = Some(fault);
            addr
        })
    }

    // Every store here is one dword (`fst`, `fstp`, `fistp`).
    fn write(&mut self, addr: u32, buf: &[u8]) -> Result<(), u32> {
        let bytes: [u8; 4] = buf.try_into().map_err(|_| addr)?;
        self.g.write(addr, bytes).map_err(|fault| {
            self.fault = Some(fault);
            addr
        })
    }
}

/// The retail x87 instruction at `pc`, with its memory operand's address. A
/// pending exception faults before the operand is read, and a refused
/// instruction changes nothing.
fn x87(c: &mut CpuAbi, g: &mut Guest, pc: u32, operand: Option<u32>) -> Fault {
    if c.x87.status & 0x80 != 0 {
        return Err(raise(pc, PENDING));
    }
    let bytes: [u8; 8] = g.read(pc)?;
    let ins = Decoder::with_ip(32, &bytes, pc.into(), DecoderOptions::NONE).decode();
    let mut interp = lifted::cpu::to_interp(c);
    let mut io = Operands { g, fault: None };
    if recomp::x87::exec(&mut interp, &mut io, &ins).is_err() {
        return Err(io.fault.unwrap_or(raise(pc, UNMODELLED)));
    }
    interp.x87.instruction_pointer = pc;
    interp.x87.instruction_selector = GUEST_CS;
    interp.x87.opcode = u16::from(bytes[0] & 7) << 8 | u16::from(bytes[1]);
    if let Some(address) = operand {
        interp.x87.data_pointer = address;
        interp.x87.data_selector = GUEST_DS;
    }
    let after = lifted::cpu::from_interp(&interp);
    c.x87 = after.x87;
    c.eflags = after.eflags;
    c.eflags_defined = after.eflags_defined;
    Ok(())
}

fn cmp8(c: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(c, a, b, 8);
}

fn above(c: &CpuAbi) -> bool {
    c.eflags & (CF | ZF) == 0
}

fn below_or_equal(c: &CpuAbi) -> bool {
    !above(c)
}

fn greater(c: &CpuAbi) -> bool {
    !less_or_equal(c)
}

/// `comiss xmm[r], value`.
fn comiss(c: &mut CpuAbi, pc: u32, r: usize, value: u32) -> Fault {
    let a = u128::from(low_ss(c, r));
    let bits = sse_value(c, pc, SseOp::Comiss, &[a, value.into()])? as u32;
    flags(c, bits, STATUS, 0);
    Ok(())
}

/// A scalar operation between two XMM registers.
fn sse_rr(c: &mut CpuAbi, pc: u32, op: SseOp, r: usize, source: usize) -> Fault {
    let value = low_ss(c, source);
    sse(c, pc, op, r, value)
}

/// A scalar operation with a memory source.
fn sse_rm(c: &mut CpuAbi, g: &Guest, pc: u32, op: SseOp, r: usize, address: u32) -> Fault {
    let value = g.u32(address)?;
    sse(c, pc, op, r, value)
}

/// The inline `floor` of XMM0 into EAX: truncate, then subtract one below zero
/// when inexact. `pc` names the four SSE instructions that can fault.
fn floor_eax(c: &mut CpuAbi, g: &Guest, pc: [u32; 4]) -> Fault {
    let source = low_ss(c, 0).into();
    c.eax = sse_value(c, pc[0], SseOp::Cvttss2si, &[source])? as u32;
    sse(c, pc[1], SseOp::Cvtsi2ss, 1, c.eax)?;
    let value = [u128::from_le_bytes(c.xmm[1]), low_ss(c, 0).into(), 4];
    c.xmm[1] = sse_value(c, pc[2], SseOp::CmpSs, &value)?.to_le_bytes();
    let value = [u128::from_le_bytes(c.xmm[0]), g.u32(0x45_dbd8)?.into(), 1];
    c.xmm[0] = sse_value(c, pc[3], SseOp::CmpSs, &value)?.to_le_bytes();
    let masked = u128::from_le_bytes(c.xmm[0]) & u128::from_le_bytes(c.xmm[1]);
    c.xmm[0] = masked.to_le_bytes();
    c.ecx = (0..4).fold(0, |mask, lane| {
        mask | u32::from(c.xmm[0][lane * 4 + 3] >> 7) << lane
    });
    c.eax = sub(c, c.eax, c.ecx);
    Ok(())
}

#[cfg(test)]
mod tests;
