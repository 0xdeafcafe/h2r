use tags::collision::{Bsp, Child, Node3d, Plane};

use super::*;
use crate::geometry::Vertex;

/// A floor at z = 0 (solid below) split at x = 0: leaf 0 (cluster 0)
/// behind, leaf 1 (cluster 1) in front.
fn two_clusters() -> (Bsp, Vec<u16>) {
    let bsp = Bsp {
        nodes: vec![
            Node3d { plane: 0, back: Child::None, front: Child::Node(1) },
            Node3d { plane: 1, back: Child::Leaf(0), front: Child::Leaf(1) },
        ],
        planes: vec![Plane([0.0, 0.0, 1.0, 0.0]), Plane([1.0, 0.0, 0.0, 0.0])],
        ..Bsp::default()
    };
    (bsp, vec![0, 1])
}

fn vertex(x: f32, y: f32, k: f32) -> Vertex {
    Vertex {
        position: [x, y, 0.0],
        texcoord: [k, k + 0.5],
        normal: [0.0, 0.0, 1.0],
        lightmap: Some([k / 10.0, k / 20.0]),
        ..Vertex::default()
    }
}

/// Vertices 0..=3 at x -3..-1 (cluster 0), 4..=7 at x 1..3 (cluster 1);
/// part 0 has a triangle on each side, part 1 one across x = 0, and one
/// wound downward on the cluster 1 side.
fn spanning() -> Mesh {
    let xy = [(-3.0, 0.0), (-1.0, 0.0), (-1.0, 1.0), (-3.0, 1.0), (1.0, 0.0), (3.0, 0.0), (3.0, 1.0), (1.0, 1.0)];
    let vertices: Vec<Vertex> = xy.iter().enumerate().map(|(k, &(x, y))| vertex(x, y, k as f32)).collect();
    Mesh {
        colours: (0..8).map(|k| [k as f32 / 8.0; 3]).collect(),
        water: (0..8).map(|k| (k % 2 == 0).then_some([k as f32; 9])).collect(),
        vertices,
        parts: vec![
            Part { material: 3, kind: 0, triangles: vec![[0, 1, 2], [4, 5, 6]] },
            Part { material: 5, kind: 1, triangles: vec![[1, 4, 7], [4, 6, 5]] },
        ],
        ..Mesh::default()
    }
}

fn identity(p: [f32; 3]) -> [f32; 3] {
    p
}

#[test]
fn each_triangle_takes_the_cluster_its_samples_lie_in_and_a_straddling_one_takes_both() {
    let (bsp, leaves) = two_clusters();
    let s = split(spanning(), identity, &bsp, &leaves, 9);
    let clusters: Vec<u16> = s.pieces.iter().map(|(c, _)| *c).collect();
    assert_eq!(clusters, [0, 1]);
    let (_, zero) = &s.pieces[0];
    let (_, one) = &s.pieces[1];
    // Cluster 0: part 0's left triangle and the straddler.
    assert_eq!(zero.triangle_count(), 2);
    assert_eq!(zero.parts.iter().map(|p| p.material).collect::<Vec<_>>(), [3, 5]);
    // Cluster 1: part 0's right triangle, the straddler, and the
    // downward one (located from its other side).
    assert_eq!(one.triangle_count(), 3);
    assert_eq!(one.parts.iter().map(|p| p.triangles.len()).collect::<Vec<_>>(), [1, 2]);
    assert_eq!(
        s.report,
        Report { split: 1, shared: 1, copies: 1, fallback: 0 }
    );
    assert_eq!(s.home, 1);
}

#[test]
fn compacted_streams_stay_aligned_with_their_vertices() {
    let (bsp, leaves) = two_clusters();
    let source = spanning();
    let s = split(source.clone(), identity, &bsp, &leaves, 9);
    for (_, m) in &s.pieces {
        assert_eq!(m.colours.len(), m.vertices.len());
        assert_eq!(m.water.len(), m.vertices.len());
        // Each vertex is a source vertex whole, with that vertex's colour
        // and water values.
        for (k, v) in m.vertices.iter().enumerate() {
            let at = source.vertices.iter().position(|o| o == v).expect("a source vertex");
            assert_eq!(m.colours[k], source.colours[at]);
            assert_eq!(m.water[k], source.water[at]);
            assert_eq!(v.lightmap, source.vertices[at].lightmap);
        }
        // Every index names a vertex, and every vertex is named.
        let used: std::collections::BTreeSet<u32> = m.parts.iter().flat_map(|p| p.triangles.iter().flatten().copied()).collect();
        assert_eq!(used.len(), m.vertices.len());
        assert!(used.iter().all(|&i| (i as usize) < m.vertices.len()));
        // Triangles keep their corner positions.
        for p in &m.parts {
            for t in &p.triangles {
                let pos = t.map(|i| m.vertices[i as usize].position);
                let found = source.parts.iter().flat_map(|q| &q.triangles).any(|o| o.map(|i| source.vertices[i as usize].position) == pos);
                assert!(found, "{pos:?} is a source triangle");
            }
        }
    }
}

#[test]
fn a_triangle_in_no_leaf_takes_the_instance_s_most_used_cluster_else_the_fallback() {
    let (bsp, leaves) = two_clusters();
    // Moved 5 below the floor: every sample is in solid.
    let buried = split(spanning(), |p| [p[0], p[1], p[2] - 5.0], &bsp, &leaves, 7);
    assert_eq!(buried.pieces.len(), 1);
    assert_eq!(buried.pieces[0].0, 7);
    assert_eq!(buried.pieces[0].1, spanning(), "one cluster: the mesh as it is");
    assert_eq!(buried.report, Report { split: 0, shared: 0, copies: 0, fallback: 4 });
    // One triangle buried, the rest located: it joins cluster 1, which
    // most took.
    let mut m = spanning();
    m.vertices.extend([vertex(-2.0, 0.0, 8.0), vertex(-1.5, 0.0, 9.0), vertex(-1.5, 0.5, 10.0)]);
    for v in &mut m.vertices[8..] {
        v.position[2] = -5.0;
    }
    m.colours.extend([[0.0; 3]; 3]);
    m.water.extend([None; 3]);
    m.parts[1].triangles.push([8, 9, 10]);
    let s = split(m, identity, &bsp, &leaves, 7);
    assert_eq!(s.home, 1);
    assert_eq!(s.report.fallback, 1);
    let (c, one) = &s.pieces[1];
    assert_eq!(*c, 1);
    assert_eq!(one.triangle_count(), 4);
    assert!(one.vertices.iter().any(|v| v.position == [-2.0, 0.0, -5.0]));
}

#[test]
fn a_sample_in_solid_on_the_face_s_side_is_located_from_the_other() {
    let (bsp, leaves) = two_clusters();
    // Wound downward: the face normal points into the solid floor.
    let t = [[1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [2.0, 0.0, 0.0]];
    assert_eq!(triangle_clusters(&bsp, &leaves, t), [1]);
    assert_eq!(cluster_at(&bsp, &leaves, [1.0, 0.0, -0.5]), None);
}
