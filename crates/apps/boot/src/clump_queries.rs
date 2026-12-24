//! AI clump helpers: the integer methods that walk and edit the clump, prop,
//! prop reference and actor arrays. Each leaves retail's scratch registers,
//! flags and stack writes. See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::fnv64 as fnv1a;
use std::ops::Range;

use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, logic_flags, sub_flags};
use runtime::guest::{Access, FaultReason};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:clump_query";
pub(crate) const NAME: &str = "Clump query";

// Globals, each a pointer to a pool whose records are at `+0x44`.
const ACTORS: u32 = 0x4f_55f0;
const REFS: u32 = 0x50_2418;
const PROPS: u32 = 0x50_241c;
const CLUMPS: u32 = 0x50_2420;
/// The object headers, 12 bytes each.
const OBJECTS: u32 = 0x4e_0300;
/// The game time: seconds a tick at `+4`, the tick at `+8`.
const GAME_TIME: u32 = 0x51_0c54;
const ZERO: u32 = 0x45_dbd8;
const REF_DISTANCE: u32 = 0x44_aed4;

const ACTOR_STRIDE: u32 = 0x888;
const REF_STRIDE: u32 = 0x3c;
const PROP_STRIDE: u32 = 0xc4;
const NONE: u32 = u32::MAX;

/// `datum_new`, EDX a pool: a new handle in EAX.
const DATUM_NEW: u32 = 0x16_b840;
const REMOVE_REF: u32 = 0x26_ac60;
const NEW_REF: u32 = 0x26_a8d0;
const ACTOR_ADD_REF: u32 = 0x26_aa40;

type Step = Result<TransferAbi, GuestFault>;

struct Method {
    entry: u32,
    len: usize,
    /// FNV-1a of the retail body.
    hash: u64,
    /// The offsets after its calls.
    resumes: &'static [u32],
    /// Runs from `pc`, the entry or a resume, to the next call or the return.
    run: fn(u32, &mut CpuAbi, &mut Guest) -> Step,
}

const fn leaf(
    entry: u32,
    len: usize,
    hash: u64,
    run: fn(u32, &mut CpuAbi, &mut Guest) -> Step,
) -> Method {
    Method {
        entry,
        len,
        hash,
        resumes: &[],
        run,
    }
}

static METHODS: &[Method] = &[
    leaf(0x26_87a0, 110, 0x09aa_8b3d_0e66_4e9d, update_activation),
    leaf(0x26_8810, 35, 0x10c8_8ba2_d219_11c9, activate),
    leaf(0x26_8c60, 34, 0xca6b_9af0_8f03_f8e1, mark_relevance),
    Method {
        entry: 0x26_94d0,
        len: 169,
        hash: 0x6adc_5610_64ef_6057,
        resumes: &[0x26_956e],
        run: remove_actor,
    },
    leaf(0x26_a7d0, 138, 0x9ea7_289e_d472_4261, absorb_prop),
    Method {
        entry: NEW_REF,
        len: 140,
        hash: 0x6467_3aa5_08d5_f5bb,
        resumes: &[0x26_a8f5],
        run: new_ref,
    },
    Method {
        entry: 0x26_a960,
        len: 210,
        hash: 0x1967_523f_8619_74b4,
        resumes: &[0x26_a9c5, 0x26_aa1f],
        run: add_prop,
    },
    leaf(REMOVE_REF, 113, 0x9d2a_e998_1c6f_2b63, remove_ref),
    leaf(0x26_add0, 86, 0xa4b4_50ea_11fe_6a7e, acknowledged),
    leaf(0x26_b120, 162, 0x75d7_052b_d97b_d20a, prop_of_object),
    leaf(0x26_b6b0, 39, 0xc76f_1e35_3968_eb85, searching_next),
    leaf(0x26_b770, 39, 0xdfda_fa07_1b98_405c, grenade_thrown),
    leaf(0x26_b8a0, 86, 0x2224_b69b_73bb_748b, prop_immediate),
    leaf(0x26_bda0, 34, 0x7713_f0c6_12c5_5750, first_actor),
    leaf(0x26_be00, 34, 0x0e1b_2fc6_9f37_4c93, first_ref),
    leaf(0x26_be30, 40, 0x7f53_4022_5bb6_7eba, next_ref),
];

fn word(mem: &Guest, at: u32) -> Result<u16, GuestFault> {
    mem.read(at).map(u16::from_le_bytes)
}

fn set_word(mem: &mut Guest, at: u32, value: u16) -> Result<(), GuestFault> {
    mem.write(at, value.to_le_bytes())
}

fn set_low8(reg: &mut u32, value: u8) {
    *reg = *reg & !0xff | u32::from(value);
}

fn set_low16(reg: &mut u32, value: u16) {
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

/// The word `depth` bytes below ESP, where a `push` writes.
fn spill(cpu: &CpuAbi, mem: &mut Guest, depth: u32, value: u32) -> Result<(), GuestFault> {
    mem.set_u32(cpu.esp.wrapping_sub(depth), value)
}

/// `and reg, 0xffff`.
fn index(cpu: &mut CpuAbi, value: u32) -> u32 {
    let index = value & 0xffff;
    logic_flags(cpu, index);
    index
}

/// `test` of a byte.
fn test8(cpu: &mut CpuAbi, value: u8) {
    logic_flags(cpu, value as i8 as u32);
}

/// `add a, b`.
fn add(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(cpu, a, b);
    a.wrapping_add(b)
}

/// `imul` of a 16-bit index by a record stride, which cannot overflow: CF and
/// OF clear, the other status flags undefined.
fn imul(cpu: &mut CpuAbi, index: u32, stride: u32) -> u32 {
    cpu.eflags &= !0x8d5;
    cpu.eflags_defined = cpu.eflags_defined & !0x8d5 | 0x801;
    index.wrapping_mul(stride)
}

/// `and reg, 0xffff; lea reg, [reg+reg*4]; shl reg, 4`: a clump's offset.
fn clump_offset(cpu: &mut CpuAbi, handle: u32) -> u32 {
    let five = index(cpu, handle) * 5;
    let offset = five << 4;
    logic_flags(cpu, offset);
    cpu.eflags |= five >> 28 & 1;
    cpu.eflags_defined &= !0x800;
    offset
}

/// `dec` on a `width`-bit operand: SUB 1 that keeps CF.
fn dec(cpu: &mut CpuAbi, value: u32, width: u32) -> u32 {
    let carry = cpu.eflags & 1;
    let defined = cpu.eflags_defined & 1;
    sub_flags(cpu, value, 1, width);
    cpu.eflags = cpu.eflags & !1 | carry;
    cpu.eflags_defined = cpu.eflags_defined & !1 | defined;
    value.wrapping_sub(1)
}

/// EAX a clump: stays active while one of its actors is.
fn update_activation(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(CLUMPS)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    cpu.eax = clump_offset(cpu, cpu.eax);
    cpu.edx = add(cpu, cpu.edx, cpu.eax);
    let clump = cpu.edx;
    let active = mem.u8(clump.wrapping_add(0x1c))?;
    set_low8(&mut cpu.eax, active);
    test8(cpu, active);
    if active == 0 {
        return mem.ret(cpu, 0);
    }
    cpu.ecx = mem.u32(clump.wrapping_add(0x18))?;
    spill(cpu, mem, 4, cpu.esi)?;
    let actors = mem.u32(ACTORS)?;
    spill(cpu, mem, 8, cpu.ebx)?;
    let mut links = 0..MAX_LINKS;
    loop {
        sub_flags(cpu, cpu.ecx, NONE, 32);
        if cpu.ecx == NONE {
            cpu.eax = mem.u32(GAME_TIME)?;
            mem.set_u8(clump.wrapping_add(0x1c), 0)?;
            cpu.ecx = mem.u32(cpu.eax.wrapping_add(8))?;
            cpu.ecx = dec(cpu, cpu.ecx, 32);
            break;
        }
        let at = index(cpu, cpu.ecx);
        cpu.ecx = mem.u32(actors.wrapping_add(0x44))?;
        let offset = imul(cpu, at, ACTOR_STRIDE);
        let live = mem.u8(offset.wrapping_add(cpu.ecx).wrapping_add(9))?;
        cpu.eax = add(cpu, offset, cpu.ecx);
        test8(cpu, live);
        cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x80))?;
        follow(&mut links, cpu.eax.wrapping_add(0x80))?;
        if live != 0 {
            cpu.eax = mem.u32(GAME_TIME)?;
            cpu.ecx = mem.u32(cpu.eax.wrapping_add(8))?;
            break;
        }
    }
    mem.set_u32(clump.wrapping_add(0x20), cpu.ecx)?;
    mem.ret(cpu, 0)
}

/// EAX a clump.
fn activate(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(CLUMPS)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    let offset = clump_offset(cpu, cpu.eax);
    cpu.eax = add(cpu, offset, cpu.edx);
    cpu.ecx = 1;
    mem.set_u8(cpu.eax.wrapping_add(0x1c), 1)?;
    set_word(mem, cpu.eax.wrapping_add(0x24), 1)?;
    mem.ret(cpu, 0)
}

/// Stamps the tick at `field` of the clump in EAX.
fn stamp(cpu: &mut CpuAbi, mem: &mut Guest, field: u32) -> Result<(), GuestFault> {
    cpu.ecx = mem.u32(CLUMPS)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    cpu.ecx = mem.u32(GAME_TIME)?;
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(8))?;
    cpu.eax = clump_offset(cpu, cpu.eax);
    mem.set_u32(cpu.eax.wrapping_add(cpu.edx).wrapping_add(field), cpu.ecx)
}

fn mark_relevance(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    stamp(cpu, mem, 0x38)?;
    mem.ret(cpu, 0)
}

/// EAX a clump or none.
fn grenade_thrown(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    sub_flags(cpu, cpu.eax, NONE, 32);
    if cpu.eax != NONE {
        stamp(cpu, mem, 0x40)?;
    }
    mem.ret(cpu, 0)
}

/// EAX a clump, EDX one of its actors: unlinks it and drops its references.
/// EDI stays the clump's record until the return.
fn remove_actor(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x26_94d0 {
        let at = index(cpu, cpu.eax);
        spill(cpu, mem, 4, cpu.edi)?;
        cpu.esp = cpu.esp.wrapping_sub(4);
        cpu.edi = at * 5;
        cpu.eax = mem.u32(CLUMPS)?;
        cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x44))?;
        let offset = cpu.edi << 4;
        cpu.edi = add(cpu, offset, cpu.ecx);
        cpu.eax = mem.u32(cpu.edi.wrapping_add(0x18))?;
        sub_flags(cpu, cpu.eax, NONE, 32);
        cpu.ecx = cpu.edi.wrapping_add(0x18);
        if cpu.eax == NONE {
            return pop_edi(cpu, mem);
        }
        spill(cpu, mem, 4, cpu.ebx)?;
        spill(cpu, mem, 8, cpu.ebp)?;
        cpu.ebp = mem.u32(ACTORS)?;
        cpu.ebx = mem.u32(cpu.ebp.wrapping_add(0x44))?;
        spill(cpu, mem, 12, cpu.esi)?;
        cpu.esp = cpu.esp.wrapping_sub(12);
        let mut links = 0..MAX_LINKS;
        loop {
            cpu.esi = mem.u32(cpu.ecx)?;
            let at = index(cpu, cpu.esi);
            let offset = imul(cpu, at, ACTOR_STRIDE);
            cpu.eax = add(cpu, offset, cpu.ebx);
            sub_flags(cpu, cpu.esi, cpu.edx, 32);
            if cpu.esi == cpu.edx {
                break;
            }
            cpu.ecx = cpu.eax.wrapping_add(0x80);
            let next = mem.u32(cpu.ecx)?;
            follow(&mut links, cpu.ecx)?;
            sub_flags(cpu, next, NONE, 32);
            if next == NONE {
                return pop_saved(cpu, mem);
            }
        }
        cpu.esi = mem.u32(cpu.eax.wrapping_add(0x80))?;
        cpu.ebx = mem.u32(REFS)?;
        let at = index(cpu, cpu.edx);
        cpu.edx = imul(cpu, at, ACTOR_STRIDE);
        mem.set_u32(cpu.ecx, cpu.esi)?;
        mem.set_u32(cpu.eax.wrapping_add(0x7c), NONE)?;
        cpu.ecx = mem.u32(cpu.ebp.wrapping_add(0x44))?;
        cpu.esi = mem.u32(cpu.edx.wrapping_add(cpu.ecx).wrapping_add(0x58))?;
    }
    sub_flags(cpu, cpu.esi, NONE, 32);
    if cpu.esi != NONE {
        cpu.eax = mem.u32(cpu.ebx.wrapping_add(0x44))?;
        let at = index(cpu, cpu.esi);
        cpu.ecx = imul(cpu, at, REF_STRIDE);
        cpu.esi = mem.u32(cpu.ecx.wrapping_add(cpu.eax).wrapping_add(0x2c))?;
        cpu.ecx = add(cpu, cpu.ecx, cpu.eax);
        return mem.call(cpu, REMOVE_REF, 0x26_956e);
    }
    let count = cpu.edi.wrapping_add(0x10);
    let value = dec(cpu, u32::from(word(mem, count)?), 16);
    set_word(mem, count, value as u16)?;
    pop_saved(cpu, mem)
}

/// Pops ESI, EBP and EBX, then EDI.
fn pop_saved(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esi = mem.u32(cpu.esp)?;
    cpu.ebp = mem.u32(cpu.esp.wrapping_add(4))?;
    cpu.ebx = mem.u32(cpu.esp.wrapping_add(8))?;
    cpu.esp = cpu.esp.wrapping_add(12);
    pop_edi(cpu, mem)
}

fn pop_edi(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = mem.u32(cpu.esp)?;
    cpu.esp = cpu.esp.wrapping_add(4);
    mem.ret(cpu, 0)
}

/// EAX a prop to copy, EDX the one that takes what is known of it. No flags.
fn absorb_prop(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let (from, to) = (cpu.eax, cpu.edx);
    let at = |base: u32, offset: u32| base.wrapping_add(offset);
    let value = word(mem, at(from, 4))?;
    set_low16(&mut cpu.ecx, value);
    set_word(mem, at(to, 4), value)?;
    for offset in [0x2c, 0x28] {
        cpu.ecx = mem.u32(at(from, offset))?;
        mem.set_u32(at(to, offset), cpu.ecx)?;
    }
    spill(cpu, mem, 4, cpu.esi)?;
    spill(cpu, mem, 8, cpu.edi)?;
    let step = if cpu.eflags & 0x400 == 0 {
        4
    } else {
        4u32.wrapping_neg()
    };
    let (mut source, mut target) = (at(from, 0x58), at(to, 0x58));
    for _ in 0..0x1b {
        mem.set_u32(target, mem.u32(source)?)?;
        source = source.wrapping_add(step);
        target = target.wrapping_add(step);
    }
    cpu.ecx = 0;
    for offset in [0x52, 0x53] {
        let value = mem.u8(at(from, offset))?;
        set_low8(&mut cpu.ecx, value);
        mem.set_u8(at(to, offset), value)?;
    }
    cpu.ecx = mem.u32(at(from, 0x54))?;
    mem.set_u32(at(to, 0x54), cpu.ecx)?;
    for offset in (0x3e..0x52).step_by(4) {
        let value = mem.u32(at(from, offset))?;
        mem.set_u32(at(to, offset), value)?;
        cpu.ecx = value;
    }
    for offset in [0x30, 0x32, 0x33, 0x34, 0x35, 0x31, 0x36] {
        let value = mem.u8(at(from, offset))?;
        set_low8(&mut cpu.ecx, value);
        mem.set_u8(at(to, offset), value)?;
    }
    cpu.eax = mem.u32(at(from, 0x38))?;
    mem.set_u32(at(to, 0x38), cpu.eax)?;
    mem.ret(cpu, 0)
}

/// EAX a prop: a new reference to it in EAX, or none.
fn new_ref(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == NEW_REF {
        cpu.ecx = mem.u32(PROPS)?;
        cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
        let at = index(cpu, cpu.eax);
        cpu.eax = imul(cpu, at, PROP_STRIDE);
        spill(cpu, mem, 4, cpu.esi)?;
        cpu.eax = add(cpu, cpu.eax, cpu.edx);
        cpu.edx = mem.u32(REFS)?;
        spill(cpu, mem, 8, cpu.edi)?;
        cpu.esp = cpu.esp.wrapping_sub(8);
        cpu.edi = cpu.eax;
        return mem.call(cpu, DATUM_NEW, 0x26_a8f5);
    }
    cpu.esi = NONE;
    sub_flags(cpu, cpu.eax, NONE, 32);
    if cpu.eax != NONE {
        cpu.xmm[0] = [0; 16];
        let at = index(cpu, cpu.eax);
        cpu.ecx = imul(cpu, at, REF_STRIDE);
        spill(cpu, mem, 4, cpu.ebx)?;
        let base = mem.u32(cpu.edx.wrapping_add(0x44))?;
        let new = add(cpu, cpu.ecx, base);
        cpu.ecx = new;
        let field = |offset: u32| new.wrapping_add(offset);
        mem.set_u32(field(0x10), 0)?;
        let distance = mem.u32(REF_DISTANCE)?;
        cpu.xmm[0] = u128::from(distance).to_le_bytes();
        cpu.edx = 0;
        logic_flags(cpu, 0);
        let prop = cpu.edi;
        set_word(mem, field(0xc), 0)?;
        mem.set_u32(field(0x14), NONE)?;
        set_word(mem, field(0x1c), 0xffff)?;
        let object = mem.u32(prop.wrapping_add(8))?;
        mem.set_u32(field(0x20), object)?;
        let team = word(mem, prop.wrapping_add(2))?;
        set_word(mem, field(0x18), team)?;
        let state = word(mem, prop.wrapping_add(4))?;
        set_word(mem, field(0x24), state)?;
        mem.set_u32(field(8), NONE)?;
        mem.set_u32(field(4), NONE)?;
        mem.set_u32(field(0x28), distance)?;
        mem.set_u8(field(0x27), 0)?;
        for offset in [0x2c, 0x30, 0x34, 0x38] {
            mem.set_u32(field(offset), NONE)?;
        }
        cpu.ebx = mem.u32(cpu.esp.wrapping_sub(4))?;
    }
    cpu.edi = mem.u32(cpu.esp)?;
    cpu.esi = mem.u32(cpu.esp.wrapping_add(4))?;
    cpu.esp = cpu.esp.wrapping_add(8);
    mem.ret(cpu, 0)
}

/// EAX a clump's record, a prop on the stack: links the prop into the clump
/// and gives each of its actors a reference.
fn add_prop(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x26_a960 => {
            sub_flags(cpu, cpu.esp, 0xc, 32);
            cpu.esp = cpu.esp.wrapping_sub(0xc);
            cpu.ecx = mem.u32(PROPS)?;
            cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
            cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x14))?;
            for value in [cpu.ebx, cpu.ebp, cpu.esi] {
                spill(cpu, mem, 4, value)?;
                cpu.esp = cpu.esp.wrapping_sub(4);
            }
            cpu.esi = mem.u32(cpu.esp.wrapping_add(0x1c))?;
            let at = index(cpu, cpu.esi);
            cpu.ebp = imul(cpu, at, PROP_STRIDE);
            mem.set_u32(cpu.edx.wrapping_add(cpu.ebp).wrapping_add(0x14), cpu.ecx)?;
            cpu.ebx = mem.u32(cpu.eax.wrapping_add(0x18))?;
            spill(cpu, mem, 4, cpu.edi)?;
            cpu.esp = cpu.esp.wrapping_sub(4);
            mem.set_u32(cpu.esp.wrapping_add(0x10), cpu.ebp)?;
            mem.set_u32(cpu.eax.wrapping_add(0x14), cpu.esi)?;
        }
        0x26_a9c5 => {
            sub_flags(cpu, cpu.eax, NONE, 32);
            if cpu.eax != NONE {
                return link_ref(cpu, mem);
            }
        }
        _ => cpu.esi = mem.u32(cpu.esp.wrapping_add(0x20))?,
    }
    sub_flags(cpu, cpu.ebx, NONE, 32);
    if cpu.ebx != NONE {
        cpu.edx = mem.u32(ACTORS)?;
        cpu.edi = mem.u32(cpu.edx.wrapping_add(0x44))?;
        let at = index(cpu, cpu.ebx);
        let offset = imul(cpu, at, ACTOR_STRIDE);
        cpu.eax = add(cpu, offset, cpu.edi);
        mem.set_u32(cpu.esp.wrapping_add(0x14), cpu.ebx)?;
        cpu.ebx = mem.u32(cpu.eax.wrapping_add(0x80))?;
        cpu.eax = cpu.esi;
        return mem.call(cpu, NEW_REF, 0x26_a9c5);
    }
    for register in [&mut cpu.edi, &mut cpu.esi, &mut cpu.ebp, &mut cpu.ebx] {
        *register = mem.u32(cpu.esp)?;
        cpu.esp = cpu.esp.wrapping_add(4);
    }
    cpu.esp = add(cpu, cpu.esp, 0xc);
    mem.ret(cpu, 4)
}

/// The new reference in EAX goes to the head of the prop's chain, then to the
/// actor's.
fn link_ref(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(PROPS)?;
    cpu.esi = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    cpu.edx = mem.u32(REFS)?;
    cpu.edi = mem.u32(cpu.edx.wrapping_add(0x44))?;
    cpu.edx = mem.u32(cpu.esi.wrapping_add(cpu.ebp).wrapping_add(0x18))?;
    let at = index(cpu, cpu.eax);
    cpu.ecx = imul(cpu, at, REF_STRIDE);
    cpu.esi = add(cpu, cpu.esi, cpu.ebp);
    cpu.ecx = add(cpu, cpu.ecx, cpu.edi);
    sub_flags(cpu, cpu.edx, NONE, 32);
    if cpu.edx != NONE {
        let at = index(cpu, cpu.edx);
        cpu.ebp = imul(cpu, at, REF_STRIDE);
        mem.set_u32(cpu.edi.wrapping_add(cpu.ebp).wrapping_add(0x38), cpu.eax)?;
        cpu.ebp = mem.u32(cpu.esp.wrapping_add(0x10))?;
    }
    mem.set_u32(cpu.ecx.wrapping_add(0x34), cpu.edx)?;
    cpu.edx = mem.u32(cpu.esp.wrapping_add(0x20))?;
    mem.set_u32(cpu.esi.wrapping_add(0x18), cpu.eax)?;
    mem.set_u32(cpu.ecx.wrapping_add(8), cpu.edx)?;
    cpu.edx = cpu.eax;
    cpu.eax = mem.u32(cpu.esp.wrapping_add(0x14))?;
    mem.call(cpu, ACTOR_ADD_REF, 0x26_aa1f)
}

/// ECX a reference's record: takes it out of its prop's chain.
fn remove_ref(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let this = cpu.ecx;
    let field = |offset: u32| this.wrapping_add(offset);
    cpu.eax = mem.u32(field(0x38))?;
    cpu.edx = mem.u32(REFS)?;
    spill(cpu, mem, 4, cpu.ebx)?;
    let next = mem.u32(field(0x34))?;
    spill(cpu, mem, 8, cpu.edi)?;
    sub_flags(cpu, cpu.eax, NONE, 32);
    if cpu.eax == NONE {
        cpu.eax = mem.u32(field(8))?;
        let pool = mem.u32(PROPS)?;
        let base = mem.u32(pool.wrapping_add(0x44))?;
        let at = index(cpu, cpu.eax);
        cpu.eax = imul(cpu, at, PROP_STRIDE);
        mem.set_u32(cpu.eax.wrapping_add(base).wrapping_add(0x18), next)?;
    } else {
        let base = mem.u32(cpu.edx.wrapping_add(0x44))?;
        let at = index(cpu, cpu.eax);
        cpu.eax = imul(cpu, at, REF_STRIDE);
        mem.set_u32(cpu.eax.wrapping_add(base).wrapping_add(0x34), next)?;
    }
    cpu.eax = mem.u32(field(0x34))?;
    sub_flags(cpu, cpu.eax, NONE, 32);
    if cpu.eax != NONE {
        cpu.edx = mem.u32(cpu.edx.wrapping_add(0x44))?;
        let previous = mem.u32(field(0x38))?;
        let at = index(cpu, cpu.eax);
        cpu.eax = imul(cpu, at, REF_STRIDE);
        mem.set_u32(cpu.eax.wrapping_add(cpu.edx).wrapping_add(0x38), previous)?;
    }
    for offset in [8, 0x38, 0x34] {
        mem.set_u32(field(offset), NONE)?;
    }
    mem.ret(cpu, 0)
}

/// ECX a prop: AL says whether a reference has acknowledged it.
fn acknowledged(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(PROPS)?;
    cpu.edx = mem.u32(cpu.eax.wrapping_add(0x44))?;
    let at = index(cpu, cpu.ecx);
    cpu.ecx = imul(cpu, at, PROP_STRIDE);
    spill(cpu, mem, 4, cpu.ebx)?;
    cpu.ecx = add(cpu, cpu.ecx, cpu.edx);
    cpu.eax = 1;
    let state = word(mem, cpu.ecx.wrapping_add(4))?;
    sub_flags(cpu, u32::from(state), 1, 16);
    if (state as i16) >= 1 {
        return mem.ret(cpu, 0);
    }
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x18))?;
    spill(cpu, mem, 8, cpu.esi)?;
    let refs = mem.u32(REFS)?;
    let mut links = 0..MAX_LINKS;
    loop {
        sub_flags(cpu, cpu.edx, NONE, 32);
        if cpu.edx == NONE {
            cpu.eax = 0;
            break;
        }
        cpu.ecx = cpu.edx;
        cpu.edx = mem.u32(refs.wrapping_add(0x44))?;
        let at = index(cpu, cpu.ecx);
        cpu.ecx = imul(cpu, at, REF_STRIDE);
        cpu.ecx = add(cpu, cpu.ecx, cpu.edx);
        let state = word(mem, cpu.ecx.wrapping_add(0x24))?;
        sub_flags(cpu, u32::from(state), 1, 16);
        cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x34))?;
        follow(&mut links, cpu.ecx.wrapping_add(0x34))?;
        if (state as i16) >= 1 {
            break;
        }
    }
    mem.ret(cpu, 0)
}

/// EAX a clump, EDI an object: EAX the clump's prop of the object, or of the
/// object's squad when the prop allows it, or none.
fn prop_of_object(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    spill(cpu, mem, 4, cpu.ebx)?;
    spill(cpu, mem, 8, cpu.ebp)?;
    let at = index(cpu, cpu.edi);
    spill(cpu, mem, 12, cpu.esi)?;
    let clump = cpu.eax;
    cpu.eax = at * 3;
    cpu.ecx = mem.u32(OBJECTS)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    cpu.ecx = mem.u32(cpu.edx.wrapping_add(cpu.eax * 4).wrapping_add(8))?;
    let kind = mem.u8(cpu.ecx.wrapping_add(0xaa))?;
    set_low8(&mut cpu.eax, kind);
    let mut squad = NONE;
    sub_flags(cpu, u32::from(kind), 0xc, 8);
    if kind == 0xc {
        cpu.eax = mem.u32(cpu.ecx.wrapping_add(0x134))?;
        logic_flags(cpu, cpu.eax);
        if cpu.eax == 0 {
            cpu.edx = word(mem, cpu.ecx.wrapping_add(0x13a))? as i16 as u32;
            cpu.edx = add(cpu, cpu.edx, cpu.ecx);
            if cpu.edx != 0 {
                squad = mem.u32(cpu.edx.wrapping_add(4))?;
            }
        }
    }
    cpu.ecx = index(cpu, clump);
    let props = mem.u32(PROPS)?;
    let five = cpu.ecx * 5;
    cpu.ecx = mem.u32(CLUMPS)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    let offset = five << 4;
    cpu.edx = mem.u32(offset.wrapping_add(cpu.edx).wrapping_add(0x14))?;
    cpu.eax = offset;
    let mut links = 0..MAX_LINKS;
    loop {
        sub_flags(cpu, cpu.edx, NONE, 32);
        if cpu.edx == NONE {
            cpu.eax = NONE;
            break;
        }
        cpu.eax = mem.u32(props.wrapping_add(0x44))?;
        let at = index(cpu, cpu.edx);
        cpu.ecx = imul(cpu, at, PROP_STRIDE);
        cpu.ecx = add(cpu, cpu.ecx, cpu.eax);
        let object = mem.u32(cpu.ecx.wrapping_add(8))?;
        sub_flags(cpu, object, cpu.edi, 32);
        cpu.eax = cpu.edx;
        cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x14))?;
        follow(&mut links, cpu.ecx.wrapping_add(0x14))?;
        if object == cpu.edi {
            break;
        }
        let shared = mem.u8(cpu.ecx.wrapping_add(0x22))?;
        sub_flags(cpu, u32::from(shared), 0, 8);
        if shared == 0 {
            continue;
        }
        sub_flags(cpu, squad, NONE, 32);
        if squad == NONE {
            continue;
        }
        let theirs = mem.u32(cpu.ecx.wrapping_add(0x1c))?;
        sub_flags(cpu, squad, theirs, 32);
        if squad == theirs {
            break;
        }
    }
    mem.ret(cpu, 0)
}

/// The third argument points at an entry: AX 1 when its float at `+8` is zero,
/// else `0xffff`.
fn searching_next(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(cpu.esp.wrapping_add(0xc))?;
    let bits = mem.u32(cpu.eax.wrapping_add(8))?;
    cpu.xmm[0] = u128::from(bits).to_le_bytes();
    cpu.ecx = NONE;
    let zero = mem.u32(ZERO)?;
    // `ucomiss` raises IE for a signalling NaN and DE for a subnormal.
    let operands = [bits, zero];
    let magnitude = |v: u32| v & 0x7fff_ffff;
    if operands.iter().any(|&v| magnitude(v) > 0x7f80_0000) {
        if operands
            .iter()
            .any(|&v| magnitude(v) > 0x7f80_0000 && v & 0x40_0000 == 0)
        {
            cpu.mxcsr |= 1;
        }
    } else if cpu.mxcsr & 0x40 == 0
        && operands
            .iter()
            .any(|&v| (1..0x80_0000).contains(&magnitude(v)))
    {
        cpu.mxcsr |= 2;
    }
    let (a, b) = (f32::from_bits(bits), f32::from_bits(zero));
    // `lahf`, then `test ah, 0x44`.
    let ah: u8 = match a.partial_cmp(&b) {
        None => 0x47,
        Some(std::cmp::Ordering::Equal) => 0x42,
        Some(std::cmp::Ordering::Less) => 0x03,
        Some(std::cmp::Ordering::Greater) => 0x02,
    };
    test8(cpu, ah & 0x44);
    cpu.eax = if ah & 0x44 == 0x40 {
        1
    } else {
        cpu.eax | 0xffff
    };
    // `mov ax, cx` keeps the high half of EAX, whatever `lahf` put in AH.
    mem.ret(cpu, 0xc)
}

/// ECX a prop, EBX a holder: AL says whether a reference in state 1 or 2 is
/// held by someone else.
fn prop_immediate(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = mem.u32(PROPS)?;
    cpu.edx = mem.u32(cpu.edx.wrapping_add(0x44))?;
    let at = index(cpu, cpu.ecx);
    set_low8(&mut cpu.eax, 0);
    cpu.ecx = imul(cpu, at, PROP_STRIDE);
    spill(cpu, mem, 4, cpu.esi)?;
    let mut next = mem.u32(cpu.ecx.wrapping_add(cpu.edx).wrapping_add(0x18))?;
    spill(cpu, mem, 8, cpu.edi)?;
    let refs = mem.u32(REFS)?;
    let mut links = 0..MAX_LINKS;
    loop {
        sub_flags(cpu, next, NONE, 32);
        if next == NONE {
            break;
        }
        cpu.edx = mem.u32(refs.wrapping_add(0x44))?;
        let at = index(cpu, next);
        cpu.ecx = imul(cpu, at, REF_STRIDE);
        next = mem.u32(cpu.ecx.wrapping_add(cpu.edx).wrapping_add(0x34))?;
        cpu.ecx = add(cpu, cpu.ecx, cpu.edx);
        follow(&mut links, cpu.ecx.wrapping_add(0x34))?;
        let state = word(mem, cpu.ecx.wrapping_add(0x24))?;
        set_low16(&mut cpu.edx, state);
        sub_flags(cpu, u32::from(state), 1, 16);
        if (state as i16) < 1 {
            continue;
        }
        sub_flags(cpu, u32::from(state), 2, 16);
        if (state as i16) > 2 {
            continue;
        }
        let holder = mem.u32(cpu.ecx.wrapping_add(4))?;
        sub_flags(cpu, holder, cpu.ebx, 32);
        if holder != cpu.ebx {
            set_low8(&mut cpu.eax, 1);
            break;
        }
    }
    mem.ret(cpu, 0)
}

/// EAX a clump, an iterator on the stack: starts it at the first actor.
fn first_actor(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(CLUMPS)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    cpu.ecx = mem.u32(cpu.esp.wrapping_add(4))?;
    cpu.eax = clump_offset(cpu, cpu.eax);
    cpu.eax = mem.u32(cpu.eax.wrapping_add(cpu.edx).wrapping_add(0x18))?;
    mem.set_u32(cpu.ecx.wrapping_add(4), cpu.eax)?;
    mem.ret(cpu, 4)
}

/// EAX an actor, an iterator on the stack: starts it at the first reference.
fn first_ref(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(ACTORS)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    cpu.ecx = mem.u32(cpu.esp.wrapping_add(4))?;
    let at = index(cpu, cpu.eax);
    cpu.eax = imul(cpu, at, ACTOR_STRIDE);
    cpu.eax = mem.u32(cpu.eax.wrapping_add(cpu.edx).wrapping_add(0x58))?;
    mem.set_u32(cpu.ecx.wrapping_add(4), cpu.eax)?;
    mem.ret(cpu, 4)
}

/// EDX a reference iterator: EAX the next record, or zero.
fn next_ref(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(cpu.edx.wrapping_add(4))?;
    cpu.eax = 0;
    sub_flags(cpu, cpu.ecx, NONE, 32);
    if cpu.ecx != NONE {
        let at = index(cpu, cpu.ecx);
        cpu.eax = imul(cpu, at, REF_STRIDE);
        spill(cpu, mem, 4, cpu.esi)?;
        let refs = mem.u32(REFS)?;
        let base = mem.u32(refs.wrapping_add(0x44))?;
        cpu.eax = add(cpu, cpu.eax, base);
        mem.set_u32(cpu.edx, cpu.ecx)?;
        cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x2c))?;
        mem.set_u32(cpu.edx.wrapping_add(4), cpu.ecx)?;
    }
    mem.ret(cpu, 0)
}

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    METHODS.iter().map(|m| m.entry)
}

/// The callees the lift must keep.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    [DATUM_NEW, NEW_REF, ACTOR_ADD_REF, REMOVE_REF].into_iter()
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|root| root.feature == FEATURE) {
        let entry = root.entry;
        let index = METHODS
            .binary_search_by_key(&entry, |m| m.entry)
            .map_err(|_| anyhow::anyhow!("unknown clump query at {entry:#x}"))?;
        let method = &METHODS[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && method.resumes.iter().all(|&pc| !dispatch.resume_claimed(pc)),
            "duplicate clump query or resume at {entry:#x}"
        );
        ensure!(
            fnv1a(x.bytes_at(entry, method.len)?) == method.hash,
            "unexpected clump query at {entry:#x}"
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
