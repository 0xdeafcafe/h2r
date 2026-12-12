//! The object, effect and variant bodies of the `0x2116xx`..`0x2130xx`
//! family against the lifted guest: the object collector `0x2116f0`, the
//! effect table update `0x2118c0`, the effect offset `0x211b70`, the curve
//! point `0x212100`, the variant finder `0x212c20` and the variant defaults
//! `0x212f40`. Their guest callees (`0xc8a40`, `0xc8f60`, `0x211830`,
//! `0x211fd0`, the stack probe, `0x215900`, `0x3207ed`, `0x19d220`,
//! `0xbfe20`) run as guest code between the port's segments. The CPU,
//! flags, x87 state and every stored byte must match.
use super::*;
use sim_collision_bridge::clusters::{
    curve_point, effect_offset, effect_update, object_collect, variant_defaults, variant_find,
};

type Body<'b> = &'b dyn Fn(&mut CpuAbi, &mut Ram<'_>, u32) -> Result<TransferAbi, GuestFault>;

const HDR: u32 = 0x0065_0000;
const ARRAY: u32 = 0x0065_1000;
const OBJECTS: u32 = 0x0065_2000;
const TAG_TABLE: u32 = 0x0065_4000;
const TAG_BODY: u32 = 0x0065_5000;
const ENTRIES: u32 = 0x0065_8000;
const OUT: u32 = 0x0066_0000;
const NAME: u32 = 0x0066_1000;
const RECORD: u32 = 0x0066_2000;
const SCRATCH: u32 = 0x0066_4000;
const POINTS: u32 = 0x0066_6000;

fn run_port<'m>(
    oracle: &mut Oracle<'_>,
    c: &CpuAbi,
    m: &Ram<'m>,
    case: &str,
    entry: u32,
    sites: &[u32],
    body: Body<'_>,
) -> (Cpu, Ram<'m>) {
    let mut abi = *c;
    let mut mem = m.clone();
    let mut pc = entry;
    let mut transfer = body(&mut abi, &mut mem, pc)
        .unwrap_or_else(|f| panic!("{case}: port at {pc:#x}: {f:?}"));
    let mut got = ir_cpu(&abi);
    for _ in 0..4_000_000 {
        pc = transfer.target_pc;
        got.eip = pc;
        if pc == HARNESS_EXIT {
            return (got, mem);
        }
        if pc == entry || sites.contains(&pc) {
            let mut abi = lifted::cpu::from_interp(&got);
            transfer = body(&mut abi, &mut mem, pc)
                .unwrap_or_else(|f| panic!("{case}: port at {pc:#x}: {f:?}"));
            got = lifted::cpu::to_interp(&abi);
            continue;
        }
        oracle.prime(pc);
        let step = interp::step(&mut got, &mut mem, &oracle.cache[&pc])
            .unwrap_or_else(|e| panic!("{case} at {pc:#x}: {e:?}"));
        transfer = TransferAbi::jump(step.target());
    }
    panic!("{case}: step limit at {pc:#x}");
}

fn compare(
    oracle: &mut Oracle<'_>,
    c: &CpuAbi,
    m: &Ram<'_>,
    case: &str,
    entry: u32,
    sites: &[u32],
    body: Body<'_>,
) {
    let (mut gc, mut gm) = (ir_cpu(c), m.clone());
    oracle.run(&mut gc, &mut gm, entry);
    let (got, nm) = run_port(oracle, c, m, case, entry, sites, body);
    assert_eq!(unrecorded(got), unrecorded(gc), "{case}: CPU");
    for p in nm.touched(&gm, c.esp, (0, 0)) {
        assert_eq!(nm.get(p), gm.get(p), "{case}: byte at {p:#x}");
    }
}

/// The float environments the ports answer: masked exceptions, nearest
/// rounding, any precision, an empty x87 stack.
fn float_env(c: &mut CpuAbi, rng: &mut Rng) {
    c.mxcsr = [0x1f80, 0x1fa0][rng.below(2) as usize];
    c.x87.control = [0x027f, 0x037f, 0x007f][rng.below(3) as usize];
    c.x87.tag = 0xffff;
    c.x87.status = (rng.below(8) as u16) << 11;
}

/// A float that is zero or a plain normal magnitude (the SSE model's
/// operand range), on the eighth grid.
fn plain(rng: &mut Rng, r: u32) -> f32 {
    rng.eighths(r)
}

/// A strictly positive spacing.
fn spacing(rng: &mut Rng) -> f32 {
    0.5 + rng.below(24) as f32 / 8.0
}

fn put3(m: &mut Ram<'_>, at: u32, v: [f32; 3]) {
    for (i, x) in v.into_iter().enumerate() {
        m.float(at + 4 * i as u32, x);
    }
}

fn entry_at(rng: &mut Rng, point: &'static points::Point) -> CpuAbi {
    let mut c = entry_cpu(rng, point.base);
    c.esp = STACK;
    c
}

// ---- 0x212100 ----------------------------------------------------------

#[test]
fn curve_point_matches_the_guest() {
    with_oracle("curve point differential test", |oracle, image| {
        let m0 = fresh(image);
        for n in 0..64u64 {
            let mut rng = Rng(0x5eed_0c10_0000_0001 ^ (n + 1));
            let mut m = m0.clone();
            for k in 0..4u32 {
                put3(&mut m, POINTS + 0x10 * k, [plain(&mut rng, 8), plain(&mut rng, 8), plain(&mut rng, 8)]);
            }
            m.word(STACK, HARNESS_EXIT);
            m.word(STACK + 4, OUT);
            m.float(STACK + 8, plain(&mut rng, 4));
            m.float(STACK + 12, spacing(&mut rng));
            m.float(STACK + 16, plain(&mut rng, 4));
            let mut c = entry_at(&mut rng, &points::CURVE_POINT);
            float_env(&mut c, &mut rng);
            (c.eax, c.edx, c.ecx, c.esi) = (POINTS, POINTS + 0x10, POINTS + 0x20, POINTS + 0x30);
            compare(
                oracle,
                &c,
                &m,
                &format!("curve point {n}"),
                points::CURVE_POINT.base,
                curve_point::SITES,
                &|c, m, pc| curve_point::run(c, m, pc),
            );
        }
    });
}

// ---- 0x211b70 ----------------------------------------------------------

/// The effect table, the object records and the tag data one effect offset
/// reads, and the fallback vector.
fn effect_world(m: &mut Ram<'_>, rng: &mut Rng, count: u16) {
    m.store(0x4f9cbc, &count.to_le_bytes());
    for i in 0..4u32 {
        let e = 0x4f9cc0 + 32 * i;
        m.store(e, &[(rng.below(4) != 0) as u8]);
        for k in 1..8u32 {
            m.float(e + 4 * k, plain(rng, 4));
        }
    }
    m.word(0x4e0348, HDR);
    m.word(HDR + 0x88, OBJECTS);
    m.word(0x4e3b44, TAG_TABLE);
    for i in 0..4u32 {
        m.word(OBJECTS + 0x88 * i + 0x50, i);
        m.word(TAG_TABLE + 0x10 * i + 8, TAG_BODY + 0x40 * i);
        m.float(TAG_BODY + 0x40 * i + 0x10, plain(rng, 2).abs());
        m.word(TAG_BODY + 0x40 * i + 0x14, rng.next());
        m.float(TAG_BODY + 0x40 * i + 0x18, plain(rng, 2).abs());
    }
    m.word(0x4687a4, SCRATCH);
    put3(m, SCRATCH, [plain(rng, 4), plain(rng, 4), plain(rng, 4)]);
    put3(m, POINTS, [plain(rng, 4), plain(rng, 4), plain(rng, 4)]);
    m.word(0x4fa0c0, rng.below(1000));
}

#[test]
fn effect_offset_matches_the_guest() {
    with_oracle("effect offset differential test", |oracle, image| {
        let m0 = fresh(image);
        // Indices: in range, negative, at and past the count.
        let indices: [u16; 8] = [0, 1, 2, 3, 0xffff, 0x8001, 4, 9];
        for n in 0..64u64 {
            let mut rng = Rng(0x5eed_0b70_0000_0001 ^ (n + 1));
            let mut m = m0.clone();
            effect_world(&mut m, &mut rng, 4);
            m.word(STACK, HARNESS_EXIT);
            m.word(STACK + 4, POINTS);
            m.word(STACK + 8, rng.below(4));
            let mut c = entry_at(&mut rng, &points::EFFECT_OFFSET);
            float_env(&mut c, &mut rng);
            c.eax = (c.eax & 0xffff_0000) | u32::from(indices[(n % 8) as usize]);
            c.edi = OUT;
            compare(
                oracle,
                &c,
                &m,
                &format!("effect offset {n}"),
                points::EFFECT_OFFSET.base,
                effect_offset::SITES,
                &|c, m, pc| effect_offset::run(c, m, pc),
            );
        }
    });
}

// ---- 0x2118c0 ----------------------------------------------------------

#[test]
fn effect_update_matches_the_guest() {
    with_oracle("effect update differential test", |oracle, image| {
        let m0 = fresh(image);
        for n in 0..48u64 {
            let mut rng = Rng(0x5eed_18c0_0000_0001 ^ (n + 1));
            let mut m = m0.clone();
            let count = [0u32, 1, 2, 3, 4][(n % 5) as usize];
            m.word(0x4e0348, HDR);
            m.word(HDR + 0x84, count);
            m.word(HDR + 0x88, OBJECTS);
            m.word(0x4e3b44, TAG_TABLE);
            m.word(0x4e7408, SCRATCH);
            m.word(SCRATCH + 4, rng.next());
            m.word(0x4fa0c0, rng.below(100));
            for i in 0..4u32 {
                let rec = OBJECTS + 0x88 * i;
                // Some records have no tag.
                m.word(rec + 0x50, if rng.below(4) == 0 { u32::MAX } else { i });
                for k in 0..3 {
                    m.float(rec + 0x54 + 4 * k, plain(&mut rng, 4));
                }
                m.float(rec + 0x60, plain(&mut rng, 2));
                m.word(TAG_TABLE + 0x10 * i + 8, TAG_BODY + 0x40 * i);
                m.float(TAG_BODY + 0x40 * i, plain(&mut rng, 2));
                m.float(TAG_BODY + 0x40 * i + 4, plain(&mut rng, 2));
                m.float(TAG_BODY + 0x40 * i + 0xc, plain(&mut rng, 2));
                m.float(TAG_BODY + 0x40 * i + 8, plain(&mut rng, 2));
                let e = 0x4f9cc0 + 32 * i;
                for k in [1u32, 2, 3] {
                    m.float(e + 4 * k, rng.below(9) as f32 / 8.0);
                }
            }
            m.word(STACK, HARNESS_EXIT);
            let mut c = entry_at(&mut rng, &points::EFFECT_TABLE_UPDATE);
            float_env(&mut c, &mut rng);
            compare(
                oracle,
                &c,
                &m,
                &format!("effect update {n} count {count}"),
                points::EFFECT_TABLE_UPDATE.base,
                effect_update::SITES,
                &|c, m, pc| effect_update::run(c, m, pc),
            );
        }
    });
}

// ---- 0x2116f0 ----------------------------------------------------------

#[test]
fn object_collect_matches_the_guest() {
    with_oracle("object collect differential test", |oracle, image| {
        let m0 = fresh(image);
        for n in 0..96u64 {
            let mut rng = Rng(0x5eed_16f0_0000_0001 ^ (n + 1));
            let mut m = m0.clone();
            m.word(0x4e0300, HDR);
            m.word(HDR + 0x44, ARRAY);
            m.word(0x4e3b44, TAG_TABLE);
            // One object (datum 0) of type 0 or 1, tag 0, the chain ends.
            m.store(ARRAY + 3, &[rng.below(2) as u8]);
            m.word(ARRAY + 8, OBJECTS);
            m.word(OBJECTS, 0);
            m.word(OBJECTS + 0x10, u32::MAX);
            m.store(OBJECTS + 0x10a, &[(rng.below(4) == 0) as u8 * 4]);
            m.word(TAG_TABLE + 8, TAG_BODY);
            m.word(TAG_BODY + 0x1c8, rng.below(4));
            m.word(TAG_BODY + 0x1cc, ENTRIES);
            for k in 0..0x40u32 {
                m.word(ENTRIES + 4 * k, rng.next());
            }
            let capacity = rng.below(5);
            m.word(STACK, HARNESS_EXIT);
            m.word(STACK + 4, [u32::MAX, 0, 1, 2][(n % 4) as usize]);
            m.word(STACK + 8, rng.below(5));
            m.word(STACK + 12, rng.below(4));
            m.word(STACK + 16, OUT);
            m.word(STACK + 20, capacity);
            let mut c = entry_at(&mut rng, &points::OBJECT_COLLECT);
            c.edx = 0;
            compare(
                oracle,
                &c,
                &m,
                &format!("object collect {n}"),
                points::OBJECT_COLLECT.base,
                object_collect::SITES,
                &|c, m, pc| object_collect::run(c, m, pc),
            );
        }
    });
}

// ---- 0x212c20 ----------------------------------------------------------

#[test]
fn variant_find_matches_the_guest() {
    with_oracle("variant find differential test", |oracle, image| {
        let m0 = fresh(image);
        // (name, record wanted, handle out wanted, scenario header)
        let cases: [(bool, bool, bool, u32); 8] = [
            (true, false, false, 0),
            (true, true, true, 0),
            (false, false, false, 0),
            (false, true, false, 0),
            (false, true, true, 0),
            (false, true, false, SCRATCH),
            (true, false, true, 0),
            (false, true, true, SCRATCH),
        ];
        for (n, (named, record, handle, scenario)) in cases.into_iter().enumerate() {
            let mut rng = Rng(0x5eed_2c20_0000_0001 ^ (n as u64 + 1));
            let mut m = m0.clone();
            // A name `A`, or the empty string.
            m.store(NAME, &[if named { 0x41 } else { 0 }, 0, 0, 0]);
            m.word(0x4e034c, scenario);
            // The scenario header: no handle, so the default has no tag name.
            m.word(SCRATCH + 0x16c, u32::MAX);
            m.word(STACK, HARNESS_EXIT);
            m.word(STACK + 4, NAME);
            m.word(STACK + 8, if record { RECORD } else { 0 });
            m.word(STACK + 12, if handle { OUT } else { 0 });
            let mut c = entry_at(&mut rng, &points::VARIANT_FIND);
            c.ebx = rng.next();
            compare(
                oracle,
                &c,
                &m,
                &format!("variant find {n}"),
                points::VARIANT_FIND.base,
                variant_find::SITES,
                &|c, m, pc| variant_find::run(c, m, pc),
            );
        }
    });
}

// ---- 0x212f40 ----------------------------------------------------------

#[test]
fn variant_defaults_matches_the_guest() {
    with_oracle("variant defaults differential test", |oracle, image| {
        let m0 = fresh(image);
        // Every kind, and two past the table.
        for kind in 0..0x1eu32 {
            let mut rng = Rng(0x5eed_2f40_0000_0001 ^ (u64::from(kind) + 1));
            let mut m = m0.clone();
            for k in 0..0x50u32 {
                m.word(RECORD + 4 * k, rng.next());
            }
            m.word(STACK, HARNESS_EXIT);
            let mut c = entry_at(&mut rng, &points::VARIANT_DEFAULTS);
            c.esi = RECORD;
            c.edi = kind;
            compare(
                oracle,
                &c,
                &m,
                &format!("variant defaults kind {kind}"),
                points::VARIANT_DEFAULTS.base,
                variant_defaults::SITES,
                &|c, m, pc| variant_defaults::run(c, m, pc),
            );
        }
    });
}
