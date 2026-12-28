//! Whose water it is.

use super::{bowls, laid, lake};
use crate::{Body, Halo, Level, Op, Waters};

#[test]
fn a_document_says_whose_water_it_is_only_when_it_is_not_halo_3_s() {
    let mut waters = Waters::default();
    waters.apply(&Op::Put { body: lake([20.0, 32.0], 1.0), at: None }).unwrap();
    let text = serde_json::to_string(&waters).unwrap();
    assert!(!text.contains("\"of\""), "{text}");
    assert_eq!(serde_json::from_str::<Waters>(&text).unwrap(), waters, "one written before has Halo 3 water");

    let level = Level { of: Halo::Halo1, ..Level::default() };
    let undo = waters.apply(&Op::Level { level }).unwrap();
    waters.apply(&Op::Put { body: Body { of: Halo::Halo2, ..lake([20.0, 32.0], 1.0) }, at: None }).unwrap();
    let text = serde_json::to_string(&waters).unwrap();
    assert!(text.contains("\"of\":\"halo1\"") && text.contains("\"of\":\"halo2\""), "{text}");
    assert_eq!(serde_json::from_str::<Waters>(&text).unwrap(), waters);
    waters.apply(&undo).unwrap();
    assert_eq!(waters.level.of, Halo::Halo3);
}

#[test]
fn water_on_the_ground_keeps_whose_it_is() {
    let pools = laid(&bowls(), vec![Body { of: Halo::Halo2, ..lake([20.0, 32.0], 1.0) }]);
    assert_eq!(pools.all[0].of, Halo::Halo2);
}

#[test]
fn only_halo_3_water_has_waves_and_foam() {
    let sea = Waters::default().look("sea").unwrap();
    assert_eq!(Halo::Halo3.wears(sea.clone()), sea);
    for of in [Halo::Halo1, Halo::Halo2] {
        let worn = of.wears(sea.clone());
        assert_eq!((worn.waves.height, worn.foam.amount, worn.foam.crests), (0.0, 0.0, 0.0));
        assert!(worn.check().is_ok());
        assert!(of.no_waves().is_some());
        assert_eq!(worn.colour, sea.colour);
    }
    assert!(Halo::Halo3.no_waves().is_none() && Halo::Halo1.no_colour().is_none() && Halo::Halo2.no_colour().is_some());
}

#[test]
fn water_is_asked_for_in_plain_words() {
    for (text, of) in [
        ("halo 3 water", Some(Halo::Halo3)),
        ("Halo 1 water", Some(Halo::Halo1)),
        ("h2 water", Some(Halo::Halo2)),
        ("make all the water Halo-2", Some(Halo::Halo2)),
        ("give me halo3 water in this map please", Some(Halo::Halo3)),
        ("water of halo 1", Some(Halo::Halo1)),
        ("halo 3", None),
        ("water", None),
        ("halo 4 water", None),
        ("halo 1 water halo 2", None),
        ("halo 3 water fall", None),
        ("", None),
    ] {
        assert_eq!(Halo::said(text), of, "{text}");
    }
    assert!(Halo::ALL.into_iter().all(|of| Halo::known(of.id()) == Some(of) && Halo::said(&format!("{} water", of.name())) == Some(of)));
    assert_eq!(Halo::known("freshwater"), None);
}

#[test]
fn new_water_is_halo_3_s_but_on_a_level_from_halo_1() {
    assert_eq!(Halo::usual_on("halo1\\levels\\test\\bloodgulch\\bloodgulch"), Halo::Halo1);
    assert_eq!(Halo::usual_on("HALO1\\levels\\a10\\a10"), Halo::Halo1);
    for scenario in ["scenarios\\multi\\halo\\coagulation\\coagulation", "halo3\\levels\\multi\\guardian\\guardian", "", "halo1"] {
        assert_eq!(Halo::usual_on(scenario), Halo::Halo3, "{scenario}");
    }
}
