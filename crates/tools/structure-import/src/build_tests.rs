use super::*;
use crate::scene::{Material as SceneMaterial, Mesh as SceneMesh, Picture as ScenePicture, Triangle};

const SIZE: [f32; 3] = [6.096, 3.048, 9.144];
/// The ceiling's face number in [`room`] (axis y, high side).
const CEILING: usize = 3;

fn key(path: &str) -> TagKey {
    TagKey::new(content::map::FourCC(*b"shad"), path)
}

/// `b` without its timings, which differ from run to run.
fn untimed(mut b: Built) -> Built {
    b.report.timings.clear();
    b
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
        cut_out: false,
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
        object: None,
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
    // Lit flat: Studio's GPU bake lights an imported level.
    assert_eq!(b.brushed.lighting, Lighting::Flat);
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
fn a_material_that_cuts_out_has_a_picture_of_its_own_that_does() {
    let leaf = |cut_out| {
        let rgba = [[40, 60, 20, 255], [0, 0, 0, 0]].concat().repeat(8);
        let picture = ScenePicture { name: "leaf".into(), width: 4, height: 4, rgba };
        SceneMaterial { picture: Some(picture), cut_out, ..material("leaf") }
    };
    let mut scene = scene_of(&[], vec![room([Some(0), Some(0), Some(1), Some(1), Some(2), Some(2)])]);
    scene.materials = vec![leaf(true), leaf(false), leaf(true)];
    let b = build(&scene, &Options::default(), &no_shader).unwrap();
    b.brushed.check().unwrap();
    let made: Vec<(&str, bool, u8)> = b
        .brushed
        .materials
        .iter()
        .map(|m| match m {
            Material::Picture(p) => (p.name.as_str(), p.cut_out, p.image.pixels[7]),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(made, [("leaf", true, 0), ("leaf_2", false, 0)]);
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
fn a_portal_face_is_neither_drawn_nor_dropped() {
    let b = built(&["wall", "+portal"], with_ceiling(1));
    assert_eq!(b.brushed.mesh.faces.len(), 5);
    assert!(b.report.dropped.is_empty(), "{:?}", b.report.dropped);
    // The two triangles of the ceiling are one portal polygon.
    assert_eq!(b.report.portal_faces, 1);
    assert!(b.brushed.zones.is_some());
    assert_eq!(b.brushed.materials, vec![Material::Base(key("wall"))]);
    assert_eq!(b.report.collision_polygons, 5);
    assert_eq!(b.report.materials[1].kind, "special");
}

#[test]
fn a_sky_collides_with_no_material() {
    let b = built(&["wall", "+sky1"], with_ceiling(1));
    assert_eq!(b.brushed.mesh.faces.len(), 5);
    // No palette entry for the sky: its surfaces carry 0xffff.
    assert_eq!(b.brushed.materials, vec![Material::Base(key("wall"))]);
    let none = b.brushed.collision.surfaces.iter().filter(|s| s.material == 0xffff).count();
    assert!(none >= 1);
    assert!(b.brushed.collision.surfaces.iter().all(|s| s.material == 0xffff || s.material == 0));
    assert!(b.report.problems.is_empty(), "{:?}", b.report.problems);
    let seam = built(&["wall", "+seamsealer"], with_ceiling(1));
    assert_eq!(seam.brushed.materials.len(), 1);
    assert!(seam.brushed.collision.surfaces.iter().any(|s| s.material == 0xffff));
    assert_eq!(b.report.collision_polygons, 6);
    assert!(b.report.notes.iter().any(|n| n.contains("`+sky1` and up")), "{:?}", b.report.notes);
    assert!(b.brushed.zones.is_none());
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
    assert_eq!(untimed(a).report, untimed(b).report);
}

#[test]
fn a_quad_lying_on_a_wall_imports_and_reports_the_overlap() {
    // A square on the wall at x = 0, facing into the room like the wall.
    let overlay = SceneMesh {
        name: "overlay".into(),
        object: None,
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

// Rooms and portals. Scenes here are in world units, Z up: room `i` spans
// x in [4.5 i, 4.5 i + 4], y in [0, 4], z in [0, 3]; rooms in a row are
// joined by a doorway (y in [1.5, 2.5], z in [0, 2]) through a wall half
// a unit thick.

const ROOM: f32 = 4.0;
const WALL: f32 = 0.5;
const DOOR_Y: [f32; 2] = [1.5, 2.5];
const DOOR_TOP: f32 = 2.0;

/// The materials of the room scenes, by index.
const ROOM_MATERIALS: [&str; 6] = ["wall", "+portal", "carpet!", "ground@", "+sky", "+portal<"];
const M_WALL: u32 = 0;
const M_PORTAL: u32 = 1;
const M_CARPET: u32 = 2;
const M_GROUND: u32 = 3;
const M_SKY: u32 = 4;
const M_ONE_WAY: u32 = 5;

type Quad = ([[f32; 3]; 4], u32);

/// A rectangle on `axis = at` over `lo..hi` on the other two axes, facing
/// `+axis` when `up`.
fn rect(axis: usize, at: f32, up: bool, lo: [f32; 3], hi: [f32; 3]) -> [[f32; 3]; 4] {
    let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
    let corner = |a: f32, b: f32| {
        let mut p = [0.0; 3];
        p[axis] = at;
        p[u] = a;
        p[v] = b;
        p
    };
    let mut q = [corner(lo[u], lo[v]), corner(hi[u], lo[v]), corner(hi[u], hi[v]), corner(lo[u], hi[v])];
    if !up {
        q.reverse();
    }
    q
}

fn room_x(i: usize) -> [f32; 2] {
    let x0 = i as f32 * (ROOM + WALL);
    [x0, x0 + ROOM]
}

/// A point in the middle of room `i`.
fn room_centre(i: usize) -> [f32; 3] {
    let [x0, x1] = room_x(i);
    [(x0 + x1) / 2.0, ROOM / 2.0, 1.5]
}

/// The x of the doorway's middle.
fn door_x() -> f32 {
    room_x(0)[1] + WALL / 2.0
}

/// Two rooms and their doorway, faces towards the rooms; the floors
/// collide only, a carpet spanning both rooms is drawn only. `ceiling` is
/// each room's ceiling material.
fn two_rooms(ceiling: [u32; 2]) -> Vec<Quad> {
    let mut out = Vec::new();
    let door_wall = |at: f32, up: bool, out: &mut Vec<Quad>| {
        out.push((rect(0, at, up, [0.0; 3], [0.0, DOOR_Y[0], 3.0]), M_WALL));
        out.push((rect(0, at, up, [0.0, DOOR_Y[1], 0.0], [0.0, ROOM, 3.0]), M_WALL));
        out.push((rect(0, at, up, [0.0, DOOR_Y[0], DOOR_TOP], [0.0, DOOR_Y[1], 3.0]), M_WALL));
    };
    for i in 0..2 {
        let [x0, x1] = room_x(i);
        out.push((rect(2, 0.0, true, [x0, 0.0, 0.0], [x1, ROOM, 0.0]), M_GROUND));
        out.push((rect(2, 3.0, false, [x0, 0.0, 0.0], [x1, ROOM, 0.0]), ceiling[i]));
        out.push((rect(1, 0.0, true, [x0, 0.0, 0.0], [x1, 0.0, 3.0]), M_WALL));
        out.push((rect(1, ROOM, false, [x0, 0.0, 0.0], [x1, 0.0, 3.0]), M_WALL));
        if i == 0 {
            out.push((rect(0, x0, true, [0.0; 3], [0.0, ROOM, 3.0]), M_WALL));
            door_wall(x1, false, &mut out);
            let t = [x1, x1 + WALL];
            out.push((rect(2, 0.0, true, [t[0], DOOR_Y[0], 0.0], [t[1], DOOR_Y[1], 0.0]), M_GROUND));
            out.push((rect(2, DOOR_TOP, false, [t[0], DOOR_Y[0], 0.0], [t[1], DOOR_Y[1], 0.0]), M_WALL));
            out.push((rect(1, DOOR_Y[0], true, [t[0], 0.0, 0.0], [t[1], 0.0, DOOR_TOP]), M_WALL));
            out.push((rect(1, DOOR_Y[1], false, [t[0], 0.0, 0.0], [t[1], 0.0, DOOR_TOP]), M_WALL));
        } else {
            door_wall(x0, true, &mut out);
            out.push((rect(0, x1, false, [0.0; 3], [0.0, ROOM, 3.0]), M_WALL));
        }
    }
    let far = room_x(1)[1];
    out.push((rect(2, 0.0, true, [0.0; 3], [far, ROOM, 0.0]), M_CARPET));
    out
}

/// The portal quad filling the doorway, facing `+x`, of material `m`.
fn door_portal(m: u32) -> Quad {
    (rect(0, door_x(), true, [0.0, DOOR_Y[0], 0.0], [0.0, DOOR_Y[1], DOOR_TOP]), m)
}

/// A scene of `quads`, two triangles each, in world units with Z up.
fn quad_scene(materials: &[&str], quads: &[Quad]) -> Scene {
    let mut positions = Vec::new();
    let mut triangles = Vec::new();
    for (q, m) in quads {
        let b = positions.len() as u32;
        positions.extend(q);
        for t in [[b, b + 1, b + 2], [b, b + 2, b + 3]] {
            triangles.push(Triangle { vertices: t, material: Some(*m) });
        }
    }
    let mesh = SceneMesh { name: "rooms".into(), object: None, positions, normals: Vec::new(), uvs: Vec::new(), triangles };
    let mut scene = scene_of(materials, vec![mesh]);
    scene.up = Up::Z;
    scene.metres = Some(METRES_PER_UNIT);
    scene
}

fn build_rooms(quads: &[Quad]) -> Built {
    build(&quad_scene(&ROOM_MATERIALS, quads), &Options::default(), &any_shader).expect("builds")
}

/// The room the open point `p` is in.
fn room_at(b: &Built, p: [f32; 3]) -> u16 {
    let z = b.brushed.zones.as_ref().expect("zones");
    let leaf = collision_build::query::locate(&b.brushed.collision, p).expect("in a leaf");
    z.leaves[leaf]
}

/// Every face's room is the room just off its middle.
fn faces_in_their_rooms(b: &Built) {
    let z = b.brushed.zones.as_ref().expect("zones");
    assert_eq!(z.face.len(), b.brushed.mesh.faces.len());
    for (f, &c) in b.brushed.mesh.faces.iter().zip(&z.face) {
        let m = centroid(&f.points);
        let p = std::array::from_fn(|a| m[a] + f.normal[a] * 0.05);
        assert_eq!(room_at(b, p), c, "face at {m:?}");
    }
}

#[test]
fn a_doorway_portal_makes_two_rooms() {
    let mut quads = two_rooms([M_WALL; 2]);
    quads.push(door_portal(M_PORTAL));
    let b = build_rooms(&quads);
    let r = &b.report;
    let z = b.brushed.zones.as_ref().expect("zones");
    assert_eq!((z.clusters, z.portals.len()), (2, 1));
    assert_eq!((r.clusters, r.portals, r.portal_faces, r.idle_portals, r.auto_portals), (2, 1, 1, 0, 0));
    assert_eq!(z.portals[0].points.len(), 4);
    assert_eq!(z.portals[0].flags, 0);
    let (a, c) = (room_at(&b, room_centre(0)), room_at(&b, room_centre(1)));
    assert_ne!(a, c);
    let mut pair = z.portals[0].clusters;
    pair.sort_unstable();
    assert_eq!(pair, [a.min(c), a.max(c)]);
    assert!(z.sky.is_empty());
    assert_eq!(z.leaves.len(), b.brushed.collision.leaves.len());
    // The carpet runs through both rooms and is cut in two at the portal.
    let carpet = b.brushed.materials.iter().position(|m| *m == Material::Base(key("carpet"))).unwrap() as u16;
    let pieces: Vec<usize> = (0..b.brushed.material.len()).filter(|&i| b.brushed.material[i] == carpet).collect();
    assert_eq!(pieces.len(), 2);
    assert_ne!(z.face[pieces[0]], z.face[pieces[1]]);
    assert!(r.faces_cut >= 1);
    assert_eq!(r.faces_unplaced, 0);
    faces_in_their_rooms(&b);
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    assert_eq!(untimed(b), untimed(build_rooms(&quads)), "the same scene builds the same");
}

#[test]
fn rooms_without_a_portal_are_one_cluster() {
    let b = build_rooms(&two_rooms([M_WALL; 2]));
    assert!(b.brushed.zones.is_none());
    assert_eq!((b.report.clusters, b.report.portals, b.report.portal_faces), (1, 0, 0));
}

#[test]
fn a_portal_floating_in_a_room_joins_nothing() {
    let mut quads = two_rooms([M_WALL; 2]);
    quads.push((rect(0, 2.0, true, [0.0, 1.0, 0.5], [0.0, 3.0, 2.5]), M_PORTAL));
    let b = build_rooms(&quads);
    let z = b.brushed.zones.as_ref().expect("zones");
    assert_eq!((z.clusters, z.portals.len()), (1, 0));
    assert_eq!(b.report.idle_portals, 1);
    let rows: Vec<&String> = b.report.problems.iter().filter(|p| p.contains("joins no two rooms")).collect();
    assert_eq!(rows.len(), 1, "{:?}", b.report.problems);
    assert!(rows[0].starts_with("portal at (2.00, 2.00, 1.50)"), "{}", rows[0]);
    assert!(rows[0].contains("the space meets round it through a gap about"), "{}", rows[0]);
    let notes = &b.report.idle_leaks;
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert_eq!(notes[0].portal, 0);
    assert!(!notes[0].solid && notes[0].links >= 1, "{notes:?}");
}

#[test]
fn a_portal_short_of_its_doorway_says_where_the_gap_is_in_the_files_units() {
    // The portal stops 0.3 short of the doorway's far side in y. The
    // file is read at two scales: the note's numbers stay the file's.
    let top = DOOR_Y[1] - 0.3;
    let short = (rect(0, door_x(), true, [0.0, DOOR_Y[0], 0.0], [0.0, top, DOOR_TOP]), M_PORTAL);
    let mut quads = two_rooms([M_WALL; 2]);
    quads.push(short);
    for metres in [METRES_PER_UNIT, 2.0 * METRES_PER_UNIT] {
        let mut scene = quad_scene(&ROOM_MATERIALS, &quads);
        scene.metres = Some(metres);
        let b = build(&scene, &Options::default(), &any_shader).expect("builds");
        assert_eq!(b.report.idle_portals, 1);
        let notes = &b.report.idle_leaks;
        assert_eq!(notes.len(), 1, "{notes:?}");
        let n = &notes[0];
        assert!(!n.solid && (1..=3).contains(&n.links), "{n:?}");
        // Area over perimeter of the 0.3 by 2 gap: about half its width.
        assert!(n.narrowest > 0.09 && n.narrowest < 0.18, "{n:?}");
        let (lo, hi) = ([room_x(0)[1], top, 0.0], [room_x(1)[0], DOOR_Y[1], DOOR_TOP]);
        assert!((0..3).all(|a| n.at[a] >= lo[a] - 1e-3 && n.at[a] <= hi[a] + 1e-3), "{n:?}");
        let row = b.report.problems.iter().find(|p| p.contains("joins no two rooms")).expect("a problem row");
        assert!(row.contains("the space meets round it through a gap about 0."), "{row}");
    }
}

#[test]
fn a_portal_inside_a_wall_is_said_to_lie_in_solid() {
    let mut quads = two_rooms([M_WALL; 2]);
    quads.push(door_portal(M_PORTAL));
    quads.push((rect(0, door_x(), true, [0.0, 0.3, 0.5], [0.0, 1.2, 1.5]), M_PORTAL));
    let b = build_rooms(&quads);
    assert_eq!(b.report.idle_portals, 1);
    let notes = &b.report.idle_leaks;
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(notes[0].solid && notes[0].links == 0, "{notes:?}");
    let row = b.report.problems.iter().find(|p| p.contains("joins no two rooms")).expect("a problem row");
    assert!(row.contains("it lies in solid"), "{row}");
}

#[test]
fn a_one_way_portal_sets_one_bit_by_its_winding() {
    // The room a camera may not see through the portal from: the one
    // behind the polygon.
    let closed_to = |flip: bool| {
        let mut quads = two_rooms([M_WALL; 2]);
        let mut p = door_portal(M_ONE_WAY);
        if flip {
            p.0.reverse();
        }
        quads.push(p);
        let b = build_rooms(&quads);
        let z = b.brushed.zones.as_ref().expect("zones");
        assert_eq!(z.portals.len(), 1);
        let zp = &z.portals[0];
        let [x, y, w, _] = b.brushed.collision.planes[zp.plane as usize].0;
        let agree = dot(fan_normal(&p.0), [x, y, w]) > 0.0;
        let want = if agree { 0x2 } else { 0x10 };
        assert_eq!(zp.flags, want);
        let behind = if zp.flags == 0x2 { zp.clusters[0] } else { zp.clusters[1] };
        let rooms = [room_at(&b, room_centre(0)), room_at(&b, room_centre(1))];
        // Facing +x, the polygon has room 0 behind it.
        rooms.iter().position(|r| *r == behind).expect("a room")
    };
    assert_eq!(closed_to(false), 0);
    assert_eq!(closed_to(true), 1);
}

#[test]
fn a_sky_ceiling_marks_its_room() {
    let mut quads = two_rooms([M_WALL, M_SKY]);
    quads.push(door_portal(M_PORTAL));
    let b = build_rooms(&quads);
    let z = b.brushed.zones.as_ref().expect("zones");
    let (a, c) = (room_at(&b, room_centre(0)), room_at(&b, room_centre(1)));
    assert_eq!(z.sky.len(), z.clusters);
    assert!(!z.sky[usize::from(a)]);
    assert!(z.sky[usize::from(c)]);
}

/// A drawn grid of 128 by 100 unit quads over one colliding floor, one
/// mesh named `name`: 76,800 indices, past the cap, with no portal.
fn grid_scene(name: &str) -> Scene {
    let (nx, ny) = (128u32, 100u32);
    let at = |i: u32, j: u32| [i as f32, j as f32, 0.0];
    let mut positions = Vec::new();
    for j in 0..=ny {
        for i in 0..=nx {
            positions.push(at(i, j));
        }
    }
    let v = |i: u32, j: u32| j * (nx + 1) + i;
    let mut triangles = Vec::new();
    for j in 0..ny {
        for i in 0..nx {
            let q = [v(i, j), v(i + 1, j), v(i + 1, j + 1), v(i, j + 1)];
            for t in [[q[0], q[1], q[2]], [q[0], q[2], q[3]]] {
                triangles.push(Triangle { vertices: t, material: Some(0) });
            }
        }
    }
    let base = positions.len() as u32;
    positions.extend([at(0, 0), at(nx, 0), at(nx, ny), at(0, ny)]);
    for t in [[base, base + 1, base + 2], [base, base + 2, base + 3]] {
        triangles.push(Triangle { vertices: t, material: Some(1) });
    }
    let mesh = SceneMesh { name: name.into(), object: None, positions, normals: Vec::new(), uvs: Vec::new(), triangles };
    let mut scene = scene_of(&["tiles!", "ground@"], vec![mesh]);
    scene.up = Up::Z;
    scene.metres = Some(METRES_PER_UNIT);
    scene
}

#[test]
fn a_mesh_past_the_caps_is_cut_into_rooms() {
    let b = build(&grid_scene("grid"), &Options::default(), &any_shader).expect("builds");
    let r = &b.report;
    let z = b.brushed.zones.as_ref().expect("zones");
    assert!(z.clusters >= 2, "{}", z.clusters);
    assert!(r.auto_portals >= 1);
    assert_eq!(r.portal_faces, 0);
    assert!(r.notes.iter().any(|n| n.contains("portal planes added")), "{:?}", r.notes);
    for c in 0..z.clusters {
        let faces = b.brushed.mesh.faces.iter().zip(&z.face).filter(|(_, f)| usize::from(**f) == c);
        let (corners, indices) = load_of(faces.map(|(f, _)| f));
        assert!(corners <= ROOM_CAP && indices <= ROOM_CAP, "room {c}: {corners} corners, {indices} indices");
    }
    // Every automatic plane is across one axis.
    let normal = |p: &RoomPortal| {
        let [x, y, w, _] = b.brushed.collision.planes[p.plane as usize].0;
        [x, y, w]
    };
    let first = normal(&z.portals[0]);
    for p in &z.portals {
        assert_eq!(p.flags, 0);
        assert!(dot(normal(p), first).abs() > 0.999, "{:?} and {first:?}", normal(p));
    }
    faces_in_their_rooms(&b);
}

/// `b`'s collision and rooms as a `Zoned`, to measure faces with `areas`.
fn zoned_of(b: &Built) -> Zoned {
    let z = b.brushed.zones.as_ref().expect("zones");
    Zoned {
        compiled: collision_build::Compiled {
            bsp: b.brushed.collision.clone(),
            surface_source: Vec::new(),
            report: collision_build::Report::default(),
        },
        leaf_cluster: z.leaves.clone(),
        clusters: z.clusters,
        portals: Vec::new(),
        idle: Vec::new(),
        facing: Vec::new(),
        behind: Vec::new(),
        open_links: Vec::new(),
        portal_links: Vec::new(),
        portal_points: Vec::new(),
    }
}

#[test]
fn ground_under_a_hut_is_cut_by_the_tree() {
    // A 40 by 40 ground, open above, with a closed 4 by 4 hut on it of
    // two-sided walls, its door (y in [19.5, 20.5], z in [0, 2]) in the
    // wall at x = 18 closed by a portal. The hut's floor is 1% of the ground.
    const GROUND: u32 = 0;
    const HUT: u32 = 1;
    const PORTAL: u32 = 2;
    let (lo, hi, top) = (18.0, 22.0, 3.0);
    let door = [19.5, 20.5, 2.0];
    let quads: Vec<Quad> = vec![
        (rect(2, 0.0, true, [0.0; 3], [40.0, 40.0, 0.0]), GROUND),
        (rect(1, lo, true, [lo, 0.0, 0.0], [hi, 0.0, top]), HUT),
        (rect(1, hi, true, [lo, 0.0, 0.0], [hi, 0.0, top]), HUT),
        (rect(0, hi, true, [0.0, lo, 0.0], [0.0, hi, top]), HUT),
        (rect(0, lo, true, [0.0, lo, 0.0], [0.0, door[0], top]), HUT),
        (rect(0, lo, true, [0.0, door[1], 0.0], [0.0, hi, top]), HUT),
        (rect(0, lo, true, [0.0, door[0], door[2]], [0.0, door[1], top]), HUT),
        (rect(2, top, true, [lo, lo, 0.0], [hi, hi, 0.0]), HUT),
        (rect(0, lo, true, [0.0, door[0], 0.0], [0.0, door[1], door[2]]), PORTAL),
    ];
    let b = build(&quad_scene(&["ground", "hut%", "+portal"], &quads), &Options::default(), &any_shader).expect("builds");
    let z = b.brushed.zones.as_ref().expect("zones");
    assert_eq!((z.clusters, z.portals.len()), (2, 1));
    let (outside, inside) = (room_at(&b, [5.0, 5.0, 1.0]), room_at(&b, [20.0, 20.0, 1.0]));
    assert_ne!(outside, inside);
    assert!(b.report.faces_cut >= 1);
    // The ground's pieces: 16 square units in the hut, the rest outside.
    let ground = b.brushed.materials.iter().position(|m| *m == Material::Base(key("ground"))).unwrap() as u16;
    let mut area = [0.0f32; 2];
    for (i, f) in b.brushed.mesh.faces.iter().enumerate() {
        if b.brushed.material[i] != ground {
            continue;
        }
        let a = fan_area(&f.points);
        let c = z.face[i];
        assert!(c == outside || c == inside);
        area[usize::from(c == inside)] += a;
    }
    assert!((area[1] - 16.0).abs() < 1e-2, "{area:?}");
    assert!((area[0] - 1584.0).abs() < 1e-1, "{area:?}");
    // No drawn face has more than the stray allowance outside its room.
    let zoned = zoned_of(&b);
    for (f, &c) in b.brushed.mesh.faces.iter().zip(&z.face) {
        let shares = zoned.areas(&f.points, f.normal);
        let total: f64 = shares.iter().map(|s| s.1).sum();
        let rest: f64 = shares.iter().filter(|s| s.0 != c).map(|s| s.1).sum();
        assert!(shares.is_empty() || (rest < STRAY * total && rest < STRAY_AREA), "face at {:?}: {shares:?} in {c}", centroid(&f.points));
    }
}

#[test]
fn a_mast_over_a_flat_level_leaves_its_planes_upright() {
    let mut quads: Vec<Quad> = Vec::new();
    for j in 0..100 {
        for i in 0..128 {
            let (x, y) = (i as f32, j as f32);
            quads.push((rect(2, 0.0, true, [x, y, 0.0], [x + 1.0, y + 1.0, 0.0]), 0));
        }
    }
    quads.push((rect(2, 0.0, true, [0.0; 3], [128.0, 100.0, 0.0]), 1));
    for k in 1..=20 {
        let z = k as f32 * 20.0;
        quads.push((rect(2, z, true, [60.0, 60.0, z], [61.0, 61.0, z]), 0));
    }
    let b = build(&quad_scene(&["tiles!", "ground@"], &quads), &Options::default(), &any_shader).expect("builds");
    assert!(b.report.auto_portals >= 1);
    let z = b.brushed.zones.as_ref().expect("zones");
    for p in &z.portals {
        let [x, _, _, _] = b.brushed.collision.planes[p.plane as usize].0;
        assert!(x.abs() > 0.999, "a plane across {:?}", b.brushed.collision.planes[p.plane as usize].0);
    }
}

#[test]
fn auto_planes_fall_between_face_centroids() {
    // Planes at a quantile of the centroids would run through a column of
    // the grid; midway between two they run along the quads' edges, so no
    // face is cut.
    let (nx, ny) = (128u32, 100u32);
    let mut quads: Vec<Quad> = Vec::new();
    for j in 0..ny {
        for i in 0..nx {
            let (x, y) = (i as f32, j as f32);
            quads.push((rect(2, 0.0, true, [x, y, 0.0], [x + 1.0, y + 1.0, 0.0]), 0));
        }
    }
    quads.push((rect(2, 0.0, true, [0.0; 3], [nx as f32, ny as f32, 0.0]), 1));
    let b = build(&quad_scene(&["tiles!", "ground@"], &quads), &Options::default(), &any_shader).expect("builds");
    assert!(b.report.auto_portals >= 1);
    assert_eq!(b.report.faces_cut, 0);
    // The written portal spans the level's bounds grown by 1.0.
    let z = b.brushed.zones.as_ref().expect("zones");
    let p = &z.portals[0];
    let ys: Vec<f32> = p.points.iter().map(|q| q[1]).collect();
    let zs: Vec<f32> = p.points.iter().map(|q| q[2]).collect();
    assert_eq!(ys.iter().copied().fold(f32::INFINITY, f32::min), -1.0);
    assert_eq!(ys.iter().copied().fold(f32::NEG_INFINITY, f32::max), ny as f32 + 1.0);
    assert_eq!(zs.iter().copied().fold(f32::INFINITY, f32::min), -1.0);
    assert_eq!(zs.iter().copied().fold(f32::NEG_INFINITY, f32::max), 1.0);
    assert!(p.points.iter().all(|q| q[0].fract() == 0.0), "{:?}", p.points);
}

#[test]
fn a_collision_past_a_limit_says_what_to_do() {
    let big = collision_build::Error::TooBig { what: "surface", value: 42_478, max: 32_767 };
    let Error::Build(text) = compile_error(&big) else { panic!() };
    assert!(text.starts_with("collision does not compile: surface count 42478 is over the limit of 32767; "), "{text}");
    assert!(text.contains("`!` (drawn only)") && text.contains("`@` (collision only)"), "{text}");
    let Error::Build(text) = compile_error(&collision_build::Error::Empty) else { panic!() };
    assert_eq!(text, "collision does not compile: no polygon is left to compile");
}

// A collision mesh.

/// `m` renamed `name`.
fn named(mut m: SceneMesh, name: &str) -> SceneMesh {
    m.name = name.into();
    m
}

/// `m` without the ceiling's two triangles.
fn without_ceiling(mut m: SceneMesh) -> SceneMesh {
    m.triangles.remove(CEILING * 2);
    m.triangles.remove(CEILING * 2);
    m
}

fn build_scene(materials: &[&str], meshes: Vec<SceneMesh>) -> Built {
    build(&scene_of(materials, meshes), &Options::default(), &any_shader).unwrap()
}

#[test]
fn a_collision_mesh_is_named_collision() {
    for yes in ["collision", "Collision", "COLLISION.001", " collision "] {
        assert!(is_collision_mesh(yes), "{yes}");
    }
    for no in ["collisions", "collision_2", "my collision", "collision.01", "room", ""] {
        assert!(!is_collision_mesh(no), "{no}");
    }
}

#[test]
fn drawn_faces_of_other_meshes_do_not_collide() {
    let collision = named(without_ceiling(room(walls())), "collision");
    let b = build_scene(&["wall"], vec![room(walls()), collision]);
    let r = &b.report;
    assert_eq!(r.collision_meshes, 1);
    // The room's six faces are drawn; only the collision mesh's five collide.
    assert_eq!(r.faces, 6);
    assert_eq!(r.collision_polygons, 5);
    assert!(r.notes.iter().any(|n| n.starts_with("collision comes from the `collision` mesh")), "{:?}", r.notes);
    // The collision mesh has no coordinates and is not drawn: no note for it.
    assert!(r.notes.iter().all(|n| !n.contains("(collision)")), "{:?}", r.notes);
}

#[test]
fn collision_faces_are_not_drawn() {
    let b = build_scene(&["wall"], vec![without_ceiling(room(walls())), named(room(walls()), "collision")]);
    assert_eq!(b.report.faces, 5);
    assert_eq!(b.report.drawn_triangles, 10);
    assert_eq!(b.report.collision_polygons, 6);
}

#[test]
fn collision_faces_collide_as_named() {
    let drawn = room(walls());
    let b = build_scene(&["wall", "lid@"], vec![drawn.clone(), named(room(with_ceiling(1)), "collision")]);
    assert_eq!(b.report.invisible, 1);
    assert_eq!(surfaces_with(&b, 0x02), 1);
    assert_eq!(b.report.faces, 6);
    let b = build_scene(&["wall", "lid"], vec![drawn.clone(), named(room(with_ceiling(1)), "collision")]);
    assert_eq!(b.report.invisible, 0);
    assert_eq!(surfaces_with(&b, 0x02), 0);
    // A `!` face of the collision mesh is dropped.
    let b = build_scene(&["wall", "lid!"], vec![drawn, named(room(with_ceiling(1)), "collision")]);
    assert_eq!(b.report.collision_polygons, 5);
    assert_eq!(b.report.dropped.get("collision face marked `!`"), Some(&2), "{:?}", b.report.dropped);
}

#[test]
fn a_duplicate_suffix_still_names_the_collision_mesh() {
    let b = build_scene(&["wall"], vec![room(walls()), named(without_ceiling(room(walls())), "Collision.001")]);
    assert_eq!(b.report.collision_meshes, 1);
    assert_eq!((b.report.faces, b.report.collision_polygons), (6, 5));
}

#[test]
fn without_a_collision_mesh_nothing_changes() {
    let one = built(&["wall", "lid@"], with_ceiling(1));
    let two = build_scene(&["wall", "lid@"], vec![named(room(with_ceiling(1)), "collisions")]);
    assert_eq!(two.report.collision_meshes, 0);
    assert_eq!(one.brushed, two.brushed);
    assert_eq!((two.report.faces, two.report.collision_polygons), (5, 6));
}

#[test]
fn a_mesh_with_no_drawn_face_has_no_coordinates_note() {
    let mut portals = named(room(with_ceiling(1)), "portals");
    portals.triangles = portals.triangles[CEILING * 2..CEILING * 2 + 2].to_vec();
    let b = build_scene(&["wall", "+portal"], vec![without_ceiling(room(walls())), portals]);
    assert_eq!(b.report.portal_faces, 1);
    let n = &b.report.notes;
    assert!(n.iter().any(|n| n.starts_with("mesh 0 (room): no texture coordinates")), "{n:?}");
    assert!(n.iter().all(|n| !n.contains("(portals)")), "{n:?}");
}

#[test]
fn an_unresolved_material_says_whether_it_is_drawn_or_only_collides() {
    let scene = scene_of(&["wall", "mystery", "hidden@"], vec![room([Some(0), Some(0), Some(1), Some(2), Some(0), Some(0)])]);
    let shader = |n: &str| (n == "wall").then(|| key(n));
    let b = build(&scene, &Options::default(), &shader).unwrap();
    assert_eq!(
        b.report.problems,
        vec![
            "material mystery: no shader of that name in the base and no picture; drawn with the dev ruler".to_string(),
            "material hidden@: no shader of that name in the base; its collision is the default material".to_string(),
        ]
    );
}

// Sealed pockets.

/// The six faces of the box `lo..hi` of material `m`, facing in.
fn closed_box(lo: [f32; 3], hi: [f32; 3], m: u32) -> Vec<Quad> {
    (0..3)
        .flat_map(|a| [(rect(a, lo[a], true, lo, hi), m), (rect(a, hi[a], false, lo, hi), m)])
        .collect()
}

#[test]
fn a_box_through_the_floor_leaves_two_rooms() {
    // A two-sided box through the floor of room 0: its inside, above and
    // under the floor, is sealed from both rooms and holds drawn faces.
    const M_CRATE: u32 = 6;
    let materials = [ROOM_MATERIALS.as_slice(), ["crate%"].as_slice()].concat();
    let mut quads = two_rooms([M_WALL; 2]);
    quads.push(door_portal(M_PORTAL));
    quads.extend(closed_box([1.0, 1.0, -0.5], [2.0, 2.0, 1.0], M_CRATE));
    // A portal across the box under the floor: it parts the pocket in two
    // and names only its halves, which are no rooms.
    quads.push((rect(0, 1.5, true, [0.0, 1.0, -0.5], [0.0, 2.0, 0.0]), M_PORTAL));
    let b = build(&quad_scene(&materials, &quads), &Options::default(), &any_shader).expect("builds");
    let r = &b.report;
    let z = b.brushed.zones.as_ref().expect("zones");
    assert_eq!((z.clusters, z.portals.len()), (2, 1), "{:?}", r.problems);
    assert_eq!((r.clusters, r.portals), (2, 1));
    assert!(r.clusters_folded >= 1, "the box's inside above the floor folds");
    // Under the floor, inside the box, is open (a pocket the portal parts)
    // or solid (the floor's node decides it, the portal is dropped), as the
    // tree falls; either way it is no room.
    assert!(r.pockets >= 1 || r.idle_portals == 1, "{} pockets, {} idle: {:?}", r.pockets, r.idle_portals, r.problems);
    let note = format!("{} sealed pockets with drawn faces joined the nearest room", r.clusters_folded);
    assert!(r.notes.contains(&note), "{:?}", r.notes);
    assert!(z.face.iter().all(|&c| c < 2), "{:?}", z.face);
    assert!(z.leaves.iter().all(|&c| c < 2));
    assert_ne!(room_at(&b, room_centre(0)), room_at(&b, room_centre(1)));
    assert_eq!(untimed(b), untimed(build(&quad_scene(&materials, &quads), &Options::default(), &any_shader).expect("builds")));
}

#[test]
fn a_sealed_room_with_no_portal_folds_into_the_other() {
    // Two closed rooms side by side, and a portal floating in the first
    // that joins nothing: one room holds every face.
    let mut quads = Vec::new();
    for i in 0..2 {
        let [x0, x1] = room_x(i);
        quads.extend(closed_box([x0, 0.0, 0.0], [x1, ROOM, 3.0], M_WALL));
    }
    quads.push((rect(0, 2.0, true, [0.0, 1.0, 0.5], [0.0, 3.0, 2.5]), M_PORTAL));
    let b = build_rooms(&quads);
    let r = &b.report;
    let z = b.brushed.zones.as_ref().expect("zones");
    assert_eq!((z.clusters, z.portals.len()), (1, 0));
    assert_eq!(r.clusters_folded, 1);
    assert!(r.notes.contains(&"1 sealed pockets with drawn faces joined the nearest room".to_string()), "{:?}", r.notes);
    assert!(z.face.iter().all(|&c| c == 0));
    assert!(z.leaves.iter().all(|&c| c == 0));
}

#[test]
fn a_folded_cluster_takes_the_room_of_the_nearest_face() {
    let face = |x: f32| Face {
        normal: [0.0, 0.0, 1.0],
        points: vec![[x, 0.0, 0.0], [x + 1.0, 0.0, 0.0], [x + 1.0, 1.0, 0.0]],
        uvs: vec![[0.0; 2]; 3],
        surface: Surface::Ruler,
        bay: 0,
    };
    let faces = [face(0.0), face(10.0), face(9.0), face(1.0), face(20.0)];
    // Clusters 0 and 1 kept; 2 and 3 not, 4 has no face.
    let clusters = [0u16, 1, 2, 3, 2];
    let kept = [true, true, false, false, false];
    let (host, folded) = fold(&kept, &faces, &clusters);
    // Cluster 2's first face (x 9) is nearest the face at x 10 (cluster 1);
    // cluster 3's (x 1) the face at x 0 (cluster 0).
    assert_eq!(host, [0, 1, 1, 0, 0]);
    assert_eq!(folded, 2);
}

/// The six faces of the box `lo..hi` of material `m`, facing out.
fn solid_box(lo: [f32; 3], hi: [f32; 3], m: u32) -> Vec<Quad> {
    (0..3)
        .flat_map(|a| [(rect(a, lo[a], false, lo, hi), m), (rect(a, hi[a], true, lo, hi), m)])
        .collect()
}

#[test]
fn a_crate_through_the_floor_cuts_no_face() {
    // A one-sided crate through the floor of room 0: its inside is solid
    // or a pocket, so nothing is cut to split off a piece in it.
    const M_CRATE: u32 = 6;
    let materials = [ROOM_MATERIALS.as_slice(), ["crate"].as_slice()].concat();
    let mut plain = two_rooms([M_WALL; 2]);
    plain.push(door_portal(M_PORTAL));
    let base = build(&quad_scene(&materials, &plain), &Options::default(), &any_shader).expect("builds");
    let mut quads = plain.clone();
    quads.extend(solid_box([1.0, 1.0, -0.5], [2.0, 2.0, 1.0], M_CRATE));
    let b = build(&quad_scene(&materials, &quads), &Options::default(), &any_shader).expect("builds");
    let r = &b.report;
    let z = b.brushed.zones.as_ref().expect("zones");
    assert_eq!((r.clusters, r.portals), (2, 1), "{:?}", r.problems);
    // Only the carpet, at the doorway, is cut, as without the crate.
    assert_eq!(r.faces_cut, base.report.faces_cut);
    let carpet = b.brushed.materials.iter().position(|m| *m == Material::Base(key("carpet"))).unwrap() as u16;
    let pieces: Vec<usize> = (0..b.brushed.material.len()).filter(|&i| b.brushed.material[i] == carpet).collect();
    assert_eq!(pieces.len(), 2);
    assert_ne!(z.face[pieces[0]], z.face[pieces[1]]);
    assert_eq!(untimed(b), untimed(build(&quad_scene(&materials, &quads), &Options::default(), &any_shader).expect("builds")));
}

#[test]
fn a_portal_naming_a_pocket_makes_no_room() {
    // Clusters 0 and 1 are rooms; 2 sees only the backs of one-sided
    // surfaces. Portals join 0 to 1 and 1 to 2.
    let portal = |source: usize, clusters: [u16; 2]| collision_build::ZonePortal {
        source,
        plane: 0,
        clusters,
        points: vec![[0.0; 3]; 3],
    };
    let z = Zoned {
        compiled: collision_build::Compiled {
            bsp: tags::collision::Bsp::default(),
            surface_source: Vec::new(),
            report: collision_build::Report::default(),
        },
        leaf_cluster: vec![0, 1, 2],
        clusters: 3,
        portals: vec![portal(0, [0, 1]), portal(1, [1, 2])],
        idle: Vec::new(),
        facing: vec![10.0, 10.0, 1.0],
        behind: vec![0.0, 0.5, 4.0],
        open_links: Vec::new(),
        portal_links: Vec::new(),
        portal_points: Vec::new(),
    };
    let open = Open::new(&z);
    assert_eq!(open.pocket, [false, false, true]);
    let face = |x: f32| Face {
        normal: [0.0, 0.0, 1.0],
        points: vec![[x, 0.0, 0.0], [x + 1.0, 0.0, 0.0], [x + 1.0, 1.0, 0.0]],
        uvs: vec![[0.0; 2]; 3],
        surface: Surface::Ruler,
        bay: 0,
    };
    let faces = [face(0.0), face(10.0)];
    let found = rooms(&open, &faces, &[0, 1]);
    assert_eq!(found.count, 2);
    assert_eq!(found.map[..2], [0, 1]);
    assert_eq!(found.portals.len(), 1);
    assert_eq!(found.portals[0].source, 0);
}

// Joining rooms and the nearest face.

/// Rooms `0..n` with no faces or leaves, joined by `portals` (source,
/// rooms).
fn bare_rooms(n: usize, portals: &[(usize, [u16; 2])]) -> Rooms {
    Rooms {
        count: n,
        face: Vec::new(),
        leaves: (0..n as u16).collect(),
        portals: portals
            .iter()
            .map(|&(source, clusters)| collision_build::ZonePortal {
                source,
                plane: 0,
                clusters,
                points: vec![[0.0; 3]; 3],
            })
            .collect(),
        map: (0..n as u16).collect(),
        folded: 0,
    }
}

#[test]
fn an_automatic_plane_between_two_light_rooms_is_joined_away() {
    // One input portal (source 0) between rooms 1 and 2; an automatic
    // plane (source 1) between rooms 0 and 1.
    let mut found = bare_rooms(3, &[(0, [1, 2]), (1, [0, 1])]);
    let joins = join_rooms(&mut found, &[(100, 150); 3], 1);
    assert_eq!(joins, Joins { auto: 1, over: 0 });
    assert_eq!(found.count, 2);
    assert_eq!(found.map, [0, 0, 1]);
    assert_eq!(found.leaves, [0, 0, 1]);
    assert_eq!(found.portals.len(), 1);
    assert_eq!((found.portals[0].source, found.portals[0].clusters), (0, [0, 1]));
}

#[test]
fn an_automatic_plane_between_two_heavy_rooms_stays() {
    let heavy = (20_000, 30_000);
    let mut found = bare_rooms(2, &[(1, [0, 1])]);
    let joins = join_rooms(&mut found, &[heavy; 2], 1);
    assert_eq!(joins, Joins::default());
    assert_eq!(found.count, 2);
    assert_eq!(found.portals.len(), 1);
}

#[test]
fn past_512_rooms_the_lightest_join_first_and_never_pass_the_cap() {
    // A chain of 600 rooms, each joined to the next by an input portal.
    // Room 7 is the lightest; room 300 is too heavy to join anything.
    const N: usize = 600;
    let portals: Vec<(usize, [u16; 2])> = (0..N - 1).map(|i| (i, [i as u16, i as u16 + 1])).collect();
    let mut load: Vec<(usize, usize)> = (0..N).map(|i| (100 + (i * 37) % 500, 150 + (i * 53) % 700)).collect();
    load[7] = (1, 1);
    load[300] = (ROOM_CAP - 10, ROOM_CAP - 10);
    let mut found = bare_rooms(N, &portals);
    let joins = join_rooms(&mut found, &load, N);
    assert_eq!(joins, Joins { auto: 0, over: N - MAX_ROOMS });
    assert_eq!(found.count, MAX_ROOMS);
    // Room 7 joined a neighbour; room 300 is alone.
    assert!(found.map[7] == found.map[6] || found.map[7] == found.map[8]);
    assert_ne!(found.map[300], found.map[299]);
    assert_ne!(found.map[300], found.map[301]);
    let mut sum = vec![(0usize, 0usize); found.count];
    for (r, &m) in found.map.iter().enumerate() {
        let s = &mut sum[usize::from(m)];
        *s = (s.0 + load[r].0, s.1 + load[r].1);
    }
    assert!(sum.iter().all(|s| s.0.max(s.1) <= ROOM_CAP), "a room past the cap");
    // Each kept portal joins two rooms, once per (source, rooms).
    assert!(found.portals.iter().all(|p| p.clusters[0] != p.clusters[1]));
    assert_eq!(found.portals.len(), MAX_ROOMS - 1);
}

#[test]
fn past_512_rooms_a_light_one_between_heavy_ones_joins_one_apart_from_it() {
    // Light and full rooms in turn: no neighbour of a light one fits.
    const N: usize = 600;
    let portals: Vec<(usize, [u16; 2])> = (0..N - 1).map(|i| (i, [i as u16, i as u16 + 1])).collect();
    let mut load: Vec<(usize, usize)> = (0..N).map(|i| if i % 2 == 0 { (3, 3) } else { (ROOM_CAP, ROOM_CAP) }).collect();
    // One with nothing drawn, beside a full one.
    load[10] = (0, 0);
    let mut found = bare_rooms(N, &portals);
    let joins = join_rooms(&mut found, &load, N);
    assert_eq!(joins, Joins { auto: 0, over: N - MAX_ROOMS });
    assert_eq!(found.count, MAX_ROOMS);
    assert_eq!(found.map[10], found.map[9]);
    // The next lightest took the one across a full room.
    assert_eq!(found.map[0], found.map[2]);
    assert_ne!(found.map[0], found.map[1]);
}

#[test]
fn rooms_past_512_with_no_neighbour_that_fits_stay() {
    let mut found = bare_rooms(MAX_ROOMS + 2, &[(0, [0, 1])]);
    let heavy = vec![(ROOM_CAP, ROOM_CAP); MAX_ROOMS + 2];
    let joins = join_rooms(&mut found, &heavy, 1);
    assert_eq!(joins, Joins::default());
    assert_eq!(found.count, MAX_ROOMS + 2);
}

#[test]
fn the_grid_finds_the_nearest_as_brute_force_does() {
    // A fixed linear congruential sequence in [0, 1).
    let mut seed: u64 = 0x2545_f491_4f6c_dd1d;
    let mut next = move || {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (seed >> 40) as f32 / (1u64 << 24) as f32
    };
    // A flat spread like a level's, with some repeated points.
    let mut points: Vec<[f32; 3]> = (0..400).map(|_| [next() * 200.0 - 50.0, next() * 120.0, next() * 6.0]).collect();
    for i in 0..20 {
        points.push(points[i * 7]);
    }
    let near = Near::new(points.iter().enumerate().map(|(i, &p)| (p, i as u16)));
    let brute = |q: [f32; 3]| {
        let mut best: Option<(f32, u16)> = None;
        for (i, &p) in points.iter().enumerate() {
            let d = sub(p, q);
            let d = dot(d, d);
            if best.is_none_or(|b| d < b.0) {
                best = Some((d, i as u16));
            }
        }
        best.map(|b| b.1)
    };
    for k in 0..300 {
        // Queries inside the spread and well outside it.
        let s = if k % 5 == 0 { 3.0 } else { 1.0 };
        let q = [(next() * 200.0 - 50.0) * s, (next() * 120.0) * s, (next() * 6.0 - 3.0) * s];
        assert_eq!(near.nearest(q), brute(q), "query {q:?}");
    }
    for &p in &points {
        assert_eq!(near.nearest(p), brute(p));
    }
    assert_eq!(Near::new(std::iter::empty()).nearest([0.0; 3]), None);
}

const STAGES: [&str; 6] = ["gather", "faces", "collision", "compile", "place", "finish"];

/// A report has each stage once, in order, with a time that is not negative.
fn assert_timed(r: &Report) {
    let names: Vec<&str> = r.timings.iter().map(|t| t.stage).collect();
    assert_eq!(names, STAGES);
    assert!(r.timings.iter().all(|t| t.seconds >= 0.0 && t.seconds.is_finite()), "{:?}", r.timings);
    assert!(r.timings.iter().all(|t| t.count >= 1 || t.stage == "place"), "{:?}", r.timings);
}

#[test]
fn a_small_build_times_each_stage_once() {
    let b = built(&["wall", "lid"], with_ceiling(1));
    assert_timed(&b.report);
    // A level of one room compiles once and places no faces.
    let row = |s: &str| b.report.timings.iter().find(|t| t.stage == s).unwrap().clone();
    assert_eq!(row("compile").count, 1);
    assert_eq!(row("place").count, 0);
}

#[test]
fn a_zoned_build_counts_its_compiles() {
    let b = built(&["wall", "+portal"], with_ceiling(1));
    assert_timed(&b.report);
    let compile = b.report.timings.iter().find(|t| t.stage == "compile").unwrap();
    assert!(compile.count >= 1);
}

// Rooms by name.

/// `quads`, two triangles each, as one mesh named `name`.
fn quad_mesh(name: &str, quads: &[Quad]) -> SceneMesh {
    let mut positions = Vec::new();
    let mut triangles = Vec::new();
    for (q, m) in quads {
        let b = positions.len() as u32;
        positions.extend(q);
        for t in [[b, b + 1, b + 2], [b, b + 2, b + 3]] {
            triangles.push(Triangle { vertices: t, material: Some(*m) });
        }
    }
    SceneMesh { name: name.into(), object: None, positions, normals: Vec::new(), uvs: Vec::new(), triangles }
}

/// A scene of `meshes` in world units with Z up.
fn meshes_scene(materials: &[&str], meshes: Vec<SceneMesh>) -> Scene {
    let mut scene = scene_of(materials, meshes);
    scene.up = Up::Z;
    scene.metres = Some(METRES_PER_UNIT);
    scene
}

/// The quads of [`two_rooms`], one list a room: a quad across the
/// portal's plane (the doorway's tunnel, the carpet) is cut there, each
/// half with the room on its side.
fn two_named_rooms() -> [Vec<Quad>; 2] {
    let x = door_x();
    let mut out = [Vec::new(), Vec::new()];
    for (q, m) in two_rooms([M_WALL; 2]) {
        let lo = q.iter().map(|p| p[0]).fold(f32::INFINITY, f32::min);
        let hi = q.iter().map(|p| p[0]).fold(f32::NEG_INFINITY, f32::max);
        if lo < x && hi > x {
            let half = |near: bool| q.map(|mut p| {
                p[0] = if near { p[0].min(x) } else { p[0].max(x) };
                p
            });
            out[0].push((half(true), m));
            out[1].push((half(false), m));
        } else {
            out[usize::from(lo >= x)].push((q, m));
        }
    }
    out
}

/// Faces a list of quads draws: those not of the collision-only ground.
fn drawn_quads(quads: &[Quad]) -> usize {
    quads.iter().filter(|q| q.1 != M_GROUND).count()
}

/// The two rooms as meshes named `names`, and the portal `portal` in a
/// mesh of its own, built.
fn build_named(names: [&str; 2], portal: Quad, extra: Vec<SceneMesh>) -> Built {
    let [a, b] = two_named_rooms();
    let mut meshes = vec![quad_mesh(names[0], &a), quad_mesh(names[1], &b), quad_mesh("portals", &[portal])];
    meshes.extend(extra);
    build(&meshes_scene(&ROOM_MATERIALS, meshes), &Options::default(), &any_shader).expect("builds")
}

/// The portal quad across the doorway up to `top` in y.
fn portal_to(top: f32) -> Quad {
    (rect(0, door_x(), true, [0.0, DOOR_Y[0], 0.0], [0.0, top, DOOR_TOP]), M_PORTAL)
}

/// The rooms of `b`'s faces are room 0 for the first `n0`, then room 1
/// for the next `n1`.
fn faces_by_mesh(b: &Built, n0: usize, n1: usize) {
    let z = b.brushed.zones.as_ref().expect("zones");
    assert!(z.face.len() >= n0 + n1, "{} faces", z.face.len());
    assert!(z.face[..n0].iter().all(|&c| c == 0), "{:?}", &z.face[..n0]);
    assert!(z.face[n0..n0 + n1].iter().all(|&c| c == 1), "{:?}", &z.face[n0..n0 + n1]);
}

#[test]
fn a_mesh_name_gives_its_room_number() {
    assert_eq!(cluster_number("cluster_0"), Some(0));
    assert_eq!(cluster_number("cluster_17"), Some(17));
    assert_eq!(cluster_number("cluster_007"), Some(7));
    for no in ["cluster_", "cluster", "cluster_1.001", "Cluster_1", "cluster_-1", "cluster_1a", " cluster_1", "instance_0", "cluster_+1"] {
        assert_eq!(cluster_number(no), None, "{no}");
    }
}

#[test]
fn rooms_by_name_are_the_named_meshes() {
    let [a, b] = two_named_rooms();
    let built = build_named(["cluster_0", "cluster_1"], door_portal(M_PORTAL), Vec::new());
    let r = &built.report;
    let z = built.brushed.zones.as_ref().expect("zones");
    assert_eq!((z.clusters, z.portals.len()), (2, 1), "{:?}", r.problems);
    assert_eq!((r.clusters, r.portals, r.portal_faces, r.idle_portals), (2, 1, 1, 0));
    assert_eq!((r.rooms_named, r.auto_portals, r.faces_cut, r.clusters_folded, r.pockets, r.rooms_joined), (2, 0, 0, 0, 0, 0));
    assert_eq!((r.faces_by_leaf, r.faces_by_nearest, r.faces_unplaced), (0, 0, 0));
    let mut pair = z.portals[0].clusters;
    pair.sort_unstable();
    assert_eq!(pair, [0, 1]);
    assert_eq!(z.portals[0].points.len(), 4);
    assert_eq!(z.portals[0].flags, 0);
    assert_eq!(z.leaves.len(), built.brushed.collision.leaves.len());
    assert_eq!((room_at(&built, room_centre(0)), room_at(&built, room_centre(1))), (0, 1));
    // Faces stay whole, in mesh order: room 0's, then room 1's.
    let (n0, n1) = (drawn_quads(&a), drawn_quads(&b));
    assert_eq!(r.faces, n0 + n1);
    faces_by_mesh(&built, n0, n1);
    faces_in_their_rooms(&built);
    assert!(r.notes.iter().any(|n| n.starts_with("rooms: 2 from the drawn meshes named `cluster_<n>`")), "{:?}", r.notes);
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    assert_timed(r);
    let again = build_named(["cluster_0", "cluster_1"], door_portal(M_PORTAL), Vec::new());
    assert_eq!(untimed(built), untimed(again), "the same scene builds the same");
}

#[test]
fn a_portal_short_of_its_doorway_still_joins_the_named_rooms() {
    // The portal stops 0.3 short of the doorway's far side: the flood
    // finds one room (`a_portal_short_of_its_doorway_says_where_the_gap_is_in_the_files_units`),
    // the names two.
    let built = build_named(["cluster_0", "cluster_1"], portal_to(DOOR_Y[1] - 0.3), Vec::new());
    let r = &built.report;
    let z = built.brushed.zones.as_ref().expect("zones");
    assert_eq!((z.clusters, r.clusters, r.rooms_named), (2, 2, 2), "{:?}", r.problems);
    assert_eq!(r.idle_portals, 0, "{:?}", r.problems);
    assert!(!z.portals.is_empty());
    assert!(z.portals.iter().all(|p| {
        let mut pair = p.clusters;
        pair.sort_unstable();
        pair == [0, 1]
    }));
    assert_eq!((room_at(&built, room_centre(0)), room_at(&built, room_centre(1))), (0, 1));
    let [a, b] = two_named_rooms();
    faces_by_mesh(&built, drawn_quads(&a), drawn_quads(&b));
    // The same meshes under other names leak into one room.
    let flood = build_named(["room_0", "room_1"], portal_to(DOOR_Y[1] - 0.3), Vec::new());
    assert_eq!((flood.report.clusters, flood.report.idle_portals, flood.report.rooms_named), (1, 1, 0));
}

#[test]
fn a_mesh_of_another_name_takes_the_room_around_it() {
    // A drawn-only box floating in room 1, in a mesh of its own.
    let x = room_centre(1)[0];
    let crate_box = solid_box([x - 0.5, 1.5, 0.5], [x + 0.5, 2.5, 1.5], M_CARPET);
    let built = build_named(["cluster_0", "cluster_1"], door_portal(M_PORTAL), vec![quad_mesh("instance_0", &crate_box)]);
    let r = &built.report;
    let z = built.brushed.zones.as_ref().expect("zones");
    assert_eq!((z.clusters, z.portals.len()), (2, 1), "{:?}", r.problems);
    assert_eq!((r.faces_by_leaf, r.faces_by_nearest), (6, 0));
    let [a, b] = two_named_rooms();
    let (n0, n1) = (drawn_quads(&a), drawn_quads(&b));
    assert_eq!(r.faces, n0 + n1 + 6);
    faces_by_mesh(&built, n0, n1);
    // The box's faces come last, after the room meshes'.
    assert!(z.face[n0 + n1..].iter().all(|&c| c == 1), "{:?}", &z.face[n0 + n1..]);
    assert!(r.notes.iter().any(|n| n.contains("faces of other meshes: 6 by the leaf beside them, 0 by the nearest named face")), "{:?}", r.notes);
}

#[test]
fn room_names_are_numbered_densely_in_ascending_order() {
    // Room 1's mesh comes first in the file, named 7; room 0's named 3.
    let [a, b] = two_named_rooms();
    let meshes = vec![quad_mesh("cluster_7", &b), quad_mesh("cluster_3", &a), quad_mesh("portals", &[door_portal(M_PORTAL)])];
    let built = build(&meshes_scene(&ROOM_MATERIALS, meshes), &Options::default(), &any_shader).expect("builds");
    let r = &built.report;
    let z = built.brushed.zones.as_ref().expect("zones");
    assert_eq!((z.clusters, r.rooms_named, z.portals.len()), (2, 2, 1), "{:?}", r.problems);
    assert_eq!((room_at(&built, room_centre(0)), room_at(&built, room_centre(1))), (0, 1));
    // `cluster_7`'s faces, first, are in room 1; `cluster_3`'s in room 0.
    let (n1, n0) = (drawn_quads(&b), drawn_quads(&a));
    assert!(z.face[..n1].iter().all(|&c| c == 1), "{:?}", z.face);
    assert!(z.face[n1..n1 + n0].iter().all(|&c| c == 0), "{:?}", z.face);
    faces_in_their_rooms(&built);
}

#[test]
fn without_a_cluster_name_the_flood_finds_the_rooms_as_before() {
    // Names close to `cluster_<n>` but not it, and the same quads in one
    // mesh: the same structure.
    let [a, b] = two_named_rooms();
    let portal = door_portal(M_PORTAL);
    let meshes = vec![quad_mesh("cluster_a", &a), quad_mesh("cluster_1.001", &b), quad_mesh("portals", &[portal])];
    let named = build(&meshes_scene(&ROOM_MATERIALS, meshes), &Options::default(), &any_shader).expect("builds");
    let all: Vec<Quad> = a.iter().chain(&b).copied().chain([portal]).collect();
    let one = build(&meshes_scene(&ROOM_MATERIALS, vec![quad_mesh("rooms", &all)]), &Options::default(), &any_shader).expect("builds");
    assert_eq!(named.report.rooms_named, 0);
    assert_eq!(named.brushed, one.brushed);
    assert_eq!((named.report.clusters, named.report.portals), (2, 1));
    assert!(named.report.notes.iter().any(|n| n.starts_with("rooms: round 0")), "{:?}", named.report.notes);
}

#[test]
fn a_named_room_past_the_cap_is_refused_by_its_mesh() {
    let Err(Error::Build(text)) = build(&grid_scene("cluster_0"), &Options::default(), &any_shader) else {
        panic!("built")
    };
    assert!(text.starts_with("the room of mesh `cluster_0` draws 76800 corners or indices, more than the 65535"), "{text}");
}

#[test]
fn more_room_names_than_a_structure_holds_are_refused() {
    let tri = |i: usize| {
        let x = i as f32;
        SceneMesh {
            name: format!("cluster_{i}"),
            object: None,
            positions: vec![[x, 0.0, 0.0], [x + 0.5, 0.0, 0.0], [x, 0.5, 0.0]],
            normals: Vec::new(),
            uvs: Vec::new(),
            triangles: vec![Triangle { vertices: [0, 1, 2], material: Some(0) }],
        }
    };
    let mut meshes: Vec<SceneMesh> = (0..=MAX_ROOMS).map(tri).collect();
    meshes.push(quad_mesh("portals", &[(rect(0, 1.0, true, [0.0, -1.0, -1.0], [0.0, 1.0, 1.0]), 1)]));
    let Err(Error::Build(text)) = build(&meshes_scene(&["wall", "+portal"], meshes), &Options::default(), &any_shader) else {
        panic!("built")
    };
    assert!(text.starts_with("513 rooms are named by `cluster_<n>` meshes, more than the 512"), "{text}");
}

// Portal triangles regrouped into polygons. Corners are on the plane
// `z = 0`, wound counter-clockwise seen from `+z`.

/// The fan of the convex polygon `corners` as portal triangles of material
/// `res`, from its first corner.
fn portal_fan(res: usize, corners: &[[f32; 2]]) -> Vec<PortalTri> {
    let p = |c: [f32; 2]| [c[0], c[1], 0.0];
    (1..corners.len() - 1).map(|k| (res, [p(corners[0]), p(corners[k]), p(corners[k + 1])])).collect()
}

/// The area of a flat polygon.
fn flat_area(points: &[[f32; 3]]) -> f32 {
    let mut sum = [0.0f32; 3];
    for k in 1..points.len().saturating_sub(1) {
        let c = cross(sub(points[k], points[0]), sub(points[k + 1], points[0]));
        sum = [sum[0] + c[0], sum[1] + c[1], sum[2] + c[2]];
    }
    0.5 * dot(sum, sum).sqrt()
}

fn corner_counts(polygons: &[InPortal]) -> Vec<usize> {
    polygons.iter().map(|p| p.points.len()).collect()
}

#[test]
fn a_single_convex_portal_fan_is_one_polygon() {
    let hexagon = [[0.0, 0.0], [2.0, 0.0], [3.0, 1.0], [2.0, 2.0], [0.0, 2.0], [-1.0, 1.0]];
    let polygons = portal_polygons(&portal_fan(1, &hexagon));
    assert_eq!(corner_counts(&polygons), [6]);
    assert_eq!(polygons[0].res, 1);
}

#[test]
fn a_portal_fan_a_little_off_its_plane_is_still_one_polygon() {
    // A quad of side 4 with one corner lifted: 0.005 stays one polygon,
    // 0.05 is two triangles.
    let lifted = |z: f32| {
        let mut tris = portal_fan(1, &[[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0]]);
        tris[1].1[2][2] = z;
        portal_polygons(&tris)
    };
    assert_eq!(corner_counts(&lifted(0.005)), [4]);
    assert_eq!(corner_counts(&lifted(0.05)), [3, 3]);
}

#[test]
fn two_portal_fans_in_an_l_come_back_as_two_quads() {
    // A square and a quad sharing the edge (1, 0) to (1, 1): their union
    // turns back in at (1, 1).
    let mut tris = portal_fan(1, &[[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]);
    tris.extend(portal_fan(1, &[[1.0, 0.0], [2.0, 0.0], [2.0, 2.0], [1.0, 1.0]]));
    let polygons = portal_polygons(&tris);
    assert_eq!(corner_counts(&polygons), [4, 4]);
    assert!((flat_area(&polygons[0].points) - 1.0).abs() < 1e-5);
    assert!((flat_area(&polygons[1].points) - 1.5).abs() < 1e-5);
}

#[test]
fn a_hexagon_fan_and_a_quad_fan_sharing_an_edge_stay_two_polygons() {
    // The quad sits on the hexagon's edge (3, 1) to (2, 2); their union
    // turns back in at (2, 2).
    let mut tris = portal_fan(1, &[[0.0, 0.0], [2.0, 0.0], [3.0, 1.0], [2.0, 2.0], [0.0, 2.0], [-1.0, 1.0]]);
    tris.extend(portal_fan(1, &[[3.0, 1.0], [4.0, 2.0], [3.0, 3.0], [2.0, 2.0]]));
    let polygons = portal_polygons(&tris);
    assert_eq!(corner_counts(&polygons), [6, 4]);
}

#[test]
fn a_non_convex_portal_outline_comes_back_as_convex_pieces() {
    // An L of area 3 as one fan of 4 triangles from its outer corner.
    let l = [[0.0, 0.0], [2.0, 0.0], [2.0, 1.0], [1.0, 1.0], [1.0, 2.0], [0.0, 2.0]];
    let tris = portal_fan(1, &l);
    assert_eq!(tris.len(), 4);
    let polygons = portal_polygons(&tris);
    assert!(polygons.len() > 1 && polygons.len() < tris.len(), "{:?}", corner_counts(&polygons));
    let whole: f32 = tris.iter().map(|(_, t)| area(t)).sum();
    let pieces: f32 = polygons.iter().map(|p| flat_area(&p.points)).sum();
    assert!((whole - 3.0).abs() < 1e-5, "{whole}");
    assert!((pieces - whole).abs() < 1e-5, "{pieces} of {whole}");
    assert!(polygons.iter().all(|p| p.res == 1));
}

// Placed objects.

/// The six faces of a box, seen from outside.
fn sides(lo: [f32; 3], hi: [f32; 3], material: u32) -> Vec<Quad> {
    let side = |axis: usize, up: bool| (rect(axis, if up { hi } else { lo }[axis], up, lo, hi), material);
    (0..3).flat_map(|axis| [side(axis, false), side(axis, true)]).collect()
}

/// What is solid and not drawn, of the placed object `object` or of none.
fn solid(object: Option<u32>, quads: &[Quad]) -> SceneMesh {
    SceneMesh { object, ..quad_mesh("collision", quads) }
}

/// A floor of ten units, drawn and solid, with `solids` over it.
fn yard(solids: Vec<SceneMesh>) -> Scene {
    let floor = [(rect(2, 0.0, true, [0.0; 3], [10.0, 10.0, 0.0]), 0)];
    let mut meshes = vec![quad_mesh("floor", &floor), solid(None, &floor)];
    meshes.extend(solids);
    meshes_scene(&["wall", "+sky"], meshes)
}

/// Every placed object apart, though the structure could hold them.
fn all_apart() -> Options {
    Options { objects_apart: true, ..Options::default() }
}

fn built_yard(solids: Vec<SceneMesh>) -> Built {
    build(&yard(solids), &all_apart(), &any_shader).expect("builds")
}

#[test]
fn objects_the_structure_can_hold_are_its_own() {
    let [[lo, hi], _] = INTO_EACH_OTHER;
    let with = |object| build(&yard(vec![solid(object, &sides(lo, hi, 0))]), &Options::default(), &any_shader).unwrap();
    let (placed, plain) = (with(Some(4)), with(None));
    assert_eq!(placed.brushed, plain.brushed);
    assert_eq!(placed.report.notes, plain.report.notes);
}

/// Two boxes one unit into each other, their tops and two of their sides on
/// one plane.
const INTO_EACH_OTHER: [[[f32; 3]; 2]; 2] = [[[1.0, 1.0, 1.0], [3.0, 3.0, 3.0]], [[2.0, 1.0, 1.0], [4.0, 3.0, 3.0]]];

#[test]
fn placed_objects_that_overlap_do_not_cut_each_other_apart() {
    let of = |object: fn(u32) -> Option<u32>| {
        let boxes = INTO_EACH_OTHER.iter().zip(0..);
        built_yard(boxes.map(|([lo, hi], n)| solid(object(n), &sides(*lo, *hi, 0))).collect())
    };
    let one = of(|_| None);
    assert!(one.report.overlaps_cut + one.report.overlaps_covered > 0);
    assert!(one.brushed.placed.is_empty());

    let apart = of(Some);
    let r = &apart.report;
    assert_eq!((r.overlaps_cut, r.overlaps_covered), (0, 0));
    assert_eq!((r.collision_surfaces, r.collision_polygons), (1, 13), "the floor alone is the structure's");
    assert_eq!((r.placed_objects, r.placed_parts, r.placed_surfaces, r.placed_largest), (2, 2, 12, 6));
    assert_eq!(apart.brushed.mesh, one.brushed.mesh, "what is drawn is the same");
    for (p, [lo, hi]) in apart.brushed.placed.iter().zip(INTO_EACH_OTHER) {
        let corners = p.collision.vertices.iter().map(|v| std::array::from_fn(|a| v.point[a] + p.at[a]));
        assert_eq!(bounds_of(corners), [lo[0], hi[0], lo[1], hi[1], lo[2], hi[2]]);
    }
    let names: Vec<&str> = r.timings.iter().map(|t| t.stage).collect();
    assert_eq!(names, ["gather", "faces", "placed", "collision", "compile", "place", "finish"]);
}

/// `count` boxes of a unit to each axis, a unit between them.
fn many(count: [usize; 3]) -> Vec<Quad> {
    let at = |x: usize, y: usize, z: usize| [x, y, z].map(|v| v as f32 * 2.0 + 1.0);
    let mut out = Vec::new();
    for x in 0..count[0] {
        for y in 0..count[1] {
            for z in 0..count[2] {
                let lo = at(x, y, z);
                out.extend(sides(lo, lo.map(|v| v + 1.0), 0));
            }
        }
    }
    out
}

#[test]
fn an_object_of_more_faces_than_a_body_can_name_is_parted() {
    let most = content_kit::stage::brushed::DEFINITION_SURFACES;
    let quads = many([15, 10, 10]);
    assert!(quads.len() >= most);
    let b = built_yard(vec![solid(Some(7), &quads)]);
    let r = &b.report;
    assert_eq!((r.collision_surfaces, r.placed_objects, r.placed_parts), (1, 1, 2));
    assert_eq!(r.placed_surfaces, quads.len());
    assert!(r.placed_largest < most, "{}", r.placed_largest);
    assert!(r.notes.iter().any(|n| n.starts_with("placed object 7") && n.contains("2 parts")), "{:?}", r.notes);
}

#[test]
fn a_structure_keeps_the_smallest_object_when_it_has_nothing_else_solid() {
    let [[a, b], [c, d]] = INTO_EACH_OTHER;
    let mut large = sides(a, b, 0);
    large.extend(sides([6.0; 3], [7.0; 3], 0));
    let mut scene = yard(vec![solid(Some(0), &large), solid(Some(1), &sides(c, d, 0))]);
    scene.meshes.remove(1);
    let built = build(&scene, &all_apart(), &any_shader).expect("builds");
    let r = &built.report;
    assert_eq!((r.collision_surfaces, r.placed_objects, r.placed_surfaces), (6, 1, 12));
    assert!(r.notes.iter().any(|n| n.starts_with("nothing solid is the structure's own")), "{:?}", r.notes);
}

#[test]
fn a_sky_face_of_an_object_closes_the_level() {
    let [[lo, hi], _] = INTO_EACH_OTHER;
    let mut quads = sides(lo, hi, 0);
    quads.push((rect(2, 9.0, false, [0.0; 3], [10.0, 10.0, 0.0]), 1));
    let r = built_yard(vec![solid(Some(0), &quads)]).report;
    assert_eq!((r.collision_surfaces, r.placed_surfaces), (2, 6));
}
