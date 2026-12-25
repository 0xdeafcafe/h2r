use super::*;
use runtime::{CpuAbi, Guest, guest::Permissions, runner::HARNESS_EXIT};

const HEAP: (u32, usize) = (0x60_0000, 0x2000);
const REGIONS: [(u32, usize); 5] = [
    (0x41_2000, 0x1000),
    (0x43_e000, 0x1000),
    (0x45_5000, 0x1000),
    (0x45_d000, 0x1000),
    HEAP,
];
const SP: u32 = 0x60_1e0c;
const OUT: u32 = 0x60_0100;
const A: u32 = 0x60_0200;
const B: u32 = 0x60_0300;
const BOOL: u32 = 0x60_0404;

type Put<'a> = &'a mut dyn FnMut(u32, u32);

#[test]
fn sites_are_ordered_and_resumes_are_their_own() {
    assert_eq!(SITES.iter().map(|s| s.len).sum::<usize>(), 1960);
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
    for s in &SITES {
        let end = s.entry + s.len as u32;
        assert!(s.resumes.iter().all(|&pc| pc > s.entry && pc < end));
    }
}

#[test]
fn inverse_position_faults_at_the_first_misaligned_column() {
    let mut guest = Guest::new();
    guest
        .map_zeroed(HEAP.0, HEAP.1 as u32, Permissions::RW)
        .unwrap();
    guest.set_u32(SP + 4, A + 4).unwrap();
    let mut cpu = CpuAbi {
        esp: SP,
        ecx: OUT,
        ..CpuAbi::default()
    };
    let site = SITES.iter().find(|s| s.entry == 0x2d_a660).unwrap();
    let outcome = (site.run)(site.entry, &mut cpu, &mut guest).unwrap();
    assert_eq!(outcome, crate::callback_abi::GENERAL_PROTECTION);
    assert_eq!((cpu.eip, cpu.eax), (0x2d_a669, A + 4));
}

fn image_constants(put: Put) {
    let image = crate::harness::image();
    for (at, words) in [
        (0x41_23ec, 1),
        (0x41_24a0, 4),
        (0x43_e50c, 4),
        (0x45_5940, 4),
        (0x45_dbbc, 2),
        (0x45_dbd8, 1),
    ] {
        let bytes = image.xbe.bytes_at(at, words * 4).unwrap();
        for (i, word) in bytes.chunks_exact(4).enumerate() {
            put(
                at + i as u32 * 4,
                u32::from_le_bytes(word.try_into().unwrap()),
            );
        }
    }
}

fn floats(put: Put, at: u32, lanes: &[f32]) {
    for (i, value) in lanes.iter().enumerate() {
        put(at + i as u32 * 4, value.to_bits());
    }
}

fn matrices(k: u32, put: Put) {
    for (index, base) in [OUT, A, B].into_iter().enumerate() {
        for column in 0..4 {
            let at = base + column * 16;
            let x = k as f32 * 0.125 + index as f32;
            let y = column as f32;
            floats(put, at, &[x - y, 0.5 * (x + y), 1.0 - x * y, y - x * 0.5]);
        }
    }
}

fn matrix_comparison(k: u32, put: Put) -> f32 {
    for column in 0..3 {
        let values = [1.0 + column as f32, -2.0, 3.0, 4.0];
        let mut other = values;
        other[3] = 100.0;
        match k % 7 {
            1..=3 if column == k % 7 - 1 => other[0] += 1.0,
            4 => other[0] += 0.5,
            5 => other[1] += 0.25,
            6 => other[2] = f32::NAN,
            _ => {}
        }
        floats(put, A + column * 16, &values);
        floats(put, B + column * 16, &other);
    }
    0.5
}

fn world(entry: u32, k: u32, cpu: &mut CpuAbi, put: Put) {
    image_constants(put);
    matrices(k, put);
    put(SP, HARNESS_EXIT);
    cpu.ecx = [OUT, OUT, A, B][k as usize % 4];
    // All rounding modes, with exceptions masked.
    cpu.mxcsr = 0x1f80 | (k % 4) << 13;
    cpu.x87.control = 0x37f | ((k / 4 % 4) as u16) << 10;
    let (a, b, c) = match entry {
        0x2d_a2d0 => {
            // Trace positive, trace zero, each largest diagonal and ties.
            let diagonal: [f32; 3] = [
                [1.0, 1.0, 1.0],
                [0.0, 0.0, 0.0],
                [1.0, -1.0, -1.0],
                [-1.0, 1.0, -1.0],
                [-1.0, -1.0, 1.0],
                [0.0, 0.0, -1.0],
            ][k as usize % 6];
            for (i, value) in diagonal.into_iter().enumerate() {
                put(A + 20 * i as u32, value.to_bits());
            }
            (A, B, 0)
        }
        0x2d_a7f0 => {
            cpu.ecx = A;
            let tolerance = matrix_comparison(k, put);
            (BOOL, B, tolerance.to_bits())
        }
        0x37_2500 => {
            let x = k as f32 * 0.0625;
            floats(put, A, &[x, -0.5, 0.25 - x, 0.5]);
            (A, B, 0)
        }
        0x37_25e0 => {
            let (y, x): (f32, f32) = [
                (3.0, 1.0),
                (1.0, 3.0),
                (-3.0, 1.0),
                (-1.0, 3.0),
                (3.0, -1.0),
                (1.0, -3.0),
                (-3.0, -1.0),
                (-1.0, -3.0),
                (1.0, 1.0),
                (0.0, 0.0),
                (-0.0, -1.0),
                (1.0, -0.0),
                (f32::MIN_POSITIVE, 1.0),
                (1.0, f32::INFINITY),
                (f32::NAN, 1.0),
                (1.0, f32::NAN),
            ][k as usize % 16];
            (y.to_bits(), x.to_bits(), 0)
        }
        _ => (A, B, 0),
    };
    put(SP + 4, a);
    put(SP + 8, b);
    put(SP + 12, c);
}

fn answer(target: u32, k: u32, cpu: &mut CpuAbi) -> Option<(u32, u32)> {
    // Each callee has its own retail run. At the call boundary, put a
    // distinctive finite result in its destination and clobber volatile
    // registers, so the caller has to use its actual continuation.
    assert!(CALLEES.iter().any(|&(address, _)| address == target));
    let out = cpu.ecx;
    cpu.eax = 0x1234_5678 ^ k;
    cpu.ecx = 0x4356_7812 ^ k;
    cpu.edx = 0x5678_1234 ^ k;
    Some((out, (k as f32 * 0.25).to_bits()))
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_havok_math_entry_matches_retail_cpu_memory_and_calls() {
    crate::harness::compare(
        &SITES,
        &CALLEES,
        &REFERENCES,
        crate::harness::Fixture {
            virtuals: &[],
            regions: &REGIONS,
            sp: SP,
            cases: 32,
            world,
            answer,
        },
    );
}
