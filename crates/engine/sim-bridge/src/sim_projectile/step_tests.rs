//! The typed projectile step and update against the lifted `f8eb0` and
//! `f8de0` they replace, on one guest image and one set of fake callees:
//! the lifted function runs on the IR interpreter over the case's memory
//! with every call to a faked callee answered by [`fake`], the new entry
//! runs as an async entry with each awaited guest call answered by the
//! same [`fake`]. Both
//! must leave the same projectile body and make the same callouts, with
//! the same inputs the callee reads (registers, stack arguments and the
//! memory they point at, never a pointer into either side's own frame).
//! The x87 runs under the game's control word `0x27f` on both. Needs the
//! base XBE (`H2_XBE`); the test passes without running when it is absent.
//!
//! Over 400 seeded projectiles: free flight, homing, acceleration, range,
//! hits (at most ten), flyby, both orientations and the spin, and every
//! end state. Over 200 more, the update: the early mover `109a00` (faked)
//! and the step it runs on the velocity copy.

use super::step::entry;
use guest_layout::entry::{self, Regs, Step};
use guest_layout::points;
use ir::interp::{Cpu, MemFault, Memory};
use lifted::code::{Code, step};
use lifted::image::Image;
use runtime::exec::HARNESS_EXIT;
use runtime::guest::{Guest, Permissions};
use std::sync::{Arc, Mutex};

const STACK: u32 = 0x0060_8000;
const CALLER: u32 = 0xdead;
const ARRAY: u32 = 0x0060_0000;
const HEADERS: u32 = 0x0060_0100;
const BODY: u32 = 0x0060_1000;
const TARGET_BODY: u32 = 0x0060_1800;
const TAGS: u32 = 0x0060_2000;
const DEF: u32 = 0x0060_2400;
const TIME: u32 = 0x0060_3000;
const GLOBALS: u32 = 0x0060_3100;
const PHYSICS: u32 = 0x0060_3200;
const OWNER: u32 = 0x0060_3300;
const OBJECT: u32 = 0xe200_0001;
const TARGET: u32 = 0xe300_0002;
const VELOCITY_ARGUMENT: u32 = 0x0060_4000;
const NONE: u32 = u32::MAX;
/// The image's code mapped into each case.
const CODE: u32 = 0x0020_0000;
const BODY_LEN: usize = 0x1b0;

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
        (self.next() % 2001) as f32 / 1000.0 - 1.0
    }
    fn positive(&mut self) -> f32 {
        (self.next() % 1000) as f32 / 1000.0
    }
    /// A float, sometimes exactly zero.
    fn float(&mut self, scale: f32) -> u32 {
        if self.below(6) == 0 { 0 } else { (self.unit() * scale).to_bits() }
    }
}

/// The image a case runs on.
fn image(seed: u64) -> Guest {
    let mut r = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    for _ in 0..4 {
        r.next();
    }
    let mut g = Guest::new();
    // The image's code, as both sides may read it.
    if let Some(image) = Image::get() {
        let code = CODE.min(image.ram.bytes.len() as u32);
        g.map_zeroed(0, CODE, Permissions::RW).unwrap();
        g.write_bytes(0, &image.ram.bytes[..code as usize], 1).unwrap();
    }
    for (at, len) in [
        (0x0044_a000, 0x1000),
        (0x0045_d000, 0x1000),
        (0x004d_0000, 0x4_0000),
        (0x0051_0000, 0x1_0000),
        (0x0060_0000, 0x1_0000),
    ] {
        g.map_zeroed(at, len, Permissions::RW).unwrap();
    }
    // The constant pages hold the image's constants, which the lifted
    // side reads wherever the typed one has them inline; the writes below
    // set the ones the cases depend on.
    if let Some(image) = Image::get() {
        for at in [0x0044_a000u32, 0x0045_d000] {
            let from = at.wrapping_sub(image.ram.base) as usize;
            if let Some(page) = image.ram.bytes.get(from..from + 0x1000) {
                g.write_bytes(at, page, 1).unwrap();
            }
        }
    }
    for (at, v) in [
        (0x0045_dbc0, 1.0f32),
        (0x0045_dbd8, 0.0),
        (0x0045_dbdc, 1.0e-4),
        (0x0045_dbbc, 0.5),
        (0x0044_ae90, 0.5),
    ] {
        g.set_u32(at, v.to_bits()).unwrap();
    }
    g.set_u32(points::OBJECTS.base, ARRAY).unwrap();
    g.set_u32(ARRAY + 0x44, HEADERS).unwrap();
    g.set_u32(HEADERS + 12 + 8, BODY).unwrap();
    g.set_u32(HEADERS + 24 + 8, TARGET_BODY).unwrap();
    g.set_u32(points::TAG_ENTRIES.base, TAGS).unwrap();
    g.set_u32(TAGS + 16 * 2 + 8, DEF).unwrap();
    g.set_u32(points::GAME_TIME.base, TIME).unwrap();
    let tick = [1.0f32 / 30.0, 1.0 / 60.0, 0.1][r.below(3) as usize];
    g.set_u32(TIME + 4, tick.to_bits()).unwrap();
    g.set_u32(PHYSICS, (-9.8f32 * 0.3).to_bits()).unwrap();
    g.set_u32(0x0051_e9c4, PHYSICS).unwrap();
    g.set_u32(0x004e_a944, OWNER).unwrap();
    g.set_u32(points::GAME_GLOBALS.base, GLOBALS).unwrap();
    g.set_u8(GLOBALS + 0xc, [0u8, 0, 4][r.below(3) as usize]).unwrap();

    // The definition.
    let mut def_flags = 0;
    for bit in [0, 6, 8] {
        if r.below(3) == 0 {
            def_flags |= 1u32 << bit;
        }
    }
    g.set_u32(DEF + 0xbc, def_flags).unwrap();
    g.set_u16(DEF + 0xc0, r.below(5) as u16).unwrap();
    g.set_u16(DEF + 0xc2, r.below(9) as u16).unwrap();
    g.set_u32(DEF + 0xd8, if r.below(3) == 0 { r.float(1.0) } else { 0 }).unwrap();
    g.set_u32(DEF + 0xe0, if r.below(3) == 0 { (r.positive() * 2.0).to_bits() } else { 0 }).unwrap();
    g.set_u32(DEF + 0x13c, if r.below(2) == 0 { NONE } else { r.below(3) }).unwrap();
    for off in [0x164, 0x170, 0x18c, 0x194] {
        g.set_u32(DEF + off, r.float(1.0)).unwrap();
    }
    for off in [0x17c, 0x180] {
        g.set_u32(DEF + off, if r.below(3) == 0 { 0 } else { r.float(3.0) }).unwrap();
    }

    // The projectile's body.
    g.set_u32(BODY, 2).unwrap();
    g.set_u32(BODY + 4, if r.below(3) == 0 { 8 } else { 0 } | r.below(2)).unwrap();
    g.set_u32(BODY + 0x14, if r.below(12) == 0 { 0xe400_0001 } else { NONE }).unwrap();
    g.set_u32(BODY + 0xd4, if r.below(2) == 0 { NONE } else { r.next() }).unwrap();
    g.set_u8(BODY + 0xc1, (r.below(8) == 0) as u8).unwrap();
    g.set_u32(BODY + 0xc4, r.next()).unwrap();
    for off in (0x64..0x70).step_by(4).chain((0x88..0x94).step_by(4)) {
        g.set_u32(BODY + off, r.float(8.0)).unwrap();
    }
    // Forward along x, up along z.
    g.set_u32(BODY + 0x70, 1.0f32.to_bits()).unwrap();
    g.set_u32(BODY + 0x84, 1.0f32.to_bits()).unwrap();
    let mut flags = 0u32;
    for bit in [0, 1, 2, 5, 8, 11, 14] {
        if r.below(if bit == 14 { 12 } else { 4 }) == 0 {
            flags |= 1 << bit;
        }
    }
    g.set_u32(BODY + 0x12c, flags | (2 * (r.below(3) == 0) as u32)).unwrap();
    g.set_u16(BODY + 0x130, [0u16, 0, 0, 1, 2][r.below(5) as usize]).unwrap();
    g.set_u32(BODY + 0x140, r.next()).unwrap();
    g.set_u32(BODY + 0x144, if r.below(3) == 0 { TARGET } else { NONE }).unwrap();
    g.set_u32(BODY + 0x14c, NONE).unwrap();
    for off in [0x158, 0x15c, 0x160, 0x164, 0x168, 0x170, 0x174, 0x178, 0x17c, 0x16c, 0x190, 0x194] {
        g.set_u32(BODY + off, r.float(1.0)).unwrap();
    }
    let angle = r.unit();
    g.set_u32(BODY + 0x180, angle.sin().to_bits()).unwrap();
    g.set_u32(BODY + 0x184, angle.cos().to_bits()).unwrap();
    g.set_u32(BODY + 0x18c, if r.below(2) == 0 { r.positive().to_bits() } else { 0 }).unwrap();
    g.set_u32(BODY + 0x1a8, r.next()).unwrap();
    // The target.
    g.set_u8(TARGET_BODY + 0xaa, r.below(4) as u8).unwrap();
    g.set_u32(TARGET_BODY + 0x13c, if r.below(2) == 0 { NONE } else { 5 }).unwrap();
    g.set_u32(HEADERS + 24, 0).unwrap();
    g
}

// ---- the fake callees -------------------------------------------------

struct In {
    target: u32,
    eax: u32,
    ecx: u32,
    edx: u32,
    ebx: u32,
    esi: u32,
    edi: u32,
    xmm0: u32,
    args: [u32; 5],
}

struct Out {
    eax: u32,
    xmm0: u32,
    pop: u32,
    st0: Option<f32>,
}

fn mix(words: &[u32]) -> u32 {
    let mut h = 0x811c_9dc5u32;
    for w in words {
        h = (h ^ w).wrapping_mul(0x0100_0193).rotate_left(5);
    }
    h
}

fn unit_of(h: u32) -> f32 {
    ((h >> 8) & 0xfff) as f32 / 4096.0
}

fn triple(g: &Guest, at: u32) -> [f32; 3] {
    [0, 4, 8].map(|o| f32::from_bits(g.u32(at + o).unwrap()))
}

fn put_triple(g: &mut Guest, at: u32, v: [f32; 3]) {
    for (i, f) in v.iter().enumerate() {
        g.set_u32(at + 4 * i as u32, f.to_bits()).unwrap();
    }
}

fn bits(v: [f32; 3]) -> [u32; 3] {
    v.map(f32::to_bits)
}

/// The record's location: the two words and the marker the kernel keeps.
fn location(g: &Guest, at: u32) -> [u32; 3] {
    [g.u32(at).unwrap(), g.u32(at + 4).unwrap(), u32::from(g.u16(at + 8).unwrap())]
}

fn fake(g: &mut Guest, i: &In, log: &mut Vec<(u32, u32)>) -> Out {
    let a = i.args;
    let mut out = Out { eax: 1, xmm0: 0, pop: 0, st0: None };
    let steps = u32::from(g.u16(BODY + 0x1aa).unwrap());
    let digest = match i.target {
        0xf_d410 => {
            let h = mix(&[i.eax, steps]);
            out.eax = if h & 3 == 0 { NONE } else { 0xe500_0000 | (h & 0xff) };
            h
        }
        0x17_c880 => mix(&[i.eax]),
        0x16_ba40 => mix(&[i.eax, i.edx]),
        0xf_d460 => {
            out.pop = 4;
            mix(&[i.eax, a[0]])
        }
        0xb_adc0 => {
            let h = mix(&[i.eax, a[0]]);
            out.eax = h & 1;
            out.pop = 4;
            h
        }
        0x1e_9700 => {
            let h = mix(&[a[0]]);
            out.xmm0 = (0.5 + unit_of(h)).to_bits();
            out.pop = 4;
            h
        }
        0xf_87f0 => {
            let h = mix(&[a[0], steps]);
            put_triple(g, i.ebx, [0, 1, 2].map(|k| (unit_of(h.rotate_left(k * 9)) - 0.5) * 30.0));
            out.pop = 4;
            h
        }
        0x3_0bf0 => {
            let v = triple(g, i.eax);
            let len = ((v[0] * v[0] + v[1] * v[1]) + v[2] * v[2]).sqrt();
            let n = if len == 0.0 { v } else { [v[0] / len, v[1] / len, v[2] / len] };
            put_triple(g, i.eax, n);
            out.xmm0 = len.to_bits();
            mix(&bits(v))
        }
        0xb_75a0 => {
            let mut w = bits(triple(g, i.ecx)).to_vec();
            w.extend(bits(triple(g, i.edx)));
            if i.eax != 0 {
                w.extend(bits(triple(g, i.eax)));
            }
            w.push(a[0]);
            w.push(u32::from(a[1] != 0));
            if a[1] != 0 {
                w.extend(location(g, a[1]));
            }
            w.push(a[2]);
            out.pop = 12;
            mix(&w)
        }
        0xf_aa30 => {
            g.set_u16(BODY + 0x130, i.ecx as u16).unwrap();
            out.xmm0 = i.xmm0;
            mix(&[i.eax, i.ecx, i.xmm0])
        }
        0x2_4590 => {
            let v = triple(g, i.eax);
            out.st0 = Some(((v[0] * v[0] + v[1] * v[1]) + v[2] * v[2]).sqrt());
            mix(&bits(v))
        }
        0xf_c030 => {
            let to = triple(g, i.edi);
            let h = mix(&[i.ecx, to[0].to_bits(), to[1].to_bits(), to[2].to_bits(), steps]);
            let hit = h & 3 != 0;
            let rec = a[0];
            if hit {
                g.set_u32(rec + 4, (0.05 + 0.9 * unit_of(h)).to_bits()).unwrap();
                put_triple(g, rec + 8, [0, 1, 2].map(|k| unit_of(h.rotate_left(k * 5))));
                g.set_u32(rec + 0x30, unit_of(h.rotate_left(11)).to_bits()).unwrap();
                g.set_u32(rec + 0x40, h).unwrap();
            }
            g.set_u32(rec + 0x1c, h.rotate_left(3)).unwrap();
            g.set_u32(rec + 0x20, h.rotate_left(9)).unwrap();
            out.eax = u32::from(hit);
            out.pop = 4;
            mix(&[h, u32::from(hit)])
        }
        0x1c_a9f0 => {
            out.pop = 8;
            mix(&[a[0], a[1]])
        }
        0xf_aa60 => {
            let (v, p) = (triple(g, i.eax), triple(g, a[2]));
            put_triple(g, i.eax, v.map(|x| x * 0.5));
            put_triple(g, a[2], p.map(|x| x + 0.25));
            let frac = g.u32(a[1] + 4).unwrap();
            out.pop = 20;
            let mut w = bits(v).to_vec();
            w.extend(bits(p));
            // The velocity argument by its contents: under the update it
            // is the copy in each side's own frame.
            w.extend(if a[3] == 0 { [0; 3] } else { bits(triple(g, a[3])) });
            w.extend([a[0], a[4], frac]);
            mix(&w)
        }
        0x1c_a690 => {
            out.pop = 20;
            let mut w = bits(triple(g, a[1])).to_vec();
            w.extend([a[0], a[2], a[3], a[4]]);
            mix(&w)
        }
        0x18_97c0 => {
            let mut w = bits(triple(g, i.edi)).to_vec();
            w.extend([i.ebx, a[0], a[1], a[2]]);
            w.extend(location(g, a[3]));
            out.eax = mix(&w) & 1;
            out.pop = 16;
            mix(&w)
        }
        0x11_d000 => {
            let v = triple(g, i.ecx);
            put_triple(g, i.eax, [v[1], -v[0], v[2] * 0.5 + 1.0]);
            // `11d000` writes through `eax` and returns without touching
            // it, so retail's next normalise (`f9b9f`) takes its buffer
            // from the register the callee leaves.
            out.eax = i.eax;
            mix(&bits(v))
        }
        0xb_7740 => {
            out.pop = 4;
            let mut w = bits(triple(g, i.ecx)).to_vec();
            w.extend([i.eax, a[0]]);
            mix(&w)
        }
        0x1c_4b00 => {
            let v = triple(g, i.ebx);
            put_triple(g, i.ebx, [v[0] + 0.125, v[1], v[2]]);
            out.pop = 8;
            let mut w = bits(v).to_vec();
            w.extend([i.eax, a[0], a[1]]);
            mix(&w)
        }
        0xb_9b90 => {
            out.pop = 4;
            mix(&[a[0], i.edx & 0xff])
        }
        t if t == points::OBJECT_WAKE.base || t == points::OBJECT_WAKE_FOR_POST.base => mix(&[i.eax]),
        0x17_bbd0 => {
            out.pop = 8;
            mix(&[i.esi, a[0], a[1]])
        }
        0xf_c330 => {
            out.pop = 12;
            mix(&[a[0], a[1] & 0xff, a[2]])
        }
        0xb_9d20 => {
            let h = mix(&[i.eax, steps]);
            out.eax = h & 1;
            h
        }
        0xb_ef30 => {
            out.pop = 20;
            mix(&a)
        }
        0xb_8b70 => 0x77,
        // The early mover's displacement, `f8de0`'s own callee: it rewrites
        // the velocity copy in `ebx` and, when it answers yes in `al`,
        // writes the displacement at its second argument.
        0x10_9a00 => {
            let v = triple(g, i.ebx);
            let h = mix(&[a[0], a[2], v[0].to_bits(), v[1].to_bits(), v[2].to_bits()]);
            put_triple(g, i.ebx, [v[0] * 0.5, v[1] + 1.0, v[2]]);
            let moved = h & 1 != 0;
            if moved {
                put_triple(g, a[1], [0, 1, 2].map(|k| unit_of(h.rotate_left(k * 7)) - 0.5));
            }
            out.eax = 0x1234_5600 | u32::from(moved);
            out.pop = 12;
            h
        }
        t if t == points::OBJECT_DELETE.base => {
            out.pop = 4;
            mix(&[a[0]])
        }
        t => panic!("an unexpected callout {t:#x}"),
    };
    log.push((i.target, digest));
    out
}

// ---- the lifted side --------------------------------------------------

/// Whether [`fake`] answers a call to `target`: the lifted side answers
/// those and runs every other function the step reaches.
fn faked(target: u32) -> bool {
    const CALLEES: [u32; 26] = [
        0x10_9a00,
        0xf_d410, 0x17_c880, 0x16_ba40, 0xf_d460, 0xb_adc0, 0x1e_9700, 0xf_87f0, 0x3_0bf0, 0xb_75a0,
        0xf_aa30, 0x2_4590, 0xf_c030, 0x1c_a9f0, 0xf_aa60, 0x1c_a690, 0x18_97c0, 0x11_d000, 0xb_7740,
        0x1c_4b00, 0xb_9b90, 0x17_bbd0, 0xf_c330, 0xb_9d20, 0xb_ef30, 0xb_8b70,
    ];
    CALLEES.contains(&target)
        || [&points::OBJECT_WAKE, &points::OBJECT_WAKE_FOR_POST, &points::OBJECT_DELETE].iter().any(|p| p.base == target)
}

/// The case's memory as the IR interpreter reads and writes it.
struct Mem<'a>(&'a mut Guest);

impl Memory for Mem<'_> {
    fn read(&mut self, addr: u32, buf: &mut [u8]) -> Result<(), MemFault> {
        self.0.read_bytes(addr, buf, 1).map_err(|_| MemFault { addr, write: false })
    }
    fn write(&mut self, addr: u32, data: &[u8]) -> Result<(), MemFault> {
        self.0.write_bytes(addr, data, 1).map_err(|_| MemFault { addr, write: true })
    }
}

/// The lifted `root` (the step `f8eb0`, or the update `f8de0` that calls
/// it) over the case's memory, under the game's x87 control word, each
/// call to a [`faked`] callee answered by [`fake`] as the runtime would
/// return from it.
fn run_lifted(g: &mut Guest, log: &mut Vec<(u32, u32)>, root: u32) {
    let image = Image::get().expect("the test checks the image first");
    let mut code = image.original();
    code.prime(root);
    let mut cpu = Cpu { eip: root, ..Cpu::default() };
    cpu.x87.control = 0x027f;
    cpu.mxcsr = 0x1f80;
    cpu.gpr = [0, 0, 0, 0xb0, STACK, 0xb9, 0x51, 0xd1];
    g.set_u32(STACK, HARNESS_EXIT).unwrap();
    g.set_u32(STACK + 4, OBJECT).unwrap();
    g.set_u32(STACK + 8, VELOCITY_ARGUMENT).unwrap();
    let (mut calls, mut steps) = (0, 0u32);
    while cpu.eip != HARNESS_EXIT {
        if faked(cpu.eip) {
            calls += 1;
            assert!(calls < 400, "lifted side: never ends after {calls} callouts, last {:?}", log.last());
            let sp = cpu.gpr[4];
            let i = In {
                target: cpu.eip,
                eax: cpu.gpr[0],
                ecx: cpu.gpr[1],
                edx: cpu.gpr[2],
                ebx: cpu.gpr[3],
                esi: cpu.gpr[6],
                edi: cpu.gpr[7],
                xmm0: cpu.xmm[0] as u32,
                args: [0, 4, 8, 12, 16].map(|k| g.u32(sp + 4 + k).unwrap_or(0)),
            };
            let o = fake(g, &i, log);
            cpu.eip = g.u32(sp).unwrap();
            cpu.gpr[4] = sp.wrapping_add(4 + o.pop);
            cpu.gpr[0] = o.eax;
            if [0x1e_9700, 0x3_0bf0, 0xf_aa30].contains(&i.target) {
                cpu.xmm[0] = u128::from(o.xmm0);
            }
            if let Some(v) = o.st0 {
                // Push: TOP down one, the register valid.
                let top = ((cpu.x87.status >> 11) & 7).wrapping_add(7) & 7;
                cpu.x87.st[top as usize] = entry::f80_from_f32(v);
                cpu.x87.tag &= !(3 << (2 * top));
                cpu.x87.status = (cpu.x87.status & !0x3800) | top << 11;
            }
            continue;
        }
        steps += 1;
        assert!(steps < 2_000_000, "lifted side: ran past {steps} steps at {:#x}", cpu.eip);
        step(&mut code, &mut cpu, &mut Mem(&mut *g)).unwrap_or_else(|e| panic!("lifted side: {e}"));
    }
}

// ---- the new side -----------------------------------------------------

/// The typed entry `start` makes (the step's, or the update's) over the
/// case's memory, each awaited guest call answered by [`fake`].
fn run_new(g: Guest, log: &mut Vec<(u32, u32)>, start: fn(entry::Cx) -> entry::EntryFuture) -> Guest {
    let mem = Arc::new(Mutex::new(g));
    {
        let mut m = mem.lock().unwrap();
        m.set_u32(STACK, CALLER).unwrap();
        m.set_u32(STACK + 4, OBJECT).unwrap();
        m.set_u32(STACK + 8, VELOCITY_ARGUMENT).unwrap();
    }
    let regs = Regs { esp: STACK, ..Default::default() };
    let cx = entry::Cx::new(Arc::clone(&mem), regs);
    let mut fut: entry::EntryFuture = start(cx.clone());
    let mut n = 0;
    loop {
        n += 1;
        assert!(n < 400, "new side: never ends after {n} callouts, last {:?}", log.last());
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
                        edx: c.edx.unwrap_or(0),
                        ebx: c.ebx.unwrap_or(0),
                        esi: c.esi.unwrap_or(0),
                        edi: c.edi.unwrap_or(0),
                        xmm0: c.xmm0.map_or(0, |v| v as u32),
                        args: [0, 1, 2, 3, 4].map(|k| c.args.get(k).copied().unwrap_or(0)),
                    };
                    fake(&mut g, &i, log)
                };
                entry::resume(
                    &cx,
                    Regs {
                        eax: o.eax,
                        xmm0: u128::from(o.xmm0),
                        st0: o.st0.map(entry::f80_from_f32),
                        ..regs
                    },
                );
            }
        }
    }
    drop(fut);
    drop(cx);
    Arc::try_unwrap(mem).ok().unwrap().into_inner().unwrap()
}

fn body(g: &Guest) -> Vec<u8> {
    let mut v = vec![0u8; BODY_LEN];
    g.read_bytes(BODY, &mut v, 1).unwrap();
    v
}

#[test]
fn the_typed_step_matches_the_lifted_step() {
    // The lifted side needs retail's code.
    if Image::get().is_none() {
        return;
    }
    let mut callouts = 0;
    let mut kinds = std::collections::BTreeSet::new();
    for seed in 1..=400u64 {
        let mut lifted = image(seed);
        let new = image(seed);
        let (mut lifted_log, mut new_log) = (Vec::new(), Vec::new());
        run_lifted(&mut lifted, &mut lifted_log, points::PROJECTILE_STEP.base);
        let new = run_new(new, &mut new_log, |cx| Box::pin(entry(cx)));
        assert_eq!(lifted_log, new_log, "seed {seed}: the callouts");
        assert_eq!(body(&lifted), body(&new), "seed {seed}: the projectile's body");
        callouts += lifted_log.len();
        kinds.extend(lifted_log.iter().map(|(t, _)| *t));
    }
    assert!(callouts > 2000, "the cases exercise the callouts: {callouts}");
    // Hits, the flyby, the transform and the end by state are reached.
    for t in [0xf_c030, 0xf_aa60, 0x18_97c0, 0xb_75a0, 0xf_c330, 0x2_4590] {
        assert!(kinds.contains(&t), "no case reached {t:#x}: {kinds:x?}");
    }
}

/// The typed update against the lifted `f8de0`: the early mover (faked)
/// rewrites the velocity copy and may answer a displacement, then the
/// step runs on the copy, lifted on one side and in the entry on the
/// other. The step's own velocity argument is a pointer into each side's
/// frame, so the fakes read it by its contents.
#[test]
fn the_typed_update_matches_the_lifted_update() {
    if Image::get().is_none() {
        return;
    }
    let (mut moved, mut stepped) = (0, 0);
    for seed in 1..=200u64 {
        let mut lifted = image(seed);
        let new = image(seed);
        let (mut lifted_log, mut new_log) = (Vec::new(), Vec::new());
        run_lifted(&mut lifted, &mut lifted_log, points::PROJECTILE_UPDATE.base);
        let new = run_new(new, &mut new_log, |cx| Box::pin(super::update_entry(cx)));
        assert_eq!(lifted_log, new_log, "seed {seed}: the callouts");
        assert_eq!(body(&lifted), body(&new), "seed {seed}: the projectile's body");
        moved += usize::from(lifted_log.iter().any(|(t, _)| *t == 0x10_9a00));
        stepped += usize::from(lifted_log.iter().any(|(t, _)| *t != 0x10_9a00));
    }
    assert!(moved > 20, "the cases reach the early mover: {moved}");
    assert!(stepped > 20, "the cases reach the step's callouts: {stepped}");
}
