//! The offline end of voice chat: the incoming jitter buffer's lists and
//! clock, the output packets and their activity detection, voicemail's
//! recording events and WAV header, and the engine's small accessors.
//! No codec or network work. Each body runs natively with retail's registers,
//! flags, stack bytes and calls, in retail's order, so a memory fault leaves
//! the state retail would.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{fnv32, imul, leave, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, inc_flags, logic_flags, sub_flags};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

#[cfg(test)]
mod tests;

pub(crate) const FEATURE: &str = "host:voice_stream";
pub(crate) const NAME: &str = "Voice streams";

/// The voice chat settings, whose first word is the engine.
const SETTINGS: u32 = 0x0048_428c;
/// The first activation: the time it was set at, its rate and a zero.
const ACTIVATION: u32 = 0x0048_4398;
/// The tags a voicemail's WAV header is checked against.
const RIFF_TAG: u32 = 0x0041_7578;
const WAVE_TAG: u32 = 0x0041_7570;
const FORMAT_TAG: u32 = 0x0041_7568;
const DATA_TAG: u32 = 0x0045_3314;
const E_FAIL: u32 = 0x8000_4005;

type Out = Result<TransferAbi, GuestFault>;
type Step = Result<(), GuestFault>;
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
    port(0x33_2706, 24, 0xb88a_b8ba, &[], &[], effect_map),
    port(0x33_271e, 64, 0x8a3c_2493, &[], &[], construct_engine),
    port(0x33_2b62, 11, 0x90ac_4476, &[], &[], processing_mode),
    port(0x33_2c9c, 69, 0x6ded_d746, &[0x33_2ca5], &[0x33_2706], source_info),
    port(0x33_2d94, 15, 0xd5a8_77c6, &[], &[], set_callbacks),
    // Two entries of the engine's jump table.
    port(0x33_2da3, 5, 0x2823_9a15, &[], &[], register_talker),
    port(0x33_2db2, 5, 0x4fb0_a80f, &[0x33_28e4], &[0x33_4e49], talker_status),
    port(0x33_3130, 9, 0xb733_ac08, &[], &[], supports_headphone),
    port(0x33_3230, 31, 0x3cfa_cdd0, &[0x33_3246], &[0x33_4b23], inactive_frame),
    port(0x33_325b, 33, 0x311c_1bd9, &[0x33_326b], &[0x33_2b62], validate_inactive),
    port(0x33_330f, 33, 0x8be6_7082, &[0x33_331f], &[0x33_2b62], validate_loopback),
    port(0x33_3d7f, 16, 0x8456_640c, &[0x33_3d8c], &[0x33_4e41], loopback_packet),
    port(0x33_40a4, 27, 0x3854_844f, &[0x33_40af], &[0x33_47ce], voicemail_frame),
    port(0x33_40bf, 28, 0xd000_1076, &[], &[], add_duration),
    port(0x33_40f3, 52, 0xd886_8961, &[], &[], is_scheduled),
    port(0x33_4127, 33, 0x31cf_f6ab, &[0x33_4137], &[0x33_2b62], validate_voicemail),
    port(0x33_43ae, 62, 0xd6f8_0309, &[0x33_43ca], &[0x33_40f3], schedule_stopped),
    port(0x33_43ec, 62, 0x8997_5db4, &[0x33_4408], &[0x33_40f3], schedule_ready),
    port(0x33_44bc, 117, 0x36ad_1cde, &[0x33_44de, 0x33_4502, 0x33_450d], &[0x33_40f3, 0x33_43ec], schedule_end),
    port(0x33_4606, 35, 0xce62_9594, &[], &[], construct_packet),
    port(0x33_4629, 22, 0xf8f5_42f8, &[0x33_4637], &[0x33_4606], construct_output),
    port(0x33_46cf, 65, 0xd7b4_6d15, &[], &[], output_packet),
    port(0x33_4796, 28, 0x5fba_092f, &[0x33_47b1], &[0x33_6ea6], detect_voice),
    port(0x33_47b2, 28, 0x4eed_3115, &[0x33_47ba, 0x33_47c5], &[0x33_46cf, 0x33_4796], chat_packet),
    port(0x33_47ce, 77, 0x7c0f_5a26, &[0x33_47d6], &[0x33_46cf], voicemail_packet),
    port(0x33_48ac, 8, 0x78fa_8c74, &[], &[], update_file_size),
    port(0x33_48c8, 12, 0x2914_2c83, &[], &[], voice_detected),
    port(0x33_48f9, 65, 0x51e9_47d3, &[0x33_4901, 0x33_490c], &[0x33_46cf, 0x33_4796], loopback_output),
    port(0x33_6212, 36, 0xd073_6284, &[0x33_622f], &[0x32_0d00], set_high_water),
    port(0x33_6236, 56, 0xb703_d6f8, &[], &[], set_activation),
    port(0x33_626e, 108, 0xd3cf_25ee, &[0x33_629f], &[0x37_2c70], real_output_time),
    port(0x33_6384, 173, 0x640a_95a0, &[0x33_63a6], &[0x32_0d00], timestamp),
    port(0x33_6431, 42, 0xc45c_6180, &[], &[], remove_first),
    port(0x33_645b, 57, 0x4be0_33be, &[], &[], is_queued),
    port(0x33_6494, 145, 0x343a_39ee, &[], &[], add_in_use),
    port(0x33_65a1, 26, 0xd1f3_8952, &[], &[], add_free),
    port(0x33_6a85, 96, 0x59a0_5ef5, &[0x33_6ace, 0x33_6ad9], &[0x33_6431, 0x33_65a1], reset_queue),
    port(0x33_6bd9, 20, 0x218b_09ec, &[0x33_6bec], &[0x33_6431], input_buffer),
    port(0x33_6d64, 52, 0xdc9a_20e5, &[], &[], voice_engine),
    port(0x33_6ea6, 108, 0x9b1e_ed2e, &[0x33_6ebb], &[0x33_6d64], voice_pass),
    port(0x33_7004, 178, 0x56dc_5393, &[], &[], write_wav_header),
    port(0x33_739f, 273, 0xa3f9_321d, &[], &[], read_wav_header),
];

// Discovery folds these jumps into the caller. Their destinations have no
// independent dispatch entry, so the port owns both ranges.
fn tail(entry: u32) -> Option<(u32, usize, u32)> {
    match entry {
        0x33_2da3 => Some((0x33_2801, 109, 0x6645_1006)),
        0x33_2db2 => Some((0x33_28cb, 35, 0x6006_d6d5)),
        0x33_48ac => Some((0x33_70b6, 20, 0xd7ac_2d5a)),
        _ => None,
    }
}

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
            .ok_or_else(|| anyhow::anyhow!("unknown voice stream method at {entry:#x}"))?;
        ensure!(
            dispatch.override_name(entry).is_none()
                && !port.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate voice stream method at {entry:#x}"
        );
        ensure!(
            fnv32(x.bytes_at(entry, port.len)?) == port.hash,
            "unexpected voice stream method at {entry:#x}"
        );
        if let Some((pc, len, hash)) = tail(entry) {
            ensure!(
                fnv32(x.bytes_at(pc, len)?) == hash,
                "unexpected voice tail at {pc:#x}"
            );
        }
        let run = port.run;
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            run(cpu, &mut ctx.memory(), entry)
        });
        if !port.resumes.is_empty() {
            dispatch.implement_resumes(entry, port.resumes, move |cpu, ctx, pc| {
                run(cpu, &mut ctx.memory(), pc)
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

// Integer effects.

const CF: u32 = 1;
const PF: u32 = 4;
const AF: u32 = 0x10;
const ZF: u32 = 0x40;
const SF: u32 = 0x80;
const DF: u32 = 0x400;
const OF: u32 = 0x800;
const STATUS: u32 = CF | PF | AF | ZF | SF | OF;

fn at(base: u32, offset: u32) -> u32 {
    base.wrapping_add(offset)
}

/// `[esp + offset]`.
fn stack(c: &CpuAbi, m: &Guest, offset: u32) -> Result<u32, GuestFault> {
    m.u32(at(c.esp, offset))
}

fn low16(reg: u32, word: u16) -> u32 {
    reg & !0xffff | u32::from(word)
}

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

fn cmp16(c: &mut CpuAbi, a: u16, b: u16) {
    sub_flags(c, a.into(), b.into(), 16);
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
    let (carry, defined) = (c.eflags & CF, c.eflags_defined & CF);
    sub_flags(c, a, 1, 32);
    c.eflags = (c.eflags & !CF) | carry;
    c.eflags_defined = (c.eflags_defined & !CF) | defined;
    a.wrapping_sub(1)
}

/// The flags of `result` for a carry, adjust and overflow already worked out.
fn flags(c: &mut CpuAbi, result: u32, carry: bool, adjust: u32, overflow: bool) {
    let mut bits = adjust & AF;
    for (bit, set) in [
        (CF, carry),
        (PF, (result as u8).count_ones() % 2 == 0),
        (ZF, result == 0),
        (SF, result >> 31 != 0),
        (OF, overflow),
    ] {
        if set {
            bits |= bit;
        }
    }
    c.eflags = (c.eflags & !STATUS) | bits;
    c.eflags_defined |= STATUS;
}

fn adc(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    let wide = u64::from(a) + u64::from(b) + u64::from(c.eflags & CF);
    let result = wide as u32;
    let overflow = (!(a ^ b) & (a ^ result)) >> 31 != 0;
    flags(c, result, wide >> 32 != 0, a ^ b ^ result, overflow);
    result
}

fn sbb(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    let taken = u64::from(b) + u64::from(c.eflags & CF);
    let result = a.wrapping_sub(taken as u32);
    let overflow = ((a ^ b) & (a ^ result)) >> 31 != 0;
    flags(c, result, u64::from(a) < taken, a ^ b ^ result, overflow);
    result
}

/// A shift's flags: OF is defined only for a count of one.
fn shifted(c: &mut CpuAbi, result: u32, carry: u32, overflow: u32, count: u32) -> u32 {
    logic_flags(c, result);
    c.eflags = (c.eflags & !OF) | carry;
    c.eflags_defined |= CF;
    if count == 1 {
        c.eflags |= overflow << 11;
        c.eflags_defined |= OF;
    } else {
        c.eflags_defined &= !OF;
    }
    result
}

/// `shl` by a fixed count of 1 to 31.
fn shl(c: &mut CpuAbi, value: u32, count: u32) -> u32 {
    let (result, carry) = (value << count, (value >> (32 - count)) & 1);
    shifted(c, result, carry, (result >> 31) ^ carry, count)
}

/// `shr` by a fixed count of 1 to 31.
fn shr(c: &mut CpuAbi, value: u32, count: u32) -> u32 {
    shifted(
        c,
        value >> count,
        (value >> (count - 1)) & 1,
        value >> 31,
        count,
    )
}

/// `op dword [address]`: a fault on either access leaves the flags alone.
fn modify(
    c: &mut CpuAbi,
    m: &mut Guest,
    address: u32,
    op: impl FnOnce(&mut CpuAbi, u32) -> u32,
) -> Step {
    let value = m.u32(address)?;
    let mut after = *c;
    let result = op(&mut after, value);
    m.set_u32(address, result)?;
    c.eflags = after.eflags;
    c.eflags_defined = after.eflags_defined;
    Ok(())
}

/// `and dword [address], 0`.
fn clear(c: &mut CpuAbi, m: &mut Guest, address: u32) -> Step {
    modify(c, m, address, |c, _| zero(c))
}

/// `inc byte [address]`, which keeps CF.
fn inc_byte(c: &mut CpuAbi, m: &mut Guest, address: u32) -> Step {
    let value = m.u8(address)?;
    let result = value.wrapping_add(1);
    m.set_u8(address, result)?;
    let carry = c.eflags & CF;
    let defined = c.eflags_defined & CF;
    flags(
        c,
        result.into(),
        carry != 0,
        u32::from(value ^ result),
        value == 0x7f,
    );
    if result & 0x80 != 0 {
        c.eflags |= SF;
    }
    c.eflags_defined = (c.eflags_defined & !CF) | defined;
    Ok(())
}

fn step(c: &CpuAbi, width: u32) -> u32 {
    if c.eflags & DF != 0 {
        width.wrapping_neg()
    } else {
        width
    }
}

fn stos(c: &mut CpuAbi, m: &mut Guest, width: u32) -> Step {
    if width == 4 {
        m.set_u32(c.edi, c.eax)?;
    } else {
        m.set_u8(c.edi, c.eax as u8)?;
    }
    c.edi = at(c.edi, step(c, width));
    Ok(())
}

fn rep_stos(c: &mut CpuAbi, m: &mut Guest, width: u32) -> Step {
    while c.ecx != 0 {
        stos(c, m, width)?;
        c.ecx -= 1;
    }
    Ok(())
}

fn rep_movs(c: &mut CpuAbi, m: &mut Guest, width: u32) -> Step {
    while c.ecx != 0 {
        if width == 4 {
            let value = m.u32(c.esi)?;
            m.set_u32(c.edi, value)?;
        } else {
            let value = m.u8(c.esi)?;
            m.set_u8(c.edi, value)?;
        }
        c.esi = at(c.esi, step(c, width));
        c.edi = at(c.edi, step(c, width));
        c.ecx -= 1;
    }
    Ok(())
}

/// `push dword [address]`.
fn push_from(c: &mut CpuAbi, m: &mut Guest, address: u32) -> Step {
    let value = m.u32(address)?;
    push(c, m, value)
}

/// `push ebp; mov ebp, esp`.
fn enter(c: &mut CpuAbi, m: &mut Guest) -> Step {
    push(c, m, c.ebp)?;
    c.ebp = c.esp;
    Ok(())
}

/// `neg eax; sbb eax, eax; and eax, E_FAIL`: E_FAIL unless EAX is zero.
fn fail_unless_zero(c: &mut CpuAbi) {
    c.eax = sub(c, 0, c.eax);
    c.eax = sbb(c, c.eax, c.eax);
    c.eax = logic(c, c.eax & E_FAIL);
}

/// `mov eax, value` and pop the saved registers.
fn answer(c: &mut CpuAbi, m: &Guest, cleanup: u32) -> Out {
    c.esi = pop(c, m)?;
    m.ret(c, cleanup)
}

// The engine.

/// The effect map of the processing mode on the stack, or null.
fn effect_map(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    c.eax = m.u32(at(c.ecx, 0x14))?;
    logic_flags(c, c.eax);
    if c.eax != 0 {
        c.ecx = m.u32(at(c.ecx, 0x18))?;
        c.ecx = add(c, c.ecx, stack(c, m, 4)?);
        c.ecx = shl(c, c.ecx, 5);
        c.eax = at(at(c.ecx, c.eax), 8);
    }
    m.ret(c, 4)
}

fn construct_engine(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    push(c, m, c.edi)?;
    c.eax = zero(c);
    c.edx = c.ecx;
    m.set_u32(c.edx, c.eax)?;
    for offset in [0x38, 0x3c, 0x54, 0x58, 0x5c, 0x60, 0x64] {
        m.set_u32(at(c.edx, offset), c.eax)?;
    }
    m.set_u32(at(c.edx, 0x78), 1)?;
    push(c, m, 9)?;
    c.ecx = pop(c, m)?;
    c.edi = at(c.edx, 4);
    rep_stos(c, m, 4)?;
    c.edi = at(c.edx, 0x40);
    for _ in 0..5 {
        stos(c, m, 4)?;
    }
    c.eax = zero(c);
    c.edi = at(c.edx, 0x28);
    for _ in 0..4 {
        stos(c, m, 4)?;
    }
    c.eax = c.edx;
    c.edi = pop(c, m)?;
    m.ret(c, 0)
}

fn processing_mode(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    c.eax = stack(c, m, 4)?;
    c.eax = m.u32(at(c.ecx, 0x40).wrapping_add(c.eax.wrapping_mul(4)))?;
    m.ret(c, 4)
}

/// A source's effect index, priority and output, each if asked for.
fn source_info(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x33_2c9c {
        push_from(c, m, at(c.esp, 4))?;
        return m.call(c, 0x33_2706, 0x33_2ca5);
    }
    logic_flags(c, c.eax);
    if c.eax == 0 {
        c.eax = E_FAIL;
        return m.ret(c, 0x10);
    }
    c.edx = stack(c, m, 8)?;
    logic_flags(c, c.edx);
    c.ecx = m.u32(at(c.eax, 8))?;
    if c.edx != 0 {
        push(c, m, c.esi)?;
        c.esi = m.u32(at(c.eax, 0x1c))?;
        m.set_u32(c.edx, c.esi)?;
        c.esi = pop(c, m)?;
    }
    c.edx = stack(c, m, 0xc)?;
    logic_flags(c, c.edx);
    if c.edx != 0 {
        c.eax = m.u32(at(c.eax, 0x18))?;
        m.set_u32(c.edx, c.eax)?;
    }
    c.eax = stack(c, m, 0x10)?;
    logic_flags(c, c.eax);
    if c.eax != 0 {
        c.ecx = m.u32(at(c.ecx, 0x34))?;
        m.set_u32(c.eax, c.ecx)?;
    }
    c.eax = zero(c);
    m.ret(c, 0x10)
}

fn set_callbacks(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    c.eax = stack(c, m, 8)?;
    c.ecx = stack(c, m, 4)?;
    m.set_u32(c.ecx, c.eax)?;
    c.eax = zero(c);
    m.ret(c, 8)
}

fn register_talker(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    enter(c, m)?;
    push(c, m, c.ecx)?;
    c.ecx = m.u32(at(c.ebp, 8))?;
    c.edx = zero(c);
    let active = m.u32(c.ecx)?;
    cmp(c, active, c.edx);
    m.set_u32(c.ebp.wrapping_sub(4), c.edx)?;
    if active == 0 {
        c.eax = E_FAIL;
    } else {
        push(c, m, c.ebx)?;
        c.ebx = m.u32(at(c.ecx, 8))?;
        let count = m.u32(at(c.ecx, 0x3c))?;
        cmp(c, count, c.ebx);
        if count == c.ebx {
            c.eax = E_FAIL;
        } else {
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.edi = m.u32(at(c.ebp, 0xc))?;
            c.esi = at(at(c.ecx, c.edi.wrapping_mul(4)), 0x28);
            let current = m.u32(c.esi)?;
            cmp(c, current, c.edx);
            if current == 0 {
                assign_talker(c, m)?;
            } else {
                c.eax = E_FAIL;
            }
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
        }
        c.ebx = pop(c, m)?;
    }
    leave(c, m)?;
    m.ret(c, 8)
}

fn assign_talker(c: &mut CpuAbi, m: &mut Guest) -> Step {
    cmp(c, c.ebx, c.edx);
    if c.ebx > c.edx {
        c.ebx = m.u32(at(c.ecx, 0x38))?;
        loop {
            let slot = m.u32(c.ebx)?;
            cmp(c, slot, u32::MAX);
            if slot == u32::MAX {
                break;
            }
            c.edx = inc(c, c.edx);
            c.ebx = add(c, c.ebx, 0x7c);
            let capacity = m.u32(at(c.ecx, 8))?;
            cmp(c, c.edx, capacity);
            if c.edx >= capacity {
                break;
            }
        }
    }
    c.eax = m.u32(at(c.ecx, 0x38))?;
    c.edx = imul(c, c.edx, 0x7c);
    m.set_u32(at(c.edx, c.eax), c.edi)?;
    c.eax = m.u32(at(c.ecx, 0x38))?;
    c.eax = add(c, c.eax, c.edx);
    m.set_u32(c.esi, c.eax)?;
    modify(c, m, at(c.ecx, 0x3c), inc)?;
    c.eax = m.u32(c.ebp.wrapping_sub(4))?;
    Ok(())
}

fn talker_status(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc != 0x33_28e4 {
        c.eax = stack(c, m, 4)?;
        c.ecx = stack(c, m, 8)?;
        c.ecx = m.u32(at(at(c.eax, c.ecx.wrapping_mul(4)), 0x28))?;
        logic_flags(c, c.ecx);
        if c.ecx != 0 {
            push_from(c, m, at(c.esp, 0xc))?;
            return m.call(c, 0x33_4e49, 0x33_28e4);
        }
        c.eax = E_FAIL;
    }
    m.ret(c, 0xc)
}

// The processing modes.

fn supports_headphone(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    c.eax = m.u32(SETTINGS)?;
    c.eax = m.u32(at(c.eax, 0x24))?;
    m.ret(c, 0)
}

/// Run each inactive talker's frame.
fn inactive_frame(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x33_3230 {
        push(c, m, c.esi)?;
        push(c, m, c.edi)?;
        c.esi = c.ecx;
        c.edi = zero(c);
        let count = m.u32(at(c.esi, 0xc))?;
        cmp(c, count, c.edi);
        if count <= c.edi {
            return finish_frames(c, m);
        }
    } else {
        c.edi = inc(c, c.edi);
        let count = m.u32(at(c.esi, 0xc))?;
        cmp(c, c.edi, count);
        if c.edi >= count {
            return finish_frames(c, m);
        }
    }
    c.eax = m.u32(at(c.esi, 8))?;
    c.ecx = m.u32(at(c.eax, c.edi.wrapping_mul(4)))?;
    m.call(c, 0x33_4b23, 0x33_3246)
}

fn finish_frames(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.edi = pop(c, m)?;
    answer(c, m, 0)
}

/// Fail unless this is the engine's mode object for `mode`.
fn validate(c: &mut CpuAbi, m: &mut Guest, pc: u32, entry: u32, mode: u32, resume: u32) -> Out {
    if pc == entry {
        push(c, m, c.esi)?;
        c.esi = c.ecx;
        c.ecx = m.u32(SETTINGS)?;
        push(c, m, mode)?;
        return m.call(c, 0x33_2b62, resume);
    }
    c.ecx = c.eax;
    c.eax = c.esi;
    c.eax = sub(c, c.eax, c.ecx);
    fail_unless_zero(c);
    answer(c, m, 0)
}

fn validate_inactive(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    validate(c, m, pc, 0x33_325b, 0, 0x33_326b)
}

fn validate_loopback(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    validate(c, m, pc, 0x33_330f, 1, 0x33_331f)
}

fn validate_voicemail(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    validate(c, m, pc, 0x33_4127, 4, 0x33_4137)
}

fn loopback_packet(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x33_3d7f {
        push_from(c, m, at(c.esp, 8))?;
        c.ecx = stack(c, m, 8)?;
        return m.call(c, 0x33_4e41, 0x33_3d8c);
    }
    m.ret(c, 8)
}

// Voicemail.

/// True when a packet was stored while voicemail is recording.
fn voicemail_frame(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x33_40a4 {
        push(c, m, c.esi)?;
        c.esi = c.ecx;
        c.ecx = m.u32(at(c.esi, 0x18))?;
        return m.call(c, 0x33_47ce, 0x33_40af);
    }
    logic_flags(c, c.eax);
    if c.eax != 0 {
        c.eax = zero(c);
        c.eax = inc(c, c.eax);
        let state = m.u32(at(c.esi, 0x64))?;
        cmp(c, state, c.eax);
        if state == c.eax {
            return answer(c, m, 0);
        }
    }
    c.eax = zero(c);
    answer(c, m, 0)
}

/// Add one packet's 20 ms unless the message is full.
fn add_duration(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    c.edx = m.u32(at(c.ecx, 0x78))?;
    push(c, m, c.esi)?;
    c.esi = m.u32(at(c.ecx, 0x74))?;
    c.eax = zero(c);
    c.esi = sub(c, c.esi, 0x14);
    c.eax = inc(c, c.eax);
    cmp(c, c.edx, c.esi);
    let full = c.edx > c.esi;
    c.esi = pop(c, m)?;
    if full {
        c.eax = zero(c);
    } else {
        c.edx = add(c, c.edx, 0x14);
        m.set_u32(at(c.ecx, 0x78), c.edx)?;
    }
    m.ret(c, 0)
}

/// Whether the event and its argument are already queued.
fn is_scheduled(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    c.edx = m.u32(at(c.ecx, 0x98))?;
    push(c, m, c.esi)?;
    c.esi = zero(c);
    logic_flags(c, c.edx);
    if c.edx != 0 {
        c.eax = at(c.ecx, 0x1c);
        loop {
            c.ecx = m.u32(c.eax.wrapping_sub(4))?;
            let event = stack(c, m, 8)?;
            cmp(c, c.ecx, event);
            if c.ecx == event {
                c.ecx = m.u32(c.eax)?;
                let argument = stack(c, m, 0xc)?;
                cmp(c, c.ecx, argument);
                if c.ecx == argument {
                    break;
                }
            }
            c.esi = inc(c, c.esi);
            c.eax = add(c, c.eax, 8);
            cmp(c, c.esi, c.edx);
            if c.esi >= c.edx {
                break;
            }
        }
    }
    c.eax = zero(c);
    cmp(c, c.esi, c.edx);
    c.eax = u32::from(c.esi != c.edx);
    answer(c, m, 8)
}

/// Append event `EDI`'s slot and its argument: `[esi + 8 * slot + ..]`.
fn append(c: &mut CpuAbi, m: &mut Guest, slot: u32, event: u32, argument: u32) -> Step {
    m.set_u32(at(c.esi, 0x18).wrapping_add(slot.wrapping_mul(8)), event)?;
    c.eax = m.u32(at(c.esi, 0x98))?;
    let address = at(c.esi, 0x1c).wrapping_add(c.eax.wrapping_mul(8));
    m.set_u32(address, argument)?;
    modify(c, m, at(c.esi, 0x98), inc)
}

/// Queue `event` with the stack argument unless it is queued or the queue of
/// eight is full.
fn schedule(c: &mut CpuAbi, m: &mut Guest, pc: u32, entry: u32, event: u32, resume: u32) -> Out {
    if pc == entry {
        push(c, m, c.esi)?;
        c.esi = c.ecx;
        push(c, m, c.edi)?;
        c.edi = m.u32(at(c.esi, 0x98))?;
        cmp(c, c.edi, 8);
        if c.edi >= 8 {
            c.edi = pop(c, m)?;
            return answer(c, m, 4);
        }
        push(c, m, c.ebx)?;
        c.ebx = stack(c, m, 0x10)?;
        push(c, m, c.ebx)?;
        push(c, m, event)?;
        return m.call(c, 0x33_40f3, resume);
    }
    logic_flags(c, c.eax);
    if c.eax == 0 {
        append(c, m, c.edi, event, c.ebx)?;
    }
    c.ebx = pop(c, m)?;
    c.edi = pop(c, m)?;
    answer(c, m, 4)
}

fn schedule_stopped(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    schedule(c, m, pc, 0x33_43ae, 5, 0x33_43ca)
}

fn schedule_ready(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    schedule(c, m, pc, 0x33_43ec, 6, 0x33_4408)
}

/// Queue the end of a recording or a playback for `EDI`'s message.
fn schedule_end(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x33_44bc => {
            push(c, m, c.ebx)?;
            push(c, m, c.esi)?;
            c.esi = c.ecx;
            c.ebx = m.u32(at(c.esi, 0x98))?;
            cmp(c, c.ebx, 8);
            if c.ebx >= 8 {
                return finish_end(c, m);
            }
            push(c, m, c.edi)?;
            c.edi = stack(c, m, 0x10)?;
            let state = m.u32(at(c.edi, 0x64))?;
            cmp(c, state, 1);
            if state == 1 {
                push(c, m, c.edi)?;
                push(c, m, 4)?;
                m.call(c, 0x33_40f3, 0x33_44de)
            } else {
                push_from(c, m, c.edi)?;
                push(c, m, 5)?;
                m.call(c, 0x33_40f3, 0x33_450d)
            }
        }
        0x33_44de => {
            logic_flags(c, c.eax);
            if c.eax == 0 {
                append(c, m, c.ebx, 4, c.edi)?;
            }
            push(c, m, c.edi)?;
            c.ecx = c.esi;
            m.call(c, 0x33_43ec, 0x33_4502)
        }
        0x33_450d => {
            logic_flags(c, c.eax);
            if c.eax == 0 {
                m.set_u32(at(c.esi, 0x18).wrapping_add(c.ebx.wrapping_mul(8)), 5)?;
                c.eax = m.u32(at(c.esi, 0x98))?;
                c.ecx = m.u32(c.edi)?;
                let address = at(c.esi, 0x1c).wrapping_add(c.eax.wrapping_mul(8));
                m.set_u32(address, c.ecx)?;
                modify(c, m, at(c.esi, 0x98), inc)?;
            }
            c.edi = pop(c, m)?;
            finish_end(c, m)
        }
        _ => {
            c.edi = pop(c, m)?;
            finish_end(c, m)
        }
    }
}

fn finish_end(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 4)
}

// Packets.

fn construct_packet(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    c.edx = c.ecx;
    push(c, m, c.edi)?;
    c.eax = zero(c);
    push(c, m, 0x15)?;
    c.ecx = pop(c, m)?;
    m.set_u8(c.edx, c.eax as u8)?;
    m.set_u16(at(c.edx, 2), c.eax as u16)?;
    for offset in [4, 8, 0xc, 0x10] {
        m.set_u32(at(c.edx, offset), c.eax)?;
    }
    c.edi = at(c.edx, 0x14);
    rep_stos(c, m, 4)?;
    c.eax = c.edx;
    c.edi = pop(c, m)?;
    m.ret(c, 0)
}

fn construct_output(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x33_4629 {
        push(c, m, c.esi)?;
        c.esi = c.ecx;
        clear(c, m, c.esi)?;
        c.ecx = at(c.esi, 4);
        return m.call(c, 0x33_4606, 0x33_4637);
    }
    clear(c, m, at(c.esi, 0x6c))?;
    c.eax = c.esi;
    answer(c, m, 0)
}

/// Copy the next input into the output buffer and move both on.
fn output_packet(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    c.eax = c.ecx;
    c.edx = m.u32(at(c.eax, 0x1c))?;
    c.ecx = m.u32(at(c.eax, 0x2c))?;
    push(c, m, c.esi)?;
    c.edx = c.edx.wrapping_mul(3);
    c.esi = m.u32(at(c.eax, c.edx.wrapping_mul(4)))?;
    c.edx = c.ecx;
    c.ecx = shr(c, c.ecx, 2);
    push(c, m, c.edi)?;
    c.edi = m.u32(at(c.eax, 0x24))?;
    rep_movs(c, m, 4)?;
    c.ecx = c.edx;
    c.ecx = logic(c, c.ecx & 3);
    rep_movs(c, m, 1)?;
    c.edx = m.u32(at(c.eax, 0x1c))?;
    c.ecx = m.u32(at(c.eax, 0x3c))?;
    m.set_u32(at(c.eax, 0x28), c.ecx)?;
    c.edx = dec(c, c.edx);
    c.edx = logic(c, c.edx & 1);
    c.ecx = inc(c, c.ecx);
    c.ecx = logic(c, c.ecx & 0xfff);
    m.set_u32(at(c.eax, 0x1c), c.edx)?;
    m.set_u32(at(c.eax, 0x3c), c.ecx)?;
    c.eax = zero(c);
    c.edi = pop(c, m)?;
    c.eax = inc(c, c.eax);
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

/// Take the forced level, or measure it.
fn detect_voice(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x33_4796 {
        let forced = m.u32(at(c.ecx, 0x44))?;
        cmp(c, forced, 0);
        if forced != 0 {
            c.eax = m.u32(at(c.ecx, 0x20))?;
            c.ecx = m.u32(at(c.ecx, 0x40))?;
            m.set_u32(at(c.eax, 0xc), c.ecx)?;
        } else {
            push_from(c, m, at(c.ecx, 0x24))?;
            c.ecx = m.u32(at(c.ecx, 0x20))?;
            return m.call(c, 0x33_6ea6, 0x33_47b1);
        }
    }
    m.ret(c, 0)
}

fn chat_packet(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x33_47b2 => {
            push(c, m, c.esi)?;
            c.esi = c.ecx;
            m.call(c, 0x33_46cf, 0x33_47ba)
        }
        0x33_47ba => {
            logic_flags(c, c.eax);
            if c.eax == 0 {
                c.eax = zero(c);
                return answer(c, m, 0);
            }
            c.ecx = c.esi;
            m.call(c, 0x33_4796, 0x33_47c5)
        }
        _ => {
            c.eax = zero(c);
            c.eax = inc(c, c.eax);
            answer(c, m, 0)
        }
    }
}

/// Store the output in the next of four message buffers.
fn voicemail_packet(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x33_47ce {
        push(c, m, c.ebx)?;
        c.ebx = c.ecx;
        return m.call(c, 0x33_46cf, 0x33_47d6);
    }
    logic_flags(c, c.eax);
    if c.eax == 0 {
        c.eax = zero(c);
    } else {
        c.eax = m.u32(at(c.ebx, 0x88))?;
        c.ecx = m.u32(at(c.ebx, 0x2c))?;
        push(c, m, c.esi)?;
        c.esi = m.u32(at(c.ebx, 0x24))?;
        c.eax = c.eax.wrapping_mul(3);
        push(c, m, c.edi)?;
        c.edi = m.u32(at(c.ebx, 0x4c).wrapping_add(c.eax.wrapping_mul(4)))?;
        c.eax = c.ecx;
        c.ecx = shr(c, c.ecx, 2);
        rep_movs(c, m, 4)?;
        c.ecx = c.eax;
        c.ecx = logic(c, c.ecx & 3);
        rep_movs(c, m, 1)?;
        c.eax = m.u32(at(c.ebx, 0x88))?;
        c.eax = inc(c, c.eax);
        c.eax = logic(c, c.eax & 3);
        c.edi = pop(c, m)?;
        m.set_u32(at(c.ebx, 0x88), c.eax)?;
        c.eax = m.u32(at(c.ebx, 0x90))?;
        c.esi = pop(c, m)?;
    }
    c.ebx = pop(c, m)?;
    m.ret(c, 0)
}

fn update_file_size(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    c.ecx = m.u32(at(c.ecx, 0x48))?;
    c.eax = stack(c, m, 8)?;
    c.ecx = stack(c, m, 4)?;
    c.edx = at(c.eax, 0x54);
    m.set_u32(at(c.ecx, 4), c.edx)?;
    m.set_u32(at(c.ecx, 0x58), c.eax)?;
    m.ret(c, 8)
}

fn voice_detected(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    c.eax = m.u32(at(c.ecx, 0x20))?;
    logic_flags(c, c.eax);
    if c.eax != 0 {
        c.eax = m.u32(at(c.eax, 0xc))?;
    }
    m.ret(c, 0)
}

/// Play the input back, or silence when no voice was found.
fn loopback_output(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x33_48f9 => {
            push(c, m, c.esi)?;
            c.esi = c.ecx;
            m.call(c, 0x33_46cf, 0x33_4901)
        }
        0x33_4901 => {
            logic_flags(c, c.eax);
            if c.eax == 0 {
                c.eax = zero(c);
                return answer(c, m, 0);
            }
            c.ecx = c.esi;
            m.call(c, 0x33_4796, 0x33_490c)
        }
        _ => {
            c.eax = m.u32(at(c.esi, 0x20))?;
            logic_flags(c, c.eax);
            let heard = c.eax != 0 && {
                let level = m.u32(at(c.eax, 0xc))?;
                cmp(c, level, 0);
                level != 0
            };
            if !heard {
                c.ecx = m.u32(at(c.esi, 0x2c))?;
                c.edx = c.ecx;
                push(c, m, c.edi)?;
                c.edi = m.u32(at(c.esi, 0x24))?;
                c.ecx = shr(c, c.ecx, 2);
                c.eax = zero(c);
                rep_stos(c, m, 4)?;
                c.ecx = c.edx;
                c.ecx = logic(c, c.ecx & 3);
                rep_stos(c, m, 1)?;
                c.edi = pop(c, m)?;
            }
            c.eax = zero(c);
            c.eax = inc(c, c.eax);
            answer(c, m, 0)
        }
    }
}

// The jitter buffer. A buffer holds its time, its previous and next.

fn set_high_water(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x33_6212 {
        c.eax = stack(c, m, 4)?;
        push(c, m, c.esi)?;
        c.esi = c.ecx;
        c.ecx = stack(c, m, 0xc)?;
        push(c, m, 0)?;
        push_from(c, m, at(c.esi, 0xc))?;
        m.set_u32(at(c.esi, 0x38), c.eax)?;
        push(c, m, c.ecx)?;
        push(c, m, c.eax)?;
        m.set_u32(at(c.esi, 0x3c), c.ecx)?;
        return m.call(c, 0x32_0d00, 0x33_622f);
    }
    m.set_u32(at(c.esi, 0x48), c.eax)?;
    answer(c, m, 8)
}

/// Keep the first activation time and rate given.
fn set_activation(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    c.eax = zero(c);
    let time = m.u32(ACTIVATION)?;
    cmp(c, time, c.eax);
    if time == c.eax {
        let rate = m.u32(ACTIVATION + 4)?;
        cmp(c, rate, c.eax);
        if rate == c.eax {
            for (argument, offset) in [(4, 0), (8, 4), (0xc, 8)] {
                c.ecx = stack(c, m, argument)?;
                m.set_u32(ACTIVATION + offset, c.ecx)?;
            }
            m.set_u32(ACTIVATION + 0xc, c.eax)?;
        }
    }
    m.ret(c, 0xc)
}

/// The 64-bit output time corrected for the drift since activation.
fn real_output_time(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x33_626e {
        enter(c, m)?;
        push(c, m, c.ecx)?;
        push(c, m, c.ecx)?;
        c.eax = m.u32(at(c.ebp, 8))?;
        c.eax = sub(c, c.eax, m.u32(ACTIVATION)?);
        push(c, m, c.ebx)?;
        c.ebx = m.u32(at(c.ebp, 0xc))?;
        push(c, m, c.esi)?;
        c.esi = m.u32(ACTIVATION + 0xc)?;
        push(c, m, c.edi)?;
        c.edi = m.u32(ACTIVATION + 8)?;
        push(c, m, c.esi)?;
        c.ecx = c.ebx;
        c.ecx = sbb(c, c.ecx, m.u32(ACTIVATION + 4)?);
        push(c, m, c.edi)?;
        push(c, m, c.ecx)?;
        push(c, m, c.eax)?;
        return m.call(c, 0x37_2c70, 0x33_629f);
    }
    m.set_u32(c.ebp.wrapping_sub(4), c.edx)?;
    c.ecx = c.esi;
    c.edx = c.edi;
    // `shrd edx, ecx, 1`: half of the period, then of its high word.
    let old = c.edx;
    let halved = old >> 1 | c.ecx << 31;
    c.edx = shifted(c, halved, old & 1, (old ^ halved) >> 31, 1);
    c.ecx = shr(c, c.ecx, 1);
    cmp(c, c.ebx, c.ecx);
    let early = c.ebx < c.ecx
        || (c.ebx == c.ecx && {
            let time = m.u32(at(c.ebp, 8))?;
            cmp(c, time, c.edx);
            time < c.edx
        });
    if early {
        c.ecx = m.u32(at(c.ebp, 8))?;
        c.ecx = sub(c, c.ecx, c.eax);
        c.ebx = sbb(c, c.ebx, m.u32(c.ebp.wrapping_sub(4))?);
        c.edi = c.ecx;
        c.esi = c.ebx;
    } else {
        c.edi = sub(c, c.edi, c.eax);
        c.esi = sbb(c, c.esi, m.u32(c.ebp.wrapping_sub(4))?);
        c.edi = add(c, c.edi, m.u32(at(c.ebp, 8))?);
        c.esi = adc(c, c.esi, c.ebx);
    }
    c.eax = c.edi;
    c.edi = pop(c, m)?;
    c.edx = c.esi;
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    leave(c, m)?;
    m.ret(c, 8)
}

/// Place the playback cursor's time in the second argument: 0 when it is in
/// the queued window, 1 behind it, 2 outside it.
fn timestamp(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x33_6384 {
        c.eax = stack(c, m, 8)?;
        push(c, m, c.ebx)?;
        push(c, m, c.esi)?;
        push(c, m, c.edi)?;
        c.esi = c.ecx;
        c.edi = zero(c);
        m.set_u32(c.eax, c.edi)?;
        m.set_u32(at(c.eax, 4), c.edi)?;
        c.eax = m.u32(at(c.esi, 0xc))?;
        c.edx = m.u32(at(c.esi, 0x24))?;
        c.ecx = m.u32(at(c.esi, 0x20))?;
        for value in [c.edi, c.eax, c.edx, c.ecx] {
            push(c, m, value)?;
        }
        return m.call(c, 0x32_0d00, 0x33_63a6);
    }
    c.eax = add(c, c.eax, m.u32(at(c.esi, 0x30))?);
    c.edx = m.u32(at(c.esi, 0x4c))?;
    c.ecx = 0xfff;
    c.eax = logic(c, c.eax & c.ecx);
    c.ebx = at(c.eax, 0x1000);
    c.edi = c.ebx;
    c.edi = sub(c, c.edi, c.edx);
    c.edx = add(c, c.edx, c.ebx);
    c.ebx = stack(c, m, 0x10)?;
    c.edi = logic(c, c.edi & c.ecx);
    c.edx = logic(c, c.edx & c.ecx);
    cmp(c, c.edi, c.edx);
    let outside = if c.edi < c.edx {
        cmp(c, c.ebx, c.edi);
        c.ebx < c.edi || {
            cmp(c, c.ebx, c.edx);
            c.ebx > c.edx
        }
    } else {
        cmp(c, c.ebx, c.edi);
        c.ebx < c.edi && {
            cmp(c, c.ebx, c.edx);
            c.ebx > c.edx
        }
    };
    if outside {
        modify(c, m, at(c.esi, 0xa4), inc)?;
        push(c, m, 2)?;
        c.edx = pop(c, m)?;
        return finish_timestamp(c, m);
    }
    // Where the window does not wrap, the cursor splits it directly.
    let ahead = if c.edi < c.edx {
        c.edx = zero(c);
        cmp(c, c.ebx, c.eax);
        c.ebx >= c.eax
    } else {
        cmp(c, c.eax, c.edx);
        let ahead = if c.eax < c.edx {
            cmp(c, c.eax, c.ebx);
            c.eax <= c.ebx && {
                cmp(c, c.ebx, c.edx);
                c.ebx <= c.edx
            }
        } else {
            cmp(c, c.edi, c.ebx);
            c.edi > c.ebx || {
                cmp(c, c.ebx, c.eax);
                c.ebx >= c.eax
            }
        };
        c.edx = zero(c);
        ahead
    };
    if ahead {
        c.ebx = sub(c, c.ebx, c.eax);
        c.eax = stack(c, m, 0x14)?;
        c.ebx = logic(c, c.ebx & c.ecx);
        c.ebx = imul(c, c.ebx, m.u32(at(c.esi, 0xc))?);
        c.ecx = zero(c);
        c.ebx = add(c, c.ebx, m.u32(at(c.esi, 0x20))?);
        c.ecx = adc(c, c.ecx, m.u32(at(c.esi, 0x24))?);
        m.set_u32(c.eax, c.ebx)?;
        m.set_u32(at(c.eax, 4), c.ecx)?;
    } else {
        c.edx = inc(c, c.edx);
    }
    clear(c, m, at(c.esi, 0xa4))?;
    finish_timestamp(c, m)
}

fn finish_timestamp(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.eax = c.edx;
    c.ebx = pop(c, m)?;
    m.ret(c, 8)
}

/// Unlink the head of the list at the first argument, clearing the tail at
/// the second when the list empties.
fn remove_first(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    c.edx = stack(c, m, 4)?;
    c.eax = m.u32(c.edx)?;
    c.ecx = m.u32(at(c.eax, 0x10))?;
    logic_flags(c, c.ecx);
    m.set_u32(c.edx, c.ecx)?;
    if c.ecx != 0 {
        clear(c, m, at(c.ecx, 0xc))?;
    }
    c.ecx = stack(c, m, 8)?;
    clear(c, m, at(c.eax, 0x10))?;
    logic_flags(c, c.ecx);
    if c.ecx != 0 {
        let head = m.u32(c.edx)?;
        cmp(c, head, 0);
        if head == 0 {
            clear(c, m, c.ecx)?;
        }
    }
    m.ret(c, 8)
}

/// Whether a buffer with the 64-bit time is in use, newest first.
fn is_queued(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    c.ecx = m.u32(at(c.ecx, 0x18))?;
    c.eax = zero(c);
    logic_flags(c, c.ecx);
    if c.ecx == 0 {
        return m.ret(c, 8);
    }
    push(c, m, c.esi)?;
    loop {
        c.esi = m.u32(at(c.ecx, 4))?;
        let high = stack(c, m, 0xc)?;
        cmp(c, high, c.esi);
        c.edx = m.u32(c.ecx)?;
        if high < c.esi {
            break;
        }
        if high <= c.esi {
            let low = stack(c, m, 8)?;
            cmp(c, low, c.edx);
            if low < c.edx {
                break;
            }
        }
        let low = stack(c, m, 8)?;
        cmp(c, low, c.edx);
        if low == c.edx {
            let high = stack(c, m, 0xc)?;
            cmp(c, high, c.esi);
            if high == c.esi {
                c.eax = zero(c);
                c.eax = inc(c, c.eax);
                break;
            }
        }
        c.ecx = m.u32(at(c.ecx, 0x10))?;
        logic_flags(c, c.ecx);
        if c.ecx == 0 {
            break;
        }
    }
    answer(c, m, 8)
}

/// Insert a buffer in time order, or fail when its time is already there.
fn add_in_use(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    enter(c, m)?;
    push(c, m, c.ecx)?;
    let result = c.ebp.wrapping_sub(4);
    clear(c, m, result)?;
    modify(c, m, at(c.ecx, 0x54), inc)?;
    push(c, m, c.ebx)?;
    c.ebx = m.u32(at(c.ecx, 0x18))?;
    logic_flags(c, c.ebx);
    if c.ebx == 0 {
        c.eax = m.u32(at(c.ebp, 8))?;
        m.set_u32(at(c.ecx, 0x1c), c.eax)?;
        m.set_u32(at(c.ecx, 0x18), c.eax)?;
    } else {
        c.edx = m.u32(at(c.ebp, 8))?;
        push(c, m, c.esi)?;
        c.esi = m.u32(at(c.ecx, 0x1c))?;
        logic_flags(c, c.esi);
        push(c, m, c.edi)?;
        if c.esi != 0 {
            c.edi = m.u32(c.edx)?;
            c.eax = m.u32(at(c.edx, 4))?;
            loop {
                let high = m.u32(at(c.esi, 4))?;
                cmp(c, c.eax, high);
                if c.eax > high {
                    break;
                }
                if c.eax >= high {
                    let low = m.u32(c.esi)?;
                    cmp(c, c.edi, low);
                    if c.edi >= low {
                        break;
                    }
                }
                c.esi = m.u32(at(c.esi, 0xc))?;
                logic_flags(c, c.esi);
                if c.esi == 0 {
                    break;
                }
            }
            logic_flags(c, c.esi);
        }
        if c.esi == 0 {
            m.set_u32(at(c.ebx, 0xc), c.edx)?;
            c.eax = m.u32(at(c.ecx, 0x18))?;
            m.set_u32(at(c.edx, 0x10), c.eax)?;
            m.set_u32(at(c.ecx, 0x18), c.edx)?;
        } else {
            link_after(c, m, result)?;
        }
        c.edi = pop(c, m)?;
        c.esi = pop(c, m)?;
    }
    c.eax = m.u32(result)?;
    c.ebx = pop(c, m)?;
    leave(c, m)?;
    m.ret(c, 4)
}

/// `0x3364e7`: the new buffer goes after `ESI` unless the times match.
fn link_after(c: &mut CpuAbi, m: &mut Guest, result: u32) -> Step {
    let low = m.u32(c.esi)?;
    cmp(c, c.edi, low);
    if c.edi == low {
        let high = m.u32(at(c.esi, 4))?;
        cmp(c, c.eax, high);
        if c.eax == high {
            c.eax = m.u32(at(c.ecx, 0x54))?;
            c.eax = dec(c, c.eax);
            m.set_u32(at(c.ecx, 0x54), c.eax)?;
            return m.set_u32(result, E_FAIL);
        }
    }
    c.eax = m.u32(at(c.esi, 0x10))?;
    m.set_u32(at(c.edx, 0x10), c.eax)?;
    m.set_u32(at(c.edx, 0xc), c.esi)?;
    m.set_u32(at(c.esi, 0x10), c.edx)?;
    c.esi = m.u32(at(c.edx, 0x10))?;
    logic_flags(c, c.esi);
    if c.esi == 0 {
        m.set_u32(at(c.ecx, 0x1c), c.edx)
    } else {
        m.set_u32(at(c.esi, 0xc), c.edx)
    }
}

fn add_free(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    c.edx = m.u32(at(c.ecx, 0x14))?;
    logic_flags(c, c.edx);
    c.eax = stack(c, m, 4)?;
    if c.edx != 0 {
        m.set_u32(at(c.edx, 0xc), c.eax)?;
        c.edx = m.u32(at(c.ecx, 0x14))?;
        m.set_u32(at(c.eax, 0x10), c.edx)?;
    }
    m.set_u32(at(c.ecx, 0x14), c.eax)?;
    m.ret(c, 4)
}

/// Restart the clock and move every buffer in use to the free list.
fn reset_queue(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x33_6a85 => {
            push(c, m, c.ebp)?;
            push(c, m, c.esi)?;
            c.esi = c.ecx;
            c.eax = m.u32(at(c.esi, 0x20))?;
            let value = c.eax;
            modify(c, m, at(c.esi, 0x28), |c, v| add(c, v, value))?;
            c.eax = m.u32(at(c.esi, 0x24))?;
            let value = c.eax;
            modify(c, m, at(c.esi, 0x2c), |c, v| adc(c, v, value))?;
            c.eax = stack(c, m, 0xc)?;
            c.eax = sub(c, c.eax, m.u32(at(c.esi, 0x48))?);
            c.ebp = zero(c);
            c.eax = logic(c, c.eax & 0xfff);
            let held = m.u32(at(c.esi, 0x54))?;
            cmp(c, held, c.ebp);
            m.set_u32(at(c.esi, 0x30), c.eax)?;
            for offset in [0x20, 0x24, 0x88, 0x80] {
                m.set_u32(at(c.esi, offset), c.ebp)?;
            }
            if held == c.ebp {
                return finish_reset(c, m);
            }
            push(c, m, c.ebx)?;
            push(c, m, c.edi)?;
            c.edi = at(c.esi, 0x1c);
            c.ebx = at(c.esi, 0x18);
            unlink_next(c, m)
        }
        0x33_6ace => {
            modify(c, m, at(c.esi, 0x54), dec)?;
            push(c, m, c.eax)?;
            c.ecx = c.esi;
            m.call(c, 0x33_65a1, 0x33_6ad9)
        }
        _ => {
            let held = m.u32(at(c.esi, 0x54))?;
            cmp(c, held, c.ebp);
            if held != c.ebp {
                return unlink_next(c, m);
            }
            c.edi = pop(c, m)?;
            c.ebx = pop(c, m)?;
            finish_reset(c, m)
        }
    }
}

fn unlink_next(c: &mut CpuAbi, m: &mut Guest) -> Out {
    push(c, m, c.edi)?;
    push(c, m, c.ebx)?;
    c.ecx = c.esi;
    m.call(c, 0x33_6431, 0x33_6ace)
}

fn finish_reset(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    m.ret(c, 4)
}

/// Take the oldest free buffer, or null.
fn input_buffer(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x33_6bd9 {
        c.eax = at(c.ecx, 0x14);
        let head = m.u32(c.eax)?;
        cmp(c, head, 0);
        if head == 0 {
            c.eax = zero(c);
        } else {
            push(c, m, 0)?;
            push(c, m, c.eax)?;
            return m.call(c, 0x33_6431, 0x33_6bec);
        }
    }
    m.ret(c, 0)
}

// Voice activity.

/// Whether any of 320 samples is louder than the threshold.
fn voice_engine(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    push(c, m, c.esi)?;
    push(c, m, c.edi)?;
    c.esi = zero(c);
    c.edi = zero(c);
    c.ecx = zero(c);
    loop {
        c.eax = stack(c, m, 0xc)?;
        c.eax = m.u16(at(c.eax, c.ecx.wrapping_mul(2)))? as i16 as u32;
        c.edx = (c.eax as i32 >> 31) as u32;
        c.eax = logic(c, c.eax ^ c.edx);
        c.eax = sub(c, c.eax, c.edx);
        cmp(c, c.eax, c.esi);
        if c.eax > c.esi {
            c.esi = c.eax;
        }
        c.ecx = inc(c, c.ecx);
        cmp(c, c.ecx, 0x140);
        if c.ecx >= 0x140 {
            break;
        }
    }
    let threshold = stack(c, m, 0x10)?;
    cmp(c, c.esi, threshold);
    if c.esi > threshold {
        c.edi = zero(c);
        c.edi = inc(c, c.edi);
    }
    c.eax = c.edi;
    c.edi = pop(c, m)?;
    answer(c, m, 8)
}

/// Update the talking state and its hangover from one frame.
fn voice_pass(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x33_6ea6 {
        push(c, m, c.esi)?;
        c.esi = c.ecx;
        push_from(c, m, at(c.esi, 0x6c))?;
        c.eax = m.u32(at(c.esi, 0xc))?;
        push_from(c, m, at(c.esp, 0xc))?;
        m.set_u32(at(c.esi, 0x10), c.eax)?;
        return m.call(c, 0x33_6d64, 0x33_6ebb);
    }
    c.ecx = zero(c);
    cmp(c, c.eax, c.ecx);
    m.set_u32(at(c.esi, 0xc), c.eax)?;
    if c.eax != c.ecx {
        m.set_u32(at(c.esi, 0x14), c.ecx)?;
        m.set_u32(at(c.esi, 0x6c), 0x320)?;
    } else {
        modify(c, m, at(c.esi, 0x14), |c, v| add(c, v, 0x14))?;
        c.eax = m.u32(at(c.esi, 0x14))?;
        c.edx = 0xc8;
        cmp(c, c.edx, c.eax);
        c.eax = sbb(c, c.eax, c.eax);
        c.eax = inc(c, c.eax);
        m.set_u32(at(c.esi, 0x6c), 0x258)?;
        m.set_u32(at(c.esi, 0xc), c.eax)?;
    }
    c.eax = m.u32(at(c.esi, 0xc))?;
    cmp(c, c.eax, c.ecx);
    let ended = c.eax == c.ecx && {
        let was = m.u32(at(c.esi, 0x10))?;
        cmp(c, was, c.ecx);
        was != c.ecx
    };
    let over = ended || {
        let length = m.u32(at(c.esi, 8))?;
        cmp(c, length, 0x7530);
        length > 0x7530
    };
    if over {
        inc_byte(c, m, at(c.esi, 4))?;
        m.set_u32(at(c.esi, 8), c.ecx)?;
    }
    cmp(c, c.eax, c.ecx);
    if c.eax != c.ecx {
        modify(c, m, at(c.esi, 8), |c, v| add(c, v, 0x14))?;
    }
    answer(c, m, 4)
}

// The WAV header of a voicemail.

/// Write the header for the format at `ECX` to the buffer on the stack.
fn write_wav_header(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    c.edx = stack(c, m, 4)?;
    push(c, m, c.ebx)?;
    push(c, m, c.esi)?;
    push(c, m, c.edi)?;
    c.esi = c.ecx;
    push(c, m, 0x10)?;
    c.ecx = pop(c, m)?;
    c.eax = zero(c);
    c.edi = c.edx;
    rep_stos(c, m, 4)?;
    m.set_u32(c.edx, 0x4646_4952)?; // "RIFF"
    push(c, m, 4)?;
    c.ecx = pop(c, m)?;
    c.edx = add(c, c.edx, c.ecx);
    m.set_u32(c.edx, c.eax)?;
    c.edx = add(c, c.edx, c.ecx);
    m.set_u32(c.edx, 0x4556_4157)?; // "WAVE"
    c.edx = add(c, c.edx, c.ecx);
    m.set_u32(c.edx, 0x2074_6d66)?; // "fmt "
    push(c, m, 0x40)?;
    c.edx = add(c, c.edx, c.ecx);
    c.edi = pop(c, m)?;
    m.set_u32(c.edx, c.edi)?;
    c.edx = add(c, c.edx, c.ecx);
    m.set_u16(c.edx, 0xa)?;
    m.set_u16(at(c.edx, 0xe), 0x10)?;
    c.ebx = m.u32(at(c.esi, 8))?;
    m.set_u32(at(c.edx, 8), c.ebx)?;
    for (from, to) in [(0xe, 0xc), (0xc, 2)] {
        c.ebx = low16(c.ebx, m.u16(at(c.esi, from))?);
        m.set_u16(at(c.edx, to), c.ebx as u16)?;
    }
    c.ebx = m.u32(at(c.esi, 4))?;
    m.set_u32(at(c.edx, 4), c.ebx)?;
    m.set_u32(at(c.edx, 0x18), c.eax)?;
    m.set_u32(at(c.edx, 0x1c), c.eax)?;
    m.set_u16(at(c.edx, 0x10), 0x2e)?;
    m.set_u16(at(c.edx, 0x12), 0x10)?;
    m.set_u32(at(c.edx, 0x14), c.ecx)?;
    c.ecx = low16(c.ecx, m.u16(at(c.esi, 0x34))?);
    m.set_u16(at(c.edx, 0x22), c.eax as u16)?;
    m.set_u16(at(c.edx, 0x20), c.ecx as u16)?;
    c.ecx = m.u32(at(c.esi, 0x38))?;
    m.set_u32(at(c.edx, 0x24), c.ecx)?;
    c.ecx = m.u32(at(c.esi, 0x3c))?;
    m.set_u32(at(c.edx, 0x28), c.ecx)?;
    c.ecx = m.u32(at(c.esi, 0x40))?;
    for offset in [0x30, 0x34, 0x38, 0x3c] {
        m.set_u32(at(c.edx, offset), c.eax)?;
    }
    m.set_u32(at(c.edx, 0x2c), c.ecx)?;
    c.edx = add(c, c.edx, c.edi);
    push(c, m, 0x5c)?;
    m.set_u32(c.edx, 0x6174_6164)?; // "data"
    m.set_u32(at(c.edx, 4), c.eax)?;
    c.eax = pop(c, m)?;
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 8)
}

/// Check the header on the stack and read its format into `ECX`.
fn read_wav_header(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    enter(c, m)?;
    push(c, m, c.ecx)?;
    push(c, m, c.esi)?;
    push(c, m, c.edi)?;
    c.edx = c.ecx;
    c.esi = at(c.edx, 4);
    push(c, m, 0x10)?;
    c.eax = zero(c);
    c.ecx = pop(c, m)?;
    c.edi = c.esi;
    rep_stos(c, m, 4)?;
    c.eax = m.u32(at(c.ebp, 8))?;
    c.edi = m.u32(c.eax)?;
    c.ecx = RIFF_TAG;
    let riff = m.u32(c.ecx)?;
    cmp(c, c.edi, riff);
    m.set_u32(c.ebp.wrapping_sub(4), E_FAIL)?;
    if c.edi == riff {
        check_format(c, m)?;
    }
    c.eax = m.u32(c.ebp.wrapping_sub(4))?;
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    leave(c, m)?;
    m.ret(c, 8)
}

/// `0x3373cc`: the size, then every tag and field.
fn check_format(c: &mut CpuAbi, m: &mut Guest) -> Step {
    push(c, m, 4)?;
    c.ecx = pop(c, m)?;
    c.eax = add(c, c.eax, c.ecx);
    c.edi = m.u32(c.eax)?;
    cmp(c, c.edi, 0x40);
    m.set_u32(at(c.ebp, 8), c.edi)?;
    if c.edi <= 0x40 {
        return Ok(());
    }
    c.eax = add(c, c.eax, c.ecx);
    push(c, m, c.ebx)?;
    check_fields(c, m)?;
    c.ebx = pop(c, m)?;
    Ok(())
}

/// Compare `[eax]` with the tag `EDI` now points at.
fn tag(c: &mut CpuAbi, m: &mut Guest, address: u32) -> Result<bool, GuestFault> {
    c.ebx = m.u32(c.eax)?;
    c.edi = address;
    let want = m.u32(c.edi)?;
    cmp(c, c.ebx, want);
    Ok(c.ebx == want)
}

fn word_is(c: &mut CpuAbi, m: &Guest, offset: u32, want: u16) -> Result<bool, GuestFault> {
    let word = m.u16(at(c.eax, offset))?;
    cmp16(c, word, want);
    Ok(word == want)
}

fn check_fields(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ebx = m.u32(c.eax)?;
    c.edi = WAVE_TAG;
    let wave = m.u32(c.edi)?;
    cmp(c, c.ebx, wave);
    if c.ebx != wave {
        return Ok(());
    }
    c.eax = add(c, c.eax, c.ecx);
    if !tag(c, m, FORMAT_TAG)? {
        return Ok(());
    }
    c.eax = add(c, c.eax, c.ecx);
    let size = m.u32(c.eax)?;
    cmp(c, size, 0x40);
    if size != 0x40 {
        return Ok(());
    }
    c.eax = add(c, c.eax, c.ecx);
    if !(word_is(c, m, 0, 0xa)? && word_is(c, m, 0xe, 0x10)? && word_is(c, m, 2, 1)?) {
        return Ok(());
    }
    m.set_u16(at(c.edx, 0x10), 0xa)?;
    c.edi = m.u32(at(c.eax, 8))?;
    m.set_u32(at(c.edx, 8), c.edi)?;
    for (from, to) in [(0xc, 0xe), (2, 0xc)] {
        c.edi = low16(c.edi, m.u16(at(c.eax, from))?);
        m.set_u16(at(c.edx, to), c.edi as u16)?;
    }
    c.edi = m.u32(at(c.eax, 4))?;
    m.set_u32(c.esi, c.edi)?;
    if !word_is(c, m, 0x12, 0x10)? {
        return Ok(());
    }
    let extra = m.u32(at(c.eax, 0x14))?;
    cmp(c, extra, c.ecx);
    if extra != c.ecx || !word_is(c, m, 0x10, 0x2e)? {
        return Ok(());
    }
    c.esi = low16(c.esi, m.u16(at(c.eax, 0x20))?);
    m.set_u16(at(c.edx, 0x34), c.esi as u16)?;
    for (from, to) in [(0x24, 0x38), (0x28, 0x3c), (0x2c, 0x40)] {
        c.esi = m.u32(at(c.eax, from))?;
        m.set_u32(at(c.edx, to), c.esi)?;
    }
    c.eax = add(c, c.eax, 0x40);
    c.edi = m.u32(c.eax)?;
    c.esi = DATA_TAG;
    let data = m.u32(c.esi)?;
    cmp(c, c.edi, data);
    if c.edi != data {
        return Ok(());
    }
    c.esi = m.u32(at(c.ebp, 8))?;
    c.eax = add(c, c.eax, c.ecx);
    c.ecx = m.u32(c.eax)?;
    c.esi = add(c, c.esi, 0x54_u32.wrapping_neg());
    cmp(c, c.ecx, c.esi);
    if c.ecx != c.esi {
        return Ok(());
    }
    clear(c, m, at(c.edx, 0x50))?;
    c.eax = add(c, c.eax, 4);
    clear(c, m, c.ebp.wrapping_sub(4))?;
    m.set_u32(at(c.edx, 0x48), c.eax)?;
    m.set_u32(at(c.edx, 0x4c), c.ecx)
}
