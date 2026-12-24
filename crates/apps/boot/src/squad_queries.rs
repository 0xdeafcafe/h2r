//! AI squads and squad groups: walking the group tree, building it for a new
//! map, the group and area iterators, starting locations and order changes.
//! Each leaves retail's registers and stack writes, and the status flags as
//! they stand at every call, jump and return.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{fnv64 as fnv1a, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, logic_flags, sub_flags};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:squad_query";
pub(crate) const NAME: &str = "Squad query";

// Globals. The pools keep their records at `+0x44`.
const OBJECTS: u32 = 0x4e_0300;
const SCENARIO: u32 = 0x4e_0350;
const AI: u32 = 0x4f_55d0;
const ACTORS: u32 = 0x4f_55f0;
const GAME_TIME: u32 = 0x51_0c54;
const SQUADS: u32 = 0x51_e9d8;
const GROUPS: u32 = 0x51_e9dc;
/// A pointer to the zero vector.
const ORIGIN: u32 = 0x46_8788;

const SQUAD: u32 = 0x98;
const GROUP: u32 = 0x38;
const ACTOR: u32 = 0x888;
const NONE: u32 = u32::MAX;

const BUILD_HIERARCHY: u32 = 0x20_09d0;
const INIT_LOCATION: u32 = 0x20_0e60;
const EMITTER_OBJECT: u32 = 0x20_1330;
const EMITTER_USABLE: u32 = 0x20_13c0;
const LOCATION_USABLE: u32 = 0x20_1400;
const MARK_UNUSABLE: u32 = 0x20_1460;
const CHANGE_VEHICLE_SQUAD: u32 = 0x20_1ad0;
const CLUSTER_TEST: u32 = 0x20_2310;
const GROUP_ACTIVATE: u32 = 0x20_2420;
const GROUP_CHANGE_ORDER: u32 = 0x20_2e30;
const SET_ORDERS: u32 = 0x20_3120;
const ARRIVED: u32 = 0x20_3240;
const IN_VEHICLES: u32 = 0x20_32b0;
const ACTOR_NEXT: u32 = 0x20_4d70;
const GROUP_ITERATOR: u32 = 0x20_4db0;
const GROUP_NEXT: u32 = 0x20_4e10;
const ADD_LEAF: u32 = 0x20_5280;
const ANCESTOR: u32 = 0x20_52d0;

// Retail functions the methods still call.
const ITERATOR_NEXT: u32 = 0x0b_aeb0;
const OBJECT_EMITTER: u32 = 0x0b_7a40;
const CLUSTER_BIT: u32 = 0x1e_12b0;
const LEAVE_SQUAD: u32 = 0x20_1a50;
const SQUAD_CHANGE_ORDER: u32 = 0x20_2e90;
const ORDER_CHANGED: u32 = 0x29_1740;

type Step = Result<TransferAbi, GuestFault>;
type Done = Result<(), GuestFault>;

struct Method {
    entry: u32,
    len: usize,
    /// FNV-1a of the retail body.
    hash: u64,
    /// The offsets after its calls.
    resumes: &'static [u32],
    /// Runs from `pc`, the entry or a resume, to the next call or exit.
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
    method(BUILD_HIERARCHY, 343, 0x5429_8143_54e7_ae34, &[0x20_0b13], build_hierarchy),
    method(INIT_LOCATION, 113, 0x6f1d_729d_2abd_0fb4, &[], init_location),
    method(EMITTER_OBJECT, 129, 0x0689_6445_b9c7_bfa2,
        &[0x20_1361, 0x20_1380, 0x20_1399], emitter_object),
    method(EMITTER_USABLE, 58, 0xb87c_1717_2f17_ce8e, &[], emitter_usable),
    method(LOCATION_USABLE, 85, 0x9f42_a4e6_1ece_a64a, &[0x20_1442], location_usable),
    method(MARK_UNUSABLE, 177, 0xf854_18ff_2e6a_6961, &[0x20_14ab], mark_unusable),
    method(CHANGE_VEHICLE_SQUAD, 145, 0x8914_7ca1_8a9f_6a87, &[0x20_1b02], change_vehicle_squad),
    method(CLUSTER_TEST, 92, 0x000d_f534_43f8_3e38, &[0x20_235b], cluster_test),
    method(GROUP_ACTIVATE, 158, 0x401d_1a47_aba7_2b92, &[0x20_244d], group_activate),
    method(GROUP_CHANGE_ORDER, 81, 0xf94f_3683_56f2_bbcb, &[], group_change_order),
    method(SET_ORDERS, 273, 0xf37e_eeee_d936_27ca,
        &[0x20_3184, 0x20_31b7, 0x20_3221], set_orders),
    method(ARRIVED, 112, 0x72d8_36f9_10b0_742e, &[], arrived),
    method(IN_VEHICLES, 123, 0x6f84_aedb_080b_760e, &[], in_vehicles),
    method(ACTOR_NEXT, 59, 0x4b8b_8ae6_7143_1b9c, &[], actor_next),
    method(GROUP_ITERATOR, 81, 0x155e_9b80_31eb_7b33, &[], group_iterator),
    method(GROUP_NEXT, 161, 0x8834_ebf5_9214_4135, &[], group_next),
    method(ADD_LEAF, 78, 0xbd70_a405_9e6f_3b09, &[], add_leaf),
    method(ANCESTOR, 70, 0x16ef_d968_1aa5_5f1c, &[], ancestor),
];

/// The records of the pool `global` points at.
fn records(mem: &Guest, global: u32) -> Result<u32, GuestFault> {
    let pool = mem.u32(global)?;
    mem.u32(pool.wrapping_add(0x44))
}

/// The record `handle` indexes.
fn record(base: u32, handle: u32, stride: u32) -> u32 {
    base.wrapping_add((handle & 0xffff) * stride)
}

fn word(mem: &Guest, at: u32) -> Result<u16, GuestFault> {
    mem.read(at).map(u16::from_le_bytes)
}

/// A word, sign-extended.
fn short(mem: &Guest, at: u32) -> Result<u32, GuestFault> {
    Ok(word(mem, at)? as i16 as u32)
}

fn set_word(mem: &mut Guest, at: u32, value: u32) -> Done {
    mem.write(at, (value as u16).to_le_bytes())
}

fn set_low8(reg: &mut u32, value: u8) {
    *reg = *reg & !0xff | u32::from(value);
}

fn set_low16(reg: &mut u32, value: u16) {
    *reg = *reg & !0xffff | u32::from(value);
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

/// The stack word `at` bytes above ESP.
fn local(cpu: &CpuAbi, at: u32) -> u32 {
    cpu.esp.wrapping_add(at)
}

/// EAX a starting location: sets it to empty.
fn init_location(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.xmm[0] = [0; 16];
    cpu.edx = 0;
    let at = cpu.eax;
    mem.set_u32(at, 0)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(ORIGIN)?;
    push(cpu, mem, cpu.edi)?;
    mem.set_u32(at, 0)?;
    cpu.edi = mem.u32(cpu.esi)?;
    mem.set_u32(at.wrapping_add(4), cpu.edi)?;
    cpu.edi = mem.u32(cpu.esi.wrapping_add(4))?;
    mem.set_u32(at.wrapping_add(8), cpu.edi)?;
    cpu.esi = mem.u32(cpu.esi.wrapping_add(8))?;
    mem.set_u32(at.wrapping_add(0xc), cpu.esi)?;
    cpu.ecx = NONE;
    logic_flags(cpu, NONE);
    cpu.edi = pop(cpu, mem)?;
    set_word(mem, at.wrapping_add(0x10), NONE)?;
    for field in [0x14, 0x18, 0x1c] {
        mem.set_u32(at.wrapping_add(field), 0)?;
    }
    for field in [0x20, 0x22, 0x24, 0x28, 0x2a, 0x2c] {
        set_word(mem, at.wrapping_add(field), NONE)?;
    }
    set_word(mem, at.wrapping_add(0x2e), 0)?;
    for field in [0x30, 0x34, 0x38] {
        mem.set_u32(at.wrapping_add(field), 0)?;
    }
    set_word(mem, at.wrapping_add(0x3e), 0)?;
    set_word(mem, at.wrapping_add(0x3c), NONE)?;
    set_word(mem, at.wrapping_add(0x60), NONE)?;
    mem.set_u8(at.wrapping_add(0x40), 0)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// CL an object index: AL says whether its unit can still emit.
fn emitter_usable(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = records(mem, OBJECTS)?;
    cpu.ecx = (cpu.ecx & 0xffff) * 3;
    cpu.ecx = mem.u32(cpu.edx.wrapping_add(cpu.ecx * 4 + 8))?;
    let flags = mem.u8(cpu.ecx.wrapping_add(0x10a))? >> 2;
    set_low8(&mut cpu.edx, flags);
    set_low8(&mut cpu.eax, 1);
    let mut usable = flags & 1 == 0;
    if usable {
        cpu.edx = short(mem, cpu.ecx.wrapping_add(0x346))?;
        let at = cpu.edx.wrapping_add(cpu.ecx).wrapping_add(8);
        cpu.ecx = mem.u32(at)? >> 0x12;
        usable = cpu.ecx & 1 == 0;
    }
    if !usable {
        set_low8(&mut cpu.eax, 0);
    }
    logic_flags(cpu, 0);
    mem.ret(cpu, 0)
}

/// EAX a group, ESI a squad: links the squad at the end of the group's list.
fn add_leaf(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(GROUPS)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    let offset = (cpu.eax & 0xffff) * GROUP;
    cpu.ecx = mem.u32(offset.wrapping_add(cpu.edx).wrapping_add(8))?;
    cpu.eax = offset.wrapping_add(cpu.edx);
    if cpu.ecx == NONE {
        equal(cpu);
        mem.set_u32(cpu.eax.wrapping_add(8), cpu.esi)?;
        return mem.ret(cpu, 0);
    }
    cpu.edx = records(mem, SQUADS)?;
    while cpu.ecx != NONE {
        cpu.eax = record(cpu.edx, cpu.ecx, SQUAD);
        cpu.ecx = short(mem, cpu.eax.wrapping_add(0x74))?;
    }
    equal(cpu);
    set_word(mem, cpu.eax.wrapping_add(0x74), cpu.esi)?;
    mem.ret(cpu, 0)
}

/// ECX a squad, ESI a group: AL says whether the group is above the squad.
fn ancestor(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = records(mem, SQUADS)?;
    cpu.ecx = mem.u32(record(cpu.edx, cpu.ecx, SQUAD).wrapping_add(0x6c))?;
    set_low8(&mut cpu.eax, 0);
    if cpu.ecx != NONE {
        cpu.edx = mem.u32(GROUPS)?;
        push(cpu, mem, cpu.edi)?;
        loop {
            if cpu.ecx == cpu.esi {
                set_low8(&mut cpu.eax, 1);
                break;
            }
            cpu.edi = mem.u32(cpu.edx.wrapping_add(0x44))?;
            let group = (cpu.ecx & 0xffff) * GROUP;
            cpu.ecx = mem.u32(group.wrapping_add(cpu.edi).wrapping_add(0x10))?;
            if cpu.ecx == NONE {
                break;
            }
        }
        cpu.edi = pop(cpu, mem)?;
    }
    equal(cpu);
    mem.ret(cpu, 0)
}

type Actor = fn(&mut CpuAbi, &mut Guest, u32) -> Done;

/// Walks the actors of ECX, a squad or none for the default list. `test`
/// clears AL for a failing actor and loads the next one. With the AI off the
/// first actor is the uninitialised word at `esp + spare`.
fn each_actor(cpu: &mut CpuAbi, mem: &mut Guest, spare: u32, test: Actor) -> Done {
    cpu.esi = mem.u32(AI)?;
    let on = mem.u8(cpu.esi.wrapping_add(1))?;
    set_low8(&mut cpu.ebx, on);
    set_low8(&mut cpu.eax, 1);
    cpu.edx = if on == 0 {
        mem.u32(local(cpu, spare))?
    } else if cpu.ecx == NONE {
        mem.u32(cpu.esi.wrapping_add(0x14))?
    } else {
        cpu.edx = records(mem, SQUADS)?;
        cpu.ecx = (cpu.ecx & 0xffff) * SQUAD;
        mem.u32(cpu.ecx.wrapping_add(cpu.edx).wrapping_add(0x68))?
    };
    cpu.esi = mem.u32(ACTORS)?;
    while on != 0 && cpu.edx != NONE {
        cpu.ecx = (cpu.edx & 0xffff) * ACTOR;
        cpu.edx = mem.u32(cpu.esi.wrapping_add(0x44))?;
        test(cpu, mem, cpu.edx)?;
        if cpu.eax & 0xff == 0 {
            break;
        }
    }
    Ok(())
}

fn arrived_actor(cpu: &mut CpuAbi, mem: &mut Guest, actors: u32) -> Done {
    cpu.ecx = cpu.ecx.wrapping_add(actors);
    let all = cpu.eax as u8 & mem.u8(cpu.ecx.wrapping_add(0x227))?;
    set_low8(&mut cpu.eax, all);
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x20))?;
    Ok(())
}

fn mounted_actor(cpu: &mut CpuAbi, mem: &mut Guest, actors: u32) -> Done {
    cpu.ebp = mem.u32(cpu.ecx.wrapping_add(actors).wrapping_add(0x26c))?;
    cpu.ecx = cpu.ecx.wrapping_add(actors);
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x20))?;
    let mounted = u8::from(cpu.ebp != NONE);
    set_low8(&mut cpu.ecx, mounted);
    let all = cpu.eax as u8 & mounted;
    set_low8(&mut cpu.eax, all);
    Ok(())
}

/// ECX a squad or none: AL says whether all its actors have arrived.
fn arrived(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esp = cpu.esp.wrapping_sub(0xc);
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.esi)?;
    each_actor(cpu, mem, 0x10, arrived_actor)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0xc);
    mem.ret(cpu, 0)
}

/// ECX a squad or none: AL says whether all its actors are in vehicles.
fn in_vehicles(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esp = cpu.esp.wrapping_sub(0xc);
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.ebp)?;
    push(cpu, mem, cpu.esi)?;
    each_actor(cpu, mem, 0x14, mounted_actor)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0xc);
    mem.ret(cpu, 0)
}

/// EDX an actor iterator: EAX the next actor, or zero.
fn actor_next(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(AI)?;
    push(cpu, mem, cpu.ebx)?;
    let on = mem.u8(cpu.ecx.wrapping_add(1))?;
    set_low8(&mut cpu.ebx, on);
    cpu.eax = 0;
    logic8(cpu, on);
    if on != 0 {
        cpu.ecx = mem.u32(cpu.edx.wrapping_add(8))?;
        if cpu.ecx == NONE {
            equal(cpu);
        } else {
            cpu.eax = (cpu.ecx & 0xffff) * ACTOR;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = mem.u32(ACTORS)?;
            let actors = mem.u32(cpu.esi.wrapping_add(0x44))?;
            cpu.eax = add(cpu, cpu.eax, actors);
            mem.set_u32(cpu.edx.wrapping_add(4), cpu.ecx)?;
            cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x20))?;
            mem.set_u32(cpu.edx.wrapping_add(8), cpu.ecx)?;
            cpu.esi = pop(cpu, mem)?;
        }
    }
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// ECX an iterator, EAX a group: starts at the group's first leaf.
fn group_iterator(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = mem.u32(GROUPS)?;
    cpu.eax = (cpu.eax & 0xffff) * GROUP;
    push(cpu, mem, cpu.edi)?;
    cpu.eax = cpu.eax.wrapping_add(mem.u32(cpu.edx.wrapping_add(0x44))?);
    let at = cpu.ecx;
    mem.set_u32(at, cpu.eax)?;
    mem.set_u32(at.wrapping_add(4), cpu.eax)?;
    mem.set_u32(at.wrapping_add(0x10), NONE)?;
    mem.set_u32(at.wrapping_add(8), NONE)?;
    cpu.eax = mem.u32(cpu.eax.wrapping_add(4))?;
    while cpu.eax != NONE {
        cpu.edi = mem.u32(cpu.edx.wrapping_add(0x44))?;
        cpu.eax = record(cpu.edi, cpu.eax, GROUP);
        mem.set_u32(at, cpu.eax)?;
        cpu.eax = mem.u32(cpu.eax.wrapping_add(4))?;
    }
    equal(cpu);
    cpu.eax = mem.u32(at)?;
    cpu.edx = mem.u32(cpu.eax.wrapping_add(8))?;
    mem.set_u32(at.wrapping_add(0xc), cpu.edx)?;
    cpu.edi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// ECX a group iterator: EAX the next squad's record, or zero.
fn group_next(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let at = cpu.ecx;
    let mut current = mem.u32(at)?;
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    if current != 0 {
        cpu.edx = mem.u32(GROUPS)?;
        cpu.esi = NONE;
    }
    while current != 0 {
        if mem.u32(at.wrapping_add(0xc))? != NONE {
            cpu.edx = mem.u32(at.wrapping_add(0xc))?;
            cpu.esi = mem.u32(SQUADS)?;
            cpu.edi = mem.u32(cpu.esi.wrapping_add(0x44))?;
            cpu.esi = mem.u32(at.wrapping_add(8))?;
            let offset = (cpu.edx & 0xffff) * SQUAD;
            cpu.eax = add(cpu, offset, cpu.edi);
            mem.set_u32(at.wrapping_add(0x10), cpu.esi)?;
            mem.set_u32(at.wrapping_add(8), cpu.edx)?;
            cpu.edx = short(mem, cpu.eax.wrapping_add(0x74))?;
            cpu.edi = pop(cpu, mem)?;
            mem.set_u32(at.wrapping_add(0xc), cpu.edx)?;
            cpu.esi = pop(cpu, mem)?;
            return mem.ret(cpu, 0);
        }
        cpu.eax = mem.u32(at)?;
        if cpu.eax == mem.u32(at.wrapping_add(4))? {
            cpu.edi = pop(cpu, mem)?;
            mem.set_u32(at, 0)?;
            cpu.eax = 0;
            logic_flags(cpu, 0);
            cpu.esi = pop(cpu, mem)?;
            return mem.ret(cpu, 0);
        }
        cpu.eax = mem.u32(cpu.eax.wrapping_add(0xc))?;
        if cpu.eax == NONE {
            // Up to the parent.
            cpu.eax = mem.u32(at)?;
            cpu.eax = mem.u32(cpu.eax.wrapping_add(0x10))?;
            cpu.edi = mem.u32(cpu.edx.wrapping_add(0x44))?;
            cpu.eax = record(cpu.edi, cpu.eax, GROUP);
            mem.set_u32(at, cpu.eax)?;
        } else {
            // Down the sibling to its first leaf.
            while cpu.eax != NONE {
                cpu.edi = mem.u32(cpu.edx.wrapping_add(0x44))?;
                cpu.eax = record(cpu.edi, cpu.eax, GROUP);
                mem.set_u32(at, cpu.eax)?;
                cpu.eax = mem.u32(cpu.eax.wrapping_add(4))?;
            }
            cpu.eax = mem.u32(at)?;
        }
        cpu.eax = mem.u32(cpu.eax.wrapping_add(8))?;
        mem.set_u32(at.wrapping_add(0xc), cpu.eax)?;
        current = mem.u32(at)?;
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.eax = 0;
    logic_flags(cpu, 0);
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// Resets every group's links, gives each squad its group, rebuilds the tree.
fn build_hierarchy(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc != BUILD_HIERARCHY {
        return leaf_squads(cpu, mem, true);
    }
    for value in [cpu.ecx, cpu.ebx, cpu.ebp, cpu.esi] {
        push(cpu, mem, value)?;
    }
    cpu.esi = mem.u32(GROUPS)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(SCENARIO)?;
    cpu.eax = mem.u32(cpu.edi.wrapping_add(0x158))?;
    cpu.edx = 0;
    cpu.ebp = NONE;
    if cpu.eax as i32 > 0 {
        loop {
            cpu.ebx = mem.u32(cpu.esi.wrapping_add(0x44))?;
            cpu.ecx = cpu.edx & 0xffff;
            cpu.eax = (cpu.ecx * GROUP).wrapping_add(cpu.ebx);
            for field in [4, 8, 0xc] {
                mem.set_u32(cpu.eax.wrapping_add(field), NONE)?;
            }
            cpu.ebx = mem.u32(cpu.edi.wrapping_add(0x15c))?;
            cpu.ecx *= 9;
            cpu.ecx = short(mem, cpu.ebx.wrapping_add(cpu.ecx * 4 + 0x20))?;
            cpu.edx = cpu.edx.wrapping_add(1);
            mem.set_u32(cpu.eax.wrapping_add(0x10), cpu.ecx)?;
            cpu.ecx = mem.u32(cpu.edi.wrapping_add(0x158))?;
            cpu.eax = cpu.edx as i16 as u32;
            if cpu.eax as i32 >= cpu.ecx as i32 {
                break;
            }
        }
    }
    cpu.eax = mem.u32(cpu.edi.wrapping_add(0x160))?;
    cpu.edx = 0;
    if cpu.eax as i32 > 0 {
        loop {
            cpu.ebx = mem.u32(SQUADS)?;
            cpu.ecx = cpu.edx & 0xffff;
            cpu.eax = cpu.ecx * SQUAD;
            cpu.ecx *= 0x74;
            cpu.eax = cpu.eax.wrapping_add(mem.u32(cpu.ebx.wrapping_add(0x44))?);
            cpu.edx = cpu.edx.wrapping_add(1);
            set_word(mem, cpu.eax.wrapping_add(0x74), cpu.ebp)?;
            cpu.ebx = mem.u32(cpu.edi.wrapping_add(0x164))?;
            cpu.ecx = short(mem, cpu.ecx.wrapping_add(cpu.ebx).wrapping_add(0x26))?;
            mem.set_u32(cpu.eax.wrapping_add(0x6c), cpu.ecx)?;
            cpu.ecx = mem.u32(cpu.edi.wrapping_add(0x160))?;
            cpu.eax = cpu.edx as i16 as u32;
            if cpu.eax as i32 >= cpu.ecx as i32 {
                break;
            }
        }
    }
    cpu.eax = mem.u32(cpu.edi.wrapping_add(0x158))?;
    cpu.ebx = 0;
    if cpu.eax as i32 > 0 {
        mem.set_u32(local(cpu, 0x10), 0)?;
        loop {
            link_group(cpu, mem)?;
            cpu.ecx = mem.u32(cpu.edi.wrapping_add(0x158))?;
            cpu.ebx = cpu.ebx.wrapping_add(1);
            cpu.eax = cpu.ebx as i16 as u32;
            mem.set_u32(local(cpu, 0x10), cpu.eax)?;
            if cpu.eax as i32 >= cpu.ecx as i32 {
                break;
            }
        }
    }
    cpu.eax = mem.u32(cpu.edi.wrapping_add(0x160))?;
    cpu.ebx = 0;
    logic_flags(cpu, cpu.eax);
    if cpu.eax as i32 > 0 {
        cpu.esi = 0;
        return leaf_squads(cpu, mem, false);
    }
    finish_build(cpu, mem)
}

/// Adds group EBX to its parent's list of child groups.
fn link_group(cpu: &mut CpuAbi, mem: &mut Guest) -> Done {
    cpu.edx = mem.u32(cpu.esi.wrapping_add(0x44))?;
    let offset = (cpu.ebx & 0xffff) * GROUP;
    cpu.ecx = mem.u32(offset.wrapping_add(cpu.edx).wrapping_add(0x10))?;
    cpu.eax = offset.wrapping_add(cpu.edx);
    if cpu.ecx == NONE {
        return Ok(());
    }
    cpu.eax = (cpu.ecx & 0xffff) * GROUP;
    cpu.ecx = cpu.edx;
    cpu.eax = cpu.eax.wrapping_add(cpu.ecx);
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(4))?;
    if cpu.ecx == NONE {
        cpu.ecx = mem.u32(local(cpu, 0x10))?;
        return mem.set_u32(cpu.eax.wrapping_add(4), cpu.ecx);
    }
    while cpu.ecx != NONE {
        cpu.eax = (cpu.ecx & 0xffff) * GROUP;
        cpu.ecx = mem.u32(cpu.eax.wrapping_add(cpu.edx).wrapping_add(0xc))?;
        cpu.eax = cpu.eax.wrapping_add(cpu.edx);
    }
    cpu.edx = mem.u32(local(cpu, 0x10))?;
    mem.set_u32(cpu.eax.wrapping_add(0xc), cpu.edx)
}

/// The last loop of [`build_hierarchy`], resumed after each call.
fn leaf_squads(cpu: &mut CpuAbi, mem: &mut Guest, mut resumed: bool) -> Step {
    loop {
        if !resumed {
            cpu.ecx = mem.u32(SQUADS)?;
            cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
            let offset = (cpu.ebx & 0xffff) * SQUAD;
            cpu.ecx = mem.u32(offset.wrapping_add(cpu.edx).wrapping_add(0x6c))?;
            cpu.eax = offset.wrapping_add(cpu.edx);
            if cpu.ecx != NONE {
                cpu.eax = cpu.ecx;
                sub_flags(cpu, cpu.ecx, NONE, 32);
                return mem.call(cpu, ADD_LEAF, 0x20_0b13);
            }
        }
        resumed = false;
        cpu.eax = mem.u32(cpu.edi.wrapping_add(0x160))?;
        cpu.ebx = cpu.ebx.wrapping_add(1);
        cpu.esi = cpu.ebx as i16 as u32;
        sub_flags(cpu, cpu.esi, cpu.eax, 32);
        if cpu.esi as i32 >= cpu.eax as i32 {
            return finish_build(cpu, mem);
        }
    }
}

fn finish_build(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// DI an emitter index: EAX the object carrying it, or none.
fn emitter_object(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        EMITTER_OBJECT => {
            cpu.esp = cpu.esp.wrapping_sub(0x18);
            push(cpu, mem, cpu.esi)?;
            cpu.eax = local(cpu, 0xc);
            cpu.esi = NONE;
            logic_flags(cpu, NONE);
            push(cpu, mem, cpu.eax)?;
            // The object iterator: signature, type mask and cursor.
            mem.set_u32(local(cpu, 0x1c), 0x8686_8686)?;
            mem.set_u32(local(cpu, 0x10), 2)?;
            mem.set_u8(local(cpu, 0x14), 0)?;
            set_word(mem, local(cpu, 0x16), 0)?;
            mem.set_u32(local(cpu, 0x18), NONE)?;
            return mem.call(cpu, ITERATOR_NEXT, 0x20_1361);
        }
        0x20_1380 => {
            logic_flags(cpu, cpu.eax);
            if cpu.eax != 0 {
                cpu.eax = mem.u32(local(cpu, 4))?;
                cpu.edx = cpu.edi as i16 as u32;
                sub_flags(cpu, cpu.eax, cpu.edx, 32);
                if cpu.eax == cpu.edx {
                    cpu.eax = mem.u32(local(cpu, 0x14))?;
                    return leave_emitter(cpu, mem);
                }
            }
            cpu.eax = local(cpu, 0xc);
            push(cpu, mem, cpu.eax)?;
            return mem.call(cpu, ITERATOR_NEXT, 0x20_1399);
        }
        // After either iterator step.
        _ => {}
    }
    logic_flags(cpu, cpu.eax);
    mem.set_u32(local(cpu, 8), cpu.eax)?;
    if cpu.eax == 0 {
        cpu.eax = cpu.esi;
        return leave_emitter(cpu, mem);
    }
    cpu.ecx = local(cpu, 4);
    push(cpu, mem, cpu.ecx)?;
    cpu.eax = add(cpu, cpu.eax, 0xa4);
    push(cpu, mem, cpu.eax)?;
    mem.call(cpu, OBJECT_EMITTER, 0x20_1380)
}

fn leave_emitter(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esi = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0x18);
    mem.ret(cpu, 0)
}

/// EAX a squad definition, CX a starting location: AL says whether its
/// emitter, if it names one, is usable.
fn location_usable(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == LOCATION_USABLE {
        cpu.edx = mem.u32(SCENARIO)?;
        let offset = (cpu.eax & 0xffff) * 0x74;
        push(cpu, mem, cpu.esi)?;
        let squads = mem.u32(cpu.edx.wrapping_add(0x164))?;
        cpu.eax = offset.wrapping_add(squads);
        let location = cpu.ecx as u16 as i16;
        logic_flags(cpu, location as u32);
        cpu.edx = cpu.eax;
        set_low8(&mut cpu.eax, 1);
        if location >= 0 {
            cpu.esi = mem.u32(cpu.edx.wrapping_add(0x48))?;
            cpu.ecx = location as u32;
            sub_flags(cpu, cpu.ecx, cpu.esi, 32);
            if (cpu.ecx as i32) < cpu.esi as i32 {
                cpu.esi = mem.u32(cpu.edx.wrapping_add(0x4c))?;
                push(cpu, mem, cpu.edi)?;
                cpu.ecx = (cpu.ecx * 0x64).wrapping_add(cpu.esi);
                cpu.edi = u32::from(word(mem, cpu.ecx.wrapping_add(0x3c))?);
                sub_flags(cpu, cpu.edi, 0xffff, 16);
                if cpu.edi != 0xffff {
                    return mem.call(cpu, EMITTER_OBJECT, 0x20_1442);
                }
                cpu.edi = pop(cpu, mem)?;
            }
        }
    } else {
        sub_flags(cpu, cpu.eax, NONE, 32);
        if cpu.eax != NONE {
            cpu.edi = pop(cpu, mem)?;
            cpu.ecx = cpu.eax;
            cpu.esi = pop(cpu, mem)?;
            return Ok(TransferAbi::jump(EMITTER_USABLE));
        }
        set_low8(&mut cpu.eax, 0);
        logic_flags(cpu, 0);
        cpu.edi = pop(cpu, mem)?;
    }
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// EAX a squad definition, a bit vector on the stack: sets the bit of every
/// starting location whose emitter is gone or spent.
fn mark_unusable(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let mut resumed = pc != MARK_UNUSABLE;
    if !resumed {
        cpu.ecx = mem.u32(SCENARIO)?;
        cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x164))?;
        cpu.eax = ((cpu.eax & 0xffff) * 0x74).wrapping_add(cpu.edx);
        push(cpu, mem, cpu.ebx)?;
        cpu.ebx = cpu.eax;
        cpu.eax = mem.u32(cpu.ebx.wrapping_add(0x48))?;
        push(cpu, mem, cpu.ebp)?;
        cpu.ebp = 0;
        logic_flags(cpu, cpu.eax);
        if cpu.eax as i32 <= 0 {
            return leave_marking(cpu, mem);
        }
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, cpu.edi)?;
        cpu.esi = 0;
    }
    loop {
        let mut mark = false;
        if !resumed {
            cpu.edx = mem.u32(cpu.ebx.wrapping_add(0x4c))?;
            cpu.eax = cpu.esi.wrapping_mul(0x64).wrapping_add(cpu.edx);
            cpu.eax = short(mem, cpu.eax.wrapping_add(0x3c))?;
            sub_flags(cpu, cpu.eax, 0xffff, 16);
            if cpu.eax as u16 != 0xffff {
                cpu.edi = cpu.eax;
                return mem.call(cpu, EMITTER_OBJECT, 0x20_14ab);
            }
        } else if cpu.eax == NONE {
            mark = true;
        } else {
            cpu.eax &= 0xffff;
            cpu.edx = cpu.eax * 3;
            cpu.eax = mem.u32(OBJECTS)?;
            cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x44))?;
            cpu.eax = mem.u32(cpu.ecx.wrapping_add(cpu.edx * 4 + 8))?;
            let flags = mem.u8(cpu.eax.wrapping_add(0x10a))? >> 2;
            set_low8(&mut cpu.edx, flags);
            mark = flags & 1 != 0;
            if !mark {
                cpu.ecx = short(mem, cpu.eax.wrapping_add(0x346))?;
                let at = cpu.ecx.wrapping_add(cpu.eax).wrapping_add(8);
                cpu.edx = mem.u32(at)? >> 0x12;
                mark = cpu.edx & 1 != 0;
            }
        }
        resumed = false;
        if mark {
            cpu.ecx = mem.u32(local(cpu, 0x14))?;
            let dword = (cpu.esi as i32 >> 5) as u32;
            cpu.eax = dword.wrapping_mul(4).wrapping_add(cpu.ecx);
            cpu.ecx = cpu.esi & 0x1f;
            cpu.edx = 1 << cpu.ecx;
            let bits = mem.u32(cpu.eax)?;
            mem.set_u32(cpu.eax, bits | cpu.edx)?;
        }
        cpu.eax = mem.u32(cpu.ebx.wrapping_add(0x48))?;
        cpu.ebp = cpu.ebp.wrapping_add(1);
        cpu.esi = cpu.ebp as i16 as u32;
        sub_flags(cpu, cpu.esi, cpu.eax, 32);
        if cpu.esi as i32 >= cpu.eax as i32 {
            break;
        }
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    leave_marking(cpu, mem)
}

fn leave_marking(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// A vehicle on the stack, EDI a squad or none: moves the vehicle there.
fn change_vehicle_squad(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == CHANGE_VEHICLE_SQUAD {
        push(cpu, mem, cpu.ebx)?;
        push(cpu, mem, cpu.ebp)?;
        cpu.ebp = mem.u32(local(cpu, 0xc))?;
        cpu.eax = cpu.ebp & 0xffff;
        push(cpu, mem, cpu.esi)?;
        cpu.esi = cpu.eax * 3;
        cpu.eax = mem.u32(OBJECTS)?;
        cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x44))?;
        cpu.esi <<= 2;
        cpu.ebx = mem.u32(cpu.ecx.wrapping_add(cpu.esi).wrapping_add(8))?;
        cpu.eax = mem.u32(cpu.ebx.wrapping_add(0x3a0))?;
        sub_flags(cpu, cpu.eax, NONE, 32);
        if cpu.eax != NONE {
            cpu.ecx = cpu.ebp;
            return mem.call(cpu, LEAVE_SQUAD, 0x20_1b02);
        }
    }
    sub_flags(cpu, cpu.edi, NONE, 32);
    if cpu.edi != NONE {
        cpu.eax = mem.u32(SQUADS)?;
        cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x44))?;
        cpu.edx = (cpu.edi & 0xffff) * SQUAD;
        let salt = cpu.edi & 0xffff_0000;
        logic_flags(cpu, salt);
        cpu.eax = cpu.edx.wrapping_add(cpu.ecx);
        cpu.edx = mem.u32(OBJECTS)?;
        cpu.ecx = mem.u32(cpu.edx.wrapping_add(0x44))?;
        cpu.edx = mem.u32(cpu.ecx.wrapping_add(cpu.esi).wrapping_add(8))?;
        cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x70))?;
        mem.set_u32(cpu.edx.wrapping_add(0x3a4), cpu.ecx)?;
        mem.set_u32(cpu.eax.wrapping_add(0x70), cpu.ebp)?;
        if salt == 0 {
            // A bare index: take the record's salt.
            cpu.edx = short(mem, cpu.eax)? << 0x10;
            cpu.esi = pop(cpu, mem)?;
            cpu.edx |= cpu.edi;
            logic_flags(cpu, cpu.edx);
            cpu.ebp = pop(cpu, mem)?;
            mem.set_u32(cpu.ebx.wrapping_add(0x3a0), cpu.edx)?;
            cpu.ebx = pop(cpu, mem)?;
            return mem.ret(cpu, 4);
        }
        mem.set_u32(cpu.ebx.wrapping_add(0x3a0), cpu.edi)?;
    }
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// ECX a squad: AL says whether any of its actors passes the cluster test.
fn cluster_test(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let again = if pc == CLUSTER_TEST {
        cpu.edx = records(mem, SQUADS)?;
        cpu.ecx = mem.u32(record(cpu.edx, cpu.ecx, SQUAD).wrapping_add(0x68))?;
        set_low8(&mut cpu.eax, 0);
        if cpu.ecx == NONE {
            equal(cpu);
            return mem.ret(cpu, 4);
        }
        push(cpu, mem, cpu.edi)?;
        cpu.edi = mem.u32(ACTORS)?;
        push(cpu, mem, cpu.esi)?;
        true
    } else if cpu.eax & 0xff == 0 {
        cpu.ecx = mem.u32(cpu.esi.wrapping_add(0x20))?;
        sub_flags(cpu, cpu.ecx, NONE, 32);
        cpu.ecx != NONE
    } else {
        logic8(cpu, cpu.eax as u8);
        false
    };
    if again {
        cpu.eax = mem.u32(cpu.edi.wrapping_add(0x44))?;
        let offset = (cpu.ecx & 0xffff) * ACTOR;
        cpu.esi = add(cpu, offset, cpu.eax);
        push(cpu, mem, cpu.ebx)?;
        cpu.eax = cpu.ecx;
        return mem.call(cpu, CLUSTER_BIT, 0x20_235b);
    }
    cpu.esi = pop(cpu, mem)?;
    cpu.edi = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// A group on the stack: activates it if any child or squad is active.
fn group_activate(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == GROUP_ACTIVATE {
        cpu.ecx = mem.u32(GROUPS)?;
        push(cpu, mem, cpu.ebx)?;
        push(cpu, mem, cpu.ebp)?;
        cpu.ebp = mem.u32(cpu.ecx.wrapping_add(0x44))?;
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, cpu.edi)?;
        cpu.edi = (mem.u32(local(cpu, 0x14))? & 0xffff) * GROUP;
        cpu.esi = mem.u32(cpu.ebp.wrapping_add(cpu.edi).wrapping_add(4))?;
        cpu.ebp = cpu.ebp.wrapping_add(cpu.edi);
        set_low8(&mut cpu.ebx, 0);
    } else {
        cpu.ecx = mem.u32(GROUPS)?;
        cpu.eax = cpu.esi;
        cpu.esi = mem.u32(cpu.ecx.wrapping_add(0x44))?;
        cpu.eax = (cpu.eax & 0xffff) * GROUP;
        let active = mem.u8(cpu.eax.wrapping_add(cpu.esi).wrapping_add(0x22))?;
        set_low8(&mut cpu.edx, active);
        cpu.eax = cpu.eax.wrapping_add(cpu.esi);
        cpu.esi = mem.u32(cpu.eax.wrapping_add(0xc))?;
        let any = cpu.ebx as u8 | active;
        set_low8(&mut cpu.ebx, any);
    }
    if cpu.esi != NONE {
        sub_flags(cpu, cpu.esi, NONE, 32);
        push(cpu, mem, cpu.esi)?;
        return mem.call(cpu, GROUP_ACTIVATE, 0x20_244d);
    }
    cpu.eax = mem.u32(cpu.ebp.wrapping_add(8))?;
    if cpu.eax != NONE {
        cpu.edx = mem.u32(SQUADS)?;
        cpu.esi = mem.u32(cpu.edx.wrapping_add(0x44))?;
        while cpu.eax != NONE {
            cpu.eax = record(cpu.esi, cpu.eax, SQUAD);
            cpu.edx = u32::from(mem.u8(cpu.eax.wrapping_add(2))?);
            cpu.eax = short(mem, cpu.eax.wrapping_add(0x74))?;
            cpu.edx = cpu.edx >> 7 & 1;
            let any = cpu.ebx as u8 | cpu.edx as u8;
            set_low8(&mut cpu.ebx, any);
        }
    }
    logic8(cpu, cpu.ebx as u8);
    if cpu.ebx & 0xff != 0 {
        let active = mem.u8(cpu.ebp.wrapping_add(0x22))?;
        set_low8(&mut cpu.eax, active);
        logic8(cpu, active);
        if active == 0 {
            cpu.eax = mem.u32(cpu.ecx.wrapping_add(0x44))?;
            mem.set_u8(cpu.eax.wrapping_add(cpu.edi).wrapping_add(0x22), 1)?;
        }
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// EDX a group, SI an order, a byte on the stack: stamps the group's order.
fn group_change_order(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(GROUPS)?;
    cpu.edx &= 0xffff;
    cpu.ecx = cpu.edx * GROUP;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(cpu.eax.wrapping_add(0x44))?;
    let byte = mem.u8(local(cpu, 8))?;
    set_low8(&mut cpu.eax, byte);
    cpu.ecx = cpu.ecx.wrapping_add(cpu.edi);
    let group = cpu.ecx;
    mem.set_u8(group.wrapping_add(0x16), byte)?;
    cpu.eax = mem.u32(GAME_TIME)?;
    set_word(mem, group.wrapping_add(0x14), cpu.esi)?;
    cpu.eax = mem.u32(cpu.eax.wrapping_add(8))?;
    mem.set_u32(group.wrapping_add(0x18), cpu.eax)?;
    cpu.eax = NONE;
    let cleared = cpu.esi as u16 == 0xffff;
    sub_flags(cpu, cpu.esi, NONE, 16);
    set_word(mem, group.wrapping_add(0x1c), NONE)?;
    set_word(mem, group.wrapping_add(0x1e), NONE)?;
    cpu.edi = pop(cpu, mem)?;
    if cleared {
        return mem.ret(cpu, 4);
    }
    cpu.edx |= 0x4000_0000;
    logic_flags(cpu, cpu.edx);
    mem.set_u32(local(cpu, 4), cpu.edx)?;
    cpu.eax = cpu.esi;
    Ok(TransferAbi::jump(ORDER_CHANGED))
}

/// A group, an order and a force byte on the stack: gives the order to the
/// group and to the child groups and squads that follow it.
fn set_orders(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        SET_ORDERS => {
            cpu.edx = mem.u32(local(cpu, 4))?;
            cpu.eax = mem.u32(GROUPS)?;
            cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x44))?;
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = record(cpu.ecx, cpu.edx, GROUP);
            cpu.ecx = mem.u32(local(cpu, 0x10))?;
            let forced = cpu.ecx as u8;
            logic8(cpu, forced);
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            if forced == 0 && keeps_order(cpu, mem)? {
                return leave_orders(cpu, mem);
            }
            cpu.esi = mem.u32(local(cpu, 0x14))?;
            push(cpu, mem, cpu.ecx)?;
            mem.call(cpu, GROUP_CHANGE_ORDER, 0x20_3184)
        }
        0x20_3184 => {
            cpu.eax = mem.u32(cpu.ebp.wrapping_add(4))?;
            order_children(cpu, mem)
        }
        0x20_31b7 => {
            cpu.eax = mem.u32(cpu.edi.wrapping_add(0xc))?;
            order_children(cpu, mem)
        }
        _ => order_squads(cpu, mem, true),
    }
}

/// Whether the group at EBP has an order that overrides the new one.
fn keeps_order(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    let locked = mem.u8(cpu.ebp.wrapping_add(0x16))?;
    set_low8(&mut cpu.eax, locked);
    logic8(cpu, locked);
    if locked == 0 {
        return Ok(false);
    }
    let order = word(mem, cpu.ebp.wrapping_add(0x14))?;
    set_low16(&mut cpu.eax, order);
    sub_flags(cpu, cpu.eax, 0xffff, 16);
    if order == 0xffff {
        return Ok(false);
    }
    cpu.esi = mem.u32(SCENARIO)?;
    cpu.edi = mem.u32(cpu.esi.wrapping_add(0x244))?;
    let offset = (order as i16 as u32).wrapping_mul(0x7c);
    cpu.eax = add(cpu, offset, cpu.edi);
    if cpu.eax == 0 {
        return Ok(false);
    }
    let flags = mem.u8(cpu.eax.wrapping_add(0x24))? & 1;
    set_low8(&mut cpu.eax, flags);
    logic8(cpu, flags);
    mem.set_u8(local(cpu, 0x10), flags)?;
    Ok(flags != 0)
}

/// EAX the next child group.
fn order_children(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    sub_flags(cpu, cpu.eax, NONE, 32);
    while cpu.eax != NONE {
        cpu.ecx = mem.u32(GROUPS)?;
        cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
        cpu.edi = (cpu.eax & 0xffff) * GROUP;
        let follows = mem.u8(cpu.edi.wrapping_add(cpu.edx).wrapping_add(0x23))?;
        set_low8(&mut cpu.ecx, follows);
        cpu.edi = cpu.edi.wrapping_add(cpu.edx);
        logic8(cpu, follows);
        if follows != 0 {
            push(cpu, mem, 0)?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.eax)?;
            return mem.call(cpu, SET_ORDERS, 0x20_31b7);
        }
        cpu.eax = mem.u32(cpu.edi.wrapping_add(0xc))?;
        sub_flags(cpu, cpu.eax, NONE, 32);
    }
    cpu.ebp = mem.u32(cpu.ebp.wrapping_add(8))?;
    sub_flags(cpu, cpu.ebp, NONE, 32);
    if cpu.ebp == NONE {
        return leave_orders(cpu, mem);
    }
    push(cpu, mem, cpu.ebx)?;
    order_squads(cpu, mem, false)
}

/// EBP the next squad, resumed after each squad's order change.
fn order_squads(cpu: &mut CpuAbi, mem: &mut Guest, mut resumed: bool) -> Step {
    loop {
        if !resumed {
            cpu.edx = mem.u32(SQUADS)?;
            cpu.ecx = mem.u32(cpu.edx.wrapping_add(0x44))?;
            cpu.edi = (cpu.ebp & 0xffff) * SQUAD;
            let flags = mem.u8(cpu.edi.wrapping_add(cpu.ecx).wrapping_add(2))?;
            set_low8(&mut cpu.eax, flags);
            cpu.edi = cpu.edi.wrapping_add(cpu.ecx);
            if flags & 4 != 0 && !squad_keeps_order(cpu, mem)? {
                push(cpu, mem, 0)?;
                push(cpu, mem, cpu.ebp)?;
                cpu.ebx = cpu.esi;
                return mem.call(cpu, SQUAD_CHANGE_ORDER, 0x20_3221);
            }
        }
        resumed = false;
        cpu.ebp = short(mem, cpu.edi.wrapping_add(0x74))?;
        sub_flags(cpu, cpu.ebp, NONE, 32);
        if cpu.ebp == NONE {
            break;
        }
    }
    cpu.ebx = pop(cpu, mem)?;
    leave_orders(cpu, mem)
}

/// EDI a squad. The flags stand for the call that follows a `false`.
fn squad_keeps_order(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    let order = word(mem, cpu.edi.wrapping_add(0x2a))?;
    set_low16(&mut cpu.eax, order);
    sub_flags(cpu, cpu.eax, 0xffff, 16);
    if order == 0xffff {
        return Ok(false);
    }
    cpu.ecx = mem.u32(SCENARIO)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x244))?;
    let offset = (order as i16 as u32).wrapping_mul(0x7c);
    cpu.eax = add(cpu, offset, cpu.edx);
    if cpu.eax == 0 {
        return Ok(false);
    }
    let keeps = mem.u8(cpu.eax.wrapping_add(0x24))? & 1;
    logic8(cpu, keeps);
    Ok(keeps != 0)
}

fn leave_orders(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 0xc)
}

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    METHODS.iter().map(|m| m.entry)
}

/// The callees the lift must keep.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    [
        ITERATOR_NEXT,
        OBJECT_EMITTER,
        CLUSTER_BIT,
        LEAVE_SQUAD,
        SQUAD_CHANGE_ORDER,
        ORDER_CHANGED,
    ]
    .into_iter()
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|root| root.feature == FEATURE) {
        let entry = root.entry;
        let index = METHODS
            .binary_search_by_key(&entry, |m| m.entry)
            .map_err(|_| anyhow::anyhow!("unknown squad query at {entry:#x}"))?;
        let method = &METHODS[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && method.resumes.iter().all(|&pc| !dispatch.resume_claimed(pc)),
            "duplicate squad query or resume at {entry:#x}"
        );
        ensure!(
            fnv1a(x.bytes_at(entry, method.len)?) == method.hash,
            "unexpected squad query at {entry:#x}"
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
