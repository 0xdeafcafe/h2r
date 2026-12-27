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
use sim_net::apply::{self, Receiver, Seen};
use sim_net::control::StateRecord;
use sim_net::correction::{Facts, Mode};
use sim_net::producer::{
    self, State, Area, CONTROL_BYTES, Control, ENTRY_BYTES, Entry, Facing, Forwarded, NetSlot, PEERS, Peer, Request, SLOTS, Time, UnitFacts, Units,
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
            put_u32(ram, area + 0x71c, a.states_received);
            for (s, r) in a.states.iter().enumerate() {
                put(ram, area + 0x720 + 0x40 * s as u32, &r.0);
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
    for case in 0..2064 {
        let e = if case < 2000 {
            gen_candidate(&mut rng)
        } else {
            // Orthogonal valid controls. Random candidate fields each
            // invalidate an entry independently, so few reach the end.
            let mut entry = Entry::blank();
            entry.set_u8(0x20, (case % 4) as u8);
            entry.set_u8(0x21, ((case + 1) % 4) as u8);
            entry.set_u32(0x14, ((case - 2000) as f32 / 63.0).to_bits());
            entry.set_u32(0xc, rng.float(1.0).to_bits());
            entry
        };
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
    // The configuration is zero in the image. Run the retail initializer
    // before comparing its age limit and before taking each case's copy.
    let mut defaults = image.ram.clone();
    run(0x678d0, [0; 8], &[], &mut defaults, &mut []);
    assert_eq!(f32::from_bits(word(&mut defaults, 0x4ced44)), producer::REUSE_SECONDS, "the age limit is retail's constant");
    let (mut reused, mut fresh, mut none) = (0, 0, 0);
    for case in 0..424 {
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
        if case >= 400 {
            // No peer, an exactly expired entry, or a fresh peer record.
            // An empty forwarded record must have both weapon slots unset.
            req.kind = 4;
            req.source_kind = 3;
            req.slot = (case - 400) as u32;
            req.entry = Entry::blank();
            req.stamp = tick - if case % 3 == 0 { 60 } else { 59 };
            peers = std::array::from_fn(|_| None);
            if case % 3 == 1 {
                let mut area = Area { received: 1 << req.slot, ..Area::default() };
                area.records[req.slot as usize].0[0x12..0x18].fill(0xff);
                peers[0] = Some(Peer { kind: 1, address: req.address, area: Some(area) });
            }
        }
        let mut ram = defaults.clone();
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

const REC: u32 = 0x0067_0000;
const SCENE_OBJECTS: usize = 6;

/// What `0x82980` reads of an object, per object of the scene.
#[derive(Clone, Copy)]
struct SceneObject {
    kind: u8,
    player: u32,
    flag_byte: u8,
    driver: u32,
    parent: u32,
}

/// The objects and the entity table the apply gate reads, on both sides.
struct Scene {
    objects: [SceneObject; SCENE_OBJECTS],
    /// The object each of 16 entity ids names.
    ties: [u32; 16],
}

impl Scene {
    fn random(rng: &mut Rng) -> Self {
        let pick = |rng: &mut Rng, none_in: u32| if rng.next() % none_in == 0 { NONE } else { unit_id(rng.next() as usize % SCENE_OBJECTS) };
        Self {
            objects: std::array::from_fn(|_| SceneObject {
                kind: [0u8, 1, 1, 2, 5][rng.next() as usize % 5],
                player: rng.next() % 3,
                flag_byte: if rng.next() % 3 == 0 { 4 } else { 0 },
                driver: pick(rng, 3),
                parent: pick(rng, 6),
            }),
            ties: std::array::from_fn(|_| pick(rng, 4)),
        }
    }

    fn put(&self, ram: &mut FlatMemory) {
        put_u32(ram, 0x4e0300, WORLD_HDR);
        put_u32(ram, WORLD_HDR + 0x44, OBJ_TABLE);
        for (i, o) in self.objects.iter().enumerate() {
            let object = OBJECTS + 0x400 * i as u32;
            put_u32(ram, OBJ_TABLE + 8 + 12 * i as u32, object);
            put(ram, object + 0xaa, &[o.kind]);
            put_u32(ram, object + 0x13c, o.player);
            put(ram, object + 0x10a, &[o.flag_byte]);
            put_u32(ram, object + 0x248, o.driver);
            put_u32(ram, object + 0x14, o.parent);
        }
    }
}

impl Receiver for Scene {
    fn tied(&mut self, handle: u32) -> u32 {
        self.ties[(handle & 15) as usize]
    }
    fn seen(&self, object: u32) -> Option<Seen> {
        let o = self.objects.get((object & 0xffff) as usize)?;
        Some(Seen { kind: o.kind, player: o.player, flag: o.flag_byte >> 2 & 1 != 0, driver: o.driver, parent: o.parent })
    }
    fn facts(&self, _: u32, _: [f32; 3]) -> Facts {
        unreachable!("the gate is compared here, not the decision")
    }
    fn blocked(&mut self, _: u32) -> bool {
        unreachable!("the gate is compared here, not the decision")
    }
    fn apply(&mut self, _: u32, _: Mode, _: &StateRecord) {
        unreachable!("the gate is compared here, not the applier")
    }
}

#[test]
fn the_state_apply_gate_matches_the_lifted_one() {
    let Some(image) = Image::get() else { return };
    let mut rng = Rng(0x7a11_c0de_0009_0009);
    let (mut passed, mut refused) = (0, 0);
    for case in 0..848 {
        let mut scene = Scene::random(&mut rng);
        let id = rng.next() % 16;
        let player = rng.next() % 3;
        if case >= 800 {
            // A root unit controlled directly or through its driver.
            scene.ties[id as usize] = unit_id(0);
            scene.objects[0].kind = (case % 2) as u8;
            scene.objects[0].player = player;
            scene.objects[0].parent = NONE;
            scene.objects[0].flag_byte = if case % 2 == 0 { 0 } else { 4 };
            scene.objects[0].driver = unit_id(1);
            scene.objects[1].player = player;
        }
        let mut ram = image.ram.clone();
        scene.put(&mut ram);
        let mut bytes = [0u8; 0x40];
        bytes[..4].copy_from_slice(&id.to_le_bytes());
        put(&mut ram, REC, &bytes);
        let ties = scene.ties;
        let mut called: Option<u32> = None;
        let mut applied: Option<(u32, u32)> = None;
        {
            let mut tied = |cpu: &mut Cpu, ram: &mut FlatMemory| {
                cpu.gpr[0] = ties[(cpu.gpr[1] & 15) as usize];
                ret(cpu, ram, 0);
            };
            // `0xa9f70(object, pass, position)`: answers the mode 2.
            let mut decide = |cpu: &mut Cpu, ram: &mut FlatMemory| {
                called = Some(word(ram, cpu.gpr[4] + 4));
                cpu.gpr[0] = 2;
                ret(cpu, ram, 0xc);
            };
            // `0xaa260(eax = mode, edx = object)`.
            let mut apply_stub = |cpu: &mut Cpu, ram: &mut FlatMemory| {
                applied = Some((cpu.gpr[0], cpu.gpr[2]));
                ret(cpu, ram, 0x14);
            };
            let mut regs = [0; 8];
            regs[0] = REC;
            regs[1] = player;
            run(0x82980, regs, &[], &mut ram, &mut [(0xa58d0, &mut tied), (0xa9f70, &mut decide), (0xaa260, &mut apply_stub)]);
        }
        let record = StateRecord { id, ..StateRecord::default() };
        let want = apply::gate(&record, player, &mut scene);
        assert_eq!(called, want, "case {case}: the object the decision is asked for");
        assert_eq!(applied, want.map(|o| (2, o)), "case {case}: the applier's mode and object");
        if want.is_some() { passed += 1 } else { refused += 1 }
    }
    assert!(passed > 40 && refused > 40, "the cases cover both: {passed} passed, {refused} refused");
}

/// A state record the validator `0xab9f0` accepts, or noise.
fn gen_state_bytes(rng: &mut Rng) -> State {
    if rng.next() % 4 == 0 {
        return State(random_bytes(rng));
    }
    let mut s = State::default();
    s.set_u32(0, rng.next() % 16);
    for at in [4, 8, 0xc, 0x28, 0x2c, 0x30, 0x34, 0x38, 0x3c] {
        s.set_u32(at, (rng.float(20.0)).to_bits());
    }
    // Forward along x, up along y: unit and perpendicular.
    s.set_u32(0x10, 1.0f32.to_bits());
    s.set_u32(0x20, 1.0f32.to_bits());
    s
}

#[test]
fn the_state_loop_of_the_local_controls_matches_the_lifted_one() {
    let Some(image) = Image::get() else { return };
    let mut rng = Rng(0x7a11_c0de_000a_000a);
    let (mut applied_total, mut skipped) = (0, 0);
    for case in 0..300 {
        let mut peers = gen_peers(&mut rng);
        for p in peers.iter_mut().flatten() {
            if let Some(a) = p.area.as_mut() {
                a.states_received = rng.next();
                for s in a.states.iter_mut() {
                    *s = gen_state_bytes(&mut rng);
                }
            }
        }
        let spread = rng.next() % 2;
        let slots = gen_slots(&mut rng, spread);
        let kinds: [u32; SLOTS] = std::array::from_fn(|_| [4, 4, 4, 5, 2][rng.next() as usize % 5]);
        let mut ram = image.ram.clone();
        put_peers(&mut ram, &peers);
        put_slots(&mut ram, &slots, 0x7c, 0x88);
        for (i, &kind) in kinds.iter().enumerate() {
            put_u32(&mut ram, NET + 0x7c + 0x88 * i as u32 + 8, kind);
            put_u32(&mut ram, NET + 0x7c + 0x88 * i as u32 + 0x20, NET);
            // The controls' slots are all unused.
            put_u32(&mut ram, NET + 0x8fc + 0x90 * i as u32, NONE);
        }
        let mut want_peers = peers.clone();
        let mut got: Vec<(Vec<u8>, u32)> = Vec::new();
        {
            // The first loop's `0x84990` answers no control.
            let mut newest = |cpu: &mut Cpu, ram: &mut FlatMemory| {
                cpu.gpr[0] = 0;
                ret(cpu, ram, 8);
            };
            let mut apply_stub = |cpu: &mut Cpu, ram: &mut FlatMemory| {
                got.push((bytes_of(ram, cpu.gpr[0], 0x40), cpu.gpr[1]));
                ret(cpu, ram, 0);
            };
            run(0x69110, [0; 8], &[NET, OUT0], &mut ram, &mut [(0x84990, &mut newest), (0x82980, &mut apply_stub)]);
        }
        let mut want: Vec<(Vec<u8>, u32)> = Vec::new();
        let count = apply::apply_states(&slots, &kinds, &mut want_peers, &mut |r, player| {
            // The record back to its bytes: the decode is lossless for the finite ones the validator lets through.
            let mut b = Vec::new();
            b.extend_from_slice(&r.id.to_le_bytes());
            for v in [r.position, r.forward, r.up, r.velocity, r.angular] {
                for c in v {
                    b.extend_from_slice(&c.to_bits().to_le_bytes());
                }
            }
            want.push((b, player));
            true
        });
        assert_eq!(got, want, "case {case}: the records applied, in order, with their players");
        assert_eq!(count as usize, want.len());
        for (i, p) in peers.iter().enumerate() {
            let Some(Peer { area: Some(_), .. }) = p else { continue };
            let at = AREAS + 0x1000 * i as u32;
            let a = want_peers[i].as_ref().and_then(|p| p.area.as_ref()).expect("the area stays");
            assert_eq!(word(&mut ram, at + 0x71c), a.states_received, "case {case} peer {i}: the state mask after the taking");
        }
        applied_total += want.len();
        skipped += usize::from(want.is_empty());
    }
    assert!(applied_total > 100 && skipped < 100, "the cases apply: {applied_total} records, {skipped} empty cases");
}

// ---- the World's answers to the producer: WorldUnits against 0x82d20 and 0x1a1d55 ----
//
// One forest of objects, the same bytes in the image's RAM and in an
// `ObjectTable`: parents, children, siblings, `+0x24c` chains and slot
// weapons; four weapon definitions with records and magazines; the session
// table's flag bytes and the network mode; the moving test's thresholds.

use crate::net_world::{MovingScales, TriggerRecord, UnitEnv, WeaponShape, WorldUnits};
use sim_objects::{ObjectRecord, ObjectTable};
use sim_players::PlayersState;
use std::collections::HashMap;

const FOREST: usize = 24;
const U_BASE: u32 = 0x0068_0000;
const U_HDR: u32 = U_BASE;
const U_DATA: u32 = U_BASE + 0x1000;
const U_BODIES: u32 = U_BASE + 0x2000;
const U_TAG_TABLE: u32 = U_BASE + 0x1_0000;
const U_DEFS: u32 = U_BASE + 0x1_1000;
const U_RECORDS: u32 = U_BASE + 0x1_2000;
const U_MAGAZINES: u32 = U_BASE + 0x1_3000;
const U_SESSION_TABLE: u32 = U_BASE + 0x2_0000;
const U_PEER_SESSION: u32 = U_BASE + 0x2_3000;
const U_NET: u32 = U_BASE + 0x2_4000;
const U_SRC: u32 = U_BASE + 0x2_5000;
const U_MOVING: u32 = U_BASE + 0x2_6000;
const U_OUT: u32 = U_BASE + 0x2_7000;
const BODY: usize = 0x400;
const NETWORK_AT: u32 = 0x004c_f77c;
const OBJECTS_AT: u32 = 0x004e_0300;
const TAGS_AT: u32 = 0x004e_3b44;
const MOVING_A: u32 = 0x004e_034c;
const MOVING_B: u32 = 0x0051_0c94;

fn small(rng: &mut Rng) -> f32 {
    match rng.next() % 10 {
        0 => 0.0,
        1 => f32::NAN,
        _ => (rng.next() % 2001) as f32 / 100.0 - 10.0,
    }
}

/// A byte that is often one of the flag values the code tests.
fn flaggy(rng: &mut Rng) -> u8 {
    match rng.next() % 6 {
        0 => 0x80,
        1 => 0xa0,
        2 => 1,
        3 => 2,
        4 => 0,
        _ => rng.next() as u8,
    }
}

fn set32(v: &mut [u8], at: usize, x: u32) {
    v[at..at + 4].copy_from_slice(&x.to_le_bytes());
}

struct Forest {
    raws: Vec<u32>,
    bodies: Vec<Vec<u8>>,
    kinds: Vec<u8>,
    env: ForestEnv,
    /// The two thresholds the lifted code reads: the carrying one before its scale, and the other.
    thresholds: (f32, f32),
}

struct ForestEnv {
    shapes: Vec<WeaponShape>,
    session: Vec<u8>,
    mode: u32,
    scales: MovingScales,
}

impl UnitEnv for ForestEnv {
    fn weapon_shape(&self, definition: u32) -> Option<WeaponShape> {
        Some(self.shapes[(definition & 0xffff) as usize % 4].clone())
    }
    fn rigid_velocity(&self, _: u32) -> Option<[f32; 3]> {
        unreachable!("the forest has no rigid bodies")
    }
    fn moving_scales(&self) -> MovingScales {
        self.scales
    }
    fn row_flags(&self, entity: u32) -> u8 {
        self.session[((entity & 0x3ff) * 8 + 0x44) as usize]
    }
    fn network_mode(&self) -> u32 {
        self.mode
    }
}

/// The objects as an `ObjectTable` again, from the bodies a case started with.
fn rebuild(f: &Forest) -> ObjectTable {
    let mut table = ObjectTable::default();
    for i in 0..FOREST {
        let h = table.alloc(ObjectRecord::with_core(0, f.kinds[i], BODY as u16)).expect("room");
        assert_eq!(h.raw(), f.raws[i], "the table gives its handles in the same order");
        let mut rec = ObjectRecord::with_core(0, f.kinds[i], BODY as u16);
        rec.body = f.bodies[i].clone();
        *table.get_mut(h).expect("live") = rec;
    }
    table
}

impl Forest {
    fn random(rng: &mut Rng, image: &mut FlatMemory) -> Self {
        let mut table = ObjectTable::default();
        let kinds: Vec<u8> = (0..FOREST).map(|_| (rng.next() % 4) as u8).collect();
        let raws: Vec<u32> = (0..FOREST).map(|_| table.alloc(ObjectRecord::with_core(0, 0, BODY as u16)).expect("room").raw()).collect();
        let pick = |rng: &mut Rng| if rng.next() % 4 == 0 { NONE } else { raws[rng.next() as usize % FOREST] };
        let parent: Vec<u32> = (0..FOREST).map(|i| if i > 0 && rng.next() % 3 != 0 { raws[rng.next() as usize % i] } else { NONE }).collect();
        let mut child = [NONE; FOREST];
        let mut sibling = [NONE; FOREST];
        let mut last = [NONE; FOREST];
        for i in 0..FOREST {
            if parent[i] == NONE {
                continue;
            }
            let p = (parent[i] & 0xffff) as usize;
            if child[p] == NONE {
                child[p] = raws[i];
            } else {
                sibling[(last[p] & 0xffff) as usize] = raws[i];
            }
            last[p] = raws[i];
        }
        let mut bodies = Vec::new();
        for i in 0..FOREST {
            let mut v: Vec<u8> = (0..BODY).map(|_| flaggy(rng)).collect();
            set32(&mut v, 0, rng.next() % 4);
            set32(&mut v, 0xc, sibling[i]);
            set32(&mut v, 0x10, child[i]);
            set32(&mut v, 0x14, parent[i]);
            v[0xaa] = kinds[i];
            set32(&mut v, 0xb4, NONE);
            for k in 0..3 {
                set32(&mut v, 0x88 + 4 * k, small(rng).to_bits());
            }
            v[0xc1] = (rng.next() % 2) as u8;
            let tied = rng.next();
            set32(&mut v, 0xd4, if rng.next() % 3 == 0 { NONE } else { tied });
            set32(&mut v, 0x13c, if rng.next() % 2 == 0 { NONE } else { 1 });
            v[0x212] = [0xff, 0, 1, 2, 3][rng.next() as usize % 5];
            v[0x213] = [0xff, 0, 1, 2, 3][rng.next() as usize % 5];
            for k in 0..4 {
                let h = pick(rng);
                set32(&mut v, 0x218 + 4 * k, h);
            }
            let link = if i == 0 || rng.next() % 3 == 0 { NONE } else { raws[rng.next() as usize % i.min(8)] };
            set32(&mut v, 0x24c, link);
            bodies.push(v);
        }
        // The weapon definitions: records (a magazine index at +8, a kind at
        // +0xc) and magazines (a word at +0x34, five entries so the highest
        // index the records name is inside the table).
        let shapes = (0..4)
            .map(|_| {
                let records = rng.next() % 4;
                let states = rng.next() % 5;
                WeaponShape {
                    records: (0..records).map(|_| TriggerRecord { index: (rng.next() % 6) as i16 - 1, kind: (rng.next() % 4) as i16 }).collect(),
                    states: states as i32,
                    magazines: (0..5).map(|k| if k < 4 { (rng.next() % 3) as u16 } else { 0 }).collect(),
                }
            })
            .collect();
        let session: Vec<u8> = (0..0x2100).map(|_| rng.next() as u8).collect();
        let mode = [2u32, 3, 4, 4, 5][rng.next() as usize % 5];
        let thresholds = (small(rng), small(rng));
        let scale_threshold = f32::from_bits(word(image, 0x45e1f0));
        let scale_z = f32::from_bits(word(image, 0x45e1f4));
        let scales = MovingScales { carrying: thresholds.0 * scale_threshold, other: thresholds.1, z: scale_z };
        Self { raws, bodies, kinds, env: ForestEnv { shapes, session, mode, scales }, thresholds }
    }

    fn put(&self, ram: &mut FlatMemory) {
        let mut header = vec![0u8; 0x100];
        set32(&mut header, 0x24, 12);
        set32(&mut header, 0x38, FOREST as u32);
        set32(&mut header, 0x44, U_DATA);
        put(ram, U_HDR, &header);
        put_u32(ram, OBJECTS_AT, U_HDR);
        let mut data = Vec::new();
        for i in 0..FOREST {
            let mut d = [0u8; 12];
            d[0..2].copy_from_slice(&((self.raws[i] >> 16) as u16).to_le_bytes());
            d[3] = self.kinds[i];
            d[8..12].copy_from_slice(&(U_BODIES + (BODY * i) as u32).to_le_bytes());
            data.extend_from_slice(&d);
        }
        put(ram, U_DATA, &data);
        for (i, body) in self.bodies.iter().enumerate() {
            put(ram, U_BODIES + (BODY * i) as u32, body);
        }
        put(ram, U_TAG_TABLE, &[0u8; 0x40]);
        put_u32(ram, TAGS_AT, U_TAG_TABLE);
        for (t, shape) in self.env.shapes.iter().enumerate() {
            let t = t as u32;
            let mut def = vec![0u8; 0x400];
            set32(&mut def, 0x2c8, shape.records.len() as u32);
            set32(&mut def, 0x2cc, U_RECORDS + 0x100 * t);
            set32(&mut def, 0x2d0, shape.states as u32);
            set32(&mut def, 0x2d4, U_MAGAZINES + 0x400 * t);
            put(ram, U_DEFS + 0x400 * t, &def);
            put_u32(ram, U_TAG_TABLE + 16 * t + 8, U_DEFS + 0x400 * t);
            let mut recs = vec![0u8; 0x100];
            for (r, rec) in shape.records.iter().enumerate() {
                recs[0x40 * r + 8..0x40 * r + 10].copy_from_slice(&rec.index.to_le_bytes());
                recs[0x40 * r + 0xc..0x40 * r + 0xe].copy_from_slice(&rec.kind.to_le_bytes());
            }
            put(ram, U_RECORDS + 0x100 * t, &recs);
            let mut mags = vec![0u8; 0x400];
            for (k, word) in shape.magazines.iter().enumerate() {
                mags[0xec * k + 0x34..0xec * k + 0x36].copy_from_slice(&word.to_le_bytes());
            }
            put(ram, U_MAGAZINES + 0x400 * t, &mags);
        }
        let mut net = vec![0u8; 0x100];
        set32(&mut net, 4, U_PEER_SESSION);
        set32(&mut net, 8, self.env.mode);
        put(ram, U_NET, &net);
        put_u32(ram, NETWORK_AT, U_NET);
        let mut session = vec![0u8; 0x2100];
        set32(&mut session, 0x20a4, U_SESSION_TABLE);
        put(ram, U_PEER_SESSION, &session);
        put(ram, U_SESSION_TABLE, &self.env.session);
        put(ram, U_MOVING, &[0u8; 0x400]);
        put_u32(ram, MOVING_A, U_MOVING);
        put_u32(ram, U_MOVING + 0x134, U_MOVING + 0x100);
        put_u32(ram, U_MOVING + 0x100 + 0x3c, self.thresholds.0.to_bits());
        put_u32(ram, MOVING_B, U_MOVING + 0x200);
        put_u32(ram, U_MOVING + 0x200 + 0x294, self.thresholds.1.to_bits());
    }
}

#[test]
fn the_worlds_unit_answers_match_the_lifted_ones() {
    let Some(image) = Image::get() else { return };
    let mut rng = Rng(0x7a11_c0de_000b_000b);
    let (mut flagged, mut triggered, mut moved, mut still) = (0, 0, 0, 0);
    let (players, map) = (PlayersState::default(), HashMap::new());
    for case in 0..121 {
        let mut f = Forest::random(&mut rng, &mut image.ram.clone());
        if case == 120 {
            // One equipped unit, one loaded magazine and a live entity.
            // These predicates together are rare in the random forest.
            f.env.mode = 4;
            f.env.session[0x44 + 8 * 77] |= 4;
            f.env.shapes[0] = WeaponShape {
                records: vec![TriggerRecord { index: 0, kind: 1 }],
                states: 1,
                magazines: vec![1],
            };
            f.bodies[0][0x212..0x214].copy_from_slice(&[0, 0xff]);
            set32(&mut f.bodies[0], 0x218, f.raws[1]);
            set32(&mut f.bodies[0], 0xd4, 77);
            set32(&mut f.bodies[1], 0, 0);
            f.bodies[1][0x20c + 4] |= 0x20;
        }
        for k in 0..8 {
            let unit = if k == 0 { NONE } else if case == 120 { f.raws[0] } else { f.raws[rng.next() as usize % FOREST] };
            // The tail's input: a handle, a word and two timers.
            let mut src = [0u8; 0x28];
            let handle = if rng.next() % 4 == 0 { rng.next() } else { f.raws[rng.next() as usize % FOREST] };
            set32(&mut src, 0, handle);
            set32(&mut src, 4, rng.next());
            for at in [0x1c, 0x20] {
                set32(&mut src, at, [0.0f32, 0.5, -1.0, 2.0][rng.next() as usize % 4].to_bits());
            }
            if case == 120 {
                set32(&mut src, 0, unit);
                set32(&mut src, 0x1c, (k as f32 / 8.0).to_bits());
            }
            let mut ram = image.ram.clone();
            f.put(&mut ram);
            put(&mut ram, U_SRC, &src);
            put(&mut ram, U_OUT, &[0xaa; 0x40]);
            let mut regs = [0; 8];
            regs[0] = unit;
            run(0x82d20, regs, &[U_SRC, U_OUT], &mut ram, &mut []);
            let mut out = Forwarded([0xaa; 0x34]);
            let mut table = rebuild(&f);
            WorldUnits { objects: &mut table, players: &players, by_entity: &map, env: &f.env }.tail(unit, &src, &mut out);
            assert_eq!(bytes_of(&mut ram, U_OUT, 0x34), out.0, "case {case}.{k}: the forwarded record's tail");
            for i in 0..FOREST {
                let want = bytes_of(&mut ram, U_BODIES + (BODY * i) as u32, BODY);
                let got = &table.at_slot_of(f.raws[i]).expect("live").1.body;
                assert_eq!(got, &want, "case {case}.{k}: the body of object {i} (a weapon's taken flag)");
            }
            flagged += usize::from(out.0[0x30] != 0 || out.0[0x31] != 0);
            triggered += usize::from(out.u32(0x28) != NONE);
        }
        for &unit in &f.raws {
            let mut ram = image.ram.clone();
            f.put(&mut ram);
            let cpu = run(0x1a1d55, [0; 8], &[unit], &mut ram, &mut []);
            let mut table = rebuild(&f);
            let ours = WorldUnits { objects: &mut table, players: &players, by_entity: &map, env: &f.env }.moving(unit);
            assert_eq!(cpu.gpr[0] & 0xff != 0, ours, "case {case}: unit {unit:#x} moving");
            if ours {
                moved += 1;
            } else {
                still += 1;
            }
        }
    }
    assert!(flagged > 20 && triggered > 5 && moved > 100 && still > 100, "the cases cover it: {flagged} flagged, {triggered} triggered, {moved} moving, {still} still");
}
