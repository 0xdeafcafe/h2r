use super::*;
use runtime::{
    ExecCtx, Runner, Runtime,
    cpu::X87Abi,
    guest::{Access, Permissions},
    runner::HARNESS_EXIT,
};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::{Arc, Mutex};

/// Globals and `.rdata`, copied from the image.
const DATA: u32 = 0x40_0000;
const DATA_LEN: usize = 0x12_0000;
const ARENA: u32 = 0x61_0000;
const ARENA_LEN: usize = 0x2_0000;
const SP: u32 = 0x62_f000;
/// The shader state every walk works on.
const CTX: u32 = a(0x1000);
/// The tag table.
const TAGS: u32 = a(0x4000);
/// The static `prt3` and `PRTM` objects `0x137bd0` answers with, and their
/// virtual methods: `[vtable + 0x28]` and the shared `[vtable + 0x50]`.
const PRT3_OBJECT: u32 = 0x47_9868;
const PRTM_OBJECT: u32 = 0x47_9874;
const PRT3_TEMPLATE: u32 = 0x22_42a0;
const PRTM_TEMPLATE: u32 = 0x22_4d70;
const SET_TAG: u32 = 0x22_43a0;
const PRT3: u32 = 0x7072_7433;
/// An address no fixture maps.
const UNMAPPED: u32 = 0x7000_0000;
const PRTM: u32 = 0x5052_544d;

const fn a(offset: u32) -> u32 {
    ARENA + offset
}

const fn f(value: f32) -> u32 {
    value.to_bits()
}

/// A pass's packed range.
const fn span(start: u32, count: u32) -> u32 {
    start | count << 9
}

const VALUES: [f32; 5] = [-1.0, 0.5, 2.0, 0.0, f32::NAN];

#[test]
fn the_sites_are_ordered_disjoint_and_resume_inside_themselves() {
    assert_eq!(SITES.len(), 14);
    assert_eq!(SITES.iter().map(|s| s.len).sum::<usize>(), 11_227);
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
    for s in SITES {
        for &pc in s.pcs {
            assert!(s.entry < pc && pc < s.entry + s.len as u32, "{pc:#x}");
        }
        assert!(crate::render_submission_methods::entries().all(|e| e != s.entry));
        assert!(crate::render_pipeline_methods::entries().all(|e| e != s.entry));
    }
}

#[derive(Clone)]
struct Case {
    regs: CpuAbi,
    args: Vec<u32>,
    words: Vec<(u32, u32)>,
    /// What a stubbed callee returns in EAX; unlisted ones return zero.
    answers: Vec<(u32, u32)>,
    /// The single a stubbed callee returns in XMM0 or writes out.
    value: u32,
}

fn case() -> Case {
    Case {
        regs: CpuAbi {
            eax: 1,
            ecx: a(0x200),
            edx: a(0x300),
            ebx: CTX,
            esi: CTX,
            edi: CTX,
            ebp: 0x8888_8888,
            mxcsr: 0x1f80,
            x87: X87Abi {
                control: 0x037f,
                tag: 0xffff,
                ..CpuAbi::default().x87
            },
            ..CpuAbi::default()
        },
        args: vec![CTX, a(0x3000), 0, 0, 0, 0, 0],
        words: vec![],
        answers: vec![],
        value: f(0.5),
    }
}

fn with(edit: impl FnOnce(&mut Case)) -> Case {
    let mut c = case();
    edit(&mut c);
    c
}

/// Every device call of the two state walks, and the classes around them.
fn states() -> impl Iterator<Item = u32> {
    [3, 0x60, 0x88]
        .into_iter()
        .chain(CHAIN.iter().map(|&(code, _)| code))
        .chain([0xa6])
}

/// The tables the constant walks read, for one parameter at element 0.
fn parameter_tables(value_flags: u32) -> Vec<(u32, u32)> {
    let s = a(0x3100);
    let mut words = vec![
        (CTX + 0xc, s),
        (s + 0x40, a(0x3500)),
        (s + 0x48, a(0x3400)),
        (s + 0x50, a(0x3300)),
        (s + 0x58, a(0x3200)),
        (a(0x3000), span(0, 1)),
        (a(0x3300), 0),
        (a(0x3400), 0),
        (0x40_7488, a(0x5000)),
    ];
    // The function record and the range it maps into.
    words.extend([
        (a(0x3500), 1),
        (a(0x3504), 2),
        (a(0x3508), 3),
        (a(0x350c), 1),
        (a(0x3510), a(0x3800)),
        (a(0x3800), value_flags),
        (a(0x3804), f(2.0)),
        (a(0x3808), f(10.0)),
    ]);
    words
}

/// Tag 1 of group `group`, whose definition leads to datum 2 at `a(0x4800)`.
fn tags(group: u32) -> Vec<(u32, u32)> {
    vec![
        (0x4e_3b44, TAGS),
        (TAGS + 0x10, group),
        (TAGS + 0x18, a(0x4600)),
        (a(0x4624), a(0x4700)),
        (a(0x4700), 2),
        (TAGS + 0x28, a(0x4800)),
    ]
}

/// What `0x137bd0` and the virtual methods answer for `group`.
fn particle_answers(group: u32) -> Vec<(u32, u32)> {
    let object = if group == PRT3 {
        PRT3_OBJECT
    } else {
        PRTM_OBJECT
    };
    vec![
        (0x13_7bd0, object),
        (PRT3_TEMPLATE, a(0x4700)),
        (PRTM_TEMPLATE, a(0x4700)),
    ]
}

fn setup_cases() -> Vec<Case> {
    let mut all = vec![];
    for group in [0x1111_1111, PRTM, PRT3] {
        // Cached keys match, the shader tag matches, the bitmap layer changed.
        for (keys_match, last_tag, copy_flag, time) in [
            (true, 1, 0, 0.5),
            (true, 9, 0, -1.0),
            (false, 1, 0, 2.0),
            (false, 1, 0x200, 0.0),
        ] {
            for held in [0, 1] {
                all.push(with(|c| {
                    c.args = vec![CTX, 1, 0, 0, 0, 0, f(time)];
                    c.answers = particle_answers(group);
                    c.words = tags(group);
                    let keys = a(0x5000);
                    c.words.extend([
                        (a(0x485c), a(0x4900)),
                        (a(0x4904), a(0x4a00)),
                        (a(0x490c), a(0x4b00)),
                        (a(0x4914), a(0x4c00)),
                        (a(0x491c), a(0x4f00)),
                        (a(0x4a00), 0),
                        (a(0x4b00), 0),
                        (a(0x4c04), 3),
                        (a(0x4c08), 1),
                        (TAGS + 0x38, a(0x4d00)),
                        (a(0x4d20), a(0x4e00)),
                        (a(0x4e04), keys),
                        (keys + 0xf4, copy_flag << 16),
                        (keys + 0x104, 0x11),
                        (keys + 0x10c, 0x12),
                        (CTX, last_tag),
                        (CTX + 0x20, if keys_match { a(0x4e00) } else { held }),
                        (CTX + 0x24, if keys_match { keys } else { held * a(0x5400) }),
                        (CTX + 0x30, 0x0f0f),
                        (CTX + 0x34, 0xf0f0),
                        (0x48_506c, 0x1000_0001),
                        (0x48_509c, 0x2000_0002),
                    ]);
                }));
            }
        }
    }
    all
}

fn sampler_cases() -> Vec<Case> {
    let mut all = vec![];
    for count in [0, 8] {
        for mode in [0, 0x200] {
            all.push(with(|c| {
                c.regs.eax = CTX;
                c.args = vec![a(0x3000)];
                c.words = vec![
                    (a(0x3000), span(0, count)),
                    (CTX + 0xc, a(0x3100)),
                    (a(0x3110), a(0x3600)),
                    (CTX + 0x10, a(0x3200)),
                    (a(0x3224), a(0x3400)),
                    (CTX + 0x20, a(0x3900)),
                    (a(0x3924), a(0x3a00)),
                    (CTX + 0x24, a(0x3700)),
                    (a(0x37f4), mode << 16),
                    (CTX + 0x304, 0),
                    (CTX + 0x308, 7),
                    (CTX + 0x1520, 0x0302_0100),
                    (CTX + 0x1524, 0x0706_0504),
                ];
                let flags = [0x40, 0x440, 0x200, 0x600, 0x41, 0x442, 0x203, 0x601];
                for (i, flags) in (0..).zip(flags) {
                    c.words
                        .push((a(0x3400) + 4 * i, flags | (i & 7) << 16 | i << 24));
                    c.words.push((a(0x3600) + 4 * i, 0x1234_5678 >> i));
                }
                // No limit, a matching pass and a different one.
                c.words.extend([
                    (a(0x3a00), 0xffff),
                    (a(0x3a04), 1),
                    (a(0x3a08), 2),
                    (a(0x3a0c), 2),
                ]);
            }));
        }
    }
    all
}

fn state_cases() -> Vec<Case> {
    let mut all = vec![with(|c| c.words = vec![(a(0x3000), 0)])];
    for (n, state) in states().enumerate() {
        for kind in 0..4 {
            for keyed in [1, 0] {
                all.push(with(|c| {
                    c.value = f(VALUES[(n + kind as usize) % VALUES.len()]);
                    c.answers = vec![(0x13_bc00, 0x1122_3344)];
                    c.words = parameter_tables(if n % 2 == 0 { 0 } else { 0xf000 });
                    c.words
                        .extend([(a(0x3200), keyed << 8), (0x46_7020, state | kind << 24)]);
                }));
            }
        }
    }
    all
}

fn pixel_cases() -> Vec<Case> {
    let mut all = vec![with(|c| c.words = vec![(a(0x3000), 0)])];
    for (n, state) in [3, 0x10, 0x1b, 0x1c, 0x1d, 0x1e, 0x1f]
        .into_iter()
        .enumerate()
    {
        for kind in 0..4 {
            for keyed in [1, 0] {
                all.push(with(|c| {
                    c.value = f(VALUES[(n + kind as usize) % VALUES.len()]);
                    c.answers = vec![(0x13_bc00, 0x1122_3344)];
                    c.words = parameter_tables(if n % 2 == 0 { 0 } else { 0xf000 });
                    c.words.extend([
                        (a(0x3200), 2 | keyed << 16),
                        (0x46_703c, state | kind << 24),
                    ]);
                }));
            }
        }
    }
    all
}

fn stage_cases() -> Vec<Case> {
    let mut all = vec![with(|c| c.words = vec![(a(0x3000), 0)])];
    for state in [3, 0x10, 0x1b, 0x1c, 0x1d, 0x1e, 0x1f] {
        for kind in 0..4 {
            for direct in [1, 0] {
                for value in [-1.0, 0.5] {
                    all.push(with(|c| {
                        c.answers = vec![(0x13_1ed0, 0x1122_3344)];
                        c.words = vec![
                            (a(0x3000), span(0, 2)),
                            (CTX + 0x20, a(0x3100)),
                            (a(0x313c), a(0x3200)),
                            (a(0x3200), 2 | direct << 16 | 1 << 24),
                            (a(0x3204), 3 | direct << 16),
                            (CTX + 0x5c, f(value)),
                            (CTX + 0x60, f(value * 3.0)),
                            (0x46_703c, state | kind << 24),
                        ];
                    }));
                }
            }
        }
    }
    all
}

/// Both vertex walks load the shader tables before testing the count.
/// The colour walk also reads the pass mode at [ctx+0x24]+0xf6.
fn empty_vertex_pass() -> Case {
    with(|c| {
        c.args = vec![a(0x3000)];
        c.words = vec![
            (a(0x3000), span(0, 0)),
            (CTX + 0x20, a(0x3100)),
            (a(0x310c), a(0x3200)),
            (a(0x313c), a(0x3200)),
            (CTX + 0x24, a(0x3400)),
        ];
    })
}

fn pass_animation_cases() -> Vec<Case> {
    let mut all = vec![empty_vertex_pass()];
    // The damaged object is absent, new, cached, or cached at another frame.
    for (object, held, frame) in [(0, 0, 0), (1, 0, 0), (1, 1, 7), (1, 1, 8)] {
        for time in [-1.0, 0.5, 2.5] {
            all.push(with(|c| {
                c.args = vec![a(0x3000)];
                let mut words = tags(0);
                words.extend([
                    (a(0x3000), span(0, 5)),
                    (CTX + 0x20, a(0x3100)),
                    (a(0x310c), a(0x3200)),
                    // A copy with a frame blend, a clear, the damage source,
                    // another source and a plain copy.
                    (a(0x3200), 0x0201_0000),
                    (a(0x3204), 0x0001_00ff),
                    (a(0x3208), 0x0002_0bff),
                    (a(0x320c), 0x0003_05ff),
                    (a(0x3210), 0x0004_0001),
                    (CTX + 0x320, 2),
                    (CTX + 0x338, f(time)),
                    (a(0x4844), 4),
                    (a(0x4848), a(0x4a00)),
                    (a(0x4a0c), 0x0010_0000),
                    (a(0x4a80), 0x0010_0000),
                    (a(0x4a04), 0x0040_0020),
                    (a(0x4ae8 + 4), 0x0040_0020),
                    (0x4e_0344, a(0x5100) * object),
                    (a(0x5180), 1),
                    (a(0x5184), a(0x5200)),
                    (0x4e_0348, a(0x5300)),
                    (a(0x5204), 6),
                    (a(0x5308), 6),
                    (a(0x521c), 2),
                    (CTX + 0x1320 + 0x80, if held == 1 { 2 } else { 9 }),
                    (CTX + 0x1338 + 0x80, f(7.0)),
                    (0x48_5a60, if held == 1 { frame } else { 1 }),
                    (0x48_5a80, a(0x5400)),
                    (a(0x5464), 0x77),
                ]);
                c.words = words;
            }));
        }
    }
    all
}

fn colour_cases() -> Vec<Case> {
    let mut all = vec![empty_vertex_pass()];
    for value in VALUES {
        for mode in [0, 0x200] {
            all.push(with(|c| {
                c.args = vec![a(0x3000)];
                c.value = f(value);
                c.answers = vec![(0x13_1e50, 0x1122_3344)];
                c.words = vec![
                    (a(0x3000), span(0, 6)),
                    (CTX + 0x20, a(0x3100)),
                    (a(0x313c), a(0x3200)),
                    (a(0x3124), a(0x3300)),
                    (CTX + 0x24, a(0x3400)),
                    (a(0x34f4), mode << 16),
                    (CTX + 0x304, 1),
                    (CTX + 0x1520, 0x0302_0100),
                    (CTX + 0x1524, 0x0706_0504),
                    (a(0x3300), 0x0001_ffff),
                    (a(0x3304), 2),
                ];
                let flags = [0x40, 0x440, 0xa00, 0xe00, 0x801, 0x20a];
                for (i, flags) in (0..).zip(flags) {
                    c.words
                        .push((a(0x3200) + 4 * i, flags | (i | 8) << 16 | 1 << 24));
                }
            }));
        }
    }
    all
}

fn animation_cases() -> Vec<Case> {
    let mut all = vec![with(|c| c.words = vec![(CTX + 0x1420, 0)])];
    for frozen in [0, 1] {
        for (time, step) in [(0.0, 0.5), (0.75, 1.0), (5.0, -2.0), (-3.0, f32::NAN)] {
            all.push(with(|c| {
                c.args = vec![CTX];
                c.words = tags(0);
                c.words.extend([
                    (CTX + 0x1420, 0b1111),
                    (CTX + 0x2c, f(step)),
                    (0x4b_a018, frozen << 8),
                    (TAGS + 0x18, a(0x4600)),
                    (a(0x4644), 24),
                ]);
                // No datum, a manual record, a fixed one and a periodic one.
                for (i, (datum, flags, duration)) in
                    (0..).zip([(u32::MAX, 0, 0.0), (1, 1, 0.0), (1, 0, 0.0), (1, 0, 2.0)])
                {
                    let record = CTX + 0x1320 + 0x40 * i;
                    c.words.extend([
                        (record, datum),
                        (record + 4, flags),
                        (record + 0x10, f(100.0)),
                        (record + 0x14, f(time)),
                        (record + 0x18, f(duration)),
                    ]);
                }
            }));
        }
    }
    all
}

fn periodic_cases() -> Vec<Case> {
    let mut all = vec![];
    let start = |c: &mut Case, kind: u32, index: u32| {
        c.regs.edi = kind;
        c.regs.ecx = index;
        c.regs.edx = CTX;
        c.regs.eax = a(0x8200);
    };
    for kind in 0..4 {
        for function in 0..7 {
            for value in [-0.75, 0.0, 0.3, 1.5] {
                all.push(with(|c| {
                    start(c, kind, 1);
                    c.args = vec![0, function];
                    c.words = vec![(CTX + 0x60, f(value))];
                }));
            }
        }
    }
    // Light colour, then all sixteen scale-table entries, including shared tails.
    for kind in 4..=20 {
        for scaled in [0, 2] {
            all.push(with(|c| {
                start(c, kind, 1);
                c.args = vec![scaled, 0];
                c.words = vec![
                    (CTX + 0x114, 11),
                    (CTX + 0x118, 12),
                    (CTX + 0x11c, 13),
                    (CTX + 0x80 * 4 + 0x12e8, 640),
                    (CTX + 0x80 * 4 + 0x12ec, 480),
                ];
            }));
        }
    }
    all
}

fn animated_cases() -> Vec<Case> {
    let mut all = vec![];
    let start = |c: &mut Case, kind: u32, selector: u32| {
        c.regs.eax = a(0x3000);
        c.regs.ebx = kind;
        c.args = vec![0, selector, a(0x8200)];
        c.words = vec![
            (a(0x3000), 5),
            (a(0x3004), 6),
            (a(0x3008), 7),
            (a(0x3010), a(0x3800)),
            (a(0x3804), f(2.0)),
            (a(0x3808), f(10.0)),
        ];
    };
    for kind in 0..3 {
        for selector in 0..7 {
            for value in VALUES {
                for flags in [0, 0xf000] {
                    all.push(with(|c| {
                        start(c, kind, selector);
                        c.value = f(value);
                        c.words.push((a(0x3800), flags));
                    }));
                }
            }
        }
    }
    for (count, keys) in [(0, 0), (0, a(0x3800)), (2, a(0x3800))] {
        all.push(with(|c| {
            start(c, 4, 0);
            c.words.extend([
                (a(0x300c), count),
                (a(0x3010), keys),
                (0x46_86cc, a(0x3900)),
                (a(0x3904), f(1.0)),
                (a(0x3908), f(2.0)),
                (a(0x390c), f(3.0)),
            ]);
        }));
    }
    all
}

fn transform_cases() -> Vec<Case> {
    let mut all = vec![];
    for kind in 5..=20 {
        for (spin, angle) in [(0.0, 0.25), (-2.0, 0.25), (1.0, -0.6)] {
            all.push(with(|c| {
                c.regs.eax = 1;
                c.regs.ecx = CTX;
                c.regs.edx = a(0x8200);
                c.args = vec![kind];
                let record = CTX + 0x360;
                c.words = vec![
                    (record + 0x1c, f(1.5)),
                    (record + 0x20, f(-0.5)),
                    (record + 0x24, f(0.25)),
                    (record + 0x28, f(0.75)),
                    (record + 0x30, f(0.125)),
                    (record + 0x34, f(angle)),
                    (CTX + 0x394, f(spin)),
                    (CTX + 0x37c, f(2.0)),
                    (CTX + 0x380, f(3.0)),
                    (record + 0x14, f(angle)),
                ];
            }));
        }
    }
    all
}

fn extern_cases() -> Vec<Case> {
    let mut all = vec![];
    for dirty in [0, 1] {
        for (index, group) in [(u32::MAX, 0), (1, 0x7368_6164), (1, 0x1234)] {
            all.push(with(|c| {
                c.regs.edi = index;
                c.args = vec![21, 22, 23, 24, 25];
                c.words = tags(group);
                c.words.extend([
                    (0x46_70bc, dirty),
                    (a(0x463c), 0x0040_0000),
                    (a(0x4640), 0x20),
                    (a(0x4644), f(0.5)),
                    (a(0x4648), f(0.25)),
                ]);
            }));
        }
    }
    all
}

fn particle_cases() -> Vec<Case> {
    let mut all = vec![];
    for group in [PRTM, PRT3, 0x1234] {
        for (slot, count, scale, halve) in [
            (0, 3, 2.5, 0),
            (1, 3, 9.0, 1),
            (2, 3, -1.0, 0),
            (3, 0, 1.0, 0),
            (5, 3, 1.0, 0),
        ] {
            all.push(with(|c| {
                c.regs.eax = slot;
                c.args = vec![1, f(scale), a(0x8200)];
                c.answers = particle_answers(group);
                c.words = tags(group);
                c.words.extend([
                    (a(0x485c), a(0x4900)),
                    (a(0x4900), count),
                    (a(0x4904), a(0x4a00)),
                    (a(0x4a04), 0x0000_0000),
                    (0x4b_a018, halve << 8),
                ]);
                for i in 0..6 {
                    c.words.push((0x48_5b28 + 4 * i, f(1.0)));
                }
                // Thresholds ten bytes apart, six bytes in.
                for i in 0..3u32 {
                    let at = a(0x4a00) + 6 + 10 * i;
                    c.words.push((at, f(1.0 + i as f32)));
                }
            }));
        }
    }
    all
}

fn set_state_cases() -> Vec<Case> {
    states()
        .map(|state| {
            with(|c| {
                c.regs.esi = state;
                c.regs.edi = 0x0102_0304;
                c.args = vec![];
                c.words = vec![(0x40_7488, a(0x5000)), (0x40_7490, 5)];
            })
        })
        .collect()
}

fn cases(entry: u32) -> Vec<Case> {
    match entry {
        0x01_6b90 => setup_cases(),
        0x01_7170 => sampler_cases(),
        0x01_7b60 => state_cases(),
        0x01_8560 => pixel_cases(),
        0x01_8a90 => pass_animation_cases(),
        0x01_9ca0 => colour_cases(),
        0x01_ab50 => stage_cases(),
        0x01_b0a0 => animation_cases(),
        0x01_b2c0 => periodic_cases(),
        0x01_b580 => animated_cases(),
        0x01_b790 => transform_cases(),
        0x01_bbf0 => extern_cases(),
        0x01_bf50 => particle_cases(),
        0x02_22d0 => set_state_cases(),
        _ => panic!("no case for {entry:#x}"),
    }
}

/// The stack bytes a stubbed callee pops.
fn pops(target: u32) -> u32 {
    if CHAIN.iter().any(|&(_, t)| t == target) {
        return 4;
    }
    match target {
        0x01_6b90 => 0x1c,
        0x01_9530 => 0x10,
        0x01_8900 | 0x01_9be0 | 0x01_ab50 | 0x01_7420 | 0x01_b230 | 0x01_b2c0 | 0x3f_5e30 => 8,
        0x01_6f60 | 0x01_7000 | 0x01_89a0 | 0x01_7170 | 0x01_74d0 | 0x01_8a90 | 0x01_9ca0
        | 0x01_a170 | 0x01_b0a0 | 0x01_8ee0 | 0x13_bc00 | 0x01_43c0 | 0x3f_5d20 | SET_TAG => 4,
        _ => 0,
    }
}

/// The words a callee leaves behind.
fn outputs(target: u32, cpu: &CpuAbi, value: u32) -> Vec<(u32, u32)> {
    match target {
        // Four singles, spread over the clamp's cases.
        0x01_b2c0 => [value, f(1.5), f(-0.5), f(0.25)]
            .into_iter()
            .zip(0..)
            .map(|(v, i)| (cpu.eax + 4 * i, v))
            .collect(),
        0x13_1bb0 => (0..3).map(|i| (cpu.eax + 4 * i, value + i)).collect(),
        _ => vec![],
    }
}

fn effect(c: &mut CpuAbi, target: u32, answer: u32, value: u32) {
    c.eax = answer;
    // 0x131ed0 keeps ECX, which its caller reads back.
    if target != 0x13_1ed0 {
        c.ecx = 0x4444;
    }
    c.edx = 0xdead;
    c.eflags = 0xad7 | (c.eflags & DF);
    c.xmm[0] = u128::from(value).to_le_bytes();
}

struct Boundary {
    label: String,
    target: u32,
    cpu: CpuAbi,
    memory: Vec<u8>,
    answer: u32,
    value: u32,
    writes: Vec<(u32, u32)>,
}

const REGIONS: [(u32, usize); 2] = [(DATA, DATA_LEN), (ARENA, ARENA_LEN)];

/// How a run ended other than by returning.
#[derive(Debug, PartialEq)]
enum Raised {
    /// The address, and whether it was a write.
    Memory(u32, bool),
    Guest(u32, GuestException),
    Unmodelled(u32),
}

/// What the lifted original raised, under the x87 status word it left.
fn retail_raised(error: lifted::StepError, status: u16) -> Raised {
    use ir::interp::Exit;
    let lifted::StepError::Exit(exit) = error else {
        panic!("{error}");
    };
    match exit {
        Exit::Memory { fault, .. } => Raised::Memory(fault.addr, fault.write),
        Exit::Fault {
            pc,
            fault: ir::Fault::SimdException,
            ..
        } => Raised::Guest(pc, GuestException::SimdException),
        Exit::Fault {
            pc,
            fault: ir::Fault::FpError,
            ..
        } => Raised::Guest(pc, GuestException::FpError { status }),
        Exit::Stop {
            pc,
            reason: ir::StopReason::Unmodelled,
        } => Raised::Unmodelled(pc),
        other => panic!("{other:?}"),
    }
}

/// What the installed port raised; `None` for a return to the harness.
fn port_raised(event: Option<&Event>, cpu: &CpuAbi, label: &str) -> Option<Raised> {
    match event {
        Some(Event::HarnessExit) => None,
        Some(Event::MemoryFault { fault, .. }) => {
            Some(Raised::Memory(fault.addr, fault.access == Access::Write))
        }
        Some(Event::GuestException { pc, exception, .. }) => {
            assert_eq!(cpu.eip, *pc, "{label}");
            Some(Raised::Guest(*pc, *exception))
        }
        Some(Event::GeneratedStop {
            pc,
            reason: StopReason::Unmodelled,
            ..
        }) => {
            assert_eq!(cpu.eip, *pc, "{label}");
            Some(Raised::Unmodelled(*pc))
        }
        other => panic!("{label}: {other:?}"),
    }
}

#[derive(Default)]
struct Tally {
    /// The return addresses each entry's cases reached.
    reached: BTreeMap<u32, BTreeSet<u32>>,
    memory: usize,
    pending: usize,
    simd: usize,
    unmodelled: usize,
}

/// Run every case of every site, `variants` ways, on the port and the lifted
/// original, and compare them at each call and at the end.
fn compare(variants: usize, vary: impl Fn(usize, &mut CpuAbi, &mut Vec<(u32, u32)>)) -> Tally {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(ARENA..0x70_0000);
    let data = ram.bytes[DATA as usize..][..DATA_LEN].to_vec();
    // The code pages: the bodies read their x87 instructions and jump tables.
    let pages: BTreeSet<u32> = SITES
        .iter()
        .flat_map(|s| (s.entry >> 12)..=((s.entry + s.len as u32 + 0x40) >> 12))
        .map(|page| page << 12)
        .chain(targets().map(|pc| pc & !0xfff))
        .collect();
    let mut tally = Tally::default();
    for s in SITES {
        // One site a runtime, so its callees that are sites can be stubbed.
        let mut mem = Guest::new();
        for &page in &pages {
            mem.map_zeroed(page, 0x1000, Permissions::RW).unwrap();
            mem.write_bytes(page, &ram.bytes[page as usize..][..0x1000], 1)
                .unwrap();
            mem.protect(page, Permissions::RX).unwrap();
        }
        mem.map_zeroed(DATA, DATA_LEN as u32, Permissions::RW)
            .unwrap();
        mem.map_zeroed(ARENA, ARENA_LEN as u32, Permissions::RW)
            .unwrap();
        let roots = [Root {
            entry: s.entry,
            feature: FEATURE.into(),
            point: NAME.into(),
        }];
        let mut dispatch = Dispatch::default();
        install(&mut dispatch, image.xbe, &roots).unwrap();
        let rt = Runtime::new(mem, dispatch);
        let mut ctx = ExecCtx::new(rt.clone(), 1);
        let expected: Arc<Mutex<VecDeque<Boundary>>> = Arc::default();
        for &target in s.targets {
            let expected = expected.clone();
            rt.edit_dispatch(|d| {
                d.register_override(target, "test callee", move |c, ctx, _| {
                    let b = expected.lock().unwrap().pop_front().expect("extra call");
                    assert_eq!(b.target, target, "{}", b.label);
                    assert_eq!(c, &b.cpu, "{}", b.label);
                    let mut m = ctx.memory();
                    crate::callback_abi::check_snapshot(&REGIONS, &m, &b.memory, &b.label);
                    for (address, value) in b.writes {
                        m.set_u32(address, value)?;
                    }
                    effect(c, target, b.answer, b.value);
                    m.ret(c, pops(target))
                });
            });
        }
        let reached = tally.reached.entry(s.entry).or_default();
        for (number, case) in cases(s.entry).into_iter().enumerate() {
            for variant in 0..variants {
                let label = format!("{:#x} case {number} variant {variant}", s.entry);
                let mut cpu = case.regs.clone();
                cpu.eip = s.entry;
                cpu.esp = SP;
                // Every other case starts with DF and the status flags set.
                cpu.eflags = if number % 2 == 0 { 2 } else { 0xcd7 };
                for x in &mut cpu.xmm {
                    *x = [0x55; 16];
                }
                let mut words = case.words.clone();
                words.push((SP, HARNESS_EXIT));
                for (i, arg) in case.args.iter().enumerate() {
                    words.push((SP + 4 + 4 * i as u32, *arg));
                }
                vary(variant, &mut cpu, &mut words);
                // The same start in both memories.
                ram.bytes[DATA as usize..][..DATA_LEN].copy_from_slice(&data);
                ram.bytes[ARENA as usize..][..ARENA_LEN].fill(0);
                for (address, value) in words {
                    assert!(ram.load(address, &value.to_le_bytes()));
                }
                {
                    let mut m = rt.memory();
                    for (base, len) in REGIONS {
                        m.write_bytes(base, &ram.bytes[base as usize..][..len], 1)
                            .unwrap();
                    }
                }
                let mut oracle = lifted::cpu::to_interp(&cpu);
                let mut segments = 0;
                let retail = loop {
                    segments += 1;
                    assert!(segments <= 256, "{label}: no return");
                    let step = lifted::code::segment(&mut code, &mut oracle, &mut ram, 20_000);
                    let step = match step {
                        Ok(step) => step,
                        Err(error) => break Some(retail_raised(error, oracle.x87.status)),
                    };
                    if step == TransferAbi::ret(HARNESS_EXIT) {
                        break None;
                    }
                    let called = lifted::cpu::from_interp(&oracle);
                    let target = called.eip;
                    assert!(s.targets.contains(&target), "{label}: unpinned {target:#x}");
                    let resume = u32::from_le_bytes(
                        ram.bytes[called.esp as usize..][..4].try_into().unwrap(),
                    );
                    assert_eq!(step, TransferAbi::call(target, resume), "{label}");
                    assert!(s.pcs.contains(&resume), "{label}: resume {resume:#x}");
                    reached.insert(resume);
                    let memory = crate::callback_abi::snapshot(&REGIONS, &ram.bytes);
                    let writes = outputs(target, &called, case.value);
                    for &(address, value) in &writes {
                        assert!(ram.load(address, &value.to_le_bytes()));
                    }
                    let answer = case
                        .answers
                        .iter()
                        .find(|&&(t, _)| t == target)
                        .map_or(0, |&(_, v)| v);
                    let mut back = called.clone();
                    effect(&mut back, target, answer, case.value);
                    back.eip = resume;
                    back.esp += 4 + pops(target);
                    oracle = lifted::cpu::to_interp(&back);
                    expected.lock().unwrap().push_back(Boundary {
                        label: format!("{label} call {target:#x} returning to {resume:#x}"),
                        target,
                        cpu: called,
                        memory,
                        answer,
                        value: case.value,
                        writes,
                    });
                };
                let result = Runner { max_transfers: 256 }.run(&mut cpu, &mut ctx, s.entry);
                let raised = port_raised(ctx.event(result.event_id), &cpu, &label);
                assert_eq!(raised, retail, "{label}");
                assert!(expected.lock().unwrap().is_empty(), "{label}: missing call");
                let mut left = lifted::cpu::from_interp(&oracle);
                if raised.is_some() {
                    left.eip = cpu.eip;
                }
                assert_eq!(cpu, left, "{label}");
                for (base, len) in REGIONS {
                    let bytes = &ram.bytes[base as usize..][..len];
                    crate::callback_abi::assert_memory(&rt.memory(), base, bytes, &label);
                }
                match raised {
                    Some(Raised::Memory(..)) => tally.memory += 1,
                    Some(Raised::Guest(_, GuestException::FpError { .. })) => tally.pending += 1,
                    Some(Raised::Guest(..)) => tally.simd += 1,
                    Some(Raised::Unmodelled(_)) => tally.unmodelled += 1,
                    None => {}
                }
            }
        }
    }
    tally
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn each_pass_routine_matches_the_original_at_every_call_and_return() {
    let tally = compare(1, |_, _, _| {});
    assert_eq!(
        (tally.memory, tally.pending, tally.simd, tally.unmodelled),
        (0, 0, 0, 0)
    );
    // Every call site is taken by some case.
    for s in SITES {
        let wanted: BTreeSet<u32> = s.pcs.iter().copied().collect();
        assert_eq!(tally.reached[&s.entry], wanted, "{:#x} call sites", s.entry);
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn each_pass_routine_faults_like_the_original() {
    let tally = compare(6, |variant, cpu, words| match variant {
        // An exception already pending.
        0 => (cpu.x87.control, cpu.x87.status) = (0x037e, 0x8081),
        // Unmasked invalid, on an empty and on a full stack.
        1 => cpu.x87.control = 0x037e,
        2 => (cpu.x87.control, cpu.x87.tag) = (0x037e, 0),
        // Unmasked precision.
        3 => cpu.x87.control = 0x035f,
        // Unmasked SIMD exceptions.
        4 => cpu.mxcsr = 0,
        // No tag table and no shader definition.
        _ => words.extend([(0x4e_3b44, UNMAPPED), (CTX + 0x20, UNMAPPED)]),
    });
    assert!(tally.memory > 0, "memory faults");
    assert!(tally.pending > 0, "pending x87 exceptions");
    assert!(tally.simd > 0, "SIMD exceptions");
    assert!(tally.unmodelled > 0, "unmodelled x87 cases");
}

#[test]
fn a_faulting_memory_or_preserves_flags() {
    let mut mem = Guest::new();
    mem.map_zeroed(CTX, 0x1000, Permissions::READ).unwrap();
    let mut cpu = CpuAbi {
        eflags: 2 | CF | ZF,
        eflags_defined: CF,
        ..CpuAbi::default()
    };
    let fault = or_memory(&mut cpu, &mut mem, CTX, 1).unwrap_err();
    assert_eq!((fault.addr, fault.access), (CTX, Access::Write));
    assert_eq!((cpu.eflags, cpu.eflags_defined), (2 | CF | ZF, CF));
}

#[test]
fn an_unmasked_x87_exception_is_reported_at_the_next_waiting_instruction() {
    const CODE: u32 = 0x1000;
    const STACK: u32 = 0x2000;
    const SIGNALLING: u32 = 0x7f80_0001;
    let mut mem = Guest::new();
    mem.map_zeroed(CODE, 0x2000, Permissions::RW).unwrap();
    // `fld dword ptr [esp]; fistp dword ptr [esp+4]`.
    mem.write(CODE, [0xd9, 0x04, 0x24, 0xdb, 0x5c, 0x24, 0x04])
        .unwrap();
    mem.set_u32(STACK, SIGNALLING).unwrap();
    mem.set_u32(STACK + 4, 0x1234_5678).unwrap();
    let mut cpu = case().regs;
    cpu.esp = STACK;
    cpu.x87.control = 0x037e;

    // The load is suppressed; the store finds the exception pending.
    x87(&mut cpu, &mut mem, CODE, Some(STACK)).unwrap();
    assert_eq!(cpu.x87.tag, 0xffff);
    let before = cpu.clone();
    let fault = x87(&mut cpu, &mut mem, CODE + 3, Some(STACK + 4)).unwrap_err();
    assert_eq!(fault, raise(CODE + 3, PENDING));
    assert_eq!(cpu, before);
    assert_eq!(mem.u32(STACK + 4).unwrap(), 0x1234_5678);

    let mut ctx = ExecCtx::new(Runtime::new(Guest::new(), Dispatch::default()), 1);
    let transfer = finish(&mut cpu, &mut ctx, Err(fault)).unwrap();
    let status = cpu.x87.status;
    assert!(matches!(
        ctx.event(transfer.event_id),
        Some(Event::GuestException {
            pc,
            exception: GuestException::FpError { status: s },
            ..
        }) if *pc == CODE + 3 && *s == status
    ));
    assert_eq!(cpu.eip, CODE + 3);
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn the_virtual_targets_are_the_retail_vtable_slots() {
    let image = crate::callback_abi::image();
    let word = |at: u32| u32::from_le_bytes(image.xbe.bytes_at(at, 4).unwrap().try_into().unwrap());
    for (object, vtable, template) in [
        (PRT3_OBJECT, 0x45_35f0, PRT3_TEMPLATE),
        (PRTM_OBJECT, 0x45_3598, PRTM_TEMPLATE),
    ] {
        assert_eq!(word(object), vtable);
        assert_eq!(word(vtable + 0x28), template);
        assert_eq!(word(vtable + 0x50), SET_TAG);
    }
    for (entry, wanted) in [
        (0x01_6b90, &[PRT3_TEMPLATE, PRTM_TEMPLATE][..]),
        (0x01_bf50, &[PRT3_TEMPLATE, PRTM_TEMPLATE, SET_TAG]),
    ] {
        let site = SITES.iter().find(|s| s.entry == entry).unwrap();
        for target in wanted {
            assert!(site.targets.contains(target), "{entry:#x} {target:#x}");
        }
    }
}
