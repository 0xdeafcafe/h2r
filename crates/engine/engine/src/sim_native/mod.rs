//! Native simulation leaves. The installer uses the original for unmasked
//! SSE exceptions so the guest can deliver them at the faulting instruction.
use runtime::{CpuAbi, GuestFault, TransferAbi};

pub mod bsp;
pub mod codec;
pub mod collision;
pub mod evaluator;
pub mod graph;
mod lanes;
pub mod marker;
pub mod mopp_query;
#[cfg(feature = "differential")]
pub mod object;
pub mod object_base;
pub(crate) mod plan;
pub mod pose;
pub mod pose_callees;
pub mod root;
pub mod spans;
pub(crate) mod ray;
pub mod stream;
pub mod unit;

pub use collision::{geometry_test, point_to_leaf};
pub use plan::{Decline, SegmentMemory, decline, refuse, take_decline, unported};
#[cfg(any(test, feature = "differential"))]
pub use lanes::with as with_simd;
pub use lanes::{enabled as simd_enabled, set_enabled as set_simd};
pub use pose::{compose, pose_matrix, rotation_codec};

pub type Result = std::result::Result<TransferAbi, GuestFault>;

// Use the same memory trait, environment test and flags as the collision adapters.
pub use sim_collision_bridge::glue::{Memory, add_flags, logic_flags, sub_flags, supported};

type Vec4 = [u32; 4];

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

fn scalar(x: u32) -> Vec4 {
    [x, 0, 0, 0]
}

// After PE becomes sticky, operations on ordinary finite values with
// ordinary finite results cannot change MXCSR. Restrict the fast path to
// magnitudes with headroom on either side of the normal range so even a
// host that flushes subnormals never changes the answer. Rust's separate
// binary32 operations round once each. All other cases use the SSE model.
// The rule and the operations are `sim_core::lanes`'.
use Op::*;
use sim_core::lanes::{Op, binary1 as binary32, ordinary1 as ordinary};

fn op(c: &mut CpuAbi, op: Op, a: u32, b: u32) -> u32 {
    if c.mxcsr & 0x6020 == 0x20 && ordinary(a) && ordinary(b) {
        return binary32(op, a, b);
    }
    match op {
        Add => simd::addss(&mut c.mxcsr, u128::from(a), b),
        Sub => simd::subss(&mut c.mxcsr, u128::from(a), b),
        Mul => simd::mulss(&mut c.mxcsr, u128::from(a), b),
    }
    .expect("masked SSE exceptions") as u32
}

// Packed SSE. The fast path runs on host vector lanes unless
// `impl.sim.native_simd` is off; see `lanes` for why the bits match.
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
            Add => simd::addps(&mut c.mxcsr, a, b),
            Sub => simd::subps(&mut c.mxcsr, a, b),
            Mul => simd::mulps(&mut c.mxcsr, a, b),
        }
        .expect("masked SSE exceptions"),
    )
}

const STATUS: u32 = 0x8d5;
fn flags(c: &mut CpuAbi, value: u32, valid: u32) {
    c.eflags = (c.eflags & !STATUS) | value;
    c.eflags_defined = (c.eflags_defined & !STATUS) | valid;
}

fn compare(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    let f = simd::comiss(&mut c.mxcsr, a, b).expect("masked SSE exceptions");
    flags(c, f, STATUS);
    f
}

fn szp(v: u32) -> u32 {
    ((v >> 31) << 7) | (u32::from(v == 0) << 6) | (u32::from((v as u8).count_ones() % 2 == 0) << 2)
}

fn at(base: u32, offset: u32) -> u32 {
    base.wrapping_add(offset)
}

fn push(c: &mut CpuAbi, g: &mut impl Memory, value: u32) -> std::result::Result<(), GuestFault> {
    let addr = c.esp.wrapping_sub(4);
    g.set_u32(addr, value)?;
    c.esp = addr;
    Ok(())
}

fn pop(c: &mut CpuAbi, g: &impl Memory) -> std::result::Result<u32, GuestFault> {
    let value = g.u32(c.esp)?;
    c.esp = at(c.esp, 4);
    Ok(value)
}

fn ret(g: &impl Memory, c: &mut CpuAbi, cleanup: u32) -> Result {
    Ok(TransferAbi::ret({
        let target = pop(c, g)?;
        c.esp = at(c.esp, cleanup);
        target
    }))
}

fn call(c: &mut CpuAbi, g: &mut impl Memory, target: u32, resume: u32) -> Result {
    push(c, g, resume)?;
    Ok(TransferAbi::call(target, resume))
}

fn low(reg: u32, value: u8) -> u32 {
    (reg & !0xff) | u32::from(value)
}
fn object_slot(handle: u32) -> u32 {
    (handle & 0xffff) * 12
}
/// Use the table the caller loaded. The original slot lookup ignores the
/// salt and reads only the pointer, even for an all-ones handle.
fn tag_view<V: guest_layout::View>(g: &impl Memory, table: u32, handle: u32) -> std::result::Result<V, GuestFault> {
    g.u32(guest_layout::tags::entry_layout::data_field(table, handle)).map(V::at)
}

fn test_byte(c: &mut CpuAbi, v: u8) {
    flags(c, szp(u32::from(v)) | u32::from(v & 0x80), STATUS & !0x10);
}

pub const GUEST_CALL_LISTS: &[(&str, &[u32])] = &[
    ("engine::sim_native::marker", marker::GUEST_CALLS),
    ("engine::sim_native::unit::aim_overlays", unit::aim_overlays::GUEST_CALLS),
    ("engine::sim_native::unit::angles", unit::angles::GUEST_CALLS),
    ("engine::sim_native::unit::layers", unit::layers::GUEST_CALLS),
    ("engine::sim_native::unit::tail", unit::tail::GUEST_CALLS),
];
