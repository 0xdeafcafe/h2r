//! A posed character drawn plainly, until the game's renderer has a picture
//! of him: what the Clip screen asks of the native build's `ui::pose`. The
//! Rig screen's stage, which that is of, is h2studio's.

use std::sync::Arc;

use dear_imgui_rs::TextureId;
use dear_imgui_wgpu::ExternalTextureId;
use scenario_edit::geometry::Camera;
use scenario_edit::native_view::preview::{Piece, Portrait};

use crate::app::App;
use crate::app::anim::{BACKGROUND, PoseModel};
use crate::app::pose::{Character, View};
use crate::viewport::Gpu;

/// What a picture is of: the pose's number, where it is seen from, how big
/// it is, and whether it is lit.
type Drawn = (u64, View, [u32; 2], bool);

struct Stage {
    portrait: Portrait,
    id: ExternalTextureId,
    piece: Arc<Piece>,
    size: [u32; 2],
    drawn: Option<Drawn>,
}

#[derive(Default)]
pub(in crate::ui) struct PoseUi {
    stage: Option<Stage>,
}

/// Towards the light: over the left shoulder of who looks.
fn key_light(camera: &Camera) -> [f32; 3] {
    let [on, right, up] = camera.basis();
    let to: [f32; 3] = std::array::from_fn(|k| 0.5 * up[k] - 0.4 * right[k] - on[k]);
    let long = to.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-6);
    to.map(|v| v / long)
}

impl PoseUi {
    /// `model` as it stands, `size` texels big and seen by `view`. `pose` is
    /// another number for every pose asked for.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::ui) fn plain(
        &mut self, app: &App, gpu: &mut Gpu<'_>, _: &Character, model: &PoseModel, pose: u64, view: View, size: [u32; 2],
    ) -> Result<TextureId, [String; 2]> {
        // The renderer stays resident for one piece at one size.
        if self.stage.as_ref().is_none_or(|s| !Arc::ptr_eq(&s.piece, &model.piece) || s.size != size) {
            if let Some(old) = self.stage.take() {
                let _ = gpu.renderer.unregister_external_texture(old.id);
            }
            let portrait = Portrait::new(gpu.device, gpu.queue, &model.piece, size);
            let view = portrait.texture().create_view(&Default::default());
            let id = gpu.renderer.register_external_texture(&view).map_err(|_| ["The picture could not be shown".to_owned(), "The graphics card gave it no room".to_owned()])?;
            self.stage = Some(Stage { portrait, id, piece: Arc::clone(&model.piece), size, drawn: None });
        }
        let stage = self.stage.as_mut().expect("made above");
        let drawn = (pose, view, size, app.lit());
        if stage.drawn != Some(drawn) {
            let camera = view.camera(model, size);
            stage.portrait.set_lit(app.lit());
            stage.portrait.render(gpu.device, gpu.queue, &model.nodes, model.sphere, &camera, key_light(&camera), BACKGROUND);
            stage.drawn = Some(drawn);
        }
        Ok(stage.id.texture_id())
    }
}
