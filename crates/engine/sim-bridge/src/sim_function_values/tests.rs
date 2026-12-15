//! The function values' typed entries against their lifted bodies, each
//! run alone over seeded worlds: `108d90`, `ba8c0`, `bab40` and `be8e0`.
//! Every callee (`bab40`'s own address too, as its parent call) is a
//! seeded stub on both sides whose answer (`eax`, `xmm0`) and writes
//! (through the pointers it is given) are a function of the seed, the
//! call's index and what it reads; each call is logged with its target,
//! its `esp`, the registers it reads ([`spec`]), its stack arguments and
//! `xmm5` where it reads it. The two sides must leave the same log, the
//! same answer (`al`, or all of `eax`), the same bytes popped, the same
//! `xmm0` low lane where the entry leaves one, the same `ecx` where it
//! answers one (`bab40`), and the same watched memory;
//! the lifted body must leave the x87 stack, control word and MXCSR
//! controls as it found them.
//!
//! Needs the base XBE (`lifted::image`); each test passes without it.

use super::*;
use crate::lifted_diff::{Rng, STACK, Writes, put};
use guest_layout::entry::{EntryFn, testing};
use guest_layout::memory::GuestMemory;
use guest_layout::testing::FakeGuest;
use engine::sim_objects::functions::library;
use guest_layout::entry::Ret;
use sim_objects::functions::evaluator::Decline;
use sim_objects::functions::native::{self, NativeFunction, NativeFunctions};
use std::sync::Arc;
use ir::interp::{Cpu, Memory};
use lifted::Code;
use lifted::code::step;
use lifted::image::Image;
use runtime::exec::HARNESS_EXIT;

const EAX: u8 = 1;
const ECX: u8 = 2;
const EDX: u8 = 4;
const EBX: u8 = 8;
const ESI: u8 = 16;
const EDI: u8 = 32;
const ALL: u8 = EAX | ECX | EDX | EBX | ESI | EDI;

const STEPS: u32 = 400_000;

/// `108d90`'s level handlers: stubs at addresses no code runs.
const HANDLERS: [u32; 3] = [0x0060_f000, 0x0060_f040, 0x0060_f080];

/// The pool: the objects array, its data, the body, the tag entries and
/// the definition (tag index 3).
const ARRAY: u32 = 0x0060_0000;
const DATA: u32 = 0x0060_0100;
const BODY: u32 = 0x0060_1000;
const TAGS: u32 = 0x0060_2000;
const DEFINITION: u32 = 0x0060_2800;
const DEF_TAG: u32 = 0xe123_0003;
const OBJECT: u32 = 0xe200_0001;

/// What a callee reads: its stack arguments, the bytes it pops, the
/// registers (`eax`, `ecx`, `edx`, `ebx`, `esi`, `edi` bits) and whether
/// `xmm5`.
fn spec(target: u32) -> (usize, u32, u8, bool) {
    match target {
        addr::IMPORT => (2, 8, EBX | ESI | EDI, false),
        addr::OVERRIDE => (3, 12, EAX | ECX | EDX | EBX | ESI, false),
        addr::FUNCTION => (2, 8, EAX | EDI, false),
        addr::VALUE => (3, 12, 0, false),
        addr::EVALUATE => (2, 8, EAX | EBX | ESI | EDI, false),
        addr::INTERPOLATE_RGB => (0, 0, EAX | ECX | EBX | ESI | EDI, true),
        t if HANDLERS.contains(&t) => (4, 16, ALL, false),
        t => panic!("function values: no stub for callee {t:#x}"),
    }
}

/// One callee call as compared.
#[derive(Debug, PartialEq, Eq)]
struct Call {
    target: u32,
    esp: u32,
    regs: Vec<u32>,
    args: Vec<u32>,
    xmm5: Option<u32>,
}

fn masked(r: &[u32; 6], mask: u8) -> Vec<u32> {
    (0..6).filter(|k| (mask >> k) & 1 != 0).map(|k| r[k]).collect()
}

/// The floats a callee answers: zero of each sign, inside and outside
/// `[0, 1]`, negative, and a NaN.
const FLOATS: [u32; 11] = [
    0x0000_0000,
    0x8000_0000,
    0x3e80_0000,
    0x3f00_0000,
    0x3f80_0000,
    0x3fc0_0000,
    0x4000_0000,
    0xbf80_0000,
    0xbf00_0000,
    0x4040_0000,
    0x7fc0_0000,
];

fn fl(k: u32) -> u32 {
    FLOATS[(k % FLOATS.len() as u32) as usize]
}

/// A callee's `eax`, `xmm0` low lane and writes, from the seed, the call's
/// index, what it reads and its full registers (`r`, for the pointers).
fn answer(seed: u64, n: usize, c: &Call, r: &[u32; 6]) -> (u32, u32, Vec<(u32, Vec<u8>)>) {
    let mut h = (seed ^ u64::from(c.target)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    for w in c.regs.iter().chain(&c.args).chain(c.xmm5.as_slice()) {
        h = (h ^ u64::from(*w)).wrapping_mul(0x0100_0000_01b3).rotate_left(7);
    }
    h = (h ^ n as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    let v = (h >> 24) as u32;
    let word = |at: u32, x: u32| (at, x.to_le_bytes().to_vec());
    let byte = |at: u32, x: u8| (at, vec![x]);
    let al = |v: u32, a: u32| (v & !0xff) | a;
    match c.target {
        // The import: a value at `[ebx]`, a result byte at `[edi]`.
        addr::IMPORT => (al(v, [0, 1, 0, 2][(v & 3) as usize]), 0, vec![word(r[3], fl(v >> 4)), byte(r[5], [0, 1, 0, 1, 3][((v >> 8) % 5) as usize])]),
        t if HANDLERS.contains(&t) => (
            al(v, [0, 0, 1, 2][(v & 3) as usize]),
            fl(v >> 20),
            vec![word(c.args[2], fl(v >> 4)), byte(c.args[3], [0, 1, 0, 1, 3][((v >> 8) % 5) as usize])],
        ),
        addr::VALUE => (al(v, u32::from(v % 3 != 0)), 0, vec![word(c.args[2], fl(v >> 4))]),
        addr::OVERRIDE => (al(v, u32::from(v % 4 == 0)), 0, vec![word(c.args[1], fl(v >> 4))]),
        addr::EVALUATE => (al(v, [0, 1, 0, 2][(v & 3) as usize]), fl(v >> 20), vec![word(c.args[1], fl(v >> 4))]),
        addr::FUNCTION => (v, fl(v >> 4), vec![]),
        addr::INTERPOLATE_RGB => (v, 0, vec![word(r[5], fl(v >> 4)), word(r[5] + 4, fl(v >> 8)), word(r[5] + 8, fl(v >> 12))]),
        t => panic!("function values: no stub for callee {t:#x}"),
    }
}

/// One input: the entry's registers (`esp` the stack's), its stack
/// arguments, the memory both sides start from and the memory compared.
struct Case {
    regs: Regs,
    stack: Vec<u32>,
    writes: Writes,
    watch: Vec<(u32, u32)>,
}

/// What a side left.
struct End {
    log: Vec<Call>,
    eax: u32,
    pop: u32,
    xmm0: u32,
    /// `ecx` at the return: the lifted side's always, the typed side's
    /// where its entry answers it (`Ret::ecx`).
    ecx: Option<u32>,
    watched: Vec<Vec<u8>>,
}

fn lifted(image: &Image, point: u32, case: &Case, seed: u64) -> End {
    let mut code = image.original();
    code.prime(point);
    let mut ram = image.ram.clone();
    for (at, bytes) in &case.writes {
        assert!(ram.load(*at, bytes), "{at:#x} is outside the image's RAM");
    }
    assert!(ram.load(STACK, &HARNESS_EXIT.to_le_bytes()));
    for (i, a) in case.stack.iter().enumerate() {
        assert!(ram.load(STACK + 4 + 4 * i as u32, &a.to_le_bytes()));
    }
    let r = case.regs;
    let mut cpu = Cpu { eip: point, ..Cpu::default() };
    cpu.x87.control = 0x027f;
    cpu.gpr = [r.eax, r.ecx, r.edx, r.ebx, STACK, r.ebp, r.esi, r.edi];
    let start = (cpu.x87.control, cpu.x87.status & 0x3800, cpu.x87.tag, cpu.mxcsr & !0x3f);
    let word = |ram: &mut ir::interp::FlatMemory, at: u32| {
        let mut b = [0; 4];
        ram.read(at, &mut b).unwrap_or_else(|e| panic!("{point:#x} seed {seed}: read {at:#x}: {e:?}"));
        u32::from_le_bytes(b)
    };
    let mut log = Vec::new();
    let mut steps = 0;
    while cpu.eip != HARNESS_EXIT {
        steps += 1;
        assert!(steps < STEPS, "{point:#x} seed {seed}: no end in {STEPS} steps ({:#x})", cpu.eip);
        let stub = [addr::IMPORT, addr::OVERRIDE, addr::FUNCTION, addr::VALUE, addr::EVALUATE, addr::INTERPOLATE_RGB]
            .contains(&cpu.eip)
            || HANDLERS.contains(&cpu.eip);
        // The entry's own address is a stub only when the body calls it
        // (`bab40`'s parent).
        if stub && (cpu.eip != point || steps > 1) {
            let (n, pop, mask, x5) = spec(cpu.eip);
            let esp = cpu.gpr[4];
            let g = cpu.gpr;
            let full = [g[0], g[1], g[2], g[3], g[6], g[7]];
            let call = Call {
                target: cpu.eip,
                esp,
                regs: masked(&full, mask),
                args: (0..n as u32).map(|i| word(&mut ram, esp + 4 + 4 * i)).collect(),
                xmm5: x5.then_some(cpu.xmm[5] as u32),
            };
            let (eax, xmm0, writes) = answer(seed, log.len(), &call, &full);
            for (at, b) in writes {
                ram.write(at, &b).unwrap_or_else(|e| panic!("{point:#x} seed {seed}: stub write {at:#x}: {e:?}"));
            }
            log.push(call);
            cpu.eip = word(&mut ram, esp);
            cpu.gpr[4] = esp + 4 + pop;
            cpu.gpr[0] = eax;
            cpu.xmm[0] = u128::from(xmm0);
            continue;
        }
        step(&mut code, &mut cpu, &mut ram).unwrap_or_else(|e| panic!("{point:#x} seed {seed}: the lifted body: {e}"));
    }
    let end = (cpu.x87.control, cpu.x87.status & 0x3800, cpu.x87.tag, cpu.mxcsr & !0x3f);
    assert_eq!(end, start, "{point:#x} seed {seed}: the lifted x87 control, stack top, tags and MXCSR controls");
    let watched = case
        .watch
        .iter()
        .map(|&(at, len)| {
            let mut b = vec![0; len as usize];
            ram.read(at, &mut b).unwrap();
            b
        })
        .collect();
    End { log, eax: cpu.gpr[0], pop: cpu.gpr[4] - STACK - 4, xmm0: cpu.xmm[0] as u32, ecx: Some(cpu.gpr[1]), watched }
}

fn typed(entry: &EntryFn, case: &Case, seed: u64) -> (End, Option<u32>) {
    let mut g = FakeGuest::new();
    g.map(STACK - 0x3000, 0x3800);
    for &(at, len) in &case.watch {
        g.map(at, len);
    }
    for (at, bytes) in &case.writes {
        g.put(*at, bytes);
    }
    for (i, a) in case.stack.iter().enumerate() {
        g.put_u32(STACK + 4 + 4 * i as u32, *a);
    }
    let mut log = Vec::new();
    let run = testing::run(entry, g, Regs { esp: STACK, ..case.regs }, |c, mem| {
        let (n, _, mask, x5) = spec(c.target);
        assert_eq!(c.args.len(), n, "seed {seed}: {:#x} takes {n} stack arguments", c.target);
        let full = [c.eax, c.ecx, c.edx, c.ebx, c.esi, c.edi].map(|v| v.unwrap_or(0));
        let call = Call {
            target: c.target,
            esp: c.esp(STACK),
            regs: masked(&full, mask),
            args: c.args.clone(),
            xmm5: x5.then(|| c.xmm_hi[2].unwrap_or(0) as u32),
        };
        let (eax, xmm0, writes) = answer(seed, log.len(), &call, &full);
        for (at, b) in writes {
            mem.write(at, &b).unwrap_or_else(|e| panic!("seed {seed}: stub write {at:#x}: {e:?}"));
        }
        log.push(call);
        Regs { eax, xmm0: u128::from(xmm0), ..Default::default() }
    });
    let ret = run.result.clone().unwrap_or_else(|e| panic!("seed {seed}: the typed entry: {e}"));
    let watched = case.watch.iter().map(|&(at, len)| run.guest.bytes(at, len as usize).unwrap()).collect();
    (End { log, eax: ret.eax, pop: u32::from(ret.pop), xmm0: ret.xmm0.unwrap_or(0), ecx: ret.ecx, watched }, ret.xmm0)
}

/// Runs `case` on both sides and asserts they agree; the lifted side's log
/// and `eax`. `mask` is the part of `eax` callers read.
fn check(image: &Image, point: u32, entry: &EntryFn, case: &Case, mask: u32, seed: u64) -> (Vec<Call>, u32) {
    let l = lifted(image, point, case, seed);
    let (t, xmm0) = typed(entry, case, seed);
    assert_eq!(t.log, l.log, "{point:#x} seed {seed}: the callouts");
    assert_eq!((t.eax & mask, t.pop), (l.eax & mask, l.pop), "{point:#x} seed {seed}: eax and the bytes popped");
    if xmm0.is_some() {
        assert_eq!(t.xmm0, l.xmm0, "{point:#x} seed {seed}: xmm0");
    }
    if let Some(ecx) = t.ecx {
        assert_eq!(Some(ecx), l.ecx, "{point:#x} seed {seed}: ecx");
    }
    for (i, (a, b)) in l.watched.iter().zip(&t.watched).enumerate() {
        assert_eq!(a, b, "{point:#x} seed {seed}: memory {:#x}", case.watch[i].0);
    }
    (l.log, l.eax)
}

fn put16(w: &mut Writes, at: u32, v: u16) {
    w.push((at, v.to_le_bytes().to_vec()));
}

fn put8(w: &mut Writes, at: u32, v: u8) {
    w.push((at, vec![v]));
}

/// The pool, and the image's constants the kernels read (the typed side
/// holds only what a case writes).
fn pool(image: &Image) -> Writes {
    let mut w = Writes::new();
    put(&mut w, points::OBJECTS.base, ARRAY);
    put(&mut w, ARRAY + 0x44, DATA);
    put(&mut w, DATA + 12, OBJECT);
    put(&mut w, DATA + 12 + 8, BODY);
    put(&mut w, BODY, DEF_TAG);
    put(&mut w, points::TAG_ENTRIES.base, TAGS);
    put(&mut w, TAGS + (DEF_TAG & 0xffff) * 16 + 8, DEFINITION);
    let ram = &image.ram;
    for at in [addr::ONE, addr::ZERO, addr::HASH_SCALE, addr::HASH_MUL, addr::HASH_ADD] {
        let i = (at - ram.base) as usize;
        w.push((at, ram.bytes[i..i + 4].to_vec()));
    }
    w
}

/// Entry registers no kernel reads.
const REGS: Regs = Regs {
    eax: 0,
    ecx: 0x9876_5432,
    edx: 0x00fe_3420,
    ebx: 0x7b1c,
    esp: 0,
    ebp: 0x0e37,
    esi: 0x5151,
    edi: 0x00aa_bbcc,
    xmm0: 0,
    xmm_hi: [0; 5],
    st0: None,
};

fn entry_of<F>(f: fn(Cx) -> F) -> impl Fn(Cx) -> EntryFuture + Send + Sync
where
    F: std::future::Future<Output = EntryResult> + Send + 'static,
{
    move |cx: Cx| -> EntryFuture { Box::pin(f(cx)) }
}

// `108d90`.

const DESCRIPTOR: u32 = 0x0060_5000;
const LEVELS: u32 = 0x0060_5100;
const VALUE_AT: u32 = 0x0060_6000;
const ACTIVE_AT: u32 = 0x0060_6010;

/// The import's world: the type byte, its descriptor's ancestry list (up
/// to three levels, each with a handler or none), the outputs' old words
/// and the name.
fn import_case(image: &Image, seed: u64) -> Case {
    let mut r = Rng::new(seed as u32);
    let mut w = pool(image);
    let kind = r.next() % 13;
    put8(&mut w, BODY + 0xaa, kind as u8);
    put(&mut w, addr::TYPES + 4 * kind, DESCRIPTOR);
    let levels = r.next() % 4;
    for i in 0..levels {
        let level = LEVELS + 0x80 * i;
        put(&mut w, DESCRIPTOR + 0x84 + 4 * i, level);
        put(&mut w, level + 0x4c, r.pick(&[HANDLERS[i as usize], HANDLERS[i as usize], 0]));
    }
    put(&mut w, DESCRIPTOR + 0x84 + 4 * levels, 0);
    put(&mut w, VALUE_AT, r.next());
    put(&mut w, ACTIVE_AT, r.next());
    let name = r.pick(&[0x7777_0007, 0x8888_0008]);
    Case {
        regs: Regs { ebx: VALUE_AT, edi: ACTIVE_AT, ..REGS },
        stack: vec![OBJECT, name],
        writes: w,
        watch: vec![(VALUE_AT, 4), (ACTIVE_AT, 4)],
    }
}

#[test]
fn the_typed_import_matches_108d90() {
    let Some(image) = Image::get() else { return };
    let entry = entry_of(import_entry);
    let (mut answered, mut calls) = (0, 0);
    for seed in 1..=400u64 {
        let case = import_case(image, seed);
        let (log, eax) = check(image, addr::IMPORT, &entry, &case, u32::MAX, seed);
        answered += usize::from(eax as u8 != 0);
        calls += log.len();
    }
    assert!(answered > 40 && answered < 360, "the cases answer both ways ({answered} of 400)");
    assert!(calls > 200, "the cases call the levels ({calls} calls)");
}

// `ba8c0`.

const RECORD: u32 = 0x0060_3000;
const KIND: u32 = 0x0060_3100;
const CLOCK: u32 = 0x0060_3200;
const OUT: u32 = 0x0060_3300;

/// The export evaluator's world: the override bit, the record's flags,
/// names, threshold and kind (time or not), the game time, and the out
/// slot's old word.
fn evaluate_case(image: &Image, seed: u64) -> Case {
    let mut r = Rng::new(seed as u32);
    let mut w = pool(image);
    put16(&mut w, BODY + 0xc0, r.pick(&[0, 0, 0, 0x200, 0x2ff, 0x1fd]) as u16);
    put(&mut w, RECORD, (r.next() & 0x0f) | (r.next() & 0xff00_0000));
    put(&mut w, RECORD + 4, r.pick(&[0x1111_0001, 0x2222_0002]));
    put(&mut w, RECORD + 0x0c, r.pick(&[0, 0, 0x3333_0003]));
    let threshold = [0.0f32, 0.0, -1.0, 0.25, 0.5, 2.0];
    put(&mut w, RECORD + 0x10, threshold[(r.next() % 6) as usize].to_bits());
    put(&mut w, RECORD + 0x14, r.next());
    put(&mut w, RECORD + 0x18, KIND);
    put8(&mut w, KIND, r.pick(&[3, 3, 0, 1]) as u8);
    put(&mut w, RECORD + 0x1c, r.pick(&[0, 0, 0x4444_0004]));
    put(&mut w, addr::GAME_TIME, CLOCK);
    put(&mut w, CLOCK + 4, (1.0f32 / 30.0).to_bits());
    put(&mut w, CLOCK + 8, r.next() % 200_000);
    put(&mut w, OUT, r.next());
    Case { regs: Regs { eax: RECORD, ..REGS }, stack: vec![OBJECT, OUT], writes: w, watch: vec![(OUT, 4), (STACK + 4, 4)] }
}

#[test]
fn the_typed_evaluate_matches_ba8c0() {
    let Some(image) = Image::get() else { return };
    let entry = entry_of(evaluate_entry);
    let mut reached = std::collections::BTreeMap::<u32, usize>::new();
    let mut active = 0;
    for seed in 1..=800u64 {
        let case = evaluate_case(image, seed);
        let (log, eax) = check(image, points::OBJECT_FUNCTION_EVALUATE.base, &entry, &case, 0xff, seed);
        active += usize::from(eax as u8 != 0);
        for c in &log {
            *reached.entry(c.target).or_default() += 1;
        }
        // The gate import is the second `108d90`.
        if log.iter().filter(|c| c.target == addr::IMPORT).count() == 2 {
            *reached.entry(0).or_default() += 1;
        }
    }
    for t in [addr::OVERRIDE, addr::IMPORT, addr::FUNCTION, addr::VALUE, 0] {
        assert!(reached.get(&t).is_some_and(|&n| n > 20), "few cases reach {t:#x} ({reached:x?})");
    }
    assert!(active > 80 && active < 720, "the cases answer both ways ({active} of 800)");
}

// `be8e0`.

const BLOCKS: u32 = 0x0060_4000;
const RECORDS: u32 = 0x0060_4800;
const COLOURS: u32 = BODY + 0x200;

/// Change colours' world: the definition's flag, up to three colours with
/// their base RGBs, each colour's records (permutation and scale names,
/// the interpolation's function word), and the current RGBs' old words.
fn colors_case(image: &Image, seed: u64) -> Case {
    let mut r = Rng::new(seed as u32);
    let mut w = pool(image);
    put8(&mut w, DEFINITION + 0x1c, r.pick(&[1, 1, 1, 0, 3]) as u8);
    let n = r.next() % 4;
    put16(&mut w, BODY + 0x124, (n * 24) as u16);
    put16(&mut w, BODY + 0x126, 0x200);
    for k in 0..9 {
        put(&mut w, COLOURS + 4 * k, fl(r.next()));
    }
    for k in 9..18 {
        put(&mut w, COLOURS + 4 * k, r.next());
    }
    put(&mut w, DEFINITION + 0xb0, BLOCKS);
    for k in 0..n {
        let block = BLOCKS + 16 * k;
        let count = r.next() % 4;
        let records = RECORDS + 0x100 * k;
        put(&mut w, block + 8, count);
        put(&mut w, block + 0x0c, records);
        for j in 0..count {
            let rec = records + 0x28 * j;
            put(&mut w, rec + 4, r.next());
            put(&mut w, rec + 0x20, r.pick(&[0, 0x5555_0005]));
            put(&mut w, rec + 0x24, r.pick(&[0, 0x6666_0006, 0x6666_0007]));
        }
    }
    Case { regs: REGS, stack: vec![OBJECT], writes: w, watch: vec![(COLOURS, 18 * 4)] }
}

#[test]
fn the_typed_change_colors_matches_be8e0() {
    let Some(image) = Image::get() else { return };
    let entry = entry_of(change_colors_entry);
    let mut reached = std::collections::BTreeMap::<u32, usize>::new();
    let mut changed = 0;
    for seed in 1..=600u64 {
        let case = colors_case(image, seed);
        let (log, eax) = check(image, points::OBJECT_CHANGE_COLORS.base, &entry, &case, u32::MAX, seed);
        changed += usize::from(eax as u8 != 0);
        for c in &log {
            *reached.entry(c.target).or_default() += 1;
        }
    }
    for t in [addr::VALUE, addr::INTERPOLATE_RGB] {
        assert!(reached.get(&t).is_some_and(|&n| n > 50), "few cases reach {t:#x} ({reached:x?})");
    }
    assert!(changed > 100 && changed < 550, "the cases answer both ways ({changed} of 600)");
}

// `bab40`.

const EXPORTS: u32 = 0x0060_3800;
const VALUE_OUT: u32 = 0x0060_3400;
const PARENT: u32 = 0xe300_0002;
const NONE: u32 = u32::MAX;
const NAMES: [u32; 2] = [0x1111_0001, 0x2222_0002];

/// The function value's world: the override bit, the name (0, "one",
/// "zero" or an export's), the object or none, the definition's exports
/// (Halo 2 records: flag bit 31 clear), the parent flag and handle, and the
/// out slot's old word. The none handle's slot holds the body too, so both
/// sides read the same words before its test.
fn value_case(image: &Image, seed: u64) -> Case {
    let mut r = Rng::new(seed as u32);
    let mut w = pool(image);
    for at in [addr::NAME_ONE, addr::NAME_ZERO] {
        let i = (at - image.ram.base) as usize;
        w.push((at, image.ram.bytes[i..i + 4].to_vec()));
    }
    let word = |at: u32| {
        let i = (at - image.ram.base) as usize;
        u32::from_le_bytes(image.ram.bytes[i..i + 4].try_into().unwrap())
    };
    put(&mut w, DATA + 0xffff * 12 + 8, BODY);
    put16(&mut w, BODY + 0xc0, r.pick(&[0, 0, 0, 0x200]) as u16);
    put(&mut w, BODY + 4, r.pick(&[1 << 26, 1 << 26, 0]) | (r.next() & 0x03ff_fff0));
    put(&mut w, BODY + 0x14, r.pick(&[PARENT, PARENT, NONE]));
    let count = r.next() % 4;
    put(&mut w, DEFINITION + 0x64, count);
    put(&mut w, DEFINITION + 0x68, EXPORTS);
    for k in 0..count {
        let record = EXPORTS + 0x20 * k;
        put(&mut w, record, r.next() & 0x7fff_ffff);
        put(&mut w, record + 4, r.next());
        put(&mut w, record + 8, r.pick(&NAMES));
    }
    put(&mut w, VALUE_OUT, r.next());
    let name = r.pick(&[0, word(addr::NAME_ONE), word(addr::NAME_ZERO), NAMES[0], NAMES[1], NAMES[0], NAMES[1]]);
    let object = r.pick(&[OBJECT, OBJECT, OBJECT, NONE]);
    Case {
        regs: REGS,
        stack: vec![object, name, VALUE_OUT],
        writes: w,
        // The out word, the arguments (the out slot takes the body) and the
        // result byte (the saved `ecx`'s top byte).
        watch: vec![(VALUE_OUT, 4), (STACK + 4, 12), (STACK - 1, 1)],
    }
}

#[test]
fn the_typed_value_matches_bab40() {
    let Some(image) = Image::get() else { return };
    let entry = entry_of(value_entry);
    let mut reached = std::collections::BTreeMap::<u32, usize>::new();
    let mut active = 0;
    for seed in 1..=1000u64 {
        let case = value_case(image, seed);
        let (log, eax) = check(image, addr::VALUE, &entry, &case, 0xff, seed);
        active += usize::from(eax as u8 != 0);
        for c in &log {
            *reached.entry(c.target).or_default() += 1;
        }
    }
    for t in [addr::OVERRIDE, addr::IMPORT, addr::EVALUATE, addr::VALUE] {
        assert!(reached.get(&t).is_some_and(|&n| n > 15), "few cases reach {t:#x} ({reached:x?})");
    }
    assert!(active > 100 && active < 900, "the cases answer both ways ({active} of 1000)");
}

// `bab40`'s native exports (flag bit 31): no lifted oracle answers them (the
// lifted body evaluates the Halo 2 header), so the typed entry alone runs,
// over `engine::sim_objects::functions::library`.

/// A registered game whose one export answers 0.75, active.
struct Probe;

impl NativeFunction for Probe {
    fn value(&self, _: &mut dyn native::Host) -> Result<native::Output, Decline> {
        Ok(native::Output { value: 0.75, active: true })
    }
}

struct Probes;

impl NativeFunctions for Probes {
    fn name(&self) -> &'static str {
        "bab40 test probe"
    }
    fn decode(&self, data: &[u8]) -> Option<Arc<dyn NativeFunction>> {
        data.starts_with(b"B40T").then(|| Arc::new(Probe) as Arc<dyn NativeFunction>)
    }
}

const NATIVE_DATA: u32 = 0x0060_3a00;

/// One marked export named `NAMES[0]` on the object, no override, no
/// parent; `image` the guest's RAM under it, or none.
fn native_guest(image: Option<&Image>) -> FakeGuest {
    let mut g = FakeGuest::new();
    match image {
        Some(image) => {
            g.put(image.ram.base, &image.ram.bytes);
        }
        // The built-in names' words the kernel compares with.
        None => {
            g.put_u32(addr::NAME_ONE, 0x0300_05a6);
            g.put_u32(addr::NAME_ZERO, 0x0400_05a7);
        }
    }
    g.map(STACK - 0x3000, 0x3800);
    let mut w = Writes::new();
    put(&mut w, points::OBJECTS.base, ARRAY);
    put(&mut w, ARRAY + 0x44, DATA);
    put(&mut w, DATA + 12, OBJECT);
    put(&mut w, DATA + 12 + 8, BODY);
    put(&mut w, BODY, DEF_TAG);
    put(&mut w, points::TAG_ENTRIES.base, TAGS);
    put(&mut w, TAGS + (DEF_TAG & 0xffff) * 16 + 8, DEFINITION);
    put16(&mut w, BODY + 0xc0, 0);
    put(&mut w, BODY + 4, 0);
    put(&mut w, DEFINITION + 0x64, 1);
    put(&mut w, DEFINITION + 0x68, EXPORTS);
    for (off, v) in [(0, native::NATIVE), (4, 0), (8, NAMES[0]), (0xc, 0), (0x10, 0), (0x14, 4), (0x18, NATIVE_DATA), (0x1c, 0)] {
        put(&mut w, EXPORTS + off, v);
    }
    w.push((NATIVE_DATA, b"B40T".to_vec()));
    put(&mut w, VALUE_OUT, 0x1234_5678);
    for (at, bytes) in &w {
        g.put(*at, bytes);
    }
    for (i, a) in [OBJECT, NAMES[0], VALUE_OUT].iter().enumerate() {
        g.put_u32(STACK + 4 + 4 * i as u32, *a);
    }
    g
}

/// The typed `bab40` over `g`: the targets it called (the import answers
/// none, an export's `ba8c0` 0), its return and its guest.
fn native_run(g: FakeGuest) -> (Vec<u32>, Ret, FakeGuest) {
    let entry = entry_of(value_entry);
    let run = testing::run(&entry, g, Regs { esp: STACK, ..REGS }, |c, _| match c.target {
        addr::IMPORT | addr::EVALUATE => Regs::default(),
        t => panic!("native bab40: no stub for {t:#x}"),
    });
    let ret = run.result.clone().unwrap_or_else(|e| panic!("native bab40: {e}"));
    (run.calls.iter().map(|c| c.target).collect(), ret, run.guest)
}

/// The library's answer replaces `ba8c0`'s call; a library that declines
/// (here: no image constants, so it does not load) is a gap, and `ba8c0`
/// answers from the Halo 2 header. One test: the library is the process's.
#[test]
fn a_native_export_is_the_librarys_and_a_decline_calls_ba8c0() {
    native::register(Arc::new(Probes));

    library::reset();
    let (calls, _, _) = logging::gap::carry_on(|| native_run(native_guest(None)));
    assert_eq!(calls, [addr::IMPORT, addr::EVALUATE], "a declining library leaves the export to ba8c0: a gap");

    if let Some(image) = Image::get() {
        library::reset();
        let (calls, ret, guest) = native_run(native_guest(Some(image)));
        assert_eq!(calls, [addr::IMPORT], "the native export makes no call");
        assert_eq!(guest.bytes(VALUE_OUT, 4).unwrap(), 0.75f32.to_bits().to_le_bytes(), "the value stored");
        assert_eq!(ret.eax & 0xff, 1, "al: the export's active bit");
        assert_eq!(ret.xmm0, Some(0.75f32.to_bits()), "xmm0");
        assert_eq!(ret.ecx, Some((REGS.ecx & 0x00ff_ffff) | 1 << 24), "ecx: the result byte on top");
    }
    library::reset();
}
