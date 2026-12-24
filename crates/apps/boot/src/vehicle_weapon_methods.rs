//! Vehicle and weapon methods, as native Rust: flag and state queries, seat
//! reservation, the vehicle's placement and reset, and the weapon's creation,
//! reload, reset, aim and goodie transfer. Guest memory is read and written in
//! the retail order, callees stay guest calls with their retail return
//! addresses, and registers, XMM and flags are left as the original leaves
//! them. See docs/recompiler/emit/lift-pruning.md.

use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, logic_flags, sub_flags};
use runtime::{CpuAbi, Dispatch, ExecCtx, Guest, GuestFault, TransferAbi, events::GuestException};
use xbe::Xbe;

use crate::callback_abi::{fnv64, pop, push};

pub(crate) const FEATURE: &str = "host:vehicle-weapon";
pub(crate) const NAME: &str = "Vehicle and weapon method";

const OBJECTS: u32 = 0x4e0300;
const TAGS: u32 = 0x4e3b44;
const NONE: u32 = u32::MAX;

const OBJECT_TYPE_INITIALIZE: u32 = 0x0c42e0;
const ATTACH_MARKER: u32 = 0x10f430;
const VEHICLE_SEAT_RESET: u32 = 0x1cdf50;
const VEHICLE_PLACED: u32 = 0x0bd020;
const VEHICLE_PHYSICS_RESET: u32 = 0x0b9ef0;
const VEHICLE_ATTACH_PHYSICS: u32 = 0x0b9b90;
const TRICK_STARTED: u32 = 0x0a9120;
const WEAPON_STATE_SET: u32 = 0x1058b0;
const RELOAD_SOUND_STOP: u32 = 0x102b90;
const RELOAD_EFFECT_STOP: u32 = 0x105fa0;
const BARREL_STATE_SET: u32 = 0x105a80;
const WEAPON_DIRTY: u32 = 0x0b7360;
const WEAPON_CAN_RELOAD: u32 = 0x102a80;
const BARREL_STOP: u32 = 0x103dd0;
const PROJECTILE_AIM: u32 = 0x0fa6a0;
const PROJECTILE_AIM_BALLISTIC: u32 = 0x0fa580;
const PROJECTILE_TIME_TO_TARGET: u32 = 0x0fa7b0;
const WEAPON_ROUNDS_CHANGED: u32 = 0x0a7cd0;
const PLAYER_HAS_SKULL: u32 = 0x159dd0;

type Step = Result<TransferAbi, GuestFault>;

struct Site {
    entry: u32,
    /// The body's length and fingerprint, so only the retail bytes bind.
    len: usize,
    hash: u64,
    run: fn(&mut CpuAbi, &mut Guest) -> Step,
    resume: Option<Resume>,
}

struct Resume {
    pcs: &'static [u32],
    targets: &'static [u32],
    run: fn(u32, &mut CpuAbi, &mut Guest) -> Step,
}

const fn leaf(entry: u32, len: usize, hash: u64, run: fn(&mut CpuAbi, &mut Guest) -> Step) -> Site {
    Site {
        entry,
        len,
        hash,
        run,
        resume: None,
    }
}

const fn calls(
    entry: u32,
    len: usize,
    hash: u64,
    run: fn(&mut CpuAbi, &mut Guest) -> Step,
    resume: Resume,
) -> Site {
    Site {
        entry,
        len,
        hash,
        run,
        resume: Some(resume),
    }
}

const fn resume(
    pcs: &'static [u32],
    targets: &'static [u32],
    run: fn(u32, &mut CpuAbi, &mut Guest) -> Step,
) -> Resume {
    Resume { pcs, targets, run }
}

fn arg(cpu: &CpuAbi, mem: &Guest, offset: u32) -> Result<u32, GuestFault> {
    mem.u32(cpu.esp.wrapping_add(offset))
}

fn half(mem: &Guest, addr: u32) -> Result<u16, GuestFault> {
    mem.read::<2>(addr).map(u16::from_le_bytes)
}

/// `movsx` of the word at `addr`.
fn signed_half(mem: &Guest, addr: u32) -> Result<u32, GuestFault> {
    Ok(sx(u32::from(half(mem, addr)?)))
}

/// `movsx` of a register's low word.
fn sx(value: u32) -> u32 {
    value as i16 as u32
}

fn set_half(mem: &mut Guest, addr: u32, value: u32) -> Result<(), GuestFault> {
    mem.write(addr, (value as u16).to_le_bytes())
}

fn low(register: &mut u32, byte: u8) {
    *register = *register & !0xff | u32::from(byte);
}

fn low_half(register: &mut u32, half: u16) {
    *register = *register & !0xffff | u32::from(half);
}

fn less(a: u32, b: u32) -> bool {
    (a as i32) < (b as i32)
}

/// `and reg, 0xffff`: the datum's index.
fn index(cpu: &mut CpuAbi, value: u32) -> u32 {
    let index = value & 0xffff;
    logic_flags(cpu, index);
    index
}

/// The object of header `index` in the header array at `headers`.
fn object(mem: &Guest, headers: u32, index: u32) -> Result<u32, GuestFault> {
    mem.u32(headers.wrapping_add(index.wrapping_mul(12)).wrapping_add(8))
}

/// The object table's header array.
fn headers(mem: &Guest) -> Result<u32, GuestFault> {
    mem.u32(mem.u32(OBJECTS)?.wrapping_add(0x44))
}

/// The definition of the tag at table offset `offset` (index times 16).
fn definition(mem: &Guest, offset: u32, tags: u32) -> Result<u32, GuestFault> {
    mem.u32(offset.wrapping_add(tags).wrapping_add(8))
}

fn add(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(cpu, a, b);
    a.wrapping_add(b)
}

/// `inc`, which preserves the carry.
fn inc(cpu: &mut CpuAbi, value: u32) -> u32 {
    let carry = cpu.eflags & 1;
    add_flags(cpu, value, 1);
    cpu.eflags = cpu.eflags & !1 | carry;
    value.wrapping_add(1)
}

/// `dec`, which preserves the carry.
fn dec(cpu: &mut CpuAbi, value: u32) -> u32 {
    let carry = cpu.eflags & 1;
    sub_flags(cpu, value, 1, 32);
    cpu.eflags = cpu.eflags & !1 | carry;
    value.wrapping_sub(1)
}

/// COMISS followed by JA. An unmasked exception leaves EFLAGS untouched.
fn comiss(cpu: &mut CpuAbi, a: u32, b: u32) -> Option<bool> {
    const STATUS: u32 = 0x8d5;
    let args = [a.into(), b.into()];
    let flags = ir::interp::sse_op(&mut cpu.mxcsr, ir::SseOp::Comiss, &args).ok()? as u32;
    cpu.eflags = cpu.eflags & !STATUS | flags;
    cpu.eflags_defined |= STATUS;
    Some(flags == 0)
}

/// `movss xmm, [m]`: the upper lanes are cleared.
fn load_ss(cpu: &mut CpuAbi, register: usize, value: u32) {
    cpu.xmm[register] = u128::from(value).to_le_bytes();
}

fn push_all(cpu: &mut CpuAbi, mem: &mut Guest, words: &[u32]) -> Result<(), GuestFault> {
    words.iter().try_for_each(|&word| push(cpu, mem, word))
}

// ---- vehicles ----

/// `0x0f0f90`: bit 7 of the vehicle definition's flags.
fn causes_collision_damage(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(OBJECTS)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    let slot = index(cpu, cpu.eax);
    cpu.eax = object(mem, cpu.edx, slot)?;
    cpu.ecx = mem.u32(cpu.eax)?;
    cpu.edx = mem.u32(TAGS)?;
    cpu.ecx = index(cpu, cpu.ecx) << 4;
    cpu.eax = definition(mem, cpu.ecx, cpu.edx)?;
    cpu.eax = mem.u32(cpu.eax.wrapping_add(0x1ec))? >> 7;
    let bit = cpu.eax as u8 & 1;
    low(&mut cpu.eax, bit);
    logic_flags(cpu, u32::from(bit));
    mem.ret(cpu, 0)
}

/// `0x0f12e0`: AL is whether the vehicle's type is not 6.
fn can_be_teleported(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = mem.u32(OBJECTS)?;
    cpu.edx = mem.u32(cpu.edx.wrapping_add(0x44))?;
    let slot = index(cpu, cpu.ecx);
    cpu.ecx = object(mem, cpu.edx, slot)?;
    cpu.edx = mem.u32(cpu.ecx)?;
    cpu.ecx = mem.u32(TAGS)?;
    cpu.edx = index(cpu, cpu.edx) << 4;
    cpu.edx = definition(mem, cpu.edx, cpu.ecx)?;
    low(&mut cpu.eax, 0);
    logic_flags(cpu, 0);
    let kind = half(mem, cpu.edx.wrapping_add(0x1f0))?;
    sub_flags(cpu, u32::from(kind), 6, 16);
    if kind != 6 {
        low(&mut cpu.eax, 1);
    }
    mem.ret(cpu, 0)
}

/// `0x0f47d0`: record trick CL on vehicle EDX and announce it.
fn start_trick(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(OBJECTS)?;
    cpu.esi = mem.u32(cpu.esi.wrapping_add(0x44))?;
    cpu.eax = cpu.edx;
    let slot = index(cpu, cpu.eax);
    cpu.eax = object(mem, cpu.esi, slot)?;
    push(cpu, mem, cpu.ecx)?;
    push(cpu, mem, cpu.edx)?;
    mem.set_u8(cpu.eax.wrapping_add(0x350), cpu.ecx as u8)?;
    mem.set_u8(cpu.eax.wrapping_add(0x351), 0)?;
    mem.call(cpu, TRICK_STARTED, 0x0f47fc)
}

fn trick_started(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    low(&mut cpu.eax, 1);
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// `0x0f5d10`: set or clear seat ECX's AI reservation bit, by `[esp+4]`.
fn reserve_seat(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = mem.u32(OBJECTS)?;
    cpu.edx = mem.u32(cpu.edx.wrapping_add(0x44))?;
    let slot = index(cpu, cpu.eax);
    cpu.edx = object(mem, cpu.edx, slot)?;
    cpu.eax = slot.wrapping_mul(3) & !0xff;
    logic_flags(cpu, cpu.ecx);
    if less(cpu.ecx, 0) {
        return mem.ret(cpu, 4);
    }
    sub_flags(cpu, cpu.ecx, 0x20, 32);
    if !less(cpu.ecx, 0x20) {
        return mem.ret(cpu, 4);
    }
    let reserve = mem.u8(cpu.esp.wrapping_add(4))?;
    cpu.eax = 1 << (cpu.ecx & 31);
    let seats = cpu.edx.wrapping_add(0x3b4);
    if reserve != 0 {
        let value = mem.u32(seats)? | cpu.eax;
        mem.set_u32(seats, value)?;
        logic_flags(cpu, value);
    } else {
        cpu.ecx = mem.u32(seats)?;
        cpu.eax = !cpu.eax;
        cpu.ecx &= cpu.eax;
        logic_flags(cpu, cpu.ecx);
        mem.set_u32(seats, cpu.ecx)?;
    }
    low(&mut cpu.eax, 1);
    mem.ret(cpu, 4)
}

/// `0x0ee910`: place vehicle `[esp+4]` from placement `[esp+8]`.
fn place(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.esi)?;
    cpu.esi = arg(cpu, mem, 8)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = arg(cpu, mem, 0x10)?;
    cpu.ecx = cpu.edi.wrapping_add(0x4c);
    cpu.eax = cpu.esi;
    mem.call(cpu, OBJECT_TYPE_INITIALIZE, 0x0ee924)
}

/// The seven arguments of the marker attachment, with marker pair `marker`.
fn attach(cpu: &mut CpuAbi, mem: &mut Guest, marker: [u32; 3], datum: u32, pc: u32) -> Step {
    push_all(cpu, mem, &[0, 0])?;
    push_all(cpu, mem, &marker)?;
    push_all(cpu, mem, &[0x0700_0001, datum])?;
    cpu.eax = 0;
    logic_flags(cpu, 0);
    mem.call(cpu, ATTACH_MARKER, pc)
}

fn placed(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x0ee924 => {
            let flags = mem.u8(cpu.edi.wrapping_add(0x50))? & 2;
            logic_flags(cpu, u32::from(flags));
            if flags != 0 {
                return attach(
                    cpu,
                    mem,
                    [0x0700_005d, 0x0700_0101, 0x0700_0101],
                    cpu.esi,
                    0x0ee94a,
                );
            }
        }
        0x0ee94a => {
            logic_flags(cpu, cpu.eax as i8 as u32);
            if cpu.eax as u8 == 0 {
                return attach(
                    cpu,
                    mem,
                    [0x0400_000c, 0x0700_0101, 0x0700_0101],
                    cpu.esi,
                    0x0ee99e,
                );
            }
            cpu.ecx = mem.u32(OBJECTS)?;
            cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
            cpu.eax = cpu.esi;
            let slot = index(cpu, cpu.eax);
            cpu.eax = object(mem, cpu.edx, slot)?;
            cpu.edi = signed_half(mem, cpu.eax.wrapping_add(0x12a))?;
            cpu.edi = add(cpu, cpu.edi, cpu.eax);
            return mem.call(cpu, VEHICLE_SEAT_RESET, 0x0ee973);
        }
        0x0ee973 => {
            push(cpu, mem, cpu.esi)?;
            return mem.call(cpu, VEHICLE_PLACED, 0x0ee979);
        }
        0x0ee99e => {
            push(cpu, mem, cpu.esi)?;
            return mem.call(cpu, VEHICLE_PLACED, 0x0ee9a4);
        }
        _ => {}
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

/// `0x0eeb80`: initialise the newly made vehicle `[esp+4]`.
fn new_vehicle(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = arg(cpu, mem, 8)?;
    push(cpu, mem, cpu.ebp)?;
    push(cpu, mem, cpu.esi)?;
    cpu.eax = cpu.ebx;
    let slot = index(cpu, cpu.eax);
    push(cpu, mem, cpu.edi)?;
    cpu.eax = mem.u32(OBJECTS)?;
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x44))?;
    cpu.edi = slot.wrapping_mul(3) << 2;
    cpu.esi = mem.u32(cpu.ecx.wrapping_add(cpu.edi).wrapping_add(8))?;
    cpu.edx = mem.u32(cpu.esi)?;
    cpu.ecx = mem.u32(TAGS)?;
    cpu.edx = index(cpu, cpu.edx) << 4;
    cpu.ebp = definition(mem, cpu.edx, cpu.ecx)?;
    cpu.edx = mem.u32(cpu.ebp.wrapping_add(0x38))?;
    cpu.edx = index(cpu, cpu.edx) << 4;
    cpu.edx = definition(mem, cpu.edx, cpu.ecx)?;
    cpu.ecx = NONE;
    low(&mut cpu.eax, 0);
    logic_flags(cpu, 0);
    let model = mem.u32(cpu.edx.wrapping_add(0x24))?;
    sub_flags(cpu, model, cpu.ecx, 32);
    if model == NONE {
        return new_vehicle_done(cpu, mem);
    }
    cpu.eax = 0;
    logic_flags(cpu, 0);
    push(cpu, mem, cpu.ebx)?;
    for (offset, value) in [
        (0x3a0, cpu.ecx),
        (0x3a4, cpu.ecx),
        (0x3a8, cpu.eax),
        (0x3b0, cpu.eax),
        (0x3b4, cpu.eax),
    ] {
        mem.set_u32(cpu.esi.wrapping_add(offset), value)?;
    }
    mem.call(cpu, 0x0ee9b0, 0x0eebfa)
}

fn new_vehicle_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0xc)
}

/// After the reset and the physics, attach a vehicle that has a body.
fn new_vehicle_attach(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(OBJECTS)?;
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x44))?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(cpu.edi).wrapping_add(8))?;
    let body = half(mem, cpu.edx.wrapping_add(0x12a))?;
    sub_flags(cpu, u32::from(body), 0xffff, 16);
    if body == 0xffff {
        low(&mut cpu.eax, 1);
        return new_vehicle_done(cpu, mem);
    }
    attach(
        cpu,
        mem,
        [0x0700_005c, 0x0700_0101, 0x0700_0101],
        cpu.ebx,
        0x0eec41,
    )
}

fn new_vehicle_resumed(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x0eebfa => {
            let flags = mem.u8(cpu.ebp.wrapping_add(0x2ac))? & 1;
            logic_flags(cpu, u32::from(flags));
            if flags == 0 {
                return new_vehicle_attach(cpu, mem);
            }
            push(cpu, mem, cpu.ebx)?;
            low(&mut cpu.edx, 1);
            mem.call(cpu, VEHICLE_ATTACH_PHYSICS, 0x0eec0b)
        }
        0x0eec0b => new_vehicle_attach(cpu, mem),
        0x0eec41 => {
            logic_flags(cpu, cpu.eax as i8 as u32);
            if cpu.eax as u8 == 0 {
                return attach(
                    cpu,
                    mem,
                    [0x0400_000c, 0x0700_0101, 0x0700_0101],
                    cpu.ebx,
                    0x0eec7c,
                );
            }
            cpu.edi = signed_half(mem, cpu.esi.wrapping_add(0x12a))?;
            cpu.edi = add(cpu, cpu.edi, cpu.esi);
            mem.call(cpu, VEHICLE_SEAT_RESET, 0x0eec53)
        }
        // 0x0eec53 and 0x0eec7c both return true.
        _ => {
            low(&mut cpu.eax, 1);
            new_vehicle_done(cpu, mem)
        }
    }
}

/// `0x0ee9b0`: reset vehicle `[esp+4]`'s controls and state.
fn reset(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.xmm[0] = [0; 16];
    cpu.eax = arg(cpu, mem, 4)?;
    cpu.edx = mem.u32(OBJECTS)?;
    cpu.edx = mem.u32(cpu.edx.wrapping_add(0x44))?;
    cpu.ecx = cpu.eax;
    let slot = index(cpu, cpu.ecx);
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = object(mem, cpu.edx, slot)?;
    cpu.ecx = 0;
    logic_flags(cpu, 0);
    push(cpu, mem, cpu.edi)?;
    let base = cpu.esi;
    let at = |offset: u32| base.wrapping_add(offset);
    mem.set_u8(at(0x34a), 0)?;
    set_half(mem, at(0x348), 0)?;
    for offset in [
        0x34b, 0x34c, 0x34d, 0x34e, 0x34f, 0x350, 0x384, 0x385, 0x386, 0x387, 0x388,
    ] {
        mem.set_u8(at(offset), 0)?;
    }
    set_half(mem, at(0x38e), 0)?;
    mem.set_u8(at(0x351), 0xff)?;
    for offset in [
        0x354, 0x358, 0x35c, 0x334, 0x338, 0x360, 0x364, 0x368, 0x36c, 0x374, 0x370, 0x378, 0x37c,
    ] {
        mem.set_u32(at(offset), 0)?;
    }
    mem.set_u8(at(0x38c), 0xfe)?;
    mem.set_u32(at(0x380), 0)?;
    cpu.ebx = NONE;
    mem.set_u8(at(0x38b), 0xff)?;
    cpu.edx = 0;
    logic_flags(cpu, 0);
    for start in [0x398, 0x390] {
        cpu.edi = at(start);
        mem.set_u32(cpu.edi, 0)?;
        mem.set_u32(cpu.edi.wrapping_add(4), 0)?;
    }
    mem.set_u32(at(0x3ac), 0)?;
    let flags = mem.u8(at(0x349))? | 1;
    mem.set_u8(at(0x349), flags)?;
    logic_flags(cpu, flags as i8 as u32);
    cpu.ecx = at(0x3d0);
    mem.call(cpu, VEHICLE_PHYSICS_RESET, 0x0eeae1)
}

fn reset_physics(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let base = cpu.esi;
    let at = |offset: u32| base.wrapping_add(offset);
    for offset in [0x3b8, 0x3bc, 0x3c8, 0x3c0, 0x3cc, 0x400] {
        mem.set_u32(at(offset), cpu.ebx)?;
    }
    for offset in (0x404..0x41c).step_by(2) {
        set_half(mem, at(offset), cpu.ebx)?;
    }
    cpu.eax = at(0x41c);
    cpu.ecx = 3;
    while cpu.ecx != 0 {
        set_half(mem, cpu.eax, cpu.ebx)?;
        set_half(mem, cpu.eax.wrapping_add(2), cpu.ebx)?;
        cpu.eax = add(cpu, cpu.eax, 4);
        cpu.ecx = dec(cpu, cpu.ecx);
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

// ---- weapons ----

/// `0x100350`: leave the put-away state (10) of weapon EDX.
fn stop_put_away(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(OBJECTS)?;
    cpu.esi = mem.u32(cpu.esi.wrapping_add(0x44))?;
    cpu.ecx = cpu.edx;
    let slot = index(cpu, cpu.ecx);
    cpu.ecx = object(mem, cpu.esi, slot)?;
    cpu.esi = mem.u32(cpu.ecx.wrapping_add(0x178))?;
    low(&mut cpu.eax, 0);
    sub_flags(cpu, cpu.esi, 0xa, 32);
    let putting_away = cpu.esi == 0xa;
    cpu.esi = pop(cpu, mem)?;
    if !putting_away {
        return mem.ret(cpu, 0);
    }
    push_all(cpu, mem, &[1, 0, cpu.edx])?;
    mem.call(cpu, WEAPON_STATE_SET, 0x100381)
}

fn returns_true(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    low(&mut cpu.eax, 1);
    mem.ret(cpu, 0)
}

/// `0x101980`: set magazine `[esp+4]`'s loaded rounds from CX and its total
/// rounds from `[esp+8]`.
fn set_initial_rounds(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = headers(mem)?;
    let slot = index(cpu, cpu.eax);
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = object(mem, cpu.edx, slot)?;
    cpu.eax = mem.u32(cpu.ebp)?;
    cpu.edx = mem.u32(TAGS)?;
    cpu.eax = (cpu.eax & 0xffff) << 4;
    cpu.edx = definition(mem, cpu.eax, cpu.edx)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = signed_half(mem, cpu.esp.wrapping_add(0xc))?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(cpu.edx.wrapping_add(0x2c4))?;
    cpu.eax = cpu.esi.wrapping_mul(0x5c).wrapping_add(cpu.edi);
    cpu.edi = signed_half(mem, cpu.esp.wrapping_add(0x14))?;
    cpu.eax = signed_half(mem, cpu.eax.wrapping_add(0xa))?;
    let keep = if (cpu.ecx as i16) < 0 { 0 } else { NONE };
    cpu.ecx &= keep;
    cpu.edx = sx(cpu.ecx);
    cpu.edi = cpu.edi.wrapping_sub(cpu.edx);
    cpu.edx = if less(cpu.edi, 0) { 0 } else { NONE };
    cpu.edx &= cpu.edi;
    if (cpu.ecx as i16) <= (cpu.eax as i16) {
        cpu.eax = cpu.ecx;
    }
    cpu.esi <<= 4;
    cpu.esi = add(cpu, cpu.esi, cpu.ebp);
    cpu.edi = pop(cpu, mem)?;
    set_half(mem, cpu.esi.wrapping_add(0x22c), cpu.eax)?;
    set_half(mem, cpu.esi.wrapping_add(0x22a), cpu.edx)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

/// `0x100ea0`: tail into the projectile's time to target for barrel DX.
fn estimate_time_to_target(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = headers(mem)?;
    cpu.xmm[0] = [0; 16];
    let slot = index(cpu, cpu.eax);
    cpu.eax = object(mem, cpu.ecx, slot)?;
    cpu.ecx = mem.u32(cpu.eax)?;
    cpu.eax = mem.u32(TAGS)?;
    cpu.ecx = (cpu.ecx & 0xffff) << 4;
    logic_flags(cpu, sx(cpu.edx));
    cpu.ecx = definition(mem, cpu.ecx, cpu.eax)?;
    if (cpu.edx as i16) < 0 {
        return mem.ret(cpu, 4);
    }
    cpu.eax = sx(cpu.edx);
    let count = mem.u32(cpu.ecx.wrapping_add(0x2d0))?;
    sub_flags(cpu, cpu.eax, count, 32);
    if !less(cpu.eax, count) {
        return mem.ret(cpu, 4);
    }
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x2d4))?;
    cpu.eax = cpu.eax.wrapping_mul(0xec);
    cpu.eax = add(cpu, cpu.eax, cpu.edx);
    cpu.eax = mem.u32(cpu.eax.wrapping_add(0x90))?;
    sub_flags(cpu, cpu.eax, NONE, 32);
    if cpu.eax == NONE {
        return mem.ret(cpu, 4);
    }
    Ok(TransferAbi::jump(PROJECTILE_TIME_TO_TARGET))
}

/// `0x101d20`: AL is whether weapon ECX has no magazines and some barrel
/// ages.
fn is_age_based(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = headers(mem)?;
    let slot = index(cpu, cpu.ecx);
    cpu.ecx = object(mem, cpu.edx, slot)?;
    cpu.edx = mem.u32(cpu.ecx)?;
    cpu.ecx = mem.u32(TAGS)?;
    cpu.edx = (cpu.edx & 0xffff) << 4;
    cpu.ecx = definition(mem, cpu.edx, cpu.ecx)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x2c0))?;
    low(&mut cpu.eax, 0);
    logic_flags(cpu, cpu.edx);
    if cpu.edx == 0 {
        low(&mut cpu.eax, 1);
        return mem.ret(cpu, 0);
    }
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(cpu.ecx.wrapping_add(0x2d0))?;
    cpu.edx = 0;
    logic_flags(cpu, cpu.esi);
    if (cpu.esi as i32) <= 0 {
        cpu.esi = pop(cpu, mem)?;
        return mem.ret(cpu, 0);
    }
    cpu.xmm[0] = [0; 16];
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(cpu.ecx.wrapping_add(0x2d4))?;
    cpu.ecx = 0;
    logic_flags(cpu, 0);
    loop {
        // IMUL supplies the flags visible if the following COMISS traps.
        // The signed 16-bit barrel index times 0xec always fits.
        cpu.ecx = cpu.ecx.wrapping_mul(0xec);
        cpu.eflags &= !0x8d5;
        cpu.eflags_defined = cpu.eflags_defined & !0x8d5 | 0x801;
        let rate = mem.u32(cpu.ecx.wrapping_add(cpu.edi).wrapping_add(0xa8))?;
        load_ss(cpu, 1, rate);
        let Some(above) = comiss(cpu, rate, 0) else {
            cpu.eip = 0x101d8f;
            return Ok(TransferAbi::fault(0));
        };
        if above {
            low(&mut cpu.eax, 1);
            break;
        }
        cpu.edx = inc(cpu, cpu.edx);
        cpu.ecx = sx(cpu.edx);
        sub_flags(cpu, cpu.ecx, cpu.esi, 32);
        if !less(cpu.ecx, cpu.esi) {
            break;
        }
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// `0x1015a0`: stop every reloading magazine of weapon EAX, then reset it.
fn stop_reload(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(OBJECTS)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    cpu.ecx = mem.u32(TAGS)?;
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = cpu.eax;
    let slot = index(cpu, cpu.eax);
    push(cpu, mem, cpu.ebp)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = object(mem, cpu.edx, slot)?;
    cpu.eax = mem.u32(cpu.esi)?;
    cpu.eax = (cpu.eax & 0xffff) << 4;
    cpu.ebp = definition(mem, cpu.eax, cpu.ecx)?;
    cpu.eax = mem.u32(cpu.ebp.wrapping_add(0x2c0))?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = 0;
    logic_flags(cpu, cpu.eax);
    if (cpu.eax as i32) <= 0 {
        return stop_reload_reset(cpu, mem);
    }
    cpu.eax = 0;
    magazines(cpu, mem)
}

/// From `0x1015e0`, magazine EAX (index) on: call out for the first one
/// still reloading.
fn magazines(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    loop {
        cpu.eax <<= 4;
        let magazine = cpu.eax.wrapping_add(cpu.esi).wrapping_add(0x224);
        let state = half(mem, magazine)?;
        sub_flags(cpu, u32::from(state), 1, 16);
        cpu.eax = magazine;
        if state == 1 {
            cpu.edx = signed_half(mem, magazine.wrapping_add(0xc))?;
            cpu.eax = signed_half(mem, magazine.wrapping_add(0xe))?;
            cpu.edx <<= 1;
            sub_flags(cpu, cpu.edx, cpu.eax, 32);
            if less(cpu.edx, cpu.eax) {
                push(cpu, mem, cpu.ebx)?;
                return mem.call(cpu, RELOAD_SOUND_STOP, 0x101609);
            }
        }
        if !next_magazine(cpu, mem)? {
            return stop_reload_reset(cpu, mem);
        }
    }
}

fn next_magazine(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    cpu.ecx = mem.u32(cpu.ebp.wrapping_add(0x2c0))?;
    cpu.edi = cpu.edi.wrapping_add(1);
    cpu.eax = sx(cpu.edi);
    sub_flags(cpu, cpu.eax, cpu.ecx, 32);
    Ok(less(cpu.eax, cpu.ecx))
}

fn stop_reload_reset(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.ebx)?;
    mem.call(cpu, 0x104080, 0x101630)
}

fn stop_reload_resumed(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x101609 => {
            push(cpu, mem, 0)?;
            mem.call(cpu, RELOAD_EFFECT_STOP, 0x101610)
        }
        0x101610 => {
            push_all(cpu, mem, &[cpu.edi, cpu.ebx])?;
            cpu.eax = 5;
            mem.call(cpu, BARREL_STATE_SET, 0x10161c)
        }
        0x10161c => {
            if next_magazine(cpu, mem)? {
                magazines(cpu, mem)
            } else {
                stop_reload_reset(cpu, mem)
            }
        }
        _ => {
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            cpu.ebp = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            mem.ret(cpu, 0)
        }
    }
}

/// `0x104080`: return weapon `[esp+4]`'s triggers and barrels to idle.
fn weapon_reset(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = arg(cpu, mem, 0xc)?;
    push(cpu, mem, cpu.esi)?;
    cpu.eax = cpu.ebp;
    let slot = index(cpu, cpu.eax);
    push(cpu, mem, cpu.edi)?;
    cpu.edi = slot.wrapping_mul(3);
    cpu.eax = mem.u32(OBJECTS)?;
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x44))?;
    cpu.edi <<= 2;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(cpu.edi).wrapping_add(8))?;
    cpu.eax = mem.u32(cpu.edx)?;
    cpu.ecx = mem.u32(TAGS)?;
    cpu.eax = (cpu.eax & 0xffff) << 4;
    cpu.esi = definition(mem, cpu.eax, cpu.ecx)?;
    cpu.eax = mem.u32(cpu.esi.wrapping_add(0x2c8))?;
    cpu.ebx = 0;
    cpu.ecx = 0;
    sub_flags(cpu, cpu.eax, 0, 32);
    if (cpu.eax as i32) > 0 {
        cpu.eax = 0;
        loop {
            cpu.eax = cpu.eax.wrapping_mul(3);
            cpu.eax = cpu
                .edx
                .wrapping_add(cpu.eax.wrapping_mul(4))
                .wrapping_add(0x20c);
            cpu.ecx = cpu.ecx.wrapping_add(1);
            mem.set_u8(cpu.eax, 0)?;
            set_half(mem, cpu.eax.wrapping_add(2), 0)?;
            cpu.eax = sx(cpu.ecx);
            let count = mem.u32(cpu.esi.wrapping_add(0x2c8))?;
            sub_flags(cpu, cpu.eax, count, 32);
            if !less(cpu.eax, count) {
                break;
            }
        }
    }
    let magazines = mem.u32(cpu.esi.wrapping_add(0x2c0))?;
    sub_flags(cpu, magazines, 0, 32);
    if (magazines as i32) > 0 {
        return reset_magazine(cpu, mem);
    }
    reset_state(cpu, mem)
}

fn reset_magazine(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push_all(cpu, mem, &[cpu.ebx, cpu.ebp])?;
    cpu.eax = 0;
    logic_flags(cpu, 0);
    mem.call(cpu, BARREL_STATE_SET, 0x1040f9)
}

fn reset_state(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = mem.u32(OBJECTS)?;
    cpu.eax = mem.u32(cpu.edx.wrapping_add(0x44))?;
    cpu.edi = mem.u32(cpu.eax.wrapping_add(cpu.edi).wrapping_add(8))?;
    cpu.xmm[0] = [0; 16];
    cpu.eax = NONE;
    logic_flags(cpu, NONE);
    set_half(mem, cpu.edi.wrapping_add(0x254), cpu.eax)?;
    set_half(mem, cpu.edi.wrapping_add(0x256), cpu.eax)?;
    mem.set_u32(cpu.edi.wrapping_add(0x250), cpu.eax)?;
    cpu.eax = cpu.ebp;
    mem.set_u32(cpu.edi.wrapping_add(0x258), 0)?;
    mem.call(cpu, WEAPON_DIRTY, 0x10413d)
}

fn weapon_reset_resumed(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x1040f9 {
        cpu.eax = mem.u32(cpu.esi.wrapping_add(0x2c0))?;
        cpu.ebx = cpu.ebx.wrapping_add(1);
        cpu.ecx = sx(cpu.ebx);
        sub_flags(cpu, cpu.ecx, cpu.eax, 32);
        return if less(cpu.ecx, cpu.eax) {
            reset_magazine(cpu, mem)
        } else {
            reset_state(cpu, mem)
        };
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// `0x101490`: start reloading magazine ECX of weapon `[esp+4]`.
fn reload(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = arg(cpu, mem, 0xc)?;
    cpu.eax = cpu.ebp;
    let slot = index(cpu, cpu.eax);
    push(cpu, mem, cpu.esi)?;
    cpu.esi = slot.wrapping_mul(3);
    cpu.eax = mem.u32(OBJECTS)?;
    cpu.edx = mem.u32(cpu.eax.wrapping_add(0x44))?;
    cpu.esi <<= 2;
    cpu.eax = mem.u32(cpu.edx.wrapping_add(cpu.esi).wrapping_add(8))?;
    cpu.edx = mem.u32(cpu.eax)?;
    cpu.eax = mem.u32(TAGS)?;
    cpu.edx = (cpu.edx & 0xffff) << 4;
    low(&mut cpu.ebx, 0);
    logic_flags(cpu, cpu.ecx);
    push(cpu, mem, cpu.edi)?;
    cpu.edi = definition(mem, cpu.edx, cpu.eax)?;
    if less(cpu.ecx, 0) {
        return reload_refused(cpu, mem);
    }
    let count = mem.u32(cpu.edi.wrapping_add(0x2c0))?;
    sub_flags(cpu, cpu.ecx, count, 32);
    if !less(cpu.ecx, count) {
        return reload_refused(cpu, mem);
    }
    push_all(cpu, mem, &[cpu.ecx, cpu.ebp])?;
    mem.call(cpu, WEAPON_CAN_RELOAD, 0x1014e2)
}

fn reload_refused(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    let answer = cpu.ebx as u8;
    low(&mut cpu.eax, answer);
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

fn reload_resumed(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x1014e2 => {
            logic_flags(cpu, cpu.eax as i8 as u32);
            if cpu.eax as u8 == 0 {
                return reload_refused(cpu, mem);
            }
            cpu.eax = cpu.ebp;
            mem.call(cpu, WEAPON_DIRTY, 0x1014f1)
        }
        0x1014f1 => {
            clear_barrels(cpu, mem)?;
            cpu.eax = mem.u32(cpu.edi.wrapping_add(0x2d0))?;
            cpu.ebp = 0;
            logic_flags(cpu, cpu.eax);
            if (cpu.eax as i32) <= 0 {
                return reload_started(cpu, mem);
            }
            stop_barrels(cpu, mem)
        }
        _ => {
            if next_barrel(cpu, mem)? {
                stop_barrels(cpu, mem)
            } else {
                reload_started(cpu, mem)
            }
        }
    }
}

fn clear_barrels(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    cpu.ecx = mem.u32(cpu.edi.wrapping_add(0x2c8))?;
    cpu.ebx = mem.u32(OBJECTS)?;
    cpu.eax = 0;
    logic_flags(cpu, cpu.ecx);
    if (cpu.ecx as i32) <= 0 {
        return Ok(());
    }
    loop {
        cpu.ecx = mem.u32(cpu.ebx.wrapping_add(0x44))?;
        cpu.edx = mem.u32(cpu.esi.wrapping_add(cpu.ecx).wrapping_add(8))?;
        cpu.ecx = sx(cpu.eax).wrapping_mul(3);
        cpu.ecx = cpu.edx.wrapping_add(cpu.ecx.wrapping_mul(4));
        mem.set_u8(cpu.ecx.wrapping_add(0x20c), 0)?;
        set_half(mem, cpu.ecx.wrapping_add(0x20e), 0)?;
        cpu.ecx = mem.u32(cpu.edi.wrapping_add(0x2c8))?;
        cpu.eax = inc(cpu, cpu.eax);
        sub_flags(cpu, cpu.eax, cpu.ecx, 32);
        if !less(cpu.eax, cpu.ecx) {
            return Ok(());
        }
    }
}

/// From `0x101540`, barrel EBP on: call out to stop it unless the weapon's
/// type keeps its barrels running.
fn stop_barrels(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    loop {
        let barrel = cpu.ebp as i16;
        logic_flags(cpu, sx(cpu.ebp));
        if barrel >= 0 {
            sub_flags(cpu, cpu.ebp & 0xffff, 2, 16);
            if barrel < 2 {
                cpu.edx = mem.u32(cpu.ebx.wrapping_add(0x44))?;
                cpu.ecx = mem.u32(cpu.edx.wrapping_add(cpu.esi).wrapping_add(8))?;
                cpu.eax = sx(cpu.ebp).wrapping_mul(0x34);
                cpu.eax = cpu.ecx.wrapping_add(cpu.eax).wrapping_add(0x1a4);
                let state = mem.u8(cpu.eax.wrapping_add(1))?;
                sub_flags(cpu, u32::from(state), 1, 8);
                if state != 1 {
                    let at = cpu.eax.wrapping_add(4);
                    let flags = mem.u8(at)? & !0x40;
                    mem.set_u8(at, flags)?;
                    logic_flags(cpu, flags as i8 as u32);
                }
            }
        }
        let kind = half(mem, cpu.edi.wrapping_add(0x292))?;
        sub_flags(cpu, u32::from(kind), 1, 16);
        if kind != 1 {
            cpu.eax = arg(cpu, mem, 0x14)?;
            push(cpu, mem, cpu.ebp)?;
            return mem.call(cpu, BARREL_STOP, 0x10157d);
        }
        if !next_barrel(cpu, mem)? {
            return reload_started(cpu, mem);
        }
    }
}

fn next_barrel(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    cpu.eax = mem.u32(cpu.edi.wrapping_add(0x2d0))?;
    cpu.ebp = inc(cpu, cpu.ebp);
    sub_flags(cpu, cpu.ebp, cpu.eax, 32);
    Ok(less(cpu.ebp, cpu.eax))
}

fn reload_started(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    low(&mut cpu.eax, 1);
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// `0x101740`: move rounds and the better age from weapon ECX into weapon EAX
/// of the same tag.
fn steal_goodies(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esp = cpu.esp.wrapping_sub(0x1c);
    push(cpu, mem, cpu.ebp)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = cpu.ecx;
    cpu.ecx = mem.u32(OBJECTS)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    cpu.ecx = cpu.eax;
    let slot = index(cpu, cpu.ecx);
    push(cpu, mem, cpu.edi)?;
    cpu.edi = object(mem, cpu.edx, slot)?;
    cpu.ecx = cpu.esi;
    let slot = index(cpu, cpu.ecx);
    cpu.ecx = slot.wrapping_mul(3);
    cpu.ebp = object(mem, cpu.edx, slot)?;
    mem.set_u32(cpu.esp.wrapping_add(0x24), cpu.edi)?;
    mem.set_u32(cpu.esp.wrapping_add(0x20), cpu.ebp)?;
    mem.call(cpu, WEAPON_DIRTY, 0x10177c)
}

fn steal_resumed(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x10177c {
        cpu.eax = cpu.esi;
        return mem.call(cpu, WEAPON_DIRTY, 0x101783);
    }
    cpu.eax = mem.u32(cpu.edi)?;
    let theirs = mem.u32(cpu.ebp)?;
    sub_flags(cpu, cpu.eax, theirs, 32);
    if cpu.eax == theirs {
        steal_rounds(cpu, mem)?;
        let mine = mem.u32(cpu.edi.wrapping_add(0x184))?;
        load_ss(cpu, 0, mine);
        let theirs = mem.u32(cpu.ebp.wrapping_add(0x184))?;
        let Some(above) = comiss(cpu, mine, theirs) else {
            cpu.eip = 0x10187f;
            return Ok(TransferAbi::fault(0));
        };
        if above {
            cpu.eax = mem.u32(cpu.ebp.wrapping_add(0x184))?;
            mem.set_u32(cpu.edi.wrapping_add(0x184), cpu.eax)?;
            mem.set_u32(cpu.ebp.wrapping_add(0x184), mine)?;
        }
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0x1c);
    mem.ret(cpu, 0)
}

/// Fill the taker's loaded then total rounds of each magazine from the
/// other's.
fn steal_rounds(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    cpu.edx = mem.u32(TAGS)?;
    cpu.eax = (cpu.eax & 0xffff) << 4;
    cpu.ecx = definition(mem, cpu.eax, cpu.edx)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x2c0))?;
    cpu.eax = 0;
    sub_flags(cpu, cpu.edx, cpu.eax, 32);
    mem.set_u32(cpu.esp.wrapping_add(0x1c), cpu.ecx)?;
    mem.set_u32(cpu.esp.wrapping_add(0x10), cpu.eax)?;
    if (cpu.edx as i32) <= 0 {
        return Ok(());
    }
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = cpu.ebp.wrapping_add(0x22c);
    cpu.ebp = cpu.ebp.wrapping_sub(cpu.edi);
    mem.set_u32(cpu.esp.wrapping_add(0x10), cpu.eax)?;
    cpu.eax = cpu.edi.wrapping_add(0x22a);
    mem.set_u32(cpu.esp.wrapping_add(0x18), cpu.ebp)?;
    let local = |cpu: &CpuAbi, offset: u32| cpu.esp.wrapping_add(offset);
    loop {
        cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x2c4))?;
        cpu.ecx = mem.u32(local(cpu, 0x10))?;
        let loaded = half(mem, cpu.eax)?;
        low_half(&mut cpu.esi, loaded);
        cpu.edx = cpu.edx.wrapping_add(cpu.ecx);
        let capacity = half(mem, cpu.edx.wrapping_add(0xc))?;
        low_half(&mut cpu.ecx, capacity);
        if (cpu.esi as i16) < (cpu.ecx as i16) {
            let theirs = half(mem, cpu.eax.wrapping_add(cpu.ebp))?;
            low_half(&mut cpu.edi, theirs);
            if (cpu.edi as i16) > 0 {
                cpu.ebp = sx(cpu.esi);
                cpu.ecx = sx(cpu.ecx).wrapping_sub(cpu.ebp);
                cpu.ebp = mem.u32(local(cpu, 0x18))?;
                cpu.edi = sx(cpu.edi);
                if !less(cpu.ecx, cpu.edi) {
                    cpu.ecx = cpu.edi;
                }
                cpu.esi = cpu.esi.wrapping_add(cpu.ecx);
                set_half(mem, cpu.eax, cpu.esi)?;
                let at = cpu.eax.wrapping_add(cpu.ebp);
                let left = half(mem, at)?.wrapping_sub(cpu.ecx as u16);
                set_half(mem, at, u32::from(left))?;
            }
        }
        let total = half(mem, cpu.eax)?;
        low_half(&mut cpu.esi, total);
        let capacity = half(mem, cpu.edx.wrapping_add(0xc))?;
        low_half(&mut cpu.edx, capacity);
        if (cpu.esi as i16) < (cpu.edx as i16) {
            let theirs = half(mem, cpu.ebx)?;
            low_half(&mut cpu.edi, theirs);
            if (cpu.edi as i16) > 0 {
                cpu.ecx = sx(cpu.esi);
                mem.set_u32(local(cpu, 0x1c), cpu.ecx)?;
                cpu.ecx = sx(cpu.edx);
                cpu.edx = mem.u32(local(cpu, 0x1c))?;
                cpu.ecx = cpu.ecx.wrapping_sub(cpu.edx);
                cpu.edx = sx(cpu.edi);
                if !less(cpu.ecx, cpu.edx) {
                    cpu.ecx = cpu.edx;
                }
                cpu.esi = cpu.esi.wrapping_add(cpu.ecx);
                set_half(mem, cpu.eax, cpu.esi)?;
                let left = half(mem, cpu.ebx)?.wrapping_sub(cpu.ecx as u16);
                set_half(mem, cpu.ebx, u32::from(left))?;
            }
        }
        cpu.esi = mem.u32(local(cpu, 0x10))?;
        cpu.edx = mem.u32(local(cpu, 0x14))?;
        cpu.ecx = mem.u32(local(cpu, 0x20))?;
        cpu.esi = cpu.esi.wrapping_add(0x5c);
        cpu.edx = cpu.edx.wrapping_add(1);
        mem.set_u32(local(cpu, 0x10), cpu.esi)?;
        cpu.esi = mem.u32(cpu.ecx.wrapping_add(0x2c0))?;
        cpu.eax = cpu.eax.wrapping_add(0x10);
        cpu.ebx = cpu.ebx.wrapping_add(0x10);
        sub_flags(cpu, cpu.edx, cpu.esi, 32);
        mem.set_u32(local(cpu, 0x14), cpu.edx)?;
        if !less(cpu.edx, cpu.esi) {
            break;
        }
    }
    cpu.ebp = mem.u32(local(cpu, 0x24))?;
    cpu.edi = mem.u32(local(cpu, 0x28))?;
    cpu.ebx = pop(cpu, mem)?;
    Ok(())
}

/// `0x100dd0`: aim weapon ECX's barrel `[esp+4]`; `[esp+0x20]` takes whether
/// the aim was ballistic.
fn aim(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = arg(cpu, mem, 0x28)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = headers(mem)?;
    let slot = index(cpu, cpu.ecx);
    cpu.ecx = object(mem, cpu.esi, slot)?;
    cpu.ecx = mem.u32(cpu.ecx)?;
    cpu.esi = mem.u32(TAGS)?;
    cpu.ecx &= 0xffff;
    push(cpu, mem, cpu.edi)?;
    let barrel = half(mem, cpu.esp.wrapping_add(0x14))?;
    low_half(&mut cpu.edi, barrel);
    cpu.ebx = cpu.eax;
    cpu.ecx <<= 4;
    cpu.esi = definition(mem, cpu.ecx, cpu.esi)?;
    low(&mut cpu.eax, 0);
    logic_flags(cpu, sx(cpu.edi));
    if (barrel as i16) < 0 {
        return aim_refused(cpu, mem);
    }
    cpu.ecx = sx(cpu.edi);
    let count = mem.u32(cpu.esi.wrapping_add(0x2d0))?;
    sub_flags(cpu, cpu.ecx, count, 32);
    if !less(cpu.ecx, count) {
        return aim_refused(cpu, mem);
    }
    cpu.edi = mem.u32(cpu.esi.wrapping_add(0x2d4))?;
    cpu.ecx = cpu.ecx.wrapping_mul(0xec);
    cpu.eax = mem.u32(cpu.ecx.wrapping_add(cpu.edi).wrapping_add(0x90))?;
    cpu.ecx = add(cpu, cpu.ecx, cpu.edi);
    sub_flags(cpu, cpu.eax, NONE, 32);
    if cpu.eax == NONE {
        cpu.eax = arg(cpu, mem, 0x2c)?;
        cpu.ecx = arg(cpu, mem, 0x18)?;
        push(cpu, mem, cpu.eax)?;
        cpu.eax = arg(cpu, mem, 0x20)?;
        push(cpu, mem, cpu.ecx)?;
        cpu.edi = cpu.edx;
        cpu.edx = arg(cpu, mem, 0x30)?;
        push(cpu, mem, 0x3f80_0000)?;
        return mem.call(cpu, PROJECTILE_AIM_BALLISTIC, 0x100e8d);
    }
    cpu.ecx = arg(cpu, mem, 0x28)?;
    push_all(cpu, mem, &[cpu.ebp, cpu.edx])?;
    cpu.edx = arg(cpu, mem, 0x34)?;
    push(cpu, mem, cpu.edx)?;
    cpu.edx = arg(cpu, mem, 0x30)?;
    push_all(cpu, mem, &[cpu.ebx, cpu.ecx])?;
    cpu.ecx = arg(cpu, mem, 0x34)?;
    push(cpu, mem, cpu.edx)?;
    cpu.edx = arg(cpu, mem, 0x34)?;
    push_all(cpu, mem, &[0, cpu.ecx])?;
    cpu.ecx = arg(cpu, mem, 0x38)?;
    push_all(cpu, mem, &[0, cpu.edx, cpu.ecx])?;
    cpu.ecx = 0;
    logic_flags(cpu, 0);
    mem.call(cpu, PROJECTILE_AIM, 0x100e66)
}

fn aim_refused(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0x20)
}

fn aimed(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x100e66 {
        cpu.edi = pop(cpu, mem)?;
        cpu.esi = pop(cpu, mem)?;
        cpu.ebp = pop(cpu, mem)?;
        low(&mut cpu.eax, 1);
        cpu.ebx = pop(cpu, mem)?;
        return mem.ret(cpu, 0x20);
    }
    logic_flags(cpu, cpu.ebp);
    if cpu.ebp != 0 {
        mem.set_u8(cpu.ebp, 1)?;
    }
    aim_refused(cpu, mem)
}

/// `0x0fdad0`: initialise the newly made weapon `[esp+4]`.
fn new_weapon(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.ecx)?;
    cpu.ecx = arg(cpu, mem, 8)?;
    cpu.xmm[0] = [0; 16];
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.ebp)?;
    cpu.eax = cpu.ecx;
    let slot = index(cpu, cpu.eax);
    cpu.ebp = slot.wrapping_mul(3);
    cpu.eax = mem.u32(OBJECTS)?;
    cpu.edx = mem.u32(cpu.eax.wrapping_add(0x44))?;
    push(cpu, mem, cpu.esi)?;
    cpu.ebp <<= 2;
    cpu.esi = mem.u32(cpu.edx.wrapping_add(cpu.ebp).wrapping_add(8))?;
    cpu.eax = mem.u32(cpu.esi)?;
    cpu.edx = mem.u32(TAGS)?;
    push(cpu, mem, cpu.edi)?;
    push(cpu, mem, 1)?;
    cpu.eax = (cpu.eax & 0xffff) << 4;
    cpu.edi = definition(mem, cpu.eax, cpu.edx)?;
    push(cpu, mem, 0)?;
    cpu.ebx = NONE;
    logic_flags(cpu, NONE);
    push(cpu, mem, cpu.ecx)?;
    mem.set_u32(cpu.esp.wrapping_add(0x1c), cpu.ebp)?;
    let at = |offset: u32| cpu.esi.wrapping_add(offset);
    mem.set_u32(at(0x178), 0)?;
    mem.set_u32(at(0x194), cpu.ebx)?;
    mem.set_u32(at(0x244), cpu.ebx)?;
    mem.set_u32(at(0x190), 0)?;
    mem.set_u32(at(0x18c), 0)?;
    mem.call(cpu, WEAPON_STATE_SET, 0x0fdb40)
}

fn new_weapon_state(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = 0;
    logic_flags(cpu, 0);
    let base = cpu.esi;
    let at = |offset: u32| base.wrapping_add(offset);
    mem.set_u32(at(0x194), cpu.ebx)?;
    mem.set_u8(at(0x177), cpu.ebx as u8)?;
    mem.set_u32(at(0x24c), 0)?;
    for offset in [0x173, 0x174, 0x172, 0x171] {
        mem.set_u8(at(offset), 0)?;
    }
    let magazines = mem.u32(cpu.edi.wrapping_add(0x2c0))?;
    sub_flags(cpu, magazines, 0, 32);
    mem.set_u32(cpu.esp.wrapping_add(0x18), 0)?;
    if (magazines as i32) > 0 {
        fill_magazines(cpu, mem)?;
    }
    cpu.eax = mem.u32(cpu.edi.wrapping_add(0x2c8))?;
    cpu.ecx = 0;
    logic_flags(cpu, cpu.eax);
    if (cpu.eax as i32) > 0 {
        cpu.eax = 0;
        loop {
            cpu.eax = cpu.eax.wrapping_mul(3);
            cpu.ecx = cpu.ecx.wrapping_add(1);
            mem.set_u32(at(0x214).wrapping_add(cpu.eax.wrapping_mul(4)), cpu.ebx)?;
            cpu.edx = mem.u32(cpu.edi.wrapping_add(0x2c8))?;
            cpu.eax = sx(cpu.ecx);
            sub_flags(cpu, cpu.eax, cpu.edx, 32);
            if !less(cpu.eax, cpu.edx) {
                break;
            }
        }
    }
    cpu.eax = mem.u32(cpu.edi.wrapping_add(0x2d0))?;
    cpu.ecx = 0;
    logic_flags(cpu, cpu.eax);
    if (cpu.eax as i32) > 0 {
        cpu.eax = 0;
        loop {
            cpu.eax = cpu.eax.wrapping_mul(0x34);
            cpu.eax = cpu.eax.wrapping_add(base).wrapping_add(0x1a4);
            cpu.ecx = cpu.ecx.wrapping_add(1);
            mem.set_u8(cpu.eax, 0x7f)?;
            mem.set_u32(cpu.eax.wrapping_add(0x30), cpu.ebx)?;
            cpu.edx = mem.u32(cpu.edi.wrapping_add(0x2d0))?;
            cpu.eax = sx(cpu.ecx);
            sub_flags(cpu, cpu.eax, cpu.edx, 32);
            if !less(cpu.eax, cpu.edx) {
                break;
            }
        }
    }
    cpu.ecx = mem.u32(OBJECTS)?;
    cpu.xmm[0] = [0; 16];
    set_half(mem, at(0x17e), cpu.ebx)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    cpu.eax = mem.u32(cpu.edx.wrapping_add(cpu.ebp).wrapping_add(8))?;
    cpu.edi = pop(cpu, mem)?;
    set_half(mem, cpu.eax.wrapping_add(0x254), cpu.ebx)?;
    set_half(mem, cpu.eax.wrapping_add(0x256), cpu.ebx)?;
    cpu.esi = pop(cpu, mem)?;
    mem.set_u32(cpu.eax.wrapping_add(0x250), cpu.ebx)?;
    cpu.ebp = pop(cpu, mem)?;
    mem.set_u32(cpu.eax.wrapping_add(0x258), 0)?;
    low(&mut cpu.eax, 1);
    cpu.ebx = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 0xc)
}

/// Each magazine's loaded and total rounds from the definition's defaults.
fn fill_magazines(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    cpu.eax = 0;
    loop {
        cpu.ecx = cpu.eax << 4;
        cpu.eax = cpu.eax.wrapping_mul(0x5c);
        cpu.ebp = cpu.ecx.wrapping_add(cpu.esi).wrapping_add(0x224);
        cpu.eax = cpu.eax.wrapping_add(mem.u32(cpu.edi.wrapping_add(0x2c4))?);
        let total = half(mem, cpu.eax.wrapping_add(6))?;
        low_half(&mut cpu.ecx, total);
        cpu.edx = u32::from(half(mem, cpu.eax.wrapping_add(0xa))?);
        if (cpu.ecx as i16) <= (cpu.edx as i16) {
            cpu.edx = cpu.ecx;
        }
        set_half(mem, cpu.ebp.wrapping_add(8), cpu.edx)?;
        cpu.ecx = signed_half(mem, cpu.eax.wrapping_add(6))?;
        cpu.eax = signed_half(mem, cpu.eax.wrapping_add(0xc))?;
        cpu.edx = sx(cpu.edx);
        cpu.ecx = cpu.ecx.wrapping_sub(cpu.edx);
        if !less(cpu.eax, cpu.ecx) {
            cpu.eax = cpu.ecx;
        }
        set_half(mem, cpu.ebp.wrapping_add(6), cpu.eax)?;
        cpu.eax = mem.u32(cpu.esp.wrapping_add(0x18))?;
        cpu.ecx = mem.u32(cpu.edi.wrapping_add(0x2c0))?;
        cpu.eax = inc(cpu, cpu.eax);
        mem.set_u32(cpu.esp.wrapping_add(0x18), cpu.eax)?;
        cpu.eax = sx(cpu.eax);
        sub_flags(cpu, cpu.eax, cpu.ecx, 32);
        if !less(cpu.eax, cpu.ecx) {
            break;
        }
    }
    cpu.ebp = mem.u32(cpu.esp.wrapping_add(0x10))?;
    Ok(())
}

/// `0x1018b0`: set each magazine's loaded rounds of weapon `[esp+4]` to at
/// most the amounts at `[esp+8]`, and top up its total.
fn set_total_rounds(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.ecx)?;
    cpu.ecx = mem.u32(OBJECTS)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = arg(cpu, mem, 0x14)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = arg(cpu, mem, 0x14)?;
    cpu.eax = cpu.esi;
    let slot = index(cpu, cpu.eax);
    cpu.eax = object(mem, cpu.edx, slot)?;
    cpu.ecx = mem.u32(cpu.eax)?;
    cpu.edx = mem.u32(TAGS)?;
    cpu.ecx = (cpu.ecx & 0xffff) << 4;
    cpu.ebx = definition(mem, cpu.ecx, cpu.edx)?;
    cpu.edx = mem.u32(cpu.ebx.wrapping_add(0x2c0))?;
    cpu.ecx = 0;
    sub_flags(cpu, cpu.edx, cpu.ecx, 32);
    mem.set_u32(cpu.esp.wrapping_add(0xc), cpu.eax)?;
    mem.set_u32(cpu.esp.wrapping_add(0x18), cpu.ecx)?;
    if (cpu.edx as i32) > 0 {
        push(cpu, mem, cpu.edi)?;
        loop {
            cpu.esi = mem.u32(cpu.ebx.wrapping_add(0x2c4))?;
            cpu.edx = (cpu.ecx << 4).wrapping_add(cpu.eax).wrapping_add(0x224);
            cpu.eax = cpu.ecx.wrapping_mul(0x5c).wrapping_add(cpu.esi);
            let loaded = half(mem, cpu.edx.wrapping_add(8))?;
            low_half(&mut cpu.esi, loaded);
            cpu.edi = 0;
            let amount = half(mem, cpu.ebp.wrapping_add(cpu.ecx.wrapping_mul(2)))?;
            low_half(&mut cpu.edi, amount);
            if (cpu.esi as i16) > (cpu.edi as i16) {
                cpu.esi = cpu.edi;
            }
            set_half(mem, cpu.edx.wrapping_add(8), cpu.esi)?;
            cpu.eax = signed_half(mem, cpu.eax.wrapping_add(0xc))?;
            cpu.ecx = signed_half(mem, cpu.ebp.wrapping_add(cpu.ecx.wrapping_mul(2)))?;
            cpu.esi = sx(cpu.esi);
            cpu.ecx = cpu.ecx.wrapping_sub(cpu.esi);
            if !less(cpu.eax, cpu.ecx) {
                cpu.eax = cpu.ecx;
            }
            set_half(mem, cpu.edx.wrapping_add(6), cpu.eax)?;
            cpu.eax = mem.u32(cpu.esp.wrapping_add(0x1c))?;
            cpu.eax = inc(cpu, cpu.eax);
            cpu.ecx = sx(cpu.eax);
            mem.set_u32(cpu.esp.wrapping_add(0x1c), cpu.eax)?;
            let count = mem.u32(cpu.ebx.wrapping_add(0x2c0))?;
            sub_flags(cpu, cpu.ecx, count, 32);
            if !less(cpu.ecx, count) {
                break;
            }
            cpu.eax = mem.u32(cpu.esp.wrapping_add(0x10))?;
        }
        cpu.esi = mem.u32(cpu.esp.wrapping_add(0x18))?;
        cpu.edi = pop(cpu, mem)?;
    }
    cpu.eax = cpu.esi;
    mem.call(cpu, WEAPON_ROUNDS_CHANGED, 0x101968)
}

fn rounds_set(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x101968 {
        cpu.eax = cpu.esi;
        return mem.call(cpu, WEAPON_DIRTY, 0x10196f);
    }
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

/// `0x102a00`: set or clear the held bit of trigger EDX of weapon EAX, by
/// `[esp+4]`.
fn hold_trigger(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    sub_flags(cpu, cpu.eax, NONE, 32);
    if cpu.eax == NONE {
        return mem.ret(cpu, 4);
    }
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(OBJECTS)?;
    cpu.esi = mem.u32(cpu.esi.wrapping_add(0x44))?;
    cpu.ecx = cpu.eax;
    let slot = index(cpu, cpu.ecx);
    logic_flags(cpu, cpu.edx);
    cpu.ecx = object(mem, cpu.esi, slot)?;
    if less(cpu.edx, 0) {
        return trigger_held(0, cpu, mem);
    }
    cpu.esi = mem.u32(cpu.ecx)?;
    cpu.esi = index(cpu, cpu.esi);
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(TAGS)?;
    cpu.esi <<= 4;
    cpu.esi = definition(mem, cpu.esi, cpu.edi)?;
    let count = mem.u32(cpu.esi.wrapping_add(0x2c8))?;
    sub_flags(cpu, cpu.edx, count, 32);
    cpu.edi = pop(cpu, mem)?;
    if !less(cpu.edx, count) {
        return trigger_held(0, cpu, mem);
    }
    cpu.edx = cpu.edx.wrapping_mul(3);
    cpu.ecx = cpu
        .ecx
        .wrapping_add(cpu.edx.wrapping_mul(4))
        .wrapping_add(0x20c);
    let hold = mem.u8(cpu.esp.wrapping_add(8))?;
    low(&mut cpu.edx, hold);
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(4))?;
    let resume = if hold != 0 {
        cpu.edx |= 0x80;
        0x102a64
    } else {
        cpu.edx &= !0x80;
        0x102a76
    };
    logic_flags(cpu, cpu.edx);
    mem.set_u32(cpu.ecx.wrapping_add(4), cpu.edx)?;
    mem.call(cpu, WEAPON_DIRTY, resume)
}

fn trigger_held(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// `0x106030`: AL is whether weapon EAX's holder has the infinite ammo skull,
/// in multiplayer.
fn has_infinite_ammo(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(0x4e6948)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(8))?;
    push(cpu, mem, cpu.ebx)?;
    low(&mut cpu.ebx, 0);
    logic_flags(cpu, 0);
    sub_flags(cpu, cpu.edx, 2, 32);
    if cpu.edx != 2 {
        return ammo_finite(cpu, mem);
    }
    cpu.edx = mem.u32(OBJECTS)?;
    cpu.ecx = mem.u32(cpu.edx.wrapping_add(0x44))?;
    let slot = index(cpu, cpu.eax);
    cpu.eax = object(mem, cpu.ecx, slot)?;
    let held = mem.u8(cpu.eax.wrapping_add(0x12c))? & 1;
    logic_flags(cpu, u32::from(held));
    if held == 0 {
        return ammo_finite(cpu, mem);
    }
    cpu.eax = mem.u32(cpu.eax.wrapping_add(0x154))?;
    sub_flags(cpu, cpu.eax, NONE, 32);
    if cpu.eax == NONE {
        return ammo_finite(cpu, mem);
    }
    let slot = index(cpu, cpu.eax);
    cpu.edx = slot.wrapping_mul(3);
    cpu.ecx = object(mem, cpu.ecx, slot)?;
    cpu.eax = mem.u32(cpu.ecx.wrapping_add(0x13c))?;
    sub_flags(cpu, cpu.eax, NONE, 32);
    if cpu.eax == NONE {
        return ammo_finite(cpu, mem);
    }
    push(cpu, mem, cpu.eax)?;
    mem.call(cpu, PLAYER_HAS_SKULL, 0x106087)
}

fn ammo_finite(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let answer = cpu.ebx as u8;
    low(&mut cpu.eax, answer);
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn skull_answered(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    logic_flags(cpu, cpu.eax as i8 as u32);
    let has = cpu.eax as u8 != 0;
    low(&mut cpu.eax, 1);
    if !has {
        return ammo_finite(cpu, mem);
    }
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

#[rustfmt::skip]
const SITES: &[Site] = &[
    calls(0x0ee910, 153, 0x83dc_92d4_95b3_0e88, place, resume(&[0x0ee924, 0x0ee94a, 0x0ee973, 0x0ee979, 0x0ee99e, 0x0ee9a4], &[OBJECT_TYPE_INITIALIZE, ATTACH_MARKER, VEHICLE_SEAT_RESET, VEHICLE_PLACED], placed)),
    calls(0x0ee9b0, 455, 0x6c90_08a6_1a5d_1d42, reset, resume(&[0x0eeae1], &[VEHICLE_PHYSICS_RESET], reset_physics)),
    calls(0x0eeb80, 261, 0x7764_53b1_4253_58db, new_vehicle, resume(&[0x0eebfa, 0x0eec0b, 0x0eec41, 0x0eec53, 0x0eec7c], &[0x0ee9b0, VEHICLE_ATTACH_PHYSICS, ATTACH_MARKER, VEHICLE_SEAT_RESET], new_vehicle_resumed)),
    leaf(0x0f0f90, 54, 0x44e1_6837_2e10_cd8b, causes_collision_damage),
    leaf(0x0f12e0, 58, 0x403a_f354_d848_a22a, can_be_teleported),
    calls(0x0f47d0, 48, 0x6293_cea8_5047_1a88, start_trick, resume(&[0x0f47fc], &[TRICK_STARTED], trick_started)),
    leaf(0x0f5d10, 81, 0xdfd3_8198_829d_9dc4, reserve_seat),
    calls(0x0fdad0, 411, 0x4f40_6f36_41da_5416, new_weapon, resume(&[0x0fdb40], &[WEAPON_STATE_SET], new_weapon_state)),
    calls(0x100350, 52, 0x409a_9800_1f0b_0f6b, stop_put_away, resume(&[0x100381], &[WEAPON_STATE_SET], returns_true)),
    calls(0x100dd0, 204, 0xe0c1_c457_b5d1_8da6, aim, resume(&[0x100e66, 0x100e8d], &[PROJECTILE_AIM, PROJECTILE_AIM_BALLISTIC], aimed)),
    leaf(0x100ea0, 93, 0x29d7_5d30_e6c8_bd81, estimate_time_to_target),
    calls(0x101490, 266, 0x2b71_8195_f0bc_43cc, reload, resume(&[0x1014e2, 0x1014f1, 0x10157d], &[WEAPON_CAN_RELOAD, WEAPON_DIRTY, BARREL_STOP], reload_resumed)),
    calls(0x1015a0, 149, 0x1792_abf1_3ad4_d41d, stop_reload, resume(&[0x101609, 0x101610, 0x10161c, 0x101630], &[RELOAD_SOUND_STOP, RELOAD_EFFECT_STOP, BARREL_STATE_SET, 0x104080], stop_reload_resumed)),
    calls(0x101740, 355, 0x08c0_5c52_dd3e_1620, steal_goodies, resume(&[0x10177c, 0x101783], &[WEAPON_DIRTY], steal_resumed)),
    calls(0x1018b0, 198, 0x6742_1383_8cdd_8716, set_total_rounds, resume(&[0x101968, 0x10196f], &[WEAPON_ROUNDS_CHANGED, WEAPON_DIRTY], rounds_set)),
    leaf(0x101980, 130, 0x87fa_cb64_9d7a_9497, set_initial_rounds),
    leaf(0x101d20, 132, 0x6858_6c39_761e_a59a, is_age_based),
    calls(0x102a00, 122, 0xa485_ecb0_0463_3ccc, hold_trigger, resume(&[0x102a64, 0x102a76], &[WEAPON_DIRTY], trigger_held)),
    calls(0x104080, 196, 0x4f90_36e5_a5ad_f932, weapon_reset, resume(&[0x1040f9, 0x10413d], &[BARREL_STATE_SET, WEAPON_DIRTY], weapon_reset_resumed)),
    calls(0x106030, 97, 0xbd00_f175_af3a_6c92, has_infinite_ammo, resume(&[0x106087], &[PLAYER_HAS_SKULL], skull_answered)),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

/// The callees the lift must keep. `0x0ee9b0` and `0x104080` are also
/// entries, reached from the other methods here.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    SITES
        .iter()
        .filter_map(|s| s.resume.as_ref())
        .flat_map(|r| r.targets.iter().copied())
        .chain([PROJECTILE_TIME_TO_TARGET])
}

/// Only COMISS returns a fault without an event. Record it after releasing guest memory.
fn finish(cpu: &CpuAbi, ctx: &mut ExecCtx, transfer: TransferAbi) -> Step {
    if transfer != TransferAbi::fault(0) {
        return Ok(transfer);
    }
    let pc = cpu.eip;
    Ok(TransferAbi::fault(ctx.emit(
        runtime::Event::GuestException {
            pc,
            saved_eip: pc,
            exception: GuestException::SimdException,
            backtrace: ctx.backtrace(pc),
        },
    )))
}

fn register(dispatch: &mut Dispatch, site: &'static Site) {
    let entry = site.entry;
    dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
        let transfer = (site.run)(cpu, &mut ctx.memory())?;
        finish(cpu, ctx, transfer)
    });
    if let Some(resume) = &site.resume {
        dispatch.implement_resumes(entry, resume.pcs, move |cpu, ctx, pc| {
            let transfer = (resume.run)(pc, cpu, &mut ctx.memory())?;
            finish(cpu, ctx, transfer)
        });
    }
    dispatch.mark_context_only(entry);
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown vehicle or weapon method at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site
                    .resume
                    .iter()
                    .flat_map(|r| r.pcs)
                    .any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate vehicle or weapon method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, site.len)?) == site.hash,
            "unexpected vehicle or weapon method at {entry:#x}"
        );
        register(dispatch, site);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
