//! The observer (camera): its initializers and record clears, the camera
//! command's validators, and the small queries around them. Each method
//! keeps retail's registers, flags, XMM and stack residue, and its callees
//! stay real calls. See docs/recompiler/emit/lift-pruning.md.

use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, logic_flags, sub_flags};
use ir::SseOp;
use runtime::events::ShimEvent;
use runtime::{CpuAbi, Dispatch, Event, ExecCtx, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

use crate::callback_abi::{fnv64, pop, push};

pub(crate) const FEATURE: &str = "host:observer_query";
pub(crate) const NAME: &str = "Observer";

/// Four observers, `0x358` bytes each.
const OBSERVERS: u32 = 0x4e_9bd4;
const OBSERVERS_END: u32 = 0x4e_a934;
const RESULTS: u32 = 0x4e_9c8c;
const STRIDE: u32 = 0x358;
/// Set by every initializer.
const INITIALIZED: u32 = 0x4e_a934;
const RESTORE_A: u32 = 0x4e_a935;
const RESTORE_B: u32 = 0x4e_a936;
/// The players' handles start at `+0xc`.
const PLAYERS: u32 = 0x4e_8c20;
const STRUCTURE: u32 = 0x46_86c4;
const SAVED: u32 = 0x51_0c70;
const ORIGIN: u32 = 0x46_8788;
const ZERO_VECTOR: u32 = 0x46_87a4;
const FORWARD: u32 = 0x46_87a8;
const UP: u32 = 0x46_87b0;
const ONE: u32 = 0x54_e854;

const CHECKSUM: u32 = 0x16_3ba0;
const BSP_LOCATION: u32 = 0x11_bed0;
const RESULT_PARAMETERS: u32 = 0x17_1d90;
const COLLIDE: u32 = 0x16_97c0;
const VALID_AXES: u32 = 0xa_74c0;
const VALID_VECTOR: u32 = 0xa_7570;
const ROTATIONAL_DISPLACEMENT: u32 = 0x17_0c00;
const PASSES: [u32; 4] = [0x16_ff10, 0x17_01f0, 0x17_03f0, 0x17_0630];
const RESULT_CLEAR: u32 = 0x16_f3c0;
const COMMAND_CLEAR: u32 = 0x16_f460;
const CLEAR: u32 = 0x16_f4b0;
const DISPLACEMENT: u32 = 0x17_0bb0;
const VALID_POINT: u32 = 0x17_2350;
const VALID_FIELD_OF_VIEW: u32 = 0x17_23e0;
const VALID_FOCUS_DISTANCE: u32 = 0x17_2420;
const VALID_TIMER: u32 = 0x17_2460;
const VALID_COMMAND: u32 = 0x17_24a0;

/// Why a method stopped short.
enum Trap {
    Memory(GuestFault),
    /// The SIMD exception the instruction at this address raises.
    Simd(u32),
}

impl From<GuestFault> for Trap {
    fn from(fault: GuestFault) -> Self {
        Self::Memory(fault)
    }
}

type Step = Result<TransferAbi, Trap>;
/// Runs from the entry or from one of the method's resumes.
type Run = fn(u32, &mut CpuAbi, &mut Guest) -> Step;

struct Method {
    entry: u32,
    /// The retail body this replaces: its length and FNV-1a.
    len: usize,
    hash: u64,
    resumes: &'static [u32],
    run: Run,
}

const fn method(entry: u32, len: usize, hash: u64, resumes: &'static [u32], run: Run) -> Method {
    Method {
        entry,
        len,
        hash,
        resumes,
        run,
    }
}

// Flags.

fn cmp(cpu: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(cpu, a, b, 32);
}

fn add(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(cpu, a, b);
    a.wrapping_add(b)
}

/// TEST, AND, OR and XOR by their result.
fn logic(cpu: &mut CpuAbi, value: u32) -> u32 {
    logic_flags(cpu, value);
    value
}

fn test8(cpu: &mut CpuAbi, value: u8) -> bool {
    logic_flags(cpu, value as i8 as u32);
    value != 0
}

/// DEC leaves CF's value and validity alone.
fn dec(cpu: &mut CpuAbi, value: u32) -> u32 {
    let (carry, defined) = (cpu.eflags & 1, cpu.eflags_defined & 1);
    cmp(cpu, value, 1);
    cpu.eflags = cpu.eflags & !1 | carry;
    cpu.eflags_defined = cpu.eflags_defined & !1 | defined;
    value.wrapping_sub(1)
}

/// `imul r, index, 0x358`: CF and OF say whether the signed product was cut;
/// the other status flags are undefined, and zero.
fn observer_offset(cpu: &mut CpuAbi, index: u32) -> u32 {
    const STATUS: u32 = 0x8d5;
    const CUT: u32 = 0x801;
    let cut = (index as i32).checked_mul(STRIDE as i32).is_none();
    cpu.eflags = cpu.eflags & !STATUS | if cut { CUT } else { 0 };
    cpu.eflags_defined = cpu.eflags_defined & !STATUS | CUT;
    index.wrapping_mul(STRIDE)
}

fn set_al(cpu: &mut CpuAbi, value: u8) {
    cpu.eax = cpu.eax & !0xff | u32::from(value);
}

fn clear_al(cpu: &mut CpuAbi) {
    logic(cpu, 0);
    set_al(cpu, 0);
}

fn test_al(cpu: &mut CpuAbi) -> bool {
    let al = cpu.eax as u8;
    test8(cpu, al)
}

// SSE.

fn low(cpu: &CpuAbi, register: usize) -> u32 {
    cpu.xmm[register]
        .first_chunk()
        .map_or(0, |b| u32::from_le_bytes(*b))
}

/// MOVSS from memory, clearing the upper lanes.
fn load(cpu: &mut CpuAbi, m: &Guest, register: usize, at: u32) -> Result<(), GuestFault> {
    cpu.xmm[register] = u128::from(m.u32(at)?).to_le_bytes();
    Ok(())
}

/// MOVSS to memory.
fn store(cpu: &CpuAbi, m: &mut Guest, register: usize, at: u32) -> Result<(), GuestFault> {
    m.set_u32(at, low(cpu, register))
}

/// MOVAPS between registers.
fn copy_xmm(cpu: &mut CpuAbi, to: usize, from: usize) {
    cpu.xmm[to] = cpu.xmm[from];
}

/// The scalar instruction at `pc`, with the reference MXCSR and #XM.
fn sse(cpu: &mut CpuAbi, pc: u32, op: SseOp, register: usize, source: u32) -> Result<(), Trap> {
    let args = [u128::from_le_bytes(cpu.xmm[register]), source.into()];
    let result = ir::interp::sse_op(&mut cpu.mxcsr, op, &args).map_err(|_| Trap::Simd(pc))?;
    cpu.xmm[register] = result.to_le_bytes();
    Ok(())
}

/// COMISS: the flags, and IE or DE in MXCSR. Answers `above` (JA); JB is CF.
fn comiss(cpu: &mut CpuAbi, a: u32, b: u32) -> bool {
    const STATUS: u32 = 0x8d5;
    let magnitude = |v: u32| v & 0x7fff_ffff;
    let subnormal = |v: u32| (1..0x80_0000).contains(&magnitude(v));
    let daz = cpu.mxcsr & 0x40 != 0;
    if magnitude(a) > 0x7f80_0000 || magnitude(b) > 0x7f80_0000 {
        cpu.mxcsr |= 1;
    } else if !daz && (subnormal(a) || subnormal(b)) {
        cpu.mxcsr |= 2;
    }
    let value = |v: u32| f32::from_bits(if daz && subnormal(v) { 0 } else { v });
    let flags = match value(a).partial_cmp(&value(b)) {
        None => 0x45,
        Some(std::cmp::Ordering::Greater) => 0,
        Some(std::cmp::Ordering::Less) => 1,
        Some(std::cmp::Ordering::Equal) => 0x40,
    };
    cpu.eflags = cpu.eflags & !STATUS | flags;
    cpu.eflags_defined |= STATUS;
    flags == 0
}

// Memory.

/// REP STOSD, honouring DF.
fn stos(cpu: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    let step = if cpu.eflags & 0x400 == 0 {
        4
    } else {
        4u32.wrapping_neg()
    };
    while cpu.ecx != 0 {
        m.set_u32(cpu.edi, cpu.eax)?;
        cpu.edi = cpu.edi.wrapping_add(step);
        cpu.ecx -= 1;
    }
    Ok(())
}

/// Three MOV pairs; answers the last word, which its register keeps.
fn vector(m: &mut Guest, from: u32, to: u32) -> Result<u32, GuestFault> {
    let mut last = 0;
    for at in [0, 4, 8] {
        last = m.u32(from.wrapping_add(at))?;
        m.set_u32(to.wrapping_add(at), last)?;
    }
    Ok(last)
}

fn ret(cpu: &mut CpuAbi, m: &mut Guest, pop: u32) -> Step {
    Ok(m.ret(cpu, pop)?)
}

fn call(cpu: &mut CpuAbi, m: &mut Guest, target: u32, resume: u32) -> Step {
    Ok(m.call(cpu, target, resume)?)
}

// Initializers and clears.

/// The observer's result for local user ECX, or null.
fn result_get(_: u32, cpu: &mut CpuAbi, m: &mut Guest) -> Step {
    cpu.eax = logic(cpu, 0);
    cmp(cpu, cpu.ecx, u32::MAX);
    if cpu.ecx != u32::MAX {
        let structure = m.u16(STRUCTURE)?;
        sub_flags(cpu, structure.into(), 0xffff, 16);
        if structure != 0xffff {
            cpu.ecx = observer_offset(cpu, cpu.ecx);
            cpu.ecx = add(cpu, cpu.ecx, RESULTS);
            cpu.eax = cpu.ecx;
        }
    }
    ret(cpu, m, 0)
}

/// Takes `0x14` bytes of game state and checksums their size.
fn initialize(pc: u32, cpu: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x16_efb0 {
        push(cpu, m, cpu.ecx)?;
        cpu.eax = m.u32(0x4e_6084)?;
        cpu.ecx = m.u32(0x4e_6080)?;
        push(cpu, m, cpu.esi)?;
        cpu.esi = cpu.eax.wrapping_add(cpu.ecx);
        cpu.eax = add(cpu, cpu.eax, 0x14);
        push(cpu, m, cpu.edi)?;
        m.set_u32(0x4e_6084, cpu.eax)?;
        push(cpu, m, 0x4e_608c)?;
        cpu.edi = 4;
        cpu.eax = cpu.esp.wrapping_add(0xc);
        m.set_u32(cpu.eax, 0x14)?;
        return call(cpu, m, CHECKSUM, 0x16_efe4);
    }
    cpu.edi = pop(cpu, m)?;
    m.set_u32(SAVED, cpu.esi)?;
    cpu.esi = pop(cpu, m)?;
    cpu.ecx = pop(cpu, m)?;
    ret(cpu, m, 0)
}

/// Saves the structure index and each player's BSP location.
fn initialize_before_save(pc: u32, cpu: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x16_eff0 {
        cpu.eax = m.u32(cpu.esp.wrapping_add(4))? >> 4;
        let al = !(cpu.eax as u8);
        set_al(cpu, al);
        cpu.esp = cpu.esp.wrapping_sub(8);
        if !test8(cpu, al & 1) {
            cpu.esp = add(cpu, cpu.esp, 8);
            return ret(cpu, m, 4);
        }
        cpu.ecx = m.u16(STRUCTURE)? as i16 as u32;
        cpu.edx = m.u32(PLAYERS)?;
        push(cpu, m, cpu.ebx)?;
        cpu.ebx = m.u32(SAVED)?;
        push(cpu, m, cpu.ebp)?;
        push(cpu, m, cpu.esi)?;
        cpu.edx = cpu.edx.wrapping_add(0xc);
        m.set_u32(cpu.ebx, cpu.ecx)?;
        push(cpu, m, cpu.edi)?;
        cpu.ebx = cpu.ebx.wrapping_add(4);
        cpu.edi = RESULTS;
        m.set_u32(cpu.esp.wrapping_add(0x1c), cpu.edx)?;
        cpu.ebp = logic(cpu, 0);
    } else {
        cpu.ecx = m.u16(cpu.esp.wrapping_add(0x14))? as i16 as u32;
        m.set_u32(cpu.ebx, cpu.ecx)?;
        if !next_player(cpu, m)? {
            return saved_locations(cpu, m);
        }
    }
    loop {
        cmp(cpu, cpu.ebp, STRIDE.wrapping_neg());
        m.set_u32(cpu.ebx, u32::MAX)?;
        if cpu.ebp != STRIDE.wrapping_neg() {
            cpu.eax = m.u32(cpu.esp.wrapping_add(0x1c))?;
            let player = m.u32(cpu.eax)?;
            let present = player != u32::MAX;
            set_al(cpu, present.into());
            if test8(cpu, present.into()) {
                cpu.edx = cpu.edi;
                cpu.esi = cpu.esp.wrapping_add(0x10);
                return call(cpu, m, BSP_LOCATION, 0x16_f057);
            }
        }
        if !next_player(cpu, m)? {
            return saved_locations(cpu, m);
        }
    }
}

fn next_player(cpu: &mut CpuAbi, m: &mut Guest) -> Result<bool, GuestFault> {
    let slot = cpu.esp.wrapping_add(0x1c);
    cpu.edx = m.u32(slot)?.wrapping_add(4);
    cpu.edi = cpu.edi.wrapping_add(STRIDE);
    cpu.ebp = cpu.ebp.wrapping_add(STRIDE);
    cpu.ebx = cpu.ebx.wrapping_add(4);
    let end = RESULTS + 4 * STRIDE;
    cmp(cpu, cpu.edi, end);
    m.set_u32(slot, cpu.edx)?;
    Ok((cpu.edi as i32) < end as i32)
}

fn saved_locations(cpu: &mut CpuAbi, m: &mut Guest) -> Step {
    cpu.edi = pop(cpu, m)?;
    cpu.esi = pop(cpu, m)?;
    cpu.ebp = pop(cpu, m)?;
    cpu.ebx = pop(cpu, m)?;
    cpu.esp = add(cpu, cpu.esp, 8);
    ret(cpu, m, 4)
}

/// Clears all four observers; answers whether to leave the loop.
fn cleared(cpu: &mut CpuAbi) -> bool {
    cpu.esi = cpu.esi.wrapping_add(STRIDE);
    cmp(cpu, cpu.esi, OBSERVERS_END);
    cpu.esi as i32 >= OBSERVERS_END as i32
}

fn initialize_for_saved_game(pc: u32, cpu: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x16_f090 {
        push(cpu, m, cpu.esi)?;
        m.set_u8(INITIALIZED, 1)?;
        cpu.esi = OBSERVERS;
    } else if cleared(cpu) {
        cpu.esi = pop(cpu, m)?;
        return ret(cpu, m, 4);
    }
    call(cpu, m, CLEAR, 0x16_f0a5)
}

fn initialize_after_load(_: u32, cpu: &mut CpuAbi, m: &mut Guest) -> Step {
    cpu.eax = m.u32(0x4e_6948)?;
    cpu.eax = m.u8(cpu.eax.wrapping_add(0xc))? as i8 as u32;
    cmp(cpu, cpu.eax, 2);
    let mut restore = (cpu.eax as i32) < 2;
    if !restore {
        cmp(cpu, cpu.eax, 5);
        restore = cpu.eax as i32 > 5;
    }
    if restore {
        m.set_u8(RESTORE_B, 1)?;
    }
    ret(cpu, m, 4)
}

fn initialize_for_new_map(pc: u32, cpu: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x16_f0e0 {
        push(cpu, m, cpu.esi)?;
        m.set_u8(INITIALIZED, 1)?;
        cpu.esi = OBSERVERS;
    } else if cleared(cpu) {
        cpu.eax = m.u32(SAVED)?;
        cpu.ecx = logic(cpu, u32::MAX);
        for at in [0, 4, 8, 12, 16] {
            m.set_u32(cpu.eax.wrapping_add(at), cpu.ecx)?;
        }
        cpu.esi = pop(cpu, m)?;
        return ret(cpu, m, 0);
    }
    call(cpu, m, CLEAR, 0x16_f0f5)
}

/// Refreshes each player's BSP location, then asks for a restore.
fn initialize_for_new_bsp(pc: u32, cpu: &mut CpuAbi, m: &mut Guest) -> Step {
    let mut more = true;
    if pc == 0x16_f120 {
        push(cpu, m, cpu.ebx)?;
        push(cpu, m, cpu.esi)?;
        push(cpu, m, cpu.edi)?;
        cpu.edi = m.u32(PLAYERS)?;
        cpu.edi = cpu.edi.wrapping_add(0xc);
        cpu.esi = RESULTS + 0xc;
        cpu.ebx = logic(cpu, 0);
    } else {
        more = next_location(cpu);
    }
    while more {
        cmp(cpu, cpu.ebx, STRIDE.wrapping_neg());
        if cpu.ebx != STRIDE.wrapping_neg() {
            let player = m.u32(cpu.edi)?;
            let present = player != u32::MAX;
            set_al(cpu, present.into());
            if test8(cpu, present.into()) {
                cpu.edx = cpu.esi.wrapping_sub(0xc);
                return call(cpu, m, BSP_LOCATION, 0x16_f14d);
            }
        }
        more = next_location(cpu);
    }
    cpu.eax = m.u32(0x51_0c50)?;
    logic(cpu, cpu.eax);
    cpu.edi = pop(cpu, m)?;
    cpu.esi = pop(cpu, m)?;
    cpu.ebx = pop(cpu, m)?;
    if cpu.eax != 0 {
        let flag = m.u8(cpu.eax.wrapping_add(5))?;
        cpu.ecx = cpu.ecx & !0xff | u32::from(flag);
        if test8(cpu, flag) {
            return ret(cpu, m, 0);
        }
    }
    cpu.eax = m.u32(0x51_0c54)?;
    cpu.ecx = m.u32(cpu.eax.wrapping_add(8))?;
    logic(cpu, cpu.ecx);
    if cpu.ecx as i32 > 0 {
        m.set_u8(RESTORE_A, 1)?;
    }
    ret(cpu, m, 0)
}

fn next_location(cpu: &mut CpuAbi) -> bool {
    cpu.esi = cpu.esi.wrapping_add(STRIDE);
    cpu.ebx = cpu.ebx.wrapping_add(STRIDE);
    cpu.edi = cpu.edi.wrapping_add(4);
    let end = RESULTS + 0xc + 4 * STRIDE;
    cmp(cpu, cpu.esi, end);
    (cpu.esi as i32) < end as i32
}

/// Writes the default result at EAX.
fn result_clear(_: u32, cpu: &mut CpuAbi, m: &mut Guest) -> Step {
    cpu.ecx = m.u32(ORIGIN)?;
    push(cpu, m, cpu.esi)?;
    cpu.edx = cpu.eax;
    cpu.ecx = vector(m, cpu.ecx, cpu.edx)?;
    let structure = m.u16(STRUCTURE)?;
    m.set_u16(cpu.eax.wrapping_add(0x12), structure)?;
    cpu.ecx = logic(cpu, u32::MAX);
    m.set_u32(cpu.eax.wrapping_add(0xc), cpu.ecx)?;
    m.set_u16(cpu.eax.wrapping_add(0x10), cpu.ecx as u16)?;
    load(cpu, m, 0, ONE)?;
    for (global, offset) in [(ZERO_VECTOR, 0x14), (FORWARD, 0x20), (UP, 0x2c)] {
        let from = m.u32(global)?;
        cpu.ecx = cpu.eax.wrapping_add(offset);
        cpu.edx = vector(m, from, cpu.ecx)?;
    }
    store(cpu, m, 0, cpu.eax.wrapping_add(0x38))?;
    cpu.xmm[0] = [0; 16];
    store(cpu, m, 0, cpu.eax.wrapping_add(0x40))?;
    store(cpu, m, 0, cpu.eax.wrapping_add(0x44))?;
    cpu.esi = pop(cpu, m)?;
    ret(cpu, m, 0)
}

/// Writes the default camera command at EDX.
fn command_clear(_: u32, cpu: &mut CpuAbi, m: &mut Guest) -> Step {
    push(cpu, m, cpu.esi)?;
    load(cpu, m, 0, ONE)?;
    cpu.eax = logic(cpu, 0);
    push(cpu, m, cpu.edi)?;
    cpu.ecx = 0x2b;
    cpu.edi = cpu.edx;
    stos(cpu, m)?;
    for (global, offset) in [(FORWARD, 0x2c), (UP, 0x38)] {
        let from = m.u32(global)?;
        cpu.eax = cpu.edx.wrapping_add(offset);
        cpu.ecx = vector(m, from, cpu.eax)?;
    }
    cpu.edi = pop(cpu, m)?;
    store(cpu, m, 0, cpu.edx.wrapping_add(0x28))?;
    cpu.esi = pop(cpu, m)?;
    ret(cpu, m, 0)
}

/// Resets the observer at ESI.
fn observer_clear(pc: u32, cpu: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x16_f4b0 {
        load(cpu, m, 1, ONE)?;
        push(cpu, m, cpu.ebx)?;
        cpu.ebx = m.u32(FORWARD)?;
        cpu.eax = cpu.esi.wrapping_add(0x134);
        vector(m, cpu.ebx, cpu.eax)?;
        push(cpu, m, cpu.ebp)?;
        cpu.ebp = m.u32(UP)?;
        cpu.edx = cpu.esi.wrapping_add(0x140);
        vector(m, cpu.ebp, cpu.edx)?;
        cpu.ecx = m.u32(cpu.ebp.wrapping_add(4))?;
        push(cpu, m, cpu.edi)?;
        cpu.eax = cpu.esi.wrapping_add(0xb8);
        store(cpu, m, 1, cpu.esi.wrapping_add(0x130))?;
        return call(cpu, m, RESULT_CLEAR, 0x16_f50a);
    }
    cpu.eax = logic(cpu, 0);
    cpu.edx = cpu.esi.wrapping_add(8);
    cpu.ecx = 0x2b;
    cpu.edi = cpu.edx;
    stos(cpu, m)?;
    cpu.ecx = cpu.edx.wrapping_add(0x2c);
    vector(m, cpu.ebx, cpu.ecx)?;
    cpu.ecx = cpu.edx.wrapping_add(0x38);
    cpu.eax = vector(m, cpu.ebp, cpu.ecx)?;
    store(cpu, m, 1, cpu.edx.wrapping_add(0x28))?;
    cpu.edi = pop(cpu, m)?;
    clear_al(cpu);
    cpu.ebp = pop(cpu, m)?;
    m.set_u32(cpu.esi.wrapping_add(0x354), 0x7261_6421)?;
    m.set_u32(cpu.esi, 0x7261_6421)?;
    m.set_u8(cpu.esi.wrapping_add(0xb4), 1)?;
    m.set_u8(cpu.esi.wrapping_add(0xb5), cpu.eax as u8)?;
    m.set_u8(cpu.esi.wrapping_add(0xb6), cpu.eax as u8)?;
    cpu.ebx = pop(cpu, m)?;
    ret(cpu, m, 0)
}

// Validators. Each spills its float through PUSH ECX's slot, so the closing
// POP leaves the float's bits in ECX.

/// The exponent test: AND then CMP against all ones.
fn finite(cpu: &mut CpuAbi, bits: u32) -> (u32, bool) {
    let exponent = logic(cpu, bits & 0x7f80_0000);
    cmp(cpu, exponent, 0x7f80_0000);
    (exponent, exponent != 0x7f80_0000)
}

fn verdict(cpu: &mut CpuAbi, m: &mut Guest, valid: bool) -> Step {
    if valid {
        set_al(cpu, 1);
    } else {
        clear_al(cpu);
    }
    cpu.ecx = pop(cpu, m)?;
    ret(cpu, m, 0)
}

/// AL: the point at EAX is finite and inside the world's bounds.
fn valid_point(_: u32, cpu: &mut CpuAbi, m: &mut Guest) -> Step {
    push(cpu, m, cpu.ecx)?;
    let point = cpu.eax;
    let mut valid = true;
    for axis in 0..3 {
        load(cpu, m, 0, point.wrapping_add(4 * axis))?;
        store(cpu, m, 0, cpu.esp)?;
        let (exponent, is_finite) = finite(cpu, m.u32(cpu.esp)?);
        match axis {
            0 => cpu.ecx = exponent,
            1 => cpu.edx = exponent,
            _ => cpu.eax = exponent,
        }
        valid = is_finite;
        if valid {
            if axis == 0 {
                load(cpu, m, 2, 0x44_49a4)?;
            }
            comiss(cpu, low(cpu, 0), low(cpu, 2));
            valid = cpu.eflags & 1 == 0;
        }
        if valid {
            if axis == 0 {
                load(cpu, m, 1, 0x44_49a8)?;
            }
            comiss(cpu, low(cpu, 1), low(cpu, 0));
            valid = cpu.eflags & 1 == 0;
        }
        if !valid {
            break;
        }
    }
    verdict(cpu, m, valid)
}

/// AL: XMM0 is finite and in `[minimum, maximum]`.
fn valid_scalar(cpu: &mut CpuAbi, m: &mut Guest, minimum: u32, maximum: u32) -> Step {
    push(cpu, m, cpu.ecx)?;
    store(cpu, m, 0, cpu.esp)?;
    let (exponent, mut valid) = finite(cpu, m.u32(cpu.esp)?);
    cpu.eax = exponent;
    if valid {
        let minimum = m.u32(minimum)?;
        comiss(cpu, low(cpu, 0), minimum);
        valid = cpu.eflags & 1 == 0;
    }
    if valid {
        load(cpu, m, 1, maximum)?;
        comiss(cpu, low(cpu, 1), low(cpu, 0));
        valid = cpu.eflags & 1 == 0;
    }
    verdict(cpu, m, valid)
}

fn valid_field_of_view(_: u32, cpu: &mut CpuAbi, m: &mut Guest) -> Step {
    valid_scalar(cpu, m, 0x54_e858, 0x54_e85c)
}

fn valid_focus_distance(_: u32, cpu: &mut CpuAbi, m: &mut Guest) -> Step {
    valid_scalar(cpu, m, 0x45_dbd8, 0x54_e860)
}

fn valid_timer(_: u32, cpu: &mut CpuAbi, m: &mut Guest) -> Step {
    valid_scalar(cpu, m, 0x45_dbd8, 0x44_49b4)
}

/// AL: the camera command at EBX carries nothing, or only valid fields.
fn valid_command(pc: u32, cpu: &mut CpuAbi, m: &mut Guest) -> Step {
    let command = cpu.ebx;
    if pc == VALID_COMMAND {
        logic(cpu, command);
        if command == 0 {
            clear_al(cpu);
            return ret(cpu, m, 0);
        }
        let flags = m.u8(command)?;
        if !test8(cpu, flags & 1) {
            set_al(cpu, 1);
            return ret(cpu, m, 0);
        }
        push(cpu, m, cpu.esi)?;
        push(cpu, m, cpu.edi)?;
        cpu.edi = command.wrapping_add(0x38);
        cpu.esi = command.wrapping_add(0x2c);
        return call(cpu, m, VALID_AXES, 0x17_24b6);
    }
    let valid = test_al(cpu);
    if pc == 0x17_24b6 {
        cpu.edi = pop(cpu, m)?;
        cpu.esi = pop(cpu, m)?;
    }
    if !valid {
        clear_al(cpu);
        return ret(cpu, m, 0);
    }
    match pc {
        0x17_24b6 => {
            cpu.eax = command.wrapping_add(4);
            call(cpu, m, VALID_POINT, 0x17_24c4)
        }
        0x17_24c4 => {
            cpu.eax = command.wrapping_add(0x10);
            call(cpu, m, VALID_POINT, 0x17_24d0)
        }
        0x17_24d0 => {
            cpu.eax = command.wrapping_add(0x44);
            call(cpu, m, VALID_VECTOR, 0x17_24dc)
        }
        0x17_24dc => {
            load(cpu, m, 0, command.wrapping_add(0x24))?;
            call(cpu, m, VALID_FOCUS_DISTANCE, 0x17_24ea)
        }
        0x17_24ea => {
            load(cpu, m, 0, command.wrapping_add(0x28))?;
            call(cpu, m, VALID_FIELD_OF_VIEW, 0x17_24f8)
        }
        0x17_24f8 => {
            load(cpu, m, 0, command.wrapping_add(0x88))?;
            call(cpu, m, VALID_TIMER, 0x17_2509)
        }
        _ => {
            set_al(cpu, 1);
            ret(cpu, m, 0)
        }
    }
}

/// Repairs the camera command at EAX; one still invalid is cleared.
fn validate_command(pc: u32, cpu: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x17_2520 => {
            push(cpu, m, cpu.ebx)?;
            cpu.ebx = cpu.eax;
            call(cpu, m, VALID_COMMAND, 0x17_2528)
        }
        0x17_2528 => {
            if test_al(cpu) {
                cpu.ebx = pop(cpu, m)?;
                return ret(cpu, m, 0);
            }
            push(cpu, m, cpu.esi)?;
            push(cpu, m, cpu.edi)?;
            cpu.edi = cpu.ebx.wrapping_add(0x38);
            cpu.esi = cpu.ebx.wrapping_add(0x2c);
            call(cpu, m, VALID_AXES, 0x17_253d)
        }
        0x17_253d => repair_fields(cpu, m),
        0x17_264d => repair_scalars(cpu, m),
        _ => {
            if test_al(cpu) {
                cpu.ebx = pop(cpu, m)?;
                return ret(cpu, m, 0);
            }
            cpu.edx = cpu.ebx;
            cpu.ebx = pop(cpu, m)?;
            Ok(TransferAbi::jump(COMMAND_CLEAR))
        }
    }
}

/// Default axes, then each of the six position words into the world.
fn repair_fields(cpu: &mut CpuAbi, m: &mut Guest) -> Step {
    if !test_al(cpu) {
        cpu.eax = m.u32(FORWARD)?;
        cpu.ecx = m.u32(cpu.eax)?;
        m.set_u32(cpu.esi, cpu.ecx)?;
        cpu.edx = m.u32(cpu.eax.wrapping_add(4))?;
        cpu.ecx = m.u32(UP)?;
        m.set_u32(cpu.esi.wrapping_add(4), cpu.edx)?;
        cpu.eax = m.u32(cpu.eax.wrapping_add(8))?;
        m.set_u32(cpu.esi.wrapping_add(8), cpu.eax)?;
        cpu.edx = m.u32(cpu.ecx)?;
        m.set_u32(cpu.edi, cpu.edx)?;
        cpu.eax = m.u32(cpu.ecx.wrapping_add(4))?;
        m.set_u32(cpu.edi.wrapping_add(4), cpu.eax)?;
        cpu.ecx = m.u32(cpu.ecx.wrapping_add(8))?;
        m.set_u32(cpu.edi.wrapping_add(8), cpu.ecx)?;
    }
    let command = cpu.ebx;
    load(cpu, m, 0, 0x44_49a4)?;
    let mut below = comiss(cpu, low(cpu, 0), m.u32(command.wrapping_add(4))?);
    load(cpu, m, 2, 0x44_49a8)?;
    for at in (0..5).map(|i| command.wrapping_add(4 + 4 * i)) {
        if below {
            copy_xmm(cpu, 1, 0);
        } else {
            load(cpu, m, 1, at)?;
            let above = comiss(cpu, low(cpu, 1), low(cpu, 2));
            copy_xmm(cpu, 1, 2);
            if !above {
                load(cpu, m, 1, at)?;
            }
        }
        below = comiss(cpu, low(cpu, 0), m.u32(at.wrapping_add(4))?);
        store(cpu, m, 1, at)?;
    }
    let last = command.wrapping_add(0x18);
    if !below {
        load(cpu, m, 0, last)?;
        let above = comiss(cpu, low(cpu, 0), low(cpu, 2));
        copy_xmm(cpu, 0, 2);
        if !above {
            load(cpu, m, 0, last)?;
        }
    }
    cpu.esi = command.wrapping_add(0x44);
    cpu.eax = cpu.esi;
    store(cpu, m, 0, last)?;
    call(cpu, m, VALID_VECTOR, 0x17_264d)
}

/// The default velocity, then the two scalars into their ranges.
fn repair_scalars(cpu: &mut CpuAbi, m: &mut Guest) -> Step {
    if !test_al(cpu) {
        cpu.edx = m.u32(ZERO_VECTOR)?;
        cpu.eax = m.u32(cpu.edx)?;
        m.set_u32(cpu.esi, cpu.eax)?;
        cpu.ecx = m.u32(cpu.edx.wrapping_add(4))?;
        m.set_u32(cpu.esi.wrapping_add(4), cpu.ecx)?;
        cpu.edx = m.u32(cpu.edx.wrapping_add(8))?;
        m.set_u32(cpu.esi.wrapping_add(8), cpu.edx)?;
    }
    let view = cpu.ebx.wrapping_add(0x28);
    load(cpu, m, 0, 0x54_e858)?;
    let below = comiss(cpu, low(cpu, 0), m.u32(view)?);
    cpu.edi = pop(cpu, m)?;
    cpu.esi = pop(cpu, m)?;
    if !below {
        clamp_above(cpu, m, view, 0x54_e85c)?;
    }
    store(cpu, m, 0, view)?;
    let focus = cpu.ebx.wrapping_add(0x24);
    cpu.xmm[0] = [0; 16];
    if !comiss(cpu, 0, m.u32(focus)?) {
        clamp_above(cpu, m, focus, 0x54_e860)?;
    }
    store(cpu, m, 0, focus)?;
    call(cpu, m, VALID_COMMAND, 0x17_26b9)
}

/// XMM0 = the smaller of `[at]` and `[maximum]`.
fn clamp_above(cpu: &mut CpuAbi, m: &Guest, at: u32, maximum: u32) -> Result<(), GuestFault> {
    load(cpu, m, 1, at)?;
    load(cpu, m, 0, maximum)?;
    if !comiss(cpu, low(cpu, 1), low(cpu, 0)) {
        copy_xmm(cpu, 0, 1);
    }
    Ok(())
}

// Queries.

/// AL: some local player's camera is within XMM0 of the point at EDI. With
/// EAX 1 the distance is scaled by the camera's field at `+0x50`.
fn user_close_to_point(_: u32, cpu: &mut CpuAbi, m: &mut Guest) -> Step {
    push(cpu, m, cpu.ebx)?;
    cpu.ebx = m.u32(PLAYERS)?;
    push(cpu, m, cpu.ebp)?;
    push(cpu, m, cpu.esi)?;
    copy_xmm(cpu, 3, 0);
    cpu.edx = logic(cpu, u32::MAX);
    sse(cpu, 0x17_275f, SseOp::MulSs, 3, low(cpu, 0))?;
    cpu.ecx = logic(cpu, 0);
    cpu.esi = cpu.ebx.wrapping_add(0xc);
    if first_player(cpu, m, |cpu| &mut cpu.esi)? {
        cpu.edx = cpu.ecx;
    }
    cmp(cpu, cpu.edx, u32::MAX);
    let mut close = false;
    if cpu.edx != u32::MAX {
        cpu.ebp = cpu.ebp & !0xffff | u32::from(m.u16(STRUCTURE)?);
        while !close {
            close = within(cpu, m)?;
            if close || !later_player(cpu, m)? {
                break;
            }
        }
    }
    cpu.esi = pop(cpu, m)?;
    cpu.ebp = pop(cpu, m)?;
    if close {
        set_al(cpu, 1);
    } else {
        clear_al(cpu);
    }
    cpu.ebx = pop(cpu, m)?;
    ret(cpu, m, 0)
}

/// Walks the handles from the address in one register, counting in ECX, to
/// the first present one.
fn first_player(
    cpu: &mut CpuAbi,
    m: &Guest,
    at: fn(&mut CpuAbi) -> &mut u32,
) -> Result<bool, GuestFault> {
    loop {
        let address = *at(cpu);
        let player = m.u32(address)?;
        cmp(cpu, player, u32::MAX);
        if player != u32::MAX {
            return Ok(true);
        }
        cpu.ecx = cpu.ecx.wrapping_add(1);
        *at(cpu) = address.wrapping_add(4);
        cmp(cpu, cpu.ecx, 4);
        if cpu.ecx as i32 >= 4 {
            return Ok(false);
        }
    }
}

fn later_player(cpu: &mut CpuAbi, m: &Guest) -> Result<bool, GuestFault> {
    cpu.esi = logic(cpu, u32::MAX);
    cmp(cpu, cpu.edx, u32::MAX);
    cpu.ecx = if cpu.edx == u32::MAX {
        logic(cpu, 0)
    } else {
        cpu.edx.wrapping_add(1)
    };
    cmp(cpu, cpu.ecx, 4);
    if (cpu.ecx as i32) < 4 {
        cpu.edx = cpu
            .ebx
            .wrapping_add(cpu.ecx.wrapping_mul(4))
            .wrapping_add(0xc);
        if first_player(cpu, m, |cpu| &mut cpu.edx)? {
            cpu.esi = cpu.ecx;
        }
    }
    cmp(cpu, cpu.esi, u32::MAX);
    cpu.edx = cpu.esi;
    Ok(cpu.edx != u32::MAX)
}

/// The squared distance from player EDX's camera, against XMM3.
fn within(cpu: &mut CpuAbi, m: &Guest) -> Result<bool, Trap> {
    cpu.ecx = logic(cpu, 0);
    cmp(cpu, cpu.edx, u32::MAX);
    if cpu.edx != u32::MAX {
        let structure = cpu.ebp as u16;
        sub_flags(cpu, structure.into(), 0xffff, 16);
        if structure != 0xffff {
            cpu.ecx = observer_offset(cpu, cpu.edx);
            cpu.ecx = add(cpu, cpu.ecx, RESULTS);
        }
    }
    cmp(cpu, cpu.eax, 1);
    let scaled = cpu.eax == 1;
    for (register, offset, pc) in [(2, 8, 0x17_27b3), (0, 0, 0x17_27bc), (1, 4, 0x17_27c5)] {
        load(cpu, m, register, cpu.ecx.wrapping_add(offset))?;
        let point = m.u32(cpu.edi.wrapping_add(offset))?;
        sse(cpu, pc, SseOp::SubSs, register, point)?;
    }
    copy_xmm(cpu, 4, 2);
    sse(cpu, 0x17_27cd, SseOp::MulSs, 4, low(cpu, 2))?;
    sse(cpu, 0x17_27d1, SseOp::MulSs, 0, low(cpu, 0))?;
    copy_xmm(cpu, 2, 1);
    sse(cpu, 0x17_27d8, SseOp::AddSs, 0, low(cpu, 4))?;
    sse(cpu, 0x17_27dc, SseOp::MulSs, 2, low(cpu, 1))?;
    sse(cpu, 0x17_27e0, SseOp::AddSs, 0, low(cpu, 2))?;
    if scaled {
        load(cpu, m, 1, cpu.ecx.wrapping_add(0x50))?;
        copy_xmm(cpu, 2, 1);
        sse(cpu, 0x17_27ee, SseOp::MulSs, 2, low(cpu, 1))?;
        sse(cpu, 0x17_27f2, SseOp::MulSs, 2, low(cpu, 0))?;
        copy_xmm(cpu, 0, 2);
    }
    Ok(comiss(cpu, low(cpu, 3), low(cpu, 0)))
}

/// XMM0 = one component of the segment from EAX to ESI.
fn delta(cpu: &mut CpuAbi, m: &Guest, offset: u32, pc: u32) -> Result<(), Trap> {
    load(cpu, m, 0, cpu.esi.wrapping_add(offset))?;
    let from = m.u32(cpu.eax.wrapping_add(offset))?;
    sse(cpu, pc, SseOp::SubSs, 0, from)
}

/// AL: the segment from EAX to ESI hits; its fraction goes to the argument.
fn collision_test(pc: u32, cpu: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x17_1d00 {
        cpu.esp = cpu.esp.wrapping_sub(0x68);
        push(cpu, m, cpu.ebx)?;
        cpu.ebx &= !0xff;
        logic(cpu, 0);
        let skip = cpu.edx as u8;
        test8(cpu, skip);
        m.set_u16(cpu.esp.wrapping_add(0x34), 0xffff)?;
        cpu.ecx = if skip == 0 { 0x80_8c0f } else { 0x80_8c0d };
        // The segment's vector, built between the pushes of the arguments.
        let vector = cpu.esp.wrapping_add(4);
        delta(cpu, m, 0, 0x17_1d1f)?;
        cpu.edx = cpu.esp.wrapping_add(0x10);
        push(cpu, m, cpu.edx)?;
        push(cpu, m, u32::MAX)?;
        store(cpu, m, 0, vector)?;
        delta(cpu, m, 4, 0x17_1d35)?;
        push(cpu, m, u32::MAX)?;
        cpu.edx = cpu.esp.wrapping_add(0x10);
        push(cpu, m, cpu.edx)?;
        store(cpu, m, 0, vector.wrapping_add(4))?;
        delta(cpu, m, 8, 0x17_1d4c)?;
        push(cpu, m, cpu.eax)?;
        push(cpu, m, cpu.ecx)?;
        store(cpu, m, 0, vector.wrapping_add(8))?;
        return call(cpu, m, COLLIDE, 0x17_1d5e);
    }
    if test_al(cpu) {
        cpu.eax = m.u32(cpu.esp.wrapping_add(0x70))?;
        load(cpu, m, 0, cpu.esp.wrapping_add(0x14))?;
        store(cpu, m, 0, cpu.eax)?;
        set_al(cpu, 1);
    } else {
        set_al(cpu, cpu.ebx as u8);
    }
    cpu.ebx = pop(cpu, m)?;
    cpu.esp = add(cpu, cpu.esp, 0x68);
    ret(cpu, m, 4)
}

/// The difference of the states at EDI and ESI, into EDX: ten floats, then
/// the rotation through its own method.
fn find_displacement(pc: u32, cpu: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == DISPLACEMENT {
        for value in [cpu.ebx, cpu.ebp, cpu.esi, cpu.edi] {
            push(cpu, m, value)?;
        }
        cpu.edi = cpu.eax;
        cpu.esi = cpu.ecx;
        cpu.ebx = cpu.edx;
        cpu.eax = 10;
        while cpu.eax != 0 {
            load(cpu, m, 0, cpu.edi)?;
            let from = m.u32(cpu.esi)?;
            sse(cpu, 0x17_0bc4, SseOp::SubSs, 0, from)?;
            store(cpu, m, 0, cpu.ebx)?;
            cpu.ebx = add(cpu, cpu.ebx, 4);
            cpu.esi = add(cpu, cpu.esi, 4);
            cpu.edi = add(cpu, cpu.edi, 4);
            cpu.eax = dec(cpu, cpu.eax);
        }
        cpu.ebp = 1;
    } else {
        cpu.esi = add(cpu, cpu.esi, 0x18);
        cpu.edi = add(cpu, cpu.edi, 0x18);
        cpu.ebx = add(cpu, cpu.ebx, 0xc);
        cpu.ebp = dec(cpu, cpu.ebp);
        if cpu.ebp == 0 {
            cpu.edi = pop(cpu, m)?;
            cpu.esi = pop(cpu, m)?;
            cpu.ebp = pop(cpu, m)?;
            cpu.ebx = pop(cpu, m)?;
            return ret(cpu, m, 0);
        }
    }
    push(cpu, m, cpu.ebx)?;
    cpu.eax = cpu.edi.wrapping_add(0xc);
    cpu.ecx = cpu.esi.wrapping_add(0xc);
    push(cpu, m, cpu.esi)?;
    cpu.edx = cpu.edi;
    call(cpu, m, ROTATIONAL_DISPLACEMENT, 0x17_0bef)
}

/// Builds the result at EBX from the point at EDX and vectors at ESI and the
/// argument.
fn result_from_point(pc: u32, cpu: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x17_26d0 => {
            push(cpu, m, cpu.ebp)?;
            cpu.ebp = m.u32(cpu.esp.wrapping_add(8))?;
            push(cpu, m, cpu.esi)?;
            cpu.esi = cpu.eax;
            cpu.eax = logic(cpu, 0);
            push(cpu, m, cpu.edi)?;
            load(cpu, m, 0, ONE)?;
            cpu.ecx = 0x15;
            cpu.edi = cpu.ebx;
            stos(cpu, m)?;
            cpu.eax = cpu.edx;
            cpu.ecx = cpu.ebx;
            cpu.edi = m.u32(cpu.eax)?;
            m.set_u32(cpu.ecx, cpu.edi)?;
            cpu.edi = m.u32(cpu.eax.wrapping_add(4))?;
            m.set_u32(cpu.ecx.wrapping_add(4), cpu.edi)?;
            cpu.eax = m.u32(cpu.eax.wrapping_add(8))?;
            m.set_u32(cpu.ecx.wrapping_add(8), cpu.eax)?;
            cpu.ecx = cpu.ebx.wrapping_add(0x20);
            vector(m, cpu.ebp, cpu.ecx)?;
            cpu.ecx = cpu.ebx.wrapping_add(0x2c);
            cpu.eax = m.u32(cpu.esi)?;
            m.set_u32(cpu.ecx, cpu.eax)?;
            cpu.eax = m.u32(cpu.esi.wrapping_add(4))?;
            m.set_u32(cpu.ecx.wrapping_add(4), cpu.eax)?;
            cpu.eax = m.u32(cpu.esi.wrapping_add(8))?;
            store(cpu, m, 0, cpu.ebx.wrapping_add(0x38))?;
            load(cpu, m, 0, 0x45_dfdc)?;
            cpu.esi = cpu.ebx.wrapping_add(0xc);
            m.set_u32(cpu.ecx.wrapping_add(8), cpu.eax)?;
            store(cpu, m, 0, cpu.ebx.wrapping_add(0x3c))?;
            call(cpu, m, BSP_LOCATION, 0x17_2741)
        }
        0x17_2741 => {
            cpu.esi = cpu.ebx;
            call(cpu, m, RESULT_PARAMETERS, 0x17_2748)
        }
        _ => {
            cpu.edi = pop(cpu, m)?;
            cpu.esi = pop(cpu, m)?;
            cpu.ebp = pop(cpu, m)?;
            ret(cpu, m, 4)
        }
    }
}

/// Advances observer EDI, then keeps its six timers from going negative.
fn pass_time(pc: u32, cpu: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x16_fe90 => {
            cpu.eax = observer_offset(cpu, cpu.edi);
            cpu.edx = m.u32(cpu.eax.wrapping_add(OBSERVERS + 4))?;
            cpu.ecx = cpu.eax.wrapping_add(OBSERVERS);
            let flags = m.u8(cpu.edx)?;
            let frozen = test8(cpu, flags & 0x20);
            push(cpu, m, cpu.esi)?;
            cpu.esi = cpu.ecx.wrapping_add(0x9c);
            if frozen {
                cpu.esi = pop(cpu, m)?;
                return ret(cpu, m, 0);
            }
            cpu.edx = cpu.ecx.wrapping_add(0x320);
            cpu.eax = cpu.ecx.wrapping_add(0xc);
            cpu.ecx = add(cpu, cpu.ecx, 0x10c);
            call(cpu, m, DISPLACEMENT, 0x16_fec4)
        }
        0x16_fec4 => {
            push(cpu, m, cpu.edi)?;
            call(cpu, m, PASSES[0], 0x16_feca)
        }
        0x16_feca => {
            cpu.eax = cpu.edi;
            call(cpu, m, PASSES[1], 0x16_fed1)
        }
        0x16_fed1 => {
            cpu.eax = cpu.edi;
            call(cpu, m, PASSES[2], 0x16_fed8)
        }
        0x16_fed8 => {
            cpu.eax = cpu.edi;
            call(cpu, m, PASSES[3], 0x16_fedf)
        }
        _ => {
            cpu.xmm[1] = [0; 16];
            cpu.eax = 6;
            while cpu.eax != 0 {
                load(cpu, m, 0, cpu.esi)?;
                let elapsed = m.u32(OBSERVERS - 4)?;
                sse(cpu, 0x16_fef4, SseOp::SubSs, 0, elapsed)?;
                if !comiss(cpu, low(cpu, 0), low(cpu, 1)) {
                    copy_xmm(cpu, 0, 1);
                }
                store(cpu, m, 0, cpu.esi)?;
                cpu.esi = add(cpu, cpu.esi, 4);
                cpu.eax = dec(cpu, cpu.eax);
            }
            cpu.esi = pop(cpu, m)?;
            ret(cpu, m, 0)
        }
    }
}

// In address order.
#[rustfmt::skip]
const METHODS: &[Method] = &[
    method(0x16_efb0, 62, 0x2e28_5781_4a2e_4aad, &[0x16_efe4], initialize),
    method(0x16_eff0, 154, 0xaecf_d006_e557_2f92, &[0x16_f057], initialize_before_save),
    method(0x16_f090, 39, 0x3708_5cef_3a7c_f4cf, &[0x16_f0a5], initialize_for_saved_game),
    method(0x16_f0c0, 29, 0x9b5b_ce0f_4d6c_8da4, &[], initialize_after_load),
    method(0x16_f0e0, 59, 0xc23b_0c4b_5246_e3cf, &[0x16_f0f5], initialize_for_new_map),
    method(0x16_f120, 107, 0x6dc8_cd48_37cd_8ef9, &[0x16_f14d], initialize_for_new_bsp),
    method(0x16_f3a0, 32, 0x6003_597e_64b4_9f5a, &[], result_get),
    method(RESULT_CLEAR, 149, 0xb98f_debe_790c_37c8, &[], result_clear),
    method(COMMAND_CLEAR, 79, 0x1abd_14de_adf6_8b9e, &[], command_clear),
    method(CLEAR, 189, 0xe2fc_b014_e210_8afe, &[0x16_f50a], observer_clear),
    method(0x16_fe90, 128, 0xac08_14b9_b807_bcc1, &[0x16_fec4, 0x16_feca, 0x16_fed1, 0x16_fed8, 0x16_fedf], pass_time),
    method(DISPLACEMENT, 80, 0x4faa_b52f_79a7_afd8, &[0x17_0bef], find_displacement),
    method(0x17_1d00, 130, 0xea7e_1694_3e23_74eb, &[0x17_1d5e], collision_test),
    method(VALID_POINT, 133, 0xb074_ee0e_8de5_a44d, &[], valid_point),
    method(VALID_FIELD_OF_VIEW, 51, 0x4580_b16e_bdf7_b346, &[], valid_field_of_view),
    method(VALID_FOCUS_DISTANCE, 51, 0xc263_5e6d_2d32_527a, &[], valid_focus_distance),
    method(VALID_TIMER, 51, 0x862c_fc15_d886_ddb3, &[], valid_timer),
    method(VALID_COMMAND, 115, 0x9106_33a9_7f55_d905, &[0x17_24b6, 0x17_24c4, 0x17_24d0, 0x17_24dc, 0x17_24ea, 0x17_24f8, 0x17_2509], valid_command),
    method(0x17_2520, 423, 0x57eb_f67c_94b5_9fce, &[0x17_2528, 0x17_253d, 0x17_264d, 0x17_26b9], validate_command),
    method(0x17_26d0, 126, 0xd0f7_1aed_bc6c_5b06, &[0x17_2741, 0x17_2748], result_from_point),
    method(0x17_2750, 239, 0x92dc_4887_ab26_d841, &[], user_close_to_point),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    METHODS.iter().map(|method| method.entry)
}

/// The callees the lift must keep.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    [
        CHECKSUM,
        BSP_LOCATION,
        RESULT_PARAMETERS,
        COLLIDE,
        VALID_AXES,
        VALID_VECTOR,
        ROTATIONAL_DISPLACEMENT,
        RESULT_CLEAR,
        COMMAND_CLEAR,
        CLEAR,
        DISPLACEMENT,
        VALID_POINT,
        VALID_FIELD_OF_VIEW,
        VALID_FOCUS_DISTANCE,
        VALID_TIMER,
        VALID_COMMAND,
    ]
    .into_iter()
    .chain(PASSES)
}

/// Records a raised exception as generated code does.
fn finish(cpu: &mut CpuAbi, ctx: &mut ExecCtx, step: Step) -> Result<TransferAbi, GuestFault> {
    let pc = match step {
        Ok(transfer) => return Ok(transfer),
        Err(Trap::Memory(fault)) => return Err(fault),
        Err(Trap::Simd(pc)) => pc,
    };
    cpu.eip = pc;
    let ShimEvent::Exception(exception) = ShimEvent::decode(ShimEvent::SIMD_EXCEPTION, 0) else {
        return Ok(TransferAbi::fault(ShimEvent::SIMD_EXCEPTION));
    };
    let backtrace = ctx.backtrace(pc);
    Ok(TransferAbi::fault(ctx.emit(Event::GuestException {
        pc,
        saved_eip: pc,
        exception,
        backtrace,
    })))
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|root| root.feature == FEATURE) {
        let entry = root.entry;
        let method = METHODS
            .iter()
            .find(|method| method.entry == entry)
            .ok_or_else(|| anyhow::anyhow!("unknown observer method at {entry:#x}"))?;
        ensure!(
            dispatch.override_name(entry).is_none()
                && method
                    .resumes
                    .iter()
                    .all(|&pc| !dispatch.resume_claimed(pc)),
            "duplicate observer method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, method.len)?) == method.hash,
            "unexpected observer method at {entry:#x}"
        );
        let run = method.run;
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            let step = run(entry, cpu, &mut ctx.memory());
            finish(cpu, ctx, step)
        });
        if !method.resumes.is_empty() {
            dispatch.implement_resumes(entry, method.resumes, move |cpu, ctx, pc| {
                let step = run(pc, cpu, &mut ctx.memory());
                finish(cpu, ctx, step)
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
