//! The player globals sheet over invented `matg` blocks; the retail
//! values are checked on the disc in `characters_tests`
//! (`disc_both_bipeds_carry_the_retail_numbers`).

use h1_store::Refs;
use tags::defs::{self, Target, Val};
use tags::repo::{TagFormat, TagKey};

use super::*;
use crate::characters_tests::{float_at, matg_globals};

fn sheet() -> (Record, Refs) {
    let g = matg_globals();
    let jump = TagKey::new(FourCC(*b"jpt!"), "halo3\\globals\\damage_effects\\jump");
    let effects: [Option<TagKey>; 6] = [None, Some(jump), None, None, None, None];
    let mut refs = Refs::new();
    let name = |id: u32| format!("name{id}");
    let r = sheet_record(&g, &effects, &grenade_table(), None, &mut refs, &name).unwrap();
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
    let Some(Val::Block(info)) = r.at("player_information") else { panic!("player information") };
    assert_eq!(info.len(), 1);
    assert_eq!(info[0].at("first_person_idle_time"), Some(&Val::floats(&[12.5, 37.0])));
    assert_eq!(float_at(&info[0], "first_person_skip_fraction"), 0.625);
    let Some(Val::Block(f)) = r.at("falling_damage") else { panic!("falling damage") };
    assert_eq!(f[0].at("harmful_falling_distance"), Some(&Val::floats(&[6.0, 10.0])));
    assert_eq!(float_at(&f[0], "maximum_falling_distance"), 14.0);
    assert_eq!(float_at(&f[0], "maximum_falling_velocity"), 9.479);
    assert_eq!(f[0].at("harmful_falling_velocity"), Some(&Val::floats(&[6.205, 8.011])));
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
    assert_eq!(root.bytes.len(), 0x304, "the whole root, extension included; no movement table without a Spartan");
    assert_eq!(&root.bytes[0x284..0x288], &tags::defs::EXTENSION_SIGNATURE.to_le_bytes());
}

/// The Spartan's movement numbers land in the `h3_biped_movement` block,
/// one element, each under its `bipd` field's name; the whole root is
/// then 8 bytes longer (the block's descriptor).
#[test]
fn the_spartans_movement_numbers_are_the_matchs_table() {
    let g = matg_globals();
    let effects: [Option<TagKey>; 6] = Default::default();
    let mut refs = Refs::new();
    let name = |id: u32| format!("name{id}");
    let b = crate::characters_tests::h3_biped();
    let r = sheet_record(&g, &effects, &grenade_table(), Some(&b), &mut refs, &name).unwrap();
    let Some(Val::Block(e)) = r.at("h3_biped_movement") else { panic!("the movement table") };
    assert_eq!(e.len(), 1);
    for (path, want) in movement(&b) {
        assert_eq!(float_at(&e[0], path), want, "{path}");
    }
    assert_eq!(float_at(&e[0], "jump_velocity"), 3.08);
    assert_eq!(float_at(&e[0], "gravity_scale"), 2.0);
    let root = defs::to_built_as(matg(), &r, TagFormat::Halo3, &mut |_| None).unwrap();
    assert_eq!(root.bytes.len(), 0x304, "the root with the movement block's descriptor");
}

/// The four slots of Halo 3's grenade table, invented: converted keys the
/// sheet names.
fn grenade_table() -> Vec<GrenadeSheet> {
    let key = |g: &[u8; 4], n: &str| TagKey::new(FourCC(*g), format!("halo3\\globals\\grenades\\{n}"));
    let slot = |n: &str, count: i64, effect: bool| GrenadeSheet {
        maximum_count: count,
        keys: arsenal::GrenadeKeys {
            throwing_effect: effect.then(|| key(b"effe", n)),
            equipment: Some(key(b"eqip", n)),
            projectile: Some(key(b"proj", n)),
        },
    };
    vec![slot("frag", 2, true), slot("plasma", 2, true), slot("spike", 2, true), slot("firebomb", 3, false)]
}

/// The first two grenade slots fill Halo 2's block (count, throwing effect,
/// pickup, projectile) and only the last two the `h3_grenades` extension,
/// with every reference named; a slot with no throwing effect leaves it null.
#[test]
fn the_grenade_table_fills_the_retail_block_and_the_extension() {
    let (r, refs) = sheet();
    let named = |v: Option<&Val>| match v {
        Some(Val::Ref { target: Target::Id(id), .. }) => refs.key(*id).cloned(),
        Some(Val::Ref { target: Target::Null, .. }) => None,
        other => panic!("not a reference: {other:?}"),
    };
    let Some(Val::Block(retail)) = r.at("grenades") else { panic!("retail grenades") };
    assert_eq!(retail.len(), 2, "Halo 2 has two grenade types");
    assert_eq!(retail[1].at("maximum_count"), Some(&Val::Int(2)));
    let eq = named(retail[0].at("equipment")).expect("the retail pickup");
    assert_eq!(eq.path, "halo3\\globals\\grenades\\frag");
    let Some(Val::Block(extra)) = r.at("h3_grenades") else { panic!("h3 grenades") };
    assert_eq!(extra.len(), 2, "only the slots past Halo 2's");
    // Slots 0 and 1 are Halo 2's block, 2 and 3 the extension's two elements.
    let slots: Vec<&Record> = retail.iter().chain(extra.iter()).collect();
    for (i, name) in ["frag", "plasma", "spike", "firebomb"].iter().enumerate() {
        let eq = named(slots[i].at("equipment")).unwrap_or_else(|| panic!("{name}: pickup named"));
        assert_eq!(eq.path, format!("halo3\\globals\\grenades\\{name}"));
        assert_eq!(eq.group, FourCC(*b"eqip"));
        let p = named(slots[i].at("projectile")).unwrap_or_else(|| panic!("{name}: projectile named"));
        assert_eq!(p.group, FourCC(*b"proj"));
    }
    assert_eq!(slots[3].at("maximum_count"), Some(&Val::Int(3)));
    assert!(named(slots[0].at("throwing_effect")).is_some(), "frag throw effect named, in Halo 2's block");
    assert!(named(slots[3].at("throwing_effect")).is_none(), "an unconverted effect leaves the slot null");
}
