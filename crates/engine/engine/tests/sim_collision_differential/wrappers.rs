//! The register-level ports at the small collision-unit entries against
//! the lifted guest: the weapon selection leaves and slot update, the
//! object collision flags and the segment-query wrappers. Each port runs
//! from its entry and again at every retail resume site, the callees
//! between running as guest code; the whole CPU (EFLAGS and its defined
//! bits, XMM, MXCSR) and every byte either side wrote must match.
use super::*;
use sim_collision_bridge::queries::{object_flags, placement_test, point_test, selection, volume_query, wrappers};

type Run<'a> = dyn Fn(&mut CpuAbi, &mut Ram<'a>, u32) -> Result<TransferAbi, GuestFault>;

/// Run the port from `entry` and invoke it again at every resume site,
/// stepping the guest everywhere else.
fn drive<'a>(
    oracle: &mut Oracle<'_>,
    entry: u32,
    sites: &[u32],
    run: &Run<'a>,
    c: &CpuAbi,
    m: &Ram<'a>,
    case: &str,
) -> (Cpu, Ram<'a>) {
    let mut abi = *c;
    let mut mem = m.clone();
    let transfer = run(&mut abi, &mut mem, entry)
        .unwrap_or_else(|f| panic!("{case}: port at {entry:#x}: {f:?}"));
    let mut got = ir_cpu(&abi);
    let mut pc = transfer.target_pc;
    for _ in 0..4_000_000 {
        got.eip = pc;
        if pc == HARNESS_EXIT {
            return (got, mem);
        }
        if pc == entry || sites.contains(&pc) {
            let mut abi = lifted::cpu::from_interp(&got);
            let transfer = run(&mut abi, &mut mem, pc)
                .unwrap_or_else(|f| panic!("{case}: port at {pc:#x}: {f:?}"));
            got = lifted::cpu::to_interp(&abi);
            pc = transfer.target_pc;
            continue;
        }
        oracle.prime(pc);
        pc = interp::step(&mut got, &mut mem, &oracle.cache[&pc])
            .unwrap_or_else(|e| panic!("{case} at {pc:#x}: {e:?}"))
            .target();
    }
    panic!("{case}: step limit at {pc:#x}");
}

fn compare<'a>(
    oracle: &mut Oracle<'_>,
    entry: u32,
    sites: &[u32],
    run: &Run<'a>,
    c: &CpuAbi,
    m: &Ram<'a>,
    case: &str,
) {
    let (mut gc, mut gm) = (ir_cpu(c), m.clone());
    oracle.run(&mut gc, &mut gm, entry);
    let (got, nm) = drive(oracle, entry, sites, run, c, m, case);
    assert_eq!(unrecorded(got), unrecorded(gc), "{case}: CPU");
    for p in nm.touched(&gm, c.esp, (0, 0)) {
        assert_eq!(nm.get(p), gm.get(p), "{case}: byte at {p:#x}");
    }
}

/// The guest's float environment of the live game: masked, PE clear or
/// set. Anything else is a named gap in the ports, not a case.
fn float_cpu(rng: &mut Rng, entry: u32) -> CpuAbi {
    let mut c = entry_cpu(rng, entry);
    c.esp = STACK;
    c.mxcsr = if rng.chance(2) { 0x1f80 } else { 0x1fa0 };
    c.x87.control = 0x027f;
    // An empty x87 stack, so the volume query's widening has a free register.
    c.x87.tag = 0xffff;
    c
}

const GLOBALS: u32 = 0x006b_0000;

#[test]
fn weapon_selection_leaves_match_the_guest() {
    with_oracle("weapon selection leaves", |oracle, image| {
        for mode in [0u32, 1, 2, 3] {
            for selected in [0u32, 1, 2, 3, 7, u32::MAX] {
                let mut m = fresh(image);
                m.word(0x004e_6948, GLOBALS);
                m.word(GLOBALS + 8, mode);
                let mut rng = Rng(0x51 + u64::from(mode) * 16 + u64::from(selected));
                for index in [false, true] {
                    let entry = if index {
                        points::WEAPON_SELECTION_INDEX.base
                    } else {
                        points::WEAPON_SELECTION_MAP.base
                    };
                    let mut c = entry_cpu(&mut rng, entry);
                    c.esp = STACK;
                    c.eax = selected;
                    let case = format!("selection mode {mode} value {selected:#x} at {entry:#x}");
                    if index {
                        compare(oracle, entry, &[], &|c, g, pc| selection::index::run(c, g, pc), &c, &m, &case);
                    } else {
                        compare(oracle, entry, &[], &|c, g, pc| selection::map::run(c, g, pc), &c, &m, &case);
                    }
                }
            }
        }
    });
}

const OBJECTS: u32 = 0x006b_1000;
const OBJECT_DATA: u32 = 0x006b_2000;
const OBJECT: u32 = 0x006b_3000;

#[test]
fn object_collision_flags_match_the_guest() {
    with_oracle("object collision flags", |oracle, image| {
        let mut rng = Rng(0x0b1e_c7f1);
        for n in 0..600u32 {
            let mut m = fresh(image);
            m.word(0x004e_0300, OBJECTS);
            m.word(OBJECTS + 0x44, OBJECT_DATA);
            // Slot 5; the object's bytes random, its mode byte steered.
            let slot = OBJECT_DATA + 12 * 5;
            m.store(slot + 2, &[rng.below(256) as u8]);
            m.word(slot + 8, OBJECT);
            for at in (0..0x400).step_by(4) {
                m.word(OBJECT + at, (rng.below(0x1_0000) << 16) | rng.below(0x1_0000));
            }
            m.store(OBJECT + 0xaa, &[[0u8, 0xb, 0xb, 5, 0xff, 0x80][(n % 6) as usize]]);
            let mut c = entry_cpu(&mut rng, points::OBJECT_COLLISION_FLAGS.base);
            c.esp = STACK;
            c.eax = 0xabcd_0005;
            compare(
                oracle,
                points::OBJECT_COLLISION_FLAGS.base,
                &[],
                &|c, g, pc| object_flags::run(c, g, pc),
                &c,
                &m,
                &format!("object flags {n}"),
            );
        }
    });
}

const SLOT_BLOCKS: u32 = 0x006b_4000;

/// The slot update where the kind's status is -1: the status callee runs
/// and no later callee does.
#[test]
fn weapon_slot_update_without_a_status_matches_the_guest() {
    with_oracle("weapon slot update", |oracle, image| {
        let mut rng = Rng(0x5107_0001);
        for n in 0..96u32 {
            let mut m = fresh(image);
            let block = [u32::MAX, 0, 1][(n % 3) as usize];
            let flag = [u32::MAX, 5][((n / 3) % 2) as usize];
            m.word(STACK + 4, block);
            m.word(STACK + 8, flag);
            m.word(STACK + 12, n % 2);
            m.word(0x004e_9bc8, SLOT_BLOCKS);
            // The slot state: held word -1 or a word the status names.
            let slot = SLOT_BLOCKS.wrapping_add(block.wrapping_mul(0x20cc)).wrapping_add((n % 2) * 0x1010 + 0xc);
            m.word(slot.wrapping_add(0x1008), [u32::MAX, 3][((n / 6) % 2) as usize]);
            m.store(slot.wrapping_add(0x100c), &[0xff, 0xff]);
            let mut c = float_cpu(&mut rng, points::WEAPON_SLOT_UPDATE.base);
            // A kind past 0x28 has no status.
            c.ebx = 0x30 + (n % 5) * 0x10;
            compare(
                oracle,
                points::WEAPON_SLOT_UPDATE.base,
                selection::slot::SITES,
                &|c, g, pc| selection::slot::run(c, g, pc),
                &c,
                &m,
                &format!("slot update {n}"),
            );
        }
    });
}

const END: u32 = VECTORS + 0x40;
const CLIPPED: u32 = 0x0063_7000;

/// J's world with no collideable objects, so the query is the structure
/// BSP alone.
fn world(image: &[u8], wall: bool) -> Ram<'_> {
    let mut m = super::query::fixture(image, wall, 0, 23);
    for (heads, _, _) in REFERENCES {
        m.word(heads, u32::MAX);
    }
    m
}

#[test]
fn segment_query_wrappers_match_the_guest() {
    with_oracle("segment query wrappers", |oracle, image| {
        let mut rng = Rng(0x16a0_4001);
        for n in 0..24u32 {
            let wall = n % 2 == 0;
            let mut m = world(image, wall);
            let start = [-2.0, 0.0, 0.0];
            let end = [[2.0, 0.0, 0.0], [-1.0, 0.0, 0.0], [2.0, 3.0, -1.0]][(n % 3) as usize];
            put_vector(&mut m, START, start);
            put_vector(&mut m, END, end);
            m.store(OUT, &[0xa5; 0x5c]);
            m.store(CLIPPED, &[0x5a; 16]);
            // 0x16a040: start eax, end ecx, ignore_b edx; flags, ignore_a, out.
            m.word(STACK + 4, 4 | (1 << 28) * (n / 6 % 2));
            m.word(STACK + 8, u32::MAX);
            m.word(STACK + 12, OUT);
            let mut c = float_cpu(&mut rng, points::COLLISION_SEGMENT_QUERY.base);
            (c.eax, c.ecx, c.edx) = (START, END, u32::MAX);
            compare(
                oracle,
                points::COLLISION_SEGMENT_QUERY.base,
                wrappers::segment::SITES,
                &|c, g, pc| wrappers::segment::run(c, g, pc),
                &c,
                &m,
                &format!("segment {n}"),
            );
            // 0x16a7c0: start esi, end edi, ignore_a edx, ignore_b ecx; out.
            m.word(STACK + 4, CLIPPED);
            let mut c = float_cpu(&mut rng, points::COLLISION_SEGMENT_CLIP.base);
            (c.esi, c.edi, c.edx, c.ecx) = (START, END, u32::MAX, u32::MAX);
            c.ebx = 0x1234_5600 | n;
            compare(
                oracle,
                points::COLLISION_SEGMENT_CLIP.base,
                wrappers::clip::SITES,
                &|c, g, pc| wrappers::clip::run(c, g, pc),
                &c,
                &m,
                &format!("clip {n}"),
            );
        }
    });
}

const RESULT: u32 = 0x006b_5000;

#[test]
fn instance_record_wrapper_matches_the_guest() {
    with_oracle("collision instance record", |oracle, image| {
        let mut rng = Rng(0x1694_3001);
        for scale in [2.0f32, 0.5] {
            for n in 0..8u32 {
                let mut m = world(image, false);
                super::instance::populate_instance_cluster(&mut m, scale);
                let flags = [8u32, 4 | 8, 0x18, 8 | 0x20000][(n % 4) as usize];
                put_vector(&mut m, START, [3., 3., 2.]);
                put_vector(&mut m, DELTA, [0., 4. * (n / 4 + 1) as f32, 0.]);
                m.store(RESULT, &[0xa5; 0x5c]);
                // 0x169430: flags eax, record edi; key, start, delta.
                m.word(STACK + 4, 0);
                m.word(STACK + 8, START);
                m.word(STACK + 12, DELTA);
                let mut c = float_cpu(&mut rng, points::COLLISION_INSTANCE_QUERY.base);
                (c.eax, c.edi) = (flags, RESULT);
                compare(
                    oracle,
                    points::COLLISION_INSTANCE_QUERY.base,
                    wrappers::instance_query::SITES,
                    &|c, g, pc| wrappers::instance_query::run(c, g, pc),
                    &c,
                    &m,
                    &format!("instance record {n} scale {scale}"),
                );
            }
        }
    });
}

const OBJECT_TABLE: u32 = 0x006b_6000;
const OBJECT_SLOTS: u32 = 0x006b_6100;
const OBJECT_BODY: u32 = 0x006b_6200;

/// The object record form on an object the validity test answers for, so
/// no object test runs.
#[test]
fn object_record_wrapper_without_a_test_matches_the_guest() {
    with_oracle("collision object record", |oracle, image| {
        let mut rng = Rng(0x1696_d001);
        for n in 0..16u32 {
            let mut m = world(image, false);
            m.word(0x004e_0300, OBJECT_TABLE);
            m.word(OBJECT_TABLE + 0x44, OBJECT_SLOTS);
            m.word(OBJECT_SLOTS + 12 * 3 + 8, OBJECT_BODY);
            // The body's first flag byte set: the walk stops at the object.
            m.word(OBJECT_BODY + 4, 1);
            m.word(OBJECT_BODY + 0x14, u32::MAX);
            put_vector(&mut m, START, [-2.0, 0.0, 0.0]);
            put_vector(&mut m, DELTA, [4.0, 0.0, 0.0]);
            m.store(RESULT, &[0xa5; 0x5c]);
            // flags eax, record edi; object, start, delta, ignore_a, ignore_b.
            for (i, v) in [3, START, DELTA, u32::MAX, u32::MAX].into_iter().enumerate() {
                m.word(STACK + 4 + 4 * i as u32, v);
            }
            let mut c = float_cpu(&mut rng, points::COLLISION_OBJECT_QUERY.base);
            (c.eax, c.edi) = ([8u32, 0x18, 0x20008][(n % 3) as usize], RESULT);
            compare(
                oracle,
                points::COLLISION_OBJECT_QUERY.base,
                wrappers::object_query::SITES,
                &|c, g, pc| wrappers::object_query::run(c, g, pc),
                &c,
                &m,
                &format!("object record {n}"),
            );
        }
    });
}

#[test]
fn placement_test_matches_the_guest() {
    with_oracle("collision placement test", |oracle, image| {
        let mut rng = Rng(0x1691_a001);
        for scale in [2.0f32, 0.5, 1.0] {
            for n in 0..12u32 {
                let mut m = world(image, false);
                super::instance::populate_instance_cluster(&mut m, scale);
                put_vector(&mut m, START, [[3., 3., 2.], [3., 9., 2.], [100., 3., 2.]][(n % 3) as usize]);
                put_vector(&mut m, DELTA, [0., [4., 1., -4., 0.][(n / 3 % 4) as usize], 0.]);
                m.store(RESULT, &[0xa5; 0x5c]);
                m.float(RESULT + 4, [1.0, 0.5, 0.0, f32::NAN][(n / 6 % 4) as usize]);
                // flags, filter, start, delta.
                for (i, v) in [[0u32, 0x40000][(n % 2) as usize], 0x7e, START, DELTA].into_iter().enumerate() {
                    m.word(STACK + 4 + 4 * i as u32, v);
                }
                let mut c = float_cpu(&mut rng, points::COLLISION_PLACEMENT_TEST.base);
                (c.eax, c.ebx) = (0, RESULT);
                compare(
                    oracle,
                    points::COLLISION_PLACEMENT_TEST.base,
                    placement_test::SITES,
                    &|c, g, pc| placement_test::run(c, g, pc),
                    &c,
                    &m,
                    &format!("placement {n} scale {scale}"),
                );
            }
        }
    });
}

#[test]
fn point_test_matches_the_guest() {
    with_oracle("collision point test", |oracle, image| {
        let mut rng = Rng(0x168f_4001);
        let samples = [[-2.0f32, 0.0, 0.0], [2.0, 0.0, 0.0], [0.5, 1.0, -1.0], [f32::NAN, 0.0, 0.0]];
        for wall in [false, true] {
            for flags in [1u32, 2, 4, 6, 8, 0xc, 0xe, 0x3e] {
                for (i, p) in samples.into_iter().enumerate() {
                    let mut m = world(image, wall);
                    put_vector(&mut m, POINT, p);
                    // flags, point, ignore_a, ignore_b.
                    for (k, v) in [flags, POINT, u32::MAX, u32::MAX].into_iter().enumerate() {
                        m.word(STACK + 4 + 4 * k as u32, v);
                    }
                    let mut c = float_cpu(&mut rng, points::COLLISION_POINT_TEST.base);
                    c.ebp = 0x1357_9bdf;
                    compare(
                        oracle,
                        points::COLLISION_POINT_TEST.base,
                        point_test::SITES,
                        &|c, g, pc| point_test::run(c, g, pc),
                        &c,
                        &m,
                        &format!("point wall {wall} flags {flags:#x} point {i}"),
                    );
                }
            }
        }
    });
}

const LISTS: u32 = 0x006b_7000;

/// The volume query's own words, not its list callees' (the object lists
/// are empty): the probe, the x87 widening, the marks and the counters.
#[test]
fn volume_query_matches_the_guest() {
    with_oracle("collision volume query", |oracle, image| {
        let mut rng = Rng(0x16a4_4001);
        for radius in [3.0f32, 0.1, 1e30] {
            for flags in [0u32, 2, 4, 8, 0xc, 0x1_000c] {
                let mut m = world(image, false);
                super::instance::populate_instance_cluster(&mut m, 2.);
                m.word(0x004d_e2e0, LISTS);
                for i in 0..16 {
                    m.word(LISTS + 4 * i, u32::MAX);
                }
                m.word(0x004d_e2e4, LISTS + 0x100);
                put_vector(&mut m, START, [3., 3., 2.]);
                put_vector(&mut m, DELTA, [0., 4., 0.]);
                m.store(RESULT, &[0xa5; 0x20]);
                m.float(STACK + 12, radius);
                // flags, centre, radius, a3, a4, a5, a6, out.
                for (i, v) in [flags, START, STACK + 12, DELTA, DELTA, u32::MAX, u32::MAX, RESULT].into_iter().enumerate() {
                    if i != 2 {
                        m.word(STACK + 4 + 4 * i as u32, v);
                    }
                }
                let mut c = float_cpu(&mut rng, points::COLLISION_VOLUME_QUERY.base);
                c.ebp = 0x2468_ace0;
                compare_relaxed(
                    oracle,
                    points::COLLISION_VOLUME_QUERY.base,
                    volume_query::SITES,
                    &|c, g, pc| volume_query::run(c, g, pc),
                    &c,
                    &m,
                    &format!("volume flags {flags:#x} radius {radius}"),
                );
            }
        }
    });
}

/// [`compare`] outside the empty x87 slots (the original leaves the
/// widened sum in the freed register) and the x87 condition codes.
fn compare_relaxed<'a>(
    oracle: &mut Oracle<'_>,
    entry: u32,
    sites: &[u32],
    run: &Run<'a>,
    c: &CpuAbi,
    m: &Ram<'a>,
    case: &str,
) {
    let (mut gc, mut gm) = (ir_cpu(c), m.clone());
    oracle.run(&mut gc, &mut gm, entry);
    let (mut got, nm) = drive(oracle, entry, sites, run, c, m, case);
    for (slot, value) in gc.x87.st.iter().enumerate() {
        if gc.x87.tag >> (2 * slot) & 3 == 3 {
            got.x87.st[slot] = *value;
        }
    }
    got.x87.status = (got.x87.status & STATUS_KEPT as u16) | (gc.x87.status & !(STATUS_KEPT as u16));
    assert_eq!(unrecorded(got), unrecorded(gc), "{case}: CPU");
    for p in nm.touched(&gm, c.esp, (0, 0)) {
        assert_eq!(nm.get(p), gm.get(p), "{case}: byte at {p:#x}");
    }
}

/// The private contact query omits `0x16a0a0` for instances its sphere
/// cannot reach. The volume query resumes at its first instance key
/// (`0x16a62b`, `edi` before it) and runs to sphere contact's return site:
/// the registers and every byte outside the dead stack below the volume
/// query's frame match the lifted loop, which calls every new key.
#[test]
fn volume_query_skips_instances_out_of_reach() {
    const RESUME: u32 = 0x0016_a62b;
    const CONTACT_RETURN: u32 = 0x0016_a994;
    const CLUSTER_TEST: u32 = 0x0016_a0a0;
    const PLACEMENTS: u32 = 0x006a_0000;
    const KEYS: u32 = 0x006b_8000;
    with_oracle("collision volume query instance reach", |oracle, image| {
        // RESUME is an internal return site. Lift its enclosing function
        // first so the oracle has the instructions on either side of it.
        oracle.prime(points::COLLISION_VOLUME_QUERY.base);
        let entry = STACK - 0x1_0000;
        let low = entry - 0x1018 - 16;
        let out = entry + 0x24 + 0x168;
        for mxcsr in [0x1fa0u32, 0x1f80] {
            let mut m = world(image, false);
            super::instance::populate_instance_cluster(&mut m, 1.);
            put_vector(&mut m, START, [3., 5., 2.]);
            // Overlapping, far, tangent, unordered, far.
            let centres = [[3., 5., 2.], [30., 5., 2.], [5., 5., 2.], [f32::NAN, 5., 2.], [3., 5., -30.]];
            let first: Vec<u8> = (0..0x58).map(|i| m.get(PLACEMENTS + i)).collect();
            for (k, centre) in centres.into_iter().enumerate() {
                let at = PLACEMENTS + 0x58 * k as u32;
                m.store(at, &first);
                put_vector(&mut m, at + 0x3c, centre);
                m.float(at + 0x48, 1.);
            }
            let keys = [1u16, 0, 4, 2, 0, 3, 1];
            for (i, key) in keys.into_iter().enumerate() {
                m.store(KEYS + 2 * i as u32, &key.to_le_bytes());
                m.word(0x004e_7c20 + 4 * u32::from(key), 0);
            }
            m.word(CLUSTERS + 0x98, keys.len() as u32);
            m.word(CLUSTERS + 0x9c, KEYS);
            m.word(0x004e_7c1c, 7);
            for (i, saved) in [0x1111_0001u32, 0x2222_0002, 0x3333_0003, 0x4444_0004].into_iter().enumerate() {
                m.word(low + 4 * i as u32, saved);
            }
            m.word(low + 0x10, 0);
            m.word(low + 0x14, 0);
            m.word(low + 0xc24, 1);
            m.word(entry, CONTACT_RETURN);
            for (i, v) in [4, START, 1.0f32.to_bits(), u32::MAX, u32::MAX, u32::MAX, u32::MAX, out].into_iter().enumerate() {
                m.word(entry + 4 + 4 * i as u32, v);
            }
            m.store(out, &[0; 8]);
            let mut c = entry_cpu(&mut Rng(0x16a0_a001), RESUME);
            (c.esp, c.ebx, c.esi, c.edi) = (low, 4, CLUSTERS, u32::MAX);
            c.mxcsr = mxcsr;
            c.x87.control = 0x027f;
            c.x87.tag = 0xffff;
            let case = format!("instance reach mxcsr {mxcsr:#x}");

            let (mut guest, mut gm, mut calls) = (ir_cpu(&c), m.clone(), 0);
            let mut pc = RESUME;
            for _ in 0..4_000_000 {
                if pc == CONTACT_RETURN {
                    break;
                }
                calls += u32::from(pc == CLUSTER_TEST);
                guest.eip = pc;
                oracle.prime(pc);
                pc = interp::step(&mut guest, &mut gm, &oracle.cache[&pc])
                    .unwrap_or_else(|e| panic!("{case} guest at {pc:#x}: {e:?}"))
                    .target();
            }

            assert_eq!(pc, CONTACT_RETURN, "{case}: guest step limit");
            let (mut got, mut nm, mut native_calls) = (ir_cpu(&c), m.clone(), 0);
            let mut pc = RESUME;
            for _ in 0..4_000_000 {
                if pc == CONTACT_RETURN {
                    break;
                }
                if volume_query::SITES.contains(&pc) {
                    let mut abi = lifted::cpu::from_interp(&got);
                    let transfer = volume_query::run(&mut abi, &mut nm, pc)
                        .unwrap_or_else(|f| panic!("{case}: port at {pc:#x}: {f:?}"));
                    got = lifted::cpu::to_interp(&abi);
                    pc = transfer.target_pc;
                    continue;
                }
                native_calls += u32::from(pc == CLUSTER_TEST);
                got.eip = pc;
                oracle.prime(pc);
                pc = interp::step(&mut got, &mut nm, &oracle.cache[&pc])
                    .unwrap_or_else(|e| panic!("{case} at {pc:#x}: {e:?}"))
                    .target();
            }

            assert_eq!(pc, CONTACT_RETURN, "{case}: native step limit");
            assert_eq!(got.gpr, guest.gpr, "{case}: registers");
            assert_eq!(got.eflags, guest.eflags, "{case}: flags");
            assert_eq!(got.mxcsr, guest.mxcsr, "{case}: MXCSR");
            for p in nm.touched(&gm, low, (low - 0x8000, low)) {
                assert_eq!(nm.get(p), gm.get(p), "{case}: byte at {p:#x}");
            }
            assert_eq!(calls, 5, "{case}: one retail call for each new key");
            // PE clear keeps every call.
            let expected = if mxcsr == 0x1fa0 { 3 } else { 5 };
            assert_eq!(native_calls, expected, "{case}: native calls");
        }
    });
}
