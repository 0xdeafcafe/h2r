use super::*;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::collections::{BTreeSet, VecDeque};
use std::ops::Range;
use std::sync::{Arc, Mutex};

/// Data the cases build, above the image.
const SCRATCH: Range<u32> = 0x60_0000..0x64_0000;
const S: u32 = SCRATCH.start;
const SP: u32 = 0x63_f000;
/// Where virtual calls go.
const VIRTUAL: u32 = 0x70_0000;
const CODE: Range<u32> = 0x1_0000..0x38_0000;
const CONSTANTS: Range<u32> = CODE.end..0x46_1000;
const GLOBALS: Range<u32> = CONSTANTS.end..0x58_6000;
const DATA: Range<usize> = 0x46_1180..0x58_6000;

#[test]
fn cyclic_parent_walk_returns_control_to_dispatch() {
    let mut mem = Guest::new();
    mem.map_zeroed(S, 0x1000, Permissions::RW).unwrap();
    mem.set_u32(S + 12, S).unwrap();
    let mut cpu = CpuAbi {
        ecx: S,
        esp: SP,
        ..CpuAbi::default()
    };
    assert_eq!(
        root_collidable(0x183da0, &mut cpu, &mut mem).unwrap(),
        TransferAbi::jump(0x183da0)
    );
    assert_eq!((cpu.eax, cpu.ecx, cpu.esp), (S, S, SP));
}

#[test]
fn comparison_ignores_daz_and_distinguishes_quiet_nan() {
    // The guest's Pentium III has no DAZ: a set bit 6 leaves a denormal
    // greater than zero and raises the sticky denormal flag.
    let mut cpu = CpuAbi {
        mxcsr: 0x1fc0,
        ..CpuAbi::default()
    };
    cpu.xmm[0] = 1u128.to_le_bytes();
    assert!(above(&mut cpu, 0x181ebb, 0, 1).unwrap());
    assert_eq!((cpu.eflags & 0x45, cpu.mxcsr), (0, 0x1fc2));
    // With DM clear the same operands trap before EFLAGS change.
    cpu.mxcsr = 0x1ec0;
    cpu.eflags = 2;
    assert!(matches!(
        above(&mut cpu, 0x181ebb, 0, 1),
        Err(Trap::Exception(0x181ebb, GuestException::SimdException))
    ));
    assert_eq!((cpu.eflags, cpu.mxcsr), (2, 0x1ec2));
    // Signed zeros compare equal.
    cpu.mxcsr = 0x1f80;
    compare(&mut cpu, 0x181ebb, SseOp::Comiss, 1, 0x8000_0000).unwrap();
    assert_eq!(cpu.eflags & 0x45, 0x40);
    cpu.mxcsr = 0x1f00;
    let nan = 0x7fc0_0000;
    compare(&mut cpu, 0x183df6, SseOp::Ucomiss, 0, nan).unwrap();
    assert_eq!(cpu.eflags & 0x45, 0x45);
    cpu.eflags = 2;
    assert!(matches!(
        compare(&mut cpu, 0x181ebb, SseOp::Comiss, 0, nan),
        Err(Trap::Exception(0x181ebb, GuestException::SimdException))
    ));
    assert_eq!(cpu.eflags, 2);
}

#[test]
fn unaligned_vertex_load_faults_before_memory_access() {
    let mem = Guest::new();
    assert!(matches!(
        load_ps(&mem, 0x1ee3fa, S + 1),
        Err(Trap::Exception(0x1ee3fa, GuestException::GeneralProtection))
    ));
}

#[test]
fn the_sites_are_ordered_apart_and_keep_their_callees() {
    assert_eq!(SITES.len(), 32);
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
    let entries: BTreeSet<_> = entries().collect();
    assert!(targets().all(|t| !entries.contains(&t)));
    let resumes: Vec<_> = SITES.iter().flat_map(|s| s.resumes).collect();
    assert_eq!(resumes.len(), resumes.iter().collect::<BTreeSet<_>>().len());
    for s in SITES {
        assert!(
            s.resumes
                .iter()
                .all(|&r| r > s.entry && r < s.entry + s.len as u32)
        );
    }
    let covered: BTreeSet<_> = cases().iter().map(|c| c.entry).collect();
    assert_eq!(covered, entries);
}

/// What one stubbed callee does before it returns.
#[derive(Clone, Default)]
struct Stub {
    eax: Option<u32>,
    pop: u32,
    words: Vec<(u32, u32)>,
    /// Writes relative to ESI and EBX, for callees that fill a buffer.
    at_esi: Vec<(u32, u32)>,
    at_ebx: Vec<(u32, u32)>,
    /// A half word written through EAX, as the material lookup does.
    through_eax: Option<u16>,
}

fn answer(eax: u32) -> Stub {
    Stub {
        eax: Some(eax),
        ..Stub::default()
    }
}

fn pops(eax: u32, pop: u32) -> Stub {
    Stub { pop, ..answer(eax) }
}

impl Stub {
    fn writes(&self, cpu: &CpuAbi) -> impl Iterator<Item = (u32, u32)> {
        let (esi, ebx) = (cpu.esi, cpu.ebx);
        self.words
            .iter()
            .copied()
            .chain(self.at_esi.iter().map(move |&(a, v)| (esi + a, v)))
            .chain(self.at_ebx.iter().map(move |&(a, v)| (ebx + a, v)))
    }

    fn registers(&self, cpu: &mut CpuAbi) {
        if let Some(eax) = self.eax {
            cpu.eax = eax;
        }
        cpu.ecx = 0xcccc_cccc;
        cpu.edx = 0xdddd_dddd;
        cpu.eflags = 0x246;
    }
}

#[derive(Clone)]
struct Case {
    entry: u32,
    cpu: CpuAbi,
    memory: Vec<(u32, Vec<u8>)>,
    stubs: Vec<Stub>,
}

impl Case {
    fn new(entry: u32) -> Self {
        let cpu = CpuAbi {
            eip: entry,
            esp: SP,
            eax: 0x1111_1111,
            ecx: 0x2222_2222,
            edx: 0x3333_3333,
            ebx: 0x4444_4444,
            ebp: 0x5555_5555,
            esi: 0x6666_6666,
            edi: 0x7777_7777,
            eflags: 0x8d7,
            xmm: std::array::from_fn(|i| [0x10 + i as u8; 16]),
            ..CpuAbi::default()
        };
        let mut case = Self {
            entry,
            cpu,
            memory: Vec::new(),
            stubs: Vec::new(),
        };
        case = case.words(SP, &[HARNESS_EXIT]);
        world(case)
    }

    fn regs(mut self, f: impl FnOnce(&mut CpuAbi)) -> Self {
        f(&mut self.cpu);
        self
    }

    fn bytes(mut self, at: u32, bytes: &[u8]) -> Self {
        self.memory.push((at, bytes.to_vec()));
        self
    }

    fn words(self, at: u32, words: &[u32]) -> Self {
        let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        self.bytes(at, &bytes)
    }

    fn half(self, at: u32, value: u16) -> Self {
        self.bytes(at, &value.to_le_bytes())
    }

    fn floats(self, at: u32, values: &[f32]) -> Self {
        let words: Vec<u32> = values.iter().map(|v| v.to_bits()).collect();
        self.words(at, &words)
    }

    fn args(self, args: &[u32]) -> Self {
        self.words(SP + 4, args)
    }

    fn stubs(mut self, stubs: impl IntoIterator<Item = Stub>) -> Self {
        self.stubs.extend(stubs);
        self
    }
}

/// The globals every case shares.
fn world(case: Case) -> Case {
    case.words(0x4e_0300, &[S + 0x100])
        .words(S + 0x124, &[12])
        .words(S + 0x138, &[3])
        .words(S + 0x144, &[S + 0x1000, S + 0x180])
        .words(S + 0x180, &[0b101])
        // Headers: flags, type and object.
        .words(S + 0x1000, &[0x0000_0001, 0, S + 0x1100])
        .words(S + 0x100c, &[0x0c00_0001, 0, S + 0x1400])
        .words(S + 0x1018, &[0x0500_0001, 0, S + 0x1100])
        .words(S + 0x1100, &[0])
        .words(S + 0x1400, &[0])
        .words(0x4e_3b44, &[S + 0x2000])
        .words(S + 0x2008, &[S + 0x2100])
        .words(S + 0x2018, &[S + 0x2300])
        .words(S + 0x2028, &[S + 0x2500])
        .words(S + 0x2138, &[1])
        .words(S + 0x2324, &[2])
        .words(0x4e_0340, &[S + 0x3000])
        .words(0x4e_0348, &[S + 0x3400])
        .words(0x4e_034c, &[S + 0x4600])
        .words(0x4e_0350, &[S + 0x4a00])
        .words(0x46_8648, &[S + 0x4c00])
        .half(S + 0x4c0a, 0x20)
        .words(0x51_e9b8, &[S + 0x4d00])
        .words(S + 0x4d44, &[S + 0x4e00])
        .words(0x51_e9cc, &[S + 0x8000])
        .words(0x46_87e0, &[S + 0x5000])
        .floats(S + 0x5000, &[1e9, -1e9, 1e9, -1e9, 1e9, -1e9])
        .half(0x54_e898, 0xffff)
}

fn cases() -> Vec<Case> {
    let mut all = Vec::new();
    let c = Case::new;
    let a = |r: u32| S + 0x6000 + r;

    // Physics regions and their permutations.
    let regions = |object: u32, filter: u32| {
        c(0x181a80)
            .args(&[object, filter])
            .regs(|r| r.esi = S + 0x1_0000)
            .words(S + 0x2324, &[2])
            .words(S + 0x25c8, &[2])
            .words(S + 0x2538, &[2, S + 0x6400])
            .words(S + 0x253c, &[S + 0x6400])
            .words(S + 0x6400, &[0x0002_0000])
            .words(S + 0x6490, &[0x0001_ffff])
    };
    all.push(regions(0, 1));
    all.push(regions(0, 0).stubs([
        Stub {
            pop: 12,
            at_ebx: vec![(0, 0), (4, 0)],
            ..answer(0)
        },
        Stub {
            pop: 12,
            at_ebx: vec![(0, u32::MAX)],
            ..answer(0)
        },
    ]));
    for absent in [S + 0x2138, S + 0x2324] {
        all.push(
            c(0x181a80)
                .args(&[0, 0])
                .regs(|r| r.esi = S + 0x1_0000)
                .words(absent, &[u32::MAX]),
        );
    }
    for (wanted, permutation) in [(7, 1u8), (3, 1), (3, 0xff), (0, 0), (9, 1)] {
        all.push(
            c(0x181cf0)
                .regs(|r| {
                    r.eax = 1;
                    r.ecx = 0;
                    r.ebx = a(0);
                })
                .args(&[wanted, 1, a(4)])
                .words(S + 0x2370, &[2, S + 0x6200])
                .bytes(S + 0x6205, &[7])
                .bytes(S + 0x6215, &[3])
                .words(S + 0x620c, &[S + 0x6300])
                .words(S + 0x621c, &[S + 0x6300])
                .bytes(S + 0x6306, &[1])
                .bytes(S + 0x630e, &[1])
                .half(S + 0x1218, 20)
                .half(S + 0x121a, 0x200)
                .bytes(S + 0x1300, &[0, permutation, 0xff]),
        );
    }
    all.push(
        c(0x181cf0)
            .regs(|r| {
                r.eax = 1;
                r.ecx = 0;
                r.ebx = a(0);
            })
            .args(&[3, 1, a(4)]),
    );

    for (x, y) in [
        (2.0f32, 1.0f32),
        (0.0, 1.0),
        (1.0, 1.0),
        (1.0, 4.0),
        (1e9, 1.0),
    ] {
        all.push(c(0x181e90).regs(|r| {
            r.xmm[0] = u128::from(x.to_bits()).to_le_bytes();
            r.xmm[1] = u128::from(y.to_bits()).to_le_bytes();
        }));
    }
    for (x, y) in [
        (10.0f32, 1.0f32),
        (1.0, 10.0),
        (1.0, 1.0),
        (0.0, 1.0),
        (1.0, 0.0),
        (1e9, 1.0),
        (1.0, 1e9),
    ] {
        all.push(
            c(0x181ee0)
                .regs(|r| {
                    r.eax = a(0);
                    r.edx = a(0x200);
                    r.ecx = a(0x204);
                })
                .args(&[a(0x100)])
                .words(a(0x3c), &[a(0x80)])
                .words(a(0x13c), &[a(0x180)])
                .floats(a(0xac), &[x])
                .floats(a(0x1ac), &[y]),
        );
    }
    all.push(
        c(0x181f80)
            .regs(|r| {
                r.ecx = a(0);
                r.eax = a(0x100);
            })
            .floats(
                a(0),
                &[0., 1., 2., 3., 4., 5., 6., 7., 8., 9., 10., 11., 12.],
            ),
    );
    for kind in [1, 2, 4, 9, 24, 40] {
        all.push(
            c(0x182180)
                .regs(|r| r.ecx = a(0))
                .words(a(0), &[a(0x100)])
                .words(a(0x114), &[VIRTUAL])
                .stubs([answer(kind)]),
        );
    }

    // The closest hit filter.
    let hit = |fraction: f32, key: u32, direction: f32| {
        c(0x1829b0)
            .regs(|r| r.ecx = a(0))
            .args(&[a(0x100), a(0x200)])
            .words(a(4), &[0, a(0x300), key])
            .floats(a(0x30c), &[direction, direction, direction, 0.5])
            .floats(a(0x200), &[1.0, 1.0, 1.0])
            .floats(a(0x214), &[fraction])
            .words(a(0x10c), &[0])
    };
    all.push(hit(2.0, u32::MAX, -1.0));
    all.push(hit(0.75, u32::MAX, -1.0));
    all.push(hit(0.25, u32::MAX, -1.0));
    all.push(hit(0.25, u32::MAX, 1.0));
    for (kind, group) in [(1, 7), (1, 8), (2, 7)] {
        let case = hit(0.25, 7, -1.0)
            .words(a(0x418), &[kind])
            .words(a(0x420), &[a(0x500)]);
        let mut stubs = vec![answer(a(0x400))];
        if kind == 1 {
            stubs.push(answer(group));
        }
        all.push(case.stubs(stubs));
    }

    shape_material_cases(&mut all);

    all.push(c(0x183da0).regs(|r| r.ecx = a(0)));
    all.push(
        c(0x183da0)
            .regs(|r| r.ecx = a(0))
            .words(a(0xc), &[a(0x100)])
            .words(a(0x10c), &[a(0x200)]),
    );
    for value in [0.0f32, 4.0, -0.0, f32::NAN] {
        all.push(
            c(0x183dc0)
                .regs(|r| r.ecx = a(0))
                .words(a(0x3c), &[a(0x100)])
                .floats(a(0x12c), &[value]),
        );
        all.push(c(0x183df0).regs(|r| r.ecx = a(0)).floats(a(0x2c), &[value]));
    }
    for value in [0u8, 0x80] {
        all.push(c(0x183e20).regs(|r| r.ecx = a(0)).bytes(a(0), &[value]));
        all.push(c(0x183e30).regs(|r| r.ecx = a(0)).args(&[u32::from(value)]));
    }

    all.push(c(0x1edbc0).words(0x51_e9cc, &[0x1234]));
    all.push(
        c(0x1edbc0)
            .words(0x51_e9cc, &[0])
            .words(0x4e_6080, &[S + 0x8000, 0x100])
            .stubs([pops(1, 4)]),
    );
    assign_slot_cases(&mut all);

    for count in [0, 2] {
        let case = c(0x1eded0)
            .regs(|r| r.ecx = a(0))
            .args(&[a(0x100), a(0x200), a(0x300)])
            .words(a(0x14), &[count]);
        let mut stubs: Vec<_> = (0..count).map(|_| pops(0, 8)).collect();
        stubs.push(answer(0));
        all.push(case.stubs(stubs));
    }
    for count in [0, 3] {
        all.push(
            c(0x1ee350)
                .regs(|r| r.ecx = a(0))
                .args(&[a(0x200), a(0x300)])
                .words(a(0x14), &[count])
                .floats(a(0x20), &[1., 0., 0., 1., 0., 3., 0., 1., 0., 0., 2., 1.])
                .floats(a(0x200), &[1., 1., 1., 0.]),
        );
        all.push(
            c(0x1ee3d0)
                .regs(|r| r.ecx = a(0))
                .args(&[a(0x200), count, a(0x300)])
                .bytes(a(0x200), &[2, 0, 0, 0, 1, 0])
                .floats(
                    a(0x20),
                    &[1., 2., 3., 4., 5., 6., 7., 8., 9., 10., 11., 12.],
                ),
        );
    }
    for (tag, index) in [(1, 0), (u32::MAX, 2), (u32::MAX, 0xffff)] {
        all.push(
            c(0x1ee410)
                .regs(|r| {
                    r.edx = a(0);
                    r.eax = a(0x100);
                })
                .words(a(0x18), &[u32::from(index as u16), tag])
                .words(S + 0x235c, &[a(0x200)])
                .half(a(0x210), 9)
                .words(S + 0x3410, &[a(0x300)])
                .half(a(0x330), 11),
        );
    }
    for (count, flag) in [(0, 0u8), (3, 0), (3, 0x10)] {
        all.push(
            c(0x1ee470)
                .regs(|r| r.ecx = a(0))
                .words(a(0xc), &[a(0x100)])
                .words(a(0x128), &[count, a(0x200)])
                .bytes(a(0x214), &[flag]),
        );
    }
    let virtual_count = |entry: u32| {
        c(entry)
            .regs(|r| r.ecx = a(0))
            .words(a(0), &[a(0x100)])
            .words(a(0x128), &[VIRTUAL])
    };
    for count in [0, 3] {
        all.push(virtual_count(0x1ee490).stubs([answer(count)]));
    }
    all.push(virtual_count(0x1ee4a0).args(&[u32::MAX]));
    for previous in [0, 2] {
        all.push(virtual_count(0x1ee4a0).args(&[previous]).stubs([answer(3)]));
    }
    all.push(c(0x1ee4d0).regs(|r| r.ecx = a(0)).args(&[1, 0]));
    all.push(
        c(0x1ee4d0)
            .regs(|r| r.ecx = a(0))
            .args(&[1, 2])
            .stubs([pops(1, 20)]),
    );
    all.push(c(0x1ee500).regs(|r| r.ecx = 0).args(&[1]));
    all.push(
        c(0x1ee500)
            .regs(|r| {
                r.ecx = 1;
                r.eax = a(0);
            })
            .args(&[1])
            .stubs([pops(1, 20)]),
    );
    all.push(c(0x1ee800).args(&[1, 2]).stubs([pops(1, 16)]));

    for count in [0, 3, 4, 9] {
        let vertices: Vec<f32> = (0..count * 4)
            .map(|i| ((i * 37 % 19) as f32) - 8.0)
            .collect();
        all.push(
            c(0x1eed40)
                .regs(|r| r.eax = a(0))
                .words(S + 0x3038, &[count, a(0x100)])
                .floats(a(0x100), &vertices),
        );
    }

    key_alive_cases(&mut all);
    key_walk_cases(&mut all);
    all.push(c(0x1efac0).args(&[1]));
    all.sort_by_key(|c| c.entry);
    all
}

fn shape_material_cases(all: &mut Vec<Case>) {
    let a = |r: u32| S + 0x6000 + r;
    // A shape at a(0) with a vtable, wrapping the shape at a(0x80).
    let shape = |entity: u32| {
        Case::new(0x182b90)
            .regs(|r| {
                r.ecx = a(0);
                r.eax = entity;
                r.ebx = a(0x300);
            })
            .args(&[a(0x304), a(0x308)])
            .words(a(0), &[a(0x100)])
            .words(a(0x30), &[a(0x80)])
            .words(a(0x80), &[a(0x100)])
            .words(a(0x114), &[VIRTUAL])
    };
    for index in [1u16, 0xffff, 0x8001, 5] {
        let material = Stub {
            through_eax: Some(index),
            ..Stub::default()
        };
        // Both lookups return their output pointer in EAX.
        all.push(
            shape(0)
                .words(S + 0x4750, &[2, a(0x400)])
                .floats(a(0x400 + 0xb4 + 0x1c), &[0.5, 0.25])
                .stubs([answer(23), answer(24), material.clone(), material]),
        );
    }
    for value in [0, 5, 20, a(0x200)] {
        all.push(
            shape(0)
                .words(a(8), &[value])
                .half(a(0x206), 3)
                .floats(a(0x20c), &[0.5, 0.25])
                .stubs([answer(4), answer(4)]),
        );
    }
    for (kind, component, flags) in [
        (0u8, 0u32, 0u8),
        (0, 0, 4),
        (12, 0, 4),
        (5, 0, 0),
        (0, u32::MAX, 0),
    ] {
        let case = shape(a(0x500))
            .words(a(0x54c), &[0.5f32.to_bits(), 0.25f32.to_bits()])
            .words(S + 0x4e08, &[0])
            .bytes(S + 0x1003, &[kind])
            .bytes(S + 0x120a, &[flags])
            .half(S + 0x2100 + 0xf0, 1)
            .half(S + 0x2100 + 0xf2, 2)
            .half(S + 0x2100 + 0x280, 3)
            .half(S + 0x2100 + 0x282, 4);
        all.push(case.stubs([answer(4), answer(4), answer(component)]));
    }
}

fn assign_slot_cases(all: &mut Vec<Case>) {
    let a = |r: u32| S + 0x6000 + r;
    for (found, direction) in [(true, 0u32), (false, 0), (true, 0x400)] {
        let slots = if direction == 0 {
            S + 0x8000
        } else {
            S + 0xc000
        };
        let case = Case::new(0x1edc10)
            .regs(|r| r.eflags |= direction)
            .words(0x51_e9cc, &[slots])
            .words(S + 0x180, &[0b101])
            // Object 0 passes every filter, object 2 has the wrong type.
            .bytes(S + 0x1002, &[0, 0])
            .half(S + 0x1004, 0)
            .bytes(S + 0x1003, &[6])
            .bytes(S + 0x101b, &[2])
            .half(S + 0x111a, 1)
            .words(S + 0x4a54, &[a(0)])
            .half(a(0x5c + 0x58), 4)
            .stubs([pops(u32::from(found), 4)]);
        all.push(case);
    }
}

fn key_alive_cases(all: &mut Vec<Case>) {
    let a = |r: u32| S + 0x6000 + r;
    let alive = |key: u32| Case::new(0x1ef3e0).regs(|r| r.edx = key);
    // Surfaces (kind 1), a plain yes (2), object slots (3, 4) and instances (5).
    for flag in [0u8, 8] {
        for bit in [0u32, 1] {
            all.push(
                alive(0x2000_0001)
                    .words(S + 0x302c, &[a(0)])
                    .bytes(a(0xc), &[flag, 3])
                    .half(0x46_86c4, 0)
                    .words(0x4e_d280, &[a(0x100)])
                    .words(a(0x101), &[bit << 3]),
            );
        }
    }
    all.push(alive(0x4000_0001));
    for slot in [u32::MAX, 0, 1] {
        for region in [0u32, 1] {
            all.push(
                alive(0x6000_0001 | (region << 16) | (0x20 << 16))
                    .words(S + 0x8004, &[slot])
                    .half(S + 0x121a, 0x200)
                    .bytes(S + 0x1301, &[1])
                    .bytes(S + 0x100e, &[0x10]),
            );
        }
    }
    for (flag, live) in [(0u8, 0u32), (8, 0), (8, 1)] {
        let mut case = alive(0xa002_0001)
            .words(S + 0x353c, &[a(0x200)])
            .words(S + 0x3544, &[a(0x400)])
            .half(a(0x400 + 0x58 + 0x34), 1)
            .words(a(0x200 + 0xc8 + 0x9c), &[a(0x600)])
            .bytes(a(0x614), &[flag, 2]);
        if flag != 0 {
            case = case.stubs([answer(live)]);
        }
        all.push(case);
    }
}

fn key_walk_cases(all: &mut Vec<Case>) {
    let a = |r: u32| S + 0x6000 + r;
    // The object walk: two regions, the second with a shape of two children.
    let iterator = |found: bool| Stub {
        at_esi: if found {
            vec![(0x44, a(0)), (0x48, a(0x100))]
        } else {
            vec![]
        },
        ..answer(u32::from(found))
    };
    let instance = |previous: u32| {
        Case::new(0x1ef500)
            .regs(|r| {
                r.eax = previous;
                r.ecx = 0;
            })
            .words(a(0x70), &[2, a(0x200)])
            .bytes(a(0x204), &[0, 0])
            .words(a(0x208), &[2, a(0x300)])
            .words(a(0x218), &[2, a(0x300)])
            .bytes(a(0x214), &[0xff, 0])
            .bytes(a(0x305), &[0xff, 0])
            .bytes(a(0x30d), &[0, 1])
            .words(a(0x13c), &[a(0x400)])
            .words(a(0x1c4), &[a(0x500)])
            .words(a(0x508), &[a(0x600)])
            .words(a(0x514), &[a(0x600)])
            .words(a(0x604), &[1, a(0x700)])
            .words(a(0x610), &[1, a(0x700)])
            .half(a(0x400 + 0x1e), 2)
    };
    for previous in [u32::MAX, 0, 0x20] {
        all.push(instance(previous).stubs([iterator(true), iterator(true)]));
        all.push(
            instance(previous)
                .words(S + 0x2370, &[2, a(0x200)])
                .stubs([iterator(false)]),
        );
    }

    // The level walk.
    for (key, surfaces, last) in [
        (0x2000_0000u32, 3, 0u8),
        (0x2000_0002, 3, 0x10),
        (0x4000_0000, 3, 0),
        (0x6000_0000, 0, 0),
    ] {
        let level = |instances: u32, big: u32| {
            Case::new(0x1ef6d0)
                .args(&[key])
                .words(S + 0x3028, &[surfaces, a(0)])
                .bytes(a(0x14), &[last])
                .words(S + 0x353c, &[a(0x200)])
                .words(S + 0x3540, &[instances, a(0x400)])
                .half(a(0x400 + 0x8c), 0)
                .words(a(0x200 + 0x98), &[big])
                .words(S + 0x8000, &[0x10])
        };
        let tail = || {
            [
                answer(1),
                answer(7),
                answer(2),
                Stub {
                    pop: 0,
                    ..answer(1)
                },
            ]
        };
        all.push(level(3, 1).stubs(tail()));
        all.push(level(3, 0).stubs(tail()));
        all.push(level(0, 0).stubs(tail()));
    }
    // The slot walk: a live slot key, a finished one and no further object.
    for (first, second) in [(5, 0), (u32::MAX, 0), (u32::MAX, u32::MAX)] {
        let mut stubs = vec![answer(first)];
        if first == u32::MAX {
            stubs.push(answer(second));
            if second != u32::MAX {
                stubs.push(answer(4));
            }
        }
        if first != u32::MAX || second != u32::MAX {
            stubs.push(answer(u32::from(second == 0)));
        }
        all.push(
            Case::new(0x1ef6d0)
                .args(&[0x6000_0000])
                .words(S + 0x8000, &[0x10])
                .stubs(stubs),
        );
    }

    // The next object.
    let next = |slot: u32, kind: u16| {
        Case::new(0x1ef810)
            .regs(|r| r.eax = slot)
            .words(S + 0x4a20, &[3])
            .words(S + 0x8000, &[u32::MAX, 0, u32::MAX])
            .half(S + 0x1004, kind)
    };
    all.push(next(u32::MAX, 0).stubs([answer(1), answer(1)]));
    all.push(next(u32::MAX, 0xffff).stubs([answer(1)]));
    all.push(next(u32::MAX, 0).stubs([answer(0), answer(0)]));
    all.push(next(0, 0).stubs([answer(1), answer(1)]));
    all.push(next(0, 0).stubs([answer(0), answer(0)]));
    all.push(next(2, 0));
    all.push(
        next(0, 0)
            .words(S + 0x8000, &[0, 0, 0])
            .stubs([answer(1), answer(1)]),
    );

    // The keys of one object.
    let keys = || Case::new(0x1ef8d0).regs(|r| r.esi = 0);
    all.push(keys().stubs([answer(0)]));
    all.push(keys().words(S + 0x2370, &[0]).stubs([answer(1)]));
    all.push(
        keys()
            .words(S + 0x2370, &[1])
            .stubs([answer(1), answer(u32::MAX)]),
    );
    all.push(keys().words(S + 0x2370, &[1]).stubs([
        answer(1),
        answer(1),
        answer(2),
        answer(u32::MAX),
    ]));
}

struct Call {
    target: u32,
    cpu: CpuAbi,
    scratch: Vec<u8>,
    stub: Stub,
}

fn scratch(bytes: &[u8]) -> Vec<u8> {
    bytes[SCRATCH.start as usize..SCRATCH.end as usize].to_vec()
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn each_havok_shape_method_matches_the_original_at_every_call_and_return() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let vtable = image.xbe.bytes_at(0x4560f8, 15 * 4).unwrap();
    for word in vtable.chunks_exact(4) {
        let target = u32::from_le_bytes(word.try_into().unwrap());
        assert!(
            site_at(target).is_some() || targets().any(|t| t == target),
            "{target:#x}"
        );
    }
    let mut reached = BTreeSet::new();
    for (number, case) in cases().into_iter().enumerate() {
        let site = site_at(case.entry).unwrap();
        let what = format!("case {number} at {:#x}", case.entry);
        let mut ram = image.fixture_ram(SCRATCH);
        for (at, bytes) in &case.memory {
            assert!(ram.load(*at, bytes), "{what}: {at:#x}");
        }
        let mut mem = Guest::new();
        // The compound and key queries index tables embedded in .text.
        mem.map_zeroed(CODE.start, CODE.end - CODE.start, Permissions::RW)
            .unwrap();
        mem.write_bytes(
            CODE.start,
            &ram.bytes[CODE.start as usize..CODE.end as usize],
            1,
        )
        .unwrap();
        mem.protect(CODE.start, Permissions::RX).unwrap();
        mem.map_zeroed(VIRTUAL, 0x1000, Permissions::RX).unwrap();
        // A missing material and a small shape value read the first page.
        for range in [0..0x1000, CONSTANTS, GLOBALS, SCRATCH] {
            mem.map_zeroed(range.start, range.end - range.start, Permissions::RW)
                .unwrap();
            let bytes = &ram.bytes[range.start as usize..range.end as usize];
            mem.write_bytes(range.start, bytes, 1).unwrap();
        }
        mem.protect(CONSTANTS.start, Permissions::READ).unwrap();
        mem.protect(0, Permissions::READ).unwrap();

        // The original, with each callee answered by its stub.
        let mut stubs: VecDeque<_> = case.stubs.iter().cloned().collect();
        let mut calls = VecDeque::new();
        let mut oracle = lifted::cpu::to_interp(&case.cpu);
        loop {
            let step = lifted::code::segment(&mut code, &mut oracle, &mut ram, 200_000)
                .unwrap_or_else(|e| panic!("{what}: {e}"));
            if step == TransferAbi::ret(HARNESS_EXIT) {
                break;
            }
            let (target, resume) = (step.target_pc, step.resume_pc);
            assert_eq!(step, TransferAbi::call(target, resume), "{what}");
            assert!(site.resumes.contains(&resume), "{what}: {resume:#x}");
            reached.insert(resume);
            let stub = stubs
                .pop_front()
                .unwrap_or_else(|| panic!("{what}: no stub for {target:#x}"));
            let mut cpu = lifted::cpu::from_interp(&oracle);
            calls.push_back(Call {
                target,
                cpu: cpu.clone(),
                scratch: scratch(&ram.bytes),
                stub: stub.clone(),
            });
            for (at, value) in stub.writes(&cpu) {
                assert!(ram.load(at, &value.to_le_bytes()));
            }
            if let Some(value) = stub.through_eax {
                assert!(ram.load(cpu.eax, &value.to_le_bytes()));
            }
            stub.registers(&mut cpu);
            cpu.esp += 4 + stub.pop;
            cpu.eip = resume;
            oracle = lifted::cpu::to_interp(&cpu);
        }

        let roots = [Root {
            entry: case.entry,
            feature: FEATURE.into(),
            point: NAME.into(),
        }];
        let mut dispatch = Dispatch::default();
        install(&mut dispatch, image.xbe, &roots).unwrap();
        let targets: BTreeSet<_> = calls.iter().map(|c| c.target).collect();
        let calls = Arc::new(Mutex::new(calls));
        let rt = Runtime::new(mem, dispatch);
        rt.edit_dispatch(|d| {
            for target in targets {
                let calls = calls.clone();
                let what = what.clone();
                d.register_override(target, "test callee", move |c, ctx, _| {
                    let call = calls.lock().unwrap().pop_front().unwrap();
                    assert_eq!(call.target, target, "{what}");
                    assert_eq!(c, &call.cpu, "{what} at {target:#x}");
                    let mut m = ctx.memory();
                    let mut now = vec![0; call.scratch.len()];
                    m.read_bytes(SCRATCH.start, &mut now, 1)?;
                    assert!(now == call.scratch, "{what}: memory at {target:#x}");
                    for (at, value) in call.stub.writes(c) {
                        m.set_u32(at, value)?;
                    }
                    if let Some(value) = call.stub.through_eax {
                        m.write(c.eax, value.to_le_bytes())?;
                    }
                    call.stub.registers(c);
                    m.ret(c, call.stub.pop)
                });
            }
        });
        let mut ctx = ExecCtx::new(rt.clone(), 1);
        let mut cpu = case.cpu.clone();
        let result = Runner { max_transfers: 64 }.run(&mut cpu, &mut ctx, case.entry);
        assert!(
            matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
            "{what}: {result:?}"
        );
        assert!(calls.lock().unwrap().is_empty(), "{what}");
        assert_eq!(cpu, lifted::cpu::from_interp(&oracle), "{what}");
        for range in [SCRATCH.start as usize..SCRATCH.end as usize, DATA] {
            let mut now = vec![0; range.len()];
            rt.memory()
                .read_bytes(range.start as u32, &mut now, 1)
                .unwrap();
            let differs = now
                .iter()
                .zip(&ram.bytes[range.clone()])
                .position(|(a, b)| a != b);
            assert_eq!(differs.map(|i| range.start + i), None, "{what}");
        }
    }
    let all: BTreeSet<_> = SITES
        .iter()
        .flat_map(|s| s.resumes.iter().copied())
        .collect();
    assert_eq!(reached, all);
}
