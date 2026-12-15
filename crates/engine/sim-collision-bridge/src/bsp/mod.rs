//! Guest adapters for entries A to D: the point-to-leaf walk, the
//! location, the vector test and its context recursion. See
//! docs/engine/sim-collision/collision-queries.md for the ABI and admission rules.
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

pub use point::{leaf_at, location, point_to_leaf};

use sim_collision::bsp::NONE;
use crate::glue::{Memory, add_flags};
use crate::preflight::Outputs;
use sim_collision::{Bail, CollisionWorld, Consts, Entry, Fault, GuestRead, Outcome, Segment, layout};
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
    /// The outcome as the guest sees it: on a wide BSP with its ids hidden
    /// ([`Outcome::hide_wide_ids`]).
    pub outcome: Outcome,
    /// The BSP is wide (docs/engine/wide-geometry.md): the frame-exact
    /// crossing exit, whose registers and frame hold node and plane
    /// addresses, is not taken.
    pub wide: bool,
}

/// The crossed plane of `h`, a hit on `b`, as J and the instance trace
/// write it: the guest's bytes at the hit's plane address, or on a wide
/// BSP the plane its index names (it has no guest planes).
pub(crate) fn crossed_plane(
    g: &impl GuestRead,
    b: &sim_collision::Bsp,
    h: &sim_collision::Hit,
) -> Result<[u32; 4], Bail> {
    if b.is_wide() {
        return b.planes.get(h.crossed as usize).copied().ok_or_else(|| {
            sim_collision::data_bail(
                "wide hit",
                format_args!("crossed plane {:#x} of {}", h.crossed, b.planes.len()),
            )
        });
    }
    let bytes = g.bytes(h.plane_addr, 16)?;
    Ok(std::array::from_fn(|i| {
        u32::from_le_bytes(bytes[4 * i..4 * i + 4].try_into().unwrap())
    }))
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
    let mut outcome = bsp.vector_test_under(mxcsr, c.x87.control, &m, &q, 0, 0, t1)?;
    for &at in &outcome.mask_reads {
        outputs.separate(g, at, 4)?;
    }
    if bsp.is_wide() {
        outcome.hide_wide_ids();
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
        wide: bsp.is_wide(),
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
    let mut outcome = bsp.vector_test_under(c.mxcsr, c.x87.control, &m, &q, node, t0, t1)?;
    for &at in &outcome.mask_reads {
        outputs.separate(g, at, 4)?;
    }
    if bsp.is_wide() {
        outcome.hide_wide_ids();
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
        wide: bsp.is_wide(),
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

#[cfg(test)]
mod tests {
    use super::*;
    use runtime::{Guest, guest::Permissions};
    use sim_collision::bsp::{Bsp, block};
    use sim_collision::layout::record;
    use sim_collision::synth::{self, CONSTS};
    use sim_core::Epoch;

    /// The same wall the pure kernel tests use, with a caller-owned record.
    /// A miss preserves the hit fields. A declined call preserves everything.
    #[test]
    fn vector_hit_miss_and_decline_write_only_the_admitted_record_bytes() {
        const BSP: u32 = 0x10_000;
        const RECORD: u32 = BSP + 0x1000;
        const START: u32 = BSP + 0x2000;
        const DELTA: u32 = START + 16;
        const SP: u32 = BSP + 0x8000;
        const RETURN: u32 = 0xabcd_ef00;
        static EPOCH: Epoch = Epoch::new();
        let world = CollisionWorld::new(&EPOCH);
        let mut g = Guest::new();
        g.map(BSP, 0x9000, 0, Permissions::RW).unwrap();
        g.map(layout::PROJECTION, 36, 0x9000, Permissions::RW)
            .unwrap();
        g.map(layout::ONE, 0x40, 0xa000, Permissions::RW).unwrap();
        for (i, axis) in CONSTS.projection.into_iter().flatten().enumerate() {
            g.set_u16(layout::PROJECTION + 2 * i as u32, axis as u16)
                .unwrap();
        }
        g.set_u32(layout::ONE, 1.0f32.to_bits()).unwrap();
        synth::wall(0).write(BSP, |a, b| g.write_bytes(a, b, 1).unwrap());
        let mem = Read(&g, (0, 0));
        let header = Bsp::read_header(&mem, BSP).unwrap();
        let bsp = Bsp::decode(&mem, BSP, header, &CONSTS).unwrap();
        g.set_u32(START, (-2.0f32).to_bits()).unwrap();
        g.set_u32(DELTA, 4.0f32.to_bits()).unwrap();
        g.set_u32(SP, RETURN).unwrap();
        g.set_u32(SP + 12, START).unwrap();
        g.set_u32(SP + 16, DELTA).unwrap();
        for (flags, mxcsr, hit) in [
            (1, 0x1fa0, Some(true)),
            (0, 0x1fa0, Some(false)),
            (1, 0, None),
        ] {
            let mut c = CpuAbi {
                eax: RECORD,
                ecx: flags,
                edx: BSP,
                esp: SP,
                mxcsr,
                ..CpuAbi::default()
            };
            c.xmm[0][..4].copy_from_slice(&1.0f32.to_le_bytes());
            let entry = c;
            g.write_bytes(RECORD, &[0xa5; record::SIZE as usize], 1)
                .unwrap();
            let mut expected = vec![0; 0x9000];
            g.read_bytes(BSP, &mut expected, 1).unwrap();
            let ret = vector_test(&mut c, &mut g, &world).unwrap();
            if let Some(hit) = hit {
                assert_eq!(ret.unwrap().target_pc, RETURN);
                assert_eq!(
                    (c.esp, c.eax & 0xff),
                    (SP + 4 + layout::VECTOR_ARGS, u32::from(hit))
                );
                let mut word = |at: u32, value: u32| {
                    let i = (RECORD - BSP + at) as usize;
                    expected[i..i + 4].copy_from_slice(&value.to_le_bytes());
                };
                word(
                    record::FRACTION,
                    if hit { 0.5f32 } else { 1.0f32 }.to_bits(),
                );
                word(record::COUNT, 1);
                word(record::LEAVES, 0);
                if hit {
                    word(record::PLANE, bsp.block_addr(block::PLANES));
                    word(record::LEAF, 0);
                    word(record::SURFACE, 0);
                    word(record::SURFACE_PLANE, 0);
                    word(record::FLAGS, 7 << 16);
                }
            } else {
                assert!(ret.is_none());
                assert_eq!(entry, c);
                assert_eq!(
                    sim_collision::take_bail(),
                    Some((Entry::VectorTest, Bail::Env))
                );
            }
            let mut actual = vec![0; expected.len()];
            g.read_bytes(BSP, &mut actual, 1).unwrap();
            let changed = actual.iter().zip(&expected).position(|(a, b)| a != b);
            assert_eq!(changed, None, "unexpected guest byte offset for {hit:?}");
        }
    }

    /// Entry C on a wide BSP (docs/engine/wide-geometry.md), named by a
    /// pointer no guest byte backs: R holds the guest decode's bytes but
    /// for the ids a wide BSP hides (`+4` plane address 0, `+8` leaf and
    /// `+0xc` surface none, `+0x10` plane word 0, `+0x15` breakable 0);
    /// the leaf list stays.
    #[test]
    fn a_wide_bsp_answers_entry_c_with_its_ids_hidden() {
        use sim_collision::wide_level::{self, WideLevel};
        const BSP: u32 = 0x10_000;
        const RECORD: u32 = BSP + 0x1000;
        const START: u32 = BSP + 0x2000;
        const DELTA: u32 = START + 16;
        const SP: u32 = BSP + 0x8000;
        const RETURN: u32 = 0xabcd_ef00;
        /// Unmapped, and no other test of this crate names it.
        const WIDE: u32 = 0x0077_0000;
        static EPOCH: Epoch = Epoch::new();
        let world = CollisionWorld::new(&EPOCH);
        let mut g = Guest::new();
        g.map(BSP, 0x9000, 0, Permissions::RW).unwrap();
        g.map(layout::PROJECTION, 36, 0x9000, Permissions::RW).unwrap();
        g.map(layout::ONE, 0x40, 0xa000, Permissions::RW).unwrap();
        for (i, axis) in CONSTS.projection.into_iter().flatten().enumerate() {
            g.set_u16(layout::PROJECTION + 2 * i as u32, axis as u16).unwrap();
        }
        g.set_u32(layout::ONE, 1.0f32.to_bits()).unwrap();
        synth::wall(0).write(BSP, |a, b| g.write_bytes(a, b, 1).unwrap());
        let mem = Read(&g, (0, 0));
        let header = Bsp::read_header(&mem, BSP).unwrap();
        let wide = Bsp::decode(&mem, BSP, header, &CONSTS).unwrap().wide(&mem).unwrap();
        let mut level = WideLevel::new();
        level.add(Bsp::from_wide(&wide, &CONSTS, Some(WIDE)).unwrap()).unwrap();
        g.set_u32(START, (-2.0f32).to_bits()).unwrap();
        g.set_u32(DELTA, 4.0f32.to_bits()).unwrap();
        g.set_u32(SP, RETURN).unwrap();
        g.set_u32(SP + 12, START).unwrap();
        g.set_u32(SP + 16, DELTA).unwrap();
        let run = |g: &mut Guest, bsp: u32| {
            let mut c = CpuAbi {
                eax: RECORD,
                ecx: 1,
                edx: bsp,
                esp: SP,
                mxcsr: 0x1fa0,
                ..CpuAbi::default()
            };
            c.xmm[0][..4].copy_from_slice(&1.0f32.to_le_bytes());
            g.write_bytes(RECORD, &[0xa5; record::SIZE as usize], 1).unwrap();
            let ret = vector_test(&mut c, g, &world).unwrap();
            assert_eq!(ret.map(|t| t.target_pc), Some(RETURN), "BSP {bsp:#x}");
            assert_eq!(c.eax & 0xff, 1, "BSP {bsp:#x}");
            let mut r = vec![0; record::SIZE as usize];
            g.read_bytes(RECORD, &mut r, 1).unwrap();
            r
        };
        let guest = run(&mut g, BSP);
        wide_level::install(level);
        let answered = run(&mut g, WIDE);
        wide_level::install(WideLevel::new());
        let mut expected = guest;
        let mut word = |at: u32, value: u32| {
            expected[at as usize..at as usize + 4].copy_from_slice(&value.to_le_bytes());
        };
        word(record::PLANE, 0);
        word(record::LEAF, NONE);
        word(record::SURFACE, NONE);
        word(record::SURFACE_PLANE, 0);
        expected[record::BREAKABLE as usize] = 0;
        assert_eq!(answered, expected);
    }
}
