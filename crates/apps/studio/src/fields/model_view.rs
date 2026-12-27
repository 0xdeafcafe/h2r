//! A model's picture as the Tag screen's Preview pane shows it
//! (docs/apps/studio/design/tags.md, "Beside the form"), and the row that
//! gives `hlmt`, `mode`, `bipd`, `vehi` and `weap` tags their Model tab.
//! The Model screen (`ui::screens::model`) draws the tab. What is shown is
//! the app's (`app::model_view`), shared with `model.setup.*`, `anim.play`
//! and `anim.port`; this keeps only the uploaded picture.

use std::sync::Arc;

use dear_imgui_rs::{TextureId, Ui};
use dear_imgui_wgpu::ExternalTextureId;
use map::TagId;

use crate::App;
use crate::app::art_reads::is_reading;
use crate::app::map_pack::Picture;
use crate::app::model_view::{self, Posed, Shading};
use crate::ui::map_list::MapListUi;
use crate::viewport::Gpu;

/// The tab's id (`tag.view`'s `tab`).
pub const ID: &str = "model";

/// The tab's row in the views table: the Model screen draws it.
#[cfg(feature = "native")]
pub fn placeholder(_: &Ui, _: &App, _: TagId, _: &mut super::rich::ViewCx<'_, '_>, _: &mut Vec<crate::app::Action>) {}

/// The picture uploaded, and what it was drawn from.
enum Texture {
    Gpu { id: ExternalTextureId, _texture: wgpu::Texture },
    Cpu(Arc<Picture>),
}

/// One drawn picture.
struct Drawn {
    texture: Texture,
    triangles: usize,
}

/// The picture last drawn, and what it was drawn of.
#[derive(Default)]
pub struct ModelUi {
    shown: Option<(String, Result<Drawn, String>)>,
    of: Option<TagId>,
}

impl ModelUi {
    fn forget(&mut self, gpu: &mut Gpu<'_>, pictures: &mut MapListUi) {
        if let Some((_, Ok(drawn))) = self.shown.take() {
            match drawn.texture {
                Texture::Gpu { id, .. } => {
                    let _ = gpu.renderer.unregister_external_texture(id);
                }
                Texture::Cpu(_) => pictures.forget(gpu, "model-view"),
            }
        }
    }
}

/// The model posed for a well `view` points wide and high, drawn again only
/// when anything it shows changes.
fn redraw(ui: &Ui, app: &mut App, tag: TagId, gpu: &mut Gpu<'_>, pictures: &mut MapListUi, st: &mut ModelUi, view: [f32; 2]) {
    let scale = ui.io().display_framebuffer_scale();
    let size = [0, 1].map(|i| (view[i] * scale[i]).round().max(1.0) as u32);
    let state = app.model_view.state.clone();
    let lit = app.lit();
    let key = format!(
        "{tag:?}|{}|{}|{lit}|{:?}|{:?}|{:?}|{:?}|{}|{:?}|{:?}|{}|{}|{size:?}",
        app.shown_tags().rev(),
        app.model_view_revision(),
        state.variant,
        state.overrides,
        state.animation,
        state.overlay,
        state.transport.frame.to_bits(),
        state.shading,
        state.orbit,
        state.root_motion,
        state.fitted,
    );
    if st.shown.as_ref().map(|(k, _)| k) != Some(&key) {
        let posed = app.model_view_pose(tag);
        let reading = posed.as_ref().is_err_and(|why| is_reading(why));
        // The one before stays until its bytes are here.
        if reading && st.of == Some(tag) && matches!(st.shown, Some((_, Ok(_)))) {
            return;
        }
        st.forget(gpu, pictures);
        st.of = Some(tag);
        let key = if reading { String::new() } else { key };
        st.shown = Some((key, posed.map(|posed| render(gpu, &posed, &state, size, lit))));
    }
}

/// The picture of `drawn`, uploaded.
fn uploaded(drawn: &Drawn, gpu: &mut Gpu<'_>, pictures: &mut MapListUi) -> Option<TextureId> {
    match &drawn.texture {
        Texture::Gpu { id, .. } => Some(id.texture_id()),
        Texture::Cpu(pic) => pictures.picture(gpu, "model-view", pic),
    }
}

/// The model as the Tag screen's Preview pane shows it ([`look`]).
pub(crate) struct Look {
    pub(crate) picture: TextureId,
    pub(crate) triangles: usize,
}

/// The picture of `tag`'s model in the pose and the variant picked for it,
/// `view` points wide and high, or why there is none.
pub(crate) fn look(
    ui: &Ui, app: &mut App, tag: TagId, gpu: &mut Gpu<'_>, pictures: &mut MapListUi, st: &mut ModelUi, view: [f32; 2],
) -> Result<Look, String> {
    redraw(ui, app, tag, gpu, pictures, st, view);
    match &st.shown {
        Some((_, Ok(drawn))) => {
            let picture = uploaded(drawn, gpu, pictures).ok_or("The picture did not upload")?;
            Ok(Look { picture, triangles: drawn.triangles })
        }
        Some((_, Err(why))) => Err(why.clone()),
        None => Err("There is no picture of it".to_owned()),
    }
}

/// Look at the model from `by` further round and up, `nearer` times as near.
pub(crate) fn turn(app: &mut App, by: [f32; 2], nearer: f32) {
    let orbit = &mut app.model_view.state.orbit;
    orbit.yaw -= by[0];
    orbit.pitch = (orbit.pitch + by[1]).clamp(-1.5, 1.5);
    orbit.zoom = (orbit.zoom / nearer.max(0.01)).clamp(0.05, 20.0);
}

/// The posed model drawn for the well: Textured on the GPU, Shaded and
/// Wireframe on the CPU (`model_view::raster`).
fn render(gpu: &mut Gpu<'_>, posed: &Posed, state: &model_view::ViewState, size: [u32; 2], lit: bool) -> Drawn {
    let camera = model_view::camera_for(posed, &state.orbit, size);
    let texture = match state.shading {
        Shading::Textured => {
            let texture = model_view::textured(gpu.device, gpu.queue, posed, &camera, size, lit);
            let view = texture.create_view(&Default::default());
            match gpu.renderer.register_external_texture(&view) {
                Ok(id) => Texture::Gpu { id, _texture: texture },
                // One that does not upload is drawn shaded.
                Err(_) => cpu(model_view::shaded(posed, &camera, size, false)),
            }
        }
        Shading::Shaded => cpu(model_view::shaded(posed, &camera, size, false)),
        Shading::Wireframe => cpu(model_view::shaded(posed, &camera, size, true)),
    };
    Drawn { texture, triangles: posed.piece.triangles() }
}

fn cpu(canvas: model_view::raster::Canvas) -> Texture {
    Texture::Cpu(Arc::new(Picture { width: canvas.width, height: canvas.height, rgba: canvas.rgba }))
}
