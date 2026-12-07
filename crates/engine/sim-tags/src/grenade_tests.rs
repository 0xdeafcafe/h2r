use super::*;
use crate::formats::TagFormat;
use crate::TagLoc;
use tags::defs::{Defs, EXTENSION_SIGNATURE, parse_fourcc};

const BASE: u32 = 0x1000;

/// A flat memory at `BASE` holding one globals tag's root and its slots, in
/// one format.
struct Mem {
    bytes: Vec<u8>,
    format: TagFormat,
}

impl TagBytes for Mem {
    fn tag_count(&self) -> u32 {
        0
    }

    fn locate(&self, _: u16) -> Result<Option<TagLoc>, Fault> {
        Ok(None)
    }

    fn read(&self, at: u32, buf: &mut [u8]) -> Result<(), Fault> {
        let len = buf.len() as u32;
        let o = at.checked_sub(BASE).ok_or(Fault::Read { at, len })? as usize;
        buf.copy_from_slice(self.bytes.get(o..o + buf.len()).ok_or(Fault::Read { at, len })?);
        Ok(())
    }

    fn format_at(&self, _: u32) -> TagFormat {
        self.format
    }
}

fn put(b: &mut [u8], at: usize, bytes: &[u8]) {
    b[at..at + bytes.len()].copy_from_slice(bytes);
}

/// A globals root with `count` slots after it: slots 0 and 1 in Halo 2's block
/// (elements of `0x2c`), the rest in the extension (elements of `0x1c`). Slot
/// `i` carries `[4, 2, 3, 2][i]` and names tags `0x100 * (i + 1) + 1..3`.
fn globals(count: i32, root_len: usize) -> Vec<u8> {
    let count = count.max(0) as usize;
    let (retail, extra) = (count.min(RETAIL_SLOTS), count.saturating_sub(RETAIL_SLOTS));
    let retail_at = GLOBALS_SIZE as usize;
    let extra_at = retail_at + retail * RETAIL_SLOT_SIZE as usize;
    let mut b = vec![0u8; extra_at + extra * SLOT_SIZE as usize];
    put(&mut b, GLOBALS_RETAIL as usize, &EXTENSION_SIGNATURE.to_le_bytes());
    put(&mut b, RETAIL_AT, &(retail as i32).to_le_bytes());
    put(&mut b, RETAIL_AT + 4, &(BASE + retail_at as u32).to_le_bytes());
    put(&mut b, GRENADES_AT, &(extra as i32).to_le_bytes());
    put(&mut b, GRENADES_AT + 4, &(BASE + extra_at as u32).to_le_bytes());
    for i in 0..count {
        // Offsets of the maximum, the throwing effect, the pickup and the projectile.
        let (e, offsets) = if i < RETAIL_SLOTS {
            (retail_at + i * RETAIL_SLOT_SIZE as usize, [0x8usize, 0x20, 0x28])
        } else {
            (extra_at + (i - RETAIL_SLOTS) * SLOT_SIZE as usize, [0x8, 0x10, 0x18])
        };
        put(&mut b, e, &[4i16, 2, 3, 2][i].to_le_bytes());
        for (k, off) in offsets.into_iter().enumerate() {
            put(&mut b, e + off, &(0x100 * (i as u32 + 1) + k as u32 + 1).to_le_bytes());
        }
    }
    b.truncate(root_len);
    b
}

#[test]
fn a_halo3_globals_tag_reads_its_four_slots_in_order() {
    let len = GLOBALS_SIZE as usize + 2 * RETAIL_SLOT_SIZE as usize + 2 * SLOT_SIZE as usize;
    let r = Mem { bytes: globals(4, len), format: TagFormat::Halo3 };
    let g = Grenades::read(&r, BASE).unwrap().unwrap();
    assert_eq!(g.slots.len(), SLOTS);
    assert_eq!(g.slots.iter().map(|s| s.maximum_count).collect::<Vec<_>>(), [4, 2, 3, 2]);
    // Slot 0 is Halo 2's block: its throwing effect, pickup and projectile.
    let frag = g.slot(0).unwrap();
    assert_eq!((frag.throwing_effect, frag.equipment, frag.projectile), (TagRef::new(0x101), TagRef::new(0x102), TagRef::new(0x103)));
    let spike = g.slot(2).unwrap();
    assert_eq!(spike.throwing_effect, TagRef::new(0x301));
    assert_eq!(spike.equipment, TagRef::new(0x302));
    assert_eq!(spike.projectile, TagRef::new(0x303));
    assert_eq!(g.slot(3).unwrap().projectile, TagRef::new(0x403));
    assert_eq!(g.slot(4), None);
}

/// A Halo 2 or Halo 1 globals tag has no slots to read, whatever follows its
/// retail root.
#[test]
fn a_retail_globals_tag_has_no_halo3_slots() {
    for format in [TagFormat::Halo2, TagFormat::Halo1] {
        let len = GLOBALS_SIZE as usize + 2 * RETAIL_SLOT_SIZE as usize + 2 * SLOT_SIZE as usize;
        let r = Mem { bytes: globals(4, len), format };
        assert_eq!(Grenades::read(&r, BASE).unwrap(), None, "{format:?}");
    }
}

#[test]
fn an_empty_block_reads_no_slots_and_a_short_root_is_a_fault() {
    let r = Mem { bytes: globals(0, GLOBALS_SIZE as usize), format: TagFormat::Halo3 };
    assert!(Grenades::read(&r, BASE).unwrap().unwrap().slots.is_empty());
    let r = Mem { bytes: globals(0, GLOBALS_RETAIL as usize), format: TagFormat::Halo3 };
    assert!(matches!(Grenades::read(&r, BASE), Err(Fault::Read { .. })));
}

#[test]
fn more_slots_than_a_block_holds_is_a_fault() {
    let len = GLOBALS_SIZE as usize + 2 * RETAIL_SLOT_SIZE as usize + 5 * SLOT_SIZE as usize;
    let mut bytes = globals(4, len);
    put(&mut bytes, GRENADES_AT, &3i32.to_le_bytes());
    let r = Mem { bytes, format: TagFormat::Halo3 };
    assert!(matches!(Grenades::read(&r, BASE), Err(Fault::Count { count: 3, .. })));
}

/// The offsets above are the definitions' (`matg.txt`).
#[test]
fn the_offsets_are_the_definitions() {
    let defs = Defs::builtin();
    let g = defs.group(parse_fourcc("matg").unwrap()).unwrap();
    assert_eq!((g.retail, g.size), (Some(GLOBALS_RETAIL), GLOBALS_SIZE));
    assert_eq!(g.field("extension_signature").unwrap().offset, GLOBALS_RETAIL);
    assert_eq!(g.field("h3_grenades").unwrap().offset as usize, GRENADES_AT);
    assert_eq!(g.field("grenades").unwrap().offset as usize, RETAIL_AT);
    let retail = g.child("grenades").unwrap();
    assert_eq!(retail.size, RETAIL_SLOT_SIZE);
    for (name, offset) in [("maximum_count", 0x0), ("throwing_effect", 0x4), ("equipment", 0x1c), ("projectile", 0x24)] {
        assert_eq!(retail.field(name).unwrap().offset, offset, "retail {name}");
    }
    let slot = g.child("h3_grenades").unwrap();
    assert_eq!(slot.size, SLOT_SIZE);
    for (name, offset) in [("maximum_count", 0x0), ("throwing_effect", 0x4), ("equipment", 0xc), ("projectile", 0x14)] {
        assert_eq!(slot.field(name).unwrap().offset, offset, "{name}");
    }
}
