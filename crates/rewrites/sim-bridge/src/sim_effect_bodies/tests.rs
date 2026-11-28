//! The typed cull and delete against the register-level bodies they
//! replace, on one guest image and one set of fake callees: the old
//! `engine::effect_update` bodies run through `drive` with every callout
//! answered by [`fake`], the new entries with each awaited guest call
//! answered by the same [`fake`]. Both must leave the same effects array
//! and the same callout log (target and the registers and arguments the
//! callee reads), and return the same `al`.

use super::*;
use engine::sim_objects::{self as objects, Table};
use guest_layout::entry::{self, Regs, Step};
use runtime::abi::{CALL, JUMP, TransferAbi};
use runtime::guest::{Guest, Permissions};
use runtime::CpuAbi;
use std::sync::{Arc, Mutex};

const STACK: u32 = 0x0068_8000;
const CALLER: u32 = 0xdead;
const HEADER: u32 = 0x0060_0000;
const DATA: u32 = 0x0060_1000;
const TAG_TABLE: u32 = 0x0060_3000;
const DEFS: u32 = 0x0060_4000;
const SPLIT_RECORD: u32 = 0x0060_5000;
const LINKS: u32 = 0x0060_6000;
const LINK_RECORDS: u32 = 0x0060_7000;
const SLOTS: u32 = 8;
const NONE: u32 = u32::MAX;
/// The callee-saved registers both sides enter with.
const EBX: u32 = 0xb0b0;
const ESI: u32 = 0x5151;
const EDI: u32 = 0xd1d1;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as u32
    }
    fn below(&mut self, n: u32) -> u32 {
        self.next() % n
    }
}

fn image(seed: u64) -> Guest {
    let mut r = Rng(seed * 0x9e37_79b9 + 7);
    let mut g = Guest::new();
    for (at, len) in [(0x004e_0000, 0x1_0000), (0x0051_0000, 0x1000), (0x0060_0000, 0x1_0000), (STACK - 0x1000, 0x2000)] {
        g.map_zeroed(at, len, Permissions::RW).unwrap();
    }
    g.set_u32(ARRAY, HEADER).unwrap();
    g.set_u32(HEADER + 0x24, DATUM).unwrap();
    g.set_u32(HEADER + 0x38, SLOTS).unwrap();
    g.set_u32(HEADER + 0x44, DATA).unwrap();
    g.set_u32(TAGS, TAG_TABLE).unwrap();
    for t in 0..4 {
        g.set_u32(TAG_TABLE + 16 * t + 8, DEFS + 0x10 * t).unwrap();
        g.set_u32(DEFS + 0x10 * t, r.next()).unwrap();
    }
    if r.below(3) == 0 {
        g.set_u32(SPLIT, SPLIT_RECORD).unwrap();
        g.set_u8(SPLIT_RECORD + 5, r.below(2) as u8).unwrap();
    }
    g.set_u32(ATTACHMENTS, LINKS).unwrap();
    g.set_u32(LINKS + 0x44, LINK_RECORDS).unwrap();
    for slot in 0..SLOTS {
        let at = DATA + slot * DATUM;
        if r.below(5) != 0 {
            g.set_u16(at, 0xe000 | slot as u16).unwrap();
        }
        g.set_u16(at + 2, r.next() as u16).unwrap();
        g.set_u32(at + 4, r.below(4)).unwrap();
        g.set_u32(at + 8, if r.below(2) == 0 { NONE } else { 0x0003_0000 | r.below(8) }).unwrap();
        g.set_u16(at + 0x20, if r.below(3) == 0 { 0xffff } else { r.next() as u16 }).unwrap();
        g.set_u32(at + 0x48, if r.below(2) == 0 { NONE } else { 0xe100_0000 | r.below(4) }).unwrap();
    }
    g
}

/// What a callee reads, whichever side made the call.
struct In {
    target: u32,
    eax: u32,
    ecx: u32,
    edx: u32,
    ebx: u32,
    esi: u32,
    edi: u32,
    arg: u32,
}

fn mix(words: &[u32]) -> u32 {
    let mut h = 0x811c_9dc5u32;
    for w in words {
        h = (h ^ w).wrapping_mul(0x0100_0193).rotate_left(5);
    }
    h
}

/// Answer one callee from the registers it reads; log it. Returns `eax`
/// and the bytes it pops.
fn fake(i: &In, log: &mut Vec<(u32, u32)>) -> (u32, u32) {
    let with = |w: &[u32]| {
        let mut v = w.to_vec();
        v.extend([i.ebx, i.esi, i.edi]);
        mix(&v)
    };
    let (digest, pop) = match i.target {
        CLUSTER => (with(&[i.edx]), 0),
        SEEN_A | SEEN_B | RETIRE | UNLINK => (with(&[i.eax]), 0),
        SALT_CHECK => (with(&[i.eax, i.ecx, i.edx]), 0),
        RELEASE | CLEAR => (with(&[i.arg]), 4),
        FREE => (with(&[i.eax, i.edx]), 0),
        t => panic!("an unexpected callout {t:#x}"),
    };
    log.push((i.target, digest));
    (digest >> 7 & 0xff01, pop)
}

fn old_table() -> Table {
    Table::new(engine::effect_update::BODIES.iter()).expect("consistent")
}

/// The old side: `al` (or the tail callee's `eax`).
fn run_old(g: &mut Guest, entry_pc: u32, regs: Regs, log: &mut Vec<(u32, u32)>) -> u32 {
    let table = old_table();
    let mut c = CpuAbi { esp: STACK, mxcsr: 0x1f80, eax: regs.eax, ebx: regs.ebx, esi: regs.esi, edi: regs.edi, ..Default::default() };
    c.x87.control = 0x037f;
    g.set_u32(STACK, CALLER).unwrap();
    let mut out: TransferAbi = objects::drive(&mut c, g, &table, entry_pc).unwrap();
    let mut n = 0;
    while out.kind == CALL || out.kind == JUMP {
        n += 1;
        assert!(n < 100, "old side: never ends");
        let sp = c.esp;
        let i = In {
            target: out.target_pc,
            eax: c.eax,
            ecx: c.ecx,
            edx: c.edx,
            ebx: c.ebx,
            esi: c.esi,
            edi: c.edi,
            arg: g.u32(sp + 4).unwrap_or(0),
        };
        let (eax, pop) = fake(&i, log);
        c.eax = eax;
        if out.kind == JUMP {
            return eax;
        }
        c.esp = sp.wrapping_add(4 + pop);
        out = objects::drive(&mut c, g, &table, out.resume_pc).unwrap();
    }
    assert_eq!(out.target_pc, CALLER);
    c.eax
}

/// The new side: the entry's `eax`.
fn run_new<F>(g: Guest, f: F, regs: Regs, log: &mut Vec<(u32, u32)>) -> (Guest, u32)
where
    F: FnOnce(entry::Cx) -> entry::EntryFuture,
{
    let mem = Arc::new(Mutex::new(g));
    mem.lock().unwrap().set_u32(STACK, CALLER).unwrap();
    let regs = Regs { esp: STACK, ..regs };
    let cx = entry::Cx::new(Arc::clone(&mem), regs);
    let mut fut = f(cx.clone());
    let eax = loop {
        match entry::poll(&mut fut, &cx) {
            Step::Done(r) => break r.unwrap().eax,
            Step::Call(c) => {
                let i = In {
                    target: c.target,
                    eax: c.eax.unwrap_or(0),
                    ecx: c.ecx.unwrap_or(0),
                    edx: c.edx.unwrap_or(0),
                    ebx: c.ebx.unwrap_or(0),
                    esi: c.esi.unwrap_or(0),
                    edi: c.edi.unwrap_or(0),
                    arg: c.args.first().copied().unwrap_or(0),
                };
                let (eax, _) = fake(&i, log);
                entry::resume(&cx, Regs { eax, ..regs });
            }
        }
    };
    drop(fut);
    drop(cx);
    (Arc::try_unwrap(mem).ok().unwrap().into_inner().unwrap(), eax)
}

/// The effects array and the attachment records as bytes.
fn state(g: &Guest) -> Vec<u8> {
    let mut v = vec![0u8; (SLOTS * DATUM) as usize];
    g.read_bytes(DATA, &mut v, 1).unwrap();
    let mut links = vec![0u8; 8 * 24];
    g.read_bytes(LINK_RECORDS, &mut links, 1).unwrap();
    v.extend(links);
    v
}

#[test]
fn the_typed_cull_matches_the_register_level_one() {
    let mut cases = 0;
    for seed in 1..=60u64 {
        for slot in 0..SLOTS {
            let handle = (0xe000 | slot) << 16 | slot;
            let regs = Regs { ebx: handle, esi: ESI, edi: EDI, ..Default::default() };
            let mut old = image(seed);
            let (mut old_log, mut new_log) = (Vec::new(), Vec::new());
            let old_al = run_old(&mut old, points::EFFECT_CULLED.base, regs, &mut old_log) as u8;
            let (new, new_al) = run_new(image(seed), |cx| Box::pin(culled_entry(cx)), regs, &mut new_log);
            assert_eq!(old_log, new_log, "seed {seed} slot {slot}: the callouts");
            assert_eq!(old_al, new_al as u8, "seed {seed} slot {slot}: al");
            assert_eq!(state(&old), state(&new), "seed {seed} slot {slot}: the array");
            cases += old_log.len();
        }
    }
    assert!(cases > 200, "the cases exercise the callouts: {cases}");
}

#[test]
fn the_typed_delete_matches_the_register_level_one() {
    let mut deleted = 0;
    for seed in 1..=60u64 {
        for slot in 0..SLOTS + 2 {
            for handle in [(0xe000 | slot) << 16 | slot, (0xe001 | slot) << 16 | slot, NONE] {
                let regs = Regs { eax: handle, ebx: EBX, esi: ESI, edi: EDI, ..Default::default() };
                let mut old = image(seed);
                let (mut old_log, mut new_log) = (Vec::new(), Vec::new());
                let old_eax = run_old(&mut old, points::EFFECT_DELETE.base, regs, &mut old_log);
                let (new, new_eax) = run_new(image(seed), |cx| Box::pin(delete_entry(cx)), regs, &mut new_log);
                assert_eq!(old_log, new_log, "seed {seed} handle {handle:#x}: the callouts");
                assert_eq!(old_eax, new_eax, "seed {seed} handle {handle:#x}: eax");
                assert_eq!(state(&old), state(&new), "seed {seed} handle {handle:#x}: the array");
                deleted += usize::from(old_log.len() == 5);
            }
        }
    }
    assert!(deleted > 100, "the cases reach the free: {deleted}");
}
