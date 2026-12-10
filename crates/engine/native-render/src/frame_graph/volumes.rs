//! The volumetrics in the frame graph (docs/engine/native-render/lighting/dynamic-live-gi.md,
//! "Haze and shafts"): under Lighting Dynamic each game view gets one
//! stage after its last stage before the sorted transparents, ahead of the
//! particles' stage there, so the air lies over every opaque surface and
//! under every transparent one. The stage builds the view's grid and
//! composites it ([`crate::volumes_gpu::Volumes::encode`]); its GPU time is
//! `render.frame`'s "volumes grid" and "volumes apply".
//!
//! The 3D sky's bodies draw earlier, in a sky-only stage right after the
//! view's sky (its last [`sky_stages`] op), where the retail sky drew the
//! painted parts they wear: every stage after the sky (the planar fog's
//! screen quad, the other fog setups, the weather) then lies over them as
//! it lies over the painted sky (docs/engine/native-render/notes/2026-12-07-3d-sky.md).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use frame_scene::{FrameScene, Light, ViewKind};
use frame_types::{Slot, SlotAt};
use gfx::external::{ExternalAttachments, ExternalEncoded};

use super::{Cameras, guest_rect, last_stages, nothing, texel_viewport};
use crate::passes::Pass;
use crate::lighting::Lighting;
use crate::program::ViewInputs;
use crate::stage::{FrameOp, Stage, StageWork};
use crate::volumes::GridCamera;

/// The stage's name.
pub const NAME: &str = "volumes";

/// The slots before a view's sorted transparents (the particles' anchor).
pub(super) fn before_transparents(slot: Slot) -> bool {
    matches!(slot, Slot::Opaque | Slot::AfterOpaque | Slot::AfterLights)
}

/// For each game view, the index of its last sky stage before its
/// transparents: a stage of the sky pass that mirrors (the sky's model,
/// as `probe` finds it; not the reflection of the sky).
pub(super) fn sky_stages(ops: &[FrameOp]) -> Vec<(usize, u8)> {
    let mut out: Vec<(usize, u8)> = Vec::new();
    for (i, op) in ops.iter().enumerate() {
        let FrameOp::Stage { slot, stage } = op else { continue };
        if !before_transparents(slot.slot) || stage.pass() != Some(Pass::Sky) || !stage.mirrors() {
            continue;
        }
        match out.iter_mut().find(|(_, v)| *v == slot.view) {
            Some(last) => last.0 = i,
            None => out.push((i, slot.view)),
        }
    }
    out
}

/// Logs once, the first frame the 3D sky's bodies draw, where they go in
/// each view: the stage they follow and the view's stages after it up to
/// the air, which lie over them (the fog's among them). The fog quad's
/// colour is logged by its own stage.
fn note_order(ops: &[FrameOp], skies: &[(usize, u8)], anchors: &[(usize, u8)]) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let name = |i: usize| match &ops[i] {
            FrameOp::Stage { stage, .. } => format!("{} ({:?})", stage.name(), stage.pass()),
            _ => String::from("?"),
        };
        for &(anchor, view) in anchors {
            match skies.iter().find(|(_, v)| *v == view) {
                Some(&(sky, _)) => {
                    let over: Vec<String> = (sky + 1..=anchor)
                        .filter(|&i| matches!(&ops[i], FrameOp::Stage { slot, .. } if slot.view == view))
                        .map(name)
                        .collect();
                    logging::info!(
                        target: "sky_bodies",
                        "3D sky: view {view}'s bodies draw after op {sky} {}; over them before the air: [{}]",
                        name(sky),
                        over.join(", ")
                    );
                }
                None => logging::info!(
                    target: "sky_bodies",
                    "3D sky: view {view} has no sky stage this frame; its bodies draw with the air after op {anchor} {}, over every fog",
                    name(anchor)
                ),
            }
        }
    });
}

/// The chosen lights of game view `view` (Vibey lighting's choice,
/// `light_choice::choose`, whatever the Lighting value), each with its
/// datum.
fn lights_of(scene: &FrameScene, choice: &crate::light_choice::LightChoice, view: u8) -> Vec<(u32, Light)> {
    let Some(index) = scene.views.iter().position(|v| v.key.kind == ViewKind::Game && v.key.view == view) else {
        return Vec::new();
    };
    let Some(chosen) = choice.views.iter().find(|c| c.view as usize == index) else {
        return Vec::new();
    };
    chosen
        .lit
        .iter()
        .filter_map(|&i| scene.lights.get(i as usize))
        .map(|l| (l.handle, l.clone()))
        .take(crate::volumes::MAX_LIGHTS)
        .collect()
}

/// The volumetrics stage of each game view with a usable camera, by the
/// index of the op it follows; none unless `lighting` is Evolved or
/// Dynamic and `vol.on` ([`crate::volumes::runs`]).
pub(crate) fn plan(ops: &[FrameOp], cameras: &Cameras, scene: &Arc<FrameScene>, lighting: Lighting) -> Vec<(usize, SlotAt, Box<dyn Stage>)> {
    // Under a Lighting with no grid (Retail), the 3D sky's bodies still draw:
    // a sky-only stage, lit by the sky tag's sun at the level's own time.
    let sky_only = !crate::volumes::runs(lighting);
    if sky_only && crate::sky_bodies::drawn().is_empty() {
        return Vec::new();
    }
    let anchors = last_stages(ops, before_transparents);
    if anchors.is_empty() {
        return Vec::new();
    }
    let bodies = !crate::sky_bodies::drawn().is_empty();
    let skies = if bodies { sky_stages(ops) } else { Vec::new() };
    if bodies {
        note_order(ops, &skies, &anchors);
    }
    let choice = crate::light_choice::choose(scene);
    let cut = scene.cut.0 != 0;
    let mut out: Vec<(usize, SlotAt, Box<dyn Stage>)> = Vec::new();
    for (index, view) in anchors {
        let Some(camera) = cameras.get(view) else { continue };
        let Some(rect) = guest_rect(&camera) else { continue };
        let lights = if sky_only { Vec::new() } else { lights_of(scene, &choice, view) };
        let planar = cameras.view_fog(view).as_ref().and_then(crate::volumes::planar_row);
        let sky_at = skies.iter().find(|(_, v)| *v == view).map(|&(i, _)| i);
        // The bodies after the sky, under the fog, in the frame's tint and
        // sun (`live`) when the air draws too.
        // Whether the early stage drew its bodies this frame: with nothing
        // noted yet (the first frame of a map, before the world stage has
        // noted the sun) it draws none, and the view's air then draws them.
        let drew = Arc::new(AtomicBool::new(false));
        if let Some(at) = sky_at {
            let early = VolumesStage { view, camera, rect, cut, lights: Vec::new(), planar, sky_only: true, live: !sky_only, early_sky: false, early_drew: Some(drew.clone()) };
            out.push((at, SlotAt { slot: Slot::AfterLights, view }, Box::new(early)));
        }
        if sky_only {
            // No sky stage: the bodies go with the air's anchor.
            if sky_at.is_none() {
                let late = VolumesStage { view, camera, rect, cut, lights, planar, sky_only: true, live: false, early_sky: false, early_drew: None };
                out.push((index, SlotAt { slot: Slot::AfterLights, view }, Box::new(late)));
            }
            continue;
        }
        crate::volumes::note_planned(view);
        let main = VolumesStage { view, camera, rect, cut, lights, planar, sky_only: false, live: true, early_sky: sky_at.is_some(), early_drew: sky_at.map(|_| drew.clone()) };
        out.push((index, SlotAt { slot: Slot::AfterLights, view }, Box::new(main)));
    }
    out
}

/// One view's grid and apply pass.
struct VolumesStage {
    view: u8,
    /// The view's camera as this walk draws it (a VR eye's own).
    camera: frame_scene::RenderCamera,
    rect: (u32, u32, u32, u32),
    cut: bool,
    lights: Vec<(u32, Light)>,
    /// The level's planar fog from the view's fog block, as density.
    planar: Option<[f32; 4]>,
    /// No grid: only the 3D sky's bodies ([`crate::volumes_gpu::Volumes::encode_sky`]).
    sky_only: bool,
    /// The sky-only stage takes the frame's tint and sun (a Lighting whose
    /// air draws), not the level's own hour.
    live: bool,
    /// The bodies and the tint already drew after the sky.
    early_sky: bool,
    /// The flag the sky-only stage sets when it drew its bodies; the air's
    /// stage reads it, so a frame whose early stage drew nothing is not left
    /// without bodies. `None` for a stage with no early partner.
    early_drew: Option<Arc<AtomicBool>>,
}

impl Stage for VolumesStage {
    fn name(&self) -> &'static str {
        NAME
    }

    fn record(&mut self, t: &ExternalAttachments, _: &ViewInputs) -> StageWork {
        let eyes = crate::immersive::walk_eyes();
        // A two-eye draw has its grid only under `vol.vr`, until measured.
        if eyes.is_some() && !crate::volumes::dials().vr && !self.sky_only {
            return StageWork::Encoded(nothing());
        }
        let (Some(lens), Some(grid)) = (GridCamera::of(&self.camera), GridCamera::of(&crate::immersive::walk_cover_or(self.camera))) else {
            return StageWork::Encoded(nothing());
        };
        let volumes = crate::volumes_gpu::shared_for(&t.device);
        let mut volumes = volumes.lock().unwrap_or_else(|e| e.into_inner());
        // The 3D sky's bodies wear their painted parts' pictures.
        volumes.sync_paint(&t.device, &t.queue);
        let work = crate::volumes_gpu::ViewWork {
            colour: &t.color,
            format: t.color_format,
            depth: &t.depth,
            size: t.size,
            rect: texel_viewport(self.rect, t.size),
            view: self.view,
            lens,
            far: self.camera.far,
            grid,
            draw: eyes.map(|w| w.draw),
            cut: self.cut,
            lights: &self.lights,
            planar: self.planar,
            early_sky: self.early_sky && self.early_drew.as_ref().is_none_or(|d| d.load(Ordering::Relaxed)),
        };
        // The blocks are staged in the submission's upload ring and copied
        // in by the commands, ahead of the passes.
        let stage = |bytes: &[u8]| t.uploads.stage(&t.device, &t.queue, bytes);
        if self.sky_only {
            let Some(commands) = volumes.encode_sky(&t.device, &work, &stage, self.live) else {
                return StageWork::Encoded(nothing());
            };
            if let Some(drew) = &self.early_drew {
                drew.store(true, Ordering::Relaxed);
            }
            return StageWork::Encoded(ExternalEncoded { ranges: 0, draws: 2, passes: 1, commands });
        }
        let Some((commands, builds)) = volumes.encode(&t.device, &work, &stage) else {
            return StageWork::Encoded(nothing());
        };
        StageWork::Encoded(ExternalEncoded { ranges: 0, draws: 1, passes: 1 + usize::from(builds), commands })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Plain;
    impl Stage for Plain {
        fn name(&self) -> &'static str {
            "plain"
        }
        fn record(&mut self, _: &ExternalAttachments, _: &ViewInputs) -> StageWork {
            unimplemented!("test: record")
        }
    }

    fn stage(slot: Slot, view: u8) -> FrameOp {
        FrameOp::Stage { slot: SlotAt { slot, view }, stage: Box::new(Plain) }
    }

    /// A stage of the sky pass; `mirrors` the sky's model (the objects'
    /// late run), not its reflection.
    struct Sky {
        mirrors: bool,
    }
    impl Stage for Sky {
        fn name(&self) -> &'static str {
            "sky"
        }
        fn pass(&self) -> Option<Pass> {
            Some(Pass::Sky)
        }
        fn mirrors(&self) -> bool {
            self.mirrors
        }
        fn record(&mut self, _: &ExternalAttachments, _: &ViewInputs) -> StageWork {
            unimplemented!("test: record")
        }
    }

    fn sky(slot: Slot, view: u8, mirrors: bool) -> FrameOp {
        FrameOp::Stage { slot: SlotAt { slot, view }, stage: Box::new(Sky { mirrors }) }
    }

    /// The bodies follow each view's sky model, so the fog and the rest
    /// after it lie over them; the sky's reflection and a sky among the
    /// transparents are not it, and a view with no sky has none.
    #[test]
    fn the_bodies_follow_each_views_sky() {
        let ops = vec![
            stage(Slot::Opaque, 0),
            sky(Slot::AfterLights, 0, false),
            sky(Slot::AfterLights, 0, true),
            stage(Slot::AfterLights, 0),
            stage(Slot::Opaque, 1),
            sky(Slot::Transparents, 1, true),
            stage(Slot::Opaque, 2),
            sky(Slot::Opaque, 2, true),
        ];
        assert_eq!(sky_stages(&ops), [(2, 0), (7, 2)]);
    }

    /// The grid follows each view's last opaque or light stage, never a
    /// transparent one: the transparents draw over the air.
    #[test]
    fn the_air_goes_before_each_views_transparents() {
        let ops = vec![
            stage(Slot::Opaque, 0),
            stage(Slot::AfterLights, 0),
            stage(Slot::Transparents, 0),
            stage(Slot::Opaque, 1),
            stage(Slot::Transparents, 1),
        ];
        assert_eq!(last_stages(&ops, before_transparents), [(1, 0), (3, 1)]);
    }

    #[test]
    fn nothing_is_planned_under_retail_or_without_a_camera() {
        let scene = Arc::new(FrameScene::default());
        let cameras = Cameras::of(&scene, None);
        let ops = vec![stage(Slot::Opaque, 0)];
        for lighting in [Lighting::Retail] {
            assert!(plan(&ops, &cameras, &scene, lighting).is_empty(), "{lighting:?}");
        }
        assert!(plan(&ops, &cameras, &scene, Lighting::Dynamic).is_empty(), "no camera for the view, no stage");
    }
}
