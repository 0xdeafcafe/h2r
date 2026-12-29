//! The ground a process with no game draws: it holds the blocks, makes each
//! one's section again only when something of it changed, and gives the stage
//! that draws them in the world's pass.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use frame_types::RenderCamera;
use gfx::external::{ExternalAttachments, ExternalDraws};
use native_render::bodies::{Body, BodyModel, InstanceGroup, SectionVisibility, Set};
use native_render::gpu::Image;
use native_render::model::{Model, ModelInput, ModelPartInput, ModelSectionInput, NodeMatrix};
use native_render::model_gpu::Lighting;
use native_render::program::ViewInputs;
use native_render::stage::StageWork;
use native_render::world::Aabb;
use native_render::{Stage, instances, level_world};
use sim_collision::patches::Grid;

use super::{Border, Painted, blend, border, mesh_with_edges, palette, sphere, units_per_repeat, visibility};

/// One block of the sheet.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub grid: Arc<Grid>,
    /// 1 to 4 names.
    pub materials: Vec<String>,
    /// As [`Painted::weights`].
    pub weights: Option<Vec<u8>>,
}

impl Block {
    pub fn painted(&self) -> Painted<'_> {
        Painted { grid: &self.grid, materials: &self.materials, weights: self.weights.as_deref() }
    }
}

/// The blocks by their lattice cells. A copy shares every block.
pub type Sheet = BTreeMap<[i32; 2], Arc<Block>>;

/// One block's section.
struct Entry {
    block: Arc<Block>,
    paint: Vec<[u8; 4]>,
    border: Border,
    model: Arc<BodyModel>,
    bounds: Aabb,
    visible: SectionVisibility,
}

impl Entry {
    /// Whether the section is still the block's: its shape, the slopes along
    /// its edges, its paint and the pictures bound to it.
    fn is(&self, block: &Block, border: &Border, paint: Option<&Vec<[u8; 4]>>, layers: &[u16], images: &[Option<Image>]) -> bool {
        *self.block == *block
            && self.border == *border
            && paint.is_none_or(|p| *p == self.paint)
            && self.model.terrain_layers == layers
            && layers.iter().all(|&id| {
                let bound = self.model.bases.iter().find(|(m, _)| *m == id);
                match (bound, &images[usize::from(id)]) {
                    (Some((_, a)), Some(b)) => std::ptr::eq(&**a, &**b),
                    (None, None) => true,
                    _ => false,
                }
            })
    }
}

/// Rock beside the sheet: what a cave under it is lined with, which no height
/// of the sheet can be.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rock {
    /// The one material it is all made of.
    pub material: String,
    /// Three to a triangle: where it is, its normal, and how far along and
    /// across the rock it lies, in world units.
    pub corners: Vec<[f32; ROCK_CORNER]>,
}

/// The numbers of one corner of a [`Rock`].
pub const ROCK_CORNER: usize = 8;
/// The corners one section can number.
pub(super) const ROCK_SECTION: usize = 65_535;

/// One section of the rock.
pub(super) struct Lining {
    pub(super) model: Arc<BodyModel>,
    bounds: Aabb,
    visible: SectionVisibility,
}

impl Lining {
    pub(super) fn of(corners: &[[f32; ROCK_CORNER]], layer: u16, image: Option<Image>, repeat: f32) -> Self {
        let mut bounds = Aabb::EMPTY;
        let mut section = ModelSectionInput::default();
        for &[x, y, z, i, j, k, u, v] in corners {
            for (axis, at) in [x, y, z].into_iter().enumerate() {
                bounds.min[axis] = bounds.min[axis].min(at);
                bounds.max[axis] = bounds.max[axis].max(at);
            }
            section.positions.push([x, y, z]);
            section.normals.push([i, j, k]);
            section.uvs.push([u / repeat, -v / repeat]);
        }
        section.node_indices = vec![[0; 4]; corners.len()];
        section.node_weights = vec![[1.0, 0.0, 0.0, 0.0]; corners.len()];
        let triangles = (0..corners.len() as u32 / 3).map(|n| [0, 1, 2].map(|c| (n * 3 + c) as u16)).collect();
        section.parts.push(ModelPartInput { material: layer, transparent: false, triangles });
        let mut model = Model::build(&ModelInput { inverse_binds: vec![NodeMatrix::IDENTITY], sections: vec![section] });
        model.bounds = Some(bounds);
        let parts = instances::part_boxes(&model);
        let bases = image.map(|image| (layer, image)).into_iter().collect();
        let model = Arc::new(BodyModel { model, bases, parts, terrain_layers: vec![layer], details: Vec::new() });
        let visible: SectionVisibility = Arc::new(move |frustum, offset| {
            let moved = |at: [f32; 3]| std::array::from_fn(|k| at[k] + offset[k]);
            frustum.may_see(&Aabb { min: moved(bounds.min), max: moved(bounds.max) })
        });
        Self { model, bounds, visible }
    }
}

/// The change counts of every group made here: a device tells two groups
/// apart by them alone.
pub(super) static CHANGES: AtomicU64 = AtomicU64::new(1);

/// The sheet's sections and the group that draws them.
#[derive(Default)]
pub struct HostGround {
    entries: BTreeMap<[i32; 2], Entry>,
    rock: Option<Arc<Rock>>,
    linings: Vec<Lining>,
    /// The rock, or what it is made of, is another than `linings` have.
    rock_stale: bool,
    materials: Vec<String>,
    repeat: f32,
    rev: u64,
    group: Option<Arc<InstanceGroup>>,
}

impl HostGround {
    /// The rock beside the sheet from the next [`HostGround::refresh`] on.
    pub fn line(&mut self, rock: Option<Arc<Rock>>) {
        self.rock_stale |= self.rock != rock;
        self.rock = rock;
    }

    /// Makes the sections `sheet` needs again. `image_of` gives a material's
    /// picture at the set's repeat ([`super::picture::sized`]), or none yet;
    /// `to_light` is the way toward the sun. True when the picture changed.
    pub fn refresh(&mut self, sheet: &Sheet, image_of: &dyn Fn(&str) -> Option<Image>, to_light: [f32; 3]) -> bool {
        let rock = self.rock.clone().filter(|r| !sheet.is_empty() && !r.corners.is_empty());
        let mut named: Vec<&[String]> = sheet.values().map(|b| b.materials.as_slice()).collect();
        named.extend(rock.iter().map(|r| std::slice::from_ref(&r.material)));
        self.materials = palette(std::mem::take(&mut self.materials), &named);
        let repeat = units_per_repeat(sheet.values().flat_map(|b| &b.materials));
        let mut changed = false;
        // Every section holds its texture coordinates at the set's repeat.
        if repeat != std::mem::replace(&mut self.repeat, repeat) {
            changed |= !self.entries.is_empty();
            self.entries.clear();
            self.rock_stale = true;
        }
        let images: Vec<Option<Image>> =
            self.materials.iter().map(|m| if m.is_empty() { None } else { image_of(m) }).collect();

        // A block's paint reaches the edges and corners of its eight
        // neighbours.
        let same = |at: &[i32; 2], b: &Arc<Block>| {
            self.entries.get(at).is_some_and(|e| Arc::ptr_eq(&e.block, b) || *e.block == **b)
        };
        let mut dirty: HashSet<[i32; 2]> = sheet.iter().filter(|(at, b)| !same(at, b)).map(|(at, _)| *at).collect();
        dirty.extend(self.entries.keys().filter(|at| !sheet.contains_key(*at)));
        let paints: HashMap<[i32; 2], Painted<'_>> = sheet.iter().map(|(at, b)| (*at, b.painted())).collect();

        let mut old = std::mem::take(&mut self.entries);
        for (&at, block) in sheet {
            let beside = |dx: i32, dy: i32| Some([at[0].checked_add(dx)?, at[1].checked_add(dy)?]);
            let adjacent = [[-1, 0], [1, 0], [0, -1], [0, 1]]
                .map(|[dx, dy]| sheet.get(&beside(dx, dy)?).map(|b| &*b.grid));
            let edge = border(&block.grid, &adjacent);
            let near = (-1..=1).any(|dy| (-1..=1).any(|dx| beside(dx, dy).is_some_and(|b| dirty.contains(&b))));
            let paint = near.then(|| blend::weights(block.painted(), &paints));
            let layers = self.layers(&block.materials);
            if let Some(mut entry) = old.remove(&at) {
                if entry.is(block, &edge, paint.as_ref(), &layers, &images) {
                    entry.block = Arc::clone(block);
                    self.entries.insert(at, entry);
                    continue;
                }
                changed = true;
            }
            let source = block.grid.section();
            let Some((min, max)) = source.bounds() else { continue };
            changed = true;
            let paint = paint.unwrap_or_else(|| blend::weights(block.painted(), &paints));
            let input = mesh_with_edges(&block.grid, &source, &adjacent, &paint, layers[0], repeat);
            let bounds = Aabb { min, max };
            let mut model = Model::build(&input);
            model.bounds = Some(bounds);
            let parts = instances::part_boxes(&model);
            let bases = layers.iter().filter_map(|&id| Some((id, images[usize::from(id)].clone()?))).collect();
            let model = Arc::new(BodyModel { model, bases, parts, terrain_layers: layers, details: Vec::new() });
            let visible = visibility(source, Aabb::EMPTY);
            self.entries.insert(at, Entry { block: Arc::clone(block), paint, border: edge, model, bounds, visible });
        }
        changed |= !old.is_empty();
        changed |= self.line_again(rock.as_deref(), &images);
        if changed {
            self.rev = CHANGES.fetch_add(1, Ordering::Relaxed);
        }
        if changed {
            self.group = self.grouped(to_light);
        }
        self.light(to_light) || changed
    }

    /// Makes the rock's sections again when it, its slot or its picture is
    /// another. True when it did.
    fn line_again(&mut self, rock: Option<&Rock>, images: &[Option<Image>]) -> bool {
        let slot = rock.and_then(|r| self.materials.iter().position(|m| *m == r.material));
        let image = slot.and_then(|slot| images[slot].as_ref());
        let is = self.linings.first().map(|l| (usize::from(l.model.terrain_layers[0]), l.model.bases.first().map(|(_, b)| b)));
        let same = match (is, slot) {
            (None, None) => true,
            (Some((had, bound)), Some(slot)) => {
                had == slot
                    && match (bound, image) {
                        (Some(a), Some(b)) => std::ptr::eq(&**a, &**b),
                        (None, None) => true,
                        _ => false,
                    }
            }
            _ => false,
        };
        if same && !std::mem::take(&mut self.rock_stale) {
            return false;
        }
        self.rock_stale = false;
        self.linings = match (rock, slot) {
            (Some(rock), Some(slot)) => {
                rock.corners.chunks(ROCK_SECTION).map(|some| Lining::of(some, slot as u16, image.cloned(), self.repeat)).collect()
            }
            _ => Vec::new(),
        };
        true
    }

    /// Turns the light: `to_light` is the way toward the sun. True when it
    /// was elsewhere.
    pub fn light(&mut self, to_light: [f32; 3]) -> bool {
        let turned = self.group.as_ref().is_some_and(|g| g.lighting.direction != to_light);
        if turned {
            self.group = self.grouped(to_light);
        }
        turned
    }

    /// The slots of a block's materials.
    fn layers(&self, materials: &[String]) -> Vec<u16> {
        let names = materials.iter().map(String::as_str).chain(materials.is_empty().then_some("dev"));
        names.map(|name| self.materials.iter().position(|m| m == name).expect("the palette has every name") as u16).collect()
    }

    fn grouped(&self, to_light: [f32; 3]) -> Option<Arc<InstanceGroup>> {
        if self.entries.is_empty() {
            return None;
        }
        let mut set = Set::default();
        let blocks = self.entries.values().map(|e| (&e.model, e.bounds, &e.visible));
        let all: Vec<_> = blocks.chain(self.linings.iter().map(|l| (&l.model, l.bounds, &l.visible))).collect();
        for (model, (made, bounds, _)) in all.iter().enumerate() {
            set.models.push(Arc::clone(made));
            set.bodies.push(Body {
                model,
                position: [0.0; 3],
                yaw: 0.0,
                pitch: 0.0,
                highlight: [0; 4],
                sphere: sphere(*bounds),
            });
        }
        Some(Arc::new(InstanceGroup {
            rev: self.rev,
            materials: self.materials.clone(),
            glazing: None,
            sections: all.iter().map(|(_, _, visible)| Arc::clone(visible)).collect(),
            set,
            lighting: Lighting { direction: to_light, ..Lighting::DEFAULT },
            terrain_frequency: Some(1.0 / self.repeat),
            built: None,
            lights: Vec::new(),
            lamp: None,
            fixtures: Default::default(),
            formation: Default::default(),
            depth_offset: None,
        }))
    }

    /// The stage that draws the ground over the world's own surfaces, for the
    /// frame's `Slot::Opaque`; none without a block to draw.
    pub fn stage(&self, camera: RenderCamera) -> Option<GroundStage> {
        let group = Arc::clone(self.group.as_ref()?);
        Some(GroundStage { groups: [group], camera })
    }
}

/// One frame's ground.
pub struct GroundStage {
    groups: [Arc<InstanceGroup>; 1],
    camera: RenderCamera,
}

impl GroundStage {
    pub(super) fn of(group: Arc<InstanceGroup>, camera: RenderCamera) -> Self {
        Self { groups: [group], camera }
    }
}

impl Stage for GroundStage {
    fn name(&self) -> &'static str {
        "live ground"
    }

    fn record(&mut self, t: &ExternalAttachments, _: &ViewInputs) -> StageWork {
        let nothing = ExternalDraws { ranges: 0, packets: Vec::new(), discards: false, writes: Vec::new() };
        let whole = gfx::ScissorRect { x: 0, y: 0, width: t.size.0, height: t.size.1 };
        let live = Some((self.camera, self.groups.as_slice()));
        StageWork::Encoded(level_world::encoded_world(t, nothing, Vec::new(), None, whole, None, None, live))
    }
}

#[cfg(test)]
mod tests {
    use super::super::{CELL, CELLS, SAMPLES, TILE, UNITS_PER_REPEAT};
    use super::*;

    fn block(at: [i32; 2], height: impl Fn(usize, usize) -> u16, materials: &[&str]) -> Arc<Block> {
        let heights = (0..SAMPLES * SAMPLES).map(|i| height(i % SAMPLES, i / SAMPLES)).collect();
        Arc::new(Block {
            grid: Arc::new(Grid::new(at, 0, heights, [0; CELLS]).unwrap()),
            materials: materials.iter().map(|m| (*m).to_owned()).collect(),
            weights: None,
        })
    }

    fn sheet(blocks: &[Arc<Block>]) -> Sheet {
        blocks.iter().map(|b| (b.grid.at, Arc::clone(b))).collect()
    }

    const UP: [f32; 3] = [0.0, 0.0, 1.0];

    #[test]
    fn only_the_block_that_changed_and_those_it_borders_are_made_again() {
        let flat = |x: i32| block([x, 0], |_, _| 0, &["a", "b"]);
        let mut all = sheet(&[flat(0), flat(1), flat(2)]);
        let mut ground = HostGround::default();
        assert!(ground.stage_group().is_none());
        assert!(ground.refresh(&all, &|_| None, UP));
        let first = ground.stage_group().unwrap();
        assert_eq!((first.set.models.len(), first.sections.len()), (3, 3));
        assert!(!ground.refresh(&all.clone(), &|_| None, UP), "nothing changed");
        // An equal block another message brought is the same ground.
        all.insert([1, 0], flat(1));
        assert!(!ground.refresh(&all, &|_| None, UP));

        // The western edge rises beside block 0 and far from block 2.
        all.insert([1, 0], block([1, 0], |c, _| if c == 1 { 512 } else { 0 }, &["a", "b"]));
        assert!(ground.refresh(&all, &|_| None, UP));
        let next = ground.stage_group().unwrap();
        assert!(next.rev > first.rev);
        let kept: Vec<bool> = (0..3).map(|i| Arc::ptr_eq(&first.set.models[i], &next.set.models[i])).collect();
        assert_eq!(kept, [false, false, true], "block 0's edge leans with its neighbour's");

        all.remove(&[2, 0]);
        assert!(ground.refresh(&all, &|_| None, UP));
        assert_eq!(ground.stage_group().unwrap().set.bodies.len(), 2);
        assert!(ground.refresh(&Sheet::new(), &|_| None, UP));
        assert!(ground.stage_group().is_none(), "no block, no stage");
    }

    #[test]
    fn a_picture_that_came_is_bound_and_a_turned_sun_makes_no_section() {
        let all = sheet(&[block([0, 0], |_, _| 0, &["a", "b"])]);
        let mut ground = HostGround::default();
        ground.refresh(&all, &|_| None, UP);
        let bare = ground.stage_group().unwrap();
        assert!(bare.set.models[0].bases.is_empty());
        assert_eq!(bare.set.models[0].terrain_layers, [0, 1]);
        let image = Image::solid([1, 2, 3, 255]);
        let read = |m: &str| (m == "b").then(|| image.clone());
        assert!(ground.refresh(&all, &read, UP));
        let bound = ground.stage_group().unwrap();
        assert_eq!(bound.set.models[0].bases.iter().map(|(id, _)| *id).collect::<Vec<_>>(), [1]);
        assert!(ground.refresh(&all, &read, [1.0, 0.0, 0.0]));
        let turned = ground.stage_group().unwrap();
        assert!(Arc::ptr_eq(&bound.set.models[0], &turned.set.models[0]));
        assert_eq!((turned.rev, turned.lighting.direction), (bound.rev, [1.0, 0.0, 0.0]));
    }

    #[test]
    fn a_levels_ground_sets_the_repeat_of_all_of_it() {
        let uv = |g: &HostGround| g.stage_group().unwrap().set.models[0].model.vertices[1].uv[0];
        let mut ground = HostGround::default();
        ground.refresh(&sheet(&[block([0, 0], |_, _| 0, &["starter/human_floor"])]), &|_| None, UP);
        assert_eq!(uv(&ground), CELL / UNITS_PER_REPEAT);
        ground.refresh(&sheet(&[block([0, 0], |_, _| 0, &["ground/coagulation_grass"])]), &|_| None, UP);
        assert_eq!(uv(&ground), CELL / TILE);
        assert_eq!(ground.stage_group().unwrap().terrain_frequency, Some(1.0 / TILE));
    }

    #[test]
    fn a_caves_rock_is_drawn_beside_the_blocks_until_it_is_gone() {
        let all = sheet(&[block([0, 0], |_, _| 0, &["ground/coagulation_grass", "rock"])]);
        let mut ground = HostGround::default();
        ground.refresh(&all, &|_| None, UP);
        let bare = ground.stage_group().unwrap();
        let corner = |x: f32, y: f32| [x, y, -2.0, 0.0, 0.0, 1.0, TILE * x, TILE * y];
        let rock = Arc::new(Rock { material: "rock".into(), corners: vec![corner(0.0, 0.0), corner(1.0, 0.0), corner(0.0, 1.0)] });
        ground.line(Some(Arc::clone(&rock)));
        assert!(ground.refresh(&all, &|_| None, UP));
        let lined = ground.stage_group().unwrap();
        assert_eq!((lined.set.models.len(), lined.sections.len()), (2, 2));
        assert!(Arc::ptr_eq(&bare.set.models[0], &lined.set.models[0]), "no block is made again for it");
        assert_eq!(lined.set.models[1].terrain_layers, [1]);
        assert_eq!(lined.set.models[1].model.vertices[2].uv[1], -1.0);
        ground.line(Some(rock));
        assert!(!ground.refresh(&all, &|_| None, UP), "the same rock");
        let image = Image::solid([1, 2, 3, 255]);
        assert!(ground.refresh(&all, &|m| (m == "rock").then(|| image.clone()), UP));
        assert_eq!(ground.stage_group().unwrap().set.models[1].bases.len(), 1);
        ground.line(None);
        assert!(ground.refresh(&all, &|_| None, UP));
        assert_eq!(ground.stage_group().unwrap().set.models.len(), 1);
    }

    impl HostGround {
        fn stage_group(&self) -> Option<Arc<InstanceGroup>> {
            self.group.clone()
        }
    }
}
