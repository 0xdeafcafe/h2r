//! Integer AI behaviour callbacks that move an actor between behaviours: swarm
//! and panic controls, desires, searches, vehicle use and the decision tree's
//! walkers. Each runs from its entry, or a return to it, up to the next call,
//! leaving retail's registers, flags, stack and memory.
//! See docs/recompiler/emit/lift-pruning.md.

use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, inc_flags, logic_flags, sub_flags};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

use crate::callback_abi::{fnv64, pop, push};

pub(crate) const FEATURE: &str = "host:behavior_transition";
pub(crate) const NAME: &str = "Behaviour transition";

// Globals, each a pointer to a pool whose records are at `+0x44`.
const ACTORS: u32 = 0x4f_55f0;
const OBJECTS: u32 = 0x4e_0300;
const SQUADS: u32 = 0x50_2414;
const REFS: u32 = 0x50_2418;
const CLUMPS: u32 = 0x50_2420;
const PROPS: u32 = 0x50_2424;
const SWARMS: u32 = 0x50_44c8;
const EFFECTS: u32 = 0x4e_8c24;
// Other globals.
/// The answer words of the "next behaviour" slots.
const NEXT_DONE: u32 = 0x46_fbe4;
const NEXT_STAY: u32 = 0x46_fbe8;
const NEXT_FAIL: u32 = 0x46_fbec;
/// The behaviour descriptors, by behaviour index.
const BEHAVIORS: u32 = 0x46_eeb8;
/// The descriptor field value of a behaviour that is switched off.
const DISABLED: u32 = 0x46_f348;
/// The flags a behaviour must all carry.
const REQUIRED: u32 = 0x4e_e4ec;
/// One bit for each enabled behaviour.
const ENABLED: u32 = 0x55_7c40;
/// The tag instances, sixteen bytes each with the data at `+8`.
const TAGS: u32 = 0x4e_3b44;
const GAME_TIME: u32 = 0x51_0c54;

const ACTOR_STRIDE: u32 = 0x888;
const REF_STRIDE: u32 = 0x3c;
const SQUAD_STRIDE: u32 = 0x124;
const PROP_STRIDE: u32 = 0xbc;
const NONE: u32 = u32::MAX;
/// Yield long guest walks at their back edges, including cyclic chains.
const MAX_LINKS: u32 = 256;

// Callees named more than once.
const ACTOR_QUERY: u32 = 0x26_f0c0;
const UNIT_REQUEST: u32 = 0x26_ba60;
const ACTOR_SPEAK: u32 = 0x1f_b7e0;
const OBJECT_QUERY: u32 = 0x0c_8a40;
const DECIDE_NODE: u32 = 0x1a_7430;
const DECIDE: u32 = 0x1a_75f0;

type Step = Result<TransferAbi, GuestFault>;
/// Runs from `pc`, the entry or a resume, to the next call or the return.
type Run = fn(u32, &mut CpuAbi, &mut Guest) -> Step;

struct Method {
    entry: u32,
    len: usize,
    /// FNV-1a of the retail body.
    hash: u64,
    /// The addresses its calls return to.
    resumes: &'static [u32],
    run: Run,
}

const fn method(entry: u32, len: usize, hash: u64, resumes: &'static [u32], run: Run) -> Method {
    Method {
        entry,
        len,
        hash,
        resumes,
        run,
    }
}

/// Every direct callee with the bytes of arguments it pops. `update_running_child`
/// also calls through the behaviour's descriptor.
#[rustfmt::skip]
const CALLEES: &[(u32, u32)] = &[
    (0x0b_af40, 0), (0x0c_8200, 0), (OBJECT_QUERY, 16), (0x0c_8f60, 4),
    (0x16_bae0, 0), (0x1a_6fe0, 0), (0x1a_7030, 12), (0x1a_73c0, 12),
    (DECIDE_NODE, 20), (DECIDE, 44), (0x1b_8d80, 8), (0x1b_aae0, 20),
    (0x1b_b1d0, 24), (0x1c_8df0, 24), (0x1d_f560, 0), (0x1e_2030, 0),
    (0x1e_3b00, 16), (0x1e_4b50, 0), (0x1e_4e50, 0), (ACTOR_SPEAK, 8),
    (0x20_4d30, 0), (0x21_0850, 0), (0x25_d420, 4), (0x25_d690, 0),
    (0x25_d740, 0), (0x26_2b40, 4), (0x26_76d0, 0), (UNIT_REQUEST, 8),
    (0x26_e940, 0), (0x26_eae0, 8), (0x26_ecc0, 4), (0x26_f060, 0),
    (ACTOR_QUERY, 0), (0x27_2af0, 0), (0x27_2d90, 0), (0x27_2e20, 0),
];

#[rustfmt::skip]
static METHODS: &[Method] = &[
    method(0x1a_6ea0, 182, 0x497e_7eb1_9825_e7a4, &[], construct_child_list),
    method(0x1a_7030, 445, 0x4697_e3e5_ecce_b660, &[0x1a_70f6], update_running_child),
    method(0x1a_75f0, 420, 0xf75b_b0bb_2233_0502, &[0x1a_7640, 0x1a_7674, 0x1a_7702, 0x1a_773e], decide_internal),
    method(0x1a_78a0, 312, 0xe168_9835_2d0a_e55e, &[0x1a_78f8, 0x1a_7937, 0x1a_7980, 0x1a_79b7], decide_sequential_looping),
    method(0x1a_b3d0, 220, 0x905f_b14f_cd5e_b109, &[0x1a_b437], vehicle_ram_desire),
    method(0x1a_c570, 147, 0xe660_4527_0635_2d98, &[0x1a_c59f], cover_next),
    method(0x1b_0400, 317, 0xa3b6_9b10_4238_19c5, &[0x1b_044a, 0x1b_047a, 0x1b_0487, 0x1b_049c, 0x1b_04b3, 0x1b_04e7, 0x1b_051d], flee_position_exposed),
    method(0x1b_0d50, 228, 0x7cd8_ad67_679f_e3e4, &[0x1b_0d77, 0x1b_0d8f, 0x1b_0d9c, 0x1b_0db4], formation_activate),
    method(0x1b_1d90, 273, 0xbb36_d247_c0f7_2361, &[0x1b_1dcd, 0x1b_1dd2, 0x1b_1e04, 0x1b_1e15, 0x1b_1e39, 0x1b_1e40, 0x1b_1e8a], formation_select_actors),
    method(0x1b_2630, 308, 0xd93d_8a0b_f0d9_7603, &[0x1b_26c6, 0x1b_26e9, 0x1b_2707], investigate_next),
    method(0x1b_4680, 295, 0x465b_578d_9f7d_ecd5, &[0x1b_46eb, 0x1b_4705, 0x1b_472a, 0x1b_477a], presearch_desire),
    method(0x1b_4d90, 217, 0x16f9_746f_4c12_5344, &[0x1b_4e18, 0x1b_4e30], presearch_deactivate),
    method(0x1b_5aa0, 349, 0xaf5a_fc97_5cc5_c870, &[0x1b_5b5b, 0x1b_5b85, 0x1b_5b9d], search_next),
    method(0x1b_6740, 306, 0xc958_e5b9_bd85_9e43, &[0x1b_67b6, 0x1b_6800, 0x1b_6820, 0x1b_6848], pursuit_select_actors),
    method(0x1b_8f30, 379, 0xb7de_3c17_e911_50eb, &[0x1b_8f84, 0x1b_9005, 0x1b_9038, 0x1b_905a, 0x1b_9070], vehicle_seats_available),
    method(0x1b_90b0, 219, 0x19b9_a7ff_f76a_7d52, &[0x1b_90f0, 0x1b_9173], friendly_vehicle),
    method(0x1b_9e70, 332, 0xaab5_4bf3_05f8_4af4, &[0x1b_9ea5, 0x1b_9f3e, 0x1b_9f4f, 0x1b_9f5a, 0x1b_9f8b], vehicle_update_seat),
    method(0x1b_9fc0, 205, 0xb8b0_7825_3414_3517, &[0x1b_a00f, 0x1b_a07d], vehicle_desire),
    method(0x1b_a3f0, 239, 0xee73_5170_3927_2af8, &[0x1b_a478], vehicle_deactivate),
    method(0x1b_c6d0, 307, 0xa9e9_4bae_b789_5e46, &[0x1b_c757, 0x1b_c79b, 0x1b_c7bb], vehicle_pickup_desire),
    method(0x1b_d890, 452, 0x271b_5813_c825_9fef, &[0x1b_d931, 0x1b_d96c, 0x1b_d979, 0x1b_d99b], vehicle_flip_activate),
    method(0x1b_ed40, 246, 0x517b_a506_ef18_0537, &[], emerge_control),
    method(0x25_51c0, 45, 0xa30f_4d32_7270_adf7, &[], blind_panic_desire),
    method(0x25_5520, 71, 0xc2f1_11ef_1fce_29a6, &[], blind_panic_deactivate),
    method(0x25_5660, 77, 0xe1b4_b47a_c4bb_0c4e, &[], blind_panic_control),
    method(0x25_6260, 93, 0xc401_ba7c_4011_f35a, &[0x25_6286], swarm_scatter_desire),
    method(0x25_62c0, 61, 0x5f0e_4deb_d99a_469c, &[], swarm_scatter_deactivate),
    method(0x25_6460, 55, 0xa6de_1c98_82b5_b477, &[], swarm_scatter_control),
    method(0x25_64a0, 49, 0x592d_a3dc_ada4_6d31, &[], swarm_attack_next),
    method(0x25_64e0, 55, 0x884c_1afb_90bb_9dc6, &[], swarm_attack_control),
    method(0x25_6680, 55, 0x856c_5063_7413_e16a, &[], support_attack_control),
    method(0x25_6790, 113, 0x9a74_c6c2_83ac_96d0, &[], prop_ref_infectable),
];

// Operands.

fn at(base: u32, offset: u32) -> u32 {
    base.wrapping_add(offset)
}

/// `[base + offset]`.
fn get(m: &Guest, base: u32, offset: u32) -> Result<u32, GuestFault> {
    m.u32(at(base, offset))
}

fn get16(m: &Guest, base: u32, offset: u32) -> Result<u16, GuestFault> {
    m.read(at(base, offset)).map(u16::from_le_bytes)
}

fn get8(m: &Guest, base: u32, offset: u32) -> Result<u8, GuestFault> {
    m.u8(at(base, offset))
}

fn put(m: &mut Guest, base: u32, offset: u32, value: u32) -> Result<(), GuestFault> {
    m.set_u32(at(base, offset), value)
}

fn put16(m: &mut Guest, base: u32, offset: u32, value: u16) -> Result<(), GuestFault> {
    m.write(at(base, offset), value.to_le_bytes())
}

fn put8(m: &mut Guest, base: u32, offset: u32, value: u8) -> Result<(), GuestFault> {
    m.set_u8(at(base, offset), value)
}

/// Sign-extends a word, as `movsx`.
fn sx(value: u16) -> u32 {
    value as i16 as u32
}

fn low8(reg: &mut u32, value: u8) {
    *reg = *reg & !0xff | u32::from(value);
}

fn low16(reg: &mut u32, value: u16) {
    *reg = *reg & !0xffff | u32::from(value);
}

/// Pushes `words` in order, then calls `target`.
fn call(c: &mut CpuAbi, m: &mut Guest, words: &[u32], target: u32, resume: u32) -> Step {
    for &word in words {
        push(c, m, word)?;
    }
    m.call(c, target, resume)
}

// Flags.

/// `and`, `or`, `xor` or `test` on 32 bits.
fn logic(c: &mut CpuAbi, value: u32) -> u32 {
    logic_flags(c, value);
    value
}

fn test8(c: &mut CpuAbi, value: u8) {
    logic_flags(c, value as i8 as u32);
}

fn test16(c: &mut CpuAbi, value: u16) {
    logic_flags(c, sx(value));
}

fn add(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(c, a, b);
    a.wrapping_add(b)
}

fn sub(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    sub_flags(c, a, b, 32);
    a.wrapping_sub(b)
}

fn cmp(c: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(c, a, b, 32);
}

fn cmp16(c: &mut CpuAbi, a: u16, b: u16) {
    sub_flags(c, a.into(), b.into(), 16);
}

fn cmp8(c: &mut CpuAbi, a: u8, b: u8) {
    sub_flags(c, a.into(), b.into(), 8);
}

fn inc(c: &mut CpuAbi, value: u32) -> u32 {
    inc_flags(c, value);
    value.wrapping_add(1)
}

/// `dec`, which keeps CF.
fn dec(c: &mut CpuAbi, value: u32) -> u32 {
    let carry = c.eflags & 1;
    let defined = c.eflags_defined & 1;
    let result = sub(c, value, 1);
    c.eflags = c.eflags & !1 | carry;
    c.eflags_defined = c.eflags_defined & !1 | defined;
    result
}

/// `shl value, cl` or by an immediate: CF is the last bit out, OF is defined
/// for one bit only, and a zero count leaves the flags.
fn shl(c: &mut CpuAbi, value: u32, count: u32) -> u32 {
    let count = count & 31;
    if count == 0 {
        return value;
    }
    let result = logic(c, value << count);
    let carry = value >> (32 - count) & 1;
    c.eflags |= carry;
    if count == 1 {
        c.eflags |= (result >> 31 ^ carry) << 11;
    } else {
        c.eflags_defined &= !0x800;
    }
    result
}

/// `shr` or `sar` by more than one bit; `result` is the shifted value.
fn shifted_right(c: &mut CpuAbi, value: u32, result: u32, count: u32) -> u32 {
    logic(c, result);
    c.eflags |= value >> (count - 1) & 1;
    c.eflags_defined &= !0x800;
    result
}

fn shr(c: &mut CpuAbi, value: u32, count: u32) -> u32 {
    shifted_right(c, value, value >> count, count)
}

fn sar(c: &mut CpuAbi, value: u32, count: u32) -> u32 {
    shifted_right(c, value, ((value as i32) >> count) as u32, count)
}

/// `and reg, 0xffff; imul reg, stride`, which cannot overflow: `imul` leaves
/// CF and OF clear and the other status flags undefined.
fn offset(c: &mut CpuAbi, handle: u32, stride: u32) -> u32 {
    let index = logic(c, handle & 0xffff);
    c.eflags &= !0x8d5;
    c.eflags_defined = c.eflags_defined & !0x8d5 | 0x801;
    index.wrapping_mul(stride)
}

/// `neg al; sbb al, al; inc al`: AL becomes whether it was zero.
fn al_is_zero(c: &mut CpuAbi) {
    let set = c.eax as u8 != 0;
    cmp8(c, 0, u8::from(set));
    let al = 0u8.wrapping_sub(u8::from(set));
    inc_flags(c, al as i8 as u32);
    low8(&mut c.eax, al.wrapping_add(1));
}

/// The step of a string instruction.
fn stride(c: &CpuAbi) -> u32 {
    if c.eflags & 0x400 == 0 {
        4
    } else {
        4u32.wrapping_neg()
    }
}

// Swarm and blind panic.

/// `eax = actor(arg 1)`, through `ecx` and `edx`.
fn actor_argument(c: &mut CpuAbi, m: &Guest) -> Result<(), GuestFault> {
    c.eax = get(m, c.esp, 4)?;
    c.ecx = m.u32(ACTORS)?;
    c.edx = get(m, c.ecx, 0x44)?;
    c.eax = offset(c, c.eax, ACTOR_STRIDE);
    c.eax = add(c, c.eax, c.edx);
    Ok(())
}

/// `0x2551c0`: wanted while the actor has no unit.
fn blind_panic_desire(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edx = get(m, c.esp, 4)?;
    c.eax = m.u32(ACTORS)?;
    c.ecx = get(m, c.eax, 0x44)?;
    c.edx = offset(c, c.edx, ACTOR_STRIDE);
    push(c, m, c.esi)?;
    c.esi = get(m, at(c.edx, c.ecx), 0x18)?;
    c.eax = logic(c, 0);
    cmp(c, c.esi, NONE);
    low8(&mut c.eax, u8::from(c.esi == NONE));
    c.esi = pop(c, m)?;
    c.eax = dec(c, c.eax);
    c.eax = logic(c, c.eax & 3);
    m.ret(c, 4)
}

/// `0x255520`: clears the panic bit of the actor's unit.
fn blind_panic_deactivate(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = get(m, c.esp, 4)?;
    c.ecx = m.u32(ACTORS)?;
    c.edx = get(m, c.ecx, 0x44)?;
    c.ecx = m.u32(OBJECTS)?;
    c.eax = offset(c, c.eax, ACTOR_STRIDE);
    c.eax = get(m, at(c.eax, c.edx), 0x18)?;
    c.edx = get(m, c.ecx, 0x44)?;
    c.eax = logic(c, c.eax & 0xffff);
    c.eax *= 3;
    c.eax = get(m, at(c.edx, c.eax * 4), 8)?;
    c.ecx = get(m, c.eax, 0x134)?;
    c.eax = add(c, c.eax, 0x134);
    c.ecx = logic(c, c.ecx & 0xffdf_ffff);
    put(m, c.eax, 0, c.ecx)?;
    m.ret(c, 8)
}

/// `0x255660`: heads for the panic position.
fn blind_panic_control(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    actor_argument(c, m)?;
    c.edx = get(m, c.esp, 8)?;
    c.edx = add(c, c.edx, 0x10);
    push(c, m, c.esi)?;
    c.esi = get(m, c.edx, 0)?;
    c.ecx = at(c.eax, 0x458);
    put(m, c.ecx, 0, c.esi)?;
    c.esi = get(m, c.edx, 4)?;
    put(m, c.ecx, 4, c.esi)?;
    c.edx = get(m, c.edx, 8)?;
    put(m, c.ecx, 8, c.edx)?;
    put(m, c.eax, 0x450, 0x400_0089)?;
    put8(m, c.eax, 0x456, 1)?;
    c.esi = pop(c, m)?;
    m.ret(c, 8)
}

/// `0x256260`: wanted when the swarm has grown past the threshold.
fn swarm_scatter_desire(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc != 0x25_6286 {
        c.eax = m.u32(ACTORS)?;
        c.edx = get(m, c.eax, 0x44)?;
        push(c, m, c.ebx)?;
        c.ebx = get(m, c.esp, 8)?;
        push(c, m, c.esi)?;
        c.esi = c.ebx;
        c.esi = offset(c, c.esi, ACTOR_STRIDE);
        push(c, m, c.edi)?;
        c.edi = logic(c, 0);
        c.esi = add(c, c.esi, c.edx);
        return m.call(c, 0x1e_4b50, 0x25_6286);
    }
    logic(c, c.eax);
    if c.eax != 0 {
        c.ecx = get(m, c.esi, 0x1c)?;
        c.edx = m.u32(SWARMS)?;
        c.edx = get(m, c.edx, 0x44)?;
        c.ecx = offset(c, c.ecx, 0x34);
        let size = get16(m, at(c.ecx, c.edx), 0x1c)?;
        low16(&mut c.ecx, size);
        let limit = get16(m, c.eax, 0)?;
        cmp16(c, size, limit);
        if size as i16 > limit as i16 {
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.eax = 3;
            c.ebx = pop(c, m)?;
            return m.ret(c, 4);
        }
    }
    low16(&mut c.eax, c.edi as u16);
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 4)
}

/// `0x2562c0`: resets the swarm's scatter count.
fn swarm_scatter_deactivate(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    actor_argument(c, m)?;
    c.eax = get(m, c.eax, 0x1c)?;
    cmp(c, c.eax, NONE);
    if c.eax != NONE {
        c.edx = m.u32(SWARMS)?;
        c.ecx = get(m, c.edx, 0x44)?;
        c.eax = offset(c, c.eax, 0x34);
        put16(m, at(c.eax, c.ecx), 0x1c, 0)?;
    }
    m.ret(c, 8)
}

/// `0x256460`.
fn swarm_scatter_control(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    actor_argument(c, m)?;
    c.edx = get(m, c.eax, 0x338)?;
    put8(m, c.eax, 0x4a4, 6)?;
    put8(m, c.eax, 0x4a5, 2)?;
    put(m, c.eax, 0x4a8, c.edx)?;
    m.ret(c, 8)
}

/// `0x2564e0`.
fn swarm_attack_control(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    actor_argument(c, m)?;
    c.edx = get(m, c.eax, 0x338)?;
    put8(m, c.eax, 0x4a4, 1)?;
    put8(m, c.eax, 0x4a5, 2)?;
    put(m, c.eax, 0x4a8, c.edx)?;
    m.ret(c, 8)
}

/// `0x256680`.
fn support_attack_control(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    actor_argument(c, m)?;
    c.edx = get(m, c.eax, 0x338)?;
    put8(m, c.eax, 0x4a5, 2)?;
    put(m, c.eax, 0x4a8, c.edx)?;
    put8(m, c.eax, 0x4a4, 3)?;
    m.ret(c, 8)
}

/// `0x2564a0`: stays while the actor has a squad.
fn swarm_attack_next(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = get(m, c.esp, 4)?;
    c.edx = m.u32(ACTORS)?;
    c.edx = get(m, c.edx, 0x44)?;
    c.eax = m.u32(0x47_0be8)?;
    c.ecx = offset(c, c.ecx, ACTOR_STRIDE);
    let reference = get(m, at(c.ecx, c.edx), 0x338)?;
    cmp(c, reference, NONE);
    if reference != NONE {
        let answer = get16(m, 0x47_0bec, 0)?;
        low16(&mut c.eax, answer);
    }
    m.ret(c, 12)
}

/// `0x256790`: whether the prop reference in ECX can be infected.
fn prop_ref_infectable(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edx = m.u32(REFS)?;
    c.ecx = offset(c, c.ecx, REF_STRIDE);
    push(c, m, c.esi)?;
    c.esi = get(m, c.edx, 0x44)?;
    let state = get16(m, at(c.ecx, c.esi), 0x24)?;
    low16(&mut c.edx, state);
    c.ecx = add(c, c.ecx, c.esi);
    low8(&mut c.eax, 0);
    test8(c, 0);
    cmp16(c, state, 1);
    c.esi = pop(c, m)?;
    if (state as i16) < 1 {
        return m.ret(c, 0);
    }
    cmp16(c, state, 2);
    if state as i16 > 2 {
        return m.ret(c, 0);
    }
    let kind = get16(m, c.ecx, 0x18)?;
    cmp16(c, kind, 7);
    if kind != 7 {
        return m.ret(c, 0);
    }
    c.ecx = get(m, c.ecx, 0x20)?;
    c.edx = m.u32(OBJECTS)?;
    c.edx = get(m, c.edx, 0x44)?;
    c.ecx = logic(c, c.ecx & 0xffff);
    c.ecx *= 3;
    c.ecx = get(m, at(c.edx, c.ecx * 4), 8)?;
    let flags = get8(m, c.ecx, 0x10a)? >> 2;
    low8(&mut c.edx, flags);
    test8(c, flags & 1);
    if flags & 1 != 0 {
        let kind = get8(m, c.ecx, 0xaa)?;
        low8(&mut c.edx, kind);
        test8(c, kind);
        if kind == 0 {
            let traits = get8(m, c.ecx, 0x19)?;
            low8(&mut c.ecx, traits);
            test8(c, traits & 1);
            if traits & 1 != 0 {
                test8(c, traits & 2);
                if traits & 2 != 0 {
                    return m.ret(c, 0);
                }
            }
            low8(&mut c.eax, 1);
        }
    }
    m.ret(c, 0)
}

// The decision tree.

/// `0x1a6ea0`: lists the children of a node that apply.
fn construct_child_list(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    push(c, m, c.ecx)?;
    c.ecx = m.u32(NEXT_DONE)?;
    push(c, m, c.ebx)?;
    push(c, m, c.ebp)?;
    c.ebp = get(m, c.esp, 0x18)?;
    push(c, m, c.esi)?;
    push(c, m, c.edi)?;
    c.edi = get(m, c.esp, 0x1c)?;
    c.ebx = logic(c, 0);
    c.eax = logic(c, 0);
    c.esi = logic(c, 0);
    cmp(c, c.edi, c.ebx);
    put(m, c.esp, 0x10, c.ebx)?;
    if c.edi != 0 {
        let count = get16(m, c.edi, 8)?;
        low16(&mut c.edx, count);
        put16(m, c.esp, 0x10, count)?;
    }
    // EAX counts the listed children, so 0x32 of them end the walk.
    loop {
        let count = get16(m, c.esp, 0x10)?;
        cmp16(c, c.ebx as u16, count);
        let mut listed = false;
        let mut done = false;
        if (c.ebx as u16 as i16) < count as i16 {
            c.edi = get(m, c.edi, 4)?;
            c.edx = sx(c.ebx as u16);
            c.edx = at(c.edx, c.edx.wrapping_mul(2));
            c.edx = at(c.edi, c.edx.wrapping_mul(8));
            c.edi = sx(get16(m, c.edx, 0)?);
            cmp(c, c.edi, 4);
            match c.edi {
                0 => listed = true,
                2 => {
                    c.edi = sx(c.esi as u16);
                    c.edi = at(c.edi, c.edi.wrapping_mul(4));
                    let index = get16(m, at(c.ebp, c.edi.wrapping_mul(4)), 0)?;
                    low16(&mut c.edi, index);
                    let wanted = get16(m, c.edx, 2)?;
                    cmp16(c, index, wanted);
                    if index == wanted {
                        c.esi = inc(c, c.esi);
                        listed = true;
                    }
                }
                3 => {
                    let wanted = get16(m, c.edx, 2)?;
                    cmp16(c, c.ecx as u16, wanted);
                    listed = c.ecx as u16 == wanted;
                }
                4 => {
                    let limit = get16(m, c.esp, 0x24)?;
                    cmp16(c, c.esi as u16, limit);
                    done = (c.esi as u16 as i16) < limit as i16;
                    listed = !done;
                }
                _ => {}
            }
        }
        if listed {
            c.ebp = get(m, c.esp, 0x18)?;
            c.edi = sx(c.eax as u16);
            c.edx = add(c, c.edx, 4);
            put(m, c.ebp, c.edi.wrapping_mul(4), c.edx)?;
            c.ebp = get(m, c.esp, 0x20)?;
            c.ebx = inc(c, c.ebx);
        } else {
            if !done {
                let limit = get16(m, c.esp, 0x24)?;
                cmp16(c, c.esi as u16, limit);
                if c.esi as u16 as i16 >= limit as i16 {
                    break;
                }
            }
            c.edi = get(m, c.esp, 0x18)?;
            c.ecx = sx(c.esi as u16);
            c.ecx = at(c.ecx, c.ecx.wrapping_mul(4));
            c.edx = sx(c.eax as u16);
            c.ecx = at(c.ebp, c.ecx.wrapping_mul(4));
            put(m, c.edi, c.edx.wrapping_mul(4), c.ecx)?;
            let index = get16(m, c.ecx, 0)?;
            low16(&mut c.ecx, index);
            c.esi = inc(c, c.esi);
        }
        c.eax = inc(c, c.eax);
        cmp16(c, c.eax as u16, 0x32);
        if c.eax as u16 as i16 >= 0x32 {
            break;
        }
        c.edi = get(m, c.esp, 0x1c)?;
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.ecx = pop(c, m)?;
    m.ret(c, 0x10)
}

/// Whether the descriptor in `descriptor`'s flags and enable bit allow
/// behaviour EDX to run, using retail's registers for the mask and the bit.
fn enabled_bit(c: &mut CpuAbi, m: &Guest, bit: u32) -> Result<bool, GuestFault> {
    c.edx = sar(c, c.edx, 5);
    let word = get(m, ENABLED, c.edx.wrapping_mul(4))?;
    logic(c, word & bit);
    Ok(word & bit != 0)
}

/// `0x1a7030`: ticks the running child, or picks the one it asks for.
fn update_running_child(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x1a_70f6 {
        let stay = get16(m, NEXT_STAY, 0)?;
        cmp16(c, c.eax as u16, stay);
        if c.eax as u16 == stay {
            return child_answer(c, m);
        }
        return child_switch(c, m);
    }
    push(c, m, c.ecx)?;
    c.eax = get(m, c.esp, 8)?;
    c.ecx = m.u32(ACTORS)?;
    c.eax = offset(c, c.eax, ACTOR_STRIDE);
    push(c, m, c.ebx)?;
    push(c, m, c.ebp)?;
    push(c, m, c.esi)?;
    c.edx = sx(c.edx as u16);
    push(c, m, c.edi)?;
    let records = get(m, c.ecx, 0x44)?;
    c.eax = add(c, c.eax, records);
    c.edx = shl(c, c.edx, 6);
    c.edi = at(c.edx, c.eax);
    c.eax = m.u32(NEXT_DONE)?;
    c.esi = at(c.edi, 0xd0);
    c.edx = logic(c, NONE);
    let ticked = get16(m, c.esi, 2)?;
    cmp16(c, ticked, 0);
    put(m, c.esp, 0x10, c.edx)?;
    if ticked == 0 {
        let child = get16(m, c.esi, 0)?;
        low16(&mut c.ecx, child);
        test16(c, child);
        if child as i16 >= 0 {
            cmp16(c, child, 0x83);
            if (child as i16) < 0x83 {
                let running = get16(m, c.edi, 0x94)?;
                cmp16(c, running, c.edx as u16);
                if running != c.edx as u16 {
                    c.ebx = sx(child);
                    c.ebx = get(m, BEHAVIORS, c.ebx.wrapping_mul(4))?;
                    c.ebp = get(m, c.ebx, 8)?;
                    let disabled = m.u32(DISABLED)?;
                    cmp(c, c.ebp, disabled);
                    if c.ebp != disabled {
                        return child_tick(c, m);
                    }
                }
            }
        }
    }
    put16(m, c.edi, 0x94, c.edx as u16)?;
    child_report(c, m)
}

fn child_tick(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edx = m.u32(REQUIRED)?;
    c.ebp = get(m, c.ebx, 4)?;
    c.ebp = logic(c, c.ebp & c.edx);
    cmp(c, c.ebp, c.edx);
    if c.ebp == c.edx {
        c.edx = sx(c.ecx as u16);
        c.ecx = c.edx;
        c.ecx = logic(c, c.ecx & 0x1f);
        c.ebp = 1;
        c.ebp = shl(c, c.ebp, c.ecx);
        if enabled_bit(c, m, c.ebp)? {
            c.eax = get(m, c.ebx, 0x14)?;
            logic(c, c.eax);
            if c.eax == 0 {
                c.eax = m.u32(NEXT_STAY)?;
                return child_answer(c, m);
            }
            c.ecx = get(m, c.esp, 0x1c)?;
            c.edx = get(m, c.esp, 0x18)?;
            push(c, m, c.ecx)?;
            push(c, m, c.esi)?;
            push(c, m, c.edx)?;
            return m.call(c, c.eax, 0x1a_70f6);
        }
    }
    c.edx = logic(c, NONE);
    put16(m, c.edi, 0x94, c.edx as u16)?;
    child_report(c, m)
}

/// The running child keeps running.
fn child_answer(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let child = get16(m, c.esi, 0)?;
    low16(&mut c.ecx, child);
    c.edx = get(m, c.esp, 0x20)?;
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    put16(m, c.esp, 4, child)?;
    put16(m, c.edx, 0, child)?;
    c.ebx = pop(c, m)?;
    c.ecx = pop(c, m)?;
    m.ret(c, 12)
}

/// The child asked for another behaviour in AX.
fn child_switch(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let next = c.eax as u16;
    test16(c, next);
    put16(m, c.esi, 2, 1)?;
    if next as i16 >= 0 {
        cmp16(c, next, 0x83);
        if (next as i16) < 0x83 {
            c.ebx = m.u32(DISABLED)?;
            c.edx = sx(next);
            c.ecx = get(m, BEHAVIORS, c.edx.wrapping_mul(4))?;
            c.esi = get(m, c.ecx, 8)?;
            cmp(c, c.esi, c.ebx);
            if c.esi != c.ebx {
                c.esi = get(m, c.ecx, 4)?;
                c.ecx = m.u32(REQUIRED)?;
                c.esi = logic(c, c.esi & c.ecx);
                cmp(c, c.esi, c.ecx);
                if c.esi == c.ecx {
                    c.ecx = c.edx;
                    c.ecx = logic(c, c.ecx & 0x1f);
                    c.esi = 1;
                    c.esi = shl(c, c.esi, c.ecx);
                    if enabled_bit(c, m, c.esi)? {
                        c.edx = get(m, c.esp, 0x20)?;
                        c.edi = pop(c, m)?;
                        c.esi = pop(c, m)?;
                        low16(&mut c.ecx, next);
                        c.ebp = pop(c, m)?;
                        put(m, c.esp, 4, c.eax)?;
                        put16(m, c.edx, 0, next)?;
                        c.ebx = pop(c, m)?;
                        c.ecx = pop(c, m)?;
                        return m.ret(c, 12);
                    }
                }
            }
            c.edx = get(m, c.esp, 0x20)?;
            let child = get16(m, c.esp, 0x10)?;
            low16(&mut c.ecx, child);
            c.eax = m.u32(NEXT_DONE)?;
            put16(m, c.edi, 0x94, 0xffff)?;
            return child_close(c, m);
        }
    }
    let failed = get16(m, NEXT_FAIL, 0)?;
    cmp16(c, next, failed);
    put16(m, c.edi, 0x94, 0xffff)?;
    if next == failed {
        return child_report(c, m);
    }
    c.edx = get(m, c.esp, 0x20)?;
    let child = get16(m, c.esp, 0x10)?;
    low16(&mut c.ecx, child);
    c.eax = m.u32(NEXT_DONE)?;
    child_close(c, m)
}

fn child_report(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edx = get(m, c.esp, 0x20)?;
    let child = get16(m, c.esp, 0x10)?;
    low16(&mut c.ecx, child);
    child_close(c, m)
}

/// Writes the child index in CX through EDX and returns.
fn child_close(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    put16(m, c.edx, 0, c.ecx as u16)?;
    c.ebx = pop(c, m)?;
    c.ecx = pop(c, m)?;
    m.ret(c, 12)
}

/// Where `decide_internal` goes on.
enum Decide {
    /// `0x1a7616`: the child at BP.
    Child,
    /// `0x1a7640`: its guard list at EDI.
    Guard,
    /// `0x1a7674`: a guard's priority has come back.
    Guarded,
    /// `0x1a7691`: the next guard.
    NextGuard,
    /// `0x1a76b0`: the child itself.
    Body,
    /// `0x1a771b`: its impulses.
    Impulses,
    /// `0x1a7720`.
    Impulse,
    /// `0x1a773e`: an impulse's priority has come back.
    Impulsed,
    /// `0x1a7757`.
    NextImpulse,
    /// `0x1a775e`.
    NextChild,
}

/// The arguments of `DECIDE_NODE` for `node`, then the call.
fn weigh(c: &mut CpuAbi, m: &mut Guest, node: Option<u32>, resume: u32) -> Step {
    let (first, second) = if node.is_some() {
        c.ecx = get(m, c.esp, 0x38)?;
        c.edx = get(m, c.esp, 0x34)?;
        (c.ecx, c.edx)
    } else {
        c.eax = get(m, c.esp, 0x38)?;
        c.ecx = get(m, c.esp, 0x34)?;
        (c.eax, c.ecx)
    };
    push(c, m, first)?;
    push(c, m, second)?;
    if let Some(node) = node {
        c.ecx = at(c.esp, 0x1c);
        push(c, m, c.ecx)?;
        c.edx = at(c.esp, 0x24);
        push(c, m, c.edx)?;
        push(c, m, node)?;
        c.eax = get(m, c.esp, 0x38)?;
    } else {
        c.edx = at(c.esp, 0x1c);
        push(c, m, c.edx)?;
        c.eax = at(c.esp, 0x24);
        push(c, m, c.eax)?;
        c.eax = get(m, c.esp, 0x34)?;
        push(c, m, c.edi)?;
    }
    m.call(c, DECIDE_NODE, resume)
}

/// Keeps the priority just weighed when it beats ESI; true when it is final.
fn keep_best(c: &mut CpuAbi, m: &mut Guest) -> Result<bool, GuestFault> {
    c.eax = get(m, c.esp, 0x14)?;
    cmp16(c, c.eax as u16, c.esi as u16);
    if c.eax as u16 as i16 <= c.esi as u16 as i16 {
        return Ok(false);
    }
    cmp16(c, c.eax as u16, 1);
    c.ebx = get(m, c.esp, 0x18)?;
    c.esi = c.eax;
    put(m, c.esp, 0x1c, c.ebp)?;
    Ok(c.eax as u16 as i16 > 1)
}

/// `0x1a75f0`: the highest priority child among those from arg 3 to arg 4.
fn decide_internal(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    let mut state = match pc {
        0x1a_7640 => Decide::Guard,
        0x1a_7674 => Decide::Guarded,
        0x1a_7702 => {
            if keep_best(c, m)? {
                return decided(c, m);
            }
            Decide::Impulses
        }
        0x1a_773e => Decide::Impulsed,
        _ => {
            c.esp = sub(c, c.esp, 0x10);
            push(c, m, c.ebx)?;
            c.ebx = m.u32(NEXT_DONE)?;
            push(c, m, c.ebp)?;
            c.ebp = get(m, c.esp, 0x24)?;
            push(c, m, c.esi)?;
            c.esi = logic(c, 0);
            let end = get16(m, c.esp, 0x2c)?;
            cmp16(c, c.ebp as u16, end);
            put(m, c.esp, 0x18, NONE)?;
            if c.ebp as u16 as i16 >= end as i16 {
                return decided_tail(c, m);
            }
            push(c, m, c.edi)?;
            Decide::Child
        }
    };
    let mut links = 0..MAX_LINKS;
    loop {
        state = match state {
            Decide::Child => {
                let guarded = get8(m, c.esp, 0x40)?;
                low8(&mut c.eax, guarded);
                c.edi = logic(c, 0);
                test8(c, guarded);
                if guarded == 0 {
                    Decide::Body
                } else {
                    c.ecx = get(m, c.esp, 0x28)?;
                    c.eax = sx(c.ebp as u16);
                    c.edx = get(m, c.ecx, c.eax.wrapping_mul(4))?;
                    c.edi = get(m, c.edx, 0xc)?;
                    logic(c, c.edi);
                    if c.edi == 0 {
                        Decide::Body
                    } else {
                        put8(m, c.esp, 0x13, 0)?;
                        Decide::Guard
                    }
                }
            }
            Decide::Guard => {
                if links.next().is_none() {
                    return Ok(TransferAbi::resume(0x1a_7640));
                }
                let kind = get16(m, c.edi, 0x10)?;
                cmp16(c, kind, 2);
                if kind as i16 >= 2 {
                    let guarded = get8(m, c.esp, 0x13)?;
                    low8(&mut c.eax, guarded);
                    test8(c, guarded);
                    if guarded != 0 {
                        Decide::NextChild
                    } else {
                        Decide::Body
                    }
                } else {
                    let skip = get8(m, c.esp, 0x44)?;
                    low8(&mut c.eax, skip);
                    test8(c, skip);
                    let mut current = false;
                    if skip != 0 {
                        let start = get16(m, c.esp, 0x2c)?;
                        cmp16(c, c.ebp as u16, start);
                        current = c.ebp as u16 == start;
                    }
                    if current {
                        Decide::NextGuard
                    } else {
                        return weigh(c, m, None, 0x1a_7674);
                    }
                }
            }
            Decide::Guarded => {
                if keep_best(c, m)? {
                    return decided(c, m);
                }
                Decide::NextGuard
            }
            Decide::NextGuard => {
                let kind = get16(m, c.edi, 0x10)?;
                cmp16(c, kind, 1);
                if kind == 1 {
                    put8(m, c.esp, 0x13, 1)?;
                }
                c.edi = get(m, c.edi, 0xc)?;
                logic(c, c.edi);
                if c.edi != 0 {
                    Decide::Guard
                } else {
                    let guarded = get8(m, c.esp, 0x13)?;
                    low8(&mut c.eax, guarded);
                    test8(c, guarded);
                    if guarded != 0 {
                        Decide::NextChild
                    } else {
                        Decide::Body
                    }
                }
            }
            Decide::Body => {
                c.edx = get(m, c.esp, 0x28)?;
                c.ecx = sx(c.ebp as u16);
                c.eax = get(m, c.edx, c.ecx.wrapping_mul(4))?;
                let wanted = get16(m, c.esp, 0x3c)?;
                low16(&mut c.ecx, wanted);
                let kind = get16(m, c.eax, 0)?;
                cmp16(c, wanted, kind);
                if wanted == kind {
                    c.ecx = get(m, c.esp, 0x34)?;
                    put16(m, c.ecx, 4, c.ebp as u16)?;
                    return decided(c, m);
                }
                let skip = get8(m, c.esp, 0x44)?;
                low8(&mut c.edx, skip);
                test8(c, skip);
                let mut current = false;
                if skip != 0 {
                    let start = get16(m, c.esp, 0x2c)?;
                    cmp16(c, c.ebp as u16, start);
                    current = c.ebp as u16 == start;
                }
                if current {
                    Decide::Impulses
                } else {
                    cmp16(c, wanted, 0xffff);
                    let mut ready = wanted == 0xffff;
                    if !ready {
                        let active = get8(m, c.eax, 2)?;
                        low8(&mut c.ecx, active);
                        test8(c, active);
                        ready = active != 0;
                    }
                    if ready {
                        return weigh(c, m, Some(c.eax), 0x1a_7702);
                    }
                    Decide::Impulses
                }
            }
            Decide::Impulses => {
                logic(c, c.edi);
                if c.edi == 0 {
                    Decide::NextChild
                } else {
                    Decide::Impulse
                }
            }
            Decide::Impulse => {
                return weigh(c, m, None, 0x1a_773e);
            }
            Decide::Impulsed => {
                if keep_best(c, m)? {
                    return decided(c, m);
                }
                Decide::NextImpulse
            }
            Decide::NextImpulse => {
                c.edi = get(m, c.edi, 0xc)?;
                logic(c, c.edi);
                if c.edi != 0 {
                    Decide::Impulse
                } else {
                    Decide::NextChild
                }
            }
            Decide::NextChild => {
                c.ebp = inc(c, c.ebp);
                let end = get16(m, c.esp, 0x30)?;
                cmp16(c, c.ebp as u16, end);
                if c.ebp as u16 as i16 >= end as i16 {
                    return decided(c, m);
                }
                Decide::Child
            }
        };
    }
}

fn decided(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    decided_tail(c, m)
}

fn decided_tail(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edx = get(m, c.esp, 0x44)?;
    c.eax = get(m, c.esp, 0x48)?;
    let chosen = get16(m, c.esp, 0x18)?;
    low16(&mut c.ecx, chosen);
    put16(m, c.edx, 0, c.esi as u16)?;
    c.esi = pop(c, m)?;
    put16(m, c.eax, 0, chosen)?;
    c.ebp = pop(c, m)?;
    low16(&mut c.eax, c.ebx as u16);
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 0x10);
    m.ret(c, 0x2c)
}

/// `0x1a78a0`: resumes the looping sequence after its last child.
fn decide_sequential_looping(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1a_78f8 => {
            c.edi = c.eax;
            let failed = get16(m, NEXT_FAIL, 0)?;
            cmp16(c, c.edi as u16, failed);
            if c.edi as u16 == failed {
                let done = get16(m, NEXT_DONE, 0)?;
                low16(&mut c.eax, done);
                return looped(c, m);
            }
            let done = get16(m, NEXT_DONE, 0)?;
            cmp16(c, c.edi as u16, done);
            if c.edi as u16 != done {
                return loop_answer(c, m);
            }
            c.ecx = logic(c, 0);
            let child = get16(m, c.ebx, 0)?;
            low16(&mut c.ecx, child);
            c.edx = at(c.esp, 0x10);
            push(c, m, c.edx)?;
            c.eax = at(c.esp, 0x1c);
            push(c, m, c.eax)?;
            c.eax = c.ebp;
            push(c, m, c.ecx)?;
            m.call(c, 0x1a_73c0, 0x1a_7937)
        }
        0x1a_7937 => {
            c.edx = sx(get16(m, c.esp, 0x10)?);
            c.ecx = sx(c.esi as u16);
            c.edx = dec(c, c.edx);
            cmp(c, c.ecx, c.edx);
            put(m, c.esp, 0x1c, c.eax)?;
            if c.ecx as i32 >= c.edx as i32 {
                return loop_retry(c, m);
            }
            c.edx = logic(c, 0);
            cmp16(c, c.esi as u16, 0xffff);
            low8(&mut c.edx, u8::from(c.esi as u16 == 0xffff));
            c.edx = dec(c, c.edx);
            c.ecx = logic(c, c.ecx & c.edx);
            c.edx = at(c.esp, 0x14);
            push(c, m, c.edx)?;
            c.edx = at(c.esp, 0x28);
            push(c, m, c.edx)?;
            cmp16(c, c.esi as u16, 0xffff);
            low8(&mut c.edx, u8::from(c.esi as u16 != 0xffff));
            push(c, m, c.edx)?;
            c.edx = get(m, c.esp, 0x24)?;
            push(c, m, c.edx)?;
            c.edx = get(m, c.esp, 0x38)?;
            push(c, m, NONE)?;
            push(c, m, c.edx)?;
            c.edx = get(m, c.esp, 0x28)?;
            let words = [c.ebx, c.edx, c.ecx, c.eax, c.ebp];
            call(c, m, &words, DECIDE, 0x1a_7980)
        }
        0x1a_7980 => {
            c.edi = c.eax;
            c.eax = get(m, c.esp, 0x1c)?;
            loop_retry(c, m)
        }
        0x1a_79b7 => {
            c.edi = c.eax;
            loop_check(c, m)
        }
        _ => {
            c.esp = sub(c, c.esp, 0x10);
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            c.ebp = get(m, c.esp, 0x1c)?;
            c.eax = c.ebp;
            c.eax = offset(c, c.eax, ACTOR_STRIDE);
            c.ecx = sx(c.edx as u16);
            c.ecx = shl(c, c.ecx, 6);
            c.eax = add(c, c.eax, c.ecx);
            c.ecx = m.u32(ACTORS)?;
            c.ecx = get(m, c.ecx, 0x44)?;
            push(c, m, c.esi)?;
            let last = get16(m, at(c.eax, c.ecx), 0x94)?;
            low16(&mut c.esi, last);
            c.ebx = at(at(c.eax, c.ecx), 0x90);
            c.ecx = get(m, c.esp, 0x24)?;
            push(c, m, c.edi)?;
            c.eax = at(c.esp, 0x24);
            push(c, m, c.eax)?;
            push(c, m, c.ecx)?;
            push(c, m, c.ebp)?;
            put(m, c.esp, 0x1c, 0)?;
            put(m, c.esp, 0x20, NONE)?;
            m.call(c, 0x1a_7030, 0x1a_78f8)
        }
    }
}

/// Wraps around to the children up to the last one.
fn loop_retry(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let done = get16(m, NEXT_DONE, 0)?;
    cmp16(c, c.edi as u16, done);
    if c.edi as u16 != done {
        return loop_store(c, m);
    }
    test16(c, c.esi as u16);
    if c.esi as u16 as i16 <= 0 {
        return loop_check(c, m);
    }
    c.ecx = at(c.esp, 0x14);
    push(c, m, c.ecx)?;
    c.ecx = get(m, c.esp, 0x1c)?;
    c.edx = at(c.esp, 0x28);
    push(c, m, c.edx)?;
    c.edx = get(m, c.esp, 0x30)?;
    let words = [0, c.ecx, NONE, c.edx, c.ebx, c.esi, 0, c.eax, c.ebp];
    call(c, m, &words, DECIDE, 0x1a_79b7)
}

fn loop_check(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let done = get16(m, NEXT_DONE, 0)?;
    cmp16(c, c.edi as u16, done);
    if c.edi as u16 == done {
        return loop_answer(c, m);
    }
    loop_store(c, m)
}

fn loop_store(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let chosen = get16(m, c.esp, 0x14)?;
    low16(&mut c.eax, chosen);
    put16(m, c.ebx, 4, chosen)?;
    loop_answer(c, m)
}

fn loop_answer(c: &mut CpuAbi, m: &mut Guest) -> Step {
    low16(&mut c.eax, c.edi as u16);
    looped(c, m)
}

fn looped(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 0x10);
    m.ret(c, 8)
}

// Desires, activation and selection.

/// `0x1ab3d0`: wanted when the vehicle outweighs the target's.
fn vehicle_ram_desire(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x1a_b437 {
        c.ecx = get(m, c.eax, 0x3c)?;
        cmp(c, c.ecx, NONE);
        if c.ecx != NONE {
            c.eax = get(m, c.esi, 0x26c)?;
            c.edx = m.u32(OBJECTS)?;
            c.edx = get(m, c.edx, 0x44)?;
            c.eax = logic(c, c.eax & 0xffff);
            c.ecx = logic(c, c.ecx & 0xffff);
            c.eax *= 3;
            c.eax = get(m, at(c.edx, c.eax * 4), 8)?;
            c.esi = get(m, c.eax, 0)?;
            c.eax = m.u32(TAGS)?;
            c.ecx *= 3;
            c.edx = get(m, at(c.edx, c.ecx * 4), 8)?;
            c.ecx = get(m, c.edx, 0)?;
            c.esi = logic(c, c.esi & 0xffff);
            c.ecx = logic(c, c.ecx & 0xffff);
            c.esi = shl(c, c.esi, 4);
            c.esi = get(m, at(c.esi, c.eax), 8)?;
            c.ecx = shl(c, c.ecx, 4);
            c.edx = get(m, at(c.ecx, c.eax), 8)?;
            let ours = get16(m, c.esi, 0x244)?;
            low16(&mut c.eax, ours);
            let theirs = get16(m, c.edx, 0x244)?;
            cmp16(c, ours, theirs);
            if (ours as i16) < theirs as i16 {
                return vehicle_ram_unwanted(c, m);
            }
        }
        c.edi = pop(c, m)?;
        c.eax = 3;
        c.esi = pop(c, m)?;
        return m.ret(c, 4);
    }
    c.eax = m.u32(ACTORS)?;
    c.ecx = get(m, c.eax, 0x44)?;
    push(c, m, c.esi)?;
    c.esi = get(m, c.esp, 8)?;
    c.esi = offset(c, c.esi, ACTOR_STRIDE);
    let busy = get8(m, at(c.esi, c.ecx), 0x229)?;
    low8(&mut c.eax, busy);
    c.esi = add(c, c.esi, c.ecx);
    push(c, m, c.edi)?;
    c.edi = logic(c, 0);
    test8(c, busy);
    if busy == 0 {
        c.eax = get(m, c.esi, 0x338)?;
        cmp(c, c.eax, NONE);
        if c.eax != NONE {
            c.ecx = m.u32(REFS)?;
            c.edx = get(m, c.ecx, 0x44)?;
            c.eax = offset(c, c.eax, REF_STRIDE);
            let state = get16(m, at(c.eax, c.edx), 0x24)?;
            low16(&mut c.ecx, state);
            c.eax = add(c, c.eax, c.edx);
            cmp16(c, state, 1);
            if state as i16 >= 1 {
                cmp16(c, state, 2);
                if state as i16 <= 2 {
                    c.ecx = c.eax;
                    return m.call(c, 0x25_d690, 0x1a_b437);
                }
            }
        }
    }
    vehicle_ram_unwanted(c, m)
}

fn vehicle_ram_unwanted(c: &mut CpuAbi, m: &mut Guest) -> Step {
    low16(&mut c.eax, c.edi as u16);
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    m.ret(c, 4)
}

/// `0x1ac570`: copies the order to arg 3 when cover should come next.
fn cover_next(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc != 0x1a_c59f {
        c.eax = m.u32(NEXT_STAY)?;
        push(c, m, c.ebx)?;
        c.ebx = get(m, c.esp, 0xc)?;
        let armed = get8(m, c.ebx, 0x12)?;
        low8(&mut c.ecx, armed);
        test8(c, armed);
        if armed == 0 {
            c.ebx = pop(c, m)?;
            return m.ret(c, 12);
        }
        c.eax = m.u32(0x46_ef64)?;
        c.ecx = get(m, c.esp, 8)?;
        push(c, m, c.esi)?;
        c.esi = m.u32(DISABLED)?;
        push(c, m, c.edi)?;
        c.edi = 0x36;
        put(m, c.eax, 8, c.esi)?;
        return m.call(c, 0x26_f060, 0x1a_c59f);
    }
    let found = c.eax as u8;
    test8(c, found);
    'keep: {
        if found != 0 {
            break 'keep;
        }
        for flag in [0x10, 0x25] {
            let set = get8(m, c.ebx, flag)?;
            low8(&mut c.eax, set);
            test8(c, set);
            if set == 0 {
                break 'keep;
            }
        }
        c.eax = m.u32(0x46_ef68)?;
        let gate = get(m, c.eax, 8)?;
        cmp(c, gate, c.esi);
        if gate == c.esi {
            break 'keep;
        }
        c.ecx = get(m, c.eax, 4)?;
        c.eax = m.u32(REQUIRED)?;
        c.ecx = logic(c, c.ecx & c.eax);
        cmp(c, c.ecx, c.eax);
        if c.ecx != c.eax {
            break 'keep;
        }
        c.edx = m.u32(ENABLED + 4)?;
        c.edx = shr(c, c.edx, 0xc);
        test8(c, c.edx as u8 & 1);
        if c.edx & 1 == 0 {
            break 'keep;
        }
        c.edi = get(m, c.esp, 0x18)?;
        c.esi = c.ebx;
        c.ecx = 0x10;
        let step = stride(c);
        while c.ecx != 0 {
            let word = m.u32(c.esi)?;
            m.set_u32(c.edi, word)?;
            c.esi = at(c.esi, step);
            c.edi = at(c.edi, step);
            c.ecx -= 1;
        }
        c.edi = pop(c, m)?;
        c.esi = pop(c, m)?;
        put8(m, c.ebx, 0x39, 1)?;
        c.eax = 0x2c;
        c.ebx = pop(c, m)?;
        return m.ret(c, 12);
    }
    let done = get16(m, NEXT_DONE, 0)?;
    low16(&mut c.eax, done);
    c.edi = pop(c, m)?;
    put8(m, c.ebx, 0x39, 0)?;
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 12)
}

/// `0x1b0400`: whether the firing position the actor would flee from is
/// exposed to its target.
fn flee_position_exposed(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1b_044a => {
            c.esi = c.eax;
            logic(c, c.esi);
            put(m, c.esp, 0x14, c.esi)?;
            if c.esi == 0 {
                return flee_unknown(c, m);
            }
            c.ecx = m.u32(REFS)?;
            c.edx = get(m, c.ecx, 0x44)?;
            push(c, m, c.ebp)?;
            c.ebp = get(m, c.ebx, 0x344)?;
            c.ebp = offset(c, c.ebp, REF_STRIDE);
            c.ebp = add(c, c.ebp, c.edx);
            c.ecx = c.ebp;
            m.call(c, 0x25_d690, 0x1b_047a)
        }
        0x1b_047a => {
            put(m, c.esp, 0x14, c.eax)?;
            c.eax = at(c.esp, 0x1c);
            m.call(c, 0x21_0850, 0x1b_0487)
        }
        0x1b_0487 => {
            let cluster = get16(m, c.esi, 0xc)?;
            cmp16(c, cluster, c.edi as u16);
            if cluster == c.edi as u16 {
                return flee_cast(c, m);
            }
            c.esi = m.u32(0x4e_0348)?;
            c.eax = at(c.esp, 0x1c);
            m.call(c, 0x27_2af0, 0x1b_049c)
        }
        0x1b_049c => flee_cast(c, m),
        0x1b_04b3 => {
            c.eax = get(m, c.ebp, 0x20)?;
            c.edx = m.u32(OBJECTS)?;
            c.edx = get(m, c.edx, 0x44)?;
            c.ecx = c.eax;
            c.ecx = logic(c, c.ecx & 0xffff);
            c.ecx *= 3;
            c.ecx = get(m, at(c.edx, c.ecx * 4), 8)?;
            let kind = get8(m, c.ecx, 0xaa)?;
            low8(&mut c.edx, kind);
            test8(c, kind);
            if kind == 0 {
                c.ecx = get(m, c.ecx, 0x14)?;
                cmp(c, c.ecx, NONE);
                if c.ecx != NONE {
                    c.eax = c.ecx;
                }
            }
            m.call(c, 0x0b_af40, 0x1b_04e7)
        }
        0x1b_04e7 => {
            let unit = get(m, c.ebx, 0x26c)?;
            cmp(c, unit, NONE);
            c.esi = get(m, c.esp, 0x14)?;
            low8(&mut c.ecx, u8::from(unit != NONE));
            push(c, m, 0)?;
            push(c, m, 0)?;
            c.edx = at(c.esp, 0x30);
            c.ebx = c.eax;
            c.eax = get(m, c.esp, 0x1c)?;
            c.esi = add(c, c.esi, 0x30);
            push(c, m, c.ecx)?;
            let cluster = get16(m, c.eax, 0x2c)?;
            low16(&mut c.ecx, cluster);
            push(c, m, 0)?;
            push(c, m, 1)?;
            push(c, m, c.edx)?;
            c.edx = get(m, c.esp, 0x30)?;
            let leaf = get16(m, c.edx, 0x12)?;
            low16(&mut c.edx, leaf);
            m.call(c, 0x1c_8df0, 0x1b_051d)
        }
        0x1b_051d => {
            let state = get16(m, c.ebp, 0x24)?;
            cmp16(c, state, 1);
            c.ebp = pop(c, m)?;
            if (state as i16) < 1 {
                return flee_unknown(c, m);
            }
            c.edi = pop(c, m)?;
            let hit = c.eax as u16;
            test16(c, hit);
            c.esi = pop(c, m)?;
            low8(&mut c.eax, u8::from(hit == 0));
            c.ebx = pop(c, m)?;
            c.esp = add(c, c.esp, 0x24);
            m.ret(c, 0)
        }
        _ => {
            c.esp = sub(c, c.esp, 0x24);
            c.edx = m.u32(ACTORS)?;
            c.eax = offset(c, c.eax, ACTOR_STRIDE);
            push(c, m, c.ebx)?;
            push(c, m, c.esi)?;
            let records = get(m, c.edx, 0x44)?;
            c.eax = add(c, c.eax, records);
            c.ebx = c.eax;
            c.edx = get(m, c.ebx, 0x344)?;
            push(c, m, c.edi)?;
            low8(&mut c.eax, 0);
            test8(c, 0);
            c.edi = logic(c, NONE);
            cmp(c, c.edx, c.edi);
            put8(m, c.esp, 0xf, 0)?;
            if c.edx != c.edi {
                c.edx = get(m, c.ecx, 4)?;
                let none = m.u32(0x47_0fa0)?;
                cmp(c, c.edx, none);
                if c.edx != none {
                    c.eax = c.edx;
                    push(c, m, c.eax)?;
                    return m.call(c, 0x26_2b40, 0x1b_044a);
                }
            }
            flee_return(c, m)
        }
    }
}

fn flee_cast(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esi = get(m, c.ebx, 0x18)?;
    push(c, m, 0)?;
    push(c, m, 0)?;
    c.edx = at(c.esp, 0x24);
    push(c, m, c.edx)?;
    push(c, m, 2)?;
    c.edi = at(c.esp, 0x38);
    m.call(c, 0x1e_3b00, 0x1b_04b3)
}

fn flee_unknown(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let exposed = get8(m, c.esp, 0xf)?;
    low8(&mut c.eax, exposed);
    flee_return(c, m)
}

fn flee_return(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 0x24);
    m.ret(c, 0)
}

/// `0x1b0d50`: takes a formation place from the actor's group.
fn formation_activate(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1b_0d77 => {
            c.esi = get(m, c.esp, 0x20)?;
            c.edi = c.eax;
            logic(c, c.edi);
            if c.edi != 0 {
                formation_offer(c, m)
            } else {
                formation_search(c, m)
            }
        }
        0x1b_0d8f => {
            let accepted = c.eax as u8;
            test8(c, accepted);
            if accepted == 0 {
                c.ecx = at(c.esp, 0x10);
                return m.call(c, ACTOR_QUERY, 0x1b_0d9c);
            }
            c.eax = get(m, c.edi, 4)?;
            cmp(c, c.eax, c.ebp);
            put16(m, c.esi, 0x1c, c.ebp as u16)?;
            if c.eax != c.ebp {
                return formation_return(c, m);
            }
            formation_search(c, m)
        }
        0x1b_0d9c => {
            c.edi = c.eax;
            logic(c, c.edi);
            if c.edi != 0 {
                formation_offer(c, m)
            } else {
                formation_search(c, m)
            }
        }
        0x1b_0db4 => {
            cmp(c, c.eax, c.ebp);
            if c.eax == c.ebp {
                return formation_return(c, m);
            }
            c.edx = m.u32(PROPS)?;
            let place = get8(m, c.esi, 0x24)?;
            low8(&mut c.ebx, place);
            c.ecx = c.eax;
            c.ecx = offset(c, c.ecx, PROP_STRIDE);
            put8(m, c.esi, 0xc, 1)?;
            put(m, c.esi, 0x10, c.eax)?;
            c.edi = get(m, c.edx, 0x44)?;
            c.edx = logic(c, 0);
            c.ecx = add(c, c.ecx, c.edi);
            cmp8(c, place, 0);
            put16(m, c.esi, 0x1c, 0)?;
            if place != 0 {
                let kind = get16(m, c.esi, 0x1e)?;
                low16(&mut c.edi, kind);
                put16(m, c.ecx, 0x82, kind)?;
                c.edi = get(m, c.esi, 0x28)?;
                put(m, c.ecx, 0x84, c.edi)?;
                c.esi = get(m, c.esi, 0x2c)?;
                c.edi = pop(c, m)?;
                put(m, c.ecx, 0x88, c.esi)?;
                c.esi = pop(c, m)?;
                c.ebp = pop(c, m)?;
                put8(m, c.ecx, 0x80, 0)?;
                c.ebx = pop(c, m)?;
                c.esp = add(c, c.esp, 8);
                return m.ret(c, 8);
            }
            put(m, c.esi, 0x20, c.ebp)?;
            put16(m, c.ecx, 0x82, 5)?;
            put(m, c.ecx, 0x84, c.ebp)?;
            put8(m, c.ecx, 0x80, 0)?;
            formation_return(c, m)
        }
        _ => {
            c.esp = sub(c, c.esp, 8);
            push(c, m, c.ebx)?;
            c.ebx = get(m, c.esp, 0x10)?;
            push(c, m, c.ebp)?;
            push(c, m, c.esi)?;
            c.ebp = logic(c, NONE);
            push(c, m, c.edi)?;
            c.ecx = at(c.esp, 0x10);
            put(m, c.esp, 0x10, c.ebx)?;
            put16(m, c.esp, 0x16, 0x7e)?;
            put16(m, c.esp, 0x14, c.ebp as u16)?;
            m.call(c, ACTOR_QUERY, 0x1b_0d77)
        }
    }
}

fn formation_offer(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = get(m, c.esp, 0x14)?;
    push(c, m, c.eax)?;
    c.edx = c.esi;
    c.eax = c.ebx;
    m.call(c, 0x26_ecc0, 0x1b_0d8f)
}

fn formation_search(c: &mut CpuAbi, m: &mut Guest) -> Step {
    m.call(c, 0x26_e940, 0x1b_0db4)
}

fn formation_return(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 8);
    m.ret(c, 8)
}

/// `0x1b1d90`: counts the actors of the same type that join the formation.
fn formation_select_actors(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1b_1dcd => m.call(c, 0x27_2e20, 0x1b_1dd2),
        0x1b_1dd2 => {
            logic(c, c.eax);
            if c.eax == 0 {
                return formation_none(c, m);
            }
            c.ebp = get(m, c.esp, 0x58)?;
            formation_member(c, m)
        }
        0x1b_1e04 => {
            let joined = c.eax as u8;
            test8(c, joined);
            if joined != 0 {
                formation_count(c, m)?;
            }
            formation_step(c, m)
        }
        0x1b_1e15 => {
            logic(c, c.eax);
            if c.eax != 0 {
                formation_member(c, m)
            } else {
                formation_total(c, m)
            }
        }
        0x1b_1e39 => {
            c.esi = get(m, c.esp, 0x1c)?;
            formation_chain(c, m)
        }
        0x1b_1e40 => formation_chain(c, m),
        0x1b_1e8a => {
            let joined = c.eax as u8;
            test8(c, joined);
            if joined != 0 {
                formation_count(c, m)?;
            }
            formation_chain(c, m)
        }
        _ => {
            c.esp = sub(c, c.esp, 0x40);
            c.eax = get(m, c.esp, 0x4c)?;
            push(c, m, c.ebx)?;
            c.ebx = get(m, c.esp, 0x48)?;
            c.ebx = offset(c, c.ebx, ACTOR_STRIDE);
            push(c, m, c.ebp)?;
            c.ebp = m.u32(ACTORS)?;
            c.ecx = get(m, c.ebp, 0x44)?;
            push(c, m, c.esi)?;
            c.ebx = add(c, c.ebx, c.ecx);
            c.ecx = get(m, c.eax, 0x20)?;
            push(c, m, c.edi)?;
            c.edi = logic(c, 0);
            cmp(c, c.ecx, NONE);
            put(m, c.esp, 0x10, 0)?;
            if c.ecx != NONE {
                c.esi = at(c.esp, 0x20);
                return m.call(c, 0x27_2d90, 0x1b_1dcd);
            }
            c.eax = get(m, c.ebx, 0x30)?;
            cmp(c, c.eax, NONE);
            if c.eax == NONE {
                return formation_none(c, m);
            }
            c.ecx = at(c.esp, 0x14);
            m.call(c, 0x20_4d30, 0x1b_1e39)
        }
    }
}

/// Offers the iterator's actor in EAX a place when it is another of the type.
fn formation_member(c: &mut CpuAbi, m: &mut Guest) -> Step {
    cmp(c, c.eax, c.ebx);
    if c.eax != c.ebx {
        let kind = get16(m, c.ebx, 4)?;
        low16(&mut c.ecx, kind);
        let theirs = get16(m, c.eax, 4)?;
        cmp16(c, kind, theirs);
        if kind == theirs {
            c.edx = get(m, c.esp, 0x28)?;
            push(c, m, 0x3f80_0000)?;
            push(c, m, c.edx)?;
            c.edi = 3;
            c.eax = c.ebp;
            return m.call(c, 0x26_eae0, 0x1b_1e04);
        }
    }
    formation_step(c, m)
}

fn formation_step(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esi = at(c.esp, 0x20);
    m.call(c, 0x27_2e20, 0x1b_1e15)
}

/// `inc dword ptr [esp+0x10]`.
fn formation_count(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    let count = get(m, c.esp, 0x10)?;
    put(m, c.esp, 0x10, count.wrapping_add(1))?;
    inc_flags(c, count);
    Ok(())
}

/// The same over the clump's actor chain.
fn formation_chain(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let mut links = 0..MAX_LINKS;
    loop {
        if links.next().is_none() {
            return Ok(TransferAbi::resume(0x1b_1e40));
        }
        c.eax = m.u32(0x4f_55d0)?;
        let active = get8(m, c.eax, 1)?;
        low8(&mut c.ecx, active);
        test8(c, active);
        if active == 0 {
            return formation_total(c, m);
        }
        cmp(c, c.esi, NONE);
        if c.esi == NONE {
            return formation_total(c, m);
        }
        c.edi = get(m, c.ebp, 0x44)?;
        c.eax = c.esi;
        c.eax = offset(c, c.eax, ACTOR_STRIDE);
        c.eax = add(c, c.eax, c.edi);
        cmp(c, c.eax, c.ebx);
        c.ecx = c.esi;
        c.esi = get(m, c.eax, 0x20)?;
        if c.eax == c.ebx {
            continue;
        }
        let kind = get16(m, c.ebx, 4)?;
        low16(&mut c.edx, kind);
        let theirs = get16(m, c.eax, 4)?;
        cmp16(c, kind, theirs);
        if kind == theirs {
            c.eax = get(m, c.esp, 0x58)?;
            push(c, m, 0x3f80_0000)?;
            push(c, m, c.ecx)?;
            c.edi = 3;
            return m.call(c, 0x26_eae0, 0x1b_1e8a);
        }
    }
}

fn formation_total(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let count = get16(m, c.esp, 0x10)?;
    low16(&mut c.eax, count);
    formation_leave(c, m)
}

fn formation_none(c: &mut CpuAbi, m: &mut Guest) -> Step {
    low16(&mut c.eax, c.edi as u16);
    formation_leave(c, m)
}

fn formation_leave(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 0x40);
    m.ret(c, 0x10)
}

/// `0x1b2630`: speaks about the investigation and picks what follows.
fn investigate_next(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1b_26c6 => {
            let taken = c.eax as u8;
            test8(c, taken);
            if taken == 0 {
                return investigate_done(c, m);
            }
            let spoken = get16(m, c.edi, 0x70)?;
            cmp16(c, spoken, 0);
            push(c, m, NONE)?;
            let (line, resume) = if spoken == 0 {
                c.ecx = get(m, c.esi, 0x20)?;
                push(c, m, c.ecx)?;
                (0x2e, 0x1b_26e9)
            } else {
                c.edx = get(m, c.esi, 0x20)?;
                push(c, m, c.edx)?;
                (0x30, 0x1b_2707)
            };
            c.eax = line;
            c.ecx = c.ebx;
            c.edx = logic(c, 0);
            m.call(c, ACTOR_SPEAK, resume)
        }
        0x1b_26e9 | 0x1b_2707 => investigate_done(c, m),
        _ => {
            c.eax = m.u32(ACTORS)?;
            c.edx = get(m, c.esp, 8)?;
            push(c, m, c.ebx)?;
            c.ebx = get(m, c.esp, 8)?;
            c.ecx = c.ebx;
            c.ecx = offset(c, c.ecx, ACTOR_STRIDE);
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.edi = get(m, c.eax, 0x44)?;
            c.eax = m.u32(NEXT_STAY)?;
            c.ecx = add(c, c.ecx, c.edi);
            let talking = get8(m, c.edx, 0xc)?;
            cmp8(c, talking, 0);
            if talking != 0 {
                investigate_speak(c, m)
            } else {
                investigate_check(c, m)
            }
        }
    }
}

fn investigate_speak(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = get(m, c.ecx, 0x338)?;
    cmp(c, c.eax, NONE);
    if c.eax != NONE {
        c.edx = m.u32(REFS)?;
        c.esi = get(m, c.edx, 0x44)?;
        c.eax = offset(c, c.eax, REF_STRIDE);
        c.eax = add(c, c.eax, c.esi);
        c.esi = c.eax;
        c.eax = get(m, c.esi, 0x14)?;
        cmp(c, c.eax, NONE);
        if c.eax != NONE {
            c.edx = m.u32(SQUADS)?;
            c.edi = get(m, c.edx, 0x44)?;
            c.eax = offset(c, c.eax, SQUAD_STRIDE);
            c.eax = add(c, c.eax, c.edi);
            if c.eax != 0 {
                c.edi = at(c.eax, 0x70);
                logic(c, c.edi);
                if c.edi != 0 {
                    c.eax = get(m, c.ecx, 0x7c)?;
                    push(c, m, c.eax)?;
                    c.eax = get(m, c.esi, 8)?;
                    push(c, m, c.ebx)?;
                    return m.call(c, UNIT_REQUEST, 0x1b_26c6);
                }
            }
        }
    }
    investigate_done(c, m)
}

/// Stays when the reference still has a squad to talk to.
fn investigate_check(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = get(m, c.ecx, 0x338)?;
    cmp(c, c.ecx, NONE);
    if c.ecx != NONE {
        c.edx = m.u32(REFS)?;
        c.esi = get(m, c.edx, 0x44)?;
        c.ecx = offset(c, c.ecx, REF_STRIDE);
        c.ecx = add(c, c.ecx, c.esi);
        c.ecx = get(m, c.ecx, 0x14)?;
        cmp(c, c.ecx, NONE);
        if c.ecx != NONE {
            c.edx = m.u32(SQUADS)?;
            c.esi = get(m, c.edx, 0x44)?;
            c.ecx = offset(c, c.ecx, SQUAD_STRIDE);
            c.ecx = add(c, c.ecx, c.esi);
            if c.ecx != 0 {
                c.ecx = add(c, c.ecx, 0x70);
                if c.ecx != 0 {
                    return investigate_leave(c, m);
                }
            }
        }
    }
    investigate_done(c, m)
}

fn investigate_done(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let done = get16(m, NEXT_DONE, 0)?;
    low16(&mut c.eax, done);
    investigate_leave(c, m)
}

fn investigate_leave(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 12)
}

/// `0x1b4680`: wanted when a group member already shares the clue.
fn presearch_desire(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1b_46eb => {
            c.esi = c.eax;
            logic(c, c.esi);
            if c.esi == 0 {
                return presearch_unwanted(c, m);
            }
            let spent = get8(m, c.esi, 0x68)?;
            low8(&mut c.eax, spent);
            test8(c, spent);
            if spent != 0 {
                return presearch_unwanted(c, m);
            }
            m.call(c, 0x1e_4e50, 0x1b_4705)
        }
        0x1b_4705 => {
            logic(c, c.eax);
            if c.eax == 0 {
                return presearch_unwanted(c, m);
            }
            let kind = get16(m, c.esi, 0)?;
            cmp16(c, kind, 5);
            if kind == 5 {
                return presearch_wanted(c, m);
            }
            c.ecx = at(c.esp, 0x10);
            put(m, c.esp, 0x10, c.ebx)?;
            put16(m, c.esp, 0x16, 0x1b)?;
            put16(m, c.esp, 0x14, 0xffff)?;
            m.call(c, ACTOR_QUERY, 0x1b_472a)
        }
        0x1b_472a | 0x1b_477a => {
            logic(c, c.eax);
            if c.eax == 0 {
                return presearch_unwanted(c, m);
            }
            if pc == 0x1b_472a {
                c.ecx = m.u32(PROPS)?;
                c.esi = get(m, c.ecx, 0x44)?;
            }
            c.eax = get(m, c.eax, 4)?;
            c.eax = offset(c, c.eax, PROP_STRIDE);
            c.eax = add(c, c.eax, c.esi);
            c.eax = get(m, c.eax, 0x88)?;
            cmp(c, c.eax, NONE);
            if c.eax != NONE {
                c.edx = get(m, c.ebp, 0x44)?;
                c.ecx = get(m, c.edi, 0x20)?;
                c.eax = offset(c, c.eax, REF_STRIDE);
                c.eax = get(m, at(c.eax, c.edx), 0x20)?;
                cmp(c, c.eax, c.ecx);
                if c.eax == c.ecx {
                    return presearch_wanted(c, m);
                }
            }
            c.ecx = at(c.esp, 0x10);
            m.call(c, ACTOR_QUERY, 0x1b_477a)
        }
        _ => {
            c.edx = m.u32(ACTORS)?;
            c.esp = sub(c, c.esp, 8);
            push(c, m, c.ebx)?;
            c.ebx = get(m, c.esp, 0x10)?;
            c.eax = c.ebx;
            c.eax = offset(c, c.eax, ACTOR_STRIDE);
            push(c, m, c.esi)?;
            c.esi = get(m, c.edx, 0x44)?;
            let busy = get8(m, at(c.eax, c.esi), 0x225)?;
            low8(&mut c.edx, busy);
            c.eax = add(c, c.eax, c.esi);
            c.ecx = logic(c, 0);
            test8(c, busy);
            let mut blocked = busy != 0;
            if !blocked {
                let held = get8(m, c.eax, 0x223)?;
                low8(&mut c.edx, held);
                test8(c, held);
                blocked = held != 0;
            }
            if blocked {
                c.esi = pop(c, m)?;
                c.eax = logic(c, 0);
                return presearch_leave(c, m);
            }
            c.eax = get(m, c.eax, 0x338)?;
            cmp(c, c.eax, NONE);
            if c.eax == NONE {
                c.esi = pop(c, m)?;
                low16(&mut c.eax, c.ecx as u16);
                return presearch_leave(c, m);
            }
            c.eax = offset(c, c.eax, REF_STRIDE);
            push(c, m, c.ebp)?;
            c.ebp = m.u32(REFS)?;
            let records = get(m, c.ebp, 0x44)?;
            c.eax = add(c, c.eax, records);
            push(c, m, c.edi)?;
            c.edi = c.eax;
            c.ecx = c.edi;
            m.call(c, 0x25_d740, 0x1b_46eb)
        }
    }
}

fn presearch_unwanted(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.eax = logic(c, 0);
    presearch_leave(c, m)
}

fn presearch_wanted(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.eax = 3;
    presearch_leave(c, m)
}

fn presearch_leave(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 8);
    m.ret(c, 4)
}

/// `0x1b4d90`: reports the finished presearch.
fn presearch_deactivate(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1b_4e18 => {
            let taken = c.eax as u8;
            test8(c, taken);
            if taken == 0 {
                return presearch_release(c, m);
            }
            c.ecx = get(m, c.esi, 0x20)?;
            push(c, m, NONE)?;
            push(c, m, c.ecx)?;
            c.edx = logic(c, 0);
            c.ecx = c.edi;
            c.eax = 0x34;
            m.call(c, ACTOR_SPEAK, 0x1b_4e30)
        }
        0x1b_4e30 => {
            put8(m, c.ebp, 0x8c, 1)?;
            presearch_release(c, m)
        }
        _ => {
            c.eax = m.u32(ACTORS)?;
            push(c, m, c.ebp)?;
            c.ebp = get(m, c.esp, 0x10)?;
            push(c, m, c.esi)?;
            c.esi = get(m, c.eax, 0x44)?;
            push(c, m, c.edi)?;
            c.edi = get(m, c.esp, 0x10)?;
            c.ecx = c.edi;
            c.ecx = offset(c, c.ecx, ACTOR_STRIDE);
            c.eax = get(m, at(c.ecx, c.esi), 0x338)?;
            c.ecx = add(c, c.ecx, c.esi);
            cmp(c, c.eax, NONE);
            if c.eax == NONE {
                return presearch_release(c, m);
            }
            c.edx = m.u32(REFS)?;
            c.esi = get(m, c.edx, 0x44)?;
            c.eax = offset(c, c.eax, REF_STRIDE);
            c.eax = add(c, c.eax, c.esi);
            c.esi = c.eax;
            c.eax = get(m, c.esi, 0x14)?;
            cmp(c, c.eax, NONE);
            if c.eax == NONE {
                return presearch_release(c, m);
            }
            c.edx = m.u32(SQUADS)?;
            c.eax = offset(c, c.eax, SQUAD_STRIDE);
            let records = get(m, c.edx, 0x44)?;
            c.eax = add(c, c.eax, records);
            if c.eax == 0 {
                return presearch_release(c, m);
            }
            c.eax = add(c, c.eax, 0x70);
            if c.eax == 0 {
                return presearch_release(c, m);
            }
            put8(m, c.eax, 0x68, 1)?;
            let state = get8(m, c.esi, 0x27)?;
            cmp8(c, state, 2);
            if state as i8 >= 2 {
                return presearch_release(c, m);
            }
            let told = get8(m, c.ebp, 0x8c)?;
            low8(&mut c.eax, told);
            test8(c, told);
            if told != 0 {
                return presearch_release(c, m);
            }
            c.eax = get(m, c.ecx, 0x7c)?;
            push(c, m, c.eax)?;
            c.eax = get(m, c.esi, 8)?;
            push(c, m, c.edi)?;
            m.call(c, UNIT_REQUEST, 0x1b_4e18)
        }
    }
}

fn presearch_release(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = get(m, c.ebp, 0x88)?;
    cmp(c, c.eax, NONE);
    if c.eax != NONE {
        c.edx = m.u32(REFS)?;
        c.ecx = get(m, c.edx, 0x44)?;
        c.eax = offset(c, c.eax, REF_STRIDE);
        let owner = get(m, at(c.eax, c.ecx), 4)?;
        cmp(c, owner, c.edi);
        if owner == c.edi {
            put(m, c.ebp, 0x88, NONE)?;
        }
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    m.ret(c, 12)
}

/// `0x1b5aa0`: what follows a search.
fn search_next(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1b_5b5b => {
            c.ebx = get(m, c.esp, 0x14)?;
            search_alerted(c, m)
        }
        0x1b_5b85 => {
            let taken = c.eax as u8;
            test8(c, taken);
            if taken == 0 {
                return search_stay(c, m);
            }
            c.edx = get(m, c.esi, 0x20)?;
            push(c, m, NONE)?;
            push(c, m, c.edx)?;
            c.edx = logic(c, 0);
            c.ecx = c.edi;
            c.eax = 0x2c;
            m.call(c, ACTOR_SPEAK, 0x1b_5b9d)
        }
        0x1b_5b9d => search_stay(c, m),
        _ => {
            c.esp = sub(c, c.esp, 8);
            c.edx = get(m, c.esp, 0xc)?;
            c.eax = m.u32(ACTORS)?;
            c.ecx = get(m, c.eax, 0x44)?;
            c.edx = offset(c, c.edx, ACTOR_STRIDE);
            c.edx = add(c, c.edx, c.ecx);
            c.ecx = get(m, c.edx, 0x338)?;
            cmp(c, c.ecx, NONE);
            push(c, m, c.ebx)?;
            c.ebx = m.u32(NEXT_DONE)?;
            put(m, c.esp, 8, c.ebx)?;
            if c.ecx == NONE {
                low16(&mut c.eax, c.ebx as u16);
                c.ebx = pop(c, m)?;
                c.esp = add(c, c.esp, 8);
                return m.ret(c, 12);
            }
            c.eax = m.u32(REFS)?;
            push(c, m, c.esi)?;
            c.esi = c.ecx;
            c.esi = offset(c, c.esi, REF_STRIDE);
            push(c, m, c.edi)?;
            let records = get(m, c.eax, 0x44)?;
            c.esi = add(c, c.esi, records);
            let state = get16(m, c.esi, 0x24)?;
            cmp16(c, state, 3);
            if (state as i16) < 3 {
                return search_end(c, m);
            }
            c.eax = get(m, c.esi, 0x14)?;
            c.edi = logic(c, 0);
            cmp(c, c.eax, NONE);
            if c.eax == NONE {
                return search_report(c, m);
            }
            c.eax = offset(c, c.eax, SQUAD_STRIDE);
            push(c, m, c.ebp)?;
            c.ebp = m.u32(SQUADS)?;
            let records = get(m, c.ebp, 0x44)?;
            c.eax = add(c, c.eax, records);
            if c.eax != 0 {
                c.edi = at(c.eax, 0x70);
                logic(c, c.edi);
                put(m, c.esp, 0x10, c.edi)?;
                if c.edi != 0 {
                    let spent = get8(m, c.edi, 0x69)?;
                    low8(&mut c.eax, spent);
                    test8(c, spent);
                    if spent == 0 {
                        return search_clue(c, m);
                    }
                }
            }
            c.ebp = pop(c, m)?;
            search_report(c, m)
        }
    }
}

/// Alerts the unit while the clue is fresh, or speaks as it expires.
fn search_clue(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = get(m, c.esp, 0x20)?;
    c.ebp = sx(get16(m, c.eax, 0xe)?);
    c.edi = get(m, c.eax, 0x14)?;
    c.ebx = m.u32(GAME_TIME)?;
    c.ebx = get(m, c.ebx, 8)?;
    c.ebp = add(c, c.ebp, c.edi);
    cmp(c, c.ebp, c.ebx);
    if (c.ebp as i32) < c.ebx as i32 {
        c.edx = get(m, c.esp, 0x1c)?;
        push(c, m, c.edx)?;
        c.ebx = 1;
        return m.call(c, 0x25_d420, 0x1b_5b5b);
    }
    let delay = get16(m, c.eax, 0x10)?;
    low16(&mut c.eax, delay);
    cmp16(c, delay, 0xffff);
    if delay != 0xffff {
        c.eax = sx(delay);
        c.eax = add(c, c.eax, c.edi);
        cmp(c, c.eax, c.ebx);
        if c.eax == c.ebx {
            c.ecx = get(m, c.edx, 0x7c)?;
            c.edi = get(m, c.esp, 0x1c)?;
            c.eax = get(m, c.esi, 8)?;
            push(c, m, c.ecx)?;
            push(c, m, c.edi)?;
            return m.call(c, UNIT_REQUEST, 0x1b_5b85);
        }
    }
    search_stay(c, m)
}

fn search_stay(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ebx = m.u32(NEXT_STAY)?;
    search_alerted(c, m)
}

fn search_alerted(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = get(m, c.esp, 0x10)?;
    c.ebp = pop(c, m)?;
    search_report(c, m)
}

/// Turns to reporting when the spent clue allows that behaviour.
fn search_report(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let spent = get8(m, c.edi, 0x69)?;
    low8(&mut c.eax, spent);
    test8(c, spent);
    if spent != 0 {
        c.eax = m.u32(0x46_ef54)?;
        c.ecx = get(m, c.eax, 8)?;
        let disabled = m.u32(DISABLED)?;
        cmp(c, c.ecx, disabled);
        if c.ecx != disabled {
            c.edx = get(m, c.eax, 4)?;
            c.eax = m.u32(REQUIRED)?;
            c.edx = logic(c, c.edx & c.eax);
            cmp(c, c.edx, c.eax);
            if c.edx == c.eax {
                c.eax = m.u32(ENABLED + 4)?;
                c.eax = shr(c, c.eax, 7);
                test8(c, c.eax as u8 & 1);
                if c.eax & 1 != 0 {
                    c.edi = pop(c, m)?;
                    c.esi = pop(c, m)?;
                    c.eax = 0x27;
                    c.ebx = pop(c, m)?;
                    c.esp = add(c, c.esp, 8);
                    return m.ret(c, 12);
                }
            }
        }
    }
    search_end(c, m)
}

fn search_end(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    low16(&mut c.eax, c.ebx as u16);
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 8);
    m.ret(c, 12)
}

/// `0x1b6740`: counts the clump actors pursuing the same target.
fn pursuit_select_actors(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1b_67b6 => return pursuit_walk(c, m),
        0x1b_6800 => {
            cmp16(c, c.eax as u16, 0xffff);
            if c.eax as u16 != 0xffff {
                c.eax = sx(c.eax as u16);
                c.eax = shl(c, c.eax, 6);
                c.ebx = at(at(c.eax, c.ebx), 0x90);
                c.eax = get(m, c.ebx, 0x18)?;
                cmp(c, c.eax, NONE);
                if c.eax != NONE {
                    return m.call(c, 0x16_bae0, 0x1b_6820);
                }
            }
        }
        0x1b_6820 => {
            logic(c, c.eax);
            if c.eax != 0 {
                c.ecx = get(m, c.esp, 0x20)?;
                c.edx = get(m, c.ecx, 0x20)?;
                let theirs = get(m, c.eax, 0x20)?;
                cmp(c, c.edx, theirs);
                if c.edx == theirs {
                    c.eax = get(m, c.esp, 0x14)?;
                    push(c, m, 0x3f80_0000)?;
                    push(c, m, c.eax)?;
                    c.eax = get(m, c.esp, 0x2c)?;
                    c.edi = 3;
                    return m.call(c, 0x26_eae0, 0x1b_6848);
                }
            }
        }
        0x1b_6848 => {
            let joined = c.eax as u8;
            test8(c, joined);
            if joined != 0 {
                formation_count(c, m)?;
            }
        }
        _ => {
            c.esp = sub(c, c.esp, 0xc);
            c.eax = m.u32(ACTORS)?;
            c.ecx = get(m, c.eax, 0x44)?;
            push(c, m, c.ebp)?;
            c.ebp = get(m, c.esp, 0x14)?;
            c.ebp = offset(c, c.ebp, ACTOR_STRIDE);
            c.ebp = add(c, c.ebp, c.ecx);
            c.ecx = get(m, c.ebp, 0x7c)?;
            c.edx = logic(c, 0);
            cmp(c, c.ecx, NONE);
            put(m, c.esp, 4, 0)?;
            let mut reference = NONE;
            if c.ecx != NONE {
                c.eax = get(m, c.ebp, 0x338)?;
                cmp(c, c.eax, NONE);
                reference = c.eax;
            }
            if reference == NONE {
                low16(&mut c.eax, c.edx as u16);
                c.ebp = pop(c, m)?;
                c.esp = add(c, c.esp, 0xc);
                return m.ret(c, 0x10);
            }
            c.edx = m.u32(CLUMPS)?;
            c.eax = offset(c, c.eax, REF_STRIDE);
            push(c, m, c.ebx)?;
            push(c, m, c.esi)?;
            c.esi = m.u32(REFS)?;
            push(c, m, c.edi)?;
            let records = get(m, c.esi, 0x44)?;
            c.eax = add(c, c.eax, records);
            c.ecx = logic(c, c.ecx & 0xffff);
            put(m, c.esp, 0x20, c.eax)?;
            c.eax = get(m, c.edx, 0x44)?;
            c.ecx *= 5;
            c.ecx = shl(c, c.ecx, 4);
            c.eax = get(m, at(c.ecx, c.eax), 0x18)?;
            return pursuit_walk(c, m);
        }
    }
    c.eax = get(m, c.esp, 0x18)?;
    pursuit_walk(c, m)
}

/// The clump's chain from the actor in EAX, up to the next candidate.
fn pursuit_walk(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let mut links = 0..MAX_LINKS;
    loop {
        if links.next().is_none() {
            return Ok(TransferAbi::resume(0x1b_67b6));
        }
        cmp(c, c.eax, NONE);
        if c.eax == NONE {
            break;
        }
        c.ecx = m.u32(ACTORS)?;
        c.edx = get(m, c.ecx, 0x44)?;
        c.ebx = c.eax;
        c.ebx = offset(c, c.ebx, ACTOR_STRIDE);
        c.ebx = add(c, c.ebx, c.edx);
        cmp(c, c.ebx, c.ebp);
        c.edx = get(m, c.ebx, 0x80)?;
        put(m, c.esp, 0x14, c.eax)?;
        put(m, c.esp, 0x18, c.edx)?;
        if c.ebx != c.ebp {
            let active = get8(m, c.ebx, 0x221)?;
            low8(&mut c.ecx, active);
            test8(c, active);
            if active != 0 {
                c.edi = 0x22;
                c.ecx = c.eax;
                return m.call(c, 0x1a_6fe0, 0x1b_6800);
            }
        }
        c.eax = get(m, c.esp, 0x18)?;
    }
    let count = get16(m, c.esp, 0x10)?;
    low16(&mut c.eax, count);
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.esp = add(c, c.esp, 0xc);
    m.ret(c, 0x10)
}

// Vehicles.

/// `0x1b8f30`: whether a seat the actor may take is free.
fn vehicle_seats_available(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1b_8f84 => {
            c.eax = logic(c, 0);
            let count = get16(m, c.esp, 0xc)?;
            cmp16(c, count, 0);
            put(m, c.esp, 0x14, 0)?;
            if count as i16 <= 0 {
                c.edi = pop(c, m)?;
                low8(&mut c.eax, c.ebx as u8);
                return vehicle_seats_leave(c, m);
            }
            push(c, m, c.ebp)?;
            push(c, m, c.esi)?;
            vehicle_seat(c, m)
        }
        0x1b_9005 => {
            cmp(c, c.eax, NONE);
            if c.eax == NONE {
                c.eax = get(m, c.esp, 0x328)?;
                push(c, m, 0)?;
                push(c, m, c.esi)?;
                return m.call(c, 0x1b_8d80, 0x1b_905a);
            }
            c.ecx = m.u32(OBJECTS)?;
            c.edx = get(m, c.ecx, 0x44)?;
            c.eax = logic(c, c.eax & 0xffff);
            c.eax *= 3;
            c.eax = get(m, at(c.edx, c.eax * 4), 8)?;
            c.ecx = logic(c, 0);
            let theirs = get16(m, c.eax, 0x138)?;
            low16(&mut c.ecx, theirs);
            c.esi = logic(c, 0);
            let team = get16(m, c.edi, 0x24)?;
            low16(&mut c.esi, team);
            cmp16(c, theirs, team);
            if theirs == team {
                return vehicle_seat_next(c, m);
            }
            m.call(c, 0x1d_f560, 0x1b_9038)
        }
        0x1b_9038 => {
            let hostile = c.eax as u8;
            test8(c, hostile);
            if hostile == 0 {
                return vehicle_seat_next(c, m);
            }
            vehicle_seats_enemy(c, m)
        }
        0x1b_905a => {
            let taken = c.eax as u8;
            test8(c, taken);
            if taken != 0 {
                return vehicle_seat_next(c, m);
            }
            c.eax = get(m, c.esp, 0x20)?;
            let seat = get16(m, c.ebp, 0)?;
            low16(&mut c.edx, seat);
            c.eax = get(m, c.eax, 0)?;
            c.ecx = get(m, c.edi, 0x18)?;
            m.call(c, 0x0c_8200, 0x1b_9070)
        }
        0x1b_9070 => {
            let free = c.eax as u8;
            test8(c, free);
            if free != 0 {
                put8(m, c.esp, 0x13, 1)?;
            }
            vehicle_seat_next(c, m)
        }
        _ => {
            c.esp = sub(c, c.esp, 0x314);
            c.eax = m.u32(ACTORS)?;
            c.ecx = get(m, c.eax, 0x44)?;
            c.eax = get(m, c.esp, 0x31c)?;
            push(c, m, c.ebx)?;
            push(c, m, c.edi)?;
            c.edi = get(m, c.esp, 0x320)?;
            c.edi = offset(c, c.edi, ACTOR_STRIDE);
            push(c, m, 0x40)?;
            c.edi = add(c, c.edi, c.ecx);
            c.ecx = at(c.esp, 0x10);
            push(c, m, c.ecx)?;
            c.edx = at(c.esp, 0x24);
            push(c, m, c.edx)?;
            low8(&mut c.ebx, 0);
            test8(c, 0);
            push(c, m, c.eax)?;
            put8(m, c.esp, 0x1b, 0)?;
            put(m, c.esp, 0x20, NONE)?;
            put(m, c.esp, 0x1c, 0)?;
            m.call(c, OBJECT_QUERY, 0x1b_8f84)
        }
    }
}

/// The seat records from the one in AX.
fn vehicle_seat(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = sx(c.eax as u16);
    c.eax = at(c.eax, c.eax.wrapping_mul(2));
    c.eax = shl(c, c.eax, 2);
    let record = at(c.esp, c.eax);
    c.esi = get(m, record, 0x24)?;
    c.edx = get(m, record, 0x2c)?;
    c.ecx = at(record, 0x24);
    put(m, c.esp, 0x20, c.ecx)?;
    let seen = get(m, c.esp, 0x18)?;
    cmp(c, c.esi, seen);
    if c.esi != seen {
        c.ebx = m.u32(OBJECTS)?;
        c.ebx = get(m, c.ebx, 0x44)?;
        c.ecx = c.esi;
        c.ecx = logic(c, c.ecx & 0xffff);
        c.ecx *= 3;
        c.ecx = get(m, at(c.ebx, c.ecx * 4), 8)?;
        let kind = get8(m, c.ecx, 0xaa)?;
        cmp8(c, kind, 1);
        if kind == 1 {
            c.ebx = get(m, c.ecx, 0x3b4)?;
            logic(c, c.ebx);
            if c.ebx != 0 {
                return vehicle_seats_enemy(c, m);
            }
        }
        put(m, c.esp, 0x18, c.esi)?;
    }
    c.edx = get(m, c.edx, 0)?;
    c.edx = shr(c, c.edx, 0xb);
    test8(c, c.edx as u8 & 1);
    if c.edx & 1 != 0 {
        return vehicle_seat_next(c, m);
    }
    c.ebp = at(at(c.esp, c.eax), 0x28);
    c.ebx = logic(c, 0);
    let seat = get16(m, c.ebp, 0)?;
    low16(&mut c.ebx, seat);
    c.eax = c.esi;
    push(c, m, c.ebx)?;
    m.call(c, 0x0c_8f60, 0x1b_9005)
}

fn vehicle_seat_next(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = get(m, c.esp, 0x1c)?;
    c.eax = inc(c, c.eax);
    let count = get16(m, c.esp, 0x14)?;
    cmp16(c, c.eax as u16, count);
    put(m, c.esp, 0x1c, c.eax)?;
    if (c.eax as u16 as i16) < count as i16 {
        return vehicle_seat(c, m);
    }
    let free = get8(m, c.esp, 0x13)?;
    low8(&mut c.eax, free);
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.edi = pop(c, m)?;
    vehicle_seats_leave(c, m)
}

fn vehicle_seats_enemy(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.edi = pop(c, m)?;
    low8(&mut c.eax, 0);
    test8(c, 0);
    vehicle_seats_leave(c, m)
}

fn vehicle_seats_leave(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 0x314);
    m.ret(c, 8)
}

/// `0x1b90b0`: whether everyone aboard the vehicle in ECX is friendly.
fn friendly_vehicle(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x1b_90f0 {
        return friendly_riders(c, m);
    }
    if pc == 0x1b_9173 {
        al_is_zero(c);
        if c.eax as u8 == 0 {
            c.esi = pop(c, m)?;
            return friendly_leave(c, m);
        }
        return friendly_next(c, m);
    }
    c.edx = m.u32(ACTORS)?;
    c.eax = offset(c, c.eax, ACTOR_STRIDE);
    push(c, m, c.ebx)?;
    c.ecx = logic(c, c.ecx & 0xffff);
    push(c, m, c.edi)?;
    c.edi = get(m, c.edx, 0x44)?;
    c.edx = m.u32(OBJECTS)?;
    c.edx = get(m, c.edx, 0x44)?;
    c.ecx *= 3;
    c.ecx = get(m, at(c.edx, c.ecx * 4), 8)?;
    c.ecx = get(m, c.ecx, 0x10)?;
    c.eax = add(c, c.eax, c.edi);
    cmp(c, c.ecx, NONE);
    c.ebx = c.eax;
    low8(&mut c.eax, 1);
    if c.ecx == NONE {
        return friendly_leave(c, m);
    }
    push(c, m, c.esi)?;
    friendly_riders(c, m)
}

/// The occupants from the handle in ECX, up to the next allegiance check.
fn friendly_riders(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let mut links = 0..MAX_LINKS;
    loop {
        if links.next().is_none() {
            return Ok(TransferAbi::resume(0x1b_90f0));
        }
        c.ecx = logic(c, c.ecx & 0xffff);
        c.edx = at(c.ecx, c.ecx.wrapping_mul(2));
        c.ecx = m.u32(OBJECTS)?;
        c.ecx = get(m, c.ecx, 0x44)?;
        c.edi = get(m, at(c.ecx, c.edx.wrapping_mul(4)), 8)?;
        let kind = get8(m, c.edi, 0xaa)?;
        low8(&mut c.ecx, kind);
        test8(c, kind);
        if kind == 0 {
            let team = get16(m, c.edi, 0x1fc)?;
            cmp16(c, team, 0xffff);
            if team != 0xffff {
                c.eax = get(m, c.edi, 0x12c)?;
                c.ecx = logic(c, 0);
                cmp(c, c.eax, NONE);
                if c.eax != NONE {
                    c.edx = m.u32(ACTORS)?;
                    c.ecx = get(m, c.edx, 0x44)?;
                    c.eax = offset(c, c.eax, ACTOR_STRIDE);
                    let theirs = get16(m, at(c.eax, c.ecx), 0x24)?;
                    low16(&mut c.ecx, theirs);
                } else {
                    c.eax = get(m, c.edi, 0x13c)?;
                    cmp(c, c.eax, NONE);
                    if c.eax != NONE {
                        c.edx = m.u32(EFFECTS)?;
                        c.ecx = get(m, c.edx, 0x44)?;
                        c.eax = offset(c, c.eax, 0x21c);
                        let theirs = get8(m, at(c.eax, c.ecx), 0xc0)?;
                        low16(&mut c.ecx, theirs as i8 as u16);
                    }
                }
                let ours = get16(m, c.ebx, 0x24)?;
                low16(&mut c.esi, ours);
                return m.call(c, 0x1d_f560, 0x1b_9173);
            }
        }
        c.ecx = get(m, c.edi, 0xc)?;
        cmp(c, c.ecx, NONE);
        if c.ecx == NONE {
            break;
        }
    }
    c.esi = pop(c, m)?;
    friendly_leave(c, m)
}

fn friendly_next(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = get(m, c.edi, 0xc)?;
    cmp(c, c.ecx, NONE);
    if c.ecx != NONE {
        return friendly_riders(c, m);
    }
    c.esi = pop(c, m)?;
    friendly_leave(c, m)
}

fn friendly_leave(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 0)
}

/// Clears seat bit ECX (tested before `mask` is built) of the unit in EAX.
fn release_seat(
    c: &mut CpuAbi,
    m: &mut Guest,
    mask: fn(&mut CpuAbi) -> &mut u32,
) -> Result<(), GuestFault> {
    cmp(c, c.ecx, 0x20);
    if c.ecx as i32 >= 0x20 {
        return Ok(());
    }
    *mask(c) = 1;
    let bit = shl(c, 1, c.ecx);
    *mask(c) = bit;
    c.ecx = get(m, c.eax, 0x3b4)?;
    *mask(c) = !bit;
    c.ecx = logic(c, c.ecx & !bit);
    put(m, c.eax, 0x3b4, c.ecx)
}

/// `0x1b9e70`: keeps or replaces the seat in the order at ESI.
fn vehicle_update_seat(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1b_9ea5 => {
            let kept = c.eax as u8;
            test8(c, kept);
            if kept != 0 {
                put8(m, c.esp, 0xb, 1)?;
                return vehicle_choose(c, m);
            }
            c.eax = get(m, c.esi, 0)?;
            c.ecx = sx(get16(m, c.esi, 4)?);
            c.edx = m.u32(OBJECTS)?;
            c.edx = get(m, c.edx, 0x44)?;
            c.eax = logic(c, c.eax & 0xffff);
            logic(c, c.ecx);
            c.eax *= 3;
            c.eax = get(m, at(c.edx, c.eax * 4), 8)?;
            if c.ecx as i32 >= 0 {
                release_seat(c, m, |c| &mut c.edx)?;
            }
            let flags = get8(m, c.esi, 6)?;
            low8(&mut c.ebx, flags >> 3 & 1);
            test8(c, flags >> 3 & 1);
            put16(m, c.esi, 4, 0xffff)?;
            put(m, c.esi, 0, NONE)?;
            vehicle_choose(c, m)
        }
        0x1b_9f3e => {
            let check = get8(m, c.ebx, 0x85)?;
            low8(&mut c.eax, check);
            test8(c, check);
            if check == 0 {
                return vehicle_pick(c, m, 0);
            }
            c.eax = c.edi;
            m.call(c, 0x26_76d0, 0x1b_9f4f)
        }
        0x1b_9f4f => {
            let flying = c.eax as u8;
            test8(c, flying);
            if flying == 0 {
                return vehicle_pick(c, m, 1);
            }
            c.eax = c.edi;
            m.call(c, 0x1e_2030, 0x1b_9f5a)
        }
        0x1b_9f5a => {
            let able = c.eax as u8;
            test8(c, able);
            vehicle_pick(c, m, u8::from(able == 0))
        }
        0x1b_9f8b => {
            let seat = c.eax as u16;
            cmp16(c, seat, 0xffff);
            put16(m, c.esi, 4, seat)?;
            if seat != 0xffff {
                c.eax = get(m, c.esp, 0xc)?;
                cmp(c, c.eax, NONE);
                if c.eax != NONE {
                    c.ebp = pop(c, m)?;
                    put(m, c.esi, 0, c.eax)?;
                    low8(&mut c.eax, 1);
                    return vehicle_seat_leave(c, m);
                }
            }
            vehicle_seat_kept(c, m)
        }
        _ => {
            c.esp = sub(c, c.esp, 0x30c);
            let seat = get16(m, c.esi, 4)?;
            low16(&mut c.ecx, seat);
            push(c, m, c.ebx)?;
            low8(&mut c.ebx, 0);
            test8(c, 0);
            cmp16(c, seat, 0xffff);
            push(c, m, c.ebp)?;
            c.ebp = get(m, c.esp, 0x31c)?;
            put8(m, c.esp, 0xb, 0)?;
            if seat == 0xffff {
                low8(&mut c.ebx, 1);
                return vehicle_choose(c, m);
            }
            c.edx = get(m, c.esi, 0)?;
            let al = c.eax as u8;
            test8(c, al);
            low8(&mut c.eax, u8::from(al == 0));
            let words = [c.ebp, 0, c.eax, 0, c.edx];
            for word in words {
                push(c, m, word)?;
            }
            c.eax = c.edi;
            m.call(c, 0x1b_aae0, 0x1b_9ea5)
        }
    }
}

/// Looks for another seat when the old one is gone and one is wanted.
fn vehicle_choose(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let seat = get16(m, c.esi, 4)?;
    cmp16(c, seat, 0xffff);
    if seat == 0xffff {
        let wanted = c.ebx as u8;
        test8(c, wanted);
        if wanted != 0 {
            c.ebx = get(m, c.esp, 0x318)?;
            c.edx = get(m, c.ebx, 0x80)?;
            push(c, m, 0x40)?;
            c.eax = at(c.esp, 0x10);
            push(c, m, c.eax)?;
            c.ecx = at(c.esp, 0x1c);
            push(c, m, c.ecx)?;
            push(c, m, c.edx)?;
            put(m, c.esp, 0x1c, 0)?;
            return m.call(c, OBJECT_QUERY, 0x1b_9f3e);
        }
    }
    vehicle_seat_kept(c, m)
}

fn vehicle_pick(c: &mut CpuAbi, m: &mut Guest, strict: u8) -> Step {
    put8(m, c.esp, 0x10, strict)?;
    c.ecx = get(m, c.esp, 0x10)?;
    push(c, m, c.ebp)?;
    c.eax = at(c.esp, 0x10);
    push(c, m, c.eax)?;
    c.eax = get(m, c.ebx, 0x80)?;
    push(c, m, c.ecx)?;
    c.edx = at(c.esp, 0x20);
    push(c, m, c.edx)?;
    c.edx = get(m, c.esp, 0x1c)?;
    push(c, m, c.eax)?;
    push(c, m, c.edi)?;
    m.call(c, 0x1b_b1d0, 0x1b_9f8b)
}

fn vehicle_seat_kept(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let kept = get8(m, c.esp, 0xb)?;
    low8(&mut c.eax, kept);
    c.ebp = pop(c, m)?;
    vehicle_seat_leave(c, m)
}

fn vehicle_seat_leave(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 0x30c);
    m.ret(c, 8)
}

/// `0x1b9fc0`: wanted when a prop offers a ride.
fn vehicle_desire(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1b_a00f => {
            logic(c, c.eax);
            if c.eax == 0 {
                return vehicle_desire_leave(c, m);
            }
            c.edx = m.u32(PROPS)?;
            push(c, m, c.edi)?;
            c.edi = get(m, c.edx, 0x44)?;
            vehicle_offer(c, m)
        }
        0x1b_a07d => {
            logic(c, c.eax);
            if c.eax != 0 {
                return vehicle_offer(c, m);
            }
            c.edi = pop(c, m)?;
            vehicle_desire_leave(c, m)
        }
        _ => {
            c.eax = get(m, c.esp, 4)?;
            c.ecx = m.u32(ACTORS)?;
            c.edx = get(m, c.ecx, 0x44)?;
            c.esp = sub(c, c.esp, 8);
            push(c, m, c.ebx)?;
            push(c, m, c.esi)?;
            c.esi = c.eax;
            c.esi = offset(c, c.esi, ACTOR_STRIDE);
            c.ecx = get(m, at(c.esi, c.edx), 0x858)?;
            c.esi = add(c, c.esi, c.edx);
            c.ebx = logic(c, 0);
            cmp(c, c.ecx, NONE);
            if c.ecx != NONE {
                return vehicle_desire_leave(c, m);
            }
            c.ecx = at(c.esp, 8);
            put(m, c.esp, 8, c.eax)?;
            put16(m, c.esp, 0xe, 0x4c)?;
            put16(m, c.esp, 0xc, 0xffff)?;
            m.call(c, ACTOR_QUERY, 0x1b_a00f)
        }
    }
}

fn vehicle_offer(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = sx(get16(m, c.esp, 0x10)?);
    c.eax = add(c, c.eax, 0x22);
    c.eax = at(c.eax, c.eax.wrapping_mul(2));
    c.eax = get(m, c.esi, c.eax.wrapping_mul(4))?;
    c.eax = offset(c, c.eax, PROP_STRIDE);
    let taken = get8(m, at(c.eax, c.edi), 0x86)?;
    low8(&mut c.ecx, taken);
    c.eax = add(c, c.eax, c.edi);
    test8(c, taken);
    if taken == 0 {
        c.ecx = get(m, c.esi, 0x26c)?;
        cmp(c, c.ecx, NONE);
        let usable = if c.ecx != NONE {
            let riding = get8(m, c.esi, 0x266)?;
            low8(&mut c.edx, riding);
            test8(c, riding);
            riding != 0 && {
                let ride = get(m, c.eax, 0x80)?;
                cmp(c, c.ecx, ride);
                c.ecx == ride
            }
        } else {
            let skill = get16(m, c.esi, 0x328)?;
            cmp16(c, skill, 0xa);
            (skill as i16) < 0xa
        };
        if usable {
            c.ebx = 3;
        }
    }
    c.ecx = at(c.esp, 0xc);
    m.call(c, ACTOR_QUERY, 0x1b_a07d)
}

fn vehicle_desire_leave(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esi = pop(c, m)?;
    low16(&mut c.eax, c.ebx as u16);
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 8);
    m.ret(c, 4)
}

/// `0x1ba3f0`: releases the seats the order reserved.
fn vehicle_deactivate(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x1b_a478 {
        c.eax = get(m, c.esp, 4)?;
        let count = c.eax as u16;
        test16(c, count);
        if count as i16 > 0 {
            push(c, m, c.ebp)?;
            push(c, m, c.edi)?;
            c.edx = at(c.esp, 0x10);
            c.edi = u32::from(count);
            loop {
                c.eax = get(m, c.edx, 0)?;
                c.ecx = get(m, c.esi, 0x44)?;
                c.eax = logic(c, c.eax & 0xffff);
                c.eax *= 3;
                c.eax = at(c.ecx, c.eax * 4);
                let kind = get8(m, c.eax, 3)?;
                cmp8(c, kind, 1);
                if kind == 1 {
                    c.ecx = sx(get16(m, c.edx, 4)?);
                    logic(c, c.ecx);
                    c.eax = get(m, c.eax, 8)?;
                    if c.ecx as i32 >= 0 {
                        release_seat(c, m, |c| &mut c.ebp)?;
                    }
                }
                c.edx = add(c, c.edx, 0xc);
                c.edi = dec(c, c.edi);
                if c.edi == 0 {
                    break;
                }
            }
            c.edi = pop(c, m)?;
            c.ebp = pop(c, m)?;
        }
        return vehicle_deactivate_leave(c, m);
    }
    c.ecx = get(m, c.esp, 8)?;
    c.eax = get(m, c.ecx, 0x1c)?;
    c.esp = sub(c, c.esp, 0x304);
    cmp(c, c.eax, NONE);
    push(c, m, c.esi)?;
    c.esi = m.u32(OBJECTS)?;
    if c.eax != NONE {
        let seat = get16(m, c.ecx, 0x20)?;
        low16(&mut c.ecx, seat);
        cmp16(c, seat, 0xffff);
        if seat != 0xffff {
            c.edx = get(m, c.esi, 0x44)?;
            c.eax = logic(c, c.eax & 0xffff);
            c.ecx = sx(seat);
            logic(c, c.ecx);
            c.eax *= 3;
            c.eax = get(m, at(c.edx, c.eax * 4), 8)?;
            if c.ecx as i32 >= 0 {
                release_seat(c, m, |c| &mut c.edx)?;
            }
        }
    }
    c.ecx = get(m, c.esp, 0x314)?;
    c.eax = get(m, c.ecx, 0x80)?;
    cmp(c, c.eax, NONE);
    if c.eax != NONE {
        let kind = get16(m, c.ecx, 0x7c)?;
        cmp16(c, kind, 1);
        if kind == 1 {
            push(c, m, 0x40)?;
            c.ecx = at(c.esp, 8);
            push(c, m, c.ecx)?;
            c.edx = at(c.esp, 0x10);
            push(c, m, c.edx)?;
            push(c, m, c.eax)?;
            put(m, c.esp, 0x14, 0)?;
            return m.call(c, OBJECT_QUERY, 0x1b_a478);
        }
    }
    vehicle_deactivate_leave(c, m)
}

fn vehicle_deactivate_leave(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esi = pop(c, m)?;
    c.esp = add(c, c.esp, 0x304);
    m.ret(c, 12)
}

/// `0x1bc6d0`: wanted when the group's vehicle has a seat for the actor.
fn vehicle_pickup_desire(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1b_c757 => {
            c.eax = get(m, c.esp, 0xc)?;
            cmp16(c, c.eax as u16, c.esi as u16);
            if c.eax as u16 as i16 <= c.esi as u16 as i16 {
                return pickup_leave(c, m);
            }
            c.eax = logic(c, c.eax & 0xffff);
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            c.ebp = at(c.esp, 0x28);
            put(m, c.esp, 0x14, c.eax)?;
            pickup_seat(c, m)
        }
        0x1b_c79b => {
            cmp(c, c.eax, NONE);
            if c.eax == NONE {
                c.eax = get(m, c.esp, 0x328)?;
                push(c, m, 0)?;
                push(c, m, c.edi)?;
                c.ebx = c.esi;
                return m.call(c, 0x1b_8d80, 0x1b_c7bb);
            }
            let driver = c.ebx as u8;
            test8(c, driver);
            if driver != 0 {
                let count = get(m, c.esp, 0x1c)?;
                put(m, c.esp, 0x1c, count.wrapping_add(1))?;
                inc_flags(c, count);
            }
            pickup_next(c, m)
        }
        0x1b_c7bb => {
            let taken = c.eax as u8;
            test8(c, taken);
            if taken == 0 {
                let driver = get8(m, c.esp, 0x13)?;
                low8(&mut c.eax, driver);
                test8(c, driver);
                if driver != 0 {
                    let count = get(m, c.esp, 0x18)?;
                    put(m, c.esp, 0x18, count.wrapping_add(1))?;
                    inc_flags(c, count);
                }
            }
            pickup_next(c, m)
        }
        _ => {
            c.esp = sub(c, c.esp, 0x314);
            c.eax = get(m, c.esp, 0x318)?;
            c.ecx = m.u32(ACTORS)?;
            c.eax = offset(c, c.eax, ACTOR_STRIDE);
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.edi = get(m, c.ecx, 0x44)?;
            c.ecx = get(m, at(c.eax, c.edi), 0x7c)?;
            c.eax = add(c, c.eax, c.edi);
            c.esi = logic(c, 0);
            cmp(c, c.ecx, NONE);
            put(m, c.esp, 0x18, 0)?;
            if c.ecx == NONE {
                c.edi = pop(c, m)?;
                low16(&mut c.eax, 0);
                test16(c, 0);
                c.esi = pop(c, m)?;
                c.esp = add(c, c.esp, 0x314);
                return m.ret(c, 4);
            }
            c.ecx = logic(c, c.ecx & 0xffff);
            c.edx = at(c.ecx, c.ecx.wrapping_mul(4));
            c.ecx = m.u32(CLUMPS)?;
            c.ecx = get(m, c.ecx, 0x44)?;
            c.edx = shl(c, c.edx, 4);
            let size = get16(m, at(c.edx, c.ecx), 0x10)?;
            cmp16(c, size, 1);
            if size as i16 <= 1 {
                return pickup_leave(c, m);
            }
            push(c, m, 0x40)?;
            c.edx = at(c.esp, 0x10);
            push(c, m, c.edx)?;
            c.edx = get(m, c.eax, 0x26c)?;
            c.ecx = at(c.esp, 0x24);
            push(c, m, c.ecx)?;
            push(c, m, c.edx)?;
            put(m, c.esp, 0x24, c.esi)?;
            put(m, c.esp, 0x20, c.esi)?;
            put(m, c.esp, 0x1c, c.esi)?;
            m.call(c, OBJECT_QUERY, 0x1b_c757)
        }
    }
}

/// The seat records from the one at EBP.
fn pickup_seat(c: &mut CpuAbi, m: &mut Guest) -> Step {
    loop {
        c.eax = get(m, c.ebp, 4)?;
        c.ebx = get(m, c.eax, 0)?;
        c.ecx = c.ebx;
        c.ecx = shr(c, c.ecx, 0xb);
        test8(c, c.ecx as u8 & 1);
        if c.ecx & 1 == 0 {
            break;
        }
        if !pickup_advance(c, m)? {
            return pickup_total(c, m);
        }
    }
    c.edi = get(m, c.ebp, 4u32.wrapping_neg())?;
    c.esi = logic(c, 0);
    let seat = get16(m, c.ebp, 0)?;
    low16(&mut c.esi, seat);
    c.ebx = shr(c, c.ebx, 3);
    let byte_value = c.ebx as u8 & 1;
    low8(&mut c.ebx, byte_value);
    test8(c, c.ebx as u8);
    c.eax = c.edi;
    put8(m, c.esp, 0x13, c.ebx as u8)?;
    push(c, m, c.esi)?;
    m.call(c, 0x0c_8f60, 0x1b_c79b)
}

/// Steps to the next record; false after the last.
fn pickup_advance(c: &mut CpuAbi, m: &mut Guest) -> Result<bool, GuestFault> {
    c.eax = get(m, c.esp, 0x14)?;
    c.ebp = add(c, c.ebp, 0xc);
    c.eax = dec(c, c.eax);
    put(m, c.esp, 0x14, c.eax)?;
    Ok(c.eax != 0)
}

fn pickup_next(c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pickup_advance(c, m)? {
        pickup_seat(c, m)
    } else {
        pickup_total(c, m)
    }
}

fn pickup_total(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let drivers = get16(m, c.esp, 0x1c)?;
    cmp16(c, drivers, 0);
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    if drivers == 0 {
        let free = get16(m, c.esp, 0x10)?;
        cmp16(c, free, 0);
        if free as i16 > 0 {
            put(m, c.esp, 0x18, 3)?;
        }
    }
    pickup_leave(c, m)
}

fn pickup_leave(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let desire = get16(m, c.esp, 0x18)?;
    low16(&mut c.eax, desire);
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.esp = add(c, c.esp, 0x314);
    m.ret(c, 4)
}

/// `0x1bd890`: picks the prop from which to right a flipped vehicle.
fn vehicle_flip_activate(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1b_d931 | 0x1b_d979 => {
            c.esi = c.eax;
            logic(c, c.esi);
            if c.esi == 0 {
                flip_search(c, m)
            } else {
                flip_candidate(c, m)
            }
        }
        0x1b_d96c => {
            let accepted = c.eax as u8;
            test8(c, accepted);
            if accepted == 0 {
                return flip_query(c, m);
            }
            c.ebx = get(m, c.esi, 4)?;
            cmp(c, c.ebx, NONE);
            if c.ebx != NONE {
                return flip_claim(c, m);
            }
            flip_search(c, m)
        }
        0x1b_d99b => {
            cmp(c, c.eax, NONE);
            if c.eax != NONE {
                put8(m, c.ebp, 0xc, 1)?;
                put(m, c.ebp, 0x10, c.eax)?;
            }
            cmp(c, c.eax, NONE);
            c.ebx = c.eax;
            if c.eax == NONE {
                return flip_leave(c, m);
            }
            flip_claim(c, m)
        }
        _ => {
            c.ecx = get(m, c.esp, 4)?;
            c.edx = m.u32(ACTORS)?;
            c.eax = c.ecx;
            c.esp = sub(c, c.esp, 8);
            c.eax = offset(c, c.eax, ACTOR_STRIDE);
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            c.ebp = get(m, c.esp, 0x18)?;
            push(c, m, c.esi)?;
            c.esi = get(m, c.edx, 0x44)?;
            let flags = get8(m, c.ebp, 0x1c)?;
            low8(&mut c.edx, flags);
            c.ebx = logic(c, NONE);
            c.eax = add(c, c.eax, c.esi);
            test8(c, flags & 1);
            push(c, m, c.edi)?;
            c.edi = c.ebx;
            if flags & 1 != 0 {
                c.edi = get(m, c.ebp, 0x20)?;
            }
            c.eax = get(m, c.eax, 0x338)?;
            cmp(c, c.eax, c.ebx);
            if c.eax == c.ebx {
                return flip_leave(c, m);
            }
            c.edx = m.u32(REFS)?;
            c.esi = get(m, c.edx, 0x44)?;
            c.eax = offset(c, c.eax, REF_STRIDE);
            c.eax = add(c, c.eax, c.esi);
            c.eax = get(m, c.eax, 0x14)?;
            cmp(c, c.eax, c.ebx);
            if c.eax == c.ebx {
                return flip_leave(c, m);
            }
            c.edx = m.u32(SQUADS)?;
            c.esi = get(m, c.edx, 0x44)?;
            c.eax = offset(c, c.eax, SQUAD_STRIDE);
            c.eax = add(c, c.eax, c.esi);
            if c.eax == 0 {
                return flip_leave(c, m);
            }
            c.eax = add(c, c.eax, 0x70);
            if c.eax == 0 {
                return flip_leave(c, m);
            }
            put(m, c.esp, 0x10, c.ecx)?;
            c.ecx = at(c.esp, 0x10);
            put16(m, c.esp, 0x16, 0x5d)?;
            put16(m, c.esp, 0x14, c.ebx as u16)?;
            m.call(c, ACTOR_QUERY, 0x1b_d931)
        }
    }
}

/// Offers the prop at ESI when it serves the wanted vehicle.
fn flip_candidate(c: &mut CpuAbi, m: &mut Guest) -> Step {
    cmp(c, c.edi, NONE);
    if c.edi != NONE {
        c.eax = get(m, c.esi, 4)?;
        c.ecx = m.u32(PROPS)?;
        c.edx = get(m, c.ecx, 0x44)?;
        c.eax = offset(c, c.eax, PROP_STRIDE);
        let vehicle = get(m, at(c.eax, c.edx), 0x80)?;
        cmp(c, vehicle, c.edi);
        if vehicle != c.edi {
            return flip_query(c, m);
        }
    }
    c.eax = get(m, c.esp, 0x14)?;
    push(c, m, c.eax)?;
    c.eax = get(m, c.esp, 0x20)?;
    c.edx = c.ebp;
    m.call(c, 0x26_ecc0, 0x1b_d96c)
}

fn flip_query(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = at(c.esp, 0x10);
    m.call(c, ACTOR_QUERY, 0x1b_d979)
}

fn flip_search(c: &mut CpuAbi, m: &mut Guest) -> Step {
    cmp(c, c.edi, NONE);
    if c.edi == NONE {
        return flip_leave(c, m);
    }
    c.ebx = get(m, c.esp, 0x1c)?;
    m.call(c, 0x26_e940, 0x1b_d99b)
}

/// Reserves the prop in EBX.
fn flip_claim(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = m.u32(PROPS)?;
    c.edx = get(m, c.ecx, 0x44)?;
    let fresh = get8(m, c.ebp, 0xc)?;
    low8(&mut c.ecx, fresh);
    c.eax = c.ebx;
    c.eax = offset(c, c.eax, PROP_STRIDE);
    c.eax = add(c, c.eax, c.edx);
    test8(c, fresh);
    if fresh != 0 {
        c.ecx = m.u32(OBJECTS)?;
        put(m, c.eax, 0x80, c.edi)?;
        c.esi = logic(c, 0);
        put16(m, c.eax, 0x84, 0)?;
        put16(m, c.eax, 0x94, 0)?;
        c.ecx = get(m, c.ecx, 0x44)?;
        c.edi = logic(c, c.edi & 0xffff);
        c.edx = at(c.edi, c.edi.wrapping_mul(2));
        c.edx = get(m, at(c.ecx, c.edx.wrapping_mul(4)), 8)?;
        c.ecx = get(m, c.edx, 0)?;
        c.edx = m.u32(TAGS)?;
        c.ecx = logic(c, c.ecx & 0xffff);
        c.ecx = shl(c, c.ecx, 4);
        c.ecx = get(m, at(c.ecx, c.edx), 8)?;
        c.edx = logic(c, 0);
        let weight = get16(m, c.ecx, 0x244)?;
        cmp16(c, weight, 0);
        low8(&mut c.edx, u8::from(weight as i16 > 0));
        c.edx = at(at(c.edx, c.edx), 1);
        put16(m, c.eax, 0x86, c.edx as u16)?;
    }
    c.ecx = logic(c, 0);
    let flags = get16(m, c.ebp, 0x1c)?;
    low16(&mut c.ecx, flags);
    c.ecx = logic(c, c.ecx & 0xffff_ffe1);
    c.ecx = logic(c, c.ecx | 1);
    put16(m, c.ebp, 0x1c, c.ecx as u16)?;
    c.edx = get(m, c.eax, 0x80)?;
    put(m, c.ebp, 0x20, c.edx)?;
    put16(m, c.ebp, 0x24, 0xffff)?;
    flip_leave(c, m)
}

fn flip_leave(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.eax = c.ebx;
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 8);
    m.ret(c, 8)
}

/// `0x1bed40`: climbs out, toward a group member when the squad asks.
fn emerge_control(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = m.u32(ACTORS)?;
    push(c, m, c.ebx)?;
    push(c, m, c.ebp)?;
    c.ebp = get(m, c.esp, 0xc)?;
    c.edx = m.u32(REFS)?;
    c.ebx = get(m, c.edx, 0x44)?;
    c.ecx = c.ebp;
    c.ecx = offset(c, c.ecx, ACTOR_STRIDE);
    push(c, m, c.esi)?;
    c.esi = get(m, c.eax, 0x44)?;
    c.eax = get(m, at(c.ecx, c.esi), 0x338)?;
    c.ecx = add(c, c.ecx, c.esi);
    c.eax = offset(c, c.eax, REF_STRIDE);
    c.eax = add(c, c.eax, c.ebx);
    c.eax = get(m, c.eax, 0x14)?;
    c.edx = logic(c, 0);
    cmp(c, c.eax, NONE);
    push(c, m, c.edi)?;
    if c.eax != NONE {
        c.edi = m.u32(SQUADS)?;
        c.ebx = get(m, c.edi, 0x44)?;
        c.eax = offset(c, c.eax, SQUAD_STRIDE);
        c.eax = add(c, c.eax, c.ebx);
        if c.eax != 0 {
            c.edx = at(c.eax, 0x70);
        }
    }
    let wait = get16(m, c.edx, 0x8c)?;
    cmp16(c, wait, 0);
    if wait as i16 <= 0 {
        let called = get8(m, c.edx, 0x88)?;
        low8(&mut c.eax, called);
        test8(c, called);
        if called == 0 {
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            put16(m, c.ecx, 0x41c, 3)?;
            put16(m, c.ecx, 0x420, 2)?;
            put8(m, c.ecx, 0x4a1, 1)?;
            c.ebx = pop(c, m)?;
            return m.ret(c, 12);
        }
    }
    c.edx = get(m, c.esp, 0x1c)?;
    c.edi = logic(c, NONE);
    c.edx = add(c, c.edx, 4);
    c.ebx = 10;
    loop {
        c.eax = get(m, c.edx, 0)?;
        cmp(c, c.eax, NONE);
        if c.eax != NONE {
            cmp(c, c.eax, c.ebp);
            if c.eax != c.ebp {
                c.eax = offset(c, c.eax, ACTOR_STRIDE);
                c.edi = get(m, at(c.eax, c.esi), 0x18)?;
            }
        }
        c.edx = add(c, c.edx, 0xc);
        c.ebx = dec(c, c.ebx);
        if c.ebx == 0 {
            break;
        }
    }
    cmp(c, c.edi, NONE);
    if c.edi != NONE {
        put16(m, c.ecx, 0x430, 2)?;
        put16(m, c.ecx, 0x434, 6)?;
        put(m, c.ecx, 0x438, c.edi)?;
        put16(m, c.ecx, 0x444, 0xffff)?;
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    put8(m, c.ecx, 0x4a1, 1)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 12)
}

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    METHODS.iter().map(|m| m.entry)
}

/// The callees the lift must keep.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    CALLEES.iter().map(|&(target, _)| target)
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|root| root.feature == FEATURE) {
        let entry = root.entry;
        let index = METHODS
            .binary_search_by_key(&entry, |m| m.entry)
            .map_err(|_| anyhow::anyhow!("unknown behaviour transition at {entry:#x}"))?;
        let method = &METHODS[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !method.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate behaviour transition or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, method.len)?) == method.hash,
            "unexpected behaviour transition at {entry:#x}"
        );
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            (method.run)(method.entry, cpu, &mut ctx.memory())
        });
        dispatch.implement_resumes(entry, method.resumes, move |cpu, ctx, pc| {
            (method.run)(pc, cpu, &mut ctx.memory())
        });
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
