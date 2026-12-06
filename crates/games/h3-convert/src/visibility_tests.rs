//! The converted structure's portals: Halo 3's, and the links to the extra
//! clusters (docs/games/h3/geometry.md, "Visibility"). Unit tests on the
//! invented structure; the disc tier reads Guardian.

use std::collections::BTreeSet;

use h1_convert::clusters::PORTAL;
use h1_convert::structure::CLUSTER;
use map::build::Block;
use tags::collision::{Bsp, Plane};

use crate::tests::{
    above_origin, bsp_from, child, child_opt, f32_at, guardian, halo2_globals, invented,
};
use crate::visibility::{self, LINK_FACES, newell};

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

/// A cluster too full for one section spills into an extra cluster that
/// has no collision leaf and no portal of its own. The written structure
/// links it from its parent by the six outward faces of the link box, so a
/// camera anywhere in the world (behind every face) crosses into it
/// wherever the flood reaches the parent. Without the links Halo 2's flood
/// never reaches the extra cluster and its geometry is not drawn.
#[test]
fn an_extra_cluster_is_linked_from_its_parent_by_the_link_box_s_faces() {
    let mut c = invented(above_origin());
    c.sections.push(c.sections[0].clone());
    c.cluster_placements.push(Vec::new());
    c.spill_parents = vec![0];
    let built = visibility::build(
        Vec::new(),
        vec![Vec::new()],
        &[0],
        &mut c.collision,
        c.bounds,
    )
    .unwrap();
    assert_eq!((built.links, built.rewound), (LINK_FACES, 0));
    c.visibility = built.visibility;

    let w = c.written(&halo2_globals()).unwrap();
    let (portals, lists) = written_portals(&w.root, 2);
    assert_eq!(portals.len(), LINK_FACES, "one portal per face");
    assert_eq!(
        lists[0],
        (0..LINK_FACES as u16).collect::<Vec<_>>(),
        "the parent names every link"
    );
    assert!(
        lists[1].is_empty(),
        "the extra cluster has no portal of its own"
    );
    let pairs: Vec<[u16; 2]> = portals.iter().map(|p| p.clusters).collect();
    assert_eq!(reachable(&pairs, &lists, 0), BTreeSet::from([0, 1]));

    // Each link's plane is a written collision plane the polygon lies in,
    // facing out of the world: the polygon winds counter-clockwise seen
    // from its front, and every corner of the world bounds is behind it.
    let bsp: Bsp = bsp_from(child(&w.root, 0x14), 0);
    let [x0, x1, y0, y1, z0, z1] = c.bounds;
    let corners: Vec<[f32; 3]> = [x0, x1]
        .iter()
        .flat_map(|&x| {
            [y0, y1]
                .into_iter()
                .flat_map(move |y| [z0, z1].map(|z| [x, y, z]))
        })
        .collect();
    let mut normals = BTreeSet::new();
    for (k, p) in portals.iter().enumerate() {
        assert_eq!(
            p.clusters,
            [0, 1],
            "portal {k}: parent first, so a camera behind it crosses from the parent"
        );
        let Plane([nx, ny, nz, d]) = bsp.planes[p.plane as usize];
        let n = [nx, ny, nz];
        assert_eq!(p.vertices.len(), 4);
        for v in &p.vertices {
            assert!(
                (dot(n, *v) - d).abs() < 1e-4,
                "portal {k}: {v:?} off its plane"
            );
        }
        assert!(
            dot(newell(&p.vertices), n) > 0.0,
            "portal {k} winds against its plane"
        );
        for q in &corners {
            assert!(
                dot(n, *q) - d < -1.0,
                "portal {k}: world corner {q:?} not behind it"
            );
        }
        normals.insert(n.map(|x| x as i32));
    }
    assert_eq!(normals.len(), LINK_FACES, "six distinct faces");
    // No node or surface names the link planes: the collision is unchanged.
    assert!(
        bsp.surfaces
            .iter()
            .all(|s| usize::from(s.plane & 0x7fff) < bsp.planes.len() - LINK_FACES)
    );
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
    let built = visibility::build(
        vec![portal(square.clone())],
        lists.clone(),
        &[],
        &mut c.collision,
        c.bounds,
    )
    .unwrap();
    assert_eq!((built.rewound, built.links), (1, 0));
    let p = &built.visibility.portals[0];
    assert_eq!((p.clusters, p.plane, p.flags), ([0, 1], plane, 0x2));
    assert!(newell(&p.vertices)[2] > 0.0);
    assert_eq!(built.visibility.clusters, lists);

    let mut off = square;
    off[2][2] = 0.6;
    let err =
        visibility::build(vec![portal(off)], lists, &[], &mut c.collision, c.bounds).unwrap_err();
    assert!(err.to_string().contains("off its plane"), "{err}");
}

/// Guardian's 51 portals and the links to its extra clusters: every polygon
/// lies in its collision plane and winds as Halo 2 reads it, and from the
/// cluster a camera above a respawn point stands in, every cluster
/// (Halo 3's and the extra ones) is reachable.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_guardian_s_portals_reach_every_cluster() {
    use h1_convert::query::{first_hit, leaf_at};
    let Some(c) = guardian() else { return };
    let spills = c.sections.len() - c.source_clusters;
    let links = LINK_FACES * spills;
    eprintln!(
        "{} clusters ({} extra, parents {:?}), {} portals ({} links), {} rewound",
        c.sections.len(),
        spills,
        c.spill_parents,
        c.visibility.portals.len(),
        links,
        c.rewound_portals
    );
    assert_eq!(c.visibility.portals.len(), 51 + links);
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
        let Plane([nx, ny, nz, d]) = bsp.planes[p.plane as usize];
        for v in &p.vertices {
            assert!(
                (dot([nx, ny, nz], *v) - d).abs() <= visibility::PLANE_FIT,
                "portal {k}"
            );
        }
    }
}
