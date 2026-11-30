//! Effects function entries and guest callout returns against the XBE.
//! Each case checks the next transfer, registers and memory. Skipped
//! without the image (docs/runtime/lifted/shadow-exec.md).
#![cfg(feature = "differential")]

use guest_layout::points;
use engine::sim_effects::{Port, ports};
use ir::interp::{Cpu, FlatMemory, Flow};
use lifted::Code;
use lifted::cpu::from_interp as abi_cpu;
use runtime::{Guest, TransferAbi, guest::Permissions};

const RAM: usize = 8 << 20;
const STACK: u32 = 0x007f_0000;
const EXIT: u32 = 0xffff_fffc;
const NONE: u32 = u32::MAX;
const HEADER: u32 = 0x0060_0000;
const DATA: u32 = 0x0061_0000;
const BUCKETS: u32 = 0x0062_0000;
const TRAILS: u32 = 0x0063_0000;
const TRAIL_DATA: u32 = 0x0063_1000;
const TAGS: u32 = 0x0063_2000;
const DEFINITION: u32 = 0x0063_3000;
const CASES: u32 = 8;

fn word(m: &mut FlatMemory, a: u32, v: u32) {
    assert!(m.load(a, &v.to_le_bytes()));
}

fn decal_fixture(m: &mut FlatMemory, c: &mut Cpu, case: u32) {
    word(m, 0x004e_a950, HEADER);
    word(m, 0x004e_a94c, BUCKETS);
    word(m, HEADER + 0x44, DATA);
    word(m, HEADER + 0x20, 16);
    for bucket in 0..2048 {
        word(m, BUCKETS + 4 * bucket, NONE);
    }
    // An occupied bucket on odd cases, so the old head gets its back link.
    let (mode, cluster) = [(0u32, 0u32), (1, 5), (2, 9), (3, 0x1ff)][case as usize % 4];
    if case % 2 == 1 {
        word(m, BUCKETS + (mode * 512 + cluster) * 4, 0x8100_0001);
    }
    c.gpr[2] = mode;
    c.gpr[3] = cluster;
    c.gpr[7] = 0x8200_0002;
}

fn clock_fixture(m: &mut FlatMemory, c: &mut Cpu, case: u32) {
    word(m, 0x004e_a944, TRAILS);
    word(m, TRAILS + 0x44, TRAIL_DATA);
    word(m, points::TAG_ENTRIES.base, TAGS);
    word(m, TAGS + 3 * 16 + 8, DEFINITION);
    word(m, TRAIL_DATA + 4, 3);
    let rate = [10.0f32, 5.0, 3.0, 40.0][case as usize % 4];
    word(m, DEFINITION + 4, rate.to_bits());
    m.bytes[(DEFINITION + 2) as usize] = (case % 2) as u8;
    word(m, TRAIL_DATA + 0x14, 2.0f32.to_bits());
    word(m, TRAIL_DATA + 0x24, (0.05 * (case + 1) as f32).to_bits());
    let dt = [0.27f32, 0.0, 0.016, 0.5, -0.0, 0.1, 0.0333, 0.2][case as usize];
    word(m, STACK + 4, dt.to_bits());
    c.gpr[0] = 0;
}

type Fixture = fn(&mut FlatMemory, &mut Cpu, u32);

/// To the next call or return, or to a tail jump to `stop_at`.
fn segment(code: &mut lifted::Original, cpu: &mut Cpu, mem: &mut FlatMemory, stop_at: Option<u32>) -> TransferAbi {
    for _ in 0..100_000 {
        match lifted::code::step(code, cpu, mem).unwrap_or_else(|e| panic!("{e}")) {
            Flow::Return { target } => return TransferAbi::ret(target),
            Flow::Call { target, continuation } => return TransferAbi::call(target, continuation),
            Flow::Jump { target, .. } if Some(target) == stop_at => return TransferAbi::jump(target),
            _ => {}
        }
    }
    panic!("did not reach a call or return");
}

fn matches_guest(port: &Port, prepare: Fixture) {
    matches_at(port, port.point.base, None, prepare);
}

/// [`matches_guest`] from `pc`: the entry, or one of the port's return
/// sites, with the state `prepare` builds. `stop_at` is a tail-jump target
/// the port hands the call to.
fn matches_at(port: &Port, pc: u32, stop_at: Option<u32>, prepare: Fixture) {
    let Some(image) = lifted::image::Image::get() else { return };
    let mut code = image.original();
    code.prime(port.point.base);
    for case in 0..CASES {
        let mut mem = image.ram.clone();
        mem.bytes.truncate(RAM);
        word(&mut mem, STACK, EXIT);
        let mut cpu = Cpu {
            gpr: [0x1234_5678, 0x9876_5432, 0xfe3420, 0x7b1c, STACK, 0xaabbcc, 0x5151, 0xe37],
            eip: pc,
            eflags: 0xa93,
            ..Default::default()
        };
        cpu.x87.control = 0x027f;
        cpu.mxcsr = 0x1f80;
        prepare(&mut mem, &mut cpu, case);

        let mut native = Guest::new();
        native.map_zeroed(0, RAM as u32, Permissions::RW).unwrap();
        native.write_bytes(0, &mem.bytes, 1).unwrap();
        let start = native.mappings()[0].physical_start as usize;
        let mut regs = abi_cpu(&cpu);
        let name = format!("{} at {pc:#x}", port.point.name);
        let supported = (port.supported)(&regs, &native, pc);
        let actual = supported.then(|| port.invoke(&mut regs, &mut native, pc).unwrap());
        let expected = segment(&mut code, &mut cpu, &mut mem, stop_at);
        // Compare the states where the port promises exact parity.
        let Some(actual) = actual else { continue };
        assert_eq!(actual, expected, "{name} case {case}");
        regs.eip = actual.target_pc;
        assert_eq!(regs, abi_cpu(&cpu), "{name} case {case}");
        let ram = &native.physical_ram()[start..start + RAM];
        if mem.bytes != ram {
            let first = mem.bytes.iter().zip(ram).position(|(a, b)| a != b).unwrap();
            panic!("{name} case {case}: first different byte at {first:#x}");
        }
    }
}

const DECAL_LINK: u32 = 0x0017_ce00;
const CONTRAIL_CLOCK: u32 = 0x0017_c040;

fn at(base: u32) -> &'static Port {
    ports().find(|p| p.point.base == base).expect("port registered")
}

#[test]
fn decal_link_bucket() {
    matches_guest(at(DECAL_LINK), decal_fixture);
}

#[test]
fn contrail_point_spawn_clock() {
    matches_guest(at(CONTRAIL_CLOCK), clock_fixture);
}

const PART_SWITCH: u32 = 0x0017_a8a0;
const AREA_DAMAGE: u32 = 0x000d_6c80;
const EFFECT: u32 = 0x0064_0000;
const PART: u32 = 0x0064_1000;
const POSITION: u32 = 0x0064_2000;
const DIRECTION: u32 = 0x0064_2100;

fn read32(m: &FlatMemory, a: u32) -> u32 {
    u32::from_le_bytes(m.bytes[a as usize..a as usize + 4].try_into().unwrap())
}

/// The part switch's `jpt!` arm on the lifted original, from seeded
/// effects, parts and locations: the record and the excepted object it
/// passes to the area damage `0xd6c80` equal `sim_effects::damage::record`
/// over the inputs the bridge decodes (docs/rewrites/sim-effects/effects-parts.md).
#[test]
fn damage_parts_match_lifted() {
    use sim_effects::damage::{self, Inputs};
    use sim_effects::parts::group;
    let Some(image) = lifted::image::Image::get() else { return };
    let mut code = image.original();
    code.prime(PART_SWITCH);
    code.prime(points::DAMAGE_DATA_INIT.base);
    let mut rng = lifted::image::Rng(0x5eed_0017_a8a0);
    for case in 0..64u32 {
        let mut mem = image.ram.clone();
        mem.bytes.truncate(RAM);
        let mut r = || rng.u32();
        let words = |r: &mut dyn FnMut() -> u32, n: usize| -> Vec<u32> { (0..n).map(|_| r()).collect() };
        // The effect datum, the part record and the location vectors; the
        // floats include NaN payloads and signed zeros through raw bits.
        let effect = words(&mut r, 0x60 / 4);
        for (n, w) in effect.iter().enumerate() {
            word(&mut mem, EFFECT + 4 * n as u32, *w);
        }
        word(&mut mem, PART + 8, group::DAMAGE);
        let tag = r();
        word(&mut mem, PART + 0x10, tag);
        let position = [r(), r(), if case % 4 == 0 { 0x8000_0000 } else { r() }];
        let direction = [r(), if case % 8 == 1 { 0x7fc0_1234 } else { r() }, r()];
        for n in 0..3 {
            word(&mut mem, POSITION + 4 * n as u32, position[n]);
            word(&mut mem, DIRECTION + 4 * n as u32, direction[n]);
        }
        let scale = r();
        for (n, w) in [EXIT, EFFECT, PART, POSITION, DIRECTION, scale].into_iter().enumerate() {
            word(&mut mem, STACK + 4 * n as u32, w);
        }
        let inputs = Inputs {
            tag,
            owner: [effect[0x4c / 4], effect[0x50 / 4], effect[0x54 / 4]],
            effect_1c: effect[0x1c / 4],
            effect_20: effect[0x20 / 4],
            position,
            direction,
            scale,
            word_7c: read32(&mem, damage::INIT_WORD_7C) as u16,
            word_22: read32(&mem, damage::INIT_WORD_22) as u16,
            one: read32(&mem, damage::INIT_ONE),
        };
        let mut cpu = Cpu {
            gpr: [r(), r(), r(), r(), STACK, r(), r(), r()],
            eip: PART_SWITCH,
            eflags: 0xa93,
            ..Default::default()
        };
        cpu.x87.control = 0x027f;
        cpu.mxcsr = 0x1f80;
        let mut reached = false;
        for _ in 0..10_000 {
            match lifted::code::step(&mut code, &mut cpu, &mut mem).unwrap_or_else(|e| panic!("case {case}: {e}")) {
                Flow::Call { target: AREA_DAMAGE, .. } => {
                    reached = true;
                    break;
                }
                // Only a return out of the switch is early: the callees the
                // arm steps into (the damage data init `0xd6660`) return too.
                Flow::Return { target: EXIT } => panic!("case {case}: returned from the switch before the area damage"),
                _ => {}
            }
        }
        assert!(reached, "case {case}: no area damage call");
        let esp = cpu.gpr[4];
        assert_eq!(read32(&mem, esp), 0x0017_aa4f, "case {case}: the arm's call site");
        let at = read32(&mem, esp + 4);
        assert_eq!(at, STACK - damage::RECORD_BELOW_ENTRY, "case {case}: the record's place in the frame");
        assert_eq!(esp, STACK - 0x11c, "case {case}: the arm's depth");
        let got = &mem.bytes[at as usize..at as usize + damage::SIZE];
        let want = damage::record(&inputs);
        let got: &[u8; damage::SIZE] = got.try_into().unwrap();
        let first = want.iter().zip(got).position(|(w, g)| w != g);
        assert_eq!(first, None, "case {case}: the record's first differing byte");
        assert_eq!(read32(&mem, esp + 8), damage::NO_OBJECT, "case {case}");
    }
}

// ---------------------------------------------------------------------------
// The rest of the ports: every entry, and every return site a port resumes
// at, from a seeded state. A site case starts the lifted original and the
// port at the site with the frame the guest leaves there; both consume the
// same memory and registers, so the frame need only be readable and the
// chains in it finite.
// ---------------------------------------------------------------------------

const POINTS_PTR: u32 = 0x004e_a940;
const TRAILS_PTR: u32 = 0x004e_a944;
const DECALS_PTR: u32 = 0x004e_a950;
const CLOCK_PTR: u32 = 0x0051_0c54;
const CLOCKP: u32 = 0x0064_3000;
const PHDR: u32 = 0x0064_4000;
const PDATA: u32 = 0x0064_5000;
const EHDR: u32 = 0x0064_6000;
const EDATA: u32 = 0x0064_7000;
const SYS: u32 = 0x0064_8000;
const PPH: u32 = 0x0064_a000;
const PPD: u32 = 0x0064_b000;
const EMIT: u32 = 0x0064_c000;
const LIST: u32 = 0x0064_c100;
const ZDEF: u32 = 0x0064_c200;
const YDEF: u32 = 0x0064_c300;
const BOUNDS: u32 = 0x0064_d000;
const OBJ1: u32 = 0x0064_d100;
const VTBL: u32 = 0x0064_d200;
const XOBJ: u32 = 0x0064_d300;
const SEEDS: u32 = 0x0064_e000;
const PROPS: u32 = 0x0064_e100;
const PART0: u32 = 0x0064_e200;
const EMIT0: u32 = 0x0064_e300;
const DEFN: u32 = 0x0064_f000;
const EVENTS: u32 = 0x0064_f100;

const DECAL_ROOT: u32 = 0x0017_cc60;
const DECAL_CLOCK: u32 = 0x0017_ccd0;
const DECAL_UNLINK: u32 = 0x0017_d860;
const DECAL_AFTER_CLOCK: u32 = 0x0017_cc8b;
const DECAL_AFTER_RELEASE: u32 = 0x0017_cd7b;
const DECAL_AFTER_CONVERT: u32 = 0x0017_cde4;
const DELETE_DATUM: u32 = 0x0016_ba40;
const CONTRAIL_TEARDOWN: u32 = 0x0017_c880;
const CONTRAIL_FREED: u32 = 0x0017_c8d7;
const BIRTH: u32 = 0x0024_7950;
const BIRTH_ALLOCATED: u32 = 0x0024_79a5;
const BIRTH_SYSTEM_DEF: u32 = 0x0024_79c9;
const BIRTH_PROPERTIES: u32 = 0x0024_7b74;
const EVENT_STEP: u32 = 0x0017_92b0;
const PARTICLE_UPDATE: u32 = 0x0024_7140;

const A: u32 = 0x8100_0001;
const B: u32 = 0x8200_0002;
const P: u32 = 0x8300_0003;

fn f(m: &mut FlatMemory, a: u32, v: f32) {
    word(m, a, v.to_bits());
}

fn put8(m: &mut FlatMemory, a: u32, v: u8) {
    m.bytes[a as usize] = v;
}

fn put16(m: &mut FlatMemory, a: u32, v: u16) {
    m.bytes[a as usize..a as usize + 2].copy_from_slice(&v.to_le_bytes());
}

/// `words` from `esp` up, and `esp` itself.
fn frame(m: &mut FlatMemory, c: &mut Cpu, esp: u32, words: &[u32]) {
    for (n, w) in words.iter().enumerate() {
        word(m, esp + 4 * n as u32, *w);
    }
    c.gpr[4] = esp;
}

// Decals.

fn rec(handle: u32) -> u32 {
    DATA + (handle & 0xffff) * 0x40
}

fn decal_world(m: &mut FlatMemory) {
    word(m, DECALS_PTR, HEADER);
    word(m, 0x004e_a94c, BUCKETS);
    word(m, HEADER + 0x44, DATA);
    word(m, HEADER + 0x20, 16);
    for bucket in 0..2048 {
        word(m, BUCKETS + 4 * bucket, NONE);
    }
}

fn chain(m: &mut FlatMemory, handle: u32, prev: u32, next: u32) {
    word(m, rec(handle) + 0x30, prev);
    word(m, rec(handle) + 0x34, next);
}

/// A decal alone, first, in the middle and last in its bucket, in a mode
/// and cluster, and in the cluster-less bucket.
fn unlink_fixture(m: &mut FlatMemory, c: &mut Cpu, case: u32) {
    decal_world(m);
    let (shape, mode, cluster) =
        [(0u8, 1u8, 5u16), (1, 0, 0), (2, 2, 9), (3, 3, 0x1ff), (0, 0, 0xffff), (1, 1, 0xffff), (2, 1, 7), (3, 2, 3)][case as usize];
    let head = if cluster == 0xffff { BUCKETS + 0x3800 } else { BUCKETS + (u32::from(mode) * 512 + u32::from(cluster)) * 4 };
    put16(m, rec(A) + 0x0a, cluster);
    put8(m, rec(A) + 3, mode);
    match shape {
        0 => {
            word(m, head, A);
            chain(m, A, NONE, B);
            chain(m, B, A, NONE);
        }
        1 => {
            word(m, head, A);
            chain(m, A, NONE, NONE);
        }
        2 => {
            word(m, head, P);
            chain(m, P, NONE, A);
            chain(m, A, P, B);
            chain(m, B, A, NONE);
        }
        _ => {
            word(m, head, P);
            chain(m, P, NONE, A);
            chain(m, A, P, NONE);
        }
    }
    c.gpr[0] = A;
}

#[test]
fn decal_unlink_bucket() {
    matches_at(at(DECAL_UNLINK), DECAL_UNLINK, Some(DELETE_DATUM), unlink_fixture);
}

/// The root's entry: the decal is its own root, or another's piece.
fn root_fixture(m: &mut FlatMemory, c: &mut Cpu, case: u32) {
    decal_world(m);
    word(m, rec(A) + 0x38, if case % 2 == 0 { A } else { 0x8200_0009 });
    put8(m, rec(A) + 0x27, 0x40 + 9 * case as u8);
    word(m, rec(A) + 0x3c, if case < 4 { NONE } else { B });
    c.gpr[2] = A;
}

#[test]
fn decal_root_entry() {
    matches_guest(at(DECAL_ROOT), root_fixture);
}

/// After the clock step: `al` is its answer, `esi` the root's piece chain
/// and `edi` the opacity byte the pieces take.
fn root_site_fixture(m: &mut FlatMemory, c: &mut Cpu, case: u32) {
    decal_world(m);
    frame(m, c, STACK, &[0x1111_1111, 0x2222_2222, EXIT]);
    let answer: u32 = if case >= 6 { 1 } else { 0 };
    c.gpr[0] = answer | 0x5a00;
    c.gpr[7] = 37 * case;
    c.gpr[6] = [NONE, B, B, P, B, NONE][case as usize % 6];
    word(m, rec(B) + 0x24, 0xff10_2030 ^ case);
    word(m, rec(B) + 0x3c, if case % 2 == 0 { P } else { NONE });
    word(m, rec(P) + 0x24, 0x0040_5060 + case);
    word(m, rec(P) + 0x3c, NONE);
}

#[test]
fn decal_root_after_clock() {
    matches_at(at(DECAL_ROOT), DECAL_AFTER_CLOCK, None, root_site_fixture);
}

/// A decal's clock: a skipped one, a permanent one, one fading, and ones
/// expired by age, with and without pieces and with a NaN lifetime.
fn decal_clock_fixture(m: &mut FlatMemory, c: &mut Cpu, case: u32) {
    decal_world(m);
    word(m, CLOCK_PTR, CLOCKP);
    f(m, CLOCKP + 4, 0.25);
    word(m, CLOCKP + 8, 1000);
    word(m, 0x0050_9448, 0x0064_3800);
    word(m, BUCKETS + 0x3804, 5);
    let (flags, life, window, ticks) = [
        (2u8, 1.0f32, 0.5f32, 4u32),
        (0, 0.0, 0.5, 4),
        (0, 1.0, 0.5, 3),
        (1, 1.0, 0.5, 8),
        (0, 1.0, 0.5, 8),
        (0, 1.0, 0.0, 2),
        (0, f32::NAN, 0.5, 2),
        (0, 5.0, 0.5, 4),
    ][case as usize];
    let r = rec(A);
    word(m, r + 0x18, 1000 - ticks);
    put8(m, r + 2, flags);
    f(m, r + 0x1c, life);
    f(m, r + 0x20, window);
    word(m, r + 4, 0x1234_0000 + case);
    word(m, r + 0x24, 0x00ff_8040);
    word(m, r + 0x3c, NONE);
    if case == 3 {
        word(m, r + 0x3c, B);
        put8(m, rec(B) + 2, 1);
        word(m, rec(B) + 0x3c, NONE);
    }
    c.gpr[0] = A;
}

#[test]
fn decal_clock_step_entry() {
    matches_guest(at(DECAL_CLOCK), decal_clock_fixture);
}

/// After the geometry release or the fade's float-to-integer: the four
/// saved registers, then the return; `esi` the record, `eax` the integer.
fn decal_clock_site_fixture(m: &mut FlatMemory, c: &mut Cpu, case: u32) {
    decal_world(m);
    word(m, rec(A) + 0x24, 0x00ab_cdef);
    frame(m, c, STACK, &[0x1111_1110, 0x2222_2220, 0x3333_3330, 0x4444_4440, EXIT]);
    c.gpr[6] = rec(A);
    c.gpr[0] = [0, 0x7f, 0xff, 0x80, 1, 0x1234_5678, 0xffff_ffff, 0x55][case as usize];
    c.gpr[3] = 0x101 * case;
}

#[test]
fn decal_clock_step_after_release() {
    matches_at(at(DECAL_CLOCK), DECAL_AFTER_RELEASE, None, decal_clock_site_fixture);
}

#[test]
fn decal_clock_step_after_convert() {
    matches_at(at(DECAL_CLOCK), DECAL_AFTER_CONVERT, None, decal_clock_site_fixture);
}

// Contrails.

fn point(handle: u32) -> u32 {
    PDATA + (handle & 0xffff) * 0x38
}

/// A trail of four chains of points, filled by the bits of `bits`.
fn teardown_world(m: &mut FlatMemory, bits: u32) {
    word(m, TRAILS_PTR, TRAILS);
    word(m, TRAILS + 0x44, TRAIL_DATA);
    word(m, POINTS_PTR, PHDR);
    word(m, PHDR + 0x44, PDATA);
    let trail = TRAIL_DATA + 0x48;
    for k in 0..4u32 {
        let on = (bits >> k) & 1 == 1;
        let head = 0x8100_0000 + k + 1;
        word(m, trail + 0x38 + 4 * k, if on { head } else { NONE });
        put16(m, trail + 0x30 + 2 * k, 3);
        word(m, point(head) + 0x34, if on && k == 0 && bits >= 4 { 0x8100_0005 } else { NONE });
    }
    word(m, point(0x8100_0005) + 0x34, NONE);
}

fn teardown_fixture(m: &mut FlatMemory, c: &mut Cpu, case: u32) {
    teardown_world(m, case);
    c.gpr[0] = 0x8100_0001;
}

#[test]
fn contrail_release_chains_entry() {
    matches_guest(at(CONTRAIL_TEARDOWN), teardown_fixture);
}

/// After one point goes back to the pool: the registers the walk keeps and
/// the four it saved.
fn teardown_site_fixture(m: &mut FlatMemory, c: &mut Cpu, case: u32) {
    teardown_world(m, case ^ 5);
    let trail = TRAIL_DATA + 0x48;
    let k = case % 4;
    frame(m, c, STACK, &[0x1111_1110, 0x2222_2220, 0x3333_3330, 0x4444_4440, EXIT]);
    c.gpr[2] = PHDR;
    c.gpr[7] = trail + 0x38 + 4 * k;
    c.gpr[3] = trail + 0x30 + 2 * k;
    c.gpr[5] = 4 - k;
    c.gpr[6] = if case % 2 == 0 { NONE } else { 0x8100_0005 };
}

#[test]
fn contrail_release_chains_after_free() {
    matches_at(at(CONTRAIL_TEARDOWN), CONTRAIL_FREED, None, teardown_site_fixture);
}

// Particle birth.

/// The emitter's effect: none, suspended or running; the system holds its
/// handle and an age.
fn birth_world(m: &mut FlatMemory, case: u32) {
    word(m, 0x004e_a93c, EHDR);
    word(m, EHDR + 0x44, EDATA);
    word(m, 0x0051_ec84, PPH);
    word(m, PPH + 0x44, PPD);
    let (handle, suspended) = [
        (NONE, false),
        (0x8100_0001, true),
        (0x8100_0001, false),
        (0x8100_0002, true),
        (0x8100_0002, false),
        (NONE, true),
        (0x8100_0001, false),
        (0x8100_0002, false),
    ][case as usize];
    word(m, SYS + 0x18, handle);
    if handle != NONE {
        put8(m, EDATA + 0x190 * (handle & 0xffff) + 2, if suspended { 8 } else { 0 });
    }
    f(m, SYS + 4, 0.5 * case as f32);
}

fn birth_fixture(m: &mut FlatMemory, c: &mut Cpu, case: u32) {
    birth_world(m, case);
    frame(m, c, STACK, &[EXIT, SYS, 0, 0, 0, 0, 0]);
    c.gpr[0] = PROPS;
    c.gpr[1] = EMIT0;
}

#[test]
fn particle_birth_entry() {
    matches_guest(at(BIRTH), birth_fixture);
}

/// The birth frame at a site: `0xc0` below the entry's `esp`, four saved
/// registers, then the locals, the return and the arguments.
const BIRTH_FRAME: u32 = STACK - 0xc0;

fn birth_site_world(m: &mut FlatMemory, c: &mut Cpu, case: u32) {
    birth_world(m, case);
    word(m, BIRTH_FRAME + 0xc0, EXIT);
    word(m, BIRTH_FRAME + 0xc4, SYS);
    word(m, BIRTH_FRAME + 0xc8, 0x77 + case);
    word(m, BIRTH_FRAME + 0x20, 0x8100_0003);
    c.gpr[4] = BIRTH_FRAME;
    c.gpr[7] = SYS;
    c.gpr[6] = PROPS;
    word(m, PROPS + 0x44, 0x11 * case);
}

fn birth_allocated_fixture(m: &mut FlatMemory, c: &mut Cpu, case: u32) {
    birth_site_world(m, c, case);
    c.gpr[0] = if case % 2 == 0 { NONE } else { 0x8100_0001 };
    c.gpr[2] = PPH;
}

fn birth_system_def_fixture(m: &mut FlatMemory, c: &mut Cpu, case: u32) {
    birth_site_world(m, c, case);
    word(m, 0x004e_7408, SEEDS);
    word(m, SEEDS + 4, 0x1234_5678 ^ case.wrapping_mul(0x9e37_79b9));
    word(m, PROPS + 0x48, 0x31);
    word(m, PROPS + 0x4c, 0x32);
    word(m, PROPS + 0x50, if case % 2 == 0 { PART0 } else { 0 });
    word(m, EMIT0 + 4, 0x8100_0004);
    c.gpr[5] = PART0;
    c.gpr[3] = EMIT0;
    c.gpr[0] = 0x8100_0002;
}

fn birth_properties_fixture(m: &mut FlatMemory, c: &mut Cpu, case: u32) {
    birth_site_world(m, c, case);
    c.gpr[5] = PART0;
    c.gpr[0] = case;
}

#[test]
fn particle_birth_after_allocate() {
    matches_at(at(BIRTH), BIRTH_ALLOCATED, None, birth_allocated_fixture);
}

#[test]
fn particle_birth_after_system_definition() {
    matches_at(at(BIRTH), BIRTH_SYSTEM_DEF, None, birth_system_def_fixture);
}

#[test]
fn particle_birth_after_properties() {
    matches_at(at(BIRTH), BIRTH_PROPERTIES, None, birth_properties_fixture);
}

/// Frame state after shape initialization and between its finishing calls.
fn birth_tail_fixture(m: &mut FlatMemory, c: &mut Cpu, case: u32) {
    birth_site_world(m, c, case);
    let frame = BIRTH_FRAME;
    let handle = read32(m, SYS + 0x18);
    let definition = PROPS + 0x1000;
    word(m, frame + 0x14, handle);
    word(m, frame + 0x1c, definition);
    word(m, frame + 0xc8, definition);
    word(m, frame + 0xcc, 0x8100_0008);
    f(m, frame + 0xd0, 0.3);
    f(m, frame + 0xd4, 0.6);
    f(m, frame + 0xd8, 1.3);
    word(m, definition + 4, 3);
    put16(m, definition + 0xc, (case % 2) as u16);
    put8(m, definition + 0x16, if case % 2 == 0 { 16 } else { 0 });
    word(m, definition + 0x78, if case % 2 == 0 { 8 } else { 0 });
    for (i, value) in [1.5, -2.3, 3.1, -4.2, 0.4, 0.5].into_iter().enumerate() {
        let offset = 4 * i as u32;
        f(m, PART0 + 0x1c + offset, value);
        f(m, EMIT0 + 0x34 + offset, value);
    }
    f(m, PART0 + 8, 0.2);
    f(m, PART0 + 0xc, 2.0);
    c.gpr[3] = EMIT0;
    c.gpr[5] = PART0;
    c.gpr[6] = PART0 + 0x1c;
    c.gpr[7] = definition;
}

#[test]
fn particle_birth_after_shape() {
    matches_at(at(BIRTH), 0x0024_7b8d, None, birth_tail_fixture);
}

#[test]
fn particle_birth_after_position_transform() {
    matches_at(at(BIRTH), 0x0024_7c8f, None, |m, c, case| {
        birth_tail_fixture(m, c, case);
        for (index, value) in [2.0f32, 3.0, 5.0].into_iter().enumerate() {
            c.xmm[2 + index] = u128::from(value.to_bits());
        }
    });
}

#[test]
fn particle_birth_after_velocity_transform() {
    matches_at(at(BIRTH), 0x0024_7cb8, None, |m, c, case| {
        birth_tail_fixture(m, c, case);
        word(m, BIRTH_FRAME + 0x14, POSITION);
        c.xmm[5] = u128::from(1.0f32.to_bits());
    });
}

#[test]
fn particle_birth_after_surface_query() {
    matches_at(at(BIRTH), 0x0024_7d30, None, |m, c, case| {
        birth_tail_fixture(m, c, case);
        c.gpr[0] = case % 2;
        word(m, c.gpr[4] + 0x14, POSITION);
        for axis in 0..3 {
            f(m, c.gpr[4] + 0x44 + 4 * axis, 1.0 + axis as f32);
            f(m, c.gpr[4] + 0x64 + 4 * axis, -0.5 + axis as f32);
        }
    });
}

#[test]
fn particle_birth_after_tag_lookup() {
    matches_at(at(BIRTH), 0x0024_7e32, None, |m, c, case| {
        birth_tail_fixture(m, c, case);
        c.gpr[0] = OBJ1;
        word(m, OBJ1, VTBL);
        word(m, VTBL + 0x18, 0x0022_4250);
    });
}

#[test]
fn particle_birth_after_attachment_count() {
    matches_at(at(BIRTH), 0x0024_7e4b, None, |m, c, case| {
        birth_tail_fixture(m, c, case);
        c.gpr[0] = case % 3;
        c.gpr[3] = 0;
        c.gpr[6] = OBJ1;
        word(m, OBJ1, VTBL);
        word(m, VTBL + 0x14, 0x0022_4240);
        word(m, VTBL + 0x1c, 0x0022_4260);
    });
}

#[test]
fn particle_birth_after_attachment_init() {
    matches_at(at(BIRTH), 0x0024_7ef4, None, |m, c, case| {
        birth_tail_fixture(m, c, case);
        c.gpr[6] = OBJ1;
        word(m, c.gpr[7], VTBL);
        word(m, VTBL + 0x18, 0x0022_4250);
        f(m, PART0 + 0xc, case as f32 - 2.0);
    });
}

#[test]
fn particle_birth_after_event_query() {
    matches_at(at(BIRTH), 0x0024_7f61, None, |m, c, case| {
        birth_tail_fixture(m, c, case);
        c.gpr[0] = if case % 2 == 0 { NONE } else { 3 };
    });
}

#[test]
fn particle_birth_after_attachment_lookup() {
    matches_at(at(BIRTH), 0x0024_7e7a, None, |m, c, case| {
        birth_tail_fixture(m, c, case);
        c.gpr[0] = 0x8100_0009;
    });
}

#[test]
fn particle_birth_after_attachment_allocate() {
    matches_at(at(BIRTH), 0x0024_7e81, None, |m, c, case| {
        birth_tail_fixture(m, c, case);
        word(m, 0x4e3b44, TAGS);
        word(m, TAGS + 3 * 16, if case % 2 == 0 { 0x70727433 } else { 0x5052544d });
        c.gpr[0] = if case % 2 == 0 { NONE } else { 0x8100_0001 };
    });
}

#[test]
fn particle_birth_after_attachment_tag() {
    matches_at(at(BIRTH), 0x0024_7ebe, None, |m, c, case| {
        birth_tail_fixture(m, c, case);
        c.gpr[6] = if case % 2 == 0 { NONE } else { 0x8100_0001 };
        c.gpr[3] = 1;
        word(m, c.gpr[7], VTBL);
        word(m, VTBL + 0x18, 0x0022_4250);
        word(m, 0x510c74, PHDR);
        word(m, PHDR + 0x44, PDATA);
    });
}

#[test]
fn particle_birth_after_attachment_next() {
    matches_at(at(BIRTH), 0x0024_7f4e, None, |m, c, case| {
        birth_tail_fixture(m, c, case);
        c.gpr[0] = case % 3;
        c.gpr[3] = 1;
        word(m, BIRTH_FRAME + 0x10, OBJ1);
        word(m, OBJ1, VTBL);
        word(m, VTBL + 0x14, 0x0022_4240);
        word(m, VTBL + 0x1c, 0x0022_4260);
    });
}

#[test]
fn particle_birth_after_event_position() {
    matches_at(at(BIRTH), 0x0024_7f86, None, birth_tail_fixture);
}

#[test]
fn particle_birth_after_event_system() {
    matches_at(at(BIRTH), 0x0024_7f92, None, |m, c, case| {
        birth_tail_fixture(m, c, case);
        c.gpr[0] = DEFN;
        c.gpr[6] = OBJ1;
        word(m, OBJ1, VTBL);
        word(m, VTBL + 0x14, 0x0022_4240);
    });
}

#[test]
fn particle_birth_after_event_index() {
    matches_at(at(BIRTH), 0x0024_7f9c, None, |m, c, case| {
        birth_tail_fixture(m, c, case);
        c.gpr[0] = case;
        c.gpr[6] = OBJ1;
        word(m, OBJ1, VTBL);
        word(m, VTBL + 0x10, 0x0022_4240);
    });
}

#[test]
fn particle_birth_after_event_handle() {
    matches_at(at(BIRTH), 0x0024_7fa5, None, birth_tail_fixture);
}

#[test]
fn particle_birth_after_event() {
    matches_at(at(BIRTH), 0x0024_7fb7, None, birth_tail_fixture);
}

// The effect event step.

/// The effect `0x8100_0001`: its definition holds two events; `(flags,
/// elapsed, end, dt)` per case: a negative step, a finished effect, a
/// stopped one, one still waiting, one reaching its end (with equal and
/// with different duration bounds), one started, one started and
/// suspended.
fn events_world(m: &mut FlatMemory, c: &mut Cpu, case: u32) {
    let (flags, elapsed, end, dt) = [
        (0u16, 0.0f32, 0.5f32, -0.1f32),
        (0x40, 0.0, 0.5, 0.1),
        (0x04, 0.0, 0.5, 0.1),
        (0x00, 0.0, 0.5, 0.1),
        (0x00, 0.45, 0.5, 0.1),
        (0x00, 0.45, 0.5, 0.1),
        (0x01, 0.0, 1.0, 0.1),
        (0x09, 0.0, 1.0, 0.1),
    ][case as usize];
    word(m, 0x004e_a93c, EHDR);
    word(m, EHDR + 0x44, EDATA);
    word(m, points::TAG_ENTRIES.base, TAGS);
    word(m, TAGS + 3 * 16 + 8, DEFN);
    word(m, DEFN + 0x14, 2);
    word(m, DEFN + 0x18, EVENTS);
    // Event 0 has equal duration bounds on case 4, different on the rest.
    f(m, EVENTS + 0x10, 0.25);
    f(m, EVENTS + 0x14, if case == 4 { 0.25 } else { 0.75 });
    let r = EDATA + 0x190;
    word(m, r + 4, 0x8100_0003);
    put16(m, r + 2, flags);
    put16(m, r + 0x5c, 0);
    f(m, r + 0x60, elapsed);
    f(m, r + 0x64, end);
    word(m, STACK, EXIT);
    word(m, STACK + 4, A);
    f(m, STACK + 8, dt);
    c.gpr[4] = STACK;
}

#[test]
fn effect_step_events_entry() {
    matches_guest(at(EVENT_STEP), events_world);
}

/// The loop frame: `esp` is `0x1c` below the entry's, the registers the
/// loop keeps. `eax` is the site's input.
fn events_site(m: &mut FlatMemory, c: &mut Cpu, case: u32, eax: u32) {
    events_world(m, c, case);
    c.gpr[4] = STACK - 0x1c;
    c.gpr[6] = EDATA + 0x190;
    c.gpr[5] = DEFN;
    c.gpr[7] = A;
    c.gpr[3] = case & 1;
    c.gpr[0] = eax;
}

macro_rules! event_site {
    ($name:ident, $pc:expr, $eax:expr) => {
        #[test]
        fn $name() {
            matches_at(at(EVENT_STEP), $pc, None, |m, c, case| events_site(m, c, case, $eax(case)));
        }
    };
}

event_site!(effect_step_events_after_emitters, 0x0017_93ae, |case: u32| case);
event_site!(effect_step_events_after_locations, 0x0017_93be, |case: u32| case);
event_site!(effect_step_events_after_select, 0x0017_93cc, |case: u32| [0, 1, 2, 3, NONE, 5, 1, 2][case as usize]);
event_site!(effect_step_events_after_start, 0x0017_93e0, |case: u32| case);
event_site!(effect_step_events_after_random_stream, 0x0017_9430, |case: u32| 0x0001_0000 + case);
event_site!(effect_step_events_after_parts, 0x0017_944b, |case: u32| case);
event_site!(effect_step_events_after_beams, 0x0017_9452, |case: u32| case);
event_site!(effect_step_events_after_end, 0x0017_9481, |case: u32| case % 2);

/// After the duration draw: the value is on top of the x87 stack.
#[test]
fn effect_step_events_after_duration() {
    matches_at(at(EVENT_STEP), 0x0017_9437, None, |m, c, case| {
        events_site(m, c, case, case);
        let mut value = [0u8, 0, 0, 0, 0, 0, 0, 0xc0, 0xff, 0x3f];
        value[7] |= case as u8;
        c.x87.st[7] = value;
        c.x87.status = 7 << 11;
        c.x87.tag = 0x3fff;
    });
}

// The particle system update.

/// `esp` after the update's prologue: `0x20` below the return.
const UPDATE_FRAME: u32 = STACK - 0x20;

/// `(emitter flags, particle flags, age as a fraction of its end, at rest,
/// empty list)` per case: a plain advance, an aged-out particle, one at
/// rest, one in motion, the age wrap, an emitter that is not running, an
/// empty list, a particle flagged expired. Every frame slot holds the
/// guest's meaning at its offset from [`UPDATE_FRAME`], so the sites below
/// read the same state at the `esp` the guest has there.
fn particle_world(m: &mut FlatMemory, case: u32) {
    let (e_flags, p_flags, frac, at_rest, empty) = [
        (0x08u8, 0u16, 0.0f32, false, false),
        (0x08, 0, 1.5, false, false),
        (0x08, 0x10, 0.2, true, false),
        (0x08, 0x10, 0.2, false, false),
        (0x49, 0, 1.5, false, false),
        (0x00, 0, 0.0, false, false),
        (0x08, 0x08, 0.3, false, true),
        (0x08, 1, 0.5, false, false),
    ][case as usize];
    let end = f32::from_bits(read32(m, 0x0045_dbc0));
    word(m, 0x0051_ec84, PPH);
    word(m, PPH + 0x44, PPD);
    word(m, points::TAG_ENTRIES.base, TAGS);
    word(m, TAGS + 3 * 16 + 8, DEFN);
    for (n, flags, frac, next) in [(1u32, p_flags, frac, if empty { NONE } else { 0x8100_0002 }), (2, 0, 0.1, NONE)] {
        let p = PPD + 0x40 * n;
        put16(m, p + 2, flags);
        word(m, p + 4, next);
        f(m, p + 8, end * frac);
        f(m, p + 0xc, end);
        for axis in 0..3 {
            f(m, p + 0x1c + 4 * axis, 1.5 * axis as f32 - 2.0);
            f(m, p + 0x28 + 4 * axis, if at_rest && n == 1 { 1e-5 } else { 3.0 - axis as f32 });
        }
        f(m, p + 0x34, 0.25);
        f(m, p + 0x38, 0.5);
    }
    word(m, LIST + 4, if empty { NONE } else { 0x8100_0001 });
    put8(m, EMIT + 0xc, e_flags);
    word(m, EMIT + 4, if case % 2 == 0 { 0x8100_0007 } else { NONE });
    f(m, ZDEF + 0x1c, if case % 2 == 0 { 0.0 } else { 5.0 });
    put8(m, YDEF + 0x16, 1);
    put8(m, YDEF + 0x17, (case % 2) as u8);
    word(m, YDEF + 4, 0x8100_0003);
    word(m, XOBJ + 4, if case == 5 { NONE } else { 0x8100_0003 });
    for n in 0..3u32 {
        f(m, BOUNDS + 8 * n, -1.0);
        f(m, BOUNDS + 8 * n + 4, 1.0);
    }
    word(m, OBJ1, VTBL);
    word(m, VTBL + 0x34, 0x002b_0000);
    let b = UPDATE_FRAME;
    word(m, b, 0x1111_1110);
    word(m, b + 4, 0x2222_2220);
    word(m, b + 8, if case % 3 == 0 { NONE } else { 0x8100_0002 });
    let prev = if case % 2 == 0 { 0 } else { PPD + 0x40 };
    word(m, b + 0xc, prev);
    word(m, b + 0x10, prev);
    word(m, b + 0x14, OBJ1);
    word(m, b + 0x20, EXIT);
    word(m, b + 0x24, LIST);
    word(m, b + 0x28, EMIT);
    word(m, b + 0x2c, ZDEF);
    word(m, b + 0x30, YDEF);
    f(m, b + 0x34, 0.033);
    word(m, b + 0x38, BOUNDS);
}

fn update_fixture(m: &mut FlatMemory, c: &mut Cpu, case: u32) {
    particle_world(m, case);
    c.gpr[4] = STACK;
    c.gpr[0] = XOBJ;
    c.gpr[5] = 0x5555;
}

#[test]
fn particle_system_update_entry() {
    matches_guest(at(PARTICLE_UPDATE), update_fixture);
}

/// The registers a resumed frame holds: the bounds, the particle, its
/// handle and the object the lookup answered.
fn update_site(m: &mut FlatMemory, c: &mut Cpu, case: u32, esp: u32) {
    particle_world(m, case);
    c.gpr[4] = esp;
    c.gpr[5] = BOUNDS;
    c.gpr[6] = PPD + 0x40;
    c.gpr[7] = 0x8100_0001;
    c.gpr[0] = OBJ1;
    c.gpr[2] = YDEF;
    c.gpr[3] = 1;
}

macro_rules! update_site {
    ($name:ident, $pc:expr, $esp:expr, $eax:expr) => {
        #[test]
        fn $name() {
            matches_at(at(PARTICLE_UPDATE), $pc, None, |m, c, case| {
                update_site(m, c, case, $esp);
                c.gpr[0] = $eax(case);
            });
        }
    };
}

update_site!(particle_system_update_after_lookup, 0x0024_717d, UPDATE_FRAME, |_: u32| OBJ1);
update_site!(particle_system_update_after_rest_query, 0x0024_7323, UPDATE_FRAME - 8, |case: u32| case % 2);
update_site!(particle_system_update_after_death, 0x0024_73e8, UPDATE_FRAME - 8, |case: u32| case);
update_site!(particle_system_update_after_free, 0x0024_73f5, UPDATE_FRAME - 8, |case: u32| case);
update_site!(particle_system_update_after_movement, 0x0024_744c, UPDATE_FRAME - 4, |case: u32| case);

// ---------------------------------------------------------------------------
// The event clock's leaves, typed (`sim_effects::event`): the next event
// `0x179190`, the event start `0x1782a0` (which calls the stream chooser
// `0x177c20` and the draw `0x259d0`, and ends in `0x17add0`) and the
// particle systems' clock `0x17add0`, each run to its return on the lifted
// original over a seeded effect, definition, stream and systems, then the
// kernel over a copy of the same memory. The result in `eax` and every
// byte outside the dead stack must agree; the constants (`[0x45dc50]`,
// `[0x45dbc0]`) are the image's own.
// ---------------------------------------------------------------------------

const EV_POOL_PTR: u32 = 0x004e_a93c;
const EV_STREAM_PTR: u32 = 0x004e_7408;
const EV_SYSTEMS_PTR: u32 = 0x0051_0c74;
const EV_HEADER: u32 = 0x0065_0000;
const EV_DATA: u32 = 0x0065_1000;
const EV_TAGS: u32 = 0x0065_2000;
const EV_DEF: u32 = 0x0065_3000;
const EV_EVENTS: u32 = 0x0065_4000;
const EV_STREAM: u32 = 0x0065_5000;
const EV_SYSTEMS: u32 = 0x0065_6000;
const EV_SYSTEM_DATA: u32 = 0x0065_7000;
const EV_SLOT: u32 = 2;
const EV_EFFECT: u32 = EV_DATA + EV_SLOT * 0x190;
const EV_HANDLE: u32 = 0x8001_0000 | EV_SLOT;
const EV_CASES: u32 = 96;
/// The dead stack the lifted run writes below its entry `esp`.
const EV_STACK_LOW: usize = (STACK - 0x400) as usize;
const EV_STACK_HIGH: usize = (STACK + 0x10) as usize;

/// The kernel's view of the interpreter's memory.
struct View<'a>(&'a mut FlatMemory);

impl guest_layout::memory::GuestMemory for View<'_> {
    fn read(&self, addr: u32, buf: &mut [u8]) -> Result<(), guest_layout::memory::MemFault> {
        let at = addr as usize;
        match self.0.bytes.get(at..at + buf.len()) {
            Some(s) => {
                buf.copy_from_slice(s);
                Ok(())
            }
            None => Err(guest_layout::memory::MemFault { addr, len: buf.len() as u32, write: false }),
        }
    }

    fn write(&mut self, addr: u32, data: &[u8]) -> Result<(), guest_layout::memory::MemFault> {
        let at = addr as usize;
        match self.0.bytes.get_mut(at..at + data.len()) {
            Some(s) => {
                s.copy_from_slice(data);
                Ok(())
            }
            None => Err(guest_layout::memory::MemFault { addr, len: data.len() as u32, write: true }),
        }
    }
}

/// One of `values`, seeded.
fn pick(r: &mut lifted::image::Rng, values: &[u32]) -> u32 {
    values[r.below(values.len() as u32) as usize]
}

/// One seeded effect (slot 2 of a four-slot pool), its definition and
/// stream and three chained particle systems. Returns the case's event
/// index for the start (-1 up to the count + 1).
fn event_world(m: &mut FlatMemory, r: &mut lifted::image::Rng, case: u32) -> i16 {
    word(m, EV_POOL_PTR, EV_HEADER);
    word(m, EV_HEADER + 0x24, 0x190);
    word(m, EV_HEADER + 0x38, 4);
    word(m, EV_HEADER + 0x44, EV_DATA);
    let count = 1 + r.below(5);
    // Loops (bits 1 and 9) in half the cases; the other bits are noise.
    let flags = [0u16, 1, 2, 0x200, 3, 0x203][r.below(6) as usize] | (r.u32() as u16 & 0xfc00 & !0x200);
    // Every eighth case is a free slot; every ninth has another salt.
    let salt = if case % 9 == 8 {
        0x8002
    } else if case % 8 == 7 {
        0
    } else {
        0x8001
    };
    put16(m, EV_EFFECT, salt);
    put16(m, EV_EFFECT + 2, flags);
    word(m, EV_EFFECT + 4, 0xe000_0001);
    put16(m, EV_EFFECT + 0x5c, (r.below(count + 2) as i16 - 1) as u16);
    put16(m, EV_EFFECT + 0x5e, (r.below(count + 2) as i16 - 1) as u16);
    word(m, EV_EFFECT + 0x64, pick(r, &[0, 4.0f32.to_bits(), (-1.0f32).to_bits(), 0x7fc0_1234, 0.5f32.to_bits()]));
    word(m, points::TAG_ENTRIES.base, EV_TAGS);
    word(m, EV_TAGS + 16 + 8, EV_DEF);
    word(m, EV_DEF, r.u32() & 0xff);
    put16(m, EV_DEF + 4, (r.below(count + 2) as i16 - 2) as u16);
    word(m, EV_DEF + 0x14, count);
    word(m, EV_DEF + 0x18, EV_EVENTS);
    // No chance of 1.5 or more: such an event is always skipped, and a looping
    // effect of events like that never ends, in retail either.
    let chances = [0, 0.3f32.to_bits(), 0.9f32.to_bits(), 0.99f32.to_bits(), 0x7fc0_0000, (-1.0f32).to_bits(), 0.5f32.to_bits()];
    let bounds = [0, 1.0f32.to_bits(), 2.0f32.to_bits(), 5.5f32.to_bits(), 0x7fc0_0001, 0x8000_0000, (-3.0f32).to_bits()];
    for e in 0..count {
        let at = EV_EVENTS + e * 0x38;
        word(m, at + 4, pick(r, &chances));
        let lo = pick(r, &bounds);
        word(m, at + 8, lo);
        word(m, at + 0xc, if r.below(3) == 0 { lo } else { pick(r, &bounds) });
    }
    word(m, EV_STREAM_PTR, EV_STREAM);
    word(m, EV_STREAM, r.u32());
    word(m, EV_STREAM + 4, r.u32());
    word(m, EV_SYSTEMS_PTR, EV_SYSTEMS);
    word(m, EV_SYSTEMS + 0x44, EV_SYSTEM_DATA);
    word(m, EV_EFFECT + 0xfc, if case % 5 == 4 { NONE } else { 0x8000_0000 });
    for s in 0..3u32 {
        let at = EV_SYSTEM_DATA + s * 0x54;
        word(m, at + 0x14, r.below(count + 2).wrapping_sub(1));
        put8(m, at + 0xc, r.u32() as u8);
        word(m, at + 4, r.u32());
        word(m, at + 8, r.u32());
        word(m, at + 0x38, if s < 2 { 0x8000_0000 | (s + 1) } else { NONE });
    }
    (r.below(count + 3) as i16) - 1
}

fn event_cpu(pc: u32, gpr: [u32; 8]) -> Cpu {
    let mut cpu = Cpu { gpr, eip: pc, eflags: 0xa93, ..Default::default() };
    cpu.x87.control = 0x027f;
    cpu.mxcsr = 0x1f80;
    cpu
}

/// The lifted function from `cpu` to its return at `EXIT`.
fn run_lifted(code: &mut lifted::Original, cpu: &mut Cpu, mem: &mut FlatMemory, what: &str, case: u32) {
    lifted::code::run_until(code, cpu, mem, 200_000, |c| c.eip == EXIT)
        .unwrap_or_else(|e| panic!("{what} case {case}: {e}"));
}

fn same_memory(lifted: &FlatMemory, kernel: &FlatMemory, what: &str, case: u32) {
    let (a, b) = (&lifted.bytes, &kernel.bytes);
    assert_eq!(a.len(), b.len());
    let first = (0..a.len()).find(|&i| a[i] != b[i] && !(EV_STACK_LOW..EV_STACK_HIGH).contains(&i));
    assert_eq!(first, None, "{what} case {case}: the first byte that differs");
}

#[test]
fn event_leaves_match_lifted() {
    let Some(image) = lifted::image::Image::get() else { return };
    let mut code = image.original();
    for base in [points::EFFECT_NEXT_EVENT.base, points::EFFECT_START_EVENT.base, points::EFFECT_EVENT_BEAMS.base] {
        code.prime(base);
    }
    let mut rng = lifted::image::Rng(0x5eed_0017_9190);
    for case in 0..EV_CASES {
        let mut base = image.ram.clone();
        base.bytes.truncate(RAM);
        let event = event_world(&mut base, &mut rng, case);
        let junk = [rng.u32(), rng.u32(), rng.u32(), rng.u32(), rng.u32()];

        // 179190 (effect: stack 0) -> eax, ret 4.
        let (mut a, mut b) = (base.clone(), base.clone());
        word(&mut a, STACK, EXIT);
        word(&mut a, STACK + 4, EV_EFFECT);
        let mut cpu = event_cpu(points::EFFECT_NEXT_EVENT.base, [junk[0], junk[1], junk[2], junk[3], STACK, junk[4], 0x5151, 0xe37]);
        run_lifted(&mut code, &mut cpu, &mut a, "next event", case);
        let got = sim_effects::event::next_event(&mut View(&mut b), EV_EFFECT);
        assert_eq!(got, Ok(cpu.gpr[0]), "next event case {case}: eax");
        assert_eq!(cpu.gpr[4], STACK + 8, "next event case {case}: ret 4");
        // The lifted run's frame is dead stack; the kernel's copy never
        // wrote the arguments.
        word(&mut b, STACK, EXIT);
        word(&mut b, STACK + 4, EV_EFFECT);
        same_memory(&a, &b, "next event", case);

        // 1782a0 (edx: handle, di: event).
        let (mut a, mut b) = (base.clone(), base.clone());
        word(&mut a, STACK, EXIT);
        let handle = if case % 11 == 10 { EV_HANDLE ^ 0xffff_0000 } else { EV_HANDLE };
        let regs = [junk[0], junk[1], handle, junk[3], STACK, junk[4], 0x5151, (junk[2] & 0xffff_0000) | u32::from(event as u16)];
        let mut cpu = event_cpu(points::EFFECT_START_EVENT.base, regs);
        run_lifted(&mut code, &mut cpu, &mut a, "start event", case);
        let got = sim_effects::event::start_event(&mut View(&mut b), handle, event);
        assert_eq!(got, Ok(()), "start event case {case}");
        word(&mut b, STACK, EXIT);
        same_memory(&a, &b, "start event", case);

        // 17add0 (edx: the effect's datum).
        let (mut a, mut b) = (base.clone(), base.clone());
        word(&mut a, STACK, EXIT);
        let mut cpu = event_cpu(points::EFFECT_EVENT_BEAMS.base, [junk[0], junk[1], EV_EFFECT, junk[3], STACK, junk[4], 0x5151, 0xe37]);
        run_lifted(&mut code, &mut cpu, &mut a, "beams", case);
        let got = sim_effects::event::beams(&mut View(&mut b), EV_EFFECT);
        assert_eq!(got, Ok(()), "beams case {case}");
        word(&mut b, STACK, EXIT);
        same_memory(&a, &b, "beams", case);
    }
}

// ---------------------------------------------------------------------------
// The effect end `0x177610`, the unlink `0x1773a0` and the change colour
// `0x0bad50`, typed (`sim_effects::bodies::{retire, unlink}` over a host
// that reads the interpreter's memory, and `sim_effects::tree::change_colour`
// over an objects store holding the same body), each against the lifted
// function from the same seeded world. The end's cases never reach the
// delete (an event system list head that is not -1), whose callees are the
// delete's own; its salt check `0x177590` runs on an effect with no object.
// ---------------------------------------------------------------------------

use sim_effects::bodies::{self, DeleteHost, RetireHost};

const ATTACHMENTS_PTR: u32 = 0x004e_d28c;
const LOCATIONS_PTR: u32 = 0x004e_a938;
const OBJECTS_PTR: u32 = 0x004e_0300;
const ATT_HEADER: u32 = 0x0065_8000;
const ATT_DATA: u32 = 0x0065_9000;
const OBJ_HEADER: u32 = 0x0065_a000;
const OBJ_DATA: u32 = 0x0065_b000;
const OBJ_DATUM: u32 = 0x0065_c000;
const LOC_HEADER: u32 = 0x0065_d000;
const LOC_DATA: u32 = 0x0065_e000;
const LOC_BITS: u32 = 0x0065_f000;
const OUT: u32 = 0x0066_0000;
const END_CASES: u32 = 128;

fn rd8(m: &FlatMemory, a: u32) -> u8 {
    m.bytes[a as usize]
}

fn rd16(m: &FlatMemory, a: u32) -> u16 {
    u16::from_le_bytes(m.bytes[a as usize..a as usize + 2].try_into().unwrap())
}

fn rd32(m: &FlatMemory, a: u32) -> u32 {
    u32::from_le_bytes(m.bytes[a as usize..a as usize + 4].try_into().unwrap())
}

fn block_on<T>(f: impl std::future::Future<Output = T>) -> T {
    let mut f = std::pin::pin!(f);
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    match f.as_mut().poll(&mut cx) {
        std::task::Poll::Ready(v) => v,
        std::task::Poll::Pending => panic!("the test host never answers"),
    }
}

/// The kernels' host over the interpreter's memory: the effects are the
/// fixture's pool.
struct Mem<'a>(&'a mut FlatMemory);

impl Mem<'_> {
    fn datum(&self, index: u32) -> u32 {
        EV_DATA + index * 0x190
    }
}

impl DeleteHost for Mem<'_> {
    fn count(&self) -> i32 {
        rd32(self.0, EV_HEADER + 0x38) as i32
    }
    fn salt(&self, index: u32) -> u16 {
        rd16(self.0, self.datum(index))
    }
    fn attachment(&self, index: u32) -> u32 {
        rd32(self.0, self.datum(index) + 8)
    }
    fn detach(&mut self, index: u32, attachment: u32) {
        let records = rd32(self.0, rd32(self.0, ATTACHMENTS_PTR) + 0x44);
        let at = records + (attachment & 0xffff) * 24 + 4;
        let byte = rd8(self.0, at);
        put8(self.0, at, byte | 2);
        let datum = self.datum(index);
        word(self.0, datum + 8, NONE);
    }
    async fn salt_check(&mut self, _: u32, _: u16) {
        // The fixtures' effects have no object: `177590` does nothing.
    }
    async fn release(&mut self, _: u32) {
        unreachable!("the fixtures never reach the delete");
    }
    fn location_count(&self, _: u32) -> i32 {
        rd32(self.0, EV_DEF + 0xc) as i32
    }
    fn location(&self, index: u32, slot: i32) -> u32 {
        rd32(self.0, self.datum(index) + 0x7c + 4 * slot as u32)
    }
    fn free_locations(&mut self, head: u32) {
        sim_effects::event::free_locations(&mut View(&mut *self.0), head).expect("the locations read");
    }
    fn clear_location(&mut self, index: u32, slot: i32) {
        let at = self.datum(index) + 0x7c + 4 * slot as u32;
        word(self.0, at, NONE);
    }
    async fn clear(&mut self, _: u32) {
        unreachable!("the fixtures never reach the delete");
    }
    async fn free(&mut self, _: u32) -> u32 {
        unreachable!("the fixtures never reach the delete");
    }
}

impl RetireHost for Mem<'_> {
    fn lifetime(&self, index: u32) -> u32 {
        rd32(self.0, self.datum(index) + 0xfc)
    }
    fn systems(&self, index: u32) -> u32 {
        rd32(self.0, self.datum(index) + 0x100)
    }
    fn stop_systems(&mut self, first: u32) {
        sim_effects::event::stop_systems(&mut View(&mut *self.0), first).expect("the systems read");
    }
    fn mark_stopped(&mut self, index: u32) {
        let at = self.datum(index) + 2;
        let byte = rd8(self.0, at);
        put8(self.0, at, byte | 0x44);
    }
}

/// The handle the case names: the live effect's, or one the checks refuse
/// (stale salt, none, an index past the count).
fn end_handle(case: u32) -> u32 {
    match case % 13 {
        12 => NONE,
        11 => EV_HANDLE ^ 0xffff_0000,
        10 => 0x8001_0009,
        _ => EV_HANDLE,
    }
}

#[test]
fn effect_end_matches_lifted() {
    let Some(image) = lifted::image::Image::get() else { return };
    let mut code = image.original();
    code.prime(points::EFFECT_RETIRE.base);
    let mut rng = lifted::image::Rng(0x5eed_0017_7610);
    for case in 0..END_CASES {
        let mut base = image.ram.clone();
        base.bytes.truncate(RAM);
        event_world(&mut base, &mut rng, case);
        // No object, an attachment a third of the time, event systems left,
        // and a second list of three or none.
        word(&mut base, EV_EFFECT + 0x48, NONE);
        word(&mut base, EV_EFFECT + 8, if case % 3 == 0 { 0x8000_0003 } else { NONE });
        word(&mut base, ATTACHMENTS_PTR, ATT_HEADER);
        word(&mut base, ATT_HEADER + 0x44, ATT_DATA);
        put8(&mut base, ATT_DATA + 3 * 24 + 4, rng.u32() as u8);
        word(&mut base, EV_EFFECT + 0xfc, 0x8000_0000);
        word(&mut base, EV_EFFECT + 0x100, if case % 2 == 0 { 0x8000_0000 } else { NONE });
        for s in 0..3u32 {
            let at = EV_SYSTEM_DATA + s * 0x54;
            word(&mut base, at + 0x3c, if s < 2 { 0x8000_0000 | (s + 1) } else { NONE });
            put16(&mut base, at + 0xc, rng.u32() as u16);
        }
        let junk = [rng.u32(), rng.u32(), rng.u32(), rng.u32()];
        let handle = end_handle(case);

        // 177610 (effect: eax) -> al, plain ret.
        let (mut a, mut b) = (base.clone(), base.clone());
        word(&mut a, STACK, EXIT);
        let mut cpu = event_cpu(points::EFFECT_RETIRE.base, [handle, junk[0], junk[1], junk[2], STACK, junk[3], 0x5151, 0xe37]);
        run_lifted(&mut code, &mut cpu, &mut a, "effect end", case);
        let got = block_on(bodies::retire(&mut Mem(&mut b), handle));
        assert_eq!(u32::from(got), cpu.gpr[0] & 0xff, "effect end case {case}: al");
        assert_eq!(cpu.gpr[4], STACK + 4, "effect end case {case}: ret");
        word(&mut b, STACK, EXIT);
        same_memory(&a, &b, "effect end", case);
    }
}

#[test]
fn effect_unlink_matches_lifted() {
    let Some(image) = lifted::image::Image::get() else { return };
    let mut code = image.original();
    code.prime(0x0017_73a0);
    let mut rng = lifted::image::Rng(0x5eed_0017_73a0);
    for case in 0..END_CASES {
        let mut base = image.ram.clone();
        base.bytes.truncate(RAM);
        event_world(&mut base, &mut rng, case);
        // The locations' pool: six live locations, chains 0-1-2 and 3-4, and
        // a lone 5.
        word(&mut base, LOCATIONS_PTR, LOC_HEADER);
        word(&mut base, LOC_HEADER + 0x20, 8);
        word(&mut base, LOC_HEADER + 0x24, 0x3c);
        word(&mut base, LOC_HEADER + 0x34, 6);
        word(&mut base, LOC_HEADER + 0x38, 6);
        word(&mut base, LOC_HEADER + 0x3c, 6);
        word(&mut base, LOC_HEADER + 0x40, 0x8007);
        word(&mut base, LOC_HEADER + 0x44, LOC_DATA);
        word(&mut base, LOC_HEADER + 0x48, LOC_BITS);
        word(&mut base, LOC_BITS, 0b11_1111);
        let links = [0x8002_0001u32, 0x8003_0002, NONE, 0x8005_0004, NONE, NONE];
        for (i, next) in links.into_iter().enumerate() {
            let at = LOC_DATA + i as u32 * 0x3c;
            put16(&mut base, at, 0x8001 + i as u16);
            word(&mut base, at + 4, next);
        }
        let chains = [0x8001_0000u32, 0x8004_0003, 0x8006_0005];
        for slot in 0..5u32 {
            let head = if slot < 3 && rng.below(3) != 0 { chains[slot as usize] } else { NONE };
            word(&mut base, EV_EFFECT + 0x7c + 4 * slot, head);
        }
        // A count of chains from -1 to 5.
        word(&mut base, EV_DEF + 0xc, rng.below(7).wrapping_sub(1));
        let junk = [rng.u32(), rng.u32(), rng.u32(), rng.u32()];
        let handle = end_handle(case);

        // 1773a0 (effect: eax), plain ret.
        let (mut a, mut b) = (base.clone(), base.clone());
        word(&mut a, STACK, EXIT);
        let mut cpu = event_cpu(0x0017_73a0, [handle, junk[0], junk[1], junk[2], STACK, junk[3], 0x5151, 0xe37]);
        run_lifted(&mut code, &mut cpu, &mut a, "effect unlink", case);
        bodies::unlink(&mut Mem(&mut b), handle);
        assert_eq!(cpu.gpr[4], STACK + 4, "effect unlink case {case}: ret");
        word(&mut b, STACK, EXIT);
        same_memory(&a, &b, "effect unlink", case);
    }
}

#[test]
fn change_colour_matches_lifted() {
    let Some(image) = lifted::image::Image::get() else { return };
    let mut code = image.original();
    code.prime(0x000b_ad50);
    let mut rng = lifted::image::Rng(0x5eed_000b_ad50);
    for case in 0..END_CASES {
        let mut base = image.ram.clone();
        base.bytes.truncate(RAM);
        // One object, slot 0: its datum holds a table of `n` colours' two
        // halves at body +0x200 (a size that is not a whole number of
        // pairs rounds down).
        let n = rng.below(5);
        let size = n * 24 + [0, 5, 23][rng.below(3) as usize];
        word(&mut base, OBJECTS_PTR, OBJ_HEADER);
        word(&mut base, OBJ_HEADER + 0x44, OBJ_DATA);
        word(&mut base, OBJ_DATA + 8, OBJ_DATUM);
        put16(&mut base, OBJ_DATUM + 0x124, size as u16);
        put16(&mut base, OBJ_DATUM + 0x126, 0x200);
        let mut record = sim_objects::ObjectRecord::with_core(guest_layout::object::header::ACTIVE, 1, 0x400);
        record.set_body_u16(0x124, size as u16);
        record.set_body_u16(0x126, 0x200);
        for i in 0..(2 * n * 3) {
            let value = rng.u32();
            word(&mut base, OBJ_DATUM + 0x200 + 4 * i, value);
            record.set_body_u32(0x200 + 4 * i as usize, value);
        }
        let mut objects = sim_objects::ObjectTable::default();
        let handle = objects.alloc(record).expect("one object");
        // The salt is not compared on either side.
        let object = handle.raw() ^ (rng.u32() & 0xffff_0000);
        let function = rng.below(n + 3) as i32 - 1;
        let junk = [rng.u32(), rng.u32(), rng.u32()];
        for i in 0..3 {
            word(&mut base, OUT + 4 * i, junk[i as usize]);
        }

        // bad50 (eax: object, edi: function, esi: out), plain ret.
        let mut a = base.clone();
        word(&mut a, STACK, EXIT);
        let mut cpu = event_cpu(0x000b_ad50, [object, junk[0], junk[1], junk[2], STACK, 0x2222, OUT, function as u32]);
        run_lifted(&mut code, &mut cpu, &mut a, "change colour", case);
        let want = [rd32(&a, OUT), rd32(&a, OUT + 4), rd32(&a, OUT + 8)];
        let got = sim_effects::tree::change_colour(&objects, object, function).unwrap_or(junk);
        assert_eq!(got, want, "change colour case {case}: n {n} size {size} function {function}");
    }
}

// ---------------------------------------------------------------------------
// The lifecycle kernels (`sim_effects::lifecycle`): the location search
// `0x17ae50`, the attachment `0x18a750`, the sound loop gain `0x0c40f0`, the
// release `0x1771a0` and the stop `0x177310`, each against the lifted
// function from one seeded world (locations, attachments, sound loops, an
// effect and its definition). The stop runs the typed kernel over an
// `Effect` record read from the same datum and writes the record back.
// ---------------------------------------------------------------------------

use guest_layout::RecordImage;

const SOUND_LOOPS_PTR: u32 = 0x004e_031c;
const LF_TAG_2: u32 = 0x0066_5000;
const LF_TAG_3: u32 = 0x0066_5100;
const LF_PARTS: u32 = 0x0066_1000;
const LF_LOOPS_HEADER: u32 = 0x0066_2000;
const LF_LOOPS_DATA: u32 = 0x0066_3000;
const LF_LOOPS_BITS: u32 = 0x0066_4000;
const LF_ATT_BITS: u32 = ATT_HEADER + 0x100;
const LF_OBJECT: u32 = 0x7001_0002;
const LOOP_GROUP: u32 = 0x7464_746c;
const LF_CASES: u32 = 128;

/// An effect (slot 2, always live), its definition and events, six
/// locations with random flag words and chains from the effect's heads, an
/// attachment array of four slots, a sound loop array of four slots, and
/// two more tags.
fn lifecycle_world(m: &mut FlatMemory, r: &mut lifted::image::Rng, case: u32) {
    event_world(m, r, case);
    put16(m, EV_EFFECT, 0x8001);
    word(m, EV_EFFECT + 0x48, if case % 7 == 6 { NONE } else { LF_OBJECT });
    word(m, EV_EFFECT + 8, if case % 4 == 3 { 0x8000_0003 } else { NONE });
    // Tags 2 and 3 are the loops' tags; the word at `+2` of their data is
    // zero or not.
    word(m, EV_TAGS + 32 + 8, LF_TAG_2);
    word(m, EV_TAGS + 48 + 8, LF_TAG_3);
    put16(m, LF_TAG_2 + 2, [0, 0, 1][r.below(3) as usize]);
    put16(m, LF_TAG_3 + 2, [0, 0, 1][r.below(3) as usize]);
    // The definition: loop source and chain.
    word(m, EV_DEF + 0x20, if r.below(5) == 0 { NONE } else { r.u32() | 1 });
    put16(m, EV_DEF + 0x24, if r.below(6) == 0 { 0xffff } else { r.below(4) as u16 });
    // Events' parts.
    let count = rd32(m, EV_DEF + 0x14);
    for e in 0..count {
        let at = EV_EVENTS + e * 0x38;
        let parts = r.below(4);
        word(m, at + 0x18, parts);
        word(m, at + 0x1c, LF_PARTS + e * 0x100);
        for p in 0..4u32 {
            let part = LF_PARTS + e * 0x100 + p * 0x38;
            word(m, part + 0xc, pick(r, &[LOOP_GROUP, LOOP_GROUP, 0x1111_1111]));
            word(m, part + 0x10, pick(r, &[0x8000_0002, 0x8000_0003, 0x8000_0002, NONE]));
        }
    }
    // Locations: six, chains 0-1-2, 3-4 and 5, flag words at `+2`.
    word(m, LOCATIONS_PTR, LOC_HEADER);
    word(m, LOC_HEADER + 0x20, 8);
    word(m, LOC_HEADER + 0x24, 0x3c);
    word(m, LOC_HEADER + 0x34, 6);
    word(m, LOC_HEADER + 0x38, 6);
    word(m, LOC_HEADER + 0x3c, 6);
    word(m, LOC_HEADER + 0x40, 0x8007);
    word(m, LOC_HEADER + 0x44, LOC_DATA);
    word(m, LOC_HEADER + 0x48, LOC_BITS);
    word(m, LOC_BITS, 0b11_1111);
    let links = [0x8002_0001u32, 0x8003_0002, NONE, 0x8005_0004, NONE, NONE];
    for (i, next) in links.into_iter().enumerate() {
        let at = LOC_DATA + i as u32 * 0x3c;
        put16(m, at, 0x8001 + i as u16);
        word(m, at + 4, next);
        put16(m, at + 2, pick(r, &[0, 0x8000, 0xffff, 0x1234, 0x8001]) as u16);
    }
    let chains = [0x8001_0000u32, 0x8004_0003, 0x8006_0005];
    for slot in 0..4u32 {
        let head = if slot < 3 && r.below(4) != 0 { chains[slot as usize] } else { NONE };
        word(m, EV_EFFECT + 0x7c + 4 * slot, head);
    }
    // Attachments: four slots, a random prefix live.
    let high = r.below(5);
    word(m, ATTACHMENTS_PTR, ATT_HEADER);
    word(m, ATT_HEADER + 0x20, 4);
    word(m, ATT_HEADER + 0x24, 24);
    word(m, ATT_HEADER + 0x34, 0);
    word(m, ATT_HEADER + 0x38, high);
    word(m, ATT_HEADER + 0x44, ATT_DATA);
    word(m, ATT_HEADER + 0x48, LF_ATT_BITS);
    put16(m, ATT_HEADER + 0x40, 0x8005);
    let mut bits = 0u32;
    let mut live = 0;
    for i in 0..4u32 {
        let alive = i < high && r.below(3) != 0;
        put16(m, ATT_DATA + i * 24, if alive { 0x8001 + i as u16 } else { 0 });
        if alive {
            bits |= 1 << i;
            live += 1;
        }
    }
    word(m, ATT_HEADER + 0x3c, live);
    word(m, LF_ATT_BITS, bits);
    // Sound loops: four slots, a random prefix live; tag 2 or 3, this
    // effect's object or another, a random gain.
    let high = r.below(5);
    word(m, SOUND_LOOPS_PTR, LF_LOOPS_HEADER);
    word(m, LF_LOOPS_HEADER + 0x20, 4);
    word(m, LF_LOOPS_HEADER + 0x24, 0x110);
    word(m, LF_LOOPS_HEADER + 0x38, high);
    word(m, LF_LOOPS_HEADER + 0x44, LF_LOOPS_DATA);
    word(m, LF_LOOPS_HEADER + 0x48, LF_LOOPS_BITS);
    put8(m, LF_LOOPS_HEADER + 0x29, u8::from(case % 11 != 10));
    let mut bits = 0u32;
    for i in 0..4u32 {
        let alive = i < high && r.below(4) != 0;
        let at = LF_LOOPS_DATA + i * 0x110;
        put16(m, at, if alive { 0x8001 + i as u16 } else { 0 });
        if alive {
            bits |= 1 << i;
        }
        word(m, at + 8, pick(r, &[0x8000_0002, 0x8000_0003, 0x8000_0002]));
        word(m, at + 0xc, pick(r, &[LF_OBJECT, LF_OBJECT, 0x7001_0009]));
        word(m, at + 0x10, pick(r, &[0, 0.5f32.to_bits(), 1.0f32.to_bits(), 0x7fc0_0000, (-1.0f32).to_bits()]));
    }
    word(m, LF_LOOPS_BITS, bits);
}

fn kernel_ok<T: std::fmt::Debug>(what: &str, case: u32, r: Result<T, guest_layout::memory::MemFault>) -> T {
    r.unwrap_or_else(|e| panic!("{what} case {case}: the kernel faulted: {e:?}"))
}

#[test]
fn lifecycle_leaves_match_lifted() {
    let Some(image) = lifted::image::Image::get() else { return };
    let mut code = image.original();
    for entry in [0x0017_ae50, 0x0018_a750, 0x000c_40f0, 0x0017_71a0] {
        code.prime(entry);
    }
    let mut rng = lifted::image::Rng(0x5eed_0017_ae50);
    for case in 0..LF_CASES {
        let mut base = image.ram.clone();
        base.bytes.truncate(RAM);
        lifecycle_world(&mut base, &mut rng, case);
        let junk = [rng.u32(), rng.u32(), rng.u32(), rng.u32(), rng.u32()];

        // 17ae50 (a: stack 0, head: stack 1, mode: stack 2) -> eax, ret 12.
        let (mut a, mut b) = (base.clone(), base.clone());
        let head = [0x8001_0000u32, 0x8004_0003, 0x8006_0005, NONE][rng.below(4) as usize];
        let mode = pick(&mut rng, &[1, 3, 0, 2, 0xffff, 0x8001]);
        let mode_word = (junk[4] & 0xffff_0000) | mode;
        word(&mut a, OUT, head);
        word(&mut a, STACK, EXIT);
        word(&mut a, STACK + 4, EV_EFFECT);
        word(&mut a, STACK + 8, OUT);
        word(&mut a, STACK + 12, mode_word);
        let mut cpu = event_cpu(0x0017_ae50, [junk[0], junk[1], junk[2], junk[3], STACK, junk[4], 0x5151, 0xe37]);
        run_lifted(&mut code, &mut cpu, &mut a, "find location", case);
        let mut at = head;
        let got = kernel_ok("find location", case, sim_effects::lifecycle::find_location(&View(&mut b), &mut at, mode as u16 as i16));
        assert_eq!(got, cpu.gpr[0], "find location case {case}: eax");
        assert_eq!(cpu.gpr[4], STACK + 16, "find location case {case}: ret 12");
        assert_eq!(rd32(&a, OUT), at, "find location case {case}: the head");
        word(&mut b, OUT, at);
        word(&mut b, STACK, EXIT);
        word(&mut b, STACK + 4, EV_EFFECT);
        word(&mut b, STACK + 8, OUT);
        word(&mut b, STACK + 12, mode_word);
        same_memory(&a, &b, "find location", case);

        // 18a750 (source: esi, owner: stack 0) -> eax, ret 4.
        let (mut a, mut b) = (base.clone(), base.clone());
        let source = if case % 9 == 8 { NONE } else { junk[0] | 1 };
        word(&mut a, STACK, EXIT);
        word(&mut a, STACK + 4, EV_HANDLE);
        let mut cpu = event_cpu(0x0018_a750, [junk[1], junk[2], junk[3], junk[4], STACK, 0x2222, source, 0x3333]);
        run_lifted(&mut code, &mut cpu, &mut a, "attach", case);
        let got = kernel_ok("attach", case, sim_effects::lifecycle::attach(&mut View(&mut b), source, EV_HANDLE));
        assert_eq!(got, cpu.gpr[0], "attach case {case}: eax");
        assert_eq!(cpu.gpr[4], STACK + 8, "attach case {case}: ret 4");
        word(&mut b, STACK, EXIT);
        word(&mut b, STACK + 4, EV_HANDLE);
        same_memory(&a, &b, "attach", case);

        // 0c40f0 (tag: stack 0, object: stack 1, xmm1: gain) ret 8.
        let (mut a, mut b) = (base.clone(), base.clone());
        let tag = pick(&mut rng, &[0x8000_0002, 0x8000_0003, NONE]);
        let object = pick(&mut rng, &[LF_OBJECT, 0x7001_0009, NONE]);
        let gain = pick(&mut rng, &[0, 0.5f32.to_bits(), 2.0f32.to_bits(), (-3.0f32).to_bits(), 0x7fc0_0000, 1.0f32.to_bits()]);
        word(&mut a, STACK, EXIT);
        word(&mut a, STACK + 4, tag);
        word(&mut a, STACK + 8, object);
        let mut cpu = event_cpu(0x000c_40f0, [junk[0], junk[1], junk[2], junk[3], STACK, junk[4], 0x5151, 0xe37]);
        cpu.xmm[1] = u128::from(gain);
        run_lifted(&mut code, &mut cpu, &mut a, "loop gain", case);
        kernel_ok("loop gain", case, sim_effects::lifecycle::set_loop_gain(&mut View(&mut b), tag, object, gain));
        assert_eq!(cpu.gpr[4], STACK + 12, "loop gain case {case}: ret 8");
        word(&mut b, STACK, EXIT);
        word(&mut b, STACK + 4, tag);
        word(&mut b, STACK + 8, object);
        same_memory(&a, &b, "loop gain", case);

        // 1771a0 (effect datum: stack 0) ret 4.
        let (mut a, mut b) = (base.clone(), base.clone());
        word(&mut a, STACK, EXIT);
        word(&mut a, STACK + 4, EV_EFFECT);
        let mut cpu = event_cpu(0x0017_71a0, [junk[0], junk[1], junk[2], junk[3], STACK, junk[4], 0x5151, 0xe37]);
        run_lifted(&mut code, &mut cpu, &mut a, "release", case);
        let (tag, object) = (rd32(&b, EV_EFFECT + 4), rd32(&b, EV_EFFECT + 0x48));
        kernel_ok("release", case, sim_effects::lifecycle::release(&mut View(&mut b), tag, object));
        assert_eq!(cpu.gpr[4], STACK + 8, "release case {case}: ret 4");
        word(&mut b, STACK, EXIT);
        word(&mut b, STACK + 4, EV_EFFECT);
        same_memory(&a, &b, "release", case);
    }
}

#[test]
fn effect_stop_matches_lifted() {
    let Some(image) = lifted::image::Image::get() else { return };
    let mut code = image.original();
    code.prime(0x0017_7310);
    let mut rng = lifted::image::Rng(0x5eed_0017_7310);
    for case in 0..LF_CASES {
        let mut base = image.ram.clone();
        base.bytes.truncate(RAM);
        lifecycle_world(&mut base, &mut rng, case);
        let junk = [rng.u32(), rng.u32(), rng.u32(), rng.u32()];

        // 177310 (effect handle: stack 0), ret 4.
        let (mut a, mut b) = (base.clone(), base.clone());
        word(&mut a, STACK, EXIT);
        word(&mut a, STACK + 4, EV_HANDLE);
        let mut cpu = event_cpu(0x0017_7310, [junk[0], junk[1], junk[2], junk[3], STACK, 0x2222, 0x5151, 0xe37]);
        run_lifted(&mut code, &mut cpu, &mut a, "effect stop", case);
        assert_eq!(cpu.gpr[4], STACK + 8, "effect stop case {case}: ret 4");

        // The kernel over the record in the datum and the world's stream.
        let mut effect = sim_effects::table::Effect::from_retail(&b.bytes[EV_EFFECT as usize..EV_EFFECT as usize + 0x190]);
        let mut word0 = rd32(&b, EV_STREAM);
        let seeds = &mut sim_effects::lifecycle::Seeds { word0: &mut word0 };
        kernel_ok("effect stop", case, sim_effects::lifecycle::stop(&mut effect, EV_HANDLE, &mut View(&mut b), seeds));
        word(&mut b, EV_STREAM, word0);
        let retail = effect.to_retail();
        b.bytes[EV_EFFECT as usize + 2..EV_EFFECT as usize + 0x190].copy_from_slice(&retail[2..]);
        word(&mut b, STACK, EXIT);
        word(&mut b, STACK + 4, EV_HANDLE);
        same_memory(&a, &b, "effect stop", case);
    }
}

// ---------------------------------------------------------------------------
// The restart `0x177260` (`sim_effects::bodies::restart`) against the lifted
// function: edi the handle, the end flag on the stack. The host is the
// interpreter's memory as the end's test has it, with the release the
// lifecycle kernel's. Every case leaves the event list head set, so the end
// never reaches the delete.
// ---------------------------------------------------------------------------

use sim_effects::bodies::RestartHost;

struct Restarting<'a>(Mem<'a>);

impl DeleteHost for Restarting<'_> {
    fn count(&self) -> i32 {
        self.0.count()
    }
    fn salt(&self, index: u32) -> u16 {
        self.0.salt(index)
    }
    fn attachment(&self, index: u32) -> u32 {
        self.0.attachment(index)
    }
    fn detach(&mut self, index: u32, attachment: u32) {
        self.0.detach(index, attachment);
    }
    async fn salt_check(&mut self, handle: u32, salt: u16) {
        self.0.salt_check(handle, salt).await;
    }
    async fn release(&mut self, index: u32) {
        let datum = self.0.datum(index);
        let (tag, object) = (rd32(self.0.0, datum + 4), rd32(self.0.0, datum + 0x48));
        sim_effects::lifecycle::release(&mut View(&mut *self.0.0), tag, object).expect("the loops read");
    }
    fn location_count(&self, index: u32) -> i32 {
        self.0.location_count(index)
    }
    fn location(&self, index: u32, slot: i32) -> u32 {
        self.0.location(index, slot)
    }
    fn free_locations(&mut self, head: u32) {
        self.0.free_locations(head);
    }
    fn clear_location(&mut self, index: u32, slot: i32) {
        self.0.clear_location(index, slot);
    }
    async fn clear(&mut self, index: u32) {
        self.0.clear(index).await;
    }
    async fn free(&mut self, handle: u32) -> u32 {
        self.0.free(handle).await
    }
}

impl RetireHost for Restarting<'_> {
    fn lifetime(&self, index: u32) -> u32 {
        self.0.lifetime(index)
    }
    fn systems(&self, index: u32) -> u32 {
        self.0.systems(index)
    }
    fn stop_systems(&mut self, first: u32) {
        self.0.stop_systems(first);
    }
    fn mark_stopped(&mut self, index: u32) {
        self.0.mark_stopped(index);
    }
}

impl RestartHost for Restarting<'_> {
    fn looping(&self, index: u32) -> bool {
        rd8(self.0.0, self.0.datum(index) + 2) & 2 != 0
    }
    fn mark_restart(&mut self, index: u32, ending: bool) {
        let at = self.0.datum(index) + 2;
        let byte = rd8(self.0.0, at);
        put8(self.0.0, at, if ending { byte | 0x10 | 4 } else { (byte & !0x10) | 4 });
    }
}

#[test]
fn effect_restart_matches_lifted() {
    let Some(image) = lifted::image::Image::get() else { return };
    let mut code = image.original();
    code.prime(0x0017_7260);
    let mut rng = lifted::image::Rng(0x5eed_0017_7260);
    for case in 0..LF_CASES {
        let mut base = image.ram.clone();
        base.bytes.truncate(RAM);
        lifecycle_world(&mut base, &mut rng, case);
        // No object: the end's salt check has nothing to forget. The event
        // list is left and the second list is three systems or none.
        word(&mut base, EV_EFFECT + 0x48, NONE);
        word(&mut base, EV_EFFECT + 0xfc, 0x8000_0000);
        word(&mut base, EV_EFFECT + 0x100, if case % 2 == 0 { 0x8000_0000 } else { NONE });
        put8(&mut base, ATT_DATA + 3 * 24 + 4, rng.u32() as u8);
        for s in 0..3u32 {
            let at = EV_SYSTEM_DATA + s * 0x54;
            word(&mut base, at + 0x3c, if s < 2 { 0x8000_0000 | (s + 1) } else { NONE });
            put16(&mut base, at + 0xc, rng.u32() as u16);
        }
        let junk = [rng.u32(), rng.u32(), rng.u32(), rng.u32()];
        let handle = end_handle(case);
        let ending = rng.below(2) == 0;

        // 177260 (edi: handle, ending: stack 0), ret 4.
        let (mut a, mut b) = (base.clone(), base.clone());
        word(&mut a, STACK, EXIT);
        word(&mut a, STACK + 4, u32::from(ending) | (junk[3] & 0xffff_ff00));
        let mut cpu = event_cpu(0x0017_7260, [junk[0], junk[1], junk[2], 0x3333, STACK, 0x2222, 0x5151, handle]);
        run_lifted(&mut code, &mut cpu, &mut a, "effect restart", case);
        assert_eq!(cpu.gpr[4], STACK + 8, "effect restart case {case}: ret 4");
        block_on(bodies::restart(&mut Restarting(Mem(&mut b)), handle, ending));
        word(&mut b, STACK, EXIT);
        word(&mut b, STACK + 4, u32::from(ending) | (junk[3] & 0xffff_ff00));
        same_memory(&a, &b, "effect restart", case);
    }
}

// ---------------------------------------------------------------------------
// The particle systems' teardown (`sim_effects::systems`): the clear
// `0x177460`, the system delete `0x174180`, the unlink `0x175100`, the
// system's locations `0x1753f0`, the location delete `0x2486e0`, the
// emitter's particles `0x2483b0`, the owner's forget `0x178b80` and the
// location stamp `0x175180`, each against the lifted function from one
// seeded world: eight systems in the effect's list and child lists, eight
// locations, eight emitters and sixteen particles chained under them, every
// record's other bytes noise. The clear runs twice: over the guest's datum
// (`InGuest`) and over the effects store imported from it.
// ---------------------------------------------------------------------------

const PS_SYS_HEADER: u32 = 0x0068_0000;
const PS_SYS_BITS: u32 = 0x0068_0800;
const PS_SYS_DATA: u32 = 0x0068_1000;
const PS_LOC_HEADER: u32 = 0x0068_2000;
const PS_LOC_BITS: u32 = 0x0068_2800;
const PS_LOC_DATA: u32 = 0x0068_3000;
const PS_EMIT_HEADER: u32 = 0x0068_4000;
const PS_EMIT_BITS: u32 = 0x0068_4800;
const PS_EMIT_DATA: u32 = 0x0068_5000;
const PS_PART_HEADER: u32 = 0x0068_6000;
const PS_PART_BITS: u32 = 0x0068_6800;
const PS_PART_DATA: u32 = 0x0068_7000;
const PS_TAGS: u32 = 0x0068_8000;
const PS_FX_HEADER: u32 = 0x0068_9000;
const PS_FX_BITS: u32 = 0x0068_9800;
const PS_FX_DATA: u32 = 0x0068_a000;
const PS_PAIR: u32 = 0x0068_c000;
const PS_FX: u32 = PS_FX_DATA + 2 * 0x190;
const PS_FX_HANDLE: u32 = 0x8001_0002;
const PS_SYSTEMS: u32 = 8;
const PS_CASES: u32 = 128;

/// A datum array at `header` of `salts.len()` elements of `size`, each live
/// with its salt (0 for a free one), its bytes noise.
#[allow(clippy::too_many_arguments)]
fn ps_array(m: &mut FlatMemory, r: &mut lifted::image::Rng, ptr: u32, header: u32, bits: u32, data: u32, size: u32, salts: &[u16]) {
    let count = salts.len() as u32;
    word(m, ptr, header);
    for at in (0..0x4c).step_by(4) {
        word(m, header + at, r.u32());
    }
    word(m, header + 0x20, count);
    word(m, header + 0x24, size);
    // Bit 3 of `+2a` fills a freed element with 0xba in half the cases.
    put8(m, header + 0x2a, (r.u32() as u8) & 0x08);
    word(m, header + 0x34, 0);
    word(m, header + 0x38, count);
    word(m, header + 0x3c, salts.iter().filter(|&&s| s != 0).count() as u32);
    put16(m, header + 0x40, 0x8000 | r.below(0x100) as u16);
    word(m, header + 0x44, data);
    word(m, header + 0x48, bits);
    let mut mask = 0u32;
    for (i, &salt) in salts.iter().enumerate() {
        let at = data + i as u32 * size;
        for o in (0..size).step_by(4) {
            word(m, at + o, r.u32());
        }
        put16(m, at, salt);
        if salt != 0 {
            mask |= 1 << i;
        }
    }
    word(m, bits, mask);
}

fn ps_handle(salt: u16, i: u32) -> u32 {
    (u32::from(salt) << 16) | i
}

/// Chains `members` through `next` (and `prev` when given) at `stride`
/// from `data`; returns (head, tail) handles, -1 for an empty list.
fn ps_chain(m: &mut FlatMemory, data: u32, stride: u32, salts: &[u16], members: &[u32], next: u32, prev: Option<u32>) -> (u32, u32) {
    let h = |i: u32| ps_handle(salts[i as usize], i);
    for (k, &i) in members.iter().enumerate() {
        let at = data + i * stride;
        word(m, at + next, members.get(k + 1).map_or(NONE, |&j| h(j)));
        if let Some(prev) = prev {
            word(m, at + prev, if k == 0 { NONE } else { h(members[k - 1]) });
        }
    }
    match (members.first(), members.last()) {
        (Some(&a), Some(&b)) => (h(a), h(b)),
        _ => (NONE, NONE),
    }
}

/// Where a seeded system sits: in the effect's list, in no list, or a
/// child of another.
#[derive(Clone, Copy, PartialEq)]
enum Place {
    Effect,
    Alone,
    Child(u32),
}

struct PsWorld {
    salts: Vec<u16>,
    place: Vec<Place>,
    locations: Vec<u32>,
    emitters: Vec<u32>,
}

fn ps_world(m: &mut FlatMemory, r: &mut lifted::image::Rng, case: u32) -> PsWorld {
    let salt = |r: &mut lifted::image::Rng| 0x8001 | r.below(0x7fff) as u16;
    let sys_salts: Vec<u16> = (0..PS_SYSTEMS).map(|_| salt(r)).collect();
    let loc_salts: Vec<u16> = (0..8).map(|_| if r.below(8) == 0 { 0 } else { salt(r) }).collect();
    let emit_salts: Vec<u16> = (0..8).map(|_| if r.below(8) == 0 { 0 } else { salt(r) }).collect();
    let part_salts: Vec<u16> = (0..16).map(|_| if r.below(8) == 0 { 0 } else { salt(r) }).collect();
    ps_array(m, r, 0x0051_0c74, PS_SYS_HEADER, PS_SYS_BITS, PS_SYS_DATA, 0x54, &sys_salts);
    ps_array(m, r, 0x0051_ec8c, PS_LOC_HEADER, PS_LOC_BITS, PS_LOC_DATA, 0x34, &loc_salts);
    ps_array(m, r, 0x0051_ec88, PS_EMIT_HEADER, PS_EMIT_BITS, PS_EMIT_DATA, 0x4c, &emit_salts);
    ps_array(m, r, 0x0051_ec84, PS_PART_HEADER, PS_PART_BITS, PS_PART_DATA, 0x40, &part_salts);
    ps_array(m, r, EV_POOL_PTR, PS_FX_HEADER, PS_FX_BITS, PS_FX_DATA, 0x190, &[0, 0, 0x8001, 0]);
    // Tag 0 is an effect's, tag 1 another group's.
    word(m, points::TAG_ENTRIES.base, PS_TAGS);
    word(m, PS_TAGS, 0x6566_6665);
    word(m, PS_TAGS + 16, 0x6a70_7421);

    // The systems in a shuffled order: the first `k` the effect's list, each
    // after it a child of an earlier one or in no list.
    let mut order: Vec<u32> = (0..PS_SYSTEMS).collect();
    for i in (1..order.len()).rev() {
        order.swap(i, r.below(i as u32 + 1) as usize);
    }
    let k = r.below(5) as usize;
    let mut place = vec![Place::Alone; PS_SYSTEMS as usize];
    for (n, &s) in order.iter().enumerate() {
        place[s as usize] = if n < k {
            Place::Effect
        } else if n > 0 && r.below(3) != 0 {
            Place::Child(order[r.below(n as u32) as usize])
        } else {
            Place::Alone
        };
    }
    for i in 0..0x190 / 4 {
        word(m, PS_FX + i * 4, r.u32());
    }
    put16(m, PS_FX, 0x8001);
    let effect_list: Vec<u32> = order.iter().copied().filter(|&s| place[s as usize] == Place::Effect).collect();
    let (head, tail) = ps_chain(m, PS_SYS_DATA, 0x54, &sys_salts, &effect_list, 0x38, Some(0x3c));
    // Every seventh case's head names the system with another salt.
    word(m, PS_FX + 0xfc, if case % 7 == 6 && head != NONE { head ^ 0x0100_0000 } else { head });
    word(m, PS_FX + 0x100, tail);
    for p in 0..PS_SYSTEMS {
        let at = PS_SYS_DATA + p * 0x54;
        if place[p as usize] == Place::Alone {
            word(m, at + 0x38, NONE);
            word(m, at + 0x3c, NONE);
        }
    }
    for p in 0..PS_SYSTEMS {
        let kids: Vec<u32> = order.iter().copied().filter(|&s| place[s as usize] == Place::Child(p)).collect();
        let (h, t) = ps_chain(m, PS_SYS_DATA, 0x54, &sys_salts, &kids, 0x38, Some(0x3c));
        let at = PS_SYS_DATA + p * 0x54;
        word(m, at + 0x40, h);
        word(m, at + 0x44, t);
        put16(m, at + 0x10, r.below(2) as u16);
        word(m, at + 0x18, pick(r, &[PS_FX_HANDLE, 0x9999_0002, NONE]));
    }

    // The locations under the systems, the emitters under the locations,
    // the particles under the emitters.
    let live = |salts: &[u16]| -> Vec<u32> { (0..salts.len() as u32).filter(|&i| salts[i as usize] != 0).collect() };
    let (locs, emits, parts) = (live(&loc_salts), live(&emit_salts), live(&part_salts));
    let mut loc_of: Vec<Vec<u32>> = vec![Vec::new(); PS_SYSTEMS as usize];
    for &l in &locs {
        let s = r.below(PS_SYSTEMS + 2);
        if s < PS_SYSTEMS {
            loc_of[s as usize].push(l);
        }
    }
    for s in 0..PS_SYSTEMS {
        let (h, t) = ps_chain(m, PS_LOC_DATA, 0x34, &loc_salts, &loc_of[s as usize], 0xc, None);
        word(m, PS_SYS_DATA + s * 0x54 + 0x30, h);
        word(m, PS_SYS_DATA + s * 0x54 + 0x34, t);
    }
    let mut emit_of: Vec<Vec<u32>> = vec![Vec::new(); 8];
    for &e in &emits {
        let l = r.below(10);
        if l < 8 {
            emit_of[l as usize].push(e);
        }
    }
    for l in 0..8 {
        let (h, _) = ps_chain(m, PS_EMIT_DATA, 0x4c, &emit_salts, &emit_of[l as usize], 8, None);
        word(m, PS_LOC_DATA + l * 0x34 + 4, h);
    }
    let mut part_of: Vec<Vec<u32>> = vec![Vec::new(); 8];
    for &p in &parts {
        let e = r.below(10);
        if e < 8 {
            part_of[e as usize].push(p);
        }
    }
    for e in 0..8 {
        let (h, _) = ps_chain(m, PS_PART_DATA, 0x40, &part_salts, &part_of[e as usize], 4, None);
        word(m, PS_EMIT_DATA + e * 0x4c + 4, h);
    }

    // The effect's pairs: some name its systems.
    for i in 0..16u32 {
        let s = r.below(PS_SYSTEMS + 4);
        let system = if s < PS_SYSTEMS {
            ps_handle(sys_salts[s as usize], s)
        } else if s == PS_SYSTEMS {
            NONE
        } else {
            r.u32()
        };
        word(m, PS_FX + 0x110 + i * 8, r.u32());
        word(m, PS_FX + 0x114 + i * 8, system);
    }
    word(m, PS_PAIR, r.u32());
    word(m, PS_PAIR + 4, r.u32());
    PsWorld {
        salts: sys_salts,
        place,
        locations: locs.iter().map(|&l| ps_handle(loc_salts[l as usize], l)).collect(),
        emitters: emits.iter().map(|&e| PS_EMIT_DATA + e * 0x4c).collect(),
    }
}

#[test]
fn particle_teardown_matches_lifted() {
    use sim_effects::systems::{self, InGuest, List};
    let Some(image) = lifted::image::Image::get() else { return };
    let mut code = image.original();
    for base in [0x0017_7460, 0x0017_4180, 0x0017_5100, 0x0017_53f0, 0x0024_86e0, 0x0024_83b0, 0x0017_8b80, 0x0017_5180] {
        code.prime(base);
    }
    let mut rng = lifted::image::Rng(0x5eed_0017_7460);
    for case in 0..PS_CASES {
        let mut base = image.ram.clone();
        base.bytes.truncate(RAM);
        let w = ps_world(&mut base, &mut rng, case);
        let junk = [rng.u32(), rng.u32(), rng.u32(), rng.u32(), rng.u32()];
        let s = rng.below(PS_SYSTEMS);
        let system = PS_SYS_DATA + s * 0x54;
        let handle = ps_handle(w.salts[s as usize], s);

        // 177460 (effect datum: stack 0), ret 4: over the guest's datum and
        // over the effects store.
        let (mut a, mut b) = (base.clone(), base.clone());
        let mut c = base.clone();
        word(&mut a, STACK, EXIT);
        word(&mut a, STACK + 4, PS_FX);
        let mut cpu = event_cpu(0x0017_7460, [junk[0], junk[1], junk[2], junk[3], STACK, junk[4], 0x5151, 0xe37]);
        run_lifted(&mut code, &mut cpu, &mut a, "effect clear", case);
        assert_eq!(cpu.gpr[4], STACK + 8, "effect clear case {case}: ret 4");
        kernel_ok("effect clear", case, systems::clear(&mut InGuest, &mut View(&mut b), 2));
        same_memory(&a, &b, "effect clear", case);
        let mut table = {
            let v = View(&mut c);
            let m: &dyn guest_layout::memory::GuestMemory = &v;
            sim_effects::table::EffectTable::import(m).expect("the pool imports").expect("the pool is there")
        };
        kernel_ok("effect clear (store)", case, systems::clear(&mut table, &mut View(&mut c), 2));
        let retail = table.get(table.handle_at(2).expect("slot 2 is live")).expect("live").to_retail();
        c.bytes[PS_FX as usize + 2..PS_FX as usize + 0x190].copy_from_slice(&retail[2..]);
        same_memory(&a, &c, "effect clear (store)", case);

        // 174180 (system: stack 0), ret 4.
        let (mut a, mut b) = (base.clone(), base.clone());
        word(&mut a, STACK, EXIT);
        word(&mut a, STACK + 4, handle);
        let mut cpu = event_cpu(0x0017_4180, [junk[0], junk[1], junk[2], junk[3], STACK, junk[4], 0x5151, 0xe37]);
        run_lifted(&mut code, &mut cpu, &mut a, "system delete", case);
        assert_eq!(cpu.gpr[4], STACK + 8, "system delete case {case}: ret 4");
        kernel_ok("system delete", case, systems::delete_system(&mut InGuest, &mut View(&mut b), handle));
        same_memory(&a, &b, "system delete", case);

        // 175100 (ecx: system, ebx: &head, stack: &tail), ret 4: the
        // system's own list, or the effect's for one in none.
        let (mut a, mut b) = (base.clone(), base.clone());
        let (list, head_at, tail_at) = match w.place[s as usize] {
            Place::Child(p) => {
                let parent = PS_SYS_DATA + p * 0x54;
                (List::Children(parent), parent + 0x40, parent + 0x44)
            }
            _ => (List::Effect(2), PS_FX + 0xfc, PS_FX + 0x100),
        };
        word(&mut a, STACK, EXIT);
        word(&mut a, STACK + 4, tail_at);
        let mut cpu = event_cpu(0x0017_5100, [junk[0], system, junk[2], head_at, STACK, junk[4], 0x5151, 0xe37]);
        run_lifted(&mut code, &mut cpu, &mut a, "system unlink", case);
        assert_eq!(cpu.gpr[4], STACK + 8, "system unlink case {case}: ret 4");
        kernel_ok("system unlink", case, systems::unlink(&mut InGuest, &mut View(&mut b), system, list));
        same_memory(&a, &b, "system unlink", case);

        // 1753f0 (ebx: system).
        let (mut a, mut b) = (base.clone(), base.clone());
        word(&mut a, STACK, EXIT);
        let mut cpu = event_cpu(0x0017_53f0, [junk[0], junk[1], junk[2], system, STACK, junk[4], 0x5151, 0xe37]);
        run_lifted(&mut code, &mut cpu, &mut a, "system locations", case);
        assert_eq!(cpu.gpr[4], STACK + 4, "system locations case {case}: ret");
        kernel_ok("system locations", case, systems::free_locations(&mut View(&mut b), system));
        same_memory(&a, &b, "system locations", case);

        // 2486e0 (location: stack 0), ret 4.
        if !w.locations.is_empty() {
            let location = w.locations[rng.below(w.locations.len() as u32) as usize];
            let (mut a, mut b) = (base.clone(), base.clone());
            word(&mut a, STACK, EXIT);
            word(&mut a, STACK + 4, location);
            let mut cpu = event_cpu(0x0024_86e0, [junk[0], junk[1], junk[2], junk[3], STACK, junk[4], 0x5151, 0xe37]);
            run_lifted(&mut code, &mut cpu, &mut a, "location delete", case);
            assert_eq!(cpu.gpr[4], STACK + 8, "location delete case {case}: ret 4");
            kernel_ok("location delete", case, systems::free_location(&mut View(&mut b), location));
            same_memory(&a, &b, "location delete", case);
        }

        // 2483b0 (edi: emitter).
        if !w.emitters.is_empty() {
            let emitter = w.emitters[rng.below(w.emitters.len() as u32) as usize];
            let (mut a, mut b) = (base.clone(), base.clone());
            word(&mut a, STACK, EXIT);
            let mut cpu = event_cpu(0x0024_83b0, [junk[0], junk[1], junk[2], junk[3], STACK, junk[4], 0x5151, emitter]);
            run_lifted(&mut code, &mut cpu, &mut a, "emitter particles", case);
            assert_eq!(cpu.gpr[4], STACK + 4, "emitter particles case {case}: ret");
            kernel_ok("emitter particles", case, systems::free_particles(&mut View(&mut b), emitter));
            same_memory(&a, &b, "emitter particles", case);
        }

        // 178b80 (eax: effect, edx: system).
        let (mut a, mut b) = (base.clone(), base.clone());
        let owner = pick(&mut rng, &[PS_FX_HANDLE, 0x9999_0002]);
        let wanted = if case % 5 == 4 { junk[1] } else { rd32(&base, PS_FX + 0x114 + rng.below(16) * 8) };
        word(&mut a, STACK, EXIT);
        let mut cpu = event_cpu(0x0017_8b80, [owner, junk[1], wanted, junk[3], STACK, junk[4], 0x5151, 0xe37]);
        run_lifted(&mut code, &mut cpu, &mut a, "owner forget", case);
        assert_eq!(cpu.gpr[4], STACK + 4, "owner forget case {case}: ret");
        kernel_ok("owner forget", case, systems::forget(&mut InGuest, &mut View(&mut b), owner, wanted));
        same_memory(&a, &b, "owner forget", case);

        // 175180 (ecx: system, stack: the pair), ret 4.
        let (mut a, mut b) = (base.clone(), base.clone());
        word(&mut a, STACK, EXIT);
        word(&mut a, STACK + 4, PS_PAIR);
        let mut cpu = event_cpu(0x0017_5180, [junk[0], system, junk[2], junk[3], STACK, junk[4], 0x5151, 0xe37]);
        run_lifted(&mut code, &mut cpu, &mut a, "location stamp", case);
        assert_eq!(cpu.gpr[4], STACK + 8, "location stamp case {case}: ret 4");
        kernel_ok("location stamp", case, systems::stamp_location(&mut View(&mut b), system, PS_PAIR));
        same_memory(&a, &b, "location stamp", case);
    }
}

// ---------------------------------------------------------------------------
// The random direction in a cone `0x146320` (`sim_effects::cone`) against
// the lifted function: seeded axes (unit, long, zero, with a NaN), seeds and
// angle bounds, over the image's own vector table. Retail's sine and cosine
// land on its two stack arguments, which are dead stack after `ret 8`.
// ---------------------------------------------------------------------------

const CONE_OUT: u32 = 0x0068_d000;
const CONE_AXIS: u32 = 0x0068_d100;
const CONE_SEED: u32 = 0x0068_d200;
const CONE_CASES: u32 = 256;

#[test]
fn random_in_cone_matches_lifted() {
    let Some(image) = lifted::image::Image::get() else { return };
    let mut code = image.original();
    code.prime(0x0014_6320);
    let mut rng = lifted::image::Rng(0x5eed_0014_6320);
    let floats = [0.0f32, 1.0, -1.0, 0.5, 0.25, 3.0, -7.5, 1e-3, 100.0, 0.70710677];
    for case in 0..CONE_CASES {
        let mut base = image.ram.clone();
        base.bytes.truncate(RAM);
        let axis: [u32; 3] = match case % 8 {
            0 => [0, 0, 0],
            1 => [0, 0, 1.0f32.to_bits()],
            2 => [0x7fc0_0000, 0, 1.0f32.to_bits()],
            _ => [0; 3].map(|_| pick(&mut rng, &floats.map(f32::to_bits))),
        };
        for (i, v) in axis.iter().enumerate() {
            word(&mut base, CONE_AXIS + i as u32 * 4, *v);
        }
        for i in 0..3 {
            word(&mut base, CONE_OUT + i * 4, rng.u32());
        }
        word(&mut base, CONE_SEED, rng.u32());
        let angles = [0.0f32, 0.1, 0.5, 1.5707964, 3.1415927, -0.3, 6.0, 1000.0];
        let lo = pick(&mut rng, &angles.map(f32::to_bits));
        let hi = if case % 16 == 15 { 0x7fc0_0000 } else { pick(&mut rng, &angles.map(f32::to_bits)) };
        let junk = [rng.u32(), rng.u32(), rng.u32()];

        // (eax: out, ecx: axis, edi: seed, stack: lo, hi), ret 8.
        let (mut a, mut b) = (base.clone(), base.clone());
        word(&mut a, STACK, EXIT);
        word(&mut a, STACK + 4, lo);
        word(&mut a, STACK + 8, hi);
        let mut cpu = event_cpu(0x0014_6320, [CONE_OUT, CONE_AXIS, junk[0], junk[1], STACK, junk[2], 0x5151, CONE_SEED]);
        run_lifted(&mut code, &mut cpu, &mut a, "cone", case);
        assert_eq!(cpu.gpr[4], STACK + 12, "cone case {case}: ret 8");
        assert_eq!((cpu.gpr[3], cpu.gpr[5], cpu.gpr[6], cpu.gpr[7]), (junk[1], junk[2], 0x5151, CONE_SEED), "cone case {case}: saved registers");
        kernel_ok("cone", case, sim_effects::cone::random_in_cone(&mut View(&mut b), CONE_OUT, CONE_AXIS, CONE_SEED, lo, hi));
        same_memory(&a, &b, "cone", case);
    }
}

// ---------------------------------------------------------------------------
// The update's list append `0x175070` (`sim_effects::systems::append`) over
// the teardown's seeded world, and its two view tests, the camera kind
// `0x155760` and the system's view `0x17b270` (`sim_effects::view`), each
// against the lifted function.
// ---------------------------------------------------------------------------

const VIEW_ENTRY: u32 = 0x0068_e000;
const VIEW_PLAYERS: u32 = 0x0068_e100;

#[test]
fn particle_append_and_views_match_lifted() {
    use sim_effects::systems::{self, InGuest, List};
    use sim_effects::view;
    let Some(image) = lifted::image::Image::get() else { return };
    let mut code = image.original();
    for base in [0x0017_5070, 0x0015_5760, 0x0017_b270] {
        code.prime(base);
    }
    let mut rng = lifted::image::Rng(0x5eed_0017_5070);
    for case in 0..PS_CASES {
        let mut base = image.ram.clone();
        base.bytes.truncate(RAM);
        let w = ps_world(&mut base, &mut rng, case);
        let junk = [rng.u32(), rng.u32(), rng.u32(), rng.u32(), rng.u32()];

        // 175070 (esi: system, ebx: &tail, stack: &head), ret 4: a system
        // in no list onto the effect's list or a child list.
        let alone: Vec<u32> = (0..PS_SYSTEMS).filter(|&s| w.place[s as usize] == Place::Alone).collect();
        if !alone.is_empty() {
            let s = alone[rng.below(alone.len() as u32) as usize];
            let system = PS_SYS_DATA + s * 0x54;
            let (list, head_at, tail_at) = if case % 2 == 0 {
                (List::Effect(2), PS_FX + 0xfc, PS_FX + 0x100)
            } else {
                let p = (s + 1 + rng.below(PS_SYSTEMS - 1)) % PS_SYSTEMS;
                let parent = PS_SYS_DATA + p * 0x54;
                (List::Children(parent), parent + 0x40, parent + 0x44)
            };
            let (mut a, mut b) = (base.clone(), base.clone());
            word(&mut a, STACK, EXIT);
            word(&mut a, STACK + 4, head_at);
            let mut cpu = event_cpu(0x0017_5070, [junk[0], junk[1], junk[2], tail_at, STACK, junk[3], system, 0xe37]);
            run_lifted(&mut code, &mut cpu, &mut a, "system append", case);
            assert_eq!(cpu.gpr[4], STACK + 8, "system append case {case}: ret 4");
            kernel_ok("system append", case, systems::append(&mut InGuest, &mut View(&mut b), system, list));
            same_memory(&a, &b, "system append", case);
        }

        // 155760 (eax: the user) -> eax.
        let mut m = base.clone();
        let user = rng.below(4);
        let record = view::DIRECTORS + user * 0x140;
        let camera = pick(&mut rng, &[view::FIRST_PERSON, view::KIND_ONE, view::KIND_TWO, view::KIND_TWO_GATED, junk[0]]);
        word(&mut m, record + 0xc, camera);
        word(&mut m, record + 4, pick(&mut rng, &[0, 0x8000_0000, 0.5f32.to_bits(), 0x7fc0_0000, junk[1]]));
        put8(&mut m, view::KIND_TWO_GATE, pick(&mut rng, &[0, 1, 0x80]) as u8);
        let (mut a, b) = (m.clone(), m.clone());
        word(&mut a, STACK, EXIT);
        let mut cpu = event_cpu(0x0015_5760, [user, junk[1], junk[2], junk[3], STACK, junk[4], 0x5151, 0xe37]);
        run_lifted(&mut code, &mut cpu, &mut a, "camera kind", case);
        let got = kernel_ok("camera kind", case, view::camera_kind(&View(&mut b.clone()), user));
        assert_eq!(got, cpu.gpr[0], "camera kind case {case}: eax");
        assert_eq!(cpu.gpr[4], STACK + 4, "camera kind case {case}: ret");

        // 17b270 (ecx: entry, edx: effect, esi: first person) -> al.
        let mut m = base.clone();
        put16(&mut m, VIEW_ENTRY + 0x10, rng.below(4) as u16);
        put16(&mut m, VIEW_ENTRY + 0x12, rng.below(4) as u16);
        word(&mut m, view::PLAYERS_GLOBALS, VIEW_PLAYERS);
        put16(&mut m, VIEW_PLAYERS + 8, rng.below(3) as u16);
        let flags = rng.u32() as u16;
        put16(&mut m, PS_FX + 2, flags);
        let first_person = pick(&mut rng, &[0, 1, 2]);
        let mut a = m.clone();
        word(&mut a, STACK, EXIT);
        let mut cpu = event_cpu(0x0017_b270, [junk[0], VIEW_ENTRY, PS_FX, junk[3], STACK, junk[4], first_person, 0xe37]);
        run_lifted(&mut code, &mut cpu, &mut a, "system view", case);
        let got = kernel_ok("system view", case, view::wants_system(&View(&mut m.clone()), flags, VIEW_ENTRY, first_person));
        assert_eq!(u32::from(got), cpu.gpr[0] & 0xff, "system view case {case}: al");
        assert_eq!(cpu.gpr[4], STACK + 4, "system view case {case}: ret");
    }
}

// ---------------------------------------------------------------------------
// The surface test `0x11c120` and its mode switch `0x178020`
// (`sim_effects::visibility::{under_surface, surface_allows}`) against the
// lifted functions: seeded clusters, plane bytes and planes.
// ---------------------------------------------------------------------------

const SURF_GLOBALS: u32 = 0x0068_f000;
const SURF_CLUSTERS: u32 = 0x0069_0000;
const SURF_PLANES: u32 = 0x0069_1000;
const SURF_LOCATION: u32 = 0x0069_2000;
const SURF_POINT: u32 = 0x0069_2100;
const SURF_OUT: u32 = 0x0069_2200;

#[test]
fn surface_tests_match_lifted() {
    use sim_effects::visibility;
    let Some(image) = lifted::image::Image::get() else { return };
    let mut code = image.original();
    for base in [0x0011_c120, 0x0017_8020] {
        code.prime(base);
    }
    let mut rng = lifted::image::Rng(0x5eed_0011_c120);
    let floats = [0.0f32, 1.0, -1.0, 0.5, -2.5, 10.0, 1e-30].map(f32::to_bits);
    for case in 0..256u32 {
        let mut base = image.ram.clone();
        base.bytes.truncate(RAM);
        word(&mut base, 0x004e_0348, SURF_GLOBALS);
        word(&mut base, SURF_GLOBALS + 0xa0, SURF_CLUSTERS);
        word(&mut base, SURF_GLOBALS + 0x68, SURF_PLANES);
        for c in 0..4 {
            put8(&mut base, SURF_CLUSTERS + c * 0xb0 + 0x70, pick(&mut rng, &[0xff, 0, 1, 3, 0x80, 0x81, 0x83]) as u8);
        }
        for p in 0..4 {
            let at = SURF_PLANES + p * 0x18;
            put16(&mut base, at + 2, pick(&mut rng, &[0xffff, 7, 0x1234]) as u16);
            for o in [4, 8, 0xc, 0x10] {
                word(&mut base, at + o, if case % 13 == 12 && o == 8 { 0x7fc0_0000 } else { pick(&mut rng, &floats) });
            }
        }
        put16(&mut base, SURF_LOCATION + 4, pick(&mut rng, &[0xffff, 0, 1, 2, 3]) as u16);
        for o in [0, 4, 8] {
            word(&mut base, SURF_POINT + o, pick(&mut rng, &floats));
        }
        put16(&mut base, SURF_OUT, 0xabcd);
        let junk = [rng.u32(), rng.u32(), rng.u32(), rng.u32()];

        // 11c120 (ecx: location, edi: point, stack: out or 0) -> al, ret 4.
        let out = if case % 3 == 0 { 0 } else { SURF_OUT };
        let (mut a, mut b) = (base.clone(), base.clone());
        word(&mut a, STACK, EXIT);
        word(&mut a, STACK + 4, out);
        let mut cpu = event_cpu(0x0011_c120, [junk[0], SURF_LOCATION, junk[1], junk[2], STACK, junk[3], 0x5151, SURF_POINT]);
        run_lifted(&mut code, &mut cpu, &mut a, "surface", case);
        assert_eq!(cpu.gpr[4], STACK + 8, "surface case {case}: ret 4");
        let got = kernel_ok("surface", case, visibility::under_surface(&View(&mut b), SURF_LOCATION, SURF_POINT));
        assert_eq!(u32::from(got.is_some()), cpu.gpr[0] & 0xff, "surface case {case}: al");
        if let (Some(w), true) = (got, out != 0) {
            put16(&mut b, out, w);
        }
        same_memory(&a, &b, "surface", case);

        // 178020 (ax: mode, ecx: location, edx: point) -> al.
        let mode = rng.below(4) as u16;
        let mut a = base.clone();
        word(&mut a, STACK, EXIT);
        let mut cpu = event_cpu(0x0017_8020, [(junk[0] & 0xffff_0000) | u32::from(mode), SURF_LOCATION, SURF_POINT, junk[2], STACK, junk[3], 0x5151, 0xe37]);
        run_lifted(&mut code, &mut cpu, &mut a, "surface mode", case);
        assert_eq!(cpu.gpr[4], STACK + 4, "surface mode case {case}: ret");
        let got = kernel_ok("surface mode", case, visibility::surface_allows(&View(&mut base.clone()), mode as i16, SURF_LOCATION, SURF_POINT));
        assert_eq!(u32::from(got), cpu.gpr[0] & 0xff, "surface mode case {case}: al");
        same_memory(&a, &base, "surface mode", case);
    }
}

// ---------------------------------------------------------------------------
// A particle system's creation `0x173fd0` with its leaves, the interface
// `0x137bd0` (whose virtual set `0x2243a0` it checks by address), the free
// pair test `0x178af0` and the pair add `0x178b30`
// (`sim_effects::systems::{create, interface, has_free_pair, add_pair}`),
// against the lifted functions over the teardown's seeded world: the
// systems array full or with room, tags of the two interface groups and
// others.
// ---------------------------------------------------------------------------

const CR_ENTRY: u32 = 0x0069_3000;
const CR_TIME: u32 = 0x0069_3100;
const CR_DEF_PRT3: u32 = 0x0069_3200;
const CR_DEF_PRTM: u32 = 0x0069_3300;

#[test]
fn particle_create_matches_lifted() {
    use sim_effects::systems::{self, InGuest};
    let Some(image) = lifted::image::Image::get() else { return };
    let mut code = image.original();
    for base in [0x0017_3fd0, 0x0013_7bd0, 0x0017_8af0, 0x0017_8b30] {
        code.prime(base);
    }
    let mut rng = lifted::image::Rng(0x5eed_0017_3fd0);
    for case in 0..PS_CASES {
        let mut base = image.ram.clone();
        base.bytes.truncate(RAM);
        ps_world(&mut base, &mut rng, case);
        // Tags 2 and 3 are a particle's and a particle model's.
        word(&mut base, PS_TAGS + 2 * 16, systems::PARTICLE_GROUP);
        word(&mut base, PS_TAGS + 2 * 16 + 8, CR_DEF_PRT3);
        word(&mut base, PS_TAGS + 3 * 16, systems::MODEL_GROUP);
        word(&mut base, PS_TAGS + 3 * 16 + 8, CR_DEF_PRTM);
        // Room for eight more systems in three cases of four.
        if case % 4 != 0 {
            word(&mut base, PS_SYS_HEADER + 0x20, 16);
        }
        // Some pairs free.
        for i in 0..16u32 {
            if rng.below(3) == 0 {
                word(&mut base, PS_FX + 0x110 + i * 8, if rng.below(4) == 0 { 1 } else { 0 });
                word(&mut base, PS_FX + 0x114 + i * 8, NONE);
            }
        }
        word(&mut base, 0x0051_0c54, CR_TIME);
        put16(&mut base, CR_TIME + 2, 30);
        word(&mut base, CR_TIME + 8, rng.below(5000));
        word(&mut base, 0x0047_ff88, rng.below(5000));
        word(&mut base, EV_STREAM_PTR, EV_STREAM);
        word(&mut base, EV_STREAM, rng.u32());
        word(&mut base, EV_STREAM + 4, rng.u32());
        for o in (0..0x38).step_by(4) {
            word(&mut base, CR_ENTRY + o, rng.u32());
        }
        put8(&mut base, CR_ENTRY + 0x16, rng.u32() as u8 & if case % 3 == 0 { 0xff } else { 0xf7 });
        word(&mut base, CR_ENTRY + 4, pick(&mut rng, &[NONE, 0x8000_0001, 0x8000_0002, 0x8000_0003, 0x8000_0003]));
        word(&mut base, CR_ENTRY + 0x30, pick(&mut rng, &[0, 1, 5, NONE]));
        let owner = pick(&mut rng, &[PS_FX_HANDLE, PS_FX_HANDLE, NONE]);
        let tag = pick(&mut rng, &[0x9000_0000, 0x9000_0001]);
        let (index, event) = (rng.below(4) | (rng.u32() & 0xffff_0000), rng.below(3));
        let junk = [rng.u32(), rng.u32(), rng.u32(), rng.u32()];

        // 173fd0 (edi: entry, stack: owner, tag, index, event) -> eax, ret 10h.
        let (mut a, mut b) = (base.clone(), base.clone());
        word(&mut a, STACK, EXIT);
        for (i, v) in [owner, tag, index, event].iter().enumerate() {
            word(&mut a, STACK + 4 + i as u32 * 4, *v);
        }
        let mut cpu = event_cpu(0x0017_3fd0, [junk[0], junk[1], junk[2], junk[3], STACK, 0x2222, 0x5151, CR_ENTRY]);
        run_lifted(&mut code, &mut cpu, &mut a, "system create", case);
        assert_eq!(cpu.gpr[4], STACK + 0x14, "system create case {case}: ret 10h");
        assert_eq!((cpu.gpr[3], cpu.gpr[5], cpu.gpr[6], cpu.gpr[7]), (junk[3], 0x2222, 0x5151, CR_ENTRY), "system create case {case}: saved registers");
        let got = kernel_ok("system create", case, systems::create(&mut InGuest, &mut View(&mut b), CR_ENTRY, owner, tag, index, event));
        assert_eq!(got, cpu.gpr[0], "system create case {case}: eax");
        same_memory(&a, &b, "system create", case);

        // 137bd0 (edx: tag) -> eax.
        let t = pick(&mut rng, &[0x8000_0001, 0x8000_0002, 0x8000_0003, 0x8000_0000]);
        let (mut a, mut b) = (base.clone(), base.clone());
        word(&mut a, STACK, EXIT);
        let mut cpu = event_cpu(0x0013_7bd0, [junk[0], junk[1], t, junk[3], STACK, 0x2222, 0x5151, 0xe37]);
        run_lifted(&mut code, &mut cpu, &mut a, "interface", case);
        let got = kernel_ok("interface", case, systems::interface(&mut View(&mut b), t));
        assert_eq!(got, cpu.gpr[0], "interface case {case}: eax");
        same_memory(&a, &b, "interface", case);

        // 178af0 (eax: effect) -> al; 178b30 (eax: effect, stack: key, system), ret 8.
        let mut a = base.clone();
        word(&mut a, STACK, EXIT);
        let mut cpu = event_cpu(0x0017_8af0, [PS_FX_HANDLE, junk[1], junk[2], junk[3], STACK, 0x2222, 0x5151, 0xe37]);
        run_lifted(&mut code, &mut cpu, &mut a, "free pair", case);
        let got = kernel_ok("free pair", case, systems::has_free_pair(&mut InGuest, &View(&mut base.clone()), PS_FX_HANDLE));
        assert_eq!(u32::from(got), cpu.gpr[0] & 0xff, "free pair case {case}: al");
        let (mut a, mut b) = (base.clone(), base.clone());
        word(&mut a, STACK, EXIT);
        word(&mut a, STACK + 4, junk[0]);
        word(&mut a, STACK + 8, junk[1]);
        let mut cpu = event_cpu(0x0017_8b30, [PS_FX_HANDLE, junk[1], junk[2], junk[3], STACK, 0x2222, 0x5151, 0xe37]);
        run_lifted(&mut code, &mut cpu, &mut a, "add pair", case);
        assert_eq!(cpu.gpr[4], STACK + 12, "add pair case {case}: ret 8");
        kernel_ok("add pair", case, systems::add_pair(&mut InGuest, &mut View(&mut b), PS_FX_HANDLE, junk[0], junk[1]));
        same_memory(&a, &b, "add pair", case);
    }
}

// ---------------------------------------------------------------------------
// The save policy's effects query `0x1778d0` (`sim_effects::safety`) against
// the lifted function, with its callees `0x17ae50` and `0x17aec0` running
// lifted on one side and typed on the other. One seeded world: up to four
// effects (stopped or not, two definitions, an object or none, a chain of
// the six locations), locations with flagged, unflagged and node-less words
// and random offsets, three players with a unit or none, and four objects:
// two holders of three node matrices each and two units with a bounding
// sphere. The Rust side reads the same world as stores (the effect pool, the
// objects table, the players' units) and the guest's memory for the rest.
// ---------------------------------------------------------------------------

const SF_EFFECTS: u32 = 0x0067_0000;
const SF_EFFECT_DATA: u32 = 0x0067_1000;
const SF_EFFECT_BITS: u32 = 0x0067_3000;
const SF_PLAYERS_PTR: u32 = 0x004e_8c24;
const SF_PLAYERS: u32 = 0x0067_4000;
const SF_PLAYER_DATA: u32 = 0x0067_5000;
const SF_PLAYER_BITS: u32 = 0x0067_7000;
const SF_OBJECTS_PTR: u32 = 0x004e_0300;
const SF_OBJECTS: u32 = 0x0067_8000;
const SF_OBJECT_ENTRIES: u32 = 0x0067_9000;
const SF_OBJECT_BODIES: u32 = 0x0068_0000;
const SF_BODY: u32 = 0x400;
const SF_TAGS: u32 = 0x0069_0000;
const SF_DEFS: u32 = 0x0069_1000;
const SF_ZERO: u32 = 0x0045_dbd8;
const SF_CASES: u32 = 256;

fn safety_float(r: &mut lifted::image::Rng) -> u32 {
    pick(r, &[0, 1.0f32.to_bits(), (-1.0f32).to_bits(), 0.5f32.to_bits(), 2.0f32.to_bits(), 3.5f32.to_bits(), (-2.25f32).to_bits(), 10.0f32.to_bits(), 0x8000_0000, 0x7fc0_0000])
}

#[test]
fn effect_safety_matches_lifted() {
    use sim_effects::table::{Effect, EffectTable};
    use sim_objects::{ObjectCore, ObjectRecord, ObjectTable};
    let Some(image) = lifted::image::Image::get() else { return };
    let mut code = image.original();
    for entry in [0x0017_78d0, 0x0017_ae50, 0x0017_aec0] {
        code.prime(entry);
    }
    let mut r = lifted::image::Rng(0x5eed_0017_78d0);
    let (mut unsafe_seen, mut safe_seen) = (0, 0);
    for case in 0..SF_CASES {
        let mut mem = image.ram.clone();
        mem.bytes.truncate(RAM);
        word(&mut mem, SF_ZERO, 0);
        word(&mut mem, 0x0045_dbc0, 1.0f32.to_bits());

        // The objects: slots 0 and 1 hold node matrices, 2 and 3 are units.
        let mut objects = ObjectTable::default();
        let mut handles = Vec::new();
        for slot in 0..4u32 {
            let mut body = ObjectRecord::with_core(0, 0, SF_BODY as u16);
            if slot < 2 {
                body.set_body_u16(0x116, 0x200);
                for n in 0..3 * 13 {
                    let w = if n % 13 == 0 { pick(&mut r, &[1.0f32.to_bits(), 1.0f32.to_bits(), 2.0f32.to_bits(), 0.5f32.to_bits()]) } else { safety_float(&mut r) };
                    body.set_body_u32(0x200 + n * 4, w);
                }
            } else {
                body.set_field(ObjectCore::BOUND_CENTER, [f32::from_bits(safety_float(&mut r)), f32::from_bits(safety_float(&mut r)), f32::from_bits(safety_float(&mut r))]);
                body.set_field(ObjectCore::BOUND_RADIUS, f32::from_bits(pick(&mut r, &[0, 1.0f32.to_bits(), 2.0f32.to_bits(), 0.5f32.to_bits()])));
            }
            let at = SF_OBJECT_BODIES + slot * SF_BODY;
            mem.bytes[at as usize..(at + SF_BODY) as usize].copy_from_slice(&body.body);
            word(&mut mem, SF_OBJECT_ENTRIES + slot * 12 + 8, at);
            handles.push(objects.alloc(body).unwrap().raw());
        }
        word(&mut mem, SF_OBJECTS_PTR, SF_OBJECTS);
        word(&mut mem, SF_OBJECTS + 0x24, 12);
        word(&mut mem, SF_OBJECTS + 0x44, SF_OBJECT_ENTRIES);

        // The tags: two definitions, each with a reach.
        word(&mut mem, points::TAG_ENTRIES.base, SF_TAGS);
        for tag in 1..3u32 {
            word(&mut mem, SF_TAGS + tag * 16 + 8, SF_DEFS + tag * 0x40);
            word(&mut mem, SF_DEFS + tag * 0x40 + 8, pick(&mut r, &[0, 1.0f32.to_bits(), 2.0f32.to_bits(), 0x7fc0_0000, 0x8000_0000, 5.0f32.to_bits()]));
        }

        // The locations: six rows in three chains.
        word(&mut mem, LOCATIONS_PTR, LOC_HEADER);
        word(&mut mem, LOC_HEADER + 0x44, LOC_DATA);
        let links = [0x8002_0001u32, 0x8003_0002, NONE, 0x8005_0004, NONE, NONE];
        for (i, next) in links.into_iter().enumerate() {
            let at = LOC_DATA + i as u32 * 0x3c;
            word(&mut mem, at + 4, next);
            put16(&mut mem, at + 2, pick(&mut r, &[0xffff, 0xffff, 0x8001, 0x0001, 0x0000, 0x8002, 0x0002]) as u16);
            for axis in 0..3 {
                word(&mut mem, at + 0x30 + axis * 4, safety_float(&mut r));
            }
        }

        // The effects: a random prefix of four slots, some stopped.
        let mut effects = EffectTable::new(0x10, 0x6566);
        word(&mut mem, 0x004e_a93c, SF_EFFECTS);
        word(&mut mem, SF_EFFECTS + 0x24, 0x190);
        word(&mut mem, SF_EFFECTS + 0x44, SF_EFFECT_DATA);
        word(&mut mem, SF_EFFECTS + 0x48, SF_EFFECT_BITS);
        let count = r.below(5);
        word(&mut mem, SF_EFFECTS + 0x38, count);
        let mut bits = 0u32;
        let mut dead = Vec::new();
        for slot in 0..count {
            let mut e = Effect::default();
            e.set_flags(pick(&mut r, &[0, 0, 0, 4, 1, 0x40]) as u16);
            e.set_definition(1 + r.below(2));
            e.set_object(if r.below(5) == 0 { NONE } else { handles[r.below(2) as usize] });
            e.set_location_head(0, pick(&mut r, &[0x8001_0000, 0x8004_0003, 0x8006_0005, NONE, 0x8001_0000]));
            // No view-model: a flagged node would be retail's `0x1664da`.
            e.set_raw_u32(0x58, NONE);
            let h = effects.alloc(e.clone()).unwrap();
            if r.below(6) == 0 {
                dead.push(h);
                continue;
            }
            let at = (SF_EFFECT_DATA + slot * 0x190) as usize;
            mem.bytes[at..at + 0x190].copy_from_slice(&e.bytes);
            put16(&mut mem, at as u32, h.salt());
            bits |= 1 << slot;
        }
        // Freed after the fill, so each effect holds its slot.
        for h in dead {
            effects.delete(h).unwrap();
        }
        word(&mut mem, SF_EFFECT_BITS, bits);

        // The players: three, units from the objects' slots 2 and 3 or none.
        word(&mut mem, SF_PLAYERS_PTR, SF_PLAYERS);
        word(&mut mem, SF_PLAYERS + 0x24, 0x21c);
        word(&mut mem, SF_PLAYERS + 0x38, 3);
        word(&mut mem, SF_PLAYERS + 0x44, SF_PLAYER_DATA);
        word(&mut mem, SF_PLAYERS + 0x48, SF_PLAYER_BITS);
        word(&mut mem, SF_PLAYER_BITS, 0b111);
        let mut units = Vec::new();
        for p in 0..3u32 {
            let unit = pick(&mut r, &[handles[2], handles[3], NONE]);
            let at = SF_PLAYER_DATA + p * 0x21c;
            put16(&mut mem, at, 0x8001 + p as u16);
            word(&mut mem, at + 0x2c, unit);
            units.push(unit);
        }

        // The lifted function: no arguments, `al` the verdict.
        let junk = [r.u32(), r.u32(), r.u32(), r.u32()];
        let mut a = mem.clone();
        word(&mut a, STACK, EXIT);
        let mut cpu = event_cpu(0x0017_78d0, [junk[0], junk[1], junk[2], junk[3], STACK, 0x2222, 0x5151, 0xe37]);
        run_lifted(&mut code, &mut cpu, &mut a, "effect safety", case);
        let want = cpu.gpr[0] & 0xff != 0;

        let got = sim_effects::safety::effect_near_unit(&effects, &units, &objects, &View(&mut mem)).unwrap_or_else(|e| panic!("effect safety case {case}: the kernel faulted: {e:?}"));
        assert_eq!(got, want, "effect safety case {case}");
        if want {
            unsafe_seen += 1;
        } else {
            safe_seen += 1;
        }
    }
    assert!(unsafe_seen > 8 && safe_seen > 8, "the cases cover both verdicts: {unsafe_seen} unsafe, {safe_seen} safe");
}
