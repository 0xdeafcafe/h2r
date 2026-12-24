//! Seeded worlds for each port: the globals it reads and the structures they
//! reach. Callees are stubbed, so a world only has to satisfy the body.

use super::super::{device, submit};
use crate::sim_sound::callback_abi::harness::{Case, Dice, PAGE, STACK, Subject, handle};

/// A structure slid to `WALL - k` faults from its offset `k` on.
pub(super) const WALL: u32 = 0x60_8000;

const SCRATCH: u32 = 0x60_0000;
const PERMUTATIONS: u32 = 0x60_0300;
const CHANNEL_SLOTS: u32 = 0x60_0700;
const TAGS: u32 = 0x60_0f00;
/// Tag `i`'s data is at `DATA + 0x80 * i`.
const DATA: u32 = 0x60_1000;
const LOOPS: u32 = 0x60_1800;
const ROWS: u32 = 0x60_1900;
/// What the arguments point at.
const ARGS: u32 = 0x60_2000;
const OBJECT: u32 = 0x60_2100;
const DIALOGUE: u32 = 0x60_2800;
const EFFECTS: u32 = 0x60_2b00;
const EFFECT_ROWS: u32 = 0x60_2c00;
const OUT: u32 = 0x60_3000;
/// The voices and the device share `0x51ebe4`.
const DEVICE: u32 = 0x60_4000;

/// The callees reached through guest pointers, and the bytes each pops.
const OWNER: u32 = 0x0f_0010;
const RELEASE: u32 = 0x0f_0020;
const SELECT: u32 = 0x0f_0030;
const APPLY: u32 = 0x0f_0040;
const PACKET: u32 = 0x0f_0050;
pub(super) const INDIRECT: [u32; 5] = [OWNER, RELEASE, SELECT, APPLY, PACKET];

/// The pages the globals are in, and the device's.
pub(super) const GLOBAL_PAGES: [u32; 9] = [
    0x45_d000,
    0x46_8000,
    0x4e_3000,
    0x4e_d000,
    0x51_0000,
    0x51_e000,
    DEVICE,
    DEVICE + PAGE,
    DEVICE + 2 * PAGE,
];

/// The image's constants, the zeroed globals, then the invented world.
pub(super) fn pages() -> Vec<u32> {
    let mut pages = GLOBAL_PAGES.to_vec();
    pages.extend((SCRATCH..DEVICE).step_by(PAGE as usize));
    pages.extend([WALL - PAGE, WALL, STACK - PAGE, STACK]);
    pages
}

/// The bytes each callee pops above its return address.
pub(super) fn cleanup(target: u32) -> u32 {
    match target {
        0x2a_e660 | 0x18_9fe0 | 0x18_bb80 => 4,
        0x13_b390 | 0x37_b73f | 0x37_b797 | 0x37_b66f | APPLY => 8,
        0x37_b637 | 0x18_d4f0 | 0x37_ba6f | SELECT | PACKET => 0xc,
        OWNER => 0x10,
        0x37_b60d => 0x18,
        0x37_b7b3 => 0x20,
        0x16_ba40 | 0x2a_e820 | 0x18_d5b0 | 0x32_2b0c | 0x21_e410 | 0x16_bc00 | 0x18_d360 | 0x18_d290 | 0x12_2c70
        | 0x22_0fd0 | 0x22_5ab0 | RELEASE => 0,
        other => panic!("no convention for {other:#x}"),
    }
}

/// The structures every port shares.
fn shared(pokes: &mut Vec<(u32, u32)>) {
    pokes.extend([
        (0x51_ebd4, PERMUTATIONS),
        (0x51_ebe4, DEVICE),
        (0x4e_3b44, TAGS),
        (0x4e_d28c, LOOPS),
        (0x4e_d288, DIALOGUE),
        (0x51_0c90, EFFECTS),
        (PERMUTATIONS + 0x4c, CHANNEL_SLOTS),
    ]);
    for i in 0..8 {
        pokes.push((TAGS + 16 * i + 8, DATA + 0x80 * i));
    }
}

pub(super) fn case(entry: u32, dice: &mut Dice) -> Case {
    let mut case = Case {
        df: dice.roll() & 7 == 0,
        mxcsr: 0x1f80,
        eax: dice.roll(),
        ecx: dice.roll(),
        edx: dice.roll(),
        ebx: dice.roll(),
        esi: dice.roll(),
        edi: dice.roll(),
        ..Case::default()
    };
    let mut pokes = Vec::new();
    shared(&mut pokes);
    let index = dice.pick([0, 1, 2]);
    let mut returns: Vec<u32> = (0..64)
        .map(|_| match dice.roll() % 3 {
            0 => 0,
            1 => handle(dice.pick([0, 1, 2])),
            _ => dice.pick([1, 2, 0x0100, u32::MAX]),
        })
        .collect();
    match entry {
        submit::IMPULSE => {
            case.edi = ARGS;
            pokes.push((ARGS, OWNER));
            case.args = (0..6).map(|_| dice.roll()).collect();
        }
        submit::UNSPATIALIZED => {
            case.esi = ARGS;
            pokes.extend([
                (ARGS, dice.roll()),
                (ARGS + 4, dice.roll()),
                (ARGS + 8, dice.float(0.5)),
            ]);
        }
        submit::RESTORE => {
            case.args = vec![dice.roll()];
            pokes.extend([
                (LOOPS + 0x24, 0x18),
                (LOOPS + 0x38, dice.pick([0, 3, 3, 3])),
                (LOOPS + 0x44, ROWS),
                (LOOPS + 0x48, LOOPS + 0x80),
                (LOOPS + 0x80, dice.roll() & 7),
                (DIALOGUE + 0x240, dice.pick([0, 0x100])),
            ]);
            for i in 0..3 {
                let row = ROWS + 0x18 * i;
                pokes.extend([
                    (row, (0x1111 + i) | dice.pick([1, 2, 3, 3]) << 24),
                    (row + 4, dice.roll()),
                    (row + 0xc, handle(i)),
                ]);
            }
            for i in 0..3 {
                pokes.push((DATA + 0x80 * i, dice.roll()));
                pokes.push((DATA + 0x80 * i + 0xc, dice.pick([0xff, 0, 1])));
            }
            for value in &mut returns {
                *value = dice.pick([u32::MAX, u32::MAX, handle(0), handle(1), handle(2), 0, 1]);
            }
            // `0x16bc00` comes first and names a row.
            returns[0] = dice.pick([u32::MAX, 0, 1, 2]);
        }
        device::MIXBIN_CONFIG => {
            case.esi = ARGS;
            pokes.extend([
                (ARGS, ARGS + 0x40),
                (ARGS + 0x40, SELECT),
                (ARGS + 0x48, APPLY),
                (ARGS + 0x80, ARGS + 0xc0),
                (ARGS + 0xc4, RELEASE),
                (DEVICE, dice.roll()),
                (DEVICE + 0x2ab4, dice.pick([0, ARGS + 0x80])),
            ]);
        }
        device::HEADROOM => {
            case.edx = dice.pick([u32::MAX, 0, 5, 0x1f, 0x20, 0x8000_0000]);
            case.eax = dice.pick([u32::MAX, 0, 3, 7, 8, 0x7fff_ffff]);
            pokes.push((DEVICE + 0x2ab0, dice.roll()));
        }
        device::WAVEFORMAT => {
            case.eax = dice.pick([0, 1, 2, 3]);
            (case.esi, case.edi) = (OUT, OUT + 0x20);
            returns[0] = dice.pick([1, 2, 6]);
        }
        device::SOURCE => {
            case.ebx = dice.pick([1, 2, 3]);
            case.args = vec![index];
        }
        device::CALLBACK => {
            let voice = DEVICE + 0xc + 0x34 * index;
            case.args = vec![
                dice.pick([u32::MAX, index, index, 2, 5]),
                dice.pick([0, ARGS, ARGS]),
                dice.pick([0, 0, 5]),
            ];
            pokes.extend([
                (DEVICE + 4, 2),
                (voice, dice.pick([0, 1, 4, 8]) << 24),
                (voice + 0x30, OBJECT),
                (OBJECT, OBJECT + 0x40),
                (OBJECT + 0x58, PACKET),
            ]);
        }
        device::EFFECT_DATA => {
            case.args = vec![dice.pick([0, ARGS, ARGS, ARGS])];
            pokes.extend([
                (EFFECTS, EFFECT_ROWS),
                (EFFECTS + 0x20, dice.roll()),
                (DEVICE + 0x2ab0, dice.roll()),
            ]);
            for i in 0..4 {
                pokes.extend([
                    (EFFECT_ROWS + 0x20 * i + 0x10, OUT),
                    (EFFECT_ROWS + 0x20 * i + 0x14, dice.pick([0, 4, 4])),
                ]);
            }
            let data = dice.roll();
            pokes.extend([(OUT, data), (OUT + 4, 0), (OUT + 8, 0)]);
            let mut at = ARGS;
            for _ in 0..dice.pick([0, 1, 3]) {
                let size = dice.pick([4, 8]);
                pokes.extend([
                    (at + 4, dice.pick([0, 1, 5, 0xa, 0x8000_0000])),
                    (at + 8, dice.pick([0, 1, 2])),
                    (at + 0xc, dice.pick([0, 0, 4]) | size << 16),
                    (at + 0x10, dice.pick([data, data, data ^ 0x100])),
                    (at + 0x14, 0),
                ]);
                at += 4 * ((size + 0xf) >> 2);
            }
            case.eax = if at == ARGS { dice.pick([0, 4]) } else { at - ARGS + 4 };
        }
        device::LOW_FREQUENCY => {
            let (desc, curve, map) = (ARGS, ARGS + 0x40, ARGS + 0x80);
            case.args = vec![desc];
            let buffer = dice.pick([0xffff, 0, 1, 2]);
            pokes.extend([
                (desc, buffer | dice.pick([0xffff, 0, 0, 0x1f, 0x20]) << 16),
                (desc + 8, curve),
                (desc + 0xc, dice.pick([7, 8])),
                (curve, dice.pick([0, 1, u32::MAX])),
                (curve + 4, dice.pick([0, map, map])),
                (map, dice.pick([0, 0x10, 0x20]) << 8),
                (map + 4, dice.float(0.5)),
                (map + 8, dice.float(0.5)),
            ]);
            for i in 0..2 {
                pokes.push((DEVICE + 0x2a90 + 4 * i, dice.roll()));
                pokes.push((DEVICE + 0x2a98 + 4 * i, 7));
            }
            // What `Lock` hands back: the length and the buffer.
            case.writes.push((0x37_b7b3, 0x10, dice.pick([0, 1, 3])));
            case.writes.push((0x37_b7b3, 0xc, OUT));
            for value in &mut returns {
                *value = dice.float(0.5);
            }
        }
        other => panic!("no world for {other:#x}"),
    }
    case.pokes = pokes;
    case.returns = returns;
    case
}

/// A low-frequency refill of one byte whose curve returns `value`.
pub(super) fn sampled_curve(value: u32) -> Case {
    let mut case = case(device::LOW_FREQUENCY, &mut Dice(1));
    case.pokes.extend([
        (ARGS, 0),
        (ARGS + 0xc, 8),
        (ARGS + 0x40, 1),
        (ARGS + 0x44, ARGS + 0x80),
        (ARGS + 0x80, 0),
        (ARGS + 0x84, 0),
        (ARGS + 0x88, 0x3f80_0000),
    ]);
    case.writes[0].2 = 1;
    case.returns.fill(value);
    case
}

pub(super) fn subjects() -> Vec<Subject> {
    [
        (PERMUTATIONS, 0x50, 4),
        (CHANNEL_SLOTS, 0x38, 2),
        (TAGS, 0x80, 4),
        (DATA, 0x400, 4),
        (LOOPS, 0x84, 4),
        (ROWS, 0x48, 1),
        (ARGS, 0x100, 2),
        (OBJECT, 0x60, 4),
        (DIALOGUE, 0x244, 4),
        (EFFECTS, 0x24, 1),
        (EFFECT_ROWS, 0x80, 4),
        (OUT, 0x4c, 1),
    ]
    .map(|(base, len, step)| Subject {
        base,
        len,
        step,
        pokes: Vec::new(),
    })
    .into()
}

#[test]
fn every_port_has_a_world() {
    for port in super::super::PORTS {
        case(port.entry, &mut Dice(1));
    }
}
