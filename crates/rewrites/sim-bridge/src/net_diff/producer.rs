//! The control producer (`sim_net::producer`) against the lifted bodies: the
//! packers `0x823d0` and `0x824d0`, the forwarding `0x69a00` and `0x69b50`,
//! the unpack `0x825e0` (over `0x14d040`), the validity `0x14d0a0` and the
//! newest control `0x84990` (with `0x6ad40`, `0x6acb0`, `0x69470` and
//! `0x8b7f0` run for real). The callees behind `sim_net::producer::Units`
//! are stubbed on the lifted side with the same answers the Rust side gives:
//! the tail `0x82d20`, the moving test `0x1a1d55` and the tied lookup
//! `0xa58d0`; the unit's object and the player's unit are read from the
//! RAM the case writes. Written, not yet run. Needs `H2_XBE`.

use super::*;
use sim_net::producer::{
    self, Area, CONTROL_BYTES, Control, ENTRY_BYTES, Entry, Facing, Forwarded, NetSlot, PEERS, Peer, Request, SLOTS, Time, UnitFacts, Units,
};

const NONE: u32 = u32::MAX;
const WORLD_HDR: u32 = 0x0065_0000;
const OBJ_TABLE: u32 = 0x0065_1000;
const OBJECTS: u32 = 0x0065_2000;
const PLAYER_HDR: u32 = 0x0065_3000;
const PLAYERS: u32 = 0x0065_4000;
const NET: u32 = 0x0065_6000;
const VIEWS: u32 = 0x0065_8000;
const AREAS: u32 = 0x0065_a000;
const ENT: u32 = 0x0066_a000;
const CTL: u32 = 0x0066_b000;
const OUT0: u32 = 0x0066_c000;
const REQ: u32 = 0x0066_d000;
const PACKED: u32 = 0x0066_e000;
const TIME: u32 = 0x0051_0c54;
const TIME_BLOCK: u32 = 0x0066_f000;
const UNITS: usize = 8;

fn unit_id(i: usize) -> u32 {
    0x1000_0000 + (i as u32 + 3) * 0x10000 + i as u32
}

/// The world both sides answer from.
struct TestWorld {
    facts: [UnitFacts; UNITS],
    moving: [bool; UNITS],
    /// The unit each of 16 player data holds.
    players: [u32; 16],
    tied: [u32; 16],
}

impl TestWorld {
    fn random(rng: &mut Rng) -> Self {
        let low = [0x0001u32, 0xffff, 0x0203, 0x0000];
        Self {
            facts: std::array::from_fn(|_| UnitFacts { weapons: low[rng.next() as usize % 4] | rng.next() << 16, aux: rng.next() as i8 }),
            moving: std::array::from_fn(|_| rng.next() & 1 != 0),
            players: std::array::from_fn(|_| if rng.next() % 4 == 0 { NONE } else { unit_id(rng.next() as usize % UNITS) }),
            tied: std::array::from_fn(|_| if rng.next() % 3 == 0 { NONE } else { 0x2000_0000 + rng.next() % 100 }),
        }
    }

    fn put(&self, ram: &mut FlatMemory) {
        put_u32(ram, 0x4e0300, WORLD_HDR);
        put_u32(ram, WORLD_HDR + 0x44, OBJ_TABLE);
        put_u32(ram, 0x4e8c24, PLAYER_HDR);
        put_u32(ram, PLAYER_HDR + 0x44, PLAYERS);
        for i in 0..UNITS {
            let object = OBJECTS + 0x400 * i as u32;
            put_u32(ram, OBJ_TABLE + 8 + 12 * i as u32, object);
            put_u32(ram, object + 0x210, self.facts[i].weapons);
            put(ram, object + 0x240, &[self.facts[i].aux as u8]);
        }
        for (d, unit) in self.players.iter().enumerate() {
            put_u32(ram, PLAYERS + 0x21c * d as u32 + 0x2c, *unit);
        }
    }
}

impl Units for TestWorld {
    fn facts(&self, unit: u32) -> UnitFacts {
        self.facts[(unit & 0xffff) as usize % UNITS]
    }
    fn moving(&mut self, unit: u32) -> bool {
        self.moving[(unit & 0xffff) as usize % UNITS]
    }
    fn tail(&mut self, unit: u32, src: &[u8], out: &mut Forwarded) {
        out.0[0x18..0x1c].copy_from_slice(&src[..4]);
        out.set_u32(0x28, NONE);
        out.set_u32(0x2c, unit);
    }
    fn player_unit(&self, datum: u32) -> u32 {
        self.players[(datum & 15) as usize]
    }
    fn tied(&mut self, handle: u32) -> u32 {
        self.tied[(handle & 15) as usize]
    }
}

/// Runs `body` with the three stubs answering from `w`.
fn with_stubs<R>(w: &TestWorld, body: impl FnOnce(&mut [Stub<'_>]) -> R) -> R {
    let moving = |cpu: &mut Cpu, ram: &mut FlatMemory| {
        let unit = word(ram, cpu.gpr[4] + 4);
        cpu.gpr[0] = u32::from(w.moving[(unit & 0xffff) as usize % UNITS]);
        ret(cpu, ram, 4);
    };
    let tail = |cpu: &mut Cpu, ram: &mut FlatMemory| {
        let (src, out) = (word(ram, cpu.gpr[4] + 4), word(ram, cpu.gpr[4] + 8));
        let head = bytes_of(ram, src, 4);
        put(ram, out + 0x18, &head);
        put_u32(ram, out + 0x28, NONE);
        put_u32(ram, out + 0x2c, cpu.gpr[0]);
        ret(cpu, ram, 8);
    };
    let tied = |cpu: &mut Cpu, ram: &mut FlatMemory| {
        cpu.gpr[0] = w.tied[(cpu.gpr[1] & 15) as usize];
        ret(cpu, ram, 0);
    };
    let (mut moving, mut tail, mut tied) = (moving, tail, tied);
    body(&mut [(0x1a1d55, &mut moving), (0x82d20, &mut tail), (0xa58d0, &mut tied)])
}

fn random_bytes<const N: usize>(rng: &mut Rng) -> [u8; N] {
    std::array::from_fn(|_| rng.next() as u8)
}

fn gen_entry(rng: &mut Rng) -> Entry {
    let mut e = Entry(random_bytes(rng));
    for at in [4, 8, 0xc, 0x10] {
        e.set_u32(at, rng.float(2.0).to_bits());
    }
    e.set_u32(0, if rng.next() % 3 == 0 { 0 } else { rng.next() });
    if rng.next() % 3 == 0 {
        e.set_u16(0x1e, [0x0001, 0xffff, 0x0203][rng.next() as usize % 3]);
    }
    if rng.next() % 2 == 0 {
        e.set_u16(0x24, 0xffff);
    }
    e
}

fn gen_control(rng: &mut Rng) -> Control {
    let mut c = Control(random_bytes(rng));
    for at in [0x14, 0x18] {
        c.set_u32(at, rng.float(1.0).to_bits());
    }
    // Away from the yaw's wrap, where the host's atan2 and the x87's may part.
    let y = rng.float(2.0);
    let y = if y.abs() < 0.1 { y + 0.3 } else { y };
    c.set_u32(0x34, rng.float(2.0).to_bits());
    c.set_u32(0x38, y.to_bits());
    c.set_u32(0x3c, rng.float(2.0).to_bits());
    if rng.next() % 3 == 0 {
        c.set_u16(6, [0x0001, 0xffff, 0x0203][rng.next() as usize % 3]);
    }
    c
}

fn put_entries(ram: &mut FlatMemory, entries: &[Entry; SLOTS]) {
    for (i, e) in entries.iter().enumerate() {
        put(ram, ENT + (ENTRY_BYTES * i) as u32, &e.0);
    }
}

fn put_controls(ram: &mut FlatMemory, controls: &[Control; SLOTS]) {
    for (i, c) in controls.iter().enumerate() {
        put(ram, CTL + (CONTROL_BYTES * i) as u32, &c.0);
    }
}

fn gen_peers(rng: &mut Rng) -> [Option<Peer>; PEERS] {
    std::array::from_fn(|_| {
        if rng.next() % 4 == 0 {
            return None;
        }
        let kind = [1u8, 2, 3, 4, 4, 4, 5][rng.next() as usize % 7];
        let mut area = Area { pending: 0, received: rng.next(), ..Area::default() };
        for r in area.records.iter_mut() {
            *r = Forwarded(random_bytes(rng));
            // The flag bytes and the marks are what the lifted unpack reads as booleans.
        }
        Some(Peer { kind, address: [rng.next() as u8 % 3; 6], area: if rng.next() % 8 == 0 { None } else { Some(area) } })
    })
}

fn put_peers(ram: &mut FlatMemory, peers: &[Option<Peer>; PEERS]) {
    for (i, p) in peers.iter().enumerate() {
        let view = VIEWS + 0x40 * i as u32;
        let slot = NET + 0x40 + 4 * i as u32;
        let Some(p) = p else {
            put_u32(ram, slot, 0);
            continue;
        };
        let area = AREAS + 0x1000 * i as u32;
        put_u32(ram, slot, view);
        put(ram, view + 2, &[p.kind]);
        put(ram, view + 0x14, &p.address);
        // `[view + 8] + 0x5098` is the area; zero means none.
        put_u32(ram, view + 8, if p.area.is_some() { area.wrapping_sub(0x5098) } else { 0u32.wrapping_sub(0x5098) });
        if let Some(a) = &p.area {
            put_u32(ram, area + 0x10, a.pending);
            put_u32(ram, area + 0x14, a.received);
            for (s, r) in a.records.iter().enumerate() {
                put(ram, area + 0x18 + 0x34 * s as u32, &r.0);
            }
        }
    }
}

fn gen_slots(rng: &mut Rng, stride_slot: u32) -> [NetSlot; SLOTS] {
    std::array::from_fn(|i| {
        if rng.next() % 4 == 0 {
            NetSlot::default()
        } else {
            NetSlot { index: if stride_slot == 0 { i as u32 } else { rng.next() % 16 }, player: rng.next() % 16, address: [rng.next() as u8 % 3; 6] }
        }
    })
}

/// The slots in the network block: entries at `+0x7c` (`0x88` bytes), controls
/// at `+0x8fc` (`0x90`); the datum at `+4` is the player (entries) or the unit
/// (controls).
fn put_slots(ram: &mut FlatMemory, slots: &[NetSlot; SLOTS], base: u32, stride: u32) {
    for (i, s) in slots.iter().enumerate() {
        let at = NET + base + stride * i as u32;
        put_u32(ram, at, s.index);
        put_u32(ram, at + 4, s.player);
        put(ram, at + 0x18, &s.address);
    }
}

fn assert_areas(case: usize, ram: &mut FlatMemory, peers: &[Option<Peer>; PEERS], first_near: bool) {
    for (i, p) in peers.iter().enumerate() {
        let Some(Peer { area: Some(a), .. }) = p else { continue };
        let at = AREAS + 0x1000 * i as u32;
        assert_eq!(word(ram, at + 0x10), a.pending, "case {case} peer {i}: pending");
        assert_eq!(word(ram, at + 0x14), a.received, "case {case} peer {i}: received");
        for (s, r) in a.records.iter().enumerate() {
            let got = bytes_of(ram, at + 0x18 + 0x34 * s as u32, 0x34);
            // A control's two angles come from the host's atan2 and the interpreter's x87.
            let from = if first_near { 8 } else { 0 };
            assert_eq!(got[from..], r.0[from..], "case {case} peer {i} slot {s}: record");
            if first_near {
                for k in [0, 4] {
                    let (a, b) = (f32::from_le_bytes(got[k..k + 4].try_into().unwrap()), r.f32(k));
                    assert!(near(a, b, 4), "case {case} peer {i} slot {s}: angle {k}: {a} vs {b}");
                }
            }
        }
    }
}

fn pick_unit(rng: &mut Rng) -> u32 {
    if rng.next() % 5 == 0 { NONE } else { unit_id(rng.next() as usize % UNITS) }
}

#[test]
fn the_entry_packer_matches_the_lifted_one() {
    let Some(image) = Image::get() else { return };
    let mut rng = Rng(0x7a11_c0de_0001_0001);
    let mut w = TestWorld::random(&mut rng);
    for case in 0..300 {
        if case % 10 == 0 {
            w = TestWorld::random(&mut rng);
        }
        let (src, unit) = (gen_entry(&mut rng), pick_unit(&mut rng));
        let mut ram = image.ram.clone();
        w.put(&mut ram);
        put(&mut ram, ENT, &src.0);
        put(&mut ram, OUT0, &[0xaa; 0x40]);
        let mut regs = [0; 8];
        regs[6] = OUT0;
        with_stubs(&w, |stubs| run(0x823d0, regs, &[ENT, unit], &mut ram, stubs));
        let want = producer::pack_entry(&src, unit, &mut w);
        assert_eq!(bytes_of(&mut ram, OUT0, 0x34), want.0, "case {case}: the forwarded entry");
    }
}

#[test]
fn the_control_packer_matches_the_lifted_one() {
    let Some(image) = Image::get() else { return };
    let mut rng = Rng(0x7a11_c0de_0002_0002);
    let mut w = TestWorld::random(&mut rng);
    for case in 0..300 {
        if case % 10 == 0 {
            w = TestWorld::random(&mut rng);
        }
        let (src, unit) = (gen_control(&mut rng), unit_id(rng.next() as usize % UNITS));
        let mut ram = image.ram.clone();
        w.put(&mut ram);
        put(&mut ram, CTL, &src.0);
        put(&mut ram, OUT0, &[0xaa; 0x40]);
        let mut regs = [0; 8];
        regs[0] = CTL;
        regs[2] = OUT0;
        with_stubs(&w, |stubs| run(0x824d0, regs, &[unit], &mut ram, stubs));
        let want = producer::pack_control(&src, unit, Facing::of(&src), &mut w);
        let got = bytes_of(&mut ram, OUT0, 0x34);
        assert_eq!(got[8..], want.0[8..], "case {case}: the forwarded control");
        for k in [0, 4] {
            let (a, b) = (f32::from_le_bytes(got[k..k + 4].try_into().unwrap()), want.f32(k));
            assert!(near(a, b, 4), "case {case}: angle {k}: {a} vs {b}");
        }
    }
}

#[test]
fn the_entries_forwarding_matches_the_lifted_one() {
    let Some(image) = Image::get() else { return };
    let mut rng = Rng(0x7a11_c0de_0003_0003);
    let mut stored = 0;
    for case in 0..200 {
        let mut w = TestWorld::random(&mut rng);
        let spread = rng.next() % 2;
        let slots = gen_slots(&mut rng, spread);
        let entries: [Entry; SLOTS] = std::array::from_fn(|_| gen_entry(&mut rng));
        let mut peers = gen_peers(&mut rng);
        let mask = rng.next() & 0xffff;
        let mut ram = image.ram.clone();
        w.put(&mut ram);
        put_entries(&mut ram, &entries);
        put_slots(&mut ram, &slots, 0x7c, 0x88);
        put_peers(&mut ram, &peers);
        with_stubs(&w, |stubs| {
            let mut regs = [0; 8];
            regs[0] = ENT;
            run(0x69a00, regs, &[NET, mask], &mut ram, stubs)
        });
        producer::close_entries(&slots, &entries, mask, &mut peers, &mut w);
        stored += peers.iter().flatten().filter_map(|p| p.area.as_ref()).filter(|a| a.pending != 0).count();
        assert_areas(case, &mut ram, &peers, false);
    }
    assert!(stored > 50, "the cases forward: {stored}");
}

#[test]
fn the_controls_forwarding_matches_the_lifted_one() {
    let Some(image) = Image::get() else { return };
    let mut rng = Rng(0x7a11_c0de_0004_0004);
    let mut stored = 0;
    for case in 0..200 {
        let mut w = TestWorld::random(&mut rng);
        let mut slots = gen_slots(&mut rng, 0);
        for s in slots.iter_mut() {
            s.player = unit_id(rng.next() as usize % UNITS);
        }
        let controls: [Control; SLOTS] = std::array::from_fn(|_| gen_control(&mut rng));
        let mut peers = gen_peers(&mut rng);
        let set = rng.next() & 0xffff;
        let mut ram = image.ram.clone();
        w.put(&mut ram);
        put_controls(&mut ram, &controls);
        put_slots(&mut ram, &slots, 0x8fc, 0x90);
        put_peers(&mut ram, &peers);
        with_stubs(&w, |stubs| {
            let mut regs = [0; 8];
            regs[0] = CTL;
            run(0x69b50, regs, &[NET, set], &mut ram, stubs)
        });
        producer::close_controls(&slots, &controls, set, &mut peers, &mut w);
        stored += peers.iter().flatten().filter_map(|p| p.area.as_ref()).filter(|a| a.pending != 0).count();
        assert_areas(case, &mut ram, &peers, true);
    }
    assert!(stored > 50, "the cases forward: {stored}");
}

#[test]
fn the_unpack_matches_the_lifted_one() {
    let Some(image) = Image::get() else { return };
    let mut rng = Rng(0x7a11_c0de_0005_0005);
    for case in 0..300 {
        let mut w = TestWorld::random(&mut rng);
        let mut packed = Forwarded(random_bytes(&mut rng));
        for at in [0x20, 0x24] {
            packed.set_u32(at, [0.0f32, 0.5, -1.0, 2.0][rng.next() as usize % 4].to_bits());
        }
        if rng.next() % 3 == 0 {
            packed.set_u32(0x28, NONE);
        }
        let mut ram = image.ram.clone();
        w.put(&mut ram);
        put(&mut ram, PACKED, &packed.0);
        put(&mut ram, OUT0, &[0xaa; 0x60]);
        let mut regs = [0; 8];
        regs[6] = OUT0;
        regs[7] = PACKED;
        with_stubs(&w, |stubs| run(0x825e0, regs, &[], &mut ram, stubs));
        let want = producer::unpack(&packed, &mut w);
        assert_eq!(bytes_of(&mut ram, OUT0, ENTRY_BYTES), want.0, "case {case}: the unpacked entry");
    }
}

fn gen_candidate(rng: &mut Rng) -> Entry {
    let mut e = Entry::blank();
    let pick = |rng: &mut Rng, good: f32, bad: &[f32]| if rng.next() % 5 == 0 { bad[rng.next() as usize % bad.len()] } else { good };
    let bad = [f32::NAN, f32::INFINITY, -2.0, 2.0, -0.5];
    let v = rng.float(1.0);
    e.set_u32(8, pick(rng, v, &bad).to_bits());
    let v = rng.float(1.0);
    e.set_u32(4, pick(rng, v, &bad).to_bits());
    let v = (rng.next() % 11) as f32 / 10.0;
    e.set_u32(0x14, pick(rng, v, &bad).to_bits());
    let v = rng.float(1.0);
    e.set_u32(0x18, pick(rng, v, &bad).to_bits());
    let v = rng.float(1.0).clamp(-1.0, 1.0);
    e.set_u32(0xc, pick(rng, v, &bad).to_bits());
    let v = rng.float(1.0).clamp(-1.0, 1.0);
    e.set_u32(0x10, pick(rng, v, &bad).to_bits());
    let byte = |rng: &mut Rng| [0xffu8, 0, 1, 2, 3, 4, 0x80][rng.next() as usize % 7];
    e.set_u8(0x20, byte(rng));
    e.set_u8(0x21, byte(rng));
    e.set_u16(0x22, [0xffffu16, 0, 1, 2, 0x8000][rng.next() as usize % 5]);
    e.set_u16(0x24, [0xffffu16, 0, 3, 4, 0x8000][rng.next() as usize % 5]);
    e.set_u8(0x1d, if rng.next() % 6 == 0 { 2 } else { rng.next() as u8 & 1 });
    for at in [0x50, 0x54] {
        e.set_u32(at, [0.0f32, 0.0, 0.5, 1.0, -0.5, 1.5, f32::NAN][rng.next() as usize % 7].to_bits());
    }
    e.set_u8(0x4c, rng.next() as u8 & 1);
    e.set_u32(0x34, if rng.next() % 3 == 0 { NONE } else { rng.next() % 50 });
    e.set_u16(0x28, [0u16, 0, 1, 8, 9, 0xffff][rng.next() as usize % 6]);
    e.set_u32(0x2c, if rng.next() % 3 == 0 { NONE } else { 5 });
    e
}

#[test]
fn the_validity_matches_the_lifted_one() {
    let Some(image) = Image::get() else { return };
    let mut rng = Rng(0x7a11_c0de_0006_0006);
    let (mut yes, mut no) = (0, 0);
    for case in 0..2000 {
        let e = gen_candidate(&mut rng);
        let mut ram = image.ram.clone();
        put(&mut ram, ENT, &e.0);
        let mut regs = [0; 8];
        regs[1] = ENT;
        let cpu = run(0x14d0a0, regs, &[], &mut ram, &mut []);
        let want = producer::valid(&e);
        assert_eq!(cpu.gpr[0] & 0xff != 0, want, "case {case}: validity of {:02x?}", e.0);
        if want { yes += 1 } else { no += 1 }
    }
    assert!(yes > 50 && no > 50, "the cases cover both: {yes} valid, {no} not");
}

#[test]
fn the_reuse_of_the_newest_control_matches_the_lifted_one() {
    let Some(image) = Image::get() else { return };
    let mut rng = Rng(0x7a11_c0de_0007_0007);
    assert_eq!(f32::from_bits(word(&mut image.ram.clone(), 0x4ced44)), producer::REUSE_SECONDS, "the age limit is retail's constant");
    let (mut reused, mut fresh, mut none) = (0, 0, 0);
    for case in 0..400 {
        let mut w = TestWorld::random(&mut rng);
        let mut peers = gen_peers(&mut rng);
        let tick = 1000 + (rng.next() % 500) as i32;
        let time = Time { seconds_per_tick: 1.0 / 30.0, tick };
        let mut req = Request {
            slot: rng.next() % 32,
            kind: (rng.next() % 7) as i32,
            address: [rng.next() as u8 % 3; 6],
            source_kind: (rng.next() % 7) as i32,
            stamp: if rng.next() % 4 == 0 { -1 } else { tick - (rng.next() % 100) as i32 },
            entry: gen_candidate(&mut rng),
        };
        let mut ram = image.ram.clone();
        w.put(&mut ram);
        put_peers(&mut ram, &peers);
        put_u32(&mut ram, TIME, TIME_BLOCK);
        put_u32(&mut ram, TIME_BLOCK + 4, time.seconds_per_tick.to_bits());
        put_u32(&mut ram, TIME_BLOCK + 8, tick as u32);
        put_u32(&mut ram, REQ, req.slot);
        put_u32(&mut ram, REQ + 8, req.kind as u32);
        put(&mut ram, REQ + 0x18, &req.address);
        // `[req + 0x20]` is the network block: its `+8` is the mode, its `+0x40` the peers.
        put_u32(&mut ram, REQ + 0x20, NET);
        put_u32(&mut ram, NET + 8, req.source_kind as u32);
        put_u32(&mut ram, REQ + 0x28, req.stamp as u32);
        put(&mut ram, REQ + 0x2c, &req.entry.0);
        put(&mut ram, OUT0, &[0xaa; 0x60]);
        let cpu = with_stubs(&w, |stubs| run(0x84990, [0; 8], &[REQ, OUT0], &mut ram, stubs));
        let want = producer::newest(&mut req, &mut peers, time, &mut w);
        assert_eq!(cpu.gpr[0] & 0xff != 0, want.is_some(), "case {case}: the verdict");
        if let Some(e) = want {
            assert_eq!(bytes_of(&mut ram, OUT0, ENTRY_BYTES), e.0, "case {case}: the entry");
            if req.stamp == tick { fresh += 1 } else { reused += 1 }
        } else {
            none += 1;
        }
        assert_eq!(word(&mut ram, REQ + 0x28) as i32, req.stamp, "case {case}: the stamp");
        assert_eq!(bytes_of(&mut ram, REQ + 0x2c, ENTRY_BYTES), req.entry.0, "case {case}: the stored entry");
        assert_areas(case, &mut ram, &peers, false);
    }
    assert!(fresh > 5 && reused > 5 && none > 5, "the cases cover each: {fresh} fresh, {reused} reused, {none} none");
}
