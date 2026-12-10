//! The 3D sky's bodies' paint in the frame graph
//! (docs/engine/native-render/notes/2026-12-07-3d-sky.md, "3b. The painted
//! art on the bodies"): before a game view's volumetrics stage, which draws
//! the bodies, each body's painted parts are drawn through their own
//! retail shaders from the view's eye into its paint
//! (`crate::sky_paint`): the sky's objects stage replayed under
//! [`crate::sky_paint::capture_scope`], the ring's into the six faces of its
//! cube (`probe::face_camera_of`), a sphere's into its layer through
//! [`crate::sky_paint::sphere_camera`], then the levels by the probe's box
//! filter. Once a plan (`sky_paint::Plan::key`) and again on a cut: the
//! parts do not change while the level runs.

use std::sync::Mutex;

use frame_scene::RenderCamera;
use frame_types::SlotAt;
use sky_light::sky3d::MAX_BODIES;

use crate::passes::Pass;
use crate::program::ViewInputs;
use crate::sky_paint::{self, RING_FACE, SPHERE_EDGE, Shot};
use crate::stage::FrameOp;

/// Frames a plan whose bodies do not all draw (a part's pipeline not yet
/// made) is captured again before what drew is kept.
const TRIES: u32 = 30;

/// The plan being tried and its tries so far.
static TRYING: Mutex<(u64, u32)> = Mutex::new((0, 0));

impl super::Walk<'_, '_> {
    /// The bodies' paint for game view `view` seen by `camera`, when it is
    /// due: under the 3D sky, for a plan not yet captured or on a `cut`. A
    /// frame whose view draws no sky leaves the paint as it is. A body
    /// whose part drew nothing is drawn plain and named.
    pub(super) fn body_paint(
        &mut self,
        ops: &mut [FrameOp],
        view: u8,
        camera: &RenderCamera,
        cut: bool,
        inputs: &dyn Fn(SlotAt, (u32, u32)) -> ViewInputs,
    ) {
        // A multiview run draws its stages on the two eyes' targets: the
        // capture waits for a walk of one view.
        if !crate::day_cycle::sky_3d() || self.stereo.is_some() {
            return;
        }
        let plan = sky_paint::plan();
        if plan.key == 0 {
            return;
        }
        let device = self.gpu.device;
        let shared = crate::volumes_gpu::shared_for(device);
        if shared.lock().unwrap_or_else(|e| e.into_inner()).paint_captured() == plan.key && !cut {
            return;
        }
        let has_sky = ops.iter().any(|op| match op {
            FrameOp::Stage { slot, stage } => {
                slot.view == view && slot.slot.in_game_view() && stage.mirrors() && stage.pass() == Some(Pass::Sky)
            }
            _ => false,
        });
        if !has_sky {
            return;
        }
        let (ring, spheres) = shared.lock().unwrap_or_else(|e| e.into_inner()).paint_targets(device);
        let target = |size: u32| {
            (
                super::Target::new(device, "sky paint capture", (size, size), super::targets::COLOUR_FORMAT, 1),
                super::Target::new(device, "sky paint capture depth", (size, size), super::targets::DEPTH_FORMAT, 1),
            )
        };
        let mut shots = [None; MAX_BODIES];
        let mut layers = Vec::new();
        for (i, shot) in plan.shots.iter().enumerate() {
            let Some(shot) = *shot else { continue };
            let _capturing = sky_paint::capture_scope(i as u8);
            let before = self.report.draws;
            match shot {
                Shot::Ring { .. } => {
                    let (colour, depth) = target(RING_FACE);
                    let into = super::probe::CubeFaces { cube: &ring, colour: &colour, depth: &depth, size: RING_FACE, world: false };
                    self.cube_faces(ops, view, camera.position, camera, &[0, 1, 2, 3, 4, 5], &into, [0.0; 4], inputs);
                }
                Shot::Sphere { part, layer } => {
                    let (colour, depth) = target(SPHERE_EDGE);
                    let words = super::probe::face_words_of(&sky_paint::sphere_camera(&part, camera), SPHERE_EDGE);
                    self.replay_view(ops, view, &words, SPHERE_EDGE, (&colour, &depth), [0.0; 4], false, inputs);
                    self.encoder.copy_texture_to_texture(
                        colour.texture.as_image_copy(),
                        wgpu::TexelCopyTextureInfo {
                            texture: &spheres,
                            mip_level: 0,
                            origin: wgpu::Origin3d { x: 0, y: 0, z: layer },
                            aspect: wgpu::TextureAspect::All,
                        },
                        wgpu::Extent3d { width: SPHERE_EDGE, height: SPHERE_EDGE, depth_or_array_layers: 1 },
                    );
                    layers.push(layer as u8);
                }
            }
            if self.report.draws > before {
                shots[i] = Some(shot);
            }
        }
        let scope = self.open(gfx::timing::StageKey { mirrored: true, ..gfx::timing::StageKey::frame("sky paint mips") });
        let mips = super::probe::Mips::new(device);
        let mut dispatches = 0;
        if shots.iter().flatten().any(|s| matches!(s, Shot::Ring { .. })) {
            dispatches += mips.encode(device, &mut self.encoder, &ring, &[0, 1, 2, 3, 4, 5]);
        }
        dispatches += mips.encode(device, &mut self.encoder, &spheres, &layers);
        if let Some(scope) = scope {
            scope.close(None);
        }
        if dispatches > 0 {
            self.report.stages += 1;
        }
        // A plan whose bodies all drew is kept; one with a body that drew
        // nothing is tried again for [`TRIES`] frames, then kept as it is,
        // that body drawn plain.
        let whole = plan.shots.iter().zip(&shots).all(|(planned, drew)| planned.is_some() == drew.is_some());
        let settled = whole || {
            let mut trying = TRYING.lock().unwrap_or_else(|e| e.into_inner());
            if trying.0 != plan.key {
                *trying = (plan.key, 0);
            }
            trying.1 += 1;
            trying.1 >= TRIES
        };
        let sources = crate::sky_bodies::sources();
        if settled {
            for source in &plan.missing {
                logging::warn!(
                    target: "native_render",
                    "3D sky: the body from {source} has no paint (its part's picture did not load or read as its body); it draws as a plain lit body"
                );
            }
            for (i, _) in plan.shots.iter().zip(&shots).enumerate().filter(|(_, (p, d))| p.is_some() && d.is_none()) {
                let source = sources.get(i).and_then(|(_, s)| s.clone()).unwrap_or_default();
                logging::warn!(
                    target: "native_render",
                    "3D sky: the body from {source} has no paint (its parts drew nothing into it in {TRIES} frames); it draws as a plain lit body"
                );
            }
        }
        shared.lock().unwrap_or_else(|e| e.into_inner()).paint_drawn(if settled { plan.key } else { 0 }, shots);
    }
}
