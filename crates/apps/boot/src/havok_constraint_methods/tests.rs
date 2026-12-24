use std::sync::{Arc, Mutex};

use super::*;
use lifted::code::Original;
use runtime::{ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};

const SP: u32 = 0x61f000;
const DATA: std::ops::Range<u32> = 0x610000..0x620000;
/// The image's constants and the globals the bodies read.
const GLOBALS: std::ops::Range<u32> = 0x45d000..0x520000;
/// The entries, resumes and callees: the runner only enters executable pages.
/// The jump tables' pages are also written, and the last holds the virtuals.
const CODE: &[(u32, u32, Permissions)] = &[
    (0xa0000, 0x1cf000 - 0xa0000, Permissions::RX),
    (0x1cf000, 0x2000, Permissions::RW),
    (0x1d1000, 0x320000 - 0x1d1000, Permissions::RX),
    (VIRTUALS, 0x1000, Permissions::RX),
];

const COMPONENT: u32 = 0x611000;
const BODIES: u32 = 0x611200;
const BODY: u32 = 0x612000;
const MOTION: u32 = 0x612200;
const VTABLE: u32 = 0x612400;
const ALLOC: u32 = 0x612600;
const ALLOC_VTABLE: u32 = 0x612700;
const CLOCK_DATA: u32 = 0x612800;
const RECORD: u32 = 0x612900;
const MATRIX: u32 = 0x613000;
const RESULT: u32 = 0x614000;
const ARGS: u32 = 0x615000;
const OBJECT_ENTRIES: u32 = 0x616100;
const COMPONENT_ENTRIES: u32 = 0x616300;
const OBJECT: u32 = 0x617000;
const TAG_TABLE: u32 = 0x618000;
const SAVED: u32 = 0x619000;
const NODES: u32 = 0x61c000;

/// Stand-ins for the virtual methods, by vtable offset.
const VIRTUALS: u32 = 0x700000;

/// Every callee and the argument bytes it pops.
const CALLEES: &[(u32, u32)] = &[
    (0xba160, 4),
    (0xdb540, 8),
    (0xe0d70, 4),
    (0xe5240, 0),
    (0xefb60, 0),
    (0x142a60, 4),
    (0x182b90, 8),
    (0x1c4b00, 8),
    (0x1ce210, 0),
    (0x1d01c0, 4),
    (0x1d08e0, 0),
    (0x1d0cf0, 0),
    (0x1d0dd0, 4),
    (0x1d1010, 0),
    (0x1d1260, 0),
    (0x1d1540, 0),
    (0x1d43d0, 4),
    (0x1d56a0, 0),
    (0x1d56f0, 0),
    (0x1d5940, 16),
    (0x1d6b80, 0),
    (0x1d6ca0, 0),
    (0x1d8e80, 4),
    (0x2da2d0, 4),
    (0x2da3f0, 4),
    (0x2da5d0, 4),
    (0x2db880, 0),
    (0x2dbcf0, 4),
    (0x2dbfc0, 12),
    (0x2dc030, 0),
    (0x30b080, 4),
    (0x30bc40, 4),
    (0x30bc60, 0),
    (0x3126f0, 4),
    (0x312920, 0),
    (0x312ab0, 4),
    (0x313320, 0),
    (0x3134a0, 4),
    (0x313b30, 0),
    (0x313c50, 4),
    (0x3140c0, 0),
    (0x3141c0, 4),
    // Motion virtuals.
    (VIRTUALS + 0x18, 0),
    (VIRTUALS + 0x24, 4),
    (VIRTUALS + 0x4c, 4),
    (VIRTUALS + 0x50, 4),
    (VIRTUALS + 0x54, 4),
    (VIRTUALS + 0x58, 8),
    (VIRTUALS + 0x60, 8),
    (VIRTUALS + 0x70, 4),
    // The allocator's allocate and deallocate.
    (VIRTUALS + 0x100, 8),
    (VIRTUALS + 0x104, 12),
];

/// One component with two bodies sharing one motion, the object it belongs to
/// and that object's tag chain.
const WORLD: &[(u32, u32)] = &[
    (OBJECTS, 0x616000),
    (0x616044, OBJECT_ENTRIES),
    (OBJECT_ENTRIES + 12 + 8, OBJECT),
    (COMPONENTS, 0x616200),
    (0x616244, COMPONENT_ENTRIES),
    (COMPONENT_ENTRIES + 8, 0),
    (CLOCK, CLOCK_DATA),
    (CLOCK_DATA, 30 << 16),
    (CLOCK_DATA + 8, 1000),
    (ALLOCATOR, ALLOC),
    (ALLOC, ALLOC_VTABLE),
    (ALLOC_VTABLE + 0x10, VIRTUALS + 0x100),
    (ALLOC_VTABLE + 0x14, VIRTUALS + 0x104),
    (ZERO_VECTOR, 0x616400),
    (0x616400, 11),
    (0x616404, 12),
    (0x616408, 13),
    (ZERO_PIVOT, 0x616500),
    (0x616500, 21),
    (0x616504, 22),
    (0x616508, 23),
    (COMPONENT + 8, 1),
    (COMPONENT + 0x60, 1),
    (COMPONENT + 0x70, BODIES),
    (COMPONENT + 0x74, 2),
    (BODIES + 0x40, BODY),
    (BODIES + 0x60 + 0x40, BODY),
    (BODY + 0x3c, MOTION),
    (BODY + 0x44, 0x612100),
    (MOTION, VTABLE),
    (MOTION + 0x2c, 0x3e80_0000),
    (VTABLE + 0x18, VIRTUALS + 0x18),
    (VTABLE + 0x24, VIRTUALS + 0x24),
    (VTABLE + 0x4c, VIRTUALS + 0x4c),
    (VTABLE + 0x50, VIRTUALS + 0x50),
    (VTABLE + 0x54, VIRTUALS + 0x54),
    (VTABLE + 0x58, VIRTUALS + 0x58),
    (VTABLE + 0x60, VIRTUALS + 0x60),
    (VTABLE + 0x70, VIRTUALS + 0x70),
    (TAGS, TAG_TABLE),
    (OBJECT, 1),
    (TAG_TABLE + 16 + 8, TAG_TABLE + 0x200),
    (TAG_TABLE + 0x200 + 0x38, 2),
    (TAG_TABLE + 32 + 8, TAG_TABLE + 0x300),
    (TAG_TABLE + 0x300 + 4, 3),
    (TAG_TABLE + 48 + 8, TAG_TABLE + 0x400),
    (TAG_TABLE + 0x400 + 0x4c, NODES),
];

const EFLAGS: u32 = 0xad7;

struct Case {
    entry: u32,
    /// `eax`, `ecx`, `edx`, `ebx`, `esi`, `edi`.
    registers: [u32; 6],
    /// Words over [`WORLD`].
    words: Vec<(u32, u32)>,
    args: Vec<u32>,
    /// What each call returns in turn; the last repeats.
    answers: Vec<u32>,
    eflags: u32,
    mxcsr: u32,
}

fn case(
    entry: u32,
    registers: [u32; 6],
    words: &[(u32, u32)],
    args: &[u32],
    answers: &[u32],
) -> Case {
    Case {
        entry,
        registers,
        words: words.to_vec(),
        args: args.to_vec(),
        answers: answers.to_vec(),
        eflags: EFLAGS,
        mxcsr: 0x1f80,
    }
}

fn regs(eax: u32, ecx: u32, edx: u32, ebx: u32, esi: u32, edi: u32) -> [u32; 6] {
    [eax, ecx, edx, ebx, esi, edi]
}

/// Distinct finite floats over `base..base + 4 * count`.
fn floats(base: u32, count: u32) -> impl Iterator<Item = (u32, u32)> {
    (0..count).map(move |i| (base + 4 * i, (1.5 + i as f32).to_bits()))
}

fn cases() -> Vec<Case> {
    let mut out = Vec::new();
    let matrix: Vec<_> = floats(MATRIX, 16).chain(floats(ARGS, 16)).collect();
    let with = |extra: &[(u32, u32)]| [matrix.as_slice(), extra].concat();

    // Velocity clipping: recent, expired and boundary clips.
    for last in [0, 970, 985, 1000, u32::MAX] {
        let words = [(RECORD + 0x10, last)];
        out.push(case(
            0x1cfdf0,
            regs(1, 2, RECORD, 3, 4, 5),
            &words,
            &[],
            &[],
        ));
        out.push(case(
            0x1cfe30,
            regs(1, 2, 3, 4, 5, 6),
            &words,
            &[RECORD],
            &[],
        ));
        for (speed, best) in [(4.0f32, 1.0f32), (1.0, 100.0), (f32::NAN, 1.0)] {
            let words = [
                (RECORD + 0x10, last),
                (RECORD + 0x14, best.to_bits()),
                (ARGS + 8, ARGS + 0x100),
                (ARGS + 0x0c, ARGS + 0x200),
                (ARGS + 0x10c, ARGS + 0x140),
                (ARGS + 0x158, 1),
                (ARGS + 0x160, 7),
                (ARGS + 0x218, 2),
            ];
            out.push(case(
                0x1cfd10,
                regs(1, 2, 3, 4, 5, ARGS),
                &words,
                &[RECORD, 2.0f32.to_bits()],
                &[speed.to_bits()],
            ));
        }
    }
    out.push(case(
        0x1cf950,
        regs(COMPONENT, 2, 0x1234, 3, 4, 5),
        &[],
        &[],
        &[],
    ));
    for (flags, world, capacity) in [
        (0, 0, 4),
        (0x20, ARGS, 0x8000_0004),
        (0, ARGS, 4),
        (0x20, 0, 0x8000_0000),
    ] {
        for world_capacity in [2, u32::MAX] {
            let words = [
                (COMPONENT + 4, flags),
                (COMPONENT + 0x94, world),
                (ARGS + 8, world_capacity),
                (COMPONENT + 0x70, 70),
                (COMPONENT + 0x78, capacity),
                (COMPONENT + 0x7c, 76),
                (COMPONENT + 0x84, capacity),
                (COMPONENT + 0x88, 88),
                (COMPONENT + 0x90, capacity),
            ];
            out.push(case(
                0x1cf9f0,
                regs(1, 2, 3, 4, COMPONENT, 5),
                &words,
                &[],
                &[],
            ));
        }
    }
    // One object type per jump table case.
    for kind in [0, 1, 7, 11, 12] {
        for two_sided in [0, 1] {
            let words = [
                (OBJECT_ENTRIES + 12, two_sided << 16),
                (OBJECT + 0xaa, kind),
                (COMPONENT_ENTRIES + 8, 0x10001),
                (COMPONENT_ENTRIES + 4, 0x40),
            ];
            out.push(case(0x1cf120, regs(0, 2, 3, 4, 5, 6), &words, &[], &[1]));
        }
    }
    for phantom in [0, ARGS + 0x800] {
        let words = with(&[(COMPONENT + 0x98, phantom), (COMPONENT + 0x9c, phantom)]);
        out.push(case(
            0x1cfac0,
            regs(MATRIX, COMPONENT, 3, 4, 5, 6),
            &words,
            &[],
            &[],
        ));
        out.push(case(
            0x1cfb90,
            regs(ARGS, MATRIX, 3, 4, COMPONENT, 6),
            &words,
            &[],
            &[],
        ));
    }
    for kind in [0, 1, 2, 3, 4, 5, 0xffff] {
        let words = [(ARGS, kind), (ARGS + 8, ARGS + 0x80)];
        out.push(case(
            0x1cff80,
            regs(ARGS, 2, 3, 4, RESULT + 0x20, RESULT),
            &words,
            &[],
            &[],
        ));
    }

    // Body queries, with a moving and a fixed body and a local space.
    for fixed in [0, 1] {
        let motion: Vec<_> = floats(MOTION + 0x40, 8)
            .chain(floats(MOTION + 0x80, 16))
            .chain(floats(ARGS, 4))
            .chain([(BODY + 0x40, fixed), (MOTION + 0x2c, 0x3e80_0000)])
            .collect();
        for local in [0, 0x40] {
            let words = [motion.as_slice(), &[(COMPONENT + 4, local)]].concat();
            out.push(case(
                0x1d0870,
                regs(1, COMPONENT, 3, 4, 5, RESULT),
                &words,
                &[],
                &[],
            ));
            out.push(case(
                0x1d08e0,
                regs(1, COMPONENT, 3, 4, RESULT, 6),
                &words,
                &[],
                &[],
            ));
        }
        out.push(case(
            0x1d09d0,
            regs(1, RESULT, COMPONENT, 4, 5, 6),
            &motion,
            &[],
            &[],
        ));
        out.push(case(
            0x1d0ad0,
            regs(1, RESULT, COMPONENT, 4, 5, 6),
            &motion,
            &[],
            &[],
        ));
        out.push(case(
            0x1d0a20,
            regs(1, ARGS, 3, 4, RESULT, 6),
            &motion,
            &[COMPONENT],
            &[],
        ));
        out.push(case(
            0x1d0b20,
            regs(1, COMPONENT, 3, 4, RESULT, 6),
            &motion,
            &[],
            &[],
        ));
    }
    for (inverse, mxcsr) in [
        (0x7f80_0001, 0x1f00), // signalling NaN at UCOMISS
        (0x7fc0_0000, 0x1f00), // quiet NaN at COMISS
        (1, 0x1e80),           // unmasked denormal operand
        (1, 0x1ec0),           // DAZ treats the same operand as zero
    ] {
        let mut mass = case(
            0x1d0bb0,
            regs(1, COMPONENT, 3, 4, 5, 6),
            &[(MOTION + 0x2c, inverse)],
            &[],
            &[],
        );
        mass.mxcsr = mxcsr;
        out.push(mass);
    }
    for inverse in [0.0f32, -0.0, 0.25, 1.0, 4.0, -2.0, f32::NAN, f32::INFINITY] {
        let words = [(MOTION + 0x2c, inverse.to_bits())];
        out.push(case(
            0x1d0bb0,
            regs(1, COMPONENT, 3, 4, 5, 6),
            &words,
            &[],
            &[],
        ));
        let words = with(&words);
        out.push(case(
            0x1d10b0,
            regs(ARGS, 1, COMPONENT, 4, 5, 6),
            &words,
            &[],
            &[0],
        ));
        out.push(case(
            0x1d1160,
            regs(ARGS, COMPONENT, ARGS + 0x20, 4, 5, 1),
            &words,
            &[],
            &[],
        ));
    }

    // Body motion: fixed or moving, in the world or not, locked or not.
    out.push(case(
        0x1d0c20,
        regs(MATRIX, 2, 3, 4, 5, 6),
        &matrix,
        &[COMPONENT],
        &[],
    ));
    for (fixed, flags, locked, world, handle) in [
        (0, 0, 0, 0, 0),
        (0, 0x40, 1, ARGS, ARGS),
        (0, 0, 0, ARGS, ARGS),
        (1, 0x20, 0, ARGS, ARGS),
        (1, 0x60, 0, 0, 0),
        (1, 0, 0, 0, ARGS),
        (1, 2, 1, ARGS, 0),
    ] {
        let words = with(&[
            (BODY + 0x40, fixed),
            (BODY + 8, world),
            (BODY + 0x44, handle),
            (COMPONENT + 4, flags),
        ]);
        let answers = [locked];
        out.push(case(
            0x1d0cf0,
            regs(MATRIX, 1, 3, COMPONENT, 5, 6),
            &words,
            &[],
            &answers,
        ));
        out.push(case(
            0x1d0dd0,
            regs(ARGS, 1, 3, 4, 5, 6),
            &words,
            &[COMPONENT],
            &answers,
        ));
        out.push(case(
            0x1d0e50,
            regs(1, ARGS, 3, 4, 5, 6),
            &words,
            &[COMPONENT],
            &answers,
        ));
        out.push(case(
            0x1d0ee0,
            regs(MATRIX, 2, 3, 4, COMPONENT, 1),
            &words,
            &[],
            &[],
        ));
        out.push(case(
            0x1d1010,
            regs(1, 1, ARGS, 4, COMPONENT, 6),
            &words,
            &[],
            &[],
        ));
        out.push(case(
            0x1d10b0,
            regs(ARGS, 1, COMPONENT, 4, 5, 6),
            &words,
            &[],
            &answers,
        ));
        out.push(case(
            0x1d1160,
            regs(ARGS, COMPONENT, ARGS + 0x20, 4, 5, 1),
            &words,
            &[],
            &[],
        ));
    }

    // Deactivation: each object type, state and flag.
    for (kind, state, flag, answer) in [
        (0, 0, 1, 0),
        (0, 0, 0, 0),
        (0, 0, 0, 1),
        (0, 1, 0, 0),
        (1, 0, 0, 0),
        (1, 0, 0, 1),
        (1, 1, 0, 0),
        (2, 0, 0, 0),
        (2, 1, 0, 0),
    ] {
        let words = [
            (OBJECT_ENTRIES + 12, kind << 24),
            (OBJECT + 0xb4, 0),
            (COMPONENT_ENTRIES + 0x70, BODIES),
            (BODIES + 0x44, state),
            (OBJECT + 0x348, flag << 24),
        ];
        out.push(case(
            0x1d1910,
            regs(COMPONENT, 2, 3, 4, 5, 6),
            &words,
            &[],
            &[answer],
        ));
    }
    // Saved state: a node in range, one out of range, none and no bodies.
    for (node, count, fixed, bodies) in [
        (3, 1, 0, 2),
        (0x3f, 1, 1, 2),
        (0x40, 1, 0, 2),
        (0xff, 1, 0, 1),
        (3, 0, 0, 1),
        (3, 1, 0, 0),
    ] {
        let words: Vec<_> = floats(MOTION + 0x40, 8)
            .chain([
                (BODY + 0x40, fixed),
                (COMPONENT + 0x74, bodies),
                (BODIES + 0x48, ARGS),
                (BODIES + 0x4c, count),
                (BODIES + 0x60 + 0x48, ARGS + 4),
                (BODIES + 0x60 + 0x4c, count),
                (ARGS, node),
                (ARGS + 4, 33),
            ])
            .collect();
        out.push(case(
            0x1d1a20,
            regs(1, 2, 3, SAVED, 5, 6),
            &words,
            &[COMPONENT],
            &[],
        ));
    }
    for (count, answers) in [(0, vec![0]), (2, vec![0]), (2, vec![1]), (2, vec![0, 1])] {
        let words = [(COMPONENT + 0x74, count), (COMPONENT + 4, 0x20)];
        let registers = regs(1, 2, 3, 4, COMPONENT, 6);
        out.push(case(0x1d1c10, registers, &words, &[], &answers));
        out.push(case(0x1d1c60, registers, &words, &[], &answers));
    }
    out.push(case(
        0x1d1c60,
        regs(1, 2, 3, 4, COMPONENT, 6),
        &[],
        &[],
        &[],
    ));
    for (index, shape, fixed) in [(0xff, 0, 0), (5, 0, 0), (1, 6, 0), (1, 1, 0), (0, 1, 1)] {
        let words = [(COMPONENT + 0x18, index), (BODY + 0x40, fixed)];
        out.push(case(
            0x1d1ca0,
            regs(1, 2, 3, 4, 5, COMPONENT),
            &words,
            &[],
            &[shape],
        ));
    }

    // Object functions and transforms.
    for name in [0x0a00_0693, 0x0d00_0691, 0x0d00_0692, 7] {
        for flags in [0, 0x2000] {
            let words = [(COMPONENT + 4, flags), (COMPONENT + 0x18, 0x8000_0000)];
            out.push(case(
                0x1d3550,
                regs(0x1234, name, RESULT, 4, COMPONENT, 6),
                &words,
                &[RESULT + 8],
                &[],
            ));
        }
    }
    for index in [0xff, 0, 1, 2] {
        let words = [(COMPONENT + 0x18, index)];
        out.push(case(
            0x1d4360,
            regs(1, 2, 3, 4, 5, COMPONENT),
            &words,
            &[RESULT],
            &[],
        ));
    }
    for (flags, kind, answer, index, node) in [
        (0x200, 0, 1, 0, 0),
        (0x200, 0, 0, 0, 0),
        (0x200, 1, 1, 0, 0),
        (0, 0, 0, 0xff, 0),
        (0, 0, 0, 2, 0),
        (0, 0, 0, 1, 0xff),
        (0, 0, 0, 1, 1),
    ] {
        let words = with(&[
            (COMPONENT + 4, flags),
            (COMPONENT + 0x18, index | node << 8),
            (OBJECT_ENTRIES + 12, kind << 24),
        ]);
        for backwards in [0, 0x400] {
            // A backwards copy starts at the last dword of each block.
            let shift = if backwards == 0 { 0 } else { 0x30 };
            let mut c = case(
                0x1d43d0,
                regs(COMPONENT, MATRIX + shift, 3, 4, 5, 6),
                &words,
                &[RESULT + 0x100 + shift],
                &[answer],
            );
            c.eflags |= backwards;
            out.push(c);
        }
    }

    // Edges: none, disabled, kept, rejected and past a whole word of nodes.
    for (nodes, edges, flag, answer) in [
        (0, 0, 0, 0),
        (2, 0, 0, 0),
        (2, u32::MAX, 0, 0),
        (2, 2, 0, 0),
        (2, 2, 1, 0),
        (2, 2, 1, 1),
        (34, 1, 1, 0),
    ] {
        let mut words = vec![
            (ARGS + 8, 9),
            (ARGS + 0x100 + 0x48, ARGS + 0x200),
            (ARGS + 0x200 + 0x30, nodes),
            (ARGS + 0x200 + 0x34, ARGS + 0x400),
            (ARGS + 0x800, u32::MAX),
            (ARGS + 0x804, 0x5555_5555),
        ];
        for node in 0..nodes {
            words.push((ARGS + 0x400 + 0x18 * node + 8, edges));
            words.push((ARGS + 0x400 + 0x18 * node + 0x0c, NODES));
        }
        for edge in 0..2 {
            words.push((NODES + 12 * edge, 0x0002_0001));
            words.push((NODES + 12 * edge + 4, flag));
        }
        out.push(case(
            0x1d6560,
            regs(1, 2, 3, 4, 5, 6),
            &words,
            &[ARGS, ARGS + 0x100, ARGS + 0x800],
            &[answer],
        ));
    }
    out.push(case(
        0x1d7390,
        regs(1, 2, 3, 4, 5, ARGS),
        &[],
        &[77, 2.5f32.to_bits()],
        &[ARGS + 0x100, ARGS + 0x200, 0],
    ));
    out.push(case(
        0x1d8dd0,
        regs(1, 2, 3, 4, 5, 6),
        &[(ARGS + 4, 0xabcd_0040)],
        &[ARGS],
        &[],
    ));
    out
}

fn answer(answers: &[u32], call: usize) -> u32 {
    answers
        .get(call)
        .or(answers.last())
        .copied()
        .unwrap_or_default()
}

type Seen = (u32, [u32; 8], u32, u32, u32, [[u8; 16]; 8], Vec<u32>);

/// The registers at a call and the four words above its return address.
fn seen(target: u32, c: &CpuAbi, stack: impl Fn(u32) -> u32) -> Seen {
    (
        target,
        [c.eax, c.ecx, c.edx, c.ebx, c.esp, c.ebp, c.esi, c.edi],
        c.eflags & c.eflags_defined,
        c.eflags_defined,
        c.mxcsr,
        c.xmm,
        (0..4).map(|i| stack(c.esp + 4 * i)).collect(),
    )
}

/// The stand-in callee: the answer in `eax`, the volatile registers spoilt,
/// and the words it writes through its pointers.
fn callee(target: u32, value: u32, c: &mut CpuAbi, args: [u32; 2]) -> Vec<(u32, u32)> {
    let (ecx, block) = (c.ecx, |base: u32, count: u32| {
        floats(base, count).collect::<Vec<_>>()
    });
    (c.eax, c.ecx, c.edx) = (value, 0xc0c0_c0c0, 0xd0d0_d0d0);
    match target {
        // The answer is the byte at the argument, whose address returns.
        0x30bc40 => {
            c.eax = args[0];
            Vec::new()
        }
        0xe0d70 => vec![(args[0], 0.5f32.to_bits())],
        0x182b90 => vec![(args[0], value), (args[1], value), (c.ebx, value)],
        0x1d08e0 => block(c.esi, 13),
        0x2da3f0 | 0x2da5d0 => block(ecx, 16),
        0x2da2d0 => block(ecx, 4),
        0xba160 => block(args[0], 13),
        0x312ab0 | 0x3134a0 | 0x313c50 | 0x3141c0 => block(args[0] + 0x10, 3),
        t if t == VIRTUALS + 0x58 => block(args[1], 3),
        t if t == VIRTUALS + 0x24 => block(args[0], 12),
        _ => Vec::new(),
    }
}

#[test]
fn cyclic_contact_parents_fault_before_the_velocity_call() {
    let mut mem = Guest::new();
    mem.map_zeroed(DATA.start, DATA.end - DATA.start, Permissions::RW)
        .unwrap();
    mem.set_u32(RECORD + 8, BODY).unwrap();
    mem.set_u32(BODY + 0x0c, BODY).unwrap();
    let mut cpu = CpuAbi {
        esp: SP,
        edi: RECORD,
        ..Default::default()
    };
    let Err(Trap::Memory(fault)) = velocity_clipped(0x1cfd10, &mut cpu, &mut mem) else {
        panic!("cyclic body should fault");
    };
    assert_eq!(fault.addr, BODY + 0x0c);
    assert_eq!(fault.reason, runtime::guest::FaultReason::InvalidOperation);
}

#[test]
fn sites_are_in_address_order_and_their_callees_are_kept() {
    assert_eq!(SITES.len(), 35);
    assert!(SITES.windows(2).all(|p| p[0].entry < p[1].entry));
    assert!(TARGETS.windows(2).all(|p| p[0] < p[1]));
    for t in TARGETS {
        assert!(CALLEES.iter().any(|c| c.0 == *t), "{t:#x}");
    }
    let cases = cases();
    for site in SITES {
        assert!(
            cases.iter().any(|c| c.entry == site.entry),
            "{:#x}",
            site.entry
        );
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn each_havok_constraint_site_matches_the_original() {
    let image = crate::callback_abi::image();
    let mut code: Original = image.original();
    let mut pristine = image.fixture_ram(DATA);
    pristine.bytes[DATA.start as usize..DATA.end as usize].fill(0);
    for site in SITES {
        let body = image.xbe.bytes_at(site.entry, site.len).unwrap();
        let returns: Vec<_> = Decoder::with_ip(32, body, site.entry.into(), DecoderOptions::NONE)
            .into_iter()
            .filter(|ins| ins.mnemonic() == iced_x86::Mnemonic::Call)
            .map(|ins| ins.next_ip32())
            .collect();
        assert_eq!(returns.as_slice(), site.resumes, "{:#x}", site.entry);
    }
    for case in cases() {
        let label = format!(
            "{:#x} {:x?} {:x?} {:x?} {:x?} {:x}",
            case.entry, case.registers, case.words, case.args, case.answers, case.eflags
        );
        let mut ram = pristine.clone();
        let mut mem = Guest::new();
        for range in [GLOBALS, DATA] {
            mem.map_zeroed(range.start, range.end - range.start, Permissions::RW)
                .unwrap();
        }
        for &(start, len, permissions) in CODE {
            mem.map_zeroed(start, len, permissions).unwrap();
        }
        for range in [GLOBALS, 0x1cf000..0x1d1000] {
            let bytes = &ram.bytes[range.start as usize..range.end as usize];
            mem.write_bytes(range.start, bytes, 1).unwrap();
        }
        mem.protect(0x1cf000, Permissions::RX).unwrap();
        let args = case
            .args
            .iter()
            .enumerate()
            .map(|(i, &v)| (SP + 4 + 4 * i as u32, v));
        for (a, value) in WORLD
            .iter()
            .copied()
            .chain(case.words.iter().copied())
            .chain([(SP, HARNESS_EXIT)])
            .chain(args)
        {
            mem.set_u32(a, value).unwrap();
            assert!(ram.load(a, &value.to_le_bytes()));
        }

        let mut dispatch = Dispatch::default();
        let root = Root {
            entry: case.entry,
            feature: FEATURE.into(),
            point: NAME.into(),
        };
        install(&mut dispatch, image.xbe, &[root]).unwrap();
        let calls = Arc::new(Mutex::new(Vec::<Seen>::new()));
        for &(target, pop) in CALLEES.iter().filter(|c| c.0 != case.entry) {
            let (calls, answers) = (calls.clone(), case.answers.clone());
            dispatch.register_override(target, "test callee", move |c, ctx, _| {
                let mut m = ctx.memory();
                let mut calls = calls.lock().unwrap();
                let value = answer(&answers, calls.len());
                calls.push(seen(target, c, |a| m.u32(a).unwrap_or(0)));
                let args = [4, 8].map(|o| m.u32(c.esp.wrapping_add(o)).unwrap_or(0));
                if target == 0x30bc40 {
                    m.set_u8(args[0], value as u8)?;
                }
                for (a, v) in callee(target, value, c, args) {
                    m.set_u32(a, v)?;
                }
                m.ret(c, pop)
            });
        }

        let rt = Runtime::new(mem, dispatch);
        let mut ctx = ExecCtx::new(rt.clone(), 1);
        let [eax, ecx, edx, ebx, esi, edi] = case.registers;
        let mut cpu = CpuAbi {
            eip: case.entry,
            esp: SP,
            eax,
            ecx,
            edx,
            ebx,
            ebp: 0x6666,
            esi,
            edi,
            eflags: case.eflags,
            mxcsr: case.mxcsr,
            xmm: [[0x55; 16]; 8],
            ..CpuAbi::default()
        };

        let mut oracle = lifted::cpu::to_interp(&cpu);
        let mut expected_calls = Vec::new();
        let raised = loop {
            assert!(expected_calls.len() < 400, "{label}: runaway");
            let step = match lifted::code::segment(&mut code, &mut oracle, &mut ram, 4000) {
                Ok(step) => step,
                Err(lifted::code::StepError::Exit(ir::interp::Exit::Fault {
                    pc,
                    fault: ir::Fault::SimdException,
                    ..
                })) => break Some(pc),
                Err(e) => panic!("{label}: {e}"),
            };
            if step == TransferAbi::ret(HARNESS_EXIT) {
                break None;
            }
            let mut c = lifted::cpu::from_interp(&oracle);
            let target = c.eip;
            let &(_, pop) = CALLEES
                .iter()
                .find(|x| x.0 == target && x.0 != case.entry)
                .unwrap_or_else(|| panic!("{label}: unexpected transfer {step:?}"));
            let value = answer(&case.answers, expected_calls.len());
            let word = |a: u32| {
                ram.bytes
                    .get(a as usize..a as usize + 4)
                    .map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap()))
            };
            expected_calls.push(seen(target, &c, word));
            let (args, back) = ([word(c.esp + 4), word(c.esp + 8)], word(c.esp));
            assert_eq!(step, TransferAbi::call(target, back), "{label}");
            assert!(
                site_at(case.entry).unwrap().resumes.contains(&back),
                "{label}"
            );
            if target == 0x30bc40 {
                assert!(ram.load(args[0], &[value as u8]));
            }
            for (a, v) in callee(target, value, &mut c, args) {
                assert!(ram.load(a, &v.to_le_bytes()));
            }
            // The callee's `ret`.
            c.eip = back;
            c.esp = c.esp.wrapping_add(4 + pop);
            oracle = lifted::cpu::to_interp(&c);
        };

        let result = Runner { max_transfers: 400 }.run(&mut cpu, &mut ctx, case.entry);
        match (raised, ctx.event(result.event_id)) {
            (None, Some(Event::HarnessExit)) => {}
            (
                Some(at),
                Some(Event::GuestException {
                    pc,
                    saved_eip,
                    exception: GuestException::SimdException,
                    ..
                }),
            ) => assert_eq!((*pc, *saved_eip, cpu.eip), (at, at, at), "{label}"),
            other => panic!("{label}: {other:?} {result:?}"),
        }
        assert_eq!(*calls.lock().unwrap(), expected_calls, "{label}");
        let expected = lifted::cpu::from_interp(&oracle);
        assert_eq!(cpu, expected, "{label}");
        crate::callback_abi::assert_memory(
            &rt.memory(),
            DATA.start,
            &ram.bytes[DATA.start as usize..DATA.end as usize],
            &label,
        );
    }
}
