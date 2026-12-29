use super::*;
use crate::build::build;

fn named(name: &str) -> Material {
    Material {
        name: name.into(),
        colour: [1.0; 4],
        picture: None,
        two_sided: false,
        cut_out: false,
    }
}

/// A box, its faces outward or inward, in the scene's own axes.
fn cuboid(low: [f32; 3], high: [f32; 3], inward: bool, material: u32) -> Mesh {
    let mut faces = Vec::new();
    for axis in 0..3 {
        for side in 0..2 {
            let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
            let mut ring = [[0, 0], [1, 0], [1, 1], [0, 1]].map(|[a, b]| {
                let mut p = [low, high][side];
                p[u] = [low, high][a][u];
                p[v] = [low, high][b][v];
                p
            });
            let mut normal = [0.0; 3];
            normal[axis] = if side == 1 { 1.0 } else { -1.0 };
            if (side == 0) != inward {
                ring.reverse();
            }
            if inward {
                normal = normal.map(|x| -x);
            }
            faces.push((ring.map(|p| (p, normal, [p[u], p[v]])), material));
        }
    }
    mesh_of("box", faces)
}

/// A room ten metres across, y up, solid where it is drawn.
fn room() -> Scene {
    Scene {
        up: Up::Y,
        metres: Some(1.0),
        materials: vec![named("wall")],
        meshes: vec![cuboid([-5.0, 0.0, -5.0], [5.0, 6.0, 5.0], true, 0)],
        notes: Vec::new(),
    }
}

/// A block in the air whose top is a unit up, drawn as one thing and
/// solid as a lower one that can't be seen.
fn block() -> Scene {
    let solid = cuboid([0.5, 0.0, 0.25], [1.5, 1.0, 0.75], false, 1);
    Scene {
        up: Up::Z,
        metres: Some(METRES_PER_UNIT),
        materials: vec![
            named("levels\\a\\stone"),
            named(&solid_name(Some("levels\\a\\stone"), 0x02)),
        ],
        meshes: vec![
            cuboid([0.5, 0.0, 0.25], [1.5, 1.0, 1.0], false, 0),
            Mesh {
                name: COLLISION_MESH.into(),
                ..solid
            },
        ],
        notes: Vec::new(),
    }
}

#[test]
fn what_is_added_stands_where_it_was_put_and_both_stay_solid() {
    let opts = Options::default();
    let scene = join(&room(), &opts, &block()).unwrap();
    assert_eq!((scene.up, scene.metres), (Up::Y, Some(1.0)));
    let names: Vec<&str> = scene.meshes.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names, ["box", "collision", "box", "collision"]);
    // The top of the block, a unit up in the game, is 3.048 m along y.
    let high = scene.meshes[2]
        .positions
        .iter()
        .map(|p| p[1])
        .fold(0.0, f32::max);
    assert!((high - METRES_PER_UNIT).abs() < 1e-4, "{high}");
    let up = scene.meshes[2]
        .normals
        .iter()
        .filter(|n| n[1] > 0.9)
        .count();
    assert_eq!(up, 4);

    let built = build(&scene, &opts, &|_| None).unwrap();
    // Six walls and the block's six sides.
    assert_eq!(built.report.drawn_triangles, 24);
    assert!(built.report.invisible >= 6, "{}", built.report.invisible);
    assert!(
        built.report.collision_surfaces >= 12,
        "{}",
        built.report.collision_surfaces
    );
}

#[test]
fn a_scene_with_a_collision_mesh_keeps_its_own() {
    let mut base = room();
    let solid = Mesh {
        name: COLLISION_MESH.into(),
        ..base.meshes[0].clone()
    };
    base.meshes.push(solid);
    let scene = join(&base, &Options::default(), &block()).unwrap();
    assert_eq!(scene.meshes.len(), 4);
}

#[test]
fn brushes_as_a_scene_build_to_the_same_structure() {
    let opts = Options::default();
    let first = build(&room(), &opts, &|_| None).unwrap();
    let scene = of_brushed(&first.brushed);
    assert_eq!(scene.check(), Ok(()));
    let again = build(&scene, &opts, &|_| None).unwrap();
    assert_eq!(again.brushed.materials, first.brushed.materials);
    assert_eq!(
        again.brushed.mesh.faces.len(),
        first.brushed.mesh.faces.len()
    );
    assert_eq!(
        again.report.collision_surfaces,
        first.report.collision_surfaces
    );
    let near = |a: [f32; 6], b: [f32; 6]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-3);
    assert!(near(again.report.bounds, first.report.bounds));
}

#[test]
fn a_scene_joined_twice_is_two_sets_of_objects() {
    let ring = [[0.0, 0.0, 2.0], [1.0, 0.0, 2.0], [1.0, 1.0, 2.0]];
    let mut added = block();
    let rings = || [(ring.as_slice(), 0)];
    added.meshes.extend([object_of(0, rings()), object_of(4, rings())]);
    let opts = Options::default();
    let once = join(&room(), &opts, &added).unwrap();
    let twice = join(&once, &opts, &added).unwrap();
    let objects: Vec<u32> = twice.meshes.iter().filter_map(|m| m.object).collect();
    assert_eq!(objects, [0, 4, 5, 9]);
    assert_eq!(twice.meshes.iter().filter(|m| m.object.is_none()).count(), 2 + 2 * 2);
}

#[test]
fn placed_objects_go_back_into_a_scene() {
    let opts = Options { objects_apart: true, ..Options::default() };
    let solid = cuboid([0.5, 0.5, 3.0], [1.5, 1.0, 4.0], false, 1);
    let mut scene = block();
    scene.meshes.push(Mesh { name: COLLISION_MESH.into(), object: Some(6), ..solid });
    let first = build(&scene, &opts, &|_| None).unwrap();
    assert_eq!(first.brushed.placed.len(), 1);
    let again = build(&of_brushed(&first.brushed), &opts, &|_| None).unwrap();
    assert_eq!(again.report.placed_surfaces, first.report.placed_surfaces);
    assert_eq!(again.brushed.placed[0].at, first.brushed.placed[0].at);
}
