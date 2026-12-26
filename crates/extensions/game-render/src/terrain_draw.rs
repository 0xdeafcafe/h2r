//! Generated ground in the native world pass. Each patch supplies one
//! indexed section shared with collision. Replacing topology leaves all
//! unaffected sections resident, including their GPU light streams.
//! See docs/engine/native-render/objects/native-objects-programs.md.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use agent::hot::patches::{self, Patch};
use blockout_build::ground::{PREFIX, TILE};
use native_render::bodies::{Body, BodyModel, InstanceGroup, SectionVisibility, Set};
use native_render::level_world::sky_view::Occluders;
use native_render::model_gpu::Lighting;
use sim_collision::patches::{Grid, Section};
use native_render::world::Aabb;
use native_render::gpu::Image;
use native_render::instance_models;
use native_render::model::{Model, ModelInput, ModelPartInput, ModelSectionInput, NodeMatrix};
use sim_collision::patches::{CELL, CELLS, SAMPLES};

use crate::built_light::{Item, Key, Skirt};
use crate::instance_draw;

mod blend;
mod shore;

/// World units a material's base map repeats over: the structure's and the
/// live instances' tile, so a patch's ground lines up with them.
pub const UNITS_PER_REPEAT: f32 = instance_models::UNITS_PER_REPEAT;

/// The world units every material of `all` repeats over. One number serves
/// all of a set's materials. As soon as one is a level's own ground it is that
/// ground's square ([`TILE`]), in which each picture has the size it has on
/// its level; any other material is repeated to fill one ([`Meshes::sized`]).
fn units_per_repeat(all: &[Patch]) -> f32 {
    let ground = all.iter().flat_map(|p| &p.materials).any(|m| m.starts_with(PREFIX));
    if ground { TILE } else { UNITS_PER_REPEAT }
}

/// A patch at `reveal` 0 is lowered by its own height range plus this, in
/// world units.
pub const HIDDEN_MARGIN: f32 = 0.5;

/// The vertex of sample `(c, r)`: `r * 65 + c`.
#[cfg(test)]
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

/// One rigid indexed draw, in the same order as the collision surface.
#[cfg(test)]
pub fn mesh(p: &Patch, material_of: &mut dyn FnMut(&str) -> u16) -> ModelInput {
    mesh_with_edges(p, &p.grid.section(), &[None; 4], &blend::weights(p, &HashMap::new()),
        material_of(p.materials.first().map_or("dev", String::as_str)), UNITS_PER_REPEAT)
}

fn mesh_with_edges(p: &Patch, source: &Section, adjacent: &[Option<&Grid>; 4], paint: &[[u8; 4]], material: u16, repeat: f32) -> ModelInput {
    let g = &p.grid;
    let mut section = ModelSectionInput::default();
    for r in 0..SAMPLES {
        for c in 0..SAMPLES {
            let at = source.positions()[r * SAMPLES + c];
            section.positions.push(at);
            section.uvs.push([at[0] / repeat, -at[1] / repeat]);
            section.normals.push(normal(g, adjacent, c, r));
        }
    }
    // Terrain has one identity bone. Its four weights are the paint
    // channels, independent of the light, reveal and shadow streams.
    section.node_indices = vec![[0; 4]; paint.len()];
    section.node_weights = paint.iter().map(|w| w.map(|n| f32::from(n) / 255.)).collect();
    if !source.triangles().is_empty() {
        section.parts.push(ModelPartInput { material, transparent: false, triangles: source.triangles().to_vec() });
    }
    ModelInput { inverse_binds: vec![NodeMatrix::IDENTITY], sections: vec![section] }
}

/// A sphere around the patch's box.
fn sphere(Aabb { min: lo, max: hi }: Aabb) -> ([f32; 3], f32) {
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

// Only a matching border's one sample beyond the seam affects normals.
// Comparing the actual normals keeps an interior edit local to its section.
type Border = [[[f32; 3]; SAMPLES]; 4];

fn border(g: &Grid, adjacent: &[Option<&Grid>; 4]) -> Border {
    std::array::from_fn(|edge| std::array::from_fn(|i| {
        let (c, r) = [(0, i), (CELLS, i), (i, 0), (i, CELLS)][edge];
        normal(g, adjacent, c, r)
    }))
}

struct Entry {
    patch: Patch,
    paint: Vec<[u8; 4]>,
    border: Border,
    exposed: [bool; 4],
    skirt: Aabb,
    occluders: Option<Arc<Occluders>>,
    model: Arc<BodyModel>,
    bounds: Aabb,
    visible: SectionVisibility,
}

fn visibility(section: Arc<Section>, skirt: Aabb) -> SectionVisibility {
    Arc::new(move |frustum, offset| {
        let visible = |min: [f32; 3], max: [f32; 3]| frustum.may_see(&Aabb {
            min: std::array::from_fn(|i| min[i] + offset[i]),
            max: std::array::from_fn(|i| max[i] + offset[i]),
        });
        (!skirt.is_empty() && visible(skirt.min, skirt.max)) || section.any_visible(visible)
    })
}

impl Entry {
    fn matches(&self, p: &Patch, edge: &Border, exposed: [bool; 4], images: &[Option<Image>]) -> bool {
        self.patch.grid == p.grid && self.patch.weights == p.weights
            && self.patch.materials == p.materials && self.border == *edge && self.exposed == exposed
            && self.model.terrain_layers.iter().all(|&id| {
                let i = usize::from(id);
                let old = self.model.bases.iter().find(|(m, _)| *m == id);
                match (old, images.get(i)) {
                    (Some((_, a)), Some(Some(b))) => std::ptr::eq(&**a, &**b),
                    (None, Some(None)) => true,
                    _ => false,
                }
            })
    }
}

// Reuse vacated palette slots without renumbering a resident section.
fn palette(mut names: Vec<String>, all: &[Patch]) -> Vec<String> {
    let want: HashSet<_> = all.iter().flat_map(|p| p.materials.iter().map(String::as_str)
        .chain(p.materials.is_empty().then_some("dev"))).collect();
    for name in &mut names {
        if !want.contains(name.as_str()) { name.clear(); }
    }
    for p in all {
        for name in p.materials.iter().map(String::as_str).chain(p.materials.is_empty().then_some("dev")) {
            if names.iter().any(|n| n == name) { continue; }
            if let Some(slot) = names.iter_mut().find(|n| n.is_empty()) {
                *slot = name.to_owned();
            } else {
                names.push(name.to_owned());
            }
        }
    }
    while names.last().is_some_and(String::is_empty) { names.pop(); }
    names
}

fn natural_mask(p: &Patch) -> u8 {
    if instance_draw::incursion_ground(&p.id).is_none() {
        return 0;
    }
    // Two four-bit masks in the terrain highlight byte. The upper one
    // follows the sand material even when a patch reorders its layers.
    p.materials.iter().take(4).enumerate().fold(0, |mask, (i, name)| {
        let varied = u8::from(instance_draw::natural_surface(name));
        let sand = u8::from(name == agent_proto::hot::BEACH_SAND);
        mask | ((varied | (sand << 4)) << i)
    })
}

fn ground_params(p: &Patch, water: crate::native_water_authored::inlets::Mask) -> [u8; 4] {
    let mask = natural_mask(p);
    // Green carries the sheet height in eighths of a world unit, biased
    // by 128. Zero means dry. Alpha stays zero to disable selection tint.
    let level = if mask & 0xf0 != 0 {
        instance_draw::incursion_ground(&p.id)
            .and_then(|slot| crate::native_water_authored::inlets::waterline(water, slot, p.grid.at[1] >= 0))
            .map_or(0, |z| (128. + z * 8.).round() as u8)
    } else {
        0
    };
    // Blue selects the two bedding patterns by material. Neighbouring
    // patches can put the same rock in different palette slots.
    let bedding = if mask == 0 { 0 } else {
        p.materials.iter().take(4).enumerate().fold(0, |bits, (i, name)| {
            bits | (match name.as_str() {
                instance_draw::ROCK => 1,
                instance_draw::CLIFF => 16,
                _ => 0,
            } << i)
        })
    };
    [mask, level, bedding, 0]
}

/// The models of the set as of the mesh change count and the base map
/// loads' count.
#[derive(Default)]
pub struct Meshes {
    at: Option<(u64, u64)>,
    materials: Vec<String>,
    entries: Vec<Entry>,
    /// [`units_per_repeat`] of the patches, 0 before there are any.
    repeat: f32,
    /// Materials repeated to fill a tile, with the picture each was made of.
    filled: HashMap<String, (Image, Image)>,
}

impl Meshes {
    /// `name`'s picture for a set that repeats every [`TILE`] units.
    fn sized(&mut self, name: &str, picture: Image) -> Image {
        if name.starts_with(PREFIX) {
            return picture;
        }
        if let Some((of, filled)) = self.filled.get(name)
            && std::ptr::eq(&**of, &*picture)
        {
            return filled.clone();
        }
        let Some(filled) = crate::ground_tile::filled(&picture, instance_draw::repeat_of(name)) else { return picture };
        self.filled.insert(name.to_owned(), (picture, filled.clone()));
        filled
    }

    /// Compare each patch once per committed generation or texture change.
    /// Draw order is independent of the order in which sections reached the device.
    pub fn refresh(&mut self, mesh_rev: u64, loads: u64, all: &[Patch], image_of: &dyn Fn(&str) -> Option<Image>) -> bool {
        if self.at == Some((mesh_rev, loads)) { return false; }
        let materials = palette(std::mem::take(&mut self.materials), all);
        let repeat = units_per_repeat(all);
        let mut images: Vec<_> = materials.iter().map(|m| if m.is_empty() { None } else { image_of(m) }).collect();
        if repeat == TILE {
            for (name, image) in materials.iter().zip(&mut images) {
                *image = image.take().map(|i| self.sized(name, i));
            }
        }
        // Every mesh holds its texture coordinates at the set's repeat.
        if repeat != std::mem::replace(&mut self.repeat, repeat) {
            self.entries.clear();
        }
        let mut old: HashMap<_, _> = self.entries.drain(..).map(|e| (e.patch.id.clone(), e)).collect();
        let mut entries = Vec::new();
        let by_at: HashMap<_, _> = all.iter().map(|p| (p.grid.at, p)).collect();
        let banks = shore::banks(all);
        // A repaint or retirement can change the four edges and the four
        // corners. Avoid re-solving the whole valley on each texture load.
        let mut dirty = HashSet::new();
        for p in all {
            if old.get(&p.id).is_none_or(|old| old.patch.grid != p.grid ||
                old.patch.weights != p.weights || old.patch.materials != p.materials) {
                dirty.insert(p.grid.at);
            }
        }
        for old in old.values() {
            if by_at.get(&old.patch.grid.at).is_none_or(|p| p.id != old.patch.id) {
                dirty.insert(old.patch.grid.at);
            }
        }
        for p in all {
            let [x, y] = p.grid.at;
            let adjacent = [[-1, 0], [1, 0], [0, -1], [0, 1]].map(|[dx, dy]| {
                by_at.get(&[x.checked_add(dx)?, y.checked_add(dy)?]).map(|p| p.grid.as_ref())
            });
            let edge = border(&p.grid, &adjacent);
            // A level neighbour can close an edge without changing a single normal.
            let exposed = shore::exposed(p, banks, &adjacent);
            let changed = (-1..=1).any(|dy| (-1..=1).any(|dx| {
                x.checked_add(dx).zip(y.checked_add(dy))
                    .is_some_and(|(c, r)| dirty.contains(&[c, r]))
            }));
            let paint = changed.then(|| blend::weights(p, &by_at));
            let entry = if let Some(mut existing) = old.remove(&p.id)
                && existing.matches(p, &edge, exposed, &images)
                && paint.as_ref().is_none_or(|w| existing.paint == *w)
            {
                if !Arc::ptr_eq(&existing.patch.grid, &p.grid) {
                    existing.visible = visibility(p.grid.section(), existing.skirt);
                    existing.patch = p.clone();
                }
                existing
            } else {
                let source = p.grid.section();
                let Some((min, max)) = source.bounds() else { continue };
                let paint = paint.unwrap_or_else(|| blend::weights(p, &by_at));
                let terrain_layers: Vec<_> = p.materials.iter().map(String::as_str)
                    .chain(p.materials.is_empty().then_some("dev")).map(|name| {
                    materials.iter().position(|m| m == name).expect("patch palette") as u16
                }).collect();
                let mut input = mesh_with_edges(p, &source, &adjacent, &paint, terrain_layers[0], repeat);
                let (skirt, occluders) = shore::append(p, exposed, &mut input.sections[0], repeat);
                let mut model = Model::build(&input);
                let mut bounds = Aabb { min, max };
                if !skirt.is_empty() {
                    bounds.add(skirt.min);
                    bounds.add(skirt.max);
                }
                model.bounds = Some(bounds);
                let bases = terrain_layers.iter().filter_map(|&id| {
                    Some((id, images[usize::from(id)].clone()?))
                }).collect();
                let parts = native_render::instances::part_boxes(&model);
                Entry { patch: p.clone(), border: edge, exposed, skirt, paint, model: Arc::new(BodyModel { model, bases, parts, terrain_layers, details: Vec::new() }),
                    bounds, visible: visibility(source, skirt), occluders }
            };
            entries.push(entry);
        }
        self.at = Some((mesh_rev, loads));
        self.materials = materials;
        self.entries = entries;
        true
    }

    /// The group to draw: a body a built patch of `all` (as of the same
    /// change count), lowered by its `reveal`, with what `built_light`
    /// lights each of its models by, in the models' order. The caller
    /// gives the group its built light and its lights a vertex; until then
    /// it is lit by the model path's default towards `to_light`.
    pub fn group(&self, rev: u64, all: &[Patch], to_light: [f32; 3], water: crate::native_water_authored::inlets::Mask) -> (InstanceGroup, Vec<Item>) {
        let mut set = Set::default();
        let mut items = Vec::new();
        let mut sections = Vec::new();
        for p in all {
            let Some(entry) = self.entries.iter().find(|e| e.patch.id == p.id) else { continue };
            let drop = reveal_drop(p);
            let (mut centre, radius) = sphere(entry.bounds);
            centre[2] -= drop;
            let Aabb { min: lo, max: hi } = entry.bounds;
            sections.push(Arc::clone(&entry.visible));
            let skirt = entry.occluders.as_ref().map(|mesh| Skirt { mesh: Arc::clone(mesh), drop });
            items.push(Item { key: Key::Patch(p.id.clone()), model: entry.model.clone(), lattice: Some(SAMPLES), skirt, lo, hi });
            set.models.push(entry.model.clone());
            set.bodies.push(Body {
                model: set.models.len() - 1,
                position: [0.0, 0.0, -drop],
                yaw: 0.0,
                pitch: 0.0,
                highlight: ground_params(p, water),
                sphere: (centre, radius),
            });
        }
        let group = InstanceGroup {
            rev,
            materials: self.materials.clone(),
            glazing: None,
            sections,
            set,
            lighting: Lighting { direction: to_light, ..Lighting::DEFAULT },
            terrain_frequency: Some(1.0 / if self.repeat > 0.0 { self.repeat } else { UNITS_PER_REPEAT }),
            built: None,
            lights: Vec::new(),
            lamp: None,
            fixtures: Default::default(),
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
pub fn frame(to_light: [f32; 3], running: Option<&str>, instances: &[agent::hot::instances::Instance], terrain: (u64, u64, Vec<Patch>)) -> (Option<InstanceGroup>, Vec<Item>, HashMap<String, Arc<Grid>>, crate::native_water_authored::inlets::Mask) {
    patches::consumers().set_drawn(true);
    let (mesh_rev, _state_rev, all) = terrain;
    if all.is_empty() {
        *BUILT.lock().unwrap_or_else(|e| e.into_inner()) = None;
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
    let mut inlets = 0;
    if agent::hot::region::is_incursion(running) {
        inlets = crate::native_water_authored::inlets::active(instances, &all);
    }
    let (group, items) = meshes.group(instance_draw::group_rev(mesh_rev, loads), &all, to_light, inlets);
    if group.set.bodies.is_empty() {
        return (None, Vec::new(), grids, 0);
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
    fn two_paints_share_one_draw_and_interpolate_at_the_border() {
        let mut p = flat();
        let mut w = vec![0u8; CELLS * CELLS * 4];
        for r in 0..CELLS {
            for c in 0..CELLS {
                w[(r * CELLS + c) * 4 + usize::from(c >= 32)] = 255;
            }
        }
        p.weights = Some(Arc::new(w));
        let (_, model) = built(&p);
        assert_eq!(model.draws.len(), 1);
        assert_eq!(model.draws[0].index_count, 64 * 64 * 6);
        let weights = |c| model.vertices[usize::from(vertex(c, 21))].weights;
        assert_eq!(weights(31), [1., 0., 0., 0.]);
        assert_eq!(weights(32), [128. / 255., 127. / 255., 0., 0.]);
        assert_eq!(weights(33), [0., 1., 0., 0.]);
    }

    #[test]
    fn shore_detail_follows_the_painted_layer_only_in_live_terrain() {
        let mut p = flat();
        p.id = "live.2.ground.19.-12".into();
        p.materials = vec!["starter/forerunner_floor".into(); 4];
        for i in 0..4 {
            p.materials[i] = agent_proto::hot::BEACH_SAND.into();
            assert_eq!(natural_mask(&p), 0x11 << i);
            p.materials[i] = "starter/forerunner_floor".into();
        }
        p.materials[3] = agent_proto::hot::BEACH_SAND.into();
        p.id = "hand-painted".into();
        assert_eq!(natural_mask(&p), 0);
    }

    #[test]
    fn wet_sand_uses_the_local_waterline_and_clears_on_retirement() {
        let mut p = flat();
        p.id = "live.2.ground.19.2".into();
        p.materials = vec![agent_proto::hot::BEACH_SAND.into()];
        let north_sea = 1 << (16 + 3);
        let north_river = 1 << (8 + 3);
        assert_eq!(ground_params(&p, north_sea), [0x11, 128, 0, 0]);
        assert_eq!(ground_params(&p, north_river), [0x11, 84, 0, 0]);
        assert_eq!(ground_params(&p, 0)[1], 0);
        assert_eq!(ground_params(&p, north_sea >> 1)[1], 0);
        assert_eq!(ground_params(&p, north_sea << 2)[1], 0);
        p.id = "hand-painted".into();
        assert_eq!(ground_params(&p, north_sea), [0; 4]);
    }

    #[test]
    fn variation_is_per_layer_and_never_rotates_paving() {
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
        assert_eq!(natural_mask(&p), 0b0111);
        assert_eq!(natural_mask(&other), 0);
        let mut meshes = Meshes::default();
        let all = [p];
        meshes.refresh(1, 0, &all, &|_| None);
        let (group, _) = meshes.group(1, &all, [0., 0., 1.], 0);
        assert_eq!(group.set.bodies[0].highlight, [7, 0, 2, 0]);
        assert_eq!(group.set.models[0].terrain_layers, [0, 1, 2, 3]);
    }

    #[test]
    fn terrain_bedding_follows_both_rock_names_across_palette_changes() {
        let mut p = flat();
        p.materials = [instance_draw::CLIFF, agent_proto::hot::BEACH_SAND,
            "starter/forerunner_floor", instance_draw::ROCK].map(String::from).to_vec();
        p.id = "live.0.ground.-1.0".into();
        assert_eq!(ground_params(&p, 0), [0x2b, 0, 0x18, 0]);
        p.materials.swap(0, 3);
        assert_eq!(ground_params(&p, 0), [0x2b, 0, 0x81, 0]);
        p.id = "hand-painted".into();
        assert_eq!(ground_params(&p, 0), [0; 4]);
    }

    #[test]
    fn late_secondary_image_and_neighbour_repaint_refresh_the_shared_edge() {
        let mut east = flat();
        east.id = "east".into();
        Arc::make_mut(&mut east.grid).at = [1, 0];
        let mut all = [flat(), east];
        let mut meshes = Meshes::default();
        meshes.refresh(1, 0, &all, &|_| None);
        let first = meshes.entries[0].model.clone();
        let picture = Image::solid([0x42; 4]);
        let load = |name: &str| (name == "b").then(|| picture.clone());
        meshes.refresh(1, 1, &all, &load);
        let west = meshes.entries[0].model.clone();
        assert!(!Arc::ptr_eq(&first, &west));
        assert_eq!(west.bases[0].0, 1);
        all[1].weights = Some(Arc::new([0, 255, 0, 0].repeat(CELLS * CELLS)));
        meshes.refresh(2, 1, &all, &load);
        let edge = |i: usize, c| meshes.entries[i].model.model.vertices[usize::from(vertex(c, 9))].weights;
        assert_eq!(edge(0, CELLS), edge(1, 0));
        assert!(edge(0, CELLS)[1] > 0.49);
        assert!(!Arc::ptr_eq(&west, &meshes.entries[0].model));
    }

    #[test]
    fn an_unrelated_revision_keeps_the_mesh_until_its_own_texture_arrives() {
        let mut m = Meshes::default();
        let all = [flat()];
        let none = |_: &str| None;
        assert!(m.refresh(1, 0, &all, &none));
        let first = m.entries[0].model.clone();
        assert!(!m.refresh(1, 0, &all, &none), "the same counts build nothing");
        assert!(Arc::ptr_eq(&first, &m.entries[0].model));
        assert!(m.refresh(2, 0, &all, &none));
        assert!(Arc::ptr_eq(&first, &m.entries[0].model));
        assert!(m.refresh(2, 1, &all, &none));
        assert!(Arc::ptr_eq(&first, &m.entries[0].model));
        let image = Image::solid([0x42; 4]);
        let picture = |m: &str| (m == "a").then(|| image.clone());
        assert!(m.refresh(2, 2, &all, &picture));
        let loaded = m.entries[0].model.clone();
        assert!(!Arc::ptr_eq(&first, &loaded));
        assert_eq!(loaded.bases.len(), 1);
        assert!(m.refresh(2, 3, &all, &picture));
        assert!(Arc::ptr_eq(&loaded, &m.entries[0].model));
    }

    #[test]
    fn a_level_s_ground_is_laid_a_tile_at_a_time_and_the_rest_fills_one() {
        let mut p = flat();
        p.materials = vec!["ground/coagulation_grass".into(), "starter/forerunner_floor".into()];
        let image = Image::solid([0x42; 4]);
        let mut m = Meshes::default();
        m.refresh(1, 0, std::slice::from_ref(&p), &|_| Some(image.clone()));
        let uv = |m: &Meshes| m.entries[0].model.model.vertices[usize::from(vertex(1, 0))].uv;
        assert_eq!(uv(&m)[0], CELL / TILE);
        assert_eq!(m.group(1, std::slice::from_ref(&p), [0., 0., 1.], 0).0.terrain_frequency, Some(1.0 / TILE));
        let bases = |m: &Meshes| m.entries[0].model.bases.clone();
        assert!(std::ptr::eq(&*bases(&m)[0].1, &*image), "it is a tile already");
        assert!(!std::ptr::eq(&*bases(&m)[1].1, &*image));
        // The same pictures again are the same model, and ground of no level
        // goes back to the structure's own repeat.
        let first = m.entries[0].model.clone();
        m.refresh(2, 1, std::slice::from_ref(&p), &|_| Some(image.clone()));
        assert!(Arc::ptr_eq(&first, &m.entries[0].model));
        p.materials.remove(0);
        m.refresh(3, 1, std::slice::from_ref(&p), &|_| Some(image.clone()));
        assert_eq!(uv(&m)[0], CELL / UNITS_PER_REPEAT);
    }

    #[test]
    fn replacing_an_adjacent_section_keeps_the_road_and_its_material_slot() {
        let mut west = flat();
        west.materials = vec!["road".into()];
        let mut east = flat();
        east.id = "east".into();
        east.materials = vec!["meadow".into()];
        Arc::make_mut(&mut east.grid).at = [1, 0];
        let mut m = Meshes::default();
        let none = |_: &str| None;
        m.refresh(1, 0, &[east.clone(), west.clone()], &none);
        let road = m.entries[1].model.clone();
        let old = m.entries[0].model.clone();
        let mut holes = [u64::MAX; CELLS];
        holes[5] &= !(1 << 10);
        Arc::make_mut(&mut east.grid).holes = holes;
        east.materials = vec!["ledge".into()];
        let all = [west.clone(), east.clone()];
        m.refresh(2, 0, &all, &none);
        let (group, items) = m.group(2, &all, [0., 0., 1.], 0);
        assert_eq!(group.set.models.len(), 2);
        assert_eq!(group.set.bodies.len(), 2);
        assert_eq!(group.sections.len(), 2);
        assert!(Arc::ptr_eq(&road, &group.set.models[0]));
        assert_eq!(group.materials[road.model.draws[0].material as usize], "road");
        let ledge = &group.set.models[1];
        assert!(!Arc::ptr_eq(&old, ledge));
        assert_eq!(ledge.model.indices.len(), 6);
        let section = east.grid.section();
        assert_eq!(Some((items[1].lo, items[1].hi)), section.bounds());
        assert_eq!(ledge.model.indices, section.triangles().iter().flatten().copied().map(u32::from).collect::<Vec<_>>());
        Arc::make_mut(&mut east.grid).holes = [u64::MAX; CELLS];
        m.refresh(3, 0, &[west, east], &none);
        assert_eq!(m.entries.len(), 1);
        assert!(Arc::ptr_eq(&road, &m.entries[0].model));
    }

    #[test]
    fn section_cull_rejects_an_empty_strip_and_follows_reveal() {
        let mut holes = [u64::MAX; CELLS];
        holes[0] = !(1 | (1 << 63));
        let p = patch(vec![0; SAMPLES * SAMPLES], holes);
        let visible = visibility(p.grid.section(), Aabb::EMPTY);
        let mut f = native_render::cull::Frustum { planes: [[0., 0., 0., 1.]; 6] };
        f.planes[0] = [1., 0., 0., -8.];
        f.planes[1] = [-1., 0., 0., 20.];
        assert!(!visible(&f, [0.; 3]), "between two surviving leaves");
        f.planes[0][3] = 0.;
        assert!(visible(&f, [0.; 3]));
        f.planes[2] = [0., 0., -1., -0.25];
        assert!(!visible(&f, [0.; 3]));
        assert!(visible(&f, [0., 0., -0.5]));
    }

    #[test]
    fn reveal_moves_the_body_and_not_the_model() {
        let mut m = Meshes::default();
        let mut p = flat();
        m.refresh(1, 0, std::slice::from_ref(&p), &|_| None);
        let (full, items) = m.group(1, std::slice::from_ref(&p), [0.0, 0.0, 1.0], 0);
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
        let (half, _) = m.group(1, std::slice::from_ref(&p), [0.0, 0.0, 1.0], 0);
        assert_eq!(half.set.bodies[0].position, [0.0, 0.0, -0.5 * HIDDEN_MARGIN]);
        assert!(Arc::ptr_eq(&full.set.models[0], &half.set.models[0]));
    }
}
