//! An island can see the underside of the mainland heightfield, including
//! other slots along the horizon. Close the exposed cuts in the draw only.
//! The collision grid, shore crossing and the patch's index prefix stay intact.
use super::{Aabb, CELLS, Grid, ModelSectionInput, Patch, UNITS_PER_REPEAT, instance_draw};
use agent_proto::hot::{BEACH_SAND, COAST_BOUNDS, SEA_LEVEL, SHOAL_Z};
use sim_collision::patches::SIZE;

/// The ocean extends past the slot that selected it. Read both banks
/// independently, excluding offshore tiles and ordinary painted terrain.
pub(super) fn banks(all: &[Patch]) -> [bool; 2] {
    let mut banks = [false; 2];
    let extent = (COAST_BOUNDS[3] / SIZE) as i32;
    for p in all {
        let row = p.grid.at[1];
        if (row == -extent || row == extent - 1)
            && instance_draw::incursion_ground(&p.id).is_some()
            && p.materials.iter().any(|m| m == BEACH_SAND)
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

/// Duplicate the rim so the vertical face has its own normals, UVs and
/// stone blend. The regular lattice remains first for light interpolation.
pub(super) fn append(p: &Patch, exposed: [bool; 4], section: &mut ModelSectionInput) -> Aabb {
    let mut bounds = Aabb::EMPTY;
    let Some(part) = section.parts.first_mut() else {
        return bounds;
    };
    let g = &p.grid;
    // The generated ground palette is grass, rock, cliff and a surface
    // finish. Never stretch the road or the painted sand down the cut.
    let mut stone = [0.; 4];
    let mut cliff = [0.; 4];
    let last = p.materials.len().saturating_sub(1);
    stone[1.min(last)] = 1.;
    cliff[2.min(last)] = 1.;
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
        let mut pair = |[x, y, z]: [f32; 3]| {
            let first = section.positions.len() as u16;
            let u = if edge < 2 { y } else { x };
            for (height, weights) in [(z, cliff), ((SHOAL_Z - 8.).min(z - 0.5), stone)] {
                let position = [x, y, height];
                bounds.add(position);
                section.positions.push(position);
                section.normals.push(normal);
                section
                    .uvs
                    .push([u / UNITS_PER_REPEAT, -height / UNITS_PER_REPEAT]);
                section.node_indices.push([0; 4]);
                section.node_weights.push(weights);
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
            let start = last.unwrap_or_else(|| pair(a));
            let end = pair(b);
            part.triangles
                .extend([[start, end, start + 1], [end, end + 1, start + 1]]);
            last = Some(end);
        }
    }
    bounds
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
            weights: None,
            solid: true,
            reveal: 1.,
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
            assert_eq!(model.indices.len() - prefix.len(), 3 * CELLS * 6);
            assert_eq!(entry.bounds.min[2], SHOAL_Z - 8.);
            assert_eq!(model.bounds, Some(entry.bounds));
            assert_eq!(source.bounds().unwrap().0[2], 53.);
            assert!(
                model
                    .vertices
                    .iter()
                    .any(|v| v.position == [480., 96. * sign, 53.]
                        && v.normal == [0., sign, 0.]
                        && v.weights == [0., 0., 1., 0.])
            );
            for tri in model.indices[prefix.len()..].chunks_exact(3) {
                let v = |i: usize| &model.vertices[tri[i] as usize];
                let [x, y, z] = v(0).position;
                let [a, b, c] = v(1).position;
                let [d, e, f] = v(2).position;
                let [nx, ny, nz] = v(0).normal;
                assert_eq!(nz, 0.);
                assert!(ny == 0. || ny == sign);
                assert!(
                    nx * ((b - y) * (f - z) - (c - z) * (e - y))
                        + ny * ((c - z) * (d - x) - (a - x) * (f - z))
                        > 0.
                );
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
