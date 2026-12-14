use h1_store::Refs;
use map::build::FixupKind;
use map::{FourCC, TagId};
use tags::defs::EXTENSION_SIGNATURE;
use tags::repo::TagKey;

use super::*;
use crate::objects::{CONTROL_TYPE, CRATE_TYPE, Header, MACHINE_TYPE, TERMINAL_TYPE, device_root, device_root_with, halo2_object_type, object_root};

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

fn f32_at(b: &[u8], at: usize) -> f32 {
    f32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

fn ids() -> (TagId, TagId) {
    let mut refs = Refs::new();
    let hlmt = refs.id(&TagKey::new(FourCC(*b"hlmt"), "halo3\\objects\\test\\test"));
    let mode = refs.id(&TagKey::new(FourCC(*b"mode"), "halo3\\objects\\test\\test"));
    (hlmt, mode)
}

fn header(object_type: u16) -> Header {
    Header { object_type, always_cast_shadow: false, bounding_radius: 1.5, bounding_offset: [0.0; 3], model: None }
}

fn reference(name: &'static str, group: &str) -> Reference {
    Reference { name, group: h3_map::FourCc::new(group).unwrap(), id: h3_map::TagId::new(0, 1) }
}

fn layer() -> Layer {
    Layer {
        // Position loops and allow interpolation.
        flags: 5,
        rates: [0.0, 900.0, 0.667, 2.857, 0.0, 900.0],
        lightmap_flags: 1,
        delay_time: 0.2,
        activation_radius: 2.0,
        references: vec![reference("open", "snd!"), reference("close", "effe")],
    }
}

/// A door that is a portal blocker and uses the default occlusion bounds
/// (Halo 3 bits 3 and 5) besides Halo 2's bits 0 and 1.
fn machine() -> Machine {
    Machine {
        layer: layer(),
        machine_type: 0,
        flags: 0b10_1011,
        door_open_time: 1.5,
        occlusion: [0.0, 0.6],
        collision_response: 1,
        elevator_node: 0,
        pathfinding_policy: 1,
    }
}

fn control() -> Control {
    Control { layer: layer(), control_type: 1, trigger: 1, call_value: 3.5, action: "device_door".into() }
}

#[test]
fn a_machine_is_written_at_halo_2s_bytes_with_the_extension() {
    let (hlmt, mode) = ids();
    let root = device_root(b"mach", &header(7), hlmt, mode, &Source::Machine(machine())).unwrap();
    let b = &root.bytes;
    assert_eq!(b.len(), 0x178, "the whole root: Halo 3's format always has the extension");
    assert_eq!(u16_at(b, 0), MACHINE_TYPE as u16);
    assert_eq!(f32_at(b, 4), 1.5, "the object header is object_root's");
    assert_eq!(u32_at(b, 0xbc), 1, "Halo 2's device flags hold bit 0 only: allow interpolation is Halo 3's");
    let rates: Vec<f32> = (0..6).map(|k| f32_at(b, 0xc0 + 4 * k)).collect();
    assert_eq!(rates, [0.0, 900.0, 0.667, 2.857, 0.0, 900.0]);
    assert_eq!(u16_at(b, 0xd8), 1, "lightmap flags");
    assert_eq!(f32_at(b, 0x10c), 0.2);
    assert_eq!(f32_at(b, 0x118), 2.0);
    assert_eq!(u16_at(b, 0x11c), 0, "a door, not the platform object_root defaults to");
    assert_eq!(u16_at(b, 0x11e), 0b10_1011, "Halo 3's bits 3 and 5 ride in Halo 2's word");
    assert_eq!(f32_at(b, 0x120), 1.5);
    assert_eq!((f32_at(b, 0x124), f32_at(b, 0x128)), (0.0, 0.6));
    assert_eq!(u16_at(b, 0x12c), 1);
    assert_eq!(u16_at(b, 0x130), 1);
    assert_eq!(u32_at(b, 0x134), EXTENSION_SIGNATURE);
    assert_eq!(u32_at(b, 0x138), 5, "Halo 3's device flags, whole");
}

#[test]
fn a_control_is_written_at_halo_2s_bytes_with_the_extension_and_its_action() {
    let (hlmt, mode) = ids();
    let root = device_root(b"ctrl", &header(8), hlmt, mode, &Source::Control(control())).unwrap();
    let b = &root.bytes;
    assert_eq!(b.len(), 0x148);
    assert_eq!(u16_at(b, 0), CONTROL_TYPE as u16);
    assert_eq!(u32_at(b, 0xbc), 1);
    assert_eq!(f32_at(b, 0xc4), 900.0);
    assert_eq!(u16_at(b, 0x11c), 1, "control type");
    assert_eq!(u16_at(b, 0x11e), 1, "trigger");
    assert_eq!(f32_at(b, 0x120), 3.5);
    assert!(
        root.fixups.iter().any(|f| f.offset == 0x124 && matches!(&f.kind, FixupKind::StringId(s) if s == "device_door")),
        "the action string by name"
    );
    assert_eq!(u32_at(b, 0x140), EXTENSION_SIGNATURE);
    assert_eq!(u32_at(b, 0x144), 5);
}

#[test]
fn a_device_is_written_only_as_its_own_group() {
    let (hlmt, mode) = ids();
    assert!(device_root(b"ctrl", &header(8), hlmt, mode, &Source::Machine(machine())).is_err());
    assert!(device_root(b"mach", &header(7), hlmt, mode, &Source::Control(control())).is_err());
    assert!(device_root(b"scen", &header(6), hlmt, mode, &Source::Machine(machine())).is_err());
}

#[test]
fn an_object_root_without_device_data_still_has_the_whole_halo_3_root() {
    let (hlmt, mode) = ids();
    // The device extension sits at the retail end; a machine's water area follows it.
    for (group, len, sig, ty) in [(b"mach", 0x178, 0x134, MACHINE_TYPE), (b"ctrl", 0x148, 0x140, CONTROL_TYPE)] {
        let root = object_root(group, &header(ty as u16), hlmt, mode).unwrap();
        assert_eq!(root.bytes.len(), len, "{}", FourCC(*group));
        assert_eq!(u16_at(&root.bytes, 0), ty as u16);
        assert_eq!(u32_at(&root.bytes, sig), EXTENSION_SIGNATURE);
        assert_eq!(u32_at(&root.bytes, sig + 4), 0, "the extension at its defaults");
    }
}

#[test]
fn halo_3_object_types_are_renumbered_into_halo_2s_list() {
    // biped, vehicle, weapon, equipment keep their numbers.
    for t in 0..=3 {
        assert_eq!(halo2_object_type(t), Some(u32::from(t)));
    }
    assert_eq!(halo2_object_type(4), Some(TERMINAL_TYPE), "the terminal is a new type, not Halo 2's garbage");
    for t in 5..=8 {
        assert_eq!(halo2_object_type(t), Some(u32::from(t)), "projectile, scenery, machine, control");
    }
    assert_eq!(halo2_object_type(9), Some(10), "sound scenery");
    assert_eq!(halo2_object_type(10), Some(CRATE_TYPE), "crate");
    assert_eq!(halo2_object_type(11), Some(12), "creature");
    assert_eq!(halo2_object_type(12), None, "giant");
    assert_eq!(halo2_object_type(13), None, "effect scenery");
    assert_eq!(TERMINAL_TYPE, 13, "after Halo 2's last type, creature 12");
}

#[test]
fn a_device_names_the_references_halo_2_cannot_play() {
    // snd! and effe convert, so they are not losses here.
    assert!(Source::Machine(machine()).losses().is_empty());
    let mut odd = machine();
    odd.layer.references.push(reference("repowered", "lsnd"));
    let l = Source::Machine(odd).losses();
    assert_eq!(l.len(), 1);
    assert!(l[0].contains("repowered") && l[0].contains("lsnd"), "{l:?}");
    assert_eq!(Source::Machine(machine()).group(), b"mach");
    assert_eq!(Source::Control(control()).group(), b"ctrl");
}

#[test]
fn a_slot_goes_to_the_halo_2_field_of_its_name() {
    assert_eq!(reference("open", "snd!").path(), "devi.open");
    assert_eq!(reference("delay_effect", "effe").path(), "devi.delay_effect");
    assert_eq!(reference("deny", "snd!").path(), "deny");
}

#[test]
fn converted_sounds_are_written_at_the_slots_bytes() {
    let (hlmt, mode) = ids();
    let mut refs = Refs::new();
    let snd = refs.id(&TagKey::new(FourCC(*b"snd!"), "halo3\\sound\\door"));
    let effe = refs.id(&TagKey::new(FourCC(*b"effe"), "halo3\\fx\\dust"));
    let slots = [
        (reference("open", "snd!"), FourCC(*b"snd!"), snd),
        (reference("delay_effect", "effe"), FourCC(*b"effe"), effe),
    ];
    let root = device_root_with(b"mach", &header(7), hlmt, mode, &Source::Machine(machine()), &slots).unwrap();
    // A tag reference is a fixup at the slot offset.
    let tagref = |root: &map::build::Block, at: u32| {
        root.fixups.iter().find_map(|f| match f.kind {
            FixupKind::TagRef(id) if f.offset == at => Some(id),
            _ => None,
        })
    };
    assert_eq!(tagref(&root, 0xdc), Some(snd), "open at devi +0xdc");
    assert_eq!(tagref(&root, 0x110), Some(effe), "delay_effect at devi +0x110");
    assert_ne!(tagref(&root, 0xe4), Some(snd), "close, not given, stays null");
    let deny = refs.id(&TagKey::new(FourCC(*b"snd!"), "halo3\\sound\\deny"));
    let slots = [(reference("deny", "snd!"), FourCC(*b"snd!"), deny)];
    let root = device_root_with(b"ctrl", &header(8), hlmt, mode, &Source::Control(control()), &slots).unwrap();
    assert_eq!(tagref(&root, 0x138), Some(deny), "deny at ctrl +0x138");
}
