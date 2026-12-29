use tags::collision::{Edge, Leaf, Node3d, Plane, Surface, Vertex};

use super::*;

/// Two rooms that meet at x = 0: leaf 0 behind the plane, leaf 1 in front.
fn halves() -> Bsp {
    Bsp {
        nodes: vec![Node3d { plane: 0, back: Child::Leaf(0), front: Child::Leaf(1) }],
        planes: vec![Plane([1.0, 0.0, 0.0, 0.0])],
        leaves: vec![Leaf { flags: 0, ref_count: 0, first_ref: 0xffff }; 2],
        ..Bsp::default()
    }
}

/// Something solid: these tests ask only that it has a surface.
fn solid() -> Bsp {
    let surface = Surface { plane: 0, first_edge: 0, flags: 0, breakable_surface: 0xff, material: 0 };
    Bsp { surfaces: vec![surface], ..Bsp::default() }
}

fn placed(definition: i16, at: [f32; 3], radius: f32) -> Placement {
    Placement {
        scale: 1.0,
        basis: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        position: at,
        definition,
        collidable: true,
        sphere: (at, radius),
    }
}

fn instances(placements: Vec<Placement>) -> Instances<Bsp> {
    let definition = |collision| Definition { checksum: 0, centre: [0.0; 3], radius: 1.0, collision };
    Instances { definitions: vec![definition(solid()), definition(Bsp::default())], placements }
}

#[test]
fn an_object_is_in_every_cluster_it_reaches_into() {
    let hidden = Placement { collidable: false, ..placed(0, [0.0; 3], 1.0) };
    let all = instances(vec![
        placed(0, [-5.0, 0.0, 0.0], 1.0),
        placed(0, [5.0, 0.0, 0.0], 1.0),
        placed(0, [0.5, 0.0, 0.0], 1.0),
        // Nothing solid, and not to be hit.
        placed(1, [0.0; 3], 1.0),
        hidden,
    ]);
    assert_eq!(all.in_clusters(&halves(), &[0, 1], 2).unwrap(), [vec![0, 2], vec![1, 2]]);
    // Both leaves in one cluster: each object once.
    assert_eq!(all.in_clusters(&halves(), &[1, 1], 2).unwrap(), [vec![], vec![0, 1, 2]]);
    // No list of leaves: the first cluster has them.
    assert_eq!(all.in_clusters(&halves(), &[], 1).unwrap(), [vec![0, 1, 2]]);
}

#[test]
fn the_box_of_what_is_placed_leaves_out_what_is_not_hit() {
    let hidden = Placement { collidable: false, ..placed(0, [90.0, 0.0, 0.0], 1.0) };
    let all = instances(vec![placed(0, [-5.0, 0.0, 2.0], 1.0), placed(0, [5.0, 1.0, 0.0], 2.0), hidden]);
    assert_eq!(all.bounds(), Some([-6.0, 7.0, -1.0, 3.0, -2.0, 3.0]));
    assert_eq!(instances(Vec::new()).bounds(), None);
}

#[test]
fn a_level_with_nothing_placed_has_the_mopp_of_its_structure() {
    let none = instances(Vec::new());
    let edge = |i: u16| Edge {
        start_vertex: i,
        end_vertex: (i + 1) % 3,
        forward_edge: (i + 1) % 3,
        reverse_edge: 0,
        left_surface: 0,
        right_surface: 0xffff,
    };
    let corners = [[-6.0, -6.0, 0.0], [6.0, -6.0, 0.0], [0.0, 6.0, 0.0]];
    let level = Bsp {
        edges: (0..3).map(edge).collect(),
        vertices: corners.map(|point| Vertex { point, edge: 0 }).to_vec(),
        ..solid()
    };
    for (region, aabb) in [
        (None, None),
        (Some([-9.0, 9.0, -8.0, 8.0, -7.0, 7.0]), Some(mopp::Aabb { min: [-9.0, -8.0, -7.0], max: [9.0, 8.0, 7.0] })),
    ] {
        let written = none.level_mopp_in(&level, region).unwrap();
        assert_eq!(written, mopp::build::build_structure_in(&level, aabb));
    }
}
