//! Sound update: starting and following impulse sounds, the scripted line
//! rows, and the DirectSound driver's voice setup, listener and environment.
//! Each runs natively with retail's registers, flags, SSE and x87 state,
//! stack bytes, faults and calls, in retail's order.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::fnv32;
use anyhow::{Result, ensure};
use emit::pruned::Root;
use runtime::events::ShimEvent;
use runtime::{CpuAbi, Dispatch, Event, ExecCtx, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

mod channel;
mod fx;
mod impulse;
#[cfg(test)]
mod tests;

pub(crate) const FEATURE: &str = "host:sound_update";
pub(crate) const NAME: &str = "Sound update";

enum Trap {
    Memory(GuestFault),
    /// The guest exception or stop the instruction at `pc` raises, as the
    /// shim event generated code reports.
    Event {
        pc: u32,
        code: u32,
        arg: u32,
    },
}

impl From<GuestFault> for Trap {
    fn from(fault: GuestFault) -> Self {
        Self::Memory(fault)
    }
}

type Out = Result<TransferAbi, Trap>;
/// A step that can raise an SSE or x87 exception.
type Step = Result<(), Trap>;
/// A step that only touches memory.
type Access = Result<(), GuestFault>;
type Body = fn(&mut CpuAbi, &mut Guest, u32) -> Out;

struct Port {
    entry: u32,
    len: usize,
    hash: u32,
    resumes: &'static [u32],
    calls: &'static [u32],
    run: Body,
}

const fn port(
    entry: u32,
    len: usize,
    hash: u32,
    resumes: &'static [u32],
    calls: &'static [u32],
    run: Body,
) -> Port {
    Port {
        entry,
        len,
        hash,
        resumes,
        calls,
        run,
    }
}

#[rustfmt::skip]
static PORTS: &[Port] = &[
    port(0x18_9400, 487, 0x7db9_bb81, &[0x18_9446, 0x18_9486, 0x18_94b1, 0x18_95de],
        &[0x18_d4f0, 0x18_95f0, 0x18_92a0, 0x18_9340], impulse::unattached),
    port(0x18_97c0, 656, 0x257f_3964, &[0x18_97ee, 0x18_9822, 0x18_99f2, 0x18_99fb, 0x18_9a3c],
        &[0x15_5760, 0x21_8d30, 0x03_0bf0, 0x18_8dd0, 0x18_95f0], impulse::flyby),
    port(0x18_9b20, 421, 0xc35e_4ad2, &[0x18_9b9c, 0x18_9c83, 0x18_9cae, 0x18_9cbe],
        &[0x22_1810, 0x18_8dd0, 0x11_bed0, 0x18_95f0], impulse::scripted_3d),
    port(0x18_9cd0, 521, 0x95d3_c3d7,
        &[0x18_9ced, 0x18_9d22, 0x18_9dde, 0x18_9e0b, 0x18_9e2f, 0x18_9e46, 0x18_9e6c, 0x18_9e9b, 0x18_9eae],
        &[0x18_9ee0, 0x20_b3c0, 0x18_d5b0, 0x18_9fe0, 0x0b_8d30, 0x18_92a0, 0x18_9340, 0x10_9220],
        impulse::scripted_new),
    port(0x18_9ee0, 247, 0xc4a9_c322, &[0x18_9f24, 0x18_9f46, 0x18_9fb5], &[0x12_6360, 0x20_b3c0, 0x20_b140],
        impulse::scripted_create),
    port(0x18_9fe0, 470, 0xd74a_4b8c, &[0x18_a087, 0x18_a111, 0x18_a127], &[0x22_1810, 0x21_d110],
        impulse::impulse_new),
    port(0x18_c250, 346, 0xd0ee_254b, &[0x18_c271], &[0x18_c3b0], impulse::track_scripted),
    port(0x18_c3b0, 636, 0x1245_cf76,
        &[0x18_c3c5, 0x18_c3d6, 0x18_c40d, 0x18_c42a, 0x18_c46e, 0x18_c480, 0x18_c513, 0x18_c526, 0x18_c53e,
          0x18_c552, 0x18_c57f, 0x18_c5a8, 0x18_c5ba, 0x18_c605],
        &[0x0b_adc0, 0x0b_9ce0, 0x22_1810, 0x0b_a300, 0x0b_8bd0, 0x14_2570, 0x18_8dd0, 0x0b_a1d0, 0x11_b930,
          0x11_bed0, 0x12_5360, 0x24_9e20, 0x24_9e60, 0x18_d4b0],
        impulse::track_object),
    port(0x18_c720, 233, 0x5df2_710f, &[0x18_c74f, 0x18_c78f, 0x18_c7db, 0x18_c7e4, 0x18_c803],
        &[0x22_1810, 0x12_de70, 0x21_8e50, 0x18_c9b0, 0x18_ca20], impulse::update_unit),
    port(0x22_0790, 732, 0x7210_c74a, &[0x22_07bf, 0x22_0891], &[0x37_d598, 0x37_d54e], channel::listener),
    port(0x22_0a70, 278, 0x5972_8a70,
        &[0x22_0ac8, 0x22_0b29, 0x22_0b3e, 0x22_0b4d, 0x22_0b58, 0x22_0b63, 0x22_0b6e],
        &[0x37_d4be, 0x37_c5e4, 0x37_c620, 0x37_c644, 0x37_c6c1, 0x37_c69d, 0x37_c600], channel::voice_initialize),
    port(0x22_0fd0, 526, 0x92cf_9a60, &[0x22_10ae, 0x22_10fd, 0x22_1165], &[0x32_2b0c], channel::environment),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    PORTS.iter().map(|port| port.entry)
}

/// The callees the lift must keep.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    PORTS.iter().flat_map(|port| port.calls.iter().copied())
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|root| root.feature == FEATURE) {
        let entry = root.entry;
        let port = PORTS
            .iter()
            .find(|port| port.entry == entry)
            .ok_or_else(|| anyhow::anyhow!("unknown sound update method at {entry:#x}"))?;
        ensure!(
            dispatch.override_name(entry).is_none()
                && !port.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate sound update method at {entry:#x}"
        );
        ensure!(
            fnv32(x.bytes_at(entry, port.len)?) == port.hash,
            "unexpected sound update method at {entry:#x}"
        );
        let run = port.run;
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            let outcome = run(cpu, &mut ctx.memory(), entry);
            finish(cpu, ctx, outcome)
        });
        if !port.resumes.is_empty() {
            dispatch.implement_resumes(entry, port.resumes, move |cpu, ctx, pc| {
                let outcome = run(cpu, &mut ctx.memory(), pc);
                finish(cpu, ctx, outcome)
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

fn finish(cpu: &mut CpuAbi, ctx: &mut ExecCtx, outcome: Out) -> Result<TransferAbi, GuestFault> {
    let (pc, code, arg) = match outcome {
        Ok(transfer) => return Ok(transfer),
        Err(Trap::Memory(fault)) => return Err(fault),
        Err(Trap::Event { pc, code, arg }) => (pc, code, arg),
    };
    cpu.eip = pc;
    let backtrace = ctx.backtrace(pc);
    Ok(match ShimEvent::decode(code, arg) {
        ShimEvent::Exception(exception) => TransferAbi::fault(ctx.emit(Event::GuestException {
            pc,
            saved_eip: pc,
            exception,
            backtrace,
        })),
        ShimEvent::Stop(reason) => TransferAbi::stop(ctx.emit(Event::GeneratedStop {
            pc,
            saved_eip: pc,
            reason,
            backtrace,
        })),
        ShimEvent::Unknown { .. } => TransferAbi::fault(code),
    })
}

fn ret(c: &mut CpuAbi, m: &mut Guest, pop: u32) -> Out {
    Ok(m.ret(c, pop)?)
}

fn call(c: &mut CpuAbi, m: &mut Guest, target: u32, resume: u32) -> Out {
    Ok(m.call(c, target, resume)?)
}
