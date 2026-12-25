use super::*;
use runtime::runner::HARNESS_EXIT;

const HEAP: (u32, usize) = (0x60_0000, 0x1_0000);
/// The image words the bodies read and write, then the scratch.
const REGIONS: [(u32, usize); 3] = [(0x51_e000, 0x1000), (0x54_d000, 0x1000), HEAP];
const REQUEST: u32 = 0x60_0000;
/// Three focusable siblings, `0x100` apart.
const NODES: u32 = 0x60_0400;
const OBJECT: u32 = 0x60_1000;
const HANDLE: u32 = 0x60_4000;
const CHAIN: u32 = 0x60_4100;
const EVENT: u32 = 0x60_4200;
const LIST: u32 = 0x60_4300;
const PEAKS: u32 = 0x60_4400;
const SAMPLES: u32 = 0x60_4500;
const BUILT: u32 = 0x60_6000;
const ITEM: u32 = 0x60_7000;
const SP: u32 = 0x60_f000;
const VIRTUALS: [(u32, u32); 0] = [];
const CASES: u32 = 120;
/// In `EDI`, marks a body that uses its allocation without testing it.
const ALLOCATES: u32 = 0x7777_0000;

#[test]
fn sites_are_ordered_and_resumes_are_their_own() {
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
    for s in &SITES {
        let end = s.entry + s.len as u32;
        assert!(s.resumes.iter().all(|&pc| pc > s.entry && pc < end));
    }
    for (i, (target, _)) in CALLEES.iter().enumerate() {
        assert!(CALLEES[..i].iter().all(|(other, _)| other != target));
    }
}

fn node(k: u32) -> u32 {
    NODES + 0x100 * (k % 3)
}

/// A callee's result registers; none of them writes memory.
fn answer(target: u32, k: u32, cpu: &mut CpuAbi) -> Option<(u32, u32)> {
    cpu.eax = match target {
        0x1a_47fd if cpu.edi == ALLOCATES || k % 4 != 3 => OBJECT,
        0x1a_47fd => 0,
        0x2b_8143 | 0x2c_9054 => BUILT,
        0x1a_480d => LIST,
        0x22_edb8 if k % 7 == 0 => 0,
        0x22_edb8 => ITEM,
        0x22_eeee if k % 3 == 0 => 0,
        0x22_eeee => ITEM,
        // One sibling can take focus, so the walk ends.
        0x22_e37f => u32::from(cpu.eax == node(k / 3)),
        0x22_ed7a => (k / 5) & 1,
        0x05_3970 => (k / 4) & 1,
        0x2c_9731 => k & 1,
        0x1a_2c81 => [u32::MAX, 0, 1, 2, 3][k as usize % 5],
        _ => 0x5500_0000 | k,
    };
    cpu.ecx = 0x4444_0000 | k;
    cpu.edx = 0xdead_0000 | k;
    None
}

fn world(entry: u32, k: u32, cpu: &mut CpuAbi, put: &mut dyn FnMut(u32, u32)) {
    let n = k as usize;
    let pick = |values: &[u32]| values[n % values.len()];
    put(SP, HARNESS_EXIT);
    put(SP + 4, REQUEST);
    put(HANDLE, CHAIN);
    put(HANDLE + 4, k % 4);
    put(0x54_d5b8, 0x1234_0000 + k);
    match entry {
        0x2b_7c86 => {
            cpu.ecx = OBJECT;
            put(OBJECT + 0x20c, pick(&[0, CHAIN]));
        }
        0x2b_7cd8 => cpu.ecx = OBJECT,
        0x2b_7d00 | 0x2c_6dd8 => put(SP + 4, k),
        0x2b_7fc5 => {
            cpu.eax = OBJECT;
            put(OBJECT + 0x208, pick(&[0, 1, 2, 3, 4]));
        }
        0x2b_8045 => {
            cpu.eax = REQUEST;
            put(SP + 4, k);
            put(SP + 8, k % 3);
        }
        0x2b_80f9 => {
            cpu.ecx = OBJECT;
            put(OBJECT + 0x81c, k % 6);
            put(OBJECT + 0xa30, (k / 6) & 1);
        }
        0x2b_81a4 | 0x2c_6a3a => cpu.eax = OBJECT,
        0x2b_81b9 => {
            cpu.ecx = OBJECT;
            put(OBJECT + 0xa4c, k & 1);
        }
        0x2c_6aa5 => cpu.esi = OBJECT,
        0x2c_6b20 => {
            cpu.ecx = OBJECT;
            put(SP + 4, EVENT);
            put(EVENT, if k % 5 == 4 { 4 } else { 5 });
            put(EVENT + 8, k % 4);
        }
        0x2c_6fbc => cpu.eax = HANDLE,
        0x2c_72f0 => {
            put(SP + 4, EVENT);
            put(SP + 8, CHAIN);
            put(EVENT + 0x1c, (k & 1) << 11);
            put(CHAIN + 0x1c, ((k >> 1) & 1) << 11);
            put(EVENT + 0x34, (k >> 2) % 3);
            put(CHAIN + 0x34, 1);
            put(EVENT + 0x30, (k >> 4) % 3);
            put(CHAIN + 0x30, 1);
        }
        0x2c_7a6a => {
            cpu.ecx = OBJECT;
            put(OBJECT + 0x7eb0, pick(&[0, 2]));
        }
        0x2c_8f36 => cpu.esi = OBJECT,
        0x2c_8f56 | 0x2c_8fb4 => {
            cpu.ecx = node(k);
            for i in 0..3 {
                let at = node(i);
                let next = if i == 2 { 0 } else { node(i + 1) };
                let previous = if i == 0 { 0 } else { node(i - 1) };
                put(at + 0x18, next);
                put(at + 0x1c, previous);
                // The byte at +0x6e: whether it shows.
                put(at + 0x6c, u32::from(i == (k / 3) % 3 || k % 2 == 0) << 16);
            }
        }
        0x2c_9012 => cpu.edi = ALLOCATES,
        0x2c_93a7 => cpu.ecx = OBJECT,
        0x2c_93ca => {
            cpu.ecx = OBJECT;
            put(OBJECT + 0x610, k % 4);
        }
        0x2c_9438 => {
            cpu.esi = OBJECT;
            put(OBJECT + 0x610, k % 5);
        }
        0x2c_9501 => {
            cpu.ecx = OBJECT;
            put(SP + 4, EVENT);
            put(EVENT, if k % 7 == 6 { 4 } else { 5 });
            put(EVENT + 8, pick(&[1, 0xd, 2]));
        }
        0x2c_9609 => {
            cpu.eax = HANDLE;
            cpu.ecx = OBJECT;
        }
        0x2c_9677 => {
            cpu.ecx = OBJECT;
            cpu.eax = HANDLE;
            put(OBJECT + 0x610, pick(&[3, 1]));
        }
        0x2c_96ab => {
            cpu.esi = OBJECT;
            put(OBJECT + 0x610, k % 4);
            put(OBJECT + 0x624, if k % 3 == 0 { 0 } else { PEAKS });
            put(OBJECT + 0x628, if k % 5 == 0 { 0 } else { PEAKS + 4 });
            put(OBJECT + 0x61c, if k % 7 == 0 { 0 } else { SAMPLES });
            put(OBJECT + 0x620, pick(&[0, 1, 5, 8, 11]));
        }
        0x2c_9731 => cpu.eax = OBJECT,
        0x2c_974c => {
            cpu.edi = OBJECT;
            put(OBJECT + 0x610, k % 5);
        }
        0x2c_983f | 0x2c_98b7 | 0x2c_98e1 => {
            cpu.ecx = OBJECT;
            put(SP + 4, HANDLE);
            put(OBJECT + 0x610, k % 5);
        }
        _ => {}
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_message_screen_method_matches_retail_cpu_memory_and_calls() {
    crate::harness::compare(
        &SITES,
        &CALLEES,
        &REFERENCES,
        crate::harness::Fixture {
            virtuals: &VIRTUALS,
            regions: &REGIONS,
            sp: SP,
            cases: CASES,
            world,
            answer,
        },
    );
}
