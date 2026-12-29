use building_kit::{Corner, Face, Material, Part};
use structure_pack::placed::Placements;
use structure_pack::{Plane, Sketch, Solid, Stand, Style};

use super::*;

/// A floor of eight by four, of squares, all of it solid.
fn floor() -> Level {
    let mut level = Level::default();
    level.structure.materials = vec![Material::new(r"shaders\floor", false)];
    level.collision.materials = vec![r"shaders\floor".into()];
    let corner = |x: f32, y: f32| Corner {
        position: [x, y, 1.0],
        normal: [0.0, 0.0, 1.0],
        uv: [x, y],
    };
    for (x, y) in (0..8).flat_map(|x| (0..4).map(move |y| (x as f32, y as f32))) {
        let ring = [corner(x, y), corner(x + 1.0, y), corner(x + 1.0, y + 1.0), corner(x, y + 1.0)];
        for [a, b, c] in [[0, 1, 2], [0, 2, 3]] {
            level.structure.faces.push(Face {
                corners: [ring[a], ring[b], ring[c]],
                material: 0,
                part: Part::Room(0),
            });
        }
        level.collision.solids.push(Solid {
            ring: ring.map(|c| c.position).to_vec(),
            material: Some(0),
            flags: 0,
            placement: None,
        });
    }
    level
}

fn row() -> LevelRow {
    LevelRow {
        name: "invented".into(),
        title: "Invented".into(),
        style: Style::Human,
        ground: Vec::new(),
        built: Vec::new(),
        rock: Vec::new(),
    }
}

#[test]
fn a_level_of_several_parts_is_several_things() {
    let one = recipes(&row(), &["invented".into()]);
    assert_eq!(one.len(), 1);
    assert_eq!(one[0].name, "Invented");
    let two = recipes(&row(), &["the bridge".into(), "the city".into()]);
    let names: Vec<&str> = two.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["Invented, the bridge", "Invented, the city"]);
    assert_eq!((two[0].bsp, two[1].bsp), (0, 1));
    assert_ne!(two[0].key, two[1].key);
}

#[test]
fn a_whole_level_is_sliced_where_it_stands() {
    let recipe = recipes(&row(), &["invented".into()]).remove(0);
    let all = cut(&floor(), &row(), &recipe).unwrap();
    assert_eq!((all.faces.len(), all.collision.solids.len()), (64, 32));
    let mut map = Placements::default();
    let id = map.add(&recipe, Stand { at: [100.0, 0.0, 5.0], turn: 90.0 });
    // It is eight long along y now, and this is through its middle.
    let plane = Plane { at: [100.0, 0.0, 0.0], normal: [0.0, 1.0, 0.0] };
    let other = map.slice(id, &plane, &Sketch::of(&all).faces).unwrap().unwrap();
    let [a, b] = [id, other].map(|id| map.get(id).unwrap());
    let [one, two] = [a, b].map(|p| p.of(&all));
    assert_eq!((one.faces.len(), two.faces.len()), (32, 32));
    assert_eq!((one.collision.solids.len(), two.collision.solids.len()), (16, 16));
    assert_eq!((a.at, b.at), ([100.0, 2.0, 5.0], [100.0, -2.0, 5.0]));
}

#[test]
fn a_part_with_nothing_drawn_says_so() {
    let recipe = recipes(&row(), &["invented".into()]).remove(0);
    let why = cut(&Level::default(), &row(), &recipe).unwrap_err().to_string();
    assert_eq!(why, "nothing is drawn in Invented");
}
