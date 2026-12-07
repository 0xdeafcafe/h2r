//! Halo 1's side of the glyphs: its error, its grenades. The drawing's own
//! tests (orientation, scale, line work) are `weapon_glyph::draw`'s.
use super::*;

#[test]
fn a_drawing_refusal_is_the_weapons_error_naming_it() {
    let bare = Weapon {
        label: "assault rifle".into(),
        tris: vec![Tri { p: [[0.0; 3], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]], n: [[0.0, 1.0, 0.0]; 3], id: 1 }],
        markers: vec![],
    };
    let e: Error = glyph(&bare).map(|_| ()).unwrap_err().into();
    assert!(matches!(e, Error::Draw(weapon_glyph::draw::Error::NoBarrel(_))));
    assert!(e.to_string().starts_with("assault rifle: no marker"), "{e}");
}

#[test]
fn the_set_with_grenades_has_both_retail_shaped_grenades() {
    let set = with_grenades(Set::new());
    for (slot, s) in weapons::SLOTS.iter().enumerate() {
        assert_eq!(set.get(slot).is_some(), s.grenade, "{}", s.label);
        if let Some(g) = set.get(slot) {
            assert!(g.is_retail_shaped(), "{}", s.label);
        }
    }
}
