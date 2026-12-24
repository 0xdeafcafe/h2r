//! The two ends of a voice conversation, a local talker's microphone and
//! playback streams and a remote talker's stream and packet buffers, and the
//! voice observer's passes over who hears whom.
//! No codec work. Each body runs natively with retail's registers, flags, stack
//! bytes and calls; direct, imported and virtual callees stay as they are.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{fnv32 as fnv1a, imul, leave, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, inc_flags, logic_flags, sub_flags};
use runtime::atomic::AtomicOp;
use runtime::events::{GuestException, ShimEvent};
use runtime::{CpuAbi, Dispatch, Event, ExecCtx, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:voice_participant";
pub(crate) const NAME: &str = "Voice participants";

/// The voice chat settings.
const SETTINGS: u32 = 0x0048_428c;
/// Kernel imports, called through their thunk slots.
const RAISE_IRQL: u32 = 0x0041_161c;
const LOWER_IRQL: u32 = 0x0041_1618;
const SAVE_FLOATS: u32 = 0x0041_1678;
const RESTORE_FLOATS: u32 = 0x0041_167c;
const E_FAIL: u32 = 0x8000_4005;
const E_OUTOFMEMORY: u32 = 0x8007_000e;
/// The level of a slot that does not listen.
const MUTED: u32 = 0xffff_d8f0;

type Out = Result<TransferAbi, GuestFault>;
type Body = fn(&mut CpuAbi, &mut Guest, u32) -> Out;

struct Port {
    entry: u32,
    len: usize,
    hash: u32,
    resumes: &'static [u32],
    calls: &'static [u32],
    run: Body,
}

const fn port(entry: u32, len: usize, hash: u32, resumes: &'static [u32], calls: &'static [u32], run: Body) -> Port {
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
    port(0x5_6ae0, 133, 0x36ea_e863, &[], &[], clear_observer),
    port(0x5_6c60, 368, 0x29b0_ec6a, &[0x5_6cae, 0x5_6cc6], &[0x5_3de0, 0x5_4b40], team_mask),
    port(0x5_6df0, 358, 0x6dd7_4c17, &[0x5_6e44, 0x5_6e54, 0x5_6e5f, 0x5_6e9c, 0x5_6ebf, 0x5_6ec9, 0x5_6ef5, 0x5_6f49], &[0x5_5130, 0x5_4d20, 0x5_4df0, 0x5_7c20, 0x5_7d60, 0x5_7a80, 0x5_7eb0], update_listener),
    port(0x5_7360, 378, 0x631e_11db, &[0x5_736c, 0x5_738b, 0x5_73ca, 0x5_7428, 0x5_7435, 0x5_745b, 0x5_746b, 0x5_7474, 0x5_749e, 0x5_74ab], &[0x5_4d20, 0x5_3de0, 0x5_4df0, 0x5_4e60, 0x14_7da5, 0x5_7620, 0x5_7790, 0x5_7270], update_audibility),
    port(0x5_77d0, 385, 0xf60e_eec0, &[0x5_77da, 0x5_77f7, 0x5_7820, 0x5_787d, 0x5_788c, 0x5_78c0, 0x5_78cb, 0x5_78d4, 0x5_78dd, 0x5_78eb, 0x5_78f5], &[0x5_4d20, 0x5_3de0, 0x5_4df0, 0x5_89e0, 0x5_3d40, 0x5_3d90, 0x19_2950], update_teams),
    port(0x5_7960, 280, 0xbb85_09ef, &[0x5_7974, 0x5_79f6, 0x5_7a2c, 0x5_7a34, 0x5_7a63], &[0x5_4d20, 0x5_5130, 0x5_7b60, 0x5_7d60, 0x5_7eb0], update_all),
    port(0x5_7d60, 316, 0x632e_6fd7, &[0x5_7dd3, 0x5_7dfc, 0x5_7e07, 0x5_7e46], &[0x5_4d00, 0x5_4c20, 0x5_4f90, 0x5_4d20], hearing),
    port(0x5_83c0, 461, 0x32db_44e2, &[0x5_840c, 0x5_8430, 0x5_8509, 0x5_8567], &[0x5_4d20, 0x5_3de0, 0x33_2e34, 0x33_2e58], send_flags),
    port(0x33_4b8b, 59, 0x1fa5_bb38, &[0x33_4b9f, 0x33_4bad, 0x33_4bb8, 0x33_4bc0], &[], switch_stream),
    port(0x33_4ca5, 122, 0x130d_1c80, &[0x33_4cc0, 0x33_4cce, 0x33_4cf2, 0x33_4d00, 0x33_4d0f, 0x33_4d19], &[0x33_4c43, 0x33_469f], submit_capture),
    port(0x33_4d1f, 235, 0x5240_e2c1, &[0x33_4d3f, 0x33_4d47, 0x33_4d6c, 0x33_4e05], &[0x33_4c74, 0x33_2c9c], play_capture),
    port(0x33_4e0a, 55, 0x0b77_6a90, &[0x33_4e1a, 0x33_4e34], &[0x33_4b8b], offer_stream),
    port(0x33_4eaf, 88, 0x4cb4_1ddc, &[0x33_4ec1], &[0x33_4710], take_capture),
    port(0x33_4fd2, 69, 0x70cb_44fb, &[0x33_5001, 0x33_5012], &[0x33_4f8c], flush_frames),
    port(0x33_5017, 145, 0x3e10_fc1a, &[0x33_502e, 0x33_5064, 0x33_508d], &[0x33_482b], begin_playback),
    port(0x33_50e8, 121, 0x0747_cfea, &[0x33_50fd, 0x33_5138], &[0x02_0670], construct_talker),
    port(0x33_5345, 118, 0x2f08_a6c6, &[0x33_5362, 0x33_537b, 0x33_5388, 0x33_53a3], &[0x33_2c9c, 0x33_4c74], prime_output),
    port(0x33_53bb, 115, 0x655b_0eb5, &[0x33_53eb, 0x33_540c, 0x33_5415, 0x33_5424, 0x33_542b], &[0x33_4729, 0x33_50a8, 0x33_4f3a], feed_playback),
    port(0x33_568c, 92, 0x83f2_d99e, &[], &[], construct_remote),
    port(0x33_56e8, 70, 0xf1ad_4c0b, &[0x33_56fa], &[0x33_69eb], reset_remote),
    port(0x33_572e, 96, 0x7be7_94e1, &[0x33_5749, 0x33_5751, 0x33_575e, 0x33_576d, 0x33_577a, 0x33_5787], &[0x37_b827, 0x37_b844, 0x33_4677], close_stream),
    port(0x33_578e, 32, 0xd759_70c2, &[0x33_5796, 0x33_57a8], &[0x33_7157, 0x33_4677], delete_mixer),
    port(0x33_57ae, 32, 0x5512_b80a, &[0x33_57b6, 0x33_57c8], &[0x33_6782, 0x33_4677], delete_decoder),
    port(0x33_5818, 32, 0x156d_f464, &[0x33_5820, 0x33_5832], &[0x33_7262, 0x33_4677], delete_output),
    port(0x33_5838, 53, 0xbe4a_e080, &[0x33_585d], &[0x33_6bed], submit_frames),
    port(0x33_586d, 56, 0x08d3_0ec1, &[], &[], stream_packet),
    port(0x33_58a5, 38, 0x4ed8_5add, &[0x33_58b8], &[0x33_6ae5], decode_frame),
    port(0x33_58cb, 26, 0xfbf7_c41d, &[0x33_58dc], &[0x33_716a], mix_frame),
    port(0x33_58e5, 185, 0x6d5f_11ce, &[0x33_5906, 0x33_5944, 0x33_595f, 0x33_596f, 0x33_597b, 0x33_5992], &[0x33_586d, 0x33_7276, 0x37_b827], packet_done),
    port(0x33_599e, 50, 0xef06_e1dc, &[0x33_59a9, 0x33_59c4], &[0x33_6525, 0x33_58a5, 0x33_58cb], decode_next),
    port(0x33_59d0, 26, 0x8fc1_c2ef, &[], &[], quietest_level),
    port(0x33_59ea, 169, 0x9cb2_ceb5, &[0x33_59f9, 0x33_5a78, 0x33_5a8a], &[0x37_c70a], set_level),
    port(0x33_5a93, 161, 0xc170_ec75, &[0x33_5aa1, 0x33_5b21, 0x33_5b2c], &[0x37_c70a], set_mix_bins),
    port(0x33_5b34, 106, 0x5a06_fdc0, &[0x33_5b45, 0x33_5b8e, 0x33_5b97], &[0x37_b81d], mute_listener),
    port(0x33_5b9e, 56, 0xbced_8e9e, &[0x33_5bad, 0x33_5bc8, 0x33_5bd0], &[0x37_b81d], restore_levels),
    port(0x33_5bd6, 141, 0x7cd2_c4ca, &[0x33_5be9, 0x33_5bf6, 0x33_5c01, 0x33_5c0b, 0x33_5c11, 0x33_5c2f, 0x33_5c41, 0x33_5c50, 0x33_5c5f], &[0x37_b844, 0x37_b818, 0x33_586d], restart_stream),
    port(0x33_5c63, 142, 0xc61a_ba04, &[0x33_5c7b, 0x33_5c88, 0x33_5cbf, 0x33_5cce, 0x33_5ce8], &[0x33_74df, 0x37_c70a, 0x33_5bd6], start_output),
    port(0x33_5cf1, 49, 0xb32a_689b, &[0x33_5cfb, 0x33_5d18], &[0x37_b827], pause_output),
    port(0x33_5d22, 22, 0xb9ea_32a8, &[], &[0x33_7262], stop_output),
    port(0x33_5d38, 74, 0x1148_0de4, &[0x33_5d4f, 0x33_5d7b], &[0x33_586d], resubmit_packet),
    port(0x33_5d82, 23, 0xc179_e6bd, &[0x33_5d96], &[0x33_5d38], on_stereo_packet),
    port(0x33_5d99, 23, 0xd7eb_5213, &[0x33_5dad], &[0x33_58e5], on_mixed_packet),
    port(0x33_5db0, 320, 0x52b9_a7f2, &[0x33_5de4, 0x33_5e3c, 0x33_5e6f, 0x33_5ed8, 0x33_5ee7], &[0x33_463f, 0x37_d835, 0x37_b818], create_stream),
    port(0x33_5ef0, 216, 0x6c95_5497, &[0x33_5f12, 0x33_5f28, 0x33_5f41, 0x33_5f56, 0x33_5f61, 0x33_5f93, 0x33_5fa2, 0x33_5fb7], &[0x33_5db0, 0x33_463f, 0x33_71f8, 0x33_568c, 0x33_67bd, 0x33_57ce], open_headset),
    port(0x33_5fc8, 56, 0xd584_04bd, &[0x33_5fd0, 0x33_5fde, 0x33_5fec, 0x33_5ffa], &[0x33_572e, 0x33_5818, 0x33_4677], shut_down_speaker),
    port(0x33_6000, 278, 0x4d32_61b2, &[0x33_6016, 0x33_602d, 0x33_604a, 0x33_6060, 0x33_606b, 0x33_60af, 0x33_60bf, 0x33_60d6, 0x33_60ff, 0x33_610e], &[0x33_5db0, 0x33_463f, 0x33_71f8, 0x33_568c, 0x33_67bd, 0x33_57ce, 0x33_586d], open_stereo),
    port(0x33_6116, 123, 0xa8d8_d665, &[0x33_612b, 0x33_613f, 0x33_616b, 0x33_6180], &[0x33_5db0, 0x33_463f, 0x33_5fc8], open_speaker),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    PORTS.iter().map(|port| port.entry)
}

/// The callees the lift must keep.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    PORTS.iter().flat_map(|port| port.calls.iter().copied())
}

/// Publish `#DE` at the divide, or the SSE exception.
fn finish(cpu: &CpuAbi, ctx: &mut ExecCtx, transfer: TransferAbi) -> TransferAbi {
    if transfer != TransferAbi::fault(ShimEvent::DIVIDE_ERROR) {
        return crate::callback_abi::finish_simd(cpu, ctx, transfer);
    }
    let pc = cpu.eip;
    TransferAbi::fault(ctx.emit(Event::GuestException {
        pc,
        saved_eip: pc,
        exception: GuestException::DivideError,
        backtrace: ctx.backtrace(pc),
    }))
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|root| root.feature == FEATURE) {
        let entry = root.entry;
        let port = PORTS
            .iter()
            .find(|port| port.entry == entry)
            .ok_or_else(|| anyhow::anyhow!("unknown voice participant method at {entry:#x}"))?;
        ensure!(
            dispatch.override_name(entry).is_none() && !port.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate voice participant method at {entry:#x}"
        );
        ensure!(
            fnv1a(x.bytes_at(entry, port.len)?) == port.hash,
            "unexpected voice participant method at {entry:#x}"
        );
        let run = port.run;
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            let transfer = run(cpu, &mut ctx.memory(), entry)?;
            Ok(finish(cpu, ctx, transfer))
        });
        if !port.resumes.is_empty() {
            dispatch.implement_resumes(entry, port.resumes, move |cpu, ctx, pc| {
                let transfer = run(cpu, &mut ctx.memory(), pc)?;
                Ok(finish(cpu, ctx, transfer))
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

// Register, flag and string effects.

fn at(base: u32, offset: u32) -> u32 {
    base.wrapping_add(offset)
}

fn low(value: u32, byte: u8) -> u32 {
    (value & !0xff) | u32::from(byte)
}

fn test(c: &mut CpuAbi, v: u32) {
    logic_flags(c, v);
}

/// The flags of a logical instruction, and its result.
fn logic(c: &mut CpuAbi, v: u32) -> u32 {
    logic_flags(c, v);
    v
}

fn zero(c: &mut CpuAbi) -> u32 {
    logic(c, 0)
}

fn cmp(c: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(c, a, b, 32);
}

fn add(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(c, a, b);
    a.wrapping_add(b)
}

fn sub(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    sub_flags(c, a, b, 32);
    a.wrapping_sub(b)
}

fn inc(c: &mut CpuAbi, a: u32) -> u32 {
    inc_flags(c, a);
    a.wrapping_add(1)
}

/// `dec`, which keeps CF.
fn dec(c: &mut CpuAbi, a: u32) -> u32 {
    let (carry, defined) = (c.eflags & 1, c.eflags_defined & 1);
    sub_flags(c, a, 1, 32);
    c.eflags = (c.eflags & !1) | carry;
    c.eflags_defined = (c.eflags_defined & !1) | defined;
    a.wrapping_sub(1)
}

/// `shl` and `shr`: a zero count changes no flag, OF is defined only for one.
fn shift(c: &mut CpuAbi, result: u32, carry: u32, overflow: u32, count: u32) -> u32 {
    logic_flags(c, result);
    c.eflags = (c.eflags & !0x800) | carry;
    c.eflags_defined |= 1;
    if count == 1 {
        c.eflags |= overflow << 11;
        c.eflags_defined |= 0x800;
    } else {
        c.eflags_defined &= !0x800;
    }
    result
}

/// `shl` by a fixed count of 1 to 31.
fn shl(c: &mut CpuAbi, value: u32, count: u32) -> u32 {
    let (result, carry) = (value << count, (value >> (32 - count)) & 1);
    shift(c, result, carry, (result >> 31) ^ carry, count)
}

/// `shr` by a fixed count of 1 to 31.
fn shr(c: &mut CpuAbi, value: u32, count: u32) -> u32 {
    shift(c, value >> count, (value >> (count - 1)) & 1, value >> 31, count)
}

/// Unsigned `div` of EDX:EAX. A fault leaves EIP at the instruction.
fn div(c: &mut CpuAbi, divisor: u32, pc: u32) -> Option<TransferAbi> {
    let dividend = u64::from(c.edx) << 32 | u64::from(c.eax);
    let quotient = dividend.checked_div(divisor.into()).and_then(|q| u32::try_from(q).ok());
    let Some(quotient) = quotient else {
        c.eip = pc;
        return Some(TransferAbi::fault(ShimEvent::DIVIDE_ERROR));
    };
    c.eax = quotient;
    c.edx = (dividend % u64::from(divisor)) as u32;
    // Undefined flags are stored as zero.
    c.eflags &= !0x8d5;
    c.eflags_defined &= !0x8d5;
    None
}

fn step(c: &CpuAbi, width: u32) -> u32 {
    if c.eflags & 0x400 != 0 {
        width.wrapping_neg()
    } else {
        width
    }
}

/// `stosb`, `stosw` or `stosd`.
fn stos(c: &mut CpuAbi, m: &mut Guest, width: u32) -> Result<(), GuestFault> {
    match width {
        4 => m.set_u32(c.edi, c.eax)?,
        2 => m.set_u16(c.edi, c.eax as u16)?,
        _ => m.set_u8(c.edi, c.eax as u8)?,
    }
    c.edi = at(c.edi, step(c, width));
    Ok(())
}

fn rep_stos(c: &mut CpuAbi, m: &mut Guest, width: u32) -> Result<(), GuestFault> {
    while c.ecx != 0 {
        stos(c, m, width)?;
        c.ecx -= 1;
    }
    Ok(())
}

/// `movsb`, `movsw` or `movsd`.
fn movs(c: &mut CpuAbi, m: &mut Guest, width: u32) -> Result<(), GuestFault> {
    match width {
        4 => {
            let value = m.u32(c.esi)?;
            m.set_u32(c.edi, value)?;
        }
        2 => {
            let value = m.u16(c.esi)?;
            m.set_u16(c.edi, value)?;
        }
        _ => {
            let value = m.u8(c.esi)?;
            m.set_u8(c.edi, value)?;
        }
    }
    c.esi = at(c.esi, step(c, width));
    c.edi = at(c.edi, step(c, width));
    Ok(())
}

fn rep_movs(c: &mut CpuAbi, m: &mut Guest, width: u32) -> Result<(), GuestFault> {
    while c.ecx != 0 {
        movs(c, m, width)?;
        c.ecx -= 1;
    }
    Ok(())
}

/// Copy a packet: whole dwords, then the last bytes.
fn copy_bytes(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    c.eax = c.ecx;
    c.ecx = shr(c, c.ecx, 2);
    rep_movs(c, m, 4)?;
    c.ecx = logic(c, c.eax & 3);
    rep_movs(c, m, 1)
}

/// `[ebp + offset]`.
fn frame(c: &CpuAbi, offset: i32) -> u32 {
    c.ebp.wrapping_add_signed(offset)
}

/// `[esp + offset]`.
fn arg(c: &CpuAbi, m: &Guest, offset: u32) -> Result<u32, GuestFault> {
    m.u32(at(c.esp, offset))
}

/// `push dword [address]`.
fn push_from(c: &mut CpuAbi, m: &mut Guest, address: u32) -> Result<(), GuestFault> {
    let value = m.u32(address)?;
    push(c, m, value)
}

/// `push ebp; mov ebp, esp; sub esp, locals`.
fn enter(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    push(c, m, c.ebp)?;
    c.ebp = c.esp;
    Ok(())
}

/// `call [slot]`: an import thunk or a virtual method.
fn call_through(c: &mut CpuAbi, m: &mut Guest, slot: u32, resume: u32) -> Out {
    let target = m.u32(slot)?;
    m.call(c, target, resume)
}

// Local talkers.

/// Swap the playback stream, telling the old and new one.
fn switch_stream(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x33_4b8b => {
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.edi = arg(c, m, 0xc)?;
            c.esi = c.ecx;
            let current = m.u32(at(c.esi, 0x1c))?;
            cmp(c, current, c.edi);
            if current != c.edi {
                push(c, m, c.ebx)?;
                return call_through(c, m, RAISE_IRQL, 0x33_4b9f);
            }
        }
        0x33_4b9f => {
            c.ecx = m.u32(at(c.esi, 0x1c))?;
            c.ebx = low(c.ebx, c.eax as u8);
            m.set_u32(at(c.esi, 0x20), c.ecx)?;
            c.eax = m.u32(c.ecx)?;
            push(c, m, c.esi)?;
            return call_through(c, m, at(c.eax, 0x30), 0x33_4bad);
        }
        0x33_4bad => {
            m.set_u32(at(c.esi, 0x1c), c.edi)?;
            c.eax = m.u32(c.edi)?;
            push(c, m, c.esi)?;
            c.ecx = c.edi;
            return call_through(c, m, at(c.eax, 0x2c), 0x33_4bb8);
        }
        0x33_4bb8 => {
            c.ecx = low(c.ecx, c.ebx as u8);
            return call_through(c, m, LOWER_IRQL, 0x33_4bc0);
        }
        _ => c.ebx = pop(c, m)?,
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    m.ret(c, 4)
}

/// Encode one captured packet and queue it.
fn submit_capture(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x33_4ca5 => {
            enter(c, m)?;
            c.esp = sub(c, c.esp, 0x3c);
            c.eax = m.u32(SETTINGS)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.edi = m.u32(c.eax)?;
            c.eax = frame(c, -0x3c);
            push(c, m, c.eax)?;
            c.esi = c.ecx;
            call_through(c, m, SAVE_FLOATS, 0x33_4cc0)
        }
        0x33_4cc0 => {
            push_from(c, m, frame(c, 8))?;
            c.eax = frame(c, -0x1c);
            push(c, m, c.eax)?;
            c.ecx = c.esi;
            m.call(c, 0x33_4c43, 0x33_4cce)
        }
        0x33_4cce => {
            c.eax = m.u32(c.esi)?;
            c.ecx = m.u32(SETTINGS)?;
            let result = logic(c, 0);
            m.set_u32(frame(c, -4), result)?;
            let enabled = m.u32(at(c.ecx, c.eax.wrapping_mul(4).wrapping_add(0x28)))?;
            cmp(c, enabled, 0);
            if enabled != 0 {
                c.ecx = m.u32(c.edi)?;
                c.edx = frame(c, -4);
                push(c, m, c.edx)?;
                push_from(c, m, frame(c, -0x1c))?;
                push_from(c, m, frame(c, -0x18))?;
                push(c, m, c.eax)?;
                push(c, m, c.edi)?;
                return call_through(c, m, at(c.ecx, 0xc), 0x33_4cf2);
            }
            queue_capture(c, m)
        }
        0x33_4cf2 => queue_capture(c, m),
        0x33_4d00 => {
            c.esi = m.u32(at(c.esi, 4))?;
            c.eax = m.u32(c.esi)?;
            c.ecx = frame(c, -0x1c);
            push(c, m, c.ecx)?;
            push(c, m, 0)?;
            push(c, m, c.esi)?;
            call_through(c, m, at(c.eax, 0x10), 0x33_4d0f)
        }
        0x33_4d0f => {
            c.eax = frame(c, -0x3c);
            push(c, m, c.eax)?;
            call_through(c, m, RESTORE_FLOATS, 0x33_4d19)
        }
        _ => {
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            leave(c, m)?;
            m.ret(c, 4)
        }
    }
}

fn queue_capture(c: &mut CpuAbi, m: &mut Guest) -> Out {
    push_from(c, m, frame(c, -4))?;
    c.ecx = m.u32(at(c.esi, 0x18))?;
    push_from(c, m, frame(c, -0x1c))?;
    m.call(c, 0x33_469f, 0x33_4d00)
}

/// Copy the left channel behind the play cursor into the next output packet.
fn play_capture(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x33_4d1f => {
            enter(c, m)?;
            c.esp = sub(c, c.esp, 0x28);
            c.eax = zero(c);
            push(c, m, c.esi)?;
            push_from(c, m, frame(c, 8))?;
            for offset in [-4, -0xc, -8] {
                m.set_u32(frame(c, offset), c.eax)?;
            }
            c.eax = frame(c, -0x28);
            push(c, m, c.eax)?;
            c.esi = c.ecx;
            m.call(c, 0x33_4c74, 0x33_4d3f)
        }
        0x33_4d3f => {
            c.ecx = m.u32(at(c.esi, 0x1c))?;
            c.eax = m.u32(c.ecx)?;
            call_through(c, m, at(c.eax, 0x18), 0x33_4d47)
        }
        0x33_4d47 => {
            test(c, c.eax);
            if c.eax == 0 {
                return finish_playback(c, m);
            }
            c.ecx = m.u32(SETTINGS)?;
            push(c, m, c.ebx)?;
            push(c, m, c.edi)?;
            for offset in [-0xc, -8, -4] {
                c.eax = frame(c, offset);
                push(c, m, c.eax)?;
            }
            c.eax = m.u16(c.esi)?.into();
            push(c, m, c.eax)?;
            m.call(c, 0x33_2c9c, 0x33_4d6c)
        }
        0x33_4d6c => copy_playback(c, m),
        _ => finish_playback(c, m),
    }
}

fn finish_playback(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.esi = pop(c, m)?;
    leave(c, m)?;
    m.ret(c, 4)
}

/// Copy `ebx` samples, one of each stereo pair.
fn copy_left(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    loop {
        let sample = m.u16(at(c.eax, 2))?;
        c.edx = (c.edx & !0xffff) | u32::from(sample);
        m.set_u16(c.edi, sample)?;
        c.edi = inc(c, c.edi);
        c.edi = inc(c, c.edi);
        c.eax = add(c, c.eax, 4);
        c.ebx = dec(c, c.ebx);
        if c.ebx == 0 {
            return Ok(());
        }
    }
}

fn copy_playback(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.ecx = m.u32(at(c.esi, 0x2c))?;
    c.eax = m.u32(frame(c, -0xc))?;
    c.eax = sub(c, c.eax, c.ecx);
    let period = m.u32(frame(c, -4))?;
    c.eax = add(c, c.eax, period);
    c.edx = zero(c);
    if let Some(fault) = div(c, period, 0x33_4d79) {
        return Ok(fault);
    }
    c.eax = m.u32(frame(c, -8))?;
    c.edi = m.u32(frame(c, -0x28))?;
    c.eax = add(c, c.eax, c.ecx);
    c.ebx = 0x140;
    m.set_u32(frame(c, -0x10), c.edx)?;
    c.edx = m.u32(frame(c, -4))?;
    c.edx = sub(c, c.edx, c.ecx);
    c.ecx = 0x500;
    cmp(c, c.edx, c.ecx);
    if c.edx < c.ecx {
        // The run reaches the end of the capture ring: copy the tail first.
        c.edx = shr(c, c.edx, 2);
        c.ebx = c.edx;
        m.set_u32(frame(c, 8), c.ebx)?;
        if c.ebx != 0 {
            copy_left(c, m)?;
        }
        c.eax = m.u32(frame(c, -8))?;
        c.ebx = 0x140;
        let copied = m.u32(frame(c, 8))?;
        c.ebx = sub(c, c.ebx, copied);
    }
    test(c, c.ebx);
    if c.ebx != 0 {
        copy_left(c, m)?;
    }
    c.edi = pop(c, m)?;
    c.edx = zero(c);
    let next = m.u32(frame(c, -0x10))?;
    cmp(c, next, c.ecx);
    c.ebx = pop(c, m)?;
    let (divisor, fault_at) = if next >= c.ecx {
        c.eax = m.u32(at(c.esi, 0x2c))?;
        c.eax = add(c, c.eax, c.ecx);
        (m.u32(frame(c, -4))?, 0x33_4ddf)
    } else {
        c.ecx = m.u32(frame(c, -4))?;
        c.eax = m.u32(frame(c, -0xc))?;
        c.eax = c.eax.wrapping_add(c.ecx).wrapping_sub(0x280);
        (c.ecx, 0x33_4df1)
    };
    if let Some(fault) = div(c, divisor, fault_at) {
        return Ok(fault);
    }
    push(c, m, 0)?;
    m.set_u32(at(c.esi, 0x2c), c.edx)?;
    c.esi = m.u32(at(c.esi, 8))?;
    c.eax = m.u32(c.esi)?;
    c.ecx = frame(c, -0x28);
    push(c, m, c.ecx)?;
    push(c, m, c.esi)?;
    call_through(c, m, at(c.eax, 0x10), 0x33_4e05)
}

/// Accept a new stream, switching to it now if nothing is playing.
fn offer_stream(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x33_4e0a => {
            push(c, m, c.ebx)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.edi = arg(c, m, 0x10)?;
            c.eax = m.u32(c.edi)?;
            c.esi = c.ecx;
            c.ecx = c.edi;
            return call_through(c, m, at(c.eax, 0x14), 0x33_4e1a);
        }
        0x33_4e1a => {
            c.ebx = c.eax;
            test(c, c.ebx);
            if (c.ebx as i32) >= 0 {
                let mut busy = false;
                for offset in [0x24, 0x28] {
                    let value = m.u32(at(c.esi, offset))?;
                    cmp(c, value, 0);
                    if value != 0 {
                        busy = true;
                        break;
                    }
                }
                if busy {
                    m.set_u32(at(c.esi, 0x20), c.edi)?;
                } else {
                    push(c, m, c.edi)?;
                    c.ecx = c.esi;
                    return m.call(c, 0x33_4b8b, 0x33_4e34);
                }
            }
        }
        _ => {}
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.eax = c.ebx;
    c.ebx = pop(c, m)?;
    m.ret(c, 4)
}

/// Keep the captured ten-byte frame in the ring and count it.
fn take_capture(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x33_4eaf {
        enter(c, m)?;
        push(c, m, c.ecx)?;
        push(c, m, c.ecx)?;
        push(c, m, c.ebx)?;
        push(c, m, c.esi)?;
        c.ebx = c.ecx;
        c.ecx = m.u32(at(c.ebx, 0x18))?;
        push(c, m, c.edi)?;
        return m.call(c, 0x33_4710, 0x33_4ec1);
    }
    c.esi = m.u32(at(c.ebx, 0x34))?;
    c.ecx = at(c.ebx, 0x3c);
    c.edx = m.u32(c.ecx)?;
    c.edx = c.edx.wrapping_mul(5);
    c.edi = c.esi.wrapping_add(c.edx.wrapping_mul(2));
    c.esi = c.eax;
    movs(c, m, 4)?;
    movs(c, m, 4)?;
    movs(c, m, 2)?;
    c.eax = m.u32(c.ecx)?;
    c.eax = inc(c, c.eax);
    c.edx = zero(c);
    let size = m.u32(at(c.ebx, 0x38))?;
    if let Some(fault) = div(c, size, 0x33_4eda) {
        return Ok(fault);
    }
    m.set_u32(frame(c, -4), c.ecx)?;
    m.set_u32(frame(c, -8), c.edx)?;
    c.edx = m.u32(frame(c, -8))?;
    c.ecx = m.u32(frame(c, -4))?;
    c.eax = m.u32(c.ecx)?;
    let (slot, replacement) = (c.ecx, c.edx);
    loop {
        // A failed exchange leaves the current value in EAX and retries.
        let expected = c.eax;
        if m.atomic_cmpxchg(c, slot, 4, replacement)? == expected {
            break;
        }
    }
    c.ebx = add(c, c.ebx, 0x40);
    m.set_u32(frame(c, -8), c.ebx)?;
    c.eax = 1;
    c.ecx = m.u32(frame(c, -8))?;
    let old = m.atomic_rmw(c, c.ecx, 4, AtomicOp::Add, 1)?;
    add(c, old, 1);
    c.eax = inc(c, old);
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    leave(c, m)?;
    m.ret(c, 0)
}

/// Hand every queued ten-byte frame to a sink.
fn flush_frames(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x33_4fd2 => {
            enter(c, m)?;
            push(c, m, c.ecx)?;
            push(c, m, c.esi)?;
            c.esi = c.ecx;
            c.eax = m.u32(at(c.esi, 0x38))?;
            let queued = m.u32(at(c.esi, 0x40))?;
            cmp(c, queued, c.eax);
            if queued < c.eax {
                c.eax = queued;
            }
            test(c, c.eax);
            if c.eax == 0 {
                return finish_flush(c, m);
            }
            push(c, m, c.ebx)?;
            push(c, m, c.edi)?;
            c.edi = m.u32(frame(c, 8))?;
            c.ebx = zero(c);
            m.set_u32(frame(c, -4), c.eax)?;
            flush_next(c, m)
        }
        0x33_5001 => {
            c.ebx = add(c, c.ebx, 0xa);
            let left = m.u32(frame(c, -4))?;
            let left = dec(c, left);
            m.set_u32(frame(c, -4), left)?;
            if left != 0 {
                return flush_next(c, m);
            }
            c.edi = pop(c, m)?;
            c.ebx = pop(c, m)?;
            finish_flush(c, m)
        }
        _ => {
            c.esi = pop(c, m)?;
            leave(c, m)?;
            m.ret(c, 4)
        }
    }
}

fn flush_next(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.ecx = m.u32(at(c.esi, 0x34))?;
    c.eax = m.u32(c.edi)?;
    c.ecx = add(c, c.ecx, c.ebx);
    push(c, m, c.ecx)?;
    push(c, m, 0xa)?;
    push_from(c, m, c.esi)?;
    push(c, m, c.edi)?;
    call_through(c, m, c.eax, 0x33_5001)
}

fn finish_flush(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.ecx = c.esi;
    m.call(c, 0x33_4f8c, 0x33_5012)
}

/// Start playing a buffer through the voice device.
fn begin_playback(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x33_5017 => {
            enter(c, m)?;
            push(c, m, c.ecx)?;
            push(c, m, c.ecx)?;
            push(c, m, c.ebx)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.esi = c.ecx;
            m.set_u32(frame(c, -8), E_FAIL)?;
            call_through(c, m, RAISE_IRQL, 0x33_502e)
        }
        0x33_502e => {
            c.ebx = zero(c);
            let ready = m.u32(at(c.esi, 0x64))?;
            cmp(c, ready, c.ebx);
            m.set_u8(frame(c, -1), c.eax as u8)?;
            if ready != c.ebx {
                c.eax = m.u32(frame(c, 0x10))?;
                c.ecx = m.u32(frame(c, 8))?;
                m.set_u32(at(c.esi, 0x68), c.eax)?;
                c.eax = m.u32(frame(c, 0xc))?;
                m.set_u32(at(c.esi, 0x70), c.eax)?;
                push(c, m, 0x14)?;
                c.eax = c.ecx;
                c.edx = zero(c);
                c.edi = pop(c, m)?;
                if let Some(fault) = div(c, c.edi, 0x33_504e) {
                    return Ok(fault);
                }
                m.set_u32(at(c.esi, 0x6c), c.ebx)?;
                m.set_u32(at(c.esi, 0x78), c.ebx)?;
                c.ecx = sub(c, c.ecx, c.edx);
                m.set_u32(at(c.esi, 0x74), c.ecx)?;
            }
            c.ecx = low(c.ecx, m.u8(frame(c, -1))?);
            call_through(c, m, LOWER_IRQL, 0x33_5064)
        }
        0x33_5064 => {
            let ready = m.u32(at(c.esi, 0x64))?;
            cmp(c, ready, c.ebx);
            if ready == c.ebx {
                return finish_begin(c, m);
            }
            c.ecx = m.u32(frame(c, 0xc))?;
            c.edi = m.u32(frame(c, 0x10))?;
            c.edx = c.ecx;
            c.ecx = shr(c, c.ecx, 2);
            c.eax = zero(c);
            rep_stos(c, m, 4)?;
            c.ecx = logic(c, c.edx & 3);
            rep_stos(c, m, 1)?;
            push_from(c, m, at(c.esi, 0x70))?;
            c.ecx = m.u32(at(c.esi, 0x18))?;
            push_from(c, m, at(c.esi, 0x68))?;
            m.call(c, 0x33_482b, 0x33_508d)
        }
        _ => {
            cmp(c, c.eax, c.ebx);
            m.set_u32(at(c.esi, 0x6c), c.eax)?;
            if c.eax != c.ebx {
                m.set_u32(at(c.esi, 0x64), 1)?;
                m.set_u32(frame(c, -8), c.ebx)?;
            }
            finish_begin(c, m)
        }
    }
}

fn finish_begin(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.eax = m.u32(frame(c, -8))?;
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    leave(c, m)?;
    m.ret(c, 0xc)
}

/// Build a talker's packet arrays and clear its state.
fn construct_talker(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x33_50e8 => {
            push(c, m, c.ebx)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.ebx = 0x33_4ab2;
            push(c, m, c.ebx)?;
            push(c, m, 2)?;
            c.esi = c.ecx;
            push(c, m, 0xc)?;
            push(c, m, c.esi)?;
            m.call(c, 0x02_0670, 0x33_50fd)
        }
        0x33_50fd => {
            c.eax = arg(c, m, 0x10)?;
            c.edi = zero(c);
            for offset in [0x18, 0x1c, 0x20, 0x24, 0x28, 0x2c] {
                m.set_u32(at(c.esi, offset), c.edi)?;
            }
            push(c, m, c.ebx)?;
            for offset in [0x30, 0x34, 0x38] {
                m.set_u32(at(c.esi, offset), c.edi)?;
            }
            push(c, m, 4)?;
            m.set_u32(at(c.esi, 0x44), c.eax)?;
            push(c, m, 0xc)?;
            c.eax = at(c.esi, 0x4c);
            push(c, m, c.eax)?;
            for offset in [0x3c, 0x40, 0x48] {
                m.set_u32(at(c.esi, offset), c.edi)?;
            }
            m.call(c, 0x02_0670, 0x33_5138)
        }
        _ => {
            c.eax = at(c.esi, 0x7c);
            for offset in [0, 4, 8] {
                m.set_u32(at(c.eax, offset), c.edi)?;
            }
            m.set_u32(at(c.esi, 0x88), c.edi)?;
            m.set_u32(at(c.esi, 0x8c), c.edi)?;
            c.edi = pop(c, m)?;
            m.set_u32(at(c.esi, 0x90), 1)?;
            c.eax = c.esi;
            c.esi = pop(c, m)?;
            c.ebx = pop(c, m)?;
            m.ret(c, 4)
        }
    }
}

/// Queue two silent packets on the output stream.
fn prime_output(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x33_5345 => {
            enter(c, m)?;
            c.esp = sub(c, c.esp, 0x18);
            push(c, m, c.ebx)?;
            push(c, m, c.esi)?;
            c.esi = c.ecx;
            c.ebx = zero(c);
            let stream = m.u32(at(c.esi, 8))?;
            cmp(c, stream, c.ebx);
            if stream == c.ebx {
                c.eax = zero(c);
                return finish_prime(c, m);
            }
            c.ecx = m.u32(at(c.esi, 0x1c))?;
            c.eax = m.u32(c.ecx)?;
            call_through(c, m, at(c.eax, 0x18), 0x33_5362)
        }
        0x33_5362 => {
            test(c, c.eax);
            if c.eax == 0 {
                push(c, m, c.edi)?;
                return prime_next(c, m);
            }
            c.ecx = m.u32(SETTINGS)?;
            c.eax = at(c.esi, 0x2c);
            push(c, m, c.eax)?;
            c.eax = m.u16(c.esi)?.into();
            push(c, m, c.ebx)?;
            push(c, m, c.ebx)?;
            push(c, m, c.eax)?;
            m.call(c, 0x33_2c9c, 0x33_537b)
        }
        0x33_537b => {
            push(c, m, c.edi)?;
            prime_next(c, m)
        }
        0x33_5388 => {
            c.edi = m.u32(frame(c, -0x18))?;
            c.eax = zero(c);
            push(c, m, 0)?;
            c.ecx = 0xa0;
            rep_stos(c, m, 4)?;
            c.eax = m.u32(at(c.esi, 8))?;
            c.ecx = m.u32(c.eax)?;
            c.edx = frame(c, -0x18);
            push(c, m, c.edx)?;
            push(c, m, c.eax)?;
            call_through(c, m, at(c.ecx, 0x10), 0x33_53a3)
        }
        _ => {
            test(c, c.eax);
            if (c.eax as i32) < 0 {
                c.eax = E_FAIL;
            } else {
                c.ebx = inc(c, c.ebx);
                cmp(c, c.ebx, 2);
                if c.ebx < 2 {
                    return prime_next(c, m);
                }
                c.eax = zero(c);
            }
            c.edi = pop(c, m)?;
            finish_prime(c, m)
        }
    }
}

fn prime_next(c: &mut CpuAbi, m: &mut Guest) -> Out {
    push(c, m, c.ebx)?;
    c.eax = frame(c, -0x18);
    push(c, m, c.eax)?;
    c.ecx = c.esi;
    m.call(c, 0x33_4c74, 0x33_5388)
}

fn finish_prime(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    leave(c, m)?;
    m.ret(c, 0)
}

/// Write more of the playing buffer, stopping once it is drained.
fn feed_playback(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x33_53bb => {
            enter(c, m)?;
            push(c, m, c.ecx)?;
            push(c, m, c.esi)?;
            c.esi = c.ecx;
            let playing = m.u32(at(c.esi, 0x64))?;
            cmp(c, playing, 1);
            if playing != 1 {
                return finish_feed(c, m);
            }
            c.eax = m.u32(at(c.esi, 0x70))?;
            c.ecx = m.u32(at(c.esi, 0x6c))?;
            let none = logic(c, 0);
            m.set_u32(frame(c, -4), none)?;
            cmp(c, c.eax, c.ecx);
            if c.eax <= c.ecx {
                return account_playback(c, m);
            }
            c.eax = sub(c, c.eax, c.ecx);
            c.edx = frame(c, -4);
            push(c, m, c.edx)?;
            push(c, m, c.eax)?;
            c.eax = m.u32(at(c.esi, 0x68))?;
            c.eax = add(c, c.eax, c.ecx);
            c.ecx = m.u32(at(c.esi, 0x18))?;
            push(c, m, c.eax)?;
            m.call(c, 0x33_4729, 0x33_53eb)
        }
        0x33_53eb => {
            test(c, c.eax);
            if (c.eax as i32) < 0 {
                c.ecx = c.esi;
                return m.call(c, 0x33_50a8, 0x33_5415);
            }
            account_playback(c, m)
        }
        0x33_540c | 0x33_5424 => {
            c.ecx = c.esi;
            m.call(c, 0x33_4f3a, 0x33_542b)
        }
        0x33_5415 => {
            c.eax = m.u32(SETTINGS)?;
            c.eax = m.u32(c.eax)?;
            push_from(c, m, c.esi)?;
            c.ecx = m.u32(c.eax)?;
            push(c, m, c.eax)?;
            call_through(c, m, at(c.ecx, 0x14), 0x33_5424)
        }
        _ => finish_feed(c, m),
    }
}

fn account_playback(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.eax = m.u32(frame(c, -4))?;
    let played = m.u32(at(c.esi, 0x6c))?;
    let played = add(c, played, c.eax);
    m.set_u32(at(c.esi, 0x6c), played)?;
    c.eax = m.u32(at(c.esi, 0x6c))?;
    let total = m.u32(at(c.esi, 0x70))?;
    cmp(c, total, c.eax);
    if total > c.eax {
        c.eax = m.u32(at(c.esi, 0x74))?;
        let waited = m.u32(at(c.esi, 0x78))?;
        cmp(c, c.eax, waited);
        if c.eax > waited {
            return finish_feed(c, m);
        }
    }
    c.ecx = c.esi;
    m.call(c, 0x33_50a8, 0x33_540c)
}

fn finish_feed(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.esi = pop(c, m)?;
    leave(c, m)?;
    m.ret(c, 0)
}

// Remote talkers.

fn construct_remote(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    c.eax = c.ecx;
    c.ecx = zero(c);
    c.edx = at(c.eax, 0x9c);
    for offset in [0, 4, 0x14, 0x18, 0x1c, 0x20, 0x24, 0x28, 0x2c] {
        m.set_u32(at(c.eax, offset), c.ecx)?;
    }
    m.set_u32(at(c.eax, 0x30), 0xffff)?;
    for offset in [0x54, 0x58, 0x5c] {
        m.set_u32(at(c.eax, offset), c.ecx)?;
    }
    m.set_u32(at(c.eax, 0x98), 1)?;
    m.set_u32(c.edx, c.ecx)?;
    m.set_u32(at(c.edx, 4), c.ecx)?;
    for offset in [0xa4, 0xa8, 0x90, 0x94] {
        m.set_u32(at(c.eax, offset), c.ecx)?;
    }
    m.ret(c, 0)
}

fn reset_remote(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x33_56e8 {
        push(c, m, c.esi)?;
        c.esi = c.ecx;
        c.ecx = m.u32(at(c.esi, 0x10))?;
        push(c, m, c.edi)?;
        c.edi = zero(c);
        cmp(c, c.ecx, c.edi);
        if c.ecx != c.edi {
            return m.call(c, 0x33_69eb, 0x33_56fa);
        }
    }
    for offset in [0x4c, 0x48, 0x14] {
        m.set_u32(at(c.esi, offset), c.edi)?;
    }
    c.edi = m.u32(at(c.esi, 0x20))?;
    c.eax = zero(c);
    stos(c, m, 4)?;
    stos(c, m, 4)?;
    stos(c, m, 2)?;
    c.edi = m.u32(at(c.esi, 0x24))?;
    c.eax = zero(c);
    c.ecx = 0xa0;
    rep_stos(c, m, 4)?;
    c.edi = c.esi;
    for _ in 0..3 {
        stos(c, m, 4)?;
    }
    c.eax = logic(c, u32::MAX);
    m.set_u32(at(c.esi, 0x50), c.eax)?;
    c.edi = at(c.esi, 0x28);
    for _ in 0..5 {
        stos(c, m, 4)?;
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

/// Wait for the stream to drain, then release it and its buffers.
fn close_stream(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x33_572e => {
            enter(c, m)?;
            push(c, m, c.ecx)?;
            push(c, m, c.esi)?;
            c.esi = c.ecx;
            c.eax = m.u32(at(c.esi, 0x18))?;
            push(c, m, c.edi)?;
            c.edi = zero(c);
            cmp(c, c.eax, c.edi);
            if c.eax == c.edi {
                return free_stream(c, m);
            }
            push(c, m, 1)?;
            push(c, m, c.edi)?;
            push(c, m, c.edi)?;
            push(c, m, c.eax)?;
            m.call(c, 0x37_b827, 0x33_5749)
        }
        0x33_5749 => {
            m.set_u32(frame(c, -4), c.edi)?;
            m.call(c, 0x37_b844, 0x33_5751)
        }
        0x33_5751 => {
            c.eax = m.u32(at(c.esi, 0x18))?;
            c.ecx = m.u32(c.eax)?;
            c.edx = frame(c, -4);
            push(c, m, c.edx)?;
            push(c, m, c.eax)?;
            call_through(c, m, at(c.ecx, 0xc), 0x33_575e)
        }
        0x33_575e => {
            let busy = m.u8(frame(c, -2))? & 1;
            test(c, busy.into());
            if busy != 0 {
                return m.call(c, 0x37_b844, 0x33_5751);
            }
            c.eax = m.u32(at(c.esi, 0x18))?;
            c.ecx = m.u32(c.eax)?;
            push(c, m, c.eax)?;
            call_through(c, m, at(c.ecx, 4), 0x33_576d)
        }
        0x33_576d => {
            m.set_u32(at(c.esi, 0x18), c.edi)?;
            free_stream(c, m)
        }
        0x33_577a => {
            push(c, m, 0x21)?;
            push_from(c, m, at(c.esi, 0x3c))?;
            m.set_u32(at(c.esi, 0x1c), c.edi)?;
            m.call(c, 0x33_4677, 0x33_5787)
        }
        _ => {
            m.set_u32(at(c.esi, 0x3c), c.edi)?;
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            leave(c, m)?;
            m.ret(c, 0)
        }
    }
}

fn free_stream(c: &mut CpuAbi, m: &mut Guest) -> Out {
    push(c, m, 0x21)?;
    push_from(c, m, at(c.esi, 0x1c))?;
    m.call(c, 0x33_4677, 0x33_577a)
}

/// A scalar deleting destructor: destroy, then free when bit 0 asks.
fn delete(c: &mut CpuAbi, m: &mut Guest, pc: u32, entry: u32, destroy: u32, tag: u32) -> Out {
    if pc == entry {
        push(c, m, c.esi)?;
        c.esi = c.ecx;
        return m.call(c, destroy, entry + 8);
    }
    if pc == entry + 8 {
        let free = m.u8(at(c.esp, 8))? & 1;
        test(c, free.into());
        if free != 0 {
            push(c, m, tag)?;
            push(c, m, c.esi)?;
            return m.call(c, 0x33_4677, entry + 0x1a);
        }
    }
    c.eax = c.esi;
    c.esi = pop(c, m)?;
    m.ret(c, 4)
}

fn delete_mixer(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    delete(c, m, pc, 0x33_578e, 0x33_7157, 0x8017)
}

fn delete_decoder(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    delete(c, m, pc, 0x33_57ae, 0x33_6782, 0x8024)
}

fn delete_output(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    delete(c, m, pc, 0x33_5818, 0x33_7262, 0x8029)
}

/// Feed a received buffer to the decoder, ten bytes at a time.
fn submit_frames(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x33_5838 {
        c.eax = arg(c, m, 8)?;
        push(c, m, c.esi)?;
        push(c, m, c.edi)?;
        push(c, m, 0xa)?;
        c.edx = zero(c);
        c.esi = pop(c, m)?;
        if let Some(fault) = div(c, c.esi, 0x33_5843) {
            return Ok(fault);
        }
        c.edi = c.ecx;
        c.ecx = zero(c);
        test(c, c.eax);
        if c.eax != 0 {
            c.esi = arg(c, m, 0xc)?;
            push(c, m, c.ebx)?;
            c.ebx = c.eax;
            return submit_frame(c, m);
        }
    } else {
        c.esi = add(c, c.esi, 0xa);
        c.ebx = dec(c, c.ebx);
        c.ecx = c.eax;
        if c.ebx != 0 {
            return submit_frame(c, m);
        }
        c.ebx = pop(c, m)?;
    }
    c.edi = pop(c, m)?;
    c.eax = c.ecx;
    c.esi = pop(c, m)?;
    m.ret(c, 8)
}

fn submit_frame(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.ecx = m.u32(at(c.edi, 0x10))?;
    push(c, m, c.esi)?;
    m.call(c, 0x33_6bed, 0x33_585d)
}

/// Describe packet `index` of the stream buffer and silence it.
fn stream_packet(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    c.edx = arg(c, m, 4)?;
    push(c, m, c.esi)?;
    push(c, m, c.edi)?;
    c.esi = c.ecx;
    push(c, m, 6)?;
    c.ecx = pop(c, m)?;
    c.eax = zero(c);
    c.edi = c.edx;
    rep_stos(c, m, 4)?;
    c.eax = arg(c, m, 0x10)?;
    c.ecx = c.eax.wrapping_mul(5);
    c.ecx = shl(c, c.ecx, 6);
    let buffer = m.u32(at(c.esi, 0x1c))?;
    c.ecx = add(c, c.ecx, buffer);
    push(c, m, 0x50)?;
    m.set_u32(c.edx, c.ecx)?;
    c.edi = m.u32(c.edx)?;
    m.set_u32(at(c.edx, 0x10), c.eax)?;
    c.ecx = pop(c, m)?;
    c.eax = zero(c);
    m.set_u32(at(c.edx, 4), 0x140)?;
    rep_stos(c, m, 4)?;
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    m.ret(c, 8)
}

fn decode_frame(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x33_58a5 {
        push(c, m, c.esi)?;
        c.esi = c.ecx;
        c.ecx = m.u32(at(c.esi, 0x10))?;
        push(c, m, c.edi)?;
        c.edi = at(c.esi, 0x14);
        push(c, m, c.edi)?;
        push_from(c, m, at(c.esi, 0x20))?;
        return m.call(c, 0x33_6ae5, 0x33_58b8);
    }
    test(c, c.eax);
    if (c.eax as i32) < 0 {
        let none = logic(c, 0);
        m.set_u32(c.edi, none)?;
    } else {
        m.set_u32(at(c.esi, 0x48), 1)?;
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

fn mix_frame(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x33_58cb {
        push(c, m, c.esi)?;
        c.esi = c.ecx;
        push_from(c, m, at(c.esi, 0x24))?;
        c.ecx = m.u32(at(c.esi, 0xc))?;
        push_from(c, m, at(c.esi, 0x20))?;
        return m.call(c, 0x33_716a, 0x33_58dc);
    }
    m.set_u32(at(c.esi, 0x4c), 1)?;
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

/// A mixed packet finished playing: queue the next third of the buffer and
/// refill it once all three are queued.
fn packet_done(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x33_58e5 => {
            enter(c, m)?;
            c.esp = sub(c, c.esp, 0x38);
            push(c, m, c.ebx)?;
            c.ebx = c.ecx;
            let state = m.u32(at(c.ebx, 0x5c))?;
            cmp(c, state, 2);
            if state != 2 {
                return finish_packet(c, m);
            }
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            push_from(c, m, frame(c, 8))?;
            c.eax = frame(c, -0x18);
            push(c, m, c.eax)?;
            m.call(c, 0x33_586d, 0x33_5906)
        }
        0x33_5906 => {
            c.eax = m.u32(at(c.ebx, 0x58))?;
            c.ecx = m.u32(frame(c, -0x14))?;
            c.edi = m.u32(frame(c, -0x18))?;
            c.esi = c.eax.wrapping_mul(5);
            c.eax = c.ecx;
            c.esi = shl(c, c.esi, 6);
            let mixed = m.u32(at(c.ebx, 0x24))?;
            c.esi = add(c, c.esi, mixed);
            copy_bytes(c, m)?;
            c.eax = m.u32(at(c.ebx, 0x58))?;
            push(c, m, 3)?;
            c.ecx = pop(c, m)?;
            c.eax = inc(c, c.eax);
            c.edx = zero(c);
            if let Some(fault) = div(c, c.ecx, 0x33_592f) {
                return Ok(fault);
            }
            c.eax = m.u32(at(c.ebx, 0x18))?;
            c.esi = zero(c);
            push(c, m, c.esi)?;
            m.set_u32(at(c.ebx, 0x58), c.edx)?;
            c.ecx = m.u32(c.eax)?;
            c.edx = frame(c, -0x18);
            push(c, m, c.edx)?;
            push(c, m, c.eax)?;
            call_through(c, m, at(c.ecx, 0x10), 0x33_5944)
        }
        0x33_5944 => {
            let next = m.u32(at(c.ebx, 0x58))?;
            cmp(c, next, c.esi);
            if next != c.esi {
                return finish_refill(c, m);
            }
            c.edi = m.u32(at(c.ebx, 0x24))?;
            c.eax = zero(c);
            c.ecx = 0xf0;
            rep_stos(c, m, 4)?;
            c.eax = frame(c, -0x38);
            push(c, m, c.eax)?;
            call_through(c, m, SAVE_FLOATS, 0x33_595f)
        }
        0x33_595f => {
            c.ecx = m.u32(at(c.ebx, 0x54))?;
            push(c, m, 0x3c0)?;
            push_from(c, m, at(c.ebx, 0x24))?;
            m.call(c, 0x33_7276, 0x33_596f)
        }
        0x33_596f => {
            c.edi = c.eax;
            c.eax = frame(c, -0x38);
            push(c, m, c.eax)?;
            call_through(c, m, RESTORE_FLOATS, 0x33_597b)
        }
        0x33_597b => {
            cmp(c, c.edi, 1);
            if c.edi != 1 {
                m.set_u32(at(c.ebx, 0x58), c.esi)?;
                return finish_refill(c, m);
            }
            push(c, m, c.edi)?;
            push(c, m, c.esi)?;
            push(c, m, c.esi)?;
            push_from(c, m, at(c.ebx, 0x18))?;
            m.set_u32(at(c.ebx, 0x5c), 3)?;
            m.call(c, 0x37_b827, 0x33_5992)
        }
        _ => finish_refill(c, m),
    }
}

fn finish_refill(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    finish_packet(c, m)
}

fn finish_packet(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.ebx = pop(c, m)?;
    leave(c, m)?;
    m.ret(c, 4)
}

/// Decode and mix the next frame when the decoder has one.
fn decode_next(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x33_599e => {
            push(c, m, c.ebx)?;
            c.ebx = c.ecx;
            c.ecx = m.u32(at(c.ebx, 0x10))?;
            m.call(c, 0x33_6525, 0x33_59a9)
        }
        0x33_59a9 => {
            test(c, c.eax);
            if c.eax == 0 {
                c.ebx = pop(c, m)?;
                return m.ret(c, 0);
            }
            push(c, m, c.esi)?;
            c.esi = m.u32(at(c.ebx, 0x24))?;
            push(c, m, c.edi)?;
            push(c, m, 0x50)?;
            c.ecx = pop(c, m)?;
            c.edi = at(c.esi, 0x140);
            rep_movs(c, m, 4)?;
            c.ecx = c.ebx;
            m.call(c, 0x33_58a5, 0x33_59c4)
        }
        _ => {
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.ecx = c.ebx;
            c.ebx = pop(c, m)?;
            Ok(TransferAbi::jump(0x33_58cb))
        }
    }
}

/// The lowest of the five listeners' levels, unsigned.
fn quietest_level(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    push(c, m, c.esi)?;
    push(c, m, 5)?;
    c.eax = logic(c, u32::MAX);
    c.ecx = add(c, c.ecx, 0x28);
    c.esi = pop(c, m)?;
    loop {
        c.edx = m.u32(c.ecx)?;
        cmp(c, c.edx, c.eax);
        if c.edx < c.eax {
            c.eax = c.edx;
        }
        c.ecx = add(c, c.ecx, 4);
        c.esi = dec(c, c.esi);
        if c.esi == 0 {
            break;
        }
    }
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

/// Set how loud one listener slot hears this talker.
fn set_level(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x33_59ea => {
            enter(c, m)?;
            push(c, m, c.ecx)?;
            push(c, m, c.ebx)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.esi = c.ecx;
            call_through(c, m, RAISE_IRQL, 0x33_59f9)
        }
        0x33_59f9 => apply_level(c, m),
        0x33_5a78 => {
            c.ecx = low(c.ecx, m.u8(frame(c, -1))?);
            c.ebx = c.eax;
            c.eax = m.u32(frame(c, 0xc))?;
            m.set_u32(at(c.esi, c.edi.wrapping_mul(4).wrapping_add(0x28)), c.eax)?;
            call_through(c, m, LOWER_IRQL, 0x33_5a8a)
        }
        _ => finish_level(c, m),
    }
}

fn finish_level(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.eax = c.ebx;
    c.ebx = pop(c, m)?;
    leave(c, m)?;
    m.ret(c, 8)
}

fn apply_level(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.edi = m.u32(frame(c, 8))?;
    m.set_u8(frame(c, -1), c.eax as u8)?;
    c.eax = at(c.esi, 0x40);
    c.edx = m.u32(c.eax)?;
    cmp(c, c.edi, c.edx);
    if c.edi >= c.edx {
        c.ebx = E_FAIL;
        return finish_level(c, m);
    }
    push(c, m, 4)?;
    c.ecx = pop(c, m)?;
    cmp(c, c.edi, c.ecx);
    let level = m.u32(frame(c, 0xc))?;
    let own = at(c.esi, c.edi.wrapping_mul(4).wrapping_add(0x28));
    if c.edi < c.ecx {
        // One of the four speakers: set only its bin.
        cmp(c, level, u32::MAX);
        if level == u32::MAX {
            c.ecx = m.u32(at(c.esi, 0x3c))?;
            m.set_u32(at(c.ecx, c.edi.wrapping_mul(8).wrapping_add(4)), MUTED)?;
        } else {
            let previous = m.u32(own)?;
            cmp(c, previous, u32::MAX);
            if previous == u32::MAX {
                c.ecx = m.u32(at(c.esi, 0x3c))?;
                let restored = logic(c, 0);
                m.set_u32(at(c.ecx, c.edi.wrapping_mul(8).wrapping_add(4)), restored)?;
            }
        }
    } else {
        // The shared slot: set every bin past the speakers.
        cmp(c, level, u32::MAX);
        let mute = level == u32::MAX;
        let change = mute || {
            let previous = m.u32(own)?;
            cmp(c, previous, u32::MAX);
            previous == u32::MAX
        };
        if change {
            cmp(c, c.edx, c.ecx);
            if c.edx > c.ecx {
                loop {
                    c.edx = m.u32(at(c.esi, 0x3c))?;
                    let bin = at(c.edx, c.ecx.wrapping_mul(8).wrapping_add(4));
                    let value = if mute { MUTED } else { logic(c, 0) };
                    m.set_u32(bin, value)?;
                    c.ecx = inc(c, c.ecx);
                    let bins = m.u32(c.eax)?;
                    cmp(c, c.ecx, bins);
                    if c.ecx >= bins {
                        break;
                    }
                }
            }
        }
    }
    c.ecx = m.u32(at(c.esi, 0x18))?;
    push(c, m, c.eax)?;
    push(c, m, c.ecx)?;
    m.call(c, 0x37_c70a, 0x33_5a78)
}

/// Replace one speaker's mix bin, or the bins after the four speakers.
fn set_mix_bins(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x33_5a93 => {
            enter(c, m)?;
            push(c, m, c.ecx)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.esi = c.ecx;
            call_through(c, m, RAISE_IRQL, 0x33_5aa1)
        }
        0x33_5aa1 => apply_mix_bins(c, m),
        0x33_5b21 => {
            c.ecx = low(c.ecx, m.u8(frame(c, -1))?);
            c.esi = c.eax;
            call_through(c, m, LOWER_IRQL, 0x33_5b2c)
        }
        _ => finish_mix_bins(c, m),
    }
}

fn finish_mix_bins(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.edi = pop(c, m)?;
    c.eax = c.esi;
    c.esi = pop(c, m)?;
    leave(c, m)?;
    m.ret(c, 8)
}

fn apply_mix_bins(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.ecx = m.u32(frame(c, 0xc))?;
    m.set_u8(frame(c, -1), c.eax as u8)?;
    c.eax = m.u32(frame(c, 8))?;
    cmp(c, c.eax, 4);
    if c.eax < 4 {
        let count = m.u32(c.ecx)?;
        cmp(c, count, 1);
        if count != 1 {
            c.esi = E_FAIL;
            return finish_mix_bins(c, m);
        }
        c.edx = m.u32(at(c.ecx, 4))?;
        c.edx = m.u32(c.edx)?;
        c.edi = m.u32(at(c.esi, 0x3c))?;
        c.eax = shl(c, c.eax, 3);
        m.set_u32(at(c.eax, c.edi), c.edx)?;
        c.ecx = m.u32(at(c.ecx, 4))?;
        c.edx = m.u32(at(c.esi, 0x3c))?;
        c.ecx = m.u32(at(c.ecx, 4))?;
        m.set_u32(at(at(c.edx, c.eax), 4), c.ecx)?;
    } else {
        c.eax = m.u32(c.ecx)?;
        cmp(c, c.eax, 4);
        if c.eax > 4 {
            c.esi = E_FAIL;
            return finish_mix_bins(c, m);
        }
        c.edx = zero(c);
        test(c, c.eax);
        if c.eax != 0 {
            push(c, m, c.ebx)?;
            loop {
                c.edi = m.u32(at(c.ecx, 4))?;
                c.ebx = m.u32(at(c.esi, 0x3c))?;
                c.eax = c.edx;
                c.eax = shl(c, c.eax, 3);
                c.edi = m.u32(at(c.eax, c.edi))?;
                m.set_u32(at(at(c.ebx, c.eax), 0x20), c.edi)?;
                c.edi = m.u32(at(c.ecx, 4))?;
                c.ebx = m.u32(at(c.esi, 0x3c))?;
                c.edi = m.u32(at(at(c.eax, c.edi), 4))?;
                c.edx = inc(c, c.edx);
                m.set_u32(at(at(c.ebx, c.eax), 0x24), c.edi)?;
                let count = m.u32(c.ecx)?;
                cmp(c, c.edx, count);
                if c.edx >= count {
                    break;
                }
            }
            c.ebx = pop(c, m)?;
        }
        c.eax = m.u32(c.ecx)?;
        c.eax = add(c, c.eax, 4);
        m.set_u32(at(c.esi, 0x40), c.eax)?;
    }
    c.eax = m.u32(at(c.esi, 0x18))?;
    c.esi = add(c, c.esi, 0x40);
    push(c, m, c.esi)?;
    push(c, m, c.eax)?;
    m.call(c, 0x37_c70a, 0x33_5b21)
}

/// Mute one speaker's bin and keep the other three levels.
fn mute_listener(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x33_5b34 => {
            enter(c, m)?;
            c.esp = sub(c, c.esp, 0x2c);
            push(c, m, c.ebx)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.edi = c.ecx;
            call_through(c, m, RAISE_IRQL, 0x33_5b45)
        }
        0x33_5b45 => {
            m.set_u8(frame(c, -1), c.eax as u8)?;
            c.eax = m.u32(at(c.edi, 0x3c))?;
            c.edx = frame(c, -0x2c);
            c.ecx = frame(c, -0x28);
            c.ebx = zero(c);
            c.edx = sub(c, c.edx, c.eax);
            c.ecx = sub(c, c.ecx, c.eax);
            loop {
                let muted = m.u32(frame(c, 8))?;
                cmp(c, c.ebx, muted);
                c.esi = m.u32(c.eax)?;
                m.set_u32(at(c.edx, c.eax), c.esi)?;
                c.esi = MUTED;
                if c.ebx != muted {
                    c.esi = m.u32(at(c.eax, 4))?;
                }
                m.set_u32(at(c.ecx, c.eax), c.esi)?;
                c.ebx = inc(c, c.ebx);
                c.eax = add(c, c.eax, 8);
                cmp(c, c.ebx, 4);
                if c.ebx >= 4 {
                    break;
                }
            }
            c.eax = frame(c, -0x2c);
            m.set_u32(frame(c, -8), c.eax)?;
            c.eax = frame(c, -0xc);
            push(c, m, c.eax)?;
            push_from(c, m, at(c.edi, 0x18))?;
            m.set_u32(frame(c, -0xc), 4)?;
            m.call(c, 0x37_b81d, 0x33_5b8e)
        }
        0x33_5b8e => {
            c.ecx = low(c.ecx, m.u8(frame(c, -1))?);
            call_through(c, m, LOWER_IRQL, 0x33_5b97)
        }
        _ => {
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.ebx = pop(c, m)?;
            leave(c, m)?;
            m.ret(c, 4)
        }
    }
}

/// Reapply the talker's own four speaker levels.
fn restore_levels(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x33_5b9e => {
            enter(c, m)?;
            push(c, m, c.ecx)?;
            push(c, m, c.ecx)?;
            push(c, m, c.ebx)?;
            push(c, m, c.esi)?;
            c.esi = c.ecx;
            call_through(c, m, RAISE_IRQL, 0x33_5bad)
        }
        0x33_5bad => {
            c.ebx = low(c.ebx, c.eax as u8);
            c.eax = m.u32(at(c.esi, 0x3c))?;
            m.set_u32(frame(c, -4), c.eax)?;
            c.eax = frame(c, -8);
            push(c, m, c.eax)?;
            push_from(c, m, at(c.esi, 0x18))?;
            m.set_u32(frame(c, -8), 4)?;
            m.call(c, 0x37_b81d, 0x33_5bc8)
        }
        0x33_5bc8 => {
            c.ecx = low(c.ecx, c.ebx as u8);
            call_through(c, m, LOWER_IRQL, 0x33_5bd0)
        }
        _ => {
            c.esi = pop(c, m)?;
            c.ebx = pop(c, m)?;
            leave(c, m)?;
            m.ret(c, 4)
        }
    }
}

/// Call the stream's status method on the frame slot at `-8`.
fn stream_status(c: &mut CpuAbi, m: &mut Guest, resume: u32) -> Out {
    c.eax = m.u32(at(c.esi, 0x18))?;
    c.ecx = m.u32(c.eax)?;
    c.edx = frame(c, -8);
    push(c, m, c.edx)?;
    push(c, m, c.eax)?;
    call_through(c, m, at(c.ecx, 0xc), resume)
}

/// Flush the stream and queue two silent packets again.
fn restart_stream(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x33_5bd6 => {
            enter(c, m)?;
            c.esp = sub(c, c.esp, 0x20);
            let none = logic(c, 0);
            m.set_u32(frame(c, -8), none)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.esi = c.ecx;
            m.call(c, 0x37_b844, 0x33_5be9)
        }
        0x33_5be9 => stream_status(c, m, 0x33_5bf6),
        0x33_5bf6 => {
            let busy = m.u8(frame(c, -6))? & 1;
            test(c, busy.into());
            let resume = if busy != 0 { 0x33_5be9 } else { 0x33_5c01 };
            m.call(c, 0x37_b844, resume)
        }
        0x33_5c01 => {
            push(c, m, 0)?;
            push_from(c, m, at(c.esi, 0x18))?;
            m.call(c, 0x37_b818, 0x33_5c0b)
        }
        0x33_5c0b => call_through(c, m, RAISE_IRQL, 0x33_5c11),
        0x33_5c11 => {
            c.edi = m.u32(at(c.esi, 0x1c))?;
            m.set_u8(frame(c, -1), c.eax as u8)?;
            c.eax = zero(c);
            c.ecx = 0xa0;
            rep_stos(c, m, 4)?;
            c.edi = zero(c);
            stream_status(c, m, 0x33_5c2f)
        }
        0x33_5c2f => {
            let ready = m.u8(frame(c, -8))? & 1;
            test(c, ready.into());
            if ready == 0 {
                return next_silent(c, m);
            }
            push(c, m, c.edi)?;
            c.eax = frame(c, -0x20);
            push(c, m, c.eax)?;
            c.ecx = c.esi;
            m.call(c, 0x33_586d, 0x33_5c41)
        }
        0x33_5c41 => {
            c.eax = m.u32(at(c.esi, 0x18))?;
            c.ecx = m.u32(c.eax)?;
            push(c, m, 0)?;
            c.edx = frame(c, -0x20);
            push(c, m, c.edx)?;
            push(c, m, c.eax)?;
            call_through(c, m, at(c.ecx, 0x10), 0x33_5c50)
        }
        0x33_5c50 => next_silent(c, m),
        _ => {
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            leave(c, m)?;
            m.ret(c, 0)
        }
    }
}

fn next_silent(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.edi = inc(c, c.edi);
    cmp(c, c.edi, 2);
    if c.edi < 2 {
        return stream_status(c, m, 0x33_5c2f);
    }
    c.ecx = low(c.ecx, m.u8(frame(c, -1))?);
    call_through(c, m, LOWER_IRQL, 0x33_5c5f)
}

/// Start the output voice, restarting the stream behind it.
fn start_output(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x33_5c63 => {
            enter(c, m)?;
            c.esp = sub(c, c.esp, 0x10);
            push(c, m, c.ebx)?;
            push(c, m, c.esi)?;
            push_from(c, m, frame(c, 8))?;
            c.esi = c.ecx;
            push_from(c, m, frame(c, 0xc))?;
            c.ecx = m.u32(at(c.esi, 0x54))?;
            m.call(c, 0x33_74df, 0x33_5c7b)
        }
        0x33_5c7b => {
            c.ebx = c.eax;
            test(c, c.ebx);
            if (c.ebx as i32) < 0 {
                return finish_output(c, m);
            }
            push(c, m, c.edi)?;
            call_through(c, m, RAISE_IRQL, 0x33_5c88)
        }
        0x33_5c88 => {
            let shared = m.u32(frame(c, 0x10))?;
            cmp(c, shared, 0);
            push(c, m, 2)?;
            m.set_u8(frame(c, 0xb), c.eax as u8)?;
            c.edi = pop(c, m)?;
            if shared != 0 {
                c.eax = m.u32(at(c.esi, 0x44))?;
                m.set_u32(frame(c, -8), c.edi)?;
                c.eax = m.u32(at(c.eax, 4))?;
                m.set_u32(frame(c, -4), c.eax)?;
                c.eax = frame(c, -8);
                m.set_u32(frame(c, -0x10), 1)?;
                m.set_u32(frame(c, -0xc), c.eax)?;
                c.ecx = frame(c, -0x10);
            } else {
                c.ecx = at(c.esi, 0x40);
            }
            c.eax = m.u32(at(c.esi, 0x18))?;
            push(c, m, c.ecx)?;
            push(c, m, c.eax)?;
            m.call(c, 0x37_c70a, 0x33_5cbf)
        }
        0x33_5cbf => {
            c.ecx = low(c.ecx, m.u8(frame(c, 0xb))?);
            let none = logic(c, 0);
            m.set_u32(at(c.esi, 0x58), none)?;
            c.ebx = c.eax;
            call_through(c, m, LOWER_IRQL, 0x33_5cce)
        }
        0x33_5cce => {
            test(c, c.ebx);
            if (c.ebx as i32) >= 0 {
                m.set_u32(at(c.esi, 0x5c), c.edi)?;
                c.edi = m.u32(at(c.esi, 0x24))?;
                c.eax = zero(c);
                c.ecx = 0xf0;
                rep_stos(c, m, 4)?;
                c.ecx = c.esi;
                return m.call(c, 0x33_5bd6, 0x33_5ce8);
            }
            c.edi = pop(c, m)?;
            finish_output(c, m)
        }
        _ => {
            c.edi = pop(c, m)?;
            finish_output(c, m)
        }
    }
}

fn finish_output(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.esi = pop(c, m)?;
    c.eax = c.ebx;
    c.ebx = pop(c, m)?;
    leave(c, m)?;
    m.ret(c, 0xc)
}

fn pause_output(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x33_5cf1 => {
            push(c, m, c.ebx)?;
            push(c, m, c.esi)?;
            c.esi = c.ecx;
            return call_through(c, m, RAISE_IRQL, 0x33_5cfb);
        }
        0x33_5cfb => {
            let state = m.u32(at(c.esi, 0x5c))?;
            cmp(c, state, 2);
            c.ebx = low(c.ebx, c.eax as u8);
            if state == 2 {
                push(c, m, 1)?;
                push(c, m, 0)?;
                push(c, m, 0)?;
                push_from(c, m, at(c.esi, 0x18))?;
                m.set_u32(at(c.esi, 0x5c), 3)?;
                return m.call(c, 0x37_b827, 0x33_5d18);
            }
        }
        _ => {}
    }
    c.esi = pop(c, m)?;
    c.ecx = low(c.ecx, c.ebx as u8);
    c.ebx = pop(c, m)?;
    Ok(TransferAbi::jump(m.u32(LOWER_IRQL)?))
}

fn stop_output(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    let state = m.u32(at(c.ecx, 0x5c))?;
    cmp(c, state, 3);
    if state != 3 {
        return m.ret(c, 0);
    }
    m.set_u32(at(c.ecx, 0x5c), 4)?;
    c.ecx = m.u32(at(c.ecx, 0x54))?;
    Ok(TransferAbi::jump(0x33_7262))
}

/// Refill a finished stereo packet from the second half of the buffer.
fn resubmit_packet(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x33_5d38 => {
            enter(c, m)?;
            c.esp = sub(c, c.esp, 0x18);
            push(c, m, c.ebx)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            push_from(c, m, frame(c, 8))?;
            c.eax = frame(c, -0x18);
            push(c, m, c.eax)?;
            c.ebx = c.ecx;
            m.call(c, 0x33_586d, 0x33_5d4f)
        }
        0x33_5d4f => {
            c.ecx = m.u32(frame(c, -0x14))?;
            c.esi = m.u32(at(c.ebx, 0x24))?;
            c.edi = m.u32(frame(c, -0x18))?;
            c.eax = c.ecx;
            c.ecx = shr(c, c.ecx, 2);
            c.esi = add(c, c.esi, 0x140);
            rep_movs(c, m, 4)?;
            c.ecx = logic(c, c.eax & 3);
            rep_movs(c, m, 1)?;
            c.ebx = m.u32(at(c.ebx, 0x18))?;
            c.eax = m.u32(c.ebx)?;
            push(c, m, 0)?;
            c.ecx = frame(c, -0x18);
            push(c, m, c.ecx)?;
            push(c, m, c.ebx)?;
            call_through(c, m, at(c.eax, 0x10), 0x33_5d7b)
        }
        _ => {
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.ebx = pop(c, m)?;
            leave(c, m)?;
            m.ret(c, 4)
        }
    }
}

/// A stream's completion callback: pass a successful packet to its talker.
fn completion(c: &mut CpuAbi, m: &mut Guest, pc: u32, entry: u32, done: u32, resume: u32) -> Out {
    if pc == entry {
        let status = arg(c, m, 0xc)?;
        cmp(c, status, 0);
        if status == 0 {
            push_from(c, m, at(c.esp, 8))?;
            c.ecx = arg(c, m, 8)?;
            return m.call(c, done, resume);
        }
    }
    m.ret(c, 0xc)
}

fn on_stereo_packet(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    completion(c, m, pc, 0x33_5d82, 0x33_5d38, 0x33_5d96)
}

fn on_mixed_packet(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    completion(c, m, pc, 0x33_5d99, 0x33_58e5, 0x33_5dad)
}

/// Allocate the mix bins and buffers, then create the output stream.
fn create_stream(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x33_5db0 => {
            enter(c, m)?;
            c.esp = sub(c, c.esp, 0x2c);
            let none = zero(c);
            m.set_u16(frame(c, -0x14), none as u16)?;
            m.set_u32(frame(c, -0x2c), none)?;
            c.eax = zero(c);
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.edi = frame(c, -0x12);
            for _ in 0..4 {
                stos(c, m, 4)?;
            }
            c.eax = zero(c);
            c.edi = frame(c, -0x28);
            for _ in 0..5 {
                stos(c, m, 4)?;
            }
            c.eax = m.u32(frame(c, 0xc))?;
            push(c, m, 0x21)?;
            c.eax = shl(c, c.eax, 3);
            push(c, m, c.eax)?;
            c.esi = c.ecx;
            m.call(c, 0x33_463f, 0x33_5de4)
        }
        0x33_5de4 => {
            test(c, c.eax);
            m.set_u32(at(c.esi, 0x3c), c.eax)?;
            if c.eax == 0 {
                c.edi = E_OUTOFMEMORY;
                return finish_create(c, m);
            }
            copy_mix_bins(c, m)
        }
        0x33_5e3c => {
            c.edx = c.eax;
            test(c, c.edx);
            m.set_u32(at(c.esi, 0x24), c.edx)?;
            if c.edx == 0 {
                c.edi = E_OUTOFMEMORY;
                c.ebx = pop(c, m)?;
                return finish_create(c, m);
            }
            c.ecx = c.edi;
            c.edi = c.edx;
            c.edx = c.ecx;
            c.ecx = shr(c, c.ecx, 2);
            c.eax = zero(c);
            rep_stos(c, m, 4)?;
            c.ecx = c.edx;
            push(c, m, 0x21)?;
            c.ecx = logic(c, c.ecx & 3);
            push(c, m, 0x280)?;
            rep_stos(c, m, 1)?;
            m.call(c, 0x33_463f, 0x33_5e6f)
        }
        0x33_5e6f => {
            test(c, c.eax);
            m.set_u32(at(c.esi, 0x1c), c.eax)?;
            if c.eax == 0 {
                c.edi = E_OUTOFMEMORY;
                c.ebx = pop(c, m)?;
                return finish_create(c, m);
            }
            describe_stream(c, m)
        }
        0x33_5ed8 => {
            c.edi = c.eax;
            test(c, c.edi);
            if (c.edi as i32) >= 0 {
                push(c, m, 0)?;
                push_from(c, m, c.esi)?;
                return m.call(c, 0x37_b818, 0x33_5ee7);
            }
            c.ebx = pop(c, m)?;
            finish_create(c, m)
        }
        _ => {
            c.ebx = pop(c, m)?;
            finish_create(c, m)
        }
    }
}

fn finish_create(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.eax = c.edi;
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    leave(c, m)?;
    m.ret(c, 0xc)
}

fn copy_mix_bins(c: &mut CpuAbi, m: &mut Guest) -> Out {
    push(c, m, c.ebx)?;
    c.ebx = m.u32(frame(c, 8))?;
    c.ecx = m.u32(c.ebx)?;
    m.set_u32(at(c.esi, 0x40), c.ecx)?;
    c.ecx = zero(c);
    m.set_u32(at(c.esi, 0x44), c.eax)?;
    let count = m.u32(c.ebx)?;
    cmp(c, count, c.ecx);
    if count > c.ecx {
        loop {
            c.edx = m.u32(at(c.ebx, 4))?;
            c.edi = m.u32(at(c.esi, 0x3c))?;
            c.eax = c.ecx;
            c.eax = shl(c, c.eax, 3);
            c.edx = m.u32(at(c.eax, c.edx))?;
            m.set_u32(at(c.eax, c.edi), c.edx)?;
            c.edx = m.u32(at(c.ebx, 4))?;
            c.edi = m.u32(at(c.esi, 0x3c))?;
            c.edx = m.u32(at(at(c.edx, c.eax), 4))?;
            c.ecx = inc(c, c.ecx);
            m.set_u32(at(at(c.edi, c.eax), 4), c.edx)?;
            let count = m.u32(c.ebx)?;
            cmp(c, c.ecx, count);
            if c.ecx >= count {
                break;
            }
        }
    }
    c.eax = m.u32(frame(c, 0x10))?;
    c.edi = c.eax.wrapping_mul(5);
    push(c, m, 0x21)?;
    c.edi = shl(c, c.edi, 6);
    push(c, m, c.edi)?;
    m.call(c, 0x33_463f, 0x33_5e3c)
}

/// The wave format and stream description, on the stack.
fn describe_stream(c: &mut CpuAbi, m: &mut Guest) -> Out {
    let none = zero(c);
    m.set_u16(frame(c, -4), none as u16)?;
    push(c, m, 2)?;
    c.eax = pop(c, m)?;
    let packets = m.u32(frame(c, 0x10))?;
    cmp(c, packets, c.eax);
    c.ecx = frame(c, -0x14);
    m.set_u16(frame(c, -0x12), 1)?;
    m.set_u32(frame(c, -0x10), 0x1f40)?;
    m.set_u16(frame(c, -6), 0x10)?;
    m.set_u16(frame(c, -8), c.eax as u16)?;
    m.set_u32(frame(c, -0xc), 0x3e80)?;
    m.set_u16(frame(c, -0x14), 1)?;
    m.set_u32(frame(c, -0x28), c.eax)?;
    m.set_u32(frame(c, -0x24), c.ecx)?;
    m.set_u32(frame(c, -0x18), c.ebx)?;
    m.set_u32(frame(c, -0x2c), 0x4000_0000)?;
    m.set_u32(frame(c, -0x1c), c.esi)?;
    m.set_u32(frame(c, -0x20), 0x33_5d99)?;
    if packets <= c.eax {
        m.set_u32(frame(c, -0x20), 0x33_5d82)?;
    }
    c.esi = add(c, c.esi, 0x18);
    push(c, m, c.esi)?;
    c.eax = frame(c, -0x2c);
    push(c, m, c.eax)?;
    m.call(c, 0x37_d835, 0x33_5ed8)
}

/// Allocate and clear a mixer object, leaving it in `ecx`.
fn mixer_object(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    test(c, c.eax);
    if c.eax != 0 {
        let none = logic(c, 0);
        m.set_u32(c.eax, none)?;
        c.ecx = c.eax;
    } else {
        c.ecx = zero(c);
    }
    test(c, c.ecx);
    m.set_u32(at(c.esi, 0xc), c.ecx)
}

/// Ten zero bytes in the stream's scratch block.
fn clear_scratch(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    c.eax = zero(c);
    stos(c, m, 4)?;
    stos(c, m, 4)?;
    stos(c, m, 2)
}

/// Bring up a talker heard through a headset.
fn open_headset(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x33_5ef0 => {
            enter(c, m)?;
            c.esp = sub(c, c.esp, 0x28);
            push(c, m, c.ebx)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.eax = logic(c, u32::MAX);
            c.esi = c.ecx;
            c.edi = at(c.esi, 0x28);
            for _ in 0..3 {
                stos(c, m, 4)?;
            }
            push(c, m, 2)?;
            stos(c, m, 4)?;
            push(c, m, 8)?;
            push_from(c, m, frame(c, 8))?;
            stos(c, m, 4)?;
            m.call(c, 0x33_5db0, 0x33_5f12)
        }
        0x33_5f12 => {
            c.ebx = c.eax;
            test(c, c.ebx);
            if (c.ebx as i32) < 0 {
                return abandon_headset(c, m);
            }
            push(c, m, 0x8017)?;
            push(c, m, 4)?;
            m.call(c, 0x33_463f, 0x33_5f28)
        }
        0x33_5f28 => {
            mixer_object(c, m)?;
            if c.ecx == 0 {
                return headset_out_of_memory(c, m);
            }
            m.call(c, 0x33_71f8, 0x33_5f41)
        }
        0x33_5f41 => {
            c.ebx = c.eax;
            test(c, c.ebx);
            if (c.ebx as i32) < 0 {
                return abandon_headset(c, m);
            }
            push(c, m, 0x8024)?;
            push(c, m, 0xb0)?;
            m.call(c, 0x33_463f, 0x33_5f56)
        }
        0x33_5f56 => {
            test(c, c.eax);
            if c.eax != 0 {
                c.ecx = c.eax;
                return m.call(c, 0x33_568c, 0x33_5f61);
            }
            c.edx = zero(c);
            configure_headset(c, m)
        }
        0x33_5f61 => {
            c.edx = c.eax;
            configure_headset(c, m)
        }
        0x33_5f93 => {
            c.ebx = c.eax;
            test(c, c.ebx);
            if (c.ebx as i32) < 0 {
                return abandon_headset(c, m);
            }
            push(c, m, 0x21)?;
            push(c, m, 0xa)?;
            m.call(c, 0x33_463f, 0x33_5fa2)
        }
        0x33_5fa2 => {
            c.edi = c.eax;
            test(c, c.edi);
            m.set_u32(at(c.esi, 0x20), c.edi)?;
            if c.edi == 0 {
                return headset_out_of_memory(c, m);
            }
            clear_scratch(c, m)?;
            finish_headset(c, m)
        }
        _ => finish_headset(c, m),
    }
}

fn configure_headset(c: &mut CpuAbi, m: &mut Guest) -> Out {
    test(c, c.edx);
    m.set_u32(at(c.esi, 0x10), c.edx)?;
    if c.edx == 0 {
        return headset_out_of_memory(c, m);
    }
    push(c, m, 0xa)?;
    c.ebx = pop(c, m)?;
    c.eax = zero(c);
    c.ecx = c.ebx;
    c.edi = frame(c, -0x28);
    rep_stos(c, m, 4)?;
    c.eax = m.u32(SETTINGS)?;
    m.set_u32(frame(c, -0x24), c.ebx)?;
    c.eax = m.u32(at(c.eax, 0x1c))?;
    m.set_u32(frame(c, -8), c.eax)?;
    c.eax = frame(c, -0x28);
    push(c, m, c.eax)?;
    c.ecx = c.edx;
    m.call(c, 0x33_67bd, 0x33_5f93)
}

fn headset_out_of_memory(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.ebx = E_OUTOFMEMORY;
    abandon_headset(c, m)
}

fn abandon_headset(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.ecx = c.esi;
    m.call(c, 0x33_57ce, 0x33_5fb7)
}

fn finish_headset(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.eax = c.ebx;
    c.ebx = pop(c, m)?;
    leave(c, m)?;
    m.ret(c, 4)
}

fn shut_down_speaker(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x33_5fc8 => {
            push(c, m, c.esi)?;
            c.esi = c.ecx;
            m.call(c, 0x33_572e, 0x33_5fd0)
        }
        0x33_5fd0 => {
            c.ecx = m.u32(at(c.esi, 0x54))?;
            test(c, c.ecx);
            if c.ecx != 0 {
                push(c, m, 1)?;
                return m.call(c, 0x33_5818, 0x33_5fde);
            }
            free_scratch(c, m)
        }
        0x33_5fde => {
            let none = logic(c, 0);
            m.set_u32(at(c.esi, 0x54), none)?;
            free_scratch(c, m)
        }
        0x33_5fec => {
            let none = logic(c, 0);
            m.set_u32(at(c.esi, 0x20), none)?;
            push(c, m, 0x21)?;
            push_from(c, m, at(c.esi, 0x24))?;
            m.call(c, 0x33_4677, 0x33_5ffa)
        }
        _ => {
            let none = logic(c, 0);
            m.set_u32(at(c.esi, 0x24), none)?;
            c.esi = pop(c, m)?;
            m.ret(c, 0)
        }
    }
}

fn free_scratch(c: &mut CpuAbi, m: &mut Guest) -> Out {
    push(c, m, 0x21)?;
    push_from(c, m, at(c.esi, 0x20))?;
    m.call(c, 0x33_4677, 0x33_5fec)
}

/// Bring up a talker heard through a stereo stream.
fn open_stereo(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x33_6000 => {
            enter(c, m)?;
            c.esp = sub(c, c.esp, 0x40);
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            push(c, m, 2)?;
            push(c, m, 1)?;
            push_from(c, m, frame(c, 8))?;
            c.esi = c.ecx;
            m.call(c, 0x33_5db0, 0x33_6016)
        }
        0x33_6016 => {
            test(c, c.eax);
            m.set_u32(frame(c, 8), c.eax)?;
            if (c.eax as i32) < 0 {
                return abandon_stereo(c, m);
            }
            push(c, m, 0x8017)?;
            push(c, m, 4)?;
            m.call(c, 0x33_463f, 0x33_602d)
        }
        0x33_602d => {
            mixer_object(c, m)?;
            if c.ecx == 0 {
                return stereo_out_of_memory(c, m);
            }
            m.call(c, 0x33_71f8, 0x33_604a)
        }
        0x33_604a => {
            test(c, c.eax);
            m.set_u32(frame(c, 8), c.eax)?;
            if (c.eax as i32) < 0 {
                return abandon_stereo(c, m);
            }
            push(c, m, 0x8024)?;
            push(c, m, 0xb0)?;
            m.call(c, 0x33_463f, 0x33_6060)
        }
        0x33_6060 => {
            test(c, c.eax);
            if c.eax != 0 {
                c.ecx = c.eax;
                return m.call(c, 0x33_568c, 0x33_606b);
            }
            c.edx = zero(c);
            configure_stereo(c, m)
        }
        0x33_606b => {
            c.edx = c.eax;
            configure_stereo(c, m)
        }
        0x33_60af => {
            test(c, c.eax);
            m.set_u32(frame(c, 8), c.eax)?;
            if (c.eax as i32) < 0 {
                return abandon_stereo(c, m);
            }
            push(c, m, 0x21)?;
            push(c, m, 0xa)?;
            m.call(c, 0x33_463f, 0x33_60bf)
        }
        0x33_60bf => {
            c.edi = c.eax;
            test(c, c.edi);
            m.set_u32(at(c.esi, 0x20), c.edi)?;
            if c.edi == 0 {
                return stereo_out_of_memory(c, m);
            }
            clear_scratch(c, m)?;
            c.edi = m.u32(at(c.esi, 0x1c))?;
            c.eax = zero(c);
            c.ecx = 0xa0;
            rep_stos(c, m, 4)?;
            c.edi = zero(c);
            queue_silence(c, m)
        }
        0x33_60ff => {
            c.eax = m.u32(at(c.esi, 0x18))?;
            c.ecx = m.u32(c.eax)?;
            push(c, m, 0)?;
            c.edx = frame(c, -0x18);
            push(c, m, c.edx)?;
            push(c, m, c.eax)?;
            call_through(c, m, at(c.ecx, 0x10), 0x33_610e)
        }
        0x33_610e => {
            c.edi = inc(c, c.edi);
            cmp(c, c.edi, 2);
            if c.edi < 2 {
                return queue_silence(c, m);
            }
            finish_stereo(c, m)
        }
        _ => finish_stereo(c, m),
    }
}

fn configure_stereo(c: &mut CpuAbi, m: &mut Guest) -> Out {
    test(c, c.edx);
    m.set_u32(at(c.esi, 0x10), c.edx)?;
    if c.edx == 0 {
        return stereo_out_of_memory(c, m);
    }
    push(c, m, 0xa)?;
    c.eax = zero(c);
    c.ecx = pop(c, m)?;
    c.edi = frame(c, -0x40);
    rep_stos(c, m, 4)?;
    c.eax = m.u32(SETTINGS)?;
    m.set_u32(frame(c, -0x3c), 0xa)?;
    c.eax = m.u32(at(c.eax, 0x1c))?;
    push(c, m, 0x28)?;
    m.set_u32(frame(c, -0x20), c.eax)?;
    c.eax = pop(c, m)?;
    m.set_u32(frame(c, -0x30), c.eax)?;
    m.set_u32(frame(c, -0x34), c.eax)?;
    c.eax = frame(c, -0x40);
    push(c, m, c.eax)?;
    c.ecx = c.edx;
    m.set_u32(frame(c, -0x38), 0x50)?;
    m.call(c, 0x33_67bd, 0x33_60af)
}

fn queue_silence(c: &mut CpuAbi, m: &mut Guest) -> Out {
    push(c, m, c.edi)?;
    c.eax = frame(c, -0x18);
    push(c, m, c.eax)?;
    c.ecx = c.esi;
    m.call(c, 0x33_586d, 0x33_60ff)
}

fn stereo_out_of_memory(c: &mut CpuAbi, m: &mut Guest) -> Out {
    m.set_u32(frame(c, 8), E_OUTOFMEMORY)?;
    abandon_stereo(c, m)
}

fn abandon_stereo(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.ecx = c.esi;
    m.call(c, 0x33_57ce, 0x33_60d6)
}

fn finish_stereo(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.eax = m.u32(frame(c, 8))?;
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    leave(c, m)?;
    m.ret(c, 4)
}

/// Bring up a talker heard through the console speakers.
fn open_speaker(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x33_6116 => {
            for value in [c.ebx, c.ebp, c.esi, c.edi] {
                push(c, m, value)?;
            }
            push(c, m, 3)?;
            c.edi = zero(c);
            c.edi = inc(c, c.edi);
            push(c, m, c.edi)?;
            push_from(c, m, at(c.esp, 0x1c))?;
            c.esi = c.ecx;
            m.call(c, 0x33_5db0, 0x33_612b)
        }
        0x33_612b => {
            c.ebp = c.eax;
            c.ebx = zero(c);
            cmp(c, c.ebp, c.ebx);
            if (c.ebp as i32) < (c.ebx as i32) {
                return abandon_speaker(c, m);
            }
            push(c, m, 0x8029)?;
            push(c, m, 0x58)?;
            m.call(c, 0x33_463f, 0x33_613f)
        }
        0x33_613f => {
            cmp(c, c.eax, c.ebx);
            if c.eax != c.ebx {
                m.set_u32(c.eax, c.ebx)?;
                m.set_u32(at(c.eax, 0x44), c.edi)?;
                for offset in [0x48, 0x4c, 0x50, 0x54] {
                    m.set_u32(at(c.eax, offset), c.ebx)?;
                }
            } else {
                c.eax = zero(c);
            }
            cmp(c, c.eax, c.ebx);
            m.set_u32(at(c.esi, 0x54), c.eax)?;
            if c.eax == c.ebx {
                return speaker_out_of_memory(c, m);
            }
            push(c, m, 0x21)?;
            push(c, m, 0xbb)?;
            m.call(c, 0x33_463f, 0x33_616b)
        }
        0x33_616b => {
            c.edi = c.eax;
            cmp(c, c.edi, c.ebx);
            m.set_u32(at(c.esi, 0x20), c.edi)?;
            if c.edi == c.ebx {
                return speaker_out_of_memory(c, m);
            }
            clear_scratch(c, m)?;
            finish_speaker(c, m)
        }
        _ => finish_speaker(c, m),
    }
}

fn speaker_out_of_memory(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.ebp = E_OUTOFMEMORY;
    abandon_speaker(c, m)
}

fn abandon_speaker(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.ecx = c.esi;
    m.call(c, 0x33_5fc8, 0x33_6180)
}

fn finish_speaker(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.eax = c.ebp;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 4)
}

// Voice observer: who hears whom, over the sixteen talker slots.

/// The two bytes that say voice is enabled and has started.
const ENABLED: u32 = 0x004c_99b8;
const STARTED: u32 = 0x0047_6fcc;
/// The session's kind, and a bit per talker slot that is present.
const SESSION: u32 = 0x004c_9888;
const PRESENT: u32 = 0x004c_9966;
/// A bit per talker that each slot has muted.
const MUTES: u32 = 0x004c_9968;
/// The device that sends each talker's speaker flags, and its handle.
const SERVICE: u32 = 0x0047_6fc8;
const HANDLE: u32 = 0x0047_6fd8;
/// The game clock.
const CLOCK: u32 = 0x0051_0c54;

/// Whether voice is enabled and started, setting the flags of each test.
fn voice_up(c: &mut CpuAbi, m: &Guest) -> Result<bool, GuestFault> {
    for flag in [ENABLED, STARTED] {
        let byte = m.u8(flag)?;
        c.eax = low(c.eax, byte);
        test(c, byte as i8 as u32);
        if byte == 0 {
            return Ok(false);
        }
    }
    Ok(true)
}

fn test_byte(c: &mut CpuAbi, v: u8) {
    logic_flags(c, v as i8 as u32);
}

/// `shl value, cl`: a zero count changes no flag.
fn bit_shift(c: &mut CpuAbi, value: u32) -> u32 {
    match c.ecx & 31 {
        0 => value,
        count => shl(c, value, count),
    }
}

/// `movsx` of one byte.
fn signed(m: &Guest, address: u32) -> Result<u32, GuestFault> {
    Ok(m.u8(address)? as i8 as u32)
}

/// `or dword [address], bits`.
fn or_memory(c: &mut CpuAbi, m: &mut Guest, address: u32, bits: u32) -> Result<(), GuestFault> {
    let value = logic(c, m.u32(address)? | bits);
    m.set_u32(address, value)
}

/// Clear a talker's voice state.
fn clear_observer(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    push(c, m, c.edi)?;
    c.eax = zero(c);
    for offset in [4, 0x44, 0x84, 0xc8, 0x108, 0x194, 0x1d4, 0x148] {
        c.ecx = 0x10;
        c.edi = at(c.edx, offset);
        rep_stos(c, m, 4)?;
    }
    m.set_u32(at(c.edx, 0x18c), 0xffff_fc18)?;
    m.set_u32(at(c.edx, 0x188), 0xffff_ffb0)?;
    m.set_u8(at(c.edx, 0x190), 1)?;
    m.set_u8(c.edx, 1)?;
    c.edi = pop(c, m)?;
    m.ret(c, 0)
}

/// The mask of talkers on the given talker's team.
fn team_mask(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x5_6c60 => {
            c.ecx = low(c.ecx, m.u8(c.eax)?);
            push(c, m, c.ebp)?;
            c.ebp = arg(c, m, 8)?;
            push(c, m, c.edi)?;
            c.edi = zero(c);
            test_byte(c, c.ecx as u8);
            m.set_u32(at(c.esp, 0xc), c.edi)?;
            if c.ecx as u8 == 0 || !voice_up(c, m)? {
                return unteamed(c, m);
            }
            c.eax = m.u32(SESSION)?;
            cmp(c, c.eax, 2);
            if c.eax != 2 {
                cmp(c, c.eax, 3);
                if c.eax != 3 {
                    return unteamed(c, m);
                }
            }
            push(c, m, c.ebx)?;
            push(c, m, c.esi)?;
            c.esi = c.eax;
            c.ebx = zero(c);
            m.call(c, 0x5_3de0, 0x5_6cae)
        }
        0x5_6cae => {
            test(c, c.eax);
            if c.eax != 0 {
                c.ebx = m.u32(at(c.eax, 0x10d0))?;
            }
            cmp(c, c.esi, 3);
            if c.esi != 3 {
                c.esi = pop(c, m)?;
                c.eax = c.ebx;
                c.ebx = pop(c, m)?;
                c.edi = pop(c, m)?;
                c.ebp = pop(c, m)?;
                return m.ret(c, 4);
            }
            m.call(c, 0x5_4b40, 0x5_6cc6)
        }
        _ => match_teams(c, m),
    }
}

fn unteamed(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.eax = c.edi;
    c.edi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    m.ret(c, 4)
}

fn match_teams(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.edx = 1;
    c.ecx = c.ebp;
    c.edx = bit_shift(c, c.edx);
    test(c, c.ebx & c.edx);
    if c.ebx & c.edx == 0 {
        c.esi = pop(c, m)?;
        c.ebx = pop(c, m)?;
        return unteamed(c, m);
    }
    c.ecx = imul(c, c.ecx, 0x13c);
    c.edx = signed(m, at(at(c.ecx, c.eax), 0x124))?;
    c.esi = 2;
    c.edi = at(c.eax, 0x260);
    loop {
        // Four slots a round: each bit is the player and its team byte.
        for (bit, team) in [(-2i32, -0x13ci32), (-1, 0), (0, 0x13c), (1, 0x278)] {
            if bit != 0 {
                c.ecx = c.esi.wrapping_add_signed(bit);
                cmp(c, c.ecx, c.ebp);
                if c.ecx == c.ebp {
                    continue;
                }
            } else {
                cmp(c, c.esi, c.ebp);
                if c.esi == c.ebp {
                    continue;
                }
            }
            c.eax = 1;
            if bit == 0 {
                c.ecx = c.esi;
            }
            c.eax = bit_shift(c, c.eax);
            test(c, c.ebx & c.eax);
            if c.ebx & c.eax == 0 {
                continue;
            }
            cmp(c, c.edx, u32::MAX);
            c.ecx = signed(m, c.edi.wrapping_add_signed(team))?;
            if c.edx == u32::MAX {
                continue;
            }
            cmp(c, c.ecx, u32::MAX);
            if c.ecx == u32::MAX {
                continue;
            }
            cmp(c, c.edx, c.ecx);
            if c.edx == c.ecx {
                or_memory(c, m, at(c.esp, 0x14), c.eax)?;
            }
        }
        c.esi = add(c, c.esi, 4);
        c.eax = c.esi.wrapping_sub(2);
        c.edi = add(c, c.edi, 0x4f0);
        cmp(c, c.eax, 0x10);
        if (c.eax as i32) >= 0x10 {
            break;
        }
    }
    c.eax = arg(c, m, 0x14)?;
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.edi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    m.ret(c, 4)
}

/// Work out, for one listener, how each talker is heard, then send it.
fn update_listener(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x5_6df0 => {
            c.eax = arg(c, m, 4)?;
            c.ecx = low(c.ecx, m.u8(c.eax)?);
            c.esp = sub(c, c.esp, 0xcc);
            test_byte(c, c.ecx as u8);
            push(c, m, c.ebp)?;
            c.ebp = arg(c, m, 0xd8)?;
            if c.ecx as u8 == 0 || !voice_up(c, m)? {
                return finish_listener(c, m);
            }
            c.eax = m.u32(SESSION)?;
            cmp(c, c.eax, 1);
            c.eax = low(c.eax, u8::from(c.eax == 1));
            test_byte(c, c.eax as u8);
            if c.eax as u8 == 0 {
                return finish_listener(c, m);
            }
            push(c, m, c.ebp)?;
            c.eax = SERVICE;
            m.call(c, 0x5_5130, 0x5_6e44)
        }
        0x5_6e44 => {
            test_byte(c, c.eax as u8);
            if c.eax as u8 == 0 {
                return finish_listener(c, m);
            }
            push(c, m, c.ebx)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            m.call(c, 0x5_4d20, 0x5_6e54)
        }
        0x5_6e54 => {
            c.ecx = c.ebp;
            m.set_u32(at(c.esp, 0x18), c.eax)?;
            m.call(c, 0x5_4df0, 0x5_6e5f)
        }
        0x5_6e5f => {
            c.esi = zero(c);
            m.set_u8(at(c.esp, 0x13), c.eax as u8)?;
            c.ecx = 0x2f;
            c.eax = zero(c);
            c.edi = at(c.esp, 0x20);
            m.set_u32(at(c.esp, 0x1c), c.esi)?;
            rep_stos(c, m, 4)?;
            c.ecx = at(c.esp, 0x20);
            m.set_u32(at(c.esp, 0x14), c.ecx)?;
            next_talker(c, m)
        }
        0x5_6e9c => {
            test_byte(c, c.eax as u8);
            if c.eax as u8 == 0 {
                return record_talker(c, m);
            }
            c.eax = low(c.eax, m.u8(at(c.esp, 0x13))?);
            test_byte(c, c.eax as u8);
            if c.eax as u8 == 0 {
                return record_talker(c, m);
            }
            c.ecx = arg(c, m, 0xe8)?;
            push(c, m, c.ecx)?;
            c.ecx = arg(c, m, 0xe4)?;
            push(c, m, c.ebp)?;
            c.eax = c.esi;
            m.call(c, 0x5_7c20, 0x5_6ebf)
        }
        0x5_6ebf => {
            push(c, m, c.ebp)?;
            c.edx = c.esi;
            c.edi = c.eax;
            m.call(c, 0x5_7d60, 0x5_6ec9)
        }
        0x5_6ec9 => {
            cmp(c, c.edi, 1);
            c.ebx = c.eax;
            if c.edi == 1 {
                c.edx = m.u32(CLOCK)?;
                c.eax = m.u32(at(c.edx, 8))?;
                c.ecx = arg(c, m, 0xe0)?;
                m.set_u32(at(c.ecx, c.ebp.wrapping_mul(4).wrapping_add(0x148)), c.eax)?;
            }
            cmp(c, c.ebx, 3);
            if c.ebx == 3 {
                c.edi = c.ebp;
                c.eax = c.esi;
                return m.call(c, 0x5_7a80, 0x5_6ef5);
            }
            mix_talker(c, m)
        }
        0x5_6ef5 => {
            c.edx = arg(c, m, 0x14)?;
            let distance = u32::from_le_bytes([c.xmm[0][0], c.xmm[0][1], c.xmm[0][2], c.xmm[0][3]]);
            m.set_u32(at(c.edx, 4), distance)?;
            mix_talker(c, m)
        }
        _ => {
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.ebx = pop(c, m)?;
            finish_listener(c, m)
        }
    }
}

fn finish_listener(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.ebp = pop(c, m)?;
    c.esp = add(c, c.esp, 0xcc);
    m.ret(c, 0xc)
}

fn next_talker(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.eax = arg(c, m, 0x18)?;
    c.edx = 1;
    c.ecx = c.esi;
    c.edx = bit_shift(c, c.edx);
    c.edi = zero(c);
    test(c, c.eax & c.edx);
    if c.eax & c.edx != 0 {
        return m.call(c, 0x5_4df0, 0x5_6e9c);
    }
    record_talker(c, m)
}

fn mix_talker(c: &mut CpuAbi, m: &mut Guest) -> Out {
    test(c, c.ebx);
    c.edi = c.ebx;
    if c.ebx != 0 {
        c.eax = arg(c, m, 0xe0)?;
        c.ecx = c.ebp;
        c.edx = 1;
        c.edx = bit_shift(c, c.edx);
        or_memory(c, m, at(c.eax, 0xc4), c.edx)?;
    }
    record_talker(c, m)
}

/// Keep this talker's slot and level for the sort, then go on.
fn record_talker(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.eax = arg(c, m, 0x14)?;
    m.set_u32(c.eax.wrapping_sub(4), c.esi)?;
    c.eax = add(c, c.eax, 0xc);
    m.set_u32(c.eax.wrapping_sub(0xc), c.edi)?;
    c.esi = inc(c, c.esi);
    cmp(c, c.esi, 0x10);
    m.set_u32(at(c.esp, 0x14), c.eax)?;
    if (c.esi as i32) < 0x10 {
        return next_talker(c, m);
    }
    push(c, m, 0x10)?;
    c.eax = at(c.esp, 0x20);
    push(c, m, c.eax)?;
    c.eax = arg(c, m, 0xe8)?;
    push(c, m, c.ebp)?;
    m.call(c, 0x5_7eb0, 0x5_6f49)
}

/// Set, for every present pair, whether one talker may be heard.
fn update_audibility(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x5_7360 => {
            c.esp = sub(c, c.esp, 0xc);
            for value in [c.ebx, c.ebp, c.esi, c.edi] {
                push(c, m, value)?;
            }
            m.call(c, 0x5_4d20, 0x5_736c)
        }
        0x5_736c => {
            m.set_u32(at(c.esp, 0x18), c.eax)?;
            c.eax = low(c.eax, m.u8(ENABLED)?);
            c.ebp = zero(c);
            c.esi = zero(c);
            test_byte(c, c.eax as u8);
            if c.eax as u8 != 0 {
                c.eax = low(c.eax, m.u8(STARTED)?);
                test_byte(c, c.eax as u8);
                if c.eax as u8 != 0 {
                    return m.call(c, 0x5_3de0, 0x5_738b);
                }
            }
            clear_audible(c, m)
        }
        0x5_738b => {
            cmp(c, c.eax, c.ebp);
            if c.eax != c.ebp {
                c.esi = at(c.eax, 0x10d4);
            }
            clear_audible(c, m)
        }
        0x5_73ca => {
            cmp(c, c.eax, c.ebp);
            if c.eax != c.ebp {
                c.eax = m.u32(at(c.eax, 0x10d0))?;
                m.set_u32(at(c.esp, 0x14), c.eax)?;
            }
            present_pairs(c, m)
        }
        0x5_7428 => {
            test_byte(c, c.eax as u8);
            if c.eax as u8 == 0 {
                return next_listener(c, m);
            }
            m.call(c, 0x5_4e60, 0x5_7435)
        }
        0x5_7435 => {
            test(c, c.eax);
            if c.eax == 0 {
                return next_listener(c, m);
            }
            c.ebx = m.u32(at(c.eax, 0x24))?;
            cmp(c, c.ebx, u32::MAX);
            if c.ebx == u32::MAX {
                return next_listener(c, m);
            }
            let unit = m.u16(at(c.eax, 0x28))?;
            c.eax = (c.eax & !0xffff) | u32::from(unit);
            sub_flags(c, unit.into(), 0xffff, 16);
            if unit == 0xffff {
                return next_listener(c, m);
            }
            c.edi = unit as i16 as u32;
            m.call(c, 0x14_7da5, 0x5_745b)
        }
        0x5_745b => {
            test_byte(c, c.eax as u8);
            if c.eax as u8 != 0 {
                return next_listener(c, m);
            }
            c.edi = arg(c, m, 0x20)?;
            push(c, m, c.ebx)?;
            c.eax = c.esi;
            m.call(c, 0x5_7620, 0x5_746b)
        }
        0x5_746b => {
            c.ecx = c.esi;
            c.eax = c.edi;
            m.call(c, 0x5_7790, 0x5_7474)
        }
        0x5_7474 => {
            test_byte(c, c.eax as u8);
            if c.eax as u8 == 0 {
                return next_listener(c, m);
            }
            c.ebx = zero(c);
            next_speaker(c, m)
        }
        0x5_749e => {
            test_byte(c, c.eax as u8);
            if c.eax as u8 == 0 {
                return advance_speaker(c, m);
            }
            c.eax = c.ebx;
            c.ecx = c.esi;
            m.call(c, 0x5_7270, 0x5_74ab)
        }
        _ => {
            test_byte(c, c.eax as u8);
            let heard = c.eax as u8 != 0;
            c.eax = m.u32(c.ebp)?;
            if heard {
                c.eax = logic(c, c.eax | c.edi);
            } else {
                c.edi = !c.edi;
                c.eax = logic(c, c.eax & c.edi);
            }
            m.set_u32(c.ebp, c.eax)?;
            advance_speaker(c, m)
        }
    }
}

fn clear_audible(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.ebx = arg(c, m, 0x20)?;
    c.ebx = add(c, c.ebx, 0x44);
    c.eax = zero(c);
    cmp(c, c.esi, c.ebp);
    c.ecx = 0x10;
    c.edi = c.ebx;
    rep_stos(c, m, 4)?;
    if c.esi == c.ebp {
        return finish_audibility(c, m);
    }
    c.eax = low(c.eax, m.u8(ENABLED)?);
    test_byte(c, c.eax as u8);
    m.set_u32(at(c.esp, 0x14), c.ebp)?;
    if c.eax as u8 != 0 {
        c.eax = low(c.eax, m.u8(STARTED)?);
        test_byte(c, c.eax as u8);
        if c.eax as u8 != 0 {
            return m.call(c, 0x5_3de0, 0x5_73ca);
        }
    }
    present_pairs(c, m)
}

fn present_pairs(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.eax = low(c.eax, m.u8(ENABLED)?);
    test_byte(c, c.eax as u8);
    m.set_u32(at(c.esp, 0x10), c.ebp)?;
    if c.eax as u8 != 0 {
        c.eax = low(c.eax, m.u8(STARTED)?);
        test_byte(c, c.eax as u8);
        if c.eax as u8 != 0 {
            c.ecx = m.u16(PRESENT)?.into();
            m.set_u32(at(c.esp, 0x10), c.ecx)?;
        }
    }
    c.esi = zero(c);
    c.ebp = c.ebx;
    listener(c, m)
}

fn listener(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.edx = arg(c, m, 0x18)?;
    c.eax = 1;
    c.ecx = c.esi;
    c.eax = bit_shift(c, c.eax);
    test(c, c.edx & c.eax);
    if c.edx & c.eax != 0 {
        c.ecx = arg(c, m, 0x10)?;
        test(c, c.ecx & c.eax);
        if c.ecx & c.eax != 0 {
            c.ecx = c.esi;
            return m.call(c, 0x5_4df0, 0x5_7428);
        }
    }
    next_listener(c, m)
}

fn next_listener(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.esi = inc(c, c.esi);
    c.ebp = add(c, c.ebp, 4);
    cmp(c, c.esi, 0x10);
    if (c.esi as i32) < 0x10 {
        return listener(c, m);
    }
    finish_audibility(c, m)
}

fn next_speaker(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.edx = arg(c, m, 0x14)?;
    c.edi = 1;
    c.ecx = c.ebx;
    c.edi = bit_shift(c, c.edi);
    test(c, c.edx & c.edi);
    if c.edx & c.edi != 0 {
        c.eax = arg(c, m, 0x18)?;
        test(c, c.eax & c.edi);
        if c.eax & c.edi == 0 {
            return m.call(c, 0x5_4df0, 0x5_749e);
        }
    }
    advance_speaker(c, m)
}

fn advance_speaker(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.ebx = inc(c, c.ebx);
    cmp(c, c.ebx, 0x10);
    if (c.ebx as i32) < 0x10 {
        return next_speaker(c, m);
    }
    next_listener(c, m)
}

fn finish_audibility(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 0xc);
    m.ret(c, 4)
}

/// Set, for every present pair, whether they share a team or channel.
fn update_teams(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x5_77d0 => {
            c.esp = sub(c, c.esp, 0x10);
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            m.call(c, 0x5_4d20, 0x5_77da)
        }
        0x5_77da => {
            m.set_u32(at(c.esp, 0x10), c.eax)?;
            c.eax = low(c.eax, m.u8(ENABLED)?);
            c.esi = zero(c);
            test_byte(c, c.eax as u8);
            if c.eax as u8 != 0 {
                c.eax = low(c.eax, m.u8(STARTED)?);
                test_byte(c, c.eax as u8);
                if c.eax as u8 != 0 {
                    return m.call(c, 0x5_3de0, 0x5_77f7);
                }
            }
            present_mask(c, m)
        }
        0x5_77f7 => {
            test(c, c.eax);
            if c.eax != 0 {
                c.esi = at(c.eax, 0x10d4);
            }
            present_mask(c, m)
        }
        0x5_7820 => {
            test(c, c.eax);
            if c.eax != 0 {
                c.eax = m.u32(at(c.eax, 0x10d0))?;
                m.set_u32(at(c.esp, 0xc), c.eax)?;
            }
            clear_teams(c, m)
        }
        0x5_787d => {
            test_byte(c, c.eax as u8);
            if c.eax as u8 == 0 {
                return next_row(c, m);
            }
            c.eax = c.edi;
            m.call(c, 0x5_89e0, 0x5_788c)
        }
        0x5_788c => {
            test_byte(c, c.eax as u8);
            if c.eax as u8 != 0 {
                return next_row(c, m);
            }
            c.edi = zero(c);
            c.ebp = c.esi;
            next_column(c, m)
        }
        0x5_78c0 => {
            test_byte(c, c.eax as u8);
            if c.eax as u8 == 0 {
                return advance_column(c, m);
            }
            c.eax = c.edi;
            m.call(c, 0x5_89e0, 0x5_78cb)
        }
        0x5_78cb => {
            test_byte(c, c.eax as u8);
            if c.eax as u8 != 0 {
                return advance_column(c, m);
            }
            m.call(c, 0x5_3d40, 0x5_78d4)
        }
        0x5_78d4 => {
            test_byte(c, c.eax as u8);
            if c.eax as u8 == 0 {
                return join_pair(c, m);
            }
            m.call(c, 0x5_3d90, 0x5_78dd)
        }
        0x5_78dd => {
            test_byte(c, c.eax as u8);
            if c.eax as u8 != 0 {
                c.eax = arg(c, m, 0x24)?;
                push(c, m, c.eax)?;
                return m.call(c, 0x19_2950, 0x5_78eb);
            }
            c.ecx = arg(c, m, 0x10)?;
            c.eax = signed(m, c.ecx)?;
            cmp(c, c.eax, u32::MAX);
            c.ecx = signed(m, c.ebp)?;
            if c.eax == u32::MAX {
                return advance_column(c, m);
            }
            cmp(c, c.ecx, u32::MAX);
            if c.ecx == u32::MAX {
                return advance_column(c, m);
            }
            cmp(c, c.eax, c.ecx);
            if c.eax != c.ecx {
                return advance_column(c, m);
            }
            join_pair(c, m)
        }
        0x5_78eb => {
            test_byte(c, c.eax as u8);
            if c.eax as u8 != 0 {
                return advance_column(c, m);
            }
            push(c, m, c.edi)?;
            m.call(c, 0x19_2950, 0x5_78f5)
        }
        _ => {
            test_byte(c, c.eax as u8);
            if c.eax as u8 != 0 {
                return advance_column(c, m);
            }
            join_pair(c, m)
        }
    }
}

fn present_mask(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.eax = low(c.eax, m.u8(ENABLED)?);
    test_byte(c, c.eax as u8);
    m.set_u32(at(c.esp, 0xc), 0)?;
    if c.eax as u8 != 0 {
        c.eax = low(c.eax, m.u8(STARTED)?);
        test_byte(c, c.eax as u8);
        if c.eax as u8 != 0 {
            return m.call(c, 0x5_3de0, 0x5_7820);
        }
    }
    clear_teams(c, m)
}

fn clear_teams(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.edx = arg(c, m, 0x1c)?;
    c.edx = add(c, c.edx, 0x84);
    c.eax = zero(c);
    test(c, c.esi);
    c.ecx = 0x10;
    c.edi = c.edx;
    rep_stos(c, m, 4)?;
    if c.esi == 0 {
        return finish_teams(c, m);
    }
    c.edi = zero(c);
    push(c, m, c.ebx)?;
    c.esi = add(c, c.esi, 0x124);
    push(c, m, c.ebp)?;
    m.set_u32(at(c.esp, 0x24), c.edi)?;
    c.ebx = c.edx;
    m.set_u32(at(c.esp, 0x1c), c.esi)?;
    m.set_u32(at(c.esp, 0x10), c.esi)?;
    next_pair_row(c, m)
}

fn next_pair_row(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.eax = arg(c, m, 0x18)?;
    c.edx = 1;
    c.ecx = c.edi;
    c.edx = bit_shift(c, c.edx);
    test(c, c.eax & c.edx);
    if c.eax & c.edx != 0 {
        return m.call(c, 0x5_4df0, 0x5_787d);
    }
    next_row(c, m)
}

fn next_row(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.edx = arg(c, m, 0x10)?;
    c.edi = inc(c, c.edi);
    c.edx = add(c, c.edx, 0x13c);
    c.ebx = add(c, c.ebx, 4);
    cmp(c, c.edi, 0x10);
    m.set_u32(at(c.esp, 0x24), c.edi)?;
    m.set_u32(at(c.esp, 0x10), c.edx)?;
    if (c.edi as i32) < 0x10 {
        return next_pair_row(c, m);
    }
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    finish_teams(c, m)
}

fn next_column(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.ecx = c.edi;
    c.esi = 1;
    c.esi = bit_shift(c, c.esi);
    c.ecx = arg(c, m, 0x14)?;
    test(c, c.ecx & c.esi);
    if c.ecx & c.esi != 0 {
        c.edx = arg(c, m, 0x18)?;
        test(c, c.edx & c.esi);
        if c.edx & c.esi == 0 {
            c.ecx = c.edi;
            return m.call(c, 0x5_4df0, 0x5_78c0);
        }
    }
    advance_column(c, m)
}

fn join_pair(c: &mut CpuAbi, m: &mut Guest) -> Out {
    or_memory(c, m, c.ebx, c.esi)?;
    advance_column(c, m)
}

fn advance_column(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.edi = inc(c, c.edi);
    c.ebp = add(c, c.ebp, 0x13c);
    cmp(c, c.edi, 0x10);
    if (c.edi as i32) < 0x10 {
        return next_column(c, m);
    }
    c.edi = arg(c, m, 0x24)?;
    c.esi = arg(c, m, 0x1c)?;
    next_row(c, m)
}

fn finish_teams(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.esp = add(c, c.esp, 0x10);
    m.ret(c, 4)
}

/// Recompute every present listener's levels.
fn update_all(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x5_7960 => {
            enter(c, m)?;
            c.esp = logic(c, c.esp & !7);
            c.esp = sub(c, c.esp, 0xcc);
            push(c, m, c.ebx)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            m.call(c, 0x5_4d20, 0x5_7974)
        }
        0x5_7974 => {
            m.set_u32(at(c.esp, 0xc), c.eax)?;
            c.eax = low(c.eax, m.u8(ENABLED)?);
            c.esi = zero(c);
            test_byte(c, c.eax as u8);
            m.set_u32(at(c.esp, 0x10), c.esi)?;
            if c.eax as u8 != 0 {
                c.eax = low(c.eax, m.u8(STARTED)?);
                test_byte(c, c.eax as u8);
                if c.eax as u8 != 0 {
                    c.eax = m.u16(PRESENT)?.into();
                    m.set_u32(at(c.esp, 0x10), c.eax)?;
                }
            }
            c.ecx = m.u32(frame(c, 8))?;
            m.set_u32(at(c.ecx, 0xc4), c.esi)?;
            c.ebx = zero(c);
            update_one(c, m)
        }
        0x5_79f6 => {
            test_byte(c, c.eax as u8);
            if c.eax as u8 == 0 {
                return advance_one(c, m);
            }
            c.ecx = 0x2f;
            c.eax = zero(c);
            c.edi = at(c.esp, 0x1c);
            m.set_u32(at(c.esp, 0x18), c.esi)?;
            rep_stos(c, m, 4)?;
            c.edi = at(c.esp, 0x1c);
            rank_talker(c, m)
        }
        0x5_7a2c => {
            push(c, m, c.ebx)?;
            c.edx = c.esi;
            m.call(c, 0x5_7d60, 0x5_7a34)
        }
        0x5_7a34 => {
            test(c, c.eax);
            if c.eax != 0 {
                c.edx = arg(c, m, 0x14)?;
                c.ecx = m.u32(frame(c, 8))?;
                or_memory(c, m, at(c.ecx, 0xc4), c.edx)?;
            }
            store_rank(c, m)
        }
        _ => {
            c.esi = zero(c);
            advance_one(c, m)
        }
    }
}

fn update_one(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.edx = arg(c, m, 0xc)?;
    c.eax = 1;
    c.ecx = c.ebx;
    c.eax = bit_shift(c, c.eax);
    test(c, c.edx & c.eax);
    m.set_u32(at(c.esp, 0x14), c.eax)?;
    if c.edx & c.eax != 0 {
        return advance_one(c, m);
    }
    c.ecx = arg(c, m, 0x10)?;
    test(c, c.ecx & c.eax);
    if c.ecx & c.eax == 0 || !voice_up(c, m)? {
        return advance_one(c, m);
    }
    push(c, m, c.ebx)?;
    c.eax = SERVICE;
    m.call(c, 0x5_5130, 0x5_79f6)
}

fn rank_talker(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.ecx = c.esi;
    c.edx = 1;
    c.edx = bit_shift(c, c.edx);
    c.ecx = arg(c, m, 0xc)?;
    c.eax = zero(c);
    test(c, c.ecx & c.edx);
    if c.ecx & c.edx != 0 {
        c.eax = c.ebx;
        c.ecx = c.esi;
        return m.call(c, 0x5_7b60, 0x5_7a2c);
    }
    store_rank(c, m)
}

fn store_rank(c: &mut CpuAbi, m: &mut Guest) -> Out {
    m.set_u32(c.edi.wrapping_sub(4), c.esi)?;
    m.set_u32(c.edi, c.eax)?;
    c.edi = add(c, c.edi, 0xc);
    c.esi = inc(c, c.esi);
    cmp(c, c.esi, 0x10);
    if (c.esi as i32) < 0x10 {
        return rank_talker(c, m);
    }
    push(c, m, 0x10)?;
    c.eax = at(c.esp, 0x1c);
    push(c, m, c.eax)?;
    c.eax = m.u32(frame(c, 8))?;
    push(c, m, c.ebx)?;
    m.call(c, 0x5_7eb0, 0x5_7a63)
}

fn advance_one(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.ebx = inc(c, c.ebx);
    cmp(c, c.ebx, 0x10);
    if (c.ebx as i32) < 0x10 {
        return update_one(c, m);
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    // 0x57a72 is MOV ESP, EBP followed by POP EBP. The first
    // instruction has already committed if the stack read faults.
    c.esp = c.ebp;
    c.ebp = pop(c, m)?;
    m.ret(c, 4)
}

/// Whether the slot `edx` has muted `ebp` through the mute table.
fn mutes(c: &mut CpuAbi, m: &Guest, row: u32, column: u32) -> Result<bool, GuestFault> {
    c.eax = m.u16(at(MUTES, row.wrapping_mul(2)))?.into();
    c.ebx = 1;
    c.ecx = column;
    c.ebx = bit_shift(c, c.ebx);
    test(c, c.ebx & c.eax);
    c.eax = low(c.eax, u8::from(c.ebx & c.eax != 0));
    test_byte(c, c.eax as u8);
    Ok(c.eax as u8 != 0)
}

/// How one talker is heard by one listener: 0 not, 1 near, 2 or 3 by radio.
fn hearing(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x5_7d60 => {
            for value in [c.ecx, c.ebx, c.ebp] {
                push(c, m, value)?;
            }
            c.ebp = arg(c, m, 0x10)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.edi = c.eax;
            c.eax = low(c.eax, m.u8(ENABLED)?);
            c.esi = zero(c);
            test_byte(c, c.eax as u8);
            if c.eax as u8 != 0 {
                c.ebx = low(c.ebx, m.u8(STARTED)?);
                test_byte(c, c.ebx as u8);
                if c.ebx as u8 != 0 {
                    c.eax = m.u16(at(MUTES, c.edx.wrapping_mul(2)))?.into();
                    c.ecx = 1;
                    m.set_u32(at(c.esp, 0x10), c.ecx)?;
                    c.ecx = c.ebp;
                    c.ebp = arg(c, m, 0x10)?;
                    c.ebp = bit_shift(c, c.ebp);
                    test(c, c.ebp & c.eax);
                    c.eax = low(c.eax, u8::from(c.ebp & c.eax != 0));
                    test_byte(c, c.eax as u8);
                    if c.eax as u8 != 0 {
                        return deaf(c, m);
                    }
                    test_byte(c, c.ebx as u8);
                    c.ebp = c.ecx;
                    if c.ebx as u8 != 0 && mutes(c, m, c.ebp, c.edx)? {
                        return deaf(c, m);
                    }
                }
            }
            cmp(c, c.edi, 3);
            match c.edi {
                1 => m.call(c, 0x5_4d00, 0x5_7dd3),
                2 => {
                    c.esi = 2;
                    check_unit(c, m)
                }
                3 => {
                    c.esi = 3;
                    check_unit(c, m)
                }
                0 => deaf(c, m),
                _ => heard(c, m),
            }
        }
        0x5_7dd3 => {
            c.esi = c.eax;
            c.eax = 1;
            c.ecx = c.edx;
            c.eax = bit_shift(c, c.eax);
            c.esi = logic(c, c.esi & c.eax);
            let carry = u32::from(c.esi != 0);
            sub_flags(c, 0, c.esi, 32);
            sub_flags(c, 0, carry, 32);
            c.esi = 0u32.wrapping_sub(carry);
            c.esi = add(c, c.esi, 2);
            check_unit(c, m)
        }
        0x5_7dfc => {
            cmp(c, c.eax, u32::MAX);
            if c.eax == u32::MAX {
                return deaf(c, m);
            }
            push(c, m, c.eax)?;
            m.call(c, 0x5_4f90, 0x5_7e07)
        }
        0x5_7e07 => {
            c.eax = dec(c, c.eax);
            if c.eax == 0 {
                cmp(c, c.esi, 3);
                if c.esi != 3 {
                    c.esi = 2;
                }
                return m.call(c, 0x5_4d20, 0x5_7e46);
            }
            c.eax = dec(c, c.eax);
            if c.eax == 0 {
                c.esi = 1;
                return heard(c, m);
            }
            c.eax = dec(c, c.eax);
            if c.eax == 0 {
                return deaf(c, m);
            }
            cmp(c, c.esi, 2);
            if c.esi != 2 {
                cmp(c, c.esi, 3);
                if c.esi != 3 {
                    return heard(c, m);
                }
            }
            m.call(c, 0x5_4d20, 0x5_7e46)
        }
        _ => {
            c.edx = zero(c);
            loop {
                c.edi = 1;
                c.ecx = c.edx;
                c.edi = bit_shift(c, c.edi);
                test(c, c.eax & c.edi);
                if c.eax & c.edi != 0 {
                    let mut up = true;
                    for flag in [ENABLED, STARTED] {
                        let byte = m.u8(flag)?;
                        c.ecx = low(c.ecx, byte);
                        test_byte(c, byte);
                        if byte == 0 {
                            up = false;
                            break;
                        }
                    }
                    if up {
                        c.edi = m.u16(at(MUTES, c.edx.wrapping_mul(2)))?.into();
                        c.ecx = c.ebp;
                        c.ebx = 1;
                        c.ebx = bit_shift(c, c.ebx);
                        test(c, c.ebx & c.edi);
                        c.ecx = low(c.ecx, u8::from(c.ebx & c.edi != 0));
                        test_byte(c, c.ecx as u8);
                        if c.ecx as u8 != 0 {
                            return deaf(c, m);
                        }
                    }
                }
                c.edx = inc(c, c.edx);
                cmp(c, c.edx, 0x10);
                if (c.edx as i32) >= 0x10 {
                    break;
                }
            }
            heard(c, m)
        }
    }
}

fn check_unit(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.eax = c.edx;
    m.call(c, 0x5_4c20, 0x5_7dfc)
}

fn deaf(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.esi = zero(c);
    heard(c, m)
}

fn heard(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.edi = pop(c, m)?;
    c.eax = c.esi;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.ecx = pop(c, m)?;
    m.ret(c, 4)
}

/// Record who a listener hears and tell the voice device.
fn send_flags(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x5_83c0 => {
            c.esp = sub(c, c.esp, 0x20);
            c.ecx = arg(c, m, 0x28)?;
            for value in [c.ebx, c.ebp, c.esi] {
                push(c, m, value)?;
            }
            c.eax = 1;
            c.eax = bit_shift(c, c.eax);
            push(c, m, c.edi)?;
            c.edi = zero(c);
            c.esi = c.edx;
            c.ebx = zero(c);
            m.set_u32(at(c.esp, 0x10), c.edi)?;
            m.set_u32(at(c.esp, 0x14), c.eax)?;
            c.esi = add(c, c.esi, 0x108);
            gather_slot(c, m)
        }
        0x5_840c => {
            c.edx = 1;
            c.ecx = c.ebx;
            c.edx = bit_shift(c, c.edx);
            test(c, c.edx & c.eax);
            if c.edx & c.eax != 0 && voice_up(c, m)? {
                return m.call(c, 0x5_3de0, 0x5_8430);
            }
            c.eax = arg(c, m, 0x14)?;
            mark_slot(c, m)
        }
        0x5_8430 => {
            test(c, c.eax);
            if c.eax != 0 {
                c.eax = add(c, c.eax, 0x10d4);
                if c.eax != 0 {
                    c.ebp = m.u32(at(at(c.edi, c.eax), 0x14))?;
                }
            }
            c.eax = arg(c, m, 0x14)?;
            mark_slot(c, m)
        }
        0x5_8509 => {
            c.eax = low(c.eax, m.u8(STARTED)?);
            test_byte(c, c.eax as u8);
            if c.eax as u8 == 0 {
                return next_view(c, m);
            }
            c.eax = zero(c);
            push(c, m, c.eax)?;
            push(c, m, c.ebp)?;
            c.esp = sub(c, c.esp, 0xc);
            c.edx = c.esp;
            m.set_u32(c.edx, c.esi)?;
            m.set_u32(at(c.edx, 4), c.edi)?;
            m.set_u32(at(c.esp, 0x38), c.eax)?;
            m.set_u32(at(c.esp, 0x3c), c.eax)?;
            m.set_u32(at(c.edx, 8), c.eax)?;
            c.eax = m.u32(HANDLE)?;
            push(c, m, c.eax)?;
            m.call(c, 0x33_2e58, 0x5_8567)
        }
        _ => next_view(c, m),
    }
}

fn gather_slot(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.ecx = low(c.ecx, m.u8(ENABLED)?);
    c.ebp = logic(c, u32::MAX);
    test_byte(c, c.ecx as u8);
    if c.ecx as u8 != 0 {
        c.ecx = low(c.ecx, m.u8(STARTED)?);
        test_byte(c, c.ecx as u8);
        if c.ecx as u8 != 0 {
            return m.call(c, 0x5_4d20, 0x5_840c);
        }
    }
    mark_slot(c, m)
}

fn mark_slot(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.ecx = c.ebx;
    c.edx = 1;
    c.edx = bit_shift(c, c.edx);
    c.ecx = arg(c, m, 0x34)?;
    test(c, c.ecx & c.edx);
    let chosen = c.ecx & c.edx != 0;
    c.edx = m.u32(c.esi)?;
    if chosen {
        c.edx = logic(c, c.edx | c.eax);
        cmp(c, c.ebp, u32::MAX);
        m.set_u32(c.esi, c.edx)?;
        if c.ebp != u32::MAX {
            c.ecx = c.ebp;
            c.edx = 1;
            c.edx = bit_shift(c, c.edx);
            or_memory(c, m, at(c.esp, 0x10), c.edx)?;
        }
    } else {
        c.ecx = !c.eax;
        c.edx = logic(c, c.edx & c.ecx);
        m.set_u32(c.esi, c.edx)?;
    }
    c.edi = add(c, c.edi, 0x13c);
    c.ebx = inc(c, c.ebx);
    c.esi = add(c, c.esi, 4);
    cmp(c, c.edi, 0x13c0);
    if (c.edi as i32) < 0x13c0 {
        return gather_slot(c, m);
    }
    c.edx = zero(c);
    c.ebp = zero(c);
    send_view(c, m)
}

/// Tell the device whether this view hears the gathered talkers.
fn send_view(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.ecx = c.ebp;
    c.eax = 1;
    c.eax = bit_shift(c, c.eax);
    c.ecx = arg(c, m, 0x10)?;
    test(c, c.ecx & c.eax);
    if c.ecx & c.eax != 0 {
        c.eax = at(c.esp, 0x14);
        m.set_u32(at(c.esp, 0x20), c.edx)?;
        m.set_u32(at(c.esp, 0x20), c.eax)?;
        c.eax = low(c.eax, m.u8(STARTED)?);
        test_byte(c, c.eax as u8);
        m.set_u32(at(c.esp, 0x18), c.edx)?;
        m.set_u32(at(c.esp, 0x1c), 1)?;
        m.set_u32(at(c.esp, 0x14), 2)?;
        m.set_u32(at(c.esp, 0x18), c.edx)?;
        if c.eax as u8 == 0 {
            return next_view(c, m);
        }
        c.eax = arg(c, m, 0x38)?;
        c.ebx = at(c.esp, 0x1c);
        push(c, m, c.ebx)?;
        push(c, m, 4)?;
        c.edx = ((c.eax as i32) >> 31) as u32;
        c.esp = sub(c, c.esp, 0xc);
        c.ebx = c.esp;
        c.ecx = zero(c);
        m.set_u32(c.ebx, c.eax)?;
        m.set_u32(at(c.ebx, 4), c.edx)?;
        m.set_u32(at(c.esp, 0x38), c.ecx)?;
        m.set_u32(at(c.esp, 0x3c), c.ecx)?;
        m.set_u32(at(c.ebx, 8), c.ecx)?;
        c.ecx = m.u32(HANDLE)?;
        push(c, m, c.ecx)?;
        c.esi = c.eax;
        c.edi = c.edx;
        return m.call(c, 0x33_2e34, 0x5_8509);
    }
    c.eax = low(c.eax, m.u8(STARTED)?);
    test_byte(c, c.eax as u8);
    if c.eax as u8 == 0 {
        return next_view(c, m);
    }
    c.eax = arg(c, m, 0x38)?;
    push(c, m, u32::MAX)?;
    c.ecx = zero(c);
    push(c, m, c.ebp)?;
    c.esp = sub(c, c.esp, 0xc);
    c.edx = ((c.eax as i32) >> 31) as u32;
    c.esi = c.esp;
    m.set_u32(c.esi, c.eax)?;
    m.set_u32(at(c.esi, 4), c.edx)?;
    m.set_u32(at(c.esp, 0x38), c.ecx)?;
    m.set_u32(at(c.esp, 0x3c), c.ecx)?;
    m.set_u32(at(c.esi, 8), c.ecx)?;
    c.ecx = m.u32(HANDLE)?;
    push(c, m, c.ecx)?;
    m.call(c, 0x33_2e58, 0x5_8567)
}

/// Views run 0 to 3; `-1` ends the walk.
fn next_view(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.edx = zero(c);
    c.eax = logic(c, u32::MAX);
    cmp(c, c.ebp, c.edx);
    if (c.ebp as i32) >= 0 {
        cmp(c, c.ebp, 3);
        if (c.ebp as i32) < 3 {
            c.eax = c.ebp.wrapping_add(1);
        }
    }
    cmp(c, c.eax, u32::MAX);
    c.ebp = c.eax;
    if c.eax != u32::MAX {
        return send_view(c, m);
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 0x20);
    m.ret(c, 8)
}

#[cfg(test)]
mod tests;
