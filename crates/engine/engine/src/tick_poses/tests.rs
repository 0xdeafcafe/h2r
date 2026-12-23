use super::*;
use guest_layout::entry::{self, EntryFuture, Regs, Ret};
use guest_layout::testing::FakeGuest;

const STACK: u32 = 0x0030_0000;
const HEADER: u32 = 0x1000;
const DATA: u32 = 0x2000;
const NONE: u32 = u32::MAX;

fn handle(salt: u16, index: u32) -> u32 {
    u32::from(salt) << 16 | index
}

fn body_at(index: u32) -> u32 {
    0x4000 + index * 0x100
}

/// A pool of `(salt, flags, parent)` slots, salt 0 for a dead slot.
fn pool(slots: &[(u16, u32, u32)]) -> FakeGuest {
    let mut g = FakeGuest::new();
    g.map(STACK - 0x8000, 0x10000);
    g.put_u32(points::OBJECTS.base, HEADER);
    g.put_u32(HEADER + layout::HIGH_WATER, slots.len() as u32);
    g.put_u32(HEADER + layout::DATA, DATA);
    for (i, &(salt, flags, parent)) in slots.iter().enumerate() {
        let i = i as u32;
        let slot = DATA + i * SLOT;
        g.put_u16(slot, salt).put_u8(slot + 3, 2).put_u32(slot + 8, body_at(i));
        g.put_u32(body_at(i) + BODY_FLAGS, flags).put_u32(body_at(i) + PARENT, parent);
    }
    g
}

/// `0x000bd090` as the tests see it: writes a matrix word that depends
/// only on the object, and clears bit 30.
fn build(c: &entry::GuestCall, m: &mut dyn GuestMemory) -> Regs {
    assert_eq!(c.target, points::OBJECT_NODE_MATRICES.base);
    let index = c.args[0] & 0xffff;
    let at = body_at(index);
    let flags = m.u32(at + BODY_FLAGS).unwrap();
    m.set_u32(at + BODY_FLAGS, flags & !DIRTY).unwrap();
    m.set_u32(at + 0x200, 0x3f80_0000 | index).unwrap();
    Regs::default()
}

fn phase(g: FakeGuest, callee: impl FnMut(&entry::GuestCall, &mut dyn GuestMemory) -> Regs) -> entry::testing::Run {
    phase_as(g, None, callee)
}

/// [`phase`] with the render-only node loop's path given; `None` takes
/// the switch's ([`NATIVE_RENDER_ONLY`]).
fn phase_as(
    g: FakeGuest,
    native: Option<bool>,
    callee: impl FnMut(&entry::GuestCall, &mut dyn GuestMemory) -> Regs,
) -> entry::testing::Run {
    let f = move |cx: Cx| -> EntryFuture {
        Box::pin(async move {
            match native {
                Some(native) => run_as(&cx, 0x4048, native).await?,
                None => run(&cx, 0x4048).await?,
            };
            Ok(Ret::new(0, 0))
        })
    };
    let r = entry::testing::run(&f, g, Regs { esp: STACK, ..Default::default() }, callee);
    assert_eq!(r.result, Ok(Ret::new(0, 0)));
    r
}

#[test]
fn only_bit_30_without_bit_29_is_pending() {
    assert!(pending(DIRTY));
    assert!(pending(DIRTY | 1 << 8));
    assert!(!pending(DIRTY | HOLD));
    assert!(!pending(HOLD));
    assert!(!pending(0));
}

#[test]
fn the_plan_is_index_order_skipping_dead_held_and_clean_objects() {
    let g = pool(&[(1, DIRTY, NONE), (2, DIRTY | HOLD, NONE), (0, DIRTY, NONE), (4, 0, NONE), (5, DIRTY, NONE)]);
    assert_eq!(plan(&g), Some(vec![handle(1, 0), handle(5, 4)]));
}

#[test]
fn a_pending_parent_is_built_before_its_child_and_once() {
    // Slot 0 is attached to slot 2, slot 1 to slot 0: build 2, 0, 1.
    let g = pool(&[(1, DIRTY, handle(3, 2)), (2, DIRTY, handle(1, 0)), (3, DIRTY, NONE)]);
    assert_eq!(plan(&g), Some(vec![handle(3, 2), handle(1, 0), handle(2, 1)]));
}

#[test]
fn a_clean_or_stale_parent_does_not_join_the_plan() {
    // Slot 1's parent is clean; slot 2's parent handle has a stale salt.
    let g = pool(&[(1, 0, NONE), (2, DIRTY, handle(1, 0)), (3, DIRTY, handle(9, 1))]);
    assert_eq!(plan(&g), Some(vec![handle(2, 1), handle(3, 2)]));
}

#[test]
fn a_parent_loop_ends() {
    let g = pool(&[(1, DIRTY, handle(2, 1)), (2, DIRTY, handle(1, 0))]);
    assert_eq!(plan(&g), Some(vec![handle(2, 1), handle(1, 0)]));
}

#[test]
fn no_pool_is_no_plan_and_no_call() {
    let mut g = FakeGuest::new();
    g.map(STACK - 0x8000, 0x10000);
    assert_eq!(plan(&g), None);
    assert!(phase(g, build).calls.is_empty());
}

/// The coupling's proof in the tick's terms: which objects a view listed
/// is not an input. Every pending object is built at tick end with the
/// object as `0x000bd090`'s one stack argument, below the driver's
/// reserve, and leaves the phase clean, so the frame step finds no dirty
/// pose to evaluate.
#[test]
fn every_pending_object_is_built_at_tick_end_whatever_the_view_listed() {
    let g = pool(&[(1, DIRTY, NONE), (2, 0, NONE), (3, DIRTY | 1 << 8, NONE)]);
    let before = stats();
    let r = phase(g, build);
    let got: Vec<_> = r.calls.iter().map(|c| (c.target, c.args.clone(), c.reserve)).collect();
    let bd090 = points::OBJECT_NODE_MATRICES.base;
    assert_eq!(got, [(bd090, vec![handle(1, 0)], 0x4048), (bd090, vec![handle(3, 2)], 0x4048)]);
    for i in [0, 2] {
        assert_eq!(r.guest.u32(body_at(i) + BODY_FLAGS).unwrap() & DIRTY, 0);
        assert_eq!(r.guest.u32(body_at(i) + 0x200).unwrap(), 0x3f80_0000 | i);
    }
    assert_eq!(r.guest.u32(body_at(2) + BODY_FLAGS).unwrap(), 1 << 8, "only bit 30 changes");
    assert_eq!(plan(&r.guest), Some(vec![]), "a second phase builds nothing");
    let after = stats();
    assert!(after.built >= before.built + 2 && after.phases > before.phases);
}

#[test]
fn an_object_a_build_already_cleaned_is_not_built_again() {
    // The parent's build also cleans the child (as a callee could).
    let g = pool(&[(1, DIRTY, NONE), (2, DIRTY, NONE)]);
    let r = phase(g, |c, m| {
        let regs = build(c, m);
        let child = body_at(1) + BODY_FLAGS;
        let flags = m.u32(child).unwrap();
        m.set_u32(child, flags & !DIRTY).unwrap();
        regs
    });
    assert_eq!(r.calls.len(), 1);
}

#[test]
fn a_build_that_leaves_bit_30_is_counted() {
    let g = pool(&[(1, DIRTY, NONE)]);
    let before = stats().left_dirty;
    let r = phase(g, |_, _| Regs::default());
    assert_eq!(r.calls.len(), 1);
    assert!(stats().left_dirty > before);
}

const TAGS: u32 = 0x8000;
const DEFINITION: u32 = 0x9000;
const MODEL: u32 = 0xa000;
const RENDER_MODEL: u32 = 0xb000;
const NODES: u32 = 0xc000;

/// One biped whose model has three nodes, node 2 (parent 1) render-only.
fn render_only_pool() -> FakeGuest {
    let mut g = pool(&[(1, DIRTY, NONE)]);
    let body = body_at(0);
    g.put_u32(points::TAG_ENTRIES.base, TAGS);
    for (index, data) in [(1, DEFINITION), (2, MODEL), (3, RENDER_MODEL)] {
        g.put_u32(TAGS + index * 16 + 8, data);
    }
    g.put_u32(body, 0xe000_0001).put_u16(body + 0x110, 3 * 0x20).put_u16(body + 0x112, 0x80);
    g.put_u16(body + 0x116, 0xe0).put_u16(body + 0x12a, 0x40);
    g.put_u8(DEFINITION, 0).put_u32(DEFINITION + 0x38, 0xe001_0002);
    g.put_u32(MODEL + 4, 0xe002_0003).put_u32(MODEL + 0xa4, 1 << 2);
    g.put_u32(RENDER_MODEL + 0x4c, NODES).put_u16(NODES + 2 * 0x60 + 4, 1);
    g
}

/// `0x000bd090` with a render-only node mask sets bit 30 again
/// (`0x000bd365`); retail's setup then evaluates the pose at `0x000bd7b2`.
/// The phase does that evaluation itself: bit 30 cleared before the
/// animate (`0x000bdb60`, called as `0x000bd7b5` calls it), then the
/// render-only node's matrix built and composed with its parent's.
#[test]
fn a_build_that_leaves_render_only_nodes_evaluates_them_and_ends_clean() {
    let body = body_at(0);
    let before = stats().render_only;
    let r = phase_as(render_only_pool(), Some(false), |c, m| {
        if c.target == ANIMATE {
            assert_eq!(m.u32(body + BODY_FLAGS).unwrap() & DIRTY, 0, "bit 30 is cleared before the animate");
        }
        Regs::default()
    });
    let out = body + 0xe0 + 2 * 0x34;
    let calls: Vec<_> = r.calls.iter().map(|c| (c.target, c.eax, c.ecx, c.edx, c.esi, c.args.clone())).collect();
    assert_eq!(
        calls,
        [
            (points::OBJECT_NODE_MATRICES.base, None, None, None, None, vec![handle(1, 0)]),
            (ANIMATE, Some(3), Some(MODEL + 0xa4), Some(handle(1, 0)), None, vec![RENDER_MODEL, body + 0x40, body + 0x80]),
            (points::OBJECT_POSE_MATRIX.base, None, None, Some(out), Some(NODES + 2 * 0x60), vec![out, body + 0x80 + 2 * 0x20]),
            (points::OBJECT_TRANSFORM_COMPOSE.base, None, Some(body + 0xe0 + 0x34), Some(out), None, vec![out]),
        ]
    );
    assert_eq!(r.guest.u32(body + BODY_FLAGS).unwrap() & DIRTY, 0);
    assert!(stats().render_only > before);
}

#[test]
fn the_node_calls_observe_model_edits_made_by_previous_calls() {
    let nodes = NODES + 0x200;
    let node = nodes + 2 * 0x60;
    let mut g = render_only_pool();
    g.put_u32(MODEL + 0xa4, 1 << 1);
    let r = phase_as(g, Some(false), |c, m| {
        if c.target == ANIMATE {
            m.set_u32(MODEL + 0xa4, 1 << 2).unwrap();
            m.set_u32(RENDER_MODEL + 0x4c, nodes).unwrap();
        } else if c.target == points::OBJECT_POSE_MATRIX.base {
            m.set_u16(node + 4, 1).unwrap();
        }
        Regs::default()
    });
    assert_eq!(r.calls.len(), 4);
    assert_eq!(r.calls[2].esi, Some(node));
    assert_eq!(r.calls[3].ecx, Some(body_at(0) + 0xe0 + 0x34));
}

#[test]
fn a_biped_holding_its_pose_is_not_evaluated() {
    let mut g = render_only_pool();
    g.put_u8(body_at(0) + 0x34b, 1);
    assert_eq!(render_only(&g, handle(1, 0)), None);
    let r = phase(g, |_, _| Regs::default());
    assert_eq!(r.calls.len(), 1, "only the build");
}

/// A speaking unit in slot 0 of [`pool`]: orientation block, a state block
/// at `+0x200` and a manager at `+0x300` whose graph is tag 5, whose tag
/// data is `GRAPH_DEFINITION`.
const GRAPH_DEFINITION: u32 = 0x9000;

fn unit(state: &[(u32, u32)]) -> FakeGuest {
    let mut g = pool(&[(1, 0, NONE)]);
    let body = body_at(0);
    g.put_u8(DATA + 3, 0).put_u16(body + 0x112, 0x40).put_u8(body + 0xb3, 0);
    g.put_u16(body + 0x33e, 0x200).put_u16(body + 0x12a, 0x300);
    g.put_u32(body + 0x300 + 0x68, 5);
    g.put_u32(points::TAG_ENTRIES.base, 0x8000);
    g.put_u32(0x8000 + 5 * 16 + 8, GRAPH_DEFINITION);
    for &(at, value) in state {
        g.put_u32(body + 0x200 + at, value);
    }
    g
}

#[test]
fn a_speaking_units_overlay_clips_are_requested() {
    // Facial clip 0x154ffff, tracks 0x2aa0001, channel clip 0x237ffff.
    let g = unit(&[(0x30, 0x0154_ffff), (0x34, 0x02aa_0001), (0x5c, 0x0237_ffff)]);
    assert_eq!(
        overlay_preloads(&g),
        vec![(GRAPH_DEFINITION, 0x0154_ffff), (GRAPH_DEFINITION, 0x02aa_0001), (GRAPH_DEFINITION, 0x0237_ffff)]
    );
    let r = {
        let f = |cx: Cx| -> EntryFuture {
            Box::pin(async move {
                let n = preload_overlays(&cx, 0x4048).await?;
                Ok(Ret::new(n as u32, 0))
            })
        };
        entry::testing::run(&f, g, Regs { esp: STACK, ..Default::default() }, |_, _| Regs::default())
    };
    assert_eq!(r.result, Ok(Ret::new(3, 0)));
    let got: Vec<_> = r.calls.iter().map(|c| (c.target, c.args.clone())).collect();
    assert_eq!(got[0], (GRAPH_PRELOAD, vec![0x0154_ffff]));
    assert_eq!(got.len(), 3);
}

#[test]
fn an_unset_overlay_clip_is_not_requested() {
    // No clip index (high half 0xffff).
    let g = unit(&[(0x30, 0xffff_ffff), (0x34, 0xffff_ffff), (0x5c, 0xffff_ffff)]);
    assert!(overlay_preloads(&g).is_empty());
    // Only the channel clip has an index.
    let g = unit(&[(0x30, 0xffff_0000), (0x34, 0xffff_0000), (0x5c, 0x0237_0000)]);
    assert_eq!(overlay_preloads(&g), vec![(GRAPH_DEFINITION, 0x0237_0000)]);
}

#[test]
fn a_fault_on_the_last_clip_discards_the_whole_units_preloads() {
    let mut g = unit(&[]);
    // The first two clips fit in the body's page. The last lies in the next page.
    let body = body_at(0);
    g.put_u16(body + 0x33e, 0xfc0);
    g.put_u32(body + 0xff0, 0x0154_ffff).put_u32(body + 0xff4, 0x02aa_0001);
    assert!(g.u32(body + 0x101c).is_err());
    assert!(overlay_preloads(&g).is_empty());
}

#[test]
fn a_unit_without_a_graph_requests_nothing() {
    let mut g = unit(&[(0x30, 0x0154_0000), (0x34, 0x0155_0000), (0x5c, 0x0237_0000)]);
    g.put_u32(body_at(0) + 0x300 + 0x68, NONE);
    assert!(overlay_preloads(&g).is_empty());
}

// The render-only node loop on the skeleton kernel against the same loop
// through the guest calls, answered by the exact ports of `0x001421f0` and
// `0x00142a60` (`sim_native::pose`, held to the lifted leaves by
// `sim_physics_differential`) on one CPU carried from call to call.

use crate::sim_native::Memory as NativeMemory;
use runtime::guest::{Access, FaultReason};
use runtime::{CpuAbi, GuestFault};

/// Guest memory as the ports read and write it.
struct Bus<'a>(&'a mut dyn GuestMemory);

fn fault(f: MemFault, access: Access) -> GuestFault {
    GuestFault { addr: f.addr, len: f.len as usize, access, reason: FaultReason::Unmapped }
}

impl NativeMemory for Bus<'_> {
    fn read_bytes(&self, addr: u32, dst: &mut [u8], _: u32) -> Result<(), GuestFault> {
        self.0.read(addr, dst).map_err(|f| fault(f, Access::Read))
    }
    fn write_bytes(&mut self, addr: u32, src: &[u8], _: u32) -> Result<(), GuestFault> {
        self.0.write(addr, src).map_err(|f| fault(f, Access::Write))
    }
}

/// The two leaves as the guest runs them; every other callee (the build,
/// the animate) leaves memory alone, so bit 30 stays set after the build.
fn leaves(cpu: &mut CpuAbi, c: &entry::GuestCall, m: &mut dyn GuestMemory) -> Regs {
    let pose = c.target == points::OBJECT_POSE_MATRIX.base;
    if !pose && c.target != points::OBJECT_TRANSFORM_COMPOSE.base {
        return Regs::default();
    }
    cpu.esp = c.esp(STACK);
    for (reg, set) in [(&mut cpu.ecx, c.ecx), (&mut cpu.edx, c.edx), (&mut cpu.esi, c.esi)] {
        if let Some(v) = set {
            *reg = v;
        }
    }
    let mut bus = Bus(m);
    if pose {
        crate::sim_native::pose::pose_matrix(cpu, &mut bus).expect("pose matrix");
    } else {
        crate::sim_native::pose::compose(cpu, &mut bus).expect("compose");
    }
    Regs::default()
}

const NODE_COUNT: u32 = 40;
// The records and matrices past the body's fields (`+34b`, the biped's held pose, among them).
const ORIENTATIONS: u32 = 0x400;
const MATRICES: u32 = 0xa00;
/// binary32 1e-4, the image's `[0x45dbdc]`.
const SMALL_BITS: u32 = 0x38d1_b717;

/// A small deterministic stream of floats in `[-1, 1)`.
struct Lcg(u32);

impl Lcg {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        self.0
    }
    fn float(&mut self) -> u32 {
        ((self.next() >> 8) as f32 / (1u32 << 23) as f32 - 1.0).to_bits()
    }
}

/// One biped whose model has [`NODE_COUNT`] nodes, every node not a
/// multiple of 3 render-only (across both mask words), parents earlier,
/// later and the node itself, random records and matrices.
fn walk_pool(initialised: bool, seed: u32) -> FakeGuest {
    let mut g = pool(&[(1, DIRTY, NONE)]);
    let body = body_at(0);
    let mut rng = Lcg(seed);
    g.put_u32(points::TAG_ENTRIES.base, TAGS);
    for (index, data) in [(1, DEFINITION), (2, MODEL), (3, RENDER_MODEL)] {
        g.put_u32(TAGS + index * 16 + 8, data);
    }
    g.put_u32(body, 0xe000_0001).put_u16(body + 0x110, (NODE_COUNT * 0x20) as u16);
    g.put_u16(body + 0x112, ORIENTATIONS as u16).put_u16(body + 0x116, MATRICES as u16).put_u16(body + 0x12a, 0x40);
    g.put_u8(DEFINITION, 0).put_u32(DEFINITION + 0x38, 0xe001_0002);
    g.put_u32(MODEL + 4, 0xe002_0003).put_u32(RENDER_MODEL + 0x4c, NODES);
    let mut mask = [0u32; 8];
    for node in 0..NODE_COUNT {
        if node % 3 != 0 {
            mask[(node >> 5) as usize] |= 1 << (node & 31);
        }
        let parent = match node {
            0 => -1i16,
            n if n % 7 == 0 => n as i16,
            n if n % 5 == 0 => (n + 3).min(NODE_COUNT - 1) as i16,
            n => (rng.next() % n) as i16,
        };
        g.put_u16(NODES + node * 0x60 + 4, parent as u16);
        for word in 0..8 {
            let value = if word == 7 { (1.0 + 0.25 * f32::from_bits(rng.float())).to_bits() } else { rng.float() };
            g.put_u32(body + ORIENTATIONS + node * 0x20 + word * 4, value);
        }
        for word in 0..13 {
            g.put_u32(body + MATRICES + node * 0x34 + word * 4, rng.float());
        }
    }
    for (i, w) in mask.iter().enumerate() {
        g.put_u32(MODEL + 0xa4 + i as u32 * 4, *w);
    }
    // One record at the identity cutoff: a zero rotation.
    for word in 0..4 {
        g.put_u32(body + ORIENTATIONS + 4 * 0x20 + word * 4, 0);
    }
    g.put_u32(ONE, 1f32.to_bits()).put_u32(SMALL, SMALL_BITS);
    for (i, sign) in [0x8000_0000u32, 0, 0x8000_0000, 0].into_iter().enumerate() {
        g.put_u32(SIGNS + i as u32 * 4, sign);
    }
    g.put_u32(POSE_INIT_FLAGS, u32::from(initialised)).put_u32(POSE_NORM_THRESHOLD, if initialised { 0x3a83_126f } else { 0 });
    g
}

/// The bytes the loop may write: the matrices and the cutoff.
fn written(g: &FakeGuest) -> Vec<u8> {
    let mut out = vec![0u8; (NODE_COUNT * 0x34) as usize];
    g.read(body_at(0) + MATRICES, &mut out).unwrap();
    out.extend(g.u32(POSE_INIT_FLAGS).unwrap().to_le_bytes());
    out.extend(g.u32(POSE_NORM_THRESHOLD).unwrap().to_le_bytes());
    out
}

fn by_calls(g: FakeGuest) -> entry::testing::Run {
    let mut cpu = CpuAbi::default();
    phase_as(g, Some(false), move |c, m| leaves(&mut cpu, c, m))
}

#[test]
fn the_render_only_walk_writes_what_the_node_calls_write() {
    for (initialised, seed) in [(false, 1), (true, 2), (false, 0x5eed)] {
        let called = by_calls(walk_pool(initialised, seed));
        let before = stats();
        let walked = phase_as(walk_pool(initialised, seed), Some(true), |c, _| {
            let t = c.target;
            assert!(
                t != points::OBJECT_POSE_MATRIX.base && t != points::OBJECT_TRANSFORM_COMPOSE.base,
                "the walk makes no leaf call"
            );
            Regs::default()
        });
        assert_eq!(walked.calls.len(), 2, "the build and the animate");
        let posed = (1..NODE_COUNT).filter(|n| n % 3 != 0).count();
        assert_eq!(called.calls.len(), 2 + 2 * posed);
        assert_eq!(written(&walked.guest), written(&called.guest), "initialised {initialised}, seed {seed}");
        assert_ne!(written(&walked.guest), written(&walk_pool(initialised, seed)), "the walk wrote");
        assert_eq!(walked.guest.u32(body_at(0) + BODY_FLAGS).unwrap() & DIRTY, 0);
        let after = stats();
        assert!(after.walked > before.walked && after.walked_nodes >= before.walked_nodes + posed as u64);
    }
}

#[test]
fn a_walk_off_the_fast_path_runs_the_node_calls() {
    // A denormal rotation component: the kernel declines, the ports model it.
    let denormal = || {
        let mut g = walk_pool(false, 3);
        g.put_u32(body_at(0) + ORIENTATIONS + 0x20 + 4, 1);
        g
    };
    let (g, reference) = (denormal(), by_calls(denormal()));
    let declined = stats().declined;
    let mut cpu = CpuAbi::default();
    let r = phase_as(g, Some(true), move |c, m| leaves(&mut cpu, c, m));
    assert!(stats().declined > declined);
    assert_eq!(r.calls.len(), reference.calls.len());
    assert_eq!(written(&r.guest), written(&reference.guest));
}

#[test]
fn a_parent_outside_the_nodes_is_left_to_the_node_calls() {
    let mut g = walk_pool(true, 4);
    let body = body_at(0);
    let nodes = g.u32(RENDER_MODEL + 0x4c).unwrap();
    g.put_u16(nodes + 0x60 + 4, NODE_COUNT as u16);
    let render = render_only(&g, handle(1, 0)).expect("a render-only evaluation");
    let mut mask = [0u32; 8];
    for (i, w) in mask.iter_mut().enumerate() {
        *w = g.u32(MODEL + 0xa4 + i as u32 * 4).unwrap();
    }
    assert_eq!(render.walk(&g, &mask, nodes), None);
    // Matrices over the records: the loop's writes would reach its reads.
    g.put_u16(body + 0x116, ORIENTATIONS as u16 + 0x40);
    g.put_u16(nodes + 0x60 + 4, 0);
    let render = render_only(&g, handle(1, 0)).expect("a render-only evaluation");
    assert_eq!(render.walk(&g, &mask, nodes), None);
}
