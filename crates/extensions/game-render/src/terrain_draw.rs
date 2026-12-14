//! Live terrain patches in the native renderer (docs/engine/native-render/objects/native-objects.md,
//! "Terrain patches"; docs/engine/sim-collision/terrain-patches.md): once a
//! frame the agent's patch set (`agent::hot::patches::latest`,
//! `world.patch.*`) goes to the bodies stage as one more
//! [`InstanceGroup`], appended to the live instances' in
//! `instance_draw::frame`: one model and one body a patch, one LOD, a part a
//! material (a cell draws the material with the most weight), the two
//! triangles a cell that collision reads (`Grid::triangles`), lit by the
//! level's own lightmap under the patch (`terrain_light`: a light a vertex,
//! blended from the samples at the patch's corners and centre). A hole
//! cell is not drawn. Meshes are built again only when the set's mesh
//! change count, the base map loads or the light samples move; `reveal`
//! moves the body, not the mesh.

use std::sync::{Arc, Mutex};

use agent::hot::patches::{self, Patch};
use native_render::bodies::{Body, BodyModel, InstanceGroup, Set};
use native_render::gpu::Image;
use native_render::instance_models;
use native_render::model::{Model, ModelInput, ModelPartInput, ModelSectionInput, NodeMatrix};
use sim_collision::patches::{CELL, CELLS, SAMPLES};

use crate::instance_draw;
use crate::terrain_light::{self, PatchLight, Samples};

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

/// The surface normal at sample `(c, r)`, from central differences of the
/// patch's own heights (one-sided at its edge).
fn normal(p: &Patch, c: usize, r: usize) -> [f32; 3] {
    let g = &p.grid;
    let (c0, c1) = (c.saturating_sub(1), (c + 1).min(SAMPLES - 1));
    let (r0, r1) = (r.saturating_sub(1), (r + 1).min(SAMPLES - 1));
    let dx = (g.z(c1, r) - g.z(c0, r)) / (CELL * (c1 - c0) as f32);
    let dy = (g.z(c, r1) - g.z(c, r0)) / (CELL * (r1 - r0) as f32);
    let len = (dx * dx + dy * dy + 1.0).sqrt();
    [-dx / len, -dy / len, 1.0 / len]
}

/// The model of one patch: 4,225 shared vertices, a part a material holding
/// the triangles of the cells that draw it. `material_of` turns a material
/// name into the model-local index (the group's list). A patch with every
/// cell a hole has no part.
pub fn mesh(p: &Patch, material_of: &mut dyn FnMut(&str) -> u16) -> ModelInput {
    let g = &p.grid;
    let mut section = ModelSectionInput::default();
    for r in 0..SAMPLES {
        for c in 0..SAMPLES {
            let at = g.corner(c, r);
            section.positions.push(at);
            section.uvs.push([at[0] / UNITS_PER_REPEAT, -at[1] / UNITS_PER_REPEAT]);
            section.normals.push(normal(p, c, r));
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

/// The models of the set as of the mesh change count and the count of the
/// base map loads and light samples.
#[derive(Default)]
pub struct Meshes {
    at: Option<(u64, u64)>,
    materials: Vec<String>,
    entries: Vec<Entry>,
}

impl Meshes {
    /// Builds every patch's model again when `mesh_rev` or `loads` (the
    /// base map loads and the light samples, counted together) moved since
    /// the last call, each material's base map as `image_of` has it (none
    /// draws white) and each patch's light a vertex as `light_of` has it
    /// (`terrain_light::vertex_lights`; empty is lit by the group's light
    /// alone). Says whether it built.
    pub fn refresh(
        &mut self,
        mesh_rev: u64,
        loads: u64,
        all: &[Patch],
        image_of: &dyn Fn(&str) -> Option<Image>,
        light_of: &dyn Fn(&Patch) -> Vec<[u8; 4]>,
    ) -> bool {
        if self.at == Some((mesh_rev, loads)) {
            return false;
        }
        self.at = Some((mesh_rev, loads));
        let mut materials: Vec<String> = Vec::new();
        let mut entries = Vec::new();
        for p in all {
            let input = mesh(p, &mut |name| match materials.iter().position(|m| m == name) {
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
            let used: std::collections::BTreeSet<u16> = model.draws.iter().map(|d| d.material).collect();
            let bases = used
                .into_iter()
                .filter_map(|m| Some((m, image_of(materials.get(usize::from(m))?)?)))
                .collect();
            let parts = native_render::instances::part_boxes(&model);
            // A light a vertex, in the mesh's order: only one a vertex binds.
            let light = Some(light_of(p)).filter(|l| l.len() == model.vertices.len()).unwrap_or_default();
            entries.push(Entry { id: p.id.clone(), model: Arc::new(BodyModel { model, bases, parts, light }) });
        }
        self.materials = materials;
        self.entries = entries;
        true
    }

    /// The group to draw: a body a built patch of `all` (as of the same
    /// change count), lowered by its `reveal`, each vertex's own light
    /// shaped by the light that casts (`terrain_light::lighting`: `to_sun`
    /// at `strength`).
    pub fn group(&self, rev: u64, all: &[Patch], to_sun: Option<[f32; 3]>, strength: f32) -> InstanceGroup {
        let mut set = Set::default();
        for p in all {
            let Some(entry) = self.entries.iter().find(|e| e.id == p.id) else { continue };
            let drop = reveal_drop(p);
            let (mut centre, radius) = sphere(p);
            centre[2] -= drop;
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
        InstanceGroup {
            rev,
            materials: self.materials.clone(),
            set,
            lighting: terrain_light::lighting(to_sun, strength),
            depth_offset: None,
        }
    }
}

static BUILT: Mutex<Option<Meshes>> = Mutex::new(None);
/// The level's light under the patches' points, as the answers leave it.
static LIGHT: Mutex<Option<Samples>> = Mutex::new(None);
/// The group light the patches' report was last made for.
static REPORTED: Mutex<Option<native_render::model_gpu::Lighting>> = Mutex::new(None);

/// Once a frame, from `instance_draw::frame`: says the renderer draws the
/// patches, and returns the group of the set as it is now (none when it
/// holds no drawable patch). The base maps are the instances' path
/// (`instance_draw::request`, `image_of`). Each patch's points are asked
/// for once (`engine::render::ground_light`) and the answers taken; the
/// light each patch draws with goes to `world.patches`
/// (`patches::Consumers::set_lights`) when it changes.
pub fn frame(to_sun: Option<[f32; 3]>, running: Option<&str>) -> Option<InstanceGroup> {
    patches::consumers().set_drawn(true);
    let (mesh_rev, _state_rev, all) = patches::latest();
    if all.is_empty() {
        return None;
    }
    let mut light = LIGHT.lock().unwrap_or_else(|e| e.into_inner());
    let samples = light.get_or_insert_with(Samples::default);
    samples.for_map(running);
    samples.note(&engine::render::ground_light::answers());
    for p in &all {
        let wanted = samples.wanted(p);
        if !wanted.is_empty() {
            engine::render::ground_light::ask(&wanted);
        }
    }
    let strength = terrain_light::live_strength();
    let loads = instance_draw::loads().wrapping_add(samples.rev());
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
    let built = meshes.refresh(mesh_rev, loads, &all, &|m| instance_draw::image_of(m, running), &|p| {
        terrain_light::vertex_lights(p, &PatchLight::of(samples.of(p)), &|m| instance_draw::is_detail(m, running))
    });
    let group = meshes.group(instance_draw::group_rev(mesh_rev, loads), &all, to_sun, strength);
    let mut reported = REPORTED.lock().unwrap_or_else(|e| e.into_inner());
    if built || *reported != Some(group.lighting) {
        *reported = Some(group.lighting);
        patches::consumers()
            .set_lights(all.iter().map(|p| (p.id.clone(), PatchLight::of(samples.of(p)).report(&group.lighting))));
    }
    (!group.set.bodies.is_empty()).then_some(group)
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
    fn the_mesh_is_built_again_only_when_the_mesh_count_or_the_loads_move() {
        let mut m = Meshes::default();
        let all = [flat()];
        let none = |_: &str| None;
        let unlit = |_: &Patch| Vec::new();
        assert!(m.refresh(1, 0, &all, &none, &unlit));
        let first = m.entries[0].model.clone();
        assert!(!m.refresh(1, 0, &all, &none, &unlit), "the same counts build nothing");
        assert!(Arc::ptr_eq(&first, &m.entries[0].model));
        assert!(m.refresh(2, 0, &all, &none, &unlit));
        assert!(!Arc::ptr_eq(&first, &m.entries[0].model));
        assert!(m.refresh(2, 1, &all, &none, &unlit), "a base map load or a light sample builds again");
    }

    #[test]
    fn a_patch_model_carries_the_light_of_its_samples_a_vertex() {
        use engine::render::ground_light::GroundSample;
        let p = flat();
        let lit = PatchLight::of([Some(GroundSample { normal: [0.0, 0.0, 1.0], albedo: [0.5; 3], light: [0.25, 0.5, 0.75] }); 5]);
        let mut m = Meshes::default();
        m.refresh(1, 0, std::slice::from_ref(&p), &|_| None, &|p| terrain_light::vertex_lights(p, &lit, &|_| false));
        let model = &m.entries[0].model;
        assert_eq!(model.light.len(), model.model.vertices.len(), "one a vertex, in the mesh's order");
        assert!(model.light.iter().all(|l| *l == [64, 128, 191, 255]), "twice the lightmap texel, at half range");
        // A stream that is not one a vertex is not bound: the group's light alone.
        m.refresh(2, 0, std::slice::from_ref(&p), &|_| None, &|_| vec![[0; 4]; 3]);
        assert!(m.entries[0].model.light.is_empty());
        // Level ground under the group's light draws the sample whole.
        let group = m.group(1, std::slice::from_ref(&p), Some([0.6, 0.0, 0.8]), 1.0);
        let drawn = native_render::model_gpu::lit(&group.lighting, [0.0, 0.0, 1.0], Some(lit.own(0.5, 0.5, false)));
        assert!(drawn.iter().zip([0.5, 1.0, 1.5]).all(|(a, b)| (a - b).abs() < 1e-5), "{drawn:?}");
    }

    #[test]
    fn reveal_moves_the_body_and_not_the_model() {
        let mut m = Meshes::default();
        let mut p = flat();
        m.refresh(1, 0, std::slice::from_ref(&p), &|_| None, &|_| Vec::new());
        let full = m.group(1, std::slice::from_ref(&p), Some([0.0, 0.0, 1.0]), 1.0);
        assert_eq!(full.set.bodies[0].position, [0.0; 3]);
        assert_eq!(full.depth_offset, None, "terrain takes no depth offset");
        assert_eq!(full.lighting.direction, [0.0, 0.0, 1.0], "shaped by the sun");
        assert_eq!(full.lighting.ambient[0] + full.lighting.diffuse, 1.0, "level ground draws its own light whole");
        p.reveal = 0.5;
        let half = m.group(1, std::slice::from_ref(&p), None, 1.0);
        assert_eq!(half.set.bodies[0].position, [0.0, 0.0, -0.5 * HIDDEN_MARGIN]);
        assert!(Arc::ptr_eq(&full.set.models[0], &half.set.models[0]));
    }
}
