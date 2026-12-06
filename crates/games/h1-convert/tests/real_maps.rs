//! Converted collision checked against its Halo 1 source on real maps from
//! `$H1_MAP_DIR` (each `*.map` in it, as stored on the disc).

use std::io::Cursor;

use h1_convert::collision::convert;
use h1_convert::query::{first_hit, leaf_at};
use h1_map::H1Map;

/// A small deterministic generator, so a failure names a reproducible case.
struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> f32 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }
    fn point(&mut self, b: [f32; 6]) -> [f32; 3] {
        // A margin outside the bounds too, so solid outside the level counts.
        std::array::from_fn(|i| {
            let (lo, hi) = (b[2 * i] - 2.0, b[2 * i + 1] + 2.0);
            lo + (hi - lo) * self.next()
        })
    }
}

#[test]
#[ignore = "reads Halo 1 maps from $H1_MAP_DIR"]
fn converted_collision_agrees_with_the_source_on_points_rays_and_surfaces() {
    let dir = std::env::var("H1_MAP_DIR").expect("set H1_MAP_DIR");
    let mut maps = 0;
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "map") {
            continue;
        }
        let m = H1Map::from_reader(Cursor::new(std::fs::read(&path).unwrap())).unwrap();
        let name = m.header().name.clone();
        for r in m.structure_bsps().unwrap() {
            let s = m.structure_bsp(&r).unwrap();
            let materials = s.collision_materials().unwrap().len();
            let bounds = s.world_bounds();
            for src in s.collision_bsps().unwrap() {
                let h2 = convert(&src).unwrap();
                // Through Halo 2's own encoding and decoder.
                let bytes = h2.encode_blocks(0x8010_0000);
                let h2 = tags::collision::Bsp::decode_blocks(&bytes, 0x8010_0000, 0).unwrap();
                // 0xffff (no material) is kept, as Halo 2's structure BSPs
                // have it too (h2_sbsp.rs); anything else must validate.
                let bad: Vec<_> = h2
                    .validate(materials)
                    .into_iter()
                    .filter(|p| !p.ends_with("material 65535 out of range"))
                    .collect();
                assert_eq!(bad, Vec::<String>::new(), "{name}");

                // Every surface's polygon is the same.
                for i in 0..src.surfaces.len() {
                    let a: Vec<[f32; 3]> = src
                        .surface_ring(i)
                        .unwrap()
                        .into_iter()
                        .map(|v| src.vertices[v].point)
                        .collect();
                    let b: Vec<[f32; 3]> = h2
                        .surface_ring(i)
                        .into_iter()
                        .map(|v| h2.vertices[v].point)
                        .collect();
                    assert_eq!(a, b, "{name}: surface {i}");
                }

                let mut rng = Lcg(0x1234_5678 ^ maps as u64);
                let (mut open, mut hits) = (0, 0);
                const POINTS: usize = 50_000;
                const RAYS: usize = 20_000;
                for _ in 0..POINTS {
                    let p = rng.point(bounds);
                    let (a, b) = (leaf_at(&src, p), leaf_at(&h2, p));
                    assert_eq!(a, b, "{name}: point {p:?}");
                    assert_eq!(a, src.leaf_at(p).map(|l| l as usize));
                    open += a.is_some() as usize;
                }
                for _ in 0..RAYS {
                    let (p, q) = (rng.point(bounds), rng.point(bounds));
                    let (a, b) = (first_hit(&src, p, q), first_hit(&h2, p, q));
                    assert_eq!(a, b, "{name}: segment {p:?} -> {q:?}");
                    hits += a.is_some() as usize;
                }
                // Segments that start in open space, where a hit is a wall.
                let (mut from_open, mut walls) = (0, 0);
                while from_open < RAYS {
                    let p = rng.point(bounds);
                    if leaf_at(&src, p).is_none() {
                        continue;
                    }
                    let q = rng.point(bounds);
                    let (a, b) = (first_hit(&src, p, q), first_hit(&h2, p, q));
                    assert_eq!(a, b, "{name}: segment {p:?} -> {q:?}");
                    assert_ne!(a, Some(0.0));
                    from_open += 1;
                    walls += a.is_some() as usize;
                }
                eprintln!("{name}: {walls}/{RAYS} segments from open space hit a wall; all agree");
                assert!(walls > 0 && walls < RAYS);
                // Straight down from every spawn: ground within a metre.
                for sp in m.multiplayer().unwrap().starting_locations {
                    let [x, y, z] = sp.position;
                    let (from, to) = ([x, y, z + 0.3], [x, y, z - 1.0]);
                    let a = first_hit(&src, from, to);
                    assert!(a.is_some(), "{name}: no ground under {:?}", sp.position);
                    assert_eq!(a, first_hit(&h2, from, to));
                }
                eprintln!(
                    "{name}: {} nodes, {} surfaces; {open}/{POINTS} points open, {hits}/{RAYS} segments hit; all agree",
                    src.nodes.len(),
                    src.surfaces.len()
                );
                // Some of each, or the test proves nothing.
                assert!(open > 0 && open < POINTS && hits > 0 && hits < RAYS);
            }
        }
        maps += 1;
    }
    assert!(maps > 0, "no maps in {dir}");
}

/// Object lighting finds the ground under every spawn: the lighting ray's
/// structure hit (`0x0014ac60`) looks for the hit in the run of render
/// triangles of the leaf the ray was in (`h1_convert::leaf_triangles`). So
/// the leaf a spawn stands in must list a triangle under it, on a node of
/// its own plane. Before level converter 12 every run was empty and every
/// object on a converted level took the default grey lighting.
#[test]
#[ignore = "reads Halo 1 maps from $H1_MAP_DIR"]
fn every_spawn_stands_in_a_leaf_that_lists_the_ground_under_it() {
    use h1_convert::leaf_triangles::leaf_triangles;
    let dir = std::env::var("H1_MAP_DIR").expect("set H1_MAP_DIR");
    let mut maps = 0;
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "map") {
            continue;
        }
        let m = H1Map::from_reader(Cursor::new(std::fs::read(&path).unwrap())).unwrap();
        let Ok(mp) = m.multiplayer() else { continue };
        let name = m.header().name.clone();
        for r in m.structure_bsps().unwrap() {
            let src = m.structure_bsp(&r).unwrap();
            let [col] = src.collision_bsps().unwrap().try_into().unwrap();
            let h2 = convert(&col).unwrap();
            let mut meshes =
                h1_convert::structure::meshes(&src, |r| Ok(format!("{:?}", r.id))).unwrap();
            h1_convert::structure::fix_winding(&mut meshes);
            let material = vec![0u16; meshes.len()];
            let laid =
                h1_convert::clusters::lay_out(&m, &src, &mut meshes, &material, col.planes.len())
                    .unwrap();
            let (_, leaf_cluster) =
                h1_convert::clusters::sound_zones(&src, h2.leaves.len(), |z| z).unwrap();
            let lists = leaf_triangles(&h2, &laid.sections, |k| usize::from(leaf_cluster[k]));
            let total: usize = laid.sections.iter().map(|s| s.indices.len() / 3).sum();
            let listed: std::collections::BTreeSet<(usize, u16)> = lists
                .iter()
                .enumerate()
                .flat_map(|(k, l)| {
                    let c = usize::from(leaf_cluster[k]);
                    l.iter().map(move |e| (c, e.triangle))
                })
                .collect();
            eprintln!(
                "{name}: {} of {total} render triangles in a leaf's run, {} entries",
                listed.len(),
                lists.iter().map(Vec::len).sum::<usize>()
            );
            for sp in &mp.starting_locations {
                let [x, y, z] = sp.position;
                let Some(leaf) = leaf_at(&h2, [x, y, z + 0.3]) else {
                    panic!("{name}: spawn {:?} in solid", sp.position)
                };
                let s = &laid.sections[usize::from(leaf_cluster[leaf])];
                let under = lists[leaf].iter().any(|e| {
                    let t = usize::from(e.triangle) * 3;
                    let p = [0, 1, 2].map(|k| s.vertices[usize::from(s.indices[t + k])].position);
                    let plane = h2.planes[usize::from(h2.nodes[e.node as usize].plane)].0;
                    let edge = |a: [f32; 3], b: [f32; 3]| (b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0]);
                    let e = [edge(p[0], p[1]), edge(p[1], p[2]), edge(p[2], p[0])];
                    let inside = e.iter().all(|&v| v >= 0.0) || e.iter().all(|&v| v <= 0.0);
                    // Height of the node's plane at (x, y).
                    inside
                        && plane[2].abs() > 0.1
                        && {
                            let gz = (plane[3] - plane[0] * x - plane[1] * y) / plane[2];
                            gz <= z + 0.3 && gz >= z - 1.0
                        }
                });
                assert!(under, "{name}: no listed ground under spawn {:?} (leaf {leaf})", sp.position);
            }
        }
        maps += 1;
    }
    assert!(maps > 0, "no multiplayer maps in {dir}");
}
