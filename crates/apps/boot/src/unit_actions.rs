//! Retail's unit actions (`units`, `unit_animation`): driver and gunner
//! seats, weapon and grenade drops, deletion, and the custom, stop and IK
//! animation requests. Registers, flags, stack slots and guest memory are
//! left as retail leaves them, and every callee stays one guest call. A site
//! binds only the whole retail body, by length and hash.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{fnv64, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use ir::SseOp;
use runtime::{
    CpuAbi, Dispatch, Guest, GuestFault, TransferAbi,
    guest::{Access, FaultReason},
};
use xbe::Xbe;

#[cfg(test)]
mod tests;

pub(crate) const FEATURE: &str = "host:unit_action";
pub(crate) const NAME: &str = "Unit action";

/// The object table; its `+44` the headers, 12 bytes each, `+8` the body.
const OBJECTS: u32 = 0x4e_0300;
/// The tag instances, 16 bytes each, `+8` the definition.
const TAGS: u32 = 0x4e_3b44;
const GAME_GLOBALS: u32 = 0x4e_034c;
const GAME_OPTIONS: u32 = 0x4e_6948;
/// The players; its `+44` the records, `21c` bytes each.
const PLAYERS: u32 = 0x4e_8c24;
/// The first person weapons, `1b0` bytes each from `+150`.
const FIRST_PERSON: u32 = 0x51_e9c0;
/// The vtable slot through which a unit is told its weapon was forced away.
const FORCE_DROP_HOOK: u32 = 0x46_77ec;
/// The arguments of the two melee sounds.
const SOUND_ECX: u32 = 0x46_8788;
const SOUND_EAX: u32 = 0x46_87a8;
/// The jump table of `allows_weapon_ik` and its case bytes.
const IK_CASES: u32 = 0x11_1478;
const IK_CASE_OF: u32 = 0x11_1480;
const IK_REFUSED: u32 = 0x11_13e8;
/// Retail's `.rdata` floats.
const FULL_WEIGHT: u32 = 0x45_dbc0;
/// The perform callback of the weapon drop action, the first word of the
/// record `[4677ec]` names: retail's `.data` table at `4677c8`, entry 9.
const FORCE_DROP_ACTION: u32 = 0x0e_8de0;
const NONE: u32 = u32::MAX;
/// A handle's slot is 16 bits, so a chain of more links than this repeats a
/// body: a cycle, which retail would spin on and a host must not.
const MAXIMUM_LINKS: u32 = 0x1_0000;

const ITERATE_OBJECTS: u32 = 0x0b_aeb0;
const OBJECT_OF_PARENT: u32 = 0x0b_af80;
const ATTACHMENT: u32 = 0x0b_a350;
const PLACEMENT: u32 = 0x0b_7930;
const NEW_OBJECT: u32 = 0x0b_7b40;
const WAKE: u32 = 0x0b_58c0;
const DELETE_OBJECT: u32 = 0x0b_8540;
const PREDICT_FORCE_DROP: u32 = 0x0b_7360;
const RESERVE_BLOCK: u32 = 0x0b_c380;
const UPDATE_DRIVER: u32 = 0x0c_c810;
const WEAPON_GONE: u32 = 0x0c_ea00;
const UNREADY_WEAPON: u32 = 0x0c_ea70;
const TOSS_ITEM: u32 = 0x0c_e6b0;
const DROP_SLOT: u32 = 0x0c_e920;
const FORCE_DROP: u32 = 0x0c_e520;
const EQUIP_SLOT: u32 = 0x0c_deb0;
const SEAT_IS_CLOSED: u32 = 0x0c_7070;
const CHANGED_DRIVER: u32 = 0x1b_bdf0;
const START_ACTION: u32 = 0x0e_6900;
const ITEM_DETACH: u32 = 0x10_ca80;
const ITEM_RELEASE: u32 = 0x10_cdf0;
const ITEM_RESET: u32 = 0x10_cd50;
const ITEM_CAN_DROP: u32 = 0x10_1640;
const ITEM_IS_LOOSE: u32 = 0x10_0f00;
const HAS_MELEE: u32 = 0x10_12c0;
const PLAY_MELEE: u32 = 0x18_8180;
const PLAY_SOUND: u32 = 0x18_9060;
const SET_AGE: u32 = 0x15_e050;
const WEAPON_CHANGED: u32 = 0x15_20f0;
const SEAT_AND_STATE: u32 = 0x10_f630;
const SET_STATE: u32 = 0x10_f430;
const STOP_WEAPON: u32 = 0x10_f260;
const IK_IS_ENABLED: u32 = 0x11_1590;
const SYNC_CHANNELS: u32 = 0x11_4330;
const SET_WEAPON_TYPE: u32 = 0x11_4ec0;
const RESOLVE_NAME: u32 = 0x1d_d0b0;
const BEGIN_CUSTOM: u32 = 0x11_b710;
const HAS_ANIMATION: u32 = 0x1c_b0d0;
const GRAPH_ENTRY: u32 = 0x1d_aea0;
const CHANNEL_GRAPH: u32 = 0x1c_63f0;
const PLAY_OVERLAY: u32 = 0x1c_b490;
const PLAY_BASE: u32 = 0x1c_cae0;
const FIRST_PERSON_EVENT: u32 = 0x1e_6980;

type Exit = Result<TransferAbi, GuestFault>;
type Run = fn(&mut CpuAbi, &mut Guest) -> Exit;
type Resume = fn(&mut CpuAbi, &mut Guest, u32) -> Exit;

/// A zero-width execution fault carries `#XM` through the memory-only body.
fn simd_fault(pc: u32) -> GuestFault {
    GuestFault {
        addr: pc,
        len: 0,
        access: Access::Execute,
        reason: FaultReason::InvalidOperation,
    }
}

fn finish(cpu: &mut CpuAbi, ctx: &mut runtime::ExecCtx, step: Exit) -> Exit {
    match step {
        Err(fault) if fault == simd_fault(fault.addr) => {
            cpu.eip = fault.addr;
            Ok(crate::callback_abi::finish_simd(
                cpu,
                ctx,
                TransferAbi::fault(0),
            ))
        }
        other => other,
    }
}

#[derive(Clone, Copy)]
struct Site {
    entry: u32,
    len: u32,
    /// FNV-1a 64 of the retail body.
    hash: u64,
    run: Run,
    resumes: &'static [u32],
    resume: Resume,
    /// The direct callees.
    callees: &'static [u32],
}

const fn site(
    entry: u32,
    len: u32,
    hash: u64,
    run: Run,
    callees: &'static [u32],
    resumes: &'static [u32],
    resume: Resume,
) -> Site {
    Site {
        entry,
        len,
        hash,
        run,
        resumes,
        resume,
        callees,
    }
}

// In address order.
#[rustfmt::skip]
static SITES: &[Site] = &[
    site(0x0c4410, 1040, 0x7e48_4f41_9579_955f, unit_new,
        &[RESERVE_BLOCK, STOP_WEAPON, SET_WEAPON_TYPE, SET_STATE],
        &[0x0c45e4, 0x0c45f7, 0x0c460a, 0x0c4651, 0x0c466e, 0x0c4782], new_resume),
    site(0x0cc170, 307, 0xd3f8_5aab_a78c_b3b6, any_unit_is_dangerous,
        &[ITERATE_OBJECTS], &[0x0cc1a4, 0x0cc267], dangerous_resume),
    site(0x0cc810, 661, 0x39b4_d294_02d1_da62, update_driver_and_gunner,
        &[UPDATE_DRIVER, CHANGED_DRIVER], &[0x0cca54, 0x0cca9f], driver_resume),
    site(0x0ce520, 389, 0x0c7b_6c2e_41f5_57af, force_drop_weapon,
        &[PREDICT_FORCE_DROP, FIRST_PERSON_EVENT, START_ACTION, DROP_SLOT],
        &[0x0ce5b4, 0x0ce5bc, 0x0ce62d, 0x0ce684, 0x0ce69b], force_drop_resume),
    site(0x0ce920, 224, 0xd7fd_cb17_6b4d_c5e0, drop_inventory_weapon,
        &[ITEM_IS_LOOSE, ITEM_CAN_DROP, UNREADY_WEAPON, EQUIP_SLOT],
        &[0x0ce988, 0x0ce993, 0x0ce9ae, 0x0ce9ea], inventory_drop_resume),
    site(0x0ceb30, 423, 0x6ded_d4c5_2f0a_2cde, drop_grenades,
        &[PLACEMENT, NEW_OBJECT, ITEM_DETACH, ITEM_RESET, ITEM_RELEASE, DELETE_OBJECT, TOSS_ITEM],
        &[0x0cebe0, 0x0cebe8, 0x0cebf9, 0x0cec00, 0x0cec53, 0x0cec5c, 0x0cec67, 0x0cec8c],
        grenades_resume),
    site(0x0ced30, 359, 0x64df_4825_1fb9_9f82, handle_deleted_object,
        &[WAKE, WEAPON_GONE, EQUIP_SLOT], &[0x0cedee, 0x0cedfd, 0x0cee31], deleted_resume),
    site(0x0ceee0, 350, 0x717a_241b_e13a_08ee, melee_sound,
        &[HAS_MELEE, OBJECT_OF_PARENT, PLAY_MELEE, PLAY_SOUND],
        &[0x0cef29, 0x0cef65, 0x0cef9a, 0x0ceff9, 0x0cf037], melee_resume),
    site(0x0d09c0, 426, 0x65d6_a83f_cc57_5122, set_weapon_type,
        &[FORCE_DROP, PLACEMENT, NEW_OBJECT, SET_AGE, UNREADY_WEAPON, WEAPON_CHANGED, START_ACTION],
        &[0x0d0a7b, 0x0d0a97, 0x0d0a9f, 0x0d0aba, 0x0d0acc, 0x0d0adc, 0x0d0b5e],
        weapon_type_resume),
    site(0x1101e0, 433, 0x2eb2_482b_5aec_57e8, set_custom_animation,
        &[RESOLVE_NAME, BEGIN_CUSTOM, HAS_ANIMATION, STOP_WEAPON, GRAPH_ENTRY, CHANNEL_GRAPH,
          PLAY_OVERLAY, SYNC_CHANNELS, PLAY_BASE],
        &[0x110241, 0x110290, 0x1102a3, 0x1102cf, 0x1102d5, 0x110308, 0x11031a, 0x110325,
          0x110330, 0x110341, 0x11035c, 0x110373],
        custom_resume),
    site(0x1112f0, 406, 0xb933_376f_3484_5afc, allows_weapon_ik,
        &[SEAT_IS_CLOSED, IK_IS_ENABLED], &[0x1113f1, 0x11146b], weapon_ik_resume),
    site(0x111490, 249, 0x38cc_3881_ac2a_66ce, allows_vehicle_ik,
        &[SEAT_IS_CLOSED, IK_IS_ENABLED], &[0x1114cf, 0x11157d], vehicle_ik_resume),
    site(0x1140b0, 399, 0xbe0e_ec19_7d51_43db, stop_action,
        &[ATTACHMENT, SEAT_AND_STATE, SET_STATE],
        &[0x114160, 0x1141ed, 0x114205, 0x11422d], stop_resume),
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

/// `cmp a,b` then `je`.
fn equals(cpu: &mut CpuAbi, a: u32, b: u32) -> bool {
    cmp(cpu, a, b, 32);
    a == b
}

fn sub(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    cmp(cpu, a, b, 32);
    a.wrapping_sub(b)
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
fn step(cpu: &mut CpuAbi, a: u32, down: bool, bits: u32) -> u32 {
    let (carry, known) = (cpu.eflags & CF, cpu.eflags_defined & CF);
    let r = if down {
        cmp(cpu, a, 1, bits);
        a.wrapping_sub(1)
    } else {
        add(cpu, a, 1)
    };
    cpu.eflags = cpu.eflags & !CF | carry;
    cpu.eflags_defined = cpu.eflags_defined & !CF | known;
    r
}

/// Two-operand `imul`, which defines only CF and OF.
fn imul(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    let full = i64::from(a as i32) * i64::from(b as i32);
    let over = full != i64::from(full as i32);
    flags(cpu, CF | OF, when(over, CF | OF), PF | AF | ZF | SF);
    full as u32
}

/// `comiss a,b` at `pc`; true when `a` is not below `b`. An unmasked
/// exception faults there and leaves EFLAGS.
fn comiss(cpu: &mut CpuAbi, pc: u32, a: u32, b: u32) -> Result<bool, GuestFault> {
    let set = ir::interp::sse_op(&mut cpu.mxcsr, SseOp::Comiss, &[a.into(), b.into()])
        .map_err(|_| simd_fault(pc))? as u32;
    flags(cpu, STATUS, set, 0);
    Ok(set & CF == 0)
}

/// `sub esp,n` and `add esp,n`.
fn reserve(cpu: &mut CpuAbi, n: u32) {
    cpu.esp = sub(cpu, cpu.esp, n);
}

fn release(cpu: &mut CpuAbi, n: u32) {
    cpu.esp = add(cpu, cpu.esp, n);
}

/// A `shr`, or a `shl` when `left`, of a `bits`-wide value by 2 or more,
/// which leaves OF and AF undefined.
fn shift(cpu: &mut CpuAbi, a: u32, count: u32, left: bool, bits: u32) -> u32 {
    let mask = NONE >> (32 - bits);
    let a = a & mask;
    let (r, carry) = if left {
        ((a << count) & mask, a >> (bits - count) & 1)
    } else {
        (a >> count, a >> (count - 1) & 1)
    };
    flags(cpu, CF | PF | ZF | SF, szp(r, bits) | carry, AF | OF);
    r
}

fn low8(old: u32, v: u32) -> u32 {
    old & !0xff | v & 0xff
}

fn low16(old: u32, v: u32) -> u32 {
    old & !0xffff | v & 0xffff
}

fn sx8(v: u32) -> u32 {
    v as u8 as i8 as u32
}

fn sx16(v: u32) -> u32 {
    v as u16 as i16 as u32
}

fn at(base: u32, offset: u32) -> u32 {
    base.wrapping_add(offset)
}

fn byte(mem: &Guest, base: u32, offset: u32) -> Result<u32, GuestFault> {
    mem.u8(at(base, offset)).map(u32::from)
}

fn half(mem: &Guest, base: u32, offset: u32) -> Result<u32, GuestFault> {
    Ok(u32::from(u16::from_le_bytes(mem.read(at(base, offset))?)))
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

fn push_all(cpu: &mut CpuAbi, mem: &mut Guest, words: &[u32]) -> Result<(), GuestFault> {
    words.iter().try_for_each(|&v| push(cpu, mem, v))
}

/// `and h,0ffffh; lea h,[h+h*2]`: the handle's slot times three.
fn slot(cpu: &mut CpuAbi, handle: u32) -> u32 {
    logic(cpu, handle & 0xffff, 32) * 3
}

fn body(mem: &Guest, headers: u32, slot: u32) -> Result<u32, GuestFault> {
    word(mem, headers, slot.wrapping_mul(4).wrapping_add(8))
}

/// `mov t,[4e3b44h]; and h,0ffffh; shl h,4; mov d,[h+t+8]`: the definition
/// of `tag`, leaving `shl`'s flags.
fn definition(cpu: &mut CpuAbi, mem: &Guest, tags: u32, tag: u32) -> Result<u32, GuestFault> {
    let index = logic(cpu, tag & 0xffff, 32);
    let offset = shift(cpu, index, 4, true, 32);
    word(mem, tags, at(offset, 8))
}

fn cycle(addr: u32) -> GuestFault {
    GuestFault {
        addr,
        len: 4,
        access: Access::Read,
        reason: FaultReason::InvalidOperation,
    }
}

fn any_unit_is_dangerous(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    reserve(cpu, 0x14);
    push_all(cpu, mem, &[cpu.ebx, cpu.ebp, cpu.esi, cpu.edi])?;
    cpu.eax = at(cpu.esp, 0x14);
    cpu.ebx = logic(cpu, NONE, 32);
    push(cpu, mem, cpu.eax)?;
    put(mem, cpu.esp, 0x24, 0x8686_8686)?;
    put(mem, cpu.esp, 0x18, 3)?;
    put8(mem, cpu.esp, 0x1c, 1)?;
    put16(mem, cpu.esp, 0x1e, 0)?;
    put(mem, cpu.esp, 0x20, cpu.ebx)?;
    mem.call(cpu, ITERATE_OBJECTS, 0x0cc1a4)
}

fn dangerous_resume(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    logic(cpu, cpu.eax, 32);
    put(mem, cpu.esp, 0x10, cpu.eax)?;
    if cpu.eax == 0 {
        return dangerous_leave(cpu, mem, None);
    }
    if pc == 0x0cc1a4 {
        cpu.ecx = mem.u32(OBJECTS)?;
        cpu.ebp = word(mem, cpu.ecx, 0x44)?;
    }
    cpu.edi = word(mem, cpu.esp, 0x1c)?;
    cpu.ecx = cpu.edi;
    cpu.edx = slot(cpu, cpu.ecx);
    cpu.ecx &= 0xffff;
    cpu.edx = body(mem, cpu.ebp, cpu.edx)?;
    cpu.ecx = sx16(half(mem, cpu.edx, 0x12a)?);
    cpu.ecx = add(cpu, cpu.ecx, cpu.edx);
    let graph = word(mem, cpu.ecx, 0x68)?;
    cpu.esi = cpu.ebx;
    if !equals(cpu, graph, cpu.ebx) && {
        let seat = mem.u32(cpu.ecx)?;
        !equals(cpu, seat, cpu.ebx)
    } {
        let state = half(mem, cpu.ecx, 6)?;
        cmp(cpu, state, cpu.ebx, 16);
        if state != cpu.ebx & 0xffff {
            cpu.esi = word(mem, cpu.ecx, 0x7c)?;
        }
    }
    // Berserk, fleeing and boarding flags, the last one through `edx`.
    for bit in [0x16, 0x1a, 0x1b] {
        cpu.ecx = sx16(half(mem, cpu.edx, 0x346)?);
        let value = word(mem, at(cpu.ecx, cpu.edx), 4)?;
        let value = shift(cpu, value, bit, false, 32);
        if bit == 0x1b {
            cpu.edx = value;
        } else {
            cpu.ecx = value;
        }
        if logic(cpu, value & 1, 8) != 0 {
            cpu.ecx = word(mem, cpu.esp, 0x28)?;
            return dangerous_leave(cpu, mem, Some(cpu.ecx));
        }
    }
    if equals(cpu, cpu.esi, 0x0c00_0043) || equals(cpu, cpu.esi, 0x0d00_0042) {
        cpu.ecx = sx16(half(mem, cpu.eax, 0x33e)?);
        cpu.edx = low8(cpu.edx, byte(mem, cpu.ecx, cpu.eax)?);
        cpu.edx = low8(cpu.edx, shift(cpu, cpu.edx, 2, false, 8));
        if logic(cpu, cpu.edx & 1, 8) == 0 {
            cpu.ecx = sx16(half(mem, cpu.eax, 0x12a)?);
            let flag = byte(mem, at(cpu.ecx, cpu.eax), 0x6c)?;
            if logic(cpu, flag & 1, 8) == 0 {
                cpu.eax = word(mem, cpu.esp, 0x28)?;
                return dangerous_leave(cpu, mem, Some(cpu.eax));
            }
        }
    }
    cpu.edx = at(cpu.esp, 0x14);
    push(cpu, mem, cpu.edx)?;
    mem.call(cpu, ITERATE_OBJECTS, 0x0cc267)
}

/// `out` receives the dangerous unit's handle.
fn dangerous_leave(cpu: &mut CpuAbi, mem: &mut Guest, out: Option<u32>) -> Exit {
    if let Some(out) = out {
        mem.set_u32(out, cpu.edi)?;
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.eax = low8(cpu.eax, u32::from(out.is_some()));
    if out.is_none() {
        logic(cpu, 0, 8);
    }
    cpu.ebx = pop(cpu, mem)?;
    release(cpu, 0x14);
    mem.ret(cpu, 4)
}

fn update_driver_and_gunner(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    reserve(cpu, 0x18);
    cpu.eax = word(mem, cpu.esp, 0x1c)?;
    cpu.edx = mem.u32(OBJECTS)?;
    cpu.ecx = word(mem, cpu.edx, 0x44)?;
    let unit_slot = slot(cpu, cpu.eax);
    push(cpu, mem, cpu.ebx)?;
    cpu.eax = unit_slot;
    push(cpu, mem, cpu.ebp)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = body(mem, cpu.ecx, unit_slot)?;
    cpu.eax = mem.u32(cpu.esi)?;
    cpu.ecx = mem.u32(TAGS)?;
    cpu.ebx = definition(cpu, mem, cpu.ecx, cpu.eax)?;
    cpu.eax = word(mem, cpu.esi, 0x248)?;
    cpu.ebp = logic(cpu, NONE, 32);
    put(mem, cpu.esi, 0x248, cpu.ebp)?;
    put(mem, cpu.esi, 0x24c, cpu.ebp)?;
    cpu.ecx = word(mem, cpu.ebx, 0xbc)?;
    cpu.ecx = shift(cpu, cpu.ecx, 0x1a, false, 32);
    let inherits = logic(cpu, cpu.ecx & 1, 8) != 0;
    push(cpu, mem, cpu.edi)?;
    put(mem, cpu.esp, 0x20, cpu.ebx)?;
    put(mem, cpu.esp, 0x24, cpu.eax)?;
    if inherits {
        cpu.edi = word(mem, cpu.esi, 0x14)?;
        if !equals(cpu, cpu.edi, cpu.ebp) && {
            let next = word(mem, cpu.esi, 0x12c)?;
            equals(cpu, next, cpu.ebp)
        } {
            cpu.ecx = word(mem, cpu.edx, 0x44)?;
            cpu.eax = cpu.edi;
            cpu.eax = slot(cpu, cpu.eax);
            put(mem, cpu.esp, 0x1c, cpu.edx)?;
            let kind = byte(mem, cpu.ecx, at(cpu.eax.wrapping_mul(4), 3))?;
            cpu.ecx = low8(cpu.ecx, kind);
            cpu.edx = 1 << (cpu.ecx & 31);
            let biped_or_vehicle = logic(cpu, cpu.edx & 3, 8) != 0;
            cpu.edx = word(mem, cpu.esp, 0x1c)?;
            if biped_or_vehicle {
                put(mem, cpu.esi, 0x24c, cpu.edi)?;
            }
        }
    }
    put(mem, cpu.esp, 0x1c, 0)?;
    driver_pass(cpu, mem)
}

/// One of the two passes over the children.
fn driver_pass(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    loop {
        cpu.ebp = word(mem, cpu.esi, 0x10)?;
        cmp(cpu, cpu.ebp, NONE, 32);
        put(mem, cpu.esp, 0x14, cpu.ebp)?;
        if cpu.ebp != NONE {
            return driver_from(cpu, mem);
        }
        if !next_driver_pass(cpu, mem)? {
            return driver_leave(cpu, mem);
        }
    }
}

fn next_driver_pass(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    cpu.eax = word(mem, cpu.esp, 0x1c)?;
    cpu.eax = step(cpu, cpu.eax, false, 32);
    cmp(cpu, cpu.eax, 2, 32);
    put(mem, cpu.esp, 0x1c, cpu.eax)?;
    Ok((cpu.eax as i32) < 2)
}

/// Walks the siblings from `ebp`, up to the next child to recurse into.
fn driver_from(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    for _ in 0..MAXIMUM_LINKS {
        cpu.ecx = word(mem, cpu.edx, 0x44)?;
        cpu.eax = cpu.ebp;
        cpu.eax = slot(cpu, cpu.eax);
        cpu.edi = body(mem, cpu.ecx, cpu.eax)?;
        cpu.ecx = low8(cpu.ecx, byte(mem, cpu.edi, 0xaa)?);
        cpu.eax = 1 << (cpu.ecx & 31);
        put(mem, cpu.esp, 0x18, cpu.edi)?;
        if logic(cpu, cpu.eax & 3, 8) != 0 {
            consider_child(cpu, mem)?;
            push(cpu, mem, cpu.ebp)?;
            return mem.call(cpu, UPDATE_DRIVER, 0x0cca54);
        }
        if !next_sibling(cpu, mem)? {
            return if next_driver_pass(cpu, mem)? {
                driver_pass(cpu, mem)
            } else {
                driver_leave(cpu, mem)
            };
        }
    }
    Err(cycle(at(cpu.edi, 0x0c)))
}

fn next_sibling(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    cpu.ebp = word(mem, cpu.edi, 0x0c)?;
    cmp(cpu, cpu.ebp, NONE, 32);
    put(mem, cpu.esp, 0x14, cpu.ebp)?;
    Ok(cpu.ebp != NONE)
}

/// Makes the child `ebp` the driver or gunner its seat says it is. The first
/// pass takes marked seats and the first pass of a seat flag, the second the
/// rest.
fn consider_child(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    cpu.eax = low16(cpu.eax, half(mem, cpu.edi, 0x1fc)?);
    cmp(cpu, cpu.eax & 0xffff, 0xffff, 16);
    if cpu.eax & 0xffff == 0xffff {
        cpu.ecx = mem.u32(cpu.edi)?;
        cpu.edx = mem.u32(TAGS)?;
        cpu.eax = definition(cpu, mem, cpu.edx, cpu.ecx)?;
        cpu.ecx = word(mem, cpu.eax, 0xbc)?;
        cpu.ecx = shift(cpu, cpu.ecx, 0x19, false, 32);
        if logic(cpu, cpu.ecx & 1, 8) != 0 {
            return take_gunner(cpu, mem);
        }
        return Ok(());
    }
    cpu.edi = word(mem, cpu.ebx, 0x1cc)?;
    cpu.eax = sx16(cpu.eax);
    cpu.eax = imul(cpu, cpu.eax, 0xb0);
    cpu.ecx = word(mem, cpu.eax, cpu.edi)?;
    cpu.eax = add(cpu, cpu.eax, cpu.edi);
    cpu.edx = shift(cpu, cpu.ecx, 0xb, false, 32);
    cpu.edx = low8(cpu.edx, logic(cpu, cpu.edx & 1, 8));
    if cpu.edx & 0xff != 0 {
        cpu.ebx = shift(cpu, cpu.ecx, 0xd, false, 32);
        if logic(cpu, cpu.ebx & 1, 8) == 0 {
            return Ok(());
        }
    }
    cpu.ebx = shift(cpu, cpu.ecx, 2, false, 32);
    cpu.ebx = low8(cpu.ebx, logic(cpu, cpu.ebx & 1, 8));
    put8(mem, cpu.esp, 0x13, cpu.ebx)?;
    cpu.ebx = shift(cpu, cpu.ecx, 3, false, 32);
    cpu.ecx = shift(cpu, cpu.ecx, 0x12, false, 32);
    cpu.ebx = low8(cpu.ebx, logic(cpu, cpu.ebx & 1, 8));
    let needs_rider = logic(cpu, cpu.ecx & 1, 8) != 0;
    cpu.ecx = word(mem, cpu.esp, 0x18)?;
    if needs_rider {
        let rider = word(mem, cpu.ecx, 0x13c)?;
        if !equals(cpu, rider, NONE) {
            cpu.ebx = low8(cpu.ebx, 1);
        }
    }
    let pass = word(mem, cpu.esp, 0x1c)?;
    cmp(cpu, pass, 0, 32);
    let marked = logic(cpu, cpu.edx & 0xff, 8) != 0;
    let seat_first = if pass == 0 {
        if marked {
            true
        } else {
            cpu.ebp = sx16(half(mem, cpu.ecx, 0x346)?);
            let flag = byte(mem, at(cpu.ecx, cpu.ebp), 8)?;
            let set = logic(cpu, flag & 1, 8) != 0;
            cpu.ebp = word(mem, cpu.esp, 0x14)?;
            set
        }
    } else if !marked {
        true
    } else {
        cpu.ecx = sx16(half(mem, cpu.ecx, 0x346)?);
        cpu.ebp = word(mem, cpu.esp, 0x18)?;
        cpu.ecx = word(mem, at(cpu.ecx, cpu.ebp), 4)?;
        cpu.ebp = word(mem, cpu.esp, 0x14)?;
        cpu.ecx = shift(cpu, cpu.ecx, 0x1f, false, 32);
        if logic(cpu, cpu.ecx & 1, 8) == 0 {
            true
        } else {
            cpu.ecx = low8(cpu.ecx, 1);
            return ranked_seat(cpu, mem);
        }
    };
    if seat_first {
        cpu.ecx = low8(cpu.ecx, logic(cpu, 0, 8));
        return ranked_seat(cpu, mem);
    }
    take_driver(cpu, mem)
}

/// The linked seat at `+3e` widens what a marked seat may drive and gun.
fn ranked_seat(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    if logic(cpu, cpu.edx & 0xff, 8) != 0 {
        cpu.eax = low16(cpu.eax, half(mem, cpu.eax, 0x3e)?);
        cmp(cpu, cpu.eax & 0xffff, 0xffff, 16);
        if cpu.eax & 0xffff != 0xffff {
            cpu.eax = sx16(cpu.eax);
            cpu.eax = imul(cpu, cpu.eax, 0xb0);
            cpu.eax = add(cpu, cpu.eax, cpu.edi);
            cpu.eax = mem.u32(cpu.eax)?;
            cpu.edx = shift(cpu, cpu.eax, 2, false, 32);
            if logic(cpu, cpu.edx & 1, 8) != 0 {
                put8(mem, cpu.esp, 0x13, 1)?;
            }
            cpu.eax = shift(cpu, cpu.eax, 3, false, 32);
            if logic(cpu, cpu.eax & 1, 8) != 0 {
                cpu.ebx = low8(cpu.ebx, 1);
            }
        }
    }
    if logic(cpu, cpu.ecx & 0xff, 8) != 0 {
        take_driver(cpu, mem)
    } else {
        Ok(())
    }
}

fn take_driver(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    cpu.eax = low8(cpu.eax, byte(mem, cpu.esp, 0x13)?);
    if logic(cpu, cpu.eax & 0xff, 8) != 0 {
        cpu.eax = word(mem, cpu.esi, 0x134)? >> 1;
        if logic(cpu, cpu.eax & 1, 8) == 0 {
            cpu.ecx = word(mem, cpu.esi, 0x248)?;
            cpu.eax = logic(cpu, NONE, 32);
            if equals(cpu, cpu.ecx, cpu.eax) {
                let gunner = logic(cpu, cpu.ebx & 0xff, 8) != 0;
                put(mem, cpu.esi, 0x248, cpu.ebp)?;
                if !gunner {
                    return Ok(());
                }
                let current = word(mem, cpu.esi, 0x24c)?;
                if equals(cpu, current, cpu.eax) {
                    put(mem, cpu.esi, 0x24c, cpu.ebp)?;
                }
                return Ok(());
            }
        }
    }
    if logic(cpu, cpu.ebx & 0xff, 8) != 0 {
        take_gunner(cpu, mem)
    } else {
        Ok(())
    }
}

/// Takes an empty gunner seat, or one the driver holds.
fn take_gunner(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    cpu.eax = word(mem, cpu.esi, 0x24c)?;
    if equals(cpu, cpu.eax, NONE) || {
        let driver = word(mem, cpu.esi, 0x248)?;
        equals(cpu, cpu.eax, driver)
    } {
        put(mem, cpu.esi, 0x24c, cpu.ebp)?;
    }
    Ok(())
}

fn driver_leave(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.eax = word(mem, cpu.esi, 0x248)?;
    cpu.edx = word(mem, cpu.esp, 0x24)?;
    let changed = !equals(cpu, cpu.edx, cpu.eax);
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    if changed {
        cpu.eax = word(mem, cpu.esp, 0x1c)?;
        return mem.call(cpu, CHANGED_DRIVER, 0x0cca9f);
    }
    release(cpu, 0x18);
    mem.ret(cpu, 4)
}

fn driver_resume(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    if pc == 0x0cca9f {
        release(cpu, 0x18);
        return mem.ret(cpu, 4);
    }
    cpu.edx = mem.u32(OBJECTS)?;
    cpu.ebx = word(mem, cpu.esp, 0x20)?;
    cpu.edi = word(mem, cpu.esp, 0x18)?;
    if next_sibling(cpu, mem)? {
        driver_from(cpu, mem)
    } else if next_driver_pass(cpu, mem)? {
        driver_pass(cpu, mem)
    } else {
        driver_leave(cpu, mem)
    }
}

/// The grenade counts at `+23e`, one byte per type, each thrown one at a time.
fn drop_grenades(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    reserve(cpu, 0xd8);
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = word(mem, cpu.esp, 0xe4)?;
    cpu.eax = cpu.ebp;
    cpu.ebx = slot(cpu, cpu.eax);
    cpu.eax = mem.u32(OBJECTS)?;
    cpu.ecx = word(mem, cpu.eax, 0x44)?;
    cpu.ebx = shift(cpu, cpu.ebx, 2, true, 32);
    cpu.eax = word(mem, cpu.ecx, at(cpu.ebx, 8))?;
    cpu.ecx = logic(cpu, 0, 32);
    cpu.eax = add(cpu, cpu.eax, 0x23e);
    push(cpu, mem, cpu.esi)?;
    cpu.edx = cpu.eax;
    push(cpu, mem, cpu.edi)?;
    put(mem, cpu.esp, 0x10, cpu.ecx)?;
    put(mem, cpu.esp, 0x14, cpu.ecx)?;
    put(mem, cpu.esp, 0x20, cpu.eax)?;
    put(mem, cpu.esp, 0x18, cpu.edx)?;
    grenades_from(cpu, mem)
}

/// The loop head over grenade types, `ecx` the offset of the type's entry.
fn grenades_from(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    loop {
        cpu.esi = mem.u32(GAME_GLOBALS)?;
        cpu.edi = word(mem, cpu.esi, 0x100)?;
        if logic(cpu, cpu.edi, 32) != 0 {
            cpu.edi = word(mem, cpu.esi, 0x104)?;
            cpu.edi = add(cpu, cpu.edi, cpu.ecx);
            put(mem, cpu.esp, 0x1c, cpu.edi)?;
            if cpu.edi != 0 {
                cpu.esi = word(mem, cpu.esp, 0x10)?;
                let count = byte(mem, cpu.eax, cpu.esi)?;
                cmp(cpu, count, 0, 8);
                if count as u8 as i8 > 0 {
                    return grenade_from(cpu, mem);
                }
            }
        }
        if !next_grenade_type(cpu, mem)? {
            return grenades_leave(cpu, mem);
        }
    }
}

fn next_grenade_type(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    cpu.edi = word(mem, cpu.esp, 0x10)?;
    cpu.edi = step(cpu, cpu.edi, false, 32);
    cpu.ecx = add(cpu, cpu.ecx, 0x2c);
    cpu.edx = step(cpu, cpu.edx, false, 32);
    cmp(cpu, cpu.ecx, 0x58, 32);
    put(mem, cpu.esp, 0x10, cpu.edi)?;
    put(mem, cpu.esp, 0x14, cpu.ecx)?;
    put(mem, cpu.esp, 0x18, cpu.edx)?;
    Ok((cpu.ecx as i32) < 0x58)
}

/// Throws one grenade of the type, unless prediction only counts it.
fn grenade_from(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    loop {
        cpu.edx = mem.u32(GAME_OPTIONS)?;
        let mode = byte(mem, cpu.edx, 0xc)?;
        cmp(cpu, mode, 4, 8);
        if mode != 4 {
            cpu.eax = word(mem, cpu.edi, 0x20)?;
            push_all(cpu, mem, &[0, cpu.ebp, cpu.eax])?;
            cpu.esi = at(cpu.esp, 0x30);
            return mem.call(cpu, PLACEMENT, 0x0cebe0);
        }
        if !count_grenade(cpu, mem)? {
            return after_grenade_type(cpu, mem);
        }
    }
}

fn count_grenade(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    cpu.edx = word(mem, cpu.esp, 0x18)?;
    cpu.ecx = low8(cpu.ecx, mem.u8(cpu.edx)?.into());
    cpu.ecx = low8(cpu.ecx, step(cpu, cpu.ecx & 0xff, true, 8));
    cpu.eax = low8(cpu.eax, cpu.ecx);
    let left = logic(cpu, cpu.eax & 0xff, 8) as u8 as i8;
    mem.set_u8(cpu.edx, cpu.ecx as u8)?;
    Ok(left > 0)
}

fn after_grenade_type(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.ecx = word(mem, cpu.esp, 0x14)?;
    cpu.eax = word(mem, cpu.esp, 0x20)?;
    if next_grenade_type(cpu, mem)? {
        grenades_from(cpu, mem)
    } else {
        grenades_leave(cpu, mem)
    }
}

fn grenades_leave(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    release(cpu, 0xd8);
    mem.ret(cpu, 4)
}

fn next_grenade(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    if count_grenade(cpu, mem)? {
        grenade_from(cpu, mem)
    } else {
        after_grenade_type(cpu, mem)
    }
}

fn grenades_resume(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x0cebe0 => {
            cpu.ecx = cpu.esi;
            push(cpu, mem, cpu.ecx)?;
            mem.call(cpu, NEW_OBJECT, 0x0cebe8)
        }
        0x0cebe8 => {
            cpu.esi = cpu.eax;
            if equals(cpu, cpu.esi, NONE) {
                return next_grenade(cpu, mem);
            }
            push(cpu, mem, cpu.ebp)?;
            mem.call(cpu, ITEM_DETACH, 0x0cebf9)
        }
        0x0cebf9 => {
            cpu.eax = cpu.esi;
            mem.call(cpu, ITEM_RESET, 0x0cec00)
        }
        0x0cec00 => {
            cpu.edx = mem.u32(OBJECTS)?;
            cpu.ecx = word(mem, cpu.edx, 0x44)?;
            cpu.eax = cpu.esi;
            cpu.eax = slot(cpu, cpu.eax);
            cpu.edx = body(mem, cpu.ecx, cpu.eax)?;
            cpu.eax = mem.u32(cpu.edx)?;
            cpu.edx = mem.u32(TAGS)?;
            cpu.ecx = word(mem, cpu.ecx, at(cpu.ebx, 8))?;
            cpu.eax = definition(cpu, mem, cpu.edx, cpu.eax)?;
            cpu.edx = low8(cpu.edx, byte(mem, cpu.ecx, 0x136)?);
            cpu.edi = logic(cpu, 0, 32);
            if logic(cpu, cpu.edx & 1, 8) != 0 {
                cpu.edi = 1;
            }
            let thrown = word(mem, cpu.eax, 0x38)?;
            if equals(cpu, thrown, NONE) {
                cpu.edi = 1;
            }
            cpu.eax = cpu.esi;
            mem.call(cpu, ITEM_RELEASE, 0x0cec53)
        }
        0x0cec53 => {
            push(cpu, mem, NONE)?;
            cpu.eax = cpu.esi;
            mem.call(cpu, ITEM_DETACH, 0x0cec5c)
        }
        0x0cec5c => {
            if equals(cpu, cpu.edi, 1) {
                push(cpu, mem, cpu.esi)?;
                return mem.call(cpu, DELETE_OBJECT, 0x0cec67);
            }
            cpu.eax = logic(cpu, 0, 32);
            cpu.edi = sub(cpu, cpu.edi, 2);
            if cpu.edi == 0 {
                cpu.eax = 0x0a00_05ad;
            } else {
                cpu.edi = step(cpu, cpu.edi, true, 32);
                if cpu.edi == 0 {
                    cpu.eax = 0x0900_0536;
                }
            }
            push(cpu, mem, 0x3f80_0000)?;
            push(cpu, mem, cpu.esi)?;
            cpu.ecx = cpu.ebp;
            mem.call(cpu, TOSS_ITEM, 0x0cec8c)
        }
        _ => {
            cpu.edi = word(mem, cpu.esp, 0x1c)?;
            next_grenade(cpu, mem)
        }
    }
}

fn handle_deleted_object(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    push(cpu, mem, cpu.ecx)?;
    cpu.eax = word(mem, cpu.esp, 8)?;
    cpu.ecx = word(mem, cpu.esp, 0xc)?;
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = mem.u32(OBJECTS)?;
    let slot = slot(cpu, cpu.eax);
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = slot;
    cpu.eax = word(mem, cpu.ebx, 0x44)?;
    cpu.edi = shift(cpu, cpu.edi, 2, true, 32);
    cpu.esi = word(mem, cpu.eax, at(cpu.edi, 8))?;
    cpu.eax = word(mem, cpu.esi, 0x248)?;
    cpu.edx = logic(cpu, NONE, 32);
    if equals(cpu, cpu.eax, cpu.ecx) {
        put(mem, cpu.esi, 0x248, cpu.edx)?;
    }
    let gunner = word(mem, cpu.esi, 0x24c)?;
    if equals(cpu, gunner, cpu.ecx) {
        put(mem, cpu.esi, 0x24c, cpu.edx)?;
    }
    cpu.eax = at(cpu.esi, 0x218);
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = logic(cpu, 0, 32);
    put(mem, cpu.esp, 0x10, cpu.eax)?;
    deleted_from(cpu, mem)
}

/// The loop head over the four inventory slots.
fn deleted_from(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    loop {
        cpu.eax = word(mem, cpu.esp, 0x10)?;
        let held = mem.u32(cpu.eax)?;
        if equals(cpu, held, cpu.ecx) {
            cpu.ecx = sx8(byte(mem, cpu.esi, 0x212)?);
            if equals(cpu, cpu.ebp, cpu.ecx) {
                put8(mem, cpu.esi, 0x212, 0xff)?;
            }
            cpu.eax = sx8(byte(mem, cpu.esi, 0x213)?);
            if equals(cpu, cpu.ebp, cpu.eax) {
                put8(mem, cpu.esi, 0x213, 0xff)?;
            }
            cpu.ecx = word(mem, cpu.ebx, 0x44)?;
            cpu.ecx = word(mem, cpu.ecx, at(cpu.edi, 8))?;
            cpu.eax = sx16(cpu.ebp);
            put(mem, cpu.ecx, at(cpu.eax.wrapping_mul(4), 0x218), cpu.edx)?;
            cpu.edx = word(mem, cpu.ebx, 0x44)?;
            cpu.ecx = word(mem, cpu.edx, at(cpu.edi, 8))?;
            cpu.edx = word(mem, cpu.ecx, 0xd4)?;
            if !equals(cpu, cpu.edx, NONE) {
                cpu.ecx = at(cpu.eax, 0x12);
                cpu.ebx = 1 << (cpu.ecx & 31);
                cpu.ecx = at(cpu.eax, 0xe);
                cpu.eax = 1 << (cpu.ecx & 31);
                cpu.ebx = logic(cpu, cpu.ebx | cpu.eax, 32);
                push(cpu, mem, cpu.ebx)?;
                push(cpu, mem, cpu.edx)?;
                return mem.call(cpu, WAKE, 0x0cedee);
            }
            cpu.eax = word(mem, cpu.esp, 0x18)?;
            return mem.call(cpu, WEAPON_GONE, 0x0cedfd);
        }
        if !next_slot(cpu, mem)? {
            return deleted_after(cpu, mem);
        }
    }
}

fn next_slot(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    cpu.eax = word(mem, cpu.esp, 0x10)?;
    cpu.ebp = step(cpu, cpu.ebp, false, 32);
    cpu.eax = add(cpu, cpu.eax, 4);
    cmp(cpu, cpu.ebp, 4, 32);
    put(mem, cpu.esp, 0x10, cpu.eax)?;
    Ok((cpu.ebp as i32) < 4)
}

fn deleted_after(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let primary = byte(mem, cpu.esi, 0x212)?;
    cmp(cpu, primary, 0xff, 8);
    cpu.ebp = pop(cpu, mem)?;
    if primary != 0xff {
        return deleted_rest(cpu, mem);
    }
    cpu.ecx = word(mem, cpu.esp, 0x14)?;
    push_all(cpu, mem, &[0, cpu.edx, cpu.edx, cpu.ecx])?;
    mem.call(cpu, EQUIP_SLOT, 0x0cee31)
}

fn deleted_resume(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x0cedee => {
            cpu.ebx = mem.u32(OBJECTS)?;
            cpu.eax = word(mem, cpu.esp, 0x18)?;
            mem.call(cpu, WEAPON_GONE, 0x0cedfd)
        }
        0x0cedfd => {
            cpu.ecx = word(mem, cpu.esp, 0x1c)?;
            cpu.edx = logic(cpu, NONE, 32);
            if next_slot(cpu, mem)? {
                deleted_from(cpu, mem)
            } else {
                deleted_after(cpu, mem)
            }
        }
        _ => {
            cpu.ebx = mem.u32(OBJECTS)?;
            cpu.ecx = word(mem, cpu.esp, 0x18)?;
            put8(mem, cpu.esi, 0x216, cpu.eax)?;
            cpu.edx = logic(cpu, NONE, 32);
            deleted_rest(cpu, mem)
        }
    }
}

fn deleted_rest(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let equipment = word(mem, cpu.esi, 0x238)?;
    if equals(cpu, equipment, cpu.ecx) {
        put(mem, cpu.esi, 0x238, cpu.edx)?;
    }
    let seat = word(mem, cpu.esi, 0x2a0)?;
    if equals(cpu, seat, cpu.ecx) {
        put(mem, cpu.esi, 0x2a0, cpu.edx)?;
        put16(mem, cpu.esi, 0x2a4, cpu.edx)?;
    }
    cpu.eax = word(mem, cpu.ebx, 0x44)?;
    cpu.edi = word(mem, cpu.eax, at(cpu.edi, 8))?;
    cpu.eax = sx16(half(mem, cpu.edi, 0x346)?);
    cpu.esi = word(mem, at(cpu.eax, cpu.edi), 0x10)?;
    cpu.eax = add(cpu, cpu.eax, cpu.edi);
    if equals(cpu, cpu.esi, cpu.ecx) {
        put(mem, cpu.eax, 0x10, cpu.edx)?;
        put16(mem, cpu.eax, 0x14, cpu.edx)?;
    }
    cpu.esi = word(mem, cpu.eax, 0x18)?;
    cpu.edi = pop(cpu, mem)?;
    let last = equals(cpu, cpu.esi, cpu.ecx);
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    if last {
        put(mem, cpu.eax, 0x18, cpu.edx)?;
    }
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

fn melee_sound(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.eax = word(mem, cpu.esp, 4)?;
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = word(mem, cpu.esp, 0x10)?;
    push(cpu, mem, cpu.esi)?;
    let index = logic(cpu, cpu.eax & 0xffff, 32);
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(OBJECTS)?;
    cpu.ecx = word(mem, cpu.edi, 0x44)?;
    cpu.eax = index * 3;
    cpu.eax = body(mem, cpu.ecx, cpu.eax)?;
    cpu.ecx = low16(cpu.ecx, sx8(byte(mem, cpu.eax, 0x212)?));
    cmp(cpu, cpu.ecx & 0xffff, 0xffff, 16);
    if cpu.ecx & 0xffff != 0xffff {
        cpu.edx = sx16(cpu.ecx);
        cpu.esi = word(mem, cpu.eax, at(cpu.edx.wrapping_mul(4), 0x218))?;
        if !equals(cpu, cpu.esi, NONE) {
            cpu.ecx = cpu.esi;
            return mem.call(cpu, HAS_MELEE, 0x0cef29);
        }
    }
    material_sound(cpu, mem)
}

/// Without a weapon that has one, the melee sound is the material's.
fn material_sound(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.eax = word(mem, cpu.esp, 0x1c)?;
    cpu.ecx = logic(cpu, 0, 32);
    cmp(cpu, cpu.eax & 0xffff, 0xffff, 16);
    if cpu.eax & 0xffff != 0xffff && logic(cpu, cpu.eax & 0xffff, 16) as u16 as i16 >= 0 {
        cpu.edx = mem.u32(GAME_GLOBALS)?;
        cpu.esi = word(mem, cpu.edx, 0x150)?;
        cpu.eax = sx16(cpu.eax);
        cmp(cpu, cpu.eax, cpu.esi, 32);
        if (cpu.eax as i32) < cpu.esi as i32 {
            cpu.ecx = word(mem, cpu.edx, 0x154)?;
            cpu.eax = imul(cpu, cpu.eax, 0xb4);
            cpu.eax = add(cpu, cpu.eax, cpu.ecx);
            cpu.ecx = cpu.eax;
        }
    }
    cpu.ebx = word(mem, cpu.ecx, 0x64)?;
    if !equals(cpu, cpu.ebx, NONE) {
        cpu.edx = word(mem, cpu.esp, 0x14)?;
        cpu.eax = mem.u32(SOUND_EAX)?;
        cpu.ecx = mem.u32(SOUND_ECX)?;
        push_all(cpu, mem, &[0x3f80_0000, NONE, cpu.edx])?;
        return mem.call(cpu, PLAY_SOUND, 0x0ceff9);
    }
    unit_sound(cpu, mem)
}

fn unit_sound(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    if !equals(cpu, cpu.ebp, NONE) {
        cpu.eax = mem.u32(TAGS)?;
        let record = definition(cpu, mem, cpu.eax, cpu.ebp)?;
        cpu.ebp = (cpu.ebp & 0xffff) << 4;
        cpu.eax = record;
        cpu.ebx = word(mem, cpu.eax, 0xac)?;
        if !equals(cpu, cpu.ebx, NONE) {
            cpu.ecx = word(mem, cpu.esp, 0x14)?;
            cpu.eax = mem.u32(SOUND_EAX)?;
            push_all(cpu, mem, &[0x3f80_0000, NONE, cpu.ecx])?;
            cpu.ecx = mem.u32(SOUND_ECX)?;
            return mem.call(cpu, PLAY_SOUND, 0x0cf037);
        }
    }
    melee_leave(cpu, mem)
}

fn melee_leave(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0x14)
}

fn melee_resume(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x0cef29 => {
            if logic(cpu, cpu.eax & 0xff, 8) == 0 {
                return material_sound(cpu, mem);
            }
            cpu.edi = word(mem, cpu.edi, 0x44)?;
            cpu.eax = cpu.esi;
            cpu.eax = slot(cpu, cpu.eax);
            cpu.ecx = body(mem, cpu.edi, cpu.eax)?;
            cpu.edx = mem.u32(cpu.ecx)?;
            cpu.eax = mem.u32(TAGS)?;
            cpu.eax = definition(cpu, mem, cpu.eax, cpu.edx)?;
            cpu.edx &= 0xffff;
            cpu.edx <<= 4;
            cpu.ebx = word(mem, cpu.eax, 0x58)?;
            if equals(cpu, cpu.ebx, NONE) {
                return melee_leave(cpu, mem);
            }
            cpu.ecx = cpu.esi;
            mem.call(cpu, OBJECT_OF_PARENT, 0x0cef65)
        }
        0x0cef65 => {
            cpu.eax = logic(cpu, cpu.eax & 0xffff, 32);
            cpu.ecx = cpu.eax * 3;
            cpu.eax = body(mem, cpu.edi, cpu.ecx)?;
            cpu.ecx = word(mem, cpu.esp, 0x14)?;
            push(cpu, mem, 0x3f80_0000)?;
            cpu.edx = at(cpu.eax, 0x28);
            push(cpu, mem, cpu.edx)?;
            cpu.eax = add(cpu, cpu.eax, 0x70);
            push(cpu, mem, cpu.eax)?;
            cpu.eax = word(mem, cpu.esp, 0x28)?;
            push(cpu, mem, cpu.eax)?;
            cpu.eax = word(mem, cpu.esp, 0x30)?;
            push_all(cpu, mem, &[0, 0xf, cpu.ecx])?;
            cpu.ecx = word(mem, cpu.esp, 0x40)?;
            push(cpu, mem, cpu.ebx)?;
            mem.call(cpu, PLAY_MELEE, 0x0cef9a)
        }
        0x0ceff9 => unit_sound(cpu, mem),
        _ => melee_leave(cpu, mem),
    }
}

/// Weapon slot `esi` of unit `ebx` becomes `+8` (a definition) with age
/// `+c`, unless it already is.
fn set_weapon_type(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    reserve(cpu, 0xe8);
    cpu.eax = mem.u32(OBJECTS)?;
    cpu.ecx = word(mem, cpu.eax, 0x44)?;
    push(cpu, mem, cpu.ebp)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = word(mem, cpu.esp, 0xf4)?;
    cpu.eax = cpu.ebx;
    let index = logic(cpu, cpu.eax & 0xffff, 32);
    cpu.eax = index;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = shift(cpu, index * 3, 2, true, 32);
    cpu.ebp = word(mem, cpu.edi, at(cpu.ecx, 8))?;
    cpu.esi = word(mem, cpu.ebp, at(cpu.esi.wrapping_mul(4), 0x218))?;
    cpu.eax = logic(cpu, NONE, 32);
    cpu.edx = logic(cpu, NONE, 32);
    cmp(cpu, cpu.esi, NONE, 32);
    put(mem, cpu.esp, 0x0c, 0)?;
    if cpu.esi != NONE {
        cpu.eax = cpu.esi;
        cpu.edx = slot(cpu, cpu.eax);
        cpu.eax &= 0xffff;
        cpu.ecx = body(mem, cpu.ecx, cpu.edx)?;
        cpu.eax = mem.u32(cpu.ecx)?;
        cpu.edx = low16(cpu.edx, half(mem, cpu.ecx, 0x17e)?);
    }
    let first = word(mem, cpu.ebp, 0x218)?;
    if !equals(cpu, first, NONE) {
        put(mem, cpu.esp, 0x0c, 1)?;
    }
    for offset in [0x21c, 0x220, 0x224] {
        let held = word(mem, cpu.ebp, offset)?;
        if !equals(cpu, held, NONE) {
            let count = word(mem, cpu.esp, 0x0c)?;
            let count = step(cpu, count, false, 32);
            put(mem, cpu.esp, 0x0c, count)?;
        }
    }
    cpu.ecx = word(mem, cpu.esp, 0xfc)?;
    if equals(cpu, cpu.eax, cpu.ecx) {
        let age = half(mem, cpu.esp, 0x100)?;
        cmp(cpu, cpu.edx & 0xffff, age, 16);
        if cpu.edx & 0xffff == age {
            return weapon_type_leave(cpu, mem);
        }
    }
    if !equals(cpu, cpu.esi, NONE) {
        push(cpu, mem, 0)?;
        cpu.edx = cpu.esi;
        cpu.eax = cpu.ebx;
        return mem.call(cpu, FORCE_DROP, 0x0d0a7b);
    }
    create_weapon(cpu, mem)
}

fn create_weapon(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    if equals(cpu, cpu.ecx, NONE) {
        return weapon_type_record(cpu, mem);
    }
    push_all(cpu, mem, &[0, cpu.ebx, cpu.ecx])?;
    cpu.esi = at(cpu.esp, 0x3c);
    mem.call(cpu, PLACEMENT, 0x0d0a97)
}

/// Remembers the request at `+210`, and announces a weapon the unit now
/// holds in a slot it was waiting on.
fn weapon_type_record(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.ecx = mem.u32(OBJECTS)?;
    cpu.edx = word(mem, cpu.ecx, 0x44)?;
    cpu.eax = word(mem, cpu.esp, 0x104)?;
    cpu.ecx = mem.u32(cpu.eax)?;
    cpu.edi = word(mem, cpu.edx, at(cpu.edi, 8))?;
    cpu.eax = word(mem, cpu.esp, 0x0c)?;
    let had = logic(cpu, cpu.eax, 32) != 0;
    cpu.edx = low16(cpu.edx, cpu.ecx);
    put(mem, cpu.edi, 0x214, cpu.ecx)?;
    put16(mem, cpu.edi, 0x210, cpu.edx)?;
    if had || equals(cpu, cpu.esi, NONE) {
        return weapon_type_leave(cpu, mem);
    }
    cpu.eax = sx8(byte(mem, cpu.ebp, 0x216)?);
    let wanted = word(mem, cpu.esp, 0xf8)?;
    if !equals(cpu, cpu.eax, wanted) {
        return weapon_type_leave(cpu, mem);
    }
    cpu.ecx = logic(cpu, 0, 32);
    zero_words(mem, cpu.esp, 0x10, 7)?;
    cpu.edi = at(cpu.esp, 0x10);
    cpu.eax = cpu.ebx;
    put(mem, cpu.esp, 0x2c, cpu.ecx)?;
    put(mem, cpu.esp, 0x10, 8)?;
    put8(mem, cpu.esp, 0x14, 1)?;
    put8(mem, cpu.esp, 0x15, 1)?;
    mem.call(cpu, START_ACTION, 0x0d0b5e)
}

fn weapon_type_leave(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    release(cpu, 0xe8);
    mem.ret(cpu, 0x10)
}

fn weapon_type_resume(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x0d0a7b => {
            cpu.ecx = word(mem, cpu.esp, 0xfc)?;
            cpu.esi = logic(cpu, NONE, 32);
            create_weapon(cpu, mem)
        }
        0x0d0a97 => {
            cpu.eax = cpu.esi;
            push(cpu, mem, cpu.eax)?;
            mem.call(cpu, NEW_OBJECT, 0x0d0a9f)
        }
        0x0d0a9f => {
            cpu.esi = cpu.eax;
            if equals(cpu, cpu.esi, NONE) {
                return weapon_type_record(cpu, mem);
            }
            cpu.eax = word(mem, cpu.esp, 0x100)?;
            cmp(cpu, cpu.eax & 0xffff, 0xffff, 16);
            if cpu.eax & 0xffff != 0xffff {
                push(cpu, mem, cpu.eax)?;
                push(cpu, mem, cpu.esi)?;
                return mem.call(cpu, SET_AGE, 0x0d0aba);
            }
            weapon_type_resume(cpu, mem, 0x0d0aba)
        }
        0x0d0aba => {
            cpu.edx = word(mem, cpu.esp, 0xf8)?;
            push(cpu, mem, cpu.ebx)?;
            cpu.eax = logic(cpu, NONE, 32);
            cpu.ecx = cpu.esi;
            mem.call(cpu, UNREADY_WEAPON, 0x0d0acc)
        }
        0x0d0acc => {
            cpu.eax = word(mem, cpu.ebp, 0x13c)?;
            if !equals(cpu, cpu.eax, NONE) {
                return mem.call(cpu, WEAPON_CHANGED, 0x0d0adc);
            }
            weapon_type_record(cpu, mem)
        }
        0x0d0adc => weapon_type_record(cpu, mem),
        _ => weapon_type_leave(cpu, mem),
    }
}

/// Plays `+8` of graph `edi` on unit `+4`, over the unit's own channels.
fn set_custom_animation(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    push(cpu, mem, cpu.ecx)?;
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = word(mem, cpu.esp, 0xc)?;
    push_all(cpu, mem, &[cpu.ebp, cpu.esi, cpu.edi])?;
    cpu.edi = cpu.eax;
    cpu.eax = cpu.ebx;
    cpu.esi = slot(cpu, cpu.eax);
    cpu.eax = mem.u32(OBJECTS)?;
    cpu.edx = word(mem, cpu.eax, 0x44)?;
    cpu.esi = shift(cpu, cpu.esi, 2, true, 32);
    cpu.eax = word(mem, cpu.edx, at(cpu.esi, 8))?;
    cpu.ebp = logic(cpu, NONE, 32);
    cpu.ecx = low8(cpu.ecx, logic(cpu, 0, 8));
    let animated = half(mem, cpu.eax, 0x12a)?;
    cmp(cpu, animated, cpu.ebp, 16);
    if animated != 0xffff {
        cpu.eax = mem.u32(TAGS)?;
        cpu.edx = cpu.edi;
        cpu.edx = logic(cpu, cpu.edx & 0xffff, 32);
        cpu.edx = shift(cpu, cpu.edx, 4, true, 32);
        cpu.edx = word(mem, cpu.edx, at(cpu.eax, 8))?;
        if logic(cpu, cpu.edx, 32) != 0 {
            cpu.ecx = word(mem, cpu.esp, 0x1c)?;
            push(cpu, mem, cpu.ecx)?;
            cpu.eax = at(cpu.esp, 0x14);
            push(cpu, mem, cpu.eax)?;
            return mem.call(cpu, RESOLVE_NAME, 0x110241);
        }
    }
    custom_leave(cpu, mem, cpu.ecx & 0xff)
}

/// Restores and answers `al`.
fn custom_leave(cpu: &mut CpuAbi, mem: &mut Guest, al: u32) -> Exit {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.eax = low8(cpu.eax, al);
    cpu.ebx = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 0x10)
}

fn custom_refused(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.eax = low8(cpu.eax, logic(cpu, 0, 8));
    cpu.ebx = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 0x10)
}

fn custom_resume(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x110241 => {
            let found = half(mem, cpu.esp, 0x12)?;
            cmp(cpu, found, cpu.ebp, 16);
            if found == cpu.ebp & 0xffff {
                return custom_refused(cpu, mem);
            }
            cpu.ecx = mem.u32(OBJECTS)?;
            cpu.edx = word(mem, cpu.ecx, 0x44)?;
            cpu.eax = word(mem, cpu.edx, at(cpu.esi, 8))?;
            cpu.ecx = mem.u32(cpu.eax)?;
            cpu.ebp = sx16(half(mem, cpu.eax, 0x33e)?);
            cpu.esi = sx16(half(mem, cpu.eax, 0x12a)?);
            cpu.edx = mem.u32(TAGS)?;
            cpu.ecx = definition(cpu, mem, cpu.edx, cpu.ecx)?;
            cpu.ebp = add(cpu, cpu.ebp, cpu.eax);
            cpu.esi = add(cpu, cpu.esi, cpu.eax);
            push(cpu, mem, 0x0700_0101)?;
            cpu.eax = cpu.ebx;
            put(mem, cpu.esp, 0x14, cpu.ecx)?;
            mem.call(cpu, BEGIN_CUSTOM, 0x110290)
        }
        0x110290 => {
            let graph = word(mem, cpu.esi, 0x68)?;
            if equals(cpu, graph, cpu.edi) {
                return custom_play(cpu, mem);
            }
            cpu.edx = word(mem, cpu.esp, 0x10)?;
            cpu.edx = word(mem, cpu.edx, 0x38)?;
            push(cpu, mem, 1)?;
            mem.call(cpu, HAS_ANIMATION, 0x1102a3)
        }
        0x1102a3 => {
            if logic(cpu, cpu.eax & 0xff, 8) == 0 {
                return custom_refused(cpu, mem);
            }
            custom_play(cpu, mem)
        }
        0x1102cf => {
            push(cpu, mem, cpu.ebx)?;
            mem.call(cpu, STOP_WEAPON, 0x1102d5)
        }
        0x1102d5 => {
            cpu.eax = low8(cpu.eax, byte(mem, cpu.esp, 0x20)?);
            cpu.edx = word(mem, cpu.esi, 0x68)?;
            cpu.ebx = word(mem, cpu.esp, 0x1c)?;
            cpu.ecx = logic(cpu, 0, 32);
            let interpolate = logic(cpu, cpu.eax & 0xff, 8) != 0;
            cpu.eax = mem.u32(TAGS)?;
            cpu.ecx = low8(cpu.ecx, u32::from(interpolate));
            cpu.edx = definition(cpu, mem, cpu.eax, cpu.edx)?;
            push(cpu, mem, cpu.ebx)?;
            cpu.ecx = cpu.ecx.wrapping_mul(2).wrapping_add(0x4001);
            cpu.edi = cpu.ecx;
            mem.call(cpu, GRAPH_ENTRY, 0x110308)
        }
        0x110308 => {
            cpu.ecx = low8(cpu.ecx, byte(mem, cpu.eax, 0x10)?);
            if logic(cpu, cpu.ecx & 0xff, 8) != 0 {
                cpu.eax = at(cpu.ebp, 0x9c);
                return mem.call(cpu, CHANNEL_GRAPH, 0x11031a);
            }
            push(cpu, mem, cpu.edi)?;
            push(cpu, mem, cpu.ebx)?;
            mem.call(cpu, PLAY_BASE, 0x110341)
        }
        0x11031a => {
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.eax)?;
            cpu.ebx = cpu.edi;
            cpu.eax = cpu.esi;
            mem.call(cpu, PLAY_OVERLAY, 0x110325)
        }
        0x110325 => {
            cpu.ebx = low8(cpu.ebx, cpu.eax);
            cpu.eax = word(mem, cpu.esp, 0x18)?;
            mem.call(cpu, SYNC_CHANNELS, 0x110330)
        }
        0x110341 => {
            cpu.ebx = low8(cpu.ebx, cpu.eax);
            if logic(cpu, cpu.ebx & 0xff, 8) != 0 {
                cpu.eax = low8(cpu.eax, byte(mem, cpu.esp, 0x24)?);
                if logic(cpu, cpu.eax & 0xff, 8) == 0 {
                    cpu.eax = word(mem, cpu.esp, 0x18)?;
                    let looped = byte(mem, cpu.ebp, 1)? | 1;
                    put8(mem, cpu.ebp, 1, logic(cpu, looped, 8))?;
                    return mem.call(cpu, SYNC_CHANNELS, 0x11035c);
                }
                let looped = byte(mem, cpu.ebp, 1)? & 0xfe;
                put8(mem, cpu.ebp, 1, logic(cpu, looped, 8))?;
            }
            cpu.eax = word(mem, cpu.esp, 0x18)?;
            mem.call(cpu, SYNC_CHANNELS, 0x110373)
        }
        _ => custom_leave(cpu, mem, cpu.ebx),
    }
}

/// Resolves the name again for a graph that plays it, into the name's slot.
fn custom_play(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.eax = word(mem, cpu.esp, 0x1c)?;
    cpu.edx = word(mem, cpu.esi, 0x68)?;
    let index = logic(cpu, cpu.edx & 0xffff, 32);
    push(cpu, mem, cpu.eax)?;
    cpu.eax = mem.u32(TAGS)?;
    cpu.ecx = at(cpu.esp, 0x20);
    cpu.edx = shift(cpu, index, 4, true, 32);
    cpu.edx = word(mem, cpu.edx, at(cpu.eax, 8))?;
    push(cpu, mem, cpu.ecx)?;
    mem.call(cpu, RESOLVE_NAME, 0x1102cf)
}

fn allows_vehicle_ik(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.ecx = mem.u32(OBJECTS)?;
    cpu.edx = word(mem, cpu.ecx, 0x44)?;
    cpu.eax = cpu.edi;
    cpu.eax = slot(cpu, cpu.eax);
    push(cpu, mem, cpu.esi)?;
    cpu.esi = body(mem, cpu.edx, cpu.eax)?;
    cpu.edx = word(mem, cpu.esi, 0x14)?;
    cpu.ecx = logic(cpu, NONE, 32);
    cpu.eax = low8(cpu.eax, logic(cpu, 0, 8));
    if !equals(cpu, cpu.edx, cpu.ecx) {
        let seat = half(mem, cpu.esi, 0x1fc)?;
        cmp(cpu, seat, cpu.ecx, 16);
        if seat != 0xffff {
            push(cpu, mem, cpu.ebx)?;
            cpu.ecx = cpu.edi;
            cpu.ebx = low8(cpu.ebx, 1);
            return mem.call(cpu, SEAT_IS_CLOSED, 0x1114cf);
        }
    }
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// Whether seat state `eax` forbids leaning on the vehicle, comparing as
/// retail's decision tree does.
fn vehicle_state_forbids(cpu: &mut CpuAbi) -> bool {
    let eax = cpu.eax;
    let signed = eax as i32;
    let is = |cpu: &mut CpuAbi, v: u32| equals(cpu, eax, v);
    let any = |cpu: &mut CpuAbi, values: &[u32]| values.iter().any(|&v| is(cpu, v));
    cmp(cpu, eax, 0x0a00_0767, 32);
    if signed > 0x0a00_0767 {
        cmp(cpu, eax, 0x0e00_002a, 32);
        if signed > 0x0e00_002a {
            return any(cpu, &[0x0e00_003b, 0x0e00_00c3, 0x0f00_003a]);
        }
        if eax == 0x0e00_002a {
            return true;
        }
        for v in [0x0c00_0043, 0x00ff_ffe8, 0x17] {
            cpu.eax = sub(cpu, cpu.eax, v);
            if cpu.eax == 0 {
                return true;
            }
        }
        return false;
    }
    if eax == 0x0a00_0767 {
        return true;
    }
    cmp(cpu, eax, 0x0600_008c, 32);
    if signed > 0x0600_008c {
        return any(cpu, &[0x0700_076e, 0x0800_00c4, 0x0800_076f]);
    }
    if eax == 0x0600_008c {
        return true;
    }
    cmp(cpu, eax, 0x0500_00c3, 32);
    if signed > 0x0500_00c3 {
        cmp(cpu, eax, 0x0500_0768, 32);
        if signed < 0x0500_0768 {
            return false;
        }
        cmp(cpu, eax, 0x0500_076b, 32);
        return signed <= 0x0500_076b;
    }
    if eax == 0x0500_00c3 || is(cpu, 0x0400_004a) {
        return true;
    }
    cmp(cpu, eax, 0x0400_076b, 32);
    if signed <= 0x0400_076b {
        return false;
    }
    cmp(cpu, eax, 0x0400_076d, 32);
    signed <= 0x0400_076d
}

fn vehicle_ik_resume(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    if pc == 0x1114cf {
        let mut forbidden = logic(cpu, cpu.eax & 0xff, 8) != 0;
        if !forbidden {
            cpu.eax = sx16(half(mem, cpu.esi, 0x12a)?);
            cpu.eax = word(mem, at(cpu.eax, cpu.esi), 0x7c)?;
            forbidden = vehicle_state_forbids(cpu);
        }
        if forbidden {
            cpu.ebx = low8(cpu.ebx, logic(cpu, 0, 8));
        }
        push(cpu, mem, 2)?;
        cpu.eax = cpu.edi;
        return mem.call(cpu, IK_IS_ENABLED, 0x11157d);
    }
    if logic(cpu, cpu.eax & 0xff, 8) != 0 {
        cpu.eax = low8(cpu.eax, cpu.ebx);
    }
    cpu.ebx = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// Whether channel state `eax` keeps the weapon hand on the weapon, comparing
/// as retail's decision tree does.
fn channel_state_allows(cpu: &mut CpuAbi, mem: &Guest) -> Result<bool, GuestFault> {
    let eax = cpu.eax;
    let signed = eax as i32;
    let is = |cpu: &mut CpuAbi, v: u32| equals(cpu, eax, v);
    let over = |cpu: &mut CpuAbi, v: u32| {
        cmp(cpu, eax, v, 32);
        signed > v as i32
    };
    // `sub eax` steps, each a `je` to the accepting case.
    let steps = |cpu: &mut CpuAbi, values: &[u32]| {
        values.iter().any(|&v| {
            cpu.eax = sub(cpu, cpu.eax, v);
            cpu.eax == 0
        })
    };
    Ok(if over(cpu, 0x0c00_0075) {
        if over(cpu, 0x0e00_067d) {
            if over(cpu, 0x1300_05bc) {
                is(cpu, 0x1400_05b3)
            } else {
                eax == 0x1300_05bc || steps(cpu, &[0x1100_0074, 2])
            }
        } else if eax == 0x0e00_067d {
            true
        } else if over(cpu, 0x0c00_06cd) {
            is(cpu, 0x0e00_0038) || (over(cpu, 0x0e00_0606) && !over(cpu, 0x0e00_060a))
        } else {
            eax == 0x0c00_06cd || is(cpu, 0x0c00_0077) || is(cpu, 0x0c00_06b3)
        }
    } else if eax == 0x0c00_0075 {
        true
    } else if over(cpu, 0x0a00_0040) {
        if over(cpu, 0x0b00_05b2) {
            is(cpu, 0x0c00_0073)
        } else {
            eax == 0x0b00_05b2 || steps(cpu, &[0x0a00_05b9, 2])
        }
    } else if eax == 0x0a00_0040 {
        true
    } else if over(cpu, 0x0600_0007) {
        cpu.eax = sub(cpu, cpu.eax, 0x0900_0004);
        cmp(cpu, cpu.eax, 5, 32);
        if cpu.eax > 5 {
            false
        } else {
            cpu.edx = byte(mem, cpu.eax, IK_CASE_OF)?;
            word(mem, cpu.edx.wrapping_mul(4), IK_CASES)? != IK_REFUSED
        }
    } else {
        cmp(cpu, eax, 0x0600_0006, 32);
        signed >= 0x0600_0006 || is(cpu, NONE) || is(cpu, 0x0500_000a)
    })
}

fn allows_weapon_ik(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.ecx = mem.u32(OBJECTS)?;
    cpu.edx = word(mem, cpu.ecx, 0x44)?;
    cpu.eax = cpu.edi;
    cpu.eax = slot(cpu, cpu.eax);
    cpu.eax = body(mem, cpu.edx, cpu.eax)?;
    cpu.ecx = sx16(half(mem, cpu.eax, 0x33e)?);
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = sx16(half(mem, cpu.eax, 0x12a)?);
    cpu.esi = add(cpu, cpu.esi, cpu.eax);
    cpu.eax = word(mem, at(cpu.ecx, cpu.eax), 0xa4)?;
    cpu.ebx = low8(cpu.ebx, 1);
    if !channel_state_allows(cpu, mem)? {
        cpu.ebx = low8(cpu.ebx, logic(cpu, 0, 8));
    }
    cpu.ecx = cpu.edi;
    mem.call(cpu, SEAT_IS_CLOSED, 0x1113f1)
}

/// Whether seat state `eax` takes the weapon hand off.
fn seat_state_forbids(cpu: &mut CpuAbi) -> bool {
    let eax = cpu.eax;
    let signed = eax as i32;
    let is = |cpu: &mut CpuAbi, v: u32| equals(cpu, eax, v);
    let over = |cpu: &mut CpuAbi, v: u32| {
        cmp(cpu, eax, v, 32);
        signed > v as i32
    };
    let steps = |cpu: &mut CpuAbi, values: &[u32]| {
        values.iter().any(|&v| {
            cpu.eax = sub(cpu, cpu.eax, v);
            cpu.eax == 0
        })
    };
    if over(cpu, 0x0c00_005b) {
        if over(cpu, 0x0e00_00c2) {
            is(cpu, 0x0f00_003a) || is(cpu, 0x1000_003c)
        } else {
            eax == 0x0e00_00c2 || steps(cpu, &[0x0d00_003f, 3, 0x00ff_fff9])
        }
    } else if eax == 0x0c00_005b {
        true
    } else if over(cpu, 0x0b00_005a) {
        steps(cpu, &[0x0c00_0043, 0x15])
    } else {
        cmp(cpu, eax, 0x0b00_0059, 32);
        signed >= 0x0b00_0059
            || is(cpu, 0x0400_004a)
            || is(cpu, 0x0600_008c)
            || is(cpu, 0x0a00_003e)
    }
}

fn weapon_ik_resume(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    if pc == 0x1113f1 {
        let mut forbidden = logic(cpu, cpu.eax & 0xff, 8) != 0;
        if !forbidden {
            cpu.eax = word(mem, cpu.esi, 0x7c)?;
            forbidden = seat_state_forbids(cpu);
        }
        if forbidden {
            cpu.ebx = low8(cpu.ebx, logic(cpu, 0, 8));
        }
        push(cpu, mem, 3)?;
        cpu.eax = cpu.edi;
        return mem.call(cpu, IK_IS_ENABLED, 0x11146b);
    }
    let enabled = logic(cpu, cpu.eax & 0xff, 8) != 0;
    cpu.esi = pop(cpu, mem)?;
    if enabled {
        cpu.eax = low8(cpu.eax, cpu.ebx);
    }
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// `movss xmm0,[45dbc0h]`.
fn full_weight(cpu: &mut CpuAbi, mem: &Guest) -> Result<u32, GuestFault> {
    let full = mem.u32(FULL_WEIGHT)?;
    cpu.xmm[0] = u128::from(full).to_le_bytes();
    Ok(full)
}

/// Clears the channel at `base` of the record at `eax`: `ecx` ones, `bx`
/// zero. `ids` are the channel's dword, two words, weight and frame offsets.
fn stop_channel(cpu: &mut CpuAbi, mem: &mut Guest, base: u32) -> Result<(), GuestFault> {
    cpu.xmm[0] = [0; 16];
    cpu.ecx = logic(cpu, NONE, 32);
    let (a, one, none, zero) = (cpu.eax, cpu.ecx, 0, cpu.ebx);
    put(mem, a, base, one)?;
    put16(mem, a, base + 4, one)?;
    put16(mem, a, base + 6, one)?;
    put(mem, a, base + 0x1c, none)?;
    let full = full_weight(cpu, mem)?;
    push(cpu, mem, 0x3e88_b439)?;
    cpu.esi = cpu.edi;
    put8(mem, a, base + 0x10, zero)?;
    put8(mem, a, base + 0x11, zero)?;
    put16(mem, a, base + 0x12, zero)?;
    put(mem, a, base + 0x18, full)?;
    put16(mem, a, base + 0x14, zero)?;
    put16(mem, a, base + 0x16, zero)?;
    put(mem, a, base + 8, one)?;
    put8(mem, a, base + 0xc, one)?;
    put8(mem, a, base + 0xd, one)?;
    put16(mem, a, base + 0xe, one)
}

/// Stops the action `+4` on unit `edi`, whichever channel runs it.
fn stop_action(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    push(cpu, mem, cpu.ecx)?;
    cpu.ecx = mem.u32(OBJECTS)?;
    cpu.edx = word(mem, cpu.ecx, 0x44)?;
    cpu.eax = cpu.edi;
    cpu.eax = slot(cpu, cpu.eax);
    cpu.ecx = body(mem, cpu.edx, cpu.eax)?;
    cpu.eax = sx16(half(mem, cpu.ecx, 0x33e)?);
    push(cpu, mem, cpu.ebx)?;
    cpu.eax = add(cpu, cpu.eax, cpu.ecx);
    cpu.ecx = word(mem, cpu.eax, 0xa4)?;
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = word(mem, cpu.esp, 0x10)?;
    cpu.ebx = logic(cpu, 0, 32);
    cmp(cpu, cpu.ecx, cpu.ebp, 32);
    push(cpu, mem, cpu.esi)?;
    if cpu.ecx == cpu.ebp {
        stop_channel(cpu, mem, 0x9c)?;
        return mem.call(cpu, ATTACHMENT, 0x114160);
    }
    let overlay = word(mem, cpu.eax, 0xc4)?;
    if equals(cpu, overlay, cpu.ebp) {
        stop_channel(cpu, mem, 0xbc)?;
        return mem.call(cpu, ATTACHMENT, 0x1141ed);
    }
    cpu.edx = at(cpu.esp, 0x14);
    cpu.esi = at(cpu.esp, 0x0c);
    cpu.eax = cpu.edi;
    mem.call(cpu, SEAT_AND_STATE, 0x114205)
}

fn stop_leave(cpu: &mut CpuAbi, mem: &mut Guest, al: u32) -> Exit {
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.eax = low8(cpu.eax, al);
    cpu.ebx = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

fn stop_resume(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    if pc != 0x114205 {
        return stop_leave(cpu, mem, 1);
    }
    if logic(cpu, cpu.eax & 0xff, 8) != 0 {
        let state = word(mem, cpu.esp, 0x14)?;
        if equals(cpu, state, cpu.ebp) {
            push_all(
                cpu,
                mem,
                &[
                    cpu.ebx,
                    cpu.ebx,
                    0x0700_0001,
                    0x0700_0101,
                    0x0700_0101,
                    0x0700_0101,
                    cpu.edi,
                ],
            )?;
            cpu.eax = logic(cpu, 0, 32);
            return mem.call(cpu, SET_STATE, 0x11422d);
        }
    }
    stop_leave(cpu, mem, cpu.ebx)
}

/// Takes the weapon in slot `[esp+4]` of unit `ebx` out of its hands.
fn drop_inventory_weapon(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.eax = mem.u32(OBJECTS)?;
    cpu.ecx = word(mem, cpu.eax, 0x44)?;
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = word(mem, cpu.esp, 8)?;
    cpu.eax = cpu.ebx;
    let index = logic(cpu, cpu.eax & 0xffff, 32);
    push(cpu, mem, cpu.esi)?;
    cpu.edx = index * 3;
    cpu.eax = sx16(cpu.ebp);
    push(cpu, mem, cpu.edi)?;
    cpu.edi = body(mem, cpu.ecx, cpu.edx)?;
    cpu.esi = word(mem, cpu.edi, at(cpu.eax.wrapping_mul(4), 0x218))?;
    if equals(cpu, cpu.esi, NONE) {
        return inventory_leave(cpu, mem);
    }
    cpu.edx = mem.u32(GAME_OPTIONS)?;
    let mode = byte(mem, cpu.edx, 0xc)?;
    cmp(cpu, mode, 4, 8);
    if mode != 4 {
        cpu.eax = cpu.esi;
        cpu.eax = slot(cpu, cpu.eax);
        cpu.ecx = body(mem, cpu.ecx, cpu.eax)?;
        let heat = word(mem, cpu.ecx, 0x184)?;
        cpu.xmm[0] = u128::from(heat).to_le_bytes();
        let full = mem.u32(FULL_WEIGHT)?;
        if !comiss(cpu, 0x0ce972, heat, full)? {
            let engine = word(mem, cpu.edx, 8)?;
            if !equals(cpu, engine, 2) {
                return inventory_unready(cpu, mem);
            }
            cpu.eax = cpu.esi;
            return mem.call(cpu, ITEM_IS_LOOSE, 0x0ce988);
        }
    }
    put(mem, cpu.esp, 0x14, 1)?;
    inventory_unready(cpu, mem)
}

fn inventory_unready(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.eax = word(mem, cpu.esp, 0x14)?;
    push(cpu, mem, cpu.ebx)?;
    cpu.ecx = logic(cpu, NONE, 32);
    cpu.edx = cpu.ebp;
    mem.call(cpu, UNREADY_WEAPON, 0x0ce9ae)
}

fn inventory_leave(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 0xc)
}

/// The loop head over both hands, `esi` the hand's byte at `+216`.
fn hands_from(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    loop {
        cpu.edx = low16(cpu.edx, sx8(mem.u8(cpu.esi)?.into()));
        let wanted = half(mem, cpu.esp, 0x10)?;
        cmp(cpu, wanted, cpu.edx, 16);
        if wanted == cpu.edx & 0xffff {
            cpu.eax = low8(cpu.eax, byte(mem, cpu.esp, 0x18)?);
            if logic(cpu, cpu.eax & 0xff, 8) != 0 {
                cpu.eax = at(cpu.esi, cpu.ebp);
                let held = byte(mem, at(cpu.eax, cpu.edi), 0x212)?;
                cpu.ecx = low16(cpu.ecx, sx8(held));
                push_all(cpu, mem, &[0, cpu.ecx, NONE, cpu.ebx])?;
                return mem.call(cpu, EQUIP_SLOT, 0x0ce9ea);
            }
            mem.set_u8(cpu.esi, 0xff)?;
        }
        if !next_hand(cpu) {
            return inventory_leave(cpu, mem);
        }
    }
}

fn next_hand(cpu: &mut CpuAbi) -> bool {
    cpu.esi = step(cpu, cpu.esi, false, 32);
    cpu.edx = at(cpu.esi, cpu.ebp);
    cmp(cpu, cpu.edx, 2, 32);
    (cpu.edx as i32) < 2
}

fn inventory_drop_resume(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x0ce988 => {
            if logic(cpu, cpu.eax & 0xff, 8) != 0 {
                return inventory_unready(cpu, mem);
            }
            cpu.eax = cpu.esi;
            mem.call(cpu, ITEM_CAN_DROP, 0x0ce993)
        }
        0x0ce993 => {
            if logic(cpu, cpu.eax & 0xff, 8) == 0 {
                put(mem, cpu.esp, 0x14, 1)?;
            }
            inventory_unready(cpu, mem)
        }
        0x0ce9ae => {
            cpu.ebp = 0xffff_fdea;
            cpu.esi = at(cpu.edi, 0x216);
            cpu.ebp = sub(cpu, cpu.ebp, cpu.edi);
            hands_from(cpu, mem)
        }
        _ => {
            put8(mem, cpu.esi, 0, cpu.eax)?;
            if next_hand(cpu) {
                hands_from(cpu, mem)
            } else {
                inventory_leave(cpu, mem)
            }
        }
    }
}

/// Unit `eax` loses weapon `edx`; `+4` says the player meant it.
fn force_drop_weapon(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    reserve(cpu, 0x20);
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.ebp)?;
    cpu.ebx = cpu.eax;
    let index = logic(cpu, cpu.eax & 0xffff, 32);
    push(cpu, mem, cpu.esi)?;
    cpu.esi = index * 3;
    cpu.eax = mem.u32(OBJECTS)?;
    cpu.ecx = word(mem, cpu.eax, 0x44)?;
    cpu.esi = shift(cpu, cpu.esi, 2, true, 32);
    push(cpu, mem, cpu.edi)?;
    cpu.edi = word(mem, cpu.ecx, at(cpu.esi, 8))?;
    cpu.ebp = logic(cpu, NONE, 32);
    cpu.eax = logic(cpu, 0, 32);
    cpu.ecx = at(cpu.edi, 0x218);
    loop {
        let held = mem.u32(cpu.ecx)?;
        if equals(cpu, held, cpu.edx) {
            cpu.ebp = cpu.eax;
            break;
        }
        cpu.eax = step(cpu, cpu.eax, false, 32);
        cpu.ecx = add(cpu, cpu.ecx, 4);
        cmp(cpu, cpu.eax, 4, 32);
        if cpu.eax >= 4 {
            break;
        }
    }
    cpu.edx = sx8(byte(mem, cpu.edi, 0x212)?);
    if equals(cpu, cpu.ebp, cpu.edx) {
        cpu.eax = logic(cpu, 0, 32);
        cpu.edi = mem.u32(FORCE_DROP_HOOK)?;
        zero_words(mem, cpu.esp, 0x10, 8)?;
        action_flag(cpu, mem)?;
        cpu.eax = cpu.ebx;
        put(mem, cpu.esp, 0x10, 9)?;
        put8(mem, cpu.esp, 0x14, cpu.ecx)?;
        return mem.call(cpu, PREDICT_FORCE_DROP, 0x0ce5b4);
    }
    cpu.edx = sx8(byte(mem, cpu.edi, 0x213)?);
    if equals(cpu, cpu.ebp, cpu.edx) {
        cpu.eax = logic(cpu, 0, 32);
        zero_words(mem, cpu.esp, 0x10, 8)?;
        action_flag(cpu, mem)?;
        cpu.edi = at(cpu.esp, 0x10);
        cpu.eax = cpu.ebx;
        put(mem, cpu.esp, 0x10, 0x13)?;
        put8(mem, cpu.esp, 0x14, cpu.ecx)?;
        return mem.call(cpu, START_ACTION, 0x0ce684);
    }
    cpu.edx = word(mem, cpu.esp, 0x34)?;
    push_all(cpu, mem, &[cpu.edx, 0, cpu.ebp])?;
    mem.call(cpu, DROP_SLOT, 0x0ce69b)
}

/// `mov al,[esp+34h]; test al,al; sete cl`.
fn action_flag(cpu: &mut CpuAbi, mem: &Guest) -> Result<(), GuestFault> {
    cpu.eax = low8(cpu.eax, byte(mem, cpu.esp, 0x34)?);
    let forced = logic(cpu, cpu.eax & 0xff, 8) != 0;
    cpu.ecx = low8(cpu.ecx, u32::from(!forced));
    Ok(())
}

fn force_drop_leave(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    release(cpu, 0x20);
    mem.ret(cpu, 4)
}

fn force_drop_resume(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x0ce5b4 => {
            cpu.edx = at(cpu.esp, 0x10);
            push(cpu, mem, cpu.edx)?;
            push(cpu, mem, cpu.ebx)?;
            let target = mem.u32(cpu.edi)?;
            mem.call(cpu, target, 0x0ce5bc)
        }
        0x0ce5bc => {
            cmp(cpu, cpu.ebx, NONE, 32);
            put8(mem, cpu.esp, 0x34, cpu.eax)?;
            if cpu.ebx == NONE {
                return force_drop_leave(cpu, mem);
            }
            cpu.eax = mem.u32(OBJECTS)?;
            cpu.ecx = word(mem, cpu.eax, 0x44)?;
            cpu.esi = word(mem, cpu.ecx, at(cpu.esi, 8))?;
            cpu.eax = word(mem, cpu.esi, 0x13c)?;
            if equals(cpu, cpu.eax, NONE) {
                return force_drop_leave(cpu, mem);
            }
            cpu.edx = mem.u32(PLAYERS)?;
            cpu.esi = word(mem, cpu.edx, 0x44)?;
            cpu.eax = logic(cpu, cpu.eax & 0xffff, 32);
            cpu.eax = imul(cpu, cpu.eax, 0x21c);
            cpu.eax = add(cpu, cpu.eax, cpu.esi);
            cpu.eax = low16(cpu.eax, half(mem, cpu.eax, 0x28)?);
            cmp(cpu, cpu.eax & 0xffff, 0xffff, 16);
            if cpu.eax & 0xffff == 0xffff {
                return force_drop_leave(cpu, mem);
            }
            cpu.ecx = word(mem, cpu.esp, 0x34)?;
            cpu.edx = word(mem, cpu.esp, 0x10)?;
            cpu.eax = sx16(cpu.eax);
            cpu.eax = imul(cpu, cpu.eax, 0x1b0);
            push(cpu, mem, cpu.ecx)?;
            cpu.ecx = mem.u32(FIRST_PERSON)?;
            push(cpu, mem, cpu.edx)?;
            cpu.eax = at(at(cpu.eax, cpu.ecx), 0x150);
            mem.call(cpu, FIRST_PERSON_EVENT, 0x0ce62d)
        }
        _ => force_drop_leave(cpu, mem),
    }
}

/// Sets up the new unit `+4` from placement `+8`; `+c` reports that the
/// animation channels did not fit.
fn unit_new(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = logic(cpu, NONE, 32);
    push(cpu, mem, cpu.ebp)?;
    cpu.xmm[0] = [0; 16];
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = word(mem, cpu.esp, 0x14)?;
    cpu.eax = cpu.edi;
    cpu.esi = slot(cpu, cpu.eax);
    cpu.eax = mem.u32(OBJECTS)?;
    cpu.ecx = word(mem, cpu.eax, 0x44)?;
    cpu.esi = shift(cpu, cpu.esi, 2, true, 32);
    cpu.eax = word(mem, cpu.ecx, at(cpu.esi, 8))?;
    cpu.edx = mem.u32(cpu.eax)?;
    cpu.ecx = mem.u32(TAGS)?;
    cpu.edx = definition(cpu, mem, cpu.ecx, cpu.edx)?;
    let a = cpu.eax;
    put(mem, a, 0x238, NONE)?;
    put(mem, cpu.esp, 0x14, cpu.edx)?;
    cpu.edx = at(a, 0x218);
    cpu.ecx = cpu.ebx;
    for i in 0..4 {
        put(mem, cpu.edx, i * 4, NONE)?;
    }
    cpu.ebp = logic(cpu, 0, 32);
    put16(mem, a, 0x214, 0)?;
    put16(mem, a, 0x210, 0)?;
    for offset in [0x213, 0x212, 0x217, 0x216, 0x23c, 0x23d, 0x240, 0x241] {
        put8(mem, a, offset, NONE)?;
    }
    for offset in [0x13c, 0x140, 0x12c, 0x130] {
        put(mem, a, offset, NONE)?;
    }
    put16(mem, a, 0x1fc, NONE)?;
    for offset in [0x248, 0x24c, 0x2a0] {
        put(mem, a, offset, NONE)?;
    }
    put16(mem, a, 0x2a4, NONE)?;
    put(mem, a, 0x2a8, NONE)?;
    put(mem, a, 0x2ac, NONE)?;
    put(mem, a, 0x1ec, 0)?;
    put16(mem, a, 0x2c8, 0)?;
    put16(mem, a, 0x2ca, 0)?;
    put(mem, a, 0x2cc, 0)?;
    for offset in [0x2d0, 0x2e0, 0x250, 0x254] {
        put(mem, a, offset, NONE)?;
    }
    put8(mem, a, 0x258, 0)?;
    put16(mem, a, 0x25a, NONE)?;
    put8(mem, a, 0x1f4, 0)?;
    put(mem, a, 0x2d4, NONE)?;
    put16(mem, a, 0x2ea, 0)?;
    put(mem, a, 0x2ec, NONE)?;
    put8(mem, a, 0x1f6, NONE)?;
    put8(mem, a, 0x1f7, NONE)?;
    for offset in [0x334, 0x338, 0x1e4, 0x1e8] {
        put(mem, a, offset, 0)?;
    }
    for offset in [0x1c8, 0x1cc, 0x1d0] {
        put(mem, a, offset, NONE)?;
    }
    put16(mem, a, 0x1e0, 0)?;
    cpu.edx = logic(cpu, 0, 32);
    cpu.ecx = at(a, 0x2f4);
    loop {
        put(mem, cpu.ecx, 0u32.wrapping_sub(4), NONE)?;
        put(mem, cpu.ecx, 0, 0)?;
        put(mem, cpu.ecx, 4, NONE)?;
        put(mem, cpu.ecx, 8, NONE)?;
        put8(mem, a, at(cpu.edx, 0x330), 0)?;
        cpu.edx = step(cpu, cpu.edx, false, 32);
        cpu.ecx = add(cpu, cpu.ecx, 0x10);
        cmp(cpu, cpu.edx, 4, 32);
        if cpu.edx >= 4 {
            break;
        }
    }
    cpu.eax = mem.u32(OBJECTS)?;
    cpu.ecx = word(mem, cpu.eax, 0x44)?;
    cpu.edx = word(mem, cpu.ecx, at(cpu.esi, 8))?;
    let nodes = half(mem, cpu.edx, 0x12a)?;
    cmp(cpu, nodes, cpu.ebx, 16);
    if nodes == 0xffff {
        cpu.edi = pop(cpu, mem)?;
        cpu.esi = pop(cpu, mem)?;
        cpu.ebp = pop(cpu, mem)?;
        cpu.eax = low8(cpu.eax, logic(cpu, 0, 8));
        cpu.ebx = pop(cpu, mem)?;
        return mem.ret(cpu, 0xc);
    }
    push(cpu, mem, cpu.ebp)?;
    reserve_block(cpu, mem, 0x124, 0x33c, 0x0c45e4)
}

/// `push ebp; push size; push offset; mov eax,edi; call 0bc380h`, the first
/// `push` already made.
fn reserve_block(cpu: &mut CpuAbi, mem: &mut Guest, size: u32, offset: u32, resume: u32) -> Exit {
    push(cpu, mem, size)?;
    push(cpu, mem, offset)?;
    cpu.eax = cpu.edi;
    mem.call(cpu, RESERVE_BLOCK, resume)
}

fn new_failed(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.ecx = word(mem, cpu.esp, 0x1c)?;
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.eax = low8(cpu.eax, logic(cpu, 0, 8));
    mem.set_u8(cpu.ecx, 1)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0xc)
}

/// The index of the `key` entry among the definition tag `tag`'s `0x5c`-byte
/// records, through `ecx`, `count` and `eax`; `ebx` when absent. `edi` or
/// `edx` holds the count.
fn find_marker(
    cpu: &mut CpuAbi,
    mem: &Guest,
    key: u32,
    count_in_edi: bool,
) -> Result<bool, GuestFault> {
    let count = word(mem, cpu.eax, 0x78)?;
    if count_in_edi {
        cpu.edi = count;
    } else {
        cpu.edx = count;
    }
    cpu.ecx = logic(cpu, 0, 32);
    if logic(cpu, count, 32) as i32 <= 0 {
        return Ok(false);
    }
    cpu.eax = word(mem, cpu.eax, 0x7c)?;
    loop {
        let found = mem.u32(cpu.eax)?;
        if equals(cpu, found, key) {
            return Ok(true);
        }
        cpu.ecx = step(cpu, cpu.ecx, false, 32);
        cpu.eax = add(cpu, cpu.eax, 0x5c);
        cmp(cpu, cpu.ecx, count, 32);
        if cpu.ecx as i32 >= count as i32 {
            return Ok(false);
        }
    }
}

fn new_resume(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x0c45e4 | 0x0c45f7 | 0x0c460a => {
            if logic(cpu, cpu.eax & 0xff, 8) == 0 {
                return new_failed(cpu, mem);
            }
            match pc {
                0x0c45e4 => {
                    push(cpu, mem, cpu.ebp)?;
                    reserve_block(cpu, mem, 0x58, 0x340, 0x0c45f7)
                }
                0x0c45f7 => {
                    push(cpu, mem, cpu.ebp)?;
                    reserve_block(cpu, mem, 0x44, 0x344, 0x0c460a)
                }
                _ => {
                    cpu.eax = mem.u32(OBJECTS)?;
                    cpu.ecx = word(mem, cpu.eax, 0x44)?;
                    cpu.esi = word(mem, cpu.ecx, at(cpu.esi, 8))?;
                    cpu.eax = sx16(half(mem, cpu.esi, 0x346)?);
                    cpu.eax = add(cpu, cpu.eax, cpu.esi);
                    put(mem, cpu.eax, 0x10, cpu.ebx)?;
                    put16(mem, cpu.eax, 0x14, cpu.ebx)?;
                    put(mem, cpu.eax, 0x18, cpu.ebx)?;
                    put(mem, cpu.eax, 0x2c, cpu.ebx)?;
                    cpu.edx = sx16(half(mem, cpu.esi, 0x33e)?);
                    push(cpu, mem, cpu.edi)?;
                    put(mem, at(cpu.edx, cpu.esi), 0x2c, cpu.ebx)?;
                    mem.call(cpu, STOP_WEAPON, 0x0c4651)
                }
            }
        }
        0x0c4651 => {
            cpu.eax = sx16(half(mem, cpu.esi, 0x342)?);
            cpu.eax = add(cpu, cpu.eax, cpu.esi);
            put(mem, cpu.eax, 0, cpu.ebx)?;
            put(mem, cpu.eax, 0x44, cpu.ebx)?;
            cpu.eax = word(mem, cpu.esp, 0x18)?;
            cpu.ecx = word(mem, cpu.eax, 0xc)?;
            push(cpu, mem, cpu.ecx)?;
            cpu.eax = cpu.edi;
            mem.call(cpu, SET_WEAPON_TYPE, 0x0c466e)
        }
        0x0c466e => new_positions(cpu, mem),
        _ => new_markers(cpu, mem),
    }
}

/// Copies the position at `+70` to the unit's remembered ones, sets its
/// grenades, team and state.
fn new_positions(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.eax = at(cpu.esi, 0x70);
    for to in [0x18c, 0x180, 0x168, 0x15c] {
        cpu.ecx = cpu.eax;
        cpu.ebp = mem.u32(cpu.ecx)?;
        cpu.edx = at(cpu.esi, to);
        mem.set_u32(cpu.edx, cpu.ebp)?;
        cpu.ebp = word(mem, cpu.ecx, 4)?;
        cpu.ecx = word(mem, cpu.ecx, 8)?;
        put(mem, cpu.edx, 4, cpu.ebp)?;
        if to == 0x15c {
            cpu.ebp = word(mem, cpu.esp, 0x14)?;
        }
        put(mem, cpu.edx, 8, cpu.ecx)?;
    }
    cpu.ecx = mem.u32(cpu.eax)?;
    cpu.edx = at(cpu.esi, 0x150);
    mem.set_u32(cpu.edx, cpu.ecx)?;
    cpu.ecx = word(mem, cpu.eax, 4)?;
    cpu.eax = word(mem, cpu.eax, 8)?;
    put(mem, cpu.edx, 4, cpu.ecx)?;
    put(mem, cpu.edx, 8, cpu.eax)?;
    put(mem, cpu.esi, 0x14c, 0x0600_0086)?;
    cpu.eax = low16(cpu.eax, half(mem, cpu.ebp, 0x1b4)?);
    let kind = cpu.eax & 0xffff;
    if logic(cpu, kind, 16) as u16 as i16 >= 0 {
        cmp(cpu, kind, 2, 16);
        if (kind as u16 as i16) < 2 {
            let count = half(mem, cpu.ebp, 0x1b6)?;
            cmp(cpu, count, 0, 16);
            if count as u16 as i16 >= 0 {
                cpu.edx = low8(cpu.edx, byte(mem, cpu.ebp, 0x1b6)?);
                cpu.ecx = sx16(cpu.eax);
                put8(mem, at(cpu.ecx, cpu.esi), 0x23e, cpu.edx)?;
            }
        }
    }
    cpu.eax = word(mem, cpu.esi, 4)?;
    cpu.ecx = mem.u32(GAME_OPTIONS)?;
    cpu.eax = logic(cpu, cpu.eax | 0x1000, 32);
    put(mem, cpu.esi, 4, cpu.eax)?;
    cpu.eax = word(mem, cpu.esp, 0x18)?;
    cpu.eax = low16(cpu.eax, half(mem, cpu.eax, 0x64)?);
    put16(mem, cpu.esi, 0x138, cpu.eax)?;
    let engine = word(mem, cpu.ecx, 8)?;
    if equals(cpu, engine, 1) {
        let team = cpu.eax & 0xffff;
        let defaulted = logic(cpu, team, 16) == 0 || {
            cmp(cpu, team, cpu.ebx, 16);
            team == cpu.ebx & 0xffff
        };
        if defaulted {
            cpu.edx = low16(cpu.edx, half(mem, cpu.ebp, 0xc0)?);
            put16(mem, cpu.esi, 0x138, cpu.edx)?;
        }
    }
    push_all(
        cpu,
        mem,
        &[
            0,
            0,
            0x0700_0001,
            0x0700_0101,
            0x0700_0101,
            0x0700_0001,
            cpu.edi,
        ],
    )?;
    cpu.eax = 2;
    mem.call(cpu, SET_STATE, 0x0c4782)
}

fn new_markers(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.eax = word(mem, cpu.ebp, 0x38)?;
    let absent = equals(cpu, cpu.eax, cpu.ebx);
    cpu.edx = cpu.ebx;
    if !absent {
        cpu.ecx = mem.u32(TAGS)?;
        cpu.eax = definition(cpu, mem, cpu.ecx, cpu.eax)?;
        if find_marker(cpu, mem, 0x0800_01a2, true)? {
            cpu.edx = cpu.ecx;
        }
    }
    put8(mem, cpu.esi, 0x1f6, cpu.edx)?;
    cpu.eax = word(mem, cpu.ebp, 0x38)?;
    if !equals(cpu, cpu.eax, cpu.ebx) {
        cpu.edx = mem.u32(TAGS)?;
        cpu.eax = definition(cpu, mem, cpu.edx, cpu.eax)?;
        if find_marker(cpu, mem, 0x0900_01a3, false)? {
            cpu.ebx = cpu.ecx;
        }
    }
    cpu.edi = pop(cpu, mem)?;
    put8(mem, cpu.esi, 0x1f7, cpu.ebx)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.eax = low8(cpu.eax, 1);
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0xc)
}

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

/// The callees the lift must keep: those this module does not replace,
/// and the one behind the force drop's call through `[4677ec]`. Retail code
/// only reads that pointer and its table, so the image's value is the target;
/// a store through a computed address is not ruled out, and the site calls
/// whatever the slot then holds.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    SITES
        .iter()
        .flat_map(|s| s.callees.iter().copied())
        .chain([FORCE_DROP_ACTION])
        .filter(|&t| SITES.binary_search_by_key(&t, |s| s.entry).is_err())
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown unit action at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate unit action or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, site.len as usize)?) == site.hash,
            "unexpected unit action at {entry:#x}"
        );
        let (run, resume) = (site.run, site.resume);
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            let step = run(cpu, &mut ctx.memory());
            finish(cpu, ctx, step)
        });
        dispatch.implement_resumes(entry, site.resumes, move |cpu, ctx, pc| {
            resume(cpu, &mut ctx.memory(), pc)
        });
        dispatch.mark_context_only(entry);
    }
    Ok(())
}
