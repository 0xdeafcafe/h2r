//! The record array as retail's datum array keeps it (`datum_new`
//! `0x16b840`, `datum_delete` `0x16ba40`, `data_delete_all` `0x16b7a0`,
//! `data_next_index` `0x16bc00`; their reads are
//! `guest_layout::datum::DatumArray`'s), so slots and salts, and the
//! handles records hold, are retail's. A free slot keeps its stale bytes
//! with its salt zeroed, as the array (no debug fill) does.

use guest_layout::DatumHandle;

use super::record::DecalRecord;

/// The array's name `"decals"`: its first two bytes, little-endian, seed
/// the salt (`seed_salt`), with bit 15 set.
pub const SALT_SEED: u16 = u16::from_le_bytes(*b"de") | 0x8000;
/// Salts skip from `0xfffe` to this.
pub const SALT_WRAP: u16 = guest_layout::datum::SALT_WRAP;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Slots {
    /// Every slot, live or free; its length is the capacity.
    pub records: Vec<DecalRecord>,
    /// `+0x34`.
    pub free_scan: i32,
    /// `+0x38`: one past the highest slot in use.
    pub high_water: i32,
    /// `+0x3c`.
    pub active: i32,
    /// `+0x40`.
    pub next_salt: u16,
    /// `+0x29`: set by the map's reset, cleared at its end.
    pub valid: bool,
}

impl Slots {
    /// `data_initialize`: a cleared header over `capacity` slots.
    pub fn new(capacity: usize) -> Self {
        Self { records: vec![DecalRecord::default(); capacity], free_scan: 0, high_water: 0, active: 0, next_salt: 0, valid: false }
    }

    fn live(&self, i: i32) -> bool {
        usize::try_from(i).ok().and_then(|i| self.records.get(i)).is_some_and(DecalRecord::live)
    }

    /// The handle of slot `i`, from the salt stored there.
    pub fn handle_of(&self, i: usize) -> DatumHandle {
        DatumHandle::new(self.records[i].salt, i as u32)
    }

    /// The slot a handle names: its index half. Past the capacity it
    /// panics with the handle, as retail would read past the array.
    pub fn index(&self, handle: u32) -> usize {
        let i = (handle & 0xffff) as usize;
        assert!(i < self.records.len(), "decals: handle {handle:#010x} names a slot past the record array");
        i
    }

    pub fn at(&self, handle: u32) -> &DecalRecord {
        &self.records[self.index(handle)]
    }

    pub fn at_mut(&mut self, handle: u32) -> &mut DecalRecord {
        let i = self.index(handle);
        &mut self.records[i]
    }

    /// `data_next_index`: the first live slot at or after `start`, below the
    /// high-water mark.
    pub fn next_live(&self, start: i32) -> Option<usize> {
        if start < 0 {
            return None;
        }
        (start..self.high_water).find(|&i| self.live(i)).map(|i| i as usize)
    }

    /// `datum_new`: the lowest free slot at or above the scan start, else
    /// the high-water slot; zeroed and salted.
    pub fn new_datum(&mut self) -> Option<DatumHandle> {
        let mut slot = None;
        let mut i = self.free_scan;
        if i < self.high_water {
            loop {
                if !self.live(i) {
                    slot = Some(i);
                    break;
                }
                i += 1;
                if i >= self.high_water {
                    break;
                }
            }
        }
        let slot = match slot {
            Some(s) => s,
            None => {
                let hw = self.high_water;
                if hw < 0 || hw as usize >= self.records.len() {
                    return None;
                }
                hw
            }
        };
        self.active += 1;
        self.free_scan = slot + 1;
        if slot >= self.high_water {
            self.high_water = slot + 1;
        }
        let salt = self.next_salt;
        self.next_salt = salt.wrapping_add(1);
        if self.next_salt == 0xffff {
            self.next_salt = SALT_WRAP;
        }
        let i = slot as usize;
        self.records[i] = DecalRecord { salt, ..DecalRecord::default() };
        Some(DatumHandle::new(salt, i as u32))
    }

    /// `datum_delete`: the index half only, unchecked. The slot keeps its
    /// bytes but its salt.
    pub fn delete(&mut self, handle: u32) {
        let index = self.index(handle) as i32;
        self.records[index as usize].salt = 0;
        if index < self.free_scan {
            self.free_scan = index;
        }
        if index + 1 == self.high_water {
            loop {
                self.high_water -= 1;
                let below = self.high_water - 1;
                if self.high_water <= 0 || self.live(below) {
                    break;
                }
            }
        }
        self.active -= 1;
    }

    /// `data_delete_all`: every salt zeroed, the counts and scan start
    /// reset, the salt seeded again from the name.
    pub fn delete_all(&mut self) {
        self.high_water = 0;
        self.active = 0;
        self.free_scan = 0;
        self.next_salt = SALT_SEED;
        for r in &mut self.records {
            r.salt = 0;
        }
    }
}
