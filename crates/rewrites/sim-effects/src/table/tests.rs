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
    w(&mut ram, HEADER + 0x20, &(EFFECT_CAPACITY as i32).to_le_bytes());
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
#[should_panic(expected = "effects: detach of slot 1, which is not live")]
fn a_detach_of_a_free_slot_panics_by_name() {
    let mut t = EffectTable::import(&guest()).unwrap().unwrap();
    t.detach(1, 0);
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
fn guest_alloc(ram: &mut FlatRam) {
    let word = |ram: &FlatRam, at: u32| {
        let mut b = [0u8; 4];
        ram.read_bytes(at, &mut b).unwrap();
        u32::from_le_bytes(b)
    };
    let (scan, high, count) = (word(ram, HEADER + 0x34), word(ram, HEADER + 0x38), word(ram, HEADER + 0x3c));
    let salt = word(ram, HEADER + 0x40) as u16;
    let bits = word(ram, BITMAP);
    let Some(slot) = (scan..high.max(scan) + 1).find(|&s| s < 32 && bits & (1 << s) == 0) else { return };
    ram.write_bytes(DATA + slot * STRIDE, &salt.to_le_bytes()).unwrap();
    ram.write_bytes(BITMAP, &(bits | 1 << slot).to_le_bytes()).unwrap();
    ram.write_bytes(HEADER + 0x34, &(slot + 1).to_le_bytes()).unwrap();
    ram.write_bytes(HEADER + 0x38, &high.max(slot + 1).to_le_bytes()).unwrap();
    ram.write_bytes(HEADER + 0x3c, &(count + 1).to_le_bytes()).unwrap();
    let next = if salt == 0xfffe { 0x8000 } else { salt + 1 };
    ram.write_bytes(HEADER + 0x40, &next.to_le_bytes()).unwrap();
}

fn guest_free(ram: &mut FlatRam, slot: u32) {
    let word = |ram: &FlatRam, at: u32| {
        let mut b = [0u8; 4];
        ram.read_bytes(at, &mut b).unwrap();
        u32::from_le_bytes(b)
    };
    let bits = word(ram, BITMAP);
    if bits & (1 << slot) == 0 {
        return;
    }
    let bits = bits & !(1 << slot);
    ram.write_bytes(DATA + slot * STRIDE, &0u16.to_le_bytes()).unwrap();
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
