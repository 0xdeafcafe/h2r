use h1_map::bsp::{CollisionBsp, Edge, Surface, Vertex};

use super::*;

/// A BSP of separate quads, each ring closed by its own edges.
fn quads(quads: &[([[f32; 3]; 4], [f32; 4], u8, u16)]) -> CollisionBsp {
    let mut b = CollisionBsp::default();
    for (s, (corners, plane, flags, material)) in quads.iter().enumerate() {
        let (v0, e0) = (b.vertices.len() as u32, b.edges.len() as u32);
        b.planes.push(*plane);
        b.surfaces.push(Surface { plane: s as u32, first_edge: e0, flags: *flags, breakable_surface: -1, material: *material });
        for (i, p) in corners.iter().enumerate() {
            let i = i as u32;
            b.vertices.push(Vertex { point: *p, first_edge: e0 + i });
            b.edges.push(Edge {
                start_vertex: v0 + i,
                end_vertex: v0 + (i + 1) % 4,
                forward_edge: e0 + (i + 1) % 4,
                reverse_edge: u32::MAX,
                left_surface: s as u32,
                right_surface: u32::MAX,
            });
        }
    }
    b
}

const FLOOR: [[f32; 3]; 4] = [[0., 0., 0.], [4., 0., 0.], [4., 4., 0.], [0., 4., 0.]];
const WALL: [[f32; 3]; 4] = [[0., 0., 0.], [4., 0., 0.], [4., 0., 3.], [0., 0., 3.]];
const UP: [f32; 4] = [0., 0., 1., 0.];
const SIDE: [f32; 4] = [0., -1., 0., 0.];

#[test]
fn playspace_extracts_rings_grounds_and_standing() {
    let bsp = quads(&[
        (FLOOR, UP, 0, 0),         // sand floor: stands
        (WALL, SIDE, 0, 1),        // rock wall: not floor-facing
        (FLOOR, UP, INVISIBLE, 0), // unseen floor
        (FLOOR, UP, BREAKABLE, 0), // glass
        (FLOOR, UP, 0, 2),         // no shader: a boundary
    ]);
    let materials = [Some("levels\\b30\\shaders\\beach_sand".to_owned()), Some("levels\\b30\\shaders\\cliff_rock".to_owned()), None];
    let s = extract(&bsp, &materials, &[]);
    assert_eq!(s.polys.len(), 5);
    assert_eq!(s.polys[0], FLOOR.to_vec());
    assert_eq!(s.grounds, [1, 3, 1, 1, 0]);
    assert_eq!(s.stand, [true, false, false, false, false]);
    assert!(!s.pathfinding);

    // Pathfinding covering every surface bounds the standing ground.
    let s = extract(&bsp, &materials, &[0, 0, 1, 1, 1]);
    assert!(s.pathfinding);
    assert_eq!(s.stand, [false; 5]);
    assert_eq!(s.off_pathfinding, 1);
    // One that doesn't cover them is ignored.
    let s = extract(&bsp, &materials, &[0]);
    assert!(!s.pathfinding);
    assert!(s.stand[0]);
}
