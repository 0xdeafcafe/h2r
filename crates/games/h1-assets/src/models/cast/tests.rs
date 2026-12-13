use super::*;

fn face() -> Triangle {
    Triangle {
        material: Material::Hide,
        vertices: [[0., 0.], [1., 0.], [0., 1.]].map(|[x, y]| Point {
            pos: [x, y, 0.],
            nodes: [0, 1],
            weight: 0.25,
            uv: [x, y],
        }),
    }
}

#[test]
fn mirrored_uvs_reverse_tangent_without_flipping_the_surface() {
    let mut points = face().vertices;
    let [normal, tangent, bitangent] = frame(points).unwrap();
    assert_eq!(normal, [0., 0., 1.]);
    assert_eq!(tangent, [1., 0., 0.]);
    points[1].uv[0] = -1.;
    assert_eq!(frame(points).unwrap(), [normal, [-1., 0., 0.], bitangent]);
    for p in &mut points {
        p.uv = [0.; 2];
    }
    let [n, t, b] = frame(points).unwrap();
    assert_eq!(n, normal);
    assert_eq!(cross(t, b), n);
}

#[test]
fn material_split_preserves_weighted_joints_winding_and_strip_joins() {
    let mut wing = face();
    wing.material = Material::Wing;
    let g = geometry(vec![face(), wing, face()], 2).unwrap();
    assert_eq!(g.parts.len(), 2);
    let part = &g.parts[0];
    assert_eq!(part.centroid_nodes, [1, -1]);
    assert_eq!(part.vertices[0].weights, [0.25, 0.75]);
    assert_eq!(h1::strip_triangles(&part.strip), [[0, 1, 2], [3, 4, 5]]);
    assert_eq!(g.parts[1].shader, Material::Wing as i16);
}

#[test]
fn malformed_surfaces_cannot_be_installed() {
    let mut t = face();
    t.vertices[2] = t.vertices[0];
    assert!(geometry(vec![t], 2).is_err());
    for (nodes, w) in [
        ([0, 2], 0.5),
        ([0, -1], 0.5),
        ([-1, 0], 0.),
        ([0, 1], f32::NAN),
    ] {
        let mut t = face();
        t.vertices[0].nodes = nodes;
        t.vertices[0].weight = w;
        assert!(geometry(vec![t], 2).is_err());
    }
}

#[test]
fn rig_rejects_duplicate_names_bad_parents_and_cycles() {
    let mut joints: Vec<_> = BUGGER
        .split_whitespace()
        .map(|name| h1::Node {
            name: name.into(),
            next_sibling: -1,
            first_child: -1,
            parent: -1,
            translation: [0.; 3],
            rotation: [0., 0., 0., 1.],
            distance_from_parent: 0.,
        })
        .collect();
    assert!(Rig::read("bugger", &joints).is_ok());
    joints[0].parent = 50;
    assert!(Rig::read("bugger", &joints).is_err());
    joints[0].parent = 1;
    joints[1].parent = 0;
    assert!(Rig::read("bugger", &joints).is_err());
    joints[0].parent = -1;
    joints[0].name = joints[1].name.clone();
    assert!(Rig::read("bugger", &joints).is_err());
}
