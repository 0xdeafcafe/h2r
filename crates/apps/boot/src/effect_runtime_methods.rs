//! Effect and impact lifetime, visibility and location routines, as native
//! Rust: effect creation parameters and tracer setup, particle location tests,
//! the looping sound stack, decal placement matching and the location frame
//! updates. Guest memory is read and written in the retail order, callees stay
//! guest calls with their retail return addresses, and registers, flags, XMM,
//! MXCSR and x87 state are left as the originals leave them.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{fnv32, pop, push};
use crate::simulation_abi::{finish, simd_fault, x87};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, inc_flags, logic_flags, sub_flags};
use ir::SseOp;
use runtime::{
    CpuAbi, Dispatch, Guest, GuestFault, TransferAbi,
    guest::{Access, FaultReason},
};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:effect-runtime";
pub(crate) const NAME: &str = "Effect runtime routine";

/// Object headers, effect tables and locations.
const OBJECTS: u32 = 0x4e0300;
const LOCATIONS: u32 = 0x51e9b8;
const GAME_TIME: u32 = 0x510c54;
/// The effect location stack: its top index and its slots.
const STACK_TOP: u32 = 0x502138;
const STACK: u32 = 0x50213c;

/// `0x45dbc0` is one and `0x45dbbc` a half.
const ONE: u32 = 0x45dbc0;
const HALF: u32 = 0x45dbbc;

const PLACEMENT_QUERY: u32 = 0x11c120;
const PLACEMENT_MATCH: u32 = 0x227640;
const PLACEMENT_PAIR: u32 = 0x227600;
const SAME_CLUSTER_AREA: u32 = 0x2276d0;
const NODE_MATRIX: u32 = 0x1d08e0;
const INVERT_TRANSFORM: u32 = 0x141590;
const NORMALIZE: u32 = 0x030bf0;
const DECAL_PERMUTATION: u32 = 0x0dc3a0;
const MARKER_POINT: u32 = 0x0b8d30;
const OBJECT_CENTER: u32 = 0x0b9dd0;
const OBJECT_LIGHTING: u32 = 0x188dd0;
const NODE_INDEX: u32 = 0x0b67a0;
const COPY_PLACEMENT: u32 = 0x1664a5;
const APPLY_PLACEMENT: u32 = 0x1664da;

type Step = Result<TransferAbi, GuestFault>;

type Fault<T = ()> = Result<T, GuestFault>;

struct Site {
    entry: u32,
    /// The body's length and [`fnv32`], so only the retail bytes bind.
    len: usize,
    hash: u32,
    run: fn(&mut CpuAbi, &mut Guest) -> Step,
    pcs: &'static [u32],
    targets: &'static [u32],
    resume: fn(u32, &mut CpuAbi, &mut Guest) -> Step,
}

fn no_resume(pc: u32, _: &mut CpuAbi, _: &mut Guest) -> Step {
    Err(invalid(pc))
}

const fn leaf(entry: u32, len: usize, hash: u32, run: fn(&mut CpuAbi, &mut Guest) -> Step) -> Site {
    Site {
        entry,
        len,
        hash,
        run,
        pcs: &[],
        targets: &[],
        resume: no_resume,
    }
}

const fn calls(
    entry: u32,
    len: usize,
    hash: u32,
    run: fn(&mut CpuAbi, &mut Guest) -> Step,
    pcs: &'static [u32],
    targets: &'static [u32],
    resume: fn(u32, &mut CpuAbi, &mut Guest) -> Step,
) -> Site {
    Site {
        entry,
        len,
        hash,
        run,
        pcs,
        targets,
        resume,
    }
}

// ---- integer instructions ----

const CF: u32 = 1;
const PF: u32 = 1 << 2;
const AF: u32 = 1 << 4;
const ZF: u32 = 1 << 6;
const SF: u32 = 1 << 7;
const OF: u32 = 1 << 11;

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

fn cmp16(c: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(c, a & 0xffff, b & 0xffff, 16);
}

fn and(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    logic_flags(c, a & b);
    a & b
}

fn zero(c: &mut CpuAbi) -> u32 {
    logic_flags(c, 0);
    0
}

fn test(c: &mut CpuAbi, v: u32) {
    logic_flags(c, v);
}

/// The flags a test of a byte leaves: SF from its top bit.
fn test8(c: &mut CpuAbi, v: u32) {
    logic_flags(c, v as u8 as i8 as u32);
}

/// `inc`, which preserves the carry.
fn inc(c: &mut CpuAbi, a: u32) -> u32 {
    inc_flags(c, a);
    a.wrapping_add(1)
}

/// `dec`, which preserves the carry.
fn dec(c: &mut CpuAbi, a: u32) -> u32 {
    let (carry, defined) = (c.eflags & CF, c.eflags_defined & CF);
    sub_flags(c, a, 1, 32);
    c.eflags = c.eflags & !CF | carry;
    c.eflags_defined = c.eflags_defined & !CF | defined;
    a.wrapping_sub(1)
}

/// The status flags of a shift: AF, and OF past a count of one, are undefined.
fn shifted(c: &mut CpuAbi, r: u32, carry: u32, overflow: u32, n: u32) {
    let one = if n == 1 { OF } else { 0 };
    let written = CF | PF | ZF | SF | one;
    let undefined = AF | (OF & !one);
    let value = carry * CF
        | overflow * OF
        | u32::from(r >> 31 != 0) * SF
        | u32::from(r == 0) * ZF
        | u32::from((r as u8).count_ones() % 2 == 0) * PF;
    c.eflags = c.eflags & !(written | undefined) | value & written;
    c.eflags_defined = (c.eflags_defined | written) & !undefined;
}

fn shl(c: &mut CpuAbi, a: u32, n: u32) -> u32 {
    let n = n & 31;
    if n == 0 {
        return a;
    }
    let r = a << n;
    let carry = (a >> (32 - n)) & 1;
    shifted(c, r, carry, (r >> 31) ^ carry, n);
    r
}

fn shr(c: &mut CpuAbi, a: u32, n: u32) -> u32 {
    let r = a >> n;
    shifted(c, r, (a >> (n - 1)) & 1, a >> 31, n);
    r
}

fn flag(c: &CpuAbi, bit: u32) -> bool {
    c.eflags & bit != 0
}

fn equal(c: &CpuAbi) -> bool {
    flag(c, ZF)
}

fn above(c: &CpuAbi) -> bool {
    !flag(c, CF) && !flag(c, ZF)
}

fn less(c: &CpuAbi) -> bool {
    flag(c, SF) != flag(c, OF)
}

fn set8(register: &mut u32, value: u32) {
    *register = *register & !0xff | value & 0xff;
}

fn set16(register: &mut u32, value: u32) {
    *register = *register & !0xffff | value & 0xffff;
}

fn sx8(value: u32) -> u32 {
    value as u8 as i8 as u32
}

fn sx16(value: u32) -> u32 {
    value as u16 as i16 as u32
}

// ---- memory ----

fn at(base: u32, offset: u32) -> u32 {
    base.wrapping_add(offset)
}

fn byte(g: &Guest, addr: u32) -> Fault<u32> {
    g.u8(addr).map(u32::from)
}

fn word(g: &Guest, addr: u32) -> Fault<u32> {
    g.read::<2>(addr).map(|b| u32::from(u16::from_le_bytes(b)))
}

fn set_word(g: &mut Guest, addr: u32, value: u32) -> Fault {
    g.write(addr, (value as u16).to_le_bytes())
}

fn direction(c: &CpuAbi) -> u32 {
    if c.eflags & 0x400 != 0 {
        4u32.wrapping_neg()
    } else {
        4
    }
}

/// `rep movsd`; a fault leaves ESI, EDI and ECX at the dword it stopped on.
fn rep_movsd(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    let step = direction(c);
    while c.ecx != 0 {
        let value = g.u32(c.esi)?;
        g.set_u32(c.edi, value)?;
        c.esi = c.esi.wrapping_add(step);
        c.edi = c.edi.wrapping_add(step);
        c.ecx -= 1;
    }
    Ok(())
}

// ---- SSE and x87 ----

fn invalid(pc: u32) -> GuestFault {
    GuestFault {
        addr: pc,
        len: 1,
        access: Access::Execute,
        reason: FaultReason::InvalidOperation,
    }
}

fn sse(c: &mut CpuAbi, pc: u32, op: SseOp, r: usize, source: u32) -> Fault {
    let a = u128::from_le_bytes(c.xmm[r]);
    let v =
        ir::interp::sse_op(&mut c.mxcsr, op, &[a, source.into()]).map_err(|_| simd_fault(pc))?;
    c.xmm[r] = v.to_le_bytes();
    Ok(())
}

fn low_ss(c: &CpuAbi, r: usize) -> u32 {
    u128::from_le_bytes(c.xmm[r]) as u32
}

fn load_ss(c: &mut CpuAbi, r: usize, bits: u32) {
    c.xmm[r] = u128::from(bits).to_le_bytes();
}

fn movss(c: &mut CpuAbi, g: &Guest, r: usize, addr: u32) -> Fault {
    let bits = g.u32(addr)?;
    load_ss(c, r, bits);
    Ok(())
}

fn store_ss(c: &CpuAbi, g: &mut Guest, addr: u32, r: usize) -> Fault {
    g.set_u32(addr, low_ss(c, r))
}

fn movaps(c: &mut CpuAbi, to: usize, from: usize) {
    c.xmm[to] = c.xmm[from];
}

fn mul(c: &mut CpuAbi, pc: u32, r: usize, from: usize) -> Fault {
    let source = low_ss(c, from);
    sse(c, pc, SseOp::MulSs, r, source)
}

fn add_ss(c: &mut CpuAbi, pc: u32, r: usize, from: usize) -> Fault {
    let source = low_ss(c, from);
    sse(c, pc, SseOp::AddSs, r, source)
}

fn mul_m(c: &mut CpuAbi, pc: u32, g: &Guest, r: usize, addr: u32) -> Fault {
    let bits = g.u32(addr)?;
    sse(c, pc, SseOp::MulSs, r, bits)
}

fn add_m(c: &mut CpuAbi, pc: u32, g: &Guest, r: usize, addr: u32) -> Fault {
    let bits = g.u32(addr)?;
    sse(c, pc, SseOp::AddSs, r, bits)
}

fn sub_m(c: &mut CpuAbi, pc: u32, g: &Guest, r: usize, addr: u32) -> Fault {
    let bits = g.u32(addr)?;
    sse(c, pc, SseOp::SubSs, r, bits)
}

fn compare(c: &mut CpuAbi, pc: u32, op: SseOp, r: usize, source: u32) -> Fault {
    let a = u128::from_le_bytes(c.xmm[r]);
    let flags = ir::interp::sse_op(&mut c.mxcsr, op, &[a, source.into()])
        .map_err(|_| simd_fault(pc))? as u32;
    c.eflags = c.eflags & !0x8d5 | flags;
    c.eflags_defined |= 0x8d5;
    Ok(())
}

fn comiss(c: &mut CpuAbi, pc: u32, r: usize, source: u32) -> Fault {
    compare(c, pc, SseOp::Comiss, r, source)
}

fn comiss_m(c: &mut CpuAbi, pc: u32, g: &Guest, r: usize, addr: u32) -> Fault {
    let bits = g.u32(addr)?;
    comiss(c, pc, r, bits)
}

fn ucomiss_m(c: &mut CpuAbi, pc: u32, g: &Guest, r: usize, addr: u32) -> Fault {
    let bits = g.u32(addr)?;
    compare(c, pc, SseOp::Ucomiss, r, bits)
}

/// `lahf; test ah, 0x44; jnp` after a `ucomiss`: whether the operands were
/// equal, so the parity jump is taken.
fn lahf_parity(c: &mut CpuAbi) -> bool {
    let ah = c.eflags & (CF | PF | AF | ZF | SF) | 2;
    c.eax = c.eax & !0xff00 | ah << 8;
    test8(c, ah & 0x44);
    !flag(c, PF)
}

// ---- creation parameters ----

/// `0x176330`: fill the creation block at EAX from the point in ECX.
fn creation_from_point(c: &mut CpuAbi, g: &mut Guest) -> Step {
    push(c, g, c.esi)?;
    c.esi = g.u32(0x4687bc)?;
    push(c, g, c.edi)?;
    c.edi = g.u32(c.esi)?;
    c.edx = at(c.eax, 0xc);
    g.set_u32(c.edx, c.edi)?;
    c.edi = g.u32(at(c.esi, 4))?;
    g.set_u32(at(c.edx, 4), c.edi)?;
    c.esi = g.u32(at(c.esi, 8))?;
    g.set_u32(at(c.edx, 8), c.esi)?;
    c.edx = c.ecx;
    c.edi = g.u32(c.edx)?;
    c.esi = c.eax;
    g.set_u32(c.esi, c.edi)?;
    c.edi = g.u32(at(c.edx, 4))?;
    g.set_u32(at(c.esi, 4), c.edi)?;
    c.edx = g.u32(at(c.edx, 8))?;
    g.set_u32(at(c.esi, 8), c.edx)?;
    c.esi = g.u32(0x4687b0)?;
    g.set_u32(at(c.eax, 0x18), 0x0700_00c0)?;
    c.edi = g.u32(c.esi)?;
    c.edx = at(c.eax, 0x28);
    g.set_u32(c.edx, c.edi)?;
    c.edi = g.u32(at(c.esi, 4))?;
    g.set_u32(at(c.edx, 4), c.edi)?;
    c.esi = g.u32(at(c.esi, 8))?;
    g.set_u32(at(c.edx, 8), c.esi)?;
    c.esi = g.u32(c.ecx)?;
    c.edx = at(c.eax, 0x1c);
    g.set_u32(c.edx, c.esi)?;
    c.esi = g.u32(at(c.ecx, 4))?;
    g.set_u32(at(c.edx, 4), c.esi)?;
    c.ecx = g.u32(at(c.ecx, 8))?;
    c.edi = pop(c, g)?;
    g.set_u32(at(c.edx, 8), c.ecx)?;
    g.set_u32(at(c.eax, 0x34), 0x0200_00ca)?;
    c.esi = pop(c, g)?;
    g.ret(c, 0)
}

/// `0x176a50`: the default tracer parameters at EDX.
fn tracer_parameters(c: &mut CpuAbi, g: &mut Guest) -> Step {
    movss(c, g, 0, ONE)?;
    c.eax = zero(c);
    push(c, g, c.edi)?;
    c.ecx = 0x18;
    c.edi = c.edx;
    let step = direction(c);
    while c.ecx != 0 {
        g.set_u32(c.edi, c.eax)?;
        c.edi = c.edi.wrapping_add(step);
        c.ecx -= 1;
    }
    c.ecx = u32::MAX;
    logic_flags(c, c.ecx);
    let d = c.edx;
    g.set_u32(at(d, 0x34), c.eax)?;
    g.set_u32(at(d, 0x38), c.eax)?;
    set_word(g, at(d, 0x3c), c.eax)?;
    g.set_u32(at(d, 0x30), c.eax)?;
    g.set_u32(at(d, 0x5c), c.eax)?;
    g.set_u32(d, c.eax)?;
    c.eax = g.u32(at(c.esp, 8))?;
    g.set_u32(at(d, 4), c.eax)?;
    c.eax = g.u32(at(c.esp, 0x10))?;
    set_word(g, at(d, 0x18), c.ecx)?;
    g.set_u32(at(d, 8), c.ecx)?;
    g.set_u32(at(d, 0x10), c.ecx)?;
    g.set_u32(at(d, 0xc), c.ecx)?;
    set_word(g, at(d, 0x14), c.ecx)?;
    c.ecx = 0xff80_8080;
    g.set_u32(at(d, 0x1c), c.eax)?;
    let kind = g.u32(at(c.esp, 0x14))?;
    cmp(c, kind, 1);
    g.set_u32(at(d, 0x54), c.ecx)?;
    g.set_u32(at(d, 0x58), c.ecx)?;
    c.ecx = g.u32(at(c.esp, 0xc))?;
    store_ss(c, g, at(d, 0x40), 0)?;
    store_ss(c, g, at(d, 0x44), 0)?;
    g.set_u32(at(d, 0x20), c.ecx)?;
    c.edi = pop(c, g)?;
    if equal(c) {
        g.set_u32(d, 4)?;
    }
    g.ret(c, 0x10)
}

/// `0x178020`: ask or set whether the location in ECX is placed, by the mode
/// in AX.
fn location_mode(c: &mut CpuAbi, g: &mut Guest) -> Step {
    push(c, g, c.edi)?;
    c.edi = c.edx;
    c.eax = sx16(c.eax);
    let target = g.u32(at(0x178050, c.eax.wrapping_mul(4)))?;
    match target {
        0x17802d => {
            set8(&mut c.eax, 1);
            c.edi = pop(c, g)?;
            g.ret(c, 0)
        }
        0x178031 => query(c, g, 0x178038),
        0x178040 => query(c, g, 0x178047),
        0x178049 => {
            set8(&mut c.eax, 0);
            logic_flags(c, 0);
            c.edi = pop(c, g)?;
            g.ret(c, 0)
        }
        other => Ok(TransferAbi::jump(other)),
    }
}

fn query(c: &mut CpuAbi, g: &mut Guest, resume: u32) -> Step {
    push(c, g, 0)?;
    g.call(c, PLACEMENT_QUERY, resume)
}

fn location_mode_resume(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    if pc == 0x178038 {
        // `neg al; sbb al, al; inc al`: one if the call answered zero.
        let old = c.eax & 0xff;
        set8(&mut c.eax, u32::from(old == 0));
        c.eflags = c.eflags & !0x8d5 | if old == 0 { 0 } else { CF | PF | AF | ZF };
        c.eflags_defined |= 0x8d5;
    }
    c.edi = pop(c, g)?;
    g.ret(c, 0)
}

/// `0x178240`: the placement's scale, point and direction.
fn set_placement(c: &mut CpuAbi, g: &mut Guest) -> Step {
    push(c, g, c.ebx)?;
    store_ss(c, g, at(c.eax, 0x6c), 0)?;
    movss(c, g, 0, at(c.esp, 8))?;
    test(c, c.ecx);
    let fallback = g.u32(0x468710)?;
    if equal(c) {
        c.ecx = fallback;
    }
    test(c, c.edx);
    push(c, g, c.edi)?;
    store_ss(c, g, at(c.eax, 0x70), 0)?;
    c.ebx = g.u32(c.ecx)?;
    c.edi = at(c.eax, 0x24);
    g.set_u32(c.edi, c.ebx)?;
    c.ebx = g.u32(at(c.ecx, 4))?;
    g.set_u32(at(c.edi, 4), c.ebx)?;
    c.ecx = g.u32(at(c.ecx, 8))?;
    g.set_u32(at(c.edi, 8), c.ecx)?;
    c.edi = pop(c, g)?;
    c.ebx = pop(c, g)?;
    if equal(c) {
        g.set_u32(at(c.eax, 0x40), 0)?;
        g.set_u32(at(c.eax, 0x44), 0)?;
        return g.ret(c, 4);
    }
    c.ecx = g.u32(c.edx)?;
    c.eax = add(c, c.eax, 0x3c);
    g.set_u32(c.eax, c.ecx)?;
    c.ecx = g.u32(at(c.edx, 4))?;
    g.set_u32(at(c.eax, 4), c.ecx)?;
    c.edx = g.u32(at(c.edx, 8))?;
    g.set_u32(at(c.eax, 8), c.edx)?;
    g.ret(c, 4)
}

// ---- placement records ----

/// `0x17aec0`: copy the placement record for node AX of the effect in EDX to
/// ECX, or let the object apply it.
fn node_placement(c: &mut CpuAbi, g: &mut Guest) -> Step {
    cmp16(c, c.eax, 0xffff);
    let none = equal(c);
    push(c, g, c.esi)?;
    push(c, g, c.edi)?;
    c.edi = c.ecx;
    c.esi = c.edx;
    if none {
        c.edx = u32::MAX;
        logic_flags(c, c.edx);
    } else {
        let flagged = c.eax & 0x8000 != 0;
        test8(c, c.eax >> 8);
        let mut remote = false;
        if flagged {
            c.ecx = g.u32(at(c.esi, 0x58))?;
            cmp(c, c.ecx, u32::MAX);
            remote = !equal(c);
        }
        c.eax = and(c, c.eax, 0x7fff);
        if remote {
            push(c, g, c.edi)?;
            push(c, g, c.eax)?;
            c.eax = g.u32(at(c.esi, 0x48))?;
            push(c, g, c.eax)?;
            return g.call(c, APPLY_PLACEMENT, 0x17aee8);
        }
        c.edx = c.eax;
    }
    c.eax = g.u32(at(c.esi, 0x48))?;
    c.eax = and(c, c.eax, 0xffff);
    c.ecx = c.eax.wrapping_mul(3);
    c.eax = g.u32(OBJECTS)?;
    c.eax = g.u32(at(c.eax, 0x44))?;
    c.ecx = g.u32(at(c.eax, c.ecx.wrapping_mul(4).wrapping_add(8)))?;
    c.eax = sx16(word(g, at(c.ecx, 0x116))?);
    c.esi = sx16(c.edx).wrapping_mul(0x34);
    c.eax = add(c, c.eax, c.ecx);
    c.esi = add(c, c.esi, c.eax);
    c.ecx = 0xd;
    rep_movsd(c, g)?;
    node_placement_resume(0, c, g)
}

fn node_placement_resume(_: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    g.ret(c, 0)
}

/// `0x17af30`: the placement record for the node on the stack, from the object
/// when AL asks and the node is flagged.
fn placement_record(c: &mut CpuAbi, g: &mut Guest) -> Step {
    test8(c, c.eax);
    let mut object = !equal(c);
    push(c, g, c.esi)?;
    c.esi = g.u32(at(c.esp, 8))?;
    push(c, g, c.edi)?;
    c.edi = c.ecx;
    if object {
        cmp16(c, c.esi, 0xffff);
        object = !equal(c);
    }
    if object {
        test(c, c.esi & 0x8000);
        object = !equal(c);
    }
    if object {
        c.eax = g.u32(at(c.edx, 0x58))?;
        cmp(c, c.eax, u32::MAX);
        object = !equal(c);
    }
    if object {
        c.ecx = c.esi;
        c.ecx = and(c, c.ecx, 0x7fff);
        push(c, g, c.ecx)?;
        c.ecx = g.u32(at(c.edx, 0x48))?;
        push(c, g, c.ecx)?;
        return g.call(c, COPY_PLACEMENT, 0x17af64);
    }
    c.ecx = c.edi;
    c.eax = c.esi;
    g.call(c, 0x17aec0, 0x17af7b)
}

fn placement_record_resume(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    if pc == 0x17af64 {
        c.ecx = 0xd;
        c.esi = c.eax;
        rep_movsd(c, g)?;
    }
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    g.ret(c, 4)
}

// ---- the location stack ----

/// `0x227390`: drop empty slots from the top of the stack.
fn trim_stack(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = g.u32(STACK_TOP)?;
    c.edx = u32::MAX;
    logic_flags(c, c.edx);
    cmp(c, c.ecx, c.edx);
    c.eax = c.edx;
    if !equal(c) {
        test(c, c.ecx);
        c.eax = g.u32(at(STACK, c.ecx.wrapping_mul(4)))?;
        if !less(c) {
            loop {
                let slot = g.u32(at(STACK, c.ecx.wrapping_mul(4)))?;
                cmp(c, slot, c.edx);
                if !equal(c) {
                    break;
                }
                c.ecx = dec(c, c.ecx);
                g.set_u32(STACK_TOP, c.ecx)?;
                if flag(c, SF) {
                    break;
                }
            }
        }
    }
    g.ret(c, 0)
}

// ---- decal placement matching ----

/// `0x2274f0`: whether the request at ESI matches the entry at EBX.
fn request_matches(c: &mut CpuAbi, g: &mut Guest) -> Step {
    push(c, g, c.ecx)?;
    c.ecx = sx16(word(g, at(c.esi, 0x3a))?);
    c.edx = sx16(word(g, at(c.ebx, 0x9c))?);
    push(c, g, c.ebp)?;
    push(c, g, c.edi)?;
    push(c, g, c.ecx)?;
    push(c, g, c.edx)?;
    c.ecx = zero(c);
    set8(&mut c.ecx, byte(g, at(c.esi, 0x38))?);
    c.edx = zero(c);
    set8(&mut c.edx, byte(g, at(c.ebx, 0xe))?);
    c.eax = g.u32(at(c.esi, 4))?;
    c.ebp = g.u32(at(c.esi, 0x10))?;
    c.edi = g.u32(at(c.ebx, 0x28))?;
    g.set_u32(at(c.esp, 0x10), c.eax)?;
    push(c, g, c.ecx)?;
    c.ecx = g.u32(at(c.esi, 0x34))?;
    push(c, g, c.edx)?;
    c.edx = sx8(byte(g, at(c.ebx, 0xd))?);
    push(c, g, c.ecx)?;
    push(c, g, c.edx)?;
    c.ecx = zero(c);
    set16(&mut c.ecx, word(g, at(c.esi, 0x18))?);
    c.edx = zero(c);
    set16(&mut c.edx, word(g, at(c.esi, 0xc))?);
    push(c, g, c.ecx)?;
    c.ecx = zero(c);
    set16(&mut c.ecx, word(g, at(c.ebx, 0x2e))?);
    push(c, g, c.edx)?;
    c.edx = zero(c);
    set16(&mut c.edx, word(g, at(c.ebx, 0x2c))?);
    push(c, g, c.ecx)?;
    c.ecx = c.ebp;
    push(c, g, c.edx)?;
    c.edx = g.u32(at(c.ebx, 0x24))?;
    push(c, g, c.eax)?;
    g.call(c, PLACEMENT_MATCH, 0x227549)
}

/// The point and facing test that follows a match.
fn near_and_facing(c: &mut CpuAbi, g: &Guest) -> Fault<bool> {
    let (request, entry) = (c.esi, c.ebx);
    movss(c, g, 1, at(request, 0x20))?;
    sub_m(c, 0x227562, g, 1, at(entry, 0x6c))?;
    movss(c, g, 0, at(request, 0x1c))?;
    sub_m(c, 0x22756c, g, 0, at(entry, 0x68))?;
    movss(c, g, 2, at(request, 0x24))?;
    sub_m(c, 0x227576, g, 2, at(entry, 0x70))?;
    movaps(c, 3, 1);
    mul(c, 0x22757e, 3, 1)?;
    mul(c, 0x227582, 0, 0)?;
    movaps(c, 1, 2);
    mul(c, 0x227589, 1, 2)?;
    add_ss(c, 0x22758d, 0, 3)?;
    add_ss(c, 0x227591, 0, 1)?;
    movss(c, g, 1, 0x45dc20)?;
    let distance = low_ss(c, 0);
    comiss(c, 0x22759d, 1, distance)?;
    if above(c) {
        return Ok(true);
    }
    movss(c, g, 1, 0x44541c)?;
    comiss(c, 0x2275aa, 1, distance)?;
    if !above(c) {
        return Ok(false);
    }
    movss(c, g, 0, at(entry, 0x64))?;
    mul_m(c, 0x2275b4, g, 0, at(request, 0x30))?;
    movss(c, g, 1, at(entry, 0x60))?;
    mul_m(c, 0x2275be, g, 1, at(request, 0x2c))?;
    add_ss(c, 0x2275c3, 0, 1)?;
    movss(c, g, 1, at(request, 0x28))?;
    mul_m(c, 0x2275cc, g, 1, at(entry, 0x5c))?;
    add_ss(c, 0x2275d1, 0, 1)?;
    comiss_m(c, 0x2275d5, g, 0, 0x55c2d0)?;
    Ok(above(c))
}

fn request_matches_resume(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    test8(c, c.eax);
    let mut matched = !equal(c);
    if pc == 0x227549 && matched {
        set8(&mut c.eax, byte(g, at(c.esp, 0x10))?);
        test8(c, c.eax);
        matched = equal(c) || near_and_facing(c, g)?;
        if matched {
            c.eax = g.u32(at(c.esp, 8))?;
            push(c, g, c.ebp)?;
            return g.call(c, SAME_CLUSTER_AREA, 0x2275e8);
        }
    }
    c.edi = pop(c, g)?;
    if matched {
        set8(&mut c.eax, 1);
    } else {
        set8(&mut c.eax, 0);
        logic_flags(c, 0);
    }
    c.ebp = pop(c, g)?;
    c.ecx = pop(c, g)?;
    g.ret(c, 4)
}

/// `0x227600`: whether two pairs of indices name the same pair.
fn same_pair(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = g.u32(at(c.esp, 4))?;
    set16(&mut c.eax, word(g, at(c.esp, 0xc))?);
    cmp16(c, c.ecx, c.eax);
    let first = equal(c);
    c.edx = g.u32(at(c.esp, 8))?;
    push(c, g, c.esi)?;
    set16(&mut c.esi, word(g, at(c.esp, 0x14))?);
    let mut same = false;
    if first {
        cmp16(c, c.edx, c.esi);
        same = equal(c);
    }
    if !same {
        cmp16(c, c.edx, c.eax);
        if equal(c) {
            cmp16(c, c.ecx, c.esi);
            same = equal(c);
        }
    }
    if same {
        set8(&mut c.eax, 1);
    } else {
        set8(&mut c.eax, 0);
        logic_flags(c, 0);
    }
    c.esi = pop(c, g)?;
    g.ret(c, 0x10)
}

fn match_return(c: &mut CpuAbi, g: &mut Guest, matched: bool) -> Step {
    c.esi = pop(c, g)?;
    if matched {
        set8(&mut c.eax, 1);
    } else {
        set8(&mut c.eax, 0);
        logic_flags(c, 0);
    }
    c.ebx = pop(c, g)?;
    g.ret(c, 0x2c)
}

/// `0x227640`: whether two decal placements are of the same surface.
fn placements_match(c: &mut CpuAbi, g: &mut Guest) -> Step {
    set8(&mut c.eax, byte(g, at(c.esp, 0x24))?);
    push(c, g, c.ebx)?;
    set8(&mut c.ebx, byte(g, at(c.esp, 0x24))?);
    test8(c, c.ebx);
    let clustered = !equal(c);
    push(c, g, c.esi)?;
    c.esi = g.u32(at(c.esp, 0xc))?;
    if clustered {
        test8(c, c.eax);
        if equal(c) {
            return match_return(c, g, false);
        }
        c.ecx = g.u32(at(c.esp, 0x10))?;
        c.eax = g.u32(at(c.esp, 0x18))?;
        cmp16(c, c.ecx, c.eax);
        let first = equal(c);
        c.edx = g.u32(at(c.esp, 0x14))?;
        c.esi = g.u32(at(c.esp, 0x1c))?;
        if first {
            cmp16(c, c.edx, c.esi);
            if equal(c) {
                return match_return(c, g, true);
            }
        }
        cmp16(c, c.edx, c.eax);
        if !equal(c) {
            return match_return(c, g, false);
        }
        cmp16(c, c.ecx, c.esi);
        let matched = equal(c);
        return match_return(c, g, matched);
    }
    test8(c, c.eax);
    if !equal(c) {
        return match_return(c, g, false);
    }
    cmp(c, c.edx, c.esi);
    let mut matched = false;
    if equal(c) {
        cmp(c, c.edi, c.ecx);
        matched = equal(c);
    }
    if !matched {
        cmp(c, c.edx, c.ecx);
        if equal(c) {
            cmp(c, c.edi, c.esi);
            matched = equal(c);
        }
    }
    if !matched {
        return match_return(c, g, false);
    }
    c.eax = g.u32(at(c.esp, 0x1c))?;
    c.ecx = g.u32(at(c.esp, 0x18))?;
    c.edx = g.u32(at(c.esp, 0x14))?;
    push(c, g, c.eax)?;
    c.eax = g.u32(at(c.esp, 0x14))?;
    push(c, g, c.ecx)?;
    push(c, g, c.edx)?;
    push(c, g, c.eax)?;
    g.call(c, PLACEMENT_PAIR, 0x2276a7)
}

fn placements_match_resume(_: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    test8(c, c.eax);
    let mut matched = !equal(c);
    if matched {
        c.ecx = g.u32(at(c.esp, 0x30))?;
        let other = g.u32(at(c.esp, 0x34))?;
        cmp(c, c.ecx, other);
        matched = equal(c);
    }
    if matched {
        c.edx = g.u32(at(c.esp, 0x20))?;
        let other = g.u32(at(c.esp, 0x24))?;
        cmp(c, c.edx, other);
        matched = equal(c);
    }
    match_return(c, g, matched)
}

/// The cluster's area bit for the object handle in EAX.
fn area_bit(c: &mut CpuAbi, g: &Guest) -> Fault<u32> {
    c.ecx = g.u32(at(c.edi, 0x44))?;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = c.eax.wrapping_mul(5);
    c.eax = shl(c, c.eax, 5);
    c.eax = g.u32(at(c.eax, c.ecx.wrapping_add(8)))?;
    c.ecx = g.u32(at(c.edx, 0x44))?;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = c.eax.wrapping_mul(3);
    byte(g, at(c.ecx, c.eax.wrapping_mul(4).wrapping_add(3)))
}

/// `0x2276d0`: whether both handles are of kind zero and one of them is
/// marked.
fn areas_marked(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edx = g.u32(OBJECTS)?;
    push(c, g, c.ebx)?;
    push(c, g, c.ebp)?;
    c.ebp = g.u32(at(c.esp, 0xc))?;
    push(c, g, c.esi)?;
    c.esi = c.eax;
    cmp(c, c.esi, u32::MAX);
    push(c, g, c.edi)?;
    c.edi = g.u32(LOCATIONS)?;
    let mut first = !equal(c);
    if first {
        let kind = area_bit(c, g)?;
        set8(&mut c.ecx, kind);
        c.ebx = 1;
        c.ebx = shl(c, c.ebx, c.ecx & 0xff);
        test8(c, c.ebx & 1);
        first = !equal(c);
    }
    if first {
        set8(&mut c.ebx, 1);
    } else {
        set8(&mut c.ebx, 0);
        logic_flags(c, 0);
    }
    cmp(c, c.ebp, u32::MAX);
    let mut second = !equal(c);
    if second {
        c.eax = c.ebp;
        let kind = area_bit(c, g)?;
        set8(&mut c.ecx, kind);
        c.edx = 1;
        c.edx = shl(c, c.edx, c.ecx & 0xff);
        test8(c, c.edx & 1);
        second = !equal(c);
    }
    if second {
        set8(&mut c.edx, 1);
    } else {
        set8(&mut c.edx, 0);
        logic_flags(c, 0);
    }
    test8(c, c.ebx);
    let left = !equal(c);
    set8(&mut c.eax, 1);
    set8(&mut c.ecx, c.eax);
    if left {
        c.esi = and(c, c.esi, 0xffff);
        c.eax = c.esi.wrapping_mul(5);
        c.esi = g.u32(at(c.edi, 0x44))?;
        c.eax = shl(c, c.eax, 5);
        c.eax = g.u32(at(c.eax, c.esi.wrapping_add(4)))?;
        c.eax = shr(c, c.eax, 0xb);
        let al = c.eax & c.ecx & 0xff;
        set8(&mut c.eax, al);
        test8(c, al);
    }
    test8(c, c.edx);
    if !equal(c) {
        c.edx = g.u32(at(c.edi, 0x44))?;
        c.ebp = and(c, c.ebp, 0xffff);
        c.ecx = c.ebp;
        c.ecx = c.ecx.wrapping_mul(5);
        c.ecx = shl(c, c.ecx, 5);
        c.ecx = g.u32(at(c.ecx, c.edx.wrapping_add(4)))?;
        c.ecx = shr(c, c.ecx, 0xb);
        let cl = c.ecx & 1;
        set8(&mut c.ecx, cl);
        test8(c, cl);
    }
    test8(c, c.eax);
    let mut marked = !equal(c);
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    c.ebx = pop(c, g)?;
    if marked {
        test8(c, c.ecx);
        marked = !equal(c);
    }
    c.eax = if marked { 1 } else { zero(c) };
    g.ret(c, 4)
}

/// `0x227810`: the frame of a decal's surface, from the datum in EAX into ESI.
fn surface_frame(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = g.u32(LOCATIONS)?;
    c.edx = g.u32(at(c.ecx, 0x44))?;
    c.ecx = g.u32(OBJECTS)?;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = c.eax.wrapping_mul(5);
    c.eax = shl(c, c.eax, 5);
    c.eax = g.u32(at(c.eax, c.edx.wrapping_add(8)))?;
    c.edx = g.u32(at(c.ecx, 0x44))?;
    c.eax = and(c, c.eax, 0xffff);
    push(c, g, c.ebx)?;
    c.eax = c.eax.wrapping_mul(3);
    c.edx = g.u32(at(c.edx, c.eax.wrapping_mul(4).wrapping_add(8)))?;
    c.eax = g.u32(at(c.esp, 8))?;
    c.eax = add(c, c.eax, 0x5c);
    push(c, g, c.ebp)?;
    push(c, g, c.edi)?;
    c.edi = at(c.esi, 0x18);
    c.ecx = c.eax;
    c.ebp = g.u32(c.ecx)?;
    c.ebx = c.edi;
    g.set_u32(c.ebx, c.ebp)?;
    c.ebp = g.u32(at(c.ecx, 4))?;
    g.set_u32(at(c.ebx, 4), c.ebp)?;
    c.ecx = g.u32(at(c.ecx, 8))?;
    g.set_u32(at(c.ebx, 8), c.ecx)?;
    movss(c, g, 0, at(c.edx, 0x78))?;
    mul_m(c, 0x227863, g, 0, at(c.eax, 8))?;
    movss(c, g, 1, at(c.edx, 0x74))?;
    mul_m(c, 0x22786d, g, 1, at(c.eax, 4))?;
    c.ecx = at(c.edx, 0x70);
    add_ss(c, 0x227875, 0, 1)?;
    movss(c, g, 1, c.ecx)?;
    mul_m(c, 0x22787d, g, 1, c.eax)?;
    add_ss(c, 0x227881, 0, 1)?;
    c.xmm[1] = [0; 16];
    comiss(c, 0x227888, 0, 0)?;
    if flag(c, CF) {
        let dot = low_ss(c, 0);
        sse(c, 0x22788d, SseOp::SubSs, 1, dot)?;
        movaps(c, 0, 1);
    }
    movss(c, g, 1, 0x45dc84)?;
    let dot = low_ss(c, 0);
    comiss(c, 0x22789c, 1, dot)?;
    if !above(c) {
        c.ecx = at(c.edx, 0x7c);
    }
    c.eax = g.u32(c.ecx)?;
    c.edx = c.esi;
    g.set_u32(c.edx, c.eax)?;
    c.eax = g.u32(at(c.ecx, 4))?;
    g.set_u32(at(c.edx, 4), c.eax)?;
    c.ecx = g.u32(at(c.ecx, 8))?;
    g.set_u32(at(c.edx, 8), c.ecx)?;
    let (up, out) = (c.edi, c.esi);
    movss(c, g, 0, at(up, 8))?;
    mul_m(c, 0x2278bb, g, 0, at(out, 8))?;
    movss(c, g, 1, at(up, 4))?;
    mul_m(c, 0x2278c5, g, 1, at(out, 4))?;
    movss(c, g, 2, at(up, 4))?;
    movss(c, g, 3, at(up, 8))?;
    add_ss(c, 0x2278d4, 0, 1)?;
    movss(c, g, 1, up)?;
    mul_m(c, 0x2278dc, g, 1, out)?;
    add_ss(c, 0x2278e0, 0, 1)?;
    movaps(c, 1, 0);
    mul_m(c, 0x2278e7, g, 1, up)?;
    mul(c, 0x2278eb, 2, 0)?;
    mul(c, 0x2278ef, 3, 0)?;
    movss(c, g, 0, out)?;
    let part = low_ss(c, 1);
    sse(c, 0x2278f7, SseOp::SubSs, 0, part)?;
    store_ss(c, g, out, 0)?;
    movss(c, g, 0, at(out, 4))?;
    let part = low_ss(c, 2);
    sse(c, 0x227904, SseOp::SubSs, 0, part)?;
    store_ss(c, g, at(out, 4), 0)?;
    movss(c, g, 0, at(out, 8))?;
    let part = low_ss(c, 3);
    sse(c, 0x227912, SseOp::SubSs, 0, part)?;
    c.eax = c.esi;
    store_ss(c, g, at(out, 8), 0)?;
    g.call(c, NORMALIZE, 0x227922)
}

fn surface_frame_resume(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    if pc == 0x227922 {
        let (up, out) = (c.edi, c.esi);
        movss(c, g, 0, up)?;
        movss(c, g, 1, at(up, 4))?;
        mul_m(c, 0x22792b, g, 1, out)?;
        mul_m(c, 0x22792f, g, 0, at(out, 4))?;
        movss(c, g, 2, up)?;
        mul_m(c, 0x227938, g, 2, at(out, 8))?;
        movss(c, g, 3, at(up, 8))?;
        mul_m(c, 0x227942, g, 3, at(out, 4))?;
        let part = low_ss(c, 1);
        sse(c, 0x227947, SseOp::SubSs, 0, part)?;
        movss(c, g, 1, out)?;
        mul_m(c, 0x22794f, g, 1, at(up, 8))?;
        let part = low_ss(c, 2);
        sse(c, 0x227954, SseOp::SubSs, 1, part)?;
        movss(c, g, 2, at(up, 4))?;
        mul_m(c, 0x22795d, g, 2, at(out, 8))?;
        c.eax = at(out, 0xc);
        let part = low_ss(c, 3);
        sse(c, 0x227965, SseOp::SubSs, 2, part)?;
        store_ss(c, g, c.eax, 2)?;
        store_ss(c, g, at(c.eax, 4), 1)?;
        store_ss(c, g, at(c.eax, 8), 0)?;
        return g.call(c, NORMALIZE, 0x22797c);
    }
    c.edi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    c.ebx = pop(c, g)?;
    g.ret(c, 4)
}

fn permutation_epilogue(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    c.ebx = pop(c, g)?;
    g.ret(c, 0x10)
}

fn permutation_resume(_: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    permutation_epilogue(c, g)
}

/// `0x227990`: choose a decal's permutation, or the sequence and sprite range.
fn choose_permutation(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edx = g.u32(at(c.esp, 4))?;
    c.eax = g.u32(at(c.edx, 0x24))?;
    push(c, g, c.ebx)?;
    c.eax = and(c, c.eax, 0xffff);
    push(c, g, c.ebp)?;
    c.ecx = c.eax.wrapping_mul(5);
    c.eax = g.u32(LOCATIONS)?;
    push(c, g, c.esi)?;
    push(c, g, c.edi)?;
    c.edi = g.u32(at(c.eax, 0x44))?;
    set16(&mut c.eax, word(g, at(c.edx, 0x9c))?);
    c.ecx = shl(c, c.ecx, 5);
    c.ebx = u32::MAX;
    logic_flags(c, c.ebx);
    c.ecx = add(c, c.ecx, c.edi);
    cmp16(c, c.eax, c.ebx);
    if !equal(c) {
        g.set_u32(at(c.esp, 0x18), c.ebx)?;
        c.ebx = g.u32(at(c.ecx, 0x80))?;
        c.esi = zero(c);
        test(c, c.ebx);
        if !(equal(c) || less(c)) {
            c.edx = g.u32(at(c.ecx, 0x7c))?;
            loop {
                set16(&mut c.edi, word(g, c.edx)?);
                cmp16(c, c.edi, c.eax);
                let first = equal(c);
                set16(&mut c.ebp, word(g, at(c.edx, 2))?);
                if first {
                    c.edi = g.u32(at(c.esp, 0x14))?;
                    let second = word(g, at(c.edi, 0x9e))?;
                    cmp16(c, c.ebp, second);
                    if equal(c) {
                        g.set_u32(at(c.esp, 0x18), c.esi)?;
                    }
                }
                c.esi = inc(c, c.esi);
                c.edx = add(c, c.edx, 0xc);
                cmp(c, c.esi, c.ebx);
                if !less(c) {
                    break;
                }
            }
        }
        c.edx = g.u32(at(c.esp, 0x1c))?;
        c.ebx = g.u32(at(c.esp, 0x20))?;
        c.eax = g.u32(at(c.esp, 0x18))?;
        push(c, g, c.edx)?;
        return g.call(c, DECAL_PERMUTATION, 0x227a09);
    }
    let fixed = byte(g, at(c.edx, 0xd))?;
    sub_flags(c, fixed, c.ebx & 0xff, 8);
    if !equal(c) {
        set8(&mut c.eax, byte(g, at(c.ecx, 0x18))?);
        test8(c, c.eax);
        let mut range = !flag(c, SF);
        if range {
            c.esi = g.u32(at(c.ecx, 0x74))?;
            c.edx = sx8(c.eax);
            cmp(c, c.edx, c.esi);
            range = less(c);
        }
        c.ecx = g.u32(at(c.esp, 0x1c))?;
        c.edx = g.u32(at(c.esp, 0x20))?;
        if range {
            let al = c.eax;
            set16(&mut c.eax, sx8(al));
        } else {
            c.eax = c.ebx;
        }
        c.edi = pop(c, g)?;
        c.eax = sx16(c.eax);
        c.esi = pop(c, g)?;
        g.set_u32(c.ecx, c.eax)?;
        c.ebp = pop(c, g)?;
        g.set_u32(c.edx, c.ebx)?;
        c.ebx = pop(c, g)?;
        return g.ret(c, 0x10);
    }
    c.eax = g.u32(at(c.esp, 0x1c))?;
    c.ebp = g.u32(at(c.esp, 0x20))?;
    g.set_u32(c.eax, c.ebx)?;
    g.set_u32(c.ebp, c.ebx)?;
    c.eax = g.u32(at(c.ecx, 0x8c))?;
    c.edi = zero(c);
    test(c, c.eax);
    if !(equal(c) || less(c)) {
        c.esi = zero(c);
        loop {
            c.eax = g.u32(at(c.ecx, 0x88))?;
            c.edx = g.u32(at(c.eax, c.esi.wrapping_add(8)))?;
            c.ebx = g.u32(at(c.esp, 0x18))?;
            c.eax = add(c, c.eax, c.esi);
            cmp(c, c.edx, c.ebx);
            if equal(c) {
                widen_range(c, g)?;
            }
            c.eax = g.u32(at(c.ecx, 0x8c))?;
            c.edi = inc(c, c.edi);
            c.esi = add(c, c.esi, 0x48);
            cmp(c, c.edi, c.eax);
            if !less(c) {
                break;
            }
        }
    }
    permutation_epilogue(c, g)
}

/// Lower the first index at `[esp+0x1c]` and, for a sprite, raise the second
/// at EBP.
fn widen_range(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    c.edx = g.u32(at(c.esp, 0x1c))?;
    c.edx = g.u32(c.edx)?;
    cmp(c, c.edx, u32::MAX);
    let mut store = equal(c);
    if !store {
        c.ebx = sx8(byte(g, at(c.eax, 0x45))?);
        cmp(c, c.ebx, c.edx);
        store = less(c);
    }
    if store {
        c.edx = sx8(byte(g, at(c.eax, 0x45))?);
        c.ebx = g.u32(at(c.esp, 0x1c))?;
        g.set_u32(c.ebx, c.edx)?;
    }
    let sprite = g.u32(at(c.eax, 0x14))?;
    cmp(c, sprite, u32::MAX);
    if equal(c) {
        return Ok(());
    }
    c.edx = g.u32(c.ebp)?;
    cmp(c, c.edx, u32::MAX);
    let mut store = equal(c);
    if !store {
        c.ebx = sx8(byte(g, at(c.eax, 0x46))?);
        cmp(c, c.ebx, c.edx);
        store = less(c);
    }
    if store {
        c.eax = sx8(byte(g, at(c.eax, 0x46))?);
        g.set_u32(c.ebp, c.eax)?;
    }
    Ok(())
}

// ---- location frames ----

/// `0x2281a0`: move the entry's location into its effect's frames.
fn update_location(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 0x68);
    push(c, g, c.esi)?;
    push(c, g, c.edi)?;
    c.edi = c.eax;
    c.eax = g.u32(at(c.edi, 0x24))?;
    c.eax = and(c, c.eax, 0xffff);
    c.ecx = c.eax.wrapping_mul(5);
    c.eax = g.u32(LOCATIONS)?;
    c.edx = g.u32(at(c.eax, 0x44))?;
    c.eax = g.u32(at(c.esp, 0x74))?;
    c.ecx = shl(c, c.ecx, 5);
    c.ecx = add(c, c.ecx, c.edx);
    c.esi = at(c.esp, 0x3c);
    g.call(c, NODE_MATRIX, 0x2281cc)
}

fn update_epilogue(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.esp = add(c, c.esp, 0x68);
    g.ret(c, 8)
}

/// The position transformed by the first frame at `[esp+0xc..0x3c]`, from
/// XMM1, XMM2 and XMM3 into `edi+0x74`.
fn rows_near(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    let (e, o) = (c.esp, c.edi);
    movss(c, g, 0, at(e, 0x24))?;
    movss(c, g, 4, at(e, 0x18))?;
    mul(c, 0x22824b, 0, 3)?;
    mul(c, 0x22824f, 4, 2)?;
    add_ss(c, 0x228253, 0, 4)?;
    movss(c, g, 4, at(e, 0xc))?;
    mul(c, 0x22825d, 4, 1)?;
    add_ss(c, 0x228261, 0, 4)?;
    add_m(c, 0x228265, g, 0, at(e, 0x30))?;
    movss(c, g, 4, at(e, 0x1c))?;
    store_ss(c, g, at(o, 0x74), 0)?;
    movss(c, g, 0, at(e, 0x28))?;
    mul(c, 0x22827c, 0, 3)?;
    mul(c, 0x228280, 4, 2)?;
    add_ss(c, 0x228284, 0, 4)?;
    movss(c, g, 4, at(e, 0x10))?;
    mul(c, 0x22828e, 4, 1)?;
    add_ss(c, 0x228292, 0, 4)?;
    add_m(c, 0x228296, g, 0, at(e, 0x34))?;
    store_ss(c, g, at(o, 0x78), 0)?;
    movss(c, g, 0, at(e, 0x2c))?;
    mul(c, 0x2282a7, 0, 3)?;
    movss(c, g, 3, at(e, 0x20))?;
    mul(c, 0x2282b1, 3, 2)?;
    movss(c, g, 2, at(e, 0x14))?;
    add_ss(c, 0x2282bb, 0, 3)?;
    mul(c, 0x2282bf, 2, 1)?;
    add_ss(c, 0x2282c3, 0, 2)?;
    add_m(c, 0x2282c7, g, 0, at(e, 0x38))?;
    store_ss(c, g, at(o, 0x7c), 0)
}

/// The same for the second frame, from XMM0, XMM1 and XMM2 into `edi+0x80`.
fn rows_far(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    let (e, o) = (c.esp, c.edi);
    movss(c, g, 3, at(e, 0x24))?;
    movss(c, g, 4, at(e, 0x18))?;
    mul(c, 0x228346, 3, 2)?;
    mul(c, 0x22834a, 4, 1)?;
    add_ss(c, 0x22834e, 3, 4)?;
    movss(c, g, 4, at(e, 0xc))?;
    mul(c, 0x228358, 4, 0)?;
    add_ss(c, 0x22835c, 3, 4)?;
    add_m(c, 0x228360, g, 3, at(e, 0x30))?;
    movss(c, g, 4, at(e, 0x1c))?;
    store_ss(c, g, at(o, 0x80), 3)?;
    movss(c, g, 3, at(e, 0x28))?;
    mul(c, 0x22837a, 3, 2)?;
    mul(c, 0x22837e, 4, 1)?;
    add_ss(c, 0x228382, 3, 4)?;
    movss(c, g, 4, at(e, 0x10))?;
    mul(c, 0x22838c, 4, 0)?;
    add_ss(c, 0x228390, 3, 4)?;
    add_m(c, 0x228394, g, 3, at(e, 0x34))?;
    store_ss(c, g, at(o, 0x84), 3)?;
    movss(c, g, 3, at(e, 0x2c))?;
    mul(c, 0x2283a8, 3, 2)?;
    movss(c, g, 2, at(e, 0x20))?;
    mul(c, 0x2283b2, 2, 1)?;
    movss(c, g, 1, at(e, 0x14))?;
    add_ss(c, 0x2283bc, 3, 2)?;
    mul(c, 0x2283c0, 1, 0)?;
    add_ss(c, 0x2283c4, 3, 1)?;
    add_m(c, 0x2283c8, g, 3, at(e, 0x38))?;
    store_ss(c, g, at(o, 0x88), 3)
}

fn load_point(c: &mut CpuAbi, g: &Guest, registers: [usize; 3]) -> Fault {
    for (r, offset) in registers.into_iter().zip([0x68, 0x6c, 0x70]) {
        movss(c, g, r, at(c.edi, offset))?;
    }
    Ok(())
}

fn update_location_resume(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    match pc {
        0x2281cc => {
            let kind = word(g, at(c.edi, 0x9c))?;
            cmp16(c, kind, 0xffff);
            if !equal(c) {
                c.ecx = g.u32(at(c.esp, 0x64))?;
                c.edx = g.u32(at(c.esp, 0x68))?;
                c.eax = g.u32(at(c.esp, 0x6c))?;
                c.edi = add(c, c.edi, 0x68);
                g.set_u32(c.edi, c.ecx)?;
                g.set_u32(at(c.edi, 4), c.edx)?;
                g.set_u32(at(c.edi, 8), c.eax)?;
                return update_epilogue(c, g);
            }
            c.eax = at(c.esp, 8);
            c.ecx = at(c.esp, 0x3c);
            g.call(c, INVERT_TRANSFORM, 0x228202)
        }
        0x228202 => {
            movss(c, g, 0, at(c.esp, 8))?;
            ucomiss_m(c, 0x228208, g, 0, ONE)?;
            load_point(c, g, [1, 2, 3])?;
            if !lahf_parity(c) {
                movaps(c, 4, 0);
                mul(c, 0x228227, 4, 1)?;
                movaps(c, 1, 4);
                movaps(c, 4, 0);
                mul(c, 0x228231, 4, 2)?;
                mul(c, 0x228235, 0, 3)?;
                movaps(c, 2, 4);
                movaps(c, 3, 0);
            }
            rows_near(c, g)?;
            c.eax = g.u32(at(c.edi, 0x28))?;
            cmp(c, c.eax, u32::MAX);
            if equal(c) {
                return update_epilogue(c, g);
            }
            c.edx = g.u32(LOCATIONS)?;
            c.esi = g.u32(at(c.edx, 0x44))?;
            c.eax = and(c, c.eax, 0xffff);
            c.ecx = c.eax.wrapping_mul(5);
            c.eax = g.u32(at(c.esp, 0x78))?;
            c.ecx = shl(c, c.ecx, 5);
            c.ecx = add(c, c.ecx, c.esi);
            c.esi = at(c.esp, 0x3c);
            g.call(c, NODE_MATRIX, 0x228301)
        }
        0x228301 => {
            c.eax = at(c.esp, 8);
            c.ecx = c.esi;
            g.call(c, INVERT_TRANSFORM, 0x22830c)
        }
        _ => {
            movss(c, g, 3, at(c.esp, 8))?;
            ucomiss_m(c, 0x228312, g, 3, ONE)?;
            load_point(c, g, [0, 1, 2])?;
            if !lahf_parity(c) {
                mul(c, 0x22832e, 0, 3)?;
                mul(c, 0x228332, 1, 3)?;
                mul(c, 0x228336, 2, 3)?;
            }
            rows_far(c, g)?;
            update_epilogue(c, g)
        }
    }
}

/// `0x2283e0`: whether the first effect's scale vector is the longer one.
fn scale_longer(c: &mut CpuAbi, g: &mut Guest) -> Step {
    push(c, g, c.edi)?;
    c.edi = c.eax;
    set8(&mut c.eax, 0);
    logic_flags(c, 0);
    cmp(c, c.ecx, u32::MAX);
    if !equal(c) {
        c.eax = g.u32(LOCATIONS)?;
        c.edx = g.u32(at(c.eax, 0x44))?;
        c.eax = g.u32(OBJECTS)?;
        c.ecx = and(c, c.ecx, 0xffff);
        c.ecx = c.ecx.wrapping_mul(5);
        c.ecx = shl(c, c.ecx, 5);
        push(c, g, c.esi)?;
        c.esi = g.u32(at(c.eax, 0x44))?;
        c.eax = g.u32(at(c.ecx, c.edx.wrapping_add(8)))?;
        c.edi = and(c, c.edi, 0xffff);
        c.eax = and(c, c.eax, 0xffff);
        c.ecx = c.edi;
        c.ecx = c.ecx.wrapping_mul(5);
        c.ecx = shl(c, c.ecx, 5);
        c.ecx = g.u32(at(c.ecx, c.edx.wrapping_add(8)))?;
        c.eax = c.eax.wrapping_mul(3);
        c.eax = g.u32(at(c.esi, c.eax.wrapping_mul(4).wrapping_add(8)))?;
        movss(c, g, 2, at(c.eax, 0x88))?;
        movss(c, g, 1, at(c.eax, 0x8c))?;
        movss(c, g, 0, at(c.eax, 0x90))?;
        c.eax = add(c, c.eax, 0x88);
        c.ecx = and(c, c.ecx, 0xffff);
        movaps(c, 6, 2);
        mul(c, 0x228453, 6, 2)?;
        movaps(c, 2, 1);
        mul(c, 0x22845a, 2, 1)?;
        c.edx = c.ecx.wrapping_mul(3);
        c.ecx = g.u32(at(c.esi, c.edx.wrapping_mul(4).wrapping_add(8)))?;
        movss(c, g, 4, at(c.ecx, 0x8c))?;
        movss(c, g, 5, at(c.ecx, 0x88))?;
        movss(c, g, 3, at(c.ecx, 0x90))?;
        movaps(c, 1, 0);
        mul(c, 0x228480, 1, 0)?;
        c.ecx = add(c, c.ecx, 0x88);
        add_ss(c, 0x22848a, 6, 2)?;
        add_ss(c, 0x22848e, 6, 1)?;
        movaps(c, 0, 5);
        mul(c, 0x228495, 0, 5)?;
        movaps(c, 1, 4);
        mul(c, 0x22849c, 1, 4)?;
        add_ss(c, 0x2284a0, 0, 1)?;
        movaps(c, 1, 3);
        mul(c, 0x2284a7, 1, 3)?;
        add_ss(c, 0x2284ab, 0, 1)?;
        let second = low_ss(c, 0);
        comiss(c, 0x2284af, 6, second)?;
        c.esi = pop(c, g)?;
        if above(c) {
            set8(&mut c.eax, 1);
        } else {
            set8(&mut c.eax, 0);
            logic_flags(c, 0);
        }
    }
    c.edi = pop(c, g)?;
    g.ret(c, 0)
}

/// `0x229430`: keep the entry's strongest recent value of XMM0.
fn keep_strongest(c: &mut CpuAbi, g: &mut Guest) -> Step {
    set8(&mut c.eax, byte(g, at(c.ecx, 0x11))?);
    c.esp = sub(c, c.esp, 8);
    test8(c, c.eax);
    let mut take = true;
    if !equal(c) {
        comiss_m(c, 0x22943a, g, 0, at(c.ecx, 0x18))?;
        take = above(c);
    }
    if take {
        take = expired_or_stronger(c, g)?;
    }
    if take {
        g.write(at(c.ecx, 0x11), [1])?;
        store_ss(c, g, at(c.ecx, 0x18), 0)?;
    }
    c.esp = add(c, c.esp, 8);
    g.ret(c, 0)
}

fn expired_or_stronger(c: &mut CpuAbi, g: &mut Guest) -> Fault<bool> {
    let stamp = g.u32(at(c.ecx, 0x94))?;
    cmp(c, stamp, u32::MAX);
    if equal(c) {
        return Ok(true);
    }
    c.edx = g.u32(GAME_TIME)?;
    c.eax = g.u32(at(c.edx, 8))?;
    c.edx = sx16(word(g, at(c.edx, 2))?);
    sse(c, 0x229456, SseOp::Cvtsi2ss, 1, c.edx)?;
    mul_m(c, 0x22945a, g, 1, 0x45dc5c)?;
    store_ss(c, g, c.esp, 1)?;
    x87(c, g, 0x229467, &[0xd9, 0x04, 0x24], c.esp)?;
    x87(c, g, 0x22946a, &[0xdb, 0x5c, 0x24, 0x04], at(c.esp, 4))?;
    let stamp = g.u32(at(c.ecx, 0x94))?;
    c.eax = sub(c, c.eax, stamp);
    let life = g.u32(at(c.esp, 4))?;
    cmp(c, c.eax, life);
    if !equal(c) && !less(c) {
        return Ok(true);
    }
    movss(c, g, 1, at(c.ecx, 0x98))?;
    mul_m(c, 0x229482, g, 1, 0x45dff0)?;
    let faded = low_ss(c, 1);
    comiss(c, 0x22948a, 0, faded)?;
    Ok(above(c))
}

/// `0x22a0e0`: whether any of the four handles is set.
fn any_handle(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edx = g.u32(at(c.eax, 0x30))?;
    c.ecx = u32::MAX;
    logic_flags(c, c.ecx);
    cmp(c, c.edx, c.ecx);
    let mut unset = equal(c);
    for offset in [0x34, 0x38, 0x3c] {
        if unset {
            let value = g.u32(at(c.eax, offset))?;
            cmp(c, value, c.ecx);
            unset = equal(c);
        }
    }
    c.eax = if unset { zero(c) } else { 1 };
    g.ret(c, 0)
}

/// `0x22a440`: a location record at EAX from EDX, ECX and two arguments.
fn location_from_frame(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.xmm[0] = [0; 16];
    push(c, g, c.ebx)?;
    push(c, g, c.esi)?;
    c.esi = at(c.edx, 0x28);
    c.ebx = g.u32(c.esi)?;
    push(c, g, c.edi)?;
    c.edi = at(c.eax, 0x5c);
    g.set_u32(c.edi, c.ebx)?;
    c.ebx = g.u32(at(c.esi, 4))?;
    g.set_u32(at(c.edi, 4), c.ebx)?;
    c.esi = g.u32(at(c.esi, 8))?;
    g.set_u32(at(c.edi, 8), c.esi)?;
    c.edx = add(c, c.edx, 0x1c);
    c.edi = g.u32(c.edx)?;
    c.esi = at(c.eax, 0x68);
    g.set_u32(c.esi, c.edi)?;
    c.edi = g.u32(at(c.edx, 4))?;
    g.set_u32(at(c.esi, 4), c.edi)?;
    c.edx = g.u32(at(c.edx, 8))?;
    g.set_u32(at(c.esi, 8), c.edx)?;
    store_ss(c, g, at(c.eax, 0x40), 0)?;
    movss(c, g, 0, at(c.esp, 0x10))?;
    store_ss(c, g, at(c.eax, 0x44), 0)?;
    c.esi = g.u32(c.ecx)?;
    c.edx = at(c.eax, 0x50);
    g.set_u32(c.edx, c.esi)?;
    c.esi = g.u32(at(c.ecx, 4))?;
    g.set_u32(at(c.edx, 4), c.esi)?;
    c.ecx = g.u32(at(c.ecx, 8))?;
    c.edi = pop(c, g)?;
    g.set_u32(at(c.edx, 8), c.ecx)?;
    set8(&mut c.edx, byte(g, at(c.esp, 0x10))?);
    c.esi = pop(c, g)?;
    g.write(at(c.eax, 0xf), [c.edx as u8])?;
    c.ebx = pop(c, g)?;
    g.ret(c, 8)
}

// ---- light and sound origin ----

/// `0x22a110`: the origin, lighting and fade of an entry, from its object or
/// its own point.
fn origin(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 0x94);
    c.edx = g.u32(LOCATIONS)?;
    push(c, g, c.ebx)?;
    c.ebx = g.u32(OBJECTS)?;
    c.ebx = g.u32(at(c.ebx, 0x44))?;
    push(c, g, c.ebp)?;
    c.ebp = g.u32(at(c.esp, 0xa4))?;
    push(c, g, c.esi)?;
    c.esi = g.u32(at(c.esp, 0xa4))?;
    c.eax = g.u32(at(c.esi, 0x24))?;
    c.eax = and(c, c.eax, 0xffff);
    push(c, g, c.edi)?;
    c.edi = c.eax.wrapping_mul(5);
    c.eax = g.u32(at(c.edx, 0x44))?;
    c.edi = shl(c, c.edi, 5);
    c.ecx = g.u32(at(c.edi, c.eax.wrapping_add(8)))?;
    c.edi = add(c, c.edi, c.eax);
    c.eax = c.ecx;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = c.eax.wrapping_mul(3);
    c.eax = g.u32(at(c.ebx, c.eax.wrapping_mul(4).wrapping_add(8)))?;
    g.set_u32(at(c.esp, 0x30), c.eax)?;
    let kind = byte(g, at(c.esi, 0x1d))?;
    sub_flags(c, kind, 3, 8);
    let fade = if equal(c) { 0x48 } else { 0x4c };
    movss(c, g, 0, at(c.esi, fade))?;
    set8(&mut c.eax, byte(g, at(c.esi, 0xe))?);
    test8(c, c.eax);
    let attached = !equal(c);
    store_ss(c, g, at(c.esp, 0x14), 0)?;
    if attached {
        push(c, g, 1)?;
        push(c, g, 0x0600_05bd)?;
        push(c, g, c.ecx)?;
        set8(&mut c.ecx, 0);
        logic_flags(c, 0);
        c.ebx = at(c.esp, 0x40);
        return g.call(c, MARKER_POINT, 0x22a196);
    }
    c.eax = at(c.esi, 0x68);
    c.ebx = g.u32(c.eax)?;
    c.ecx = c.ebp;
    g.set_u32(c.ecx, c.ebx)?;
    c.ebx = g.u32(at(c.eax, 4))?;
    g.set_u32(at(c.ecx, 4), c.ebx)?;
    c.eax = g.u32(at(c.eax, 8))?;
    g.set_u32(at(c.ecx, 8), c.eax)?;
    let count = word(g, at(c.esi, 8))?;
    cmp16(c, count, 0);
    if equal(c) || less(c) {
        return lighting(c, g);
    }
    let parent = g.u32(at(c.esi, 0x28))?;
    cmp(c, parent, u32::MAX);
    if equal(c) {
        return single_node(c, g);
    }
    c.eax = g.u32(at(c.esi, 0x24))?;
    c.ecx = g.u32(at(c.edx, 0x44))?;
    c.eax = and(c, c.eax, 0xffff);
    c.esi = c.eax.wrapping_mul(5);
    set8(&mut c.eax, byte(g, at(c.edi, 0x1c))?);
    c.esi = shl(c, c.esi, 5);
    set8(&mut c.ebx, 0);
    logic_flags(c, 0);
    c.esi = add(c, c.esi, c.ecx);
    sub_flags(c, c.eax & 0xff, 3, 8);
    let deep = !equal(c) && !less(c);
    g.write(at(c.esp, 0x13), [c.ebx as u8])?;
    if deep {
        return second_node(c, g);
    }
    c.ecx = c.edi;
    g.call(c, NODE_INDEX, 0x22a279)
}

/// `0x22a1ce`: the lighting at the entry.
fn lighting(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = at(c.esi, 0x50);
    g.call(c, OBJECT_LIGHTING, 0x22a1d6)
}

/// `0x22a2d5`: the parent's node, when it has one.
fn second_node(c: &mut CpuAbi, g: &mut Guest) -> Step {
    let depth = byte(g, at(c.esi, 0x1c))?;
    sub_flags(c, depth, 3, 8);
    if !equal(c) && !less(c) {
        return midpoint_fallback(c, g);
    }
    c.ecx = c.esi;
    g.call(c, NODE_INDEX, 0x22a2e2)
}

fn midpoint_fallback(c: &mut CpuAbi, g: &mut Guest) -> Step {
    movss(c, g, 0, at(c.esp, 0x2c))?;
    movss(c, g, 1, at(c.esp, 0x28))?;
    movss(c, g, 2, at(c.esp, 0x24))?;
    midpoint(c, g)
}

/// `0x22a355`: halfway between the two nodes, when both were found.
fn midpoint(c: &mut CpuAbi, g: &mut Guest) -> Step {
    test8(c, c.ebx);
    if !equal(c) {
        set8(&mut c.eax, byte(g, at(c.esp, 0x13))?);
        test8(c, c.eax);
        if !equal(c) {
            movss(c, g, 3, HALF)?;
            add_m(c, 0x22a371, g, 2, at(c.esp, 0x18))?;
            add_m(c, 0x22a377, g, 1, at(c.esp, 0x1c))?;
            add_m(c, 0x22a37d, g, 0, at(c.esp, 0x20))?;
            mul(c, 0x22a383, 2, 3)?;
            mul(c, 0x22a387, 1, 3)?;
            mul(c, 0x22a38b, 0, 3)?;
            store_ss(c, g, c.ebp, 2)?;
            store_ss(c, g, at(c.ebp, 4), 1)?;
            store_ss(c, g, at(c.ebp, 8), 0)?;
        }
    }
    after_attached(c, g)
}

/// `0x22a1c7`.
fn after_attached(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esi = g.u32(at(c.esp, 0xa8))?;
    lighting(c, g)
}

/// `0x22a3a3`: an entry without a parent takes its node's position.
fn single_node(c: &mut CpuAbi, g: &mut Guest) -> Step {
    let depth = byte(g, at(c.edi, 0x1c))?;
    sub_flags(c, depth, 3, 8);
    if !equal(c) && !less(c) {
        return lighting(c, g);
    }
    c.ecx = c.edi;
    g.call(c, NODE_INDEX, 0x22a3b4)
}

fn origin_resume(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    match pc {
        0x22a196 => {
            cmp16(c, c.eax, 1);
            if !equal(c) {
                c.eax = g.u32(at(c.edi, 8))?;
                c.esi = c.ebp;
                return g.call(c, OBJECT_CENTER, 0x22a1c7);
            }
            c.edx = g.u32(at(c.esp, 0x94))?;
            c.eax = g.u32(at(c.esp, 0x98))?;
            c.ecx = c.ebp;
            g.set_u32(c.ecx, c.edx)?;
            c.edx = g.u32(at(c.esp, 0x9c))?;
            g.set_u32(at(c.ecx, 4), c.eax)?;
            g.set_u32(at(c.ecx, 8), c.edx)?;
            lighting(c, g)
        }
        0x22a1c7 => after_attached(c, g),
        0x22a1d6 => finish_origin(c, g),
        0x22a279 | 0x22a2e2 | 0x22a3b4 => {
            cmp16(c, c.eax, 0xffff);
            let found = !equal(c);
            match pc {
                0x22a279 if found => {
                    c.ecx = c.edi;
                    g.call(c, NODE_INDEX, 0x22a286)
                }
                0x22a279 => second_node(c, g),
                0x22a2e2 if found => {
                    c.ecx = c.esi;
                    g.call(c, NODE_INDEX, 0x22a2ef)
                }
                0x22a2e2 => midpoint_fallback(c, g),
                _ if found => {
                    c.ecx = c.edi;
                    g.call(c, NODE_INDEX, 0x22a3c5)
                }
                _ => lighting(c, g),
            }
        }
        0x22a286 => {
            c.edx = g.u32(at(c.edi, 0x70))?;
            c.eax = sx16(c.eax);
            c.ecx = c.eax.wrapping_mul(3);
            c.ecx = shl(c, c.ecx, 5);
            c.eax = g.u32(at(c.ecx, c.edx.wrapping_add(0x40)))?;
            c.eax = g.u32(at(c.eax, 0x3c))?;
            movss(c, g, 0, at(c.eax, 0x70))?;
            c.eax = add(c, c.eax, 0x70);
            store_ss(c, g, at(c.esp, 0x18), 0)?;
            movss(c, g, 0, at(c.eax, 4))?;
            c.edx = g.u32(at(c.esp, 0x18))?;
            store_ss(c, g, at(c.esp, 0x1c), 0)?;
            movss(c, g, 0, at(c.eax, 8))?;
            c.eax = g.u32(at(c.esp, 0x1c))?;
            c.ecx = c.ebp;
            g.set_u32(c.ecx, c.edx)?;
            store_ss(c, g, at(c.esp, 0x20), 0)?;
            c.edx = g.u32(at(c.esp, 0x20))?;
            g.set_u32(at(c.ecx, 4), c.eax)?;
            g.set_u32(at(c.ecx, 8), c.edx)?;
            set8(&mut c.ebx, 1);
            second_node(c, g)
        }
        0x22a2ef => {
            c.ecx = g.u32(at(c.esi, 0x70))?;
            c.eax = sx16(c.eax);
            c.eax = c.eax.wrapping_mul(3);
            c.eax = shl(c, c.eax, 5);
            c.edx = g.u32(at(c.eax, c.ecx.wrapping_add(0x40)))?;
            c.eax = g.u32(at(c.edx, 0x3c))?;
            movss(c, g, 2, at(c.eax, 0x70))?;
            movss(c, g, 1, at(c.eax, 0x74))?;
            movss(c, g, 0, at(c.eax, 0x78))?;
            c.eax = add(c, c.eax, 0x70);
            store_ss(c, g, at(c.esp, 0x24), 2)?;
            c.ecx = g.u32(at(c.esp, 0x24))?;
            c.eax = c.ebp;
            g.set_u32(c.eax, c.ecx)?;
            store_ss(c, g, at(c.esp, 0x28), 1)?;
            c.edx = g.u32(at(c.esp, 0x28))?;
            store_ss(c, g, at(c.esp, 0x2c), 0)?;
            c.ecx = g.u32(at(c.esp, 0x2c))?;
            g.set_u32(at(c.eax, 4), c.edx)?;
            g.set_u32(at(c.eax, 8), c.ecx)?;
            g.write(at(c.esp, 0x13), [1])?;
            midpoint(c, g)
        }
        _ => {
            // `0x22a3c5`.
            c.eax = sx16(c.eax);
            c.edx = c.eax.wrapping_mul(3);
            c.eax = g.u32(at(c.edi, 0x70))?;
            c.edx = shl(c, c.edx, 5);
            c.ecx = g.u32(at(c.edx, c.eax.wrapping_add(0x40)))?;
            c.eax = g.u32(at(c.ecx, 0x3c))?;
            c.edx = g.u32(at(c.eax, 0x70))?;
            movss(c, g, 0, at(c.eax, 0x78))?;
            movss(c, g, 1, at(c.eax, 0x74))?;
            c.eax = add(c, c.eax, 0x70);
            g.set_u32(c.ebp, c.edx)?;
            store_ss(c, g, at(c.ebp, 4), 1)?;
            store_ss(c, g, at(c.ebp, 8), 0)?;
            lighting(c, g)
        }
    }
}

fn finish_origin(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = g.u32(0x4687a4)?;
    c.xmm[0] = [0; 16];
    movss(c, g, 1, at(c.esp, 0x14))?;
    let fade = low_ss(c, 1);
    comiss(c, 0x22a1e5, 0, fade)?;
    g.set_u32(at(c.ebp, 0xc), c.eax)?;
    c.edx = g.u32(c.ecx)?;
    c.eax = at(c.ebp, 0x10);
    g.set_u32(c.eax, c.edx)?;
    c.edx = g.u32(at(c.ecx, 4))?;
    g.set_u32(at(c.eax, 4), c.edx)?;
    c.ecx = g.u32(at(c.ecx, 8))?;
    g.set_u32(at(c.eax, 8), c.ecx)?;
    c.eax = g.u32(at(c.esp, 0x30))?;
    c.edx = g.u32(at(c.eax, 0x28))?;
    c.edi = pop(c, g)?;
    g.set_u32(at(c.ebp, 0x1c), c.edx)?;
    c.eax = g.u32(at(c.eax, 0x2c))?;
    c.esi = pop(c, g)?;
    g.set_u32(at(c.ebp, 0x20), c.eax)?;
    c.ebp = pop(c, g)?;
    c.ebx = pop(c, g)?;
    if above(c) {
        c.ecx = g.u32(at(c.esp, 0xa0))?;
        store_ss(c, g, c.ecx, 0)?;
    } else {
        movss(c, g, 0, ONE)?;
        let one = low_ss(c, 0);
        comiss(c, 0x22a402, 1, one)?;
        if above(c) {
            c.edx = g.u32(at(c.esp, 0xa0))?;
            store_ss(c, g, c.edx, 0)?;
        } else {
            c.eax = g.u32(at(c.esp, 0xa0))?;
            movaps(c, 0, 1);
            store_ss(c, g, c.eax, 0)?;
        }
    }
    c.esp = add(c, c.esp, 0x94);
    g.ret(c, 0xc)
}

const SITES: &[Site] = &[
    leaf(0x176330, 108, 0x6085d340, creation_from_point),
    leaf(0x176a50, 117, 0x715e29f3, tracer_parameters),
    calls(
        0x178020,
        64,
        0x7c918c7b,
        location_mode,
        &[0x178038, 0x178047],
        &[PLACEMENT_QUERY],
        location_mode_resume,
    ),
    leaf(0x178240, 91, 0xb2d12715, set_placement),
    calls(
        0x17aec0,
        105,
        0x9c98432a,
        node_placement,
        &[0x17aee8],
        &[APPLY_PLACEMENT],
        node_placement_resume,
    ),
    calls(
        0x17af30,
        80,
        0xd7b8d7ac,
        placement_record,
        &[0x17af64, 0x17af7b],
        &[COPY_PLACEMENT, 0x17aec0],
        placement_record_resume,
    ),
    leaf(0x227390, 51, 0x6250386f, trim_stack),
    calls(
        0x2274f0,
        268,
        0x29b44474,
        request_matches,
        &[0x227549, 0x2275e8],
        &[PLACEMENT_MATCH, SAME_CLUSTER_AREA],
        request_matches_resume,
    ),
    leaf(0x227600, 51, 0x8c4b7e41, same_pair),
    calls(
        0x227640,
        141,
        0xb5b98f70,
        placements_match,
        &[0x2276a7],
        &[PLACEMENT_PAIR],
        placements_match_resume,
    ),
    leaf(0x2276d0, 224, 0xe2b00142, areas_marked),
    calls(
        0x227810,
        370,
        0x71b2c065,
        surface_frame,
        &[0x227922, 0x22797c],
        &[NORMALIZE],
        surface_frame_resume,
    ),
    calls(
        0x227990,
        339,
        0x6d7ce272,
        choose_permutation,
        &[0x227a09],
        &[DECAL_PERMUTATION],
        permutation_resume,
    ),
    calls(
        0x2281a0,
        574,
        0x7c802097,
        update_location,
        &[0x2281cc, 0x228202, 0x228301, 0x22830c],
        &[NODE_MATRIX, INVERT_TRANSFORM],
        update_location_resume,
    ),
    leaf(0x2283e0, 221, 0xf3fd2b0b, scale_longer),
    leaf(0x229430, 108, 0xb1120449, keep_strongest),
    leaf(0x22a0e0, 34, 0xc3e1b142, any_handle),
    calls(
        0x22a110,
        802,
        0x85b1b5fa,
        origin,
        &[
            0x22a196, 0x22a1c7, 0x22a1d6, 0x22a279, 0x22a286, 0x22a2e2, 0x22a2ef, 0x22a3b4,
            0x22a3c5,
        ],
        &[MARKER_POINT, OBJECT_CENTER, OBJECT_LIGHTING, NODE_INDEX],
        origin_resume,
    ),
    leaf(0x22a440, 98, 0x2f1005bb, location_from_frame),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

/// The callees the lift must keep. `0x17aec0`, `0x227600`, `0x227640` and
/// `0x2276d0` are entries too.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    SITES.iter().flat_map(|s| s.targets.iter().copied())
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown effect runtime routine at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.pcs.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate effect runtime routine or resume at {entry:#x}"
        );
        ensure!(
            fnv32(x.bytes_at(entry, site.len)?) == site.hash,
            "unexpected effect runtime routine at {entry:#x}"
        );
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            let step = (site.run)(cpu, &mut ctx.memory());
            finish(cpu, ctx, step)
        });
        if !site.pcs.is_empty() {
            dispatch.implement_resumes(entry, site.pcs, move |cpu, ctx, pc| {
                let step = (site.resume)(pc, cpu, &mut ctx.memory());
                finish(cpu, ctx, step)
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
