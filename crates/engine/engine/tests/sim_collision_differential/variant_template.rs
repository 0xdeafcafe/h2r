//! `VARIANT_TEMPLATE` `0x212380` against the lifted guest. The seven guest
//! callees (the type lookup `0x215c00`, the localisation lookup `0x1a0180`,
//! the CRT copy `0x3207ed`, the seal `0x19d650`, the save `0x212ec0` and
//! the discard `0x215e60`) are replaced on both sides by the same
//! deterministic stubs, so the cases cover the dispatch (all seven types),
//! the tag walk's every exit, the failed lookup, and the failed save with
//! its discard. The CPU, flags and every stored byte (the `0x464`-byte
//! frame included) must match.
use super::slide_sweep::{StubFn, guest_run, port_run, ret_to, word};
use super::*;
use sim_collision_bridge::clusters::variant_template as vt;
use std::cell::RefCell;

const ENTRY: Entry = Entry {
    point: &points::VARIANT_TEMPLATE,
    eax: u32::MAX,
    dead: (0, 0),
};

const SCENARIO: u32 = 0x0065_0000;
const TAGS: u32 = 0x0065_1000;
const TAG_RECORD: u32 = 0x0065_2000;
const TAG_SUB: u32 = 0x0065_3000;
const NAME: u32 = 0x0065_4000;

fn stubs(rng: &RefCell<Rng>, lookup_fails: bool, save_fails: bool) -> Vec<(u32, Box<dyn Fn(&mut Cpu, &mut Ram<'_>) + '_>)> {
    let mut list: Vec<(u32, Box<dyn Fn(&mut Cpu, &mut Ram<'_>) + '_>)> = Vec::new();
    list.push((
        vt::LOOKUP,
        Box::new(move |c, m| {
            let mut r = rng.borrow_mut();
            c.gpr[0] = if lookup_fails { u32::MAX } else { 1 + r.below(7) };
            c.gpr[1] = r.next();
            c.gpr[2] = r.next();
            ret_to(c, m, 8);
        }),
    ));
    list.push((
        vt::LOCALISE,
        Box::new(move |c, m| {
            let mut r = rng.borrow_mut();
            let out = word(m, c.gpr[4] + 4);
            for k in 0..6u32 {
                m.store(out + 2 * k, &(0x41 + r.below(26) as u16).to_le_bytes());
            }
            m.store(out + 12, &0u16.to_le_bytes());
            c.gpr[0] = r.next();
            c.gpr[1] = r.next();
            c.gpr[2] = r.next();
            ret_to(c, m, 4);
        }),
    ));
    list.push((
        vt::COPY,
        Box::new(move |c, m| {
            let sp = c.gpr[4];
            let (dst, src, n) = (word(m, sp + 4), word(m, sp + 8), word(m, sp + 12));
            for k in 0..n {
                let ch = [m.get(src + 2 * k), m.get(src + 2 * k + 1)];
                m.store(dst + 2 * k, &ch);
            }
            c.gpr[0] = dst;
            c.gpr[1] = rng.borrow_mut().next();
            c.gpr[2] = rng.borrow_mut().next();
            ret_to(c, m, 0);
        }),
    ));
    list.push((
        vt::SEAL,
        Box::new(move |c, m| {
            let mut r = rng.borrow_mut();
            m.word(c.gpr[3] + 4, r.next());
            c.gpr[0] = r.next();
            c.gpr[1] = r.next();
            c.gpr[2] = r.next();
            ret_to(c, m, 0);
        }),
    ));
    list.push((
        vt::SAVE,
        Box::new(move |c, m| {
            let mut r = rng.borrow_mut();
            c.gpr[0] = u32::from(!save_fails) | (r.next() & !0xff);
            c.gpr[1] = r.next();
            c.gpr[2] = r.next();
            ret_to(c, m, 4);
        }),
    ));
    list.push((
        vt::DISCARD,
        Box::new(move |c, m| {
            let mut r = rng.borrow_mut();
            c.gpr[0] = r.next();
            c.gpr[1] = r.next();
            c.gpr[2] = r.next();
            ret_to(c, m, 4);
        }),
    ));
    list
}

/// The scenario global and the tag chain the localisation walk follows.
fn scenario(m: &mut Ram<'_>, rng: &mut Rng, chain: u32) {
    m.word(STACK, HARNESS_EXIT);
    m.word(STACK + 4, rng.next());
    m.word(STACK + 8, NAME);
    for k in 0..8u32 {
        m.store(NAME + 2 * k, &(0x61 + k as u16).to_le_bytes());
    }
    m.word(0x4e3b44, TAGS);
    for i in 0..16u32 {
        m.word(TAGS + 16 * i + 8, TAG_RECORD);
    }
    m.word(TAG_RECORD + 4, TAG_SUB);
    // chain 0: no scenario; 1: the scenario names no tag; 2: the tag's word
    // is -1; 3: a live chain (the localisation lookup runs).
    m.word(0x4e034c, if chain == 0 { 0 } else { SCENARIO });
    m.word(SCENARIO + 0x16c, if chain == 1 { u32::MAX } else { rng.below(16) });
    m.word(TAG_SUB + 0x1c, if chain == 2 { u32::MAX } else { rng.below(100) });
    for k in 0..0x130 / 4 {
        m.word(0x65_5000 + 4 * k, rng.next());
    }
}

#[test]
fn variant_template_matches_the_guest() {
    with_oracle("variant template differential test", |oracle, image| {
        let m0 = fresh(image);
        let mut n = 0u64;
        for kind in [1u32, 2, 5, 6, 9, 10, 11] {
            for chain in 0..4u32 {
                for (lookup_fails, save_fails) in [(false, false), (false, true), (true, false)] {
                    n += 1;
                    let mut rng = Rng(0x5eed_0212_3800_0001 ^ n);
                    let mut m = m0.clone();
                    scenario(&mut m, &mut rng, chain);
                    let mut c = entry_cpu(&mut rng, ENTRY.point.base);
                    c.esp = STACK - 4 * u32::from(rng.chance(2));
                    c.ecx = kind;
                    // The frame the template reads before it writes.
                    for k in 0..0x120u32 {
                        m.word(c.esp - 0x500 + 4 * k, rng.next());
                    }
                    m.word(c.esp, HARNESS_EXIT);
                    m.word(c.esp + 4, rng.next());
                    m.word(c.esp + 8, NAME);
                    let seed = rng.next();
                    let case = format!(
                        "variant template type {kind} chain {chain} lookup_fails {lookup_fails} save_fails {save_fails}"
                    );
                    let (mut gc, mut gm) = (ir_cpu(&c), m.clone());
                    let g_rng = RefCell::new(Rng(u64::from(seed) | 1));
                    let g_stubs = stubs(&g_rng, lookup_fails, save_fails);
                    let g_list: Vec<(u32, StubFn<'_>)> =
                        g_stubs.iter().map(|(a, f)| (*a, &**f as StubFn<'_>)).collect();
                    guest_run(oracle, &mut gc, &mut gm, ENTRY.point.base, &g_list);
                    let p_rng = RefCell::new(Rng(u64::from(seed) | 1));
                    let p_stubs = stubs(&p_rng, lookup_fails, save_fails);
                    let p_list: Vec<(u32, StubFn<'_>)> =
                        p_stubs.iter().map(|(a, f)| (*a, &**f as StubFn<'_>)).collect();
                    let (got, nm) = port_run(
                        &c,
                        &m,
                        &case,
                        ENTRY.point.base,
                        vt::SITES,
                        &|abi, mem, pc| vt::run(abi, mem, pc),
                        &p_list,
                    );
                    assert_eq!(unrecorded(got), unrecorded(gc), "{case}: CPU");
                    for p in nm.touched(&gm, c.esp, ENTRY.dead) {
                        assert_eq!(nm.get(p), gm.get(p), "{case}: byte at {p:#x}");
                    }
                }
            }
        }
    });
}
