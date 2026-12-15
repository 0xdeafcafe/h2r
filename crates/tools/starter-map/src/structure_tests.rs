//! The structure of brushes in a template (docs/apps/studio/blockout.md,
//! slice 2): the templates, the courtyard's brushes built on the dev
//! material alone, and the crates a `piece` brush adds. No disc.

use crate::build::{self, Request};
use crate::coverage::Census;
use crate::template::{Kind, Mode, Template};
use crate::Error;

fn template() -> Template {
    Template::builtin().expect("the shipped template parses")
}

#[test]
fn the_templates_are_named_and_start_the_modes_they_claim() {
    for (name, _) in crate::TEMPLATES {
        let t = Template::named(name).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(t.name, name);
        assert!(t.structure.is_some(), "{name} has a structure");
        // The range and Incursion claim Slayer alone; the others, every
        // retail mode.
        let modes = if matches!(name, "range" | "incursion") { vec![Mode::Slayer] } else { Mode::ALL.to_vec() };
        assert_eq!(t.multiplayer.modes, modes, "{name}");
        Census::of_template(&t.multiplayer)
            .unwrap()
            .covers(&t.multiplayer.modes)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
    }
    assert!(matches!(Template::named("palace"), Err(Error::Template(_))));
    assert!(template().pieces.len() >= 3, "the courtyard's cover is crates");
    assert!(Template::named("empty").unwrap().pieces.is_empty());
}

#[test]
fn the_courtyards_structure_builds_and_holds_no_spawn() {
    let t = template();
    let doc = t.structure.clone().expect("a structure");
    let built = blockout_build::build(&doc, &blockout_build::Starter::builtin().unwrap())
        .expect("the courtyard builds on the dev material alone");
    assert!(built.report.problems.is_empty(), "{:?}", built.report.problems);
    assert_eq!(
        built.report.structure_brushes, 9,
        "the floor, four walls, a ramp, a platform, two pillars"
    );
    assert_eq!(built.report.materials, ["dev"]);

    // Nothing the players start on is inside a brush below its top.
    let boxes: Vec<_> = doc
        .brushes
        .iter()
        .map(|b| (b.id.clone(), b.bounds()))
        .filter(|(id, _)| id != "floor")
        .collect();
    let mp = &t.multiplayer;
    let mut points: Vec<[f32; 3]> = mp.spawns.iter().map(|s| s.at).collect();
    points.extend(mp.flags.iter().map(|f| f.at));
    points.extend(mp.items.iter().map(|i| i.at));
    points.push(t.campaign.start.at);
    points.push(t.campaign.ai.squad.at);
    for p in points {
        for (id, b) in &boxes {
            let under = (0..2).all(|a| p[a] > b[a][0] && p[a] < b[a][1]);
            assert!(!(under && p[2] < b[2][1]), "{p:?} is inside {id}");
        }
        // Over the floor plate, whose top is the origin plane.
        assert!(p[0].abs() < 10.24 && p[1].abs() < 10.24, "{p:?} is off the floor");
    }
}

#[test]
fn a_structures_piece_brushes_are_crates_beside_the_template_pieces() {
    let t = template();
    let before = t.crates().len();
    let mut doc = t.structure.clone().unwrap();
    let mut b = doc.brushes[1].clone();
    b.id = "crate-1".into();
    b.form = blockout_build::Form::Piece;
    doc.brushes.push(b);
    let t = t.with_structure(doc);
    t.check().unwrap();
    assert_eq!(t.crates().len(), before + 1);
    assert!(t.crates().iter().any(|p| p.name == "crate-1"));
    let req = Request::new("Yard", Kind::Multiplayer).unwrap();
    let r = build::recipe(&t, &req).unwrap();
    let crates = r.place.iter().filter(|p| p.block == "crates").count();
    assert_eq!(crates, before + 1);
}

#[test]
fn retaining_the_base_environment_is_explicit_in_the_build_key() {
    let mut t = Template::named("empty").unwrap();
    assert!(!t.base_environment);
    assert!(!serde_json::to_string(&t).unwrap().contains("base_environment"));
    t.base_environment = true;
    let saved = serde_json::to_string(&t).unwrap();
    assert!(serde_json::from_str::<Template>(&saved).unwrap().base_environment);
}

/// A structure with no mood lays out and keys its build exactly as before
/// the mood existed: the same layout (so the same lightmap and sky), the
/// same template text in the build key, the stage's dome. A mood's sun and
/// fill reach the layout the build lights with, and its sky is a root.
#[test]
fn a_structure_without_a_mood_lights_as_the_template_and_a_mood_relights_it() {
    use content_kit::stage::Player;
    let player = Player { height: 0.7, radius: 0.2 };
    for (name, _) in crate::TEMPLATES {
        let t = Template::named(name).unwrap();
        assert!(t.mood().is_none(), "{name} ships no mood");
        assert_eq!(t.lit_layout(player).unwrap(), t.layout(player).unwrap(), "{name}");
        assert_eq!(t.sky(), None);
        let text = serde_json::to_string(&t).unwrap();
        assert!(!text.contains("mood"), "{name}: the build key's template text is unchanged");
    }

    let t = template();
    let mut doc = t.structure.clone().unwrap();
    doc.mood = Some(blockout_build::Mood {
        sun: Some(blockout_build::mood::Sun { azimuth: 30.0, elevation: 20.0, color: [1.0, 0.6, 0.4], intensity: 0.9 }),
        fill: Some(blockout_build::mood::Fill { color: [0.5, 0.6, 1.0], intensity: 0.2 }),
        sky: Some("sky:scenarios\\skies\\multi\\x\\x".into()),
    });
    let lit = t.clone().with_structure(doc);
    let l = lit.lit_layout(player).unwrap().lights;
    assert_eq!((l.sun.azimuth, l.sun.elevation, l.sun.power), (30.0, 20.0, 0.9));
    assert_eq!((l.flat, l.dark), (t.layout(player).unwrap().lights.flat, t.layout(player).unwrap().lights.dark));
    assert_ne!(lit.lit_layout(player).unwrap(), t.lit_layout(player).unwrap());
    let sky = lit.sky().expect("a base sky by key");
    assert_eq!((sky.group, sky.path.as_str()), (map::FourCC(*b"sky "), "scenarios\\skies\\multi\\x\\x"));
    assert_ne!(serde_json::to_string(&lit).unwrap(), serde_json::to_string(&t).unwrap(), "a mood is part of the build key");
}
