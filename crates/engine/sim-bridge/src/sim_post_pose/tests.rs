//! The post-update shell's typed entries against the lifted `bc5e0`,
//! `bd090`, `bdb60`, `be1d0` and `bef30` (`crate::lifted_diff`; needs `H2_XBE`, else
//! each test passes without running). Every callee is a stub on both sides
//! (but those the installed `bd090` runs in Rust, which run lifted on the
//! lifted side in its `Rust` and `Ports` checks); what a stubbed callee
//! would leave in memory is its stub's effect. Each seed
//! fills the bodies, definitions and retail's frame with pseudo-random
//! words, then sets the words the function branches on and picks the
//! stubs' answers. The callout logs (targets, the registers the typed call
//! sets, the stack words), the bytes popped and the watched memory (the
//! body's flag words, the component record's flags, the static mask, the
//! orientations, retail's frame above its saved registers) must agree.
//! None of the four is a value function, so `eax` is not compared.
//!
//! `bef30` calls itself for the child, which `lifted_diff::check` cannot
//! stub (it would stub the entry); [`check_recursive`] is the same check
//! with the call back to the entry answered by its stub.

use guest_layout::datum::layout::DATA;
use guest_layout::entry::{Cx, EntryFn, EntryFuture, GuestCall, Regs, testing};
use guest_layout::memory::GuestMemory;
use guest_layout::points;
use guest_layout::testing::FakeGuest;
use ir::interp::{Cpu, Memory};
use lifted::Code;
use lifted::code::step;
use lifted::image::Image;
use runtime::exec::HARNESS_EXIT;
use sim_objects::post_pose::addr as a;

use super::*;
use crate::lifted_diff::{Case, Rng, STACK, Stub, Writes, check_balanced, check_masked, fill, put};

const ARRAY: u32 = 0x0066_0000;
const DATA_PTR: u32 = 0x0066_0100;
const BODY: u32 = 0x0066_1000;
const PARENT_BODY: u32 = 0x0066_2000;
const SIBLING_BODY: u32 = 0x0066_3000;
const TAGS: u32 = 0x0066_4000;
const DEF: u32 = 0x0066_4400;
const MODEL: u32 = 0x0066_4600;
const SKELETON: u32 = 0x0066_4800;
const NODES: u32 = 0x0066_4a00;
const GRAPH: u32 = 0x0066_4e00;
const DEFAULT_AT: u32 = 0x0066_4f00;
const COMPONENT_ARRAY: u32 = 0x0066_5000;
const COMPONENT_DATA: u32 = 0x0066_5100;
const GLOBALS: u32 = 0x0066_6000;
const ZERO_AT: u32 = 0x0066_6100;
const OBJECT: u32 = 0xe200_0001;
const PARENT: u32 = 0xe100_0002;
const SIBLING: u32 = 0xe300_0003;
const CHILD: u32 = 0xe400_0004;
const TAG: u32 = 0xe3e3_0009;
const MODEL_TAG: u32 = 0xe3e3_000a;
const SKELETON_TAG: u32 = 0xe3e3_000b;
const COMPONENT: u32 = 0x7700_0003;
const NONE: u32 = u32::MAX;

/// The objects array: the object at slot 1, the parent at 2, the sibling at 3.
fn objects(w: &mut Writes) {
    put(w, points::OBJECTS.base, ARRAY);
    put(w, ARRAY + DATA, DATA_PTR);
    put(w, DATA_PTR + 12 + 8, BODY);
    put(w, DATA_PTR + 2 * 12 + 8, PARENT_BODY);
    put(w, DATA_PTR + 3 * 12 + 8, SIBLING_BODY);
}

fn byte(w: &mut Writes, at: u32, v: u8) {
    w.push((at, vec![v]));
}

fn half(w: &mut Writes, at: u32, v: u16) {
    w.push((at, v.to_le_bytes().to_vec()));
}

fn stub(target: u32, args: usize, eax: u32) -> Stub {
    Stub::new(target, args, 4 * args as u32, eax)
}

// `bc5e0`.

fn component_entry(cx: Cx) -> EntryFuture {
    Box::pin(component_transform_entry(cx))
}

fn check_component(seed: u32) -> bool {
    let s = STACK - component_transform::FRAME_BYTES;
    let mut r = Rng::new(seed);
    let mut w = Writes::new();
    fill(&mut w, BODY, 0x200, &mut r);
    fill(&mut w, PARENT_BODY, 0x200, &mut r);
    fill(&mut w, s + 0x10, 0x58, &mut r);
    objects(&mut w);
    let record = COMPONENT_DATA + (COMPONENT & 0xffff) * 160;
    fill(&mut w, record, 0xa0, &mut r);
    // `+c0` bit 6 the component is active; `+c1` bit 0 attached, bit 3
    // (`+c0` bit 11 as a word) the settle.
    let c0 = (r.next() as u8 & !0x40) | r.pick(&[0, 0x40, 0x40, 0x40]) as u8;
    byte(&mut w, BODY + 0xc0, c0);
    byte(&mut w, BODY + 0xc1, r.next() as u8);
    put(&mut w, BODY + 0xb4, COMPONENT);
    put(&mut w, BODY + 0x14, r.pick(&[NONE, PARENT]));
    byte(&mut w, PARENT_BODY + 0xc1, r.next() as u8);
    put(&mut w, a::COMPONENTS, COMPONENT_ARRAY);
    put(&mut w, COMPONENT_ARRAY + DATA, COMPONENT_DATA);
    let flags = r.next() & !0x102 | r.pick(&[0, 0, 2]) | r.pick(&[0, 0, 0x100]);
    put(&mut w, record + 4, flags);
    put(&mut w, record + 0x74, r.pick(&[0, 1, 3, NONE]));
    put(&mut w, points::GAME_GLOBALS.base, GLOBALS);
    byte(&mut w, GLOBALS + 0xc, r.pick(&[0, 1, 4]) as u8);
    put(&mut w, a::ZERO_VECTOR, ZERO_AT);
    let stubs = [
        stub(a::COMPONENT_MOVED, 0, r.pick(&[0, 0x1234_5601, 0x1234_5600, 1])),
        stub(a::COMPONENT_HAS_TRANSFORM, 0, r.pick(&[0, 1, 1])),
        stub(a::COMPONENT_TRANSFORM, 1, 0),
        stub(a::PARENT_RELATIVE, 0, 0),
        stub(a::SET_TRANSFORM, 9, 1),
        stub(a::RIGID_LINEAR, 0, 0),
        stub(a::RIGID_ANGULAR, 0, 0),
        stub(a::SET_VELOCITY, 1, 0),
        stub(a::COMPONENT_SETTLE, 0, 0),
    ];
    let case = Case {
        point: points::OBJECT_COMPONENT_TRANSFORM.base,
        writes: &w,
        regs: Regs { eax: 0x1111, ecx: 0x2222, edx: 0x3333, ebx: 0x4444, ebp: 0x5555, esi: 0x6666, edi: 0x7777, ..Default::default() },
        stack: &[OBJECT],
        stubs: &stubs,
        watch: &[(BODY + 0xc0, 4), (record + 4, 4), (s + 0x10, 0x58)],
    };
    check_masked(&format!("bc5e0 seed {seed}"), &case, &component_entry, 0)
}

#[test]
fn the_typed_component_transform_matches_bc5e0() {
    for seed in 1..=400 {
        if !check_component(seed) {
            return;
        }
    }
}

// `be1d0`.

fn notify_entry(cx: Cx) -> EntryFuture {
    Box::pin(nodes_notify_entry(cx))
}

fn check_notify(seed: u32) -> bool {
    let mut r = Rng::new(seed);
    let mut w = Writes::new();
    objects(&mut w);
    put(&mut w, BODY, TAG);
    put(&mut w, points::TAG_ENTRIES.base, TAGS);
    put(&mut w, TAGS + (TAG & 0xffff) * 16 + 8, DEF);
    put(&mut w, TAGS + (MODEL_TAG & 0xffff) * 16 + 8, MODEL);
    put(&mut w, DEF + 0x38, r.pick(&[NONE, MODEL_TAG, MODEL_TAG, MODEL_TAG]));
    put(&mut w, MODEL + 4, r.pick(&[NONE, 7, 7]));
    put(&mut w, MODEL + 0x14, r.pick(&[NONE, 9, 9]));
    let count = STACK - 4;
    let writes = r.pick(&[0, 1, 1]) != 0;
    let stubs = [
        Stub { effect: writes.then_some((count, r.next() & 0xff)), ..stub(a::NODE_MATRICES_OF, 1, BODY + 0x300) },
        stub(a::NODES_DISPATCH, 2, 0),
    ];
    let case = Case {
        point: points::OBJECT_NODES_NOTIFY.base,
        writes: &w,
        regs: Regs { eax: OBJECT, ecx: 0x0bad_c0de, ebx: 0x4444, ..Default::default() },
        stack: &[],
        stubs: &stubs,
        watch: &[(count, 4)],
    };
    check_masked(&format!("be1d0 seed {seed}"), &case, &notify_entry, 0)
}

#[test]
fn the_typed_nodes_notify_matches_be1d0() {
    for seed in 1..=200 {
        if !check_notify(seed) {
            return;
        }
    }
}

// `bd090`.

/// What a `bd090` check runs in Rust on the typed side; the lifted side runs
/// those callees' lifted bodies, every other callee a stub on both sides.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pose {
    /// Every callee a guest call and the walk declined: the kernel as the
    /// stubs see it.
    Stubs,
    /// The installed host with the pose callees' ports off: the pose
    /// matrix, the composition, the root transform, the eight getters, the
    /// after-root dispatcher, the walk and the animate `bdb60` (its kernel,
    /// with `13e530` and `109050` in Rust and its four guest callees stubs).
    Rust,
    /// [`Pose::Rust`] and the ports of `16d940`, `e1670`, `1d3920`, `a98b0`
    /// and `a9940`, in a world where each takes its call.
    Ports,
}

/// The MXCSR the lifted harness's CPU starts with: the typed side's leaves
/// run under the same, as in play they run under the guest's at the entry.
fn harness_mxcsr() -> u32 {
    Cpu::default().mxcsr
}

fn pose_guest_entry(cx: Cx) -> EntryFuture {
    let h = Calls::new(&cx);
    Box::pin(node_matrices_with(cx, h))
}

fn pose_rust_entry(cx: Cx) -> EntryFuture {
    let h = Calls::pose_under(&cx, false, harness_mxcsr());
    Box::pin(node_matrices_with(cx, h))
}

fn pose_ports_entry(cx: Cx) -> EntryFuture {
    let h = Calls::pose_under(&cx, true, harness_mxcsr());
    Box::pin(node_matrices_with(cx, h))
}

/// The image's bytes at `at`, written on both sides.
fn image_bytes(w: &mut Writes, image: &Image, at: u32, len: u32) {
    let i = (at - image.ram.base) as usize;
    w.push((at, image.ram.bytes[i..i + len as usize].to_vec()));
}

/// The type descriptor the after-root dispatcher `1090d0` reads, its levels
/// and their `+70` slot (a stub, or none).
const DESCRIPTOR: u32 = 0x0066_6400;
const LEVELS: u32 = 0x0066_6500;
const AFTER_ROOT_SLOT: u32 = 0x0066_7000;
/// The levels' `+6c` slot, which the type pose `109050` calls.
const POSE_SLOT: u32 = 0x0066_7100;
/// The motion state `[4cf77c]` the motion ports read (mode at `+8`).
const MOTION_STATE: u32 = 0x004c_f77c;
const MOTION_AT: u32 = 0x0066_6200;
/// `16d940`'s 1.0.
const POSE_ONE: u32 = 0x0045_dbc0;

/// One seeded `bd090` in `mode`.
fn check_pose(seed: u32, mode: Pose) -> bool {
    let Some(image) = Image::get() else { return false };
    let s = STACK - node_matrices::FRAME_BYTES;
    let mut r = Rng::new(seed);
    let mut w = Writes::new();
    fill(&mut w, BODY, 0x700, &mut r);
    fill(&mut w, PARENT_BODY, 0x200, &mut r);
    fill(&mut w, DEF, 0x100, &mut r);
    fill(&mut w, MODEL, 0x100, &mut r);
    fill(&mut w, SKELETON, 0x100, &mut r);
    fill(&mut w, NODES, 0x60 * 10, &mut r);
    fill(&mut w, DEFAULT_AT, 0x20, &mut r);
    fill(&mut w, s + 0x10, 0xe8, &mut r);
    // The mask and the word before it (`bfed0` with no bits ands word -1).
    fill(&mut w, a::MASK - 4, 0x24, &mut r);
    fill(&mut w, a::SHARED_ORIENTATIONS, 0x20 * 10, &mut r);
    objects(&mut w);
    put(&mut w, BODY, TAG);
    put(&mut w, points::TAG_ENTRIES.base, TAGS);
    put(&mut w, TAGS + (TAG & 0xffff) * 16 + 8, DEF);
    put(&mut w, TAGS + (MODEL_TAG & 0xffff) * 16 + 8, MODEL);
    put(&mut w, TAGS + (SKELETON_TAG & 0xffff) * 16 + 8, SKELETON);
    byte(&mut w, DEF, r.pick(&[0, 0, 1, 2, 0x20]) as u8);
    // The node matrices' bytes: 0 to 40 nodes.
    half(&mut w, BODY + 0x114, r.pick(&[0, 0x34, 0x34 * 5, 0x34 * 9, 0x34 * 40]) as u16);
    half(&mut w, BODY + 0x116, 0x300);
    put(&mut w, BODY + 4, r.next());
    byte(&mut w, BODY + 0x34b, r.pick(&[0, 0, 0, 1, 2]) as u8);
    put(&mut w, BODY + 0xb4, r.pick(&[NONE, COMPONENT, COMPONENT]));
    byte(&mut w, BODY + 0xc0, r.pick(&[0, 0x40, 0x40]) as u8);
    put(&mut w, a::COMPONENTS, COMPONENT_ARRAY);
    put(&mut w, COMPONENT_ARRAY + DATA, COMPONENT_DATA);
    // The component record `1d3920` reads: flags `+4` bit 9 set, so its
    // port answers before the node loop.
    let record = COMPONENT_DATA + (COMPONENT & 0xffff) * 160;
    fill(&mut w, record, 0xa0, &mut r);
    put(&mut w, record + 4, r.next() | 0x200);
    // The orientations: shared, under the matrices (nine records reach
    // them, which the walk declines), or clear of them.
    half(&mut w, BODY + 0x112, r.pick(&[0xffff, 0x200, 0x540]) as u16);
    put(&mut w, DEF + 0x38, r.pick(&[NONE, MODEL_TAG, MODEL_TAG, MODEL_TAG, MODEL_TAG]));
    put(&mut w, MODEL + 4, r.pick(&[NONE, SKELETON_TAG, SKELETON_TAG, SKELETON_TAG]));
    put(&mut w, BODY + 0x14, r.pick(&[NONE, PARENT]));
    // The parent's node, whose matrix the root transform reads.
    byte(&mut w, BODY + 0x18, r.pick(&[0, 1, 2]) as u8);
    half(&mut w, PARENT_BODY + 0x116, 0x100);
    // `bf5a0`: an animation block, or none.
    half(&mut w, BODY + 0x12a, r.pick(&[0x180, 0x180, 0x180, 0xffff]) as u16);
    put(&mut w, BODY + 0x180 + 0x68, r.pick(&[NONE, 7, 7, 7]));
    // `bfc90`: attached or not; `bff10`: the model's node mask `+a4`
    // empty or not.
    byte(&mut w, BODY + 0xb3, r.pick(&[0, 0, 1]) as u8);
    if r.pick(&[0, 1]) == 0 {
        w.push((MODEL + 0xa4, vec![0; 0x20]));
    }
    if mode == Pose::Ports {
        // `b6780` false: `1c6440`'s port, which reads the graph's tags, is
        // not reached (its own differential holds it).
        put(&mut w, BODY + 0x180, NONE);
    }
    if mode == Pose::Rust {
        // The animate `bdb60` runs (lifted, or its kernel): its block names
        // the model's tag as its graph, or none.
        put(&mut w, BODY + 0x180, r.pick(&[NONE, MODEL_TAG, MODEL_TAG]));
    }
    put(&mut w, a::MASK_INIT, r.pick(&[0, 1, 0x100]));
    let nodes = r.pick(&[0, 1, 2, 5, 9]);
    put(&mut w, SKELETON + 0x48, nodes);
    put(&mut w, SKELETON + 0x4c, NODES);
    for i in 0..10 {
        half(&mut w, NODES + 0x60 * i + 4, r.pick(&[0, 1, 2, 3, 0xffff]) as u16);
    }
    put(&mut w, a::DEFAULT_ORIENTATION, DEFAULT_AT);
    put(&mut w, BODY + 0xd4, r.pick(&[NONE, 5, 5]));
    byte(&mut w, BODY + 0xd8, r.pick(&[0, 1, 1]) as u8);
    byte(&mut w, GRAPH + 0x16, r.pick(&[0, 2, 3]) as u8);
    // `e1670`: a fade only for state 1 and kind 3; kind 0 answers zero.
    byte(&mut w, BODY + 0x3dc, 0);
    // The motion queries: a mode other than 4 or 5 answers false.
    put(&mut w, MOTION_STATE, MOTION_AT);
    put(&mut w, MOTION_AT + 4, 0);
    put(&mut w, MOTION_AT + 8, r.pick(&[0, 1, 3]));
    // `1090d0`: the body's type, its descriptor and up to two levels, each
    // `+70` slot a stub or none.
    let kind = r.pick(&[0, 1, 2]);
    byte(&mut w, BODY + 0xaa, kind as u8);
    put(&mut w, sim_objects::object_walks::DESCRIPTORS + 4 * kind, DESCRIPTOR);
    let levels = r.pick(&[0, 1, 2]);
    for i in 0..levels {
        let level = LEVELS + 0x80 * i;
        put(&mut w, DESCRIPTOR + 0x84 + 4 * i, level);
        put(&mut w, level + 0x70, r.pick(&[AFTER_ROOT_SLOT, 0]));
        put(&mut w, level + 0x6c, r.pick(&[POSE_SLOT, 0]));
    }
    put(&mut w, DESCRIPTOR + 0x84 + 4 * levels, 0);
    // The leaves' constants and the pose matrix's cutoff, set or not yet.
    use engine::function_eval::constant::{ONE, SMALL};
    use engine::sim_native::pose::{POSE_INIT_FLAGS, POSE_NORM_THRESHOLD};
    image_bytes(&mut w, image, ONE, 4);
    image_bytes(&mut w, image, POSE_ONE, 4);
    image_bytes(&mut w, image, SMALL, 4);
    image_bytes(&mut w, image, engine::sim_anim::skeleton::SIGNS, 16);
    put(&mut w, POSE_INIT_FLAGS, r.pick(&[0, 1, 0x100]));
    put(&mut w, POSE_NORM_THRESHOLD, r.pick(&[0, 0x2edb_e6ff, 0x3c23_d70a]));
    let yes = |r: &mut Rng| r.pick(&[0, 1, 1, 0x100]);
    let mut stubs = vec![stub(a::ANIMATION_GRAPH, 0, GRAPH), stub(AFTER_ROOT_SLOT, 2, 0)];
    if mode == Pose::Stubs {
        stubs.push(stub(a::ANIMATE, 3, 0));
    } else {
        stubs.extend(animate_stubs(&mut r));
        stubs.push(stub(POSE_SLOT, 4, 0));
    }
    if mode != Pose::Ports {
        stubs.extend([
            Stub { xmm0: r.next(), ..stub(a::ROOT_SCALE, 0, 0) },
            stub(a::SEED_ORIENTATIONS, 2, 0),
            Stub { effect: Some((s + 0x2c, r.next())), ..stub(a::MOTION_POSITION, 0, yes(&mut r)) },
            Stub { effect: Some((s + 0x64, r.next())), second: Some((s + 0x30, r.next())), ..stub(a::MOTION_BASIS, 0, yes(&mut r)) },
        ]);
    }
    let nodes_effect = r.next() & r.pick(&[0, 0x1fe, NONE]);
    if mode == Pose::Stubs {
        // The installed host runs `1d3920`'s kernel (here its early return:
        // the record's flags have bit 9).
        stubs.push(Stub { effect: Some((s + 0x70, nodes_effect)), ..stub(a::COMPONENT_NODES, 3, 0) });
    }
    if mode == Pose::Stubs {
        stubs.extend([
            stub(a::PARENT_NODE, 1, PARENT_BODY + 0x180),
            stub(a::HAS_ANIMATION, 0, yes(&mut r)),
            stub(a::ATTACHED, 0, r.pick(&[0, 0, 1])),
            stub(a::MASK_EMPTY, 0, r.pick(&[0, 0, 1])),
            stub(a::MASK_INVERT, 0, 0),
            stub(a::MASK_TRIM, 0, 0),
            Stub { edx_low: true, ..stub(a::SET_FLAG, 0, 0) },
            stub(a::ANIMATION_VALID, 0, yes(&mut r)),
            stub(a::AFTER_ROOT, 1, 0),
            stub(a::ROOT_TRANSFORM, 5, 0),
            stub(a::POSE_MATRIX, 2, 0),
            stub(a::COMPOSE, 1, 0),
        ]);
    }
    let case = Case {
        point: points::OBJECT_NODE_MATRICES.base,
        writes: &w,
        regs: Regs { eax: 0x1111, ecx: 0x2222, edx: 0x3333, ebx: 0x4444, ebp: 0x5555, esi: 0x6666, edi: 0x7777, ..Default::default() },
        stack: &[OBJECT],
        stubs: &stubs,
        watch: &[
            (BODY + 4, 4),
            // The orientations at `+200` and `+540` and the matrices at `+300`.
            (BODY + 0x200, 0x500),
            (s + 0x10, 0xe8),
            (a::MASK - 4, 0x24),
            (a::MASK_INIT, 4),
            (a::SHARED_ORIENTATIONS, 0x20 * 10),
            (POSE_NORM_THRESHOLD, 8),
        ],
    };
    let entry: &EntryFn = match mode {
        Pose::Stubs => &pose_guest_entry,
        Pose::Rust => &pose_rust_entry,
        Pose::Ports => &pose_ports_entry,
    };
    check_masked(&format!("bd090 seed {seed} ({mode:?})"), &case, entry, 0)
}

#[test]
fn the_typed_node_matrices_match_bd090() {
    for seed in 1..=600 {
        if !check_pose(seed, Pose::Stubs) {
            return;
        }
    }
}

/// The installed host: no guest call for the pose matrix, the composition,
/// the root transform, the getters or the after-root dispatcher, and the
/// walk (or, where it declines, the node by node leaves) leaving the
/// matrices and the cutoff the lifted loop leaves.
#[test]
fn the_installed_node_matrices_with_rust_leaves_match_bd090() {
    for seed in 1..=600 {
        if !check_pose(seed, Pose::Rust) {
            return;
        }
    }
}

/// The installed host with the pose callees' ports on, each taking its
/// call: the guest calls left are the animate's four callees and the type
/// slots.
#[test]
fn the_installed_node_matrices_with_the_ports_on_match_bd090() {
    for seed in 1..=600 {
        if !check_pose(seed, Pose::Ports) {
            return;
        }
    }
}

/// In play the host runs its leaves under the MXCSR the entry carries
/// (`Cx::mxcsr`, set by `hooks::entry`); one that unmasks an exception
/// keeps every callee a guest call.
#[test]
fn the_installed_host_runs_under_the_entrys_mxcsr() {
    let cx = |mxcsr| Cx::with_mxcsr(std::sync::Mutex::new(FakeGuest::new()), Regs::default(), mxcsr);
    for mxcsr in [0x1f80, 0x1fa0, 0x9fc0] {
        let h = Calls::pose(&cx(mxcsr), true);
        assert_eq!((h.mxcsr, h.leaves), (mxcsr, Leaves::Pose { ports: true }), "{mxcsr:#x}");
    }
    let h = logging::gap::carry_on(|| Calls::pose(&cx(0x1d80), true));
    assert_eq!((h.mxcsr, h.leaves), (0x1d80, Leaves::Guest), "an unmasked exception: a gap");
}

// `bdb60`.

/// The animate's guest callees, stubbed on both sides: the graph element,
/// the base pose, the layers and the blend.
fn animate_stubs(r: &mut Rng) -> [Stub; 4] {
    [
        stub(a::GRAPH_ELEMENT, 1, r.next()),
        stub(a::BASE_POSE, 7, r.next()),
        stub(a::LAYERS, 6, r.next()),
        stub(a::BLEND, 2, r.next()),
    ]
}

fn animate_stubs_entry(cx: Cx) -> EntryFuture {
    let h = NestedCalls::new(&cx, false);
    Box::pin(animate_with(cx, h))
}

fn animate_rust_entry(cx: Cx) -> EntryFuture {
    let h = NestedCalls::new(&cx, true);
    Box::pin(animate_with(cx, h))
}

const BLOCK: u32 = 0x0066_5800;
const MASK_AT: u32 = 0x0066_5900;
const OUT: u32 = 0x0066_5a00;

/// One seeded `bdb60`: with `rust`, the type pose `109050` runs its kernel
/// on the typed side and its lifted body on the lifted side, its `+6c`
/// slots stubs; else `109050` is a stub on both. The count trim `13e530`
/// is Rust on the typed side always. `eax` is compared, and the x87 and
/// SSE state the lifted body leaves.
fn check_animate(seed: u32, rust: bool) -> bool {
    let mut r = Rng::new(seed);
    let mut w = Writes::new();
    objects(&mut w);
    fill(&mut w, BODY, 0x200, &mut r);
    fill(&mut w, BLOCK, 0x70, &mut r);
    // A mask of up to 64 nodes, its words zero or not, and the word
    // before it (`13e530` with a count of 0 reads it).
    fill(&mut w, MASK_AT - 4, 0x24, &mut r);
    for k in 0..2 {
        if r.pick(&[0, 1]) == 0 {
            put(&mut w, MASK_AT + 4 * k, 0);
        }
    }
    put(&mut w, points::TAG_ENTRIES.base, TAGS);
    put(&mut w, TAGS + (MODEL_TAG & 0xffff) * 16 + 8, MODEL);
    put(&mut w, BLOCK, r.pick(&[NONE, MODEL_TAG, MODEL_TAG, MODEL_TAG]));
    put(&mut w, BLOCK + 0x68, r.pick(&[NONE, 7, 7, 7]));
    half(&mut w, BLOCK + 6, r.pick(&[0xffff, 1, 2, 3]) as u16);
    byte(&mut w, BLOCK + 0x65, r.pick(&[0, 0, 1]) as u8);
    byte(&mut w, BLOCK + 0x67, r.pick(&[0, 1, 2, 3]) as u8);
    // `109050`: the body's type, its descriptor and up to two levels, each
    // `+6c` slot a stub or none.
    let kind = r.pick(&[0, 1, 2]);
    byte(&mut w, BODY + 0xaa, kind as u8);
    put(&mut w, sim_objects::object_walks::DESCRIPTORS + 4 * kind, DESCRIPTOR);
    let levels = r.pick(&[0, 1, 2]);
    for i in 0..levels {
        let level = LEVELS + 0x80 * i;
        put(&mut w, DESCRIPTOR + 0x84 + 4 * i, level);
        put(&mut w, level + 0x6c, r.pick(&[POSE_SLOT, 0]));
    }
    put(&mut w, DESCRIPTOR + 0x84 + 4 * levels, 0);
    let mut stubs = animate_stubs(&mut r).to_vec();
    stubs.push(if rust { stub(POSE_SLOT, 4, 0) } else { stub(a::TYPE_POSE, 3, r.next()) });
    let count = r.pick(&[0, 1, 5, 31, 32, 33, 40, 64]);
    let mask = r.pick(&[0, MASK_AT, MASK_AT]);
    let case = Case {
        point: points::OBJECT_ANIMATE.base,
        writes: &w,
        regs: Regs { eax: count, ecx: mask, edx: OBJECT, ebx: 0x4444, ebp: 0x5555, esi: 0x6666, edi: 0x7777, ..Default::default() },
        stack: &[SKELETON, BLOCK, OUT],
        stubs: &stubs,
        // The saved registers, the arguments and the mask.
        watch: &[(STACK - 0x10, 0x20), (MASK_AT, 0x20)],
    };
    let entry: &EntryFn = if rust { &animate_rust_entry } else { &animate_stubs_entry };
    check_balanced(&format!("bdb60 seed {seed} (rust {rust})"), &case, entry, u32::MAX)
}

#[test]
fn the_typed_animate_matches_bdb60() {
    for seed in 1..=600 {
        if !check_animate(seed, false) {
            return;
        }
    }
}

/// The type pose `109050` as Rust (its kernel), as the installed entry
/// runs it.
#[test]
fn the_typed_animate_with_the_type_pose_in_rust_matches_bdb60() {
    for seed in 1..=600 {
        if !check_animate(seed, true) {
            return;
        }
    }
}

// `1c6440` with the preload on.

const CHANNEL: u32 = 0x0066_5b00;
const GRAPH_DEF: u32 = 0x0066_6800;
const PARENT_DEF: u32 = 0x0066_6900;
const ELEMENTS: u32 = 0x0066_6a00;
const PARENT_ELEMENTS: u32 = 0x0066_7200;
const SLOTS: u32 = 0x0066_6d00;
const TABLE: u32 = 0x0066_6e00;
const GRAPH_TAG: u32 = 0xe3e3_000c;
const PARENT_TAG: u32 = 0xe3e3_000d;

fn graph_entry(cx: Cx) -> EntryFuture {
    Box::pin(async move {
        let h = Calls::pose_under(&cx, true, harness_mxcsr());
        let e = cx.entry();
        let eax = h.graph_element(e.esp, e.ecx).await.expect("the dry pass reads");
        let ret: guest_layout::entry::EntryResult = Ok(Ret::new(eax, 0));
        ret
    })
}

/// Six elements at `at`: the streamed flag `+16` bit 4, the resource index
/// `+24`, an alias `+30` and the next variant `+32` (always later, so each
/// chain ends).
fn graph_elements(w: &mut Writes, r: &mut Rng, at: u32) {
    fill(w, at, 6 * 0x6c, r);
    for i in 0..6 {
        let e = at + i * 0x6c;
        byte(w, e + 0x16, (r.next() as u8 & !0x10) | r.pick(&[0, 0x10, 0x10]) as u8);
        put(w, e + 0x24, r.pick(&[0, 1, 2, 3]));
        let alias = r.next() % 6;
        half(w, e + 0x30, r.pick(&[0xffff, 0xffff, alias]) as u16);
        let next = if i < 5 { r.pick(&[0xffff, i + 1, 5]) } else { 0xffff };
        half(w, e + 0x32, next as u16);
    }
}

/// One seeded `1c6440` as the installed `bd090`'s host runs it when the
/// leaf port declines: the element and the preload in Rust, each cache
/// request `1236f0` a stub on both sides; `eax` the element.
fn check_graph(seed: u32) -> bool {
    let mut r = Rng::new(seed);
    let mut w = Writes::new();
    put(&mut w, points::TAG_ENTRIES.base, TAGS);
    put(&mut w, TAGS + (GRAPH_TAG & 0xffff) * 16 + 8, GRAPH_DEF);
    put(&mut w, TAGS + (PARENT_TAG & 0xffff) * 16 + 8, PARENT_DEF);
    let index = r.pick(&[0, 1, 2, 0xffff]);
    let slot = r.pick(&[0xffff, 0xffff, 0, 1]);
    put(&mut w, CHANNEL, GRAPH_TAG);
    put(&mut w, CHANNEL + 4, (index << 16) | slot);
    for (def, elements) in [(GRAPH_DEF, ELEMENTS), (PARENT_DEF, PARENT_ELEMENTS)] {
        fill(&mut w, def, 0xb4, &mut r);
        put(&mut w, def + 0x30, elements);
        put(&mut w, def + 0xb0, TABLE);
        graph_elements(&mut w, &mut r, elements);
    }
    put(&mut w, GRAPH_DEF + 0x4c, 2);
    put(&mut w, GRAPH_DEF + 0x50, SLOTS);
    fill(&mut w, SLOTS, 0x40, &mut r);
    put(&mut w, SLOTS + 4, PARENT_TAG);
    put(&mut w, SLOTS + 0x24, r.pick(&[PARENT_TAG, PARENT_TAG]));
    fill(&mut w, TABLE, 4 * 20, &mut r);
    for k in 0..4 {
        byte(&mut w, TABLE + 20 * k + 0x10, r.pick(&[0, 1, 0x80]) as u8);
    }
    for gate in callees::PRELOAD_ON {
        byte(&mut w, gate, r.pick(&[0, 1, 1, 1]) as u8);
    }
    let stubs = [stub(a::RESOURCE_REQUEST, 0, r.next())];
    let case = Case {
        point: points::ANIMATION_CHANNEL_GRAPH.base,
        writes: &w,
        regs: Regs { eax: 0x1111, ecx: CHANNEL, edx: 0x3333, ebx: 0x4444, ebp: 0x5555, esi: 0x6666, edi: 0x7777, ..Default::default() },
        stack: &[],
        stubs: &stubs,
        watch: &[(CHANNEL, 8)],
    };
    check_balanced(&format!("1c6440 seed {seed}"), &case, &graph_entry, u32::MAX)
}

#[test]
fn the_installed_hosts_graph_element_matches_1c6440() {
    for seed in 1..=600 {
        if !check_graph(seed) {
            return;
        }
    }
}

// `1d3920`.

const RECORD: u32 = 0x0066_8000;
const RIGIDS: u32 = 0x0066_8100;
const TREE: u32 = 0x0066_8200;
const TREE_NODES: u32 = 0x0066_8300;
const TREE_LINKS: u32 = 0x0066_8800;
const RIGID_PARTS: u32 = 0x0066_8900;
const XFORM: u32 = 0x0066_8c00;
const NODE_MASK: u32 = 0x0066_8d00;
const TREE_TAG: u32 = 0xe3e3_000e;
/// The shapes' and rigid bodies' virtual functions (stubs).
const SHAPE_TYPE: u32 = 0x0066_9000;
const RIGID_TRANSFORM: u32 = 0x0066_9010;

fn nodes_stubs_entry(cx: Cx) -> EntryFuture {
    let h = NestedCalls { calls: Calls::new(&cx), rust: true };
    Box::pin(component_nodes_with(cx, h))
}

fn nodes_rust_entry(cx: Cx) -> EntryFuture {
    let h = NestedCalls { calls: Calls::pose_under(&cx, false, harness_mxcsr()), rust: true };
    Box::pin(component_nodes_with(cx, h))
}

fn tree_entry(cx: Cx) -> EntryFuture {
    let h = LeafCalls { calls: Calls::pose_under(&cx, false, harness_mxcsr()) };
    Box::pin(node_tree_with(cx, h))
}

/// The skeleton's default node records (`0x60` bytes each) and the local
/// mask `1d3d20` is handed alone.
const SKELETON_NODES: u32 = 0x0066_b000;
const LOCAL_MASK: u32 = 0x0066_b400;

/// What [`check_nodes`] runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Nodes {
    /// `1d3920`, the composition and `1d3d20` stubs on both sides.
    Stubs,
    /// `1d3920` as the installed hosts run it: the composition its Rust
    /// leaf and `1d3d20` its kernel, against their lifted bodies.
    Rust,
    /// `1d3d20` alone from node 0, the composition its Rust leaf.
    Tree,
}

/// One seeded `1d3920` or `1d3d20`: two rigid bodies over a tree of eight
/// nodes (each node's parent an earlier one or none, the child and sibling
/// links to match), each rigid body's shape and transform virtual calls
/// stubs, `1d08e0` a stub, and `1d3d20`'s inverse `141590`, basis `141e10`
/// and orientation `142360` stubs; the composition `142a60` and `1d3d20` as
/// [`Nodes`] says. `eax`, the masks, the node matrices and orientations,
/// the frame's local mask and matrix, and the x87 and SSE state are
/// compared.
fn check_nodes(seed: u32, mode: Nodes) -> bool {
    let entry = STACK;
    let s = component_nodes::frame(entry);
    let mut r = Rng::new(seed);
    let mut w = Writes::new();
    objects(&mut w);
    fill(&mut w, BODY, 0x500, &mut r);
    put(&mut w, BODY, TAG);
    put(&mut w, points::TAG_ENTRIES.base, TAGS);
    for (tag, def) in [(TAG, DEF), (MODEL_TAG, MODEL), (SKELETON_TAG, SKELETON), (TREE_TAG, TREE)] {
        put(&mut w, TAGS + (tag & 0xffff) * 16 + 8, def);
    }
    put(&mut w, DEF + 0x38, MODEL_TAG);
    put(&mut w, MODEL + 4, SKELETON_TAG);
    put(&mut w, MODEL + 0x24, TREE_TAG);
    put(&mut w, SKELETON + 0x48, r.pick(&[0, 3, 3]));
    put(&mut w, SKELETON + 0x4c, SKELETON_NODES);
    fill(&mut w, SKELETON_NODES, 8 * 0x60, &mut r);
    half(&mut w, BODY + 0x112, r.pick(&[0xffff, 0x200]) as u16);
    half(&mut w, BODY + 0x116, 0x300);
    // The tree: eight node records, each naming a node; each node's parent
    // an earlier one or none, and the child (`+a`) and sibling (`+8`)
    // links of the parents' child lists.
    put(&mut w, TREE + 0x3c, TREE_NODES);
    put(&mut w, TREE + 0xcc, TREE_LINKS);
    fill(&mut w, TREE_NODES, 8 * 0x90, &mut r);
    fill(&mut w, TREE_LINKS, 8 * 12, &mut r);
    let mut parents = [0xffff_u32; 8];
    for k in 0..8 {
        half(&mut w, TREE_NODES + 0x90 * k, r.pick(&[k, k, (k + 3) % 8, 0xffff]) as u16);
        let any = r.next() % k.max(1);
        let parent = if k == 0 { 0xffff } else { r.pick(&[0xffff, k - 1, 0, any]) };
        parents[k as usize] = parent;
        half(&mut w, TREE_LINKS + 12 * k + 6, parent as u16);
    }
    for k in 0..8u32 {
        let children: Vec<u32> = (0..8u32).filter(|&c| parents[c as usize] == k).collect();
        half(&mut w, TREE_LINKS + 12 * k + 0xa, children.first().copied().unwrap_or(0xffff) as u16);
        for (i, &c) in children.iter().enumerate() {
            half(&mut w, TREE_LINKS + 12 * c + 8, children.get(i + 1).copied().unwrap_or(0xffff) as u16);
        }
        if parents[k as usize] == 0xffff {
            half(&mut w, TREE_LINKS + 12 * k + 8, 0xffff);
        }
    }
    // The record and its rigid bodies.
    put(&mut w, RECORD + 4, r.next() & !0x200 | r.pick(&[0, 0, 0, 0x200]));
    put(&mut w, RECORD + 8, OBJECT);
    put(&mut w, RECORD + 0x70, RIGIDS);
    put(&mut w, RECORD + 0x74, r.pick(&[0, 1, 2, 2]));
    for j in 0..2 {
        let rigid = RIGIDS + 0x60 * j;
        let parts = RIGID_PARTS + 0x100 * j;
        let (shape, this) = (parts + 0x40, parts + 0x60);
        put(&mut w, rigid + 0x40, parts);
        put(&mut w, rigid + 0x48, parts + 0x80);
        put(&mut w, rigid + 0x4c, r.pick(&[0, 1, 3, 4]));
        put(&mut w, parts + 0x3c, shape);
        put(&mut w, parts + 0xc, this);
        put(&mut w, shape, parts + 0xa0);
        put(&mut w, parts + 0xa0 + 0x18, SHAPE_TYPE);
        put(&mut w, this, parts + 0xc0);
        put(&mut w, parts + 0xc0 + 0x34, RIGID_TRANSFORM);
        for i in 0..4 {
            byte(&mut w, parts + 0x80 + i, (r.next() % 8) as u8);
        }
    }
    fill(&mut w, XFORM, 0x50, &mut r);
    // The mask: most nodes free.
    fill(&mut w, NODE_MASK, 0x20, &mut r);
    let word = r.next();
    put(&mut w, NODE_MASK, r.pick(&[0, 0, 0x10, word]));
    fill(&mut w, LOCAL_MASK, 0x20, &mut r);
    image_or_one(&mut w);
    fill(&mut w, s + 0x3c, 0x54, &mut r);
    let any = r.next();
    let scale = r.pick(&[0x3f80_0000, 0x3e99_999a, 0, 0xbf00_0000, any]);
    let mut stubs = vec![
        stub(SHAPE_TYPE, 0, r.pick(&[0, 1, 6, 0x106])),
        stub(a::RIGID_NODE_MATRIX, 0, 0),
        stub(RIGID_TRANSFORM, 2, XFORM),
        stub(a::INVERT, 0, 0),
        stub(a::TO_BASIS, 0, 0),
        stub(a::TO_ORIENTATION, 0, 0),
    ];
    if mode == Nodes::Stubs {
        stubs.push(stub(a::NODE_TREE, 5, r.next()));
        stubs.push(stub(a::COMPOSE, 1, 0));
    }
    let orientations = r.pick(&[0, BODY + 0x200]);
    let entry_fn: &EntryFn = match mode {
        Nodes::Stubs => &nodes_stubs_entry,
        Nodes::Rust => &nodes_rust_entry,
        Nodes::Tree => &tree_entry,
    };
    let (point, stack) = if mode == Nodes::Tree {
        (points::PHYSICS_COMPONENT_NODE_TREE.base, vec![0, NODE_MASK, LOCAL_MASK, orientations, 8])
    } else {
        (points::PHYSICS_COMPONENT_NODES.base, vec![RECORD, NODE_MASK, scale])
    };
    let ecx = if mode == Nodes::Tree { RECORD } else { 0x2222 };
    // `1d3920`'s frame, or `1d3d20`'s top frame (its saved registers,
    // locals and matrices; below it the calls' return addresses differ).
    let frame = if mode == Nodes::Tree {
        [(node_tree::frame(entry), 0x90), (entry - 4, 4)]
    } else {
        [(s + 0x3c, 0x54), (s, 12)]
    };
    let mut watch = vec![(NODE_MASK, 0x20), (LOCAL_MASK, 0x20), (BODY + 0x200, 0x100 + 8 * 0x34), (entry - 4, 4)];
    watch.extend(frame);
    let case = Case {
        point,
        writes: &w,
        regs: Regs { eax: 0x1111, ecx, edx: 0x3333, ebx: 0x4444, ebp: 0x5555, esi: 0x6666, edi: 0x7777, ..Default::default() },
        stack: &stack,
        stubs: &stubs,
        watch: &watch,
    };
    check_balanced(&format!("{point:#x} seed {seed} ({mode:?})"), &case, entry_fn, u32::MAX)
}

/// `[45dbc0]`, the 1.0 the local matrix starts with, from the image.
fn image_or_one(w: &mut Writes) {
    if let Some(image) = Image::get() {
        image_bytes(w, image, 0x0045_dbc0, 4);
    }
}

#[test]
fn the_typed_component_nodes_match_1d3920() {
    for seed in 1..=600 {
        if !check_nodes(seed, Nodes::Stubs) {
            return;
        }
    }
}

/// The composition as its Rust leaf and the node tree as its kernel, as
/// the installed hosts run them.
#[test]
fn the_typed_component_nodes_with_the_rust_composition_and_node_tree_match_1d3920() {
    for seed in 1..=600 {
        if !check_nodes(seed, Nodes::Rust) {
            return;
        }
    }
}

#[test]
fn the_typed_node_tree_matches_1d3d20() {
    for seed in 1..=600 {
        if !check_nodes(seed, Nodes::Tree) {
            return;
        }
    }
}

// `a9820`, `a98b0` and `a9940`.

const MOTION_RECORDS: u32 = 0x0066_a000;
const MOTION_CLASSES: u32 = 0x0066_9100;
const MOTION_THIS: u32 = 0x0066_9200;
const MOTION_TABLE: u32 = 0x0066_9300;
const MOTION_OUT: u32 = 0x0066_9400;
const MOTION_OUT2: u32 = 0x0066_9440;
/// The record class's `+88` virtual function (a stub).
const MOTION_CLASS_FILL: u32 = 0x0066_9020;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Motion {
    Query,
    Position,
    Basis,
}

fn motion_query_test_entry(cx: Cx) -> EntryFuture {
    Box::pin(motion_query_entry(cx))
}

fn motion_position_test_entry(cx: Cx) -> EntryFuture {
    Box::pin(motion_position_entry(cx))
}

fn motion_basis_test_entry(cx: Cx) -> EntryFuture {
    Box::pin(motion_basis_entry(cx))
}

/// One seeded motion call: the object attached or not, with motion or
/// not; the mode 4, 5 or another; the record index none or one of four,
/// live or not, of one of two classes whose `+88` is a stub that answers
/// zero or not and writes the out record's flags and one word. `eax`, the
/// out records and the frame above the virtual call's (the saved
/// registers, the record, the query's return address) are compared.
fn check_motion(seed: u32, which: Motion) -> bool {
    let entry = STACK;
    let mut r = Rng::new(seed);
    let mut w = Writes::new();
    objects(&mut w);
    fill(&mut w, BODY, 0x200, &mut r);
    let other = r.next();
    put(&mut w, BODY + 0x14, r.pick(&[NONE, NONE, NONE, other]));
    let flags = r.next() as u8 & !1;
    byte(&mut w, BODY + 0xd8, flags | r.pick(&[1, 1, 1, 0]) as u8);
    let index = (r.next() & !0x3ff) | (r.next() % 4);
    put(&mut w, BODY + 0xd4, r.pick(&[index, index, index, NONE]));
    put(&mut w, motion::STATE, GLOBALS);
    put(&mut w, GLOBALS + 4, MOTION_RECORDS);
    put(&mut w, GLOBALS + 8, r.pick(&[4, 5, 4, 5, 3, 0x104]));
    fill(&mut w, MOTION_RECORDS + 0x20ac, 4 * 0x20 + 0x20, &mut r);
    for k in 0..4 {
        let rec = MOTION_RECORDS + 0x20 * k + 0x20ac;
        byte(&mut w, rec + 6, r.pick(&[0, 1, 0x80, 1]) as u8);
        half(&mut w, rec + 4, r.pick(&[0, 1, 1]) as u16);
    }
    put(&mut w, motion::CLASSES, MOTION_CLASSES);
    for class in 0..2 {
        let this = MOTION_THIS + 0x10 * class;
        put(&mut w, MOTION_CLASSES + 4 + 4 * class, this);
        put(&mut w, this, MOTION_TABLE);
    }
    put(&mut w, MOTION_TABLE + 0x88, MOTION_CLASS_FILL);
    fill(&mut w, MOTION_OUT, 0x80, &mut r);
    let s = motion::frame(entry);
    fill(&mut w, s - 0x10, 0x10 + 0x2c, &mut r);
    // The record the class fills: the query's argument, or the frame's.
    let out = if which == Motion::Query { MOTION_OUT2 } else { s + 4 };
    let word_at = r.pick(&[4, 8, 0x10, 0x1c, 0x24]);
    let fill_stub = Stub {
        effect: Some((out, r.pick(&[0, 1, 2, 3, 0xff]))),
        second: Some((out + word_at, r.next())),
        ..stub(MOTION_CLASS_FILL, 3, r.pick(&[0, 1, 0x100, 0xabcd_0001]))
    };
    let (stack, point, e): (&[u32], u32, &EntryFn) = match which {
        Motion::Query => (&[MOTION_OUT2], points::OBJECT_REPLICATED_READ.base, &motion_query_test_entry),
        Motion::Position => (&[], points::OBJECT_MOTION_POSITION.base, &motion_position_test_entry),
        Motion::Basis => (&[], points::OBJECT_MOTION_BASIS.base, &motion_basis_test_entry),
    };
    let ebx = r.next();
    // Above the virtual call's return address and arguments, which the
    // typed side writes as its host does.
    let frame = if which == Motion::Query { (entry - 8, 8) } else { (s - 0x10, 0x10 + 0x2c) };
    let case = Case {
        point,
        writes: &w,
        regs: Regs { eax: 0x1111, ecx: OBJECT, edx: 0x3333, ebx, ebp: 0x5555, esi: MOTION_OUT, edi: MOTION_OUT + 0x20, ..Default::default() },
        stack,
        stubs: &[fill_stub],
        watch: &[(MOTION_OUT, 0x80), frame],
    };
    check_masked(&format!("{which:?} seed {seed}"), &case, e, u32::MAX)
}

#[test]
fn the_typed_motion_query_matches_a9820() {
    for seed in 1..=600 {
        if !check_motion(seed, Motion::Query) {
            return;
        }
    }
}

#[test]
fn the_typed_motion_position_matches_a98b0() {
    for seed in 1..=600 {
        if !check_motion(seed, Motion::Position) {
            return;
        }
    }
}

#[test]
fn the_typed_motion_basis_matches_a9940() {
    for seed in 1..=600 {
        if !check_motion(seed, Motion::Basis) {
            return;
        }
    }
}

// `bd970`.

const LAYER_BLOCK: u32 = 0x0066_b800;
const LAYER_GRAPH: u32 = 0x0066_b900;
const LAYER_RECORDS: u32 = 0x0066_ba00;
const CHANNEL_GRAPH: u32 = 0x0066_bb00;
const LAYER_ELEMENT: u32 = 0x0066_bc00;
const LAYER_TIME: u32 = 0x0066_bd00;
const EMPTY_GRAPH: u32 = 0x0066_be00;
const LAYER_GRAPH_TAG: u32 = 0xe3e3_0010;
const CHANNEL_GRAPH_TAG: u32 = 0xe3e3_0011;

fn layers_test_entry(cx: Cx) -> EntryFuture {
    Box::pin(layers_with(cx, harness_mxcsr(), X87_CONTROL))
}

/// One seeded `bd970`: up to three layers, each with or without a preload
/// clip, a function name, and mode 0, 1 or another; `1cb410` answering
/// zero or not and writing the channel's graph and clip; the element's
/// frame count, the function's value, the tick and the object handle
/// (negative sums take the `fadd` of 2^32), and `_CIfmod`'s answer seeded.
/// Every callee is a stub. `eax`, the frame (saved registers, channel,
/// index, clip, operands) and the x87 status word at each call and the
/// return are compared (`check_x87`).
fn check_layers(seed: u32) -> bool {
    let Some(image) = Image::get() else {
        return false;
    };
    let entry = STACK;
    let s = layers::frame(entry);
    let mut r = Rng::new(seed);
    let mut w = Writes::new();
    fill(&mut w, s - 0x40, 0x40 + 0x48, &mut r);
    put(&mut w, points::TAG_ENTRIES.base, TAGS);
    put(&mut w, TAGS + (LAYER_GRAPH_TAG & 0xffff) * 16 + 8, LAYER_GRAPH);
    put(&mut w, TAGS + (CHANNEL_GRAPH_TAG & 0xffff) * 16 + 8, CHANNEL_GRAPH);
    // bd9e0 looks up the low half and reads the count before checking
    // for NONE. Give slot 0xffff an empty graph in both memory models.
    put(&mut w, TAGS + (NONE & 0xffff) * 16 + 8, EMPTY_GRAPH);
    put(&mut w, EMPTY_GRAPH + 0x44, 0);
    fill(&mut w, LAYER_BLOCK, 0x80, &mut r);
    put(&mut w, LAYER_BLOCK + 0x68, r.pick(&[LAYER_GRAPH_TAG, LAYER_GRAPH_TAG, LAYER_GRAPH_TAG, NONE]));
    put(&mut w, LAYER_GRAPH + 0x44, r.pick(&[0, 1, 2, 3, 3]));
    put(&mut w, LAYER_GRAPH + 0x48, LAYER_RECORDS);
    fill(&mut w, LAYER_RECORDS, 3 * 20, &mut r);
    for k in 0..3 {
        let rec = LAYER_RECORDS + 20 * k;
        let clip = r.next() & 0xffff | r.pick(&[0xffff, 0xffff, 2, 7]) << 16;
        put(&mut w, rec + 4, clip);
        let name = r.next();
        put(&mut w, rec + 0xc, r.pick(&[0, name, name]));
        half(&mut w, rec + 0xa, r.pick(&[0, 1, 1, 2]) as u16);
    }
    fill(&mut w, LAYER_ELEMENT, 0x20, &mut r);
    half(&mut w, LAYER_ELEMENT + 0x14, r.pick(&[1, 30, 0, 0xfffd, 0x7fff]) as u16);
    put(&mut w, 0x0051_0c54, LAYER_TIME);
    let seconds = r.pick(&[0x3d08_8889, 0x3c88_8889, 0x3f80_0000]);
    put(&mut w, LAYER_TIME + 4, seconds);
    let tick = r.next();
    put(&mut w, LAYER_TIME + 8, r.pick(&[tick & 0xffff, tick, 0x7fff_fff0, 0x8000_0000]));
    for at in [0x0045_dbb8, 0x0045_dbc0, 0x0045_dc6c] {
        image_bytes(&mut w, image, at, 4);
    }
    let value = r.pick(&[0x3f80_0000, 0x3f00_0000, 0, 0x3eaa_aaab, 0xbf40_0000]);
    let frame = f32::from_bits(r.next() & 0x3fff_ffff | r.pick(&[0, 0x8000_0000]));
    let object = r.pick(&[OBJECT, 0xffff_fff0, 0x8000_0001]);
    let packed = r.next() & 0xffff | r.pick(&[3, 0x10]) << 16;
    let stubs = [
        stub(a::GRAPH_RESOLVE, 1, 0),
        Stub {
            effect: Some((s + 0x28, CHANNEL_GRAPH_TAG)),
            second: Some((s + 0x2c, packed)),
            ..stub(a::CHANNEL_SET, 6, r.pick(&[0, 1, 1, 0x100, 0x201]))
        },
        stub(a::GRAPH_ELEMENT, 1, LAYER_ELEMENT),
        Stub { effect: Some((s + 0x10, value)), ..stub(a::FUNCTION_VALUE, 3, r.pick(&[0, 1])) },
        stub(a::CHANNEL_FRAME, 1, 0),
        stub(a::CHANNEL_EVALUATE, 4, 0),
        Stub { st_pops: 2, st0: Some(guest_layout::entry::f80_from_f32(frame)), ..stub(a::FMOD, 0, r.next()) },
    ];
    let case = Case {
        point: points::OBJECT_ANIMATION_LAYERS.base,
        writes: &w,
        regs: Regs { eax: 0x1111, ecx: 0x2222, edx: 0x3333, ebx: r.next(), ebp: r.next(), esi: r.next(), edi: r.next(), ..Default::default() },
        stack: &[object, SKELETON, LAYER_BLOCK, NODE_MASK, r.pick(&[1, 8, 0x20]), BODY + 0x300],
        stubs: &stubs,
        watch: &[(s, 0x48)],
    };
    crate::lifted_diff::check_x87(&format!("bd970 seed {seed}"), &case, &layers_test_entry, u32::MAX)
}

#[test]
fn the_typed_layers_match_bd970() {
    for seed in 1..=800 {
        if !check_layers(seed) {
            return;
        }
    }
}

// Without the image: the installed host's gaps, and a running `bd090`
// under an MXCSR that unmasks an exception.

/// A stack page of the fake guests, and an address no fake guest maps.
const FAKE_STACK: u32 = 0x0010_0800;
const NOWHERE: u32 = 0xdead_0000;

/// The installed host (ports on) over `g`, its entry `ESP` at `esp`.
fn fake_host(g: FakeGuest, esp: u32) -> Calls {
    let mxcsr = 0x1f80;
    let cx = Cx::with_mxcsr(std::sync::Mutex::new(g), Regs { esp, ..Regs::default() }, mxcsr);
    Calls::pose_under(&cx, true, mxcsr)
}

fn stack_guest() -> FakeGuest {
    let mut g = FakeGuest::new();
    g.map(FAKE_STACK - 0x800, 0x1000);
    g
}

/// Polls a host method that makes no guest call to its end.
fn poll_now<F: std::future::Future>(f: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    let mut f = std::pin::pin!(f);
    match f.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("the host made a guest call"),
    }
}

/// A Rust leaf that faults (the pose matrix's record, or the return
/// address at an unmapped `ESP`) is a gap: no answer, and the call goes to
/// the guest.
#[test]
fn a_rust_leaf_that_faults_is_a_gap() {
    if logging::gap::panics() {
        return;
    }
    let c = GuestCall::new(a::POSE_MATRIX).args([NOWHERE, NOWHERE]);
    assert!(fake_host(stack_guest(), FAKE_STACK).rust(&c).is_none(), "the record faults");
    assert!(fake_host(FakeGuest::new(), NOWHERE + 0x800).rust(&c).is_none(), "the return address faults");
}

/// A getter whose kernel faults is a gap; one that reads answers `eax`.
#[test]
fn a_getter_that_faults_is_a_gap() {
    if logging::gap::panics() {
        return;
    }
    let mut g = stack_guest();
    g.map(0x0020_0000, 0x20);
    let h = fake_host(g, FAKE_STACK);
    assert!(h.rust(&GuestCall::new(a::MASK_EMPTY).ecx(NOWHERE)).is_none());
    let r = h.rust(&GuestCall::new(a::MASK_EMPTY).ecx(0x0020_0000)).expect("a mapped mask");
    assert_eq!(r.eax as u8, 1, "eight zero words");
}

/// A walk that faults is a gap and declines (the kernel then poses node by
/// node); the guest-only host declines without walking.
#[test]
fn a_walk_that_faults_declines() {
    if logging::gap::panics() {
        return;
    }
    let mut h = fake_host(stack_guest(), FAKE_STACK);
    assert!(!h.walk(NOWHERE));
    let cx = Cx::new(std::sync::Mutex::new(stack_guest()), Regs { esp: FAKE_STACK, ..Regs::default() });
    assert!(!Calls::new(&cx).walk(FAKE_STACK - 0x100));
}

/// The after-root and type pose dispatchers, the animate and `1c6440`'s
/// element: a frame (or a dry pass) that faults is a gap, `None`, and the
/// call goes to the guest.
#[test]
fn a_frame_that_faults_is_a_gap() {
    if logging::gap::panics() {
        return;
    }
    let h = fake_host(FakeGuest::new(), NOWHERE + 0x800);
    assert!(poll_now(h.dispatcher(&GuestCall::new(a::AFTER_ROOT).ebx(OBJECT).args([0]))).is_none());
    assert!(poll_now(h.dispatcher(&GuestCall::new(a::TYPE_POSE).ebx(OBJECT).args([0, 0, 0]))).is_none());
    assert!(poll_now(h.animate(&GuestCall::new(a::ANIMATE).eax(1).ecx(0).edx(OBJECT).args([0, 0, 0]))).is_none());
    let h = fake_host(stack_guest(), FAKE_STACK);
    assert!(poll_now(h.graph_element(FAKE_STACK - 4, NOWHERE)).is_none());
}

fn unmasked_entry(cx: Cx) -> EntryFuture {
    let h = Calls::pose_under(&cx, true, 0x1d80);
    Box::pin(node_matrices_with(cx, h))
}

/// A running `bd090` under an MXCSR that unmasks an exception: the root
/// transform of an object without a model, Rust under a masked one, is a
/// guest call.
#[test]
fn an_unmasked_mxcsr_makes_a_running_bd090s_leaves_guest_calls() {
    if logging::gap::panics() {
        return;
    }
    let mut g = stack_guest();
    g.put_u32(FAKE_STACK + 4, OBJECT);
    g.put_u32(points::OBJECTS.base, ARRAY);
    g.put_u32(ARRAY + DATA, DATA_PTR);
    g.put_u32(DATA_PTR + 12 + 8, BODY);
    g.map(BODY, 0x400);
    g.put_u32(BODY, TAG);
    g.put_u32(points::TAG_ENTRIES.base, TAGS);
    g.put_u32(TAGS + (TAG & 0xffff) * 16 + 8, DEF);
    // Not a biped, no model.
    g.put_u8(DEF, 1);
    g.put_u32(DEF + 0x38, NONE);
    g.put_u16(BODY + 0x116, 0x300);
    g.put_u32(BODY + 0xb4, NONE);
    g.put_u16(BODY + 0x112, 0xffff);
    g.put_u32(BODY + 0x14, NONE);
    let run = testing::run(&unmasked_entry, g, Regs { esp: FAKE_STACK, ..Regs::default() }, |_, _| Regs::default());
    run.result.clone().unwrap_or_else(|e| panic!("bd090: {e}"));
    let targets: Vec<u32> = run.calls.iter().map(|c| c.target).collect();
    assert_eq!(targets, [a::ROOT_TRANSFORM]);
}

// `bef30`.

fn attachments_fn(cx: Cx) -> EntryFuture {
    Box::pin(attachments_entry(cx))
}

/// One object's words for `bef30`: its header byte, flags, child, next
/// sibling and attachment records.
fn attachment_object(w: &mut Writes, r: &mut Rng, slot: u32, body: u32, next: u32) {
    fill(w, body, 0x140, r);
    byte(w, DATA_PTR + slot * 12 + 2, r.pick(&[0, 0, 0, 0x10]) as u8);
    let flags = (r.next() & !0x51) | r.pick(&[0, 0x10, 0x10]) | r.pick(&[0, 0x40]) | r.pick(&[0, 0, 0, 1]);
    put(w, body + 4, flags);
    put(w, body + 0x10, r.pick(&[NONE, CHILD]));
    put(w, body + 0xc, next);
    let count = r.pick(&[0, 1, 3, 4]);
    half(w, body + 0x11c, (count * 8 + (r.next() & 7)) as u16);
    half(w, body + 0x11e, 0x40);
    for k in 0..count {
        byte(w, body + 0x40 + 8 * k, r.pick(&[0, 0, 1]) as u8);
        put(w, body + 0x44 + 8 * k, r.pick(&[NONE, 0x5500_0000 | k, 0x5500_0000 | k]));
    }
}

fn check_attachments(seed: u32) -> bool {
    let mut r = Rng::new(seed);
    let mut w = Writes::new();
    objects(&mut w);
    let next = r.pick(&[NONE, SIBLING]);
    attachment_object(&mut w, &mut r, 1, BODY, next);
    attachment_object(&mut w, &mut r, 3, SIBLING_BODY, NONE);
    let stack = [OBJECT, r.pick(&[0, 1, 0x100]), r.pick(&[0, 1, 0x100]), r.pick(&[0, 1, 1]), r.pick(&[0, 0, 1])];
    let stubs = [
        stub(a::REMOVING, 0, r.pick(&[0, 0, 0, 1, 0x100])),
        stub(a::LIGHT_UNLINK, 0, 0),
        stub(a::LIGHT_LINK, 1, 0),
        stub(a::OBJECT_LIGHTS, 3, 0),
        stub(a::ATTACHMENTS, 5, 0),
    ];
    let case = Case {
        point: points::OBJECT_ATTACHMENTS.base,
        writes: &w,
        regs: Regs { eax: 0x1111, ecx: 0x2222, edx: 0x3333, ebx: 0x4444_4444, ebp: 0x5555, esi: 0x6666, edi: 0x7777, ..Default::default() },
        stack: &stack,
        stubs: &stubs,
        watch: &[(STACK + 4, 0x14)],
    };
    check_recursive(&format!("bef30 seed {seed}"), &case, &attachments_fn)
}

#[test]
fn the_typed_attachments_match_bef30() {
    for seed in 1..=400 {
        if !check_attachments(seed) {
            return;
        }
    }
}

fn word(ram: &mut ir::interp::FlatMemory, at: u32) -> u32 {
    let mut b = [0; 4];
    ram.read(at, &mut b).unwrap_or_else(|e| panic!("lifted: read {at:#x}: {e:?}"));
    u32::from_le_bytes(b)
}

/// `lifted_diff::check_masked` with `eax` not compared, for an entry that
/// calls itself: the first instruction runs, and every later arrival at a
/// stub's address (the entry's own included) is the stub. The stubs here
/// answer one `eax` and at most one effect.
fn check_recursive(name: &str, case: &Case<'_>, entry: &EntryFn) -> bool {
    let Some(image) = Image::get() else { return false };
    let mut code = image.original();
    code.prime(case.point);
    let mut ram = image.ram.clone();
    for (at, bytes) in case.writes {
        assert!(ram.load(*at, bytes), "{name}: {at:#x} is outside the image's RAM");
    }
    assert!(ram.load(STACK, &HARNESS_EXIT.to_le_bytes()));
    for (i, v) in case.stack.iter().enumerate() {
        assert!(ram.load(STACK + 4 + 4 * i as u32, &v.to_le_bytes()));
    }
    let g = case.regs;
    let mut cpu = Cpu { eip: case.point, ..Cpu::default() };
    cpu.x87.control = 0x027f;
    cpu.gpr = [g.eax, g.ecx, g.edx, g.ebx, STACK, g.ebp, g.esi, g.edi];
    let mut lifted: Vec<(u32, [u32; 8], Vec<u32>)> = Vec::new();
    let mut steps = 0u32;
    while cpu.eip != HARNESS_EXIT {
        steps += 1;
        assert!(steps < 400_000, "{name}: the lifted body ran past 400000 steps at {:#x}", cpu.eip);
        let stub = if steps > 1 { case.stubs.iter().find(|s| s.target == cpu.eip) } else { None };
        if let Some(stub) = stub {
            let esp = cpu.gpr[4];
            let args = (0..stub.args as u32).map(|i| word(&mut ram, esp + 4 + 4 * i)).collect();
            lifted.push((stub.target, cpu.gpr, args));
            cpu.eip = word(&mut ram, esp);
            cpu.gpr[4] = esp + 4 + stub.pop;
            cpu.gpr[0] = stub.eax;
            if let Some((at, v)) = stub.effect {
                assert!(ram.load(at, &v.to_le_bytes()));
            }
            continue;
        }
        step(&mut code, &mut cpu, &mut ram).unwrap_or_else(|e| panic!("{name}: the lifted body: {e}"));
    }
    let popped = cpu.gpr[4] - STACK - 4;

    let mut t = FakeGuest::new();
    t.map(STACK - 0x3000, 0x3800);
    for &(at, len) in case.watch {
        t.map(at, len);
    }
    for (at, bytes) in case.writes {
        t.put(*at, bytes);
    }
    for (i, v) in case.stack.iter().enumerate() {
        t.put_u32(STACK + 4 + 4 * i as u32, *v);
    }
    let regs = Regs { esp: STACK, ..case.regs };
    let run = testing::run(entry, t, regs, |c: &GuestCall, mem| {
        let stub = case
            .stubs
            .iter()
            .find(|s| s.target == c.target)
            .unwrap_or_else(|| panic!("{name}: the typed entry called {:#x}, which is no stub", c.target));
        if let Some((at, v)) = stub.effect {
            mem.write(at, &v.to_le_bytes()).unwrap_or_else(|e| panic!("{name}: effect at {at:#x}: {e:?}"));
        }
        Regs { eax: stub.eax, ecx: c.ecx.unwrap_or_default(), ..Default::default() }
    });
    let ret = run.result.clone().unwrap_or_else(|e| panic!("{name}: the typed entry: {e}"));
    assert_eq!(u32::from(ret.pop), popped, "{name}: the bytes popped");
    assert_eq!(run.calls.len(), lifted.len(), "{name}: the callouts' count: {:?}", run.calls);
    for (i, (t, (target, gpr, args))) in run.calls.iter().zip(&lifted).enumerate() {
        let at = format!("{name}: callout {i} ({:#x})", t.target);
        assert_eq!(t.target, *target, "{at}: target");
        for (what, set, l) in [
            ("eax", t.eax, gpr[0]),
            ("ecx", t.ecx, gpr[1]),
            ("edx", t.edx, gpr[2]),
            ("ebx", t.ebx, gpr[3]),
            ("esi", t.esi, gpr[6]),
            ("edi", t.edi, gpr[7]),
        ] {
            if let Some(v) = set {
                assert_eq!(v, l, "{at}: {what}");
            }
        }
        assert_eq!(&t.args, args, "{at}: stack arguments");
    }
    for &(at, len) in case.watch {
        let mut l = vec![0; len as usize];
        ram.read(at, &mut l).unwrap();
        let t = run.guest.bytes(at, len as usize).unwrap_or_else(|e| panic!("{name}: typed read {at:#x}: {e:?}"));
        assert_eq!(l, t, "{name}: memory {at:#x}+{len:#x}");
    }
    true
}
