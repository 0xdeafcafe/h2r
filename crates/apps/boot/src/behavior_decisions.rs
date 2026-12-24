//! AI behaviour callbacks that test the actor's state and hand the work to
//! retained retail callees. Each runs from its entry, or a return to it, up to
//! the next call, leaving retail's registers, flags and stack.
//! See docs/recompiler/emit/lift-pruning.md.

use std::ops::Range;

use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, logic_flags, sub_flags};
use runtime::guest::{Access, FaultReason};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

use crate::callback_abi::{fnv64, pop, push};

pub(crate) const FEATURE: &str = "host:behavior_decision";
pub(crate) const NAME: &str = "Behaviour decision";

// Globals, each a pointer to a pool whose records are at `+0x44`.
const ACTORS: u32 = 0x4f_55f0;
const OBJECTS: u32 = 0x4e_0300;
const SQUADS: u32 = 0x50_2414;
const REFS: u32 = 0x50_2418;
const PROPS: u32 = 0x50_241c;
const CLUMPS: u32 = 0x50_2420;
const EFFECTS: u32 = 0x4e_8c24;
// Other globals.
/// The two answer words of the "next behaviour" slots.
const NEXT_DONE: u32 = 0x46_fbe4;
const NEXT_STAY: u32 = 0x46_fbe8;
/// The handle naming no firing position.
const NO_POSITION: u32 = 0x47_0fa0;
/// The tag instances, sixteen bytes each with the data at `+8`.
const TAGS: u32 = 0x4e_3b44;

const ACTOR_STRIDE: u32 = 0x888;
const REF_STRIDE: u32 = 0x3c;
const SQUAD_STRIDE: u32 = 0x124;
const NONE: u32 = u32::MAX;
/// Handles carry 16-bit indices, so a longer walk has repeated a record.
const MAX_LINKS: u32 = 0x1_0000;

// Callees named more than once.
const ACTOR_QUERY: u32 = 0x26_f0c0;
const UNIT_REQUEST: u32 = 0x20_ba60;
const ACTOR_SPEAK: u32 = 0x1f_b7e0;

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

/// Every callee with the bytes of arguments it pops.
#[rustfmt::skip]
const CALLEES: &[(u32, u32)] = &[
    (0x0b_8d30, 12), (0x0b_fe60, 4), (0x0e_4050, 0), (0x0e_68c0, 4),
    (0x0e_6900, 0), (0x15_e020, 8), (0x1a_6fe0, 0), (0x1b_6010, 0),
    (0x1b_69e0, 8), (0x1b_8eb0, 8), (0x1b_c5d0, 8), (0x1b_f3f0, 4),
    (0x1c_8180, 0),
    (0x1c_aae0, 0), (0x1c_ab80, 0), (0x1e_1f20, 0), (0x1e_4650, 0),
    (0x1e_4e50, 0), (0x1e_5280, 4), (0x1f_4280, 4), (0x1f_4460, 16),
    (0x1f_4810, 16), (0x1f_8660, 0), (0x1f_86a0, 0), (ACTOR_SPEAK, 8),
    (UNIT_REQUEST, 24), (0x25_d700, 0), (0x25_da00, 0), (0x26_05d0, 16),
    (0x26_1280, 20), (0x26_26b0, 24), (0x26_5c30, 8), (0x26_ba60, 8),
    (0x26_c180, 0), (0x26_def0, 0), (0x26_e940, 0), (0x26_eae0, 8),
    (0x26_ecc0, 4), (0x26_ed40, 4), (ACTOR_QUERY, 0), (0x27_2a00, 0),
];

#[rustfmt::skip]
static METHODS: &[Method] = &[
    method(0x1a_9400, 161, 0xb3c7_d042_f2ae_942a, &[0x1a_9441, 0x1a_947b, 0x1a_948f, 0x1a_9496], cover_fire_perform),
    method(0x1a_94b0, 137, 0x23fb_64c2_feaf_0975, &[0x1a_94db], combat_movement),
    method(0x1a_9bc0, 135, 0x8fec_d340_0c0f_ea6c, &[0x1a_9c3c], clump_fighting_next),
    method(0x1a_c270, 137, 0x3844_5cbb_1bda_0ebb, &[0x1a_c2d5, 0x1a_c2f0], grenade_cover_activate),
    method(0x1a_d400, 151, 0x01e9_48aa_85bc_f7b3, &[0x1a_d476, 0x1a_d491], ambush_taunt),
    method(0x1a_ddd0, 159, 0xab89_13f2_bf12_bf3b, &[0x1a_de4e], ambushing_allies),
    method(0x1a_f0a0, 184, 0x60ab_22a6_949c_0cb4, &[0x1a_f133], guard_next),
    method(0x1a_f530, 144, 0x79bb_ab05_fd86_5389, &[0x1a_f53f, 0x1a_f563, 0x1a_f572], vehicle_seat_points),
    method(0x1a_fe50, 184, 0xb450_1f61_69e6_2921, &[0x1a_feff], flee_position_activate),
    method(0x1b_44d0, 133, 0x5e9c_0164_fa30_038f, &[0x1b_44fa], squad_presence_desire),
    method(0x1b_4e70, 156, 0xc188_9ed7_88c2_3762, &[0x1b_4eed], searching_allies),
    method(0x1b_5700, 132, 0xac93_461a_d751_88f8, &[0x1b_576c], search_start),
    method(0x1b_5f30, 176, 0x71ac_a359_6797_ec4a, &[0x1b_5f6f, 0x1b_5fb3, 0x1b_5fce, 0x1b_5fd5], search_fire),
    method(0x1b_6930, 174, 0x4e45_cdce_3c47_ac29, &[0x1b_699e, 0x1b_69b6, 0x1b_69ce], evasion_activate),
    method(0x1b_6c90, 171, 0x487a_ec05_6d24_f230, &[0x1b_6d1a], evasion_next),
    method(0x1b_6e50, 155, 0x1a40_b283_f417_263c, &[0x1b_6e63, 0x1b_6ea6, 0x1b_6eb8], running_child_mode),
    method(0x1b_82d0, 139, 0x6521_ef1c_388b_ba0c, &[0x1b_8331, 0x1b_8345], reachable_control),
    method(0x1b_83b0, 170, 0x1864_5610_d844_a670, &[0x1b_8439], vehicle_allies),
    method(0x1b_84a0, 146, 0x9263_1a98_1ce4_169d, &[0x1b_851e], board_desire),
    method(0x1b_bc00, 183, 0x7a0c_24ca_58b8_3886, &[0x1b_bc32, 0x1b_bcb4], dismount_effect),
    method(0x1b_c4f0, 142, 0x7288_c1a4_1ee5_5e1c, &[0x1b_c550, 0x1b_c565, 0x1b_c570], vehicle_team_activate),
    method(0x1b_c980, 157, 0xc988_9207_3572_5cf6, &[0x1b_c9d1, 0x1b_c9ed, 0x1b_ca02], vehicle_target_control),
    method(0x1b_cee0, 165, 0x972a_29fd_ed37_b23b, &[0x1b_cf34], flight_stop),
    method(0x1b_e370, 149, 0x6ed0_cfb4_cd17_a63d, &[0x1b_e39f], obstacle_aim),
    method(0x1b_e840, 172, 0x4c38_0d14_bfc4_2a9f, &[0x1b_e8ad, 0x1b_e8ce], leap_control),
    method(0x1b_ead0, 148, 0xf80b_afa7_35db_0874, &[0x1b_eaf7, 0x1b_eb14, 0x1b_eb29, 0x1b_eb32, 0x1b_eb42], coordinated_target_scan),
    method(0x1b_f4e0, 169, 0xfc75_473e_6f01_629d, &[0x1b_f51b, 0x1b_f570, 0x1b_f577], coverfriend_activate),
    method(0x1b_f7f0, 158, 0x20c1_0c93_67c8_e041, &[0x1b_f86c], seat_scan),
    method(0x1c_0290, 100, 0xc2a5_7b75_6eee_1944, &[0x1c_02cc, 0x1c_02e3], turret_animation_check),
];

// The stack and operands.

/// The word at `ESP + offset`.
fn local(c: &CpuAbi, m: &Guest, offset: u32) -> Result<u32, GuestFault> {
    m.u32(c.esp.wrapping_add(offset))
}

fn set_local(c: &CpuAbi, m: &mut Guest, offset: u32, value: u32) -> Result<(), GuestFault> {
    m.set_u32(c.esp.wrapping_add(offset), value)
}

/// Pushes `words` in order, then calls `target`.
fn call(c: &mut CpuAbi, m: &mut Guest, words: &[u32], target: u32, resume: u32) -> Step {
    for &word in words {
        push(c, m, word)?;
    }
    m.call(c, target, resume)
}

/// The records of the pool `global` points at.
fn records(m: &Guest, global: u32) -> Result<u32, GuestFault> {
    let pool = m.u32(global)?;
    m.u32(pool.wrapping_add(0x44))
}

fn at(base: u32, offset: u32) -> u32 {
    base.wrapping_add(offset)
}

/// `[table + index * scale + offset]`.
fn element(table: u32, index: u32, scale: u32, offset: u32) -> u32 {
    at(at(table, index.wrapping_mul(scale)), offset)
}

fn word(m: &Guest, address: u32) -> Result<u16, GuestFault> {
    m.read(address).map(u16::from_le_bytes)
}

fn set_word(m: &mut Guest, address: u32, value: u16) -> Result<(), GuestFault> {
    m.write(address, value.to_le_bytes())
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

/// Spends one of `links` at `at`. A walk retail never leaves, around records
/// that call nothing, runs out and faults instead of hanging the host.
fn follow(links: &mut Range<u32>, at: u32) -> Result<(), GuestFault> {
    links.next().map(drop).ok_or(GuestFault {
        addr: at,
        len: 4,
        access: Access::Read,
        reason: FaultReason::InvalidOperation,
    })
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

/// Runs an `inc` or `dec`, which keeps CF.
fn keeping_carry(c: &mut CpuAbi, op: impl FnOnce(&mut CpuAbi) -> u32) -> u32 {
    let carry = c.eflags & 1;
    let defined = c.eflags_defined & 1;
    let result = op(c);
    c.eflags = c.eflags & !1 | carry;
    c.eflags_defined = c.eflags_defined & !1 | defined;
    result
}

fn inc(c: &mut CpuAbi, value: u32) -> u32 {
    keeping_carry(c, |c| add(c, value, 1))
}

fn dec(c: &mut CpuAbi, value: u32) -> u32 {
    keeping_carry(c, |c| sub(c, value, 1))
}

/// `shl value, count` for counts from 2 to 31.
fn shl(c: &mut CpuAbi, value: u32, count: u32) -> u32 {
    let result = logic(c, value << count);
    c.eflags |= value >> (32 - count) & 1;
    c.eflags_defined &= !0x800;
    result
}

/// `imul` by a record stride that cannot overflow: CF and OF clear, the other
/// status flags undefined.
fn imul(c: &mut CpuAbi, value: u32, stride: u32) -> u32 {
    c.eflags &= !0x8d5;
    c.eflags_defined = c.eflags_defined & !0x8d5 | 0x801;
    value.wrapping_mul(stride)
}

/// `and reg, 0xffff; imul reg, stride`.
fn offset(c: &mut CpuAbi, handle: u32, stride: u32) -> u32 {
    let index = logic(c, handle & 0xffff);
    imul(c, index, stride)
}

/// `rep stosd`.
fn fill(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    let step: u32 = if c.eflags & 0x400 == 0 {
        4
    } else {
        4u32.wrapping_neg()
    };
    while c.ecx != 0 {
        m.set_u32(c.edi, c.eax)?;
        c.edi = c.edi.wrapping_add(step);
        c.ecx -= 1;
    }
    Ok(())
}

// Combat.

/// `0x1a9400`: lays a fire order at the actor's target.
fn cover_fire_perform(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1a_9441 => {
            c.esi = c.eax;
            c.eax = logic(c, 0);
            c.edx = at(c.esp, 0x14);
            push(c, m, c.edx)?;
            c.ecx = 0x1d6;
            c.edi = at(c.esp, 0x1c);
            fill(c, m)?;
            push(c, m, c.esi)?;
            c.eax = at(c.esp, 0x18);
            push(c, m, c.eax)?;
            push(c, m, 0)?;
            push(c, m, c.ebx)?;
            c.eax = at(c.esp, 0x2c);
            set_word(m, at(c.esp, 0x2c), 6)?;
            m.set_u8(at(c.esp, 0x40), 1)?;
            m.set_u8(at(c.esp, 0x85), 1)?;
            return m.call(c, 0x26_1280, 0x1a_947b);
        }
        0x1a_947b => {
            c.ecx = local(c, m, 0x14)?;
            c.edx = local(c, m, 0x10)?;
            let words = [1, c.ecx, c.esi, c.edx, c.eax, c.ebx];
            return call(c, m, &words, 0x26_26b0, 0x1a_948f);
        }
        0x1a_948f => {
            c.edx = c.esi;
            return m.call(c, 0x1c_ab80, 0x1a_9496);
        }
        0x1a_9496 => {}
        _ => {
            push(c, m, c.ebp)?;
            c.ebp = c.esp;
            c.esp = logic(c, c.esp & !7);
            c.esp = sub(c, c.esp, 0x764);
            c.ecx = m.u32(ACTORS)?;
            c.edx = m.u32(at(c.ecx, 0x44))?;
            push(c, m, c.ebx)?;
            c.ebx = m.u32(at(c.ebp, 8))?;
            c.eax = c.ebx;
            c.eax = offset(c, c.eax, ACTOR_STRIDE);
            low8(&mut c.ecx, m.u8(at(at(c.eax, c.edx), 0x40))?);
            c.eax = add(c, c.eax, c.edx);
            test8(c, c.ecx as u8);
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            if c.ecx as u8 != 0 {
                let ready = word(m, at(c.eax, 0x358))?;
                cmp16(c, ready, 0);
                if ready != 0 {
                    return m.call(c, 0x1c_aae0, 0x1a_9441);
                }
            }
        }
    }
    framed_return(c, m)
}

/// The shared tail of the two callbacks with an aligned frame.
fn framed_return(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    low8(&mut c.eax, 1);
    c.ebx = pop(c, m)?;
    c.esp = c.ebp;
    c.ebp = pop(c, m)?;
    m.ret(c, 8)
}

/// `0x1a94b0`: the movement modes for the current fight.
fn combat_movement(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x1a_94db {
        logic(c, c.eax);
        if c.eax != 0 {
            let kind = word(m, c.eax)?;
            cmp16(c, kind, 6);
            if kind as i16 >= 6 {
                m.set_u8(at(c.esi, 0x488), 1)?;
                set_word(m, at(c.esi, 0x41c), 4)?;
                set_word(m, at(c.esi, 0x420), 2)?;
                c.esi = pop(c, m)?;
                return m.ret(c, 8);
            }
        }
    } else {
        c.eax = m.u32(ACTORS)?;
        c.ecx = m.u32(at(c.eax, 0x44))?;
        push(c, m, c.esi)?;
        c.esi = local(c, m, 8)?;
        c.esi = offset(c, c.esi, ACTOR_STRIDE);
        c.esi = add(c, c.esi, c.ecx);
        c.ecx = m.u32(at(c.esi, 0x338))?;
        cmp(c, c.ecx, NONE);
        if c.ecx != NONE {
            return m.call(c, 0x25_d700, 0x1a_94db);
        }
    }
    let ready = word(m, at(c.esi, 0x358))?;
    cmp16(c, ready, 0);
    if ready as i16 > 0 {
        set_word(m, at(c.esi, 0x41c), 2)?;
        set_word(m, at(c.esi, 0x420), 5)?;
    } else {
        c.eax = 2;
        set_word(m, at(c.esi, 0x41c), 2)?;
        set_word(m, at(c.esi, 0x420), 2)?;
    }
    c.esi = pop(c, m)?;
    m.ret(c, 8)
}

/// `0x1a9bc0`: done when the clump holds another actor of the same type.
fn clump_fighting_next(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc != 0x1a_9c3c {
        c.eax = m.u32(ACTORS)?;
        push(c, m, c.edi)?;
        c.edi = m.u32(at(c.eax, 0x44))?;
        c.eax = local(c, m, 8)?;
        c.edx = c.eax;
        c.edx = offset(c, c.edx, ACTOR_STRIDE);
        c.ecx = m.u32(at(at(c.edx, c.edi), 0x7c))?;
        c.edx = add(c, c.edx, c.edi);
        cmp(c, c.ecx, NONE);
        if c.ecx != NONE {
            push(c, m, c.esi)?;
            c.esi = records(m, CLUMPS)?;
            c.ecx = logic(c, c.ecx & 0xffff);
            c.ecx = c.ecx.wrapping_mul(5);
            c.ecx = shl(c, c.ecx, 4);
            c.esi = m.u32(at(at(c.ecx, c.esi), 0x18))?;
            let mut links = 0..MAX_LINKS;
            loop {
                cmp(c, c.esi, NONE);
                if c.esi == NONE {
                    low8(&mut c.edx, 1);
                    return m.call(c, 0x1e_4650, 0x1a_9c3c);
                }
                follow(&mut links, c.esi)?;
                c.ecx = c.esi;
                c.ecx = offset(c, c.ecx, ACTOR_STRIDE);
                c.esi = m.u32(at(at(c.ecx, c.edi), 0x80))?;
                c.ecx = add(c, c.ecx, c.edi);
                cmp(c, c.ecx, c.edx);
                if c.ecx == c.edx {
                    continue;
                }
                let low = word(m, at(c.ecx, 4))?;
                low16(&mut c.ecx, low);
                let kind = word(m, at(c.edx, 4))?;
                cmp16(c, c.ecx as u16, kind);
                if c.ecx as u16 == kind {
                    low16(&mut c.eax, word(m, NEXT_DONE)?);
                    c.esi = pop(c, m)?;
                    c.edi = pop(c, m)?;
                    return m.ret(c, 8);
                }
            }
        }
    } else {
        c.esi = pop(c, m)?;
    }
    low16(&mut c.eax, word(m, NEXT_DONE)?);
    c.edi = pop(c, m)?;
    m.ret(c, 8)
}

/// `0x1ac270`: queues the grenade request from a zeroed eight-word block.
fn grenade_cover_activate(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1a_c2d5 => {
            low8(&mut c.eax, m.u8(at(c.esi, 0x3c))?);
            test8(c, c.eax as u8);
            if c.eax as u8 == 0 {
                c.eax = m.u32(at(c.esi, 0x3f4))?;
                c.edi = logic(c, NONE);
                cmp(c, c.eax, c.edi);
                if c.eax != c.edi {
                    c.eax = c.ebx;
                    return m.call(c, 0x26_def0, 0x1a_c2f0);
                }
            }
        }
        0x1a_c2f0 => {}
        _ => {
            c.eax = local(c, m, 8)?;
            low8(&mut c.ecx, m.u8(at(c.eax, 0x39))?);
            c.esp = sub(c, c.esp, 0x20);
            test8(c, c.ecx as u8);
            if c.ecx as u8 != 0 {
                return grenade_return(c, m);
            }
            c.ecx = m.u32(ACTORS)?;
            c.edx = m.u32(at(c.ecx, 0x44))?;
            push(c, m, c.ebx)?;
            c.ebx = local(c, m, 0x28)?;
            push(c, m, c.esi)?;
            c.esi = c.ebx;
            c.esi = offset(c, c.esi, ACTOR_STRIDE);
            c.eax = m.u32(at(at(c.esi, c.edx), 0x18))?;
            c.esi = add(c, c.esi, c.edx);
            c.edx = logic(c, 0);
            for slot in [8, 0xc, 0x10, 0x14, 0x18, 0x1c] {
                set_local(c, m, slot, 0)?;
            }
            push(c, m, c.edi)?;
            set_local(c, m, 0x24, 0)?;
            c.edi = at(c.esp, 0xc);
            set_local(c, m, 0x28, 0)?;
            set_local(c, m, 0xc, 0x27)?;
            return m.call(c, 0x0e_6900, 0x1a_c2d5);
        }
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    grenade_return(c, m)
}

fn grenade_return(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esp = add(c, c.esp, 0x20);
    m.ret(c, 8)
}

/// `0x1ad400`: stamps the time, taunts and drops the current prop.
fn ambush_taunt(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1a_d476 => return taunt_after(c, m),
        0x1a_d491 => {}
        _ => {
            c.eax = m.u32(ACTORS)?;
            c.ecx = m.u32(0x51_0c54)?;
            c.edx = m.u32(at(c.ecx, 8))?;
            push(c, m, c.ebx)?;
            c.ebx = local(c, m, 8)?;
            push(c, m, c.esi)?;
            c.esi = c.ebx;
            c.esi = offset(c, c.esi, ACTOR_STRIDE);
            push(c, m, c.edi)?;
            c.edi = m.u32(at(c.eax, 0x44))?;
            c.ecx = m.u32(at(at(c.esi, c.edi), 0x18))?;
            c.esi = add(c, c.esi, c.edi);
            m.set_u32(at(c.esi, 0x20c), c.edx)?;
            c.edx = records(m, OBJECTS)?;
            c.eax = c.ecx;
            c.eax = logic(c, c.eax & 0xffff);
            c.eax = c.eax.wrapping_mul(3);
            c.eax = m.u32(element(c.edx, c.eax, 4, 8))?;
            c.edx = sx(word(m, at(c.eax, 0x346))?);
            let low = word(m, at(at(c.edx, c.eax), 0x36))?;
            low16(&mut c.eax, low);
            c.edx = local(c, m, 0x14)?;
            let quiet = m.u8(at(c.edx, 0x39))?;
            cmp8(c, quiet, 0);
            if quiet == 0 {
                let kind = c.eax as u16;
                cmp16(c, kind, 6);
                if kind != 6 {
                    cmp16(c, kind, 7);
                }
                if kind == 6 || kind == 7 {
                    push(c, m, c.ecx)?;
                    c.ecx = 0x27;
                    return m.call(c, 0x0e_68c0, 0x1a_d476);
                }
                return taunt_after(c, m);
            }
        }
    }
    taunt_return(c, m)
}

fn taunt_after(c: &mut CpuAbi, m: &mut Guest) -> Step {
    low8(&mut c.eax, m.u8(at(c.esi, 0x3c))?);
    test8(c, c.eax as u8);
    if c.eax as u8 == 0 {
        c.eax = m.u32(at(c.esi, 0x3f4))?;
        c.edi = logic(c, NONE);
        cmp(c, c.eax, c.edi);
        if c.eax != c.edi {
            c.eax = c.ebx;
            return m.call(c, 0x26_def0, 0x1a_d491);
        }
    }
    taunt_return(c, m)
}

fn taunt_return(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 8)
}

// Clump walks.

/// Where one of the three ally counters keeps its loop.
struct Walk {
    resume: u32,
    /// Stack offset of the prop argument inside the loop.
    prop: u32,
    /// Stack offset of the count inside the loop.
    count: u32,
    /// The function saved ECX on entry, and counts in that slot.
    saves_ecx: bool,
}

/// Visits the clump's other actors from EBX, one call each.
fn walk_allies(c: &mut CpuAbi, m: &mut Guest, walk: &Walk) -> Step {
    let mut links = 0..MAX_LINKS;
    loop {
        cmp(c, c.ebx, NONE);
        if c.ebx == NONE {
            low16(&mut c.eax, word(m, at(c.esp, walk.count))?);
            c.ebx = pop(c, m)?;
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            return allies_return(c, m, walk.saves_ecx);
        }
        follow(&mut links, c.ebx)?;
        c.edi = m.u32(at(c.ebp, 0x44))?;
        c.eax = c.ebx;
        c.eax = offset(c, c.eax, ACTOR_STRIDE);
        c.eax = add(c, c.eax, c.edi);
        cmp(c, c.esi, c.eax);
        c.ecx = c.ebx;
        c.ebx = m.u32(at(c.eax, 0x80))?;
        if c.esi != c.eax {
            c.eax = local(c, m, walk.prop)?;
            push(c, m, 0x3f80_0000)?;
            push(c, m, c.ecx)?;
            c.edi = 3;
            return m.call(c, 0x26_eae0, walk.resume);
        }
    }
}

fn count_ally(c: &mut CpuAbi, m: &mut Guest, walk: &Walk) -> Step {
    test8(c, c.eax as u8);
    if c.eax as u8 != 0 {
        let slot = at(c.esp, walk.count);
        let count = m.u32(slot)?;
        let count = inc(c, count);
        m.set_u32(slot, count)?;
    }
    walk_allies(c, m, walk)
}

fn allies_return(c: &mut CpuAbi, m: &mut Guest, saves_ecx: bool) -> Step {
    c.ebp = pop(c, m)?;
    if saves_ecx {
        c.ecx = pop(c, m)?;
    }
    m.ret(c, 16)
}

/// Leaves a walk that found no clump, returning zero.
fn no_allies(c: &mut CpuAbi, m: &mut Guest, saves_ecx: bool) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    low16(&mut c.eax, c.ecx as u16);
    allies_return(c, m, saves_ecx)
}

/// `0x1addd0`.
fn ambushing_allies(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    const WALK: Walk = Walk {
        resume: 0x1a_de4e,
        prop: 0x1c,
        count: 0x10,
        saves_ecx: true,
    };
    if pc == WALK.resume {
        return count_ally(c, m, &WALK);
    }
    push(c, m, c.ecx)?;
    push(c, m, c.ebp)?;
    c.ebp = m.u32(ACTORS)?;
    push(c, m, c.esi)?;
    c.esi = local(c, m, 0x10)?;
    c.esi = offset(c, c.esi, ACTOR_STRIDE);
    push(c, m, c.edi)?;
    c.edi = m.u32(at(c.ebp, 0x44))?;
    c.eax = m.u32(at(at(c.esi, c.edi), 0x7c))?;
    c.esi = add(c, c.esi, c.edi);
    c.ecx = logic(c, 0);
    cmp(c, c.eax, NONE);
    set_local(c, m, 0xc, 0)?;
    if c.eax == NONE {
        return no_allies(c, m, true);
    }
    c.ecx = m.u32(CLUMPS)?;
    c.edx = m.u32(at(c.ecx, 0x44))?;
    c.eax = logic(c, c.eax & 0xffff);
    c.eax = c.eax.wrapping_mul(5);
    c.eax = shl(c, c.eax, 4);
    push(c, m, c.ebx)?;
    c.ebx = m.u32(at(at(c.eax, c.edx), 0x18))?;
    walk_allies(c, m, &WALK)
}

/// `0x1b4e70`.
fn searching_allies(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    const WALK: Walk = Walk {
        resume: 0x1b_4eed,
        prop: 0x18,
        count: 0x14,
        saves_ecx: false,
    };
    if pc == WALK.resume {
        return count_ally(c, m, &WALK);
    }
    push(c, m, c.ebp)?;
    c.ebp = m.u32(ACTORS)?;
    push(c, m, c.esi)?;
    c.esi = local(c, m, 0xc)?;
    c.esi = offset(c, c.esi, ACTOR_STRIDE);
    push(c, m, c.edi)?;
    c.edi = m.u32(at(c.ebp, 0x44))?;
    c.eax = m.u32(at(at(c.esi, c.edi), 0x7c))?;
    c.esi = add(c, c.esi, c.edi);
    c.ecx = logic(c, 0);
    cmp(c, c.eax, NONE);
    set_local(c, m, 0x10, 0)?;
    if c.eax == NONE {
        return no_allies(c, m, false);
    }
    c.ecx = m.u32(CLUMPS)?;
    c.edx = m.u32(at(c.ecx, 0x44))?;
    c.eax = logic(c, c.eax & 0xffff);
    c.eax = c.eax.wrapping_mul(5);
    c.eax = shl(c, c.eax, 4);
    push(c, m, c.ebx)?;
    c.ebx = m.u32(at(at(c.eax, c.edx), 0x18))?;
    walk_allies(c, m, &WALK)
}

/// `0x1b83b0`: also copies the vehicle from the desire state.
fn vehicle_allies(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    const WALK: Walk = Walk {
        resume: 0x1b_8439,
        prop: 0x1c,
        count: 0x10,
        saves_ecx: true,
    };
    if pc == WALK.resume {
        return count_ally(c, m, &WALK);
    }
    push(c, m, c.ecx)?;
    c.eax = local(c, m, 0x10)?;
    c.edx = m.u32(at(c.eax, 0x1c))?;
    c.eax = local(c, m, 0x14)?;
    push(c, m, c.ebp)?;
    c.ebp = m.u32(ACTORS)?;
    push(c, m, c.esi)?;
    c.esi = local(c, m, 0x10)?;
    c.esi = offset(c, c.esi, ACTOR_STRIDE);
    push(c, m, c.edi)?;
    let actors = m.u32(at(c.ebp, 0x44))?;
    c.esi = add(c, c.esi, actors);
    m.set_u32(at(c.eax, 4), c.edx)?;
    c.eax = m.u32(at(c.esi, 0x7c))?;
    c.ecx = logic(c, 0);
    cmp(c, c.eax, NONE);
    set_local(c, m, 0xc, 0)?;
    if c.eax == NONE {
        return no_allies(c, m, true);
    }
    c.edx = m.u32(CLUMPS)?;
    c.eax = logic(c, c.eax & 0xffff);
    c.ecx = c.eax.wrapping_mul(5);
    c.eax = m.u32(at(c.edx, 0x44))?;
    c.ecx = shl(c, c.ecx, 4);
    push(c, m, c.ebx)?;
    c.ebx = m.u32(at(at(c.ecx, c.eax), 0x18))?;
    walk_allies(c, m, &WALK)
}

// Guarding, fleeing and searching.

/// `0x1af0a0`: ends the guard unless the squad still holds it.
fn guard_next(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x1a_f133 {
        test8(c, c.eax as u8);
        if c.eax as u8 != 0 {
            low8(&mut c.eax, m.u8(at(c.esi, 0x13))?);
            test8(c, c.eax as u8);
            if c.eax as u8 == 0 {
                return guard_stays(c, m);
            }
        }
        return guard_done(c, m);
    }
    c.ecx = local(c, m, 4)?;
    c.eax = m.u32(ACTORS)?;
    c.edx = c.ecx;
    c.edx = offset(c, c.edx, ACTOR_STRIDE);
    push(c, m, c.ebx)?;
    c.ebx = m.u32(NEXT_DONE)?;
    push(c, m, c.edi)?;
    c.edi = m.u32(at(c.eax, 0x44))?;
    c.eax = m.u32(at(at(c.edx, c.edi), 0x338))?;
    c.edx = add(c, c.edx, c.edi);
    cmp(c, c.eax, NONE);
    if c.eax == NONE {
        c.edi = pop(c, m)?;
        low16(&mut c.eax, c.ebx as u16);
        c.ebx = pop(c, m)?;
        return m.ret(c, 12);
    }
    c.eax = offset(c, c.eax, REF_STRIDE);
    push(c, m, c.esi)?;
    c.esi = m.u32(REFS)?;
    c.edi = m.u32(at(c.esi, 0x44))?;
    c.esi = local(c, m, 0x14)?;
    c.eax = add(c, c.eax, c.edi);
    let forced = m.u8(at(c.esi, 0x12))?;
    cmp8(c, forced, 0);
    c.edi = m.u32(NEXT_STAY)?;
    if forced != 0 {
        c.eax = local(c, m, 0x18)?;
        low8(&mut c.ecx, 1);
        c.esi = pop(c, m)?;
        c.edi = pop(c, m)?;
        set_word(m, at(c.eax, 0x10), 3)?;
        set_word(m, at(c.eax, 0xe), 2)?;
        for field in [0xd, 0x12, 0xc] {
            m.set_u8(at(c.eax, field), 1)?;
        }
        c.eax = 5;
        c.ebx = pop(c, m)?;
        return m.ret(c, 12);
    }
    let strength = m.u8(at(c.eax, 0x27))?;
    cmp8(c, strength, 2);
    if strength as i8 >= 2 {
        return guard_stays(c, m);
    }
    c.edx = m.u32(at(c.edx, 0x418))?;
    let none = m.u32(NO_POSITION)?;
    cmp(c, c.edx, none);
    if c.edx != none {
        return m.call(c, 0x1f_8660, 0x1a_f133);
    }
    guard_done(c, m)
}

fn guard_done(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esi = pop(c, m)?;
    c.edi = pop(c, m)?;
    low16(&mut c.eax, c.ebx as u16);
    c.ebx = pop(c, m)?;
    m.ret(c, 12)
}

fn guard_stays(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esi = pop(c, m)?;
    low16(&mut c.eax, c.edi as u16);
    c.edi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 12)
}

/// `0x1afe50`: records where the flight starts and tells the unit.
fn flee_position_activate(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc != 0x1a_feff {
        c.ecx = local(c, m, 4)?;
        push(c, m, c.ebx)?;
        c.ecx = offset(c, c.ecx, ACTOR_STRIDE);
        push(c, m, c.ebp)?;
        push(c, m, c.esi)?;
        c.esi = local(c, m, 0x14)?;
        push(c, m, c.edi)?;
        c.edi = m.u32(ACTORS)?;
        c.edx = m.u32(at(c.edi, 0x44))?;
        c.ebp = m.u32(at(at(c.edx, c.ecx), 0x344))?;
        c.edx = add(c, c.edx, c.ecx);
        c.eax = logic(c, 0);
        c.ebx = logic(c, NONE);
        cmp(c, c.ebp, c.ebx);
        let followed = c.ebp != c.ebx;
        m.set_u8(at(c.edx, 0x3f2), 0)?;
        let has_target = followed || {
            let prop = m.u32(at(c.esi, 0x1c))?;
            cmp(c, prop, c.ebx);
            prop != c.ebx
        };
        if has_target {
            let kept = m.u8(at(c.esi, 0x20))?;
            cmp8(c, kept, 0);
            c.ebp = m.u32(NO_POSITION)?;
            low8(&mut c.ebx, 1);
            m.set_u32(at(c.esi, 0x10), c.ebp)?;
            if kept == 0 {
                c.edx = m.u32(at(c.edx, 0x344))?;
                c.ebp = records(m, REFS)?;
                c.edx = offset(c, c.edx, REF_STRIDE);
                c.edx = m.u32(at(at(c.edx, c.ebp), 8))?;
                c.ebp = records(m, PROPS)?;
                c.edx = offset(c, c.edx, 0xc4);
                c.edx = m.u32(at(at(c.edx, c.ebp), 0x1c))?;
                m.set_u32(at(c.esi, 0x1c), c.edx)?;
                set_word(m, at(c.esi, 0xc), 0)?;
                m.set_u8(at(c.esi, 0x20), 1)?;
            }
            set_word(m, at(c.esi, 0x22), 0)?;
            m.set_u8(at(c.esi, 0xe), 0)?;
            c.edx = m.u32(at(c.edi, 0x44))?;
            c.ecx = m.u32(at(at(c.edx, c.ecx), 0x18))?;
            cmp(c, c.ecx, NONE);
            if c.ecx != NONE {
                let words = [c.eax, NONE, NONE, NONE, c.ecx, 0x42];
                return call(c, m, &words, UNIT_REQUEST, 0x1a_feff);
            }
            low8(&mut c.eax, c.ebx as u8);
        }
    } else {
        low8(&mut c.eax, c.ebx as u8);
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 8)
}

/// `0x1af530`: copies the seat's entry points, EDI the actor, EBX and the
/// argument the two outputs.
fn vehicle_seat_points(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1a_f53f => {
            cmp(c, c.eax, NONE);
            if c.eax != NONE {
                c.ecx = m.u32(OBJECTS)?;
                c.edx = m.u32(at(c.ecx, 0x44))?;
                c.eax = logic(c, c.eax & 0xffff);
                c.eax = c.eax.wrapping_mul(3);
                c.eax = m.u32(element(c.edx, c.eax, 4, 8))?;
                c.ecx = m.u32(c.eax)?;
                push(c, m, c.ecx)?;
                c.ecx = c.edi;
                return m.call(c, 0x1e_5280, 0x1a_f563);
            }
            seat_lookup(c, m)
        }
        0x1a_f563 => {
            c.esi = c.eax;
            seat_lookup(c, m)
        }
        0x1a_f572 => {
            logic(c, c.eax);
            c.edx = m.u32(at(c.esi, 0x18))?;
            m.set_u32(c.ebx, c.edx)?;
            c.ecx = m.u32(at(c.esi, 0x14))?;
            m.set_u32(c.ebp, c.ecx)?;
            if c.eax != 0 {
                seat_overrides(c, m)?;
            }
            low8(&mut c.eax, 1);
            seat_return(c, m)
        }
        _ => {
            push(c, m, c.ebp)?;
            c.ebp = local(c, m, 8)?;
            push(c, m, c.esi)?;
            c.eax = c.edi;
            c.esi = logic(c, 0);
            m.call(c, 0x1e_1f20, 0x1a_f53f)
        }
    }
}

fn seat_lookup(c: &mut CpuAbi, m: &mut Guest) -> Step {
    logic(c, 0);
    low8(&mut c.eax, 0);
    logic(c, c.esi);
    if c.esi == 0 {
        return seat_return(c, m);
    }
    c.ecx = c.edi;
    m.call(c, 0x27_2a00, 0x1a_f572)
}

fn seat_overrides(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    low8(&mut c.ecx, m.u8(at(c.eax, 0x31))?);
    let chosen = c.ecx as u8 as i8;
    test8(c, c.ecx as u8);
    if chosen > 0 {
        low16(&mut c.eax, chosen as u16);
        c.eax = dec(c, c.eax);
    } else {
        let low = word(m, at(c.eax, 0x24))?;
        low16(&mut c.eax, low);
    }
    c.eax = sx(c.eax as u16);
    c.eax = dec(c, c.eax);
    if c.eax == 0 {
        c.ecx = m.u32(at(c.esi, 0x28))?;
        m.set_u32(c.ebx, c.ecx)?;
        c.edx = m.u32(at(c.esi, 0x24))?;
        return m.set_u32(c.ebp, c.edx);
    }
    c.eax = dec(c, c.eax);
    if c.eax == 0 {
        c.edx = m.u32(at(c.esi, 0x30))?;
        m.set_u32(c.ebx, c.edx)?;
        c.eax = m.u32(at(c.esi, 0x2c))?;
        m.set_u32(c.ebp, c.eax)?;
    }
    Ok(())
}

fn seat_return(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    m.ret(c, 4)
}

/// `0x1b44d0`: behaviour 35 while the reference's squad is there.
fn squad_presence_desire(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc != 0x1b_44fa {
        c.eax = m.u32(ACTORS)?;
        c.edx = m.u32(at(c.eax, 0x44))?;
        push(c, m, c.ebx)?;
        c.ebx = local(c, m, 8)?;
        push(c, m, c.esi)?;
        c.esi = c.ebx;
        c.esi = offset(c, c.esi, ACTOR_STRIDE);
        push(c, m, c.edi)?;
        c.edi = m.u32(NEXT_DONE)?;
        c.esi = add(c, c.esi, c.edx);
        return m.call(c, 0x1e_4e50, 0x1b_44fa);
    }
    let present = squad_present(c, m)?;
    if present {
        c.edi = pop(c, m)?;
        c.esi = pop(c, m)?;
        c.eax = 0x23;
    } else {
        low16(&mut c.eax, c.edi as u16);
        c.edi = pop(c, m)?;
        c.esi = pop(c, m)?;
    }
    c.ebx = pop(c, m)?;
    m.ret(c, 8)
}

fn squad_present(c: &mut CpuAbi, m: &Guest) -> Result<bool, GuestFault> {
    logic(c, c.eax);
    if c.eax == 0 {
        return Ok(false);
    }
    c.eax = m.u32(at(c.esi, 0x338))?;
    cmp(c, c.eax, NONE);
    if c.eax == NONE {
        return Ok(false);
    }
    c.ecx = m.u32(REFS)?;
    c.edx = m.u32(at(c.ecx, 0x44))?;
    c.eax = offset(c, c.eax, REF_STRIDE);
    c.eax = add(c, c.eax, c.edx);
    c.eax = m.u32(at(c.eax, 0x14))?;
    cmp(c, c.eax, NONE);
    if c.eax == NONE {
        return Ok(false);
    }
    c.edx = m.u32(SQUADS)?;
    c.ecx = m.u32(at(c.edx, 0x44))?;
    c.eax = offset(c, c.eax, SQUAD_STRIDE);
    c.eax = add(c, c.eax, c.ecx);
    if c.eax == 0 {
        return Ok(false);
    }
    c.eax = add(c, c.eax, 0x70);
    Ok(c.eax != 0)
}

/// `0x1b5700`: takes the search target and has a friend call it.
fn search_start(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc != 0x1b_576c {
        c.ecx = local(c, m, 4)?;
        c.eax = m.u32(ACTORS)?;
        c.edx = c.ecx;
        c.edx = offset(c, c.edx, ACTOR_STRIDE);
        push(c, m, c.ebx)?;
        push(c, m, c.esi)?;
        c.esi = m.u32(at(c.eax, 0x44))?;
        c.eax = local(c, m, 0x10)?;
        low8(&mut c.ebx, m.u8(at(c.eax, 0xc))?);
        c.edx = add(c, c.edx, c.esi);
        test8(c, c.ebx as u8);
        let mut found = true;
        if c.ebx as u8 != 0 {
            c.esi = m.u32(at(c.eax, 0x10))?;
            m.set_u32(at(c.edx, 0x344), c.esi)?;
            let low = word(m, at(c.eax, 0x14))?;
            low16(&mut c.eax, low);
            cmp16(c, c.eax as u16, 0xffff);
            found = c.eax as u16 == 0xffff;
        } else {
            c.esi = m.u32(at(c.edx, 0x338))?;
            m.set_u32(at(c.edx, 0x344), c.esi)?;
            m.set_u32(at(c.eax, 0x10), c.esi)?;
        }
        if found {
            c.eax = 0x3d;
        }
        c.edx = m.u32(at(c.edx, 0x344))?;
        cmp(c, c.edx, NONE);
        if c.edx != NONE {
            c.esi = records(m, REFS)?;
            c.edx = offset(c, c.edx, REF_STRIDE);
            c.edx = m.u32(at(at(c.edx, c.esi), 0x20))?;
            let words = [NONE, c.edx];
            c.edx = logic(c, 0);
            return call(c, m, &words, ACTOR_SPEAK, 0x1b_576c);
        }
    }
    c.esi = pop(c, m)?;
    low8(&mut c.eax, 1);
    c.ebx = pop(c, m)?;
    m.ret(c, 8)
}

/// `0x1b5f30`: fires at the place being searched.
fn search_fire(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1b_5f6f => {
            c.esi = c.eax;
            c.eax = logic(c, 0);
            c.ecx = 0x1d6;
            c.edi = at(c.esp, 0x10);
            fill(c, m)?;
            c.edi = m.u32(at(c.ebp, 8))?;
            c.eax = 1;
            m.set_u8(at(c.esp, 0x25), 1)?;
            set_word(m, at(c.esp, 0x6aa), 1)?;
            m.set_u8(at(c.esp, 0x6a8), 1)?;
            c.eax = at(c.esp, 0xc);
            push(c, m, c.eax)?;
            push(c, m, c.esi)?;
            push(c, m, 0)?;
            push(c, m, 0)?;
            c.ebx = at(c.esp, 0x20);
            set_word(m, at(c.esp, 0x20), 8)?;
            return m.call(c, 0x26_05d0, 0x1b_5fb3);
        }
        0x1b_5fb3 => {
            let none = m.u32(NO_POSITION)?;
            cmp(c, c.eax, none);
            if c.eax != none {
                c.ecx = local(c, m, 0xc)?;
                for word in [1, c.ecx, c.esi, NONE, c.eax] {
                    push(c, m, word)?;
                }
                c.edx = c.edi;
                return call(c, m, &[c.edx], 0x26_26b0, 0x1b_5fce);
            }
            c.edx = c.esi;
            return m.call(c, 0x1c_ab80, 0x1b_5fd5);
        }
        0x1b_5fce => {
            c.edx = c.esi;
            return m.call(c, 0x1c_ab80, 0x1b_5fd5);
        }
        0x1b_5fd5 => {}
        _ => {
            push(c, m, c.ebp)?;
            c.ebp = c.esp;
            c.esp = logic(c, c.esp & !7);
            c.esp = sub(c, c.esp, 0x75c);
            c.eax = m.u32(at(c.ebp, 8))?;
            c.ecx = m.u32(ACTORS)?;
            c.edx = m.u32(at(c.ecx, 0x44))?;
            c.eax = offset(c, c.eax, ACTOR_STRIDE);
            low8(&mut c.ecx, m.u8(at(at(c.eax, c.edx), 0x50c))?);
            c.eax = add(c, c.eax, c.edx);
            test8(c, c.ecx as u8);
            push(c, m, c.ebx)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            if c.ecx as u8 == 0 {
                low8(&mut c.ecx, m.u8(at(c.eax, 0x40))?);
                test8(c, c.ecx as u8);
                if c.ecx as u8 != 0 {
                    return m.call(c, 0x1c_aae0, 0x1b_5f6f);
                }
            }
        }
    }
    framed_return(c, m)
}

// Evasion and reachability.

/// `0x1b6930`.
fn evasion_activate(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1b_699e => {
            logic(c, c.ebp);
            if c.ebp != 0 {
                let busy = word(m, at(c.ebp, 0x70))?;
                cmp16(c, busy, 0);
                if busy == 0 {
                    c.eax = m.u32(at(c.esi, 0x7c))?;
                    push(c, m, c.eax)?;
                    c.eax = m.u32(at(c.edi, 8))?;
                    return call(c, m, &[c.ebx], 0x26_ba60, 0x1b_69b6);
                }
            }
        }
        0x1b_69b6 => {
            test8(c, c.eax as u8);
            if c.eax as u8 != 0 {
                c.ecx = m.u32(at(c.edi, 0x20))?;
                let words = [NONE, c.ecx];
                c.edx = logic(c, 0);
                c.ecx = c.ebx;
                c.eax = 0x4c;
                return call(c, m, &words, ACTOR_SPEAK, 0x1b_69ce);
            }
        }
        0x1b_69ce => {}
        _ => {
            c.eax = m.u32(ACTORS)?;
            c.edx = m.u32(at(c.eax, 0x44))?;
            push(c, m, c.ebx)?;
            c.ebx = local(c, m, 8)?;
            push(c, m, c.esi)?;
            c.esi = c.ebx;
            c.esi = offset(c, c.esi, ACTOR_STRIDE);
            c.eax = m.u32(at(at(c.esi, c.edx), 0x338))?;
            c.esi = add(c, c.esi, c.edx);
            cmp(c, c.eax, NONE);
            if c.eax == NONE {
                c.esi = pop(c, m)?;
                logic(c, 0);
                low8(&mut c.eax, 0);
                c.ebx = pop(c, m)?;
                return m.ret(c, 8);
            }
            c.ecx = m.u32(REFS)?;
            c.edx = m.u32(at(c.ecx, 0x44))?;
            c.eax = offset(c, c.eax, REF_STRIDE);
            push(c, m, c.ebp)?;
            c.eax = add(c, c.eax, c.edx);
            push(c, m, c.edi)?;
            c.edi = c.eax;
            c.eax = m.u32(at(c.edi, 0x14))?;
            c.ebp = logic(c, 0);
            cmp(c, c.eax, NONE);
            if c.eax != NONE {
                c.edx = m.u32(SQUADS)?;
                c.ecx = m.u32(at(c.edx, 0x44))?;
                c.eax = offset(c, c.eax, SQUAD_STRIDE);
                c.eax = add(c, c.eax, c.ecx);
                if c.eax != 0 {
                    c.ebp = at(c.eax, 0x70);
                }
            }
            c.ecx = m.u32(at(c.edi, 8))?;
            return m.call(c, 0x1b_6010, 0x1b_699e);
        }
    }
    c.edi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.esi = pop(c, m)?;
    low8(&mut c.eax, 1);
    c.ebx = pop(c, m)?;
    m.ret(c, 8)
}

/// `0x1b6c90`.
fn evasion_next(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x1b_6d1a {
        c.ecx = m.u32(ACTORS)?;
        c.edx = m.u32(at(c.ecx, 0x44))?;
        m.set_u8(at(at(c.edx, c.esi), 0x40), 0)?;
        return evasion_done(c, m);
    }
    c.eax = m.u32(ACTORS)?;
    c.ecx = m.u32(at(c.eax, 0x44))?;
    push(c, m, c.ebx)?;
    c.ebx = local(c, m, 8)?;
    push(c, m, c.esi)?;
    c.esi = c.ebx;
    c.esi = offset(c, c.esi, ACTOR_STRIDE);
    c.edx = m.u32(at(at(c.ecx, c.esi), 0x338))?;
    c.ecx = add(c, c.ecx, c.esi);
    cmp(c, c.edx, NONE);
    push(c, m, c.edi)?;
    c.edi = m.u32(NEXT_DONE)?;
    if c.edx == NONE {
        low16(&mut c.eax, c.edi as u16);
        return evasion_return(c, m);
    }
    c.eax = c.edx;
    c.eax = offset(c, c.eax, REF_STRIDE);
    push(c, m, c.ebp)?;
    c.ebp = m.u32(REFS)?;
    let refs = m.u32(at(c.ebp, 0x44))?;
    c.eax = add(c, c.eax, refs);
    let kind = word(m, at(c.eax, 0x24))?;
    cmp16(c, kind, 3);
    if (kind as i16) < 3 {
        return evasion_done(c, m);
    }
    c.eax = m.u32(at(c.eax, 0x14))?;
    cmp(c, c.eax, NONE);
    if c.eax == NONE {
        return evasion_done(c, m);
    }
    c.ebp = m.u32(SQUADS)?;
    c.eax = offset(c, c.eax, SQUAD_STRIDE);
    let squads = m.u32(at(c.ebp, 0x44))?;
    c.eax = add(c, c.eax, squads);
    if c.eax == 0 {
        return evasion_done(c, m);
    }
    c.eax = add(c, c.eax, 0x70);
    if c.eax == 0 {
        return evasion_done(c, m);
    }
    low8(&mut c.eax, m.u8(at(c.ecx, 0x40))?);
    test8(c, c.eax as u8);
    if c.eax as u8 != 0 {
        return call(c, m, &[c.edx, c.ebx], 0x1b_69e0, 0x1b_6d1a);
    }
    low16(&mut c.eax, word(m, NEXT_STAY)?);
    c.ebp = pop(c, m)?;
    evasion_return(c, m)
}

fn evasion_done(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ebp = pop(c, m)?;
    low16(&mut c.eax, c.edi as u16);
    evasion_return(c, m)
}

fn evasion_return(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 12)
}

/// `0x1b6e50`: the mode word of the running child, EBX the actor.
fn running_child_mode(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    const RUNNING: u32 = 0x1a_6fe0;
    match pc {
        0x1b_6e63 => {
            cmp16(c, c.eax as u16, 0xffff);
            if c.eax as u16 == 0xffff {
                c.edi = pop(c, m)?;
                low16(&mut c.eax, c.ebp as u16);
                c.ebp = pop(c, m)?;
                return m.ret(c, 0);
            }
            c.ecx = m.u32(ACTORS)?;
            c.edx = m.u32(at(c.ecx, 0x44))?;
            push(c, m, c.esi)?;
            c.esi = c.ebx;
            c.esi = offset(c, c.esi, ACTOR_STRIDE);
            c.esi = add(c, c.esi, c.edx);
            c.edx = sx(c.eax as u16);
            c.edx = shl(c, c.edx, 6);
            low8(&mut c.eax, m.u8(at(at(c.edx, c.esi), 0x9d))?);
            test8(c, c.eax as u8);
            if c.eax as u8 != 0 {
                c.esi = pop(c, m)?;
                c.edi = pop(c, m)?;
                c.eax = logic(c, 0);
                c.ebp = pop(c, m)?;
                return m.ret(c, 0);
            }
            c.edi = 0x2b;
            c.ecx = c.ebx;
            m.call(c, RUNNING, 0x1b_6ea6)
        }
        0x1b_6ea6 => {
            cmp16(c, c.eax as u16, 0xffff);
            if c.eax as u16 != 0xffff {
                return child_word(c, m);
            }
            c.edi = 0x2c;
            c.ecx = c.ebx;
            m.call(c, RUNNING, 0x1b_6eb8)
        }
        0x1b_6eb8 => {
            cmp16(c, c.eax as u16, 0xffff);
            if c.eax as u16 != 0xffff {
                return child_word(c, m);
            }
            no_child_word(c, m)
        }
        _ => {
            push(c, m, c.ebp)?;
            push(c, m, c.edi)?;
            c.edi = 0x2a;
            c.ecx = c.ebx;
            c.ebp = 0x7fff;
            m.call(c, RUNNING, 0x1b_6e63)
        }
    }
}

fn child_word(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = sx(c.eax as u16);
    c.eax = shl(c, c.eax, 6);
    low8(&mut c.ecx, m.u8(at(at(c.eax, c.esi), 0x9c))?);
    test8(c, c.ecx as u8);
    c.eax = at(at(c.eax, c.esi), 0x9c);
    if c.ecx as u8 == 0 {
        return no_child_word(c, m);
    }
    let low = word(m, at(c.eax, 2))?;
    low16(&mut c.eax, low);
    c.esi = pop(c, m)?;
    c.edi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    m.ret(c, 0)
}

fn no_child_word(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esi = pop(c, m)?;
    c.edi = pop(c, m)?;
    low16(&mut c.eax, c.ebp as u16);
    c.ebp = pop(c, m)?;
    m.ret(c, 0)
}

/// `0x1b82d0`: whether the unit still reaches the chosen reference.
fn reachable_control(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1b_8331 => {
            low8(&mut c.ebx, c.eax as u8);
            test8(c, c.ebx as u8);
            if c.ebx as u8 == 0 {
                c.ecx = m.u32(at(c.edi, 0x338))?;
                push(c, m, 1)?;
                return call(c, m, &[c.ebp], 0x26_5c30, 0x1b_8345);
            }
            low8(&mut c.eax, c.ebx as u8);
        }
        0x1b_8345 => {
            c.edx = m.u32(ACTORS)?;
            c.eax = m.u32(at(c.edx, 0x44))?;
            m.set_u8(at(at(c.eax, c.esi), 0x40), c.ebx as u8)?;
            low8(&mut c.eax, c.ebx as u8);
        }
        _ => {
            c.ecx = m.u32(ACTORS)?;
            c.edx = local(c, m, 8)?;
            push(c, m, c.ebx)?;
            c.ebx = m.u32(at(c.edx, 0x1c))?;
            push(c, m, c.ebp)?;
            c.ebp = local(c, m, 0xc)?;
            push(c, m, c.esi)?;
            c.esi = c.ebp;
            c.esi = offset(c, c.esi, ACTOR_STRIDE);
            push(c, m, c.edi)?;
            c.edi = m.u32(at(c.ecx, 0x44))?;
            c.ecx = m.u32(at(at(c.edi, c.esi), 0x338))?;
            c.edi = add(c, c.edi, c.esi);
            cmp(c, c.ecx, c.ebx);
            low8(&mut c.eax, 1);
            if c.ecx != c.ebx {
                c.edi = pop(c, m)?;
                c.esi = pop(c, m)?;
                c.ebp = pop(c, m)?;
                logic(c, 0);
                low8(&mut c.eax, 0);
                c.ebx = pop(c, m)?;
                return m.ret(c, 12);
            }
            low8(&mut c.ebx, m.u8(at(c.edi, 0x40))?);
            test8(c, c.ebx as u8);
            if c.ebx as u8 != 0 {
                low8(&mut c.eax, m.u8(at(c.edx, 0xc))?);
                test8(c, c.eax as u8);
                push(c, m, 0)?;
                let range = if c.eax as u8 == 0 {
                    0x4060_0000
                } else {
                    0x3e99_999a
                };
                return call(c, m, &[range, c.ecx, c.ebp], 0x1f_4810, 0x1b_8331);
            }
        }
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 12)
}

/// `0x1b84a0`: boards a vehicle for a squad that is elsewhere.
fn board_desire(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    let wants = if pc == 0x1b_851e {
        test8(c, c.eax as u8);
        c.eax as u8 == 0
    } else {
        c.ecx = local(c, m, 4)?;
        c.eax = m.u32(ACTORS)?;
        c.ecx = offset(c, c.ecx, ACTOR_STRIDE);
        push(c, m, c.esi)?;
        c.esi = m.u32(at(c.eax, 0x44))?;
        c.eax = m.u32(at(at(c.ecx, c.esi), 0x338))?;
        c.ecx = add(c, c.ecx, c.esi);
        c.esi = logic(c, 0);
        match boarding_squad(c, m)? {
            Squad::Unfit => false,
            Squad::Waiting => true,
            Squad::Ask => return m.call(c, 0x25_da00, 0x1b_851e),
        }
    };
    if wants {
        c.eax = 3;
    } else {
        low16(&mut c.eax, c.esi as u16);
    }
    c.esi = pop(c, m)?;
    m.ret(c, 4)
}

enum Squad {
    Unfit,
    Waiting,
    Ask,
}

fn boarding_squad(c: &mut CpuAbi, m: &Guest) -> Result<Squad, GuestFault> {
    cmp(c, c.eax, NONE);
    if c.eax == NONE {
        return Ok(Squad::Unfit);
    }
    low8(&mut c.edx, m.u8(at(c.ecx, 0x223))?);
    test8(c, c.edx as u8);
    if c.edx as u8 != 0 {
        return Ok(Squad::Unfit);
    }
    c.ecx = m.u32(REFS)?;
    c.edx = m.u32(at(c.ecx, 0x44))?;
    c.eax = offset(c, c.eax, REF_STRIDE);
    c.ecx = m.u32(at(at(c.eax, c.edx), 0x14))?;
    c.eax = add(c, c.eax, c.edx);
    cmp(c, c.ecx, NONE);
    if c.ecx == NONE {
        return Ok(Squad::Unfit);
    }
    c.edx = m.u32(SQUADS)?;
    c.ecx = offset(c, c.ecx, SQUAD_STRIDE);
    let squads = m.u32(at(c.edx, 0x44))?;
    c.ecx = add(c, c.ecx, squads);
    if c.ecx == 0 {
        return Ok(Squad::Unfit);
    }
    c.ecx = add(c, c.ecx, 0x70);
    if c.ecx == 0 {
        return Ok(Squad::Unfit);
    }
    let kind = word(m, at(c.eax, 0x24))?;
    cmp16(c, kind, 3);
    if (kind as i16) < 3 {
        return Ok(Squad::Unfit);
    }
    let state = word(m, at(c.ecx, 0x70))?;
    cmp16(c, state, 1);
    Ok(if state == 1 {
        Squad::Waiting
    } else {
        Squad::Ask
    })
}

// Vehicles, flight and obstacles.

/// `0x1bbc00`: clears the driver's effect and asks the unit to get out. EAX
/// the actor, EDI the other unit.
fn dismount_effect(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1b_bc32 => {
            c.ebx = logic(c, NONE);
            logic(c, c.eax);
            if c.eax != 0 {
                m.set_u32(at(c.eax, 4), c.ebx)?;
                set_word(m, at(c.eax, 8), c.ebx as u16)?;
                set_word(m, at(c.eax, 10), 0)?;
            }
            c.esi = m.u32(at(c.esi, 0x2c))?;
            c.edx = m.u32(OBJECTS)?;
            c.ecx = m.u32(at(c.edx, 0x44))?;
            c.eax = c.esi;
            c.eax = logic(c, c.eax & 0xffff);
            c.eax = c.eax.wrapping_mul(3);
            c.eax = m.u32(element(c.ecx, c.eax, 4, 8))?;
            low16(&mut c.edx, word(m, at(c.eax, 0x1fc))?);
            cmp16(c, c.edx as u16, c.ebx as u16);
            if c.edx as u16 != c.ebx as u16 && unit_may_leave(c, m)? {
                let words = [0, c.ebx, c.ebx, c.edi, c.esi, 0x66];
                return call(c, m, &words, UNIT_REQUEST, 0x1b_bcb4);
            }
            c.esi = pop(c, m)?;
        }
        0x1b_bcb4 => c.esi = pop(c, m)?,
        _ => {
            push(c, m, c.ebx)?;
            c.ebx = c.eax;
            c.eax = m.u32(0x4f_55d0)?;
            low8(&mut c.ecx, m.u8(at(c.eax, 1))?);
            test8(c, c.ecx as u8);
            if c.ecx as u8 != 0 {
                c.ecx = m.u32(EFFECTS)?;
                c.edx = m.u32(at(c.ecx, 0x44))?;
                push(c, m, c.esi)?;
                c.esi = c.ebx;
                c.esi = offset(c, c.esi, 0x21c);
                c.esi = add(c, c.esi, c.edx);
                return m.call(c, 0x1c_8180, 0x1b_bc32);
            }
        }
    }
    c.ebx = pop(c, m)?;
    m.ret(c, 0)
}

/// Whether the other unit's seat tag lacks bit 11, DX the seat.
fn unit_may_leave(c: &mut CpuAbi, m: &Guest) -> Result<bool, GuestFault> {
    c.eax = c.edi;
    c.eax = logic(c, c.eax & 0xffff);
    c.eax = c.eax.wrapping_mul(3);
    c.ecx = m.u32(element(c.ecx, c.eax, 4, 8))?;
    c.eax = m.u32(c.ecx)?;
    c.ecx = m.u32(TAGS)?;
    c.eax = logic(c, c.eax & 0xffff);
    c.eax = shl(c, c.eax, 4);
    c.eax = m.u32(at(at(c.eax, c.ecx), 8))?;
    c.ecx = sx(c.edx as u16);
    c.edx = m.u32(at(c.eax, 0x1cc))?;
    c.ecx = imul(c, c.ecx, 0xb0);
    c.eax = m.u32(at(c.ecx, c.edx))?;
    c.eax >>= 11;
    let flag = c.eax as u8 & 1;
    test8(c, flag);
    Ok(flag == 0)
}

/// `0x1bc4f0`: boards when the actor's team allows it.
fn vehicle_team_activate(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1b_c550 => {
            // `neg al; sbb al,al; inc al`; the `test` below replaces the flags.
            let none = u8::from(c.eax as u8 == 0);
            low8(&mut c.eax, none);
            team_answer(c, m)
        }
        0x1b_c565 => team_answer(c, m),
        0x1b_c570 => {
            c.esi = pop(c, m)?;
            low8(&mut c.eax, 1);
            c.ebx = pop(c, m)?;
            m.ret(c, 8)
        }
        _ => {
            c.ecx = m.u32(ACTORS)?;
            c.edx = m.u32(at(c.ecx, 0x44))?;
            push(c, m, c.ebx)?;
            push(c, m, c.esi)?;
            c.esi = local(c, m, 0xc)?;
            c.eax = c.esi;
            c.eax = offset(c, c.eax, ACTOR_STRIDE);
            c.eax = add(c, c.eax, c.edx);
            let low = word(m, at(c.eax, 0x24))?;
            low16(&mut c.eax, low);
            logic(c, 0);
            low8(&mut c.ebx, 0);
            let team = c.eax as u16;
            cmp16(c, team, 1);
            if team == 1 {
                return team_boards(c, m);
            }
            cmp16(c, team, 0xffff);
            if team == 0xffff {
                return team_refuses(c, m);
            }
            c.edx = m.u32(0x4e_6948)?;
            c.ecx = m.u32(at(c.edx, 8))?;
            cmp(c, c.ecx, 1);
            if c.ecx == 1 {
                test16(c, team);
                if (team as i16) < 0 {
                    return team_refuses(c, m);
                }
                cmp16(c, team, 0x10);
                if team as i16 >= 0x10 {
                    return team_refuses(c, m);
                }
                c.edx = sx(team);
                c.eax = m.u32(0x4f_55ec)?;
                c.edx = shl(c, c.edx, 4);
                c.eax = add(c, c.eax, 0xc4);
                c.edx = inc(c, c.edx);
                return call(c, m, &[c.eax], 0x0b_fe60, 0x1b_c550);
            }
            cmp(c, c.ecx, 2);
            if c.ecx != 2 {
                return team_refuses(c, m);
            }
            call(c, m, &[1, c.eax], 0x15_e020, 0x1b_c565)
        }
    }
}

fn team_answer(c: &mut CpuAbi, m: &mut Guest) -> Step {
    test8(c, c.eax as u8);
    if c.eax as u8 != 0 {
        return team_refuses(c, m);
    }
    team_boards(c, m)
}

fn team_boards(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = c.esi;
    m.call(c, 0x1f_86a0, 0x1b_c570)
}

fn team_refuses(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esi = pop(c, m)?;
    low8(&mut c.eax, c.ebx as u8);
    c.ebx = pop(c, m)?;
    m.ret(c, 8)
}

/// `0x1bc980`: keeps the mounted weapon's target.
fn vehicle_target_control(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1b_c9d1 => {
            c.eax = m.u32(at(c.esi, 0x28c))?;
            cmp(c, c.eax, NONE);
            if c.eax == NONE {
                logic(c, 0);
                low8(&mut c.eax, 0);
            } else {
                push(c, m, 0)?;
                push(c, m, NONE)?;
                push(c, m, c.eax)?;
                c.esi = add(c, c.esi, 0x27c);
                return call(c, m, &[c.esi], 0x1f_4460, 0x1b_c9ed);
            }
        }
        0x1b_c9ed => {
            test8(c, c.eax as u8);
            if c.eax as u8 == 0 {
                low8(&mut c.ecx, m.u8(at(c.edi, 0x15))?);
                test8(c, c.ecx as u8);
                if c.ecx as u8 != 0 {
                    c.edx = m.u32(at(c.edi, 0x10))?;
                    return call(c, m, &[c.edx, c.ebx], 0x1b_c5d0, 0x1b_ca02);
                }
            }
        }
        0x1b_ca02 => {
            c.esi = pop(c, m)?;
            m.set_u32(at(c.edi, 0x10), c.eax)?;
            cmp(c, c.eax, NONE);
            c.ebx = pop(c, m)?;
            m.set_u8(at(c.edi, 0x17), 0)?;
            let found = u8::from(c.eax != NONE);
            low8(&mut c.eax, found);
            c.edi = pop(c, m)?;
            return m.ret(c, 8);
        }
        _ => {
            push(c, m, c.edi)?;
            c.edi = local(c, m, 0xc)?;
            c.edx = m.u32(at(c.edi, 0x10))?;
            cmp(c, c.edx, NONE);
            low8(&mut c.eax, 1);
            if c.edx == NONE {
                logic(c, 0);
                low8(&mut c.eax, 0);
                c.edi = pop(c, m)?;
                return m.ret(c, 8);
            }
            c.ecx = records(m, ACTORS)?;
            push(c, m, c.ebx)?;
            c.ebx = local(c, m, 0xc)?;
            push(c, m, c.esi)?;
            c.esi = c.ebx;
            c.esi = offset(c, c.esi, ACTOR_STRIDE);
            let active = m.u8(at(at(c.esi, c.ecx), 0x40))?;
            cmp8(c, active, 0);
            if active != 0 {
                c.esi = c.edx;
                c.esi = offset(c, c.esi, ACTOR_STRIDE);
                c.esi = add(c, c.esi, c.ecx);
                m.set_u8(at(c.edi, 0x17), c.eax as u8)?;
                return m.call(c, 0x26_c180, 0x1b_c9d1);
            }
        }
    }
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.edi = pop(c, m)?;
    m.ret(c, 8)
}

/// `0x1bcee0`: queues the stop request and clears the actor's target.
fn flight_stop(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc != 0x1b_cf34 {
        c.esp = sub(c, c.esp, 0x20);
        c.ecx = m.u32(ACTORS)?;
        c.edx = m.u32(at(c.ecx, 0x44))?;
        c.eax = logic(c, 0);
        set_local(c, m, 0, 0)?;
        push(c, m, c.esi)?;
        c.esi = local(c, m, 0x28)?;
        for slot in [8, 0xc, 0x10] {
            set_local(c, m, slot, 0)?;
        }
        c.esi = offset(c, c.esi, ACTOR_STRIDE);
        for slot in [0x14, 0x18, 0x1c] {
            set_local(c, m, slot, 0)?;
        }
        push(c, m, c.edi)?;
        set_local(c, m, 0x24, 0)?;
        c.eax = m.u32(at(at(c.edx, c.esi), 0x18))?;
        c.edi = at(c.esp, 8);
        set_local(c, m, 8, 0x2c)?;
        return m.call(c, 0x0e_6900, 0x1b_cf34);
    }
    c.eax = local(c, m, 0x30)?;
    c.edx = m.u32(ACTORS)?;
    c.ecx = logic(c, 0);
    set_word(m, at(c.eax, 12), 0)?;
    c.eax = m.u32(at(c.edx, 0x44))?;
    c.eax = add(c, c.eax, c.esi);
    c.edx = logic(c, NONE);
    m.set_u8(at(c.eax, 0x50c), 0)?;
    m.set_u32(at(c.eax, 0x5ac), NONE)?;
    set_word(m, at(c.eax, 0x5b0), 0xffff)?;
    set_word(m, at(c.eax, 0x5b4), 0)?;
    set_word(m, at(c.eax, 0x5b6), 0)?;
    c.edi = pop(c, m)?;
    set_word(m, at(c.eax, 0x4ac), 0)?;
    set_word(m, at(c.eax, 0x504), 0)?;
    low8(&mut c.eax, 1);
    c.esi = pop(c, m)?;
    c.esp = add(c, c.esp, 0x20);
    m.ret(c, 8)
}

/// `0x1be370`: aims at the obstacle's object.
fn obstacle_aim(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc != 0x1b_e39f {
        c.eax = local(c, m, 4)?;
        c.ecx = m.u32(ACTORS)?;
        c.edx = m.u32(at(c.ecx, 0x44))?;
        push(c, m, c.esi)?;
        c.esi = c.eax;
        c.esi = offset(c, c.esi, ACTOR_STRIDE);
        low8(&mut c.ecx, m.u8(at(at(c.esi, c.edx), 0x5d0))?);
        c.esi = add(c, c.esi, c.edx);
        test8(c, c.ecx as u8);
        if c.ecx as u8 != 0 {
            return call(c, m, &[c.eax], 0x1f_4280, 0x1b_e39f);
        }
    }
    c.eax = m.u32(at(c.esi, 0x338))?;
    c.edx = logic(c, NONE);
    cmp(c, c.eax, c.edx);
    if c.eax != c.edx {
        c.eax = m.u32(at(c.esi, 0x348))?;
        cmp(c, c.eax, c.edx);
        if c.eax != c.edx {
            c.ecx = m.u32(OBJECTS)?;
            c.ecx = m.u32(at(c.ecx, 0x44))?;
            c.eax = logic(c, c.eax & 0xffff);
            c.eax = c.eax.wrapping_mul(3);
            c.eax = m.u32(element(c.ecx, c.eax, 4, 8))?;
            low8(&mut c.ecx, 1);
            for field in [0x488, 0x48c, 0x4a0] {
                m.set_u8(at(c.esi, field), 1)?;
            }
            c.eax = add(c, c.eax, 0x30);
            push(c, m, c.edi)?;
            c.edi = m.u32(c.eax)?;
            c.ecx = at(c.esi, 0x490);
            m.set_u32(c.ecx, c.edi)?;
            c.edi = m.u32(at(c.eax, 4))?;
            m.set_u32(at(c.ecx, 4), c.edi)?;
            c.eax = m.u32(at(c.eax, 8))?;
            m.set_u32(at(c.ecx, 8), c.eax)?;
            set_word(m, at(c.esi, 0x49c), c.edx as u16)?;
            c.edi = pop(c, m)?;
        }
    }
    c.esi = pop(c, m)?;
    m.ret(c, 8)
}

/// `0x1be840`: steers the leap onto cover.
fn leap_control(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1b_e8ad => {
            test8(c, c.eax as u8);
            let landed = c.eax as u8 != 0;
            low8(&mut c.eax, c.ebx as u8);
            if landed {
                m.set_u8(at(c.esi, 0xd), c.ebx as u8)?;
            }
        }
        0x1b_e8ce => {
            test8(c, c.eax as u8);
            if c.eax as u8 == 0 {
                return leap_fails(c, m);
            }
            low8(&mut c.eax, m.u8(at(c.esp, 0xb))?);
        }
        _ => {
            push(c, m, c.ecx)?;
            c.edx = local(c, m, 8)?;
            c.ecx = m.u32(ACTORS)?;
            c.eax = c.edx;
            c.eax = offset(c, c.eax, ACTOR_STRIDE);
            push(c, m, c.ebx)?;
            push(c, m, c.esi)?;
            let actors = m.u32(at(c.ecx, 0x44))?;
            c.eax = add(c, c.eax, actors);
            c.esi = local(c, m, 0x14)?;
            c.ecx = m.u32(at(c.esi, 0x10))?;
            cmp(c, c.ecx, NONE);
            low8(&mut c.ebx, 1);
            m.set_u8(at(c.esp, 0xb), 1)?;
            if c.ecx == NONE {
                return leap_fails(c, m);
            }
            let target = m.u32(at(c.eax, 0x348))?;
            cmp(c, target, c.ecx);
            let mut aimed = target == c.ecx;
            if !aimed {
                let landed = m.u8(at(c.esi, 0xd))?;
                cmp8(c, landed, 0);
                aimed = landed != 0;
            }
            if !aimed {
                low8(&mut c.eax, c.ebx as u8);
            } else {
                let leaping = m.u8(at(c.esi, 0xc))?;
                cmp8(c, leaping, 0);
                if leaping != 0 {
                    c.eax = m.u32(at(c.eax, 0x18))?;
                    c.ecx = c.eax;
                    c.ecx = logic(c, c.ecx & 0xffff);
                    c.edx = c.ecx.wrapping_mul(3);
                    c.ecx = records(m, OBJECTS)?;
                    c.edx = m.u32(element(c.ecx, c.edx, 4, 8))?;
                    low8(&mut c.ecx, m.u8(at(c.edx, 0xaa))?);
                    test8(c, c.ecx as u8);
                    if c.ecx as u8 != 0 {
                        return leap_fails(c, m);
                    }
                    return m.call(c, 0x0e_4050, 0x1b_e8ad);
                }
                c.eax = m.u32(at(c.esi, 0x14))?;
                push(c, m, 0)?;
                push(c, m, c.ecx)?;
                push(c, m, c.eax)?;
                c.esi = add(c, c.esi, 0x18);
                push(c, m, c.esi)?;
                c.ebx = c.edx;
                return m.call(c, 0x1f_4460, 0x1b_e8ce);
            }
        }
    }
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.ecx = pop(c, m)?;
    m.ret(c, 8)
}

fn leap_fails(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esi = pop(c, m)?;
    logic(c, 0);
    low8(&mut c.eax, 0);
    c.ebx = pop(c, m)?;
    c.ecx = pop(c, m)?;
    m.ret(c, 8)
}

/// `0x1bead0`: offers the target another actor on the job already has.
fn coordinated_target_scan(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1b_eaf7 => {
            c.ebp = local(c, m, 0x20)?;
            c.esi = c.eax;
            logic(c, c.esi);
            if c.esi == 0 {
                return m.call(c, 0x26_e940, 0x1b_eb42);
            }
            scan_actor(c, m)
        }
        0x1b_eb14 => {
            test8(c, c.eax as u8);
            if c.eax as u8 != 0 {
                c.edi = m.u32(at(c.esi, 4))?;
            }
            scan_next(c, m)
        }
        0x1b_eb29 => scan_next(c, m),
        0x1b_eb32 => {
            c.esi = c.eax;
            logic(c, c.esi);
            if c.esi != 0 {
                return scan_actor(c, m);
            }
            cmp(c, c.edi, NONE);
            if c.edi == NONE {
                return m.call(c, 0x26_e940, 0x1b_eb42);
            }
            c.eax = c.edi;
            scan_return(c, m)
        }
        0x1b_eb42 => {
            cmp(c, c.eax, NONE);
            if c.eax == NONE {
                return scan_return(c, m);
            }
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            m.set_u8(at(c.ebp, 12), 1)?;
            m.set_u32(at(c.ebp, 0x10), c.eax)?;
            c.ebp = pop(c, m)?;
            c.ebx = pop(c, m)?;
            c.esp = add(c, c.esp, 8);
            m.ret(c, 8)
        }
        _ => {
            c.esp = sub(c, c.esp, 8);
            push(c, m, c.ebx)?;
            c.ebx = local(c, m, 0x10)?;
            push(c, m, c.ebp)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.edi = logic(c, NONE);
            c.ecx = at(c.esp, 0x10);
            set_local(c, m, 0x10, c.ebx)?;
            set_word(m, at(c.esp, 0x16), 0x36)?;
            set_word(m, at(c.esp, 0x14), 0xffff)?;
            m.call(c, ACTOR_QUERY, 0x1b_eaf7)
        }
    }
}

fn scan_actor(c: &mut CpuAbi, m: &mut Guest) -> Step {
    cmp(c, c.edi, NONE);
    if c.edi == NONE {
        c.eax = local(c, m, 0x14)?;
        push(c, m, c.eax)?;
        c.edx = c.ebp;
        c.eax = c.ebx;
        return m.call(c, 0x26_ecc0, 0x1b_eb14);
    }
    c.ecx = local(c, m, 0x14)?;
    push(c, m, c.ecx)?;
    c.eax = c.ebx;
    m.call(c, 0x26_ed40, 0x1b_eb29)
}

fn scan_next(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = at(c.esp, 0x10);
    m.call(c, ACTOR_QUERY, 0x1b_eb32)
}

fn scan_return(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 8);
    m.ret(c, 8)
}

/// `0x1bf4e0`: takes up the friend being covered.
fn coverfriend_activate(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1b_f51b => {
            test8(c, c.eax as u8);
            if c.eax as u8 == 0 {
                c.edi = pop(c, m)?;
                c.esi = pop(c, m)?;
                c.ebp = pop(c, m)?;
                low8(&mut c.eax, c.ebx as u8);
                c.ebx = pop(c, m)?;
                return m.ret(c, 8);
            }
            c.edx = m.u32(at(c.esi, 0x3cc))?;
            c.ecx = local(c, m, 0x18)?;
            m.set_u32(at(c.ecx, 0x10), c.edx)?;
            low16(&mut c.eax, word(m, at(c.esi, 0x3d0))?);
            set_word(m, at(c.ecx, 12), c.eax as u16)?;
            low16(&mut c.eax, word(m, at(c.esi, 0x3d2))?);
            cmp16(c, c.eax as u16, 0xffff);
            m.set_u32(at(c.esi, 0x3cc), NONE)?;
            if c.eax as u16 == 0xffff {
                return cover_looks(c, m);
            }
            c.ecx = m.u32(at(c.ecx, 0x10))?;
            c.edx = m.u32(at(c.ebp, 0x44))?;
            c.ecx = offset(c, c.ecx, ACTOR_STRIDE);
            c.ecx = m.u32(at(at(c.ecx, c.edx), 0x18))?;
            let words = [NONE, c.ecx];
            c.edx = logic(c, 0);
            c.ecx = c.edi;
            call(c, m, &words, ACTOR_SPEAK, 0x1b_f570)
        }
        0x1b_f570 => cover_looks(c, m),
        0x1b_f577 => {
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            low8(&mut c.eax, 1);
            c.ebx = pop(c, m)?;
            m.ret(c, 8)
        }
        _ => {
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            c.ebp = m.u32(ACTORS)?;
            c.eax = m.u32(at(c.ebp, 0x44))?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.edi = local(c, m, 0x14)?;
            c.esi = c.edi;
            c.esi = offset(c, c.esi, ACTOR_STRIDE);
            c.ecx = m.u32(at(at(c.esi, c.eax), 0x3cc))?;
            c.esi = add(c, c.esi, c.eax);
            c.eax = logic(c, 0);
            low16(&mut c.eax, word(m, at(c.esi, 0x3d0))?);
            logic(c, 0);
            low8(&mut c.ebx, 0);
            push(c, m, c.eax)?;
            c.eax = c.edi;
            m.call(c, 0x1b_f3f0, 0x1b_f51b)
        }
    }
}

fn cover_looks(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = c.edi;
    m.call(c, 0x1f_86a0, 0x1b_f577)
}

/// `0x1bf7f0`: boards the first free seat of the vehicle's tag, EBX the seat
/// to skip.
fn seat_scan(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    let mut links = 0..MAX_LINKS;
    if pc == 0x1b_f86c {
        test8(c, c.eax as u8);
        if c.eax as u8 != 0 {
            low8(&mut c.eax, 1);
            return seat_scan_return(c, m);
        }
    } else {
        c.ecx = m.u32(OBJECTS)?;
        c.edx = m.u32(at(c.ecx, 0x44))?;
        push(c, m, c.ebp)?;
        c.ebp = local(c, m, 0xc)?;
        c.eax = c.ebp;
        c.eax = logic(c, c.eax & 0xffff);
        c.eax = c.eax.wrapping_mul(3);
        c.eax = m.u32(element(c.edx, c.eax, 4, 8))?;
        c.ecx = m.u32(c.eax)?;
        c.edx = m.u32(TAGS)?;
        c.ecx = logic(c, c.ecx & 0xffff);
        c.ecx = shl(c, c.ecx, 4);
        push(c, m, c.esi)?;
        c.esi = m.u32(at(at(c.ecx, c.edx), 8))?;
        c.ecx = m.u32(at(c.esi, 0x1c8))?;
        push(c, m, c.edi)?;
        logic(c, 0);
        low8(&mut c.eax, 0);
        c.edi = logic(c, 0);
        logic(c, c.ecx);
        if c.ecx as i32 <= 0 {
            return seat_scan_return(c, m);
        }
        if seat_open(c, m)? {
            return board_seat(c, m);
        }
    }
    loop {
        follow(&mut links, c.esi)?;
        c.eax = m.u32(at(c.esi, 0x1c8))?;
        c.edi = inc(c, c.edi);
        c.edx = sx(c.edi as u16);
        cmp(c, c.edx, c.eax);
        if c.edx as i32 >= c.eax as i32 {
            break;
        }
        if seat_open(c, m)? {
            return board_seat(c, m);
        }
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    logic(c, 0);
    low8(&mut c.eax, 0);
    c.ebp = pop(c, m)?;
    m.ret(c, 8)
}

fn seat_open(c: &mut CpuAbi, m: &Guest) -> Result<bool, GuestFault> {
    cmp16(c, c.edi as u16, c.ebx as u16);
    if c.edi as u16 == c.ebx as u16 {
        return Ok(false);
    }
    c.ecx = m.u32(at(c.esi, 0x1cc))?;
    c.eax = sx(c.edi as u16);
    c.eax = imul(c, c.eax, 0xb0);
    c.eax = add(c, c.eax, c.ecx);
    c.ecx = m.u32(c.eax)? >> 11;
    let flag = c.ecx as u8 & 1;
    test8(c, flag);
    if flag == 0 {
        return Ok(false);
    }
    let low = word(m, at(c.eax, 0x3e))?;
    low16(&mut c.eax, low);
    cmp16(c, c.eax as u16, c.ebx as u16);
    if c.eax as u16 == c.ebx as u16 {
        return Ok(true);
    }
    cmp16(c, c.eax as u16, 0xffff);
    Ok(c.eax as u16 == 0xffff)
}

fn board_seat(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = local(c, m, 0x10)?;
    call(c, m, &[0, c.ebp], 0x1b_8eb0, 0x1b_f86c)
}

fn seat_scan_return(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    m.ret(c, 8)
}

/// `0x1c0290`: whether the unit has either turret animation, EAX the actor.
fn turret_animation_check(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    const FIND: u32 = 0x0b_8d30;
    match pc {
        0x1c_02cc => {
            test16(c, c.eax as u16);
            if c.eax as u16 != 0 {
                c.esi = m.u32(at(c.esi, 0x18))?;
                push(c, m, 1)?;
                push(c, m, 0x1100_079a)?;
                push(c, m, c.esi)?;
                logic(c, 0);
                low8(&mut c.ecx, 0);
                return m.call(c, FIND, 0x1c_02e3);
            }
            low8(&mut c.eax, m.u8(at(c.esp, 0xb))?);
            c.ebx = pop(c, m)?;
        }
        0x1c_02e3 => {
            test16(c, c.eax as u16);
            let found = c.eax as u16 != 0;
            low8(&mut c.eax, 1);
            if !found {
                low8(&mut c.eax, m.u8(at(c.esp, 0xb))?);
            }
            c.ebx = pop(c, m)?;
        }
        _ => {
            c.esp = sub(c, c.esp, 0x74);
            c.ecx = m.u32(ACTORS)?;
            c.eax = offset(c, c.eax, ACTOR_STRIDE);
            push(c, m, c.esi)?;
            let actors = m.u32(at(c.ecx, 0x44))?;
            c.eax = add(c, c.eax, actors);
            c.esi = c.eax;
            c.ecx = m.u32(at(c.esi, 0x18))?;
            logic(c, 0);
            low8(&mut c.eax, 0);
            cmp(c, c.ecx, NONE);
            m.set_u8(at(c.esp, 7), 0)?;
            if c.ecx != NONE {
                push(c, m, c.ebx)?;
                push(c, m, 1)?;
                push(c, m, 0x1100_0799)?;
                push(c, m, c.ecx)?;
                logic(c, 0);
                low8(&mut c.ecx, 0);
                c.ebx = at(c.esp, 0x18);
                return m.call(c, FIND, 0x1c_02cc);
            }
        }
    }
    c.esi = pop(c, m)?;
    c.esp = add(c, c.esp, 0x74);
    m.ret(c, 0)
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
            .map_err(|_| anyhow::anyhow!("unknown behaviour decision at {entry:#x}"))?;
        let method = &METHODS[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !method.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate behaviour decision or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, method.len)?) == method.hash,
            "unexpected behaviour decision at {entry:#x}"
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
