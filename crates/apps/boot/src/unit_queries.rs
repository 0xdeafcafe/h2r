//! Retail's small unit queries and field updates (`units`), each a function
//! over the object table. Registers, flags, stack spills and guest memory
//! are left as retail leaves them; a callee stays one guest call. A site
//! binds only the whole retail body, by length and hash.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{fnv32 as fnv1a, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use runtime::{
    CpuAbi, Dispatch, Guest, GuestFault, TransferAbi,
    guest::{Access, FaultReason},
};
use xbe::Xbe;

#[cfg(test)]
mod tests;

pub(crate) const FEATURE: &str = "host:unit_query";
pub(crate) const NAME: &str = "Unit query";

/// The object table; its `+44` the headers, 12 bytes each, `+8` the body.
const OBJECTS: u32 = 0x4e_0300;
/// The tag instances, 16 bytes each, `+8` the definition.
const TAGS: u32 = 0x4e_3b44;
const GAME_GLOBALS: u32 = 0x4e_6948;
/// Holds a pointer to the zero vector.
const ZERO_VECTOR: u32 = 0x46_87a8;
/// The five animation states that are entering a seat.
const ENTERING_STATES: std::ops::Range<u32> = 0x46_7430..0x46_7444;
const NONE: u32 = u32::MAX;
/// A handle's slot is 16 bits, so a chain of more links than this repeats a
/// body: a cycle, which retail would spin on and a host must not.
const MAXIMUM_LINKS: u32 = 0x1_0000;

const OBJECT_MARKER: u32 = 0x0b_8d30;
const OBJECT_WAKE: u32 = 0x0b_58c0;
const OBJECT_TRY_AND_GET: u32 = 0x0b_adc0;
const PASSENGERS_NEW: u32 = 0x0d_0620;
const PASSENGERS_NEXT: u32 = 0x0d_0690;
const ACCELERATION_ORIGIN: u32 = 0x0d_1080;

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
    target_list: &'static [u32],
}

const fn site(entry: u32, len: u32, hash: u32, run: Run) -> Site {
    Site {
        entry,
        len,
        hash,
        run,
        resume: None,
        target_list: &[],
    }
}

impl Site {
    const fn calling(
        mut self,
        targets: &'static [u32],
        resumes: &'static [u32],
        resume: Resume,
    ) -> Self {
        self.target_list = targets;
        self.resume = Some((resumes, resume));
        self
    }
}

// In address order.
#[rustfmt::skip]
static SITES: &[Site] = &[
    site(0x0c6ef0, 143, 0x5f44_6287, control_clear),
    site(0x0c6f80, 44, 0x1bf3_1aa7, persistent_control),
    site(0x0c7070, 62, 0xfa5e_e3ac, is_in_entering_state),
    site(0x0c7100, 84, 0xd056_69c4, ultimate_weapon_control_unit),
    site(0x0c8860, 30, 0xfd6f_f3bd, zoom_level),
    site(0x0c8f60, 93, 0x93e6_bad7, seat_occupant),
    site(0x0c8fc0, 122, 0x39f3_eb75, current_seat),
    site(0x0c9200, 185, 0xfb62_4ef5, seat_is_being_boarded)
        .calling(&[PASSENGERS_NEW, PASSENGERS_NEXT], &[0x0c9247, 0x0c924e, 0x0c929d], seat_is_being_boarded_resume),
    site(0x0caf60, 48, 0xaede_0bdf, head_position).calling(&[OBJECT_MARKER], &[0x0caf77], position_resume),
    site(0x0caf90, 48, 0xf4b3_9917, body_position).calling(&[OBJECT_MARKER], &[0x0cafa7], position_resume),
    site(0x0cb430, 204, 0xa0db_4598, interface_state),
    site(0x0cb6d0, 257, 0xc3ec_9310, aiming_unit).calling(&[OBJECT_TRY_AND_GET], &[0x0cb76d], aiming_unit_resume),
    site(0x0cb7e0, 45, 0x3cf8_f693, aiming_vector),
    site(0x0cbd50, 44, 0x546a_7dea, inventory_weapon),
    site(0x0cbe60, 92, 0x4c41_afd0, backpack_weapon),
    site(0x0cc380, 59, 0x14c5_5825, driven_by_ai),
    site(0x0cc3c0, 67, 0xda1a_f80b, is_hard_pinging),
    site(0x0cc410, 77, 0x8d3e_3168, is_dying),
    site(0x0cc750, 84, 0xa862_667b, seat_is_driver),
    site(0x0cc7b0, 84, 0x68b2_57ca, seat_is_gunner),
    site(0x0cccd0, 77, 0x5947_70d2, add_grenades),
    site(0x0cd5c0, 85, 0xd9a3_4f63, has_weapon_definition),
    site(0x0cd620, 50, 0xb940_faec, first_free_weapon),
    site(0x0cd660, 49, 0x4547_baa5, is_dual_wielding),
    site(0x0cdff0, 44, 0x2ce3_1418, grenade_count),
    site(0x0ce020, 30, 0x8ca4_c571, grenade_type),
    site(0x0cea00, 104, 0x7b36_b0b4, cycle_weapon_set).calling(&[OBJECT_WAKE], &[0x0cea67], return_resume),
    site(0x0ceea0, 50, 0x0cd9_ab5c, deleted_player),
    site(0x0cfe40, 113, 0x41d3_0100, must_be_readied_weapon),
    site(0x0d0590, 44, 0xea46_b061, passengers_new),
    site(0x0d05c0, 92, 0x3a05_a459, passengers_next),
    site(0x0d0930, 73, 0x987f_5ec1, set_aiming_vector),
    site(0x0d0980, 56, 0x3093_010b, detach_simulation_entity),
    site(0x0d0b70, 154, 0x678d_66ce, set_weapon_state),
    site(0x0d0dc0, 52, 0x1c88_aae8, sound_ending),
    site(0x0d1000, 121, 0x42d9_aa8a, reset_acceleration).calling(&[ACCELERATION_ORIGIN], &[0x0d102b], reset_acceleration_resume),
];

// The status flags an instruction leaves; an undefined one reads clear.

const CF: u32 = 1;
const PF: u32 = 4;
const AF: u32 = 0x10;
const ZF: u32 = 0x40;
const SF: u32 = 0x80;
const DF: u32 = 0x400;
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
    let v = v << (32 - bits);
    when(v == 0, ZF)
        | when(v >> 31 != 0, SF)
        | when(((v >> (32 - bits)) as u8).count_ones() % 2 == 0, PF)
}

/// `and`, `or`, `xor`, `test`.
fn logic(cpu: &mut CpuAbi, result: u32, bits: u32) -> u32 {
    flags(cpu, CF | PF | ZF | SF | OF, szp(result, bits), AF);
    result
}

/// `cmp`/`sub` of the low `bits`.
fn cmp(cpu: &mut CpuAbi, a: u32, b: u32, bits: u32) {
    let (x, y) = (a << (32 - bits), b << (32 - bits));
    let r = x.wrapping_sub(y);
    let set = szp(r >> (32 - bits), bits)
        | when(x < y, CF)
        | when(((x ^ y) & (x ^ r)) >> 31 != 0, OF)
        | when((a ^ b ^ a.wrapping_sub(b)) & 0x10 != 0, AF);
    flags(cpu, CF | PF | AF | ZF | SF | OF, set, 0);
}

fn add(cpu: &mut CpuAbi, a: u32, b: u32, bits: u32) -> u32 {
    let (x, y) = (a << (32 - bits), b << (32 - bits));
    let (r, carry) = x.overflowing_add(y);
    let set = szp(r >> (32 - bits), bits)
        | when(carry, CF)
        | when(((x ^ r) & (y ^ r)) >> 31 != 0, OF)
        | when((a ^ b ^ a.wrapping_add(b)) & 0x10 != 0, AF);
    flags(cpu, CF | PF | AF | ZF | SF | OF, set, 0);
    a.wrapping_add(b)
}

/// A 32-bit `shl` or `shr`; a count of 0 changes no flag.
fn shift(cpu: &mut CpuAbi, a: u32, count: u32, left: bool) -> u32 {
    let count = count & 31;
    if count == 0 {
        return a;
    }
    let (r, carry) = if left {
        (a << count, a >> (32 - count) & 1)
    } else {
        (a >> count, a >> (count - 1) & 1)
    };
    let set = szp(r, 32) | carry;
    if count == 1 {
        let over = if left { r >> 31 ^ carry } else { a >> 31 };
        flags(cpu, CF | PF | ZF | SF | OF, set | when(over != 0, OF), AF);
    } else {
        flags(cpu, CF | PF | ZF | SF, set, AF | OF);
    }
    r
}

/// `imul r32, r32, imm`.
fn imul(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    let wide = i64::from(a as i32) * i64::from(b as i32);
    let over = i64::from(wide as i32) != wide;
    flags(cpu, CF | OF, when(over, CF | OF), SF | ZF | AF | PF);
    wide as u32
}

fn sx8(v: u8) -> u32 {
    v as i8 as u32
}

fn sx16(v: u16) -> u32 {
    v as i16 as u32
}

fn low16(old: u32, v: u32) -> u32 {
    old & !0xffff | v & 0xffff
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

/// Spends one of `links` on the guest link at `at`; a cycle runs out and
/// faults there.
fn follow(links: &mut std::ops::Range<u32>, at: u32) -> Result<(), GuestFault> {
    links.next().map(drop).ok_or(GuestFault {
        addr: at,
        len: 4,
        access: Access::Read,
        reason: FaultReason::InvalidOperation,
    })
}

/// The object table and its headers.
fn objects(mem: &Guest) -> Result<(u32, u32), GuestFault> {
    let table = mem.u32(OBJECTS)?;
    Ok((table, mem.u32(table.wrapping_add(0x44))?))
}

/// `and h, 0ffffh; lea h, [h+h*2]`.
fn slot3(cpu: &mut CpuAbi, handle: u32) -> u32 {
    logic(cpu, handle & 0xffff, 32) * 3
}

/// The body of the header at `slot3 * 4`.
fn body_of(mem: &Guest, headers: u32, slot3: u32) -> Result<u32, GuestFault> {
    mem.u32(headers.wrapping_add(slot3.wrapping_mul(4)).wrapping_add(8))
}

/// The definition of the tag a body starts with, the tags in hand.
fn definition(mem: &Guest, tags: u32, tag: u32) -> Result<u32, GuestFault> {
    mem.u32(tags.wrapping_add((tag & 0xffff) << 4).wrapping_add(8))
}

/// Write `values` as pushes below `esp`; they are popped again unchanged.
fn spill(mem: &mut Guest, esp: u32, values: &[u32]) -> Result<(), GuestFault> {
    for (i, &v) in values.iter().enumerate() {
        mem.set_u32(esp.wrapping_sub(4 + 4 * i as u32), v)?;
    }
    Ok(())
}

fn copy_words(mem: &mut Guest, from: u32, to: u32, words: u32) -> Result<u32, GuestFault> {
    let mut last = 0;
    for i in 0..words {
        last = mem.u32(from.wrapping_add(4 * i))?;
        mem.set_u32(to.wrapping_add(4 * i), last)?;
    }
    Ok(last)
}

fn control_clear(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    spill(mem, cpu.esp, &[cpu.ebx, cpu.ebp, cpu.edi])?;
    let at = cpu.edx;
    let step = if cpu.eflags & DF != 0 {
        -4i32 as u32
    } else {
        4
    };
    for i in 0..0x1f {
        mem.set_u32(at.wrapping_add(step.wrapping_mul(i)), 0)?;
    }
    set_u16(mem, at.wrapping_add(4), 0)?;
    let zero = mem.u32(ZERO_VECTOR)?;
    mem.set_u32(at, 0x0600_0086)?;
    cpu.ecx = logic(cpu, NONE, 32);
    set_u16(mem, at.wrapping_add(6), NONE)?;
    mem.set_u8(at.wrapping_add(8), 0xff)?;
    mem.set_u8(at.wrapping_add(9), 0xff)?;
    set_u16(mem, at.wrapping_add(0xa), NONE)?;
    set_u16(mem, at.wrapping_add(0xc), NONE)?;
    copy_words(mem, zero, at.wrapping_add(0x28), 3)?;
    copy_words(mem, zero, at.wrapping_add(0x34), 3)?;
    cpu.eax = copy_words(mem, zero, at.wrapping_add(0x40), 3)?;
    cpu.xmm[0] = [0; 16];
    mem.set_u32(at.wrapping_add(0x74), 0)?;
    mem.set_u32(at.wrapping_add(0x78), 0)?;
    for off in [0x58, 0x5c, 0x60] {
        mem.set_u32(at.wrapping_add(off), NONE)?;
    }
    set_u16(mem, at.wrapping_add(0x70), 0)?;
    mem.ret(cpu, 0)
}

fn persistent_control(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let (_, data) = objects(mem)?;
    cpu.ecx = mem.u32(cpu.esp.wrapping_add(4))?;
    let slot = slot3(cpu, cpu.eax);
    cpu.eax = body_of(mem, data, slot)?;
    cpu.edx = mem.u32(cpu.esp.wrapping_add(8))?;
    mem.set_u32(cpu.eax.wrapping_add(0x1ec), cpu.ecx)?;
    mem.set_u32(cpu.eax.wrapping_add(0x1f0), cpu.edx)?;
    mem.ret(cpu, 8)
}

fn is_in_entering_state(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let (_, data) = objects(mem)?;
    cpu.eax = low8(cpu.eax, 0);
    let slot = slot3(cpu, cpu.ecx);
    let body = body_of(mem, data, slot)?;
    let animation = sx16(u16_at(mem, body.wrapping_add(0x12a))?);
    cpu.ecx = mem.u32(animation.wrapping_add(body).wrapping_add(0x7c))?;
    cpu.edx = ENTERING_STATES.start;
    loop {
        cmp(cpu, cpu.edx, ENTERING_STATES.end, 32);
        if cpu.edx as i32 >= ENTERING_STATES.end as i32 {
            break;
        }
        if mem.u32(cpu.edx)? == cpu.ecx {
            cpu.eax = low8(cpu.eax, 1);
        }
        cpu.edx += 4;
        if logic(cpu, cpu.eax & 0xff, 8) != 0 {
            break;
        }
    }
    mem.ret(cpu, 0)
}

fn ultimate_weapon_control_unit(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let (_, data) = objects(mem)?;
    cpu.edx = data;
    let slot = slot3(cpu, cpu.ecx);
    cpu.ecx = body_of(mem, data, slot)?.wrapping_add(0x24c);
    spill(mem, cpu.esp, &[cpu.esi])?;
    let mut next = mem.u32(cpu.ecx)?;
    cpu.eax = NONE;
    let mut links = 0..MAXIMUM_LINKS;
    while next != NONE {
        follow(&mut links, cpu.ecx)?;
        cpu.eax = mem.u32(cpu.ecx)?;
        let body = body_of(mem, data, (cpu.eax & 0xffff) * 3)?;
        next = mem.u32(body.wrapping_add(0x24c))?;
        cpu.ecx = body.wrapping_add(0x24c);
    }
    cmp(cpu, next, NONE, 32);
    mem.ret(cpu, 0)
}

/// `movsx ax, byte [body+offset]` of the unit in `eax`.
fn unit_byte(cpu: &mut CpuAbi, mem: &mut Guest, offset: u32) -> Exit {
    let (table, data) = objects(mem)?;
    (cpu.ecx, cpu.edx) = (table, data);
    cpu.eax = slot3(cpu, cpu.eax);
    cpu.eax = body_of(mem, data, cpu.eax)?;
    let v = sx8(mem.u8(cpu.eax.wrapping_add(offset))?);
    cpu.eax = low16(cpu.eax, v);
    mem.ret(cpu, 0)
}

fn zoom_level(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    unit_byte(cpu, mem, 0x240)
}

fn grenade_type(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    unit_byte(cpu, mem, 0x23c)
}

/// The seat (`bp`, stack 0) of the first child of the unit that sits in it.
fn seat_occupant(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let table = mem.u32(OBJECTS)?;
    cpu.ecx = table;
    logic(cpu, cpu.eax & 0xffff, 32);
    let esp = cpu.esp;
    spill(mem, esp, &[cpu.ebp, cpu.edi])?;
    let seat = u32::from(u16_at(mem, esp.wrapping_add(4))?);
    let data = mem.u32(table.wrapping_add(0x44))?;
    cpu.edx = (cpu.eax & 0xffff) * 3;
    cpu.eax = body_of(mem, data, cpu.edx)?;
    cpu.eax = mem.u32(cpu.eax.wrapping_add(0x10))?;
    cmp(cpu, cpu.eax, NONE, 32);
    if cpu.eax != NONE {
        mem.set_u32(esp.wrapping_sub(12), cpu.esi)?;
        let mut links = 0..MAXIMUM_LINKS;
        loop {
            let slot = slot3(cpu, cpu.eax);
            let body = body_of(mem, data, slot)?;
            let kind = mem.u8(body.wrapping_add(0xaa))?;
            cpu.ecx = low8(slot, u32::from(kind));
            cpu.edx = shift(cpu, 1, u32::from(kind), true);
            if logic(cpu, cpu.edx & 3, 8) != 0 {
                let sits = u32::from(u16_at(mem, body.wrapping_add(0x1fc))?);
                cmp(cpu, sits, seat, 16);
                if sits == seat {
                    break;
                }
            }
            follow(&mut links, body.wrapping_add(0xc))?;
            cpu.eax = mem.u32(body.wrapping_add(0xc))?;
            cmp(cpu, cpu.eax, NONE, 32);
            if cpu.eax == NONE {
                break;
            }
        }
    }
    mem.ret(cpu, 4)
}

/// The definition's seat record the unit occupies, or 0.
fn current_seat(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let (table, data) = objects(mem)?;
    (cpu.eax, cpu.edx) = (table, data);
    let esp = cpu.esp;
    cpu.ecx = slot3(cpu, cpu.ecx);
    spill(mem, esp, &[cpu.esi])?;
    let body = body_of(mem, data, cpu.ecx)?;
    cpu.ecx = mem.u32(body.wrapping_add(0x14))?;
    mem.set_u32(esp.wrapping_sub(8), cpu.edi)?;
    logic(cpu, 0, 32);
    cmp(cpu, cpu.ecx, NONE, 32);
    if cpu.ecx != NONE {
        let seat = u16_at(mem, body.wrapping_add(0x1fc))?;
        cmp(cpu, u32::from(seat), 0xffff, 16);
        if seat != 0xffff {
            cpu.ecx = logic(cpu, cpu.ecx & 0xffff, 32);
            cpu.edx = body_of(mem, data, cpu.ecx * 3)?;
            let kind = u32::from(mem.u8(cpu.edx.wrapping_add(0xaa))?);
            cpu.ecx = low8(cpu.ecx, kind);
            cpu.eax = shift(cpu, 1, kind, true);
            if logic(cpu, cpu.eax & 3, 8) != 0 {
                let tag = mem.u32(cpu.edx)?;
                let tags = mem.u32(TAGS)?;
                cpu.ecx = definition(mem, tags, tag)?;
                cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x1cc))?;
                let record = sx16(seat).wrapping_mul(0xb0);
                cpu.eax = add(cpu, record, cpu.edx, 32);
                return mem.ret(cpu, 0);
            }
        }
    }
    cpu.eax = 0;
    mem.ret(cpu, 0)
}

/// Walks the unit's passengers for one entering seat `stack 0`. The answer
/// byte lives in the argument's slot, the iterator below the saved registers.
fn seat_is_being_boarded(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let entry = cpu.esp;
    cpu.esp = entry.wrapping_sub(0x18);
    let (table, data) = objects(mem)?;
    cpu.ecx = table;
    let slot = slot3(cpu, cpu.edi);
    let body = body_of(mem, data, slot)?;
    let tag = mem.u32(body)?;
    cpu.edx = mem.u32(TAGS)?;
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = low16(cpu.ebp, u32::from(u16_at(mem, entry.wrapping_add(4))?));
    cpu.ecx = shift(cpu, tag & 0xffff, 4, true);
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(cpu.ecx.wrapping_add(cpu.edx).wrapping_add(8))?;
    cpu.eax = cpu.edi;
    cpu.ebx = cpu.esp.wrapping_add(0xc);
    mem.set_u8(cpu.esp.wrapping_add(0x28), 0)?;
    mem.call(cpu, PASSENGERS_NEW, 0x0c9247)
}

fn seat_is_being_boarded_resume(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    let answer = cpu.esp.wrapping_add(0x28);
    if pc == 0x0c9247 {
        cpu.edx = cpu.ebx;
        return mem.call(cpu, PASSENGERS_NEXT, 0x0c924e);
    }
    if logic(cpu, cpu.eax & 0xff, 8) == 0 {
        if pc == 0x0c924e {
            cpu.eax = low8(cpu.eax, u32::from(mem.u8(answer)?));
            return finish_boarding(cpu, mem);
        }
    } else {
        cpu.ebx = low8(cpu.ebx, u32::from(mem.u8(answer)?));
        if logic(cpu, cpu.ebx & 0xff, 8) == 0 {
            let unit = mem.u32(cpu.esp.wrapping_add(0x18))?;
            cmp(cpu, unit, cpu.edi, 32);
            if unit == cpu.edi {
                check_boarding_seat(cpu, mem, answer)?;
            }
            cpu.edx = cpu.esp.wrapping_add(0xc);
            return mem.call(cpu, PASSENGERS_NEXT, 0x0c929d);
        }
    }
    cpu.eax = low8(cpu.eax, cpu.ebx);
    finish_boarding(cpu, mem)
}

/// The passenger sits in the unit itself: is its seat record an entering one
/// for the seat asked about (`bp`)?
fn check_boarding_seat(cpu: &mut CpuAbi, mem: &mut Guest, answer: u32) -> Result<(), GuestFault> {
    cpu.eax = mem.u32(cpu.esp.wrapping_add(0x20))?;
    cmp(cpu, cpu.eax, 0xffff, 16);
    if cpu.eax as u16 == 0xffff {
        return Ok(());
    }
    cpu.ecx = mem.u32(cpu.esi.wrapping_add(0x1cc))?;
    cpu.eax = imul(cpu, sx16(cpu.eax as u16), 0xb0);
    cpu.eax = add(cpu, cpu.eax, cpu.ecx, 32);
    cpu.ecx = mem.u32(cpu.eax)?;
    cpu.ecx = shift(cpu, cpu.ecx, 0xb, false);
    if logic(cpu, cpu.ecx & 1, 8) == 0 {
        return Ok(());
    }
    let seat = u32::from(u16_at(mem, cpu.eax.wrapping_add(0x3e))?);
    cmp(cpu, seat, cpu.ebp, 16);
    if seat == cpu.ebp & 0xffff {
        mem.set_u8(answer, 1)?;
        cpu.ebx = low8(cpu.ebx, u32::from(mem.u8(answer)?));
    }
    Ok(())
}

fn finish_boarding(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0x18, 32);
    mem.ret(cpu, 4)
}

/// The position of the unit's marker `marker`, through `b8d30`.
fn marker_position(cpu: &mut CpuAbi, mem: &mut Guest, marker: u32, resume: u32) -> Exit {
    cpu.esp = cpu.esp.wrapping_sub(0x70);
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, 1)?;
    push(cpu, mem, marker)?;
    push(cpu, mem, cpu.eax)?;
    cpu.ecx = low8(cpu.ecx, 0);
    logic(cpu, 0, 8);
    cpu.ebx = cpu.esp.wrapping_add(0x10);
    mem.call(cpu, OBJECT_MARKER, resume)
}

fn head_position(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    marker_position(cpu, mem, 0x0400_0095, 0x0caf77)
}

fn body_position(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    marker_position(cpu, mem, 0x0400_00bd, 0x0cafa7)
}

fn position_resume(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    cpu.ecx = mem.u32(cpu.esp.wrapping_add(0x64))?;
    cpu.edx = mem.u32(cpu.esp.wrapping_add(0x68))?;
    cpu.eax = mem.u32(cpu.esp.wrapping_add(0x6c))?;
    mem.set_u32(cpu.esi, cpu.ecx)?;
    mem.set_u32(cpu.esi.wrapping_add(4), cpu.edx)?;
    mem.set_u32(cpu.esi.wrapping_add(8), cpu.eax)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0x70, 32);
    mem.ret(cpu, 0)
}

/// Fills the 12 bytes at `edi`: dual wielding and whether the seat shows the
/// HUD.
fn interface_state(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let esp = cpu.esp;
    let out = cpu.edi;
    spill(mem, esp, &[cpu.ebp])?;
    logic(cpu, cpu.eax & 0xffff, 32);
    mem.set_u32(esp.wrapping_sub(8), cpu.esi)?;
    let (table, data) = objects(mem)?;
    cpu.eax = shift(cpu, (cpu.eax & 0xffff) * 3, 2, true);
    let slot = cpu.eax.wrapping_add(8);
    let unit = mem.u32(data.wrapping_add(slot))?;
    logic(cpu, 0, 32);
    cpu.ecx = out;
    for off in [0, 4, 8] {
        mem.set_u32(out.wrapping_add(off), 0)?;
    }
    let data = mem.u32(table.wrapping_add(0x44))?;
    cpu.ecx = mem.u32(data.wrapping_add(slot))?;
    let current = sx8(mem.u8(cpu.ecx.wrapping_add(0x212))?);
    cpu.edx = low16(data, current);
    cmp(cpu, cpu.edx, 0xffff, 16);
    if current != NONE {
        cpu.edx = current;
        let weapon = mem.u32(
            cpu.ecx
                .wrapping_add(current.wrapping_mul(4))
                .wrapping_add(0x218),
        )?;
        cmp(cpu, weapon, NONE, 32);
        if weapon != NONE {
            cpu.ecx = mem.u32(table.wrapping_add(0x44))?;
            cpu.eax = mem.u32(cpu.ecx.wrapping_add(slot))?;
            let dual = sx8(mem.u8(cpu.eax.wrapping_add(0x213))?);
            cpu.ecx = low16(cpu.ecx, dual);
            cmp(cpu, cpu.ecx, 0xffff, 16);
            let mut held = false;
            if dual != NONE {
                cpu.edx = dual;
                let weapon = mem.u32(
                    cpu.eax
                        .wrapping_add(dual.wrapping_mul(4))
                        .wrapping_add(0x218),
                )?;
                cmp(cpu, weapon, NONE, 32);
                held = weapon != NONE;
            }
            mem.set_u8(out.wrapping_add(if held { 9 } else { 8 }), 1)?;
        }
    }
    cpu.eax = mem.u32(unit.wrapping_add(0x14))?;
    cmp(cpu, cpu.eax, NONE, 32);
    if cpu.eax != NONE {
        let seat = u16_at(mem, unit.wrapping_add(0x1fc))?;
        cpu.ecx = low16(cpu.ecx, u32::from(seat));
        cmp(cpu, cpu.ecx, 0xffff, 16);
        if seat != 0xffff {
            let data = mem.u32(table.wrapping_add(0x44))?;
            let slot = slot3(cpu, cpu.eax);
            let parent = body_of(mem, data, slot)?;
            let tag = mem.u32(parent)?;
            let tags = mem.u32(TAGS)?;
            let def = definition(mem, tags, tag)?;
            cpu.ecx = mem.u32(def.wrapping_add(0x1cc))?;
            cpu.eax = imul(cpu, sx16(seat), 0xb0);
            let record = mem.u32(cpu.eax.wrapping_add(cpu.ecx))?;
            cpu.edx = shift(cpu, record, 5, false);
            cpu.edx = low8(cpu.edx, !cpu.edx);
            cpu.edx = low8(cpu.edx, logic(cpu, cpu.edx & 1, 8));
            mem.set_u8(out.wrapping_add(0xa), cpu.edx as u8)?;
        }
    }
    mem.ret(cpu, 0)
}

/// The unit that aims for the one in `eax`: its parent from a seat that
/// aims, or a turret up the parent's children. The frame's first word is the
/// entry's `ecx`, which the parent's definition overwrites.
fn aiming_unit(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    push(cpu, mem, cpu.ecx)?;
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = cpu.eax;
    cmp(cpu, cpu.ebx, NONE, 32);
    if cpu.ebx == NONE {
        cpu.ebx = pop(cpu, mem)?;
        cpu.ecx = pop(cpu, mem)?;
        return mem.ret(cpu, 0);
    }
    let table = mem.u32(OBJECTS)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(table.wrapping_add(0x44))?;
    cpu.ecx = slot3(cpu, cpu.ebx);
    let body = body_of(mem, cpu.edi, cpu.ecx)?;
    cpu.eax = body;
    cpu.ecx = mem.u32(body.wrapping_add(0x14))?;
    cmp(cpu, cpu.ecx, NONE, 32);
    if cpu.ecx == NONE {
        return aiming_unit_tail(cpu, mem);
    }
    push(cpu, mem, cpu.esi)?;
    let seat = u16_at(mem, body.wrapping_add(0x1fc))?;
    cpu.esi = low16(cpu.esi, u32::from(seat));
    cmp(cpu, cpu.esi, 0xffff, 16);
    if seat == 0xffff {
        cpu.esi = pop(cpu, mem)?;
        return aiming_unit_tail(cpu, mem);
    }
    let parent_slot = slot3(cpu, cpu.ecx);
    cpu.edx = body_of(mem, cpu.edi, parent_slot)?;
    let tag = mem.u32(cpu.edx)?;
    let tag = logic(cpu, tag & 0xffff, 32);
    cpu.eax = shift(cpu, tag, 4, true);
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = mem.u32(TAGS)?;
    cpu.eax = mem.u32(cpu.eax.wrapping_add(cpu.ebp).wrapping_add(8))?;
    mem.set_u32(cpu.esp.wrapping_add(0x10), cpu.eax)?;
    cpu.eax = sx16(seat);
    cpu.esi = mem.u32(cpu.esp.wrapping_add(0x10))?;
    cpu.eax = imul(cpu, cpu.eax, 0xb0);
    let seats = mem.u32(cpu.esi.wrapping_add(0x1cc))?;
    cpu.eax = add(cpu, cpu.eax, seats, 32);
    let mut aims = logic(cpu, u32::from(mem.u8(cpu.eax)?) & 1, 8) != 0;
    if !aims {
        let record = mem.u32(cpu.eax)?;
        cpu.eax = shift(cpu, record, 3, false);
        aims = logic(cpu, cpu.eax & 1, 8) != 0;
    }
    if aims {
        cpu.ebx = cpu.ecx;
    }
    cpu.esi = mem.u32(cpu.edx.wrapping_add(0x10))?;
    cmp(cpu, cpu.esi, NONE, 32);
    if cpu.esi == NONE {
        return aiming_unit_done(cpu, mem, false);
    }
    aiming_unit_ask(cpu, mem)
}

fn aiming_unit_ask(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    push(cpu, mem, 3)?;
    cpu.eax = cpu.esi;
    mem.call(cpu, OBJECT_TRY_AND_GET, 0x0cb76d)
}

fn aiming_unit_resume(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    if logic(cpu, cpu.eax, 32) != 0 {
        let tag = mem.u32(cpu.eax)?;
        cpu.ecx = shift(cpu, tag & 0xffff, 4, true);
        cpu.edx = mem.u32(cpu.ecx.wrapping_add(cpu.ebp).wrapping_add(8))?;
        let unit_flags = mem.u32(cpu.edx.wrapping_add(0xbc))?;
        cpu.ecx = shift(cpu, unit_flags, 0x1b, false);
        if logic(cpu, cpu.ecx & 1, 8) != 0 {
            let object_flags = mem.u32(cpu.eax.wrapping_add(4))?;
            cpu.edx = shift(cpu, object_flags, 0x1a, false);
            if logic(cpu, cpu.edx & 1, 8) != 0 {
                return aiming_unit_done(cpu, mem, true);
            }
        }
    }
    cpu.eax = slot3(cpu, cpu.esi);
    cpu.ecx = body_of(mem, cpu.edi, cpu.eax)?;
    cpu.esi = mem.u32(cpu.ecx.wrapping_add(0xc))?;
    cmp(cpu, cpu.esi, NONE, 32);
    if cpu.esi == NONE {
        return aiming_unit_done(cpu, mem, false);
    }
    aiming_unit_ask(cpu, mem)
}

fn aiming_unit_done(cpu: &mut CpuAbi, mem: &mut Guest, turret: bool) -> Exit {
    cpu.ebp = pop(cpu, mem)?;
    if turret {
        cpu.eax = cpu.esi;
    }
    cpu.esi = pop(cpu, mem)?;
    cpu.edi = pop(cpu, mem)?;
    if !turret {
        cpu.eax = cpu.ebx;
    }
    cpu.ebx = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn aiming_unit_tail(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edi = pop(cpu, mem)?;
    cpu.eax = cpu.ebx;
    cpu.ebx = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn aiming_vector(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let (_, data) = objects(mem)?;
    cpu.ecx = slot3(cpu, cpu.ecx);
    let from = body_of(mem, data, cpu.ecx)?;
    let from = add(cpu, from, 0x168, 32);
    let out = cpu.eax;
    cpu.edx = mem.u32(from)?;
    mem.set_u32(out, cpu.edx)?;
    cpu.edx = mem.u32(from.wrapping_add(4))?;
    mem.set_u32(out.wrapping_add(4), cpu.edx)?;
    cpu.ecx = mem.u32(from.wrapping_add(8))?;
    mem.set_u32(out.wrapping_add(8), cpu.ecx)?;
    mem.ret(cpu, 0)
}

fn inventory_weapon(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edx = logic(cpu, NONE, 32);
    cmp(cpu, cpu.ecx, 0xffff, 16);
    if cpu.ecx as u16 == 0xffff {
        cpu.eax = cpu.edx;
    } else {
        let (_, data) = objects(mem)?;
        let slot = slot3(cpu, cpu.eax);
        cpu.edx = body_of(mem, data, slot)?;
        cpu.ecx = sx16(cpu.ecx as u16);
        cpu.eax = mem.u32(
            cpu.edx
                .wrapping_add(cpu.ecx.wrapping_mul(4))
                .wrapping_add(0x218),
        )?;
    }
    mem.ret(cpu, 0)
}

/// The first weapon the unit carries in neither hand.
fn backpack_weapon(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let esp = cpu.esp;
    let (table, data) = objects(mem)?;
    cpu.ecx = table;
    logic(cpu, cpu.eax & 0xffff, 32);
    spill(mem, esp, &[cpu.ebx])?;
    let slot = (cpu.eax & 0xffff) * 3;
    cpu.edx = body_of(mem, data, slot)?;
    let unit = cpu.edx;
    mem.set_u32(esp.wrapping_sub(8), cpu.esi)?;
    mem.set_u32(esp.wrapping_sub(12), cpu.edi)?;
    let current = sx8(mem.u8(unit.wrapping_add(0x212))?);
    cpu.eax = NONE;
    cpu.ecx = 0;
    loop {
        if cpu.ecx != current && cpu.ecx != sx8(mem.u8(unit.wrapping_add(0x213))?) {
            let held = mem.u32(unit.wrapping_add(0x218 + 4 * cpu.ecx))?;
            cmp(cpu, held, NONE, 32);
            if held != NONE {
                cpu.eax = mem.u32(unit.wrapping_add(0x218 + 4 * cpu.ecx))?;
                break;
            }
        }
        cpu.ecx += 1;
        if cpu.ecx == 4 {
            cmp(cpu, 4, 4, 32);
            break;
        }
    }
    mem.ret(cpu, 0)
}

fn driven_by_ai(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let (_, data) = objects(mem)?;
    cpu.edx = data;
    let slot = slot3(cpu, cpu.eax);
    cpu.ecx = body_of(mem, data, slot)?;
    cpu.eax = mem.u32(cpu.ecx.wrapping_add(0x248))?;
    cmp(cpu, cpu.eax, NONE, 32);
    if cpu.eax != NONE {
        cpu.eax = logic(cpu, cpu.eax & 0xffff, 32);
        cpu.ecx = body_of(mem, data, cpu.eax * 3)?;
    }
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x12c))?;
    logic(cpu, 0, 32);
    cmp(cpu, cpu.edx, NONE, 32);
    cpu.eax = u32::from(cpu.edx != NONE);
    mem.ret(cpu, 0)
}

/// Whether the animation record at `at` has a playing animation: its `+68`,
/// `+0` and `+6` all set, `none` in hand.
fn animating(cpu: &mut CpuAbi, mem: &Guest, at: u32, graph: u32) -> Result<bool, GuestFault> {
    cmp(cpu, graph, NONE, 32);
    if graph == NONE {
        return Ok(false);
    }
    let first = mem.u32(at)?;
    cmp(cpu, first, NONE, 32);
    if first == NONE {
        return Ok(false);
    }
    let index = u32::from(u16_at(mem, at.wrapping_add(6))?);
    cmp(cpu, index, NONE, 16);
    Ok(index != 0xffff)
}

fn is_hard_pinging(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let (_, data) = objects(mem)?;
    let slot = slot3(cpu, cpu.ecx);
    let body = body_of(mem, data, slot)?;
    let offset = sx16(u16_at(mem, body.wrapping_add(0x12a))?);
    cpu.ecx = add(cpu, offset, body, 32);
    spill(mem, cpu.esp, &[cpu.esi])?;
    let graph = mem.u32(cpu.ecx.wrapping_add(0x68))?;
    cpu.edx = logic(cpu, NONE, 32);
    cpu.eax = low8(cpu.eax, logic(cpu, 0, 8));
    if animating(cpu, mem, cpu.ecx, graph)? {
        let state = mem.u32(cpu.ecx.wrapping_add(0x7c))?;
        cmp(cpu, state, 0x0600_008c, 32);
        if state == 0x0600_008c {
            cpu.eax = low8(cpu.eax, 1);
        }
    }
    mem.ret(cpu, 0)
}

fn is_dying(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let (_, data) = objects(mem)?;
    let slot = slot3(cpu, cpu.eax);
    let body = body_of(mem, data, slot)?;
    let offset = sx16(u16_at(mem, body.wrapping_add(0x12a))?);
    cpu.edx = mem.u32(offset.wrapping_add(body).wrapping_add(0x68))?;
    let at = add(cpu, offset, body, 32);
    cpu.eax = at;
    cpu.ecx = logic(cpu, NONE, 32);
    let mut dying = false;
    if animating(cpu, mem, at, cpu.edx)? {
        cpu.eax = mem.u32(at.wrapping_add(0x7c))?;
        for state in [0x0d00_0042, 0x0c00_0043] {
            cmp(cpu, cpu.eax, state, 32);
            if cpu.eax == state {
                dying = true;
                break;
            }
        }
    }
    cpu.eax = if dying { 1 } else { logic(cpu, 0, 32) };
    mem.ret(cpu, 0)
}

/// Bit `bit` of the flags of seat `cx` of the unit's definition.
fn seat_flag(cpu: &mut CpuAbi, mem: &mut Guest, bit: u32) -> Exit {
    let (_, data) = objects(mem)?;
    let slot = slot3(cpu, cpu.eax);
    let body = body_of(mem, data, slot)?;
    let tag = mem.u32(body)?;
    cpu.eax = mem.u32(TAGS)?;
    let tag = logic(cpu, tag & 0xffff, 32);
    cpu.edx = shift(cpu, tag, 4, true);
    cpu.edx = mem.u32(cpu.edx.wrapping_add(cpu.eax).wrapping_add(8))?;
    cpu.eax = low8(cpu.eax, logic(cpu, 0, 8));
    logic(cpu, cpu.ecx & 0xffff, 16);
    if (cpu.ecx as i16) >= 0 {
        spill(mem, cpu.esp, &[cpu.esi])?;
        let count = mem.u32(cpu.edx.wrapping_add(0x1c8))?;
        cpu.ecx = sx16(cpu.ecx as u16);
        cmp(cpu, cpu.ecx, count, 32);
        if (cpu.ecx as i32) < count as i32 {
            cpu.edx = mem.u32(cpu.edx.wrapping_add(0x1cc))?;
            cpu.ecx = imul(cpu, cpu.ecx, 0xb0);
            cpu.eax = mem.u32(cpu.ecx.wrapping_add(cpu.edx))?;
            cpu.eax = shift(cpu, cpu.eax, bit, false);
            cpu.eax = low8(cpu.eax, logic(cpu, cpu.eax & 1, 8));
        }
    }
    mem.ret(cpu, 0)
}

fn seat_is_driver(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    seat_flag(cpu, mem, 2)
}

fn seat_is_gunner(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    seat_flag(cpu, mem, 3)
}

/// Adds `stack 0` grenades of type `dx` and selects that type.
fn add_grenades(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let esp = cpu.esp;
    spill(mem, esp, &[cpu.ebx])?;
    let more = mem.u8(esp.wrapping_add(4))?;
    mem.set_u32(esp.wrapping_sub(8), cpu.esi)?;
    let (table, data) = objects(mem)?;
    logic(cpu, cpu.eax & 0xffff, 32);
    mem.set_u32(esp.wrapping_sub(12), cpu.edi)?;
    let slot = shift(cpu, (cpu.eax & 0xffff) * 3, 2, true).wrapping_add(8);
    let body = mem.u32(data.wrapping_add(slot))?;
    let kind = sx16(cpu.edx as u16);
    let count = body.wrapping_add(kind).wrapping_add(0x23e);
    let sum = add(cpu, u32::from(mem.u8(count)?), u32::from(more), 8);
    mem.set_u8(count, sum as u8)?;
    let data = mem.u32(table.wrapping_add(0x44))?;
    cpu.eax = mem.u32(data.wrapping_add(slot))?;
    cpu.ecx = count;
    mem.set_u8(cpu.eax.wrapping_add(0x23d), cpu.edx as u8)?;
    mem.set_u8(cpu.eax.wrapping_add(0x23c), cpu.edx as u8)?;
    cpu.eax = low16(cpu.eax, sx8(mem.u8(count)?));
    mem.ret(cpu, 4)
}

fn has_weapon_definition(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let esp = cpu.esp;
    let (table, data) = objects(mem)?;
    (cpu.ecx, cpu.edx) = (table, data);
    logic(cpu, cpu.eax & 0xffff, 32);
    spill(mem, esp, &[cpu.ebp])?;
    let tag = mem.u32(esp.wrapping_add(4))?;
    cpu.eax = (cpu.eax & 0xffff) * 3;
    let unit = body_of(mem, data, cpu.eax)?;
    mem.set_u32(esp.wrapping_sub(8), cpu.esi)?;
    mem.set_u32(esp.wrapping_sub(12), cpu.edi)?;
    cpu.eax = low8(cpu.eax, logic(cpu, 0, 8));
    logic(cpu, 0, 32);
    for i in 0..4 {
        cpu.ecx = mem.u32(unit.wrapping_add(0x218 + 4 * i))?;
        cmp(cpu, cpu.ecx, NONE, 32);
        if cpu.ecx != NONE {
            let slot = slot3(cpu, cpu.ecx);
            cpu.ecx = body_of(mem, data, slot)?;
            let held = mem.u32(cpu.ecx)?;
            cmp(cpu, held, tag, 32);
            if held == tag {
                cpu.eax = low8(cpu.eax, 1);
                return mem.ret(cpu, 4);
            }
        }
        cmp(cpu, i + 1, 4, 32);
    }
    mem.ret(cpu, 4)
}

fn first_free_weapon(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let (_, data) = objects(mem)?;
    let slot = slot3(cpu, cpu.eax);
    cpu.ecx = body_of(mem, data, slot)?;
    cpu.edx = logic(cpu, NONE, 32);
    cpu.eax = logic(cpu, 0, 32);
    cpu.ecx = cpu.ecx.wrapping_add(0x218);
    loop {
        let held = mem.u32(cpu.ecx)?;
        cmp(cpu, held, NONE, 32);
        if held == NONE {
            break;
        }
        cpu.eax += 1;
        cpu.ecx = cpu.ecx.wrapping_add(4);
        cmp(cpu, cpu.eax, 4, 32);
        if cpu.eax == 4 {
            cpu.eax = low16(cpu.eax, cpu.edx);
            break;
        }
    }
    mem.ret(cpu, 0)
}

fn is_dual_wielding(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let (_, data) = objects(mem)?;
    let slot = slot3(cpu, cpu.eax);
    cpu.ecx = body_of(mem, data, slot)?;
    spill(mem, cpu.esp, &[cpu.ebx])?;
    let current = mem.u8(cpu.ecx.wrapping_add(0x212))?;
    cpu.edx = low8(data, logic(cpu, data & 0xff | 0xff, 8));
    cpu.eax = low8(slot, logic(cpu, 0, 8));
    cmp(cpu, u32::from(current), 0xff, 8);
    if current != 0xff {
        let dual = mem.u8(cpu.ecx.wrapping_add(0x213))?;
        cmp(cpu, u32::from(dual), 0xff, 8);
        if dual != 0xff {
            cpu.eax = low8(cpu.eax, 1);
        }
    }
    mem.ret(cpu, 0)
}

fn grenade_count(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cmp(cpu, cpu.ecx, 0xffff, 16);
    if cpu.ecx as u16 == 0xffff {
        cpu.eax = low16(cpu.eax, logic(cpu, 0, 16));
    } else {
        let (_, data) = objects(mem)?;
        let slot = slot3(cpu, cpu.eax);
        cpu.edx = body_of(mem, data, slot)?;
        cpu.ecx = sx16(cpu.ecx as u16);
        let count = mem.u8(cpu.edx.wrapping_add(cpu.ecx).wrapping_add(0x23e))?;
        cpu.eax = low16(slot, sx8(count));
    }
    mem.ret(cpu, 0)
}

fn cycle_weapon_set(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.ecx = mem.u32(GAME_GLOBALS)?;
    let mode = u32::from(mem.u8(cpu.ecx.wrapping_add(0xc))?);
    cmp(cpu, mode, 4, 8);
    if mode == 4 {
        return mem.ret(cpu, 0);
    }
    logic(cpu, cpu.eax & 0xffff, 32);
    spill(mem, cpu.esp, &[cpu.esi])?;
    let (table, data) = objects(mem)?;
    let slot = shift(cpu, (cpu.eax & 0xffff) * 3, 2, true).wrapping_add(8);
    cpu.edx = mem.u32(data.wrapping_add(slot))?;
    let set = u32::from(mem.u8(cpu.edx.wrapping_add(0x210))?.wrapping_add(1) & 0xf);
    set_u16(mem, cpu.edx.wrapping_add(0x210), set)?;
    set_u16(mem, cpu.edx.wrapping_add(0x214), set)?;
    cpu.ecx = mem.u32(table.wrapping_add(0x44))?;
    let body = mem.u32(cpu.ecx.wrapping_add(slot))?;
    cpu.eax = mem.u32(body.wrapping_add(0xd4))?;
    cmp(cpu, cpu.eax, NONE, 32);
    if cpu.eax == NONE {
        return mem.ret(cpu, 0);
    }
    push(cpu, mem, 0x2000)?;
    push(cpu, mem, cpu.eax)?;
    mem.call(cpu, OBJECT_WAKE, 0x0cea67)
}

fn return_resume(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    mem.ret(cpu, 0)
}

fn deleted_player(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let unit = mem.u32(cpu.esp.wrapping_add(4))?;
    let (_, data) = objects(mem)?;
    cpu.edx = data;
    let slot = slot3(cpu, unit);
    cpu.eax = body_of(mem, data, slot)?;
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x2a8))?;
    let player = mem.u32(cpu.esp.wrapping_add(8))?;
    cmp(cpu, cpu.ecx, player, 32);
    if cpu.ecx == player {
        mem.set_u32(cpu.eax.wrapping_add(0x2a8), NONE)?;
    }
    mem.ret(cpu, 8)
}

fn must_be_readied_weapon(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let esp = cpu.esp;
    let (_, data) = objects(mem)?;
    cpu.edx = data;
    logic(cpu, cpu.ecx & 0xffff, 32);
    spill(mem, esp, &[cpu.ebp, cpu.esi])?;
    let unit = body_of(mem, data, (cpu.ecx & 0xffff) * 3)?;
    mem.set_u32(esp.wrapping_sub(12), cpu.edi)?;
    let tags = mem.u32(TAGS)?;
    logic(cpu, NONE, 32);
    cpu.eax = logic(cpu, 0, 32);
    loop {
        cpu.ecx = mem.u32(unit.wrapping_add(0x218 + 4 * cpu.eax))?;
        cmp(cpu, cpu.ecx, NONE, 32);
        if cpu.ecx != NONE {
            let slot = slot3(cpu, cpu.ecx);
            let weapon = body_of(mem, data, slot)?;
            let tag = mem.u32(weapon)?;
            let tag = logic(cpu, tag & 0xffff, 32);
            cpu.ecx = shift(cpu, tag, 4, true);
            cpu.ecx = mem.u32(cpu.ecx.wrapping_add(tags).wrapping_add(8))?;
            cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0x12c))?;
            cpu.ecx = shift(cpu, cpu.ecx, 3, false);
            if logic(cpu, cpu.ecx & 1, 8) != 0 {
                return mem.ret(cpu, 0);
            }
        }
        cpu.eax += 1;
        cmp(cpu, cpu.eax, 4, 32);
        if cpu.eax == 4 {
            break;
        }
    }
    cpu.eax = low16(cpu.eax, NONE);
    mem.ret(cpu, 0)
}

/// Starts the iterator at `ecx` (unit, passenger, seat, next child).
fn passengers_new(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let unit = cpu.edx;
    spill(mem, cpu.esp, &[cpu.esi])?;
    let (_, data) = objects(mem)?;
    let slot = slot3(cpu, unit);
    cpu.eax = body_of(mem, data, slot)?;
    mem.set_u32(cpu.ecx, unit)?;
    cpu.edx = logic(cpu, NONE, 32);
    mem.set_u32(cpu.ecx.wrapping_add(4), NONE)?;
    set_u16(mem, cpu.ecx.wrapping_add(8), NONE)?;
    cpu.edx = mem.u32(cpu.eax.wrapping_add(0x10))?;
    mem.set_u32(cpu.ecx.wrapping_add(0xc), cpu.edx)?;
    mem.ret(cpu, 0)
}

/// The next child of the iterator at `esi` that is a biped or a vehicle.
fn passengers_next(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let next = cpu.esi.wrapping_add(0xc);
    cpu.ecx = mem.u32(next)?;
    cpu.eax = logic(cpu, 0, 32);
    cmp(cpu, cpu.ecx, NONE, 32);
    if cpu.ecx == NONE {
        return mem.ret(cpu, 0);
    }
    spill(mem, cpu.esp, &[cpu.ebp])?;
    let table = mem.u32(OBJECTS)?;
    mem.set_u32(cpu.esp.wrapping_sub(8), cpu.edi)?;
    let mut links = 0..MAXIMUM_LINKS;
    loop {
        follow(&mut links, next)?;
        let child = mem.u32(next)?;
        let slot = slot3(cpu, child);
        cpu.ecx = mem.u32(table.wrapping_add(0x44))?;
        cpu.edx = body_of(mem, cpu.ecx, slot)?;
        cpu.eax = mem.u32(cpu.edx.wrapping_add(0xc))?;
        mem.set_u32(next, cpu.eax)?;
        let kind = u32::from(mem.u8(cpu.edx.wrapping_add(0xaa))?);
        cpu.ecx = low8(cpu.ecx, kind);
        cpu.eax = shift(cpu, 1, kind, true);
        if logic(cpu, cpu.eax & 3, 8) != 0 {
            mem.set_u32(cpu.esi.wrapping_add(4), child)?;
            cpu.ecx = low16(
                cpu.ecx,
                u32::from(u16_at(mem, cpu.edx.wrapping_add(0x1fc))?),
            );
            set_u16(mem, cpu.esi.wrapping_add(8), cpu.ecx)?;
            cpu.eax = cpu.edx;
            break;
        }
        let rest = mem.u32(next)?;
        cmp(cpu, rest, NONE, 32);
        if rest == NONE {
            cpu.eax = logic(cpu, 0, 32);
            break;
        }
    }
    mem.ret(cpu, 0)
}

/// Copies the vector at `eax` to the unit's desired and current aim.
fn set_aiming_vector(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let (_, data) = objects(mem)?;
    logic(cpu, cpu.ecx & 0xffff, 32);
    spill(mem, cpu.esp, &[cpu.esi])?;
    let body = body_of(mem, data, (cpu.ecx & 0xffff) * 3)?;
    mem.set_u32(cpu.esp.wrapping_sub(8), cpu.edi)?;
    let from = cpu.eax;
    copy_words(mem, from, body.wrapping_add(0x15c), 3)?;
    cpu.edx = mem.u32(from)?;
    cpu.ecx = add(cpu, body, 0x180, 32);
    mem.set_u32(cpu.ecx, cpu.edx)?;
    cpu.edx = mem.u32(from.wrapping_add(4))?;
    mem.set_u32(cpu.ecx.wrapping_add(4), cpu.edx)?;
    cpu.eax = mem.u32(from.wrapping_add(8))?;
    mem.set_u32(cpu.ecx.wrapping_add(8), cpu.eax)?;
    mem.ret(cpu, 0)
}

fn detach_simulation_entity(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let unit = mem.u32(cpu.esp.wrapping_add(4))?;
    let (_, data) = objects(mem)?;
    cpu.edx = data;
    logic(cpu, unit & 0xffff, 32);
    cpu.ecx = logic(cpu, NONE, 32);
    cpu.eax = body_of(mem, data, (unit & 0xffff) * 3)?;
    mem.set_u32(cpu.eax.wrapping_add(0x2a0), NONE)?;
    set_u16(mem, cpu.eax.wrapping_add(0x2a4), NONE)?;
    mem.set_u32(cpu.eax.wrapping_add(0x2a8), NONE)?;
    mem.set_u32(cpu.eax.wrapping_add(0x2ac), NONE)?;
    mem.ret(cpu, 4)
}

/// Sets the state of weapon `stack 0`: `xmm0` its readiness, `esi` and `edi`
/// its two animation indices clamped to the definition's limits.
fn set_weapon_state(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let (_, data) = objects(mem)?;
    cpu.ecx = data;
    let slot = slot3(cpu, cpu.eax);
    cpu.edx = slot;
    let unit = body_of(mem, data, slot)?;
    cpu.edx = mem.u32(cpu.esp.wrapping_add(4))?;
    cpu.eax = mem.u32(
        unit.wrapping_add(cpu.edx.wrapping_mul(4))
            .wrapping_add(0x218),
    )?;
    cmp(cpu, cpu.eax, NONE, 32);
    if cpu.eax == NONE {
        return mem.ret(cpu, 4);
    }
    cpu.eax = slot3(cpu, cpu.eax);
    let weapon = body_of(mem, data, cpu.eax)?;
    cpu.ecx = weapon;
    let tag = mem.u32(weapon)?;
    let tags = mem.u32(TAGS)?;
    let tag = logic(cpu, tag & 0xffff, 32);
    cpu.edx = shift(cpu, tag, 4, true);
    cpu.eax = mem.u32(cpu.edx.wrapping_add(tags).wrapping_add(8))?;
    let ready = u32::from_le_bytes(cpu.xmm[0][..4].try_into().expect("four bytes"));
    mem.set_u32(weapon.wrapping_add(0x184), ready)?;
    cpu.edx = mem.u32(cpu.eax.wrapping_add(0x2c0))?;
    logic(cpu, cpu.edx, 32);
    if cpu.edx as i32 <= 0 {
        return mem.ret(cpu, 4);
    }
    logic(cpu, cpu.esi, 32);
    cpu.eax = mem.u32(cpu.eax.wrapping_add(0x2c4))?;
    if (cpu.esi as i32) < 0 {
        cpu.edx = logic(cpu, 0, 32);
    } else {
        cpu.edx = sx16(u16_at(mem, cpu.eax.wrapping_add(0xa))?);
        cmp(cpu, cpu.esi, cpu.edx, 32);
        if cpu.esi as i32 <= cpu.edx as i32 {
            cpu.edx = cpu.esi;
        }
    }
    logic(cpu, cpu.edi, 32);
    set_u16(mem, weapon.wrapping_add(0x22c), cpu.edx)?;
    if (cpu.edi as i32) < 0 {
        cpu.eax = logic(cpu, 0, 32);
    } else {
        cpu.eax = sx16(u16_at(mem, cpu.eax.wrapping_add(0xc))?);
        cmp(cpu, cpu.edi, cpu.eax, 32);
        if cpu.edi as i32 <= cpu.eax as i32 {
            cpu.eax = cpu.edi;
        }
    }
    set_u16(mem, weapon.wrapping_add(0x22a), cpu.eax)?;
    mem.ret(cpu, 4)
}

fn sound_ending(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let (_, data) = objects(mem)?;
    let slot = slot3(cpu, cpu.eax);
    let body = body_of(mem, data, slot)?;
    cpu.ecx = sx16(u16_at(mem, body.wrapping_add(0x33e))?);
    let speech = cpu.ecx.wrapping_add(body);
    cpu.edx = mem.u32(speech.wrapping_add(0x38))?;
    cpu.eax = speech.wrapping_add(0x30);
    let sound = mem.u32(cpu.esp.wrapping_add(4))?;
    cmp(cpu, cpu.edx, sound, 32);
    if cpu.edx == sound {
        mem.set_u32(cpu.eax.wrapping_add(8), NONE)?;
    }
    mem.ret(cpu, 4)
}

fn reset_acceleration(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let (_, data) = objects(mem)?;
    cpu.esp = cpu.esp.wrapping_sub(0x48);
    let slot = slot3(cpu, cpu.eax);
    push(cpu, mem, cpu.esi)?;
    cpu.esi = body_of(mem, data, slot)?;
    cpu.ecx = cpu.esp.wrapping_add(4);
    push(cpu, mem, cpu.ecx)?;
    cpu.edx = cpu.esp.wrapping_add(0x1c);
    push(cpu, mem, cpu.edx)?;
    mem.call(cpu, ACCELERATION_ORIGIN, 0x0d102b)
}

fn reset_acceleration_resume(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    if logic(cpu, cpu.eax & 0xff, 8) != 0 {
        for i in 0..3 {
            let v = mem.u32(cpu.esp.wrapping_add(0x40 + 4 * i))?;
            mem.set_u32(cpu.esi.wrapping_add(0x270 + 4 * i), v)?;
        }
    }
    cpu.xmm[0] = [0; 16];
    for off in [0x27c, 0x280, 0x284] {
        mem.set_u32(cpu.esi.wrapping_add(off), 0)?;
    }
    cpu.esi = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0x48, 32);
    mem.ret(cpu, 0)
}

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

/// The callees the lift must keep.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    SITES.iter().flat_map(|s| s.target_list.iter().copied())
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown unit query at {entry:#x}"))?;
        let site = &SITES[index];
        let resumes = site.resume.map_or(&[][..], |(r, _)| r);
        ensure!(
            dispatch.override_name(entry).is_none()
                && !resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate unit query or resume at {entry:#x}"
        );
        ensure!(
            fnv1a(x.bytes_at(entry, site.len as usize)?) == site.hash,
            "unexpected unit query at {entry:#x}"
        );
        let run = site.run;
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| run(cpu, &mut ctx.memory()));
        if let Some((resumes, resume)) = site.resume {
            dispatch.implement_resumes(entry, resumes, move |cpu, ctx, pc| {
                resume(cpu, &mut ctx.memory(), pc)
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}
