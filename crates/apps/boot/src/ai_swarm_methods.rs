//! AI swarms (creation, deletion, creature removal, per-tick update and death
//! reactions) as native Rust. Guest memory
//! is read and written in the retail order, registers and flags are left as
//! the original leaves them, and every guest callee is still called.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{fnv64, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, inc_flags, logic_flags, sub_flags};
use iced_x86::{Decoder, DecoderOptions};
use ir::{
    SseOp,
    x87::{GUEST_CS, GUEST_DS},
};
use runtime::{
    CpuAbi, Dispatch, Guest, GuestFault, TransferAbi,
    guest::{Access, FaultReason},
};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:ai-swarm";
pub(crate) const NAME: &str = "AI swarm";

const OBJECTS: u32 = 0x4e0300;
/// Swarm records of 0x34 bytes: actor, creature count, first creature.
const SWARMS: u32 = 0x5044c8;
/// Five swarm spawners of 0x50 bytes.
const SPAWNERS: u32 = 0x5044c4;
const ACTORS: u32 = 0x4f55f0;
const PROPS: u32 = 0x502418;
const PROP_STATES: u32 = 0x50241c;
const TAGS: u32 = 0x4e3b44;
const TIME: u32 = 0x510c54;
const ALLOCATOR: u32 = 0x510c2c;
/// The game state heap: its base and how much is taken.
const HEAP: u32 = 0x4e6080;
const HEAP_USED: u32 = 0x4e6084;
const HEAP_CHECKSUM: u32 = 0x4e608c;
const ORIGIN: u32 = 0x468788;
const ZERO_VECTOR: u32 = 0x4687a4;
const UP_VECTOR: u32 = 0x4687a8;
const EPSILON: u32 = 0x45dbd8;
const LENGTH_EPSILON: u32 = 0x45dbdc;
const ONE: u32 = 0x45dbc0;
const STALE_SECONDS: u32 = 0x45dc0c;
const JUMP_HEIGHT: u32 = 0x45dc7c;

const NEW_DATA_ARRAY: u32 = 0x16b5f0;
const CHECKSUM: u32 = 0x163ba0;
const CHARACTER_FLAGS: u32 = 0x1e4990;
const NEW_DATUM: u32 = 0x16b840;
const DELETE_DATUM: u32 = 0x16ba40;
const CREATE_CREATURE: u32 = 0x28dbd0;
const DELETE_SWARM: u32 = 0x28e200;
const REMOVE_CREATURE: u32 = 0x28e390;
const CREATURE_LOOP: u32 = 0x28e3c2;
const FORGET_PROP: u32 = 0x26ae30;
const DETACH_OBJECT: u32 = 0xb8540;
const DELETE_ACTOR: u32 = 0x1e1a00;
const PROP_STATE: u32 = 0x25d690;
const OBJECT_POSITION: u32 = 0xb9dd0;
const DIFFERENCE: u32 = 0x210c90;
const NORMALIZE: u32 = 0x30bf0;
const DEATH_PROP: u32 = 0x1e0dc0;
const CLUMP_NOTICE: u32 = 0x269250;
const PROP_NOTICE: u32 = 0x25d020;
const CAST_JUMP: u32 = 0xfa1a0;
const ACCELERATE: u32 = 0x119020;
const CONTROL_DATA: u32 = 0x118f90;
const UPDATE_CREATURE: u32 = 0x28e770;
const MOVE_CREATURE: u32 = 0x28f3b0;
const CONTROL_CREATURE: u32 = 0x28f600;
const DEATH_EFFECT: u32 = 0xb75a0;
const DEATH_DAMAGE: u32 = 0xb93b0;

type Step = Result<TransferAbi, GuestFault>;

// A zero-width execution fault carries #XM through the memory-only body.
fn simd_fault(pc: u32) -> GuestFault {
    GuestFault {
        addr: pc,
        len: 0,
        access: Access::Execute,
        reason: FaultReason::InvalidOperation,
    }
}

fn finish(cpu: &mut CpuAbi, ctx: &mut runtime::ExecCtx, step: Step) -> Step {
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

struct Site {
    entry: u32,
    /// The body's length and FNV-1a, so only the retail bytes bind.
    len: usize,
    hash: u64,
    run: fn(u32, &mut CpuAbi, &mut Guest) -> Step,
    resumes: &'static [u32],
    /// The direct callees.
    calls: &'static [u32],
}

const fn site(
    entry: u32,
    len: usize,
    hash: u64,
    run: fn(u32, &mut CpuAbi, &mut Guest) -> Step,
    resumes: &'static [u32],
    calls: &'static [u32],
) -> Site {
    Site {
        entry,
        len,
        hash,
        run,
        resumes,
        calls,
    }
}

// In address order.
#[rustfmt::skip]
static SITES: &[Site] = &[
    site(0x28d930, 148, 0x5d992bb81cb2a51f, initialize, &[0x28d944, 0x28d963, 0x28d9a1], &[NEW_DATA_ARRAY, CHECKSUM]),
    site(0x28dab0, 287, 0x57e17df37735f91a, place, &[0x28dad3, 0x28daf1, 0x28db9a, 0x28dbb0], &[CHARACTER_FLAGS, NEW_DATUM, CREATE_CREATURE, DELETE_SWARM]),
    site(DELETE_SWARM, 166, 0x01add52ac48633c2, delete, &[0x28e23b, 0x28e2a1], &[REMOVE_CREATURE, DELETE_DATUM]),
    site(REMOVE_CREATURE, 273, 0x0eff2ee24e55b118, remove_creature, &[CREATURE_LOOP, 0x28e456, 0x28e45c, 0x28e48e, 0x28e498], &[FORGET_PROP, DETACH_OBJECT, DELETE_ACTOR, DELETE_SWARM]),
    site(0x28e4b0, 263, 0xe43ab6bc29fcb359, target_info, &[0x28e54b, 0x28e59c], &[PROP_STATE, OBJECT_POSITION]),
    site(0x28e5c0, 59, 0x34416c2bcf43bd26, update_timers, &[], &[]),
    site(0x28f0e0, 423, 0x01b2e2b406c17b32, infect, &[0x28f200, 0x28f222, 0x28f233], &[NORMALIZE, DEATH_EFFECT, DEATH_DAMAGE]),
    site(0x28f290, 275, 0xe12ab72f15dc9fdd, command_script, &[0x28f328, 0x28f336, 0x28f33d], &[OBJECT_POSITION, DIFFERENCE, NORMALIZE]),
    site(CONTROL_CREATURE, 243, 0xab0a9a184157c44b, control, &[0x28f644], &[CONTROL_DATA]),
    site(0x28f700, 393, 0x33352c18459f0a06, update, &[0x28f7ad, 0x28f7c0, 0x28f81c, 0x28f82c, 0x28f876, 0x28f880], &[UPDATE_CREATURE, MOVE_CREATURE, CONTROL_CREATURE]),
    site(0x28fd00, 137, 0x182b1da077914074, delete_object, &[0x28fd88], &[REMOVE_CREATURE]),
    site(0x28fe50, 320, 0x8e430043552412c9, creature_died, &[0x28ff03, 0x28ff1d, 0x28ff4d, 0x28ff89], &[DEATH_PROP, CLUMP_NOTICE, PROP_NOTICE, REMOVE_CREATURE]),
    site(0x2900b0, 212, 0x043eb2266b2aa0c6, moving_jump, &[0x2900bd, 0x2900ee, 0x290147], &[OBJECT_POSITION, CAST_JUMP]),
    site(0x290190, 79, 0x49197d0603ebb55f, aim_jump, &[], &[]),
    site(0x2901e0, 99, 0xe33a80e959c0c126, accelerate, &[0x290234], &[ACCELERATE]),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

/// The callees the lift must keep.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    SITES.iter().flat_map(|s| s.calls.iter().copied())
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    let selected = roots
        .iter()
        .filter(|r| r.feature == FEATURE)
        .map(|r| r.entry);
    install_sites(
        dispatch,
        |at, len| x.bytes_at(at, len).ok(),
        selected,
        NAME,
        SITES,
    )
}

fn install_sites<'a>(
    dispatch: &mut Dispatch,
    read: impl Fn(u32, usize) -> Option<&'a [u8]>,
    selected: impl Iterator<Item = u32>,
    name: &'static str,
    sites: &'static [Site],
) -> Result<()> {
    for entry in selected {
        let index = sites
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown {name} function at {entry:#x}"))?;
        let site = &sites[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate {name} function or resume at {entry:#x}"
        );
        ensure!(
            read(entry, site.len).map(fnv64) == Some(site.hash),
            "unexpected {name} function at {entry:#x}"
        );
        let run = site.run;
        dispatch.register_override(entry, name, move |cpu, ctx, _| {
            let step = run(entry, cpu, &mut ctx.memory());
            finish(cpu, ctx, step)
        });
        if !site.resumes.is_empty() {
            dispatch.implement_resumes(entry, site.resumes, move |cpu, ctx, pc| {
                let step = run(pc, cpu, &mut ctx.memory());
                finish(cpu, ctx, step)
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

fn invalid(pc: u32) -> GuestFault {
    GuestFault {
        addr: pc,
        len: 1,
        access: Access::Execute,
        reason: FaultReason::InvalidOperation,
    }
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

fn test(c: &mut CpuAbi, v: u32) {
    logic_flags(c, v);
}

fn test8(c: &mut CpuAbi, v: u32) {
    logic_flags(c, v as u8 as i8 as u32);
}

fn test16(c: &mut CpuAbi, v: u32) {
    logic_flags(c, v as u16 as i16 as u32);
}

fn and(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    logic_flags(c, a & b);
    a & b
}

fn zero(c: &mut CpuAbi) -> u32 {
    logic_flags(c, 0);
    0
}

fn minus_one(c: &mut CpuAbi) -> u32 {
    logic_flags(c, u32::MAX);
    u32::MAX
}

/// Run an instruction that leaves CF as it was.
fn keep_carry(c: &mut CpuAbi, f: impl FnOnce(&mut CpuAbi)) {
    let (carry, defined) = (c.eflags & 1, c.eflags_defined & 1);
    f(c);
    c.eflags = c.eflags & !1 | carry;
    c.eflags_defined = c.eflags_defined & !1 | defined;
}

fn inc(c: &mut CpuAbi, a: u32) -> u32 {
    inc_flags(c, a);
    a.wrapping_add(1)
}

fn dec(c: &mut CpuAbi, a: u32) -> u32 {
    keep_carry(c, |c| sub_flags(c, a, 1, 32));
    a.wrapping_sub(1)
}

fn imul(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    let (r, over) = (a as i32).overflowing_mul(b as i32);
    c.eflags &= !0x8d5;
    if over {
        c.eflags |= 0x801;
    }
    c.eflags_defined = c.eflags_defined & !0x8d5 | 0x801;
    r as u32
}

/// `shl r32, 2` and `shl r32, 4`.
fn shl(c: &mut CpuAbi, a: u32, count: u32) -> u32 {
    let r = a << count;
    logic_flags(c, r);
    c.eflags |= a >> (32 - count) & 1;
    c.eflags_defined &= !0x800;
    r
}

/// `lea r, [r+r*2]`.
fn triple(v: u32) -> u32 {
    v.wrapping_mul(3)
}

fn set_low(register: &mut u32, byte: u8) {
    *register = *register & !0xff | u32::from(byte);
}

fn set_word(register: &mut u32, value: u32) {
    *register = *register & !0xffff | value & 0xffff;
}

fn word(m: &Guest, addr: u32) -> Result<u32, GuestFault> {
    Ok(u16::from_le_bytes(m.read(addr)?).into())
}

fn signed_word(m: &Guest, addr: u32) -> Result<u32, GuestFault> {
    Ok(i16::from_le_bytes(m.read(addr)?) as u32)
}

fn store_word(m: &mut Guest, addr: u32, v: u32) -> Result<(), GuestFault> {
    m.write(addr, (v as u16).to_le_bytes())
}

/// `movss xmm, [addr]`.
fn load(c: &mut CpuAbi, m: &Guest, register: usize, addr: u32) -> Result<(), GuestFault> {
    let v = m.u32(addr)?;
    c.xmm[register] = u128::from(v).to_le_bytes();
    Ok(())
}

/// `movss [addr], xmm`.
fn store(c: &CpuAbi, m: &mut Guest, addr: u32, register: usize) -> Result<(), GuestFault> {
    let [a, b, d, e, ..] = c.xmm[register];
    m.write(addr, [a, b, d, e])
}

fn low(c: &CpuAbi, register: usize) -> u32 {
    u128::from_le_bytes(c.xmm[register]) as u32
}

/// A scalar SSE instruction into `xmm[register]`.
fn sse(
    c: &mut CpuAbi,
    pc: u32,
    op: SseOp,
    register: usize,
    operand: u32,
) -> Result<(), GuestFault> {
    let a = u128::from_le_bytes(c.xmm[register]);
    let r =
        ir::interp::sse_op(&mut c.mxcsr, op, &[a, operand.into()]).map_err(|_| simd_fault(pc))?;
    c.xmm[register] = r.to_le_bytes();
    Ok(())
}

/// `comiss xmm, operand`; returns whether `ja` would jump.
fn above(c: &mut CpuAbi, pc: u32, register: usize, operand: u32) -> Result<bool, GuestFault> {
    let a = u128::from_le_bytes(c.xmm[register]);
    let flags = ir::interp::sse_op(&mut c.mxcsr, SseOp::Comiss, &[a, operand.into()])
        .map_err(|_| simd_fault(pc))? as u32;
    c.eflags = c.eflags & !0x8d5 | flags & 0x8d5;
    c.eflags_defined |= 0x8d5;
    Ok(flags & 0x41 == 0)
}

struct Operands<'a> {
    m: &'a mut Guest,
    fault: Option<GuestFault>,
}

impl recomp::x87::Mem for Operands<'_> {
    fn read(&mut self, addr: u32, buf: &mut [u8]) -> Result<(), u32> {
        self.m.read_bytes(addr, buf, 1).map_err(|fault| {
            self.fault = Some(fault);
            addr
        })
    }

    // Every store here is a single float.
    fn write(&mut self, addr: u32, buf: &[u8]) -> Result<(), u32> {
        let bytes: [u8; 4] = buf.try_into().map_err(|_| addr)?;
        self.m.write(addr, bytes).map_err(|fault| {
            self.fault = Some(fault);
            addr
        })
    }
}

/// One x87 instruction at `pc`, with its memory operand's address.
fn x87(
    c: &mut CpuAbi,
    m: &mut Guest,
    pc: u32,
    bytes: &[u8],
    operand: Option<u32>,
) -> Result<(), GuestFault> {
    let ins = Decoder::with_ip(32, bytes, pc.into(), DecoderOptions::NONE).decode();
    let mut interp = lifted::cpu::to_interp(c);
    let mut io = Operands { m, fault: None };
    if recomp::x87::exec(&mut interp, &mut io, &ins).is_err() {
        return Err(io.fault.unwrap_or_else(|| invalid(pc)));
    }
    interp.x87.instruction_pointer = pc;
    interp.x87.instruction_selector = GUEST_CS;
    interp.x87.opcode = u16::from(bytes[0] & 7) << 8 | u16::from(bytes[1]);
    if let Some(address) = operand {
        interp.x87.data_pointer = address;
        interp.x87.data_selector = GUEST_DS;
    }
    let after = lifted::cpu::from_interp(&interp);
    c.x87 = after.x87;
    c.eflags = after.eflags;
    c.eflags_defined = after.eflags_defined;
    Ok(())
}

/// `0x28d930`: allocate the swarm table and the spawners.
fn initialize(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x28d930 => {
            push(c, m, c.ecx)?;
            c.ecx = m.u32(ALLOCATOR)?;
            c.eax = m.u32(c.ecx)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            push(c, m, 0x6d0)?;
            c.edi = c.ecx;
            let allocate = m.u32(c.eax)?;
            m.call(c, allocate, 0x28d944)
        }
        0x28d944 => {
            c.esi = c.eax;
            test(c, c.esi);
            if c.esi == 0 {
                return claim_spawners(c, m);
            }
            push(c, m, c.ebx)?;
            push(c, m, c.edi)?;
            push(c, m, 0x45a8d8)?;
            push(c, m, c.esi)?;
            c.ecx = zero(c);
            c.edx = 0x34;
            c.ebx = 0x20;
            m.call(c, NEW_DATA_ARRAY, 0x28d963)
        }
        0x28d963 => {
            let at = c.esi.wrapping_add(0x2a);
            let flags = m.u8(at)? | 4;
            m.set_u8(at, flags)?;
            test8(c, flags.into());
            c.ebx = pop(c, m)?;
            claim_spawners(c, m)
        }
        0x28d9a1 => {
            c.edi = pop(c, m)?;
            m.set_u32(SPAWNERS, c.esi)?;
            c.eax = c.esi;
            c.ecx = 5;
            c.esi = pop(c, m)?;
            while c.ecx != 0 {
                store_word(m, c.eax.wrapping_add(0x4c), 0)?;
                m.set_u32(c.eax, u32::MAX)?;
                c.eax = add(c, c.eax, 0x50);
                c.ecx = dec(c, c.ecx);
            }
            c.ecx = pop(c, m)?;
            m.ret(c, 0)
        }
        _ => Err(invalid(pc)),
    }
}

fn claim_spawners(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = m.u32(HEAP_USED)?;
    c.ecx = m.u32(HEAP)?;
    m.set_u32(SWARMS, c.esi)?;
    c.esi = c.eax.wrapping_add(c.ecx);
    c.eax = add(c, c.eax, 0x190);
    m.set_u32(HEAP_USED, c.eax)?;
    push(c, m, HEAP_CHECKSUM)?;
    c.edi = 4;
    c.eax = c.esp.wrapping_add(0xc);
    m.set_u32(c.esp.wrapping_add(0xc), 0x190)?;
    m.call(c, CHECKSUM, 0x28d9a1)
}

/// `0x28dab0`: create a swarm of up to `[character+0x2e]` creatures, returning
/// its handle or -1.
fn place(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x28dab0 => {
            push(c, m, c.ecx)?;
            c.ecx = m.u32(c.esp.wrapping_add(8))?;
            c.edx = m.u32(TAGS)?;
            c.eax = c.ecx;
            push(c, m, c.esi)?;
            c.eax = and(c, c.eax, 0xffff);
            c.eax = shl(c, c.eax, 4);
            push(c, m, c.edi)?;
            c.edi = m.u32(c.eax.wrapping_add(c.edx).wrapping_add(8))?;
            c.esi = minus_one(c);
            m.call(c, CHARACTER_FLAGS, 0x28dad3)
        }
        0x28dad3 => {
            let flags = m.u8(c.eax)? & 1;
            test8(c, flags.into());
            if flags != 0 {
                let kind = m.u32(c.edi.wrapping_add(0x18))?;
                cmp(c, kind, c.esi);
                if kind != c.esi {
                    c.edx = m.u32(SWARMS)?;
                    push(c, m, c.ebp)?;
                    return m.call(c, NEW_DATUM, 0x28daf1);
                }
            }
            c.edi = pop(c, m)?;
            c.eax = c.esi;
            c.esi = pop(c, m)?;
            c.ecx = pop(c, m)?;
            m.ret(c, 8)
        }
        0x28daf1 => {
            c.ebp = c.eax;
            cmp(c, c.ebp, c.esi);
            if c.ebp == c.esi {
                return placed(c, m);
            }
            fill_swarm(c, m)?;
            if c.ebx as i16 > 0 {
                create_creature(c, m)
            } else {
                count_placed(c, m)
            }
        }
        0x28db9a => {
            c.edi = inc(c, c.edi);
            sub_flags(c, c.edi, c.ebx, 16);
            if (c.edi as i16) < c.ebx as i16 {
                create_creature(c, m)
            } else {
                count_placed(c, m)
            }
        }
        0x28dbb0 => {
            c.ebp = pop(c, m)?;
            c.edi = pop(c, m)?;
            c.eax = minus_one(c);
            c.esi = pop(c, m)?;
            c.ecx = pop(c, m)?;
            m.ret(c, 8)
        }
        _ => Err(invalid(pc)),
    }
}

fn fill_swarm(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    c.eax = m.u32(c.edi.wrapping_add(0x18))?;
    c.esi = c.ebp;
    c.esi = and(c, c.esi, 0xffff);
    c.esi = imul(c, c.esi, 0x34);
    m.set_u32(c.esp.wrapping_add(0xc), c.eax)?;
    c.eax = minus_one(c);
    push(c, m, c.ebx)?;
    let records = m.u32(c.edx.wrapping_add(0x44))?;
    c.esi = add(c, c.esi, records);
    m.set_u32(c.esi.wrapping_add(4), c.eax)?;
    m.set_u32(c.esi.wrapping_add(0x18), c.eax)?;
    c.eax = zero(c);
    store_word(m, c.esi.wrapping_add(0x14), c.eax)?;
    store_word(m, c.esi.wrapping_add(0x16), c.eax)?;
    c.eax = m.u32(ORIGIN)?;
    c.edx = c.eax;
    c.edi = m.u32(c.edx)?;
    c.ecx = c.esi.wrapping_add(8);
    m.set_u32(c.ecx, c.edi)?;
    c.edi = m.u32(c.edx.wrapping_add(4))?;
    m.set_u32(c.ecx.wrapping_add(4), c.edi)?;
    c.edx = m.u32(c.edx.wrapping_add(8))?;
    m.set_u32(c.ecx.wrapping_add(8), c.edx)?;
    c.edi = zero(c);
    store_word(m, c.esi.wrapping_add(0x1c), c.edi)?;
    c.edx = m.u32(c.eax)?;
    c.ecx = c.esi.wrapping_add(0x24);
    m.set_u32(c.ecx, c.edx)?;
    c.edx = m.u32(c.eax.wrapping_add(4))?;
    m.set_u32(c.ecx.wrapping_add(4), c.edx)?;
    c.eax = m.u32(c.eax.wrapping_add(8))?;
    m.set_u32(c.ecx.wrapping_add(8), c.eax)?;
    c.ecx = m.u32(c.esp.wrapping_add(0x1c))?;
    c.eax = zero(c);
    m.set_u8(c.esi.wrapping_add(0x30), 0)?;
    m.set_u8(c.esi.wrapping_add(0x31), 1)?;
    let count = word(m, c.ecx.wrapping_add(0x2e))?;
    set_word(&mut c.eax, count);
    sub_flags(c, count, 0, 16);
    c.ebx = 0xa;
    if count as i16 > 0 {
        c.ebx = c.eax;
    }
    sub_flags(c, c.ebx, 0, 16);
    Ok(())
}

fn create_creature(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = m.u32(c.esp.wrapping_add(0x18))?;
    c.ecx = m.u32(c.esp.wrapping_add(0x1c))?;
    test16(c, c.edi);
    set_low(&mut c.edx, (c.edi as u16 == 0).into());
    push(c, m, c.edx)?;
    push(c, m, c.eax)?;
    c.eax = m.u32(c.esp.wrapping_add(0x18))?;
    push(c, m, c.ebp)?;
    m.call(c, CREATE_CREATURE, 0x28db9a)
}

fn count_placed(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let count = word(m, c.esi.wrapping_add(0x14))?;
    set_word(&mut c.eax, count);
    test16(c, count);
    c.ebx = pop(c, m)?;
    if count as i16 <= 0 {
        push(c, m, c.ebp)?;
        return m.call(c, DELETE_SWARM, 0x28dbb0);
    }
    store_word(m, c.esi.wrapping_add(0x16), c.eax)?;
    placed(c, m)
}

fn placed(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = c.ebp;
    c.ebp = pop(c, m)?;
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ecx = pop(c, m)?;
    m.ret(c, 8)
}

/// `0x28e200`: remove every creature of swarm `[esp+4]`, then the swarm.
fn delete(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        DELETE_SWARM => {
            c.eax = m.u32(SWARMS)?;
            c.ecx = m.u32(c.eax.wrapping_add(0x44))?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.edi = m.u32(c.esp.wrapping_add(0xc))?;
            c.esi = c.edi;
            c.esi = and(c, c.esi, 0xffff);
            c.esi = imul(c, c.esi, 0x34);
            c.esi = add(c, c.esi, c.ecx);
            let count = word(m, c.esi.wrapping_add(0x14))?;
            sub_flags(c, count, 0, 16);
            if count as i16 > 0 {
                c.eax = m.u32(c.esi.wrapping_add(0x18))?;
                cmp(c, c.eax, u32::MAX);
                if c.eax != u32::MAX {
                    return delete_creature(c, m);
                }
            }
            release_swarm(c, m)
        }
        0x28e23b => {
            c.eax = m.u32(c.esi.wrapping_add(0x18))?;
            cmp(c, c.eax, u32::MAX);
            if c.eax != u32::MAX {
                delete_creature(c, m)
            } else {
                release_swarm(c, m)
            }
        }
        0x28e2a1 => {
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            m.ret(c, 4)
        }
        _ => Err(invalid(pc)),
    }
}

fn delete_creature(c: &mut CpuAbi, m: &mut Guest) -> Step {
    push(c, m, 0)?;
    push(c, m, 1)?;
    push(c, m, c.eax)?;
    push(c, m, c.edi)?;
    m.call(c, REMOVE_CREATURE, 0x28e23b)
}

fn release_swarm(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = m.u32(c.esi.wrapping_add(4))?;
    cmp(c, c.eax, u32::MAX);
    if c.eax != u32::MAX {
        c.ecx = m.u32(ACTORS)?;
        c.edx = m.u32(c.ecx.wrapping_add(0x44))?;
        c.eax = and(c, c.eax, 0xffff);
        c.eax = imul(c, c.eax, 0x888);
        c.ecx = m.u32(c.eax.wrapping_add(c.edx).wrapping_add(0x1c))?;
        c.eax = add(c, c.eax, c.edx);
        cmp(c, c.ecx, c.edi);
        if c.ecx == c.edi {
            m.set_u32(c.eax.wrapping_add(0x1c), u32::MAX)?;
        }
    }
    let spawned = m.u8(c.esi.wrapping_add(0x31))?;
    set_low(&mut c.eax, spawned);
    test8(c, spawned.into());
    if spawned != 0 {
        c.eax = m.u32(SPAWNERS)?;
        c.eax = add(c, c.eax, 0x48);
        c.ecx = 5;
        while c.ecx != 0 {
            let swarm = m.u32(c.eax)?;
            cmp(c, swarm, c.edi);
            if swarm == c.edi {
                m.set_u32(c.eax, u32::MAX)?;
            }
            c.eax = add(c, c.eax, 0x50);
            c.ecx = dec(c, c.ecx);
        }
    }
    c.edx = m.u32(SWARMS)?;
    c.eax = c.edi;
    m.call(c, DELETE_DATUM, 0x28e2a1)
}

/// `0x28e390`: take creature `[esp+8]` out of swarm `[esp+4]`, releasing it if
/// `[esp+0xc]` and deleting the emptied swarm and actor if `[esp+0x10]`.
fn remove_creature(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        REMOVE_CREATURE => find_creature(c, m),
        CREATURE_LOOP => walk_creatures(c, m),
        0x28e456 => {
            push(c, m, c.ebp)?;
            m.call(c, DETACH_OBJECT, 0x28e45c)
        }
        0x28e45c => uncount_creature(c, m),
        0x28e48e => delete_emptied(c, m),
        0x28e498 => removed(c, m),
        _ => Err(invalid(pc)),
    }
}

fn find_creature(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = m.u32(SWARMS)?;
    c.edx = m.u32(c.ecx.wrapping_add(0x44))?;
    push(c, m, c.esi)?;
    c.esi = m.u32(c.esp.wrapping_add(8))?;
    c.esi = and(c, c.esi, 0xffff);
    c.esi = imul(c, c.esi, 0x34);
    c.esi = add(c, c.esi, c.edx);
    c.ecx = m.u32(c.esi.wrapping_add(0x18))?;
    c.edx = c.esi.wrapping_add(0x18);
    let al = zero(c) as u8;
    set_low(&mut c.eax, al);
    cmp(c, c.ecx, u32::MAX);
    if c.ecx == u32::MAX {
        c.esi = pop(c, m)?;
        return m.ret(c, 0x10);
    }
    push(c, m, c.ebp)?;
    c.ebp = m.u32(OBJECTS)?;
    c.eax = m.u32(c.ebp.wrapping_add(0x44))?;
    push(c, m, c.ebx)?;
    push(c, m, c.edi)?;
    walk_creatures(c, m)
}

// A corrupt cycle must still give the dispatcher a chance to preempt.
fn walk_creatures(c: &mut CpuAbi, m: &mut Guest) -> Step {
    for _ in 0..256 {
        c.edi = m.u32(c.edx)?;
        c.ecx = c.edi;
        c.ecx = triple(and(c, c.ecx, 0xffff));
        c.ecx = m.u32(c.eax.wrapping_add(c.ecx * 4 + 8))?;
        c.ebx = m.u32(c.ecx.wrapping_add(0x134))?;
        test(c, c.ebx);
        if c.ebx != 0 {
            return creature_missing(c, m);
        }
        c.ebx = signed_word(m, c.ecx.wrapping_add(0x13a))?;
        c.ebx = add(c, c.ebx, c.ecx);
        if c.ebx == 0 {
            return creature_missing(c, m);
        }
        c.ecx = m.u32(c.esp.wrapping_add(0x18))?;
        cmp(c, c.edi, c.ecx);
        if c.edi == c.ecx {
            return unlink_creature(c, m);
        }
        c.ecx = m.u32(c.ebx.wrapping_add(0xc))?;
        cmp(c, c.ecx, u32::MAX);
        c.edx = c.ebx.wrapping_add(0xc);
        if c.ecx == u32::MAX {
            return creature_missing(c, m);
        }
    }
    Ok(TransferAbi::resume(CREATURE_LOOP))
}

fn creature_missing(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    let al = zero(c) as u8;
    set_low(&mut c.eax, al);
    c.ebp = pop(c, m)?;
    c.esi = pop(c, m)?;
    m.ret(c, 0x10)
}

fn unlink_creature(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = m.u32(c.ebx.wrapping_add(0xc))?;
    m.set_u32(c.edx, c.eax)?;
    c.eax = c.ecx;
    c.ecx = m.u32(c.ebp.wrapping_add(0x44))?;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = triple(c.eax);
    c.eax = shl(c, c.eax, 2);
    c.ecx = m.u32(c.eax.wrapping_add(c.ecx).wrapping_add(8))?;
    let at = c.ecx.wrapping_add(0x12c);
    let flags = m.u8(at)? & 0xfe;
    m.set_u8(at, flags)?;
    test8(c, flags.into());
    c.edx = m.u32(c.ebp.wrapping_add(0x44))?;
    c.eax = m.u32(c.eax.wrapping_add(c.edx).wrapping_add(8))?;
    c.ecx = m.u32(c.eax.wrapping_add(0x134))?;
    test(c, c.ecx);
    set_low(&mut c.ebx, 1);
    if c.ecx == 0 {
        c.edi = signed_word(m, c.eax.wrapping_add(0x13a))?;
        c.edi = add(c, c.edi, c.eax);
    } else {
        c.edi = zero(c);
    }
    let release = m.u8(c.esp.wrapping_add(0x1c))?;
    set_low(&mut c.eax, release);
    test8(c, release.into());
    if release != 0 {
        c.ebp = m.u32(c.esp.wrapping_add(0x18))?;
        push(c, m, c.ebp)?;
        return m.call(c, FORGET_PROP, 0x28e456);
    }
    uncount_creature(c, m)
}

fn uncount_creature(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = minus_one(c);
    test(c, c.edi);
    if c.edi != 0 {
        for offset in [8, 4, 0xc] {
            m.set_u32(c.edi.wrapping_add(offset), c.eax)?;
        }
    }
    let at = c.esi.wrapping_add(0x14);
    let count = word(m, at)?;
    store_word(m, at, count.wrapping_sub(1))?;
    keep_carry(c, |c| sub_flags(c, count, 1, 16));
    let left = word(m, at)?;
    sub_flags(c, left, 0, 16);
    if left != 0 {
        return removed(c, m);
    }
    let finish = m.u8(c.esp.wrapping_add(0x20))?;
    set_low(&mut c.ecx, finish);
    test8(c, finish.into());
    if finish == 0 {
        return removed(c, m);
    }
    c.esi = m.u32(c.esi.wrapping_add(4))?;
    cmp(c, c.esi, c.eax);
    if c.esi != c.eax {
        push(c, m, 0)?;
        push(c, m, c.esi)?;
        return m.call(c, DELETE_ACTOR, 0x28e48e);
    }
    delete_emptied(c, m)
}

fn delete_emptied(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = m.u32(c.esp.wrapping_add(0x14))?;
    push(c, m, c.eax)?;
    m.call(c, DELETE_SWARM, 0x28e498)
}

fn removed(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    set_low(&mut c.eax, c.ebx as u8);
    c.ebx = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.esi = pop(c, m)?;
    m.ret(c, 0x10)
}

/// `0x28e4b0`: the handle, position and velocity of a target of kind `dx`,
/// into `ebx`, `[esp+4]` and `edi`.
fn target_info(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x28e4b0 => target_info_enter(c, m),
        0x28e54b => {
            c.ecx = m.u32(c.ebp.wrapping_add(0x20))?;
            m.set_u32(c.ebx, c.ecx)?;
            c.edx = c.eax.wrapping_add(4);
            c.ecx = m.u32(c.edx)?;
            m.set_u32(c.esi, c.ecx)?;
            c.ecx = m.u32(c.edx.wrapping_add(4))?;
            m.set_u32(c.esi.wrapping_add(4), c.ecx)?;
            c.edx = m.u32(c.edx.wrapping_add(8))?;
            m.set_u32(c.esi.wrapping_add(8), c.edx)?;
            c.eax = add(c, c.eax, 0x30);
            c.ecx = m.u32(c.eax)?;
            m.set_u32(c.edi, c.ecx)?;
            c.edx = m.u32(c.eax.wrapping_add(4))?;
            m.set_u32(c.edi.wrapping_add(4), c.edx)?;
            c.eax = m.u32(c.eax.wrapping_add(8))?;
            c.ebp = pop(c, m)?;
            m.set_u32(c.edi.wrapping_add(8), c.eax)?;
            target_found(c, m)
        }
        0x28e59c => {
            c.ebp = add(c, c.ebp, 0x30);
            c.ecx = m.u32(c.ebp)?;
            m.set_u32(c.edi, c.ecx)?;
            c.edx = m.u32(c.ebp.wrapping_add(4))?;
            m.set_u32(c.edi.wrapping_add(4), c.edx)?;
            c.eax = m.u32(c.ebp.wrapping_add(8))?;
            m.set_u32(c.edi.wrapping_add(8), c.eax)?;
            set_low(&mut c.eax, 1);
            c.ebp = pop(c, m)?;
            c.esi = pop(c, m)?;
            m.ret(c, 4)
        }
        _ => Err(invalid(pc)),
    }
}

fn target_found(c: &mut CpuAbi, m: &mut Guest) -> Step {
    set_low(&mut c.eax, 1);
    c.esi = pop(c, m)?;
    m.ret(c, 4)
}

fn target_info_enter(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let al = zero(c) as u8;
    set_low(&mut c.eax, al);
    cmp(c, c.ecx, u32::MAX);
    push(c, m, c.esi)?;
    c.esi = m.u32(c.esp.wrapping_add(8))?;
    m.set_u32(c.ebx, u32::MAX)?;
    if c.ecx == u32::MAX {
        c.esi = pop(c, m)?;
        return m.ret(c, 4);
    }
    c.edx = c.edx as u16 as i16 as u32;
    c.edx = dec(c, c.edx);
    push(c, m, c.ebp)?;
    if c.edx == 0 {
        c.eax = c.ecx;
        c.eax = and(c, c.eax, 0xffff);
        c.edx = triple(c.eax);
        c.eax = m.u32(OBJECTS)?;
        c.eax = m.u32(c.eax.wrapping_add(0x44))?;
        c.ebp = m.u32(c.eax.wrapping_add(c.edx.wrapping_mul(4)).wrapping_add(8))?;
        c.eax = c.ecx;
        m.set_u32(c.ebx, c.ecx)?;
        return m.call(c, OBJECT_POSITION, 0x28e59c);
    }
    c.edx = dec(c, c.edx);
    if c.edx == 0 {
        c.edx = m.u32(PROPS)?;
        c.eax = m.u32(c.edx.wrapping_add(0x44))?;
        c.ecx = and(c, c.ecx, 0xffff);
        c.ecx = imul(c, c.ecx, 0x3c);
        c.ecx = add(c, c.ecx, c.eax);
        c.ebp = c.ecx;
        return m.call(c, PROP_STATE, 0x28e54b);
    }
    c.edx = dec(c, c.edx);
    if c.edx != 0 {
        c.ebp = pop(c, m)?;
        m.set_u32(c.ebx, u32::MAX)?;
        c.esi = pop(c, m)?;
        return m.ret(c, 4);
    }
    c.eax = m.u32(ACTORS)?;
    c.edx = m.u32(c.eax.wrapping_add(0x44))?;
    c.ecx = and(c, c.ecx, 0xffff);
    c.ecx = imul(c, c.ecx, 0x888);
    c.ecx = add(c, c.ecx, c.edx);
    c.edx = m.u32(c.ecx.wrapping_add(0x18))?;
    m.set_u32(c.ebx, c.edx)?;
    c.eax = c.ecx.wrapping_add(0x238);
    c.edx = m.u32(c.eax)?;
    m.set_u32(c.esi, c.edx)?;
    c.edx = m.u32(c.eax.wrapping_add(4))?;
    m.set_u32(c.esi.wrapping_add(4), c.edx)?;
    c.eax = m.u32(c.eax.wrapping_add(8))?;
    m.set_u32(c.esi.wrapping_add(8), c.eax)?;
    c.ecx = add(c, c.ecx, 0x22c);
    c.edx = m.u32(c.ecx)?;
    m.set_u32(c.edi, c.edx)?;
    c.eax = m.u32(c.ecx.wrapping_add(4))?;
    m.set_u32(c.edi.wrapping_add(4), c.eax)?;
    c.ecx = m.u32(c.ecx.wrapping_add(8))?;
    c.ebp = pop(c, m)?;
    m.set_u32(c.edi.wrapping_add(8), c.ecx)?;
    target_found(c, m)
}

/// `0x28e5c0`: run down creature `ecx`'s cooldown.
fn update_timers(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    let jumping = m.u8(c.ecx.wrapping_add(0x57))?;
    set_low(&mut c.edx, jumping);
    test8(c, jumping.into());
    if jumping == 0 {
        c.edx = m.u32(OBJECTS)?;
        c.edx = m.u32(c.edx.wrapping_add(0x44))?;
        c.eax = triple(and(c, c.eax, 0xffff));
        c.eax = m.u32(c.edx.wrapping_add(c.eax * 4 + 8))?;
        let flags = m.u8(c.eax.wrapping_add(0x12c))? >> 5;
        set_low(&mut c.edx, flags);
        test8(c, u32::from(flags & 1));
        if flags & 1 == 0 {
            c.eax = zero(c);
            let ticks = word(m, c.ecx.wrapping_add(0x4c))?;
            set_word(&mut c.eax, ticks);
            test16(c, ticks);
            if ticks as i16 > 0 {
                c.eax = dec(c, c.eax);
                store_word(m, c.ecx.wrapping_add(0x4c), c.eax)?;
            }
        }
    }
    m.ret(c, 0)
}

/// `0x28f0e0`: creature `[esp+4]` leaps onto `[esp+8]` along the surface
/// normal `eax` and dies, its component in `ebx`.
fn infect(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x28f0e0 => infect_enter(c, m),
        0x28f200 => {
            let epsilon = m.u32(EPSILON)?;
            if above(c, pc, 0, epsilon)? {
                c.edx = c.esi;
                c.ecx = c.esp.wrapping_add(0x10);
            } else {
                c.edx = zero(c);
                c.ecx = zero(c);
            }
            death_effect(c, m)
        }
        0x28f222 => {
            c.eax = m.u32(c.esp.wrapping_add(0x24))?;
            c.edx = zero(c);
            let kind = word(m, c.ebx)?;
            set_word(&mut c.edx, kind);
            push(c, m, c.edx)?;
            push(c, m, c.ebp)?;
            push(c, m, c.eax)?;
            m.call(c, DEATH_DAMAGE, 0x28f233)
        }
        0x28f233 => {
            c.ecx = m.u32(OBJECTS)?;
            c.eax = m.u32(c.ecx.wrapping_add(0x44))?;
            let flags = m.u8(c.eax.wrapping_add(c.edi).wrapping_add(2))?;
            set_low(&mut c.ecx, flags);
            c.eax = add(c, c.eax, c.edi);
            let flags = flags & 0xdf;
            set_low(&mut c.ecx, flags);
            test8(c, flags.into());
            m.set_u8(c.eax.wrapping_add(2), flags)?;
            c.ecx = m.u32(c.esp.wrapping_add(0xc))?;
            c.eax = m.u32(c.ecx.wrapping_add(0x134))?;
            test(c, c.eax);
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            if c.eax == 0 {
                c.eax = signed_word(m, c.ecx.wrapping_add(0x13a))?;
                c.eax = add(c, c.eax, c.ecx);
                if c.eax != 0 {
                    m.set_u8(c.eax.wrapping_add(0xa4), 1)?;
                    m.set_u32(c.eax.wrapping_add(0xac), 0x0600_0086)?;
                    m.set_u32(c.eax.wrapping_add(0xa8), 0x0600_05b6)?;
                }
            }
            set_low(&mut c.eax, 1);
            c.esp = add(c, c.esp, 0x10);
            m.ret(c, 8)
        }
        _ => Err(invalid(pc)),
    }
}

/// `fld`/`fmul`/`fsubp` sequences: the address, bytes and memory operand of
/// each instruction.
fn x87_run(
    c: &mut CpuAbi,
    m: &mut Guest,
    mut pc: u32,
    code: &[(&[u8], Option<u32>)],
) -> Result<(), GuestFault> {
    for &(bytes, operand) in code {
        x87(c, m, pc, bytes, operand)?;
        pc += bytes.len() as u32;
    }
    Ok(())
}

fn infect_enter(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 0x10);
    let normal = c.eax;
    let block = c.ebx;
    x87(
        c,
        m,
        0x28f0e3,
        &[0xd9, 0x40, 8],
        Some(normal.wrapping_add(8)),
    )?;
    push(c, m, c.ebp)?;
    x87(
        c,
        m,
        0x28f0e7,
        &[0xd8, 0x4b, 0x40],
        Some(block.wrapping_add(0x40)),
    )?;
    push(c, m, c.esi)?;
    x87(
        c,
        m,
        0x28f0eb,
        &[0xd9, 0x40, 4],
        Some(normal.wrapping_add(4)),
    )?;
    c.esi = block.wrapping_add(0x3c);
    let v = c.esi;
    x87(c, m, 0x28f0f1, &[0xd8, 0x4e, 8], Some(v.wrapping_add(8)))?;
    c.ebp = m.u32(c.esp.wrapping_add(0x1c))?;
    c.ecx = c.ebp;
    c.ecx = and(c, c.ecx, 0xffff);
    x87(c, m, 0x28f100, &[0xde, 0xe9], None)?;
    push(c, m, c.edi)?;
    c.edi = triple(c.ecx);
    c.ecx = m.u32(OBJECTS)?;
    let slot = |offset: u32, c: &CpuAbi| c.esp.wrapping_add(offset);
    let cross_x = slot(0x10, c);
    x87(c, m, 0x28f10c, &[0xd9, 0x5c, 0x24, 0x10], Some(cross_x))?;
    c.edx = m.u32(c.ecx.wrapping_add(0x44))?;
    x87(c, m, 0x28f113, &[0xd9, 0x46, 8], Some(v.wrapping_add(8)))?;
    c.edi = shl(c, c.edi, 2);
    x87(c, m, 0x28f119, &[0xd8, 0x08], Some(normal))?;
    c.ecx = m.u32(c.edx.wrapping_add(c.edi).wrapping_add(8))?;
    x87(
        c,
        m,
        0x28f11f,
        &[0xd9, 0x40, 8],
        Some(normal.wrapping_add(8)),
    )?;
    m.set_u32(c.esp.wrapping_add(0xc), c.ecx)?;
    let (x, y, z, length) = (cross_x, slot(0x14, c), slot(0x18, c), slot(0x20, c));
    x87_run(
        c,
        m,
        0x28f126,
        &[
            (&[0xd8, 0x0e], Some(v)),
            (&[0xde, 0xe9], None),
            (&[0xd9, 0x5c, 0x24, 0x14], Some(y)),
            (&[0xd9, 0x06], Some(v)),
            (&[0xd8, 0x48, 0x04], Some(normal.wrapping_add(4))),
            (&[0xd9, 0x46, 0x04], Some(v.wrapping_add(4))),
            (&[0xd8, 0x08], Some(normal)),
            (&[0xde, 0xe9], None),
            (&[0xd9, 0x54, 0x24, 0x18], Some(z)),
            (&[0xd8, 0x4c, 0x24, 0x18], Some(z)),
            (&[0xd9, 0x44, 0x24, 0x10], Some(x)),
            (&[0xd8, 0x4c, 0x24, 0x10], Some(x)),
            (&[0xde, 0xc1], None),
            (&[0xd9, 0x44, 0x24, 0x14], Some(y)),
            (&[0xd8, 0x4c, 0x24, 0x14], Some(y)),
            (&[0xde, 0xc1], None),
            (&[0xd9, 0xfa], None),
            (&[0xd9, 0x54, 0x24, 0x20], Some(length)),
            (&[0xd9, 0xe1], None),
            (&[0xd9, 0x05, 0xdc, 0xdb, 0x45, 0x00], Some(LENGTH_EPSILON)),
            (&[0xdf, 0xf1], None),
            (&[0xdd, 0xd8], None),
        ],
    )?;
    // `ja`: the threshold is above the length.
    if c.eflags & 0x41 == 0 {
        c.edx = zero(c);
        c.ecx = zero(c);
        return death_effect(c, m);
    }
    load(c, m, 4, length)?;
    let epsilon = m.u32(EPSILON)?;
    let long = above(c, 0x28f174, 4, epsilon)?;
    load(c, m, 0, ONE)?;
    load(c, m, 3, z)?;
    sse(c, 0x28f189, SseOp::DivSs, 0, low(c, 4))?;
    c.xmm[1] = c.xmm[0];
    let operand = m.u32(x)?;
    sse(c, 0x28f190, SseOp::MulSs, 1, operand)?;
    c.xmm[2] = c.xmm[0];
    let operand = m.u32(y)?;
    sse(c, 0x28f199, SseOp::MulSs, 2, operand)?;
    sse(c, 0x28f19f, SseOp::MulSs, 3, low(c, 0))?;
    if !long {
        c.edx = zero(c);
        c.ecx = zero(c);
        return death_effect(c, m);
    }
    load(c, m, 4, v.wrapping_add(4))?;
    load(c, m, 0, v.wrapping_add(8))?;
    sse(c, 0x28f1af, SseOp::MulSs, 0, low(c, 2))?;
    sse(c, 0x28f1b3, SseOp::MulSs, 4, low(c, 3))?;
    sse(c, 0x28f1b7, SseOp::SubSs, 0, low(c, 4))?;
    store(c, m, x, 0)?;
    load(c, m, 0, v)?;
    sse(c, 0x28f1c5, SseOp::MulSs, 0, low(c, 3))?;
    load(c, m, 3, v.wrapping_add(8))?;
    sse(c, 0x28f1ce, SseOp::MulSs, 3, low(c, 1))?;
    sse(c, 0x28f1d2, SseOp::SubSs, 0, low(c, 3))?;
    store(c, m, y, 0)?;
    load(c, m, 0, v.wrapping_add(4))?;
    sse(c, 0x28f1e1, SseOp::MulSs, 0, low(c, 1))?;
    load(c, m, 1, v)?;
    sse(c, 0x28f1e9, SseOp::MulSs, 1, low(c, 2))?;
    sse(c, 0x28f1ed, SseOp::SubSs, 0, low(c, 1))?;
    c.eax = x;
    store(c, m, z, 0)?;
    m.call(c, NORMALIZE, 0x28f200)
}

fn death_effect(c: &mut CpuAbi, m: &mut Guest) -> Step {
    push(c, m, 0)?;
    push(c, m, 0)?;
    c.eax = c.ebx.wrapping_add(0x60);
    push(c, m, c.ebp)?;
    m.call(c, DEATH_EFFECT, 0x28f222)
}

/// `0x28f290`: whether creature `eax`'s command script has it look somewhere,
/// the direction into `[esp+4]` and its up into `[esp+8]`.
fn command_script(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x28f290 => command_script_enter(c, m),
        0x28f328 => {
            c.eax = c.edi.wrapping_add(0x30);
            c.edi = c.esp.wrapping_add(0x10);
            c.ebx = c.esi;
            m.call(c, DIFFERENCE, 0x28f336)
        }
        0x28f336 => {
            c.eax = c.edi;
            m.call(c, NORMALIZE, 0x28f33d)
        }
        0x28f33d => {
            let epsilon = m.u32(EPSILON)?;
            let long = above(c, pc, 0, epsilon)?;
            c.esi = pop(c, m)?;
            c.ebx = pop(c, m)?;
            if !long {
                return command_script_idle(c, m);
            }
            c.eax = m.u32(c.esp.wrapping_add(0x24))?;
            c.ecx = m.u32(c.esp.wrapping_add(8))?;
            c.edx = m.u32(c.esp.wrapping_add(0xc))?;
            m.set_u32(c.eax, c.ecx)?;
            c.ecx = m.u32(c.esp.wrapping_add(0x10))?;
            m.set_u32(c.eax.wrapping_add(4), c.edx)?;
            c.edx = m.u32(UP_VECTOR)?;
            m.set_u32(c.eax.wrapping_add(8), c.ecx)?;
            command_script_up(c, m)
        }
        _ => Err(invalid(pc)),
    }
}

fn command_script_enter(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 0x18);
    c.edx = m.u32(OBJECTS)?;
    c.edx = m.u32(c.edx.wrapping_add(0x44))?;
    c.ecx = c.eax;
    c.ecx = triple(and(c, c.ecx, 0xffff));
    c.ecx = m.u32(c.edx.wrapping_add(c.ecx * 4 + 8))?;
    c.edx = m.u32(c.ecx.wrapping_add(0x134))?;
    test(c, c.edx);
    push(c, m, c.ebp)?;
    c.ebp = m.u32(c.esp.wrapping_add(0x24))?;
    push(c, m, c.edi)?;
    m.set_u8(c.esp.wrapping_add(0x28), 0)?;
    if c.edx == 0 {
        c.edi = signed_word(m, c.ecx.wrapping_add(0x13a))?;
        c.edi = add(c, c.edi, c.ecx);
    } else {
        c.edi = zero(c);
    }
    let busy = word(m, c.edi.wrapping_add(0x2c))?;
    sub_flags(c, busy, 0, 16);
    if busy != 0 {
        return command_script_idle(c, m);
    }
    let flags = m.u8(c.edi.wrapping_add(0x2b))?;
    set_low(&mut c.ecx, flags);
    test8(c, u32::from(flags & 1));
    if flags & 1 != 0 {
        c.eax = m.u32(c.esp.wrapping_add(0x24))?;
        c.edi = add(c, c.edi, 0x34);
        c.ecx = m.u32(c.edi)?;
        m.set_u32(c.eax, c.ecx)?;
        c.edx = m.u32(c.edi.wrapping_add(4))?;
        m.set_u32(c.eax.wrapping_add(4), c.edx)?;
        c.ecx = m.u32(c.edi.wrapping_add(8))?;
        c.edx = m.u32(UP_VECTOR)?;
        m.set_u32(c.eax.wrapping_add(8), c.ecx)?;
        return command_script_up(c, m);
    }
    test8(c, u32::from(flags & 0x40));
    if flags & 0x40 == 0 {
        return command_script_idle(c, m);
    }
    push(c, m, c.ebx)?;
    push(c, m, c.esi)?;
    c.esi = c.esp.wrapping_add(0x1c);
    m.call(c, OBJECT_POSITION, 0x28f328)
}

/// Copy the up vector `edx` to `ebp` and report a direction.
fn command_script_up(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = m.u32(c.edx)?;
    m.set_u32(c.ebp, c.eax)?;
    c.ecx = m.u32(c.edx.wrapping_add(4))?;
    m.set_u32(c.ebp.wrapping_add(4), c.ecx)?;
    c.edx = m.u32(c.edx.wrapping_add(8))?;
    c.edi = pop(c, m)?;
    m.set_u32(c.ebp.wrapping_add(8), c.edx)?;
    set_low(&mut c.eax, 1);
    c.ebp = pop(c, m)?;
    c.esp = add(c, c.esp, 0x18);
    m.ret(c, 8)
}

fn command_script_idle(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = m.u32(ZERO_VECTOR)?;
    c.ecx = m.u32(c.eax)?;
    m.set_u32(c.ebp, c.ecx)?;
    c.edx = m.u32(c.eax.wrapping_add(4))?;
    m.set_u32(c.ebp.wrapping_add(4), c.edx)?;
    c.eax = m.u32(c.eax.wrapping_add(8))?;
    m.set_u32(c.ebp.wrapping_add(8), c.eax)?;
    let found = m.u8(c.esp.wrapping_add(0x28))?;
    set_low(&mut c.eax, found);
    c.edi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.esp = add(c, c.esp, 0x18);
    m.ret(c, 8)
}

/// `0x28f600`: write creature `eax`'s unit control from its component.
fn control(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        CONTROL_CREATURE => {
            c.esp = sub(c, c.esp, 0x30);
            c.eax = and(c, c.eax, 0xffff);
            push(c, m, c.ebx)?;
            c.ebx = m.u32(OBJECTS)?;
            push(c, m, c.edi)?;
            c.edi = triple(c.eax);
            c.eax = m.u32(c.ebx.wrapping_add(0x44))?;
            c.edi = shl(c, c.edi, 2);
            c.eax = m.u32(c.eax.wrapping_add(c.edi).wrapping_add(8))?;
            c.ecx = m.u32(c.eax.wrapping_add(0x134))?;
            test(c, c.ecx);
            if c.ecx != 0 {
                return control_exit(c, m);
            }
            push(c, m, c.esi)?;
            c.esi = signed_word(m, c.eax.wrapping_add(0x13a))?;
            c.esi = add(c, c.esi, c.eax);
            if c.esi == 0 {
                c.esi = pop(c, m)?;
                return control_exit(c, m);
            }
            c.edx = c.esp.wrapping_add(0xc);
            m.call(c, CONTROL_DATA, 0x28f644)
        }
        0x28f644 => {
            write_control(c, m)?;
            c.esi = pop(c, m)?;
            control_exit(c, m)
        }
        _ => Err(invalid(pc)),
    }
}

/// `or`/`and byte [esp+0x14], bits`.
fn flag_byte(c: &mut CpuAbi, m: &mut Guest, keep: u8, set: u8) -> Result<(), GuestFault> {
    let at = c.esp.wrapping_add(0x14);
    let v = m.u8(at)? & keep | set;
    m.set_u8(at, v)?;
    test8(c, v.into());
    Ok(())
}

fn write_control(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    let jumping = m.u8(c.esi.wrapping_add(0x57))?;
    set_low(&mut c.eax, jumping);
    test8(c, jumping.into());
    if jumping != 0 {
        flag_byte(c, m, 0xff, 0x10)?;
    } else {
        flag_byte(c, m, 0xef, 0)?;
    }
    flag_byte(c, m, 0xff, 8)?;
    let stack = c.esp;
    let slot = |offset: u32| stack.wrapping_add(offset);
    c.ecx = c.esi.wrapping_add(0x80);
    c.edx = m.u32(c.ecx)?;
    c.eax = m.u32(c.ecx.wrapping_add(4))?;
    c.ecx = m.u32(c.ecx.wrapping_add(8))?;
    m.set_u32(slot(0x24), c.edx)?;
    m.set_u32(slot(0x28), c.eax)?;
    c.edx = c.esi.wrapping_add(0x8c);
    c.eax = m.u32(c.edx)?;
    m.set_u32(slot(0x30), c.eax)?;
    m.set_u32(slot(0x2c), c.ecx)?;
    c.ecx = m.u32(c.edx.wrapping_add(4))?;
    c.edx = m.u32(c.edx.wrapping_add(8))?;
    c.eax = c.esi.wrapping_add(0x98);
    m.set_u32(slot(0x34), c.ecx)?;
    c.ecx = m.u32(c.eax)?;
    m.set_u32(slot(0x38), c.edx)?;
    c.edx = m.u32(c.eax.wrapping_add(4))?;
    c.eax = m.u32(c.eax.wrapping_add(8))?;
    m.set_u32(slot(0x20), c.eax)?;
    let acting = m.u8(c.esi.wrapping_add(0xa4))?;
    set_low(&mut c.eax, acting);
    test8(c, acting.into());
    m.set_u32(slot(0x18), c.ecx)?;
    m.set_u32(slot(0x1c), c.edx)?;
    if acting != 0 {
        c.ecx = m.u32(c.esi.wrapping_add(0xac))?;
        c.edx = m.u32(c.esi.wrapping_add(0xa8))?;
        flag_byte(c, m, 0xff, 1)?;
        m.set_u32(slot(0xc), c.ecx)?;
        m.set_u32(slot(0x10), c.edx)?;
        m.set_u8(c.esi.wrapping_add(0xa4), 0)?;
    }
    c.eax = m.u32(c.ebx.wrapping_add(0x44))?;
    c.edi = m.u32(c.eax.wrapping_add(c.edi).wrapping_add(8))?;
    c.edi = add(c, c.edi, 0x13c);
    c.ecx = 0xc;
    c.esi = slot(0xc);
    // `rep movsd`.
    let step: u32 = if c.eflags & 0x400 != 0 {
        4u32.wrapping_neg()
    } else {
        4
    };
    while c.ecx != 0 {
        let v = m.u32(c.esi)?;
        m.set_u32(c.edi, v)?;
        c.esi = c.esi.wrapping_add(step);
        c.edi = c.edi.wrapping_add(step);
        c.ecx -= 1;
    }
    Ok(())
}

fn control_exit(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 0x30);
    m.ret(c, 0)
}

/// The three passes of `0x28f700` over the swarm's creatures.
#[derive(Clone, Copy)]
enum Pass {
    Update,
    Move,
    Control,
}

/// `0x28f700`: update, move and control the creatures of actor `[esp+4]`.
fn update(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x28f700 => update_enter(c, m),
        0x28f7ad | 0x28f7c0 => {
            c.ebp = m.u32(SWARMS)?;
            visit(Pass::Update, c, m)
        }
        0x28f81c | 0x28f82c => visit(Pass::Move, c, m),
        0x28f876 | 0x28f880 => visit(Pass::Control, c, m),
        _ => Err(invalid(pc)),
    }
}

fn update_enter(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = m.u32(ACTORS)?;
    push(c, m, c.ebx)?;
    c.ebx = m.u32(c.esp.wrapping_add(8))?;
    push(c, m, c.ebp)?;
    push(c, m, c.esi)?;
    c.esi = m.u32(c.eax.wrapping_add(0x44))?;
    push(c, m, c.edi)?;
    c.ebp = m.u32(SWARMS)?;
    c.ecx = m.u32(c.ebp.wrapping_add(0x44))?;
    c.edi = c.ebx;
    c.edi = and(c, c.edi, 0xffff);
    c.edi = imul(c, c.edi, 0x888);
    c.eax = m.u32(c.edi.wrapping_add(c.esi).wrapping_add(0x1c))?;
    c.edi = add(c, c.edi, c.esi);
    c.eax = and(c, c.eax, 0xffff);
    c.eax = imul(c, c.eax, 0x34);
    c.esi = m.u32(c.eax.wrapping_add(c.ecx).wrapping_add(0x20))?;
    c.eax = add(c, c.eax, c.ecx);
    c.ecx = m.u32(TIME)?;
    c.edx = m.u32(c.ecx.wrapping_add(8))?;
    c.edx = sub(c, c.edx, c.esi);
    sse(c, 0x28f746, SseOp::Cvtsi2ss, 0, c.edx)?;
    let seconds = m.u32(c.ecx.wrapping_add(4))?;
    sse(c, 0x28f74a, SseOp::MulSs, 0, seconds)?;
    let stale = m.u32(STALE_SECONDS)?;
    if above(c, 0x28f74f, 0, stale)? {
        store_word(m, c.eax.wrapping_add(0x1c), 0)?;
    }
    c.eax = m.u32(c.edi.wrapping_add(0x1c))?;
    c.ecx = m.u32(c.ebp.wrapping_add(0x44))?;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = imul(c, c.eax, 0x34);
    c.esi = m.u32(c.eax.wrapping_add(c.ecx).wrapping_add(0x18))?;
    visit(Pass::Update, c, m)
}

/// Call the pass's function for the creature `esi`, or go to the next pass.
fn visit(pass: Pass, c: &mut CpuAbi, m: &mut Guest) -> Step {
    cmp(c, c.esi, u32::MAX);
    if c.esi == u32::MAX {
        return next_pass(pass, c, m);
    }
    // The component pointer and, for the last pass, the registers differ.
    let component = match pass {
        Pass::Update => {
            c.eax = c.esi;
            c.eax = and(c, c.eax, 0xffff);
            c.edx = triple(c.eax);
            c.eax = m.u32(OBJECTS)?;
            c.ecx = m.u32(c.eax.wrapping_add(0x44))?;
            c.eax = m.u32(c.ecx.wrapping_add(c.edx.wrapping_mul(4)).wrapping_add(8))?;
            c.ecx = m.u32(c.eax.wrapping_add(0x134))?;
            test(c, c.ecx);
            c.edx = c.esi;
            if c.ecx == 0 {
                c.ecx = signed_word(m, c.eax.wrapping_add(0x13a))?;
                c.ecx = add(c, c.ecx, c.eax);
                c.ecx
            } else {
                0
            }
        }
        Pass::Move => {
            c.edx = m.u32(c.ebx.wrapping_add(0x44))?;
            c.eax = c.esi;
            c.eax = and(c, c.eax, 0xffff);
            c.ecx = triple(c.eax);
            c.eax = m.u32(c.edx.wrapping_add(c.ecx.wrapping_mul(4)).wrapping_add(8))?;
            c.ecx = m.u32(c.eax.wrapping_add(0x134))?;
            test(c, c.ecx);
            c.edx = c.esi;
            if c.ecx == 0 {
                c.ecx = signed_word(m, c.eax.wrapping_add(0x13a))?;
                c.ecx = add(c, c.ecx, c.eax);
                c.ecx
            } else {
                0
            }
        }
        Pass::Control => {
            c.ecx = m.u32(c.ebx.wrapping_add(0x44))?;
            c.eax = c.esi;
            c.eax = and(c, c.eax, 0xffff);
            c.eax = triple(c.eax);
            c.ecx = m.u32(c.ecx.wrapping_add(c.eax.wrapping_mul(4)).wrapping_add(8))?;
            c.edx = m.u32(c.ecx.wrapping_add(0x134))?;
            test(c, c.edx);
            c.eax = c.esi;
            if c.edx == 0 {
                c.edx = signed_word(m, c.ecx.wrapping_add(0x13a))?;
                c.edx = add(c, c.edx, c.ecx);
                c.edx
            } else {
                0
            }
        }
    };
    match pass {
        Pass::Update => {
            let resume = if component != 0 {
                c.esi = m.u32(component.wrapping_add(0xc))?;
                push(c, m, c.edx)?;
                c.eax = c.ebx;
                0x28f7ad
            } else {
                push(c, m, c.edx)?;
                c.eax = c.ebx;
                c.esi = minus_one(c);
                0x28f7c0
            };
            m.call(c, UPDATE_CREATURE, resume)
        }
        Pass::Move => {
            c.eax = m.u32(c.esp.wrapping_add(0x14))?;
            let resume = if component != 0 {
                c.esi = m.u32(component.wrapping_add(0xc))?;
                push(c, m, c.edx)?;
                push(c, m, c.eax)?;
                0x28f81c
            } else {
                push(c, m, c.edx)?;
                push(c, m, c.eax)?;
                c.esi = minus_one(c);
                0x28f82c
            };
            m.call(c, MOVE_CREATURE, resume)
        }
        Pass::Control => {
            let resume = if component != 0 {
                c.esi = m.u32(component.wrapping_add(0xc))?;
                0x28f876
            } else {
                c.esi = minus_one(c);
                0x28f880
            };
            m.call(c, CONTROL_CREATURE, resume)
        }
    }
}

fn next_pass(pass: Pass, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pass {
        Pass::Update => {
            c.edx = m.u32(c.edi.wrapping_add(0x1c))?;
            c.eax = m.u32(c.ebp.wrapping_add(0x44))?;
            c.ebx = m.u32(OBJECTS)?;
            c.edx = and(c, c.edx, 0xffff);
            c.edx = imul(c, c.edx, 0x34);
            c.esi = m.u32(c.edx.wrapping_add(c.eax).wrapping_add(0x18))?;
            visit(Pass::Move, c, m)
        }
        Pass::Move => {
            c.ecx = m.u32(c.edi.wrapping_add(0x1c))?;
            c.edx = m.u32(c.ebp.wrapping_add(0x44))?;
            c.ecx = and(c, c.ecx, 0xffff);
            c.ecx = imul(c, c.ecx, 0x34);
            c.esi = m.u32(c.ecx.wrapping_add(c.edx).wrapping_add(0x18))?;
            visit(Pass::Control, c, m)
        }
        Pass::Control => {
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            c.ebx = pop(c, m)?;
            m.ret(c, 4)
        }
    }
}

/// `0x28fd00`: the deleted object `esi` leaves its swarm.
fn delete_object(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x28fd00 => {
            c.ecx = m.u32(OBJECTS)?;
            c.edx = m.u32(c.ecx.wrapping_add(0x44))?;
            c.eax = c.esi;
            c.eax = triple(and(c, c.eax, 0xffff));
            c.eax = m.u32(c.edx.wrapping_add(c.eax * 4 + 8))?;
            let kind = m.u8(c.eax.wrapping_add(0xaa))?;
            sub_flags(c, kind.into(), 0xc, 8);
            if kind != 0xc {
                return m.ret(c, 0);
            }
            c.ecx = m.u32(c.eax.wrapping_add(0x134))?;
            test(c, c.ecx);
            if c.ecx != 0 {
                return m.ret(c, 0);
            }
            c.ecx = signed_word(m, c.eax.wrapping_add(0x13a))?;
            c.ecx = add(c, c.ecx, c.eax);
            if c.ecx == 0 {
                return m.ret(c, 0);
            }
            c.eax = m.u32(c.ecx.wrapping_add(8))?;
            c.edx = minus_one(c);
            cmp(c, c.eax, c.edx);
            if c.eax == c.edx {
                return m.ret(c, 0);
            }
            c.eax = m.u32(c.ecx.wrapping_add(0x50))?;
            cmp(c, c.eax, c.edx);
            if c.eax != c.edx {
                c.eax = and(c, c.eax, 0xffff);
                c.eax = imul(c, c.eax, 0x3c);
                push(c, m, c.edi)?;
                c.edi = m.u32(PROPS)?;
                c.edi = m.u32(c.edi.wrapping_add(0x44))?;
                c.eax = m.u32(c.eax.wrapping_add(c.edi).wrapping_add(8))?;
                c.edi = m.u32(PROP_STATES)?;
                c.edi = m.u32(c.edi.wrapping_add(0x44))?;
                c.eax = and(c, c.eax, 0xffff);
                c.eax = imul(c, c.eax, 0xc4);
                m.set_u8(c.eax.wrapping_add(c.edi).wrapping_add(0x36), 0)?;
                store_word(m, c.ecx.wrapping_add(0x54), c.edx)?;
                c.edi = pop(c, m)?;
            }
            c.ecx = m.u32(c.ecx.wrapping_add(8))?;
            push(c, m, 1)?;
            push(c, m, 0)?;
            push(c, m, c.esi)?;
            push(c, m, c.ecx)?;
            m.call(c, REMOVE_CREATURE, 0x28fd88)
        }
        0x28fd88 => m.ret(c, 0),
        _ => Err(invalid(pc)),
    }
}

/// `0x28fe50`: creature `[esp+4]` died: tell its actor and clump, and take it
/// out of the swarm.
fn creature_died(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x28fe50 => creature_died_enter(c, m),
        0x28ff03 => {
            test(c, c.esi);
            c.edi = c.eax;
            if c.esi == 0 {
                return leave_swarm(c, m);
            }
            c.eax = m.u32(c.esi.wrapping_add(0x7c))?;
            cmp(c, c.eax, u32::MAX);
            if c.eax != u32::MAX {
                cmp(c, c.edi, u32::MAX);
                if c.edi != u32::MAX {
                    push(c, m, c.edi)?;
                    push(c, m, c.eax)?;
                    return m.call(c, CLUMP_NOTICE, 0x28ff1d);
                }
            }
            mark_prop(c, m)
        }
        0x28ff1d => {
            c.eax = m.u32(c.esi.wrapping_add(0x338))?;
            cmp(c, c.eax, u32::MAX);
            if c.eax == u32::MAX {
                return mark_prop(c, m);
            }
            c.ecx = m.u32(c.ebx.wrapping_add(4))?;
            c.edx = m.u32(PROPS)?;
            push(c, m, c.eax)?;
            c.eax = and(c, c.eax, 0xffff);
            c.eax = imul(c, c.eax, 0x3c);
            push(c, m, c.ecx)?;
            c.ecx = m.u32(c.edx.wrapping_add(0x44))?;
            c.edx = m.u32(c.eax.wrapping_add(c.ecx).wrapping_add(0x20))?;
            push(c, m, u32::MAX)?;
            push(c, m, u32::MAX)?;
            push(c, m, c.edx)?;
            push(c, m, c.edi)?;
            m.call(c, PROP_NOTICE, 0x28ff4d)
        }
        0x28ff4d => mark_prop(c, m),
        0x28ff89 => {
            c.esi = pop(c, m)?;
            died_exit(c, m, 3)
        }
        _ => Err(invalid(pc)),
    }
}

/// Pop `ebp`, `ebx` and `edi` as far as they were pushed.
fn died_exit(c: &mut CpuAbi, m: &mut Guest, pushed: u32) -> Step {
    if pushed > 2 {
        c.ebp = pop(c, m)?;
    }
    if pushed > 1 {
        c.ebx = pop(c, m)?;
    }
    c.edi = pop(c, m)?;
    m.ret(c, 4)
}

fn creature_died_enter(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = m.u32(OBJECTS)?;
    c.ecx = m.u32(c.eax.wrapping_add(0x44))?;
    c.eax = m.u32(c.esp.wrapping_add(4))?;
    c.eax = and(c, c.eax, 0xffff);
    c.edx = triple(c.eax);
    push(c, m, c.edi)?;
    c.edi = m.u32(c.ecx.wrapping_add(c.edx.wrapping_mul(4)).wrapping_add(8))?;
    c.eax = m.u32(c.edi.wrapping_add(0x134))?;
    test(c, c.eax);
    if c.eax != 0 {
        return died_exit(c, m, 1);
    }
    push(c, m, c.ebx)?;
    c.ebx = signed_word(m, c.edi.wrapping_add(0x13a))?;
    c.ebx = add(c, c.ebx, c.edi);
    if c.ebx == 0 {
        return died_exit(c, m, 2);
    }
    push(c, m, c.ebp)?;
    c.ebp = m.u32(c.edi.wrapping_add(0x14))?;
    cmp(c, c.ebp, u32::MAX);
    if c.ebp == u32::MAX {
        return died_exit(c, m, 3);
    }
    c.eax = c.ebp;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = triple(c.eax);
    c.eax = c.ecx.wrapping_add(c.eax.wrapping_mul(4));
    let team = m.u8(c.eax.wrapping_add(3))?;
    set_low(&mut c.ecx, team);
    test8(c, team.into());
    if team != 0 {
        return died_exit(c, m, 3);
    }
    c.edx = m.u32(c.eax.wrapping_add(8))?;
    c.eax = m.u32(c.ebx.wrapping_add(4))?;
    push(c, m, c.esi)?;
    c.ecx = u32::MAX;
    c.esi = zero(c);
    cmp(c, c.eax, c.ecx);
    if c.eax != c.ecx {
        c.ecx = m.u32(ACTORS)?;
        c.esi = m.u32(c.ecx.wrapping_add(0x44))?;
        c.eax = and(c, c.eax, 0xffff);
        c.eax = imul(c, c.eax, 0x888);
        c.eax = add(c, c.eax, c.esi);
        c.esi = c.eax;
        c.ecx = zero(c);
        let team = word(m, c.esi.wrapping_add(0x30))?;
        set_word(&mut c.ecx, team);
    }
    let kind = m.u8(c.edx.wrapping_add(0x10a))? >> 2;
    set_low(&mut c.edx, kind);
    test8(c, u32::from(kind & 1));
    if kind & 1 == 0 {
        c.esi = pop(c, m)?;
        return died_exit(c, m, 3);
    }
    c.eax = zero(c);
    let prop = word(m, c.ebx.wrapping_add(0x54))?;
    set_word(&mut c.eax, prop);
    push(c, m, c.ecx)?;
    push(c, m, c.eax)?;
    let style = word(m, c.edi.wrapping_add(0x12e))?;
    set_word(&mut c.eax, style);
    push(c, m, c.ebp)?;
    m.call(c, DEATH_PROP, 0x28ff03)
}

fn mark_prop(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let noticed = m.u8(c.esi.wrapping_add(0xc))?;
    set_low(&mut c.eax, noticed);
    test8(c, noticed.into());
    if noticed != 0 {
        cmp(c, c.edi, u32::MAX);
        if c.edi != u32::MAX {
            c.eax = m.u32(ACTORS)?;
            c.ecx = m.u32(c.eax.wrapping_add(0x44))?;
            c.edi = and(c, c.edi, 0xffff);
            c.edi = imul(c, c.edi, 0x888);
            m.set_u8(c.edi.wrapping_add(c.ecx).wrapping_add(0xc), 1)?;
        }
    }
    leave_swarm(c, m)
}

fn leave_swarm(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ebx = m.u32(c.ebx.wrapping_add(8))?;
    cmp(c, c.ebx, u32::MAX);
    if c.ebx == u32::MAX {
        c.esi = pop(c, m)?;
        return died_exit(c, m, 3);
    }
    c.edx = m.u32(c.esp.wrapping_add(0x14))?;
    push(c, m, 1)?;
    push(c, m, 1)?;
    push(c, m, c.edx)?;
    push(c, m, c.ebx)?;
    m.call(c, REMOVE_CREATURE, 0x28ff89)
}

/// The jump cast `0x2900b0` makes: the flight time `edx` and whether it works.
fn cast_jump(c: &mut CpuAbi, m: &mut Guest, resume: u32) -> Step {
    push(c, m, c.eax)?;
    for _ in 0..3 {
        push(c, m, 0)?;
    }
    c.ecx = c.esp.wrapping_add(0x44);
    push(c, m, c.ecx)?;
    push(c, m, 1.0f32.to_bits())?;
    push(c, m, c.edx)?;
    // The first cast also loads `esi` before `eax`.
    if resume == 0x2900ee {
        c.esi = c.esp.wrapping_add(0x34);
    }
    c.eax = c.edi;
    c.ecx = c.esp.wrapping_add(0x40);
    m.call(c, CAST_JUMP, resume)
}

/// `0x2900b0`: a jump velocity into `ebx` for a flight of `[esp+4]` seconds,
/// or a longer one up to `[esp+8]`.
fn moving_jump(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x2900b0 => {
            c.esp = sub(c, c.esp, 0x1c);
            push(c, m, c.esi)?;
            c.esi = c.esp.wrapping_add(0x14);
            m.call(c, OBJECT_POSITION, 0x2900bd)
        }
        0x2900bd => {
            c.edx = m.u32(c.esp.wrapping_add(0x24))?;
            for _ in 0..4 {
                push(c, m, 0)?;
            }
            c.eax = c.esp.wrapping_add(0x14);
            cast_jump(c, m, 0x2900ee)
        }
        0x2900ee => {
            test8(c, c.eax);
            if c.eax as u8 != 0 {
                return jump_found(c, m);
            }
            let time = c.esp.wrapping_add(0x24);
            load(c, m, 0, time)?;
            let epsilon = m.u32(EPSILON)?;
            if !above(c, 0x2900f8, 0, epsilon)? {
                return jump_exit(c, m);
            }
            load(c, m, 1, c.esp.wrapping_add(0x28))?;
            if !above(c, 0x290107, 1, low(c, 0))? {
                return jump_exit(c, m);
            }
            x87(c, m, 0x29010c, &[0xd9, 0x44, 0x24, 0x24], Some(time))?;
            push(c, m, 0)?;
            x87(
                c,
                m,
                0x290112,
                &[0xd8, 0x05, 0x7c, 0xdc, 0x45, 0x00],
                Some(JUMP_HEIGHT),
            )?;
            for _ in 0..3 {
                push(c, m, 0)?;
            }
            c.eax = c.esp.wrapping_add(0x14);
            let longer = c.esp.wrapping_add(0x34);
            x87(c, m, 0x290122, &[0xd9, 0x5c, 0x24, 0x34], Some(longer))?;
            c.edx = m.u32(longer)?;
            cast_jump(c, m, 0x290147)
        }
        0x290147 => {
            test8(c, c.eax);
            if c.eax as u8 != 0 {
                jump_found(c, m)
            } else {
                jump_exit(c, m)
            }
        }
        _ => Err(invalid(pc)),
    }
}

fn jump_found(c: &mut CpuAbi, m: &mut Guest) -> Step {
    load(c, m, 0, c.esp.wrapping_add(4))?;
    for (from, to, pc) in [(8, 0, 0x290157), (0xc, 4, 0x290165), (0x10, 8, 0x290174)] {
        load(c, m, 1, c.esp.wrapping_add(from))?;
        sse(c, pc, SseOp::MulSs, 1, low(c, 0))?;
        store(c, m, c.ebx.wrapping_add(to), 1)?;
    }
    jump_exit(c, m)
}

fn jump_exit(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esi = pop(c, m)?;
    c.esp = add(c, c.esp, 0x1c);
    m.ret(c, 8)
}

/// `0x290190`: take creature `ecx`'s pending jump aim into `esi`.
fn aim_jump(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edx = m.u32(OBJECTS)?;
    c.edx = m.u32(c.edx.wrapping_add(0x44))?;
    c.ecx = triple(and(c, c.ecx, 0xffff));
    c.edx = m.u32(c.edx.wrapping_add(c.ecx * 4 + 8))?;
    c.ecx = m.u32(c.edx.wrapping_add(0x134))?;
    c.eax = zero(c);
    cmp(c, c.ecx, c.eax);
    if c.ecx == 0 {
        c.ecx = signed_word(m, c.edx.wrapping_add(0x13a))?;
        c.ecx = add(c, c.ecx, c.edx);
        cmp(c, c.ecx, c.eax);
        if c.ecx != 0 {
            let pending = m.u8(c.ecx.wrapping_add(0x57))?;
            sub_flags(c, pending.into(), 0, 8);
            if pending != 0 {
                push(c, m, c.edi)?;
                c.edx = c.ecx.wrapping_add(0x58);
                c.edi = m.u32(c.edx)?;
                m.set_u32(c.esi, c.edi)?;
                c.edi = m.u32(c.edx.wrapping_add(4))?;
                m.set_u32(c.esi.wrapping_add(4), c.edi)?;
                c.edx = m.u32(c.edx.wrapping_add(8))?;
                m.set_u32(c.esi.wrapping_add(8), c.edx)?;
                m.set_u8(c.ecx.wrapping_add(0x57), 0)?;
                set_low(&mut c.eax, 1);
                c.edi = pop(c, m)?;
            }
        }
    }
    m.ret(c, 0)
}

/// `0x2901e0`: accelerate every creature of swarm `eax`; `ecx` is the
/// acceleration.
fn accelerate(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x2901e0 => {
            c.eax = and(c, c.eax, 0xffff);
            c.eax = imul(c, c.eax, 0x34);
            push(c, m, c.esi)?;
            c.esi = c.ecx;
            c.ecx = m.u32(SWARMS)?;
            c.edx = m.u32(c.ecx.wrapping_add(0x44))?;
            c.ecx = m.u32(c.eax.wrapping_add(c.edx).wrapping_add(0x18))?;
            cmp(c, c.ecx, u32::MAX);
            if c.ecx == u32::MAX {
                c.esi = pop(c, m)?;
                return m.ret(c, 0);
            }
            push(c, m, c.edi)?;
            accelerate_creature(c, m)
        }
        0x290234 => {
            test(c, c.edi);
            if c.edi != 0 {
                c.ecx = m.u32(c.edi.wrapping_add(0xc))?;
                cmp(c, c.ecx, u32::MAX);
                if c.ecx != u32::MAX {
                    return accelerate_creature(c, m);
                }
            }
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            m.ret(c, 0)
        }
        _ => Err(invalid(pc)),
    }
}

fn accelerate_creature(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edx = m.u32(OBJECTS)?;
    c.edx = m.u32(c.edx.wrapping_add(0x44))?;
    c.eax = c.ecx;
    c.eax = triple(and(c, c.eax, 0xffff));
    c.eax = m.u32(c.edx.wrapping_add(c.eax * 4 + 8))?;
    c.edx = m.u32(c.eax.wrapping_add(0x134))?;
    test(c, c.edx);
    if c.edx == 0 {
        c.edi = signed_word(m, c.eax.wrapping_add(0x13a))?;
        c.edi = add(c, c.edi, c.eax);
    } else {
        c.edi = zero(c);
    }
    push(c, m, c.ecx)?;
    m.call(c, ACCELERATE, 0x290234)
}

/// XPP's USB device tree has its own roots and retained destinations.
pub(crate) mod usb_tree {
    use super::*;

    pub(crate) const FEATURE: &str = "host:usb-tree";
    pub(crate) const NAME: &str = "USB device tree";

    /// The USB devices' free list and the count of busy hubs.
    pub(super) const DEVICES: u32 = 0x484090;
    pub(super) const BUSY_HUBS: u32 = 0x484174;

    pub(super) const NOTIFY_ENDPOINT: u32 = 0x409862;
    pub(super) const PARENT_HUB: u32 = 0x40b0d2;
    pub(super) const UNLINK_CHILD: u32 = 0x40b40e;
    pub(super) const FREE_DEVICE: u32 = 0x40c263;
    const FREE_ADDRESS: u32 = 0x40c428;

    #[rustfmt::skip]
    pub(super) static SITES: &[Site] = &[
        site(FREE_DEVICE, 50, 0x2a17_3877_6d07_fa9b, free_device, &[], &[]),
        site(FREE_ADDRESS, 52, 0x4198_145b_dd61_9d6b, free_address, &[], &[]),
        site(0x40c45c, 7, 0x28b9_b3da_f8ea_f473, hub_busy, &[], &[]),
        site(0x40c463, 7, 0xfa58_0ce3_2bb8_f91b, hub_idle, &[], &[]),
        site(0x40c4e6, 118, 0x0224_7e60_449b_9550, remove_complete, &[0x40c50d, 0x40c51e, 0x40c528, 0x40c537, 0x40c53f, 0x40c550, 0x40c558], &[NOTIFY_ENDPOINT, PARENT_HUB, UNLINK_CHILD, FREE_ADDRESS, FREE_DEVICE]),
    ];

    pub(crate) fn entries() -> impl Iterator<Item = u32> {
        SITES.iter().map(|s| s.entry)
    }

    pub(crate) fn targets() -> impl Iterator<Item = u32> {
        SITES.iter().flat_map(|s| s.calls.iter().copied())
    }

    pub(crate) fn install<'a>(
        dispatch: &mut Dispatch,
        read: impl Fn(u32, usize) -> Option<&'a [u8]>,
        selected: impl Iterator<Item = u32>,
    ) -> Result<(), String> {
        install_sites(dispatch, read, selected, NAME, SITES).map_err(|e| e.to_string())
    }

    /// `0x40c263`: put device `[esp+4]` back on the tree `ecx`'s free list.
    fn free_device(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
        c.eax = m.u32(c.esp.wrapping_add(4))?;
        push(c, m, c.ebx)?;
        push(c, m, c.esi)?;
        c.esi = c.ecx;
        c.ecx = m.u32(c.esi.wrapping_add(0xe0))?;
        c.eax = sub(c, c.eax, c.ecx);
        // `sar eax, 5`; the shift of `edx` below replaces its flags.
        c.eax = (c.eax as i32 >> 5) as u32;
        c.edx = c.eax & 0xff;
        c.edx = shl(c, c.edx, 5);
        m.set_u8(c.edx.wrapping_add(c.ecx), 0xff)?;
        let next = m.u8(c.esi.wrapping_add(0x79))?;
        set_low(&mut c.ebx, next);
        c.ecx = m.u32(c.esi.wrapping_add(0xe0))?;
        m.set_u8(c.edx.wrapping_add(c.ecx).wrapping_add(1), next)?;
        m.set_u8(c.esi.wrapping_add(0x79), c.eax as u8)?;
        c.esi = pop(c, m)?;
        c.ebx = pop(c, m)?;
        m.ret(c, 4)
    }

    /// `0x40c428`: clear address `dl`'s bit in the map at `ecx+8`.
    fn free_address(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
        push(c, m, c.ebx)?;
        let bl = zero(c) as u8;
        set_low(&mut c.ebx, bl);
        let dl = (c.edx as u8).wrapping_sub(1);
        set_low(&mut c.edx, dl);
        sub_flags(c, dl.into(), 0x1f, 8);
        push(c, m, c.esi)?;
        if dl > 0x1f {
            // The word index is `(dl - 0x20) / 32 + 1`; `dl` keeps the rest.
            let words = (dl.wrapping_sub(0x20) >> 5) + 1;
            set_low(&mut c.ebx, words);
            c.eax = words.into();
            let mut dl = dl;
            while c.eax != 0 {
                dl = dl.wrapping_add(0xe0);
                c.eax -= 1;
            }
            set_low(&mut c.edx, dl);
        }
        c.eax = c.ebx & 0xff;
        c.esi = zero(c);
        c.eax = c.ecx.wrapping_add(c.eax.wrapping_mul(4)).wrapping_add(8);
        c.esi = inc(c, c.esi);
        set_low(&mut c.ecx, c.edx as u8);
        // A fault in AND leaves the shift's flags. NOT preserves them.
        let shift = c.ecx & 31;
        if shift != 0 {
            c.esi = shl(c, c.esi, shift);
            if shift == 1 {
                c.eflags_defined |= 0x800;
            }
        }
        c.esi = !c.esi;
        let v = m.u32(c.eax)? & c.esi;
        m.set_u32(c.eax, v)?;
        test(c, v);
        c.esi = pop(c, m)?;
        c.ebx = pop(c, m)?;
        m.ret(c, 0)
    }

    fn count_hub(c: &mut CpuAbi, m: &mut Guest, by: i32) -> Step {
        let busy = m.u32(BUSY_HUBS)?;
        m.set_u32(BUSY_HUBS, busy.wrapping_add_signed(by))?;
        keep_carry(c, |c| {
            if by > 0 {
                add_flags(c, busy, 1);
            } else {
                sub_flags(c, busy, 1, 32);
            }
        });
        m.ret(c, 0)
    }

    fn hub_busy(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
        count_hub(c, m, 1)
    }

    fn hub_idle(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
        count_hub(c, m, -1)
    }

    /// `0x40c4e6`: finish removing the USB device `ecx`.
    fn remove_complete(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
        match pc {
            0x40c4e6 => {
                push(c, m, c.ebx)?;
                push(c, m, c.esi)?;
                c.esi = c.ecx;
                let endpoint = m.u8(c.esi.wrapping_add(7))?;
                set_low(&mut c.eax, endpoint);
                sub_flags(c, endpoint.into(), 0xff, 8);
                push(c, m, c.edi)?;
                if endpoint != 0xff {
                    c.ecx = m.u32(c.esi.wrapping_add(0x10))?;
                    c.ecx = m.u32(c.ecx.wrapping_add(0x14))?;
                    c.eax = endpoint.into();
                    c.eax = m.u32(c.ecx.wrapping_add(c.eax.wrapping_mul(4)))?;
                    test(c, c.eax);
                    if c.eax != 0 {
                        push(c, m, 0)?;
                        let port = m.u32(c.esi.wrapping_add(0x14))?;
                        push(c, m, port)?;
                        push(c, m, c.eax)?;
                        return m.call(c, NOTIFY_ENDPOINT, 0x40c50d);
                    }
                }
                detach_device(c, m)
            }
            0x40c50d => detach_device(c, m),
            0x40c51e => {
                c.edi = c.eax;
                push(c, m, c.esi)?;
                c.ecx = c.edi;
                m.call(c, UNLINK_CHILD, 0x40c528)
            }
            0x40c528 => {
                test8(c, c.eax);
                if c.eax as u8 != 0 {
                    return free_removed(c, m);
                }
                let address = m.u8(c.edi.wrapping_add(5))?;
                set_low(&mut c.edx, address);
                c.ecx = m.u32(c.edi.wrapping_add(0xc))?;
                m.call(c, FREE_ADDRESS, 0x40c537)
            }
            0x40c537 => {
                push(c, m, c.edi)?;
                c.ecx = c.ebx;
                m.call(c, FREE_DEVICE, 0x40c53f)
            }
            0x40c53f | 0x40c550 => free_removed(c, m),
            0x40c558 => {
                c.edi = pop(c, m)?;
                c.esi = pop(c, m)?;
                c.ebx = pop(c, m)?;
                m.ret(c, 0)
            }
            _ => Err(invalid(pc)),
        }
    }

    fn detach_device(c: &mut CpuAbi, m: &mut Guest) -> Step {
        let kind = m.u8(c.esi)?;
        sub_flags(c, kind.into(), 5, 8);
        c.ebx = DEVICES;
        if kind == 5 {
            c.ecx = c.esi;
            return m.call(c, PARENT_HUB, 0x40c51e);
        }
        let address = m.u8(c.esi.wrapping_add(5))?;
        set_low(&mut c.edx, address);
        test8(c, address.into());
        if address != 0 {
            c.ecx = m.u32(c.esi.wrapping_add(0xc))?;
            return m.call(c, FREE_ADDRESS, 0x40c550);
        }
        free_removed(c, m)
    }

    fn free_removed(c: &mut CpuAbi, m: &mut Guest) -> Step {
        push(c, m, c.esi)?;
        c.ecx = c.ebx;
        m.call(c, FREE_DEVICE, 0x40c558)
    }
}
#[cfg(test)]
mod tests;
