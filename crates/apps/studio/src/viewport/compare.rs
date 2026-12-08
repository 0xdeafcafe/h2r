//! Compare renderers (the Game details' toggle,
//! docs/apps/studio/game-view.md): the open level drawn by Studio's copy
//! of the game's renderer at the game's own camera, wiped against the
//! game's picture. It is not the World (the World is always the game's
//! picture, docs/apps/studio/frame.md, "One World"): it draws the level
//! and its objects only, with no editor overlays and no tool input.

use dear_imgui_rs::TextureId;
use dear_imgui_wgpu::ExternalTextureId;
use scenario_edit::geometry;
use scenario_edit::render::{self, Viewport};

use super::{Gpu, level};
use crate::app::App;

/// The comparison's renderer, kept between frames: the level is uploaded
/// again only when the map, its bake, its sky or its models change.
#[derive(Default)]
pub(crate) struct Comparison {
    vp: Option<Viewport>,
    texture: Option<ExternalTextureId>,
    world_rev: Option<u64>,
    bake_rev: Option<u64>,
    sky_rev: Option<u64>,
    native_models: Option<std::sync::Arc<scenario_edit::native_view::NativeModels>>,
    level: level::LevelView,
}

impl Comparison {
    /// The level at `camera`, `size_px`, as an ImGui texture; `None` when
    /// no render target could be made.
    pub(crate) fn texture(&mut self, gpu: &mut Gpu<'_>, app: &mut App, camera: &geometry::Camera, size_px: [u32; 2]) -> Option<TextureId> {
        let inputs = level::Inputs::of(app, std::time::Instant::now());
        let app: &App = app;
        let vp = self.vp.get_or_insert_with(|| Viewport::antialiased(gpu.device, gpu.queue));
        let session = &app.session;
        let world_changed = self.world_rev != Some(session.world_rev());
        if world_changed || self.bake_rev != Some(session.bake_rev()) {
            if world_changed {
                match session.scene() {
                    Some(scene) => vp.set_scene(gpu.device, gpu.queue, scene),
                    None => vp.set_world(gpu.device, &[]),
                }
            }
            let native = session.native_world().map_or(&[][..], |n| n.as_slice());
            vp.set_native(gpu.device, gpu.queue, native);
            self.world_rev = Some(session.world_rev());
            self.bake_rev = Some(session.bake_rev());
        }
        if world_changed || self.sky_rev != Some(app.tags.rev()) {
            crate::ui::sky::apply(vp, session.scene().map(|s| &s.atmosphere), &app.tags);
            self.sky_rev = Some(app.tags.rev());
        }
        if vp.lighting() != app.lighting {
            vp.set_lighting(app.lighting);
        }
        vp.set_overlays(false);
        let models = session.native_models();
        let models_changed = world_changed
            || match (&self.native_models, models) {
                (Some(a), Some(b)) => !std::sync::Arc::ptr_eq(a, b),
                (None, None) => false,
                _ => true,
            };
        if models_changed {
            vp.set_native_models(gpu.device, gpu.queue, models.cloned().unwrap_or_default());
            self.native_models = models.cloned();
        }
        let based = gpu
            .ctx
            .filter(|_| level::LevelView::applies(vp))
            .and_then(|ctx| self.level.draw(ctx, session, vp, &app.layers, &inputs, camera, size_px, session.collision()));
        let resized = match based {
            Some(b) => {
                let base = render::HostedBase { colour: &b.colour, depth: &b.depth, size: [b.size.0, b.size.1] };
                vp.render_over(gpu.device, gpu.queue, camera, size_px, Some(&base))
            }
            None => vp.render(gpu.device, gpu.queue, camera, size_px),
        };
        let view = vp.ui_view()?;
        match self.texture {
            Some(id) if resized => {
                if let Err(e) = gpu.renderer.update_external_texture(id, view) {
                    eprintln!("comparison texture: {e}");
                }
            }
            Some(_) => {}
            None => match gpu.renderer.register_external_texture(view) {
                Ok(id) => self.texture = Some(id),
                Err(e) => {
                    eprintln!("comparison texture: {e}");
                    return None;
                }
            },
        }
        self.texture.map(|t| t.texture_id())
    }
}
