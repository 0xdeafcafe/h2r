//! `character_definitions` and `swarms`: the walks up a character tag's parents
//! for a property block, and the swarm and creature maintenance over them.
//! Each leaves the registers, flags, XMM and MXCSR state and stack bytes
//! retail's body leaves, and every callee stays one guest call. See
//! docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{fnv64 as hash, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, logic_flags, sub_flags};
use ir::SseOp;
use runtime::guest::{Access, FaultReason};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

#[cfg(test)]
mod tests;

pub(crate) const FEATURE: &str = "host:actor_definition";
pub(crate) const NAME: &str = "Actor definition";

/// The object data array; its headers are at `+0x44`.
const OBJECTS: u32 = 0x004e_0300;
const SCENARIO_STRUCTURE: u32 = 0x004f_55d0;
/// The actor data array; its `0x888`-byte actors are at `+0x44`.
const ACTORS: u32 = 0x004f_55f0;
/// The swarm data array; its `0x34`-byte swarms are at `+0x44`.
const SWARMS: u32 = 0x0050_44c8;
const TAGS: u32 = 0x004e_3b44;
const ZERO_VECTOR: u32 = 0x0046_8788;

const ITERATE_OBJECTS: u32 = 0x000b_aeb0;
const UPDATE_OBJECT: u32 = 0x000b_7360;
const OBJECT_POSITION: u32 = 0x000b_9dd0;
const SET_OBJECT_LOCATION: u32 = 0x000b_9fc0;
const ATTACH_CREATURE: u32 = 0x0011_8fe0;
const ACTOR_WEAPON: u32 = 0x001e_1f20;
const SENSE_FROM: u32 = 0x001e_3a00;
const WEAPON_PROPERTIES: u32 = 0x001e_5280;
const GRENADE_PROPERTIES: u32 = 0x001e_53e0;
const COMBAT_PROPERTIES: u32 = 0x0027_2a00;
const DETACH: u32 = 0x0028_e160;
const FREEZE_CREATURE: u32 = 0x0028_ff90;

type Step = Result<TransferAbi, GuestFault>;
type Run = fn(&mut CpuAbi, &mut Guest) -> Step;
type Resume = fn(u32, &mut CpuAbi, &mut Guest) -> Step;

/// How an element's index becomes its offset.
#[derive(Clone, Copy)]
enum Stride {
    /// LEAs, which leave the range check's flags.
    Lea(u32),
    /// A shift or IMUL and then an ADD, whose flags stand.
    Add(u32),
}

#[derive(Clone, Copy)]
enum Shape {
    /// ECX a character tag: the first block at `count` up its parents.
    First { count: u32 },
    /// EBX an actor: the element of the block at `count` that the byte at
    /// `select` of its combat properties picks.
    Variant {
        select: u32,
        count: u32,
        stride: Stride,
        /// The return from the combat properties call.
        sites: &'static [u32],
    },
    /// The element whose key is the stack argument, in the blocks at `count`.
    Search {
        count: u32,
        size: u32,
        key: u32,
        /// ECX is an actor, not its character tag.
        actor: bool,
        /// The key is a word.
        word: bool,
    },
    Code {
        run: Run,
        resumes: &'static [u32],
        resume: Resume,
    },
}

struct Body {
    entry: u32,
    /// The retail extent.
    len: u32,
    /// FNV-1a of those bytes.
    hash: u64,
    shape: Shape,
}

const fn first(entry: u32, len: u32, hash: u64, count: u32) -> Body {
    Body {
        entry,
        len,
        hash,
        shape: Shape::First { count },
    }
}

const fn variant(
    entry: u32,
    len: u32,
    hash: u64,
    sites: &'static [u32],
    (select, count): (u32, u32),
    stride: Stride,
) -> Body {
    Body {
        entry,
        len,
        hash,
        shape: Shape::Variant {
            select,
            count,
            stride,
            sites,
        },
    }
}

const fn search(
    entry: u32,
    len: u32,
    hash: u64,
    (count, size, key): (u32, u32, u32),
    actor: bool,
    word: bool,
) -> Body {
    Body {
        entry,
        len,
        hash,
        shape: Shape::Search {
            count,
            size,
            key,
            actor,
            word,
        },
    }
}

const fn leaf(entry: u32, len: u32, hash: u64, run: Run) -> Body {
    calling(entry, len, hash, run, &[], no_resume)
}

const fn calling(
    entry: u32,
    len: u32,
    hash: u64,
    run: Run,
    resumes: &'static [u32],
    resume: Resume,
) -> Body {
    Body {
        entry,
        len,
        hash,
        shape: Shape::Code {
            run,
            resumes,
            resume,
        },
    }
}

// In address order.
#[rustfmt::skip]
const BODIES: &[Body] = &[
    first(0x1e49d0, 51, 0x0bbe_5063_eac9_8e25, 0x44),
    first(0x1e4a10, 51, 0x0668_403d_aa15_35c5, 0x3c),
    first(0x1e4a50, 51, 0x27ea_05f8_24d6_6685, 0x5c),
    first(0x1e4ad0, 57, 0xc104_b386_ecb3_2bfa, 0xbc),
    first(0x1e4b10, 57, 0xc83c_899f_7679_34ba, 0xc4),
    variant(0x1e4b50, 143, 0x81ca_49af_a128_267e, &[0x1e4b89], (0x32, 0x64), Stride::Lea(40)),
    variant(0x1e4be0, 142, 0x0630_6332_fd0d_3bcb, &[0x1e4c19], (0x28, 0x74), Stride::Add(16)),
    variant(0x1e4d10, 154, 0x5e60_69b9_d420_2316, &[0x1e4d49], (0x2a, 0x8c), Stride::Add(64)),
    variant(0x1e4db0, 155, 0x117e_6d38_b908_84cf, &[0x1e4de9], (0x2b, 0x9c), Stride::Lea(20)),
    variant(0x1e4e50, 155, 0x83df_a6e4_ea81_f7f9, &[0x1e4e89], (0x2c, 0xa4), Stride::Lea(36)),
    variant(0x1e4ef0, 154, 0x6f82_999f_f5b8_c235, &[0x1e4f29], (0x2d, 0x94), Stride::Add(0x4c)),
    variant(0x1e4f90, 148, 0x6337_2070_9912_e58f, &[0x1e4fc9], (0x2e, 0x7c), Stride::Add(64)),
    variant(0x1e5030, 140, 0x9a75_a459_81ca_b2b3, &[0x1e5069], (0x2f, 0x6c), Stride::Lea(8)),
    leaf(0x1e51a0, 158, 0x8bae_53ab_21ba_3680, perception_properties),
    calling(0x1e5240, 52, 0xd36e_c8f6_c8a4_d243, actor_weapon_properties, &[0x1e524a, 0x1e526e], weapon_properties_found),
    search(0x1e5280, 128, 0x3849_d0a7_4567_e5be, (0xcc, 0xcc, 8), true, false),
    search(0x1e5300, 125, 0x5725_2d72_3595_704a, (0xd4, 0x10, 4), true, false),
    calling(0x1e5380, 82, 0xc590_ed4d_7501_85d9, actor_grenade_properties, &[0x1e53d0], grenade_properties_found),
    search(0x1e53e0, 110, 0x90e9_fece_35a6_090c, (0xdc, 0x3c, 4), false, true),
    search(0x1e5450, 128, 0xbe73_7264_1539_6502, (0xe4, 0xb4, 4), true, false),
    calling(0x28d9d0, 126, 0x6814_4bf1_2ce2_d1f9, dispose_swarms, &[0x28da01, 0x28da2d], dispose_next),
    leaf(0x28da50, 93, 0xfeb9_9c14_ad54_b824, initialize_creature_state),
    calling(0x28e090, 200, 0xea20_3ae6_6f89_c8ff, attach_swarm, &[0x28e0de, 0x28e0eb], attach_detached),
    leaf(0x28e160, 157, 0x8a72_7bdd_cec1_a382, detach_swarm),
    calling(0x28e2b0, 109, 0x2f31_d16e_d769_1f71, kill_swarm, &[0x28e312], killed_creature),
    calling(0x28e320, 111, 0x2f16_afef_30bb_e1ce, add_creature, &[0x28e387], creature_attached),
    calling(0x28f890, 55, 0x448f_6913_5ca8_a082, refresh_creature, &[0x28f8b2], creature_refreshed),
    calling(0x28f8d0, 390, 0x44a0_ba25_962c_f557, update_input, &[0x28f97f, 0x28fa4e], input_resume),
    calling(0x28fa60, 237, 0xdb09_2852_e5bd_ad55, find_sense_position, &[0x28fb39], sensed_from),
    leaf(0x28fb50, 242, 0xaa59_d74c_674d_747d, creature_from_swarm),
    leaf(0x28fd90, 96, 0x87b1_8bcb_e169_c2f4, flush_prop),
    calling(0x28ff90, 166, 0x88cb_9e00_a63a_56f9, freeze_creature, &[0x28fff7], creature_located),
    calling(0x290040, 100, 0xa412_449d_3ac6_cb13, freeze_swarm, &[0x290095, 0x29009f], frozen_creature),
    leaf(0x290bf0, 84, 0xaaac_3e52_5158_d9e2, set_team),
    leaf(0x290c50, 35, 0x083d_0122_ef61_a678, new_swarm_iterator),
    leaf(0x290c80, 71, 0xb36a_6e7d_1bc9_379f, next_creature),
];

fn no_resume(pc: u32, _: &mut CpuAbi, _: &mut Guest) -> Step {
    unreachable!("a leaf has no resume at {pc:#x}")
}

impl Shape {
    fn run(self, cpu: &mut CpuAbi, mem: &mut Guest, entry: u32) -> Step {
        match self {
            Self::First { count } => first_block(cpu, mem, count),
            Self::Variant { .. } => variant_block(cpu, mem, entry),
            Self::Search {
                count,
                size,
                key,
                actor,
                word,
            } => search_blocks(cpu, mem, (count, size, key), actor, word),
            Self::Code { run, .. } => run(cpu, mem),
        }
    }

    fn resumes(self) -> &'static [u32] {
        match self {
            Self::Variant { sites, .. } => sites,
            Self::Code { resumes, .. } => resumes,
            Self::First { .. } | Self::Search { .. } => &[],
        }
    }
}

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    BODIES.iter().map(|b| b.entry)
}

/// The callees outside this group that the lift must keep.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    [
        ITERATE_OBJECTS,
        UPDATE_OBJECT,
        OBJECT_POSITION,
        SET_OBJECT_LOCATION,
        ATTACH_CREATURE,
        ACTOR_WEAPON,
        SENSE_FROM,
        COMBAT_PROPERTIES,
    ]
    .into_iter()
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let body = BODIES
            .iter()
            .find(|b| b.entry == entry)
            .ok_or_else(|| anyhow::anyhow!("unknown actor definition body at {entry:#x}"))?;
        let resumes = body.shape.resumes();
        ensure!(
            dispatch.override_name(entry).is_none()
                && resumes.iter().all(|&pc| !dispatch.resume_claimed(pc)),
            "duplicate actor definition body or resume at {entry:#x}"
        );
        ensure!(
            hash(x.bytes_at(entry, body.len as usize)?) == body.hash,
            "unexpected actor definition body at {entry:#x}"
        );
        let shape = body.shape;
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            shape.run(cpu, &mut ctx.memory(), entry)
        });
        if !resumes.is_empty() {
            dispatch.implement_resumes(entry, resumes, move |cpu, ctx, pc| {
                let memory = &mut ctx.memory();
                match shape {
                    Shape::Variant {
                        select,
                        count,
                        stride,
                        ..
                    } => variant_picked(cpu, memory, entry, (select, count, stride)),
                    Shape::Code { resume, .. } => resume(pc, cpu, memory),
                    Shape::First { .. } | Shape::Search { .. } => no_resume(pc, cpu, memory),
                }
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

// ---- instruction effects ----

fn read16(mem: &Guest, at: u32) -> Result<u16, GuestFault> {
    Ok(u16::from_le_bytes(mem.read(at)?))
}

fn write16(mem: &mut Guest, at: u32, value: u16) -> Result<(), GuestFault> {
    mem.write(at, value.to_le_bytes())
}

fn sext16(v: u16) -> u32 {
    v as i16 as u32
}

fn set_low8(register: &mut u32, value: u8) {
    *register = *register & !0xff | u32::from(value);
}

fn set_low16(register: &mut u32, value: u16) {
    *register = *register & !0xffff | u32::from(value);
}

/// The dword at `base + offset`.
fn field(mem: &Guest, base: u32, offset: u32) -> Result<u32, GuestFault> {
    mem.u32(base.wrapping_add(offset))
}

fn set_field(mem: &mut Guest, base: u32, offset: u32, value: u32) -> Result<(), GuestFault> {
    mem.set_u32(base.wrapping_add(offset), value)
}

fn add(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(cpu, a, b);
    a.wrapping_add(b)
}

fn logic(cpu: &mut CpuAbi, value: u32) -> u32 {
    logic_flags(cpu, value);
    value
}

/// The flags of an 8-bit result.
fn logic8(cpu: &mut CpuAbi, value: u8) -> u8 {
    logic_flags(cpu, value as i8 as u32);
    value
}

/// `cmp a, b`, answering whether they were equal.
fn is(cpu: &mut CpuAbi, a: u32, b: u32) -> bool {
    sub_flags(cpu, a, b, 32);
    a == b
}

/// `cmp a, b`, answering the signed `a > b`.
fn greater(cpu: &mut CpuAbi, a: u32, b: u32) -> bool {
    sub_flags(cpu, a, b, 32);
    (a as i32) > b as i32
}

/// `cmp a, b`, answering the signed `a < b`.
fn less(cpu: &mut CpuAbi, a: u32, b: u32) -> bool {
    sub_flags(cpu, a, b, 32);
    (a as i32) < b as i32
}

fn and_low(cpu: &mut CpuAbi, value: u32) -> u32 {
    logic(cpu, value & 0xffff)
}

fn imul(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    let product = i64::from(a as i32) * i64::from(b as i32);
    let cut = i64::from(product as i32) != product;
    cpu.eflags = (cpu.eflags & !0x8d5) | if cut { 0x801 } else { 0 };
    cpu.eflags_defined = (cpu.eflags_defined & !0x8d5) | 0x801;
    product as u32
}

/// `shl value, count`, for counts from 2 to 31.
fn shl(cpu: &mut CpuAbi, value: u32, count: u32) -> u32 {
    let result = value << count;
    logic_flags(cpu, result);
    cpu.eflags = (cpu.eflags & !0x800) | ((value >> (32 - count)) & 1);
    cpu.eflags_defined &= !0x800;
    result
}

/// `inc word ptr`: CF is preserved.
fn inc_word(cpu: &mut CpuAbi, mem: &mut Guest, at: u32) -> Result<(), GuestFault> {
    let old = read16(mem, at)?;
    let new = old.wrapping_add(1);
    write16(mem, at, new)?;
    let flags = u32::from((new as u8).count_ones() % 2 == 0) << 2
        | u32::from(old & 0xf == 0xf) << 4
        | u32::from(new == 0) << 6
        | u32::from(new & 0x8000 != 0) << 7
        | u32::from(old == 0x7fff) << 11;
    cpu.eflags = (cpu.eflags & !0x8d4) | flags;
    cpu.eflags_defined |= 0x8d4;
    Ok(())
}

/// The object header of `[headers + index * 12]`: EAX-style registers are
/// left holding `index * 3`.
fn slot(cpu: &mut CpuAbi, handle: u32) -> u32 {
    and_low(cpu, handle) * 3
}

fn body_at(mem: &Guest, headers: u32, slot: u32) -> Result<u32, GuestFault> {
    field(mem, headers.wrapping_add(slot.wrapping_mul(4)), 8)
}

/// `movsx r, word ptr [body+0x13a]; add r, body`: the creature component,
/// zero flag set when there is none.
fn component(cpu: &mut CpuAbi, mem: &Guest, body: u32) -> Result<u32, GuestFault> {
    let offset = sext16(read16(mem, body.wrapping_add(0x13a))?);
    Ok(add(cpu, offset, body))
}

/// The string instructions' step: down with DF set.
fn step(cpu: &CpuAbi) -> u32 {
    if cpu.eflags & 0x400 == 0 {
        4
    } else {
        4u32.wrapping_neg()
    }
}

/// `movss` from memory: the upper lanes clear.
fn load_ss(cpu: &mut CpuAbi, mem: &Guest, register: usize, at: u32) -> Result<(), GuestFault> {
    cpu.xmm[register] = u128::from(mem.u32(at)?).to_le_bytes();
    Ok(())
}

fn store_ss(cpu: &CpuAbi, mem: &mut Guest, register: usize, at: u32) -> Result<(), GuestFault> {
    let [a, b, c, d, ..] = cpu.xmm[register];
    mem.write(at, [a, b, c, d])
}

fn low_ss(cpu: &CpuAbi, register: usize) -> u32 {
    u128::from_le_bytes(cpu.xmm[register]) as u32
}

/// A scalar operation on XMM `register`; an unmasked exception leaves it.
fn scalar(cpu: &mut CpuAbi, op: SseOp, register: usize, source: u32) -> Result<u128, GuestFault> {
    let args = [u128::from_le_bytes(cpu.xmm[register]), source.into()];
    ir::interp::sse_op(&mut cpu.mxcsr, op, &args).map_err(|_| GuestFault {
        addr: 0,
        len: 0,
        access: Access::Execute,
        reason: FaultReason::InvalidOperation,
    })
}

fn ss(cpu: &mut CpuAbi, op: SseOp, register: usize, source: u32) -> Result<(), GuestFault> {
    cpu.xmm[register] = scalar(cpu, op, register, source)?.to_le_bytes();
    Ok(())
}

/// A scalar operation on two registers.
fn ss_reg(cpu: &mut CpuAbi, op: SseOp, register: usize, source: usize) -> Result<(), GuestFault> {
    let source = low_ss(cpu, source);
    ss(cpu, op, register, source)
}

/// `comiss`, answering whether `JA` is taken.
fn above(cpu: &mut CpuAbi, register: usize, source: usize) -> Result<bool, GuestFault> {
    let source = low_ss(cpu, source);
    let flags = scalar(cpu, SseOp::Comiss, register, source)? as u32;
    cpu.eflags = (cpu.eflags & !0x8d5) | flags;
    cpu.eflags_defined |= 0x8d5;
    Ok(flags == 0)
}

// ---- character definitions ----

fn first_block(cpu: &mut CpuAbi, mem: &mut Guest, count: u32) -> Step {
    cpu.eax = logic(cpu, 0);
    if is(cpu, cpu.ecx, u32::MAX) {
        return mem.ret(cpu, 0);
    }
    cpu.edx = mem.u32(TAGS)?;
    push(cpu, mem, cpu.esi)?;
    loop {
        cpu.ecx = and_low(cpu, cpu.ecx);
        cpu.ecx = shl(cpu, cpu.ecx, 4);
        cpu.ecx = field(mem, cpu.ecx.wrapping_add(cpu.edx), 8)?;
        cpu.esi = field(mem, cpu.ecx, count)?;
        logic_flags(cpu, cpu.esi);
        if cpu.esi as i32 > 0 {
            cpu.eax = field(mem, cpu.ecx, count + 4)?;
            break;
        }
        cpu.ecx = field(mem, cpu.ecx, 8)?;
        if is(cpu, cpu.ecx, u32::MAX) {
            break;
        }
    }
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// The offset of the return from the combat properties call.
const VARIANT_RESUME: u32 = 0x39;

fn variant_block(cpu: &mut CpuAbi, mem: &mut Guest, entry: u32) -> Step {
    cpu.ecx = mem.u32(ACTORS)?;
    cpu.edx = field(mem, cpu.ecx, 0x44)?;
    cpu.eax = and_low(cpu, cpu.ebx);
    cpu.eax = imul(cpu, cpu.eax, 0x888);
    push(cpu, mem, cpu.esi)?;
    cpu.esi = field(mem, cpu.eax.wrapping_add(cpu.edx), 0x54)?;
    cpu.eax = logic(cpu, 0);
    if is(cpu, cpu.esi, u32::MAX) {
        cpu.esi = pop(cpu, mem)?;
        return mem.ret(cpu, 0);
    }
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = mem.u32(TAGS)?;
    push(cpu, mem, cpu.edi)?;
    combat_properties(cpu, mem, entry)
}

fn combat_properties(cpu: &mut CpuAbi, mem: &mut Guest, entry: u32) -> Step {
    cpu.ecx = cpu.ebx;
    cpu.edi = logic(cpu, 0);
    mem.call(cpu, COMBAT_PROPERTIES, entry + VARIANT_RESUME)
}

/// EAX the actor's combat properties, or zero.
fn variant_picked(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    entry: u32,
    (select, count, stride): (u32, u32, Stride),
) -> Step {
    logic_flags(cpu, cpu.eax);
    if cpu.eax != 0 {
        let pick = mem.u8(cpu.eax.wrapping_add(select))?;
        set_low8(&mut cpu.ecx, pick);
        if logic8(cpu, pick) != 0 {
            set_low16(&mut cpu.edi, pick as i8 as u16);
            cpu.edi = cpu.edi.wrapping_sub(1);
        } else {
            let index = read16(mem, cpu.eax.wrapping_add(0x24))?;
            set_low16(&mut cpu.edi, index);
        }
    }
    cpu.esi = and_low(cpu, cpu.esi);
    cpu.esi = shl(cpu, cpu.esi, 4);
    cpu.esi = field(mem, cpu.esi.wrapping_add(cpu.ebp), 8)?;
    cpu.eax = field(mem, cpu.esi, count)?;
    logic_flags(cpu, cpu.eax);
    if cpu.eax as i32 <= 0 {
        cpu.esi = field(mem, cpu.esi, 8)?;
        if !is(cpu, cpu.esi, u32::MAX) {
            return combat_properties(cpu, mem, entry);
        }
        cpu.edi = pop(cpu, mem)?;
        cpu.ebp = pop(cpu, mem)?;
        cpu.eax = logic(cpu, 0);
    } else {
        cpu.ecx = field(mem, cpu.esi, count)?;
        cpu.eax = sext16(cpu.edi as u16);
        if less(cpu, cpu.eax, cpu.ecx) {
            cpu.ecx = field(mem, cpu.esi, count + 4)?;
            cpu.edi = pop(cpu, mem)?;
            match stride {
                Stride::Lea(size) => {
                    let offset = cpu.eax.wrapping_mul(size);
                    cpu.ebp = pop(cpu, mem)?;
                    cpu.eax = cpu.ecx.wrapping_add(offset);
                }
                Stride::Add(size) => {
                    let offset = cpu.eax.wrapping_mul(size);
                    cpu.ebp = pop(cpu, mem)?;
                    cpu.eax = add(cpu, offset, cpu.ecx);
                }
            }
        } else {
            cpu.eax = field(mem, cpu.esi, count + 4)?;
            cpu.edi = pop(cpu, mem)?;
            cpu.ebp = pop(cpu, mem)?;
        }
    }
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn search_blocks(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    (count, size, key): (u32, u32, u32),
    actor: bool,
    word: bool,
) -> Step {
    if actor {
        cpu.edx = mem.u32(ACTORS)?;
        cpu.edx = field(mem, cpu.edx, 0x44)?;
        cpu.ecx = and_low(cpu, cpu.ecx);
        cpu.ecx = imul(cpu, cpu.ecx, 0x888);
        cpu.ecx = field(mem, cpu.ecx.wrapping_add(cpu.edx), 0x54)?;
    }
    cpu.eax = logic(cpu, 0);
    let none = is(cpu, cpu.ecx, u32::MAX);
    push(cpu, mem, cpu.ebp)?;
    if word {
        let wanted = read16(mem, cpu.esp.wrapping_add(8))?;
        set_low16(&mut cpu.ebp, wanted);
    } else {
        cpu.ebp = field(mem, cpu.esp, 8)?;
    }
    if !none {
        cpu.eax = mem.u32(TAGS)?;
        push(cpu, mem, cpu.ebx)?;
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, cpu.edi)?;
        let found = 'tags: loop {
            cpu.ecx = and_low(cpu, cpu.ecx);
            cpu.ecx = shl(cpu, cpu.ecx, 4);
            cpu.edx = field(mem, cpu.ecx.wrapping_add(cpu.eax), 8)?;
            cpu.esi = field(mem, cpu.edx, count)?;
            cpu.edi = logic(cpu, 0);
            logic_flags(cpu, cpu.esi);
            if cpu.esi as i32 > 0 {
                cpu.ebx = field(mem, cpu.edx, count + 4)?;
                cpu.ecx = logic(cpu, 0);
                loop {
                    cpu.ecx = add(cpu, cpu.ecx.wrapping_mul(size), cpu.ebx);
                    let at = cpu.ecx.wrapping_add(key);
                    let equal = if word {
                        let value = read16(mem, at)?;
                        sub_flags(cpu, value.into(), cpu.ebp, 16);
                        value == cpu.ebp as u16
                    } else {
                        let value = mem.u32(at)?;
                        is(cpu, value, cpu.ebp)
                    };
                    if equal {
                        break 'tags true;
                    }
                    cpu.edi = cpu.edi.wrapping_add(1);
                    cpu.ecx = sext16(cpu.edi as u16);
                    if !less(cpu, cpu.ecx, cpu.esi) {
                        break;
                    }
                }
            }
            cpu.ecx = field(mem, cpu.edx, 8)?;
            if is(cpu, cpu.ecx, u32::MAX) {
                break false;
            }
        };
        cpu.edi = pop(cpu, mem)?;
        cpu.esi = pop(cpu, mem)?;
        if found {
            cpu.eax = cpu.ecx;
            cpu.ebx = pop(cpu, mem)?;
        } else {
            cpu.ebx = pop(cpu, mem)?;
            cpu.eax = logic(cpu, 0);
        }
    }
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// EAX an actor: AL.. the perception properties its state calls for.
fn perception_properties(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(ACTORS)?;
    cpu.eax = and_low(cpu, cpu.eax);
    cpu.eax = imul(cpu, cpu.eax, 0x888);
    push(cpu, mem, cpu.esi)?;
    let actors = field(mem, cpu.ecx, 0x44)?;
    cpu.eax = add(cpu, cpu.eax, actors);
    cpu.esi = cpu.eax;
    cpu.ecx = field(mem, cpu.esi, 0x54)?;
    cpu.eax = logic(cpu, 0);
    if is(cpu, cpu.ecx, u32::MAX) {
        cpu.esi = pop(cpu, mem)?;
        return mem.ret(cpu, 0);
    }
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(TAGS)?;
    loop {
        cpu.ecx = and_low(cpu, cpu.ecx);
        cpu.ecx = shl(cpu, cpu.ecx, 4);
        cpu.ecx = field(mem, cpu.ecx.wrapping_add(cpu.edi), 8)?;
        cpu.edx = field(mem, cpu.ecx, 0x4c)?;
        // Which of the block's elements, 0x34 bytes each.
        let mut element = None;
        if greater(cpu, cpu.edx, 1) {
            let prop = field(mem, cpu.esi, 0x26c)?;
            if !is(cpu, prop, u32::MAX) {
                element = Some(0x34);
            }
        }
        if element.is_none() && greater(cpu, cpu.edx, 2) {
            let level = read16(mem, cpu.esi.wrapping_add(0x86))?;
            sub_flags(cpu, level.into(), 4, 16);
            if level as i16 >= 4 {
                element = Some(0x68);
            }
        }
        if element.is_none() && greater(cpu, cpu.edx, 3) {
            let level = read16(mem, cpu.esi.wrapping_add(0x86))?;
            sub_flags(cpu, level.into(), 1, 16);
            if level as i16 <= 1 {
                element = Some(0x9c);
            }
        }
        if let Some(offset) = element {
            cpu.eax = field(mem, cpu.ecx, 0x50)?;
            cpu.edi = pop(cpu, mem)?;
            cpu.eax = add(cpu, cpu.eax, offset);
            break;
        }
        logic_flags(cpu, cpu.edx);
        if cpu.edx as i32 > 0 {
            cpu.eax = field(mem, cpu.ecx, 0x50)?;
            cpu.edi = pop(cpu, mem)?;
            break;
        }
        cpu.ecx = field(mem, cpu.ecx, 8)?;
        if is(cpu, cpu.ecx, u32::MAX) {
            cpu.edi = pop(cpu, mem)?;
            break;
        }
    }
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// ESI an actor: its weapon's properties.
fn actor_weapon_properties(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.edi)?;
    cpu.eax = cpu.esi;
    cpu.edi = logic(cpu, 0);
    mem.call(cpu, ACTOR_WEAPON, 0x1e524a)
}

fn weapon_properties_found(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x1e524a {
        if !is(cpu, cpu.eax, u32::MAX) {
            cpu.ecx = mem.u32(OBJECTS)?;
            cpu.edx = field(mem, cpu.ecx, 0x44)?;
            cpu.eax = slot(cpu, cpu.eax);
            cpu.eax = body_at(mem, cpu.edx, cpu.eax)?;
            cpu.ecx = mem.u32(cpu.eax)?;
            push(cpu, mem, cpu.ecx)?;
            cpu.ecx = cpu.esi;
            return mem.call(cpu, WEAPON_PROPERTIES, 0x1e526e);
        }
        cpu.eax = cpu.edi;
    }
    cpu.edi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// ECX an actor: the properties of the grenade its unit carries.
fn actor_grenade_properties(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = mem.u32(ACTORS)?;
    cpu.ecx = and_low(cpu, cpu.ecx);
    cpu.ecx = imul(cpu, cpu.ecx, 0x888);
    push(cpu, mem, cpu.esi)?;
    cpu.esi = field(mem, cpu.edx, 0x44)?;
    cpu.edx = field(mem, cpu.ecx.wrapping_add(cpu.esi), 0x18)?;
    cpu.ecx = add(cpu, cpu.ecx, cpu.esi);
    cpu.eax = logic(cpu, 0);
    if !is(cpu, cpu.edx, u32::MAX) {
        cpu.esi = mem.u32(OBJECTS)?;
        cpu.esi = field(mem, cpu.esi, 0x44)?;
        cpu.edx = slot(cpu, cpu.edx);
        cpu.edx = body_at(mem, cpu.esi, cpu.edx)?;
        let kind = mem.u8(cpu.edx.wrapping_add(0x23c))? as i8 as u16;
        set_low16(&mut cpu.edx, kind);
        sub_flags(cpu, kind.into(), 0xffff, 16);
        if kind != 0xffff {
            cpu.ecx = field(mem, cpu.ecx, 0x54)?;
            push(cpu, mem, cpu.edx)?;
            return mem.call(cpu, GRENADE_PROPERTIES, 0x1e53d0);
        }
    }
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn grenade_properties_found(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

// ---- swarms ----

fn dispose_swarms(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esp = cpu.esp.wrapping_sub(0x10);
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.esi)?;
    cpu.eax = cpu.esp.wrapping_add(8);
    cpu.ebx = logic(cpu, 0);
    cpu.esi = logic(cpu, u32::MAX);
    push(cpu, mem, cpu.eax)?;
    set_field(mem, cpu.esp, 0x18, 0x8686_8686)?;
    set_field(mem, cpu.esp, 0x0c, 0x1000)?;
    mem.set_u8(cpu.esp.wrapping_add(0x10), cpu.ebx as u8)?;
    write16(mem, cpu.esp.wrapping_add(0x12), cpu.ebx as u16)?;
    set_field(mem, cpu.esp, 0x14, cpu.esi)?;
    mem.call(cpu, ITERATE_OBJECTS, 0x28da01)
}

fn dispose_next(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if !is(cpu, cpu.eax, cpu.ebx) {
        let creature = field(mem, cpu.eax, 0x134)?;
        if is(cpu, creature, cpu.ebx) {
            cpu.ecx = sext16(read16(mem, cpu.eax.wrapping_add(0x13a))?);
            cpu.ecx = add(cpu, cpu.ecx, cpu.eax);
            if !is(cpu, cpu.ecx, cpu.ebx) {
                set_field(mem, cpu.ecx, 8, cpu.esi)?;
                set_field(mem, cpu.ecx, 4, cpu.esi)?;
                set_field(mem, cpu.ecx, 0x0c, cpu.esi)?;
            }
        }
        cpu.ecx = cpu.esp.wrapping_add(8);
        push(cpu, mem, cpu.ecx)?;
        return mem.call(cpu, ITERATE_OBJECTS, 0x28da2d);
    }
    // Retail has the tail twice: an empty walk goes through EAX.
    let swarms = mem.u32(SWARMS)?;
    if pc == 0x28da01 {
        cpu.eax = swarms;
    } else {
        cpu.edx = swarms;
    }
    cpu.esi = pop(cpu, mem)?;
    mem.set_u8(swarms.wrapping_add(0x29), cpu.ebx as u8)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0x10);
    mem.ret(cpu, 0)
}

/// EAX a creature state.
fn initialize_creature_state(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(ZERO_VECTOR)?;
    push(cpu, mem, cpu.ebp)?;
    write16(mem, cpu.eax, 0)?;
    push(cpu, mem, cpu.esi)?;
    cpu.edx = logic(cpu, u32::MAX);
    for offset in [4, 0x10, 0x0c, 0x20, 8] {
        set_field(mem, cpu.eax, offset, cpu.edx)?;
    }
    push(cpu, mem, cpu.edi)?;
    cpu.esi = cpu.eax.wrapping_add(0x14);
    cpu.edi = cpu.ecx;
    cpu.ebp = mem.u32(cpu.edi)?;
    mem.set_u32(cpu.esi, cpu.ebp)?;
    cpu.ebp = field(mem, cpu.edi, 4)?;
    set_field(mem, cpu.esi, 4, cpu.ebp)?;
    cpu.edi = field(mem, cpu.edi, 8)?;
    set_field(mem, cpu.esi, 8, cpu.edi)?;
    set_field(mem, cpu.eax, 0x50, cpu.edx)?;
    mem.set_u8(cpu.eax.wrapping_add(0x56), 0)?;
    write16(mem, cpu.eax.wrapping_add(0x66), 0)?;
    write16(mem, cpu.eax.wrapping_add(0x64), cpu.edx as u16)?;
    cpu.edx = mem.u32(cpu.ecx)?;
    cpu.eax = add(cpu, cpu.eax, 0x74);
    mem.set_u32(cpu.eax, cpu.edx)?;
    cpu.edx = field(mem, cpu.ecx, 4)?;
    cpu.edi = pop(cpu, mem)?;
    set_field(mem, cpu.eax, 4, cpu.edx)?;
    cpu.ecx = field(mem, cpu.ecx, 8)?;
    cpu.esi = pop(cpu, mem)?;
    set_field(mem, cpu.eax, 8, cpu.ecx)?;
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// Stack: an actor and a swarm.
fn attach_swarm(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = field(mem, cpu.esp, 4)?;
    cpu.eax = mem.u32(ACTORS)?;
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = field(mem, cpu.esp, 0x10)?;
    push(cpu, mem, cpu.esi)?;
    cpu.edx = mem.u32(SWARMS)?;
    cpu.ebx = field(mem, cpu.edx, 0x44)?;
    cpu.esi = and_low(cpu, cpu.ecx);
    cpu.esi = imul(cpu, cpu.esi, 0x888);
    push(cpu, mem, cpu.edi)?;
    cpu.edi = field(mem, cpu.eax, 0x44)?;
    cpu.eax = field(mem, cpu.esi.wrapping_add(cpu.edi), 0x1c)?;
    cpu.esi = add(cpu, cpu.esi, cpu.edi);
    cpu.edi = and_low(cpu, cpu.ebp);
    cpu.edi = imul(cpu, cpu.edi, 0x34);
    cpu.ebx = add(cpu, cpu.ebx, cpu.edi);
    if is(cpu, cpu.eax, cpu.ebp) {
        return attached(cpu, mem);
    }
    if !is(cpu, cpu.eax, u32::MAX) {
        cpu.eax = cpu.ecx;
        return mem.call(cpu, DETACH, 0x28e0de);
    }
    detach_other(cpu, mem)
}

fn detach_other(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = field(mem, cpu.ebx, 4)?;
    if !is(cpu, cpu.eax, u32::MAX) {
        return mem.call(cpu, DETACH, 0x28e0eb);
    }
    link_swarm(cpu, mem)
}

fn attach_detached(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x28e0de {
        detach_other(cpu, mem)
    } else {
        link_swarm(cpu, mem)
    }
}

/// Joins actor and swarm, then points each creature at the actor.
fn link_swarm(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = field(mem, cpu.esp, 0x14)?;
    cpu.ecx = mem.u32(SWARMS)?;
    set_field(mem, cpu.esi, 0x1c, cpu.ebp)?;
    cpu.esi = mem.u32(OBJECTS)?;
    set_field(mem, cpu.ebx, 4, cpu.eax)?;
    cpu.edx = field(mem, cpu.ecx, 0x44)?;
    cpu.eax = field(mem, cpu.edi.wrapping_add(cpu.edx), 0x18)?;
    while !is(cpu, cpu.eax, u32::MAX) {
        cpu.ecx = field(mem, cpu.esi, 0x44)?;
        cpu.eax = slot(cpu, cpu.eax);
        cpu.ecx = body_at(mem, cpu.ecx, cpu.eax)?;
        cpu.edx = field(mem, cpu.ecx, 0x134)?;
        logic_flags(cpu, cpu.edx);
        let mut next = None;
        if cpu.edx == 0 {
            cpu.eax = component(cpu, mem, cpu.ecx)?;
            if cpu.eax != 0 {
                next = Some(field(mem, cpu.eax, 0x0c)?);
            }
        }
        cpu.eax = match next {
            Some(value) => value,
            None => logic(cpu, u32::MAX),
        };
        logic_flags(cpu, cpu.edx);
        if cpu.edx != 0 {
            continue;
        }
        cpu.edx = component(cpu, mem, cpu.ecx)?;
        if cpu.edx == 0 {
            continue;
        }
        cpu.ecx = field(mem, cpu.esp, 0x14)?;
        set_field(mem, cpu.edx, 4, cpu.ecx)?;
    }
    attached(cpu, mem)
}

fn attached(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

/// EAX an actor: parts it from its swarm.
fn detach_swarm(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(ACTORS)?;
    cpu.edx = field(mem, cpu.ecx, 0x44)?;
    cpu.eax = and_low(cpu, cpu.eax);
    cpu.eax = imul(cpu, cpu.eax, 0x888);
    cpu.eax = add(cpu, cpu.eax, cpu.edx);
    cpu.edx = cpu.eax;
    cpu.eax = field(mem, cpu.edx, 0x1c)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = logic(cpu, u32::MAX);
    if !is(cpu, cpu.eax, cpu.edi) {
        cpu.ecx = and_low(cpu, cpu.eax);
        cpu.ecx = imul(cpu, cpu.ecx, 0x34);
        push(cpu, mem, cpu.ebx)?;
        push(cpu, mem, cpu.esi)?;
        cpu.esi = mem.u32(SWARMS)?;
        cpu.ebx = field(mem, cpu.esi, 0x44)?;
        cpu.eax = and_low(cpu, cpu.eax);
        cpu.ecx = add(cpu, cpu.ecx, cpu.ebx);
        cpu.eax = imul(cpu, cpu.eax, 0x34);
        set_field(mem, cpu.edx, 0x1c, cpu.edi)?;
        set_field(mem, cpu.ecx, 4, cpu.edi)?;
        cpu.edx = field(mem, cpu.esi, 0x44)?;
        cpu.eax = field(mem, cpu.eax.wrapping_add(cpu.edx), 0x18)?;
        cpu.esi = mem.u32(OBJECTS)?;
        while !is(cpu, cpu.eax, cpu.edi) {
            cpu.ecx = field(mem, cpu.esi, 0x44)?;
            cpu.eax = slot(cpu, cpu.eax);
            cpu.ecx = body_at(mem, cpu.ecx, cpu.eax)?;
            cpu.edx = field(mem, cpu.ecx, 0x134)?;
            logic_flags(cpu, cpu.edx);
            let mut next = None;
            if cpu.edx == 0 {
                cpu.eax = component(cpu, mem, cpu.ecx)?;
                if cpu.eax != 0 {
                    next = Some(field(mem, cpu.eax, 0x0c)?);
                }
            }
            cpu.eax = next.unwrap_or(cpu.edi);
            logic_flags(cpu, cpu.edx);
            if cpu.edx != 0 {
                continue;
            }
            cpu.edx = component(cpu, mem, cpu.ecx)?;
            if cpu.edx != 0 {
                set_field(mem, cpu.edx, 4, cpu.edi)?;
            }
        }
        cpu.esi = pop(cpu, mem)?;
        cpu.ebx = pop(cpu, mem)?;
    }
    cpu.edi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// EAX a swarm, BL whether silently: kills its creatures.
fn kill_swarm(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(SWARMS)?;
    cpu.edx = field(mem, cpu.ecx, 0x44)?;
    cpu.eax = and_low(cpu, cpu.eax);
    cpu.eax = imul(cpu, cpu.eax, 0x34);
    cpu.eax = field(mem, cpu.eax.wrapping_add(cpu.edx), 0x18)?;
    if is(cpu, cpu.eax, u32::MAX) {
        return mem.ret(cpu, 0);
    }
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(OBJECTS)?;
    push(cpu, mem, cpu.esi)?;
    kill_creature(cpu, mem)
}

fn kill_creature(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = field(mem, cpu.edi, 0x44)?;
    cpu.ecx = slot(cpu, cpu.eax);
    cpu.ecx = body_at(mem, cpu.edx, cpu.ecx)?;
    cpu.edx = field(mem, cpu.ecx, 0x134)?;
    logic_flags(cpu, cpu.edx);
    if cpu.edx == 0 {
        cpu.esi = component(cpu, mem, cpu.ecx)?;
        if cpu.esi != 0 {
            let bit = if logic8(cpu, cpu.ebx as u8) != 0 {
                0x40
            } else {
                0x20
            };
            let at = cpu.ecx.wrapping_add(0x10a);
            let flags = logic8(cpu, mem.u8(at)? | bit);
            mem.set_u8(at, flags)?;
            return mem.call(cpu, UPDATE_OBJECT, 0x28e312);
        }
    }
    killed(cpu, mem)
}

fn killed_creature(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = field(mem, cpu.esi, 0x0c)?;
    if !is(cpu, cpu.eax, u32::MAX) {
        return kill_creature(cpu, mem);
    }
    killed(cpu, mem)
}

fn killed(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esi = pop(cpu, mem)?;
    cpu.edi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// EBX a swarm, EDI a creature: AL whether it joined.
fn add_creature(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(SWARMS)?;
    cpu.edx = field(mem, cpu.ecx, 0x44)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = and_low(cpu, cpu.ebx);
    cpu.esi = imul(cpu, cpu.esi, 0x34);
    cpu.ecx = and_low(cpu, cpu.edi);
    cpu.esi = add(cpu, cpu.esi, cpu.edx);
    cpu.edx = cpu.ecx * 3;
    cpu.ecx = mem.u32(OBJECTS)?;
    cpu.ecx = field(mem, cpu.ecx, 0x44)?;
    cpu.edx = body_at(mem, cpu.ecx, cpu.edx)?;
    cpu.ecx = field(mem, cpu.edx, 0x134)?;
    let al = logic8(cpu, 0);
    set_low8(&mut cpu.eax, al);
    logic_flags(cpu, cpu.ecx);
    if cpu.ecx == 0 {
        cpu.ecx = component(cpu, mem, cpu.edx)?;
        if cpu.ecx != 0 {
            let owner = field(mem, cpu.ecx, 8)?;
            if is(cpu, owner, u32::MAX) {
                cpu.edx = field(mem, cpu.esi, 0x18)?;
                set_field(mem, cpu.ecx, 0x0c, cpu.edx)?;
                set_field(mem, cpu.esi, 0x18, cpu.edi)?;
                set_field(mem, cpu.ecx, 8, cpu.ebx)?;
                cpu.eax = field(mem, cpu.esi, 4)?;
                set_field(mem, cpu.ecx, 4, cpu.eax)?;
                set_low8(&mut cpu.ecx, 1);
                cpu.eax = cpu.edi;
                return mem.call(cpu, ATTACH_CREATURE, 0x28e387);
            }
        }
    }
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn creature_attached(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    inc_word(cpu, mem, cpu.esi.wrapping_add(0x14))?;
    set_low8(&mut cpu.eax, 1);
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// EAX a creature, EDI its state.
fn refresh_creature(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = mem.u32(OBJECTS)?;
    cpu.edx = field(mem, cpu.edx, 0x44)?;
    cpu.ecx = cpu.eax;
    push(cpu, mem, cpu.ebx)?;
    cpu.ecx = and_low(cpu, cpu.ecx);
    push(cpu, mem, cpu.esi)?;
    cpu.ecx *= 3;
    cpu.ebx = body_at(mem, cpu.edx, cpu.ecx)?;
    cpu.esi = cpu.edi.wrapping_add(0x14);
    mem.call(cpu, OBJECT_POSITION, 0x28f8b2)
}

/// `[state+0x20]` cleared and bit 0 set when the body has a parent.
fn note_parent(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    state: u32,
    parented: bool,
) -> Result<(), GuestFault> {
    let flags = mem.u8(state)?;
    let flags = logic8(cpu, if parented { flags | 1 } else { flags & 0xfe });
    mem.set_u8(state, flags)
}

fn creature_refreshed(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = logic(cpu, u32::MAX);
    set_field(mem, cpu.edi, 0x20, cpu.eax)?;
    let parent = field(mem, cpu.ebx, 0x14)?;
    let orphan = is(cpu, parent, cpu.eax);
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    note_parent(cpu, mem, cpu.edi, !orphan)?;
    mem.ret(cpu, 0)
}

/// EAX a swarm: centres it on its creatures and senses from there.
fn update_input(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esp = cpu.esp.wrapping_sub(8);
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = cpu.eax;
    cpu.eax = mem.u32(SWARMS)?;
    cpu.edx = field(mem, cpu.eax, 0x44)?;
    cpu.ebx = and_low(cpu, cpu.ebx);
    cpu.ebx = imul(cpu, cpu.ebx, 0x34);
    cpu.eax = field(mem, cpu.ebx.wrapping_add(cpu.edx), 4)?;
    cpu.ebx = add(cpu, cpu.ebx, cpu.edx);
    if is(cpu, cpu.eax, u32::MAX) {
        return input_done(cpu, mem);
    }
    cpu.ecx = mem.u32(ACTORS)?;
    cpu.edx = field(mem, cpu.ecx, 0x44)?;
    cpu.ecx = mem.u32(ZERO_VECTOR)?;
    cpu.eax = and_low(cpu, cpu.eax);
    push(cpu, mem, cpu.ebp)?;
    cpu.eax = imul(cpu, cpu.eax, 0x888);
    cpu.ebp = mem.u32(cpu.ecx)?;
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = cpu.ebx.wrapping_add(8);
    cpu.esi = cpu.edi;
    mem.set_u32(cpu.esi, cpu.ebp)?;
    cpu.ebp = field(mem, cpu.ecx, 4)?;
    cpu.eax = add(cpu, cpu.eax, cpu.edx);
    set_field(mem, cpu.esi, 4, cpu.ebp)?;
    cpu.ecx = field(mem, cpu.ecx, 8)?;
    cpu.edx = cpu.eax;
    cpu.eax = field(mem, cpu.ebx, 0x18)?;
    cpu.ebp = logic(cpu, u32::MAX);
    let empty = is(cpu, cpu.eax, cpu.ebp);
    set_field(mem, cpu.esp, 0x14, cpu.edx)?;
    set_field(mem, cpu.esi, 8, cpu.ecx)?;
    write16(mem, cpu.ebx.wrapping_add(0x14), 0)?;
    if empty {
        return average(cpu, mem);
    }
    visit_creature(cpu, mem)
}

fn visit_creature(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = and_low(cpu, cpu.eax);
    cpu.edx = cpu.ecx * 3;
    cpu.ecx = mem.u32(OBJECTS)?;
    cpu.ecx = field(mem, cpu.ecx, 0x44)?;
    cpu.ecx = body_at(mem, cpu.ecx, cpu.edx)?;
    cpu.edx = field(mem, cpu.ecx, 0x134)?;
    logic_flags(cpu, cpu.edx);
    set_field(mem, cpu.esp, 0x10, cpu.ecx)?;
    if cpu.edx == 0 {
        cpu.ebp = sext16(read16(mem, cpu.ecx.wrapping_add(0x13a))?);
        cpu.ebp = add(cpu, cpu.ebp, cpu.ecx);
    } else {
        cpu.ebp = logic(cpu, 0);
    }
    cpu.esi = cpu.ebp.wrapping_add(0x14);
    mem.call(cpu, OBJECT_POSITION, 0x28f97f)
}

fn input_resume(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x28fa4e {
        cpu.edi = pop(cpu, mem)?;
        cpu.esi = pop(cpu, mem)?;
        cpu.ebp = pop(cpu, mem)?;
        return input_done(cpu, mem);
    }
    cpu.edx = field(mem, cpu.esp, 0x10)?;
    cpu.ecx = logic(cpu, u32::MAX);
    set_field(mem, cpu.ebp, 0x20, cpu.ecx)?;
    let parent = field(mem, cpu.edx, 0x14)?;
    let orphan = is(cpu, parent, cpu.ecx);
    note_parent(cpu, mem, cpu.ebp, !orphan)?;
    load_ss(cpu, mem, 0, cpu.edi)?;
    ss(cpu, SseOp::AddSs, 0, mem.u32(cpu.esi)?)?;
    store_ss(cpu, mem, 0, cpu.edi)?;
    for offset in [4, 8] {
        load_ss(cpu, mem, 0, cpu.esi.wrapping_add(offset))?;
        ss(cpu, SseOp::AddSs, 0, field(mem, cpu.edi, offset)?)?;
        store_ss(cpu, mem, 0, cpu.edi.wrapping_add(offset))?;
    }
    inc_word(cpu, mem, cpu.ebx.wrapping_add(0x14))?;
    cpu.eax = field(mem, cpu.ebp, 0x0c)?;
    if !is(cpu, cpu.eax, cpu.ecx) {
        return visit_creature(cpu, mem);
    }
    cpu.edx = field(mem, cpu.esp, 0x14)?;
    cpu.ebp = logic(cpu, u32::MAX);
    average(cpu, mem)
}

fn average(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let count = read16(mem, cpu.ebx.wrapping_add(0x14))?;
    set_low16(&mut cpu.eax, count);
    logic_flags(cpu, sext16(count));
    if count as i16 > 0 {
        load_ss(cpu, mem, 0, 0x45_dbc0)?;
        cpu.eax = sext16(count);
        ss(cpu, SseOp::Cvtsi2ss, 1, cpu.eax)?;
        ss_reg(cpu, SseOp::DivSs, 0, 1)?;
        for offset in [0, 4, 8] {
            load_ss(cpu, mem, 1, cpu.edi.wrapping_add(offset))?;
            ss_reg(cpu, SseOp::MulSs, 1, 0)?;
            store_ss(cpu, mem, 1, cpu.edi.wrapping_add(offset))?;
        }
    }
    cpu.esi = cpu.edx.wrapping_add(0x22c);
    cpu.eax = logic(cpu, 0);
    cpu.ecx = 0x2f;
    cpu.edi = cpu.esi;
    let step = step(cpu);
    while cpu.ecx != 0 {
        mem.set_u32(cpu.edi, cpu.eax)?;
        cpu.edi = cpu.edi.wrapping_add(step);
        cpu.ecx -= 1;
    }
    for offset in [0x26c, 0x274, 0x28c] {
        set_field(mem, cpu.edx, offset, cpu.ebp)?;
    }
    mem.set_u8(cpu.edx.wrapping_add(0x278), cpu.eax as u8)?;
    cpu.edi = field(mem, cpu.ebx, 0x18)?;
    push(cpu, mem, cpu.esi)?;
    mem.call(cpu, SENSE_FROM, 0x28fa4e)
}

fn input_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ebx = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 8);
    mem.ret(cpu, 0)
}

/// EAX a swarm, ECX a point, a stack argument: senses from the creature
/// nearest the point, AL whether there was one.
fn find_sense_position(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.ecx)?;
    load_ss(cpu, mem, 3, 0x44_aed4)?;
    push(cpu, mem, cpu.ebx)?;
    cpu.eax = and_low(cpu, cpu.eax);
    push(cpu, mem, cpu.ebp)?;
    cpu.eax = imul(cpu, cpu.eax, 0x34);
    cpu.ebp = mem.u32(OBJECTS)?;
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = cpu.ecx;
    cpu.ecx = mem.u32(SWARMS)?;
    cpu.edx = field(mem, cpu.ecx, 0x44)?;
    cpu.ecx = cpu.eax.wrapping_add(cpu.edx);
    cpu.edx = field(mem, cpu.ecx, 0x18)?;
    set_field(mem, cpu.esp, 0x10, cpu.ecx)?;
    cpu.eax = logic(cpu, u32::MAX);
    while !is(cpu, cpu.edx, u32::MAX) {
        cpu.esi = field(mem, cpu.ebp, 0x44)?;
        cpu.ecx = slot(cpu, cpu.edx);
        cpu.ecx = body_at(mem, cpu.esi, cpu.ecx)?;
        cpu.esi = field(mem, cpu.ecx, 0x134)?;
        logic_flags(cpu, cpu.esi);
        cpu.ebx = cpu.edx;
        let mut next = None;
        if cpu.esi == 0 {
            cpu.edx = component(cpu, mem, cpu.ecx)?;
            if cpu.edx != 0 {
                next = Some(field(mem, cpu.edx, 0x0c)?);
            }
        }
        cpu.edx = match next {
            Some(value) => value,
            None => logic(cpu, u32::MAX),
        };
        logic_flags(cpu, cpu.esi);
        if cpu.esi == 0 {
            cpu.esi = component(cpu, mem, cpu.ecx)?;
        } else {
            cpu.esi = logic(cpu, 0);
        }
        load_ss(cpu, mem, 1, cpu.edi.wrapping_add(4))?;
        ss(cpu, SseOp::SubSs, 1, field(mem, cpu.esi, 0x18)?)?;
        load_ss(cpu, mem, 0, cpu.edi)?;
        ss(cpu, SseOp::SubSs, 0, field(mem, cpu.esi, 0x14)?)?;
        load_ss(cpu, mem, 2, cpu.edi.wrapping_add(8))?;
        ss(cpu, SseOp::SubSs, 2, field(mem, cpu.esi, 0x1c)?)?;
        cpu.xmm[4] = cpu.xmm[1];
        ss_reg(cpu, SseOp::MulSs, 4, 1)?;
        ss_reg(cpu, SseOp::MulSs, 0, 0)?;
        cpu.xmm[1] = cpu.xmm[2];
        ss_reg(cpu, SseOp::AddSs, 0, 4)?;
        ss_reg(cpu, SseOp::MulSs, 1, 2)?;
        ss_reg(cpu, SseOp::AddSs, 0, 1)?;
        if above(cpu, 3, 0)? {
            cpu.xmm[3] = cpu.xmm[0];
            cpu.eax = cpu.ebx;
        }
    }
    if !is(cpu, cpu.eax, u32::MAX) {
        cpu.edx = field(mem, cpu.esp, 0x18)?;
        push(cpu, mem, cpu.edx)?;
        cpu.edi = cpu.eax;
        return mem.call(cpu, SENSE_FROM, 0x28fb39);
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    let al = logic8(cpu, 0);
    set_low8(&mut cpu.eax, al);
    sensed(cpu, mem)
}

fn sensed_from(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    set_low8(&mut cpu.eax, 1);
    sensed(cpu, mem)
}

fn sensed(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ebx = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// ECX a swarm; stack: a sense origin and a preferred creature. EAX the
/// best creature to sense it.
fn creature_from_swarm(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = mem.u32(SWARMS)?;
    cpu.edx = field(mem, cpu.edx, 0x44)?;
    load_ss(cpu, mem, 3, 0x44_aed4)?;
    load_ss(cpu, mem, 4, 0x45_dc8c)?;
    load_ss(cpu, mem, 5, 0x45_dfc0)?;
    cpu.ecx = and_low(cpu, cpu.ecx);
    cpu.eax = logic(cpu, u32::MAX);
    cpu.ecx = imul(cpu, cpu.ecx, 0x34);
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = mem.u32(OBJECTS)?;
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = field(mem, cpu.esp, 0x0c)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = field(mem, cpu.ecx.wrapping_add(cpu.edx), 0x18)?;
    push(cpu, mem, cpu.edi)?;
    while !is(cpu, cpu.esi, u32::MAX) {
        cpu.edx = field(mem, cpu.ebx, 0x44)?;
        cpu.ecx = slot(cpu, cpu.esi);
        cpu.ecx = body_at(mem, cpu.edx, cpu.ecx)?;
        cpu.edx = field(mem, cpu.ecx, 0x134)?;
        logic_flags(cpu, cpu.edx);
        cpu.edi = cpu.esi;
        let mut next = None;
        if cpu.edx == 0 {
            cpu.esi = component(cpu, mem, cpu.ecx)?;
            if cpu.esi != 0 {
                next = Some(field(mem, cpu.esi, 0x0c)?);
            }
        }
        cpu.esi = match next {
            Some(value) => value,
            None => logic(cpu, u32::MAX),
        };
        logic_flags(cpu, cpu.edx);
        if cpu.edx == 0 {
            cpu.edx = component(cpu, mem, cpu.ecx)?;
        } else {
            cpu.edx = logic(cpu, 0);
        }
        for (register, offset) in [(1, 0x0c), (2, 0x10), (0, 0x14)] {
            load_ss(cpu, mem, register, cpu.ebp.wrapping_add(offset))?;
            ss(
                cpu,
                SseOp::SubSs,
                register,
                field(mem, cpu.edx, offset + 8)?,
            )?;
        }
        let near = logic8(cpu, mem.u8(cpu.edx)? & 1) == 0;
        cpu.xmm[6] = cpu.xmm[1];
        ss_reg(cpu, SseOp::MulSs, 6, 1)?;
        ss_reg(cpu, SseOp::MulSs, 0, 0)?;
        cpu.xmm[1] = cpu.xmm[2];
        ss_reg(cpu, SseOp::AddSs, 0, 6)?;
        ss_reg(cpu, SseOp::MulSs, 1, 2)?;
        ss_reg(cpu, SseOp::AddSs, 0, 1)?;
        if !near {
            ss_reg(cpu, SseOp::MulSs, 0, 4)?;
        } else {
            let preferred = field(mem, cpu.esp, 0x18)?;
            if is(cpu, cpu.edi, preferred) {
                ss_reg(cpu, SseOp::MulSs, 0, 5)?;
            }
        }
        if above(cpu, 3, 0)? {
            cpu.xmm[3] = cpu.xmm[0];
            cpu.eax = cpu.edi;
        }
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

/// EAX a swarm, ESI a prop: forgets it in every creature.
fn flush_prop(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(SWARMS)?;
    cpu.edx = field(mem, cpu.ecx, 0x44)?;
    cpu.eax = and_low(cpu, cpu.eax);
    cpu.eax = imul(cpu, cpu.eax, 0x34);
    cpu.eax = field(mem, cpu.eax.wrapping_add(cpu.edx), 0x18)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = logic(cpu, u32::MAX);
    if !is(cpu, cpu.eax, cpu.edi) {
        cpu.edx = mem.u32(OBJECTS)?;
        loop {
            cpu.ecx = field(mem, cpu.edx, 0x44)?;
            cpu.eax = slot(cpu, cpu.eax);
            cpu.ecx = body_at(mem, cpu.ecx, cpu.eax)?;
            cpu.eax = field(mem, cpu.ecx, 0x134)?;
            logic_flags(cpu, cpu.eax);
            if cpu.eax != 0 {
                break;
            }
            cpu.eax = component(cpu, mem, cpu.ecx)?;
            if cpu.eax == 0 {
                break;
            }
            for offset in [0x10, 0x50] {
                let held = field(mem, cpu.eax, offset)?;
                if is(cpu, held, cpu.esi) {
                    set_field(mem, cpu.eax, offset, cpu.edi)?;
                }
            }
            cpu.eax = field(mem, cpu.eax, 0x0c)?;
            if is(cpu, cpu.eax, cpu.edi) {
                break;
            }
        }
    }
    cpu.edi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// EAX a creature: moves it to the origin and marks it frozen.
fn freeze_creature(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esp = cpu.esp.wrapping_sub(0x30);
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = cpu.eax;
    cpu.eax = logic(cpu, 0);
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    cpu.ecx = 0x0c;
    cpu.edi = cpu.esp.wrapping_add(0x0c);
    let step = step(cpu);
    while cpu.ecx != 0 {
        mem.set_u32(cpu.edi, cpu.eax)?;
        cpu.edi = cpu.edi.wrapping_add(step);
        cpu.ecx -= 1;
    }
    cpu.eax = mem.u32(0x46_87a8)?;
    cpu.ecx = mem.u32(cpu.eax)?;
    cpu.edx = field(mem, cpu.eax, 4)?;
    cpu.eax = field(mem, cpu.eax, 8)?;
    set_field(mem, cpu.esp, 0x24, cpu.ecx)?;
    cpu.ecx = mem.u32(0x46_87b0)?;
    set_field(mem, cpu.esp, 0x28, cpu.edx)?;
    cpu.edx = mem.u32(cpu.ecx)?;
    set_field(mem, cpu.esp, 0x2c, cpu.eax)?;
    cpu.eax = field(mem, cpu.ecx, 4)?;
    cpu.ecx = field(mem, cpu.ecx, 8)?;
    set_field(mem, cpu.esp, 0x34, cpu.eax)?;
    cpu.edi = cpu.esp.wrapping_add(0x30);
    cpu.esi = cpu.esp.wrapping_add(0x24);
    cpu.eax = cpu.ebx;
    set_field(mem, cpu.esp, 0x0c, 0x0600_0086)?;
    set_field(mem, cpu.esp, 0x10, 0x0400_000c)?;
    set_field(mem, cpu.esp, 0x30, cpu.edx)?;
    set_field(mem, cpu.esp, 0x38, cpu.ecx)?;
    mem.call(cpu, SET_OBJECT_LOCATION, 0x28fff7)
}

fn creature_located(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = mem.u32(OBJECTS)?;
    cpu.ecx = field(mem, cpu.edx, 0x44)?;
    cpu.ebx = and_low(cpu, cpu.ebx);
    cpu.eax = cpu.ebx * 3;
    cpu.eax = shl(cpu, cpu.eax, 2);
    cpu.edi = field(mem, cpu.eax.wrapping_add(cpu.ecx), 8)?;
    cpu.edi = add(cpu, cpu.edi, 0x13c);
    cpu.ecx = 0x0c;
    cpu.esi = cpu.esp.wrapping_add(0x0c);
    let step = step(cpu);
    while cpu.ecx != 0 {
        let word = mem.u32(cpu.esi)?;
        mem.set_u32(cpu.edi, word)?;
        cpu.esi = cpu.esi.wrapping_add(step);
        cpu.edi = cpu.edi.wrapping_add(step);
        cpu.ecx -= 1;
    }
    cpu.edx = field(mem, cpu.edx, 0x44)?;
    cpu.eax = field(mem, cpu.eax.wrapping_add(cpu.edx), 8)?;
    let at = cpu.eax.wrapping_add(0x12c);
    let flags = logic8(cpu, mem.u8(at)? & 0xfe);
    mem.set_u8(at, flags)?;
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0x30);
    mem.ret(cpu, 0)
}

/// EAX a swarm.
fn freeze_swarm(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(SWARMS)?;
    cpu.edx = field(mem, cpu.ecx, 0x44)?;
    cpu.eax = and_low(cpu, cpu.eax);
    cpu.eax = imul(cpu, cpu.eax, 0x34);
    push(cpu, mem, cpu.esi)?;
    cpu.esi = field(mem, cpu.eax.wrapping_add(cpu.edx), 0x18)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(OBJECTS)?;
    freeze_next(cpu, mem)
}

fn freeze_next(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if is(cpu, cpu.esi, u32::MAX) {
        cpu.edi = pop(cpu, mem)?;
        cpu.esi = pop(cpu, mem)?;
        return mem.ret(cpu, 0);
    }
    cpu.ecx = field(mem, cpu.edi, 0x44)?;
    cpu.eax = slot(cpu, cpu.esi);
    cpu.ecx = body_at(mem, cpu.ecx, cpu.eax)?;
    cpu.edx = field(mem, cpu.ecx, 0x134)?;
    logic_flags(cpu, cpu.edx);
    cpu.eax = cpu.esi;
    if cpu.edx == 0 {
        cpu.edx = component(cpu, mem, cpu.ecx)?;
        if cpu.edx != 0 {
            cpu.esi = field(mem, cpu.edx, 0x0c)?;
            return mem.call(cpu, FREEZE_CREATURE, 0x290095);
        }
    }
    cpu.esi = logic(cpu, u32::MAX);
    mem.call(cpu, FREEZE_CREATURE, 0x29009f)
}

fn frozen_creature(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    freeze_next(cpu, mem)
}

/// EAX a swarm, SI a team.
fn set_team(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(SWARMS)?;
    cpu.edx = field(mem, cpu.ecx, 0x44)?;
    cpu.eax = and_low(cpu, cpu.eax);
    cpu.eax = imul(cpu, cpu.eax, 0x34);
    cpu.eax = field(mem, cpu.eax.wrapping_add(cpu.edx), 0x18)?;
    if !is(cpu, cpu.eax, u32::MAX) {
        cpu.edx = mem.u32(OBJECTS)?;
        loop {
            cpu.ecx = field(mem, cpu.edx, 0x44)?;
            cpu.eax = slot(cpu, cpu.eax);
            cpu.eax = body_at(mem, cpu.ecx, cpu.eax)?;
            cpu.ecx = field(mem, cpu.eax, 0x134)?;
            logic_flags(cpu, cpu.ecx);
            if cpu.ecx != 0 {
                break;
            }
            cpu.ecx = component(cpu, mem, cpu.eax)?;
            if cpu.ecx == 0 {
                break;
            }
            write16(mem, cpu.eax.wrapping_add(0x12e), cpu.esi as u16)?;
            cpu.eax = field(mem, cpu.ecx, 0x0c)?;
            if is(cpu, cpu.eax, u32::MAX) {
                break;
            }
        }
    }
    mem.ret(cpu, 0)
}

/// EAX the iterator.
fn new_swarm_iterator(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(SCENARIO_STRUCTURE)?;
    let active = mem.u8(cpu.ecx.wrapping_add(1))?;
    set_low8(&mut cpu.edx, active);
    if logic8(cpu, active) != 0 {
        cpu.edx = mem.u32(SWARMS)?;
        cpu.ecx = logic(cpu, u32::MAX);
        set_field(mem, cpu.eax, 4, cpu.edx)?;
        for offset in [0x0c, 8, 0x10] {
            set_field(mem, cpu.eax, offset, cpu.ecx)?;
        }
    }
    mem.ret(cpu, 0)
}

/// EDX the iterator: EAX the next creature, or zero.
fn next_creature(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(cpu.edx)?;
    cpu.eax = logic(cpu, 0);
    if is(cpu, cpu.ecx, u32::MAX) {
        return mem.ret(cpu, 0);
    }
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(OBJECTS)?;
    cpu.esi = field(mem, cpu.esi, 0x44)?;
    cpu.eax = cpu.ecx;
    cpu.eax = slot(cpu, cpu.eax);
    cpu.eax = body_at(mem, cpu.esi, cpu.eax)?;
    set_field(mem, cpu.edx, 4, cpu.ecx)?;
    cpu.ecx = field(mem, cpu.eax, 0x134)?;
    logic_flags(cpu, cpu.ecx);
    cpu.esi = pop(cpu, mem)?;
    if cpu.ecx == 0 {
        cpu.ecx = component(cpu, mem, cpu.eax)?;
        if cpu.ecx != 0 {
            cpu.ecx = field(mem, cpu.ecx, 0x0c)?;
            mem.set_u32(cpu.edx, cpu.ecx)?;
            return mem.ret(cpu, 0);
        }
    }
    mem.set_u32(cpu.edx, u32::MAX)?;
    mem.ret(cpu, 0)
}
