//! A model's picture as the Tag screen's Preview pane shows it
//! (docs/apps/studio/design/tags.md, "Beside the form"), and the row that
//! gives `hlmt`, `mode`, `bipd`, `vehi` and `weap` tags their Model tab.
//! The Model screen (`ui::screens::model`) draws the tab. What is shown is
//! the app's (`app::model_view`), shared with `model.setup.*`, `anim.play`
//! and `anim.port`; this keeps only the pictures of it: the game's own
//! ([`ObjectPicture`]), and a plain one where that has none.

use std::sync::Arc;

use dear_imgui_rs::{TextureId, Ui};
use dear_imgui_wgpu::ExternalTextureId;
use map::TagId;
use scenario_edit::geometry::Camera;

use super::rich::ViewCx;
use crate::App;
use crate::app::Action;
use crate::app::map_pack::Picture;
use crate::app::model_view::{self, Posed, Setup, Shading, ViewState};
use crate::app::object_picture::ObjectPicture;
use crate::ui::map_list::MapListUi;
use crate::viewport::Gpu;

/// The tab's id (`tag.view`'s `tab`).
pub const ID: &str = "model";

/// The tab's row in the views table: the Model screen draws it.
pub fn placeholder(_: &Ui, _: &App, _: TagId, _: &mut ViewCx<'_, '_>, _: &mut Vec<Action>) {}

/// The picture uploaded, and what it was drawn from.
enum Texture {
    Gpu { id: ExternalTextureId, _texture: wgpu::Texture },
    Cpu(Arc<Picture>),
}

/// The model as it is posed, and where it is seen from.
struct Drawn {
    posed: Posed,
    camera: Camera,
    size: [u32; 2],
    /// The plain picture, once it is asked for.
    texture: Option<Texture>,
}

/// The picture last drawn, and what it was drawn of.
#[derive(Default)]
pub struct ModelUi {
    shown: Option<(String, Result<Drawn, String>)>,
    /// The same by the game's renderer.
    whole: ObjectPicture,
}

impl ModelUi {
    /// How long what moves by itself in the picture takes to come round.
    pub(crate) fn swing(&self) -> Option<f64> {
        self.whole.swing()
    }

    fn forget(&mut self, gpu: &mut Gpu<'_>, pictures: &mut MapListUi) {
        if let Some((_, Ok(Drawn { texture: Some(texture), .. }))) = self.shown.take() {
            match texture {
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
        st.forget(gpu, pictures);
        let drawn = app.model_view_pose(tag).map(|posed| {
            let camera = model_view::camera_for(&posed, &state.orbit, size);
            Drawn { posed, camera, size, texture: None }
        });
        st.shown = Some((key, drawn));
    }
}

/// The plain picture of `drawn`, uploaded.
fn plain(drawn: &mut Drawn, state: &ViewState, lit: bool, gpu: &mut Gpu<'_>, pictures: &mut MapListUi) -> Option<TextureId> {
    let Drawn { posed, camera, size, texture } = drawn;
    match texture.get_or_insert_with(|| render(gpu, posed, state, camera, *size, lit)) {
        Texture::Gpu { id, .. } => Some(id.texture_id()),
        Texture::Cpu(pic) => pictures.picture(gpu, "model-view", pic),
    }
}

/// The model as the Tag screen's Preview pane shows it ([`look`]).
pub(crate) struct Look {
    pub(crate) picture: TextureId,
    pub(crate) triangles: usize,
    /// Why it is not as in the game, or what of it is not.
    pub(crate) said: Option<String>,
}

/// The picture of `tag`'s model in the pose picked for it and as `setup`
/// has it, `view` points wide and high, or why there is none.
#[allow(clippy::too_many_arguments)]
pub(crate) fn look(
    ui: &Ui, app: &mut App, (tag, setup): (TagId, &Setup), gpu: &mut Gpu<'_>, pictures: &mut MapListUi, st: &mut ModelUi, view: [f32; 2],
) -> Result<Look, String> {
    redraw(ui, app, tag, gpu, pictures, st, view);
    match &mut st.shown {
        Some((_, Ok(drawn))) => {
            let whole = st.whole.model(app, gpu, (tag, setup.picks()), &drawn.posed, drawn.camera, drawn.size);
            let said = st.whole.said(whole.is_some());
            let picture = whole.or_else(|| plain(drawn, &app.model_view.state, app.lit(), gpu, pictures));
            let picture = picture.ok_or("The picture did not upload")?;
            Ok(Look { picture, triangles: drawn.posed.piece.triangles(), said })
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
fn render(gpu: &mut Gpu<'_>, posed: &Posed, state: &ViewState, camera: &Camera, size: [u32; 2], lit: bool) -> Texture {
    match state.shading {
        Shading::Textured => {
            let texture = model_view::textured(gpu.device, gpu.queue, posed, camera, size, lit);
            let view = texture.create_view(&Default::default());
            match gpu.renderer.register_external_texture(&view) {
                Ok(id) => Texture::Gpu { id, _texture: texture },
                // One that does not upload is drawn shaded.
                Err(_) => cpu(model_view::shaded(posed, camera, size, false)),
            }
        }
        Shading::Shaded => cpu(model_view::shaded(posed, camera, size, false)),
        Shading::Wireframe => cpu(model_view::shaded(posed, camera, size, true)),
    }
}

fn cpu(canvas: model_view::raster::Canvas) -> Texture {
    Texture::Cpu(Arc::new(Picture { width: canvas.width, height: canvas.height, rgba: canvas.rgba }))
}
