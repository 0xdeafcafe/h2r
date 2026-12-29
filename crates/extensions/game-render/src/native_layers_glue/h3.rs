//! The structure's Halo 3 transparent parts in the sorted list
//! (docs/games/h3/materials.md, "Blend modes"): a material whose blend
//! mode blends (glass, the halogram) is a transparent part of the BSP
//! (`h3_convert::structure::part_kind`), keyed as the structure's own
//! transparent parts are ([`keyed`]) and drawn at its place in the list by
//! [`H3TransparentStage`], depth tested, writing no depth, blended by its
//! mode (`h3_render::world::blend_state`).

use std::collections::HashSet;
use std::sync::Arc;

use gfx::external::{ExternalAttachments, ExternalEncoded};
use native_render::program::ViewInputs;
use native_render::stage::{Stage, StageWork};
use native_render::world::Owner;

use super::{ObjectTransparents, SortedH3};
use crate::native_world_glue::Ready;

/// `objects` with the view's Halo 3 transparent parts added: those of
/// `ready`'s in the visible `owners`, each keyed by its bounds' centre
/// along the view (`h3_render::world::sort_key`), and `ready` named
/// for the list's Halo 3 stages ([`H3WaterStage`] too, so a BSP with water
/// has the list even where it sorts nothing else). `objects` as given when
/// the view sees no part and the BSP has no water.
pub(super) fn keyed(
    objects: Option<ObjectTransparents>,
    ready: &Arc<Ready>,
    owners: &HashSet<Owner>,
    camera: [f32; 3],
    forward: [f32; 3],
    token: u64,
) -> Option<ObjectTransparents> {
    let mut parts: Vec<(Owner, u32)> = ready.h3_transparents.iter().filter(|(o, _)| owners.contains(o)).copied().collect();
    // These parts bypass the layer cache that filters the other structure draws.
    native_render::structure_toggles::retain_drawn(native_render::layers_load::TRANSPARENT_LAYER, &mut parts);
    if parts.is_empty() && ready.h3_water.is_none() {
        return objects;
    }
    let mut objects = objects.unwrap_or_else(|| ObjectTransparents::empty(token));
    let bounds = ready.part_bounds.read().unwrap_or_else(|e| e.into_inner());
    for part in parts {
        let Some(b) = bounds.get(&part) else {
            render_bridge::gap::once(format_args!("one_frame: halo 3 transparent part {part:?} has no bounds"));
            continue;
        };
        objects.h3.push(SortedH3 { key: h3_render::world::sort_key(b, camera, forward), part });
    }
    objects.h3_ready = Some(Arc::clone(ready));
    Some(objects)
}

/// A run of the sorted list's Halo 3 parts, drawn where the list puts
/// them.
pub(crate) struct H3TransparentStage {
    pub ready: Option<Arc<Ready>>,
    pub parts: Vec<(Owner, u32)>,
}

impl Stage for H3TransparentStage {
    fn name(&self) -> &'static str {
        "h3 transparents"
    }

    /// The sorted list's layer.
    fn layer(&self) -> Option<u8> {
        Some(native_render::layers_load::TRANSPARENT_LAYER)
    }

    fn record(&mut self, t: &ExternalAttachments, view: &ViewInputs) -> StageWork {
        let nothing = || StageWork::Encoded(ExternalEncoded { ranges: 0, draws: 0, passes: 0, commands: Box::new(|_| {}) });
        let Some(ready) = self.ready.as_ref().filter(|_| !self.parts.is_empty()) else {
            return nothing();
        };
        if native_render::program::drawing_multiview() {
            logging::warn_once!(target: "native_world", "halo 3 transparent parts are not drawn in a multiview pass yet");
            return nothing();
        }
        let mut guard = ready.gpu();
        let Some(gpu) = guard.as_mut() else { return nothing() };
        let Some(transparents) = h3_render::world::transparents(gpu, &t.device, t.color_format, t.depth_format, view, &self.parts) else {
            return nothing();
        };
        drop(guard);
        let (draws, commands) = transparents.encode(&t.device, &t.queue, &t.uploads, &t.color, &t.depth, t.depth_format.has_stencil_aspect(), t.window);
        StageWork::Encoded(ExternalEncoded { ranges: 0, draws, passes: usize::from(draws > 0), commands })
    }
}

/// The BSP's water, Halo 3's or Halo 2's (docs/engine/native-render/water.md,
/// "Drawing"): the sorted list's first stage, so the water is over the
/// opaque world and under every transparent the list sorts. It reports
/// its mirror planes, so under Planar and Full the frame graph draws the
/// lake mirrors before it (`native_render::frame_graph::lake`).
pub(crate) struct H3WaterStage {
    pub ready: Arc<Ready>,
    pub inlets: Option<crate::native_water_authored::inlets::Mask>,
}

impl Stage for H3WaterStage {
    fn name(&self) -> &'static str {
        "h3 water"
    }

    /// The sorted list's layer.
    fn layer(&self) -> Option<u8> {
        Some(native_render::layers_load::TRANSPARENT_LAYER)
    }

    /// The `pass.water` toggle gates this stage like the rest of the water.
    fn pass(&self) -> Option<native_render::passes::Pass> {
        Some(native_render::passes::Pass::Water)
    }

    fn filtered_water_mirrors(&self) -> bool {
        true
    }

    fn water_probe(&self) -> bool {
        self.inlets.is_some_and(crate::native_water_authored::inlets::has_ocean)
            && native_render::passes::drawn(native_render::passes::Pass::Water)
    }

    fn water_mirror_scissor(&self, camera: &frame_scene::RenderCamera, height: f32, size: (u32, u32)) -> Option<gfx::ScissorRect> {
        self.ready.gpu().as_ref()?.level_water()?.mirror_scissor(camera, height, size)
    }

    fn water_planes(&self) -> Vec<native_render::world::WaterPlane> {
        if !native_render::passes::drawn(native_render::passes::Pass::Water) {
            return Vec::new();
        }
        self.ready.h3_water.clone().unwrap_or_default()
    }

    fn record(&mut self, t: &ExternalAttachments, view: &ViewInputs) -> StageWork {
        let nothing = || StageWork::Encoded(ExternalEncoded { ranges: 0, draws: 0, passes: 0, commands: Box::new(|_| {}) });
        if native_render::program::drawing_multiview() {
            logging::warn_once!(target: "native_world", "halo 3 water is not drawn in a multiview pass yet");
            return nothing();
        }
        if !native_render::passes::drawn(native_render::passes::Pass::Water) {
            return nothing();
        }
        // Draw and sample the waves at the same sealed frame tick.
        let tick = native_render::sun_live::noted_tick();
        let time = native_render::water::sim::game_seconds(tick);
        // The simulation holds Halo 3's water alone, an import's and what a
        // map's items lay, so no other game's fogs the view.
        let underwater = self.ready.wave_structure.is_some_and(|structure| {
            let [x, y, z, _] = h3_render::world::eye_of(view);
            sim_bridge::level_water::is_underwater(structure, [x, y, z], tick)
        });
        let guard = self.ready.gpu();
        let Some(gpu) = guard.as_ref() else { return nothing() };
        let mode = native_render::water::Mode::of(native_render::options::reflections());
        // The preset can change the waves and reflections on any map.
        // The installed pack determines the frame's light buffer layout.
        let drawn = if self.ready.uses_h3_water_pack {
            h3_render::water::draw(gpu, t, view, time, mode, underwater, &|_| true)
        } else {
            let contacts = native_render::water::ripple::take_contacts();
            if let (Some(fresh), Some(water)) = (&self.ready.freshwater, gpu.level_water()) {
                fresh.draw(water.ripples(), &contacts);
            }
            if let (Some(inlets), Some(mask), Some(water)) = (&self.ready.inlets, self.inlets, gpu.level_water()) {
                inlets.effects.draw(inlets.generated(mask), native_render::sun_live::noted_tick(), water.ripples());
            }
            crate::native_water_h2::draw(gpu, t, view, time, mode, underwater, &|b| {
                self.inlets.is_none_or(|mask| crate::native_water_authored::inlets::visible(mask, b))
            })
        };
        let Some((draws, commands)) = drawn else {
            return nothing();
        };
        drop(guard);
        StageWork::Encoded(ExternalEncoded { ranges: 0, draws, passes: 1, commands })
    }
}

/// One entry of the sorted list that a stage of its own draws at its
/// place: a Halo 1 object part, a Halo 3 part of the structure, or the
/// effects' place (`native_render::frame_graph::EffectsPlace`, where the
/// view's particles and ribbons draw).
#[derive(Debug, PartialEq)]
pub(crate) enum Family<H1, H3> {
    Halo1(H1),
    Halo3(H3),
    Effects,
}

/// A stretch of family entries split where the family changes, in order;
/// the effects' place a run of its own.
#[derive(Debug, PartialEq)]
pub(crate) enum FamilyRun<H1, H3> {
    Halo1(Vec<H1>),
    Halo3(Vec<H3>),
    Effects,
}

/// `entries` as runs of one family each, in their order.
pub(crate) fn family_runs<H1, H3>(entries: Vec<Family<H1, H3>>) -> Vec<FamilyRun<H1, H3>> {
    let mut out: Vec<FamilyRun<H1, H3>> = Vec::new();
    for e in entries {
        match (e, out.last_mut()) {
            (Family::Halo1(h), Some(FamilyRun::Halo1(run))) => run.push(h),
            (Family::Halo3(h), Some(FamilyRun::Halo3(run))) => run.push(h),
            (Family::Halo1(h), _) => out.push(FamilyRun::Halo1(vec![h])),
            (Family::Halo3(h), _) => out.push(FamilyRun::Halo3(vec![h])),
            (Family::Effects, _) => out.push(FamilyRun::Effects),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native_layers_glue::frame::{Entry, Piece, pieces, sorted_runs};
    use native_render::layer_sort::{SortKey, transparent_order};

    fn key(depth: f32) -> SortKey {
        SortKey { class: 2, depth, tie: 0, plane: None, position: [0.0; 3] }
    }

    /// A family stretch splits where the family changes, keeping order.
    #[test]
    fn family_entries_split_into_runs_of_one_family() {
        let runs = family_runs(vec![Family::Halo1(1), Family::Halo3('a'), Family::Halo3('b'), Family::Halo1(2)]);
        assert_eq!(runs, [FamilyRun::Halo1(vec![1]), FamilyRun::Halo3(vec!['a', 'b']), FamilyRun::Halo1(vec![2])]);
        assert!(family_runs::<u8, u8>(Vec::new()).is_empty());
    }

    /// Glass behind a structure transparent and in front of another sorts
    /// between them, back to front (the farthest first: depth is minus
    /// the distance), and cuts the layer's stage there.
    #[test]
    fn a_halo_3_part_sorts_between_the_structures_by_depth() {
        let world = [(Owner::Cluster(0), 0u32), (Owner::Cluster(0), 1)];
        // Structure parts at 10 and 30 units, the glass at 20.
        let keys = [key(-10.0), key(-30.0), key(-20.0)];
        let order = transparent_order(&keys, [0.0; 3]);
        assert_eq!(order, [1, 2, 0], "farthest first");
        let entries: Vec<Entry<(), Family<(), (Owner, u32)>>> = vec![Entry::Halo1(Family::Halo3((Owner::Cluster(4), 2)))];
        let pieces = pieces(sorted_runs(&order, &world, entries));
        assert_eq!(pieces.len(), 3);
        assert!(matches!(&pieces[1], Piece::Halo1(e) if e == &[Family::Halo3((Owner::Cluster(4), 2))]));
    }
}
