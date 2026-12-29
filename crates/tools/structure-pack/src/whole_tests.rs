use super::*;
use mesh_edit::math::Vec3;
use crate::ThingKind;
use crate::collide::{INVISIBLE, Solid};
use crate::fixtures::{GLASS, GROUND, STONE, everything, packed_as, packed_whole, ring_area};
use crate::recipe::{Recipes, Style};

fn row() -> LevelRow {
    LevelRow {
        name: "halo3_lockout".into(),
        title: "Invented".into(),
        style: Style::Forerunner,
        ground: Vec::new(),
        built: Vec::new(),
        rock: Vec::new(),
    }
}

#[test]
fn the_ground_and_all_that_stops_things_come_along() {
    let level = everything();
    let p = packed_whole(&level);
    assert_eq!(p.faces.len(), level.structure.faces.len());
    let shaders: Vec<&str> = p.materials.iter().map(|m| m.shader.as_str()).collect();
    for material in [GROUND, GLASS, STONE] {
        let name = &level.structure.materials[usize::from(material)].name;
        assert!(shaders.contains(&name.as_str()), "{name}");
    }
    let area = |solids: &[Solid]| -> f32 { solids.iter().map(|s| ring_area(&s.ring)).sum() };
    let (had, all) = (&level.collision.solids, &p.collision.solids);
    assert_eq!(all.len(), had.len());
    assert!((area(all) - area(had)).abs() < 1e-2);
    // The wall nobody sees, though nothing that is drawn is near it.
    assert_eq!(all.iter().filter(|s| s.flags == INVISIBLE).count(), 1);
    assert_eq!(p.things.len(), level.things.len());
    assert!(p.things.iter().any(|t| t.kind == ThingKind::Start));
    assert_eq!((p.summary.holes_closed, p.summary.holes_left), (0, 0));
}

#[test]
fn without_its_ground_what_was_built_stays_where_it_was() {
    let level = everything();
    let [all, built] = [packed_whole(&level), packed_as(&level, |r| bare(&r))];
    assert!(!built.faces.is_empty() && built.faces.len() < all.faces.len());
    let ground = &level.structure.materials[usize::from(GROUND)].name;
    assert!(built.materials.iter().all(|m| m.shader != *ground));
    assert!(!built.collision.solids.is_empty());
    assert!(!built.collision.materials.contains(ground));
    // Every corner it has is one the whole has, in the same place.
    let corners = |p: &crate::Packed| -> Vec<Vec3> { p.faces.iter().flat_map(points).collect() };
    let there = corners(&all);
    let same = |a: &Vec3, b: &Vec3| (0..3).all(|k| (a[k] - b[k]).abs() < 1e-4);
    assert!(corners(&built).iter().all(|p| there.iter().any(|q| same(p, q))));
}

#[test]
fn its_key_says_whether_its_ground_is_there() {
    let all = recipe(&row(), 0, None);
    let built = bare(&all);
    assert_eq!(built.key, "whole-halo3-lockout-0-bare");
    assert!(built.is_whole() && built.problems().is_empty(), "{:?}", built.problems());
    assert!(is_bare(&built.key) && !is_bare(&all.key) && !is_bare("tower-bare"));
    assert_eq!(key_with(&built.key, true), all.key);
    assert_eq!(key_with(&built.key, false), built.key);
}

#[test]
fn it_stands_on_the_height_people_walk_at() {
    let level = everything();
    assert_eq!(floor(&level), 0.4);
    let p = packed_whole(&level);
    let corners = p.faces.iter().flat_map(points);
    let low = corners.map(|p| p[2]).fold(f32::INFINITY, f32::min);
    assert!((low + 0.9).abs() < 1e-5, "{low}");
    let bare = Level {
        played: Vec::new(),
        ..level
    };
    assert_eq!(floor(&bare), -0.5);
}

#[test]
fn what_stands_in_another_part_of_the_level_stays_there() {
    let mut level = everything();
    level.elsewhere = vec![1, 2];
    let kinds: Vec<ThingKind> = packed_whole(&level).things.iter().map(|t| t.kind).collect();
    assert_eq!(kinds, [ThingKind::Scenery, ThingKind::Weapon, ThingKind::Machine]);
}

#[test]
fn it_is_known_by_name_before_it_is_read() {
    let one = recipe(&row(), 0, None);
    assert_eq!((one.key.as_str(), one.name.as_str()), ("whole-halo3-lockout-0", "Invented"));
    let other = recipe(&row(), 2, Some("The bridge"));
    assert_eq!(other.key, "whole-halo3-lockout-2");
    assert_eq!(other.name, "Invented, The bridge");
    assert!(one.is_whole() && one.problems().is_empty(), "{:?}", one.problems());

    let mut text = String::from(
        "format = 1\n[[level]]\nname = \"halo3_lockout\"\ntitle = \"Invented\"\nstyle = \"forerunner\"\n",
    );
    one.write(&mut text);
    assert_eq!(Recipes::parse(&text).unwrap().structures, [one], "{text}");
}
