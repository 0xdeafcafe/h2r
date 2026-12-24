//! AI behaviour methods with integer bodies: the desire, next-behaviour,
//! activate and control slots of the behaviour descriptors, and the small
//! helpers beside them. Each leaves retail's scratch registers, flags and
//! stack writes. See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::fnv64 as fnv1a;
use std::ops::Range;

use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, logic_flags, sub_flags};
use runtime::guest::{Access, FaultReason};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:behavior_method";
pub(crate) const NAME: &str = "Behaviour method";

// Globals, each a pointer to a pool whose records are at `+0x44`.
const ACTORS: u32 = 0x4f_55f0;
const OBJECTS: u32 = 0x4e_0300;
const SQUADS: u32 = 0x50_2414;
const REFS: u32 = 0x50_2418;
const PROPS: u32 = 0x50_241c;
const CLUMPS: u32 = 0x50_2420;
const JOINTS: u32 = 0x50_2424;
const ENCOUNTERS: u32 = 0x51_e9d8;
// Other globals.
const DEFINITIONS: u32 = 0x4e_0350;
const GAME_TIME: u32 = 0x51_0c54;
/// The two answer words of the "next behaviour" slots.
const NEXT_DONE: u32 = 0x46_fbe4;
const NEXT_STAY: u32 = 0x46_fbe8;
/// The point the aim words take when nothing names one.
const NO_POINT: u32 = 0x47_0fa0;
const DEFAULT_AXIS: u32 = 0x46_87a8;
const NO_PURSUIT: u32 = 0x47_1004;

const ACTOR_STRIDE: u32 = 0x888;
const REF_STRIDE: u32 = 0x3c;
const PROP_STRIDE: u32 = 0xc4;
const JOINT_STRIDE: u32 = 0xbc;
const SQUAD_STRIDE: u32 = 0x124;
const NONE: u32 = u32::MAX;

/// `0x1b3070`, `patrol_choose_next_area`.
const CHOOSE_PATROL_AREA: u32 = 0x1b_3070;
/// `0x1a79e0`, `behavior_decide_prioritized`.
const DECIDE_PRIORITIZED: u32 = 0x1a_79e0;

type Step = Result<TransferAbi, GuestFault>;

struct Method {
    entry: u32,
    len: usize,
    /// FNV-1a of the retail body.
    hash: u64,
    run: fn(&mut CpuAbi, &mut Guest) -> Step,
}

const fn method(
    entry: u32,
    len: usize,
    hash: u64,
    run: fn(&mut CpuAbi, &mut Guest) -> Step,
) -> Method {
    Method {
        entry,
        len,
        hash,
        run,
    }
}

static METHODS: &[Method] = &[
    method(0x1a_9b50, 109, 0x4aae_9376_48d2_d0fd, berserk_impulse),
    method(0x1a_a6e0, 103, 0x8c1d_d9ce_1526_009b, melee_charge_control),
    method(0x1a_c380, 97, 0x0b1a_eb3c_6314_7a2a, cover_peek_control),
    method(0x1a_d4a0, 18, 0xdbb7_587e_da89_f23f, cover_flush_indices),
    method(
        0x1a_dce0,
        105,
        0x4c29_2f31_db88_33b3,
        coordinated_ambush_next,
    ),
    method(0x1a_ebd0, 91, 0x667e_4399_3db8_e0b9, engage_activate),
    method(0x1b_06f0, 30, 0xba47_a4a2_6011_4bb9, flush_point::<0x10>),
    method(0x1b_0a10, 146, 0x9df9_f276_f4d2_6dd9, follow_next),
    method(0x1b_0c70, 96, 0xe865_e8fe_20d9_2e8c, follow_control),
    method(0x1b_1080, 95, 0xb560_f951_2e8b_c3cb, formation_member_state),
    method(0x1b_1eb0, 126, 0x066e_e51c_c6cc_4334, guard_activate),
    method(0x1b_1f30, 61, 0x043c_3442_890d_f255, guard_next),
    method(0x1b_22e0, 30, 0xfc1a_2846_e06d_b239, flush_point::<0x14>),
    method(0x1b_2340, 128, 0x98dd_beac_746a_4f82, investigate_desire),
    method(0x1b_3360, 22, 0x94c5_5944_615a_c410, patrol_activate),
    method(0x1b_3590, 98, 0x65f6_2ff3_0c9d_cdcf, post_combat_next),
    method(0x1b_3670, 109, 0xbbe2_98ef_f929_f0a6, shoot_corpse_desire),
    method(0x1b_3ea0, 55, 0x3e3d_26c1_b83d_417e, approach_desire),
    method(0x1b_3ee0, 126, 0x82a2_c62c_540e_cd3b, approach_activate),
    method(0x1b_4330, 89, 0x2868_0e88_777b_050d, postcombat_desire),
    method(
        0x1b_4490,
        56,
        0xc434_acfd_0e5f_609f,
        postpostcombat_activate,
    ),
    method(0x1b_4f10, 74, 0x9c45_8091_93dd_bf50, presearch_flush_prop),
    method(0x1b_4f60, 48, 0xa0a9_4831_1b76_ec72, overheated_impulse),
    method(
        0x1b_4f90,
        77,
        0x5d11_ed07_03ff_78ed,
        surprise_retreat_impulse,
    ),
    method(0x1b_56b0, 76, 0xa468_c62b_3352_1d0f, retreat_next),
    method(0x1b_57c0, 46, 0xf339_2d1e_2d58_522c, retreat_decide),
    method(0x1b_5a20, 119, 0x360d_4d6c_2412_efdf, search_desire),
    method(0x1b_5fe0, 35, 0xbf56_9698_7681_66cb, postsearch_control),
    method(0x1b_6010, 90, 0xd032_a634_f1cd_8d48, discard_pursuit_area),
    method(0x1b_6070, 93, 0x5e52_6040_f654_99f6, pursuit_area_discarded),
    method(
        0x1b_7650,
        117,
        0x6d5c_0a8a_2ecf_eb32,
        self_preservation_activate,
    ),
    method(0x1b_8370, 61, 0x1167_31ce_fd6d_fcd8, surprise_control),
    method(0x1b_8460, 56, 0xb715_6e6b_a9e5_a88a, surprise_flush_object),
    method(0x1b_8540, 86, 0x74d6_4dcc_4086_1c31, uncover_activate),
    method(0x1b_8c80, 54, 0xf925_5bea_d75c_55cb, ultimate_parent),
    method(0x1b_9190, 106, 0x0fd6_ac93_7e2a_b746, player_occupant),
    method(0x1b_a8c0, 205, 0xfde5_779c_119d_e218, vehicle_control),
    method(0x1b_b530, 63, 0x3766_fc58_9ffe_f0d4, vehicle_flush_object),
    method(0x1b_c580, 65, 0x15a7_36af_406d_731c, pickup_player_next),
    method(0x1b_ca20, 58, 0x55ff_14d0_c7db_4543, vehicle_pickup_control),
    method(0x1b_ca60, 72, 0xd975_9e69_ed22_efd2, vehicle_fight_desire),
    method(0x1b_cc50, 61, 0x1104_e80a_8498_a4dc, vehicle_fight_control),
    method(0x1b_d1e0, 75, 0xe8e4_407d_a3f9_dc0c, flight_wander_control),
    method(
        0x1b_dfd0,
        79,
        0x0c07_6933_c422_a1a0,
        vehicle_flip_flush_object,
    ),
    method(0x1b_f360, 99, 0xb0c3_23ee_4b4d_e415, engaged_control::<3>),
    method(0x1b_f3d0, 30, 0x8f58_026b_01b5_5fe9, flush_point::<0x0c>),
    method(0x1c_0230, 81, 0xee62_0118_9d6a_c881, board_control),
    method(0x1c_0430, 133, 0x3c07_5bf4_ef2d_157b, grapple_activate),
    method(0x1c_10a0, 65, 0x0b30_7886_3246_1652, deploy_turret_desire),
    method(
        0x1c_10f0,
        107,
        0x610d_1c36_a4a2_63af,
        deploy_turret_activate,
    ),
    method(0x1c_14b0, 103, 0x3f20_7628_ead1_ec1b, deploy_turret_control),
    method(0x1c_1590, 48, 0x9e01_383c_97f2_bf3f, stalk_desire),
    method(0x1c_22c0, 99, 0xbf39_b84a_3dfd_f40c, engaged_control::<4>),
];

// Operands and flags.

/// Stack argument `n`, from 1.
fn arg(c: &CpuAbi, m: &Guest, n: u32) -> Result<u32, GuestFault> {
    m.u32(c.esp.wrapping_add(4 * n))
}

/// The records of the pool `global` points at.
fn records(m: &Guest, global: u32) -> Result<u32, GuestFault> {
    let pool = m.u32(global)?;
    m.u32(pool.wrapping_add(0x44))
}

fn at(base: u32, offset: u32) -> u32 {
    base.wrapping_add(offset)
}

fn word(m: &Guest, address: u32) -> Result<u16, GuestFault> {
    m.read(address).map(u16::from_le_bytes)
}

fn set_word(m: &mut Guest, address: u32, value: u16) -> Result<(), GuestFault> {
    m.write(address, value.to_le_bytes())
}

fn low8(reg: &mut u32, value: u8) {
    *reg = *reg & !0xff | u32::from(value);
}

fn low16(reg: &mut u32, value: u16) {
    *reg = *reg & !0xffff | u32::from(value);
}

/// Handles carry 16-bit indices, so a longer chain has repeated a record.
const MAX_LINKS: u32 = 0x1_0000;

/// Spends one of `links` on the guest link at `at`. A cyclic chain, on which
/// retail spins for ever, runs out and faults there instead of hanging the
/// host.
fn follow(links: &mut Range<u32>, at: u32) -> Result<(), GuestFault> {
    links.next().map(drop).ok_or(GuestFault {
        addr: at,
        len: 4,
        access: Access::Read,
        reason: FaultReason::InvalidOperation,
    })
}

/// The word `depth` bytes below ESP, where a `push` writes. The matching
/// `pop` restores the register, so only the memory shows.
fn spill(c: &CpuAbi, m: &mut Guest, depth: u32, value: u32) -> Result<(), GuestFault> {
    m.set_u32(c.esp.wrapping_sub(depth), value)
}

/// `and`, `or` or `xor` on 32 bits.
fn logic(c: &mut CpuAbi, value: u32) -> u32 {
    logic_flags(c, value);
    value
}

fn test8(c: &mut CpuAbi, value: u8) {
    logic_flags(c, value as i8 as u32);
}

fn test16(c: &mut CpuAbi, value: u16) {
    logic_flags(c, value as i16 as u32);
}

fn add(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(c, a, b);
    a.wrapping_add(b)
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

/// `dec`: SUB 1 that keeps CF.
fn dec(c: &mut CpuAbi, value: u32, width: u32) -> u32 {
    let carry = c.eflags & 1;
    let defined = c.eflags_defined & 1;
    sub_flags(c, value, 1, width);
    c.eflags = c.eflags & !1 | carry;
    c.eflags_defined = c.eflags_defined & !1 | defined;
    value.wrapping_sub(1)
}

/// `inc`: ADD 1 that keeps CF.
fn inc(c: &mut CpuAbi, value: u32) -> u32 {
    let carry = c.eflags & 1;
    let defined = c.eflags_defined & 1;
    add_flags(c, value, 1);
    c.eflags = c.eflags & !1 | carry;
    c.eflags_defined = c.eflags_defined & !1 | defined;
    value.wrapping_add(1)
}

/// `shl value, count` for counts from 2 to 31.
fn shl(c: &mut CpuAbi, value: u32, count: u32) -> u32 {
    let result = logic(c, value << count);
    c.eflags |= value >> (32 - count) & 1;
    c.eflags_defined &= !0x800;
    result
}

/// `imul` of a 16-bit index by a record stride, which cannot overflow: CF and
/// OF clear, the other status flags undefined.
fn imul(c: &mut CpuAbi, index: u32, stride: u32) -> u32 {
    c.eflags &= !0x8d5;
    c.eflags_defined = c.eflags_defined & !0x8d5 | 0x801;
    index.wrapping_mul(stride)
}

/// `and reg, 0xffff; imul reg, stride`.
fn offset(c: &mut CpuAbi, handle: u32, stride: u32) -> u32 {
    let index = logic(c, handle & 0xffff);
    imul(c, index, stride)
}

/// The address of the actor named by the first argument, loaded as
/// `eax = handle; ecx = pool; edx = records; add eax, edx`.
fn actor_in_eax(c: &mut CpuAbi, m: &Guest) -> Result<(), GuestFault> {
    c.eax = arg(c, m, 1)?;
    c.ecx = m.u32(ACTORS)?;
    c.edx = m.u32(at(c.ecx, 0x44))?;
    c.eax = offset(c, c.eax, ACTOR_STRIDE);
    c.eax = add(c, c.eax, c.edx);
    Ok(())
}

/// The same with `ecx` the actor and `eax` the pool.
fn actor_in_ecx(c: &mut CpuAbi, m: &Guest) -> Result<(), GuestFault> {
    c.ecx = arg(c, m, 1)?;
    c.eax = m.u32(ACTORS)?;
    c.edx = m.u32(at(c.eax, 0x44))?;
    c.ecx = offset(c, c.ecx, ACTOR_STRIDE);
    c.ecx = add(c, c.ecx, c.edx);
    Ok(())
}

/// Writes the two mode words of an actor.
fn set_modes(m: &mut Guest, actor: u32, mode: u16, sub: u16) -> Result<(), GuestFault> {
    set_word(m, at(actor, 0x41c), mode)?;
    set_word(m, at(actor, 0x420), sub)
}

/// Clears the actor's firing and target state, EDX zero and ECX all ones.
fn clear_target(c: &mut CpuAbi, m: &mut Guest, actor: u32) -> Result<(), GuestFault> {
    let zero = c.edx as u16;
    m.set_u8(at(actor, 0x50c), c.edx as u8)?;
    m.set_u32(at(actor, 0x5ac), c.ecx)?;
    set_word(m, at(actor, 0x5b0), c.ecx as u16)?;
    set_word(m, at(actor, 0x5b4), zero)?;
    set_word(m, at(actor, 0x5b6), zero)?;
    set_word(m, at(actor, 0x4ac), zero)?;
    set_word(m, at(actor, 0x504), zero)
}

/// Gives the four firing positions at `actor + 0x402` no point.
fn clear_firing_positions(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    c.ecx = 4;
    loop {
        c.edx = m.u32(NO_POINT)?;
        m.set_u32(c.eax, c.edx)?;
        c.eax = add(c, c.eax, 6);
        c.ecx = dec(c, c.ecx, 32);
        if c.ecx == 0 {
            return Ok(());
        }
    }
}

/// Copies the three words at ECX to EDX. The first two pass through ESI, which
/// a `pop` restores, so only the third shows, in ECX.
fn copy_point(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    for offset in [0, 4] {
        let word = m.u32(at(c.ecx, offset))?;
        m.set_u32(at(c.edx, offset), word)?;
    }
    c.ecx = m.u32(at(c.ecx, 8))?;
    m.set_u32(at(c.edx, 8), c.ecx)
}

// Methods.

fn berserk_impulse(c: &mut CpuAbi, m: &mut Guest) -> Step {
    actor_in_eax(c, m)?;
    low8(&mut c.edx, m.u8(at(c.eax, 0x225))?);
    low8(&mut c.ecx, 1);
    cmp8(c, c.edx as u8, 1);
    if c.edx as u8 != 1 {
        m.set_u8(at(c.eax, 0x225), 1)?;
        let dead = m.u8(at(c.eax, 7))?;
        low8(&mut c.ecx, dead);
        test8(c, dead);
        if dead == 0 {
            c.ecx = m.u32(at(c.eax, 0x18))?;
            c.ecx = logic(c, c.ecx & 0xffff);
            c.edx = c.ecx * 3;
            c.ecx = records(m, OBJECTS)?;
            c.ecx = m.u32(at(c.ecx, c.edx * 4 + 8))?;
            c.edx = m.u32(at(c.ecx, 0x134))?;
            c.ecx = add(c, c.ecx, 0x134);
            c.edx = logic(c, c.edx | 0x20);
            m.set_u32(c.ecx, c.edx)?;
            m.set_u8(at(c.eax, 0x226), 0)?;
        }
    }
    low16(&mut c.eax, word(m, NEXT_DONE)?);
    m.ret(c, 8)
}

fn melee_charge_control(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = arg(c, m, 1)?;
    c.edx = m.u32(ACTORS)?;
    c.ecx = m.u32(at(c.edx, 0x44))?;
    c.eax = offset(c, c.eax, ACTOR_STRIDE);
    c.ecx = add(c, c.ecx, c.eax);
    set_modes(m, c.ecx, 4, 2)?;
    c.edx = m.u32(at(c.edx, 0x44))?;
    c.edx = add(c, c.edx, c.eax);
    let active = m.u8(at(c.edx, 0x50c))?;
    low8(&mut c.eax, active);
    test8(c, active);
    if active != 0 {
        c.eax = 1;
        let kind = word(m, at(c.edx, 0x504))?;
        cmp16(c, kind, 1);
        set_word(m, at(c.ecx, 0x3e0), 0)?;
        if kind == 1 {
            m.set_u8(at(c.ecx, 0x44d), 1)?;
        }
    } else {
        set_word(m, at(c.ecx, 0x3e0), 0)?;
    }
    m.ret(c, 8)
}

fn cover_peek_control(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = arg(c, m, 1)?;
    c.ecx = m.u32(ACTORS)?;
    c.eax = offset(c, c.eax, ACTOR_STRIDE);
    spill(c, m, 4, c.esi)?;
    let actors = m.u32(at(c.ecx, 0x44))?;
    c.ecx = m.u32(at(c.eax, actors.wrapping_add(0x18)))?;
    c.eax = add(c, c.eax, actors);
    c.ecx = logic(c, c.ecx & 0xffff);
    c.edx = c.ecx * 3;
    c.ecx = m.u32(OBJECTS)?;
    set_modes(m, c.eax, 4, 2)?;
    c.ecx = m.u32(at(c.ecx, 0x44))?;
    c.ecx = m.u32(at(c.ecx, c.edx * 4 + 8))?;
    c.edx = word(m, at(c.ecx, 0x346))? as i16 as u32;
    let kind = word(m, at(c.edx, c.ecx.wrapping_add(0x36)))?;
    cmp16(c, kind, 7);
    if kind == 7 {
        m.set_u8(at(c.eax, 0x488), 1)?;
    }
    m.ret(c, 8)
}

fn cover_flush_indices(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = arg(c, m, 2)?;
    let set = m.u8(at(c.eax, 0x25))?;
    low8(&mut c.ecx, set);
    test8(c, set);
    if set != 0 {
        m.set_u8(at(c.eax, 0x25), 0)?;
    }
    m.ret(c, 8)
}

fn coordinated_ambush_next(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edx = arg(c, m, 2)?;
    c.ecx = m.u32(at(c.edx, 0x10))?;
    c.eax = m.u32(NEXT_STAY)?;
    c.ecx = logic(c, c.ecx & 0xffff);
    spill(c, m, 4, c.ebx)?;
    c.ecx = imul(c, c.ecx, JOINT_STRIDE);
    let armed = m.u8(at(c.edx, 0xc))?;
    spill(c, m, 8, c.esi)?;
    let joints = records(m, JOINTS)?;
    c.ecx = add(c, c.ecx, joints);
    test8(c, armed);
    let joint = c.ecx;
    let go = if armed != 0 {
        c.edx = 1;
        let state = word(m, at(joint, 2))?;
        cmp16(c, state, 1);
        if state != 1 {
            return m.ret(c, 0xc);
        }
        let count = word(m, at(joint, 0x7c))?;
        cmp16(c, count, 2);
        if (count as i16) >= 2 {
            m.set_u8(at(joint, 0x80), 1)?;
            true
        } else {
            false
        }
    } else {
        let started = m.u8(at(joint, 0x80))?;
        low8(&mut c.edx, started);
        test8(c, started);
        if started != 0 {
            true
        } else {
            let done = m.u8(at(joint, 0x81))?;
            low8(&mut c.edx, done);
            test8(c, done);
            if done == 0 {
                return m.ret(c, 0xc);
            }
            false
        }
    };
    if go {
        c.eax = 0x46;
    } else {
        low16(&mut c.eax, word(m, NEXT_DONE)?);
    }
    m.ret(c, 0xc)
}

fn engage_activate(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = arg(c, m, 1)?;
    c.ecx = m.u32(ACTORS)?;
    c.edx = m.u32(at(c.ecx, 0x44))?;
    c.eax = offset(c, c.eax, ACTOR_STRIDE);
    set_word(m, at(c.edx, c.eax.wrapping_add(0x84)), 4)?;
    c.ecx = m.u32(at(c.ecx, 0x44))?;
    c.ecx = add(c, c.ecx, c.eax);
    set_word(m, at(c.ecx, 0x3fe), 3)?;
    c.eax = at(c.ecx, 0x402);
    clear_firing_positions(c, m)?;
    c.eax = arg(c, m, 2)?;
    m.set_u8(at(c.eax, 0xc), 0)?;
    low8(&mut c.eax, 1);
    m.ret(c, 8)
}

/// Drops the point a behaviour holds at `+AT` when told to, or when the bit
/// at `+AT+3` marks it.
fn flush_point<const AT: u32>(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let force = m.u8(at(c.esp, 0xc))?;
    low8(&mut c.eax, force);
    test8(c, force);
    c.eax = arg(c, m, 2)?;
    let mut drop = force == 0;
    if !drop {
        let marked = m.u8(at(c.eax, AT + 3))? & 0x80;
        test8(c, marked);
        drop = marked != 0;
    }
    if drop {
        c.ecx = m.u32(NO_POINT)?;
        m.set_u32(at(c.eax, AT), c.ecx)?;
    }
    m.ret(c, 0xc)
}

fn follow_next(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = arg(c, m, 1)?;
    c.edx = records(m, ACTORS)?;
    c.eax = m.u32(NEXT_DONE)?;
    c.ecx = offset(c, c.ecx, ACTOR_STRIDE);
    c.ecx = add(c, c.ecx, c.edx);
    let kind = word(m, at(c.ecx, 0x504))?;
    cmp16(c, kind, 2);
    if kind == 2 {
        return m.ret(c, 0xc);
    }
    c.ecx = m.u32(at(c.ecx, 0x30))?;
    cmp(c, c.ecx, NONE);
    if c.ecx == NONE {
        return m.ret(c, 0xc);
    }
    c.edx = m.u32(ENCOUNTERS)?;
    c.ecx = offset(c, c.ecx, 0x98);
    spill(c, m, 4, c.ebx)?;
    let base = m.u32(at(c.edx, 0x44))?;
    let index = word(m, at(c.ecx, base.wrapping_add(0x2a)))?;
    low16(&mut c.edx, index);
    c.ecx = add(c, c.ecx, base);
    cmp16(c, index, 0xffff);
    // EBX is `base`, then the flags, until the `pop` restores it.
    if index != 0xffff {
        c.edx = index as i16 as u32;
        c.edx = imul(c, c.edx, 0x7c);
        spill(c, m, 8, c.edi)?;
        let definitions = m.u32(DEFINITIONS)?;
        let table = m.u32(at(definitions, 0x244))?;
        c.edx = add(c, c.edx, table);
        if c.edx != 0 {
            let flags = m.u32(at(c.edx, 0x24))? as u8;
            test8(c, flags & 0x10);
            let mut eligible = flags & 0x10 != 0;
            if !eligible {
                test8(c, flags & 0x20);
                if flags & 0x20 != 0 {
                    let weapon = word(m, at(c.edx, 0x4e))?;
                    cmp16(c, weapon, 0xffff);
                    eligible = weapon != 0xffff;
                }
            }
            if eligible {
                let held = m.u32(at(c.ecx, 0x80))?;
                cmp(c, held, NONE);
                if held != NONE {
                    low16(&mut c.eax, word(m, NEXT_STAY)?);
                }
            }
        }
    }
    m.ret(c, 0xc)
}

fn follow_control(c: &mut CpuAbi, m: &mut Guest) -> Step {
    actor_in_eax(c, m)?;
    let state = word(m, at(c.eax, 0x270))?;
    cmp16(c, state, 4);
    if state != 4 {
        let level = word(m, at(c.eax, 0x86))?;
        cmp16(c, level, 7);
        if (level as i16) >= 7 {
            m.set_u8(at(c.eax, 0x488), 1)?;
            set_modes(m, c.eax, 3, 2)?;
        } else {
            c.ecx = 2;
            set_modes(m, c.eax, 2, 2)?;
        }
    }
    m.ret(c, 8)
}

/// CX a member index, EDX the formation: EAX the member's slot, or zero.
fn formation_member_state(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = logic(c, 0);
    let index = c.ecx as u16;
    test16(c, index);
    if (index as i16) < 0 {
        return m.ret(c, 0);
    }
    let count = word(m, at(c.edx, 0x7c))?;
    cmp16(c, index, count);
    if (index as i16) >= (count as i16) {
        return m.ret(c, 0);
    }
    c.ecx = (index as i16 as u32).wrapping_mul(3);
    c.edx = at(c.edx, c.ecx.wrapping_mul(4));
    c.ecx = m.u32(at(c.edx, 4))?;
    cmp(c, c.ecx, NONE);
    if c.ecx == NONE {
        return m.ret(c, 0);
    }
    let kind = word(m, at(c.edx, 8))?;
    cmp16(c, kind, 3);
    if kind != 3 {
        return m.ret(c, 0);
    }
    c.edx = m.u32(ACTORS)?;
    c.ecx = offset(c, c.ecx, ACTOR_STRIDE);
    spill(c, m, 4, c.esi)?;
    let actors = m.u32(at(c.edx, 0x44))?;
    let slot = word(m, at(c.ecx, actors.wrapping_add(0x190)))?;
    low16(&mut c.edx, slot);
    c.ecx = add(c, c.ecx, actors);
    test16(c, slot);
    if (slot as i16) < 0 {
        return m.ret(c, 0);
    }
    cmp16(c, slot, 4);
    if (slot as i16) >= 4 {
        return m.ret(c, 0);
    }
    c.eax = slot as i16 as u32;
    c.eax = shl(c, c.eax, 6);
    c.eax = c.eax.wrapping_add(c.ecx).wrapping_add(0x90);
    m.ret(c, 0)
}

fn guard_activate(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = arg(c, m, 1)?;
    c.eax = offset(c, c.eax, ACTOR_STRIDE);
    spill(c, m, 4, c.ebx)?;
    spill(c, m, 8, c.esi)?;
    let state = arg(c, m, 2)?;
    let fresh = m.u8(at(state, 0xd))?;
    spill(c, m, 12, c.edi)?;
    let pool = m.u32(ACTORS)?;
    c.ecx = m.u32(at(pool, 0x44))?;
    c.edx = logic(c, 0);
    c.ecx = add(c, c.ecx, c.eax);
    cmp8(c, fresh, 0);
    if fresh == 0 {
        set_word(m, at(state, 0x10), 3)?;
    }
    let target = m.u32(at(c.ecx, 0x418))?;
    m.set_u32(at(state, 0x14), target)?;
    m.set_u8(at(c.ecx, 0x3f2), 0)?;
    c.ecx = m.u32(at(pool, 0x44))?;
    c.eax = add(c, c.eax, c.ecx);
    c.ecx = logic(c, NONE);
    clear_target(c, m, c.eax)?;
    low8(&mut c.eax, 1);
    m.ret(c, 8)
}

fn guard_next(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = arg(c, m, 2)?;
    let waiting = m.u8(at(c.ecx, 0x12))?;
    low8(&mut c.edx, waiting);
    test8(c, waiting);
    c.eax = m.u32(NEXT_STAY)?;
    if waiting != 0 {
        c.edx = arg(c, m, 1)?;
        c.ecx = records(m, ACTORS)?;
        c.edx = offset(c, c.edx, ACTOR_STRIDE);
        let kind = word(m, at(c.edx, c.ecx.wrapping_add(0x504)))?;
        cmp16(c, kind, 2);
        if kind == 2 {
            low16(&mut c.eax, word(m, NEXT_DONE)?);
        }
    }
    m.ret(c, 0xc)
}

/// The prop's squad entry, EDX past its header, when the actor's reference is
/// old enough. ECX the reference handle.
fn reference_squad(c: &mut CpuAbi, m: &mut Guest) -> Result<bool, GuestFault> {
    cmp(c, c.ecx, NONE);
    if c.ecx == NONE {
        return Ok(false);
    }
    c.edx = m.u32(REFS)?;
    let refs = m.u32(at(c.edx, 0x44))?;
    c.ecx = offset(c, c.ecx, REF_STRIDE);
    c.edx = m.u32(at(c.ecx, refs.wrapping_add(0x14)))?;
    c.ecx = add(c, c.ecx, refs);
    cmp(c, c.edx, NONE);
    if c.edx == NONE {
        return Ok(false);
    }
    let squads = records(m, SQUADS)?;
    c.edx = offset(c, c.edx, SQUAD_STRIDE);
    c.edx = add(c, c.edx, squads);
    if c.edx == 0 {
        return Ok(false);
    }
    c.edx = add(c, c.edx, 0x70);
    if c.edx == 0 {
        return Ok(false);
    }
    let age = word(m, at(c.ecx, 0x24))?;
    cmp16(c, age, 3);
    Ok((age as i16) >= 3)
}

fn investigate_desire(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = arg(c, m, 1)?;
    c.eax = m.u32(ACTORS)?;
    c.ecx = offset(c, c.ecx, ACTOR_STRIDE);
    spill(c, m, 4, c.esi)?;
    let actors = m.u32(at(c.eax, 0x44))?;
    let dead = m.u8(at(c.ecx, actors.wrapping_add(7)))?;
    low8(&mut c.edx, dead);
    c.ecx = add(c, c.ecx, actors);
    c.eax = logic(c, 0);
    test8(c, dead);
    if dead != 0 {
        test16(c, 0);
        return m.ret(c, 4);
    }
    c.ecx = m.u32(at(c.ecx, 0x338))?;
    if reference_squad(c, m)? {
        c.eax = 3;
    }
    m.ret(c, 4)
}

fn patrol_activate(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = arg(c, m, 2)?;
    c.eax = add(c, c.eax, 0xc);
    m.set_u32(c.eax, 0)?;
    m.set_u32(at(c.esp, 8), c.eax)?;
    Ok(TransferAbi::jump(CHOOSE_PATROL_AREA))
}

fn post_combat_next(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = arg(c, m, 2)?;
    let target = m.u32(at(c.ecx, 0xc))?;
    cmp(c, target, NONE);
    c.eax = m.u32(NEXT_STAY)?;
    let mut done = target == NONE;
    if !done {
        let timed = m.u8(at(c.ecx, 0x17))?;
        low8(&mut c.edx, timed);
        test8(c, timed);
        let mut first = false;
        let mut check_second = timed == 0;
        if timed != 0 {
            c.edx = arg(c, m, 1)?;
            c.edx = offset(c, c.edx, ACTOR_STRIDE);
            spill(c, m, 4, c.esi)?;
            let actors = records(m, ACTORS)?;
            let kind = word(m, at(c.edx, actors.wrapping_add(0x504)))?;
            cmp16(c, kind, 2);
            first = kind == 2;
            check_second = !first;
        }
        if check_second {
            let flag = m.u8(at(c.ecx, 0x18))?;
            low8(&mut c.edx, flag);
            test8(c, flag);
            first = flag != 0;
        }
        let timer = at(c.ecx, if first { 0x10 } else { 0x12 });
        let value = dec(c, word(m, timer)?.into(), 16) as u16;
        set_word(m, timer, value)?;
        let value = word(m, timer)?;
        cmp16(c, value, 0);
        done = (value as i16) <= 0;
    }
    if done {
        low16(&mut c.eax, word(m, NEXT_DONE)?);
    }
    m.ret(c, 0xc)
}

fn shoot_corpse_desire(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = arg(c, m, 1)?;
    c.edx = m.u32(ACTORS)?;
    c.ecx = offset(c, c.ecx, ACTOR_STRIDE);
    spill(c, m, 4, c.esi)?;
    let actors = m.u32(at(c.edx, 0x44))?;
    c.ecx = add(c, c.ecx, actors);
    c.ecx = m.u32(at(c.ecx, 0x338))?;
    c.eax = logic(c, 0);
    cmp(c, c.ecx, NONE);
    if c.ecx == NONE {
        return m.ret(c, 4);
    }
    c.edx = m.u32(REFS)?;
    let refs = m.u32(at(c.edx, 0x44))?;
    c.ecx = offset(c, c.ecx, REF_STRIDE);
    c.ecx = add(c, c.ecx, refs);
    let kind = word(m, at(c.ecx, 0x18))?;
    cmp16(c, kind, 6);
    if kind != 6 {
        return m.ret(c, 4);
    }
    c.ecx = m.u32(at(c.ecx, 0x20))?;
    c.edx = records(m, OBJECTS)?;
    c.ecx = logic(c, c.ecx & 0xffff);
    c.ecx *= 3;
    c.ecx = m.u32(at(c.edx, c.ecx * 4 + 8))?;
    let gone = m.u8(at(c.ecx, 0xb2))? & 1;
    test8(c, gone);
    if gone == 0 {
        c.eax = 3;
    }
    m.ret(c, 4)
}

fn approach_desire(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = arg(c, m, 1)?;
    c.eax = m.u32(ACTORS)?;
    c.edx = m.u32(at(c.eax, 0x44))?;
    c.ecx = offset(c, c.ecx, ACTOR_STRIDE);
    c.ecx = add(c, c.ecx, c.edx);
    c.edx = m.u32(at(c.ecx, 0x7c))?;
    c.eax = logic(c, 0);
    cmp(c, c.edx, NONE);
    if c.edx != NONE {
        c.ecx = m.u32(at(c.ecx, 0x314))?;
        let done = c.ecx as u8 & 3;
        test8(c, done);
        if done == 0 {
            c.eax = 3;
        }
    }
    m.ret(c, 4)
}

fn approach_activate(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = arg(c, m, 1)?;
    c.eax = offset(c, c.eax, ACTOR_STRIDE);
    spill(c, m, 4, c.esi)?;
    let pool = m.u32(ACTORS)?;
    c.ecx = m.u32(at(pool, 0x44))?;
    c.edx = logic(c, 0);
    spill(c, m, 8, c.edi)?;
    let state = arg(c, m, 2)?;
    m.set_u8(at(state, 0xc), 0)?;
    m.set_u32(at(state, 0x10), NONE)?;
    let actors = m.u32(at(pool, 0x44))?;
    c.ecx = add(c, c.ecx, c.eax);
    c.eax = add(c, c.eax, actors);
    m.set_u8(at(c.eax, 0x50c), 0)?;
    set_word(m, at(c.eax, 0x5b4), 0)?;
    set_word(m, at(c.eax, 0x5b6), 0)?;
    m.set_u32(at(c.eax, 0x5ac), NONE)?;
    set_word(m, at(c.eax, 0x5b0), 0xffff)?;
    set_word(m, at(c.eax, 0x4ac), 0)?;
    set_word(m, at(c.eax, 0x504), 0)?;
    c.edx = m.u32(at(c.ecx, 0x314))?;
    c.eax = 1;
    c.edx = logic(c, c.edx | c.eax);
    m.set_u32(at(c.ecx, 0x314), c.edx)?;
    m.ret(c, 8)
}

fn postcombat_desire(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = arg(c, m, 1)?;
    c.edx = m.u32(ACTORS)?;
    c.ecx = offset(c, c.ecx, ACTOR_STRIDE);
    spill(c, m, 4, c.esi)?;
    let actors = m.u32(at(c.edx, 0x44))?;
    c.edx = m.u32(at(c.ecx, actors.wrapping_add(0x7c)))?;
    c.ecx = add(c, c.ecx, actors);
    c.eax = logic(c, 0);
    cmp(c, c.edx, NONE);
    if c.edx == NONE {
        return m.ret(c, 4);
    }
    spill(c, m, 4, c.ebx)?;
    let ready = m.u8(at(c.ecx, 0x227))?;
    test8(c, ready);
    if ready != 0 {
        c.edx = logic(c, c.edx & 0xffff);
        c.ecx = c.edx * 5;
        c.edx = records(m, CLUMPS)?;
        c.ecx = shl(c, c.ecx, 4);
        let state = word(m, at(c.ecx, c.edx.wrapping_add(0x26)))?;
        cmp16(c, state, 1);
        if state == 1 {
            c.eax = 3;
        }
    }
    m.ret(c, 4)
}

fn postpostcombat_activate(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = arg(c, m, 1)?;
    c.ecx = m.u32(ACTORS)?;
    c.edx = m.u32(at(c.ecx, 0x44))?;
    c.ecx = arg(c, m, 2)?;
    c.eax = offset(c, c.eax, ACTOR_STRIDE);
    c.eax = add(c, c.eax, c.edx);
    c.edx = logic(c, 0);
    set_word(m, at(c.ecx, 0x10), 0)?;
    m.set_u8(at(c.ecx, 0x16), 0)?;
    c.eax = m.u32(at(c.eax, 0x338))?;
    m.set_u32(at(c.ecx, 0xc), c.eax)?;
    m.set_u8(at(c.ecx, 0x19), 0)?;
    low8(&mut c.eax, 1);
    m.ret(c, 8)
}

fn presearch_flush_prop(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = arg(c, m, 2)?;
    c.ecx = arg(c, m, 3)?;
    spill(c, m, 4, c.esi)?;
    let held = m.u32(at(c.eax, 0x24))?;
    c.edx = logic(c, NONE);
    cmp(c, held, c.ecx);
    if held == c.ecx {
        m.set_u32(at(c.eax, 0x24), c.edx)?;
    }
    c.eax = m.u32(at(c.eax, 0x10))?;
    cmp(c, c.eax, c.edx);
    if c.eax != c.edx {
        let pool = m.u32(JOINTS)?;
        c.eax = offset(c, c.eax, JOINT_STRIDE);
        spill(c, m, 8, c.edi)?;
        let joints = m.u32(at(pool, 0x44))?;
        let member = m.u32(at(c.eax, joints.wrapping_add(0x88)))?;
        c.eax = add(c, c.eax, joints);
        cmp(c, member, c.ecx);
        if member == c.ecx {
            m.set_u32(at(c.eax, 0x88), c.edx)?;
        }
    }
    m.ret(c, 0xc)
}

fn overheated_impulse(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = arg(c, m, 1)?;
    c.edx = records(m, ACTORS)?;
    c.eax = m.u32(NEXT_DONE)?;
    c.ecx = offset(c, c.ecx, ACTOR_STRIDE);
    let hot = m.u8(at(c.ecx, c.edx.wrapping_add(0x6fc)))? & 1;
    test8(c, hot);
    if hot != 0 {
        c.eax = 0x38;
    }
    m.ret(c, 8)
}

fn surprise_retreat_impulse(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = arg(c, m, 1)?;
    c.eax = m.u32(ACTORS)?;
    c.edx = m.u32(at(c.eax, 0x44))?;
    c.eax = m.u32(NEXT_DONE)?;
    c.ecx = offset(c, c.ecx, ACTOR_STRIDE);
    c.ecx = add(c, c.ecx, c.edx);
    let count = word(m, at(c.ecx, 0x3b0))?;
    cmp16(c, count, 0);
    if (count as i16) > 0 {
        c.ecx = m.u32(at(c.ecx, 0x3b4))?;
        cmp(c, c.ecx, NONE);
        if c.ecx != NONE {
            c.eax = arg(c, m, 2)?;
            m.set_u32(at(c.eax, 0x10), c.ecx)?;
            set_word(m, at(c.eax, 0x14), 0xffff)?;
            m.set_u8(at(c.eax, 0xc), 1)?;
            c.eax = 0x38;
        }
    }
    m.ret(c, 8)
}

fn retreat_next(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = arg(c, m, 1)?;
    c.edx = m.u32(ACTORS)?;
    c.eax = m.u32(NEXT_STAY)?;
    c.ecx = offset(c, c.ecx, ACTOR_STRIDE);
    spill(c, m, 4, c.esi)?;
    let actors = m.u32(at(c.edx, 0x44))?;
    c.edx = m.u32(at(c.ecx, actors.wrapping_add(0x344)))?;
    c.ecx = add(c, c.ecx, actors);
    cmp(c, c.edx, NONE);
    if c.edx == NONE {
        c.edx = arg(c, m, 2)?;
        c.edx = m.u32(at(c.edx, 0x10))?;
        cmp(c, c.edx, NONE);
        if c.edx != NONE {
            m.set_u32(at(c.ecx, 0x344), c.edx)?;
        } else {
            low16(&mut c.eax, word(m, NEXT_DONE)?);
        }
    }
    m.ret(c, 0xc)
}

fn retreat_decide(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = arg(c, m, 1)?;
    c.edx = records(m, ACTORS)?;
    c.ecx = c.eax;
    c.ecx = offset(c, c.ecx, ACTOR_STRIDE);
    set_word(m, at(c.ecx, c.edx.wrapping_add(0x84)), 5)?;
    m.set_u32(at(c.esp, 4), c.eax)?;
    Ok(TransferAbi::jump(DECIDE_PRIORITIZED))
}

fn search_desire(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = arg(c, m, 1)?;
    c.edx = m.u32(ACTORS)?;
    c.ecx = offset(c, c.ecx, ACTOR_STRIDE);
    spill(c, m, 4, c.esi)?;
    let actors = m.u32(at(c.edx, 0x44))?;
    c.ecx = add(c, c.ecx, actors);
    c.ecx = m.u32(at(c.ecx, 0x338))?;
    c.eax = logic(c, 0);
    if reference_squad(c, m)? {
        let blocked = m.u8(at(c.edx, 0x69))?;
        low8(&mut c.ecx, blocked);
        test8(c, blocked);
        if blocked == 0 {
            c.eax = 3;
        }
    }
    m.ret(c, 4)
}

fn postsearch_control(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = arg(c, m, 1)?;
    c.ecx = m.u32(ACTORS)?;
    c.edx = m.u32(at(c.ecx, 0x44))?;
    c.eax = offset(c, c.eax, ACTOR_STRIDE);
    m.set_u8(at(c.eax, c.edx.wrapping_add(0x484)), 1)?;
    m.ret(c, 8)
}

/// ECX a prop: pushes its pursuit area onto the ring of discarded ones.
fn discard_pursuit_area(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = m.u32(PROPS)?;
    c.edx = m.u32(NO_PURSUIT)?;
    c.ecx = offset(c, c.ecx, PROP_STRIDE);
    spill(c, m, 4, c.esi)?;
    let props = m.u32(at(c.eax, 0x44))?;
    c.eax = m.u32(at(c.ecx, props.wrapping_add(0x54)))?;
    c.ecx = add(c, c.ecx, props);
    cmp(c, c.eax, c.edx);
    if c.eax != c.edx {
        c.edx = m.u8(at(c.ecx, 0x52))? as i8 as u32;
        m.set_u32(at(c.ecx, c.edx.wrapping_mul(4).wrapping_add(0x3e)), c.eax)?;
        c.eax = logic(c, NONE);
        set_word(m, at(c.ecx, 0x54), 0xffff)?;
        set_word(m, at(c.ecx, 0x56), 0xffff)?;
        c.eax = m.u8(at(c.ecx, 0x52))? as i8 as u32;
        c.eax = inc(c, c.eax);
        // `cdq; idiv 5`; the flags it leaves are overwritten below.
        let dividend = c.eax as i32;
        c.eax = (dividend / 5) as u32;
        c.edx = (dividend % 5) as u32;
        c.eax = m.u8(at(c.ecx, 0x53))? as i8 as u32;
        c.eax = inc(c, c.eax);
        cmp(c, c.eax, 5);
        m.set_u8(at(c.ecx, 0x52), c.edx as u8)?;
        if (c.eax as i32) > 5 {
            c.eax = 5;
        }
        m.set_u8(at(c.ecx, 0x53), c.eax as u8)?;
    }
    low8(&mut c.eax, 1);
    m.ret(c, 0)
}

/// ECX a prop, the area's two words on the stack: AL says whether the prop
/// has discarded it.
fn pursuit_area_discarded(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edx = m.u32(PROPS)?;
    c.ecx = offset(c, c.ecx, PROP_STRIDE);
    spill(c, m, 4, c.ebx)?;
    let props = m.u32(at(c.edx, 0x44))?;
    let first = word(m, at(c.esp, 4))?;
    low16(&mut c.edx, first);
    c.ecx = add(c, c.ecx, props);
    set_word(m, at(c.esp, 4), first)?;
    let second = word(m, at(c.esp, 8))?;
    low16(&mut c.edx, second);
    spill(c, m, 8, c.esi)?;
    let count = m.u8(at(c.ecx, 0x53))? as i8 as u16;
    set_word(m, at(c.esp, 6), second)?;
    low8(&mut c.eax, 0);
    c.edx = logic(c, 0);
    test16(c, count);
    if (count as i16) > 0 {
        spill(c, m, 12, c.edi)?;
        let area = arg(c, m, 1)?;
        loop {
            // EBX is the index until the `pop` restores it.
            let index = c.edx as u16 as i16 as u32;
            let discarded = m.u32(at(c.ecx, index.wrapping_mul(4).wrapping_add(0x3e)))?;
            cmp(c, area, discarded);
            if area == discarded {
                low8(&mut c.eax, 1);
                break;
            }
            c.edx = inc(c, c.edx);
            cmp16(c, c.edx as u16, count);
            if (c.edx as u16 as i16) >= (count as i16) {
                break;
            }
        }
    }
    m.ret(c, 8)
}

fn self_preservation_activate(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = arg(c, m, 1)?;
    c.ecx = offset(c, c.ecx, ACTOR_STRIDE);
    spill(c, m, 4, c.ebx)?;
    spill(c, m, 8, c.esi)?;
    let pool = m.u32(ACTORS)?;
    c.edx = m.u32(at(pool, 0x44))?;
    let busy = m.u8(at(c.edx, c.ecx.wrapping_add(0x225)))?;
    c.edx = add(c, c.edx, c.ecx);
    low8(&mut c.eax, 0);
    logic_flags(c, 0);
    cmp8(c, busy, 0);
    if busy == 0 {
        m.set_u8(at(c.edx, 0x220), 0)?;
        c.eax = arg(c, m, 2)?;
        set_word(m, at(c.edx, 0x84), 4)?;
        m.set_u8(at(c.eax, 0xc), 1)?;
        c.eax = m.u32(at(pool, 0x44))?;
        c.eax = add(c, c.eax, c.ecx);
        set_word(m, at(c.eax, 0x3fe), 3)?;
        c.eax = add(c, c.eax, 0x402);
        clear_firing_positions(c, m)?;
        low8(&mut c.eax, 1);
    }
    m.ret(c, 8)
}

fn surprise_control(c: &mut CpuAbi, m: &mut Guest) -> Step {
    actor_in_eax(c, m)?;
    low8(&mut c.ecx, 1);
    set_modes(m, c.eax, 4, 2)?;
    m.set_u8(at(c.eax, 0x449), 1)?;
    m.set_u8(at(c.eax, 0x44a), 1)?;
    m.ret(c, 0xc)
}

fn surprise_flush_object(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = arg(c, m, 2)?;
    c.eax = m.u32(at(c.eax, 0x10))?;
    c.ecx = m.u32(JOINTS)?;
    c.edx = m.u32(at(c.ecx, 0x44))?;
    c.ecx = arg(c, m, 3)?;
    c.eax = offset(c, c.eax, JOINT_STRIDE);
    c.eax = add(c, c.eax, c.edx);
    c.edx = m.u32(at(c.eax, 0x80))?;
    cmp(c, c.edx, c.ecx);
    if c.edx == c.ecx {
        m.set_u32(at(c.eax, 0x80), NONE)?;
    }
    m.ret(c, 0xc)
}

fn uncover_activate(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = arg(c, m, 1)?;
    c.ecx = offset(c, c.ecx, ACTOR_STRIDE);
    spill(c, m, 4, c.esi)?;
    let actors = records(m, ACTORS)?;
    c.ecx = add(c, c.ecx, actors);
    c.ecx = m.u32(at(c.ecx, 0x338))?;
    c.edx = logic(c, 0);
    low8(&mut c.eax, 0);
    logic_flags(c, 0);
    cmp(c, c.ecx, NONE);
    if c.ecx != NONE {
        let refs = records(m, REFS)?;
        c.ecx = offset(c, c.ecx, REF_STRIDE);
        let age = m.u8(at(c.ecx, refs.wrapping_add(0x27)))?;
        cmp8(c, age, 2);
        if (age as i8) < 2 {
            // ESP is four below the entry's while ESI is pushed.
            c.eax = arg(c, m, 2)?;
            m.set_u8(at(c.eax, 0xc), 0)?;
            m.set_u8(at(c.eax, 0xd), 0)?;
            set_word(m, at(c.eax, 0xe), 0)?;
            low8(&mut c.eax, 1);
        }
    }
    m.ret(c, 8)
}

/// EDX an object: EAX the last of the units it sits in, or none.
fn ultimate_parent(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = logic(c, NONE);
    cmp(c, c.edx, NONE);
    if c.edx != NONE {
        c.ecx = m.u32(OBJECTS)?;
        spill(c, m, 4, c.esi)?;
        let objects = m.u32(at(c.ecx, 0x44))?;
        let mut links = 0..MAX_LINKS;
        loop {
            c.ecx = logic(c, c.edx & 0xffff);
            c.ecx *= 3;
            c.ecx = m.u32(at(objects, c.ecx * 4 + 8))?;
            let kind = m.u8(at(c.ecx, 0xaa))?;
            cmp8(c, kind, 1);
            if kind != 1 {
                break;
            }
            c.eax = c.edx;
            c.edx = m.u32(at(c.ecx, 0x14))?;
            follow(&mut links, at(c.ecx, 0x14))?;
            cmp(c, c.edx, NONE);
            if c.edx == NONE {
                break;
            }
        }
    }
    m.ret(c, 0)
}

/// ECX a vehicle, EDI where to put the seated unit: EAX the player in it.
fn player_occupant(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = logic(c, c.ecx & 0xffff);
    spill(c, m, 4, c.esi)?;
    let pool = m.u32(OBJECTS)?;
    c.edx = m.u32(at(pool, 0x44))?;
    c.eax = logic(c, NONE);
    logic_flags(c, c.edi);
    c.ecx *= 3;
    c.ecx = m.u32(at(c.edx, c.ecx * 4 + 8))?;
    if c.edi != 0 {
        m.set_u32(c.edi, c.eax)?;
    }
    c.edx = m.u32(at(c.ecx, 0x10))?;
    cmp(c, c.edx, c.eax);
    if c.edx == c.eax {
        return m.ret(c, 0);
    }
    let objects = m.u32(at(pool, 0x44))?;
    spill(c, m, 8, c.ebx)?;
    let mut links = 0..MAX_LINKS;
    loop {
        c.ecx = logic(c, c.edx & 0xffff);
        c.ecx *= 3;
        c.ecx = m.u32(at(objects, c.ecx * 4 + 8))?;
        let kind = m.u8(at(c.ecx, 0xaa))?;
        test8(c, kind);
        if kind == 0 {
            let player = m.u32(at(c.ecx, 0x13c))?;
            cmp(c, player, c.eax);
            if player != c.eax {
                logic_flags(c, c.edi);
                c.eax = m.u32(at(c.ecx, 0x13c))?;
                if c.edi != 0 {
                    m.set_u32(c.edi, c.edx)?;
                }
                break;
            }
        }
        c.edx = m.u32(at(c.ecx, 0xc))?;
        follow(&mut links, at(c.ecx, 0xc))?;
        cmp(c, c.edx, c.eax);
        if c.edx == c.eax {
            break;
        }
    }
    m.ret(c, 0)
}

fn vehicle_control(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = arg(c, m, 1)?;
    c.ecx = m.u32(ACTORS)?;
    c.edx = m.u32(at(c.ecx, 0x44))?;
    c.ecx = arg(c, m, 2)?;
    c.eax = offset(c, c.eax, ACTOR_STRIDE);
    c.eax = add(c, c.eax, c.edx);
    let vehicle = m.u32(at(c.eax, 0x26c))?;
    cmp(c, vehicle, NONE);
    let mut stamp = vehicle != NONE;
    if !stamp {
        spill(c, m, 4, c.ebx)?;
        let flags = m.u8(at(c.ecx, 0x22))?;
        c.edx = 4;
        test8(c, 4 & flags);
        if 4 & flags != 0 {
            set_word(m, at(c.eax, 0x420), 4)?;
            c.ecx = add(c, c.ecx, 0x34);
            spill(c, m, 4, c.esi)?;
            set_word(m, at(c.eax, 0x41c), 3)?;
            c.edx = at(c.eax, 0x424);
            copy_point(c, m)?;
            m.set_u8(at(c.eax, 0x44d), 1)?;
            stamp = true;
        } else {
            let level = word(m, at(c.eax, 0x86))?;
            cmp16(c, level, 7);
            if (level as i16) >= 7 {
                set_modes(m, c.eax, 3, 2)?;
                m.set_u8(at(c.eax, 0x488), 1)?;
                stamp = true;
            } else {
                let driving = m.u8(at(c.eax, 0x50c))?;
                low8(&mut c.ecx, driving);
                test8(c, driving);
                m.set_u32(at(c.eax, 0x450), 0x600_0086)?;
                if driving != 0 {
                    set_modes(m, c.eax, 2, 0)?;
                }
            }
        }
    }
    if stamp {
        m.set_u32(at(c.eax, 0x450), 0x600_0086)?;
    }
    m.ret(c, 0xc)
}

fn vehicle_flush_object(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = arg(c, m, 2)?;
    c.eax = m.u32(at(c.ecx, 0x10))?;
    c.edx = m.u32(JOINTS)?;
    c.eax = offset(c, c.eax, JOINT_STRIDE);
    spill(c, m, 4, c.esi)?;
    let joints = m.u32(at(c.edx, 0x44))?;
    c.edx = arg(c, m, 3)?;
    c.eax = add(c, c.eax, joints);
    let held = m.u32(at(c.ecx, 0x1c))?;
    cmp(c, held, c.edx);
    let mut clear = held == c.edx;
    if !clear {
        let member = m.u32(at(c.eax, 0x80))?;
        cmp(c, member, c.edx);
        clear = member == c.edx;
    }
    if clear {
        c.edx = logic(c, NONE);
        m.set_u32(at(c.ecx, 0x1c), c.edx)?;
        m.set_u32(at(c.eax, 0x80), c.edx)?;
    }
    m.ret(c, 0xc)
}

fn pickup_player_next(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edx = arg(c, m, 2)?;
    c.eax = m.u32(NEXT_STAY)?;
    spill(c, m, 4, c.esi)?;
    let target = m.u32(at(c.edx, 0xc))?;
    c.ecx = logic(c, NONE);
    cmp(c, target, c.ecx);
    let mut done = target == c.ecx;
    if !done {
        c.edx = arg(c, m, 1)?;
        let actors = records(m, ACTORS)?;
        c.edx = offset(c, c.edx, ACTOR_STRIDE);
        let current = word(m, at(c.edx, actors.wrapping_add(0x31c)))?;
        cmp16(c, current, c.ecx as u16);
        done = current == c.ecx as u16;
    }
    if done {
        low16(&mut c.eax, word(m, NEXT_DONE)?);
    }
    m.ret(c, 0xc)
}

fn vehicle_pickup_control(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = arg(c, m, 1)?;
    c.ecx = m.u32(ACTORS)?;
    c.edx = m.u32(at(c.ecx, 0x44))?;
    c.eax = offset(c, c.eax, ACTOR_STRIDE);
    let driving = m.u8(at(c.eax, c.edx.wrapping_add(0x50c)))?;
    low8(&mut c.ecx, driving);
    c.eax = add(c, c.eax, c.edx);
    test8(c, driving);
    if driving != 0 {
        set_modes(m, c.eax, 2, 0)?;
    }
    m.ret(c, 8)
}

fn vehicle_fight_desire(c: &mut CpuAbi, m: &mut Guest) -> Step {
    actor_in_ecx(c, m)?;
    c.ecx = m.u32(at(c.ecx, 0x338))?;
    c.eax = logic(c, 0);
    cmp(c, c.ecx, NONE);
    if c.ecx != NONE {
        c.edx = records(m, REFS)?;
        c.ecx = offset(c, c.ecx, REF_STRIDE);
        let state = m.u8(at(c.ecx, c.edx.wrapping_add(0x26)))?;
        cmp8(c, state, 2);
        if (state as i8) >= 2 {
            c.eax = 3;
        }
    }
    m.ret(c, 4)
}

fn vehicle_fight_control(c: &mut CpuAbi, m: &mut Guest) -> Step {
    actor_in_eax(c, m)?;
    low8(&mut c.ecx, 1);
    set_modes(m, c.eax, 3, 2)?;
    m.set_u8(at(c.eax, 0x4ae), 1)?;
    m.set_u8(at(c.eax, 0x488), 1)?;
    m.ret(c, 8)
}

fn flight_wander_control(c: &mut CpuAbi, m: &mut Guest) -> Step {
    actor_in_eax(c, m)?;
    c.edx = m.u32(DEFAULT_AXIS)?;
    c.ecx = 4;
    set_modes(m, c.eax, 4, 4)?;
    c.ecx = m.u32(c.edx)?;
    c.eax = add(c, c.eax, 0x424);
    m.set_u32(c.eax, c.ecx)?;
    c.ecx = m.u32(at(c.edx, 4))?;
    m.set_u32(at(c.eax, 4), c.ecx)?;
    c.edx = m.u32(at(c.edx, 8))?;
    m.set_u32(at(c.eax, 8), c.edx)?;
    m.ret(c, 8)
}

fn vehicle_flip_flush_object(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edx = arg(c, m, 2)?;
    c.eax = m.u32(at(c.edx, 0x10))?;
    c.ecx = m.u32(JOINTS)?;
    c.eax = offset(c, c.eax, JOINT_STRIDE);
    spill(c, m, 4, c.esi)?;
    let joints = m.u32(at(c.ecx, 0x44))?;
    let flags = word(m, at(c.edx, 0x1c))?;
    low16(&mut c.ecx, flags);
    c.eax = add(c, c.eax, joints);
    let flagged = c.ecx as u8 & 1;
    test8(c, flagged);
    // ESI holds the third argument until the `pop`.
    let object = arg(c, m, 3)?;
    let mut clear = false;
    if flagged != 0 {
        let held = m.u32(at(c.edx, 0x20))?;
        cmp(c, held, object);
        clear = held == object;
    }
    if !clear {
        let member = m.u32(at(c.eax, 0x80))?;
        cmp(c, member, object);
        clear = member == object;
    }
    if clear {
        logic_flags(c, NONE);
        c.ecx = logic(c, c.ecx & 0xffff_ffee);
        m.set_u32(at(c.edx, 0x20), NONE)?;
        set_word(m, at(c.edx, 0x1c), c.ecx as u16)?;
        m.set_u32(at(c.eax, 0x80), NONE)?;
    }
    m.ret(c, 0xc)
}

/// Takes mode `MODE` while the actor's reference is in state 1 or 2.
fn engaged_control<const MODE: u16>(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = arg(c, m, 1)?;
    c.eax = m.u32(ACTORS)?;
    c.edx = m.u32(at(c.eax, 0x44))?;
    c.ecx = offset(c, c.ecx, ACTOR_STRIDE);
    c.eax = m.u32(at(c.ecx, c.edx.wrapping_add(0x338)))?;
    c.ecx = add(c, c.ecx, c.edx);
    cmp(c, c.eax, NONE);
    if c.eax != NONE {
        c.edx = m.u32(REFS)?;
        c.eax = offset(c, c.eax, REF_STRIDE);
        let refs = m.u32(at(c.edx, 0x44))?;
        c.eax = add(c, c.eax, refs);
        let state = word(m, at(c.eax, 0x24))?;
        low16(&mut c.eax, state);
        cmp16(c, state, 1);
        if (state as i16) >= 1 {
            cmp16(c, state, 2);
            if (state as i16) <= 2 {
                set_modes(m, c.ecx, MODE, 2)?;
                m.set_u8(at(c.ecx, 0x488), 1)?;
            }
        }
    }
    m.ret(c, 8)
}

fn board_control(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = arg(c, m, 2)?;
    let boarding = m.u8(at(c.ecx, 0x1b))?;
    low8(&mut c.eax, boarding);
    test8(c, boarding);
    if boarding != 0 {
        c.eax = arg(c, m, 1)?;
        c.edx = m.u32(ACTORS)?;
        c.eax = offset(c, c.eax, ACTOR_STRIDE);
        let actors = m.u32(at(c.edx, 0x44))?;
        c.eax = add(c, c.eax, actors);
        c.edx = 4;
        set_modes(m, c.eax, 4, 4)?;
        c.ecx = add(c, c.ecx, 0x1c);
        c.edx = m.u32(c.ecx)?;
        c.eax = add(c, c.eax, 0x424);
        m.set_u32(c.eax, c.edx)?;
        c.edx = m.u32(at(c.ecx, 4))?;
        m.set_u32(at(c.eax, 4), c.edx)?;
        c.ecx = m.u32(at(c.ecx, 8))?;
        m.set_u32(at(c.eax, 8), c.ecx)?;
    }
    m.ret(c, 8)
}

fn grapple_activate(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = arg(c, m, 1)?;
    c.ecx = arg(c, m, 2)?;
    spill(c, m, 4, c.ebx)?;
    spill(c, m, 8, c.ebp)?;
    c.eax = logic(c, c.eax & 0xffff);
    spill(c, m, 12, c.esi)?;
    c.eax = imul(c, c.eax, ACTOR_STRIDE);
    let pool = m.u32(ACTORS)?;
    c.edx = m.u32(at(pool, 0x44))?;
    m.set_u8(at(c.ecx, 0xc), 0)?;
    m.set_u8(at(c.ecx, 0x18), 0)?;
    spill(c, m, 16, c.edi)?;
    let time = m.u32(GAME_TIME)?;
    // EBP and EDI hold the tick until the pops restore them.
    let tick = m.u32(at(time, 8))?;
    m.set_u32(at(c.ecx, 0x10), tick)?;
    let tick = m.u32(at(time, 8))?;
    m.set_u32(at(c.ecx, 0x14), tick)?;
    c.edx = add(c, c.edx, c.eax);
    c.edx = m.u32(at(c.edx, 0x338))?;
    m.set_u32(at(c.ecx, 0x1c), c.edx)?;
    c.ecx = m.u32(at(pool, 0x44))?;
    c.eax = add(c, c.eax, c.ecx);
    m.set_u8(at(c.eax, 0x50c), 0)?;
    c.ecx = logic(c, NONE);
    set_word(m, at(c.eax, 0x5b4), 0)?;
    set_word(m, at(c.eax, 0x5b6), 0)?;
    m.set_u32(at(c.eax, 0x5ac), c.ecx)?;
    set_word(m, at(c.eax, 0x5b0), c.ecx as u16)?;
    set_word(m, at(c.eax, 0x4ac), 0)?;
    set_word(m, at(c.eax, 0x504), 0)?;
    low8(&mut c.eax, 1);
    m.ret(c, 8)
}

fn deploy_turret_desire(c: &mut CpuAbi, m: &mut Guest) -> Step {
    actor_in_ecx(c, m)?;
    let carrying = m.u8(at(c.ecx, 0x22a))?;
    low8(&mut c.edx, carrying);
    c.eax = logic(c, 0);
    test8(c, carrying);
    if carrying != 0 {
        let busy = m.u8(at(c.ecx, 0x223))?;
        low8(&mut c.edx, busy);
        test8(c, busy);
        if busy == 0 {
            let target = m.u32(at(c.ecx, 0x338))?;
            cmp(c, target, NONE);
            if target != NONE {
                c.eax = 3;
            }
        }
    }
    m.ret(c, 4)
}

fn deploy_turret_activate(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = arg(c, m, 1)?;
    c.edx = records(m, ACTORS)?;
    c.ecx = arg(c, m, 2)?;
    c.eax = offset(c, c.eax, ACTOR_STRIDE);
    c.eax = add(c, c.eax, c.edx);
    c.edx = logic(c, 0);
    m.set_u8(at(c.eax, 0x50c), 0)?;
    m.set_u32(at(c.eax, 0x5ac), NONE)?;
    set_word(m, at(c.eax, 0x5b0), 0xffff)?;
    set_word(m, at(c.eax, 0x5b4), 0)?;
    set_word(m, at(c.eax, 0x5b6), 0)?;
    set_word(m, at(c.eax, 0x4ac), 0)?;
    set_word(m, at(c.eax, 0x504), 0)?;
    m.set_u8(at(c.ecx, 0xc), 0)?;
    m.set_u32(at(c.ecx, 0x10), NONE)?;
    set_word(m, at(c.ecx, 0x38), 0)?;
    m.set_u8(at(c.ecx, 0x20), 0)?;
    low8(&mut c.eax, 1);
    m.ret(c, 8)
}

fn deploy_turret_control(c: &mut CpuAbi, m: &mut Guest) -> Step {
    actor_in_eax(c, m)?;
    let kind = word(m, at(c.eax, 0x504))?;
    cmp16(c, kind, 2);
    if kind == 2 {
        c.ecx = arg(c, m, 2)?;
        let aiming = m.u8(at(c.ecx, 0x20))?;
        low8(&mut c.edx, aiming);
        test8(c, aiming);
        if aiming != 0 {
            c.edx = 4;
            set_modes(m, c.eax, 4, 4)?;
            c.ecx = add(c, c.ecx, 0x14);
            spill(c, m, 4, c.esi)?;
            c.edx = at(c.eax, 0x424);
            copy_point(c, m)?;
            m.set_u8(at(c.eax, 0x44d), 1)?;
        }
    }
    m.ret(c, 8)
}

fn stalk_desire(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = arg(c, m, 1)?;
    c.edx = records(m, ACTORS)?;
    c.ecx = offset(c, c.ecx, ACTOR_STRIDE);
    spill(c, m, 4, c.ebx)?;
    let stalking = m.u8(at(c.ecx, c.edx.wrapping_add(0x223)))?;
    c.eax = logic(c, 0);
    test8(c, stalking);
    if stalking != 0 {
        c.eax = 3;
    }
    m.ret(c, 4)
}

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    METHODS.iter().map(|m| m.entry)
}

/// The functions the two tail jumps reach.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    [CHOOSE_PATROL_AREA, DECIDE_PRIORITIZED].into_iter()
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|root| root.feature == FEATURE) {
        let entry = root.entry;
        let index = METHODS
            .binary_search_by_key(&entry, |m| m.entry)
            .map_err(|_| anyhow::anyhow!("unknown behaviour method at {entry:#x}"))?;
        let method = &METHODS[index];
        ensure!(
            dispatch.override_name(entry).is_none(),
            "duplicate behaviour method at {entry:#x}"
        );
        ensure!(
            fnv1a(x.bytes_at(entry, method.len)?) == method.hash,
            "unexpected behaviour method at {entry:#x}"
        );
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            (method.run)(cpu, &mut ctx.memory())
        });
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
