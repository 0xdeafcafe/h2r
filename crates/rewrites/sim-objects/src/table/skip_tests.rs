//! The dirty-slot scatter ([`ObjectTable::scatter_slots_at`]) against the
//! form that stored every byte of every slot it was given (kept here as
//! [`reference_scatter`]): over the same runs of Rust writes, lifted
//! writes to the arena, reads, deletes, allocations and reverts, the two
//! leave the same arena bytes and the same table after every step
//! (docs/rewrites/sim-objects/sim-rewrite-objects.md, "Reading the guest
//! again").

use super::*;
use crate::synth::{self, Pool as Synth};
use guest_layout::object::header;
use guest_layout::testing::Logged;
use guest_layout::{Datum, FlatRam, Object, ObjectType};

/// The scatter as it stood before it skipped unchanged stores: every
/// header, bitmap word and body of `slots` stored, the body merged word by
/// word against the body read.
fn reference_scatter<M: MemMut + ?Sized>(t: &ObjectTable, m: &mut M, slots: &[u16]) -> Result<(), Fault> {
    let Some(addr) = guest_layout::global::OBJECTS.pointer(&*m)? else {
        return Ok(());
    };
    let (data, bitmap, capacity) = {
        let head = ArrayHead::read(&*m, addr);
        (head.get(DatumArray::DATA)?, head.get(DatumArray::BITMAP)?, head.get(DatumArray::MAXIMUM_COUNT)?.max(0) as u32)
    };
    let image = t.array_image(data, bitmap);
    m.write_fields(addr, &image, &ALLOCATION_STATE)?;
    for &slot in slots {
        if u32::from(slot) >= capacity {
            continue;
        }
        let mut header = [0u8; STRIDE as usize];
        let live = t.pool.handle_at(slot).and_then(|h| t.pool.get(h).map(|r| (h, r)));
        let mut guest = [0u8; STRIDE as usize];
        let guest = (live.is_some() && m.read_plain(data.wrapping_add(u32::from(slot) * STRIDE), &mut guest)).then_some(guest);
        if let Some((h, _)) = live
            && t.guest_reallocated(&*m, data, h, guest.as_ref())?
        {
            continue;
        }
        if let Some((h, r)) = live {
            header[..2].copy_from_slice(&h.salt().to_le_bytes());
            header[2] = r.flags;
            header[3] = r.kind;
            header[4..6].copy_from_slice(&r.cluster.to_le_bytes());
            header[6..8].copy_from_slice(&r.body_size.to_le_bytes());
            header[8..12].copy_from_slice(&r.body_addr.to_le_bytes());
            if r.body_addr != 0 {
                reference_body(t, m, data, slot, r, guest.as_ref())?;
            }
        }
        if live.is_none() {
            header = t.freed_header(&*m, data, slot)?;
            t.graves.lock().unwrap().retain(|(g, _)| *g != slot);
        }
        m.write_bytes(data.wrapping_add(u32::from(slot) * STRIDE), &header)?;
        let first = u32::from(slot) & !31;
        let mut word = 0u32;
        for bit in 0..32u32 {
            if first + bit < capacity && t.pool.handle_at((first + bit) as u16).is_some() {
                word |= 1 << bit;
            }
        }
        m.write_bytes(bitmap.wrapping_add((first >> 5) * 4), &word.to_le_bytes())?;
    }
    t.heap.scatter_dirty(m)
}

fn reference_body<M: MemMut + ?Sized>(
    t: &ObjectTable,
    m: &mut M,
    data: u32,
    slot: u16,
    r: &ObjectRecord,
    guest: Option<&[u8; STRIDE as usize]>,
) -> Result<(), Fault> {
    let header = data.wrapping_add(u32::from(slot) * STRIDE);
    let mut body = std::borrow::Cow::Borrowed(&r.body[..]);
    let guest_body = |m: &M| match guest {
        Some(g) => Ok(u32::from_le_bytes([g[8], g[9], g[10], g[11]])),
        None => ObjectHeader::BODY.read(m, header),
    };
    if guest_body(&*m)? == r.body_addr
        && let Some(base) = t.imported.get(slot).filter(|b| b.len() == r.body.len() && !r.body.is_empty())
    {
        let mut guest = vec![0u8; r.body.len()];
        m.read_bytes(r.body_addr, &mut guest)?;
        for (i, ((g, b), c)) in guest.chunks(4).zip(base.chunks(4)).zip(r.body.chunks(4)).enumerate() {
            if g != b && c == b {
                body.to_mut()[i * 4..i * 4 + g.len()].copy_from_slice(g);
            }
        }
    }
    m.write_bytes(r.body_addr, &body)
}

/// The arena of `table/tests.rs`: four objects with 0x130-byte bodies, a
/// free slot, the live count set.
fn guest() -> Synth {
    let mut p = Synth::new();
    p.add(0, 0xef62, ObjectType::Biped, header::ACTIVE | header::AWAKE);
    p.add(1, 0xef63, ObjectType::Scenery, header::ACTIVE);
    p.add(3, 0xef65, ObjectType::Weapon, header::ACTIVE | header::POST);
    p.add(4, 0xef66, ObjectType::Scenery, header::ACTIVE);
    p.attach(Datum(0xef66_0004), Datum(0xef62_0000));
    for slot in [0, 1, 3, 4] {
        p.header(slot).set(&mut p.ram, ObjectHeader::BODY_SIZE, 0x130).unwrap();
        let b = p.body(slot);
        b.set(&mut p.ram, Object::POSITION, [slot as f32, 2.0, 3.0]).unwrap();
        b.set(&mut p.ram, Object::HEALTH, 0.5).unwrap();
    }
    p.free(2);
    p.ram.write_bytes(synth::POOL + 0x34, &2i32.to_le_bytes()).unwrap();
    p.ram.write_bytes(synth::POOL + 0x3c, &4i32.to_le_bytes()).unwrap();
    p.ram.write_bytes(synth::POOL + 0x40, &0xef67u16.to_le_bytes()).unwrap();
    p
}

/// xorshift64: the same run on both sides.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// One step, its draws made once for both sides.
#[derive(Clone, Copy, Debug)]
enum Step {
    /// A Rust writer borrows slot's record and sets a body word, or sets
    /// nothing (the slot is marked dirty all the same).
    RustWord { slot: u16, at: usize, value: Option<u32> },
    RustFlags { slot: u16, bit: u8 },
    /// Lifted code stores to a body, or to a header's flags, type or cluster.
    LiftedBody { slot: u16, at: u32, value: u32 },
    LiftedHeader { slot: u16, at: u32, value: u8 },
    /// Lifted code frees a slot's object and makes another in it (a new salt).
    LiftedSalt { slot: u16, salt: u16 },
    /// The seam's scatter of the dirty slots, or of slots named outright.
    Scatter { extra: Option<u16> },
    /// A read of the arena (`resync_with`, a whole import when it refuses).
    Read,
    Delete { slot: u16 },
    Alloc { fill: u8 },
    Save,
    Revert,
}

fn draw(r: &mut Rng) -> Step {
    let slot = r.below(6) as u16;
    match r.below(20) {
        0..=3 => Step::RustWord {
            slot,
            at: r.below(0x130 / 4) as usize * 4,
            value: (r.below(3) != 0).then(|| r.below(4) as u32),
        },
        4 => Step::RustFlags { slot, bit: r.below(8) as u8 },
        5..=7 => Step::LiftedBody { slot, at: r.below(0x130 / 4) as u32 * 4, value: r.below(4) as u32 },
        8 => Step::LiftedHeader { slot, at: 2 + r.below(4) as u32, value: r.below(4) as u8 },
        9 => Step::LiftedSalt { slot, salt: 0xe000 | r.below(0x100) as u16 },
        10..=13 => Step::Scatter { extra: (r.below(4) == 0).then_some(slot) },
        14..=15 => Step::Read,
        16 => Step::Delete { slot },
        17 => Step::Alloc { fill: r.below(256) as u8 },
        18 => Step::Save,
        _ => Step::Revert,
    }
}

/// A table and its arena, `M` being the memory the scatters go through.
struct Side<M> {
    t: ObjectTable,
    m: M,
}

fn apply<M: MemMut>(s: &mut Side<M>, step: Step, saved: &mut Option<(u32, Vec<u8>, FlatRam)>, flat: &dyn Fn(&M) -> FlatRam, make: &dyn Fn(FlatRam) -> M, reference: bool) {
    let body = |slot: u16| synth::BODIES + u32::from(slot) * synth::BODY_SIZE;
    let header = |slot: u16| synth::DATA + u32::from(slot) * STRIDE;
    match step {
        Step::RustWord { slot, at, value } => {
            if let Some(h) = s.t.handle_at(slot) {
                let r = s.t.get_mut(h).unwrap();
                if let Some(v) = value
                    && r.body.len() >= at + 4
                {
                    r.body[at..at + 4].copy_from_slice(&v.to_le_bytes());
                }
            }
        }
        Step::RustFlags { slot, bit } => {
            if let Some(h) = s.t.handle_at(slot) {
                s.t.get_mut(h).unwrap().flags ^= 1 << bit;
            }
        }
        Step::LiftedBody { slot, at, value } => s.m.write_bytes(body(slot) + at, &value.to_le_bytes()).unwrap(),
        Step::LiftedHeader { slot, at, value } => s.m.write_bytes(header(slot) + at, &[value]).unwrap(),
        Step::LiftedSalt { slot, salt } => {
            let mut now = [0u8; 2];
            s.m.read_bytes(header(slot), &mut now).unwrap();
            if now != [0, 0] {
                s.m.write_bytes(header(slot), &salt.to_le_bytes()).unwrap();
            }
        }
        Step::Scatter { extra } => {
            let mut slots = s.t.dirty_slots();
            slots.extend(extra);
            let sent = if reference { reference_scatter(&s.t, &mut s.m, &slots) } else { s.t.scatter_slots_at(&mut s.m, &slots, "test") };
            sent.unwrap();
            s.t.clear_dirty();
        }
        Step::Read => {
            if !matches!(s.t.resync_with(&s.m, &crate::AnyWritten), Ok(true)) {
                s.t = match ObjectTable::import(&s.m) {
                    Ok(Some(t)) => t,
                    _ => ObjectTable::default(),
                };
            }
        }
        Step::Delete { slot } => {
            if let Some(h) = s.t.handle_at(slot) {
                s.t.delete(h).unwrap();
            }
        }
        Step::Alloc { fill } => {
            let record = ObjectRecord { flags: 1, kind: 0, cluster: 0, body_size: 0x130, body_addr: 0, body: vec![fill; 0x130] };
            if let Some(h) = s.t.alloc(record)
                && h.index() < synth::CAPACITY
            {
                s.t.get_mut(h).unwrap().body_addr = body(h.index());
            }
        }
        Step::Save => *saved = Some((s.t.capacity(), s.t.encode(), flat(&s.m))),
        Step::Revert => {
            if let Some((capacity, enc, ram)) = saved {
                let build = ObjectTable::new(*capacity, OBJECT_NAME);
                s.t = build.decode(ObjectTable::VERSION, enc).unwrap();
                s.m = make(ram.clone());
            }
        }
    }
}

/// Runs `steps` steps of `seed` on a skipping side and a reference side over
/// memories `make` builds, and checks them equal after each.
fn run<M: MemMut>(seed: u64, steps: usize, flat: &dyn Fn(&M) -> FlatRam, make: &dyn Fn(FlatRam) -> M) -> usize {
    let p = guest();
    let side = || Side { t: ObjectTable::import(&p.ram).unwrap().unwrap(), m: make(p.ram.clone()) };
    let (mut a, mut b) = (side(), side());
    let (mut saved_a, mut saved_b) = (None, None);
    let mut rng = Rng(seed);
    let mut scatters = 0;
    for i in 0..steps {
        let step = draw(&mut rng);
        scatters += usize::from(matches!(step, Step::Scatter { .. }));
        apply(&mut a, step, &mut saved_a, flat, make, false);
        apply(&mut b, step, &mut saved_b, flat, make, true);
        let what = || format!("seed {seed:#x}, step {i}: {step:?}");
        assert!(flat(&a.m).bytes() == flat(&b.m).bytes(), "the arenas differ at {}", what());
        assert!(a.t.encode() == b.t.encode(), "the tables differ at {}", what());
        assert_eq!(a.t.dirty_slots(), b.t.dirty_slots(), "{}", what());
        assert!(a.t.imported.0 == b.t.imported.0, "the bodies read differ at {}", what());
        assert_eq!(*a.t.graves.lock().unwrap(), *b.t.graves.lock().unwrap(), "{}", what());
    }
    scatters
}

/// Through a memory that allows plain reads (the skips taken) and one that
/// refuses them (every header and bitmap word stored, as before).
#[test]
fn the_skipping_scatter_leaves_what_the_whole_one_leaves() {
    let mut scatters = 0;
    for seed in 1..=12u64 {
        let seed = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15);
        scatters += run::<FlatRam>(seed, 300, &|m| m.clone(), &|r| r);
        scatters += run::<Logged<FlatRam>>(seed, 300, &|m| m.inner.clone(), &|r| Logged::new(r, false));
    }
    assert!(scatters > 500, "{scatters} scatters");
}

/// A writer that borrows every slot and changes nothing stores nothing but
/// the allocation state: no header, bitmap word or body is written.
#[test]
fn a_dirty_slot_that_did_not_change_is_not_stored() {
    let p = guest();
    let mut t = ObjectTable::import(&p.ram).unwrap().unwrap();
    for slot in [0, 1, 3, 4] {
        let h = t.handle_at(slot).unwrap();
        t.get_mut(h).unwrap();
    }
    assert_eq!(t.dirty_slots(), vec![0, 1, 3, 4]);
    let mut m = Logged::new(p.ram.clone(), true);
    t.scatter_slots_at(&mut m, &t.dirty_slots(), "test").unwrap();
    let writes: Vec<_> = m.log.borrow().iter().filter(|a| a.write).map(|a| a.addr).collect();
    assert!(writes.iter().all(|&at| (synth::POOL..synth::POOL + 0x4c).contains(&at)), "writes at {writes:x?}");
    assert_eq!(m.inner.bytes(), p.ram.bytes());
    // One word changed: that body is stored, and nothing else of the slot.
    let h = t.handle_at(1).unwrap();
    t.get_mut(h).unwrap().body[0x10] ^= 0xff;
    let mut m = Logged::new(p.ram.clone(), true);
    t.scatter_slots_at(&mut m, &t.dirty_slots(), "test").unwrap();
    let writes: Vec<_> = m.log.borrow().iter().filter(|a| a.write && !(synth::POOL..synth::POOL + 0x4c).contains(&a.addr)).map(|a| a.addr).collect();
    assert_eq!(writes, vec![synth::BODIES + synth::BODY_SIZE]);
}
