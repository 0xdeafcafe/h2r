//! Retail's unit and unit animation methods (`units`, `unit_animation`) that
//! do no floating point arithmetic. Registers, flags, stack slots and guest
//! memory are left as retail leaves them, and every callee stays one guest
//! call. A site binds only the whole retail body, by length and hash.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{fnv64, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use runtime::{
    CpuAbi, Dispatch, Guest, GuestFault, TransferAbi,
    guest::{Access, FaultReason},
};
use xbe::Xbe;

#[cfg(test)]
mod tests;

pub(crate) const FEATURE: &str = "host:unit_animation_method";
pub(crate) const NAME: &str = "Unit animation method";

/// The object table; its `+44` the headers, 12 bytes each, `+8` the body.
const OBJECTS: u32 = 0x4e_0300;
/// The tag instances, 16 bytes each, `+8` the definition.
const TAGS: u32 = 0x4e_3b44;
const GAME_GLOBALS: u32 = 0x4e_034c;
const GAME_OPTIONS: u32 = 0x4e_6948;
const PREDICTION: u32 = 0x4e_8c24;
/// The float the animation resets load, retail's `.rdata`.
const FULL_WEIGHT: u32 = 0x45_dbc0;
/// The float the nearest-seat search starts from.
const SEAT_DISTANCE: u32 = 0x44_aed4;
const NONE: u32 = u32::MAX;
/// A handle's slot is 16 bits, so a chain of more links than this repeats a
/// body: a cycle, which retail would spin on and a host must not.
const MAXIMUM_LINKS: u32 = 0x1_0000;

const DELETE_OBJECT: u32 = 0x0b_8540;
const MARKERS: u32 = 0x0b_8d30;
const CONNECT: u32 = 0x0b_8b70;
const WAKE: u32 = 0x0b_58c0;
const PLACEMENT: u32 = 0x0b_7930;
const NEW_OBJECT: u32 = 0x0b_7b40;
const ATTACH: u32 = 0x0b_b950;
const PREDICT_RELEASE: u32 = 0x0a_7bc0;
const PREDICT_EQUIP: u32 = 0x0a_9440;
const PREDICT_DROP: u32 = 0x0a_94b0;
const PREDICT_UNEQUIP: u32 = 0x0a_9500;
const SEATS: u32 = 0x0c_8a40;
const SEAT_BY_LABEL: u32 = 0x0c_8f60;
const SEAT_ENTRANCE: u32 = 0x0c_9040;
const NEARBY_SEATS: u32 = 0x0c_8bb0;
const UPDATE_DRIVER: u32 = 0x0c_c810;
const INITIAL_WEAPONS: u32 = 0x0c_cab0;
const DELETE_WEAPONS: u32 = 0x0c_cf20;
const ADD_WEAPON: u32 = 0x0c_d0c0;
const HAS_WEAPON: u32 = 0x0c_d5c0;
const WEAPON_GONE: u32 = 0x0c_ea00;
const DROP_ITEM: u32 = 0x0c_e470;
const THROW_ITEM: u32 = 0x0c_e6b0;
const DROP_SLOT: u32 = 0x0c_e920;
const ACTIVE_WEAPON: u32 = 0x0c_bd80;
const SEND_SEAT: u32 = 0x0d_b5c0;
const RESURRECT_BIPED: u32 = 0x0e_4bd0;
const ADD_ACTION: u32 = 0x0e_68c0;
const START_ACTION: u32 = 0x0e_6900;
const STOP_ACTION: u32 = 0x0e_69c0;
const HAS_ACTION: u32 = 0x0e_6fe0;
const ITEM_HIDE: u32 = 0x10_1010;
const ITEM_DETACH: u32 = 0x10_ca80;
const ITEM_RELEASE: u32 = 0x10_cdf0;
const ITEM_ATTACH: u32 = 0x10_cec0;
const SEAT_AND_STATE: u32 = 0x10_f630;
const SET_STATE: u32 = 0x10_f430;
const STOP_IMPULSES: u32 = 0x11_4240;
const SOUND_HANDLE: u32 = 0x16_bae0;
const KEY_TIME: u32 = 0x1c_6ee0;
const WEAPON_ANIMATION: u32 = 0x1c_c3f0;
const IMPULSE_ANIMATION: u32 = 0x1d_bc80;

type Exit = Result<TransferAbi, GuestFault>;
type Run = fn(&mut CpuAbi, &mut Guest) -> Exit;
type Resume = fn(&mut CpuAbi, &mut Guest, u32) -> Exit;

#[derive(Clone, Copy)]
struct Site {
    entry: u32,
    len: u32,
    /// FNV-1a 64 of the retail body.
    hash: u64,
    run: Run,
    resume: Option<(&'static [u32], Resume)>,
    callees: &'static [u32],
}

const fn site(entry: u32, len: u32, hash: u64, run: Run) -> Site {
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
    site(0x0c4820, 83, 0x692a_9ead_7867_33e0, create_children)
        .calling(&[INITIAL_WEAPONS, START_ACTION, UPDATE_DRIVER], &[0x0c4830, 0x0c4865, 0x0c486b], create_children_resume),
    site(0x0c4880, 104, 0x3dfb_0482_373c_4186, delete)
        .calling(&[DELETE_WEAPONS, DELETE_OBJECT], &[0x0c48c1, 0x0c48dd], delete_resume),
    site(0x0c6fb0, 182, 0x56ad_c025_84a7_f76f, test_entrance_markers)
        .calling(&[MARKERS, SEAT_ENTRANCE], &[0x0c7011, 0x0c7041], entrance_resume),
    site(0x0c8960, 165, 0xd4e5_4fbf_896a_dc10, rotate_zoom_level).jumping(&[ITEM_HIDE]),
    site(0x0c8b80, 34, 0xb590_be02_0e39_98aa, all_seats)
        .calling(&[SEATS], &[0x0c8b9a], all_seats_resume),
    site(0x0c8ef0, 110, 0x2815_96c4_d996_9c52, find_nearby_seat)
        .calling(&[NEARBY_SEATS], &[0x0c8f3d], nearby_resume),
    site(0x0caf00, 92, 0xc989_1067_b461_3279, resurrect).calling(
        &[CONNECT, ATTACH, SEND_SEAT, RESURRECT_BIPED],
        &[0x0caf25, 0x0caf30, 0x0caf36, 0x0caf59],
        resurrect_resume,
    ),
    site(0x0cbd80, 217, 0x235e_8d05_bccd_6725, active_primary_weapon)
        .calling(&[ACTIVE_WEAPON], &[0x0cbe3b], active_weapon_resume),
    site(0x0cbf40, 30, 0x3b1f_04de_a250_733a, controllable),
    site(0x0cc0c0, 161, 0x3cbc_cd0d_0f35_f1b2, is_overcharging_weapon),
    site(0x0ccab0, 199, 0xffbf_8e6c_4b4d_9227, add_initial_weapons).calling(
        &[PLACEMENT, NEW_OBJECT, HAS_WEAPON, ADD_WEAPON, DELETE_OBJECT],
        &[0x0ccb0f, 0x0ccb17, 0x0ccb4b, 0x0ccb58, 0x0ccb62],
        initial_weapons_resume,
    ),
    site(0x0ccb80, 28, 0x4840_bfc5_0990_f963, current_equipment),
    site(0x0ccd20, 51, 0x05b9_280c_7b57_ae31, delete_current_equipment)
        .calling(&[DELETE_OBJECT], &[0x0ccd47], delete_equipment_resume),
    site(0x0ccf20, 197, 0x6e5f_91c3_69ae_4846, delete_all_weapons)
        .calling(&[DROP_ITEM, WAKE, WEAPON_GONE], &[0x0ccf81, 0x0ccfb9, 0x0ccfc0], delete_weapons_resume),
    site(0x0ce040, 126, 0x7701_bd6b_f6eb_6480, prepare_to_change_seats).calling(
        &[STOP_ACTION, START_ACTION, STOP_IMPULSES],
        &[0x0ce050, 0x0ce05c, 0x0ce065, 0x0ce071, 0x0ce07d, 0x0ce0b2, 0x0ce0b9],
        change_seats_resume,
    ),
    site(0x0ce470, 163, 0x9ced_d4b6_f0ad_a938, drop_item).calling(
        &[ITEM_RELEASE, ITEM_DETACH, DELETE_OBJECT, THROW_ITEM],
        &[0x0ce4cb, 0x0ce4d4, 0x0ce4df, 0x0ce4fd, 0x0ce511],
        drop_item_resume,
    ),
    site(0x0cece0, 74, 0x7e99_4b7e_1d00_0497, drop_hidden_weapons)
        .calling(&[DROP_SLOT], &[0x0ced20], hidden_weapons_resume),
    site(0x0d0870, 189, 0xdf4f_737c_c480_3c56, show_weapon)
        .calling(&[MARKERS, ITEM_ATTACH], &[0x0d0906, 0x0d0925], show_weapon_resume),
    site(0x0d0c10, 261, 0x6254_4acb_e7b6_4bff, update_predicted_vehicle).calling(
        &[HAS_ACTION, STOP_ACTION, ADD_ACTION, START_ACTION],
        &[0x0d0c71, 0x0d0c86, 0x0d0c92, 0x0d0ca2, 0x0d0cb2, 0x0d0cc1, 0x0d0cf6, 0x0d0d0f],
        predicted_vehicle_resume,
    ),
    site(0x0d0d20, 154, 0x99fa_6735_2ab5_df73, update_predicted_controller).calling(
        &[PREDICT_DROP, SOUND_HANDLE, PREDICT_EQUIP, PREDICT_RELEASE, PREDICT_UNEQUIP],
        &[0x0d0d64, 0x0d0d7e, 0x0d0d8b, 0x0d0da7, 0x0d0db7],
        predicted_controller_resume,
    ),
    site(0x0d0f30, 206, 0x0859_0328_9514_fe40, evict_parent_occupant).calling(
        &[SEAT_BY_LABEL, START_ACTION, UPDATE_DRIVER],
        &[0x0d0fbf, 0x0d0fe9, 0x0d0ff3],
        evict_resume,
    ),
    site(0x0d12b0, 165, 0xeb90_6806_689a_1815, seat_try_opening)
        .calling(&[START_ACTION], &[0x0d134e], seat_action_resume),
    site(0x0d1360, 165, 0x57ae_1336_846a_9b06, seat_try_closing)
        .calling(&[START_ACTION], &[0x0d13fe], seat_action_resume),
    site(0x10f040, 402, 0x285a_8b6a_1d59_6118, stop_animations),
    site(0x10f3b0, 122, 0x4340_325e_a11f_1a19, test_seat_and_impulse)
        .calling(&[IMPULSE_ANIMATION], &[0x10f41e], impulse_resume),
    site(0x10f5c0, 36, 0xa1cc_ac33_e559_d70a, set_seat_and_state)
        .calling(&[SET_STATE], &[0x10f5e1], set_state_resume),
    site(0x10f630, 81, 0x93cd_8925_dc70_223a, seat_and_state),
    site(0x10f7f0, 35, 0x8244_dfb7_5ad4_39fc, primary_key_time).jumping(&[KEY_TIME]),
    site(0x10f8f0, 59, 0x8a3d_e9aa_5c26_3000, action_name),
    site(0x10fcd0, 101, 0x38cf_0f37_5c8a_ee88, test_weapon)
        .calling(&[WEAPON_ANIMATION], &[0x10fd26], test_weapon_resume),
    site(0x113870, 156, 0x3652_9db6_f971_3931, reset_interpolators),
    site(0x113da0, 69, 0x8ac2_03dc_68e4_1b1b, weapon_raised),
    site(0x114040, 98, 0xbddb_7873_86d3_bd74, is_running_action)
        .calling(&[SEAT_AND_STATE], &[0x11408e], running_action_resume),
    site(0x114240, 235, 0xcf16_965d_10dc_0a2d, stop_parallel_impulses),
];

// The status flags an instruction leaves; an undefined one reads clear.

const CF: u32 = 1;
const PF: u32 = 4;
const AF: u32 = 0x10;
const ZF: u32 = 0x40;
const SF: u32 = 0x80;
const OF: u32 = 0x800;
const STATUS: u32 = CF | PF | AF | ZF | SF | OF;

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

/// `cmp` or `sub` of the low `bits`.
fn cmp(cpu: &mut CpuAbi, a: u32, b: u32, bits: u32) {
    let (x, y) = (a << (32 - bits), b << (32 - bits));
    let r = x.wrapping_sub(y);
    let set = szp(r >> (32 - bits), bits)
        | when(x < y, CF)
        | when(((x ^ y) & (x ^ r)) >> 31 != 0, OF)
        | when((a ^ b ^ a.wrapping_sub(b)) & 0x10 != 0, AF);
    flags(cpu, STATUS, set, 0);
}

fn add(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    let (r, carry) = a.overflowing_add(b);
    let set = szp(r, 32)
        | when(carry, CF)
        | when(((a ^ r) & (b ^ r)) >> 31 != 0, OF)
        | when((a ^ b ^ r) & 0x10 != 0, AF);
    flags(cpu, STATUS, set, 0);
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

/// `sub esp,n` and `add esp,n`.
fn reserve(cpu: &mut CpuAbi, n: u32) {
    cmp(cpu, cpu.esp, n, 32);
    cpu.esp = cpu.esp.wrapping_sub(n);
}

fn release(cpu: &mut CpuAbi, n: u32) {
    cpu.esp = add(cpu, cpu.esp, n);
}

/// A 32-bit `shl` or `shr` by 2 or more, which leaves OF and AF undefined.
fn shift(cpu: &mut CpuAbi, a: u32, count: u32, left: bool) -> u32 {
    let (r, carry) = if left {
        (a << count, a >> (32 - count) & 1)
    } else {
        (a >> count, a >> (count - 1) & 1)
    };
    flags(cpu, CF | PF | ZF | SF, szp(r, 32) | carry, AF | OF);
    r
}

fn low8(old: u32, v: u32) -> u32 {
    old & !0xff | v & 0xff
}

fn low16(old: u32, v: u32) -> u32 {
    old & !0xffff | v & 0xffff
}

fn sx8(v: u8) -> u32 {
    v as i8 as u32
}

fn sx16(v: u16) -> u32 {
    v as i16 as u32
}

fn at(base: u32, offset: u32) -> u32 {
    base.wrapping_add(offset)
}

fn u8_at(mem: &Guest, base: u32, offset: u32) -> Result<u8, GuestFault> {
    mem.u8(at(base, offset))
}

fn u16_at(mem: &Guest, base: u32, offset: u32) -> Result<u16, GuestFault> {
    Ok(u16::from_le_bytes(mem.read(at(base, offset))?))
}

fn word(mem: &Guest, base: u32, offset: u32) -> Result<u32, GuestFault> {
    mem.u32(at(base, offset))
}

fn put8(mem: &mut Guest, base: u32, offset: u32, v: u32) -> Result<(), GuestFault> {
    mem.set_u8(at(base, offset), v as u8)
}

fn put16(mem: &mut Guest, base: u32, offset: u32, v: u32) -> Result<(), GuestFault> {
    mem.write(at(base, offset), (v as u16).to_le_bytes())
}

fn put(mem: &mut Guest, base: u32, offset: u32, v: u32) -> Result<(), GuestFault> {
    mem.set_u32(at(base, offset), v)
}

fn zero_words(mem: &mut Guest, base: u32, offset: u32, count: u32) -> Result<(), GuestFault> {
    (0..count).try_for_each(|i| put(mem, base, offset + i * 4, 0))
}

/// `and h,0ffffh; lea h,[h+h*2]`: the handle's slot times three.
fn slot(cpu: &mut CpuAbi, handle: u32) -> u32 {
    logic(cpu, handle & 0xffff, 32) * 3
}

fn body(mem: &Guest, headers: u32, slot: u32) -> Result<u32, GuestFault> {
    word(mem, headers, slot * 4 + 8)
}

/// The object table, its headers, `handle`'s slot and its body.
fn object(cpu: &mut CpuAbi, mem: &Guest, handle: u32) -> Result<(u32, u32, u32, u32), GuestFault> {
    let table = mem.u32(OBJECTS)?;
    let headers = word(mem, table, 0x44)?;
    let slot = slot(cpu, handle);
    Ok((table, headers, slot, body(mem, headers, slot)?))
}

fn controllable(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let (table, headers, _, body) = object(cpu, mem, cpu.eax)?;
    (cpu.ecx, cpu.edx) = (table, headers);
    let bit = u32::from(u8_at(mem, body, 0x134)?) & 1;
    cpu.eax = low8(body, logic(cpu, bit, 8));
    mem.ret(cpu, 0)
}

fn current_equipment(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let (table, headers, _, body) = object(cpu, mem, cpu.eax)?;
    (cpu.ecx, cpu.edx) = (table, headers);
    cpu.eax = word(mem, body, 0x238)?;
    mem.ret(cpu, 0)
}

fn delete_current_equipment(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let (table, headers, _, body) = object(cpu, mem, cpu.eax)?;
    (cpu.ecx, cpu.edx) = (table, headers);
    push(cpu, mem, cpu.esi)?;
    cpu.esi = body;
    cpu.eax = word(mem, body, 0x238)?;
    cmp(cpu, cpu.eax, NONE, 32);
    if cpu.eax == NONE {
        cpu.esi = pop(cpu, mem)?;
        return mem.ret(cpu, 0);
    }
    push(cpu, mem, cpu.eax)?;
    mem.call(cpu, DELETE_OBJECT, 0x0ccd47)
}

fn delete_equipment_resume(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    put(mem, cpu.esi, 0x238, NONE)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn set_seat_and_state(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.eax = word(mem, cpu.esp, 8)?;
    push(cpu, mem, 0)?;
    push(cpu, mem, cpu.eax)?;
    cpu.eax = word(mem, cpu.esp, 0xc)?;
    for v in [cpu.ecx, 0x0700_0101, 0x0700_0101, cpu.edx, cpu.eax] {
        push(cpu, mem, v)?;
    }
    cpu.eax = word(mem, cpu.esp, 0x28)?;
    mem.call(cpu, SET_STATE, 0x10f5e1)
}

fn set_state_resume(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    mem.ret(cpu, 0xc)
}

fn primary_key_time(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let (_, headers, _, body) = object(cpu, mem, cpu.eax)?;
    (cpu.ecx, cpu.edx) = (body, headers);
    cpu.eax = sx16(u16_at(mem, body, 0x12a)?);
    cpu.eax = add(cpu, cpu.eax, body);
    Ok(TransferAbi::jump(KEY_TIME))
}

fn action_name(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let (_, headers, _, body) = object(cpu, mem, cpu.eax)?;
    cpu.edx = headers;
    cpu.ecx = sx16(u16_at(mem, body, 0x33e)?);
    cpu.ecx = at(at(cpu.ecx, body), 0x9c);
    cpu.edx = mem.u32(cpu.ecx)?;
    cpu.eax = logic(cpu, NONE, 32);
    cmp(cpu, cpu.edx, NONE, 32);
    if cpu.edx != NONE {
        let state = u32::from(u16_at(mem, cpu.ecx, 6)?);
        cmp(cpu, state, 0xffff, 16);
        if state != 0xffff {
            cpu.eax = word(mem, cpu.ecx, 8)?;
        }
    }
    mem.ret(cpu, 0)
}

fn weapon_raised(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let (_, headers, _, body) = object(cpu, mem, cpu.eax)?;
    cpu.edx = headers;
    cpu.eax = sx16(u16_at(mem, body, 0x33e)?);
    cpu.eax = add(cpu, cpu.eax, body);
    let raised = u32::from(u8_at(mem, cpu.eax, 0x89)?);
    cpu.ecx = low8(body, logic(cpu, raised, 8));
    let mut answer = true;
    if raised != 0 {
        let blend = u32::from(u8_at(mem, cpu.eax, 0x8b)?);
        cpu.ecx = low8(cpu.ecx, blend);
        answer = logic(cpu, blend & 1, 8) == 0 && logic(cpu, blend & 2, 8) != 0;
    }
    cpu.eax = if answer { 1 } else { logic(cpu, 0, 32) };
    mem.ret(cpu, 0)
}

fn all_seats(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    push(cpu, mem, cpu.ecx)?;
    push(cpu, mem, cpu.eax)?;
    cpu.eax = word(mem, cpu.esp, 0xc)?;
    cpu.ecx = at(cpu.esp, 4);
    for v in [cpu.ecx, cpu.edx, cpu.eax] {
        push(cpu, mem, v)?;
    }
    put(mem, cpu.esp, 0x10, 0)?;
    mem.call(cpu, SEATS, 0x0c8b9a)
}

fn all_seats_resume(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    cpu.eax = low16(cpu.eax, u32::from(u16_at(mem, cpu.esp, 0)?));
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// The loop head of `drop_hidden_weapons`: every slot that neither hand
/// holds is dropped.
fn hidden_weapons_from(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    loop {
        cpu.eax = sx8(u8_at(mem, cpu.edi, 0x212)?);
        cmp(cpu, cpu.esi, cpu.eax, 32);
        if cpu.esi != cpu.eax {
            cpu.ecx = sx8(u8_at(mem, cpu.edi, 0x213)?);
            cmp(cpu, cpu.esi, cpu.ecx, 32);
            if cpu.esi != cpu.ecx {
                for v in [0, 0, cpu.esi] {
                    push(cpu, mem, v)?;
                }
                return mem.call(cpu, DROP_SLOT, 0x0ced20);
            }
        }
        if !next_hidden_weapon(cpu) {
            return leave_hidden_weapons(cpu, mem);
        }
    }
}

fn next_hidden_weapon(cpu: &mut CpuAbi) -> bool {
    cpu.esi = step(cpu, cpu.esi, false);
    cmp(cpu, cpu.esi, 4, 32);
    (cpu.esi as i32) < 4
}

fn leave_hidden_weapons(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn drop_hidden_weapons(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let table = mem.u32(OBJECTS)?;
    let headers = word(mem, table, 0x44)?;
    (cpu.ecx, cpu.edx) = (table, headers);
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = cpu.eax;
    let slot = slot(cpu, cpu.eax);
    push(cpu, mem, cpu.esi)?;
    cpu.eax = slot;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = body(mem, headers, slot)?;
    cpu.esi = logic(cpu, 0, 32);
    hidden_weapons_from(cpu, mem)
}

fn hidden_weapons_resume(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    if next_hidden_weapon(cpu) {
        hidden_weapons_from(cpu, mem)
    } else {
        leave_hidden_weapons(cpu, mem)
    }
}

fn seat_and_state(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let table = mem.u32(OBJECTS)?;
    cpu.ecx = word(mem, table, 0x44)?;
    let slot = slot(cpu, cpu.eax);
    cpu.eax = body(mem, cpu.ecx, slot)?;
    cpu.ecx = sx16(u16_at(mem, cpu.eax, 0x12a)?);
    cpu.ecx = add(cpu, cpu.ecx, cpu.eax);
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = word(mem, cpu.ecx, 0x68)?;
    cpu.eax = low8(cpu.eax, logic(cpu, 0, 8));
    cmp(cpu, cpu.ebx, NONE, 32);
    let mut found = cpu.ebx != NONE;
    if found {
        let seat = mem.u32(cpu.ecx)?;
        cmp(cpu, seat, NONE, 32);
        found = seat != NONE;
    }
    if found {
        let state = u32::from(u16_at(mem, cpu.ecx, 6)?);
        cmp(cpu, state, 0xffff, 16);
        found = state != 0xffff;
    }
    if found {
        cpu.eax = word(mem, cpu.ecx, 0x70)?;
        mem.set_u32(cpu.esi, cpu.eax)?;
        cpu.ecx = word(mem, cpu.ecx, 0x7c)?;
        mem.set_u32(cpu.edx, cpu.ecx)?;
        cpu.eax = low8(cpu.eax, 1);
    } else {
        mem.set_u32(cpu.esi, NONE)?;
        mem.set_u32(cpu.edx, NONE)?;
    }
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn create_children(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    reserve(cpu, 0x20);
    push(cpu, mem, cpu.esi)?;
    cpu.esi = word(mem, cpu.esp, 0x28)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = cpu.esi;
    mem.call(cpu, INITIAL_WEAPONS, 0x0c4830)
}

fn create_children_resume(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x0c4830 => {
            cpu.eax = logic(cpu, 0, 32);
            zero_words(mem, cpu.esp, 8, 8)?;
            cpu.edi = at(cpu.esp, 8);
            cpu.eax = cpu.esi;
            put(mem, cpu.esp, 8, 8)?;
            mem.call(cpu, START_ACTION, 0x0c4865)
        }
        0x0c4865 => {
            push(cpu, mem, cpu.esi)?;
            mem.call(cpu, UPDATE_DRIVER, 0x0c486b)
        }
        _ => {
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            release(cpu, 0x20);
            mem.ret(cpu, 4)
        }
    }
}

fn resurrect(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let table = mem.u32(OBJECTS)?;
    cpu.ecx = table;
    cpu.edx = word(mem, table, 0x44)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = cpu.eax;
    let slot = slot(cpu, cpu.eax);
    cpu.eax = slot;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = body(mem, cpu.edx, slot)?;
    let dead = u32::from(u8_at(mem, cpu.edi, 0x10a)?) & 0xfb;
    put8(mem, cpu.edi, 0x10a, logic(cpu, dead, 8))?;
    mem.call(cpu, CONNECT, 0x0caf25)
}

fn resurrect_resume(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x0caf25 => {
            push(cpu, mem, NONE)?;
            push(cpu, mem, 0)?;
            cpu.eax = cpu.esi;
            mem.call(cpu, ATTACH, 0x0caf30)
        }
        0x0caf30 => {
            push(cpu, mem, cpu.esi)?;
            mem.call(cpu, SEND_SEAT, 0x0caf36)
        }
        0x0caf36 => {
            cpu.eax = sx16(u16_at(mem, cpu.edi, 0x33e)?);
            let at_anim = at(cpu.eax, cpu.edi);
            let state = u32::from(mem.u8(at_anim)?) & 0xfb;
            mem.set_u8(at_anim, logic(cpu, state, 8) as u8)?;
            cpu.ecx = low8(cpu.ecx, u32::from(u8_at(mem, cpu.edi, 0xaa)?));
            cpu.eax = 1 << (cpu.ecx & 31);
            if logic(cpu, cpu.eax & 1, 8) == 0 {
                return resurrect_leave(cpu, mem);
            }
            mem.call(cpu, RESURRECT_BIPED, 0x0caf59)
        }
        _ => resurrect_leave(cpu, mem),
    }
}

fn resurrect_leave(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn is_running_action(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let table = mem.u32(OBJECTS)?;
    cpu.edx = word(mem, table, 0x44)?;
    cpu.ecx = slot(cpu, cpu.eax);
    cpu.edx = body(mem, cpu.edx, cpu.ecx)?;
    cpu.ecx = sx16(u16_at(mem, cpu.edx, 0x33e)?);
    reserve(cpu, 8);
    cpu.ecx = add(cpu, cpu.ecx, cpu.edx);
    cpu.edx = word(mem, cpu.ecx, 0xa4)?;
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = low8(cpu.ebx, logic(cpu, 0, 8));
    cmp(cpu, cpu.edx, cpu.edi, 32);
    let mut running = cpu.edx == cpu.edi;
    if !running {
        let other = word(mem, cpu.ecx, 0xc4)?;
        cmp(cpu, other, cpu.edi, 32);
        running = other == cpu.edi;
    }
    if running {
        cpu.eax = low8(cpu.eax, 1);
        return running_action_leave(cpu, mem);
    }
    push(cpu, mem, cpu.esi)?;
    cpu.edx = at(cpu.esp, 8);
    cpu.esi = at(cpu.esp, 0xc);
    mem.call(cpu, SEAT_AND_STATE, 0x11408e)
}

fn running_action_resume(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    let found = logic(cpu, cpu.eax & 0xff, 8) != 0;
    cpu.esi = pop(cpu, mem)?;
    let mut running = false;
    if found {
        let state = word(mem, cpu.esp, 4)?;
        cmp(cpu, state, cpu.edi, 32);
        cpu.eax = low8(cpu.eax, 1);
        running = state == cpu.edi;
    }
    if !running {
        cpu.eax = low8(cpu.eax, cpu.ebx);
    }
    running_action_leave(cpu, mem)
}

fn running_action_leave(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.ebx = pop(cpu, mem)?;
    release(cpu, 8);
    mem.ret(cpu, 0)
}

fn test_weapon(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    reserve(cpu, 0x24);
    let (_, headers, _, body) = object(cpu, mem, cpu.eax)?;
    (cpu.ecx, cpu.edx) = (body, headers);
    cpu.edx = word(mem, cpu.esp, 0x30)?;
    cpu.eax = cpu.esp;
    push(cpu, mem, cpu.eax)?;
    cpu.eax = word(mem, cpu.esp, 0x30)?;
    for v in [2, 0x0400_000c, cpu.edx] {
        push(cpu, mem, v)?;
    }
    cpu.edx = word(mem, cpu.esp, 0x38)?;
    push(cpu, mem, cpu.eax)?;
    cpu.eax = sx16(u16_at(mem, cpu.ecx, 0x12a)?);
    push(cpu, mem, cpu.edx)?;
    cpu.eax = add(cpu, cpu.eax, cpu.ecx);
    cpu.ecx = at(cpu.esp, 0x1c);
    cpu.edx = at(cpu.esp, 0x2c);
    put16(mem, cpu.esp, 0x18, NONE)?;
    put16(mem, cpu.esp, 0x1a, NONE)?;
    mem.call(cpu, WEAPON_ANIMATION, 0x10fd26)
}

fn test_weapon_resume(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    let found = u32::from(u16_at(mem, cpu.esp, 2)?);
    cmp(cpu, found, 0xffff, 16);
    cpu.eax = low8(cpu.eax, u32::from(found != 0xffff));
    release(cpu, 0x24);
    mem.ret(cpu, 0xc)
}

fn delete(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.eax = word(mem, cpu.esp, 4)?;
    push(cpu, mem, cpu.ebx)?;
    cpu.ecx = logic(cpu, cpu.eax & 0xffff, 32);
    push(cpu, mem, cpu.esi)?;
    cpu.esi = cpu.ecx * 3;
    let table = mem.u32(OBJECTS)?;
    cpu.edx = word(mem, table, 0x44)?;
    cpu.ebx = logic(cpu, NONE, 32);
    cpu.esi = shift(cpu, cpu.esi, 2, true);
    cpu.ecx = word(mem, cpu.edx, at(cpu.esi, 8))?;
    for offset in [0x216, 0x217, 0x212, 0x213] {
        put8(mem, cpu.ecx, offset, cpu.ebx)?;
    }
    mem.call(cpu, DELETE_WEAPONS, 0x0c48c1)
}

fn delete_resume(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    if pc == 0x0c48c1 {
        cpu.eax = mem.u32(OBJECTS)?;
        cpu.ecx = word(mem, cpu.eax, 0x44)?;
        cpu.esi = word(mem, cpu.ecx, at(cpu.esi, 8))?;
        cpu.eax = word(mem, cpu.esi, 0x238)?;
        cmp(cpu, cpu.eax, cpu.ebx, 32);
        if cpu.eax != cpu.ebx {
            push(cpu, mem, cpu.eax)?;
            return mem.call(cpu, DELETE_OBJECT, 0x0c48dd);
        }
    } else {
        put(mem, cpu.esi, 0x238, cpu.ebx)?;
    }
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

fn test_seat_and_impulse(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let table = mem.u32(OBJECTS)?;
    cpu.ecx = word(mem, table, 0x44)?;
    let slot = slot(cpu, cpu.eax);
    cpu.ecx = body(mem, cpu.ecx, slot)?;
    cpu.eax = sx16(u16_at(mem, cpu.ecx, 0x12a)?);
    cpu.eax = add(cpu, cpu.eax, cpu.ecx);
    cmp(cpu, cpu.edx, 0x0700_0101, 32);
    if cpu.edx == 0x0700_0101 {
        cpu.edx = word(mem, cpu.eax, 0x70)?;
        cmp(cpu, cpu.edx, NONE, 32);
        if cpu.edx == NONE {
            cpu.edx = 0x0600_0086;
        }
    } else {
        cmp(cpu, cpu.edx, 0x0700_0001, 32);
        if cpu.edx == 0x0700_0001 {
            cpu.edx = 0x0600_0086;
        }
    }
    cpu.ecx = word(mem, cpu.eax, 0x78)?;
    for v in [0, 0, 0, cpu.ecx] {
        push(cpu, mem, v)?;
    }
    cpu.ecx = word(mem, cpu.eax, 0x74)?;
    cpu.eax = word(mem, cpu.eax, 0x68)?;
    push(cpu, mem, cpu.ecx)?;
    cpu.ecx = mem.u32(TAGS)?;
    push(cpu, mem, cpu.edx)?;
    cpu.eax = logic(cpu, cpu.eax & 0xffff, 32);
    cpu.edx = at(cpu.esp, 0x1c);
    cpu.eax = shift(cpu, cpu.eax, 4, true);
    push(cpu, mem, cpu.edx)?;
    cpu.edx = word(mem, cpu.ecx, at(cpu.eax, 8))?;
    cpu.eax = word(mem, cpu.esp, 0x20)?;
    push(cpu, mem, cpu.edx)?;
    mem.call(cpu, IMPULSE_ANIMATION, 0x10f41e)
}

fn impulse_resume(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    let found = u32::from(u16_at(mem, cpu.esp, 6)?);
    cmp(cpu, found, 0xffff, 16);
    cpu.eax = low8(cpu.eax, u32::from(found != 0xffff));
    mem.ret(cpu, 4)
}

fn prepare_to_change_seats(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    reserve(cpu, 0x20);
    push(cpu, mem, cpu.edi)?;
    cpu.edi = 8;
    cpu.ecx = cpu.esi;
    mem.call(cpu, STOP_ACTION, 0x0ce050)
}

fn change_seats_resume(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    let (action, resume) = match pc {
        0x0ce050 => (0x12, 0x0ce05c),
        0x0ce05c => (logic(cpu, 0, 32), 0x0ce065),
        0x0ce065 => (0xa, 0x0ce071),
        0x0ce071 => (0x1b, 0x0ce07d),
        0x0ce07d => {
            cpu.eax = logic(cpu, 0, 32);
            zero_words(mem, cpu.esp, 4, 8)?;
            cpu.edi = at(cpu.esp, 4);
            cpu.eax = cpu.esi;
            put(mem, cpu.esp, 4, 0x13)?;
            return mem.call(cpu, START_ACTION, 0x0ce0b2);
        }
        0x0ce0b2 => {
            cpu.eax = cpu.esi;
            return mem.call(cpu, STOP_IMPULSES, 0x0ce0b9);
        }
        _ => {
            cpu.edi = pop(cpu, mem)?;
            release(cpu, 0x20);
            return mem.ret(cpu, 0);
        }
    };
    cpu.edi = action;
    cpu.ecx = cpu.esi;
    mem.call(cpu, STOP_ACTION, resume)
}

fn reset_interpolators(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let (_, headers, _, body) = object(cpu, mem, cpu.eax)?;
    (cpu.ecx, cpu.edx) = (body, headers);
    cpu.eax = sx16(u16_at(mem, body, 0x33e)?);
    cpu.eax = add(cpu, cpu.eax, body);
    cpu.ecx = low8(body, logic(cpu, 0, 8));
    for offset in [
        0x81, 0x80, 0x83, 0x85, 0x84, 0x87, 0x89, 0x88, 0x8b, 0x8d, 0x8c, 0x8f, 0x91, 0x90, 0x93,
    ] {
        put8(mem, cpu.eax, offset, 0)?;
    }
    cpu.ecx = low8(cpu.ecx, 1);
    for (offset, v) in [(0x82, 1), (0x86, 1), (0x8a, 2), (0x8e, 1), (0x92, 1)] {
        put8(mem, cpu.eax, offset, v)?;
    }
    mem.ret(cpu, 0)
}

/// What an animation channel reset stores: all ones, zero or full weight.
#[derive(Clone, Copy)]
enum Fill {
    Ones,
    Zero,
    Full,
}

/// `(offset, width, value)` in retail's store order.
type Store = (u32, u8, Fill);

use Fill::{Full, Ones, Zero};

#[rustfmt::skip]
const PARALLEL_CHANNELS: &[Store] = &[
    (0x9c, 4, Ones), (0xa0, 2, Ones), (0xa2, 2, Ones), (0xb8, 4, Zero), (0xb4, 4, Full),
    (0xa4, 4, Ones), (0xa8, 1, Ones), (0xa9, 1, Ones), (0xaa, 2, Ones), (0xac, 1, Zero),
    (0xad, 1, Zero), (0xae, 2, Zero), (0xb0, 2, Zero), (0xb2, 2, Zero), (0xbc, 4, Ones),
    (0xc0, 2, Ones), (0xc2, 2, Ones), (0xd8, 4, Zero), (0xcc, 1, Zero), (0xcd, 1, Zero),
    (0xce, 2, Zero), (0xd4, 4, Full), (0xd0, 2, Zero), (0xd2, 2, Zero), (0xc4, 4, Ones),
    (0xc8, 1, Ones), (0xc9, 1, Ones), (0xca, 2, Ones),
];

#[rustfmt::skip]
const ALL_CHANNELS: &[Store] = &[
    (0x98, 4, Ones), (0x94, 4, Ones), (0x9c, 4, Ones), (0xa0, 2, Ones), (0xa2, 2, Ones),
    (0xb8, 4, Zero), (0xb4, 4, Full), (0xa4, 4, Ones), (0xa8, 1, Ones), (0xa9, 1, Ones),
    (0xaa, 2, Ones), (0xac, 1, Zero), (0xad, 1, Zero), (0xae, 2, Zero), (0xb0, 2, Zero),
    (0xb2, 2, Zero), (0xbc, 4, Ones), (0xc0, 2, Ones), (0xc2, 2, Ones), (0xcc, 1, Zero),
    (0xcd, 1, Zero), (0xce, 2, Zero), (0xd0, 2, Zero), (0xd2, 2, Zero), (0xd8, 4, Zero),
    (0xd4, 4, Full), (0xc4, 4, Ones), (0xc8, 1, Ones), (0xc9, 1, Ones), (0xca, 2, Ones),
    (0xdc, 4, Ones), (0xe0, 2, Ones), (0xe2, 2, Ones), (0xec, 1, Zero), (0xed, 1, Zero),
    (0xee, 2, Zero), (0xf0, 2, Zero), (0xf2, 2, Zero), (0xf8, 4, Zero), (0xf4, 4, Full),
    (0xe4, 4, Ones), (0xe8, 1, Ones), (0xe9, 1, Ones), (0xea, 2, Ones), (0x03, 1, Zero),
];

/// Loads the channels of `eax`'s unit into `eax`, `xmm0` zero and `xmm1` full
/// weight, then makes `stores`.
fn reset_channels(cpu: &mut CpuAbi, mem: &mut Guest, stores: &[Store]) -> Result<(), GuestFault> {
    let table = mem.u32(OBJECTS)?;
    let headers = word(mem, table, 0x44)?;
    (cpu.ecx, cpu.edx) = (table, headers);
    cpu.xmm[0] = [0; 16];
    let full = mem.u32(FULL_WEIGHT)?;
    cpu.xmm[1] = u128::from(full).to_le_bytes();
    let slot = slot(cpu, cpu.eax);
    cpu.ecx = body(mem, headers, slot)?;
    cpu.eax = sx16(u16_at(mem, cpu.ecx, 0x33e)?);
    cpu.eax = add(cpu, cpu.eax, cpu.ecx);
    cpu.ecx = logic(cpu, NONE, 32);
    for &(offset, width, fill) in stores {
        // `xor edx,edx` comes before the first zero byte or word.
        if matches!(fill, Zero) && width < 4 {
            cpu.edx = 0;
        }
        let v = match fill {
            Ones => NONE,
            Zero => 0,
            Full => full,
        };
        match width {
            1 => put8(mem, cpu.eax, offset, v)?,
            2 => put16(mem, cpu.eax, offset, v)?,
            _ => put(mem, cpu.eax, offset, v)?,
        }
    }
    Ok(())
}

fn stop_parallel_impulses(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    reset_channels(cpu, mem, PARALLEL_CHANNELS)?;
    cpu.edx = logic(cpu, 0, 32);
    mem.ret(cpu, 0)
}

fn stop_animations(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    push(cpu, mem, cpu.esi)?;
    reset_channels(cpu, mem, ALL_CHANNELS)?;
    // The two arrays of `(word, word)` pairs, both halves `cx`.
    for (from, count) in [(0xfc, 7), (0x118, 3)] {
        cpu.edx = at(cpu.eax, from);
        for i in (1..=count).rev() {
            put16(mem, cpu.edx, 0, cpu.ecx)?;
            put16(mem, cpu.edx, 2, cpu.ecx)?;
            cpu.edx = add(cpu, cpu.edx, 4);
            cpu.esi = step(cpu, i, true);
        }
    }
    let state = u32::from(mem.u8(cpu.eax)?) & 0xfd;
    mem.set_u8(cpu.eax, logic(cpu, state, 8) as u8)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn update_predicted_controller(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    push(cpu, mem, cpu.edi)?;
    cpu.edi = cpu.eax;
    cpu.eax = mem.u32(GAME_OPTIONS)?;
    let mode = u32::from(u8_at(mem, cpu.eax, 0xc)?);
    cmp(cpu, mode, 4, 8);
    if mode != 4 {
        cpu.edi = pop(cpu, mem)?;
        return mem.ret(cpu, 0);
    }
    cpu.edx = mem.u32(OBJECTS)?;
    cpu.eax = cpu.edi;
    cpu.ecx = slot(cpu, cpu.eax);
    cpu.eax = word(mem, cpu.edx, 0x44)?;
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = body(mem, cpu.eax, cpu.ecx)?;
    cpu.eax = word(mem, cpu.ebx, 0x13c)?;
    let held = word(mem, cpu.ebx, 0x2a8)?;
    cmp(cpu, cpu.eax, held, 32);
    if cpu.eax == held {
        return predicted_grenade(cpu, mem);
    }
    cmp(cpu, cpu.eax, NONE, 32);
    if cpu.eax != NONE {
        cpu.eax = cpu.edi;
        return mem.call(cpu, PREDICT_DROP, 0x0d0d64);
    }
    predicted_weapon(cpu, mem)
}

fn predicted_weapon(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = word(mem, cpu.ebx, 0x2a8)?;
    cmp(cpu, cpu.ebp, NONE, 32);
    if cpu.ebp == NONE {
        cpu.ebp = pop(cpu, mem)?;
        return predicted_grenade(cpu, mem);
    }
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(PREDICTION)?;
    cpu.eax = cpu.ebp;
    mem.call(cpu, SOUND_HANDLE, 0x0d0d7e)
}

fn predicted_grenade(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.eax = word(mem, cpu.ebx, 0x130)?;
    let held = word(mem, cpu.ebx, 0x2ac)?;
    cmp(cpu, cpu.eax, held, 32);
    if cpu.eax == held {
        return predicted_leave(cpu, mem);
    }
    cmp(cpu, cpu.eax, NONE, 32);
    if cpu.eax != NONE {
        cpu.edx = cpu.edi;
        return mem.call(cpu, PREDICT_RELEASE, 0x0d0da7);
    }
    predicted_unequip(cpu, mem)
}

fn predicted_unequip(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.ebx = word(mem, cpu.ebx, 0x2ac)?;
    cmp(cpu, cpu.ebx, NONE, 32);
    if cpu.ebx != NONE {
        return mem.call(cpu, PREDICT_UNEQUIP, 0x0d0db7);
    }
    predicted_leave(cpu, mem)
}

fn predicted_leave(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.ebx = pop(cpu, mem)?;
    cpu.edi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn predicted_controller_resume(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x0d0d64 => predicted_weapon(cpu, mem),
        0x0d0d7e => {
            if logic(cpu, cpu.eax, 32) != 0 {
                cpu.esi = cpu.ebp;
                cpu.eax = cpu.edi;
                return mem.call(cpu, PREDICT_EQUIP, 0x0d0d8b);
            }
            predicted_controller_resume(cpu, mem, 0x0d0d8b)
        }
        0x0d0d8b => {
            cpu.esi = pop(cpu, mem)?;
            cpu.ebp = pop(cpu, mem)?;
            predicted_grenade(cpu, mem)
        }
        0x0d0da7 => predicted_unequip(cpu, mem),
        _ => predicted_leave(cpu, mem),
    }
}

fn is_overcharging_weapon(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.ecx = logic(cpu, cpu.ecx & 0xffff, 32);
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(OBJECTS)?;
    cpu.edx = word(mem, cpu.esi, 0x44)?;
    cpu.ecx *= 3;
    cpu.edx = body(mem, cpu.edx, cpu.ecx)?;
    let mut charging = false;
    cpu.eax = low8(cpu.eax, logic(cpu, 0, 8));
    for hand in [0x212, 0x213] {
        cpu.ecx = low16(cpu.ecx, sx8(u8_at(mem, cpu.edx, hand)?));
        cmp(cpu, cpu.ecx & 0xffff, 0xffff, 16);
        if cpu.ecx & 0xffff == 0xffff {
            continue;
        }
        cpu.ecx = sx16(cpu.ecx as u16);
        cpu.ecx = word(mem, cpu.edx, at(cpu.ecx.wrapping_mul(4), 0x218))?;
        cmp(cpu, cpu.ecx, NONE, 32);
        if cpu.ecx == NONE {
            continue;
        }
        // The second hand is read only while the first is not charging.
        let second = hand == 0x213;
        if second {
            logic(cpu, cpu.eax & 0xff, 8);
            if charging {
                cpu.eax = low8(cpu.eax, 1);
                continue;
            }
            cpu.eax = word(mem, cpu.esi, 0x44)?;
        }
        cpu.ecx = logic(cpu, cpu.ecx & 0xffff, 32);
        let weapon = if second {
            cpu.edx = cpu.ecx * 3;
            body(mem, cpu.eax, cpu.edx)?
        } else {
            cpu.eax = cpu.ecx * 3;
            cpu.ecx = word(mem, cpu.esi, 0x44)?;
            body(mem, cpu.ecx, cpu.eax)?
        };
        cpu.eax = low8(weapon, u32::from(u8_at(mem, weapon, 0x20c)?));
        let state = cpu.eax & 0xff;
        cmp(cpu, state, 1, 8);
        if state != 1 {
            cmp(cpu, state, 2, 8);
        }
        charging = state == 1 || state == 2;
        cpu.eax = low8(cpu.eax, if charging { 1 } else { logic(cpu, 0, 8) });
    }
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn drop_item(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    push(cpu, mem, cpu.edi)?;
    cpu.edi = cpu.eax;
    let table = mem.u32(OBJECTS)?;
    cpu.ecx = word(mem, table, 0x44)?;
    cpu.eax = cpu.esi;
    cpu.edx = slot(cpu, cpu.eax);
    cpu.eax = body(mem, cpu.ecx, cpu.edx)?;
    cpu.edx = mem.u32(cpu.eax)?;
    cpu.eax = mem.u32(TAGS)?;
    cpu.edx = logic(cpu, cpu.edx & 0xffff, 32);
    cpu.edx = shift(cpu, cpu.edx, 4, true);
    cpu.edx = word(mem, cpu.eax, at(cpu.edx, 8))?;
    cpu.eax = cpu.ebx;
    cpu.eax = slot(cpu, cpu.eax);
    cpu.ecx = body(mem, cpu.ecx, cpu.eax)?;
    let state = u32::from(u8_at(mem, cpu.ecx, 0x136)?);
    if logic(cpu, state & 1, 8) != 0 {
        cpu.edi = 1;
    }
    let dropped = word(mem, cpu.edx, 0x38)?;
    cmp(cpu, dropped, NONE, 32);
    if dropped == NONE {
        cpu.edi = 1;
    }
    cpu.eax = cpu.esi;
    mem.call(cpu, ITEM_RELEASE, 0x0ce4cb)
}

/// Throws the dropped item with the impulse `eax`.
fn throw_item(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    push(cpu, mem, 0x3f80_0000)?;
    push(cpu, mem, cpu.esi)?;
    cpu.ecx = cpu.ebx;
    mem.call(cpu, THROW_ITEM, 0x0ce511)
}

fn drop_item_resume(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x0ce4cb => {
            push(cpu, mem, NONE)?;
            cpu.eax = cpu.esi;
            mem.call(cpu, ITEM_DETACH, 0x0ce4d4)
        }
        0x0ce4d4 => {
            cmp(cpu, cpu.edi, 1, 32);
            if cpu.edi == 1 {
                push(cpu, mem, cpu.esi)?;
                return mem.call(cpu, DELETE_OBJECT, 0x0ce4df);
            }
            cpu.eax = logic(cpu, 0, 32);
            cmp(cpu, cpu.edi, 2, 32);
            cpu.edi = cpu.edi.wrapping_sub(2);
            if cpu.edi == 0 {
                cpu.eax = 0x0a00_05ad;
                return throw_item(cpu, mem);
            }
            cpu.edi = step(cpu, cpu.edi, true);
            if cpu.edi != 0 {
                return throw_item(cpu, mem);
            }
            push(cpu, mem, 0x3f80_0000)?;
            cpu.eax = 0x0900_0536;
            push(cpu, mem, cpu.esi)?;
            cpu.ecx = cpu.ebx;
            mem.call(cpu, THROW_ITEM, 0x0ce4fd)
        }
        _ => {
            cpu.edi = pop(cpu, mem)?;
            mem.ret(cpu, 0)
        }
    }
}

fn rotate_zoom_level(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    push(cpu, mem, cpu.esi)?;
    cpu.eax = logic(cpu, cpu.eax & 0xffff, 32);
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(OBJECTS)?;
    cpu.edx = word(mem, cpu.edi, 0x44)?;
    cpu.eax *= 3;
    cpu.eax = body(mem, cpu.edx, cpu.eax)?;
    cpu.edx = low16(cpu.edx, sx8(u8_at(mem, cpu.eax, 0x212)?));
    cpu.esi = logic(cpu, NONE, 32);
    cmp(cpu, cpu.edx & 0xffff, 0xffff, 16);
    if cpu.edx & 0xffff != 0xffff {
        cpu.edx = sx16(cpu.edx as u16);
        cpu.esi = word(mem, cpu.eax, at(cpu.edx.wrapping_mul(4), 0x218))?;
    }
    cpu.eax = logic(cpu, NONE, 32);
    cmp(cpu, cpu.esi, NONE, 32);
    if cpu.esi != NONE {
        cpu.edi = word(mem, cpu.edi, 0x44)?;
        cpu.edx = slot(cpu, cpu.esi);
        cpu.edx = body(mem, cpu.edi, cpu.edx)?;
        cpu.edx = mem.u32(cpu.edx)?;
        cpu.edi = mem.u32(TAGS)?;
        cpu.edx = logic(cpu, cpu.edx & 0xffff, 32);
        cpu.edx = shift(cpu, cpu.edx, 4, true);
        cpu.edi = word(mem, cpu.edi, at(cpu.edx, 8))?;
        let zooms = u32::from(u8_at(mem, cpu.edi, 0x12e)?) & 1;
        cpu.edx = low8(cpu.edx, logic(cpu, zooms, 8));
        let levels = u32::from(u16_at(mem, cpu.edi, 0x1fe)?);
        cmp(cpu, levels, 0, 16);
        if levels as i16 > 0 {
            cpu.edi = pop(cpu, mem)?;
            cpu.eax = cpu.esi;
            cpu.esi = pop(cpu, mem)?;
            return Ok(TransferAbi::jump(ITEM_HIDE));
        }
        if logic(cpu, zooms, 8) != 0 {
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            return mem.ret(cpu, 0);
        }
    }
    cpu.edx = mem.u32(GAME_GLOBALS)?;
    cpu.edx = word(mem, cpu.edx, 0x134)?;
    cpu.edx = word(mem, cpu.edx, 0xb8)?;
    if logic(cpu, cpu.edx, 32) as i32 > 0 {
        cpu.esi = sx16(cpu.ecx as u16);
        cpu.esi = step(cpu, cpu.esi, false);
        cmp(cpu, cpu.esi, cpu.edx, 32);
        if (cpu.esi as i32) < cpu.edx as i32 {
            cpu.eax = at(cpu.ecx, 1);
        }
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn seat_try_opening(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    seat_action(cpu, mem, 0x17, 0x0d134e)
}

fn seat_try_closing(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    seat_action(cpu, mem, 0x18, 0x0d13fe)
}

/// Starts `action` when seat `edx` of unit `eax` can open and close.
fn seat_action(cpu: &mut CpuAbi, mem: &mut Guest, action: u32, resume: u32) -> Exit {
    reserve(cpu, 0x20);
    cmp(cpu, cpu.eax, NONE, 32);
    let mut present = cpu.eax != NONE;
    if present {
        cmp(cpu, cpu.edx, NONE, 32);
        present = cpu.edx != NONE;
    }
    if present {
        push(cpu, mem, cpu.esi)?;
        cpu.edx = cpu.edx.wrapping_mul(0xb0);
        cpu.esi = mem.u32(OBJECTS)?;
        cpu.esi = word(mem, cpu.esi, 0x44)?;
        cpu.ecx = slot(cpu, cpu.eax);
        cpu.ecx = body(mem, cpu.esi, cpu.ecx)?;
        cpu.ecx = mem.u32(cpu.ecx)?;
        cpu.esi = mem.u32(TAGS)?;
        cpu.ecx = logic(cpu, cpu.ecx & 0xffff, 32);
        cpu.ecx = shift(cpu, cpu.ecx, 4, true);
        cpu.ecx = word(mem, cpu.esi, at(cpu.ecx, 8))?;
        cpu.ecx = word(mem, cpu.ecx, 0x1cc)?;
        cpu.edx = word(mem, cpu.edx, cpu.ecx)?;
        cpu.edx = shift(cpu, cpu.edx, 0xf, false);
        let opens = logic(cpu, cpu.edx & 1, 8) != 0;
        cpu.esi = pop(cpu, mem)?;
        if opens {
            cpu.edx = low8(cpu.edx, u32::from(u8_at(mem, cpu.esp, 0x24)?));
            cpu.ecx = logic(cpu, 0, 32);
            zero_words(mem, cpu.esp, 0, 8)?;
            cpu.ecx = low8(cpu.ecx, u32::from(u8_at(mem, cpu.esp, 0x28)?));
            push(cpu, mem, cpu.edi)?;
            cpu.edi = at(cpu.esp, 4);
            put(mem, cpu.esp, 4, action)?;
            put8(mem, cpu.esp, 8, cpu.edx)?;
            put8(mem, cpu.esp, 9, cpu.ecx)?;
            return mem.call(cpu, START_ACTION, resume);
        }
    }
    release(cpu, 0x20);
    mem.ret(cpu, 8)
}

fn seat_action_resume(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    cpu.edi = pop(cpu, mem)?;
    release(cpu, 0x20);
    mem.ret(cpu, 8)
}

fn show_weapon(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    reserve(cpu, 0x78);
    let table = mem.u32(OBJECTS)?;
    cpu.ecx = word(mem, table, 0x44)?;
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = word(mem, cpu.esp, 0x80)?;
    cpu.edx = slot(cpu, cpu.ebp);
    cpu.eax = body(mem, cpu.ecx, cpu.edx)?;
    cpu.eax = mem.u32(cpu.eax)?;
    cpu.edx = mem.u32(TAGS)?;
    cpu.eax = logic(cpu, cpu.eax & 0xffff, 32);
    cpu.eax = shift(cpu, cpu.eax, 4, true);
    push(cpu, mem, cpu.esi)?;
    cpu.esi = word(mem, cpu.edx, at(cpu.eax, 8))?;
    cpu.eax = slot(cpu, cpu.edi);
    cpu.ecx = body(mem, cpu.ecx, cpu.eax)?;
    cpu.eax = mem.u32(cpu.ecx)?;
    cpu.eax = logic(cpu, cpu.eax & 0xffff, 32);
    cpu.eax = shift(cpu, cpu.eax, 4, true);
    cpu.ecx = word(mem, cpu.edx, at(cpu.eax, 8))?;
    cpu.eax = word(mem, cpu.esp, 0x88)?;
    let left = logic(cpu, cpu.eax, 32) != 0;
    put(mem, cpu.esp, 0x0c, cpu.ecx)?;
    if left {
        cpu.eax = word(mem, cpu.esi, 0x15c)?;
        put(mem, cpu.esp, 8, cpu.eax)?;
    } else {
        cpu.edx = word(mem, cpu.esi, 0x158)?;
        put(mem, cpu.esp, 8, cpu.edx)?;
    }
    cpu.esi = word(mem, cpu.esi, 0x160)?;
    cmp(cpu, cpu.esi, NONE, 32);
    if cpu.esi != NONE && logic(cpu, cpu.esi, 32) != 0 {
        for v in [cpu.ebx, 1, cpu.esi, cpu.edi] {
            push(cpu, mem, v)?;
        }
        cpu.ecx = low8(cpu.ecx, 1);
        cpu.ebx = at(cpu.esp, 0x20);
        return mem.call(cpu, MARKERS, 0x0d0906);
    }
    default_marker(cpu, mem)
}

fn default_marker(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.ecx = word(mem, cpu.esp, 0x0c)?;
    cpu.esi = word(mem, cpu.ecx, 0x284)?;
    attach_weapon(cpu, mem)
}

fn attach_weapon(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edx = word(mem, cpu.esp, 8)?;
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edx)?;
    cpu.eax = cpu.ebp;
    cpu.ecx = cpu.edi;
    mem.call(cpu, ITEM_ATTACH, 0x0d0925)
}

fn show_weapon_resume(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    if pc == 0x0d0906 {
        let found = logic(cpu, cpu.eax & 0xffff, 16) != 0;
        cpu.ebx = pop(cpu, mem)?;
        return if found {
            attach_weapon(cpu, mem)
        } else {
            default_marker(cpu, mem)
        };
    }
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    release(cpu, 0x78);
    mem.ret(cpu, 8)
}

/// The loop head of `delete_all_weapons`: slot `ecx` of the four at `eax`.
fn delete_weapons_from(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    loop {
        let weapon = mem.u32(cpu.eax)?;
        cmp(cpu, weapon, NONE, 32);
        if weapon != NONE {
            cpu.edx = mem.u32(cpu.esi)?;
            cpu.eax = word(mem, cpu.edx, at(cpu.ebp, 8))?;
            cpu.edi = sx16(cpu.ecx as u16);
            let held = at(cpu.edi.wrapping_mul(4), 0x218);
            cpu.esi = word(mem, cpu.eax, held)?;
            put(mem, cpu.eax, held, NONE)?;
            cpu.eax = 1;
            return mem.call(cpu, DROP_ITEM, 0x0ccf81);
        }
        if !next_weapon(cpu, mem)? {
            return leave_delete_weapons(cpu, mem);
        }
    }
}

fn next_weapon(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    cpu.eax = word(mem, cpu.esp, 0x14)?;
    cpu.ecx = step(cpu, cpu.ecx, false);
    cpu.eax = add(cpu, cpu.eax, 4);
    cmp(cpu, cpu.ecx, 4, 32);
    put(mem, cpu.esp, 0x10, cpu.ecx)?;
    put(mem, cpu.esp, 0x14, cpu.eax)?;
    Ok((cpu.ecx as i32) < 4)
}

fn leave_delete_weapons(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    release(cpu, 8);
    mem.ret(cpu, 0)
}

fn delete_all_weapons(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    reserve(cpu, 8);
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.ebp)?;
    cpu.ebx = cpu.eax;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(OBJECTS)?;
    cpu.eax = word(mem, cpu.esi, 0x44)?;
    cpu.ebp = logic(cpu, cpu.ebx & 0xffff, 32);
    cpu.esi = add(cpu, cpu.esi, 0x44);
    cpu.ebp *= 3;
    cpu.ebp = shift(cpu, cpu.ebp, 2, true);
    cpu.eax = word(mem, cpu.eax, at(cpu.ebp, 8))?;
    cpu.ecx = logic(cpu, 0, 32);
    cpu.eax = add(cpu, cpu.eax, 0x218);
    push(cpu, mem, cpu.edi)?;
    put(mem, cpu.esp, 0x10, cpu.ecx)?;
    put(mem, cpu.esp, 0x14, cpu.eax)?;
    delete_weapons_from(cpu, mem)
}

fn delete_weapons_resume(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x0ccf81 => {
            cpu.esi = mem.u32(OBJECTS)?;
            cpu.eax = word(mem, cpu.esi, 0x44)?;
            cpu.eax = word(mem, cpu.eax, at(cpu.ebp, 8))?;
            cpu.eax = word(mem, cpu.eax, 0xd4)?;
            cpu.esi = add(cpu, cpu.esi, 0x44);
            cmp(cpu, cpu.eax, NONE, 32);
            if cpu.eax == NONE {
                return delete_weapons_resume(cpu, mem, 0x0ccfb9);
            }
            cpu.ecx = at(cpu.edi, 0x12);
            cpu.edx = 1 << (cpu.ecx & 31);
            cpu.ecx = at(cpu.edi, 0xe);
            cpu.edi = 1 << (cpu.ecx & 31);
            cpu.edx = logic(cpu, cpu.edx | cpu.edi, 32);
            push(cpu, mem, cpu.edx)?;
            push(cpu, mem, cpu.eax)?;
            mem.call(cpu, WAKE, 0x0ccfb9)
        }
        0x0ccfb9 => {
            cpu.eax = cpu.ebx;
            mem.call(cpu, WEAPON_GONE, 0x0ccfc0)
        }
        _ => {
            cpu.ecx = word(mem, cpu.esp, 0x10)?;
            if next_weapon(cpu, mem)? {
                delete_weapons_from(cpu, mem)
            } else {
                leave_delete_weapons(cpu, mem)
            }
        }
    }
}

fn evict_parent_occupant(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let table = mem.u32(OBJECTS)?;
    cpu.eax = table;
    cpu.ecx = word(mem, table, 0x44)?;
    reserve(cpu, 0x20);
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = word(mem, cpu.esp, 0x28)?;
    cpu.eax = cpu.ebp;
    cpu.edx = slot(cpu, cpu.eax);
    cpu.eax &= 0xffff;
    cpu.edx = body(mem, cpu.ecx, cpu.edx)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = word(mem, cpu.edx, 0x14)?;
    cmp(cpu, cpu.esi, NONE, 32);
    if cpu.esi == NONE {
        return evict_leave(cpu, mem);
    }
    cpu.eax = slot(cpu, cpu.esi);
    push(cpu, mem, cpu.edi)?;
    cpu.edi = body(mem, cpu.ecx, cpu.eax)?;
    cpu.ecx = low8(cpu.ecx, u32::from(u8_at(mem, cpu.edi, 0xaa)?));
    cpu.eax = 1 << (cpu.ecx & 31);
    if logic(cpu, cpu.eax & 3, 8) == 0 {
        return evict_pop(cpu, mem);
    }
    cpu.edx = low16(cpu.edx, u32::from(u16_at(mem, cpu.edx, 0x1fc)?));
    cmp(cpu, cpu.edx & 0xffff, 0xffff, 16);
    if cpu.edx & 0xffff == 0xffff {
        return evict_pop(cpu, mem);
    }
    cpu.ecx = mem.u32(cpu.edi)?;
    cpu.eax = mem.u32(TAGS)?;
    cpu.ecx = logic(cpu, cpu.ecx & 0xffff, 32);
    cpu.ecx = shift(cpu, cpu.ecx, 4, true);
    cpu.ecx = word(mem, cpu.ecx, at(cpu.eax, 8))?;
    cpu.eax = sx16(cpu.edx as u16);
    cpu.edx = word(mem, cpu.ecx, 0x1cc)?;
    cpu.eax = cpu.eax.wrapping_mul(0xb0);
    cpu.eax = add(cpu, cpu.eax, cpu.edx);
    cpu.eax = sx16(u16_at(mem, cpu.eax, 0x3e)?);
    cmp(cpu, cpu.eax & 0xffff, 0xffff, 16);
    if cpu.eax & 0xffff == 0xffff {
        return evict_pop(cpu, mem);
    }
    push(cpu, mem, cpu.eax)?;
    cpu.eax = cpu.esi;
    mem.call(cpu, SEAT_BY_LABEL, 0x0d0fbf)
}

fn evict_pop(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edi = pop(cpu, mem)?;
    evict_leave(cpu, mem)
}

fn evict_leave(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.esi = pop(cpu, mem)?;
    cpu.eax = low8(cpu.eax, logic(cpu, 0, 8));
    cpu.ebp = pop(cpu, mem)?;
    release(cpu, 0x20);
    mem.ret(cpu, 0xc)
}

fn evict_resume(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x0d0fbf => {
            cmp(cpu, cpu.eax, NONE, 32);
            if cpu.eax == NONE {
                return evict_pop(cpu, mem);
            }
            cmp(cpu, cpu.eax, cpu.ebp, 32);
            if cpu.eax == cpu.ebp {
                return evict_pop(cpu, mem);
            }
            cpu.edx = low8(cpu.edx, u32::from(u8_at(mem, cpu.esp, 0x34)?));
            cpu.ecx = low8(cpu.ecx, u32::from(u8_at(mem, cpu.esp, 0x38)?));
            cpu.edi = at(cpu.esp, 0x0c);
            put(mem, cpu.esp, 0x0c, 0x20)?;
            put8(mem, cpu.esp, 0x10, cpu.edx)?;
            put8(mem, cpu.esp, 0x11, cpu.ecx)?;
            mem.call(cpu, START_ACTION, 0x0d0fe9)
        }
        0x0d0fe9 => {
            if logic(cpu, cpu.eax & 0xff, 8) == 0 {
                return evict_pop(cpu, mem);
            }
            push(cpu, mem, cpu.esi)?;
            mem.call(cpu, UPDATE_DRIVER, 0x0d0ff3)
        }
        _ => evict_pop(cpu, mem),
    }
}

/// The tail of `active_primary_weapon`: restores and answers `ebp`.
fn active_weapon_leave(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.eax = cpu.ebp;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

/// Walks the children from `edx`, asking each driven vehicle for its weapon.
fn active_weapon_from(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    for _ in 0..MAXIMUM_LINKS {
        cpu.ecx = cpu.edx;
        cpu.ecx = logic(cpu, cpu.ecx & 0xffff, 32);
        cpu.eax = cpu.ecx * 3;
        cpu.ecx = word(mem, cpu.edi, 0x44)?;
        cpu.esi = body(mem, cpu.ecx, cpu.eax)?;
        cpu.ecx = low8(cpu.ecx, u32::from(u8_at(mem, cpu.esi, 0xaa)?));
        cpu.eax = 1 << (cpu.ecx & 31);
        if logic(cpu, cpu.eax & 3, 8) != 0 {
            cpu.ecx = mem.u32(cpu.esi)?;
            cpu.eax = mem.u32(TAGS)?;
            cpu.ecx = logic(cpu, cpu.ecx & 0xffff, 32);
            cpu.ecx = shift(cpu, cpu.ecx, 4, true);
            cpu.ecx = word(mem, cpu.ecx, at(cpu.eax, 8))?;
            cpu.eax = word(mem, cpu.ecx, 0xbc)?;
            cpu.eax = shift(cpu, cpu.eax, 0x1b, false);
            if logic(cpu, cpu.eax & 1, 8) != 0 {
                push(cpu, mem, cpu.ebx)?;
                push(cpu, mem, cpu.edx)?;
                return mem.call(cpu, ACTIVE_WEAPON, 0x0cbe3b);
            }
        }
        if !next_child(cpu, mem)? {
            return active_weapon_leave(cpu, mem);
        }
    }
    Err(GuestFault {
        addr: at(cpu.esi, 0x0c),
        len: 4,
        access: Access::Read,
        reason: FaultReason::InvalidOperation,
    })
}

fn next_child(cpu: &mut CpuAbi, mem: &Guest) -> Result<bool, GuestFault> {
    cpu.edx = word(mem, cpu.esi, 0x0c)?;
    cmp(cpu, cpu.edx, NONE, 32);
    Ok(cpu.edx != NONE)
}

fn active_primary_weapon(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = word(mem, cpu.esp, 8)?;
    push(cpu, mem, cpu.ebp)?;
    push(cpu, mem, cpu.esi)?;
    cpu.eax = cpu.ebx;
    cpu.ecx = slot(cpu, cpu.eax);
    cpu.eax &= 0xffff;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(OBJECTS)?;
    cpu.eax = word(mem, cpu.edi, 0x44)?;
    cpu.ecx = shift(cpu, cpu.ecx, 2, true);
    cpu.eax = word(mem, cpu.eax, at(cpu.ecx, 8))?;
    cpu.edx = low16(cpu.edx, sx8(u8_at(mem, cpu.eax, 0x212)?));
    cpu.esi = logic(cpu, NONE, 32);
    cmp(cpu, cpu.edx & 0xffff, 0xffff, 16);
    if cpu.edx & 0xffff != 0xffff {
        cpu.edx = sx16(cpu.edx as u16);
        cpu.esi = word(mem, cpu.eax, at(cpu.edx.wrapping_mul(4), 0x218))?;
    }
    cmp(cpu, cpu.esi, NONE, 32);
    cpu.ebp = cpu.esi;
    if cpu.esi != NONE {
        cpu.eax = word(mem, cpu.esp, 0x18)?;
        if logic(cpu, cpu.eax, 32) != 0 {
            cpu.edi = pop(cpu, mem)?;
            mem.set_u32(cpu.eax, cpu.ebx)?;
            cpu.esi = pop(cpu, mem)?;
            cpu.eax = cpu.ebp;
            cpu.ebp = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            return mem.ret(cpu, 8);
        }
        return active_weapon_leave(cpu, mem);
    }
    cpu.eax = word(mem, cpu.edi, 0x44)?;
    cpu.ecx = word(mem, cpu.eax, at(cpu.ecx, 8))?;
    cpu.edx = word(mem, cpu.ecx, 0x10)?;
    cmp(cpu, cpu.edx, NONE, 32);
    if cpu.edx == NONE {
        return active_weapon_leave(cpu, mem);
    }
    cpu.ebx = word(mem, cpu.esp, 0x18)?;
    active_weapon_from(cpu, mem)
}

fn active_weapon_resume(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    cpu.ebp = cpu.eax;
    cmp(cpu, cpu.ebp, NONE, 32);
    if cpu.ebp != NONE {
        return active_weapon_leave(cpu, mem);
    }
    cpu.edi = mem.u32(OBJECTS)?;
    if next_child(cpu, mem)? {
        active_weapon_from(cpu, mem)
    } else {
        active_weapon_leave(cpu, mem)
    }
}

fn update_predicted_vehicle(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.eax = mem.u32(GAME_OPTIONS)?;
    cpu.ecx = low8(cpu.ecx, u32::from(u8_at(mem, cpu.eax, 0xc)?));
    reserve(cpu, 0x20);
    let mode = cpu.ecx & 0xff;
    cmp(cpu, mode, 4, 8);
    if mode != 4 {
        release(cpu, 0x20);
        return mem.ret(cpu, 0);
    }
    cpu.edx = mem.u32(OBJECTS)?;
    cpu.eax = cpu.ebx;
    cpu.ecx = slot(cpu, cpu.eax);
    cpu.eax = word(mem, cpu.edx, 0x44)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = body(mem, cpu.eax, cpu.ecx)?;
    cpu.eax = word(mem, cpu.esi, 0x14)?;
    cmp(cpu, cpu.eax, NONE, 32);
    push(cpu, mem, cpu.edi)?;
    if cpu.eax != NONE {
        cpu.ecx = low16(cpu.ecx, u32::from(u16_at(mem, cpu.esi, 0x1fc)?));
        cmp(cpu, cpu.ecx & 0xffff, 0xffff, 16);
        if cpu.ecx & 0xffff != 0xffff {
            cpu.edi = word(mem, cpu.esi, 0x2a0)?;
            cmp(cpu, cpu.eax, cpu.edi, 32);
            let mut changed = cpu.eax != cpu.edi;
            if !changed {
                let seat = u32::from(u16_at(mem, cpu.esi, 0x2a4)?);
                cmp(cpu, cpu.ecx & 0xffff, seat, 16);
                changed = cpu.ecx & 0xffff != seat;
            }
            if changed {
                cpu.ecx = 0x1f;
                cpu.eax = cpu.ebx;
                return mem.call(cpu, HAS_ACTION, 0x0d0c71);
            }
        }
    }
    predicted_exit(cpu, mem)
}

/// The unit left its parent: `+2a0` remembers it for the exit action.
fn predicted_exit(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let parent = word(mem, cpu.esi, 0x14)?;
    cmp(cpu, parent, NONE, 32);
    if parent == NONE {
        cpu.eax = word(mem, cpu.esi, 0x2a0)?;
        cmp(cpu, cpu.eax, NONE, 32);
        if cpu.eax != NONE {
            cpu.ecx = low16(cpu.ecx, u32::from(u16_at(mem, cpu.esi, 0x2a4)?));
            put(mem, cpu.esp, 0x0c, cpu.eax)?;
            put16(mem, cpu.esp, 0x10, cpu.ecx)?;
            cpu.ecx = 0x1f;
            cpu.eax = cpu.ebx;
            put(mem, cpu.esp, 8, 0x1c)?;
            return mem.call(cpu, HAS_ACTION, 0x0d0cf6);
        }
    }
    predicted_vehicle_leave(cpu, mem)
}

fn predicted_vehicle_leave(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    release(cpu, 0x20);
    mem.ret(cpu, 0)
}

/// Asks whether the unit runs `action`.
fn ask(cpu: &mut CpuAbi, mem: &mut Guest, action: u32, resume: u32) -> Exit {
    cpu.ecx = action;
    cpu.eax = cpu.ebx;
    mem.call(cpu, HAS_ACTION, resume)
}

fn predicted_vehicle_resume(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x0d0c71 => {
            if logic(cpu, cpu.eax & 0xff, 8) != 0 {
                cmp(cpu, cpu.edi, NONE, 32);
                if cpu.edi == NONE {
                    cpu.edi = 0x1f;
                    cpu.ecx = cpu.ebx;
                    return mem.call(cpu, STOP_ACTION, 0x0d0c86);
                }
            }
            ask(cpu, mem, 0x1d, 0x0d0c92)
        }
        0x0d0c86 => ask(cpu, mem, 0x1d, 0x0d0c92),
        0x0d0c92 | 0x0d0ca2 | 0x0d0cb2 => {
            if logic(cpu, cpu.eax & 0xff, 8) != 0 {
                return predicted_exit(cpu, mem);
            }
            match pc {
                0x0d0c92 => ask(cpu, mem, 0x1e, 0x0d0ca2),
                0x0d0ca2 => ask(cpu, mem, 0x20, 0x0d0cb2),
                _ => {
                    push(cpu, mem, cpu.ebx)?;
                    cpu.ecx = 0x1e;
                    mem.call(cpu, ADD_ACTION, 0x0d0cc1)
                }
            }
        }
        0x0d0cc1 => predicted_exit(cpu, mem),
        0x0d0cf6 => {
            let running = logic(cpu, cpu.eax & 0xff, 8) != 0;
            cpu.edx = low8(cpu.edx, u32::from(running));
            cpu.edi = at(cpu.esp, 8);
            cpu.eax = cpu.ebx;
            put8(mem, cpu.esp, 0x12, cpu.edx)?;
            put8(mem, cpu.esp, 0x13, 1)?;
            mem.call(cpu, START_ACTION, 0x0d0d0f)
        }
        _ => predicted_vehicle_leave(cpu, mem),
    }
}

fn find_nearby_seat(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    reserve(cpu, 0x14);
    let distance = mem.u32(SEAT_DISTANCE)?;
    cpu.xmm[0] = u128::from(distance).to_le_bytes();
    cpu.eax = logic(cpu, NONE, 32);
    cpu.ecx = logic(cpu, 0, 32);
    put(mem, cpu.esp, 4, cpu.eax)?;
    put(mem, cpu.esp, 8, cpu.eax)?;
    put(mem, cpu.esp, 0x0c, cpu.ecx)?;
    put8(mem, cpu.esp, 3, cpu.ecx)?;
    cpu.eax = at(cpu.esp, 3);
    push(cpu, mem, cpu.eax)?;
    cpu.ecx = at(cpu.esp, 0x14);
    push(cpu, mem, cpu.ecx)?;
    cpu.edx = at(cpu.esp, 0x14);
    push(cpu, mem, cpu.edx)?;
    cpu.edx = word(mem, cpu.esp, 0x24)?;
    cpu.eax = at(cpu.esp, 0x14);
    push(cpu, mem, cpu.eax)?;
    cpu.ecx = at(cpu.esp, 0x14);
    push(cpu, mem, cpu.ecx)?;
    push(cpu, mem, cpu.edx)?;
    cpu.edx = word(mem, cpu.esp, 0x34)?;
    put(mem, cpu.esp, 0x28, distance)?;
    mem.call(cpu, NEARBY_SEATS, 0x0c8f3d)
}

fn nearby_resume(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    cpu.eax = word(mem, cpu.esp, 4)?;
    cpu.ecx = word(mem, cpu.esp, 0x20)?;
    cpu.edx = low16(cpu.edx, u32::from(u16_at(mem, cpu.esp, 8)?));
    mem.set_u32(cpu.ecx, cpu.eax)?;
    cpu.eax = word(mem, cpu.esp, 0x24)?;
    put16(mem, cpu.eax, 0, cpu.edx)?;
    cpu.eax = low16(cpu.eax, u32::from(u16_at(mem, cpu.esp, 0x0c)?));
    release(cpu, 0x14);
    mem.ret(cpu, 0x10)
}

fn test_entrance_markers(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    reserve(cpu, 0x1c8);
    let table = mem.u32(OBJECTS)?;
    cpu.edx = word(mem, table, 0x44)?;
    cpu.eax = slot(cpu, cpu.esi);
    cpu.eax = body(mem, cpu.edx, cpu.eax)?;
    cpu.ecx = mem.u32(cpu.eax)?;
    cpu.edx = mem.u32(TAGS)?;
    cpu.ecx = logic(cpu, cpu.ecx & 0xffff, 32);
    cpu.ecx = shift(cpu, cpu.ecx, 4, true);
    cpu.eax = word(mem, cpu.ecx, at(cpu.edx, 8))?;
    cpu.ecx = sx16(u16_at(mem, cpu.esp, 0x1d0)?);
    cpu.edx = word(mem, cpu.eax, 0x1cc)?;
    cpu.ecx = cpu.ecx.wrapping_mul(0xb0);
    cpu.eax = word(mem, cpu.edx, at(cpu.ecx, 0x0c))?;
    for v in [cpu.ebx, cpu.ebp, cpu.edi, 4, cpu.eax, cpu.esi] {
        push(cpu, mem, v)?;
    }
    cpu.ecx = low8(cpu.ecx, logic(cpu, 0, 8));
    cpu.ebx = at(cpu.esp, 0x20);
    put8(mem, cpu.esp, 0x1b, 0)?;
    mem.call(cpu, MARKERS, 0x0c7011)
}

/// The loop head over the `[esp+10h]` markers, until one admits the rider.
fn entrance_from(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let count = word(mem, cpu.esp, 0x10)?;
    cmp(cpu, cpu.ebp, count, 32);
    if (cpu.ebp as i32) >= count as i32 {
        return entrance_leave(cpu, mem);
    }
    cpu.edx = word(mem, cpu.esp, 0x1dc)?;
    cpu.eax = word(mem, cpu.esp, 0x1d8)?;
    cpu.ecx = cpu.edi.wrapping_sub(0x24);
    for v in [cpu.ecx, cpu.edx, cpu.eax] {
        push(cpu, mem, v)?;
    }
    cpu.ebx = cpu.esi;
    mem.call(cpu, SEAT_ENTRANCE, 0x0c7041)
}

fn entrance_leave(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.eax = low8(cpu.eax, u32::from(u8_at(mem, cpu.esp, 0x0f)?));
    cpu.edi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    release(cpu, 0x1c8);
    mem.ret(cpu, 8)
}

fn entrance_resume(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    if pc == 0x0c7011 {
        cpu.eax = sx16(cpu.eax as u16);
        put(mem, cpu.esp, 0x10, cpu.eax)?;
        cpu.ebp = logic(cpu, 0, 32);
        cpu.edi = at(cpu.esp, 0x74);
        return entrance_from(cpu, mem);
    }
    if logic(cpu, cpu.eax & 0xff, 8) != 0 {
        put8(mem, cpu.esp, 0x0f, 1)?;
    }
    cpu.eax = low8(cpu.eax, u32::from(u8_at(mem, cpu.esp, 0x0f)?));
    cpu.ebp = step(cpu, cpu.ebp, false);
    cpu.edi = add(cpu, cpu.edi, 0x70);
    if logic(cpu, cpu.eax & 0xff, 8) == 0 {
        entrance_from(cpu, mem)
    } else {
        entrance_leave(cpu, mem)
    }
}

fn add_initial_weapons(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let table = mem.u32(OBJECTS)?;
    cpu.ecx = table;
    cpu.edx = word(mem, table, 0x44)?;
    cpu.eax = slot(cpu, cpu.edi);
    cpu.eax = body(mem, cpu.edx, cpu.eax)?;
    cpu.ecx = mem.u32(cpu.eax)?;
    cpu.edx = mem.u32(TAGS)?;
    reserve(cpu, 0xc4);
    cpu.ecx = logic(cpu, cpu.ecx & 0xffff, 32);
    cpu.ecx = shift(cpu, cpu.ecx, 4, true);
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = word(mem, cpu.ecx, at(cpu.edx, 8))?;
    cpu.eax = word(mem, cpu.ebx, 0x1c0)?;
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = logic(cpu, 0, 32);
    if logic(cpu, cpu.eax, 32) as i32 <= 0 {
        return initial_weapons_leave(cpu, mem);
    }
    push(cpu, mem, cpu.esi)?;
    initial_weapons_from(cpu, mem)
}

/// The loop head over the definition's starting weapons, `ebp` the next.
fn initial_weapons_from(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    loop {
        cpu.eax = word(mem, cpu.ebx, 0x1c4)?;
        cpu.eax = at(cpu.eax, cpu.ebp.wrapping_mul(8));
        cpu.eax = word(mem, cpu.eax, 4)?;
        cmp(cpu, cpu.eax, NONE, 32);
        if cpu.eax != NONE {
            for v in [0, cpu.edi, cpu.eax] {
                push(cpu, mem, v)?;
            }
            cpu.esi = at(cpu.esp, 0x18);
            return mem.call(cpu, PLACEMENT, 0x0ccb0f);
        }
        if !next_initial_weapon(cpu, mem)? {
            cpu.esi = pop(cpu, mem)?;
            return initial_weapons_leave(cpu, mem);
        }
    }
}

fn next_initial_weapon(cpu: &mut CpuAbi, mem: &Guest) -> Result<bool, GuestFault> {
    cpu.eax = word(mem, cpu.ebx, 0x1c0)?;
    cpu.ebp = step(cpu, cpu.ebp, false);
    cmp(cpu, cpu.ebp, cpu.eax, 32);
    Ok((cpu.ebp as i32) < cpu.eax as i32)
}

fn initial_weapons_leave(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    release(cpu, 0xc4);
    mem.ret(cpu, 0)
}

fn initial_weapons_advance(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    if next_initial_weapon(cpu, mem)? {
        initial_weapons_from(cpu, mem)
    } else {
        cpu.esi = pop(cpu, mem)?;
        initial_weapons_leave(cpu, mem)
    }
}

fn initial_weapons_resume(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x0ccb0f => {
            cpu.ecx = cpu.esi;
            push(cpu, mem, cpu.ecx)?;
            mem.call(cpu, NEW_OBJECT, 0x0ccb17)
        }
        0x0ccb17 => {
            cpu.esi = cpu.eax;
            cmp(cpu, cpu.esi, NONE, 32);
            if cpu.esi == NONE {
                return initial_weapons_advance(cpu, mem);
            }
            cpu.edx = mem.u32(GAME_OPTIONS)?;
            let engine = word(mem, cpu.edx, 8)?;
            cmp(cpu, engine, 2, 32);
            if engine == 2 {
                let table = mem.u32(OBJECTS)?;
                cpu.ecx = table;
                cpu.edx = word(mem, table, 0x44)?;
                cpu.eax = slot(cpu, cpu.esi);
                cpu.eax = body(mem, cpu.edx, cpu.eax)?;
                cpu.ecx = mem.u32(cpu.eax)?;
                push(cpu, mem, cpu.ecx)?;
                cpu.eax = cpu.edi;
                return mem.call(cpu, HAS_WEAPON, 0x0ccb4b);
            }
            offer_weapon(cpu, mem)
        }
        0x0ccb4b => {
            if logic(cpu, cpu.eax & 0xff, 8) != 0 {
                discard_weapon(cpu, mem)
            } else {
                offer_weapon(cpu, mem)
            }
        }
        0x0ccb58 => {
            if logic(cpu, cpu.eax & 0xff, 8) != 0 {
                initial_weapons_advance(cpu, mem)
            } else {
                discard_weapon(cpu, mem)
            }
        }
        _ => initial_weapons_advance(cpu, mem),
    }
}

fn offer_weapon(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    for v in [1, cpu.esi, cpu.edi] {
        push(cpu, mem, v)?;
    }
    mem.call(cpu, ADD_WEAPON, 0x0ccb58)
}

fn discard_weapon(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    push(cpu, mem, cpu.esi)?;
    mem.call(cpu, DELETE_OBJECT, 0x0ccb62)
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
            .map_err(|_| anyhow::anyhow!("unknown unit animation method at {entry:#x}"))?;
        let site = &SITES[index];
        let resumes = site.resume.map_or(&[][..], |(pcs, _)| pcs);
        ensure!(
            dispatch.override_name(entry).is_none()
                && !resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate unit animation method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, site.len as usize)?) == site.hash,
            "unexpected unit animation method at {entry:#x}"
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
