//! `SIM_MOPP_RAY` `0x3009e0`: the float MOPP ray interpreter, answered
//! standalone for every caller (the setup `0x00301800`'s, the wrapper
//! `0x00301720`'s and its own nested calls). The body replays the
//! instructions handler for handler: registers, EFLAGS, the x87 stack and
//! its instruction and data pointers, the packed SSE registers, and every
//! stack store of the interpreter's 0x1c0-byte level, so a nested call
//! sees the frame the original builds. The x87 work runs on `x87::abi`
//! under the guest's control word, the packed SSE work on `simd` (or the
//! host lanes where they give the same bits), in the original's operand
//! order.
//!
//! ```text
//! entry   esp -> ret | state | program | segment      ecx = VM
//! level   push ebp; ebp = esp; esp = (esp & ~15) - 0x194; push ebx, esi, edi
//! locals  +0x14 scratch   +0x18 end / end_high   +0x1c high   +0x20 low
//!         +0x24 first offset   +0x28 VM   +0x2c start_high   +0x30 end_low
//!         +0x34 start_low   +0x3c axis   +0x40.. the local frame
//!         +0x5c property   +0x60.. the child's body   +0x80 clipped segment
//!         +0xa0 the collection's child buffer
//! ```
//!
//! The registers: `ebx` the frame (state), `esi` the program counter,
//! `edi` the segment. The dispatch reads the class byte at `0x3016a8` and
//! the handler address at `0x301628` from the guest, as the original does.
//!
//! Every call the body makes is a call transfer resumed at its retail
//! site ([`SITES`]): the nested interpreter (itself, answered by this
//! port), the optional filter (VM `+0x44`, vtable slot 0), the collection's
//! child method (slot `+0x34`), and the child's ray method (slot `+0x20`
//! with an output record, `+0x24` without). The last three are targets
//! only the guest's tables name; they stay guest code.
//!
//! An opcode the original reports and faults on (a byte past `0x6b` or a
//! class the table sends to `0x300d86`) is `unimplemented!` by name: the
//! original calls the error object and writes address 0.
use crate::glue::{Memory, add_flags, at, call, logic_flags, pop, push, ret, sub_flags, supported};
use sim_collision::layout;
use runtime::{CpuAbi, GuestFault, TransferAbi};
use sim_core::lanes::{self, Op};
use x87::abi::{self as fp, arith_op, src_kind};

type Vec4 = [u32; 4];
type Res<T> = std::result::Result<T, GuestFault>;

/// After the low child of a rising split returned.
const AFTER_LOW: u32 = 0x0030_0e9d;
/// After the high child of a falling split returned.
const AFTER_HIGH: u32 = 0x0030_0ff2;
/// After the optional filter returned.
const AFTER_FILTER: u32 = 0x0030_1587;
/// After the collection's child method returned.
const AFTER_CHILD: u32 = 0x0030_15a7;
/// After the child's ray method with an output record returned.
const AFTER_OUTPUT: u32 = 0x0030_15c3;
/// After the child's ray method with the collector returned.
const AFTER_SHAPE: u32 = 0x0030_1609;

/// The retail PC after each call the body makes: the sites the hook
/// resumes at.
pub const SITES: &[u32] = &[
    AFTER_LOW,
    AFTER_HIGH,
    AFTER_FILTER,
    AFTER_CHILD,
    AFTER_OUTPUT,
    AFTER_SHAPE,
];

/// The opcode to handler-class byte table, and the class to handler
/// address table, in the image.
const CLASSES: u32 = 0x0030_16a8;
const TABLE: u32 = 0x0030_1628;
/// The immediate of `mov dword ptr [esp+3Ch], 3E7h`.
const AXIS: u32 = 0x3e7;
/// The interpreter's entry, `SIM_MOPP_RAY`.
const SIM_MOPP_RAY_BASE: u32 = 0x0030_09e0;

/// The handler addresses the table holds.
mod handler {
    pub const EXIT: u32 = 0x0030_161f;
    pub const RESCALE: u32 = 0x0030_12da;
    pub const SKIP_1: u32 = 0x0030_1298;
    pub const SKIP_2: u32 = 0x0030_12a5;
    pub const SKIP_3: u32 = 0x0030_12bb;
    pub const KEY_1: u32 = 0x0030_13a7;
    pub const KEY_2: u32 = 0x0030_13e7;
    pub const KEY_4: u32 = 0x0030_1430;
    pub const SPLIT: &[u32] = &[
        0x0030_0d0b, 0x0030_0a1e, 0x0030_0a53, 0x0030_0a92, 0x0030_0ac6, 0x0030_0b04,
        0x0030_0b38, 0x0030_0b76, 0x0030_0bb2, 0x0030_0bf4, 0x0030_0c36, 0x0030_0c7c,
        0x0030_0cba,
    ];
    pub const BOUND: u32 = 0x0030_114b;
    pub const BOUND_WIDE: u32 = 0x0030_10ed;
    pub const KEY_OPERAND: u32 = 0x0030_1562;
    pub const TERMINAL_1: u32 = 0x0030_1513;
    pub const TERMINAL_2: u32 = 0x0030_1519;
    pub const TERMINAL_3: u32 = 0x0030_1528;
    pub const TERMINAL_4: u32 = 0x0030_1540;
    pub const PROPERTY_1: u32 = 0x0030_148b;
    pub const PROPERTY_2: u32 = 0x0030_149b;
    pub const PROPERTY_4: u32 = 0x0030_14b4;
    pub const ERROR: u32 = 0x0030_0d86;
}

const POP_ENDPOINT: u32 = 0x0030_0d70;
const REJECT_BOUND: u32 = 0x0030_161d;
const STORE_SCALE: u32 = 0x0030_138c;
const UNIT_VECTOR: u32 = layout::mopp_ray::UNIT;
const ZERO: u32 = layout::ZERO;
const ONE: u32 = layout::ONE;

/// How a handler ends: the back-edge (`0x300d72`), the shared return
/// (`0x30161f`), or a transfer to a callee.
enum Next {
    Back,
    Exit,
    Transfer(TransferAbi),
}

type Step = Res<Next>;

// ---------------------------------------------------------------- SSE

fn unpack(bits: u128) -> Vec4 {
    std::array::from_fn(|i| (bits >> (32 * i)) as u32)
}

fn pack(v: Vec4) -> u128 {
    v.into_iter()
        .rev()
        .fold(0, |bits, x| (bits << 32) | u128::from(x))
}

fn xmm(c: &CpuAbi, i: usize) -> Vec4 {
    unpack(u128::from_le_bytes(c.xmm[i]))
}

fn put_xmm(c: &mut CpuAbi, i: usize, v: Vec4) {
    c.xmm[i] = pack(v).to_le_bytes();
}

/// One packed operation: the host lanes where their bits equal the model's
/// (`sim_core::lanes`), `simd` otherwise. Masked exceptions only: the
/// entry checks the environment.
fn vector(c: &mut CpuAbi, kind: Op, a: Vec4, b: Vec4) -> Vec4 {
    if c.mxcsr & 0x6020 == 0x20 {
        if lanes::enabled() {
            if lanes::ordinary(a, b) {
                return lanes::binary32(kind, a, b);
            }
        } else if lanes::scalar::ordinary(a, b) {
            return lanes::scalar::binary32(kind, a, b);
        }
    }
    let (a, b) = (pack(a), pack(b));
    unpack(
        match kind {
            Op::Add => simd::addps(&mut c.mxcsr, a, b),
            Op::Sub => simd::subps(&mut c.mxcsr, a, b),
            Op::Mul => simd::mulps(&mut c.mxcsr, a, b),
        }
        .expect("masked SSE exceptions"),
    )
}

/// `op xmm_d, xmm_s`.
fn packed(c: &mut CpuAbi, kind: Op, d: usize, s: usize) {
    let r = vector(c, kind, xmm(c, d), xmm(c, s));
    put_xmm(c, d, r);
}

fn addps(c: &mut CpuAbi, d: usize, s: usize) {
    packed(c, Op::Add, d, s);
}
fn subps(c: &mut CpuAbi, d: usize, s: usize) {
    packed(c, Op::Sub, d, s);
}
fn mulps(c: &mut CpuAbi, d: usize, s: usize) {
    packed(c, Op::Mul, d, s);
}

/// `shufps xmm_d, xmm_s, 0`.
fn shufps0(c: &mut CpuAbi, d: usize, s: usize) {
    let (a, b) = (xmm(c, d)[0], xmm(c, s)[0]);
    put_xmm(c, d, [a, a, b, b]);
}

/// `movaps xmm_i, [addr]`.
fn movaps(c: &mut CpuAbi, g: &impl Memory, i: usize, addr: u32) -> Res<()> {
    let v = aligned(g, addr)?;
    put_xmm(c, i, v);
    Ok(())
}

/// `movss xmm_i, [addr]`: the upper lanes clear.
fn movss(c: &mut CpuAbi, g: &impl Memory, i: usize, addr: u32) -> Res<()> {
    put_xmm(c, i, [g.u32(addr)?, 0, 0, 0]);
    Ok(())
}

fn aligned(g: &impl Memory, addr: u32) -> Res<Vec4> {
    let mut bytes = [0; 16];
    g.read_bytes(addr, &mut bytes, 16)?;
    Ok(unpack(u128::from_le_bytes(bytes)))
}

fn store_vec(g: &mut impl Memory, addr: u32, v: Vec4) -> Res<()> {
    g.write_bytes(addr, &pack(v).to_le_bytes(), 16)
}

/// `movaps [addr], xmm_i`.
fn store_xmm(c: &CpuAbi, g: &mut impl Memory, addr: u32, i: usize) -> Res<()> {
    store_vec(g, addr, xmm(c, i))
}

// ---------------------------------------------------------------- flags

/// `test r8, r8` (and `test ah, imm`): SF, ZF, PF from the byte.
fn test_byte(c: &mut CpuAbi, v: u8) {
    logic_flags(c, i32::from(v as i8) as u32);
}

// ---------------------------------------------------------------- x87

fn load_fpu(c: &CpuAbi) -> fp::X87Abi {
    fp::X87Abi {
        st: c.x87.st,
        control: c.x87.control,
        status: c.x87.status,
        tag: c.x87.tag,
        ..Default::default()
    }
}

fn finish_fpu(c: &mut CpuAbi, g: &impl Memory, x: &fp::X87Abi, pc: u32, data: u32) -> Res<()> {
    c.x87.st = x.st;
    c.x87.status = x.status;
    c.x87.tag = x.tag;
    c.x87.instruction_pointer = pc;
    c.x87.opcode = g.u16(pc)?.swap_bytes() & 0x7ff;
    c.x87.data_pointer = data;
    c.x87.instruction_selector = 8;
    c.x87.data_selector = 16;
    Ok(())
}

/// `fst(p) m32` of ST(0).
fn spill(x: &mut fp::X87Abi, g: &mut impl Memory, addr: u32, pop: bool) -> Res<u32> {
    let (_, s) = fp::st_f32(x, 0);
    g.set_u32(addr, s.value)?;
    fp::store_commit(x, s.status, pop);
    Ok(s.value)
}

/// `fnstsw ax; test ah, mask`: the compares read the status bits even for
/// an unordered operand.
fn status(c: &mut CpuAbi, x: &fp::X87Abi, mask: u8) -> u8 {
    c.eax = (c.eax & 0xffff_0000) | u32::from(x.status);
    let result = (x.status >> 8) as u8 & mask;
    test_byte(c, result);
    result
}

/// The x87 unit with the pointers of its last instruction, for the
/// sequences written instruction by instruction.
struct Fx {
    x: fp::X87Abi,
    ip: u32,
    data: u32,
}

impl Fx {
    fn new(c: &CpuAbi) -> Self {
        Self {
            x: load_fpu(c),
            ip: c.x87.instruction_pointer,
            data: c.x87.data_pointer,
        }
    }

    fn at(&mut self, pc: u32, data: Option<u32>) {
        self.ip = pc;
        if let Some(d) = data {
            self.data = d;
        }
    }

    /// `fld dword [addr]`.
    fn fld(&mut self, g: &impl Memory, pc: u32, addr: u32) -> Res<()> {
        fp::ld_f32(&mut self.x, g.u32(addr)?);
        self.at(pc, Some(addr));
        Ok(())
    }

    /// `f<op> st, dword [addr]`.
    fn arith(&mut self, g: &impl Memory, pc: u32, op: u32, addr: u32) -> Res<()> {
        fp::arith(&mut self.x, op, 0, src_kind::F32, g.u32(addr)?.into());
        self.at(pc, Some(addr));
        Ok(())
    }

    /// `fstp dword [addr]`.
    fn fstp(&mut self, g: &mut impl Memory, pc: u32, addr: u32) -> Res<u32> {
        let v = spill(&mut self.x, g, addr, true)?;
        self.at(pc, Some(addr));
        Ok(v)
    }

    /// `fcomp dword [addr]; fnstsw ax; test ah, 5`: true for an ordered
    /// less (the branch the original leaves on `jnp`).
    fn less(&mut self, c: &mut CpuAbi, g: &impl Memory, pc: u32, addr: u32) -> Res<bool> {
        fp::cmp(&mut self.x, 0, src_kind::F32, g.u32(addr)?.into(), 1, false);
        self.at(pc, Some(addr));
        Ok(status(c, &self.x, 5).count_ones() % 2 == 1)
    }

    /// `fcomp dword [addr]; fnstsw ax; test ah, 41h`: true for an ordered
    /// greater (`je`).
    fn greater(&mut self, c: &mut CpuAbi, g: &impl Memory, pc: u32, addr: u32) -> Res<bool> {
        fp::cmp(&mut self.x, 0, src_kind::F32, g.u32(addr)?.into(), 1, false);
        self.at(pc, Some(addr));
        Ok(status(c, &self.x, 0x41) == 0)
    }

    fn finish(&self, c: &mut CpuAbi, g: &impl Memory) -> Res<()> {
        finish_fpu(c, g, &self.x, self.ip, self.data)
    }
}

// ---------------------------------------------------------------- the walk

/// `SIM_MOPP_RAY` `0x3009e0`, from its entry or from a resume site after
/// one of its calls. Registers and stack are the guest's at that PC.
pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Res<TransferAbi> {
    if !supported(c) {
        unimplemented!(
            "collision: mopp_ray_walk: env (mxcsr {:#x}, x87 control {:#x} status {:#x})",
            c.mxcsr,
            c.x87.control,
            c.x87.status
        );
    }
    let step = match pc {
        SIM_MOPP_RAY_BASE => entry(c, g)?,
        AFTER_LOW => after_low(c, g)?,
        AFTER_HIGH => after_high(c, g)?,
        AFTER_FILTER => after_filter(c, g)?,
        AFTER_CHILD => after_child(c, g)?,
        AFTER_OUTPUT => after_output(c, g)?,
        AFTER_SHAPE => after_shape(c, g)?,
        _ => unimplemented!("collision: mopp_ray_walk: entered at {pc:#x}"),
    };
    walk(c, g, step)
}

/// The back-edge loop (`0x300d72`): fetch the opcode, dispatch, and go on
/// until a handler calls or the level returns.
fn walk(c: &mut CpuAbi, g: &mut impl Memory, mut step: Next) -> Res<TransferAbi> {
    loop {
        step = match step {
            Next::Back => {
                c.eax = u32::from(g.u8(c.esi)?);
                sub_flags(c, c.eax, 0x6b, 32);
                g.set_u32(at(c.esp, 0x3c), AXIS)?;
                if c.eax > 0x6b {
                    unimplemented!(
                        "collision: mopp_ray_walk: opcode {:#x} at {:#x}",
                        c.eax,
                        c.esi
                    );
                }
                dispatch(c, g)?
            }
            Next::Exit => return exit(c, g),
            Next::Transfer(t) => return Ok(t),
        };
    }
}

/// `0x3009e0`: the prologue, then the first dispatch.
fn entry(c: &mut CpuAbi, g: &mut impl Memory) -> Step {
    push(c, g, c.ebp)?;
    c.ebp = c.esp;
    c.esp = (c.esp & !15).wrapping_sub(0x194);
    push(c, g, c.ebx)?;
    push(c, g, c.esi)?;
    c.esi = g.u32(at(c.ebp, 12))?;
    c.eax = u32::from(g.u8(c.esi)?);
    sub_flags(c, c.eax, 0x6b, 32);
    push(c, g, c.edi)?;
    g.set_u32(at(c.esp, 0x28), c.ecx)?;
    g.set_u32(at(c.esp, 0x3c), AXIS)?;
    if c.eax > 0x6b {
        unimplemented!(
            "collision: mopp_ray_walk: opcode {:#x} at {:#x}",
            c.eax,
            c.esi
        );
    }
    c.edi = g.u32(at(c.ebp, 16))?;
    c.ebx = g.u32(at(c.ebp, 8))?;
    dispatch(c, g)
}

/// `0x300a10`: the class byte and the handler it names.
fn dispatch(c: &mut CpuAbi, g: &mut impl Memory) -> Step {
    let op = c.eax;
    c.ecx = u32::from(g.u8(at(CLASSES, op))?);
    let target = g.u32(at(TABLE, c.ecx.wrapping_mul(4)))?;
    match target {
        handler::EXIT => Ok(Next::Exit),
        handler::RESCALE => rescale(c, g, op).map(|()| Next::Back),
        handler::SKIP_1 => {
            c.eax = u32::from(g.u8(at(c.esi, 1))?);
            c.esi = at(at(c.esi, c.eax), 2);
            Ok(Next::Back)
        }
        handler::SKIP_2 => {
            let pc = c.esi;
            let (b1, b2) = (g.u8(at(pc, 1))?, g.u8(at(pc, 2))?);
            c.ecx = u32::from(b1) << 8;
            c.edx = at(u32::from(b2), pc);
            c.esi = at(at(c.edx, c.ecx), 3);
            Ok(Next::Back)
        }
        handler::SKIP_3 => {
            let pc = c.esi;
            let (b1, b2, b3) = (g.u8(at(pc, 1))?, g.u8(at(pc, 2))?, g.u8(at(pc, 3))?);
            c.eax = u32::from(b1);
            c.ecx = u32::from(b2);
            c.edx = u32::from(b3);
            c.eax = ((c.eax << 8).wrapping_add(c.ecx)) << 8;
            c.edx = at(c.edx, pc);
            c.esi = at(at(c.edx, c.eax), 4);
            Ok(Next::Back)
        }
        handler::KEY_1 => state_key(c, g, 1),
        handler::KEY_2 => state_key(c, g, 2),
        handler::KEY_4 => state_key(c, g, 4),
        t if handler::SPLIT.contains(&t) => split(c, g, op as u8),
        handler::BOUND | handler::BOUND_WIDE => {
            let n = if target == handler::BOUND { 1 } else { 3 };
            let pc = c.esi;
            let lo = operand(g, pc, n)?;
            let hi = operand(g, at(pc, n as u32), n)?;
            if bounds(c, g, op as u8, lo, hi)? {
                Ok(Next::Back)
            } else {
                Ok(Next::Exit)
            }
        }
        handler::KEY_OPERAND
        | handler::TERMINAL_1
        | handler::TERMINAL_2
        | handler::TERMINAL_3
        | handler::TERMINAL_4 => terminal(c, g, target),
        handler::PROPERTY_1 | handler::PROPERTY_2 | handler::PROPERTY_4 => {
            property(c, g, op, target)
        }
        handler::ERROR => unimplemented!(
            "collision: mopp_ray_walk: opcode {op:#x} at {:#x} has no handler",
            c.esi
        ),
        other => unimplemented!("collision: mopp_ray_walk: handler {other:#x} for opcode {op:#x}"),
    }
}

/// A big-endian operand of `n` bytes after the opcode.
fn operand(g: &impl Memory, pc: u32, n: usize) -> Res<u32> {
    let mut v = 0;
    for i in 1..=n {
        v = (v << 8) | u32::from(g.u8(at(pc, i as u32))?);
    }
    Ok(v)
}

/// `0x30161f`: pop the registers and return, `ret 0xc`.
fn exit(c: &mut CpuAbi, g: &mut impl Memory) -> Res<TransferAbi> {
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebx = pop(c, g)?;
    c.esp = c.ebp;
    c.ebp = pop(c, g)?;
    ret(g, c, 12)
}

// ---------------------------------------------------------------- handlers

/// `0x3012da`: a rescale, ops 1 to 4.
fn rescale(c: &mut CpuAbi, g: &mut impl Memory, bits: u32) -> Res<()> {
    let sp = c.esp;
    let mut x = load_fpu(c);
    let start = aligned(g, c.edi)?;
    let a = u32::from(g.u8(at(c.esi, 1))?);
    let b = u32::from(g.u8(at(c.esi, 2))?);
    g.set_u32(at(sp, 20), a)?;
    let d = u32::from(g.u8(at(c.esi, 3))?);
    fp::ld_int(&mut x, a.into());
    g.set_u32(at(sp, 20), b)?;
    spill(&mut x, g, at(sp, 96), true)?;
    g.set_u32(at(sp, 108), 0)?;
    fp::ld_int(&mut x, b.into());
    g.set_u32(at(sp, 20), d)?;
    spill(&mut x, g, at(sp, 100), true)?;
    fp::ld_int(&mut x, d.into());
    spill(&mut x, g, at(sp, 104), true)?;
    let offset = aligned(g, at(sp, 96))?;
    let first = vector(c, Op::Sub, start, offset);
    store_vec(g, c.edi, first)?;
    let second = aligned(g, at(c.edi, 16))?;
    let scale = 1u32 << bits;
    g.set_u32(at(sp, 20), scale)?;
    fp::ld_int(&mut x, scale.into());
    let second = vector(c, Op::Sub, second, offset);
    store_vec(g, at(c.edi, 16), second)?;
    let first = aligned(g, c.edi)?;
    let scale = spill(&mut x, g, at(sp, 20), false)?;
    put_xmm(c, 0, [scale, 0, 0, 0]);
    let first = vector(c, Op::Mul, [scale; 4], first);
    store_vec(g, c.edi, first)?;
    let second = aligned(g, at(c.edi, 16))?;
    let second = vector(c, Op::Mul, [scale; 4], second);
    put_xmm(c, 3, second);
    store_vec(g, at(c.edi, 16), second)?;
    let src = aligned(g, c.ebx)?;
    let offset = vector(c, Op::Add, src, offset);
    put_xmm(c, 2, offset);
    let new_offset = vector(c, Op::Mul, [scale; 4], offset);
    put_xmm(c, 1, new_offset);
    store_vec(g, at(sp, 64), new_offset)?;
    c.ecx = at(g.u32(at(c.ebx, 16))?, bits);
    g.set_u32(at(sp, 80), c.ecx)?;
    fp::arith(
        &mut x,
        arith_op::MUL,
        0,
        src_kind::F32,
        g.u32(at(c.ebx, 20))?.into(),
    );
    c.esi = at(c.esi, 4);
    spill(&mut x, g, at(sp, 84), true)?;
    finish_fpu(c, g, &x, STORE_SCALE, at(sp, 84))?;
    c.edx = g.u32(at(c.ebx, 28))?;
    g.set_u32(at(sp, 92), c.edx)?;
    c.eax = g.u32(at(c.ebx, 24))?;
    g.set_u32(at(sp, 88), c.eax)?;
    c.ebx = at(sp, 64);
    Ok(())
}

/// `0x3013a7`, `0x3013e7`, `0x301430`: the key offset, by one, two or four
/// bytes (ops 9 to 0xb).
fn state_key(c: &mut CpuAbi, g: &mut impl Memory, width: u32) -> Step {
    let pc = c.esi;
    let local = at(c.esp, 64);
    let operand = operand(g, pc, width as usize)?;
    c.ecx = local;
    c.eax = operand;
    if width > 1 {
        c.edx = operand & 255;
    }
    if c.ebx != local {
        let v = aligned(g, c.ebx)?;
        put_xmm(c, 0, v);
        store_vec(g, local, v)?;
        for offset in [16, 20, 24] {
            let value = g.u32(at(c.ebx, offset))?;
            g.set_u32(at(local, offset), value)?;
            if offset == 20 {
                c.ecx = value;
            } else {
                c.edx = value;
            }
        }
        c.ecx = g.u32(at(c.ebx, 28))?;
        g.set_u32(at(local, 28), c.ecx)?;
        c.ebx = local;
    }
    let key = if width == 4 {
        operand
    } else {
        at(operand, g.u32(at(local, 24))?)
    };
    g.set_u32(at(local, 24), key)?;
    c.esi = at(pc, 1 + width);
    Ok(Next::Back)
}

/// `0x30148b`, `0x30149b`, `0x3014b4`: the property, ops `0x60` to `0x6b`.
/// The opcode names the stack slot, so an op the encoder never emits
/// writes where the original writes it.
fn property(c: &mut CpuAbi, g: &mut impl Memory, op: u32, target: u32) -> Step {
    let pc = c.esi;
    let (bias, width) = match target {
        handler::PROPERTY_1 => (0x124, 1),
        handler::PROPERTY_2 => (0x134, 2),
        _ => (0x144, 4),
    };
    let slot = at(c.esp, op.wrapping_mul(4).wrapping_sub(bias));
    match width {
        1 => {
            c.ecx = u32::from(g.u8(at(pc, 1))?);
            c.esi = at(pc, 2);
            g.set_u32(slot, c.ecx)?;
        }
        2 => {
            c.edx = u32::from(g.u8(at(pc, 1))?);
            c.ecx = u32::from(g.u8(at(pc, 2))?);
            c.edx = (c.edx << 8).wrapping_add(c.ecx);
            g.set_u32(slot, c.edx)?;
            c.esi = at(pc, 3);
        }
        _ => {
            c.edx = u32::from(g.u8(at(pc, 1))?);
            c.ecx = u32::from(g.u8(at(pc, 2))?);
            c.edx = (c.edx << 8).wrapping_add(c.ecx);
            c.ecx = u32::from(g.u8(at(pc, 3))?);
            c.edx = (c.edx << 8).wrapping_add(c.ecx);
            c.ecx = u32::from(g.u8(at(pc, 4))?);
            c.edx = (c.edx << 8).wrapping_add(c.ecx);
            g.set_u32(slot, c.edx)?;
            c.esi = at(pc, 5);
        }
    }
    // The shared tail at 0x3014dd: localize the frame without the key.
    let local = at(c.esp, 64);
    c.eax = g.u32(at(c.esp, 0x5c))?;
    c.edx = local;
    if c.ebx != local {
        let v = aligned(g, c.ebx)?;
        put_xmm(c, 0, v);
        store_vec(g, local, v)?;
        for offset in [16, 20, 24] {
            let value = g.u32(at(c.ebx, offset))?;
            g.set_u32(at(local, offset), value)?;
            if offset == 20 {
                c.edx = value;
            } else {
                c.ecx = value;
            }
        }
        c.ebx = local;
    }
    g.set_u32(at(c.esp, 0x5c), c.eax)?;
    Ok(Next::Back)
}

/// `0x30114b`, `0x3010ed`: the bound tests, ops `0x26` to `0x2b`. False
/// for a segment outside, which returns.
fn bounds(c: &mut CpuAbi, g: &mut impl Memory, op: u8, lo: u32, hi: u32) -> Res<bool> {
    let mut x = load_fpu(c);
    let sp = c.esp;
    let wide = op >= 0x29;
    let axis = u32::from(if wide { op - 0x29 } else { op - 0x26 });
    let scratch = at(sp, 20);
    c.eax = axis;
    g.set_u32(scratch, lo)?;
    fp::ld_int(&mut x, lo.into());
    if wide {
        let query = g.u32(at(sp, 40))?;
        fp::arith(&mut x, arith_op::MUL, 0, src_kind::F32, g.u32(at(query, 20))?.into());
        fp::arith(&mut x, arith_op::MUL, 0, src_kind::F32, g.u32(at(c.ebx, 20))?.into());
        g.set_u32(scratch, hi)?;
        c.edx = g.u32(at(sp, 40))?;
        fp::arith(
            &mut x,
            arith_op::SUB,
            0,
            src_kind::F32,
            g.u32(at(c.ebx, 4 * axis))?.into(),
        );
        fp::ld_int(&mut x, hi.into());
        fp::arith(&mut x, arith_op::MUL, 0, src_kind::F32, g.u32(at(c.edx, 20))?.into());
        fp::arith(&mut x, arith_op::MUL, 0, src_kind::F32, g.u32(at(c.ebx, 20))?.into());
        fp::arith(
            &mut x,
            arith_op::SUB,
            0,
            src_kind::F32,
            g.u32(at(c.ebx, 4 * axis))?.into(),
        );
        c.ecx = hi & 255;
    } else {
        c.ecx = lo;
        c.edx = hi;
        g.set_u32(scratch, hi)?;
        fp::ld_int(&mut x, hi.into());
    }
    c.esi = at(c.esi, if wide { 7 } else { 3 });
    let a = at(sp, 36);
    let b = at(sp, 24);
    fp::ld_f32(&mut x, g.u32(at(c.edi, 4 * axis))?);
    spill(&mut x, g, a, true)?;
    fp::ld_f32(&mut x, g.u32(at(c.edi, 16 + 4 * axis))?);
    spill(&mut x, g, b, true)?;
    fp::ld_f32(&mut x, g.u32(a)?);
    fp::cmp(&mut x, 0, src_kind::F32, g.u32(b)?.into(), 1, false);
    let ascending = status(c, &x, 5).count_ones() % 2 == 1;
    let (max, min) = if ascending { (b, a) } else { (a, b) };
    fp::ld_f32(&mut x, g.u32(max)?);
    fp::cmp(&mut x, 0, src_kind::ST, 2, 1, false);
    let mut reject = status(c, &x, 5).count_ones() % 2 == 1;
    let mut data = max;
    if !reject {
        data = min;
        fp::ld_f32(&mut x, g.u32(min)?);
        fp::cmp(&mut x, 0, src_kind::ST, 1, 1, false);
        reject = status(c, &x, 0x41) == 0;
    }
    if reject {
        fp::st_st(&mut x, 0, true);
        fp::st_st(&mut x, 0, true);
        finish_fpu(c, g, &x, REJECT_BOUND, data)?;
        return Ok(false);
    }
    c.ecx = u32::from(!ascending);
    let start = aligned(g, c.edi)?;
    let end = aligned(g, at(c.edi, 16))?;
    put_xmm(c, 1, start);
    put_xmm(c, 2, end);
    for upper in [true, false] {
        // One boundary remains at the top of the stack on each pass.
        fp::ld_f32(&mut x, g.u32(a)?);
        fp::arith(&mut x, arith_op::SUB, 0, src_kind::ST, 1);
        spill(&mut x, g, scratch, true)?;
        fp::arith(&mut x, arith_op::SUBR, 0, src_kind::F32, g.u32(b)?.into());
        fp::ld_f32(&mut x, g.u32(scratch)?);
        fp::arith(&mut x, arith_op::MUL, 0, src_kind::ST, 1);
        fp::cmp(&mut x, 0, src_kind::F32, g.u32(ZERO)?.into(), 1, false);
        data = ZERO;
        if status(c, &x, 5).count_ones() % 2 == 1 {
            fp::ld_f32(&mut x, g.u32(scratch)?);
            fp::arith(&mut x, arith_op::SUB, 0, src_kind::ST, 1);
            fp::arith(&mut x, arith_op::DIVR, 0, src_kind::F32, g.u32(scratch)?.into());
            let weight = spill(&mut x, g, scratch, true)?;
            data = scratch;
            put_xmm(c, 0, [weight; 4]);
            let complement = vector(c, Op::Sub, aligned(g, UNIT_VECTOR)?, [weight; 4]);
            let weighted_end = vector(c, Op::Mul, [weight; 4], end);
            put_xmm(c, 3, weighted_end);
            let left = vector(c, Op::Mul, complement, start);
            let value = vector(c, Op::Add, left, weighted_end);
            let dest = if upper {
                c.edx = c.edi.wrapping_sub(c.ecx << 4);
                put_xmm(c, 4, value);
                at(c.edx, 16)
            } else {
                c.ecx <<= 4;
                put_xmm(c, 2, value);
                at(c.edi, c.ecx)
            };
            store_vec(g, dest, value)?;
        }
        fp::st_st(&mut x, 0, true);
    }
    finish_fpu(c, g, &x, POP_ENDPOINT, data)?;
    Ok(true)
}

fn projection(x: &mut fp::X87Abi, g: &impl Memory, op: u8, base: u32) -> Res<()> {
    // Component order matters under x87 PC and for NaN propagation.
    let (first, rest): (u32, &[(u32, u32)]) = match op {
        0x13 => (8, &[(arith_op::ADD, 4)]),
        0x14 => (4, &[(arith_op::SUB, 8)]),
        0x15 => (8, &[(arith_op::ADD, 0)]),
        0x16 => (0, &[(arith_op::SUB, 8)]),
        0x17 => (4, &[(arith_op::ADD, 0)]),
        0x18 => (0, &[(arith_op::SUB, 4)]),
        0x19 => (8, &[(arith_op::ADD, 4), (arith_op::ADD, 0)]),
        0x1a => (4, &[(arith_op::ADD, 0), (arith_op::SUB, 8)]),
        0x1b => (0, &[(arith_op::SUB, 4), (arith_op::ADD, 8)]),
        0x1c => (0, &[(arith_op::SUB, 4), (arith_op::SUB, 8)]),
        _ => unreachable!(),
    };
    fp::ld_f32(x, g.u32(at(base, first))?);
    for &(operation, axis) in rest {
        fp::arith(x, operation, 0, src_kind::F32, g.u32(at(base, axis))?.into());
    }
    Ok(())
}

fn compare_less(c: &mut CpuAbi, x: &mut fp::X87Abi, operand: u32, pop: bool) -> bool {
    fp::cmp(x, 0, src_kind::F32, operand.into(), u32::from(pop), false);
    status(c, x, 5).count_ones() % 2 == 1
}

fn compare_greater(c: &mut CpuAbi, x: &mut fp::X87Abi, operand: u32, pop: bool) -> bool {
    fp::cmp(x, 0, src_kind::F32, operand.into(), u32::from(pop), false);
    status(c, x, 0x41) == 0
}

/// Project the endpoints on a MOPP plane and select the child. When both
/// sides must be visited, clip a copy of the segment for the first child
/// and call the interpreter; [`after_low`] and [`after_high`] are its
/// return sites.
fn split(c: &mut CpuAbi, g: &mut impl Memory, op: u8) -> Step {
    let mut x = load_fpu(c);
    let (sp, pc) = (c.esp, c.esi);
    let scratch = at(sp, 20);
    let low_at = at(sp, 32);
    let high_at = at(sp, 28);
    let end_at = at(sp, 24);
    let lo = i64::from(g.u8(at(pc, 1))?);
    let second = u32::from(g.u8(at(pc, 2))?);
    if (0x20..=0x22).contains(&op) {
        let axis = u32::from(op - 0x20);
        c.edx = second;
        c.ecx = 0;
        g.set_u32(scratch, lo as u32)?;
        fp::ld_int(&mut x, lo);
        g.set_u32(at(sp, 60), axis)?;
        g.set_u32(at(sp, 36), 0)?;
        spill(&mut x, g, high_at, false)?;
        g.set_u32(scratch, second)?;
        fp::arith(&mut x, arith_op::ADD, 0, src_kind::F32, g.u32(ONE)?.into());
        spill(&mut x, g, low_at, true)?;
        fp::ld_f32(&mut x, g.u32(at(c.edi, axis * 4))?);
        fp::ld_f32(&mut x, g.u32(at(c.edi, 16 + axis * 4))?);
        c.esi = at(pc, 3);
        c.eax = axis;
    } else {
        let diagonal = (0x13..=0x1c).contains(&op);
        let (scale, bias) = if diagonal {
            let (_, s, b) = ::mopp::boxvm::diagonal_plane(op);
            (s, b)
        } else {
            (1, 0)
        };
        let lower = lo * scale - bias;
        let upper = i64::from(second) * scale - bias;
        g.set_u32(scratch, lower as u32)?;
        let wide = op >= 0x23;
        let axis = if diagonal {
            0
        } else if wide {
            u32::from(op - 0x23)
        } else {
            u32::from(op - 0x10)
        };
        if !diagonal && !wide {
            g.set_u32(at(sp, 60), axis)?;
        }
        fp::ld_int(&mut x, lower);
        // One diagonal handler spills the threshold before storing its
        // second integer operand. The order is visible in guest memory.
        if op == 0x1b {
            spill(&mut x, g, low_at, true)?;
        }
        g.set_u32(scratch, upper as u32)?;
        if op != 0x1b {
            spill(&mut x, g, low_at, true)?;
        }
        fp::ld_int(&mut x, upper);
        if wide {
            g.set_u32(at(sp, 60), axis)?;
        }
        spill(&mut x, g, high_at, true)?;
        if diagonal {
            projection(&mut x, g, op, c.edi)?;
            projection(&mut x, g, op, at(c.edi, 16))?;
            if op != 0x1b {
                c.edx = if op == 0x1a { upper } else { lower } as u32;
            }
        } else {
            fp::ld_f32(&mut x, g.u32(at(c.edi, axis * 4))?);
            fp::ld_f32(&mut x, g.u32(at(c.edi, 16 + axis * 4))?);
            c.edx = if wide {
                g.u8(at(pc, 6))?.into()
            } else {
                second
            };
        }
        let (first, next) = if wide {
            (
                u32::from(u16::from_be_bytes(g.load(at(pc, 3))?)),
                u32::from(u16::from_be_bytes(g.load(at(pc, 5))?)),
            )
        } else {
            (0, g.u8(at(pc, 3))?.into())
        };
        c.esi = at(pc, if wide { 7 } else { 4 });
        g.set_u32(at(sp, 36), first)?;
        c.ecx = g.u32(at(sp, 36))?;
        g.set_u32(scratch, next)?;
        c.eax = next;
    }
    spill(&mut x, g, end_at, true)?;
    fp::ld_f32(&mut x, g.u32(end_at)?);
    if compare_less(c, &mut x, g.u32(high_at)?, true)
        && compare_less(c, &mut x, g.u32(high_at)?, false)
    {
        c.esi = at(c.esi, c.ecx);
        fp::st_st(&mut x, 0, true);
        finish_fpu(c, g, &x, POP_ENDPOINT, high_at)?;
        return Ok(Next::Back);
    }
    let beyond = compare_greater(c, &mut x, g.u32(low_at)?, false);
    c.edx = g.u32(scratch)?;
    c.esi = at(c.esi, c.edx);
    if beyond {
        fp::ld_f32(&mut x, g.u32(end_at)?);
        if compare_greater(c, &mut x, g.u32(low_at)?, true) {
            fp::st_st(&mut x, 0, true);
            finish_fpu(c, g, &x, POP_ENDPOINT, low_at)?;
            return Ok(Next::Back);
        }
    }

    // Start-low, start-high, end-low and end-high distances. A store
    // rounds to f32 at each boundary before the next x87 operation.
    fp::ld_f32(&mut x, g.u32(low_at)?);
    let start = aligned(g, c.edi)?;
    fp::arith(&mut x, arith_op::SUBR, 0, src_kind::ST, 1);
    let end = aligned(g, at(c.edi, 16))?;
    put_xmm(c, 1, start);
    put_xmm(c, 2, end);
    let segment = at(sp, 128);
    store_vec(g, segment, start)?;
    store_vec(g, at(segment, 16), end)?;
    let start_low = at(sp, 52);
    let start_high = at(sp, 44);
    let end_low = at(sp, 48);
    spill(&mut x, g, start_low, true)?;
    fp::arith(&mut x, arith_op::SUB, 0, src_kind::F32, g.u32(high_at)?.into());
    spill(&mut x, g, start_high, true)?;
    for (bound, output) in [(low_at, end_low), (high_at, end_at)] {
        fp::ld_f32(&mut x, g.u32(end_at)?);
        fp::arith(&mut x, arith_op::SUB, 0, src_kind::F32, g.u32(bound)?.into());
        spill(&mut x, g, output, true)?;
    }
    fp::ld_f32(&mut x, g.u32(start_low)?);
    let increasing = compare_less(c, &mut x, g.u32(end_low)?, true);
    let (left, right, weight_at) = if increasing {
        (start_low, end_low, scratch)
    } else {
        (start_high, end_at, start_high)
    };
    fp::ld_f32(&mut x, g.u32(right)?);
    fp::arith(&mut x, arith_op::MUL, 0, src_kind::F32, g.u32(left)?.into());
    let clip = compare_less(c, &mut x, g.u32(ZERO)?, true);
    let (mark, data) = if clip {
        fp::ld_f32(&mut x, g.u32(left)?);
        fp::arith(&mut x, arith_op::SUB, 0, src_kind::F32, g.u32(right)?.into());
        fp::arith(&mut x, arith_op::DIVR, 0, src_kind::F32, g.u32(left)?.into());
        let w = spill(&mut x, g, weight_at, true)?;
        put_xmm(c, 0, [w; 4]);
        let to = vector(c, Op::Mul, [w; 4], end);
        put_xmm(c, 3, to);
        let complement = vector(c, Op::Sub, aligned(g, UNIT_VECTOR)?, [w; 4]);
        let from = vector(c, Op::Mul, complement, start);
        let clipped = vector(c, Op::Add, from, to);
        put_xmm(c, 2, clipped);
        store_vec(g, at(segment, 16), clipped)?;
        (
            if increasing { 0x0030_0e5a } else { 0x0030_0fb3 },
            weight_at,
        )
    } else {
        (if increasing { 0x0030_0e41 } else { 0x0030_0f9a }, ZERO)
    };
    finish_fpu(c, g, &x, mark, data)?;
    let resume = if increasing {
        c.ecx = c.ecx.wrapping_sub(c.edx);
        c.eax = segment;
        push(c, g, c.eax)?;
        add_flags(c, c.ecx, c.esi);
        c.ecx = at(c.ecx, c.esi);
        push(c, g, c.ecx)?;
        c.ecx = g.u32(at(c.esp, 48))?;
        AFTER_LOW
    } else {
        c.ecx = g.u32(at(sp, 40))?;
        c.edx = segment;
        push(c, g, c.edx)?;
        push(c, g, c.esi)?;
        AFTER_HIGH
    };
    push(c, g, c.ebx)?;
    call(c, g, SIM_MOPP_RAY_BASE, resume).map(Next::Transfer)
}

// ---------------------------------------------------------------- return sites

/// `0x300e9d`: the low child of a rising split returned. Clip the start
/// with the high-threshold distances unless the ray stops short, then
/// recompute the segment's end from the world ray when the early-out
/// fraction has dropped below one, and skip the high child if the ray now
/// ends below it.
fn after_low(c: &mut CpuAbi, g: &mut impl Memory) -> Step {
    let sp = c.esp;
    let (end_high, start_high) = (at(sp, 0x18), at(sp, 0x2c));
    let mut f = Fx::new(c);
    f.fld(g, 0x0030_0e9d, end_high)?;
    f.arith(g, 0x0030_0ea1, arith_op::MUL, start_high)?;
    if f.less(c, g, 0x0030_0ea5, ZERO)? {
        f.fld(g, 0x0030_0eb2, start_high)?;
        movaps(c, g, 1, at(c.edi, 0x10))?;
        f.arith(g, 0x0030_0eba, arith_op::SUB, end_high)?;
        movaps(c, g, 3, UNIT_VECTOR)?;
        f.arith(g, 0x0030_0ec5, arith_op::DIVR, start_high)?;
        f.fstp(g, 0x0030_0ec9, at(sp, 0x14))?;
        movss(c, g, 0, at(sp, 0x14))?;
        shufps0(c, 0, 0);
        put_xmm(c, 2, xmm(c, 0));
        mulps(c, 2, 1);
        movaps(c, g, 1, c.edi)?;
        subps(c, 3, 0);
        mulps(c, 3, 1);
        addps(c, 3, 2);
        store_xmm(c, g, c.edi, 3)?;
    }
    // 0x300eec: the early-out fraction.
    c.ecx = g.u32(at(sp, 0x28))?;
    f.fld(g, 0x0030_0ef0, at(c.ecx, 0x54))?;
    if !f.less(c, g, 0x0030_0ef3, ONE)? {
        f.finish(c, g)?;
        return Ok(Next::Back);
    }
    c.edx = g.u32(at(c.ecx, 0x54))?;
    movaps(c, g, 2, at(c.ecx, 0x30))?;
    c.eax = g.u32(at(c.ecx, 0x10))?;
    movaps(c, g, 4, UNIT_VECTOR)?;
    movaps(c, g, 1, c.eax)?;
    c.eax = g.u32(at(sp, 0x3c))?;
    sub_flags(c, c.eax, 3, 32);
    g.set_u32(at(sp, 0x70), c.edx)?;
    movss(c, g, 0, at(sp, 0x70))?;
    shufps0(c, 0, 0);
    put_xmm(c, 3, xmm(c, 0));
    mulps(c, 3, 2);
    movaps(c, g, 2, at(c.ecx, 0x20))?;
    subps(c, 4, 0);
    mulps(c, 4, 2);
    addps(c, 4, 3);
    subps(c, 4, 1);
    store_xmm(c, g, at(c.edi, 0x10), 4)?;
    c.ecx = g.u32(at(c.ebx, 0x14))?;
    movaps(c, g, 1, at(c.edi, 0x10))?;
    g.set_u32(at(sp, 0x7c), c.ecx)?;
    movss(c, g, 0, at(sp, 0x7c))?;
    put_xmm(c, 2, xmm(c, 0));
    shufps0(c, 2, 0);
    mulps(c, 2, 1);
    store_xmm(c, g, at(c.edi, 0x10), 2)?;
    movaps(c, g, 0, c.ebx)?;
    movaps(c, g, 1, at(c.edi, 0x10))?;
    subps(c, 1, 0);
    store_xmm(c, g, at(c.edi, 0x10), 1)?;
    if (c.eax as i32) >= 3 {
        f.finish(c, g)?;
        return Ok(Next::Back);
    }
    f.fld(g, 0x0030_0f7a, at(at(c.edi, 0x10), c.eax.wrapping_mul(4)))?;
    let stops = f.less(c, g, 0x0030_0f7e, at(sp, 0x1c))?;
    f.finish(c, g)?;
    Ok(if stops { Next::Exit } else { Next::Back })
}

/// `0x300ff2`: the high child of a falling split returned. The mirror of
/// [`after_low`] with the low-threshold distances; the low child is next.
fn after_high(c: &mut CpuAbi, g: &mut impl Memory) -> Step {
    let sp = c.esp;
    let (end_low, start_low) = (at(sp, 0x30), at(sp, 0x34));
    let mut f = Fx::new(c);
    f.fld(g, 0x0030_0ff2, end_low)?;
    f.arith(g, 0x0030_0ff6, arith_op::MUL, start_low)?;
    if f.less(c, g, 0x0030_0ffa, ZERO)? {
        f.fld(g, 0x0030_1007, start_low)?;
        movaps(c, g, 1, at(c.edi, 0x10))?;
        f.arith(g, 0x0030_100f, arith_op::SUB, end_low)?;
        movaps(c, g, 3, UNIT_VECTOR)?;
        f.arith(g, 0x0030_101a, arith_op::DIVR, start_low)?;
        f.fstp(g, 0x0030_101e, end_low)?;
        movss(c, g, 0, end_low)?;
        shufps0(c, 0, 0);
        put_xmm(c, 2, xmm(c, 0));
        mulps(c, 2, 1);
        movaps(c, g, 1, c.edi)?;
        subps(c, 3, 0);
        mulps(c, 3, 1);
        addps(c, 3, 2);
        store_xmm(c, g, c.edi, 3)?;
    }
    // 0x301041: the early-out fraction.
    c.ecx = g.u32(at(sp, 0x28))?;
    f.fld(g, 0x0030_1045, at(c.ecx, 0x54))?;
    if f.less(c, g, 0x0030_1048, ONE)? {
        c.eax = g.u32(at(c.ecx, 0x54))?;
        movaps(c, g, 2, at(c.ecx, 0x30))?;
        movaps(c, g, 4, UNIT_VECTOR)?;
        c.edx = g.u32(at(c.ecx, 0x10))?;
        movaps(c, g, 1, c.edx)?;
        g.set_u32(at(sp, 0x74), c.eax)?;
        movss(c, g, 0, at(sp, 0x74))?;
        shufps0(c, 0, 0);
        put_xmm(c, 3, xmm(c, 0));
        mulps(c, 3, 2);
        movaps(c, g, 2, at(c.ecx, 0x20))?;
        subps(c, 4, 0);
        mulps(c, 4, 2);
        addps(c, 4, 3);
        subps(c, 4, 1);
        store_xmm(c, g, at(c.edi, 0x10), 4)?;
        c.eax = g.u32(at(c.ebx, 0x14))?;
        movaps(c, g, 1, at(c.edi, 0x10))?;
        g.set_u32(at(sp, 0x78), c.eax)?;
        movss(c, g, 0, at(sp, 0x78))?;
        c.eax = g.u32(at(sp, 0x3c))?;
        sub_flags(c, c.eax, 3, 32);
        put_xmm(c, 2, xmm(c, 0));
        shufps0(c, 2, 0);
        mulps(c, 2, 1);
        store_xmm(c, g, at(c.edi, 0x10), 2)?;
        movaps(c, g, 0, c.ebx)?;
        movaps(c, g, 1, at(c.edi, 0x10))?;
        subps(c, 1, 0);
        store_xmm(c, g, at(c.edi, 0x10), 1)?;
        if (c.eax as i32) < 3 {
            f.fld(g, 0x0030_10cb, at(at(c.edi, 0x10), c.eax.wrapping_mul(4)))?;
            let stops = f.greater(c, g, 0x0030_10cf, at(sp, 0x20))?;
            if stops {
                f.finish(c, g)?;
                return Ok(Next::Exit);
            }
        }
    }
    f.finish(c, g)?;
    // 0x3010de: the low child is next, `esi` moved by first - next.
    let first = g.u32(at(sp, 0x24))?;
    let next = g.u32(at(sp, 0x14))?;
    sub_flags(c, first, next, 32);
    c.eax = first.wrapping_sub(next);
    add_flags(c, c.esi, c.eax);
    c.esi = at(c.esi, c.eax);
    Ok(Next::Back)
}

// ---------------------------------------------------------------- terminals

/// `0x301513`..`0x301565`: a terminal's key, the optional filter, the
/// collection's child method, and the child's ray method. Each call is a
/// transfer resumed at its retail site.
fn terminal(c: &mut CpuAbi, g: &mut impl Memory, target: u32) -> Step {
    let pc = c.esi;
    let byte = |k: u32| g.u8(at(pc, k)).map(u32::from);
    match target {
        handler::KEY_OPERAND => c.edi = c.eax.wrapping_sub(0x30),
        handler::TERMINAL_1 => c.edi = byte(1)?,
        handler::TERMINAL_2 => {
            c.edi = byte(1)?;
            c.edx = byte(2)?;
            c.edi = (c.edi << 8).wrapping_add(c.edx);
        }
        handler::TERMINAL_3 => {
            c.edi = byte(1)?;
            c.eax = byte(2)?;
            c.ecx = byte(3)?;
            c.edi = (c.edi << 8).wrapping_add(c.eax);
            c.edi = (c.edi << 8).wrapping_add(c.ecx);
        }
        _ => {
            c.eax = byte(1)?;
            c.edx = byte(2)?;
            c.ecx = byte(3)?;
            c.eax = (c.eax << 8).wrapping_add(c.edx);
            c.edx = byte(4)?;
            c.eax <<= 16;
            c.ecx <<= 8;
            c.edx = c.edx.wrapping_add(c.eax);
            c.edi = c.edx.wrapping_add(c.ecx);
        }
    }
    // 0x301565: the key plus the frame's key offset.
    c.eax = g.u32(at(c.esp, 0x28))?;
    c.esi = g.u32(at(c.ebx, 0x18))?;
    c.ecx = g.u32(at(c.eax, 0x44))?;
    add_flags(c, c.edi, c.esi);
    c.edi = at(c.edi, c.esi);
    logic_flags(c, c.ecx);
    if c.ecx == 0 {
        return child(c, g);
    }
    c.esi = g.u32(at(c.eax, 0x64))?;
    c.edx = g.u32(c.ecx)?;
    push(c, g, c.edi)?;
    push(c, g, c.esi)?;
    add_flags(c, c.eax, 0x20);
    c.eax = at(c.eax, 0x20);
    push(c, g, c.eax)?;
    c.eax = at(c.esp, 0x47);
    push(c, g, c.eax)?;
    let method = g.u32(c.edx)?;
    call(c, g, method, AFTER_FILTER).map(Next::Transfer)
}

/// `0x301587`: the filter returned a pointer to its verdict byte.
fn after_filter(c: &mut CpuAbi, g: &mut impl Memory) -> Step {
    let verdict = g.u8(c.eax)?;
    sub_flags(c, u32::from(verdict), 0, 8);
    if verdict == 0 {
        return Ok(Next::Exit);
    }
    c.eax = g.u32(at(c.esp, 0x28))?;
    child(c, g)
}

/// `0x301594`: the collection's child method, `ecx` the buffer at `+0xa0`.
fn child(c: &mut CpuAbi, g: &mut impl Memory) -> Step {
    c.eax = g.u32(at(c.eax, 0x64))?;
    c.edx = g.u32(c.eax)?;
    c.ecx = at(c.esp, 0xa0);
    push(c, g, c.ecx)?;
    push(c, g, c.edi)?;
    c.ecx = c.eax;
    let method = g.u32(at(c.edx, 0x34))?;
    call(c, g, method, AFTER_CHILD).map(Next::Transfer)
}

/// `0x3015a7`: the child method returned the child shape in `eax`.
fn after_child(c: &mut CpuAbi, g: &mut impl Memory) -> Step {
    c.esi = g.u32(at(c.esp, 0x28))?;
    c.ecx = g.u32(at(c.esi, 0x58))?;
    logic_flags(c, c.ecx);
    c.edx = g.u32(c.eax)?;
    if c.ecx != 0 {
        // The output record form: the ray method with the record.
        push(c, g, c.ecx)?;
        c.ecx = at(c.esi, 0x20);
        push(c, g, c.ecx)?;
        c.ecx = at(c.esp, 0x43);
        push(c, g, c.ecx)?;
        c.ecx = c.eax;
        let method = g.u32(at(c.edx, 0x20))?;
        return call(c, g, method, AFTER_OUTPUT).map(Next::Transfer);
    }
    // 0x3015e1: the body naming the child, then its ray method.
    c.ecx = g.u32(at(c.esi, 0x60))?;
    g.set_u32(at(c.esp, 0x6c), c.ecx)?;
    c.ecx = g.u32(at(c.ecx, 8))?;
    g.set_u32(at(c.esp, 0x68), c.ecx)?;
    c.ecx = g.u32(at(c.esi, 0x5c))?;
    push(c, g, c.ecx)?;
    c.ecx = at(c.esp, 0x64);
    push(c, g, c.ecx)?;
    c.ecx = at(c.esi, 0x20);
    push(c, g, c.ecx)?;
    c.ecx = c.eax;
    g.set_u32(at(c.esp, 0x6c), c.eax)?;
    g.set_u32(at(c.esp, 0x70), c.edi)?;
    let method = g.u32(at(c.edx, 0x24))?;
    call(c, g, method, AFTER_SHAPE).map(Next::Transfer)
}

/// `0x3015c3`: the ray method with an output record returned its verdict.
fn after_output(c: &mut CpuAbi, g: &mut impl Memory) -> Step {
    let verdict = g.u8(c.eax)?;
    sub_flags(c, u32::from(verdict), 0, 8);
    if verdict == 0 {
        return Ok(Next::Exit);
    }
    c.eax = g.u32(at(c.esi, 0x58))?;
    g.set_u8(at(c.esi, 0x50), 1)?;
    c.edx = g.u32(at(c.eax, 0x14))?;
    g.set_u32(at(c.esi, 0x54), c.edx)?;
    g.set_u32(at(c.eax, 0x10), c.edi)?;
    Ok(Next::Exit)
}

/// `0x301609`: the ray method with the collector returned; the VM takes
/// the collector's fraction.
fn after_shape(c: &mut CpuAbi, g: &mut impl Memory) -> Step {
    c.edx = g.u32(at(c.esi, 0x5c))?;
    c.eax = g.u32(at(c.edx, 4))?;
    g.set_u32(at(c.esi, 0x54), c.eax)?;
    Ok(Next::Exit)
}
