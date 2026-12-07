use super::*;

#[test]
fn slots_have_units_of_their_own_in_halo_3s_range() {
    for (i, s) in SLOTS.iter().enumerate() {
        assert_eq!(slot_of_unit(unit(i)), Some(i), "{}", s.label);
        assert_eq!(slot_of_tag(&s.group, &s.tag.to_uppercase()), Some(i));
        assert_eq!(slot_of_tag(&s.group, &format!("halo3\\{}", s.tag)), Some(i));
        // Private use, past the retail icons and the other kits' pictures.
        assert!((0xe780..0xe800).contains(&unit(i)));
        // A grenade is an equipment drawn in code; a weapon is not.
        assert_eq!(s.grenade.is_some(), s.group == *b"eqip", "{}", s.label);
    }
    assert_eq!(slot_of_unit(FIRST - 1), None);
    assert_eq!(slot_of_unit(LAST + 1), None);
    assert_eq!(LAST, unit(SLOTS.len() - 1));
    assert_eq!(slot_of_tag(b"eqip", SLOTS[0].tag), None, "the same path in another group is not the weapon");
    // No two slots name one tag, or share a label.
    for (i, a) in SLOTS.iter().enumerate() {
        for b in &SLOTS[i + 1..] {
            assert!(a.tag != b.tag && a.label != b.label, "{} and {}", a.label, b.label);
        }
    }
}

#[test]
fn halo_3s_range_is_disjoint_from_halo_1s_and_the_retail_ones() {
    // Halo 1's: 14 slots from U+E700 (`h1_tags::weapons`).
    assert!(weapon_glyph::ranges_are_disjoint((0xe700, 14), (FIRST, SLOTS.len())));
    // Not into the Firefight skulls (U+E600..U+E6FF) or below, nor the next page.
    assert!(FIRST > 0xe6ff && LAST < 0xe800);
}

#[test]
fn the_pickup_argument_names_the_weapon_and_its_glyph() {
    let br = slot_of_tag(b"weap", "objects\\weapons\\rifle\\battle_rifle\\battle_rifle").unwrap();
    let text = prompt_argument(br).unwrap();
    assert_eq!(text, format!("battle rifle {}", char::from_u32(u32::from(unit(br))).unwrap()));
    assert!(text.contains('\u{e782}'), "{text:?}");
    assert_eq!(prompt_argument(SLOTS.len()), None);
    // Every slot's argument ends in its own unit.
    for slot in 0..SLOTS.len() {
        let a = prompt_argument(slot).unwrap();
        assert_eq!(a.chars().last().map(|c| c as u32), Some(u32::from(unit(slot))));
    }
}

#[test]
fn the_grenades_are_drawn_in_code_and_a_set_keeps_them() {
    let mut set = Set::new();
    for (slot, s) in SLOTS.iter().enumerate() {
        if let Some(kind) = s.grenade {
            set.put(slot, kind.glyph());
        }
    }
    assert_eq!(set.len(), 4);
    let back = Set::from_bytes(&set.to_bytes()).unwrap();
    assert_eq!(back, set);
    // Halo 1's file of the same bytes is not a Halo 3 set, and the reverse.
    assert!(Set::from_bytes(b"H1WG\x01\x0e").is_none());
}
