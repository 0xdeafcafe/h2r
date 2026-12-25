use super::*;
use super::recorder::{comiss, compare_zero};
use runtime::runner::HARNESS_EXIT;

/// The float constants, the game globals, the voice clip and its counts,
/// the feedback and invite globals, the tick count and the scratch heap.
const REGIONS: [(u32, usize); 6] = [
    (0x45_d000, 0x2000),
    (0x4e_6000, 0x1000),
    (0x50_4000, 0x6000),
    (0x51_e000, 0x1000),
    (0x54_d000, 0x1000),
    (0x60_0000, 0x1_0000),
];
const SCREEN: u32 = 0x60_2000;
const OBJECT: u32 = 0x60_0100;
const TABLE: u32 = 0x60_0200;
const HANDLE: u32 = 0x60_0300;
const ROWS: u32 = 0x60_0400;
const HOLDER: u32 = 0x60_0600;
const NODE: u32 = 0x60_0640;
const PARAMS: u32 = 0x60_0680;
const RECORD: u32 = 0x60_06c0;
const TEXT: u32 = 0x60_0800;
const SP: u32 = 0x60_f000;
const CASES: u32 = 240;

const PLUS_4: u32 = 0x3f_0004;
const PLUS_1C: u32 = 0x3f_001c;
const PLUS_3C: u32 = 0x3f_003c;
const PLUS_48: u32 = 0x3f_0048;
const BOUND: u32 = 0x3f_0100;
/// Virtual slots, the bound loader the request builder leaves, and the
/// beeper loaders the display binds.
const VIRTUALS: [(u32, u32); 10] = [
    (PLUS_4, 4),
    (PLUS_1C, 4),
    (PLUS_3C, 0),
    (PLUS_48, 4),
    (BOUND, 4),
    (0x2b_7152, 4),
    (0x2b_7162, 4),
    (0x2b_7173, 4),
    (0x2b_7184, 4),
    (0x2b_7195, 4),
];

fn kind_bits(k: u32) -> u32 {
    match k % 9 {
        0 => 0,
        n => 1 << (n + 9),
    }
}

/// A callee's result registers, and the one word some of them fill.
fn answer(target: u32, k: u32, cpu: &mut CpuAbi) -> Option<(u32, u32)> {
    match target {
        0x1a_47fd => cpu.eax = if k % 5 == 4 { 0 } else { OBJECT },
        0x2b_73dd => cpu.eax = OBJECT,
        0x2b_868e => cpu.eax = if k % 7 == 6 { 0 } else { OBJECT },
        0x1a_480d => cpu.eax = HANDLE,
        0x22_edb8 => cpu.eax = if k % 11 == 10 { 0 } else { OBJECT },
        PLUS_3C => cpu.eax = OBJECT,
        0x22_eeee => cpu.eax = RECORD,
        0x16_b840 => cpu.eax = 0x1_0000 | (k % 4),
        0x16_bae0 => cpu.eax = if k % 13 == 12 { 0 } else { RECORD + 0x20 },
        0x1a_2c81 => cpu.eax = k % 4,
        0x06_c7e0 => cpu.eax = u32::from(k % 9 != 8),
        0x06_b5d0 => cpu.eax = (k / 3) % 4,
        0x08_c540 => cpu.eax = (k / 2) % 2,
        0x19_acc6 => cpu.eax = (k / 4) % 2,
        0x19_06da | 0x05_36b0 => cpu.eax = u32::from(k % 6 != 5),
        BOUND => cpu.eax = if k % 3 == 2 { 0 } else { OBJECT },
        0x23_0265 => cpu.eax = u32::from(k % 4 == 3),
        0x06_3d00 => cpu.eax = u32::from(k % 6 != 5),
        // Counts the recorder's wait loop down.
        0x05_3970 => {
            cpu.eax = u32::from(cpu.ebx != 0);
            cpu.ebx = cpu.ebx.saturating_sub(1);
        }
        0x14_887e => return Some((cpu.eax, k % 4)),
        0x08_c150 => cpu.eax = u32::from(k % 5 != 4),
        // The builder's object is returned in `ECX`; its callback is last.
        0x14_9f49 => return Some((cpu.ecx.wrapping_add(0x1c), BOUND)),
        _ => {}
    }
    None
}

fn world(entry: u32, k: u32, cpu: &mut CpuAbi, put: &mut dyn FnMut(u32, u32)) {
    // Every body ends by returning, or tail jumping, to the harness.
    put(SP, HARNESS_EXIT);
    for (offset, target) in [
        (4, PLUS_4),
        (0x1c, PLUS_1C),
        (0x3c, PLUS_3C),
        (0x48, PLUS_48),
    ] {
        put(TABLE + offset, target);
    }
    put(OBJECT, TABLE);
    put(OBJECT + 0x70, HANDLE);
    put(HANDLE + 0x44, ROWS);
    put(SCREEN, TABLE);
    put(SCREEN + 0x70, HANDLE);
    // Constants: 2^32, a byte count's share and one.
    put(0x45_dbb8, 4_294_967_296.0f32.to_bits());
    put(0x45_e11c, 0.000_05f32.to_bits());
    put(0x45_dbc0, 1.0f32.to_bits());
    put(HOLDER, NODE);
    put(PARAMS, NODE);
    put(NODE + 4, k % 4);
    put(PARAMS + 4, k % 4);
    put(PARAMS + 8, 0x1234);
    put(SP + 4, PARAMS);
    put(SP + 8, HOLDER);
    put(SP + 0xc, k % 3);
    let choose = |yes: bool, a: u32, b: u32| if yes { a } else { b };
    match entry {
        0x2b_73dd => cpu.eax = OBJECT,
        0x2b_748b => {
            cpu.ecx = SCREEN;
            put(SCREEN + 0x610, choose(k % 4 == 0, 0, 0x41));
        }
        0x2b_740a => cpu.ecx = SCREEN,
        0x2b_7b48 => cpu.esi = SCREEN,
        0x2b_7d40 => {
            cpu.ecx = SCREEN;
            put(RECORD + 0xa4c, u32::from(k % 7 == 6));
            put(HOLDER, choose(k % 5 == 4, u32::MAX, k % 5));
        }
        0x2b_7da6 => {
            cpu.eax = TEXT;
            put(SP + 4, HOLDER);
            // Empty, short and unterminated text.
            for index in 0..0x80 {
                put(TEXT + 0x210 + index * 4, 0x0041_0041);
            }
            match k % 3 {
                0 => put(TEXT + 0x210, 0),
                1 => put(TEXT + 0x214, 0),
                _ => {}
            }
        }
        0x2b_7de4 => cpu.esi = HOLDER,
        0x2b_81cb => {
            cpu.ecx = SCREEN;
            put(SCREEN + 0x81c, 1 + k % 5);
            put(SCREEN + 0xa50, 1 + (k / 5) % 3);
            put(SCREEN + 0xa4c, u32::from(k % 8 != 7));
            put(SCREEN + 0x42, choose(k % 9 == 8, 2, 0));
            put(SCREEN + 0xa2c, choose(k % 10 == 9, u32::MAX, 0x55));
            put(0x50_92e4, [0, 7, 0x499a, 0x8000_0001][(k % 4) as usize]);
        }
        0x2b_862d => cpu.eax = SCREEN,
        0x2b_86fa => {
            cpu.esi = SCREEN;
            put(SP + 4, k);
            put(SP + 8, 1 + k % 3);
            // The two halves of the found user's id.
            if k % 4 == 0 {
                put(SP - 0x10, 0);
                put(SP - 0xc, 0);
            }
        }
        0x2b_88d1 => {
            cpu.ecx = OBJECT;
            put(SP + 4, SCREEN);
            put(RECORD + 0x22, k % 12);
        }
        0x2b_8a89 => cpu.esi = PARAMS,
        0x2b_8afd => {
            cpu.ecx = SCREEN;
            put(SCREEN + 0x8bc, k % 4);
        }
        0x2c_6b65 => {
            cpu.edi = SCREEN;
            cpu.eax = choose(k % 17 == 16, 0, RECORD);
            put(RECORD + 0x1c, kind_bits(k));
            put(RECORD + 0x24, 0x77);
        }
        0x2c_6ecf => {
            cpu.ecx = SCREEN;
            put(HOLDER, choose(k % 16 == 15, u32::MAX, k % 4));
            put(ROWS + (k % 4) * 4 + 2, k % 16);
        }
        0x2c_712a => put(0x51_ecd4, k % 3),
        0x2c_7165 => {
            cpu.eax = HOLDER;
            put(0x4e_6948, PARAMS);
            put(PARAMS + 8, 1 + k % 2);
        }
        0x2c_7224 => cpu.edi = SCREEN,
        0x2c_7346 => cpu.ecx = SCREEN,
        0x2c_73ac => {
            cpu.ecx = SCREEN;
            put(SCREEN + 0x7eb0, k % 3);
            put(SCREEN + 0x2d0c, choose(k % 4 == 0, u32::MAX, 11));
            put(SCREEN + 0x2d08, choose(k % 5 == 0, u32::MAX, 12));
        }
        0x2c_7410 => {
            cpu.ecx = SCREEN;
            put(SCREEN + 0x7eb8, choose(k % 3 == 0, 0x8000_0010, k * 97));
            put(SCREEN + 0x7ecc, u32::from(k % 5 == 4));
            put(SCREEN + 0xd9c, choose(k % 3 == 1, RECORD, 0));
            put(SCREEN + 0xdb8, k % 6);
        }
        0x2c_788a => {
            cpu.esi = SCREEN;
            put(SCREEN + 0x2d00, 3);
            put(SCREEN + 0x2d04, k % 4);
            put(SCREEN + 0x2d08, choose(k % 3 == 0, u32::MAX, 21));
            put(SCREEN + 0x2d0c, choose(k % 4 == 0, u32::MAX, 22));
            put(SCREEN + 0xdb8, k / 9 % 3);
            for row in 0..3 {
                let at = SCREEN + (row + 0x37) * 0x40;
                put(at + 0x1c, kind_bits(k + row));
                put(at + 0x24, row);
            }
        }
        0x2c_9054 => cpu.ebx = SCREEN,
        0x2c_91ad => {
            cpu.eax = SCREEN;
            put(
                SCREEN + 0xba8,
                (k & 0xf).wrapping_mul(0x0020_4081) & 0x0101_0101,
            );
        }
        0x2c_9285 => {
            cpu.ecx = SCREEN;
            put(SCREEN + 0x640, choose(k % 3 == 0, 0, SCREEN));
        }
        0x2c_9482 => {
            cpu.esi = SCREEN;
            put(SCREEN + 0x610, k % 5);
            put(0x54_d5b8, 100_000);
            put(SCREEN + 0x614, [99_000, 0, 100_001][(k / 5 % 3) as usize]);
            put(SCREEN + 0x618, 100_000 - k);
        }
        0x2c_9532 => {
            cpu.eax = SCREEN;
            cpu.esi = PARAMS;
            put(SCREEN + 0x610, choose(k % 5 == 4, 1, 0));
            put(SCREEN + 0x624, choose(k % 2 == 0, TEXT, 0));
            put(SCREEN + 0x628, choose(k % 3 == 0, TEXT + 4, 0));
        }
        0x2c_95ac => {
            cpu.edi = SCREEN;
            cpu.eax = k % 4;
            cpu.ebx = k % 3;
            put(SCREEN + 0x610, choose(k % 7 == 6, 2, 1));
        }
        0x2c_961d => {
            cpu.eax = SCREEN;
            put(SP + 4, NODE);
            put(SCREEN + 0x610, choose(k % 5 == 4, 1, 2));
            put(SCREEN + 0x624, choose(k % 2 == 0, TEXT, 0));
        }
        0x2c_988f => {
            cpu.ecx = SCREEN;
            put(SP + 4, HOLDER);
            put(SCREEN + 0x610, k % 6);
        }
        _ => {}
    }
}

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

#[test]
fn a_negated_byte_is_one_only_for_zero() {
    for value in [0u8, 1, 0x80, 0xff] {
        let mut cpu = CpuAbi::default();
        assert_eq!(al_is_zero(&mut cpu, value), u8::from(value == 0));
        assert_eq!(cpu.eflags & 1, u32::from(value != 0));
        assert_eq!(cpu.eflags & 0x40 != 0, value != 0);
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_message_view_matches_retail_cpu_memory_and_calls() {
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

/// Where the float tests keep their operand and results.
const CELL: u32 = 0x1000;

fn cell(value: u32) -> Guest {
    let mut memory = Guest::new();
    memory
        .map_zeroed(CELL, 0x1000, runtime::guest::Permissions::RW)
        .unwrap();
    memory.set_u32(CELL, value).unwrap();
    memory
}

fn float_cpu() -> CpuAbi {
    let mut cpu = CpuAbi {
        eflags: 0x8d5,
        mxcsr: 0x1f80,
        ..CpuAbi::default()
    };
    cpu.x87.tag = 0xffff;
    cpu
}

#[test]
fn a_pending_x87_exception_stops_before_the_operand() {
    let mut memory = cell(0);
    let mut cpu = float_cpu();
    cpu.x87.status = 0x80;
    let before = cpu;
    // The operand is unmapped: the pending exception comes first.
    let stop = scaled(&mut cpu, &memory, 0x2c_94b9, 0x345, 0, 0x2c_94be).unwrap();
    assert_eq!(stop, Some(X87_EXCEPTION));
    assert_eq!(cpu.eip, 0x2c_94b9);
    assert_eq!(cpu.x87, before.x87);
    let stop = store_float(&mut cpu, &mut memory, 0x2c_94ca, CELL, true, 0x155).unwrap();
    assert_eq!(stop, Some(X87_EXCEPTION));
    assert_eq!(cpu.eip, 0x2c_94ca);
    assert_eq!(memory.u32(CELL).unwrap(), 0);
    assert_eq!(compare_zero(&mut cpu), Some(X87_EXCEPTION));
    assert_eq!(cpu.eip, 0x2c_94cd);
}

#[test]
fn an_unmasked_precision_exception_is_unmodelled() {
    let memory = cell(0.000_05f32.to_bits());
    let mut cpu = float_cpu();
    assert_eq!(fp::ld_int(&mut cpu.x87, 3), status::OK);
    // Single precision rounds the product, with PE unmasked.
    cpu.x87.control &= !0x320;
    let before = cpu;
    let stop = arith(&mut cpu, &memory, 0x2c_94c4, arith_op::MUL, 0x00d, CELL).unwrap();
    assert_eq!(stop, Some(X87_UNMODELLED));
    assert_eq!(cpu.eip, 0x2c_94c4);
    assert_eq!(cpu.x87, before.x87);
}

#[test]
fn an_unmasked_compare_exception_keeps_the_flags() {
    let mut cpu = float_cpu();
    cpu.mxcsr &= !0x80;
    let stop = comiss(&mut cpu, f32::NAN.to_bits(), 1.0f32.to_bits());
    assert_eq!(stop, Some(SIMD_EXCEPTION));
    assert_eq!(cpu.eip, 0x2c_94ef);
    assert_eq!(cpu.eflags, 0x8d5);
    assert_eq!(cpu.mxcsr & 1, 1);
    // Masked, the same compare is unordered.
    cpu.mxcsr = 0x1f80;
    assert_eq!(comiss(&mut cpu, f32::NAN.to_bits(), 1.0f32.to_bits()), None);
    assert_eq!(cpu.eflags & 0x8d5, 0x45);
}
