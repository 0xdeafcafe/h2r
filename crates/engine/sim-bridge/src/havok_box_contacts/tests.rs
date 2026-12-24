use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use super::*;
use ir::interp::{Exit, FlatMemory, Flow, MemFault, Memory};
use lifted::code::StepError;
use runtime::{
    Event, ExecCtx, Guest, Runner, Runtime, events::GuestException, guest::Permissions,
    runner::HARNESS_EXIT,
};

const SP: u32 = 0x61_f000;
const DATA: std::ops::Range<u32> = 0x61_0000..0x62_0000;
/// The image's constants and tables the bodies read.
const IMAGE: std::ops::Range<u32> = 0x41_0000..0x49_0000;

const THIS: u32 = 0x61_2000;
const OUT: u32 = 0x61_3000;
const IDS: u32 = 0x61_3100;
const CONTACT: u32 = 0x61_3200;
const VECTORS: u32 = 0x61_3300;
const MASK: u32 = 0x61_3400;
const MANIFOLD: u32 = 0x61_4000;
const BODY_A: u32 = 0x61_5000;
const BODY_B: u32 = 0x61_5100;
const HOLDER: u32 = 0x61_6000;
const ARRAY: u32 = 0x61_6010;
const POINTS: u32 = 0x61_7000;
const MANAGER: u32 = 0x61_8000;
const VTABLE: u32 = 0x61_8100;
/// Nonzero: the contact manager refuses the point.
const REFUSE: u32 = 0x61_8010;

const ADD_VIRTUAL: u32 = 0x70_0000;
const REMOVE_VIRTUAL: u32 = 0x70_0010;

/// The pages of the ports, resumes and callees: the runner only enters
/// executable pages.
const CODE: &[(u32, u32)] = &[
    (0x002d_9000, 0x2000),
    (0x0030_5000, 0x4000),
    (ADD_VIRTUAL, 0x1000),
];

/// The callees outside this module and the argument bytes each pops.
const EXTERNAL: &[(u32, u32)] = &[
    (0x002d_91d0, 0),
    (0x002d_a6e0, 8),
    (0x002d_a730, 8),
    (0x0030_8180, 0xc),
    (0x0030_81b0, 0),
    (0x0030_8200, 0xc),
    (ADD_VIRTUAL, 0x10),
    (REMOVE_VIRTUAL, 4),
];

#[test]
fn ports_are_sorted_and_resumes_lie_inside_their_bodies() {
    assert_eq!(PORTS.len(), 32);
    assert!(PORTS.windows(2).all(|p| p[0].entry < p[1].entry));
    let mut resumes = BTreeSet::new();
    for port in PORTS {
        let body = port.entry..port.entry + port.len as u32;
        for &pc in port.resumes {
            assert!(body.contains(&pc), "{pc:#x}");
            assert!(resumes.insert(pc), "{pc:#x}");
        }
        for &target in port.calls {
            assert!(
                PORTS.iter().any(|p| p.entry == target) || EXTERNAL.iter().any(|e| e.0 == target),
                "{target:#x}"
            );
        }
    }
    assert_eq!(
        base_cases()
            .iter()
            .map(|c| c.entry)
            .collect::<BTreeSet<_>>()
            .len(),
        PORTS.len()
    );
}

#[test]
fn completeness_calls_return_to_instruction_boundaries() {
    assert_eq!(
        leaf::COMPLETE_RESUMES,
        &[0x30582b, 0x305848, 0x305859, 0x305866]
    );
}

#[test]
fn comparisons_commit_condition_codes_and_wait_before_the_next_load() {
    let mut mem = Guest::new();
    mem.map_zeroed(DATA.start, 0x1000, Permissions::RW).unwrap();
    mem.set_u32(DATA.start, 1f32.to_bits()).unwrap();
    let mut cpu = CpuAbi::default();
    let mut m = M::new(&mut cpu, &mut mem);
    m.fld((0x307c60, 0x181), DATA.start).unwrap();
    m.fcom((0x307c73, 0x051), DATA.start, 0).unwrap();
    assert_eq!(m.c.x87.status & 0x4500, 0x4000);
    assert_eq!(
        (
            m.c.x87.instruction_pointer,
            m.c.x87.opcode,
            m.c.x87.data_pointer
        ),
        (0x307c73, 0x051, DATA.start)
    );
    m.c.x87.status |= 0x81;
    let before = m.c.x87;
    assert!(matches!(
        m.fld((0x307c82, 0x141), 0xffff_0000),
        Err(Trap::Exception(0x307c82, GuestException::FpError { .. }))
    ));
    assert_eq!(m.c.x87, before);
}

#[derive(Clone)]
struct Case {
    entry: u32,
    /// `eax`, `ecx`, `ebx`, `edi`.
    registers: [u32; 4],
    /// `ebp`, `edx`, `esi`, which only a continuation reads.
    frame: [u32; 3],
    args: Vec<u32>,
    /// Words written over the scene's.
    words: Vec<(u32, u32)>,
    /// `eax` as every stubbed callee leaves it.
    returns: u32,
    scene: usize,
}

fn call(entry: u32, args: &[u32]) -> Case {
    Case {
        entry,
        registers: [1, THIS, 4, 6],
        frame: [0x6666, 3, 5],
        args: args.to_vec(),
        words: Vec::new(),
        returns: 2,
        scene: 0,
    }
}

/// Every port entered with well-formed arguments.
fn base_cases() -> Vec<Case> {
    let tolerance = 0.05f32.to_bits();
    let mut out = Vec::new();
    for feature in [0x00, 0x11, 0x22, 0x35] {
        for edge in [0, 1, 2] {
            let mut c = call(0x0030_56a0, &[edge]);
            c.registers = [feature, 1, MASK, 6];
            out.push(c);
        }
        let mut c = call(0x0030_5730, &[]);
        c.registers = [feature, 1, 4, MASK];
        out.push(c);
    }
    let mut held = call(0x0030_58b0, &[OUT, IDS]);
    held.registers[1] = MANIFOLD;
    out.push(held);
    out.extend([
        call(0x0030_5790, &[MANIFOLD, 0x00, 0x20]),
        call(0x0030_5790, &[MANIFOLD, 0x10, 0x30]),
        call(0x0030_5900, &[VECTORS, VECTORS + 0x10, OUT]),
        call(0x0030_5940, &[VECTORS]),
        call(0x0030_5990, &[OUT, VECTORS, VECTORS + 0x10, VECTORS + 0x20]),
        call(0x0030_5a60, &[OUT, MANIFOLD]),
        call(0x0030_5b30, &[OUT, 1, 2]),
        call(0x0030_5bf0, &[OUT, IDS]),
        call(0x0030_5d40, &[OUT, IDS]),
        call(0x0030_5ca0, &[OUT, IDS, CONTACT]),
        call(0x0030_5e10, &[OUT, IDS, CONTACT]),
        call(0x0030_5eb0, &[OUT, IDS, CONTACT]),
        call(0x0030_5f60, &[MANIFOLD, CONTACT, IDS]),
        call(0x0030_61c0, &[MANIFOLD, 0x0001_0000, 0, 0, tolerance]),
        call(0x0030_62e0, &[MANIFOLD, 0x0001_0003, 0, 0, tolerance]),
        call(0x0030_6400, &[]),
        call(0x0030_6580, &[OUT]),
        call(0x0030_6e70, &[CONTACT]),
        call(0x0030_6f80, &[OUT, CONTACT]),
        call(0x0030_72f0, &[MANIFOLD]),
        call(0x0030_7530, &[MANIFOLD]),
        call(0x0030_76a0, &[MANIFOLD, IDS, tolerance]),
        call(
            0x0030_7720,
            &[MANIFOLD, 0, 1, 1, 2, VECTORS, VECTORS + 0x10, tolerance],
        ),
        call(0x0030_7840, &[MANIFOLD, 0x0002_0001, 0]),
        call(0x0030_7c40, &[MANIFOLD, IDS, CONTACT]),
        call(0x0030_7f90, &[OUT, CONTACT]),
        call(0x0030_80a0, &[MANIFOLD]),
    ]);
    for face in 0..3 {
        out.push(call(0x0030_6b90, &[OUT, face]));
        out.push(call(0x0030_6d00, &[OUT, face]));
    }
    for kind in [1u32, 4, 7] {
        let mut c = call(0x0030_59e0, &[OUT, IDS, CONTACT + 0x100 * kind, 0]);
        c.registers[1] = THIS;
        out.push(c);
    }
    out
}

/// Where box B sits, and its turns about `z` then `x`.
const SCENES: &[([f32; 3], (f32, f32))] = &[
    ([0.0, 0.0, 1.9], (0.0, 0.0)),
    ([0.3, 1.9, 1.9], (0.0, 0.0)),
    ([1.9, 1.8, 1.7], (0.0, 0.0)),
    ([2.3, 0.1, 0.0], (0.785_398, 0.0)),
    ([5.0, 0.0, 0.0], (0.0, 0.0)),
    ([-0.3, -1.9, -0.4], (0.0, 0.0)),
    // Edges crossing.
    ([2.2, 0.0, 2.2], (0.785_398, 0.785_398)),
    ([-1.9, -1.9, 0.2], (0.6, 0.9)),
    ([0.1, 2.2, -2.2], (0.785_398, 0.785_398)),
];

/// The branches the scenes alone do not take: words over the scene's, and
/// what the callees return.
fn branches() -> Vec<(Vec<(u32, u32)>, u32)> {
    let flipped = (0..4).map(|i| (POINTS + 0x30 * i + 0x18, (-1.0f32).to_bits()));
    let kinds = |a: u32, b: u32, c: u32| {
        vec![
            (MANIFOLD + 0x20, 0x0010_0000 | a),
            (MANIFOLD + 0x24, 0x0007 | b << 16),
            (MANIFOLD + 0x2c, 0x0006_0000 | c),
        ]
    };
    let ids = |kind: u32| vec![(IDS, 0x0012_0000 | kind)];
    let mut out: Vec<(Vec<(u32, u32)>, u32)> = vec![
        (vec![], 0xffff),
        (vec![], 0xffff_ffff),
        (vec![], 0),
        // A full contact array grows.
        (vec![(ARRAY + 8, 3)], 2),
        (flipped.collect(), 2),
        (vec![(MANIFOLD + 0x54, 0)], 2),
        (vec![(MANIFOLD + 0x54, 1)], 2),
        (vec![(MANIFOLD + 0x54, 8)], 2),
        (vec![(MANIFOLD + 0x50, 4)], 2),
        // A cached normal.
        (vec![(MANIFOLD + 0x58, 0x0100)], 2),
        // Edge tries while growing the manifold.
        (vec![(0x0048_0398, 0x0100)], 2),
        (kinds(7, 7, 7), 2),
        (kinds(4, 1, 4), 2),
        // Refused after the slot and the contact data were taken.
        (vec![(REFUSE, 1)], 2),
    ];
    out.extend([0, 4, 7].map(|kind| (ids(kind), 2)));
    out
}

/// Well-formed pointers: every scene down every branch.
fn cases() -> Vec<Case> {
    let mut out = Vec::new();
    let base = base_cases();
    for scene in 0..SCENES.len() {
        for case in &base {
            let case = Case {
                scene,
                ..case.clone()
            };
            for (words, returns) in branches() {
                out.push(Case {
                    words,
                    returns,
                    ..case.clone()
                });
            }
            out.push(case);
        }
    }
    out.extend(edge_pairs(0));
    out.extend(held_edge_pairs());
    out.extend(tilted_points());
    out
}

/// A held edge-pair contact refreshed into a full contact array, for every
/// scene and pair whose first id is past the face features.
fn held_edge_pairs() -> impl Iterator<Item = Case> {
    let edges = || (0..8).flat_map(|sign| (0..3).map(move |axis| sign << 4 | axis));
    (0..SCENES.len()).flat_map(move |scene| {
        edges().filter(|&a| a > 5).flat_map(move |a| {
            edges().map(move |b| Case {
                words: vec![
                    (MANIFOLD + 0x20, a | b << 16),
                    (MANIFOLD + 0x54, 1),
                    (ARRAY + 8, 3),
                ],
                scene,
                ..call(0x0030_72f0, &[MANIFOLD])
            })
        })
    })
}

/// The single closest point with box B turned and pushed along each of its
/// own face normals, so a face of B is the deepest axis.
fn tilted_points() -> Vec<Case> {
    let mut out = Vec::new();
    for (yaw, pitch) in [(0.785_398, 0.0), (0.785_398, 0.1), (0.6, 0.9), (0.3, 0.2)] {
        for normal in turned(yaw, pitch) {
            for distance in [-2.2f32, -2.05, 2.05, 2.2] {
                let position = [0, 1, 2].map(|i| distance * normal[i]);
                out.push(Case {
                    words: world((position, (yaw, pitch))),
                    ..call(0x0030_7f90, &[OUT, CONTACT])
                });
            }
        }
    }
    out
}

/// Box B's axes after its turns about `z` then `x`.
fn turned(yaw: f32, pitch: f32) -> [[f32; 4]; 3] {
    let ((ys, yc), (ps, pc)) = (yaw.sin_cos(), pitch.sin_cos());
    [
        [yc, ys, 0.0, 0.0],
        [-ys * pc, yc * pc, ps, 0.0],
        [ys * ps, -yc * ps, pc, 0.0],
    ]
}

/// Every pair of edges `0x306f80` may be handed, in every scene, with the data
/// `off` bytes on and its ids moved along.
fn edge_pairs(off: u32) -> impl Iterator<Item = Case> {
    let edges = || (0..8).flat_map(|sign| (0..3).map(move |axis| sign << 4 | axis));
    (0..SCENES.len()).flat_map(move |scene| {
        edges().flat_map(move |a| {
            edges().map(move |b| Case {
                words: vec![(CONTACT + 0x38 + off, a | b << 16)],
                scene,
                ..call(0x0030_6f80, &[OUT, CONTACT + off])
            })
        })
    })
}

/// Each pointer the caller supplies, four bytes off and unmapped.
fn spoiled_cases() -> Vec<Case> {
    let base = base_cases();
    let mut out: Vec<Case> = edge_pairs(4).collect();
    let pointer = |v: u32| DATA.contains(&v);
    let spoil: [fn(u32) -> u32; 2] = [|v| v + 4, |_| 0xf000_0000];
    let mut seeds: Vec<Case> = Vec::new();
    // Every scene as it is, and two of them down the other branches.
    let flipped = (0..3).map(|i| (POINTS + 0x30 * i + 0x18, (-1.0f32).to_bits()));
    let kinds = vec![
        (MANIFOLD + 0x20, 0x0010_0007),
        (MANIFOLD + 0x24, 0x0007_0007),
    ];
    let mut others: Vec<(Vec<(u32, u32)>, u32)> = vec![(flipped.collect(), 2), (kinds, 2)];
    others.extend([4, 7].map(|kind| (vec![(IDS, 0x0012_0000 | kind)], 2)));
    for (scene, (words, returns)) in (0..SCENES.len()).map(|scene| (scene, (vec![], 2))).chain(
        [0, 6]
            .into_iter()
            .flat_map(|scene| others.iter().map(move |v| (scene, v.clone()))),
    ) {
        seeds.extend(base.iter().map(|case| Case {
            words: words.clone(),
            returns,
            scene,
            ..case.clone()
        }));
    }
    for case in seeds {
        for spoil in spoil {
            for i in (0..4).filter(|&i| pointer(case.registers[i])) {
                let mut c = case.clone();
                c.registers[i] = spoil(c.registers[i]);
                out.push(c);
            }
            for i in (0..case.args.len()).filter(|&i| pointer(case.args[i])) {
                let mut c = case.clone();
                c.args[i] = spoil(c.args[i]);
                out.push(c);
            }
            // The scene's own pointers are the same in every scene: three
            // of them reach each body by different branches.
            let words = [0, 3, 6]
                .contains(&case.scene)
                .then(|| world(SCENES[case.scene]));
            for (at, v) in words.into_iter().flatten().filter(|&(_, v)| pointer(v)) {
                let mut c = case.clone();
                c.words.push((at, spoil(v)));
                out.push(c);
            }
        }
    }
    out.extend(site_cases());
    out
}

/// The frame a continuation's arguments are read through.
const FRAME: u32 = SP + 0x100;
/// A chain of pointers for `0x3060df` to follow.
const CHAIN: u32 = 0x61_9000;

/// The `#GP` sites no spoiled pointer reaches first, each entered where
/// retail resumes with only the faulting operand off its alignment.
fn site_cases() -> Vec<Case> {
    // `eax`, `ecx`, `ebx`, `edi`, then `esi`.
    let at = |entry, registers, esi, words: &[(u32, u32)]| Case {
        registers,
        frame: [FRAME, 3, esi],
        words: words.to_vec(),
        ..call(entry, &[])
    };
    let registers = [1, THIS, MASK, THIS];
    let off = [1, THIS, MASK, THIS + 4];
    // The stacked `this` off its alignment, and a manifold holding nothing.
    let unknown = [
        (SP + 0x18, THIS + 4),
        (FRAME + 8, MANIFOLD),
        (MANIFOLD + 0x54, 0),
    ];
    let chain = [
        (CHAIN + 0x10, CHAIN + 0x20),
        (CHAIN + 0x20, CHAIN + 0x30),
        (CHAIN + 0x34, 0),
        (FRAME + 8, MANIFOLD),
        (MANIFOLD + 0x54, 2),
    ];
    let mut out = vec![
        at(0x0030_5a9c, registers, MANIFOLD + 4, &[]),
        at(0x0030_60df, off, CHAIN, &chain),
        at(0x0030_6250, off, MANIFOLD, &[]),
        at(0x0030_6374, off, MANIFOLD, &[]),
        at(0x0030_733d, registers, MANIFOLD + 4, &[]),
        at(0x0030_73d2, registers, MANIFOLD + 4, &[]),
        at(0x0030_7d19, registers, MANIFOLD + 4, &[]),
        at(0x0030_7d19, registers, MANIFOLD, &unknown),
        at(0x0030_7dda, registers, MANIFOLD + 4, &[]),
        at(0x0030_7dda, registers, MANIFOLD, &unknown),
        at(0x0030_7eaa, registers, MANIFOLD + 4, &[]),
    ];
    // The feature kind is relative to the spoiled work pointer. Put it
    // there so the edge case reaches the aligned load at 0x305a4f.
    let work = CONTACT + 4;
    out.push(Case {
        words: vec![(work + 0x38, 7)],
        ..call(0x0030_59e0, &[OUT, IDS, work, 0])
    });
    // Only the rotation the loop stores, `this + 0x70`, is misaligned.
    out.push(Case {
        registers: [1, THIS + 4, 4, 6],
        words: vec![(THIS + 0x18, BODY_A), (THIS + 0x1c, BODY_B)],
        ..call(0x0030_6400, &[])
    });
    out
}

fn world((position, (yaw, pitch)): ([f32; 3], (f32, f32))) -> Vec<(u32, u32)> {
    let mut out: Vec<(u32, u32)> = Vec::new();
    let mut vector = |at: u32, v: [f32; 4]| {
        out.extend(
            v.iter()
                .enumerate()
                .map(|(i, x)| (at + 4 * i as u32, x.to_bits())),
        );
    };
    let identity = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
    ];
    let turned = turned(yaw, pitch);
    for (i, (column, turn)) in identity.into_iter().zip(turned).enumerate() {
        vector(BODY_A + 0x10 * i as u32, column);
        vector(BODY_B + 0x10 * i as u32, turn);
        // The relative rotation, as `0x306400` would leave it.
        vector(THIS + 0x70 + 0x10 * i as u32, turn);
    }
    vector(BODY_A + 0x30, [0.0, 0.0, 0.0, 0.0]);
    vector(BODY_B + 0x30, [position[0], position[1], position[2], 0.0]);
    let [x, y, z] = position;
    vector(THIS + 0xa0, [x, y, z, 0.0]);
    vector(THIS + 0xb0, [x, y, z, 0.0]);
    let [a, b, c] = turned.map(|t| -(t[0] * x + t[1] * y + t[2] * z));
    vector(THIS + 0xc0, [a, b, c, 0.0]);
    vector(THIS + 0x20, [1.0, 1.0, 1.0, 0.0]);
    vector(THIS + 0x30, [1.0, 1.0, 1.0, 0.0]);
    vector(THIS + 0x40, [1.1, 1.1, 1.1, 0.0]);
    vector(THIS + 0x50, [1.1, 1.1, 1.1, 0.0]);
    vector(THIS + 0x60, [0.05, 0.001, 0.0, 0.0]);
    vector(VECTORS, [1.0, 2.0, 3.0, 0.0]);
    vector(VECTORS + 0x10, [2.0, 1.0, 4.0, 0.0]);
    vector(VECTORS + 0x20, [1.5, 1.5, 1.5, 0.0]);
    vector(CONTACT, [0.5, 0.5, 1.0, 0.0]);
    vector(CONTACT + 0x10, [0.0, 0.0, 1.0, 0.0]);
    vector(CONTACT + 0x20, [0.5, 0.5, -1.0, 0.0]);
    vector(MANIFOLD + 0x10, [0.0, 0.0, 1.0, 0.0]);
    for i in 0..4 {
        vector(POINTS + 0x30 * i, [0.0, 0.0, 1.0, 0.0]);
        vector(POINTS + 0x30 * i + 0x10, [0.0, 0.0, 1.0, -0.1]);
    }
    out.extend([
        (THIS, BODY_A),
        (THIS + 4, BODY_B),
        (THIS + 8, BODY_A),
        (THIS + 0xc, MANAGER),
        (THIS + 0x10, HOLDER),
        (THIS + 0x14, BODY_A),
        (THIS + 0x18, BODY_B),
        (HOLDER, ARRAY),
        (ARRAY, POINTS),
        (ARRAY + 4, 3),
        (ARRAY + 8, 0x8000_0020),
        (MANAGER, VTABLE),
        (VTABLE + 4, ADD_VIRTUAL),
        (VTABLE + 8, REMOVE_VIRTUAL),
        // Feature ids: face of A, face of B, an edge pair.
        (IDS, 0x0012_0001),
        (IDS + 4, 0x0000_0011),
        (MANIFOLD + 0x20, 0x0010_0000),
        (MANIFOLD + 0x24, 0x0004_0007),
        (MANIFOLD + 0x28, 0x0022_0011),
        (MANIFOLD + 0x2c, 0x0006_0000),
        (MANIFOLD + 0x50, 1),
        (MANIFOLD + 0x54, 3),
        (CONTACT + 0x30, 0xbdcc_cccd),
        (CONTACT + 0x34, 0xbdcc_cccd),
        (CONTACT + 0x38, 0x0010_0001),
    ]);
    for kind in [1u32, 4, 7] {
        let at = CONTACT + 0x100 * kind;
        out.extend([(at + 0x30, 0xbdcc_cccd), (at + 0x38, kind)]);
    }
    out
}

/// The oracle's RAM, faulting where the guest has no page. Its flat bytes
/// would otherwise answer a null or wild pointer the guest faults on.
struct Walled<'a>(&'a mut FlatMemory);

impl Walled<'_> {
    fn check(addr: u32, len: usize, write: bool) -> Result<(), MemFault> {
        let inside =
            |start: u32, end: u32| addr >= start && u64::from(addr) + len as u64 <= u64::from(end);
        let code = !write && CODE.iter().any(|&(start, len)| inside(start, start + len));
        if code || inside(IMAGE.start, IMAGE.end) || inside(DATA.start, DATA.end) {
            Ok(())
        } else {
            Err(MemFault { addr, write })
        }
    }
}

impl Memory for Walled<'_> {
    fn read(&mut self, addr: u32, buf: &mut [u8]) -> Result<(), MemFault> {
        Self::check(addr, buf.len(), false)?;
        self.0.read(addr, buf)
    }

    fn write(&mut self, addr: u32, data: &[u8]) -> Result<(), MemFault> {
        Self::check(addr, data.len(), true)?;
        self.0.write(addr, data)
    }
}

/// The words a stand-in reads and writes, on either side.
trait Words {
    fn word(&mut self, at: u32) -> u32;
    fn set_word(&mut self, at: u32, value: u32);
}

impl Words for FlatMemory {
    fn word(&mut self, at: u32) -> u32 {
        self.read_u32(at).unwrap_or(0)
    }

    fn set_word(&mut self, at: u32, value: u32) {
        self.load(at, &value.to_le_bytes());
    }
}

impl Words for Guest {
    fn word(&mut self, at: u32) -> u32 {
        self.u32(at).unwrap_or(0)
    }

    fn set_word(&mut self, at: u32, value: u32) {
        let _ = self.set_u32(at, value);
    }
}

/// What a callee sees.
type Seen = (u32, [u32; 8], u32, [u32; 4]);

fn seen(target: u32, c: &CpuAbi, read: impl Fn(u32) -> u32) -> Seen {
    (
        target,
        [c.eax, c.ecx, c.edx, c.ebx, c.esp, c.ebp, c.esi, c.edi],
        c.eflags & c.eflags_defined,
        std::array::from_fn(|i| read(c.esp.wrapping_add(4 * i as u32))),
    )
}

/// The stand-in: spoil the volatile registers, give the two normal rotations
/// somewhere to have written, and take out a removed contact.
fn stub(target: u32, returns: u32, c: &mut CpuAbi, mem: &mut impl Words) {
    if matches!(target, 0x002d_a6e0 | 0x002d_a730) {
        for (i, v) in [0.0f32, 0.0, 1.0, 0.0].into_iter().enumerate() {
            mem.set_word(c.ecx.wrapping_add(4 * i as u32), v.to_bits());
        }
    }
    if target == 0x0030_8180 {
        remove_contact(c, mem);
    }
    c.eax = returns;
    if target == ADD_VIRTUAL && mem.word(REFUSE) != 0 {
        c.eax = 0xffff;
    }
    c.ecx = 0xdddd;
    c.edx = 0xeeee;
    c.eflags = 0x246;
}

/// `0x308180(manifold, index, ..)`: the last six-byte contact moves over
/// `index` and the count drops, which ends the callers' removal loops.
fn remove_contact(c: &CpuAbi, mem: &mut impl Words) {
    let count_at = c.ecx.wrapping_add(0x54);
    let count = mem.word(count_at);
    let index = mem.word(c.esp.wrapping_add(4));
    let last = c.ecx.wrapping_add(0x1a).wrapping_add(count.wrapping_mul(6));
    let at = c.ecx.wrapping_add(0x20).wrapping_add(index.wrapping_mul(6));
    let cached = c.ecx.wrapping_add(0x58);
    let flags = mem.word(cached);
    mem.set_word(cached, flags & !0xff);
    let ids = mem.word(last);
    mem.set_word(at, ids);
    let tail = mem.word(last.wrapping_add(4)) & 0xffff;
    let kept = mem.word(at.wrapping_add(4)) & 0xffff_0000;
    mem.set_word(at.wrapping_add(4), kept | tail);
    mem.set_word(count_at, count.wrapping_sub(1));
}

/// The `#GP` sites a spoiled pointer can reach first. `0x3075d4`,
/// `0x3075e0`, `0x3075e3` and `0x3060fc` follow an access through the same
/// base, so no input faults there.
const GUARDED: &[u32] = &[
    0x0030_5925,
    0x0030_5996,
    0x0030_599f,
    0x0030_59af,
    0x0030_59b6,
    0x0030_5a01,
    0x0030_5a32,
    0x0030_5a43,
    0x0030_5a4f,
    0x0030_5a53,
    0x0030_5aa0,
    0x0030_5aa4,
    0x0030_5bd7,
    0x0030_5c28,
    0x0030_5c49,
    0x0030_5cbe,
    0x0030_5cca,
    0x0030_5cfc,
    0x0030_5d14,
    0x0030_5d78,
    0x0030_5d99,
    0x0030_5e2e,
    0x0030_5e3a,
    0x0030_5e6b,
    0x0030_5e86,
    0x0030_5eca,
    0x0030_5ed6,
    0x0030_5f07,
    0x0030_5f8a,
    0x0030_5f96,
    0x0030_5f99,
    0x0030_5ff7,
    0x0030_60f2,
    0x0030_625c,
    0x0030_6380,
    0x0030_6403,
    0x0030_6450,
    0x0030_6480,
    0x0030_65ac,
    0x0030_6be4,
    0x0030_6be8,
    0x0030_6bfc,
    0x0030_6c03,
    0x0030_6d2a,
    0x0030_6d4a,
    0x0030_6d5a,
    0x0030_6e9a,
    0x0030_6f6f,
    0x0030_6f89,
    0x0030_72af,
    0x0030_7349,
    0x0030_73de,
    0x0030_7587,
    0x0030_772c,
    0x0030_7741,
    0x0030_786f,
    0x0030_788a,
    0x0030_789e,
    0x0030_7d1c,
    0x0030_7d88,
    0x0030_7ddd,
    0x0030_7e49,
    0x0030_7eb2,
    0x0030_806d,
];

/// What a run of cases did: how each ended, the instructions the original
/// executed and where it raised `#GP`.
#[derive(Default)]
struct Ran {
    finished: usize,
    protection: usize,
    other: usize,
    executed: BTreeSet<u32>,
    raised: BTreeSet<u32>,
}

/// Run each case through the ports and the lifted original, and compare.
fn compare(cases: &[Case]) -> Ran {
    let image = crate::lifted_diff::original_image();
    let mut code = image.original();
    let mut pristine = image.ram.clone();
    if pristine.bytes.len() < DATA.end as usize {
        pristine.bytes.resize(DATA.end as usize, 0);
    }
    pristine.bytes[DATA.start as usize..DATA.end as usize].fill(0);
    let bytes = |a: u32, n: usize| image.xbe.bytes_at(a, n).ok();
    let mut ran = Ran::default();
    // The oracle's memory, restored over everything a case can write.
    let mut ram = pristine.clone();
    let written = IMAGE.start as usize..DATA.end as usize;
    for (n, case) in cases.iter().enumerate() {
        let label = format!(
            "case {n} {:#x} scene {} regs {:x?} frame {:x?} args {:x?} words {:x?} returns {:#x}",
            case.entry, case.scene, case.registers, case.frame, case.args, case.words, case.returns
        );
        ram.bytes[written.clone()].copy_from_slice(&pristine.bytes[written.clone()]);
        let args = case
            .args
            .iter()
            .enumerate()
            .map(|(i, &v)| (SP + 4 + 4 * i as u32, v));
        for (a, v) in world(SCENES[case.scene])
            .into_iter()
            .chain([(SP, HARNESS_EXIT)])
            .chain(args)
            .chain(case.words.iter().copied())
        {
            assert!(ram.load(a, &v.to_le_bytes()));
        }
        let mut mem = Guest::new();
        for &(start, len) in CODE {
            mem.map_zeroed(start, len, Permissions::RX).unwrap();
        }
        for range in [IMAGE, DATA] {
            mem.map_zeroed(range.start, range.end - range.start, Permissions::RW)
                .unwrap();
            mem.write_bytes(
                range.start,
                &ram.bytes[range.start as usize..range.end as usize],
                1,
            )
            .unwrap();
        }

        let mut dispatch = Dispatch::default();
        install(&mut dispatch, bytes, entries()).unwrap();
        let calls = Arc::new(Mutex::new(Vec::<Seen>::new()));
        let returns = case.returns;
        for &(target, pop) in EXTERNAL {
            let calls = calls.clone();
            dispatch.register_override(target, "test callee", move |c, ctx, _| {
                let mut m = ctx.memory();
                calls
                    .lock()
                    .unwrap()
                    .push(seen(target, c, |a| m.u32(a).unwrap_or(0)));
                stub(target, returns, c, &mut *m);
                m.ret(c, pop)
            });
        }

        let rt = Runtime::new(mem, dispatch);
        let mut ctx = ExecCtx::new(rt.clone(), 1);
        let [eax, ecx, ebx, edi] = case.registers;
        let [ebp, edx, esi] = case.frame;
        let mut cpu = CpuAbi {
            eip: case.entry,
            esp: SP,
            eax,
            ecx,
            edx,
            ebx,
            ebp,
            esi,
            edi,
            eflags: 0x246,
            eflags_defined: 0x8d5,
            mxcsr: 0x1f80,
            ..CpuAbi::default()
        };
        cpu.x87.control = 0x027f;
        cpu.x87.tag = 0xffff;

        let mut oracle = lifted::cpu::to_interp(&cpu);
        let mut expected_calls = Vec::new();
        let mut steps = 0;
        let ended = loop {
            steps += 1;
            assert!(steps < 200_000, "{label}: the original runs on");
            ran.executed.insert(oracle.eip);
            let mut walled = Walled(&mut ram);
            let flow = match lifted::code::step(&mut code, &mut oracle, &mut walled) {
                Ok(flow) => flow,
                Err(error) => break Err(error),
            };
            let target = match flow {
                Flow::Return {
                    target: HARNESS_EXIT,
                } => break Ok(()),
                Flow::Call { target, .. } => target,
                _ => continue,
            };
            // A call inside the module runs on in the interpreter.
            let Some(&(_, pop)) = EXTERNAL.iter().find(|x| x.0 == target) else {
                continue;
            };
            let mut c = lifted::cpu::from_interp(&oracle);
            let word = |ram: &[u8], a: u32| {
                ram.get(a as usize..a as usize + 4)
                    .map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap()))
            };
            expected_calls.push(seen(target, &c, |a| word(&ram.bytes, a)));
            let back = word(&ram.bytes, c.esp);
            stub(target, returns, &mut c, &mut ram);
            c.eip = back;
            c.esp = c.esp.wrapping_add(4 + pop);
            oracle = lifted::cpu::to_interp(&c);
        };

        let transfer = if PORTS.iter().any(|p| p.entry == case.entry) {
            TransferAbi::jump(case.entry)
        } else {
            TransferAbi::resume(case.entry)
        };
        let result = Runner {
            max_transfers: 100_000,
        }
        .run_from(&mut cpu, &mut ctx, transfer);
        let event = ctx.event(result.event_id);
        match ended {
            Ok(()) => {
                assert!(
                    matches!(event, Some(Event::HarnessExit)),
                    "{label}: {event:?}"
                );
                ran.finished += 1;
            }
            Err(StepError::Exit(Exit::Fault {
                pc,
                fault: ir::Fault::GeneralProtection,
                ..
            })) => {
                assert!(
                    matches!(event, Some(Event::GuestException {
                        pc: at,
                        exception: GuestException::GeneralProtection,
                        ..
                    }) if *at == pc),
                    "{label}: #GP at {pc:#x}, got {event:?}"
                );
                assert_eq!(cpu.eip, pc, "{label}");
                ran.raised.insert(pc);
                ran.protection += 1;
            }
            Err(StepError::Exit(Exit::Memory { fault, .. })) => {
                assert!(
                    matches!(&event, Some(Event::MemoryFault { fault: at, .. })
                        if at.addr == fault.addr),
                    "{label}: fault at {:#x}, got {event:?}",
                    fault.addr
                );
                ran.other += 1;
            }
            Err(error) => {
                assert!(
                    !matches!(
                        event,
                        Some(Event::HarnessExit | Event::GuestException { .. })
                    ),
                    "{label}: {error}, got {event:?}"
                );
                ran.other += 1;
            }
        }
        // Faulted or not, the state and every write up to there match.
        assert_eq!(*calls.lock().unwrap(), expected_calls, "{label}");
        let mut expected = lifted::cpu::from_interp(&oracle);
        expected.eip = cpu.eip;
        assert_eq!(cpu, expected, "{label}");
        let mut after = vec![0; (DATA.end - DATA.start) as usize];
        rt.memory().read_bytes(DATA.start, &mut after, 1).unwrap();
        let original = &ram.bytes[DATA.start as usize..DATA.end as usize];
        if let Some(i) = (0..after.len()).find(|&i| after[i] != original[i]) {
            panic!("{label}: memory differs at {:#x}", DATA.start + i as u32);
        }
    }

    eprintln!(
        "{} comparisons: {} returned, {} #GP, {} other faults",
        cases.len(),
        ran.finished,
        ran.protection,
        ran.other
    );
    assert_eq!(ran.finished + ran.protection + ran.other, cases.len());
    ran
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn each_box_contact_method_matches_the_original() {
    let ran = compare(&cases());
    assert!(ran.finished > 0);
    let missed: Vec<_> = PORTS
        .iter()
        .flat_map(|p| std::iter::once(&p.entry).chain(p.resumes))
        .filter(|pc| !ran.executed.contains(pc))
        .map(|pc| format!("{pc:#x}"))
        .collect();
    assert!(missed.is_empty(), "entries and resumes not run: {missed:?}");
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn each_box_contact_method_faults_as_the_original_on_a_spoiled_pointer() {
    let ran = compare(&spoiled_cases());
    assert!(ran.protection > 0 && ran.other > 0);
    let missed: Vec<_> = GUARDED
        .iter()
        .filter(|pc| !ran.raised.contains(pc))
        .map(|pc| format!("{pc:#x}"))
        .collect();
    assert!(missed.is_empty(), "#GP sites not raised: {missed:?}");
}
