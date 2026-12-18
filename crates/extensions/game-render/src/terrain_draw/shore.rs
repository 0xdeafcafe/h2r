//! An island can see the underside of the mainland heightfield, including
//! other slots along the horizon. Close the exposed cuts in the draw only.
//! The collision grid, shore crossing and the patch's index prefix stay intact.
use super::{Aabb, CELLS, Grid, ModelSectionInput, Patch, UNITS_PER_REPEAT, instance_draw};
use agent_proto::hot::{BEACH_SAND, COAST_BOUNDS, SEA_LEVEL, SHOAL_Z};
use native_render::level_world::sky_view::Occluders;
use sim_collision::patches::SIZE;
use std::sync::Arc;

/// The ocean extends past the slot that selected it. Read both banks
/// independently, excluding offshore tiles and ordinary painted terrain.
pub(super) fn banks(all: &[Patch]) -> [bool; 2] {
    let mut banks = [false; 2];
    let extent = (COAST_BOUNDS[3] / SIZE) as i32;
    for p in all {
        let row = p.grid.at[1];
        if (row == -extent || row == extent - 1)
            && instance_draw::incursion_ground(&p.id).is_some()
            // Inland alluvium uses this material too. Only a painted
            // strand reaching the map edge opens onto the ocean.
            && let Some(sand) = p.materials.iter().position(|m| m == BEACH_SAND)
            && (0..CELLS).any(|c| p.weight(c, if row < 0 { 0 } else { CELLS - 1 }, sand) != 0)
        {
            banks[usize::from(row >= 0)] = true;
        }
    }
    banks
}

// Same order as the grids used for border normals: west, east, south, north.
pub(super) fn exposed(p: &Patch, banks: [bool; 2], adjacent: &[Option<&Grid>; 4]) -> [bool; 4] {
    let row = p.grid.at[1];
    let extent = (COAST_BOUNDS[3] / SIZE) as i32;
    if !banks.contains(&true)
        || !(-extent..extent).contains(&row)
        || instance_draw::incursion_ground(&p.id).is_none()
    {
        return [false; 4];
    }
    [
        adjacent[0].is_none(),
        adjacent[1].is_none(),
        banks[0] && row == -extent && adjacent[2].is_none(),
        banks[1] && row == extent - 1 && adjacent[3].is_none(),
    ]
}

type Point = [f32; 3];

fn foot([x, y, z]: Point) -> Point {
    [x, y, (SHOAL_Z - 8.).min(z - 0.5)]
}

// Carry a broken shoulder into a steeper scarp, then flare the base
// underwater. The road sill stays vertical. Use world coordinates only:
// independently rebuilt rows must meet at exactly the same three breaks.
fn flank(rim @ [x, y, z]: Point, sign: f32) -> [Point; 4] {
    let bottom = foot(rim)[2];
    let run = ((z - 4.) * 0.65).clamp(0., SIZE - 1.) * sign;
    let bend = 0.035 * (0.17 * y + 0.043 * x).sin();
    let at = |t, down| [x + run * t, y, z + (bottom - z) * down];
    [
        rim,
        at(0.18 + bend, 0.15),
        at(0.36 - bend, 0.53),
        [x + run, y, bottom],
    ]
}

// Viewed from the island, break the long front into projecting ribs,
// steep cuts and a darker fan of rubble. The low beach and the entire
// shoal join stay plumb. Even the tallest cut ends within 14 units.
// Only world X and the shared rim determine a profile at a patch seam.
fn front(rim @ [x, y, z]: Point, sign: f32) -> ([Point; 4], [f32; 4]) {
    let reach = ((z - 9.) * 0.36).clamp(0., 14.);
    let fold = (0.18 * x + 1.1 * (0.061 * x).sin()).cos();
    let joint = (0.57 * x + 0.8 * fold).sin();
    let rib = 0.5 + 0.32 * fold + 0.18 * joint;
    let bed = (0.27 * x - 0.65 * joint).sin();
    let at = |out, down| [x, y + sign * reach * out, z + (foot(rim)[2] - z) * down];
    let points = [
        rim,
        at(0.09 + 0.18 * rib, 0.19 + 0.05 * bed),
        at(0.22 + 0.29 * rib, 0.60 - 0.09 * fold + 0.05 * joint),
        at(0.53 + 0.47 * rib, 1.),
    ];
    (points, [1., 0.74 + 0.24 * bed, 0.08 + 0.53 * rib, 0.])
}

/// Duplicate the rim so the rock faces have their own normals, UVs and
/// stone blend. The regular lattice remains first for light interpolation.
pub(super) fn append(
    p: &Patch,
    exposed: [bool; 4],
    section: &mut ModelSectionInput,
) -> (Aabb, Option<Arc<Occluders>>) {
    let mut bounds = Aabb::EMPTY;
    let Some(part) = section.parts.first_mut() else {
        return (bounds, None);
    };
    let first = part.triangles.len();
    let g = &p.grid;
    // The generated ground palette is grass, rock, cliff and a surface
    // finish. Never stretch the road or the painted sand down the cut.
    let mut stone = [0.; 4];
    let mut cliff = [0.; 4];
    let last = p.materials.len().saturating_sub(1);
    stone[1.min(last)] = 1.;
    cliff[2.min(last)] = 1.;
    let mut vertex = |position: Point, normal: Point, weights| {
        bounds.add(position);
        section.positions.push(position);
        section.normals.push(normal);
        // The terrain shader supplies mesh Z itself. Give all three
        // projections the same XY coordinates as the adjoining lattice.
        section.uvs.push([
            position[0] / UNITS_PER_REPEAT,
            -position[1] / UNITS_PER_REPEAT,
        ]);
        section.node_indices.push([0; 4]);
        section.node_weights.push(weights);
        (section.positions.len() - 1) as u16
    };
    for (edge, open) in exposed.into_iter().enumerate() {
        if !open {
            continue;
        }
        let normal = [[-1., 0., 0.], [1., 0., 0.], [0., -1., 0.], [0., 1., 0.]][edge];
        // Orient the tangent so tangent cross down is the outward normal.
        let sample = |i| {
            let k = if matches!(edge, 1 | 2) { CELLS - i } else { i };
            [(0, k), (CELLS, k), (k, 0), (k, CELLS)][edge]
        };
        let mut strip = |rim: Point| {
            let (points, blend) = if edge < 2 {
                (flank(rim, normal[0]), [1., 1., 0., 0.])
            } else {
                front(rim, normal[1])
            };
            // Differentiate the folds at a common rim height so the
            // end normals agree even before the next patch is resident.
            let cross = (edge >= 2)
                .then(|| [-0.25, 0.25].map(|dx| front([rim[0] + dx, rim[1], rim[2]], normal[1]).0));
            let mut first = 0;
            for (k, &p) in points.iter().enumerate() {
                let a = points[k.saturating_sub(1)];
                let b = points[(k + 1).min(3)];
                let axis = edge / 2;
                let slope = (b[axis] - a[axis]).abs() / (a[2] - b[2]);
                let mut n = [normal[0], normal[1], slope];
                if let Some([l, r]) = &cross {
                    let dy = normal[1] * (r[k][1] - l[k][1]);
                    let dz = slope * (r[k][2] - l[k][2]);
                    n[0] = (-2. * (dy + dz)).clamp(-1., 1.);
                }
                let len = n[0].hypot(n[1]).hypot(n[2]);
                let paint = std::array::from_fn(|i| stone[i] + (cliff[i] - stone[i]) * blend[k]);
                let idx = vertex(p, n.map(|v| v / len), paint);
                if k == 0 {
                    first = idx;
                }
            }
            first
        };
        let mut last = None;
        for i in 0..CELLS {
            let (c, r) = sample(i);
            let (d, s) = sample(i + 1);
            let a = g.corner(c, r);
            let b = g.corner(d, s);
            if g.hole(c.min(d).min(CELLS - 1), r.min(s).min(CELLS - 1))
                || a[2].max(b[2]) <= SEA_LEVEL
            {
                last = None;
                continue;
            }
            let start = last.unwrap_or_else(|| strip(a));
            let end = strip(b);
            for k in 0..3 {
                let (s, t) = (start + k, end + k);
                part.triangles.extend([[s, t, s + 1], [t, t + 1, s + 1]]);
            }
            last = Some(end);
        }
    }
    // Both profiles share the rim. Stitch each pair of lower breaks
    // across the diagonal, including a vertical front on a low coast.
    for (i, c, dx) in [(0, 0, -1.), (1, CELLS, 1.)] {
        for (j, r, dy) in [(2, 0, -1.), (3, CELLS, 1.)] {
            if !exposed[i] || !exposed[j] || g.hole(c.min(CELLS - 1), r.min(CELLS - 1)) {
                continue;
            }
            let rim = g.corner(c, r);
            let points = flank(rim, dx);
            if points[3][0] == rim[0] {
                continue;
            }
            let (sea, _) = front(rim, dy);
            let normal = [dx, dy, 0.5].map(|v| v / 1.5);
            let tip = vertex(rim, normal, cliff);
            let mut prev = [tip, tip];
            for k in 1..4 {
                let paint = if k == 1 { cliff } else { stone };
                let mut pair = [points[k], sea[k]].map(|p| vertex(p, normal, paint));
                if dx != dy {
                    pair.reverse();
                }
                if k > 1 {
                    part.triangles.push([prev[0], pair[0], prev[1]]);
                }
                part.triangles.push([prev[1], pair[0], pair[1]]);
                prev = pair;
            }
        }
    }
    // Keep the exact triangles added to the opaque draw, including corner
    // stitches and gaps at holes. The grid prefix has its own ray test.
    let added = &part.triangles[first..];
    let occluders = (!added.is_empty()).then(|| {
        let triangles = added.iter().map(|tri| tri.map(|i| section.positions[usize::from(i)])).collect();
        Arc::new(Occluders::new(triangles))
    });
    (bounds, occluders)
}

#[cfg(test)]
mod tests {
    use super::super::{Arc, Meshes, SAMPLES};
    use super::*;
    use native_render::cull::Frustum;

    fn patch(x: i32, y: i32, z: i32) -> Patch {
        Patch {
            id: format!("live.2.ground.{x}.{y}"),
            grid: Arc::new(
                Grid::new([x, y], z * 512, vec![0; SAMPLES * SAMPLES], [0; CELLS]).unwrap(),
            ),
            materials: vec![
                "grass".into(),
                "stone".into(),
                "cliff".into(),
                BEACH_SAND.into(),
            ],
            weights: Some(Arc::new([0, 0, 0, 255].repeat(CELLS * CELLS))),
            solid: true,
            reveal: 1.,
        }
    }

    #[test]
    fn inland_sand_opens_neither_ocean_until_it_reaches_the_outer_row() {
        for row in [-3, 2] {
            let mut p = patch(18, row, -5);
            let edge = if row < 0 { 0 } else { CELLS - 1 };
            let mut paint = [0, 0, 0, 255].repeat(CELLS * CELLS);
            for c in 0..CELLS {
                let at = 4 * (edge * CELLS + c);
                paint[at..at + 4].copy_from_slice(&[0, 0, 255, 0]);
            }
            p.weights = Some(Arc::new(paint));
            assert_eq!(banks(std::slice::from_ref(&p)), [false; 2]);
            let i = 4 * (edge * CELLS + 7);
            Arc::make_mut(p.weights.as_mut().unwrap())[i..i + 4].copy_from_slice(&[0, 0, 0, 255]);
            assert_eq!(banks(&[p]), [row < 0, row > 0]);
        }
    }

    #[test]
    fn shore_winds_dry_exposures_outward_without_changing_the_grid() {
        for (row, sign) in [(2, 1.), (-3, -1.)] {
            let p = patch(15, row, 53);
            let mut meshes = Meshes::default();
            meshes.refresh(1, 0, std::slice::from_ref(&p), &|_| None);
            let entry = &meshes.entries[0];
            let model = &entry.model.model;
            let source = p.grid.section();
            let prefix: Vec<_> = source
                .triangles()
                .iter()
                .flatten()
                .copied()
                .map(u32::from)
                .collect();
            assert_eq!(model.indices[..prefix.len()], prefix);
            // Three bands per edge, five triangles per corner.
            assert_eq!(model.indices.len() - prefix.len(), 9 * CELLS * 6 + 2 * 15);
            let bits = |tri: [Point; 3]| tri.map(|p| p.map(f32::to_bits));
            let mut drawn: Vec<_> = model.indices[prefix.len()..]
                .chunks_exact(3)
                .map(|t| bits(std::array::from_fn(|i| model.vertices[t[i] as usize].position)))
                .collect();
            let mut rays: Vec<_> = entry.occluders.as_ref().unwrap().triangles().copied().map(bits).collect();
            drawn.sort_unstable();
            rays.sort_unstable();
            assert_eq!(drawn, rays);
            assert_eq!(model.vertices.len(), SAMPLES * SAMPLES + 12 * SAMPLES + 14);
            assert_eq!(entry.bounds.min[2], SHOAL_Z - 8.);
            assert_eq!((entry.bounds.min[0], entry.bounds.max[0]), (449., 543.));
            assert_eq!(model.bounds, Some(entry.bounds));
            assert_eq!(source.bounds().unwrap().0[2], 53.);
            assert!(
                model
                    .vertices
                    .iter()
                    .any(|v| v.position == [480., 96. * sign, 53.]
                        && v.normal[1] * sign > 0.8
                        && v.weights == [0., 0., 1., 0.])
            );
            for tri in model.indices[prefix.len()..].chunks_exact(3) {
                let v = |i: usize| &model.vertices[tri[i] as usize];
                let [x, y, z] = v(0).position;
                let [a, b, c] = v(1).position;
                let [d, e, f] = v(2).position;
                let [nx, ny, nz] = v(0).normal;
                assert!((0.0..0.65).contains(&nz));
                assert!(ny == 0. || ny * sign > 0.);
                assert!((nx.hypot(ny).hypot(nz) - 1.).abs() < 0.001);
                assert!(
                    nx * ((b - y) * (f - z) - (c - z) * (e - y))
                        + ny * ((c - z) * (d - x) - (a - x) * (f - z))
                        + nz * ((a - x) * (e - y) - (b - y) * (d - x))
                        > 0.
                );
            }
            // Each profile edge on the seaward corner belongs to both
            // the front cap and the flank, traversed in opposite order.
            for (x, dx) in [(480., -1.), (512., 1.)] {
                let rim = [x, sign * 96., 53.];
                let profile = flank(rim, dx);
                let sea = front(rim, sign).0;
                for pair in profile.windows(2).chain(sea.windows(2)) {
                    let mut counts = [0; 2];
                    for tri in model.indices[prefix.len()..].chunks_exact(3) {
                        for k in 0..3 {
                            let p = |i: usize| model.vertices[tri[i] as usize].position;
                            if p(k) == pair[0] && p((k + 1) % 3) == pair[1] {
                                counts[0] += 1;
                            } else if p(k) == pair[1] && p((k + 1) % 3) == pair[0] {
                                counts[1] += 1;
                            }
                        }
                    }
                    assert_eq!(counts, [1, 1], "open corner {pair:?}");
                }
            }
        }
    }

    #[test]
    fn shore_front_keeps_the_shoal_clear_and_breaks_up_the_high_cut() {
        for sign in [-1., 1.] {
            let mut run = [f32::INFINITY, 0_f32];
            for i in 0..=512 {
                let x = 224. + i as f32 * 0.5;
                for z in [SHOAL_Z, 0., 4., 9., 14., 28., 53., 96.] {
                    let rim = [x, sign * 96., z];
                    let (profile, paint) = front(rim, sign);
                    assert_eq!(profile[0], rim);
                    assert_eq!(profile[3][2], SHOAL_Z - 8.);
                    let out = (profile[3][1] - rim[1]) * sign;
                    assert!((0. ..=14.).contains(&out));
                    if z <= 9. {
                        assert_eq!(out, 0.);
                    }
                    if z == 53. {
                        run = [run[0].min(out), run[1].max(out)];
                    }
                    for pair in profile.windows(2) {
                        assert_eq!(pair[0][0], pair[1][0]);
                        let spread = sign * (pair[1][1] - pair[0][1]);
                        let drop = pair[0][2] - pair[1][2];
                        assert!(spread >= 0. && spread < drop, "shallow shelf {pair:?}");
                    }
                    assert!(paint.into_iter().all(|w| (0. ..=1.).contains(&w)));
                }
            }
            assert!(run[1] - run[0] > 5.);
        }
    }

    #[test]
    fn shore_front_shares_normals_and_stone_across_the_join_on_both_banks() {
        for (row, sign) in [(2, 1.), (-3, -1.)] {
            let mut meshes = Meshes::default();
            let pair = [patch(15, row, 53), patch(16, row, 53)];
            meshes.refresh(1, 0, &pair, &|_| None);
            let (breaks, _) = front([512., 96. * sign, 53.], sign);
            for point in breaks {
                let shared = meshes
                    .entries
                    .iter()
                    .map(|e| {
                        let v = e
                            .model
                            .model
                            .vertices
                            .iter()
                            .find(|v| v.position == point && v.normal[1] * sign > 0.)
                            .expect("shared front vertex");
                        (v.normal, v.weights)
                    })
                    .collect::<Vec<_>>();
                assert_eq!(shared[0], shared[1]);
            }
            let mut slopes = [false; 2];
            for e in &meshes.entries {
                let extent = if sign < 0. {
                    -e.bounds.min[1]
                } else {
                    e.bounds.max[1]
                };
                assert!((103. ..=110.).contains(&extent));
                for v in &e.model.model.vertices[SAMPLES * SAMPLES..] {
                    if v.position[1] * sign > 96. && (480. ..512.).contains(&v.position[0]) {
                        assert_eq!((v.weights[0], v.weights[3]), (0., 0.));
                        if v.normal[0].abs() > 0.35 {
                            slopes[usize::from(v.normal[0] > 0.)] = true;
                        }
                    }
                }
            }
            assert_eq!(slopes, [true; 2]);
        }
    }

    #[test]
    fn shore_flanks_follow_the_same_breaks_across_rows_and_stay_steep() {
        for (outer, inner, y) in [(2, 1, 64.), (-3, -2, -64.)] {
            let mut meshes = Meshes::default();
            let rows = [patch(15, inner, 53), patch(15, outer, 53)];
            meshes.refresh(1, 0, &rows, &|_| None);
            for (x, sign) in [(480., -1.), (512., 1.)] {
                for point in flank([x, y, 53.], sign) {
                    let normals = meshes
                        .entries
                        .iter()
                        .map(|e| {
                            e.model
                                .model
                                .vertices
                                .iter()
                                .find(|v| v.position == point && v.normal[0] * sign > 0.)
                                .expect("shared flank vertex")
                                .normal
                        })
                        .collect::<Vec<_>>();
                    assert_eq!(normals[0], normals[1]);
                }
                for z in [4., 8., 28., 53., 96.] {
                    for i in -192..=192 {
                        let points = flank([x, i as f32 * 0.5, z], sign);
                        let run = (points[3][0] - x) * sign;
                        assert!((0.0..SIZE).contains(&run));
                        if z == 4. {
                            assert_eq!(run, 0.);
                        }
                        for pair in points.windows(2) {
                            let descent = pair[0][2] - pair[1][2];
                            let out = (pair[1][0] - pair[0][0]) * sign;
                            assert!(out >= 0. && out < descent, "shallow shelf {pair:?}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn shore_culls_each_lateral_extension_only_while_its_neighbour_is_present() {
        for (col, sign, x) in [(14, -1., 480.), (16, 1., 512.)] {
            let mut meshes = Meshes::default();
            let pair = [patch(15, 2, 53), patch(col, 2, 53)];
            let mut lateral = Frustum {
                planes: [[0., 0., 0., 1.]; 6],
            };
            lateral.planes[0] = [sign, 0., 0., -sign * x - 20.];
            for (rev, count) in [(1, 1), (2, 2), (3, 1)] {
                meshes.refresh(rev, 0, &pair[..count], &|_| None);
                let e = &meshes.entries[0];
                assert_eq!((e.visible)(&lateral, [0.; 3]), count == 1);
                let bound = if sign < 0. {
                    e.bounds.min[0]
                } else {
                    e.bounds.max[0]
                };
                assert_eq!(bound, if count == 1 { x + sign * 31. } else { x });
            }
        }
    }

    #[test]
    fn shore_rebuilds_flat_joins_and_culling_on_publish_and_retire() {
        let coast = patch(16, 2, 6);
        let mut centre = patch(16, 1, 6);
        centre.materials[3] = "road".into();
        let west = patch(15, 1, 6);
        let east = patch(17, 1, 6);
        let mut meshes = Meshes::default();
        let below = {
            let mut f = Frustum {
                planes: [[0., 0., 0., 1.]; 6],
            };
            f.planes[0] = [0., 0., -1., -1.];
            f
        };
        let open = [centre, coast, east];
        meshes.refresh(1, 0, &open, &|_| None);
        let old = &meshes.entries[0];
        let first = old.model.clone();
        let stable = meshes.entries[1].model.clone();
        assert_eq!(old.exposed, [true, false, false, false]);
        assert!((old.visible)(&below, [0.; 3]));
        assert!(!(old.visible)(&below, [0., 0., 20.]));
        let mut joined = open.to_vec();
        joined.push(west);
        meshes.refresh(2, 0, &joined, &|_| None);
        let current = &meshes.entries[0];
        assert!(!Arc::ptr_eq(&first, &current.model));
        assert!(Arc::ptr_eq(&stable, &meshes.entries[1].model));
        assert_eq!(current.bounds.min[2], 6.);
        assert!(current.skirt.is_empty());
        assert!(!(current.visible)(&below, [0.; 3]));
        assert_eq!(current.model.model.vertices.len(), SAMPLES * SAMPLES);
        meshes.refresh(3, 0, &open, &|_| None);
        let restored = &meshes.entries[0];
        assert_eq!(restored.model.model.indices, first.model.indices);
        assert!((restored.visible)(&below, [0.; 3]));
        assert_eq!(restored.bounds.min[2], SHOAL_Z - 8.);
    }

    #[test]
    fn shore_leaves_the_wet_crossing_holes_and_unrelated_maps_alone() {
        let mut p = patch(18, 2, -1);
        let mut meshes = Meshes::default();
        meshes.refresh(1, 0, std::slice::from_ref(&p), &|_| None);
        assert!(meshes.entries[0].skirt.is_empty());
        assert_eq!(
            meshes.entries[0].model.model.indices.len(),
            CELLS * CELLS * 6
        );
        let g = Arc::make_mut(&mut p.grid);
        g.z0 = 512;
        g.holes[CELLS - 1] = u64::MAX;
        meshes.refresh(2, 0, std::slice::from_ref(&p), &|_| None);
        assert!(meshes.entries[0].skirt.max[1] < 96.);
        p.id = "hand-painted".into();
        let island = patch(18, 11, 3);
        meshes.refresh(3, 0, &[p, island], &|_| None);
        assert!(meshes.entries.iter().all(|e| e.skirt.is_empty()));
    }
}
