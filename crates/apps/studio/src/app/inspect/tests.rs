use geometry_edit::mesh_edit::Corner;

use super::*;

pub(crate) fn level() -> LevelSoup {
    // Two coplanar triangles joined along an edge in coincident vertices,
    // the second one's lightmap chart far from the first: a lightmap seam.
    let lm = |u: f32| Corner { lightmap: [u, 0.0], normal: [0.0, 0.0, 1.0], ..Corner::default() };
    let source = Source {
        positions: vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
        ],
        corners: vec![lm(0.1), lm(0.1), lm(0.1), lm(0.5), lm(0.5), lm(0.5)],
        triangles: vec![[0, 1, 2], [3, 4, 5]],
        groups: vec![0, 1],
        materials: vec![7, 7],
        ..Source::default()
    };
    LevelSoup { source, spans: vec![Span { area: Area::Cluster(4), triangles: 0..2, first_vertex: 0 }] }
}

#[test]
fn a_face_address_is_read_back_as_it_was_written() {
    let f = FaceAddr { bsp: 1, area: Area::Instance(30), part: 2, triangle: 418 };
    assert_eq!(f.address().to_string(), "game:face/1/i30/2/418");
    assert_eq!(FaceAddr::parse(&f.rest()), Ok(f));
    assert_eq!(FaceAddr::parse("face/0/c7/1/0").unwrap().area, Area::Cluster(7));
    for bad in ["face/0/c7/1", "face/0/x7/1/0", "face/0/c7/1/0/9", "pixel/a/1,1@0", "face/a/c0/0/0"] {
        assert!(FaceAddr::parse(bad).is_err(), "{bad}");
    }
    assert_eq!(place_of("pixel/game:0:0/1,2@3"), Place::Pixel);
    assert_eq!(place_of("object/0x1"), Place::Other);
    assert_eq!(place_of("face/0/c7/1/0"), Place::Face(FaceAddr::parse("face/0/c7/1/0").unwrap()));
}

#[test]
fn a_click_hops_to_the_nearest_hit_and_a_shift_click_to_the_pixel() {
    let pick = json!({
        "frame": 12, "view": "game:0:0", "window": [1000, 500],
        "hits": [
            {"kind": "object", "handle": "0x0001000a", "tested": "bounding_sphere"},
            {"kind": "structure", "bsp": 0, "instance": 3, "part": 1, "triangle": 9, "tested": "triangles"},
        ],
    });
    let l = landing(&pick, [0.5, 0.5], false);
    assert_eq!(l.hop, places::game_address(0x0001_000a));
    assert_eq!(l.rail, [FaceAddr { bsp: 0, area: Area::Instance(3), part: 1, triangle: 9 }.address()]);
    let l = landing(&pick, [0.5, 0.5], true);
    assert_eq!(l.hop.to_string(), "game:pixel/game:0:0/500,250@12");
    assert_eq!(l.rail.len(), 2);
    assert!(l.hits.contains_key("game:pixel/game:0:0/500,250@12"), "the pixel keeps the face under it");
}

#[test]
fn a_face_is_found_by_vertices_or_by_its_place_in_its_part() {
    let level = level();
    let f = FaceAddr { bsp: 0, area: Area::Cluster(4), part: 1, triangle: 0 };
    assert_eq!(level.find(&f, None), Some(1), "the first triangle of part 1");
    assert_eq!(level.find(&FaceAddr { triangle: 1, ..f }, None), None);
    // Vertices are the section's own, whatever the index order.
    assert_eq!(level.find(&FaceAddr { part: 0, ..f }, Some([5, 3, 4])), Some(1));
    assert_eq!(level.address_of(0, 1), Some(f));
}

#[test]
fn explaining_a_face_names_its_neighbours_and_the_findings_on_it() {
    let level = level();
    let f = FaceAddr { bsp: 0, area: Area::Cluster(4), part: 1, triangle: 0 };
    let hit = json!({"bary": [0.2, 0.3, 0.5], "vertices": [3, 4, 5]});
    let e = explain(&level, &f, Some(&hit)).unwrap();
    assert_eq!(e.address, "game:face/0/c4/1/0");
    assert_eq!(e.material, Some(7));
    assert_eq!(e.bary, Some([0.2, 0.3, 0.5]));
    assert!((e.face.area - 0.5).abs() < 1e-6);
    // Edge 2 (vertex 5 to 3) is the joint with the first triangle: its
    // vertices coincide with that one's, the lightmap does not.
    let joint = &e.neighbours[2];
    assert_eq!(joint.0.shared, seams::Shared::Coincident);
    assert_eq!(joint.1.as_deref(), Some("game:face/0/c4/0/0"));
    assert!((joint.0.lightmap_gap - 0.4).abs() < 1e-6);
    assert!(e.findings.iter().any(|f| f.kind == Kind::LightmapSeam), "{:?}", e.findings);
    let j = e.json();
    assert_eq!(j["neighbours"][2]["shared"], "coincident");
    assert_eq!(j["lightmap"]["rect"], json!([[0.5, 0.0], [0.5, 0.0]]));
    // A triangle the level does not have is refused by name.
    let gone = explain(&level, &FaceAddr { triangle: 5, ..f }, None).unwrap_err();
    assert!(gone.contains("no such triangle"), "{gone}");
}

#[test]
fn a_picked_face_is_let_go_when_another_level_opens() {
    let mut app = App::new();
    let face = FaceAddr { bsp: 0, area: Area::Cluster(4), part: 1, triangle: 0 }.address();
    app.pairing.inspect.landed = Some(face.clone());
    app.inspect_sync();
    assert_eq!(app.pairing.inspect.landed, Some(face), "the first level read keeps it");
    (app.inspect_cache.map, app.inspect_cache.rev) = (Some("lockout".into()), None);
    app.inspect_sync();
    assert!(app.pairing.inspect.landed.is_none() && app.pairing.inspect.rail.is_empty());
}
