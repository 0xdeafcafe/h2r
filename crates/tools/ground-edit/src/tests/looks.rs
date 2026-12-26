use super::{checked, hills, level, middle};
use crate::{Brush, Error, Ground, Kind, Look, Offer, Op, Stroke};

/// Names of the shape levels use; no level's own list.
fn offers() -> Vec<Offer> {
    [
        r"shad:scenarios\shaders\test\ground_moss_a",
        r"shad:scenarios\shaders\test\blood_cliffs",
        r"shad:scenarios\shaders\test\beach_sandwet",
        r"shad:scenarios\shaders\test\snow_deep",
        r"shad:scenarios\shaders\test\dirt_path",
        r"shad:scenarios\shaders\forerunner\industrial\floors\plate",
        "starter/forerunner_wall",
    ]
    .map(Offer::new)
    .to_vec()
}

fn dressed(g: &mut Ground, look: Look, offers: &[Offer]) -> Vec<Kind> {
    let dress = look.dress(g, offers).unwrap_or_else(|e| panic!("{look:?}: {e}"));
    checked(g, &Op::Paint(dress.paint));
    dress.missing
}

#[test]
fn a_name_says_what_a_material_is() {
    for (name, kind) in [
        (r"scenarios\shaders\solo\test\ground_moss_a", Some(Kind::Grass)),
        (r"scenarios\shaders\solo\test\granite_mossy", Some(Kind::Rock)),
        (r"scenarios\shaders\solo\test\stone_walls", Some(Kind::Rock)),
        ("tough_terrain_sand", Some(Kind::Sand)),
        ("tough_terrain_dirt", Some(Kind::Dirt)),
        ("hard_terrain_stone", Some(Kind::Rock)),
        ("soft_terrain_snow", Some(Kind::Snow)),
        ("sandstone_arch", Some(Kind::Rock)),
        ("starter/forerunner_floor", Some(Kind::ForerunnerFloor)),
        ("starter/forerunner_metal", Some(Kind::ForerunnerWall)),
        (r"weapons\rocket_launcher\device", None),
        (r"scenarios\shaders\test\tower_metal_dirty", None),
        ("frosted_glass", None),
        ("coag_ground", None),
        ("dev", None),
    ] {
        assert_eq!(Kind::of(name), kind, "{name}");
    }
}

#[test]
fn every_look_uses_only_what_the_level_has() {
    let offers = offers();
    for look in Look::ALL {
        let mut g = hills(2);
        assert!(dressed(&mut g, look, &offers).is_empty(), "{look:?}");
        let paint = g.paint();
        assert!((2..=4).contains(&paint.materials.len()), "{look:?}");
        assert!(paint.materials.iter().all(|m| offers.iter().any(|o| o.name == m.name)), "{look:?}");
        assert!(paint.rules.iter().all(|r| r.material > 0), "the bottom one is everything else: {look:?}");
    }
}

#[test]
fn a_look_dresses_flat_ground_and_cliffs() {
    let mut g = level(2);
    let at = middle(&g);
    let cliff = Stroke { soft: 0.3, ..Stroke::new(Brush::Raise { by: 8.0 }, vec![at], 10.0) };
    checked(&mut g, &Op::Stroke(cliff));
    for (look, flat, steep) in [
        (Look::GrassAndRock, Kind::Grass, Kind::Rock),
        (Look::Sand, Kind::Sand, Kind::Rock),
        (Look::Snow, Kind::Snow, Kind::Rock),
        (Look::ForerunnerFloor, Kind::ForerunnerFloor, Kind::ForerunnerWall),
    ] {
        dressed(&mut g, look, &offers());
        let kind = |c: usize| {
            let w = g.weights(c, 64);
            let most = (0..4).max_by_key(|&k| w[k]).expect("four");
            (Kind::of(&g.paint().materials[most].name).expect("a kind"), w[most])
        };
        assert_eq!((kind(5), kind(64)), ((flat, 255), (flat, 255)), "{look:?}");
        // Half way down the wall, which stands 7 to 10 units out.
        assert_eq!(kind(64 + 17), (steep, 255), "{look:?}");
    }
}

#[test]
fn a_look_says_what_the_level_lacks() {
    let mut g = level(1);
    let few: Vec<Offer> = offers().into_iter().take(2).collect();
    assert_eq!(dressed(&mut g, Look::GrassAndRock, &few), [Kind::Dirt, Kind::Sand]);
    match Look::Snow.dress(&g, &few) {
        Err(Error::Bad { what: "look", why }) => assert!(why.contains("no snow"), "{why}"),
        other => panic!("{other:?}"),
    }
    // A name that says nothing, and a caller that knows better.
    let mut plain = vec![Offer::new("coag_ground"), Offer::new("coag_rocks")];
    assert!(Look::GrassAndRock.dress(&g, &plain).is_err());
    plain[0].kind = Some(Kind::Grass);
    dressed(&mut g, Look::GrassAndRock, &plain);
    assert_eq!(g.paint().materials[0].name, "coag_ground");
}

#[test]
fn changing_the_look_keeps_hand_paint() {
    let mut g = level(2);
    dressed(&mut g, Look::GrassAndRock, &offers());
    let find = |g: &Ground, kind: Kind| g.paint().materials.iter().position(|m| Kind::of(&m.name) == Some(kind));
    let paint = |g: &mut Ground, kind: Kind, at: [f32; 2]| {
        let material = find(g, kind);
        assert!(material.is_some());
        let stroke = Stroke { soft: 0.0, ..Stroke::new(Brush::Paint { material, strength: 1.0 }, vec![at], 3.0) };
        checked(g, &Op::Stroke(stroke));
    };
    paint(&mut g, Kind::Rock, [16.0, 16.0]);
    paint(&mut g, Kind::Grass, [48.0, 16.0]);
    dressed(&mut g, Look::Snow, &offers());
    let rock = find(&g, Kind::Rock).expect("rock");
    assert_eq!((g.hand_paint(32, 32)[rock], g.hand_paint(96, 32)[0]), (255, 255));
}

#[test]
fn a_look_is_made_of_its_own_country_s_ground() {
    for (look, ids) in [
        (Look::GrassAndRock, &["coagulation_grass", "coagulation_dirt", "beaver_creek_sand", "coagulation_cliff"][..]),
        (Look::Island, &["delta_grass", "delta_dirt", "delta_beach", "delta_cliff"][..]),
        (Look::Sand, &["zanzibar_sand", "zanzibar_dirt", "zanzibar_cliff"][..]),
        (Look::Desert, &["burial_mounds_sand", "burial_mounds_dirt", "burial_mounds_cliff"][..]),
        // Its own country has no dirt: the list's first stands in.
        (Look::Snow, &["sentinel_snow", "coagulation_dirt", "sentinel_rock"][..]),
    ] {
        let mut g = hills(2);
        assert!(dressed(&mut g, look, &look.offers()).is_empty(), "{look:?}");
        let names: Vec<_> = g.paint().materials.iter().map(|m| m.name.clone()).collect();
        assert_eq!(names, ids.iter().map(|id| format!("ground/{id}")).collect::<Vec<_>>(), "{look:?}");
    }
    let mut g = hills(2);
    assert!(dressed(&mut g, Look::ForerunnerFloor, &Look::ForerunnerFloor.offers()).is_empty());
    assert_eq!(g.paint().materials[0].name, "starter/forerunner_floor");
}
