//! The safety queries of the checkpoint policy that are Rust
//! (`engine::game_seam::queries`) against their lifted bodies: `0xfa9a0`,
//! `0x10ca00`, `0xcc170` and `0x14deb0` run on the IR interpreter over the
//! image's RAM with a seeded objects pool and players array (the object
//! iterator `0xbaeb0` runs lifted too), and the Rust query runs over the
//! same pools held as tables. Each answers `al` (blocks or not) and writes
//! the handle that blocks into the word it is told; both must agree.
//!
//! Needs the user's XBE (`lifted::image`); skipped without it.
#![cfg(feature = "differential")]

use lifted::Code;
use engine::game_seam::queries;
use engine::game_seam::save::QUERIES;
use ir::interp::{Cpu, FlatMemory, Flow};
use sim_objects::{ObjectRecord, ObjectTable};
use sim_players::{Player, PlayersState};

const RAM: usize = 8 << 20;
const STACK: u32 = 0x007f_0000;
const EXIT: u32 = 0xffff_fffc;

/// The objects' array pointer and the players' (`guest_layout::global`).
const OBJECTS: u32 = 0x004e_0300;
const PLAYERS: u32 = 0x004e_8c24;

/// Where the seeded structures live.
const OBJECT_ARRAY: u32 = 0x0060_0000;
const OBJECT_ROWS: u32 = 0x0060_1000;
const OBJECT_BITS: u32 = 0x0060_0800;
const BODIES: u32 = 0x0061_0000;
const BODY_SIZE: u32 = 0x400;
const PLAYER_ARRAY: u32 = 0x0062_0000;
const PLAYER_BITS: u32 = 0x0062_0800;
const PLAYER_ROWS: u32 = 0x0063_0000;
const PLAYER_SIZE: u32 = 0x21c;
/// The out word, which the queries write only when they block.
const OUT: u32 = 0x0064_0000;
const UNTOUCHED: u32 = 0xdead_beef;

struct Rng(u32);

impl Rng {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }
    fn below(&mut self, n: u32) -> u32 {
        self.next() % n
    }
}

fn image_ram() -> Option<FlatMemory> {
    let image = lifted::image::Image::get()?;
    let mut mem = image.ram.clone();
    mem.bytes.truncate(RAM);
    Some(mem)
}

fn put(mem: &mut FlatMemory, at: u32, bytes: &[u8]) {
    assert!(mem.load(at, bytes), "{at:#x}");
}

fn put_u16(mem: &mut FlatMemory, at: u32, v: u16) {
    put(mem, at, &v.to_le_bytes());
}

fn put_u32(mem: &mut FlatMemory, at: u32, v: u32) {
    put(mem, at, &v.to_le_bytes());
}

/// The lifted query at `entry`, told [`OUT`], run to its return: `eax`.
fn lifted(entry: u32, mem: &mut FlatMemory) -> u32 {
    let image = lifted::image::Image::get().expect("image");
    let mut code = image.original();
    code.prime(entry);
    assert!(mem.load(STACK, &EXIT.to_le_bytes()));
    assert!(mem.load(STACK + 4, &OUT.to_le_bytes()));
    let mut cpu = Cpu { gpr: [0, 0, 0, 0, STACK, 0, 0, 0], eip: entry, eflags: 0x2, mxcsr: 0x1f80, ..Default::default() };
    cpu.x87.control = 0x027f;
    for _ in 0..5_000_000 {
        match lifted::code::step(&mut code, &mut cpu, mem).unwrap_or_else(|e| panic!("{e}")) {
            Flow::Return { target } if target == EXIT => return cpu.gpr[0],
            _ => {}
        }
        if cpu.eip == EXIT {
            return cpu.gpr[0];
        }
    }
    panic!("{entry:#x} did not return");
}

/// One object of the seed: the table's record and the guest's bytes for it.
struct Seed {
    table: ObjectTable,
    mem: FlatMemory,
    /// The handles of the live slots.
    live: Vec<u32>,
}

/// A body of [`BODY_SIZE`] bytes whose block offsets are in range, and whose
/// words are, by turns, zero, set, or random: the branches of the queries.
fn body(r: &mut Rng) -> Vec<u8> {
    let mut b = vec![0u8; BODY_SIZE as usize];
    if r.below(3) != 0 {
        for byte in &mut b[0x100..] {
            *byte = if r.below(2) == 0 { 0 } else { r.next() as u8 };
        }
    }
    let put16 = |b: &mut [u8], at: usize, v: u16| b[at..at + 2].copy_from_slice(&v.to_le_bytes());
    let put32 = |b: &mut [u8], at: usize, v: u32| b[at..at + 4].copy_from_slice(&v.to_le_bytes());
    let block = [0x370u16, 0x380][r.below(2) as usize];
    put16(&mut b, 0x12a, block);
    put16(&mut b, 0x346, 0x3c0);
    put16(&mut b, 0x33e, 0x3e0);
    // The projectile word: zero, positive or negative.
    put16(&mut b, 0x12e, [0, 1, 0x7fff, 0x8000, 0xffff][r.below(5) as usize]);
    // The animation block: its words in use or "none", and the kinds that
    // look at the fire block.
    let block = usize::from(block);
    for at in [0x68, 0] {
        put32(&mut b, block + at, if r.below(4) == 0 { u32::MAX } else { r.below(3) });
    }
    put16(&mut b, block + 6, if r.below(4) == 0 { 0xffff } else { 0 });
    put32(&mut b, block + 0x7c, [0x0c00_0043, 0x0d00_0042, 0, r.next()][r.below(4) as usize]);
    // The state block's word and the damage flags.
    put32(&mut b, 0x3c4, [0, 1 << 22, 1 << 26, 1 << 27, 0, r.next()][r.below(6) as usize]);
    let damage = u16::from_le_bytes([b[0x10a], b[0x10b]]);
    put16(&mut b, 0x10a, if r.below(2) == 0 { damage & !8 } else { damage | 8 });
    b
}

/// A pool of up to 24 seeded objects with holes, in the table and in the
/// guest.
fn seeded(r: &mut Rng, mut mem: FlatMemory) -> Seed {
    let mut table = ObjectTable::default();
    let count = r.below(25);
    let mut handles = Vec::new();
    let mut bodies = Vec::new();
    for slot in 0..count {
        let flags = [0u8, 1, 1, 3, 0x41, 5][r.below(6) as usize];
        let kind = r.below(9) as u8;
        let bytes = body(r);
        let record = ObjectRecord {
            flags,
            kind,
            cluster: 0,
            body_size: BODY_SIZE as u16,
            body_addr: BODIES + slot * BODY_SIZE,
            body: bytes.clone(),
        };
        handles.push(table.alloc(record).expect("room"));
        bodies.push(bytes);
    }
    // Holes: a deleted slot has no salt and no bit.
    let mut live = Vec::new();
    let mut high = 0;
    for (slot, h) in handles.iter().enumerate() {
        if r.below(5) == 0 {
            table.delete(*h).expect("a live slot");
        } else {
            live.push(h.raw());
            high = slot as u32 + 1;
        }
    }
    put_u32(&mut mem, OBJECTS, OBJECT_ARRAY);
    for (o, v) in [(0x20, 2048), (0x24, 12), (0x38, high), (0x3c, live.len() as u32), (0x44, OBJECT_ROWS), (0x48, OBJECT_BITS)] {
        put_u32(&mut mem, OBJECT_ARRAY + o, v);
    }
    put(&mut mem, OBJECT_BITS, &[0u8; 8]);
    for (slot, h) in handles.iter().enumerate() {
        let row = OBJECT_ROWS + 12 * slot as u32;
        let slot = slot as u32;
        put(&mut mem, row, &[0u8; 12]);
        let Some(o) = table.get(*h) else { continue };
        put_u16(&mut mem, row, (h.raw() >> 16) as u16);
        put(&mut mem, row + 2, &[o.flags, o.kind]);
        put_u16(&mut mem, row + 6, BODY_SIZE as u16);
        put_u32(&mut mem, row + 8, BODIES + slot * BODY_SIZE);
        put(&mut mem, BODIES + slot * BODY_SIZE, &bodies[slot as usize]);
        let word = OBJECT_BITS + 4 * (slot >> 5);
        let bits = mem.read_u32(word).unwrap() | 1 << (slot & 31);
        put_u32(&mut mem, word, bits);
    }
    Seed { table, mem, live }
}

/// The Rust answer as the lifted one gives it: `al` and the out word.
fn ours(found: Option<u32>) -> (u32, u32) {
    found.map_or((0, UNTOUCHED), |handle| (1, handle))
}

fn run(entry: u32, seed: &mut Seed) -> (u32, u32) {
    put_u32(&mut seed.mem, OUT, UNTOUCHED);
    let eax = lifted(entry, &mut seed.mem);
    (eax & 0xff, seed.mem.read_u32(OUT).unwrap())
}

#[test]
fn the_object_queries_match_lifted() {
    let Some(ram) = image_ram() else { return };
    for s in 1..=300u32 {
        let mut r = Rng(s.wrapping_mul(2_654_435_761) | 1);
        let mut seed = seeded(&mut r, ram.clone());
        let why = format!("seed {s}, {} live objects", seed.live.len());
        let table = std::mem::take(&mut seed.table);
        for (query, n, rust) in [
            (QUERIES[0], 0, queries::objects(&table)),
            (QUERIES[1], 1, queries::projectiles(&table)),
            (QUERIES[3], 3, queries::units(&table)),
        ] {
            assert_eq!(run(query, &mut seed), ours(rust), "{why}: query {n} ({query:#x})");
        }
    }
}

/// `0x14deb0`: the players' units. A unit is a live object's handle or none.
#[test]
fn the_players_unit_query_matches_lifted() {
    let Some(ram) = image_ram() else { return };
    for s in 1..=300u32 {
        let mut r = Rng(s.wrapping_mul(40_503) | 1);
        let mut seed = seeded(&mut r, ram.clone());
        let why = format!("seed {s}, {} live objects", seed.live.len());
        let mut players = PlayersState::default();
        let count = r.below(7);
        let mut handles = Vec::new();
        for _ in 0..count {
            let mut p = Player::default();
            let unit = if seed.live.is_empty() || r.below(3) == 0 { u32::MAX } else { seed.live[r.below(seed.live.len() as u32) as usize] };
            p.set_u32(0x2c, unit);
            handles.push(players.players.alloc(p).expect("room"));
        }
        let mut high = 0;
        let mut bits = 0u32;
        let mut rows = Vec::new();
        for (slot, h) in handles.iter().enumerate() {
            if r.below(4) == 0 {
                players.players.free(*h).expect("a live slot");
            } else {
                high = slot as u32 + 1;
                bits |= 1 << slot;
            }
            rows.push(players.players.get(*h).map(|p| p.u32_at(0x2c)));
        }
        put_u32(&mut seed.mem, PLAYERS, PLAYER_ARRAY);
        for (o, v) in [(0x24, PLAYER_SIZE), (0x38, high), (0x44, PLAYER_ROWS), (0x48, PLAYER_BITS)] {
            put_u32(&mut seed.mem, PLAYER_ARRAY + o, v);
        }
        put_u32(&mut seed.mem, PLAYER_BITS, bits);
        for (slot, unit) in rows.iter().enumerate() {
            let row = PLAYER_ROWS + PLAYER_SIZE * slot as u32;
            put(&mut seed.mem, row, &vec![0u8; PLAYER_SIZE as usize]);
            put_u32(&mut seed.mem, row + 0x2c, unit.unwrap_or(u32::MAX));
        }
        let got = run(QUERIES[5], &mut seed);
        assert_eq!(got, ours(queries::unit_flagged(&players, &seed.table)), "{why}: query 5 (0x14deb0), {count} players");
    }
}
