//! `BSP_SWITCH` `0x11c1b0` against the lifted guest: the entry and every
//! resume site, with the listener callbacks and the four direct callouts
//! running as guest code between the port's segments.
use super::*;

const SWITCH: Entry = Entry {
    point: &points::BSP_SWITCH,
    eax: u32::MAX,
    dead: (0, 0),
};

const GLOBALS: u32 = 0x0065_0000;
const RECORDS_HDR: u32 = 0x0065_1000;
const RECORDS: u32 = 0x0065_2000;
const TAGS: u32 = 0x0065_4000;
const TAG_BYTES: u32 = 0x0066_0000;
/// A small, plain function the listener table can point at.
const LISTENER: u32 = 0x0011_c010;
/// A second listener, so the loop makes two calls.
const LISTENER_TWO: u32 = 0x0011_be50;

/// Run the port from its entry and invoke it again at every resume site,
/// the callees between running as guest code.
fn run_switch<'r>(
    oracle: &mut Oracle<'_>,
    c: &CpuAbi,
    m: &Ram<'r>,
    case: &str,
) -> (Cpu, Ram<'r>) {
    let mut abi = *c;
    let mut mem = m.clone();
    let mut pc = points::BSP_SWITCH.base;
    let mut transfer = sim_collision_bridge::clusters::bsp_switch::run(&mut abi, &mut mem, pc)
        .unwrap_or_else(|f| panic!("{case}: port at {pc:#x}: {f:?}"));
    let mut got = ir_cpu(&abi);
    for _ in 0..4_000_000 {
        pc = transfer.target_pc;
        got.eip = pc;
        if pc == HARNESS_EXIT {
            return (got, mem);
        }
        if pc == points::BSP_SWITCH.base
            || sim_collision_bridge::clusters::bsp_switch::SITES.contains(&pc)
        {
            let mut abi = lifted::cpu::from_interp(&got);
            transfer = sim_collision_bridge::clusters::bsp_switch::run(&mut abi, &mut mem, pc)
                .unwrap_or_else(|f| panic!("{case}: port at {pc:#x}: {f:?}"));
            got = lifted::cpu::to_interp(&abi);
            continue;
        }
        oracle.prime(pc);
        pc = interp::step(&mut got, &mut mem, &oracle.cache[&pc])
            .unwrap_or_else(|e| panic!("{case} at {pc:#x}: {e:?}"))
            .target();
    }
    panic!("{case}: step limit at {pc:#x}");
}

/// The globals a scenario needs: the loaded BSP word, the active one, the
/// structure record block, the tag data table and the listener table.
fn scenario(m: &mut Ram<'_>, rng: &mut Rng, bp: u32, loaded: u16, active: u16) {
    m.word(STACK, HARNESS_EXIT);
    m.word(STACK + 4, bp);
    m.word(STACK + 8, rng.below(4) & 1);
    m.word(0x4e6948, GLOBALS);
    m.store(GLOBALS + 2, &loaded.to_le_bytes());
    m.store(0x4686c4, &active.to_le_bytes());
    m.word(0x4e0350, RECORDS_HDR);
    m.word(RECORDS_HDR + 0x210, 4);
    m.word(RECORDS_HDR + 0x214, RECORDS);
    m.word(0x4e3b44, TAGS);
    // The listener table: two live callbacks and a null gap.
    for i in 0..0x990 / 0x24 {
        m.word(0x440df0 + 0x24 * i, [0, LISTENER, 0, LISTENER_TWO][i as usize % 4]);
    }
    for i in 0..4u32 {
        let record = RECORDS + 0x44 * i;
        m.word(record, 0);
        m.word(record + 4, 0x200);
        m.word(record + 8, TAG_BYTES + 0x40 * i);
        m.word(record + 0x14, i << 4 | i);
        m.word(record + 0x1c, if i % 2 == 0 { u32::MAX } else { i });
        let tag = TAG_BYTES + 0x40 * i;
        m.word(tag + 4, 0x1234 + i);
        m.word(tag + 0x18, 0x4d00 + 0x100 * i);
        // 'sbsp' in every other record, so loads fail half the time.
        m.word(tag + 0xc, if i % 2 == 0 { 0x7362_7370 } else { 0 });
    }
    for i in 0..0x20u32 {
        m.word(TAGS + 0x10 * i, 0);
        m.word(TAGS + 0x10 * i + 8, TAG_BYTES + 0x40 * (i % 4));
    }
}

fn compare_switch(oracle: &mut Oracle<'_>, c: &CpuAbi, m: &Ram<'_>, case: &str) {
    let (mut gc, mut gm) = (ir_cpu(c), m.clone());
    oracle.run(&mut gc, &mut gm, SWITCH.point.base);
    let (got, nm) = run_switch(oracle, c, m, case);
    assert_eq!(unrecorded(got), unrecorded(gc), "{case}: CPU");
    let dead = (0, 0);
    for p in nm.touched(&gm, c.esp, dead) {
        assert_eq!(nm.get(p), gm.get(p), "{case}: byte at {p:#x}");
    }
}

#[test]
fn bsp_switch_matches_the_guest() {
    with_oracle("bsp switch differential test", |oracle, image| {
        let mut m0 = fresh(image);
        let cases: [(u32, u16, u16); 9] = [
            (2, 2, 2),          // already active and loaded: AL 1, no calls
            (0xffff, 0xffff, 0xffff), // nothing to switch to
            (0xffff, 0xffff, 1),      // deactivate only
            (1, 0, 0),          // a plain switch
            (3, 1, 2),          // load fails ('sbsp' mismatch)
            (0, 2, 0xffff),     // load succeeds, tag slots fill
            (0xffff, 2, 0),     // deactivate and unload without a new BSP
            (0x8001, 2, 2),     // a negative index declines
            (9, 2, 2),          // an index past the record count declines
        ];
        for (n, (bp, loaded, active)) in cases.into_iter().enumerate() {
            let mut rng = Rng(0x9e37_79b9_7f4a_7c15 ^ (n as u64 + 1));
            let mut m = m0.clone();
            scenario(&mut m, &mut rng, bp, loaded, active);
            let mut c = entry_cpu(&mut rng, points::BSP_SWITCH.base);
            c.esp = STACK;
            compare_switch(oracle, &c, &m, &format!("bsp {bp:#x} loaded {loaded} active {active}"));
        }
    });
}
