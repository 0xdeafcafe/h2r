use std::io::Cursor;

use map::Map;
use tags::defs::{self, Defs, Record, Val};
use tags::model::RenderModelGeometry;

use super::*;
use crate::fixture::fixture;
use crate::tests::Raw;

/// A box from `lo` to `hi`, a corner for each face of it, of `paint`, that
/// follows `bone`.
fn block(name: &str, lo: [f32; 3], hi: [f32; 3], paint: usize, bone: i16) -> Part {
    let mut part = Part { name: name.to_owned(), vertices: Vec::new(), faces: Vec::new() };
    for k in 0..3 {
        for (side, at) in [(1.0f32, hi), (-1.0, lo)] {
            let mut normal = [0.0; 3];
            normal[k] = side;
            let (a, b) = ((k + 1) % 3, (k + 2) % 3);
            let base = part.vertices.len() as u32;
            for (x, y) in [(0, 0), (1, 0), (1, 1), (0, 1)] {
                let mut position = at;
                position[a] = [lo, hi][x][a];
                position[b] = [lo, hi][y][b];
                part.vertices.push(Vertex { position, normal, uv: [x as f32, y as f32], bones: [(bone, 1.0), (-1, 0.0), (-1, 0.0), (-1, 0.0)] });
            }
            for f in [[0, 1, 2], [0, 2, 3]] {
                let [p, q, r] = f.map(|i| base + i);
                part.faces.push(Face { vertices: if side > 0.0 { [p, q, r] } else { [p, r, q] }, paint });
            }
        }
    }
    part
}

fn bone(name: &str, parent: Option<usize>, translation: [f32; 3]) -> Bone {
    Bone { name: name.to_owned(), parent, rotation: [0.0, 0.0, 0.0, 1.0], translation }
}

fn paint(name: &str) -> Paint {
    Paint { name: name.to_owned(), picture: Rgba { width: 4, height: 4, pixels: vec![200; 64] } }
}

/// A chest with a lid that follows a bone of its own.
fn chest() -> Brought {
    Brought {
        name: "chest".to_owned(),
        bones: vec![bone("frame", None, [0.0; 3]), bone("lid", Some(0), [0.0, 0.0, 1.0])],
        paints: vec![paint("wood"), paint("brass")],
        parts: vec![block("body", [-0.5, -0.5, 0.0], [0.5, 0.5, 1.0], 0, 0), block("lid", [-0.5, -0.5, 1.0], [0.5, 0.5, 1.25], 1, 1)],
        mass: None,
    }
}

#[test]
fn a_solid_part_is_hit_and_bumped_into_as_it_is_drawn() {
    let made = shapes(&chest()).unwrap();
    assert!(made.notes.is_empty(), "{:?}", made.notes);
    assert_eq!(made.shots.iter().map(Vec::len).collect::<Vec<_>>(), [1, 1]);
    let (bone, lid) = &made.shots[1][0];
    assert_eq!((*bone, lid.surfaces.len()), (1, 6));
    // In the space of the bone it follows.
    let low = lid.vertices.iter().map(|v| v.point[2]).fold(f32::MAX, f32::min);
    assert!(low.abs() < 1e-5, "{low}");
    // The bumps are the same boxes, in the model's.
    let volume: f32 = made.bumps.iter().map(|h| h.volume).sum();
    assert!((volume - 1.25).abs() < 1e-3, "{volume}");
    let top = made.bumps.iter().flat_map(|h| &h.vertices).map(|v| v[2]).fold(f32::MIN, f32::max);
    assert!((top - 1.25).abs() < 1e-4, "{top}");
    assert!((made.mass - 1.25 * DENSITY).abs() < 10.0, "{}", made.mass);
}

#[test]
fn a_sheet_still_bumps_and_a_heap_of_triangles_is_split() {
    let mut sheet = chest();
    sheet.parts.truncate(1);
    sheet.parts[0].faces.truncate(2);
    let made = shapes(&sheet).unwrap();
    assert_eq!(made.bumps.len(), 1);
    assert!(made.bumps[0].volume > 0.0);
    assert_eq!(made.shots[0].len(), 1);

    let mut many = chest().parts.remove(0);
    many.faces = many.faces.iter().copied().cycle().take(PART_TRIANGLES + 1).collect();
    let pieces = split(&many);
    assert_eq!(pieces.iter().map(|p| p.faces.len()).collect::<Vec<_>>(), [PART_TRIANGLES, 1]);
    assert_eq!(pieces.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["body", "body_2"]);
    assert_eq!(pieces[1].vertices.len(), 3);
}

#[test]
fn the_tags_go_into_a_map_and_read_back() {
    let bytes = fixture(0);
    let mut map = Map::from_reader(Cursor::new(bytes)).unwrap();
    let shading = Shading::read(&mut map).unwrap();
    let mut set = TagSet::from_map(&mut map).unwrap();
    crate::kit::make_index_room(&mut set);
    let model = chest();
    let path = r"mine\chest";
    let (added, _) = install(&mut set, &shading, path, &model, None).unwrap();
    let made: Vec<_> = added.tags.iter().map(|(g, p, _)| (*g, p.clone())).collect();
    let mut wanted = paths(&model, path);
    wanted.sort();
    let mut sorted = made.clone();
    sorted.sort();
    assert_eq!(sorted, wanted);
    // The same path twice is refused.
    assert!(install(&mut set, &shading, path, &model, None).is_err());

    let out = set.build().unwrap().0;
    let mut map = Map::from_reader(Cursor::new(out.clone())).unwrap();
    let find = |map: &Map<Cursor<Vec<u8>>>, g: &[u8; 4]| {
        map.tags().iter().find(|t| t.group == FourCC(*g) && t.name.as_deref() == Some(path)).map(|t| t.id).unwrap()
    };
    let mode = find(&map, b"mode");
    let read = RenderModelGeometry::read(&mut map, mode, &mut Raw(out)).unwrap();
    assert_eq!(read.nodes.len(), 2);
    assert_eq!(read.materials.len(), 2);
    assert_eq!(read.sections.len(), 2);
    for s in &read.sections {
        assert_eq!(s.geometry.parts.iter().map(|p| s.geometry.part_triangles(p).len()).sum::<usize>(), 12);
    }

    // The first region names the model's one body, or it would fall through
    // the ground.
    let hlmt = set.find(FourCC(*b"hlmt"), path).and_then(|id| set.tag(id)).unwrap();
    let TagPayload::Built(root) = &hlmt.payload else { panic!("not made here") };
    let model = defs::from_built(Defs::builtin().group(FourCC(*b"hlmt")).unwrap(), root).unwrap();
    let rows = |r: &Record, name: &str| match r.get(name) {
        Some(Val::Block(rows)) => rows.clone(),
        other => panic!("{name}: {other:?}"),
    };
    let bodies: Vec<_> = rows(&model, "regions")
        .iter()
        .map(|r| (r.get("physics_region").cloned(), rows(r, "permutations")[0].get("physics_permutation").cloned()))
        .collect();
    assert_eq!(bodies[0], (Some(Val::Int(0)), Some(Val::Int(0))));
    assert!(bodies.len() > 1 && bodies[1..].iter().all(|b| *b == (Some(Val::Int(-1)), Some(Val::Int(-1)))), "{bodies:?}");
}

#[test]
fn names_are_the_games_kind() {
    assert_eq!(name_of("Front Wheel.001", "part"), "front_wheel_001");
    assert_eq!(name_of("  ", "part"), "part");
    assert_eq!(name_of(&"x".repeat(80), "part").len(), NAME_LEN);
    assert_eq!(numbered(&"x".repeat(31), 12).len(), NAME_LEN);
}

#[test]
fn a_model_whose_lists_disagree_is_refused() {
    let mut bad = chest();
    bad.parts[0].faces[0].paint = 9;
    assert!(bad.check().unwrap_err().to_string().contains("material"));
    let mut bad = chest();
    bad.bones[1].parent = Some(1);
    assert!(bad.check().is_err());
}
