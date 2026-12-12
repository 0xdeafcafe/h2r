//! `SLIDE_SWEEP` `0x211060` against the lifted guest. The four callees
//! (`0x211b70`, `0x211b30`, the segment test `0x1697c0` and the resolver
//! `0x11bed0`) are replaced on both sides by the same deterministic stubs,
//! so the cases cover every branch of the sweep's own code: the early exit,
//! both checks, the equal and unequal product, the rounds with and without
//! contacts, the resolver path. The CPU, flags, x87 state and every stored
//! byte (stack frame included) must match.
use super::*;
use sim_collision_bridge::clusters::slide_sweep;
use std::cell::RefCell;

const SWEEP: Entry = Entry {
    point: &points::SLIDE_SWEEP,
    eax: u32::MAX,
    dead: (0, 0),
};

const POS: u32 = 0x0065_0000;
const PARAMS: u32 = 0x0065_0100;
const WORLD_BLOCK: u32 = 0x0065_0200;
const OUT_POS: u32 = 0x0065_0300;
const VEC: u32 = 0x0065_0400;
const NORMAL: u32 = 0x0065_0500;
const WORD: u32 = 0x0065_0600;

/// A replaced callee: the guest effect it has, on an interpreter state.
pub(super) type StubFn<'s> = &'s dyn Fn(&mut Cpu, &mut Ram<'_>);

pub(super) fn word(m: &Ram<'_>, a: u32) -> u32 {
    u32::from_le_bytes([m.get(a), m.get(a + 1), m.get(a + 2), m.get(a + 3)])
}

/// `ret n` of a replaced callee.
pub(super) fn ret_to(c: &mut Cpu, m: &Ram<'_>, cleanup: u32) {
    let sp = c.gpr[4];
    c.eip = word(m, sp);
    c.gpr[4] = sp.wrapping_add(4 + cleanup);
}

/// The guest: the original from `entry`, with `stubs` standing in for its callees.
pub(super) fn guest_run(
    oracle: &mut Oracle<'_>,
    c: &mut Cpu,
    m: &mut Ram<'_>,
    entry: u32,
    stubs: &[(u32, StubFn<'_>)],
) {
    let mut pc = entry;
    for _ in 0..4_000_000 {
        c.eip = pc;
        if pc == HARNESS_EXIT {
            return;
        }
        if let Some((_, stub)) = stubs.iter().find(|s| s.0 == pc) {
            stub(c, m);
            pc = c.eip;
            continue;
        }
        oracle.prime(pc);
        pc = interp::step(c, m, &oracle.cache[&pc])
            .unwrap_or_else(|e| panic!("at {pc:#x}: {e:?}"))
            .target();
    }
    panic!("step limit at {pc:#x}");
}

/// The port from its entry and every resume site, with the same stubs.
pub(super) fn port_run<'m>(
    c: &CpuAbi,
    m: &Ram<'m>,
    case: &str,
    entry: u32,
    sites: &[u32],
    body: &dyn Fn(&mut CpuAbi, &mut Ram<'_>, u32) -> Result<TransferAbi, GuestFault>,
    stubs: &[(u32, StubFn<'_>)],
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
        if let Some((_, stub)) = stubs.iter().find(|s| s.0 == pc) {
            stub(&mut got, &mut mem);
            transfer = TransferAbi::jump(got.eip);
            continue;
        }
        if pc == entry || sites.contains(&pc) {
            let mut abi = lifted::cpu::from_interp(&got);
            transfer = body(&mut abi, &mut mem, pc)
                .unwrap_or_else(|f| panic!("{case}: port at {pc:#x}: {f:?}"));
            got = lifted::cpu::to_interp(&abi);
            continue;
        }
        panic!("{case}: port left for {pc:#x}");
    }
    panic!("{case}: step limit at {pc:#x}");
}

/// A value of `n` eighths in `[-2, 2]`.
fn small(rng: &mut Rng) -> f32 {
    rng.eighths(2)
}

/// A positive multiple of 1/8 up to 2.
fn positive(rng: &mut Rng) -> f32 {
    (1 + rng.below(16)) as f32 / 8.0
}

/// The stubs, drawing from one generator both sides seed alike.
fn stubs(rng: &RefCell<Rng>) -> [(u32, Box<dyn Fn(&mut Cpu, &mut Ram<'_>) + '_>); 4] {
    let check = move |c: &mut Cpu, m: &mut Ram<'_>| {
        let mut r = rng.borrow_mut();
        let edi = c.gpr[7];
        for k in 0..3 {
            m.float(edi + 4 * k, small(&mut r));
        }
        c.gpr[0] = r.next();
        c.gpr[1] = r.next();
        c.gpr[2] = r.next();
        ret_to(c, m, 8);
    };
    let segment = move |c: &mut Cpu, m: &mut Ram<'_>| {
        let mut r = rng.borrow_mut();
        let out = word(m, c.gpr[4] + 0x18);
        m.word(out, r.below(4));
        for k in [4, 8, 0xc, 0x10, 0x28, 0x2c, 0x30] {
            m.float(out + k, small(&mut r));
        }
        m.word(out + 0x1c, if r.chance(2) { u32::MAX } else { r.below(7) });
        m.word(out + 0x20, r.next());
        m.store(out + 0x24, &(r.next() as u16).to_le_bytes());
        c.gpr[0] = (r.next() & !0xff) | u32::from(r.below(3) != 0);
        c.gpr[1] = r.next();
        c.gpr[2] = r.next();
        ret_to(c, m, 0x18);
    };
    let resolve = move |c: &mut Cpu, m: &mut Ram<'_>| {
        let mut r = rng.borrow_mut();
        let out = c.gpr[6];
        m.word(out, if r.chance(2) { u32::MAX } else { r.below(9) });
        m.word(out + 4, r.below(9));
        c.gpr[0] = r.next();
        c.gpr[1] = r.next();
        c.gpr[2] = r.next();
        ret_to(c, m, 0);
    };
    [
        (slide_sweep::CHECK_SELF, Box::new(check)),
        (slide_sweep::CHECK_OTHER, Box::new(check)),
        (slide_sweep::SEGMENT, Box::new(segment)),
        (slide_sweep::RESOLVE, Box::new(resolve)),
    ]
}

/// The constants, the world block, the arguments and the stack garbage the
/// sweep reads, drawn from `rng`.
fn scenario(m: &mut Ram<'_>, rng: &mut Rng) {
    m.word(STACK, HARNESS_EXIT);
    // Arguments: flags, the params block, an unused word, the output
    // position, the optional velocity, normal and word outputs, two floats
    // and the step.
    m.word(STACK + 4, rng.below(16));
    m.word(STACK + 8, PARAMS);
    m.word(STACK + 0xc, rng.next());
    m.word(STACK + 0x10, OUT_POS);
    m.word(STACK + 0x14, if rng.chance(3) { 0 } else { VEC });
    m.word(STACK + 0x18, if rng.chance(3) { 0 } else { NORMAL });
    m.word(STACK + 0x1c, if rng.chance(3) { 0 } else { WORD });
    m.float(STACK + 0x20, positive(rng));
    m.float(STACK + 0x24, positive(rng));
    // The step: the floor itself (an early exit) now and then.
    let floor = 0.0f32;
    m.float(
        STACK + 0x28,
        if rng.chance(6) { floor } else { positive(rng) },
    );
    // The constants the image holds, set so every compare has a live side.
    m.float(0x45dbd8, floor);
    m.float(0x45dbc0, 1.0);
    let limit: f64 = if rng.chance(2) { 0.0 } else { 100.0 };
    m.store(0x45dbe0, &limit.to_bits().to_le_bytes());
    m.float(0x45dc0c, 0.5);
    m.float(0x45e21c, positive(rng));
    m.float(0x4f93ac, positive(rng));
    m.float(0x4f93b0, positive(rng));
    m.word(0x51e9c4, WORLD_BLOCK);
    for k in [4, 8] {
        m.float(WORLD_BLOCK + k, positive(rng));
    }
    m.float(WORLD_BLOCK, positive(rng));
    // The params block: flags, the pad, the sweep's coefficients.
    m.word(PARAMS, rng.next() & 0x3f);
    m.float(PARAMS + 4, small(rng));
    for k in [0x20, 0x24, 0x28] {
        m.float(PARAMS + k, positive(rng));
    }
    for k in [0x2c, 0x30] {
        m.float(PARAMS + k, positive(rng) / 4.0);
    }
    for at in [POS, VEC] {
        for k in 0..3 {
            m.float(at + 4 * k, small(rng));
        }
    }
    // The frame words the sweep reads before writing them (retail reads
    // them stale): the product's second operand and the vector below.
    let s = STACK - 0xa0;
    m.float(s + 0x18, if limit == 0.0 && rng.chance(4) { 0.0 } else { positive(rng) });
    for k in [0x1c, 0x20, 0x24, 0x20 + 0xc] {
        m.float(s + k, small(rng));
    }
}

#[test]
fn slide_sweep_matches_the_guest() {
    with_oracle("slide sweep differential test", |oracle, image| {
        let m0 = fresh(image);
        for n in 0..96u64 {
            let mut rng = Rng(0x5eed_0211_0600_0001 ^ (n + 1));
            let mut m = m0.clone();
            scenario(&mut m, &mut rng);
            let mut c = entry_cpu(&mut rng, SWEEP.point.base);
            c.esp = STACK;
            c.eax = POS;
            c.mxcsr = [0x1f80, 0x1fa0][rng.below(2) as usize];
            c.x87.control = [0x027f, 0x037f, 0x007f][rng.below(3) as usize];
            c.x87.tag = 0xffff;
            c.x87.status = (rng.below(8) as u16) << 11;
            let seed = rng.next();
            let case = format!("slide sweep case {n}");
            let (mut gc, mut gm) = (ir_cpu(&c), m.clone());
            let g_rng = RefCell::new(Rng(u64::from(seed) | 1));
            let g_stubs = stubs(&g_rng);
            let g_list: Vec<(u32, StubFn<'_>)> =
                g_stubs.iter().map(|(a, f)| (*a, &**f as StubFn<'_>)).collect();
            guest_run(oracle, &mut gc, &mut gm, SWEEP.point.base, &g_list);
            let p_rng = RefCell::new(Rng(u64::from(seed) | 1));
            let p_stubs = stubs(&p_rng);
            let p_list: Vec<(u32, StubFn<'_>)> =
                p_stubs.iter().map(|(a, f)| (*a, &**f as StubFn<'_>)).collect();
            let (got, nm) = port_run(
                &c,
                &m,
                &case,
                SWEEP.point.base,
                slide_sweep::SITES,
                &|abi, mem, pc| slide_sweep::run(abi, mem, pc),
                &p_list,
            );
            assert_eq!(unrecorded(got), unrecorded(gc), "{case}: CPU");
            for p in nm.touched(&gm, c.esp, SWEEP.dead) {
                assert_eq!(nm.get(p), gm.get(p), "{case}: byte at {p:#x}");
            }
        }
    });
}
