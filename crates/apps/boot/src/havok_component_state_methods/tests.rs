use super::*;
use ir::interp::{Exit, MemFault, Memory};
use lifted::code::StepError;
use runtime::events::GuestException;
use runtime::{
    Event, ExecCtx, Guest, Runner, Runtime, TransferAbi, guest::Permissions, runner::HARNESS_EXIT,
};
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
/// are. The object under test is at `a(0)`; its component is `this`.
const fn a(offset: u32) -> u32 {
    SCRATCH.start + 0x1000 + offset
}

const THIS: u32 = a(0);
const TABLE: u32 = a(0x6000);
const MANAGER: u32 = a(0x6200);
const FS: u32 = a(0x6300);
/// Objects with the one table, and a word of references at `+6`.
const OBJECT: u32 = a(0x6500);
const LAST: u32 = a(0x6520);
/// Free data for a case's own objects.
const FREE: u32 = a(0x7000);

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
    writes: Vec<(To, Vec<u8>)>,
}

impl Stub {
    fn write(mut self, to: To, words: &[u32]) -> Self {
        let bytes = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        self.writes.push((to, bytes));
        self
    }

    /// A `bool` result, which callees store as one byte.
    fn write_byte(mut self, to: To, byte: u8) -> Self {
        self.writes.push((to, vec![byte]));
        self
    }

    /// The writes as addresses, `argument` reading a stack argument.
    fn writes(&self, argument: impl Fn(u32) -> u32) -> Vec<(u32, Vec<u8>)> {
        self.writes
            .iter()
            .map(|(to, bytes)| {
                let at = match *to {
                    To::Arg(n) => argument(4 + 4 * n),
                    To::At(at) => at,
                };
                (at, bytes.clone())
            })
            .collect()
    }

    fn registers(&self, cpu: &mut CpuAbi) {
        cpu.eax = self.eax;
        cpu.ecx = 0xcccc_cccc;
        cpu.edx = 0xdddd_dddd;
        cpu.eflags = 0x246;
    }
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
            .words(FS, &[0x1234_5678]);
        for (object, references) in [(OBJECT, 100u32), (LAST, 1)] {
            case = case.words(object, &[TABLE, references << 16]);
        }
        case
    }

    fn ecx(mut self, ecx: u32) -> Self {
        self.cpu.ecx = ecx;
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
}

#[test]
fn the_sites_are_ordered_apart_and_every_one_has_a_case() {
    assert_eq!(SITES.len(), 14);
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
    let entries: BTreeSet<_> = entries().collect();
    assert!(targets().all(|t| !entries.contains(&t)));
    let covered: BTreeSet<_> = cases().iter().map(|c| c.entry).collect();
    assert_eq!(covered, entries);
}

/// A property list: the pointer at `+0x30` and the count at `+0x34`.
fn list(case: Case, at: u32, entries: &[(u32, u32)]) -> Case {
    let words: Vec<u32> = entries.iter().flat_map(|&(k, v)| [k, v]).collect();
    case.words(at + 0x30, &[at + 0x40, entries.len() as u32])
        .words(at + 0x40, &words)
}

const LIST_A: u32 = FREE + 0x100;
const LIST_B: u32 = FREE + 0x200;
/// The impact globals, the body table and the object and tag tables.
const IMPACTS: u32 = 0x51_ebfc;
const OBJECT_IMPACTS: u32 = 0x51_ec00;
const STARTED: u32 = 0x50_2138;
const BODIES: u32 = 0x51_e9b8;

fn math_cases(all: &mut Vec<Case>) {
    let c = Case::new;
    let values: Vec<f32> = (0..64).map(|i| (i as f32 - 13.0) * 0.37).collect();
    let aabb = |transform, out| {
        c(0x1ce210).floats(FREE, &values).args(&[
            transform,
            FREE + 0x40,
            FREE + 0x50,
            1.25f32.to_bits(),
            out,
        ])
    };
    all.push(aabb(FREE, FREE + 0x100));
    all.push(aabb(FREE + 4, FREE + 0x100).ends(End::Protection));
    all.push(aabb(0, FREE + 0x100).ends(End::Memory));
    let mut signalling = aabb(FREE, FREE + 0x100).words(FREE + 0x40, &[NAN; 4]);
    signalling.cpu.mxcsr = UNMASKED;
    all.push(signalling.ends(End::Simd));

    let vector = |i: u32| FREE + 0x100 + 0x10 * i;
    let frame = |last: u32| {
        let mut case = c(0x1ce2f0).floats(FREE + 0x100, &values).args(&[
            0x1234,
            vector(0),
            vector(1),
            vector(2),
            vector(3),
            vector(4),
            last,
        ]);
        case.cpu.eax = FREE;
        case
    };
    all.push(frame(vector(5)));
    all.push(frame(vector(5) + 8).ends(End::Protection));
    all.push(frame(0).ends(End::Memory));
    let mut signalling = frame(vector(5)).words(vector(2), &[NAN; 4]);
    signalling.cpu.mxcsr = UNMASKED;
    all.push(signalling.ends(End::Simd));

    all.push(c(0x1d8d60).floats(THIS, &[3.0, -4.0, 12.0, 0.5]));
    all.push(c(0x1d8d60).floats(THIS, &[0.0; 4]));
    all.push(c(0x1d8d60).ecx(THIS + 4).ends(End::Protection));
    all.push(c(0x1d8d60).ecx(0).ends(End::Memory));
    let mut signalling = c(0x1d8d60).words(THIS, &[NAN; 4]);
    signalling.cpu.mxcsr = UNMASKED;
    all.push(signalling.ends(End::Simd));
}

fn contact_point_cases(all: &mut Vec<Case>) {
    let table = FREE + 0x700;
    let keyed: &[(u32, u32)] = &[(7, 1), (0x2001, 0x31), (0x2002, 0x82)];
    let bare: &[(u32, u32)] = &[(7, 1)];
    for (handle, a, b) in [
        (u32::MAX, keyed, keyed),
        (0x6000_0002, bare, bare),
        (0x8000_0002, &[], &[]),
        (0x0000_0002, keyed, bare),
    ] {
        let mut case = list(list(Case::new(0x1cf400), LIST_A, a), LIST_B, b)
            .words(0x51_e9cc, &[table])
            .words(table, &[10, 11, 12, 13])
            .args(&[
                handle,
                LIST_A,
                LIST_B,
                0xab,
                0x17,
                2.5f32.to_bits(),
                (-1.0f32).to_bits(),
                0x1234,
                0x5678,
            ]);
        case.cpu.eax = FREE;
        all.push(case);
    }
}

fn contact_array_cases(all: &mut Vec<Case>) {
    let c = Case::new;
    let data = FREE + 0x1000;
    let entries = FREE + 0x900;
    // A component of `len` records; its object is of `kind`.
    let component = |len: u32, capacity: u32, kind: u8| {
        let mut case = c(0x1d0400)
            .words(0x4e_0300, &[FREE + 0x800])
            .words(FREE + 0x844, &[entries])
            .bytes(entries + 12 + 3, &[kind])
            .words(THIS + 8, &[1])
            .words(THIS + 0x70, &[FREE + 0x600])
            .words(THIS + 0x88, &[data, len, capacity]);
        case = list(case, LIST_A, &[(0x2002, 2)]);
        let mut args = [3u32; 13];
        args[0] = THIS;
        args[7] = LIST_A;
        case.args(&args)
    };
    let record = |case: Case, i: u32, impulse: f32, flags: u8| {
        case.words(data + 0x48 * i + 8, &[u32::MAX])
            .floats(data + 0x48 * i + 0x30, &[impulse])
            .bytes(data + 0x48 * i + 0x44, &[flags, 1, 0])
    };
    let constructed = || pops(0, 0x24);
    let effect = || pops(0, 12);
    all.push(record(component(2, 8, 0), 2, 0.0, 0x20).stubs([constructed(), effect()]));
    all.push(record(component(2, 2, 0), 2, 0.0, 0).stubs([pops(0, 0), constructed()]));
    all.push(record(component(2, 0x8000_0001, 0), 2, 0.0, 0).stubs([pops(0, 0), constructed()]));

    let full = |len: u32, kind: u8, impulse: fn(u32) -> f32| {
        (0..len).fold(component(len, 40, kind), |case, i| {
            record(case, i, impulse(i), 0)
        })
    };
    for len in [28, 30, 32] {
        all.push(full(len, 0, |i| ((i * 7) % 29) as f32).stubs([pops(0, 8), constructed()]));
    }
    all.push(full(30, 1, |_| 1.0));
    all.push(full(30, 0, |_| f32::INFINITY));
    let mut signalling = full(30, 0, |_| 1.0).words(data + 0x30, &[NAN]);
    signalling.cpu.mxcsr = UNMASKED;
    all.push(signalling.ends(End::Simd));

    // Removal by key, both property values and the owner.
    let key = FREE + 0x300;
    let remove = |a: &[(u32, u32)], b: &[(u32, u32)], len: u32| {
        let mut case = list(list(c(0x1d05d0), LIST_A, a), LIST_B, b)
            .words(THIS + 0x88, &[data, len])
            .words(data, &[0x55])
            .words(data + 0x48, &[0x77])
            .words(data + 0x48 + 0x14, &[0x31])
            .bytes(data + 0x48 + 0x45, &[5, 6])
            .words(key, &[0x77])
            .args(&[THIS, key]);
        case.cpu.eax = LIST_A;
        case.ecx(LIST_B)
    };
    let owner: &[(u32, u32)] = &[(1, 0), (0x2001, 0x31), (0x2002, 6)];
    let other: &[(u32, u32)] = &[(1, 0), (0x2002, 5)];
    all.push(remove(owner, other, 2).stubs([pops(0, 8)]));
    all.push(remove(owner, other, 1));
    all.push(remove(&[], &[], 2));
    all.push(remove(owner, other, 0));

    let remove_at = |handle: u32, flags: u8, direction: u32| {
        let mut case = c(0x1d06c0)
            .words(IMPACTS, &[FREE + 0x800])
            .words(FREE + 0x844, &[entries])
            .words(THIS + 0x70, &[FREE + 0x600])
            .words(THIS + 0x88, &[data, 3])
            .words(data + 0x48 + 8, &[handle])
            .bytes(data + 0x48 + 0x44, &[flags, 2])
            .words(data + 0x90, &[9; 18])
            .args(&[THIS, 1]);
        case.cpu.eflags |= direction;
        case
    };
    all.push(remove_at(2, 0x20, 0).stubs([pops(0, 0), pops(0, 12)]));
    all.push(remove_at(u32::MAX, 0, 0));
    all.push(remove_at(u32::MAX, 0, 0x400));

    // Every contact of each shape key.
    let shapes = FREE + 0x400;
    let process = |keys: u32, len: u32, kind: u32, body: u32| {
        let mut case = c(0x1d0770)
            .words(
                THIS,
                &[0xaaaa, FREE + 0x500, FREE + 0x540, FREE + 0x580, 0xbbbb],
            )
            .words(FREE + 0x500, &[0xcccc])
            .words(FREE + 0x500 + 0x18, &[kind, 0, body])
            .words(FREE + 0x540, &[FREE + 0x560])
            .words(FREE + 0x560, &[0xdddd])
            .words(FREE + 0x580, &[FREE + 0x590])
            .words(FREE + 0x590, &[shapes, keys])
            .words(shapes + 0x20, &[0x77])
            .words(shapes + 0x30 + 0x20, &[0x55])
            .words(LIST_B + 0x88, &[data, len])
            .words(data, &[0x55])
            .words(data + 0x14, &[0x31])
            .bytes(data + 0x45, &[5, 6])
            .words(data + 0x48, &[0x77])
            .words(data + 0x48 + 0x14, &[0x31])
            .bytes(data + 0x48 + 0x45, &[5, 6])
            .args(&[LIST_B, 0x99, 0x31, 5, 6]);
        case.cpu.esi = THIS;
        case
    };
    let passed = || pops(0, 16);
    all.push(process(2, 2, 1, 0x1111).stubs([passed(), passed()]));
    all.push(process(2, 2, 1, 0xbbbb).stubs([passed(), passed()]));
    all.push(process(2, 2, 1, 0));
    all.push(process(2, 2, 2, 0x1111));
    all.push(process(2, 0, 1, 0x1111));
    all.push(process(0, 2, 1, 0x1111));
}

fn impact_cases(all: &mut Vec<Case>) {
    let pool = FREE + 0x800;
    let impacts = FREE + 0x900;
    let effects = FREE + 0x1100;
    // `live` impacts in the pool; the object holds `held`, the first
    // `strong` of them stronger than the new one.
    let impact = |index: u32, effect: u32, live: u32, held: u32, strong: u32| {
        let mut case = Case::new(0x1d5500)
            .words(THIS + 0x70, &[FREE + 0x600])
            .words(THIS + 0x20, &[effect])
            .words(IMPACTS, &[pool])
            .words(pool + 0x3c, &[live])
            .words(pool + 0x44, &[impacts])
            .words(OBJECT_IMPACTS, &[pool + 0x100])
            .words(pool + 0x144, &[effects])
            .words(effects, &[held << 16])
            .floats(impacts + 0xa0 + 4, &[9.0])
            .floats(impacts + 0x140 + 4, &[1.0])
            .words(STARTED, &[1])
            .args(&[THIS]);
        for i in 0..15 {
            case = case.words(effects + 4 + 4 * i, &[if i < strong { 1 } else { 2 }]);
        }
        case.cpu.xmm[0] = u128::from(5.0f32.to_bits()).to_le_bytes();
        case.ecx(index)
    };
    let released = || pops(0, 4);
    all.push(impact(0, u32::MAX, 3, 0, 0).bytes(FREE + 0x600 + 0x45, &[0]));
    all.push(impact(1, u32::MAX, 3, 0, 0).bytes(FREE + 0x600 + 96 + 0x45, &[1]));
    all.push(impact(u32::MAX, u32::MAX, 3, 0, 0));
    all.push(impact(u32::MAX, u32::MAX, 32, 0, 0).stubs([pops(u32::MAX, 0)]));
    all.push(impact(u32::MAX, u32::MAX, 32, 0, 0).stubs([pops(2, 0)]));
    for started in [0, 1] {
        all.push(
            impact(u32::MAX, u32::MAX, 32, 0, 0)
                .words(STARTED, &[started])
                .stubs([pops(1, 0), released()]),
        );
    }
    all.push(impact(u32::MAX, 0, 3, 3, 0));
    all.push(impact(u32::MAX, 0, 3, 15, 0));
    all.push(impact(u32::MAX, 0, 3, 15, 4).stubs([released()]));
    let mut signalling = impact(u32::MAX, 0, 3, 15, 4).words(impacts + 0xa0 + 4, &[NAN]);
    signalling.cpu.mxcsr = UNMASKED;
    all.push(signalling.ends(End::Simd));
}

/// The objects, tags and bodies the phantom material bodies walk. Object 1
/// is the component's, object 2 the one its body belongs to.
fn world(case: Case) -> Case {
    let objects = FREE + 0x900;
    case.words(0x4e_0300, &[FREE + 0x800])
        .words(FREE + 0x844, &[objects])
        .words(objects + 12 + 8, &[FREE + 0xa00])
        .words(objects + 24 + 8, &[FREE + 0xb00])
        .words(FREE + 0xa00, &[1])
        .words(FREE + 0xb00 + 0x3e4, &[u32::MAX])
        .words(0x4e_3b44, &[FREE + 0xf00])
        .words(FREE + 0xf00 + 16 + 8, &[FREE + 0xf80])
        .words(FREE + 0xf00 + 32 + 8, &[FREE + 0xfc0])
        .words(FREE + 0xf00 + 48 + 8, &[FREE + 0x1000])
        .words(FREE + 0xf80 + 0x38, &[2])
        .words(FREE + 0xfc0 + 0x24, &[3])
        .words(FREE + 0x1000 + 0x2c, &[FREE + 0x1100])
        .words(FREE + 0x1000 + 0x44, &[FREE + 0x1080])
        .words(FREE + 0x1080 + 8, &[0])
        .words(FREE + 0x1080 + 12 + 8, &[1])
        .words(FREE + 0x1100, &[0x100_0000])
        .words(BODIES, &[FREE + 0x1200])
        .words(FREE + 0x1244, &[FREE + 0x1300])
        .words(FREE + 0x1300 + 160 + 8, &[2])
        .words(THIS + 8, &[1])
}

const MATERIALS: u32 = FREE + 0x1500;
const RECORD: u32 = FREE + 0x1520;

fn phantom_material_cases(all: &mut Vec<Case>) {
    let present: &[(u32, u32)] = &[(3, 0), (0x2001, 1), (0x2002, 4)];
    let records = |case: Case, header: u32, len: u32, capacity: u32, count: u8, material: u8| {
        world(case)
            .words(THIS + 0x94, &[header])
            .words(MATERIALS, &[RECORD, len, capacity])
            .bytes(RECORD, &[0, 4, count, 9])
            .words(RECORD + 4, &[2])
            .bytes(RECORD + 8, &[material, 4, count, 9])
            .words(RECORD + 12, &[2])
    };
    let enter = |keys: &[(u32, u32)], own: u32, header, len, capacity, material: u32| {
        let mut case = list(
            records(Case::new(0x1d1e40), header, len, capacity, 1, 1),
            LIST_A,
            keys,
        )
        .args(&[THIS, 9, material]);
        case.cpu.eax = LIST_A;
        case.ecx(own)
    };
    let related = || pops(1, 0);
    all.push(enter(&[], 0, MATERIALS, 1, 4, 0));
    all.push(enter(present, 1, MATERIALS, 1, 4, 0));
    all.push(enter(present, 0, MATERIALS, 1, 4, 0).stubs([pops(0, 0)]));
    // A match, a mismatch that is appended, and a full list.
    all.push(enter(present, 0, MATERIALS, 1, 4, 0).stubs([related()]));
    for material in [0, 1] {
        all.push(enter(present, 0, MATERIALS, 0, 4, material).stubs([related()]));
    }
    all.push(enter(present, 0, MATERIALS, 1, 4, 1).stubs([related()]));
    all.push(enter(present, 0, MATERIALS, 1, 1, 1).stubs([related(), pops(0, 0)]));
    all.push(
        enter(present, 0, 0, 0, 0, 0)
            .words(FREE + 0x1600, &[RECORD, 7, 7])
            .stubs([
                related(),
                pops(FREE + 0x1600, 8),
                pops(0, 0).write(To::At(FREE + 0x1600), &[RECORD]),
            ]),
    );
    all.push(
        enter(present, 0, 0, 0, 0, 0)
            .stubs([related(), pops(0, 8)])
            .ends(End::Memory),
    );

    let leave = |keys: &[(u32, u32)], own: u32, header, len, capacity, count, material: u32| {
        let mut case = list(
            records(Case::new(0x1d2070), header, len, capacity, count, 0),
            LIST_A,
            keys,
        )
        .args(&[THIS, own, 9, material]);
        case.cpu.eax = LIST_A;
        case
    };
    let freed = || pops(0, 12);
    all.push(leave(&[], 0, MATERIALS, 1, 4, 1, 0));
    all.push(leave(present, 1, MATERIALS, 1, 4, 1, 0));
    all.push(leave(present, 0, 0, 0, 0, 1, 0));
    all.push(leave(present, 0, MATERIALS, 1, 4, 2, 0));
    all.push(leave(present, 0, MATERIALS, 1, 4, 1, 1));
    all.push(leave(present, 0, MATERIALS, 2, 4, 1, 0));
    all.push(leave(present, 0, MATERIALS, 0, 4, 1, 0).stubs([freed(), freed()]));
    all.push(leave(present, 0, MATERIALS, 0, 0x8000_0004, 1, 0).stubs([freed()]));
    all.push(leave(present, 0, MATERIALS, 1, 4, 1, 0).stubs([freed(), freed()]));
    all.push(
        leave(present, 0, MATERIALS, 1, 4, 1, 0)
            .words(FREE + 0xb00 + 0x3e4, &[1])
            .stubs([freed(), freed()]),
    );
}

fn body_cases(all: &mut Vec<Case>) {
    let c = Case::new;
    let held = FREE + 0x200;
    for answer in [0, 1] {
        let case = c(0x1d1870)
            .bytes(FREE + 0x10, &[0x5a])
            .args(&[FREE, 0x1234]);
        all.push(
            case.clone()
                .stubs([pops(answer, 0)])
                .stubs((answer == 0).then(|| pops(FREE + 0x10, 8).write_byte(To::Arg(0), 0x5a))),
        );
    }

    let body = FREE + 0x300;
    let listeners = FREE + 0x500;
    let clear = |properties: u32, refs: u32, capacity: u32| {
        let mut case = c(0x1d01c0)
            .words(THIS + 0x70, &[held, 1])
            .words(THIS + 0x7c, &[listeners, 2])
            .words(THIS + 0x98, &[LAST, LAST])
            .words(listeners + 8, &[LAST])
            .words(listeners + 12 + 8, &[OBJECT])
            .words(held + 0x40, &[body])
            .words(held + 0x48, &[FREE + 0x600, 0, capacity])
            .words(body, &[TABLE, refs << 16])
            .args(&[THIS]);
        let entries: &[(u32, u32)] = &[(9, 0), (0x2001, 1), (0x2002, 2)];
        case = list(case, body, &entries[..properties as usize]);
        case
    };
    let checked = |used: u32| pops(used, 0);
    let deleted = || pops(0, 4);
    let property = || pops(0, 8);
    let freed = || pops(0, 12);
    for used in [0, 1] {
        // A spent listener and two spent phantoms: the reference check, then
        // the delete when nothing else holds them.
        let spent = || {
            let mut stubs = vec![checked(used)];
            stubs.extend((used == 0).then(deleted));
            stubs
        };
        let [first, second] = [FREE + 0x700, FREE + 0x720];
        all.push(
            clear(3, 1, 4)
                .words(first, &[TABLE, 1 << 16])
                .words(second, &[TABLE, 1 << 16])
                .words(THIS + 0x98, &[first, second])
                .stubs(spent())
                .stubs([property(), property(), property(), property()])
                .stubs([deleted(), freed()])
                .stubs(spent())
                .stubs(spent()),
        );
    }
    // With neither property, both removals still run.
    all.push(
        clear(1, 2, 0x8000_0000)
            .words(THIS + 0x80, &[0])
            .words(THIS + 0x98, &[0, 0])
            .stubs([property(), property()]),
    );
    all.push(
        clear(0, 1, 0x8000_0000)
            .words(THIS + 0x80, &[0])
            .words(THIS + 0x98, &[OBJECT, OBJECT])
            .bytes(0x54_76f8, &[1])
            .words(0x54_771c, &[0x8070_0000])
            .stubs([property(), property()]),
    );
    all.push(
        c(0x1d01c0)
            .words(THIS + 0x74, &[0])
            .words(THIS + 0x80, &[0])
            .words(THIS + 0x98, &[0, 0])
            .args(&[THIS]),
    );

    // `tag 1` is the biped's definition, `tag 2` its model.
    let biped = |flags: u32, controller: u8, physics: u32, kind: u8, ragdoll: u32| {
        let mut case = world(c(0x1d6b80))
            .words(FREE + 0xa00 + 0x134, &[flags])
            .bytes(FREE + 0xa00 + 0x3dc, &[controller])
            .bytes(FREE + 0xa00 + 0x34b, &[kind])
            .words(FREE + 0xfc0 + 0x24, &[physics])
            .words(FREE + 0xf80 + 0x1f0, &[ragdoll]);
        case.cpu.edi = THIS;
        case
    };
    let asked = |answer| pops(answer, 0);
    let model = |built| pops(built, 16);
    let cleared = || pops(0, 4);
    let character = || pops(0, 28);
    all.push(biped(0x80_0000, 0, 3, 0, 0).stubs([character()]));
    for answer in [0, 1] {
        all.push(biped(0, 0, 3, 2, 0).stubs([asked(answer), character()]));
    }
    all.push(biped(0x80_0000, 3, u32::MAX, 1, 0).stubs([character()]));
    all.push(biped(0x80_0000, 3, 3, 0, 0).stubs([character()]));
    all.push(
        biped(0x80_0000, 3, 3, 0, 0x800)
            .words(THIS + 0x74, &[2])
            .stubs([model(1)]),
    );
    all.push(
        biped(0x80_0000, 3, 3, 1, 0)
            .words(THIS + 0x74, &[0])
            .stubs([model(0), cleared(), character()]),
    );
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
    math_cases(&mut all);
    contact_point_cases(&mut all);
    contact_array_cases(&mut all);
    impact_cases(&mut all);
    phantom_material_cases(&mut all);
    body_cases(&mut all);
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
fn each_havok_component_state_method_matches_the_original_at_every_call_and_exit() {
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
        let result = Runner { max_transfers: 512 }.run_from(&mut cpu, &mut ctx, start);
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
        BTreeSet::from([End::Returns, End::Memory, End::Protection, End::Simd])
    );
}
