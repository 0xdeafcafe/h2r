use super::*;
use crate::scene::{Mesh as SceneMesh, Triangle};

/// `n` by `n` squares of a unit, no two at one height.
fn steps(n: usize) -> Scene {
    let mut mesh = SceneMesh {
        name: "steps".into(),
        object: None,
        positions: Vec::new(),
        normals: Vec::new(),
        uvs: Vec::new(),
        triangles: Vec::new(),
    };
    for i in 0..n * n {
        let [x, y] = [i % n, i / n].map(|v| v as f32);
        let z = i as f32 * 0.01;
        let first = mesh.positions.len() as u32;
        mesh.positions
            .extend([[x, y, z], [x + 1.0, y, z], [x + 1.0, y + 1.0, z], [x, y + 1.0, z]]);
        for t in [[0, 1, 2], [0, 2, 3]] {
            mesh.triangles.push(Triangle {
                vertices: t.map(|v| first + v),
                material: Some(0),
            });
        }
    }
    Scene {
        up: Up::Z,
        metres: Some(crate::level::METRES_PER_UNIT),
        materials: vec![scene::Material {
            name: "wall".into(),
            colour: [1.0; 4],
            picture: None,
            two_sided: false,
            cut_out: false,
        }],
        meshes: vec![mesh],
        notes: Vec::new(),
    }
}

fn of<'a>(takes: &'a Takes, key: &str) -> &'a Limit {
    takes.limits.iter().find(|l| l.key == key).unwrap()
}

#[test]
fn what_is_counted_is_what_the_build_makes() {
    let scene = steps(5);
    let takes = takes(&scene, &Options::default()).unwrap();
    let named = |name: &str| Some(TagKey::new(map::FourCC(*b"shad"), name));
    let built = build(&scene, &Options::default(), &named).unwrap();
    let coll = &built.brushed.collision;
    assert_eq!(takes.triangles, built.report.drawn_triangles);
    assert_eq!(of(&takes, "solid_faces").value, coll.surfaces.len());
    assert_eq!(of(&takes, "solid_edges").value, coll.edges.len());
    assert_eq!(of(&takes, "solid_corners").value, coll.vertices.len());
    assert!(of(&takes, "solid_planes").value <= coll.planes.len());
    assert_eq!(of(&takes, "materials").value, 1);
    assert_eq!(of(&takes, "rooms").value, 1);
    assert!(takes.fits());
}

#[test]
fn a_limit_passed_is_said_before_the_build() {
    let takes = takes(&steps(190), &Options::default()).unwrap();
    assert!(!takes.fits());
    let faces = of(&takes, "solid_faces");
    assert_eq!((faces.value, faces.max, faces.over()), (36_100, 32_767, 3_333));
    assert_eq!(
        faces.said(),
        "Solid faces: 36,100, 3,333 more than the 32,767 a map can hold"
    );
    assert!(!of(&takes, "rooms").is_passed());
    assert_eq!(of(&takes, "materials").said(), "Materials: 1 of 65,535");
}

#[test]
fn placed_objects_are_counted_apart_as_the_build_makes_them() {
    let mut scene = steps(5);
    scene.meshes.extend([(0, 4), (1, 2)].map(|(number, n)| SceneMesh {
        name: "collision".into(),
        object: Some(number),
        ..steps(n).meshes.remove(0)
    }));
    let own = SceneMesh { name: "collision".into(), ..scene.meshes[0].clone() };
    scene.meshes.push(own);
    let opts = Options { objects_apart: true, ..Options::default() };
    let takes = takes(&scene, &opts).unwrap();
    let named = |name: &str| Some(TagKey::new(map::FourCC(*b"shad"), name));
    let built = build(&scene, &opts, &named).unwrap();
    assert_eq!(built.brushed.collision.surfaces.len(), 25);
    assert_eq!(of(&takes, "solid_faces").value, 25);
    assert_eq!(of(&takes, "object_faces").value, 16);
    assert_eq!(of(&takes, "object_faces").value, built.report.placed_largest);
    assert_eq!(of(&takes, "objects").value, 2);
    assert_eq!(of(&takes, "objects").value, built.brushed.placed.len());
}

#[test]
fn what_is_too_much_for_the_structure_fits_as_objects() {
    let whole = steps(190);
    let mut scene = steps(1);
    scene.meshes.push(SceneMesh { name: "collision".into(), ..scene.meshes[0].clone() });
    scene.meshes.push(SceneMesh { name: "collision".into(), object: Some(0), ..whole.meshes[0].clone() });
    let takes = takes(&scene, &Options::default()).unwrap();
    assert!(takes.fits(), "{:?}", takes.limits);
    assert_eq!(of(&takes, "solid_faces").value, 1);
    // 36,100 faces: halved until each is under 8,192.
    assert_eq!(of(&takes, "objects").value, 8);
    assert!(of(&takes, "object_faces").value <= 0x1fff);
}

/// Computer players walk on the structure's own faces only: past what it holds
/// it keeps the floors, and what nobody stands on goes first.
#[test]
fn a_structure_with_no_room_for_all_keeps_the_floors() {
    let solid = |object, mesh: SceneMesh| SceneMesh { name: "collision".into(), object, ..mesh };
    let mut walls = steps(170).meshes.remove(0);
    for p in &mut walls.positions {
        // Stood on its side.
        *p = [p[0], -p[2], p[1]];
    }
    let mut scene = steps(1);
    let floor = scene.meshes[0].clone();
    scene.meshes.extend([solid(None, floor), solid(Some(0), walls), solid(Some(1), steps(100).meshes.remove(0))]);
    let takes = takes(&scene, &Options::default()).unwrap();
    assert!(takes.fits(), "{:?}", takes.limits);
    let own = of(&takes, "solid_faces").value;
    assert!((10_000..=10_001).contains(&own), "the steps are the structure's, the walls are not: {own}");
}
