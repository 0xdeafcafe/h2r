use super::*;
use crate::formats::TagFormat;
use crate::TagLoc;
use tags::defs::{Defs, EXTENSION_SIGNATURE, parse_fourcc};

const BASE: u32 = 0x1000;

/// A flat memory at `BASE` holding one device tag's root, in one format.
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

/// A machine root of `len` bytes: a door, Halo 3's six flag bits, and the
/// extension's words where `len` reaches them.
fn machine_bytes(len: usize) -> Vec<u8> {
    let mut b = vec![0u8; len];
    put(&mut b, 0xbc, &1u32.to_le_bytes());
    for (i, v) in [0.0f32, 900.0, 0.667, 2.857, 0.0, 900.0].into_iter().enumerate() {
        put(&mut b, 0xc0 + 4 * i, &v.to_le_bytes());
    }
    put(&mut b, 0xd8, &1u16.to_le_bytes());
    put(&mut b, 0x10c, &0.2f32.to_le_bytes());
    put(&mut b, 0x118, &2.0f32.to_le_bytes());
    put(&mut b, 0x11c, &0u16.to_le_bytes());
    put(&mut b, 0x11e, &0x3fu16.to_le_bytes());
    put(&mut b, 0x120, &1.5f32.to_le_bytes());
    put(&mut b, 0x124, &0.0f32.to_le_bytes());
    put(&mut b, 0x128, &0.6f32.to_le_bytes());
    put(&mut b, 0x12c, &1u16.to_le_bytes());
    put(&mut b, 0x12e, &(-1i16).to_le_bytes());
    put(&mut b, 0x130, &1u16.to_le_bytes());
    if len >= 0x13c {
        put(&mut b, 0x134, &EXTENSION_SIGNATURE.to_le_bytes());
        put(&mut b, 0x138, &5u32.to_le_bytes());
    }
    b
}

#[test]
fn a_halo3_machine_reads_the_retail_fields_and_the_extension() {
    let r = Mem { bytes: machine_bytes(MACHINE_SIZE as usize), format: TagFormat::Halo3 };
    let m = Machine::read(&r, BASE).unwrap();
    assert_eq!(m.machine_type, 0);
    assert_eq!(m.door_open_time, 1.5);
    assert_eq!(m.door_occlusion_bounds, [0.0, 0.6]);
    assert_eq!((m.collision_response, m.elevator_node, m.pathfinding_policy), (1, -1, 1));
    assert_eq!(m.device.rates, [0.0, 900.0, 0.667, 2.857, 0.0, 900.0]);
    assert_eq!((m.device.lightmap_flags, m.device.delay_time, m.device.activation_radius), (1, 0.2, 2.0));
    assert!(m.device.position_loops());
    assert_eq!(m.device.h3, Some(H3Device { device_flags: 5 }));
    assert!(m.device.allow_interpolation());
    assert_eq!(m.shared_flags(), machine_flags::SHARED);
    assert_eq!(m.h3_flags(), machine_flags::H3, "Halo 3's bits 3 to 5 are read for a Halo 3 tag");
}

/// A Halo 2 or Halo 1 machine whose word holds bits 3 to 5 (nothing retail
/// does) never has them read, and its root's end is the retail `0x134`: the
/// bytes after it are not the extension, even a signature word.
#[test]
fn a_retail_machine_has_no_halo3_bits_and_no_extension() {
    for format in [TagFormat::Halo2, TagFormat::Halo1] {
        let mut bytes = machine_bytes(MACHINE_SIZE as usize);
        put(&mut bytes, 0x134, &EXTENSION_SIGNATURE.to_le_bytes());
        let r = Mem { bytes, format };
        let m = Machine::read(&r, BASE).unwrap();
        assert_eq!(m.device.h3, None, "{format:?}");
        assert!(!m.device.allow_interpolation());
        assert_eq!(m.flags, 0x3f, "the word is as written");
        assert_eq!(m.shared_flags(), machine_flags::SHARED);
        assert_eq!(m.h3_flags(), 0, "{format:?}: the rule applies to Halo 3 machines only");
    }
}

/// A retail machine at the end of the source reads: nothing past its
/// `0x134` bytes is touched.
#[test]
fn a_retail_machine_at_the_end_of_the_source_reads() {
    let r = Mem { bytes: machine_bytes(0x134), format: TagFormat::Halo2 };
    let m = Machine::read(&r, BASE).unwrap();
    assert_eq!(m.door_open_time, 1.5);
    assert_eq!(m.device.h3, None);
}

/// A Halo 3 tag has its whole root: a short source is a fault, not zeros.
#[test]
fn a_halo3_machine_with_a_short_root_is_a_fault() {
    let r = Mem { bytes: machine_bytes(0x134), format: TagFormat::Halo3 };
    assert!(matches!(Machine::read(&r, BASE), Err(Fault::Read { .. })));
}

#[test]
fn a_control_reads_its_fields_and_the_extension_by_format() {
    let mut b = vec![0u8; 0x148];
    put(&mut b, 0xc4, &900.0f32.to_le_bytes());
    put(&mut b, 0x11c, &1u16.to_le_bytes());
    put(&mut b, 0x11e, &1u16.to_le_bytes());
    put(&mut b, 0x120, &3.5f32.to_le_bytes());
    put(&mut b, 0x124, &0x166bu32.to_le_bytes());
    put(&mut b, 0x140, &EXTENSION_SIGNATURE.to_le_bytes());
    put(&mut b, 0x144, &4u32.to_le_bytes());
    let h3 = Control::read(&Mem { bytes: b.clone(), format: TagFormat::Halo3 }, BASE).unwrap();
    assert_eq!((h3.control_type, h3.control_trigger, h3.control_value), (1, 1, 3.5));
    assert_eq!(h3.action_string, StringId(0x166b));
    assert_eq!(h3.device.rates[1], 900.0);
    assert_eq!(h3.device.h3, Some(H3Device { device_flags: 4 }));
    assert!(h3.device.allow_interpolation() && !h3.device.position_loops());
    b.truncate(0x140);
    let h2 = Control::read(&Mem { bytes: b, format: TagFormat::Halo2 }, BASE).unwrap();
    assert_eq!(h2.device.h3, None);
    assert_eq!(h2.action_string, StringId(0x166b));
}

/// The offsets above are the definitions' (`devi.txt`).
#[test]
fn the_offsets_are_the_definitions() {
    let defs = Defs::builtin();
    let group = |g: &str| defs.group(parse_fourcc(g).unwrap()).unwrap();
    let at = |g: &str, name: &str| group(g).field(name).unwrap_or_else(|| panic!("{name}")).offset;
    let m = group("mach");
    assert_eq!((m.retail, m.size), (Some(MACHINE_RETAIL), MACHINE_SIZE));
    for (name, offset) in [
        ("machine_type", 0x11c),
        ("machine_flags", 0x11e),
        ("door_open_time", 0x120),
        ("door_occlusion_bounds", 0x124),
        ("collision_response", 0x12c),
        ("elevator_node", 0x12e),
        ("pathfinding_policy", 0x130),
        ("extension_signature", MACHINE_RETAIL),
        ("h3_device_flags", MACHINE_RETAIL + 4),
    ] {
        assert_eq!(at("mach", name), offset, "mach {name}");
    }
    let c = group("ctrl");
    assert_eq!((c.retail, c.size), (Some(CONTROL_RETAIL), CONTROL_SIZE));
    for (name, offset) in [
        ("control_type", 0x11c),
        ("control_trigger", 0x11e),
        ("control_value", 0x120),
        ("action_string", 0x124),
        ("extension_signature", CONTROL_RETAIL),
        ("h3_device_flags", CONTROL_RETAIL + 4),
    ] {
        assert_eq!(at("ctrl", name), offset, "ctrl {name}");
    }
    // The shared device layer: the embedded struct starts at 0.
    assert_eq!(at("mach", "devi"), 0);
    let flags = machine_flags::H3_PORTAL_BLOCKER | machine_flags::H3_NOT_PATHFINDING_MOBILE | machine_flags::H3_DEFAULT_OCCLUSION_BOUNDS;
    assert_eq!(flags, machine_flags::H3);
    assert_eq!(machine_flags::SHARED | machine_flags::H3, 0x3f);
}
