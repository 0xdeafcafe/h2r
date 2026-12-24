//! The game side of Xbox voice and the voice observer: the enable gates,
//! player masks and lookups, session queries and lifecycle dispatch. No codec
//! or sign-in work. Each body runs natively with retail's registers, flags,
//! stack bytes and calls; the callees stay lifted.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{fnv32 as fnv1a, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, inc_flags, logic_flags, sub_flags};
use ir::SseOp::{self, Comiss, Cvtsi2ss, MulSs};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:voice_state";
pub(crate) const NAME: &str = "Voice state";

/// The two bytes every query tests: voice is enabled, and it has started.
const ENABLED: u32 = 0x004c_99b8;
const STARTED: u32 = 0x0047_6fcc;
const ENGINE: u32 = 0x0047_6fc8;
/// The session lifecycle (0 none, 1 lobby, 2 and 3 in game) and kind.
const LIFECYCLE: u32 = 0x004c_9888;
const SESSION_KIND: u32 = 0x004c_988c;
/// Per local user: muted-player words, muting-player words, mail states.
const MUTES: u32 = 0x004c_9968;
const MUTED_BY: u32 = 0x004c_9988;
const MAIL: u32 = 0x004c_99a8;
/// Per local user: headset state, voice-mail state and playback flags.
const HEADSET: u32 = 0x0047_701c;
const MAIL_DEVICE: u32 = 0x0047_702c;
const MAIL_ACTIVE: u32 = 0x0047_7050;
const PLAYER_DATA: u32 = 0x004e_8c24;
const GAME_TIME: u32 = 0x0051_0c54;
const OBSERVER: u32 = 0x0052_7108;
/// Stride of a session player record.
const MEMBER: u32 = 0x13c;
const NONE: u32 = u32::MAX;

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
    port(0x5_3290, 80, 0xe2a5_c1f6, &[0x5_32c0, 0x5_32d9], &[0x18_e2b0], memory_allocate),
    port(0x5_32e0, 41, 0x9258_b3b6, &[0x5_3306], &[0x18_e430], memory_free),
    port(0x5_3720, 35, 0x6a25_ffe0, &[], &[0x5_5130], remote_player_has_voice),
    port(0x5_3810, 50, 0x6b5d_8234, &[0x5_383d], &[0x5_5210], set_voice_mask),
    port(0x5_3850, 53, 0x0b8f_c1cf, &[], &[], get_mute),
    port(0x5_3890, 75, 0xe4da_1a4c, &[0x5_38b7, 0x5_38c0, 0x5_38d3, 0x5_38d8], &[0x5_3720, 0x5_3f50, 0x5_53b0, 0x5_3f80], queue_received_packet),
    port(0x5_38e0, 93, 0xcf00_4b3c, &[0x5_3911, 0x5_3936], &[0x5_36b0, 0x5_54c0], mail_playback_begin),
    port(0x5_3940, 48, 0x1af4_daca, &[0x5_3968], &[0x33_2e93], mail_playback_end),
    port(0x5_3970, 35, 0x1ff5_072c, &[], &[], mail_active),
    port(0x5_39a0, 49, 0x8f8b_8c7d, &[0x5_39cd], &[0x5_5520], submit_mail),
    port(0x5_39e0, 58, 0x9ac6_b3f6, &[0x5_3a12], &[0x33_2e93], mail_stop),
    port(0x5_3b00, 64, 0x64b5_5be2, &[0x5_3b3d], &[0x5_6380], network_voice_data_get),
    port(0x5_3b40, 78, 0xf381_6e0d, &[0x5_3b5f, 0x5_3b7a], &[0x5_3be0], has_voice_device),
    port(0x5_3b90, 32, 0x89df_c29c, &[0x5_3bab], &[0x5_3be0], has_voice_disabled),
    port(0x5_3bb0, 33, 0x2889_3d06, &[0x5_3bcb], &[0x5_3be0], is_voice_not_allowed),
    port(0x5_3be0, 67, 0x22a3_1d96, &[0x5_3bfd], &[0x5_3de0], player_flags),
    port(0x5_3c30, 60, 0xaf81_0aa9, &[], &[0x5_9670, 0x5_96a0], active_session),
    port(0x5_3d40, 74, 0x83be_8b79, &[0x5_3d6d], &[0x6_49c0], game_has_teams),
    port(0x5_3d90, 21, 0x83a9_4b3e, &[0x5_3d95], &[0x6_49c0], is_juggernaut),
    port(0x5_3db0, 36, 0x8190_8599, &[], &[], message_header_valid),
    port(0x5_3de0, 76, 0xaec9_602d, &[0x5_3e03], &[0x5_3c30], session_membership),
    port(0x5_3fb0, 118, 0x689e_d47e, &[], &[], reset_tables),
    port(0x5_44e0, 125, 0x604e_08f4, &[0x5_4503, 0x5_450c, 0x5_4520, 0x5_4529, 0x5_453d], &[0x13_8800, 0x6_8250, 0x6_49c0], update_lifecycle),
    port(0x5_47e0, 48, 0x1330_bc25, &[0x5_47f5], &[0x5_96d0], update_session_kind),
    port(0x5_4810, 55, 0xcfc1_165d, &[0x5_4844], &[0x5_64c0], send_in_session),
    port(0x5_4850, 54, 0xfe8f_bc96, &[0x5_4883], &[0x5_6160], notify_session),
    port(0x5_4990, 56, 0xcede_5897, &[0x5_49c4], &[0x5_6220], query_session),
    port(0x5_49d0, 70, 0x1298_ed96, &[0x5_49eb], &[0x5_4a20], is_session_host),
    port(0x5_4a20, 79, 0x7a1a_0138, &[0x5_4a48], &[0x5_3c30], host_member),
    port(0x5_4a70, 76, 0xad7f_a28f, &[0x5_4a98], &[0x5_3c30], local_member),
    port(0x5_4ac0, 68, 0x58b8_679b, &[0x5_4adb, 0x5_4ae2], &[0x5_3de0, 0x5_4a20], host_machine_value),
    port(0x5_4b10, 42, 0x736c_089b, &[0x5_4b2a], &[0x5_3de0], member_mask),
    port(0x5_4b40, 41, 0xa38e_a5ca, &[0x5_4b5a], &[0x5_3de0], member_records),
    port(0x5_4b70, 165, 0x5872_e4b0, &[0x5_4b96, 0x5_4ba7, 0x5_4bc2], &[0x5_3de0, 0x5_4a20], member_for_player),
    port(0x5_4c20, 70, 0xca18_660d, &[0x5_4c3e, 0x5_4c50], &[0x5_4d20, 0x5_4b40], member_player),
    port(0x5_4c70, 69, 0x5ab6_d4ec, &[0x5_4c8a], &[0x5_49d0], needs_host),
    port(0x5_4cc0, 53, 0x1e10_cb65, &[], &[], session_value),
    port(0x5_4d00, 30, 0x116c_5420, &[], &[], talking_mask),
    port(0x5_4d20, 206, 0xfd6c_a99b, &[0x5_4d42, 0x5_4d60, 0x5_4d67], &[0x5_3de0, 0x5_4b10, 0x5_4a20], local_member_mask),
    port(0x5_4df0, 103, 0x9fb9_66ab, &[0x5_4e4b], &[0x6_96d0], player_is_valid),
    port(0x5_4e60, 86, 0xea05_7bc3, &[0x5_4e7c], &[0x5_4df0], player_datum),
    port(0x5_4ec0, 33, 0xc885_7693, &[], &[], in_session),
    port(0x5_4ef0, 33, 0x4d2d_2201, &[], &[], in_lobby),
    port(0x5_4f20, 28, 0xa61b_30a5, &[], &[], session_kind),
    port(0x5_4f40, 71, 0xc4fa_b229, &[0x5_4f60], &[0x5_4b70], player_mute_masks),
    port(0x5_4f90, 36, 0xd5e5_5643, &[], &[], mail_state),
    port(0x5_4fc0, 32, 0xfde2_0da3, &[], &[], set_mail_state),
    port(0x5_5060, 28, 0x6f8d_0064, &[0x5_5072], &[0x32_1980], format_name),
    port(0x5_6b70, 86, 0x2676_5a53, &[0x5_6b9e, 0x5_6ba4, 0x5_6baa, 0x5_6bb0, 0x5_6bc5], &[0x5_6f60, 0x5_7080, 0x5_7360, 0x5_77d0, 0x5_7960], observer_update),
    port(0x5_6bd0, 131, 0x03de_8076, &[0x5_6c03, 0x5_6c0c, 0x5_6c17, 0x5_6c26], &[0x5_4df0, 0x5_4e60, 0x5_89e0, 0x5_6dd0], in_game_mask),
    port(0x5_6dd0, 22, 0xe20a_b65f, &[], &[], dead_mask),
    port(0x5_6f60, 276, 0xce77_b31a, &[0x5_6f7e, 0x5_6f8d, 0x5_6fc4, 0x5_6fd3, 0x5_701c, 0x5_7029, 0x5_7034, 0x5_703f, 0x5_7052], &[0x5_3de0, 0x5_4d20, 0x5_4df0, 0x5_89e0, 0x5_7270, 0x5_3850, 0x5_74e0], death_gurgles),
    port(0x5_7270, 230, 0x0d63_6210, &[0x5_7299, 0x5_72a8, 0x5_72c5, 0x5_72fa, 0x5_7303, 0x5_730d, 0x5_7317], &[0x5_3de0, 0x5_4d20, 0x5_3d40, 0x5_3d90, 0x19_2950], players_can_team_chat),
    port(0x5_74e0, 67, 0xc167_7076, &[], &[0x5_7530], headset_effect),
    port(0x5_7b60, 192, 0x8967_7bfc, &[0x5_7b95, 0x5_7bb9], &[0x5_3de0], destination_out_of_game),
    port(0x5_7c20, 307, 0x7c7c_df17, &[0x5_7c53, 0x5_7c86, 0x5_7c91, 0x5_7cb0, 0x5_7cca, 0x5_7cd3, 0x5_7cdd, 0x5_7ce7], &[0x5_3de0, 0x5_89e0, 0x5_3d40, 0x5_3d90, 0x19_2950], destination_in_game),
    port(0x5_89e0, 107, 0xb694_87b6, &[0x5_89ed, 0x5_89f6], &[0x5_4df0, 0x5_4e60], alive_or_wounded),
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
            .ok_or_else(|| anyhow::anyhow!("unknown voice state method at {entry:#x}"))?;
        ensure!(
            dispatch.override_name(entry).is_none() && !port.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate voice state method at {entry:#x}"
        );
        ensure!(
            fnv1a(x.bytes_at(entry, port.len)?) == port.hash,
            "unexpected voice state method at {entry:#x}"
        );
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

// Register and flag effects.

fn low(value: u32, byte: u8) -> u32 {
    (value & !0xff) | u32::from(byte)
}

/// An 8-bit `test`, `and` or `xor` result.
fn logic8(c: &mut CpuAbi, v: u8) {
    logic_flags(c, v as i8 as u32);
}

fn logic(c: &mut CpuAbi, v: u32) -> u32 {
    logic_flags(c, v);
    v
}

fn cmp(c: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(c, a, b, 32);
}

fn add(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(c, a, b);
    a.wrapping_add(b)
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

/// `shl`; a zero count changes no flag, and OF is defined only for one.
fn shl(c: &mut CpuAbi, value: u32, count: u32) -> u32 {
    let count = count & 31;
    if count == 0 {
        return value;
    }
    let result = value << count;
    let carry = (value >> (32 - count)) & 1;
    logic_flags(c, result);
    c.eflags = (c.eflags & !0x800) | carry;
    c.eflags_defined |= 1;
    if count == 1 {
        c.eflags |= ((result >> 31) ^ carry) << 11;
        c.eflags_defined |= 0x800;
    } else {
        c.eflags_defined &= !0x800;
    }
    result
}

/// The two-operand `imul`: only CF and OF are defined.
fn imul(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    let product = i64::from(a as i32) * i64::from(b as i32);
    let cut = i64::from(product as i32) != product;
    c.eflags = (c.eflags & !0x8d5) | if cut { 0x801 } else { 0 };
    c.eflags_defined = (c.eflags_defined & !0x8d5) | 0x801;
    product as u32
}

fn load_ss(c: &mut CpuAbi, register: usize, bits: u32) {
    c.xmm[register] = u128::from(bits).to_le_bytes();
}

/// A scalar SSE operation at `pc`. `None` leaves EIP there, for the unmasked
/// exception.
fn sse(c: &mut CpuAbi, pc: u32, op: SseOp, register: usize, source: u32) -> Option<u128> {
    let args = [u128::from_le_bytes(c.xmm[register]), source.into()];
    let result = ir::interp::sse_op(&mut c.mxcsr, op, &args);
    if result.is_err() {
        c.eip = pc;
    }
    result.ok()
}

/// `sub edx, then; xmm0 = edx * seconds-per-tick; comiss xmm1, xmm0`, with
/// the clock in EAX and the three SSE instructions at `pc`.
fn compare_age(c: &mut CpuAbi, m: &mut Guest, then: u32, pc: [u32; 3]) -> Result<Option<u32>, GuestFault> {
    sub_flags(c, c.edx, then, 32);
    c.edx = c.edx.wrapping_sub(then);
    let Some(ticks) = sse(c, pc[0], Cvtsi2ss, 0, c.edx) else {
        return Ok(None);
    };
    c.xmm[0] = ticks.to_le_bytes();
    let seconds = m.u32(c.eax.wrapping_add(4))?;
    let Some(age) = sse(c, pc[1], MulSs, 0, seconds) else {
        return Ok(None);
    };
    c.xmm[0] = age.to_le_bytes();
    let Some(flags) = sse(c, pc[2], Comiss, 1, age as u32) else {
        return Ok(None);
    };
    let flags = flags as u32 & 0x8d5;
    c.eflags = (c.eflags & !0x8d5) | flags;
    c.eflags_defined |= 0x8d5;
    Ok(Some(flags))
}

#[derive(Clone, Copy)]
enum Low {
    Al,
    Cl,
    Dl,
}

/// `mov r8, [byte]; test r8, r8`.
fn flag(c: &mut CpuAbi, m: &mut Guest, register: Low, at: u32) -> Result<bool, GuestFault> {
    let value = m.u8(at)?;
    let target = match register {
        Low::Al => &mut c.eax,
        Low::Cl => &mut c.ecx,
        Low::Dl => &mut c.edx,
    };
    *target = low(*target, value);
    logic8(c, value);
    Ok(value != 0)
}

/// Voice is enabled and started, tested through `register`.
fn ready(c: &mut CpuAbi, m: &mut Guest, register: Low) -> Result<bool, GuestFault> {
    Ok(flag(c, m, register, ENABLED)? && flag(c, m, register, STARTED)?)
}

/// `xor al, al` ahead of the gate on CL.
fn ready_false(c: &mut CpuAbi, m: &mut Guest) -> Result<bool, GuestFault> {
    c.eax = low(c.eax, 0);
    ready(c, m, Low::Cl)
}

/// `xor eax, eax` ahead of the gate on CL.
fn ready_zero(c: &mut CpuAbi, m: &mut Guest) -> Result<bool, GuestFault> {
    c.eax = 0;
    ready(c, m, Low::Cl)
}

fn set_al(c: &mut CpuAbi, v: u8) {
    c.eax = low(c.eax, v);
}

/// `xor al, al`.
fn no(c: &mut CpuAbi) {
    set_al(c, 0);
    logic8(c, 0);
}

fn arg(c: &CpuAbi, m: &Guest, offset: u32) -> Result<u32, GuestFault> {
    m.u32(c.esp.wrapping_add(offset))
}

fn set_arg(c: &CpuAbi, m: &mut Guest, offset: u32, v: u32) -> Result<(), GuestFault> {
    m.set_u32(c.esp.wrapping_add(offset), v)
}

// The voice engine wrappers.

/// `0x53290(eax = size)`: an allocation from one of the two voice heaps.
fn memory_allocate(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc != 0x5_3290 {
        c.eax = arg(c, m, 0)?;
        c.ecx = pop(c, m)?;
        return m.ret(c, 4);
    }
    push(c, m, c.ecx)?;
    logic_flags(c, c.eax);
    m.set_u32(c.esp, 0)?;
    if c.eax == 0 {
        c.eax = 0x200;
    }
    c.ecx = low(c.ecx, m.u8(0x004c_9964)?);
    logic8(c, c.ecx as u8);
    push(c, m, 0)?;
    push(c, m, c.eax)?;
    let (heap, resume) = if c.ecx as u8 == 0 {
        c.ecx = c.esp.wrapping_add(8);
        push(c, m, c.ecx)?;
        (0x004c_995c, 0x5_32d9)
    } else {
        (0x004c_9960, 0x5_32c0)
    };
    c.ecx = m.u32(heap)?;
    if resume == 0x5_32c0 {
        c.eax = c.esp.wrapping_add(8);
        push(c, m, c.eax)?;
    }
    c.eax = logic(c, 0);
    m.call(c, 0x18_e2b0, resume)
}

/// `0x532e0(ptr, _)`: frees into the heap it came from.
fn memory_free(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x5_32e0 {
        let pointer = arg(c, m, 4)?;
        c.eax = logic(c, pointer);
        if c.eax != 0 {
            c.eax = low(c.eax, m.u8(0x004c_9964)?);
            c.edx = m.u32(0x004c_9960)?;
            let first = c.eax as u8;
            logic8(c, first);
            c.eax = c.esp.wrapping_add(4);
            if first == 0 {
                c.edx = m.u32(0x004c_995c)?;
            }
            return m.call(c, 0x18_e430, 0x5_3306);
        }
    }
    m.ret(c, 8)
}

/// `0x53720(player)`: forwards to the engine when voice is up.
fn remote_player_has_voice(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    if ready_false(c, m)? {
        c.eax = ENGINE;
        return Ok(TransferAbi::jump(0x5_5130));
    }
    m.ret(c, 4)
}

/// `0x53810(ecx = user, mask)`.
fn set_voice_mask(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x5_3810 {
        if !ready(c, m, Low::Al)? {
            return m.ret(c, 4);
        }
        c.eax = arg(c, m, 4)?;
        push(c, m, c.ebx)?;
        push(c, m, c.esi)?;
        c.esi = shl(c, c.ecx, 4);
        c.esi = add(c, c.esi, 0x0043_fe48);
        c.ebx = ENGINE;
        return m.call(c, 0x5_5210, 0x5_383d);
    }
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 4)
}

/// `0x53850(user, player)`: whether `user` has muted `player`.
fn get_mute(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    if ready_false(c, m)? {
        c.eax = arg(c, m, 4)?;
        c.edx = u32::from(m.u16(MUTES.wrapping_add(c.eax.wrapping_mul(2)))?);
        c.ecx = arg(c, m, 8)?;
        c.eax = shl(c, 1, c.ecx);
        logic_flags(c, c.eax & c.edx);
        set_al(c, u8::from(c.eax & c.edx != 0));
    }
    m.ret(c, 8)
}

/// `0x53890(packet, len)`: hands a received packet to the engine, inside its
/// floating-point guard.
fn queue_received_packet(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x5_3890 => {
            if !ready(c, m, Low::Al)? {
                return m.ret(c, 8);
            }
            c.edx = m.u32(LIFECYCLE)?;
            logic_flags(c, c.edx);
            set_al(c, u8::from(c.edx != 0));
            logic8(c, c.eax as u8);
            if c.edx == 0 {
                return m.ret(c, 8);
            }
            push(c, m, c.esi)?;
            m.call(c, 0x5_3720, 0x5_38b7)
        }
        0x5_38b7 => {
            logic8(c, c.eax as u8);
            if c.eax as u8 == 0 {
                return m.ret(c, 8);
            }
            m.call(c, 0x5_3f50, 0x5_38c0)
        }
        0x5_38c0 => {
            c.eax = arg(c, m, 8)?;
            c.ecx = arg(c, m, 4)?;
            push(c, m, c.esi)?;
            push(c, m, ENGINE)?;
            m.call(c, 0x5_53b0, 0x5_38d3)
        }
        0x5_38d3 => m.call(c, 0x5_3f80, 0x5_38d8),
        _ => m.ret(c, 8),
    }
}

// Voice mail.

/// `0x538e0(eax = user, buffer, len)`: starts playback on a usable headset.
fn mail_playback_begin(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x5_38e0 {
        push(c, m, c.ebp)?;
        c.ebp = arg(c, m, 0xc)?;
        push(c, m, c.edi)?;
        c.edi = c.eax;
        if !ready(c, m, Low::Al)? {
            c.edi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            return m.ret(c, 8);
        }
        push(c, m, c.ebx)?;
        push(c, m, c.esi)?;
        c.esi = m.u32(MAIL.wrapping_add(c.edi.wrapping_mul(4)))?;
        c.ebx = low(c.ebx, 0);
        logic8(c, 0);
        cmp(c, c.esi, 1);
        if c.esi != 1 {
            c.eax = c.edi;
            return m.call(c, 0x5_36b0, 0x5_3911);
        }
    }
    if pc != 0x5_3936 {
        let usable = pc == 0x5_3911 && c.eax as u8 != 0;
        if pc == 0x5_3911 {
            logic8(c, c.eax as u8);
        }
        if !usable {
            c.ebx = low(c.ebx, 1);
        }
        cmp(c, c.esi, 3);
        if c.esi != 3 {
            let buffer = arg(c, m, 0x14)?;
            c.ecx = logic(c, buffer);
            if c.ecx != 0 {
                logic_flags(c, c.ebp);
                if c.ebp as i32 > 0 {
                    c.edx = low(c.edx, c.ebx as u8);
                    push(c, m, ENGINE)?;
                    c.ebx = c.ebp;
                    return m.call(c, 0x5_54c0, 0x5_3936);
                }
            }
        }
    }
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.edi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    m.ret(c, 8)
}

/// Stops the XDK stream of user ESI.
fn stop_mail_stream(c: &mut CpuAbi, m: &mut Guest, resume: u32) -> Out {
    c.eax = m.u32(0x0047_6fd8)?;
    push(c, m, c.esi)?;
    push(c, m, c.eax)?;
    m.call(c, 0x33_2e93, resume)
}

/// Whether user ESI's headset is in voice-mail mode.
fn in_mail_mode(c: &mut CpuAbi, m: &mut Guest) -> Result<bool, GuestFault> {
    let state = m.u32(HEADSET.wrapping_add(c.esi.wrapping_mul(4)))?;
    cmp(c, state, 3);
    Ok(state == 3)
}

/// `0x53940(esi = user)`.
fn mail_playback_end(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x5_3940 {
        if !ready(c, m, Low::Al)? {
            return m.ret(c, 0);
        }
        if in_mail_mode(c, m)? {
            return stop_mail_stream(c, m, 0x5_3968);
        }
    }
    m.set_u8(c.esi.wrapping_add(MAIL_ACTIVE), 0)?;
    m.ret(c, 0)
}

/// `0x539e0(esi = user)`.
fn mail_stop(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x5_39e0 {
        if !ready(c, m, Low::Al)? {
            return m.ret(c, 0);
        }
        if in_mail_mode(c, m)? && flag(c, m, Low::Al, c.esi.wrapping_add(MAIL_DEVICE))? {
            return stop_mail_stream(c, m, 0x5_3a12);
        }
    }
    m.set_u8(c.esi.wrapping_add(MAIL_ACTIVE), 0)?;
    m.ret(c, 0)
}

/// `0x53970(user)`.
fn mail_active(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    if ready_false(c, m)? {
        c.eax = arg(c, m, 4)?;
        set_al(c, m.u8(c.eax.wrapping_add(MAIL_ACTIVE))?);
    }
    m.ret(c, 4)
}

/// `0x539a0(a, b, c)`, with ECX and EDX passed through.
fn submit_mail(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x5_39a0 {
        if !ready(c, m, Low::Al)? {
            return m.ret(c, 0xc);
        }
        c.eax = arg(c, m, 0xc)?;
        push(c, m, c.esi)?;
        push(c, m, c.eax)?;
        c.eax = arg(c, m, 0xc)?;
        push(c, m, c.ecx)?;
        push(c, m, c.edx)?;
        c.edx = arg(c, m, 0x18)?;
        push(c, m, c.eax)?;
        c.esi = ENGINE;
        return m.call(c, 0x5_5520, 0x5_39cd);
    }
    c.esi = pop(c, m)?;
    m.ret(c, 0xc)
}

// Session traffic.

/// `0x53b00(a, b, c)`.
fn network_voice_data_get(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x5_3b00 && ready_zero(c, m)? {
        c.ecx = m.u32(LIFECYCLE)?;
        logic_flags(c, c.ecx);
        c.ecx = low(c.ecx, u8::from(c.ecx != 0));
        logic8(c, c.ecx as u8);
        if c.ecx as u8 != 0 {
            c.eax = arg(c, m, 0xc)?;
            c.ecx = arg(c, m, 4)?;
            push(c, m, c.eax)?;
            c.eax = arg(c, m, 0xc)?;
            push(c, m, c.ecx)?;
            push(c, m, 0x0052_5a00)?;
            return m.call(c, 0x5_6380, 0x5_3b3d);
        }
    }
    m.ret(c, 0xc)
}

/// `0x54810(a, b)`.
fn send_in_session(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x5_4810 && ready(c, m, Low::Al)? {
        c.edx = m.u32(LIFECYCLE)?;
        logic_flags(c, c.edx);
        set_al(c, u8::from(c.edx != 0));
        logic8(c, c.eax as u8);
        if c.edx != 0 {
            c.eax = arg(c, m, 4)?;
            push(c, m, c.eax)?;
            c.eax = arg(c, m, 0xc)?;
            push(c, m, 0x0052_5a00)?;
            return m.call(c, 0x5_64c0, 0x5_4844);
        }
    }
    m.ret(c, 8)
}

/// `0x54850(value)`.
fn notify_session(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x5_4850 && ready_false(c, m)? {
        c.ecx = m.u32(LIFECYCLE)?;
        logic_flags(c, c.ecx);
        c.ecx = low(c.ecx, u8::from(c.ecx != 0));
        logic8(c, c.ecx as u8);
        if c.ecx as u8 != 0 {
            c.ecx = arg(c, m, 4)?;
            c.edx = 0x0052_5a00;
            return m.call(c, 0x5_6160, 0x5_4883);
        }
    }
    m.ret(c, 4)
}

/// `0x54990(value)`.
fn query_session(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x5_4990 {
        if !ready_zero(c, m)? {
            return m.ret(c, 4);
        }
        push(c, m, c.esi)?;
        c.esi = m.u32(LIFECYCLE)?;
        logic_flags(c, c.esi);
        c.ecx = low(c.ecx, u8::from(c.esi != 0));
        logic8(c, c.ecx as u8);
        if c.esi != 0 {
            c.esi = arg(c, m, 8)?;
            c.eax = 0x0052_5a00;
            return m.call(c, 0x5_6220, 0x5_49c4);
        }
    }
    c.esi = pop(c, m)?;
    m.ret(c, 4)
}

// Player queries.

/// `0x53b40(eax = user)`: a headset is present, or the flags cannot say.
fn has_voice_device(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x5_3b40 => {
            push(c, m, c.ecx)?;
            c.ecx = low(c.ecx, m.u8(ENABLED)?);
            push(c, m, c.ebx)?;
            c.ebx = c.eax;
            no(c);
            logic8(c, c.ecx as u8);
            if c.ecx as u8 != 0 && flag(c, m, Low::Cl, STARTED)? {
                return m.call(c, 0x5_3be0, 0x5_3b5f);
            }
        }
        0x5_3b5f => {
            logic8(c, c.eax as u8 & 1);
            if c.eax & 1 == 0 {
                no(c);
            } else if ready(c, m, Low::Al)? {
                return m.call(c, 0x5_3be0, 0x5_3b7a);
            } else {
                set_al(c, 1);
            }
        }
        _ => {
            c.eax >>= 1;
            set_al(c, c.eax as u8 & 1);
            logic8(c, c.eax as u8);
            m.set_u8(c.esp.wrapping_add(7), c.eax as u8)?;
            if c.eax as u8 == 0 {
                set_al(c, 1);
            } else {
                no(c);
            }
        }
    }
    c.ebx = pop(c, m)?;
    c.ecx = pop(c, m)?;
    m.ret(c, 0)
}

/// Bit `bit` of the player's flags, from `0x53be0`.
fn player_flag_bit(c: &mut CpuAbi, m: &mut Guest, pc: u32, entry: u32, bit: u32) -> Out {
    if pc == entry {
        if ready_false(c, m)? {
            return m.call(c, 0x5_3be0, entry + 0x1b);
        }
    } else {
        c.eax >>= bit;
        set_al(c, c.eax as u8 & 1);
        logic8(c, c.eax as u8);
    }
    m.ret(c, 0)
}

/// `0x53b90(ebx = user)`.
fn has_voice_disabled(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    player_flag_bit(c, m, pc, 0x5_3b90, 1)
}

/// `0x53bb0(ebx = user)`.
fn is_voice_not_allowed(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    player_flag_bit(c, m, pc, 0x5_3bb0, 2)
}

/// `0x53be0(ebx = user)`: the session's muting word, for a member.
fn player_flags(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x5_3be0 {
        c.eax = low(c.eax, m.u8(ENABLED)?);
        push(c, m, c.edi)?;
        c.edi = logic(c, 0);
        logic8(c, c.eax as u8);
        if c.eax as u8 != 0 && flag(c, m, Low::Al, STARTED)? {
            push(c, m, c.esi)?;
            c.esi = logic(c, 0);
            return m.call(c, 0x5_3de0, 0x5_3bfd);
        }
    } else {
        logic_flags(c, c.eax);
        if c.eax != 0 {
            c.esi = m.u32(c.eax.wrapping_add(0x10d0))?;
        }
        c.ecx = c.ebx;
        c.eax = shl(c, 1, c.ecx);
        let member = c.esi & c.eax != 0;
        logic_flags(c, c.esi & c.eax);
        c.esi = pop(c, m)?;
        if member {
            c.eax = u32::from(m.u16(MUTED_BY.wrapping_add(c.ebx.wrapping_mul(2)))?);
            c.edi = pop(c, m)?;
            return m.ret(c, 0);
        }
    }
    c.eax = c.edi;
    c.edi = pop(c, m)?;
    m.ret(c, 0)
}

/// `0x53c30(edx = out)`: the lobby or in-game session getter.
fn active_session(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    if ready_false(c, m)? {
        c.ecx = m.u32(LIFECYCLE)?;
        logic_flags(c, c.ecx);
        c.ecx = low(c.ecx, u8::from(c.ecx != 0));
        logic8(c, c.ecx as u8);
        if c.ecx as u8 != 0 {
            c.ecx = m.u32(SESSION_KIND)?;
            c.ecx = dec(c, c.ecx);
            if c.ecx == 0 {
                return Ok(TransferAbi::jump(0x5_9670));
            }
            c.ecx = dec(c, c.ecx);
            if c.ecx == 0 {
                return Ok(TransferAbi::jump(0x5_96a0));
            }
        }
    }
    m.ret(c, 0)
}

/// `0x53d40()`: the game type or variant uses teams.
fn game_has_teams(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x5_3d40 {
        c.eax = m.u32(0x004e_9ae8)?;
        c.ecx = m.u32(c.eax.wrapping_add(0xc14))?;
        c.eax = m.u32(0x0055_e4d0_u32.wrapping_add(c.ecx.wrapping_mul(4)))?;
        push(c, m, c.ebx)?;
        c.ebx = low(c.ebx, 0);
        logic8(c, 0);
        logic_flags(c, c.eax);
        if c.eax != 0 {
            c.edx = m.u32(0x004e_6948)?;
            c.ebx = low(c.ebx, m.u8(c.edx.wrapping_add(0x184))? & 1);
            logic8(c, c.ebx as u8);
        }
        return m.call(c, 0x6_49c0, 0x5_3d6d);
    }
    if juggernaut_engine(c, m)? {
        set_al(c, 1);
    } else {
        no(c);
    }
    let teams = c.ebx as u8 != 0;
    logic8(c, c.ebx as u8);
    c.ebx = pop(c, m)?;
    if !teams {
        logic8(c, c.eax as u8);
        if c.eax as u8 == 0 {
            return m.ret(c, 0);
        }
    }
    set_al(c, 1);
    m.ret(c, 0)
}

/// `test eax, eax; cmp [eax + 0x44], 7` of the engine pointer in EAX.
fn juggernaut_engine(c: &mut CpuAbi, m: &mut Guest) -> Result<bool, GuestFault> {
    logic_flags(c, c.eax);
    if c.eax == 0 {
        return Ok(false);
    }
    let kind = m.u32(c.eax.wrapping_add(0x44))?;
    cmp(c, kind, 7);
    Ok(kind == 7)
}

/// `0x53d90()`.
fn is_juggernaut(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x5_3d90 {
        return m.call(c, 0x6_49c0, 0x5_3d95);
    }
    if juggernaut_engine(c, m)? {
        set_al(c, 1);
    } else {
        no(c);
    }
    m.ret(c, 0)
}

/// `0x53db0(ecx = message, edx = len)`: a `RIFF WAVE fmt ` header.
fn message_header_valid(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    no(c);
    cmp(c, c.edx, 0x10);
    if c.edx as i32 > 0x10 {
        let mut valid = true;
        for (offset, tag) in [(0, b"RIFF"), (8, b"WAVE"), (0xc, b"fmt ")] {
            let word = m.u32(c.ecx.wrapping_add(offset))?;
            let tag = u32::from_le_bytes(*tag);
            cmp(c, word, tag);
            if word != tag {
                valid = false;
                break;
            }
        }
        if valid {
            set_al(c, 1);
        }
    }
    m.ret(c, 0)
}

/// `0x53de0()`: the session's membership, when it has a local member.
fn session_membership(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x5_3de0 {
        push(c, m, c.ecx)?;
        c.eax = low(c.eax, m.u8(ENABLED)?);
        push(c, m, c.esi)?;
        c.esi = logic(c, 0);
        logic8(c, c.eax as u8);
        if c.eax as u8 != 0 && flag(c, m, Low::Al, STARTED)? {
            c.edx = c.esp.wrapping_add(4);
            set_arg(c, m, 4, c.esi)?;
            return m.call(c, 0x5_3c30, 0x5_3e03);
        }
        c.eax = c.esi;
    } else {
        logic8(c, c.eax as u8);
        if c.eax as u8 == 0 {
            c.eax = c.esi;
        } else {
            c.ecx = arg(c, m, 4)?;
            c.edx = m.u32(c.ecx.wrapping_add(0x741c))?;
            c.eax = logic(c, 0);
            logic_flags(c, c.edx);
            if c.edx != 0 {
                c.edx = m.u32(c.ecx.wrapping_add(0x4c))?;
                c.ecx = add(c, c.ecx, 0x4c);
                cmp(c, c.edx, NONE);
                if c.edx != NONE {
                    c.eax = c.ecx;
                }
            }
        }
    }
    c.esi = pop(c, m)?;
    c.ecx = pop(c, m)?;
    m.ret(c, 0)
}

/// `0x53fb0()`: clears the mute, mail and request tables.
fn reset_tables(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    c.eax = logic(c, 0);
    m.set_u16(0x004c_9966, 0)?;
    m.set_u32(0x004c_9898, 0)?;
    push(c, m, c.edi)?;
    c.ecx = 0x30;
    c.edi = 0x004c_989c;
    let step = if c.eflags & 0x400 != 0 { 4_u32.wrapping_neg() } else { 4 };
    while c.ecx != 0 {
        m.set_u32(c.edi, 0)?;
        (c.edi, c.ecx) = (c.edi.wrapping_add(step), c.ecx - 1);
    }
    c.ecx = logic(c, 0);
    for offset in (0..0x20).step_by(4) {
        m.set_u32(MUTES + offset, 0)?;
        m.set_u32(MUTED_BY + offset, 0)?;
    }
    c.edi = pop(c, m)?;
    m.ret(c, 0)
}

// Lifecycle.

/// `0x544e0()`: the voice lifecycle from the game's state, through the jump
/// table at `0x54560`.
fn update_lifecycle(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    let state = match pc {
        0x5_44e0 => {
            c.ecx = low(c.ecx, m.u8(0x0052_7330)?);
            c.eax = logic(c, 0);
            logic8(c, c.ecx as u8);
            let requested = m.u32(0x0052_7334)?;
            if c.ecx as u8 != 0 {
                c.eax = requested;
            }
            c.eax = dec(c, c.eax);
            cmp(c, c.eax, 8);
            match c.eax {
                2 => return m.call(c, 0x13_8800, 0x5_4503),
                6 => return m.call(c, 0x6_49c0, 0x5_453d),
                7 => return m.call(c, 0x13_8800, 0x5_4520),
                0..=8 => 2,
                _ => 0,
            }
        }
        0x5_4503 => {
            logic8(c, c.eax as u8);
            if c.eax as u8 != 0 {
                return m.call(c, 0x6_8250, 0x5_450c);
            }
            2
        }
        0x5_450c => {
            logic8(c, c.eax as u8);
            if c.eax as u8 != 0 { 1 } else { 2 }
        }
        0x5_4520 => {
            logic8(c, c.eax as u8);
            if c.eax as u8 != 0 {
                return m.call(c, 0x6_8250, 0x5_4529);
            }
            return m.call(c, 0x6_49c0, 0x5_453d);
        }
        0x5_4529 => {
            logic8(c, c.eax as u8);
            if c.eax as u8 == 0 {
                return m.call(c, 0x6_49c0, 0x5_453d);
            }
            1
        }
        _ => {
            logic_flags(c, c.eax);
            let mut state = 2;
            if c.eax != 0 {
                let bit = m.u8(c.eax.wrapping_add(0x48))? & 1;
                logic8(c, bit);
                if bit != 0 {
                    state = 3;
                }
            }
            state
        }
    };
    m.set_u32(LIFECYCLE, state)?;
    m.ret(c, 0)
}

/// `0x547e0()`: 2 for a session of type 2, 1 for any other, else 0.
fn update_session_kind(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x5_47e0 {
        push(c, m, c.ecx)?;
        push(c, m, c.edi)?;
        c.edi = c.esp.wrapping_add(4);
        m.set_u32(SESSION_KIND, 0)?;
        return m.call(c, 0x5_96d0, 0x5_47f5);
    }
    let found = c.eax as u8 != 0;
    logic8(c, c.eax as u8);
    c.edi = pop(c, m)?;
    if found {
        c.ecx = arg(c, m, 0)?;
        c.edx = m.u32(c.ecx.wrapping_add(0x14))?;
        c.eax = logic(c, 0);
        cmp(c, c.edx, 2);
        c.eax = inc(c, u32::from(c.edx == 2));
        m.set_u32(SESSION_KIND, c.eax)?;
    }
    c.ecx = pop(c, m)?;
    m.ret(c, 0)
}

/// `0x549d0()`: the host member is the local one.
fn is_session_host(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x5_49d0 {
        if ready_false(c, m)? {
            return m.call(c, 0x5_4a20, 0x5_49eb);
        }
        return m.ret(c, 0);
    }
    cmp(c, c.eax, NONE);
    if c.eax != NONE {
        c.edx = low(c.edx, m.u8(ENABLED)?);
        c.ecx = logic(c, 0);
        logic8(c, c.edx as u8);
        if c.edx as u8 != 0 && flag(c, m, Low::Dl, STARTED)? {
            c.ecx = m.u32(0x004c_9878)?;
        }
        cmp(c, c.eax, c.ecx);
        if c.eax == c.ecx {
            set_al(c, 1);
            return m.ret(c, 0);
        }
    }
    no(c);
    m.ret(c, 0)
}

/// A member index from the active session, or `-1`.
fn session_member(c: &mut CpuAbi, m: &mut Guest, pc: u32, entry: u32, field: u32) -> Out {
    if pc == entry {
        push(c, m, c.ecx)?;
        c.eax = low(c.eax, m.u8(ENABLED)?);
        push(c, m, c.esi)?;
        c.esi = logic(c, NONE);
        logic8(c, c.eax as u8);
        if c.eax as u8 != 0 && flag(c, m, Low::Al, STARTED)? {
            c.edx = c.esp.wrapping_add(4);
            set_arg(c, m, 4, 0)?;
            return m.call(c, 0x5_3c30, entry + 0x28);
        }
        c.eax = c.esi;
    } else {
        let found = c.eax as u8 != 0;
        logic8(c, c.eax as u8);
        c.eax = c.esi;
        if found {
            c.ecx = arg(c, m, 4)?;
            c.edx = m.u32(c.ecx.wrapping_add(0x741c))?;
            logic_flags(c, c.edx);
            if c.edx != 0 {
                let host = m.u32(c.ecx.wrapping_add(0x4c))?;
                cmp(c, host, c.esi);
                if host != c.esi {
                    c.eax = m.u32(c.ecx.wrapping_add(field))?;
                }
            }
        }
    }
    c.esi = pop(c, m)?;
    c.ecx = pop(c, m)?;
    m.ret(c, 0)
}

/// `0x54a20()`.
fn host_member(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    session_member(c, m, pc, 0x5_4a20, 0x72d8)
}

/// `0x54a70()`.
fn local_member(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    session_member(c, m, pc, 0x5_4a70, 0x40)
}

/// `0x54ac0()`: a field of the host member's machine record.
fn host_machine_value(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x5_4ac0 => {
            c.eax = low(c.eax, m.u8(ENABLED)?);
            push(c, m, c.edi)?;
            c.edi = logic(c, 0);
            logic8(c, c.eax as u8);
            if c.eax as u8 != 0 && flag(c, m, Low::Al, STARTED)? {
                push(c, m, c.esi)?;
                return m.call(c, 0x5_3de0, 0x5_4adb);
            }
            c.eax = c.edi;
        }
        0x5_4adb => {
            c.esi = c.eax;
            return m.call(c, 0x5_4a20, 0x5_4ae2);
        }
        _ => {
            logic_flags(c, c.esi);
            let mut found = c.esi != 0;
            if found {
                cmp(c, c.eax, NONE);
                found = c.eax != NONE;
            }
            if found {
                c.eax = imul(c, c.eax, 0x10c);
                c.eax = m.u32(c.eax.wrapping_add(c.esi).wrapping_add(0xa8))?;
                c.esi = pop(c, m)?;
            } else {
                c.esi = pop(c, m)?;
                c.eax = c.edi;
            }
        }
    }
    c.edi = pop(c, m)?;
    m.ret(c, 0)
}

/// The membership's present-player word, or its player records.
fn membership_field(c: &mut CpuAbi, m: &mut Guest, pc: u32, entry: u32) -> Out {
    if pc == entry {
        c.eax = low(c.eax, m.u8(ENABLED)?);
        push(c, m, c.esi)?;
        c.esi = logic(c, 0);
        logic8(c, c.eax as u8);
        if c.eax as u8 != 0 && flag(c, m, Low::Al, STARTED)? {
            return m.call(c, 0x5_3de0, entry + 0x1a);
        }
        c.eax = c.esi;
    } else {
        logic_flags(c, c.eax);
        if c.eax == 0 {
            c.eax = c.esi;
        } else if entry == 0x5_4b10 {
            c.eax = m.u32(c.eax.wrapping_add(0x10d0))?;
        } else {
            c.eax = add(c, c.eax, 0x10d4);
        }
    }
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

/// `0x54b10()`.
fn member_mask(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    membership_field(c, m, pc, 0x5_4b10)
}

/// `0x54b40()`.
fn member_records(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    membership_field(c, m, pc, 0x5_4b40)
}

/// `0x54b70(player)`: the present member of the host machine with that
/// controller index, or `-1`.
fn member_for_player(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x5_4b70 => {
            c.eax = low(c.eax, m.u8(ENABLED)?);
            push(c, m, c.ebp)?;
            c.ebp = logic(c, NONE);
            logic8(c, c.eax as u8);
            if c.eax as u8 == 0 || !flag(c, m, Low::Al, STARTED)? {
                c.eax = c.ebp;
                c.ebp = pop(c, m)?;
                return m.ret(c, 4);
            }
            push(c, m, c.esi)?;
            c.esi = logic(c, 0);
            m.call(c, 0x5_3de0, 0x5_4b96)
        }
        0x5_4b96 => {
            logic_flags(c, c.eax);
            if c.eax != 0 {
                c.esi = c.eax.wrapping_add(0x10d4);
            }
            push(c, m, c.ebx)?;
            push(c, m, c.edi)?;
            m.call(c, 0x5_4a20, 0x5_4ba7)
        }
        0x5_4ba7 => {
            c.ebx = c.eax;
            c.eax = low(c.eax, m.u8(ENABLED)?);
            c.edi = logic(c, 0);
            logic8(c, c.eax as u8);
            if c.eax as u8 != 0 && flag(c, m, Low::Al, STARTED)? {
                return m.call(c, 0x5_3de0, 0x5_4bc2);
            }
            find_member(c, m)
        }
        _ => {
            logic_flags(c, c.eax);
            if c.eax != 0 {
                c.edi = m.u32(c.eax.wrapping_add(0x10d0))?;
            }
            find_member(c, m)
        }
    }
}

/// The search of `0x54b70`: EDI the present mask, ESI the records, EBX the
/// machine.
fn find_member(c: &mut CpuAbi, m: &mut Guest) -> Out {
    let mut found = false;
    cmp(c, c.ebx, NONE);
    if c.ebx != NONE {
        logic_flags(c, c.esi);
        if c.esi != 0 {
            logic_flags(c, c.edi);
        }
        if c.esi != 0 && c.edi != 0 {
            c.eax = logic(c, 0);
            c.edx = c.esi.wrapping_add(0x14);
            loop {
                c.ecx = c.eax;
                c.esi = shl(c, 1, c.ecx);
                logic_flags(c, c.edi & c.esi);
                if c.edi & c.esi != 0 {
                    let machine = m.u32(c.edx.wrapping_sub(8))?;
                    cmp(c, machine, c.ebx);
                    if machine == c.ebx {
                        c.ecx = arg(c, m, 0x14)?;
                        let player = m.u32(c.edx)?;
                        cmp(c, player, c.ecx);
                        if player == c.ecx {
                            found = true;
                            break;
                        }
                    }
                }
                c.eax = inc(c, c.eax);
                c.edx = add(c, c.edx, MEMBER);
                cmp(c, c.eax, 0x10);
                if c.eax as i32 >= 0x10 {
                    break;
                }
            }
        }
    }
    if !found {
        c.eax = c.ebp;
    }
    c.edi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    m.ret(c, 4)
}

/// `0x54c20(eax = member)`: the member's controller index, for a local one.
fn member_player(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x5_4c20 => {
            push(c, m, c.esi)?;
            c.esi = c.eax;
            c.eax = low(c.eax, m.u8(ENABLED)?);
            push(c, m, c.edi)?;
            c.edi = logic(c, NONE);
            logic8(c, c.eax as u8);
            if c.eax as u8 != 0 && flag(c, m, Low::Al, STARTED)? {
                return m.call(c, 0x5_4d20, 0x5_4c3e);
            }
        }
        0x5_4c3e => {
            c.ecx = c.esi;
            c.edx = shl(c, 1, c.ecx);
            logic_flags(c, c.edx & c.eax);
            if c.edx & c.eax != 0 {
                return m.call(c, 0x5_4b40, 0x5_4c50);
            }
        }
        _ => {
            logic_flags(c, c.eax);
            if c.eax != 0 {
                c.esi = imul(c, c.esi, MEMBER);
                c.eax = m.u32(c.esi.wrapping_add(c.eax).wrapping_add(0x14))?;
                c.edi = pop(c, m)?;
                c.esi = pop(c, m)?;
                return m.ret(c, 0);
            }
        }
    }
    c.eax = c.edi;
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

/// `0x54c70()`: not the host, but a host member is known.
fn needs_host(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x5_4c70 {
        c.eax = low(c.eax, m.u8(ENABLED)?);
        push(c, m, c.ebx)?;
        c.ebx = low(c.ebx, 0);
        logic8(c, 0);
        logic8(c, c.eax as u8);
        if c.eax as u8 != 0 && flag(c, m, Low::Al, STARTED)? {
            return m.call(c, 0x5_49d0, 0x5_4c8a);
        }
    } else {
        logic8(c, c.eax as u8);
        if c.eax as u8 == 0 {
            c.ecx = low(c.ecx, m.u8(ENABLED)?);
            c.eax = logic(c, 0);
            logic8(c, c.ecx as u8);
            if c.ecx as u8 != 0 && flag(c, m, Low::Cl, STARTED)? {
                c.eax = m.u32(0x004c_9878)?;
            }
            cmp(c, c.eax, NONE);
            set_al(c, u8::from(c.eax != NONE));
            c.ebx = pop(c, m)?;
            return m.ret(c, 0);
        }
    }
    set_al(c, c.ebx as u8);
    c.ebx = pop(c, m)?;
    m.ret(c, 0)
}

/// `0x54cc0()`.
fn session_value(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    c.eax = 0;
    if !flag(c, m, Low::Cl, ENABLED)? {
        return m.ret(c, 0);
    }
    if flag(c, m, Low::Al, STARTED)? {
        c.eax = m.u32(LIFECYCLE)?;
        cmp(c, c.eax, 1);
        if c.eax == 1 {
            c.eax = m.u32(0x004c_9880)?;
            return m.ret(c, 0);
        }
        if c.eax as i32 > 1 {
            cmp(c, c.eax, 3);
            if c.eax as i32 <= 3 {
                c.eax = m.u32(0x004c_9884)?;
                return m.ret(c, 0);
            }
        }
    }
    c.eax = logic(c, 0);
    m.ret(c, 0)
}

/// `0x54d00()`.
fn talking_mask(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    if ready_zero(c, m)? {
        c.eax = u32::from(m.u16(0x004c_9966)?);
    }
    m.ret(c, 0)
}

/// `0x54d20()`: the present members on the host's machine.
fn local_member_mask(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x5_4d20 => {
            c.eax = low(c.eax, m.u8(ENABLED)?);
            push(c, m, c.ebp)?;
            c.ebp = logic(c, 0);
            logic8(c, c.eax as u8);
            if c.eax as u8 != 0 && flag(c, m, Low::Al, STARTED)? {
                return m.call(c, 0x5_3de0, 0x5_4d42);
            }
        }
        0x5_4d42 => {
            logic_flags(c, c.eax);
            if c.eax != 0 {
                push(c, m, c.esi)?;
                c.esi = c.eax.wrapping_add(0x10d4);
                logic_flags(c, c.esi);
                if c.esi == 0 {
                    c.esi = pop(c, m)?;
                } else {
                    push(c, m, c.ebx)?;
                    push(c, m, c.edi)?;
                    return m.call(c, 0x5_4b10, 0x5_4d60);
                }
            }
        }
        0x5_4d60 => {
            c.edi = c.eax;
            return m.call(c, 0x5_4a20, 0x5_4d67);
        }
        _ => {
            c.edx = 2;
            c.ebx = c.esi.wrapping_add(0x148);
            loop {
                // Four records a pass: the bit is EDX plus -2..=1.
                for (bit, offset) in [(-2_i32, -0x13c_i32), (-1, 0), (0, 0x13c), (1, 0x278)] {
                    c.ecx = c.edx.wrapping_add(bit as u32);
                    c.esi = shl(c, 1, c.ecx);
                    logic_flags(c, c.edi & c.esi);
                    if c.edi & c.esi != 0 {
                        let machine = m.u32(c.ebx.wrapping_add(offset as u32))?;
                        cmp(c, machine, c.eax);
                        if machine == c.eax {
                            c.ebp = logic(c, c.ebp | c.esi);
                        }
                    }
                }
                c.edx = add(c, c.edx, 4);
                c.ecx = c.edx.wrapping_sub(2);
                c.ebx = add(c, c.ebx, 0x4f0);
                cmp(c, c.ecx, 0x10);
                if c.ecx as i32 >= 0x10 {
                    break;
                }
            }
            c.edi = pop(c, m)?;
            c.ebx = pop(c, m)?;
            c.esi = pop(c, m)?;
        }
    }
    c.eax = c.ebp;
    c.ebp = pop(c, m)?;
    m.ret(c, 0)
}

/// `0x54df0(ecx = player)`: the local user's unit exists in a running game.
fn player_is_valid(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc != 0x5_4df0 {
        logic8(c, c.eax as u8);
        if c.eax as u8 != 0 {
            set_al(c, 1);
        } else {
            no(c);
        }
        c.ebx = pop(c, m)?;
        return m.ret(c, 0);
    }
    c.edx = low(c.edx, m.u8(ENABLED)?);
    no(c);
    logic8(c, c.edx as u8);
    if c.edx as u8 == 0 || !flag(c, m, Low::Dl, STARTED)? {
        return m.ret(c, 0);
    }
    c.edx = m.u32(0x004e_6948)?;
    logic_flags(c, c.edx);
    if c.edx == 0 {
        return m.ret(c, 0);
    }
    push(c, m, c.ebx)?;
    c.ebx = low(c.ebx, m.u8(c.edx.wrapping_add(0x1120))?);
    logic8(c, c.ebx as u8);
    if c.ebx as u8 != 0 {
        c.edx = m.u32(0x004c_f77c)?;
        logic_flags(c, c.edx);
        if c.edx != 0 {
            c.eax = logic(c, c.ecx & 0xffff);
            cmp(c, c.eax, 0x10);
            if c.eax < 0x10 {
                c.eax = imul(c, c.eax, 0x88);
                let at = c.eax.wrapping_add(c.edx).wrapping_add(0x7c);
                c.ebx = m.u32(at)?;
                cmp(c, c.ebx, NONE);
                c.eax = at;
                if c.ebx != NONE {
                    return m.call(c, 0x6_96d0, 0x5_4e4b);
                }
            }
            no(c);
        }
    }
    c.ebx = pop(c, m)?;
    m.ret(c, 0)
}

/// `0x54e60(esi = player index)`: the player datum of a valid player.
fn player_datum(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x5_4e60 {
        c.eax = low(c.eax, m.u8(ENABLED)?);
        push(c, m, c.edi)?;
        c.edi = logic(c, 0);
        logic8(c, c.eax as u8);
        if c.eax as u8 != 0 && flag(c, m, Low::Al, STARTED)? {
            c.ecx = c.esi;
            return m.call(c, 0x5_4df0, 0x5_4e7c);
        }
        c.eax = c.edi;
    } else {
        logic8(c, c.eax as u8);
        if c.eax as u8 == 0 {
            c.eax = c.edi;
        } else {
            c.ecx = m.u32(PLAYER_DATA)?;
            c.eax = logic(c, NONE);
            cmp(c, c.esi, NONE);
            if c.esi != NONE {
                c.eax = m.u32(c.ecx.wrapping_add(0x24))?;
                c.edx = m.u32(c.ecx.wrapping_add(0x44))?;
                c.eax = imul(c, c.eax, c.esi);
                c.eax = m.u16(c.eax.wrapping_add(c.edx))? as i16 as u32;
                c.eax = shl(c, c.eax, 16);
                c.eax = logic(c, c.eax | c.esi);
            }
            c.edx = m.u32(c.ecx.wrapping_add(0x44))?;
            c.eax = logic(c, c.eax & 0xffff);
            c.eax = imul(c, c.eax, 0x21c);
            c.eax = add(c, c.eax, c.edx);
        }
    }
    c.edi = pop(c, m)?;
    m.ret(c, 0)
}

/// `0x54ec0()`.
fn in_session(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    if ready_false(c, m)? {
        c.eax = m.u32(LIFECYCLE)?;
        logic_flags(c, c.eax);
        set_al(c, u8::from(c.eax != 0));
    }
    m.ret(c, 0)
}

/// `0x54ef0()`.
fn in_lobby(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    if ready_false(c, m)? {
        let state = m.u32(LIFECYCLE)?;
        cmp(c, state, 1);
        set_al(c, u8::from(state == 1));
    }
    m.ret(c, 0)
}

/// `0x54f20()`.
fn session_kind(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    if ready_zero(c, m)? {
        c.eax = m.u32(SESSION_KIND)?;
    }
    m.ret(c, 0)
}

/// `0x54f40(player)`: the muting word above the muted word.
fn player_mute_masks(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x5_4f40 {
        if !ready_zero(c, m)? {
            return m.ret(c, 4);
        }
        c.eax = arg(c, m, 4)?;
        push(c, m, c.eax)?;
        return m.call(c, 0x5_4b70, 0x5_4f60);
    }
    c.edx = logic(c, 0);
    c.ecx = logic(c, 0);
    cmp(c, c.eax, NONE);
    if c.eax != NONE {
        let offset = c.eax.wrapping_mul(2);
        c.ecx = u32::from(m.u16(MUTES.wrapping_add(offset))?);
        c.edx = u32::from(m.u16(MUTED_BY.wrapping_add(offset))?);
    }
    c.eax = shl(c, c.edx & 0xffff, 16);
    c.ecx &= 0xffff;
    c.eax = logic(c, c.eax | c.ecx);
    m.ret(c, 4)
}

/// `0x54f90(user)`.
fn mail_state(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    if ready_zero(c, m)? {
        c.eax = arg(c, m, 4)?;
        c.eax = m.u32(MAIL.wrapping_add(c.eax.wrapping_mul(4)))?;
    }
    m.ret(c, 4)
}

/// `0x54fc0(ecx = user, state)`.
fn set_mail_state(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    if ready(c, m, Low::Al)? {
        c.eax = arg(c, m, 4)?;
        m.set_u32(MAIL.wrapping_add(c.ecx.wrapping_mul(4)), c.eax)?;
    }
    m.ret(c, 4)
}

/// `0x55060(esi = buffer, format, ...)`: a bounded `vsnprintf`.
fn format_name(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x5_5060 {
        c.ecx = arg(c, m, 4)?;
        c.eax = c.esp.wrapping_add(8);
        push(c, m, c.eax)?;
        push(c, m, c.ecx)?;
        push(c, m, 0x7f)?;
        push(c, m, c.esi)?;
        return m.call(c, 0x32_1980, 0x5_5072);
    }
    c.esp = add(c, c.esp, 0x10);
    m.set_u8(c.esi.wrapping_add(0x7f), 0)?;
    c.eax = c.esi;
    m.ret(c, 0)
}

// The observer.

/// `0x56b70(esi = observer)`: the in-game or out-of-game passes.
fn observer_update(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    let (target, resume) = match pc {
        0x5_6b70 => {
            let active = m.u8(c.esi)?;
            sub_flags(c, active.into(), 0, 8);
            if active == 0 || !flag(c, m, Low::Al, ENABLED)? {
                return m.ret(c, 0);
            }
            let started = flag(c, m, Low::Dl, STARTED)?;
            c.ecx = m.u32(LIFECYCLE)?;
            if !started {
                return m.ret(c, 0);
            }
            cmp(c, c.ecx, 1);
            set_al(c, u8::from(c.ecx == 1));
            logic8(c, c.eax as u8);
            if c.ecx == 1 {
                (0x5_6f60, 0x5_6b9e)
            } else {
                logic8(c, c.edx as u8);
                cmp(c, c.ecx, 2);
                if c.ecx != 2 {
                    cmp(c, c.ecx, 3);
                    if c.ecx != 3 {
                        return m.ret(c, 0);
                    }
                }
                (0x5_7960, 0x5_6bc5)
            }
        }
        0x5_6b9e => (0x5_7080, 0x5_6ba4),
        0x5_6ba4 => (0x5_7360, 0x5_6baa),
        0x5_6baa => (0x5_77d0, 0x5_6bb0),
        _ => return m.ret(c, 0),
    };
    push(c, m, c.esi)?;
    m.call(c, target, resume)
}

/// `0x56bd0(eax = observer, ecx = player)`: the player's in-game mask.
fn in_game_mask(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x5_6bd0 => {
            push(c, m, c.esi)?;
            c.esi = c.ecx;
            c.ecx = low(c.ecx, m.u8(c.eax)?);
            push(c, m, c.edi)?;
            c.edi = logic(c, 0);
            logic8(c, c.ecx as u8);
            if c.ecx as u8 != 0 && ready(c, m, Low::Al)? {
                let state = m.u32(LIFECYCLE)?;
                cmp(c, state, 1);
                set_al(c, u8::from(state == 1));
                logic8(c, c.eax as u8);
                if state == 1 {
                    c.ecx = c.esi;
                    return m.call(c, 0x5_4df0, 0x5_6c03);
                }
            }
        }
        0x5_6c03 => {
            logic8(c, c.eax as u8);
            if c.eax as u8 != 0 {
                return m.call(c, 0x5_4e60, 0x5_6c0c);
            }
        }
        0x5_6c0c => {
            logic_flags(c, c.eax);
            if c.eax != 0 {
                c.eax = c.esi;
                return m.call(c, 0x5_89e0, 0x5_6c17);
            }
        }
        0x5_6c17 => {
            logic8(c, c.eax as u8);
            if c.eax as u8 == 0 {
                push(c, m, c.esi)?;
                c.ecx = OBSERVER;
                return m.call(c, 0x5_6dd0, 0x5_6c26);
            }
            let active = flag(c, m, Low::Dl, OBSERVER)?;
            let offset = c.esi.wrapping_mul(4);
            c.ecx = logic(c, 0);
            logic8(c, c.edx as u8);
            if active {
                c.ecx = m.u32(0x0052_710c_u32.wrapping_add(offset))?;
            }
            c.eax = logic(c, 0);
            logic8(c, c.edx as u8);
            if active {
                c.eax = m.u32(0x0052_714c_u32.wrapping_add(offset))?;
            }
            c.edi = pop(c, m)?;
            c.eax = logic(c, c.eax | c.ecx);
            c.esi = pop(c, m)?;
            return m.ret(c, 0);
        }
        _ => {
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            return m.ret(c, 0);
        }
    }
    c.eax = c.edi;
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

/// `0x56dd0(ecx = observer, player)`: the dead players' mask.
fn dead_mask(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    let active = flag(c, m, Low::Dl, c.ecx)?;
    c.eax = logic(c, 0);
    logic8(c, c.edx as u8);
    if active {
        c.eax = arg(c, m, 4)?;
        c.eax = m.u32(c.ecx.wrapping_add(c.eax.wrapping_mul(4)).wrapping_add(0x84))?;
    }
    m.ret(c, 4)
}

/// `0x56f60(observer)`: plays the death gurgle to team-mates of players who
/// died recently. ESI walks the victims, EBX the listeners.
fn death_gurgles(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x5_6f60 => {
            push(c, m, c.ecx)?;
            c.eax = low(c.eax, m.u8(ENABLED)?);
            for value in [c.ebx, c.ebp, c.esi, c.edi] {
                push(c, m, value)?;
            }
            c.edi = logic(c, 0);
            logic8(c, c.eax as u8);
            if c.eax as u8 != 0 && flag(c, m, Low::Al, STARTED)? {
                return m.call(c, 0x5_3de0, 0x5_6f7e);
            }
            m.call(c, 0x5_4d20, 0x5_6f8d)
        }
        0x5_6f7e => {
            logic_flags(c, c.eax);
            if c.eax != 0 {
                c.edi = m.u32(c.eax.wrapping_add(0x10d0))?;
            }
            m.call(c, 0x5_4d20, 0x5_6f8d)
        }
        0x5_6f8d => {
            c.ebp = arg(c, m, 0x18)?;
            c.esi = logic(c, 0);
            set_arg(c, m, 0x10, c.eax)?;
            c.ebp = add(c, c.ebp, 0x148);
            victim(c, m)
        }
        0x5_6fc4 => {
            logic8(c, c.eax as u8);
            if c.eax as u8 != 0 {
                c.eax = c.esi;
                return m.call(c, 0x5_89e0, 0x5_6fd3);
            }
            next_victim(c, m)
        }
        0x5_6fd3 => {
            logic8(c, c.eax as u8);
            if c.eax as u8 != 0 {
                return next_victim(c, m);
            }
            c.eax = m.u32(GAME_TIME)?;
            c.edx = m.u32(c.eax.wrapping_add(8))?;
            c.ecx = m.u32(c.ebp)?;
            load_ss(c, 1, m.u32(0x0044_ae90)?);
            let Some(flags) = compare_age(c, m, c.ecx, [0x5_6ff0, 0x5_6ff4, 0x5_6ff9])? else {
                return Ok(TransferAbi::fault(0));
            };
            // `jbe`: CF or ZF.
            if flags & 0x41 != 0 {
                return next_victim(c, m);
            }
            c.ebx = logic(c, 0);
            listener(c, m)
        }
        0x5_701c => {
            logic8(c, c.eax as u8);
            if c.eax as u8 != 0 {
                c.eax = c.esi;
                c.ecx = c.ebx;
                return m.call(c, 0x5_7270, 0x5_7029);
            }
            next_listener(c, m)
        }
        0x5_7029 => {
            logic8(c, c.eax as u8);
            if c.eax as u8 != 0 {
                push(c, m, c.esi)?;
                push(c, m, c.ebx)?;
                return m.call(c, 0x5_3850, 0x5_7034);
            }
            next_listener(c, m)
        }
        0x5_7034 => {
            logic8(c, c.eax as u8);
            if c.eax as u8 == 0 {
                push(c, m, c.ebx)?;
                push(c, m, c.esi)?;
                return m.call(c, 0x5_3850, 0x5_703f);
            }
            next_listener(c, m)
        }
        0x5_703f => {
            logic8(c, c.eax as u8);
            if c.eax as u8 == 0 {
                c.edx = arg(c, m, 0x18)?;
                push(c, m, c.edx)?;
                c.ecx = 2;
                return m.call(c, 0x5_74e0, 0x5_7052);
            }
            next_listener(c, m)
        }
        _ => next_listener(c, m),
    }
}

fn victim(c: &mut CpuAbi, m: &mut Guest) -> Out {
    loop {
        c.ecx = c.esi;
        c.eax = shl(c, 1, c.ecx);
        logic_flags(c, c.edi & c.eax);
        if c.edi & c.eax != 0 {
            c.ecx = arg(c, m, 0x10)?;
            logic_flags(c, c.ecx & c.eax);
            if c.ecx & c.eax == 0 {
                c.ecx = c.esi;
                return m.call(c, 0x5_4df0, 0x5_6fc4);
            }
        }
        if !step_victim(c) {
            return gurgles_done(c, m);
        }
    }
}

fn step_victim(c: &mut CpuAbi) -> bool {
    c.esi = inc(c, c.esi);
    c.ebp = add(c, c.ebp, 4);
    cmp(c, c.esi, 0x10);
    (c.esi as i32) < 0x10
}

fn next_victim(c: &mut CpuAbi, m: &mut Guest) -> Out {
    if step_victim(c) {
        victim(c, m)
    } else {
        gurgles_done(c, m)
    }
}

fn gurgles_done(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.ecx = pop(c, m)?;
    m.ret(c, 4)
}

fn listener(c: &mut CpuAbi, m: &mut Guest) -> Out {
    loop {
        c.ecx = c.ebx;
        c.eax = shl(c, 1, c.ecx);
        logic_flags(c, c.edi & c.eax);
        if c.edi & c.eax != 0 {
            c.ecx = arg(c, m, 0x10)?;
            logic_flags(c, c.ecx & c.eax);
            if c.ecx & c.eax != 0 {
                c.ecx = c.ebx;
                return m.call(c, 0x5_4df0, 0x5_701c);
            }
        }
        if !step_listener(c) {
            m.set_u32(c.ebp, 0)?;
            return next_victim(c, m);
        }
    }
}

fn step_listener(c: &mut CpuAbi) -> bool {
    c.ebx = inc(c, c.ebx);
    cmp(c, c.ebx, 0x10);
    (c.ebx as i32) < 0x10
}

fn next_listener(c: &mut CpuAbi, m: &mut Guest) -> Out {
    if step_listener(c) {
        return listener(c, m);
    }
    m.set_u32(c.ebp, 0)?;
    next_victim(c, m)
}

/// The signed team bytes of members EDI and ESI in the records at EBX agree.
/// EAX takes `first`'s and ECX `second`'s.
fn same_team(c: &mut CpuAbi, m: &mut Guest, first: u32, second: u32) -> Result<bool, GuestFault> {
    c.eax = m.u8(first)? as i8 as u32;
    cmp(c, c.eax, NONE);
    c.ecx = m.u8(second)? as i8 as u32;
    if c.eax == NONE {
        return Ok(false);
    }
    cmp(c, c.ecx, NONE);
    if c.ecx == NONE {
        return Ok(false);
    }
    cmp(c, c.eax, c.ecx);
    Ok(c.eax == c.ecx)
}

/// `0x57270(eax = a, ecx = b)`: both present, only `b` or neither local, and
/// the game lets them talk.
fn players_can_team_chat(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x5_7270 => {
            c.esp = sub_register(c, c.esp, 8);
            for value in [c.ebx, c.ebp, c.esi, c.edi] {
                push(c, m, value)?;
            }
            c.edi = c.eax;
            c.eax = low(c.eax, m.u8(ENABLED)?);
            c.ebx = logic(c, 0);
            logic8(c, c.eax as u8);
            c.esi = c.ecx;
            m.set_u8(c.esp.wrapping_add(0x13), 0)?;
            if c.eax as u8 != 0 && flag(c, m, Low::Al, STARTED)? {
                return m.call(c, 0x5_3de0, 0x5_7299);
            }
            m.call(c, 0x5_4d20, 0x5_72a8)
        }
        0x5_7299 => {
            logic_flags(c, c.eax);
            if c.eax != 0 {
                c.ebx = c.eax.wrapping_add(0x10d4);
            }
            m.call(c, 0x5_4d20, 0x5_72a8)
        }
        0x5_72a8 => {
            set_arg(c, m, 0x14, c.eax)?;
            c.eax = low(c.eax, m.u8(ENABLED)?);
            c.ebp = logic(c, 0);
            logic8(c, c.eax as u8);
            if c.eax as u8 != 0 && flag(c, m, Low::Al, STARTED)? {
                return m.call(c, 0x5_3de0, 0x5_72c5);
            }
            team_pair(c, m)
        }
        0x5_72c5 => {
            logic_flags(c, c.eax);
            if c.eax != 0 {
                c.ebp = m.u32(c.eax.wrapping_add(0x10d0))?;
            }
            team_pair(c, m)
        }
        0x5_72fa => {
            logic8(c, c.eax as u8);
            if c.eax as u8 != 0 {
                return m.call(c, 0x5_3d90, 0x5_7303);
            }
            team_chat(c, m, true)
        }
        0x5_7303 => {
            logic8(c, c.eax as u8);
            if c.eax as u8 != 0 {
                push(c, m, c.esi)?;
                return m.call(c, 0x19_2950, 0x5_730d);
            }
            c.esi = imul(c, c.esi, MEMBER);
            c.edi = imul(c, c.edi, MEMBER);
            let records = c.ebx.wrapping_add(0x124);
            let same = same_team(c, m, c.esi.wrapping_add(records), c.edi.wrapping_add(records))?;
            team_chat(c, m, same)
        }
        0x5_730d => {
            logic8(c, c.eax as u8);
            if c.eax as u8 != 0 {
                return team_chat(c, m, false);
            }
            push(c, m, c.edi)?;
            m.call(c, 0x19_2950, 0x5_7317)
        }
        _ => {
            let clear = c.eax as u8 == 0;
            logic8(c, c.eax as u8);
            team_chat(c, m, clear)
        }
    }
}

/// `sub r32, imm`.
fn sub_register(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    cmp(c, a, b);
    a.wrapping_sub(b)
}

fn team_pair(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.ecx = c.esi;
    c.edx = shl(c, 1, c.ecx);
    logic_flags(c, c.ebp & c.edx);
    if c.ebp & c.edx != 0 {
        c.ecx = c.edi;
        c.eax = shl(c, 1, c.ecx);
        logic_flags(c, c.ebp & c.eax);
        if c.ebp & c.eax != 0 {
            c.ecx = arg(c, m, 0x14)?;
            logic_flags(c, c.ecx & c.edx);
            if c.ecx & c.edx != 0 {
                logic_flags(c, c.ecx & c.eax);
                if c.ecx & c.eax == 0 {
                    return m.call(c, 0x5_3d40, 0x5_72fa);
                }
            }
        }
    }
    team_chat(c, m, false)
}

fn team_chat(c: &mut CpuAbi, m: &mut Guest, allowed: bool) -> Out {
    if allowed {
        m.set_u8(c.esp.wrapping_add(0x13), 1)?;
    }
    set_al(c, m.u8(c.esp.wrapping_add(0x13))?);
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 8);
    m.ret(c, 0)
}

/// `0x574e0(ecx = effect, listener)`: tail-calls `0x57530` with the tag from
/// the globals' effect block.
fn headset_effect(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    c.eax = m.u32(0x004e_034c)?;
    c.edx = m.u32(c.eax.wrapping_add(0x16c))?;
    c.eax = m.u32(0x004e_3b44)?;
    c.edx = logic(c, c.edx & 0xffff);
    c.edx = shl(c, c.edx, 4);
    c.edx = m.u32(c.edx.wrapping_add(c.eax).wrapping_add(8))?;
    c.eax = m.u32(c.edx.wrapping_add(0xc))?;
    let count = m.u32(c.eax.wrapping_add(0x90))?;
    cmp(c, c.ecx, count);
    if (c.ecx as i32) < count as i32 {
        c.eax = m.u32(c.eax.wrapping_add(0x94))?;
        c.eax = m.u32(c.eax.wrapping_add(c.ecx.wrapping_mul(8)).wrapping_add(4))?;
        cmp(c, c.eax, NONE);
        if c.eax != NONE {
            set_arg(c, m, 4, c.eax)?;
            return Ok(TransferAbi::jump(0x5_7530));
        }
    }
    m.ret(c, 4)
}

/// `0x57b60(eax = a, ecx = b)`: 1 when not in game, else whether both members
/// share a team.
fn destination_out_of_game(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x5_7b60 => {
            push(c, m, c.esi)?;
            c.esi = c.eax;
            c.eax = low(c.eax, m.u8(ENABLED)?);
            logic8(c, c.eax as u8);
            push(c, m, c.edi)?;
            c.edi = c.ecx;
            let mut in_game = c.eax as u8 != 0 && flag(c, m, Low::Al, STARTED)?;
            if in_game {
                let state = m.u32(LIFECYCLE)?;
                cmp(c, state, 3);
                in_game = state == 3;
            }
            if !in_game {
                c.edi = pop(c, m)?;
                c.eax = 1;
                c.esi = pop(c, m)?;
                return m.ret(c, 0);
            }
            push(c, m, c.ebx)?;
            c.ebx = logic(c, 0);
            m.call(c, 0x5_3de0, 0x5_7b95)
        }
        0x5_7b95 => {
            logic_flags(c, c.eax);
            if c.eax != 0 {
                c.ebx = c.eax.wrapping_add(0x10d4);
            }
            c.eax = low(c.eax, m.u8(ENABLED)?);
            push(c, m, c.ebp)?;
            c.ebp = logic(c, 0);
            logic8(c, c.eax as u8);
            if c.eax as u8 != 0 && flag(c, m, Low::Al, STARTED)? {
                return m.call(c, 0x5_3de0, 0x5_7bb9);
            }
            pair_destination(c, m)
        }
        _ => {
            logic_flags(c, c.eax);
            if c.eax != 0 {
                c.ebp = m.u32(c.eax.wrapping_add(0x10d0))?;
            }
            pair_destination(c, m)
        }
    }
}

fn pair_destination(c: &mut CpuAbi, m: &mut Guest) -> Out {
    let mut same = false;
    c.ecx = c.edi;
    c.eax = shl(c, 1, c.ecx);
    logic_flags(c, c.ebp & c.eax);
    if c.ebp & c.eax != 0 {
        c.ecx = c.esi;
        c.edx = shl(c, 1, c.ecx);
        logic_flags(c, c.ebp & c.edx);
        if c.ebp & c.edx != 0 {
            c.edi = imul(c, c.edi, MEMBER);
            c.esi = imul(c, c.esi, MEMBER);
            let records = c.ebx.wrapping_add(0x124);
            same = same_team(c, m, c.edi.wrapping_add(records), c.esi.wrapping_add(records))?;
        }
    }
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.edi = pop(c, m)?;
    c.eax = if same { 1 } else { logic(c, 0) };
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

/// `0x57c20(eax = a, ecx = observer, b, scope)`: how `a`'s voice reaches `b`:
/// 0 not at all, 1 team, 2 the living and dead apart, 3 proximity. The result
/// lives in the first argument's slot, which retail reuses.
fn destination_in_game(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x5_7c20 => {
            push(c, m, c.ecx)?;
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            c.ebp = arg(c, m, 0x10)?;
            push(c, m, c.esi)?;
            c.esi = c.eax;
            c.eax = low(c.eax, m.u8(ENABLED)?);
            logic8(c, c.eax as u8);
            c.ebx = c.ecx;
            set_arg(c, m, 0x14, 0)?;
            if c.eax as u8 != 0 && flag(c, m, Low::Al, STARTED)? {
                return m.call(c, 0x5_3de0, 0x5_7c53);
            }
            destination_result(c, m)
        }
        0x5_7c53 => {
            logic_flags(c, c.eax);
            if c.eax == 0 {
                return destination_result(c, m);
            }
            push(c, m, c.edi)?;
            c.edi = c.eax.wrapping_add(0x10d4);
            logic_flags(c, c.edi);
            if c.edi == 0 {
                c.edi = pop(c, m)?;
                return destination_result(c, m);
            }
            let active = m.u8(c.ebx)?;
            sub_flags(c, active.into(), 0, 8);
            set_arg(c, m, 0x10, 0)?;
            if active != 0 {
                c.eax = m.u32(c.ebx.wrapping_add(c.esi.wrapping_mul(4)).wrapping_add(4))?;
                set_arg(c, m, 0x10, c.eax)?;
            }
            c.eax = c.esi;
            m.call(c, 0x5_89e0, 0x5_7c86)
        }
        0x5_7c86 => {
            logic8(c, c.eax as u8);
            if c.eax as u8 != 0 {
                c.eax = c.ebp;
                return m.call(c, 0x5_89e0, 0x5_7cb0);
            }
            c.eax = c.ebp;
            m.call(c, 0x5_89e0, 0x5_7c91)
        }
        0x5_7c91 => {
            logic8(c, c.eax as u8);
            if c.eax as u8 != 0 {
                c.eax = c.ebp;
                return m.call(c, 0x5_89e0, 0x5_7cb0);
            }
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            set_arg(c, m, 0x10, 2)?;
            c.eax = arg(c, m, 0x10)?;
            c.ebp = pop(c, m)?;
            c.ebx = pop(c, m)?;
            c.ecx = pop(c, m)?;
            m.ret(c, 8)
        }
        0x5_7cb0 => {
            logic8(c, c.eax as u8);
            if c.eax as u8 == 0 {
                c.edi = pop(c, m)?;
                return destination_result(c, m);
            }
            c.eax = arg(c, m, 0x1c)?;
            c.ebx = 1;
            cmp(c, c.eax, c.ebx);
            if c.eax == c.ebx {
                return m.call(c, 0x5_3d40, 0x5_7cca);
            }
            proximity(c, m)
        }
        0x5_7cca => {
            logic8(c, c.eax as u8);
            if c.eax as u8 != 0 {
                return m.call(c, 0x5_3d90, 0x5_7cd3);
            }
            team_destination(c, m)
        }
        0x5_7cd3 => {
            logic8(c, c.eax as u8);
            if c.eax as u8 != 0 {
                push(c, m, c.esi)?;
                return m.call(c, 0x19_2950, 0x5_7cdd);
            }
            c.esi = imul(c, c.esi, MEMBER);
            let records = c.edi.wrapping_add(0x124);
            c.eax = m.u8(c.esi.wrapping_add(records))? as i8 as u32;
            c.ecx = c.ebp;
            c.ecx = imul(c, c.ecx, MEMBER);
            cmp(c, c.eax, NONE);
            c.ecx = m.u8(c.ecx.wrapping_add(records))? as i8 as u32;
            let mut same = false;
            if c.eax != NONE {
                cmp(c, c.ecx, NONE);
                if c.ecx != NONE {
                    cmp(c, c.eax, c.ecx);
                    same = c.eax == c.ecx;
                }
            }
            if same { team_destination(c, m) } else { proximity(c, m) }
        }
        0x5_7cdd => {
            logic8(c, c.eax as u8);
            if c.eax as u8 != 0 {
                return proximity(c, m);
            }
            push(c, m, c.ebp)?;
            m.call(c, 0x19_2950, 0x5_7ce7)
        }
        _ => {
            logic8(c, c.eax as u8);
            if c.eax as u8 != 0 {
                proximity(c, m)
            } else {
                team_destination(c, m)
            }
        }
    }
}

fn team_destination(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    set_arg(c, m, 0xc, c.ebx)?;
    c.eax = c.ebx;
    c.ebx = pop(c, m)?;
    c.ecx = pop(c, m)?;
    m.ret(c, 8)
}

fn proximity(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.edx = arg(c, m, 0x10)?;
    c.ecx = c.ebp;
    c.ebx = shl(c, c.ebx, c.ecx);
    logic_flags(c, c.edx & c.ebx);
    if c.edx & c.ebx != 0 {
        set_arg(c, m, 0x18, 3)?;
    }
    c.edi = pop(c, m)?;
    destination_result(c, m)
}

fn destination_result(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.eax = arg(c, m, 0x14)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.ecx = pop(c, m)?;
    m.ret(c, 8)
}

/// `0x589e0(eax = player)`: alive, or dead for no more than the grace time.
fn alive_or_wounded(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    let alive = match pc {
        0x5_89e0 => {
            push(c, m, c.ebx)?;
            push(c, m, c.esi)?;
            c.esi = c.eax;
            c.ecx = c.esi;
            c.ebx = low(c.ebx, 0);
            logic8(c, 0);
            return m.call(c, 0x5_4df0, 0x5_89ed);
        }
        0x5_89ed => {
            logic8(c, c.eax as u8);
            if c.eax as u8 != 0 {
                return m.call(c, 0x5_4e60, 0x5_89f6);
            }
            false
        }
        _ => {
            logic_flags(c, c.eax);
            if c.eax == 0 {
                false
            } else {
                let unit = m.u32(c.eax.wrapping_add(0x2c))?;
                cmp(c, unit, NONE);
                let mut alive = true;
                if unit == NONE {
                    c.eax = m.u32(c.eax.wrapping_add(0x30))?;
                    cmp(c, c.eax, NONE);
                    if c.eax != NONE {
                        c.ecx = m.u32(0x004e_0300)?;
                        c.edx = m.u32(c.ecx.wrapping_add(0x44))?;
                        load_ss(c, 1, m.u32(0x0045_dbc0)?);
                        c.eax = logic(c, c.eax & 0xffff);
                        c.eax = c.eax.wrapping_mul(3);
                        let slot = c.edx.wrapping_add(c.eax.wrapping_mul(4)).wrapping_add(8);
                        c.ecx = m.u32(slot)?;
                        c.eax = m.u32(GAME_TIME)?;
                        c.edx = m.u32(c.eax.wrapping_add(8))?;
                        let died = m.u32(c.ecx.wrapping_add(0x2e0))?;
                        let pcs = [0x5_8a33, 0x5_8a37, 0x5_8a3c];
                        let Some(flags) = compare_age(c, m, died, pcs)? else {
                            return Ok(TransferAbi::fault(0));
                        };
                        // `jb`: CF.
                        alive = flags & 1 == 0;
                    }
                }
                alive
            }
        }
    };
    c.esi = pop(c, m)?;
    if alive {
        set_al(c, 1);
    } else {
        set_al(c, c.ebx as u8);
    }
    c.ebx = pop(c, m)?;
    m.ret(c, 0)
}

#[cfg(test)]
mod tests;
