//! The player globals sheet over invented `matg` blocks; the retail
//! values are checked on the disc in `characters_tests`
//! (`disc_both_bipeds_carry_the_retail_numbers`).

use h1store::Refs;
use tags::defs::{self, Val};
use tags::repo::{TagFormat, TagKey};

use super::*;
use crate::characters_tests::{float_at, matg_globals};

fn sheet() -> (Record, Refs) {
    let g = matg_globals();
    let jump = TagKey::new(FourCC(*b"jpt!"), "halo3\\globals\\damage_effects\\jump");
    let effects: [Option<TagKey>; 6] = [None, Some(jump), None, None, None, None];
    let mut refs = Refs::new();
    let name = |id: u32| format!("name{id}");
    let r = sheet_record(&g, &effects, &mut refs, &name).unwrap();
    (r, refs)
}

/// The full-speed ramp, the falling distances and speeds and the damage
/// table land in Halo 2's own fields.
#[test]
fn the_retail_fields_carry_the_numbers_of_the_same_meaning() {
    let (r, _) = sheet();
    let Some(Val::Block(c)) = r.at("player_control") else { panic!("player control") };
    assert_eq!(c.len(), 1);
    for (path, want) in
        [("seconds_to_start", 4.0), ("seconds_to_full_speed", 0.8), ("decay_rate", 2.0), ("full_speed_multiplier", 1.0)]
    {
        assert_eq!(float_at(&c[0], path), want, "{path}");
    }
    let Some(Val::Block(f)) = r.at("block_140") else { panic!("falling damage") };
    assert_eq!(f[0].at("harmful_falling_distance"), Some(&Val::floats(&[6.0, 10.0])));
    assert_eq!(float_at(&f[0], "maximum_falling_distance"), 14.0);
    let Some(Val::Bytes(b)) = f[0].at("@0x4c") else { panic!("fall speeds") };
    let at = |k: usize| f32::from_le_bytes(b[FALL_SPEEDS + 4 * k..FALL_SPEEDS + 4 * k + 4].try_into().unwrap());
    assert_eq!((at(0), at(1), at(2)), (9.479, 6.205, 8.011), "maximum, harmful low, harmful high");
    let Some(Val::Block(t)) = r.at("damage_table") else { panic!("damage table") };
    let Some(Val::Block(g)) = t[0].at("damage_groups") else { panic!("damage groups") };
    assert!(matches!(g[0].at("name"), Some(Val::String(defs::Str::Text(n))) if n == "name65"));
    let Some(Val::Block(m)) = g[0].at("armor_modifiers") else { panic!("armour modifiers") };
    assert!(matches!(m[0].at("name"), Some(Val::String(defs::Str::Text(n))) if n == "name66"));
    assert_eq!(float_at(&m[0], "damage_multiplier"), 0.75);
}

/// The player information and the falling damage effects, which Halo 2's
/// `matg` has no field for, are in the Halo 3 extension; the sheet is
/// written in Halo 3's format with the whole root.
#[test]
fn the_extension_carries_the_rest_in_halo_3_s_format() {
    let (r, _) = sheet();
    assert_eq!(float_at(&r, "h3_walking_speed"), 1.5);
    assert_eq!(float_at(&r, "h3_run_forward"), 2.25);
    assert_eq!(float_at(&r, "h3_airborne_acceleration"), 1.05);
    assert_eq!(float_at(&r, "h3_stun_movement_penalty"), 0.8);
    assert_eq!(float_at(&r, "h3_stun_turning_penalty"), 0.7);
    assert_eq!(float_at(&r, "h3_stun_jumping_penalty"), 1.0);
    assert_eq!(float_at(&r, "h3_minimum_stun_time"), 0.5);
    assert_eq!(float_at(&r, "h3_maximum_stun_time"), 3.0);
    assert!(matches!(r.at("h3_jumping_damage"), Some(Val::Ref { .. })), "{:?}", r.at("h3_jumping_damage"));
    let d = matg();
    let root = defs::to_built_as(d, &r, TagFormat::Halo3, &mut |_| None).unwrap();
    assert_eq!(root.bytes.len(), 0x2f4, "the whole root, extension included");
    assert_eq!(&root.bytes[0x284..0x288], &tags::defs::EXTENSION_SIGNATURE.to_le_bytes());
}
