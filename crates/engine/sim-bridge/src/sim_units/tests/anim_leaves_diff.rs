//! The unit animation callees' typed entries (`sim_units::anim_leaves`)
//! against their lifted bodies, each run alone over the pool: `10dc70`,
//! `10eaf0`, `10ee70`, `10eea0`, `110fc0`, `111010`, `113910`, `10ee20`
//! (its tail jump to `e6800` runs as the lifted body), `10eef0` and `1103a0`.
//! The three callees left (`1d9320`, `c7070`, `1ce180`) are seeded stubs on
//! both sides, logged with the registers and stack words they read; the
//! two sides must leave the same log, the same objects, the same answer
//! (`al`, or `eax` for `10ee70`, `10eef0` and `1103a0`), the same popped
//! bytes, and the same random seed and frame words of `10eef0` and
//! `1103a0`; the lifted body must leave the x87 stack as it found it.
//!
//! Needs the user's XBE (`lifted::image`); skipped without it.

use super::*;

/// The free page's blocks: the seat vector, its descriptor and bit words,
/// and the animation block `10ee20` reads.
const VEC_AT: u32 = 0x0060_7100;
const DESC_AT: u32 = 0x0060_7200;
const BITS_AT: u32 = 0x0060_7340;
const BLOCK_AT: u32 = 0x0060_7400;

/// The channels block of the unit (`movement_fields` sets the word `+33e`).
const C: u32 = 0x2c0;

/// Each stub's registers (`eax`, `ecx`, `edx`, `ebx`, `esi`, `edi` by bit)
/// and the stack words it pops.
fn live(target: u32) -> (u8, usize) {
    match target {
        0x1d9320 => (2, 0),
        0xc7070 => (1 | 2, 0),
        0x1ce180 => (2 | 4 | 32, 3),
        t => panic!("anim_leaves_diff: no stub for callee {t:#x}"),
    }
}

/// Retail callees the kernels run inline: `10eef0`'s `10f630`.
const INLINE: [u32; 1] = [0x0010_f630];

type Log = Vec<(u32, Vec<u32>)>;

fn inputs(target: u32, r: [u32; 6], a: &[u32]) -> Vec<u32> {
    let (mask, n) = live(target);
    let mut v: Vec<u32> = (0..6).filter(|k| (mask >> k) & 1 != 0).map(|k| r[k]).collect();
    v.extend_from_slice(&a[..n]);
    v
}

/// A stub's `eax`: a function of the seed, the target, its inputs and the
/// call's index.
fn answer(seed: u64, n: usize, target: u32, i: &[u32]) -> u32 {
    let mut h = (seed ^ u64::from(target)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    for w in i {
        h = (h ^ u64::from(*w)).wrapping_mul(0x0100_0000_01b3).rotate_left(7);
    }
    h = (h ^ n as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    let v = (h >> 24) as u32;
    // `al` 0 or 1 most of the time, another byte sometimes.
    if v % 5 == 0 { v } else { v & 0xffff_ff01 }
}

/// The lifted function from `root` with `regs` and `args`; its log, `eax`
/// and `esp` at the end.
fn lifted(image: &Image, g: &mut Guest, root: u32, mut regs: [u32; 8], args: &[u32], seed: u64) -> (Log, u32, u32) {
    let mut code = image.original();
    code.prime(root);
    for p in INLINE {
        code.prime(p);
    }
    regs[4] = STACK;
    let mut cpu = Cpu { gpr: regs, eip: root, eflags: 0xa93, mxcsr: 0x1f80, ..Default::default() };
    cpu.x87.control = 0x027f;
    let x87 = ((cpu.x87.status >> 11) & 7, cpu.x87.tag);
    w32(g, STACK, HARNESS_EXIT);
    for (k, &a) in args.iter().enumerate() {
        w32(g, STACK + 4 + 4 * k as u32, a);
    }
    let mut log = Log::new();
    for _ in 0..STEPS {
        if cpu.eip == HARNESS_EXIT {
            assert_eq!(((cpu.x87.status >> 11) & 7, cpu.x87.tag), x87, "{root:#x} seed {seed}: the x87 stack");
            return (log, cpu.gpr[0], cpu.gpr[4]);
        }
        let flow = lifted::code::step(&mut code, &mut cpu, &mut OnGuest(g)).unwrap_or_else(|e| panic!("{root:#x} seed {seed}: {e}"));
        let Flow::Call { target, .. } = flow else { continue };
        if target == root || INLINE.contains(&target) {
            continue;
        }
        let sp = cpu.gpr[4];
        let a: Vec<u32> = (0..8).map(|k| g.u32(sp + 4 + 4 * k).unwrap()).collect();
        let [eax, ecx, edx, ebx, _, _, esi, edi] = cpu.gpr;
        let i = inputs(target, [eax, ecx, edx, ebx, esi, edi], &a);
        let ans = answer(seed, log.len(), target, &i);
        log.push((target, i));
        cpu.eip = g.u32(sp).unwrap();
        cpu.gpr[0] = ans;
        cpu.gpr[1] = 0x1357;
        cpu.gpr[2] = 0x2468;
        cpu.gpr[4] = sp + 4 + 4 * live(target).1 as u32;
    }
    panic!("{root:#x} seed {seed}: no end in {STEPS} steps");
}

/// The typed entry with `regs` and `args`; its log, `eax`, the bytes it
/// pops and the memory.
fn typed<F>(g: Guest, mut regs: Regs, args: &[u32], entry: impl FnOnce(Cx) -> F, seed: u64) -> (Log, u32, u32, Guest)
where
    F: std::future::Future<Output = EntryResult> + Send + 'static,
{
    let mem = Arc::new(Mutex::new(g));
    {
        let mut m = mem.lock().unwrap();
        w32(&mut m, STACK, 0xdead);
        for (k, &a) in args.iter().enumerate() {
            w32(&mut m, STACK + 4 + 4 * k as u32, a);
        }
    }
    regs.esp = STACK;
    let cx = entry::Cx::new(Arc::clone(&mem), regs);
    let mut fut: entry::EntryFuture = Box::pin(entry(cx.clone()));
    let mut log = Log::new();
    let ret;
    loop {
        assert!(log.len() < 32, "seed {seed}: the typed side never ends");
        match entry::poll(&mut fut, &cx) {
            Step::Done(r) => {
                ret = r.unwrap();
                break;
            }
            Step::Call(c) => {
                let r = [c.eax, c.ecx, c.edx, c.ebx, c.esi, c.edi].map(|v| v.unwrap_or(0));
                let mut a = c.args.clone();
                a.resize(8, 0);
                let i = inputs(c.target, r, &a);
                let ans = answer(seed, log.len(), c.target, &i);
                log.push((c.target, i));
                entry::resume(&cx, Regs { eax: ans, ecx: 0x1357, edx: 0x2468, ..regs });
            }
        }
    }
    drop(fut);
    drop(cx);
    (log, ret.eax, u32::from(ret.pop), Arc::try_unwrap(mem).ok().unwrap().into_inner().unwrap())
}

fn ram(image: &Image) -> ir::interp::FlatMemory {
    let mut ram = image.ram.clone();
    ram.bytes.truncate(RAM as usize);
    ram
}

fn same_objects(lifted: &Guest, typed: &Guest, what: &str, seed: u64) {
    let (lo, to) = (objects(lifted), objects(typed));
    if lo != to {
        let first: Vec<String> = (0..lo.len())
            .filter(|&i| lo[i] != to[i])
            .take(12)
            .map(|i| format!("{:#x}: lifted {:#04x} typed {:#04x}", ARRAY as usize + i, lo[i], to[i]))
            .collect();
        panic!("{what} seed {seed}: the objects differ: {}", first.join("; "));
    }
}

/// Registers for the lifted side that no callee reads.
const REGS: [u32; 8] = [0, 0x9876_5432, 0xfe3420, 0x7b1c, STACK, 0xaabbcc, 0x5151, 0xe37];

/// How much of `eax` a caller reads.
#[derive(Clone, Copy)]
enum Reads {
    Al,
    Eax,
}

/// One entry over `worlds` seeds: the lifted body at `root` with `regs`
/// and `args`, the typed `entry` with the same, popping `pop` bytes. The
/// cases' answers are counted: `(nonzero, all)`.
#[allow(clippy::too_many_arguments)]
fn run<F, W, E>(root: u32, what: &str, regs: impl Fn(&Guest) -> [u32; 8], args: &[u32], pop: u32, cmp: Reads, world: W, entry: E) -> (usize, usize, Log)
where
    E: Fn(Cx) -> F,
    F: std::future::Future<Output = EntryResult> + Send + 'static,
    W: Fn(&ir::interp::FlatMemory, u64) -> Guest,
{
    run_with(root, what, regs, |_| args.to_vec(), pop, cmp, world, entry)
}

/// [`run`] with stack arguments read from each case's world.
#[allow(clippy::too_many_arguments)]
fn run_with<F, W, E>(
    root: u32,
    what: &str,
    regs: impl Fn(&Guest) -> [u32; 8],
    args_of: impl Fn(&Guest) -> Vec<u32>,
    pop: u32,
    cmp: Reads,
    world: W,
    entry: E,
) -> (usize, usize, Log)
where
    E: Fn(Cx) -> F,
    F: std::future::Future<Output = EntryResult> + Send + 'static,
    W: Fn(&ir::interp::FlatMemory, u64) -> Guest,
{
    let Some(image) = Image::get() else { return (0, 0, Log::new()) };
    let ram = ram(image);
    let (mut yes, mut all, mut calls) = (0, 0, Log::new());
    for seed in 1..=400u64 {
        let mut lg = world(&ram, seed);
        let tg = world(&ram, seed);
        let r = regs(&lg);
        let args = args_of(&lg);
        let (ll, leax, esp) = lifted(image, &mut lg, root, r, &args, seed);
        assert_eq!(esp, STACK + 4 + pop, "{what} seed {seed}: the popped bytes");
        let tr = Regs { eax: r[0], ecx: r[1], edx: r[2], ebx: r[3], esi: r[6], edi: r[7], ..Default::default() };
        let (tl, teax, tpop, tg) = typed(tg, tr, &args, &entry, seed);
        assert_eq!(tpop, pop, "{what} seed {seed}: the typed entry's pop");
        assert_eq!(ll, tl, "{what} seed {seed}: the callouts");
        match cmp {
            Reads::Al => assert_eq!(leax as u8, teax as u8, "{what} seed {seed}: the answer"),
            Reads::Eax => assert_eq!(leax, teax, "{what} seed {seed}: the answer"),
        }
        same_objects(&lg, &tg, what, seed);
        assert_eq!(words(&lg, RANDOM_SEED_AT, 2), words(&tg, RANDOM_SEED_AT, 2), "{what} seed {seed}: the random stream");
        // Only `10eef0` and `1103a0` write words of their frames a caller
        // could see: the argument slot and the word kept under the return
        // address.
        if pop != 0 {
            assert_eq!(words(&lg, STACK - 4, 1), words(&tg, STACK - 4, 1), "{what} seed {seed}: the kept word");
            assert_eq!(words(&lg, STACK + 4, 1), words(&tg, STACK + 4, 1), "{what} seed {seed}: the argument slot");
        }
        yes += usize::from(leax as u8 != 0);
        all += 1;
        calls.extend(ll);
    }
    (yes, all, calls)
}

fn unit_regs(_: &Guest) -> [u32; 8] {
    let mut r = REGS;
    r[0] = handle(UNIT);
    r
}

fn floats(r: &mut Rng, set: &[f32]) -> u32 {
    set[r.below(set.len() as u32) as usize].to_bits()
}

// `10dc70`.

/// The fade, target, scales, blink byte and word `+36` of the unit's
/// channels block, the definition's rate and the random seed's word.
fn scales_world(ram: &ir::interp::FlatMemory, seed: u64) -> Guest {
    let mut g = pool_image(ram, seed);
    let mut r = Rng(seed.wrapping_mul(0x5851_f42d_4c95_7f2d) | 1);
    let c = body_at(UNIT) + C;
    w32(&mut g, c + 0x38, r.pick(&[NONE, NONE, 3]));
    w32(&mut g, c + 0x40, floats(&mut r, &[0.0, -0.0, 5.0e-5, 1.0e-4, 0.02, 0.5, 0.99, 1.0, -1.0, f32::NAN]));
    for k in 0..12 {
        let any = r.next() & 0xff;
        w8(&mut g, c + 0x50 + k, r.pick(&[0, 1, 0x7f, 0x80, 0xff, 0x40, any]) as u8);
    }
    w16(&mut g, c + 0x36, r.pick(&[0xffff, 0, 2]) as u16);
    w8(&mut g, c + 2, r.pick(&[0, 0, 1, 7, 0xff]) as u8);
    w32(&mut g, DEFS + 0x1e8, floats(&mut r, &[0.0, -1.0, 0.5, 2.0, 1.0e6, f32::NAN]));
    w32(&mut g, RANDOM_SEED_AT + 4, r.next());
    g
}

#[test]
fn the_typed_scales_step_matches_10dc70() {
    let (yes, all, _) =
        run(0x0010_dc70, "10dc70", unit_regs, &[], 0, Reads::Al, scales_world, anim_leaves::scales_step_entry);
    assert!(all == 0 || (yes > 50 && yes < all - 20), "the cases answer both ways ({yes} of {all})");
}

// `10eaf0`.

/// The rate, age, target and live index of the weights, and the bytes.
fn weights_world(ram: &ir::interp::FlatMemory, seed: u64) -> Guest {
    let mut g = pool_image(ram, seed);
    let mut r = Rng(seed.wrapping_mul(0x1405_7b7e_f767_814f) | 1);
    let c = body_at(UNIT) + C;
    w32(&mut g, c + 0x60, floats(&mut r, &[0.0, -0.5, 0.1, 0.25, 0.5, 1.0, 3.0, f32::NAN]));
    w32(&mut g, c + 0x64, floats(&mut r, &[0.0, 1.0, 2.0, 3.0, 1.0e-3, -2.0, 1.0e9]));
    w32(&mut g, c + 0x68, floats(&mut r, &[0.0, 1.0, 0.5, 2.0, -1.0]));
    w16(&mut g, c + 0x6c, r.pick(&[0, 3, 12, 13, 0xffff]) as u16);
    for k in 0..13 {
        let any = r.next() & 0xff;
        w8(&mut g, c + 0x6e + k, r.pick(&[0, 1, 0x80, 0xff, any]) as u8);
    }
    g
}

#[test]
fn the_typed_weights_blend_matches_10eaf0() {
    let (yes, all, _) =
        run(0x0010_eaf0, "10eaf0", unit_regs, &[], 0, Reads::Al, weights_world, anim_leaves::weights_blend_entry);
    assert!(all == 0 || (yes > 50 && yes < all - 20), "the cases answer both ways ({yes} of {all})");
}

// `10ee70` and `10eea0`.

/// The seat vector: its base (the bit words), descriptor and count; the
/// descriptor's byte, word and dword; the bit words.
fn vector_world(ram: &ir::interp::FlatMemory, seed: u64) -> Guest {
    let mut g = pool_image(ram, seed);
    let mut r = Rng(seed.wrapping_mul(0x2545_f491_4f6c_dd1d) | 1);
    w32(&mut g, VEC_AT, BITS_AT);
    w32(&mut g, VEC_AT + 4, DESC_AT);
    w32(&mut g, VEC_AT + 8, r.pick(&[0, 1, 31, 32, 33, 64, 0xff]));
    w8(&mut g, DESC_AT, r.pick(&[0, 4, 0xfc]) as u8);
    w16(&mut g, DESC_AT + 6, r.pick(&[0, 8, 0xfff8]) as u16);
    w32(&mut g, DESC_AT + 0xc, r.pick(&[0, 0x10, 0xffff_fff0]));
    for k in 0..48u32 {
        w32(&mut g, BITS_AT - 0x40 + 4 * k, r.next());
    }
    g
}

#[test]
fn the_typed_vector_tail_matches_10ee70() {
    let regs = |_: &Guest| {
        let mut r = REGS;
        r[2] = VEC_AT;
        r
    };
    run(0x0010_ee70, "10ee70", regs, &[], 0, Reads::Eax, vector_world, anim_leaves::vector_tail_entry);
}

#[test]
fn the_typed_vector_bit_matches_10eea0() {
    // The bit from the seed's own word: small, negative, and with high
    // bits the low word drops.
    let regs = |g: &Guest| {
        let mut r = REGS;
        let w = g.u32(BITS_AT - 0x40).unwrap();
        r[1] = [0u32, 1, 5, 31, 32, 63, 70, 0xffff, 0xffe0, 0x1234_0003][(w % 10) as usize];
        r[2] = VEC_AT;
        r
    };
    let (yes, all, _) = run(0x0010_eea0, "10eea0", regs, &[], 0, Reads::Al, vector_world, anim_leaves::vector_bit_entry);
    assert!(all == 0 || (yes > 50 && yes < all - 50), "the cases answer both ways ({yes} of {all})");
}

// `110fc0`.

fn channel_name_world(ram: &ir::interp::FlatMemory, seed: u64) -> Guest {
    let mut g = pool_image(ram, seed);
    let mut r = Rng(seed.wrapping_mul(0x9e6c_63d0_676a_9a99) | 1);
    let names = [0x0900_0008, 0x0900_0009, 0x0a00_0066, 0x0f00_067f, 0x0900_0007, 0x0900_000a, 0x0a00_0067, NONE, 0];
    w32(&mut g, body_at(UNIT) + C + 0xa4, r.pick(&names));
    g
}

#[test]
fn the_typed_channel_name_test_matches_110fc0() {
    let (yes, all, _) =
        run(0x0011_0fc0, "110fc0", unit_regs, &[], 0, Reads::Al, channel_name_world, anim_leaves::channel_name_test_entry);
    assert!(all == 0 || (yes > 50 && yes < all - 50), "the cases answer both ways ({yes} of {all})");
}

// `111010`.

/// The overlay name: members of the stop set, their neighbours, others.
fn overlay_world(ram: &ir::interp::FlatMemory, seed: u64) -> Guest {
    let mut g = pool_image(ram, seed);
    let mut r = Rng(seed.wrapping_mul(0xd6e8_feb8_6659_fd93) | 1);
    let stops = [
        0x0400_004a, 0x0400_076c, 0x0400_076d, 0x0500_0768, 0x0500_076b, 0x0600_00cc, 0x0600_00cd, 0x0700_000d, 0x0900_001f,
        0x0900_0020, 0x0a00_000f, 0x0a00_0010, 0x0a00_0040, 0x0d00_022c, 0x0e00_00c2, 0x0e00_00c3, 0x1400_05b3,
    ];
    let others = [
        0x0400_076b, 0x0400_076e, 0x0500_0767, 0x0500_076c, 0x0600_00cb, 0x0600_00ce, 0x0a00_0011, 0x0e00_00c1, NONE, 0x55,
        0x0600_06ad, 0x0700_002b, 0x0700_0542, 0x0a00_002e, 0x0c00_0074, 0x0c00_06b2,
    ];
    let name = if r.chance(2) { r.pick(&stops) } else { r.pick(&others) };
    w32(&mut g, body_at(UNIT) + u32::from(ANIM_AT) + 0x7c, name);
    g
}

#[test]
fn the_typed_overlay_allows_matches_111010() {
    let regs = |_: &Guest| {
        let mut r = REGS;
        r[1] = handle(UNIT);
        r
    };
    let (yes, all, _) = run(0x0011_1010, "111010", regs, &[], 0, Reads::Eax, overlay_world, anim_leaves::overlay_allows_entry);
    assert!(all == 0 || (yes > 30 && yes < all - 50), "the cases answer both ways ({yes} of {all})");
}

// `113910`.

#[test]
fn the_typed_timers_tick_matches_113910() {
    let (_, all, calls) =
        run(0x0011_3910, "113910", unit_regs, &[], 0, Reads::Al, pool_image, anim_leaves::timers_tick_entry);
    assert!(all == 0 || calls.len() == 5 * all, "five timers a case");
}

// `10ee20`.

/// The block's flag, its two channels' names, words and state bytes.
fn block_world(ram: &ir::interp::FlatMemory, seed: u64) -> Guest {
    let mut g = pool_image(ram, seed);
    let mut r = Rng(seed.wrapping_mul(0x8cb9_2ba7_2f3d_8dd7) | 1);
    w8(&mut g, BLOCK_AT + 0x6c, r.pick(&[0, 0, 0, 1, 2, 3]) as u8);
    for ch in [BLOCK_AT, BLOCK_AT + 0x40] {
        w32(&mut g, ch, r.pick(&[NONE, 0, 5]));
        w16(&mut g, ch + 6, r.pick(&[0xffff, 0, 3]) as u16);
        w8(&mut g, ch + 0x11, r.pick(&[0, 1, 8, 9, 2]) as u8);
        w8(&mut g, ch + 0x12, r.pick(&[0, 1, 3]) as u8);
    }
    g
}

#[test]
fn the_typed_block_done_matches_10ee20() {
    let regs = |_: &Guest| {
        let mut r = REGS;
        r[1] = BLOCK_AT;
        r
    };
    let (yes, all, _) = run(0x0010_ee20, "10ee20", regs, &[], 0, Reads::Al, block_world, anim_leaves::block_done_entry);
    assert!(all == 0 || (yes > 50 && yes < all - 50), "the cases answer both ways ({yes} of {all})");
}

// `10eef0`.

/// The body's state, the animation block's live words and state (the
/// name the state picks, sometimes), the countdown byte, `dl` and the
/// argument byte.
fn name_world(ram: &ir::interp::FlatMemory, seed: u64) -> Guest {
    let mut g = pool_image(ram, seed);
    let mut r = Rng(seed.wrapping_mul(0x6c8e_9cf5_7093_2bd5) | 1);
    let b = body_at(UNIT);
    let states = [0x0600_0086, 0x0600_0085, 0x0600_0084, 0x0400_0089, 0x0500_00cb, 0x0700_002c, 0x0700_0039, 0x0700_00c9, 0x0600_0087, 0x55];
    let state = r.pick(&states);
    w32(&mut g, b + 0x14c, state);
    let a = b + u32::from(ANIM_AT);
    w32(&mut g, a, r.pick(&[NONE, 7, 7, 7]));
    w16(&mut g, a + 6, r.pick(&[0xffff, 3, 3, 3]) as u16);
    w32(&mut g, a + 0x68, r.pick(&[NONE, 5, 5, 5]));
    w32(&mut g, a + 0x70, r.pick(&[state, state + 1, 0x0700_0101, 0x66]));
    w32(&mut g, a + 0x7c, r.next());
    w8(&mut g, b + C + 3, r.pick(&[0, 1, 4, 0x80, 0x81]) as u8);
    w32(&mut g, VEC_AT, r.pick(&[0, 1, 0x100]));
    w32(&mut g, VEC_AT + 4, r.pick(&[0, 0, 1, 0x7700]));
    g
}

#[test]
fn the_typed_default_name_matches_10eef0() {
    if Image::get().is_none() {
        return;
    }
    let mut requested = 0;
    for arg in [0u32, 1, 0x1200] {
        let regs = |g: &Guest| {
            let mut r = REGS;
            r[0] = handle(UNIT);
            r[2] = 0xabcd_ef00 | g.u32(VEC_AT).unwrap();
            r
        };
        // The kept word under the return address: the lifted side keeps
        // `ecx` there, so both start with what the typed side leaves.
        let regs_kept = |g: &Guest| {
            let mut r = regs(g);
            r[1] = g.u32(STACK - 4).unwrap();
            r
        };
        let (_, _, calls) =
            run(0x0010_eef0, "10eef0", regs_kept, &[arg], 4, Reads::Eax, name_world, anim_leaves::default_name_entry);
        if arg as u8 != 0 {
            assert!(calls.is_empty(), "10eef0 with its argument set calls nothing");
        }
        requested += calls.len();
    }
    assert!(requested > 20, "some cases request the name ({requested})");
}

// `1103a0`.

/// The names `1103a0` is asked about: those its name sets hold, and
/// others.
const ASKED: [u32; 10] =
    [0x0600_008c, 0x0400_000c, 0x0900_06b2, 0x0600_008d, 0x0c00_0043, 0x0d00_0042, 0x0900_0015, 0x0a00_0017, 0x0900_0017, 0x55];
/// Where the world keeps the name and the byte argument the case passes.
const ASK_AT: u32 = 0x0060_7500;

/// The word `+13c`, the seat bytes `+212` and `+213` and the words they
/// pick, the seated objects' word `+17c`, the animation block's flag `+14`
/// and overlay `+7c` (one of each of the switch's rules, neighbours and
/// others), and the channels block's name `+a4` and flag `+b0`; the name and byte
/// argument the case passes, at `ASK_AT`.
fn name_allowed_world(ram: &ir::interp::FlatMemory, seed: u64) -> Guest {
    let mut g = pool_image(ram, seed);
    let mut r = Rng(seed.wrapping_mul(0x4f1b_bcdc_bfa5_3e0b) | 1);
    let b = body_at(UNIT);
    w32(&mut g, b + 0x13c, r.pick(&[NONE, 0, 7, 7]));
    w8(&mut g, b + 0x212, r.pick(&[0xff, 0, 1, 2, 0x80]) as u8);
    w8(&mut g, b + 0x213, r.pick(&[0xff, 0, 1, 2]) as u8);
    let seated = [NONE, handle(UNIT), handle(DRIVER_SLOT), handle(GUNNER_SLOT), handle(VEHICLE)];
    for k in 0..3 {
        w32(&mut g, b + 0x218 + 4 * k, r.pick(&seated));
    }
    // The byte `80` picks the word 128 below `+218`.
    w32(&mut g, b + 0x18, r.pick(&seated));
    for slot in [UNIT, DRIVER_SLOT, GUNNER_SLOT, VEHICLE] {
        w16(&mut g, body_at(slot) + 0x17c, r.pick(&[0, 1, 0x7fff, 0x8000, 0xffff]) as u16);
    }
    let a = b + u32::from(ANIM_AT);
    w8(&mut g, a + 0x14, r.pick(&[0, 0x10, 0xef, 0xff]) as u8);
    let overlays = [
        0x0a00_022d, 0x0400_076c, 0x0500_076b, 0x0a00_003e, 0x1000_006c, 0x0500_0024, 0x0a00_0040, 0x0b00_05b2, 0x1400_05b3,
        0x0400_004a, 0x0500_00c3, 0x0a00_0010, 0x0a00_002d, 0x0900_06b2, 0x0800_001c, 0x0a00_001d, 0x0b00_05b8, 0x0c00_05b7,
        0x0600_008c, 0x0600_008d, 0x0c00_0043, 0x0d00_0042, 0x0700_005c, 0x0a00_000f, 0x0900_000e, 0x0a00_0011, 0x0a00_0041,
        0x0a00_000e, 0x0700_000d, NONE, 0,
    ];
    w32(&mut g, a + 0x7c, r.pick(&overlays));
    let channels = [0x0a00_022d, 0x0b00_022e, 0x0d00_022c, 0x0c00_06b3, 0x0500_000a, 0x1400_05b3, 0x0c00_0077, 0x0b00_022f, 0x55, NONE];
    w32(&mut g, b + C + 0xa4, r.pick(&channels));
    w8(&mut g, b + C + 0xb0, r.pick(&[0, 0x10, 0xff]) as u8);
    w32(&mut g, ASK_AT, r.pick(&ASKED));
    w32(&mut g, ASK_AT + 4, r.pick(&[0, 1, 0x80, 0x1234_5600]));
    g
}

#[test]
fn the_typed_name_allowed_matches_1103a0() {
    let args = |g: &Guest| vec![handle(UNIT), g.u32(ASK_AT).unwrap(), g.u32(ASK_AT + 4).unwrap()];
    let (yes, all, calls) = run_with(
        0x0011_03a0,
        "1103a0",
        |_| REGS,
        args,
        12,
        Reads::Eax,
        name_allowed_world,
        anim_leaves::name_allowed_entry,
    );
    assert_eq!(calls.len(), all, "one c7070 a case");
    assert!(all == 0 || (yes > 50 && yes < all - 50), "the cases answer both ways ({yes} of {all})");
}
