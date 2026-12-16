//! The converted structure's portals (docs/games/h3/geometry.md,
//! "Visibility"). Unit tests on the invented structure; the disc tier
//! reads Guardian.

use std::collections::BTreeSet;

use h1_convert::clusters::PORTAL;
use h1_convert::structure::CLUSTER;
use map::build::Block;
use tags::collision::Plane;

use crate::tests::{
    above_origin, bsp_from, child, child_opt, f32_at, guardian, invented,
};
use crate::visibility::{self, newell};

/// One written portal: its clusters, plane index and polygon.
struct Written {
    clusters: [u16; 2],
    plane: u32,
    vertices: Vec<[f32; 3]>,
}

/// The `sbsp+0x5c` portals and each cluster's `+0x8c` list of the written
/// root.
fn written_portals(root: &Block, clusters: usize) -> (Vec<Written>, Vec<Vec<u16>>) {
    let mut portals = Vec::new();
    if let Some(block) = child_opt(root, 0x5c) {
        for k in 0..block.bytes.len() / PORTAL {
            let e = &block.bytes[PORTAL * k..PORTAL * (k + 1)];
            let half = |o: usize| u16::from_le_bytes([e[o], e[o + 1]]);
            let vertices = child_opt(block, PORTAL * k + 0x1c).map_or(Vec::new(), |v| {
                (0..v.bytes.len() / 12)
                    .map(|i| std::array::from_fn(|a| f32_at(&v.bytes, 12 * i + 4 * a)))
                    .collect()
            });
            portals.push(Written {
                clusters: [half(0), half(2)],
                plane: u32::from_le_bytes(e[4..8].try_into().unwrap()),
                vertices,
            });
        }
    }
    let elements = child(root, 0x9c);
    let lists = (0..clusters)
        .map(|c| {
            child_opt(elements, CLUSTER * c + 0x8c).map_or(Vec::new(), |l| {
                l.bytes
                    .chunks(2)
                    .map(|h| u16::from_le_bytes([h[0], h[1]]))
                    .collect()
            })
        })
        .collect();
    (portals, lists)
}

/// The clusters the flood can reach from `start` through the lists: a
/// portal is crossed from the cluster whose list names it to its other
/// cluster.
fn reachable(portals: &[[u16; 2]], lists: &[Vec<u16>], start: u16) -> BTreeSet<u16> {
    let mut seen = BTreeSet::from([start]);
    let mut todo = vec![start];
    while let Some(c) = todo.pop() {
        for &p in &lists[usize::from(c)] {
            let [a, b] = portals[usize::from(p)];
            let across = if a == c { b } else { a };
            if seen.insert(across) {
                todo.push(across);
            }
        }
    }
    seen
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Halo 3's portals keep their clusters, plane and flags; a polygon wound
/// against its plane is turned, and one off its plane is an error.
#[test]
fn a_halo_3_portal_keeps_its_clusters_and_winds_to_its_plane() {
    let mut c = invented(above_origin());
    let plane = c.collision.planes.len() as u32;
    c.collision.planes.push(Plane([0.0, 0.0, 1.0, 0.5]));
    // Clockwise seen from +z, the plane's front.
    let square = vec![
        [0.0, 0.0, 0.5],
        [0.0, 1.0, 0.5],
        [1.0, 1.0, 0.5],
        [1.0, 0.0, 0.5],
    ];
    let portal = |vertices: Vec<[f32; 3]>| h1_convert::clusters::Portal {
        clusters: [0, 1],
        plane,
        centroid: [0.5, 0.5, 0.5],
        radius: 0.75,
        flags: 0x2,
        vertices,
    };
    let lists = vec![vec![0], vec![0]];
    let built = visibility::build(vec![portal(square.clone())], lists.clone(), &c.collision).unwrap();
    assert_eq!(built.rewound, 1);
    let p = &built.visibility.portals[0];
    assert_eq!((p.clusters, p.plane, p.flags), ([0, 1], plane, 0x2));
    assert!(newell(&p.vertices)[2] > 0.0);
    assert_eq!(built.visibility.clusters, lists);

    let mut off = square;
    off[2][2] = 0.6;
    let err = visibility::build(vec![portal(off)], lists, &c.collision).unwrap_err();
    assert!(err.to_string().contains("off its plane"), "{err}");
}

/// Guardian's 51 portals: every polygon lies in its collision plane and
/// winds as Halo 2 reads it, and from the cluster a camera above a respawn
/// point stands in, every cluster is reachable.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_guardian_s_portals_reach_every_cluster() {
    use h1_convert::query::{first_hit, leaf_at};
    let Some(c) = guardian() else { return };
    eprintln!(
        "{} clusters ({} sections past their cluster's first), {} portals, {} rewound",
        c.sections.len(),
        c.overflow.len(),
        c.visibility.portals.len(),
        c.rewound_portals
    );
    assert_eq!(c.visibility.portals.len(), 51);
    assert_eq!(
        c.rewound_portals, 0,
        "Halo 3 winds its portals as Halo 2 reads them"
    );
    let pairs: Vec<[u16; 2]> = c.visibility.portals.iter().map(|p| p.clusters).collect();
    let all: BTreeSet<u16> = (0..c.sections.len() as u16).collect();
    // A respawn point's scenery (`objects\multi\...\respawn_point`) at
    // (10.0, 0.2, 16.5), the eye above it.
    let eye = [10.0, 0.2, 17.1];
    let leaf = leaf_at(&c.collision, eye).expect("the eye is in open space");
    let start = c.leaf_clusters[leaf];
    assert_eq!(
        reachable(&pairs, &c.visibility.clusters, start),
        all,
        "from cluster {start}"
    );
    for s in 0..c.source_clusters as u16 {
        assert_eq!(
            reachable(&pairs, &c.visibility.clusters, s),
            all,
            "from cluster {s}"
        );
    }
    // The floor under the respawn point is instance geometry: the
    // structure's own collision first meets solid far below it.
    let below = first_hit(&c.collision, eye, [eye[0], eye[1], -60.0]);
    eprintln!("structure collision below the respawn point: {below:?} of the way to z -60");

    // The written structure carries them where the flood reads them.
    let w = c.written(&crate::tests::disc_halo2_globals()).unwrap();
    let (portals, lists) = written_portals(&w.root, c.sections.len());
    assert_eq!(portals.len(), c.visibility.portals.len());
    assert_eq!(lists, c.visibility.clusters);
    let bsp = bsp_from(child(&w.root, 0x14), 0);
    for (k, p) in portals.iter().enumerate() {
        assert_eq!(p.clusters, c.visibility.portals[k].clusters, "portal {k}");
        let Plane([nx, ny, nz, d]) = bsp.planes[p.plane as usize];
        for v in &p.vertices {
            assert!(
                (dot([nx, ny, nz], *v) - d).abs() <= visibility::PLANE_FIT,
                "portal {k}"
            );
        }
    }
}
