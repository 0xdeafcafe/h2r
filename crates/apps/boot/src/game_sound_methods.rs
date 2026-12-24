//! The game sound layer between the game and the sound manager: its setup,
//! impulse sound requests, script and object looping sounds, sound owner
//! callbacks, playback rows and the deterministic permutation bits. These are
//! the bodies with no x87 or rounding SSE work. Each runs natively with
//! retail's registers, flags, stack bytes and calls, in retail's order, so a
//! memory fault leaves the state retail would.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{fnv32, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, inc_flags, logic_flags, sub_flags};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

#[cfg(test)]
mod tests;

pub(crate) const FEATURE: &str = "host:game_sound";
pub(crate) const NAME: &str = "Game sound";

/// The game sound globals and state.
const GLOBALS: u32 = 0x004e_d28c;
const STATE: u32 = 0x004e_d288;
/// The game state arena's base, fill and checksum.
const ARENA: u32 = 0x004e_6080;
const ARENA_SIZE: u32 = 0x004e_6084;
const ARENA_CHECKSUM: u32 = 0x004e_608c;
/// The tag instance table and the current game's tag globals.
const TAGS: u32 = 0x004e_3b44;
const GESTALT: u32 = 0x0051_ebd4;
/// The deterministic permutation bits, their storage and their allocation.
const BITS: u32 = 0x0051_e9ec;
const STORAGE: u32 = 0x0051_e9f0;
const ALLOCATION: u32 = 0x0051_e9f4;
/// `'snd!'`.
const SOUND_GROUP: u32 = 0x736e_6421;
/// The owner callback tables of an impulse sound.
const OWNER_LINKED: u32 = 0x0044_4b1c;
const OWNER_UNLINKED: u32 = 0x0044_4afc;
const OWNER_ANNOUNCER: u32 = 0x0044_4b7c;
const NONE: u32 = u32::MAX;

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

const fn port(entry: u32, len: usize, hash: u32, resumes: &'static [u32], calls: &'static [u32], run: Body) -> Port {
    Port { entry, len, hash, resumes, calls, run }
}

#[rustfmt::skip]
static PORTS: &[Port] = &[
    port(0x18_87d0, 123, 0x5062_12d2, &[0x18_87e4, 0x18_8803, 0x18_8841], &[0x16_b5f0, 0x16_3ba0], initialize),
    port(0x18_8940, 50, 0x9b41_964e, &[0x18_8959], &[0x18_89d0], dispose_from_old_map),
    port(0x18_8f90, 114, 0xa960_7be8, &[0x18_8fa3], &[0x16_b840], attach_loop),
    port(0x18_9060, 86, 0x3667_9da1, &[0x18_907e, 0x18_9087, 0x18_90ad], &[0x18_92a0, 0x18_9010, 0x18_9340], object_impulse),
    port(0x18_90c0, 265, 0xca4a_d0dd, &[0x18_90ea, 0x18_910d, 0x18_9169, 0x18_917e, 0x18_918e, 0x18_91ac],
        &[0x18_d4f0, 0x18_92a0, 0x18_c3b0, 0x18_d5b0, 0x18_9010, 0x18_9fe0], attached_sound),
    port(0x18_91d0, 54, 0x610b_52b1, &[0x18_91e3, 0x18_91ff], &[0x0b_8d30, 0x18_90c0], marker_sound),
    port(0x18_9210, 131, 0x3605_0728, &[0x18_9226, 0x18_9250, 0x18_9279, 0x18_928b],
        &[0x0b_8d30, 0x18_8dd0, 0x0b_a300, 0x18_9400], unattached_object_sound),
    port(0x18_95f0, 89, 0x8d2b_33f5, &[0x18_9641], &[0x18_9fe0], unattached_new),
    port(0x18_9650, 110, 0xc4f7_83b7, &[0x18_9697, 0x18_96b4], &[0x18_d5b0, 0x18_9fe0], unattached_sound),
    port(0x18_96c0, 70, 0xa5fd_6196, &[0x18_9700], &[0x18_9fe0], unspatialized_new),
    port(0x18_9710, 74, 0x1ac6_13ab, &[0x18_9754], &[0x18_9fe0], announcer_new),
    port(0x18_9a50, 198, 0xb114_543d, &[0x18_9a98, 0x18_9ab4, 0x18_9ae8, 0x18_9b02],
        &[0x0b_8d30, 0x18_90c0, 0x18_d5b0, 0x18_9fe0], scripted_trigger),
    port(0x18_a380, 87, 0x5f03_5b13, &[0x18_a3c0], &[0x12_6360], scripted_stop),
    port(0x18_a3e0, 65, 0x562f_a607, &[0x18_a413], &[0x12_5f10], foley_predict),
    port(0x18_a430, 158, 0x9167_f763, &[0x18_a45b, 0x18_a465, 0x18_a46d, 0x18_a480, 0x18_a48b, 0x18_a499],
        &[0x18_a4d0, 0x18_d3d0, 0x18_d360, 0x18_a600, 0x18_a5a0, 0x18_d290], scripted_loop_start),
    port(0x18_a4d0, 95, 0xc384_f416, &[0x18_a4db, 0x18_a50e], &[0x18_d1c0], scripted_loop_stop),
    port(0x18_a530, 101, 0x3d51_6fe3, &[0x18_a53b, 0x18_a56f], &[0x18_d1c0], scripted_loop_stop_now),
    port(0x18_a6c0, 90, 0xe93b_9ac9, &[0x18_a6d3], &[0x16_b840], impact_loop),
    port(0x18_a750, 90, 0x52da_b53e, &[0x18_a763], &[0x16_b840], effect_loop),
    port(0x18_c6a0, 116, 0xed21_e9ad, &[0x18_c6bc, 0x18_c70d], &[0x0b_adc0, 0x18_c720], notify_object),
    port(0x18_c8c0, 71, 0x5406_2399, &[0x18_c8da, 0x18_c903], &[0x0b_adc0, 0x0d_0dc0], object_stopped),
    port(0x18_c910, 73, 0x831b_64d7, &[0x18_c92a], &[0x18_c8c0], scripted_stopped),
    port(0x18_ca20, 149, 0xe98e_b39b, &[0x18_ca83, 0x18_caab], &[0x0b_adc0, 0x10_e480], lipsync),
    port(0x18_d090, 220, 0xddd2_a2f0, &[], &[0x21_94a0], playback_definition),
    // 205 bytes with the padding its first jump skips.
    port(0x18_d1c0, 205, 0x1dc0_a4f4, &[0x18_d1d0], &[0x16_bc00], sound_index),
    port(0x18_d4b0, 57, 0xbf3f_6184, &[0x18_d4e1], &[0x18_d4f0], spatialization_mode),
    port(0x20_aee0, 105, 0x75aa_8fc6, &[0x20_af16, 0x20_af2e, 0x20_af39], &[0x16_3ba0, 0x33_12cc, 0x2d_1d3e],
        deterministic_initialize),
    port(0x20_af50, 58, 0xa979_001b, &[0x20_af62, 0x20_af6b], &[0x33_12fa, 0x2d_1d3e], deterministic_dispose),
    port(0x20_af90, 18, 0xcc22_581a, &[], &[], deterministic_new_map),
    port(0x20_afb0, 154, 0xc29c_7eb6, &[0x20_aff6], &[0x21_9430], get_permutation_state),
    port(0x20_b050, 172, 0xa9c1_f204, &[0x20_b099], &[0x21_9430], set_permutation_state),
    port(0x20_b140, 634, 0xd295_a34f, &[0x20_b19d, 0x20_b1e0, 0x20_b2b2, 0x20_b390],
        &[0x21_9430, 0x13_e3c0, 0x21_9110, 0x20_b100], pick_permutation),
    port(0x20_b5c0, 148, 0xceb5_3985, &[0x20_b600, 0x20_b612], &[0x21_9430, 0x13_e3c0], sound_delayed),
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
            .ok_or_else(|| anyhow::anyhow!("unknown game sound method at {entry:#x}"))?;
        ensure!(
            dispatch.override_name(entry).is_none() && !port.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate game sound method at {entry:#x}"
        );
        ensure!(fnv32(x.bytes_at(entry, port.len)?) == port.hash, "unexpected game sound method at {entry:#x}");
        let run = port.run;
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| run(cpu, &mut ctx.memory(), entry));
        if !port.resumes.is_empty() {
            dispatch.implement_resumes(entry, port.resumes, move |cpu, ctx, pc| run(cpu, &mut ctx.memory(), pc));
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

// Integer and move effects.

const CF: u32 = 1;
const DF: u32 = 0x400;
const OF: u32 = 0x800;
const STATUS: u32 = 0x8d5;

fn at(base: u32, offset: u32) -> u32 {
    base.wrapping_add(offset)
}

/// `[esp + offset]`.
fn stack(c: &CpuAbi, m: &Guest, offset: u32) -> Result<u32, GuestFault> {
    m.u32(at(c.esp, offset))
}

fn store(c: &CpuAbi, m: &mut Guest, offset: u32, value: u32) -> Step {
    m.set_u32(at(c.esp, offset), value)
}

fn low8(reg: u32, byte: u8) -> u32 {
    reg & !0xff | u32::from(byte)
}

fn low16(reg: u32, word: u16) -> u32 {
    reg & !0xffff | u32::from(word)
}

fn sx16(word: u16) -> u32 {
    word as i16 as u32
}

fn logic(c: &mut CpuAbi, v: u32) -> u32 {
    logic_flags(c, v);
    v
}

/// A byte's logic flags: those of its sign extension.
fn logic8(c: &mut CpuAbi, v: u8) -> u8 {
    logic_flags(c, v as i8 as u32);
    v
}

fn zero(c: &mut CpuAbi) -> u32 {
    logic(c, 0)
}

/// `or reg, -1`.
fn minus_one(c: &mut CpuAbi) -> u32 {
    logic(c, NONE)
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

fn sub_esp(c: &mut CpuAbi, bytes: u32) {
    c.esp = sub(c, c.esp, bytes);
}

fn add_esp(c: &mut CpuAbi, bytes: u32) {
    c.esp = add(c, c.esp, bytes);
}

fn inc(c: &mut CpuAbi, a: u32) -> u32 {
    inc_flags(c, a);
    a.wrapping_add(1)
}

/// `dec`, which keeps CF.
fn dec_width(c: &mut CpuAbi, a: u32, width: u32) -> u32 {
    let (carry, defined) = (c.eflags & CF, c.eflags_defined & CF);
    sub_flags(c, a, 1, width);
    c.eflags = (c.eflags & !CF) | carry;
    c.eflags_defined = (c.eflags_defined & !CF) | defined;
    a.wrapping_sub(1)
}

fn dec(c: &mut CpuAbi, a: u32) -> u32 {
    dec_width(c, a, 32)
}

/// A shift's flags over `result`'s: OF is defined only for a count of one.
fn shifted(c: &mut CpuAbi, carry: u32, overflow: u32, count: u32) {
    c.eflags = (c.eflags & !(CF | OF)) | carry;
    c.eflags_defined |= CF;
    if count == 1 {
        c.eflags |= overflow << 11;
        c.eflags_defined |= OF;
    } else {
        c.eflags_defined &= !OF;
    }
}

/// `shl`; a zero count leaves the flags.
fn shl(c: &mut CpuAbi, value: u32, count: u32) -> u32 {
    let count = count & 31;
    if count == 0 {
        return value;
    }
    let (result, carry) = (value << count, (value >> (32 - count)) & 1);
    logic_flags(c, result);
    shifted(c, carry, (result >> 31) ^ carry, count);
    result
}

/// `shr` by a fixed count of 1 to 31.
fn shr(c: &mut CpuAbi, value: u32, count: u32) -> u32 {
    let result = value >> count;
    logic_flags(c, result);
    shifted(c, (value >> (count - 1)) & 1, value >> 31, count);
    result
}

/// `sar` by a fixed count of 1 to 31.
fn sar(c: &mut CpuAbi, value: u32, count: u32) -> u32 {
    let result = ((value as i32) >> count) as u32;
    logic_flags(c, result);
    shifted(c, (value >> (count - 1)) & 1, 0, count);
    result
}

/// The multi-operand `imul`: only CF and OF are defined.
fn imul(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    let product = i64::from(a as i32) * i64::from(b as i32);
    let cut = i64::from(product as i32) != product;
    c.eflags = (c.eflags & !STATUS) | if cut { CF | OF } else { 0 };
    c.eflags_defined = (c.eflags_defined & !STATUS) | CF | OF;
    product as u32
}

/// `and reg, 0xffff; shl reg, 4`: a tag's row offset.
fn tag_offset(c: &mut CpuAbi, tag: u32) -> u32 {
    let index = logic(c, tag & 0xffff);
    shl(c, index, 4)
}

/// `op byte [address], operand`: a fault on either access leaves the flags.
fn byte_op(c: &mut CpuAbi, m: &mut Guest, address: u32, op: impl FnOnce(u8) -> u8) -> Step {
    let result = op(m.u8(address)?);
    m.set_u8(address, result)?;
    logic8(c, result);
    Ok(())
}

fn or8(c: &mut CpuAbi, m: &mut Guest, address: u32, bits: u8) -> Step {
    byte_op(c, m, address, |v| v | bits)
}

fn and8(c: &mut CpuAbi, m: &mut Guest, address: u32, mask: u8) -> Step {
    byte_op(c, m, address, |v| v & mask)
}

/// `test byte [address], mask`.
fn test8(c: &mut CpuAbi, m: &Guest, address: u32, mask: u8) -> Result<bool, GuestFault> {
    let value = m.u8(address)? & mask;
    Ok(logic8(c, value) != 0)
}

fn step(c: &CpuAbi) -> u32 {
    if c.eflags & DF != 0 { 4_u32.wrapping_neg() } else { 4 }
}

fn rep_movsd(c: &mut CpuAbi, m: &mut Guest) -> Step {
    while c.ecx != 0 {
        let value = m.u32(c.esi)?;
        m.set_u32(c.edi, value)?;
        c.esi = at(c.esi, step(c));
        c.edi = at(c.edi, step(c));
        c.ecx -= 1;
    }
    Ok(())
}

/// `movss xmm0, [address]`.
fn load_ss(c: &mut CpuAbi, m: &Guest, address: u32) -> Step {
    let value = m.u32(address)?;
    c.xmm[0] = [0; 16];
    c.xmm[0][..4].copy_from_slice(&value.to_le_bytes());
    Ok(())
}

/// `movss [address], xmm0`.
fn store_ss(c: &CpuAbi, m: &mut Guest, address: u32) -> Step {
    let [a, b, d, e, ..] = c.xmm[0];
    m.set_u32(address, u32::from_le_bytes([a, b, d, e]))
}

// Setup and teardown.

fn initialize(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x18_87d0 => {
            push(c, m, c.ecx)?;
            c.ecx = m.u32(0x0051_0c2c)?;
            c.eax = m.u32(c.ecx)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            push(c, m, 0x60cc)?;
            c.edi = c.ecx;
            let allocate = m.u32(c.eax)?;
            return m.call(c, allocate, 0x18_87e4);
        }
        0x18_87e4 => {
            c.esi = c.eax;
            logic_flags(c, c.esi);
            if c.esi != 0 {
                push(c, m, c.ebx)?;
                push(c, m, c.edi)?;
                push(c, m, 0x0045_3be8)?;
                push(c, m, c.esi)?;
                c.ecx = zero(c);
                c.edx = 0x18;
                c.ebx = 0x400;
                return m.call(c, 0x16_b5f0, 0x18_8803);
            }
        }
        0x18_8803 => {
            or8(c, m, at(c.esi, 0x2a), 4)?;
            c.ebx = pop(c, m)?;
        }
        _ => {
            c.edi = pop(c, m)?;
            m.set_u32(STATE, c.esi)?;
            c.esi = pop(c, m)?;
            c.ecx = pop(c, m)?;
            return m.ret(c, 0);
        }
    }
    c.eax = m.u32(ARENA_SIZE)?;
    c.ecx = m.u32(ARENA)?;
    m.set_u32(GLOBALS, c.esi)?;
    c.esi = at(c.eax, c.ecx);
    c.eax = add(c, c.eax, 0x244);
    m.set_u32(ARENA_SIZE, c.eax)?;
    push(c, m, ARENA_CHECKSUM)?;
    c.edi = 4;
    c.eax = at(c.esp, 0xc);
    store(c, m, 0xc, 0x244)?;
    m.call(c, 0x16_3ba0, 0x18_8841)
}

fn dispose_from_old_map(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x18_8940 {
        push(c, m, c.esi)?;
        c.esi = m.u32(GLOBALS)?;
        logic_flags(c, c.esi);
        if c.esi != 0 {
            c.eax = low8(c.eax, m.u8(at(c.esi, 0x29))?);
            if logic8(c, c.eax as u8) != 0 {
                push(c, m, 0)?;
                return m.call(c, 0x18_89d0, 0x18_8959);
            }
        }
    } else {
        c.eax = m.u32(STATE)?;
        m.set_u8(at(c.esi, 0x29), 0)?;
        m.set_u32(at(c.eax, 0x20), 0)?;
        m.set_u32(at(c.eax, 0x24), 0)?;
    }
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

// Object and unattached impulse sounds.

fn object_impulse(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x18_9060 => {
            sub_esp(c, 0x28);
            c.edx = stack(c, m, 0x30)?;
            push(c, m, c.ebp)?;
            c.ebp = stack(c, m, 0x30)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            push(c, m, c.ebp)?;
            push(c, m, c.ebx)?;
            c.esi = at(c.esp, 0x14);
            m.set_u8(at(c.esp, 0x15), 0)?;
            m.call(c, 0x18_92a0, 0x18_907e)
        }
        0x18_907e => {
            c.ecx = c.ebp;
            c.edx = c.ebx;
            m.call(c, 0x18_9010, 0x18_9087)
        }
        0x18_9087 => {
            let linked = logic8(c, c.eax as u8) != 0;
            c.edi = if linked { OWNER_LINKED } else { OWNER_UNLINKED };
            c.eax = stack(c, m, 0x40)?;
            push(c, m, 0)?;
            push(c, m, NONE)?;
            push(c, m, c.eax)?;
            c.ecx = at(c.esp, 0x18);
            push(c, m, c.ecx)?;
            push(c, m, 1)?;
            push(c, m, c.ebx)?;
            c.esi = c.ebp;
            m.call(c, 0x18_9340, 0x18_90ad)
        }
        _ => {
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            add_esp(c, 0x28);
            m.ret(c, 0xc)
        }
    }
}

fn attached_sound(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x18_90c0 => {
            sub_esp(c, 0x84);
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            c.ebp = stack(c, m, 0x90)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.ebx = zero(c);
            c.edi = c.eax;
            push(c, m, c.ebx)?;
            c.eax = at(c.esp, 0x17);
            push(c, m, c.eax)?;
            push(c, m, c.ebp)?;
            m.set_u8(at(c.esp, 0x79), c.ebx as u8)?;
            m.set_u8(at(c.esp, 0x1f), 1)?;
            m.call(c, 0x18_d4f0, 0x18_90ea)
        }
        0x18_90ea => {
            c.ecx = m.u32(at(c.edi, 4))?;
            c.eax = stack(c, m, 0xa4)?;
            c.edx = stack(c, m, 0x9c)?;
            push(c, m, c.ebp)?;
            push(c, m, c.ecx)?;
            c.ecx = stack(c, m, 0xa8)?;
            c.esi = at(c.esp, 0x74);
            m.call(c, 0x18_92a0, 0x18_910d)
        }
        0x18_910d => {
            c.eax = low8(c.eax, m.u8(at(c.esp, 0x13))?);
            c.ecx = m.u32(at(c.edi, 0xc))?;
            load_ss(c, m, at(c.edi, 8))?;
            c.edx = low8(c.edx, c.eax as u8);
            // `shl al, 4`.
            let al = c.eax as u8;
            c.eax = low8(c.eax, logic8(c, al << 4));
            shifted(c, u32::from(al >> 4 & 1), 0, 4);
            c.edx = low8(c.edx, logic8(c, c.edx as u8 & 0xf));
            c.edx = low8(c.edx, logic8(c, c.edx as u8 | c.eax as u8));
            c.eax = NONE;
            store(c, m, 0x3c, c.eax)?;
            m.set_u16(at(c.esp, 0x40), c.eax as u16)?;
            c.eax = low16(c.eax, m.u16(0x0046_86c4)?);
            m.set_u8(at(c.esp, 0x17), c.edx as u8)?;
            c.edx = at(c.esp, 0x14);
            push(c, m, c.edx)?;
            m.set_u16(at(c.esp, 0x46), c.eax as u16)?;
            c.eax = c.esi;
            store(c, m, 0x6c, c.ecx)?;
            c.ecx = m.u32(at(c.edi, 4))?;
            push(c, m, c.eax)?;
            push(c, m, c.ecx)?;
            push(c, m, c.ebp)?;
            m.set_u8(at(c.esp, 0x26), c.ebx as u8)?;
            m.set_u16(at(c.esp, 0x24), c.ebx as u16)?;
            store(c, m, 0x2c, c.ebx)?;
            store_ss(c, m, at(c.esp, 0x28))?;
            m.call(c, 0x18_c3b0, 0x18_9169)
        }
        0x18_9169 => {
            if logic8(c, c.eax as u8) == 0 {
                c.edi = pop(c, m)?;
                c.esi = pop(c, m)?;
                c.ebp = pop(c, m)?;
                c.eax = minus_one(c);
                c.ebx = pop(c, m)?;
                add_esp(c, 0x84);
                return m.ret(c, 0x10);
            }
            c.eax = m.u32(c.edi)?;
            c.edx = c.esi;
            store(c, m, 0x5c, c.ebp)?;
            store(c, m, 0x64, c.edx)?;
            m.call(c, 0x18_d5b0, 0x18_917e)
        }
        0x18_917e => {
            c.edi = m.u32(at(c.edi, 4))?;
            c.ecx = c.ebp;
            c.edx = c.edi;
            store(c, m, 0x58, c.eax)?;
            m.call(c, 0x18_9010, 0x18_918e)
        }
        0x18_918e => {
            let linked = logic8(c, c.eax as u8) != 0;
            store(c, m, 0x60, OWNER_LINKED)?;
            if !linked {
                store(c, m, 0x60, OWNER_UNLINKED)?;
            }
            push(c, m, c.edi)?;
            c.eax = at(c.esp, 0x18);
            m.call(c, 0x18_9fe0, 0x18_91ac)
        }
        _ => {
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            c.ebx = pop(c, m)?;
            add_esp(c, 0x84);
            m.ret(c, 0x10)
        }
    }
}

/// The common head of the two sounds placed on an object's marker.
fn marker_of(c: &mut CpuAbi, m: &mut Guest, frame: u32, marker: u32, resume: u32) -> Out {
    sub_esp(c, frame);
    push(c, m, c.ebx)?;
    push(c, m, 1)?;
    push(c, m, c.eax)?;
    push(c, m, c.esi)?;
    c.ecx = low8(c.ecx, logic8(c, 0));
    c.ebx = at(c.esp, marker);
    m.call(c, 0x0b_8d30, resume)
}

fn marker_sound(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x18_91d0 => marker_of(c, m, 0x70, 0x10, 0x18_91e3),
        0x18_91e3 => {
            c.eax = stack(c, m, 4)?;
            c.ecx = at(c.esp, 0xc);
            push(c, m, c.ecx)?;
            c.edx = at(c.esp, 0x34);
            push(c, m, c.edx)?;
            push(c, m, c.eax)?;
            c.eax = stack(c, m, 0x84)?;
            push(c, m, c.esi)?;
            m.call(c, 0x18_90c0, 0x18_91ff)
        }
        _ => {
            c.ebx = pop(c, m)?;
            add_esp(c, 0x70);
            m.ret(c, 4)
        }
    }
}

fn unattached_object_sound(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x18_9210 => marker_of(c, m, 0x94, 0x34, 0x18_9226),
        0x18_9226 => {
            c.eax = stack(c, m, 0x90)?;
            c.ecx = stack(c, m, 0x88)?;
            c.edx = stack(c, m, 0x8c)?;
            store(c, m, 0xc, c.eax)?;
            c.eax = at(c.esp, 0x64);
            store(c, m, 4, c.ecx)?;
            store(c, m, 8, c.edx)?;
            m.call(c, 0x18_8dd0, 0x18_9250)
        }
        0x18_9250 => {
            c.ecx = m.u32(0x0046_87a4)?;
            c.edx = m.u32(c.ecx)?;
            store(c, m, 0x10, c.eax)?;
            c.eax = m.u32(at(c.ecx, 4))?;
            c.ecx = m.u32(at(c.ecx, 8))?;
            store(c, m, 0x18, c.eax)?;
            store(c, m, 0x1c, c.ecx)?;
            c.eax = at(c.esp, 0x20);
            c.ecx = c.esi;
            store(c, m, 0x14, c.edx)?;
            m.call(c, 0x0b_a300, 0x18_9279)
        }
        0x18_9279 => {
            c.edx = m.u32(at(c.edi, 8))?;
            c.eax = m.u32(at(c.edi, 4))?;
            push(c, m, c.edx)?;
            push(c, m, c.eax)?;
            push(c, m, c.esi)?;
            c.ebx = at(c.esp, 0x10);
            m.call(c, 0x18_9400, 0x18_928b)
        }
        _ => {
            c.ebx = pop(c, m)?;
            add_esp(c, 0x94);
            m.ret(c, 0)
        }
    }
}

fn unattached_new(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x18_95f0 {
        sub_esp(c, 0x58);
        c.eax = zero(c);
        push(c, m, c.esi)?;
        push(c, m, c.edi)?;
        m.set_u8(at(c.esp, 0xa), c.eax as u8)?;
        m.set_u16(at(c.esp, 8), c.eax as u16)?;
        c.esi = c.edx;
        c.ecx = 9;
        c.edi = at(c.esp, 0x14);
        rep_movsd(c, m)?;
        for offset in [0x10, 0x58, 0x54, 0x5c] {
            store(c, m, offset, c.eax)?;
        }
        c.eax = stack(c, m, 0x64)?;
        c.ecx = minus_one(c);
        push(c, m, c.eax)?;
        c.eax = at(c.esp, 0xc);
        store_ss(c, m, at(c.esp, 0x10))?;
        m.set_u8(at(c.esp, 0xf), 0x11)?;
        store(c, m, 0x54, c.ecx)?;
        store(c, m, 0x50, c.ecx)?;
        return m.call(c, 0x18_9fe0, 0x18_9641);
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    add_esp(c, 0x58);
    m.ret(c, 4)
}

fn unattached_sound(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x18_9650 => {
            sub_esp(c, 0x58);
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            c.ebp = stack(c, m, 0x64)?;
            load_ss(c, m, at(c.ebp, 8))?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.ebx = zero(c);
            c.esi = c.eax;
            c.eax = m.u32(c.ebp)?;
            c.ecx = 9;
            c.edi = at(c.esp, 0x1c);
            m.set_u8(at(c.esp, 0x12), c.ebx as u8)?;
            m.set_u16(at(c.esp, 0x10), c.ebx as u16)?;
            rep_movsd(c, m)?;
            store_ss(c, m, at(c.esp, 0x14))?;
            m.set_u8(at(c.esp, 0x13), 0x11)?;
            store(c, m, 0x18, c.ebx)?;
            store(c, m, 0x58, NONE)?;
            m.call(c, 0x18_d5b0, 0x18_9697)
        }
        0x18_9697 => {
            store(c, m, 0x54, c.eax)?;
            c.eax = m.u32(at(c.ebp, 4))?;
            push(c, m, c.eax)?;
            c.eax = at(c.esp, 0x14);
            for offset in [0x64, 0x60, 0x68] {
                store(c, m, offset, c.ebx)?;
            }
            m.call(c, 0x18_9fe0, 0x18_96b4)
        }
        _ => {
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            c.ebx = pop(c, m)?;
            add_esp(c, 0x58);
            m.ret(c, 4)
        }
    }
}

/// A request with no object for the impulse sound, its owner `announcer`'s
/// table or none.
fn placeless(c: &mut CpuAbi, m: &mut Guest, announcer: bool, resume: u32) -> Out {
    sub_esp(c, 0x58);
    c.eax = zero(c);
    m.set_u8(at(c.esp, 2), c.eax as u8)?;
    m.set_u16(c.esp, c.eax as u16)?;
    m.set_u8(at(c.esp, 3), c.eax as u8)?;
    store(c, m, 8, c.eax)?;
    store(c, m, 0x50, c.eax)?;
    if !announcer {
        store(c, m, 0x4c, c.eax)?;
    }
    store(c, m, 0x54, c.eax)?;
    c.eax = stack(c, m, 0x5c)?;
    c.ecx = minus_one(c);
    push(c, m, c.eax)?;
    c.eax = at(c.esp, 4);
    store_ss(c, m, at(c.esp, 8))?;
    store(c, m, 0x4c, c.ecx)?;
    store(c, m, 0x48, c.ecx)?;
    if announcer {
        store(c, m, 0x50, OWNER_ANNOUNCER)?;
    }
    m.call(c, 0x18_9fe0, resume)
}

fn placed(c: &mut CpuAbi, m: &mut Guest) -> Out {
    add_esp(c, 0x58);
    m.ret(c, 4)
}

fn unspatialized_new(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x18_96c0 {
        return placeless(c, m, false, 0x18_9700);
    }
    placed(c, m)
}

fn announcer_new(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x18_9710 {
        return placeless(c, m, true, 0x18_9754);
    }
    placed(c, m)
}

/// Play a script's sound on each of `EAX` objects, or once with none.
fn scripted_trigger(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x18_9a50 => {
            sub_esp(c, 0xdc);
            push(c, m, c.ebx)?;
            c.ebx = zero(c);
            cmp(c, c.eax, c.ebx);
            if c.eax == c.ebx {
                return finish_trigger(c, m);
            }
            load_ss(c, m, at(c.esp, 0xe4))?;
            store(c, m, 8, NONE)?;
            store(c, m, 0xc, c.edi)?;
            store_ss(c, m, at(c.esp, 0x10))?;
            store(c, m, 0x14, c.ebx)?;
            store(c, m, 4, c.eax)?;
            trigger_one(c, m)
        }
        0x18_9a98 => {
            c.edx = stack(c, m, 0x70)?;
            c.eax = at(c.esp, 0x78);
            push(c, m, c.eax)?;
            c.ecx = at(c.esp, 0xa0);
            push(c, m, c.ecx)?;
            push(c, m, c.edx)?;
            push(c, m, c.esi)?;
            c.eax = at(c.esp, 0x18);
            m.call(c, 0x18_90c0, 0x18_9ab4)
        }
        0x18_9ae8 => {
            store(c, m, 0x5c, c.eax)?;
            push(c, m, c.edi)?;
            c.eax = at(c.esp, 0x1c);
            for offset in [0x6c, 0x68, 0x70] {
                store(c, m, offset, c.ebx)?;
            }
            m.call(c, 0x18_9fe0, 0x18_9b02)
        }
        _ => {
            if pc == 0x18_9ab4 {
                c.ebx = zero(c);
            }
            let counter = at(c.esp, 4);
            let value = m.u32(counter)?;
            let mut after = *c;
            let left = dec(&mut after, value);
            m.set_u32(counter, left)?;
            c.eflags = after.eflags;
            c.eflags_defined = after.eflags_defined;
            if left != 0 {
                return trigger_one(c, m);
            }
            finish_trigger(c, m)
        }
    }
}

fn trigger_one(c: &mut CpuAbi, m: &mut Guest) -> Out {
    cmp(c, c.esi, NONE);
    if c.esi != NONE {
        push(c, m, 1)?;
        push(c, m, c.ebx)?;
        push(c, m, c.esi)?;
        c.ecx = low8(c.ecx, logic8(c, 0));
        c.ebx = at(c.esp, 0x7c);
        return m.call(c, 0x0b_8d30, 0x18_9a98);
    }
    load_ss(c, m, at(c.esp, 0xe4))?;
    c.eax = minus_one(c);
    m.set_u8(at(c.esp, 0x1a), c.ebx as u8)?;
    m.set_u16(at(c.esp, 0x18), c.ebx as u16)?;
    m.set_u8(at(c.esp, 0x1b), c.ebx as u8)?;
    store_ss(c, m, at(c.esp, 0x1c))?;
    store(c, m, 0x20, c.ebx)?;
    store(c, m, 0x60, NONE)?;
    m.call(c, 0x18_d5b0, 0x18_9ae8)
}

fn finish_trigger(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.ebx = pop(c, m)?;
    add_esp(c, 0xdc);
    m.ret(c, 4)
}

// Script sounds and loops.

/// Stop the script sound of `EDX`, one of sixteen.
fn scripted_stop(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x18_a380 {
        cmp(c, c.edx, NONE);
        if c.edx == NONE {
            return m.ret(c, 0);
        }
        push(c, m, c.esi)?;
        c.esi = m.u32(STATE)?;
        c.eax = zero(c);
        c.ecx = at(c.esi, 0x128);
        push(c, m, c.ebx)?;
        loop {
            let tag = m.u32(c.ecx)?;
            cmp(c, tag, c.edx);
            if tag == c.edx {
                break;
            }
            c.eax = inc(c, c.eax);
            c.ecx = add(c, c.ecx, 0x10);
            cmp(c, c.eax, 0x10);
            if c.eax as i32 >= 0x10 {
                c.ebx = pop(c, m)?;
                c.esi = pop(c, m)?;
                return m.ret(c, 0);
            }
        }
        cmp(c, c.eax, NONE);
        if c.eax != NONE {
            c.eax = shl(c, c.eax, 4);
            c.ebx = m.u32(at(c.eax, c.esi).wrapping_add(0x130))?;
            c.esi = at(c.eax, c.esi).wrapping_add(0x128);
            return m.call(c, 0x12_6360, 0x18_a3c0);
        }
    } else {
        for offset in [8, 4, 0] {
            m.set_u32(at(c.esi, offset), NONE)?;
        }
    }
    c.ebx = pop(c, m)?;
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

/// Read ahead every permutation of a sound's first list.
fn foley_predict(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x18_a3e0 {
        cmp(c, c.eax, NONE);
        if c.eax == NONE {
            return m.ret(c, 0);
        }
        c.ecx = m.u32(TAGS)?;
        c.eax = tag_offset(c, c.eax);
        push(c, m, c.esi)?;
        c.esi = m.u32(at(c.eax, c.ecx).wrapping_add(8))?;
        c.eax = m.u32(at(c.esi, 0x1c))?;
        push(c, m, c.edi)?;
        c.edi = zero(c);
        logic_flags(c, c.eax);
        if c.eax as i32 > 0 {
            c.eax = zero(c);
            return predict_one(c, m);
        }
    } else {
        c.ecx = m.u32(at(c.esi, 0x1c))?;
        c.edi = inc(c, c.edi);
        c.eax = sx16(c.edi as u16);
        cmp(c, c.eax, c.ecx);
        if (c.eax as i32) < c.ecx as i32 {
            return predict_one(c, m);
        }
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

fn predict_one(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.edx = m.u32(at(c.esi, 0x20))?;
    c.eax = imul(c, c.eax, 0x58);
    c.edx = m.u32(at(c.eax, c.edx).wrapping_add(0x20))?;
    m.call(c, 0x12_5f10, 0x18_a413)
}

fn scripted_loop_start(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x18_a430 => {
            push(c, m, c.ebp)?;
            c.ebp = stack(c, m, 8)?;
            cmp(c, c.ebp, NONE);
            if c.ebp == NONE {
                c.ebp = pop(c, m)?;
                return m.ret(c, 0xc);
            }
            c.ecx = m.u32(TAGS)?;
            push(c, m, c.esi)?;
            c.eax = c.ebp;
            c.eax = logic(c, c.eax & 0xffff);
            push(c, m, c.edi)?;
            c.eax = shl(c, c.eax, 4);
            c.esi = m.u32(at(c.eax, c.ecx).wrapping_add(8))?;
            c.edi = c.ebp;
            m.call(c, 0x18_a4d0, 0x18_a45b)
        }
        0x18_a45b => {
            if test8(c, m, c.esi, 4)? {
                m.call(c, 0x18_d3d0, 0x18_a465)
            } else {
                loop_is_music(c, m)
            }
        }
        0x18_a465 => loop_is_music(c, m),
        0x18_a46d => {
            load_ss(c, m, at(c.esp, 0x1c))?;
            c.ebx = low8(c.ebx, c.eax as u8);
            let music = logic8(c, c.ebx as u8) != 0;
            c.eax = c.ebp;
            if music {
                return m.call(c, 0x18_a600, 0x18_a480);
            }
            c.edi = stack(c, m, 0x18)?;
            m.call(c, 0x18_a5a0, 0x18_a48b)
        }
        0x18_a480 | 0x18_a48b => {
            c.esi = c.eax;
            cmp(c, c.esi, NONE);
            if c.esi == NONE {
                return finish_loop_start(c, m);
            }
            c.edi = c.ebp;
            m.call(c, 0x18_d290, 0x18_a499)
        }
        _ => {
            if logic8(c, c.ebx as u8) != 0 {
                c.eax = m.u32(0x0051_0c50)?;
                logic_flags(c, c.eax);
                if c.eax != 0 {
                    c.ecx = low8(c.ecx, m.u8(at(c.eax, 5))?);
                    if logic8(c, c.ecx as u8) != 0 {
                        c.eax = m.u32(GLOBALS)?;
                        c.ecx = m.u32(at(c.eax, 0x44))?;
                        c.esi = logic(c, c.esi & 0xffff);
                        c.edx = c.esi.wrapping_mul(3);
                        let flags = at(c.ecx, c.edx.wrapping_mul(8)).wrapping_add(4);
                        or8(c, m, flags, 0x40)?;
                        c.eax = flags;
                    }
                }
            }
            finish_loop_start(c, m)
        }
    }
}

fn loop_is_music(c: &mut CpuAbi, m: &mut Guest) -> Out {
    push(c, m, c.ebx)?;
    c.ecx = c.ebp;
    m.call(c, 0x18_d360, 0x18_a46d)
}

fn finish_loop_start(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.ebx = pop(c, m)?;
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    m.ret(c, 0xc)
}

/// `EAX = 24 * (EAX & 0xffff)` by `and`, `lea` and `shl`.
fn loop_offset(c: &mut CpuAbi) {
    c.eax = c.eax.wrapping_mul(3);
    c.eax = shl(c, c.eax, 3);
}

/// Clear bit 5 of the loop `EAX` names if it still belongs to `owner`.
fn release_loop(c: &mut CpuAbi, m: &mut Guest, globals: u32, owner: u32) -> Step {
    cmp(c, c.eax, NONE);
    if c.eax == NONE {
        return Ok(());
    }
    c.eax = logic(c, c.eax & 0xffff);
    c.edx = c.eax.wrapping_mul(3);
    c.eax = m.u32(at(globals, 0x44))?;
    c.ecx = m.u32(at(c.eax, c.edx.wrapping_mul(8)).wrapping_add(0xc))?;
    cmp(c, c.ecx, owner);
    c.eax = at(c.eax, c.edx.wrapping_mul(8));
    if c.ecx == owner {
        and8(c, m, at(c.eax, 4), 0xdf)?;
    }
    Ok(())
}

fn scripted_loop_stop(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x18_a4d0 => {
            cmp(c, c.edi, NONE);
            if c.edi == NONE {
                return m.ret(c, 0);
            }
            push(c, m, c.edi)?;
            m.call(c, 0x18_d1c0, 0x18_a4db)
        }
        0x18_a4db => {
            cmp(c, c.eax, NONE);
            if c.eax == NONE {
                return m.ret(c, 0);
            }
            c.eax = logic(c, c.eax & 0xffff);
            push(c, m, c.esi)?;
            c.esi = m.u32(GLOBALS)?;
            c.ecx = m.u32(at(c.esi, 0x44))?;
            loop_offset(c);
            and8(c, m, at(c.ecx, c.eax).wrapping_add(4), 0xdf)?;
            c.ecx = add(c, c.ecx, c.eax);
            c.ecx = m.u32(at(c.esi, 0x44))?;
            or8(c, m, at(c.eax, c.ecx).wrapping_add(4), 2)?;
            c.eax = at(c.eax, c.ecx).wrapping_add(4);
            push(c, m, c.edi)?;
            m.call(c, 0x18_d1c0, 0x18_a50e)
        }
        _ => {
            release_loop(c, m, c.esi, c.edi)?;
            c.esi = pop(c, m)?;
            m.ret(c, 0)
        }
    }
}

fn scripted_loop_stop_now(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x18_a530 => {
            cmp(c, c.ebx, NONE);
            if c.ebx == NONE {
                return m.ret(c, 0);
            }
            push(c, m, c.ebx)?;
            m.call(c, 0x18_d1c0, 0x18_a53b)
        }
        0x18_a53b => {
            cmp(c, c.eax, NONE);
            if c.eax == NONE {
                return m.ret(c, 0);
            }
            push(c, m, c.esi)?;
            c.eax = logic(c, c.eax & 0xffff);
            push(c, m, c.edi)?;
            c.edi = m.u32(GLOBALS)?;
            c.esi = m.u32(at(c.edi, 0x44))?;
            loop_offset(c);
            and8(c, m, at(c.esi, c.eax).wrapping_add(4), 0xdf)?;
            c.ecx = m.u32(at(c.edi, 0x44))?;
            or8(c, m, at(c.eax, c.ecx).wrapping_add(4), 2)?;
            c.esi = add(c, c.esi, c.eax);
            c.eax = at(c.eax, c.ecx).wrapping_add(4);
            push(c, m, c.ebx)?;
            m.call(c, 0x18_d1c0, 0x18_a56f)
        }
        _ => {
            release_loop(c, m, c.edi, c.ebx)?;
            or8(c, m, at(c.esi, 4), 8)?;
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            m.ret(c, 0)
        }
    }
}

// Object looping sounds.

/// `or eax, -1; cmp esi, -1`, then a new loop slot for the object `ESI`.
fn new_loop(c: &mut CpuAbi, m: &mut Guest, cleanup: u32, resume: u32) -> Out {
    c.eax = minus_one(c);
    cmp(c, c.esi, NONE);
    if c.esi == NONE {
        return m.ret(c, cleanup);
    }
    c.edx = m.u32(GLOBALS)?;
    m.call(c, 0x16_b840, resume)
}

/// Point `ECX` at the new slot, or report that there was none.
fn loop_slot(c: &mut CpuAbi, m: &mut Guest, silent: bool) -> Result<bool, GuestFault> {
    cmp(c, c.eax, NONE);
    if c.eax == NONE {
        return Ok(false);
    }
    c.edx = m.u32(at(c.edx, 0x44))?;
    if silent {
        c.xmm[0] = [0; 16];
    }
    c.ecx = c.eax;
    c.ecx = logic(c, c.ecx & 0xffff);
    c.ecx = c.ecx.wrapping_mul(3);
    c.ecx = at(c.edx, c.ecx.wrapping_mul(8));
    Ok(true)
}

fn attach_loop(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x18_8f90 {
        return new_loop(c, m, 8, 0x18_8fa3);
    }
    if !loop_slot(c, m, false)? {
        return m.ret(c, 8);
    }
    m.set_u32(at(c.ecx, 0xc), c.esi)?;
    c.edx = zero(c);
    m.set_u8(at(c.ecx, 2), 3)?;
    m.set_u16(at(c.ecx, 4), c.edx as u16)?;
    or8(c, m, at(c.ecx, 5), 1)?;
    cmp(c, c.edi, NONE);
    if c.edi != NONE {
        c.edx = stack(c, m, 8)?;
        m.set_u8(at(c.ecx, 3), 1)?;
        m.set_u32(at(c.ecx, 0x14), c.edx)?;
        c.edx = low16(c.edx, m.u16(at(c.esp, 4))?);
        m.set_u32(at(c.ecx, 0x10), c.edi)?;
        m.set_u16(at(c.ecx, 6), c.edx as u16)?;
    } else {
        m.set_u16(at(c.ecx, 6), 0xffff)?;
        m.set_u8(at(c.ecx, 3), c.edx as u8)?;
        m.set_u32(at(c.ecx, 0x10), c.edx)?;
        m.set_u8(at(c.ecx, 0x14), 0xff)?;
        m.set_u16(at(c.ecx, 0x16), 0xffff)?;
    }
    m.ret(c, 8)
}

/// The fields an impact or effect loop sets after its two kind bytes.
fn finish_one_shot(c: &mut CpuAbi, m: &mut Guest) -> Out {
    m.set_u16(at(c.ecx, 4), 0)?;
    or8(c, m, at(c.ecx, 5), 1)?;
    store_ss(c, m, at(c.ecx, 8))?;
    m.set_u32(at(c.ecx, 0xc), c.esi)?;
    m.set_u16(at(c.ecx, 6), 0xffff)?;
    or8(c, m, at(c.ecx, 4), 1)?;
    m.ret(c, 4)
}

fn impact_loop(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x18_a6c0 {
        return new_loop(c, m, 4, 0x18_a6d3);
    }
    if !loop_slot(c, m, true)? {
        return m.ret(c, 4);
    }
    c.edx = stack(c, m, 4)?;
    m.set_u8(at(c.ecx, 3), 2)?;
    m.set_u8(at(c.ecx, 2), 3)?;
    m.set_u32(at(c.ecx, 0x10), c.edx)?;
    finish_one_shot(c, m)
}

fn effect_loop(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x18_a750 {
        return new_loop(c, m, 4, 0x18_a763);
    }
    if !loop_slot(c, m, true)? {
        return m.ret(c, 4);
    }
    c.edx = low8(c.edx, 3);
    m.set_u8(at(c.ecx, 3), c.edx as u8)?;
    m.set_u8(at(c.ecx, 2), c.edx as u8)?;
    c.edx = stack(c, m, 4)?;
    m.set_u32(at(c.ecx, 0x10), c.edx)?;
    finish_one_shot(c, m)
}

// Sound owner callbacks.

/// Pass a live unit's line on with its permutation and sample position.
fn notify_object(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x18_c6a0 => {
            push(c, m, c.ebx)?;
            c.ebx = stack(c, m, 8)?;
            cmp(c, c.ebx, NONE);
            if c.ebx != NONE {
                push(c, m, c.esi)?;
                c.esi = stack(c, m, 0x1c)?;
                logic_flags(c, c.esi);
                if c.esi != 0 {
                    push(c, m, 3)?;
                    c.eax = c.ebx;
                    return m.call(c, 0x0b_adc0, 0x18_c6bc);
                }
                c.esi = pop(c, m)?;
            }
        }
        0x18_c6bc => {
            logic_flags(c, c.eax);
            if c.eax != 0 {
                c.eax = stack(c, m, 0x20)?;
                c.edx = m.u32(TAGS)?;
                push(c, m, c.ebp)?;
                push(c, m, c.edi)?;
                c.edi = stack(c, m, 0x1c)?;
                push(c, m, c.eax)?;
                c.ecx = c.edi;
                c.ecx = tag_offset(c, c.ecx);
                c.eax = m.u32(at(c.ecx, c.edx).wrapping_add(8))?;
                c.eax = sx16(m.u16(at(c.eax, 8))?);
                c.ecx = stack(c, m, 0x24)?;
                c.eax = add(c, c.eax, c.ecx);
                c.edx = c.eax.wrapping_mul(3);
                c.eax = m.u32(GESTALT)?;
                c.ebp = m.u32(at(c.eax, 0x24))?;
                c.edx = sx16(m.u16(at(c.ebp, c.edx.wrapping_mul(4)).wrapping_add(8))?);
                c.edx = shl(c, c.edx, 4);
                c.esi = sub(c, c.esi, c.edx);
                c.esi = sub(c, c.esi, m.u32(at(c.eax, 0x2c))?);
                c.esi = sar(c, c.esi, 4);
                push(c, m, c.esi)?;
                push(c, m, c.ecx)?;
                push(c, m, c.ebx)?;
                return m.call(c, 0x18_c720, 0x18_c70d);
            }
            c.esi = pop(c, m)?;
        }
        _ => {
            c.edi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            c.esi = pop(c, m)?;
        }
    }
    c.ebx = pop(c, m)?;
    m.ret(c, 0x18)
}

/// Tell a live unit that its line ended.
fn object_stopped(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x18_c8c0 => {
            c.eax = m.u32(GLOBALS)?;
            c.ecx = low8(c.ecx, m.u8(at(c.eax, 0x29))?);
            if logic8(c, c.ecx as u8) == 0 {
                return m.ret(c, 0xc);
            }
            push(c, m, c.esi)?;
            c.esi = stack(c, m, 8)?;
            push(c, m, 3)?;
            c.eax = c.esi;
            m.call(c, 0x0b_adc0, 0x18_c8da)
        }
        0x18_c8da => {
            logic_flags(c, c.eax);
            if c.eax != 0 {
                c.ecx = stack(c, m, 0xc)?;
                c.edx = m.u32(0x004e_637c)?;
                c.eax = m.u32(at(c.edx, 0x44))?;
                c.ecx = logic(c, c.ecx & 0xffff);
                c.ecx = imul(c, c.ecx, 0xbc);
                c.ecx = m.u32(at(c.ecx, c.eax).wrapping_add(0xc))?;
                push(c, m, c.ecx)?;
                c.eax = c.esi;
                return m.call(c, 0x0d_0dc0, 0x18_c903);
            }
            c.esi = pop(c, m)?;
            m.ret(c, 0xc)
        }
        _ => {
            c.esi = pop(c, m)?;
            m.ret(c, 0xc)
        }
    }
}

/// End a script's line: the unit work, then its slot.
fn scripted_stopped(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x18_c910 {
        c.eax = stack(c, m, 4)?;
        cmp(c, c.eax, NONE);
        push(c, m, c.esi)?;
        c.esi = stack(c, m, 0xc)?;
        if c.eax != NONE {
            c.ecx = stack(c, m, 0x10)?;
            push(c, m, c.ecx)?;
            push(c, m, c.esi)?;
            push(c, m, c.eax)?;
            return m.call(c, 0x18_c8c0, 0x18_c92a);
        }
    }
    c.eax = m.u32(STATE)?;
    c.ecx = zero(c);
    c.eax = add(c, c.eax, 0x128);
    loop {
        let owner = m.u32(at(c.eax, 8))?;
        cmp(c, owner, c.esi);
        if owner == c.esi {
            m.set_u32(c.eax, NONE)?;
            m.set_u32(at(c.eax, 8), NONE)?;
            break;
        }
        c.ecx = inc(c, c.ecx);
        c.eax = add(c, c.eax, 0x10);
        cmp(c, c.ecx, 0x10);
        if c.ecx as i32 >= 0x10 {
            break;
        }
    }
    c.esi = pop(c, m)?;
    m.ret(c, 0xc)
}

/// Hand a live unit the lipsync frames of its permutation.
fn lipsync(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x18_ca20 => {
            c.ecx = m.u32(TAGS)?;
            sub_esp(c, 8);
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            c.ebp = stack(c, m, 0x18)?;
            c.eax = c.ebp;
            c.eax = tag_offset(c, c.eax);
            c.edx = m.u32(at(c.eax, c.ecx).wrapping_add(8))?;
            c.eax = sx16(m.u16(at(c.edx, 0xe))?);
            c.ecx = m.u32(GESTALT)?;
            c.eax = imul(c, c.eax, 0x2c);
            c.edx = m.u32(at(c.ecx, 0x54))?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.edi = m.u32(at(c.eax, c.edx).wrapping_add(4))?;
            c.eax = stack(c, m, 0x24)?;
            c.esi = m.u8(at(c.eax, 5))? as i8 as u32;
            c.ecx = m.u32(at(c.edi, 0xc))?;
            c.esi = shl(c, c.esi, 4);
            c.ebx = m.u32(at(c.esi, c.ecx).wrapping_add(0xc))?;
            c.esi = add(c, c.esi, c.ecx);
            logic_flags(c, c.ebx);
            if c.ebx as i32 > 0 {
                c.ecx = m.u32(GLOBALS)?;
                c.eax = low8(c.eax, m.u8(at(c.ecx, 0x29))?);
                if logic8(c, c.eax as u8) != 0 {
                    c.eax = stack(c, m, 0x1c)?;
                    push(c, m, 3)?;
                    return m.call(c, 0x0b_adc0, 0x18_ca83);
                }
            }
        }
        0x18_ca83 => {
            logic_flags(c, c.eax);
            if c.eax != 0 {
                c.eax = stack(c, m, 0x28)?;
                c.edx = m.u32(at(c.edi, 4))?;
                c.edi = m.u32(at(c.esi, 8))?;
                push(c, m, c.eax)?;
                c.ecx = at(c.esp, 0x14);
                push(c, m, c.ecx)?;
                c.ecx = stack(c, m, 0x24)?;
                c.edx = add(c, c.edx, c.edi);
                push(c, m, c.ebp)?;
                store(c, m, 0x20, c.edx)?;
                store(c, m, 0x1c, c.ebx)?;
                return m.call(c, 0x10_e480, 0x18_caab);
            }
        }
        _ => {}
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    add_esp(c, 8);
    m.ret(c, 0x10)
}

// Playback rows and looping sound lookup.

/// The playback row of tag `ECX`, or of the custom index `EDX`.
fn playback_definition(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    push(c, m, c.esi)?;
    c.eax = zero(c);
    cmp(c, c.edx, NONE);
    if c.edx == NONE {
        cmp(c, c.ecx, c.edx);
        if c.ecx != c.edx && sound_tag(c, m)? {
            c.ecx = tag_offset(c, c.ecx);
            c.ecx = m.u32(at(c.ecx, c.edx).wrapping_add(8))?;
            c.eax = low8(c.eax, m.u8(at(c.ecx, 0xd))?);
            cmp8(c, c.eax as u8, 0xff);
            if c.eax as u8 != 0xff {
                c.ecx = m.u32(GESTALT)?;
                c.edx = m.u32(at(c.ecx, 0x34))?;
                c.eax = c.eax as u8 as i8 as u32;
                c.eax = imul(c, c.eax, 0x34);
                c.eax = add(c, c.eax, c.edx);
            } else {
                c.eax = zero(c);
            }
        }
    } else {
        c.esi = c.edx;
        c.esi = shr(c, c.esi, 0x1e);
        c.esi = sub(c, c.esi, 0);
        if c.esi == 0 {
            if sound_tag(c, m)? {
                c.ecx = tag_offset(c, c.ecx);
                c.eax = m.u32(at(c.ecx, c.edx).wrapping_add(8))?;
                c.esi = pop(c, m)?;
                return Ok(TransferAbi::jump(0x21_94a0));
            }
        } else {
            c.esi = dec(c, c.esi);
            let map = c.esi == 0;
            if !map {
                c.esi = dec(c, c.esi);
            }
            if let Some(collection) = collection(c, m, map)? {
                c.ecx = collection;
                cmp(c, c.ecx, NONE);
                if c.ecx != NONE {
                    c.eax = m.u32(TAGS)?;
                    c.ecx = tag_offset(c, c.ecx);
                    c.ecx = m.u32(at(c.ecx, c.eax).wrapping_add(8))?;
                    c.eax = m.u32(at(c.ecx, 4))?;
                    c.edx = logic(c, c.edx & 0x3fff_ffff);
                    c.edx = imul(c, c.edx, 0x38);
                    c.eax = at(c.eax, c.edx).wrapping_add(4);
                }
            }
        }
    }
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

/// Whether the tag `ECX`, by its 16-bit signed index, is a sound.
fn sound_tag(c: &mut CpuAbi, m: &Guest) -> Result<bool, GuestFault> {
    c.edx = m.u32(TAGS)?;
    c.esi = sx16(c.ecx as u16);
    c.esi = shl(c, c.esi, 4);
    let group = m.u32(at(c.esi, c.edx))?;
    cmp(c, group, SOUND_GROUP);
    Ok(group == SOUND_GROUP)
}

/// The custom playback collection: the map's (type 1) or the globals'.
fn collection(c: &mut CpuAbi, m: &Guest, map: bool) -> Result<Option<u32>, GuestFault> {
    if map {
        c.ecx = m.u32(0x004e_034c)?;
        c.esi = m.u32(at(c.ecx, 0xc0))?;
        logic_flags(c, c.esi);
        if c.esi == 0 {
            return Ok(None);
        }
        c.ecx = m.u32(at(c.ecx, 0xc4))?;
        logic_flags(c, c.ecx);
        if c.ecx == 0 {
            return Ok(None);
        }
        return Ok(Some(m.u32(at(c.ecx, 0xc))?));
    }
    if c.esi != 0 {
        return Ok(None);
    }
    c.ecx = m.u32(0x004e_0350)?;
    Ok(Some(m.u32(at(c.ecx, 0x324))?))
}

/// The looping sound a script owns for the tag on the stack, or -1.
fn sound_index(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x18_d1c0 {
        push(c, m, c.ebp)?;
        c.ebp = m.u32(GLOBALS)?;
        c.edx = zero(c);
        c.ecx = c.ebp;
        return m.call(c, 0x16_bc00, 0x18_d1d0);
    }
    c.ecx = c.eax;
    c.eax = minus_one(c);
    cmp(c, c.ecx, NONE);
    if c.ecx != NONE {
        c.eax = m.u32(at(c.ebp, 0x24))?;
        c.edx = m.u32(at(c.ebp, 0x44))?;
        c.eax = imul(c, c.eax, c.ecx);
        c.eax = sx16(m.u16(at(c.eax, c.edx))?);
        c.eax = shl(c, c.eax, 0x10);
        c.eax = logic(c, c.eax | c.ecx);
    }
    cmp(c, c.eax, NONE);
    if c.eax != NONE {
        push(c, m, c.ebx)?;
        push(c, m, c.esi)?;
        push(c, m, c.edi)?;
        walk_loops(c, m)?;
        c.edi = pop(c, m)?;
        c.esi = pop(c, m)?;
        c.ebx = pop(c, m)?;
    }
    c.ebp = pop(c, m)?;
    m.ret(c, 4)
}

/// `0x18d200`: until a loop owned by the tag has bit 5 set, step through the
/// allocated slots.
fn walk_loops(c: &mut CpuAbi, m: &mut Guest) -> Step {
    loop {
        c.edx = m.u32(at(c.ebp, 0x44))?;
        c.edi = stack(c, m, 0x14)?;
        c.ecx = c.eax;
        c.ecx = logic(c, c.ecx & 0xffff);
        c.esi = c.ecx.wrapping_mul(3);
        c.edx = at(c.edx, c.esi.wrapping_mul(8));
        c.esi = m.u32(at(c.edx, 0xc))?;
        cmp(c, c.esi, c.edi);
        if c.esi == c.edi {
            let flags = m.u8(at(c.edx, 4))?;
            c.edx = low8(c.edx, logic8(c, flags >> 5));
            shifted(c, u32::from(flags >> 4 & 1), u32::from(flags >> 7), 5);
            let bit = c.edx as u8 & 1;
            if logic8(c, bit) != 0 {
                return Ok(());
            }
        }
        cmp(c, c.eax, NONE);
        c.eax = if c.eax == NONE { zero(c) } else { at(c.ecx, 1) };
        c.edx = minus_one(c);
        logic_flags(c, c.eax);
        if c.eax as i32 >= 0 {
            next_allocated(c, m)?;
        }
        c.eax = minus_one(c);
        cmp(c, c.edx, NONE);
        if c.edx != NONE {
            c.ecx = m.u32(at(c.ebp, 0x24))?;
            c.eax = m.u32(at(c.ebp, 0x44))?;
            c.ecx = imul(c, c.ecx, c.edx);
            c.eax = sx16(m.u16(at(c.ecx, c.eax))?);
            c.eax = shl(c, c.eax, 0x10);
            c.eax = logic(c, c.eax | c.edx);
        }
        cmp(c, c.eax, NONE);
        if c.eax == NONE {
            return Ok(());
        }
    }
}

/// `0x18d23a`: put in `EDX` the next set bit of the slot bitmap from `EAX`.
fn next_allocated(c: &mut CpuAbi, m: &Guest) -> Step {
    c.edi = m.u32(at(c.ebp, 0x38))?;
    cmp(c, c.eax, c.edi);
    if c.eax as i32 >= c.edi as i32 {
        return Ok(());
    }
    c.esi = m.u32(at(c.ebp, 0x48))?;
    loop {
        c.ecx = c.eax;
        c.ecx = logic(c, c.ecx & 0x1f);
        c.ebx = 1;
        c.ebx = shl(c, c.ebx, c.ecx);
        c.ecx = c.eax;
        c.ecx = sar(c, c.ecx, 5);
        let word = m.u32(at(c.esi, c.ecx.wrapping_mul(4)))?;
        if logic(c, word & c.ebx) != 0 {
            c.edx = c.eax;
            return Ok(());
        }
        c.eax = inc(c, c.eax);
        cmp(c, c.eax, c.edi);
        if c.eax as i32 >= c.edi as i32 {
            return Ok(());
        }
    }
}

fn spatialization_mode(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x18_d4b0 {
        push(c, m, c.ecx)?;
        c.edx = m.u32(TAGS)?;
        c.ecx = tag_offset(c, c.ecx);
        c.ecx = m.u32(at(c.ecx, c.edx).wrapping_add(8))?;
        let fixed = test8(c, m, c.ecx, 4)?;
        m.set_u8(at(c.esp, 3), c.eax as u8)?;
        if !fixed {
            c.edx = stack(c, m, 0xc)?;
            c.ecx = stack(c, m, 8)?;
            push(c, m, c.edx)?;
            c.eax = at(c.esp, 7);
            push(c, m, c.eax)?;
            push(c, m, c.ecx)?;
            return m.call(c, 0x18_d4f0, 0x18_d4e1);
        }
    } else {
        c.eax = low8(c.eax, m.u8(at(c.esp, 3))?);
    }
    c.ecx = pop(c, m)?;
    m.ret(c, 8)
}

// The deterministic permutation bits.

fn deterministic_initialize(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x20_aee0 => {
            push(c, m, c.ecx)?;
            c.eax = m.u32(ARENA_SIZE)?;
            c.ecx = m.u32(ARENA)?;
            push(c, m, c.esi)?;
            c.esi = at(c.eax, c.ecx);
            c.eax = add(c, c.eax, 0x1880);
            push(c, m, c.edi)?;
            m.set_u32(ARENA_SIZE, c.eax)?;
            push(c, m, ARENA_CHECKSUM)?;
            c.edi = 4;
            c.eax = at(c.esp, 0xc);
            store(c, m, 0xc, 0x1880)?;
            m.call(c, 0x16_3ba0, 0x20_af16)
        }
        0x20_af16 => {
            push(c, m, c.edi)?;
            push(c, m, 0x10_1000)?;
            push(c, m, 0x1880)?;
            push(c, m, 0)?;
            m.set_u32(STORAGE, c.esi)?;
            m.call(c, 0x33_12cc, 0x20_af2e)
        }
        _ => {
            if pc == 0x20_af2e {
                c.esi = c.eax;
                logic_flags(c, c.esi);
                if c.esi == 0 {
                    return m.call(c, 0x2d_1d3e, 0x20_af39);
                }
            }
            c.edi = pop(c, m)?;
            m.set_u32(ALLOCATION, c.esi)?;
            m.set_u32(BITS, c.esi)?;
            c.esi = pop(c, m)?;
            c.ecx = pop(c, m)?;
            m.ret(c, 0)
        }
    }
}

fn deterministic_dispose(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x20_af50 {
        c.eax = m.u32(ALLOCATION)?;
        push(c, m, 0x8000)?;
        push(c, m, 0)?;
        push(c, m, c.eax)?;
        return m.call(c, 0x33_12fa, 0x20_af62);
    }
    if pc == 0x20_af62 {
        logic_flags(c, c.eax);
        if c.eax == 0 {
            return m.call(c, 0x2d_1d3e, 0x20_af6b);
        }
    }
    for global in [ALLOCATION, STORAGE, BITS] {
        m.set_u32(global, 0)?;
    }
    m.ret(c, 0)
}

fn deterministic_new_map(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Out {
    push(c, m, c.edi)?;
    c.edi = m.u32(BITS)?;
    c.ecx = 0x620;
    c.eax = zero(c);
    while c.ecx != 0 {
        m.set_u32(c.edi, c.eax)?;
        c.edi = at(c.edi, step(c));
        c.ecx -= 1;
    }
    c.edi = pop(c, m)?;
    m.ret(c, 0)
}

/// The head of a state read or write for the tag `ECX`: call for its first
/// permutation's index, or return if it keeps no state.
fn state_of(c: &mut CpuAbi, m: &mut Guest, write: bool, resume: u32) -> Out {
    cmp(c, c.ecx, NONE);
    if c.ecx == NONE {
        return m.ret(c, 4);
    }
    c.edx = m.u32(TAGS)?;
    c.ecx = tag_offset(c, c.ecx);
    c.ecx = m.u32(at(c.ecx, c.edx).wrapping_add(8))?;
    let kind = m.u8(at(c.ecx, 0xa))?;
    cmp8(c, kind, 1);
    if kind != 1 {
        return m.ret(c, 4);
    }
    c.eax = sx16(m.u16(at(c.ecx, 8))?);
    c.edx = m.u32(GESTALT)?;
    c.edx = m.u32(at(c.edx, 0x24))?;
    push(c, m, c.ebx)?;
    push(c, m, c.esi)?;
    if !write {
        push(c, m, c.edi)?;
    }
    c.eax = c.eax.wrapping_mul(3);
    c.ebx = sx16(m.u16(at(c.edx, c.eax.wrapping_mul(4)).wrapping_add(0xa))?);
    c.eax = at(c.edx, c.eax.wrapping_mul(4));
    push(c, m, c.ecx)?;
    push(c, m, c.eax)?;
    m.call(c, 0x21_9430, resume)
}

/// `bt` by hand: test bit `EDX` of the bitmap at `words`.
fn bit(c: &mut CpuAbi, m: &Guest, words: u32, index: u32, mask: u32) -> Result<bool, GuestFault> {
    let word = m.u32(at(words, index.wrapping_mul(4)))?;
    Ok(logic(c, word & mask) != 0)
}

fn get_permutation_state(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x20_afb0 {
        c.eax = zero(c);
        return state_of(c, m, false, 0x20_aff6);
    }
    c.edi = zero(c);
    c.esi = zero(c);
    logic_flags(c, c.ebx);
    if c.ebx as i32 > 0 {
        push(c, m, c.ebp)?;
        loop {
            cmp(c, c.esi, 0x20);
            if c.esi as i32 >= 0x20 {
                break;
            }
            c.edx = at(c.esi, c.eax);
            c.ecx = c.edx;
            c.ecx = logic(c, c.ecx & 0x1f);
            c.ebp = 1;
            c.ebp = shl(c, c.ebp, c.ecx);
            c.ecx = m.u32(BITS)?;
            c.edx = sar(c, c.edx, 5);
            let set = bit(c, m, c.ecx, c.edx, c.ebp)?;
            c.ecx = c.esi;
            c.edx = 1;
            c.edx = shl(c, c.edx, c.ecx);
            if set {
                c.edi = logic(c, c.edi | c.edx);
            } else {
                c.edx = !c.edx;
                c.edi = logic(c, c.edi & c.edx);
            }
            c.esi = inc(c, c.esi);
            cmp(c, c.esi, c.ebx);
            if c.esi as i32 >= c.ebx as i32 {
                break;
            }
        }
        c.ebp = pop(c, m)?;
    }
    c.eax = stack(c, m, 0x10)?;
    m.set_u32(c.eax, c.edi)?;
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.eax = low16(c.eax, c.ebx as u16);
    c.ebx = pop(c, m)?;
    m.ret(c, 4)
}

/// Set or clear bitmap bit `EAX` in `EDI`'s words as `set` says: the word's
/// address is left in `EDX` and its new value in `ECX`, not yet stored.
fn blend_bit(c: &mut CpuAbi, m: &Guest, set: bool) -> Step {
    if set {
        c.ecx = sar(c, c.ecx, 5);
        c.edx = at(c.edi, c.ecx.wrapping_mul(4));
        c.ecx = c.eax;
        c.ecx = logic(c, c.ecx & 0x1f);
        c.ebp = shl(c, c.ebp, c.ecx);
        c.ecx = m.u32(c.edx)?;
        c.ecx = logic(c, c.ecx | c.ebp);
    } else {
        c.ecx = logic(c, c.ecx & 0x1f);
        c.ebp = shl(c, c.ebp, c.ecx);
        c.edx = c.eax;
        c.edx = sar(c, c.edx, 5);
        c.ecx = m.u32(at(c.edi, c.edx.wrapping_mul(4)))?;
        c.edx = at(c.edi, c.edx.wrapping_mul(4));
        c.ebp = !c.ebp;
        c.ecx = logic(c, c.ecx & c.ebp);
    }
    Ok(())
}

/// `inc esi; inc eax; cmp esi, ebx; mov [edx], ecx`: true while `jl` loops.
fn store_bit(c: &mut CpuAbi, m: &mut Guest) -> Result<bool, GuestFault> {
    c.esi = inc(c, c.esi);
    c.eax = inc(c, c.eax);
    cmp(c, c.esi, c.ebx);
    m.set_u32(c.edx, c.ecx)?;
    Ok((c.esi as i32) < c.ebx as i32)
}

/// Copy bits of the mask at `[esp + mask]` into the bitmap, bit `ESI` of the
/// mask to bit `EAX` of the bitmap.
fn copy_bit(c: &mut CpuAbi, m: &Guest, mask: u32) -> Step {
    c.ecx = c.esi;
    c.edx = 1;
    c.edx = shl(c, c.edx, c.ecx);
    c.ecx = stack(c, m, mask)?;
    c.ebp = 1;
    let set = logic(c, c.edx & c.ecx) != 0;
    c.ecx = c.eax;
    blend_bit(c, m, set)
}

fn set_permutation_state(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    if pc == 0x20_b050 {
        c.eax = low8(c.eax, logic8(c, 0));
        return state_of(c, m, true, 0x20_b099);
    }
    c.esi = zero(c);
    logic_flags(c, c.ebx);
    if c.ebx as i32 > 0 {
        push(c, m, c.edi)?;
        c.edi = m.u32(BITS)?;
        push(c, m, c.ebp)?;
        loop {
            cmp(c, c.esi, 0x20);
            if c.esi as i32 >= 0x20 {
                break;
            }
            copy_bit(c, m, 0x14)?;
            if !store_bit(c, m)? {
                break;
            }
        }
        c.ebp = pop(c, m)?;
        c.edi = pop(c, m)?;
    }
    c.esi = pop(c, m)?;
    c.eax = low8(c.eax, 1);
    c.ebx = pop(c, m)?;
    m.ret(c, 4)
}

/// Choose the next permutation from those not yet played.
fn pick_permutation(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x20_b140 => {
            sub_esp(c, 0x14);
            push(c, m, c.esi)?;
            c.esi = stack(c, m, 0x20)?;
            logic_flags(c, c.esi);
            if c.esi != 0 {
                m.set_u8(c.esi, 0)?;
            }
            cmp(c, c.eax, NONE);
            if c.eax != NONE {
                c.ecx = m.u32(TAGS)?;
                c.eax = tag_offset(c, c.eax);
                c.ecx = m.u32(at(c.eax, c.ecx).wrapping_add(8))?;
                let kind = m.u8(at(c.ecx, 0xa))?;
                cmp8(c, kind, 1);
                store(c, m, 0x14, c.ecx)?;
                if kind == 1 {
                    c.eax = sx16(m.u16(at(c.ecx, 8))?);
                    c.edx = c.eax.wrapping_mul(3);
                    c.eax = m.u32(GESTALT)?;
                    c.eax = m.u32(at(c.eax, 0x24))?;
                    push(c, m, c.ebx)?;
                    push(c, m, c.ebp)?;
                    push(c, m, c.edi)?;
                    c.edi = sx16(m.u16(at(c.eax, c.edx.wrapping_mul(4)).wrapping_add(0xa))?);
                    c.eax = at(c.eax, c.edx.wrapping_mul(4));
                    push(c, m, c.ecx)?;
                    push(c, m, c.eax)?;
                    store(c, m, 0x18, c.edi)?;
                    return m.call(c, 0x21_9430, 0x20_b19d);
                }
            }
            c.eax = stack(c, m, 0x1c)?;
            m.set_u8(c.eax, 0xff)?;
            m.set_u8(at(c.eax, 1), 0xff)?;
            c.esi = pop(c, m)?;
            add_esp(c, 0x14);
            m.ret(c, 8)
        }
        0x20_b19d => {
            cmp(c, c.edi, 1);
            store(c, m, 0x14, c.eax)?;
            if c.edi == 1 {
                logic_flags(c, c.esi);
                c.ecx = stack(c, m, 0x28)?;
                m.set_u8(at(c.ecx, 1), 0)?;
                if c.esi == 0 {
                    return finish_pick(c, m);
                }
                c.edi = pop(c, m)?;
                c.ebp = pop(c, m)?;
                m.set_u8(c.esi, 1)?;
                c.edx = c.ecx;
                c.ebx = pop(c, m)?;
                m.set_u8(c.edx, 0)?;
                c.esi = pop(c, m)?;
                add_esp(c, 0x14);
                return m.ret(c, 8);
            }
            cmp(c, c.eax, NONE);
            if c.eax == NONE {
                push(c, m, c.edi)?;
                c.ecx = zero(c);
                return m.call(c, 0x20_b100, 0x20_b390);
            }
            c.esi = zero(c);
            c.eax = c.edi;
            store(c, m, 0x18, c.esi)?;
            c.ebp = zero(c);
            m.call(c, 0x13_e3c0, 0x20_b1e0)
        }
        0x20_b1e0 => gather_bits(c, m),
        0x20_b2b2 => apply_pick(c, m),
        _ => {
            c.ecx = stack(c, m, 0x28)?;
            m.set_u8(at(c.ecx, 1), c.eax as u8)?;
            finish_pick(c, m)
        }
    }
}

fn finish_pick(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.edx = stack(c, m, 0x28)?;
    c.edi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.set_u8(c.edx, 0)?;
    c.esi = pop(c, m)?;
    add_esp(c, 0x14);
    m.ret(c, 8)
}

/// `0x20b1e0`: read the played bits of this sound into `ESI` and of its
/// second run into `EBP`, then ask for a choice.
fn gather_bits(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.ebx = sx16(c.eax as u16);
    c.edx = zero(c);
    logic_flags(c, c.edi);
    let count = c.edi as i32;
    c.edi = m.u32(BITS)?;
    store(c, m, 0x1c, c.ebx)?;
    if count > 0 {
        loop {
            c.eax = stack(c, m, 0x14)?;
            c.eax = add(c, c.eax, c.edx);
            c.ecx = c.eax;
            c.ecx = logic(c, c.ecx & 0x1f);
            c.ebx = 1;
            c.ebx = shl(c, c.ebx, c.ecx);
            c.eax = sar(c, c.eax, 5);
            c.ecx = m.u32(at(c.edi, c.eax.wrapping_mul(4)))?;
            c.eax = 1;
            let set = logic(c, c.ecx & c.ebx) != 0;
            c.ecx = c.edx;
            c.eax = shl(c, c.eax, c.ecx);
            if set {
                c.esi = logic(c, c.esi | c.eax);
            } else {
                c.eax = !c.eax;
                c.esi = logic(c, c.esi & c.eax);
            }
            c.eax = stack(c, m, 0x10)?;
            c.edx = inc(c, c.edx);
            cmp(c, c.edx, c.eax);
            if c.edx as i32 >= c.eax as i32 {
                break;
            }
        }
        c.ebx = stack(c, m, 0x1c)?;
        store(c, m, 0x18, c.esi)?;
    }
    c.eax = zero(c);
    logic_flags(c, c.ebx);
    if c.ebx as i32 > 0 {
        c.ecx = stack(c, m, 0x14)?;
        c.edx = stack(c, m, 0x10)?;
        c.edx = add(c, c.edx, c.ecx);
        loop {
            c.ecx = c.edx;
            c.ecx = logic(c, c.ecx & 0x1f);
            c.esi = 1;
            c.esi = shl(c, c.esi, c.ecx);
            c.ecx = c.edx;
            c.ecx = sar(c, c.ecx, 5);
            let set = bit(c, m, c.edi, c.ecx, c.esi)?;
            c.ecx = c.eax;
            c.esi = 1;
            c.esi = shl(c, c.esi, c.ecx);
            if set {
                c.ebp = logic(c, c.ebp | c.esi);
            } else {
                c.esi = !c.esi;
                c.ebp = logic(c, c.ebp & c.esi);
            }
            c.eax = inc(c, c.eax);
            c.edx = inc(c, c.edx);
            cmp(c, c.eax, c.ebx);
            if c.eax as i32 >= c.ebx as i32 {
                break;
            }
        }
    }
    c.edx = m.u32(0x004e_6948)?;
    c.esi = m.u32(at(c.edx, 8))?;
    c.ecx = low8(c.ecx, m.u8(0x004f_55e1)?);
    c.edx = stack(c, m, 0x2c)?;
    cmp(c, c.esi, 1);
    c.eax = low8(c.eax, u8::from(c.esi != 1));
    let al = c.eax as u8;
    c.eax = low8(c.eax, dec_width(c, al.into(), 8) as u8);
    c.eax = low8(c.eax, logic8(c, c.eax as u8 & c.ecx as u8));
    m.set_u8(at(c.esp, 0x1c), c.eax as u8)?;
    c.ecx = stack(c, m, 0x1c)?;
    c.eax = m.u32(0x004e_7408)?;
    push(c, m, c.ecx)?;
    push(c, m, c.edx)?;
    c.eax = add(c, c.eax, 4);
    push(c, m, c.eax)?;
    c.eax = stack(c, m, 0x2c)?;
    push(c, m, c.ebp)?;
    c.esi = at(c.esp, 0x28);
    c.ecx = zero(c);
    m.call(c, 0x21_9110, 0x20_b2b2)
}

/// `0x20b2b2`: record the choice and write both runs of bits back.
fn apply_pick(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.ecx = stack(c, m, 0x28)?;
    c.esi = zero(c);
    logic_flags(c, c.ebx);
    let count = c.ebx as i32;
    m.set_u8(at(c.ecx, 1), c.eax as u8)?;
    if count > 0 {
        c.edx = stack(c, m, 0x14)?;
        c.eax = stack(c, m, 0x10)?;
        c.eax = add(c, c.eax, c.edx);
        loop {
            c.ecx = c.esi;
            c.edx = 1;
            c.edx = shl(c, c.edx, c.ecx);
            c.ecx = stack(c, m, 0x28)?;
            c.ecx = m.u8(at(c.ecx, 1))? as i8 as u32;
            let set = logic(c, c.ecx & c.edx) != 0;
            c.ebp = 1;
            c.ecx = c.eax;
            if set {
                c.ecx = logic(c, c.ecx & 0x1f);
                c.edx = c.eax;
                c.edx = sar(c, c.edx, 5);
                c.ebp = shl(c, c.ebp, c.ecx);
                c.ecx = m.u32(at(c.edi, c.edx.wrapping_mul(4)))?;
                c.edx = at(c.edi, c.edx.wrapping_mul(4));
                c.ecx = logic(c, c.ecx | c.ebp);
            } else {
                c.ecx = sar(c, c.ecx, 5);
                c.edx = at(c.edi, c.ecx.wrapping_mul(4));
                c.ecx = c.eax;
                c.ecx = logic(c, c.ecx & 0x1f);
                c.ebp = shl(c, c.ebp, c.ecx);
                c.ecx = m.u32(c.edx)?;
                c.ebp = !c.ebp;
                c.ecx = logic(c, c.ecx & c.ebp);
            }
            if !store_bit(c, m)? {
                break;
            }
        }
    }
    c.ebx = stack(c, m, 0x10)?;
    c.esi = zero(c);
    logic_flags(c, c.ebx);
    if c.ebx as i32 > 0 {
        c.eax = stack(c, m, 0x14)?;
        loop {
            copy_bit(c, m, 0x18)?;
            if !store_bit(c, m)? {
                break;
            }
        }
    }
    finish_pick(c, m)
}

/// Whether any of the five permutations after the chosen one has played.
fn sound_delayed(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x20_b5c0 => {
            push(c, m, c.ebx)?;
            c.ebx = low8(c.ebx, logic8(c, 0));
            cmp(c, c.eax, NONE);
            if c.eax != NONE {
                c.ecx = m.u32(TAGS)?;
                c.eax = tag_offset(c, c.eax);
                c.eax = m.u32(at(c.eax, c.ecx).wrapping_add(8))?;
                let kind = m.u8(at(c.eax, 0xa))?;
                cmp8(c, kind, 1);
                if kind == 1 {
                    c.ecx = sx16(m.u16(at(c.eax, 8))?);
                    push(c, m, c.esi)?;
                    c.edx = c.ecx.wrapping_mul(3);
                    c.ecx = m.u32(GESTALT)?;
                    c.ecx = m.u32(at(c.ecx, 0x24))?;
                    push(c, m, c.edi)?;
                    c.esi = at(c.ecx, c.edx.wrapping_mul(4));
                    push(c, m, c.eax)?;
                    push(c, m, c.esi)?;
                    return m.call(c, 0x21_9430, 0x20_b600);
                }
            }
            c.eax = low8(c.eax, c.ebx as u8);
        }
        0x20_b600 => {
            c.edi = c.eax;
            cmp(c, c.edi, NONE);
            if c.edi != NONE {
                c.edx = sx16(m.u16(at(c.esi, 0xa))?);
                c.eax = c.edx;
                return m.call(c, 0x13_e3c0, 0x20_b612);
            }
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.eax = low8(c.eax, c.ebx as u8);
        }
        _ => {
            c.esi = m.u32(BITS)?;
            c.eax = sx16(c.eax as u16);
            c.eax = add(c, c.eax, c.edx);
            c.eax = add(c, c.eax, c.edi);
            c.edx = zero(c);
            let played = loop {
                c.ecx = c.eax;
                c.ecx = logic(c, c.ecx & 0x1f);
                c.edi = 1;
                c.edi = shl(c, c.edi, c.ecx);
                c.ecx = c.eax;
                c.ecx = sar(c, c.ecx, 5);
                if bit(c, m, c.esi, c.ecx, c.edi)? {
                    break true;
                }
                c.edx = inc(c, c.edx);
                c.eax = inc(c, c.eax);
                cmp(c, c.edx, 5);
                if c.edx as i32 >= 5 {
                    break false;
                }
            };
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.eax = low8(c.eax, if played { 1 } else { c.ebx as u8 });
        }
    }
    c.ebx = pop(c, m)?;
    m.ret(c, 0)
}
