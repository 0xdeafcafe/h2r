//! The game side of voice chat: each local talker's lifecycle, the voice chat
//! mode's talker lists and event queue, and the per-player voice packet queues
//! with their peer stream framing. No codec work. Each body runs natively with
//! retail's registers, flags, stack bytes and calls; direct, imported and
//! virtual callees stay as they are.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{fnv32 as fnv1a, imul, leave, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, inc_flags, logic_flags, sub_flags};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:voice_chat";
pub(crate) const NAME: &str = "Voice chat";

/// The two bytes that say voice is enabled and has started.
const ENABLED: u32 = 0x004c_99b8;
const STARTED: u32 = 0x0047_6fcc;
const SERVER_PLAYER: u32 = 0x004c_9878;
/// The voice chat settings, and whether they have been set up.
const SETTINGS: u32 = 0x0048_428c;
const CAPTURE_UP: u32 = 0x0048_4390;
/// A default stored on each new talker.
const DEFAULT_LEVEL: u32 = 0x0041_7370;
/// Kernel imports, called through their thunk slots.
const RAISE_IRQL: u32 = 0x0041_161c;
const LOWER_IRQL: u32 = 0x0041_1618;
const SET_TIMER: u32 = 0x0041_1614;
const CANCEL_TIMER: u32 = 0x0041_16a4;
const INIT_TIMER: u32 = 0x0041_1624;
const INIT_DPC: u32 = 0x0041_1628;
const E_FAIL: u32 = 0x8000_4005;
const E_OUTOFMEMORY: u32 = 0x8007_000e;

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
    port(0x5_5b40, 246, 0xbc73_b743, &[0x5_5b56], &[0x5_4a20], add_packet),
    port(0x5_5c40, 449, 0xf12e_e884, &[0x5_5dd4], &[0x5_6000], encode_player_stream),
    port(0x5_5e10, 488, 0x0c78_c0c9, &[0x5_5ea1, 0x5_5edd, 0x5_5ef3, 0x5_5f01, 0x5_5f3c, 0x5_5f4d, 0x5_5f7a, 0x5_5f90, 0x5_5f9e], &[0x5_4a20, 0x5_3720, 0x5_6df0, 0x5_3890, 0x5_65c0, 0x5_5b40, 0x5_5130], decode_player_stream),
    port(0x5_6000, 120, 0x83f9_776b, &[], &[], compact_queue),
    port(0x5_6080, 84, 0xdb20_cc37, &[], &[], initialize_queues),
    port(0x5_60e0, 65, 0xa4f3_f187, &[], &[], clear_queues),
    port(0x5_6130, 43, 0x687c_fa73, &[0x5_6158], &[0x5_5b40], add_peer_packet),
    port(0x5_6160, 181, 0x516f_97a0, &[], &[], has_packets),
    port(0x5_6220, 347, 0xa210_6730, &[0x5_623a], &[0x5_6160], peer_stream_size),
    port(0x5_6380, 316, 0xa5fa_71da, &[0x5_63ac, 0x5_644e], &[0x5_6160, 0x5_5c40], encode_peer_stream),
    port(0x5_64c0, 206, 0xfe61_276e, &[0x5_64ea, 0x5_6571], &[0x5_49d0, 0x5_5e10], decode_peer_stream),
    port(0x33_34ed, 40, 0x0ee3_4cf9, &[], &[], queue_join),
    port(0x33_3515, 39, 0x0e8b_46e4, &[], &[], queue_leave),
    port(0x33_353c, 23, 0xfc69_f3ef, &[0x33_3550], &[0x33_5215], start_talker),
    port(0x33_3553, 12, 0xc4f9_cba7, &[0x33_355c], &[0x33_4b5f], stop_talker),
    port(0x33_355f, 129, 0xc1fe_202d, &[0x33_3598, 0x33_35a4], &[0x33_48c8, 0x33_34ed], promote_speakers),
    port(0x33_35e0, 94, 0x1a58_ca94, &[0x33_3608], &[0x33_3515], retire_listeners),
    port(0x33_363e, 33, 0x8fb6_fb1f, &[0x33_364e], &[0x33_2b62], is_current_mode),
    port(0x33_365f, 67, 0xe7af_a548, &[], &[], find_talker),
    port(0x33_36a2, 55, 0x28b3_31e8, &[], &[], find_talker_index),
    port(0x33_36d9, 53, 0x5017_5aa6, &[], &[], free_talker_slot),
    port(0x33_370e, 125, 0x6272_dbd9, &[0x33_3723, 0x33_3738, 0x33_374f, 0x33_3773, 0x33_3781], &[0x33_365f, 0x33_36d9, 0x33_5bd6], add_talker),
    port(0x33_378b, 49, 0x1ab7_4c70, &[], &[], list_talkers),
    port(0x33_37bc, 119, 0x84eb_19e9, &[0x33_37d6, 0x33_3811], &[0x33_59d0], sort_talker),
    port(0x33_3833, 81, 0x99e1_b4dd, &[0x33_3853, 0x33_386b, 0x33_387a], &[0x33_36a2, 0x33_59ea, 0x33_37bc], update_talker),
    port(0x33_3884, 12, 0x8d4a_b0f3, &[], &[], set_speaker_limit),
    port(0x33_3965, 109, 0xabb4_d1c5, &[0x33_3973, 0x33_397a, 0x33_3984, 0x33_39a3, 0x33_39bc, 0x33_39cc], &[0x33_3211, 0x33_4677, 0x33_57ce, 0x33_340a, 0x37_9f2a], shut_down),
    port(0x33_39d2, 37, 0x04fa_85f5, &[0x33_39ea], &[0x33_4e70], update_local_talkers),
    port(0x33_39f7, 40, 0x0df7_6ab7, &[], &[], snapshot_levels),
    port(0x33_3a1f, 81, 0xfbec_c8b0, &[0x33_3a44, 0x33_3a62], &[0x33_6525, 0x33_58a5], refresh_streams),
    port(0x33_3a70, 54, 0x6592_cab7, &[0x33_3a89, 0x33_3a9c], &[0x33_365f, 0x33_5838], submit_to_talker),
    port(0x33_3ae3, 37, 0xf7ef_2703, &[0x33_3af9], &[0x33_365f], talker_state),
    port(0x33_3b08, 54, 0x28f3_dce6, &[0x33_3b21, 0x33_3b34], &[0x33_365f, 0x33_5a93], receive_from_talker),
    port(0x33_3b3e, 52, 0xec2d_f6b4, &[0x33_3b57, 0x33_3b68], &[0x33_365f, 0x37_b81d], set_talker_volume),
    port(0x33_3b72, 202, 0xe0c4_0cf4, &[0x33_3b8d, 0x33_3bef, 0x33_3bfa, 0x33_3c2e, 0x33_3c37], &[0x33_58cb, 0x33_4eaf], drain_events),
    port(0x33_3c3c, 123, 0x58af_876e, &[], &[], cancel_join),
    port(0x33_3cb7, 122, 0x2a59_3070, &[], &[], cancel_leave),
    port(0x33_3d31, 39, 0x1ff2_8234, &[0x33_3d4d], &[0x33_5b34], add_to_talkers),
    port(0x33_3d58, 39, 0x377a_e180, &[0x33_3d74], &[0x33_5b9e], remove_from_talkers),
    port(0x33_3d8f, 27, 0xc6f0_2642, &[0x33_3d9b, 0x33_3da6], &[0x33_3139, 0x33_3d58], remove_listener),
    port(0x33_3daa, 33, 0x4905_eb1e, &[0x33_3db8, 0x33_3dbe, 0x33_3dc6], &[0x33_3c3c, 0x33_3d31, 0x33_3171], add_listener),
    port(0x33_3dcb, 120, 0x0682_1be4, &[0x33_3dd5, 0x33_3de3, 0x33_3dea, 0x33_3df5, 0x33_3dfc, 0x33_3e07, 0x33_3e41], &[0x33_3b72, 0x33_39f7, 0x33_39d2, 0x33_355f, 0x33_3a1f, 0x33_35e0], tick),
    port(0x33_3eae, 229, 0xa4bd_d352, &[0x33_3ec3, 0x33_3ed8, 0x33_3eed, 0x33_3efb, 0x33_3f02, 0x33_3f34, 0x33_3f58, 0x33_3f83], &[0x33_36a2, 0x33_3cb7, 0x37_b827, 0x33_56e8, 0x33_2706, 0x37_c70a], remove_talker),
    port(0x33_3f93, 14, 0x761c_21af, &[0x33_3f9e], &[0x33_3b72], timer_callback),
    port(0x33_3fa1, 259, 0x20e4_7a6c, &[0x33_3fb4, 0x33_3fc4, 0x33_3fcb, 0x33_400e, 0x33_4029, 0x33_4040, 0x33_4059, 0x33_408b], &[0x33_31cc, 0x33_463f, 0x02_0670, 0x33_3890], initialize),
    port(0x33_4ab2, 13, 0xd559_7f57, &[], &[], clear_triple),
    port(0x33_4abf, 10, 0x7515_9e89, &[0x33_4ac8], &[0x33_4677], free_triple),
    port(0x33_4ac9, 90, 0x3716_9f6d, &[], &[], construct_slot),
    port(0x33_4b23, 8, 0xf853_c3d8, &[], &[], inactive_frame),
    port(0x33_4b2b, 39, 0x5c02_3786, &[0x33_4b36, 0x33_4b42, 0x33_4b4e], &[0x33_48f9, 0x33_4710, 0x33_5838], flush_capture),
    port(0x33_4b52, 13, 0x6ae6_81a8, &[], &[0x33_49ac], stop_capture),
    port(0x33_4b5f, 31, 0xeef4_a3d4, &[0x33_4b6e, 0x33_4b78], &[0x33_49ac, 0x33_4677], release_capture),
    port(0x33_4b7e, 13, 0x8325_f725, &[], &[0x33_49c3], stop_render),
    port(0x33_4bc6, 58, 0x4394_d5cd, &[0x33_4be7, 0x33_4bf8], &[], release_streams),
    port(0x33_4c00, 37, 0x267c_f4a7, &[0x33_4c15], &[0x33_4b8b], mute),
    port(0x33_4c25, 30, 0x666b_52fc, &[], &[], unmute),
    port(0x33_4c43, 49, 0x8931_8bf5, &[], &[], capture_packet),
    port(0x33_4c74, 49, 0x3d93_ed11, &[], &[], render_packet),
    port(0x33_4e41, 8, 0x18c9_ff2d, &[0x33_6e5e], &[0x33_7550], set_voice_mask),
    port(0x33_4e49, 39, 0xfd5c_700e, &[0x33_4e61], &[0x33_48c8], talker_status),
    port(0x33_4e70, 63, 0xe4a9_4e54, &[0x33_4e7b, 0x33_4e87], &[0x33_47b2, 0x33_48c8], update_level),
    port(0x33_4f07, 51, 0x9ad2_5055, &[0x33_4f31], &[0x33_478e], write_pending),
    port(0x33_4f3a, 82, 0xd2b0_47ac, &[0x33_4f4e, 0x33_4f5c, 0x33_4f62, 0x33_4f75, 0x33_4f8a], &[0x33_4f07, 0x33_48ac], finish_recording),
    port(0x33_4f8c, 70, 0x420e_7d23, &[0x33_4f9a, 0x33_4fce], &[], reset_counters),
    port(0x33_50a8, 64, 0xe459_639d, &[0x33_50b7, 0x33_50e3], &[], stop_recording),
    port(0x33_5161, 72, 0xd449_93f9, &[0x33_516a, 0x33_5174, 0x33_5187, 0x33_5191, 0x33_519b, 0x33_51a6], &[0x33_61a4, 0x33_4677, 0x03_18d0], destroy_talker),
    port(0x33_51a9, 23, 0x2de8_27fe, &[0x33_51bd], &[0x33_4ca5], capture_done),
    port(0x33_51c0, 23, 0xc848_cad6, &[0x33_51d4], &[0x33_4d1f], render_done),
    port(0x33_51d7, 62, 0xb050_7807, &[0x33_51ed, 0x33_5203, 0x33_5210], &[0x33_463f, 0x33_49da, 0x33_4b52], start_capture),
    port(0x33_5215, 111, 0x35db_c84f, &[0x33_523c, 0x33_5252, 0x33_5268, 0x33_527f], &[0x33_463f, 0x33_49da, 0x33_4b5f], open_capture),
    port(0x33_5284, 62, 0xebae_c311, &[0x33_529a, 0x33_52b0, 0x33_52bd], &[0x33_463f, 0x33_4a37, 0x33_4b7e], start_render),
    port(0x33_52c2, 32, 0xad24_b6cc, &[0x33_52ca, 0x33_52dc], &[0x33_5161, 0x33_4677], delete_talker),
    port(0x33_52e2, 26, 0xe72d_d53f, &[0x33_52f1], &[0x33_4bc6], go_idle),
    port(0x33_52fc, 73, 0xabb3_6e3d, &[0x33_531f, 0x33_532e], &[0x33_4c43], prime_capture),
    port(0x33_542e, 56, 0x7de4_1df1, &[0x33_5436, 0x33_5444, 0x33_5452, 0x33_5460], &[0x33_4bc6, 0x33_52c2, 0x33_4677], shut_down_local),
    port(0x33_5466, 152, 0x21db_4d0c, &[0x33_547a, 0x33_5495, 0x33_54bc, 0x33_54ce, 0x33_54e0, 0x33_54f7], &[0x33_52e2, 0x41_1143, 0x33_5345, 0x33_52fc], open_streams),
    port(0x33_54fe, 111, 0xd923_d2af, &[0x33_5513, 0x33_5521, 0x33_5528, 0x33_5532, 0x33_553c, 0x33_5546, 0x33_5550, 0x33_555b, 0x33_5569], &[0x33_52e2, 0x33_5466, 0x33_4b8b], change_mode),
    port(0x33_556d, 161, 0x81c3_1720, &[0x33_5585, 0x33_55ab, 0x33_55bf, 0x33_55d8, 0x33_55f1, 0x33_5608], &[0x33_463f, 0x33_50e8, 0x33_497a, 0x33_542e], initialize_local),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    PORTS.iter().map(|port| port.entry)
}

/// The callees the lift must keep.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    // initialize passes the slot constructor to the array helper.
    PORTS
        .iter()
        .flat_map(|port| port.calls.iter().copied())
        .chain([0x33_327c])
}

// These jumps stay inside their owner's CFG. The destination blocks have
// no separate dispatch entry, so fingerprint them along with the entry.
fn tails(entry: u32) -> &'static [(u32, usize, u32)] {
    match entry {
        0x33_4b23 => &[(0x33_481b, 16, 0x8e10_91ce)],
        0x33_4e41 => &[(0x33_48b4, 20, 0x287c_4116), (0x33_6e31, 75, 0x9a2c_1506)],
        _ => &[],
    }
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|root| root.feature == FEATURE) {
        let entry = root.entry;
        let port = PORTS
            .iter()
            .find(|port| port.entry == entry)
            .ok_or_else(|| anyhow::anyhow!("unknown voice chat method at {entry:#x}"))?;
        ensure!(
            dispatch.override_name(entry).is_none() && !port.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate voice chat method at {entry:#x}"
        );
        ensure!(
            fnv1a(x.bytes_at(entry, port.len)?) == port.hash,
            "unexpected voice chat method at {entry:#x}"
        );
        for &(pc, len, hash) in tails(entry) {
            ensure!(
                fnv1a(x.bytes_at(pc, len)?) == hash,
                "unexpected voice chat tail at {pc:#x}"
            );
        }
        let run = port.run;
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            let transfer = run(cpu, &mut ctx.memory(), entry)?;
            Ok(crate::callback_abi::finish_simd(cpu, ctx, transfer))
        });
        if !port.resumes.is_empty() {
            dispatch.implement_resumes(entry, port.resumes, move |cpu, ctx, pc| {
                let transfer = run(cpu, &mut ctx.memory(), pc)?;
                Ok(crate::callback_abi::finish_simd(cpu, ctx, transfer))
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

fn low16(value: u32, word: u16) -> u32 {
    (value & !0xffff) | u32::from(word)
}

fn test(c: &mut CpuAbi, v: u32) {
    logic_flags(c, v);
}

fn test8(c: &mut CpuAbi, v: u8) {
    logic_flags(c, v as i8 as u32);
}

fn test16(c: &mut CpuAbi, v: u16) {
    logic_flags(c, v as i16 as u32);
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

fn cmp8(c: &mut CpuAbi, a: u8, b: u8) {
    sub_flags(c, a.into(), b.into(), 8);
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

fn shl(c: &mut CpuAbi, value: u32, count: u32) -> u32 {
    let count = count & 31;
    if count == 0 {
        return value;
    }
    let (result, carry) = (value << count, (value >> (32 - count)) & 1);
    shift(c, result, carry, (result >> 31) ^ carry, count)
}

fn shr(c: &mut CpuAbi, value: u32, count: u32) -> u32 {
    let count = count & 31;
    if count == 0 {
        return value;
    }
    shift(c, value >> count, (value >> (count - 1)) & 1, value >> 31, count)
}

fn step(c: &CpuAbi, width: u32) -> u32 {
    if c.eflags & 0x400 != 0 {
        width.wrapping_neg()
    } else {
        width
    }
}

fn movs(c: &mut CpuAbi, m: &mut Guest, width: u32) -> Result<(), GuestFault> {
    if width == 4 {
        let value = m.u32(c.esi)?;
        m.set_u32(c.edi, value)?;
    } else {
        let value = m.u8(c.esi)?;
        m.set_u8(c.edi, value)?;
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

fn stos(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    m.set_u32(c.edi, c.eax)?;
    c.edi = at(c.edi, step(c, 4));
    Ok(())
}

fn rep_stos(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    while c.ecx != 0 {
        stos(c, m)?;
        c.ecx -= 1;
    }
    Ok(())
}

/// Copy the three dwords of a talker's id to the stack for a callee:
/// `sub esp, 12; mov edi, esp; lea esi, [..]; movsd` three times.
fn push_id(c: &mut CpuAbi, m: &mut Guest, from: impl Fn(&CpuAbi) -> u32) -> Result<(), GuestFault> {
    c.esp = sub(c, c.esp, 12);
    c.edi = c.esp;
    c.esi = from(c);
    for _ in 0..3 {
        movs(c, m, 4)?;
    }
    Ok(())
}

fn arg(c: &CpuAbi, m: &Guest, offset: u32) -> Result<u32, GuestFault> {
    m.u32(at(c.esp, offset))
}

fn set_arg(c: &CpuAbi, m: &mut Guest, offset: u32, v: u32) -> Result<(), GuestFault> {
    m.set_u32(at(c.esp, offset), v)
}

/// `push dword [address]`.
fn push_from(c: &mut CpuAbi, m: &mut Guest, address: u32) -> Result<(), GuestFault> {
    let value = m.u32(address)?;
    push(c, m, value)
}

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

fn clear_triple(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    c.eax = c.ecx;
    c.ecx = zero(c);
    for offset in [0, 4, 8] {
        m.set_u32(at(c.eax, offset), c.ecx)?;
    }
    m.ret(c, 0)
}

fn free_triple(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc != 0x33_4abf {
        return m.ret(c, 0);
    }
    push(c, m, 0x21)?;
    push_from(c, m, c.ecx)?;
    m.call(c, 0x33_4677, 0x33_4ac8)
}

fn construct_slot(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    c.eax = c.ecx;
    let all = logic(c, u32::MAX);
    m.set_u32(c.eax, all)?;
    c.ecx = zero(c);
    m.set_u32(at(c.eax, 0x24), 1)?;
    for offset in [
        0x28, 0x3c, 0x40, 0x50, 0x04, 0x08, 0x10, 0x14, 0x18, 0x1c, 0x34, 0x38, 0x44, 0x48, 0x4c, 0x54, 0x58, 0x5c,
        0x60, 0x64, 0x68, 0x6c, 0x70, 0x74, 0x78,
    ] {
        m.set_u32(at(c.eax, offset), c.ecx)?;
    }
    m.ret(c, 0)
}

/// `mov ecx, [ecx+0x18]` ahead of a tail call into the voice device.
fn device(c: &mut CpuAbi, m: &Guest) -> Result<(), GuestFault> {
    c.ecx = m.u32(at(c.ecx, 0x18))?;
    Ok(())
}

fn inactive_frame(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    device(c, m)?;
    c.eax = m.u32(at(c.ecx, 0x3c))?;
    c.eax = inc(c, c.eax);
    c.eax = logic(c, c.eax & 0xfff);
    m.set_u32(at(c.ecx, 0x3c), c.eax)?;
    c.eax = zero(c);
    c.eax = inc(c, c.eax);
    m.ret(c, 0)
}

fn set_voice_mask(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x33_4e41 {
        device(c, m)?;
        c.ecx = m.u32(at(c.ecx, 0x20))?;
        test(c, c.ecx);
        if c.ecx == 0 {
            c.eax = E_FAIL;
            return m.ret(c, 4);
        }
        push(c, m, c.ebp)?;
        c.ebp = c.esp;
        c.esp = sub(c, c.esp, 0x14);
        push(c, m, c.ebx)?;
        push(c, m, c.esi)?;
        c.esi = m.u32(at(c.ebp, 8))?;
        push(c, m, c.edi)?;
        let status = c.ebp.wrapping_sub(4);
        m.u32(status)?;
        m.set_u32(status, 0)?;
        test(c, 0);
        c.edi = c.ebp.wrapping_sub(0x14);
        for _ in 0..3 {
            movs(c, m, 4)?;
        }
        c.ebx = at(c.ecx, 0x18);
        push(c, m, 0x15)?;
        movs(c, m, 4)?;
        c.ecx = pop(c, m)?;
        c.eax = zero(c);
        c.edi = c.ebx;
        rep_stos(c, m)?;
        c.eax = c.ebp.wrapping_sub(0x14);
        push(c, m, c.eax)?;
        push(c, m, c.ebx)?;
        return m.call(c, 0x33_7550, 0x33_6e5e);
    }
    test(c, c.eax);
    if c.eax != 0 {
        push(c, m, 0x15)?;
        c.ecx = pop(c, m)?;
        c.eax = zero(c);
        c.edi = c.ebx;
        m.set_u32(c.ebp.wrapping_sub(4), E_FAIL)?;
        rep_stos(c, m)?;
    }
    c.eax = m.u32(c.ebp.wrapping_sub(4))?;
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    leave(c, m)?;
    m.ret(c, 4)
}

fn stop_device(c: &mut CpuAbi, m: &mut Guest, target: u32) -> Out {
    device(c, m)?;
    test(c, c.ecx);
    if c.ecx == 0 {
        return m.ret(c, 0);
    }
    Ok(TransferAbi::jump(target))
}

fn stop_capture(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    stop_device(c, m, 0x33_49ac)
}

fn stop_render(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    stop_device(c, m, 0x33_49c3)
}

fn flush_capture(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x33_4b2b => {
            push(c, m, c.esi)?;
            c.esi = c.ecx;
            c.ecx = m.u32(at(c.esi, 0x18))?;
            return m.call(c, 0x33_48f9, 0x33_4b36);
        }
        0x33_4b36 => {
            test(c, c.eax);
            if c.eax != 0 {
                c.ecx = m.u32(at(c.esi, 0x18))?;
                return m.call(c, 0x33_4710, 0x33_4b42);
            }
        }
        0x33_4b42 => {
            c.ecx = arg(c, m, 8)?;
            push(c, m, 0xa)?;
            push(c, m, c.eax)?;
            return m.call(c, 0x33_5838, 0x33_4b4e);
        }
        _ => {}
    }
    c.esi = pop(c, m)?;
    m.ret(c, 4)
}

fn release_capture(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x33_4b5f {
        push(c, m, c.esi)?;
        c.esi = c.ecx;
        c.ecx = m.u32(at(c.esi, 0x18))?;
        test(c, c.ecx);
        if c.ecx != 0 {
            return m.call(c, 0x33_49ac, 0x33_4b6e);
        }
    }
    if pc != 0x33_4b78 {
        push(c, m, 0x21)?;
        push_from(c, m, at(c.esi, 0x34))?;
        return m.call(c, 0x33_4677, 0x33_4b78);
    }
    let cleared = zero(c);
    m.set_u32(at(c.esi, 0x34), cleared)?;
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

fn release_streams(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x33_4bc6 {
        push(c, m, c.esi)?;
        c.esi = c.ecx;
        c.eax = m.u32(at(c.esi, 0x18))?;
        test(c, c.eax);
        if c.eax != 0 {
            m.set_u32(at(c.eax, 0x90), 1)?;
        }
    }
    for (offset, resume) in [(4, 0x33_4be7), (8, 0x33_4bf8)] {
        if pc == resume {
            let cleared = zero(c);
            m.set_u32(at(c.esi, offset), cleared)?;
        } else if pc < resume {
            c.eax = m.u32(at(c.esi, offset))?;
            test(c, c.eax);
            if c.eax != 0 {
                c.ecx = m.u32(c.eax)?;
                push(c, m, c.eax)?;
                return call_through(c, m, at(c.ecx, 4), resume);
            }
        }
    }
    c.eax = zero(c);
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

fn mute(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x33_4c00 {
        push(c, m, c.esi)?;
        c.esi = c.ecx;
        m.set_u32(at(c.esi, 0x24), 1)?;
        push_from(c, m, DEFAULT_LEVEL)?;
        return m.call(c, 0x33_4b8b, 0x33_4c15);
    }
    c.eax = zero(c);
    let state = m.u32(at(c.esi, 0x28))?;
    cmp(c, state, 2);
    c.eax = u32::from(state != 2);
    m.set_u32(at(c.esi, 0x28), c.eax)?;
    c.eax = zero(c);
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

fn unmute(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    let held = m.u32(at(c.ecx, 4))?;
    cmp(c, held, 0);
    if held == 0 {
        c.eax = m.u32(at(c.ecx, 0x28))?;
        // dec, neg, sbb, add: 3 when the state was one, else 2.
        c.eax = add(c, if c.eax == 1 { 0 } else { u32::MAX }, 3);
        m.set_u32(at(c.ecx, 0x28), c.eax)?;
    }
    m.set_u32(at(c.ecx, 0x24), 0)?;
    c.eax = zero(c);
    m.ret(c, 0)
}

/// Describe packet `[esp+8]` of the ring at `this+ring` in the XMEDIAPACKET
/// at `[esp+4]`.
fn packet(c: &mut CpuAbi, m: &mut Guest, ring: u32) -> Out {
    c.edx = arg(c, m, 4)?;
    push(c, m, c.esi)?;
    push(c, m, c.edi)?;
    c.esi = c.ecx;
    push(c, m, 6)?;
    c.ecx = pop(c, m)?;
    c.eax = zero(c);
    c.edi = c.edx;
    rep_stos(c, m)?;
    c.eax = arg(c, m, 0x10)?;
    c.ecx = c.eax.wrapping_mul(5);
    c.ecx = shl(c, c.ecx, 7);
    let base = m.u32(at(c.esi, ring))?;
    c.ecx = add(c, c.ecx, base);
    c.edi = pop(c, m)?;
    m.set_u32(at(c.edx, 0x10), c.eax)?;
    m.set_u32(c.edx, c.ecx)?;
    m.set_u32(at(c.edx, 4), 0x280)?;
    c.eax = zero(c);
    c.esi = pop(c, m)?;
    m.ret(c, 8)
}

fn capture_packet(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    packet(c, m, 0x10)
}

fn render_packet(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    packet(c, m, 0x14)
}

fn talker_status(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x33_4e49 {
        c.eax = m.u32(at(c.ecx, 0x24))?;
        push(c, m, c.esi)?;
        c.esi = arg(c, m, 8)?;
        m.set_u32(c.esi, c.eax)?;
        let muted = m.u32(at(c.ecx, 0x24))?;
        cmp(c, muted, 0);
        if muted == 0 {
            c.ecx = m.u32(at(c.ecx, 0x18))?;
            return m.call(c, 0x33_48c8, 0x33_4e61);
        }
        let cleared = zero(c);
        m.set_u32(at(c.esi, 4), cleared)?;
    } else {
        m.set_u32(at(c.esi, 4), c.eax)?;
    }
    c.eax = zero(c);
    c.esi = pop(c, m)?;
    m.ret(c, 4)
}

/// Step the level toward talking or silence.
fn update_level(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x33_4e70 => {
            push(c, m, c.esi)?;
            c.esi = c.ecx;
            c.ecx = m.u32(at(c.esi, 0x18))?;
            return m.call(c, 0x33_47b2, 0x33_4e7b);
        }
        0x33_4e7b => {
            test(c, c.eax);
            if c.eax != 0 {
                c.ecx = m.u32(at(c.esi, 0x18))?;
                return m.call(c, 0x33_48c8, 0x33_4e87);
            }
            c.eax = E_FAIL;
        }
        _ => {
            test(c, c.eax);
            let talking = c.eax != 0;
            c.eax = m.u32(at(c.esi, 0x30))?;
            let moved = if talking {
                cmp(c, c.eax, 0x154);
                (c.eax < 0x154).then_some(0x14)
            } else {
                test(c, c.eax);
                (c.eax != 0).then_some(0x14_u32.wrapping_neg())
            };
            if let Some(change) = moved {
                c.eax = add(c, c.eax, change);
                m.set_u32(at(c.esi, 0x30), c.eax)?;
            }
            c.eax = zero(c);
        }
    }
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

fn write_pending(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x33_4f07 {
        enter(c, m)?;
        push(c, m, c.ecx)?;
        let cleared = zero(c);
        m.set_u32(c.ebp.wrapping_sub(4), cleared)?;
        push(c, m, c.esi)?;
        c.esi = c.ecx;
        c.eax = m.u32(at(c.esi, 0x70))?;
        c.ecx = m.u32(at(c.esi, 0x6c))?;
        cmp(c, c.eax, c.ecx);
        if c.eax > c.ecx {
            c.eax = sub(c, c.eax, c.ecx);
            c.edx = c.ebp.wrapping_sub(4);
            push(c, m, c.edx)?;
            push(c, m, c.eax)?;
            c.eax = m.u32(at(c.esi, 0x68))?;
            c.eax = add(c, c.eax, c.ecx);
            c.ecx = m.u32(at(c.esi, 0x18))?;
            push(c, m, c.eax)?;
            return m.call(c, 0x33_478e, 0x33_4f31);
        }
    }
    c.eax = m.u32(c.ebp.wrapping_sub(4))?;
    let written = m.u32(at(c.esi, 0x6c))?;
    let written = add(c, written, c.eax);
    m.set_u32(at(c.esi, 0x6c), written)?;
    c.esi = pop(c, m)?;
    leave(c, m)?;
    m.ret(c, 0)
}

fn finish_recording(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x33_4f3a => {
            push(c, m, c.esi)?;
            c.esi = c.ecx;
            let state = m.u32(at(c.esi, 0x64))?;
            cmp(c, state, 3);
            if state == 3 {
                let buffer = m.u32(at(c.esi, 0x68))?;
                cmp(c, buffer, 0);
                if buffer != 0 {
                    return m.call(c, 0x33_4f07, 0x33_4f4e);
                }
            }
        }
        0x33_4f4e => {
            push_from(c, m, at(c.esi, 0x6c))?;
            c.ecx = m.u32(at(c.esi, 0x18))?;
            push_from(c, m, at(c.esi, 0x68))?;
            return m.call(c, 0x33_48ac, 0x33_4f5c);
        }
        0x33_4f5c => return call_through(c, m, RAISE_IRQL, 0x33_4f62),
        0x33_4f62 => {
            let cleared = zero(c);
            m.set_u32(at(c.esi, 0x68), cleared)?;
            c.ecx = low(c.ecx, c.eax as u8);
            m.set_u32(at(c.esi, 0x64), 4)?;
            return call_through(c, m, LOWER_IRQL, 0x33_4f75);
        }
        0x33_4f75 => {
            push_from(c, m, at(c.esi, 0x6c))?;
            c.eax = m.u32(SETTINGS)?;
            push_from(c, m, at(c.esi, 0x78))?;
            c.eax = m.u32(c.eax)?;
            push_from(c, m, c.esi)?;
            c.ecx = m.u32(c.eax)?;
            push(c, m, c.eax)?;
            return call_through(c, m, at(c.ecx, 0x10), 0x33_4f8a);
        }
        _ => {}
    }
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

/// Zero the two packet counters at a raised IRQL.
fn reset_counters(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x33_4f8c => {
            enter(c, m)?;
            push(c, m, c.ecx)?;
            push(c, m, c.ebx)?;
            push(c, m, c.esi)?;
            c.esi = c.ecx;
            call_through(c, m, RAISE_IRQL, 0x33_4f9a)
        }
        0x33_4f9a => {
            let local = c.ebp.wrapping_sub(4);
            c.ebx = low(c.ebx, c.eax as u8);
            c.eax = at(c.esi, 0x3c);
            m.set_u32(local, c.eax)?;
            exchange_zero(c, m, local)?;
            c.esi = add(c, c.esi, 0x40);
            m.set_u32(local, c.esi)?;
            exchange_zero(c, m, local)?;
            c.ecx = low(c.ecx, c.ebx as u8);
            call_through(c, m, LOWER_IRQL, 0x33_4fce)
        }
        _ => {
            c.esi = pop(c, m)?;
            c.ebx = pop(c, m)?;
            leave(c, m)?;
            m.ret(c, 0)
        }
    }
}

/// The unlocked `cmpxchg` exchange loop, storing zero.
fn exchange_zero(c: &mut CpuAbi, m: &mut Guest, local: u32) -> Result<(), GuestFault> {
    c.edx = 0;
    c.ecx = m.u32(local)?;
    c.eax = m.u32(c.ecx)?;
    let (slot, replacement) = (c.ecx, c.edx);
    loop {
        // A failed exchange reloads EAX and tries again.
        let expected = c.eax;
        if m.atomic_cmpxchg(c, slot, 4, replacement)? == expected {
            return Ok(());
        }
    }
}

fn stop_recording(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x33_50a8 => {
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.esi = c.ecx;
            c.edi = E_FAIL;
            call_through(c, m, RAISE_IRQL, 0x33_50b7)
        }
        0x33_50b7 => {
            c.edx = m.u32(at(c.esi, 0x64))?;
            let mut accept = false;
            let mut stop = false;
            for state in [4, 3, 0, 1, 2] {
                if state == 0 {
                    test(c, c.edx);
                } else {
                    cmp(c, c.edx, state);
                }
                if c.edx == state {
                    accept = true;
                    stop = matches!(state, 1 | 2);
                    break;
                }
            }
            if stop {
                m.set_u32(at(c.esi, 0x64), 3)?;
            }
            if accept {
                c.edi = zero(c);
            }
            c.ecx = low(c.ecx, c.eax as u8);
            call_through(c, m, LOWER_IRQL, 0x33_50e3)
        }
        _ => {
            c.eax = c.edi;
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            m.ret(c, 0)
        }
    }
}

fn destroy_talker(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    // The array destructor `0x318d0(array, size, count, destroy)`.
    let destroy_array = |c: &mut CpuAbi, m: &mut Guest, count: u32, array: u32, resume: u32| -> Out {
        push(c, m, c.edi)?;
        push(c, m, count)?;
        push(c, m, 0xc)?;
        push(c, m, array)?;
        m.call(c, 0x03_18d0, resume)
    };
    let free = |c: &mut CpuAbi, m: &mut Guest, offset: u32, resume: u32| -> Out {
        push(c, m, 0x21)?;
        push_from(c, m, at(c.esi, offset))?;
        m.call(c, 0x33_4677, resume)
    };
    match pc {
        0x33_5161 => {
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.esi = c.ecx;
            m.call(c, 0x33_61a4, 0x33_516a)
        }
        0x33_516a => free(c, m, 0x7c, 0x33_5174),
        0x33_5174 => {
            c.edi = 0x33_4abf;
            let array = at(c.esi, 0x4c);
            c.eax = array;
            destroy_array(c, m, 4, array, 0x33_5187)
        }
        0x33_5187 => free(c, m, 0x30, 0x33_5191),
        0x33_5191 => free(c, m, 0x24, 0x33_519b),
        0x33_519b => {
            let array = c.esi;
            destroy_array(c, m, 2, array, 0x33_51a6)
        }
        _ => {
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            m.ret(c, 0)
        }
    }
}

/// A packet completion callback: forward successful ones to the talker.
fn completion(c: &mut CpuAbi, m: &mut Guest, pc: u32, entry: u32, target: u32, resume: u32) -> Out {
    if pc == entry {
        let status = arg(c, m, 0xc)?;
        cmp(c, status, 0);
        if status == 0 {
            push_from(c, m, at(c.esp, 8))?;
            c.ecx = arg(c, m, 8)?;
            return m.call(c, target, resume);
        }
    }
    m.ret(c, 0xc)
}

fn capture_done(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    completion(c, m, pc, 0x33_51a9, 0x33_4ca5, 0x33_51bd)
}

fn render_done(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    completion(c, m, pc, 0x33_51c0, 0x33_4d1f, 0x33_51d4)
}

/// The voice allocator, `0x33463f(size, tag)` with tag 0x21.
fn allocate(c: &mut CpuAbi, m: &mut Guest, size: u32, resume: u32) -> Out {
    push(c, m, 0x21)?;
    push(c, m, size)?;
    m.call(c, 0x33_463f, resume)
}

struct Start {
    entry: u32,
    allocated: u32,
    opened: u32,
    done: u32,
    open: u32,
    stop: u32,
}

fn start(c: &mut CpuAbi, m: &mut Guest, pc: u32, s: Start) -> Out {
    let failed;
    if pc == s.entry {
        push(c, m, c.esi)?;
        c.esi = c.ecx;
        let buffer = m.u32(at(c.esi, 0x14))?;
        cmp(c, buffer, 0);
        push(c, m, c.edi)?;
        if buffer == 0 {
            return allocate(c, m, 0x500, s.allocated);
        }
        c.ecx = m.u32(at(c.esi, 0x18))?;
        return m.call(c, s.open, s.opened);
    } else if pc == s.allocated {
        test(c, c.eax);
        m.set_u32(at(c.esi, 0x14), c.eax)?;
        if c.eax != 0 {
            c.ecx = m.u32(at(c.esi, 0x18))?;
            return m.call(c, s.open, s.opened);
        }
        c.edi = E_OUTOFMEMORY;
        failed = true;
    } else if pc == s.opened {
        c.edi = c.eax;
        test(c, c.edi);
        failed = (c.edi as i32) < 0;
    } else {
        failed = false;
    }
    if failed {
        c.ecx = c.esi;
        return m.call(c, s.stop, s.done);
    }
    c.eax = c.edi;
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

fn start_capture(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    let s = Start {
        entry: 0x33_51d7,
        allocated: 0x33_51ed,
        opened: 0x33_5203,
        done: 0x33_5210,
        open: 0x33_49da,
        stop: 0x33_4b52,
    };
    start(c, m, pc, s)
}

fn start_render(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    let s = Start {
        entry: 0x33_5284,
        allocated: 0x33_529a,
        opened: 0x33_52b0,
        done: 0x33_52bd,
        open: 0x33_4a37,
        stop: 0x33_4b7e,
    };
    start(c, m, pc, s)
}

fn open_capture(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    let open = |c: &mut CpuAbi, m: &mut Guest| -> Out {
        c.ecx = m.u32(at(c.esi, 0x18))?;
        m.call(c, 0x33_49da, 0x33_5252)
    };
    let fail = |c: &mut CpuAbi, m: &mut Guest| -> Out {
        c.ecx = c.esi;
        m.call(c, 0x33_4b5f, 0x33_527f)
    };
    match pc {
        0x33_5215 => {
            push(c, m, c.esi)?;
            c.esi = c.ecx;
            let packets = m.u32(at(c.esi, 0x38))?;
            cmp(c, packets, 0);
            push(c, m, c.edi)?;
            if packets == 0 {
                c.edi = E_FAIL;
                return fail(c, m);
            }
            let cleared = zero(c);
            m.set_u32(at(c.esi, 0x30), cleared)?;
            let buffer = m.u32(at(c.esi, 0x14))?;
            cmp(c, buffer, 0);
            if buffer == 0 {
                return allocate(c, m, 0x500, 0x33_523c);
            }
            open(c, m)
        }
        0x33_523c => {
            test(c, c.eax);
            m.set_u32(at(c.esi, 0x14), c.eax)?;
            if c.eax != 0 {
                return open(c, m);
            }
            c.edi = E_OUTOFMEMORY;
            fail(c, m)
        }
        0x33_5252 => {
            c.edi = c.eax;
            test(c, c.edi);
            if (c.edi as i32) < 0 {
                return fail(c, m);
            }
            c.eax = m.u32(at(c.esi, 0x38))?;
            c.eax = c.eax.wrapping_mul(5);
            push(c, m, 0x21)?;
            c.eax = shl(c, c.eax, 1);
            push(c, m, c.eax)?;
            m.call(c, 0x33_463f, 0x33_5268)
        }
        0x33_5268 => {
            test(c, c.eax);
            m.set_u32(at(c.esi, 0x34), c.eax)?;
            if c.eax == 0 {
                c.edi = E_OUTOFMEMORY;
            }
            test(c, c.edi);
            if (c.edi as i32) < 0 {
                return fail(c, m);
            }
            finish_start(c, m)
        }
        _ => finish_start(c, m),
    }
}

/// `mov eax, edi; pop edi; pop esi; ret`.
fn finish_start(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.eax = c.edi;
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

fn delete_talker(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x33_52c2 => {
            push(c, m, c.esi)?;
            c.esi = c.ecx;
            return m.call(c, 0x33_5161, 0x33_52ca);
        }
        0x33_52ca => {
            let flags = m.u8(at(c.esp, 8))? & 1;
            test8(c, flags);
            if flags != 0 {
                push(c, m, 0x801b)?;
                push(c, m, c.esi)?;
                return m.call(c, 0x33_4677, 0x33_52dc);
            }
        }
        _ => {}
    }
    c.eax = c.esi;
    c.esi = pop(c, m)?;
    m.ret(c, 4)
}

fn go_idle(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x33_52e2 {
        push(c, m, c.esi)?;
        c.esi = c.ecx;
        m.set_u32(at(c.esi, 0x28), 0)?;
        return m.call(c, 0x33_4bc6, 0x33_52f1);
    }
    m.set_u32(at(c.esi, 0x24), 1)?;
    c.eax = zero(c);
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

/// Queue both capture packets on the input stream.
fn prime_capture(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    let next = |c: &mut CpuAbi, m: &mut Guest| -> Out {
        push(c, m, c.ebx)?;
        c.eax = c.ebp.wrapping_sub(0x18);
        push(c, m, c.eax)?;
        c.ecx = c.esi;
        m.call(c, 0x33_4c43, 0x33_531f)
    };
    match pc {
        0x33_52fc => {
            enter(c, m)?;
            c.esp = sub(c, c.esp, 0x18);
            push(c, m, c.ebx)?;
            push(c, m, c.esi)?;
            c.esi = c.ecx;
            c.eax = m.u32(at(c.esi, 0x18))?;
            for offset in [0x18, 0x1c] {
                let cleared = zero(c);
                m.set_u32(at(c.eax, offset), cleared)?;
            }
            c.ebx = zero(c);
            return next(c, m);
        }
        0x33_531f => {
            c.eax = m.u32(at(c.esi, 4))?;
            c.ecx = m.u32(c.eax)?;
            c.edx = c.ebp.wrapping_sub(0x18);
            push(c, m, c.edx)?;
            push(c, m, 0)?;
            push(c, m, c.eax)?;
            return call_through(c, m, at(c.ecx, 0x10), 0x33_532e);
        }
        _ => {}
    }
    test(c, c.eax);
    if (c.eax as i32) >= 0 {
        c.ebx = inc(c, c.ebx);
        cmp(c, c.ebx, 2);
        if c.ebx < 2 {
            return next(c, m);
        }
        c.eax = zero(c);
    } else {
        c.eax = E_FAIL;
    }
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    leave(c, m)?;
    m.ret(c, 0)
}

fn shut_down_local(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    let free = |c: &mut CpuAbi, m: &mut Guest, offset: u32, resume: u32| -> Out {
        push(c, m, 0x21)?;
        push_from(c, m, at(c.esi, offset))?;
        m.call(c, 0x33_4677, resume)
    };
    let clear = |c: &mut CpuAbi, m: &mut Guest, offset: u32| -> Result<(), GuestFault> {
        let cleared = zero(c);
        m.set_u32(at(c.esi, offset), cleared)
    };
    match pc {
        0x33_542e => {
            push(c, m, c.esi)?;
            c.esi = c.ecx;
            m.call(c, 0x33_4bc6, 0x33_5436)
        }
        0x33_5436 => {
            c.ecx = m.u32(at(c.esi, 0x18))?;
            test(c, c.ecx);
            if c.ecx != 0 {
                push(c, m, 1)?;
                return m.call(c, 0x33_52c2, 0x33_5444);
            }
            free(c, m, 0x10, 0x33_5452)
        }
        0x33_5444 => {
            clear(c, m, 0x18)?;
            free(c, m, 0x10, 0x33_5452)
        }
        0x33_5452 => {
            clear(c, m, 0x10)?;
            free(c, m, 0x14, 0x33_5460)
        }
        _ => {
            clear(c, m, 0x14)?;
            c.esi = pop(c, m)?;
            m.ret(c, 0)
        }
    }
}

/// Create the capture and playback streams, then queue their first packets.
fn open_streams(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    // `0x411143(format, voice, 2, settings, callback, context, stream)`.
    let create = |c: &mut CpuAbi, m: &mut Guest, format: u32, callback: u32, out: u32, resume: u32| -> Out {
        push(c, m, out)?;
        push(c, m, c.esi)?;
        push(c, m, callback)?;
        if resume == 0x33_5495 {
            c.ebx = 0x0048_4290;
        }
        push(c, m, c.ebx)?;
        push(c, m, 2)?;
        push_from(c, m, c.esi)?;
        push(c, m, format)?;
        m.call(c, 0x41_1143, resume)
    };
    let failed = |c: &mut CpuAbi, m: &mut Guest| -> Out {
        c.ecx = c.esi;
        m.call(c, 0x33_52e2, 0x33_54f7)
    };
    let done = |c: &mut CpuAbi, m: &mut Guest| -> Out {
        c.eax = c.edi;
        c.edi = pop(c, m)?;
        c.esi = pop(c, m)?;
        c.ebp = pop(c, m)?;
        c.ebx = pop(c, m)?;
        m.ret(c, 0)
    };
    // The tail from `stage`: render priming, capture priming, the reset.
    let settle = |c: &mut CpuAbi, m: &mut Guest, stage: u32| -> Out {
        if stage == 0 {
            let buffer = m.u32(at(c.esi, 0x10))?;
            cmp(c, buffer, c.ebp);
            if buffer != c.ebp {
                c.ecx = c.esi;
                return m.call(c, 0x33_52fc, 0x33_54e0);
            }
        }
        cmp(c, c.edi, c.ebp);
        m.set_u32(at(c.esi, 0x24), c.ebp)?;
        m.set_u32(at(c.esi, 0x28), c.ebp)?;
        if (c.edi as i32) < c.ebp as i32 {
            return failed(c, m);
        }
        done(c, m)
    };
    // Each resumed callee's HRESULT lands in EDI.
    let check = |c: &mut CpuAbi| {
        c.edi = c.eax;
        cmp(c, c.edi, c.ebp);
        (c.edi as i32) >= c.ebp as i32
    };
    match pc {
        0x33_5466 => {
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            push(c, m, c.esi)?;
            c.esi = c.ecx;
            push(c, m, c.edi)?;
            c.edi = at(c.esi, 4);
            c.ebp = zero(c);
            let stream = m.u32(c.edi)?;
            cmp(c, stream, c.ebp);
            if stream != c.ebp {
                return m.call(c, 0x33_52e2, 0x33_547a);
            }
            let out = c.edi;
            create(c, m, 0x40_88b0, 0x33_51a9, out, 0x33_5495)
        }
        0x33_547a => {
            let out = c.edi;
            create(c, m, 0x40_88b0, 0x33_51a9, out, 0x33_5495)
        }
        0x33_5495 => {
            if !check(c) {
                return failed(c, m);
            }
            let capture = m.u32(CAPTURE_UP)?;
            cmp(c, capture, c.ebp);
            if capture == c.ebp {
                return settle(c, m, 0);
            }
            let out = at(c.esi, 8);
            c.eax = out;
            create(c, m, 0x40_88bc, 0x33_51c0, out, 0x33_54bc)
        }
        0x33_54bc => {
            if !check(c) {
                return failed(c, m);
            }
            let buffer = m.u32(at(c.esi, 0x14))?;
            cmp(c, buffer, c.ebp);
            if buffer == c.ebp {
                return settle(c, m, 0);
            }
            c.ecx = c.esi;
            m.call(c, 0x33_5345, 0x33_54ce)
        }
        0x33_54ce => {
            if !check(c) {
                return failed(c, m);
            }
            settle(c, m, 0)
        }
        0x33_54e0 => {
            if !check(c) {
                return failed(c, m);
            }
            settle(c, m, 1)
        }
        _ => done(c, m),
    }
}

/// Move a local talker to idle, capturing or playing.
fn change_mode(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    // `controller->vtbl[1](controller, port, on)`.
    let notify = |c: &mut CpuAbi, m: &mut Guest| -> Out {
        c.eax = arg(c, m, 0xc)?;
        push_from(c, m, c.esi)?;
        c.ecx = m.u32(c.eax)?;
        push(c, m, c.eax)?;
        call_through(c, m, at(c.ecx, 4), 0x33_5569)
    };
    let announce = |c: &mut CpuAbi, m: &mut Guest, on: u32, resume: u32| -> Out {
        c.eax = m.u32(c.edi)?;
        push(c, m, on)?;
        push_from(c, m, c.esi)?;
        push(c, m, c.edi)?;
        call_through(c, m, at(c.eax, 4), resume)
    };
    let level = |c: &mut CpuAbi, m: &mut Guest, resume: u32| -> Out {
        push_from(c, m, at(c.esi, 0x20))?;
        c.ecx = c.esi;
        m.call(c, 0x33_4b8b, resume)
    };
    match pc {
        0x33_54fe => {
            push(c, m, c.esi)?;
            c.esi = c.ecx;
            c.eax = m.u32(at(c.esi, 0x28))?;
            for mode in 1..=3 {
                c.eax = dec(c, c.eax);
                if c.eax == 0 {
                    c.ecx = c.esi;
                    return match mode {
                        1 => m.call(c, 0x33_52e2, 0x33_555b),
                        2 => m.call(c, 0x33_5466, 0x33_5546),
                        _ => {
                            push(c, m, c.edi)?;
                            m.call(c, 0x33_52e2, 0x33_5513)
                        }
                    };
                }
            }
        }
        0x33_5513 => {
            c.edi = arg(c, m, 0xc)?;
            return announce(c, m, 1, 0x33_5521);
        }
        0x33_5521 => {
            c.ecx = c.esi;
            return m.call(c, 0x33_5466, 0x33_5528);
        }
        0x33_5528 => return level(c, m, 0x33_5532),
        0x33_5532 => return announce(c, m, 0, 0x33_553c),
        0x33_553c => c.edi = pop(c, m)?,
        0x33_5546 => return level(c, m, 0x33_5550),
        0x33_5550 => {
            push(c, m, 0)?;
            return notify(c, m);
        }
        0x33_555b => {
            push(c, m, 1)?;
            return notify(c, m);
        }
        _ => {}
    }
    c.esi = pop(c, m)?;
    m.ret(c, 4)
}

fn initialize_local(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    let construct = |c: &mut CpuAbi, m: &mut Guest| -> Out {
        push(c, m, 0x801b)?;
        push(c, m, 0x94)?;
        m.call(c, 0x33_463f, 0x33_55ab)
    };
    let fail = |c: &mut CpuAbi, m: &mut Guest| -> Out {
        c.ecx = c.esi;
        m.call(c, 0x33_542e, 0x33_5608)
    };
    let done = |c: &mut CpuAbi, m: &mut Guest| -> Out {
        c.edi = pop(c, m)?;
        c.esi = pop(c, m)?;
        c.eax = c.ebx;
        c.ebx = pop(c, m)?;
        m.ret(c, 0)
    };
    let store_device = |c: &mut CpuAbi, m: &mut Guest| -> Out {
        test(c, c.eax);
        m.set_u32(at(c.esi, 0x18), c.eax)?;
        if c.eax == 0 {
            c.ebx = E_OUTOFMEMORY;
            return fail(c, m);
        }
        c.ecx = c.eax;
        m.call(c, 0x33_497a, 0x33_55d8)
    };
    match pc {
        0x33_556d => {
            push(c, m, c.ebx)?;
            push(c, m, c.esi)?;
            c.esi = c.ecx;
            let ring = m.u32(at(c.esi, 0x10))?;
            cmp(c, ring, 0);
            push(c, m, c.edi)?;
            c.edi = 0x500;
            if ring == 0 {
                return allocate(c, m, c.edi, 0x33_5585);
            }
            construct(c, m)
        }
        0x33_5585 => {
            test(c, c.eax);
            m.set_u32(at(c.esi, 0x10), c.eax)?;
            if c.eax == 0 {
                c.ebx = E_OUTOFMEMORY;
                return fail(c, m);
            }
            for offset in [0x1c, 0x20] {
                c.eax = m.u32(DEFAULT_LEVEL)?;
                m.set_u32(at(c.esi, offset), c.eax)?;
            }
            construct(c, m)
        }
        0x33_55ab => {
            test(c, c.eax);
            if c.eax != 0 {
                c.ecx = m.u32(SETTINGS)?;
                push_from(c, m, at(c.ecx, 0x20))?;
                c.ecx = c.eax;
                return m.call(c, 0x33_50e8, 0x33_55bf);
            }
            c.eax = zero(c);
            store_device(c, m)
        }
        0x33_55bf => store_device(c, m),
        0x33_55d8 => {
            c.ebx = c.eax;
            test(c, c.ebx);
            if (c.ebx as i32) < 0 {
                return fail(c, m);
            }
            c.eax = m.u32(SETTINGS)?;
            let playback = m.u32(at(c.eax, 0x24))?;
            cmp(c, playback, 0);
            if playback != 0 {
                return allocate(c, m, c.edi, 0x33_55f1);
            }
            test(c, c.ebx);
            done(c, m)
        }
        0x33_55f1 => {
            test(c, c.eax);
            m.set_u32(at(c.esi, 0x14), c.eax)?;
            if c.eax == 0 {
                c.ebx = E_OUTOFMEMORY;
            }
            test(c, c.ebx);
            if (c.ebx as i32) < 0 {
                return fail(c, m);
            }
            done(c, m)
        }
        _ => done(c, m),
    }
}

// The voice chat mode.

/// Append an event `(kind, talker)` and add `weight` to the pending total.
fn queue_event(c: &mut CpuAbi, m: &mut Guest, kind: u32) -> Out {
    c.eax = at(c.ecx, 0xfc);
    c.edx = m.u32(c.eax)?;
    m.set_u32(at(c.ecx, c.edx.wrapping_mul(8).wrapping_add(0x6c)), kind)?;
    c.edx = m.u32(c.eax)?;
    push(c, m, c.esi)?;
    c.esi = arg(c, m, 8)?;
    m.set_u32(at(c.ecx, c.edx.wrapping_mul(8).wrapping_add(0x70)), c.esi)?;
    let count = m.u32(c.eax)?;
    let count = inc(c, count);
    m.set_u32(c.eax, count)?;
    let weight = m.u32(at(c.ecx, 0x100))?;
    let weight = if kind == 1 { add(c, weight, 2) } else { inc(c, weight) };
    m.set_u32(at(c.ecx, 0x100), weight)?;
    c.esi = pop(c, m)?;
    m.ret(c, 4)
}

fn queue_join(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    queue_event(c, m, 1)
}

fn queue_leave(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    queue_event(c, m, 2)
}

/// Withdraw a queued event for `[esp+4]`, closing the gap.
fn cancel_event(c: &mut CpuAbi, m: &mut Guest, join: bool) -> Out {
    c.eax = m.u32(at(c.ecx, 0xfc))?;
    test(c, c.eax);
    if c.eax != 0 {
        push(c, m, c.esi)?;
        c.edx = zero(c);
        test(c, c.eax);
        push(c, m, c.edi)?;
        if c.eax != 0 {
            c.esi = at(c.ecx, 0x70);
            loop {
                c.edi = arg(c, m, 0xc)?;
                let talker = m.u32(c.esi)?;
                cmp(c, c.edi, talker);
                if c.edi == talker {
                    break;
                }
                c.edx = inc(c, c.edx);
                c.esi = add(c, c.esi, 8);
                let count = m.u32(at(c.ecx, 0xfc))?;
                cmp(c, c.edx, count);
                if c.edx >= count {
                    break;
                }
            }
        }
        c.eax = dec(c, c.eax);
        cmp(c, c.edx, c.eax);
        c.esi = c.edx;
        if c.edx < c.eax {
            c.eax = at(c.ecx, c.edx.wrapping_mul(8).wrapping_add(0x6c));
            loop {
                for offset in [0, 4] {
                    c.edi = m.u32(at(c.eax, offset + 8))?;
                    m.set_u32(at(c.eax, offset), c.edi)?;
                }
                c.edi = m.u32(at(c.ecx, 0xfc))?;
                c.esi = inc(c, c.esi);
                c.eax = add(c, c.eax, 8);
                c.edi = dec(c, c.edi);
                cmp(c, c.esi, c.edi);
                if c.esi >= c.edi {
                    break;
                }
            }
        }
        c.eax = m.u32(at(c.ecx, 0xfc))?;
        cmp(c, c.edx, c.eax);
        c.edi = pop(c, m)?;
        c.esi = pop(c, m)?;
        if c.edx < c.eax {
            c.eax = dec(c, c.eax);
            m.set_u32(at(c.ecx, 0xfc), c.eax)?;
            let cleared = zero(c);
            m.set_u32(at(c.ecx, c.eax.wrapping_mul(8).wrapping_add(0x6c)), cleared)?;
            c.eax = m.u32(at(c.ecx, 0xfc))?;
            let cleared = zero(c);
            m.set_u32(at(c.ecx, c.eax.wrapping_mul(8).wrapping_add(0x70)), cleared)?;
            let weight = m.u32(at(c.ecx, 0x100))?;
            let weight = if join {
                add(c, weight, 2_u32.wrapping_neg())
            } else {
                dec(c, weight)
            };
            m.set_u32(at(c.ecx, 0x100), weight)?;
        }
    }
    m.ret(c, 4)
}

fn cancel_join(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    cancel_event(c, m, true)
}

fn cancel_leave(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    cancel_event(c, m, false)
}

fn start_talker(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc != 0x33_353c {
        return m.ret(c, 4);
    }
    c.eax = m.u32(SETTINGS)?;
    c.eax = m.u32(at(c.eax, 0xc))?;
    c.ecx = arg(c, m, 4)?;
    m.set_u32(at(c.ecx, 0x38), c.eax)?;
    m.call(c, 0x33_5215, 0x33_3550)
}

fn stop_talker(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc != 0x33_3553 {
        return m.ret(c, 4);
    }
    c.ecx = arg(c, m, 4)?;
    m.call(c, 0x33_4b5f, 0x33_355c)
}

/// Move up to two active local talkers to the end of the list and queue them.
fn promote_speakers(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    let local = |c: &CpuAbi, offset: u32| c.ebp.wrapping_sub(offset);
    let visit = |c: &mut CpuAbi, m: &mut Guest| -> Result<Option<TransferAbi>, GuestFault> {
        let room = m.u32(local(c, 4))?;
        cmp(c, room, 0);
        if room == 0 {
            return Ok(None);
        }
        c.eax = m.u32(at(c.esi, 8))?;
        c.ecx = m.u32(local(c, 8))?;
        c.edi = m.u32(at(c.ecx, c.eax))?;
        c.ecx = m.u32(at(c.edi, 0x18))?;
        m.call(c, 0x33_48c8, 0x33_3598).map(Some)
    };
    let finish = |c: &mut CpuAbi, m: &mut Guest| -> Out {
        c.esi = pop(c, m)?;
        leave(c, m)?;
        m.ret(c, 0)
    };
    let drop_locals = |c: &mut CpuAbi, m: &mut Guest| -> Out {
        c.edi = pop(c, m)?;
        c.ebx = pop(c, m)?;
        finish(c, m)
    };
    if pc == 0x33_355f {
        enter(c, m)?;
        c.esp = sub(c, c.esp, 0xc);
        push(c, m, c.esi)?;
        c.eax = zero(c);
        c.esi = c.ecx;
        let count = m.u32(at(c.esi, 0xc))?;
        cmp(c, count, c.eax);
        m.set_u32(local(c, 4), 2)?;
        m.set_u32(local(c, 0xc), c.eax)?;
        if count <= c.eax {
            return finish(c, m);
        }
        push(c, m, c.ebx)?;
        c.ebx = zero(c);
        c.ebx = inc(c, c.ebx);
        m.set_u32(local(c, 8), c.eax)?;
        push(c, m, c.edi)?;
        return match visit(c, m)? {
            Some(call) => Ok(call),
            None => drop_locals(c, m),
        };
    }
    let mut moved = false;
    if pc == 0x33_3598 {
        test(c, c.eax);
        if c.eax != 0 {
            push(c, m, c.edi)?;
            c.ecx = c.esi;
            return m.call(c, 0x33_34ed, 0x33_35a4);
        }
    } else {
        let count = m.u32(at(c.esi, 0xc))?;
        cmp(c, c.ebx, count);
        c.ecx = c.ebx;
        if c.ebx < count {
            loop {
                c.eax = m.u32(at(c.esi, 8))?;
                c.eax = at(c.eax, c.ecx.wrapping_mul(4));
                c.edx = m.u32(c.eax)?;
                c.ecx = inc(c, c.ecx);
                m.set_u32(c.eax.wrapping_sub(4), c.edx)?;
                let count = m.u32(at(c.esi, 0xc))?;
                cmp(c, c.ecx, count);
                if c.ecx >= count {
                    break;
                }
            }
        }
        c.eax = m.u32(at(c.esi, 0xc))?;
        c.ecx = m.u32(at(c.esi, 8))?;
        let room = m.u32(local(c, 4))?;
        let room = dec(c, room);
        m.set_u32(local(c, 4), room)?;
        m.set_u32(at(c.ecx, c.eax.wrapping_mul(4).wrapping_sub(4)), c.edi)?;
        moved = true;
    }
    if !moved {
        let offset = m.u32(local(c, 8))?;
        let offset = add(c, offset, 4);
        m.set_u32(local(c, 8), offset)?;
        c.ebx = inc(c, c.ebx);
    }
    let seen = m.u32(local(c, 0xc))?;
    let seen = inc(c, seen);
    m.set_u32(local(c, 0xc), seen)?;
    c.eax = m.u32(local(c, 0xc))?;
    let count = m.u32(at(c.esi, 0xc))?;
    cmp(c, c.eax, count);
    if c.eax < count
        && let Some(call) = visit(c, m)?
    {
        return Ok(call);
    }
    drop_locals(c, m)
}

/// Queue a leave for each remote talker with listeners, up to the speaker
/// limit, and silence the levels of the others.
fn retire_listeners(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    // Zero the level block and speaking state of the record in EDX.
    let silence = |c: &mut CpuAbi, m: &mut Guest| -> Result<(), GuestFault> {
        c.edi = m.u32(at(c.edx, 0x24))?;
        push(c, m, 0x50)?;
        c.eax = zero(c);
        c.ecx = pop(c, m)?;
        rep_stos(c, m)?;
        m.set_u32(at(c.edx, 0x4c), c.eax)
    };
    let record = |c: &mut CpuAbi, m: &mut Guest| -> Result<(), GuestFault> {
        c.eax = m.u32(at(c.esi, 0x20))?;
        c.edx = m.u32(at(c.eax, c.ebx.wrapping_mul(4)))?;
        Ok(())
    };
    let more = |c: &mut CpuAbi, m: &mut Guest| -> Result<bool, GuestFault> {
        let count = m.u32(at(c.esi, 0x14))?;
        cmp(c, c.ebx, count);
        Ok(c.ebx < count)
    };
    let mut resumed = pc == 0x33_3608;
    if !resumed {
        push(c, m, c.ebx)?;
        push(c, m, c.ebp)?;
        push(c, m, c.esi)?;
        c.esi = c.ecx;
        c.ebp = m.u32(at(c.esi, 0x1c))?;
        c.ebx = zero(c);
        let any = more(c, m)?;
        push(c, m, c.edi)?;
        if !any {
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            c.ebx = pop(c, m)?;
            return m.ret(c, 0);
        }
    }
    loop {
        if resumed {
            c.ebp = dec(c, c.ebp);
            resumed = false;
        } else {
            test(c, c.ebp);
            if c.ebp == 0 {
                break;
            }
            record(c, m)?;
            let listeners = m.u32(at(c.edx, 0x14))?;
            cmp(c, listeners, 0);
            if listeners != 0 {
                push(c, m, c.edx)?;
                c.ecx = c.esi;
                return m.call(c, 0x33_3515, 0x33_3608);
            }
            silence(c, m)?;
        }
        c.ebx = inc(c, c.ebx);
        if !more(c, m)? {
            break;
        }
    }
    while more(c, m)? {
        record(c, m)?;
        silence(c, m)?;
        c.ebx = inc(c, c.ebx);
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 0)
}

fn is_current_mode(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x33_363e {
        push(c, m, c.esi)?;
        c.esi = c.ecx;
        c.ecx = m.u32(SETTINGS)?;
        push(c, m, 2)?;
        return m.call(c, 0x33_2b62, 0x33_364e);
    }
    c.ecx = c.eax;
    c.eax = c.esi.wrapping_sub(c.ecx);
    // neg, sbb, and: E_FAIL when this is not the current object.
    c.eax = logic(c, if c.eax == 0 { 0 } else { E_FAIL });
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

/// `0x33365f(a, b, _)`: the record with this 64-bit id, or null.
fn find_talker(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    enter(c, m)?;
    push(c, m, c.ecx)?;
    push(c, m, c.ebx)?;
    push(c, m, c.esi)?;
    c.esi = m.u32(at(c.ecx, 0x14))?;
    c.ebx = zero(c);
    cmp(c, c.esi, c.ebx);
    let found = c.ebp.wrapping_sub(4);
    m.set_u32(found, c.ebx)?;
    if c.esi > c.ebx {
        c.ecx = m.u32(at(c.ecx, 0x20))?;
        push(c, m, c.edi)?;
        c.edi = c.ecx;
        loop {
            c.edx = m.u32(c.edi)?;
            c.eax = m.u32(c.edx)?;
            let first = m.u32(at(c.ebp, 8))?;
            cmp(c, c.eax, first);
            if c.eax == first {
                c.eax = m.u32(at(c.edx, 4))?;
                let second = m.u32(at(c.ebp, 0xc))?;
                cmp(c, c.eax, second);
                if c.eax == second {
                    c.eax = m.u32(at(c.ecx, c.ebx.wrapping_mul(4)))?;
                    m.set_u32(found, c.eax)?;
                    break;
                }
            }
            c.ebx = inc(c, c.ebx);
            c.edi = add(c, c.edi, 4);
            cmp(c, c.ebx, c.esi);
            if c.ebx >= c.esi {
                break;
            }
        }
        c.edi = pop(c, m)?;
    }
    c.eax = m.u32(found)?;
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    leave(c, m)?;
    m.ret(c, 0xc)
}

/// `0x3336a2(a, b, _)`: the index of the record with this id.
fn find_talker_index(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    c.eax = m.u32(at(c.ecx, 0x18))?;
    push(c, m, c.esi)?;
    c.esi = m.u32(at(c.ecx, 0x14))?;
    push(c, m, c.edi)?;
    c.edi = zero(c);
    test(c, c.esi);
    if c.esi != 0 {
        c.ecx = m.u32(at(c.ecx, 0x20))?;
        push(c, m, c.ebx)?;
        loop {
            c.edx = m.u32(c.ecx)?;
            c.ebx = m.u32(c.edx)?;
            let first = arg(c, m, 0x10)?;
            cmp(c, c.ebx, first);
            if c.ebx == first {
                c.edx = m.u32(at(c.edx, 4))?;
                let second = arg(c, m, 0x14)?;
                cmp(c, c.edx, second);
                if c.edx == second {
                    c.eax = c.edi;
                    break;
                }
            }
            c.edi = inc(c, c.edi);
            c.ecx = add(c, c.ecx, 4);
            cmp(c, c.edi, c.esi);
            if c.edi >= c.esi {
                break;
            }
        }
        c.ebx = pop(c, m)?;
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    m.ret(c, 0xc)
}

/// Claim the first free 0x60-byte talker slot.
fn free_talker_slot(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    push(c, m, c.esi)?;
    c.esi = m.u32(at(c.ecx, 0x18))?;
    c.eax = zero(c);
    let used = m.u32(at(c.ecx, 0x14))?;
    cmp(c, used, c.esi);
    if used != c.esi {
        c.edx = zero(c);
        test(c, c.esi);
        if c.esi != 0 {
            c.ecx = m.u32(at(c.ecx, 0x10))?;
            push(c, m, c.edi)?;
            c.edi = at(c.ecx, 0x50);
            loop {
                let slot = m.u32(c.edi)?;
                cmp(c, slot, u32::MAX);
                if slot == u32::MAX {
                    c.eax = c.edx.wrapping_mul(3);
                    c.eax = shl(c, c.eax, 5);
                    c.eax = add(c, c.eax, c.ecx);
                    m.set_u32(at(c.eax, 0x50), c.edx)?;
                    break;
                }
                c.edx = inc(c, c.edx);
                c.edi = add(c, c.edi, 0x60);
                cmp(c, c.edx, c.esi);
                if c.edx >= c.esi {
                    break;
                }
            }
            c.edi = pop(c, m)?;
        }
    }
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

fn add_talker(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    let irql = |c: &CpuAbi| c.ebp.wrapping_sub(1);
    let result = |c: &CpuAbi| c.ebp.wrapping_sub(8);
    let record = |c: &CpuAbi| c.ebp.wrapping_sub(0xc);
    let unlock = |c: &mut CpuAbi, m: &mut Guest| -> Out {
        c.ecx = low(c.ecx, m.u8(irql(c))?);
        call_through(c, m, LOWER_IRQL, 0x33_3773)
    };
    let done = |c: &mut CpuAbi, m: &mut Guest| -> Out {
        c.eax = m.u32(result(c))?;
        c.edi = pop(c, m)?;
        c.esi = pop(c, m)?;
        c.ebx = pop(c, m)?;
        leave(c, m)?;
        m.ret(c, 0xc)
    };
    let taken = |c: &mut CpuAbi, m: &mut Guest| -> Out {
        m.set_u32(result(c), E_FAIL)?;
        unlock(c, m)
    };
    match pc {
        0x33_370e => {
            enter(c, m)?;
            c.esp = sub(c, c.esp, 0xc);
            let cleared = zero(c);
            m.set_u32(result(c), cleared)?;
            push(c, m, c.ebx)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.ebx = c.ecx;
            call_through(c, m, RAISE_IRQL, 0x33_3723)
        }
        0x33_3723 => {
            c.esp = sub(c, c.esp, 0xc);
            c.edi = c.esp;
            c.esi = at(c.ebp, 8);
            movs(c, m, 4)?;
            movs(c, m, 4)?;
            c.ecx = c.ebx;
            m.set_u8(irql(c), c.eax as u8)?;
            movs(c, m, 4)?;
            m.call(c, 0x33_365f, 0x33_3738)
        }
        0x33_3738 => {
            test(c, c.eax);
            m.set_u32(record(c), c.eax)?;
            if c.eax != 0 {
                return taken(c, m);
            }
            c.ecx = c.ebx;
            m.call(c, 0x33_36d9, 0x33_374f)
        }
        0x33_374f => {
            test(c, c.eax);
            m.set_u32(record(c), c.eax)?;
            if c.eax == 0 {
                return taken(c, m);
            }
            c.esi = at(c.ebp, 8);
            c.edi = c.eax;
            for _ in 0..3 {
                movs(c, m, 4)?;
            }
            c.ecx = m.u32(at(c.ebx, 0x14))?;
            c.edx = m.u32(at(c.ebx, 0x20))?;
            m.set_u32(at(c.edx, c.ecx.wrapping_mul(4)), c.eax)?;
            let count = m.u32(at(c.ebx, 0x14))?;
            let count = inc(c, count);
            m.set_u32(at(c.ebx, 0x14), count)?;
            unlock(c, m)
        }
        0x33_3773 => {
            let value = m.u32(result(c))?;
            cmp(c, value, 0);
            if (value as i32) >= 0 {
                c.ecx = m.u32(record(c))?;
                return m.call(c, 0x33_5bd6, 0x33_3781);
            }
            done(c, m)
        }
        _ => done(c, m),
    }
}

/// Write the talker count and each 12-byte id.
fn list_talkers(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    c.eax = m.u32(at(c.ecx, 0x14))?;
    c.edx = arg(c, m, 4)?;
    m.set_u32(c.edx, c.eax)?;
    c.eax = zero(c);
    let count = m.u32(at(c.ecx, 0x14))?;
    cmp(c, count, c.eax);
    if count != 0 {
        c.edx = arg(c, m, 8)?;
        push(c, m, c.esi)?;
        push(c, m, c.edi)?;
        loop {
            c.esi = m.u32(at(c.ecx, 0x20))?;
            c.esi = m.u32(at(c.esi, c.eax.wrapping_mul(4)))?;
            c.edi = c.edx;
            movs(c, m, 4)?;
            movs(c, m, 4)?;
            c.eax = inc(c, c.eax);
            movs(c, m, 4)?;
            c.edx = add(c, c.edx, 0xc);
            let count = m.u32(at(c.ecx, 0x14))?;
            cmp(c, c.eax, count);
            if c.eax >= count {
                break;
            }
        }
        c.edi = pop(c, m)?;
        c.esi = pop(c, m)?;
    }
    c.eax = zero(c);
    m.ret(c, 8)
}

/// Move one updated talker to its place in the priority order.
fn sort_talker(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    let next = |c: &mut CpuAbi, m: &mut Guest| -> Out {
        c.eax = m.u32(at(c.esi, 0x20))?;
        c.ecx = m.u32(at(c.eax, c.edi.wrapping_mul(4).wrapping_sub(4)))?;
        m.call(c, 0x33_59d0, 0x33_3811)
    };
    let done = |c: &mut CpuAbi, m: &mut Guest| -> Out {
        c.edi = pop(c, m)?;
        c.esi = pop(c, m)?;
        c.ebp = pop(c, m)?;
        c.ebx = pop(c, m)?;
        m.ret(c, 4)
    };
    match pc {
        0x33_37bc => {
            push(c, m, c.ebx)?;
            c.ebx = arg(c, m, 8)?;
            push(c, m, c.ebp)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.esi = c.ecx;
            c.eax = m.u32(at(c.esi, 0x20))?;
            c.edi = c.ebx;
            c.edi = shl(c, c.edi, 2);
            c.ecx = m.u32(at(c.edi, c.eax))?;
            m.call(c, 0x33_59d0, 0x33_37d6)
        }
        0x33_37d6 => {
            c.ebp = c.eax;
            c.eax = m.u32(at(c.esi, 0x14))?;
            cmp(c, c.eax, 1);
            if c.eax <= 1 {
                return done(c, m);
            }
            c.eax = dec(c, c.eax);
            cmp(c, c.ebx, c.eax);
            if c.ebx != c.eax {
                c.eax = m.u32(at(c.esi, 0x20))?;
                c.ecx = at(c.eax, c.edi);
                c.edi = m.u32(at(c.esi, 0x14))?;
                c.eax = m.u32(at(c.eax, c.edi.wrapping_mul(4).wrapping_sub(4)))?;
                c.edx = m.u32(c.ecx)?;
                m.set_u32(c.ecx, c.eax)?;
                c.eax = m.u32(at(c.esi, 0x14))?;
                c.ecx = m.u32(at(c.esi, 0x20))?;
                m.set_u32(at(c.ecx, c.eax.wrapping_mul(4).wrapping_sub(4)), c.edx)?;
            }
            c.edi = m.u32(at(c.esi, 0x14))?;
            c.edi = dec(c, c.edi);
            if c.edi != 0 {
                return next(c, m);
            }
            done(c, m)
        }
        _ => {
            cmp(c, c.ebp, c.eax);
            if c.ebp < c.eax {
                c.eax = m.u32(at(c.esi, 0x20))?;
                c.eax = at(c.eax, c.edi.wrapping_mul(4));
                c.edx = m.u32(c.eax)?;
                c.ecx = m.u32(c.eax.wrapping_sub(4))?;
                m.set_u32(c.eax.wrapping_sub(4), c.edx)?;
                c.eax = m.u32(at(c.esi, 0x20))?;
                m.set_u32(at(c.eax, c.edi.wrapping_mul(4)), c.ecx)?;
                c.edi = dec(c, c.edi);
                if c.edi != 0 {
                    return next(c, m);
                }
            }
            done(c, m)
        }
    }
}

fn update_talker(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    let status = |c: &CpuAbi| c.ebp.wrapping_sub(4);
    match pc {
        0x33_3833 => {
            enter(c, m)?;
            push(c, m, c.ecx)?;
            push(c, m, c.ebx)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.esp = sub(c, c.esp, 0xc);
            c.edi = c.esp;
            c.esi = at(c.ebp, 8);
            movs(c, m, 4)?;
            movs(c, m, 4)?;
            c.ebx = c.ecx;
            m.set_u32(status(c), E_FAIL)?;
            movs(c, m, 4)?;
            return m.call(c, 0x33_36a2, 0x33_3853);
        }
        0x33_3853 => {
            c.esi = c.eax;
            let limit = m.u32(at(c.ebx, 0x18))?;
            cmp(c, c.esi, limit);
            if c.esi < limit {
                push_from(c, m, at(c.ebp, 0x18))?;
                c.eax = m.u32(at(c.ebx, 0x20))?;
                push_from(c, m, at(c.ebp, 0x14))?;
                c.ecx = m.u32(at(c.eax, c.esi.wrapping_mul(4)))?;
                return m.call(c, 0x33_59ea, 0x33_386b);
            }
        }
        0x33_386b => {
            test(c, c.eax);
            m.set_u32(status(c), c.eax)?;
            if (c.eax as i32) >= 0 {
                push(c, m, c.esi)?;
                c.ecx = c.ebx;
                return m.call(c, 0x33_37bc, 0x33_387a);
            }
        }
        _ => {}
    }
    c.eax = m.u32(status(c))?;
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    leave(c, m)?;
    m.ret(c, 0x14)
}

fn set_speaker_limit(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    c.eax = arg(c, m, 4)?;
    m.set_u32(at(c.ecx, 0x1c), c.eax)?;
    c.eax = zero(c);
    m.ret(c, 4)
}

/// Cancel the timer and free the talker records.
fn shut_down(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    let release = |c: &mut CpuAbi, m: &mut Guest| -> Out {
        c.eax = m.u32(at(c.esi, 0x24))?;
        cmp(c, c.eax, c.ebp);
        if c.eax != c.ebp {
            push(c, m, c.eax)?;
            return m.call(c, 0x37_9f2a, 0x33_39cc);
        }
        c.esi = pop(c, m)?;
        c.ebp = pop(c, m)?;
        m.ret(c, 0)
    };
    let destroy = |c: &mut CpuAbi, m: &mut Guest| -> Out {
        c.ecx = m.u32(at(c.esi, 0x10))?;
        c.ecx = add(c, c.ecx, c.ebx);
        m.call(c, 0x33_57ce, 0x33_39a3)
    };
    let free_array = |c: &mut CpuAbi, m: &mut Guest| -> Out {
        c.ecx = m.u32(at(c.esi, 0x10))?;
        cmp(c, c.ecx, c.ebp);
        c.edi = pop(c, m)?;
        if c.ecx != c.ebp {
            push(c, m, 3)?;
            return m.call(c, 0x33_340a, 0x33_39bc);
        }
        m.set_u32(at(c.esi, 0x10), c.ebp)?;
        release(c, m)
    };
    match pc {
        0x33_3965 => {
            push(c, m, c.ebp)?;
            push(c, m, c.esi)?;
            c.esi = c.ecx;
            c.eax = at(c.esi, 0x28);
            push(c, m, c.eax)?;
            call_through(c, m, CANCEL_TIMER, 0x33_3973)
        }
        0x33_3973 => {
            c.ecx = c.esi;
            m.call(c, 0x33_3211, 0x33_397a)
        }
        0x33_397a => {
            push(c, m, 0x23)?;
            push_from(c, m, at(c.esi, 0x20))?;
            m.call(c, 0x33_4677, 0x33_3984)
        }
        0x33_3984 => {
            c.ebp = zero(c);
            let array = m.u32(at(c.esi, 0x10))?;
            cmp(c, array, c.ebp);
            m.set_u32(at(c.esi, 0x20), c.ebp)?;
            if array == c.ebp {
                return release(c, m);
            }
            push(c, m, c.edi)?;
            c.edi = zero(c);
            let count = m.u32(at(c.esi, 0x18))?;
            cmp(c, count, c.ebp);
            if count <= c.ebp {
                return free_array(c, m);
            }
            push(c, m, c.ebx)?;
            c.ebx = zero(c);
            destroy(c, m)
        }
        0x33_39a3 => {
            c.edi = inc(c, c.edi);
            c.ebx = add(c, c.ebx, 0x60);
            let count = m.u32(at(c.esi, 0x18))?;
            cmp(c, c.edi, count);
            if c.edi < count {
                return destroy(c, m);
            }
            c.ebx = pop(c, m)?;
            free_array(c, m)
        }
        0x33_39bc => {
            m.set_u32(at(c.esi, 0x10), c.ebp)?;
            release(c, m)
        }
        _ => {
            m.set_u32(at(c.esi, 0x24), c.ebp)?;
            c.esi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            m.ret(c, 0)
        }
    }
}

fn update_local_talkers(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    let next = |c: &mut CpuAbi, m: &mut Guest| -> Out {
        c.eax = m.u32(at(c.esi, 8))?;
        c.ecx = m.u32(at(c.eax, c.edi.wrapping_mul(4)))?;
        m.call(c, 0x33_4e70, 0x33_39ea)
    };
    if pc == 0x33_39d2 {
        push(c, m, c.esi)?;
        push(c, m, c.edi)?;
        c.esi = c.ecx;
        c.edi = zero(c);
        c.eax = zero(c);
        let count = m.u32(at(c.esi, 0xc))?;
        cmp(c, count, c.edi);
        if count > c.edi {
            return next(c, m);
        }
    } else {
        test(c, c.eax);
        if (c.eax as i32) >= 0 {
            c.edi = inc(c, c.edi);
            let count = m.u32(at(c.esi, 0xc))?;
            cmp(c, c.edi, count);
            if c.edi < count {
                return next(c, m);
            }
        }
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

/// Copy each talker's 0x140-byte level block to its previous one.
fn snapshot_levels(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    c.eax = c.ecx;
    c.edx = zero(c);
    let count = m.u32(at(c.eax, 0x14))?;
    cmp(c, count, c.edx);
    if count != 0 {
        push(c, m, c.esi)?;
        push(c, m, c.edi)?;
        loop {
            c.ecx = m.u32(at(c.eax, 0x20))?;
            c.ecx = m.u32(at(c.ecx, c.edx.wrapping_mul(4)))?;
            c.esi = m.u32(at(c.ecx, 0x24))?;
            push(c, m, 0x50)?;
            c.edi = at(c.esi, 0x140);
            c.ecx = pop(c, m)?;
            c.edx = inc(c, c.edx);
            rep_movs(c, m, 4)?;
            let count = m.u32(at(c.eax, 0x14))?;
            cmp(c, c.edx, count);
            if c.edx >= count {
                break;
            }
        }
        c.edi = pop(c, m)?;
        c.esi = pop(c, m)?;
    }
    m.ret(c, 0)
}

/// Restart every talker's stream if any one has stalled.
fn refresh_streams(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    let record = |c: &mut CpuAbi, m: &mut Guest| -> Result<(), GuestFault> {
        c.eax = m.u32(at(c.esi, 0x20))?;
        c.eax = m.u32(at(c.eax, c.edi.wrapping_mul(4)))?;
        Ok(())
    };
    let probe = |c: &mut CpuAbi, m: &mut Guest| -> Out {
        record(c, m)?;
        c.ecx = m.u32(at(c.eax, 0x10))?;
        m.call(c, 0x33_6525, 0x33_3a44)
    };
    let restart = |c: &mut CpuAbi, m: &mut Guest| -> Out {
        c.eax = m.u32(at(c.esi, 0x20))?;
        c.ecx = m.u32(at(c.eax, c.edi.wrapping_mul(4)))?;
        m.call(c, 0x33_58a5, 0x33_3a62)
    };
    let more = |c: &mut CpuAbi, m: &mut Guest| -> Result<bool, GuestFault> {
        c.edi = inc(c, c.edi);
        let count = m.u32(at(c.esi, 0x14))?;
        cmp(c, c.edi, count);
        Ok(c.edi < count)
    };
    let done = |c: &mut CpuAbi, m: &mut Guest| -> Out {
        c.esi = pop(c, m)?;
        c.eax = c.ebx;
        c.ebx = pop(c, m)?;
        m.ret(c, 0)
    };
    let done_all = |c: &mut CpuAbi, m: &mut Guest| -> Out {
        c.edi = pop(c, m)?;
        done(c, m)
    };
    match pc {
        0x33_3a1f => {
            push(c, m, c.ebx)?;
            push(c, m, c.esi)?;
            c.esi = c.ecx;
            c.eax = m.u32(at(c.esi, 0x14))?;
            test(c, c.eax);
            c.ebx = E_FAIL;
            if c.eax == 0 {
                return done(c, m);
            }
            push(c, m, c.edi)?;
            c.edi = zero(c);
            test(c, c.eax);
            probe(c, m)
        }
        0x33_3a44 => {
            test(c, c.eax);
            if c.eax == 0 {
                if more(c, m)? {
                    return probe(c, m);
                }
                return done_all(c, m);
            }
            c.edi = zero(c);
            let count = m.u32(at(c.esi, 0x14))?;
            cmp(c, count, c.edi);
            if count != 0 {
                return restart(c, m);
            }
            c.ebx = zero(c);
            done_all(c, m)
        }
        _ => {
            if more(c, m)? {
                return restart(c, m);
            }
            c.ebx = zero(c);
            done_all(c, m)
        }
    }
}

/// Find a talker by the id in the arguments and pass two more to `target`.
struct Forward {
    entry: u32,
    found: u32,
    called: u32,
    target: u32,
}

fn forward(c: &mut CpuAbi, m: &mut Guest, pc: u32, f: Forward) -> Out {
    if pc == f.entry {
        push(c, m, c.ebx)?;
        push(c, m, c.esi)?;
        push(c, m, c.edi)?;
        push_id(c, m, |c| at(c.esp, 0x1c))?;
        c.ebx = E_FAIL;
        return m.call(c, 0x33_365f, f.found);
    }
    if pc == f.found {
        test(c, c.eax);
        if c.eax != 0 {
            push_from(c, m, at(c.esp, 0x20))?;
            c.ecx = c.eax;
            push_from(c, m, at(c.esp, 0x20))?;
            return m.call(c, f.target, f.called);
        }
    } else {
        c.ebx = c.eax;
    }
    finish_query(c, m, 0x14)
}

/// `pop edi; pop esi; mov eax, ebx; pop ebx; ret n`.
fn finish_query(c: &mut CpuAbi, m: &mut Guest, cleanup: u32) -> Out {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.eax = c.ebx;
    c.ebx = pop(c, m)?;
    m.ret(c, cleanup)
}

fn submit_to_talker(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    let f = Forward {
        entry: 0x33_3a70,
        found: 0x33_3a89,
        called: 0x33_3a9c,
        target: 0x33_5838,
    };
    forward(c, m, pc, f)
}

fn receive_from_talker(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    let f = Forward {
        entry: 0x33_3b08,
        found: 0x33_3b21,
        called: 0x33_3b34,
        target: 0x33_5a93,
    };
    forward(c, m, pc, f)
}

fn talker_state(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x33_3ae3 {
        push(c, m, c.ebx)?;
        push(c, m, c.esi)?;
        push(c, m, c.edi)?;
        push_id(c, m, |c| at(c.esp, 0x1c))?;
        c.ebx = zero(c);
        return m.call(c, 0x33_365f, 0x33_3af9);
    }
    test(c, c.eax);
    if c.eax != 0 {
        c.ebx = m.u32(at(c.eax, 0x4c))?;
    }
    finish_query(c, m, 0xc)
}

fn set_talker_volume(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x33_3b3e => {
            push(c, m, c.ebx)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            push_id(c, m, |c| at(c.esp, 0x1c))?;
            c.ebx = E_FAIL;
            return m.call(c, 0x33_365f, 0x33_3b57);
        }
        0x33_3b57 => {
            test(c, c.eax);
            if c.eax != 0 {
                push_from(c, m, at(c.esp, 0x1c))?;
                c.eax = m.u32(at(c.eax, 0x18))?;
                push(c, m, c.eax)?;
                return m.call(c, 0x37_b81d, 0x33_3b68);
            }
        }
        _ => c.ebx = c.eax,
    }
    finish_query(c, m, 0x10)
}

/// Apply queued joins and leaves, at most one unless forced or a join is
/// near the front, and rearm the timer while any remain.
fn drain_events(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    let irql = |c: &CpuAbi| c.ebp.wrapping_sub(1);
    let pending = |c: &CpuAbi| at(c.esi, 0xfc);
    let event = |c: &CpuAbi, offset: u32| at(c.esi, c.eax.wrapping_mul(8).wrapping_add(offset));
    let end = |c: &mut CpuAbi, m: &mut Guest| -> Out {
        c.esi = pop(c, m)?;
        leave(c, m)?;
        m.ret(c, 4)
    };
    let apply = |c: &mut CpuAbi, m: &mut Guest| -> Result<Option<TransferAbi>, GuestFault> {
        let count = m.u32(pending(c))?;
        let count = dec(c, count);
        m.set_u32(pending(c), count)?;
        c.eax = m.u32(pending(c))?;
        c.ecx = m.u32(event(c, 0x6c))?;
        c.ecx = dec(c, c.ecx);
        if c.ecx == 0 {
            c.ecx = m.u32(event(c, 0x70))?;
            return m.call(c, 0x33_4eaf, 0x33_3bfa).map(Some);
        }
        c.ecx = dec(c, c.ecx);
        if c.ecx == 0 {
            c.ecx = m.u32(event(c, 0x70))?;
            return m.call(c, 0x33_58cb, 0x33_3bef).map(Some);
        }
        Ok(None)
    };
    // Clear the applied slot; true while the budget in EBX lasts.
    let clear = |c: &mut CpuAbi, m: &mut Guest| -> Result<bool, GuestFault> {
        c.ecx = m.u32(pending(c))?;
        c.eax = zero(c);
        c.ebx = dec(c, c.ebx);
        c.edi = at(c.esi, c.ecx.wrapping_mul(8).wrapping_add(0x6c));
        stos(c, m)?;
        stos(c, m)?;
        Ok(c.ebx != 0)
    };
    let rearm = |c: &mut CpuAbi, m: &mut Guest| -> Out {
        let count = m.u32(pending(c))?;
        cmp(c, count, 0);
        c.edi = pop(c, m)?;
        if count != 0 {
            c.edx = at(c.esi, 0x50);
            push(c, m, c.edx)?;
            c.ecx = logic(c, u32::MAX);
            push(c, m, c.ecx)?;
            c.eax = 0xffff_d8f0;
            push(c, m, c.eax)?;
            c.esi = add(c, c.esi, 0x28);
            push(c, m, c.esi)?;
            return call_through(c, m, SET_TIMER, 0x33_3c2e);
        }
        c.ecx = low(c.ecx, m.u8(irql(c))?);
        call_through(c, m, LOWER_IRQL, 0x33_3c37)
    };
    match pc {
        0x33_3b72 => {
            enter(c, m)?;
            push(c, m, c.ecx)?;
            push(c, m, c.esi)?;
            c.esi = c.ecx;
            let count = m.u32(pending(c))?;
            cmp(c, count, 0);
            if count == 0 {
                return end(c, m);
            }
            push(c, m, c.edi)?;
            call_through(c, m, RAISE_IRQL, 0x33_3b8d)
        }
        0x33_3b8d => {
            c.edx = zero(c);
            let forced = m.u32(at(c.ebp, 8))?;
            cmp(c, forced, c.edx);
            m.set_u8(irql(c), c.eax as u8)?;
            c.eax = m.u32(pending(c))?;
            if forced != 0 {
                c.edx = c.eax;
            } else {
                cmp(c, c.eax, 2);
                if c.eax >= 2 {
                    push(c, m, 2)?;
                    c.edi = zero(c);
                    c.edx = pop(c, m)?;
                    c.edi = inc(c, c.edi);
                    c.ecx = event(c, 0x64);
                    loop {
                        let kind = m.u32(c.ecx)?;
                        cmp(c, kind, 1);
                        if kind == 1 {
                            c.edx = zero(c);
                            c.edx = inc(c, c.edx);
                            break;
                        }
                        c.edi = inc(c, c.edi);
                        c.ecx = sub(c, c.ecx, 8);
                        cmp(c, c.edi, 2);
                        if c.edi > 2 {
                            break;
                        }
                    }
                }
            }
            cmp(c, c.edx, c.eax);
            if c.edx >= c.eax {
                c.edx = c.eax;
            }
            test(c, c.edx);
            if c.edx != 0 {
                push(c, m, c.ebx)?;
                c.ebx = c.edx;
                loop {
                    if let Some(call) = apply(c, m)? {
                        return Ok(call);
                    }
                    if !clear(c, m)? {
                        break;
                    }
                }
                c.ebx = pop(c, m)?;
            }
            rearm(c, m)
        }
        0x33_3bef | 0x33_3bfa => {
            let mut more = clear(c, m)?;
            while more {
                if let Some(call) = apply(c, m)? {
                    return Ok(call);
                }
                more = clear(c, m)?;
            }
            c.ebx = pop(c, m)?;
            rearm(c, m)
        }
        0x33_3c2e => {
            c.ecx = low(c.ecx, m.u8(irql(c))?);
            call_through(c, m, LOWER_IRQL, 0x33_3c37)
        }
        _ => end(c, m),
    }
}

/// Apply `target(id)` to every talker.
fn each_talker(c: &mut CpuAbi, m: &mut Guest, pc: u32, entry: u32, target: u32, resume: u32) -> Out {
    let next = |c: &mut CpuAbi, m: &mut Guest| -> Out {
        c.eax = arg(c, m, 0xc)?;
        push_from(c, m, c.eax)?;
        c.eax = m.u32(at(c.esi, 0x20))?;
        c.ecx = m.u32(at(c.eax, c.edi.wrapping_mul(4)))?;
        m.call(c, target, resume)
    };
    if pc == entry {
        push(c, m, c.esi)?;
        push(c, m, c.edi)?;
        c.esi = c.ecx;
        c.edi = zero(c);
        let count = m.u32(at(c.esi, 0x14))?;
        cmp(c, count, c.edi);
        if count > c.edi {
            return next(c, m);
        }
    } else {
        c.edi = inc(c, c.edi);
        let count = m.u32(at(c.esi, 0x14))?;
        cmp(c, c.edi, count);
        if c.edi < count {
            return next(c, m);
        }
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    m.ret(c, 4)
}

fn add_to_talkers(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    each_talker(c, m, pc, 0x33_3d31, 0x33_5b34, 0x33_3d4d)
}

fn remove_from_talkers(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    each_talker(c, m, pc, 0x33_3d58, 0x33_5b9e, 0x33_3d74)
}

fn remove_listener(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x33_3d8f => {
            push(c, m, c.esi)?;
            push_from(c, m, at(c.esp, 8))?;
            c.esi = c.ecx;
            m.call(c, 0x33_3139, 0x33_3d9b)
        }
        0x33_3d9b => {
            push_from(c, m, at(c.esp, 8))?;
            c.ecx = c.esi;
            m.call(c, 0x33_3d58, 0x33_3da6)
        }
        _ => {
            c.esi = pop(c, m)?;
            m.ret(c, 4)
        }
    }
}

fn add_listener(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x33_3daa => {
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.edi = arg(c, m, 0xc)?;
            push(c, m, c.edi)?;
            c.esi = c.ecx;
            m.call(c, 0x33_3c3c, 0x33_3db8)
        }
        0x33_3db8 => {
            push(c, m, c.edi)?;
            m.call(c, 0x33_3d31, 0x33_3dbe)
        }
        0x33_3dbe => {
            push(c, m, c.edi)?;
            c.ecx = c.esi;
            m.call(c, 0x33_3171, 0x33_3dc6)
        }
        _ => {
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            m.ret(c, 4)
        }
    }
}

/// One voice frame, then rearm the timer for half the pending weight.
fn tick(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    let on_this = |c: &mut CpuAbi, m: &mut Guest, target: u32, resume: u32| -> Out {
        c.ecx = c.esi;
        m.call(c, target, resume)
    };
    match pc {
        0x33_3dcb => {
            push(c, m, c.esi)?;
            push(c, m, 1)?;
            c.esi = c.ecx;
            m.call(c, 0x33_3b72, 0x33_3dd5)
        }
        0x33_3dd5 => {
            let cleared = zero(c);
            m.set_u32(at(c.esi, 0x100), cleared)?;
            on_this(c, m, 0x33_39f7, 0x33_3de3)
        }
        0x33_3de3 => on_this(c, m, 0x33_39d2, 0x33_3dea),
        0x33_3dea => {
            test(c, c.eax);
            if (c.eax as i32) >= 0 {
                on_this(c, m, 0x33_355f, 0x33_3df5)
            } else {
                on_this(c, m, 0x33_3a1f, 0x33_3dfc)
            }
        }
        0x33_3df5 => on_this(c, m, 0x33_3a1f, 0x33_3dfc),
        0x33_3dfc => {
            test(c, c.eax);
            if (c.eax as i32) >= 0 {
                on_this(c, m, 0x33_35e0, 0x33_3e07)
            } else {
                rearm_tick(c, m)
            }
        }
        0x33_3e07 => rearm_tick(c, m),
        _ => {
            c.esi = pop(c, m)?;
            m.ret(c, 0)
        }
    }
}

fn rearm_tick(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.eax = m.u32(at(c.esi, 0x100))?;
    // Halve, rounding up: `shr`, then `inc` when the bit shifted out was set.
    let odd = c.eax & 1 != 0;
    c.eax = shr(c, c.eax, 1);
    if odd {
        c.eax = inc(c, c.eax);
    }
    push(c, m, 0x13)?;
    c.ecx = pop(c, m)?;
    c.ecx = sub(c, c.ecx, c.eax);
    c.ecx = imul(c, c.ecx, 0x2710);
    m.set_u32(at(c.esi, 0x100), c.eax)?;
    // `xor eax; neg ecx; adc eax, eax`, then `neg eax` after the first push:
    // the negative delay and its sign extension.
    let carry = u32::from(c.ecx != 0);
    sub_flags(c, 0, c.ecx, 32);
    c.ecx = c.ecx.wrapping_neg();
    add_flags(c, 0, carry);
    c.eax = carry;
    c.edx = at(c.esi, 0x50);
    push(c, m, c.edx)?;
    sub_flags(c, 0, c.eax, 32);
    c.eax = c.eax.wrapping_neg();
    push(c, m, c.eax)?;
    push(c, m, c.ecx)?;
    c.esi = add(c, c.esi, 0x28);
    push(c, m, c.esi)?;
    call_through(c, m, SET_TIMER, 0x33_3e41)
}

fn remove_talker(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    let irql = |c: &CpuAbi| c.ebp.wrapping_sub(1);
    let unlock = |c: &mut CpuAbi, m: &mut Guest| -> Out {
        c.ecx = low(c.ecx, m.u8(irql(c))?);
        call_through(c, m, LOWER_IRQL, 0x33_3f34)
    };
    // Close the gap at EDI, then drop the last slot.
    let close = |c: &mut CpuAbi, m: &mut Guest| -> Result<(), GuestFault> {
        loop {
            c.eax = m.u32(at(c.ebx, 0x14))?;
            c.eax = dec(c, c.eax);
            cmp(c, c.edi, c.eax);
            if c.edi >= c.eax {
                break;
            }
            c.eax = m.u32(at(c.ebx, 0x20))?;
            c.eax = at(c.eax, c.edi.wrapping_mul(4));
            c.ecx = m.u32(at(c.eax, 4))?;
            m.set_u32(c.eax, c.ecx)?;
            c.edi = inc(c, c.edi);
        }
        c.eax = m.u32(at(c.ebx, 0x14))?;
        c.ecx = m.u32(at(c.ebx, 0x20))?;
        let cleared = zero(c);
        m.set_u32(at(c.ecx, c.eax.wrapping_mul(4).wrapping_sub(4)), cleared)?;
        let count = m.u32(at(c.ebx, 0x14))?;
        let count = dec(c, count);
        m.set_u32(at(c.ebx, 0x14), count)
    };
    let volume = |c: &mut CpuAbi, m: &mut Guest| -> Out {
        c.ecx = m.u32(SETTINGS)?;
        push(c, m, c.edi)?;
        m.call(c, 0x33_2706, 0x33_3f58)
    };
    let done = |c: &mut CpuAbi, m: &mut Guest| -> Out {
        c.edi = pop(c, m)?;
        c.esi = pop(c, m)?;
        c.ebx = pop(c, m)?;
        leave(c, m)?;
        m.ret(c, 0xc)
    };
    match pc {
        0x33_3eae => {
            enter(c, m)?;
            c.esp = sub(c, c.esp, 0x28);
            let cleared = zero(c);
            m.set_u32(c.ebp.wrapping_sub(8), cleared)?;
            push(c, m, c.ebx)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.ebx = c.ecx;
            call_through(c, m, RAISE_IRQL, 0x33_3ec3)
        }
        0x33_3ec3 => {
            c.esp = sub(c, c.esp, 0xc);
            c.edi = c.esp;
            c.esi = at(c.ebp, 8);
            movs(c, m, 4)?;
            movs(c, m, 4)?;
            c.ecx = c.ebx;
            m.set_u8(irql(c), c.eax as u8)?;
            movs(c, m, 4)?;
            m.call(c, 0x33_36a2, 0x33_3ed8)
        }
        0x33_3ed8 => {
            c.edi = c.eax;
            let limit = m.u32(at(c.ebx, 0x18))?;
            cmp(c, c.edi, limit);
            if c.edi >= limit {
                c.esi = m.u32(c.ebp.wrapping_sub(8))?;
                return unlock(c, m);
            }
            c.eax = m.u32(at(c.ebx, 0x20))?;
            c.esi = m.u32(at(c.eax, c.edi.wrapping_mul(4)))?;
            push(c, m, c.esi)?;
            c.ecx = c.ebx;
            m.call(c, 0x33_3cb7, 0x33_3eed)
        }
        0x33_3eed => {
            push(c, m, 1)?;
            push(c, m, 0)?;
            push(c, m, 0)?;
            push_from(c, m, at(c.esi, 0x18))?;
            m.call(c, 0x37_b827, 0x33_3efb)
        }
        0x33_3efb => {
            c.ecx = c.esi;
            m.call(c, 0x33_56e8, 0x33_3f02)
        }
        0x33_3f02 => {
            close(c, m)?;
            unlock(c, m)
        }
        0x33_3f34 => {
            test(c, c.esi);
            if c.esi == 0 {
                c.eax = E_FAIL;
                return done(c, m);
            }
            c.eax = zero(c);
            c.edi = at(c.ebp, 0x10);
            stos(c, m)?;
            push(c, m, 4)?;
            c.ebx = pop(c, m)?;
            c.eax = c.ebp.wrapping_sub(0x28);
            m.set_u32(at(c.ebp, 0xc), c.ebx)?;
            m.set_u32(at(c.ebp, 0x10), c.eax)?;
            c.edi = zero(c);
            volume(c, m)
        }
        0x33_3f58 => {
            c.eax = m.u32(at(c.eax, 8))?;
            c.eax = m.u32(at(c.eax, 0x14))?;
            c.eax = sub(c, c.eax, 0x1400);
            c.eax = shr(c, c.eax, 5);
            let slot = c.ebp.wrapping_add(c.edi.wrapping_mul(8)).wrapping_sub(0x28);
            m.set_u32(slot, c.eax)?;
            m.set_u32(at(slot, 4), 0xffff_d8f0)?;
            c.edi = inc(c, c.edi);
            cmp(c, c.edi, c.ebx);
            if c.edi < c.ebx {
                return volume(c, m);
            }
            c.eax = at(c.ebp, 0xc);
            push(c, m, c.eax)?;
            push_from(c, m, at(c.esi, 0x18))?;
            m.call(c, 0x37_c70a, 0x33_3f83)
        }
        _ => {
            c.eax = zero(c);
            done(c, m)
        }
    }
}

fn timer_callback(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc != 0x33_3f93 {
        return m.ret(c, 0x10);
    }
    c.ecx = arg(c, m, 8)?;
    push(c, m, 0)?;
    m.call(c, 0x33_3b72, 0x33_3f9e)
}

/// Set up the timer, the talker records and their list.
fn initialize(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    let done = |c: &mut CpuAbi, m: &mut Guest| -> Out {
        c.edi = pop(c, m)?;
        c.esi = pop(c, m)?;
        c.ebp = pop(c, m)?;
        c.eax = c.ebx;
        c.ebx = pop(c, m)?;
        m.ret(c, 0)
    };
    // `this->vtbl[2]()` releases what was built.
    let fail = |c: &mut CpuAbi, m: &mut Guest| -> Out {
        c.eax = m.u32(c.esi)?;
        c.ecx = c.esi;
        call_through(c, m, at(c.eax, 8), 0x33_400e)
    };
    let out_of_memory = |c: &mut CpuAbi, m: &mut Guest| -> Out {
        c.ebx = E_OUTOFMEMORY;
        fail(c, m)
    };
    let list = |c: &mut CpuAbi, m: &mut Guest| -> Out {
        cmp(c, c.ebx, c.ebp);
        m.set_u32(at(c.esi, 0x10), c.ebx)?;
        if c.ebx == c.ebp {
            return out_of_memory(c, m);
        }
        c.eax = m.u32(at(c.esi, 0x18))?;
        push(c, m, 0x23)?;
        c.eax = shl(c, c.eax, 2);
        push(c, m, c.eax)?;
        m.call(c, 0x33_463f, 0x33_4059)
    };
    match pc {
        0x33_3fa1 => {
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.esi = c.ecx;
            c.ebp = zero(c);
            push(c, m, c.ebp)?;
            c.eax = at(c.esi, 0x28);
            push(c, m, c.eax)?;
            call_through(c, m, INIT_TIMER, 0x33_3fb4)
        }
        0x33_3fb4 => {
            push(c, m, c.esi)?;
            push(c, m, 0x33_3f93)?;
            c.eax = at(c.esi, 0x50);
            push(c, m, c.eax)?;
            call_through(c, m, INIT_DPC, 0x33_3fc4)
        }
        0x33_3fc4 => {
            c.ecx = c.esi;
            m.call(c, 0x33_31cc, 0x33_3fcb)
        }
        0x33_3fcb => {
            c.ebx = c.eax;
            cmp(c, c.ebx, c.ebp);
            if (c.ebx as i32) < c.ebp as i32 {
                return fail(c, m);
            }
            for offset in [0x10, 0x14, 0xfc, 0x100] {
                m.set_u32(at(c.esi, offset), c.ebp)?;
            }
            c.eax = m.u32(SETTINGS)?;
            c.eax = m.u32(at(c.eax, 4))?;
            push(c, m, 0x10)?;
            c.ecx = pop(c, m)?;
            cmp(c, c.eax, c.ecx);
            m.set_u32(at(c.esi, 0x18), c.eax)?;
            m.set_u32(at(c.esi, 0x1c), c.eax)?;
            if c.eax > c.ecx {
                m.set_u32(at(c.esi, 0x1c), c.ecx)?;
            }
            c.edi = m.u32(at(c.esi, 0x18))?;
            cmp(c, c.edi, c.ebp);
            if c.edi == c.ebp {
                c.ebx = E_FAIL;
                return fail(c, m);
            }
            c.eax = c.edi.wrapping_mul(3);
            c.eax = shl(c, c.eax, 5);
            push(c, m, 0x801c)?;
            c.eax = add(c, c.eax, 4);
            push(c, m, c.eax)?;
            m.call(c, 0x33_463f, 0x33_4029)
        }
        0x33_4029 => {
            cmp(c, c.eax, c.ebp);
            if c.eax == c.ebp {
                c.ebx = zero(c);
                return list(c, m);
            }
            push(c, m, 0x33_327c)?;
            push(c, m, c.edi)?;
            c.ebx = at(c.eax, 4);
            push(c, m, 0x60)?;
            push(c, m, c.ebx)?;
            m.set_u32(c.eax, c.edi)?;
            m.call(c, 0x02_0670, 0x33_4040)
        }
        0x33_4040 => list(c, m),
        0x33_4059 => {
            cmp(c, c.eax, c.ebp);
            m.set_u32(at(c.esi, 0x20), c.eax)?;
            if c.eax == c.ebp {
                return out_of_memory(c, m);
            }
            c.eax = zero(c);
            let count = m.u32(at(c.esi, 0x18))?;
            cmp(c, count, c.ebp);
            if count > c.ebp {
                loop {
                    c.ecx = m.u32(at(c.esi, 0x20))?;
                    m.set_u32(at(c.ecx, c.eax.wrapping_mul(4)), c.ebp)?;
                    c.eax = inc(c, c.eax);
                    let count = m.u32(at(c.esi, 0x18))?;
                    cmp(c, c.eax, count);
                    if c.eax >= count {
                        break;
                    }
                }
            }
            c.ecx = c.esi;
            m.set_u32(CAPTURE_UP, 1)?;
            m.call(c, 0x33_3890, 0x33_408b)
        }
        0x33_408b => {
            c.ebx = c.eax;
            cmp(c, c.ebx, c.ebp);
            if (c.ebx as i32) < c.ebp as i32 {
                return fail(c, m);
            }
            push(c, m, 0x24)?;
            c.ecx = pop(c, m)?;
            c.eax = zero(c);
            c.edi = at(c.esi, 0x6c);
            rep_stos(c, m)?;
            done(c, m)
        }
        _ => done(c, m),
    }
}

// The per-player voice packet queues.

/// Append a packet to the queue at `[esp+4]`; EBX points at its recipient mask.
fn add_packet(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x5_5b40 {
        push(c, m, c.ebp)?;
        c.ebp = arg(c, m, 8)?;
        let live = m.u8(c.ebp)?;
        cmp8(c, live, 0);
        if live == 0 {
            c.ebp = pop(c, m)?;
            return m.ret(c, 0x10);
        }
        push(c, m, c.esi)?;
        push(c, m, c.edi)?;
        return m.call(c, 0x5_4a20, 0x5_5b56);
    }
    let count = at(c.ebp, 4);
    c.eax = m.u32(count)?;
    c.eax = inc(c, c.eax);
    cmp(c, c.eax, 0x10);
    if c.eax as i32 >= 0x10 {
        c.eax = zero(c);
        m.set_u32(count, c.eax)?;
        m.set_u16(at(c.ebp, 8), c.eax as u16)?;
        for (size, offset) in [(0x48, 0x10), (0x10, 0x130)] {
            c.ecx = size;
            c.edi = at(c.ebp, offset);
            rep_stos(c, m)?;
        }
    }
    c.eax = m.u32(count)?;
    c.edx = low16(c.edx, m.u16(c.ebx)?);
    c.ecx = c.eax.wrapping_mul(9);
    c.edi = at(c.ebp, c.ecx.wrapping_mul(2).wrapping_add(0x10));
    m.set_u16(at(c.edi, 6), c.edx as u16)?;
    c.eax = 2;
    c.edx = at(c.ebp, 0x134);
    loop {
        // Count the packet against each of the sixteen recipients.
        for bit in 0..4_u32 {
            c.ecx = c.eax.wrapping_add(bit).wrapping_sub(2);
            c.esi = 1;
            c.esi = shl(c, c.esi, c.ecx);
            c.ecx = u32::from(m.u16(c.ebx)?);
            test(c, c.ecx & c.esi);
            if c.ecx & c.esi != 0 {
                let slot = at(c.edx, (bit * 4).wrapping_sub(4));
                let waiting = m.u32(slot)?;
                let waiting = inc(c, waiting);
                m.set_u32(slot, waiting)?;
            }
        }
        c.eax = add(c, c.eax, 4);
        c.ecx = c.eax.wrapping_sub(2);
        c.edx = add(c, c.edx, 0x10);
        cmp(c, c.ecx, 0x10);
        if c.ecx as i32 >= 0x10 {
            break;
        }
    }
    c.edx = m.u32(c.ebx)?;
    c.eax = arg(c, m, 0x1c)?;
    c.esi = arg(c, m, 0x14)?;
    m.set_u32(c.edi, c.edx)?;
    c.ecx = low(c.ecx, m.u8(c.eax)?);
    m.set_u8(at(c.edi, 4), c.ecx as u8)?;
    c.ecx = arg(c, m, 0x18)?;
    c.edx = c.ecx;
    c.ecx = shr(c, c.ecx, 2);
    c.edi = add(c, c.edi, 8);
    rep_movs(c, m, 4)?;
    c.ecx = c.edx;
    c.ecx = logic(c, c.ecx & 3);
    rep_movs(c, m, 1)?;
    c.eax = low16(c.eax, m.u16(c.ebx)?);
    let mask = m.u16(at(c.ebp, 8))? | c.eax as u16;
    test16(c, mask);
    m.set_u16(at(c.ebp, 8), mask)?;
    c.eax = m.u32(count)?;
    c.eax = inc(c, c.eax);
    c.edi = pop(c, m)?;
    m.set_u32(count, c.eax)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    m.ret(c, 0x10)
}

/// `0x55c40(eax = listener, esi = queue, edx = out; base, room, targeted)`:
/// frame the queue's packets for one listener, returning the bytes used.
fn encode_player_stream(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x5_5c40 {
        c.ecx = low(c.ecx, m.u8(c.esi)?);
        c.esp = sub(c, c.esp, 0x14);
        push(c, m, c.edi)?;
        c.edi = c.eax;
        c.eax = zero(c);
        test8(c, c.ecx as u8);
        if c.ecx as u8 == 0 {
            return leave_encode(c, m);
        }
        push(c, m, c.ebp)?;
        c.ecx = c.edi;
        c.ebp = 1;
        c.ebp = shl(c, c.ebp, c.ecx);
        c.ecx = u32::from(m.u16(at(c.esi, 8))?);
        let wanted = c.ebp & c.ecx != 0;
        c.ecx = low(c.ecx, u8::from(wanted));
        test8(c, u8::from(wanted));
        set_arg(c, m, 0x18, c.ebp)?;
        if !wanted {
            return refuse_encode(c, m);
        }
        test(c, c.edi);
        let clamped = if (c.edi as i32) < 0 {
            c.ecx = zero(c);
            true
        } else {
            cmp(c, c.edi, 0xf);
            if c.edi as i32 > 0xf {
                c.ecx = 0xf;
                true
            } else {
                false
            }
        };
        if clamped {
            cmp(c, c.ecx, c.edi);
            if c.ecx != c.edi {
                return refuse_encode(c, m);
            }
        }
        c.ecx = m.u32(at(c.esi, 4))?;
        push(c, m, c.ebx)?;
        c.ebx = 1;
        c.ebx = shl(c, c.ebx, c.ecx);
        set_arg(c, m, 0x10, 0)?;
        c.ebx = dec(c, c.ebx);
        set_arg(c, m, 0x14, c.ebx)?;
        let room = arg(c, m, 0x28)?;
        let room = sub(c, room, 2);
        set_arg(c, m, 0x28, room)?;
        c.ebx = zero(c);
        let targeted = m.u8(at(c.esp, 0x2c))?;
        cmp8(c, targeted, 0);
        c.ebx = u32::from(targeted != 0) * 2 + 0xb;
        let room = arg(c, m, 0x28)?;
        cmp(c, room, c.ebx);
        set_arg(c, m, 0x18, c.ebx)?;
        if (room as i32) < c.ebx as i32 {
            c.ebx = pop(c, m)?;
            c.ebp = pop(c, m)?;
            return leave_encode(c, m);
        }
        test(c, c.ecx);
        set_arg(c, m, 0xc, 0)?;
        if c.ecx as i32 > 0 {
            c.eax = at(c.esi, 0x16);
            encode_packets(c, m)?;
        }
        c.ecx = arg(c, m, 0x10)?;
        c.eax = arg(c, m, 0x24)?;
        c.edi = c.ecx;
        c.edi = imul(c, c.edi, c.ebx);
        m.set_u8(at(c.eax, 1), c.ecx as u8)?;
        c.edx = low(c.edx, m.u8(at(c.esi, 0xc))?);
        m.set_u8(c.eax, c.edx as u8)?;
        c.ecx = m.u32(at(c.esi, 4))?;
        c.eax = arg(c, m, 0x14)?;
        c.edx = 1;
        c.edx = shl(c, c.edx, c.ecx);
        c.edi = add(c, c.edi, 2);
        c.ecx = u32::from(c.eax as u16);
        c.edx = dec(c, c.edx);
        cmp(c, c.ecx, c.edx);
        if c.ecx != c.edx {
            push(c, m, c.eax)?;
            c.eax = c.esi;
            return m.call(c, 0x5_6000, 0x5_5dd4);
        }
    }
    c.ecx = m.u32(at(c.esi, 4))?;
    c.eax = zero(c);
    test(c, c.ecx);
    m.set_u16(at(c.esi, 8), c.eax as u16)?;
    if c.ecx as i32 > 0 {
        c.ecx = at(c.esi, 0x16);
        loop {
            c.edx = low16(c.edx, m.u16(c.ecx)?);
            let mask = m.u16(at(c.esi, 8))? | c.edx as u16;
            test16(c, mask);
            m.set_u16(at(c.esi, 8), mask)?;
            c.edx = m.u32(at(c.esi, 4))?;
            c.eax = inc(c, c.eax);
            c.ecx = add(c, c.ecx, 0x12);
            cmp(c, c.eax, c.edx);
            if c.eax as i32 >= c.edx as i32 {
                break;
            }
        }
    }
    c.eax = c.edi;
    c.ebx = pop(c, m)?;
    c.ebp = pop(c, m)?;
    leave_encode(c, m)
}

fn refuse_encode(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.ebp = pop(c, m)?;
    c.eax = logic(c, u32::MAX);
    leave_encode(c, m)
}

fn leave_encode(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.edi = pop(c, m)?;
    c.esp = add(c, c.esp, 0x14);
    m.ret(c, 0xc)
}

/// The packet loop of `0x55c40`, at `0x55ce0`.
fn encode_packets(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    loop {
        c.ecx = u32::from(m.u16(c.eax)?);
        test(c, c.ebp & c.ecx);
        if c.ebp & c.ecx != 0 {
            let room = arg(c, m, 0x28)?;
            cmp(c, room, c.ebx);
            if (room as i32) < c.ebx as i32 {
                return Ok(());
            }
            c.ecx = low(c.ecx, m.u8(at(c.esp, 0x2c))?);
            let targeted = c.ecx as u8 != 0;
            test8(c, c.ecx as u8);
            c.ecx = low(c.ecx, m.u8(c.eax.wrapping_sub(2))?);
            m.set_u8(c.edx, c.ecx as u8)?;
            if targeted {
                c.ecx = low16(c.ecx, m.u16(c.eax.wrapping_sub(4))?);
                test16(c, c.ecx as u16);
                m.set_u16(at(c.edx, 1), c.ecx as u16)?;
                if c.ecx as u16 == 0 {
                    c.ebx = 1;
                    c.ecx = c.edi;
                    c.ebx = shl(c, c.ebx, c.ecx);
                    m.set_u16(at(c.edx, 1), c.ebx as u16)?;
                }
                c.edx = add(c, c.edx, 3);
            } else {
                c.edx = inc(c, c.edx);
            }
            c.ecx = at(c.eax, 2);
            c.ebp = m.u32(c.ecx)?;
            c.ebx = c.edx;
            m.set_u32(c.ebx, c.ebp)?;
            c.ebp = m.u32(at(c.ecx, 4))?;
            m.set_u32(at(c.ebx, 4), c.ebp)?;
            c.ecx = low16(c.ecx, m.u16(at(c.ecx, 8))?);
            m.set_u16(at(c.ebx, 8), c.ecx as u16)?;
            c.ebx = 1;
            c.ecx = c.edi;
            c.ebx = shl(c, c.ebx, c.ecx);
            c.edx = add(c, c.edx, 0xa);
            c.ebx = !c.ebx;
            let left = m.u16(c.eax)? & c.ebx as u16;
            test16(c, left);
            m.set_u16(c.eax, left)?;
            let waiting = at(c.esi, c.edi.wrapping_mul(4).wrapping_add(0x130));
            let count = m.u32(waiting)?;
            let count = dec(c, count);
            m.set_u32(waiting, count)?;
            let left = m.u16(c.eax)?;
            sub_flags(c, left.into(), 0, 16);
            if left == 0 {
                c.ecx = arg(c, m, 0xc)?;
                c.ebx = 1;
                c.ebx = shl(c, c.ebx, c.ecx);
                c.ecx = arg(c, m, 0x14)?;
                c.ebx = !c.ebx;
                c.ecx = logic(c, c.ecx & c.ebx);
                set_arg(c, m, 0x14, c.ecx)?;
            }
            c.ebx = arg(c, m, 0x10)?;
            c.ecx = arg(c, m, 0x28)?;
            c.ebp = arg(c, m, 0x1c)?;
            c.ebx = inc(c, c.ebx);
            set_arg(c, m, 0x10, c.ebx)?;
            c.ebx = arg(c, m, 0x18)?;
            c.ecx = sub(c, c.ecx, c.ebx);
            set_arg(c, m, 0x28, c.ecx)?;
        }
        c.ecx = arg(c, m, 0xc)?;
        c.ecx = inc(c, c.ecx);
        c.eax = add(c, c.eax, 0x12);
        let count = m.u32(at(c.esi, 4))?;
        cmp(c, c.ecx, count);
        set_arg(c, m, 0xc, c.ecx)?;
        if c.ecx as i32 >= count as i32 {
            return Ok(());
        }
    }
}

/// `0x55e10(queue, stream, length, targeted)`: unframe one player's packets,
/// returning the bytes read or -1.
fn decode_player_stream(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x5_5e10 => return decode_header(c, m),
        0x5_5ea1 => {
            cmp(c, c.eax, u32::MAX);
            set_arg(c, m, 0x1c, c.eax)?;
            if c.eax == u32::MAX {
                return decode_failed(c, m);
            }
            let kind = m.u8(c.edi)?;
            cmp8(c, kind, 2);
            if kind >= 2 {
                return decode_failed(c, m);
            }
            c.ebx = low16(c.ebx, m.u16(at(c.edi, 1))?);
            test16(c, c.ebx as u16);
            if c.ebx as u16 == 0 {
                return decode_failed(c, m);
            }
            c.ecx = c.eax;
            c.edx = 1;
            c.edx = shl(c, c.edx, c.ecx);
            c.eax = u32::from(c.ebx as u16);
            test(c, c.eax & c.edx);
            if c.eax & c.edx != 0 {
                push_from(c, m, at(c.ebp, 0xc))?;
                c.ecx = m.u32(at(c.ebp, 0xc))?;
                return m.call(c, 0x5_3720, 0x5_5edd);
            }
            if let Some(call) = relay(c, m)? {
                return Ok(call);
            }
        }
        0x5_5edd => {
            test8(c, c.eax as u8);
            if c.eax as u8 != 0 {
                c.edx = u32::from(m.u8(c.edi)?);
                c.eax = m.u32(at(c.ebp, 0xc))?;
                return observe(c, m, [c.edx, c.eax], 0x5_5ef3);
            }
            if let Some(call) = drop_listener(c, m)? {
                return Ok(call);
            }
        }
        0x5_5ef3 => {
            c.esi = m.u32(at(c.ebp, 0xc))?;
            push(c, m, 0xa)?;
            c.ecx = at(c.edi, 3);
            push(c, m, c.ecx)?;
            return m.call(c, 0x5_3890, 0x5_5f01);
        }
        0x5_5f01 => {
            c.esi = arg(c, m, 0x14)?;
            if let Some(call) = drop_listener(c, m)? {
                return Ok(call);
            }
        }
        0x5_5f3c => {
            push(c, m, c.edi)?;
            push(c, m, 0xa)?;
            c.edx = at(c.edi, 3);
            push(c, m, c.edx)?;
            push(c, m, c.ebp)?;
            c.ebx = at(c.esp, 0x34);
            return m.call(c, 0x5_5b40, 0x5_5f4d);
        }
        0x5_5f7a => {
            test8(c, c.eax as u8);
            if c.eax as u8 != 0 {
                c.eax = u32::from(m.u8(c.edi)?);
                c.ecx = m.u32(at(c.ebp, 0xc))?;
                return observe(c, m, [c.eax, c.ecx], 0x5_5f90);
            }
        }
        0x5_5f90 => {
            c.esi = m.u32(at(c.ebp, 0xc))?;
            push(c, m, 0xa)?;
            c.edx = at(c.edi, 1);
            push(c, m, c.edx)?;
            return m.call(c, 0x5_3890, 0x5_5f9e);
        }
        0x5_5f9e => c.esi = arg(c, m, 0x14)?,
        _ => {}
    }
    // Every other path continues at `0x55fa2`.
    while advance_packet(c, m)? {
        if let Some(call) = decode_packet(c, m)? {
            return Ok(call);
        }
    }
    c.eax = arg(c, m, 0x10)?;
    decode_leave(c, m)
}

/// Check the count byte, set up the locals and start on the first packet.
fn decode_header(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.esp = sub(c, c.esp, 0x10);
    push(c, m, c.ebp)?;
    c.ebp = arg(c, m, 0x18)?;
    push(c, m, c.edi)?;
    c.edi = arg(c, m, 0x20)?;
    let count = m.u8(at(c.edi, 1))?;
    cmp8(c, count, 1);
    if count < 1 {
        c.ecx = 1;
    } else {
        cmp8(c, count, 0x10);
        c.ecx = if count > 0x10 { 0x10 } else { count.into() };
    }
    c.eax = count.into();
    cmp(c, c.ecx, c.eax);
    if c.ecx != c.eax {
        c.edi = pop(c, m)?;
        c.eax = logic(c, u32::MAX);
        c.ebp = pop(c, m)?;
        c.esp = add(c, c.esp, 0x10);
        return m.ret(c, 0x10);
    }
    c.edx = arg(c, m, 0x24)?;
    c.ecx = 2;
    c.edx = sub(c, c.edx, c.ecx);
    push(c, m, c.ebx)?;
    c.ebx = low(c.ebx, m.u8(at(c.esp, 0x2c))?);
    set_arg(c, m, 0x28, c.edx)?;
    c.edx = zero(c);
    c.edi = add(c, c.edi, 2);
    test8(c, c.ebx as u8);
    c.edx = u32::from(c.ebx as u8 != 0);
    test(c, c.eax);
    push(c, m, c.esi)?;
    set_arg(c, m, 0x10, c.ecx)?;
    set_arg(c, m, 0x18, 0)?;
    c.edx = c.edx * 2 + 0xb;
    c.esi = c.edx;
    set_arg(c, m, 0x14, c.esi)?;
    if c.eax as i32 <= 0 {
        c.esi = pop(c, m)?;
        c.ebx = pop(c, m)?;
        c.edi = pop(c, m)?;
        c.eax = c.ecx;
        c.ebp = pop(c, m)?;
        c.esp = add(c, c.esp, 0x10);
        return m.ret(c, 0x10);
    }
    if let Some(call) = decode_packet(c, m)? {
        return Ok(call);
    }
    while advance_packet(c, m)? {
        if let Some(call) = decode_packet(c, m)? {
            return Ok(call);
        }
    }
    c.eax = arg(c, m, 0x10)?;
    decode_leave(c, m)
}

fn decode_leave(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.edi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.esp = add(c, c.esp, 0x10);
    m.ret(c, 0x10)
}

fn decode_failed(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.edi = pop(c, m)?;
    c.eax = logic(c, u32::MAX);
    c.ebp = pop(c, m)?;
    c.esp = add(c, c.esp, 0x10);
    m.ret(c, 0x10)
}

/// The loop head at `0x55e86`. `None` when the packet needs no call.
fn decode_packet(c: &mut CpuAbi, m: &mut Guest) -> Result<Option<TransferAbi>, GuestFault> {
    let room = arg(c, m, 0x2c)?;
    cmp(c, room, c.esi);
    if (room as i32) < c.esi as i32 {
        return decode_failed(c, m).map(Some);
    }
    c.eax = low(c.eax, m.u8(at(c.esp, 0x30))?);
    test8(c, c.eax as u8);
    if c.eax as u8 != 0 {
        return m.call(c, 0x5_4a20, 0x5_5ea1).map(Some);
    }
    let kind = m.u8(c.edi)?;
    cmp8(c, kind, 2);
    if kind >= 2 {
        return decode_failed(c, m).map(Some);
    }
    let enabled = m.u8(ENABLED)?;
    c.ecx = low(c.ecx, enabled);
    test8(c, enabled);
    c.eax = m.u32(at(c.ebp, 0xc))?;
    if enabled != 0 {
        let started = m.u8(STARTED)?;
        c.ecx = low(c.ecx, started);
        test8(c, started);
        if started != 0 {
            push(c, m, c.eax)?;
            c.eax = 0x47_6fc8;
            return m.call(c, 0x5_5130, 0x5_5f7a).map(Some);
        }
    }
    Ok(None)
}

/// `0x55fa2`: count the packet; true while the player has more.
fn advance_packet(c: &mut CpuAbi, m: &mut Guest) -> Result<bool, GuestFault> {
    c.ecx = arg(c, m, 0x2c)?;
    c.eax = arg(c, m, 0x10)?;
    c.ecx = sub(c, c.ecx, c.esi);
    c.eax = add(c, c.eax, c.esi);
    set_arg(c, m, 0x2c, c.ecx)?;
    c.ecx = arg(c, m, 0x28)?;
    c.edx = u32::from(m.u8(at(c.ecx, 1))?);
    set_arg(c, m, 0x10, c.eax)?;
    c.eax = arg(c, m, 0x18)?;
    c.edi = add(c, c.edi, c.esi);
    c.eax = inc(c, c.eax);
    cmp(c, c.eax, c.edx);
    set_arg(c, m, 0x18, c.eax)?;
    Ok((c.eax as i32) < c.edx as i32)
}

/// `0x55f05`: take this listener out of the recipients, then relay.
fn drop_listener(c: &mut CpuAbi, m: &mut Guest) -> Result<Option<TransferAbi>, GuestFault> {
    c.ecx = arg(c, m, 0x1c)?;
    c.edx = 1;
    c.edx = shl(c, c.edx, c.ecx);
    c.edx = !c.edx;
    c.ebx = logic(c, c.ebx & c.edx);
    relay(c, m)
}

/// `0x55f14`: queue the packet for the recipients that remain.
fn relay(c: &mut CpuAbi, m: &mut Guest) -> Result<Option<TransferAbi>, GuestFault> {
    c.eax = zero(c);
    sub_flags(c, c.ebx, c.eax, 16);
    if c.ebx as u16 == 0 {
        return Ok(None);
    }
    m.set_u16(at(c.esp, 0x24), c.eax as u16)?;
    m.set_u16(at(c.esp, 0x26), c.eax as u16)?;
    c.eax = at(c.esp, 0x24);
    c.ecx = u32::from(c.ebx as u16);
    push(c, m, c.eax)?;
    push(c, m, c.ecx)?;
    push(c, m, 0x52_7104)?;
    m.call(c, 0x5_65c0, 0x5_5f3c).map(Some)
}

/// `0x56df0(observer, player, kind)`.
fn observe(c: &mut CpuAbi, m: &mut Guest, [kind, player]: [u32; 2], resume: u32) -> Out {
    push(c, m, kind)?;
    push(c, m, player)?;
    push(c, m, 0x52_7108)?;
    m.call(c, 0x5_6df0, resume)
}

/// `0x56000(eax = queue; mask)`: keep only the packets whose bit is set.
fn compact_queue(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    push(c, m, c.ecx)?;
    c.edx = m.u32(at(c.eax, 4))?;
    push(c, m, c.edi)?;
    c.edi = zero(c);
    c.ecx = zero(c);
    test(c, c.edx);
    set_arg(c, m, 4, c.edi)?;
    if c.edx as i32 > 0 {
        push(c, m, c.ebx)?;
        push(c, m, c.ebp)?;
        c.edx = at(c.eax, 0x10);
        push(c, m, c.esi)?;
        c.esi = c.edx;
        loop {
            c.ebx = u32::from(m.u16(at(c.esp, 0x18))?);
            c.ebp = 1;
            c.ebp = shl(c, c.ebp, c.ecx);
            test(c, c.ebx & c.ebp);
            if c.ebx & c.ebp != 0 {
                cmp(c, c.ecx, c.edi);
                if c.ecx != c.edi {
                    c.edi = c.esi;
                    c.ebx = c.edx;
                    for offset in [0, 4, 8, 0xc] {
                        c.ebp = m.u32(at(c.edi, offset))?;
                        m.set_u32(at(c.ebx, offset), c.ebp)?;
                    }
                    c.edi = low16(c.edi, m.u16(at(c.edi, 0x10))?);
                    m.set_u16(at(c.ebx, 0x10), c.edi as u16)?;
                    c.edi = arg(c, m, 0x10)?;
                }
                c.edi = inc(c, c.edi);
                set_arg(c, m, 0x10, c.edi)?;
                c.edx = add(c, c.edx, 0x12);
            }
            c.ebx = m.u32(at(c.eax, 4))?;
            c.ecx = inc(c, c.ecx);
            c.esi = add(c, c.esi, 0x12);
            cmp(c, c.ecx, c.ebx);
            if c.ecx as i32 >= c.ebx as i32 {
                break;
            }
        }
        c.esi = pop(c, m)?;
        c.ebp = pop(c, m)?;
        c.ebx = pop(c, m)?;
    }
    m.set_u32(at(c.eax, 4), c.edi)?;
    c.edi = pop(c, m)?;
    c.ecx = pop(c, m)?;
    m.ret(c, 4)
}

fn initialize_queues(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    c.edx = arg(c, m, 4)?;
    push(c, m, c.esi)?;
    c.esi = zero(c);
    push(c, m, c.edi)?;
    c.edx = add(c, c.edx, 8);
    loop {
        c.eax = zero(c);
        m.set_u32(at(c.edx, 8), c.esi)?;
        m.set_u8(c.edx.wrapping_sub(4), 1)?;
        m.set_u32(c.edx, 0)?;
        m.set_u16(at(c.edx, 4), 0)?;
        c.edi = at(c.edx, 0xc);
        c.ecx = 0x48;
        rep_stos(c, m)?;
        c.edi = at(c.edx, 0x12c);
        c.esi = inc(c, c.esi);
        c.ecx = 0x10;
        c.edx = add(c, c.edx, 0x170);
        cmp(c, c.esi, 0x10);
        rep_stos(c, m)?;
        if c.esi >= 0x10 {
            break;
        }
    }
    c.eax = arg(c, m, 0xc)?;
    c.edi = pop(c, m)?;
    m.set_u8(c.eax, 1)?;
    c.esi = pop(c, m)?;
    m.ret(c, 4)
}

fn clear_queues(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    let live = m.u8(c.eax)?;
    cmp8(c, live, 0);
    if live != 0 {
        push(c, m, c.esi)?;
        push(c, m, c.edi)?;
        c.edx = at(c.eax, 0xc);
        c.esi = 0x10;
        loop {
            c.eax = zero(c);
            m.set_u32(c.edx.wrapping_sub(4), 0)?;
            m.set_u16(c.edx, 0)?;
            c.edi = at(c.edx, 8);
            c.ecx = 0x48;
            rep_stos(c, m)?;
            c.edi = at(c.edx, 0x128);
            c.ecx = 0x10;
            c.edx = add(c, c.edx, 0x170);
            c.esi = dec(c, c.esi);
            rep_stos(c, m)?;
            if c.esi == 0 {
                break;
            }
        }
        c.edi = pop(c, m)?;
        c.esi = pop(c, m)?;
    }
    m.ret(c, 0)
}

fn add_peer_packet(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x5_6130 {
        let live = m.u8(c.ecx)?;
        cmp8(c, live, 0);
        if live != 0 {
            let size = arg(c, m, 8)?;
            cmp(c, size, 0xa);
            if size == 0xa {
                c.edx = arg(c, m, 0xc)?;
                c.eax = imul(c, c.eax, 0x170);
                push(c, m, c.edx)?;
                c.edx = arg(c, m, 8)?;
                push(c, m, 0xa)?;
                push(c, m, c.edx)?;
                c.eax = c.eax.wrapping_add(c.ecx).wrapping_add(4);
                push(c, m, c.eax)?;
                return m.call(c, 0x5_5b40, 0x5_6158);
            }
        }
    }
    m.ret(c, 0xc)
}

/// `0x56160(ecx = listener, edx = queues)`: AL says whether any of the
/// sixteen queues holds a packet for the listener.
fn has_packets(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    push(c, m, c.ebx)?;
    c.ebx = low(c.ebx, m.u8(c.edx)?);
    c.eax = low(c.eax, 0);
    logic_flags(c, 0);
    test8(c, c.ebx as u8);
    if c.ebx as u8 != 0 {
        push(c, m, c.esi)?;
        c.esi = zero(c);
        c.edx = add(c, c.edx, 0x17c);
        push(c, m, c.edi)?;
        'queues: loop {
            // Live byte and mask of each of four queues, relative to EDX.
            for (index, (live, mask)) in [(-0x178, -0x170), (-8, 0), (0x168, 0x170), (0x2d8, 0x2e0)]
                .into_iter()
                .enumerate()
            {
                c.ebx = low(c.ebx, m.u8(c.edx.wrapping_add_signed(live))?);
                if index == 0 {
                    c.eax = low(c.eax, 0);
                    logic_flags(c, 0);
                }
                test8(c, c.ebx as u8);
                if c.ebx as u8 != 0 {
                    let word = u32::from(m.u16(c.edx.wrapping_add_signed(mask))?);
                    let bit = if index == 1 {
                        c.edi = word;
                        c.eax = 1;
                        c.eax = shl(c, c.eax, c.ecx);
                        c.eax
                    } else {
                        c.eax = word;
                        c.edi = 1;
                        c.edi = shl(c, c.edi, c.ecx);
                        c.edi
                    };
                    test(c, bit & word);
                    c.eax = low(c.eax, u8::from(bit & word != 0));
                }
                test8(c, c.eax as u8);
                if c.eax as u8 != 0 {
                    break 'queues;
                }
            }
            c.esi = add(c, c.esi, 4);
            c.edx = add(c, c.edx, 0x5c0);
            cmp(c, c.esi, 0x10);
            if c.esi >= 0x10 {
                break;
            }
        }
        c.edi = pop(c, m)?;
        c.esi = pop(c, m)?;
    }
    c.ebx = pop(c, m)?;
    m.ret(c, 0)
}

/// `0x56220(eax = queues, esi = listener)`: the bytes the next peer stream
/// would take.
fn peer_stream_size(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    let done = |c: &mut CpuAbi, m: &mut Guest| -> Out {
        c.eax = c.edi;
        c.edi = pop(c, m)?;
        c.ebx = pop(c, m)?;
        c.ecx = pop(c, m)?;
        m.ret(c, 0)
    };
    if pc == 0x5_6220 {
        push(c, m, c.ecx)?;
        push(c, m, c.ebx)?;
        c.ebx = c.eax;
        c.eax = low(c.eax, m.u8(c.ebx)?);
        push(c, m, c.edi)?;
        c.edi = zero(c);
        test8(c, c.eax as u8);
        if c.eax as u8 == 0 {
            return done(c, m);
        }
        c.ecx = c.esi;
        c.edx = c.ebx;
        return m.call(c, 0x5_6160, 0x5_623a);
    }
    test8(c, c.eax as u8);
    if c.eax as u8 == 0 {
        return done(c, m);
    }
    server_player(c, m)?;
    cmp(c, c.eax, c.esi);
    c.eax = low(c.eax, u8::from(c.eax == c.esi));
    c.edi = 2;
    c.edx = at(c.ebx, 4);
    set_arg(c, m, 8, 4)?;
    push(c, m, c.ebp)?;
    loop {
        for group in 0..4 {
            let base = group * 0x170;
            let live = m.u8(at(c.edx, base))?;
            if group == 0 {
                cmp8(c, live, 0);
            } else {
                c.ecx = low(c.ecx, live);
                test8(c, live);
            }
            if live == 0 {
                continue;
            }
            c.ebx = u32::from(m.u16(at(c.edx, base + 8))?);
            c.ecx = c.esi;
            c.ebp = 1;
            c.ebp = shl(c, c.ebp, c.ecx);
            let wanted = c.ebp & c.ebx != 0;
            test(c, c.ebp & c.ebx);
            c.ecx = low(c.ecx, u8::from(wanted));
            test8(c, u8::from(wanted));
            if !wanted {
                continue;
            }
            c.ebp = m.u32(at(c.edx, c.esi.wrapping_mul(4).wrapping_add(base + 0x130)))?;
            c.ecx = zero(c);
            test8(c, c.eax as u8);
            c.ecx = u32::from(c.eax as u8 != 0) * 2 + 0xb;
            c.ecx = imul(c, c.ecx, c.ebp);
            c.ecx = add(c, c.ecx, 2);
            c.edi = add(c, c.edi, c.ecx);
        }
        c.ecx = arg(c, m, 0xc)?;
        c.edx = add(c, c.edx, 0x5c0);
        c.ecx = dec(c, c.ecx);
        set_arg(c, m, 0xc, c.ecx)?;
        if c.ecx == 0 {
            break;
        }
    }
    c.ebp = pop(c, m)?;
    done(c, m)
}

/// EAX = the server's player while voice is up, else 0.
fn server_player(c: &mut CpuAbi, m: &Guest) -> Result<(), GuestFault> {
    let enabled = m.u8(ENABLED)?;
    c.ecx = low(c.ecx, enabled);
    c.eax = zero(c);
    test8(c, enabled);
    if enabled != 0 {
        let started = m.u8(STARTED)?;
        c.ecx = low(c.ecx, started);
        test8(c, started);
        if started != 0 {
            c.eax = m.u32(SERVER_PLAYER)?;
        }
    }
    Ok(())
}

/// `0x56380(eax = out; queues, listener, room)`: frame up to sixteen players'
/// packets for one peer, returning the bytes used.
fn encode_peer_stream(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    // `0x564b0`: nothing to send.
    let none = |c: &mut CpuAbi, m: &mut Guest| -> Out {
        c.edi = pop(c, m)?;
        c.eax = c.esi;
        c.esi = pop(c, m)?;
        c.ebp = pop(c, m)?;
        c.ebx = pop(c, m)?;
        c.esp = add(c, c.esp, 0x10);
        m.ret(c, 0xc)
    };
    // `0x5647d`: stamp the count and return the length.
    let finish = |c: &mut CpuAbi, m: &mut Guest| -> Out {
        c.eax = arg(c, m, 0x2c)?;
        test(c, c.eax);
        if c.eax as i32 > 0 {
            c.edx = arg(c, m, 0x14)?;
            c.edi = pop(c, m)?;
            m.set_u8(at(c.edx, 1), c.eax as u8)?;
            c.eax = arg(c, m, 0x18)?;
            c.esi = pop(c, m)?;
            c.eax = sub(c, c.eax, c.ebp);
            c.ebp = pop(c, m)?;
        } else {
            c.eax = arg(c, m, 0x14)?;
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            m.set_u8(at(c.eax, 1), 0)?;
            c.eax = zero(c);
        }
        c.ebx = pop(c, m)?;
        c.esp = add(c, c.esp, 0x10);
        m.ret(c, 0xc)
    };
    // `0x56469`: step to the next queue.
    let next = |c: &mut CpuAbi, m: &mut Guest| -> Result<bool, GuestFault> {
        c.ecx = arg(c, m, 0x10)?;
        c.ecx = inc(c, c.ecx);
        c.esi = add(c, c.esi, 0x170);
        cmp(c, c.ecx, 0x10);
        set_arg(c, m, 0x10, c.ecx)?;
        Ok((c.ecx as i32) < 0x10)
    };
    let players = |c: &mut CpuAbi, m: &mut Guest| -> Out {
        loop {
            let live = m.u8(c.esi)?;
            cmp8(c, live, 0);
            if live != 0 {
                c.edx = u32::from(m.u16(at(c.esi, 8))?);
                c.ecx = 1;
                set_arg(c, m, 0x24, c.ecx)?;
                c.ecx = c.ebx;
                c.ebx = arg(c, m, 0x24)?;
                c.ebx = shl(c, c.ebx, c.ecx);
                let wanted = c.ebx & c.edx != 0;
                test(c, c.ebx & c.edx);
                c.ecx = low(c.ecx, u8::from(wanted));
                test8(c, u8::from(wanted));
                if wanted {
                    test(c, c.ebp);
                    if c.ebp as i32 > 0 {
                        c.ecx = arg(c, m, 0x18)?;
                        c.ebx = arg(c, m, 0x28)?;
                        push(c, m, c.ecx)?;
                        push(c, m, c.ebp)?;
                        c.edi = add(c, c.edi, 2);
                        push(c, m, c.eax)?;
                        c.eax = c.ebx;
                        c.edx = c.edi;
                        return m.call(c, 0x5_5c40, 0x5_644e);
                    }
                }
                c.ebx = arg(c, m, 0x28)?;
            }
            if !next(c, m)? {
                return finish(c, m);
            }
        }
    };
    match pc {
        0x5_6380 => {
            c.esp = sub(c, c.esp, 0x10);
            c.edx = arg(c, m, 0x14)?;
            push(c, m, c.ebx)?;
            c.ebx = arg(c, m, 0x1c)?;
            push(c, m, c.ebp)?;
            c.ebp = arg(c, m, 0x24)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.edi = c.eax;
            c.eax = low(c.eax, m.u8(c.edx)?);
            c.esi = zero(c);
            test8(c, c.eax as u8);
            set_arg(c, m, 0x1c, c.ebp)?;
            if c.eax as u8 == 0 {
                return none(c, m);
            }
            c.ecx = c.ebx;
            m.call(c, 0x5_6160, 0x5_63ac)
        }
        0x5_63ac => {
            test8(c, c.eax as u8);
            if c.eax as u8 == 0 {
                return none(c, m);
            }
            cmp(c, c.ebp, 0xf);
            if (c.ebp as i32) < 0xf {
                return none(c, m);
            }
            set_arg(c, m, 0x2c, c.esi)?;
            server_player(c, m)?;
            cmp(c, c.eax, c.ebx);
            let server = c.eax == c.ebx;
            c.eax = low(c.eax, u8::from(server));
            c.ebp = sub(c, c.ebp, 2);
            m.set_u8(at(c.esp, 0x18), u8::from(server))?;
            test8(c, u8::from(server));
            c.eax = low(c.eax, m.u8(c.edi)?);
            set_arg(c, m, 0x14, c.edi)?;
            let header = if server { c.eax as u8 | 1 } else { c.eax as u8 & !1 };
            test8(c, header);
            c.eax = low(c.eax, header);
            m.set_u8(c.edi, header)?;
            set_arg(c, m, 0x10, c.esi)?;
            c.esi = arg(c, m, 0x24)?;
            c.edi = add(c, c.edi, 2);
            c.eax = c.edi;
            c.esi = add(c, c.esi, 4);
            players(c, m)
        }
        _ => {
            test(c, c.eax);
            if c.eax as i32 <= 0 {
                return finish(c, m);
            }
            c.edx = arg(c, m, 0x2c)?;
            c.edx = inc(c, c.edx);
            c.edi = c.edi.wrapping_add(c.eax).wrapping_sub(2);
            c.ebp = sub(c, c.ebp, c.eax);
            set_arg(c, m, 0x2c, c.edx)?;
            c.eax = c.edi;
            if !next(c, m)? {
                return finish(c, m);
            }
            players(c, m)
        }
    }
}

/// `0x564c0(eax = length; queues, stream)`.
fn decode_peer_stream(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    // Unwind: `pop ebx` from the loop, `pop ebp`, `pop esi`, then the frame.
    let unwind = |c: &mut CpuAbi, m: &mut Guest, saved: u32| -> Out {
        if saved >= 3 {
            c.ebx = pop(c, m)?;
        }
        if saved >= 2 {
            c.ebp = pop(c, m)?;
        }
        if saved >= 1 {
            c.esi = pop(c, m)?;
        }
        c.edi = pop(c, m)?;
        c.ecx = pop(c, m)?;
        m.ret(c, 8)
    };
    // The sixteen-player clamp retail applies to a player index or count.
    let clamp = |c: &mut CpuAbi, value: u8, floor: u8| -> u32 {
        if floor != 0 {
            cmp8(c, value, floor);
            if value < floor {
                return floor.into();
            }
        }
        cmp8(c, value, 0xf);
        if value > 0xf { 0xf } else { value.into() }
    };
    // `0x56579`: count the record and loop.
    let next = |c: &mut CpuAbi, m: &mut Guest| -> Result<bool, GuestFault> {
        c.ecx = arg(c, m, 0x1c)?;
        c.edx = u32::from(m.u8(at(c.ecx, 1))?);
        c.ebp = inc(c, c.ebp);
        cmp(c, c.ebp, c.edx);
        Ok((c.ebp as i32) < c.edx as i32)
    };
    let records = |c: &mut CpuAbi, m: &mut Guest| -> Out {
        loop {
            let player = m.u8(c.esi)?;
            c.ecx = clamp(c, player, 0);
            c.eax = player.into();
            cmp(c, c.ecx, c.eax);
            if c.ecx != c.eax {
                return unwind(c, m, 3);
            }
            let count = m.u8(at(c.esi, 1))?;
            c.edx = clamp(c, count, 1);
            c.ecx = count.into();
            cmp(c, c.edx, c.ecx);
            if c.edx == c.ecx {
                c.edx = arg(c, m, 0x18)?;
                c.eax = imul(c, c.eax, 0x170);
                push(c, m, c.ebx)?;
                push(c, m, c.edi)?;
                push(c, m, c.esi)?;
                c.eax = c.eax.wrapping_add(c.edx).wrapping_add(4);
                push(c, m, c.eax)?;
                return m.call(c, 0x5_5e10, 0x5_6571);
            }
            if !next(c, m)? {
                return unwind(c, m, 3);
            }
        }
    };
    let stream = |c: &mut CpuAbi, m: &mut Guest| -> Out {
        let count = m.u8(at(c.esi, 1))?;
        c.ecx = clamp(c, count, 1);
        c.eax = count.into();
        cmp(c, c.ecx, c.eax);
        if c.ecx != c.eax {
            return unwind(c, m, 1);
        }
        push(c, m, c.ebp)?;
        c.esi = add(c, c.esi, 2);
        c.ebp = zero(c);
        test(c, c.eax);
        if c.eax == 0 {
            return unwind(c, m, 2);
        }
        push(c, m, c.ebx)?;
        c.ebx = arg(c, m, 0x10)?;
        records(c, m)
    };
    match pc {
        0x5_64c0 => {
            push(c, m, c.ecx)?;
            push(c, m, c.edi)?;
            c.edi = c.eax;
            c.eax = arg(c, m, 0xc)?;
            let live = m.u8(c.eax)?;
            cmp8(c, live, 0);
            if live == 0 {
                return unwind(c, m, 0);
            }
            push(c, m, c.esi)?;
            c.esi = arg(c, m, 0x14)?;
            let flag = m.u8(c.esi)? & 1;
            test8(c, flag);
            c.eax = low(c.eax, flag);
            c.edi = sub(c, c.edi, 2);
            test8(c, flag);
            m.set_u8(at(c.esp, 8), flag)?;
            if flag != 0 {
                return m.call(c, 0x5_49d0, 0x5_64ea);
            }
            stream(c, m)
        }
        0x5_64ea => {
            test8(c, c.eax as u8);
            if c.eax as u8 == 0 {
                return unwind(c, m, 1);
            }
            stream(c, m)
        }
        _ => {
            test(c, c.eax);
            if c.eax as i32 <= 0 {
                return unwind(c, m, 3);
            }
            c.edi = sub(c, c.edi, c.eax);
            c.esi = add(c, c.esi, c.eax);
            if !next(c, m)? {
                return unwind(c, m, 3);
            }
            records(c, m)
        }
    }
}

#[cfg(test)]
mod tests;
