//! The typed lights against the register-level bodies they replace, on
//! one guest image and one set of fake callees: the old
//! `engine::sim_objects` bodies run through `drive` with every true
//! callout answered by [`fake`], the new entries run as async entries with
//! each awaited guest call answered by the same [`fake`]. Both must leave
//! the same lights array and the same callout log (target and the inputs
//! the callee reads: registers, stack arguments and the memory they point
//! at, never a pointer into either side's own frame).

use super::*;
use engine::sim_objects::{self as objects, Body, Table};
use guest_layout::entry::{self, Regs, Step};
use guest_layout::points;
use runtime::abi::{CALL, TransferAbi};
use runtime::guest::{Guest, Permissions};
use runtime::CpuAbi;
use sim_objects::lights::{STRIDE, field, flag};
use std::sync::{Arc, Mutex};

const STACK: u32 = 0x0060_8000;
const CALLER: u32 = 0xdead;
const ARRAY: u32 = 0x0060_0000;
const ELEMENTS: u32 = 0x0060_1000;
const BITMAP: u32 = 0x0060_0800;
const TIME: u32 = 0x0060_6000;
const TAGS: u32 = 0x0060_6800;
const DEFS: u32 = 0x0060_7000;
const FUNCS: u32 = 0x0060_7800;
const OBJ_ARRAY: u32 = 0x0060_a000;
const OBJ_DATA: u32 = 0x0060_a100;
const OBJ_BITMAP: u32 = 0x0060_a0c0;
const OBJ_BODIES: u32 = 0x0060_b000;
const SLOTS: u32 = 8;
const NONE: u32 = u32::MAX;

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
    fn unit(&mut self) -> f32 {
        (self.next() % 1000) as f32 / 1000.0
    }
}

/// The image a case runs on, as a closure over the runtime's guest.
fn image(seed: u64) -> Guest {
    let mut r = Rng(seed * 0x9e37_79b9 + 1);
    let mut g = Guest::new();
    for (at, len) in [
        (0x004d_0000, 0x4_0000),
        (0x0045_d000, 0x1000),
        (0x0046_8000, 0x1000),
        (0x0051_0000, 0x1000),
        (0x0060_0000, 0x1_0000),
    ] {
        g.map_zeroed(at, len, Permissions::RW).unwrap();
    }
    g.set_u32(0x0045_dbc0, 1.0f32.to_bits()).unwrap();
    g.set_u32(0x0045_dbb4, (1.0f32 / 255.0).to_bits()).unwrap();
    g.set_u32(0x0045_dc0c, 1.5f32.to_bits()).unwrap();
    g.set_u32(0x0045_dc10, 6.0f32.to_bits()).unwrap();
    for i in 0..3 {
        g.set_u32(0x0046_8710 + 4 * i, (0.1 * (i + 1) as f32).to_bits()).unwrap();
    }
    g.set_u32(0x004d_e2f4, 0x004d_e300).unwrap();
    g.set_u8(0x004d_e300, (r.below(4) != 0) as u8).unwrap();
    g.set_u32(points::GAME_TIME.base, TIME).unwrap();
    g.set_u16(TIME + 2, 30).unwrap();
    g.set_u32(TIME + 4, (1.0f32 / 30.0).to_bits()).unwrap();
    g.set_u32(TIME + 8, 100 + r.below(400)).unwrap();
    g.set_u32(points::TAG_ENTRIES.base, TAGS).unwrap();
    // Three definitions, each with a function block and its structures.
    for d in 0..3u32 {
        let def = DEFS + d * 0x100;
        g.set_u32(TAGS + 16 * d + 8, def).unwrap();
        g.set_u32(def, if r.below(4) == 0 { 0x80 } else { 0 }).unwrap();
        for off in (0x08..0x0c).chain(0x34..0x35) {
            let _ = off;
        }
        for off in [0x08, 0x0c, 0x40, 0x44, 0x48, 0x4c, 0x50, 0x54, 0x58, 0x5c, 0x60, 0x64, 0x68, 0x6c, 0x70, 0x74] {
            g.set_u32(def + off, (r.unit() * 2.0).to_bits()).unwrap();
        }
        g.set_u32(def + 0x34, r.below(4)).unwrap();
        g.set_u32(def + 0xb0, (1.0 + r.unit() * 6.0).to_bits()).unwrap();
        g.set_u16(def + 0xb6, (r.below(3)) as u16).unwrap();
        // The block at `+c0`: flags, three counts and three function
        // pointers into FUNCS.
        g.set_u32(def + 0xc0, r.below(2)).unwrap();
        for (off, ptr) in [(0xc4u32, 0u32), (0xc8, 1), (0xcc, 0), (0xd0, 2), (0xd4, 0), (0xd8, 3)] {
            let v = if off % 8 == 4 { r.below(3) } else { FUNCS + (d * 4 + ptr) * 0x40 };
            g.set_u32(def + off, v).unwrap();
        }
    }
    for f in 0..12u32 {
        let func = FUNCS + f * 0x40;
        g.set_u32(func + 4, func + 0x20).unwrap();
        g.set_u8(func + 0x21, [0u8, 0, 0x10, 0x40][r.below(4) as usize]).unwrap();
        g.set_u32(func + 0x24, r.unit().to_bits()).unwrap();
        g.set_u32(func + 0x28, (r.unit() * 3.0).to_bits()).unwrap();
    }
    // The objects array: three live objects, one with POST.
    g.set_u32(guest_layout::global::OBJECTS.base, OBJ_ARRAY).unwrap();
    g.set_u32(OBJ_ARRAY + 0x20, 8).unwrap();
    g.set_u32(OBJ_ARRAY + 0x24, 12).unwrap();
    g.set_u32(OBJ_ARRAY + 0x38, 3).unwrap();
    g.set_u32(OBJ_ARRAY + 0x44, OBJ_DATA).unwrap();
    g.set_u32(OBJ_ARRAY + 0x48, OBJ_BITMAP).unwrap();
    g.set_u32(OBJ_BITMAP, 0b111).unwrap();
    for s in 0..3u32 {
        let h = OBJ_DATA + s * 12;
        g.set_u16(h, 0xe200 + s as u16).unwrap();
        g.set_u8(h + 2, [4u8, 0, 4][s as usize]).unwrap();
        let body = OBJ_BODIES + s * 0x300;
        g.set_u32(h + 8, body).unwrap();
        g.set_u8(body + 0xaa, r.below(3) as u8).unwrap();
        g.set_u32(body + 4, r.below(2) * 0x40).unwrap();
        g.set_u32(body + 0x2b0, [0.0f32, 0.25, 0.75][r.below(3) as usize].to_bits()).unwrap();
    }
    // The lights array: `SLOTS` slots, a random subset live.
    g.set_u32(guest_layout::global::LIGHTS.base, ARRAY).unwrap();
    g.set_u16(ARRAY, 0x696c).unwrap();
    g.set_u32(ARRAY + 0x20, 0x80).unwrap();
    g.set_u32(ARRAY + 0x24, STRIDE).unwrap();
    g.set_u32(ARRAY + 0x44, ELEMENTS).unwrap();
    g.set_u32(ARRAY + 0x48, BITMAP).unwrap();
    g.set_u16(ARRAY + 0x40, 0xe972).unwrap();
    let (mut live, mut high) = (0u32, 0u32);
    let mut bitmap = 0u32;
    for slot in 0..SLOTS {
        if r.below(5) == 0 {
            continue;
        }
        live += 1;
        high = slot + 1;
        bitmap |= 1 << slot;
        let at = ELEMENTS + slot * STRIDE;
        g.set_u16(at, 0xe96c + slot as u16).unwrap();
        let mut flags = 0u8;
        for bit in [1u8, 2, 8, 0x10] {
            if r.below(2) == 0 {
                flags |= bit;
            }
        }
        g.set_u8(at + 2, flags | 1).unwrap();
        g.set_u32(at + 4, 0xe900_0000 | r.below(3)).unwrap();
        g.set_u32(at + 0x14, 100 + r.below(300)).unwrap();
        let owner = if r.below(3) == 0 { 0xe200_0000 | r.below(3) } else { NONE };
        let parent = if owner == NONE && r.below(3) == 0 { 0xe200_0000 | r.below(3) } else { NONE };
        g.set_u32(at + 0x4c, owner).unwrap();
        g.set_u32(at + 0x58, parent).unwrap();
        g.set_u32(at + 0x50, r.next()).unwrap();
        let animated = r.below(3) == 0;
        g.set_u16(at + 0x54, if animated { r.below(3) as u16 } else { 0xffff }).unwrap();
        g.set_u16(at + 0x56, r.below(4) as u16).unwrap();
        g.set_u32(at + 0xcc, r.unit().to_bits()).unwrap();
        g.set_u32(at + 0xc4, r.unit().to_bits()).unwrap();
        g.set_u32(at + 0xd0, r.unit().to_bits()).unwrap();
        g.set_u32(at + 0xec, r.unit().to_bits()).unwrap();
        for i in 0..6 {
            g.set_u32(at + 0xd4 + 4 * i, r.unit().to_bits()).unwrap();
        }
    }
    g.set_u32(BITMAP, bitmap).unwrap();
    g.set_u32(ARRAY + 0x34, 0).unwrap();
    g.set_u32(ARRAY + 0x38, high).unwrap();
    g.set_u32(ARRAY + 0x3c, live).unwrap();
    g
}

// ---- the fake callees -------------------------------------------------

/// What a callee reads, whichever side made the call.
struct In {
    target: u32,
    eax: u32,
    ecx: u32,
    ebx: u32,
    esi: u32,
    edi: u32,
    xmm: [u32; 8],
    args: [u32; 4],
}

struct Out {
    eax: u32,
    xmm0: u32,
    pop: u32,
}

fn mix(words: &[u32]) -> u32 {
    let mut h = 0x811c_9dc5u32;
    for w in words {
        h = (h ^ w).wrapping_mul(0x0100_0193).rotate_left(5);
    }
    h
}

fn float_of(h: u32) -> u32 {
    (((h >> 8) & 0xfff) as f32 / 4096.0).to_bits()
}

fn words(g: &Guest, at: u32, n: u32) -> Vec<u32> {
    (0..n).map(|i| g.u32(at + 4 * i).unwrap()).collect()
}

/// Answer one callee: a pure function of what it reads, with its memory
/// writes. Pointers into a side's own stack are read through, never
/// hashed.
fn fake(g: &mut Guest, i: &In, log: &mut Vec<(u32, u32)>) -> Out {
    let a = i.args;
    let mut out = Out { eax: 1, xmm0: 0, pop: 0 };
    let digest = match i.target {
        t if t == points::OBJECT_FUNCTION_VALUE.base => {
            let h = mix(&[a[0], a[1]]);
            g.set_u32(a[2], float_of(h)).unwrap();
            out.pop = 12;
            h
        }
        0xb_ad50 => {
            let h = mix(&[i.eax, i.edi]);
            for k in 0..3 {
                g.set_u32(i.esi + 4 * k, float_of(h.rotate_left(k * 7))).unwrap();
            }
            h
        }
        0x13_1d60 => {
            let mut inputs = vec![i.eax];
            inputs.extend(words(g, i.ebx, 3));
            inputs.extend(words(g, a[0], 3));
            inputs.extend(words(g, a[1], 3));
            inputs.push(i.xmm[7]);
            let h = mix(&inputs);
            for k in 0..3 {
                g.set_u32(i.ecx + 4 * k, float_of(h.rotate_left(k * 5))).unwrap();
            }
            out.pop = 8;
            h
        }
        0x17_ca10 => {
            let h = mix(&[i.eax & 0xffff, i.xmm[0]]);
            out.xmm0 = float_of(h);
            h
        }
        0x13_1c20 => {
            let mut inputs = vec![i.eax, i.xmm[5]];
            inputs.extend(words(g, i.ecx, 3));
            inputs.extend(words(g, i.esi, 3));
            let h = mix(&inputs);
            for k in 0..3 {
                g.set_u32(i.edi + 4 * k, float_of(h.rotate_left(k * 3))).unwrap();
            }
            h
        }
        t if t == points::OBJECT_ROOT.base => {
            out.eax = i.ecx;
            mix(&[i.ecx])
        }
        0xb_9ce0 => {
            out.eax = i.ecx & 1;
            mix(&[i.ecx])
        }
        0xb_9d20 => {
            out.eax = (i.eax >> 1) & 1 | 1;
            mix(&[i.eax])
        }
        0x13_b390 => {
            let h = mix(&[i.edi, a[0], a[1]]);
            out.xmm0 = float_of(h);
            out.pop = 8;
            h
        }
        0x13_bc00 => {
            out.eax = mix(&[i.ecx, a[0]]) & 0x00ff_ffff;
            out.pop = 4;
            out.eax
        }
        0x13_bb90 => {
            let h = mix(&[i.eax, a[0], a[1]]);
            out.xmm0 = float_of(h);
            out.pop = 8;
            h
        }
        t if t == points::LIGHT_LINK.base => {
            // The link: an active light becomes linked.
            let at = ELEMENTS + (a[0] & 0xffff) * STRIDE;
            let f = g.u8(at + 2).unwrap();
            if f & flag::ACTIVE != 0 {
                g.set_u8(at + 2, f | flag::LINKED).unwrap();
            }
            out.pop = 4;
            mix(&[a[0]])
        }
        0x1c_ae40 => {
            g.set_u32(a[1], 0x1234 ^ a[0]).unwrap();
            out.pop = 8;
            mix(&[i.edi, a[0], a[1]])
        }
        // The datum iterator and delete, over the pool the old expire
        // calls them on.
        0x16_bc00 => {
            let t = sim_objects::LightTable::import(&*g as &dyn GuestMemory).unwrap().unwrap();
            out.eax = t.next_live(i.edx_start()).map_or(NONE, |h| u32::from(h.index()));
            return Out { pop: 0, ..out };
        }
        0x16_ba40 => {
            let mut t = sim_objects::LightTable::import(&*g as &dyn GuestMemory).unwrap().unwrap();
            t.delete(sim_world::Handle::from_raw(i.eax)).unwrap();
            t.scatter(g as &mut dyn GuestMemory).unwrap();
            return Out { pop: 0, ..out };
        }
        t => panic!("an unexpected callout {t:#x}"),
    };
    log.push((i.target, digest));
    out
}

impl In {
    fn edx_start(&self) -> u32 {
        self.args[3]
    }
}

// ---- the old side -----------------------------------------------------

fn old_table() -> Table {
    let t = Table::new(objects::BODIES.iter()).expect("consistent");
    // The link is a callout on both sides.
    assert!(t.guard(points::LIGHT_LINK.base));
    t
}

fn run_old(g: &mut Guest, entry_pc: u32, args: &[u32], log: &mut Vec<(u32, u32)>) {
    let table = old_table();
    let mut c = CpuAbi { esp: STACK, mxcsr: 0x1f80, ..Default::default() };
    c.x87.control = 0x037f;
    c.ebx = 0xb0;
    c.ebp = 0xb9;
    c.esi = 0x51;
    c.edi = 0xd1;
    g.set_u32(STACK, CALLER).unwrap();
    for (n, a) in args.iter().enumerate() {
        g.set_u32(STACK + 4 + 4 * n as u32, *a).unwrap();
    }
    let mut out: TransferAbi = objects::drive(&mut c, g, &table, entry_pc).unwrap();
    let mut n = 0;
    while out.kind == CALL {
        n += 1;
        assert!(n < 2000, "old side: never ends after {n} callouts, last {:?}", log.last());
        WHERE.store(0x1_0000_0000 | u64::from(out.target_pc) | (n as u64) << 40, std::sync::atomic::Ordering::Relaxed);
        let sp = c.esp;
        let a = [0, 4, 8, 12].map(|k| g.u32(sp + 4 + k).unwrap_or(0));
        let i = In {
            target: out.target_pc,
            eax: c.eax,
            ecx: c.ecx,
            ebx: c.ebx,
            esi: c.esi,
            edi: c.edi,
            xmm: std::array::from_fn(|k| u128::from_le_bytes(c.xmm[k]) as u32),
            args: if out.target_pc == 0x16_bc00 { [0, 0, 0, c.edx] } else { a },
        };
        let o = fake(g, &i, log);
        c.eax = o.eax;
        c.xmm[0] = u128::from(o.xmm0).to_le_bytes();
        c.esp = sp.wrapping_add(4 + o.pop);
        WHERE.store(0x2_0000_0000 | u64::from(out.resume_pc) | (n as u64) << 40, std::sync::atomic::Ordering::Relaxed);
        out = objects::drive(&mut c, g, &table, out.resume_pc).unwrap();
    }
}

// ---- the new side -----------------------------------------------------

fn run_new<F>(g: Guest, f: F, args: &[u32], log: &mut Vec<(u32, u32)>) -> Guest
where
    F: FnOnce(entry::Cx) -> entry::EntryFuture,
{
    let mem = Arc::new(Mutex::new(g));
    {
        let mut m = mem.lock().unwrap();
        m.set_u32(STACK, CALLER).unwrap();
        for (n, a) in args.iter().enumerate() {
            m.set_u32(STACK + 4 + 4 * n as u32, *a).unwrap();
        }
    }
    let regs = Regs { esp: STACK, ..Default::default() };
    let cx = entry::Cx::new(Arc::clone(&mem), regs);
    let mut fut = f(cx.clone());
    let mut n = 0;
    loop {
        n += 1;
        assert!(n < 2000, "new side: never ends after {n} callouts, last {:?}", log.last());
        match entry::poll(&mut fut, &cx) {
            Step::Done(r) => {
                r.unwrap();
                break;
            }
            Step::Call(c) => {
                let o = {
                    let mut g = mem.lock().unwrap();
                    let i = In {
                        target: c.target,
                        eax: c.eax.unwrap_or(0),
                        ecx: c.ecx.unwrap_or(0),
                        ebx: c.ebx.unwrap_or(0),
                        esi: c.esi.unwrap_or(0),
                        edi: c.edi.unwrap_or(0),
                        xmm: [0, 1, 2, 3, 4, 5, 6, 7].map(|k| {
                            match k {
                                0 => c.xmm0,
                                1 => c.xmm1,
                                2 => c.xmm2,
                                n => c.xmm_hi[n - 3],
                            }
                            .map_or(0, |v| v as u32)
                        }),
                        args: [0, 1, 2, 3].map(|k| c.args.get(k).copied().unwrap_or(0)),
                    };
                    assert!(
                        !(c.reserve == 0 && c.args.len() > 0 && false),
                        "unreachable"
                    );
                    fake(&mut g, &i, log)
                };
                entry::resume(&cx, Regs { eax: o.eax, xmm0: u128::from(o.xmm0), ..regs });
            }
        }
    }
    drop(fut);
    drop(cx);
    Arc::try_unwrap(mem).ok().unwrap().into_inner().unwrap()
}

/// The lights array and the objects' flags words as bytes.
fn state(g: &Guest) -> Vec<u8> {
    let mut v = vec![0u8; 0x2000];
    g.read_bytes(ARRAY, &mut v[..0x100], 1).unwrap();
    let mut els = vec![0u8; (SLOTS * STRIDE) as usize];
    g.read_bytes(ELEMENTS, &mut els, 1).unwrap();
    v.extend(els);
    let mut b = [0u8; 4];
    g.read_bytes(BITMAP, &mut b, 1).unwrap();
    v.extend(b);
    for s in 0..3 {
        let mut w = [0u8; 8];
        g.read_bytes(OBJ_BODIES + s * 0x300 + 4, &mut w[..4], 1).unwrap();
        v.extend(&w[..4]);
    }
    v
}

static WHERE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// A test that hangs aborts with where it was.
fn watchdog() {
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_secs(15));
        eprintln!("watchdog: stuck at {:#x}", WHERE.load(std::sync::atomic::Ordering::Relaxed));
        let out = std::process::Command::new("sample").args([std::process::id().to_string(), "1".into()]).output();
        if let Ok(o) = out {
            let text = String::from_utf8_lossy(&o.stdout);
            for l in text.lines().filter(|l| l.contains("sim_bridge") || l.contains("engine")).take(25) {
                eprintln!("{l}");
            }
        }
        std::process::abort();
    });
}

#[test]
fn the_typed_walk_matches_the_register_level_walk() {
    watchdog();
    let mut cases = 0;
    for seed in 1..=80u64 {
        WHERE.store(seed << 8, std::sync::atomic::Ordering::Relaxed);
        let mut old = image(seed);
        let new = image(seed);
        let (mut old_log, mut new_log) = (Vec::new(), Vec::new());
        run_old(&mut old, points::LIGHTS_UPDATE.base, &[], &mut old_log);
        WHERE.store(seed << 8 | 1, std::sync::atomic::Ordering::Relaxed);
        let new = run_new(new, |cx| Box::pin(walk_entry(cx)), &[], &mut new_log);
        assert_eq!(old_log, new_log, "seed {seed}: the callouts");
        assert_eq!(state(&old), state(&new), "seed {seed}: the lights array and objects");
        cases += old_log.len();
    }
    assert!(cases > 400, "the cases exercise the callouts: {cases}");
}

#[test]
fn the_typed_record_update_matches_the_register_level_one() {
    for seed in 1..=80u64 {
        for slot in 0..SLOTS {
            let probe = image(seed);
            if probe.u32(BITMAP).unwrap() & (1 << slot) == 0 {
                continue;
            }
            let handle = (u32::from(probe.u16(ELEMENTS + slot * STRIDE).unwrap()) << 16) | slot;
            let mut old = image(seed);
            let new = image(seed);
            let (mut old_log, mut new_log) = (Vec::new(), Vec::new());
            run_old(&mut old, points::LIGHT_RECORD_UPDATE.base, &[handle], &mut old_log);
            let new = run_new(new, |cx| Box::pin(record_entry(cx)), &[handle], &mut new_log);
            assert_eq!(old_log, new_log, "seed {seed} slot {slot}: the callouts");
            assert_eq!(state(&old), state(&new), "seed {seed} slot {slot}: the lights array");
        }
    }
}

#[test]
fn the_entries_replace_the_bodies_in_the_installed_table() {
    for p in REPLACED {
        assert!(!crate::sim_objects::owns(p.base), "{}", p.name);
    }
    let _ = (field::LIST, Body::segment as fn(&Body, &mut CpuAbi, &mut Guest, u32) -> _);
}
