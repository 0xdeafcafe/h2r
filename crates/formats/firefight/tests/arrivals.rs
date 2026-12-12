//! A squad's arrival in the source format: the named ships (`phantom`,
//! `pelican`) beside `auto`, `foot`, `ship` and `pod`
//! (docs/formats/firefight/firefight.md, "The drop ship").

use firefight::{Arrival, Def, Limits, ShipKind, builtin, script};

fn full_kit() -> Limits {
    Limits::new([
        "elite",
        "marine",
        "flood_combat_human",
        "flood_combat_elite",
        "flood_carrier",
    ])
}

/// The first built-in set with its first round's wave squads arriving by
/// `pelican` and `phantom` in turn.
fn staged() -> Def {
    let [mut def, ..] = builtin::definitions();
    let mut next = [Arrival::Pelican, Arrival::Phantom].into_iter().cycle();
    for squad in def.rounds[0].waves.iter_mut().flat_map(|wave| &mut wave.squads) {
        squad.arrival = next.next().unwrap();
    }
    def
}

#[test]
fn every_arrival_has_its_own_number_and_word() {
    for (index, arrival) in Arrival::ALL.into_iter().enumerate() {
        assert_eq!(arrival.number(), index as i32);
        assert_eq!(Arrival::from_number(arrival.number()), Some(arrival));
        // The word is the source format's.
        assert_eq!(
            serde_json::to_value(arrival).unwrap(),
            serde_json::Value::String(arrival.word().into())
        );
    }
    assert_eq!(Arrival::from_number(-1), None);
    assert_eq!(Arrival::from_number(Arrival::ALL.len() as i32), None);
}

#[test]
fn only_the_named_arrivals_name_a_ship() {
    for kind in ShipKind::ALL {
        assert_eq!(Arrival::by(kind).ship(), Some(kind));
        // The director's kind is the number less `phantom`'s.
        assert_eq!(
            ShipKind::from_index(Arrival::by(kind).number() - Arrival::Phantom.number()),
            Some(kind)
        );
    }
    for arrival in [Arrival::Auto, Arrival::Foot, Arrival::Ship, Arrival::Pod] {
        assert_eq!(arrival.ship(), None);
    }
}

#[test]
fn a_named_ship_survives_the_source_format() {
    let def = staged();
    let kit = full_kit();
    firefight::validate(&def, &kit).unwrap();
    let json = def.canonical_json().unwrap();
    assert!(json.contains(r#""arrival":"pelican""#), "{json}");
    assert!(json.contains(r#""arrival":"phantom""#), "{json}");
    assert_eq!(Def::from_bytes(json.as_bytes(), &kit).unwrap(), def);
    // An unknown ship is refused, not read as `auto`.
    let bad = json.replacen(r#""arrival":"pelican""#, r#""arrival":"spirit""#, 1);
    assert!(Def::from_bytes(bad.as_bytes(), &kit).is_err());
}

#[test]
fn the_director_loads_a_set_with_named_ships() {
    // The handwritten director compiles and verifies with the named
    // arrivals in its squad table.
    let ir = script::load(&staged()).unwrap();
    assert!(::rules::verify::unhostable(&ir).is_none());
}
