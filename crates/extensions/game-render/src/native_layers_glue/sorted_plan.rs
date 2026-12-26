//! A view's slot-9 layer 15 (the sorted list), made into its stages where
//! the render thread plans the frame (docs/engine/frame-scene/frame-scene.md,
//! "6.1 Object planning on the render thread").
//!
//! The frame step keys the structure's transparent parts and the objects'
//! entries; the objects' plan (`native_objects_glue/plan.rs`), earlier in
//! the same frame's ops, leaves each object entry's draws in the queued
//! entries' cell ([`super::SortedCell`]). `native_render::Frame::plan`
//! replaces plans in op order, so this plan finds them there. Nothing here
//! names guest memory (`render_bridge::frame_world_ratchet`).

use std::collections::HashMap;
use std::sync::Arc;

use frame_types::{Slot, SlotAt, TargetRef};
use native_render::fog_gpu::LayerSamples;
use native_render::layer_sort::{EFFECT_CLASS, SortKey, transparent_order};
use native_render::surface_depth::{SurfaceSource, Surfaces};
use native_render::stage::{FrameOp, Plan};
use native_render::world::Owner;

use super::frame::{Entry, Piece, Sorted, pieces, sorted_runs};
use super::h3::{Family, FamilyRun, H3TransparentStage, H3WaterStage, family_runs};
use super::{LayerRun, LayerViewPass, LayerWorld, ObjectTransparents};
use crate::native_world_glue::Ready;

/// The layer's inputs: the structure's parts and keys, the objects'
/// queued entries, and what the layer's stages draw the structure with.
pub(crate) struct TransparentsPlan {
    pub(super) view: u8,
    pub(super) token: u64,
    pub(super) ready: Option<Arc<Ready>>,
    pub(super) world: Vec<(Owner, u32)>,
    pub(super) keys: Vec<SortKey>,
    pub(super) camera: [f32; 3],
    pub(super) objects: ObjectTransparents,
    pub(super) samples: LayerSamples,
    pub(super) fogs: HashMap<u16, (shaders::psh::fog::Fog, [f32; 4])>,
    /// The engine textures' targets, each id's index in them, and whether
    /// a pass samples the view's own colour.
    pub(super) targets: (Vec<TargetRef>, Vec<(u8, usize)>, bool),
}

impl Plan for TransparentsPlan {
    fn name(&self) -> &'static str {
        "transparents"
    }

    fn plan(mut self: Box<Self>, _scene: &frame_scene::FrameScene) -> Vec<FrameOp> {
        self.objects.take_planned();
        self.ops()
    }
}

impl TransparentsPlan {
    /// The layer's stages, in the sorted list's order: each stretch of
    /// structure runs and Halo 2 object entries one stage, each stretch of
    /// Halo 1 object entries or Halo 3 structure parts its family's stage
    /// ([`pieces`], [`family_runs`]), and the effects' place where their
    /// class comes ([`place_effects`]). An object entry
    /// without draws keeps its key's place and draws nothing.
    pub(super) fn ops(self) -> Vec<FrameOp> {
        let TransparentsPlan { view, token, ready, world, mut keys, camera, objects, samples, fogs, targets } = self;
        let (targets, engines, world_view) = targets;
        // The structure's transparent parts the list draws before the
        // effects (a lower class, glass of every game): the surfaces that
        // hide the soft particles on the camera's side of them
        // (`native_render::surface_depth`), carried by the effects' place.
        let before_effects = |k: &SortKey| k.class < EFFECT_CLASS;
        // The structure's parts and the Halo 3 parts resolve against their
        // own world; parts of two worlds never share one source.
        let h3_ready = objects.h3_ready.as_ref().filter(|r| ready.as_ref().is_none_or(|w| Arc::ptr_eq(w, r)));
        let surface_parts: Vec<(Owner, u32)> = world
            .iter()
            .zip(&keys)
            .filter(|&(_, k)| ready.is_some() && before_effects(k))
            .map(|(p, _)| *p)
            .chain(objects.h3.iter().filter(|e| h3_ready.is_some() && before_effects(&e.key)).map(|e| e.part))
            .collect();
        let surfaces: Option<Arc<dyn SurfaceSource>> = match ready.clone().or_else(|| h3_ready.cloned()) {
            Some(ready) if !surface_parts.is_empty() => Some(Arc::new(StructureSurfaces { ready, parts: surface_parts })),
            _ => None,
        };
        keys.extend(objects.entries.iter().map(|e| e.key));
        keys.extend(objects.h1.iter().map(|e| e.key));
        keys.extend(objects.h3.iter().map(|e| e.key));
        let mut order = transparent_order(&keys, camera);
        let mut entries: Vec<_> = objects.entries.into_iter().map(Entry::Halo2)
            .chain(objects.h1.into_iter().map(|e| Entry::Halo1(Family::Halo1(e.draw))))
            .chain(objects.h3.into_iter().map(|e| Entry::Halo1(Family::Halo3(e.part))))
            .collect();
        place_effects(&mut order, &keys, world.len(), &mut entries);
        let slot = SlotAt { slot: Slot::Transparents, view };
        let mut ops = Vec::new();
        // The BSP's Halo 3 water first: over the opaque world, under all
        // the list sorts (docs/engine/native-render/water.md, "Drawing").
        if let Some(r) = objects.h3_ready.as_ref().filter(|r| r.h3_water.is_some()) {
            let inlets = r.inlets.as_ref().map(|bank| bank.snapshot());
            if inlets != Some(0) || !r.inlets.as_ref().is_some_and(|bank| bank.only_inlets) {
                ops.push(FrameOp::Stage { slot, stage: Box::new(H3WaterStage { ready: Arc::clone(r), inlets }) });
            }
        }
        for piece in pieces(sorted_runs(&order, &world, entries)) {
            let runs = match piece {
                // The family entries between the layer's runs: each run of
                // Halo 1 object parts or Halo 3 structure parts its
                // family's stage.
                Piece::Halo1(entries) => {
                    for run in family_runs(entries) {
                        match run {
                            FamilyRun::Halo1(draws) => {
                                let Some(shared) = objects.h1_objects.as_ref() else {
                                    render_bridge::gap::once("one_frame: halo 1 transparents queued without their parts");
                                    continue;
                                };
                                ops.push(FrameOp::Stage {
                                    slot,
                                    stage: Box::new(h1_render::objects::ObjectStage {
                                        objects: Arc::clone(shared),
                                        draws,
                                        pass: native_render::passes::Pass::TransparentObjects,
                                    }),
                                });
                            }
                            FamilyRun::Halo3(parts) => ops.push(FrameOp::Stage {
                                slot,
                                stage: Box::new(H3TransparentStage { ready: objects.h3_ready.clone(), parts }),
                            }),
                            FamilyRun::Effects => ops.push(FrameOp::Stage {
                                slot,
                                stage: Box::new(native_render::frame_graph::EffectsPlace { surfaces: surfaces.clone() }),
                            }),
                        }
                    }
                    continue;
                }
                Piece::Layer(runs) => runs,
            };
            let runs: Vec<LayerRun> = runs
                .into_iter()
                .filter_map(|run| match run {
                    Sorted::World(parts) => Some(LayerRun::World(parts)),
                    Sorted::Objects(entries) => {
                        let draws: Vec<_> = entries
                            .into_iter()
                            .flat_map(|e| {
                                let model = e.model;
                                e.draws.into_iter().map(move |d| (model, d))
                            })
                            .collect();
                        (!draws.is_empty()).then_some(LayerRun::Objects(draws))
                    }
                })
                .collect();
            if runs.is_empty() {
                continue;
            }
            ops.push(FrameOp::Stage {
                slot,
                stage: Box::new(LayerViewPass {
                    ready: ready.clone().map(|ready| ready as Arc<dyn LayerWorld>),
                    objects: objects.models.clone(),
                    texaccum: objects.texaccum,
                    layer: 15,
                    runs,
                    samples: samples.clone(),
                    fogs: fogs.clone(),
                    stencil: gfx::state::StencilState::default(),
                    copy_at: None,
                    camera: None,
                    token,
                    targets: targets.clone(),
                    engines: engines.clone(),
                    world_view,
                    objects_pass: native_render::passes::Pass::TransparentObjects,
                }),
            });
        }
        ops
    }
}

/// Puts the effects' place in the list: a [`Family::Effects`] entry pushed
/// onto `entries` (the list's entries after its `world` structure parts,
/// keyed by `keys` in that order), its index inserted into `order` before
/// the first entry of the effects' class or a higher one
/// (`native_render::layer_sort::effects_place`). The guest keys a particle
/// system's location and a contrail's polygon in that class
/// (docs/engine/native-render/objects/native-particles.md, "From the update
/// to the walk"), so every transparent of a lower class (a Halo 3 part
/// among them, `h3_render::world::SORT_CLASS`) draws before the effects
/// whatever its depth, and the effects draw over it.
fn place_effects<O, H1, H3>(
    order: &mut Vec<usize>,
    keys: &[SortKey],
    world: usize,
    entries: &mut Vec<Entry<O, Family<H1, H3>>>,
) {
    let at = native_render::layer_sort::effects_place(order, keys);
    order.insert(at, world + entries.len());
    entries.push(Entry::Halo1(Family::Effects));
}

/// The structure's transparent parts a view's list draws before its
/// effects' place, as the surfaces the soft particles are hidden by
/// (`native_render::surface_depth`): resolved against the drawn world when
/// the particle stage records, as the structure's own stages resolve their
/// parts.
pub(crate) struct StructureSurfaces {
    pub ready: Arc<Ready>,
    pub parts: Vec<(Owner, u32)>,
}

impl SurfaceSource for StructureSurfaces {
    fn surfaces(&self) -> Option<Surfaces> {
        let guard = self.ready.gpu();
        guard.as_ref()?.surfaces(self.parts.iter().copied())
    }

    fn triangles(&self, each: &mut dyn FnMut([[f32; 3]; 3])) {
        let guard = self.ready.gpu();
        let Some(gpu) = guard.as_ref() else { return };
        let world = gpu.world();
        for &(owner, part) in &self.parts {
            let Some(t) = world.transparent(owner, part).filter(|t| gpu.is_surface(t.material)) else { continue };
            let Some(indices) = world.indices.get(t.first_index as usize..(t.first_index + t.index_count) as usize) else { continue };
            for tri in indices.chunks_exact(3) {
                let at = |i: u32| world.vertices.get(i as usize).map(|v| v.position);
                if let (Some(a), Some(b), Some(c)) = (at(tri[0]), at(tri[1]), at(tri[2])) {
                    each([a, b, c]);
                }
            }
        }
    }

    fn parts(&self) -> usize {
        self.parts.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native_layers_glue::{SortedCell, SortedDraws, SortedObject};

    /// A Halo 3 glass floor reaching under the camera sorts nearer than
    /// anything on it, but its class (2) comes before the effects': the
    /// glass draws, then the effects' place, then the class-3 structure
    /// part, whatever their depths.
    #[test]
    fn the_effects_draw_after_a_near_halo_3_glass_panel() {
        let world = [(Owner::Cluster(0), 0u32)];
        let glass = (Owner::Cluster(4), 2u32);
        let mut keys = vec![SortKey { class: 3, depth: -30.0, tie: 0, plane: None, position: [0.0; 3] }];
        keys.push(SortKey { class: h3_render::world::SORT_CLASS, depth: -0.5, tie: 0, plane: None, position: [0.0; 3] });
        let mut order = transparent_order(&keys, [0.0; 3]);
        assert_eq!(order, [1, 0], "the glass's class first");
        let mut entries: Vec<Entry<(), Family<(), (Owner, u32)>>> = vec![Entry::Halo1(Family::Halo3(glass))];
        place_effects(&mut order, &keys, world.len(), &mut entries);
        assert_eq!(order, [1, 2, 0]);
        let pieces = pieces(sorted_runs(&order, &world, entries));
        assert_eq!(pieces.len(), 2);
        let Piece::Halo1(family) = &pieces[0] else { panic!("the glass and the effects first: {pieces:?}") };
        assert_eq!(family, &[Family::Halo3(glass), Family::Effects]);
        let runs = family_runs(vec![Family::<(), _>::Halo3(glass), Family::Effects]);
        assert_eq!(runs, [FamilyRun::Halo3(vec![glass]), FamilyRun::Effects], "a stage each");
        assert!(matches!(&pieces[1], Piece::Layer(_)), "the class-3 structure part after the effects");
    }

    /// A list with no entry of the effects' class ends with their place;
    /// an empty list is the place alone.
    #[test]
    fn the_effects_follow_a_list_of_lower_classes() {
        let keys = [SortKey { class: 0, depth: -1.0, tie: 0, plane: None, position: [0.0; 3] }];
        let mut order = transparent_order(&keys, [0.0; 3]);
        let mut entries: Vec<Entry<(), Family<(), ()>>> = Vec::new();
        place_effects(&mut order, &keys, 1, &mut entries);
        assert_eq!(order, [0, 1]);
        let mut order = Vec::new();
        let mut entries: Vec<Entry<(), Family<(), ()>>> = Vec::new();
        place_effects(&mut order, &[], 0, &mut entries);
        assert_eq!(order, [0]);
        assert_eq!(entries, [Entry::Halo1(Family::Effects)]);
    }

    fn key(depth: f32) -> SortKey {
        SortKey { class: 0, depth, tie: 0, plane: None, position: [0.0; 3] }
    }

    /// Two object entries queued for the objects' plan to fill.
    fn queued(cell: &Arc<SortedCell>) -> ObjectTransparents {
        let mut objects = ObjectTransparents::empty(7);
        objects.entries = vec![
            SortedObject { key: key(1.0), model: 0x10, draws: Vec::new() },
            SortedObject { key: key(2.0), model: 0x11, draws: Vec::new() },
        ];
        objects.planned = Some(Arc::clone(cell));
        objects
    }

    fn layer(objects: ObjectTransparents) -> Box<TransparentsPlan> {
        Box::new(TransparentsPlan {
            view: 0,
            token: 7,
            ready: None,
            world: Vec::new(),
            keys: Vec::new(),
            camera: [0.0; 3],
            objects,
            samples: LayerSamples::new(),
            fogs: HashMap::new(),
            targets: (Vec::new(), Vec::new(), false),
        })
    }

    /// The entries take what the objects' plan left, by entry, with its
    /// accumulation target; the cell is emptied.
    #[test]
    fn the_entries_take_the_objects_plans_draws() {
        let cell: Arc<SortedCell> = Arc::default();
        *cell.lock().unwrap() = Some(SortedDraws { draws: vec![Vec::new(), Vec::new()], texaccum: Some((640, 480)) });
        let mut objects = queued(&cell);
        objects.take_planned();
        assert_eq!(objects.texaccum, Some((640, 480)));
        assert!(objects.planned.is_none() && cell.lock().unwrap().is_none());
    }

    /// A plan that held, dropped or never ran leaves the entries without
    /// draws: the layer draws no object stage for them, only the effects'
    /// place.
    #[test]
    fn an_unplanned_cell_draws_no_object_entry() {
        let cell: Arc<SortedCell> = Arc::default();
        let ops = layer(queued(&cell)).plan(&frame_scene::FrameScene::default());
        assert_eq!(ops.len(), 1);
        assert!(matches!(&ops[0], FrameOp::Stage { stage, .. } if stage.effects_place()));
    }

    /// Draws for another count of entries than were queued are a gap: none
    /// of them draw.
    #[test]
    fn draws_for_other_entries_are_not_taken() {
        let cell: Arc<SortedCell> = Arc::default();
        *cell.lock().unwrap() = Some(SortedDraws { draws: vec![Vec::new()], texaccum: Some((1, 1)) });
        let mut objects = queued(&cell);
        objects.take_planned();
        assert_eq!(objects.texaccum, None);
    }
}
