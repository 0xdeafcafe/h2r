use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use super::*;
use ir::interp::{Exit, Flow, MemFault, Memory};
use lifted::code::StepError;
use lifted::image::Image;
use runtime::{
    Guest, Runner, Runtime, events::GuestException, guest::Permissions, runner::HARNESS_EXIT,
};

const SP: u32 = 0x61_f000;
const DATA: std::ops::Range<u32> = 0x61_0000..0x62_0000;
/// The image's constants and globals the bodies use.
const IMAGE: std::ops::Range<u32> = 0x41_0000..0x49_0000;

const THIS: u32 = 0x61_2000;
const BODY_A: u32 = 0x61_2400;
const BODY_B: u32 = 0x61_2800;
const INPUT: u32 = 0x61_2c00;
const COLLECTOR: u32 = 0x61_3000;
const EXTRA: u32 = 0x61_3400;
const SHAPE: u32 = 0x61_3800;
const XFORM: u32 = 0x61_3c00;
const DISPATCHER: u32 = 0x61_4000;
const FILTER: u32 = 0x61_4c00;
const AGENT: u32 = 0x61_5000;
const CHILD: u32 = 0x61_5200;
const MADE: u32 = 0x61_5400;
const ARRAY: u32 = 0x61_5600;
const KEYS: u32 = 0x61_5a00;
const HEAP: u32 = 0x61_6000;
const BUMP: u32 = 0x61_6400;
const GROWN: u32 = 0x61_6800;
const STREAM: u32 = 0x61_7000;
const FS: u32 = 0x61_7800;
const MGR: u32 = 0x61_7a00;
/// Retail's static empty agent, which `0x301a40` returns.
const EMPTY: u32 = 0x0048_05a4;
const VTABLE: u32 = 0x61_8000;

/// One stub per vtable slot, then the child factory.
const VIRTUAL: u32 = 0x70_0000;
const SLOTS: u32 = 14;
const CREATE: u32 = VIRTUAL + 0x200;

/// The pages of the ports, resumes and callees: the runner only enters
/// executable pages.
const CODE: &[(u32, u32)] = &[
    (0x0018_3000, 0x2000),
    (0x001c_e000, 0x1000),
    (0x002d_7000, 0x9000),
    (0x002e_6000, 0x7000),
    (0x0030_1000, 0x1000),
    (VIRTUAL, 0x1000),
];

/// The callees outside this module and the argument bytes each pops.
const EXTERNAL: &[(u32, u32)] = &[
    (0x0018_3d90, 0),
    (0x0018_3e20, 0),
    (0x0018_3e30, 4),
    (0x001c_e2e0, 4),
    (0x002d_7240, 4),
    (0x002d_9160, 0),
    (0x002d_91d0, 0),
    (0x002d_a4d0, 8),
    (0x002d_a730, 8),
    (0x002d_ef90, 4),
    (0x002e_9480, 0),
    (0x002e_96a0, 16),
    (0x0030_1a40, 0),
];

#[test]
fn ports_are_sorted_and_resumes_lie_inside_their_bodies() {
    assert_eq!(PORTS.len(), 50);
    assert!(PORTS.windows(2).all(|p| p[0].entry < p[1].entry));
    assert_eq!(PORTS.iter().map(|p| p.len).sum::<usize>(), 11_302);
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
}

/// Every slot of each stored vtable is a kept target.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn stored_tables_match_the_image() {
    let image = Image::require();
    for &(table, slots) in TABLES {
        for (i, &slot) in slots.iter().enumerate() {
            let at = table + 4 * i as u32;
            let bytes = image.xbe.bytes_at(at, 4).unwrap();
            assert_eq!(
                u32::from_le_bytes(bytes.try_into().unwrap()),
                slot,
                "{at:#x}"
            );
        }
    }
}

/// What the callees answer.
#[derive(Clone, Copy, Debug, Default)]
struct Scene {
    /// Queries report a hit to their collector.
    hit: bool,
    /// The shape filter and the timers say yes.
    allow: bool,
    /// The factory makes an agent rather than returning null.
    make: bool,
    /// Profiling records have room.
    stream: bool,
    /// Edit the tree agent's pairs where they stand.
    in_place: bool,
    /// The hull agent has a child agent, and arrays have entries.
    child: bool,
    /// Arrays are full, and temporaries own their storage.
    full: bool,
    /// Leave the initial reserve short to exercise the caller's growth path.
    short_reserve: bool,
    /// The agent must release its old pair buffer before reallocating.
    owned_pairs: bool,
    /// Keys the tree query returns.
    keys: &'static [u32],
}

const SCENES: &[Scene] = &[
    scene(true, true, true, false, false, true, false, &[1, 3, 5]),
    scene(false, true, true, true, false, false, false, &[5, 3, 1]),
    scene(true, false, false, true, false, true, true, &[4, 1]),
    scene(false, false, true, false, true, true, false, &[3, 4, 6]),
    scene(
        true,
        true,
        true,
        true,
        true,
        true,
        true,
        &[1, 2, 3, 4, 5, 6, 7],
    ),
    scene(false, true, false, false, true, false, false, &[]),
    scene(true, true, true, false, false, false, true, &[9]),
    scene(false, true, true, true, true, true, false, &[2, 1]),
];

#[allow(clippy::too_many_arguments)]
const fn scene(
    hit: bool,
    allow: bool,
    make: bool,
    stream: bool,
    in_place: bool,
    child: bool,
    full: bool,
    keys: &'static [u32],
) -> Scene {
    Scene {
        hit,
        allow,
        make,
        stream,
        in_place,
        child,
        full,
        short_reserve: false,
        owned_pairs: false,
        keys,
    }
}

/// MXCSR with one more exception unmasked (invalid, denormal, overflow,
/// underflow), and the float that raises it wherever the world holds one.
const UNMASKED: &[(u32, u32)] = &[
    (0x1f00, 0x7f80_0001),
    (0x1e80, 0x0000_0001),
    (0x1b80, 0x7f7f_ffff),
    (0x1780, 0x0080_0001),
];

#[derive(Clone)]
struct Case {
    entry: u32,
    ecx: u32,
    args: [u32; 5],
    scene: Scene,
    seed: usize,
    mxcsr: u32,
    /// Nonzero: the word every float of the world holds.
    poison: u32,
}

/// The arguments a well-formed caller passes.
fn base(entry: u32) -> Case {
    let args = match entry {
        0x002e_6d70 | 0x002e_8a40 | 0x002e_c680 | 0x002e_90f0 => [BODY_A, BODY_B, INPUT, MGR, 0],
        0x002e_9d90 => [BODY_A, BODY_B, INPUT, CREATE, 0],
        0x002e_9360 => [KEYS, 0, 5, 0, 0],
        0x002e_93e0 => [3, 0, 0, 0, 0],
        0x002e_95d0 => [MGR, 0, 0, 0, 0],
        0x002e_90a0 => [1, 0, 0, 0, 0],
        0x002e_7d80 => [XFORM, 0, 0, 0, 0],
        0x002e_9140 | 0x002e_91c0 => [BODY_A, BODY_B, INPUT, EXTRA, 0],
        _ => [BODY_A, BODY_B, INPUT, COLLECTOR, EXTRA],
    };
    Case {
        entry,
        ecx: THIS,
        args,
        scene: SCENES[0],
        seed: 0,
        mxcsr: 0x1f80,
        poison: 0,
    }
}

/// Which array layout `THIS` holds for an entry.
fn agent_fields(entry: u32, s: Scene) -> Vec<(u32, u32)> {
    let capacity = if s.owned_pairs { 0 } else { 0x8000_0000 } | if s.full { 2 } else { 4 };
    let bv = matches!(
        entry,
        0x002e_6d40 | 0x002e_6e90 | 0x002e_7030 | 0x002e_7370 | 0x002e_7670 | 0x002e_77d0
    ) || matches!(
        entry,
        0x002e_7910 | 0x002e_7970 | 0x002e_79d0 | 0x002e_7a30 | 0x002e_7bb0
    );
    let tree = matches!(
        entry,
        0x002e_90b0 | 0x002e_9210 | 0x002e_9d90 | 0x002e_a530 | 0x002e_a830 | 0x002e_ab70
    ) || matches!(entry, 0x002e_b170 | 0x002e_b230 | 0x002e_b3f0);
    if bv {
        return vec![
            (THIS + 0x0c, AGENT),
            (THIS + 0x10, if s.child { CHILD } else { 0 }),
        ];
    }
    let mut out = vec![
        (THIS + 0x0c, ARRAY),
        (THIS + 0x10, if s.child { 2 } else { 0 }),
        (THIS + 0x14, capacity),
    ];
    if tree {
        let second = if s.full { EMPTY } else { CHILD };
        for (i, (key, agent)) in [(1, AGENT), (4, second)].into_iter().enumerate() {
            let at = ARRAY + 12 * i as u32;
            out.extend([(at, key), (at + 4, 0), (at + 8, agent)]);
        }
    } else {
        // Sphere queries read the first word as a sphere index.
        let first = u32::from(!matches!(entry, 0x002e_c3d0 | 0x002e_cb40));
        let first = if matches!(entry, 0x002e_7dc0 | 0x002e_7f30 | 0x002e_8240 | 0x002e_8560) {
            0
        } else {
            first
        };
        out.extend([
            (ARRAY, first),
            (ARRAY + 4, AGENT),
            (ARRAY + 8, first + 1),
            (ARRAY + 12, CHILD),
        ]);
    }
    out
}

/// Small floats in every word, then the fields that hold pointers.
fn world(entry: u32, n: usize, poison: u32, s: Scene) -> Vec<(u32, u32)> {
    let mut seed = 0x9e37_79b9u32.wrapping_mul(n as u32 + 1);
    let mut next = move || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let value = 0.05 + (seed >> 24) as f32 / 128.0;
        if seed & 0x10_0000 != 0 { -value } else { value }
    };
    let mut out: Vec<(u32, u32)> = (THIS..FS)
        .step_by(4)
        .map(|at| {
            let value = next().to_bits();
            (at, if poison == 0 { value } else { poison })
        })
        .collect();
    for object in [
        THIS, AGENT, CHILD, MADE, MGR, EMPTY, HEAP, FILTER, COLLECTOR, EXTRA, SHAPE,
    ] {
        out.push((object, VTABLE));
    }
    for i in 0..SLOTS {
        out.push((VTABLE + 4 * i, VIRTUAL + 16 * i));
    }
    for body in [BODY_A, BODY_B] {
        out.extend([(body, SHAPE), (body + 4, MGR), (body + 8, XFORM)]);
    }
    out.extend([
        (SHAPE + 0x0c, SHAPE),
        (SHAPE + 0x10, SHAPE),
        (INPUT, DISPATCHER),
        (INPUT + 4, FILTER),
        (DISPATCHER + 0x18c + 4 * 33, CREATE),
        (COLLECTOR + 4, 0),
        (COLLECTOR + 8, 0),
        (EXTRA + 4, 0),
        (THIS + 8, MGR),
        (FS, 0x1234_5678),
        (HEAP + 8, BUMP),
        (HEAP + 0x0c, 0x200),
        (0x0048_0118, HEAP),
        (0x0048_0154, STREAM),
        (0x0048_0158, if s.stream { STREAM + 0x400 } else { STREAM }),
        (0x0048_0398, u32::from(s.in_place)),
    ]);
    for (i, key) in [5u32, 2, 9, 2, 0, 7].into_iter().enumerate() {
        out.push((KEYS + 4 * i as u32, key.wrapping_mul(n as u32 + 1)));
    }
    if entry == 0x002e_8a40 {
        // A list shape: its child count, then 16 bytes a child.
        out.push((
            SHAPE + 0x0c,
            if s.full {
                6
            } else if s.child {
                3
            } else {
                0
            },
        ));
    }
    out.extend(agent_fields(entry, s));
    out
}

fn cases() -> Vec<Case> {
    let mut out = Vec::new();
    for port in PORTS {
        for (seed, &scene) in SCENES.iter().enumerate() {
            out.push(Case {
                scene,
                seed,
                ..base(port.entry)
            });
        }
        // Inexact results trap, naming the first instruction that rounds.
        out.push(Case {
            mxcsr: 0x0f80,
            ..base(port.entry)
        });
    }
    for port in PORTS {
        for seed in [0, 4] {
            out.extend(UNMASKED.iter().map(|&(mxcsr, poison)| Case {
                scene: SCENES[seed],
                seed,
                mxcsr,
                poison,
                ..base(port.entry)
            }));
        }
    }
    // Six children, but reserve leaves the four inline slots intact.
    // The fifth insertion must grow and copy the first four entries.
    for entry in [0x002e_8a40, 0x002e_c680] {
        out.push(Case {
            scene: Scene {
                short_reserve: true,
                full: true,
                make: true,
                allow: true,
                ..Scene::default()
            },
            ..base(entry)
        });
    }
    // Merge [2] into [1, 4]. The filter rejects 2 while 4 is still
    // pending. The merge must drop the remaining old agent afterwards.
    out.push(Case {
        scene: Scene {
            child: true,
            short_reserve: true,
            keys: &[2],
            ..Scene::default()
        },
        ..base(0x002e_9d90)
    });
    // Release and replace a full, owned pair array after the merge.
    out.push(Case {
        scene: Scene {
            owned_pairs: true,
            full: true,
            child: true,
            allow: true,
            make: true,
            keys: &[1, 2, 4],
            ..Scene::default()
        },
        ..base(0x002e_9d90)
    });
    // A pair array too large for the LIFO allocator.
    out.push(Case {
        args: [0x100, 0, 0, 0, 0],
        ..base(0x002e_93e0)
    });
    out
}

/// Each pointer the caller supplies, four bytes off and unmapped.
fn spoiled_cases() -> Vec<Case> {
    let mut out = Vec::new();
    let spoil: [fn(u32) -> u32; 2] = [|v| v + 4, |_| 0xf000_0000];
    for port in PORTS {
        for spoil in spoil {
            let case = base(port.entry);
            out.push(Case {
                ecx: spoil(case.ecx),
                ..case.clone()
            });
            for i in (0..5).filter(|&i| DATA.contains(&case.args[i])) {
                let mut c = case.clone();
                c.args[i] = spoil(c.args[i]);
                out.push(c);
            }
        }
    }
    out
}

/// What a callee sees.
type Seen = (u32, [u32; 8], u32, [u32; 4]);

fn seen(target: u32, c: &CpuAbi, mem: &dyn Words) -> Seen {
    (
        target,
        [c.eax, c.ecx, c.edx, c.ebx, c.esp, c.ebp, c.esi, c.edi],
        c.eflags & c.eflags_defined,
        std::array::from_fn(|i| mem.r(c.esp.wrapping_add(4 * i as u32))),
    )
}

/// Match the runner's RW data and zero-filled RX pages. Flat RAM would
/// let the original follow a null pointer or overwrite a code page.
struct Mapped<'a>(&'a mut ir::interp::FlatMemory);

impl Mapped<'_> {
    fn data(addr: u32, len: usize) -> bool {
        [IMAGE, DATA]
            .iter()
            .any(|r| addr >= r.start && u64::from(addr) + len as u64 <= u64::from(r.end))
    }
}

impl Memory for Mapped<'_> {
    fn read(&mut self, addr: u32, buf: &mut [u8]) -> Result<(), MemFault> {
        if Self::data(addr, buf.len()) {
            self.0.read(addr, buf)
        } else if CODE.iter().any(|&(start, len)| {
            addr >= start && u64::from(addr) + buf.len() as u64 <= u64::from(start + len)
        }) {
            buf.fill(0);
            Ok(())
        } else {
            Err(MemFault { addr, write: false })
        }
    }

    fn write(&mut self, addr: u32, data: &[u8]) -> Result<(), MemFault> {
        if Self::data(addr, data.len()) {
            self.0.write(addr, data)
        } else {
            Err(MemFault { addr, write: true })
        }
    }
}

/// The memory a stand-in writes, in either machine.
trait Words {
    fn r(&self, a: u32) -> u32;
    fn w(&mut self, a: u32, v: u32);
    fn b(&self, a: u32) -> u8 {
        (self.r(a & !3) >> (8 * (a & 3))) as u8
    }
    fn set_b(&mut self, a: u32, v: u8) {
        let shift = 8 * (a & 3);
        let word = self.r(a & !3) & !(0xff << shift);
        self.w(a & !3, word | u32::from(v) << shift);
    }
}

impl Words for Guest {
    fn r(&self, a: u32) -> u32 {
        self.u32(a).unwrap_or(0)
    }
    fn w(&mut self, a: u32, v: u32) {
        if DATA.contains(&a) {
            self.set_u32(a, v).unwrap();
        }
    }
}

impl Words for ir::interp::FlatMemory {
    fn r(&self, a: u32) -> u32 {
        self.bytes
            .get(a as usize..a as usize + 4)
            .map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap()))
    }
    fn w(&mut self, a: u32, v: u32) {
        if DATA.contains(&a) {
            assert!(self.load(a, &v.to_le_bytes()));
        }
    }
}

/// `hkArray` reallocation: the elements move, then the data pointer and the
/// capacity change.
fn grow(mem: &mut dyn Words, array: u32, capacity: u32, size: u32) {
    let old = mem.r(array);
    let words = mem.r(array.wrapping_add(4)).wrapping_mul(size) / 4;
    for i in 0..words.min(0x80) {
        let value = mem.r(old.wrapping_add(4 * i));
        mem.w(GROWN + 4 * i, value);
    }
    mem.w(array, GROWN);
    mem.w(array.wrapping_add(8), capacity);
}

const CONSTRUCT_PAIRS: u32 = 0x002e_93e0;

/// The stand-in callees. Returns the argument bytes the call pops.
fn callee(target: u32, c: &mut CpuAbi, mem: &mut dyn Words, s: Scene) -> u32 {
    let args: [u32; 4] = std::array::from_fn(|i| mem.r(c.esp.wrapping_add(4 + 4 * i as u32)));
    let this = c.ecx;
    let mut eax = 2;
    let mut pop = EXTERNAL.iter().find(|x| x.0 == target).map_or(0, |x| x.1);
    if target == CREATE {
        eax = if s.make { MADE } else { 0 };
    } else if (VIRTUAL..VIRTUAL + 16 * SLOTS).contains(&target) {
        match (target - VIRTUAL) / 16 {
            // A deleting destructor, or the filter's six arguments.
            0 if args[0] == 1 => pop = 4,
            0 => {
                let word = mem.r(args[0]) & !0xff | u32::from(s.allow);
                mem.w(args[0], word);
                (eax, pop) = (args[0], 0x18);
            }
            slot @ 1..=3 => {
                pop = if slot == 3 { 0x14 } else { 0x10 };
                let flag = args[3].wrapping_add(if slot == 3 { 8 } else { 4 });
                if s.hit && DATA.contains(&args[3]) {
                    mem.w(flag, mem.r(flag) | 1);
                }
            }
            4 if this == HEAP => (eax, pop) = (GROWN, 8),
            4 => pop = 0x10,
            // `getType`, a cleanup, or the heap's free.
            5 => (eax, pop) = (1, if this == HEAP { 0x0c } else { 0 }),
            6 | 7 => pop = 0x0c,
            9 => (eax, pop) = (GROWN, 4),
            10 => eax = if s.short_reserve { 6 } else { 3 },
            11 => eax = 1,
            // A tree query fills an array; `getNextKey` takes a key.
            12 if args[0] >= DATA.start => {
                let data = mem.r(args[1]);
                for (i, &key) in s.keys.iter().enumerate() {
                    mem.w(data.wrapping_add(4 * i as u32), key);
                }
                mem.w(args[1].wrapping_add(4), s.keys.len() as u32);
                pop = 8;
            }
            12 => (eax, pop) = (args[0].wrapping_add(1), 4),
            13 => (eax, pop) = (SHAPE, 8),
            _ => {}
        }
    } else {
        match target {
            0x0018_3d90 => eax = mem.r(this.wrapping_add(0x0c)),
            // A scoped timer's flag: read it, or set it.
            0x0018_3e20 => eax = u32::from(mem.b(this) != 0),
            0x0018_3e30 => {
                mem.set_b(this, args[0] as u8);
                eax = this;
            }
            // Copies the collector's early-out byte to the caller's.
            0x001c_e2e0 => {
                let early_out = mem.b(this.wrapping_add(4));
                mem.set_b(args[0], early_out);
                eax = args[0];
            }
            0x0030_1a40 => eax = EMPTY,
            0x002d_9160 if s.short_reserve && args[2] == 8 => {}
            0x002d_9160 => grow(mem, args[0], args[1], args[2]),
            CONSTRUCT_PAIRS => {
                // A zero-capacity temporary. The caller must reserve
                // space for the query results before the merge.
                for (offset, value) in [(0, 0), (4, 0), (8, 0x8000_0000), (12, 0), (16, 0)] {
                    mem.w(this + offset, value);
                }
                (eax, pop) = (this, 4);
            }
            0x002d_91d0 => {
                let count = mem.r(args[0].wrapping_add(4));
                grow(mem, args[0], count.wrapping_mul(2).max(1), args[1]);
            }
            0x002d_ef90 => {
                // Retail stores `0x455418`; the test's table keeps the
                // calls made through it on stand-ins.
                mem.w(this, VTABLE);
                // One reference. The size word is the caller's leftover:
                // its top bit is what has the caller drop the array.
                let size = if s.full { 0x8001 } else { 1 };
                mem.w(this.wrapping_add(4), 1 << 16 | size);
                mem.w(this.wrapping_add(8), 0);
                mem.w(this.wrapping_add(0x0c), args[0]);
                eax = this;
            }
            _ => {}
        }
    }
    c.eax = eax;
    c.ecx = 0xdddd;
    c.edx = 0xeeee;
    c.eflags = 0x246;
    pop
}

#[derive(Default)]
struct Ran {
    executed: BTreeSet<u32>,
    finished: usize,
    protection: usize,
    numeric: usize,
    other: usize,
}

/// Run each case through the ports and the lifted original, and compare.
fn compare(cases: &[Case]) -> Ran {
    let image = Image::require();
    let mut code = image.original();
    let mut pristine = image.ram.clone();
    if pristine.bytes.len() < DATA.end as usize {
        pristine.bytes.resize(DATA.end as usize, 0);
    }
    pristine.bytes[DATA.start as usize..DATA.end as usize].fill(0);
    let bytes = |a: u32, n: usize| image.xbe.bytes_at(a, n).ok();
    let externals: Vec<u32> = EXTERNAL
        .iter()
        .map(|x| x.0)
        .chain((0..SLOTS).map(|i| VIRTUAL + 16 * i))
        .chain([CREATE])
        .collect();
    let mut ran = Ran::default();
    let mut ram = pristine.clone();
    let written = IMAGE.start as usize..DATA.end as usize;
    for (n, case) in cases.iter().enumerate() {
        let label = format!(
            "case {n} {:#x} scene {:?} ecx {:#x} args {:x?} mxcsr {:#x} poison {:#x}",
            case.entry, case.scene, case.ecx, case.args, case.mxcsr, case.poison
        );
        let s = case.scene;
        ram.bytes[written.clone()].copy_from_slice(&pristine.bytes[written.clone()]);
        let stack = [(SP, HARNESS_EXIT)].into_iter().chain(
            case.args
                .iter()
                .enumerate()
                .map(|(i, &v)| (SP + 4 + 4 * i as u32, v)),
        );
        for (a, v) in world(case.entry, case.seed, case.poison, s)
            .into_iter()
            .chain(stack)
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
        // The real temporary constructor always reserves exactly the
        // requested count. Only the short-reserve merge substitutes it,
        // identically in both machines, to exercise the caller's recheck.
        let mut externals = externals.clone();
        if case.entry == 0x002e_9d90 && s.short_reserve {
            externals.push(CONSTRUCT_PAIRS);
        }
        install(
            &mut dispatch,
            bytes,
            entries().filter(|pc| !externals.contains(pc)),
        )
        .unwrap();
        let calls = Arc::new(Mutex::new(Vec::<Seen>::new()));
        for &target in &externals {
            let calls = calls.clone();
            dispatch.register_override(target, "test callee", move |c, ctx, _| {
                let mut m = ctx.memory();
                calls.lock().unwrap().push(seen(target, c, &*m));
                let pop = callee(target, c, &mut *m, s);
                m.ret(c, pop)
            });
        }

        let rt = Runtime::new(mem, dispatch);
        let mut ctx = ExecCtx::new(rt.clone(), 1);
        let mut cpu = CpuAbi {
            eip: case.entry,
            esp: SP,
            eax: 1,
            ecx: case.ecx,
            edx: 3,
            ebx: 4,
            ebp: 0x6666,
            esi: 5,
            edi: 6,
            fs_base: FS,
            eflags: 0x246,
            eflags_defined: 0x8d5,
            mxcsr: case.mxcsr,
            ..CpuAbi::default()
        };
        cpu.x87.control = 0x027f;
        cpu.x87.tag = 0xffff;
        for (i, register) in cpu.xmm.iter_mut().enumerate() {
            *register = [0x3f, i as u8, 0x80, 0x3f].repeat(4).try_into().unwrap();
        }

        let mut oracle = lifted::cpu::to_interp(&cpu);
        let mut expected_calls = Vec::new();
        let mut steps = 0;
        // A fresh runtime's counter moves by its minimum step each read.
        let mut reads = 0;
        let ended = loop {
            steps += 1;
            assert!(steps < 200_000, "{label}: the original runs on");
            ran.executed.insert(oracle.eip);
            let at = oracle.eip as usize;
            if ram.bytes.get(at..at + 2) == Some(&[0x0f, 0x31]) {
                reads += 1;
                oracle.tsc = reads * runtime::tsc::TSC_MIN_STEP;
            }
            let flow = match lifted::code::step(&mut code, &mut oracle, &mut Mapped(&mut ram)) {
                Ok(flow) => flow,
                Err(error) => break Err(error),
            };
            let target = match flow {
                Flow::Return {
                    target: HARNESS_EXIT,
                } => break Ok(()),
                Flow::Call { target, .. } => target,
                _ => oracle.eip,
            };
            // A call inside the module runs on in the interpreter.
            if !externals.contains(&target) {
                continue;
            }
            let mut c = lifted::cpu::from_interp(&oracle);
            expected_calls.push(seen(target, &c, &ram));
            let back = ram.r(c.esp);
            let pop = callee(target, &mut c, &mut ram, s);
            c.eip = back;
            c.esp = c.esp.wrapping_add(4 + pop);
            oracle = lifted::cpu::to_interp(&c);
            if back == HARNESS_EXIT {
                break Ok(());
            }
        };

        let result = Runner {
            max_transfers: 100_000,
        }
        .run(&mut cpu, &mut ctx, case.entry);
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
                fault: fault @ (ir::Fault::GeneralProtection | ir::Fault::SimdException),
                ..
            })) => {
                let expected = if fault == ir::Fault::GeneralProtection {
                    ran.protection += 1;
                    GuestException::GeneralProtection
                } else {
                    ran.numeric += 1;
                    GuestException::SimdException
                };
                assert!(
                    matches!(event, Some(Event::GuestException {
                        pc: at,
                        saved_eip,
                        exception,
                        ..
                    }) if *at == pc && *saved_eip == pc && *exception == expected),
                    "{label}: {expected:?} at {pc:#x}, got {event:?}"
                );
            }
            Err(StepError::Exit(Exit::Memory { fault, .. })) => {
                let access = if fault.write {
                    runtime::guest::Access::Write
                } else {
                    runtime::guest::Access::Read
                };
                assert!(
                    matches!(event, Some(Event::MemoryFault { fault: got, .. })
                        if got.addr == fault.addr && got.access == access),
                    "{label}: {fault:?}, got {event:?}"
                );
                ran.other += 1;
            }
            Err(StepError::NoCode(pc)) => {
                assert!(
                    matches!(event, Some(Event::UnsupportedTarget { target, .. }) if *target == pc),
                    "{label}: missing target {pc:#x}, got {event:?}"
                );
                ran.other += 1;
            }
            Err(error) => panic!("{label}: {error}, got {event:?}"),
        }
        // Faulted or not, the state and every write up to there match.
        assert_eq!(*calls.lock().unwrap(), expected_calls, "{label}");
        let mut expected = lifted::cpu::from_interp(&oracle);
        expected.eip = cpu.eip;
        assert_eq!(cpu, expected, "{label}");
        for range in [IMAGE, DATA] {
            let mut after = vec![0; (range.end - range.start) as usize];
            rt.memory().read_bytes(range.start, &mut after, 1).unwrap();
            let original = &ram.bytes[range.start as usize..range.end as usize];
            if let Some(i) = (0..after.len()).find(|&i| after[i] != original[i]) {
                panic!("{label}: memory differs at {:#x}", range.start + i as u32);
            }
        }
    }
    eprintln!(
        "{} comparisons: {} returned, {} #GP, {} numeric, {} other faults",
        cases.len(),
        ran.finished,
        ran.protection,
        ran.numeric,
        ran.other
    );
    ran
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn each_agent_method_matches_the_original() {
    let ran = compare(&cases());
    assert!(ran.finished > 0 && ran.numeric > 0);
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
fn each_agent_method_faults_as_the_original_on_a_spoiled_pointer() {
    let ran = compare(&spoiled_cases());
    assert!(ran.protection > 0 && ran.other > 0);
}
