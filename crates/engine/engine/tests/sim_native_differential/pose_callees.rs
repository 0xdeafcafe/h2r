//! `bd090`'s animation callees (`engine::sim_native::pose_callees`)
//! against the lifted originals, every store in order and the whole
//! architectural state, on the paths the ports run. A port that declines a
//! case fails it: declines are the unit tests' (`pose_callees/tests.rs`).
use super::*;
use engine::sim_native::pose_callees as callees;

const fn point(name: &'static str, base: u32) -> points::Point {
    points::Point::new(name, base, points::Sig::Opaque, "docs/engine/engine/pose-callees.md")
}

pub(super) const SEED: points::Point = point("SEED_ORIENTATIONS", callees::SEED_ORIENTATIONS);
pub(super) const ROOT_SCALE: points::Point = point("ROOT_SCALE", callees::ROOT_SCALE);
pub(super) const MOTION_POSITION: points::Point = point("MOTION_POSITION", callees::MOTION_POSITION);
pub(super) const MOTION_BASIS: points::Point = point("MOTION_BASIS", callees::MOTION_BASIS);
pub(super) const ANIMATION_GRAPH: points::Point = point("ANIMATION_GRAPH", callees::ANIMATION_GRAPH);
pub(super) const COMPONENT_NODES: points::Point = point("COMPONENT_NODES", callees::COMPONENT_NODES);

const BASE: u32 = 0x0068_0000;
const HEADER: u32 = BASE;
const SLOTS: u32 = BASE + 0x100;
const BODY: u32 = BASE + 0x1000;
const DEF: u32 = BASE + 0x2000;
const NODES: u32 = BASE + 0x3000;
const RECORDS_OUT: u32 = BASE + 0x5000;
const TIME: u32 = BASE + 0x6000;
const STATE: u32 = BASE + 0x6100;
const RECORDS: u32 = BASE + 0x7000;
const TAG_TABLE: u32 = BASE + 0x9000;
const GRAPH: u32 = BASE + 0x9400;
const PARENT: u32 = BASE + 0x9800;
const SLOT_TABLE: u32 = BASE + 0x9c00;
const ELEMENTS: u32 = BASE + 0xa000;
const PARENT_ELEMENTS: u32 = BASE + 0xb000;
const CHANNEL: u32 = BASE + 0xc000;
const COMPONENT: u32 = BASE + 0xc400;
const HANDLE: u32 = 0x4321_0005;

fn bodies(m: &mut Ram<'_>) {
    m.word(points::OBJECTS.base, HEADER);
    m.word(HEADER + 0x44, SLOTS);
    m.word(SLOTS + 5 * 12 + 8, BODY);
}

/// Dirty words below the entry, so a skipped or misplaced store shows.
fn scratch(m: &mut Ram<'_>, n: usize) {
    for i in 1..0x70u32 {
        m.word(STACK - 4 * i, sample(i as usize + n, 41));
    }
}

/// Runs a port that must not decline.
fn ran(leaf: callees::Leaf) -> sim::Result {
    leaf.map(|t| t.expect("the port declined a case it covers"))
}

pub(super) fn cases(o: &mut Oracle<'_>) {
    seed_cases(o);
    scale_cases(o);
    motion_cases(o);
    graph_cases(o);
    component_cases(o);
}

/// Counts 0 to 5 and negative, and records over the nodes they copy.
fn seed_cases(o: &mut Oracle<'_>) {
    for n in 0..24 {
        o.case(
            &SEED,
            n,
            |_, m| {
                scratch(m, n);
                let count = [0u32, 1, 2, 5, 3, (-4i32) as u32][n % 6];
                m.word(DEF + 0x48, count);
                m.word(DEF + 0x4c, NODES);
                for i in 0..5 * 0x60 / 4 {
                    m.word(NODES + 4 * i as u32, sample(i + n, 23));
                }
                let out = [RECORDS_OUT, NODES + 0x18, NODES + 0x40, RECORDS_OUT + 4][(n / 6) % 4];
                m.word(STACK + 4, DEF);
                m.word(STACK + 8, out);
            },
            |c, m| callees::seed_orientations(c, m),
        );
    }
}

/// Not fading, no start tick, and fades below zero, inside, above one,
/// with ordinary, NaN and infinite seconds, under every MXCSR mode.
fn scale_cases(o: &mut Oracle<'_>) {
    for n in 0..36 {
        o.case(
            &ROOT_SCALE,
            n,
            |c, m| {
                scratch(m, n);
                bodies(m);
                c.eax = HANDLE;
                let (state, kind) = [(1u8, 3u8), (0, 3), (1, 2), (1, 3), (1, 3), (1, 3)][n % 6];
                m.store(BODY + 0x34b, &[state]);
                m.store(BODY + 0x3dc, &[kind]);
                let start = if n % 6 == 4 { u32::MAX } else { 1000 };
                m.word(BODY + 0x3ec + 0x5c, start);
                m.word(points::GAME_TIME.base, TIME);
                let now = [1003u32, 1000, 1030, 990, 1500, 0x8000_0000][(n / 6) % 6];
                m.word(TIME + 8, now);
                let seconds = match n % 9 {
                    7 => f32::NAN.to_bits(),
                    8 => f32::INFINITY.to_bits(),
                    k => (1.0f32 / (30.0 + k as f32)).to_bits(),
                };
                m.word(TIME + 4, seconds);
            },
            |c, m| callees::root_scale(c, m),
        );
    }
}

/// Every way the motion queries answer false without the virtual call.
fn motion_fixture(c: &mut CpuAbi, m: &mut Ram<'_>, n: usize) {
    scratch(m, n);
    bodies(m);
    (c.ecx, c.esi, c.edi) = (HANDLE, RECORDS_OUT, RECORDS_OUT + 0x40);
    let (parent, flags, mode, motion) = [
        (7u32, 1u8, 4u32, 2u32),
        (u32::MAX, 0, 4, 2),
        (u32::MAX, 1, 3, 2),
        (u32::MAX, 3, 5, u32::MAX),
        (u32::MAX, 1, 4, 0x402),
        (u32::MAX, 1, 6, 2),
    ][n % 6];
    m.word(BODY + 0x14, parent);
    m.store(BODY + 0xd8, &[flags]);
    m.word(BODY + 0xd4, motion);
    m.word(0x004c_f77c, STATE);
    m.word(STATE + 4, RECORDS);
    m.word(STATE + 8, mode);
    m.store(RECORDS + ((motion & 0x3ff) << 5) + 0x20b2, &[0]);
}

fn motion_cases(o: &mut Oracle<'_>) {
    for n in 0..30 {
        o.case(&MOTION_POSITION, n, |c, m| motion_fixture(c, m, n), |c, m| ran(callees::motion_position(c, m)));
        o.case(&MOTION_BASIS, n, |c, m| motion_fixture(c, m, n), |c, m| ran(callees::motion_basis(c, m)));
    }
}

/// No clip, the graph's own element, a slot's parent graph, a slot past
/// the count, a slot with no parent, an element that sums to zero, and one
/// preload gate open.
fn graph_cases(o: &mut Oracle<'_>) {
    for n in 0..28 {
        o.case(
            &ANIMATION_GRAPH,
            n,
            |c, m| {
                scratch(m, n);
                c.ecx = CHANNEL;
                m.word(points::TAG_ENTRIES.base, TAG_TABLE);
                m.word(TAG_TABLE + 16 + 8, GRAPH);
                m.word(TAG_TABLE + 32 + 8, PARENT);
                m.word(CHANNEL, 0x7777_0001);
                let clip = [0x0003_ffff, 0x0005_0001, 0xffff_0001, 0x0002_0007, 0x0004_0000, 0x0001_ffff, 0x0006_0001][n % 7];
                m.word(CHANNEL + 4, clip);
                let elements = if n % 7 == 5 { 0u32.wrapping_sub(0x6c) } else { ELEMENTS };
                m.word(GRAPH + 0x30, elements);
                m.word(GRAPH + 0x4c, 2);
                m.word(GRAPH + 0x50, SLOT_TABLE);
                m.word(SLOT_TABLE + 4, u32::MAX);
                m.word(SLOT_TABLE + 0x20 + 4, 0x9999_0002);
                m.word(PARENT + 0x30, PARENT_ELEMENTS);
                m.store(0x0051_0c20, &[u8::from(n % 4 == 3)]);
                m.store(0x0051_0c21, &[0]);
            },
            |c, m| ran(callees::animation_graph(c, m)),
        );
    }
}

/// A component with bit 9 of its flags set, and counts at or below 0.
fn component_cases(o: &mut Oracle<'_>) {
    for n in 0..24 {
        o.case(
            &COMPONENT_NODES,
            n,
            |c, m| {
                scratch(m, n);
                // Each alignment of the frame `and esp, -10h` builds.
                c.esp = STACK - 4 * (n % 4) as u32;
                m.word(c.esp, HARNESS_EXIT);
                let (flags, count) = [(1u32 << 9, 5u32), (0x3ff, 2), (0, 0), (0, (-1i32) as u32), (0xfdff, 0)][n % 5];
                m.word(COMPONENT + 4, flags);
                m.word(COMPONENT + 0x74, count);
                for (i, v) in [COMPONENT, RECORDS_OUT, 1.5f32.to_bits()].into_iter().enumerate() {
                    m.word(c.esp + 4 + 4 * i as u32, v);
                }
            },
            |c, m| ran(callees::component_nodes(c, m)),
        );
    }
}
