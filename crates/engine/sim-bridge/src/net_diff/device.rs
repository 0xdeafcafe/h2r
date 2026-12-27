//! The device (`0xa41b0`, `0xa4320`) and the breakable surface group
//! (`0x9cef0`, `0x9cfa0`) against the lifted bodies.

use super::*;
use sim_net::device::{self, Breakable, Device};

const DEVICE_VTABLE: u32 = 0x452848;

fn random_device(rng: &mut Rng) -> Device {
    let fraction = |rng: &mut Rng| match rng.next() % 5 {
        0 => 0.0,
        1 => 1.0,
        _ => (rng.next() % 16384) as f32 / 16383.0,
    };
    Device { object: random_object(rng), f90: fraction(rng), f94: fraction(rng) }
}

fn write_device(ram: &mut FlatMemory, d: &Device) {
    write_object(ram, &d.object);
    put(ram, OBJ + 0x70, &[0; 0x90]);
    put_u32(ram, OBJ + 0x90, d.f90.to_bits());
    put_u32(ram, OBJ + 0x94, d.f94.to_bits());
}

fn read_device(ram: &mut FlatMemory) -> Device {
    Device {
        object: read_object(ram),
        f90: f32::from_bits(word(ram, OBJ + 0x90)),
        f94: f32::from_bits(word(ram, OBJ + 0x94)),
    }
}

#[test]
fn the_device_encode_matches_the_lifted_one() {
    let Some(image) = Image::get() else { return };
    let mut rng = Rng(0x5c19_e7a3_08d4_b62f);
    let (mut dropped, mut refused, mut full) = (0, 0, 0);
    for case in 0..612 {
        let d = random_device(&mut rng);
        let requested = rng.next() & 0xfff;
        // Exercise both sides of the twelve presence bits plus reserve.
        let (size, extra) = if case < 600 {
            (random_size(&mut rng), (rng.next() % 12) as i32)
        } else {
            (2, case - 600)
        };
        let mut ram = image.ram.clone();
        put_kind_world(&mut ram, DEVICE_VTABLE);
        stream_in(&mut ram, &vec![0; size], 1);
        write_device(&mut ram, &d);
        put_u32(&mut ram, MASK_AT, 0);
        let mut range = |_: &mut Cpu, _: &mut FlatMemory| panic!("case {case}: retail logged a range error");
        let cpu = run(
            0xa41b0,
            [0, THIS, 0, 0, 0, 0, 0, 0],
            &[0, requested, MASK_AT, 0, OBJ, 0, STREAM_AT, extra as u32],
            &mut ram,
            &mut [(RANGE_LOG, &mut range)],
        );
        let mut w = Stream::writer(size);
        let want = device::encode_device(&d, requested, extra, false, &space(), &mut w).unwrap();
        assert_eq!(cpu.gpr[0] as u8 != 0, want.is_some(), "case {case}: result");
        match want {
            None => refused += 1,
            Some(done) => {
                assert_eq!(word(&mut ram, MASK_AT), done.written, "case {case}: written");
                dropped += u32::from(done.dropped != 0);
                full += u32::from(done.written & 0xc00 == 0xc00);
            }
        }
        assert_eq!(word(&mut ram, STREAM_AT + 0x10) as i32, w.pos, "case {case}: position");
        assert_eq!(bytes_of(&mut ram, BUF, size), w.bytes(), "case {case}: bytes");
    }
    assert!(dropped > 20 && refused > 5 && full > 20, "{dropped}, {refused}, {full}");
}

#[test]
fn the_device_decode_matches_the_lifted_one() {
    let Some(image) = Image::get() else { return };
    let mut rng = Rng(0x2f84_a1d6_93c7_5e0b);
    let (mut good, mut bad, mut seen) = (0, 0, 0u32);
    for case in 0..600 {
        let data = incoming(&mut rng, &mut |rng, w| {
            let d = random_device(rng);
            device::encode_device(&d, rng.next() & 0xfff, 0, false, &space(), w).unwrap();
        });
        let mut ram = image.ram.clone();
        put_kind_world(&mut ram, DEVICE_VTABLE);
        stream_in(&mut ram, &data, 3);
        let before = random_device(&mut rng);
        write_device(&mut ram, &before);
        put_u32(&mut ram, MASK_AT, 0);
        let cpu = run(0xa4320, [0, THIS, 0, 0, 0, 0, 0, 0], &[0, MASK_AT, 0, OBJ, STREAM_AT], &mut ram, &mut []);
        let mut want = before;
        let mut r = Stream::reader(&data);
        let d = device::decode_device(&mut want, &space(), &mut r);
        seen |= d.mask;
        if r.bad_face {
            continue; // retail reads past its face table: not reproducible
        }
        assert_eq!(cpu.gpr[0] as u8 != 0, d.good, "case {case}: good");
        assert_eq!(word(&mut ram, MASK_AT), d.mask, "case {case}: mask");
        assert_eq!(word(&mut ram, STREAM_AT + 0x10) as i32, r.pos, "case {case}: position");
        if d.good {
            good += 1;
            let got = read_device(&mut ram);
            assert_object_near(case, &got.object, &want.object);
            assert_eq!(Device { object: want.object, ..got }, want, "case {case}: fields");
        } else {
            bad += 1;
        }
    }
    assert_eq!(seen, 0xfff, "every field was present in some case");
    assert!(good > 100 && bad > 20, "{good}, {bad}");
}

#[test]
fn the_breakable_encode_matches_the_lifted_one() {
    let Some(image) = Image::get() else { return };
    let mut rng = Rng(0x71e4_0b9a_d358_c26f);
    let (mut refused, mut written) = (0, 0);
    for case in 0..400 {
        let b = Breakable { bits: rng.next() };
        let requested = rng.next() & 1;
        let size = 1 + rng.next() as usize % 12;
        let extra = (rng.next() % 12) as i32;
        let mut ram = image.ram.clone();
        stream_in(&mut ram, &vec![0; size], 1);
        put(&mut ram, OBJ, &b.bits.to_le_bytes());
        put_u32(&mut ram, MASK_AT, 0);
        let cpu = run(0x9cef0, [0; 8], &[0, requested, MASK_AT, 0, OBJ, 0, STREAM_AT, extra as u32], &mut ram, &mut []);
        let mut w = Stream::writer(size);
        let want = device::encode_breakable(&b, requested, extra, &mut w);
        assert_eq!(cpu.gpr[0] as u8 != 0, want.is_some(), "case {case}: result");
        match want {
            None => refused += 1,
            Some(done) => {
                assert_eq!(word(&mut ram, MASK_AT), done.written, "case {case}: written");
                written += done.written;
            }
        }
        assert_eq!(word(&mut ram, STREAM_AT + 0x10) as i32, w.pos, "case {case}: position");
        assert_eq!(bytes_of(&mut ram, BUF, size), w.bytes(), "case {case}: bytes");
    }
    assert!(refused > 5 && written > 20, "{refused}, {written}");
}

#[test]
fn the_breakable_decode_matches_the_lifted_one() {
    let Some(image) = Image::get() else { return };
    let mut rng = Rng(0x0d63_b9f2_a417_8e5c);
    let (mut present, mut absent) = (0, 0);
    for case in 0..400 {
        let data = incoming(&mut rng, &mut |rng, w| {
            device::encode_breakable(&Breakable { bits: rng.next() }, rng.next() & 1, 0, w);
        });
        let mut ram = image.ram.clone();
        stream_in(&mut ram, &data, 3);
        let before = Breakable { bits: rng.next() };
        put(&mut ram, OBJ, &before.bits.to_le_bytes());
        put_u32(&mut ram, MASK_AT, 0);
        let cpu = run(0x9cfa0, [0; 8], &[0, MASK_AT, 0, OBJ, STREAM_AT], &mut ram, &mut []);
        let mut want = before;
        let mut r = Stream::reader(&data);
        let mask = device::decode_breakable(&mut want, &mut r);
        assert_eq!(cpu.gpr[0] as u8, 1, "case {case}: good");
        assert_eq!(word(&mut ram, MASK_AT), mask, "case {case}: mask");
        assert_eq!(word(&mut ram, OBJ), want.bits, "case {case}: fields");
        assert_eq!(word(&mut ram, STREAM_AT + 0x10) as i32, r.pos, "case {case}: position");
        if mask == 1 {
            present += 1
        } else {
            absent += 1
        }
    }
    assert!(present > 50 && absent > 50, "{present}, {absent}");
}
