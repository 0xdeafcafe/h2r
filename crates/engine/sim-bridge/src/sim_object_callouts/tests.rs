//! The thirteen typed entries against their lifted bodies (`crate::lifted_diff`;
//! needs `H2_XBE`, else each differential passes without running), over
//! seeded worlds. Every guest callee is a stub on both sides, the type
//! slots and the collector's passes at addresses the world's tables name;
//! the stack probe `320560` (`chkstk`) and, under `bf380`, its gate `bf1c0` (Rust on
//! the typed side) run in the interpreter on the lifted side.
//! Each case compares the callee log (target, the registers the typed call
//! sets, the stack words), `eax`, the bytes popped and the watched memory
//! (the frame words retail leaves below `E`, the argument slots, the
//! globals and body bytes each writes), and holds the lifted x87 stack and
//! MXCSR controls to their start. Without the image each case still runs
//! the typed entry over exactly the memory it writes, and holds every
//! guest call to retail's `ESP` at the callee.

use super::*;
use crate::lifted_diff::{Answer, Case, Rng, STACK, Stub, Writes, check_balanced, check_image, put, putf};
use guest_layout::entry::{EntryFn, testing};
use guest_layout::testing::FakeGuest;
use sim_objects::object_callouts::{
    CLUSTER_FIRST_COLLIDEABLE, CLUSTER_FIRST_OTHER, CLUSTER_FLOOD, COLLECT_GATE, COLLECT_TABLE, DEFERRED_FIRE_ONE, DESCRIPTORS,
    FLOOD_EPOCH, HEAP_STATE, ITERATOR_NEXT, LIST_COLLIDEABLE, LIST_OTHER, PHASE_STATE, REPLICATED_ATTACHED, REPLICATED_MOTION,
    REPLICATED_POSITION, REPLICATED_READ, REPLICATED_REPORT, VISIT_ACTIVE, VISIT_MARKS, ZERO,
};

const ARRAY: u32 = 0x0060_0000;
const DATA_AT: u32 = 0x0060_0100;
const BODIES: u32 = 0x0060_1000;
const BODY: u32 = 0x400;
const DESC: u32 = 0x0060_4000;
const TYPES: u32 = 0x0060_4200;
const STATE: u32 = 0x0060_5000;
const HEAP: u32 = 0x0060_5100;
const TOP: u32 = 0x0060_5200;
const LOCATION: u32 = 0x0060_6000;
const CENTRE: u32 = 0x0060_6010;
const OUT: u32 = 0x0060_6100;
const ARRAY_A: u32 = 0x0060_7000;
const ARRAY_B: u32 = 0x0060_8000;
const RECORD: u32 = 0x20;
/// The type slots' and the passes' addresses: stubs, never executed.
const SLOTS: [u32; 3] = [0x0060_9000, 0x0060_9100, 0x0060_9200];
const PRES: [u32; 3] = [0x0060_a000, 0x0060_a100, 0x0060_a200];
const MAINS: [u32; 3] = [0x0060_b000, 0x0060_b100, 0x0060_b200];
const NONE: u32 = u32::MAX;
const JUNK: u32 = 0xdead_beef;

/// `a9570`'s record, `fd910`'s frame, `bf380`'s and `bb050`'s `S`.
const REPLICATED_RECORD: u32 = STACK - 0x28;
const DEFERRED_LOW: u32 = STACK - 0x14;
const COLLECT_S: u32 = STACK - object_callouts::COLLECT_FRAME;
const VISIT_S: u32 = STACK - object_callouts::VISIT_FRAME;

fn handle(slot: u32) -> u32 {
    ((0xe200 + slot) << 16) | slot
}

fn body(slot: u32) -> u32 {
    BODIES + slot * BODY
}

fn put8(w: &mut Writes, at: u32, v: u8) {
    w.push((at, vec![v]));
}

fn put16(w: &mut Writes, at: u32, v: u16) {
    w.push((at, v.to_le_bytes().to_vec()));
}

fn junk(w: &mut Writes, at: u32, len: u32, r: &mut Rng) {
    w.push((at, (0..len).map(|_| r.next() as u8).collect()));
}

/// The objects array: eight slots, each body `BODY` apart.
fn world() -> Writes {
    let mut w = Writes::new();
    put(&mut w, points::OBJECTS.base, ARRAY);
    put(&mut w, ARRAY + DATA, DATA_AT);
    for slot in 0..8 {
        put(&mut w, DATA_AT + slot * 12, handle(slot) >> 16);
        put(&mut w, DATA_AT + slot * 12 + 8, body(slot));
    }
    w
}

fn regs() -> Regs {
    Regs { eax: JUNK, ecx: JUNK ^ 1, edx: JUNK ^ 2, ebx: 0x0b0b_0b0b, ebp: 0x0e0e_0e0e, esi: 0x0505_0505, edi: 0x0d0d_0d0d, ..Default::default() }
}

fn leak(answers: Vec<Answer>) -> &'static [Answer] {
    Box::leak(answers.into_boxed_slice())
}

/// Each `EntryFn` the harness runs: the entry as a boxed future.
macro_rules! entry_fns {
    ($($name:ident => $entry:ident),* $(,)?) => {
        $(
            fn $name(cx: Cx) -> EntryFuture {
                Box::pin($entry(cx))
            }
        )*
    };
}

entry_fns! {
    replicated_fn => replicated_transform_entry,
    type_new_fn => type_new_entry,
    deferred_fn => deferred_fire_entry,
    collect_fn => collect_entry,
    gate_fn => collect_gate_entry,
    gather_fn => collect_gather_entry,
    visit_fn => spatial_visit_entry,
    cluster_objects_fn => cluster_objects_entry,
    mark_object_fn => mark_object_entry,
    marker_children_fn => marker_children_entry,
    aim_candidates_fn => aim_candidates_entry,
    players_bsp_switch_fn => players_bsp_switch_entry,
    objects_initialize_fn => objects_initialize_entry,
}

/// The visit's generation, which the cases that read marks start from: the
/// active word (random), then the generation it is on (returned).
fn visit_generation(w: &mut Writes, r: &mut Rng) -> u32 {
    let generation = r.next();
    put(w, VISIT_ACTIVE, r.next());
    put(w, VISIT_ACTIVE + 4, generation);
    generation
}

/// The eight slots' marks: one in `one_in` is `generation + 1`, the rest random.
fn visit_marks(w: &mut Writes, r: &mut Rng, generation: u32, one_in: u32) {
    for slot in 0..8 {
        let marked = if r.next() % one_in == 0 { generation.wrapping_add(1) } else { r.next() };
        put(w, VISIT_MARKS + 4 * slot, marked);
    }
}

/// A stub's script of `n` answers, each `eax` one of `from` and no effect.
fn eax_script(r: &mut Rng, n: usize, from: &[u32]) -> &'static [Answer] {
    leak((0..n).map(|_| Answer { eax: r.pick(from), effect: None }).collect())
}

/// Every counter of `reached` is over `over`.
fn assert_reached(reached: &[usize], over: usize, what: &str) {
    assert!(reached.iter().all(|&n| n > over), "{what} ({reached:?})");
}

/// Each callee's `ESP` at its first instruction, as retail's pushes give
/// it: the frame below `E`, the arguments and the return address.
fn retail_esp(target: u32) -> u32 {
    match target {
        REPLICATED_ATTACHED => STACK - 0x30 - 4,
        REPLICATED_POSITION => STACK - 0x34 - 4,
        REPLICATED_READ | REPLICATED_MOTION | REPLICATED_REPORT => STACK - 0x34 - 4 - 4,
        t if SLOTS.contains(&t) => STACK - 0xc - 0xc - 4,
        ITERATOR_NEXT | DEFERRED_FIRE_ONE => STACK - 0x14 - 4 - 4,
        t if PRES.contains(&t) => COLLECT_S - 0xc - 4,
        t if MAINS.contains(&t) => COLLECT_S - 0x18 - 4,
        CLUSTER_FLOOD => VISIT_S - 0x14 - 4,
        CLUSTER_FIRST_COLLIDEABLE | CLUSTER_FIRST_OTHER => VISIT_S - 8 - 4,
        mark_walks::MARKER_TRANSFORMS => STACK - mark_walks::MARKER_CHILDREN_FRAME - 0xc - 4,
        mark_walks::DETACH => STACK - mark_walks::MARKER_CHILDREN_LOOP_FRAME - 4,
        mark_walks::ATTACH => STACK - mark_walks::MARKER_CHILDREN_LOOP_FRAME - 0xc - 4,
        mark_walks::CONE_FLOOD => AIM_S - 0x10 - 0x1c - 4,
        // `1a56c0` runs nested; these are the outermost's (depth 0), and each depth is `AIM_NEST` lower.
        mark_walks::SHOULD_AIM_AT => AIM_CALL_ESP - AIM_SHOULD_FRAME,
        mark_walks::COMPUTE_TARGETS => AIM_CALL_ESP - AIM_COMPUTE_FRAME,
        mark_walks::WORLD_POSITION | mark_walks::PLAYER_NEXT | mark_walks::SWITCH_PLAYER | mark_walks::SWITCH_AFTER => SWITCH_T - 4,
        mark_walks::SET_POSITION => SWITCH_T - 0xc - 4,
        mark_walks::POINT_TEST | mark_walks::SWITCH_MOVE => SWITCH_T - 0x10 - 4,
        mark_walks::UNIT_PLACEMENT => SWITCH_T - 8 - 4,
        t => panic!("no retail ESP for {t:#x}"),
    }
}

/// The typed entry alone over `case`'s memory and stubs, as the
/// differential runs its typed side: its result, and each guest call held
/// to retail's `ESP`.
fn typed(name: &str, case: &Case<'_>, entry: &EntryFn) -> (Ret, Vec<GuestCall>) {
    let mut g = FakeGuest::new();
    g.map(STACK - 0x3000, 0x3800);
    for &(at, len) in case.watch {
        g.map(at, len);
    }
    for (at, bytes) in case.writes {
        g.put(*at, bytes);
    }
    for (i, a) in case.stack.iter().enumerate() {
        g.put_u32(STACK + 4 + 4 * i as u32, *a);
    }
    let mut seen: Vec<u32> = Vec::new();
    let run = testing::run(entry, g, Regs { esp: STACK, ..case.regs }, |c, mem| {
        let stub = case.stubs.iter().find(|s| s.target == c.target).unwrap_or_else(|| panic!("{name}: no stub at {:#x}", c.target));
        let n = seen.iter().filter(|&&t| t == c.target).count();
        seen.push(c.target);
        let (eax, effect) = match stub.script.len() {
            0 => (stub.eax, stub.effect),
            len => {
                let a = stub.script[n.min(len - 1)];
                (a.eax, a.effect)
            }
        };
        for (at, v) in effect.into_iter().chain(stub.second) {
            mem.write(at, &v.to_le_bytes()).unwrap_or_else(|e| panic!("{name}: effect at {at:#x}: {e:?}"));
        }
        Regs { eax, ecx: c.ecx.unwrap_or_default(), ..Default::default() }
    });
    let ret = run.result.clone().unwrap_or_else(|e| panic!("{name}: the typed entry: {e}"));
    for c in &run.calls {
        let (got, want) = (c.esp(STACK), retail_esp(c.target));
        match c.target {
            // The candidate walk calls itself for an object's child: each depth's frame is `AIM_NEST` lower.
            mark_walks::SHOULD_AIM_AT | mark_walks::COMPUTE_TARGETS => {
                assert!(got <= want && (want - got) % AIM_NEST == 0, "{name}: the ESP of {:#x}: {got:#x} is not {want:#x} less whole frames", c.target)
            }
            _ => assert_eq!(got, want, "{name}: the ESP of {:#x}", c.target),
        }
    }
    (ret, run.calls)
}

/// Both sides of one case; the typed result and calls.
fn both_ret(name: &str, case: &Case<'_>, entry: &EntryFn) -> (Ret, Vec<GuestCall>) {
    let out = typed(name, case, entry);
    check_balanced(name, case, entry, u32::MAX);
    out
}

/// Both sides of one case; the typed calls.
fn both(name: &str, case: &Case<'_>, entry: &EntryFn) -> Vec<GuestCall> {
    both_ret(name, case, entry).1
}

/// `a9570` (`simulation_update_object_interpolation`): its five callees are
/// stubs held to retail's `ESP`, and the record below `E` is compared.
#[test]
fn the_typed_replicated_transform_matches_a9570() {
    let mut r = Rng::new(0x000a_9570);
    // Idle, attached, read only, a report, a report that clears.
    let mut reached = [0usize; 5];
    for case_no in 0..1500 {
        let mut w = world();
        let b = body(1);
        put(&mut w, b + 0xd8, r.pick(&[0, 1, 0x81, 0xfe, 0xff, 3]));
        let parent = r.pick(&[NONE, NONE, NONE, handle(2)]);
        put(&mut w, b + 0x14, parent);
        junk(&mut w, REPLICATED_RECORD, 0x28, &mut r);
        let other = r.next();
        let bits = r.pick(&[0, 1, 2, 3, other]);
        let first = r.pick(&[0, 0, 1, other]);
        let stubs = [
            Stub::new(REPLICATED_ATTACHED, 0, 0, r.next()),
            Stub { effect: Some((REPLICATED_RECORD, bits)), ..Stub::new(REPLICATED_READ, 1, 4, r.next()) },
            Stub::new(REPLICATED_POSITION, 0, 0, r.next()),
            Stub::new(REPLICATED_MOTION, 1, 4, r.next()),
            Stub { effect: Some((REPLICATED_RECORD, first)), ..Stub::new(REPLICATED_REPORT, 1, 4, r.next()) },
        ];
        let case = Case {
            point: points::OBJECT_REPLICATED_TRANSFORM.base,
            writes: &w,
            regs: Regs { eax: r.pick(&[handle(1), 0x1234_0001]), ebx: r.next(), ..regs() },
            stack: &[],
            stubs: &stubs,
            watch: &[(REPLICATED_RECORD, 0x28), (b + 0xd8, 4)],
        };
        let calls = both(&format!("a9570 case {case_no}"), &case, &replicated_fn);
        let targets: Vec<u32> = calls.iter().map(|c| c.target).collect();
        let path = match targets.last() {
            None => 0,
            Some(&REPLICATED_ATTACHED) => 1,
            Some(&REPLICATED_REPORT) if first == 0 => 4,
            Some(&REPLICATED_REPORT) => 3,
            _ => 2,
        };
        reached[path] += 1;
    }
    assert_reached(&reached, 50, "the cases reach every path");
}

/// The object's descriptor (its type byte `t`, from 0 to 3, picks the
/// table row) and its ancestry: up to five types, each with no slot or
/// one of three. The number of slots set.
fn type_new_world(r: &mut Rng) -> (Writes, usize) {
    let mut w = world();
    let kind = r.pick(&[0, 1, 2, 3]);
    put8(&mut w, body(1) + 0xaa, kind as u8);
    put(&mut w, DESCRIPTORS + 4 * kind, DESC);
    let len = r.pick(&[0, 1, 2, 3, 5]);
    let mut set = 0;
    for j in 0..len {
        let ty = TYPES + 0x40 * j;
        put(&mut w, DESC + 0x84 + 4 * j, ty);
        let slot = r.pick(&[0, SLOTS[0], SLOTS[1], SLOTS[2]]);
        put(&mut w, ty + 0x2c, slot);
        set += usize::from(slot != 0);
    }
    put(&mut w, DESC + 0x84 + 4 * len, 0);
    (w, set)
}

/// `108a90` (`object_type_new`): each ancestor's slot `+2c` is a stub.
#[test]
fn the_typed_type_new_matches_108a90() {
    let mut r = Rng::new(0x0010_8a90);
    let mut calls_seen = [0usize; 4];
    for case_no in 0..1500 {
        let (w, _) = type_new_world(&mut r);
        let stubs: Vec<Stub> = SLOTS
            .iter()
            .map(|&s| {
                let high = r.next() & !0xff;
                let al = r.pick(&[0, 1, 1, 1, 2, 0x80]);
                Stub::new(s, 3, 12, high | al)
            })
            .collect();
        let stack = [r.next(), r.next()];
        let case = Case {
            point: points::OBJECT_TYPE_NEW.base,
            writes: &w,
            regs: Regs { ebx: r.pick(&[handle(1), 0x4321_0001]), ..regs() },
            stack: &stack,
            stubs: &stubs,
            watch: &[(STACK + 4, 8)],
        };
        let calls = both(&format!("108a90 case {case_no}"), &case, &type_new_fn);
        calls_seen[calls.len().min(3)] += 1;
    }
    assert_reached(&calls_seen, 50, "the cases make none to three slot calls");
}

/// `fd910` (`weapons_fire_barrels`) over `baeb0` (`object_iterator_next`) and
/// `fd980` (`weapon_fire_barrels`).
#[test]
fn the_typed_deferred_fire_matches_fd910() {
    let mut r = Rng::new(0x000f_d910);
    let mut fired = 0;
    for case_no in 0..800 {
        let mut w = world();
        junk(&mut w, DEFERRED_LOW, 0x14, &mut r);
        let n = r.pick(&[0, 1, 2, 3, 5]);
        let mut answers = Vec::new();
        for _ in 0..n {
            let slot = r.pick(&[1, 2, 3, 4]);
            put(&mut w, body(slot) + 0x16c, r.pick(&[0, 1, 0xfe, 0xff]));
            answers.push(Answer { eax: body(slot), effect: Some((DEFERRED_LOW + 0xc, handle(slot))) });
        }
        answers.push(Answer { eax: 0, effect: None });
        let stubs = [
            Stub { script: leak(answers), ..Stub::new(ITERATOR_NEXT, 1, 4, 0) },
            Stub::new(DEFERRED_FIRE_ONE, 1, 4, r.next()),
        ];
        let case = Case {
            point: points::WEAPONS_DEFERRED_FIRE.base,
            writes: &w,
            regs: regs(),
            stack: &[],
            stubs: &stubs,
            watch: &[(DEFERRED_LOW, 0x14)],
        };
        let calls = both(&format!("fd910 case {case_no}"), &case, &deferred_fn);
        fired += calls.iter().filter(|c| c.target == DEFERRED_FIRE_ONE).count();
    }
    assert!(fired > 300, "the cases fire weapons ({fired})");
}

/// The heap and the objects array's counts the collector and its gate
/// read: a heap with or without a top, its free bytes on each side of
/// the thresholds, and the array's active count, maximum and high water.
fn collect_counts(w: &mut Writes, r: &mut Rng) {
    put(w, HEAP_STATE, HEAP);
    let top = r.pick(&[0, 0, TOP]);
    put(w, HEAP + 0x38, top);
    put(w, HEAP + 0x28, 0x1000);
    put(w, TOP, r.pick(&[0x1000, 0x5000, 0x2_0000]));
    let free = r.pick(&[0x100, 0x6665, 0x6666, 0xcccc, 0xcccd, 0x1_9998, 0x1_9999, 0x2_0000, 0x8_0000]);
    put(w, HEAP + 0x2c, free);
    put(w, ARRAY + 0x3c, r.pick(&[0x10, 0x79a, 0x799, 0x800]));
    put(w, ARRAY + 0x20, r.pick(&[0x800, 0x800, 0x400]));
    put(w, ARRAY + 0x38, r.pick(&[0x10, 0x733, 0x734, 0x735, 0x7cc, 0x7cd, 0x7ce, 0x800]));
}

/// The collector's world: the phase state, the heap and object counts
/// that pick the mode and that its gate `bf1c0` reads (run as Rust on the
/// typed side, lifted on the other), and up to three passes. The mode the
/// phase state asks for, none when the counts pick it.
fn collect_world(r: &mut Rng) -> (Writes, Vec<Stub>, Option<u32>) {
    let mut w = world();
    put(&mut w, PHASE_STATE, STATE);
    let asked = r.pick(&[0, 0, 1, 0x80]);
    let full = r.pick(&[0, 1]);
    put(&mut w, STATE, (r.next() & 0xff) | (asked << 8) | (full << 16) | (r.next() << 24));
    let word = r.pick(&[0, 0x1e, 0x1f, 0x31, 0x32, 0x40, 0x8000]);
    put(&mut w, STATE + 4, word);
    collect_counts(&mut w, r);
    let passes = r.pick(&[0, 1, 2, 3, 3]);
    let mut stubs = Vec::new();
    for k in 0..passes {
        let at = COLLECT_TABLE + 0x10 * k;
        put(&mut w, at - 8, r.next() & 0xf);
        put(&mut w, at - 4, r.pick(&[0, 0, 0x100, 1]));
        let pre = r.pick(&[0, PRES[k as usize]]);
        put(&mut w, at, pre);
        put(&mut w, at + 4, MAINS[k as usize]);
        stubs.push(Stub::new(PRES[k as usize], 3, 12, r.next()));
        let repeats = r.pick(&[0, 0, 1, 2]);
        let mut answers: Vec<Answer> = (0..repeats).map(|_| Answer { eax: r.next(), effect: Some((COLLECT_S + 0x12, 1 | (r.next() << 8))) }).collect();
        answers.push(Answer { eax: r.next(), effect: Some((COLLECT_S + 0x12, r.next() << 8)) });
        stubs.push(Stub { script: leak(answers), ..Stub::new(MAINS[k as usize], 6, 24, 0) });
    }
    put(&mut w, COLLECT_TABLE + 0x10 * passes + 4, 0);
    let mode = (asked & 0xff != 0).then(|| u32::from(full == 0));
    (w, stubs, mode)
}

/// `bf380` (`objects_garbage_collection`) at [`LIMITS`] (retail's): its gate
/// `bf1c0` (`objects_garbage_should_collect`) is Rust on the
/// typed side and the lifted body on the other, so the case compares the
/// gate's answers, its done byte and the two words it leaves below `S`
/// (the return address `bf449`, and `edi` in mode 3).
#[test]
fn the_typed_collect_matches_bf380() {
    let mut r = Rng::new(0x000b_f380);
    // The asked modes, the counted ones, the early end, a gate's no.
    let mut reached = [0usize; 4];
    let mut mains = 0;
    for case_no in 0..1500 {
        let (mut w, stubs, asked) = collect_world(&mut r);
        junk(&mut w, COLLECT_S - 8, 8, &mut r);
        junk(&mut w, COLLECT_S + 0x10, 8, &mut r);
        junk(&mut w, STACK - 8, 8, &mut r);
        let case = Case {
            point: points::OBJECTS_COLLECT.base,
            writes: &w,
            regs: Regs { ebx: r.next(), ecx: r.next(), edx: r.next(), ..regs() },
            stack: &[],
            stubs: &stubs,
            watch: &[(STATE, 8), (COLLECT_S - 8, 8), (COLLECT_S + 0x10, 8), (STACK - 8, 8)],
        };
        let name = format!("bf380 case {case_no}");
        let (ret, calls) = both_ret(&name, &case, &collect_fn);
        mains += calls.iter().filter(|c| MAINS.contains(&c.target)).count();
        reached[match (asked, ret.eax) {
            (Some(_), _) => 0,
            (None, ARRAY) => 2,
            (None, STATE) => 3,
            (None, _) => 1,
        }] += 1;
    }
    assert_reached(&reached[..3], 50, "the cases reach every mode");
    assert!(reached[3] > 5, "the gate says no ({reached:?})");
    assert!(mains > 150, "the cases run passes ({mains})");
}

/// `bf1c0` (`objects_garbage_should_collect`) alone: each mode, the counts on each side of its four
/// thresholds, the done byte and the `edi` mode 3 pushes.
#[test]
fn the_typed_collect_gate_matches_bf1c0() {
    let mut r = Rng::new(0x000b_f1c0);
    let done = STACK - 0x100;
    // Mode 1 or below, mode 2, mode 3 no, mode 3 yes.
    let mut reached = [0usize; 4];
    for case_no in 0..1500 {
        let mut w = world();
        put(&mut w, PHASE_STATE, STATE);
        put(&mut w, STATE, r.next());
        put(&mut w, STATE + 4, r.pick(&[0, 0x1d, 0x1e, 0x1f, 0x32, 0x8000]) | (r.next() << 16));
        collect_counts(&mut w, &mut r);
        junk(&mut w, done, 4, &mut r);
        junk(&mut w, STACK - 8, 8, &mut r);
        let mode = r.pick(&[0, 1, 2, 2, 3, 3, 3, 4, NONE, 0x8000_0002]);
        let case = Case {
            point: COLLECT_GATE,
            writes: &w,
            regs: Regs { eax: mode, ecx: r.next(), esi: done, edi: r.next(), ..regs() },
            stack: &[],
            stubs: &[],
            watch: &[(done, 4), (STACK - 8, 8), (STATE, 8)],
        };
        let name = format!("bf1c0 case {case_no}");
        let (ret, calls) = both_ret(&name, &case, &gate_fn);
        assert!(calls.is_empty(), "{name}: the gate calls nothing");
        let yes = ret.eax & 0xff != 0;
        reached[match mode as i32 {
            m if m <= 1 => 0,
            2 => 1,
            _ => 2 + usize::from(yes),
        }] += 1;
    }
    assert_reached(&reached, 10, "the cases reach every mode and answer");
}

const GLOBALS: u32 = 0x0060_d000;
const SCRATCH: u32 = 0x0060_e000;
const LONG_DATA: u32 = 0x0062_0000;
const LONG_BODIES: u32 = 0x0063_0000;
const LONG_SCRATCH: u32 = 0x0061_0000;

/// `bf240` (`objects_garbage_find`) over the world's eight slots: a root list of up to eight in
/// any order, each with or without a parent (`+14`) and a `+d4`, on a
/// client or not (the game globals' byte `+c`).
#[test]
fn the_typed_collect_gather_matches_bf240() {
    let mut r = Rng::new(0x000b_f240);
    // An empty list, none gathered, some, all.
    let mut reached = [0usize; 4];
    for case_no in 0..1500 {
        let mut w = world();
        put(&mut w, PHASE_STATE, STATE);
        put(&mut w, object_callouts::GAME_GLOBALS, GLOBALS);
        let client = r.pick(&[0, 2, 4, 4]) == 4;
        put8(&mut w, GLOBALS + 0xc, if client { 4 } else { r.pick(&[0, 2]) as u8 });
        let mut order: Vec<u32> = (0..8).collect();
        for i in (1..8).rev() {
            order.swap(i, (r.next() % (i as u32 + 1)) as usize);
        }
        let len = r.pick(&[0, 1, 2, 3, 5, 8]) as usize;
        put(&mut w, STATE + 8, if len == 0 { NONE } else { handle(order[0]) });
        let mut gathered = 0;
        for (i, &slot) in order.iter().enumerate().take(len) {
            let b = body(slot);
            let parented = r.next() % 3 == 0;
            let owned = r.next() % 3 == 0;
            gathered += usize::from(!parented && !(client && owned));
            put(&mut w, b + 0x14, if parented { handle(order[(i + 1) % 8]) } else { NONE });
            put(&mut w, b + 0xd4, if owned { r.next() & 0xff } else { NONE });
            put(&mut w, b + 0x1c, if i + 1 < len { handle(order[i + 1]) } else { NONE });
        }
        junk(&mut w, SCRATCH, 0x28, &mut r);
        let stack = [r.pick(&[0, 1, 2, 3]), SCRATCH, r.pick(&[0x2800, 0, NONE])];
        let case = Case {
            point: points::OBJECTS_COLLECT_GATHER.base,
            writes: &w,
            regs: regs(),
            stack: &stack,
            stubs: &[],
            watch: &[(SCRATCH, 0x28), (STATE, 0x10), (STACK + 4, 12)],
        };
        let name = format!("bf240 case {case_no}");
        let (ret, calls) = both_ret(&name, &case, &gather_fn);
        assert!(calls.is_empty(), "{name}: the gather calls nothing");
        assert_eq!(ret.pop, 12, "{name}: ret c");
        reached[match (len, gathered) {
            (0, _) => 0,
            (_, 0) => 1,
            (l, g) if g < l => 2,
            _ => 3,
        }] += 1;
    }
    assert_reached(&reached, 30, "the cases reach every path");
}

/// `bf240` (`objects_garbage_find`) over a list longer than retail's `800`: both stop at `800`
/// handles, with `eax` the last body read.
#[test]
fn the_typed_collect_gather_stops_at_retails_800() {
    let mut r = Rng::new(0x000b_f272);
    for case_no in 0..6 {
        let mut w = Writes::new();
        let roots = r.pick(&[0x7ff, 0x800, 0x801, 0x808]);
        put(&mut w, points::OBJECTS.base, ARRAY);
        put(&mut w, ARRAY + DATA, LONG_DATA);
        put(&mut w, PHASE_STATE, STATE);
        put(&mut w, STATE + 8, handle(0));
        put(&mut w, object_callouts::GAME_GLOBALS, GLOBALS);
        put8(&mut w, GLOBALS + 0xc, 0);
        for slot in 0..roots {
            let b = LONG_BODIES + slot * 0x100;
            put(&mut w, LONG_DATA + slot * 12 + 8, b);
            put(&mut w, b + 0x14, NONE);
            put(&mut w, b + 0x1c, if slot + 1 < roots { handle(slot + 1) } else { NONE });
        }
        junk(&mut w, LONG_SCRATCH, 0x2010, &mut r);
        let stack = [3, LONG_SCRATCH, 0x2800];
        let case = Case {
            point: points::OBJECTS_COLLECT_GATHER.base,
            writes: &w,
            regs: regs(),
            stack: &stack,
            stubs: &[],
            watch: &[(LONG_SCRATCH, 0x2010)],
        };
        let name = format!("bf240 long case {case_no}");
        let (ret, _) = both_ret(&name, &case, &gather_fn);
        assert_eq!(ret.eax, LONG_BODIES + (roots.min(0x800) - 1) * 0x100, "{name}: the last body read");
    }
}

/// One reference list of the visit's world: its array header, records
/// and stub. The handles it holds are `slot0..slot0 + 4`.
fn visit_list(w: &mut Writes, r: &mut Rng, array: u32, slot0: u32, target: u32, next_slot: u32) -> Stub {
    let data = array + 0x100;
    put(w, array + 0x24, RECORD);
    put(w, array + 0x44, data);
    let len = r.pick(&[1, 2, 4]);
    for i in 0..len {
        let rec = data + i * RECORD;
        let h = if r.next() % 16 == 0 { NONE } else { handle(slot0 + i) };
        put(w, rec + 4, h);
        put(w, rec + 8, if i + 1 < len { (0x7700 << 16) | (i + 1) } else { NONE });
        put(w, rec + 0xc, r.pick(&[0, 1, 2, 3, 31]) | (r.next() << 8));
        for k in 0..3 {
            putf(w, rec + 0x10 + 4 * k, r.float());
        }
        putf(w, rec + 0x1c, r.float().abs());
    }
    let head = r.next() % len;
    let rec = data + head * RECORD;
    let eax = if r.next() % 6 == 0 { NONE } else { handle(slot0 + head) };
    let next = if head + 1 < len { (0x7700 << 16) | (head + 1) } else { NONE };
    Stub { effect: Some((VISIT_S + 0x18, rec + 0xc)), second: Some((next_slot, next)), ..Stub::new(target, 2, 8, eax) }
}

/// `bb050` (`objects_in_sphere`): its cluster flood `14a5b0`
/// (`structure_clusters_in_sphere_recursive`) and the first-object reads
/// `b8940` (`cluster_get_first_collideable_object_and_payload`) and `b8a10`
/// (`cluster_get_first_noncollideable_object_and_payload`) are stubs.
#[test]
fn the_typed_spatial_visit_matches_bb050() {
    let mut r = Rng::new(0x000b_b050);
    // No cluster, one cluster, a flood.
    let mut reached = [0usize; 3];
    let mut found = 0;
    for case_no in 0..1500 {
        let mut w = Writes::new();
        putf(&mut w, ZERO, 0.0);
        let generation = visit_generation(&mut w, &mut r);
        put(&mut w, FLOOD_EPOCH - 4, r.next());
        put(&mut w, FLOOD_EPOCH, r.next());
        visit_marks(&mut w, &mut r, generation, 5);
        let cluster = r.pick(&[0xffff, 3, 3, 7]);
        put16(&mut w, LOCATION + 4, cluster as u16);
        for k in 0..3 {
            putf(&mut w, CENTRE + 4 * k, r.float());
        }
        junk(&mut w, OUT, 0x40, &mut r);
        // The frame, so both sides read the same cluster words.
        w.push((VISIT_S + 0x10, vec![0; 0x420]));
        put(&mut w, LIST_COLLIDEABLE, ARRAY_A);
        put(&mut w, LIST_OTHER, ARRAY_B);
        let a = visit_list(&mut w, &mut r, ARRAY_A, 0, CLUSTER_FIRST_COLLIDEABLE, VISIT_S + 0x20);
        let b = visit_list(&mut w, &mut r, ARRAY_B, 4, CLUSTER_FIRST_OTHER, VISIT_S + 0x1c);
        let radius = f32::from_bits(r.pick(&[0, 0x8000_0000, 0x3fc0_0000, 0x4040_0000, 0xbf80_0000, 0x3e80_0000]));
        let n = r.pick(&[0, 1, 2, 3, 4, 0x8000, 0x0005_0002, 0x201]);
        let pair = |r: &mut Rng| r.pick(&[3, 7, 0xffff]) | (r.pick(&[3, 9]) << 16);
        let flood =
            Stub { effect: Some((VISIT_S + 0x30, pair(&mut r))), second: Some((VISIT_S + 0x34, pair(&mut r))), ..Stub::new(CLUSTER_FLOOD, 5, 20, n) };
        let stubs = [flood, a, b];
        let stack = [
            r.pick(&[0, 1, 2, 3, NONE, 0x10]),
            r.pick(&[0, NONE, 0b0101, 0b1010, 1, 0x8000_000f]),
            LOCATION,
            CENTRE,
            radius.to_bits(),
            OUT,
            r.pick(&[0, 1, 2, 5, 16, 0x8000, 0x1_0003]),
        ];
        let case = Case {
            point: points::OBJECT_SPATIAL_VISIT.base,
            writes: &w,
            regs: regs(),
            stack: &stack,
            stubs: &stubs,
            watch: &[(OUT, 0x40), (VISIT_MARKS, 0x20), (VISIT_ACTIVE, 8), (FLOOD_EPOCH - 4, 8), (STACK + 4, 28), (VISIT_S + 0x10, 0x20)],
        };
        let name = format!("bb050 case {case_no}");
        let (ret, _) = both_ret(&name, &case, &visit_fn);
        reached[match cluster {
            0xffff => 0,
            _ if radius > 0.0 => 2,
            _ => 1,
        }] += 1;
        found += usize::from(ret.eax & 0xffff != 0);
    }
    assert_reached(&reached, 100, "the cases reach every cluster path");
    // 113 of the 1,500 find one (seed 0xbb050).
    assert!(found > 100, "the cases find objects ({found})");
}

/// The head tables and the clusters array of `bb430`'s cases.
const HEADS_A: u32 = 0x0060_c000;
const HEADS_B: u32 = 0x0060_c100;
const CLUSTER_LIST: u32 = 0x0060_c200;
/// `bb430`'s frame words: its index, `lists & 1` and the cluster.
const CLUSTER_S: u32 = STACK - mark_walks::CLUSTER_OBJECTS_FRAME;

/// One list's head table (`[heads_at]`) and reference array
/// (`[array_at]`) over clusters 0 to 3: each cluster a chain of up to
/// three references to slots 0 to 7 (repeats across lists and clusters),
/// now and then a none handle.
fn cluster_list(w: &mut Writes, r: &mut Rng, heads_at: u32, table: u32, array_at: u32, array: u32) {
    put(w, heads_at, table);
    put(w, array_at, array);
    let data = array + 0x100;
    put(w, array + 0x24, RECORD);
    put(w, array + 0x44, data);
    for cluster in 0..4 {
        let len = r.pick(&[0, 1, 2, 3]);
        let first = 4 * cluster;
        put(w, table + 4 * cluster, if len == 0 { NONE } else { (0x7700 << 16) | first });
        for i in 0..len {
            let rec = data + (first + i) * RECORD;
            let h = if r.next() % 12 == 0 { NONE } else { handle(r.next() % 8) };
            put(w, rec + 4, h);
            put(w, rec + 8, if i + 1 < len { (0x7700 << 16) | (first + i + 1) } else { NONE });
        }
    }
}

/// `bb430` (`objects_in_clusters_by_indices`); it calls no guest function.
#[test]
fn the_typed_cluster_objects_matches_bb430() {
    let mut r = Rng::new(0x000b_b430);
    // No cluster, a walk that ends, a walk that fills `out`.
    let mut reached = [0usize; 3];
    for case_no in 0..1500 {
        let mut w = Writes::new();
        let generation = visit_generation(&mut w, &mut r);
        visit_marks(&mut w, &mut r, generation, 5);
        cluster_list(&mut w, &mut r, mark_walks::HEADS_COLLIDEABLE, HEADS_A, mark_walks::LIST_COLLIDEABLE, ARRAY_A);
        cluster_list(&mut w, &mut r, mark_walks::HEADS_OTHER, HEADS_B, mark_walks::LIST_OTHER, ARRAY_B);
        for i in 0..8 {
            put16(&mut w, CLUSTER_LIST + 2 * i, r.pick(&[0, 1, 2, 3]) as u16);
        }
        junk(&mut w, OUT, 0x40, &mut r);
        junk(&mut w, CLUSTER_S + 0x10, 12, &mut r);
        let count = r.pick(&[0, 1, 2, 3, 4, 0x8000, 0xffff, 0x0003_0002]);
        let capacity = r.pick(&[0, 1, 2, 3, 16, 0x8000, 0x0001_0010]);
        let stack = [r.pick(&[0, 1, 2, 3, NONE, 0x8000_0001]), count, CLUSTER_LIST, capacity, OUT];
        let case = Case {
            point: points::OBJECT_CLUSTER_OBJECTS.base,
            writes: &w,
            regs: regs(),
            stack: &stack,
            stubs: &[],
            watch: &[(OUT, 0x40), (VISIT_MARKS, 0x20), (VISIT_ACTIVE, 8), (STACK + 4, 20), (CLUSTER_S + 0x10, 12)],
        };
        let name = format!("bb430 case {case_no}");
        let (ret, _) = both_ret(&name, &case, &cluster_objects_fn);
        let n = ret.eax & 0xffff;
        reached[if count as i16 <= 0 {
            0
        } else if n as i16 >= capacity as i16 && n != 0 {
            2
        } else {
            1
        }] += 1;
    }
    assert_reached(&reached, 100, "the cases reach every path");
}

/// `bec70` (`object_mark`); it calls no guest function.
#[test]
fn the_typed_mark_object_matches_bec70() {
    let mut r = Rng::new(0x000b_ec70);
    let mut fresh = 0;
    for case_no in 0..800 {
        let mut w = Writes::new();
        let generation = visit_generation(&mut w, &mut r);
        for slot in 0..8 {
            let marked = if r.next() % 2 == 0 { generation } else { r.next() };
            put(&mut w, VISIT_MARKS + 4 * slot, marked);
        }
        let object = (r.next() & 0xffff_0000) | (r.next() % 8);
        let case = Case {
            point: points::OBJECT_MARK.base,
            writes: &w,
            regs: Regs { eax: object, ..regs() },
            stack: &[],
            stubs: &[],
            watch: &[(VISIT_MARKS, 0x20), (VISIT_ACTIVE, 8)],
        };
        let name = format!("bec70 case {case_no}");
        let (ret, _) = both_ret(&name, &case, &mark_object_fn);
        fresh += usize::from(ret.eax & 0xff == 1);
    }
    assert!((200..600).contains(&fresh), "the cases mark and find marked ({fresh})");
}

/// `13c5a0` (`cinematic_move_attached_objects`) over `b8d30`
/// (`internal_object_get_markers_by_string_id`), `b9a90` (`object_detach`)
/// and `b8ee0` (`object_attach_to_marker`).
#[test]
fn the_typed_marker_children_matches_13c5a0() {
    let mut r = Rng::new(0x0013_c5a0);
    // The object none, no marker, a walk with no move, a walk that moves.
    let mut reached = [0usize; 4];
    for case_no in 0..1500 {
        let mut w = world();
        let generation = visit_generation(&mut w, &mut r);
        visit_marks(&mut w, &mut r, generation, 6);
        // Slot 1's children: distinct slots from 2 to 7, in a chain.
        let mut kids: Vec<u32> = (2..8).filter(|_| r.next() % 2 == 0).collect();
        if r.next() % 2 == 0 {
            kids.reverse();
        }
        put(&mut w, body(1) + 0x10, kids.first().map_or(NONE, |&s| handle(s)));
        for slot in 0..8 {
            put8(&mut w, body(slot) + 0x18, r.pick(&[3, 3, 5, 0xfd, 0x83]) as u8);
            put(&mut w, body(slot) + 0xc, NONE);
        }
        for pair in kids.windows(2) {
            put(&mut w, body(pair[0]) + 0xc, handle(pair[1]));
        }
        junk(&mut w, STACK - 0x70, 0x70, &mut r);
        let node = r.pick(&[3, 5, 0xfffd, 0xff83, 0x0001_0003]);
        let found = r.pick(&[1, 1, 1, 0, 2, 0x0007_0001]);
        let stubs = [
            Stub { effect: Some((STACK - 0x70, node)), ..Stub::new(mark_walks::MARKER_TRANSFORMS, 3, 12, found) },
            Stub::new(mark_walks::DETACH, 0, 0, r.next()),
            Stub::new(mark_walks::ATTACH, 3, 12, r.next()),
        ];
        let object = r.pick(&[handle(1), handle(1), handle(1), NONE]);
        let stack = [r.next(), r.next()];
        let case = Case {
            point: points::OBJECT_MARKER_CHILDREN.base,
            writes: &w,
            regs: Regs { eax: r.next(), esi: object, ..regs() },
            stack: &stack,
            stubs: &stubs,
            watch: &[(VISIT_MARKS, 0x20), (VISIT_ACTIVE, 8), (STACK + 4, 8), (STACK - 0x70, 4)],
        };
        let name = format!("13c5a0 case {case_no}");
        let calls = both(&name, &case, &marker_children_fn);
        reached[match calls.len() {
            _ if object == NONE => 0,
            1 if found as u16 != 1 => 1,
            1 => 2,
            _ => 3,
        }] += 1;
    }
    assert_reached(&reached, 100, "the cases reach every path");
}

/// `1a54a0` (`find_aim_assist_targets`)'s params, players array and its rows and bitmap.
const AIM_PARAMS: u32 = 0x0060_d000;
const PLAYERS_AT: u32 = 0x0060_d100;
const PLAYER_ROWS: u32 = 0x0060_d200;
const PLAYER_BITS: u32 = 0x0060_d400;
/// The point and the direction the walk's cone is cast from, three floats each.
const AIM_POINT: u32 = 0x0060_d600;
const AIM_DIRECTION: u32 = 0x0060_d640;
const PLAYER_ROW: u32 = 0x30;
/// `1a54a0`'s `S`: the clusters at `+10`, the objects at `+410`.
const AIM_S: u32 = STACK - mark_walks::AIM_CANDIDATES_FRAME;
/// The `ESP` of `1a56c0` (`find_aim_assist_targets_recursive`) as `1a54a0` calls it: its eleven arguments and the return address below the
/// call frame. A nested call (for an object's child) is entered `AIM_NEST` lower: the saved registers,
/// the eleven arguments and the return address.
const AIM_CALL_ESP: u32 = AIM_S - 0x10 - 0x2c - 4;
const AIM_NEST: u32 = 0x14 + 0x2c + 4;
/// Below `1a56c0`'s entry `ESP`: the five saved registers, then the arguments of the call and its
/// return address. `1a5910` (`aim_assist_object_should_be_aimed_at`) takes four, `1a5c00`
/// (`aim_assist_compute_targets_from_object`) seven (pushed at `1a582f` to `1a5839`).
const AIM_SHOULD_FRAME: u32 = 0x14 + 4 * 4 + 4;
const AIM_COMPUTE_FRAME: u32 = 0x14 + 7 * 4 + 4;

/// The floats a case picks an object's position, its radius and camouflage amount and the cone's point and
/// direction from.
const AIM_POSITIONS: [u32; 6] = [0, 0x3f00_0000, 0x3f80_0000, 0xbf80_0000, 0x4000_0000, 0x4120_0000];
const AIM_RADII: [u32; 7] = [0x3f80_0000, 0x4000_0000, 0x4120_0000, 0x4120_0000, 0x3f00_0000, 0, 0xbf80_0000];
const AIM_CAMOUFLAGES: [u32; 6] = [0, 0x3f00_0000, 0x3f80_0000, 0x4000_0000, 0x7fc0_0000, 0xbf80_0000];
const AIM_DIRECTIONS: [[u32; 3]; 6] = [
    [0x3f80_0000, 0, 0],
    [0, 0x3f80_0000, 0],
    [0, 0, 0x3f80_0000],
    [0x3f19_999a, 0, 0x3f4c_cccd],
    [0, 0, 0],
    [0x3f80_0000, 0x3f80_0000, 0x3f80_0000],
];

/// The cases the aim test adds to its random ones, each built so that `1a56c0` recurses.
const AIM_NESTED_CASES: usize = 60;

/// A world `1a56c0` nests in, over what [`the_typed_aim_candidates_matches_1a54a0`] wrote. The one
/// listed object is the first player's unit (slot 0, no parent: the flood lists none). Every
/// object has a header and body no flag rejects, a type that may be aimed at, a camouflage amount (`+2b0`) under one
/// where it is read, and sits on the cone's point with a radius, so the cone lets it through
/// whatever the angle, range and direction; the first `depth` objects each have the next as their
/// first child (so the walk nests `depth` deep), and some have a later sibling. What varies is the
/// type, the camouflage amount, the radius, the flag bits that do not matter, the chain and the siblings.
fn nested_aim_world(w: &mut Writes, r: &mut Rng, generation: u32) {
    let depth = 1 + r.next() % 4;
    for slot in 0..8 {
        // Not marked this walk, so the player's root is listed: `bb430` (the cluster listing) moves the
        // generation on by one before the players' roots are marked, so the seed's own generation is
        // not the one that is current then. No parents, so every object is a root.
        put(w, VISIT_MARKS + 4 * slot, generation);
        put(w, body(slot) + 0x14, NONE);
        let header = DATA_AT + slot * 12;
        put8(w, header + 2, r.next() as u8 & !0x10);
        put8(w, header + 3, r.pick(&[0, 1, 7]) as u8);
        put(w, body(slot) + 4, r.next() & !1);
        put(w, body(slot) + 0x2b0, r.pick(&[0, 0x3f00_0000, 0xbf80_0000]));
        for k in 0..3 {
            put(w, body(slot) + 0x30 + 4 * k, 0);
        }
        put(w, body(slot) + 0x3c, r.pick(&[0x3f80_0000, 0x4000_0000, 0x4120_0000]));
        let child = if slot < depth { handle(slot + 1) } else { NONE };
        let sibling = if slot > 0 && slot < 7 && r.next() % 3 == 0 { handle(slot + 1 + r.next() % (7 - slot)) } else { NONE };
        put(w, body(slot) + 0x10, child);
        put(w, body(slot) + 0xc, sibling);
    }
    // Positive angles and ranges, so the cone is open; the cone's point at the objects, whatever
    // direction it looks.
    for k in 0..8 {
        put(w, AIM_PARAMS + 4 * k, r.pick(&[0x3f80_0000, 0x4000_0000, 0x3e80_0000, 0x3fc9_0fdb]));
    }
    for k in 0..3 {
        put(w, AIM_POINT + 4 * k, 0);
    }
    let direction = AIM_DIRECTIONS[r.next() as usize % AIM_DIRECTIONS.len()];
    for (k, v) in direction.into_iter().enumerate() {
        put(w, AIM_DIRECTION + 4 * k as u32, v);
    }
    // One player, its row the first, its unit the first object.
    put(w, PLAYERS_AT + 0x38, 1);
    put(w, PLAYER_BITS, 1);
    put(w, PLAYER_ROWS + 0x2c, handle(0));
}

/// `1a54a0` with `1a56c0` running lifted on one side and ported on the other: the walk's callees are
/// `14a6d0`, `1a5910` and `1a5c00`, stubs on both. The objects have every header type (the three that
/// can be aimed at and the rest), the header and body flags that reject, a camouflage amount (`+2b0`) under one, at it,
/// over it or not a number, a position and radius that put them inside the cone or outside it, and
/// first children and next siblings, so the walk nests and steps. The answers of `1a5910` (any `al`)
/// and `1a5c00` (counts up to and over the capacity) vary, and so do the words `a`, `candidates` and
/// `b` the callees are passed.
#[test]
fn the_typed_aim_candidates_matches_1a54a0() {
    let mut r = Rng::new(0x001a_54a0);
    // Nothing the cone or the flags let through, objects `1a5910` turns down, a walk to the end, a
    // nested walk, a walk the capacity ends.
    let mut reached = [0usize; 5];
    // The random cases first, as they were; then the ones that nest on purpose (the random world
    // rarely lines a child up behind an object the cone, the flags and `1a5910` all let through).
    for case_no in 0..1500 + AIM_NESTED_CASES {
        let deliberate = case_no >= 1500;
        let mut w = world();
        let generation = visit_generation(&mut w, &mut r);
        for slot in 0..8 {
            let marked = if r.next() % 5 == 0 { generation.wrapping_add(1) } else { r.next() };
            put(&mut w, VISIT_MARKS + 4 * slot, marked);
            // A parent below the slot, so every chain ends.
            let parent = if slot > 0 && r.next() % 3 == 0 { handle(r.next() % slot) } else { NONE };
            put(&mut w, body(slot) + 0x14, parent);
            // The candidate walk's reads: the header's flags (bit 4 rejects) and type (a unit, a
            // vehicle or the one at 7 may be aimed at), the body's flags (bit 0 rejects) and camouflage amount (`+2b0`),
            // its position and radius, and the links to its first child (+10) and next sibling (+c),
            // always to a later slot.
            let header = DATA_AT + slot * 12;
            let rejected = if r.next() % 6 == 0 { 0x10 } else { 0 };
            put8(&mut w, header + 2, (r.next() as u8 & !0x10) | rejected);
            put8(&mut w, header + 3, r.pick(&[0, 1, 7, 0, 1, 7, 2, 3, 4, 5, 6]) as u8);
            let flags = r.next() & !1;
            put(&mut w, body(slot) + 4, if r.next() % 6 == 0 { flags | 1 } else { flags });
            put(&mut w, body(slot) + 0x2b0, r.pick(&AIM_CAMOUFLAGES));
            for k in 0..3 {
                put(&mut w, body(slot) + 0x30 + 4 * k, r.pick(&AIM_POSITIONS));
            }
            put(&mut w, body(slot) + 0x3c, r.pick(&AIM_RADII));
            let later = |r: &mut Rng| if slot < 7 && r.next() % 3 == 0 { handle(slot + 1 + r.next() % (7 - slot)) } else { NONE };
            let (child, sibling) = (later(&mut r), later(&mut r));
            put(&mut w, body(slot) + 0x10, child);
            put(&mut w, body(slot) + 0xc, sibling);
        }
        let floats = [0, 0x8000_0000, 0x3f80_0000, 0x4000_0000, 0xbf80_0000, 0x7fc0_0000, 0x3e80_0000, 0x4120_0000, 0x3fc9_0fdb];
        // Now and then every float zero, negative or NaN: closed.
        let closed = r.next() % 6 == 0;
        for k in 0..8 {
            let v = if closed {
                r.pick(&[0, 0x8000_0000, 0xbf80_0000, 0x7fc0_0000])
            } else if r.next() % 3 == 0 { r.pick(&floats) } else { r.pick(&[0x3f80_0000, 0x3e80_0000, 0x4120_0000, 0x3fc9_0fdb]) };
            put(&mut w, AIM_PARAMS + 4 * k, v);
        }
        for k in 0..3 {
            put(&mut w, AIM_POINT + 4 * k, r.pick(&AIM_POSITIONS));
        }
        let direction = AIM_DIRECTIONS[r.next() as usize % AIM_DIRECTIONS.len()];
        for (k, v) in direction.into_iter().enumerate() {
            put(&mut w, AIM_DIRECTION + 4 * k as u32, v);
        }
        cluster_list(&mut w, &mut r, mark_walks::HEADS_COLLIDEABLE, HEADS_A, mark_walks::LIST_COLLIDEABLE, ARRAY_A);
        cluster_list(&mut w, &mut r, mark_walks::HEADS_OTHER, HEADS_B, mark_walks::LIST_OTHER, ARRAY_B);
        // The players: up to four rows, each a unit or none.
        put(&mut w, guest_layout::global::PLAYERS.base, PLAYERS_AT);
        put(&mut w, PLAYERS_AT + 0x24, PLAYER_ROW);
        put(&mut w, PLAYERS_AT + 0x44, PLAYER_ROWS);
        put(&mut w, PLAYERS_AT + 0x38, r.pick(&[0, 1, 2, 4, 4]));
        put(&mut w, PLAYERS_AT + 0x48, PLAYER_BITS);
        put(&mut w, PLAYER_BITS, r.next() & 0xf);
        for row in 0..4 {
            put(&mut w, PLAYER_ROWS + row * PLAYER_ROW + 0x2c, if r.next() % 4 == 0 { NONE } else { handle(r.next() % 8) });
        }
        if deliberate {
            nested_aim_world(&mut w, &mut r, generation);
        }
        w.push((AIM_S, vec![0; 0x20]));
        junk(&mut w, AIM_S + 0x410, 0x40, &mut r);
        junk(&mut w, STACK - 8, 8, &mut r);
        let pair = |r: &mut Rng| r.pick(&[0, 1, 2, 3]) | (r.pick(&[0, 1, 2, 3]) << 16);
        // A deliberate case lists no cluster: its one object is the player's unit.
        let flooded = if deliberate { 0 } else { r.pick(&[0, 1, 2, 3, 4, 0x8000, 0x0001_0002]) };
        // `1a5910` answers in `al`, the rest of `eax` whatever it was; `1a5c00` the count so far, past
        // the capacity (0x40) now and then, or below zero (which `jge` does not stop at). A deliberate
        // case's answers let every object through and keep the walk going, so the children are asked.
        let should = if deliberate {
            eax_script(&mut r, 64, &[1, 0x1ff, 0xffff_ff01, 0x101, 0x80])
        } else {
            eax_script(&mut r, 16, &[0, 1, 0x100, 0x1ff, 0xffff_ff00, 0x80])
        };
        let computed = if deliberate {
            eax_script(&mut r, 64, &[0, 1, 5, 0x3f])
        } else {
            eax_script(&mut r, 16, &[0, 1, 5, 0x3f, 0x40, 0x41, NONE])
        };
        let stubs = [
            Stub { effect: Some((AIM_S + 0x10, pair(&mut r))), second: Some((AIM_S + 0x14, pair(&mut r))), ..Stub::new(mark_walks::CONE_FLOOD, 7, 28, flooded) },
            Stub { script: should, ..Stub::new(mark_walks::SHOULD_AIM_AT, 4, 0x10, 0) },
            Stub { script: computed, ..Stub::new(mark_walks::COMPUTE_TARGETS, 7, 0x1c, 0) },
        ];
        let stack = [AIM_PARAMS, r.pick(&[3, 0xffff, 0x0001_0005]), AIM_POINT, AIM_DIRECTION, r.next(), r.next(), r.next()];
        let case = Case {
            point: points::AIM_TARGET_CANDIDATES.base,
            writes: &w,
            regs: Regs { ecx: r.next(), ..regs() },
            stack: &stack,
            stubs: &stubs,
            watch: &[
                (VISIT_MARKS, 0x20),
                (VISIT_ACTIVE, 8),
                (STACK - 8, 8),
                (STACK + 4, 28),
                (AIM_S, 0x18),
                (AIM_S + 0x410, 0x40),
            ],
        };
        let name = format!("1a54a0 case {case_no}");
        let (ret, calls) = both_ret(&name, &case, &aim_candidates_fn);
        let made = |target| calls.iter().filter(|c| c.target == target).count();
        let (should_at, computed_at) = (made(mark_walks::SHOULD_AIM_AT), made(mark_walks::COMPUTE_TARGETS));
        let nested = calls.iter().any(|c| c.target == mark_walks::SHOULD_AIM_AT && c.esp(STACK) < retail_esp(c.target));
        if made(mark_walks::CONE_FLOOD) > 0 && should_at == 0 {
            reached[0] += 1;
        }
        if should_at > 0 && computed_at == 0 {
            reached[1] += 1;
        }
        if computed_at > 0 && (0..0x40).contains(&(ret.eax as i32)) {
            reached[2] += 1;
        }
        if nested {
            reached[3] += 1;
        }
        if ret.eax as i32 >= 0x40 {
            reached[4] += 1;
        }
    }
    assert_reached(&reached, 30, "the cases reach every path");
}

/// `14b6a0`'s player globals, scenario, its switch records, points and
/// other points, and the player rows (`0x21c` each).
const SWITCH_GLOBALS: u32 = 0x0060_e000;
const SCENARIO_AT: u32 = 0x0060_e100;
// Past the scenario's words the pass reads (`+10c`, `+134`, `+1e4`).
const SWITCHES: u32 = 0x0060_e300;
const SWITCH_POINTS: u32 = 0x0060_e400;
const OTHER_POINTS: u32 = 0x0060_e600;
const SWITCH_ROWS: u32 = 0x0062_0000;
const SWITCH_ROW: u32 = 0x21c;
/// `14b6a0`'s `T`.
const SWITCH_T: u32 = STACK - mark_walks::BSP_SWITCH_FRAME;

/// `14b6a0` (`player_positions_initialize_for_new_structure_bsp`); each
/// callee is a stub held to retail's `ESP` from `T`.
#[test]
fn the_typed_players_bsp_switch_matches_14b6a0() {
    let mut r = Rng::new(0x0014_b6a0);
    // No switch pending, a switch with no shift and one player, a shift
    // that moves, the other players placed.
    let mut reached = [0usize; 4];
    for case_no in 0..1500 {
        let mut w = world();
        let generation = visit_generation(&mut w, &mut r);
        for slot in 0..8 {
            let marked = if r.next() % 5 == 0 { generation.wrapping_add(1) } else { r.next() };
            put(&mut w, VISIT_MARKS + 4 * slot, marked);
            let parent = if slot > 0 && r.next() % 3 == 0 { handle(r.next() % slot) } else { NONE };
            put(&mut w, body(slot) + 0x14, parent);
        }
        let switch = r.pick(&[0xffff, 0, 1, 1]);
        let count = r.pick(&[0, 1, 2, 4, NONE]);
        put(&mut w, guest_layout::global::PLAYER_GLOBALS.base, SWITCH_GLOBALS);
        put(&mut w, SWITCH_GLOBALS, count);
        put(&mut w, SWITCH_GLOBALS + 0xa4, switch | (r.next() << 16));
        put(&mut w, SWITCH_GLOBALS + 0xa8, (0xec00 << 16) | r.pick(&[0, 1, 2]));
        put(&mut w, guest_layout::global::SCENARIO.base, SCENARIO_AT);
        put(&mut w, SCENARIO_AT + 0x134, SWITCHES);
        put(&mut w, SCENARIO_AT + 0x1e4, SWITCH_POINTS);
        put(&mut w, SCENARIO_AT + 0x10c, OTHER_POINTS);
        // Switch records 0 and 1, 14 bytes each: `+0` an other point (no
        // none: retail reads it unchecked), `+6`..`+c` points or none.
        for k in 0..14 {
            let v = if k % 7 == 0 { r.pick(&[0, 1, 2]) } else { r.pick(&[0xffff, 0, 1, 2]) };
            put16(&mut w, SWITCHES + 2 * k, v as u16);
        }
        // Points 0 to 2 of each table.
        for k in 0..3 * 0x38 / 4 {
            putf(&mut w, SWITCH_POINTS + 4 * k, r.float());
        }
        for k in 0..3 * 0x44 / 4 {
            putf(&mut w, OTHER_POINTS + 4 * k, r.float());
        }
        let bsp = r.next();
        put(&mut w, 0x0046_86c4, bsp);
        putf(&mut w, 0x0045_dbc0, 1.0);
        put(&mut w, guest_layout::global::PLAYERS.base, PLAYERS_AT);
        put(&mut w, PLAYERS_AT + 0x24, SWITCH_ROW);
        put(&mut w, PLAYERS_AT + 0x44, SWITCH_ROWS);
        put(&mut w, PLAYERS_AT + 0x38, r.pick(&[0, 1, 3, 3]));
        put(&mut w, PLAYERS_AT + 0x48, PLAYER_BITS);
        put(&mut w, PLAYER_BITS, r.next() & 7);
        for row in 0..3 {
            put(&mut w, SWITCH_ROWS + row * SWITCH_ROW + 0x2c, if r.next() % 4 == 0 { NONE } else { handle(r.next() % 8) });
            junk(&mut w, SWITCH_ROWS + row * SWITCH_ROW + 0x28, 4, &mut r);
        }
        junk(&mut w, SWITCH_T + 0x10, 0x3c, &mut r);
        let t = SWITCH_T;
        let world_position = Stub { effect: Some((t + 0x20, r.float().to_bits())), second: Some((t + 0x24, r.float().to_bits())), ..Stub::new(mark_walks::WORLD_POSITION, 0, 0, r.next()) };
        // The nudge tests until `al` is 0, and the script repeats its last answer: the last is 0.
        let tests = leak(
            (0..6)
                .map(|i| {
                    let eax = r.pick(&[0, 0, 1, 0x100, 0x101]);
                    Answer { eax: if i < 5 { eax } else { 0 }, effect: Some((t + 0x30, r.float().to_bits())) }
                })
                .collect(),
        );
        let nexts = leak(
            (0..4)
                .map(|i| Answer { eax: if i < 3 && r.next() % 4 != 0 { 1 } else { 0x200 }, effect: Some((t + 0x34, (0xec00 << 16) | r.pick(&[0, 1, 2]))) })
                .collect(),
        );
        let stubs = [
            world_position,
            Stub::new(mark_walks::SET_POSITION, 3, 12, r.next()),
            Stub { script: tests, ..Stub::new(mark_walks::POINT_TEST, 4, 16, 0) },
            Stub { effect: Some((t + 0x18, r.float().to_bits())), second: Some((t + 0x2c, r.float().to_bits())), ..Stub::new(mark_walks::UNIT_PLACEMENT, 2, 8, r.next()) },
            Stub { script: nexts, ..Stub::new(mark_walks::PLAYER_NEXT, 0, 0, 0) },
            Stub::new(mark_walks::SWITCH_PLAYER, 0, 0, r.next()),
            Stub::new(mark_walks::SWITCH_MOVE, 4, 16, r.next()),
            Stub::new(mark_walks::SWITCH_AFTER, 0, 0, r.next()),
        ];
        let rows: Vec<(u32, u32)> = (0..3).map(|row| (SWITCH_ROWS + row * SWITCH_ROW + 0x28, 4)).collect();
        let mut watch = vec![(VISIT_MARKS, 0x20), (VISIT_ACTIVE, 8), (SWITCH_GLOBALS + 0xa4, 4), (t + 0x10, 0x3c)];
        watch.extend(rows);
        for slot in 0..8 {
            watch.push((body(slot) + 0x14, 4));
        }
        let case = Case { point: points::PLAYERS_BSP_SWITCH.base, writes: &w, regs: regs(), stack: &[], stubs: &stubs, watch: &watch };
        let name = format!("14b6a0 case {case_no}");
        let calls = both(&name, &case, &players_bsp_switch_fn);
        // `14ba3a` reaches `14e0f0` (`player_teleport_on_bsp_switch`) holding the player in `esi`, the structure word in `edi` and the players word in
        // `ebx`, its low byte the facing flag (`xor bl, bl`, `mov bl, 1`).
        for c in calls.iter().filter(|c| c.target == mark_walks::SWITCH_MOVE) {
            assert_eq!(c.esi, Some(c.args[0]), "{name}: 14e0f0's esi is the player");
            assert_eq!(c.edi, Some(bsp), "{name}: 14e0f0's edi is the structure word");
            let ebx = c.ebx.unwrap_or_else(|| panic!("{name}: 14e0f0's ebx is set"));
            assert_eq!(ebx & !0xff, PLAYERS_AT & !0xff, "{name}: 14e0f0's ebx is the players word");
            assert_eq!(ebx & 0xff, u32::from(c.args[3] != 0), "{name}: 14e0f0's bl is whether it faces");
        }
        let moved = calls.iter().any(|c| c.target == mark_walks::SET_POSITION);
        let placed = calls.iter().any(|c| c.target == mark_walks::UNIT_PLACEMENT);
        reached[if switch == 0xffff {
            0
        } else if placed {
            3
        } else if moved {
            2
        } else {
            1
        }] += 1;
        assert_eq!(calls.last().map(|c| c.target), Some(mark_walks::SWITCH_AFTER), "{name}: 152340 ends the pass");
    }
    assert_reached(&reached, 50, "the cases reach every path");
}

/// `b67c0`'s game-state block. The whole pool lies in it: the array, the heap, the phase state,
/// the handle table and the two cluster tables are laid out by the typed entry and by the lifted
/// body alike, so the block lies above the image's sections and clear of the stack.
const STATE_BLOCK: u32 = 0x0100_0000;
const STATE_USED: u32 = 0x100;
/// The game-state allocator's object: `[0x510c2c]` points at it, its first word is the vtable
/// `0x124750` builds (`0x124700` in slot 0).
const STATE_ALLOCATOR: u32 = STATE_BLOCK - 0x100;
const STATE_ALLOCATOR_VTABLE: u32 = 0x0045_3498;

/// `b67c0` (`objects_initialize`) at retail's limits against the lifted body, which runs the real
/// `d4830` (`widgets_initialize`) and the three callbacks of its table (`115d10`
/// (`antennas_initialize`), `116a10` (`cloth_initialize`), `c3a40` (`liquid_initialize`)),
/// `16b570` (`data_new`), `16b5f0` (`data_initialize`), `123dd0` (`game_state_memory_pool_new`),
/// `163ba0` (`crc_checksum_buffer`), `11c9c0` (`csnzprintf`), `296270` (`reference_list_new`),
/// `1cabc0` (`cluster_partition_new`) and the allocator `124700` in the interpreter: only `1088e0`
/// (`object_types_initialize`) and `bffa0` (`lights_initialize`) are stubbed. The block's image (the four subsystem arrays, the array, the pool header,
/// the phase state, the datum arrays' headers and bitmaps, the cursor), the checksum register and
/// its table (built, or junk the lifted body reads), the globals it sets (the arrays' four
/// included), the marks' words, the size words and the names' buffers must match, and so must
/// `1cabc0`'s argument slots.
///
/// The two buffers are `sub esp, 0x100` locals (`1cabc0`'s at `E - 0x11c`, `296270`'s at
/// `E - 0x238`). Retail's `11c9c0` writes the string, its NUL and the buffer's last byte
/// (`mov [esi+edi-1], 0`, `0x11c9d7`), nothing else, so those are the bytes compared: the rest is
/// dead stack, holding what earlier calls (the arrays' and the pool's `data_new`, `strncpy` and
/// `vsnprintf` frames) left there, which the typed side has no frames to leave. The string
/// lengths are read from the image's names and formats, not stated.
#[test]
fn the_typed_objects_initialize_matches_b67c0() {
    use guest_layout::game_state::{self, cluster};
    use sim_objects::limits::ObjectLimits;
    use sim_objects::object_storage::{self as storage, Initialiser};
    let _retail = sim_objects::object_names::at(ObjectLimits::RETAIL.names);
    let states: u32 = std::iter::once(&storage::OBJECT_STATE).chain(&storage::STATE_ARRAYS).map(|s| s.array.bytes()).sum();
    let arena = states + storage::arena_bytes(&ObjectLimits::RETAIL);
    let span = STATE_USED + 4 * 16 + arena + 0x100;
    use ir::interp::Memory as _;
    let Some(image) = lifted::image::Image::get() else { return };
    let mut ram = image.ram.clone();
    let mut c_len = |at: u32| -> u32 {
        (0..).find(|&k| {
            let mut b = [0u8];
            ram.read(at + k, &mut b).expect("the image's names");
            b[0] == 0
        })
        .unwrap()
    };
    // `"<name> cluster"` in `1cabc0`'s buffer, then `"<that> reference"` in `296270`'s.
    let cluster_len = c_len(storage::OTHER_NAME) + c_len(cluster::REFERENCE_FORMAT) - 2;
    let reference = cluster_len + c_len(game_state::REFERENCE_FORMAT) - 2;
    let frame = cluster::Frame::at(STACK - super::storage::CLUSTERS_ENTRY);
    let (cluster_buffer, named_buffer) = (frame.name_buffer(), frame.named_scratch());
    let mut r = Rng::new(0x000b_67c0);
    for case_no in 0..40 {
        let mut w = Writes::new();
        w.push((STATE_BLOCK, vec![0; span as usize]));
        put(&mut w, guest_layout::global::GAME_STATE_BASE.base, STATE_BLOCK);
        put(&mut w, guest_layout::global::GAME_STATE_USED.base, STATE_USED + 4 * (r.next() % 16));
        put(&mut w, guest_layout::global::GAME_STATE_TOP.base, 0x1_4000);
        put(&mut w, guest_layout::global::GAME_STATE_CRC.base, r.next());
        put(&mut w, guest_layout::global::GAME_STATE_ALLOCATOR.base, STATE_ALLOCATOR);
        put(&mut w, STATE_ALLOCATOR, STATE_ALLOCATOR_VTABLE);
        junk(&mut w, STATE_BLOCK, 0x400, &mut r);
        junk(&mut w, 0x004d_e2d0, 0x30, &mut r);
        junk(&mut w, 0x004d_e300, 0x2000, &mut r);
        junk(&mut w, STACK - 0x240, 0x240, &mut r);
        // Every other case finds the checksum table built already, and reads whatever it holds.
        if case_no % 2 == 1 {
            w.push((game_state::CRC_TABLE_READY, vec![1]));
            junk(&mut w, game_state::CRC_TABLE, 0x400, &mut r);
        }
        let stubs = [Stub::new(Initialiser::Types.entry(), 0, 0, r.next()), Stub::new(Initialiser::Lights.entry(), 0, 0, r.next())];
        let case = Case {
            point: points::OBJECTS_INITIALIZE.base,
            writes: &w,
            regs: Regs { ecx: r.next(), ..regs() },
            stack: &[],
            stubs: &stubs,
            watch: &[
                (STATE_BLOCK, span),
                (guest_layout::global::GAME_STATE_USED.base, 4),
                (guest_layout::global::GAME_STATE_CRC.base, 4),
                (game_state::CRC_TABLE_READY, 1),
                (game_state::CRC_TABLE, 0x400),
                (points::OBJECTS.base, 4),
                (guest_layout::global::OBJECT_HEAP.base, 4),
                (0x004d_e2d0, 0x30),
                (0x004d_e300, 0x2000),
                (STACK - 4, 4),
                (frame.entry, 0x10),
                (frame.heads_size(), 4),
                // The four subsystem arrays' pointers.
                (storage::OBJECT_STATE.global, 4),
                (storage::STATE_ARRAYS[0].global, 4),
                (storage::STATE_ARRAYS[1].global, 4),
                (storage::STATE_ARRAYS[2].global, 4),
                // The strings through their NULs, and each buffer's last byte.
                (cluster_buffer, cluster_len + 1),
                (cluster_buffer + 0xff, 1),
                (named_buffer, reference + 1),
                (named_buffer + 0xff, 1),
            ],
        };
        check_image(&format!("b67c0 case {case_no}"), &case, &objects_initialize_fn, u32::MAX);
    }
}
