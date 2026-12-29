//! The live ground: a height sheet cut into blocks, each painted with up to
//! four materials, as the world pass draws it
//! (docs/engine/native-render/objects/native-objects-programs.md, "Terrain
//! patches"). The game draws the patches it is sent with the meshes and
//! pictures made here (`game_render::terrain_draw`); a process with no game
//! holds the blocks itself ([`HostGround`]).
//!
//! ```text
//!  a block's heights ──┬─> normal, across the four borders ─┐
//!  its neighbours' ────┤                                    ├─> mesh ─> BodyModel
//!  its paint ──────────┴─> blend::weights, a vertex ────────┘             │
//!  the materials' names ─> picture::read, sized to the set's repeat ──────┴─> InstanceGroup
//! ```

use std::collections::HashSet;
use std::sync::Arc;

use native_render::bodies::SectionVisibility;
use native_render::instance_models;
use native_render::model::{ModelInput, ModelPartInput, ModelSectionInput, NodeMatrix};
use native_render::world::Aabb;
use sim_collision::patches::{CELL, SAMPLES, Section};

pub mod blend;
mod host;
pub mod picture;
mod stood;

pub use host::{Block, GroundStage, HostGround, ROCK_CORNER, Rock, Sheet};
pub use stood::{HostStood, Stands, StoodShape};
pub use sim_collision::patches::{CELLS, Grid};
pub use surface_materials::ground::{PREFIX, TILE, draws_built};
use surface_materials::lay::MARK;

/// World units a material's base map repeats over: the structure's and the
/// live instances' tile, so a block's ground lines up with them.
pub const UNITS_PER_REPEAT: f32 = instance_models::UNITS_PER_REPEAT;

/// A block and its paint, borrowed from whoever holds it.
#[derive(Clone, Copy)]
pub struct Painted<'a> {
    pub grid: &'a Grid,
    /// 1 to 4 names.
    pub materials: &'a [String],
    /// `(r * 64 + c) * 4 + k` for grid cell `(c, r)`; none puts every cell
    /// on material 0.
    pub weights: Option<&'a [u8]>,
}

impl Painted<'_> {
    /// The weight of material `k` in grid cell `(c, r)`.
    pub fn weight(&self, c: usize, r: usize, k: usize) -> u8 {
        match self.weights {
            Some(w) if k < 4 && c < CELLS && r < CELLS => w[(r * CELLS + c) * 4 + k],
            Some(_) => 0,
            None => u8::from(k == 0) * 255,
        }
    }
}

/// The world units every material of a set repeats over. One number serves
/// all of them. As soon as one is a level's own ground it is that ground's
/// square ([`TILE`]), in which each picture has the size it has on its level;
/// any other material is repeated to fill one ([`picture::laid`]). A layer
/// with a size or a turn of its own is one too (`surface_materials::lay`).
pub fn units_per_repeat<'a>(mut materials: impl Iterator<Item = &'a String>) -> f32 {
    if materials.any(|m| m.starts_with(PREFIX) || m.contains(MARK)) { TILE } else { UNITS_PER_REPEAT }
}

/// Central differences across shared edges give adjoining patches the
/// same texture blend and light normal. Keep the one-sided slope at a
/// cliff edge where the opposite grid is missing or at another height.
pub fn normal(g: &Grid, adjacent: &[Option<&Grid>; 4], c: usize, r: usize) -> [f32; 3] {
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

/// One rigid indexed draw of grid `g`, whose collision surface `source` is:
/// the vertices are in the same order. `paint` is a weight a material a
/// vertex ([`blend::weights`]).
pub fn mesh_with_edges(g: &Grid, source: &Section, adjacent: &[Option<&Grid>; 4], paint: &[[u8; 4]], material: u16, repeat: f32) -> ModelInput {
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
pub fn sphere(Aabb { min: lo, max: hi }: Aabb) -> ([f32; 3], f32) {
    let c: [f32; 3] = std::array::from_fn(|k| (lo[k] + hi[k]) / 2.0);
    let d: [f32; 3] = std::array::from_fn(|k| hi[k] - c[k]);
    (c, (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt())
}

// Only a matching border's one sample beyond the seam affects normals.
// Comparing the actual normals keeps an interior edit local to its section.
pub type Border = [[[f32; 3]; SAMPLES]; 4];

/// The normals along the four edges of `g`: west, east, south, north.
pub fn border(g: &Grid, adjacent: &[Option<&Grid>; 4]) -> Border {
    std::array::from_fn(|edge| std::array::from_fn(|i| {
        let (c, r) = [(0, i), (CELLS, i), (i, 0), (i, CELLS)][edge];
        normal(g, adjacent, c, r)
    }))
}

/// Whether a view sees any of `section`, or of the `skirt` drawn beside it.
pub fn visibility(section: Arc<Section>, skirt: Aabb) -> SectionVisibility {
    Arc::new(move |frustum, offset| {
        let visible = |min: [f32; 3], max: [f32; 3]| frustum.may_see(&Aabb {
            min: std::array::from_fn(|i| min[i] + offset[i]),
            max: std::array::from_fn(|i| max[i] + offset[i]),
        });
        (!skirt.is_empty() && visible(skirt.min, skirt.max)) || section.any_visible(visible)
    })
}

/// The material slots of a set whose blocks have the materials `all`, from
/// the slots `names` it had: a vacated slot is reused without renumbering a
/// resident section.
pub fn palette(mut names: Vec<String>, all: &[&[String]]) -> Vec<String> {
    let want: HashSet<_> = all.iter().flat_map(|p| p.iter().map(String::as_str)
        .chain(p.is_empty().then_some("dev"))).collect();
    for name in &mut names {
        if !want.contains(name.as_str()) { name.clear(); }
    }
    for p in all {
        for name in p.iter().map(String::as_str).chain(p.is_empty().then_some("dev")) {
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
