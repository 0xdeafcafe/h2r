//! The small family bodies (`sim_collision_bridge::clusters::thunks`) against
//! the lifted guest: each entry and every resume site, with the callees
//! running as guest code between the port's segments (the pattern of
//! `bsp_switch`). One case set per body; the CPU, flags and every stored
//! byte must match.
use super::*;
use sim_collision_bridge::clusters::thunks as t;

type Body<'b> = &'b dyn Fn(&mut CpuAbi, &mut Ram<'_>, u32) -> Result<TransferAbi, GuestFault>;

const TABLE: u32 = 0x0065_0000;
const ARRAY: u32 = 0x0065_1000;
const OBJECTS: u32 = 0x0065_2000;
const VARIANT: u32 = 0x0066_0000;
const RECORD: u32 = 0x0067_0000;

/// `0x2d67c7` (handle close's callee, `ret 8`) ends in kernel imports the
/// harness cannot run: it stands in, as success (EAX 0), in both arms.
const CLOSE: u32 = 0x002d_67c7;

/// The stand-in's return target when `pc` is [`CLOSE`].
fn stand_in(pc: u32, c: &mut Cpu, m: &mut impl interp::Memory) -> Option<u32> {
    if pc != CLOSE {
        return None;
    }
    let mut ret = [0u8; 4];
    m.read(c.gpr[4], &mut ret).ok()?;
    c.gpr[0] = 0;
    c.gpr[4] = c.gpr[4].wrapping_add(12);
    Some(u32::from_le_bytes(ret))
}

/// [`Oracle::run`] with [`stand_in`].
fn run_guest(oracle: &mut Oracle<'_>, c: &mut Cpu, m: &mut Ram<'_>, mut pc: u32) {
    for _ in 0..4_000_000 {
        c.eip = pc;
        if pc == HARNESS_EXIT {
            return;
        }
        if let Some(next) = stand_in(pc, c, m) {
            pc = next;
            continue;
        }
        oracle.prime(pc);
        pc = interp::step(c, m, &oracle.cache[&pc]).unwrap_or_else(|e| panic!("at {pc:#x}: {e:?}")).target();
    }
    panic!("step limit at {pc:#x}");
}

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
        if let Some(next) = stand_in(pc, &mut got, &mut mem) {
            transfer = TransferAbi::jump(next);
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
    run_guest(oracle, &mut gc, &mut gm, entry);
    let (got, nm) = run_port(oracle, c, m, case, entry, sites, body);
    assert_eq!(unrecorded(got), unrecorded(gc), "{case}: CPU");
    for p in nm.touched(&gm, c.esp, (0, 0)) {
        assert_eq!(nm.get(p), gm.get(p), "{case}: byte at {p:#x}");
    }
}

/// The object table: handles `0..8` name objects whose `+0x134` word is
/// `states[handle]`; the garbage above the handle's low 16 bits is kept.
fn objects(m: &mut Ram<'_>, states: [u32; 8]) {
    m.word(0x004e_0300, TABLE);
    m.word(TABLE + 0x44, ARRAY);
    for h in 0..8u32 {
        m.word(ARRAY + 12 * h + 8, OBJECTS + 0x400 * h);
        m.word(OBJECTS + 0x400 * h + 0x134, states[h as usize]);
    }
}

fn word_at(m: &Ram<'_>, a: u32) -> u32 {
    u32::from_le_bytes([m.get(a), m.get(a + 1), m.get(a + 2), m.get(a + 3)])
}

fn variant_bytes(m: &mut Ram<'_>, rng: &mut Rng) {
    for i in 0..0x130 / 4 {
        m.word(VARIANT + 4 * i, rng.next());
    }
}

macro_rules! entry_case {
    ($oracle:expr, $m:expr, $rng:expr, $case:expr, $module:ident, $setup:expr) => {{
        let mut c = entry_cpu($rng, t::$module::ENTRY);
        c.esp = STACK;
        let mut m = $m.clone();
        $setup(&mut c, &mut m);
        compare(
            $oracle,
            &c,
            &m,
            $case,
            t::$module::ENTRY,
            t::$module::SITES,
            &|c, g, pc| t::$module::run(c, g, pc),
        );
    }};
}

#[test]
fn object_state_thunks_match_the_guest() {
    with_oracle("object state thunks differential test", |oracle, image| {
        let m0 = fresh(image);
        for (n, states) in [[0; 8], [1; 8], [2; 8], [0, 1, 2, 3, 0, 1, 2, 3]].into_iter().enumerate() {
            for handle in 0..4u32 {
                let mut rng = Rng(0x7f4a_7c15_9e37_79b9 ^ (n as u64 * 16 + u64::from(handle) + 1));
                let h = handle | (rng.next() & 0xffff_0000);
                let case = format!("object state {} handle {h:#x}", states[handle as usize]);
                let setup = |c: &mut CpuAbi, m: &mut Ram<'_>| {
                    objects(m, states);
                    m.word(STACK + 4, 0x1357);
                    m.word(STACK + 8, 0x2468);
                    c.eax = h;
                    c.ecx = h;
                    c.edx = h;
                };
                entry_case!(oracle, m0, &mut rng, &case, object_a, setup);
                entry_case!(oracle, m0, &mut rng, &case, object_b, setup);
                entry_case!(oracle, m0, &mut rng, &case, object_c, setup);
                entry_case!(oracle, m0, &mut rng, &case, object_d, setup);
            }
        }
    });
}

#[test]
fn variant_helpers_match_the_guest() {
    with_oracle("variant helpers differential test", |oracle, image| {
        let m0 = fresh(image);
        for (n, index) in [u32::MAX, 0, 3, 27].into_iter().enumerate() {
            let mut rng = Rng(0x3779_b97f_4a7c_159e ^ (n as u64 + 1));
            let case = format!("variant index {index:#x}");
            entry_case!(oracle, m0, &mut rng, &case, variant_check, |c: &mut CpuAbi, m: &mut Ram<'_>| {
                variant_bytes(m, &mut Rng(n as u64 + 11));
                c.eax = VARIANT;
                c.edx = index;
            });
            entry_case!(oracle, m0, &mut rng, &case, variant_save, |c: &mut CpuAbi, m: &mut Ram<'_>| {
                variant_bytes(m, &mut Rng(n as u64 + 21));
                m.word(STACK + 4, index);
                c.eax = VARIANT;
            });
            entry_case!(oracle, m0, &mut rng, &case, variant_load, |c: &mut CpuAbi, m: &mut Ram<'_>| {
                variant_bytes(m, &mut Rng(n as u64 + 31));
                m.word(STACK + 4, 0x55aa);
                c.eax = VARIANT;
                c.ecx = index;
            });
        }
    });
}

#[test]
fn handle_close_and_flag_clear_match_the_guest() {
    with_oracle("handle close and flag clear differential test", |oracle, image| {
        let m0 = fresh(image);
        for n in 0..3u64 {
            let mut rng = Rng(0x9e37_79b9_7f4a_7c15 ^ (n + 1));
            entry_case!(oracle, m0, &mut rng, "handle close", handle_close, |c: &mut CpuAbi, m: &mut Ram<'_>| {
                m.word(0x0047_0024, 0x1000 + n as u32);
                c.eax = n as u32;
            });
            entry_case!(oracle, m0, &mut rng, "flag clear", flag_clear, |c: &mut CpuAbi, m: &mut Ram<'_>| {
                for i in 0..0x3800 / 4 {
                    m.word(RECORD + 4 * i, u32::MAX);
                }
                c.eax = RECORD;
            });
        }
    });
}

#[test]
fn model_postprocess_matches_the_guest() {
    use sim_collision_bridge::clusters::model_postprocess as post;
    with_oracle("model postprocess differential test", |oracle, image| {
        let m0 = fresh(image);
        const TAGS: u32 = 0x0068_0000;
        const TAG: u32 = 0x0068_1000;
        const REGIONS: u32 = 0x0068_2000;
        const PERMS: u32 = 0x0068_3000;
        const PHYSICS: u32 = 0x0068_4000;
        const HAVOK: u32 = 0x0068_5000;
        // Distinct surface counts make a wrong BSP or slot stride visible.
        let cases: &[(u32, u32, &[i32])] = &[
            (0, 0, &[]),
            (1, 0, &[]),
            (1, 1, &[]),
            (2, 2, &[]),
            (3, 2, &[]),
            (1, 1, &[0]),
            (1, 1, &[-1]),
            (1, 1, &[1]),
            (1, 1, &[2, 7]),
            (2, 2, &[1, 0, -3, 4]),
        ];
        for (n, &(regions, perms, surfaces)) in cases.iter().enumerate() {
            let mut m = m0.clone();
            m.word(0x004e_3b44, TAGS);
            m.word(TAGS + 0x10 * 5 + 8, TAG);
            m.word(TAG + 0x1c, regions);
            m.word(TAG + 0x20, REGIONS);
            for r in 0..regions {
                let region = REGIONS + 0xc * r;
                m.word(region + 4, perms);
                m.word(region + 8, PERMS + 0x100 * r);
                for p in 0..perms {
                    let perm = PERMS + 0x100 * r + 0x14 * p;
                    let offset = (r * perms + p) * 0x200;
                    let bsps = PHYSICS + offset;
                    let slots = HAVOK + offset;
                    m.word(perm + 0xc, surfaces.len() as u32);
                    m.word(perm + 8, bsps);
                    m.word(perm + 0x10, slots);
                    for (i, &count) in surfaces.iter().enumerate() {
                        let bsp = bsps + 0x44 * i as u32;
                        let shape = slots + 0x70 * i as u32;
                        m.word(bsp + 4 + 0x28, count as u32);
                        // Empty BSPs must leave the entire slot intact.
                        m.store(shape, &[0xa5; 0x70]);
                        m.word(shape + 0x68, 0x0068_6000 + offset + 4 * i as u32);
                    }
                }
            }
            let mut rng = Rng(0x1234_5678_9abc_def0 ^ (n as u64 + 1));
            let mut c = entry_cpu(&mut rng, post::ENTRY);
            c.esp = STACK;
            c.eax = 5 | (rng.next() & 0xffff_0000);
            compare(oracle, &c, &m, &format!("postprocess {regions}x{perms} surfaces {surfaces:?}"), post::ENTRY, post::SITES,
                &|c, g, pc| post::run(c, g, pc));
        }
    });
}

#[test]
fn object_filter_matches_the_guest() {
    with_oracle("object filter differential test", |oracle, image| {
        let m0 = fresh(image);
        const RECORDS: u32 = 0x0069_0000;
        const ROWS: u32 = 0x0069_1000;
        for n in 0..24u32 {
            let mut rng = Rng(0x5eed_0000_0000_0001 ^ u64::from(n));
            let mut m = m0.clone();
            objects(&mut m, [0; 8]);
            m.word(0x004e_0350, RECORDS);
            m.word(RECORDS + 0x22c, ROWS);
            for r in 0..8u32 {
                // Each row: the first word is the object's first word.
                let first = word_at(&m, OBJECTS + 0x400 * (n % 4));
                m.word(ROWS + 8 * r, if r % 2 == 0 { first } else { rng.next() });
                m.word(ROWS + 8 * r + 4, rng.next());
            }
            let key = match n % 4 {
                0 => u32::MAX,
                1 => 0x0004_0000 | (n & 3),
                2 => 0x0001_0000,
                _ => 0x0003_0001,
            };
            let mut c = entry_cpu(&mut rng, t::object_filter::ENTRY);
            c.esp = STACK;
            c.ecx = key;
            c.edx = n % 4;
            m.word(STACK + 4, rng.below(96));
            compare(oracle, &c, &m, &format!("object filter {key:#x}"), t::object_filter::ENTRY,
                t::object_filter::SITES, &|c, g, pc| t::object_filter::run(c, g, pc));
        }
    });
}
