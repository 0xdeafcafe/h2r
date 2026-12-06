//! Guest adapters for entries A to D: the point-to-leaf walk, the
//! location, the vector test and its context recursion. See
//! docs/rewrites/sim-collision/collision-queries.md for the ABI and admission rules.
//!
//! Every entry is answered in Rust. A path checks its inputs and writable
//! spans before it changes guest state, and a decline names its bail for
//! the installer's panic. C and D replay scratch registers and frame bytes
//! on selected exits; their other paths commit the kernel's writes and
//! return values.
//!
//! [`volume_search`] and [`volume_tree`] are register-level ports of the
//! volume search `0x1dde10` and its sphere walk `0x1ddea0`.
pub mod crossing;
mod point;
pub mod parity;
pub mod straight;
pub mod volume_search;
pub mod volume_tree;
#[cfg(test)]
mod volume_tests;

pub use point::{location, point_to_leaf};

use crate::bsp::NONE;
use crate::glue::{Memory, add_flags};
use crate::preflight::Outputs;
use crate::{Bail, CollisionWorld, Consts, Entry, Fault, GuestRead, Outcome, Segment, layout};
use runtime::{CpuAbi, GuestFault, TransferAbi};
use sim_core::det::{self, Fp};
use std::cmp::Ordering;

/// Guest memory as the kernels read it.
pub(crate) struct Read<'a, M>(pub &'a M, pub (u64, u64));

impl<M: crate::preflight::CollisionMemory> GuestRead for Read<'_, M> {
    fn memory_revision(&self) -> (u64, u64) {
        self.1
    }

    fn read(&self, addr: u32, dst: &mut [u8]) -> Result<(), Fault> {
        self.0.read_bytes(addr, dst, 1).map_err(|_| Fault { addr })
    }
}

pub(crate) fn consts(g: &impl GuestRead) -> Result<Consts, Bail> {
    let zero = g.u32(layout::ZERO)?;
    let b = g.bytes(layout::PROJECTION, 36)?;
    let projection = std::array::from_fn(|row| {
        std::array::from_fn(|k| i16::from_le_bytes([b[6 * row + 2 * k], b[6 * row + 2 * k + 1]]))
    });
    Ok(Consts { zero, projection })
}

pub(crate) fn finish(c: &mut CpuAbi, target: u32, pop: u32) -> TransferAbi {
    c.esp = c.esp.wrapping_add(4 + pop);
    TransferAbi::ret(target)
}

pub(crate) fn xmm0(c: &CpuAbi) -> u32 {
    u32::from_le_bytes(c.xmm[0][..4].try_into().unwrap())
}

/// What a vector test writes, decided before anything is written.
pub(crate) struct Plan {
    pub target: u32,
    pub record: u32,
    /// Entry C's record initialisation: the clamped fraction, count 0.
    pub init: Option<u32>,
    pub listed: u32,
    /// Entry D's context, whose leaf, state and plane words it updates.
    pub context: Option<u32>,
    /// The BSP, the start and delta pointers and the query bits, as the
    /// walk loads them into registers.
    pub bsp: u32,
    pub start_at: u32,
    pub delta_at: u32,
    pub flags: u32,
    pub outcome: Outcome,
}

pub(crate) fn vector_env(c: &CpuAbi) -> Result<(), Bail> {
    // Two x87 registers for the matcher's loads; the split needs one.
    if !det::guest_env(c.mxcsr)
        || !det::host_fast_env()
        || !det::x87_env(c.x87.control, c.x87.status, c.x87.tag, 2)
    {
        return Err(Bail::Env);
    }
    Ok(())
}

/// Entry C, `0x1de630`: `eax` R, `ecx` the query bits, `edx` the BSP,
/// `xmm0` the limit; stack: breakable count (`u16`), breakable mask,
/// start, delta. `ret 0x10`, the hit in `al`.
pub(crate) fn plan_vector(
    c: &CpuAbi,
    g: &mut impl crate::preflight::CollisionMemory,
    world: &CollisionWorld,
) -> Result<Plan, Bail> {
    vector_env(c)?;
    let sp = c.esp;
    let (record, flags, bsp_addr, limit) = (c.eax, c.ecx, c.edx, xmm0(c));
    let revision = g.bsp_revision(bsp_addr)?;
    let m = Read(&*g, revision);
    let count = m.u16(sp.wrapping_add(4))?;
    let mask = m.u32(sp.wrapping_add(8))?;
    let (start_at, delta_at) = (m.u32(sp.wrapping_add(12))?, m.u32(sp.wrapping_add(16))?);
    let (start, delta) = (m.vec3(start_at)?, m.vec3(delta_at)?);
    let one = m.u32(layout::ONE)?;
    // `comiss 0, limit; ja` clamps both to zero; otherwise
    // `comiss limit, 1; ja` runs the walk to `min(limit, 1)` with R's
    // fraction at the limit. An unordered limit passes through both. The
    // compares raise their flags under the guest's MXCSR, which the walk
    // continues from.
    let mut fp = Fp::guest(c.mxcsr);
    let negative = fp.comiss(0, limit) == Some(Ordering::Greater);
    let fraction = if negative { 0 } else { limit };
    let t1 = if negative {
        0
    } else if fp.comiss(limit, one) == Some(Ordering::Greater) {
        one
    } else {
        limit
    };
    if !fp.exact() {
        return Err(Bail::Float);
    }
    let mxcsr = fp.mxcsr().unwrap_or(c.mxcsr);
    let bsp = world.bsp(&m, bsp_addr, || consts(&m))?;
    let outputs = Outputs::new(
        g,
        sp,
        layout::VECTOR_DEAD_BELOW,
        [
            (sp.wrapping_add(4), layout::VECTOR_ARGS),
            (record, layout::record::SIZE),
        ],
    )?;
    outputs.check_bsp(g, &bsp)?;
    outputs.separate(g, start_at, 12)?;
    outputs.separate(g, delta_at, 12)?;
    outputs.separate(g, layout::ONE, 4)?;
    let q = Segment {
        flags,
        breakable_count: count,
        mask,
        start,
        delta,
        fraction,
        listed: 0,
        prev_leaf: NONE,
        prev_kind: 0,
        plane: NONE,
    };
    let outcome = bsp.vector_test_under(mxcsr, c.x87.control, &m, &q, 0, 0, t1)?;
    for &at in &outcome.mask_reads {
        outputs.separate(g, at, 4)?;
    }
    Ok(Plan {
        target: outputs.target,
        record,
        init: Some(fraction),
        listed: 0,
        context: None,
        bsp: bsp_addr,
        start_at,
        delta_at,
        flags,
        outcome,
    })
}

/// Entry D, `0x1de6d0`: stack: the context, the node, `t0`, `t1`.
/// `ret 0x10`, the hit in `al`.
pub(crate) fn plan_context(
    c: &CpuAbi,
    g: &mut impl crate::preflight::CollisionMemory,
    world: &CollisionWorld,
) -> Result<Plan, Bail> {
    use layout::context as ctx;
    vector_env(c)?;
    let m = Read(&*g, (0, 0));
    let sp = c.esp;
    let arg = |k: u32| m.u32(sp.wrapping_add(4 * k));
    let (context, node, t0, t1) = (arg(1)?, arg(2)?, arg(3)?, arg(4)?);
    let b = m.bytes(context, ctx::SIZE as usize)?;
    let w = |at: u32| u32::from_le_bytes(b[at as usize..at as usize + 4].try_into().unwrap());
    let (start_at, delta_at, record) = (w(ctx::START), w(ctx::DELTA), w(ctx::RECORD));
    let (start, delta) = (m.vec3(start_at)?, m.vec3(delta_at)?);
    let fraction = m.u32(record.wrapping_add(layout::record::FRACTION))?;
    let listed = m.u32(record.wrapping_add(layout::record::COUNT))?;
    let bsp_addr = w(ctx::BSP);
    let revision = g.bsp_revision(bsp_addr)?;
    let m = Read(&*g, revision);
    let bsp = world.bsp(&m, bsp_addr, || consts(&m))?;
    let outputs = Outputs::new(
        g,
        sp,
        layout::CONTEXT_DEAD_BELOW,
        [
            (sp.wrapping_add(4), layout::VECTOR_ARGS),
            (record, layout::record::SIZE),
            (context, ctx::SIZE),
        ],
    )?;
    outputs.check_bsp(g, &bsp)?;
    outputs.separate(g, start_at, 12)?;
    outputs.separate(g, delta_at, 12)?;
    let q = Segment {
        flags: w(ctx::FLAGS),
        breakable_count: w(ctx::BREAKABLE_COUNT) as u16,
        mask: w(ctx::MASK),
        start,
        delta,
        fraction,
        listed,
        prev_leaf: w(ctx::PREV_LEAF),
        prev_kind: b[ctx::PREV_KIND as usize],
        plane: w(ctx::PLANE),
    };
    let outcome = bsp.vector_test_under(c.mxcsr, c.x87.control, &m, &q, node, t0, t1)?;
    for &at in &outcome.mask_reads {
        outputs.separate(g, at, 4)?;
    }
    Ok(Plan {
        target: outputs.target,
        record,
        init: None,
        listed,
        context: Some(context),
        bsp: bsp_addr,
        start_at,
        delta_at,
        flags: w(ctx::FLAGS),
        outcome,
    })
}

pub(crate) fn commit(
    c: &mut CpuAbi,
    g: &mut impl Memory,
    plan: Plan,
) -> Result<TransferAbi, GuestFault> {
    let o = &plan.outcome;
    o.write_record(plan.init, plan.listed, |offset, bytes| {
        g.write_bytes(plan.record.wrapping_add(offset), bytes, 1)
    })?;
    if let Some(context) = plan.context {
        o.write_context(|offset, bytes| g.write_bytes(context.wrapping_add(offset), bytes, 1))?;
    }
    c.x87.status |= o.x87_flags & 0x3f;
    c.mxcsr |= o.mxcsr.unwrap_or(0) & 0x3f;
    c.eax = (c.eax & !0xff) | u32::from(o.hit.is_some());
    // The last flag producer on every return is the epilogue's add to ESP.
    let frame = if plan.context.is_some() { 8 } else { 0x28 };
    let before = c.esp.wrapping_sub(frame);
    add_flags(c, before, frame);
    Ok(finish(c, plan.target, layout::VECTOR_ARGS))
}

/// Entry C, `0x1de630`, natively.
pub fn vector_test(
    c: &mut CpuAbi,
    g: &mut impl crate::preflight::CollisionMemory,
    world: &CollisionWorld,
) -> Result<Option<TransferAbi>, GuestFault> {
    let plan = plan_vector(c, g, world);
    world.record(Entry::VectorTest, &plan);
    match plan {
        Ok(plan) => commit(c, g, plan).map(Some),
        Err(_) => Ok(None),
    }
}

/// Entry D, `0x1de6d0`, natively.
pub fn vector_context(
    c: &mut CpuAbi,
    g: &mut impl crate::preflight::CollisionMemory,
    world: &CollisionWorld,
) -> Result<Option<TransferAbi>, GuestFault> {
    let plan = plan_context(c, g, world);
    world.record(Entry::VectorContext, &plan);
    match plan {
        Ok(plan) => commit(c, g, plan).map(Some),
        Err(_) => Ok(None),
    }
}
