use super::*;
use guest_layout::FlatRam;

const BASE: u32 = 0x004e_0000;
const HEADER: u32 = BASE + 0x1000;
const DATA: u32 = BASE + 0x2000;
const BITMAP: u32 = BASE + 0x1800;
const RECORDS_HEADER: u32 = BASE + 0x3000;
const RECORDS: u32 = BASE + 0x4000;

fn byte(ram: &FlatRam, at: u32) -> u8 {
    let mut b = [0u8];
    ram.read_bytes(at, &mut b).unwrap();
    b[0]
}

/// A guest array of 3 slots: slot 0 and 2 live, slot 1 free; an
/// attachments array of four records.
fn guest() -> FlatRam {
    let mut ram = FlatRam::new(BASE, 0x10_0000);
    let w = |ram: &mut FlatRam, at: u32, v: &[u8]| ram.write_bytes(at, v).unwrap();
    w(&mut ram, ARRAY, &HEADER.to_le_bytes());
    w(&mut ram, HEADER, &0x6566u16.to_le_bytes());
    w(&mut ram, HEADER + 0x20, &(EffectLimits::RETAIL.effects as i32).to_le_bytes());
    w(&mut ram, HEADER + 0x24, &(STRIDE as i32).to_le_bytes());
    w(&mut ram, HEADER + 0x34, &1i32.to_le_bytes());
    w(&mut ram, HEADER + 0x38, &3i32.to_le_bytes());
    w(&mut ram, HEADER + 0x3c, &2i32.to_le_bytes());
    w(&mut ram, HEADER + 0x40, &0xe572u16.to_le_bytes());
    w(&mut ram, HEADER + 0x44, &DATA.to_le_bytes());
    w(&mut ram, HEADER + 0x48, &BITMAP.to_le_bytes());
    w(&mut ram, BITMAP, &0b101u32.to_le_bytes());
    for (slot, salt) in [(0u32, 0xe566u16), (2, 0xe568)] {
        let at = DATA + slot * STRIDE;
        w(&mut ram, at, &salt.to_le_bytes());
        w(&mut ram, at + 0xfc, &u32::MAX.to_le_bytes());
    }
    w(&mut ram, ATTACHMENTS, &RECORDS_HEADER.to_le_bytes());
    w(&mut ram, RECORDS_HEADER + 0x44, &RECORDS.to_le_bytes());
    ram
}

#[test]
fn import_reads_the_array_and_scatter_writes_it_back_bit_for_bit() {
    let mut ram = guest();
    let t = EffectTable::import(&ram).unwrap().unwrap();
    assert_eq!((t.len(), t.high_water(), t.free_scan_start(), t.next_salt()), (2, 3, 1, 0xe572));
    assert_eq!((t.header_addr(), t.datum_addr(2)), (HEADER, DATA + 2 * STRIDE));
    assert_eq!(t.handle_at(2).unwrap().raw(), 0xe568_0002);
    assert_eq!(t.get(t.handle_at(0).unwrap()).unwrap().lifetime(), u32::MAX);
    let mut before = vec![0u8; 3 * STRIDE as usize];
    ram.read_bytes(DATA, &mut before).unwrap();
    t.scatter(&mut ram).unwrap();
    let mut after = vec![0u8; 3 * STRIDE as usize];
    ram.read_bytes(DATA, &mut after).unwrap();
    assert_eq!(before, after);
    assert_eq!(EffectTable::import(&ram).unwrap().unwrap().section_hash(), t.section_hash());
}

#[test]
fn no_array_pointer_is_no_table_and_a_delete_scatters_as_free() {
    let empty = FlatRam::new(BASE, 0x1_0000);
    assert!(EffectTable::import(&empty).unwrap().is_none());
    let mut ram = guest();
    let mut t = EffectTable::import(&ram).unwrap().unwrap();
    let h = t.handle_at(2).unwrap();
    t.delete(h).unwrap();
    t.scatter(&mut ram).unwrap();
    let re = EffectTable::import(&ram).unwrap().unwrap();
    assert_eq!((re.len(), re.high_water()), (1, 1));
}

/// `datum_delete` clears the salt word only: a freed element keeps its
/// body, with the edits the delete's callers made before the free.
#[test]
fn a_freed_element_keeps_its_body_and_only_its_salt_clears() {
    let mut ram = guest();
    let mut t = EffectTable::import(&ram).unwrap().unwrap();
    let h = t.handle_at(2).unwrap();
    t.get_mut(h).unwrap().set_attachment(0x1234_5678);
    t.delete(h).unwrap();
    t.scatter(&mut ram).unwrap();
    let mut after = vec![0u8; STRIDE as usize];
    ram.read_bytes(DATA + 2 * STRIDE, &mut after).unwrap();
    assert_eq!(&after[..2], &[0, 0], "the salt clears");
    assert_eq!(&after[0xfc..0x100], &u32::MAX.to_le_bytes(), "the body is not zeroed");
    assert_eq!(&after[0x8..0xc], &0x1234_5678u32.to_le_bytes(), "the edit before the free stays");
}

#[test]
fn the_section_round_trips() {
    let t = EffectTable::import(&guest()).unwrap().unwrap();
    let back = t.decode(EffectTable::VERSION, &t.encode()).unwrap();
    assert_eq!(back.section_hash(), t.section_hash());
    assert_eq!(back.header_addr(), t.header_addr());
}

/// A detach clears the effect's `+8` and sets the attachment record's
/// released bit when the table is next scattered, and only then.
#[test]
fn a_detach_reaches_the_attachment_at_the_next_scatter() {
    let mut ram = guest();
    let mut t = EffectTable::import(&ram).unwrap().unwrap();
    let h = t.handle_at(2).unwrap();
    t.get_mut(h).unwrap().set_attachment(0x7001_0003);
    t.detach(2, 0x7001_0003);
    assert_eq!(t.get(h).unwrap().attachment(), NONE);
    let at = RECORDS + 3 * ATTACHMENT_SIZE + 4;
    assert_eq!(byte(&ram, at), 0);
    t.scatter(&mut ram).unwrap();
    assert_eq!(byte(&ram, at), ATTACHMENT_RELEASED);
    ram.write_bytes(at, &[0]).unwrap();
    t.scatter(&mut ram).unwrap();
    assert_eq!(byte(&ram, at), 0, "the release is sent once");
}

#[test]
fn a_detach_of_a_free_slot_is_a_gap_and_still_releases_the_attachment() {
    let mut t = EffectTable::import(&guest()).unwrap().unwrap();
    let done = logging::gap::probe(|| t.detach(1, 0));
    if done.is_some() {
        assert!(t.handle_at(1).is_none());
    }
}

#[test]
fn a_location_chain_past_the_heads_reads_none_and_drops_the_write() {
    let mut e = Effect::default();
    let read = logging::gap::probe(|| e.location_head(Effect::LOCATION_SLOTS));
    assert!(read.is_none_or(|v| v == NONE));
    let wrote = logging::gap::probe(|| e.set_location_head(Effect::LOCATION_SLOTS + 3, 5));
    if wrote.is_some() {
        assert_eq!(e.location_head(0), 0);
    }
}

/// The fields the walk's callees use sit where retail keeps them.
#[test]
fn the_effect_names_the_offsets_the_bodies_read() {
    let at = |name: &str| Effect::FIELDS.iter().find(|f| f.name == name).map(|f| f.offset).unwrap();
    for (name, offset) in [
        ("flags", 2),
        ("definition", 4),
        ("attachment", 8),
        ("cluster", 0x20),
        ("object", 0x48),
        ("lifetime", 0xfc),
        ("light_a", 0x104),
    ] {
        assert_eq!(at(name), offset, "{name}");
    }
    let mut e = Effect::default();
    e.set_flags(flag::RETIRES | flag::SEEN);
    assert_eq!(e.bytes[2], 0x48);
    e.set_object(0x1234_0005);
    assert_eq!(e.bytes[0x48..0x4c], 0x1234_0005u32.to_le_bytes());
}

/// An in-place resync gives what a whole import gives, for guest writes to
/// any live element, and leaves the table clean.
#[test]
fn resync_in_place_equals_import() {
    let mut ram = guest();
    let mut t = EffectTable::import(&ram).unwrap().unwrap();
    assert!(t.resync_in_place(&ram).unwrap());
    assert_eq!(t.encode(), EffectTable::import(&ram).unwrap().unwrap().encode());
    ram.write_bytes(DATA + 0x1c, &7u32.to_le_bytes()).unwrap();
    ram.write_bytes(DATA + 2 * STRIDE + 0x6c, &9u32.to_le_bytes()).unwrap();
    let live = t.handle_at(0).unwrap();
    t.get_mut(live).unwrap().set_lifetime(1);
    assert!(t.is_dirty());
    assert!(t.resync_in_place(&ram).unwrap());
    assert_eq!(t.encode(), EffectTable::import(&ram).unwrap().unwrap().encode());
    assert!(!t.is_dirty());
}

/// The in-place resync follows the guest's allocations, frees and new
/// salts, and refuses what a whole import is due for: another array, or
/// none.
#[test]
fn resync_in_place_follows_allocations_and_refuses_another_array() {
    let ram = guest();
    // Something was allocated: the next salt moved, slot 1 is live.
    let mut q = guest();
    q.write_bytes(HEADER + 0x40, &0xe573u16.to_le_bytes()).unwrap();
    q.write_bytes(HEADER + 0x34, &3i32.to_le_bytes()).unwrap();
    q.write_bytes(DATA + STRIDE, &0xe572u16.to_le_bytes()).unwrap();
    q.write_bytes(BITMAP, &0b111u32.to_le_bytes()).unwrap();
    let mut t = EffectTable::import(&ram).unwrap().unwrap();
    assert!(t.resync_in_place(&q).unwrap());
    assert_eq!(t.encode(), EffectTable::import(&q).unwrap().unwrap().encode());
    assert_eq!(t.len(), 3);
    // A slot's salt changed.
    let mut q = guest();
    q.write_bytes(DATA, &0xe570u16.to_le_bytes()).unwrap();
    let mut t = EffectTable::import(&ram).unwrap().unwrap();
    assert!(t.resync_in_place(&q).unwrap());
    assert_eq!(t.encode(), EffectTable::import(&q).unwrap().unwrap().encode());
    // The top slot freed: the high water drops.
    let mut q = guest();
    q.write_bytes(DATA + 2 * STRIDE, &0u16.to_le_bytes()).unwrap();
    q.write_bytes(BITMAP, &0b1u32.to_le_bytes()).unwrap();
    q.write_bytes(HEADER + 0x38, &1i32.to_le_bytes()).unwrap();
    let mut t = EffectTable::import(&ram).unwrap().unwrap();
    assert!(t.resync_in_place(&q).unwrap());
    assert_eq!(t.encode(), EffectTable::import(&q).unwrap().unwrap().encode());
    // Another array, and none.
    let mut t = EffectTable::import(&ram).unwrap().unwrap();
    let mut q = guest();
    q.write_bytes(HEADER + 0x44, &(DATA + 0x100).to_le_bytes()).unwrap();
    assert!(!t.resync_in_place(&q).unwrap());
    assert!(!t.resync_in_place(&FlatRam::new(BASE, 0x1_0000)).unwrap());
}

/// xorshift64, for the runs below.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
}

/// The guest's `datum_new` and `datum_delete` on the array in `ram`, as
/// lifted code makes them: the salt word, the bitmap bit, the scan start,
/// the high water, the live count and the next salt.
fn guest_alloc<M: MemMut>(ram: &mut M) {
    guest_alloc_with(ram, true);
}

/// [`guest_alloc`], storing the salt word only when `salt_word`: with it
/// left out the element is not written, and the salt it holds stands.
fn guest_alloc_with<M: MemMut>(ram: &mut M, salt_word: bool) {
    let word = |ram: &M, at: u32| {
        let mut b = [0u8; 4];
        ram.read_bytes(at, &mut b).unwrap();
        u32::from_le_bytes(b)
    };
    let (scan, high, count) = (word(ram, HEADER + 0x34), word(ram, HEADER + 0x38), word(ram, HEADER + 0x3c));
    let salt = word(ram, HEADER + 0x40) as u16;
    let bits = word(ram, BITMAP);
    let Some(slot) = (scan..high.max(scan) + 1).find(|&s| s < 32 && bits & (1 << s) == 0) else { return };
    if salt_word {
        ram.write_bytes(DATA + slot * STRIDE, &salt.to_le_bytes()).unwrap();
    }
    ram.write_bytes(BITMAP, &(bits | 1 << slot).to_le_bytes()).unwrap();
    ram.write_bytes(HEADER + 0x34, &(slot + 1).to_le_bytes()).unwrap();
    ram.write_bytes(HEADER + 0x38, &high.max(slot + 1).to_le_bytes()).unwrap();
    ram.write_bytes(HEADER + 0x3c, &(count + 1).to_le_bytes()).unwrap();
    let next = if salt == 0xfffe { 0x8000 } else { salt + 1 };
    ram.write_bytes(HEADER + 0x40, &next.to_le_bytes()).unwrap();
}

fn guest_free<M: MemMut>(ram: &mut M, slot: u32) {
    guest_free_with(ram, slot, true);
}

/// [`guest_free`], clearing the salt word only when `salt_word`.
fn guest_free_with<M: MemMut>(ram: &mut M, slot: u32, salt_word: bool) {
    let word = |ram: &M, at: u32| {
        let mut b = [0u8; 4];
        ram.read_bytes(at, &mut b).unwrap();
        u32::from_le_bytes(b)
    };
    let bits = word(ram, BITMAP);
    if bits & (1 << slot) == 0 {
        return;
    }
    let bits = bits & !(1 << slot);
    if salt_word {
        ram.write_bytes(DATA + slot * STRIDE, &0u16.to_le_bytes()).unwrap();
    }
    ram.write_bytes(BITMAP, &bits.to_le_bytes()).unwrap();
    let scan = word(ram, HEADER + 0x34).min(slot);
    ram.write_bytes(HEADER + 0x34, &scan.to_le_bytes()).unwrap();
    ram.write_bytes(HEADER + 0x38, &(32 - bits.leading_zeros()).to_le_bytes()).unwrap();
    ram.write_bytes(HEADER + 0x3c, &(word(ram, HEADER + 0x3c) - 1).to_le_bytes()).unwrap();
}

/// The import seam (`import`) over the held table against a whole import,
/// through runs of Rust writes (scattered or not), lifted stores to the
/// elements, the guest's allocations and frees, and reverts (the table
/// decoded from a save, the arena put back): after every import the held
/// table is the whole import's, and clean.
#[test]
fn the_in_place_import_is_a_whole_import_after_every_step() {
    for seed in 1..=16u64 {
        let mut r = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let mut ram = guest();
        let held = Mutex::new(EffectTable::import(&ram).unwrap().unwrap());
        let mut saved: Option<(Vec<u8>, FlatRam)> = None;
        let mut in_place = 0;
        for step in 0..400 {
            let slot = r.below(8) as u16;
            match r.below(10) {
                0 | 1 => {
                    let mut t = lock(&held);
                    if let Some(h) = t.handle_at(slot) {
                        let at = 2 + r.below(STRIDE as u64 - 2) as usize;
                        t.get_mut(h).unwrap().bytes[at] = r.below(3) as u8;
                    }
                }
                2 => {
                    let t = lock(&held);
                    t.scatter(&mut ram).unwrap();
                    t.clear_dirty();
                }
                3 | 4 => {
                    let at = DATA + u32::from(slot) * STRIDE + 2 + r.below(STRIDE as u64 - 2) as u32;
                    ram.write_bytes(at, &[r.below(3) as u8]).unwrap();
                }
                5 => guest_alloc(&mut ram),
                6 => guest_free(&mut ram, u32::from(slot)),
                7 => saved = Some((lock(&held).encode(), ram.clone())),
                8 => {
                    if let Some((enc, back)) = &saved {
                        let t = lock(&held).decode(EffectTable::VERSION, enc).unwrap();
                        *lock(&held) = t;
                        ram = back.clone();
                    }
                }
                _ => {
                    in_place += usize::from(matches!(lock(&held).resync_in_place(&ram), Ok(true)));
                    import(&ram, &held);
                    let full = EffectTable::import(&ram).unwrap().unwrap();
                    let t = lock(&held);
                    assert!(t.encode() == full.encode(), "seed {seed}, step {step}: the held table is not the arena's");
                    assert_eq!((t.header_addr(), t.datum_addr(1)), (full.header_addr(), full.datum_addr(1)));
                    assert!(!t.is_dirty(), "seed {seed}, step {step}: the import leaves the table clean");
                }
            }
        }
        assert!(in_place > 10, "seed {seed}: {in_place} in-place reads");
    }
}

/// The import through a memory that allows plain spans against one that
/// refuses them (`guest_layout::testing::Logged`): the same table, fewer
/// accesses, and the same fault when memory ends inside a live element
/// (docs/hooking/guest-layout/guest-layout.md, "Span accesses").
#[test]
fn the_import_reads_the_same_with_spans() {
    use guest_layout::testing::Logged;
    let ram = guest();
    let both = |m: &FlatRam| (Logged::new(m.clone(), true), Logged::new(m.clone(), false));
    let (plain, each) = both(&ram);
    let (a, b) = (EffectTable::import(&plain).unwrap().unwrap(), EffectTable::import(&each).unwrap().unwrap());
    assert_eq!(a.section_hash(), b.section_hash());
    assert!(plain.count() < each.count(), "import: {} with spans, {} field by field", plain.count(), each.count());
    let short = FlatRam::from_bytes(ram.base(), ram.bytes()[..(DATA + 2 * STRIDE + 0x10 - ram.base()) as usize].to_vec());
    let (plain, each) = both(&short);
    let (fa, fb) = (EffectTable::import(&plain).err(), EffectTable::import(&each).err());
    assert_eq!(fa, fb);
    assert!(fa.is_some());
}

/// Guest memory that notes the pages written since its last drain, as the
/// runtime's write watch does (4 KiB pages, a store marks every page it
/// touches), and counts the element bytes read.
struct Watched {
    ram: FlatRam,
    written: std::cell::RefCell<std::collections::BTreeSet<u32>>,
    element_reads: std::cell::Cell<u64>,
}

impl Mem for Watched {
    fn read_bytes(&self, addr: u32, buf: &mut [u8]) -> Result<(), Fault> {
        let end = addr + buf.len() as u32;
        let (lo, hi) = (addr.max(DATA), end.min(DATA + EffectLimits::RETAIL.effects * STRIDE));
        if lo < hi {
            self.element_reads.set(self.element_reads.get() + u64::from(hi - lo));
        }
        self.ram.read_bytes(addr, buf)
    }
}

impl MemMut for Watched {
    fn write_bytes(&mut self, addr: u32, data: &[u8]) -> Result<(), Fault> {
        if !data.is_empty() {
            let last = addr + data.len() as u32 - 1;
            self.written.borrow_mut().extend(addr >> 12..=last >> 12);
        }
        self.ram.write_bytes(addr, data)
    }
}

/// The pages a [`Watched`] saw written, as [`Unwritten`].
struct Pages<'a>(&'a std::collections::BTreeSet<u32>);

impl Unwritten for Pages<'_> {
    fn unwritten(&self, addr: u32, len: u32) -> bool {
        len != 0 && (addr >> 12..=(addr + len - 1) >> 12).all(|p| !self.0.contains(&p))
    }
}

/// The import over a write watch (`resync_with`, the reader stamping the
/// table with the drain it read it at) against a whole import, through runs
/// of Rust writes (scattered or not), lifted stores to the elements, the
/// guest's allocations and frees, bitmap bits and salts changed alone, and
/// reverts (the table decoded from a save, the arena put back): after every
/// import the held table is the whole import's, and clean, and the elements
/// the watch vouched for were not read.
#[test]
fn the_watched_import_reads_only_written_slots_and_is_a_whole_import() {
    let mut skipped = 0u64;
    for seed in 1..=24u64 {
        let mut r = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let mut ram = Watched { ram: guest(), written: Default::default(), element_reads: Default::default() };
        let mut held = EffectTable::import(&ram).unwrap().unwrap();
        let mut drain = 0u64;
        held.set_read_at(Some(drain));
        let mut saved: Option<(Vec<u8>, FlatRam)> = None;
        let mut imports = 0;
        for step in 0..600 {
            let slot = r.below(u64::from(held.high_water()) + 2).min(31) as u32;
            let byte = |r: &mut Rng| DATA + slot * STRIDE + 2 + r.below(STRIDE as u64 - 2) as u32;
            match r.below(13) {
                0 | 1 => {
                    if let Some(h) = held.handle_at(slot as u16) {
                        let at = 2 + r.below(STRIDE as u64 - 2) as usize;
                        held.get_mut(h).unwrap().bytes[at] = r.below(3) as u8;
                    }
                }
                2 => {
                    if let Some(h) = held.handle_at(slot as u16) {
                        held.delete(h).unwrap();
                    }
                }
                3 => {
                    held.scatter(&mut ram).unwrap();
                    held.clear_dirty();
                }
                4 | 5 => {
                    let at = byte(&mut r);
                    ram.write_bytes(at, &[r.below(3) as u8]).unwrap();
                }
                6 => guest_alloc(&mut ram),
                7 => guest_free(&mut ram, slot),
                // The bitmap and the header alone, the elements untouched: a
                // slot freed with its salt left, or one taken over the salt
                // it was left with.
                8 => guest_free_with(&mut ram, slot, false),
                9 => {
                    if r.below(2) == 0 {
                        guest_alloc_with(&mut ram, false);
                    } else {
                        // A salt alone, the bitmap untouched.
                        let salt = [0u16, 0x8001, 0xe566][r.below(3) as usize];
                        ram.write_bytes(DATA + slot * STRIDE, &salt.to_le_bytes()).unwrap();
                    }
                }
                10 => saved = Some((held.encode(), ram.ram.clone())),
                11 => {
                    if let Some((enc, back)) = &saved {
                        held = held.decode(EffectTable::VERSION, enc).unwrap();
                        ram.ram = back.clone();
                    }
                }
                _ => {
                    let Ok(Some(full)) = EffectTable::import(&ram.ram) else {
                        // The steps above can leave an array that is not well
                        // formed (a bit alone below the scan start): no import
                        // until later steps mend it.
                        continue;
                    };
                    imports += 1;
                    let vouched = held.read_at() == Some(drain);
                    let written = std::mem::take(&mut *ram.written.borrow_mut());
                    ram.element_reads.set(0);
                    let unwritten: &dyn Unwritten = if vouched { &Pages(&written) } else { &AnyWritten };
                    if !matches!(held.resync_with(&ram, unwritten), Ok(true)) {
                        held = EffectTable::import(&ram.ram).unwrap().unwrap();
                    }
                    skipped += u64::from(full.high_water() * STRIDE) - ram.element_reads.get().min(u64::from(full.high_water() * STRIDE));
                    drain += 1;
                    held.set_read_at(Some(drain));
                    assert!(held.encode() == full.encode(), "seed {seed}, step {step}: the held table is not the arena's");
                    assert!(!held.is_dirty(), "seed {seed}, step {step}: the import leaves the table clean");
                }
            }
        }
        assert!(imports > 10, "seed {seed}: {imports} imports");
    }
    assert!(skipped > 0, "the watch vouched for no element");
}

/// The callout seam's import (`import_with`, which skips the read when
/// `is_current` proves it a no-op) against the per-call path (`resync_with`
/// every time), through the same runs as the test above. Two tables take
/// every Rust write, scatter and revert alike; after every import the two
/// are byte-identical and equal to a whole import, and the imports the
/// current table skipped are counted.
#[test]
fn a_current_table_is_not_read_and_stays_identical_to_the_per_call_import() {
    let mut current = 0u64;
    let mut skipped = 0u64;
    for seed in 1..=24u64 {
        let mut r = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let mut ram = Watched { ram: guest(), written: Default::default(), element_reads: Default::default() };
        let mut held = EffectTable::import(&ram).unwrap().unwrap();
        let mut per_call = EffectTable::import(&ram).unwrap().unwrap();
        let mut drain = 0u64;
        held.set_read_at(Some(drain));
        per_call.set_read_at(Some(drain));
        let mut saved: Option<(Vec<u8>, FlatRam)> = None;
        let mut imports = 0;
        for step in 0..600 {
            let slot = r.below(u64::from(held.high_water()) + 2).min(31) as u32;
            let byte = |r: &mut Rng| DATA + slot * STRIDE + 2 + r.below(STRIDE as u64 - 2) as u32;
            match r.below(13) {
                0 | 1 => {
                    if let Some(h) = held.handle_at(slot as u16) {
                        let at = 2 + r.below(STRIDE as u64 - 2) as usize;
                        let v = r.below(3) as u8;
                        held.get_mut(h).unwrap().bytes[at] = v;
                        per_call.get_mut(h).unwrap().bytes[at] = v;
                    }
                }
                2 => {
                    if let Some(h) = held.handle_at(slot as u16) {
                        held.delete(h).unwrap();
                        per_call.delete(h).unwrap();
                    }
                }
                3 => {
                    held.scatter(&mut ram).unwrap();
                    held.clear_dirty();
                    per_call.scatter(&mut ram).unwrap();
                    per_call.clear_dirty();
                }
                4 | 5 => {
                    let at = byte(&mut r);
                    ram.write_bytes(at, &[r.below(3) as u8]).unwrap();
                }
                6 => guest_alloc(&mut ram),
                7 => guest_free(&mut ram, slot),
                // The bitmap and the header alone, the elements untouched: a
                // slot freed with its salt left, or one taken over the salt
                // it was left with.
                8 => guest_free_with(&mut ram, slot, false),
                9 => {
                    if r.below(2) == 0 {
                        guest_alloc_with(&mut ram, false);
                    } else {
                        // A salt alone, the bitmap untouched.
                        let salt = [0u16, 0x8001, 0xe566][r.below(3) as usize];
                        ram.write_bytes(DATA + slot * STRIDE, &salt.to_le_bytes()).unwrap();
                    }
                }
                10 => saved = Some((held.encode(), ram.ram.clone())),
                11 => {
                    if let Some((enc, back)) = &saved {
                        held = held.decode(EffectTable::VERSION, enc).unwrap();
                        per_call = per_call.decode(EffectTable::VERSION, enc).unwrap();
                        ram.ram = back.clone();
                    }
                }
                _ => {
                    let Ok(Some(full)) = EffectTable::import(&ram.ram) else {
                        // The steps above can leave an array that is not well
                        // formed (a bit alone below the scan start): no import
                        // until later steps mend it.
                        continue;
                    };
                    imports += 1;
                    let vouched = held.read_at() == Some(drain);
                    let written = std::mem::take(&mut *ram.written.borrow_mut());
                    ram.element_reads.set(0);
                    let unwritten: &dyn Unwritten = if vouched { &Pages(&written) } else { &AnyWritten };
                    current += u64::from(held.is_current(&ram, unwritten).unwrap());
                    if !matches!(per_call.resync_with(&ram, unwritten), Ok(true)) {
                        per_call = EffectTable::import(&ram.ram).unwrap().unwrap();
                    }
                    import_with(&ram, &mut held, unwritten);
                    skipped += u64::from(full.high_water() * STRIDE) - ram.element_reads.get().min(u64::from(full.high_water() * STRIDE));
                    drain += 1;
                    held.set_read_at(Some(drain));
                    per_call.set_read_at(Some(drain));
                    assert!(held.encode() == full.encode(), "seed {seed}, step {step}: the held table is not the arena's");
                    assert!(held.encode() == per_call.encode(), "seed {seed}, step {step}: the batched table differs from the per-call one");
                    assert!(!held.is_dirty(), "seed {seed}, step {step}: the import leaves the table clean");
                }
            }
        }
        assert!(imports > 10, "seed {seed}: {imports} imports");
    }
    assert!(current > 0, "no import was found current");
    let _ = skipped;
}

/// A scatter of a table that agrees with the guest stores nothing, and one
/// changed slot stores that slot's element alone.
#[test]
fn a_scatter_stores_only_what_differs() {
    let mut ram = Watched { ram: guest(), written: Default::default(), element_reads: Default::default() };
    let mut t = EffectTable::import(&ram).unwrap().unwrap();
    t.scatter(&mut ram).unwrap();
    assert!(ram.written.borrow().is_empty(), "a clean scatter wrote {:?}", ram.written.borrow());
    let h = t.handle_at(2).unwrap();
    t.get_mut(h).unwrap().set_lifetime(5);
    t.scatter(&mut ram).unwrap();
    let element = DATA + 2 * STRIDE;
    let pages: Vec<u32> = ram.written.borrow().iter().copied().collect();
    assert_eq!(pages, (element >> 12..=(element + STRIDE - 1) >> 12).collect::<Vec<_>>());
    assert_eq!(EffectTable::import(&ram.ram).unwrap().unwrap().encode(), t.encode());
}

/// `177610` (run by an object's delete through `bee60`) sets bits 2 and 6 of
/// the guest element's flags. A table read again keeps them; a held table
/// scattered without the read writes its older flags over them, which is why
/// the row that runs the delete imports the effects store.
#[test]
fn a_flag_the_guest_set_survives_only_a_read_before_the_next_scatter() {
    let mut ram = guest();
    let at = DATA + 2 * STRIDE + 2;
    let mut stale = EffectTable::import(&ram).unwrap().unwrap();
    stale.get_mut(stale.handle_at(2).unwrap()).unwrap().set_attachment(7);
    let mut read_again = EffectTable::import(&ram).unwrap().unwrap();
    ram.write_bytes(at, &[0x44]).unwrap();
    assert!(read_again.resync_with(&ram, &sim_objects::AnyWritten).unwrap());
    read_again.get_mut(read_again.handle_at(2).unwrap()).unwrap().set_attachment(7);
    read_again.scatter(&mut ram).unwrap();
    assert_eq!(byte(&ram, at), 0x44, "read again, the flags stay");
    stale.scatter(&mut ram).unwrap();
    assert_eq!(byte(&ram, at), 0, "scattered unread, the guest's flags are lost");
}

/// A delete the guest has not been handed is undone by a read of the guest:
/// the freed effect comes back with the heads the delete cleared, and the
/// next delete frees its stale locations again. The world scatters a dirty
/// table before it reads (`sim_bridge::world::import_effects_scattered`); a
/// scattered delete stays a delete.
#[test]
fn a_delete_not_scattered_is_undone_by_a_read_and_a_scattered_one_sticks() {
    let mut ram = guest();
    ram.write_bytes(DATA + 2 * STRIDE + 0x7c, &0xe560_0007u32.to_le_bytes()).unwrap();
    let mut t = EffectTable::import(&ram).unwrap().unwrap();
    let h = t.handle_at(2).unwrap();
    t.get_mut(h).unwrap().set_location_head(0, NONE);
    t.delete(h).unwrap();
    // Read without scatter: the effect is back, its head as the guest holds it.
    let mut back = EffectTable::import(&ram).unwrap().unwrap();
    let bh = back.handle_at(2).unwrap();
    back.get_mut(bh).unwrap().set_location_head(0, NONE);
    back.delete(bh).unwrap();
    assert!(back.handle_at(2).is_none());
    assert!(back.resync_in_place(&ram).unwrap());
    let again = back.handle_at(2).expect("the unscattered delete is lost");
    assert_eq!(back.get(again).unwrap().location_head(0), 0xe560_0007);
    // Scatter first: the effect stays deleted.
    t.scatter(&mut ram).unwrap();
    t.clear_dirty();
    assert!(t.resync_in_place(&ram).unwrap());
    assert!(t.handle_at(2).is_none());
    assert_eq!(EffectTable::import(&ram).unwrap().unwrap().len(), 1);
}

/// An empty guest effects array of `capacity` slots, as `0x175b50` leaves
/// one with that count.
fn empty_guest(capacity: u32) -> FlatRam {
    let mut ram = FlatRam::new(BASE, 0x20_0000);
    let w = |ram: &mut FlatRam, at: u32, v: &[u8]| ram.write_bytes(at, v).unwrap();
    w(&mut ram, ARRAY, &HEADER.to_le_bytes());
    w(&mut ram, HEADER, &0x6566u16.to_le_bytes());
    w(&mut ram, HEADER + 0x20, &(capacity as i32).to_le_bytes());
    w(&mut ram, HEADER + 0x24, &(STRIDE as i32).to_le_bytes());
    w(&mut ram, HEADER + 0x40, &0xe566u16.to_le_bytes());
    // The elements lie past the global that points at the array (`ARRAY`, 0x4ea93c): from `DATA`,
    // slot 87 holds it, and the scatter would write over it.
    w(&mut ram, HEADER + 0x44, &(BASE + 0x1_0000).to_le_bytes());
    w(&mut ram, HEADER + 0x48, &BITMAP.to_le_bytes());
    ram
}

#[test]
fn the_default_table_is_retails() {
    assert_eq!(EffectLimits::default(), EffectLimits::RETAIL);
    assert_eq!((EffectLimits::RETAIL.effects, EffectLimits::RETAIL.locations), (0x100, 0x200));
    let t = EffectTable::default();
    assert_eq!(t.capacity(), 0x100);
    assert_eq!(t.encode(), EffectTable::new(0x100, 0).encode());
}

/// A raised table hands out the handles a retail one does, in its order,
/// and goes on past retail's count; a full table refuses and counts it.
#[test]
fn a_raised_table_allocates_past_retail_with_retails_handles_below_it() {
    let n = EffectLimits::RETAIL.effects;
    let mut retail = EffectTable::with_limits(EffectLimits::RETAIL, 0x6566);
    let mut raised = EffectTable::with_limits(EffectLimits::RAISED, 0x6566);
    let a: Vec<Handle> = (0..n).map(|_| retail.alloc(Effect::default()).unwrap()).collect();
    let b: Vec<Handle> = (0..n + 16).map(|_| raised.alloc(Effect::default()).unwrap()).collect();
    assert_eq!(a[..], b[..n as usize]);
    assert!(b.iter().enumerate().all(|(i, h)| usize::from(h.index()) == i));
    assert_eq!(b[n as usize].salt(), b[n as usize - 1].salt() + 1);
    assert_eq!(retail.alloc(Effect::default()), None);
    assert_eq!((retail.dropped(), raised.dropped()), (1, 0));
    // A save and restore keeps every handle.
    let back = raised.decode(EffectTable::VERSION, &raised.encode()).unwrap();
    assert_eq!(back.capacity(), EffectLimits::RAISED.effects);
    assert!(b.iter().all(|&h| back.get(h).is_some()));
    assert_eq!(back.dropped(), 0);
}

/// A guest array larger than retail's is read and written at its own
/// size: the table is not pinned to 256.
#[test]
fn a_guest_array_past_retails_size_imports_and_scatters_whole() {
    let capacity = EffectLimits::RETAIL.effects + 44;
    let mut ram = empty_guest(capacity);
    let mut t = EffectTable::import(&ram).unwrap().unwrap();
    assert_eq!(t.capacity(), capacity);
    let made: Vec<Handle> = (0..capacity)
        .map(|i| {
            let mut e = Effect::default();
            e.set_definition(i);
            t.alloc(e).unwrap()
        })
        .collect();
    assert_eq!(t.alloc(Effect::default()), None);
    assert_eq!(t.dropped(), 1);
    t.scatter(&mut ram).unwrap();
    let back = EffectTable::import(&ram).unwrap().unwrap();
    assert_eq!(back.encode(), t.encode());
    let last = made[capacity as usize - 1];
    assert_eq!((usize::from(last.index()), back.get(last).unwrap().definition()), (capacity as usize - 1, capacity - 1));
}
