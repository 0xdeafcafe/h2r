use crate::generated::{SIM_GROUPS, Vehi, Weap};
use crate::{Fault, StringId, TagBytes, TagLoc, TagStore};
use sim_core::Epoch;
use std::cell::RefCell;

/// A flat memory at `BASE` and a tag index over it.
struct Ram {
    mem: RefCell<Vec<u8>>,
    tags: Vec<Option<TagLoc>>,
}

const BASE: u32 = 0x1000;

impl Ram {
    fn new() -> Ram {
        Ram {
            mem: RefCell::new(vec![0; 0x4000]),
            tags: Vec::new(),
        }
    }

    fn put32(&self, at: u32, v: u32) {
        let o = (at - BASE) as usize;
        self.mem.borrow_mut()[o..o + 4].copy_from_slice(&v.to_le_bytes());
    }

    fn put_f32(&self, at: u32, v: f32) {
        self.put32(at, v.to_bits());
    }

    /// A tag in slot `index`, its data `0x400` bytes at `address`.
    fn tag(&mut self, index: u16, salt: u16, group: [u8; 4], address: u32) -> u32 {
        let datum = (u32::from(salt) << 16) | u32::from(index);
        if self.tags.len() <= usize::from(index) {
            self.tags.resize(usize::from(index) + 1, None);
        }
        self.tags[usize::from(index)] = Some(TagLoc {
            datum,
            group,
            address,
        });
        datum
    }
}

impl TagBytes for Ram {
    fn tag_count(&self) -> u32 {
        self.tags.len() as u32
    }

    fn locate(&self, index: u16) -> Result<Option<TagLoc>, Fault> {
        Ok(self.tags.get(usize::from(index)).copied().flatten())
    }

    fn read(&self, at: u32, buf: &mut [u8]) -> Result<(), Fault> {
        let len = buf.len() as u32;
        let o = at.checked_sub(BASE).ok_or(Fault::Read { at, len })? as usize;
        let mem = self.mem.borrow();
        let src = mem
            .get(o..o + buf.len())
            .ok_or(Fault::Read { at, len })?;
        buf.copy_from_slice(src);
        Ok(())
    }
}

const WEAP: [u8; 4] = *b"weap";
const VEHI: [u8; 4] = *b"vehi";

#[test]
fn a_weapon_decodes_its_named_fields() {
    let mut ram = Ram::new();
    let tag = ram.tag(3, 0xe001, WEAP, BASE + 0x400);
    ram.put32(BASE + 0x400 + 0x12c, 0x0001_0000);
    ram.put32(BASE + 0x400 + 0xbc, 0x20);
    let epoch = Epoch::new();
    let mut store = TagStore::new();
    let w = store.get::<Weap>(&ram, &epoch, tag).unwrap().unwrap();
    assert_eq!(w.weapon_flags, 0x0001_0000);
    assert_eq!(w.item.flags, 0x20);
}

#[test]
fn a_vehicle_decodes_its_seat_block() {
    let mut ram = Ram::new();
    let tag = ram.tag(4, 0xe002, VEHI, BASE + 0x400);
    // Two seats at +0x1000 (count and address at +0x1c8).
    ram.put32(BASE + 0x400 + 0x1c8, 2);
    ram.put32(BASE + 0x400 + 0x1cc, BASE + 0x1000);
    ram.put32(BASE + 0x1000, 0x800);
    ram.put32(BASE + 0x1000 + 0xb0 + 8, 0x1234);
    ram.put_f32(BASE + 0x1000 + 0xb0 + 0x24, 1.5);
    ram.put_f32(BASE + 0x1000 + 0xb0 + 0x34, 2.5);
    // One powered seat.
    ram.put32(BASE + 0x400 + 0x1b8, 1);
    ram.put32(BASE + 0x400 + 0x1bc, BASE + 0x2000);
    ram.put_f32(BASE + 0x2000, 0.75);
    let epoch = Epoch::new();
    let mut store = TagStore::new();
    let v = store.get::<Vehi>(&ram, &epoch, tag).unwrap().unwrap();
    assert_eq!(v.seats.len(), 2);
    assert_eq!(v.seats[0].flags, 0x800);
    assert_eq!(v.seats[1].seat_marker_name, StringId(0x1234));
    assert_eq!(v.seats[1].acceleration_range[0], 1.5);
    assert_eq!(v.seats[1].seat_attachment_acceleration_scale, 2.5);
    assert_eq!(v.unit.powered_seats[0].driver_power_rise_time, 0.75);
}

#[test]
fn a_count_with_no_address_is_an_empty_block() {
    let mut ram = Ram::new();
    let tag = ram.tag(1, 1, VEHI, BASE);
    ram.put32(BASE + 0x1c8, 3);
    let epoch = Epoch::new();
    let v = TagStore::new().get::<Vehi>(&ram, &epoch, tag).unwrap().unwrap();
    assert!(v.seats.is_empty());
}

#[test]
fn a_tag_decodes_once_per_epoch() {
    let mut ram = Ram::new();
    let tag = ram.tag(3, 7, WEAP, BASE + 0x400);
    ram.put32(BASE + 0x400 + 0x12c, 1);
    let epoch = Epoch::new();
    let mut store = TagStore::new();
    assert_eq!(store.get::<Weap>(&ram, &epoch, tag).unwrap().unwrap().weapon_flags, 1);
    ram.put32(BASE + 0x400 + 0x12c, 2);
    assert_eq!(store.get::<Weap>(&ram, &epoch, tag).unwrap().unwrap().weapon_flags, 1);
    assert_eq!(store.len(), 1);
    epoch.bump();
    assert_eq!(store.get::<Weap>(&ram, &epoch, tag).unwrap().unwrap().weapon_flags, 2);
    assert_eq!(store.len(), 1);
}

#[test]
fn a_tag_write_decodes_that_tag_again() {
    let mut ram = Ram::new();
    let a = ram.tag(3, 7, WEAP, BASE + 0x400);
    let b = ram.tag(4, 7, WEAP, BASE + 0x800);
    ram.put32(BASE + 0x400 + 0x12c, 1);
    ram.put32(BASE + 0x800 + 0x12c, 10);
    let epoch = Epoch::new();
    let mut store = TagStore::new();
    store.get::<Weap>(&ram, &epoch, a).unwrap();
    store.get::<Weap>(&ram, &epoch, b).unwrap();
    ram.put32(BASE + 0x400 + 0x12c, 2);
    ram.put32(BASE + 0x800 + 0x12c, 20);
    store.written(&ram, &epoch, a).unwrap();
    assert_eq!(store.get::<Weap>(&ram, &epoch, a).unwrap().unwrap().weapon_flags, 2);
    // The other tag was not written: its record stands.
    assert_eq!(store.get::<Weap>(&ram, &epoch, b).unwrap().unwrap().weapon_flags, 10);
}

#[test]
fn tags_that_do_not_resolve_are_none() {
    let mut ram = Ram::new();
    let tag = ram.tag(3, 7, WEAP, BASE + 0x400);
    let epoch = Epoch::new();
    let mut store = TagStore::new();
    assert!(store.get::<Weap>(&ram, &epoch, 0xffff_ffff).unwrap().is_none());
    // A stale salt, a wrong group, a slot past the count, a negative slot.
    assert!(store.get::<Weap>(&ram, &epoch, tag ^ 0x0001_0000).unwrap().is_none());
    assert!(store.get::<Vehi>(&ram, &epoch, tag).unwrap().is_none());
    assert!(store.get::<Weap>(&ram, &epoch, 0x0007_0009).unwrap().is_none());
    assert!(store.get::<Weap>(&ram, &epoch, 0x0007_8003).unwrap().is_none());
    assert!(store.get::<Weap>(&ram, &epoch, tag).unwrap().is_some());
}

#[test]
fn a_reused_slot_with_a_new_salt_is_decoded_again() {
    let mut ram = Ram::new();
    let old = ram.tag(2, 1, WEAP, BASE + 0x400);
    ram.put32(BASE + 0x400 + 0x12c, 1);
    let epoch = Epoch::new();
    let mut store = TagStore::new();
    store.get::<Weap>(&ram, &epoch, old).unwrap().unwrap();
    let new = ram.tag(2, 2, WEAP, BASE + 0x800);
    ram.put32(BASE + 0x800 + 0x12c, 5);
    assert_eq!(store.get::<Weap>(&ram, &epoch, new).unwrap().unwrap().weapon_flags, 5);
    assert!(store.get::<Weap>(&ram, &epoch, old).unwrap().is_none());
}

#[test]
fn load_all_decodes_the_simulation_groups_only() {
    let mut ram = Ram::new();
    ram.tag(0, 1, WEAP, BASE + 0x400);
    ram.tag(1, 1, *b"bitm", BASE + 0x800);
    ram.tag(2, 1, VEHI, BASE + 0xc00);
    let epoch = Epoch::new();
    let mut store = TagStore::new();
    assert_eq!(store.load_all(&ram, &epoch, SIM_GROUPS).unwrap(), 2);
    assert_eq!(store.len(), 2);
}

#[test]
fn a_read_that_faults_is_an_error_not_a_default() {
    let mut ram = Ram::new();
    let tag = ram.tag(0, 1, WEAP, BASE + 0x3f00);
    let epoch = Epoch::new();
    assert!(matches!(
        TagStore::new().get::<Weap>(&ram, &epoch, tag),
        Err(Fault::Read { .. })
    ));
}

#[test]
fn a_layer_reads_the_start_of_a_tag_of_any_group() {
    use crate::generated::Obje;
    let mut ram = Ram::new();
    let tag = ram.tag(3, 7, WEAP, BASE + 0x400);
    ram.put_f32(BASE + 0x400 + 4, 0.5);
    ram.put32(BASE + 0x400 + 0x12c, 9);
    let epoch = Epoch::new();
    let mut store = TagStore::new();
    assert_eq!(store.get::<Obje>(&ram, &epoch, tag).unwrap().unwrap().bounding_radius, 0.5);
    // The group's own record decodes beside it, in the same slot.
    assert_eq!(store.get::<Weap>(&ram, &epoch, tag).unwrap().unwrap().weapon_flags, 9);
    assert_eq!(store.len(), 1);
    // A write drops both; the layer is decoded again when asked for.
    ram.put_f32(BASE + 0x400 + 4, 0.75);
    store.written(&ram, &epoch, tag).unwrap();
    assert_eq!(store.get::<Obje>(&ram, &epoch, tag).unwrap().unwrap().bounding_radius, 0.75);
}

/// `generated.rs` is what `tags::rustgen` writes from the definitions:
/// run `cargo xtask tags-gen` when this fails.
#[test]
fn generated_file_is_current() {
    let text = tags::rustgen::generate(
        tags::defs::Defs::builtin(),
        tags::rustgen::SIM_GROUPS,
        tags::rustgen::SIM_LAYERS,
    );
    assert!(
        include_str!("generated.rs") == text,
        "src/generated.rs is stale: run `cargo xtask tags-gen`"
    );
}

/// A Halo 2 vehicle (no entry in the format table) whose root ends at the
/// retail `0x300`: the bytes after it (here another block's, as a retail
/// tag lays them out, even a signature word) are not read as the engine
/// extension; zeros stand for it.
#[test]
fn a_retail_vehicle_reads_no_extension_from_the_bytes_after_its_root() {
    let mut ram = Ram::new();
    let tag = ram.tag(2, 1, VEHI, BASE + 0x400);
    ram.put32(BASE + 0x400 + 0x300, crate::EXTENSION_SIGNATURE);
    ram.put32(BASE + 0x400 + 0x304, 3);
    ram.put_f32(BASE + 0x400 + 0x350, 9.0);
    let epoch = Epoch::new();
    let v = TagStore::new().get::<Vehi>(&ram, &epoch, tag).unwrap().unwrap();
    assert_eq!(v.extension_signature, 0, "the signature word is not the test");
    assert_eq!(v.h3_behaviours, 0);
    assert_eq!(v.vtol_drag_coefficient, 0.0);
}

/// A vehicle the loaded map's format table marks as Halo 3's reads its
/// whole root, the extension included, signature word or not. The datum is
/// this test's own: the table is the process's.
#[test]
fn a_halo3_vehicle_reads_its_extension_by_the_format_table() {
    use crate::formats::{self, FormatTable, TagFormat};
    let mut ram = Ram::new();
    let tag = ram.tag(7, 0x3e03, VEHI, BASE + 0x400);
    ram.put32(BASE + 0x400 + 0x304, 1);
    ram.put_f32(BASE + 0x400 + 0x350, 0.075);
    ram.put_f32(BASE + 0x400 + 0x33c, 1.0);
    ram.put_f32(BASE + 0x400 + 0x39c, 6.0);
    formats::install([(tag, TagFormat::Halo3)].into_iter().collect::<FormatTable>());
    assert_eq!(formats::of(tag), TagFormat::Halo3);
    assert_eq!(ram.format_at(BASE + 0x400), TagFormat::Halo3);
    assert_eq!(ram.format_at(BASE + 0x404), TagFormat::Halo2, "no tag starts there");
    let epoch = Epoch::new();
    let v = TagStore::new().get::<Vehi>(&ram, &epoch, tag).unwrap().unwrap();
    formats::install(FormatTable::new());
    assert_eq!(formats::of(tag), TagFormat::Halo2);
    assert_eq!(v.extension_signature, 0, "no signature needed");
    assert_eq!(v.h3_behaviours, 1);
    assert_eq!(v.vtol_drag_coefficient, 0.075);
    assert_eq!(v.vtol_rise_target_lag[1], 1.0);
    assert_eq!(v.chopper_boost_push, 6.0);
}

/// A retail vehicle whose root is the last bytes of the source decodes:
/// nothing past it is read.
#[test]
fn a_retail_vehicle_at_the_end_of_the_source_decodes() {
    let mut ram = Ram::new();
    let tag = ram.tag(3, 1, VEHI, BASE + 0x4000 - 0x300);
    let epoch = Epoch::new();
    let v = TagStore::new().get::<Vehi>(&ram, &epoch, tag).unwrap().unwrap();
    assert_eq!(v.extension_signature, 0);
}

#[test]
fn the_extension_signature_is_the_definitions() {
    assert_eq!(crate::EXTENSION_SIGNATURE, tags::defs::EXTENSION_SIGNATURE);
}
