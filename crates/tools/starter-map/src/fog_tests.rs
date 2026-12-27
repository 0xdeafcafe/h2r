use content::fog_doc::{Body, DriftSheets, LevelAir, by_hours};

use super::*;

fn mist() -> LevelMist {
    LevelMist {
        hidden: false,
        height: by_hours(&[(6.0, 2.0), (12.0, 4.0)]),
        colour: [0.4, 0.5, 0.3].into(),
        thickest: 0.8,
        sight: 10.0.into(),
        amount: by_hours(&[(6.0, 1.0), (12.0, 0.5), (15.0, 0.0), (20.0, 0.0)]),
        deep: 2.0,
        sheets: None,
        body: Body::default(),
    }
}

#[test]
fn a_map_keeps_its_mist_with_every_key_and_no_air() {
    let dir = tempfile::tempdir().expect("a folder");
    let at = dir.path();
    assert_eq!(read(at).expect("none is no fault"), None);
    let fog = LevelFog { mist: Some(mist()), ..LevelFog::default() };
    let doc = doc_of("yard", r"scenarios\multi\yard\yard", Some(&fog)).expect("some");
    let with_air = FogDoc { fog: LevelFog { air: Some(LevelAir::default()), ..fog.clone() }, ..doc.clone() };
    write(at, Some(&with_air)).expect("written");
    assert_eq!(read(at).expect("read"), Some(fog.clone()), "its air is its sky's");
    keep_built(at, Some(&doc)).expect("written");
    assert_eq!(read_built(at), Some(fog));
    for _ in 0..2 {
        write(at, None).expect("taken away");
    }
    assert_eq!(read(at).expect("gone"), None);
    std::fs::write(at.join(MADE_FILE), "version = 1").expect("written");
    assert!(matches!(read(at), Err(Error::Fog(_))));
}

#[test]
fn the_built_map_has_the_mist_of_its_own_hour() {
    let fog = LevelFog { mist: Some(mist()), ..LevelFog::default() };
    let (noon, notes) = at_hour(&fog, 12.0);
    let noon = noon.expect("half of it");
    assert!(notes.is_empty() && !noon.height.is_keyed() && !noon.amount.is_keyed());
    let now = noon.at(3.0).expect("the same all day");
    assert_eq!((now.height, now.sight), (4.0, 20.0));
    let (none, notes) = at_hour(&fog, 17.0);
    assert!(none.is_none() && notes[0].contains("17.00"), "{notes:?}");

    let hidden = LevelFog { mist: Some(LevelMist { hidden: true, ..mist() }), ..LevelFog::default() };
    assert_eq!(at_hour(&hidden, 12.0), (None, Vec::new()));
    let sheets = DriftSheets { like: "fpch:drift".into(), amount: 0.5, far: 20.0, speed: 0.5 };
    let torn = LevelFog { mist: Some(LevelMist { sheets: Some(sheets), ..mist() }), ..LevelFog::default() };
    let (torn, notes) = at_hour(&torn, 12.0);
    assert!(torn.expect("mist").sheets.is_none() && notes.len() == 1);
}
