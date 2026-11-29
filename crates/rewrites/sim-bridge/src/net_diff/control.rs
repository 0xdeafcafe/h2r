//! The control client (`sim_net::control`) against the lifted bodies: the
//! effect code (`0xab5e0`, `0xab700`), the control record (`0xaaef0`,
//! `0xab2f0`), the state record (`0xab7f0`, `0xab960`), the slot writer
//! `0x8b9e0`, the gather `0x8b890` and the reader `0x8bbd0`, each on the
//! image's RAM with the case's memory written in. A write case compares the
//! stream's position and bytes; a read case the verdict, the position and
//! every field (the state record's vectors within a few ulps, the codecs
//! under them being the host's transcendentals). Needs `H2_XBE`.

use super::*;
use sim_net::NetTuning;
use sim_net::control::{self, Client, ControlRecord, EffectCode, Gathered, Manager, StateRecord};
use sim_net::stream::Stream;

const CLIENT: u32 = 0x0062_0000;
const MGR: u32 = 0x0062_1000;
const MGR_VTABLE: u32 = 0x0062_1100;
/// The address the manager's `+4` method is stubbed at.
const PROBE: u32 = 0x0062_1200;
const OUT: u32 = 0x0062_2000;
const POOL_REF: u32 = 0x0062_3000;
const POOL_OBJ: u32 = 0x0062_3100;
const POOL_VT: u32 = 0x0062_3200;
const POOL_RECORDS: u32 = 0x0063_0000;
/// Stub addresses for the pool's methods.
const ALLOC: u32 = 0x0062_3300;
const FREE: u32 = 0x0062_3310;
const LOOKUP: u32 = 0x0062_3320;
const TIME_FLAG: u32 = 0x0051_0548;
const TIME_NOW: u32 = 0x0051_054c;

fn rf(rng: &mut Rng, lo: f32, hi: f32) -> f32 {
    lo + (hi - lo) * (rng.next() % 10_001) as f32 / 10_000.0
}

fn pick_id(rng: &mut Rng) -> u32 {
    match rng.next() % 4 {
        0 => control::NONE,
        1 => 0x1000_0777,
        _ => UNIT_IDS[rng.next() as usize % UNIT_IDS.len()],
    }
}

fn gen_effect(rng: &mut Rng) -> EffectCode {
    let s = |rng: &mut Rng| match rng.next() % 4 {
        0 => 0.0,
        1 => -0.5,
        2 => (rng.next() % 16) as f32 / 15.0,
        _ => 1.5,
    };
    EffectCode {
        strength: [s(rng), s(rng)],
        id: pick_id(rng),
        extra: match rng.next() % 4 {
            0 => -1,
            1 => (rng.next() % 40) as i32,
            _ => (rng.next() % 32) as i32,
        },
    }
}

fn gen_control(rng: &mut Rng) -> ControlRecord {
    let count = |rng: &mut Rng, hi: u32| (rng.next() % (hi + 2)) as i16 - 1;
    ControlRecord {
        yaw: rf(rng, -0.1, 6.4),
        pitch: rf(rng, -3.3, 3.3),
        axes: [rf(rng, -1.2, 1.2), rf(rng, -1.2, 1.2)],
        mask: if rng.next() % 3 == 0 { 0 } else { (rng.next() % 20) as u16 },
        counts: [count(rng, 31), count(rng, 3), count(rng, 3), count(rng, 3)],
        flags: std::array::from_fn(|_| rng.next() & 1 != 0),
        effect: gen_effect(rng),
        tail: std::array::from_fn(|_| rng.next() & 1 != 0),
    }
}

fn unit(rng: &mut Rng) -> [f32; 3] {
    let v = [rf(rng, -1.0, 1.0), rf(rng, -1.0, 1.0), rf(rng, -1.0, 1.0)];
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(0.01);
    v.map(|c| c / l)
}

fn gen_state(rng: &mut Rng) -> StateRecord {
    let up = if rng.next() % 3 == 0 { [0.0, 0.0, 1.0] } else { unit(rng) };
    let mut forward = unit(rng);
    // Perpendicular to up, as a unit's is.
    let d = forward[0] * up[0] + forward[1] * up[1] + forward[2] * up[2];
    forward = std::array::from_fn(|i| forward[i] - d * up[i]);
    let l = (forward[0] * forward[0] + forward[1] * forward[1] + forward[2] * forward[2]).sqrt().max(0.01);
    forward = forward.map(|c| c / l);
    let big = |rng: &mut Rng, span: f32| if rng.next() % 4 == 0 { rf(rng, -2.0 * span, 2.0 * span) } else { rf(rng, -span / 3.0, span / 3.0) };
    StateRecord {
        id: pick_id(rng),
        position: std::array::from_fn(|i| rf(rng, BOUNDS[i][0], BOUNDS[i][1])),
        forward,
        up,
        velocity: [big(rng, 350.0), big(rng, 350.0), big(rng, 350.0)],
        angular: if rng.next() % 4 == 0 { [0.0; 3] } else { [big(rng, 30.0), big(rng, 30.0), big(rng, 30.0)] },
    }
}

fn put_effect(ram: &mut FlatMemory, at: u32, e: &EffectCode) {
    put_u32(ram, at, e.strength[0].to_bits());
    put_u32(ram, at + 4, e.strength[1].to_bits());
    put_u32(ram, at + 8, e.id);
    put_u32(ram, at + 0xc, e.extra as u32);
}

fn put_control(ram: &mut FlatMemory, at: u32, c: &ControlRecord) {
    put(ram, at, &[0; 0x34]);
    put_u32(ram, at, c.yaw.to_bits());
    put_u32(ram, at + 4, c.pitch.to_bits());
    put_u32(ram, at + 8, c.axes[0].to_bits());
    put_u32(ram, at + 0xc, c.axes[1].to_bits());
    put(ram, at + 0x10, &c.mask.to_le_bytes());
    put(ram, at + 0x12, &c.counts[0].to_le_bytes());
    put(ram, at + 0x14, &[c.counts[1] as u8, c.counts[2] as u8]);
    put(ram, at + 0x16, &c.counts[3].to_le_bytes());
    put(ram, at + 0x18, &c.flags.map(u8::from));
    put_effect(ram, at + 0x20, &c.effect);
    put(ram, at + 0x30, &c.tail.map(u8::from));
}

fn read_effect_ram(ram: &mut FlatMemory, at: u32) -> EffectCode {
    EffectCode {
        strength: [f32::from_bits(word(ram, at)), f32::from_bits(word(ram, at + 4))],
        id: word(ram, at + 8),
        extra: word(ram, at + 0xc) as i32,
    }
}

fn read_control_ram(ram: &mut FlatMemory, at: u32) -> ControlRecord {
    let b = bytes_of(ram, at + 0x10, 0x23);
    ControlRecord {
        yaw: f32::from_bits(word(ram, at)),
        pitch: f32::from_bits(word(ram, at + 4)),
        axes: [f32::from_bits(word(ram, at + 8)), f32::from_bits(word(ram, at + 0xc))],
        mask: u16::from_le_bytes([b[0], b[1]]),
        counts: [
            i16::from_le_bytes([b[2], b[3]]),
            i16::from(b[4] as i8),
            i16::from(b[5] as i8),
            i16::from_le_bytes([b[6], b[7]]),
        ],
        flags: std::array::from_fn(|i| b[8 + i] != 0),
        effect: read_effect_ram(ram, at + 0x20),
        tail: std::array::from_fn(|i| b[0x20 + i] != 0),
    }
}

fn put_state(ram: &mut FlatMemory, at: u32, s: &StateRecord) {
    put(ram, at, &[0; 0x40]);
    put_u32(ram, at, s.id);
    put_f3(ram, at + 4, s.position);
    put_f3(ram, at + 0x10, s.forward);
    put_f3(ram, at + 0x1c, s.up);
    put_f3(ram, at + 0x28, s.velocity);
    put_f3(ram, at + 0x34, s.angular);
}

fn read_state_ram(ram: &mut FlatMemory, at: u32) -> StateRecord {
    StateRecord {
        id: word(ram, at),
        position: f3(ram, at + 4),
        forward: f3(ram, at + 0x10),
        up: f3(ram, at + 0x1c),
        velocity: f3(ram, at + 0x28),
        angular: f3(ram, at + 0x34),
    }
}

fn same_state(a: &StateRecord, b: &StateRecord) -> bool {
    a.id == b.id
        && a.position == b.position
        && near3(a.forward, b.forward, 8)
        && near3(a.up, b.up, 8)
        && near3(a.velocity, b.velocity, 8)
        && near3(a.angular, b.angular, 8)
}

fn sized_stream(ram: &mut FlatMemory, size: usize, mode: u32) {
    stream_in(ram, &vec![0; size], mode);
}

#[test]
fn the_effect_code_matches_the_lifted_one() {
    let Some(image) = Image::get() else { return };
    let mut rng = Rng(0x1d2c_3b4a_5968_7786);
    for case in 0..400 {
        let e = gen_effect(&mut rng);
        let size = random_size(&mut rng);
        let mut ram = image.ram.clone();
        put_unit_world(&mut ram);
        sized_stream(&mut ram, size, 1);
        put_effect(&mut ram, OBJ, &e);
        let mut range = |cpu: &mut Cpu, ram: &mut FlatMemory| ret(cpu, ram, 0);
        // `0xab5e0`: eax the record, edi the stream.
        let mut regs = [0; 8];
        regs[0] = OBJ;
        regs[7] = STREAM_AT;
        run(0xab5e0, regs, &[], &mut ram, &mut [(RANGE_LOG, &mut range)]);
        let mut w = Stream::writer(size);
        control::write_effect(&mut w, &e);
        assert_eq!(word(&mut ram, STREAM_AT + 0x10) as i32, w.pos, "write case {case}: position");
        assert_eq!(bytes_of(&mut ram, BUF, size), w.bytes(), "write case {case}: bytes");

        // `0xab700`: esi the record, eax the stream; al the verdict.
        let data = incoming(&mut rng, &mut |rng, w| control::write_effect(w, &gen_effect(rng)));
        let mut ram = image.ram.clone();
        put_unit_world(&mut ram);
        stream_in(&mut ram, &data, 3);
        put_effect(&mut ram, OBJ, &gen_effect(&mut rng));
        let mut regs = [0; 8];
        regs[0] = STREAM_AT;
        regs[6] = OBJ;
        let cpu = run(0xab700, regs, &[], &mut ram, &mut []);
        let mut r = Stream::reader(&data);
        let (want, ok) = control::read_effect(&mut r);
        assert_eq!(word(&mut ram, STREAM_AT + 0x10) as i32, r.pos, "read case {case}: position");
        assert_eq!(read_effect_ram(&mut ram, OBJ), want, "read case {case}: fields");
        assert_eq!(cpu.gpr[0] as u8 != 0, ok, "read case {case}: verdict");
    }
}

#[test]
fn the_control_record_matches_the_lifted_one() {
    let Some(image) = Image::get() else { return };
    let mut rng = Rng(0x2e3d_4c5b_6a79_8897);
    let (mut good, mut bad) = (0, 0);
    for case in 0..500 {
        let c = gen_control(&mut rng);
        let size = random_size(&mut rng);
        let mut ram = image.ram.clone();
        put_unit_world(&mut ram);
        sized_stream(&mut ram, size, 1);
        put_control(&mut ram, OBJ, &c);
        let mut range = |cpu: &mut Cpu, ram: &mut FlatMemory| ret(cpu, ram, 0);
        // `0xaaef0`: eax the stream, ebx the record.
        let mut regs = [0; 8];
        regs[0] = STREAM_AT;
        regs[3] = OBJ;
        run(0xaaef0, regs, &[], &mut ram, &mut [(RANGE_LOG, &mut range)]);
        let mut w = Stream::writer(size);
        control::write_control(&mut w, &c);
        assert_eq!(word(&mut ram, STREAM_AT + 0x10) as i32, w.pos, "write case {case}: position");
        assert_eq!(bytes_of(&mut ram, BUF, size), w.bytes(), "write case {case}: bytes");

        // `0xab2f0`: the record on the stack, ebx the stream; al the verdict.
        let data = incoming(&mut rng, &mut |rng, w| control::write_control(w, &gen_control(rng)));
        let mut ram = image.ram.clone();
        put_unit_world(&mut ram);
        stream_in(&mut ram, &data, 3);
        put_control(&mut ram, OBJ, &gen_control(&mut rng));
        let mut regs = [0; 8];
        regs[3] = STREAM_AT;
        let cpu = run(0xab2f0, regs, &[OBJ], &mut ram, &mut []);
        let mut r = Stream::reader(&data);
        let (want, ok) = control::read_control(&mut r);
        assert_eq!(word(&mut ram, STREAM_AT + 0x10) as i32, r.pos, "read case {case}: position");
        assert_eq!(cpu.gpr[0] as u8 != 0, ok, "read case {case}: verdict");
        if ok {
            assert_eq!(read_control_ram(&mut ram, OBJ), want, "read case {case}: fields");
            good += 1;
        } else {
            bad += 1;
        }
    }
    assert!(good > 20 && bad > 20, "the cases cover both verdicts: {good} good, {bad} bad");
}

#[test]
fn the_state_record_matches_the_lifted_one() {
    let Some(image) = Image::get() else { return };
    let mut rng = Rng(0x3f4e_5d6c_7b8a_99a8);
    let sp = space();
    let (mut good, mut bad) = (0, 0);
    for case in 0..500 {
        let s = gen_state(&mut rng);
        let size = random_size(&mut rng);
        let mut ram = image.ram.clone();
        put_unit_world(&mut ram);
        sized_stream(&mut ram, size, 1);
        put_state(&mut ram, OBJ, &s);
        let mut range = |cpu: &mut Cpu, ram: &mut FlatMemory| ret(cpu, ram, 0);
        // `0xab7f0`: eax the stream, the record on the stack.
        let mut regs = [0; 8];
        regs[0] = STREAM_AT;
        run(0xab7f0, regs, &[OBJ], &mut ram, &mut [(RANGE_LOG, &mut range)]);
        let mut w = Stream::writer(size);
        control::write_state(&mut w, &s, &sp).unwrap_or_else(|e| panic!("write case {case}: {e:?}"));
        assert_eq!(word(&mut ram, STREAM_AT + 0x10) as i32, w.pos, "write case {case}: position");
        assert_eq!(bytes_of(&mut ram, BUF, size), w.bytes(), "write case {case}: bytes");

        // `0xab960`: eax the stream, the record on the stack; al the verdict.
        let data = incoming(&mut rng, &mut |rng, w| {
            let _ = control::write_state(w, &gen_state(rng), &sp);
        });
        let mut ram = image.ram.clone();
        put_unit_world(&mut ram);
        stream_in(&mut ram, &data, 3);
        put_state(&mut ram, OBJ, &gen_state(&mut rng));
        let mut regs = [0; 8];
        regs[0] = STREAM_AT;
        let cpu = run(0xab960, regs, &[OBJ], &mut ram, &mut []);
        let mut r = Stream::reader(&data);
        let (want, ok) = control::read_state(&mut r, &sp);
        assert_eq!(word(&mut ram, STREAM_AT + 0x10) as i32, r.pos, "read case {case}: position");
        if ok {
            assert!(cpu.gpr[0] as u8 != 0, "read case {case}: verdict");
            let got = read_state_ram(&mut ram, OBJ);
            assert!(same_state(&got, &want), "read case {case}: {got:?} against {want:?}");
            good += 1;
        } else {
            // A face past retail's table is the one case it accepts and we refuse.
            bad += 1;
        }
    }
    assert!(good > 20 && bad > 20, "the cases cover both verdicts: {good} good, {bad} bad");
}

/// A client's memory as retail lays it out.
fn put_client(ram: &mut FlatMemory, c: &Client, times: &[i32; control::SLOTS], now: i32) {
    put(ram, CLIENT, &[0; 0xf40]);
    put_u32(ram, CLIENT + 4, c.id);
    put_u32(ram, CLIENT + 0xc, MGR);
    let (mut pc, mut ps) = (0u32, 0u32);
    for slot in 0..control::SLOTS {
        if c.control_pending(slot) {
            pc |= 1 << slot;
            put_control(ram, CLIENT + 0x18 + 0x34 * slot as u32, c.control(slot));
        }
        if c.state_pending(slot) {
            ps |= 1 << slot;
            put_state(ram, CLIENT + 0x720 + 0x40 * slot as u32, c.state(slot));
        }
        put_u32(ram, CLIENT + 0x698 + 4 * slot as u32, times[slot] as u32);
    }
    put_u32(ram, CLIENT + 0x10, pc);
    put_u32(ram, CLIENT + 0x718, ps);
    put(ram, TIME_FLAG, &[1]);
    put_u32(ram, TIME_NOW, now as u32);
    put_u32(ram, MGR, MGR_VTABLE);
    put_u32(ram, MGR_VTABLE + 4, PROBE);
}

fn gen_client(rng: &mut Rng) -> Client {
    let mut c = Client::default();
    for slot in 0..control::SLOTS {
        match rng.next() % 4 {
            0 => c.queue_control(slot, gen_control(rng)),
            1 => c.queue_state(slot, gen_state(rng)),
            2 => {
                c.queue_control(slot, gen_control(rng));
                c.queue_state(slot, gen_state(rng));
            }
            _ => {}
        }
    }
    c
}

#[test]
fn the_slot_writer_matches_the_lifted_one() {
    let Some(image) = Image::get() else { return };
    let mut rng = Rng(0x4a5b_6c7d_8e9f_0a1b);
    let sp = space();
    let (mut taken_back, mut written) = (0, 0);
    for case in 0..300 {
        let mut c = gen_client(&mut rng);
        let slot = rng.next() as usize % control::SLOTS;
        if !c.control_pending(slot) && !c.state_pending(slot) {
            c.queue_control(slot, gen_control(&mut rng));
        }
        let times: [i32; control::SLOTS] = std::array::from_fn(|_| rng.next() as i32 % 5000);
        let now = 6000 + rng.next() as i32 % 2000;
        let size = 4 + rng.next() as usize % 120;
        let reserve = rng.next() as i32 % 40;
        let mut ram = image.ram.clone();
        put_unit_world(&mut ram);
        put_client(&mut ram, &c, &times, now);
        sized_stream(&mut ram, size, 1);
        let mut range = |cpu: &mut Cpu, ram: &mut FlatMemory| ret(cpu, ram, 0);
        // `0x8b9e0`: ecx the client; slot, three unused, stream, reserve.
        let mut regs = [0; 8];
        regs[1] = CLIENT;
        run(0x8b9e0, regs, &[slot as u32, 0, 0, 0, STREAM_AT, reserve as u32], &mut ram, &mut [(RANGE_LOG, &mut range)]);
        let mut w = Stream::writer(size);
        let ok = c.write_slot(slot, &mut w, reserve, &sp, now).unwrap_or_else(|e| panic!("case {case}: {e:?}"));
        assert_eq!(word(&mut ram, STREAM_AT + 0x10) as i32, w.pos, "case {case}: position");
        assert_eq!(bytes_of(&mut ram, BUF, size), w.bytes(), "case {case}: bytes");
        assert_eq!(word(&mut ram, CLIENT + 0x10), (0..control::SLOTS).fold(0u32, |m, s| m | u32::from(c.control_pending(s)) << s), "case {case}: control mask");
        assert_eq!(word(&mut ram, CLIENT + 0x718), (0..control::SLOTS).fold(0u32, |m, s| m | u32::from(c.state_pending(s)) << s), "case {case}: state mask");
        assert_eq!(word(&mut ram, CLIENT + 0x698 + 4 * slot as u32) as i32, if ok { now } else { times[slot] }, "case {case}: time");
        if ok { written += 1 } else { taken_back += 1 }
    }
    assert!(written > 30 && taken_back > 30, "the cases cover both: {written} written, {taken_back} taken back");
}

struct Answers([(f32, i32); control::SLOTS]);

impl Manager for Answers {
    fn probe(&mut self, slot: usize) -> (f32, i32) {
        self.0[slot]
    }
}

#[test]
fn the_gather_matches_the_lifted_one() {
    let Some(image) = Image::get() else { return };
    let mut rng = Rng(0x5b6c_7d8e_9fa0_b1c2);
    let t = NetTuning::RETAIL.control;
    for case in 0..300 {
        let c = gen_client(&mut rng);
        let times: [i32; control::SLOTS] = std::array::from_fn(|_| rng.next() as i32 % 5000);
        let now = 3000 + rng.next() as i32 % 4000;
        let max = 1 + rng.next() as usize % 40;
        let answers: [(f32, i32); control::SLOTS] =
            std::array::from_fn(|_| (rf(&mut rng, 0.0, 1.0), rng.next() as i32 % 3000));
        let mut ram = ram_with_defaults(&image.ram);
        // `0x66b00` writes the control row (`0x4cf478` to `0x4cf490`) at start-up.
        for (at, bits) in [
            (0x4cf478u32, t.default_priority.to_bits()),
            (0x4cf47c, t.stale_after as u32),
            (0x4cf480, t.stale_priority.to_bits()),
            (0x4cf484, t.aged[0].to_bits()),
            (0x4cf488, t.aged[1].to_bits()),
            (0x4cf48c, t.fresh[0].to_bits()),
            (0x4cf490, t.fresh[1].to_bits()),
        ] {
            put_u32(&mut ram, at, bits);
        }
        put_client(&mut ram, &c, &times, now);
        // The manager's `+4` method: (slot, a0, &relevance, &limit), 16 bytes of arguments.
        let mut probe = |cpu: &mut Cpu, ram: &mut FlatMemory| {
            let esp = cpu.gpr[4];
            let slot = word(ram, esp + 4) as usize;
            let (f, limit) = answers[slot];
            put_u32(ram, word(ram, esp + 12), f.to_bits());
            put_u32(ram, word(ram, esp + 16), limit as u32);
            cpu.gpr[0] = 1;
            ret(cpu, ram, 16);
        };
        // `0x8b890`: ecx the client; a0, max, the output; eax the count.
        let mut regs = [0; 8];
        regs[1] = CLIENT;
        let cpu = run(0x8b890, regs, &[0, max as u32, OUT], &mut ram, &mut [(PROBE, &mut probe)]);
        let mut mine = c.clone();
        for (slot, at) in times.iter().enumerate() {
            mine.set_sent_at(slot, *at);
        }
        let want: Vec<Gathered> = mine.gather(&mut Answers(answers), max, now, &t);
        assert_eq!(cpu.gpr[0] as usize, want.len(), "case {case}: count");
        for (i, g) in want.iter().enumerate() {
            let at = OUT + 0x14 * i as u32;
            assert_eq!(word(&mut ram, at + 0x10) as usize, g.slot, "case {case} entry {i}: slot");
            assert_eq!(f32::from_bits(word(&mut ram, at + 4)), g.priority, "case {case} entry {i}: priority");
            assert_eq!(word(&mut ram, at + 8), g.bits, "case {case} entry {i}: bits");
            assert_eq!(word(&mut ram, at), g.client, "case {case} entry {i}: client");
        }
    }
}

#[test]
fn the_slot_reader_matches_the_lifted_one() {
    let Some(image) = Image::get() else { return };
    let mut rng = Rng(0x6c7d_8e9f_a0b1_c2d3);
    let sp = space();
    let (mut done, mut malformed) = (0, 0);
    for case in 0..300 {
        let data = incoming(&mut rng, &mut |rng, w| {
            let mut c = gen_client(rng);
            for slot in 0..control::SLOTS {
                if c.control_pending(slot) || c.state_pending(slot) {
                    let _ = c.write_slot(slot, w, 0, &sp, 0);
                }
            }
            w.write_bit(false);
        });
        let max = 1 + rng.next() as usize % 12;
        let mut ram = image.ram.clone();
        put_unit_world(&mut ram);
        stream_in(&mut ram, &data, 3);
        put(&mut ram, OUT, &[0; 0x80 * 16]);
        put_u32(&mut ram, OUT + 0x800, 0);
        // The record pool (`[0x4d87f8]`): its `+0x14` allocates (size, 0, 0), its `+0`
        // and `+4` release and look up (two arguments each). A bump allocator answers.
        put_u32(&mut ram, 0x4d87f8, POOL_REF);
        put_u32(&mut ram, POOL_REF, POOL_OBJ);
        put_u32(&mut ram, POOL_OBJ, POOL_VT);
        for (i, at) in [FREE, LOOKUP, 0, 0, 0, ALLOC].into_iter().enumerate() {
            put_u32(&mut ram, POOL_VT + 4 * i as u32, at);
        }
        let next = std::cell::Cell::new(POOL_RECORDS);
        let mut alloc = |cpu: &mut Cpu, ram: &mut FlatMemory| {
            let at = next.get();
            let size = word(ram, cpu.gpr[4] + 4);
            next.set(at + size.next_multiple_of(0x10));
            put(ram, at, &vec![0; size as usize]);
            cpu.gpr[0] = at;
            ret(cpu, ram, 12);
        };
        let mut free = |cpu: &mut Cpu, ram: &mut FlatMemory| ret(cpu, ram, 8);
        let mut lookup = |cpu: &mut Cpu, ram: &mut FlatMemory| {
            cpu.gpr[0] = 0;
            ret(cpu, ram, 8);
        };
        let mut regs = [0; 8];
        regs[1] = CLIENT;
        let cpu = run(
            0x8bbd0,
            regs,
            &[0, STREAM_AT, max as u32, OUT, OUT + 0x800],
            &mut ram,
            &mut [(ALLOC, &mut alloc), (FREE, &mut free), (LOOKUP, &mut lookup)],
        );
        let (want, status) = control::read_slots(&mut Stream::reader(&data), max, &sp);
        assert_eq!(word(&mut ram, OUT + 0x800) as usize, want.len(), "case {case}: count");
        assert_eq!(cpu.gpr[0] == 0, status == control::Status::Done, "case {case}: status");
        for (i, g) in want.iter().enumerate() {
            let at = OUT + 0x80 * i as u32;
            assert_eq!(word(&mut ram, at + 4) as usize, g.slot, "case {case} entry {i}: slot");
            assert_eq!(word(&mut ram, at + 0x40) as u16 != 0, g.control.is_some(), "case {case} entry {i}: control present");
            assert_eq!(word(&mut ram, at + 0x48) as u16 != 0, g.state.is_some(), "case {case} entry {i}: state present");
            if let Some(want) = g.control {
                let got = read_control_ram(&mut ram, word(&mut ram, at + 0x44));
                assert_eq!(got, want, "case {case} entry {i}: control");
            }
            if let Some(want) = g.state {
                let got = read_state_ram(&mut ram, word(&mut ram, at + 0x4c));
                assert!(same_state(&got, &want), "case {case} entry {i}: state");
            }
        }
        if status == control::Status::Done { done += 1 } else { malformed += 1 }
    }
    assert!(done > 20 && malformed > 20, "the cases cover both statuses: {done} done, {malformed} malformed");
}
