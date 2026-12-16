//! Live terrain patches in the native renderer (docs/engine/native-render/objects/native-objects.md,
//! "Terrain patches"; docs/engine/sim-collision/terrain-patches.md): once a
//! frame the agent's patch set (`agent::hot::patches::latest`,
//! `world.patch.*`) goes to the bodies stage as one more
//! [`InstanceGroup`], appended to the live instances' in
//! `instance_draw::frame`: one model and one body a patch, one LOD, a part a
//! material (a cell draws the material with the most weight), the two
//! triangles a cell that collision reads (`Grid::triangles`), lit by the
//! sun and the sky at each vertex's baked shares (`built_light`). A hole
//! cell is not drawn. Meshes are built again only when the set's mesh
//! change count or the base map loads move; `reveal` moves the body, not
//! the mesh, and a bake moves a model's light alone.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use agent::hot::patches::{self, Patch};
use native_render::bodies::{Body, BodyModel, InstanceGroup, Set};
use native_render::model_gpu::Lighting;
use sim_collision::patches::Grid;
use native_render::gpu::Image;
use native_render::instance_models;
use native_render::model::{Model, ModelInput, ModelPartInput, ModelSectionInput, NodeMatrix};
use sim_collision::patches::{CELL, CELLS, SAMPLES};

use crate::built_light::{Item, Key};
use crate::instance_draw;

/// World units a material's base map repeats over: the structure's and the
/// live instances' tile, so a patch's ground lines up with them.
pub const UNITS_PER_REPEAT: f32 = instance_models::UNITS_PER_REPEAT;

/// A patch at `reveal` 0 is lowered by its own height range plus this, in
/// world units.
pub const HIDDEN_MARGIN: f32 = 0.5;

/// The vertex of sample `(c, r)`: `r * 65 + c`.
fn vertex(c: usize, r: usize) -> u16 {
    (r * SAMPLES + c) as u16
}

/// Central differences across shared edges give adjoining patches the
/// same texture blend and light normal. Keep the one-sided slope at a
/// cliff edge where the opposite grid is missing or at another height.
fn normal(g: &Grid, adjacent: &[Option<&Grid>; 4], c: usize, r: usize) -> [f32; 3] {
    let slope = |i: usize, axis: usize| {
        let height = |grid: &Grid, j| if axis == 0 { grid.z(j, r) } else { grid.z(c, j) };
        match i {
            0 => match adjacent[axis] {
                Some(a) if height(a, CELLS) == height(g, 0) => (height(g, 1) - height(a, CELLS - 1)) / (2.0 * CELL),
                _ => (height(g, 1) - height(g, 0)) / CELL,
            },
            CELLS => match adjacent[axis + 1] {
                Some(a) if height(a, 0) == height(g, CELLS) => (height(a, 1) - height(g, CELLS - 1)) / (2.0 * CELL),
                _ => (height(g, CELLS) - height(g, CELLS - 1)) / CELL,
            },
            _ => (height(g, i + 1) - height(g, i - 1)) / (2.0 * CELL),
        }
    };
    let dx = slope(c, 0);
    let dy = slope(r, 2);
    let len = (dx * dx + dy * dy + 1.0).sqrt();
    [-dx / len, -dy / len, 1.0 / len]
}

/// The model of one patch: 4,225 shared vertices, a part a material holding
/// the triangles of the cells that draw it. `material_of` turns a material
/// name into the model-local index (the group's list). A patch with every
/// cell a hole has no part.
#[cfg(test)]
pub fn mesh(p: &Patch, material_of: &mut dyn FnMut(&str) -> u16) -> ModelInput {
    mesh_with_edges(p, &[None; 4], material_of)
}

fn mesh_with_edges(p: &Patch, adjacent: &[Option<&Grid>; 4], material_of: &mut dyn FnMut(&str) -> u16) -> ModelInput {
    let g = &p.grid;
    let mut section = ModelSectionInput::default();
    for r in 0..SAMPLES {
        for c in 0..SAMPLES {
            let at = g.corner(c, r);
            section.positions.push(at);
            section.uvs.push([at[0] / UNITS_PER_REPEAT, -at[1] / UNITS_PER_REPEAT]);
            section.normals.push(normal(g, adjacent, c, r));
        }
    }
    let kinds = p.materials.len().clamp(1, 4);
    let mut triangles: Vec<Vec<[u16; 3]>> = vec![Vec::new(); kinds];
    for r in 0..CELLS {
        for c in 0..CELLS {
            if g.hole(c, r) {
                continue;
            }
            let k = p.cell_material(c, r).min(kinds - 1);
            let (i00, i10, i11, i01) = (vertex(c, r), vertex(c + 1, r), vertex(c + 1, r + 1), vertex(c, r + 1));
            triangles[k].push([i00, i10, i11]);
            triangles[k].push([i00, i11, i01]);
        }
    }
    for (k, triangles) in triangles.into_iter().enumerate() {
        if triangles.is_empty() {
            continue;
        }
        let name = p.materials.get(k).map(String::as_str).unwrap_or("dev");
        section.parts.push(ModelPartInput { material: material_of(name), transparent: false, triangles });
    }
    ModelInput { inverse_binds: vec![NodeMatrix::IDENTITY], sections: vec![section] }
}

/// A sphere around the patch's box.
fn sphere(p: &Patch) -> ([f32; 3], f32) {
    let (lo, hi) = p.grid.bounds();
    let c: [f32; 3] = std::array::from_fn(|k| (lo[k] + hi[k]) / 2.0);
    let d: [f32; 3] = std::array::from_fn(|k| hi[k] - c[k]);
    (c, (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt())
}

/// How far `reveal` lowers a patch, in world units: nothing at 1, the patch's
/// own height range and [`HIDDEN_MARGIN`] at 0.
pub fn reveal_drop(p: &Patch) -> f32 {
    let (lo, hi) = p.grid.bounds();
    (1.0 - p.reveal.clamp(0.0, 1.0)) * (hi[2] - lo[2] + HIDDEN_MARGIN)
}

/// One patch's built model.
struct Entry {
    id: String,
    model: Arc<BodyModel>,
}

// Both triangles of a cell start at i00. The shader reads the channel
// flat from this first vertex, so a paving slab sharing the other three
// corners with grass still keeps its exact UVs.
type SurfaceSpan = (usize, std::ops::Range<usize>, u8);

fn ground_spans(spans: &mut Vec<SurfaceSpan>, index: usize, model: &Model, materials: &[String]) {
    for draw in &model.draws {
        match materials[usize::from(draw.material)].as_str() {
            r"shad:scenarios\shaders\multi\halo\coagulation\coag_ground"
            | r"shad:scenarios\shaders\multi\halo\coagulation\coag_rocks"
            | "starter/covenant_rock" => {}
            _ => continue,
        }
        let start = draw.first_index as usize;
        for cell in model.indices[start..start + draw.index_count as usize].chunks_exact(6) {
            debug_assert_eq!(cell[0], cell[3]);
            let first = cell[0] as usize;
            if let Some((i, range, _)) = spans.last_mut()
                && *i == index
                && range.end == first
            {
                range.end += 1;
            } else {
                spans.push((index, first..first + 1, 11));
            }
        }
    }
}

/// The models of the set as of the mesh change count and the base map
/// loads' count.
#[derive(Default)]
pub struct Meshes {
    at: Option<(u64, u64)>,
    materials: Vec<String>,
    entries: Vec<Entry>,
    ground: Arc<[SurfaceSpan]>,
}

impl Meshes {
    /// Builds every patch's model again when `mesh_rev` or `loads` moved
    /// since the last call, each material's base map as `image_of` has it
    /// (none draws white). Says whether it built.
    pub fn refresh(&mut self, mesh_rev: u64, loads: u64, all: &[Patch], image_of: &dyn Fn(&str) -> Option<Image>) -> bool {
        if self.at == Some((mesh_rev, loads)) {
            return false;
        }
        self.at = Some((mesh_rev, loads));
        let mut materials: Vec<String> = Vec::new();
        let mut entries = Vec::new();
        let mut ground = Vec::new();
        let grids: HashMap<_, _> = all.iter().map(|p| (p.grid.at, p.grid.as_ref())).collect();
        for p in all {
            let [x, y] = p.grid.at;
            let adjacent = [[-1, 0], [1, 0], [0, -1], [0, 1]].map(|[dx, dy]| {
                grids.get(&[x.checked_add(dx)?, y.checked_add(dy)?]).copied()
            });
            let input = mesh_with_edges(p, &adjacent, &mut |name| match materials.iter().position(|m| m == name) {
                Some(i) => i as u16,
                None => {
                    materials.push(name.to_owned());
                    (materials.len() - 1) as u16
                }
            });
            if input.sections[0].parts.is_empty() {
                continue;
            }
            let model = Model::build(&input);
            if instance_draw::incursion_ground(&p.id).is_some() {
                ground_spans(&mut ground, entries.len(), &model, &materials);
            }
            let used: std::collections::BTreeSet<u16> = model.draws.iter().map(|d| d.material).collect();
            let bases = used
                .into_iter()
                .filter_map(|m| Some((m, image_of(materials.get(usize::from(m))?)?)))
                .collect();
            let parts = native_render::instances::part_boxes(&model);
            entries.push(Entry { id: p.id.clone(), model: Arc::new(BodyModel { model, bases, parts }) });
        }
        self.materials = materials;
        self.entries = entries;
        self.ground = ground.into();
        true
    }

    /// The group to draw: a body a built patch of `all` (as of the same
    /// change count), lowered by its `reveal`, with what `built_light`
    /// lights each of its models by, in the models' order. The caller
    /// gives the group its built light and its lights a vertex; until then
    /// it is lit by the model path's default towards `to_light`.
    pub fn group(&self, rev: u64, all: &[Patch], to_light: [f32; 3]) -> (InstanceGroup, Vec<Item>) {
        let mut set = Set::default();
        let mut items = Vec::new();
        for p in all {
            let Some(entry) = self.entries.iter().find(|e| e.id == p.id) else { continue };
            let drop = reveal_drop(p);
            let (mut centre, radius) = sphere(p);
            centre[2] -= drop;
            let (lo, hi) = p.grid.bounds();
            items.push(Item { key: Key::Patch(p.id.clone()), model: entry.model.clone(), lattice: Some(SAMPLES), lo, hi });
            set.models.push(entry.model.clone());
            set.bodies.push(Body {
                model: set.models.len() - 1,
                position: [0.0, 0.0, -drop],
                yaw: 0.0,
                pitch: 0.0,
                highlight: [0; 4],
                sphere: (centre, radius),
            });
        }
        let group = InstanceGroup {
            rev,
            materials: self.materials.clone(),
            set,
            lighting: Lighting { direction: to_light, ..Lighting::DEFAULT },
            terrain_frequency: Some(1.0 / UNITS_PER_REPEAT),
            built: None,
            lights: Vec::new(),
            lamp: None,
            formation: Default::default(),
            depth_offset: None,
        };
        (group, items)
    }
}

static BUILT: Mutex<Option<Meshes>> = Mutex::new(None);

/// Once a frame, from `instance_draw::frame`: says the renderer draws the
/// patches, and returns the group of the set as it is now (none when it
/// holds no drawable patch). The base maps are the instances' path
/// (`instance_draw::request`, `image_of`). With the group come what
/// `built_light` lights its models by, in their order, and every patch's
/// grid by id (drawn or not: each shades the others).
pub fn frame(to_light: [f32; 3], running: Option<&str>, instances: &[agent::hot::instances::Instance]) -> (Option<InstanceGroup>, Vec<Item>, HashMap<String, Arc<Grid>>, crate::native_water_authored::inlets::Mask) {
    patches::consumers().set_drawn(true);
    let (mesh_rev, _state_rev, all) = patches::latest();
    if all.is_empty() {
        return (None, Vec::new(), HashMap::new(), 0);
    }
    let grids = all.iter().map(|p| (p.id.clone(), Arc::clone(&p.grid))).collect();
    let loads = instance_draw::loads();
    let mut held = BUILT.lock().unwrap_or_else(|e| e.into_inner());
    let meshes = held.get_or_insert_with(Meshes::default);
    if meshes.at != Some((mesh_rev, loads)) {
        let mut names: Vec<String> = Vec::new();
        for m in all.iter().flat_map(|p| p.materials.iter()) {
            if !names.contains(m) {
                names.push(m.clone());
            }
        }
        instance_draw::request(&names, running);
    }
    meshes.refresh(mesh_rev, loads, &all, &|m| instance_draw::image_of(m, running));
    let (mut group, items) = meshes.group(instance_draw::group_rev(mesh_rev, loads), &all, to_light);
    if group.set.bodies.is_empty() {
        return (None, Vec::new(), grids, 0);
    }
    let mut inlets = 0;
    if agent::hot::region::is_incursion(running) {
        group.formation.spans = Arc::clone(&meshes.ground);
        inlets = crate::native_water_authored::inlets::active(instances, &all);
    }
    (Some(group), items, grids, inlets)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_collision::patches::Grid;

    fn patch(heights: Vec<u16>, holes: [u64; 64]) -> Patch {
        Patch {
            id: "p".into(),
            grid: Arc::new(Grid::new([0, 0], 0, heights, holes).unwrap()),
            materials: vec!["a".into(), "b".into()],
            weights: None,
            solid: true,
            reveal: 1.0,
        }
    }

    fn flat() -> Patch {
        patch(vec![0; SAMPLES * SAMPLES], [0; 64])
    }

    fn built(p: &Patch) -> (ModelInput, Model) {
        let input = mesh(p, &mut |name| u16::from(name == "b"));
        let model = Model::build(&input);
        (input, model)
    }

    #[test]
    fn a_flat_patch_is_8192_triangles_facing_up() {
        let (input, model) = built(&flat());
        let s = &input.sections[0];
        assert_eq!(s.positions.len(), SAMPLES * SAMPLES);
        assert_eq!(s.parts.iter().map(|p| p.triangles.len()).sum::<usize>(), 64 * 64 * 2);
        assert_eq!(model.indices.len(), 64 * 64 * 2 * 3);
        assert!(s.normals.iter().all(|n| (n[2] - 1.0).abs() < 1e-6 && n[0] == 0.0 && n[1] == 0.0));
        assert_eq!(s.uvs[1], [0.5 / UNITS_PER_REPEAT, 0.0], "world x over the tile, y flipped");
    }

    #[test]
    fn shared_cliff_edges_agree_on_projection_and_step_edges_remain_separate() {
        let mut west = flat();
        let mut east = flat();
        east.id = "east".into();
        // The west slope meets a flat eastern ledge at height one.
        let heights = (0..SAMPLES * SAMPLES).map(|i| if i % SAMPLES == CELLS { 512 } else { 0 }).collect();
        west.grid = Arc::new(Grid::new([0, 0], 0, heights, [0; 64]).unwrap());
        east.grid = Arc::new(Grid::new([1, 0], 512, vec![0; SAMPLES * SAMPLES], [0; 64]).unwrap());
        let mut meshes = Meshes::default();
        meshes.refresh(1, 0, &[west.clone(), east.clone()], &|_| None);
        let a = &meshes.entries[0].model.model.vertices[usize::from(vertex(CELLS, 12))];
        let b = &meshes.entries[1].model.model.vertices[usize::from(vertex(0, 12))];
        assert_eq!(a.position, b.position);
        assert_eq!(a.uv, b.uv);
        assert_eq!(a.normal, b.normal);
        assert!(a.normal[0] < -0.7);
        Arc::make_mut(&mut east.grid).z0 += 512;
        meshes.refresh(2, 0, &[west, east], &|_| None);
        let b = &meshes.entries[1].model.model.vertices[usize::from(vertex(0, 12))];
        assert_eq!(b.normal, [0.0, 0.0, 1.0]);
    }

    #[test]
    fn a_hole_cell_emits_no_triangles() {
        let mut holes = [0u64; 64];
        holes[3] = 1 << 5;
        let (input, _) = built(&patch(vec![0; SAMPLES * SAMPLES], holes));
        let tris = &input.sections[0].parts[0].triangles;
        assert_eq!(tris.len(), 64 * 64 * 2 - 2);
        let cell = [vertex(5, 3), vertex(6, 3), vertex(6, 4), vertex(5, 4)];
        assert!(!tris.iter().any(|t| t.iter().all(|i| cell.contains(i))), "no triangle lies in the hole");
        let all = patch(vec![0; SAMPLES * SAMPLES], [u64::MAX; 64]);
        assert!(mesh(&all, &mut |_| 0).sections[0].parts.is_empty(), "an all-hole patch has no part");
    }

    #[test]
    fn a_raised_sample_moves_its_vertex_and_tilts_the_normals_round_it() {
        let before = built(&flat()).0;
        let mut heights = vec![0u16; SAMPLES * SAMPLES];
        heights[10 * SAMPLES + 20] = 512;
        let after = built(&patch(heights, [0; 64])).0;
        let (a, b) = (&before.sections[0], &after.sections[0]);
        let moved: Vec<usize> = (0..a.positions.len()).filter(|&i| a.positions[i] != b.positions[i]).collect();
        assert_eq!(moved, [10 * SAMPLES + 20]);
        assert_eq!(b.positions[10 * SAMPLES + 20][2], 1.0);
        let tilted: Vec<usize> = (0..a.normals.len()).filter(|&i| a.normals[i] != b.normals[i]).collect();
        let mut want = vec![10 * SAMPLES + 19, 10 * SAMPLES + 21, 9 * SAMPLES + 20, 11 * SAMPLES + 20];
        want.sort();
        assert_eq!(tilted, want, "central differences: the four neighbours, not the sample itself");
        assert!(b.normals[10 * SAMPLES + 21][0] > 0.0 && b.normals[10 * SAMPLES + 19][0] < 0.0, "away from the bump");
        assert!(b.normals[11 * SAMPLES + 20][1] > 0.0 && b.normals[9 * SAMPLES + 20][1] < 0.0);
    }

    #[test]
    fn a_cells_triangles_are_the_ones_collision_reads() {
        let mut heights = vec![0u16; SAMPLES * SAMPLES];
        for (i, h) in heights.iter_mut().enumerate() {
            *h = ((i * 37) % 200) as u16;
        }
        let p = patch(heights, [0; 64]);
        let (input, _) = built(&p);
        let s = &input.sections[0];
        let tris = &s.parts[0].triangles;
        for r in 0..CELLS {
            for c in 0..CELLS {
                let want = p.grid.triangles(c, r);
                for t in 0..2 {
                    let got = tris[(r * CELLS + c) * 2 + t].map(|i| s.positions[usize::from(i)]);
                    assert_eq!(got, want[t], "cell ({c}, {r}) triangle {t}");
                }
            }
        }
    }

    #[test]
    fn cells_split_by_material_make_one_index_range_a_material() {
        let mut p = flat();
        let mut w = vec![0u8; CELLS * CELLS * 4];
        for r in 0..CELLS {
            for c in 0..CELLS {
                w[(r * CELLS + c) * 4 + usize::from(c >= 32)] = 255;
            }
        }
        p.weights = Some(Arc::new(w));
        let (_, model) = built(&p);
        let by: Vec<_> = model.draws.iter().map(|d| (d.material, d.index_count)).collect();
        assert_eq!(by, [(0, 32 * 64 * 6), (1, 32 * 64 * 6)]);
    }

    #[test]
    fn natural_ground_tags_both_triangles_without_spilling_into_shared_paving() {
        let mut p = flat();
        p.id = "live.0.ground.-1.0".into();
        p.materials = vec![
            r"shad:scenarios\shaders\multi\halo\coagulation\coag_ground".into(),
            r"shad:scenarios\shaders\multi\halo\coagulation\coag_rocks".into(),
            "starter/covenant_rock".into(),
            "starter/forerunner_floor".into(),
        ];
        let mut w = vec![0u8; CELLS * CELLS * 4];
        for (i, cell) in w.chunks_exact_mut(4).enumerate() {
            cell[i % 4] = 255;
        }
        p.weights = Some(Arc::new(w));
        let mut other = p.clone();
        other.id = "hand-painted".into();
        let mut meshes = Meshes::default();
        meshes.refresh(1, 0, &[p, other], &|_| None);
        let mut tags = vec![0; SAMPLES * SAMPLES];
        for (index, range, channel) in meshes.ground.iter() {
            assert_eq!(*index, 0);
            tags[range.clone()].fill(*channel);
        }
        let model = &meshes.entries[0].model.model;
        for draw in &model.draws {
            let first = draw.first_index as usize;
            let paving = meshes.materials[usize::from(draw.material)] == "starter/forerunner_floor";
            for triangle in model.indices[first..first + draw.index_count as usize].chunks_exact(3) {
                assert_eq!(tags[triangle[0] as usize], if paving { 0 } else { 11 });
            }
        }
        assert_eq!(tags.iter().filter(|&&c| c == 11).count(), CELLS * CELLS * 3 / 4);
    }

    #[test]
    fn the_mesh_is_built_again_only_when_the_mesh_count_or_the_loads_move() {
        let mut m = Meshes::default();
        let all = [flat()];
        let none = |_: &str| None;
        assert!(m.refresh(1, 0, &all, &none));
        let first = m.entries[0].model.clone();
        assert!(!m.refresh(1, 0, &all, &none), "the same counts build nothing");
        assert!(Arc::ptr_eq(&first, &m.entries[0].model));
        assert!(m.refresh(2, 0, &all, &none));
        assert!(!Arc::ptr_eq(&first, &m.entries[0].model));
        assert!(m.refresh(2, 1, &all, &none), "a base map load builds again");
    }

    #[test]
    fn reveal_moves_the_body_and_not_the_model() {
        let mut m = Meshes::default();
        let mut p = flat();
        m.refresh(1, 0, std::slice::from_ref(&p), &|_| None);
        let (full, items) = m.group(1, std::slice::from_ref(&p), [0.0, 0.0, 1.0]);
        assert_eq!(full.set.bodies[0].position, [0.0; 3]);
        assert_eq!(full.depth_offset, None, "terrain takes no depth offset");
        assert_eq!(full.terrain_frequency, Some(1.0 / UNITS_PER_REPEAT));
        assert_eq!(full.lighting.direction, [0.0, 0.0, 1.0], "towards the light that casts");
        // One thing to light a model, in the models' order: the patch by
        // its id, its vertices a 65 by 65 grid, its box the grid's.
        assert_eq!(items.len(), 1);
        assert_eq!((items[0].key.clone(), items[0].lattice), (Key::Patch("p".into()), Some(SAMPLES)));
        assert!(Arc::ptr_eq(&items[0].model, &full.set.models[0]));
        assert_eq!((items[0].lo, items[0].hi), p.grid.bounds());
        assert_eq!(items[0].model.model.vertices.len(), SAMPLES * SAMPLES);
        assert!(full.built.is_none() && full.lights.is_empty(), "the frame gives the light");
        p.reveal = 0.5;
        let (half, _) = m.group(1, std::slice::from_ref(&p), [0.0, 0.0, 1.0]);
        assert_eq!(half.set.bodies[0].position, [0.0, 0.0, -0.5 * HIDDEN_MARGIN]);
        assert!(Arc::ptr_eq(&full.set.models[0], &half.set.models[0]));
    }
}
