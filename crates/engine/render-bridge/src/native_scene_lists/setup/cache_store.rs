//! The frame path's lighting records, held by the setup itself
//! (docs/engine/frame-scene/frame-scene.md, "6.1 Object planning on the
//! render thread").
//!
//! Retail keeps one `0x100`-byte record an object in the lighting cache
//! (`[0x00509434]`, made by `0x0003ddd0`), and the setup reads and writes
//! it: the per-view LOD byte and permutation row, the saved palette and its
//! token, the light copy the refresh makes, the last-used stamp. The frame
//! path ([`super::frame_models`]) never touches that cache. Each walk holds
//! its own records here, keyed by the object's full handle:
//!
//! | The object | Its record in the walk |
//! |---|---|
//! | published with a cache record (`ObjectRecord::cache`) | that record's bytes, as the sim left them after the view's lighting step ([`image`]) |
//! | published without one (none made yet, or one another object owns) | a new record, as `0x0003ddd0` makes it (`object_lighting::init`, `colours_at`) |
//! | not published | none: the walk stops (`LightingRefusal::Unpublished`), a gap the caller logs once |
//!
//! An object the walk reaches twice (an overlay pass, then the base)
//! finds the record the first pass left, as in retail. The per-view LOD
//! byte and permutation row then take the bytes the object's last frame
//! left ([`super::lod_carry`]); the rest of the record goes with the walk.
//!
//! The setup's code reads and writes a record at its address in a window
//! of the walk's overlay ([`WINDOW`], [`super::staged::Staged::holding`]):
//! the setup's ports, the record writer and the item build are the guest's
//! too, and take the record as an address. No address in the window is
//! the guest's, and nothing written there reaches the sim.

use super::*;
use frame_scene::object_state::{CacheRecord, ObjectRecords};

/// The first record's address. The window is no guest data's: the Xbox
/// maps its boot flash at the top of the space, which the game never
/// reads.
pub(super) const WINDOW: u32 = 0xffe0_0000;
/// A record's size (`0x0003ddd0`'s stride).
pub(super) const RECORD: u32 = 0x100;
/// The records a walk may hold: the window's size over [`RECORD`].
const LIMIT: usize = 0x1000;

/// One walk's records, over the records the sim published for its view.
pub(super) struct Records<'a> {
    published: &'a ObjectRecords,
    /// The walk's records in the order it made them: each one's object
    /// and its bytes. A record's address is its place here.
    slots: Vec<(u32, Box<[u8; RECORD as usize]>)>,
}

impl<'a> Records<'a> {
    pub(super) fn new(published: &'a ObjectRecords) -> Self {
        Self { published, slots: Vec::new() }
    }

    pub(super) fn published(&self) -> &'a ObjectRecords {
        self.published
    }

    /// The address of `handle`'s record, once the walk has made it.
    pub(super) fn find(&self, handle: u32) -> Option<u32> {
        self.slots.iter().position(|(h, _)| *h == handle).map(address)
    }

    /// Gives `handle` a record of `bytes`; its address.
    pub(super) fn insert(&mut self, handle: u32, bytes: Box<[u8; RECORD as usize]>) -> Result<u32> {
        if self.slots.len() == LIMIT {
            return Err(Refusal::Layout);
        }
        self.slots.push((handle, bytes));
        Ok(address(self.slots.len() - 1))
    }

    /// The record and offset `len` bytes at `addr` lie in: `None` outside
    /// the window, `Some(None)` for a span no record holds whole.
    fn locate(&self, addr: u32, len: usize) -> Option<Option<(usize, usize)>> {
        if addr < WINDOW {
            return None;
        }
        let from = addr - WINDOW;
        let slot = (from / RECORD) as usize;
        let offset = (from % RECORD) as usize;
        Some((slot < self.slots.len() && offset + len <= RECORD as usize).then_some((slot, offset)))
    }

    /// Reads a record's bytes: `None` when `addr` is outside the window.
    pub(super) fn read(&self, addr: u32, buf: &mut [u8]) -> Option<std::result::Result<(), MemFault>> {
        let (slot, offset) = match self.locate(addr, buf.len())? {
            Some(at) => at,
            None => return Some(Err(MemFault { addr, len: buf.len() as u32, write: false })),
        };
        buf.copy_from_slice(&self.slots[slot].1[offset..offset + buf.len()]);
        Some(Ok(()))
    }

    /// Writes a record's bytes: `None` when `addr` is outside the window.
    pub(super) fn write(&mut self, addr: u32, buf: &[u8]) -> Option<std::result::Result<(), MemFault>> {
        let (slot, offset) = match self.locate(addr, buf.len())? {
            Some(at) => at,
            None => return Some(Err(MemFault { addr, len: buf.len() as u32, write: true })),
        };
        self.slots[slot].1[offset..offset + buf.len()].copy_from_slice(buf);
        Some(Ok(()))
    }
}

fn address(slot: usize) -> u32 {
    WINDOW + slot as u32 * RECORD
}

/// A published record's bytes at the offsets the setup reads them:
/// sample count `+2`, lit byte `+3`, owner `+4`, the sample and use stamps
/// `+8` and `+0xc`, the sample `+0x1c`, the lighting copy `+0x44`, each
/// view's LOD byte `+0xbc` and permutation row `+0xc0`. The bytes the
/// sim does not publish are 0, which the setup never reads.
pub(super) fn image(record: &CacheRecord) -> Box<[u8; RECORD as usize]> {
    let mut bytes = Box::new([0u8; RECORD as usize]);
    bytes[2] = record.sampled;
    bytes[3] = record.lit;
    bytes[4..8].copy_from_slice(&record.owner.to_le_bytes());
    bytes[8..0xc].copy_from_slice(&record.sampled_at.to_le_bytes());
    bytes[0xc..0x10].copy_from_slice(&record.used_at.to_le_bytes());
    bytes[0x1c..0x1c + record.sample.len()].copy_from_slice(&record.sample);
    bytes[0x44..0x44 + record.lighting.len()].copy_from_slice(&record.lighting);
    bytes[0xbc..0xc0].copy_from_slice(&record.lod);
    for (view, row) in record.history.iter().enumerate() {
        bytes[0xc0 + 0x10 * view..0xd0 + 0x10 * view].copy_from_slice(row);
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;
    use frame_scene::object_state::{LightClass, ObjectRecord, RECORD_LIGHTING_BYTES, SAMPLE_BYTES, ViewRecord};

    fn cache() -> CacheRecord {
        let mut lighting = [0u8; RECORD_LIGHTING_BYTES];
        lighting[0..4].copy_from_slice(&0x7100_0000u32.to_le_bytes());
        lighting[0x32] = 0x99;
        let mut sample = [0u8; SAMPLE_BYTES];
        sample[0] = 0x55;
        let mut history = [[0u8; 16]; 4];
        history[2][3] = 9;
        CacheRecord {
            handle: 0x7a00_0001,
            owner: 0x7100_0000,
            sampled_at: 21,
            used_at: 22,
            sampled: 1,
            lit: 1,
            sample,
            lighting,
            lod: [3, u8::MAX, 1, u8::MAX],
            history,
        }
    }

    /// The image holds each published field at the offset the setup reads
    /// it from (`0x0003ddd0`'s record).
    #[test]
    fn a_published_record_reads_back_at_the_setups_offsets() {
        let bytes = image(&cache());
        let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
        assert_eq!((bytes[2], bytes[3]), (1, 1));
        assert_eq!((word(4), word(8), word(0xc)), (0x7100_0000, 21, 22));
        assert_eq!(bytes[0x1c], 0x55);
        assert_eq!(word(0x44), 0x7100_0000);
        assert_eq!(bytes[0x44 + 0x32], 0x99, "the lighting copy's byte +0x76");
        assert_eq!(bytes[0xbc..0xc0], [3, u8::MAX, 1, u8::MAX]);
        assert_eq!(bytes[0xc0 + 0x20 + 3], 9, "view 2's row");
    }

    /// Records sit one after another in the window; a span outside a
    /// record faults, and an address below the window is not the store's.
    #[test]
    fn the_window_answers_each_record_by_address_and_nothing_else() {
        let published = ObjectRecords::new(
            ViewRecord::default(),
            vec![ObjectRecord {
                handle: 0x7100_0000,
                parent: u32::MAX,
                class: LightClass::Own,
                cache: Some(cache()),
                extra_resident: Some(false),
                pass: Some(frame_scene::LightPass::Refreshed),
                light: None,
                functions: Default::default(),
            }],
        );
        let mut records = Records::new(&published);
        assert_eq!(records.find(0x7100_0000), None);
        let first = records.insert(0x7100_0000, image(&cache())).unwrap();
        let second = records.insert(0x7100_0001, Box::new([0; RECORD as usize])).unwrap();
        assert_eq!((first, second), (WINDOW, WINDOW + RECORD));
        assert_eq!(records.find(0x7100_0001), Some(second));
        let mut word = [0u8; 4];
        records.read(first + 4, &mut word).unwrap().unwrap();
        assert_eq!(u32::from_le_bytes(word), 0x7100_0000);
        records.write(second + 0xbc, &[2]).unwrap().unwrap();
        let mut byte = [0u8; 1];
        records.read(second + 0xbc, &mut byte).unwrap().unwrap();
        assert_eq!(byte, [2]);
        assert!(records.read(first + 0xfe, &mut word).unwrap().is_err(), "across two records");
        assert!(records.read(WINDOW + 2 * RECORD, &mut word).unwrap().is_err(), "no third record");
        assert!(records.read(WINDOW - 4, &mut word).is_none(), "below the window");
        assert!(records.published().get(0x7100_0000).is_some());
    }
}
