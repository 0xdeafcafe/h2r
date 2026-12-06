//! The physics activity pool's calls under Halo's contact callback
//! (`sim_havok::halo::activity_pool`) against the lifted original.
//!
//! A seeded pool, component table, object and tag tables, list table,
//! link table and player table are laid out in free RAM and the global
//! header words point at them. The lifted function runs to a return
//! sentinel; the model runs on a journal over the same memory. Result
//! registers and every byte outside the dead stack must agree, under the
//! MXCSR and x87 rounding modes.
//!
//! The model's callees that are other lanes' (`datum::new`, `datum::delete`,
//! `activity_hold::release_hold`) run as their own Rust, not stubs: a seed
//! whose model declines (a hold the pool does not cover, a link into the
//! effects table) is counted and not compared.
#![cfg(feature = "differential")]

use ir::interp::{Cpu, FlatMemory};
use lifted::Code as _;
use lifted::image::{Image, Rng};
use sim_havok::halo::activity_pool as pool;
use sim_havok::halo::Fallback;
use sim_havok::jacobian::Fpu;
use sim_havok::mem::{Journal, Words};

const RAM: usize = 8 << 20;
const STACK: u32 = 0x007f_0000;
const EXIT: u32 = 0xffff_fffc;

// The globals the code reads.
const G_COMPONENTS: u32 = 0x0051_e9b8;
const G_ACTIVITY: u32 = 0x0051_ebfc;
const G_LISTS: u32 = 0x0051_ec00;
const G_OBJECTS: u32 = 0x004e_0300;
const G_TAGS: u32 = 0x004e_3b44;
const G_LINKS: u32 = 0x004e_d28c;
const G_PLAYERS: u32 = 0x004e_8c24;
const G_DEFAULT: u32 = 0x0046_87b0;
const G_VIEW: u32 = 0x0046_86c4;
const VIEWS: u32 = 0x004e_9bd4;
const RANK_LAST: u32 = 0x0050_2138;
const RANKS: u32 = 0x0050_213c;

// The seeded tables.
const ACT: u32 = 0x007b_0000;
const ACT_BITS: u32 = 0x007b_0100;
const COMP: u32 = 0x007b_0200;
const OBJ: u32 = 0x007b_0300;
const LIST: u32 = 0x007b_0400;
const LINK: u32 = 0x007b_0500;
const PLAYER: u32 = 0x007b_0600;
const ACT_DATA: u32 = 0x007b_1000;
const COMP_DATA: u32 = 0x007b_3000;
const BODIES: u32 = 0x007b_4000;
const SHAPES: u32 = 0x007b_5000;
const MOTIONS: u32 = 0x007b_6000;
const OBJ_DATA: u32 = 0x007b_8000;
const OBJ_BODIES: u32 = 0x007b_9000;
const TAG_TABLE: u32 = 0x007b_a000;
const TAG_DATA: u32 = 0x007b_a100;
const LIST_DATA: u32 = 0x007b_b000;
const LINK_DATA: u32 = 0x007b_c000;
const PLAYER_DATA: u32 = 0x007b_d000;
const PLAYER_BITS: u32 = 0x007b_d400;
const DEFAULT: u32 = 0x007b_d500;
const REQUEST: u32 = 0x007b_d600;
const POSITION: u32 = 0x007b_d700;
const VECTOR: u32 = 0x007b_d800;

struct Flat<'a>(&'a FlatMemory);

impl Words for Flat<'_> {
    fn get(&self, addr: u32) -> Option<u32> {
        self.0.read_u32(addr)
    }
}

fn word(m: &mut FlatMemory, a: u32, v: u32) {
    assert!(m.load(a, &v.to_le_bytes()));
}

fn half(m: &mut FlatMemory, a: u32, v: u16) {
    m.bytes[a as usize..a as usize + 2].copy_from_slice(&v.to_le_bytes());
}

fn ram() -> Option<(&'static Image, FlatMemory)> {
    let image = Image::get()?;
    let mut ram = image.ram.clone();
    ram.bytes.truncate(RAM);
    ram.bytes.resize(RAM, 0);
    Some((image, ram))
}

fn code(image: &Image, entries: &[u32]) -> lifted::Original {
    let mut code = image.original();
    for &f in entries {
        code.prime(f);
    }
    code
}

fn float(r: &mut Rng, lo: f32, hi: f32) -> f32 {
    lo + (r.u32() >> 8) as f32 / (1u32 << 24) as f32 * (hi - lo)
}

fn bits(r: &mut Rng, lo: f32, hi: f32) -> u32 {
    float(r, lo, hi).to_bits()
}

/// Each MXCSR rounding mode, each x87 rounding mode at 53-bit precision.
fn fpu(seed: u64) -> Fpu {
    Fpu { mxcsr: 0x1f80 | ((seed % 4) as u32) << 13, control: 0x027f | (((seed / 4) % 4) as u16) << 10 }
}

fn first_difference(a: &FlatMemory, b: &FlatMemory) -> Option<String> {
    a.bytes.iter().zip(&b.bytes).position(|(x, y)| x != y).map(|f| {
        let at = f as u32 & !3;
        format!("{f:#x} (word {at:#x}: lifted {:08x?}, model {:08x?})", a.read_u32(at), b.read_u32(at))
    })
}

fn clear_dead_stack(ms: [&mut FlatMemory; 2]) {
    for m in ms {
        m.bytes[(STACK - 0x1000) as usize..(STACK + 0x40) as usize].fill(0);
    }
}

/// Run the lifted original from `cpu.eip` until it returns to `EXIT`.
fn run(code: &mut lifted::Original, cpu: &mut Cpu, mem: &mut FlatMemory) {
    for _ in 0..2_000_000 {
        if cpu.eip == EXIT {
            return;
        }
        lifted::code::step(code, cpu, mem).unwrap_or_else(|e| panic!("{e}"));
    }
    panic!("the lifted entry did not return");
}

/// Call the guest function at `eip` with `gpr` (eax, ecx, edx, ebx, esp,
/// ebp, esi, edi), `args` on the stack and `xmm0`, under `fpu`.
fn call(code: &mut lifted::Original, mem: &mut FlatMemory, eip: u32, mut gpr: [u32; 8], args: &[u32], xmm0: u32, fpu: Fpu) -> Cpu {
    for (i, v) in std::iter::once(EXIT).chain(args.iter().copied()).enumerate() {
        word(mem, STACK + 4 * i as u32, v);
    }
    gpr[4] = STACK;
    let mut cpu = Cpu { gpr, eip, ..Cpu::default() };
    cpu.xmm[0] = u128::from(xmm0);
    cpu.mxcsr = fpu.mxcsr;
    cpu.x87.control = fpu.control;
    run(code, &mut cpu, mem);
    cpu
}

const KEPT: [u32; 8] = [0, 0, 0, 0x1111, 0, 0x2222, 0x3333, 0x4444];

fn apply(m: &mut FlatMemory, j: Journal) {
    for (a, v) in j.finish() {
        word(m, a, v);
    }
}

/// The seeded world: the live pool handles in order.
struct World {
    handles: Vec<u32>,
}

fn datum_header(m: &mut FlatMemory, at: u32, max: u32, size: u32, high: u32, active: u32, data: u32, bits: u32) {
    word(m, at + 0x20, max);
    word(m, at + 0x24, size);
    m.bytes[at as usize + 0x2a] = 0x03;
    word(m, at + 0x34, high);
    word(m, at + 0x38, high);
    word(m, at + 0x3c, active);
    half(m, at + 0x40, 0x9000);
    word(m, at + 0x44, data);
    word(m, at + 0x48, bits);
}

/// Components, objects, tags, lists, links, players, and a pool of `n`
/// live entries (`seed` picks the shape: how many, which component each
/// belongs to, whether the lists are full).
fn world(r: &mut Rng, m: &mut FlatMemory, seed: u64) -> World {
    let n = [3u32, 8, 15, 16, 0x1f, 0x20, 5, 15][seed as usize % 8];
    let all_one = seed % 3 == 0;
    // Tags and objects.
    word(m, G_TAGS, TAG_TABLE);
    for k in 0..4u32 {
        word(m, TAG_TABLE + 0x10 * k + 8, TAG_DATA + 0x40 * k);
        m.bytes[(TAG_DATA + 0x40 * k + 0x1a) as usize] = r.below(256) as u8;
    }
    word(m, G_OBJECTS, OBJ);
    datum_header(m, OBJ, 8, 12, 8, 8, OBJ_DATA, 0);
    for i in 0..8u32 {
        let o = OBJ_BODIES + 0x100 * i;
        word(m, OBJ_DATA + 12 * i + 8, o);
        word(m, o, 0x8000_0000 | r.below(4));
        for k in 0..3 {
            let v = if r.below(8) == 0 { 0 } else { bits(r, -9.0, 9.0) };
            word(m, o + 0x88 + 4 * k, v);
        }
    }
    // Components: bodies, motions, object, list.
    word(m, G_COMPONENTS, COMP);
    datum_header(m, COMP, 8, 0xa0, 8, 8, COMP_DATA, 0);
    for c in 0..8u32 {
        let at = COMP_DATA + 0xa0 * c;
        half(m, at, 0x8001);
        word(m, at + 4, if r.below(2) == 0 { 0x40 } else { 0 });
        word(m, at + 8, 0x8000_0000 | r.below(8));
        word(m, at + 0x20, 0x8000_0000 | c);
        for k in 0..16 {
            word(m, at + 0x30 + 4 * k, bits(r, -2.0, 2.0));
        }
        word(m, at + 0x70, BODIES + 0x200 * c);
        word(m, at + 0x7c, 0);
        word(m, at + 0x80, 0);
        word(m, at + 0x88, 0);
        word(m, at + 0x8c, 0);
        for b in 0..4u32 {
            let body = BODIES + 0x200 * c + 0x60 * b;
            let idx = c * 4 + b;
            word(m, body + 0x40, SHAPES + 0x100 * idx);
            m.bytes[(body + 0x45) as usize] = r.below(256) as u8;
            word(m, SHAPES + 0x100 * idx + 0x3c, MOTIONS + 0x100 * idx);
            for k in 0..16 {
                let v = if k % 4 == 3 && r.below(2) == 0 { 0 } else { bits(r, -3.0, 3.0) };
                word(m, MOTIONS + 0x100 * idx + 0x80 + 4 * k, v);
            }
        }
    }
    // The pool, its entries and the lists.
    word(m, G_ACTIVITY, ACT);
    datum_header(m, ACT, 0x20, 0xa0, n, n, ACT_DATA, ACT_BITS);
    word(m, ACT_BITS, if n >= 32 { u32::MAX } else { (1u32 << n) - 1 });
    word(m, G_LISTS, LIST);
    datum_header(m, LIST, 8, 0x40, 8, 8, LIST_DATA, 0);
    let mut members: Vec<Vec<u32>> = vec![Vec::new(); 8];
    let mut handles = Vec::new();
    word(m, G_LINKS, LINK);
    datum_header(m, LINK, 8, 0x18, 8, 8, LINK_DATA, 0);
    for i in 0..n {
        let at = ACT_DATA + 0xa0 * i;
        let handle = (0x8001 + i) << 16 | i;
        half(m, at, 0x8001 + i as u16);
        word(m, at + 4, bits(r, 0.0, 400.0));
        m.bytes[(at + 3) as usize] = if r.below(3) == 0 { 0xff } else { r.below(4) as u8 };
        half(m, at + 8, if r.below(4) == 0 { r.below(3) as u16 } else { 0 });
        m.bytes[(at + 0xd) as usize] = if r.below(2) == 0 { 0xff } else { 0 };
        m.bytes[(at + 0x10) as usize] = r.below(3) as u8;
        let c = if all_one { 0 } else { r.below(4) };
        word(m, at + 0x24, (0x8001 + c) << 16 | c);
        word(m, at + 0x28, u32::MAX);
        for off in [0x30, 0x34] {
            word(m, at + off, if r.below(4) == 0 { 0x8000_0000 | r.below(8) } else { u32::MAX });
        }
        for off in [0x38, 0x3c] {
            word(m, at + off, if r.below(40) == 0 { 0x8000_0001 } else { u32::MAX });
        }
        if members[c as usize].len() < 15 {
            members[c as usize].push(handle);
        }
        handles.push(handle);
    }
    for (c, list) in members.iter().enumerate() {
        let at = LIST_DATA + 0x40 * c as u32;
        half(m, at, 0x8001);
        half(m, at + 2, list.len() as u16);
        for (k, h) in list.iter().enumerate() {
            word(m, at + 4 + 4 * k as u32, *h);
        }
    }
    // The rank list.
    let last = r.below(5) as i32 - 1;
    word(m, RANK_LAST, last as u32);
    for k in 0..6u32 {
        let v = if r.below(3) == 0 || handles.is_empty() { u32::MAX } else { handles[r.below(handles.len() as u32) as usize] };
        word(m, RANKS + 4 * k, v);
    }
    // Players.
    word(m, G_PLAYERS, PLAYER);
    let count = r.below(7);
    datum_header(m, PLAYER, 8, 0x40, count, count, PLAYER_DATA, PLAYER_BITS);
    word(m, PLAYER_BITS, r.u32());
    for p in 0..8u32 {
        let at = PLAYER_DATA + 0x40 * p;
        half(m, at + 0x28, if r.below(5) == 0 { 0xffff } else { r.below(4) as u16 });
    }
    half(m, G_VIEW, if r.below(10) == 0 { 0xffff } else { 0 });
    for s in 0..4u32 {
        for k in 0..3 {
            word(m, VIEWS + 0x358 * s + 0xb8 + 4 * k, bits(r, -30.0, 30.0));
        }
    }
    word(m, G_DEFAULT, DEFAULT);
    for k in 0..3 {
        word(m, DEFAULT + 4 * k, bits(r, -1.0, 1.0));
    }
    for k in 0..3 {
        word(m, POSITION + 4 * k, bits(r, -30.0, 30.0));
    }
    World { handles }
}

/// The model's run on a journal over `before`, applied to a copy; `None`
/// when it declines.
fn model<T>(before: &FlatMemory, f: impl FnOnce(&mut Journal) -> Result<T, Fallback>) -> Option<(T, FlatMemory)> {
    let view = Flat(before);
    let mut j = Journal::new(&view);
    let out = f(&mut j).ok()?;
    let mut after = before.clone();
    apply(&mut after, j);
    Some((out, after))
}

/// `0x001201a0`: the vector scaled to length one, or the default copied.
#[test]
fn normalize_matches_the_lifted_function() {
    let Some((image, base)) = ram() else { return };
    let mut code = code(image, &[0x1201a0]);
    let mut scaled = 0;
    for seed in 0..400u64 {
        let mut r = Rng(0x1201_a000 + seed);
        let mut mem = base.clone();
        world(&mut r, &mut mem, seed);
        let scale = [1.0f32, 1e-5, 0.0, 30.0][seed as usize % 4];
        for k in 0..3 {
            word(&mut mem, VECTOR + 4 * k, (float(&mut r, -1.0, 1.0) * scale).to_bits());
        }
        let fpu = fpu(seed);
        let why = format!("seed {seed} {fpu:x?}");
        let (_, mut expected) = model(&mem, |j| pool::normalize(j, fpu, VECTOR, DEFAULT)).unwrap_or_else(|| panic!("{why}: declined"));
        let g = [VECTOR, DEFAULT, 0, 0x1111, 0, 0x2222, 0x3333, 0x4444];
        let after = call(&mut code, &mut mem, 0x1201a0, g, &[], 0, fpu);
        assert_eq!(after.gpr[4], STACK + 4, "{why}: ret");
        clear_dead_stack([&mut mem, &mut expected]);
        assert_eq!(first_difference(&mem, &expected), None, "{why}");
        scaled += u32::from(seed % 4 == 0);
    }
    assert!(scaled > 50);
}

/// `0x00227390`: the rank list's tail.
#[test]
fn trim_rank_tail_matches_the_lifted_function() {
    let Some((image, base)) = ram() else { return };
    let mut code = code(image, &[0x227390]);
    for seed in 0..300u64 {
        let mut r = Rng(0x2273_9000 + seed);
        let mut mem = base.clone();
        world(&mut r, &mut mem, seed);
        let fpu = fpu(seed);
        let why = format!("seed {seed}");
        let (got, mut expected) = model(&mem, pool::trim_rank_tail).unwrap_or_else(|| panic!("{why}: declined"));
        let after = call(&mut code, &mut mem, 0x227390, KEPT, &[], 0, fpu);
        assert_eq!(after.gpr[0], got, "{why}: eax");
        clear_dead_stack([&mut mem, &mut expected]);
        assert_eq!(first_difference(&mem, &expected), None, "{why}");
    }
}

/// `0x0022a560`: the least squared distance to a player, each kind.
#[test]
fn nearest_player_distance_matches_the_lifted_function() {
    let Some((image, base)) = ram() else { return };
    let mut code = code(image, &[0x22a560]);
    let far = base.read_u32(0x0044_a36c).unwrap();
    let mut found = 0;
    for seed in 0..600u64 {
        let mut r = Rng(0x22a5_6000 + seed);
        let mut mem = base.clone();
        world(&mut r, &mut mem, seed);
        let fpu = fpu(seed);
        let kind = (seed % 5) as u32;
        let why = format!("seed {seed} kind {kind} {fpu:x?}");
        let g = [0, 0, 0, POSITION, 0, 0x2222, 0x3333, 0x4444];
        // A kind past the jump table, with a player reached, is declined.
        let Some((got, mut expected)) = model(&mem, |j| pool::nearest_player_distance(j, fpu, POSITION, kind)) else {
            continue;
        };
        let mut lifted = mem.clone();
        let after = call(&mut code, &mut lifted, 0x22a560, g, &[kind], 0, fpu);
        assert_eq!(after.xmm[0] as u32, got, "{why}: xmm0");
        assert_eq!((after.gpr[5], after.gpr[6], after.gpr[7], after.gpr[4]), (0x2222, 0x3333, 0x4444, STACK + 8), "{why}: kept, ret 4");
        clear_dead_stack([&mut lifted, &mut expected]);
        assert_eq!(first_difference(&lifted, &expected), None, "{why}");
        found += u32::from(got != far);
    }
    assert!(found > 50, "{found} distances found");
}

/// `0x002283e0`: the speed comparison.
#[test]
fn first_is_faster_matches_the_lifted_function() {
    let Some((image, base)) = ram() else { return };
    let mut code = code(image, &[0x2283e0]);
    let mut answers = [0u32; 2];
    for seed in 0..400u64 {
        let mut r = Rng(0x2283_e000 + seed);
        let mut mem = base.clone();
        world(&mut r, &mut mem, seed);
        let fpu = fpu(seed);
        let (first, second) = if seed % 16 == 0 { (u32::MAX, 0x8001_0001) } else { (0x8001_0000 | r.below(8), 0x8001_0000 | r.below(8)) };
        let why = format!("seed {seed}");
        let (got, mut expected) = model(&mem, |j| pool::first_is_faster(j, fpu, second, first)).unwrap_or_else(|| panic!("{why}: declined"));
        let g = [second, first, 0, 0x1111, 0, 0x2222, 0x3333, 0x4444];
        let after = call(&mut code, &mut mem, 0x2283e0, g, &[], 0, fpu);
        assert_eq!(after.gpr[0] as u8, u8::from(got), "{why}: al");
        assert_eq!((after.gpr[3], after.gpr[5], after.gpr[6], after.gpr[7]), (0x1111, 0x2222, 0x3333, 0x4444), "{why}: kept");
        clear_dead_stack([&mut mem, &mut expected]);
        assert_eq!(first_difference(&mem, &expected), None, "{why}");
        answers[usize::from(got)] += 1;
    }
    assert!(answers[0] > 20 && answers[1] > 20, "{answers:?}");
}

/// `0x002281a0` (with `0x001d08e0`, `0x00141590`, `0x002da5d0`): the
/// entry's point in each component's frame.
#[test]
fn place_entry_matches_the_lifted_function() {
    let Some((image, base)) = ram() else { return };
    let mut code = code(image, &[0x2281a0, 0x1d08e0, 0x141590, 0x2da5d0, 0x2da450]);
    let mut second = 0;
    for seed in 0..500u64 {
        let mut r = Rng(0x2281_a000 + seed);
        let mut mem = base.clone();
        let w = world(&mut r, &mut mem, seed);
        let fpu = fpu(seed);
        let entry = ACT_DATA + 0xa0 * (w.handles[r.below(w.handles.len() as u32) as usize] & 0xffff);
        word(&mut mem, entry + 0x24, 0x8001_0000 | r.below(8));
        if seed % 2 == 0 {
            word(&mut mem, entry + 0x28, 0x8001_0000 | r.below(8));
            second += 1;
        }
        let view = if seed % 5 == 0 { 0x0001 } else { 0xffff };
        half(&mut mem, entry + 0x9c, view);
        for k in 0..3 {
            word(&mut mem, entry + 0x68 + 4 * k, bits(&mut r, -20.0, 20.0));
        }
        // Scale words that are zero, one and neither.
        for c in 0..8u32 {
            let m0 = MOTIONS + 0x100 * (c * 4) + 0x80;
            if seed % 3 == 1 {
                word(&mut mem, m0, 0);
            }
            if seed % 3 == 2 {
                word(&mut mem, m0, 1.0f32.to_bits());
            }
        }
        let (first_index, second_index) = (r.below(4), r.below(4));
        let why = format!("seed {seed} {fpu:x?}");
        let Some((_, mut expected)) = model(&mem, |j| pool::place_entry(j, fpu, entry, first_index, second_index)) else {
            continue;
        };
        let g = [entry, 0, 0, 0x1111, 0, 0x2222, 0x3333, 0x4444];
        let after = call(&mut code, &mut mem, 0x2281a0, g, &[first_index, second_index], 0, fpu);
        assert_eq!((after.gpr[3], after.gpr[5], after.gpr[6], after.gpr[7], after.gpr[4]), (0x1111, 0x2222, 0x3333, 0x4444, STACK + 12), "{why}: kept, ret 8");
        clear_dead_stack([&mut mem, &mut expected]);
        assert_eq!(first_difference(&mem, &expected), None, "{why}");
    }
    assert!(second > 100);
}

/// `0x002264a0`: a new entry. Run with the datum new and the hold release
/// as the model has them; a request the model declines is not compared.
#[test]
fn create_entry_matches_the_lifted_function() {
    let Some((image, base)) = ram() else { return };
    let mut code = code(image, &[0x2264a0, 0x16b840, 0x2277b0, 0x2281a0, 0x1d08e0, 0x141590, 0x2da5d0, 0x2283e0, 0x22a560, 0x1201a0]);
    let (mut compared, mut declined) = (0, 0);
    for seed in 0..400u64 {
        let mut r = Rng(0x2264_a000 + seed);
        let mut mem = base.clone();
        world(&mut r, &mut mem, seed);
        let fpu = fpu(seed);
        let kind = (seed % 4) as u32;
        word(&mut mem, REQUEST + 4, 0x8001_0000 | r.below(8));
        word(&mut mem, REQUEST + 8, r.below(4));
        half(&mut mem, REQUEST + 0xc, r.below(0x10000) as u16);
        word(&mut mem, REQUEST + 0x10, if r.below(2) == 0 { u32::MAX } else { 0x8001_0000 | r.below(8) });
        word(&mut mem, REQUEST + 0x14, r.below(4));
        half(&mut mem, REQUEST + 0x18, r.below(0x10000) as u16);
        for k in 0..3 {
            word(&mut mem, REQUEST + 0x1c + 4 * k, bits(&mut r, -30.0, 30.0));
            let scale = [1.0f32, 0.0, 1e-6][(seed % 3) as usize];
            word(&mut mem, REQUEST + 0x28 + 4 * k, (float(&mut r, -1.0, 1.0) * scale).to_bits());
        }
        // `+0x34`: a byte-owner or `-1` (which places the entry and runs the hold release).
        word(&mut mem, REQUEST + 0x34, if seed % 4 == 0 { u32::MAX } else { r.below(256) });
        word(&mut mem, REQUEST + 0x38, r.u32());
        word(&mut mem, REQUEST + 0x3c, r.u32());
        word(&mut mem, REQUEST + 0x40, r.u32());
        let why = format!("seed {seed} {fpu:x?}");
        let Some((handle, mut expected)) = model(&mem, |j| pool::create_entry(j, fpu, REQUEST, kind)) else {
            declined += 1;
            continue;
        };
        let after = call(&mut code, &mut mem, 0x2264a0, KEPT, &[REQUEST, kind], 0, fpu);
        assert_eq!(after.gpr[0], handle, "{why}: eax");
        assert_eq!((after.gpr[3], after.gpr[5], after.gpr[6], after.gpr[7], after.gpr[4]), (0x1111, 0x2222, 0x3333, 0x4444, STACK + 12), "{why}: kept, ret 8");
        clear_dead_stack([&mut mem, &mut expected]);
        assert_eq!(first_difference(&mem, &expected), None, "{why}");
        compared += 1;
    }
    assert!(compared > 100, "{compared} compared, {declined} declined");
}

/// `0x002266a0`: release an entry. An entry the model does not cover
/// (an effect link, a hold kept in the component's lists) is declined and
/// not compared.
#[test]
fn release_entry_matches_the_lifted_function() {
    let Some((image, base)) = ram() else { return };
    let mut code = code(image, &[0x2266a0, 0x16ba40, 0x2277b0]);
    let (mut compared, mut declined) = (0, 0);
    for seed in 0..600u64 {
        let mut r = Rng(0x2266_a000 + seed);
        let mut mem = base.clone();
        let w = world(&mut r, &mut mem, seed);
        let fpu = fpu(seed);
        let handle = w.handles[r.below(w.handles.len() as u32) as usize];
        let why = format!("seed {seed} {fpu:x?}");
        let Some((_, mut expected)) = model(&mem, |j| pool::release_entry(j, fpu, handle)) else {
            declined += 1;
            continue;
        };
        let after = call(&mut code, &mut mem, 0x2266a0, KEPT, &[handle], 0, fpu);
        assert_eq!((after.gpr[3], after.gpr[5], after.gpr[6], after.gpr[7], after.gpr[4]), (0x1111, 0x2222, 0x3333, 0x4444, STACK + 8), "{why}: kept, ret 4");
        clear_dead_stack([&mut mem, &mut expected]);
        assert_eq!(first_difference(&mem, &expected), None, "{why}");
        compared += 1;
    }
    assert!(compared > 150, "{compared} compared, {declined} declined");
}

/// `0x001d5500`: make room for an entry of an owner; its list full in some
/// seeds, the pool full in others.
#[test]
fn make_room_matches_the_lifted_function() {
    let Some((image, base)) = ram() else { return };
    let mut code = code(image, &[0x1d5500, 0x2266a0, 0x227390, 0x16ba40, 0x2277b0]);
    let (mut compared, mut declined, mut answers) = (0, 0, [0u32; 2]);
    for seed in 0..800u64 {
        let mut r = Rng(0x1d55_0000 + seed);
        let mut mem = base.clone();
        world(&mut r, &mut mem, seed);
        let fpu = fpu(seed);
        // The owner is a component record: bodies at `+0x70`, list handle at `+0x20`.
        let c = r.below(8);
        let owner = COMP_DATA + 0xa0 * c;
        let handle = if seed % 8 == 0 { u32::MAX } else { r.below(4) };
        let threshold = bits(&mut r, 0.0, 400.0);
        let why = format!("seed {seed} {fpu:x?}");
        let Some((got, mut expected)) = model(&mem, |j| pool::make_room(j, fpu, handle, owner, threshold)) else {
            declined += 1;
            continue;
        };
        let g = [u32::MAX, handle, 0, 0x1111, 0, 0x2222, 0x3333, 0x4444];
        let after = call(&mut code, &mut mem, 0x1d5500, g, &[owner], threshold, fpu);
        assert_eq!(after.gpr[0] as u8, u8::from(got), "{why}: al");
        assert_eq!((after.gpr[3], after.gpr[5], after.gpr[6], after.gpr[7], after.gpr[4]), (0x1111, 0x2222, 0x3333, 0x4444, STACK + 8), "{why}: kept, ret 4");
        clear_dead_stack([&mut mem, &mut expected]);
        assert_eq!(first_difference(&mem, &expected), None, "{why}");
        answers[usize::from(got)] += 1;
        compared += 1;
    }
    assert!(compared > 150 && answers[0] > 10 && answers[1] > 10, "{compared} compared, {declined} declined, {answers:?}");
}
