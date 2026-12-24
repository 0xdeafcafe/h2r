//! The simulation world's player and actor tables, and the entity database's
//! entry lifecycle: create, delete, reset, seed rotation and data buffers.
//! Each leaves retail's registers and stack writes, and the status flags as
//! they stand at every call and return.
//! See docs/recompiler/emit/lift-pruning.md.

use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, inc_flags, logic_flags, sub_flags};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

use crate::callback_abi::{fnv64, pop, push};

pub(crate) const FEATURE: &str = "host:simulation_record";
pub(crate) const NAME: &str = "Simulation record";

// Globals.
const NEGATIVE_ONE: u32 = 0x45_dc30;
const ALLOCATOR: u32 = 0x4d_87f8;
const MACHINES: u32 = 0x4e_8c20;
const PLAYERS: u32 = 0x4e_8c24;
const GAME_TIME: u32 = 0x51_0c54;

// The world's sixteen players and sixteen actors.
const PLAYER_BASE: u32 = 0x7c;
const PLAYER: u32 = 0x88;
const ACTOR_BASE: u32 = 0x8fc;
const ACTOR: u32 = 0x90;
/// The database holds 1024 entries from `+0x14`.
const ENTRIES: u32 = 0x400;
const ENTRY: u32 = 0x20;
const NONE: u32 = u32::MAX;

const ITERATOR_NEXT: u32 = 0x06_9470;
const DELETE_PLAYER: u32 = 0x06_9580;
const DEACTIVATE_PLAYERS: u32 = 0x06_9610;
const PLAYER_IN_GAME: u32 = 0x06_9640;
const PLAYER_ACTIVE: u32 = 0x06_96d0;
const ACTIVE_MASK: u32 = 0x06_96f0;
const UNIT_INDEX: u32 = 0x06_99a0;
const UPDATE_ACTIVATION: u32 = 0x06_a2e0;
const FIND_BY_MACHINE: u32 = 0x06_a3b0;
const ACKNOWLEDGED_MASK: u32 = 0x06_a480;
const DELETE_PLAYERS: u32 = 0x06_a600;
const CREATE_ACTOR: u32 = 0x06_a690;
const DELETE_ACTORS: u32 = 0x06_a6f0;
const ACTOR_CONTROL: u32 = 0x06_90d0;
const RESET_WORLD: u32 = 0x06_8dc0;
const RESET: u32 = 0x08_a030;
const PENDING_UPDATES: u32 = 0x08_a090;
const CREATE: u32 = 0x08_a110;
const CAPTURE_CREATION: u32 = 0x08_a400;
const DELETION_REQUIREMENTS: u32 = 0x08_aca0;
const MARK_FOR_DELETION: u32 = 0x08_ace0;
const NOTIFY_DELETE: u32 = 0x08_ad20;
const PROMOTE: u32 = 0x08_ad30;
const ROTATE_SEEDS: u32 = 0x08_ad70;
const CREATE_ENTRY: u32 = 0x08_ae80;
const DELETE_ENTRY: u32 = 0x08_aed0;
const ALLOCATE_CREATION: u32 = 0x08_af70;
const ALLOCATE_STATE: u32 = 0x08_b010;

// Retail functions the methods call that are not above.
const MACHINE_IN_SESSION: u32 = 0x08_3bd0;
const CONTROL_ACTOR: u32 = 0x0c_6ef0;
const WORLD_SOUNDS_RESET: u32 = 0x08_9430;
const EVENTS_RESET: u32 = 0x08_9dc0;
const QUEUE_RESET: u32 = 0x06_ab10;
const APPLY_UPDATE: u32 = 0x08_9710;
const OBJECT_OF_UPDATE: u32 = 0x08_9c40;
const ENTITY_OF_OBJECT: u32 = 0x08_9cc0;

type Step = Result<TransferAbi, GuestFault>;
type Done = Result<(), GuestFault>;

struct Method {
    entry: u32,
    len: usize,
    /// FNV-1a of the retail body.
    hash: u64,
    /// The offsets after its calls.
    resumes: &'static [u32],
    /// Runs from `pc`, the entry or a resume, to the next call or return.
    run: fn(u32, &mut CpuAbi, &mut Guest) -> Step,
}

const fn method(
    entry: u32,
    len: usize,
    hash: u64,
    resumes: &'static [u32],
    run: fn(u32, &mut CpuAbi, &mut Guest) -> Step,
) -> Method {
    Method {
        entry,
        len,
        hash,
        resumes,
        run,
    }
}

#[rustfmt::skip]
static METHODS: &[Method] = &[
    method(RESET_WORLD, 82, 0xe94f_59fb_f381_fde0,
        &[0x06_8de2, 0x06_8def, 0x06_8dfd, 0x06_8e04, 0x06_8e11], reset_world),
    method(ACTOR_CONTROL, 64, 0x4672_dd7f_c790_9755, &[], actor_control),
    method(ITERATOR_NEXT, 73, 0x0cac_6888_629a_958a, &[], iterator_next),
    // Retail's extent, with the alignment bytes inside.
    method(DELETE_PLAYER, 141, 0xd21e_78ab_873e_3e9c, &[0x06_95c4, 0x06_9601], delete_player),
    method(DEACTIVATE_PLAYERS, 38, 0x2f33_9f70_12aa_e2c6, &[], deactivate_players),
    method(PLAYER_IN_GAME, 129, 0x6aed_9e43_5493_71d1, &[0x06_96a0], player_in_game),
    method(PLAYER_ACTIVE, 29, 0x15de_a7de_e219_0b25, &[], player_active),
    method(ACTIVE_MASK, 148, 0x2bf1_8d97_db6b_cefc, &[], active_mask),
    method(UNIT_INDEX, 83, 0xa13e_3706_48cf_5e59, &[], unit_index),
    method(UPDATE_ACTIVATION, 199, 0x5468_4fbd_1347_344a, &[0x06_a2f2], update_activation),
    method(FIND_BY_MACHINE, 203, 0x3580_ced6_bd74_2468, &[], find_by_machine),
    method(ACKNOWLEDGED_MASK, 222, 0xd9d8_b87a_8ef1_b7ce,
        &[0x06_a51a, 0x06_a550], acknowledged_mask),
    method(DELETE_PLAYERS, 138, 0x9874_91ff_03e9_0dc2, &[], delete_players),
    method(CREATE_ACTOR, 92, 0xaa4b_f26b_1f70_f051, &[0x06_a6e6], create_actor),
    method(DELETE_ACTORS, 117, 0x22a6_aace_fa86_81af, &[], delete_actors),
    method(RESET, 81, 0x5f67_ff74_f3d4_b67c, &[0x08_a066], reset),
    method(PENDING_UPDATES, 128, 0xfc1b_726f_7da9_c065,
        &[0x08_a0dd, 0x08_a0f4], pending_updates),
    method(CREATE, 254, 0x02e6_de66_7bbc_9d25,
        &[0x08_a13f, 0x08_a156, 0x08_a165, 0x08_a173, 0x08_a19e,
          0x08_a1c8, 0x08_a1d7, 0x08_a1f0, 0x08_a1ff], create),
    method(CAPTURE_CREATION, 91, 0x3c3b_8680_73b5_8b1d,
        &[0x08_a429, 0x08_a440, 0x08_a44b], capture_creation),
    method(DELETION_REQUIREMENTS, 53, 0xd7fa_3f8c_ee45_c9c1, &[], deletion_requirements),
    method(MARK_FOR_DELETION, 56, 0xb916_0daf_29e0_6d71, &[0x08_ad09], mark_for_deletion),
    method(NOTIFY_DELETE, 12, 0xd472_e64c_2204_3408, &[0x08_ad29], notify_delete),
    method(PROMOTE, 49, 0x8b8a_a4ce_19b4_40ab, &[0x08_ad55], promote),
    method(ROTATE_SEEDS, 84, 0x1406_add1_cf60_f502, &[0x08_adba], rotate_seeds),
    method(CREATE_ENTRY, 74, 0x63aa_7b37_336d_05e7, &[], create_entry),
    method(DELETE_ENTRY, 149, 0x6a03_3839_de54_345d,
        &[0x08_af00, 0x08_af10, 0x08_af36, 0x08_af46], delete_entry),
    method(ALLOCATE_CREATION, 148, 0x6a23_1bfa_bb0f_81e0,
        &[0x08_af83, 0x08_af9d, 0x08_afac, 0x08_afb7], allocate_creation),
    method(ALLOCATE_STATE, 144, 0x7449_783b_5274_0a37,
        &[0x08_b021, 0x08_b035, 0x08_b043, 0x08_b04f], allocate_state),
];

fn set_low8(reg: &mut u32, value: u8) {
    *reg = *reg & !0xff | u32::from(value);
}

fn set_low16(reg: &mut u32, value: u16) {
    *reg = *reg & !0xffff | u32::from(value);
}

/// A word, sign-extended.
fn short(mem: &Guest, at: u32) -> Result<u32, GuestFault> {
    Ok(mem.u16(at)? as i16 as u32)
}

/// `test`, `and`, `or` or `xor` of a byte.
fn logic8(cpu: &mut CpuAbi, value: u8) {
    logic_flags(cpu, value as i8 as u32);
}

/// `cmp` of equal operands.
fn equal(cpu: &mut CpuAbi) {
    sub_flags(cpu, 0, 0, 32);
}

fn add(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(cpu, a, b);
    a.wrapping_add(b)
}

/// `dec`, which keeps CF.
fn dec(cpu: &mut CpuAbi, a: u32) -> u32 {
    let carry = cpu.eflags & 1;
    let defined = cpu.eflags_defined & 1;
    sub_flags(cpu, a, 1, 32);
    cpu.eflags = cpu.eflags & !1 | carry;
    cpu.eflags_defined = cpu.eflags_defined & !1 | defined;
    a.wrapping_sub(1)
}

/// `shl` by 1 to 31, which leaves OF undefined past a count of one.
fn shl(cpu: &mut CpuAbi, value: u32, count: u32) -> u32 {
    let result = value << count;
    logic_flags(cpu, result);
    cpu.eflags |= value >> (32 - count) & 1;
    cpu.eflags_defined &= !0x800;
    result
}

/// The stack word `at` bytes above ESP.
fn local(cpu: &CpuAbi, at: u32) -> u32 {
    cpu.esp.wrapping_add(at)
}

/// The stack word `at` bytes above ESP, read.
fn arg(cpu: &CpuAbi, mem: &Guest, at: u32) -> Result<u32, GuestFault> {
    mem.u32(local(cpu, at))
}

fn string_step(cpu: &CpuAbi, width: u32) -> u32 {
    if cpu.eflags & 0x400 != 0 {
        width.wrapping_neg()
    } else {
        width
    }
}

/// `rep movsd`.
fn copy_dwords(cpu: &mut CpuAbi, mem: &mut Guest) -> Done {
    let step = string_step(cpu, 4);
    while cpu.ecx != 0 {
        let value = mem.u32(cpu.esi)?;
        mem.set_u32(cpu.edi, value)?;
        cpu.esi = cpu.esi.wrapping_add(step);
        cpu.edi = cpu.edi.wrapping_add(step);
        cpu.ecx -= 1;
    }
    Ok(())
}

/// `rep stosd` or, `width` one, `rep stosb`.
fn fill(cpu: &mut CpuAbi, mem: &mut Guest, width: u32) -> Done {
    let step = string_step(cpu, width);
    while cpu.ecx != 0 {
        if width == 4 {
            mem.set_u32(cpu.edi, cpu.eax)?;
        } else {
            mem.set_u8(cpu.edi, cpu.eax as u8)?;
        }
        cpu.edi = cpu.edi.wrapping_add(step);
        cpu.ecx -= 1;
    }
    Ok(())
}

/// `repe cmpsd` or `cmpsw` over a non-zero count: whether all matched.
fn matches(cpu: &mut CpuAbi, mem: &Guest, width: u32) -> Result<bool, GuestFault> {
    let step = string_step(cpu, width);
    while cpu.ecx != 0 {
        let read = |at| -> Result<u32, GuestFault> {
            if width == 4 {
                mem.u32(at)
            } else {
                mem.u16(at).map(u32::from)
            }
        };
        let (a, b) = (read(cpu.esi)?, read(cpu.edi)?);
        cpu.esi = cpu.esi.wrapping_add(step);
        cpu.edi = cpu.edi.wrapping_add(step);
        cpu.ecx -= 1;
        sub_flags(cpu, a, b, width * 8);
        if a != b {
            return Ok(false);
        }
    }
    Ok(true)
}

/// ESI an iterator of mask and index, EDI the world, an out pointer on the
/// stack: AL says whether another view of a type in the mask was found.
fn iterator_next(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(cpu.esi.wrapping_add(4))?;
    set_low8(&mut cpu.eax, 0);
    logic_flags(cpu, cpu.ecx);
    if (cpu.ecx as i32) < 0 {
        return mem.ret(cpu, 4);
    }
    push(cpu, mem, cpu.ebx)?;
    loop {
        cpu.ecx = mem.u32(cpu.esi.wrapping_add(4))?;
        sub_flags(cpu, cpu.ecx, 0xf, 32);
        if cpu.ecx as i32 >= 0xf {
            break;
        }
        let slot = cpu
            .edi
            .wrapping_add(cpu.ecx.wrapping_mul(4))
            .wrapping_add(0x40);
        cpu.edx = mem.u32(slot)?;
        cpu.ecx = cpu.ecx.wrapping_add(1);
        mem.set_u32(cpu.esi.wrapping_add(4), cpu.ecx)?;
        if cpu.edx != 0 {
            let kind = mem.u8(cpu.edx.wrapping_add(2))?;
            set_low8(&mut cpu.ecx, kind);
            cpu.ebx = 1u32.wrapping_shl(cpu.ecx);
            let wanted = mem.u32(cpu.esi)? & cpu.ebx;
            logic_flags(cpu, wanted);
            if wanted != 0 {
                cpu.eax = arg(cpu, mem, 8)?;
                mem.set_u32(cpu.eax, cpu.edx)?;
                set_low8(&mut cpu.eax, 1);
                break;
            }
        }
        cpu.ecx = mem.u32(cpu.esi.wrapping_add(4))?;
        logic_flags(cpu, cpu.ecx);
        if (cpu.ecx as i32) < 0 {
            break;
        }
    }
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// EAX a player, ECX the world: empties the slot and clears the player's bit
/// in every view's mask.
fn delete_player(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == DELETE_PLAYER {
        sub_flags(cpu, cpu.esp, 0xc, 32);
        cpu.esp = cpu.esp.wrapping_sub(0xc);
        push(cpu, mem, cpu.ebx)?;
        push(cpu, mem, cpu.ebp)?;
        cpu.eax &= 0xffff;
        cpu.ebp = cpu.eax;
        cpu.eax *= PLAYER;
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, cpu.edi)?;
        cpu.edi = cpu.ecx;
        cpu.eax = cpu.eax.wrapping_add(cpu.edi).wrapping_add(PLAYER_BASE);
        cpu.ecx = 0;
        logic_flags(cpu, 0);
        mem.set_u32(cpu.eax.wrapping_add(0x20), cpu.ecx)?;
        mem.set_u32(local(cpu, 0x18), cpu.ecx)?;
        cpu.ebx = NONE;
        logic_flags(cpu, NONE);
        cpu.ecx = local(cpu, 0x10);
        push(cpu, mem, cpu.ecx)?;
        cpu.esi = local(cpu, 0x18);
        for field in [0, 4, 8] {
            mem.set_u32(cpu.eax.wrapping_add(field), cpu.ebx)?;
        }
        // Views of types 2 and 4.
        mem.set_u32(local(cpu, 0x18), 0x14)?;
        return mem.call(cpu, ITERATOR_NEXT, 0x06_95c4);
    }
    logic8(cpu, cpu.eax as u8);
    if cpu.eax & 0xff != 0 {
        cpu.eax = arg(cpu, mem, 0x10)?;
        let owner = mem.u32(cpu.eax.wrapping_add(0x3c))?;
        sub_flags(cpu, owner, cpu.ebx, 32);
        if owner != cpu.ebx {
            let synced = mem.u8(cpu.eax.wrapping_add(0x75))?;
            set_low8(&mut cpu.ecx, synced);
            logic8(cpu, synced);
            if synced != 0 {
                cpu.ecx = cpu.ebp;
                cpu.edx = !1u32.wrapping_shl(cpu.ecx);
                cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x7c))? & cpu.edx;
                logic_flags(cpu, cpu.ecx);
                mem.set_u32(cpu.eax.wrapping_add(0x7c), cpu.ecx)?;
            }
        }
        cpu.eax = local(cpu, 0x10);
        push(cpu, mem, cpu.eax)?;
        cpu.esi = local(cpu, 0x18);
        return mem.call(cpu, ITERATOR_NEXT, 0x06_9601);
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0xc);
    mem.ret(cpu, 0)
}

/// EAX the world.
fn deactivate_players(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = cpu.eax.wrapping_add(0xa1);
    cpu.ecx = 0x10;
    cpu.edx = NONE;
    while cpu.ecx != 0 {
        if mem.u32(cpu.eax.wrapping_sub(0x25))? != NONE && mem.u8(cpu.eax)? != 0 {
            mem.set_u8(cpu.eax, 0)?;
        }
        cpu.eax = add(cpu, cpu.eax, PLAYER);
        cpu.ecx = dec(cpu, cpu.ecx);
    }
    mem.ret(cpu, 0)
}

/// EAX a player, EDX the world, on the stack its identifier: AL says whether
/// the slot holds it and its machine is in the session.
fn player_in_game(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let mut found = false;
    if pc == PLAYER_IN_GAME {
        cpu.esp = cpu.esp.wrapping_sub(0xc);
        cpu.eax &= 0xffff;
        logic_flags(cpu, cpu.eax);
        push(cpu, mem, cpu.ebx)?;
        set_low8(&mut cpu.ebx, 0);
        sub_flags(cpu, cpu.eax, 0x10, 32);
        if cpu.eax < 0x10 {
            cpu.ecx = cpu.eax * PLAYER;
            cpu.ecx = cpu.ecx.wrapping_add(cpu.edx).wrapping_add(PLAYER_BASE);
            push(cpu, mem, cpu.esi)?;
            let slot = mem.u32(cpu.ecx)?;
            sub_flags(cpu, slot, NONE, 32);
            if slot != NONE {
                cpu.ecx = add(cpu, cpu.ecx, 0xc);
                cpu.esi = mem.u32(cpu.ecx)?;
                mem.set_u32(local(cpu, 8), cpu.esi)?;
                cpu.esi = mem.u32(cpu.ecx.wrapping_add(4))?;
                cpu.ecx = mem.u32(cpu.ecx.wrapping_add(8))?;
                push(cpu, mem, cpu.ebp)?;
                push(cpu, mem, cpu.edi)?;
                mem.set_u32(local(cpu, 0x14), cpu.esi)?;
                cpu.esi = arg(cpu, mem, 0x20)?;
                mem.set_u32(local(cpu, 0x18), cpu.ecx)?;
                cpu.ebp = 0;
                logic_flags(cpu, 0);
                cpu.ecx = 3;
                cpu.edi = local(cpu, 0x10);
                let same = matches(cpu, mem, 4)?;
                cpu.edi = pop(cpu, mem)?;
                cpu.ebp = pop(cpu, mem)?;
                if same {
                    cpu.ecx = arg(cpu, mem, 0x18)?;
                    cpu.edx = mem.u32(cpu.edx)?;
                    push(cpu, mem, cpu.ecx)?;
                    cpu.ecx = cpu.eax;
                    return mem.call(cpu, MACHINE_IN_SESSION, 0x06_96a0);
                }
            }
            cpu.esi = pop(cpu, mem)?;
        }
    } else {
        logic8(cpu, cpu.eax as u8);
        found = cpu.eax & 0xff != 0;
        cpu.esi = pop(cpu, mem)?;
    }
    set_low8(&mut cpu.eax, if found { 1 } else { cpu.ebx as u8 });
    cpu.ebx = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0xc);
    mem.ret(cpu, 4)
}

/// ECX a player, EDX the world.
fn player_active(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = (cpu.ecx & 0xffff) * PLAYER;
    cpu.ecx = cpu.ecx.wrapping_add(cpu.edx).wrapping_add(PLAYER_BASE);
    cpu.edx = mem.u32(cpu.ecx)?;
    set_low8(&mut cpu.eax, 0);
    sub_flags(cpu, cpu.edx, NONE, 32);
    if cpu.edx != NONE {
        let active = mem.u8(cpu.ecx.wrapping_add(0x25))?;
        set_low8(&mut cpu.eax, active);
    }
    mem.ret(cpu, 0)
}

/// EDX the world: EAX the mask of active players.
fn active_mask(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    for saved in [cpu.ebx, cpu.esi, cpu.edi] {
        push(cpu, mem, saved)?;
    }
    cpu.eax = 0;
    cpu.edx = cpu.edx.wrapping_add(0x129);
    for first in (0..16).step_by(4) {
        for lane in 0..4 {
            let flag = cpu.edx.wrapping_add(lane * PLAYER);
            if mem.u32(flag.wrapping_sub(0xad))? != NONE && mem.u8(flag.wrapping_sub(0x88))? != 0 {
                cpu.eax |= 1 << (first + lane);
            }
        }
        cpu.edx = cpu.edx.wrapping_add(4 * PLAYER);
    }
    cpu.ecx = 0x10;
    equal(cpu);
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// ECX a player or, from 16, an actor, EDX the world: EAX its unit or none.
fn unit_index(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = NONE;
    sub_flags(cpu, cpu.ecx, 0x10, 32);
    push(cpu, mem, cpu.esi)?;
    let index = cpu.ecx as i32;
    if index < 0x10 {
        sub_flags(cpu, cpu.ecx, cpu.eax, 32);
        if cpu.ecx != cpu.eax {
            logic_flags(cpu, cpu.ecx);
            if index >= 0 {
                cpu.esi = mem.u32(PLAYERS)?;
                let count = mem.u32(cpu.esi.wrapping_add(0x38))?;
                sub_flags(cpu, cpu.ecx, count, 32);
                if index < count as i32 {
                    cpu.edx = mem.u32(cpu.esi.wrapping_add(0x24))?.wrapping_mul(cpu.ecx);
                    let records = mem.u32(cpu.esi.wrapping_add(0x44))?;
                    cpu.edx = add(cpu, cpu.edx, records);
                    let salt = mem.u16(cpu.edx)?;
                    sub_flags(cpu, u32::from(salt), 0, 16);
                    if salt != 0 {
                        cpu.eax = mem.u32(cpu.edx.wrapping_add(0x2c))?;
                    }
                }
            }
        }
    } else {
        sub_flags(cpu, cpu.ecx, 0x20, 32);
        if index < 0x20 {
            cpu.esi = shl(cpu, cpu.ecx.wrapping_mul(9).wrapping_sub(0x90), 4);
            let at = cpu.esi.wrapping_add(cpu.edx).wrapping_add(ACTOR_BASE);
            let actor = mem.u32(at)?;
            sub_flags(cpu, actor, cpu.eax, 32);
            if actor != cpu.eax {
                cpu.eax = shl(cpu, cpu.ecx.wrapping_mul(9), 4);
                cpu.eax = mem.u32(cpu.eax.wrapping_add(cpu.edx))?;
            }
        }
    }
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// The world on the stack: activates each inactive player whose machine has
/// joined and been acknowledged.
fn update_activation(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == UPDATE_ACTIVATION {
        sub_flags(cpu, cpu.esp, 0x18, 32);
        cpu.esp = cpu.esp.wrapping_sub(0x18);
        for saved in [cpu.ebx, cpu.ebp, cpu.esi] {
            push(cpu, mem, saved)?;
        }
        cpu.esi = arg(cpu, mem, 0x28)?;
        push(cpu, mem, cpu.edi)?;
        cpu.eax = cpu.esi;
        return mem.call(cpu, ACKNOWLEDGED_MASK, 0x06_a2f2);
    }
    cpu.ecx = 0;
    mem.set_u32(local(cpu, 0x18), cpu.eax)?;
    cpu.eax = 0;
    mem.set_u32(local(cpu, 0x10), cpu.ecx)?;
    mem.set_u32(local(cpu, 0x14), cpu.eax)?;
    cpu.edx = cpu.esi.wrapping_add(0xa1);
    let mut first = true;
    loop {
        if !first {
            cpu.esi = arg(cpu, mem, 0x2c)?;
        }
        first = false;
        activate_player(cpu, mem)?;
        cpu.eax = arg(cpu, mem, 0x14)?.wrapping_add(0xb4);
        cpu.ecx = arg(cpu, mem, 0x10)?.wrapping_add(1);
        cpu.edx = cpu.edx.wrapping_add(PLAYER);
        sub_flags(cpu, cpu.eax, 0xb40, 32);
        mem.set_u32(local(cpu, 0x10), cpu.ecx)?;
        mem.set_u32(local(cpu, 0x14), cpu.eax)?;
        if cpu.eax as i32 >= 0xb40 {
            break;
        }
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0x18);
    mem.ret(cpu, 4)
}

/// One slot of [`update_activation`]: EDX its active byte.
fn activate_player(cpu: &mut CpuAbi, mem: &mut Guest) -> Done {
    if mem.u32(cpu.edx.wrapping_sub(0x25))? == NONE || mem.u8(cpu.edx)? != 0 {
        return Ok(());
    }
    cpu.esi = mem.u32(cpu.esi)?;
    cpu.edi = cpu.edx.wrapping_sub(0x19);
    cpu.ebx = mem.u32(cpu.edi)?;
    mem.set_u32(local(cpu, 0x1c), cpu.ebx)?;
    cpu.ebx = mem.u32(cpu.edi.wrapping_add(4))?;
    cpu.edi = mem.u32(cpu.edi.wrapping_add(8))?;
    mem.set_u32(local(cpu, 0x20), cpu.ebx)?;
    cpu.ebx = 1u32.wrapping_shl(cpu.ecx);
    cpu.ecx = mem.u32(cpu.esi.wrapping_add(0x88))?;
    mem.set_u32(local(cpu, 0x24), cpu.edi)?;
    logic_flags(cpu, cpu.ebx & cpu.ecx);
    if cpu.ebx & cpu.ecx == 0 {
        return Ok(());
    }
    cpu.eax = cpu.eax.wrapping_add(cpu.esi).wrapping_add(0x8c);
    cpu.ecx = 3;
    cpu.edi = cpu.eax;
    cpu.esi = local(cpu, 0x1c);
    cpu.ebp = 0;
    logic_flags(cpu, 0);
    if !matches(cpu, mem, 4)? {
        return Ok(());
    }
    let left = mem.u8(cpu.eax.wrapping_add(0xc))?;
    set_low8(&mut cpu.ecx, left);
    logic8(cpu, left);
    if left != 0 {
        return Ok(());
    }
    cpu.eax = arg(cpu, mem, 0x18)?;
    logic_flags(cpu, cpu.eax & cpu.ebx);
    if cpu.eax & cpu.ebx == 0 {
        return Ok(());
    }
    let blocked = mem.u8(cpu.edx.wrapping_sub(1))?;
    set_low8(&mut cpu.eax, blocked);
    logic8(cpu, blocked);
    if blocked == 0 {
        mem.set_u8(cpu.edx, 1)?;
    }
    Ok(())
}

/// The world, a machine identifier and a controller on the stack: EAX the
/// player of that controller, or zero.
fn find_by_machine(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(MACHINES)?;
    sub_flags(cpu, cpu.esp, 0x60, 32);
    cpu.esp = cpu.esp.wrapping_sub(0x60);
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = mem.u32(cpu.ecx.wrapping_add(0x2c))?;
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    cpu.esi = cpu.ecx.wrapping_add(0x30);
    cpu.ecx = 0x18;
    cpu.edi = local(cpu, 0x10);
    copy_dwords(cpu, mem)?;
    cpu.edx = 0;
    cpu.ebx = local(cpu, 0x10);
    let found = loop {
        cpu.ecx = cpu.edx;
        cpu.eax = 1u32.wrapping_shl(cpu.ecx);
        if cpu.ebp & cpu.eax != 0 {
            cpu.esi = arg(cpu, mem, 0x78)?;
            cpu.ecx = 3;
            cpu.edi = cpu.ebx;
            cpu.eax = 0;
            logic_flags(cpu, 0);
            if matches(cpu, mem, 2)? {
                break true;
            }
        }
        cpu.edx += 1;
        cpu.ebx = cpu.ebx.wrapping_add(6);
        if cpu.edx >= 0x10 {
            break false;
        }
    };
    let player = found && machine_player(cpu, mem)?;
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    if !player {
        cpu.eax = 0;
    }
    cpu.ebx = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0x60);
    mem.ret(cpu, 0xc)
}

/// The slot whose player is on machine EDX: leaves it in EAX.
fn machine_player(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    cpu.esi = arg(cpu, mem, 0x74)?;
    cpu.eax = mem.u32(PLAYERS)?;
    cpu.ebx = arg(cpu, mem, 0x7c)?;
    cpu.edi = 0;
    cpu.esi = cpu.esi.wrapping_add(0x80);
    while (cpu.edi as i32) < 0x10 {
        if mem.u32(cpu.esi.wrapping_sub(4))? != NONE {
            cpu.ecx = mem.u32(cpu.esi)? & 0xffff;
            cpu.ebp = mem.u32(cpu.eax.wrapping_add(0x44))?;
            cpu.ecx = (cpu.ecx * 0x21c).wrapping_add(cpu.ebp);
            cpu.ebp = short(mem, cpu.ecx.wrapping_add(0x1a))?;
            if cpu.ebp == cpu.edx {
                cpu.ecx = short(mem, cpu.ecx.wrapping_add(0x1c))?;
                if cpu.ecx == cpu.ebx {
                    cpu.edx = arg(cpu, mem, 0x74)?;
                    cpu.edi *= PLAYER;
                    cpu.eax = cpu.edi.wrapping_add(cpu.edx).wrapping_add(PLAYER_BASE);
                    return Ok(true);
                }
            }
        }
        cpu.edi += 1;
        cpu.esi = cpu.esi.wrapping_add(PLAYER);
    }
    Ok(false)
}

/// EAX the world: EAX the players every ready view has acknowledged.
fn acknowledged_mask(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == ACKNOWLEDGED_MASK {
        sub_flags(cpu, cpu.esp, 0xc, 32);
        cpu.esp = cpu.esp.wrapping_sub(0xc);
        for saved in [cpu.ebx, cpu.ebp, cpu.esi, cpu.edi] {
            push(cpu, mem, saved)?;
        }
        cpu.edi = cpu.eax;
        cpu.ebx = 0;
        cpu.eax = 2;
        cpu.edx = cpu.edi.wrapping_add(0x104);
        cpu.esi = NONE;
        for first in (0..16).step_by(4) {
            for lane in 0..4 {
                let owner = cpu.edx.wrapping_add(lane * PLAYER).wrapping_sub(PLAYER);
                if mem.u32(owner)? != NONE {
                    cpu.ebx |= 1 << (first + lane);
                    cpu.ebp = 1 << (first + lane);
                }
            }
            cpu.eax += 4;
            cpu.edx = cpu.edx.wrapping_add(4 * PLAYER);
        }
        cpu.ecx = 0x10;
        equal(cpu);
        cpu.edx = local(cpu, 0x10);
        push(cpu, mem, cpu.edx)?;
        cpu.esi = local(cpu, 0x18);
        mem.set_u32(local(cpu, 0x18), 0x14)?;
        mem.set_u32(local(cpu, 0x1c), 0)?;
        return mem.call(cpu, ITERATOR_NEXT, 0x06_a51a);
    }
    logic8(cpu, cpu.eax as u8);
    if cpu.eax & 0xff != 0 {
        if pc == 0x06_a51a {
            cpu.ebp = 3;
        }
        cpu.eax = arg(cpu, mem, 0x10)?;
        let kind = mem.u16(cpu.eax.wrapping_add(2))?;
        cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x2c))?;
        let needed = if kind == 2 { 5 } else { cpu.ebp as i32 };
        let ready = cpu.ecx as i32 >= needed;
        set_low8(&mut cpu.ecx, u8::from(ready));
        logic8(cpu, u8::from(ready));
        if ready {
            cpu.ebx &= mem.u32(cpu.eax.wrapping_add(0x7c))?;
            logic_flags(cpu, cpu.ebx);
        }
        cpu.eax = local(cpu, 0x10);
        push(cpu, mem, cpu.eax)?;
        cpu.esi = local(cpu, 0x18);
        return mem.call(cpu, ITERATOR_NEXT, 0x06_a550);
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.eax = cpu.ebx;
    cpu.ebx = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0xc);
    mem.ret(cpu, 0)
}

/// Empties a table of 16 records: each slot whose first word is not none gets
/// three words of none, the third `third`, and a cleared word at `clear`.
fn empty_slots(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    stride: u32,
    third: u32,
    clear: Option<u32>,
) -> Done {
    cpu.ecx = NONE;
    cpu.esi = 4;
    cpu.edx = 0;
    while cpu.esi != 0 {
        for lane in 0..4 {
            let slot = cpu.eax.wrapping_add(lane * stride).wrapping_sub(8);
            if mem.u32(slot)? == NONE {
                continue;
            }
            mem.set_u32(slot, NONE)?;
            mem.set_u32(slot.wrapping_add(4), NONE)?;
            mem.set_u32(slot.wrapping_add(8), third)?;
            if let Some(at) = clear {
                mem.set_u32(slot.wrapping_add(at), 0)?;
            }
        }
        cpu.eax = add(cpu, cpu.eax, 4 * stride);
        cpu.esi = dec(cpu, cpu.esi);
    }
    Ok(())
}

/// EAX the world.
fn delete_players(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.esi)?;
    cpu.eax = cpu.eax.wrapping_add(0x84);
    empty_slots(cpu, mem, PLAYER, NONE, Some(0x20))?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// EAX the world.
fn delete_actors(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.esi)?;
    cpu.eax = cpu.eax.wrapping_add(0x904);
    empty_slots(cpu, mem, ACTOR, 0, None)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// EAX an actor slot or none for a free one, EDX the world, the unit on the
/// stack: EAX the slot.
fn create_actor(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == CREATE_ACTOR {
        push(cpu, mem, cpu.esi)?;
        cpu.esi = cpu.eax;
        sub_flags(cpu, cpu.esi, NONE, 32);
        if cpu.esi == NONE {
            cpu.eax = 0;
            cpu.ecx = cpu.edx.wrapping_add(ACTOR_BASE);
            while mem.u32(cpu.ecx)? != NONE {
                cpu.eax += 1;
                cpu.ecx = cpu.ecx.wrapping_add(ACTOR);
                if cpu.eax >= 0x10 {
                    equal(cpu);
                    cpu.eax = cpu.esi;
                    cpu.esi = pop(cpu, mem)?;
                    return mem.ret(cpu, 4);
                }
            }
            sub_flags(cpu, cpu.eax, NONE, 32);
            cpu.esi = cpu.eax;
        }
        cpu.ecx = arg(cpu, mem, 8)?;
        cpu.eax = shl(cpu, cpu.esi.wrapping_mul(9), 4);
        cpu.eax = cpu.eax.wrapping_add(cpu.edx).wrapping_add(ACTOR_BASE);
        mem.set_u32(cpu.eax.wrapping_add(8), cpu.edx)?;
        cpu.edx = cpu.eax.wrapping_add(0x14);
        mem.set_u32(cpu.eax, cpu.esi)?;
        mem.set_u32(cpu.eax.wrapping_add(4), cpu.ecx)?;
        mem.set_u32(cpu.eax.wrapping_add(0x10), NONE)?;
        return mem.call(cpu, CONTROL_ACTOR, 0x06_a6e6);
    }
    cpu.eax = cpu.esi;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// ECX the world, EDX an actor, on the stack 31 words of control.
fn actor_control(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(cpu.ecx.wrapping_add(8))?;
    for mode in [3, 5] {
        sub_flags(cpu, cpu.eax, mode, 32);
        if cpu.eax == mode {
            return mem.ret(cpu, 4);
        }
    }
    cpu.eax = shl(cpu, cpu.edx.wrapping_mul(9), 4);
    cpu.eax = cpu.eax.wrapping_add(cpu.ecx).wrapping_add(ACTOR_BASE);
    let actor = mem.u32(cpu.eax)?;
    sub_flags(cpu, actor, NONE, 32);
    if actor != NONE {
        cpu.ecx = mem.u32(GAME_TIME)?;
        cpu.edx = mem.u32(cpu.ecx.wrapping_add(8))?;
        push(cpu, mem, cpu.esi)?;
        cpu.esi = arg(cpu, mem, 8)?;
        push(cpu, mem, cpu.edi)?;
        cpu.edi = cpu.eax.wrapping_add(0x14);
        cpu.ecx = 0x1f;
        mem.set_u32(cpu.eax.wrapping_add(0x10), cpu.edx)?;
        copy_dwords(cpu, mem)?;
        cpu.edi = pop(cpu, mem)?;
        cpu.esi = pop(cpu, mem)?;
    }
    mem.ret(cpu, 4)
}

/// ESI the world.
fn reset_world(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        RESET_WORLD => {
            set_low8(&mut cpu.eax, 0);
            for field in [0x25, 0x2c, 0x2e] {
                mem.set_u8(cpu.esi.wrapping_add(field), 0)?;
            }
            cpu.eax = mem.u32(cpu.esi.wrapping_add(8))?;
            sub_flags(cpu, cpu.eax, 4, 32);
            if cpu.eax != 4 {
                sub_flags(cpu, cpu.eax, 5, 32);
                if cpu.eax != 5 {
                    return reset_queue(cpu, mem);
                }
            }
            cpu.eax = mem.u32(cpu.esi.wrapping_add(4))?;
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.eax)?;
            mem.call(cpu, WORLD_SOUNDS_RESET, 0x06_8de2)
        }
        0x06_8de2 => {
            cpu.eax = mem.u32(cpu.esi.wrapping_add(4))?;
            cpu.eax = add(cpu, cpu.eax, 0x2048);
            mem.call(cpu, EVENTS_RESET, 0x06_8def)
        }
        0x06_8def => {
            cpu.ebx = mem.u32(cpu.esi.wrapping_add(4))?;
            cpu.ebx = add(cpu, cpu.ebx, 0x2098);
            mem.call(cpu, RESET, 0x06_8dfd)
        }
        0x06_8dfd => {
            cpu.eax = cpu.esi;
            mem.call(cpu, DELETE_ACTORS, 0x06_8e04)
        }
        0x06_8e04 => {
            cpu.ebx = pop(cpu, mem)?;
            reset_queue(cpu, mem)
        }
        _ => mem.ret(cpu, 0),
    }
}

fn reset_queue(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let mode = mem.u32(cpu.esi.wrapping_add(8))?;
    sub_flags(cpu, mode, 3, 32);
    if mode != 3 {
        return mem.ret(cpu, 0);
    }
    push(cpu, mem, cpu.esi)?;
    mem.call(cpu, QUEUE_RESET, 0x06_8e11)
}

/// EBX the database: deletes every entry, or wipes them if it never started.
fn reset(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let mut resumed = pc != RESET;
    if !resumed {
        let started = mem.u8(cpu.ebx.wrapping_add(4))?;
        set_low8(&mut cpu.eax, started);
        logic8(cpu, started);
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, cpu.edi)?;
        mem.set_u8(cpu.ebx.wrapping_add(5), 1)?;
        if started == 0 {
            cpu.ecx = 0x2000;
            cpu.eax = 0;
            logic_flags(cpu, 0);
            cpu.edi = cpu.ebx.wrapping_add(0x14);
            fill(cpu, mem, 4)?;
        }
        cpu.esi = cpu.ebx.wrapping_add(0x14);
        cpu.edi = ENTRIES;
    }
    loop {
        if !resumed {
            let started = mem.u8(cpu.ebx.wrapping_add(4))?;
            set_low8(&mut cpu.eax, started);
            logic8(cpu, started);
            if started == 0 {
                mem.set_u32(cpu.esi, NONE)?;
                mem.set_u16(cpu.esi.wrapping_add(4), 0xffff)?;
            } else {
                cpu.eax = mem.u32(cpu.esi)?;
                if cpu.eax != NONE {
                    sub_flags(cpu, cpu.eax, NONE, 32);
                    cpu.ecx = cpu.ebx;
                    return mem.call(cpu, DELETE_ENTRY, 0x08_a066);
                }
            }
        }
        resumed = false;
        cpu.esi = add(cpu, cpu.esi, ENTRY);
        cpu.edi = dec(cpu, cpu.edi);
        if cpu.edi == 0 {
            break;
        }
    }
    cpu.edi = pop(cpu, mem)?;
    mem.set_u8(cpu.ebx.wrapping_add(5), 0)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// The database on the stack: applies each entry's pending update.
fn pending_updates(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let mut at = pc;
    if pc == PENDING_UPDATES {
        push(cpu, mem, cpu.ecx)?;
        push(cpu, mem, cpu.ebp)?;
        cpu.ebp = arg(cpu, mem, 0xc)?;
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, cpu.edi)?;
        cpu.esi = cpu.ebp.wrapping_add(0x18);
        mem.set_u32(local(cpu, 0xc), ENTRIES)?;
    }
    loop {
        if at == PENDING_UPDATES && ask_update(cpu, mem)? {
            let target = mem.u32(cpu.eax.wrapping_add(0x50))?;
            return mem.call(cpu, target, 0x08_a0dd);
        }
        if at == 0x08_a0dd {
            logic8(cpu, cpu.eax as u8);
            if cpu.eax & 0xff != 0 {
                cpu.eax = arg(cpu, mem, 0x14)?;
                logic_flags(cpu, cpu.eax);
                if cpu.eax != 0 {
                    cpu.edi = mem.u32(cpu.edi)?;
                    push(cpu, mem, cpu.eax)?;
                    cpu.eax = mem.u32(cpu.ebp.wrapping_add(0xc))?;
                    return mem.call(cpu, APPLY_UPDATE, 0x08_a0f4);
                }
            }
        }
        // A live entry with a pending mask is done with it.
        if at != PENDING_UPDATES || pending(cpu, mem)? {
            mem.set_u32(cpu.esi.wrapping_add(8), 0)?;
        }
        at = PENDING_UPDATES;
        cpu.eax = arg(cpu, mem, 0xc)?;
        cpu.esi = add(cpu, cpu.esi, ENTRY);
        cpu.eax = dec(cpu, cpu.eax);
        mem.set_u32(local(cpu, 0xc), cpu.eax)?;
        if cpu.eax == 0 {
            break;
        }
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// Whether the entry at ESI is live with a pending mask.
fn pending(cpu: &CpuAbi, mem: &Guest) -> Result<bool, GuestFault> {
    Ok(mem.u32(cpu.esi.wrapping_sub(4))? != NONE && mem.u32(cpu.esi.wrapping_add(8))? != 0)
}

/// Sets up the definition's call for a live entry that wants one. EAX is left
/// its vtable.
fn ask_update(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    cpu.eax = mem.u32(cpu.esi.wrapping_sub(4))?;
    cpu.edi = cpu.esi.wrapping_sub(4);
    if cpu.eax == NONE {
        return Ok(false);
    }
    cpu.eax = mem.u32(cpu.esi.wrapping_add(8))?;
    if cpu.eax == 0 {
        return Ok(false);
    }
    let wanted = mem.u8(cpu.esi.wrapping_add(2))?;
    set_low8(&mut cpu.ecx, wanted);
    logic8(cpu, wanted);
    if wanted == 0 {
        return Ok(false);
    }
    cpu.ecx = short(mem, cpu.esi)?;
    cpu.edx = mem.u32(cpu.ebp.wrapping_add(0x10))?;
    cpu.ecx = mem.u32(
        cpu.edx
            .wrapping_add(cpu.ecx.wrapping_mul(4))
            .wrapping_add(4),
    )?;
    cpu.edx = mem.u32(cpu.esi.wrapping_add(0x18))?;
    push(cpu, mem, cpu.edx)?;
    cpu.edx = mem.u32(cpu.esi.wrapping_add(0x14))?;
    push(cpu, mem, cpu.edx)?;
    cpu.edx = local(cpu, 0x1c);
    push(cpu, mem, cpu.edx)?;
    mem.set_u32(local(cpu, 0x20), cpu.eax)?;
    cpu.eax = mem.u32(cpu.ecx)?;
    push(cpu, mem, cpu.edi)?;
    Ok(true)
}

/// A database and an entity type on the stack: EAX the new entry's handle or
/// none, freeing its buffers if it could not be made.
fn create(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        CREATE => {
            cpu.esp = cpu.esp.wrapping_sub(0xc);
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = arg(cpu, mem, 0x18)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = arg(cpu, mem, 0x20)?;
            push(cpu, mem, cpu.edi)?;
            cpu.eax = local(cpu, 0x10);
            push(cpu, mem, cpu.eax)?;
            cpu.ecx = local(cpu, 0x1c);
            cpu.edi = 0;
            push(cpu, mem, cpu.ecx)?;
            cpu.edx = cpu.esi;
            cpu.eax = cpu.ebp;
            cpu.ebx = NONE;
            logic_flags(cpu, NONE);
            mem.set_u32(local(cpu, 0x18), 0)?;
            mem.set_u32(local(cpu, 0x28), 0)?;
            mem.call(cpu, ALLOCATE_CREATION, 0x08_a13f)
        }
        0x08_a13f => {
            logic8(cpu, cpu.eax as u8);
            if cpu.eax & 0xff == 0 {
                return free_first(cpu, mem);
            }
            cpu.edx = local(cpu, 0x20);
            push(cpu, mem, cpu.edx)?;
            cpu.eax = local(cpu, 0x18);
            push(cpu, mem, cpu.eax)?;
            cpu.edx = cpu.esi;
            cpu.eax = cpu.ebp;
            mem.call(cpu, ALLOCATE_STATE, 0x08_a156)
        }
        0x08_a156 => {
            logic8(cpu, cpu.eax as u8);
            if cpu.eax & 0xff == 0 {
                cpu.edi = arg(cpu, mem, 0x20)?;
                return free_first(cpu, mem);
            }
            cpu.esi = mem.u32(cpu.ebp.wrapping_add(0xc))?;
            cpu.edi = NONE;
            logic_flags(cpu, NONE);
            mem.call(cpu, OBJECT_OF_UPDATE, 0x08_a165)
        }
        0x08_a165 => {
            sub_flags(cpu, cpu.eax, NONE, 32);
            if cpu.eax == NONE {
                return enter(cpu, mem);
            }
            cpu.ecx = cpu.eax;
            cpu.edx = cpu.esi;
            mem.call(cpu, ENTITY_OF_OBJECT, 0x08_a173)
        }
        0x08_a173 => {
            cpu.edi = cpu.eax;
            enter(cpu, mem)
        }
        0x08_a19e => {
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            cpu.ebp = pop(cpu, mem)?;
            leave_create(cpu, mem)
        }
        0x08_a1c8 => release(cpu, mem, cpu.ebp, 0x08_a1d7),
        0x08_a1d7 => {
            dec_count(cpu, mem)?;
            free_second(cpu, mem)
        }
        0x08_a1f0 => release(cpu, mem, cpu.edi, 0x08_a1ff),
        _ => {
            dec_count(cpu, mem)?;
            finish_create(cpu, mem)
        }
    }
}

/// Fills the entry for index EDI, if there is one.
fn enter(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    sub_flags(cpu, cpu.edi, NONE, 32);
    cpu.ebx = cpu.edi;
    if cpu.edi == NONE {
        cpu.edi = arg(cpu, mem, 0x20)?;
        return free_first(cpu, mem);
    }
    cpu.ecx = arg(cpu, mem, 0x20)?;
    cpu.edx = arg(cpu, mem, 0x14)?;
    cpu.eax = arg(cpu, mem, 0x10)?;
    push(cpu, mem, cpu.ecx)?;
    cpu.ecx = arg(cpu, mem, 0x1c)?;
    push(cpu, mem, cpu.edx)?;
    cpu.edx = arg(cpu, mem, 0x2c)?;
    push(cpu, mem, cpu.eax)?;
    push(cpu, mem, cpu.ecx)?;
    push(cpu, mem, cpu.edx)?;
    cpu.ecx = cpu.edi;
    cpu.edx = cpu.ebp;
    mem.call(cpu, CREATE_ENTRY, 0x08_a19e)
}

/// Frees the creation data, then the state data at EDI.
fn free_first(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ebp = arg(cpu, mem, 0x10)?;
    logic_flags(cpu, cpu.ebp);
    if cpu.ebp == 0 {
        return free_second(cpu, mem);
    }
    ask_release(cpu, mem, cpu.ebp, 0x24, 0x08_a1c8)
}

fn free_second(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    logic_flags(cpu, cpu.edi);
    if cpu.edi == 0 {
        return finish_create(cpu, mem);
    }
    ask_release(cpu, mem, cpu.edi, 0x24, 0x08_a1f0)
}

/// The allocator's size query before a free, answered at `esp + scratch`.
fn ask_release(cpu: &mut CpuAbi, mem: &mut Guest, buffer: u32, scratch: u32, resume: u32) -> Step {
    cpu.eax = mem.u32(ALLOCATOR)?;
    cpu.ecx = mem.u32(cpu.eax)?;
    cpu.edx = mem.u32(cpu.ecx)?;
    cpu.eax = local(cpu, scratch);
    push(cpu, mem, cpu.eax)?;
    push(cpu, mem, buffer)?;
    let target = mem.u32(cpu.edx.wrapping_add(4))?;
    mem.call(cpu, target, resume)
}

/// The free itself.
fn release(cpu: &mut CpuAbi, mem: &mut Guest, buffer: u32, resume: u32) -> Step {
    cpu.esi = mem.u32(ALLOCATOR)?;
    cpu.ecx = mem.u32(cpu.esi)?;
    cpu.edx = mem.u32(cpu.ecx)?;
    push(cpu, mem, NONE)?;
    push(cpu, mem, buffer)?;
    let target = mem.u32(cpu.edx)?;
    mem.call(cpu, target, resume)
}

/// `dec` of the allocator's live count at ESI.
fn dec_count(cpu: &mut CpuAbi, mem: &mut Guest) -> Done {
    let at = cpu.esi.wrapping_add(4);
    let count = mem.u32(at)?;
    mem.set_u32(at, dec(cpu, count))
}

fn finish_create(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    leave_create(cpu, mem)
}

fn leave_create(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = cpu.ebx;
    cpu.ebx = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0xc);
    mem.ret(cpu, 8)
}

/// EAX a handle, ECX the database: fills the entry's creation data and mask.
fn capture_creation(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        CAPTURE_CREATION => {
            cpu.eax &= 0x3ff;
            push(cpu, mem, cpu.esi)?;
            cpu.eax = shl(cpu, cpu.eax, 5);
            cpu.esi = cpu.eax.wrapping_add(cpu.ecx).wrapping_add(0x14);
            cpu.eax = short(mem, cpu.esi.wrapping_add(4))?;
            cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0x10))?;
            push(cpu, mem, cpu.edi)?;
            let slot = cpu
                .ecx
                .wrapping_add(cpu.eax.wrapping_mul(4))
                .wrapping_add(4);
            cpu.edi = mem.u32(slot)?;
            cpu.eax = mem.u32(cpu.esi.wrapping_add(0x14))?;
            cpu.ecx = mem.u32(cpu.esi.wrapping_add(0x10))?;
            cpu.edx = mem.u32(cpu.edi)?;
            for value in [cpu.eax, cpu.ecx, cpu.esi] {
                push(cpu, mem, value)?;
            }
            cpu.ecx = cpu.edi;
            let target = mem.u32(cpu.edx.wrapping_add(0x48))?;
            mem.call(cpu, target, 0x08_a429)
        }
        0x08_a429 => {
            cpu.eax = mem.u32(cpu.esi.wrapping_add(0x1c))?;
            cpu.ecx = mem.u32(cpu.esi.wrapping_add(0x18))?;
            cpu.edx = mem.u32(cpu.edi)?;
            push(cpu, mem, cpu.eax)?;
            cpu.eax = mem.u32(cpu.esi.wrapping_add(0x14))?;
            push(cpu, mem, cpu.ecx)?;
            cpu.ecx = mem.u32(cpu.esi.wrapping_add(0x10))?;
            push(cpu, mem, cpu.eax)?;
            push(cpu, mem, cpu.ecx)?;
            cpu.ecx = cpu.edi;
            let target = mem.u32(cpu.edx.wrapping_add(0x4c))?;
            mem.call(cpu, target, 0x08_a440)
        }
        0x08_a440 => {
            mem.set_u8(cpu.esi.wrapping_add(6), 1)?;
            cpu.edx = mem.u32(cpu.edi)?;
            cpu.ecx = cpu.edi;
            let target = mem.u32(cpu.edx.wrapping_add(0x10))?;
            mem.call(cpu, target, 0x08_a44b)
        }
        _ => {
            cpu.ecx = cpu.eax;
            cpu.edx = 1u32.wrapping_shl(cpu.ecx);
            // A count of zero leaves the callee's carry.
            if cpu.ecx & 31 != 0 {
                cpu.eflags &= !1;
                cpu.eflags_defined |= 1;
            }
            cpu.edi = pop(cpu, mem)?;
            cpu.edx = dec(cpu, cpu.edx);
            mem.set_u32(cpu.esi.wrapping_add(0xc), cpu.edx)?;
            cpu.esi = pop(cpu, mem)?;
            mem.ret(cpu, 0)
        }
    }
}

/// ECX the database, a handle, a word and an out pointer on the stack.
fn deletion_requirements(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = (arg(cpu, mem, 4)? & 0x3ff) << 5;
    let priority = mem.u8(cpu.eax.wrapping_add(cpu.ecx).wrapping_add(0x1b))?;
    set_low8(&mut cpu.edx, priority);
    logic8(cpu, priority);
    if priority as i8 > 0 {
        cpu.ecx = arg(cpu, mem, 0xc)?;
        cpu.xmm[0] = [0; 16];
        mem.set_u32(cpu.ecx, 0)?;
    } else {
        cpu.edx = arg(cpu, mem, 0xc)?;
        let value = mem.u32(NEGATIVE_ONE)?;
        cpu.xmm[0] = u128::from(value).to_le_bytes();
        mem.set_u32(cpu.edx, value)?;
    }
    mem.ret(cpu, 0xc)
}

/// ECX the database, a handle on the stack.
fn mark_for_deletion(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == MARK_FOR_DELETION {
        cpu.eax = (arg(cpu, mem, 4)? & 0x3ff) << 5;
        push(cpu, mem, cpu.esi)?;
        cpu.esi = cpu.eax.wrapping_add(cpu.ecx).wrapping_add(0x14);
        let captured = mem.u8(cpu.esi.wrapping_add(6))?;
        set_low8(&mut cpu.eax, captured);
        logic8(cpu, captured);
        if captured != 0 {
            cpu.edx = short(mem, cpu.esi.wrapping_add(4))?;
            cpu.eax = mem.u32(cpu.ecx.wrapping_add(0x10))?;
            let slot = cpu
                .eax
                .wrapping_add(cpu.edx.wrapping_mul(4))
                .wrapping_add(4);
            cpu.ecx = mem.u32(slot)?;
            cpu.edx = mem.u32(cpu.ecx)?;
            push(cpu, mem, cpu.esi)?;
            let target = mem.u32(cpu.edx.wrapping_add(0x60))?;
            return mem.call(cpu, target, 0x08_ad09);
        }
    } else {
        mem.set_u8(cpu.esi.wrapping_add(6), 0)?;
        mem.set_u32(cpu.esi.wrapping_add(0xc), 0)?;
    }
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// A handle on the stack, ECX the database.
fn notify_delete(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == NOTIFY_DELETE {
        cpu.eax = arg(cpu, mem, 4)?;
        return mem.call(cpu, DELETE_ENTRY, 0x08_ad29);
    }
    mem.ret(cpu, 4)
}

/// ECX the database, a handle on the stack: AL the definition's answer.
fn promote(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == PROMOTE {
        cpu.eax = (arg(cpu, mem, 4)? & 0x3ff) << 5;
        let at = cpu.eax.wrapping_add(cpu.ecx);
        cpu.edx = short(mem, at.wrapping_add(0x18))?;
        cpu.eax = at.wrapping_add(0x14);
        cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0x10))?;
        let slot = cpu
            .ecx
            .wrapping_add(cpu.edx.wrapping_mul(4))
            .wrapping_add(4);
        cpu.ecx = mem.u32(slot)?;
        cpu.edx = mem.u32(cpu.ecx)?;
        push(cpu, mem, cpu.ebx)?;
        push(cpu, mem, cpu.eax)?;
        set_low8(&mut cpu.ebx, 0);
        logic_flags(cpu, 0);
        let target = mem.u32(cpu.edx.wrapping_add(0x64))?;
        return mem.call(cpu, target, 0x08_ad55);
    }
    logic8(cpu, cpu.eax as u8);
    let answer = if cpu.eax & 0xff != 0 {
        1
    } else {
        cpu.ebx as u8
    };
    set_low8(&mut cpu.eax, answer);
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// ECX the database: advances the four-bit seed in every live handle.
fn rotate_seeds(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let mut resumed = pc != ROTATE_SEEDS;
    if !resumed {
        for saved in [cpu.ebp, cpu.esi, cpu.edi] {
            push(cpu, mem, saved)?;
        }
        cpu.edi = cpu.ecx;
        cpu.esi = cpu.edi.wrapping_add(0x14);
        cpu.ebp = ENTRIES;
    }
    loop {
        if !resumed {
            cpu.eax = mem.u32(cpu.esi)?;
            if cpu.eax != NONE {
                cpu.ecx = short(mem, cpu.esi.wrapping_add(4))?;
                cpu.edx = mem.u32(cpu.edi.wrapping_add(0x10))?;
                let slot = cpu
                    .edx
                    .wrapping_add(cpu.ecx.wrapping_mul(4))
                    .wrapping_add(4);
                cpu.ecx = mem.u32(slot)?;
                let seed = ((cpu.eax >> 28) + 1) & 0xf;
                cpu.eax &= 0x3ff;
                cpu.edx = seed << 28 | cpu.eax;
                logic_flags(cpu, cpu.edx);
                mem.set_u32(cpu.esi, cpu.edx)?;
                cpu.eax = mem.u32(cpu.ecx)?;
                push(cpu, mem, cpu.esi)?;
                let target = mem.u32(cpu.eax.wrapping_add(0x54))?;
                return mem.call(cpu, target, 0x08_adba);
            }
        }
        resumed = false;
        cpu.esi = add(cpu, cpu.esi, ENTRY);
        cpu.ebp = dec(cpu, cpu.ebp);
        if cpu.ebp == 0 {
            break;
        }
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// ECX a handle, EDX the database, the type and both buffers on the stack.
fn create_entry(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = (cpu.ecx & 0x3ff) << 5;
    cpu.eax = cpu.eax.wrapping_add(cpu.edx).wrapping_add(0x14);
    let entry = cpu.eax;
    cpu.edx = arg(cpu, mem, 8)?;
    mem.set_u32(entry, cpu.ecx)?;
    let kind = mem.u16(local(cpu, 4))?;
    set_low16(&mut cpu.ecx, kind);
    mem.set_u16(entry.wrapping_add(4), kind)?;
    cpu.ecx = 0;
    logic_flags(cpu, 0);
    mem.set_u8(entry.wrapping_add(6), 0)?;
    mem.set_u32(entry.wrapping_add(0xc), 0)?;
    mem.set_u8(entry.wrapping_add(7), 0)?;
    cpu.ecx = arg(cpu, mem, 0xc)?;
    mem.set_u32(entry.wrapping_add(0x10), cpu.edx)?;
    cpu.edx = arg(cpu, mem, 0x10)?;
    mem.set_u32(entry.wrapping_add(0x14), cpu.ecx)?;
    cpu.ecx = arg(cpu, mem, 0x14)?;
    mem.set_u32(entry.wrapping_add(8), NONE)?;
    mem.set_u32(entry.wrapping_add(0x18), cpu.edx)?;
    mem.set_u32(entry.wrapping_add(0x1c), cpu.ecx)?;
    mem.ret(cpu, 0x14)
}

/// EAX a handle, ECX the database: frees the entry's buffers and empties it.
fn delete_entry(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        DELETE_ENTRY => {
            push(cpu, mem, cpu.ecx)?;
            let resetting = mem.u8(cpu.ecx.wrapping_add(5))?;
            set_low8(&mut cpu.edx, resetting);
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.ebp)?;
            cpu.eax &= 0x3ff;
            push(cpu, mem, cpu.esi)?;
            cpu.eax <<= 5;
            cpu.esi = mem.u32(cpu.eax.wrapping_add(cpu.ecx).wrapping_add(0x28))?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = cpu.eax.wrapping_add(cpu.ecx).wrapping_add(0x14);
            cpu.ebx = 0;
            sub_flags(cpu, cpu.esi, 0, 32);
            if cpu.esi != 0 {
                return ask_release(cpu, mem, cpu.esi, 0x10, 0x08_af00);
            }
            delete_state(cpu, mem)
        }
        0x08_af00 => free_block(cpu, mem, 0x08_af10),
        0x08_af36 => free_block(cpu, mem, 0x08_af46),
        0x08_af10 => {
            freed(cpu, mem)?;
            mem.set_u32(cpu.edi.wrapping_add(0x14), cpu.ebx)?;
            mem.set_u32(cpu.edi.wrapping_add(0x10), cpu.ebx)?;
            delete_state(cpu, mem)
        }
        _ => {
            freed(cpu, mem)?;
            mem.set_u32(cpu.edi.wrapping_add(0x1c), cpu.ebx)?;
            mem.set_u32(cpu.edi.wrapping_add(0x18), cpu.ebx)?;
            empty_entry(cpu, mem)
        }
    }
}

/// The free in [`delete_entry`], which keeps the allocator in EBP.
fn free_block(cpu: &mut CpuAbi, mem: &mut Guest, resume: u32) -> Step {
    cpu.eax = mem.u32(ALLOCATOR)?;
    cpu.ecx = mem.u32(cpu.eax)?;
    cpu.edx = mem.u32(cpu.ecx)?;
    push(cpu, mem, NONE)?;
    push(cpu, mem, cpu.esi)?;
    cpu.ebp = cpu.eax;
    let target = mem.u32(cpu.edx)?;
    mem.call(cpu, target, resume)
}

fn freed(cpu: &mut CpuAbi, mem: &mut Guest) -> Done {
    sub_flags(cpu, cpu.esi, cpu.ebx, 32);
    if cpu.esi != cpu.ebx {
        let at = cpu.ebp.wrapping_add(4);
        let count = mem.u32(at)?;
        mem.set_u32(at, dec(cpu, count))?;
    }
    Ok(())
}

fn delete_state(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esi = mem.u32(cpu.edi.wrapping_add(0x1c))?;
    sub_flags(cpu, cpu.esi, cpu.ebx, 32);
    if cpu.esi == cpu.ebx {
        return empty_entry(cpu, mem);
    }
    ask_release(cpu, mem, cpu.esi, 0x10, 0x08_af36)
}

fn empty_entry(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    mem.set_u32(cpu.edi, NONE)?;
    mem.set_u16(cpu.edi.wrapping_add(4), 0xffff)?;
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// Asks the definition of type EDX in database EAX for a buffer size.
fn ask_size(cpu: &mut CpuAbi, mem: &Guest) -> Done {
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x10))?;
    let slot = cpu
        .ecx
        .wrapping_add(cpu.edx.wrapping_mul(4))
        .wrapping_add(4);
    cpu.ecx = mem.u32(slot)?;
    cpu.eax = mem.u32(cpu.ecx)?;
    Ok(())
}

/// Zeroes ECX bytes at EDI, words first, keeping the count in `spare`.
fn zero(cpu: &mut CpuAbi, mem: &mut Guest, spare: fn(&mut CpuAbi) -> &mut u32) -> Done {
    let count = cpu.ecx;
    *spare(cpu) = count;
    cpu.ecx >>= 2;
    cpu.eax = 0;
    logic_flags(cpu, 0);
    fill(cpu, mem, 4)?;
    cpu.ecx = *spare(cpu) & 3;
    logic_flags(cpu, cpu.ecx);
    fill(cpu, mem, 1)
}

/// `[allocator]->allocate(ESI, 0, 0)` through the object at `[holder]`.
fn allocate(cpu: &mut CpuAbi, mem: &mut Guest, values: [u32; 3], holder: u32, resume: u32) -> Step {
    cpu.ecx = mem.u32(holder)?;
    cpu.edx = mem.u32(cpu.ecx)?;
    for value in values {
        push(cpu, mem, value)?;
    }
    let target = mem.u32(cpu.edx.wrapping_add(0x14))?;
    mem.call(cpu, target, resume)
}

/// The allocator's out-of-memory handler before a second try.
fn reclaim(cpu: &mut CpuAbi, mem: &mut Guest, holder: u32, got: u32, resume: u32) -> Step {
    cpu.ecx = mem.u32(holder)?;
    cpu.eax = mem.u32(cpu.ecx)?;
    push(cpu, mem, got)?;
    let target = mem.u32(cpu.eax.wrapping_add(0x28))?;
    mem.call(cpu, target, resume)
}

/// EAX the database, EDX a type, size and buffer out pointers on the stack:
/// AL says whether the creation data was allocated, or needs none.
fn allocate_creation(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        ALLOCATE_CREATION => {
            ask_size(cpu, mem)?;
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.ebp)?;
            push(cpu, mem, cpu.esi)?;
            cpu.ebp = 0;
            logic_flags(cpu, 0);
            set_low8(&mut cpu.ebx, 1);
            let target = mem.u32(cpu.eax.wrapping_add(0xc))?;
            mem.call(cpu, target, 0x08_af83)
        }
        0x08_af83 => {
            cpu.esi = cpu.eax;
            logic_flags(cpu, cpu.esi);
            if cpu.esi as i32 <= 0 {
                return leave_creation(cpu, mem);
            }
            cpu.ebp = mem.u32(ALLOCATOR)?;
            cpu.ecx = mem.u32(cpu.ebp)?;
            cpu.edx = mem.u32(cpu.ecx)?;
            push(cpu, mem, cpu.edi)?;
            for value in [0, 0, cpu.esi] {
                push(cpu, mem, value)?;
            }
            let target = mem.u32(cpu.edx.wrapping_add(0x14))?;
            mem.call(cpu, target, 0x08_af9d)
        }
        0x08_af9d => {
            cpu.edi = cpu.eax;
            logic_flags(cpu, cpu.edi);
            if cpu.edi == 0 {
                return reclaim(cpu, mem, cpu.ebp, cpu.edi, 0x08_afac);
            }
            created(cpu, mem)
        }
        0x08_afac => {
            let values = [cpu.edi, cpu.edi, cpu.esi];
            allocate(cpu, mem, values, cpu.ebp, 0x08_afb7)
        }
        _ => {
            cpu.edi = cpu.eax;
            logic_flags(cpu, cpu.edi);
            if cpu.edi == 0 {
                return clear_creation(cpu, mem);
            }
            created(cpu, mem)
        }
    }
}

fn created(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let at = cpu.ebp.wrapping_add(4);
    let count = mem.u32(at)?;
    inc_flags(cpu, count);
    mem.set_u32(at, count.wrapping_add(1))?;
    clear_creation(cpu, mem)
}

fn clear_creation(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    logic_flags(cpu, cpu.edi);
    cpu.ebp = cpu.edi;
    if cpu.edi == 0 {
        set_low8(&mut cpu.ebx, 0);
        logic_flags(cpu, 0);
        cpu.edi = pop(cpu, mem)?;
        return leave_creation(cpu, mem);
    }
    cpu.ecx = cpu.esi;
    zero(cpu, mem, |cpu| &mut cpu.edx)?;
    cpu.eax = arg(cpu, mem, 0x14)?;
    cpu.ecx = arg(cpu, mem, 0x18)?;
    cpu.edi = pop(cpu, mem)?;
    mem.set_u32(cpu.eax, cpu.esi)?;
    cpu.esi = pop(cpu, mem)?;
    mem.set_u32(cpu.ecx, cpu.ebp)?;
    finish_allocation(cpu, mem)
}

fn leave_creation(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = arg(cpu, mem, 0x10)?;
    cpu.ecx = arg(cpu, mem, 0x14)?;
    mem.set_u32(cpu.eax, cpu.esi)?;
    cpu.esi = pop(cpu, mem)?;
    mem.set_u32(cpu.ecx, cpu.ebp)?;
    finish_allocation(cpu, mem)
}

fn finish_allocation(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ebp = pop(cpu, mem)?;
    set_low8(&mut cpu.eax, cpu.ebx as u8);
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

/// As [`allocate_creation`], for the state data, which is always allocated.
fn allocate_state(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        ALLOCATE_STATE => {
            ask_size(cpu, mem)?;
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            set_low8(&mut cpu.ebx, 1);
            let target = mem.u32(cpu.eax.wrapping_add(8))?;
            mem.call(cpu, target, 0x08_b021)
        }
        0x08_b021 => {
            cpu.edi = mem.u32(ALLOCATOR)?;
            cpu.ecx = mem.u32(cpu.edi)?;
            cpu.edx = mem.u32(cpu.ecx)?;
            push(cpu, mem, 0)?;
            cpu.esi = cpu.eax;
            push(cpu, mem, 0)?;
            push(cpu, mem, cpu.esi)?;
            let target = mem.u32(cpu.edx.wrapping_add(0x14))?;
            mem.call(cpu, target, 0x08_b035)
        }
        0x08_b035 => {
            cpu.edx = cpu.eax;
            logic_flags(cpu, cpu.edx);
            if cpu.edx == 0 {
                return reclaim(cpu, mem, cpu.edi, cpu.edx, 0x08_b043);
            }
            zero_state(cpu, mem)
        }
        0x08_b043 => allocate(cpu, mem, [0, 0, cpu.esi], cpu.edi, 0x08_b04f),
        _ => {
            cpu.edx = cpu.eax;
            logic_flags(cpu, cpu.edx);
            if cpu.edx == 0 {
                return no_state(cpu, mem);
            }
            zero_state(cpu, mem)
        }
    }
}

fn zero_state(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let at = cpu.edi.wrapping_add(4);
    cpu.ecx = mem.u32(at)?.wrapping_add(1);
    logic_flags(cpu, cpu.edx);
    mem.set_u32(at, cpu.ecx)?;
    push(cpu, mem, cpu.ebp)?;
    cpu.ecx = cpu.esi;
    cpu.edi = cpu.edx;
    zero(cpu, mem, |cpu| &mut cpu.ebp)?;
    cpu.eax = arg(cpu, mem, 0x14)?;
    cpu.ecx = arg(cpu, mem, 0x18)?;
    cpu.ebp = pop(cpu, mem)?;
    mem.set_u32(cpu.eax, cpu.esi)?;
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    set_low8(&mut cpu.eax, cpu.ebx as u8);
    mem.set_u32(cpu.ecx, cpu.edx)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

fn no_state(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = arg(cpu, mem, 0x10)?;
    cpu.ecx = arg(cpu, mem, 0x14)?;
    mem.set_u32(cpu.eax, cpu.esi)?;
    cpu.edi = pop(cpu, mem)?;
    set_low8(&mut cpu.ebx, 0);
    logic_flags(cpu, 0);
    cpu.esi = pop(cpu, mem)?;
    set_low8(&mut cpu.eax, 0);
    mem.set_u32(cpu.ecx, cpu.edx)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    METHODS.iter().map(|m| m.entry)
}

/// The callees the lift must keep. Definition and allocator calls are
/// through vtables.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    [
        MACHINE_IN_SESSION,
        CONTROL_ACTOR,
        WORLD_SOUNDS_RESET,
        EVENTS_RESET,
        QUEUE_RESET,
        APPLY_UPDATE,
        OBJECT_OF_UPDATE,
        ENTITY_OF_OBJECT,
    ]
    .into_iter()
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|root| root.feature == FEATURE) {
        let entry = root.entry;
        let method = METHODS
            .iter()
            .find(|m| m.entry == entry)
            .ok_or_else(|| anyhow::anyhow!("unknown simulation record at {entry:#x}"))?;
        ensure!(
            dispatch.override_name(entry).is_none()
                && method
                    .resumes
                    .iter()
                    .all(|&pc| !dispatch.resume_claimed(pc)),
            "duplicate simulation record or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, method.len)?) == method.hash,
            "unexpected simulation record at {entry:#x}"
        );
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            (method.run)(method.entry, cpu, &mut ctx.memory())
        });
        if !method.resumes.is_empty() {
            dispatch.implement_resumes(entry, method.resumes, move |cpu, ctx, pc| {
                (method.run)(pc, cpu, &mut ctx.memory())
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
