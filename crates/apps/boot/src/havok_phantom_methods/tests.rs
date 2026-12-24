use super::*;
use ir::interp::{Exit, MemFault, Memory};
use lifted::code::StepError;
use runtime::{Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::collections::{BTreeSet, VecDeque};
use std::ops::Range;
use std::sync::{Arc, Mutex};

/// Data the cases build, above the image.
const SCRATCH: Range<u32> = 0x60_0000..0x61_0000;
const SP: u32 = 0x60_f000;
/// Where virtual calls go: slot `n` of the one table is `VIRTUAL + 4n`.
const VIRTUAL: u32 = 0x70_0000;
const CODE: Range<u32> = 0x1_0000..0x38_0000;
const CONSTANTS: Range<u32> = CODE.end..0x46_1000;
const GLOBALS: Range<u32> = CONSTANTS.end..0x58_6000;
const DATA: Range<usize> = 0x46_1180..0x58_6000;

/// A signalling NaN.
const NAN: u32 = 0x7f80_0001;
/// MXCSR with the invalid-operation exception unmasked.
const UNMASKED: u32 = 0x1f00;

/// Case data at an offset above the image, 16-byte aligned for offsets that
/// are. The object under test is at `a(0)`; the collision dispatcher reaches
/// `a(0x4da8)`.
const fn a(offset: u32) -> u32 {
    SCRATCH.start + 0x1000 + offset
}

const THIS: u32 = a(0);
const TABLE: u32 = a(0x6000);
const MANAGER: u32 = a(0x6200);
const FS: u32 = a(0x6300);
/// A byte that is zero and a byte that is one.
const NO: u32 = a(0x6400);
const YES: u32 = a(0x6401);
/// Objects with the one table, and a word of references at `+6`.
const OBJECT: u32 = a(0x6500);
const LAST: u32 = a(0x6520);
const LAST_TOO: u32 = a(0x6540);
/// A listener whose table is at `+8`.
const FORWARD: u32 = a(0x6560);
const RECORDS: u32 = a(0x9000);
/// Free data for a case's own objects.
const FREE: u32 = a(0x7000);

#[test]
fn the_sites_are_ordered_apart_and_keep_their_callees() {
    assert_eq!(SITES.len(), 56);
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

/// Where a stub writes.
#[derive(Clone, Copy)]
enum To {
    /// Through the pointer in stack argument `n`.
    Arg(u32),
    At(u32),
}

/// What one stubbed callee returns and writes, and the argument bytes it
/// pops.
#[derive(Clone, Default)]
struct Stub {
    eax: u32,
    pop: u32,
    writes: Vec<(To, Vec<u32>)>,
    /// A float it returns on the x87 stack.
    st0: Option<u32>,
}

impl Stub {
    fn write(mut self, to: To, words: &[u32]) -> Self {
        self.writes.push((to, words.to_vec()));
        self
    }

    /// The writes as addresses, `argument` reading a stack argument.
    fn writes(&self, argument: impl Fn(u32) -> u32) -> Vec<(u32, Vec<u8>)> {
        self.writes
            .iter()
            .map(|(to, words)| {
                let at = match *to {
                    To::Arg(n) => argument(4 + 4 * n),
                    To::At(at) => at,
                };
                (at, words.iter().flat_map(|w| w.to_le_bytes()).collect())
            })
            .collect()
    }

    fn registers(&self, cpu: &mut CpuAbi) {
        cpu.eax = self.eax;
        cpu.ecx = 0xcccc_cccc;
        cpu.edx = 0xdddd_dddd;
        cpu.eflags = 0x246;
        if let Some(value) = self.st0 {
            fld(cpu, value);
        }
    }
}

/// `fld dword ptr [value]`.
fn fld(cpu: &mut CpuAbi, value: u32) {
    let mut g = Guest::new();
    g.map_zeroed(0x1000, 0x1000, Permissions::RW).unwrap();
    g.set_u32(0x1000, value).unwrap();
    let mut interp = lifted::cpu::to_interp(cpu);
    let code = [0xd9, 0x05, 0x00, 0x10, 0x00, 0x00];
    let ins = Decoder::with_ip(32, &code, 0, DecoderOptions::NONE).decode();
    let mut io = Operands {
        g: &mut g,
        fault: None,
    };
    assert!(recomp::x87::exec(&mut interp, &mut io, &ins).is_ok());
    cpu.x87 = lifted::cpu::from_interp(&interp).x87;
}

fn pops(eax: u32, pop: u32) -> Stub {
    Stub {
        eax,
        pop,
        ..Stub::default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum End {
    Returns,
    Memory,
    Protection,
    Simd,
    Fpu,
}

#[derive(Clone)]
struct Case {
    entry: u32,
    cpu: CpuAbi,
    args: Vec<u32>,
    memory: Vec<(u32, Vec<u8>)>,
    stubs: Vec<Stub>,
    end: End,
}

impl Case {
    fn new(entry: u32) -> Self {
        let mut cpu = CpuAbi {
            eip: entry,
            esp: SP,
            eax: 0x1111_1111,
            ecx: THIS,
            edx: 0x3333_3333,
            ebx: 0x4444_4444,
            ebp: 0x5555_5555,
            esi: 0x6666_6666,
            edi: 0x7777_7777,
            eflags: 0x8d7,
            eflags_defined: 0x8d5,
            mxcsr: 0x1f80,
            fs_base: FS,
            ..CpuAbi::default()
        };
        for (i, register) in cpu.xmm.iter_mut().enumerate() {
            *register = [0x3f, i as u8, 0x80, 0x3f].repeat(4).try_into().unwrap();
        }
        let mut interp = lifted::cpu::to_interp(&cpu);
        interp.x87 = ir::interp::X87::default();
        cpu.x87 = lifted::cpu::from_interp(&interp).x87;
        let case = Self {
            entry,
            cpu,
            args: Vec::new(),
            memory: Vec::new(),
            stubs: Vec::new(),
            end: End::Returns,
        };
        let table: Vec<u32> = (0..64).map(|i| VIRTUAL + 4 * i).collect();
        let mut case = case
            .words(TABLE, &table)
            .words(MEMORY, &[MANAGER])
            .words(MANAGER, &[TABLE])
            .words(FS, &[0x1234_5678])
            .bytes(NO, &[0, 1])
            .words(FORWARD + 8, &[TABLE])
            .words(CURSOR, &[RECORDS, RECORDS + 0x100]);
        for (object, references) in [(OBJECT, 100u32), (LAST, 1), (LAST_TOO, 1)] {
            case = case.words(object, &[TABLE, references << 16]);
        }
        case
    }

    fn bytes(mut self, at: u32, bytes: &[u8]) -> Self {
        self.memory.push((at, bytes.to_vec()));
        self
    }

    fn words(self, at: u32, words: &[u32]) -> Self {
        let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        self.bytes(at, &bytes)
    }

    fn floats(self, at: u32, values: &[f32]) -> Self {
        let words: Vec<u32> = values.iter().map(|v| v.to_bits()).collect();
        self.words(at, &words)
    }

    fn args(mut self, args: &[u32]) -> Self {
        self.args = args.to_vec();
        self
    }

    fn stubs(mut self, stubs: impl IntoIterator<Item = Stub>) -> Self {
        self.stubs.extend(stubs);
        self
    }

    fn ends(mut self, end: End) -> Self {
        self.end = end;
        self
    }

    /// No room for profiling records.
    fn full_stream(self) -> Self {
        self.words(CURSOR, &[RECORDS, RECORDS])
    }
}

fn dispatcher_cases(all: &mut Vec<Case>) {
    let c = Case::new;
    all.push(c(0x2e5990).words(THIS + 8, &[0x1234_5678]));

    let managers = |case: Case, fill: u32| case.words(THIS + 0x0c, &[fill; 64]);
    all.push(
        managers(c(0x2e5a20), OBJECT)
            .words(FREE, &[TABLE, 100 << 16])
            .args(&[FREE, 0]),
    );
    // The last references: one in the type's column, one in its row.
    all.push(
        managers(c(0x2e5a20), OBJECT)
            .words(THIS + 0x0c + 4 * 2, &[LAST])
            .words(THIS + 0x0c + 0x20 * 2 + 4, &[LAST_TOO])
            .words(FREE, &[TABLE, 100 << 16])
            .args(&[FREE, 2])
            .stubs([pops(0, 4), pops(0, 4)]),
    );

    all.push(c(0x2e5fa0).words(THIS, &[FREE, 1, 4]).stubs([pops(0, 12)]));
    all.push(c(0x2e5fa0).words(THIS, &[FREE, 1, 0x8000_0004]));

    for factory in [OBJECT, 0] {
        all.push(c(0x2e5fd0).args(&[FREE, factory]).stubs([pops(0, 0)]));
    }

    for (first, second) in [(4, 4), (0x8000_0000, 4), (4, 0x8000_0000)] {
        let mut case = c(0x2e6080)
            .words(THIS + 0x0c, &[0; 64])
            .words(THIS + 0x0c, &[OBJECT, LAST])
            .words(THIS + 0x0c + 4 * 63, &[LAST_TOO])
            .words(THIS + 0x4d90, &[FREE, 0, second, FREE + 0x100, 0, first])
            .stubs([pops(0, 4), pops(0, 4)]);
        for capacity in [first, second] {
            if capacity & 0x8000_0000 == 0 {
                case = case.stubs([pops(0, 12)]);
            }
        }
        all.push(case);
    }
}

/// `getFirstKey`/`getNextKey`, then `getChildShape`.
fn first(key: u32) -> Stub {
    pops(key, 0)
}

fn next(key: u32) -> Stub {
    pops(key, 4)
}

fn child() -> Stub {
    pops(OBJECT, 8)
}

/// A shape or ray collection filter's verdict.
fn shown(verdict: u32) -> Stub {
    pops(verdict, 0x10)
}

fn collection_cases(all: &mut Vec<Case>) {
    let c = Case::new;
    let base = |entry| c(entry).words(THIS, &[TABLE]);
    for full in [false, true] {
        let stream = |case: Case| if full { case.full_stream() } else { case };

        all.push(base(0x2fbb40).stubs([first(u32::MAX)]));
        all.push(base(0x2fbb40).stubs([first(5), next(9), next(u32::MAX)]));

        // `castRay(out, input, output)`.
        let ray = |filter: u32| {
            stream(base(0x2fbb70))
                .args(&[FREE, FREE + 0x100, FREE + 0x200])
                .words(FREE + 0x124, &[filter])
        };
        let cast = |verdict| pops(verdict, 12);
        all.push(ray(0).stubs([first(u32::MAX)]));
        all.push(ray(OBJECT).stubs([first(u32::MAX)]));
        all.push(ray(0).stubs([
            first(1),
            child(),
            cast(YES),
            next(2),
            child(),
            cast(NO),
            next(u32::MAX),
        ]));
        all.push(ray(OBJECT).stubs([
            first(1),
            shown(NO),
            next(2),
            shown(YES),
            child(),
            cast(YES),
            next(3),
            shown(YES),
            child(),
            cast(NO),
            next(u32::MAX),
        ]));

        // `getAabb(localToWorld, tolerance, out)`.
        let aabb = |out: u32| {
            stream(base(0x2fbcc0))
                .args(&[FREE, 0x3d00_0000, out])
                .words(out & !0xf, &[0x3f80_0000; 12])
        };
        let bounds = |low: u32, high: u32| {
            pops(0, 12).write(To::Arg(2), &[low, low, low, 0, high, high, high, 0])
        };
        let one = [
            first(1),
            child(),
            bounds(0xbf80_0000, 0x3f80_0000),
            child(),
            bounds(0xc000_0000, 0x3f00_0000),
        ];
        all.push(aabb(FREE + 0x300).stubs([first(u32::MAX)]));
        all.push(
            aabb(FREE + 0x300)
                .stubs(one.clone())
                .stubs([next(u32::MAX)]),
        );
        all.push(aabb(FREE + 0x300).stubs(one.clone()).stubs([
            next(2),
            child(),
            bounds(0, 0x4080_0000),
            next(u32::MAX),
        ]));
        all.push(aabb(FREE + 0x304).ends(End::Protection));
        let mut simd = aabb(FREE + 0x300).ends(End::Simd).stubs([
            first(1),
            child(),
            bounds(0, 0),
            child(),
            bounds(NAN, NAN),
        ]);
        simd.cpu.mxcsr = UNMASKED;
        all.push(simd);

        // `getMaximumProjection(direction)`.
        let projection = |value: u32| Stub {
            st0: Some(value),
            ..pops(0, 4)
        };
        let project = || stream(base(0x2fbdc0)).args(&[FREE]);
        all.push(project().stubs([first(u32::MAX)]));
        all.push(project().stubs([
            first(1),
            child(),
            projection(2.0f32.to_bits()),
            next(2),
            child(),
            projection(1.0f32.to_bits()),
            next(3),
            child(),
            projection(NAN),
            next(u32::MAX),
        ]));
        let mut fpu = project().ends(End::Fpu).stubs([
            first(1),
            child(),
            Stub {
                st0: Some(NAN),
                ..pops(0, 4)
            },
        ]);
        fpu.cpu.x87.control = 0x027e;
        all.push(fpu);

        // `castRayWithCollector(input, body, collector)`.
        let collect = |filter: u32| {
            stream(base(0x2fbe90))
                .args(&[FREE, FREE + 0x100, FREE + 0x200])
                .words(FREE + 0x24, &[filter])
                .words(FREE + 0x108, &[0x1357_9bdf])
        };
        let cast = || pops(0, 12);
        all.push(collect(0).stubs([first(u32::MAX)]));
        all.push(collect(OBJECT).stubs([first(u32::MAX)]));
        all.push(collect(0).stubs([
            first(1),
            child(),
            cast(),
            next(2),
            child(),
            cast(),
            next(u32::MAX),
        ]));
        all.push(collect(OBJECT).stubs([
            first(1),
            shown(NO),
            next(2),
            shown(YES),
            child(),
            cast(),
            next(3),
            shown(NO),
            next(u32::MAX),
        ]));
    }
}

/// A collidable: its shape, and its motion state's transform.
fn collidable(case: Case, at: u32, shape: u32, transform: u32) -> Case {
    case.words(at, &[shape, 0, transform])
}

fn phantom_cases(all: &mut Vec<Case>) {
    let c = Case::new;
    let listeners = [OBJECT, 0, LAST];
    for (entry, filtered) in [(0x30af20, 0), (0x30af20, 1), (0x30af80, 0)] {
        for count in [0, 3] {
            let mut case = c(entry)
                .args(&[FREE + 0x100, filtered])
                .words(THIS + 0x3c, &[FREE, count])
                .words(FREE, &listeners);
            if count != 0 {
                case = case.stubs([pops(0, 4), pops(0, 4)]);
            }
            all.push(case);
        }
    }

    // `getPhantomCinfo`/`getCinfo(cinfo)`.
    for entry in [0x30afc0, 0x3126b0] {
        for (cinfo, end) in [(FREE, End::Returns), (FREE + 4, End::Protection)] {
            all.push(
                c(entry)
                    .args(&[cinfo])
                    .floats(THIS + 0x60, &[1.0; 24])
                    .stubs([pops(0, 4)])
                    .ends(end),
            );
        }
    }

    // `updateFromCinfo(cinfo)`: unchanged, then a new minimum or maximum.
    for (low, high, moved) in [(1.0, 2.0, false), (0.5, 2.0, true), (1.0, 3.0, true)] {
        let mut case = c(0x30aff0)
            .args(&[FREE])
            .floats(THIS + 0x60, &[1.0, 1.0, 1.0, 0.0, 2.0, 2.0, 2.0, 0.0])
            .floats(FREE + 0x20, &[low, low, low, 0.0, high, high, high, 0.0])
            .stubs([pops(0, 4)]);
        if moved {
            case = case.stubs([pops(0, 4)]);
        }
        all.push(case);
    }
    let mut simd = c(0x30aff0)
        .args(&[FREE])
        .words(FREE + 0x20, &[NAN; 8])
        .stubs([pops(0, 4)])
        .ends(End::Simd);
    simd.cpu.mxcsr = UNMASKED;
    all.push(simd);

    for (aabb, end) in [(FREE, End::Returns), (FREE + 4, End::Protection)] {
        // `setAabb` tail jumps to the broad-phase update.
        let mut set = c(0x30b080).args(&[aabb]).floats(FREE, &[3.0; 12]).ends(end);
        if end == End::Returns {
            set = set.stubs([pops(0, 4)]);
        }
        all.push(set);
        all.push(
            c(0x30b110)
                .args(&[aabb])
                .floats(THIS + 0x60, &[4.0; 8])
                .ends(end),
        );
    }

    let overlapping = [FREE + 0x100, FREE + 0x200, FREE + 0x300];
    let phantom = |entry, count: u32, capacity: u32| {
        c(entry)
            .words(THIS + 0x80, &[FREE, count, capacity])
            .words(FREE, &overlapping)
    };
    for (count, key) in [(0, 0x100), (3, 0x100), (3, 0x200), (3, 0x900)] {
        all.push(
            phantom(0x30b0a0, count, 8)
                .args(&[FREE + key])
                .stubs([pops(0, 8)]),
        );
    }
    for filtered in [0, 1] {
        for (key, known) in [(0x200, true), (0x900, false)] {
            for consumed in [0, 1] {
                for capacity in [3, 0x8000_0008] {
                    let mut case = phantom(0x30b2a0, 3, capacity)
                        .args(&[FREE + key, filtered])
                        .stubs([pops(consumed, 8)]);
                    let found = filtered != 0 && known;
                    if consumed == 0 && !found && capacity == 3 {
                        case = case.stubs([pops(0, 0)]);
                    }
                    all.push(case);
                }
            }
        }
    }

    // `addPhantomOverlapListener(listener)`.
    for (count, capacity) in [(1, 4), (4, 0x8000_0004)] {
        let mut case = c(0x315910)
            .args(&[OBJECT])
            .words(THIS + 0x3c, &[FREE, count, capacity]);
        if count == 4 {
            case = case.stubs([pops(0, 0)]);
        }
        all.push(case);
    }

    for entries in [[0u32; 4], [1; 4], [0, 1, 0, 2], [1, 0, 0, 2], [3, 2, 1, 0]] {
        let mut case = c(0x3158d0).words(FREE, &[FREE + 0x100, 4]);
        case.cpu.eax = FREE;
        all.push(case.words(FREE + 0x100, &entries));
    }
    let mut empty = c(0x3158d0).words(FREE, &[FREE + 0x100, 0]);
    empty.cpu.eax = FREE;
    all.push(empty);
}

fn ray_cases(all: &mut Vec<Case>) {
    let c = Case::new;
    let (input, motion, world) = (FREE, FREE + 0x800, FREE + 0x900);
    let ray = |count: u32, grouped: u8, group: u32| {
        let case = c(0x30b130)
            .args(&[input, FREE + 0x100])
            .floats(input, &[1.0, 2.0, 3.0, 0.0, -4.0, 5.0, 6.0, 0.0])
            .bytes(input + 0x20, &[grouped])
            .words(input + 0x24, &[0x2468_ace0])
            .floats(
                motion + 0x20,
                &[
                    0.0, 1.0, 0.0, 0.0, -1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 7.0, 8.0, 9.0, 1.0,
                ],
            )
            .words(THIS + 8, &[world])
            .words(world + 0xd0, &[group])
            .words(THIS + 0x80, &[FREE + 0x200, count])
            .words(FREE + 0x200, &[FREE + 0x300, FREE + 0x320, FREE + 0x340]);
        let case = collidable(case, FREE + 0x300, OBJECT, motion);
        let case = collidable(case, FREE + 0x320, 0, motion);
        collidable(case, FREE + 0x340, OBJECT, motion)
    };
    let cast = || pops(0, 12);
    for (grouped, group) in [(0, 0), (1, 0), (1, FREE + 0xa00)] {
        all.push(ray(3, grouped, group).stubs([cast(), cast()]));
    }
    all.push(ray(0, 0, 0));
    all.push(ray(1, 0, 0).stubs([cast()]));
    all.push(ray(2, 0, 0).stubs([cast()]));
    all.push(
        ray(1, 0, 0)
            .words(FREE + 0x308, &[motion + 4])
            .ends(End::Protection),
    );
    let mut simd = ray(1, 0, 0).words(input, &[NAN; 4]).ends(End::Simd);
    simd.cpu.mxcsr = UNMASKED;
    all.push(simd);
}

fn lifetime_cases(all: &mut Vec<Case>) {
    let c = Case::new;
    for shape in [0, OBJECT] {
        all.push(c(0x30b340).args(&[shape, 3]));
    }

    // `hkWorldObject::~hkWorldObject`: no shape, a shared one, and the last
    // reference to one that is pooled or deleted.
    for (shape, released) in [(0, 0), (OBJECT, 0), (LAST, 0), (LAST, 1)] {
        for capacity in [4, 0x8000_0000] {
            let mut case = c(0x30b3a0)
                .words(THIS + 0x0c, &[shape])
                .words(THIS + 0x30, &[FREE, 0, capacity]);
            if shape == LAST {
                case = case.stubs([pops(released, 0)]);
                if released == 0 {
                    case = case.stubs([pops(0, 4)]);
                }
            }
            if capacity == 4 {
                case = case.stubs([pops(0, 12)]);
            }
            all.push(case.stubs([pops(0, 0)]));
        }
    }

    for (cinfo, end) in [(FREE, End::Returns), (FREE + 4, End::Protection)] {
        all.push(
            c(0x30b480)
                .args(&[cinfo])
                .words(FREE, &[OBJECT; 20])
                .ends(end),
        );
    }

    for capacity in [4, 0x8000_0000] {
        let mut case = c(0x30b510).words(THIS + 0x80, &[FREE, 0, capacity]);
        if capacity == 4 {
            case = case.stubs([pops(0, 12)]);
        }
        all.push(case.stubs([pops(0, 0)]));
    }

    for (count, first, second) in [
        (0, 4, 4),
        (3, 4, 0x8000_0000),
        (3, 0x8000_0000, 4),
        (1, 0x8000_0000, 0x8000_0000),
    ] {
        let mut case = c(0x315950)
            .words(THIS + 0x3c, &[FREE + 0x100, 0, first, FREE, count, second])
            .words(FREE, &[OBJECT, 0, LAST]);
        // Newest first; the middle listener is null.
        for _ in 0..[0, 1, 1, 2][count as usize] {
            case = case.stubs([pops(0, 4)]);
        }
        for capacity in [second, first] {
            if capacity & 0x8000_0000 == 0 {
                case = case.stubs([pops(0, 12)]);
            }
        }
        all.push(case.stubs([pops(0, 0)]));
    }

    // `hkEntityCinfo`'s constructor.
    all.push(c(0x315be0).stubs([pops(0, 0)]));
}

fn broadphase_cases(all: &mut Vec<Case>) {
    let c = Case::new;
    let (world, broadphase) = (FREE, FREE + 0x400);
    all.push(c(0x315a10).args(&[FREE]).words(THIS + 8, &[0]));
    for (added, removed, group) in [
        (0, 0, 0),
        (2, 0, 0),
        (0, 3, FREE + 0x500),
        (2, 3, FREE + 0x500),
    ] {
        let mut case = c(0x315a10)
            .args(&[FREE + 0x600])
            .words(THIS + 8, &[world])
            .words(world + 0xc4, &[broadphase])
            .words(world + 0xd0, &[group])
            .words(world + 0x138, &[FREE + 0x700])
            .words(world + 0x238, &[FREE + 0x800])
            .words(broadphase, &[TABLE])
            .stubs([
                pops(0, 4),
                pops(0, 4),
                pops(0, 20)
                    .write(To::Arg(3), &[FREE + 0x900, added])
                    .write(To::Arg(4), &[FREE + 0xa00, removed]),
            ]);
        if added != 0 || removed != 0 {
            case = case.stubs([pops(0, 0), pops(0, 0), pops(0, 20), pops(0, 0)]);
        }
        all.push(case.stubs([pops(0, 0), pops(0, 0)]));
    }
}

fn shape_phantom_cases(all: &mut Vec<Case>) {
    let c = Case::new;
    // `isApproximatelyEqual(out, other, tolerance)`.
    for (base, x) in [(NO, 1.0), (YES, 1.0), (YES, 1.5)] {
        all.push(
            c(0x312630)
                .args(&[FREE, FREE + 0x100, 0.25f32.to_bits()])
                .floats(THIS + 0x30, &[1.0, 2.0, 3.0, 0.0])
                .floats(FREE + 0x130, &[x, 2.0, 3.0, 0.0])
                .stubs([pops(base, 12)]),
        );
    }

    let world = |case: Case| {
        case.words(THIS + 8, &[FREE + 0x400, OBJECT])
            .words(FREE + 0x4cc, &[FREE + 0x500])
            .words(FREE + 0x508, &[0x3c00_0000])
    };
    for (transform, end) in [(FREE, End::Returns), (FREE + 4, End::Protection)] {
        let mut case = world(c(0x3126f0))
            .args(&[transform])
            .floats(FREE, &[2.0; 20])
            .ends(end);
        if end == End::Returns {
            case = case.stubs([pops(0, 12), pops(0, 4)]);
        }
        all.push(case);
    }
    all.push(world(c(0x312760)).args(&[FREE]).stubs([pops(0, 12)]));

    for equal in [NO, YES] {
        let mut case = c(0x312790)
            .args(&[FREE])
            .stubs([pops(0, 4), pops(equal, 12)]);
        if equal == NO {
            case = case.stubs([pops(0, 4)]);
        }
        all.push(case);
    }

    for (cinfo, end) in [(FREE, End::Returns), (FREE + 4, End::Protection)] {
        all.push(
            c(0x312800)
                .args(&[cinfo])
                .words(cinfo, &[OBJECT, 7])
                .floats(FREE + 0x20, &[5.0; 20])
                .words(THIS + 0x0c, &[OBJECT])
                .stubs([pops(0, 8), pops(9, 0)])
                .ends(end),
        );
    }
}

fn entity_cases(all: &mut Vec<Case>) {
    let c = Case::new;
    let entity = FREE;
    for entry in [0x315c00, 0x315c90] {
        for counts in [[0, 0, 0], [3, 0, 0], [0, 2, 0], [0, 0, 2], [3, 3, 3]] {
            let mut case = c(entry)
                .args(&[entity])
                .words(entity + 0x7c, &[FREE + 0x200, counts[0]])
                .words(entity + 0x88, &[FREE + 0x300, counts[1]])
                .words(entity + 0x94, &[FREE + 0x400, counts[2]])
                .words(FREE + 0x200, &[OBJECT, 0, LAST])
                .words(FREE + 0x300, &[FORWARD, 0, FORWARD])
                .words(FREE + 0x400, &[0, FORWARD, FORWARD]);
            let calls = [0, 0, 0, 2][counts[0] as usize]
                + [0, 0, 1, 2][counts[1] as usize]
                + [0, 0, 1, 2][counts[2] as usize];
            for _ in 0..calls {
                case = case.stubs([pops(0, 4)]);
            }
            all.push(case);
        }
    }

    // `(entity, event)`.
    let listeners = FREE + 0x200;
    for entry in [0x315d20, 0x315d90, 0x315e00] {
        let base = |count: u32, list: &[u32]| {
            c(entry)
                .args(&[entity, FREE + 0x100])
                .words(entity + 0x60, &[listeners, count])
                .words(listeners, list)
        };
        all.push(base(0, &[]));
        all.push(base(2, &[0, 0]));
        all.push(base(3, &[OBJECT, 0, LAST]).stubs([pops(0, 4), pops(0, 4)]));
        // A listener removes itself while being told.
        all.push(base(3, &[OBJECT, LAST, LAST_TOO]).stubs([
            pops(0, 4),
            pops(0, 4).write(To::At(listeners + 4), &[0]),
            pops(0, 4),
        ]));
    }
}

/// A shape pair dispatch function, in a slot no method uses.
const DISPATCHED: u32 = VIRTUAL + 0x80;

/// The simple phantom's world: its collision settings, and dispatch tables
/// for shape types 1 (the phantom's) and 2 (each overlap's).
fn simple_world(case: Case) -> Case {
    let (world, info, table) = (FREE + 0x400, FREE + 0x500, a(0x2000));
    let pair = (32 + 2) * 4;
    case.words(THIS + 8, &[world])
        .words(THIS + 0x54, &[1])
        .words(world + 0xc8, &[table])
        .words(world + 0xcc, &[info])
        .words(info, &[table, 2, 0x3c00_0000, 4])
        .words(table + 0x118c + pair, &[DISPATCHED])
        .words(table + 0x218c + pair, &[DISPATCHED])
        .words(table + 0x318c + pair, &[DISPATCHED])
}

/// The simple phantom with `count` overlaps.
fn overlaps(case: Case, count: u32) -> Case {
    case.words(THIS + 0xc0, &[FREE + 0x600, count])
        .words(FREE + 0x600, &[FREE + 0x700, FREE + 0x700])
        .words(FREE + 0x700, &[OBJECT])
}

fn simple_phantom_cases(all: &mut Vec<Case>) {
    let c = Case::new;
    let get_type = || pops(2, 0);
    let aabb = |low: u32, high: u32| {
        pops(0, 12).write(To::Arg(2), &[low, low, low, 0, high, high, high, 0])
    };

    // `setPathAndTolerance(path, tolerance)`.
    let path = |at: u32| {
        c(0x30b710)
            .args(&[at, 0x3d00_0000])
            .floats(FREE, &[3.0, 4.0, 0.0, 0.0, 0.0])
    };
    all.push(path(FREE));
    all.push(path(FREE + 4).ends(End::Protection));
    let mut simd = path(FREE).words(FREE, &[NAN; 4]).ends(End::Simd);
    simd.cpu.mxcsr = UNMASKED;
    all.push(simd);

    // `setShape(shape)`.
    for (old, released) in [(OBJECT, 0), (LAST, 0), (LAST, 1)] {
        for world in [false, true] {
            let case = simple_world(c(0x30b780))
                .words(THIS + 8, &[if world { FREE + 0x400 } else { 0 }])
                .words(THIS + 0x0c, &[old])
                .args(&[OBJECT]);
            let mut case = case.stubs([pops(7, 0)]);
            if old == LAST {
                case = case.stubs([pops(released, 0)]);
                if released == 0 {
                    case = case.stubs([pops(0, 4)]);
                }
            }
            if world {
                case = case.stubs([pops(0, 12), pops(0, 4)]);
            }
            all.push(case);
        }
    }

    // `setPositionAndLinearCast(position, input, casts, starts)`.
    let cast = |position: u32, count: u32| {
        overlaps(simple_world(c(0x30b810)), count)
            .words(THIS + 0x0c, &[OBJECT])
            .args(&[position, FREE + 0x100, FREE + 0x200, FREE + 0x300])
            .floats(FREE, &[1.0, -2.0, 3.0, 0.0, 0.0])
            .floats(FREE + 0x100, &[-4.0, 5.0, 6.0, 0.0, 1.0, 0.125])
    };
    let moved = || [aabb(0xbf80_0000, 0x3f80_0000), pops(0, 4), pops(0, 8)];
    all.push(cast(FREE, 0).stubs(moved()));
    all.push(
        cast(FREE, 2)
            .stubs(moved())
            .stubs([get_type(), pops(0, 0), get_type(), pops(0, 0)]),
    );
    all.push(cast(FREE + 4, 0).ends(End::Protection));
    let mut simd = cast(FREE, 0)
        .words(FREE, &[NAN; 4])
        .stubs(moved())
        .ends(End::Simd);
    simd.cpu.mxcsr = UNMASKED;
    all.push(simd);
    let mut fpu = cast(FREE, 0).words(FREE + 0x508, &[NAN]).ends(End::Fpu);
    fpu.cpu.x87.control = 0x027e;
    all.push(fpu);

    // `getClosestPoints` and `getPenetrations(collector)`.
    for entry in [0x30b940, 0x30b9b0] {
        for count in [0, 2] {
            let mut case = overlaps(simple_world(c(entry)), count).args(&[FREE + 0x200]);
            for _ in 0..count {
                case = case.stubs([get_type(), pops(0, 0)]);
            }
            all.push(case);
        }
    }

    // `removeOverlappingCollidable(collidable)`.
    let known = [FREE + 0x700, FREE + 0x720];
    let collidables = |case: Case| {
        case.words(FREE + 0x600, &known)
            .words(FREE + 0x700, &[1])
            .words(FREE + 0x720, &[1])
            .words(FREE + 0x740, &[1])
            .words(FREE + 0x760, &[0])
            .words(THIS + 0x3c, &[FREE + 0x800])
            .words(FREE + 0x800, &[OBJECT, 0, LAST])
    };
    for (key, count, listeners) in [
        (0x700, 2, 3),
        (0x720, 2, 3),
        (0x740, 2, 3),
        (0x740, 0, 3),
        (0x740, 2, 0),
        (0x760, 2, 3),
    ] {
        let mut case = collidables(c(0x30ba20))
            .words(THIS + 0x40, &[listeners])
            .words(THIS + 0xc0, &[FREE + 0x600, count])
            .args(&[FREE + key]);
        if key < 0x740 {
            case = case.stubs([pops(0, 8)]);
        } else if key == 0x740 && listeners != 0 {
            case = case.stubs([pops(0, 4), pops(0, 4)]);
        }
        all.push(case);
    }

    // `addOverlappingCollidable(collidable, filtered)`.
    all.push(collidables(c(0x30bab0)).args(&[FREE + 0x760, 1]));
    for filtered in [0, 1] {
        for (key, there) in [(0x720, true), (0x740, false)] {
            for consumed in [0, 1] {
                for capacity in [2, 0x8000_0008] {
                    let mut case = collidables(c(0x30bab0))
                        .words(THIS + 0xc0, &[FREE + 0x600, 2, capacity])
                        .args(&[FREE + key, filtered])
                        .stubs([pops(consumed, 8)]);
                    let found = filtered != 0 && there;
                    if consumed == 0 && !found && capacity == 2 {
                        case = case.stubs([pops(0, 0)]);
                    }
                    all.push(case);
                }
            }
        }
    }
}

fn listener_cases(all: &mut Vec<Case>) {
    let c = Case::new;
    // `0x315ed5` reads through null after `0x315ea8` already has, so nothing
    // returns to its continuation: start there, on the saved ESI, the return
    // address and the argument.
    let mut continued = c(0x315e70).args(&[HARNESS_EXIT, FREE]);
    continued.cpu.eip = 0x315ee6;
    all.push(continued);
    // Two broad-phase collidables, each owned by an object 16 bytes before
    // it; type 2 is a phantom.
    let (first, second) = (FREE + 0x800, FREE + 0x900);
    for (entry, pop) in [(0x315e70, 8), (0x315ef0, 4)] {
        for types in [[1, 1], [2, 1], [1, 2], [2, 2]] {
            let mut case = c(entry)
                .args(&[FREE])
                .words(FREE, &[first, second])
                .words(first + 8, &[types[0], 0, OBJECT])
                .words(second + 8, &[types[1], 0, LAST]);
            for _ in types.iter().filter(|&&t| t == 2) {
                case = case.stubs([pops(0, pop)]);
            }
            all.push(case);
        }
        all.push(
            c(entry)
                .args(&[FREE])
                .words(FREE, &[0, second])
                .ends(End::Memory),
        );
    }
}

fn utility_cases(all: &mut Vec<Case>) {
    let c = Case::new;
    all.push(c(0x30b6a0).stubs([pops(0, 0)]));
    all.push(c(0x30b6f0).args(&[FREE]).stubs([pops(3, 0)]));
    all.push(c(0x315b50));
    all.push(c(0x2df210).args(&[FREE]).words(THIS + 8, &[0x1234]));

    // `getMaximumProjection(direction)`.
    let project = |direction: u32, low: u32| {
        c(0x2df220)
            .words(THIS, &[TABLE])
            .args(&[direction])
            .floats(FREE, &[0.5, -1.0, 2.0, 0.0, 0.0])
            .stubs([pops(0, 12).write(
                To::Arg(2),
                &[low, low, low, 0, 0x4040_0000, 0x4040_0000, 0x4040_0000, 0],
            )])
    };
    all.push(project(FREE, 0xbf80_0000));
    all.push(project(FREE + 4, 0).ends(End::Protection));
    let mut simd = project(FREE, NAN).ends(End::Simd);
    simd.cpu.mxcsr = UNMASKED;
    all.push(simd);

    for (out, end) in [(FREE, End::Returns), (FREE + 4, End::Protection)] {
        all.push(c(0x2fdfb0).args(&[0, 0, out]).ends(end));
    }

    // The phantom agent's penetrations and constructor.
    all.push(
        c(0x2ed7b0)
            .args(&[FREE, FREE + 0x20, FREE + 0x40, OBJECT])
            .stubs([pops(0, 8)]),
    );
    for depth in [0, 2] {
        let mut case = c(0x2ed810).args(&[FREE, FREE + 0x100, FREE + 0x200]);
        for body in [FREE, FREE + 0x100] {
            case = case.words(body, &[OBJECT]);
            for level in 0..=depth {
                let parent = if level == depth {
                    0
                } else {
                    body + 0x20 * (level + 1)
                };
                case = case.words(body + 0x20 * level + 0x0c, &[parent]);
            }
        }
        all.push(case.stubs([pops(5, 0), pops(6, 0)]));
    }
}

/// Every case again with the stack running out after `n` bytes.
fn stack_cases(all: &mut Vec<Case>) {
    let mut seen = BTreeSet::new();
    let deepest: Vec<Case> = all
        .iter()
        .rev()
        .filter(|c| c.end == End::Returns && c.cpu.eip == c.entry && seen.insert(c.entry))
        .cloned()
        .collect();
    for case in deepest {
        for room in [0, 4, 8, 12, 16, 24, 32, 48, 64, 0x100, 0x140] {
            let mut case = case.clone();
            case.cpu.esp = SCRATCH.start + room;
            all.push(case);
        }
    }
}

fn cases() -> Vec<Case> {
    let mut all = Vec::new();
    dispatcher_cases(&mut all);
    collection_cases(&mut all);
    phantom_cases(&mut all);
    ray_cases(&mut all);
    lifetime_cases(&mut all);
    broadphase_cases(&mut all);
    shape_phantom_cases(&mut all);
    entity_cases(&mut all);
    simple_phantom_cases(&mut all);
    listener_cases(&mut all);
    utility_cases(&mut all);
    all
}

/// The runtime's mapping over flat RAM, which would otherwise let the
/// original run through a null pointer or off the end of its stack.
struct Mapped<'a>(&'a mut ir::interp::FlatMemory);

impl Mapped<'_> {
    fn within(ranges: &[Range<u32>], addr: u32, len: usize) -> bool {
        ranges
            .iter()
            .any(|r| addr >= r.start && u64::from(addr) + len as u64 <= u64::from(r.end))
    }
}

impl Memory for Mapped<'_> {
    fn read(&mut self, addr: u32, buf: &mut [u8]) -> Result<(), MemFault> {
        if Self::within(&[CODE, CONSTANTS, GLOBALS, SCRATCH], addr, buf.len()) {
            self.0.read(addr, buf)
        } else {
            Err(MemFault { addr, write: false })
        }
    }

    fn write(&mut self, addr: u32, data: &[u8]) -> Result<(), MemFault> {
        if Self::within(&[GLOBALS, SCRATCH], addr, data.len()) {
            self.0.write(addr, data)
        } else {
            Err(MemFault { addr, write: true })
        }
    }
}

struct Call {
    target: u32,
    cpu: CpuAbi,
    scratch: Vec<u8>,
    stub: Stub,
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn each_havok_phantom_method_matches_the_original_at_every_call_and_exit() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut reached = BTreeSet::new();
    let mut ended_as = BTreeSet::new();
    let mut all = cases();
    stack_cases(&mut all);
    for (number, case) in all.into_iter().enumerate() {
        let site = site_at(case.entry).unwrap();
        let sweep = case.cpu.esp != SP;
        let what = format!(
            "case {number} at {:#x}, esp {:#x}",
            case.entry, case.cpu.esp
        );
        let body = site.entry..site.entry + site.len as u32;
        let mut ram = image.fixture_ram(SCRATCH);
        let stack: Vec<u8> = std::iter::once(HARNESS_EXIT)
            .chain(case.args.iter().copied())
            .flat_map(u32::to_le_bytes)
            .collect();
        let stack = (case.cpu.esp, stack);
        for (at, bytes) in case.memory.iter().chain([&stack]) {
            assert!(ram.load(*at, bytes), "{what}: {at:#x}");
        }
        let mut mem = Guest::new();
        mem.map_zeroed(VIRTUAL, 0x1000, Permissions::RX).unwrap();
        for range in [CODE, CONSTANTS, GLOBALS, SCRATCH] {
            mem.map_zeroed(range.start, range.end - range.start, Permissions::RW)
                .unwrap();
            let bytes = &ram.bytes[range.start as usize..range.end as usize];
            mem.write_bytes(range.start, bytes, 1).unwrap();
        }
        mem.protect(CODE.start, Permissions::RX).unwrap();
        mem.protect(CONSTANTS.start, Permissions::READ).unwrap();

        // The original, with each callee answered by its stub.
        let mut stubs: VecDeque<_> = case.stubs.iter().cloned().collect();
        let mut calls = VecDeque::new();
        let mut oracle = lifted::cpu::to_interp(&case.cpu);
        // A fresh runtime's counter moves by its minimum step each read.
        let mut reads = 0;
        let mut steps = 0;
        let exit = loop {
            if !body.contains(&oracle.eip) {
                let target = oracle.eip;
                if target == HARNESS_EXIT {
                    break None;
                }
                let mut cpu = lifted::cpu::from_interp(&oracle);
                let resume = ram.read_u32(cpu.esp).unwrap();
                let tail = resume == HARNESS_EXIT;
                if !tail {
                    assert!(site.resumes.contains(&resume), "{what}: {resume:#x}");
                    reached.insert(resume);
                }
                let stub = stubs
                    .pop_front()
                    .unwrap_or_else(|| panic!("{what}: no stub for {target:#x}"));
                calls.push_back(Call {
                    target,
                    cpu: cpu.clone(),
                    scratch: ram.bytes[SCRATCH.start as usize..SCRATCH.end as usize].to_vec(),
                    stub: stub.clone(),
                });
                let writes = stub.writes(|offset| ram.read_u32(cpu.esp + offset).unwrap());
                for (at, bytes) in writes {
                    assert!(ram.load(at, &bytes), "{what}: {at:#x}");
                }
                stub.registers(&mut cpu);
                cpu.esp = cpu.esp.wrapping_add(4 + stub.pop);
                cpu.eip = resume;
                oracle = lifted::cpu::to_interp(&cpu);
                if tail {
                    break None;
                }
                continue;
            }
            steps += 1;
            assert!(steps < 100_000, "{what}: the original runs on");
            let at = oracle.eip as usize;
            if ram.bytes.get(at..at + 2) == Some(&[0x0f, 0x31]) {
                reads += 1;
                oracle.tsc = reads * runtime::tsc::TSC_MIN_STEP;
            }
            if let Err(error) = lifted::code::step(&mut code, &mut oracle, &mut Mapped(&mut ram)) {
                break Some(error);
            }
        };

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
                    let mut expected = call.cpu.clone();
                    expected.eip = c.eip;
                    assert_eq!(c, &expected, "{what} at {target:#x}");
                    let mut m = ctx.memory();
                    crate::callback_abi::assert_memory(&m, SCRATCH.start, &call.scratch, &what);
                    let writes = call.stub.writes(|offset| m.u32(c.esp + offset).unwrap());
                    for (at, bytes) in writes {
                        m.write_bytes(at, &bytes, 1)?;
                    }
                    call.stub.registers(c);
                    m.ret(c, call.stub.pop)
                });
            }
        });
        let mut ctx = ExecCtx::new(rt.clone(), 1);
        let mut cpu = case.cpu.clone();
        // Only a return consults the resumes.
        let start = if cpu.eip == case.entry {
            TransferAbi::jump(case.entry)
        } else {
            reached.insert(cpu.eip);
            TransferAbi::ret(cpu.eip)
        };
        let result = Runner { max_transfers: 256 }.run_from(&mut cpu, &mut ctx, start);
        let event = ctx.event(result.event_id);
        let ended = match exit {
            None => {
                assert!(
                    matches!(event, Some(Event::HarnessExit)),
                    "{what}: {event:?}"
                );
                assert!(stubs.is_empty(), "{what}: unused stubs");
                End::Returns
            }
            Some(StepError::Exit(Exit::Memory { fault, .. })) => {
                assert!(
                    matches!(&event, Some(Event::MemoryFault { fault: f, .. })
                        if f.addr == fault.addr),
                    "{what}: {event:?}, not {fault:?}"
                );
                End::Memory
            }
            Some(StepError::Exit(Exit::Fault { pc, fault, .. })) => {
                let (expected, end) = match fault {
                    ir::Fault::GeneralProtection => {
                        (GuestException::GeneralProtection, End::Protection)
                    }
                    ir::Fault::SimdException => (GuestException::SimdException, End::Simd),
                    ir::Fault::FpError => (
                        GuestException::FpError {
                            status: oracle.x87.status,
                        },
                        End::Fpu,
                    ),
                    other => panic!("{what}: {other:?}"),
                };
                assert!(
                    matches!(&event, Some(Event::GuestException { pc: at, exception, .. })
                        if *at == pc && *exception == expected),
                    "{what}: {event:?}, not {expected:?} at {pc:#x}"
                );
                end
            }
            Some(other) => panic!("{what}: {other}"),
        };
        // The sweep runs out of stack at some depths and fits at others.
        if !sweep {
            assert_eq!(ended, case.end, "{what}");
        }
        ended_as.insert(ended);
        assert!(calls.lock().unwrap().is_empty(), "{what}");
        let mut expected = lifted::cpu::from_interp(&oracle);
        expected.eip = cpu.eip;
        assert_eq!(cpu, expected, "{what}");
        for range in [SCRATCH.start as usize..SCRATCH.end as usize, DATA] {
            crate::callback_abi::assert_memory(
                &rt.memory(),
                range.start as u32,
                &ram.bytes[range],
                &what,
            );
        }
    }
    let all: BTreeSet<_> = SITES
        .iter()
        .flat_map(|s| s.resumes.iter().copied())
        .collect();
    assert_eq!(reached, all);
    assert_eq!(
        ended_as,
        BTreeSet::from([
            End::Returns,
            End::Memory,
            End::Protection,
            End::Simd,
            End::Fpu
        ])
    );
}
