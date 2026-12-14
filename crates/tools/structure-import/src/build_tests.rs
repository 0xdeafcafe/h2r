use super::*;
use crate::scene::{Material as SceneMaterial, Mesh as SceneMesh, Picture as ScenePicture, Triangle};

const SIZE: [f32; 3] = [6.096, 3.048, 9.144];
/// The ceiling's face number in [`room`] (axis y, high side).
const CEILING: usize = 3;

fn key(path: &str) -> TagKey {
    TagKey::new(content::map::FourCC(*b"shad"), path)
}

fn any_shader(name: &str) -> Option<TagKey> {
    Some(key(name))
}

fn no_shader(_: &str) -> Option<TagKey> {
    None
}

fn material(name: &str) -> SceneMaterial {
    SceneMaterial {
        name: name.into(),
        colour: [1.0; 4],
        picture: None,
        two_sided: false,
    }
}

fn scene_of(materials: &[&str], meshes: Vec<SceneMesh>) -> Scene {
    Scene {
        up: Up::Y,
        metres: Some(1.0),
        materials: materials.iter().map(|m| material(m)).collect(),
        meshes,
        notes: Vec::new(),
    }
}

/// A closed box room of two triangles a face, facing inward, in metres, Y
/// up; `mats` is each face's material, faces in the order axis x low and
/// high, y, z.
fn room(mats: [Option<u32>; 6]) -> SceneMesh {
    let corner = |bits: usize| -> [f32; 3] {
        std::array::from_fn(|a| if bits >> a & 1 == 1 { SIZE[a] } else { 0.0 })
    };
    let positions: Vec<[f32; 3]> = (0..8).map(corner).collect();
    let centre = SIZE.map(|s| s / 2.0);
    let mut triangles = Vec::new();
    for (face, material) in mats.iter().enumerate() {
        let (axis, side) = (face / 2, face % 2);
        let (b, c) = ((axis + 1) % 3, (axis + 2) % 3);
        let at = |hb: usize, hc: usize| (side << axis) | (hb << b) | (hc << c);
        let mut q = [at(0, 0), at(1, 0), at(1, 1), at(0, 1)];
        let p = |i: usize| positions[q[i]];
        let n = cross(sub(p(1), p(0)), sub(p(2), p(0)));
        if dot(n, sub(centre, p(0))) < 0.0 {
            q.reverse();
        }
        for t in [[q[0], q[1], q[2]], [q[0], q[2], q[3]]] {
            triangles.push(Triangle {
                vertices: t.map(|v| v as u32),
                material: *material,
            });
        }
    }
    SceneMesh {
        name: "room".into(),
        positions,
        normals: Vec::new(),
        uvs: Vec::new(),
        triangles,
    }
}

fn walls() -> [Option<u32>; 6] {
    [Some(0); 6]
}

fn with_ceiling(m: u32) -> [Option<u32>; 6] {
    let mut mats = walls();
    mats[CEILING] = Some(m);
    mats
}

fn built(materials: &[&str], mats: [Option<u32>; 6]) -> Built {
    let scene = scene_of(materials, vec![room(mats)]);
    build(&scene, &Options::default(), &any_shader).unwrap()
}

#[test]
fn a_closed_room_builds() {
    let b = built(&["wall"], walls());
    let r = &b.report;
    assert_eq!((r.faces, r.joined, r.drawn_triangles), (6, 6, 12));
    assert_eq!(r.drawn_vertices, 24);
    assert_eq!(r.collision_polygons, 6);
    assert!((r.scale - 1.0 / 3.048).abs() < 1e-6);
    assert_eq!(r.up, "y");
    for (got, want) in r.bounds.iter().zip([0.0, 2.0, -3.0, 0.0, 0.0, 1.0]) {
        assert!((got - want).abs() < 1e-4, "{:?}", r.bounds);
    }
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    // The room carries no texture coordinates, and the build says so.
    assert_eq!(
        r.notes,
        vec!["mesh 0 (room): no texture coordinates; projected from the world".to_owned()]
    );
    assert_eq!(b.brushed.materials, vec![Material::Base(key("wall"))]);
    assert!(b.brushed.normals.is_empty());
    assert!(b.brushed.mesh.faces.iter().all(|f| f.points.len() == 4));
}

#[test]
fn a_room_faces_inward() {
    let b = built(&["wall"], walls());
    let centre = [1.0, -1.5, 0.5];
    for f in &b.brushed.mesh.faces {
        assert!((dot(f.normal, f.normal) - 1.0).abs() < 1e-4);
        assert!(dot(f.normal, sub(centre, f.points[0])) > 0.0);
    }
}

#[test]
fn materials_resolve_by_shader_picture_or_the_dev_ruler() {
    let mut brick = material("brick");
    brick.picture = Some(ScenePicture {
        name: "brick".into(),
        width: 3,
        height: 5,
        rgba: vec![255; 3 * 5 * 4],
    });
    let mut scene = scene_of(&["wall", "mystery"], vec![room([Some(0), Some(0), Some(1), Some(1), Some(2), Some(2)])]);
    scene.materials.insert(1, brick);
    let shader = |n: &str| (n == "wall").then(|| key(n));
    let b = build(&scene, &Options::default(), &shader).unwrap();
    // Materials: wall (0), brick (1, a picture), mystery (2, the dev ruler).
    let m = &b.brushed.materials;
    assert_eq!(m.len(), 3);
    assert_eq!(m[0], Material::Base(key("wall")));
    let Material::Picture(p) = &m[1] else { panic!("{:?}", m[1]) };
    assert_eq!(p.name, "brick");
    assert!(p.image.width.is_power_of_two() && p.image.width >= 4);
    assert!(p.image.height.is_power_of_two() && p.image.height >= 4);
    assert_eq!(p.image.pixels.len(), (p.image.width * p.image.height * 4) as usize);
    assert_eq!(m[2], Material::Stage(Surface::Ruler));
    let kinds: Vec<&str> = b.report.materials.iter().map(|r| r.kind.as_str()).collect();
    assert_eq!(kinds, ["shader", "picture", "dev"]);
    assert_eq!(b.report.materials[1].picture, Some([p.image.width, p.image.height]));
    assert_eq!(b.report.materials[0].shader.as_deref(), Some("wall"));
    assert!(b.report.problems.contains(
        &"material mystery: no shader of that name in the base and no picture; drawn with the dev ruler".to_string()
    ));
}

#[test]
fn a_colour_multiplies_the_picture() {
    let mut m = material("tint");
    m.colour = [0.5, 1.0, 1.0, 1.0];
    m.picture = Some(ScenePicture {
        name: String::new(),
        width: 4,
        height: 4,
        rgba: vec![200; 4 * 4 * 4],
    });
    let mut scene = scene_of(&[], vec![room(walls())]);
    scene.materials.push(m);
    let b = build(&scene, &Options::default(), &no_shader).unwrap();
    let Material::Picture(p) = &b.brushed.materials[0] else { panic!() };
    assert_eq!(p.name, "tint");
    assert_eq!(&p.image.pixels[..4], &[100, 200, 200, 200]);
}

#[test]
fn a_picture_is_named_for_the_last_segment_of_a_shader_path() {
    // An exported level names a material by its shader's tag path; the
    // picture made for it on the way back keeps the short name.
    let mut m = material("scenarios\\multi\\room\\shaders\\import\\Brick Wall");
    m.picture = Some(ScenePicture {
        name: String::new(),
        width: 4,
        height: 4,
        rgba: vec![200; 4 * 4 * 4],
    });
    let mut scene = scene_of(&[], vec![room(walls())]);
    scene.materials.push(m);
    let b = build(&scene, &Options::default(), &no_shader).unwrap();
    let Material::Picture(p) = &b.brushed.materials[0] else { panic!() };
    assert_eq!(p.name, "brick_wall");
}

#[test]
fn triangles_with_no_material_use_the_dev_ruler() {
    let b = built(&[], [None; 6]);
    assert_eq!(b.brushed.materials, vec![Material::Stage(Surface::Ruler)]);
    let rows: Vec<_> = b
        .report
        .problems
        .iter()
        .filter(|p| p.starts_with("triangles with no material"))
        .collect();
    assert_eq!(rows.len(), 1);
}

#[test]
fn at_is_not_drawn_but_collides() {
    let b = built(&["wall", "lid@"], with_ceiling(1));
    assert_eq!(b.brushed.mesh.faces.len(), 5);
    assert_eq!(b.report.collision_polygons, 6);
    assert_eq!(b.brushed.materials.len(), 2);
    assert!(b.report.dropped.is_empty());
}

#[test]
fn bang_is_drawn_but_does_not_collide() {
    let b = built(&["wall", "lid!"], with_ceiling(1));
    assert_eq!(b.brushed.mesh.faces.len(), 6);
    assert_eq!(b.report.collision_polygons, 5);
}

#[test]
fn a_portal_is_dropped_and_noted() {
    let b = built(&["wall", "+portal"], with_ceiling(1));
    assert_eq!(b.brushed.mesh.faces.len(), 5);
    assert_eq!(b.report.dropped.get("portal"), Some(&2));
    assert!(
        b.report
            .notes
            .contains(&"2 portal faces: clusters are not built, the level is one cluster".to_string())
    );
    assert_eq!(b.brushed.materials, vec![Material::Base(key("wall"))]);
    assert_eq!(b.report.collision_polygons, 5);
    assert_eq!(b.report.materials[1].kind, "special");
}

#[test]
fn a_sky_collides_with_the_dev_ruler() {
    let b = built(&["wall", "+sky1"], with_ceiling(1));
    assert_eq!(b.brushed.mesh.faces.len(), 5);
    assert_eq!(b.brushed.materials[1], Material::Stage(Surface::Ruler));
    assert_eq!(b.report.collision_polygons, 6);
}

#[test]
fn a_two_sided_material_doubles_the_faces() {
    let b = built(&["glass%"], walls());
    let f = &b.brushed.mesh.faces;
    assert_eq!(f.len(), 12);
    assert_eq!(b.brushed.material.len(), 12);
    assert_eq!(f[1].points, f[0].points.iter().rev().copied().collect::<Vec<_>>());
    assert_eq!(f[1].normal, f[0].normal.map(|c| -c));
    assert_eq!(b.report.drawn_vertices, 48);
    assert_eq!(b.report.collision_polygons, 6);
}

#[test]
fn the_files_normals_follow_each_face() {
    let mut mesh = room(walls());
    mesh.normals = vec![[0.0, 1.0, 0.0]; 8];
    let scene = scene_of(&["wall"], vec![mesh]);
    let b = build(&scene, &Options::default(), &any_shader).unwrap();
    assert_eq!(b.brushed.normals.len(), 6);
    // Y up: a file's +Y normal is the game's +Z.
    assert!(b.brushed.normals.iter().all(|n| n.len() == 4 && n.iter().all(|v| *v == [0.0, 0.0, 1.0])));
}

#[test]
fn too_many_vertices_are_refused() {
    let n = 22_000;
    let mut positions = Vec::new();
    let mut triangles = Vec::new();
    for i in 0..n {
        let x = i as f32 * 2.0;
        positions.extend([[x, 0.0, 0.0], [x + 1.0, 0.0, 0.0], [x, 0.0, 1.0]]);
        let b = (i * 3) as u32;
        triangles.push(Triangle { vertices: [b, b + 1, b + 2], material: Some(0) });
    }
    let mesh = SceneMesh { name: String::new(), positions, normals: Vec::new(), uvs: Vec::new(), triangles };
    let scene = scene_of(&["wall"], vec![mesh]);
    let err = build(&scene, &Options::default(), &any_shader).unwrap_err();
    assert!(matches!(err, Error::TooBig { value: 66_000, max: 65_535, .. }), "{err}");
}

#[test]
fn a_file_with_no_unit_is_read_as_metres() {
    let mut scene = scene_of(&["wall"], vec![room(walls())]);
    scene.metres = None;
    let b = build(&scene, &Options::default(), &any_shader).unwrap();
    assert!(b.report.notes.contains(&"the file has no unit: read as metres".to_string()));
    assert!((b.report.scale - 1.0 / 3.048).abs() < 1e-6);
}

#[test]
fn a_bad_scale_or_an_empty_scene_is_refused() {
    let scene = scene_of(&["wall"], vec![room(walls())]);
    for s in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        let opts = Options { scale: Some(s), ..Options::default() };
        assert!(matches!(build(&scene, &opts, &any_shader), Err(Error::Build(_))));
    }
    let hidden = scene_of(&["wall", "lid@"], vec![room([Some(1); 6])]);
    assert!(matches!(build(&hidden, &Options::default(), &any_shader), Err(Error::Build(_))));
}

#[test]
fn z_up_is_left_alone() {
    let mut scene = scene_of(&["wall"], vec![room(walls())]);
    scene.up = Up::Z;
    let b = build(&scene, &Options::default(), &any_shader).unwrap();
    assert_eq!(b.report.up, "z");
    assert!((b.report.bounds[5] - 9.144 / 3.048).abs() < 1e-4);
}

#[test]
fn the_same_scene_builds_the_same_twice() {
    let scene = scene_of(&["wall", "lid@"], vec![room(with_ceiling(1))]);
    let a = build(&scene, &Options::default(), &any_shader).unwrap();
    let b = build(&scene, &Options::default(), &any_shader).unwrap();
    assert_eq!(a.brushed, b.brushed);
    assert_eq!(a.report, b.report);
}

#[test]
fn a_quad_lying_on_a_wall_imports_and_reports_the_overlap() {
    // A square on the wall at x = 0, facing into the room like the wall.
    let overlay = SceneMesh {
        name: "overlay".into(),
        positions: vec![[0.0, 1.0, 2.0], [0.0, 2.0, 2.0], [0.0, 2.0, 4.0], [0.0, 1.0, 4.0]],
        normals: Vec::new(),
        uvs: Vec::new(),
        triangles: [[0, 1, 2], [0, 2, 3]]
            .into_iter()
            .map(|vertices| Triangle { vertices, material: Some(0) })
            .collect(),
    };
    let scene = scene_of(&["wall"], vec![room(walls()), overlay]);
    let b = build(&scene, &Options::default(), &any_shader).expect("imports");
    let r = &b.report;
    assert_eq!((r.overlaps_cut, r.overlaps_covered), (0, 1));
    assert_eq!(r.collision_polygons, 6);
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    assert!(r.notes.contains(
        &"1 colliding faces overlapped others on one plane: 0 cut, 1 under another left out of collision (mark an overlay render-only with `!`)"
            .to_string()
    ));
    assert_eq!(b.brushed.mesh.faces.len(), 7);
}

/// The collision surfaces that have flag bit `bit` (the ceiling is two
/// triangles that join into one polygon: one surface).
fn surfaces_with(b: &Built, bit: u8) -> usize {
    b.brushed.collision.surfaces.iter().filter(|s| s.flags & bit != 0).count()
}

#[test]
fn a_ladder_symbol_sets_the_climbable_flag() {
    let b = built(&["wall", "rungs^"], with_ceiling(1));
    assert_eq!(b.report.climbable, 1);
    assert_eq!(b.report.invisible, 0);
    assert_eq!(surfaces_with(&b, 0x04), 1);
    assert_eq!(surfaces_with(&b, 0x02), 0);
    // A ladder is drawn.
    assert_eq!(b.brushed.mesh.faces.len(), 6);
}

#[test]
fn invisible_symbols_set_the_invisible_flag() {
    for name in ["lid@", "lid*"] {
        let b = built(&["wall", name], with_ceiling(1));
        assert_eq!(b.report.invisible, 1, "{name}");
        assert_eq!(surfaces_with(&b, 0x02), 1, "{name}");
        assert_eq!(surfaces_with(&b, 0x04), 0, "{name}");
        assert_eq!(b.brushed.mesh.faces.len(), 5, "{name}");
        // `*` is read, not ignored.
        assert!(b.report.notes.iter().all(|n| !n.contains("ignored")), "{:?}", b.report.notes);
    }
}

#[test]
fn flags_are_kept_apart_and_combine() {
    let b = built(&["wall", "pane%^@"], with_ceiling(1));
    assert_eq!(surfaces_with(&b, 0x07), 1);
    assert_eq!(surfaces_with(&b, 0x01), 1);
    assert_eq!(b.report.climbable, 1);
    assert_eq!(b.report.invisible, 1);
    assert_eq!(b.report.collision_polygons, 6);
    // A breakable name is two-sided, and the report says the rest is not done.
    let b = built(&["wall", "glass-"], with_ceiling(1));
    assert_eq!(surfaces_with(&b, 0x01), 1);
    assert!(b.report.notes.iter().any(|n| n.contains("- (breakable: two-sided only)")));
}

#[test]
fn a_collection_prefix_is_tried_after_the_whole_name() {
    let only_base = |n: &str| (n == "metal_roof").then(|| key(n));
    let scene = scene_of(&["City Metal_Roof"], vec![room(walls())]);
    let b = build(&scene, &Options::default(), &only_base).unwrap();
    assert_eq!(b.brushed.materials, vec![Material::Base(key("metal_roof"))]);
    assert_eq!(b.report.materials[0].kind, "shader");
    // A shader of the whole name wins.
    let both = |n: &str| matches!(n, "city metal_roof" | "metal_roof").then(|| key(n));
    let b = build(&scene, &Options::default(), &both).unwrap();
    assert_eq!(b.brushed.materials, vec![Material::Base(key("city metal_roof"))]);
}

#[test]
fn the_no_shadow_symbol_is_a_material_property() {
    let b = built(&["wall", "lamp="], with_ceiling(1));
    assert_eq!(b.brushed.materials.len(), 2);
    assert_eq!(b.brushed.props.len(), 2);
    assert!(!b.brushed.props[0].no_shadow);
    assert!(b.brushed.props[1].no_shadow);
    // Without one, the list stays empty.
    let plain = built(&["wall"], walls());
    assert!(plain.brushed.props.is_empty());
}
