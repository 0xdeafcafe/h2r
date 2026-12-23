use crate::generated::{Bipd, Hlmt, Jpt, SIM_GROUPS, Vehi, Weap};
use crate::{Fault, StringId, TagBytes, TagLoc, TagStore};
use sim_core::Epoch;
use std::cell::RefCell;
use std::sync::Mutex;

/// The format table is the process's: the tests that install one take turns.
static FORMATS: Mutex<()> = Mutex::new(());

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

#[test]
fn phantom_shape_layout_keeps_all_four_multispheres() {
    use crate::generated::layout::VehiPhantomShapes as Shape;

    let counts = [
        Shape::NUMBER_OF_SPHERES,
        Shape::MULTISPHERE_1_NUMBER_OF_SPHERES,
        Shape::MULTISPHERE_2_NUMBER_OF_SPHERES,
        Shape::MULTISPHERE_3_NUMBER_OF_SPHERES,
    ];
    assert_eq!(counts.map(|field| field.offset), [0x6c, 0xfc, 0x18c, 0x21c]);
    for (child, count) in counts.iter().enumerate() {
        let (prefix, radius) = if child == 0 {
            (String::new(), "w_sphere")
        } else {
            (format!("multisphere_{child}_"), "sphere_radius")
        };
        for sphere in 0..8 {
            let at = count.offset + 4 + sphere * 0x10;
            for (name, offset, size) in [
                (format!("{prefix}sphere_{sphere}"), at, 12),
                (format!("{prefix}{radius}_{sphere}"), at + 12, 4),
            ] {
                let field = Shape::FIELDS.iter().find(|f| f.name == name).expect(&name);
                assert_eq!((field.offset, field.size), (offset, size), "{name}");
            }
        }
    }
}

#[test]
fn projectile_and_object_flags_keep_separate_offsets() {
    use crate::generated::layout::{Obje, Proj};

    assert_eq!(Proj::FLAGS, Obje::FLAGS);
    assert_eq!(Proj::FLAGS.offset, 0x2);
    assert_eq!(Proj::PROJ_FLAGS.offset, 0xbc);
}

/// `generated.rs` is what `tags::rustgen` writes from the definitions:
/// run `cargo xtask tags-gen` when this fails.
#[test]
fn generated_file_is_current() {
    let text = tags::rustgen::generate(
        tags::defs::Defs::builtin(),
        tags::rustgen::SIM_GROUPS,
        tags::rustgen::LAZY_GROUPS,
        tags::rustgen::SIM_LAYERS,
        tags::rustgen::GUEST_VIEWS,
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
    let _turn = FORMATS.lock().unwrap_or_else(|e| e.into_inner());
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

const BIPD: [u8; 4] = *b"bipd";
const HLMT: [u8; 4] = *b"hlmt";
const JPT: [u8; 4] = *b"jpt!";

/// Halo 2 tags whose roots end at their retail sizes (`bipd` `0x314`,
/// `hlmt` `0xfc`, `jpt!` `0xc8`): the bytes after each (another block's, a
/// signature word even) are never read as the extension.
#[test]
fn retail_tags_read_no_extension_from_the_bytes_after_their_roots() {
    let mut ram = Ram::new();
    let epoch = Epoch::new();
    let bipd = ram.tag(13, 1, BIPD, BASE + 0x400);
    let hlmt = ram.tag(14, 1, HLMT, BASE + 0x800);
    let jpt = ram.tag(15, 1, JPT, BASE + 0xa00);
    for (at, retail) in [(0x400, 0x314), (0x800, 0xfc), (0xa00, 0xc8)] {
        ram.put32(BASE + at + retail, crate::EXTENSION_SIGNATURE);
        ram.put32(BASE + at + retail + 4, 3);
        ram.put32(BASE + at + retail + 8, 0x3fc0_0000);
    }
    ram.put_f32(BASE + 0x400 + 0x1f8, 4.5);
    let mut store = TagStore::new();
    let b = store.get::<Bipd>(&ram, &epoch, bipd).unwrap().unwrap();
    assert_eq!(b.jump_velocity, 4.5, "the retail fields read");
    assert_eq!(b.extension_signature, 0, "the signature word is not the test");
    assert_eq!(b.h3_flags_2, 0);
    assert_eq!(b.climb_inflection_angle, 0.0);
    assert_eq!(b.gravity_scale, 0.0);
    let h = store.get::<Hlmt>(&ram, &epoch, hlmt).unwrap().unwrap();
    assert_eq!(h.extension_signature, 0);
    assert_eq!(h.h3_damage_flags, 0);
    assert!(h.new_damage_info.is_empty(), "no block: its count word is zero");
    let j = store.get::<Jpt>(&ram, &epoch, jpt).unwrap().unwrap();
    assert_eq!(j.extension_signature, 0);
    assert_eq!(j.h3_flags, 0);
    assert_eq!(j.h3_custom_response_label, StringId(0));
}

/// A root that is the last bytes of the source decodes for each group:
/// nothing past it is read.
#[test]
fn retail_tags_at_the_end_of_the_source_decode() {
    let mut ram = Ram::new();
    let epoch = Epoch::new();
    let bipd = ram.tag(16, 1, BIPD, BASE + 0x4000 - 0x314);
    let hlmt = ram.tag(17, 1, HLMT, BASE + 0x4000 - 0xfc);
    let jpt = ram.tag(18, 1, JPT, BASE + 0x4000 - 0xc8);
    let mut store = TagStore::new();
    assert_eq!(store.get::<Bipd>(&ram, &epoch, bipd).unwrap().unwrap().extension_signature, 0);
    assert_eq!(store.get::<Hlmt>(&ram, &epoch, hlmt).unwrap().unwrap().extension_signature, 0);
    assert_eq!(store.get::<Jpt>(&ram, &epoch, jpt).unwrap().unwrap().extension_signature, 0);
}

/// A `bipd`, `hlmt` and `jpt!` the loaded map's format table marks as
/// Halo 3's read their whole roots, the extensions included. The datums
/// are this test's own: the table is the process's.
#[test]
fn halo3_tags_read_their_extensions_by_the_format_table() {
    use crate::formats::{self, FormatTable, TagFormat};
    let _turn = FORMATS.lock().unwrap_or_else(|e| e.into_inner());
    let mut ram = Ram::new();
    let epoch = Epoch::new();
    let bipd = ram.tag(10, 0x3e10, BIPD, BASE + 0x400);
    let hlmt = ram.tag(11, 0x3e11, HLMT, BASE + 0x800);
    let jpt = ram.tag(12, 0x3e12, JPT, BASE + 0xa00);
    // The bipd: the retail root keeps its fields; the extension past 0x314.
    ram.put_f32(BASE + 0x400 + 0x1f8, 4.5);
    ram.put32(BASE + 0x400 + 0x318, 0x10);
    ram.put_f32(BASE + 0x400 + 0x31c, 0.5);
    ram.put_f32(BASE + 0x400 + 0x320, 1.25);
    ram.put_f32(BASE + 0x400 + 0x324, 2.0);
    ram.put_f32(BASE + 0x400 + 0x328, 0.8);
    ram.put32(BASE + 0x400 + 0x32c, 3);
    // Halo 2's own word, `unit` +0x128: Halo 3's stunned movement threshold.
    ram.put_f32(BASE + 0x400 + 0x128, 0.35);
    ram.put_f32(BASE + 0x400 + 0x330, 6.0);
    ram.put_f32(BASE + 0x400 + 0x344, 0.4);
    ram.put_f32(BASE + 0x400 + 0x35c, 9.0);
    // The hlmt: the Halo 3 damage flags past the root, and Halo 2's damage
    // information block (+0x60) holding the numbers both games share: one
    // element, with one damage section.
    ram.put32(BASE + 0x800 + 0x100, 0x5);
    ram.put32(BASE + 0x800 + 0x60, 1);
    ram.put32(BASE + 0x800 + 0x64, BASE + 0x1000);
    ram.put32(BASE + 0x1000, 0x84);
    ram.put_f32(BASE + 0x1000 + 0x28, 45.0);
    ram.put_f32(BASE + 0x1000 + 0x8c, 70.0);
    ram.put_f32(BASE + 0x1000 + 0x9c, 5.0);
    ram.put32(BASE + 0x1000 + 0xbc, 1);
    ram.put32(BASE + 0x1000 + 0xc0, BASE + 0x1200);
    ram.put_f32(BASE + 0x1000 + 0xd0, 14.0);
    ram.put32(BASE + 0x1200 + 0x4, 0x2);
    ram.put_f32(BASE + 0x1200 + 0x8, 100.0);
    ram.put_f32(BASE + 0x1200 + 0x24, 1.5);
    ram.put_f32(BASE + 0x1200 + 0x28, 2.5);
    // The jpt!: Halo 2's own stun words, Halo 3's area past 0xc8, and the
    // bytes of Halo 1's area, which a Halo 3 tag never reads.
    ram.put32(BASE + 0xa00 + 0xcc, 0x4000);
    ram.put_f32(BASE + 0xa00 + 0x34, 0.25);
    ram.put_f32(BASE + 0xa00 + 0x38, 0.75);
    ram.put32(BASE + 0xa00 + 0xd0, 0x5678);
    ram.put_f32(BASE + 0xa00 + 0xd8, 3.0);
    ram.put32(BASE + 0xa00 + 0x118, 0x4831_0005);
    ram.put_f32(BASE + 0xa00 + 0x11c, 2.5);
    formats::install(
        [(bipd, TagFormat::Halo3), (hlmt, TagFormat::Halo3), (jpt, TagFormat::Halo3)]
            .into_iter()
            .collect::<FormatTable>(),
    );
    let mut store = TagStore::new();
    let b = store.get::<Bipd>(&ram, &epoch, bipd).unwrap();
    let h = store.get::<Hlmt>(&ram, &epoch, hlmt).unwrap();
    let j = store.get::<Jpt>(&ram, &epoch, jpt).unwrap();
    formats::install(FormatTable::new());
    let (b, h, j) = (b.unwrap(), h.unwrap(), j.unwrap());
    assert_eq!(b.extension_signature, 0, "no signature needed");
    assert_eq!(b.jump_velocity, 4.5);
    assert_eq!(b.h3_flags_2, 0x10);
    assert_eq!(b.climb_inflection_angle, 0.5);
    assert_eq!(b.airborne_reaction_time_scale, 1.25);
    assert_eq!(b.ground_adhesion_velocity_scale, 2.0);
    assert_eq!(b.gravity_scale, 0.8);
    assert_eq!(b.flying_flags, 3);
    assert_eq!(b.unit.stunned_movement_threshold, 0.35);
    assert_eq!(b.ground_normal_dampening, 6.0);
    assert_eq!(b.foot_roll_maximum, 0.4);
    assert_eq!(b.pivot_offset_dampening, 9.0);
    assert_eq!(h.h3_damage_flags, 0x5);
    assert_eq!(h.new_damage_info.len(), 1);
    let info = &h.new_damage_info[0];
    assert_eq!(info.flags, 0x84);
    assert_eq!(info.maximum_vitality, 45.0);
    assert_eq!(info.maximum_shield_vitality, 70.0);
    assert_eq!(info.shield_recharge_time, 5.0);
    assert_eq!(info.shield_recharge_velocity, 14.0);
    assert_eq!(info.damage_sections.len(), 1);
    assert_eq!(info.damage_sections[0].flags, 2);
    assert_eq!(info.damage_sections[0].vitality_percentage, 100.0);
    assert_eq!(info.damage_sections[0].stun_time, 1.5);
    assert_eq!(info.damage_sections[0].recharge_time, 2.5);
    assert_eq!(j.h3_flags, 0x4000);
    assert_eq!(j.stun, 0.25);
    assert_eq!(j.maximum_stun, 0.75);
    assert_eq!(j.h3_custom_response_label, StringId(0x5678));
    assert_eq!(j.h3_area_of_effect_spike_damage_bump, 3.0);
    assert_eq!((j.h1_damage_category, j.h1_death_impulse), (0, 0.0), "Halo 1's area is a Halo 1 tag's");
}

/// A `jpt!` the loaded map's format table marks as Halo 1's reads the
/// whole root, Halo 1's area included, and never Halo 3's: the bytes there
/// stay zeros for it. A Halo 3 tag never reads Halo 1's.
#[test]
fn halo1_tags_read_their_own_extension_and_not_halo3s() {
    use crate::formats::{self, FormatTable, TagFormat};
    let _turn = FORMATS.lock().unwrap_or_else(|e| e.into_inner());
    let mut ram = Ram::new();
    let epoch = Epoch::new();
    let jpt = ram.tag(19, 0x3e13, JPT, BASE + 0xa00);
    ram.put_f32(BASE + 0xa00 + 0x34, 0.25);
    ram.put32(BASE + 0xa00 + 0xcc, 0x4000);
    ram.put32(BASE + 0xa00 + 0xd0, 0x5678);
    ram.put32(BASE + 0xa00 + 0x118, 0x4831_0005);
    ram.put_f32(BASE + 0xa00 + 0x11c, 2.5);
    formats::install([(jpt, TagFormat::Halo1)].into_iter().collect::<FormatTable>());
    let j = TagStore::new().get::<Jpt>(&ram, &epoch, jpt);
    formats::install(FormatTable::new());
    let j = j.unwrap().unwrap();
    assert_eq!(j.stun, 0.25, "a retail field");
    assert_eq!((j.h1_damage_category, j.h1_death_impulse), (0x4831_0005, 2.5));
    assert_eq!((j.h3_flags, j.h3_custom_response_label), (0, StringId(0)), "Halo 3's area is not read");
}

#[test]
fn the_extension_signature_is_the_definitions() {
    assert_eq!(crate::EXTENSION_SIGNATURE, tags::defs::EXTENSION_SIGNATURE);
}
