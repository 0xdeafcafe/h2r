//! The unit callouts' typed entries (`sim_units::kernels`) against their
//! lifted bodies, each run alone over the pool: `d0080`, `110ab0` (with
//! `c70b0` and `c7070` inline), `cc010` (with `10f630` inline) and `ca0b0`.
//! Each callee is a seeded stub on both sides, logged with the registers,
//! stack words and `xmm0` it reads ([`live`]); the two sides must leave the
//! same log, the same objects, the same answer and the same bytes in the
//! frame retail keeps (`cc010`'s argument slot and kept word, `ca0b0`'s
//! `0xb8` bytes of locals), and the lifted body must leave the x87 stack as
//! it found it.
//!
//! Needs the user's XBE (`lifted::image`); skipped without it.

use super::*;

const EAX: u8 = 1;
const ECX: u8 = 2;
const EDX: u8 = 4;
const EBX: u8 = 8;
const ESI: u8 = 16;
const EDI: u8 = 32;
const ALL: u8 = EAX | ECX | EDX | EBX | ESI | EDI;

/// The free page's blocks: the contact test's vector, the damage report,
/// the globals' effect block and the timed value's globals block.
const VEC_AT: u32 = 0x0060_7100;
const REPORT_AT: u32 = 0x0060_7200;
const EFFECTS_AT: u32 = 0x0060_7400;
const TIMED_AT: u32 = 0x0060_7500;

/// A guest call as the callee finds it: `eax`, `ecx`, `edx`, `ebx`, `esi`,
/// `edi`, eight stack words and `xmm0`'s low lane.
#[derive(Clone, Copy, Default)]
struct Seen {
    r: [u32; 6],
    a: [u32; 8],
    xmm0: u32,
}

/// What each callee reads: the registers (a mask in [`Seen::r`]'s order),
/// its stack words (it pops them all) and whether `xmm0`.
fn live(target: u32) -> (u8, usize, bool) {
    match target {
        0x1e3370 => (EAX | ECX | EBX | ESI | EDI, 0, false),
        0xbadc0 => (EAX, 1, false),
        0xb9dd0 => (EAX | ESI, 0, false),
        0xd6660 => (EDX, 1, false),
        0xba300 => (EAX | ECX, 0, false),
        0xd6c80 => (EAX, 2, false),
        0x176780 => (ECX | EDX | EBX | ESI | EDI, 4, true),
        0x153d10 => (ALL, 7, false),
        0xd0e60 => (EAX | EBX | ESI | EDI, 2, false),
        0xc98a0 => (ALL, 3, false),
        0x15cbf0 => (ALL, 1, false),
        0xca700 => (ALL, 6, true),
        0x1147e0 => (ALL, 4, false),
        0xc86e0 => (EAX | EBX | ESI | EDI, 1, false),
        0x1c95d0 => (EAX | ECX | EBX | ESI | EDI, 4, false),
        0x1c9c80 => (ALL, 4, false),
        0x1c9e10 => (EAX | EBX | ESI | EDI, 0, true),
        0xcaa60 => (ALL, 5, false),
        t => panic!("kernels_diff: no stub for callee {t:#x}"),
    }
}

fn inputs(target: u32, s: &Seen) -> Vec<u32> {
    let (mask, n, xmm) = live(target);
    let mut v: Vec<u32> = (0..6).filter(|k| (mask >> k) & 1 != 0).map(|k| s.r[k]).collect();
    v.extend_from_slice(&s.a[..n]);
    if xmm {
        v.push(s.xmm0);
    }
    v
}

/// One callee's answer, `eax`, and what it writes: a function of the seed,
/// the target, what it reads and the call's index, so both sides see the
/// same.
fn answer(g: &mut Guest, seed: u64, n: usize, target: u32, i: &[u32], s: &Seen) -> u32 {
    let mut h = (seed ^ u64::from(target)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    for w in i {
        h = (h ^ u64::from(*w)).wrapping_mul(0x0100_0000_01b3).rotate_left(7);
    }
    // badc0 reads the object table. ca0b0 checks a player's presence,
    // then looks up the same body again with no intervening mutation.
    // A hit followed by a miss would index player slot 0xffff at ca2b4.
    let ordinal = if target == 0xbadc0 { 0 } else { n };
    h = (h ^ ordinal as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    let v = (h >> 24) as u32;
    match target {
        // The actor writes the desired facing and answers whether it did.
        0x1e3370 => {
            for k in 0..3 {
                w32(g, s.r[1] + 4 * k, [0.0f32, 0.5, 1.0, -1.0][((v >> (2 * k)) & 3) as usize].to_bits());
            }
            (v >> 8) & 1
        }
        // The lookup: the body of the handle's slot, or none (always for a
        // none handle).
        0xbadc0 => {
            let slot = s.r[0] & 0xffff;
            if s.r[0] == NONE || slot >= SLOTS || v % 4 == 0 { 0 } else { body_at(slot) }
        }
        0xb9dd0 => {
            put_floats(g, s.r[4], v, 3);
            0
        }
        // The notice: its `0x88` bytes.
        0xd6660 => {
            for k in 0..0x22 {
                w32(g, s.r[2] + 4 * k, v.rotate_left(k));
            }
            NONE
        }
        0xba300 => {
            w32(g, s.r[0], v);
            w32(g, s.r[0] + 4, v ^ 0xffff);
            0
        }
        _ => v,
    }
}

type Log = Vec<(u32, Vec<u32>)>;

/// The lifted function from `root` with `regs` (`esp` is the stack's) and
/// `args` on the stack; its log, `eax` and `esp` at the end.
fn lifted(image: &Image, g: &mut Guest, root: u32, mut regs: [u32; 8], args: &[u32], inline: &[u32], seed: u64) -> (Log, u32, u32) {
    let mut code = image.original();
    code.prime(root);
    for &p in inline {
        code.prime(p);
    }
    regs[4] = STACK;
    let mut cpu = Cpu { gpr: regs, eip: root, eflags: 0xa93, ..Default::default() };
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
        if target == root || inline.contains(&target) {
            continue;
        }
        let sp = cpu.gpr[4];
        let a = [0, 4, 8, 12, 16, 20, 24, 28].map(|k| g.u32(sp + 4 + k).unwrap());
        let [eax, ecx, edx, ebx, _, _, esi, edi] = cpu.gpr;
        let seen = Seen { r: [eax, ecx, edx, ebx, esi, edi], a, xmm0: cpu.xmm[0] as u32 };
        let i = inputs(target, &seen);
        let ans = answer(g, seed, log.len(), target, &i, &seen);
        log.push((target, i));
        let ret = g.u32(sp).unwrap();
        cpu.gpr[0] = ans;
        cpu.gpr[1] = 0x1357;
        cpu.gpr[2] = 0x2468;
        cpu.gpr[4] = sp + 4 + 4 * live(target).1 as u32;
        cpu.eip = ret;
    }
    panic!("{root:#x} seed {seed}: no end in {STEPS} steps");
}

/// The typed entry with `regs` (`esp` the stack's) and `args`; its log,
/// `eax` and the memory.
fn typed<F>(g: Guest, mut regs: Regs, args: &[u32], entry: impl FnOnce(Cx) -> F, seed: u64) -> (Log, u32, Guest)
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
    let eax;
    loop {
        assert!(log.len() < 100, "seed {seed}: the typed side never ends");
        match entry::poll(&mut fut, &cx) {
            Step::Done(r) => {
                eax = r.unwrap().eax;
                break;
            }
            Step::Call(c) => {
                let mut g = mem.lock().unwrap();
                let mut a = [0u32; 8];
                for (k, w) in c.args.iter().take(8).enumerate() {
                    a[k] = *w;
                }
                let r = [c.eax, c.ecx, c.edx, c.ebx, c.esi, c.edi].map(|v| v.unwrap_or(0));
                let seen = Seen { r, a, xmm0: c.xmm0.map_or(0, |x| x as u32) };
                let i = inputs(c.target, &seen);
                let ans = answer(&mut g, seed, log.len(), c.target, &i, &seen);
                log.push((c.target, i));
                drop(g);
                entry::resume(&cx, Regs { eax: ans, ecx: 0x1357, edx: 0x2468, ..regs });
            }
        }
    }
    drop(fut);
    drop(cx);
    (log, eax, Arc::try_unwrap(mem).ok().unwrap().into_inner().unwrap())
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

// `d0080`.

/// The seat facing's world: the actor or none, the wander's yaw and rate
/// either side of the fold and the limits, the desired facing (the pool's).
fn facing_world(ram: &ir::interp::FlatMemory, seed: u64) -> Guest {
    let mut g = pool_image(ram, seed);
    let mut r = Rng(seed.wrapping_mul(0x6c8e_9cf5_7093_2bd5) | 1);
    let b = body_at(UNIT);
    w32(&mut g, b + 0x12c, r.pick(&[NONE, NONE, 0x1234_0001]));
    let yaw = [-7.0f32, -3.3, -1.0, 0.0, 0.25, 1.5, 3.3, 7.0];
    let rate = [-9.0f32, -6.5, -0.5, 0.0, 0.3, 1.0, 6.5, 9.0];
    w32(&mut g, b + 0x2d8, yaw[r.below(8) as usize].to_bits());
    w32(&mut g, b + 0x2dc, rate[r.below(8) as usize].to_bits());
    g
}

#[test]
fn the_typed_seat_facing_matches_d0080() {
    let Some(image) = Image::get() else { return };
    let ram = ram(image);
    let (mut steered, mut plain) = (0, 0);
    for seed in 1..=600u64 {
        let unit = handle(UNIT);
        let facing = body_at(UNIT) + 0x12c + 0x24;
        let mut lg = facing_world(&ram, seed);
        let tg = facing_world(&ram, seed);
        let mut regs = REGS;
        (regs[0], regs[3], regs[6]) = (unit, unit, facing);
        let (ll, _, esp) = lifted(image, &mut lg, points::UNIT_SEAT_FACING.base, regs, &[], &[], seed);
        assert_eq!(esp, STACK + 4, "seed {seed}: d0080 pops nothing");
        let regs = Regs { eax: unit, ebx: unit, esi: facing, ..Default::default() };
        let (tl, _, tg) = typed(tg, regs, &[], kernels::seat_facing_entry, seed);
        assert_eq!(ll, tl, "d0080 seed {seed}: the callouts");
        same_objects(&lg, &tg, "d0080", seed);
        assert_eq!(words(&lg, RANDOM_SEED_AT, 1), words(&tg, RANDOM_SEED_AT, 1), "d0080 seed {seed}: the random seed");
        if ll.is_empty() { plain += 1 } else { steered += 1 }
    }
    assert!(steered > 100 && plain > 100, "the cases ask the actor and not ({steered}, {plain})");
}

// `110ab0`.

/// The weapon hold's world: a player or none, the weapons' rounds, the
/// overlay name (the image's five, members of each set, another), the
/// animation block's bit and the channels block's name.
fn hold_world(ram: &ir::interp::FlatMemory, seed: u64) -> Guest {
    let mut g = pool_image(ram, seed);
    let mut r = Rng(seed.wrapping_mul(0x2127_599b_f432_5c37) | 1);
    let imm = |at: usize| u32::from_le_bytes(ram.bytes[at..at + 4].try_into().unwrap());
    let b = body_at(UNIT);
    w32(&mut g, b + 0x13c, r.pick(&[NONE, 0x1234]));
    for slot in [WEAPON_A, WEAPON_B] {
        w16(&mut g, body_at(slot) + 0x17c, r.pick(&[0, 1, 0xffff, 7]) as u16);
    }
    let mut names: Vec<u32> = (0..5).map(|k| imm(LINK_NAMES_AT + 4 * k)).collect();
    names.extend([0x0800_00c4, 0x0400_004a, 0x0400_076c, 0x0f00_003a, 0x0a00_022d, 0x0500_000a, 0x0500_0024, 0x1400_05b3, 0x55]);
    let a = b + u32::from(ANIM_AT);
    w32(&mut g, a + 0x7c, r.pick(&names));
    w8(&mut g, a + 0x14, r.pick(&[0, 0x10]) as u8);
    w32(&mut g, b + 0x2c0 + 0xa4, r.pick(&[0, 0x0a00_022d, 0x0d00_022c, 0x0500_000a, 0x0500_0024, 0x1100_0076]));
    g
}

#[test]
fn the_typed_weapon_hold_matches_110ab0() {
    let Some(image) = Image::get() else { return };
    let ram = ram(image);
    let mut held = 0;
    for seed in 1..=600u64 {
        let unit = handle(UNIT);
        let mut lg = hold_world(&ram, seed);
        let tg = hold_world(&ram, seed);
        let (ll, leax, esp) = lifted(image, &mut lg, points::UNIT_WEAPON_HOLD.base, REGS, &[unit], &[0xc70b0, 0xc7070], seed);
        assert_eq!(esp, STACK + 8, "seed {seed}: 110ab0 pops its argument");
        let (tl, teax, tg) = typed(tg, Regs::default(), &[unit], kernels::weapon_hold_entry, seed);
        assert!(ll.is_empty() && tl.is_empty(), "110ab0 seed {seed}: no callee");
        assert_eq!(leax as u8, teax as u8, "110ab0 seed {seed}: the answer");
        same_objects(&lg, &tg, "110ab0", seed);
        held += usize::from(leax as u8 != 0);
    }
    assert!(held > 100 && held < 500, "the cases answer both ways ({held} of 600 held)");
}

// `cc010`.

/// The contact test's world: the object (the unit or the driver), each
/// one's kind byte, its direction floats and its animation block's state
/// name, the definition's bit, and the vector.
fn contact_world(ram: &ir::interp::FlatMemory, seed: u64) -> (Guest, u32) {
    let mut g = pool_image(ram, seed);
    let mut r = Rng(seed.wrapping_mul(0x8cb9_2ba7_2f3d_8dd7) | 1);
    for slot in [UNIT, DRIVER_SLOT] {
        let b = body_at(slot);
        w8(&mut g, b + 0xaa, r.pick(&[0, 0, 1]) as u8);
        w32(&mut g, b + 0x18c, r.float());
        w32(&mut g, b + 0x190, r.float());
        w32(&mut g, b + u32::from(ANIM_AT) + 0x70, r.pick(&[0x0600_0084, 0x55, NONE]));
    }
    w8(&mut g, DEFS + 0xbe, r.pick(&[0, 0, 1]) as u8);
    w32(&mut g, VEC_AT, r.float());
    w32(&mut g, VEC_AT + 4, r.float());
    (g, handle(r.pick(&[UNIT, DRIVER_SLOT])))
}

#[test]
fn the_typed_contact_test_matches_cc010() {
    let Some(image) = Image::get() else { return };
    let ram = ram(image);
    let mut met = 0;
    for seed in 1..=600u64 {
        let (mut lg, object) = contact_world(&ram, seed);
        let (tg, _) = contact_world(&ram, seed);
        // `cc010` saves `ecx` where it keeps the overlay name: the lifted side
        // saves what the typed side leaves there.
        let mut regs = REGS;
        regs[1] = lg.u32(STACK - 4).unwrap();
        let args = [object, VEC_AT];
        let (ll, leax, esp) = lifted(image, &mut lg, points::UNIT_CONTACT_TEST.base, regs, &args, &[0x10f630], seed);
        assert_eq!(esp, STACK + 12, "seed {seed}: cc010 pops its two arguments");
        let (tl, teax, tg) = typed(tg, Regs::default(), &args, kernels::contact_test_entry, seed);
        assert_eq!(ll, tl, "cc010 seed {seed}: the callouts");
        assert_eq!(leax as u8, teax as u8, "cc010 seed {seed}: the answer");
        assert_eq!(words(&lg, STACK - 4, 1), words(&tg, STACK - 4, 1), "cc010 seed {seed}: the kept name");
        assert_eq!(words(&lg, STACK + 4, 1), words(&tg, STACK + 4, 1), "cc010 seed {seed}: the state slot");
        same_objects(&lg, &tg, "cc010", seed);
        met += usize::from(leax as u8 != 0);
    }
    assert!(met > 50 && met < 550, "the cases answer both ways ({met} of 600 met)");
}

// `ca0b0`.

/// The damage response's world: the report (its kind, flags, tag, owner,
/// source, amounts and counts), the units' bodies (the owner triple, the
/// health, the actor, the player and its local index, the injury and the
/// timed value), the definitions' floats, the globals' effect and timed
/// block, the game type and the skull byte.
fn response_world(ram: &ir::interp::FlatMemory, seed: u64) -> Guest {
    let mut g = pool_image(ram, seed);
    let mut r = Rng(seed.wrapping_mul(0xd6e8_feb8_6659_fd93) | 1);
    let f = |r: &mut Rng, set: &[f32]| set[r.below(set.len() as u32) as usize].to_bits();
    let rp = REPORT_AT;
    w8(&mut g, rp, r.pick(&[0x1d, 0x22, 0x24, 0x26, 0xdd, 0xe2, 0xe4, 0xe6, 0x05, 0xff]) as u8);
    let mut flags = r.next() << 11;
    for bit in [0u32, 2, 3, 4, 5, 6, 7, 10] {
        if r.chance(2) {
            flags |= 1 << bit;
        }
    }
    w32(&mut g, rp + 4, flags);
    w32(&mut g, rp + 8, def_handle(r.below(DEF_COUNT)));
    w32(&mut g, rp + 0xc, r.pick(&[NONE, 0x1234_0001]));
    w32(&mut g, rp + 0x10, r.pick(&[NONE, handle(DRIVER_SLOT), handle(GUNNER_SLOT)]));
    w16(&mut g, rp + 0x14, r.next() as u16);
    for k in 0..6 {
        w32(&mut g, rp + 0x18 + 4 * k, r.next());
    }
    w32(&mut g, rp + 0x34, f(&mut r, &[0.0, 0.5, 1.0, -1.0, 4.0]));
    w32(&mut g, rp + 0x38, r.float());
    w16(&mut g, rp + 0x3c, r.next() as u16);
    w16(&mut g, rp + 0x40, r.pick(&[0, 5, 0xfff0]) as u16);
    w32(&mut g, rp + 0x44, f(&mut r, &[0.0, 0.0, 1.0e-5, 0.5, 30.0, -1.0]));
    w32(&mut g, rp + 0x48, f(&mut r, &[0.0, 0.0, 1.0e-5, 0.5, 30.0, -1.0]));
    w32(&mut g, rp + 0x4c, f(&mut r, &[0.0, 0.5, 3.0, 50.0]));
    w32(&mut g, rp + 0x50, r.pick(&[0, 1, NONE, 3]));
    for slot in [UNIT, DRIVER_SLOT, GUNNER_SLOT] {
        let b = body_at(slot);
        w16(&mut g, b + 0xc2, r.next() as u16);
        w32(&mut g, b + 0xc4, r.next());
        w32(&mut g, b + 0xc8, r.next());
        w32(&mut g, b + 0xf4, r.next());
        w32(&mut g, b + 0xf8, r.next());
        w32(&mut g, b + 0xfc, f(&mut r, &[0.0, 0.0, 0.5, -1.0]));
        w32(&mut g, b + 0x100, f(&mut r, &[0.0, 0.25, -0.5]));
        w32(&mut g, b + 0x12c, r.pick(&[NONE, NONE, 7]));
        w32(&mut g, b + 0x13c, r.pick(&[NONE, 0x7001_0001, 0x7002_0002]));
        w32(&mut g, b + 0x2cc, r.float());
        w32(&mut g, b + 0x2d0, r.next());
        w32(&mut g, b + 0x2e4, f(&mut r, &[0.0, 0.25, 0.9, 2.0]));
        w16(&mut g, b + 0x2e8, r.pick(&[0, 5, 0xfffe, 0x7ff0]) as u16);
    }
    // The players' local indices, at `+28` of `0x21c`-byte records.
    for slot in 1..3 {
        w16(&mut g, PLAYER_DATA_AT + slot * 0x21c + 0x28, r.pick(&[0xffff, 0, 1]) as u16);
    }
    for d in 0..DEF_COUNT {
        let def = DEFS + d * DEF;
        w16(&mut g, def + 0x12, r.next() as u16);
        w32(&mut g, def + 0x30, r.next());
        w32(&mut g, def + 0x34, f(&mut r, &[0.0, 0.5, -1.0]));
        w32(&mut g, def + 0x38, f(&mut r, &[0.2, 2.0, -0.5, 0.7]));
        w32(&mut g, def + 0x3c, f(&mut r, &[0.1, 0.5, 1.0, -0.25]));
        w32(&mut g, def + 0x58, f(&mut r, &[0.0, 2.0, 10.0]));
        w32(&mut g, def + 0x5c, r.float());
        w32(&mut g, def + 0x60, r.float());
        w32(&mut g, def + 0x110, r.pick(&[NONE, 0x1234_0003]));
        w32(&mut g, def + 0x128, r.next());
    }
    // The globals (`[4e034c]`, the pool's delay block): the effect block, or
    // none and the word at `0x20`; the timed value's block.
    let globals = g.u32(points::GLOBALS_TAG.base).unwrap();
    w32(&mut g, globals + 0x100, r.pick(&[0, 1]));
    w32(&mut g, globals + 0x104, EFFECTS_AT);
    w32(&mut g, EFFECTS_AT + 0x2c + 0x20, def_handle(r.below(DEF_COUNT)));
    w32(&mut g, 0x20, def_handle(0));
    w32(&mut g, globals + 0x134, TIMED_AT);
    w32(&mut g, TIMED_AT + 0x84, f(&mut r, &[0.0, 0.5, 2.0]));
    w32(&mut g, TIMED_AT + 0x88, f(&mut r, &[1.0, 3.0, 10.0]));
    let game = g.u32(points::GAME_GLOBALS.base).unwrap();
    w32(&mut g, game + 8, r.pick(&[1, 2, 3]));
    w8(&mut g, 0x004f_55dd, r.pick(&[0, 1]) as u8);
    g
}

/// The callees `ca0b0` makes, each of which some case must reach.
const RESPONSE_CALLEES: [u32; 17] = [
    0xb9dd0, 0xd6660, 0xba300, 0xd6c80, 0x176780, 0xbadc0, 0x153d10, 0xd0e60, 0xc98a0, 0x15cbf0, 0xca700, 0x1147e0, 0xc86e0,
    0x1c95d0, 0x1c9c80, 0x1c9e10, 0xcaa60,
];

#[test]
fn the_typed_damage_response_matches_ca0b0() {
    let Some(image) = Image::get() else { return };
    let ram = ram(image);
    let s = STACK - damage_response_frame();
    let mut reached = std::collections::BTreeMap::<u32, usize>::new();
    for seed in 1..=800u64 {
        let mut lg = response_world(&ram, seed);
        let tg = response_world(&ram, seed);
        let args = [handle(UNIT), REPORT_AT];
        let (ll, _, esp) = lifted(image, &mut lg, points::UNIT_DAMAGE_RESPONSE.base, REGS, &args, &[], seed);
        assert_eq!(esp, STACK + 12, "seed {seed}: ca0b0 pops its two arguments");
        let (tl, _, tg) = typed(tg, Regs::default(), &args, kernels::damage_response_entry, seed);
        assert_eq!(ll, tl, "ca0b0 seed {seed}: the callouts");
        same_objects(&lg, &tg, "ca0b0", seed);
        let n = damage_response_frame() - 0x10;
        let (mut lf, mut tf) = (vec![0u8; n as usize], vec![0u8; n as usize]);
        lg.read_bytes(s + 0x10, &mut lf, 1).unwrap();
        tg.read_bytes(s + 0x10, &mut tf, 1).unwrap();
        if lf != tf {
            let first: Vec<String> = (0..lf.len())
                .filter(|&i| lf[i] != tf[i])
                .take(12)
                .map(|i| format!("S+{:#x}: lifted {:#04x} typed {:#04x}", 0x10 + i, lf[i], tf[i]))
                .collect();
            panic!("ca0b0 seed {seed}: the frame differs: {}", first.join("; "));
        }
        for (t, _) in &ll {
            *reached.entry(*t).or_default() += 1;
        }
    }
    let missed: Vec<String> = RESPONSE_CALLEES.iter().filter(|t| !reached.contains_key(t)).map(|t| format!("{t:#x}")).collect();
    assert!(missed.is_empty(), "no case reaches {} ({reached:x?})", missed.join(", "));
}

fn damage_response_frame() -> u32 {
    sim_objects::unit_update::damage_response::FRAME_BYTES
}
