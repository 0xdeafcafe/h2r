//! Retail's biped queries and state changes (`bipeds`) that need no floating
//! point. Registers, flags, stack slots and guest memory are left as retail
//! leaves them, and every callee stays one guest call. A site binds only the
//! whole retail body, by length and hash.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{fnv32 as fnv1a, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

#[cfg(test)]
mod tests;

pub(crate) const FEATURE: &str = "host:biped_query";
pub(crate) const NAME: &str = "Biped query";

/// The object table; its `+44` the headers, 12 bytes each, `+8` the body.
const OBJECTS: u32 = 0x4e_0300;
/// The tag instances, 16 bytes each, `+8` the definition.
const TAGS: u32 = 0x4e_3b44;
const GAME_GLOBALS: u32 = 0x4e_6948;
/// The structure BSP; its `+2c` the surfaces, 8 bytes each.
const STRUCTURE: u32 = 0x4e_0340;
/// The array whose `+44` holds the physics components, `a0` bytes each.
const COMPONENTS: u32 = 0x51_e9b8;
const NONE: u32 = u32::MAX;

const PLACE: u32 = 0x0c_42e0;
const WORLD_POSITION: u32 = 0x0b_9dd0;
const SET_TRANSLATION: u32 = 0x0b_75a0;
const DELETE_OBJECT: u32 = 0x0b_8890;
const WEAPON_IN_SLOT: u32 = 0x0c_bd80;
const CONSTRAINT_BODIES: u32 = 0x0d_c3a0;
const RESET: u32 = 0x0d_e4c0;
const CAN_MELEE: u32 = 0x0d_e9d0;
const BRING_TO_SAFETY: u32 = 0x0e_1c40;
const SET_DEAD_PHYSICS_STATE: u32 = 0x0e_18d0;
const BRING_RAGDOLL: u32 = 0x0e_23e0;
const IS_DEAD: u32 = 0x0e_4050;
const CHOOSE_PHYSICS: u32 = 0x0e_5930;
const SET_PHYSICS_STATE: u32 = 0x1e_54d0;
const STOP_PHANTOM: u32 = 0x1e_d340;

type Exit = Result<TransferAbi, GuestFault>;
type Run = fn(&mut CpuAbi, &mut Guest) -> Exit;
type Resume = fn(&mut CpuAbi, &mut Guest, u32) -> Exit;

#[derive(Clone, Copy)]
struct Site {
    entry: u32,
    len: u32,
    /// FNV-1a of the retail body.
    hash: u32,
    run: Run,
    resume: Option<(&'static [u32], Resume)>,
    callees: &'static [u32],
}

const fn site(entry: u32, len: u32, hash: u32, run: Run) -> Site {
    Site {
        entry,
        len,
        hash,
        run,
        resume: None,
        callees: &[],
    }
}

impl Site {
    /// A tail call: its callee returns to this site's caller.
    const fn jumping(mut self, callees: &'static [u32]) -> Self {
        self.callees = callees;
        self
    }

    const fn calling(
        mut self,
        callees: &'static [u32],
        resumes: &'static [u32],
        resume: Resume,
    ) -> Self {
        self.callees = callees;
        self.resume = Some((resumes, resume));
        self
    }
}

// In address order.
#[rustfmt::skip]
static SITES: &[Site] = &[
    site(0x0dc3a0, 163, 0x7718_64a3, constraint_rigid_bodies),
    site(0x0dc450, 67, 0x469a_59a1, dispose_from_old_structure),
    site(0x0dc4a0, 19, 0xa341_23ea, place).calling(&[PLACE], &[0x0dc4b0], place_resume),
    site(0x0dc540, 15, 0x453f_c970, new).calling(&[RESET], &[0x0dc54a], new_resume),
    site(0x0dc550, 48, 0x65a5_9033, delete),
    site(0x0dc580, 50, 0xe095_f3a0, handle_deleted_object),
    site(0x0ddf60, 69, 0x0ad4_a192, has_double_sided_surface),
    site(0x0de4c0, 343, 0x769b_d109, reset)
        .calling(&[WORLD_POSITION, CHOOSE_PHYSICS], &[0x0de591, 0x0de60d], reset_resume),
    site(0x0dee60, 200, 0x8d53_2467, dash)
        .calling(&[CAN_MELEE, SET_PHYSICS_STATE], &[0x0deebb, 0x0deedc], dash_resume),
    site(0x0def30, 34, 0x2abb_2199, affected_by_shape_phantom),
    site(0x0dfd70, 61, 0x8219_a953, reset_pathfinding_location),
    site(0x0e0dc0, 62, 0x688b_8615, is_running_uber_melee),
    site(0x0e23e0, 262, 0x6df5_d4ff, bring_ragdoll_inside).calling(
        &[CONSTRAINT_BODIES, BRING_TO_SAFETY, BRING_RAGDOLL],
        &[0x0e2446, 0x0e2499, 0x0e24c7],
        bring_ragdoll_resume,
    ),
    site(0x0e4020, 36, 0x96e7_f309, is_stunned),
    site(0x0e4300, 45, 0x82b9_daba, stop_landing),
    site(0x0e4bd0, 61, 0x00ef_fabb, resurrect).calling(
        &[SET_DEAD_PHYSICS_STATE, CHOOSE_PHYSICS, DELETE_OBJECT],
        &[0x0e4bf1, 0x0e4bf8, 0x0e4c0c],
        resurrect_resume,
    ),
    site(0x0e4c10, 62, 0xb53b_7be7, early_mover_deleted)
        .calling(&[STOP_PHANTOM, SET_DEAD_PHYSICS_STATE], &[0x0e4c44, 0x0e4c4d], early_mover_resume),
    site(0x0e5240, 49, 0xdb8f_70ba, should_override_deactivation).jumping(&[IS_DEAD]),
    site(0x0e5280, 127, 0xa50f_ef13, current_weapon).calling(&[WEAPON_IN_SLOT], &[0x0e52d4], current_weapon_resume),
    site(0x0e5690, 82, 0x7d72_31c2, enter_posture_physics)
        .calling(&[SET_PHYSICS_STATE, SET_TRANSLATION], &[0x0e56cc, 0x0e56de], translate_resume),
    site(0x0e56f0, 82, 0xe908_576c, enter_climbing_physics)
        .calling(&[SET_PHYSICS_STATE, SET_TRANSLATION], &[0x0e572c, 0x0e573e], translate_resume),
    site(0x0e5750, 62, 0xa872_069f, enter_flying_physics)
        .calling(&[SET_PHYSICS_STATE], &[0x0e5774], flying_resume),
    site(0x0e5790, 66, 0x0bb3_300d, enter_dead_physics)
        .calling(&[SET_PHYSICS_STATE, IS_DEAD], &[0x0e57b6, 0x0e57bd], dead_resume),
    site(0x0e58e0, 73, 0x67a4_0d22, physics_are_localized),
    site(0x0e5980, 83, 0x21d6_6338, default_movement_type),
];

// The status flags an instruction leaves; an undefined one reads clear.

const CF: u32 = 1;
const PF: u32 = 4;
const AF: u32 = 0x10;
const ZF: u32 = 0x40;
const SF: u32 = 0x80;
const OF: u32 = 0x800;

fn flags(cpu: &mut CpuAbi, defined: u32, set: u32, undefined: u32) {
    cpu.eflags = cpu.eflags & !(defined | undefined) | set;
    cpu.eflags_defined = (cpu.eflags_defined | defined) & !undefined;
}

fn when(set: bool, flag: u32) -> u32 {
    if set { flag } else { 0 }
}

/// SF, ZF and PF of the low `bits` of `v`.
fn szp(v: u32, bits: u32) -> u32 {
    let top = v << (32 - bits);
    when(top == 0, ZF) | when(top >> 31 != 0, SF) | when((v as u8).count_ones() % 2 == 0, PF)
}

/// `and`, `or`, `xor`, `test`.
fn logic(cpu: &mut CpuAbi, result: u32, bits: u32) -> u32 {
    flags(cpu, CF | PF | ZF | SF | OF, szp(result, bits), AF);
    result
}

/// `cmp`, `sub` or `neg` of the low `bits`.
fn cmp(cpu: &mut CpuAbi, a: u32, b: u32, bits: u32) {
    let (x, y) = (a << (32 - bits), b << (32 - bits));
    let r = x.wrapping_sub(y);
    let set = szp(r >> (32 - bits), bits)
        | when(x < y, CF)
        | when(((x ^ y) & (x ^ r)) >> 31 != 0, OF)
        | when((a ^ b ^ a.wrapping_sub(b)) & 0x10 != 0, AF);
    flags(cpu, CF | PF | AF | ZF | SF | OF, set, 0);
}

fn add(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    let (r, carry) = a.overflowing_add(b);
    let set = szp(r, 32)
        | when(carry, CF)
        | when(((a ^ r) & (b ^ r)) >> 31 != 0, OF)
        | when((a ^ b ^ r) & 0x10 != 0, AF);
    flags(cpu, CF | PF | AF | ZF | SF | OF, set, 0);
    r
}

/// `inc` or `dec`: `add` or `sub` of 1 that keeps CF.
fn step(cpu: &mut CpuAbi, a: u32, down: bool) -> u32 {
    let (carry, known) = (cpu.eflags & CF, cpu.eflags_defined & CF);
    let r = if down {
        cmp(cpu, a, 1, 32);
        a.wrapping_sub(1)
    } else {
        add(cpu, a, 1)
    };
    cpu.eflags = cpu.eflags & !CF | carry;
    cpu.eflags_defined = cpu.eflags_defined & !CF | known;
    r
}

/// A `shr`, or a `shl` when `left`, of a `bits`-wide value by 1 to
/// `bits - 1`.
fn shift(cpu: &mut CpuAbi, a: u32, count: u32, left: bool, bits: u32) -> u32 {
    let mask = NONE >> (32 - bits);
    let a = a & mask;
    let (r, carry) = if left {
        ((a << count) & mask, a >> (bits - count) & 1)
    } else {
        (a >> count, a >> (count - 1) & 1)
    };
    let set = szp(r, bits) | carry;
    if count == 1 {
        let over = if left {
            r >> (bits - 1) ^ carry
        } else {
            a >> (bits - 1)
        };
        flags(cpu, CF | PF | ZF | SF | OF, set | when(over != 0, OF), AF);
    } else {
        flags(cpu, CF | PF | ZF | SF, set, AF | OF);
    }
    r
}

fn low8(old: u32, v: u32) -> u32 {
    old & !0xff | v & 0xff
}

fn u16_at(mem: &Guest, at: u32) -> Result<u16, GuestFault> {
    Ok(u16::from_le_bytes(mem.read(at)?))
}

fn set_u16(mem: &mut Guest, at: u32, v: u32) -> Result<(), GuestFault> {
    mem.write(at, (v as u16).to_le_bytes())
}

/// The word `offset` bytes above ESP.
fn stack(cpu: &CpuAbi, mem: &Guest, offset: u32) -> Result<u32, GuestFault> {
    mem.u32(cpu.esp.wrapping_add(offset))
}

/// One object lookup: the table, its headers, `handle`'s slot times three and
/// its body.
struct Object {
    table: u32,
    headers: u32,
    slot: u32,
    body: u32,
}

/// `mov t,[OBJECTS]; mov d,[t+44h]; and h,0ffffh; lea h,[h+h*2]` and the
/// body's load.
fn object(cpu: &mut CpuAbi, mem: &Guest, handle: u32) -> Result<Object, GuestFault> {
    let table = mem.u32(OBJECTS)?;
    let headers = mem.u32(table.wrapping_add(0x44))?;
    let slot = logic(cpu, handle & 0xffff, 32) * 3;
    let body = mem.u32(headers.wrapping_add(slot * 4).wrapping_add(8))?;
    Ok(Object {
        table,
        headers,
        slot,
        body,
    })
}

fn definition(mem: &Guest, tags: u32, tag: u32) -> Result<u32, GuestFault> {
    mem.u32(tags.wrapping_add((tag & 0xffff) << 4).wrapping_add(8))
}

/// Look up the two rigid bodies joined by the indexed constraint.
/// The first body goes to the stack argument, the second to [EBX].
/// A sentinel in property 2001 overrides the second body's 2002 value.
fn constraint_rigid_bodies(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x7c))?;
    cpu.eax = cpu.edx.wrapping_add(cpu.eax.wrapping_mul(12));
    cpu.eax = mem.u32(cpu.eax.wrapping_add(8))?;
    cpu.edx = mem.u32(cpu.eax.wrapping_add(0xc))?;
    cpu.ecx = mem.u32(cpu.edx.wrapping_add(0x34))?;
    cpu.eax = mem.u32(cpu.eax.wrapping_add(0x10))?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = 0;
    logic(cpu, cpu.ecx, 32);
    push(cpu, mem, cpu.edi)?;
    if cpu.ecx as i32 > 0 {
        cpu.edx = mem.u32(cpu.edx.wrapping_add(0x30))?;
        cpu.edi = cpu.edx;
        loop {
            let key = mem.u32(cpu.edi)?;
            cmp(cpu, key, 0x2002, 32);
            if key == 0x2002 {
                cpu.esi = mem.u32(cpu.edi.wrapping_add(4))?;
                break;
            }
            cpu.esi += 1;
            cpu.edi = cpu.edi.wrapping_add(8);
            cmp(cpu, cpu.esi, cpu.ecx, 32);
            if cpu.esi == cpu.ecx {
                cpu.esi = logic(cpu, 0, 32);
                break;
            }
        }
    } else {
        logic(cpu, 0, 32);
    }
    cpu.ecx = stack(cpu, mem, 0xc)?;
    mem.set_u32(cpu.ecx, cpu.esi)?;

    cpu.edx = mem.u32(cpu.eax.wrapping_add(0x34))?;
    cpu.ecx = 0;
    logic(cpu, cpu.edx, 32);
    if cpu.edx as i32 > 0 {
        cpu.edi = mem.u32(cpu.eax.wrapping_add(0x30))?;
        cpu.esi = cpu.edi;
        while cpu.ecx < cpu.edx {
            let key = mem.u32(cpu.esi)?;
            cmp(cpu, key, 0x2001, 32);
            if key == 0x2001 {
                cpu.ecx = mem.u32(cpu.esi.wrapping_add(4))?;
                cmp(cpu, cpu.ecx, NONE, 32);
                if cpu.ecx == NONE {
                    return finish_constraint(cpu, mem);
                }
                break;
            }
            cpu.ecx += 1;
            cpu.esi = cpu.esi.wrapping_add(8);
            cmp(cpu, cpu.ecx, cpu.edx, 32);
        }

        cpu.ecx = 0;
        logic(cpu, cpu.edx, 32);
        cpu.esi = mem.u32(cpu.eax.wrapping_add(0x30))?;
        cpu.eax = cpu.esi;
        while cpu.ecx < cpu.edx {
            let key = mem.u32(cpu.eax)?;
            cmp(cpu, key, 0x2002, 32);
            if key == 0x2002 {
                cpu.ecx = mem.u32(cpu.eax.wrapping_add(4))?;
                return finish_constraint(cpu, mem);
            }
            cpu.ecx += 1;
            cpu.eax = cpu.eax.wrapping_add(8);
            cmp(cpu, cpu.ecx, cpu.edx, 32);
        }
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.ecx = logic(cpu, 0, 32);
    cpu.esi = pop(cpu, mem)?;
    mem.set_u32(cpu.ebx, cpu.ecx)?;
    mem.ret(cpu, 4)
}

fn finish_constraint(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.set_u32(cpu.ebx, cpu.ecx)?;
    mem.ret(cpu, 4)
}

/// Forgets the pathfinding location the body caches, `none` in `ecx`.
fn forget_pathfinding(cpu: &mut CpuAbi, mem: &mut Guest, body: u32) -> Result<(), GuestFault> {
    for off in [0x354, 0x358, 0x35c, 0x360, 0x364, 0x350] {
        mem.set_u32(body.wrapping_add(off), cpu.ecx)?;
    }
    Ok(())
}

fn dispose_from_old_structure(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let unit = stack(cpu, mem, 4)?;
    let o = object(cpu, mem, unit)?;
    cpu.edx = o.headers;
    cpu.ecx = logic(cpu, NONE, 32);
    cpu.eax = o.body;
    forget_pathfinding(cpu, mem, o.body)?;
    mem.ret(cpu, 4)
}

fn reset_pathfinding_location(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let o = object(cpu, mem, cpu.eax)?;
    cpu.edx = o.headers;
    cpu.ecx = logic(cpu, NONE, 32);
    cpu.eax = o.body;
    forget_pathfinding(cpu, mem, o.body)?;
    mem.ret(cpu, 0)
}

fn place(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let placement = stack(cpu, mem, 8)?;
    cpu.eax = stack(cpu, mem, 4)?;
    cpu.ecx = add(cpu, placement, 0x4c);
    mem.call(cpu, PLACE, 0x0dc4b0)
}

fn place_resume(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    mem.ret(cpu, 8)
}

fn new(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.eax = stack(cpu, mem, 4)?;
    push(cpu, mem, cpu.eax)?;
    mem.call(cpu, RESET, 0x0dc54a)
}

fn new_resume(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    cpu.eax = low8(cpu.eax, 1);
    mem.ret(cpu, 0xc)
}

fn delete(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let unit = stack(cpu, mem, 4)?;
    let o = object(cpu, mem, unit)?;
    (cpu.ecx, cpu.edx, cpu.eax) = (o.table, o.headers, o.body);
    let counted = u32::from(mem.u8(cpu.eax.wrapping_add(0x34b))?);
    cmp(cpu, counted, 1, 8);
    if counted == 1 {
        cpu.eax = mem.u32(GAME_GLOBALS)?;
        let at = cpu.eax.wrapping_add(0x1130);
        let count = mem.u32(at)?;
        let less = step(cpu, count, true);
        mem.set_u32(at, less)?;
    }
    mem.ret(cpu, 4)
}

fn handle_deleted_object(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let unit = stack(cpu, mem, 4)?;
    let o = object(cpu, mem, unit)?;
    (cpu.edx, cpu.eax) = (o.headers, o.body);
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x390))?;
    let deleted = stack(cpu, mem, 8)?;
    cmp(cpu, cpu.ecx, deleted, 32);
    if cpu.ecx == deleted {
        mem.set_u32(cpu.eax.wrapping_add(0x390), NONE)?;
    }
    mem.ret(cpu, 8)
}

fn has_double_sided_surface(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let o = object(cpu, mem, cpu.eax)?;
    cpu.ecx = o.body;
    cpu.edx = mem.u32(o.body.wrapping_add(0x35c))?;
    cpu.eax = low8(o.slot, logic(cpu, 0, 8));
    cmp(cpu, cpu.edx, NONE, 32);
    if cpu.edx == NONE {
        cpu.edx = mem.u32(o.body.wrapping_add(0x354))?;
        cmp(cpu, cpu.edx, NONE, 32);
        if cpu.edx != NONE {
            let other = mem.u32(o.body.wrapping_add(0x360))?;
            cmp(cpu, other, NONE, 32);
            if other == NONE {
                cpu.eax = mem.u32(STRUCTURE)?;
                cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x2c))?;
                let surface = mem.u8(cpu
                    .ecx
                    .wrapping_add(cpu.edx.wrapping_mul(8))
                    .wrapping_add(4))?;
                cpu.eax = low8(cpu.eax, logic(cpu, u32::from(surface) & 1, 8));
            }
        }
    }
    mem.ret(cpu, 0)
}

fn reset(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let entry = cpu.esp;
    cpu.esp = entry.wrapping_sub(8);
    let unit = mem.u32(entry.wrapping_add(4))?;
    let table = mem.u32(OBJECTS)?;
    let headers = mem.u32(table.wrapping_add(0x44))?;
    cpu.xmm[0] = [0; 16];
    push(cpu, mem, cpu.ebx)?;
    let slot = shift(cpu, (unit & 0xffff) * 3, 2, true, 32);
    push(cpu, mem, cpu.ebp)?;
    push(cpu, mem, cpu.esi)?;
    mem.set_u32(cpu.esp.wrapping_add(0xc), slot)?;
    push(cpu, mem, cpu.edi)?;
    let body = mem.u32(headers.wrapping_add(slot).wrapping_add(8))?;
    let tag = mem.u32(body)?;
    let tags = mem.u32(TAGS)?;
    cpu.ecx = definition(mem, tags, tag)?;
    cpu.eax = unit;
    cpu.edx = tags;
    cpu.ebx = 0;
    cpu.ebp = logic(cpu, NONE, 32);
    cpu.edi = body;
    cpu.esi = body.wrapping_add(0x368);
    mem.set_u32(cpu.esp.wrapping_add(0x14), cpu.ecx)?;
    set_u16(mem, body.wrapping_add(0x348), 0)?;
    for off in [0x34a, 0x34b, 0x34e, 0x34f] {
        mem.set_u8(body.wrapping_add(off), 0)?;
    }
    set_u16(mem, body.wrapping_add(0x34c), NONE)?;
    for off in [0x38c, 0x390, 0x394] {
        mem.set_u32(body.wrapping_add(off), NONE)?;
    }
    for off in [0x398, 0x399, 0x39a, 0x39b] {
        mem.set_u8(body.wrapping_add(off), 0)?;
    }
    mem.set_u8(body.wrapping_add(0x39c), 0x7f)?;
    mem.set_u8(body.wrapping_add(0x39d), 0)?;
    mem.set_u8(body.wrapping_add(0x39e), 0)?;
    for off in [0x2c4, 0x3a0, 0x3a4] {
        mem.set_u32(body.wrapping_add(off), 0)?;
    }
    mem.call(cpu, WORLD_POSITION, 0x0de591)
}

fn reset_resume(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    if pc == 0x0de60d {
        cpu.edi = pop(cpu, mem)?;
        cpu.esi = pop(cpu, mem)?;
        cpu.ebp = pop(cpu, mem)?;
        cpu.ebx = pop(cpu, mem)?;
        cpu.esp = add(cpu, cpu.esp, 8);
        return mem.ret(cpu, 4);
    }
    cpu.edx = mem.u32(OBJECTS)?;
    cpu.eax = mem.u32(cpu.edx.wrapping_add(0x44))?;
    cpu.ecx = stack(cpu, mem, 0x10)?;
    cpu.eax = mem.u32(cpu.eax.wrapping_add(cpu.ecx).wrapping_add(8))?;
    cpu.edx = stack(cpu, mem, 0x14)?;
    for off in [0x354, 0x358, 0x35c, 0x360, 0x364, 0x350] {
        mem.set_u32(cpu.eax.wrapping_add(off), cpu.ebp)?;
    }
    let unit_flags = mem.u32(cpu.edx.wrapping_add(0x1f0))?;
    cpu.eax = shift(cpu, unit_flags, 1, false, 32);
    let set = logic(cpu, cpu.eax & 1, 8) != 0;
    let at = cpu.edi.wrapping_add(0x348);
    let byte = u32::from(mem.u8(at)?);
    let byte = logic(cpu, if set { byte | 8 } else { byte & 0xf7 }, 8);
    mem.set_u8(at, byte as u8)?;
    cpu.eax = stack(cpu, mem, 0x1c)?;
    mem.set_u32(cpu.edi.wrapping_add(0x3d8), cpu.ebp)?;
    mem.set_u32(cpu.edi.wrapping_add(0x3e0), cpu.eax)?;
    mem.set_u8(cpu.edi.wrapping_add(0x3dc), cpu.ebx as u8)?;
    mem.set_u32(cpu.edi.wrapping_add(0x3e4), cpu.ebp)?;
    mem.set_u32(cpu.edi.wrapping_add(0x3e8), cpu.ebp)?;
    mem.call(cpu, CHOOSE_PHYSICS, 0x0de60d)
}

/// Dashes the biped in `ecx` at `stack 0`; `bl` forces it.
fn dash(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let table = mem.u32(OBJECTS)?;
    let headers = mem.u32(table.wrapping_add(0x44))?;
    cpu.edx = headers;
    let slot = logic(cpu, cpu.ecx & 0xffff, 32) * 3;
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = stack(cpu, mem, 8)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(headers.wrapping_add(slot * 4).wrapping_add(8))?;
    cpu.eax = logic(cpu, NONE, 32);
    cmp(cpu, cpu.ebp, cpu.eax, 32);
    if cpu.ebp == cpu.eax {
        mem.set_u32(cpu.esi.wrapping_add(0x390), cpu.eax)?;
        cpu.esi = pop(cpu, mem)?;
        cpu.ebp = pop(cpu, mem)?;
        return mem.ret(cpu, 4);
    }
    let state = mem.u8(cpu.esi.wrapping_add(0x3dc))?;
    cpu.edx = low8(cpu.edx, u32::from(state));
    cmp(cpu, u32::from(state), 6, 8);
    push(cpu, mem, cpu.edi)?;
    cpu.edi = cpu.esi.wrapping_add(0x3dc);
    if state == 6 {
        return leave_dash(cpu, mem);
    }
    let at = cpu.esi.wrapping_add(0x349);
    let byte = logic(cpu, u32::from(mem.u8(at)?) & 0xdf, 8);
    mem.set_u8(at, byte as u8)?;
    let forced = logic(cpu, cpu.ebx & 0xff, 8) != 0;
    mem.set_u8(cpu.esi.wrapping_add(0x3aa), 0)?;
    if !forced {
        let target = mem.u32(cpu.esi.wrapping_add(0x13c))?;
        cmp(cpu, target, cpu.eax, 32);
        if target != cpu.eax {
            push(cpu, mem, cpu.ebp)?;
            push(cpu, mem, cpu.ecx)?;
            return mem.call(cpu, CAN_MELEE, 0x0deebb);
        }
    }
    start_dash(cpu, mem)
}

fn start_dash(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    push(cpu, mem, 6)?;
    mem.set_u32(cpu.esi.wrapping_add(0x390), cpu.ebp)?;
    mem.call(cpu, SET_PHYSICS_STATE, 0x0deedc)
}

fn leave_dash(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

fn dash_resume(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    if pc == 0x0deebb {
        if logic(cpu, cpu.eax & 0xff, 8) != 0 {
            return start_dash(cpu, mem);
        }
        mem.set_u32(cpu.esi.wrapping_add(0x390), NONE)?;
        return leave_dash(cpu, mem);
    }
    let forced = logic(cpu, cpu.ebx & 0xff, 8) != 0;
    cpu.eax = cpu.esi.wrapping_add(0x168);
    cpu.edx = mem.u32(cpu.eax)?;
    cpu.ecx = cpu.esi.wrapping_add(0x444);
    mem.set_u32(cpu.ecx, cpu.edx)?;
    cpu.edx = mem.u32(cpu.eax.wrapping_add(4))?;
    cpu.eax = mem.u32(cpu.eax.wrapping_add(8))?;
    mem.set_u32(cpu.ecx.wrapping_add(4), cpu.edx)?;
    mem.set_u8(cpu.esi.wrapping_add(0x3f8), cpu.ebx as u8)?;
    mem.set_u32(cpu.ecx.wrapping_add(8), cpu.eax)?;
    if forced {
        let object_flags = mem.u32(cpu.esi.wrapping_add(0x134))?;
        cpu.ecx = shift(cpu, object_flags, 0x17, false, 32);
        if logic(cpu, cpu.ecx & 1, 8) == 0 {
            let at = cpu.esi.wrapping_add(0x349);
            let byte = logic(cpu, u32::from(mem.u8(at)?) | 0x20, 8);
            mem.set_u8(at, byte as u8)?;
        }
    }
    leave_dash(cpu, mem)
}

fn affected_by_shape_phantom(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let o = object(cpu, mem, cpu.eax)?;
    (cpu.ecx, cpu.edx) = (o.table, o.headers);
    let at = o.body.wrapping_add(0x348);
    let byte = logic(cpu, u32::from(mem.u8(at)?) | 0x80, 8);
    mem.set_u8(at, byte as u8)?;
    cpu.eax = add(cpu, o.body, 0x348);
    mem.ret(cpu, 0)
}

fn is_running_uber_melee(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let o = object(cpu, mem, cpu.eax)?;
    cpu.ecx = o.body;
    let state = mem.u8(o.body.wrapping_add(0x3dc))?;
    cpu.edx = low8(o.headers, u32::from(state));
    cpu.eax = low8(o.slot, logic(cpu, 0, 8));
    cmp(cpu, u32::from(state), 6, 8);
    if state == 6 {
        let running = mem.u8(o.body.wrapping_add(0x3f8))?;
        cpu.edx = low8(cpu.edx, u32::from(running));
        if logic(cpu, u32::from(running), 8) != 0 {
            let word = u32::from(u16_at(mem, o.body.wrapping_add(0x348))?);
            cpu.ecx = shift(cpu, word, 0xd, false, 32);
            if logic(cpu, cpu.ecx & 1, 8) != 0 {
                cpu.eax = low8(cpu.eax, 1);
            }
        }
    }
    mem.ret(cpu, 0)
}

/// Walks the component's constraints from sector `stack 5`, bringing each
/// unvisited neighbour (bitmask `stack 4`) to safety and recursing from it.
fn bring_ragdoll_inside(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let entry = cpu.esp;
    cpu.esp = entry.wrapping_sub(0x10);
    let unit = mem.u32(entry.wrapping_add(4))?;
    let o = object(cpu, mem, unit)?;
    let components = mem.u32(COMPONENTS)?;
    let handle = mem.u32(o.body.wrapping_add(0xb4))?;
    cpu.edx = mem.u32(components.wrapping_add(0x44))?;
    cpu.ecx = components;
    cpu.eax = logic(cpu, handle & 0xffff, 32);
    push(cpu, mem, cpu.ebp)?;
    push(cpu, mem, cpu.edi)?;
    let offset = cpu.eax * 0xa0;
    cpu.eax = mem.u32(offset.wrapping_add(cpu.edx).wrapping_add(0x80))?;
    cpu.edi = add(cpu, offset, cpu.edx);
    cpu.ebp = logic(cpu, 0, 32);
    logic(cpu, cpu.eax, 32);
    mem.set_u32(cpu.esp.wrapping_add(8), cpu.edi)?;
    if cpu.eax as i32 <= 0 {
        return leave_ragdoll(cpu, mem);
    }
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.esi)?;
    next_constraint(cpu, mem)
}

fn next_constraint(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edx = cpu.esp.wrapping_add(0x14);
    push(cpu, mem, cpu.edx)?;
    cpu.ebx = cpu.esp.wrapping_add(0x1c);
    cpu.eax = cpu.ebp;
    cpu.ecx = cpu.edi;
    cpu.esi = logic(cpu, NONE, 32);
    mem.call(cpu, CONSTRAINT_BODIES, 0x0e2446)
}

fn leave_ragdoll(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edi = pop(cpu, mem)?;
    cpu.eax = low8(cpu.eax, 1);
    cpu.ebp = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0x10);
    mem.ret(cpu, 0x1c)
}

/// Stack slots, from the loop's ESP: `+10` the component, `+14` the first
/// body, `+18` the second, and the entry's arguments from `+24`.
fn bring_ragdoll_resume(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x0e2446 => {
            cpu.ecx = stack(cpu, mem, 0x14)?;
            cpu.eax = stack(cpu, mem, 0x38)?;
            cpu.edx = stack(cpu, mem, 0x18)?;
            if cpu.ecx == cpu.eax {
                cpu.esi = cpu.edx;
            }
            cmp(cpu, cpu.edx, cpu.eax, 32);
            if cpu.edx == cpu.eax {
                cpu.esi = cpu.ecx;
            }
            cmp(cpu, cpu.esi, NONE, 32);
            if cpu.esi == NONE {
                return advance_constraint(cpu, mem);
            }
            cpu.edx = stack(cpu, mem, 0x34)?;
            // `test` below replaces the flags of the bit's index and mask.
            cpu.ebx = 1 << (cpu.esi & 0x1f);
            let word = ((cpu.esi as i32) >> 5) as u32;
            cpu.ecx = word;
            cpu.edi = cpu.edx.wrapping_add(word.wrapping_mul(4));
            let seen = mem.u32(cpu.edi)?;
            if logic(cpu, seen & cpu.ebx, 32) != 0 {
                cpu.edi = stack(cpu, mem, 0x10)?;
                return advance_constraint(cpu, mem);
            }
            cpu.ecx = stack(cpu, mem, 0x3c)?;
            cpu.edx = stack(cpu, mem, 0x2c)?;
            push(cpu, mem, cpu.ecx)?;
            cpu.ecx = stack(cpu, mem, 0x28)?;
            push(cpu, mem, cpu.eax)?;
            cpu.eax = stack(cpu, mem, 0x30)?;
            for v in [cpu.ebp, cpu.esi, cpu.edx, cpu.eax, cpu.ecx] {
                push(cpu, mem, v)?;
            }
            mem.call(cpu, BRING_TO_SAFETY, 0x0e2499)
        }
        0x0e2499 => {
            cpu.edx = mem.u32(cpu.edi)?;
            cpu.ecx = stack(cpu, mem, 0x30)?;
            cpu.edx = logic(cpu, cpu.edx | cpu.ebx, 32);
            mem.set_u8(cpu.esp.wrapping_add(0x1c), cpu.eax as u8)?;
            cpu.eax = stack(cpu, mem, 0x34)?;
            mem.set_u32(cpu.edi, cpu.edx)?;
            cpu.edx = stack(cpu, mem, 0x1c)?;
            push(cpu, mem, cpu.edx)?;
            cpu.edx = stack(cpu, mem, 0x30)?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.eax)?;
            cpu.eax = stack(cpu, mem, 0x34)?;
            push(cpu, mem, cpu.ecx)?;
            cpu.ecx = stack(cpu, mem, 0x34)?;
            for v in [cpu.edx, cpu.eax, cpu.ecx] {
                push(cpu, mem, v)?;
            }
            mem.call(cpu, BRING_RAGDOLL, 0x0e24c7)
        }
        _ => {
            cpu.edi = stack(cpu, mem, 0x10)?;
            advance_constraint(cpu, mem)
        }
    }
}

fn advance_constraint(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.eax = mem.u32(cpu.edi.wrapping_add(0x80))?;
    cpu.ebp = cpu.ebp.wrapping_add(1);
    cmp(cpu, cpu.ebp, cpu.eax, 32);
    if (cpu.ebp as i32) < cpu.eax as i32 {
        return next_constraint(cpu, mem);
    }
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    leave_ragdoll(cpu, mem)
}

fn is_stunned(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let o = object(cpu, mem, cpu.eax)?;
    let stun = u32::from(mem.u8(o.body.wrapping_add(0x39d))?);
    cpu.edx = low8(o.headers, stun);
    cpu.ecx = low8(o.table, logic(cpu, 0, 8));
    cmp(cpu, 0, stun, 8);
    let borrow = if stun == 0 { 0 } else { NONE };
    cmp(cpu, 0, borrow, 32);
    cpu.eax = 0u32.wrapping_sub(borrow);
    mem.ret(cpu, 0)
}

fn stop_landing(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let o = object(cpu, mem, cpu.eax)?;
    (cpu.edx, cpu.eax) = (o.headers, o.body);
    cpu.ecx = low8(o.table, logic(cpu, 0, 8));
    set_u16(mem, o.body.wrapping_add(0x34c), NONE)?;
    mem.set_u8(o.body.wrapping_add(0x34e), 0)?;
    mem.set_u8(o.body.wrapping_add(0x34f), 0)?;
    mem.ret(cpu, 0)
}

fn resurrect(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let o = object(cpu, mem, cpu.esi)?;
    (cpu.ecx, cpu.edx) = (o.table, o.headers);
    push(cpu, mem, cpu.edi)?;
    cpu.edi = o.body;
    push(cpu, mem, 1)?;
    cpu.eax = cpu.esi;
    mem.call(cpu, SET_DEAD_PHYSICS_STATE, 0x0e4bf1)
}

fn resurrect_resume(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x0e4bf1 => {
            cpu.eax = cpu.esi;
            mem.call(cpu, CHOOSE_PHYSICS, 0x0e4bf8)
        }
        0x0e4bf8 => {
            let byte = u32::from(mem.u8(cpu.edi.wrapping_add(0xc0))?);
            cpu.eax = low8(cpu.eax, shift(cpu, byte, 6, false, 8));
            let keep = logic(cpu, cpu.eax & 1, 8) != 0;
            cpu.edi = pop(cpu, mem)?;
            if keep {
                return mem.ret(cpu, 0);
            }
            push(cpu, mem, cpu.esi)?;
            mem.call(cpu, DELETE_OBJECT, 0x0e4c0c)
        }
        _ => mem.ret(cpu, 0),
    }
}

fn early_mover_deleted(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let o = object(cpu, mem, cpu.esi)?;
    (cpu.ecx, cpu.edx, cpu.eax) = (o.table, o.headers, o.body);
    let state = u32::from(mem.u8(o.body.wrapping_add(0x3dc))?);
    cmp(cpu, state, 3, 8);
    if state != 3 {
        return mem.ret(cpu, 0);
    }
    cpu.ecx = o.body.wrapping_add(0x3ec);
    cpu.eax = low8(cpu.eax, logic(cpu, 0, 8));
    push(cpu, mem, cpu.esi)?;
    mem.set_u8(cpu.ecx.wrapping_add(0xd), 0)?;
    mem.set_u8(cpu.ecx.wrapping_add(0xc), 0)?;
    mem.call(cpu, STOP_PHANTOM, 0x0e4c44)
}

fn early_mover_resume(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    if pc == 0x0e4c44 {
        push(cpu, mem, 1)?;
        cpu.eax = cpu.esi;
        return mem.call(cpu, SET_DEAD_PHYSICS_STATE, 0x0e4c4d);
    }
    mem.ret(cpu, 0)
}

/// A biped in physics state 1 asks whether it is dead, as a tail call.
fn should_override_deactivation(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    mem.set_u32(cpu.esp.wrapping_sub(4), cpu.ebx)?;
    mem.set_u32(cpu.esp.wrapping_sub(8), cpu.esi)?;
    let o = object(cpu, mem, cpu.eax)?;
    cpu.ecx = o.body;
    let state = u32::from(mem.u8(o.body.wrapping_add(0x3dc))?);
    cpu.edx = low8(cpu.edx, logic(cpu, 0, 8));
    cmp(cpu, state, 1, 8);
    if state == 1 {
        return Ok(TransferAbi::jump(IS_DEAD));
    }
    cpu.eax = low8(cpu.eax, cpu.edx);
    mem.ret(cpu, 0)
}

/// The readied weapon, or the parent seat's when the unit in `ebx` drives it.
fn current_weapon(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = mem.u32(OBJECTS)?;
    cpu.ecx = mem.u32(cpu.ebp.wrapping_add(0x44))?;
    cpu.eax = logic(cpu, cpu.ebx & 0xffff, 32);
    push(cpu, mem, cpu.esi)?;
    cpu.esi = shift(cpu, cpu.eax * 3, 2, true, 32);
    cpu.eax = mem.u32(cpu.ecx.wrapping_add(cpu.esi).wrapping_add(8))?;
    cpu.edx = mem.u32(cpu.eax.wrapping_add(0x14))?;
    cmp(cpu, cpu.edx, NONE, 32);
    push(cpu, mem, cpu.edi)?;
    if cpu.edx != NONE {
        let slot = logic(cpu, cpu.edx & 0xffff, 32) * 3;
        cpu.edi = mem.u32(cpu.ecx.wrapping_add(slot * 4).wrapping_add(8))?;
        let kind = u32::from(mem.u8(cpu.edi.wrapping_add(0xaa))?);
        cpu.ecx = low8(cpu.ecx, kind);
        // A count of 0 leaves the flags, which `test` then sets.
        cpu.eax = 1u32.wrapping_shl(kind);
        if logic(cpu, cpu.eax & 3, 8) != 0 {
            let driver = mem.u32(cpu.edi.wrapping_add(0x24c))?;
            cmp(cpu, driver, cpu.ebx, 32);
            if driver == cpu.ebx {
                push(cpu, mem, 0)?;
                push(cpu, mem, cpu.edx)?;
                return mem.call(cpu, WEAPON_IN_SLOT, 0x0e52d4);
            }
        }
    }
    readied_weapon(cpu, mem)
}

fn current_weapon_resume(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    cmp(cpu, cpu.eax, NONE, 32);
    if cpu.eax != NONE {
        return leave_weapon(cpu, mem);
    }
    readied_weapon(cpu, mem)
}

fn readied_weapon(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.ecx = mem.u32(cpu.ebp.wrapping_add(0x44))?;
    cpu.esi = mem.u32(cpu.ecx.wrapping_add(cpu.esi).wrapping_add(8))?;
    let current = mem.u8(cpu.esi.wrapping_add(0x212))? as i8;
    cpu.ecx = cpu.ecx & !0xffff | u32::from(current as u16);
    cpu.eax = logic(cpu, NONE, 32);
    cmp(cpu, cpu.ecx, 0xffff, 16);
    if current != -1 {
        cpu.edx = current as u32;
        let at = cpu
            .esi
            .wrapping_add(cpu.edx.wrapping_mul(4))
            .wrapping_add(0x218);
        cpu.eax = mem.u32(at)?;
    }
    leave_weapon(cpu, mem)
}

fn leave_weapon(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// Sets physics state `state` for the biped in `esi`, then moves it to
/// `stack 0`.
fn enter_translated(cpu: &mut CpuAbi, mem: &mut Guest, state: u32, resume: u32) -> Exit {
    let o = object(cpu, mem, cpu.esi)?;
    (cpu.ecx, cpu.edx, cpu.eax) = (o.table, o.headers, o.body);
    push(cpu, mem, cpu.edi)?;
    push(cpu, mem, state)?;
    cpu.edi = o.body.wrapping_add(0x3dc);
    set_u16(mem, o.body.wrapping_add(0x34c), NONE)?;
    mem.set_u8(o.body.wrapping_add(0x34e), 0)?;
    mem.set_u8(o.body.wrapping_add(0x34f), 0)?;
    mem.call(cpu, SET_PHYSICS_STATE, resume)
}

fn enter_posture_physics(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    enter_translated(cpu, mem, 4, 0x0e56cc)
}

fn enter_climbing_physics(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    enter_translated(cpu, mem, 5, 0x0e572c)
}

fn translate_resume(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    let next = match pc {
        0x0e56cc => 0x0e56de,
        0x0e572c => 0x0e573e,
        _ => {
            cpu.edi = pop(cpu, mem)?;
            return mem.ret(cpu, 4);
        }
    };
    cpu.eax = stack(cpu, mem, 8)?;
    push(cpu, mem, 0)?;
    push(cpu, mem, 0)?;
    push(cpu, mem, cpu.esi)?;
    cpu.edx = logic(cpu, 0, 32);
    cpu.ecx = logic(cpu, 0, 32);
    mem.call(cpu, SET_TRANSLATION, next)
}

fn enter_flying_physics(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    push(cpu, mem, cpu.esi)?;
    let o = object(cpu, mem, cpu.eax)?;
    (cpu.ecx, cpu.edx, cpu.eax, cpu.esi) = (o.table, o.headers, o.slot, o.body);
    push(cpu, mem, cpu.edi)?;
    push(cpu, mem, 2)?;
    cpu.edi = cpu.esi.wrapping_add(0x3dc);
    mem.call(cpu, SET_PHYSICS_STATE, 0x0e5774)
}

fn flying_resume(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    cpu.eax = low8(cpu.eax, logic(cpu, 0, 8));
    cpu.edi = pop(cpu, mem)?;
    set_u16(mem, cpu.esi.wrapping_add(0x34c), NONE)?;
    mem.set_u8(cpu.esi.wrapping_add(0x34e), 0)?;
    mem.set_u8(cpu.esi.wrapping_add(0x34f), 0)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn enter_dead_physics(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    push(cpu, mem, cpu.esi)?;
    let o = object(cpu, mem, cpu.ebx)?;
    (cpu.ecx, cpu.edx, cpu.eax, cpu.esi) = (o.table, o.headers, o.slot, o.body);
    push(cpu, mem, cpu.edi)?;
    push(cpu, mem, 3)?;
    cpu.edi = cpu.esi.wrapping_add(0x3dc);
    mem.call(cpu, SET_PHYSICS_STATE, 0x0e57b6)
}

fn dead_resume(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    if pc == 0x0e57b6 {
        cpu.eax = cpu.ebx;
        return mem.call(cpu, IS_DEAD, 0x0e57bd);
    }
    if logic(cpu, cpu.eax & 0xff, 8) != 0 {
        cpu.eax = low8(cpu.eax, logic(cpu, 0, 8));
        mem.set_u8(cpu.esi.wrapping_add(0x3f9), 0)?;
        mem.set_u8(cpu.esi.wrapping_add(0x3f8), 0)?;
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn physics_are_localized(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let o = object(cpu, mem, cpu.eax)?;
    (cpu.ecx, cpu.edx) = (o.body, o.headers);
    mem.set_u32(cpu.esp.wrapping_sub(4), cpu.esi)?;
    let platform = mem.u32(o.body.wrapping_add(0x3e8))?;
    cpu.eax = low8(o.slot, logic(cpu, 0, 8));
    cmp(cpu, platform, NONE, 32);
    if platform != NONE {
        let object_flags = u32::from(u16_at(mem, o.body.wrapping_add(0xc0))?);
        cpu.edx = cpu.edx & !0xffff | object_flags;
        mem.set_u32(cpu.esp.wrapping_sub(8), cpu.ebx)?;
        let half = shift(cpu, object_flags, 1, false, 8);
        let mut local = logic(cpu, half & 1, 8) != 0;
        if !local {
            let quarter = shift(cpu, object_flags, 2, false, 8);
            cpu.edx = low8(cpu.edx, quarter);
            local = logic(cpu, quarter & 1, 8) != 0;
            if !local {
                let previous = mem.u32(o.body.wrapping_add(0x3e4))?;
                cmp(cpu, platform, previous, 32);
                local = platform == previous;
            }
        }
        if local {
            cpu.eax = low8(cpu.eax, 1);
        }
    }
    mem.ret(cpu, 0)
}

fn default_movement_type(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let o = object(cpu, mem, cpu.eax)?;
    (cpu.ecx, cpu.edx, cpu.eax) = (o.table, o.headers, o.body);
    let byte = u32::from(mem.u8(o.body.wrapping_add(0x10a))?);
    cpu.ecx = low8(cpu.ecx, shift(cpu, byte, 2, false, 8));
    if logic(cpu, cpu.ecx & 1, 8) != 0 {
        cpu.eax = 3;
        return mem.ret(cpu, 0);
    }
    let tag = mem.u32(cpu.eax)?;
    cpu.eax = mem.u32(TAGS)?;
    let tag = logic(cpu, tag & 0xffff, 32);
    cpu.edx = shift(cpu, tag, 4, true, 32);
    cpu.ecx = mem.u32(cpu.edx.wrapping_add(cpu.eax).wrapping_add(8))?;
    let biped_flags = mem.u32(cpu.ecx.wrapping_add(0x264))?;
    cpu.edx = shift(cpu, biped_flags, 4, false, 32);
    let set = logic(cpu, cpu.edx & 1, 8);
    cpu.eax = step(cpu, set, false);
    mem.ret(cpu, 0)
}

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

/// The callees the lift must keep: those this module does not replace.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    SITES
        .iter()
        .flat_map(|s| s.callees.iter().copied())
        .filter(|&t| SITES.binary_search_by_key(&t, |s| s.entry).is_err())
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown biped query at {entry:#x}"))?;
        let site = &SITES[index];
        let resumes = site.resume.map_or(&[][..], |(pcs, _)| pcs);
        ensure!(
            dispatch.override_name(entry).is_none()
                && !resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate biped query or resume at {entry:#x}"
        );
        ensure!(
            fnv1a(x.bytes_at(entry, site.len as usize)?) == site.hash,
            "unexpected biped query at {entry:#x}"
        );
        let run = site.run;
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| run(cpu, &mut ctx.memory()));
        if let Some((pcs, resume)) = site.resume {
            dispatch.implement_resumes(entry, pcs, move |cpu, ctx, pc| {
                resume(cpu, &mut ctx.memory(), pc)
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}
